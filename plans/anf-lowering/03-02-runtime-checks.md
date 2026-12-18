# Runtime checks as IR statements: A-normal-form lowering (G3)

> **Document**: 03-02-runtime-checks.md
> **Parent**: [Index](00-index.md)
> **References**: AR-04/AR-05/AR-09/AR-12; spec/17 §10/§11; requirements AR-18 and AR-04 ruling
> **CodeOps Artifact Schema**: 1

## Overview

Runtime checks are emitted today by walking values in `codegen/guards*` and deciding guard
formulas at C-writing time; `codegen/calls.rs` separately owns the `slice` E11211 guard, and
`codegen/expr/operators.rs::binary` embeds a constant-zero division trap inside an expression.
G3 records every index bounds check (E11211), slice range check (E11211), integer
division/remainder zero/overflow check (E11210), and float-to-integer range check (E11212) as a
`Statement::Check` at the exact source evaluation point. The backend prints only the concrete
planned condition and never decides whether a guard exists, where it goes, or which formula to use.

## Architecture

### Current architecture

- `codegen/guards/checks.rs` owns `division_guard_condition`, `bounds_guard_condition`,
  `float_guard_condition`, `emit_division_guard`, `emit_bounds_guard`, `emit_float_guard`, and
  `trap_expression`; `guards/emit.rs`, `guards.rs`, `guards/discard.rs`, `guards/move_expr.rs` and
  `guards/storage.rs` walk values and embed guards in expressions/loop headers.
- `codegen/calls.rs` owns `emit_slice_guard`/`slice_guard_condition` and the intrinsic renderer
  (`len`/`rawSlice`/`rawStr`/`slice`/`sizeof`/`offsetof`/volatile); `guards.rs` and
  `guards/emit.rs` also invoke the slice guard; `program/init_materialize.rs` emits it for
  module initializers.
- `codegen/expr/operators.rs::binary` emits `((void)(left), (void)(guarded_right), cl_trap(
  "E11210", ...), 0)` for a constant-zero divisor because spelling `/ 0` fails the strict C build;
  `expr/constants.rs` supplies `constant_zero_value`/`constant_guard_integer` and dead-float-cast
  helpers.
- `ir/guards.rs` exposes `value_needs_guards`/`value_has_materialize`/`guard_unwritten_fills`;
  `backend::ir` re-exports the first two. `codegen/function/statements.rs` emits
  `Statement::Guards`; `codegen/control.rs` and loop-shape emission in `own/loops/*` decide
  header vs body guards and flat `goto` loops when a header has statements or a multi-block test.
- `codegen/function.rs`/`function/calls.rs` special-case `assert`/`panic` intrinsics (03-04) and
  `program/*` emits guards for module initializer expressions.

### Proposed architecture

1. **Shared-graph check descriptors** (`compiler/front/src/ir.rs`,
   `own/lower/value.rs`, `own/lower/conditionals.rs`, `own/lower/checks.rs`):
   - Lowering sequences operands into pure temps in source order and emits
     `Statement::Check { code: CheckCode, operands: CheckOperands }` at the guarded evaluation
     position. `CheckCode` maps `Division -> E11210`, `Bounds -> E11211`, `FloatRange -> E11212`;
     `CheckOperands` covers `Division { dividend, divisor }`, `Bounds { base, index }`,
     `FloatRange { value, target }` and `SliceRange { source, lo, hi }` (code `Bounds`).
   - Every operand is already pure and has been evaluated once in source order.
   - **Placement follows ANF:** checks are emitted in the block/path where the guarded value is
     evaluated. A skipped short-circuit right side or conditional arm gets no check on the
     untaken path; a loop condition's check lives in its condition/test block; a discarded
     expression keeps its checks before the discard (#133); store-target index checks are emitted
     at the target evaluation position; compound-assignment target/index checks run after the
     target/index are evaluated once and before the RHS/store; a `defer` registered before a fault
     never runs (the check abort path has no cleanup ladder).
2. **Concrete-instance check planning** (`compiler/front/src/ir/actions/checks.rs`, called from
   `actions::plan` per `ConcreteBody`):
   - Generic declarations are lowered once into a shared graph; their concrete types exist only in
     `ConcreteBody`/slots. Do not try to choose scalar signedness, widths, float bounds, fixed-array
     extents or zero/omit decisions in the pre-specialization `own/lower` pass.
   - For each `Statement::Check` site, the concrete planner uses `ConcreteBody::slots` and type
     substitution with the formula builders in `own/lower/checks.rs` to produce
     `BodyPlan` `PlannedCheck { code, condition: Option<Value> }`:
     - `Some(condition)` is a pure IR value (`IsNaN`, comparisons, boolean `&&`/`||`, casts,
       concrete `MIN` literal/constant, operand reads/temps).
     - `None` means the concrete instance needs no runtime check (for example float `/`/`%`,
       a safe constant, a bool/non-eligible operation, or a safe zero slice bound).
   - **Bounds**: emit for every fixed-array index (runtime index), view/string index, chained
     index, store target and slice range. Use the existing shape `index < 0 || index >=
     extent/len` for signed indexes (cast to unsigned for comparison) and `index >= extent/len`
     for unsigned indexes; omit only when the concrete front end knows a literal/folded in-range
     fixed-array index (keeping existing behavior). Fixed-array constant out-of-range/negative
     indices are rejected at compile time with E10216, not converted to a runtime E11211 check;
     view/string/slice runtime indices remain checked unless the formula is statically safe.
     Source length/extent is read from the concrete base exactly where the backend read it;
     preserve the C spellings that avoid `-Werror=sign-compare`/`type-limits` (constant zero bound
     and negative constant index shortcuts).
   - **Slice**: `lo > hi || hi > len` (`usize` casts, with the zero-low/zero-high constant
     shortcuts), emitted at the `slice(...)` evaluation position and only on the evaluated path;
     no separate backend slice guard.
   - **Division/remainder**: emit for integer `/` and `%` only (not float): if the divisor is a
     known non-zero constant other than `-1`, no check; if `-1` and signed, check `dividend ==
     MIN`; if boolean divisor, check `divisor == 0`; otherwise check `divisor == 0 || (dividend ==
     MIN && divisor == -1)` for signed values and `divisor == 0` for unsigned. `MIN` and casts
     use the concrete widths as today. A constant-zero divisor (including a C-wrapping constant or
     a float-cast dead placeholder that the concrete/constant pass proves zero) is an always-fault
     case handled in item 3, not by a zero-check omission.
   - **Float conversion**: emit when a float is cast to an integer type and the concrete target is
     a scalar integer: `IsNaN(value) || !(value >= low && value <= high)` with the same per-width
     signed/unsigned bounds as today (`i8/i16/i32/isize/u8/u16/u32/usize`). Omit only for
     non-integer targets/const-proof cases consistent with current behavior; retain the
     float-guard-before-dead-integer-expression precedence (E11212 before E11210).
   - `own/lower/checks.rs` owns the formula/constant classification; backend
     `constant_guard_integer`/`constant_zero_value`/`resolved_value_ty` are not guard decisions and
     their guard-only uses are removed (move unchanged pure constant folding helpers only if still
     needed for literals/arithmetic).
3. **Constant-zero and `MIN / -1` lowering**:
   - Evaluate the dividend then the divisor (including the divisor's own checks) once in source
     order into temps. For a proven constant-zero divisor, emit a `PlannedCheck` with an always-true
     pure condition (or an always-fault `Check` sequence) and do **not** form a division value /
     C `/ 0`: yield a typed pure zero placeholder of the operation's result type for the consuming
     statement (or no value if discarded). Preserve the current fault order: dividend effects,
     then divisor effects/checks (E11212 can win), then the E11210 trap. `MIN / -1` uses the signed
     `dividend == MIN` condition; no C division is emitted with a constant `MIN / -1` that would
     fail the strict build.
   - Remove the inline `cl_trap` comma expression from `codegen/expr/operators.rs::binary` and the
     backend guard-specific constant branches from `codegen/guards/checks.rs` and
     `expr/constants.rs`; keep ordinary pure constant folding for literals/casts only.
4. **Emitter** (`compiler/cbackend/src/codegen/checks.rs`, new; `function/statements.rs` dispatch):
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
   `Statement::Check` is emitted in `function/statements.rs` from its `BodyPlan` `PlannedCheck`
   at its position; `condition: None` emits no statement (no line directive change). Checks have no
   stacked cleanup and no expression embedding. `ValueKind::IsNaN` renders as `cl_isnan(v)` in
   `codegen/expr/operators.rs` (or its expression renderer entry). `Check` operands are traversed
   by the planner/verifier and included in `function/unread.rs` read tracking. `CheckCode` has
   fixed diagnostics/messages: `Division -> ("E11210", "integer division by zero")`, `Bounds ->
   ("E11211", "index out of range")`, `FloatRange -> ("E11212", "float-to-integer conversion out
   of range")`.
5. **Loop and conditional shapes**: check/effect condition blocks are emitted inside structured
   loop forms (`while (1)` test-prefix/body tests, or structured `for`/`do-while` test blocks) by
   extending `own/loops/shape.rs` and `codegen/control.rs`; a `Check`-bearing or multi-block test
   condition does **not** fall back to `BranchShape::Plain` labels/`goto`. No new non-cleanup
   `goto` is introduced (spec/17 §1). Existing structured emission stays where the new IR is a
   plain value/check sequence; flat blocks remain only for shapes the existing emitter already
   handles, and the plan adds tests for structured check/effect loop conditions on host/Amiga.
6. **Module initializers**: module initializer IR bodies (03-01/03-04) use the same `Statement::Check`
   planning/rendering; `program/*` guard emission is removed, with initializer bounds/division/
   float/slice faults covered by new ST cases and existing initializer tests preserved.
7. **Retired surface**: delete guard formulas/traversal from `codegen/guards/{checks,emit,move_expr,
   storage,discard}.rs`, `codegen/guards.rs`, `codegen/render.rs` guard-only helpers (`bounds_condition`,
   `signed_min`), `codegen/calls.rs::emit_slice_guard`/`slice_guard_condition`/`intrinsic` (03-04
   moves view builders to IR), `codegen/function/statements.rs` `Statement::Guards`,
   `codegen/function/unread.rs` Guards arm, and `ir/guards.rs` (`value_needs_guards`,
   `value_has_materialize`, `guard_unwritten_fills`); remove
   `backend::ir::{value_needs_guards, value_has_materialize}` and all `emit_guards` calls from
   `function/*`, `control.rs`, `program/*`, `cleanup/returns.rs`, `array_store.rs`,
   `array_fill.rs`, `struct_store.rs`, `constant_arrays.rs`, `init_literal.rs`, `init_views.rs`,
   `init_pins.rs`, `init_materialize.rs`. Update `ir/actions/temps.rs`, `ir/actions/discards.rs`,
   `ir/verify/sites.rs` and other `ir/guards.rs` consumers (replace with pure checks/plan facts).
   The `guards/` modules are removed once their move-side helpers move to plan facts (AR-06).

## Implementation Details

### Functions and types

- `compiler/front/src/own/lower/checks.rs`: `division_condition`, `bounds_condition`,
  `slice_condition`, `float_range_condition`, `constant_classification`,
  `lower_check_operands` (shared formula builders accepting concrete types/Values); no
  pre-specialization scalar-type decisions.
- `compiler/front/src/own/lower/value.rs`: sequences guarded operands and emits
  `Statement::Check` descriptors when lowering `Binary`, `Index`, `Cast`, and `SliceRange`;
  `own/lower/discards.rs` emits checks for discarded expressions; `own/lower/conditionals.rs` and
  `own/loops/*` keep checks on the evaluated path/block.
- `compiler/front/src/ir/actions/checks.rs`: per-`ConcreteBody` planner producing
  `BodyPlan.checks: BTreeMap<OperandSite, PlannedCheck>`; uses `ConcreteBody::slots`/substitution
  and the formula builders; also used for synthetic module-initializer bodies.
- `compiler/cbackend/src/codegen/checks.rs`: `emit_check`; `codegen/function/statements.rs`
  dispatches `Statement::Check`; `codegen/expr.rs`/`operators.rs` render `IsNaN`.
- `CheckCode` diagnostic/message methods in `ir.rs` or `codegen/checks.rs` (fixed strings above).
- Structured loop emission helpers in `own/loops/shape.rs`/`codegen/control.rs` for check-bearing
  test blocks without `Plain`/`goto`.
- Fault contract per profile for tests: host writes the first stderr line `error E112xx: ...` and
  aborts abnormally; hosted-amiga writes the fault line to stdout after prior output and exits 20;
  freestanding reports the documented channel then exits 1 (or halts on bare m68k). No cleanup/
  defer ladder runs on any profile.

## Error Handling

| Error case | Handling | AR Ref |
|---|---|---|
| Guard operands/condition not pure or check site has no `PlannedCheck` | Verifier `nested effect`/planner error before emission | AR-04/AR-05 |
| Check order differs from source evaluation | ST fault/order tests fail; fix lowering/planning, never the test | AR-05/AR-09 |
| Constant edge (zero divisor, `MIN/-1`, NaN, boundary float, constant out-of-range fixed index) | Preserve E11210–E11212 and existing outputs on every profile; E10216 for compile-time fixed index; typed zero placeholder for always-fault constant zeros | AR-05, requirements AR-18 |
| Slice range fault or lazy path | Lower `SliceRange` check in the guarded block only; ST short-circuit/conditional/slice cases | AR-05 |
| Loop condition check forces a non-cleanup `goto` | Structured loop emission/tests fail; extend structured form, never relax spec §1 | AR-05/AR-09 |
| Module initializer check omitted | Initializer ST fault/release tests fail; planner emits `Check` in the initializer IR body | AR-05/AR-18 |

> **Traceability:** Every rule above references AR-04/AR-05; no backend guard decision remains.

## Testing Requirements

- ST-03–ST-06, ST-11, ST-14, ST-15 in `07-testing-strategy.md`.
- Extend `evaluation_order_and_temporaries_spec_test.rs` for fault order on host/Amiga profiles
  using the existing `Expect::Fault` helpers (per-profile stderr/stdout/exit contract);
  `anf_lowering_spec_test.rs` for bounds/division/float/slice cases, generic instances at
  i32/u32/i8/f64/bool, #133 discarded index, constant-zero/MIN-1 strict C, module-initializer
  faults, lazy paths and multi-line `#line`; `module_initializer_integrity_spec_test.rs` and
  `initializer_actions_spec_test.rs` remain green; #110's expectations were updated under the owner ruling of 2026-12-18.
- `anf_lowering_impl_test.rs`/`codegen_internals_impl_test.rs`: `Statement::Check`/`PlannedCheck`/
  `IsNaN` rendering, no embedded guard expression, typed zero placeholder, structured loop forms
  (`while (1)`/test blocks, no new `goto`), and source scan for removed guard helpers.
