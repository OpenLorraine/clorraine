# Execution Plan: A-normal-form lowering and move authority (G3)

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-22 04:01
> **Progress**: 38/38 tasks (100%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `9fcd32eb` on `develop` (post-G2, #336 split, AR-04 ruling)
> **Plan baseline**: `5061c447bb643a17543190554a93dbbb32bab568` on `develop` (recorded in `02-current-state.md`/`05-findings.md`); use it for `BASE=<plan baseline>` and `make bench-base COMMIT=<plan baseline>`
> **Pre-plan evidence**: AR-23 spike in [05-findings.md](05-findings.md) (m68k GCC +0.08%, vbcc +0.22% total; lower-bound model, all programs within 1%); preflight report [00-preflight-report.md](00-preflight-report.md)

## Overview

Follow the [ambiguity register](00-ambiguity-register.md) (AR-01–AR-14). Phases 1–5 each follow
spec tests → red → implementation → green → implementation tests/checkpoint. Phase 1 records the
baseline, benchmarks and the G3 issue snapshot. Phase 2 establishes the shared IR descriptors,
concrete-instance planning surface and ANF verifier invariant (with default enforcement gated
off until Phase 5). Phase 3 lowers effects, updates/compound assignments, runtime checks
(including slice and constant-zero), templates/closures/hooks/intrinsics, and module initializers
in the front end and builds the concrete-instance check/effect planning. Phase 4 makes the
concrete plan the move authority (#337). Phase 5 removes the retired backend/front-end forms and
all `order` facade items, enables the ANF invariant by default, and completes issue fixes. Phase 6
runs acceptance, triage and close-out.

**Update this document after each completed task** with
`python3 "${CODEOPS_PLUGIN_ROOT}/scripts/codeops_plan.py" mark --plan plans/anf-lowering --task <id> --state <state>`.

## Implementation Phases

| Phase | Subject | Tasks |
|---|---|---:|
| 1 | Baselines, AR-23 record, issue snapshot and behavior oracle | 4 |
| 2 | ANF IR descriptors, concrete planning surface and verifier invariant | 6 |
| 3 | ANF lowering, runtime checks, high-level lowering, initializers | 8 |
| 4 | Move authority (#337) | 9 |
| 5 | Backend/front-end cleanup, facade shrink, invariant enable and issue batch | 7 |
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
> Red spec cases are held with `#[ignore = "<reason>"]` until Phase 3 and verified red with `--ignored` (AR-15); Phase 3 removes the holds. Spec-test expectations/C fragments are preserved except the owner-ruled #110 update (AR-12); #331's
> known-deviation marker is left untouched pending owner ruling. Run probes/gates with `timeout`,
> `nice`, `ulimit -f 1048576`, scratch under `$CODEOPS_TMPDIR` or `build/tmp`.

## Dependencies

```
Phase 1 (baseline/oracle/issue snapshot)
    ↓
Phase 2 (IR descriptors, concrete planning surface, verifier invariant gated)
    ↓
Phase 3 (lowering/checks/templates/closures/hooks/intrinsics/initializers)
    ↓
Phase 4 (move authority #337, emission-preserving against Phase-3 tree)
    ↓
Phase 5 (front/back cleanup, ALLOWLIST shrink, invariant enable, issue batch)
    ↓
Phase 6 (acceptance/close)
```

## Phase 1: Baselines, issue snapshot and behavior oracle

> **Phase baseline tree**: `7c3d6dbf03a51575e031aba81a4b7f2900d1a53e` (recorded 2026-12-17 at phase start; strict scope)
> **Expected modifications**: `compiler/tests/{evaluation_order_and_temporaries,eval_emission_integrity,initializer_actions,module_initializer_integrity}_spec_test.rs`, new `compiler/tests/anf_lowering_spec_test.rs`, `plans/anf-lowering/{02-current-state,05-findings}.md`, `codeops/file-size-decisions.md` · **Reasoning**: high — freeze the baseline, benchmarks and issue set before changing behavior

- [x] 1.1.1 [spec-author] Write the behavior-oracle cases ST-01–ST-06 from `07-testing-strategy.md` into `evaluation_order_and_temporaries_spec_test.rs`, `eval_emission_integrity_spec_test.rs` and `anf_lowering_spec_test.rs`; include #128, #132, #133, #331 shapes, per-profile fault contracts, slice/constant-zero/module-initializer cases and generic instances. Do not edit existing spec expectations/#110 markers (later superseded for #110 by the owner ruling of 2026-12-18). ✅ (completed: 2026-12-17 11:49; behavior-oracle cases written and red run recorded)
- [x] 1.1.2 Run the new spec tests and record the red result (which cases fail before Phase 3; green controls stay green) in `05-findings.md`. ✅ (completed: 2026-12-17 11:49)
- [x] 1.2.1 Record Phase-1 measurements and baseline: plan commit SHA; `make bench-base COMMIT=<plan baseline>` to write `build/perf/base.json` (matched toolchain/flags), `make bench-fast` for iteration only, target/compile baselines, emission baseline, issue snapshot verification in `02-current-state.md` (21 G3-table + #128/#132/#133 =24; #110 re-batched), verify `codeops/file-size-decisions.md` verdicts/refresh touched rows; record exact future `make bench`/`make bench-compare` commands. ✅ (completed: 2026-12-17 12:01; baseline commit, bench-base/head-fast/compile/shape, emission baseline and issue snapshot recorded)
- [x] 1.3.1 Run the Phase-1 checkpoint (`make gate BASE=<phase 1 baseline>` plus review); verify the held red cases with `--ignored` and confirm the live gate is green; update `05-findings.md`. ✅ (completed: 2026-12-17 13:32; Phase 1 gate (check, ubsan) passed; red replay recorded; review findings fixed)

**Verify (gate)**: `make gate BASE=<phase 1 baseline>`

## Phase 2: ANF IR descriptors, concrete planning surface and verifier invariant

> **Phase baseline tree**: `21d0b465a40543ebf635eff9c2161a5e531f0272` (recorded 2026-12-17 at phase start; strict scope)
> **Expected modifications**: `compiler/front/src/ir.rs`, `ir/concrete/{sites,slots}.rs`, `ir/actions.rs`, `ir/actions/{checks,lower}.rs` (new), `ir/verify*` (new `seeds_anf.rs` and updated existing seeds/tests), `ir/modifies.rs`, `backend.rs`, `backend/ALLOWLIST`, `compiler/tests/{ir_verifier_spec_test,ir_verifier_impl_test,anf_lowering_spec_test,determinism_spec_test}.rs` · **Reasoning**: xhigh — define the IR contract and concrete planning surface before lowering and emission depend on it

- [x] 2.1.1 [spec-author] Write ST-07–ST-10 verifier/determinism cases from `07-testing-strategy.md` in `ir_verifier_spec_test.rs`, `ir_verifier_impl_test.rs`, `anf_lowering_spec_test.rs` and `determinism_spec_test.rs`; use only surviving IR forms in final seeds (Call nested in binary/conditional/Check operand), include retired-form absence/source checks, invariant registry updates, per-profile determinism and generic instances. ✅ (completed: 2026-12-17 13:41; ST-07/ST-10 verifier and determinism cases added)
- [x] 2.1.2 Run ST-07–ST-10 and record the red result (missing Check descriptors/`nested effect`/determinism cases). ✅ (completed: 2026-12-17 13:41; Red result recorded: missing Check descriptors, NestedEffect and verify_anf)
- [x] 2.2.1 Add `CheckCode`, `CheckOperands`, `Statement::Check { code, operands }`, pure `ValueKind::IsNaN` and target-expression pure values (`SizeOf`/`OffsetOf` if needed), plus `PlannedCheck`/move-fact scaffold types in `ir/actions`/new modules; update exhaustive matches/operand traversal in `ir/concrete/{sites,slots}.rs`, `ir/actions.rs`, `ir/actions/*`, `ir/verify/*`, `ir/modifies.rs`, `own/generics.rs`, `own/instance_check.rs`, `own/loops/shape.rs`, `own/lower/discards.rs`, `own/statements.rs`, `backend.rs`/`ALLOWLIST` rows/counts; keep `ir/actions`/facade compiling. ✅ (completed: 2026-12-17 13:56; Implemented and targeted tests/boundary suites pass)
- [x] 2.2.2 Add `Invariant::NestedEffect` (including `Closure`/update/Guards/retired forms and pure check operands/planned Check decision checks) and seeds in `ir/verify/seeds_anf.rs`; update `ir/verify/tests.rs`, existing seed matches/tests and `compiler/tests/ir_verifier_*` invariant registry. **Gate default enforcement off** for ordinary compiles until the Phase-5 enable task; direct verifier/seed tests run in debug. Add the gating switch/check matching the existing `CLORRAINE_FORCE_IR_VERIFIER` debug pattern. ✅ (completed: 2026-12-17 13:56; Implemented and targeted tests/boundary suites pass)
- [x] 2.2.3 Extend `determinism_spec_test.rs` for per-profile byte identity and add temp/CFG numbering checks; add concrete-instance planning surface (`ir/actions/checks.rs`/`lower.rs` interfaces and `BodyPlan` records) so Phase 3 can populate them; verify ST-07–ST-10 green where applicable (final invariant-enable test remains a red/gated control until Phase 5). ✅ (completed: 2026-12-17 13:56; Implemented and targeted tests/boundary suites pass)
- [x] 2.3.1 Add implementation tests in `ir_verifier_impl_test.rs` and run the Phase-2 checkpoint (`make gate BASE=<phase 2 baseline>`); update `05-findings.md`. ✅ (completed: 2026-12-17 15:12; Phase 2 gate (check, ubsan, asan, corpus-amiga, differential) and emission diff passed)

**Verify (gate)**: `make gate BASE=<phase 2 baseline>`
**Emission check**: `make emission-diff BASE=<plan baseline>` (no C change expected in Phase 2; record)

## Phase 3: ANF lowering, runtime checks, high-level lowering and initializers

> **Phase baseline tree**: `1bb67ed0b73b686d28b4a7d6ea4159c636fb1e61` (recorded 2026-12-17 at phase start; strict scope)
> **Expected modifications**: `compiler/front/src/own/lower/*` (new `checks.rs`, `sequence.rs`), `own/initializer_lowering.rs` (new), `own/{call,expr,place,statements,sequencing,loops/*,generics,instance_check}.rs`, `compiler/front/src/ir/actions/{checks,lower}.rs` (new), `ir/actions.rs`, `ir/actions/*`, `ir/concrete/*`, `ir/modifies.rs`, `compiler/front/src/backend.rs`/`ALLOWLIST` (IR rows), `compiler/cbackend/src/codegen/{checks.rs (new),function/*,program/*,expr/*,control.rs,guards*,calls.rs,render.rs,plan.rs}`, `compiler/runtime/shim_{host,hosted_amiga,freestanding}.c`, `compiler/tests/anf_lowering_{spec,impl}_test.rs`, `template_*`/`runtime_value_integrity_*`/initializer suites, existing order/emission suites · **Reasoning**: xhigh — changes evaluation order, lowering, guards, templates/closures/hooks/intrinsics, initializers and ownership placement across the language

- [x] 3.1.1 [spec-author] Write/extend ST-01–ST-14 sequencing, check placement, slice/constant-zero, template/closure/hook/intrinsic lowering, module initializer and issue cases in `anf_lowering_spec_test.rs`, `evaluation_order_and_temporaries_spec_test.rs`, `eval_emission_integrity_spec_test.rs`, initializer/template suites; cover #128/#129/#130/#132/#133/#134/#331 and helper-shape cases; add the freestanding fault leg and the remaining ST-04–ST-06 edge combinations; record red. ✅ (completed: 2026-12-17 15:48; Phase 3 tests/red/issue fixes verified)
- [x] 3.1.2 Run the Phase-3 spec tests and record the red result before implementation. ✅ (completed: 2026-12-17 15:48; Phase 3 tests/red/issue fixes verified)
- [x] 3.2.1 Implement shared check descriptors + `ir/actions/checks.rs` concrete-instance planning and formula builders in `own/lower/checks.rs` for division/remainder (incl. constant-zero/MIN-1 zero placeholder and E11212 precedence), bounds, float conversion and slice ranges per `03-02` (AR-05); add `codegen/checks.rs` planned-condition rendering, `IsNaN` rendering in `expr.rs`/`operators.rs`, and update `function/statements.rs`/`unread.rs`/`ir/concrete/{sites,slots}.rs`/verifier/planner traversal. Remove guard classification from affected value paths and backend `codegen/calls.rs` slice guard; keep strict C and structured loop emission without new non-cleanup `goto`. ✅ (completed: 2026-12-18; planned check descriptors/conditions, body guard classification removal, and structured loop test checks verified)
- [x] 3.2.2 Implement source-order effect/observable-operand sequencing (temporaries as `assign`, pure literals/operators, explicit update/compound-assignment statements and snapshot law) in `own/lower/value.rs` and new `own/lower/sequence.rs`; adapt `own/sequencing.rs` analysis (no backend pin decision) and update `own/call.rs`/`own/statements.rs`/`own/loops.rs` hooks; replace `Materialize`/`DiscardThen`/`Statement::Guards` semantics with explicit statements/blocks (destination carrier, branch-local `MoveOut`/`MoveOutValue`, `Adopt`, `ReleaseTemp`, conditional projections) and remove their pre-Phase-3 emit paths. Keep pure conditionals compact. ✅ (completed: 2026-12-21 08:45; explicit statement/CFG lowering, source-order sequencing, check/discard settlement and phase-3 gate passed)
- [x] 3.2.3 Implement explicit CFG lowering for effectful/check short-circuit/`?:` expressions and loop conditions in `own/lower/conditionals.rs`, `own/loops/*` and `ir/control.rs`; extend structured loop emission (`own/loops/shape.rs`, `codegen/control.rs`) to carry check/effect test blocks without non-cleanup `goto`; verify checks/effects run only on evaluated paths (ST-04, #115/#117/#136/#139/#306/#331/#334). ✅ (completed: 2026-12-21 08:45; explicit check/effect branch CFG and structured loop test blocks; lazy evaluated-path checks verified, gate passed)
- [x] 3.2.4 Implement concrete-instance lowering of templates (`TemplateBuild` shim part calls/copies), closures/call targets/environment, FFI hook plans, and all intrinsics (`len`/`sizeof`/`offsetof`/`embed`/volatile/`assert`/`panic`/`slice`/`rawSlice`/`rawStr`/`boxAlloc`/`$text`) in `own/lower/*`, `own/call.rs`, `ir/actions/lower.rs`; add tiny shim helpers (`cl_assert_fail`, `cl_volatile_read/write*`); remove retired value forms from front-end output; keep backend rendering only normal calls/planned facts. Add `own/initializer_lowering.rs` lowering module initializers into existing IR `Function`/`Builder` bodies with `InitializerPlan`/`InitMove` facts; switch `program/init_functions.rs` to the IR statement renderer and remove backend initializer AST/guard/template/closures/intrinsics/move lowerers (`global_lower`, `global_intrinsics`, `init_templates`, `init_materialize`, `init_pins`, `init_literal`, `constant_arrays`, `operand_classes`, `global_init` lowering) while keeping only plan-driven spelling helpers. Keep the consumed value with the callee while its borrowed temporaries stay owned and released; the 2026-12-18 owner ruling fixed #110 and updated its spec test. ✅ (completed: 2026-12-21 08:45; templates, closures, hooks, intrinsics, assert/panic/volatile helpers and IR module initializers lowered; legacy backend lowerers removed; gate passed)
- [x] 3.2.5 Remove the Phase-1 `#[ignore]` holds after their fixes and run the previously ignored cases green; apply the order/placement/check/lowering fixes and tests for all Phase-3 issues (`#108, #115, #117, #128, #129, #130, #132, #133, #134, #136, #139, #157, #202, #289, #328, #331`) and update `05-findings.md` issue rows as each becomes green; record output/behavior exceptions each with a test and leave #331's marker untouched (the #110 spec test was later updated by the owner ruling of 2026-12-18). ✅ (completed: 2026-12-17 15:48; Phase 3 tests/red/issue fixes verified)
- [x] 3.3.1 Add implementation tests in `anf_lowering_impl_test.rs`, run `make emission-diff BASE=<plan baseline>` and record/categorize every expected ANF C delta (source order/source-line/no unexpected behavior) in `05-findings.md`, record the Phase-3 baseline commit, and run the Phase-3 checkpoint (`make gate BASE=<phase 3 baseline>`). Add an early benchmark size signal (`make bench-fast`/`bench-shape`) and contingency if a benchmark approaches 1%. ✅ (completed: 2026-12-21 08:45; Phase-3 gate make asan+make verify passed, final emission diff 1546 identical/587 differing/0 panics, bench-fast under 1%, reviews resolved)

**Verify (gate)**: `make gate BASE=<phase 3 baseline>`
**Emission check**: `make emission-diff BASE=<plan baseline>` (review and categorize all expected ANF deltas; not byte-identity)

## Phase 4: Move authority (#337)

> **Phase baseline tree**: `45e78a08b58c665f005d29a25c950be7fcfd9db5` (recorded 2026-12-21 at phase start; strict scope)
> **Expected modifications**: `compiler/front/src/ir/actions.rs`, `ir/actions/{moves.rs (new),analysis,stores,conditionals,exits,temps,initializers,initializers/*,discards,view}.rs`, `ir/verify*` (new `seeds_moves.rs`), `compiler/front/src/backend.rs`/`backend/ALLOWLIST`, `compiler/cbackend/src/codegen/{function/*,guards/*,program/*,cleanup/returns.rs,arms.rs,array_arms.rs,plan.rs,statements.rs,global_init.rs,constant_arrays.rs}`, `compiler/tests/move_authority_{spec,impl}_test.rs`, `ir_verifier_{spec,impl}_test.rs` · **Reasoning**: xhigh — changes every emitter move/store form and the plan/facade contract; must be emission-preserving against the Phase-3 tree

- [x] 4.1.1 [spec-author] Write ST-11–ST-13 move-fact, alias-capture, initializer-move, discard-form, #323 and verifier-seed cases in `move_authority_spec_test.rs`, `move_authority_impl_test.rs` and `ir_verifier_spec_test.rs`; include #306, #323, #325–#329 and #334 programs, generic fixed-array discard and `InitMove`/discard seeds; record black-box red where applicable. ✅ (completed: 2026-12-21; move-authority spec/impl tests, InvalidMove seeds, runtime regressions, verifier-corruption and concrete-discard tests added)
- [x] 4.1.2 Run the Phase-4 spec tests and record the red result (missing move facts/`invalid move` seeds). ✅ (completed: 2026-12-21; red probes recorded for #306/#325/#329 and missing-fact seeds)
- [x] 4.2.1 Add canonical `MoveSource`, `MovePlan`, `AliasCapture`, `MoveStrategy`, `ConditionalForm`, `DiscardForm`, `InitMove` types and `BodyPlan`/`InitializerPlan` lookups per `03-03` (AR-06); expose read-only lookups through `PlanView` (not `RecipeView`) and update `ALLOWLIST` (`ir` rows only, counts). ✅ (completed: 2026-12-21; canonical schema and PlanView/ALLOWLIST rows added)
- [x] 4.2.2 Fill move facts in the planner for stores, raw-pointee moves, arm storage roots, exit/return/arm source clearing and conditional strategies in `ir/actions/{analysis,stores,exits,conditionals,temps,moves}.rs` from the same analysis that fills `Operation`/`ConditionalPlan`. ✅ (completed: 2026-12-21; planner fills canonical source/empties/alias/strategy facts)
- [x] 4.2.3 Fill initializer `InitMove` facts, literal forms, pins/move-outs and concrete `DiscardForm` in `ir/actions/{initializers,initializers/*,discards}.rs`; fix `discard_has_destination` to use concrete `ty` (#323) and verify generic fixed-array discard per instance. ✅ (completed: 2026-12-21; InitMove facts, concrete discard fix #323 and per-instance test)
- [x] 4.2.4 Make the emitter read move facts in `codegen/function/*`, `guards/storage.rs`, `guards/move_expr.rs`, `cleanup/returns.rs`, `arms.rs`, `array_arms.rs`, `statements.rs`, `plan.rs`; remove the full predicate inventory (`value_moves_pointee`, `arm_has_storage_root`, `value_reads_*`, `value_names_storage`, `value_is_stable_alias_source`, `releases_place`, `arm_is_projected_place`, `has_deferred_fill`, `stable_storage_value`, `place_may_overlap`, `arm_consumes_target*`, `consumed_pointees`, `take_alias_address`, `emit_take_alias`, `storage_move_zero_expr`, `place_move_zero_expr`, `emit_conditional_move_*`, `emit_conditional_move_return`, `emit_raw_alias_move` heuristics) and all `planned_or`/`init_carries_owner` move fallbacks; remove `init_views`/`init_materialize` expression lowerers per 03-04. ✅ (completed: 2026-12-21; emitter plan-driven; predicate inventory removed)
- [x] 4.2.5 Make the emitter read initializer move facts in initializer IR/plan paths (`program/init_*`, `global_init.rs`, `constant_arrays.rs`); remove `init_carries_owner`, `init_arm_moves`, `materialize_init_moved_conditional`, `emit_init_moved_*`, `init_literal_stays_compound`, `emit_init_pin_moves`, `note_init_move_out`/`push_init_move_out` heuristics; keep only plan-driven view/release spelling helpers (`init_helpers`/view spelling) per 03-04. ✅ (completed: 2026-12-21; initializer IR/plan paths plan-driven)
- [x] 4.2.6 Add `Invariant::InvalidMove` and move-fact removal/corruption seeds in `ir/verify/seeds_moves.rs` with doc-hidden plan mutators/removal helpers; wire independent verifier checks of plan facts against ownership obligations/operations (ST-13) and update the invariant registry/position assertions. ✅ (completed: 2026-12-21; verifier checks, exact initializer matching and seeds)
- [x] 4.3.1 Run `make emission-diff BASE=<Phase 3 baseline>`, confirm byte-identical C except approved corrections with tests, verify #306/#323/#325–#329/#334, record implementation C-pin updates with reasons, and run the Phase-4 checkpoint (`make gate BASE=<phase 4 baseline>`). ✅ (completed: 2026-12-21; emission-diff 2,133 identical/0 differing, issue fixes and reviews resolved, Phase-4 gate passed: build/tmp/updates/phase4_gate4.log)

**Verify (gate)**: `make gate BASE=<phase 4 baseline>`
**Emission check**: `make emission-diff BASE=<Phase 3 baseline>` (byte-identical except approved corrections with tests)

## Phase 5: Front/backend cleanup, facade shrink, invariant enable and issue batch

> **Phase baseline tree**: `04707567884afd4edc5ed97936c387f7cd083508` (recorded 2026-12-21 at phase start; strict scope)
> **Expected modifications**: `compiler/front/src/ir.rs`, `ir/guards.rs` (delete), `ir/actions/*`, `ir/concrete/*`, `ir/verify/*`, `ir/modifies.rs`, `own/{expr,statements,generics,instance_check,call,place,loops/*}.rs` (retired-form cleanup), `compiler/front/src/backend.rs`, `backend/ALLOWLIST`, `compiler/cbackend/src/codegen/{guards* (delete),checks.rs,calls.rs,expr.rs,expr/*,function.rs,function/*,program/*,control.rs,cleanup/*,helpers.rs}`, `compiler/tests/{backend_boundary,drop_boundary,anf_lowering,move_authority,ir_verifier}_spec_test.rs`/impl, `05-findings.md`, pin test files · **Reasoning**: xhigh — deletes retired backend/front-end decisions and shrinks the facade without breaking strict C or boundary guarantees

- [x] 5.1.1 [spec-author] Write the ST-15 automated backend-absence/facade-source checks (source scan/absence tests in `anf_lowering_impl_test.rs`/`move_authority_impl_test.rs`/boundary suites asserting the explicit removed-symbol list, no `order` facade row incl. `ClosureSite`/`CaptureInfo`, exact new IR rows/counts, no retired variant/`Statement::Guards`) and the ST-16–ST-18 gate/manual/script checks (kept out of impl tests; output exception list and pin inventory recorded); record red. ✅ (completed: 2026-12-21 12:39; verified; evidence in 05-findings.md)
- [x] 5.1.2 Run the Phase-5 spec/absence tests and record the red result. ✅ (completed: 2026-12-21 12:39; verified; evidence in 05-findings.md)
- [x] 5.2.1 Remove the backend guard pass and retired guard surfaces: delete `codegen/guards/{checks,emit,move_expr,storage,discard}.rs`, `codegen/guards.rs` (guard traversal), `codegen/render.rs` guard-only helpers, `codegen/calls.rs::{emit_slice_guard,slice_guard_condition,intrinsic}`, `codegen/expr/operators.rs` constant-zero trap branch, `ir/guards.rs`, `backend::ir::{value_needs_guards,value_has_materialize}`, guard-only backend constant helpers, and every `emit_guards` call; keep only `codegen/checks.rs::emit_check` output on planned conditions (AR-05). ✅ (completed: 2026-12-21 23:55; verified; evidence in 05-findings.md)
- [x] 5.2.2 Remove template/closure/hook/intrinsic/`$text`/assert/panic/initializer AST/expression lowerers from `codegen/expr.rs`, `expr/{calls,operators}.rs`, `function.rs`/`function/*`, `program/*`, `calls.rs`, `helpers.rs`; clean all front-end/planner/verifier/concrete/modifies/seed matches on retired `ValueKind`/`Statement::Guards` variants and remove the variants/statement from `ir.rs` once unused; update invariant registry/seeds/fixtures. **Enable `Invariant::NestedEffect` default enforcement** and run the direct verifier/corpus/seed suite (ST-07). Ensure no backend template/closure/intrinsic/initializer/move predicate remains per ST-15. ✅ (completed: 2026-12-22 04:01; Slice 2 retired Closure/ClosureCall/TemplateBuild/Text carriers into synthetic `$cl_*` calls plus TextForm/CallForm/ClosureForm/PanicForm/template_owned plan facts, removed backend helpers, fixed review findings, emission diff 2,133 identical, gate and make verify passed; evidence in 05-findings.md)
- [x] 5.2.3 Remove every remaining `order`-tagged facade item from `backend.rs`/`backend/ALLOWLIST` (`Ownership::hook_wrappers`, `Sema::{closures,lambda_spans}`, `sema::ClosureSite` + members, `types::CaptureInfo` + members, `own::{pin_positions,HookCallback,HookWrapper,OperandClass}` + members/variants); add/record all new IR rows and update `# count` lines (order zero, non-IR shrinks only); verify `backend_boundary_spec_test`/`drop_boundary_spec_test` records and all backend uses moved to IR plan facts (AR-13). ✅ (completed: 2026-12-21 12:39; verified; evidence in 05-findings.md)
- [x] 5.2.4 Apply/confirm all G3 batch issue fixes and tests (Phase-3 set and Phase-4 set; #110 is fixed under the 2026-12-18 owner ruling; #331 marker untouched pending owner ruling); record every fix/re-batch reason and output exception in `05-findings.md` (AR-08). Update and record every rewritten implementation C pin with its reason (spec tests unchanged). ✅ (completed: 2026-12-21 12:39; verified; evidence in 05-findings.md)
- [x] 5.3.1 Add implementation tests, run `make emission-diff BASE=<Phase 3 baseline>` (only approved corrections), `make bench-base COMMIT=<plan baseline>`/`make bench`/`make bench-compare` (1% per benchmark; totals advisory), strict C shape checks, source/absence scan, and the Phase-5 checkpoint (`make gate BASE=<phase 5 baseline>`). ✅ (completed: 2026-12-21 14:46; verified; evidence in 05-findings.md (gate3, emission_diff_p5_final, bench_compare_p5))

**Verify (gate)**: `make gate BASE=<phase 5 baseline>`
**Emission check**: `make emission-diff BASE=<Phase 3 baseline>`; `make bench-compare`

## Phase 6: Acceptance, triage and close-out

> **Phase baseline tree**: _recorded by exec-plan at phase start_
> **Expected modifications**: `docs/known-limitations.md`, `site/guide/known-limitations.md`, `CHANGELOG.md`, `plans/00-roadmap.md`, `plans/v1.5.0-release/00-index.md`, `requirements/RD-03-anf-lowering.md` (status only if required), `plans/anf-lowering/{05-findings,00-index,99-execution-plan}.md` · **Reasoning**: high — final evidence and documentation reconciliation

- [x] 6.1.1 Re-evaluate and update both known-limitations pages (remove/narrow every G3-fixed issue row, remove #110's fixed row, add any residual limit), `CHANGELOG.md`, roadmap, release index and RD-03 status per AGENTS.md. ✅ (completed: 2026-12-21 14:49; verified; evidence in 05-findings.md)
- [x] 6.2.1 Run final measurements: `make asan`, `make ubsan`, `make fuzz-smoke`, `make bench-base COMMIT=<plan baseline>`, `make bench`, `make bench-compare` against the G3 baseline, and `make emission-diff BASE=<plan baseline>` (categorize expected ANF deltas; verify Phase-4/5 move-preservation against Phase-3 baseline); record results, baseline commits and any justified residual in `05-findings.md`. ✅ (completed: 2026-12-21 14:49; verified; final verify recorded in 05-findings.md)
- [x] 6.2.2 Run `make verify`; record the acceptance matrix in `05-findings.md`; close #337 and #46 after their acceptance criteria pass; keep #147 open for G4; close or re-batch every snapshot G3 issue with a link to its test/reason (#110 fixed under the owner ruling; #331 marker note). ✅ (completed: 2026-12-21 15:54; verified; acceptance matrix and issue dispositions in 05-findings.md)
- [x] 6.3.1 Whole-plan review (correctness, semantics, memory-safety, emission-integrity), reconcile findings, mark plan complete, update roadmap/release index; file follow-ups for anything deferred (including AR-11 legacy splits). ✅ (completed: 2026-12-22 04:01; Slice 1/2 and whole-plan reviews reconciled with no open findings; final emission diff 2,133 identical; make verify passed; plan marked complete 38/38, docs/roadmap/RD-03 updated and #345 closed; evidence in 05-findings.md)

**Verify (gate)**: `make verify`
**Emission check**: `make emission-diff BASE=<plan baseline>` (categorize expected ANF deltas) and `make emission-diff BASE=<Phase 3 baseline>` (move/cleanup byte-identity)

## Success Criteria

**Feature is complete when:**

1. All 38 tasks completed and every phase gate green.
2. RD-03 acceptance criteria 1–9 and #337 acceptance criteria 1–3 are evidenced in `05-findings.md`;
   module initializers, generic instances, slice/constant-zero checks, closures/hooks, templates and
   all intrinsics are lowered in the front end with no backend decision remaining.
3. `make verify`, `make asan`, `make ubsan`, `make bench-compare`, `make fuzz-smoke` and
   `make emission-diff` pass; emission differs from the Phase-3 baseline only for approved
   corrections with tests, and Phase-3 ANF deltas are categorized against source-order/line rules.
4. G3 issue batch is closed/re-batched with reasons (#110 fixed under the owner ruling); #337/#46 closed as
   applicable, #147 open for G4; spec-test expectations and markers preserved; implementation pins
   inventoried with reasons.
5. Known limitations, site summary, CHANGELOG, roadmap and release index reconciled; no new
   warnings/dead code; no plan identifiers in source comments.
