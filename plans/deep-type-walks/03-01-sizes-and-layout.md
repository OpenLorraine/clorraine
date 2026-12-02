# Sizes and layout: Deep type walks

> **Document**: 03-01-sizes-and-layout.md
> **Parent**: [Index](00-index.md)

## Overview

Sizes and alignment are folds, not reachability, so they are computed inside the type-table build,
in the order types and constants depend on each other (AR-8, AR-19). This fixes #170, makes
`sizeof`, `offsetof`, and the ABI layout exact at any depth (FR-2, FR-3), adds E11202 (FR-4,
AR-13), stops an invalid enum backing from driving a walk (FR-11, AR-23), and makes W10004 exact
(FR-10, AR-16).

## Architecture

### Current Architecture
See [02](02-current-state.md) §The type table build. Extents fold against a half-built table, and
`size_of_at`, `size_at`, `align_at` recurse with a 32-level cutoff.

### Proposed Changes

1. **Two-step field resolution.** `TypeTable::build` resolves every struct's field types with array
   extents left *pending* when they are not literal (a pending extent records its expression and
   module). Literal extents resolve at once, as today.
2. **Size graph.** A node per struct declaration, per enum, and per module `const` that a pending
   extent reads (directly or through other constants). Edges: a struct depends on the struct, enum,
   and array element types it holds **by value** and on the nodes its pending extents read; a
   `sizeof(T)` or `offsetof(T, f)` operand depends on `T`'s struct nodes; a `const` depends on what
   its initializer reads. `Box`, `raw`, function, view, and handle fields contribute a fixed size and
   no edge.
3. **Resolution in dependency order.** Strongly connected components of the size graph are found
   with an iterative Tarjan pass (explicit stack, no recursion) and processed in reverse topological
   order. A component of one node with no self-edge resolves its pending extents with the existing
   `ConstFolder::for_extents`, now reading only finished sizes, and then records the struct's packed
   size and the ABI size and alignment for the table's layout. A component with a cycle (a `sizeof`
   cycle, or a by-value cycle) leaves its pending extents unresolved and its sizes unknown; sema's
   `require_constant` then reports the existing E10224 at each unresolved extent (AR-8), and the
   by-value cycle diagnostic comes from the facts engine (03-02).
4. **Size queries.** `size_of`, `abi_size_of`, `abi_align_of`, and `abi_offset_of` keep their
   signatures. For a non-generic struct they read the recorded size. For a generic instance they
   evaluate the instance's substituted fields with an **iterative post-order** over the instance's
   by-value struct instances, memoized per type (packed) and per type for the table's layout (ABI)
   in a `RefCell` cache on the table, filled only after `build` returns (AR-19). An instance past
   `instance_over_cap`, or on a by-value instance cycle, answers unknown. No size function recurses
   through struct fields; the only remaining recursion folds a single written or instance type term,
   bounded by the 64-level written and 96-level instance limits (FR-12).
5. **E11202.** A struct, array, or generic instance whose ABI size under the table's layout exceeds
   `u32::MAX` bytes (the `usize` every profile has, `spec/02-types.md`) records `too_large`. Sema
   reports E11202 (AR-13, AR-28):
   - once at a struct declaration's name when the struct itself is too large;
   - once at each written type (field, local, parameter, global, return, type argument) that is an
     array or generic instance too large on its own;
   - a use of a struct already reported does not report again.

   The size is still recorded (saturating), so later stages never see an unknown that would hide the
   error; the program is rejected, so no C is written.
6. **Enum backing.** An enum whose backing is not an integer scalar (E10211) stores `Ty::unknown()`
   as its backing, so no size walk follows it; a cycle of enums therefore never recurses (AR-23).
7. **W10004.** `check_stack_frame` sums the known sizes and skips only a local whose size is
   unknown; with exact sizes, deep types now count (AR-16).

## Implementation Details

### New Types/Interfaces
- `PendingExtent { expr: Expr, module: String, span: Span }` inside the field type while the build runs
  (private to `types/table.rs`).
- `StructInfo` gains `packed_size: Option<usize>`, `abi: Option<(usize, usize)>` (size, align), and
  `too_large: bool`.
- `TypeTable` gains a private `size_cache: RefCell<SizeCache>` for instance sizes, keyed by `Ty`.

### New Functions/Methods
- `fn resolve_sizes(&mut self, loaded: &Loaded)` — replaces `resolve_constant_extents`; builds the
  size graph, runs the iterative component pass, and records sizes.
- `fn size_components(&self) -> Vec<Vec<SizeNode>>` — iterative Tarjan, deterministic order
  (`BTreeMap` order of declarations, then field order).
- `pub fn too_large(&self, ty: &Ty) -> Option<usize>` — the size when it exceeds the limit.

### Integration Points
- `consts/mod.rs:651-683` (`sizeof`, `offsetof` folding) reads only finished sizes.
- `sema/items.rs` (`check_struct`, `validate_type_at`) reports E11202.
- `codegen/function.rs:689-711` (W10004).
- `spec/14-diagnostics.md` §11 row E11202; `spec/15-profiles.md` one sentence on the target size
  limit (AR-13).

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| `sizeof` or constant cycle in extents | Extents stay unresolved; E10224 at each, from sema | AR-8 |
| Type larger than the target can address | E11202 per AR-28's sites; program rejected | AR-13, AR-28 |
| Invalid enum backing | E10211 as today; backing stored unknown | AR-23 |
| By-value cycle | Sizes unknown; E10228 or E10305 from 03-02 | AR-11, AR-27 |
| Instance past the instance limits | Size unknown; E10305 from the existing checks | AR-12 |

## Testing Requirements
- ST-20..ST-31, ST-59, and ST-61 in [07](07-testing-strategy.md).
- Unit pins: the component pass order; sizes of every corpus struct equal to the base (an impl test
  that compares `size_of`/`abi_size_of` over all corpus and stdlib types against recorded values);
  W10004 with one unknown local.
