# Execution Plan: A-normal-form lowering and move authority (G3)

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-17 11:03
> **Progress**: 0/38 tasks (0%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `9fcd32eb` on `develop` (post-G2, #336 split, AR-04 ruling)
> **Plan baseline**: `9fcd32eb` (commit the plan before Phase 1 and use that commit/tree as the baseline)
> **Pre-plan evidence**: AR-23 spike in [05-findings.md](05-findings.md) (m68k GCC +0.08%, vbcc +0.22% total; all programs within 1%)

## Overview

Follow the [ambiguity register](00-ambiguity-register.md) (AR-01–AR-14). Phases 1–5 each follow
spec tests → red → implementation → green → implementation tests/checkpoint. Phase 1 records the
baseline and the G3 issue snapshot. Phase 2 establishes the IR `check` statement and ANF verifier
invariant. Phase 3 lowers effects and runtime checks in the front end. Phase 4 makes the concrete
plan the move authority (#337). Phase 5 removes the retired backend decisions and `order` facade
items and completes issue fixes. Phase 6 runs acceptance, triage and close-out.

**Update this document after each completed task** with
`python3 "${CODEOPS_PLUGIN_ROOT}/scripts/codeops_plan.py" mark --plan plans/anf-lowering --task <id> --state <state>`.

## Implementation Phases

| Phase | Subject | Tasks |
|---|---|---:|
| 1 | Baselines, AR-23 record, issue snapshot and behavior oracle | 4 |
| 2 | ANF IR statement set and verifier invariant | 6 |
| 3 | ANF lowering, runtime checks and sequencing fixes | 8 |
| 4 | Move authority (#337) | 9 |
| 5 | Backend cleanup, facade shrink and issue batch | 7 |
| 6 | Acceptance, triage and close-out | 4 |

**Total: 38 tasks across 6 phases**

> **Execution rule — applies to every agent executing this plan:** the task checkboxes in the phase
> sections below are the single source of truth. Every task line appears exactly once. After each
> transition mark `implemented` (`[~]`), then `done` (`[x]`) after verification, or `blocked` (`[!]`)
> with a short note; resume the first `[~]`, then the first `[ ]`. Never batch marks. Keep the phase
> baseline tree in the phase header and keep findings in `05-findings.md`.
>
> **Checkpoint rules:** each phase ends with a gate over `BASE=<phase baseline>`, an independent
> review (correctness + emission-integrity + memory-safety, plus semantics-reviewer on Phases 2–4),
> and resolution of critical/major findings. Apply the AGENTS.md prime directive (re-evaluate both
> known-limitations pages) after every task. Do not include plan identifiers in source/doc comments.

## Dependencies

```
Phase 1 (baseline/oracle)
    ↓
Phase 2 (ANF IR/verifier)
    ↓
Phase 3 (lowering/checks) ──→ Phase 4 (move authority #337)
                                   ↓
                              Phase 5 (backend cleanup/facade/issues)
                                   ↓
                              Phase 6 (acceptance/close)
```

## Phase 1: Baselines, issue snapshot and behavior oracle

> **Phase baseline tree**: _recorded by exec-plan at phase start_
> **Expected modifications**: `compiler/tests/{evaluation_order_and_temporaries,eval_emission_integrity}_spec_test.rs`, new `compiler/tests/anf_lowering_spec_test.rs`, `plans/anf-lowering/{02-current-state,05-findings}.md`, `codeops/file-size-decisions.md` · **Reasoning**: high — freeze the baseline and issue set before changing behavior

- [ ] 1.1.1 [spec-author] Write the behavior-oracle cases ST-01–ST-06 from `07-testing-strategy.md` into `evaluation_order_and_temporaries_spec_test.rs`, `eval_emission_integrity_spec_test.rs` and `anf_lowering_spec_test.rs`; include #128, #132, #133 and the fault/error cases.
- [ ] 1.1.2 Run the new spec tests and record the red result (which cases fail before Phase 3; green controls stay green) in `05-findings.md`.
- [ ] 1.2.1 Record Phase-1 measurements and baseline: `make bench-fast` / target and compile baselines (matched toolchain/flags), emission baseline, issue snapshot verification in `02-current-state.md`, and confirm the AR-23 spike table; verify `codeops/file-size-decisions.md` verdicts for touched files.
- [ ] 1.3.1 Run the Phase-1 checkpoint (`make gate BASE=<phase 1 baseline>` plus review); update `05-findings.md`.

**Verify (gate)**: `make gate BASE=<phase 1 baseline>`

## Phase 2: ANF IR statement set and verifier invariant

> **Phase baseline tree**: _recorded by exec-plan at phase start_
> **Expected modifications**: `compiler/front/src/ir.rs`, `compiler/front/src/ir/verify*`, `compiler/front/src/ir/checks.rs` (if split), `compiler/tests/{ir_verifier_spec_test,ir_verifier_impl_test,determinism_spec_test}.rs`, `compiler/tests/anf_lowering_spec_test.rs` · **Reasoning**: xhigh — define the IR contract before lowering and emission depend on it

- [ ] 2.1.1 [spec-author] Write ST-07–ST-10 verifier/determinism cases from `07-testing-strategy.md` in `ir_verifier_spec_test.rs`, `ir_verifier_impl_test.rs`, `anf_lowering_spec_test.rs` and `determinism_spec_test.rs`; include the nested-effect seeds and the ANF-heavy generic determinism program.
- [ ] 2.1.2 Run ST-07–ST-10 and record the red result (missing `Statement::Check`/`nested effect`/determinism cases).
- [ ] 2.2.1 Add `CheckCode`, `Statement::Check { code, condition }`, pure `ValueKind::IsNaN` and the compiler-temp helpers in `compiler/front/src/ir.rs` (`ir/checks.rs` if needed) per `03-01` and AR-04; keep `ir/actions`/facade compiling.
- [ ] 2.2.2 Add `Invariant::NestedEffect` and the pure-value/effects-at-statement-level checks to `ir/verify.rs` and `ir/verify/*`; add removal/mutation seeds in `ir/verify/seeds_anf.rs` and update `ir/verify/tests.rs` per `03-01` (AR-04).
- [ ] 2.2.3 Extend `determinism_spec_test.rs` and add temp/CFG numbering checks; verify ST-07–ST-10 green.
- [ ] 2.3.1 Add implementation tests in `ir_verifier_impl_test.rs` and run the Phase-2 checkpoint (`make gate BASE=<phase 2 baseline>`); update `05-findings.md`.

**Verify (gate)**: `make gate BASE=<phase 2 baseline>`
**Emission check**: `make emission-diff BASE=<plan baseline>` (no C change expected in Phase 2; record)

## Phase 3: ANF lowering and runtime checks

> **Phase baseline tree**: _recorded by exec-plan at phase start_
> **Expected modifications**: `compiler/front/src/own/lower/*` (new `checks.rs`, `sequence.rs`), `own/{call,expr,place,statements,sequencing,loops/*}.rs`, `compiler/cbackend/src/codegen/{function/*,program/*,expr/*,control.rs,guards}` (new statement rendering), `compiler/tests/anf_lowering_{spec,impl}_test.rs`, existing order/emission suites · **Reasoning**: xhigh — changes evaluation order, guards and ownership placement across the language

- [ ] 3.1.1 [spec-author] Write/extend ST-10–ST-14 sequencing, check placement, template/closure/intrinsic lowering and issue cases in `anf_lowering_spec_test.rs`, `evaluation_order_and_temporaries_spec_test.rs`, `eval_emission_integrity_spec_test.rs`; cover #128/#129/#130/#132/#133/#134/#306/#331/#334 and short-circuit/conditional fault paths.
- [ ] 3.1.2 Run the Phase-3 spec tests and record the red result before implementation.
- [ ] 3.2.1 Implement `own/lower/checks.rs` and forward the division/remainder, bounds and float-conversion checks from value/index/cast/discard lowering per `03-02` (AR-05); add `Check` rendering and `IsNaN` rendering in the backend (`codegen/checks.rs`, `function/statements.rs`, `expr/operators.rs`); remove guard classification from the affected value paths.
- [ ] 3.2.2 Implement source-order effect sequencing (temporaries as `assign`, pure literals/operators) in `own/lower/value.rs` and helpers; dissolve the heuristic pinning in `own/sequencing.rs` and update `own/call.rs`/`own/statements.rs` hooks per `03-01` (AR-04); keep pure conditionals compact.
- [ ] 3.2.3 Implement explicit CFG lowering for effectful short-circuit/`?:` expressions and loop conditions in `own/lower/conditionals.rs`, `own/lower/loops/*` and `ir/control.rs`; verify checks/effects run only on evaluated paths (ST-04, #115/#117/#136/#139/#306/#331/#334).
- [ ] 3.2.4 Lower templates, capturing/capture-less closures and intrinsics to plain IR statements/values in `own/lower/*`, `own/call.rs` and `own/program.rs`/initializer lowering per `03-04` (AR-07); remove the retired value forms from the front-end output.
- [ ] 3.2.5 Apply the order/placement fixes and tests for #128, #129, #130, #132, #133, #134, #157, #202, #289, #328, #331; update `05-findings.md` issue rows as each becomes green.
- [ ] 3.3.1 Add implementation tests in `anf_lowering_impl_test.rs`, run `make emission-diff BASE=<plan baseline>` and record categorized deltas/approved corrections, then run the Phase-3 checkpoint (`make gate BASE=<phase 3 baseline>`).

**Verify (gate)**: `make gate BASE=<phase 3 baseline>`
**Emission check**: `make emission-diff BASE=<plan baseline>` (list all differences; only approved corrections allowed)

## Phase 4: Move authority (#337)

> **Phase baseline tree**: _recorded by exec-plan at phase start_
> **Expected modifications**: `compiler/front/src/ir/actions.rs`, `ir/actions/{analysis,stores,conditionals,exits,temps,initializers,initializers/*,discards}.rs`, `ir/verify*`, `compiler/front/src/backend.rs`/`backend/ALLOWLIST`, `compiler/cbackend/src/codegen/{function/*,guards/*,program/*,cleanup/returns.rs,arms.rs,array_arms.rs,plan.rs}`, `compiler/tests/move_authority_{spec,impl}_test.rs` · **Reasoning**: xhigh — changes every emitter move/store form and the plan/facade contract

- [ ] 4.1.1 [spec-author] Write ST-11–ST-13 move-fact, alias-capture, initializer-move, discard-form and verifier-seed cases in `move_authority_spec_test.rs`, `move_authority_impl_test.rs` and `ir_verifier_spec_test.rs`; include #306, #323, #325–#329 and #334 programs.
- [ ] 4.1.2 Run the Phase-4 spec tests and record the red result (missing move facts/`invalid move` seeds).
- [ ] 4.2.1 Add `MoveSource`, `MovePlan`, `AliasCapture`, `MoveStrategy`, `ConditionalForm` and `DiscardForm` types and `BodyPlan`/`InitializerPlan` lookups per `03-03` (AR-06); expose read-only lookups through `backend.rs` `PlanView`/`RecipeView` and update `ALLOWLIST` (`ir` rows only).
- [ ] 4.2.2 Fill move facts in the planner for stores, raw-pointee moves, arm storage roots, exit/return/arm source clearing and conditional strategies in `ir/actions/{analysis,stores,exits,conditionals,temps}.rs` (AR-06).
- [ ] 4.2.3 Fill initializer move facts, literal forms, pins/move-outs and the concrete `DiscardForm` in `ir/actions/{initializers,initializers/*,discards}.rs`; verify #323 at fixed-array `T` and per-instance specialization.
- [ ] 4.2.4 Make the emitter read move facts in `codegen/function/*`, `guards/storage.rs`, `guards/move_expr.rs`, `cleanup/returns.rs`, `arms.rs`, `array_arms.rs`, and `plan.rs`; remove `value_moves_pointee`, `arm_has_storage_root`, `arm_consumes_target`, `consumed_pointees`, `take_alias_address`, `emit_take_alias`, `storage_move_zero_expr`/`place_move_zero_expr` heuristics and all `planned_or` move fallbacks (AR-06).
- [ ] 4.2.5 Make the emitter read initializer move facts in `program/init_*`; remove `init_carries_owner`, `init_arm_moves`, `materialize_init_moved_conditional`, `emit_init_moved_*`, `init_literal_stays_compound`, `emit_init_pin_moves`, `note_init_move_out`/`push_init_move_out` heuristics; keep `init_views`/`init_materialize` per `03-03`.
- [ ] 4.2.6 Add `Invariant::InvalidMove` and the move-fact removal seeds in `ir/verify/seeds_moves.rs`; wire verifier checks of plan facts against ownership obligations (ST-13).
- [ ] 4.3.1 Run `make emission-diff BASE=<plan baseline>`, confirm byte-identical C except approved corrections with tests, verify #306/#323/#325–#329/#334, and run the Phase-4 checkpoint (`make gate BASE=<phase 4 baseline>`).

**Verify (gate)**: `make gate BASE=<phase 4 baseline>`
**Emission check**: `make emission-diff BASE=<plan baseline>` (byte-identical except approved corrections)

## Phase 5: Backend cleanup, facade shrink and issue batch

> **Phase baseline tree**: _recorded by exec-plan at phase start_
> **Expected modifications**: `compiler/cbackend/src/codegen/{guards*,checks.rs,expr/*,function/*,program/*,control.rs,cleanup/*}`, `compiler/front/src/ir.rs`, `ir/guards.rs`, `compiler/front/src/backend.rs`, `backend/ALLOWLIST`, `compiler/tests/{backend_boundary,drop_boundary}_spec_test.rs` (records only), `compiler/tests/anf_lowering_spec_test.rs`, `05-findings.md` · **Reasoning**: xhigh — deletes retired backend decisions and shrinks the facade without breaking strict C or boundary guarantees

- [ ] 5.1.1 [spec-author] Write ST-15–ST-18 backend-absence/facade-source/output/issue-triage tests in `move_authority_impl_test.rs`, a focused boundary suite or the existing boundary suites; assert no guard/template/closure/intrinsic/move predicate, no `order` facade row, and the snapshot issue checks.
- [ ] 5.1.2 Run the Phase-5 spec/absence tests and record the red result.
- [ ] 5.2.1 Remove the backend guard pass (`guards/emit.rs`, guard traversal/parts in `guards.rs`, `guards/checks.rs` formula helpers, `trap_expression`, `emit_guards` calls in `function/*`, `control.rs`, `program/*`, `cleanup/returns.rs`, `array_store.rs`, `array_fill.rs`, `struct_store.rs`); keep only `codegen/checks.rs::emit_check` output and remove `ir/guards.rs`/`backend::ir::{value_needs_guards, value_has_materialize}` (AR-05).
- [ ] 5.2.2 Remove template/closure/intrinsic/update lowering and retired value rendering from `codegen/expr/{calls,operators}.rs`, `expr.rs`, `guards*`, `function/*`, `program/*`; ensure no backend code branches on retired `ValueKind` forms (AR-07).
- [ ] 5.2.3 Remove the remaining `order`-tagged facade items from `backend.rs` and `backend/ALLOWLIST` (`Ownership::hook_wrappers`, `Sema::{closures, lambda_spans}`, `own::{pin_positions, HookCallback, HookWrapper, OperandClass}` and members); update exact counts and verify `backend_boundary_spec_test`/`drop_boundary_spec_test` (AR-13).
- [ ] 5.2.4 Apply/confirm all G3 batch issue fixes and tests (#108, #110, #115, #117, #128–#130, #132–#134, #136, #139, #157, #202, #289, #306, #323, #325–#329, #331, #334); record every fix or re-batch reason in `05-findings.md` (AR-08).
- [ ] 5.3.1 Add implementation tests, run `make emission-diff BASE=<plan baseline>` (only approved corrections), `make bench-compare` (1% guard), strict C shape checks, and the Phase-5 checkpoint (`make gate BASE=<phase 5 baseline>`).

**Verify (gate)**: `make gate BASE=<phase 5 baseline>`
**Emission check**: `make emission-diff BASE=<plan baseline>`; `make bench-compare`

## Phase 6: Acceptance, triage and close-out

> **Phase baseline tree**: _recorded by exec-plan at phase start_
> **Expected modifications**: `docs/known-limitations.md`, `site/guide/known-limitations.md`, `CHANGELOG.md`, `plans/00-roadmap.md`, `plans/v1.5.0-release/00-index.md`, `requirements/RD-03-anf-lowering.md` (status only if required), `plans/anf-lowering/{05-findings,00-index,99-execution-plan}.md` · **Reasoning**: high — final evidence and documentation reconciliation

- [ ] 6.1.1 Re-evaluate and update both known-limitations pages (remove/narrow every G3-fixed issue row, add any residual limit), `CHANGELOG.md`, roadmap, release index and RD-03 status per AGENTS.md.
- [ ] 6.2.1 Run final measurements: `make asan`, `make ubsan`, `make fuzz-smoke`, `make bench-compare` against the G3 baseline, and `make emission-diff BASE=<plan baseline>`; record results and any justified residual in `05-findings.md`.
- [ ] 6.2.2 Run `make verify`; record the acceptance matrix in `05-findings.md`; close #337 and #46 after their acceptance criteria pass; keep #147 open for G4; close or re-batch every snapshot G3 issue with a link to its test/reason.
- [ ] 6.3.1 Whole-plan review (correctness, semantics, memory-safety, emission-integrity), reconcile findings, mark plan complete, update roadmap/release index; file follow-ups for anything deferred (including AR-11 legacy splits).

**Verify (gate)**: `make verify`
**Emission check**: `make emission-diff BASE=<plan baseline>`

## Success Criteria

**Feature is complete when:**

1. All 38 tasks completed and every phase gate green.
2. RD-03 acceptance criteria 1–9 and #337 acceptance criteria 1–3 are evidenced in `05-findings.md`.
3. `make verify`, `make asan`, `make ubsan`, `make bench-compare`, `make fuzz-smoke` and `make emission-diff` pass; emission differs from baseline only for approved corrections with tests.
4. G3 issue batch is closed/re-batched with reasons; #337/#46 closed as applicable, #147 open for G4.
5. Known limitations, site summary, CHANGELOG, roadmap and release index reconciled; no new warnings/dead code; no plan identifiers in source comments.
