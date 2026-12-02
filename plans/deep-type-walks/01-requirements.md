# Requirements: Deep type walks

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

Every question the compiler asks about a type by walking its structure must give the answer the
spec defines at any depth, cost time linear in the size of the type graph, and use stack that does
not grow with the length of a chain of struct declarations. The questions are listed in
[02](02-current-state.md) §The walks; the defects they cause today are in 02 §Gaps. Scope: AR-5,
AR-29.

## Functional Requirements

### Must Have

- [ ] **FR-1 Duplicability at any depth (#161).** A struct or fixed array is duplicable exactly when
  every field or element is (`spec/02-types.md:255-259`, `spec/03-ownership.md:20`), however deep,
  through declaration chains, fixed arrays, and generic instances. Moves, copies, drops, the
  module-level `let` rule (E11106), the hook-callback ABI check, and the emitted signature of a
  `borrow` parameter follow that answer (AR-6, AR-18).
- [ ] **FR-2 Sizes in dependency order (#170).** Every array extent that uses `sizeof`, `offsetof`,
  `len`, or a constant folds against the final size of the types and the final extents of the
  globals it names, whatever the declaration order: in struct fields, module `let` and `const`
  types, enum member values, and function parameter and result types. A `sizeof` cycle reports
  E10224 (AR-8).
- [ ] **FR-3 Exact sizes.** `sizeof`, `offsetof`, and the ABI size and alignment are computed at any
  depth (AR-6, AR-8). The one exception is a generic instance whose size needs more than
  `MAX_INSTANCES` distinct instances: its size is unknown, so a `sizeof` there reports E10224 (a
  known-limitations row; 03-01 §5).
- [ ] **FR-4 E11202 (spec ruling).** A type larger than the largest size the profile's `isize`
  holds (2^31 − 1 bytes on every current profile) reports E11202 once at each site AR-28 names: a
  struct declaration whose own size is too large, and each written type that is an oversized array
  or generic instance on its own (AR-13, AR-28, AR-30).
- [ ] **FR-5 By-value cycles (spec ruling).** A struct that contains itself by value, directly,
  through other structs, through fixed arrays, or through the type arguments of a generic struct
  that holds them by value, is found from the substituted fields. A cycle that comes back to the
  same type reports E10228 once per cycle; a cycle whose type arguments grow without closing
  reports E10305 once per cycle (AR-11, AR-27). A struct that only names itself in a type argument
  that is not held by value (`Array<Node>`, a `raw` field) is not a cycle.
- [ ] **FR-6 Type-stage reachability.** The overlay check (E10207, through fields, fixed arrays,
  slices, and `Box` elements as today), the `Box` element rules (E10227, E10207, E10306), and
  polymorphic recursion give exact answers at any depth, report the same message the old walk
  reported for every type it finished, and never hang (#168; AR-6, AR-12).
- [ ] **FR-7 Ownership-stage facts.** The borrow predicates, the raw-pointer search, and the
  view-carrier walks give exact answers at any depth (AR-9, AR-10).
- [ ] **FR-8 Emitter facts (#162).** The store-order walks, `stores_view_storage`, and the drop
  decisions are answered from the engine in linear time (AR-6).
- [ ] **FR-9 Drop code size.** Emitted drop code is linear in the size of the type graph; the
  programs of the emission set emit C that is byte-identical except for the intended changes listed
  in §Compatibility (AR-7, AR-21).
- [ ] **FR-10 W10004.** The 68000 stack-frame warning uses exact sizes and skips only a local whose
  size is unknown (AR-16).
- [ ] **FR-11 Enum backing.** An invalid enum backing (E10211) never drives a size walk (AR-23).
- [ ] **FR-12 Bounded stack.** No walk recurses in proportion to a declaration chain. The remaining
  recursion has two bounds: a fold over a single written or instance type term, bounded by the
  64-level written-type and 96-level instance limits; and inline drop emission through types
  without a helper, bounded by the drop-helper depth threshold D (AR-6, AR-7, AR-15).
- [ ] **FR-13 Growth without a cycle.** A declaration chain whose by-value fields build ever larger
  instances (`struct S{k}<T> { f: S{k-1}<P<T, T>>; }`) still reports E10305 at the same sites as
  today (`compiler/tests/front_end_limits_spec_test.rs:1023`): a declaration whose expansion passes
  the instance bound within 32 by-value steps; later growth is accepted until used (AR-12). The
  check is linear in the instances it builds (PF-003).
- [ ] **FR-14 Struct emission order.** The emitter orders struct definitions in time linear in the
  number of struct units, with today's order unchanged (AR-29).

### Should Have

- [ ] **SH-1** Test-only work counters that make linear growth checkable (AR-14).
- [ ] **SH-2** A `bench-compile` entry for the deep shapes (AR-14).

### Won't Have (Out of Scope)

- #169 (parser `>>` split), #167 (duplicate `case`), and the other open issues (AR-26).
- A declaration-chain depth limit (AR-15).
- Drop helpers for every struct (AR-7).
- Rejecting an unused polymorphic-recursive declaration (AR-12).

## Technical Requirements

### Performance
- Facts and sizes are computed in time linear in the declaration graph plus the instances reached,
  including a large strongly connected component; a concrete type is answered in time linear in its
  term (AR-6, AR-14, PF-005).
- Timed cases pass under the existing 10 s bound at sizes where exponential or quadratic work would
  take far longer; the long-chain cases have their own stated bound (AR-14; 07 §Timing).

### Compatibility
- **Emission set.** Each program in `spec/tests/run/`, `spec/tests/corpus/`, `examples/`, and
  `benchmarks/`, on each of the four profiles where the base compiler accepts it. The standard
  library is covered through those programs. The set is recorded once in Phase 1 (task 1.1.2) and
  reused by every phase gate.
- **Intended emitted-C changes** (the only accepted differences, each pinned where it appears;
  none is expected in the emission set):
  1. #170: an array extent that used `sizeof`, `offsetof`, `len`, or a constant now has its correct
     length (AR-8);
  2. #161: a deep owned struct gains its drops and loses its copies (FR-1);
  3. the emitted pointer form of a `borrow` parameter of a deep owned struct (AR-18);
  4. owners of a deep type that holds no view or `raw` pointer released at statement end instead of
     scope end (AR-9, AR-10);
  5. drop helpers and fixed-array loops above the thresholds (AR-7).

  The new struct-order pass (AR-29) and every fact must leave all other emitted C unchanged.
- `TypeTable::duplicable(ty)` and the other public signatures stay (AR-6).

### Security
- No accepted program leaks, frees twice, or reads freed storage because of a type's depth
  (FR-1, FR-7, FR-8).
- No source makes `clc`, `clorraine`, or `clorraine-lsp` hang or overflow its stack through a type
  walk or the struct emission order (FR-6, FR-12, FR-13, FR-14).
- No accepted program emits C that a target toolchain rejects for an object's size (FR-4, AR-30).

## Scope Decisions

| Decision | Chosen | AR Ref |
|---|---|---|
| Scope | Every recursive type walk that answers wrongly, is super-linear, or is unbounded; the struct emission order | AR-5, AR-29 |
| Architecture | One type-facts engine | AR-6 |
| Drop code | Helpers above a threshold | AR-7 |
| #170 | An early phase | AR-8 |
| Borrow predicates | Onto the engine | AR-9 |
| Raw-pointer search | Uncapped | AR-10 |
| By-value cycles | E10228 (same type), E10305 (growing) | AR-11, AR-27 |
| Polymorphic recursion | Accepted until used | AR-12 |
| Oversized types | E11202 above 2^31 − 1 bytes | AR-13, AR-30 |
| Proof of linearity | Counters and timed cases | AR-14 |
| Stack | Margin test, no new limit | AR-15 |
| W10004 | Exact sizes; skip only the unknown local | AR-16 |
| Gates | check + asan + emission diff per phase; verify at the end | AR-4 |

## Acceptance Criteria

1. [ ] FR-1..FR-14 met, each proven by its ST cases in [07](07-testing-strategy.md) or, for FR-12's
       100,000-struct chain, by the quarter-stack margin test (03-07).
2. [ ] Every ST case not labelled a guard failed before its fix (red phase recorded per phase);
       every guard passed before and after.
3. [ ] The base/head emitted-C diff over the emission set is empty except for the intended changes
       in §Compatibility, and the forced-helper legs pass (AR-7, AR-21).
4. [ ] `make check`, `make asan`, and the emission diff pass per phase; `make verify` at the end.
5. [ ] Documentation updated (AR-25); known limitations re-evaluated in every phase.
