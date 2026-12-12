# Measurements (AR-07, AR-08)

## Target guard

Use `tools/perf/bench.py`'s existing checked argument-vector build and
`size_sections` path. Link the same hosted-amiga C with the SDK's `vc`
configuration and flags from `docker/scripts/bench-shape.sh:29–36,53–54`
and `-lamiga -lmieee`. Record the compiler identity, flags and linked
`vbcc_release.text` bytes. Match the vbcc toolchain, not `clc` hashes.
Record `toolchain.vbcc` (fingerprint the SDK driver, compiler, assembler,
linker and target configuration; `vc -h` is only a banner) and
`flags.vbcc_release` including the target and link libraries. Require
known, nonempty strings on both sides, even if the missing values match.
Keep this identity local to benchmark runs: `compile_time.py:523` and
`flag_audit.py:351` also use `toolchain()` but do not build with vbcc.
Validate a positive integer, reject booleans,
and report both sides. Calibration remains a trace overhead control.
Do not change `--require ...:text` (GCC) or dilute the GCC and instruction
checks. Compare integer products `100 * head > 101 * base` per fixture.

Keep schema 1 with the additional result field. Comparing older documents
without the metric must fail with a regeneration instruction even if both
lack it. Same harness and flags on both sides: `make bench-base COMMIT=<base>`,
`make bench`, `make bench-compare`. Rebuild both on toolchain drift.
Old results remain readable by their old harness; no in-place backfill.
Existing `bench-fast` still skips tracing. ST-01.

## Compiler cost

Before compiler changes, build release `clc` in the SDK and record its hash,
commit and `make bench-compile` output. Save the baseline separately: the
target overwrites `build/perf/compile-head.json`. Use matching builds and
`tools/perf/compile_time.py compare` without a threshold at close-out.
For a separate workload generate 512 distinct wrappers alternating one
`String` and one `i32` field. Pass each through the same `take` generic
with 64 consecutive transfers and an integer return. Compile to C rather
than analyze only. Check successful exits and equal output first. Use
`compile_time.compile_record` in scratch for five runs per compiler, same
source path, host profile and output path. Call `require_success` on each
record. Save the exact generator, source SHA-256, profile, wall time and peak RSS with
units. Time a warm `cargo test --workspace` in the same SDK before and
after with no other intensive job running. Record test counts and failures.
Compiler time and RSS have no threshold. ST-13.
