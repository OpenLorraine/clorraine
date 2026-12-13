"""Unit tests for the vbcc target-size guard.

The harness links the same hosted-amiga C with the SDK's vbcc as well as with
GCC, records the linked vbcc text section, and refuses to compare documents
whose vbcc identity or flags differ or are unknown. The tests use synthetic
result documents and mocked build seams; they do not invoke the SDK toolchain.
"""

from __future__ import annotations

import argparse
import contextlib
import copy
import io
import json
import sys
import tempfile
import unittest
from unittest import mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import bench  # noqa: E402

VBCC_IDENTITY = "vc vbcc vasm vlink aos68k fingerprint"
VBCC_FLAGS = "+/opt/amiga/bin/aos68k -c99 -O2 -cpu=68000 -lamiga -lmieee"


def make_entry(*, text: int, vbcc_text, instructions: int = 1000, c_bytes: int = 1000) -> dict:
    """Build one benchmark entry with flat metrics apart from the two text sizes."""
    return {
        "c_bytes": c_bytes,
        "c_lines": 1,
        "host_c_bytes": c_bytes,
        "host_c_lines": 1,
        "host_debug_bytes": 1,
        "host_release_bytes": 1,
        "host_debug_ns": 1,
        "host_release_ns": 1,
        "host_release_median_ns": 1,
        "host_release_net_ns": 1,
        "m68k_debug": {"text": text, "data": 1, "bss": 1},
        "m68k_release": {"text": text, "data": 1, "bss": 1},
        "vbcc_release": {"text": vbcc_text, "data": 1, "bss": 1},
        "instructions_raw": instructions,
        "instructions_net": instructions,
        "output_sha256": "sieve: 1\n",
    }


def make_document(
    *,
    label: str,
    matrix_vbcc=10000,
    sieve_vbcc=5000,
    text: int = 1000,
    vbcc: str = VBCC_IDENTITY,
    vbcc_flags: str = VBCC_FLAGS,
) -> dict:
    """Build a schema-complete synthetic result document with the vbcc fields."""
    return {
        "schema": 1,
        "label": label,
        "compiler": {"git": "test", "sha256": "test", "path": "test", "version": "test"},
        "harness_git": "test",
        "toolchain": {
            "host_cc": "same",
            "m68k_gcc": "same",
            "vamos": "same",
            "python": "3",
            "vbcc": vbcc,
        },
        "runs": 1,
        "profiles": {"host": "host", "m68k": "hosted-amiga"},
        "flags": {
            "host_debug": "x",
            "host_release": "x",
            "m68k_debug": "x",
            "m68k_release": "x",
            "vbcc_release": vbcc_flags,
        },
        "calibration": {"instructions": 10, "host_release_ns": 1},
        "benchmarks": {
            "sieve": make_entry(text=text, vbcc_text=sieve_vbcc),
            "matrix": make_entry(text=text, vbcc_text=matrix_vbcc),
        },
    }


def digits(line: str) -> str:
    """Drop thousands separators so a size reads the same either way."""
    return line.replace(",", "").replace("_", "")


class CompareCase(unittest.TestCase):
    """Run the comparator on two documents and keep its stdout."""

    def compare(self, base: dict, head: dict, require: list[str] | None = None) -> int:
        """Write both documents, run the comparator, and keep its stdout."""
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        base_path = Path(temp.name) / "base.json"
        head_path = Path(temp.name) / "head.json"
        base_path.write_text(json.dumps(base), encoding="utf-8")
        head_path.write_text(json.dumps(head), encoding="utf-8")
        args = argparse.Namespace(
            base=str(base_path),
            head=str(head_path),
            require=require or [],
        )
        self.output = io.StringIO()
        with contextlib.redirect_stdout(self.output):
            return bench.command_compare(args)

    def result(self, base: dict, head: dict, require: list[str] | None = None) -> tuple[int, str]:
        """Return the exit code and the captured comparison output."""
        code = self.compare(base, head, require)
        return code, self.output.getvalue()


class VbccThresholdTests(CompareCase):
    """Only the linked vbcc text changes between otherwise matched documents."""

    def test_a_one_percent_growth_passes(self) -> None:
        base = make_document(label="base", matrix_vbcc=10000)
        head = make_document(label="head", matrix_vbcc=10100)
        code, output = self.result(base, head)
        self.assertEqual(code, 0, output)
        self.assertNotIn("FAILED", output)

    def test_one_byte_past_one_percent_fails_naming_fixture_and_sizes(self) -> None:
        base = make_document(label="base", matrix_vbcc=10000)
        head = make_document(label="head", matrix_vbcc=10101)
        code, output = self.result(base, head)
        self.assertEqual(code, 1, output)
        self.assertIn("compare: FAILED", output)
        failures = output.split("compare: FAILED", 1)[1]
        lines = [
            line for line in failures.splitlines()
            if "matrix" in line and "vbcc" in line
        ]
        self.assertTrue(lines, output)
        self.assertTrue(
            any("10000" in digits(line) and "10101" in digits(line) for line in lines),
            output,
        )
        self.assertFalse(
            any("sieve" in line and "vbcc" in line for line in failures.splitlines()),
            output,
        )

    def test_the_bound_is_per_fixture(self) -> None:
        base = make_document(label="base", matrix_vbcc=10000, sieve_vbcc=5000)
        head = make_document(label="head", matrix_vbcc=9000, sieve_vbcc=5051)
        code, output = self.result(base, head)
        self.assertEqual(code, 1, output)
        failures = output.split("compare: FAILED", 1)[1]
        self.assertTrue(
            any(
                "sieve" in line and "vbcc" in line
                and "5000" in digits(line) and "5051" in digits(line)
                for line in failures.splitlines()
            ),
            output,
        )

    def test_the_bound_uses_integer_products(self) -> None:
        base = make_document(label="base", matrix_vbcc=100, sieve_vbcc=300)
        head = make_document(label="head", matrix_vbcc=101, sieve_vbcc=303)
        code, output = self.result(base, head)
        self.assertEqual(code, 0, output)
        head = make_document(label="head", matrix_vbcc=102, sieve_vbcc=303)
        code, output = self.result(base, head)
        self.assertEqual(code, 1, output)

    def test_a_shrink_passes(self) -> None:
        base = make_document(label="base", matrix_vbcc=10000)
        head = make_document(label="head", matrix_vbcc=8000)
        self.assertEqual(self.compare(base, head), 0)

    def test_the_table_shows_the_vbcc_column(self) -> None:
        base = make_document(label="base", matrix_vbcc=10000)
        head = make_document(label="head", matrix_vbcc=10050)
        code, output = self.result(base, head)
        self.assertEqual(code, 0, output)
        self.assertIn("vbcc", output)


class VbccInvalidValueTests(CompareCase):
    """A missing or non-positive-integer vbcc text is a failure, never a crash."""

    INVALID = {
        "zero": 0,
        "negative": -5,
        "boolean": True,
        "fractional": 10000.5,
        "string": "10000",
    }

    def check_fails_for_matrix(self, base: dict, head: dict) -> None:
        """Assert a clean failure that names the matrix fixture."""
        code, output = self.result(base, head)
        self.assertEqual(code, 1, output)
        self.assertIn("compare: FAILED", output)
        failures = output.split("compare: FAILED", 1)[1]
        self.assertTrue(
            any("matrix" in line for line in failures.splitlines()),
            output,
        )

    def test_invalid_values_fail_on_either_or_both_sides(self) -> None:
        for kind, value in self.INVALID.items():
            for side in ("base", "head", "both"):
                with self.subTest(kind=kind, side=side):
                    base = make_document(label="base")
                    head = make_document(label="head")
                    if side in ("base", "both"):
                        base["benchmarks"]["matrix"]["vbcc_release"]["text"] = value
                    if side in ("head", "both"):
                        head["benchmarks"]["matrix"]["vbcc_release"]["text"] = value
                    self.check_fails_for_matrix(base, head)

    def test_an_absent_text_fails_on_either_or_both_sides(self) -> None:
        for side in ("base", "head", "both"):
            with self.subTest(side=side):
                base = make_document(label="base")
                head = make_document(label="head")
                if side in ("base", "both"):
                    del base["benchmarks"]["matrix"]["vbcc_release"]["text"]
                if side in ("head", "both"):
                    del head["benchmarks"]["matrix"]["vbcc_release"]["text"]
                self.check_fails_for_matrix(base, head)

    def test_an_absent_section_fails_on_either_or_both_sides(self) -> None:
        for side in ("base", "head", "both"):
            with self.subTest(side=side):
                base = make_document(label="base")
                head = make_document(label="head")
                if side in ("base", "both"):
                    del base["benchmarks"]["matrix"]["vbcc_release"]
                if side in ("head", "both"):
                    del head["benchmarks"]["matrix"]["vbcc_release"]
                self.check_fails_for_matrix(base, head)


class VbccIdentityTests(CompareCase):
    """The vbcc toolchain identity and flags must be known and equal."""

    MISSING = {"absent": None, "empty": "", "blank": "   ", "unknown": "unknown"}

    def apply(self, document: dict, section: str, key: str, value) -> None:
        """Set or delete one identity field."""
        if value is None:
            del document[section][key]
        else:
            document[section][key] = value

    def check_regenerate(self, section: str, key: str) -> None:
        """Every missing form on every side asks for regeneration."""
        for kind, value in self.MISSING.items():
            for side in ("base", "head", "both"):
                with self.subTest(field=f"{section}.{key}", kind=kind, side=side):
                    base = make_document(label="base")
                    head = make_document(label="head")
                    if side in ("base", "both"):
                        self.apply(base, section, key, value)
                    if side in ("head", "both"):
                        self.apply(head, section, key, value)
                    with self.assertRaises(bench.HarnessError) as caught:
                        self.compare(base, head)
                    message = str(caught.exception)
                    self.assertIn("regenerate", message.lower())
                    self.assertIn(section, message)
                    self.assertIn(key, message)

    def test_unknown_vbcc_identity_asks_for_regeneration(self) -> None:
        self.check_regenerate("toolchain", "vbcc")

    def test_unknown_vbcc_flags_ask_for_regeneration(self) -> None:
        self.check_regenerate("flags", "vbcc_release")

    def test_a_changed_vbcc_identity_refuses_comparison(self) -> None:
        base = make_document(label="base")
        head = make_document(label="head", vbcc=VBCC_IDENTITY + " changed")
        with self.assertRaises(bench.HarnessError) as caught:
            self.compare(base, head)
        self.assertTrue(str(caught.exception).startswith("cannot compare"))

    def test_changed_vbcc_flags_refuse_comparison(self) -> None:
        base = make_document(label="base")
        head = make_document(label="head", vbcc_flags=VBCC_FLAGS + " -size")
        with self.assertRaises(bench.HarnessError) as caught:
            self.compare(base, head)
        self.assertTrue(str(caught.exception).startswith("cannot compare"))

    def test_matched_known_identity_compares(self) -> None:
        base = make_document(label="base")
        head = make_document(label="head")
        self.assertEqual(self.compare(copy.deepcopy(base), head), 0)


class GccGateTests(CompareCase):
    """The GCC text gate keeps reading the GCC release section only."""

    def test_met_gcc_text_requirement_with_flat_vbcc(self) -> None:
        base = make_document(label="base", text=1000)
        head = make_document(label="head", text=960)
        self.assertEqual(self.compare(base, head, ["matrix:text:3"]), 0)

    def test_vbcc_shrink_does_not_satisfy_the_gcc_requirement(self) -> None:
        base = make_document(label="base", text=1000, matrix_vbcc=10000)
        head = make_document(label="head", text=990, matrix_vbcc=5000)
        code, output = self.result(base, head, ["matrix:text:3"])
        self.assertEqual(code, 1, output)
        self.assertIn("matrix: text -1.0% misses the required -3%", output)

    def test_met_gcc_requirement_does_not_excuse_vbcc_growth(self) -> None:
        base = make_document(label="base", text=1000, matrix_vbcc=10000)
        head = make_document(label="head", text=960, matrix_vbcc=10101)
        code, output = self.result(base, head, ["matrix:text:3"])
        self.assertEqual(code, 1, output)
        failures = output.split("compare: FAILED", 1)[1]
        self.assertTrue(
            any(
                "matrix" in line and "vbcc" in line
                and "10000" in digits(line) and "10101" in digits(line)
                for line in failures.splitlines()
            ),
            output,
        )

    def test_gcc_text_regression_still_fails_with_flat_vbcc(self) -> None:
        base = make_document(label="base", text=1000)
        head = make_document(label="head", text=1100)
        self.assertEqual(self.compare(base, head), 1)


class VbccBuildTests(unittest.TestCase):
    """The harness links the hosted-amiga C with vbcc and records its text."""

    def test_vbcc_release_flags(self) -> None:
        self.assertEqual(bench.VBCC_LIBS, ["-lamiga", "-lmieee"])
        self.assertTrue(bench.VBCC_RELEASE[0].startswith("+"), bench.VBCC_RELEASE)
        self.assertTrue(bench.VBCC_RELEASE[0].endswith("aos68k"), bench.VBCC_RELEASE)
        self.assertEqual(
            bench.VBCC_RELEASE[1:],
            ["-c99", "-O2", "-cpu=68000", "-I/opt/amiga/m68k-amigaos/ndk-include"],
        )

    def test_vbcc_toolchain_is_provided(self) -> None:
        self.assertTrue(callable(bench.vbcc_toolchain))

    def test_measure_counts_only_the_linked_vbcc_text(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            builds: list[tuple[list[str], object]] = []

            def fake_emit(clc, profile, source, output: Path) -> None:
                output.write_text("/* c */\n", encoding="utf-8")

            def fake_build(argv: list[str], timeout=None, cwd=None) -> None:
                builds.append((list(argv), timeout))
                binary = Path(argv[argv.index("-o") + 1])
                binary.write_bytes(b"0123456789")

            def fake_size(path) -> dict:
                name = Path(path).name
                if name == "amiga-vbcc":
                    return {"text": 7000, "data": 70, "bss": 7}
                if name == "amiga-release":
                    return {"text": 3000, "data": 30, "bss": 3}
                return {"text": 9000, "data": 90, "bss": 9}

            (root / "amiga.c").write_text("/* c */\n", encoding="utf-8")
            (root / "host.c").write_text("/* c */\n", encoding="utf-8")
            expected = "x\n"
            with mock.patch.object(bench, "emit", side_effect=fake_emit), \
                 mock.patch.object(bench, "build_step", side_effect=fake_build), \
                 mock.patch.object(bench, "run_host", return_value=expected), \
                 mock.patch.object(bench, "run_vamos", return_value=expected), \
                 mock.patch.object(bench, "time_host", return_value=(1, 1)), \
                 mock.patch.object(bench, "size_sections", side_effect=fake_size), \
                 mock.patch.object(bench, "binary_bytes", return_value=10), \
                 mock.patch.object(bench, "trace_vamos", return_value=(expected, 10)), \
                 mock.patch.object(bench, "expected_output", return_value=expected):
                result = bench.measure(Path("clc"), "calibration", root, 1, False)

            vbcc_builds = [entry for entry in builds if entry[0][0] == "vc"]
            self.assertEqual(len(vbcc_builds), 1, builds)
            argv, timeout = vbcc_builds[0]
            self.assertEqual(
                argv,
                [
                    "vc",
                    *bench.VBCC_RELEASE,
                    "-o",
                    str(root / "amiga-vbcc"),
                    str(root / "amiga.c"),
                    *bench.VBCC_LIBS,
                ],
            )
            self.assertEqual(timeout, bench.M68K_BUILD_TIMEOUT)

        self.assertEqual(result["vbcc_release"], {"text": 7000, "data": 70, "bss": 7})
        self.assertEqual(result["m68k_release"], {"text": 3000, "data": 30, "bss": 3})


if __name__ == "__main__":
    unittest.main()
