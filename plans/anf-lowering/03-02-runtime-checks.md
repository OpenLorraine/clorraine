# Runtime checks as IR statements: A-normal-form lowering (G3)

> **Document**: 03-02-runtime-checks.md
> **Parent**: [Index](00-index.md)
> **References**: AR-04/AR-05/AR-09/AR-12; spec/17 §10/§11; requirements AR-18 and AR-04 ruling

## Overview

Runtime checks are emitted today by walking values in `codegen/guards*` and deciding guard
formulas at C-writing time. G3 lowers every index bounds check (E11211), integer division/remainder
zero/overflow check (E11210), and float-to-integer range check (E11212) to a `Statement::Check`
at the exact source evaluation point. The backend prints the `Check` statement and never decides
whether a guard exists, where it goes, or which formula to use.

## Architecture

### Current architecture

- `codegen/guards/checks.rs` owns `division_guard_condition`, `bounds_guard_condition`,
  `float_guard_condition`, `emit_division_guard`, `emit_bounds_guard`, `emit_float_guard`, and
  `trap_expression`; `guards/emit.rs`, `guards.rs`, `guards/parts.rs` (merged) walk values and
  embed guards in expressions/loop headers.
- `ir/guards.rs` exposes `value_needs_guards`/`value_has_materialize` for loop-shape decisions;
  `backend::ir` re-exports both.
- `codegen/function/statements.rs` emits `Statement::Guards` for store-target checks; loop
  emission in `control.rs`/`function/entry.rs` decides header vs body guards.
- `codegen/render.rs` has `bounds_condition`/`signed_min` helpers used only by guard formulas.

### Proposed architecture

1. **Front-end condition construction** (`compiler/front/src/own/lower/checks.rs`):
   - `fn lower_check(&mut self, code: CheckCode, condition: Value)` emits `Statement::Check`
     with the current span and returns nothing; conditions are pure values built from temps/places
     and concrete-instance types.
   - **Bounds**: emit for every fixed-array index, view/string index and chained index, including
     discarded index expressions (#133) and store-target indices. Use the existing formula
     `index < 0 || index >= extent/len` for signed indexes (cast to unsigned for comparison) and
     `index >= extent/len` for unsigned indexes; omit only when the front-end knows a constant
     in-range index (keeping the same behavior as today); a constant index still checks if it is
     out of range / negative. `len` is read from the view/array value exactly where the backend
     read it.
   - **Division/remainder**: emit for integer `/` and `%` (not float): if the divisor is a known
     non-zero constant other than `-1`, no check; if `-1` and signed, check `dividend == MIN`; if
     boolean divisor, check `divisor == 0`; otherwise check `divisor == 0 || (dividend == MIN &&
     divisor == -1)` for signed values and `divisor == 0` for unsigned. Constant zero divisor
     lowers to an always-true condition (or the existing always-fault path) preserving E11210.
     `MIN` and casts are built as pure IR casts/values with the same widths as today.
   - **Float conversion**: emit when a float is cast to an integer type; build `IsNaN(value) ||
     !(value >= low && value <= high)` with the same bounds per target scalar width/signedness
     (i8/i16/i32/isize/u8/u16/u32/usize).
   - Placement follows ANF: checks are emitted in the block/path where the guarded value is
     evaluated. A skipped short-circuit right side or conditional arm gets no check on the untaken
     path; a loop condition's check lives in its condition block; a discarded expression keeps its
     checks before the discard.
   - `CheckCode` maps to fixed diagnostics/messages:
     `Division -> ("E11210", "integer division by zero")`,
     `Bounds -> ("E11211", "index out of range")`,
     `FloatRange -> ("E11212", "float-to-integer conversion out of range")`.
2. **Emitter**: replace guard walking with a single `codegen/checks.rs`:
   ```rust
   pub(super) fn emit_check(&mut self, span: Span, code: CheckCode, condition: &Value) {
       self.emit_line_directive(span);
       let condition_c = self.value(condition);
       self.push(&format!(
           "    if ({condition_c}) cl_trap(\"{}\", \"{}\");",
           code.diagnostic(), code.message()
       ));
   }
   ```
   `Statement::Check` is emitted in `function/statements.rs` at its position; checks have no
   stacked cleanup and no expression embedding. `ValueKind::IsNaN` is rendered as `cl_isnan(v)` in
   `codegen/expr/operators.rs`.
3. **Loop and conditional shapes**: `own/loops/*` lowers conditions through `own/lower/checks.rs`
   and `own/lower/sequence.rs`; `function/control.rs` no longer calls `emit_guards` or scans values
   for guard placement. Structured loop emission stays where the new IR is a plain value/check
   sequence; flat label/goto is chosen by the existing loop shape logic over explicit IR blocks.
4. **Retired surface**: delete guard formulas/traversal from `codegen/guards/{checks,emit,move_expr,
   storage,discard}.rs`, `codegen/guards.rs`, `codegen/render.rs` guard-only helpers, and
   `ir/guards.rs`; remove `backend::ir::{value_needs_guards, value_has_materialize}` and all
   `emit_guards` calls from `function/*`, `control.rs`, `program/*`, `cleanup/returns.rs`,
   `array_store.rs`, `array_fill.rs`, `struct_store.rs`. `guards/` modules are removed once their
   move-side helpers move to `PlanView` (AR-06).

## Implementation Details

### Functions and types

- `compiler/front/src/own/lower/checks.rs`: `lower_division_check`, `lower_bounds_check`,
  `lower_float_check`, `lower_check`, `is_constant_in_range`; uses `self.materialized_ty`,
  `self.new_temp`, `self.emit`.
- `compiler/front/src/own/lower/value.rs`: calls `lower_*_check` when lowering `Binary`,
  `Index`, and `Cast` respectively, after sequencing operands and before returning the pure
  operation value. `own/lower/discards.rs` calls checks for discarded expressions.
- `compiler/cbackend/src/codegen/checks.rs`: `emit_check`; `codegen/function/statements.rs`
  dispatches `Statement::Check`.
- Existing `resolved_value_ty`, `constant_guard_integer`, `constant_zero_value` front-end plan
  helpers move or are mirrored in `own/lower/checks.rs` so the backend `expr/constants.rs` no
  longer supplies guard formulas (pure constant evaluation may remain for literals/casts).
- AR-04 ruling: `Instr.span` is the guarded source line; `#line` may repeat for checks and the
  guarded statement, and no generated check is attributed to another source line.

## Error Handling

| Error case | Handling | AR Ref |
|---|---|---|
| Guard condition is not pure | Verifier `nested effect` before emission | AR-04 |
| Check order differs from source evaluation | ST fault/order tests fail; fix lowering, never the test | AR-05/AR-09 |
| Constant edge (zero divisor, `MIN/-1`, NaN, boundary float) | Preserve E11210–E11212 and existing output on every profile | AR-05, requirements AR-18 |
| A skipped path faults | Lower the check in the guarded block only; ST short-circuit/conditional cases | AR-05 |

> **Traceability:** Every rule above references AR-04/AR-05; no backend guard decision remains.

## Testing Requirements

- ST-04–ST-06, ST-13–ST-14 in `07-testing-strategy.md`.
- Extend `evaluation_order_and_temporaries_spec_test.rs` for fault order on host/Amiga profiles;
  `anf_lowering_spec_test.rs` for bounds/division/float cases and #133 discarded index; strict C
  build of `Statement::Check`; `codegen` unit tests for `emit_check` and `IsNaN` rendering.
