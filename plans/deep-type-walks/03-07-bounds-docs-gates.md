# Bounds, docs, and gates: Deep type walks

> **Document**: 03-07-bounds-docs-gates.md
> **Parent**: [Index](00-index.md)

## Stack bound (FR-12, AR-15)

- After Phases 1-6 no walk recurses along a declaration chain:
  - the size and facts engines use iterative component passes and explicit post-order stacks
    (03-01, 03-02);
  - drop emission recurses only through types without a helper, whose depth is bounded by D (03-06).
- The remaining recursion folds a single written or instance type term, bounded by the 64-level
  written-type and 96-level instance limits.
- The margin test `should_compile_the_worst_constructs_at_the_limit_on_a_quarter_of_the_stack`
  (`compiler/tests/front_end_limits_impl_test.rs:172-197`) gains these shapes:
  - a 100,000-struct chain with a `String` leaf, a `take` parameter, and a `pass<T>` call;
  - a 4-ary `Box` tree;
  - a 24-level diamond;
  - `W^95<String>`.

  It runs them on a quarter of the compiler stack (128 MiB).
- The §23 stack statement in `docs/known-limitations.md` and its site row are restated to name both
  bounds: the parser's nesting and the instance limits.

## Proof of linear time (AR-14)

- **Work counters.** A test-only counter in the engine counts summary evaluations and term folds.
  Impl tests assert that the count is linear in:
  - chain length: n and 2n give at most 2.2× the count;
  - diamond depth;
  - `W^n` depth;
  - tree fan-out.
- **Timed spec cases.** Each runs under the existing 10 s `COMPILER_TIMEOUT`, at a size where the
  base takes far longer (07 §Timing).
- **Emit-only long chains.** 20,000-struct chains are emit-only. ASan and m68k builds use at most
  500 levels (AR-14).
- **Benchmark entry.** `tools/perf/compile_time.py` gains the shapes for `make bench-compile`: a
  5,000-struct chain, a 20-level diamond, `W^64<String>`, and a binary tree.

## Docs (AR-25)

Each phase updates the docs its change touches, in the same commit (AGENTS.md prime directive).

| Artifact | Content | Phase |
|---|---|---|
| `CHANGELOG.md` `[Unreleased]` | **Changed:** deep copy then use reports E10020; deep overlay E10207; E10228; E11202; new W10004 warnings; the emitted pointer form of a deep `borrow` parameter. **Fixed:** #161, #162, #168, #170, the polymorphic hangs, the by-value cycle crash, drop-code size. The existing deep-generic entry is merged | each |
| `docs/known-limitations.md` | §24 rows for #161, #162, and the borrow cutoff removed; §23 stack statement restated; a row for drop-helper names next to the `Box` helper row (§7); any limit the phases expose | each |
| `site/guide/known-limitations.md` | The matching summary rows | each |
| `spec/` | `07-structs.md` §10 STR-26; `14-diagnostics.md` rows E10228 and E11202; `15-profiles.md` target-size sentence; goldens `E10228_struct_contains_itself.clo`, `E11202_type_too_large.clo` | 1, 2 |
| Code comments | Stale "depth-limited" docs, the inverted unit test (`types/table.rs:1229-1246`), and `borrow.rs:131-135` replaced | 2, 4 |
| `AGENTS.md` | Layout row for `types/facts`; the `make drop-helpers` leg in the command table and in `make verify`'s list | 6, 7 |

## Gates (AR-4)

| Level | Command |
|---|---|
| Task verify | `make -C docker exec CMD="cargo test --test deep_type_walks_spec_test --test deep_type_walks_impl_test --test compile_fail_spec_test --test stage_spec_test"` plus the suites a task names |
| Phase gate | `make check`, `make asan`, and the base/head emitted-C diff over the spec corpus, `examples/`, `benchmarks/`, and the stdlib on all four profiles (empty, or only AR-21's intended changes, pinned); from Phase 6, also `make drop-helpers` |
| Plan gate | `make verify` (which includes `make drop-helpers` from Phase 6) |

## Reviews (AR-18)

| Phase | Reviewers |
|---|---|
| 1 Sizes and layout | Correctness reviewer, semantics-reviewer (spec rulings), emission-integrity auditor |
| 2 Facts engine and duplicability | Correctness, semantics (spec/17 ABI lens: borrow-parameter signature), memory-safety auditor, emission-integrity auditor |
| 3 Type-stage facts | Correctness, semantics, emission-integrity |
| 4 Ownership-stage facts | Correctness, semantics, memory-safety, emission-integrity |
| 5 Emitter facts | Correctness, memory-safety, emission-integrity |
| 6 Drop helpers | Correctness, memory-safety, emission-integrity, semantics (spec/17 lens on emitted drops) |
| 7 Bounds and close-out | Correctness reviewer |

## Issue close-out (Phase 7, owner approval required)

After the phase commits are on `origin/main`, and with commit-citing comments:
- close #161, #162, #168, and #170;
- record on #147 that the emitter's type walks now read engine facts.

#169, #167, and the other open issues stay open.
