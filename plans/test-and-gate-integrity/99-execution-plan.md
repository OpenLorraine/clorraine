# Task T-09.5: Test and gate integrity (#47, R8)

> **Type**: Task (lightweight) · **CodeOps Artifact Schema**: 1
> **Progress**: 6/6 tasks (100%)
> **Reasoning**: medium — harness and gate changes; no compiler change
> **Release**: v1.5.0 milestone (Committed); scope per the release index: R8 fuzzer generators for calls, owned values, generics, module data, and identifiers; behavioural gates

## Objective

Make the differential fuzzer reach the shapes where defects recur, with an
oracle for their effects, and close the remaining weak-assertion gaps the
assessment found (ASM-WS8-001, ASM-WS8-002, ASM-WS0-001).

**Smallest viable design:**

- Six new generator families in `tools/fuzz/fuzz.py`, each returning its
  program and the stdout its effects must produce: effectful call arguments
  (source order), `defer` and owned `String` moves (scope-end order, no double
  release), generics at several instances, module-level data in dependency
  order, C keyword and library names as Clorraine names, and capture-less and
  inline capturing lambdas. Generated cases are checked against the oracle on
  host and under ASan/UBSan, and the m68k leg against the host.
- Behavioural gates (ASM-WS8-002 B/C rows): most were closed by the shim
  protocol work (run-fault leak detection, palette-checked goldens, gadget
  checks, card-twice, pointer/menu crops); `defer` order is now asserted by the
  `_drops` family's stdout, and its owned value's single release by ASan; the fault-cleanup walker adds the directory lock identity
  and every case starts in `SYS:S`.
- The flag audit floors data-dominated host benchmarks (`lookup`) on `.text`
  (ASM-WS0-001).
- ASM-WS8-004's structural part (host-sanitized shim helpers, UBSan for every
  ASan suite) is issue #239.

## Tasks

- [x] 1.1 Generators with oracles + unit tests ✅ 6 families; fuzzer unit suite 32/32; host sweep seeds 0–160 × 6 families accepted, strict-C clean, oracle-equal; found #238 (a user `Write` captures `std.io`'s ffi call), names `Open`/`Read`/`Write`/`Close` held out until it is fixed
- [x] 1.2 `fuzz-smoke` matrix green with the new families ✅ cases=28 host=28 sanitizer=16 target=16 failures=0
- [x] 1.3 Flag-audit floor for data-dominated host benchmarks ✅ perf harness 105/105 with a new case
- [x] 1.4 Fault-cleanup walker: lock identity, cases from `SYS:S` ✅ walker builds -Werror for nix13; proven by `sdk-a500-fault-cleanup` in the release gate
- [x] 2.1 Gate (`make gate`, selects `verify` through the A500 gate) and review ✅ correctness review minors RV-006/RV-007 fixed; `make verify` passed on d841b553 (A500 fault-cleanup with the lock-identity walker)
- [x] 2.2 Close #47 with the finding map; #239 carries ASM-WS8-004's structural part ✅ closed 2026-12-08

**Verify**: `make gate BASE=<task baseline tree>`; `make fuzz-smoke`; `make bench-test`

## Final review (d84c2883)

| Finding | Severity | Disposition |
|---|---|---|
| Correctness RV-006: the identifier family's struct name never collided with C | minor | The struct is named with the drawn C name itself |
| Correctness RV-007: with 12 families the smoke sanitizer/target seeds missed `_drops`, `_narrow`, `_float`, and four new families | minor | Smoke adds the first seed of every family on all three legs (`family_representatives`); a unit test asserts every family reaches both; the plan's "drop order asserted" claim is narrowed to the `defer` order visible in stdout |

