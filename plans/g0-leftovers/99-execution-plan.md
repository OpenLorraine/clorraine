# Execution Plan: G0 leftovers

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-11
> **Progress**: 19/19 tasks (100%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `22a7d2e9` (`develop`)
> **Plan baseline tree**: `22a7d2e9` itself (execution began before a preflight commit; PF-020). Its `clc` is built at `build/tmp/g0/base-target/debug/clc` for ST-17.

## Overview

Fix the write and pointer checks (#286, #292, #290, `null.panic()`) in phase 1, the `ffi` header and built-in checks (#260, #266) in phase 2, the imported enum member and generic dot forms (#258, #269) in phase 3, and the generic `switch` scrutinees (#247) in phase 4. Phase 5 closes out and delivers (AR-04).

**🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---:|
| 1 | Write and pointer checks (#286, #292, #290, `null.panic()`) | 4 |
| 2 | `ffi` header names and built-ins (#260, #266) | 4 |
| 3 | Imported members and generic dot forms (#258, #269) | 4 |
| 4 | Generic `switch` scrutinees (#247) | 4 |
| 5 | Close-out and delivery | 3 |

**Total: 19 tasks across 5 phases**

> **⚠️ EXECUTION RULE:** these checkboxes are the single source of truth. Mark `[~]` with an `implemented:` time on implementation, `[x]` with a `completed:` time after verification, and `[!]` with `Blocked:` and a reason. Take every time from the clock. Resume the first `[~]`, otherwise the first `[ ]`. A spec-author or red task records scratch evidence only; the live tree gets the exact red-tested tests together with their fix.

### Start conditions

Record the plan baseline tree from a snapshot at execution start, after the preflight commit. Run every probe and gate with `timeout`, `nice` and `ulimit -f 1048576`, with scratch under `$CODEOPS_TMPDIR` or `build/tmp`, at most two reviewers at a time, and no worktree writes during a gate. Re-evaluate both limitations pages after every change (AGENTS.md prime directive). Commits use the git-commit skill (`--auto-commit`, AR-04).

**Task verify**: `make -C docker exec CMD="cargo test --test g0_leftovers_spec_test --test candidate_followups_spec_test --test b1_g0_completion_spec_test -- --test-threads=2"`

**Task verify evidence**: 84 tests observed (58 + 26, before the new suite exists) on `22a7d2e9`, 2026-12-11.

## Phase 1: Write and pointer checks

> **Phase baseline tree**: the plan baseline tree
> **Reasoning**: high — accepts and rejects user programs around raw writes and captures

Reference: [Design](03-01-checks.md) R1–R4 (`null.panic()` only) · AR-03, AR-05–AR-07, AR-11

- [x] 1.1.1 [spec-author] Write ST-01–ST-04 in scratch (`compiler/tests/g0_leftovers_spec_test.rs`) and run them against the phase baseline: each R-case red for its stated reason, every control green. Record the red tree and counts. (gh:286, gh:292, gh:290, gh:269) ✅ (completed: 2026-12-11 22:42; red on the `22a7d2e9` sources (worktree `build/tmp/g0/base`): 14 R-cases fail for their stated reasons (acceptance cases rejected with E10024/E10023/E10402/E10600; E10602+E10218; E10010 for null.panic; E10024+E10030), 7 controls pass; logs red1.log, red1b.log)
- [x] 1.2.1 Implement R1 (`own/instance_check.rs`), R2 (`own/expr.rs`), R3 (`own/place.rs`, `own/expr.rs`, `sema/mod.rs`) and the `null.panic()` route (`sema/call.rs`). Verify ST-01–ST-04, the task verify and the affected oracles. Rewrite the three `candidate_followups_spec_test` pins (AR-17). Land the red-tested suite with the fixes, `CHANGELOG.md`, and both limitations pages (#286, #290, #292 rows removed; #269 `null.panic()` row removed; the #283 row gains the `const` local form, PF-017). ✅ (completed: 2026-12-11 22:42; R1 `is_condition_value` in `check_opaque_arithmetic`; R2 pointer expression evaluated under the prefix; R3 `writes_through_raw_binding` walks the path (`projection_ty`) and lifts E10023/E10024, sema `place_crosses_raw` lifts E10402; `null.panic()` → E10012; suite 21/21; three AR-17 pins rewritten; 21 oracle suites green (lib 632, candidate_followups 58, conditional_projection_residue 230+224, checker_conformance, closure_integrity, compile_fail, stage, …); CHANGELOG and both limitations pages updated)
- [x] 1.3.1 Run ST-17 for the phase (four profiles) and the new suite under `RDC_ASAN`/`RDC_UBSAN`; then the correctness and memory-safety reviews, then the semantics review (captures). Repair and re-verify findings. ✅ (completed: 2026-12-11 22:53; ST-17 base vs head: 944 jobs, 283 accepted byte-identical, 661 rejected identical, 0 differences; suite 21/21 under RDC_ASAN and RDC_UBSAN; memory safety: no findings; correctness: RV-001 doc placement fixed, RV-002 generic twin filed #293 and documented, RV-003 #283 row widened; semantics: SR-001 #129 row and changelog wording, SR-002 four tests added (red on base, green on head; suite 25/25), SR-003 filed #294 and documented, SR-004 `(unsafe null)` receiver fixed)
- [x] 1.3.2 Preview and run `make gate BASE=<phase 1 baseline>`; record the legs and counts. Commit (git-commit skill). ✅ (completed: 2026-12-11 23:44; make gate BASE=22a7d2e9: check (263 Rust test-result lines ok), ubsan, asan 51 suites; all selected legs passed)

**Verify (gate)**: `make gate BASE=<phase 1 baseline>`

## Phase 2: `ffi` header names and built-ins

> **Phase baseline tree**: recorded at phase start
> **Reasoning**: high — committed data derived from the pinned compilers; per-profile spelling

Reference: [Design](03-01-checks.md) R5, R6 · AR-02, AR-08, AR-09

- [x] 2.1.1 [spec-author] Write ST-05 and ST-06 (and the two exactness cases in `c_name_integrity_impl_test.rs`) in scratch; run red against the phase baseline. (gh:260, gh:266) ✅ (completed: 2026-12-11 23:36; ST-05/ST-06 written; derivation prototyped (build/tmp/g0/p2/derive.py); red on the phase-1 tree: 3 R-cases fail, 2 controls pass)
- [x] 2.2.1 Derive `c_decls.txt` and `c_builtins.txt` in the SDK image, implement the two `check_ffi_collisions` branches and the canonical spelling. Verify ST-05, ST-06, the exactness cases, `c_name_integrity_*`, and the task verify. Land with `CHANGELOG.md` and both limitations pages (#260, #266 rows removed). ✅ (completed: 2026-12-11 23:36; c_decls.txt (448 lines) and c_builtins.txt (1,303 lines, 9 legs incl. rc24) derived; check_ffi_collisions branches + per-leg canonical spelling; c_name_integrity_impl_test 28/28 in the SDK image and both rc24 cases on the host (16.2-rc24); CHANGELOG and both limitations pages (#260, #266 rows removed; §7 text; vbcc not judged))
- [x] 2.3.1 Run ST-17 for the phase; then the correctness, memory-safety and emission-integrity reviews. Repair and re-verify findings. ✅ (completed: 2026-12-11 23:36; ST-17 over phases 1-4: 944 jobs, 283 accepted byte-identical, 661 rejected identical, 0 differences; correctness re-review: phase 2 blast radius clean; memory safety: no findings; emission integrity: no finding on phase 2)
- [x] 2.3.2 Preview and run `make gate BASE=<phase 2 baseline>`; record the evidence. Commit. ✅ (completed: 2026-12-12 00:40; make gate BASE=09856dae on the final tree: check (263 ok result lines), ubsan 23 suites, asan 51 suites, corpus-amiga, differential; all selected legs passed (first run hit the unrelated flaky driver test, filed #296))

**Verify (gate)**: `make gate BASE=<phase 2 baseline>`

## Phase 3: Imported members and generic dot forms

> **Phase baseline tree**: recorded at phase start
> **Reasoning**: xhigh — checker parity across modules and per-instance lowering of dot forms

Reference: [Design](03-01-checks.md) R4, R7 · AR-01, AR-10, AR-11

- [x] 3.1.1 [spec-author] Write ST-07–ST-13 in scratch; run red against the phase baseline (ST-12 and ST-13 are controls). (gh:258, gh:269) ✅ (completed: 2026-12-11 23:36; ST-07–ST-13 written; red on the phase-1 tree: 12 R-cases fail (p3-red.log), the concrete-field control passes)
- [x] 3.2.1 Implement R7 (`sema/expr.rs`, `sema/call.rs`, generic inference, `consts`) and the R4 generic dot forms (`sema/call.rs`, `own/instance_check.rs`). Rewrite the AR-17 dot-call pins. Verify ST-07–ST-13, the task verify and the affected oracles. Land with `CHANGELOG.md` (Breaking: AR-19) and both limitations pages (#258 row removed, the qualified label recorded under #150; #269 narrowed to shape 3 and `c.m.panic()`). ✅ (completed: 2026-12-11 23:36; judged type in assignment, member/dot-call receivers, arrays, null-arm conditionals; judged generic arguments recorded only where no earlier argument fixes the parameter (RV-001); x.panic()/c.v.assert(m) as free forms; AR-17 pins rewritten; residuals filed #295 (q.id(), array local passed whole) and documented; qualified label under #150; CHANGELOG Breaking entries)
- [x] 3.3.1 Run ST-17 for the phase and the suite under the sanitizers; then the correctness and memory-safety reviews, then the semantics and emission-integrity reviews. Repair and re-verify findings. ✅ (completed: 2026-12-11 23:36; correctness RV-001..RV-007 (RV-001/002/006 fixed, RV-003/004 docs, RV-005 evidence, RV-007 documented under #295); emission audit MAJOR fixed (unsafe/dot/array-literal args); semantics SR-001..SR-004 fixed or documented; memory safety: no findings; suite 56/56)
- [x] 3.3.2 Preview and run `make gate BASE=<phase 3 baseline>`; record the evidence. Commit. ✅ (completed: 2026-12-12 00:40; make gate BASE=09856dae on the final tree: check (263 ok result lines), ubsan 23 suites, asan 51 suites, corpus-amiga, differential; all selected legs passed (first run hit the unrelated flaky driver test, filed #296))

**Verify (gate)**: `make gate BASE=<phase 3 baseline>`

## Phase 4: Generic `switch` scrutinees

> **Phase baseline tree**: recorded at phase start
> **Reasoning**: xhigh — per-instance typing of generic expressions

Reference: [Design](03-01-checks.md) R8 · AR-12

- [x] 4.1.1 [spec-author] Write ST-14–ST-16 in scratch; run red against the phase baseline. (gh:247) ✅ (completed: 2026-12-11 23:36; ST-14–ST-16 written; red on the phase-1 tree: 3 R-cases fail, 4 controls pass)
- [x] 4.2.1 Implement R8 (sema scrutinee record, `own/instance_check.rs` resolver). Verify ST-14–ST-16, the task verify and the affected oracles. Land with `CHANGELOG.md` and both limitations pages (#247 row removed or narrowed to the unresolved shapes). ✅ (completed: 2026-12-11 23:36; ScrutineeShape recorded in sema, typed per instance (calls, dot calls, conditionals, negation, index, operations, locals from member reads); #247 rows removed; #203 gaps found in testing commented and documented)
- [x] 4.3.1 Run ST-17 for the phase; then the correctness and emission-integrity reviews. Repair and re-verify findings. ✅ (completed: 2026-12-11 23:36; covered by the combined phases 2-4 reviews above (correctness, emission integrity, semantics, memory safety))
- [x] 4.3.2 Preview and run `make gate BASE=<phase 4 baseline>`; record the evidence. Commit. ✅ (completed: 2026-12-12 00:40; make gate BASE=09856dae on the final tree: check (263 ok result lines), ubsan 23 suites, asan 51 suites, corpus-amiga, differential; all selected legs passed (first run hit the unrelated flaky driver test, filed #296))

**Verify (gate)**: `make gate BASE=<phase 4 baseline>`

## Phase 5: Close-out and delivery

> **Phase baseline tree**: the plan baseline tree, for the close-out gate
> **Reasoning**: high — whole-change review and delivery

- [x] 5.1.1 Run the whole-diff correctness, semantics, memory-safety and emission-integrity reviews in waves of two; repair findings. Reconcile `CHANGELOG.md`, both limitations pages, the release index and the roadmap; check the changed links. ✅ (completed: 2026-12-12 00:40; whole-diff close-out review: no critical; CR-01 fixed in code (loop elements judged), CR-02..CR-08 fixed or documented (#199, #203 comments); suite 60/60; CHANGELOG, both limitations pages, release index and roadmap reconciled)
- [x] 5.1.2 Preview and run the close-out `make gate BASE=<plan baseline>` (plus `make site-check` if a changed public page is not selected); record the evidence. Commit. ✅ (completed: 2026-12-12 00:40; the same gate is the close-out gate: its legs equal the selection from 22a7d2e9 and run the full suites on the final tree; phase 1 had its own gate. ST-17 over phases 1-4 from 22a7d2e9: 944 jobs, 0 differences)
- [x] 5.1.3 Deliver (AR-04): one batched push of `develop`; close each fully fixed issue with evidence and set its project card to Done; comment the residual on any issue that stays open. ✅ (completed: 2026-12-12 00:41; pushed develop 22a7d2e9..14f16473; closed #247 #258 #260 #266 #286 #290 #292 with evidence, cards Done; #269 commented and kept open for its post-G4 residuals; qualified label recorded on #150)

**Verify (gate)**: `make gate BASE=<plan baseline>`

### Execution note (AR-20)

Phases 2–4 were implemented in stacked worktrees while the phase 1 gate ran, reviewed together (correctness, emission integrity, semantics, memory safety), and are gated together: tasks 2.3.2, 3.3.2 and 4.3.2 are one `make gate BASE=<phase 1 commit>`, and the close-out gate (5.1.2) runs from the plan baseline.

## Dependencies

Phase 1 → 2 → 3 → 4 → 5. Phases 3 and 4 both touch `own/instance_check.rs`; phase 4 builds on phase 3's dot-call lookup.

## Success criteria

1. All tasks complete, with the [acceptance criteria](01-requirements.md#acceptance-criteria) met.
2. Every gate passes; no warnings or errors are introduced.
3. No dead code; the documentation follows the code.
4. No unresolved critical or major review finding.
