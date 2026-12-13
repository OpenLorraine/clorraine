# Benchmark Suite

These are tooling fixtures, not frozen-specification goldens. Each directory
holds `program.clo`, `expected-output.txt`, and `README.md`. `calibration` is a
startup-only program; the other eight are scored.

Run the suite inside the pinned SDK container:

```sh
make bench           # full trace, writes build/perf/head.json
make bench-fast      # no trace, writes build/perf/head-fast.json
make bench-base COMMIT=<recorded>
make bench-compare   # base.json vs head.json
make bench-flags     # same-compiler old-vs-shipped size/runtime audit
```

The harness is `tools/perf/bench.py`. It emits each program with `clc`, builds
host and m68k artifacts with the shipped release flags, runs them, and records
emitted-C size, section sizes, the linked file size (`m68k_release_bytes`),
host time, and the m68k dynamic instruction count. It also links the same
hosted-amiga C with the SDK's vbcc (`vc +aos68k -c99 -O2 -cpu=68000`, with
`-lamiga -lmieee`) and records that binary's sections as `vbcc_release`; the
vbcc binary is measured, not run.

Compiler throughput is measured separately by `tools/perf/compile_time.py`:
`make bench-compile` records release `clc` wall time and peak RSS over the spec
corpus, these benchmark sources, the largest Amiga examples, and deterministic
generated inputs. Its `compare` command prints the base/head table and can
enforce a regression limit. The compile-time numbers are not part of the scored
runtime gate. The benchmark checksums use
fixed-width integers so the same expected output is valid on the 64-bit host
and the 32-bit target.

The scored comparison is the regression guard: both the base and head compiler
are measured with the current shipped flags, and the compare gate enforces
output equality plus the 1% net-instruction and `.text` limits, and the 1%
limit on each program's linked vbcc `.text` (10,000 bytes may grow to 10,100,
not 10,101). Emitted-C and
file-size changes are recorded but are advisory in that gate; the independent
base/head emitted-C diff is the emission proof. The size attribution comes from
`make bench-flags`, which builds the same `clc` emission with the old, GC-only,
and shipped flag sets and asserts the size/runtime floors.

| Program | Shape |
|---|---|
| `calibration` | fixed console path; its instruction count is subtracted |
| `sieve` | 8,192-slot `u8` fill, module `const` loop bound, nested bounds checks |
| `matrix` | 32x32 fixed array, row parameter, nested indexing, helper calls |
| `strings` | template-built Strings, `str` views, byte access, formatting |
| `moves` | struct with a fixed-array field, generic identity, one String move |
| `lookup` | 4,096-entry `i32` sine table, one scan, module-level constant table startup |
| `local-table` | 256-entry `i32` sine table declared inside a function, one scan |
| `text-scan` | fixed command line scanned 64 times, `str` indexing, enum dispatch, struct return |
| `container` | 1,024 structs pushed through `Array<Point>`, four scans through `get(i)[0]` |

Each result document records the vbcc toolchain identity (`toolchain.vbcc`,
the SHA-256 of `vc`, `vbccm68k`, `vasmm68k_mot`, `vlink`, and the `aos68k`
configuration) and the vbcc flags (`flags.vbcc_release`). The comparison
refuses two documents whose identity or flags differ, and rejects a document
in which either is missing or `unknown`, as documents written before the vbcc
guard are. Regenerate both sides with the current harness in the SDK
container: `make bench-base COMMIT=<base>`, then `make bench`, then
`make bench-compare`.

Changing a workload requires a new committed baseline. The `lookup` baseline
is in `plans/constant-array-initializer/05-findings.md`; the `local-table`
baseline is in `plans/constant-array-residuals/05-findings.md`; the
`text-scan` and `container` baselines are in
`plans/real-workload-audit/99-execution-plan.md`; the earlier suite baseline is
in `plans/generated-c-optimization/05-findings.md`.
