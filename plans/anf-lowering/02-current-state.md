# Current State: A-normal-form lowering and move authority (G3)

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)
> **Baseline**: `9fcd32eb` on `develop` (after G2, #336 split and the AR-04 spec ruling)
> **Plan baseline commit**: `5061c447bb643a17543190554a93dbbb32bab568` on `develop` (plan commit after preflight)
> **Phase 1 baseline tree**: `7c3d6dbf03a51575e031aba81a4b7f2900d1a53e`
> **CodeOps Artifact Schema**: 1

## Existing Implementation

### What exists (post-G2 and post-#336)

- **IR, concrete instances and actions**: `compiler/front/src/ir.rs` defines the typed graph and
  its `Statement`/`ValueKind` forms. `ir/concrete.rs` lowers each generic declaration once into a
  shared graph and records per-instance `ConcreteBody` slot types/substitution; `ir/actions.rs`
  plus `ir/actions/*` build the concrete per-instance `ActionPlan` (operations, releases, recipes,
  conditionals, initializers, operand sites); `ir/verify.rs` and `ir/verify/*` independently
  verify ownership obligations (26 spec tests, 6 impl tests).
- **Front-end lowering**: `own/lower.rs` + `own/lower/*` (15 modules after #336) lower expressions
  and materialize guarded operands; `own/sequencing.rs` classifies operands (`OperandClass`) and
  pins only where order is observable; `own/loops/*` lowers loops; `own/call.rs`, `own/expr.rs`,
  `own/place.rs`, `own/statements.rs`, `own/emission.rs`, `own/generics.rs` and
  `own/instance_check.rs` hold checker/lowering hooks and generic/instance facts.
- **Backend**: `codegen.rs` driver plus `codegen/*` modules (split by #336: `setup.rs`,
  `helpers.rs`, `names.rs`, `expr/*`, `guards/*`, `function/*`, `program/*`, `cleanup/*`,
  `plan.rs`, `drop.rs`, `control.rs`, `arms.rs`, `array_arms.rs`, `calls.rs`, `render.rs`,
  `updates.rs`). The emitter reads concrete plan operations through the facade `PlanView`/
  `RecipeView`/`HelperRef` (defined in `ir/actions/view.rs`, re-exported by `backend.rs`;
  `codegen/plan.rs` holds emitter plan helpers such as `planned_or`/`init_carries_owner`).
- **Guards and effects**: `ir/guards.rs` (`value_has_materialize`, `value_needs_guards`,
  `guard_unwritten_fills`) and `codegen/guards*.rs` classify values and emit division/bounds/float
  guards at emission time; `function/statements.rs` emits `Statement::Guards` and `emit_guards`;
  runtime check formulas live in `codegen/guards/checks.rs` (E11210, E11211, E11212).
  `codegen/calls.rs` separately owns the `slice` E11211 guard (`emit_slice_guard`/
  `slice_guard_condition`) and the intrinsic renderer (`len`/`rawSlice`/`rawStr`/`slice`/
  `sizeof`/`offsetof`/volatile); `codegen/expr/operators.rs::binary` embeds an inline constant-zero
  division trap; `codegen/function.rs::emit_call` and `function/calls.rs::emit_panic` special-case
  `assert` (E11213) and `panic`.
- **Effectful values and lowering still in the backend**: `ValueKind::{Template, Closure,
  ClosureCall, Intrinsic, Materialize, DiscardThen, Call}` are rendered/lowered in
  `codegen/expr/calls.rs`, `codegen/calls.rs`, `guards.rs`, `program/*` and `function/*`; the
  backend still classifies `Closure`, `ClosureCall`, `Template`, `Intrinsic` shapes, selects
  template converters (`$text`/`cl_str_part_*`), and renders closure/hook C shapes from
  `Sema::{closures, lambda_spans}`/`Ownership::hook_wrappers` and `backend::sema::ClosureSite`/
  `backend::types::CaptureInfo` order-tagged facade rows.
- **Module initializers**: no IR function body exists. `own/entry.rs` checks initializer
  writes/reads/nulls and lifts capture-less lambdas; `ir/actions/initializers.rs` +
  `initializers/walk.rs` plan ownership slots/pins/emptyings/saves/releases from occurrences;
  `codegen/program/global_lower.rs`, `global_intrinsics.rs`, `init_templates.rs`,
  `init_materialize.rs`, `init_views.rs`, `init_literal.rs`, `init_pins.rs`, `global_init.rs`,
  `constant_arrays.rs`, `operand_classes.rs` lower AST expressions and emit templates, closures,
  intrinsics, guards and move heuristics in the backend.
- **Move decisions still in the backend (#337)**: after #336 they live in
  `codegen/function/queries.rs` (`value_moves_pointee`, `arm_has_storage_root`, `value_reads_*`,
  `value_names_storage`, `value_is_stable_alias_source`, `releases_place`,
  `arm_is_projected_place`, `has_deferred_fill`, `stable_storage_value`, `place_may_overlap`),
  `function/{assign,conditional_move,array_store,array_fill,take_moves,statements,struct_store,
  calls}.rs`, `guards/storage.rs`, `guards/move_expr.rs`, `cleanup/returns.rs`, `arms.rs`,
  `array_arms.rs`, `plan.rs` and `program/init_*`/`global_init.rs`/`constant_arrays.rs`
  (`planned_or`/`init_carries_owner` fallbacks, init move heuristics). The front-end planner has
  the corresponding concrete-instance analysis in `ir/actions/analysis.rs` and
  `ir/actions/{conditionals,stores,exits,initializers,discards}/*`. `ir/actions/discards.rs:176`
  `discard_has_destination` currently uses unsubstituted `value.ty.is_fixed_array()` for
  calls/closures/conditionals (mirroring the emitter #323 bug) and must use concrete `ty`.
- **Facade `order` tags** still present in `backend/ALLOWLIST`: `backend::Ownership::hook_wrappers`,
  `backend::Sema::{closures, lambda_spans}`, `backend::sema::ClosureSite` (raw + 4 members),
  `backend::types::CaptureInfo` (raw + 3 members), `backend::own::{pin_positions, HookCallback,
  HookWrapper, OperandClass}` and their variants/members; `backend::ir::{value_needs_guards,
  value_has_materialize}` are `ir`-tagged helpers used by guard lowering. `ALLOWLIST` has exact
  `# count <kind> <tag> <n>` lines that must be updated whenever rows change.

### Relevant files

| File / module | Purpose | G3 change |
|---|---|---|
| `compiler/front/src/ir.rs` | Typed graph, `Statement`, `ValueKind` | Add `Check`/`CheckCode`/`CheckOperands`, pure `IsNaN`/`SizeOf`/`OffsetOf`; retire effect value forms/`Statement::Guards` after lowerings move (AR-04) |
| `compiler/front/src/ir/concrete.rs`, `ir/concrete/{sites,slots}.rs` | Shared graphs + `ConcreteBody` slot types and operand sites | Include `Check` operands/`IsNaN`/`SizeOf`/`OffsetOf`; expose concrete facts to per-instance check/effect planning |
| `compiler/front/src/ir/actions.rs`, `ir/actions/{checks,lower,moves}.rs`, `ir/actions/{analysis,stores,conditionals,exits,temps,discards,view,initializers,initializers/*}.rs` | Concrete plans and ownership work | Add `PlannedCheck`; materialize type-dependent effects per instance; canonical `MovePlan`/`InitMove`/`DiscardForm`; fix #323 concrete discard; add Move/Check lookups on `PlanView` |
| `compiler/front/src/ir/verify*` | Ownership verifier and seeds | Add `NestedEffect` (gated default enforcement), `InvalidMove`, Check/IsNaN coverage; update seeds/tests/invariant registry; verify initializer bodies |
| `compiler/front/src/own/lower/*` (new `checks.rs`, `sequence.rs`), `own/{call,expr,place,statements,sequencing,loops/*}.rs`, `own/initializer_lowering.rs`, `own/{emission,generics,instance_check}.rs` | Checker/lowering hooks and per-instance inputs | Sequence every observable operand, explicit CFG/statement mappings, update/compound statements, slice/intrinsic/template/closure/hook lowering descriptors; module initializer IR bodies; remove heuristic pinning/guarded forms |
| `compiler/front/src/ir/modifies.rs` | Modify facts over values | Include `Check`/`IsNaN`/`SizeOf`/`OffsetOf`/retired-form cleanup |
| `compiler/front/src/backend.rs`, `backend/ALLOWLIST` | Facade and exact record | Add IR-tagged rows/lookups for checks/moves/callable/hook facts; remove all `order` rows (incl. `ClosureSite`/`CaptureInfo`) and update counts (AR-13) |
| `compiler/cbackend/src/codegen/checks.rs` (new), `guards*`, `render.rs`, `calls.rs`, `expr.rs`, `expr/*`, `function.rs`, `function/*`, `program/*`, `control.rs`, `cleanup/*`, `arms.rs`, `array_arms.rs`, `plan.rs` | Emitter | Print planned checks only; remove guard formulas/slice guard/constant-zero inline trap; remove template/closure/hook/intrinsic/assert/panic/initializer AST lowering; read move/check/call/hook plan facts |
| `compiler/runtime/shim_{host,hosted_amiga,freestanding}.c` | Runtime shims | Add `static inline cl_assert_fail` and volatile access helpers only (no new ownership logic); preserve strict C |
| `compiler/tests/*` | Spec and impl suites | Extend order/emission/verifier/determinism/initializer/amiga suites; add ANF/move suites; preserve spec expectations; update implementation pins with reasons |

## Issue snapshot (baseline `9fcd32eb`)

The snapshot is the 21 G3 rows of `plans/single-drop-authority/05-findings.md` plus #128/#132/#133
from RD-03/known limitations (24 total). All are open at baseline; each is fixed with a test or
re-batched with a recorded reason in `05-findings.md`. One owner phase per issue:

| Issue | Title (short) | Cause class | Planned phase / disposition |
|---|---|---|---|
| #108 | initializer view keeps a temporary's other fields | missing initializer/ANF owners | Phase 3; test |
| #110 | initializer temporary in `take` argument has no owner | ANF statement temp owner | **Re-batched**: `initializer_actions_spec_test` pins the known leak; fixing needs an owner AR-12/AR-16 ruling to change an immutable spec test; preserve behavior and keep test green, reopen on owner ruling |
| #115 | fresh struct read on short-circuit right has no owner | conditional-path sequencing | Phase 3; test |
| #117 | fresh struct projected in conditional argument has no owner | conditional sequencing | Phase 3; test |
| #128 | struct literal fixed-array/effectful fields out of order | ANF literal sequencing | Phase 3; ST-01 |
| #129 | owned reassignment reads old value through global raw pointer | evaluation order/alias | Phase 3; test + output exception |
| #130 | store through a view whose index reassigns the view | evaluation order | Phase 3; test + output exception |
| #132 | read-lent raw-deref argument runs after later arguments | ANF call sequencing | Phase 3; ST-02 + output exception |
| #133 | discarded index skips its bounds check | `Check` on discard path | Phase 3; ST-03 + output exception |
| #134 | C `for` init release on `continue` | loop lowering/placement | Phase 3; test + output/behavior exception |
| #136 | `?:` literal arm's call result leaks | conditional sequencing | Phase 3; test |
| #139 | call result compared with null leaks | sequencing/owner | Phase 3; test |
| #157 | rest of field-moved temporary released at function end | statement-temp placement | Phase 3; test |
| #202 | dot call on generic call result leaks | sequencing/owner | Phase 3; test |
| #289 | template through raw deref leaks | template lowering in IR | Phase 3; ST-08 |
| #306 | lent generic argument before fresh call released twice at `T=String` | move/ANF conditional | Phase 4; ST-11 |
| #323 | generic discard at fixed-array `T` uses unsubstituted type | plan `DiscardForm` (#337) + planner fix | Phase 4; ST-11/ST-13 |
| #325 | raw pointer taken before statement is unseen alias | alias capture (#337) | Phase 4; ST-12 |
| #326 | literal arm reading conditional fresh call leaks | move strategy (#337) | Phase 4; ST-11 |
| #327 | fixed-array field through conditional fresh call invalid C | move strategy (#337) | Phase 4; ST-11 |
| #328 | lent struct temporary released at function end | statement-temp placement | Phase 3; test |
| #329 | initializer conditional struct argument double frees | initializer move fact (#337) | Phase 4; ST-11 |
| #331 | statement struct literal array field call order | ANF literal sequencing | Phase 3; ST-01 + output exception; existing KNOWN_DEVIATIONS marker left untouched pending owner ruling |
| #334 | conditional argument moving fresh array element invalid C | move strategy (#337) | Phase 4; ST-11 |
| #337 | backend still makes move decisions | move authority | Phase 4; close with acceptance |
| #46 | single move/drop authority | drop half done in G2; move half #337 | Close when #337 passes (requirements AR-15) |
| #147 | IR as backend contract | parent tracking issue | Keep open for G4 |

## File-size verdicts

| Path | Lines | Verdict | Reason / AR |
|---|---:|---|---|
| `compiler/front/src/ir.rs` | 990 | keep-whole (existing row) | core graph schema and builder share one block/terminator contract (AR-11) |
| `compiler/front/src/ir/actions.rs` | 1,337 | keep-whole (existing row) | planner public types and entry walk; decision families in `ir/actions/*` (AR-11) |
| `compiler/front/src/ir/actions/conditionals.rs` | 721 | keep-whole (existing row) | one conditional planner sharing arm walk (AR-11) |
| `compiler/front/src/ir/actions/initializers.rs` | 817 | keep-whole (existing row) | initializer plan records and slot registry; walk/literals/args in children (AR-11) |
| `compiler/front/src/ir/actions/initializers/walk.rs` | 793 | keep-whole (existing row) | one initializer evaluation walk; literal/lowering helpers in children (AR-11) |
| `compiler/front/src/own/lower/value.rs` | 1,054 | keep-whole (recorded) | one `lower_value` dispatch method plus its small helpers (AR-11) |
| `compiler/front/src/own/sequencing.rs` | 923 | deferred | rewritten/shrunk by Phase 3 ANF work; re-judged at phase end (AR-11) |
| `compiler/front/src/own/expr.rs` | 6,226 | deferred | legacy checker file outside #336; G3 edits only named hook functions; post-G3 split follow-up (AR-11) |
| `compiler/front/src/own/place.rs` | 5,146 | deferred | same as above (AR-11) |
| `compiler/front/src/own/call.rs` | 1,983 | deferred | same; call lowering hooks edited in place (AR-11) |
| `compiler/front/src/own/statements.rs` | 2,855 | deferred | same; statement lowering hooks edited in place (AR-11) |
| `compiler/front/src/own/call_check.rs` | 3,228 | deferred | same; argument analysis hooks edited in place (AR-11) |
| `compiler/front/src/backend.rs`, `ALLOWLIST` | 514 / 1,316 | keep-whole | one exact facade inventory graded as a whole (AR-13) |
| `compiler/front/src/ir/verify/*` | under 700 each | keep-whole by module | independent verifier passes/seeds per existing layout (AR-04/06) |
| new `own/lower/checks.rs`, `own/lower/sequence.rs`, `own/initializer_lowering.rs` | <700 target | new single-concern modules | judged at each phase end (AR-11) |
| new `ir/actions/checks.rs`, `ir/actions/lower.rs`, `ir/actions/moves.rs` | <700 target | new single-concern modules | judged at each phase end (AR-11) |
| new `codegen/checks.rs`, new `anf_lowering_{spec,impl}_test.rs`, `move_authority_{spec,impl}_test.rs` | <700 target | new single-concern modules/suites | judged at each phase end (AR-11) |

Registry rows in `codeops/file-size-decisions.md` are refreshed when a touched file is measured
(Phase 1 task verifies them).

## Gaps identified

### Gap 1: Effects remain nested in IR values
**Current behavior:** `ValueKind::{Call, ClosureCall, Template, Intrinsic, Materialize,
DiscardThen}` and effectful `Conditional` branches are emitted as one C expression or by backend
walks; evaluation order, guard emission, template converter selection and placeholder ownership
are decided during C writing. `Materialize` also carries destination carriers, `move_outs`/
`value_move_outs` and `adopting` semantics that must map to explicit statements/blocks.
**Required behavior:** RD-03 Must 1–3: every observable operand sequenced in source order; effects
at statement level; templates, closures/hooks and intrinsics lowered in the concrete front-end
stage; runtime checks are `Check` descriptors with concrete `PlannedCheck` conditions; module
initializers use IR bodies.
**Fix required:** `03-01`, `03-02`, `03-04`, `ir/actions/{checks,lower}` and Phases 2–3/5.

### Gap 2: Backend still classifies moves (#337)
**Current behavior:** six areas listed in #337 and above classify value shapes and choose move
forms/releases/alias captures from `ValueKind`/type spelling; `ir/actions/discards.rs` even uses
the unsubstituted type for #323; the plan has ownership operations but not explicit move facts;
many `function/queries.rs` predicates remain unlisted.
**Required behavior:** the concrete plan records canonical `MovePlan`/`AliasCapture`/
`MoveStrategy`/`DiscardForm`/`InitMove`; the emitter reads them; verifier seeds reject removed/
corrupted facts; all predicates inventoried/mapped and the concrete discard fix lands.
**Fix required:** `03-03` and Phase 4.

### Gap 3: Backend guard decisions, slice guard and `order` facade tags
**Current behavior:** `codegen/guards*` classifies values and emits guards; `codegen/calls.rs`
owns slice guard/view builders; `codegen/expr/operators.rs` embeds constant-zero traps;
`backend/ALLOWLIST` still tags `order` items (including `ClosureSite`/`CaptureInfo`) used by
closure/hook/pinning paths.
**Required behavior:** only planned `Check` rendering remains; slice/intrinsic/template/closure/
hook lowering moves to the front end; all `order` facade items disappear with IR plan facts
replacing them and counts updated.
**Fix required:** `03-02`, `03-04`, Phase 3 and Phase 5.

### Gap 4: Concrete-instance facts and module initializers
**Current behavior:** generic bodies are lowered once with opaque type parameters, so
check/template/closure/intrinsic decisions are made by the backend at emission time using
substitution; module initializers have no IR body and are lowered/guarded in backend `program/*`.
**Required behavior:** shared graph records generic descriptors; per-`ConcreteBody` planning in
`ir/actions` materializes type-dependent check/effect/template/closure/hook/intrinsic facts;
module initializers lower into existing IR `Function`/`Builder` bodies; backend receives only
ordinary statements/values/plans.
**Fix required:** `03-01` §0/§7, `03-02`, `03-04` §0/§4 and Phases 2–5.

## Dependencies

- **Internal:** G2 concrete plans/verifier (`ir/actions*`, `ir/concrete*`, `ir/verify*`),
  #336 module split, `backend.rs` facade/ALLOWLIST, `ir/actions/view.rs`, `bench.py`,
  `tools/emission/emission_diff.py`, `compiler/runtime` shims.
- **External:** the pinned SDK container (`m68k-amigaos-gcc`, `vc`, `vamos`,
  `m68k-amigaos-size`), `make gate`, `make emission-diff`, `make bench-base`, `make bench`,
  `make bench-compare`.

## Risks and concerns

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Full sequencing changes timings/order in subtle paths | Medium | High | source-order snapshot law tests, existing evaluation-order suite, ASan/UBSan, fuzzer smoke, differential |
| Generic per-instance check/effect lowering misses a concrete type fact | Medium | High | ST-04/ST-05/ST-10/ST-11 instances at i32/u32/i8/f64/bool/String/str/fixed array; verifier direct tests |
| Initializer IR lowering changes moves/guards or #110 behavior | Medium | High | initializer spec/impl suites, ST-14; stop for owner ruling if #110 spec test changes |
| Check placement on short-circuit/conditional/loop paths or non-structured `goto` | Medium | High | path-specific ST cases, fault tests, structured loop emission tests, `control.rs`/loop tests |
| Move-fact migration changes emitted C unexpectedly | Medium | High | `make emission-diff BASE=<Phase 3 baseline>`; approved corrections only; verifier cross-check |
| Spec-test expectation conflict (#110/#331) | Medium | High | #110 re-batched and preserved; spec expectations/markers untouched; stop for owner ruling on any unexpected failure |
| Code size grows beyond 1% on a benchmark | Medium | Medium | AR-23 spike as lower bound; early Phase 3 size signal/bench-shape check; `make bench-compare` per benchmark; contingency to cut temps/blocks/helpers |
| Legacy huge files slow review | Medium | Medium | isolated hook edits, #336 child modules, AR-11 deferral table |
| Closure/hook metadata/facade migration breaks FFI callbacks | Low | High | IR hook plan facts + spec §8 ABI tests, ST-09/ST-15, `amiga_fault_cleanup`/callback tests |
