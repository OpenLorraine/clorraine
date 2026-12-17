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
spike as the pre-plan budget, and Phase 6 re-measures the actual G3 compiler with `make bench` /
`make bench-compare`.

## Baseline and issue snapshot

_(Recorded during Phase 1 execution; see `02-current-state.md` for the baseline snapshot and
`99-execution-plan.md` for the checkpoint tasks.)_
