#!/usr/bin/env python3
"""Select and run the smallest verification gate that covers a change.

`make verify` boots about twenty FS-UAE machines and takes most of an hour;
most changes need far less. This tool reads the paths a change touches,
maps each path to the gate legs that can observe it, and runs only those
legs, in a fixed order, stopping at the first failure. It prints every
selected leg with the paths that selected it, so the choice is visible.

Usage:
    gate.py [--base REF] [--dry-run]

`--base` is the commit or tree the change is measured from (a commit, a
branch, or the tree SHA a plan records as a phase baseline); it defaults to
`HEAD`, which measures the uncommitted work. Untracked files that git does
not ignore count as changed. `--dry-run` prints the selection without
running it.

The full `make verify` is selected only for a change that reaches the Amiga
platform (`std.amiga.*`, the hosted-Amiga shims, the FS-UAE and SDK gate
scripts, the Amiga examples), because only its emulator legs observe those
paths. Run `make verify` directly before a release.

The tool uses only the standard library and never modifies the tree.
"""

from __future__ import annotations

import argparse
import fnmatch
import subprocess
import sys
from dataclasses import dataclass

# Every leg the tool can select, in the order it runs them. A leg is a make
# target, except the two docs legs, which name the commands they run.
LEG_ORDER = [
    "spec-check",
    "docs-guide",
    "check",
    "gate-test",
    "bench-test",
    "fuzz-test",
    "fuzz-smoke",
    "setup-check",
    "dist-check",
    "ubsan",
    "asan",
    "corpus-amiga",
    "differential",
    "run-fault-amiga",
    "verify",
    "vscode-check",
    "demo-check",
    "site-check",
]

# Legs that a broader leg already runs, so selecting the broader one drops
# them. `check` runs the spec check, the docs-guide test (inside the
# workspace tests), and the tool suites; `verify` runs `check`, `ubsan`, the
# Amiga corpus, the differential, and the runtime faults.
SUBSUMED_BY = {
    "check": {
        "spec-check",
        "docs-guide",
        "gate-test",
        "bench-test",
        "fuzz-test",
        "fuzz-smoke",
        "setup-check",
        "dist-check",
    },
    "verify": {
        "check",
        "spec-check",
        "docs-guide",
        "gate-test",
        "bench-test",
        "fuzz-test",
        "fuzz-smoke",
        "setup-check",
        "dist-check",
        "ubsan",
        "corpus-amiga",
        "differential",
        "run-fault-amiga",
    },
}

# The commands of the legs that are not make targets.
COMMANDS = {
    "spec-check": ["./spec/check.sh"],
    "docs-guide": [
        "make",
        "-C",
        "docker",
        "exec",
        "CMD=cargo test --test docs_guide_spec_test",
    ],
}


@dataclass(frozen=True)
class Rule:
    """Maps the paths that match `patterns` to the legs that observe them.

    Patterns are `fnmatch` globs over repository-relative paths; `*` also
    matches `/`. `except_patterns` exempt paths a broader pattern would
    otherwise catch.
    """

    name: str
    patterns: tuple[str, ...]
    legs: tuple[str, ...]
    except_patterns: tuple[str, ...] = ()

    def matches(self, path: str) -> bool:
        """True when `path` matches a pattern and no exemption."""
        if any(fnmatch.fnmatchcase(path, pattern) for pattern in self.except_patterns):
            return False
        return any(fnmatch.fnmatchcase(path, pattern) for pattern in self.patterns)


# The rules, most specific first. Every rule that matches a path contributes
# its legs; a path no rule matches selects `check`, the safe default.
RULES = [
    Rule(
        "Amiga platform",
        (
            "stdlib/std.amiga.*",
            "compiler/runtime/shim_hosted_amiga*",
            "compiler/runtime/picasso96.h",
            "examples/amiga/*",
            "examples/robustness/*",
            "docker/scripts/sdk-*",
            "docker/scripts/*fs-uae*",
            "docker/scripts/workbench-*",
            "docker/scripts/cscr2png.py",
            "tools/amiga-sdk/*",
        ),
        ("verify",),
    ),
    Rule(
        "emission, ownership, IR, or runtime",
        (
            "compiler/src/codegen/*",
            "compiler/src/ir/*",
            "compiler/src/own/*",
            "compiler/runtime/*",
        ),
        ("check", "ubsan", "asan"),
        # The per-instance audit only reports diagnostics; it changes no
        # ownership, drop, or emitted shape.
        except_patterns=("compiler/src/own/instance_check.rs",),
    ),
    Rule(
        "target code path",
        (
            "compiler/src/codegen/*",
            "compiler/src/abi*",
            "compiler/src/profile*",
            "compiler/runtime/*",
            "docker/scripts/corpus-amiga.sh",
            "docker/scripts/differential-seed.sh",
            "docker/scripts/run-fault-amiga.sh",
            "docker/toolchain*",
        ),
        ("corpus-amiga", "differential"),
    ),
    Rule(
        "compiler, standard library, or specification",
        (
            "compiler/*",
            "stdlib/*",
            "spec/*",
            "Cargo.toml",
            "Cargo.lock",
            "editors/*",
            "benchmarks/*",
        ),
        ("check", "ubsan"),
    ),
    Rule("gate tool", ("tools/gate/*",), ("gate-test",)),
    Rule("benchmark harness", ("tools/perf/*",), ("bench-test",)),
    Rule("fuzzer", ("tools/fuzz/*",), ("fuzz-test", "fuzz-smoke")),
    Rule("installer and packaging", ("tools/setup/*",), ("setup-check", "dist-check")),
    Rule("VS Code extension", ("tools/vscode/*",), ("vscode-check",)),
    Rule("demo toolkit", ("tools/demo/*", "demo/*"), ("demo-check",)),
    # Prose pages are checked by the release gate and the Pages build; the
    # site's own code (theme, configuration, components) needs its build.
    Rule("documentation site", ("site/*",), ("site-check",), except_patterns=("site/*.md",)),
    Rule(
        "guides and limitations",
        ("docs/*", "README.md", "RELEASE.md", "CHANGELOG.md"),
        ("docs-guide",),
    ),
    Rule(
        "documentation site prose",
        ("site/*.md",),
        (),
    ),
    Rule(
        "plans and agent guidance",
        (
            "plans/*",
            "codeops/*",
            ".opencode/*",
            "AGENTS.md",
            "THIRD_PARTY_NOTICES.md",
            "LICENSE*",
            ".gitignore",
            ".github/*",
            "spikes/*",
        ),
        (),
    ),
]


@dataclass
class Selection:
    """The legs a change needs, each with the paths that selected it."""

    legs: list[str]
    reasons: dict[str, list[str]]


def select(paths: list[str]) -> Selection:
    """Maps changed paths to the ordered, deduplicated legs that cover them.

    Each path contributes the legs of every rule it matches; a path that no
    rule names selects `check`. A leg that a selected broader leg already
    runs is dropped.

    >>> select(["compiler/src/sema/ops.rs"]).legs
    ['check', 'ubsan']
    >>> select(["plans/x/99-execution-plan.md"]).legs
    []
    """
    reasons: dict[str, list[str]] = {}
    for path in paths:
        matched = [rule for rule in RULES if rule.matches(path)]
        legs = [leg for rule in matched for leg in rule.legs]
        if not matched:
            legs = ["check"]
        for leg in legs:
            reasons.setdefault(leg, []).append(path)
    selected = set(reasons)
    for broad, narrower in SUBSUMED_BY.items():
        if broad in selected:
            selected -= narrower
    ordered = [leg for leg in LEG_ORDER if leg in selected]
    return Selection(ordered, {leg: reasons[leg] for leg in ordered})


def changed_paths(base: str) -> list[str]:
    """The repository-relative paths that differ from `base`, sorted.

    Includes committed, staged, and unstaged changes against `base`, and
    untracked files git does not ignore.
    """
    diff = subprocess.run(
        ["git", "diff", "--name-only", base],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.split()
    untracked = subprocess.run(
        ["git", "ls-files", "--others", "--exclude-standard", "-z"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.split("\0")
    # A tree baseline can hold files the index does not track; `git diff`
    # lists such a file as deleted although it is still present. A file the
    # baseline holds byte for byte is work that predates the change.
    candidates = set(diff) | {path for path in untracked if path}
    return sorted(path for path in candidates if not same_as_base(base, path))


def same_as_base(base: str, path: str) -> bool:
    """True when `base` holds `path` with the working file's exact bytes."""
    recorded = subprocess.run(
        ["git", "rev-parse", "--verify", "--quiet", f"{base}:{path}"],
        check=False,
        capture_output=True,
        text=True,
    )
    if recorded.returncode != 0:
        return False
    current = subprocess.run(
        ["git", "hash-object", "--", path],
        check=False,
        capture_output=True,
        text=True,
    )
    return current.returncode == 0 and current.stdout.strip() == recorded.stdout.strip()


def command(leg: str) -> list[str]:
    """The command one leg runs."""
    return COMMANDS.get(leg, ["make", leg])


def describe(selection: Selection, base: str) -> str:
    """A readable summary of the selection, one leg per line."""
    if not selection.legs:
        return f"gate: no leg needed for the change since {base}"
    lines = [f"gate: {len(selection.legs)} leg(s) for the change since {base}"]
    for leg in selection.legs:
        paths = selection.reasons[leg]
        shown = ", ".join(paths[:3]) + (f", and {len(paths) - 3} more" if len(paths) > 3 else "")
        lines.append(f"  {' '.join(command(leg))}  <- {shown}")
    return "\n".join(lines)


def main(argv: list[str]) -> int:
    """Selects the legs for the change since `--base` and runs them."""
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--base", default="HEAD", help="commit or tree the change is measured from")
    parser.add_argument("--dry-run", action="store_true", help="print the selection only")
    args = parser.parse_args(argv)
    selection = select(changed_paths(args.base))
    print(describe(selection, args.base), flush=True)
    if args.dry_run:
        return 0
    for leg in selection.legs:
        print(f"gate: running {' '.join(command(leg))}", flush=True)
        result = subprocess.run(command(leg), check=False)
        if result.returncode != 0:
            print(f"gate: {leg} failed (exit {result.returncode})", flush=True)
            return result.returncode
    print("gate: all selected legs passed", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
