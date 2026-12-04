# Path Resolution: Per-Instance Check Completion

> **Document**: 03-02-path-resolution.md
> **Parent**: [Index](00-index.md)

## Overview

This component makes an opaque read carry the whole path that produced it: a local's
origin, an `unsafe` wrapper, an index step, and a generic dot call. It owns #199 and #203,
and it records the member-read type that #217's emission consumes. The diagnostics are in
`03-03-audit-and-emission.md`.

## Architecture

### Current Architecture

- `OpaqueProjection` (`compiler/src/sema/mod.rs:282-301`) holds a flat `path: Vec<String>`,
  one `in_unsafe` flag, and the read's span. `member()` returns the last path segment.
- `check_member` (`sema/expr.rs:1017-1057`) extends a projection only through a dotted or
  member base; it records a new projection only when the base kind is `Param` or
  `Raw(Param)` (`:1166-1198`). A local with an unknown type records nothing.
- `resolve_projection_path` (`own/instance_check.rs:2168-2191`) walks member names, checks
  the raw gate once with the projection's `in_unsafe`, and resolves each member through
  `resolved_member_ty` (`:2526-2532`).
- `RawCastOperand` (`sema/mod.rs` and `sema/expr.rs:1438-1506`) already records a bounded
  `Member`/`Index`/`Deref`/`Raw`/`Conditional`/`Alias` shape for raw casts. It unwraps an
  `unsafe` wrapper, so it cannot by itself tell where the raw gate was satisfied.
- `check_generic_dot_call` (`sema/call.rs:1383`) checks the receiver and arguments, but the
  emitted callee stays the written name; the receiver path is not recorded.

### Proposed Changes

1. Add `ProjectionStep::{Member(String), Index, Unsafe}` and a `steps` field to
   `OpaqueProjection`. Keep `path` for the existing member-name lookups.
2. Record the steps from the base expression in `check_member` and the index path in
   `check_index`, including an `Unsafe` step where an `unsafe` wrapper lets a raw step
   through.
3. Add an `origin: Option<Rc<RawCastOperand>>` to `OpaqueProjection` for a local that
   holds an opaque value. Reuse the existing `RawCastOperand` shape and its depth limit.
4. Add `OpaqueDotCall { function, name, receiver, span }` and record it in
   `check_generic_dot_call` when the receiver is an opaque member read.
5. Add a projection lookup for a member read at a known span, so `codegen/expr.rs::binary`
   can resolve #217's member type per instance without an IR change.

## Implementation Details

### New Types/Interfaces

```rust
/// One step of an opaque read's path.
pub enum ProjectionStep {
    /// A struct field, enum member, or view member.
    Member(String),
    /// An index step; the row's element type is the next step's base.
    Index,
    /// An `unsafe` wrapper that lets the following raw dereference through.
    Unsafe,
}

pub struct OpaqueProjection {
    pub function: String,
    /// The base's declared type; unknown for a local origin or an opaque read.
    pub ty: Ty,
    /// The member names, for the existing arithmetic/comparison/member-use lookups.
    pub path: Vec<String>,
    /// The whole path shape, including index, unsafe, and member steps.
    pub steps: Vec<ProjectionStep>,
    /// The local's initializer shape, when the base is a local that holds an opaque value.
    pub origin: Option<Rc<RawCastOperand>>,
    /// True when the read itself sits inside an `unsafe` block.
    pub in_unsafe: bool,
    pub span: Span,
}

/// One generic dot call whose receiver is an opaque member read.
pub struct OpaqueDotCall {
    pub function: String,
    /// The written callee name.
    pub name: String,
    /// The receiver: its type, or the member read with its projection span.
    pub receiver: OpaqueOperand,
    /// The written call span.
    pub span: Span,
}
```

### New Functions/Methods

```rust
/// Resolves a projection's full path on one instance's bindings.
fn resolve_projection(
    sema: &SemaOutput,
    projection: &OpaqueProjection,
    bindings: &BTreeMap<String, Ty>,
) -> ProjectionPath;

/// Resolves an origin shape, then a step list, on one instance.
fn resolve_steps(
    sema: &SemaOutput,
    base: Ty,
    origin: Option<&RawCastOperand>,
    steps: &[ProjectionStep],
    bindings: &BTreeMap<String, Ty>,
    depth: usize,
) -> ProjectionPath;

/// The type of the member read at `span` on the current instance, for #217.
pub(super) fn resolved_opaque_member_ty(
    &self,
    span: Span,
    member: &str,
) -> Option<Ty>;
```

`resolve_steps` checks the raw gate at each step: an `Index` yields
`crate::types::index_element`, a `Member` resolves through `resolved_member_ty`, and an
`Unsafe` step marks the following raw dereference as allowed. A step that still contains a
parameter or is unknown returns `ProjectionPath::Unresolved`; a missing member returns
`Missing`; a raw step without an `Unsafe` step returns `NeedsUnsafe`. The origin is
resolved first through `resolve_raw_cast_operand` (the existing depth-bounded worker,
`own/instance_check.rs:2266-2320`).

### Recording Points

| Site | Record | Condition |
|------|--------|-----------|
| `sema/expr.rs::check_member` | extend or create `OpaqueProjection` with `steps` and `origin` | the base is an opaque read, an index of an opaque read, an `unsafe` wrapper, or a local with an origin |
| `sema/expr.rs::check_index` | append `ProjectionStep::Index` to the base projection, or record a new projection | the base is an opaque projection |
| `sema/stmt.rs::check_let`/`check_const` | keep the existing `RawCastOperand` origin for an unknown inferred type | the initializer is an opaque member read; `needs_raw_cast_origin` already covers the unknown type |
| `sema/call.rs::check_generic_dot_call` | `OpaqueDotCall` | the receiver is an opaque member read and the callee is a generic function |
| `sema/expr.rs::check_member` for a raw step | `ProjectionStep::Unsafe` | the base sits inside an `unsafe` block |

The `steps` field is built from the base expression with a small walker that mirrors
`raw_cast_operand` (`sema/expr.rs:1438-1506`) but keeps the `Unsafe` wrapper. The walker is
bounded by `RAW_CAST_OPERAND_DEPTH_LIMIT`; a deeper shape records no steps and keeps the
declaration's acceptance.

### Integration Points

- `OpaqueProjection` construction sites (`sema/expr.rs:1168-1195`, `:1189-1195`) gain
  `steps`, `origin: None`, and the same `in_unsafe`. A local-base read records
  `origin: self.binding_origin(name)` and `ty: Ty::unknown()`.
- The existing `path`-based lookups (`check_opaque_arithmetic`, `check_opaque_comparisons`,
  `check_opaque_member_uses`, `resolved_conditional_arm`) keep working; the new resolver
  is used when `steps` is non-empty or an origin is present.
- `check_generic_dot_call` records the receiver, then the audit resolves the callee's
  instance. The emitter (`codegen/expr.rs::render_call`, `:1153-1225`) resolves the
  instance symbol from the recorded receiver type when the written callee is a generic
  function.

## Code Examples

```clo
struct W<T> { v: T; }
struct A { v: W<i32>[2]; }

func through_local<U>(c: U): i32 {
    let d = c.v;
    return d.v;                 // #199: E10212 when the instance's member has no `.v`
}

func unsafe_path<U>(c: U): i32 {
    return (unsafe c.v).v;      // accepted when the instance's raw pointee has `.v`
}

func index_path<U>(c: U): i32 {
    return c.v[1].v;            // #203: the row's member type, no false E10200
}

func dot_call<U>(c: U): i32 {
    return c.v.first();         // #203: the resolved generic instance
}
```

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|------------|-------------------|--------|
| A local origin whose shape is deeper than the limit | no steps; the declaration's acceptance stands; another rule owns the report | AR-8 |
| A raw step outside `unsafe` | `E10600` at the read, as the concrete dereference reports | AR-3, AR-9 |
| A missing member after an index or unsafe step | `E10212` at the read, naming the resolved owner | AR-3, AR-9 |
| A generic dot call whose receiver has no such function | `E10212` (no member) or `E10309` (not callable), as the concrete twin reports | AR-10 |
| A dot-call callee that is not a generic instance | the written callee stays; no new report | AR-10 |
| An unresolved origin or step | no report; a later rule owns it | AR-13 |

> **Traceability:** every decision above cites the Ambiguity Register entry that resolved
> it.

## Testing Requirements

- Specification cases ST-17..ST-27 in `07-testing-strategy.md`.
- Implementation tests for `resolve_steps`, the origin walker, and the dot-call record.
- Accepted paths build under the strict C flags and run; rejected paths report at the
  read.
