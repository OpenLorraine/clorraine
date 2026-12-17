# Move authority: making the plan the only source of moves (#337)

> **Document**: 03-03-move-authority.md
> **Parent**: [Index](00-index.md)
> **References**: AR-06/AR-07/AR-09/AR-11/AR-13; issue #337; RD-03 Technical Requirements; spec/17 §2 (AR-04 ruling)
> **CodeOps Artifact Schema**: 1

## Overview

G2 made the concrete per-instance plan the authority for releases, drops and emptying. The emitter
still classifies values and chooses move forms from `ValueKind` shape and type spelling in six
areas. This component records every move decision in the concrete plan (`BodyPlan` and
`InitializerPlan`) and makes the emitter read those facts instead. The plan is specialized per
concrete instance, so generic `T` is decided at its instance type. ANF lowering (03-01) removes
many conditional/arm shapes, but the plan states the resulting moves explicitly so the emitter
never re-classifies a value.

## Architecture

### Current architecture (post-#336 paths)

| #337 area | Front-end plan inputs | Backend decision sites to remove |
|---|---|---|
| 1. A read moves a raw pointee by spelling | `ir/actions/analysis.rs::{value_moves_pointee, value_reads_base, value_reads_alias, value_reads_named_binding, value_reads_raw_deref, value_is_stable_alias_source}`, `stores.rs`, `exits.rs`, initializers | `codegen/function/queries.rs::{value_moves_pointee, value_reads_base, value_reads_alias, value_reads_raw_deref, value_reads_named_binding, value_names_storage, value_is_stable_alias_source, releases_place, arm_is_projected_place, has_deferred_fill, stable_storage_value, place_may_overlap}`; uses in `function.rs::emit_assign`, `struct_store.rs`, `take_moves.rs`, `cleanup/returns.rs`, `program/global_init.rs` / initializer literals |
| 2. An arm moves caller storage by spelling | `ir/actions/analysis.rs::arm_has_storage_root`, `conditionals.rs`, `exits.rs` | `codegen/function/queries.rs::arm_has_storage_root`; uses in `array_arms.rs`, `array_store.rs`, `guards/storage.rs`, `guards/move_expr.rs`, `function/conditional_move.rs`, `arms.rs`, `statements.rs` |
| 3. Runtime take-alias capture | `ir/actions/conditionals.rs::consumed_range`; `ir/actions/stores.rs` consumption analysis | `function/conditional_move.rs::{arm_consumes_target, arm_consumes_target_in, consumed_pointees}`, `function/take_moves.rs::{take_alias_address, emit_take_alias}`, `guards/storage.rs::{storage_move_zero_expr, place_move_zero_expr}`, `array_arms.rs` |
| 4. Conditional / raw-alias move strategy | `conditionals.rs::{ArmEntry, ArmPlan, ConditionalPlan}`, `stores.rs` save/stage/compare operations | `function/conditional_move.rs::{emit_conditional_move_assign, emit_conditional_move_store}`, `arms.rs`, `array_arms.rs`, `guards/move_expr.rs`, `guards/storage.rs`, `cleanup/returns.rs::emit_conditional_move_return`, `function.rs::emit_raw_alias_move` |
| 5. Module initializer moves and fallbacks | `ir/actions/initializers.rs` + `initializers/*` slots, pins, emptyings, saves, releases | `program/init_*`, `program/global_init.rs`, `program/constant_arrays.rs`, `codegen/plan.rs::{planned_or, init_carries_owner, init_arm_moves, materialize_init_moved_conditional, emit_init_moved_*, init_literal_stays_compound, emit_init_pin_moves, note_init_move_out, push_init_move_out}` and the 13 `planned_or` fallbacks |
| 6. Discard form chosen from the unsubstituted type | `ir/actions/discards.rs::discard_has_destination` — currently **wrongly uses unsubstituted `value.ty.is_fixed_array()`** for calls/closures/conditionals (comment mirrors the emitter bug) | `function/statements.rs::emit_other_statement_at` discard branch `value.ty.is_fixed_array()` (#323); fix both planner and emitter to use concrete `ty` |

`codegen/plan.rs` exposes emitter helpers over the plan (`planned`, `statement_plan`,
`value_plan`, `part_plan`, etc.); `PlanView`/`RecipeView`/`HelperRef` are defined in
`ir/actions/view.rs` and re-exported through `backend::ir` (`backend.rs`). `BodyPlan` already
stores site operations, conditional arm plans, field ranges, parts and exit cleanup;
`InitializerPlan` stores slots, pins, saves, emptyings, releases, calls and residuals.
`codegen/function/queries.rs` also contains additional shape/storage predicates listed above
that still choose move or release forms from value spelling and must be inventoried and removed
or mapped to plan facts.

### Proposed move-fact model

Add to `compiler/front/src/ir/actions/moves.rs` (single concern; `ir/actions.rs` keeps its
existing keep-whole public types/entry walk) the canonical schema shared with AR-06:

```rust
/// One place/target a move reads or empties.
#[derive(Clone, Debug, PartialEq)]
pub enum MoveSource {
    Place(Place),
    Temp(TempId),
    Pointee(OperandSite),
    Projection { base: Box<MoveSource>, steps: Vec<Projection> },
}

/// Whether a moving store/read needs a runtime address comparison capture.
#[derive(Clone, Debug, PartialEq)]
pub struct AliasCapture {
    pub captured: OperandSite,
    pub target: MoveSource,
    pub consumed_range: bool,
}

/// The store form chosen for a moving conditional or raw alias.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConditionalForm {
    Branch,           // statement-per-arm branch store
    Expression,       // expression-form ternary/comma store
    CallArm,          // direct call-arm assignment (caller passes destination)
    CompareAddresses, // save old value, store, compare addresses on the raw alias path
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveStrategy {
    Direct,
    Saved { slot: u32 },
    Conditional { form: ConditionalForm },
    ArmLocal { literal: bool },
    CopyThenEmpty,
}

/// The move fact at one operand site.
#[derive(Clone, Debug, PartialEq)]
pub struct MovePlan {
    pub source: MoveSource,
    pub empties: Vec<MoveSource>,
    pub alias: Option<AliasCapture>,
    pub strategy: MoveStrategy,
}

/// How a discarded value is evaluated/emitted at its concrete type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardForm {
    /// Ordinary discarded value.
    Value,
    /// Statement-local destination for a non-fixed-array call/closure/literal/struct conditional
    /// whose concrete type needs a destination (`{ T d = empty; ...; (void)d; }`).
    Destination,
    /// Hidden destination for a fixed-array call/closure or per-arm fixed-array conditional.
    FixedArrayDestination,
}

/// The move fact at one module-initializer occurrence/slot.
#[derive(Clone, Debug, PartialEq)]
pub struct InitMove {
    pub occurrence: u32,
    pub slot: Option<SlotId>,
    pub source: MoveSource,
    pub empties: Vec<MoveSource>,
    pub alias: Option<AliasCapture>,
    pub strategy: MoveStrategy,
}
```

The existing `Operation`/`ConditionalPlan`/`ArmPlan` records remain the ownership work (release,
save, stage, compare, clear, store); the new `MovePlan`/`InitMove`/`DiscardForm` records are the
read-only move facts the emitter reads. The **same front-end planner pass** fills both from the
same concrete-instance analysis (`ir/actions/analysis.rs`, `stores.rs`, `exits.rs`, `conditionals.rs`,
`temps.rs`, `discards.rs`), and the verifier independently derives obligations and cross-checks
them, so the two representations cannot diverge silently.

Discard mapping (all `emit_other_statement_at` branches):
- `Value`: plain discarded value/conditional/expression with no destination;
- `Destination`: non-fixed-array call/closure/literal/struct conditional needing a
  statement-local destination (including the struct conditional stored arm-by-arm);
- `FixedArrayDestination`: fixed-array call/closure destination and per-arm fixed-array
  conditional (the per-arm work remains in `ConditionalPlan`/`ArmPlan`; `discard_has_destination`
  uses the concrete `ty`, fixing #323 for the planner and emitter together).

`BodyPlan` gains:
- `moves: BTreeMap<OperandSite, MovePlan>` with `move_plan(&self, site) -> Option<&MovePlan>`;
- `discards: BTreeMap<OperandSite, DiscardForm>` with `discard_form(&self, site) -> Option<DiscardForm>`;
- `checks: BTreeMap<OperandSite, PlannedCheck>` (03-02).

`InitializerPlan` gains:
- `moves: BTreeMap<(u32, Option<SlotId>), InitMove>` with `move_at(occurrence, slot) -> Option<&InitMove>`;
- literal/compound-form flags.

Lookups are on `BodyPlan`/`InitializerPlan` and exposed read-only through `PlanView` (not
`RecipeView`, which is a per-recipe release view); `ALLOWLIST` records the new `ir` rows and
updated counts. Missing map entries are missing facts: the verifier requires an entry at every
site/occurrence with a move obligation and reports `invalid move`.

### Planner population

- `ir/actions/analysis.rs` stays the single front-end classifier; its `value_moves_pointee`,
  `arm_has_storage_root`, read/alias/stability predicates feed the records rather than being
  re-derived in the backend.
- `stores.rs`/`exits.rs`/`conditionals.rs`/`temps.rs` fill `MovePlan` as they create the existing
  `Operation`s: raw pointee moves get `MoveSource::Pointee`/`Projection`; arm plans get their
  source/empties/strategy; `consumed_range` becomes `AliasCapture`; saves/stages choose
  `MoveStrategy::{Saved, Conditional, Direct, ArmLocal}`.
- `discards.rs` fills `DiscardForm` from concrete `ty`; `discard_has_destination` uses `ty`
  (not `value.ty`) for fixed-array calls/closures/conditionals. Add a #323 test for generic
  fixed-array discard at every discard form.
- `initializers.rs`/`initializers/*` fill `InitMove` and literal/compound flags from concrete
  types and the initializer IR lowering facts (03-01/03-04); key by occurrence/slot and expose
  through `PlanView`.
- `ir/verify` gains `Invariant::InvalidMove` (`"invalid move"`) and seeds in
  `ir/verify/seeds_moves.rs` that remove each fact: missing `BodyPlan.moves` entry, empty/corrupted
  `source`, empty `empties`, `alias: None` where one is required, wrong/default `strategy`,
  missing/wrong `DiscardForm`, missing `InitMove` and each initializer field. Because facts are
  non-Option, test helpers are `#[doc(hidden)]` corruption/removal methods on `BodyPlan`/
  `InitializerPlan` (matching the existing `sites_mut`/`operations_mut` pattern); seeds use them
  and assert the standard position text (`block B statement I`, `block B terminator`, or
  `initializer <occurrence> slot <slot>`). The verifier derives move obligations independently
  from ownership operations/CFG (same style as `seeds_values`/`seeds_taken`) and never trusts a
  plan fact as its own evidence.

### Emitter reads

- `backend.rs` `PlanView` gains read-only `move_plan`, `discard_form` and initializer move
  lookups; `ALLOWLIST` records them as `ir` (no new non-IR facade item). No front-end classifier
  is re-exported.
- `codegen/function/queries.rs`, `conditional_move.rs`, `take_moves.rs`, `array_store.rs`,
  `array_fill.rs`, `struct_store.rs`, `statements.rs`, `guards/storage.rs`, `guards/move_expr.rs`,
  `arms.rs`, `array_arms.rs`, `cleanup/returns.rs`, `plan.rs`, `program/init_*`, `global_init.rs`
  and `constant_arrays.rs` read the plan facts and choose no move form. Inventory every predicate
  in the table above: each is either removed (read plan facts instead) or explicitly shown to be
  a pure spelling/type helper with no move decision. Pinned G2 drop-boundary ST-11 recipe
  wrappers stay in their files (as established by #336) and receive plan facts; no new unpinned
  classifier is introduced.
- Remove `function/queries.rs::{value_moves_pointee, arm_has_storage_root, value_reads_*,
  value_names_storage, value_is_stable_alias_source, releases_place, arm_is_projected_place,
  has_deferred_fill, stable_storage_value, place_may_overlap}` and all six area heuristics.
  Remove `planned_or`/`init_carries_owner` fallbacks (defined in `codegen/plan.rs`, used in
  `function/*`, `array_arms.rs`, `program/init_*`), and replace them with explicit plan booleans/
  enums. `program/init_views`/`init_materialize` are not kept as AST expression lowerers: 03-04
  lowers module initializers into IR and keeps only plan-driven view/release spelling helpers.

## Error Handling

| Error case | Handling | AR Ref |
|---|---|---|
| Missing move fact at a site/occurrence or missing map entry | Verifier/internal error before C (debug/test), `invalid move`; release builds fail closed via planning error | AR-06 |
| Move fact contradicts ownership operations/obligations | Existing `missing source emptying`/`double release` invariants report; planner fixed at source; verifier cross-checks `MovePlan` against `Operation`/`ConditionalPlan` | AR-06 |
| Store shape needs a new strategy | Stop and update `MoveStrategy`/03-03 and AR before emitter; no hidden fallback in emitter | AR-06 |
| Emission differs from the Phase-3 baseline | `make emission-diff BASE=<Phase 3 baseline>` fails; only approved corrections with tests are allowed | AR-02/AR-09 |
| #337 acceptance would require narrowing issue scope | Stop and ask the owner for an explicit scope decision; do not silently keep predicates | AR-06 |

> **Traceability:** Every move fact and lookup references AR-06; emitter removal follows #337
> acceptance criteria.

## Testing Requirements

- ST-11–ST-15 and ST-17 in `07-testing-strategy.md`.
- `compiler/tests/move_authority_spec_test.rs`: plan facts for raw pointee, arm storage, alias
  capture, conditional strategy, initializer facts and #323 discard at generic fixed-array
  instances; runtime probes for #306, #323, #326, #327, #329, #334. `ir_verifier_spec_test.rs`:
  update the local invariant registry for `InvalidMove`; removal/corruption seeds report
  `invalid move` at the standard position.
- `compiler/tests/move_authority_impl_test.rs`: lookup/ALLOWLIST wiring, no-classifier source
  scan over the full predicate inventory, `PlanView` access, initializer `InitMove` keys;
  `drop_boundary_spec_test` remains green; `make emission-diff BASE=<Phase 3 baseline>` is
  byte-identical except approved corrections.
