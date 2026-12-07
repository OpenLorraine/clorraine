# Instance Parity: Front-End Diagnostics

> **Document**: 03-03-instance-parity.md
> **Parent**: [Index](00-index.md)

## Overview

Phase 5: the ordering on a member read at a float member (R10), generic pointer arithmetic outside
`unsafe` (R11), and generic compound stores (R12). Changes are in `sema/mod.rs`, `sema/ops.rs`, and
the diagnostic functions of `own/instance_check.rs` (AR-5).

## Architecture

### Current Architecture

See [02-current-state.md](02-current-state.md) §What Exists (operators, instance audit).

### Proposed Changes

#### §1 Ordering on a member read (R10)

The G0 #217 member rule already judges `c.v + 1` (`c: U`) at a float member. Apply the same rule to
the orderings `< <= > >=` with a member read of a type-parameter value beside an integer literal:
`E10200 cannot convert 'f64' to 'i32' implicitly` (with the member's float type) at the member read
when the literal fits its default; the sole existing `E10202` when it does not (AR-14). A literal
beside a bare `T` value or a member typed `T` (`c: C<T>`) keeps the v1.4.1 rule and stays accepted
(AR-14). `==` and `!=` are unchanged.

#### §2 Record fields (R11, R12)

`OpaqueArithmetic` (`sema/mod.rs:690-702`) gains two fields, set at its one construction site
(`sema/ops.rs:417`) (AR-15, AR-16):

- `in_unsafe: bool` — whether the operation sits inside `unsafe` (sema's unsafe depth; a lambda
  body inherits its enclosing block's).
- `compound: bool` — whether the record comes from a compound assignment (the target is already
  the left operand; the store is judged at the value's span).

#### §3 Pointer arithmetic outside `unsafe` (R11)

In `check_opaque_arithmetic`, at an instance where the concrete pointer-arithmetic rule applies —
`raw ± integer` or `integer + raw` — and `in_unsafe` is false, report `E10602 pointer arithmetic
requires 'unsafe'` at the twin's span, once per site (AR-15, AR-31). `raw − raw` keeps its existing
`E10222` (AR-31).

#### §4 Compound stores (R12)

For a `compound` record whose operation was accepted at the instance, compute the operation's
result type with the rules the plain form `z = z op n` gets (the v1.4.1 literal rule included, so
`z += 1` at `i8` or `f64` stays accepted), then judge the store into the target's instance type with
the concrete conversion rule: `E10200 cannot convert '{from}' to '{to}' implicitly` at the value's
span (AR-16). Every place target whose type is or contains a type parameter is covered: a name, a
member (`d.v` on `C<T>`), an element (`z[0]` on `T[2]`) (AR-32). Skip an instance where the
operation itself was rejected (AR-16).

## Implementation Details

### New Types/Interfaces

Two `bool` fields on `OpaqueArithmetic` (§2).

### New Functions/Methods

At most one store check in `own/instance_check.rs`; it reuses the concrete conversion rule in
`sema/ops.rs`.

### Integration Points

`sema/mod.rs`, `sema/ops.rs` (record construction, unsafe depth), `own/instance_check.rs`
(`check_opaque_arithmetic`, the member-ordering branch in `check_deferred_conversions`).

## Code Examples

```clo
struct W<T> { v: T; }
func lt<U>(c: U): bool { return c.v < 1; }   // lt(W<f64>{…}): E10200 at c.v
func f<T>(x: T): bool { return (x + 1) == x; } // f(p) with p: raw i32: E10602 at x + 1
func g<T>(x: T, n: i32): T { let z = x; z += n; return z; } // g(i8, …): E10200 at n
```

## Error Handling

| Situation | Behavior | AR |
|-----------|----------|----|
| Member ordering at a float member, literal fits | `E10200` at the member read | AR-14 |
| Same, literal does not fit `i32` | Sole existing `E10202` | AR-14 |
| `raw ± integer` / `integer + raw` outside `unsafe` | `E10602` once per site | AR-15, AR-31 |
| Compound store does not convert | `E10200` at the value | AR-16 |
| Compound operation rejected | Store not judged | AR-16 |

> **Traceability:** every choice above cites its AR entry.

## Testing Requirements

ST-46–ST-56 in [07-testing-strategy.md](07-testing-strategy.md); module-local tests for the record
fields.
