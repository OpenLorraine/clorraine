"""Packs of generated functions: build, run and compare them.

A pack is one program with many small functions. `main` calls each of them
with `true` and `false`, and the output of each stands under its name, so one
build judges all of them. A pack that does not build or that a sanitizer stops
is halved until single functions remain, and a report starts with the shortest
function that fails.
"""

from __future__ import annotations

import argparse
import os
import shutil
import tempfile
from collections import Counter
from collections.abc import Sequence
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

import fuzz
import model
import values

FAMILIES = {"values": values.Values}

# Compiler stops a run may allow, and the text that identifies each.
STOPS = {"nested-effect": "internal compiler error: IR verifier: nested effect in "}

WRONG_OUTPUT = "wrong-output"


@dataclass(frozen=True)
class Function:
    """One generated function and the output of its two calls."""

    name: str
    text: str
    expected: str


@dataclass(frozen=True)
class Pack:
    """A program made of functions."""

    source: str
    functions: tuple[Function, ...]


@dataclass(frozen=True)
class Finding:
    """What is wrong with one function."""

    function: Function
    kind: str
    detail: str


@dataclass(frozen=True)
class Tools:
    """The compiler under test and what a run includes."""

    clc: Path
    stops: tuple[str, ...] = ()
    target: bool = False


def of_functions(functions: Sequence[Function]) -> Pack:
    calls = "".join(
        f'    println("#{f.name}"); println($"> {{{f.name}(true)}}"); println($"> {{{f.name}(false)}}");\n'
        for f in functions
    )
    source = model.PRELUDE + "".join(f"{f.text}\n" for f in functions)
    return Pack(f"{source}func main(): i32 {{\n{calls}    return 0;\n}}\n", tuple(functions))


def function(family: str, seed: int) -> Function:
    """The function that a seed names in a family."""
    result, body, run = FAMILIES[family](seed).function()
    name = f"fn{seed}"
    lines: list[str] = []
    for flag in (True, False):
        state = model.State(flag)
        value = run(state)
        lines += [*state.lines, f"> {value}"]
    text = f"func {name}(f: bool): {result} {{\n{model.VARIABLES}    {body}\n}}"
    return Function(name, text, "\n".join(lines))


def pack(family: str, start: int, size: int) -> Pack:
    return of_functions([function(family, seed) for seed in range(start, start + size)])


# ---------------------------------------------------------------------------
# Judging
# ---------------------------------------------------------------------------


def _outputs(stdout: str) -> dict[str, str]:
    """The output below each function's name."""
    parts = fuzz.normalize(stdout).split("#")
    return {name: rest.rstrip("\n") for name, _, rest in (part.partition("\n") for part in parts[1:])}


def _compiled(pack_: Pack, tools: Tools, work: Path, profile: str, program: Path) -> None:
    """Emits and builds one program; raises the failure of the first step."""
    (work / "pack.clo").write_text(pack_.source, encoding="utf-8")
    c_file = f"{profile}.c"
    emitted = fuzz.run_command(
        [str(tools.clc), "--profile", profile, "-o", c_file, "pack.clo"], work, fuzz.COMPILER_TIMEOUT
    )
    if emitted.returncode != 0:
        lines = emitted.stderr.splitlines()
        stop = next((line for line in lines if "internal compiler error" in line), None)
        if stop is not None:
            raise fuzz.CaseFailure(fuzz.INTERNAL, stop)
        first = next((line for line in lines if line.startswith("error")), emitted.stderr)
        raise fuzz.CaseFailure(fuzz.COMPILER_REJECTED, first)
    if profile == "host":
        command = [fuzz.CC, *fuzz.HOST_FLAGS, *fuzz.SANITIZER_FLAGS, "-o", str(program), c_file]
    else:
        command = [fuzz.AMIGA_CC, *fuzz.AMIGA_FLAGS, "-o", str(program), c_file, "-lamiga", "-lm"]
    built = fuzz.run_command(command, work, fuzz.BUILD_TIMEOUT)
    if built.returncode != 0:
        first = next((line for line in built.stderr.splitlines() if "error:" in line), built.stderr)
        raise fuzz.CaseFailure(fuzz.INVALID_C, first)


def _ran(command: list[str], work: Path, timeout: int) -> dict[str, str]:
    """Runs a program under the sanitizers' settings and splits its output."""
    env = {
        "ASAN_OPTIONS": "detect_leaks=1:symbolize=0:detect_stack_use_after_return=1",
        "UBSAN_OPTIONS": "halt_on_error=1:print_stacktrace=0",
    }
    result = fuzz.run_command(command, work, timeout, env)
    if result.returncode != 0:
        lines = result.stderr.splitlines()
        first = next((line for line in lines if "SUMMARY" in line or "runtime error" in line), None)
        if first is not None:
            raise fuzz.CaseFailure(fuzz.SANITIZER, first)
        raise fuzz.CaseFailure(fuzz.CRASH, f"exit {result.returncode}: {result.stderr[:200]}")
    return _outputs(result.stdout)


def _search(functions: tuple[Function, ...], tools: Tools, work: Path) -> list[Finding]:
    """The findings of some functions; halves them when the whole says too little."""
    try:
        program = of_functions(functions)
        _compiled(program, tools, work, "host", work / "host")
        outputs = [_ran([str(work / "host")], work, fuzz.SANITIZER_RUN_TIMEOUT)]
        if tools.target:
            _compiled(program, tools, work, "hosted-amiga", work / "amiga")
            outputs.append(_ran([fuzz.VAMOS, str(work / "amiga")], work, fuzz.AMIGA_RUN_TIMEOUT))
    except fuzz.CaseFailure as failure:
        if len(functions) > 1:
            middle = len(functions) // 2
            return _search(functions[:middle], tools, work) + _search(functions[middle:], tools, work)
        if any(STOPS[stop] in failure.detail for stop in tools.stops):
            return []
        return [Finding(functions[0], failure.kind, failure.detail)]
    return [
        Finding(f, WRONG_OUTPUT, output.get(f.name, ""))
        for f in functions
        if (output := next((o for o in outputs if o.get(f.name) != f.expected), None)) is not None
    ]


def check(pack_: Pack, tools: Tools, work: Path) -> list[Finding]:
    """Builds and runs a pack and returns what is wrong, per function."""
    return _search(pack_.functions, tools, work)


# ---------------------------------------------------------------------------
# Reporting
# ---------------------------------------------------------------------------


def _difference(expected: str, observed: str) -> str:
    """The first line that differs."""
    wanted, got = expected.split("\n"), observed.split("\n")
    at = next((i for i, (a, b) in enumerate(zip(wanted, got)) if a != b), min(len(wanted), len(got)))
    line = lambda lines: lines[at] if at < len(lines) else "(end of output)"  # noqa: E731
    return f"  line {at + 1}\n  expected: {line(wanted)}\n  observed: {line(got)}"


def report(findings: Sequence[Finding], limit: int = 20) -> str:
    """The shortest failing functions, each with its first difference, and all counts."""
    ordered = sorted(findings, key=lambda finding: (len(finding.function.text), finding.function.name))
    parts: list[str] = []
    seen: set[str] = set()
    for finding in ordered:
        f = finding.function
        text = f.text.replace(model.VARIABLES, "")
        body = text.partition("\n")[2]
        if body in seen:
            continue
        if len(seen) == limit:
            break
        seen.add(body)
        wrong = finding.kind == WRONG_OUTPUT
        parts.append(f"{finding.kind}: {f.name}\n{text}\n" + (_difference(f.expected, finding.detail) if wrong else f"  {finding.detail}"))
    kinds = Counter(finding.kind for finding in findings)
    parts.append("findings: " + ", ".join(f"{count} {kind}" for kind, count in sorted(kinds.items())))
    return "\n".join(parts)


# ---------------------------------------------------------------------------
# The `model` subcommand
# ---------------------------------------------------------------------------


def add_arguments(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--family", choices=[*sorted(FAMILIES), "all"], default="all")
    parser.add_argument("--seed-start", type=fuzz.non_negative, default=0)
    parser.add_argument("--packs", type=fuzz.non_negative, default=25)
    parser.add_argument("--size", type=int, default=40, help="functions in a pack")
    parser.add_argument("--clc", default=str(fuzz.DEFAULT_CLC))
    parser.add_argument("--stops", action="append", choices=sorted(STOPS), default=[])
    parser.add_argument("--target-packs", type=fuzz.non_negative, default=0, help="packs that also run under vamos")
    parser.add_argument("--workdir", default=None)
    parser.set_defaults(handler=run_mode)


def run_mode(args: argparse.Namespace) -> int:
    clc = Path(args.clc).resolve()
    if not clc.exists():
        raise fuzz.HarnessError(f"compiler not found: {clc}")
    root = fuzz.confined_workdir(args.workdir) / "model"
    root.mkdir(parents=True, exist_ok=True)
    families = sorted(FAMILIES) if args.family == "all" else [args.family]
    jobs = [(family, index) for family in families for index in range(args.packs)]

    def judge(job: tuple[str, int]) -> list[Finding]:
        family, index = job
        tools = Tools(clc, tuple(args.stops), index < args.target_packs)
        work = Path(tempfile.mkdtemp(prefix=f"{family}-{index}-", dir=root))
        try:
            return check(pack(family, args.seed_start + index * args.size, args.size), tools, work)
        finally:
            shutil.rmtree(work)

    with ThreadPoolExecutor(os.cpu_count() or 1) as pool:
        findings = [finding for result in pool.map(judge, jobs) for finding in result]
    if findings:
        print(report(findings))
    print(f"fuzz-model: functions={len(jobs) * args.size} findings={len(findings)}")
    return 1 if findings else 0
