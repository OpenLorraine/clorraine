# Current State: A-normal-form lowering and move authority (G3)

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)
> **Baseline**: `9fcd32eb` on `develop` (after G2, #336 split and the AR-04 spec ruling)
> **CodeOps Artifact Schema**: 1

## Existing Implementation

### What exists (post-G2 and post-#336)

- **IR and actions**: `compiler/front/src/ir.rs` defines the typed graph and its `Statement`/`ValueKind`
  forms. `ir/actions.rs` plus `ir/actions/*` build the concrete per-instance `ActionPlan` (operations,
  releases, recipes, conditionals, initializers); `ir/verify.rs` and `ir/verify/*` independently
  verify ownership obligations (26 spec tests, 6 impl tests).
- **Front-end lowering**: `own/lower.rs` + `own/lower/*` (15 modules after #336) lower expressions and
  materialize guarded operands; `own/sequencing.rs` classifies operands and pins only where order is
  observable; `own/loops/*` lowers loops; `own/call.rs`, `own/expr.rs`, `own/place.rs`,
  `own/statements.rs`, `own/emission.rs` hold the checker and lowering hooks.
- **Backend**: `codegen.rs` driver plus `codegen/*` modules (split by #336: `setup.rs`, `helpers.rs`,
  `names.rs`, `expr/*`, `guards/*`, `function/*`, `program/*`, `cleanup/*`, `plan.rs`, `drop.rs`,
  `control.rs`, `arms.rs`, `array_arms.rs`). The emitter reads concrete plan operations through the
  facade `PlanView`/`RecipeView`/`HelperRef` (`backend.rs` and `ALLOWLIST`).
- **Guards**: `ir/guards.rs` (`value_has_materialize`, `value_needs_guards`) and
  `codegen/guards*.rs` still classify values and emit division/bounds/float guards at emission time;
  `function/statements.rs` emits `Statement::Guards` and `emit_guards`; runtime check formulas live in
  `codegen/guards/checks.rs` (E11210, E11211, E11212).
- **Effectful values and lowering still in the backend**: `ValueKind::{Template, Closure,
  ClosureCall, Intrinsic, Materialize, DiscardThen, Call}` are rendered/lowered in
  `codegen/expr/calls.rs`, `guards.rs`, `program/*` and `function/*`; the backend still classifies
  `Closure`, `ClosureCall`, `Template`, `Intrinsic` shapes.
- **Move decisions still in the backend (#337)**: after #336 they live in
  `codegen/function/queries.rs` (`value_moves_pointee`, `arm_has_storage_root`),
  `function/{assign,conditional_move,array_store,take_moves,statements}.rs`
  (`arm_consumes_target`, `consumed_pointees`, `take_alias_address`, `emit_take_alias`,
  conditional strategy choices, `#323` discard by `value.ty.is_fixed_array()`),
  `guards/storage.rs` (`storage_move_zero_expr`, `place_move_zero_expr`),
  `cleanup/returns.rs`, `array_arms.rs`, `arms.rs`, and `program/init_*` (`planned_or`/
  `init_carries_owner` fallbacks, `init_arm_moves`, `materialize_init_moved_conditional`,
  `emit_init_moved_*`, `init_literal_stays_compound`, `emit_init_pin_moves`, `note_init_move_out`).
  The front-end planner already has the corresponding concrete-instance analysis in
  `ir/actions/analysis.rs` and `ir/actions/{conditionals,stores,exits,initializers}/*`.
- **Facade `order` tags** still present in `backend/ALLOWLIST`: `backend::Ownership::hook_wrappers`,
  `backend::Sema::{closures, lambda_spans}`, `backend::own::{pin_positions, HookCallback,
  HookWrapper, OperandClass}` and its variants/members; `backend::ir::{value_needs_guards,
  value_has_materialize}` are `ir`-tagged helpers used by guard lowering.

### Relevant files

| File / module | Purpose | G3 change |
|---|---|---|
| `compiler/front/src/ir.rs` | Typed graph, `Statement`, `ValueKind` | Add `Check`/`CheckCode`/`IsNaN`, retire effect value forms after lowering moves (AR-04) |
| `compiler/front/src/ir/verify*` | Ownership verifier and seeds | Add effects-at-statement-level and move-fact invariants/seeds (AR-04, AR-06) |
| `compiler/front/src/own/lower/*` | Expression lowering/materialization | Sequence every effect in source order; new `checks.rs`; CFG for conditional/short-circuit; stable temps (AR-04/05) |
| `compiler/front/src/own/{call,expr,place,statements}.rs`, `sequencing.rs`, `loops/*` | Checker/lowering hooks | Remove heuristic pinning; lower templates/closures/intrinsics; checks; #129/#130/#134/#331 order fixes |
| `compiler/front/src/ir/actions*` | Concrete plans | Record move facts, discard form, alias capture, conditional strategy (AR-06) |
| `compiler/front/src/backend.rs`, `backend/ALLOWLIST` | Facade and exact record | Expose read-only move facts; remove `order` items when unused; update counts (AR-13) |
| `compiler/cbackend/src/codegen/guards*`, `checks.rs` | Backend guard pass | Remove guard decisions; print `Check` statements only (AR-05) |
| `compiler/cbackend/src/codegen/{function,program,expr,cleanup,arms,array_arms}/*`, `plan.rs` | Emitter | Read plan facts for moves; remove template/closure/intrinsic/move heuristics (AR-06/07) |
| `compiler/tests/*` | Spec and impl suites | Extend order/emission/verifier/determinism suites; add ANF/move suites (AR-09) |

## Issue snapshot (baseline `9fcd32eb`)

Open G3-batch issues from `plans/single-drop-authority/05-findings.md` and the G3 issues named in
RD-03; all are open at baseline and are triaged in `05-findings.md` during execution.

| Issue | Title (short) | Cause class | Planned phase / disposition |
|---|---|---|---|
| #108 | initializer view keeps a temporary's other fields | missing initializer/ANF owners | Phase 3; test |
| #110 | initializer temporary in `take` argument has no owner | ANF statement temp owner | Phase 3; test |
| #115 | fresh struct read on short-circuit right has no owner | conditional-path sequencing | Phase 3; test |
| #117 | fresh struct projected in conditional argument has no owner | conditional sequencing | Phase 3; test |
| #128 | struct literal fixed-array/effectful fields out of order | ANF literal sequencing | Phase 3; ST test |
| #129 | owned reassignment reads old value through global raw pointer | evaluation order/alias | Phase 3 + Phase 4; test |
| #130 | store through a view whose index reassigns the view | evaluation order | Phase 3; test |
| #132 | read-lent raw-deref argument runs after later arguments | ANF call sequencing | Phase 3; ST test |
| #133 | discarded index skips its bounds check | `Check` on discard path | Phase 3; ST test |
| #134 | C `for` init release on `continue` | loop lowering/placement | Phase 3; test |
| #136 | `?:` literal arm's call result leaks | conditional sequencing | Phase 3; test |
| #139 | call result compared with null leaks | sequencing/owner | Phase 3; test |
| #157 | rest of field-moved temporary released at function end | statement-temp placement | Phase 3; test |
| #202 | dot call on generic call result leaks | sequencing/owner | Phase 3; test |
| #289 | template through raw deref leaks | template lowering in IR | Phase 3; test |
| #306 | lent generic argument before fresh call released twice at `T=String` | move/ANF conditional | Phase 3/4; test |
| #323 | generic discard at fixed-array `T` uses unsubstituted type | plan `DiscardForm` (#337) | Phase 4; test |
| #325 | raw pointer taken before statement is unseen alias | alias capture (#337) | Phase 4; test |
| #326 | literal arm reading conditional fresh call leaks | move strategy (#337) | Phase 4; test |
| #327 | fixed-array field through conditional fresh call invalid C | move strategy (#337) | Phase 4; test |
| #328 | lent struct temporary released at function end | statement-temp placement | Phase 3; test |
| #329 | initializer conditional struct argument double frees | initializer move fact (#337) | Phase 4; test |
| #331 | statement struct literal array field call order | ANF literal sequencing | Phase 3; test |
| #334 | conditional argument moving fresh array element invalid C | move strategy (#337) | Phase 4; test |
| #337 | backend still makes move decisions | move authority | Phase 4; close with acceptance |
| #46 | single move/drop authority | drop half done in G2; move half #337 | Close when #337 passes (AR-15) |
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
| new `own/lower/checks.rs`, `ir/checks.rs`, `codegen/checks.rs`, new test suites | <700 target | new single-concern modules | judged at each phase end (AR-11) |

## Gaps identified

### Gap 1: Effects remain nested in IR values
**Current behavior:** `ValueKind::{Call, ClosureCall, Template, Intrinsic, Materialize,
DiscardThen}` and effectful `Conditional` branches are emitted as one C expression or by backend
walks; evaluation order and guard emission are decided during C writing.
**Required behavior:** RD-03 Must 1–3: effects at statement level in source order; templates,
closures and intrinsics lowered in the front end; runtime checks are `Check` statements.
**Fix required:** `03-01`, `03-02`, `03-04` and Phases 2–3/5.

### Gap 2: Backend still classifies moves (#337)
**Current behavior:** six areas listed in #337 and `02` above classify value shapes and choose move
forms/releases/alias captures from `ValueKind`/type spelling; the plan has ownership operations but
not explicit move facts.
**Required behavior:** the concrete plan records `MovePlan`, `AliasCapture`, `MoveStrategy` and
`DiscardForm`; the emitter reads them; verifier seeds reject removed facts.
**Fix required:** `03-03` and Phase 4.

### Gap 3: Backend guard decisions and `order` facade tags
**Current behavior:** `codegen/guards*` classifies values and emits guards; `backend/ALLOWLIST`
still tags `order` items used by hook/closure/pinning paths.
**Required behavior:** only `Check` rendering remains; `order` facade items disappear as their
backend uses disappear; ALLOWLIST counts shrink.
**Fix required:** `03-02`, `03-04` and Phase 5.

## Dependencies

- **Internal:** G2 concrete plans/verifier (`ir/actions*`, `ir/verify*`, `codegen/plan.rs`), #336
  module split, `backend.rs` facade/ALLOWLIST, `bench.py`, `tools/emission/emission_diff.py`.
- **External:** the pinned SDK container (`m68k-amigaos-gcc`, `vc`, `vamos`, `m68k-amigaos-size`),
  `make gate`, `make emission-diff`, `make bench-compare`.

## Risks and concerns

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Full sequencing changes timings/order in subtle paths | Medium | High | ST order cases, existing evaluation-order suite, ASan/UBSan, fuzzer smoke, differential |
| Check placement on short-circuit/conditional/loop paths | Medium | High | Path-specific ST cases, fault tests, `control.rs`/loop tests |
| Move-fact migration changes emitted C unexpectedly | Medium | High | `make emission-diff BASE=<plan baseline>` every compiler phase; approved corrections only |
| Code size grows beyond 1% | Low | Medium | AR-23 spike (+0.08%/+0.22%); `make bench-compare` every phase |
| Legacy huge files slow review | Medium | Medium | Isolated hook edits, #336 child modules, AR-11 deferral table |
| Spec-test C fragment conflict | Low | High | Preserve; stop and record for owner ruling (AR-12/AR-16) |
