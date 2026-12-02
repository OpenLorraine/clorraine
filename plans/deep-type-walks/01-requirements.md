# Requirements: Deep type walks

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

Every question the compiler asks about a type by walking its structure must give the answer the
spec defines at any depth, cost time linear in the size of the type graph, and use stack that does
not grow with the length of a chain of struct declarations. The questions are listed in
[02](02-current-state.md) §The walks; the defects they cause today are in 02 §Gaps. Scope: AR-5.

## Functional Requirements

### Must Have

- [ ] **FR-1 Duplicability at any depth (#161).** A struct or fixed array is duplicable exactly when
  every field or element is (`spec/02-types.md:255-259`, `spec/03-ownership.md:20`), however deep,
  through declaration chains, fixed arrays, and generic instances. Moves, copies, drops, and the
  emitted signature of a `borrow` parameter follow that answer (AR-6, AR-18).
- [ ] **FR-2 Sizes in dependency order (#170).** Every array extent that uses `sizeof` or a
  constant folds against the final size of the types it names, whatever the declaration order. A
  `sizeof` cycle reports E10224 (AR-8).
- [ ] **FR-3 Exact sizes.** `sizeof`, `offsetof`, and the ABI size and alignment are computed at any
  depth (AR-6, AR-8).
- [ ] **FR-4 E11202 (spec ruling).** A type larger than the profile's `usize` can address reports
  E11202 once, at its declaration (AR-13).
- [ ] **FR-5 E10228 (spec ruling).** A struct that contains itself by value with the same type
  reports E10228 once per cycle; a by-value cycle whose type arguments grow reports E10305 once per
  cycle (AR-11, AR-27).
- [ ] **FR-6 Type-stage reachability.** The overlay check (E10207), the `Box` element rules
  (E10227, E10207, E10306), and polymorphic recursion give exact answers at any depth and never hang
  (#168; AR-6, AR-12).
- [ ] **FR-7 Ownership-stage facts.** The borrow predicates, the raw-pointer search, and the
  view-carrier walks give exact answers at any depth (AR-9, AR-10).
- [ ] **FR-8 Emitter facts (#162).** The store-order walks, `stores_view_storage`, and the drop
  decisions are answered from the engine in linear time (AR-6).
- [ ] **FR-9 Drop code size.** Emitted drop code is linear in the size of the type graph; existing
  programs emit byte-identical C (AR-7, AR-21).
- [ ] **FR-10 W10004.** The 68000 stack-frame warning uses exact sizes and skips only a local whose
  size is unknown (AR-16).
- [ ] **FR-11 Enum backing.** An invalid enum backing (E10211) never drives a size walk (AR-23).
- [ ] **FR-12 Bounded stack.** No walk recurses in proportion to a declaration chain; the remaining
  recursion is over a single written or instance type, bounded by the 64-level written-type and
  96-level instance limits (AR-6, AR-15).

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
- Facts and sizes are computed in time linear in the declaration graph plus the instances reached;
  a concrete type is answered in time linear in its term (AR-6, AR-14).
- Timed cases pass under the existing 10 s bound at sizes where exponential or quadratic work would
  take far longer (AR-14; 07 §Timing).

### Compatibility
- Emitted C is byte-identical to the base for every program in the spec corpus, `examples/`, and
  `benchmarks/` on all four profiles; any other change is one of the intended changes AR-21 lists
  and is pinned (AR-21).
- `TypeTable::duplicable(ty)` and the other public signatures stay (AR-6).

### Security
- No accepted program leaks, frees twice, or reads freed storage because of a type's depth
  (FR-1, FR-7, FR-8).
- No source makes `clc`, `clorraine`, or `clorraine-lsp` hang or overflow its stack through a type
  walk (FR-6, FR-12).

## Scope Decisions

| Decision | Chosen | AR Ref |
|---|---|---|
| Scope | Every recursive type walk that answers wrongly, is super-linear, or is unbounded | AR-5 |
| Architecture | One type-facts engine | AR-6 |
| Drop code | Helpers above a threshold | AR-7 |
| #170 | An early phase | AR-8 |
| Borrow predicates | Onto the engine | AR-9 |
| Raw-pointer search | Uncapped | AR-10 |
| By-value cycles | E10228 (same type), E10305 (growing) | AR-11, AR-27 |
| Polymorphic recursion | Accepted until used | AR-12 |
| Oversized types | E11202 | AR-13 |
| Proof of linearity | Counters and timed cases | AR-14 |
| Stack | Margin test, no new limit | AR-15 |
| W10004 | Exact sizes; skip only the unknown local | AR-16 |
| Gates | check + asan + emission diff per phase; verify at the end | AR-4 |

## Acceptance Criteria

1. [ ] FR-1..FR-12 met, each proven by its ST cases in [07](07-testing-strategy.md).
2. [ ] Every non-guard ST case failed before its fix (red phase recorded per phase).
3. [ ] The base/head emitted-C diff is empty for the corpus, examples, and benchmarks on all four
       profiles, and the forced-helper legs pass (AR-7, AR-21).
4. [ ] `make check`, `make asan`, and the emission diff pass per phase; `make verify` at the end.
5. [ ] Documentation updated (AR-25); known limitations re-evaluated in every phase.
