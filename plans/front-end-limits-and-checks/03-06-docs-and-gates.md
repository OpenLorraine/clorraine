# Docs and gates: Front-end limits and checks

> **Document**: 03-06-docs-and-gates.md
> **Parent**: [Index](00-index.md)

## Docs (AR-19, FR-9)

Each phase updates the docs its change touches, in the same commit (AGENTS.md "Docs follow the
code" and the prime directive). Final pass in Phase 6.

| Artifact | Content | Phase |
|---|---|---|
| `CHANGELOG.md` `[Unreleased]` | one entry per change: E20009 and its limits (1,024 nesting units, 64 type levels); E10305 for explicit growing recursion and the instantiation caps; E10202 for unannotated decimal literals (programs that compiled before now fail); field moves out of temporaries are now in the spec; `embed` reports E90006 (was E10224/E10213) | each phase |
| `docs/known-limitations.md` + `site/guide/known-limitations.md` | new rows: the nesting and type limits (with the workaround `switch`, helper functions, `let`); the instantiation caps and their values; `embed` staged (E90006); vbcc rejects emitted C nested deeper than 128 blocks (C99 guarantees 127), citing #50; the oversized hex/binary literal row citing #155 | 1, 2, 3, 5 |
| `spec/` mirrors | listed in 03-04 and 03-05 | 4, 5 |
| `AGENTS.md` | only if a command or gate description changes (none planned) | 6 |

## Gates (AR-7)

| Level | Command |
|---|---|
| Task verify | `make -C docker exec CMD="cargo test --test front_end_limits_spec_test --test front_end_limits_impl_test --test compile_fail_spec_test"` (plus the suite a task names) |
| Phase gate | `make check` and `make asan` |
| Plan gate | `make verify` |
| Windows (Phase 1 and the plan gate) | the Windows release `clc` from `make dist` runs the ST-1..ST-6 inputs on the Windows test host (desktop session via `tools/setup/windows-remote.sh`); results recorded in 99 |

## Reviews (AGENTS.md phase-review dispatch)

| Phase | Reviewers |
|---|---|
| 1 Nesting | correctness reviewer, semantics-reviewer, memory-safety auditor (parser and drop paths, host ASan of the deep cases) |
| 2 Generic recursion | correctness reviewer, semantics-reviewer, memory-safety auditor |
| 3 Literals | correctness reviewer, semantics-reviewer, memory-safety auditor, emission-integrity auditor (the AST change must leave emitted C byte-identical) |
| 4 Temporary field moves | correctness reviewer, semantics-reviewer, memory-safety auditor |
| 5 `embed` staged | correctness reviewer, semantics-reviewer |

## Issue close-out (Phase 6, owner approval required)

Close #62, #63, #73; tick the R4 items on #89 and #90; comment on #43 and close it when all five
are done. #155 and #50 stay open.
