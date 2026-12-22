"""Unit tests for the base/head emission diff.

The tests drive the tool with small fake compilers written into a temporary
directory, so they need no Rust build. Each fake compiler is a Python script
that writes its `-o` output and exits as the test asks.
"""

from __future__ import annotations

import contextlib
import io
import os
import stat
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import emission_diff  # noqa: E402

# A fake compiler: writes `<input> <args>` (or a variant) to the `-o` file,
# echoes a fixed diagnostic, and exits 0, unless the behavior below says
# otherwise. `BEHAVIOR` is substituted per test.
FAKE = """#!{python}
import os, sys
args = sys.argv[1:]
out = args[args.index("-o") + 1] if "-o" in args else None
src = args[-1]
behavior = {behavior!r}
text = "C for " + src + "\\n"
status = 0
write = True
err = "warning W10000: note\\n"
if "argv" in behavior:
    text += "argv " + " ".join(a for a in args if a != out) + "\\n"
if "env" in behavior:
    text += "drop " + os.environ.get("CLORRAINE_FORCE_DROP_HELPERS", "unset") + "\\n"
    text += "leak " + os.environ.get("EMISSION_DIFF_SENTINEL", "absent") + "\\n"
if "c-byte" in behavior and src.endswith("b.clo"):
    text = text.replace("C for", "C fer")
if "line-directive" in behavior and src.endswith("b.clo"):
    text = '#line 7 "b.clo"\\n' + text
if "no-c" in behavior and src.endswith("b.clo"):
    write = False
if "drop-only" in behavior and os.environ.get("CLORRAINE_FORCE_DROP_HELPERS") == "1":
    text += "extra helper\\n"
if "json-only" in behavior and "--diagnostics=json" in args:
    err = '{{"code":"W10000"}}\\n'
if "status" in behavior and src.endswith("b.clo"):
    status = 1
if "stderr" in behavior and src.endswith("b.clo"):
    err = "warning W10000: other\\n"
if "abort" in behavior and src.endswith("b.clo"):
    import signal
    os.kill(os.getpid(), signal.SIGABRT)
if "stdout" in behavior and src.endswith("b.clo"):
    sys.stdout.write("stray\\n")
if "nowrite" in behavior:
    sys.exit(1)
if "panic" in behavior and src.endswith("b.clo"):
    sys.stderr.write("thread 'main' panicked at src/x.rs:1:1\\n")
    sys.exit(101)
sys.stderr.write(err)
if out and status == 0 and write:
    open(out, "w").write(text)
sys.exit(status)
"""


def write_fake(directory: Path, name: str, behavior: tuple[str, ...]) -> Path:
    path = directory / name
    path.write_text(FAKE.format(python=sys.executable, behavior=behavior))
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    return path


def make_root(directory: Path, files: dict[str, str]) -> Path:
    root = directory / "root"
    for relative, text in files.items():
        target = root / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)
    return root


INPUTS = {
    "spec/tests/run/a.clo": "module a;\n",
    "spec/tests/run/b.clo": "module b;\n",
}


# One program in every compared directory, as `run` requires.
FULL_INPUTS = INPUTS | {
    f"{directory}/b.clo": "module b;\n"
    for directory in emission_diff.INPUT_DIRS + emission_diff.DIRECT_INPUT_DIRS
}


class DiffTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.root = make_root(self.dir, INPUTS)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def run_diff(
        self,
        base: tuple[str, ...],
        head: tuple[str, ...],
        profiles=("host",),
        ignore_line_directives: bool = False,
    ):
        base_clc = write_fake(self.dir, "base-clc", base)
        head_clc = write_fake(self.dir, "head-clc", head)
        inputs = emission_diff.enumerate_inputs(self.root)
        jobs = emission_diff.plan_jobs(self.root, inputs, profiles)
        return emission_diff.diff_all(
            base_clc,
            head_clc,
            self.root,
            jobs,
            self.dir / "work",
            ignore_line_directives=ignore_line_directives,
        )

    def test_agreeing_compilers_report_no_difference(self) -> None:
        report = self.run_diff((), ())
        self.assertEqual(report.differences, [])
        self.assertEqual(report.panics, [])
        self.assertGreater(report.jobs, 0)
        self.assertEqual(report.exit_code(), 0)

    def test_one_byte_of_c_is_reported_with_the_first_differing_line(self) -> None:
        report = self.run_diff((), ("c-byte",))
        kinds = {(d.job.input, d.kind) for d in report.differences}
        self.assertIn(("spec/tests/run/b.clo", "c"), kinds)
        self.assertNotIn(("spec/tests/run/a.clo", "c"), kinds)
        detail = next(d.detail for d in report.differences if d.kind == "c")
        self.assertIn("C for spec/tests/run/b.clo", detail)
        self.assertIn("C fer spec/tests/run/b.clo", detail)
        self.assertEqual(report.exit_code(), 1)

    def test_a_different_exit_status_is_reported(self) -> None:
        report = self.run_diff((), ("status",))
        self.assertIn("status", {d.kind for d in report.differences})
        self.assertEqual(report.exit_code(), 1)

    def test_different_stderr_is_reported(self) -> None:
        report = self.run_diff((), ("stderr",))
        self.assertIn("stderr", {d.kind for d in report.differences})
        self.assertEqual(report.exit_code(), 1)

    def test_a_compiler_panic_is_its_own_category(self) -> None:
        report = self.run_diff((), ("panic",))
        self.assertEqual([p.input for p in report.panics], ["spec/tests/run/b.clo"] * len(report.panics))
        self.assertTrue(report.panics)
        self.assertEqual(report.exit_code(), 1)

    def test_cli_lines_reach_the_compiler(self) -> None:
        (self.root / "spec/tests/run/b.clo").write_text("// cli: --deny-warnings\nmodule b;\n")
        clc = write_fake(self.dir, "clc", ("argv",))
        job = next(j for j in emission_diff.plan_jobs(self.root, ["spec/tests/run/b.clo"], ("host",)) if j.mode == "default")
        outcome = emission_diff.run_job(clc, self.root, job, self.dir / "out")
        self.assertIn(b"--deny-warnings", outcome.c)

    def test_a_stale_output_file_is_not_read_as_new_output(self) -> None:
        clc = write_fake(self.dir, "clc", ())
        job = next(j for j in emission_diff.plan_jobs(self.root, ["spec/tests/run/a.clo"], ("host",)) if j.mode == "default")
        first = emission_diff.run_job(clc, self.root, job, self.dir / "out")
        self.assertIsNotNone(first.c)
        silent = write_fake(self.dir, "silent", ("nowrite",))
        second = emission_diff.run_job(silent, self.root, job, self.dir / "out")
        self.assertIsNone(second.c)

    def test_a_signal_death_on_both_sides_fails_the_run(self) -> None:
        report = self.run_diff(("abort",), ("abort",))
        self.assertTrue(report.failures)
        self.assertEqual(report.differences, [])
        self.assertEqual(report.exit_code(), 1)

    def test_different_stdout_is_reported(self) -> None:
        report = self.run_diff((), ("stdout",))
        self.assertIn("stdout", {d.kind for d in report.differences})

    def test_the_summary_counts_differing_jobs_not_differences(self) -> None:
        report = self.run_diff((), ("c-byte", "stderr"))
        self.assertGreater(len(report.differences), report.differing_jobs())
        with tempfile.TemporaryDirectory() as tmp:
            base = write_fake(Path(tmp), "b", ())
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                emission_diff.print_report(report, base, base, "base", "head")
        text = out.getvalue()
        self.assertIn(f"{report.jobs - report.differing_jobs()} identical, {report.differing_jobs()} differing jobs", text)

    def test_the_drop_helper_mode_is_run_and_reported_under_its_mode(self) -> None:
        report = self.run_diff((), ("drop-only",))
        modes = {d.job.mode for d in report.differences}
        self.assertEqual(modes, {"drop-helpers"})

    def test_the_json_diagnostics_mode_runs_on_host_only_and_is_reported_under_its_mode(self) -> None:
        report = self.run_diff((), ("json-only",), profiles=("host", "freestanding"))
        self.assertEqual({d.job.mode for d in report.differences}, {"json"})
        self.assertEqual({d.job.profile for d in report.differences}, {"host"})

    def test_the_compilers_run_with_a_cleaned_environment(self) -> None:
        os.environ["EMISSION_DIFF_SENTINEL"] = "present"
        os.environ["CLORRAINE_FORCE_DROP_HELPERS"] = "1"
        try:
            base_clc = write_fake(self.dir, "clc", ("env",))
            job = next(j for j in emission_diff.plan_jobs(self.root, ["spec/tests/run/a.clo"], ("host",)) if j.mode == "default")
            outcome = emission_diff.run_job(base_clc, self.root, job, self.dir / "out")
        finally:
            del os.environ["EMISSION_DIFF_SENTINEL"]
            del os.environ["CLORRAINE_FORCE_DROP_HELPERS"]
        self.assertIn(b"leak absent", outcome.c)
        self.assertIn(b"drop unset", outcome.c)

    def test_every_profile_gets_both_drop_modes_and_host_gets_json(self) -> None:
        jobs = emission_diff.plan_jobs(self.root, ["spec/tests/run/a.clo"], emission_diff.PROFILES)
        keys = {(j.profile, j.mode) for j in jobs}
        for profile in emission_diff.PROFILES:
            self.assertIn((profile, "default"), keys)
            self.assertIn((profile, "drop-helpers"), keys)
        self.assertEqual({p for p, m in keys if m == "json"}, {"host"})

    def test_line_directive_differences_are_reported_without_the_flag_and_ignored_with_it(self) -> None:
        without = self.run_diff((), ("line-directive",))
        self.assertIn("c", {d.kind for d in without.differences})
        self.assertIn("#line 7", without.differences[0].detail)
        self.assertEqual(without.exit_code(), 1)
        with_flag = self.run_diff((), ("line-directive",), ignore_line_directives=True)
        self.assertEqual(with_flag.differences, [])
        self.assertEqual(with_flag.exit_code(), 0)

    def test_with_ignored_line_directives_another_differing_line_is_reported(self) -> None:
        report = self.run_diff((), ("line-directive", "c-byte"), ignore_line_directives=True)
        c_differences = [d for d in report.differences if d.kind == "c"]
        self.assertTrue(c_differences)
        detail = c_differences[0].detail
        self.assertIn("C for spec/tests/run/b.clo", detail)
        self.assertIn("C fer spec/tests/run/b.clo", detail)
        self.assertNotIn("#line", detail)
        self.assertEqual(report.exit_code(), 1)

    def test_with_ignored_line_directives_missing_c_status_and_stderr_are_still_reported(self) -> None:
        missing = self.run_diff((), ("line-directive", "no-c"), ignore_line_directives=True)
        missing_c = [d for d in missing.differences if d.kind == "c"]
        self.assertTrue(missing_c)
        self.assertIn("C written: base True, head False", missing_c[0].detail)

        status = self.run_diff((), ("line-directive", "status"), ignore_line_directives=True)
        self.assertIn("status", {d.kind for d in status.differences})

        stderr = self.run_diff((), ("line-directive", "stderr"), ignore_line_directives=True)
        self.assertIn("stderr", {d.kind for d in stderr.differences})

    def test_main_ignores_line_directives_only_with_the_flag_and_reports_it(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            root = make_root(directory, FULL_INPUTS)
            git = ["git", "-C", str(root), "-c", "user.name=t", "-c", "user.email=t@t"]
            subprocess.run(["git", "init", "-q", str(root)], check=True)
            subprocess.run(git + ["add", "."], check=True)
            subprocess.run(git + ["commit", "-q", "-m", "c"], check=True)
            base = write_fake(directory, "base-clc", ())
            head = write_fake(directory, "head-clc", ("line-directive",))
            argv = [
                "run",
                "--base-clc", str(base),
                "--head-clc", str(head),
                "--root", str(root),
                "--work", str(directory / "work"),
                "--profiles", "host",
            ]
            exact_output = io.StringIO()
            with contextlib.redirect_stdout(exact_output):
                exact_code = emission_diff.main(argv)
            self.assertEqual(exact_code, 1)
            self.assertNotIn("line directives ignored", exact_output.getvalue())
            ignored_output = io.StringIO()
            with contextlib.redirect_stdout(ignored_output):
                ignored_code = emission_diff.main(argv + ["--ignore-line-directives"])
            self.assertEqual(ignored_code, 0)
            text = ignored_output.getvalue()
            self.assertNotIn("DIFF", text)
            self.assertIn("emitted C compared with line directives ignored", text)


class InputTests(unittest.TestCase):
    def test_inputs_cover_the_spec_trees_examples_benchmarks_and_seeds_sorted(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = make_root(Path(tmp), {
                "spec/tests/corpus/x/main.clo": "",
                "spec/tests/compile-fail/E1.clo": "",
                "spec/tests/staged/S.clo": "",
                "spec/tests/run/r.clo": "",
                "examples/amiga/boing.clo": "",
                "benchmarks/b.clo": "",
                "tools/fuzz/seeds/s.clo": "",
                "tools/fuzz/seeds/s.expected.txt": "",
                "spec/tests/run/r.expected": "",
                "compiler/src/x.clo": "",
            })
            inputs = emission_diff.enumerate_inputs(root)
        self.assertEqual(inputs, sorted(inputs))
        self.assertEqual(set(inputs), {
            "spec/tests/corpus/x/main.clo",
            "spec/tests/compile-fail/E1.clo",
            "spec/tests/staged/S.clo",
            "spec/tests/run/r.clo",
            "examples/amiga/boing.clo",
            "benchmarks/b.clo",
            "tools/fuzz/seeds/s.clo",
        })

    def test_fixture_entries_are_direct_clo_files_only_while_other_directories_recurse(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = make_root(Path(tmp), {
                "compiler/tests/fixtures/typed_c_emission/entry.clo": "",
                "compiler/tests/fixtures/typed_c_emission/notes.txt": "",
                "compiler/tests/fixtures/typed_c_emission/modules/side.clo": "",
                "compiler/tests/fixtures/typed_c_emission/nested/deeper.clo": "",
                "spec/tests/run/r.clo": "",
                "spec/tests/run/nested/inner.clo": "",
                "tools/fuzz/seeds/deep/seed.clo": "",
            })
            inputs = emission_diff.enumerate_inputs(root)
        self.assertEqual(inputs, sorted(inputs))
        self.assertEqual(set(inputs), {
            "compiler/tests/fixtures/typed_c_emission/entry.clo",
            "spec/tests/run/r.clo",
            "spec/tests/run/nested/inner.clo",
            "tools/fuzz/seeds/deep/seed.clo",
        })

    def test_a_missing_fixture_directory_is_not_an_error(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = make_root(Path(tmp), {"examples/hello.clo": ""})
            self.assertEqual(emission_diff.enumerate_inputs(root), ["examples/hello.clo"])

    def test_a_compared_directory_without_programs_stops_the_run(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            fixtures = emission_diff.DIRECT_INPUT_DIRS[0]
            root = make_root(directory, {
                path: text for path, text in FULL_INPUTS.items() if not path.startswith(fixtures)
            } | {f"{fixtures}/modules/side.clo": ""})
            self.assertEqual(emission_diff.uncovered_directories(root), [fixtures])
            clc = write_fake(directory, "clc", ())
            errors = io.StringIO()
            with contextlib.redirect_stderr(errors):
                status = emission_diff.main(
                    ["run", "--base-clc", str(clc), "--head-clc", str(clc), "--root", str(root)]
                )
            self.assertEqual(status, 2)
            self.assertIn(fixtures, errors.getvalue())

    def test_cli_flags_are_read_from_cli_lines(self) -> None:
        self.assertEqual(emission_diff.cli_flags("// cli: --deny-warnings\nmodule m;\n"), ["--deny-warnings"])
        self.assertEqual(emission_diff.cli_flags("// cli: --a --b=c\n// cli: --d\n"), ["--a", "--b=c", "--d"])
        self.assertEqual(emission_diff.cli_flags("module m; // cli: --no\n"), [])


class CommitTests(unittest.TestCase):
    def test_only_a_commit_is_accepted_as_base(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            git = ["git", "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@t"]
            subprocess.run(["git", "init", "-q", str(repo)], check=True)
            (repo / "f").write_text("x\n")
            subprocess.run(git + ["add", "f"], check=True)
            subprocess.run(git + ["commit", "-q", "-m", "c"], check=True)
            head = subprocess.run(git + ["rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()
            tree = subprocess.run(git + ["rev-parse", "HEAD^{tree}"], check=True, capture_output=True, text=True).stdout.strip()
            self.assertEqual(emission_diff.resolve_commit(head[:8], repo), head)
            with self.assertRaises(ValueError) as raised:
                emission_diff.resolve_commit(tree, repo)
            self.assertIn("not a commit", str(raised.exception))
            with self.assertRaises(ValueError):
                emission_diff.resolve_commit("no-such-ref", repo)


if __name__ == "__main__":
    unittest.main()
