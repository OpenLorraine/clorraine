# Docs and gates: Front-end limits and checks

> **Document**: 03-06-docs-and-gates.md
> **Parent**: [Index](00-index.md)

## Docs (AR-19, FR-9)

Each phase updates the docs its change touches, in the same commit (AGENTS.md "Docs follow the
code" and the prime directive). Phase 6 does a final pass. Every known-limitations row that can be
fixed cites its issue; a design limit says it has none.

| Artifact | Content | Phase |
|---|---|---|
| `CHANGELOG.md` `[Unreleased]` | One entry per change: E20009 and its limits (1,024 levels of nesting, 64 type levels; programs nested deeper compiled before and now fail); E10305 for explicit growing recursion and the instantiation depth (96), size, and count caps, in the type stage and the collectors; E10202 for unannotated decimal literals (programs that compiled before now fail); field moves out of temporaries are now in the spec; `embed` in a module `const`, array extent, `case` label, or enum member value reports one E90006 where it reported E10224, a `case` label no longer also reports E10213, and E10213 is otherwise unchanged | each phase |
| `docs/known-limitations.md` + `site/guide/known-limitations.md` | New rows: the nesting and type limits with the workarounds (`switch`, helper functions, `let`), a design limit with no issue; the compiler thread reserves `COMPILER_STACK_BYTES` of address space (not committed), so an address-space limit (`ulimit -v`) or strict overcommit below it makes `clc` exit with the thread error; the instantiation caps and their values (a design limit, no issue); types deeper than 32 levels answered conservatively by the borrow predicates, which can keep an owner longer (a design limit); nested loops' exponential ownership check (#156) and long statement chains that wrap an inferred type (#159), both already added by the preflight; `embed` staged, E90006 or E10213 (#158); vbcc rejects emitted C nested deeper than 128 blocks (C99 guarantees 127) and clang's default bracket depth is 256 (both #50); oversized hex or binary literals (#155); the field-move rows from 03-04 (#157, #150) | 1, 2, 3, 4, 5 |
| `spec/` mirrors | Listed in 03-01, 03-04, and 03-05 | 1, 4, 5 |
| `AGENTS.md` | Only if a command or gate description changes (none planned) | 6 |

## Gates (AR-7)

| Level | Command |
|---|---|
| Task verify | `make -C docker exec CMD="cargo test --test front_end_limits_spec_test --test front_end_limits_impl_test --test compile_fail_spec_test --test stage_spec_test"`, plus any suite the task names. Both new files are created in task 1.1.1. |
| Phase gate | `make check` and `make asan`. Phases 1, 2, 3, and 5 also need an empty base/head emitted-C diff over the spec corpus, `examples/`, and `benchmarks/`, because accepted programs must not change. |
| Plan gate | `make verify` |
| Windows (Phase 1 and the plan gate) | An `#[ignore]` test in the spec suite writes the ST-1..ST-6 inputs to `build/tmp/front-end-limits-windows/`; `tools/setup/windows-remote.sh push` copies them with the head `make dist` Windows release `clc.exe` to the Windows test host; in the desktop session `clc.exe --profile host` emits each input, and the toolkit's w64devkit GCC builds and runs the accepted ones; 99 records per case the `clc.exe` SHA-256, the exit code, the E20009 count, and the program output |

## Reviews (AGENTS.md phase-review dispatch)

| Phase | Reviewers |
|---|---|
| 1 Nesting | Correctness reviewer, semantics-reviewer, memory-safety auditor (parser and drop paths; host ASan of the deep cases) |
| 2 Generic recursion | Correctness reviewer, semantics-reviewer, memory-safety auditor, emission-integrity auditor (instance sets and borrow predicates feed emission; the accepted-program emission must be byte-identical) |
| 3 Literals | Correctness reviewer, semantics-reviewer, memory-safety auditor, emission-integrity auditor (the AST change must leave emitted C byte-identical) |
| 4 Temporary field moves | Correctness reviewer, semantics-reviewer, memory-safety auditor |
| 5 `embed` staged | Correctness reviewer, semantics-reviewer, memory-safety auditor (a language-rule change) |

## Issue close-out (Phase 6, owner approval required)

Close-out runs only after the phase commits are on `origin/main`, and the closing comments cite the
commit hashes. Then:
- close #62, #63, and #73;
- tick the R4 items on #89 and #90;
- comment on #43, and close it once all five findings are done.

These stay open: #50, #150, #155, #156, #157, #158, and #159.
