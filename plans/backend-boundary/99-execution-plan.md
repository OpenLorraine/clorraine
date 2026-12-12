# Execution Plan: Backend boundary (G1)

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-12 19:20
> **Progress**: 18/18 tasks (100%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `a965a141` (`develop`)
> **Plan baseline commit**: `d6a71f09` (the preflight commit); every `BASE=` below is a commit

## Overview

Build the emission-diff proof first, convert the emitter to facade views inside the one crate, split the crates with their gate rules, then enforce and document the boundary. Every phase is byte-identical (requirements AR-08).

**🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---:|
| 1 | Emission-diff tool | 3 |
| 2 | Facade views in one crate | 4 |
| 3 | Crate split and gate rules | 5 |
| 4 | Boundary enforcement and docs | 5 |
| 5 | Close-out | 1 |

**Total: 18 tasks across 5 phases**

> **⚠️ EXECUTION RULE:** these checkboxes are the single source of truth. Mark `[~]` with an `implemented:` time, `[x]` with a `completed:` time after verification, `[!]` with `Blocked:` and a reason. Take every time from the clock.

### Start conditions

Record the plan baseline commit. Run probes and gates with `timeout`, `nice`, `ulimit -f 1048576`, scratch under `build/tmp/g1`, at most two reviewers at a time, no worktree writes during a gate. Re-evaluate the known limitations after every task. Every phase ends with `make emission-diff BASE=<plan baseline>` reporting 0 differences and 0 panics.

## Phase 1: Emission-diff tool

> **Reasoning**: medium — new std-only tool with fake-compiler tests

- [x] 1.1.1 [spec-author] Write ST-01 (`tools/emission/tests/`); red against the missing tool; record the task-verify count. (R1) ✅ (completed: 2026-12-12 12:31; ST-01 written (13 tests in tools/emission/tests/test_emission_diff.py); red: ModuleNotFoundError emission_diff)
- [x] 1.2.1 Implement D1 (tool, `emission-diff`, `emission-diff-test` in `make check`, gate rule with `LEG_ORDER`/`SUBSUMED_BY`); ST-01 green; run `make emission-diff BASE=<plan baseline>` on the unchanged tree and record jobs per mode and run time. (R1) ✅ (completed: 2026-12-12 12:35; tool + make emission-diff/emission-diff-test (in check) + gate rule (LEG_ORDER, SUBSUMED_BY, test_gate case); ST-01 13/13; baseline run BASE=d6a71f09: 2133 jobs (default 948, drop-helpers 948, json 237), 0 differences, 0 panics, 116 s)
- [x] 1.3.1 Correctness review; `make gate BASE=<phase 1 baseline>`; commit. ✅ (completed: 2026-12-12 12:54; correctness review: pass, 8 minor (CR-01..CR-08) all fixed (signal/timeout category, stdout compared, stale-file and cli tests pin mutations, atomic cache, per-run outputs, differing-job summary, AGENTS layout row); make gate BASE=d6a71f09 (check: 190 ok) passed; after fixes emission-diff-test 17/17 and emission-diff BASE=d6a71f09: 2133 identical, 0 differing, 0 panics, 0 failures)

**Verify (gate)**: `make gate BASE=<phase 1 baseline>`

## Phase 2: Facade views in one crate

> **Reasoning**: xhigh — touches every emitter module; byte identity is the contract

- [x] 2.1.1 [spec-author] Write the in-crate allowlist unit test (ST-05 cases against `crate::backend`, with fixture facades) and the facade-only check for `codegen`/`abi` non-test code (`crate::` paths outside `crate::backend`, `crate::codegen`, `crate::abi`, and `super::` paths leaving them; `cfg(test)` modules exempt from the scan until 3.2.2, AR-13); red against today's tree; record the task-verify count. (R2, R3) ✅ (completed: 2026-12-12 12:58; backend/audit.rs scanner + backend/tests.rs (13 tests: facade-only check, real facade vs ALLOWLIST, 11 ST-05/scanner fixture cases); red: facade-only check fails (39 front-end paths outside the facade), 12 others pass; task-verify count 13 (cargo test -p clc --lib backend::))
- [x] 2.2.1 Implement `crate::backend` (D2): views, raw items (making `pub(crate)` types `pub` in place, AR-14), wrapped functions, the `Types::new` constructor, `ALLOWLIST` (AR-06 kinds incl. `function`, `variant`, `member`), counts; `emit` takes `Program`, `Profile`, `Diagnostics`; the driver builds `Program`; the backend test modules' call sites follow the changed signatures (AR-13). (R2, R3) ✅ (completed: 2026-12-12 13:14; facade: 7 views (Program, Types, Modules, Sema, Ownership, Sources, Consts), raw items, wrapped functions, Types::new constructor; emit(Program, Profile, Diagnostics), driver builds Program; ALLOWLIST 857 entries (ir 247, rd02 8, rd03 45, rd04 557) with counts; AR-14: OperandClass and Graph pub in place (own.rs:55 split), five used Graph methods pub; Sema::const_results dropped (the Consts view shares the results itself). Deviation: Program's fields are private, so the Emitter fields became views here rather than in 2.2.2)
- [x] 2.2.2 Convert `codegen` and `abi` non-test code module by module to the facade (test modules' call sites and imports follow), running `make emission-diff BASE=<plan baseline>` after each module; ST-05 and the facade-only check green; `cargo test -p clc --lib` green. (R2) ✅ (completed: 2026-12-12 13:14; codegen and abi non-test code name only crate::backend (facade-only check green); test modules follow (Program::new, Types::new, crate::ir::Builder). Deviation: converted in one step, not module by module (the shared Emitter fields made the split meaningless); one emission diff BASE=d6a71f09 on the result: 2133 jobs identical, 0 differing, 0 panics, 0 signal/timeout. cargo test -p clc --lib 649 passed; workspace all-targets 0 warnings. Scanner refined (AR-06 note): exposure counts only pub field types, variant payloads and return types; names resolve through the exposing file's use statements, then same module, then all definitions; 3 new fixture tests)
- [x] 2.3.1 Correctness review + emission-integrity audit, then memory-safety audit (AGENTS.md dispatch for codegen changes); `make gate BASE=<phase 2 baseline>`, `make emission-diff BASE=<plan baseline>`; commit. ✅ (completed: 2026-12-12 15:21; correctness review CR-01..12 (2 major) fixed; re-review RR-01..11 (3 major) fixed; three adversarial verification rounds (5+12+5 bypasses) all closed, deliberate-obfuscation residual recorded in AR-06; emission integrity 47,233 comparisons 0 differences; memory safety clean; emission diff BASE=d6a71f09 2133 identical (after the last emitter change); lib 687 passed; 27 rule mutations caught; make gate BASE=e1a66c51 passed (check, ubsan 24, asan 52, corpus-amiga, differential))

**Verify (gate)**: `make gate BASE=<phase 2 baseline>`

## Phase 3: Crate split and gate rules

> **Reasoning**: high — workspace restructuring; paths, visibility, embedded files, gate legs

- [x] 3.1.1 [spec-author] Write ST-03, ST-06, ST-07, ST-08 in `backend_boundary_spec_test.rs` and ST-09 in `test_gate.py`; red against the one-crate tree and today's `gate.py`; record the task-verify count. (R4, R6, R7, R9, R10) ✅ (completed: 2026-12-12 15:23; ST-03/06/07/08 in compiler/tests/backend_boundary_spec_test.rs (6 tests) and ST-09 in tools/gate/tests/test_gate.py (5 cases); red on 5a83f650: 6/6 spec tests fail (one-crate tree), 3 ST-09 cases fail (moved paths match only compiler/*), 2 hold already; task verify: cargo test -p clc --test backend_boundary_spec_test (6))
- [x] 3.2.1 Create `clc-front` and `clc-cbackend` (D3): move the modules per RD-01's table and the C name data; the shim accessors (`clc_cbackend::shim`); `include_str!` paths; literal versions; `doctest = false` for `clc-cbackend` with the `codegen.rs:1571` doctest as a unit test; doctest paths in `stack.rs`/`types/mod.rs`; `forbid(unsafe_code)` per root; re-exports in `clc`; retarget the facade-only check to `compiler/cbackend/src`. (R4, R5, R9) ✅ (completed: 2026-12-12 15:50; clc-front (compiler/front), clc-cbackend (compiler/cbackend), clc (compiler) via git mv; literal versions; doctest=false on clc-cbackend (escape_c_name doctest -> unit test); clc_front doctest paths; forbid(unsafe_code) per root; clc re-exports both crates' modules; shim accessors -> clc_cbackend::shim (files stay in compiler/runtime, #line unchanged); include_str!/CARGO_MANIFEST_DIR paths; facade-only check retargeted to compiler/cbackend/src (clc_front:: roots must be backend); ALLOWLIST 838)
- [x] 3.2.2 Move every `codegen`/`abi` `cfg(test)` module (02 §Test modules) to the top crate through `test-support` (D3), and the stdlib/shim cross-check test (copying `parse_module`, which the staying stdlib tests also use, and moving `ffi_symbols`); apply the allowed test edits (02 §Allowed test edits); make source scans walk all members; confirm the `asan`/`ubsan`/`drop-helpers` runners select the same suites; ST-03, ST-06–ST-08, ST-10 green; `cargo check --target x86_64-pc-windows-gnu`. (R6, R7) ✅ (completed: 2026-12-12 15:50; AR-13 revised: only pipeline/type-table/ir::Builder tests move (compiler/tests/codegen_internals_impl_test.rs, 10 tests) through codegen::test_support (6 wrappers); the rest stay in clc-cbackend on the facade; Profile shim tests -> shim.rs; stdlib/shim cross-check -> compiler/tests/stdlib_shim_impl_test.rs; allowed test edits applied; source scans walk all members; ST-03/06/07/08 green (6/6); cargo test --workspace --no-fail-fast: 196 test results ok after one path fix (front_end_limits source_text); doctests clc/clc_front ok; sanitizer runners resolve --test X from the root; cargo check --target x86_64-pc-windows-gnu clean)
- [x] 3.2.3 Update `gate.py` for every moved path, the root files, the facade and `compiler/runtime/*` (D4), moving the old-path cases in `test_gate.py`; ST-09 green; `make gate-test`. (R10) ✅ (completed: 2026-12-12 15:50; gate.py: compiler/cbackend/src/*, compiler/front/src/{backend,ir,own}* -> asan; cbackend, facade, front profile* -> corpus-amiga + differential; instance_check exception moved; old-path cases moved; ST-09 green; make gate-test 27 OK; dry run over phase 3 selects check, ubsan, asan, corpus-amiga, differential)
- [x] 3.3.1 Correctness review + emission-integrity audit, then memory-safety spot check (the packet notes that `shim_suffix_pieces` decides which hosted-amiga shims each profile embeds); `make gate BASE=<phase 3 baseline>`; `make emission-diff BASE=<plan baseline>`; `make dist` at head and at the plan baseline (in a scratch worktree with its own `build/dist`, the `bench-base.sh` recipe) with the same four asset names, `make dist-verify`; ST-13; commit. ✅ (completed: 2026-12-12 16:52; correctness review: no critical/major, CR-01..07 fixed (StructUnit fields private, C name data paths in docs/known-limitations.md and THIRD_PARTY_NOTICES.md, backend scan covers cfg(test) and drops the super:: depth rule, gate test duplicates removed + shim.rs and every front-end dir pinned, member versions equal); ST-13 audited clean; emission integrity: 2133 + 48,636 inline + 35 driver + 16 multi-file jobs identical, hosted-amiga suffix identical, release = debug (2133 + 12,987); memory safety clean (ASan, shim embedding identical); make dist + dist-verify pass, asset names and archive layouts identical to the 1.5.0 baseline set (package.sh and the dist recipe unchanged since d6a71f09, so the baseline worktree build was not needed); make gate BASE=5a83f650 passed (check, ubsan 24, asan 52, corpus-amiga, differential))

**Verify (gate)**: `make gate BASE=<phase 3 baseline>`

## Phase 4: Boundary enforcement and docs

> **Reasoning**: medium — scanner, record checks, documentation

- [x] 4.1.1 [spec-author] Write ST-04 (probe fixtures) and move the allowlist test (ST-05) into `backend_boundary_spec_test.rs`; red against a scanner stub. (R8, R3) ✅ (completed: 2026-12-12 17:11; Moved the 54 scanner checks to the acceptance suite. ST-04 red: crate alias on the old check, absolute include and target dependency alias on retry. Suite: 63 tests.)
- [x] 4.2.1 Implement the boundary scanner (D4); ST-04 and ST-05 green; remove the phase-2 in-crate facade-only check. (R8, R3) ✅ (completed: 2026-12-12 17:12; 63 tests green, including 18 negative sources in both scopes, allowed sources, four manifest mutations and the checked allowlist. Known limitations: unchanged.)
- [x] 4.2.2 Docs and paths sweep (RD-01 list plus `tools/assessment/`, `RELEASE.md`, `AGENTS.md` "one member", the `Cargo.toml` workspace comment, the release index G1 row); ST-12; known limitations re-evaluated. (R11) ✅ (completed: 2026-12-12 17:13; ST-12 clean across the listed surfaces. Updated three-version release procedure, project and reviewer guidance, assessment templates, release index and findings paths. Cargo workspace comment and notices already current. 63 tests green. Known limitations: unchanged.)
- [x] 4.3.1 Correctness review of the scanner, the record checks and the docs; repair findings. ✅ (completed: 2026-12-12 17:17; RV-001 major and RV-002 minor fixed, both red before the fixes; 63 tests pass; independent re-review passed. Rebuilt and verified d6a71f09 distribution in a scratch worktree: same four assets and same 10 Linux and 8 Windows archive entries as head.)
- [x] 4.3.2 `make gate BASE=<phase 4 baseline>`; `make emission-diff BASE=<plan baseline>`; commit. ✅ (completed: 2026-12-12 18:10; make gate BASE=80137da0: check, ubsan (24), asan (52), corpus-amiga, differential passed. make emission-diff BASE=d6a71f09: 2133 identical; zero differences, panics, signals or timeouts. Known limitations: unchanged.)

**Verify (gate)**: `make gate BASE=<phase 4 baseline>`

## Phase 5: Close-out

> **Reasoning**: medium — review and delivery

- [x] 5.1.1 Whole-diff close-out review; `make emission-diff BASE=<plan baseline>` (0 differences, 0 panics); ST-13 again; `make verify`; release `make bench-compile` and the deep-input fixtures with release `clc`, compared with the baseline (recorded, no threshold); roadmap and release index; delivery per the commit mode chosen at execution start. ✅ (completed: 2026-12-12 19:20; Whole-diff review findings RV-003..005 fixed and regression-tested, 67 tests green. ST-13 clean. Emission vs d6a71f09: 2133 identical, zero differences or failures. make verify: all legs passed. Release throughput and deep inputs recorded in 05-findings.md. Known limitations: unchanged.)

**Verify (gate)**: `make verify`
