# Findings: A-normal-form lowering and move authority (G3)

> **Parent**: [Index](00-index.md)
> **CodeOps Artifact Schema**: 1

## AR-23 full-sequencing size spike (2026-12-17)

**Question.** How much m68k GCC and vbcc `.text` does full sequencing add to the eight scored benchmarks?
Today `own/sequencing.rs` pins an operand only when a later operand can observe or change it; G3
sequences every effectful subexpression into an IR temporary. The plan needs the worst-case size
cost before fixing the scope and task order.

**Method.** A temporary spike compiler was built from `9fcd32eb` with only
`own/sequencing.rs` changed: `pin_positions` returned `true` for every operand and
`literal_leaf_pins` returned `true` for every literal leaf. This pins every operand of every ordered
construct and every literal leaf — the upper-bound shape of full sequencing, exercised through the
existing lowering/exact C emission path. The source change was reverted immediately after copying
the spike binary (`build/tmp/ar23/clc-full`); no spike source is committed. Both compilers were run
with the shipped SDK harness inside the pinned container:

```
tools/perf/bench.py run --clc <compiler> --compiler-git 9fcd32eb... \
  --label ar23-{base,full} --no-trace --runs 1 --out build/perf/ar23-{base,full}.json
```

Baseline compiler sha256 `5de6e21c9b32cee0…`; spike compiler sha256 `26df86b656c1bc35…`.
All eight benchmark outputs matched baseline (`output_sha256` equal), so the spike changes code
shape only, not behavior.

| Benchmark | m68k GCC base | full | delta | % | vbcc base | full | delta | % |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| container | 7,188 | 7,208 | +20 | +0.28% | 85,048 | 85,244 | +196 | +0.23% |
| local-table | 7,700 | 7,700 | 0 | +0.00% | 85,712 | 85,800 | +88 | +0.10% |
| lookup | 23,016 | 23,016 | 0 | +0.00% | 99,980 | 100,068 | +88 | +0.09% |
| matrix | 6,724 | 6,772 | +48 | +0.71% | 87,960 | 88,348 | +388 | +0.44% |
| moves | 6,812 | 6,812 | 0 | +0.00% | 84,192 | 84,428 | +236 | +0.28% |
| sieve | 6,944 | 6,944 | 0 | +0.00% | 92,044 | 92,128 | +84 | +0.09% |
| strings | 7,104 | 7,104 | 0 | +0.00% | 84,076 | 84,280 | +204 | +0.24% |
| text-scan | 7,284 | 7,272 | -12 | -0.16% | 84,776 | 85,028 | +252 | +0.30% |
| **total** | **72,772** | **72,828** | **+56** | **+0.08%** | **703,788** | **705,324** | **+1,536** | **+0.22%** |

Emitted C (advisory) grew by ~36 KB over 3.56 MB across the suite (e.g. container +7,426 B), but the
linked compiler code size is covered by the 1% per-program guard with large margin. The spike's
worst-case sequencing cost is well inside the AR-05/AR-17 guard; it does not force a reduced
sequencing design. The plan keeps the 1% guard as a phase and acceptance check because the final
G3 emission may add guards/template/closure statements beyond this pin model.

**Decision recorded in the plan:** full sequencing proceeds as designed; `03-01` and `03-03` use the
spike as the pre-plan budget (a lower bound: it models operand pinning only, not the added
check/template/closure/intrinsic statements), Phase 3 records an early size signal/bench-shape
check with a contingency to reduce temps/blocks/helpers if a benchmark approaches the 1% guard,
and Phase 6 re-measures the actual G3 compiler with `make bench-base COMMIT=<plan baseline>`,
`make bench` and `make bench-compare` using matched toolchain/flags. `bench.py compare` enforces
the 1% guard per benchmark for output, instructions, GCC `.text` and vbcc `.text`; the totals in
this table are recorded as advisory.

## Preflight disposition notes (2026-12-17)

- **#110 re-batched:** `initializer_actions_spec_test` pins the known initializer leak
  (`an_unbound_borrow_inside_a_consumed_initializer_argument_keeps_its_known_leak` and
  `should_neither_adopt_nor_release_an_unbound_borrow_inside_a_consumed_argument`). Fixing it
  would require changing an immutable spec test under AR-12/AR-16, so G3 preserves the existing
  behavior and test; reopen when the owner rules. If module-initializer IR lowering would change
  this behavior, stop that change and record it for the owner.
- **#331:** the spec-derived expected output is already stored in `cleanup_shapes_runtime_spec_test.rs`;
  the fixed order is verified by the new ST-01 test. The existing `KNOWN_DEVIATIONS` marker and
  `initializer_actions_spec_test` are left untouched (removing the marker needs an owner ruling;
  no oracle expectation changes).
- **Output/behavior exceptions:** the listed spec-breaking programs with observable behavior/order
  corrections are #128, #129, #130, #132, #133, #134, #331 and the observable correction shapes of
  #306/#325–#329/#334, each with a test; #110 stays re-batched/preserved. All other goldens and
  spec-derived expectations are unchanged.
- **Issue snapshot count:** the 21 G3-table rows of
  `plans/single-drop-authority/05-findings.md` plus #128/#132/#133 from RD-03/known limitations =
  24 issues (plus #337); see `02-current-state.md` for the one-owner-phase disposition table.

## Baseline and issue snapshot

_(Recorded during Phase 1 execution; see `02-current-state.md` for the baseline snapshot and
`99-execution-plan.md` for the checkpoint tasks. Record the plan baseline commit SHA here when
Phase 1 starts; all phase `BASE=...` and `make bench-base COMMIT=...` commands use that commit.)_
