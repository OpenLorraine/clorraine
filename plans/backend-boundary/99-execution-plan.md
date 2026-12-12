# Execution Plan: Backend boundary (G1)

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-12
> **Progress**: 0/16 tasks (0%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `a965a141` (`develop`)
> **Plan baseline tree**: recorded at execution start (the plan commit)

## Overview

Build the emission-diff proof first, convert the emitter to facade views inside the one crate, split the crates, then enforce and document the boundary. Every phase is byte-identical (requirements AR-08).

**🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---:|
| 1 | Emission-diff tool | 3 |
| 2 | Facade views in one crate | 4 |
| 3 | Crate split | 4 |
| 4 | Enforcement, gate rules, docs | 4 |
| 5 | Close-out | 1 |

**Total: 16 tasks across 5 phases**

> **⚠️ EXECUTION RULE:** these checkboxes are the single source of truth. Mark `[~]` with an `implemented:` time, `[x]` with a `completed:` time after verification, `[!]` with `Blocked:` and a reason. Take every time from the clock.

### Start conditions

Record the plan baseline tree. Run probes and gates with `timeout`, `nice`, `ulimit -f 1048576`, scratch under `build/tmp/g1`, at most two reviewers at a time, no worktree writes during a gate. Re-evaluate the known limitations after every task. Every phase ends with `make emission-diff BASE=<plan baseline>` reporting 0 differences.

## Phase 1: Emission-diff tool

> **Reasoning**: medium — new std-only tool with fake-compiler tests

- [ ] 1.1.1 [spec-author] Write ST-01 (`tools/emission/tests/`) with fake compilers; red against the missing tool. (R1)
- [ ] 1.2.1 Implement `tools/emission/emission_diff.py` (D1), `make emission-diff`, `make emission-diff-test` (in `make check`), and its `gate.py` rule; ST-01 green; run it base = head (`a965a141`) for a full-input 0-difference baseline and record the job count. (R1)
- [ ] 1.3.1 Correctness review; `make gate BASE=<phase 1 baseline>`; commit.

## Phase 2: Facade views in one crate

> **Reasoning**: xhigh — touches every emitter module; byte identity is the contract

- [ ] 2.1.1 [spec-author] Write the in-crate allowlist unit test (ST-05 cases against `crate::backend`) and the facade-only check for `codegen`/`abi` (`crate::` paths outside `crate::backend`, `crate::codegen`, `crate::abi`); red against today's tree. (R2, R3)
- [ ] 2.2.1 Implement `crate::backend` (D2): `Program`, `Types`, `Modules`, `Ownership`, `Sema`, `Consts`, the wrapped front-end functions, and `ALLOWLIST`; `emit` takes `Program`; the driver builds it. (R2, R3)
- [ ] 2.2.2 Convert `codegen` and `abi` module by module to the facade (free helpers take `Types<'_>`), each step byte-identical by `make emission-diff`; ST-05 and the facade-only check green. (R2)
- [ ] 2.3.1 Correctness review + emission-integrity audit; `make gate BASE=<phase 2 baseline>` and `make emission-diff BASE=<plan baseline>`; commit.

## Phase 3: Crate split

> **Reasoning**: high — workspace restructuring; paths, visibility, embedded files

- [ ] 3.1.1 [spec-author] Write ST-03, ST-06, ST-07, ST-08 in `backend_boundary_spec_test.rs`; red against the one-crate tree. (R4, R6, R7, R9)
- [ ] 3.2.1 Create `clc-front` and `clc-cbackend` (D3): move the modules per RD-01's table, the C name data, the shim accessors (`clc_cbackend::shim`), `include_str!` paths, `forbid(unsafe_code)` per root, re-exports in `clc`; visibility per AR-08. (R4, R5, R9)
- [ ] 3.2.2 Move the pipeline-driven backend tests to the top crate through the `test-support` feature; apply the allowed path-only test edits; make source scans walk all members; ST-03..ST-08 green; `cargo check --target x86_64-pc-windows-gnu`. (R6, R7)
- [ ] 3.3.1 Correctness review + emission-integrity audit + memory-safety spot check; `make gate BASE=<phase 3 baseline>`, `make emission-diff BASE=<plan baseline>`, `make dist-verify`; commit.

## Phase 4: Enforcement, gate rules, docs

> **Reasoning**: medium — tests, rules, documentation

- [ ] 4.1.1 [spec-author] Write ST-04 (boundary probes, fixtures) and move the allowlist test into the spec suite; ST-09 cases in `test_gate.py`; red. (R8, R3, R10)
- [ ] 4.2.1 Implement the boundary test scanner (D4); ST-04 green. (R8)
- [ ] 4.2.2 Update `gate.py` for every moved path and the root files; ST-09 green; `make gate-test`. (R10)
- [ ] 4.2.3 Docs and paths sweep (RD-01 list, incl. `tools/assessment/`, the release index G1 row); ST-12; known limitations re-evaluated; `make gate BASE=<phase 4 baseline>`; commit. (R11)

## Phase 5: Close-out

> **Reasoning**: medium — review and delivery

- [ ] 5.1.1 Whole-diff close-out review; `make emission-diff BASE=<plan baseline>` (0 differences); `make verify`; record the allowlist baseline counts in RD-01's record; roadmap and release index; delivery per the commit mode chosen at execution start.

**Verify (gate)**: `make gate BASE=<plan baseline>`; close-out `make verify`
