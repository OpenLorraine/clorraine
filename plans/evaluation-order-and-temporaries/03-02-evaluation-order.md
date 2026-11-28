# Evaluation order: Evaluation Order and Temporaries

> **Document**: 03-02-evaluation-order.md
> **Parent**: [Index](00-index.md)

## Overview

Every ordered construct of spec/04 §3 must evaluate its operands in source order in the emitted C
(AR-6). The design classifies operands once, pins only where a later operand conflicts with an
earlier one (AR-9), uses the pin form that matches the context (AR-15), and evaluates an
assignment's right side before the old value is released (AR-4). Behaviour: ST-8..ST-25 and
ST-46.

## Architecture

### Current Architecture
02 §Operand order: pins fire only on `++`/`--` or a statement-fill position; guards and deferred
fills run before the consuming statement; several constructs never pin.

### Proposed Changes

#### Operand classes (AR-9)

`own/sequencing.rs` classifies each operand from the AST, before any operand of the construct is
lowered:

| Class | Members |
|---|---|
| **E** effect | a call or closure call; an intrinsic call other than `sizeof`, `offsetof`, `len`, and `embed` (spec/04 §11: `panic`, `assert`, `readVolatile*`, `writeVolatile*` are E; `len(x)` takes the class of `x`); `++`/`--`; an assignment; a template; a read or write of a `volatile` field or `volatile` module `let`; a `take` of a non-duplicable place; a writable lend (`borrow`, judged by the callee's declared mode, since call-site markers are optional) of a non-duplicable place; a lambda with a `borrow` capture |
| **T** trap | a run-time index (E11211); `/` or `%` unless the divisor is a constant other than `0` and, for a signed type, `-1` (E11210); a float-to-integer conversion (E11212) |
| **S** stable | a literal; a folded constant; a by-value read of a duplicable local or parameter that is never address-taken (`&x`) anywhere in the function and that no operand of the same construct updates, assigns, moves, lends writably, or captures; a pure, non-trapping operator, member, or cast whose parts are all S |
| **R** read | every other operand: globals, views, raw dereferences, lent-parameter projections, values of a generic type |

An operand containing an E anywhere is E; otherwise one containing a T is T; otherwise it is S only
if every part is S, else R. T never counts as S.

#### Pin rule (AR-9)

For operands `o0 … on` of a construct, operand `oi` (with `i < n`) is pinned when some later
`oj` satisfies **(`oi` is E and `oj` is not S) or (`oi` is not S and `oj` is E)**. The last operand
is never pinned. The existing triggers stay: `contains_update`, statement-fill positions, and hook
callbacks (`own/call.rs:409-450`), so no shape that is ordered today loses its pin.

A **value operand** pins its value. A **place operand** — a lend, a `take`, an index or member
base, an assignment or compound-assignment target — pins only its location (indices, pointer
values) with `pin_operand_location` / `pin_deref_projection`, never a copy of the place.

#### Constructs

| Construct | Operands in order |
|---|---|
| Call (`own/call.rs`) | callee value (indirect or callable field), dot receiver, arguments |
| Closure call (`own/lower.rs:195-212`) | callable, arguments |
| Intrinsic call (`own/lower.rs:665-758`) | arguments |
| Binary, non-short-circuit (`own/lower.rs:299-353`) | left, right (`&&`/`||` already sequence their own operands) |
| Index read (`own/lower.rs:149-180`) | base, index |
| Struct literal (`own/lower.rs:416-558`) | fields in source order (the names are order-independent) |
| Array literal (`own/lower.rs:559-663`) | elements in source order |
| Assignment (`own/statements.rs:568-583`, `own/expr.rs`) | target location, right side |
| Compound assignment (`own/expr.rs:4785-4847`) | target location, old-value read, right side |
| Module initializers | the same rule, applied by the initializer walk (03-04) |

Generic bodies and their instances use the same rule; a value of a generic type is R.

#### Pin form per context (AR-15)

| Context | Pin form |
|---|---|
| Eager (statement level) | a statement at the operand's own position (`pin_update_value` style `Statement::Assign`; `Adopt` for an adopted copy; `materialize_owned_argument` for an owned value) |
| `&&`/`||` right operand, `?:` arm | a deferred `Materialize`, filled in tree order by the guarded comma form |
| Loop condition (`while`, `do`, `for` middle) | a deferred fill re-run on every evaluation (`materialize_loop_condition_operand`) |

A bare deferred `Materialize` that reaches an eager context (`own/lower.rs:405-412`,
`own/call.rs:715-731`, `materialize_guard_operand`) and is pinned is **settled at its own
position**: the emitter fills it there through its existing fill path
(`prefilled_materializations`, `codegen/guards.rs:519-591`) instead of in the consuming
statement's guard pass, so a later operand's pin cannot run first. Owned operands are bound at
their own position instead of in the call's later mode pass (`own/call.rs:704-710`); a pinned
value that the consumer adopts is not released by the statement drain.

#### Runtime checks

A T operand's check runs at the operand's position: when a T operand is pinned, its guard is
emitted with the pin; when an earlier E operand is pinned before it, the T operand's guard (still
emitted in the consuming statement's guard pass) runs after that pin. An index read whose index or
base is not S and whose later operand is E pins the index first, so the check and the read use
the same value (`pair(xs[gi], bumpi())`).

#### `assert` (AR-27)

`assert(cond, msg)` is an intrinsic call with two operands, `cond` then `msg`, under the same rule:
a non-S `cond` is pinned (into a `bool` statement temporary) before an E `msg` is evaluated; `msg`
is evaluated on every path, then the guard tests the pinned condition and traps with `E11213`. The
emitter's assert rendering (`codegen/function.rs:1336-1344`) tests the pinned value instead of
re-reading the condition.

#### Assignment order (AR-4)

`emit_assign` (`codegen/function.rs:1777-1931`) evaluates the right side before it releases the
target's old value whenever the right side is not S: the value is stored into a temporary, the old
value is released, then the temporary is stored. The existing `__cl_save` path (right side names
the target) stays; `stage_spec_test.rs:2621`'s save-free shape stays save-free because its right
side is S. The ownership pass records the same order, so liveness sees the release after the right
side's reads.

## Implementation Details

### New Types/Interfaces

```rust
// compiler/src/own/sequencing.rs
/// How an operand constrains the order of its siblings.
pub(crate) enum OperandClass { Effect, Trap, Stable, Read }
/// The class of one operand expression within its construct.
pub(crate) fn classify(expr: &Expr, siblings: &ConstructWrites, function: &FunctionFacts) -> OperandClass;
/// Which operands of a construct must be pinned, by position.
pub(crate) fn pin_positions(classes: &[OperandClass]) -> Vec<bool>;
```

`ConstructWrites` holds the locals the construct's operands update, assign, move, lend writably,
or capture; `FunctionFacts` holds the function's address-taken locals (one walk per function).
Names are final at execution if the code suggests better ones (AR-14).

### Integration Points
- Each construct's lowering calls `pin_positions` and then its existing per-operand pin helper.
- The initializer walk (03-04) calls `classify` and `pin_positions` with its own facts.

## Code Examples

```c
/* pair(next(), next()) */
__cl_tmp0 = cl_Probe_Main_next();
cl_Probe_Main_pair(__cl_tmp0, cl_Probe_Main_next());
/* counter + next()  (counter is a global: R before E) */
__cl_tmp1 = cl_Probe_Main_counter;
(i32)((u32)__cl_tmp1 + (u32)cl_Probe_Main_next());
/* flags[i] == 1   (T then S: nothing pinned) */
```

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| An operand whose class cannot be decided | classified R (conservative) | AR-9 |
| A place operand | location pinned, never copied | AR-9 |
| A trap in a pinned operand | the guard runs with the pin, at the operand's position | AR-6, AR-9 |
| A pin inside a guarded or loop context | deferred fill, never an eager statement | AR-15 |
| A spec test that would change | stop the task and ask the user | AR-21 |

> **Traceability:** AR-4, AR-6, AR-9, AR-14, AR-15, AR-21, AR-27.

## Testing Requirements
- Spec: ST-8..ST-25 and ST-46 (07), on host debug and release, sanitizers, hosted-amiga, hosted-amiga-13, and
  vbcc build-only.
- Impl: the emitted order for shapes GCC orders by luck (struct compound literals, binary
  operands, volatile reads, intrinsic arguments); the classifier table per class; no pin in the
  benchmark hot loops (`flags[i] == 1`, `total * 31 + u32(table[i])`); the updated pins.
