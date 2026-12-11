# Execution Plan: v1.5.0 Candidate follow-ups

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-11 19:37
> **Progress**: 13/13 tasks (100%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `1b981b46` (`develop`)
> **Plan baseline tree**: `c6a3cb657c1c61f1086d72ca382403e9b1c4ff17` (snapshot of `de87c869`, 2026-12-11 14:56; AR-15)

## Overview

Fix #284 and #288 and add the #283 stopgap in the ownership checks (phase 1). Keep host stdout before a fault (#287, phase 2). Close out with whole-diff reviews, documentation, the close-out gate and the owner's tracker rulings (phase 3).

**🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---:|
| 1 | Ownership checks (#283 stopgap, #284, #288) | 7 |
| 2 | Host runtime flush (#287) | 3 |
| 3 | Close-out and handoff | 3 |

**Total: 13 tasks across 3 phases**

> **⚠️ EXECUTION RULE:** these checkboxes are the single source of truth. Mark `[~]` with an `implemented:` time on implementation, `[x]` with a `completed:` time after verification, and `[!]` with `Blocked:` and a reason. Take every time from the clock. Resume the first `[~]`, otherwise the first `[ ]`. A spec-author or red task records scratch evidence only. The live tree gets the exact red-tested tests together with their fix.

### Start conditions

Record the plan baseline tree from a snapshot at execution start, after the preflight commit (AR-15). Use it as phase 1's baseline. Run every probe and gate with `timeout`, `nice` and `ulimit -f 1048576`, with scratch under `$CODEOPS_TMPDIR` or `build/tmp`, at most two reviewers at a time, and no worktree writes during a gate. Re-evaluate both limitations pages after every change (AGENTS.md prime directive).

**Task verify**: `make -C docker exec CMD="cargo test --test candidate_read_checks_spec_test --test candidate_diagnostics_spec_test -- --test-threads=1"`

**Task verify evidence**: 92 tests observed (70 + 22) on `1b981b46`, 2026-12-11.

## Phase 1: Ownership checks

> **Phase baseline tree**: the plan baseline tree
> **Reasoning**: xhigh — ownership soundness and diagnostics that reject or accept user programs

Reference: [Compiler checks](03-01-compiler-checks.md) · R1–R3 · AR-02–AR-06, AR-12–AR-14

### Session 1.1: Specification tests

- [x] 1.1.1 [spec-author] Write ST-01–ST-05 (with ST-01b and ST-02a) in scratch — `compiler/tests/candidate_followups_spec_test.rs`. Verify with `--no-run` and the task verify. ✅ (completed: 2026-12-11 15:00; suite blob 2f225b9f, 42 tests; --no-run builds with no warnings; task verify 92/92 (70 + 22))
- [x] 1.1.2 Run the scratch suite against the phase-baseline sources: every R1–R3 case fails for the reason its row states, and every unchanged control passes. Record the red tree and the test blob. ✅ (completed: 2026-12-11 15:00; red tree aaee77ba (baseline sources + suite): 16 passed, 26 failed; 14 ST-01 accepted today; ST-01b E10600/E10024/E10024; ST-03 E10024 x5 and E10600+E10024; ST-05 E10600, two E10600, E10600+E10010; all 16 unchanged controls pass)

### Session 1.2: Implementation

- [x] 1.2.1 In scratch, implement R1 in `compiler/src/own/expr.rs` (every raw-crossing store path) and the kept-owner bookkeeping in `compiler/src/own/lower.rs`. Verify ST-01 and ST-02 green (ST-01b needs R2 and R3). ✅ (completed: 2026-12-11 15:06; scratch: kept_owner mark on Binding, split early return, check on the explicit-dereference and local store paths; the crossing walks the root binding's declared type (a member base or dotted path through raw records the pointee); an ST-01 shape (view of a conditional temporary) reaches lowered_temp_owners, so that half is added; suite 30/42, all ST-01, ST-02, ST-04 and the two ST-05 controls green; the 12 left need R2 or R3)
- [x] 1.2.2 In scratch, implement R2 (`compiler/src/own/place.rs`) and R3 (`compiler/src/own/expr.rs`). Verify the whole suite, the task verify, and the affected oracles listed in [07](07-testing-strategy.md#verification-commands). Land the exact red-tested suite with all three fixes. In the same change, add the `CHANGELOG.md` entries (with **Breaking** for the R1 shapes that built and ran, which excludes the body-level prefix form) and update both limitations pages: narrow #283 to its residual, replace #284 and #288 with #290, and add #289. ✅ (completed: 2026-12-11 15:13; R2 (writes_through_raw_binding in write_place) and R3 (prefix covers a bare dereference); suite 42/42 (blob 2f225b9f, the red-tested one); spec check OK; 17 suites green incl. lib 632, evaluation_order 103 (keep-owner oracles), conditional_projection_residue 230+224, closure_integrity 22, deep_type_walks 76, def_raw_store_integrity 29; CHANGELOG and both limitations pages updated)
- [x] 1.2.3 Run ST-07 for the compiler change (all four profiles), and run the new suite under `RDC_ASAN` and `RDC_UBSAN`. Record the evidence. ✅ (completed: 2026-12-11 15:14; ST-07 base (baseline clc) vs head over 285 inputs x 4 profiles: 316 accepted pairs byte-identical, 737 rejected pairs same stderr; status changes only in the probe cases (42 newly rejected ST-01 shapes, 27 newly accepted R2/R3 shapes, all strict-built), 18 intended diagnostic changes (ST-01b/03/05), no rejected program wrote C; prefix vs block twin C identical with #line removed; suite 42/42 under RDC_ASAN and RDC_UBSAN)

### Session 1.3: Hardening and gate

- [x] 1.3.1 Run the correctness and memory-safety reviews, then the semantics and emission-integrity reviews (AGENTS.md dispatch; waves of two). Repair and re-verify findings. ✅ (completed: 2026-12-11 17:00; correctness (RV-001 major, fixed by AR-16 in 0d0ed4ef, re-review closed), memory safety (no findings; #291 filed), semantics (SR-001 minor, docs fixed in cf8af563), emission integrity (no findings; #292 filed, #150 commented); ledger 05-findings.md)
- [x] 1.3.2 Preview and run `make gate BASE=<phase 1 baseline>`; record the legs, counts, and that the snapshot is unchanged. ✅ (completed: 2026-12-11 17:00; make gate BASE=c6a3cb65 on tree 790d609c (cf8af563): check, ubsan 22 suites, asan 50 suites, 8,651 Rust test passes, snapshot unchanged)

**Verify (gate)**: `make gate BASE=<phase 1 baseline>`

## Phase 2: Host runtime flush

> **Phase baseline tree**: `23c82dad4e48335153abff12b985da762fe3e53c` (snapshot of `d2021d6c`)
> **Reasoning**: medium — a two-line runtime change with existing oracle patterns

Reference: [Host runtime](03-02-host-runtime.md) · R4 · AR-07

- [x] 2.1.1 [spec-author] Add ST-06 to the suite in scratch, and run it red against the phase baseline: stdout is lost before each fault, while stderr's first line and the abnormal exit already hold. ✅ (completed: 2026-12-11 17:01; 4 ST-06 rows (suite blob e43176f4); red on the phase baseline: each aborts with SIGABRT and fails only the stdout assertion (stdout empty))
- [x] 2.2.1 In scratch, flush stdout in the host `cl_trap` and `cl_panic`. Verify ST-06 green, the two `probe_flush` suites, `deep_type_walks_spec_test`, `run_fault_spec_test`, and the host leg of ST-07 (only the shim text differs). Land the tests, the fix, `CHANGELOG.md`, and the #287 limitation update. ✅ (completed: 2026-12-11 17:01; fflush(stdout) first in host cl_trap and cl_panic; suite 49/49; evaluation_order 103 and front_end_limits 62 (probe_flush), deep_type_walks 76, run_fault 6 green; host ST-07: 64 accepted units differ only in the shim's flush and comment lines, 0 status changes, 224 rejected by both unchanged; CHANGELOG and both limitations pages (#287 removed))
- [x] 2.3.1 Run the correctness and memory-safety reviews, then `make gate BASE=<phase 2 baseline>`; record the evidence. ✅ (completed: 2026-12-11 17:51; correctness: no findings; memory safety: MS-001 minor (SIGPIPE on a closed reader), documented; make gate BASE=23c82dad on tree 32b0c86b (6878b62a): check, ubsan 22, asan 50, corpus-amiga, differential; 8,663 Rust test passes; snapshot unchanged)

**Verify (gate)**: `make gate BASE=<phase 2 baseline>`

## Phase 3: Close-out and handoff

> **Phase baseline tree**: the plan baseline tree, for the close-out gate
> **Reasoning**: high — whole-change review and owner rulings

- [x] 3.1.1 Run the whole-diff correctness, semantics, memory-safety and emission-integrity reviews in waves of two. Repair findings. Then reconcile `CHANGELOG.md`, both limitations pages (#283 residual, #289, #290), the release index and the roadmap, and check the changed links. ✅ (completed: 2026-12-11 18:42; whole-diff correctness (RV-001 struct stores, fixed AR-17; re-review closed it, RV-003 fixed/documented AR-18), semantics (SR-001 = RV-001; SR-002/003 docs), memory safety (F1/F2 fixed, F3 documented AR-19), emission integrity (no major; M1 fixed, M2 documented); suite 58/58 and 9 oracle suites green; CHANGELOG, both limitations pages, release index, roadmap reconciled; links checked)
- [x] 3.1.2 Preview and run the close-out `make gate BASE=<plan baseline>` (plus `make site-check` if a changed public page is not selected); record the evidence. ✅ (completed: 2026-12-11 19:28; make gate BASE=c6a3cb65 on tree b29fe6ad (a8c863a2): check, ubsan 22 suites, asan 50 suites, corpus-amiga, differential; 8,690 Rust test passes; make site-check build complete; snapshot unchanged)
- [x] 3.1.3 Request the owner's issue-close and project-card rulings (AR-10). Apply them, and record the handoff to `release-1.5.0`. ✅ (completed: 2026-12-11 19:37; owner rulings: #284, #287, #288 closed with evidence, cards Done; #283 kept open for G2 (stopgap and residual commented); #289-#292 stay Inbox, no milestone. Handoff: installer acceptance and publication stay with release-1.5.0)

**Verify (gate)**: `make gate BASE=<plan baseline>`

## Dependencies

Phase 1 → Phase 2 → Phase 3. R1 lands no later than R2 (PF-002). Phase 2 is independent in code, but its gate runs after phase 1's, so the evidence stays per phase.

## Success criteria

1. ✅ All tasks complete, with the [acceptance criteria](01-requirements.md#acceptance-criteria) met.
2. ✅ Every gate passes; no warnings or errors are introduced.
3. ✅ No dead code; the documentation follows the code.
4. ✅ No unresolved critical or major review finding.
