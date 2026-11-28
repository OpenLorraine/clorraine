# Value-position updates: Evaluation Order and Temporaries

> **Document**: 03-01-updates.md
> **Parent**: [Index](00-index.md)

## Overview

A `++`/`--` used as a value must wrap like every other integer operator (spec/04 §5 "Every
operator is defined", spec/17 §14), on the host and vbcc legs that build without `-fwrapv`. A
statement update through a dereference must update the place (AR-7a). Behaviour: ST-1..ST-7.

## Architecture

### Current Architecture
02 §Increments: value updates render as raw C operators; statement updates use the unsigned
compound store except the place-less arm, which emits nothing.

### Proposed Changes

**Value-position integer updates (AR-10).** When the ownership pass lowers
`ExprKind::Unary { op: ++|-- }` in a value position and the operand's type is an integer scalar,
it produces `ValueKind::Materialize { temp, value: Unary { op, operand: place } , .. }` with a new
statement temporary of the operand's type, instead of a bare `ValueKind::Unary`. The three fill
sites render an update fill specially (in `codegen/updates.rs`, called from them):

| Fill site | Postfix (`P++`, `P--`) | Prefix (`++P`, `--P`) |
|---|---|---|
| eager `emit_guards` fill (`codegen/guards.rs:117-327`) | `t = P;` then `P = (T)((uN)t ± (uN)1);` | `t = (T)((uN)P ± (uN)1);` then `P = t;` |
| guarded comma form (`guard_expressions`, `guarded_value`) | `(t = P, P = (T)((uN)t ± (uN)1), t)` | `(t = (T)((uN)P ± (uN)1), P = t, t)` |
| loop-condition prefill | as the eager fill, inside the loop head | as the eager fill |

`uN` is `unsigned int` for types narrower than 32 bits and the same-width unsigned type
otherwise, computed by the existing `unsigned_scalar` / `unsigned_c` helpers
(`compiler/src/codegen/render.rs:54-67`) exactly as `binary()` does (`codegen/expr.rs:1066-1100`).
The value read by the consumer is `t`. `P` is read once and written once, so a volatile place keeps
one read and one write. Floats keep `ValueKind::Unary` and the C operator (AR-10).

**Place evaluated once (AR-10).** Before building the `Materialize`, the operand's location is
pinned with the existing helpers: a run-time index through `pin_operand_location`
(`own/lower.rs:3322-3353`), a dereferenced pointer value through `pin_deref_projection`
(`own/lower.rs:6804`). In a guarded or loop context the location pin is itself a deferred fill
(AR-15). The rendered `P` then contains no call, update, or guard.

**Statement update through a dereference (AR-7a).** The place-less arm of `check_update`
(`own/expr.rs:4666-4674`) lowers `(*e)++;` like `*e += 1;` already is: pin the pointer, then emit
the compound store through the dereference with the unsigned form (`emit_compound_store`,
`own/expr.rs:4611-4676`). `(*e)--`, prefix forms, and a member of a dereference
(`(*p).x++`) take the same path.

**Interaction with the order rule.** The update is an E operand for 03-02; its pins are emitted at
the update's own position like any other pin.

## Implementation Details

### New Functions/Methods

```rust
// compiler/src/codegen/updates.rs
/// The C statements that perform a materialized integer update and leave its result in `temp`.
fn update_fill_statements(&self, temp: &str, op: UnaryOp, place_c: &str, scalar: Scalar) -> Vec<String>;
/// The same update as one comma expression whose value is the result.
fn update_fill_expression(&self, temp: &str, op: UnaryOp, place_c: &str, scalar: Scalar) -> String;
```

The lowering change lives where `ExprKind::Unary` is lowered (`own/lower.rs:295-298`); a helper
`materialize_value_update` may sit in `own/sequencing.rs` if it is shared with the initializer
walk (03-04).

### Integration Points
- `ValueKind::Materialize` consumers already skip re-evaluation and read the temp
  (`compiler/src/ir.rs:295-345`).
- The existing update pins (`contains_update` triggers) keep their behaviour; the value they pin
  is now the materialized update (02 §Test pins: impl pins that show `(i)++` change).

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
- Spec: ST-1..ST-7 (07).
- Impl: emitted-C shape per fill site and per width; a volatile overlay field read once and
  written once; no raw `++(`/`)++` on an integer in the corpus and examples; the updated pins.
