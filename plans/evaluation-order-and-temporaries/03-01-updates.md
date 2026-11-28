# Value-position updates: Evaluation Order and Temporaries

> **Document**: 03-01-updates.md
> **Parent**: [Index](00-index.md)

## Overview

A `++`/`--` used as a value must wrap like every other integer operator (spec/04 §5 "Every
operator is defined", spec/17 §14), on the host and vbcc legs that build without `-fwrapv`. A
statement update through a dereference must update the place (AR-7a). Behaviour: ST-1..ST-7 and
ST-51.

## Architecture

### Current Architecture
02 §Increments: value updates render as raw C operators; statement updates use the unsigned
compound store except the place-less arm, which emits nothing.

### Proposed Changes

**Value-position integer updates (AR-10).** When the ownership pass lowers
`ExprKind::Unary { op: ++|-- }` in a value position and the operand's type is an integer scalar,
the update is always pinned into a fresh statement temporary `t` of the operand's type, so it never
reaches the C output as a bare `ValueKind::Unary`. The pin form follows the context, exactly as
`pin_update_value` (`own/lower.rs:2775-2818`) already chooses it:

- **Eager context** (`return ++y;`, `let a = y++;`, a call argument): a
  `Statement::Assign { target: t, value: Unary { op, operand: place } }` emitted at the update's
  own position, with or without a sibling trigger. Because it is an eager statement, the later
  operands' pins run after it, as today (`gi = 1; three(gi++, readG(), 0)` stays `300`, ST-51). A
  `Materialize` would not do here: `pin_update_value` returns a `Materialize` unchanged
  (`:2799`), and its eager fill runs in the consuming statement's guard pass, after the
  statement's other pins.
- **Guarded or loop-condition context** (`c && i++ > 0`, a `?:` arm, a loop condition): the
  `ValueKind::Materialize { temp: t, value: Unary { op, operand: place }, .. }` that
  `pin_update_value` already returns there (`:2776-2786`).

The emitter renders an update into `t` specially (in `codegen/updates.rs`, called from each site):

| Site | Postfix (`P++`, `P--`) | Prefix (`++P`, `--P`) |
|---|---|---|
| eager `Statement::Assign` whose value is an update | `t = P;` then `P = (T)((uN)t ± (uN)1);` | `t = (T)((uN)P ± (uN)1);` then `P = t;` |
| guarded comma form (`guard_expressions`, `guarded_value`) | `(t = P, P = (T)((uN)t ± (uN)1), t)` | `(t = (T)((uN)P ± (uN)1), P = t, t)` |
| loop-condition prefill (`prefill_loop_condition_materializations`, `codegen/guards.rs:538`) | the eager statements, inside the loop head before the test | the eager statements |

The temporary is always a fresh one: the target of the enclosing assignment cannot serve as `t`
(`y = y++` would then read the stored value back).

`uN` is `unsigned int` for types narrower than 32 bits and the same-width unsigned type
otherwise, computed by the existing `unsigned_scalar` / `unsigned_c` helpers
(`compiler/src/codegen/render.rs:54-67`) exactly as `binary()` does (`codegen/expr.rs:1066-1100`).
The value read by the consumer is `t`. `P` is read once and written once, so a volatile place keeps
one read and one write. Floats keep `ValueKind::Unary` and the C operator (AR-10).

**Place evaluated once (AR-10).** Before building the pin (the eager `Statement::Assign` or the
guarded or loop `Materialize`), the operand's location is
pinned with the existing helpers: a run-time index through `pin_operand_location`
(`own/lower.rs:3322-3353`), a dereferenced pointer value through `pin_deref_projection`
(`own/lower.rs:5010`, a private `fn(value, defer: bool)`; its wrapper
`materialize_owning_deref_at`, `:4995-5000`, passes a non-owning read through untouched, so the
scalar pointee case calls it directly and it becomes `pub(super)` for `own/expr.rs`). In a guarded
or loop context the location pin is itself a deferred fill (AR-15). The rendered `P` then contains
no call, update, or guard.

**Statement update through a dereference (AR-7a).** The place-less arm of `check_update`
(`own/expr.rs:4611`, arm at `:4666-4674`) lowers `(*e)++;` like `*e += 1;` already is: pin the
pointer, then emit the compound store through the dereference with the unsigned form
(`emit_compound_store`, `own/expr.rs:4813`). `(*e)--`, prefix forms, and a member of a dereference
(`(*p).x++`) take the same path. The place-less arm today also drops the operand's effects
(`unsafe { (*pick(q))++; }` never calls `pick`); the pinned pointer evaluates them once.

**Interaction with the order rule.** The update is an E operand for 03-02; its pins are emitted at
the update's own position like any other pin, so Phase 1 needs none of Phase 2's settling
mechanism.

## Implementation Details

### New Functions/Methods

```rust
// compiler/src/codegen/updates.rs
/// The C statements that perform a materialized integer update and leave its result in `temp`.
fn update_fill_statements(&self, temp: &str, op: UnaryOp, place_c: &str, scalar: ScalarType) -> Vec<String>;
/// The same update as one comma expression whose value is the result.
fn update_fill_expression(&self, temp: &str, op: UnaryOp, place_c: &str, scalar: ScalarType) -> String;
```

The lowering change lives where `ExprKind::Unary` is lowered (`own/lower.rs:295-298`) and in
`pin_update_value`. The initializer walk lowers through codegen's `lower_global`
(`codegen/program.rs:3794`), not `own/`, so it does not share an `own/` lowering helper; it shares
only the `codegen/updates.rs` renderers (03-04).

### Integration Points
- `ValueKind::Materialize` consumers already skip re-evaluation and read the temp
  (`compiler/src/ir.rs:295-345`).
- The existing update pins (`contains_update` triggers) keep their position; their stored value
  is now rendered in the unsigned form (02 §Test pins: impl pins that show `(i)++` change).

## Code Examples

```c
/* let old: i32 = y++;   (i32 y at INT_MAX) */
__cl_tmp0 = y;
y = (i32)((u32)__cl_tmp0 + (u32)1);
old = __cl_tmp0;
/* c && i++ > 0   (guarded) */
(c && ((__cl_tmp1 = i, i = (i32)((u32)__cl_tmp1 + (u32)1), __cl_tmp1) > 0))
/* let z: i32 = unsafe (*p())++; */
__cl_tmp2 = cl_Probe_Main_p();
__cl_tmp3 = *(__cl_tmp2);
*(__cl_tmp2) = (i32)((u32)__cl_tmp3 + (u32)1);
z = __cl_tmp3;
```

The C above is illustrative; the exact text is whatever the existing fill renderers produce.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| Update of a float place | C operator kept; defined in C | AR-10 |
| Update whose pointer is a call | pointer pinned once | AR-10 |
| Statement update through a null pointer | unchanged: the existing deref behaviour (no new check) | AR-7 |
| A fill site that cannot express the form | stop the task (reopen AR-10) | AR-10 |

> **Traceability:** every decision above cites AR-7, AR-10, AR-15.

## Testing Requirements
- Spec: ST-1..ST-7 and ST-51 (07).
- Impl: emitted-C shape per site and per width; a volatile overlay field read once and written
  once; no raw `++(`/`)++` on an integer in the corpus and examples; the updated pins.
