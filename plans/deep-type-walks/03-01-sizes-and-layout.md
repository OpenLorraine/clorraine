# Sizes and layout: Deep type walks

> **Document**: 03-01-sizes-and-layout.md
> **Parent**: [Index](00-index.md)

## Overview

Sizes and alignment are folds, not reachability, so they are computed inside the type-table build,
in the order types and constants depend on each other (AR-8, AR-19). This fixes #170 everywhere an
extent can be written, makes `sizeof`, `offsetof`, and the ABI layout exact at any depth (FR-2,
FR-3), adds E11202 (FR-4, AR-13, AR-30), stops an invalid enum backing from driving a walk (FR-11,
AR-23), and makes W10004 exact (FR-10, AR-16).

## Architecture

### Current Architecture
See [02](02-current-state.md) §The type table build and Gap 4. Extents fold against a half-built
table; function signatures are never re-folded; globals are re-folded before the struct updates are
written; and `size_of_at`, `size_at`, `align_at` recurse with a 32-level cutoff.

### Proposed Changes

1. **Two-step resolution.** `TypeTable::build` resolves every struct field type and every module
   `let` and `const` type with array extents left *pending* when they are not literal (a pending
   extent records its expression, module, and span). Literal extents resolve at once, as today.
   Function parameter and result types are resolved last, after every size is final (step 7), so
   they are consumers of the size graph, never nodes in it.
2. **The by-value fact first.** Before sizes, the build computes the engine's by-value fact
   ([03-02](03-02-facts-engine.md) §By-value structure): for each struct declaration, the struct
   declarations and the type parameters it holds by value, through fields, fixed arrays (a pending
   extent counts as a fixed array), and the arguments of generic structs that hold their parameter
   by value. `Array<Node>` holds no `Node` (`Array<T>` stores its elements behind a handle), and
   `raw`, `Box`, handle, function, view, and slice terms hold nothing by value. The fact's graph,
   the shared iterative SCC routine, and the worklist are created in this phase and reused by 03-02.
3. **Size graph.** Nodes:
   - each struct declaration (its packed and ABI size);
   - each pending extent (its value);
   - each module `let` or `const` whose type has a pending extent, or that a pending extent reads
     (its type or value);
   - each enum (its backing and its member values, which fold in extent mode).

   Edges, all substitution-aware through the by-value fact:
   - a struct → the struct declarations it holds by value, and its own pending extents;
   - a pending extent, an enum member value, or a `const` initializer → what its expression reads:
     for `sizeof(T)` and `offsetof(T, f)`, the struct declarations `T`'s term holds by value
     directly (its own struct and the arguments that struct holds, not the transitive set, so the
     edges stay linear on a long chain; `sizeof(raw A)` and `sizeof(Box<N>)` add no edge, as today); for `len(G)`, `G`'s node; for a
     `const` name or an enum member, that node;
   - a global → its pending extents; an enum → an enum it is backed by.
4. **Resolution in dependency order.** Components of the size graph are found with the shared
   iterative SCC routine (explicit stack, no recursion) and processed in reverse topological order.
   A component of one node with no self-edge resolves: an extent or value folds with the existing
   `ConstFolder::for_extents`, now reading only finished sizes and extents; a struct records its
   packed size and its ABI size and alignment for the table's layout. A component with a cycle
   leaves its own nodes unresolved: a `sizeof` cycle leaves its extents unresolved, and sema's
   `require_constant` reports E10224 at each (AR-8; today it is E10226, a change listed in the
   CHANGELOG); a by-value struct cycle leaves the struct sizes unknown while every extent outside
   the cycle still resolves, and the cycle's diagnostic comes from 03-02.
5. **Size queries.** `size_of`, `abi_size_of`, `abi_offset_of`, `offset_of`, and
   `AbiLayout::{size_of, align_of, offset_of}` keep their signatures. For a non-generic struct the
   table's own layout reads the recorded size. A generic instance is evaluated by an **explicit-stack
   post-order** over the by-value struct instances it holds, with these rules:
   - one cache of *known* answers, keyed by type, shared during and after the build (in dependency
     order a known answer is final; an unknown answer is not cached during the build, because it
     may come from a component still being resolved); a debug assertion checks that every struct
     size read during the build is final;
   - an instance whose declaration lies in a by-value-cyclic component answers unknown at once,
     and an unknown answer ends the traversal;
   - an instance past `instance_over_cap`, or a query that reaches more than `MAX_INSTANCES`
     distinct instances, answers unknown (a `sizeof` there reports E10224; a known-limitations row
     records the budget).

   An `AbiLayout` other than the table's (only the unit tests ask) computes with the same
   post-order, without a depth cutoff. No size function recurses through struct fields; the only
   remaining recursion folds a single written or instance type term, bounded by the 64-level
   written and 96-level instance limits (FR-12).
6. **E11202.** A struct, array, or generic instance whose ABI size under the table's layout is
   larger than the largest value of the profile's `isize` (2^31 − 1 bytes on every current profile:
   the emitter types `isize` as a 32-bit `int` everywhere, and m68k-amigaos-gcc rejects any larger
   object) records `too_large`. Sema reports E11202 (AR-13, AR-28, AR-30):
   - once at a struct declaration's name when the struct itself is too large;
   - once at each written type (field, local, parameter, global, return, type argument) that is an
     array or generic instance too large on its own;
   - a use of a struct already reported does not report again.

   The size is still recorded (saturating), so later stages never see an unknown that would hide the
   error; the program is rejected, so no C is written.
7. **Function signatures.** After the size components are resolved, parameter and result types are
   resolved with the finished sizes and extents, so `func f(x: u8[sizeof(B)])` declared before `B`
   gets `u8[8]`.
8. **Enum backing.** An enum whose backing is not an integer scalar (E10211) stores `Ty::unknown()`
   as its backing, so no size walk follows it; a cycle of enums therefore never recurses (AR-23).
9. **W10004.** `check_stack_frame` sums the known sizes and skips only a local whose size is
   unknown; with exact sizes, deep types now count (AR-16).

## Implementation Details

### New Types/Interfaces
- `PendingExtent { expr: Expr, module: String, span: Span }` inside a field or global type while the
  build runs (private to `types/table.rs`).
- `StructInfo` gains `packed_size: Option<usize>`, `abi: Option<(usize, usize)>` (size, align), and
  `too_large: bool`.
- `TypeTable` gains a private `size_cache: RefCell<SizeCache>` of known instance sizes, keyed by
  `Ty`.

### New Functions/Methods
- `fn resolve_sizes(&mut self, loaded: &Loaded)`: replaces `resolve_constant_extents`; builds the
  size graph, runs the component pass, records sizes and extents, then resolves function
  signatures.
- The shared iterative SCC routine in `types/facts/graph.rs` (deterministic order: modules in
  `loaded.modules` order, then declaration order, then field order), used here and in 03-02.
- `pub fn too_large(&self, ty: &Ty) -> Option<usize>`: the size when it exceeds the limit.

### Integration Points
- `consts/mod.rs:642-716` (`sizeof`, `offsetof`, `len` folding) reads only finished sizes and
  extents; `consts/mod.rs:533-596` (enum member values) folds in dependency order.
- `sema/items.rs` (`check_struct`, `validate_type_at`) reports E11202.
- `codegen/function.rs:690-712` (W10004).
- `spec/14-diagnostics.md` §11 row E11202; `spec/15-profiles.md`: the target-size sentence, a rule
  row naming E11202 beside PR-3..PR-6, and the §5 diagnostics table; `site/language/profiles.md`'s
  profile diagnostics list (AR-13, AR-30).

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| `sizeof` or constant cycle in extents | Extents in the cycle stay unresolved; E10224 at each, from sema | AR-8 |
| Type larger than 2^31 − 1 bytes | E11202 per AR-28's sites; program rejected | AR-13, AR-28, AR-30 |
| Invalid enum backing | E10211 as today; backing stored unknown | AR-23 |
| By-value cycle | Its struct sizes unknown, other extents resolved; E10228 or E10305 from 03-02 | AR-11, AR-27 |
| Instance past the instance limits or the per-query budget | Size unknown; E10305 from the existing checks at a use, E10224 at a `sizeof` | AR-12 |

## Testing Requirements
- ST-20..ST-31, ST-59, ST-61, ST-64, and ST-69 in [07](07-testing-strategy.md).
- Unit pins:
  - the component order;
  - the sizes, offsets, and alignments of every struct declared in the emission set and the
    standard library equal the base values, recorded as a table from the baseline tree in task
    1.1.2;
  - W10004 with one unknown local;
  - the build-time cache holds only final answers.