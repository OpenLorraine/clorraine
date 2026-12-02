# Facts engine: Deep type walks

> **Document**: 03-02-facts-engine.md
> **Parent**: [Index](00-index.md)

## Overview

One engine answers every reachability question about a type: "can some path from this type reach a
leaf of kind X?". It computes a summary per struct declaration once, iteratively, after the table
build, and answers a concrete type by folding over its term. It is exact at any depth and under
polymorphic recursion, linear (also in a large strongly connected component), and never exposes a
provisional answer (AR-6, AR-20). This document owns the engine, duplicability (#161, FR-1), the
by-value structure and its cycles (E10228 and E10305, FR-5), and the growth check that keeps E10305
for a non-cyclic chain (FR-13).

## Architecture

### Current Architecture
About twenty walks re-derive these answers independently, with a 32-level cutoff, a visiting stack,
a `(Ty, depth)` memo, or nothing (02 §The walks).

### Proposed Changes

#### Facts
A **fact** is a monotone reachability predicate defined by its walk's exact leaf rules (AR-6,
AR-21):
- `leaf(ty)`: whether a leaf satisfies the predicate (for example `Handle`, `Box`, `Closure` for
  "owns a move-only value");
- the edges it follows, per walk:
  - by-value struct fields (substituted or declared);
  - array elements (fixed only, or fixed and slices);
  - `Box` elements;
  - `raw` pointees;
  - function signatures;
  - type arguments of a struct whether or not a field uses them (the codegen walks and the
    raw-pointer search do this);
  - other facts of a node's parts (the `Box` rule reads three predicates of a `Box` element);
- what `Param` and `Unknown` answer in a concrete query.

Each walk in 02 §The walks becomes one fact definition in `types/facts/defs.rs`. A walk whose leaf
rules differ from another's stays a separate fact; two walks are merged only when their rules are
identical (`holds_raw_pointer` and `can_hold_pointer`, 03-04) or the emission diff proves them
identical. `needs_drop` and `owns_drop` are not walks (one-line wrappers over `duplicable`) and stay
as they are.

Duplicability is the negation of the fact **owns-move-only**:
- leaves: `Handle`, `Box`, `Closure`;
- edges: by-value substituted fields and fixed-array elements, not slices;
- `Param` is duplicable, as `types/table.rs:511` does today.

#### By-value structure
The **by-value fact** says which struct declarations and which type parameters a declaration holds
by value: through fields, fixed arrays (a pending extent counts as fixed), and the arguments of a
generic struct at the positions that declaration holds by value. `raw`, `Box`, handle, function,
view, and slice terms hold nothing by value, and `Array<T>` holds no `T` (`stdlib/std.mem.clo:23-26`).
It is computed first, inside the build, before sizes (03-01 §2), with the graph, the iterative SCC
routine, and the worklist that this document's other facts reuse. Each by-value edge `S → D`
carries its argument mapping (the term each of `D`'s parameters receives in terms of `S`'s
parameters). The size graph (03-01) and the cycle check below read it.

#### Declaration graph and summaries
- **Nodes:** struct declarations.
- **Summary** of declaration `S<T1..Tk>` for fact F:
  - `holds: bool`: some field reaches a leaf whatever the arguments;
  - `depends`: the set of pairs `(G, i)` such that fact G of the `i`-th argument makes `S<…>`
    satisfy F (for most facts G = F; the `Box` rule also depends on the non-static-view, overlay,
    and closure facts of a `Box` element that is a parameter);
  - `first`: for `holds` and for each `(G, i)` entry, the field (in declaration order) whose
    contribution made that entry true, recorded when the entry rises in the worklist and used only
    as the witness fallback below.

  Summaries hold no witness and no message.
- **Field contribution:** folding the field's type term with the current summaries.
  - A leaf contributes `holds`.
  - `Param(Ti)` contributes `depends {(F, i)}`.
  - `D<args>` contributes `summary(D).holds`, or, for each `(G, j)` in `summary(D).depends`, the
    G-contribution of `args[j]`, or every argument when F follows type arguments.
  - `Box`, `raw`, array, and function terms contribute per F's edge rules.
- **Fixpoint: a worklist.** The entries are `(declaration, fact, holds)` and
  `(declaration, fact, (G, i))`; each can become true at most once. When an entry becomes true,
  only the field contributions that read it (found through reverse edges) are re-evaluated. Every
  entry rises once and every field contribution is re-evaluated at most once per entry it reads, so
  the work is linear in the declaration graph times (facts × parameters), whatever the size of a
  strongly connected component (a ring `C_i { n: Box<C_{i+1}>?; }` of 20,000 structs included).
  The least fixpoint does not depend on the processing order. No answer is cached or visible before
  the worklist is empty (AR-20). Facts need no SCC pass of their own; the SCC routine serves the
  size graph and the cycle check.
- **Concrete answer:** `F(ty)` folds the term with the summaries. The cost is linear in the term,
  which is bounded by the 64-level written and 96-level instance limits. A per-table
  `RefCell<HashMap<(FactId, Ty), bool>>` caches concrete answers (filled only after `build`
  returns).

This is exact under polymorphic recursion. For `struct L<T> { v: T; next: Box<L<L<T>>>?; }` the
summary of `L` is a finite set over `{T}`. No instance is ever built, so nothing grows (AR-6, AR-12).

#### Witnesses at report time
A diagnostic that names what was reached (E10207's overlay type, the `Box` rule's code and message)
extracts its witness when it reports, from the concrete type, in today's order:
- an explicit-stack depth-first search (no recursion), visiting a node's own leaf test first (an
  overlay struct; at a `Box` node the element's non-static view, overlay, and closure tests, in
  that order), then its children in today's order (fields in declaration order after substitution,
  array elements, the `Box` element, `raw` pointees and function signatures where the fact follows
  them);
- it enters only a child whose exact, cached fact answer is true, skips a struct instance it has
  already visited, and skips a child whose type arguments pass `instance_over_cap`;
- if those rules leave no path, it follows the `first` field recorded for the entry that made the
  answer true (for an answer true only through a parameter, the `(G, i)` entry's field, then the
  argument's own entry), which always leads to a leaf; a growing `Box` chain that passes the
  instance cap (`struct S_k<T> { f: Box<S_{k-1}<W<T>>>?; }` used as `S100<Ov>`) is pinned.

The message is built from the concrete node found, so E10306 keeps `inner.display()` and E10207
names the overlay reached first: `struct Q<T> { x: T; y: Ov1; }` used as `Q<Ov2>` still reports
`'Ov2'`. For every type the old walk finished, the witness equals the old walk's (pinned against the
reference walks, 07).

#### By-value cycles (E10228, E10305)
- **The check.** The by-value edges between declarations form a subgraph. Every component of that
  subgraph with a cycle is a by-value self-containment: `struct A { a: A; }`,
  `struct W<T> { v: T; } struct A { w: W<A>; }`, and `struct A { w: W<B>; } struct B { a: A; }` are
  cycles; `struct Node { kids: Array<Node>; }` and `struct M { q: P<M>; }` with
  `struct P<T> { p: raw T; }` are not. This replaces `embeds_by_value`'s cycle detection and its
  per-field memo (`sema/items.rs:61,441`).
- **Which code.** The **expansion graph** has a node per (declaration, parameter) and an edge
  `(S, i) → (D, j)` when a by-value edge `S → D` gives `D`'s parameter `j` a term that contains
  `S`'s parameter `i`; the edge is *expanding* when that term is not the bare parameter. For each
  cyclic component:
  - a cycle of the expansion graph through an expanding edge inside the component: the
    instantiation grows without closing; one **E10305** (`instantiation of '{name}' is recursive
    beyond the limit`, unchanged text; the golden `E10305_generic_struct_recursion.clo` and
    `struct X<T> { a: X<A<T>>; b: X<B<T>>; }` are this case);
  - otherwise the cycle comes back to the same type (including a mixed cycle that closes, such as
    `struct A<T> { b: B<W<T>>; } struct B<U> { a: A<i32>; }`, and a user `struct Box<T> { inner: T; }`
    with `struct S { b: Box<S>; }`): one **E10228**, `struct '{type}' contains itself by value
    through {path}`, with help `store the link behind a raw pointer or a Box<T>? field`.
- **Report site.** At the component's first struct in source order: modules in `loaded.modules`
  order, then declaration order within a module (the same order the table build walks; not the
  alphabetical order of the table's `BTreeMap`). The path lists the `Struct.field` hops of one
  cycle, starting there, in field order, written `'A.b', 'B.a'`; a hop through a generic
  declaration names that declaration's field (`'A.w', 'W.v'`) (AR-11, AR-27).
- **Erroneous graphs.** The engine still answers on a program with a by-value cycle. The cycle's
  structs are marked cyclic: owns-move-only and the other facts answer from their summaries, and
  sizes are unknown (03-01). The ownership stage and the emitter never run on that program
  (`analysis.rs:153-161`), so no stage recurses on it (AR-20, AR-24).

#### Growth without a cycle (E10305, FR-13)
After the cycle check, the by-value graph without its cycles is acyclic. A declaration chain on it
can still build ever larger instances (`struct S{k}<T> { f: S{k-1}<P<T, T>>; }`), which
`embeds_by_value` reports today (`front_end_limits_spec_test.rs:1023`). The growth check expands
each declaration's by-value instances with an explicit stack:
- it starts from the declaration with its parameters as placeholders and substitutes each by-value
  field's struct instance;
- a memo per declaration is keyed by the instance term with parameters renamed by position; the
  32-step window bounds one declaration's expansion, so a non-generic or non-growing chain is
  linear (*execution change, AR-33: the memo was first shared by all declarations, which made a
  declaration's answer depend on which declarations were checked before it*);
- a declaration whose expansion passes `instance_over_cap` within 32 by-value steps reports
  **E10305** once, at the type span of its own field through which the expansion passed, naming
  that declaration (`instantiation of 'S10' is recursive beyond the limit`) with help
  `break the generic recursion`, exactly as `embeds_by_value` does today; the 32-step window
  decides only where the diagnostic appears, never an answer: growth that passes the bound later
  (a wrapping chain `S_k<T> { f: S_{k-1}<W<T>>; }` of 120 declarations) is accepted until used, as
  AR-12 rules for polymorphic recursion, and a use reports E10305 from the instance collector;
- a declaration that reaches `MAX_INSTANCES` distinct instances stops without a report (a use of
  it still reports E10305 from the instance collector, AR-12), so the branching chain of 02 Gap 3
  costs at most the budget instead of growing exponentially.

#### API
- `TypeTable::duplicable(&self, ty: &Ty) -> bool` keeps its signature and answers from the engine;
  `duplicable_at` and its cutoff are deleted (AR-6, AR-25).
- `TypeTable::facts(&self) -> &TypeFacts` exposes `fn holds(&self, fact: FactId, ty: &Ty) -> bool`.
  Stages call named wrappers (`table.overlay_reached(ty)`, `table.box_rule_violation(ty)`, …), never
  `FactId` directly; the wrappers that report extract their witness as above.
- Facts attach to the table the backend already receives; the plan adds no new codegen-to-sema
  query (#147; AR-6).

## Implementation Details

### New Types/Interfaces
- `compiler/src/types/facts.rs` (module root), `facts/graph.rs` (declaration graph, the shared
  iterative SCC routine, the worklist; created in Phase 1 with the by-value fact),
  `facts/summary.rs` (summaries and the concrete fold), `facts/defs.rs` (fact definitions),
  `facts/cycles.rs` (by-value cycles, the expansion graph, the growth check),
  `facts/witness.rs` (report-time witnesses).
- `enum FactId`; `struct Summary { holds: bool, depends: Vec<(FactId, ParamSet)>, first: Option<usize> }`
  (`ParamSet` is a small owned bit set; the workspace has no external crates);
  `struct TypeFacts`; witness payloads per fact (an overlay name; a code and a message).
- A test-only work counter: a `#[cfg(test)]` field on each `TypeFacts` that counts entry rises,
  field re-evaluations, and term folds, read by the unit tests in `types/facts` (per table, so tests
  running in parallel do not disturb each other) (AR-14).

### Integration Points
- `types/table.rs`: `build` computes the by-value fact before sizes and the other facts after them.
- `sema/items.rs:40-90`: E10228 and E10305 come from `facts/cycles.rs`; `embeds_by_value` and its
  memo are deleted.
- `codegen/types.rs:100-102`: a `borrow` parameter of a deep owned struct becomes a pointer, an
  intended emitted-signature change, pinned (AR-18, AR-21).
- `sema/call.rs:2239-2245` (hook-callback ABI) and the module-level `let` rule (E11106) follow the
  exact answer, so a deep owned struct is now rejected there (listed in the CHANGELOG).
- `spec/07-structs.md` §10 gains STR-26; §11's table and `spec/14-diagnostics.md` §5 gain row
  E10228 (AR-11). §10's opening sentence ("only through a `raw` pointer") is unchanged; whether it
  should also name `Box<T>?`, as the ruled help text does, is the owner's question in #175.
- `compiler/tests/v1_language_impl_test.rs:309-330` expects E10305 for a user `Box<T>` cycle; AR-27
  makes it E10228, an intended update of that implementation test.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| By-value cycle back to the same type | One E10228 per cycle, first struct in source order, path of hops | AR-11, AR-27 |
| By-value cycle through an expanding edge | One E10305 per cycle, same site rule | AR-27 |
| Non-cyclic chain past the instance bound | E10305 at the field type, once per declaration, as today | FR-13 |
| Program with errors | Facts answer from summaries; own and codegen do not run | AR-20, AR-24 |
| A fact or witness disagreeing with its old walk on a type the walk finished | A pin fails; never patched by changing the expectation | AR-21 |

## Testing Requirements
- ST-1..ST-5, ST-6a, ST-7..ST-9, ST-32..ST-35, ST-36a, ST-37, ST-60, ST-62, ST-63, ST-65, ST-66, ST-67a, ST-73, and ST-74 in
  [07](07-testing-strategy.md) (ST-36b turns green in Phase 3, ST-67b in Phase 4, ST-6b, ST-10,
  ST-12 in Phase 5, and ST-11, ST-13, ST-14 in Phase 6); the frozen `should_report_a_declaration_chain_that_doubles` keeps passing.
- Unit pins (in-crate, `types/facts`):
  - summaries of small graphs (chains, diamonds, `Box` cycles, polymorphic recursion, a type
    argument held and not held by value);
  - the worklist on a 20,000-struct `Box` ring and the counters linear in chain length, diamond
    depth, ring size, and `W^n`;
  - every fact and every witness against its old walk, through the `#[cfg(test)]` reference
    module (07 §Old-vs-new comparisons);
  - the expansion-graph classification on the cycles of ST-32..ST-35, ST-36a, ST-36b, ST-62..ST-66.
- The table unit tests that build tables by hand (`types/table.rs:902-1247`) are rewritten to build
  from source through `TypeTable::build` (the `consts/tests.rs:146` pattern), and the inverted cap
  test (`:1229-1246`) is replaced.