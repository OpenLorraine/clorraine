# Facts engine: Deep type walks

> **Document**: 03-02-facts-engine.md
> **Parent**: [Index](00-index.md)

## Overview

One engine answers every reachability question about a type: "can some path from this type reach a
leaf of kind X?". It computes a summary per struct declaration once, per strongly connected
component, iteratively, after the table build, and answers a concrete type by folding over its
term. It is exact at any depth and under polymorphic recursion, linear, and keeps no provisional
answer (AR-6, AR-20). This document owns the engine, duplicability (#161, FR-1), and the by-value
cycle diagnostics E10228 and E10305 (FR-5).

## Architecture

### Current Architecture
About twenty walks re-derive these answers independently, with a 32-level cutoff, a visiting stack,
a `(Ty, depth)` memo, or nothing (02 §The walks).

### Proposed Changes

#### Facts
A **fact** is a monotone reachability predicate defined by its walk's exact leaf rules (AR-6,
AR-21):
- `leaf(ty)` — whether a leaf satisfies the predicate (for example `Handle`, `Box`, `Closure` for
  "owns a move-only value");
- the edges it follows:
  - by-value struct fields (substituted or declared, per walk);
  - fixed-array elements (and slices, per walk);
  - `Box` elements;
  - `raw` pointees;
  - function signatures;
  - type arguments of a struct whether or not a field uses them (the codegen walks and the
    raw-pointer search do this);
- what `Param` and `Unknown` answer.

Each walk in 02 §The walks becomes one fact definition in `types/facts/defs.rs`. A walk whose leaf
rules differ from another's stays a separate fact; no two walks are merged unless the emission diff
proves them identical (`needs_drop` and `owns_drop`, AR-21).

Duplicability is the negation of the fact **owns-move-only**:
- leaves: `Handle`, `Box`, `Closure`;
- edges: by-value substituted fields and fixed-array elements, not slices;
- `Param` is duplicable, as `types/table.rs:511` does today.

#### Declaration graph and summaries
- **Nodes:** struct declarations.
- **Edges:** for each fact, the field type terms its edge rules follow.
- **Summary** of declaration `S<T1..Tk>` for fact F: `holds: bool` (some field reaches a leaf
  whatever the arguments) and `depends: BitSet` (the parameters `Ti` such that F of the `i`-th argument
  makes `S<…>` satisfy F), plus a **witness** (the struct and field path of the first leaf found in
  declaration-field order) for diagnostics that name it (E10207's overlay type).
- **Field contribution:** folding the field's type term with the current summaries.
  - A leaf contributes `holds`.
  - `Param(Ti)` contributes `depends {i}`.
  - `D<args>` contributes `summary(D).holds`, or the contribution of `args[j]` for each
    `j ∈ summary(D).depends`, or every argument when F follows type arguments.
  - `Box`, `raw`, array, and function terms contribute per F's edge rules.
- **Components:** an iterative Tarjan pass over the declaration graph (one pass shared by all
  facts, edges taken as the union). Components are processed in reverse topological order. Inside a
  component the summaries iterate to a fixpoint from `holds = false, depends = ∅`; they only grow,
  so the fixpoint is reached in at most (component size × facts × parameters) rounds. No answer is
  cached before its component is complete (AR-20).
- **Concrete answer:** `F(ty)` folds the term with the summaries. The cost is linear in the term,
  which is bounded by the 64-level written and 96-level instance limits. A per-table
  `RefCell<HashMap<(FactId, Ty), bool>>` caches concrete answers (filled only after `build`
  returns).

This is exact under polymorphic recursion. For `struct L<T> { v: T; next: Box<L<L<T>>>?; }` the
summary of `L` is a finite set over `{T}`. No instance is ever built, so nothing grows (AR-6, AR-12).

#### By-value cycles (E10228, E10305)
- **The check.** The by-value edges (struct fields and fixed-array elements, by declaration name)
  form a subgraph. Every component of that subgraph with a cycle is a by-value self-containment.
  This replaces `embeds_by_value` and its per-field memo (`sema/items.rs:61,441`).
- **Which code.** For each such component, the engine checks whether some cycle passes a struct
  type whose arguments grow, meaning an argument term strictly contains a parameter of the cycle's
  struct (`Nest<Wrapper<T>>`):
  - growing arguments: one **E10305** (`instantiation of '{name}' is recursive beyond the limit`,
    unchanged text);
  - otherwise: one **E10228**, `struct '{type}' contains itself by value through {path}`, with help
    `store the link behind a raw pointer or a Box<T>? field`.
- **Report site.** At the component's first struct in table order (module, then declaration). The
  path lists the `Struct.field` hops of one cycle, starting there, in field order, written as
  `'A.b', 'B.a'` (AR-11, AR-27).
- **Erroneous graphs.** The engine still answers on a program with a by-value cycle. The cycle's
  structs are marked cyclic: owns-move-only and the other facts answer from their summaries, and
  sizes are unknown (03-01). The ownership stage and the emitter never run on that program
  (`analysis.rs:153-161`), so no stage recurses on it (AR-20, AR-24).

#### API
- `TypeTable::duplicable(&self, ty: &Ty) -> bool` keeps its signature and answers from the engine;
  `duplicable_at` and its cutoff are deleted (AR-6, AR-25).
- `TypeTable::facts(&self) -> &TypeFacts` exposes `fn holds(&self, fact: FactId, ty: &Ty) -> bool`
  and `fn witness(&self, fact: FactId, ty: &Ty) -> Option<Witness>`. Stages call named wrappers
  (`table.reaches_overlay(ty)`, …), never `FactId` directly.
- Facts attach to the table the backend already receives; the plan adds no new codegen-to-sema
  query (#147; AR-6).

## Implementation Details

### New Types/Interfaces
- `compiler/src/types/facts.rs` (module root), `facts/graph.rs` (declaration graph, iterative
  Tarjan), `facts/summary.rs` (fixpoint), `facts/defs.rs` (fact definitions), `facts/cycles.rs`
  (by-value cycles).
- `enum FactId`, `struct Summary { holds: bool, depends: ParamSet, witness: Option<Witness> }`,
  `struct Witness { owner: String, path: Vec<String> }`, `struct TypeFacts`.
- A test-only work counter, `#[cfg(test)]` or behind a `pub(crate)` counter read by tests, that
  counts summary evaluations and term folds (AR-14).

### Integration Points
- `types/table.rs`: `build` ends by computing `TypeFacts`.
- `sema/items.rs:40-90`: E10228/E10305 for by-value cycles come from `facts/cycles.rs`.
- `codegen/types.rs:100-102`: a `borrow` parameter of a deep owned struct becomes a pointer — an
  intended emitted-signature change, pinned (AR-18, AR-21).
- `spec/07-structs.md` §10 gains STR-26, and `spec/14-diagnostics.md` §5 gains row E10228 (AR-11).

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| By-value cycle, same type | One E10228 per cycle, first struct in table order, path of hops | AR-11 |
| By-value cycle, growing arguments | One E10305 per cycle, same site rule | AR-27 |
| Program with errors | Facts answer from summaries; own and codegen do not run | AR-20, AR-24 |
| A fact disagreeing with its old walk on a corpus type | A pin fails (old-vs-new comparison over the corpus types); never patched by changing the expectation | AR-21 |

## Testing Requirements
- ST-1..ST-15, ST-32..ST-37, and ST-60 in [07](07-testing-strategy.md).
- Unit pins:
  - summaries of small graphs (chains, diamonds, `Box` cycles, polymorphic recursion);
  - the fixpoint order;
  - counters linear in chain length and diamond depth;
  - every fact against its old walk on every corpus, example, benchmark, and stdlib type (the old
    walks are kept in the test module as reference implementations until Phase 5 ends, then removed).
