# Execution Plan: v1.5.0 Candidate follow-ups

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-11 14:19
> **Progress**: 0/12 tasks (0%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `1b981b46` (`develop`)

## Overview

Fix #284 and #288 and add the #283 stopgap in the ownership checks (phase 1). Keep host stdout before a fault (#287, phase 2). Close out with whole-diff reviews, documentation, the close-out gate and the owner's tracker rulings (phase 3).

**🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---:|
| 1 | Ownership checks (#283 stopgap, #284, #288) | 6 |
| 2 | Host runtime flush (#287) | 3 |
| 3 | Close-out and handoff | 3 |

**Total: 12 tasks across 3 phases**

> **⚠️ EXECUTION RULE:** these checkboxes are the single source of truth. Mark `[~]` with an `implemented:` time on implementation, `[x]` with a `completed:` time after verification, and `[!]` with `Blocked:` and a reason. Take every time from the clock. Resume the first `[~]`, otherwise the first `[ ]`. A spec-author or red task records scratch evidence only. The live tree gets the exact red-tested tests together with their fix.

**Task verify**: `make -C docker exec CMD="cargo test --test candidate_read_checks_spec_test --test candidate_diagnostics_spec_test -- --test-threads=1"`

**Task verify evidence**: 92 tests observed (70 + 22) on `1b981b46`, 2026-12-11.

## Phase 1: Ownership checks

> **Phase baseline tree**: _(recorded at phase start)_
> **Reasoning**: xhigh — ownership soundness and diagnostics that reject or accept user programs

Reference: [Compiler checks](03-01-compiler-checks.md) · R1–R3 · AR-02–AR-06, AR-12

### Session 1.1: Specification tests

- [ ] 1.1.1 [spec-author] Write ST-01–ST-05 in scratch — `compiler/tests/candidate_followups_spec_test.rs`. Verify with `--no-run` and the task verify.
- [ ] 1.1.2 Run the scratch suite against the phase-baseline sources: every R1–R3 case fails for its stated reason and every control passes. Record the red tree and the test blob.

### Session 1.2: Implementation

- [ ] 1.2.1 In scratch, implement R2 (`compiler/src/own/place.rs`), R3 and R1 (`compiler/src/own/expr.rs`). Verify ST-01–ST-05 green, then the task verify and the existing ownership oracles. Land the exact red-tested suite with the fix, `CHANGELOG.md` and both limitations pages.
- [ ] 1.2.2 Run ST-07 for the compiler change (all four profiles) and the new suite under `RDC_ASAN` and `RDC_UBSAN`. Record the evidence.

### Session 1.3: Hardening and gate

- [ ] 1.3.1 Run the correctness and memory-safety reviews, then the semantics and emission-integrity reviews (AGENTS.md dispatch; waves of two). Repair and re-verify findings.
- [ ] 1.3.2 Preview and run `make gate BASE=<phase 1 baseline tree>`; record the gate evidence (legs, counts, snapshot unchanged).

**Verify (gate)**: `make gate BASE=<phase 1 baseline tree>`

## Phase 2: Host runtime flush

> **Phase baseline tree**: _(recorded at phase start)_
> **Reasoning**: medium — a two-line runtime change with existing oracle patterns

Reference: [Host runtime](03-02-host-runtime.md) · R4 · AR-07

- [ ] 2.1.1 [spec-author] Add ST-06 to the suite in scratch and run it red against the phase baseline: stdout is lost before each fault, and stderr's first line and the abnormal exit already hold.
- [ ] 2.2.1 In scratch, flush stdout in the host `cl_trap` and `cl_panic`. Verify ST-06 green, the probe-flush oracles (`evaluation_order_and_temporaries_spec_test`, `front_end_limits_spec_test`), `run_fault_spec_test`, and the host leg of ST-07 (only the shim lines differ). Land the tests, the fix and the docs.
- [ ] 2.3.1 Run the correctness and memory-safety reviews, then `make gate BASE=<phase 2 baseline tree>`; record the evidence.

**Verify (gate)**: `make gate BASE=<phase 2 baseline tree>`

## Phase 3: Close-out and handoff

> **Phase baseline tree**: the plan baseline for the close-out gate
> **Reasoning**: high — whole-change review and owner rulings

- [ ] 3.1.1 Run the whole-diff correctness, semantics, memory-safety and emission-integrity reviews in waves of two. Repair findings, then reconcile `CHANGELOG.md`, both limitations pages, the release index and the roadmap, and check changed links.
- [ ] 3.1.2 Preview and run the close-out `make gate BASE=<plan baseline tree>` (plus `make site-check` if a changed public page is not selected); record the evidence.
- [ ] 3.1.3 Request the owner's issue-close and project-card rulings (AR-10), apply them, and record the handoff to `release-1.5.0`.

**Verify (gate)**: `make gate BASE=<plan baseline tree>`

## Dependencies

Phase 1 → Phase 2 → Phase 3. Phase 2 is independent in code, but its phase gate runs after phase 1's, so the evidence stays per phase.

## Success criteria

1. ✅ All tasks complete, with the [acceptance criteria](01-requirements.md#acceptance-criteria) met.
2. ✅ Every gate passes; no warnings or errors are introduced.
3. ✅ No dead code; the documentation follows the code.
4. ✅ No unresolved critical or major review finding.
