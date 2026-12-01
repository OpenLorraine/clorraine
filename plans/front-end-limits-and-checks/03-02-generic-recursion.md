# Generic recursion: Front-end limits and checks

> **Document**: 03-02-generic-recursion.md
> **Parent**: [Index](00-index.md)

## Overview

Closes ASM-WS1-005 (#63) and every sibling hang shape the coverage hunt found (02 §Gap 2): no
polymorphic recursion hangs `clc` or the LSP; each reports E10305 (spec STR-24, G-7; existing
registry row, no spec change) (FR-5; AR-3, AR-13).

## Architecture

### Current
- The type stage reports E10305 for a self-call whose *inferred* argument is not the function's
  own parameter (`sema/call.rs:957-970`, `:790`, `:1321-1325`) and for by-value struct
  self-embedding (`sema/items.rs:52-68`, `raw` exempt).
- Instantiation collection (`own/generics.rs`: `collect` :33, `collect_struct_instances` :145,
  `collect_ir_instances` :764/:806/:849) loops until no new instance appears, with no bound and
  no diagnostics.

### Proposed
1. **Explicit-argument check (type stage)** — `sema/call.rs`, both the direct (`:790`) and dot
   (`:1321`) routes: for a call to the function being checked with an explicit type-argument
   list, report E10305 when some explicit argument *strictly contains* one of the function's own
   type parameters through any type constructor (generic struct, array, `raw`, nullable, `func`,
   `Box`, slice). An argument equal to a parameter (a permutation such as `g<U, T>`) or one that
   mentions no parameter (`g<i32>`, DEF-397) stays allowed (AR-13).
2. **Backstop (ownership stage, every collector)** — `collect`, `collect_struct_instances`, and
   `collect_ir_instances` take `&mut Diagnostics`. Before recording an instance they test (AR-25):
   - type-argument nesting depth > `MAX_INSTANCE_DEPTH = 32` (AR-13);
   - type size (node count of the instance's type arguments) > `MAX_INSTANCE_TYPE_SIZE`;
   - total recorded instances (functions plus structs) > `MAX_INSTANCES`.
   The first test that trips reports one E10305 (`instantiation of '<name>' is recursive beyond the
   limit`) at the call or type site whose instantiation crossed the bound, and the collector stops.
   The ownership stage's error stops the pipeline before lowering and codegen (existing behavior for
   ownership errors).
3. **Cap values** (AR-25): `MAX_INSTANCE_TYPE_SIZE` and `MAX_INSTANCES` are each 10x the largest
   value measured over the spec corpus, `examples/`, `benchmarks/`, and the standard library, with
   a floor of 1,024 and 4,096 respectively; the measurement and values are recorded in §Measured
   caps (task 2.2.3).

## Implementation Details
- `sema/call.rs`: helper `strictly_contains_param(ty, params) -> bool` (recursive over `TyKind`;
  depth is bounded by the parser's type limit of 64, 03-01).
- `own/generics.rs`: constants `MAX_INSTANCE_DEPTH`, `MAX_INSTANCE_TYPE_SIZE`, `MAX_INSTANCES`;
  `Diagnostics` threaded through the three collectors and their callers in `own.rs:532-577`;
  helper `instance_over_cap(...) -> Option<(Span, String)>`.
- The comment at `own/generics.rs:136-145` ("terminates") is corrected to state the bound.

## Error Handling

| Case | Handling | AR |
|---|---|---|
| `g<W<T>>`, `g<T[1]>`, `g<raw T>` inside `g<T>` | E10305 in the type stage | AR-13 |
| `g<i32>`, `g<U, T>` inside `g<T, U>` | accepted | AR-3, AR-13 |
| mutual recursion, explicit or inferred | E10305 from the backstop at the closing call | AR-13 |
| `struct L<T> { next: raw L<W<T>>; }` used as `L<i32>` | E10305 from the struct collector at the field type | AR-13 |
| doubling `P<T, T>` recursion | E10305 from the type-size cap before memory grows | AR-13, AR-25 |
| finite instantiation 30 levels deep | accepted | AR-25 |

## Measured caps

_(filled by task 2.2.3: largest type size and instance count observed, and the chosen caps)_

## Testing Requirements
ST-15..ST-23 in [07](07-testing-strategy.md).
