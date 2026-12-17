# Move authority: making the plan the only source of moves (#337)

> **Document**: 03-03-move-authority.md
> **Parent**: [Index](00-index.md)
> **References**: AR-06/AR-07/AR-09/AR-11/AR-13; issue #337; RD-03 Technical Requirements; spec/17 §2 (AR-04 ruling)

## Overview

G2 made the concrete per-instance plan the authority for releases, drops and emptying. The emitter
still classifies values and chooses move forms from `ValueKind` shape and type spelling in six
areas. This component records every move decision in the concrete plan (`BodyPlan` and
`InitializerPlan`) and makes the emitter read those facts instead. The plan is specialized per
concrete instance, so generic `T` is decided at its instance type. ANF lowering (03-01) removes
many conditional/arm shapes, but the plan still states the resulting moves explicitly so the
emitter never re-classifies a value.

## Architecture

### Current architecture (post-#336 paths)

| #337 area | Front-end plan inputs | Backend decision sites to remove |
|---|---|---|
| 1. A read moves a raw pointee by spelling | `ir/actions/analysis.rs::value_moves_pointee`, `stores.rs`, `exits.rs`, initializers | `codegen/function/queries.rs::value_moves_pointee`; uses in `function.rs::emit_assign`, `struct_store.rs`, `take_moves.rs`, `cleanup/returns.rs`, `program/global_init.rs` / initializer literals |
| 2. An arm moves caller storage by spelling | `ir/actions/analysis.rs::arm_has_storage_root`, `conditionals.rs`, `exits.rs` | `codegen/function/queries.rs::arm_has_storage_root`; uses in `array_arms.rs`, `array_store.rs`, `guards/storage.rs`, `guards/move_expr.rs`, `function/conditional_move.rs` |
| 3. Runtime take-alias capture | `ir/actions/conditionals.rs::consumed_range`; `ir/actions/stores.rs` consumption analysis | `function/conditional_move.rs::{arm_consumes_target, arm_consumes_target_in, consumed_pointees}`, `function/take_moves.rs::{take_alias_address, emit_take_alias}`, `guards/storage.rs::{storage_move_zero_expr, place_move_zero_expr}`, `array_arms.rs` |
| 4. Conditional / raw-alias move strategy | `conditionals.rs::{ArmEntry, ArmPlan, ConditionalPlan}`, `stores.rs` save/stage/compare operations | `function/conditional_move.rs::{emit_conditional_move_assign*, emit_conditional_move_store}`, `arms.rs`, `array_arms.rs`, `guards/move_expr.rs`, `guards/storage.rs`, `cleanup/returns.rs::emit_conditional_move_return`, `function.rs::emit_raw_alias_move` |
| 5. Module initializer moves and fallbacks | `ir/actions/initializers.rs` + `initializers/walk.rs` slots, pins, emptyings, saves, releases | `program/init_*` (`init_carries_owner`, `init_arm_moves`, `materialize_init_moved_conditional`, `emit_init_moved_arm`, `emit_init_moved_fields`, `init_literal_stays_compound`, `emit_init_pin_moves`, `note_init_move_out`, `push_init_move_out`, 13 `planned_or` fallbacks) |
| 6. Discard form chosen from the unsubstituted type | `ir/actions/discards.rs::discard_has_destination` already uses concrete `ty` | `function/statements.rs::emit_other_statement_at` discard branch `value.ty.is_fixed_array()` (#323) |

`codegen/plan.rs` exposes `PlanView`/`RecipeView`/`HelperRef`; `BodyPlan` already stores site
operations, conditional arm plans, field ranges, parts and exit cleanup; `InitializerPlan` stores
slots, pins, saves, emptyings, releases, calls and residuals.

### Proposed move-fact model

Add to `compiler/front/src/ir/actions.rs` (or `actions/moves.rs` to keep `actions.rs` within its
existing keep-whole concern split):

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
    /// The operand whose evaluation is captured before the call/compare.
    pub captured: OperandSite,
    /// The saved destination the capture is compared against.
    pub target: MoveSource,
    /// True when a `take` in the subtree can consume part of the saved target.
    pub consumed_range: bool,
}

/// The store form chosen for a moving conditional or raw alias.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConditionalForm {
    /// Statement-per-arm branch store.
    Branch,
    /// Expression-form ternary/comma store.
    Expression,
    /// Direct call-arm assignment (caller passes destination).
    CallArm,
    /// Save old value, store, compare addresses on the raw alias path.
    CompareAddresses,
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
    /// Storage emptied after the transfer (places, temps, raw pointees, fields).
    pub empties: Vec<MoveSource>,
    pub alias: Option<AliasCapture>,
    pub strategy: MoveStrategy,
}

/// How a discarded value is evaluated/emitted at its concrete type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardForm {
    Value,                       // ordinary C expression discarded with `(void)`
    Destination,                 // statement-local destination `{ T d = empty; ...; (void)d; }`
    FixedArrayDestination,       // hidden destination / per-arm conditional fixed-array discard
}
```

`BodyPlan` gains:
- `moves: BTreeMap<OperandSite, MovePlan>` with `pub fn move_plan(&self, site: &OperandSite) -> Option<&MovePlan>`
  (and a read-only lookup on `PlanView`/`BodyPlan` views);
- `discards: BTreeMap<OperandSite, DiscardForm>` with `pub fn discard_form(&self, site: &OperandSite) -> Option<DiscardForm>`;
- `InitializerPlan` gains per-slot/occurrence move facts (`InitMove { source, empties, strategy }`)
  and literal/compound-form flags; `InitializerPlan::move_at` is exposed through the same view.

### Planner population

- `ir/actions/analysis.rs` stays the single front-end classifier; its `value_moves_pointee`,
  `arm_has_storage_root`, `value_reads_base`, `value_reads_alias`, `value_is_stable_alias_source`
  results feed the records rather than being re-derived in the backend.
- `stores.rs`/`exits.rs`/`conditionals.rs`/`temps.rs` fill `MovePlan` as they create the existing
  `Operation`s: raw pointee moves get `MoveSource::Pointee`/`Projection`; arm plans get their
  source/empties/strategy; `consumed_range` becomes `AliasCapture`; saves/stages choose
  `MoveStrategy::{Saved, Conditional, CompareAddresses}`.
- `initializers.rs`/`initializers/walk.rs` fill `InitMove` and `DiscardForm` from concrete types;
  #323 fixed-array discard is decided at the instance type.
- `ir/verify` gains `Invariant::InvalidMove` (`"invalid move"`) and seeds in
  `ir/verify/seeds_moves.rs` that remove each fact (source, empty, alias capture, strategy,
  discard form, initializer move) from a clean plan; each must report at the affected function/
  site. The verifier independently checks move facts against obligations (same style as
  `seeds_values`/`seeds_taken`).

### Emitter reads

- `backend.rs` `PlanView`/`RecipeView` gains read-only `move_plan(site)`, `discard_form(site)`,
  and initializer move lookups; `ALLOWLIST` records them as `ir` (the facade non-IR part stays
  shrinking). No front-end classifier function is re-exported.
- `codegen/function/queries.rs`, `conditional_move.rs`, `take_moves.rs`, `array_store.rs`,
  `array_fill.rs`, `struct_store.rs`, `statements.rs`, `guards/storage.rs`, `guards/move_expr.rs`,
  `arms.rs`, `array_arms.rs`, `cleanup/returns.rs`, `program/init_*` read the plan facts and choose
  no move form. Pinned ST-11 recipe wrappers stay in their files (as established by #336) and
  receive plan facts; no new unpinned classifier is introduced.
- Remove `function/queries.rs::{value_moves_pointee, arm_has_storage_root}` and all six area
  heuristics; replace `planned_or(...)` fallbacks in initializer/storage paths with explicit plan
  booleans/enums.

## Error Handling

| Error case | Handling | AR Ref |
|---|---|---|
| Missing move fact at a site | Verifier/internal error before C (debug/test), `invalid move`; release builds fail closed via planning error | AR-06 |
| Move fact contradicts ownership obligations | Existing `missing source emptying`/`double release` invariants report; planner fixed at source | AR-06 |
| Store shape needs a new strategy | Stop and update `MoveStrategy`/03-03 and AR before emitter; no hidden fallback in emitter | AR-06 |
| Emission differs from baseline | `make emission-diff` fails; only approved corrections with tests are allowed | AR-02/AR-09 |

> **Traceability:** Every move fact and lookup references AR-06; emitter removal follows #337
> acceptance criteria.

## Testing Requirements

- ST-15–ST-18 in `07-testing-strategy.md`.
- `compiler/tests/move_authority_spec_test.rs`: plan facts for raw pointee, arm storage, alias
  capture, conditional strategy, initializer facts and #323 discard; runtime probes for #306,
  #323, #326, #327, #329, #334. `ir_verifier_spec_test.rs`: removal seeds report `invalid move`.
- `compiler/tests/move_authority_impl_test.rs`: lookup/ALLOWLIST wiring and no-classifier source
  check; `drop_boundary_spec_test` remains green; `make emission-diff` is byte-identical except
  approved corrections.
