# ANF IR and statement set: A-normal-form lowering (G3)

> **Document**: 03-01-anf-ir.md
> **Parent**: [Index](00-index.md)
> **References**: AR-03/AR-04/AR-05/AR-07/AR-09/AR-12; spec/17 §2/§11; spec/04 §3/§4
> **CodeOps Artifact Schema**: 1

## Overview

The IR becomes the sole authority for where every effect, runtime check and temporary is
evaluated. After lowering, a `Value` is pure unless it is the whole right-hand side of a statement.
The only new statement is `check` (ruled in AR-04); temporaries are ordinary IR places written by
`assign` (or `move`/`adopt`/`store` where ownership requires) and released by explicit drops or
`ReleaseTemp` statements.

## Architecture

### Current architecture

- `ValueKind::{Call, ClosureCall, Template, Intrinsic, Materialize, DiscardThen}` and effectful
  `Conditional`/short-circuit trees are nested inside one C expression; `codegen/expr/*`,
  `codegen/guards*`, `codegen/function/*`, and `codegen/program/*` walk those trees and choose
  order, guards, saving and store forms at emission.
- `own/sequencing.rs` pins only operands whose order is observable; `own/lower/*` uses
  `Materialize` and `DiscardThen` to defer guarded fills and conditional effects. `Materialize`
  also carries named destination carriers (`destination`), post-call `move_outs`/`value_move_outs`
  and the non-releasing `adopting` flag.
- `ir/guards.rs` predicts guards for loop headers; `ir/verify.rs` verifies ownership but has no
  effects-at-statement-level invariant. `ir/concrete.rs` lowers each generic declaration **once**
  into a shared graph and carries per-instance types in `ConcreteBody`; `ir/actions::plan` builds
  per-instance `BodyPlan` records from those concrete bodies.
- Module initializers have no IR function body: `codegen/program/global_lower.rs`,
  `global_intrinsics.rs`, `init_templates.rs`, `init_materialize.rs`, `init_views.rs`,
  `init_literal.rs`, `init_pins.rs` and `constant_arrays.rs` lower and emit them in the backend.

### Proposed architecture

1. **One pure value grammar.** Keep literals, places/temps, member reads, non-update unary/binary
   operators, casts, pure conditionals/short-circuits, struct/array literals, `IsNaN` and the
   pure target expressions `SizeOf`/`OffsetOf`; calls are allowed only as the direct right-hand
   side of `Assign`, `Adopt`, `StorePointer` or `Discard` and in the existing `Statement::Call`
   form. Every terminator value (`Return`, `Branch` condition, `Switch` value/arms), every
   `MoveOutValue` value and every `Statement::Check` operand is pure. An update `++`/`--` is
   represented by statements (read old value into a temp, compute a pure arithmetic/cast value with
   the concrete wrap width, store, yield old/new temp), never by a `ValueKind` update node.
   Retire `ValueKind::{Template, Closure, ClosureCall, Intrinsic, Materialize, DiscardThen}` and
   `Statement::Guards` in Phase 5 once all lowering/emitter uses are gone; templates lower to a
   pure concrete `TemplateBuild` parts value (03-04), closures/FFI hooks/intrinsics lower to
   ordinary calls/values and IR plan facts, and no retired form remains in the final IR.
2. **One check statement with concrete per-instance planning.** Add to `Statement`:
   ```rust
   pub enum CheckCode {
       Division,     // E11210
       Bounds,       // E11211 (index and slice range)
       FloatRange,   // E11212
   }
   pub enum CheckOperands {
       Division { dividend: Value, divisor: Value },
       Bounds { base: Value, index: Value },
       FloatRange { value: Value, target: Ty },
       SliceRange { source: Value, lo: Value, hi: Value }, // code Bounds
   }
   pub struct Check {
       pub code: CheckCode,
       pub operands: CheckOperands,
   }
   ```
   The shared graph emits `Statement::Check { code, operands }` at the guarded source position with
   pure, source-ordered operand values. Because a generic body is lowered once before
   monomorphization, concrete type facts are not decided here. Per `ConcreteBody` (in
   `ir/actions::plan`), the new `ir/actions/checks.rs` uses `ConcreteBody::slots`/substitution and
   the formula builders in `own/lower/checks.rs` to build `BodyPlan` `PlannedCheck { code,
   condition: Option<Value> }` at the check's `OperandSite`:
   - `Some(condition)` is a pure IR value evaluated by the emitter;
   - `None` means the concrete instance needs no runtime check (for example float division, a safe
     constant index/divisor, or a zero-bound slice).
   The check has an explicit `OperandSite` and a required `PlannedCheck` entry (no "empty/NoWork or
   no site entry" ambiguity); the planner/verifier traverse its operands for reads/liveness and
   the verifier requires a decision for every check site. The emitter prints only the planned
   condition, with no type inspection or formula decision (03-02).
3. **Sequencing lowering.** `own/lower/value.rs` keeps `lower_value` as the entry, but it returns
   a pure `Value`: every effectful subexpression is first lowered by
   `emit_effect(&mut self, expr) -> Value` into a source-ordered block of statements and a
   temporary, returned as a `Value::Temp`/place read. Source order follows spec 04 §3/§4 for
   **every** operand: an operand whose read/value or trap can be observed or changed by a later
   effect, or whose trap must precede a later effect, is stored into a statement temporary even if
   it is not itself effectful (for example `counter + next()`, or a read before a later check).
   Keep the order analysis in `own/sequencing.rs` as a front-end analysis helper (not an emitter
   decision) and replace its pinning heuristic's output with explicit `emit_effect` statement
   sequencing. Every construct lowers operands left to right (callee/receiver, arguments, binary
   sides, index base/index, literal fields/elements, assignment target/value) before building its
   pure value. Updates and compound assignments lower to explicit statements: target base/index
   evaluated once into temps, bounds check emitted at the guarded position, old value read into a
   temp (where needed), RHS/operands evaluated in order, pure arithmetic/cast with concrete wrap
   width, store, and old/new result temp; no update `ValueKind` survives. A `for` step that cannot
   stay in the compact header uses the step block's statements and the flat loop form only where
   structured emission cannot represent it (03-02 keeps Check-bearing loops structured).
4. **Explicit CFG for conditional evaluation.** When `&&`, `||` or `?:` contains an effect or a
   check in a conditionally evaluated position, lowering allocates a result temporary and emits
   explicit blocks:
   - evaluate the condition (and any checks) in the current block;
   - terminate with `Terminator::Branch` to the then/else block;
   - lower only the chosen arm/right operand in its block (including its checks/effects);
   - store the arm result in the join temporary and jump to a join block.
   Pure conditionals/short-circuits remain ordinary pure `ValueKind::Conditional`/`Binary` nodes.
   `if`/`while`/`for` conditions use the same lowering, with checks/effects in the condition block
   before the branch; loop test blocks are emitted inside the structured loop form (03-02).
   Conditional projections that move, fill or take from an arm use the same explicit per-arm blocks
   with a join/carrier temporary.
5. **Replacement of `Materialize`/`DiscardThen`/`Statement::Guards`.** The pre-Phase-3 lowering's
   helper value forms map to ordinary statements/blocks rather than disappearing:
   - `Materialize` with `temp`/`destination` becomes `Assign`/`Adopt`/`StorePointer` into an
     ordinary compiler temporary or named carrier place; a body-scope loop carrier is a generated
     local with its ordinary scope `Drop` and a release of the previous value before each re-fill
     (explicit `ReleaseTemp`/`Assign` pre-drop), matching the current `destination` lifetime;
   - `move_outs` become `Statement::MoveOut` and `value_move_outs` become
     `Statement::MoveOutValue`, placed in the evaluated block immediately after the call/take (in
     branch/CFG blocks for guarded positions);
   - `adopting: true` becomes `Statement::Adopt` into the consumer (the carrier is not released);
     `adopting: false` keeps an ordinary result temp with `MoveOut`/`MoveOutValue` after the call
     and `ReleaseTemp` at statement end;
   - conditional-projection consumption (`own/lower/consume.rs`) lowers to per-arm explicit blocks
     with a join/carrier temp, branch-local `MoveOut`/`MoveOutValue`/`Adopt` and the carrier's
     statement release;
   - `DiscardThen` structural `len` effects lower to effect statements followed by the constant
     extent value (branch CFG when lazy);
   - `Statement::Guards` becomes explicit `Statement::Check` entries at the store-target
     evaluation position, with the target index/base evaluated once.
   Existing planner/verifier handlers for the retired forms (`ir/actions.rs`, `ir/actions/*`,
   `ir/verify/*`, `ir/concrete/{sites,slots}.rs`, `ir/modifies.rs`, `own/generics.rs`,
   `own/instance_check.rs`, `own/loops/shape.rs`, `own/lower/discards.rs`, `own/statements.rs`,
   `backend/ALLOWLIST` and seed tests) are updated/removed in the same phases as the forms; no
   exhaustive match references a retired variant after Phase 5.
6. **Stable temporaries, spans and §11 mapping.** Temporary ids are allocated monotonically in
   lowering (source) order from the existing `new_temp` counter; new CFG blocks are appended in
   fixed source order. Every IR statement/block generated from one source statement carries that
   source statement's source line/file (`Instr.span`), including sequenced temporaries and
   checks; the emitter may repeat `#line N` for multiple statements of one source statement and
   never attributes one source statement to multiple source lines. Generated cleanup is attributed
   to the scope's closing line (spec/17 §11). This applies to multi-line source expressions too:
   the statement's starting source line is the line for all of its generated statements/checks.
7. **Module initializer bodies.** Module initializers lower in the front end into the existing IR
   `Function`/`Builder` body form marked with an initializer origin (no new IR statement or body
   contract), using the same statements/checks/sequencing and concrete-instance planning as
   function bodies; `InitializerPlan` keeps the ownership slots/releases/retention and move facts
   keyed by occurrence/slot. The emitter prints `cl_init_<module>` from these IR bodies and plan
   facts; backend AST-expression lowering is removed (03-04).
8. **ANF verifier invariant.** Add `Invariant::NestedEffect` (`"nested effect"`) to
   `ir/verify.rs`:
   - no `ValueKind::{Call, ClosureCall, Template, Closure, Intrinsic, Materialize, DiscardThen}`
     or update `ValueKind::Unary` nested inside a `Value`; `Call` is allowed only as the whole RHS
     of `Assign`/`Adopt`/`StorePointer`/`Discard` (and `Statement::Call`);
   - no `Statement::Guards`;
   - `Check` operands and every planned condition are pure: literals, reads/places/temps, member
     reads, non-update pure operators/casts, `IsNaN`, pure `SizeOf`/`OffsetOf`; no calls, effects,
     updates, trapping `Index`/`Div`/`Rem` or float-to-integer casts;
   - terminator values and `MoveOutValue` values are pure;
   - every `Check` site has a `PlannedCheck` decision (condition present or explicitly omitted);
   - retired value forms are absent by compile-time removal in Phase 5 and by a source/absence
     scan before removal.
   Add seeds under `ir/verify/seeds_anf.rs` that place a call in a binary operand, a conditional
   arm and a check operand, plus a clean ANF graph; each malformed graph must report
   `nested effect` at the changed function/position. Seeds use only forms that survive the final
   IR (no retired variants); Phase 2 adds the invariant and direct `verify`/unit tests but gates
   default enforcement off for ordinary compiles until the Phase 5 lowering/retirement is
   complete, then a Phase 5 task enables it by default and runs the corpus/seed suite.

## Implementation Details

### New types and functions

- `compiler/front/src/ir.rs`: `CheckCode`, `CheckOperands`, `Statement::Check { code, operands }`,
  `ValueKind::IsNaN(Box<Value>)`, pure `ValueKind::SizeOf`/`OffsetOf` (if placed in `ir.rs`),
  `PlannedCheck`/move fact types in `ir/actions`; remove retired `ValueKind` variants/
  `Statement::Guards` in Phase 5 after all lowering/emitter uses are gone.
- `compiler/front/src/own/lower/value.rs` + new `own/lower/sequence.rs` (single concern: effect
  sequencing/CFG helpers): `emit_effect`, `emit_conditional_cfg`, `emit_logical_cfg`,
  `join_temp`, `emit_discard_value`, and the statement mapping for `Materialize`/`DiscardThen`/
  update/compound forms.
- `compiler/front/src/own/lower/checks.rs`: formula builders used by the concrete-instance check
  planner (`division_condition`, `bounds_condition`, `slice_condition`, `float_range_condition`,
  constant classification); no pre-specialization concrete-type decisions.
- `compiler/front/src/ir/actions/checks.rs` (new) + `ir/actions/lower.rs` (new): per-`ConcreteBody`
  check condition/omission planning into `BodyPlan.checks`, and concrete-instance materialization
  of type-dependent effect/template/closure/intrinsic descriptors (03-04) while reusing the shared
  graph and existing `BodyPlan`/`PlanView` surfaces. Ordinary call facts gain the front-end-decided
  callable target/environment form (`CallTarget`/`CallForm`) and IR-tagged closure/hook plan facts
  described in 03-04; the emitter spells the planned call form and never inspects value shape.
- `compiler/front/src/own/initializer_lowering.rs` (new): front-end lowering of module initializers
  into the existing IR `Function`/`Builder` body form with initializer origin, spans and global
  stores/checks/effects.
- `compiler/front/src/own/lower/conditionals.rs`: replace pin/distribution heuristics that exist
  only to make backend conditional moves work with source-order lowering and explicit joins; keep
  the ownership/consumption rules G2 needs (re-expressed as statement/CFG forms above).
- `compiler/front/src/own/call.rs`/`own/expr.rs`/`own/place.rs`/`own/statements.rs`/`own/loops/*`:
  `lower_call` returns a pure call RHS or a `Statement::Call` effect; `expression_has_effects`
  remains only a classification helper; loop condition lowering emits structured check/effect test
  blocks; updates/compound assignments lower to statements.
- `compiler/front/src/ir/verify.rs` + `verify/body_order.rs`/`verify/ops.rs`/`verify/reads.rs`/
  `verify/flow.rs`/`verify/sites.rs`/`verify/changes.rs`/`verify/staged.rs` + new
  `verify/seeds_anf.rs`: `Invariant::NestedEffect`, pure-value conditions, check-site decision
  checks, seeds, and coverage for `Statement::Check`/`ValueKind::IsNaN`.
- `compiler/front/src/ir/concrete/sites.rs`/`slots.rs`, `ir/modifies.rs`: include `Check` operands
  and `IsNaN`/`SizeOf`/`OffsetOf` in operand numbering/slot resolution and pure read/modifies
  analysis; `Statement::Check` has an explicit site entry.
- `compiler/front/src/backend/ALLOWLIST`/`backend.rs`: add IR-tagged rows for the new IR types/
  lookups/statement variants and update counts; remove order-tagged rows in Phase 5 (03-04).

### Integration points

- `own/emission.rs` `new_temp` and `Builder` blocks/terminators are reused; no new IR block kind.
- `own/sequencing.rs`'s `OperandClass`/snapshot analysis stays as a front-end analysis helper for
  source-order preservation; its emitter-decision role and backend `pin_positions` facade row are
  removed; its AST walk (`for_each_child`/`visit_expr_tree`) stays available for diagnostics and
  planning until Phase 5 removes unused paths.
- `ir/actions::plan` runs concrete check/effect planning per `ConcreteBody` and retains the
  existing `Operation`/`ConditionalPlan` ownership work; `BodyPlan` gains `checks`, `moves`,
  `discards` and initializer move records; `PlanView` exposes read-only lookups.
- The existing `ir/actions` planner walks the new statements; `Check` produces a required
  `PlannedCheck` decision (with no ownership work of its own beyond reading its pure operands),
  not an "optional/no site entry". Module initializer bodies are planned/verified through the same
  machinery.
- Backend `codegen` receives only concrete/materialized ordinary statements/values and plan facts;
  no retired value form or concrete-type guard/template/closure/intrinsic decision remains.

## Error Handling

| Error case | Handling | AR Ref |
|---|---|---|
| Effect nested in a pure value, terminator value or `Check` operand/condition after lowering | Verifier panic `internal compiler error: IR verifier: nested effect in <fn> at <position>` (debug/test builds) | AR-04/AR-10 (requirements) |
| `Check` site without a `PlannedCheck` decision or non-pure planned condition | Verifier/internal error before C (`nested effect`/`invalid move`/planning error); no C written | AR-04/AR-05 |
| Unsupported effect/update form reaching lowering | Front-end internal failure before emission; no C written | AR-04 |
| Retired value form or `Statement::Guards` reaches a backend/verifier stage | Compile error from enum absence in Phase 5, or verifier `nested effect` before removal; stop and complete cleanup | AR-04/AR-07 |
| Unstable temporary/block numbering or span drift | `determinism`/line-mapping suite reports; fixed by monotonic source-order allocation and statement-line spans | AR-09; spec/17 §11 |
| Module initializer or generic instance needs a type-dependent decision | `ir/actions/checks.rs`/`ir/actions/lower.rs` failure before C; no silent fallback | AR-04/AR-05 |

> **Traceability:** Every design choice above references AR-04/AR-07/AR-09/AR-12; error handling
> follows the G2 verifier panic contract.

## Testing Requirements

- ST-01–ST-10 in `07-testing-strategy.md` (source ordering, updates/compound, checks, retired forms,
  invariant seeds, spans, per-profile determinism, generic instances, module initializers).
- `compiler/tests/ir_verifier_spec_test.rs`: clean ANF graph, nested-effect seeds (call in binary,
  conditional arm, check operand), pure check operand/omitted-decision cases, retired-form absence/
  source scan; update the local invariant registry/`Kind` for new invariants and removal of
  retired-form seeds. `ir_verifier_impl_test.rs`: deterministic temp/position checks, gating and
  driver forcing (debug builds only). `anf_lowering_spec_test.rs` for IR/order behavior;
  `anf_lowering_impl_test.rs` for CFG/temp/update/span shapes.
- `compiler/tests/determinism_spec_test.rs`: ANF-heavy generic program repeated per profile produces
  identical C on that profile.
- Update all exhaustive-match consumers and seed fixtures listed above; update implementation C
  pins in the phase that changes C, each with a reason.
