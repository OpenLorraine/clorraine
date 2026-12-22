#!/usr/bin/env python3
"""Compare the C a base `clc` and a head `clc` emit for the same inputs.

A behavior-preserving compiler change must leave every output alone. This
tool runs two compilers on every program of the spec trees, the examples,
the benchmarks, the fuzzer seeds and the typed-C emission fixtures, on every
profile, and compares the emitted C, the exit status, standard output and
standard error byte for byte. Fixture inputs are only the `.clo` files
directly inside the fixture directory; its subdirectories hold side modules
an entry names in its `// cli:` line and are not inputs of their own.

Both compilers run from the head repository root on the same relative input
path, so `#line` directives match, and with a cleaned environment, so a
variable set in the caller's shell cannot change one side only. Each input
runs in three modes: the default, with `CLORRAINE_FORCE_DROP_HELPERS=1`
(every droppable type released through a generated helper), and, on `host`,
with `--diagnostics=json`. A `// cli:` line in an input adds its arguments.

With `--ignore-line-directives`, the emitted C is compared after dropping
every line that starts with `#line ` from both sides; status, standard
output and standard error are still compared exactly, and the printed report
says that line directives were ignored.

Usage (inside the SDK container, from the repository root):

    emission_diff.py run --base <commit> [--head-clc target/debug/clc]
    emission_diff.py run --base-clc <path> --head-clc <path>
    emission_diff.py run --base <commit> --ignore-line-directives

The base compiler is built from the commit in a scratch worktree. The exit
status is 0 when nothing differs, 1 on any difference or compiler panic, and
2 on a usage or build error.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import resource
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

PROFILES = ("host", "hosted-amiga", "hosted-amiga-13", "freestanding")
# Compared trees that are searched recursively for `.clo` inputs.
INPUT_DIRS = (
    "spec/tests/corpus",
    "spec/tests/run",
    "spec/tests/staged",
    "spec/tests/compile-fail",
    "examples",
    "benchmarks",
    "tools/fuzz/seeds",
)
# Fixture trees compared on their direct `.clo` files only: subdirectories
# hold side modules that an entry names in a `// cli:` line, so those modules
# are never enumerated as inputs of their own.
DIRECT_INPUT_DIRS = (
    "compiler/tests/fixtures/typed_c_emission",
)
PANIC_STATUS = 101
# A job that ran out of time; a negative status is a signal death.
TIMEOUT_STATUS = -1000
JOB_TIMEOUT = 120
FILE_LIMIT = 1 << 30
CLI_LINE = re.compile(r"^// cli:(.*)$")


@dataclass(frozen=True)
class Job:
    """One compilation: an input on a profile in a mode."""

    input: str
    profile: str
    mode: str
    args: tuple[str, ...]


@dataclass
class Outcome:
    """What one compiler produced for one job."""

    c: bytes | None
    status: int
    stderr: bytes
    stdout: bytes = b""


@dataclass
class Difference:
    """One way two outcomes of the same job differ."""

    job: Job
    kind: str
    detail: str


@dataclass
class Report:
    """The comparison of every job."""

    jobs: int = 0
    per_mode: dict[str, int] = field(default_factory=dict)
    differences: list[Difference] = field(default_factory=list)
    panics: list[Job] = field(default_factory=list)
    failures: list[Job] = field(default_factory=list)

    def differing_jobs(self) -> int:
        return len({difference.job for difference in self.differences})

    def exit_code(self) -> int:
        return 1 if self.differences or self.panics or self.failures else 0


def enumerate_inputs(root: Path) -> list[str]:
    """Every `.clo` input under the compared trees, as sorted relative paths.

    The regular directories are searched recursively. The fixture directories
    contribute only the `.clo` files directly inside them: their subdirectories
    hold side modules named by an entry's `// cli:` line, so those modules are
    never inputs of their own. A missing directory adds nothing here;
    `uncovered_directories` reports it.
    """
    found = set()
    for directory in INPUT_DIRS:
        base = root / directory
        if base.is_dir():
            for path in base.rglob("*.clo"):
                if path.is_file():
                    found.add(path.relative_to(root).as_posix())
    for directory in DIRECT_INPUT_DIRS:
        base = root / directory
        if base.is_dir():
            for path in base.glob("*.clo"):
                if path.is_file():
                    found.add(path.relative_to(root).as_posix())
    return sorted(found)


def uncovered_directories(root: Path) -> list[str]:
    """The compared directories that hold no input.

    A renamed or emptied directory would otherwise leave the comparison
    without its programs and still report no difference.
    """
    return [d for d in INPUT_DIRS if not any((root / d).rglob("*.clo"))] + [
        d for d in DIRECT_INPUT_DIRS if not any((root / d).glob("*.clo"))
    ]


def cli_flags(text: str) -> list[str]:
    """The arguments of every whole-line `// cli:` comment, in order."""
    flags: list[str] = []
    for line in text.splitlines():
        match = CLI_LINE.match(line)
        if match:
            flags.extend(match.group(1).split())
    return flags


def plan_jobs(root: Path, inputs: list[str], profiles) -> list[Job]:
    """The jobs for each input: both drop modes on every profile, JSON on host."""
    jobs = []
    for relative in inputs:
        extra = tuple(cli_flags((root / relative).read_text(errors="replace")))
        for profile in profiles:
            base = ("--profile", profile) + extra
            jobs.append(Job(relative, profile, "default", base))
            jobs.append(Job(relative, profile, "drop-helpers", base))
            if profile == "host":
                jobs.append(Job(relative, profile, "json", base + ("--diagnostics=json",)))
    return jobs


def clean_environment(mode: str) -> dict[str, str]:
    """The environment both compilers run with: nothing from the caller but PATH."""
    env = {"PATH": os.environ.get("PATH", "/usr/bin:/bin"), "LC_ALL": "C"}
    if mode == "drop-helpers":
        env["CLORRAINE_FORCE_DROP_HELPERS"] = "1"
    return env


def limit_file_size() -> None:
    resource.setrlimit(resource.RLIMIT_FSIZE, (FILE_LIMIT, FILE_LIMIT))


def run_job(compiler: Path, root: Path, job: Job, out_dir: Path, timeout: int = JOB_TIMEOUT) -> Outcome:
    """Run one compiler on one job from `root` and collect its outputs."""
    out_dir.mkdir(parents=True, exist_ok=True)
    key = hashlib.sha256(f"{job.input}|{job.profile}|{job.mode}".encode()).hexdigest()[:16]
    out_c = out_dir / f"{key}.c"
    if out_c.exists():
        out_c.unlink()
    command = [str(compiler), *job.args, "-o", str(out_c), job.input]
    try:
        result = subprocess.run(
            command,
            cwd=root,
            env=clean_environment(job.mode),
            capture_output=True,
            timeout=timeout,
            preexec_fn=limit_file_size,
        )
        status, stderr, stdout = result.returncode, result.stderr, result.stdout
    except subprocess.TimeoutExpired as expired:
        status, stderr, stdout = TIMEOUT_STATUS, (expired.stderr or b"") + b"\n<timeout>\n", expired.stdout or b""
    c = out_c.read_bytes() if out_c.exists() else None
    return Outcome(c, status, stderr, stdout)


def first_difference(base: bytes, head: bytes) -> str:
    """The first line where two outputs differ, with both versions."""
    base_lines = base.decode(errors="replace").splitlines()
    head_lines = head.decode(errors="replace").splitlines()
    for number, (left, right) in enumerate(zip(base_lines, head_lines), start=1):
        if left != right:
            return f"line {number}:\n  base: {left}\n  head: {right}"
    number = min(len(base_lines), len(head_lines)) + 1
    return f"line {number}: one output ends ({len(base_lines)} vs {len(head_lines)} lines)"


def drop_line_directives(data: bytes) -> bytes:
    """Return `data` without its `#line ` directive lines, all other bytes unchanged.

    A line is dropped when it starts with `#line `. The remaining lines keep
    their original bytes and line endings, so a difference reports the first
    differing line of what was actually compared.
    """
    return b"".join(line for line in data.splitlines(keepends=True) if not line.startswith(b"#line "))


def compare(job: Job, base: Outcome, head: Outcome, ignore_line_directives: bool = False) -> list[Difference]:
    """Every way the head outcome differs from the base outcome.

    With `ignore_line_directives`, the emitted C is compared after dropping
    its `#line ` directive lines from both sides. A C file missing on one side
    is still reported, and the status, standard output and standard error are
    compared byte for byte as always.
    """
    found = []
    base_c, head_c = base.c, head.c
    if ignore_line_directives and base_c is not None and head_c is not None:
        base_c = drop_line_directives(base_c)
        head_c = drop_line_directives(head_c)
    if base_c != head_c:
        if base_c is None or head_c is None:
            detail = f"C written: base {base_c is not None}, head {head_c is not None}"
        else:
            detail = first_difference(base_c, head_c)
        found.append(Difference(job, "c", detail))
    if base.status != head.status:
        found.append(Difference(job, "status", f"base {base.status}, head {head.status}"))
    if base.stderr != head.stderr:
        found.append(Difference(job, "stderr", first_difference(base.stderr, head.stderr)))
    if base.stdout != head.stdout:
        found.append(Difference(job, "stdout", first_difference(base.stdout, head.stdout)))
    return found


def diff_all(
    base_clc: Path,
    head_clc: Path,
    root: Path,
    jobs: list[Job],
    work: Path,
    ignore_line_directives: bool = False,
) -> Report:
    """Run every job with both compilers and compare the outcomes.

    `ignore_line_directives` is passed to every comparison, so `#line `
    directives in the emitted C are dropped on both sides when it is set.
    """
    report = Report()
    for job in jobs:
        base = run_job(base_clc, root, job, work / "base")
        head = run_job(head_clc, root, job, work / "head")
        report.jobs += 1
        report.per_mode[job.mode] = report.per_mode.get(job.mode, 0) + 1
        if PANIC_STATUS in (base.status, head.status):
            report.panics.append(job)
        elif base.status < 0 or head.status < 0:
            # A signal death or a timeout is no compiler verdict, even when
            # both sides agree on it.
            report.failures.append(job)
        report.differences.extend(compare(job, base, head, ignore_line_directives))
    return report


def git(root: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(root), *args], check=True, capture_output=True, text=True).stdout.strip()


def resolve_commit(ref: str, root: Path) -> str:
    """The full id of `ref`, which must name a commit (not a tree or a blob)."""
    try:
        full = git(root, "rev-parse", "--verify", "--quiet", ref)
        kind = git(root, "cat-file", "-t", full)
    except subprocess.CalledProcessError:
        raise ValueError(f"'{ref}' does not name an object in this repository") from None
    if kind != "commit":
        raise ValueError(f"'{ref}' is a {kind}, not a commit; pass a commit id")
    return full


def build_base(root: Path, commit: str, work: Path) -> Path:
    """Build `clc` at `commit` in a scratch worktree and return the binary."""
    tree = work / "base-worktree"
    target = work / "base-target"
    if tree.is_symlink():
        raise ValueError(f"refusing a symlinked worktree path: {tree}")
    subprocess.run(["git", "-C", str(root), "worktree", "remove", "--force", str(tree)], capture_output=True)
    subprocess.run(["git", "-C", str(root), "worktree", "prune"], check=True)
    shutil.rmtree(tree, ignore_errors=True)
    subprocess.run(["git", "-C", str(root), "worktree", "add", "--detach", str(tree), commit], check=True, capture_output=True)
    try:
        subprocess.run(["cargo", "build", "--quiet", "--bin", "clc", "--target-dir", str(target)], cwd=tree, check=True)
    finally:
        subprocess.run(["git", "-C", str(root), "worktree", "remove", "--force", str(tree)], capture_output=True)
        subprocess.run(["git", "-C", str(root), "worktree", "prune"], check=True)
    binary = work / "base-clc"
    partial = work / "base-clc.tmp"
    shutil.copy2(target / "debug" / "clc", partial)
    os.replace(partial, binary)
    return binary


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def print_report(
    report: Report,
    base_clc: Path,
    head_clc: Path,
    base_label: str,
    head_label: str,
    ignore_line_directives: bool = False,
) -> None:
    """Print the run header, every difference and the summary line.

    When `ignore_line_directives` is set, print a line stating that line
    directives were ignored, so a saved log cannot be read as an exact
    comparison.
    """
    modes = ", ".join(f"{mode} {count}" for mode, count in sorted(report.per_mode.items()))
    print(f"emission-diff: base {base_label} sha256 {digest(base_clc)}")
    print(f"emission-diff: head {head_label} sha256 {digest(head_clc)}")
    print(f"emission-diff: {report.jobs} jobs ({modes})")
    if ignore_line_directives:
        print("emission-diff: emitted C compared with line directives ignored")
    for difference in report.differences:
        job = difference.job
        print(f"DIFF {difference.kind} {job.input} [{job.profile}, {job.mode}]\n  {difference.detail}")
    for job in report.panics:
        print(f"PANIC {job.input} [{job.profile}, {job.mode}]")
    for job in report.failures:
        print(f"FAILED {job.input} [{job.profile}, {job.mode}] (signal or timeout)")
    differing = report.differing_jobs()
    print(
        f"emission-diff: {report.jobs - differing} identical, {differing} differing jobs, "
        f"{len(report.panics)} panics, {len(report.failures)} signal or timeout failures"
    )


def head_label(root: Path) -> str:
    revision = git(root, "rev-parse", "HEAD")
    dirty = git(root, "status", "--porcelain", "--untracked-files=no")
    return f"{revision}{' (dirty)' if dirty else ''}"


def main(argv: list[str] | None = None) -> int:
    """Parse the command line, run the emission diff and return its exit code."""
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    run = sub.add_parser("run", help="compare a base and a head compiler")
    run.add_argument("--base", help="base commit; its clc is built in a scratch worktree")
    run.add_argument("--base-clc", type=Path, help="an already built base clc")
    run.add_argument("--head-clc", type=Path, default=Path("target/debug/clc"))
    run.add_argument("--root", type=Path, default=Path.cwd())
    run.add_argument("--work", type=Path, default=Path("build/tmp/emission"))
    run.add_argument("--profiles", nargs="+", default=list(PROFILES), choices=PROFILES)
    run.add_argument(
        "--ignore-line-directives",
        action="store_true",
        help="ignore lines starting with '#line ' when comparing emitted C",
    )
    args = parser.parse_args(argv)

    root = args.root.resolve()
    work = (root / args.work).resolve() if not args.work.is_absolute() else args.work
    work.mkdir(parents=True, exist_ok=True)
    try:
        if args.base_clc:
            base_clc, base_label = args.base_clc.resolve(), str(args.base_clc)
        elif args.base:
            commit = resolve_commit(args.base, root)
            cached = work / commit / "base-clc"
            base_clc = cached if cached.is_file() else build_base(root, commit, work / commit)
            base_label = commit
        else:
            print("emission-diff: pass --base <commit> or --base-clc <path>", file=sys.stderr)
            return 2
    except (ValueError, subprocess.CalledProcessError) as error:
        print(f"emission-diff: {error}", file=sys.stderr)
        return 2
    head_clc = (root / args.head_clc).resolve() if not args.head_clc.is_absolute() else args.head_clc
    if not head_clc.is_file():
        print(f"emission-diff: no head compiler at {head_clc}", file=sys.stderr)
        return 2
    uncovered = uncovered_directories(root)
    if uncovered:
        print(f"emission-diff: no .clo input in {', '.join(uncovered)}", file=sys.stderr)
        return 2
    inputs = enumerate_inputs(root)
    jobs = plan_jobs(root, inputs, args.profiles)
    # Each run writes into its own output directory, so concurrent runs cannot
    # read each other's files.
    outputs = Path(tempfile.mkdtemp(prefix="outputs-", dir=work))
    try:
        report = diff_all(
            base_clc, head_clc, root, jobs, outputs, ignore_line_directives=args.ignore_line_directives
        )
    finally:
        shutil.rmtree(outputs, ignore_errors=True)
    print_report(
        report,
        base_clc,
        head_clc,
        base_label,
        head_label(root),
        ignore_line_directives=args.ignore_line_directives,
    )
    return report.exit_code()


if __name__ == "__main__":
    sys.exit(main())
