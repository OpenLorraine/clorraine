# Execution Plan: Candidate cleanup

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-12
> **Progress**: 0/14 tasks (0%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `b448988e` (`develop`)
> **Plan baseline tree**: `b448988e` plus the plan commit (code identical to `b448988e`)
> **Start note (PF-11)**: phase 1 and the phase 2 spec suite and implementation were written before the preflight finished and before the plan commit; phase 1 red evidence came from the old helper and phase 2 red from the tree before the `own/expr.rs` change. Phases 1 and 2 share one gate run. Later red evidence uses a baseline build in a scratch worktree.

## Overview

Fix the flaky driver test first (#296), then the store `unsafe` prefix (#294), the volatile dot calls (#261), and the wide-text width with its A500 proof (#263). Phase 5 closes out and delivers.

**🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---:|
| 1 | Flaky GNU-line test (#296) | 2 |
| 2 | Store prefix coverage (#294) | 3 |
| 3 | Volatile dot calls (#261) | 3 |
| 4 | Exact `textWidth` (#263) | 3 |
| 5 | Close-out and delivery | 3 |

**Total: 14 tasks across 5 phases**

> **⚠️ EXECUTION RULE:** these checkboxes are the single source of truth. Mark `[~]` with an `implemented:` time on implementation, `[x]` with a `completed:` time after verification, and `[!]` with `Blocked:` and a reason. Take every time from the clock.

### Start conditions

Record the plan baseline tree at execution start. Run every probe and gate with `timeout`, `nice` and `ulimit -f 1048576`, scratch under `build/tmp/cand`, at most two reviewers at a time, and no worktree writes during a gate. Re-evaluate the known limitations after every task (AGENTS.md prime directive).

**Task verify**: `make -C docker exec CMD="cargo test --lib clorraine::build"` and, once it exists, `make -C docker exec CMD="cargo test --test candidate_cleanup_spec_test -- --test-threads=2"`

**Task verify evidence**: 5 tests observed (`clorraine::build::tests`) on `b448988e`, 2026-12-12.

## Phase 1: Flaky GNU-line test (#296)

> **Phase baseline tree**: the plan baseline tree
> **Reasoning**: medium — test-only race fix with probabilistic red evidence

Reference: [Design](03-01-design.md) R1 · AR-02, AR-15

- [ ] 1.1.1 [spec-author] Write ST-01 in `build.rs` tests; run it against the old helper repeatedly (bounded, at least 20 runs) and record the failure count; if none, record the deterministic write-handle probe instead (AR-15). (gh:296)
- [ ] 1.2.1 Implement the readiness wait in `stand_in_compiler`, drop `compile_stand_in`'s retry; verify ST-01, ST-02 and the task verify; correctness review; `make gate BASE=<phase 1 baseline>`; commit with CHANGELOG (Fixed). (gh:296)

**Verify (gate)**: `make gate BASE=<phase 1 baseline>`

## Phase 2: Store prefix coverage (#294)

> **Phase baseline tree**: recorded at phase start
> **Reasoning**: high — rejects programs that build today (Breaking)

Reference: [Design](03-01-design.md) R2 · AR-05, AR-11

- [ ] 2.1.1 [spec-author] Write ST-03–ST-05b in `compiler/tests/candidate_cleanup_spec_test.rs`; run red against the phase baseline (ST-03/ST-04 red, ST-05 green). (gh:294)
- [ ] 2.2.1 Implement R2 in `own/expr.rs`; verify ST-03–ST-05, the task verify, and the affected oracles (`g0_leftovers`, the raw-store and `unsafe` suites); CHANGELOG (Breaking), both limitations pages (#294 row removed). (gh:294)
- [ ] 2.3.1 ST-11 for the phase; suite under `RDC_ASAN`/`RDC_UBSAN`; correctness + semantics reviews, then memory-safety audit; repair; `make gate BASE=<phase 2 baseline>`; commit. (gh:294)

**Verify (gate)**: `make gate BASE=<phase 2 baseline>`

## Phase 3: Volatile dot calls (#261)

> **Phase baseline tree**: recorded at phase start
> **Reasoning**: high — new route to the existing emitter under the pre-gate rule

Reference: [Design](03-01-design.md) R3 · AR-03, AR-04, AR-12

- [ ] 3.1.1 [spec-author] Write ST-06–ST-09 (with ST-08a, ST-08b); run red against the phase baseline. (gh:261)
- [ ] 3.2.1 Implement R3 (`sema/call.rs` three entry points, `own/instance_check.rs`, `own/call.rs`, `own/expr.rs`); verify ST-06–ST-09, the task verify and the affected oracles; CHANGELOG (Fixed), both limitations pages (#261 row removed, or narrowed under the AR-20 fallback), `site/language/mmio.md`. (gh:261)
- [ ] 3.3.1 ST-11 for the phase; correctness + semantics reviews, then emission-integrity + memory-safety audits; repair; `make gate BASE=<phase 3 baseline>`; commit. (gh:261)

**Verify (gate)**: `make gate BASE=<phase 3 baseline>`

## Phase 4: Exact `textWidth` (#263)

> **Phase baseline tree**: recorded at phase start
> **Reasoning**: high — m68k runtime change proven only on FS-UAE

Reference: [Design](03-01-design.md) R4, R5 · AR-06, AR-07, AR-13, AR-14

- [ ] 4.1.1 [spec-author] Write the `text-width` probe and its `CASES` row after `text-clip` (ST-10); build it against the phase baseline and run `make sdk-a500-fault-cleanup`; record the red line and the probe's run time against the 300 s window. (gh:263)
- [ ] 4.2.1 Implement R4 in `shim_hosted_amiga.c` and the `textWidth` doc comment; build hosted-amiga, hosted-amiga-13 and vbcc; `make sdk-a500-fault-cleanup` green with ST-10; AGENTS.md gate description, CHANGELOG (Fixed), both limitations pages (#263 removed). (gh:263)
- [ ] 4.3.1 Correctness + amiga-platform reviews; repair; `make gate BASE=<phase 4 baseline>` (selects `verify`); commit. (gh:263)

**Verify (gate)**: `make gate BASE=<phase 4 baseline>`

## Phase 5: Close-out and delivery

> **Phase baseline tree**: the plan baseline tree
> **Reasoning**: medium — review and delivery

- [ ] 5.1.1 Whole-diff close-out review (correctness); reconcile CHANGELOG, both limitations pages, the roadmap and the release index; ST-11 over the whole plan.
- [ ] 5.1.2 Close-out gate: the phase-4 `verify` run covers every leg the plan-base selection names when no file changed after it; otherwise `make gate BASE=<plan baseline>`. Record the evidence.
- [ ] 5.1.3 Push `develop` once; close #296, #261, #294, #263 with evidence and set their cards to Done; record the delivery here and in the roadmap.

**Verify (gate)**: `make gate BASE=<plan baseline>`
