# Constants and Sizes: Front-End Diagnostics

> **Document**: 03-02-constants-and-sizes.md
> **Parent**: [Index](00-index.md)

## Overview

Phases 3 and 4: `sizeof`/`offsetof`/`len` operands in extents (R6), the false `E10205` on a
const-extent generic field (R7), bounded-stack folding through intrinsics and enum members (R8),
and `E11202` for too-large types that are never written (R9). Changes are in `consts/`, `types/`,
`sema/items.rs`, and the diagnostic functions of `own/instance_check.rs` (AR-5).

## Architecture

### Current Architecture

See [02-current-state.md](02-current-state.md) §What Exists (constants, sizes, instance audit).

### Proposed Changes

#### §1 Intrinsic operands in extents (R6)

- `resolve_const_type` (`consts/mod.rs:421-427`) resolves the operand with the enclosing
  declaration's type parameters in scope (not `&[]`), so a parameter name never resolves to a
  same-named struct (AR-11).
- Inner extents fold strictly: an inner extent that does not fold reports `E10224` at that
  extent (`G` in `sizeof(u8[G])`) instead of becoming an omitted (slice) extent (AR-11).
- A `sizeof`/`offsetof`/`len` whose measured value depends on a type parameter reports `E10224`
  at the intrinsic. A measure that mentions the parameter but does not depend on it is folded as
  today: `raw T`, `T[]`, `func(T): T` have fixed sizes (AR-34).
- `len` of a fixed module `let` (`len(G)` with `let G: u8[4]`) stays constant (AR-11).

#### §2 Const extent in a generic field (R7)

`check_view_fields` (`own/instance_check.rs:1467-1497`) judges the field type the type table
already resolved with folded extents (`types/table/sizes.rs:494-507`), substituted per instance,
instead of re-resolving the declaration with literal-only folding (AR-12). If the accepted
program's C does not build under the strict flags, stop and escalate (AR-5).

#### §3 Bounded-stack folding (R8)

`classified_references` (`consts/deps.rs:198-234`) gains two shapes (AR-13):

- **`sizeof`/`offsetof`**: the constants named in the extents written in the operand type, at any
  depth. A struct the operand names adds no edge: the type table measures its layout, and a field
  edge can close a false cycle (runtime AR-44, which replaced the struct-field walk).
- **Enum members**: for `E.m`, the constants named by the explicit values of `m` and every member
  declared before it — the same prefix `fold_enum_members(…, stop_at)` folds (`consts/mod.rs:606-608`).
  Walking later members would create false cycles (`enum E { a = 1, b, c = K }` with
  `const K = u8(E.b) + 10` is valid).

- **`len`**: classified as a leaf with no edges. It folds no constant recursively: it reads a
  literal's length or a module array's resolved extent. Classifying it lets an initializer such as
  `C_{k-1} + len(G)` order its other names instead of recursing through them.

The conditional is not a constant form and there is no parentheses node, so neither is classified.
Enum→enum chains and the time cost are out of scope (AR-24).

#### §4 Too-large types that are never written (R9)

- **Concrete literals** (`sema/items.rs`, beside `check_written_size`): an array or struct literal
  whose own type is too large on its own reports `E11202 type '{type}' is too large for profile
  '{profile}' ({size} bytes)` at the literal, wherever it appears — a binding initializer, an
  argument, each `?:` arm, an index base, `len([a, a])`. A nested literal reports at the innermost
  too-large literal only; the existing "too large on its own" rule gives one report per cause
  (AR-10, AR-36).
- **Generic bodies** (a sema site record judged in `own/instance_check.rs`): while checking a
  generic body, sema records each array or struct literal and each annotated local type
  (`let w: W2<T>;`) whose type mentions a type parameter: the function, the site's span, and the
  type. It follows the existing `opaque_*` records on `SemaOutput`. For each instance the audit
  substitutes the type, measures it, and reports `E11202` once at that site, naming the instance
  type (`W2<u8[1073741824]>`), at the first offending instance (one report per site). Skip it
  when the too-large type comes from a type argument that is itself too large on its own
  (reported where it was written or built) (AR-10, AR-36). The lowered-IR walk of
  `check_fill_instances` is not reused: IR values and locals carry no span, so it can report only
  at the enclosing statement and cannot see an annotated local type.
- No instance-to-call link is added; `ir/` and `own/generics.rs` stay unchanged (AR-10).

## Implementation Details

### New Types/Interfaces

None.

### New Functions/Methods

Small walker helpers in `consts/deps.rs` for the two new shapes and the `len` leaf; one
literal-size check in `sema/items.rs`; one generic-body size-site record on `SemaOutput`
(`sema/mod.rs`), filled where sema checks literals and annotated locals; one per-instance size
check in `own/instance_check.rs`. Reuse the existing size measure (`types/table.rs` memoized
struct measures) and report guards.

### Integration Points

`consts/mod.rs`, `consts/deps.rs`, `types/table.rs` (only if `resolve_const_type` needs the
parameter list threaded), `sema/items.rs`, `sema/mod.rs` and the recording sites in
`sema/{expr,stmt}.rs` (Phase 4), `own/instance_check.rs`. The folder also feeds
`codegen.rs:808`, `own/lower.rs:984`, and `types/table/sizes.rs:440`, so the emission check
(AR-39) runs at Phase 3's exit.

## Code Examples

### Example 1: Extents

```clo
let G: usize = 4;
struct X { v: u8[sizeof(u8[G])]; }        // E10224 at G
struct Gn<T> { buf: u8[sizeof(T)]; v: T; } // E10224 at sizeof(T)
struct P<T> { buf: u8[sizeof(raw T)]; }   // accepted
const K: usize = 4;
struct V<T> { a: T[K]; }                  // accepted; V<u8> builds and runs
```

### Example 2: Unwritten too-large types

```clo
struct W2<T> { x: T; y: T; }
func make<T>(): i32 { let w = W2<T> {}; return 0; } // make<u8[1073741824]>(): E11202 here, once
```

## Error Handling

| Situation | Behavior | AR |
|-----------|----------|----|
| Inner extent not constant | `E10224` at the extent | AR-11 |
| Measure depends on a type parameter | `E10224` at the intrinsic | AR-11, AR-34 |
| Real view field at an instance | `E10205`, as today | AR-12 |
| Too-large literal | `E11202` at the innermost literal | AR-36 |
| Too-large instance type in a body (literal or annotated local) | `E11202` once at the literal or written type | AR-10 |
| #177's C fails to build | Stop and escalate | AR-5 |

> **Traceability:** every choice above cites its AR entry.

## Testing Requirements

ST-28–ST-45 and ST-59 in [07-testing-strategy.md](07-testing-strategy.md); the bounded-stack cases in
`front_end_diagnostics_impl_test.rs` (AR-38); module-local tests for the walker edges.
