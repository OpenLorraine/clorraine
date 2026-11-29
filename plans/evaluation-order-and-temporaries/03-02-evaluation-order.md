# Evaluation order: Evaluation Order and Temporaries

> **Document**: 03-02-evaluation-order.md
> **Parent**: [Index](00-index.md)

## Overview

Every ordered construct of spec/04 §3 must evaluate its operands in source order in the emitted C
(AR-6). The design classifies operands once, pins only where a later operand conflicts with an
earlier one (AR-9), uses the pin form that matches the context (AR-15), and evaluates an
assignment's right side before the old value is released (AR-4). Behaviour: ST-8..ST-25, ST-46,
ST-49, and ST-50.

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
| **S** stable | a literal; a folded constant; a by-value read of a scalar (integer, float, `bool`, enum) local or parameter that is never the operand of `&` anywhere in the function and that no operand of the same construct updates, assigns, moves, lends writably, or captures; a pure, non-trapping operator or cast whose parts are all S |
| **R** read | every other operand: globals, views, raw dereferences, lent-parameter projections, values of a generic type, and every member or element read of an aggregate (a struct, a fixed array, a fixed-array parameter, which C receives as a pointer) |

An operand containing an E anywhere is E; otherwise one containing a T is T; otherwise it is S only
if every part is S, else R. T never counts as S. Restricting S to scalars keeps the address check
to one form: a scalar is reachable through a pointer only by `&x`, while an aggregate's storage is
also reached by `&s.a`, `&xs[0]`, a `raw` cast of the array, or a fixed-array parameter (ST-49).

The classifier is a `FunctionChecker` method, because the table needs sema facts: a call whose
callee is a type name is a cast, recognised through `sema.type_casts` (`own/lower.rs:20-28,
186-190`), and is T for a float-to-integer conversion and otherwise the class of its operand (the
existing type-free predicates count every `ExprKind::Call` as an effect, `own/call.rs:1477-1481`);
writable lends are judged by the callee's declared parameter modes; duplicability, `volatile`
fields, and generic types come from sema as well.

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
| Loop condition that emits loop-head statements anyway (runtime AR-32) | a head statement at the operand's own position; the flat loop reruns its head before every test |
| Guarded pure scalar read (runtime AR-32) | a forced deferred fill (`materialize_forced`) |

A bare deferred `Materialize` that reaches an eager context (`own/lower.rs:405-412`,
`own/call.rs:715-731`, `materialize_guard_operand`) and is pinned is **settled at its own
position**: the emitter fills it there through its existing prefill path (the
`prefilled_materializations` set, `compiler/src/codegen.rs:254`, read by
`is_prefilled_materialization`, `codegen/guards.rs:519`, and filled by
`prefill_loop_condition_materializations`, `:538`) instead of in the consuming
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
a non-S `cond` is pinned (into a `bool` statement temporary) before an E `msg` is evaluated. Today
the emitter's assert rendering (`codegen/function.rs:1336-1344`) renders only `args[0]`, so a
message that is not a template is never evaluated (`assert(true, msgOf())` never calls `msgOf`).
The rendering therefore changes too: after the condition it evaluates `msg` on every path — its
guards, the value itself (discarded), and the release of an owned `String` it creates — then
tests the condition (the pinned value when one exists) and traps with `E11213`. A message whose
own evaluation faults now faults although the condition holds (`assert(z == 0, $"bad {10 / z}")`
with `z == 0` faults with `E11210`, ST-46(d)); that follows from AR-27's ruling that the message
is always evaluated. _(Execution note: the ownership pass evaluates the message through the
existing discarded-expression lowering — guards, effects, the release of an owned result — after
the pinned condition and before the `assert` statement, so the emitter's rendering of the
condition test stays as it is.)_

#### Assignment order (AR-4)

_(As amended at execution by runtime AR-33.)_ `emit_assign` (`codegen/function.rs`) evaluates the
right side before it releases the target's old value whenever the right side can reach the old
value — it reads a place or temporary whose type can hold a view, a pointer, or a handle, or the
destination is not a local: the value is stored into a `__cl_new` scratch local, the old value is
released, then the scratch value is stored. A right side that cannot reach the old value (a call
over constants, `f = OpenFile();`) keeps today's release-first order, which spec/03 O3 states and
`codegen_run_spec_test.rs:488-515` pins. The existing `__cl_save` path (right side names the
target) stays. `stage_spec_test.rs:2602-2623` (`b = Box<String> { value: b.value };`) must stay
free of `__cl_save`. The ownership pass records no old-value release before the right side's
reads, so it needs no change.

_(Narrowed after the Phase 2 review, runtime AR-33 amendment and AR-35 (11), (12).)_ A read counts
only when its type can hold a view or a pointer (owned handles, boxes of such types, function
pointers, and `static str` do not), and a string or array view counts only when the destination's
type can be viewed (`String`, `Buffer`, fixed arrays, boxes, and aggregates holding them). Every
destination but a global is reachable only through what the value reads, except that a parameter
or captured destination also waits for a right side that reads a parameter, capture, or temporary
whose type could carry or reach the old value (the caller may have lent the old value alongside).
A struct-literal store that is not stable builds into a `__cl_lit_N` scratch local the same way.

## Implementation Details

### New Types/Interfaces

```rust
// compiler/src/own/sequencing.rs
/// How an operand constrains the order of its siblings.
pub(crate) enum OperandClass { Effect, Trap, Stable, Read }
/// The class of one operand expression within its construct (a `FunctionChecker` method).
fn classify(&self, expr: &Expr, siblings: &ConstructWrites, function: &FunctionFacts) -> OperandClass;
/// Which operands of a construct must be pinned, by position.
pub(crate) fn pin_positions(classes: &[OperandClass]) -> Vec<bool>;
```

`ConstructWrites` holds the locals the construct's operands update, assign, move, lend writably,
or capture; `FunctionFacts` holds the scalar locals that are the operand of `&` anywhere in the
function (one walk per function). `OperandClass` and `pin_positions` are re-exported from
`compiler/src/own.rs` for the initializer walk (03-04); the module itself stays private like the
other `own/` submodules (`own.rs:43-54`). Names are final at execution if the code suggests better
ones (AR-14).

### Integration Points
- Each construct's lowering calls `pin_positions` and then its existing per-operand pin helper.
- The initializer walk (03-04) calls its own `classify_value` and the re-exported
  `pin_positions`.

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
- Spec: ST-8..ST-25, ST-46, ST-49, and ST-50 (07) on every leg of 07 §Legs.
- Impl: the emitted order for shapes GCC orders by luck (struct compound literals, binary
  operands, volatile reads, intrinsic arguments, the callee before its arguments, the dot
  receiver); the classifier table per class and construct; the hot-loop bodies of
  `benchmarks/sieve` and `benchmarks/local-table` contain no pin or temporary that the `a995cd87`
  compiler's emission of the same loop lacks (the sieve already pins `__cl_tmp0 = j;` for
  `flags[j] = 0` today); the updated pins.
