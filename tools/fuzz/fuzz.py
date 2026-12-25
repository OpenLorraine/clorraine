#!/usr/bin/env python3
"""Deterministic grammar-based differential fuzzer for Clorraine.

The harness generates accepted programs from a small typed template grammar,
compiles and runs them on the host and, for a fixed subset, on
`hosted-amiga` under `vamos`, and builds the host programs under
AddressSanitizer and UndefinedBehaviorSanitizer. A committed seed set carries
golden outputs (or a fault line) so a shared wrong value is visible even when
host and target agree.

Design rules:

* Every choice comes from a SHA-256 digest of `(seed, index, label)`. No
  `random`, hash order, filesystem order, environment value, or clock reaches
  the generated source.
* All scratch output stays under `build/fuzz/` or the system temporary
  directory. Successfully run cases are removed; a failure retains its source,
  emitted C, and logs under `build/fuzz/failures/`.
* Every child has a timeout. Timeouts only bound a hang; pass/fail never
  depends on wall-clock performance.
* Tools are invoked through argument lists, never a shell.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import resource
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

# ---------------------------------------------------------------------------
# Paths and constants
# ---------------------------------------------------------------------------

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
SEEDS_DIR = HERE / "seeds"
FUZZ_BUILD = ROOT / "build" / "fuzz"
DEFAULT_CLC = ROOT / "target" / "debug" / "clc"

CC = "cc"
AMIGA_CC = "m68k-amigaos-gcc"
VAMOS = "vamos"

HOST_FLAGS = ["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror"]
AMIGA_FLAGS = [
    "-std=c99",
    "-mcrt=nix20",
    "-m68000",
    "-fwrapv",
    "-O0",
    "-g",
    "-Wall",
    "-Wextra",
    "-Werror",
]
SANITIZER_FLAGS = [
    "-fsanitize=address,undefined",
    "-fno-sanitize-recover=all",
    "-no-pie",
]

ASAN_OPTIONS = "detect_leaks=1:symbolize=0:detect_stack_use_after_return=1"

COMPILER_TIMEOUT = 60
BUILD_TIMEOUT = 120
HOST_RUN_TIMEOUT = 30
SANITIZER_RUN_TIMEOUT = 60
AMIGA_RUN_TIMEOUT = 120

FAULT_PATTERN = re.compile(r"^error [A-Z0-9]+:")

# Failure classes.
INVALID_C = "invalid-c"
DIVERGENCE = "divergence"
SANITIZER = "sanitizer"
CRASH = "crash"
HANG = "hang"
COMPILER_REJECTED = "compiler-rejected"
INTERNAL = "internal"
GOLDEN_MISMATCH = "golden-mismatch"
HARNESS = "harness"


class HarnessError(Exception):
    """The harness itself failed; this is not a compiler finding."""


class CaseFailure(Exception):
    """One generated or seed case failed its oracle."""

    def __init__(self, kind: str, detail: str):
        super().__init__(detail)
        self.kind = kind
        self.detail = detail


# ---------------------------------------------------------------------------
# Deterministic decisions and text helpers
# ---------------------------------------------------------------------------


def decide(seed: int, index: int, label: str, modulus: int) -> int:
    """A deterministic integer in `[0, modulus)` for one choice.

    The digest is stable across Python versions and machines; it is the only
    entropy source in the generator.
    """
    if modulus <= 0:
        raise HarnessError(f"invalid decision modulus {modulus}")
    digest = hashlib.sha256(f"{seed}:{index}:{label}".encode("ascii")).digest()
    return int.from_bytes(digest[:8], "big") % modulus


def normalize(text: str) -> str:
    """Normalizes CRLF and a trailing newline for an output comparison."""
    return text.replace("\r\n", "\n").replace("\r", "\n").rstrip("\n")


def fault_line(text: str) -> str | None:
    """The first compiler fault line in `text`, normalized, or `None`."""
    for line in normalize(text).splitlines():
        if FAULT_PATTERN.match(line):
            return line
    return None


def _core_limit() -> None:
    """Disables core files in a child process."""
    try:
        resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    except (ValueError, OSError):
        pass


def non_negative(value: str) -> int:
    """An argparse type that rejects a negative seed or count."""
    parsed = int(value)
    if parsed < 0:
        raise argparse.ArgumentTypeError("must be non-negative")
    return parsed


def positive(value: str) -> int:
    """An argparse type for a count that has to select something."""
    parsed = int(value)
    if parsed < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return parsed


# ---------------------------------------------------------------------------
# Generator
# ---------------------------------------------------------------------------


def _narrow(seed: int) -> str:
    a = 1 + decide(seed, 1, "narrow-a", 250)
    b = 1 + decide(seed, 2, "narrow-b", 250)
    shift = 1 + decide(seed, 3, "narrow-shift", 7)
    return f"""module fuzz.S{seed};
import {{ println }} from std.io;

const A: i32 = i32(u8({a}) + u8({b}));
const B: i32 = i32(u16({a}) * u16({b}));

func main(): i32 {{
    println($"v: {{A}} {{B}} {{i32(u8({a}) * u8({b}))}} {{i32(u8({a}) << {shift})}}");
    return 0;
}}
"""


def _fill(seed: int) -> str:
    extent = 4 + decide(seed, 1, "fill-extent", 4)
    index = decide(seed, 2, "fill-index", 8)
    value = 1 + decide(seed, 3, "fill-value", 200)
    kind = decide(seed, 4, "fill-kind", 3)
    if kind == 0:
        fill = f"u8({value})"
    elif kind == 1:
        fill = f"u8({value}) + u8({value})"
    else:
        fill = f"u8({value}) << 1"
    return f"""module fuzz.S{seed};
import {{ println }} from std.io;

func main(): i32 {{
    let src: u8[8] = [1, 2, 3, 4, 5, 6, 7];
    let a: u8[{extent}] = [; {fill}];
    let b: u8[{extent}] = [; src[{index}]];
    println($"v: {{i32(a[0])}} {{i32(a[{extent - 1}])}} {{i32(b[0])}} {{i32(b[{extent - 1}])}}");
    return 0;
}}
"""


def _enum(seed: int) -> str:
    a = decide(seed, 1, "enum-a", 100)
    c = 130 + decide(seed, 2, "enum-c", 100)
    return f"""module fuzz.S{seed};
import {{ println }} from std.io;

enum E: u8 {{ A = {a}, B, C = {c} }}

func main(): i32 {{
    let x: E = E.B;
    println($"v: {{i32(E.A)}} {{i32(E.B)}} {{i32(E.C)}} {{i32(x)}}");
    return 0;
}}
"""


def _float(seed: int) -> str:
    n = 2 + decide(seed, 1, "float-n", 6)
    half = 1 + decide(seed, 2, "float-half", 9)
    return f"""module fuzz.S{seed};
import {{ println }} from std.io;

const A: f32 = f32({n}.{half});
const N: usize = usize(f32({n})) + 1;

func main(): i32 {{
    let a: u8[N] = [; 0];
    println($"v: {{sizeof(u8[N])}} {{i32(N)}} {{i32(A)}} {{i32(a[0])}}");
    return 0;
}}
"""


def _shift(seed: int) -> str:
    value = 1 + decide(seed, 1, "shift-value", 250)
    divisor = 1 + decide(seed, 2, "shift-divisor", 250)
    count = 1 + decide(seed, 3, "shift-count", 7)
    return f"""module fuzz.S{seed};
import {{ println }} from std.io;

func main(): i32 {{
    let a: u8 = u8({value}) / (u8({divisor}) >> 8);
    let b: u8 = u8({value}) << {count};
    let c: u8 = u8({value}) >> {count};
    println($"v: {{i32(a)}} {{i32(b)}} {{i32(c)}}");
    return 0;
}}
"""


def _struct_loop(seed: int) -> str:
    a = 1 + decide(seed, 1, "struct-a", 200)
    x = decide(seed, 2, "struct-x", 20)
    y = decide(seed, 3, "struct-y", 20)
    z = decide(seed, 4, "struct-z", 20)
    return f"""module fuzz.S{seed};
import {{ println }} from std.io;

struct S {{ a: u8; b: i32[3]; }}

func main(): i32 {{
    let s: S = S {{ a: {a}, b: [{x}, {y}, {z}] }};
    let i: i32 = 0;
    let sum: i32 = 0;
    while (i < 6) {{
        sum = sum + s.b[i % 3];
        i = i + 1;
    }}
    println($"v: {{i32(s.a)}} {{sum}} {{i}}");
    return 0;
}}
"""


@dataclass(frozen=True)
class Generated:
    """A generated program with the output its effects must produce."""

    source: str
    expected_stdout: str


def _i32(value: int) -> int:
    """Wraps `value` to a signed 32-bit integer, as `-fwrapv` arithmetic does."""
    value &= 0xFFFFFFFF
    return value - 0x1_0000_0000 if value & 0x8000_0000 else value


def _calls(seed: int) -> Generated:
    """Calls whose arguments print: arguments run left to right, inner calls
    before the call that uses them, and template placeholders in order."""
    a, b, c, d, e = (decide(seed, i, f"calls-{i}", 90) for i in range(1, 6))
    k1 = 1 + decide(seed, 6, "calls-k1", 9)
    k2 = 1 + decide(seed, 7, "calls-k2", 9)
    nested = decide(seed, 8, "calls-shape", 2) == 0
    if nested:
        expr = f"combine(tick(1, {a}), tick(2, {b}), tick(3, combine(tick(4, {c}), tick(5, {d}), {e})))"
        order = [1, 2, 4, 5, 3]
        inner = _i32(c * k1 + d * k2 + e)
        value = _i32(a * k1 + b * k2 + inner)
    else:
        expr = f"combine(tick(1, combine(tick(2, {a}), {b}, tick(3, {c}))), tick(4, {d}), tick(5, {e}))"
        order = [2, 3, 1, 4, 5]
        inner = _i32(a * k1 + b * k2 + c)
        value = _i32(inner * k1 + d * k2 + e)
    source = f"""module fuzz.S{seed};
import {{ println }} from std.io;

func tick(tag: i32, v: i32): i32 {{
    println($"t{{tag}}");
    return v;
}}

func combine(a: i32, b: i32, c: i32): i32 {{
    return a * {k1} + b * {k2} + c;
}}

func main(): i32 {{
    let r: i32 = {expr};
    println($"v: {{r}} {{tick(6, {a})}} {{tick(7, {b})}}");
    return 0;
}}
"""
    lines = [f"t{tag}" for tag in order] + ["t6", "t7", f"v: {value} {a} {b}"]
    return Generated(source, "\n".join(lines) + "\n")


def _drops(seed: int) -> Generated:
    """`defer` bodies run in reverse order at their scope's end, and an owned
    `String` moves into a callee or another binding without a second release."""
    word = ["amiga", "paula", "denise", "agnus", "gary"][decide(seed, 1, "drops-word", 5)]
    inner = decide(seed, 2, "drops-inner", 2) == 0
    moved = decide(seed, 3, "drops-move", 2) == 0
    body = []
    expected = []
    body.append('    defer { println("d1"); }')
    if inner:
        body.append('    {')
        body.append('        defer { println("d2"); }')
        body.append('        println("in");')
        body.append('    }')
        expected += ["in", "d2"]
    body.append(f'    let s: String = stringOf("{word}");')
    if moved:
        body.append('    let t: String = s;')
        body.append('    show(t);')
    else:
        body.append('    show(s);')
    expected.append(f"show {word}")
    body.append('    defer { println("d3"); }')
    body.append('    println("end");')
    expected += ["end", "d3", "d1"]
    source = f"""module fuzz.S{seed};
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;

func show(take s: String): void {{
    println($"show {{s}}");
}}

func main(): i32 {{
{chr(10).join(body)}
    return 0;
}}
"""
    return Generated(source, "\n".join(expected) + "\n")


def _generics(seed: int) -> Generated:
    """Generic functions and structs at several instances."""
    a, b, c, d = (decide(seed, i, f"gen-{i}", 100) for i in range(1, 5))
    e = decide(seed, 5, "gen-e", 250)
    f = decide(seed, 6, "gen-f", 250)
    flag = decide(seed, 7, "gen-flag", 2) == 0
    source = f"""module fuzz.S{seed};
import {{ println }} from std.io;

struct P<T> {{ x: T; y: T; }}

func pick<T>(c: bool, a: T, b: T): T {{
    if (c) {{
        return a;
    }}
    return b;
}}

func swap<T>(p: P<T>): P<T> {{
    return P<T> {{ x: p.y, y: p.x }};
}}

func main(): i32 {{
    let p: P<i32> = swap(P<i32> {{ x: {a}, y: {b} }});
    let q: P<u8> = swap(P<u8> {{ x: u8({e}), y: u8({f}) }});
    println($"v: {{p.x}} {{p.y}} {{pick({str(flag).lower()}, {c}, {d})}} {{i32(q.x)}} {{i32(pick({str(not flag).lower()}, q.x, q.y))}}");
    return 0;
}}
"""
    picked = c if flag else d
    # `q` is the swapped pair, so q.x is `f` and q.y is `e`.
    picked_u8 = f if not flag else e
    return Generated(source, f"v: {b} {a} {picked} {f} {picked_u8}\n")


def _module_data(seed: int) -> Generated:
    """Module-level data initialized in dependency order and updated by main."""
    a = 1 + decide(seed, 1, "mod-a", 50)
    b = decide(seed, 2, "mod-b", 50)
    i = decide(seed, 3, "mod-i", 4)
    source = f"""module fuzz.S{seed};
import {{ println }} from std.io;

const K: i32 = {a};
let table: i32[4] = [K, K + 1, K * 2, {b}];
let total: i32 = table[0] + table[3];

func bump(n: i32): void {{
    table[{i}] = table[{i}] + n;
}}

func main(): i32 {{
    let t: i32 = total;
    bump(t);
    println($"v: {{table[0]}} {{table[1]}} {{table[2]}} {{table[3]}} {{total}}");
    return 0;
}}
"""
    table = [a, a + 1, a * 2, b]
    total = table[0] + table[3]
    table[i] += total
    return Generated(source, f"v: {table[0]} {table[1]} {table[2]} {table[3]} {total}\n")


# Names that are ordinary Clorraine identifiers but C keywords, C library
# names, or names the AmigaOS headers and the runtime declare. The names of
# the standard library's own `ffi` functions (`Open`, `Read`, `Write`,
# `Close`) are left out while a user function of that name still captures the
# library's call (issue #238).
C_NAMES = [
    "int", "char", "long", "short", "unsigned", "signed", "double", "float",
    "auto", "register", "extern", "typedef", "union", "goto", "inline",
    "restrict", "printf", "malloc", "free", "exit", "errno", "abs", "memcpy",
    "strlen", "stdout", "EOF", "NULL", "BYTE", "LONG", "ULONG", "BOOL", "TRUE",
    "FALSE", "Delay", "Lock", "SysBase", "DOSBase", "Signal",
    "longjmp", "setjmp", "jmp_buf", "cl_trap", "cl_panic",
]


def _identifiers(seed: int) -> Generated:
    """C keywords and library or runtime names used as Clorraine names: the
    emitter must rename every one that would collide in C."""
    names = []
    for index in range(5):
        name = C_NAMES[decide(seed, index + 1, f"id-{index}", len(C_NAMES))]
        while name in names:
            name = C_NAMES[(C_NAMES.index(name) + 1) % len(C_NAMES)]
        names.append(name)
    fn, param, local, field, ty = names
    value = 1 + decide(seed, 6, "id-value", 100)
    source = f"""module fuzz.S{seed};
import {{ println }} from std.io;

struct {ty} {{ {field}: i32; }}

func {fn}({param}: i32): i32 {{
    let {local}: i32 = {param} * 2;
    return {local} + 1;
}}

func main(): i32 {{
    let box: {ty} = {ty} {{ {field}: {fn}({value}) }};
    println($"v: {{box.{field}}}");
    return 0;
}}
"""
    return Generated(source, f"v: {value * 2 + 1}\n")


def _lambdas(seed: int) -> Generated:
    """A capture-less lambda as a function value and a capturing closure
    invoked inline that writes a borrowed local."""
    k = 1 + decide(seed, 1, "lam-k", 9)
    m = decide(seed, 2, "lam-m", 50)
    a = decide(seed, 3, "lam-a", 50)
    b = decide(seed, 4, "lam-b", 50)
    source = f"""module fuzz.S{seed};
import {{ println }} from std.io;

func apply(f: func(i32): i32, v: i32): i32 {{
    return f(v);
}}

func main(): i32 {{
    let f: func(i32): i32 = (x: i32) => x * {k} + {m};
    let counter: i32 = {a};
    ([borrow counter] (n: i32) => {{ counter = counter + n; }})({b});
    println($"v: {{f({b})}} {{apply(f, {a})}} {{counter}}");
    return 0;
}}
"""
    return Generated(source, f"v: {b * k + m} {a * k + m} {a + b}\n")


GENERATORS = [
    _narrow, _fill, _enum, _float, _shift, _struct_loop,
    _calls, _drops, _generics, _module_data, _identifiers, _lambdas,
]


def family_of(seed: int) -> int:
    """The index in `GENERATORS` of the family that generates `seed`."""
    return decide(seed, 0, "family", len(GENERATORS))


def family_representatives(seed_start: int) -> list[int]:
    """The first seed at or after `seed_start` of every family, so a bounded
    run can put each family under the sanitizers and on the target."""
    found: dict[int, int] = {}
    seed = seed_start
    while len(found) < len(GENERATORS):
        found.setdefault(family_of(seed), seed)
        seed += 1
    return sorted(found.values())


def generate_case(seed: int) -> tuple[str, str | None]:
    """Generates one accepted program for `seed` and the stdout its effects
    must produce, or `None` when only the host, sanitizer, and target legs
    must agree."""
    generated = GENERATORS[family_of(seed)](seed)
    if isinstance(generated, Generated):
        # Compared like a committed seed's golden: normalized once here.
        return generated.source, normalize(generated.expected_stdout)
    return generated, None


def generate_program(seed: int) -> str:
    """Generates one accepted program for `seed`."""
    return generate_case(seed)[0]


# ---------------------------------------------------------------------------
# Seeds
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Seed:
    """One committed seed and its oracle."""

    name: str
    source: str
    expected_stdout: str | None
    expected_fault: str | None


def load_seeds(directory: Path = SEEDS_DIR) -> list[Seed]:
    """Loads the committed seeds in filename order."""
    seeds: list[Seed] = []
    for path in sorted(directory.glob("*.clo")):
        name = path.stem
        stdout_path = directory / f"{name}.expected.txt"
        fault_path = directory / f"{name}.expected-fault.txt"
        if stdout_path.exists() == fault_path.exists():
            raise HarnessError(
                f"seed {name} must have exactly one of .expected.txt and .expected-fault.txt"
            )
        source = path.read_text(encoding="utf-8")
        if stdout_path.exists():
            seeds.append(
                Seed(
                    name=name,
                    source=source,
                    expected_stdout=normalize(stdout_path.read_text(encoding="utf-8")),
                    expected_fault=None,
                )
            )
        else:
            seeds.append(
                Seed(
                    name=name,
                    source=source,
                    expected_stdout=None,
                    expected_fault=normalize(fault_path.read_text(encoding="utf-8")).strip(),
                )
            )
    if not seeds:
        raise HarnessError(f"no seeds found in {directory}")
    return seeds


# ---------------------------------------------------------------------------
# Command helpers
# ---------------------------------------------------------------------------


def confined_workdir(value: str | None) -> Path:
    """Resolves and creates the scratch directory under an allowed root."""
    candidate = Path(value).resolve() if value else FUZZ_BUILD.resolve()
    allowed = [FUZZ_BUILD.resolve(), Path(tempfile.gettempdir()).resolve()]
    if not any(candidate == root or root in candidate.parents for root in allowed):
        raise HarnessError(
            f"work directory must stay under {FUZZ_BUILD} or {tempfile.gettempdir()}: {candidate}"
        )
    candidate.mkdir(parents=True, exist_ok=True)
    return candidate


def run_command(
    command: list[str],
    cwd: Path,
    timeout: int,
    env: dict[str, str] | None = None,
) -> subprocess.CompletedProcess:
    """Runs one child with a timeout and no core file."""
    child_env = os.environ.copy()
    if env:
        child_env.update(env)
    try:
        return subprocess.run(
            command,
            cwd=str(cwd),
            capture_output=True,
            text=True,
            # A program that reads memory it does not own prints bytes that
            # are no text; that is a finding, not an error of the harness.
            errors="backslashreplace",
            timeout=timeout,
            env=child_env,
            preexec_fn=_core_limit,
        )
    except subprocess.TimeoutExpired as error:
        raise CaseFailure(HANG, f"timeout after {error.timeout}s: {' '.join(command)}") from error
    except FileNotFoundError as error:
        raise HarnessError(f"missing tool: {command[0]}") from error


# ---------------------------------------------------------------------------
# Runner
# ---------------------------------------------------------------------------


class Runner:
    """Runs one case over the host, sanitizer, and target legs."""

    def __init__(self, clc: Path, workdir: Path, keep: bool):
        self.clc = clc
        self.workdir = workdir
        self.keep = keep
        self.cases = 0
        self.failures = 0
        self.host_legs = 0
        self.sanitizer_legs = 0
        self.target_legs = 0

    def run_case(
        self,
        name: str,
        source: str,
        expected_stdout: str | None,
        expected_fault: str | None,
        sanitizer: bool,
        target: bool,
    ) -> None:
        """Runs one case and records a failure instead of stopping the run."""
        self.cases += 1
        case_dir = self.workdir / "work" / name
        if case_dir.exists():
            shutil.rmtree(case_dir)
        case_dir.mkdir(parents=True)
        (case_dir / "program.clo").write_text(source, encoding="utf-8")
        try:
            self._run_case(case_dir, expected_stdout, expected_fault, sanitizer, target)
        except CaseFailure as failure:
            self._record(name, case_dir, failure)
        else:
            if not self.keep:
                shutil.rmtree(case_dir)

    def _run_case(
        self,
        case_dir: Path,
        expected_stdout: str | None,
        expected_fault: str | None,
        sanitizer: bool,
        target: bool,
    ) -> None:
        host_c = case_dir / "host.c"
        host_program = self._emit_and_build("host", case_dir, host_c, sanitize=False)
        host_code, host_out, host_err = self._run(
            host_program, case_dir, HOST_RUN_TIMEOUT, label="host-run"
        )
        self.host_legs += 1
        self._check_oracle("host", expected_stdout, expected_fault, host_code, host_out, host_err)

        if sanitizer:
            sanitizer_program = self._emit_and_build(
                "host", case_dir, host_c, sanitize=True, suffix="-san"
            )
            code, out, err = self._run(
                sanitizer_program,
                case_dir,
                SANITIZER_RUN_TIMEOUT,
                env={
                    "ASAN_OPTIONS": ASAN_OPTIONS,
                    "UBSAN_OPTIONS": "print_stacktrace=0",
                },
                label="sanitizer-run",
            )
            self.sanitizer_legs += 1
            if expected_fault is not None:
                line = fault_line(err)
                if line != expected_fault:
                    if self._sanitizer_report(err) or self._sanitizer_report(out):
                        raise CaseFailure(SANITIZER, err or out)
                    raise CaseFailure(
                        GOLDEN_MISMATCH,
                        f"sanitizer fault {line!r} does not match {expected_fault!r}; stderr:\n{err}",
                    )
                if self._sanitizer_report(err):
                    raise CaseFailure(SANITIZER, err)
            else:
                if self._sanitizer_report(err):
                    raise CaseFailure(SANITIZER, err)
                self._check_oracle(
                    "sanitizer", expected_stdout, expected_fault, code, out, err
                )

        if target:
            amiga_c = case_dir / "amiga.c"
            amiga_program = self._emit_and_build(
                "hosted-amiga", case_dir, amiga_c, target_leg=True, suffix="-amiga"
            )
            code, out, err = self._run(
                [VAMOS, str(amiga_program)],
                case_dir,
                AMIGA_RUN_TIMEOUT,
                label="target-run",
            )
            self.target_legs += 1
            if expected_fault is not None:
                line = fault_line(out)
                if line != expected_fault:
                    raise CaseFailure(
                        GOLDEN_MISMATCH,
                        f"target fault {line!r} does not match {expected_fault!r}",
                    )
            else:
                if code != 0:
                    raise CaseFailure(CRASH, f"target exit {code}; stderr:\n{err}")
                if normalize(out) != normalize(host_out):
                    raise CaseFailure(
                        DIVERGENCE,
                        f"target stdout {normalize(out)!r} differs from host {normalize(host_out)!r}",
                    )

    @staticmethod
    def _sanitizer_report(text: str) -> bool:
        """True when a sanitizer report appears in `text`."""
        return (
            "AddressSanitizer" in text
            or "LeakSanitizer" in text
            or "runtime error:" in text
        )

    def _check_oracle(
        self,
        leg: str,
        expected_stdout: str | None,
        expected_fault: str | None,
        code: int,
        out: str,
        err: str,
    ) -> None:
        if expected_fault is not None:
            line = fault_line(err)
            if line != expected_fault:
                raise CaseFailure(
                    GOLDEN_MISMATCH,
                    f"{leg}: fault {line!r} does not match {expected_fault!r}; stderr:\n{err}",
                )
            return
        if expected_stdout is not None:
            if code != 0:
                raise CaseFailure(CRASH, f"{leg}: exit {code}; stderr:\n{err}")
            if normalize(out) != expected_stdout:
                raise CaseFailure(
                    GOLDEN_MISMATCH,
                    f"{leg}: stdout {normalize(out)!r} does not match {expected_stdout!r}",
                )
            return
        if code != 0:
            raise CaseFailure(CRASH, f"{leg}: generated program exited {code}; stderr:\n{err}")

    def _emit_and_build(
        self,
        profile: str,
        case_dir: Path,
        c_path: Path,
        sanitize: bool = False,
        target_leg: bool = False,
        suffix: str = "",
    ) -> Path:
        """Emits and builds one leg, returning the program path."""
        emit_command = [
            str(self.clc),
            "--profile",
            profile,
            "-o",
            str(c_path),
            "program.clo",
        ]
        try:
            emit = run_command(emit_command, case_dir, COMPILER_TIMEOUT)
        except CaseFailure as failure:
            (case_dir / f"emit{suffix}.log").write_text(
                f"command: {' '.join(emit_command)}\n{failure.kind}: {failure.detail}\n",
                encoding="utf-8",
            )
            raise
        (case_dir / f"emit{suffix}.log").write_text(
            f"command: {' '.join(emit_command)}\n"
            f"exit={emit.returncode}\nstdout:\n{emit.stdout}\nstderr:\n{emit.stderr}",
            encoding="utf-8",
        )
        if emit.returncode < 0:
            raise CaseFailure(CRASH, f"the compiler died on signal {-emit.returncode}")
        if emit.returncode != 0:
            if "internal compiler error" in emit.stderr or "panicked" in emit.stderr:
                raise CaseFailure(INTERNAL, emit.stderr)
            raise CaseFailure(COMPILER_REJECTED, emit.stderr)

        program = case_dir / f"program{suffix}"
        if target_leg:
            flags = AMIGA_FLAGS
            link = ["-lamiga", "-lm"]
        else:
            flags = list(HOST_FLAGS)
            if sanitize:
                flags += SANITIZER_FLAGS
            link = []
        command = [AMIGA_CC if target_leg else CC] + flags + ["-o", str(program), str(c_path)] + link
        try:
            build = run_command(command, case_dir, BUILD_TIMEOUT)
        except CaseFailure as failure:
            (case_dir / f"build{suffix}.log").write_text(
                f"command: {' '.join(command)}\n{failure.kind}: {failure.detail}\n",
                encoding="utf-8",
            )
            raise
        (case_dir / f"build{suffix}.log").write_text(
            f"command: {' '.join(command)}\n"
            f"exit={build.returncode}\nstdout:\n{build.stdout}\nstderr:\n{build.stderr}",
            encoding="utf-8",
        )
        if build.returncode != 0:
            raise CaseFailure(INVALID_C, build.stderr)
        return program

    def _run(
        self,
        command: str | list[str],
        case_dir: Path,
        timeout: int,
        env: dict[str, str] | None = None,
        label: str = "run",
    ) -> tuple[int, str, str]:
        argv = command if isinstance(command, list) else [command]
        argv = [str(part) for part in argv]
        try:
            result = run_command(argv, case_dir, timeout, env)
        except CaseFailure as failure:
            (case_dir / f"{label}.log").write_text(
                f"command: {' '.join(argv)}\n{failure.kind}: {failure.detail}\n",
                encoding="utf-8",
            )
            raise
        code = result.returncode
        (case_dir / f"{label}.log").write_text(
            f"command: {' '.join(argv)}\n"
            f"exit={code}\nstdout:\n{result.stdout}\nstderr:\n{result.stderr}",
            encoding="utf-8",
        )
        return code, result.stdout, result.stderr

    def _record(self, name: str, case_dir: Path, failure: CaseFailure) -> None:
        self.failures += 1
        destination = self.workdir / "failures" / f"{failure.kind}-{name}"
        if destination.exists():
            shutil.rmtree(destination)
        shutil.copytree(case_dir, destination)
        summary = {
            "case": name,
            "class": failure.kind,
            "detail": failure.detail,
            "clc": str(self.clc),
            "workdir": str(case_dir),
            "timeouts": {
                "compiler": COMPILER_TIMEOUT,
                "build": BUILD_TIMEOUT,
                "host_run": HOST_RUN_TIMEOUT,
                "sanitizer_run": SANITIZER_RUN_TIMEOUT,
                "target_run": AMIGA_RUN_TIMEOUT,
            },
        }
        (destination / "case.json").write_text(
            json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
        print(f"fuzz: FAIL {failure.kind}: {name} -> {destination}")
        print(f"fuzz:   {failure.detail.splitlines()[0] if failure.detail else ''}")


# ---------------------------------------------------------------------------
# Modes
# ---------------------------------------------------------------------------


def mode_counts(mode: str, count: int | None) -> int:
    if count is not None:
        return count
    return 256 if mode == "full" else 16


def generated_matrix(mode: str, seed_start: int, count: int):
    """Yields `(seed, sanitizer, target)` for the generated seeds.

    `full` runs the range under the sanitizers and every eighth seed on the
    target. The smoke modes run the range on the host and add each family's
    first seed, which also runs under the sanitizers and (`smoke`) on the
    target, so every family reaches every leg however the range falls."""
    if mode == "full":
        for offset in range(count):
            yield seed_start + offset, True, offset % 8 == 0
        return
    representatives = set(family_representatives(seed_start))
    for seed in sorted(set(range(seed_start, seed_start + count)) | representatives):
        chosen = seed in representatives
        yield seed, chosen, chosen and mode == "smoke"


def run_mode(args: argparse.Namespace) -> int:
    clc = Path(args.clc).resolve()
    if not clc.exists():
        raise HarnessError(f"compiler not found: {clc}")
    workdir = confined_workdir(args.workdir)
    runner = Runner(clc, workdir, args.keep)
    seeds = load_seeds()

    for seed in seeds:
        runner.run_case(
            name=seed.name,
            source=seed.source,
            expected_stdout=seed.expected_stdout,
            expected_fault=seed.expected_fault,
            sanitizer=True,
            target=args.mode != "smoke-host",
        )

    count = mode_counts(args.mode, args.count)
    for seed, sanitizer, target in generated_matrix(args.mode, args.seed_start, count):
        source, expected_stdout = generate_case(seed)
        runner.run_case(
            name=f"generated-{seed}",
            source=source,
            expected_stdout=expected_stdout,
            expected_fault=None,
            sanitizer=sanitizer,
            target=target,
        )

    print(
        "fuzz: "
        f"cases={runner.cases} host={runner.host_legs} "
        f"sanitizer={runner.sanitizer_legs} target={runner.target_legs} "
        f"failures={runner.failures}"
    )
    return 1 if runner.failures else 0


def generate_mode(args: argparse.Namespace) -> int:
    for seed in range(args.seed_start, args.seed_start + args.count):
        print(f"=== seed {seed} ===")
        print(generate_program(seed), end="")
    return 0


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    run = sub.add_parser("run", help="generate, compile, and run the matrix")
    run.add_argument("--mode", choices=["smoke", "smoke-host", "full"], default="smoke")
    run.add_argument("--seed-start", type=non_negative, default=0)
    run.add_argument("--count", type=non_negative, default=None)
    run.add_argument("--clc", default=str(DEFAULT_CLC))
    run.add_argument("--workdir", default=None)
    run.add_argument("--keep", action="store_true")
    run.set_defaults(handler=run_mode)

    gen = sub.add_parser("generate", help="print generated programs")
    gen.add_argument("--seed-start", type=non_negative, default=0)
    gen.add_argument("--count", type=non_negative, default=4)
    gen.set_defaults(handler=generate_mode)

    # `packs` builds on this module, so it is loaded once this one is complete.
    import packs

    packs.add_arguments(sub.add_parser("model", help="run programs whose output a model of the language predicts"))
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return args.handler(args)
    except HarnessError as error:
        print(f"fuzz: {HARNESS} error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    # `packs` imports this file as `fuzz`; both names must be one module.
    sys.modules["fuzz"] = sys.modules["__main__"]
    sys.exit(main())
