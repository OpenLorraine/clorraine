# Bounds, docs, and gates: Deep type walks

> **Document**: 03-07-bounds-docs-gates.md
> **Parent**: [Index](00-index.md)

## Stack bound (FR-12, AR-15)

- After Phases 1-6 no walk recurses along a declaration chain:
  - the size and facts engines, the cycle and growth checks, the witnesses, the drop-cost pass, and
    the struct order use worklists, explicit stacks, and iterative component passes (03-01, 03-02,
    03-06);
  - drop emission recurses only through types without a helper, whose depth is bounded by the
    threshold D (03-06).
- The remaining recursion therefore has two bounds: a fold over a single written or instance type
  term, bounded by the 64-level written-type and 96-level instance limits; and inline drop emission,
  bounded by D.
- The margin test `should_compile_the_worst_constructs_at_the_limit_on_a_quarter_of_the_stack`
  (`compiler/tests/front_end_limits_impl_test.rs:172-197`, an implementation test that runs
  `clc::driver::run` to emitted C in-process) gains these shapes:
  - a 100,000-struct chain with a `String` leaf, a `take` parameter, and a `pass<T>` call (this is
    FR-12's proof for the 100,000 chain; the former spec case ST-15 is retired into it, because a
    child `clc` run on the base already takes about 28 s and would need its own bound);
  - the same chain with names that sort against its dependency order (AR-29);
  - a 4-ary `Box` tree;
  - a 24-level diamond;
  - a 20,000-struct `Box` ring;
  - `W^95<String>`, built by inference (07 §Fixtures).

  It runs the chains, the ring, the tree, and the diamond on 1/64 of the compiler stack (8 MiB) and `W^95` on a quarter (128 MiB) (amended by the Phase 7 review, RV-703: a chain walk that recursed needed 33 MB, which a quarter would not catch).
- The §23 stack statement in `docs/known-limitations.md` and its site row are restated to name both
  bounds: the parser's nesting and the instance limits, and the drop-helper depth.

## Proof of linear time (AR-14)

- **Work counters.** A `#[cfg(test)]` counter on each `TypeFacts` counts entry rises, field
  re-evaluations, and term folds (03-02). Unit tests in `types/facts` assert that the count is linear
  in:
  - chain length: n and 2n give at most 2.2× the count;
  - diamond depth;
  - `Box` ring size (a large strongly connected component);
  - `W^n` depth;
  - tree fan-out.
- **Timed spec cases.** Each runs under the existing 10 s `COMPILER_TIMEOUT`, at a size where the
  base takes far longer (07 §Timing).
- **Long chains.** ST-14 (a 20,000-struct chain) runs under its own `LONG_CHAIN_TIMEOUT` of 60 s,
  stated with its reason in the suite: the base takes about 5.5 s and the host varies about ±2×.
  The 100,000-struct chain is proven by the margin test above. ASan and m68k builds use at most 500
  levels (AR-14).
- **Benchmark entry.** `tools/perf/compile_time.py` gains the shapes for `make bench-compile`: a
  5,000-struct chain, the same chain named against its dependency order, a 20-level diamond,
  `W^64<String>` built by inference, a binary tree, and a 5,000-struct `Box` ring.

### Measured (task 7.2.1, `make bench-compile`, release `clc`, median of 5 runs, 2026-12-03)

| Workload | Median wall | Median CPU | Peak RSS |
|---|---|---|---|
| `generated/deep-chain-5000` | 228.1 ms | 226.7 ms | 37,260 KB |
| `generated/deep-chain-reversed-5000` | 225.5 ms | 221.7 ms | 37,188 KB |
| `generated/deep-diamond-20` | 5.8 ms | 5.1 ms | 18,188 KB |
| `generated/deep-wrapped-64` | 666.9 ms | 665.9 ms | 18,240 KB |
| `generated/deep-tree-2` | 4.0 ms | 3.3 ms | 18,188 KB |
| `generated/deep-ring-5000` | 260.7 ms | 258.4 ms | 50,312 KB |

The reverse-named chain costs the same as the chain named in dependency order (the linear struct
order). The ring became linear in this phase: `Monomorphization::record_box` kept its elements in a
list it scanned for each new one, so a debug build took 16.7 s for 20,000 structs (5.4 s with a set,
and 1.3 / 2.6 / 5.2 / 10.9 s for 5,000 / 10,000 / 20,000 / 40,000 ring declarations).

## Docs (AR-25)

Each phase updates the docs its change touches, in the same commit (AGENTS.md prime directive).

| Artifact | Content | Phase |
|---|---|---|
| `CHANGELOG.md` `[Unreleased]` | **Changed:** deep copy then use reports E10020; a deep owned module-level `let` reports E11106; the hook-callback ABI check rejects a deep owned struct; deep overlay E10207; E10228 (and a cycle through a type argument moves from E10305 to E10228); E11202 above 2^31 − 1 bytes; a `sizeof` cycle reports E10224 instead of E10226; new W10004 warnings; the emitted pointer form of a deep `borrow` parameter; owners of deep view-free types released at statement end. **Fixed:** #161, #162, #168, #170 (struct fields, globals, enum members, signatures), #171 (the quadratic struct order), #172 (2-4 GiB types now E11202), #173 (the by-value cycle crash), #174 (deep overlays, deep `sizeof`, diamonds, branching chains, the polymorphic hangs), drop-code size. The existing deep-generic entry is merged | each |
| `docs/known-limitations.md` | §24 rows for #161, #162, and the borrow cutoff removed; the §8 rows for #168, #170, #171, #172, and #173 removed by the phase that fixes each (3, 1, 6, 1, 2), and the #174 row narrowed by each phase that fixes one of its items (1, 2, 3, 5) and removed in 6; the §23 sentence on #173 removed in 2; §23 stack statement restated; a row for drop-helper names next to the `Box` helper row (§7); a row for the per-query instance budget of a `sizeof` (E10224); any limit the phases expose | each |
| `site/guide/known-limitations.md` | The matching summary rows | each |
| `spec/` | `07-structs.md` §10 STR-26 (the opening sentence unchanged; #175) and the §11 table row; `14-diagnostics.md` rows E10228 and E11202; `15-profiles.md` target-size sentence, a rule row, and the §5 table row; goldens `E10228_struct_contains_itself.clo`, `E11202_type_too_large.clo` | 1, 2 |
| `site/language/profiles.md` | E11202 in the profile diagnostics list | 1 |
| Code comments | Stale "depth-limited" docs, the inverted unit test (`types/table.rs:1229-1246`), and `borrow.rs:131-135` replaced | 2, 4 |
| `AGENTS.md` | Layout row for `types/facts`; the `make drop-helpers` leg in the command table and in `make verify`'s list | 6, 7 |

## Gates (AR-4)

| Level | Command |
|---|---|
| Task verify | `make -C docker exec CMD="cargo test --test deep_type_walks_spec_test --test deep_type_walks_impl_test --test compile_fail_spec_test --test stage_spec_test"` plus the suites a task names (both `deep_type_walks` suites exist from task 1.1.1) |
| Phase gate | `make check`, `make asan`, and the base/head emitted-C diff over the emission set (01 §Compatibility; empty, or only its intended changes, pinned); from Phase 6, also `make drop-helpers` |
| Plan gate | `make verify` (which includes `make drop-helpers` from Phase 6) |

## Reviews (AR-18, AGENTS.md "Phase-review dispatch")

| Phase | Reviewers |
|---|---|
| 1 Sizes and layout | Correctness reviewer, memory-safety auditor (emitted extents, W10004), emission-integrity auditor, semantics-reviewer (spec rulings) |
| 2 Facts engine and duplicability | Correctness, memory-safety, emission-integrity, semantics (spec/17 ABI lens: borrow-parameter signature) |
| 3 Type-stage facts | Correctness, memory-safety (the ownership-stage audit at `own.rs:599-660`), emission-integrity, semantics |
| 4 Ownership-stage facts | Correctness, memory-safety, emission-integrity, semantics |
| 5 Emitter facts | Correctness, memory-safety, emission-integrity, semantics (store order is evaluation order) |
| 6 Drop helpers and struct order | Correctness, memory-safety, emission-integrity, semantics (spec/17 lens on emitted drops) |
| 7 Bounds and close-out | Correctness reviewer |

## Issue close-out (Phase 7, owner approval required)

After the phase commits are on `origin/main`, and with commit-citing comments:
- close #161, #162, #168, #170, #171, #172, #173, and #174 (#171-#174 filed by the preflight);
- #175 (the wording of spec 07 §10) is the owner's question and is not closed by the plan;
- record on #147 that the emitter's type walks now read engine facts.

#169, #167, and the other open issues stay open.