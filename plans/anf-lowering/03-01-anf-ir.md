# ANF IR and statement set: A-normal-form lowering (G3)

> **Document**: 03-01-anf-ir.md
> **Parent**: [Index](00-index.md)
> **References**: AR-03/AR-04/AR-05/AR-07/AR-09/AR-12; spec/17 §2/§11; spec/04 §3/§4

## Overview

The IR becomes the sole authority for where every effect, runtime check and temporary is
evaluated. After lowering, a `Value` is pure unless it is the whole right-hand side of a statement.
The only new statement is `check` (ruled in AR-04); temporaries are ordinary IR places written by
`assign` (or `move`/`adopt`/`store` where ownership requires) and released by explicit drops.

## Architecture

### Current architecture

- `ValueKind::{Call, ClosureCall, Template, Intrinsic, Materialize, DiscardThen}` and effectful
  `Conditional`/short-circuit trees are nested inside one C expression; `codegen/expr/*`,
  `codegen/guards*`, `codegen/function/*`, and `codegen/program/*` walk those trees and choose
  order, guards, saving and store forms at emission.
- `own/sequencing.rs` pins only operands whose order is observable; `own/lower/*` uses
  `Materialize` and `DiscardThen` to defer guarded fills and conditional effects.
- `ir/guards.rs` predicts guards for loop headers; `ir/verify.rs` verifies ownership but has no
  effects-at-statement-level invariant.

### Proposed architecture

1. **One pure value grammar.** Keep literals, places/temps, member/index/unary/binary/cast/
   conditional/struct/array literals, and calls only as the direct right-hand side of an assigning
   or call statement. Add pure `ValueKind::IsNaN(Box<Value>)` so the float range check has a pure
   condition. Retire `ValueKind::{Template, Closure, ClosureCall, Intrinsic, Materialize,
   DiscardThen}` and `Statement::Guards` once the new lowering is live; an update `++`/`--` is
   represented by statements and a narrow pure arithmetic/cast value, never a nested update node.
2. **One check statement.** Add to `Statement`:
   ```rust
   pub enum CheckCode {
       Division,     // E11210
       Bounds,       // E11211
       FloatRange,   // E11212
   }
   pub struct Check {
       pub code: CheckCode,
       pub condition: Value, // always pure
   }
   ```
   `Statement::Check { code: CheckCode, condition: Value }` runs before the guarded operation and
   aborts without the cleanup ladder; its `Instr.span` is the guarded source line.
3. **Sequencing lowering.** `own/lower/value.rs` keeps `lower_value` as the entry but
   `lower_value` now returns a pure `Value`: any effectful subexpression is first lowered by
   `emit_effect(&mut self, expr) -> Value` into a source-ordered block of statements and a
   temporary (`TempId`/compiler place), returned as `Value::Temp`/place read. Every construct
   lowers operands left to right (callee/receiver, arguments, binary sides, index base/index,
   literal fields/elements, assignment target/value) before building its pure value.
4. **Explicit CFG for conditional evaluation.** When `&&`, `||` or `?:` contains an effect or a
   check in a conditionally evaluated position, lowering allocates a result temporary and emits
   explicit blocks:
   - evaluate the condition (and any checks) in the current block;
   - terminate with `Terminator::Branch` to the then/else block;
   - lower only the chosen arm/right operand in its block (including its checks/effects);
   - store the arm result in the join temporary and jump to a join block.
   Pure conditionals/short-circuits remain ordinary pure `ValueKind::Conditional`/`Binary` nodes.
   `if`/`while`/`for` conditions use the same lowering, with checks/effects in the condition block
   before the branch; loop test blocks stay inside the loop's CFG.
5. **Stable temporaries and §11 mapping.** Temporary ids are allocated monotonically in lowering
   (source) order from the existing `new_temp` counter; new CFG blocks are appended in fixed source
   order. Every emitted statement keeps the `Instr.span` of the source expression/statement it
   came from; the emitter emits `#line N` for a changed line as before and may repeat the same
   `#line N` for multiple statements of one source statement (AR-04 ruling, §11).
6. **ANF verifier invariant.** Add `Invariant::NestedEffect` (`"nested effect"`) to
   `ir/verify.rs`:
   - no `ValueKind::{Call, ClosureCall, Template, Intrinsic, Materialize, DiscardThen}` or
     update/unary-update `ValueKind::Unary` nested inside a `Value`; a `Call` is allowed only as
     the whole RHS of `Assign`/`Adopt`/`StorePointer`/`Discard` (and the existing `Statement::Call`
     form);
   - no `Statement::Guards`;
   - every `Check.condition` is pure (`IsNaN`, reads, arithmetic, casts, literals; no effects);
   - pure reads of temporaries/lends that G2 ownership checks track are validated by the existing
     ownership passes.
   Add seeds under `ir/verify/seeds_*` that place a call in a binary operand, a conditional arm and
   a check condition, and a template/closure/intrinsic value in a statement; each must report
   `nested effect` at the changed function/position. Seed tests also confirm a valid ANF graph is
   clean.

## Implementation Details

### New types and functions

- `compiler/front/src/ir.rs`: `CheckCode`, `Statement::Check { code, condition }`,
  `ValueKind::IsNaN(Box<Value>)`; remove retired `ValueKind` variants/`Statement::Guards` in
  Phase 5 after all lowering/emitter uses are gone (Phase 2 may keep variants temporarily behind
  tests only if needed for a bisectable migration, but the final control-flow IR must not contain
  them).
- `compiler/front/src/own/lower/value.rs` + new `own/lower/sequence.rs` (single concern: effect
  sequencing/CFG helpers): `emit_effect`, `emit_conditional_cfg`, `emit_logical_cfg`,
  `join_temp`, `emit_discard_value`.
- `compiler/front/src/own/lower/conditionals.rs`: replace pin/distribution heuristics that exist
  only to make backend conditional moves work with source-order lowering and explicit joins; keep
  the ownership/consumption rules G2 needs.
- `compiler/front/src/own/lowering` hooks in `own/call.rs`/`own/expr.rs`/`own/place.rs`:
  `lower_call` returns a pure call RHS or a `Statement::Call` effect; `expression_has_effects`
  remains only a classification helper for diagnostics, not an emitter decision.
- `compiler/front/src/ir/verify.rs` + `verify/body_order.rs`/`verify/ops.rs` + new
  `verify/seeds_anf.rs`: `Invariant::NestedEffect`, pure-value predicate, seeds.

### Integration points

- `own/emission.rs` `new_temp` and `Builder` blocks/terminators are reused; no new IR block kind.
- `own/sequencing.rs`'s pin classifier is retired/replaced by `emit_effect` source-order
  sequencing; its AST walk (`for_each_child`/`visit_expr_tree`) stays available for diagnostics
  and planning until Phase 5 removes unused paths.
- The existing `ir/actions` planner walks the new statements; `Check` has no ownership work and is
  represented as an empty/`NoWork` plan entry (or no site entry with verifier coverage).

## Error Handling

| Error case | Handling | AR Ref |
|---|---|---|
| Effect nested in a pure value or `Check.condition` after lowering | Verifier panic `internal compiler error: IR verifier: nested effect in <fn> at <position>` (debug/test builds) | AR-04/AR-10 (requirements) |
| Unsupported effect form reaching lowering | Front-end internal failure before emission; no C written | AR-04 |
| Unstable temporary/block numbering | `determinism` suite reports; fixed by monotonic allocation | AR-09 |

> **Traceability:** Every design choice above references AR-04/AR-07/AR-09/AR-12; error handling
> follows the G2 verifier panic contract.

## Testing Requirements

- ST-01–ST-03, ST-07–ST-09 in `07-testing-strategy.md`.
- `compiler/tests/ir_verifier_spec_test.rs`: clean ANSI graph, nested-effect seeds for call/binary,
  conditional arm, check condition, update and retired value form; `ir_verifier_impl_test.rs`
  deterministic temp/position checks; `anf_lowering_spec_test.rs` for IR/order behavior.
- `compiler/tests/determinism_spec_test.rs`: ANF-heavy generic program repeated across profiles
  produces identical C.
