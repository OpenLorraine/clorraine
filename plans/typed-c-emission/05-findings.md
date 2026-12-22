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
