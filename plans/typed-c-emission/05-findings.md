# Findings: Typed C emission and `clc-ir` (G4)

> **Parent**: [Index](00-index.md)
> **CodeOps Artifact Schema**: 1

Review rulings, red records, baselines and issue dispositions recorded during execution.

## Review findings

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|

## Phase 1: baseline, red specifications and proof tools

### Red record (1.1.3)

`cargo test --test typed_c_emission_spec_test` at `304263dd` plus the new suite: 9 passed, 19 held. With `--ignored`: 0 passed, 19 failed. Each held case fails for its own reason:

| Case | Failure today |
|---|---|
| ST-09, ST-10 (2), ST-12 | host GCC: `parameter names (without types) in function declaration` |
| ST-11 | host GCC: `unknown type name 'ClSlice_u8'` |
| ST-37 | host GCC: `array type has incomplete element type 'ClB'` |
| ST-14 (2), ST-38 | host GCC: `'ClW__u8'`, `'ClB__u8'` undeclared |
| ST-15 | host GCC: `passing argument 1 of 'cl_app_Write'` |
| ST-19 | host GCC: implicit declaration of `cl_other_main` |
| ST-43 | host GCC: implicit declaration of `cl_cl_box_alloc__i32__i32` |
| ST-20 | host GCC: `missing braces around initializer` |
| ST-21 | host GCC: `'ClT' undeclared` |
| ST-22 (2) | host builds and runs; m68k GCC: pointer from integer without a cast |
| ST-23 | host GCC: `trigraph ??= converted to #` |
| ST-24 | host GCC: `dereferencing 'void *' pointer` |
| ST-25 | the body's directives are 4, 5 instead of 4, 5, 4 |

Green controls: ST-07, ST-26, ST-27, ST-28, ST-32, ST-39, ST-40, ST-44, and the ST-38 program `F`, for which only the time limit and the exit status are specified. They also pass with `RDC_ASAN=1`.

Every running case is built with m68k GCC as well as host GCC, because AGENTS.md requires emitted C to pass both.

### Baseline (1.2.1)

- **G4 baseline commit:** `8e3204e1` (the compiler, standard library and runtime are those of `69c92535`). Every `make emission-diff` of phases 2 to 7 uses it.
- **Fallback release cut:** `5c795872`. `make verify` passed on its compiler tree at G3's close (`plans/anf-lowering/05-findings.md`, task 6.3.1); later commits before G4 change only documents, agents and tests.
- **Issue snapshot, 2026-12-22:** 129 open issues. All 30 rows of the G4 batch named in 01 are open, and so are #344, #346 to #353 and #340.
- **`make bench-base COMMIT=8e3204e1`:** kept as `build/perf/g4/base.json` and `build/perf/g4/base-clc`; the documents that were there before are in `build/perf/pre-g4/`.

| Program | Net instructions | GCC release `.text` | vbcc linked `.text` |
|---|---:|---:|---:|
| container | 64,825 | 7,188 | 85,240 |
| local-table | 2,828 | 7,700 | 85,756 |
| lookup | 8,684 | 23,016 | 100,024 |
| matrix | 9,278 | 6,724 | 88,056 |
| moves | 44,543 | 6,812 | 84,240 |
| sieve | 1,040,000 | 6,944 | 92,088 |
| strings | 995,912 | 7,104 | 84,124 |
| text-scan | 375,212 | 7,260 | 84,876 |

- **`make bench-compile`** (release `clc`, sha256 `4d35a269…5e3c`): kept as `build/perf/g4/compile-baseline.json`.

| Workload | Median ms | CPU ms | Peak RSS KB |
|---|---:|---:|---:|
| benchmark/calibration | 7.2 | 5.4 | 17,444 |
| benchmark/container | 14.4 | 12.0 | 17,444 |
| benchmark/local-table | 8.5 | 7.6 | 17,392 |
| benchmark/lookup | 71.9 | 67.2 | 18,140 |
| benchmark/matrix | 9.5 | 8.3 | 17,444 |
| benchmark/moves | 10.1 | 8.5 | 17,392 |
| benchmark/sieve | 15.7 | 13.9 | 17,444 |
| benchmark/strings | 11.4 | 8.4 | 17,444 |
| benchmark/text-scan | 11.2 | 9.6 | 17,444 |
| corpus | 679.4 | 502.0 | 17,444 |
| generated/calls-4000 | 331.3 | 329.4 | 73,688 |
| generated/deep-chain-5000 | 302.2 | 280.0 | 37,820 |
| generated/deep-chain-reversed-5000 | 298.0 | 272.5 | 37,984 |
| generated/deep-diamond-20 | 9.3 | 5.8 | 18,240 |
| generated/deep-ring-5000 | 389.6 | 376.3 | 58,208 |
| generated/deep-tree-2 | 4.6 | 3.7 | 18,240 |
| generated/deep-wrapped-64 | 601.3 | 555.9 | 23,352 |
| generated/functions-1000 | 114.2 | 99.3 | 34,772 |
| generated/functions-2000 | 202.1 | 195.1 | 60,584 |
| generated/functions-4000 | 428.9 | 379.8 | 110,292 |
| generated/functions-8000 | 762.7 | 757.7 | 211,460 |
| generated/locals-4000 | 542.0 | 517.2 | 62,676 |
| generated/mixed-4000 | 1136.4 | 1060.2 | 177,264 |
| generated/statements-4000 | 142.9 | 140.5 | 44,556 |
| real/boing | 44.8 | 39.2 | 17,444 |
| real/exec-demo | 50.4 | 47.2 | 17,448 |
| real/gui | 47.5 | 43.7 | 17,448 |
| real/imageviewer | 101.1 | 96.1 | 20,992 |
| real/services | 14.7 | 13.5 | 17,452 |
| real/workbench | 38.9 | 36.8 | 17,452 |

- **512-wrapper workload** (the generator of `plans/single-drop-authority/05-findings.md`, kept as `build/perf/g4/g2cost.py`): median 4,145 ms, CPU 4,019 ms, peak RSS 647,104 KB, emitted C sha256 `c75c0ae3…e8dd`, program exit 0.
