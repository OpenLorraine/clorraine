# Testing Strategy: v1.5.0 Candidate Fixes

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

Every ST case below is a behavior the fix owes; each must fail on the base tree before its fix
(red phase), except the controls, which pass on the base and guard what must not change: ST-3
(the base already reports `E10229`), ST-4 and the `u32, u32, u32` half of ST-5 (accepted at the
base), the outside-`unsafe` halves of ST-13 and ST-14, ST-16, ST-19, ST-20, the `Makefile` case
of ST-22, and the unchanged-capture half of ST-26. Coverage targets follow the project's practice: every changed checker path has a
spec case and, where it adds a helper, an impl case.

- Test names state behavior: `should_<expected>_when_<condition>`.
- Compiler cases run `clc` on a source and compare the exit code and the first diagnostic lines;
  accepted programs are also built with `cc -std=c99 -Wall -Wextra -Werror` and run.
- End-to-end: the FS-UAE gates in the close-out `make verify` (the corpus, the A500 GUI gate).

## Test Slices & Groups

N/A — full verify only (no test map). Task verify uses the named suites; phase gates use
`make gate BASE=<phase baseline tree>` (AR-15).

## 🚨 Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

> Derived from the issues, the spec, and the register; the expected reports are what each form's
> concrete or module-local twin reports at 8834ef36 (02 §Existing Implementation). IMMUTABLE
> ORACLE: if the implementation differs, the implementation is wrong. In-code comments quote the
> behavior in plain language, never these IDs.

### `case` labels (#233, #234)

| # | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-1 | `switch (n)` with `n: u8` and `case ~0:`; separately `case 200 + 100:` | exit 1; `error E10200: cannot convert 'i32' to 'u8' implicitly` at each label; no C written | #234, AR-7 |
| ST-2 | `const K: u8 = 200;` and `switch (n)` with `n: i8` and `case K:` | exit 1; `error E10200: cannot convert 'u8' to 'i8' implicitly` at `K` | #233, AR-7 |
| ST-3 | `const K: i16 = 1;` and `switch (n)` with `n: i32`, `case 1:` then `case K:` | exit 1; `error E10229: duplicate case value 1` at the second label (control: the base reports the same) | AR-7, spec 05 §10 |
| ST-4 | `switch (n)` with `n: u16` and `case K:` where `const K: u8 = 7`, `n = 7`; and the `string-parser` corpus | accepted; strict C builds; prints the `case K:` branch's line; the corpus output is unchanged | AR-7 (widening converts implicitly) |

### Generic parity (#224, #229, #231, #237)

| # | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-5 | `func lt<T, U, V>(x: T, y: U, z: V): bool { return (x + y) < z; }` called with `u32, u32, i32` | exit 1; `error E10200: cannot convert 'u32' to 'i32' implicitly` at `(x + y)`; with `u32, u32, u32` it is accepted, builds strict, and prints `true` for `1, 2, 4` | #224, AR-12 |
| ST-6 | `func sw<T>(x: T)` switching with `case 1:` and `case 257:`, called with a `u8` | exit 1; `error E10202: literal does not fit 'u8'` at `257` | #229, AR-12 |
| ST-7 | `func sx<T>(x: T)` switching with `case -1:` and `case 0xFFFFFFFF:`, called with a `u32` | exit 1; `error E10202: literal does not fit 'u32'` at `-1` | #229, AR-12 |
| ST-8 | `func t<T>(x: T): bool { return x == - -0xFFFFFFFF; }` called with `-1.0` | exit 1; exactly one `error E10202: literal does not fit 'i32'` at the inner `-0xFFFFFFFF` | #231, AR-12 |
| ST-9 | `struct C { v: f64; }`, `func a<U>(c: U): bool { return c.v < -0xFFFFFFFF; }` called with `C { v: 2.5 }`; also `-0b11111111111111111111111111111111` | exit 1; exactly one error per program: `error E10202: literal does not fit 'i32'` at the literal; no `E10200` at `c.v` | #237, AR-12 |

### Imported names (#230, #232)

| # | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-10 | `lib.clo`: `export enum Color: u8 { red, green }`; `main.clo`: `import { Color } from lib;` then `let i = Color.len();`, and in a second program `let j = lib.Color.len();` | exit 1; `error E10200: len is not defined for 'Color'` at the call, for each program | #230, AR-12 |
| ST-11 | the same `lib`; `main.clo` imports `Color` and writes `let c = Color.blue;` | exit 1; `error E10212: 'blue' is not a member of 'Color'` | #230 (comment), AR-12 |
| ST-12 | `import { Box } from std.mem;` then `let b = Box;` | exit 1; `error E10219: 'Box' is a type, not a value` | #232, AR-12 |

### Unsafe pointer arithmetic (#235, #236)

| # | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-13 | `let a: i32[3] = [10, 20, 30]; let p: raw i32 = unsafe raw i32(&a[0]); unsafe { p += 1; }` then print `unsafe p[0]`; and the same `p += 1;` outside `unsafe` | the first is accepted, builds strict, and prints `20` (one element step); its emitted store statement is the one the `unsafe { p = p + 1; }` twin emits; the second reports `error E10602: pointer arithmetic requires 'unsafe'` | #235, AR-13, spec 04 §4 §7 |
| ST-14 | `func f<T>(x: T, n: i32): T { unsafe { return x + n; } }` called with a `raw i32` into `[10, 20, 30]` and `n = 2`; and `struct W<T> { v: T; }` with `unsafe { return c.v + x; }` at `W<raw i32>` | both accepted, build strict, and print `30` through the returned pointer, as the concrete twins do; the same bodies without `unsafe` report `error E10602` | #236, AR-13; **deferred by AR-21** (ignored until the emission changes) |

### Header macros (#240)

| # | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-15 | `ffi execmem { func AvailMem(requirements: u32): u32; }` in module `probe.av`, `--profile hosted-amiga` | exit 1; `error E11101: duplicate declaration of 'AvailMem' in module 'probe.av'` at `AvailMem`, help naming the header macro; no C written | #240, AR-3, AR-6 |
| ST-16 | a user `ffi` binding to a name no header defines (`func clorraineProbeHelper(n: i32): i32;`), on `host` and `hosted-amiga`; and the ST-15 module (`AvailMem`) on `host` | the checker accepts each (exit 0, C written; the binding itself is the user's to link): a name listed only for other profiles is not rejected | AR-6, 03-02 (only the compiling profile's header macros are rejected; header prototypes with another C type are #243, out of scope) |
| ST-17 | `compiler/src/codegen/c_macros.txt` | contains `AvailMem` tagged `hosted-amiga` and `hosted-amiga-13`; does not contain `abs` for `host`; is sorted bytewise by name; every function-like macro each SDK leg's unit `-dM` reports is listed with that leg's profile (the C-name integrity suite) | AR-6, 03-02 |

### Read errors (#66)

| # | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-18 | host: `openFile` on a directory with `MODE_OLDFILE`, then `readFile` into an 8-byte buffer | prints `-1` | #66, AR-8 |
| ST-19 | host: a 5-byte file read with an 8-byte buffer twice | prints `5` then `0` | AR-8 |
| ST-20 | the `file-copier` corpus on host and hosted-amiga | output unchanged | AR-8 (callers stop on `<= 0`) |

### Tooling (#241, #103, #194)

| # | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-21 | `gate.select(["docker/scripts/a1200-workbench-smoke.sh"])` | legs `["sdk-a1200-workbench"]` | #241, AR-9 |
| ST-22 | `fault-cleanup-walker.c`; `colorwheel-probe.c`; `rtg-smoke.sh`; `emulator.sh`; `Makefile` | `{sdk-a500-fault-cleanup, sdk-a600-services, sdk-a1200-workbench, sdk-a1200-addons}`; `{sdk-a1200-ks30-addons}`; `{sdk-a1200-rtg, sdk-a4000-rtg-piv}`; `{verify}`; `{check}` | AR-9, 03-04 §Gate table |
| ST-23 | every file in `docker/scripts/` | selects a leg through a rule other than the `check` fallback, or is on the test's explicit host-tool list (03-04 §Gate) | AR-9 |
| ST-24 | 400 compiles `vc +/opt/amiga/bin/vc.config -c99 -c` in the SDK image (one-off, recorded in the plan) | 0 failures | #103, AR-10 |
| ST-25 | the six vbcc invokers (03-04 §vbcc table) | each passes `+/opt/amiga/bin/vc.config` when it exists; no `No config file!` retry remains in them or in the assessment template; `spec/17-codegen.md` and `clorraine_driver_spec_test.rs` are byte-identical to the base | AR-10 |
| ST-26 | `examples/amiga/gui.clo`; `make sdk-a500-gui` | no literal `toCString(stringOf("…"))` call argument remains (the intentional `String` uses stay); the gate's capture, crops, and report line are unchanged | #194, AR-11 |

## Test Categories

### Specification Tests

| Test File | ST Cases Covered | Component |
| --------- | ---------------- | --------- |
| `compiler/tests/candidate_fixes_spec_test.rs` | ST-1..ST-16, ST-18, ST-19 | 03-01, 03-02, 03-03 |
| `compiler/tests/c_name_integrity_impl_test.rs` (new case) | ST-17 | 03-02 |
| corpus suites (`corpus_spec_test`, `make corpus-amiga`) | ST-20 | 03-03 |
| `tools/gate/tests/` | ST-21..ST-23 | 03-04 |
| `compiler/tests/candidate_fixes_impl_test.rs` | ST-25, ST-26 (source checks) | 03-04 |

### Implementation Tests

| Test File | Description | Priority |
| --------- | ----------- | -------- |
| `compiler/tests/candidate_fixes_impl_test.rs` | the label conversion helper's edge values (`i8` −128/127, `u32` max); nested negation folding; one report per generic site across two offending instances; the shims' `Read` pinned in source (`ferror`, `-1`) | High |

### End-to-End Tests

| Scenario | Steps | Expected Result |
| -------- | ----- | --------------- |
| Close-out | `make verify` | all FS-UAE gates pass, including `sdk-a500-gui` (ST-26) and the corpus (ST-20) |

## Verification Checklist
- [ ] ST-1..ST-26 defined with concrete expectations
- [ ] Every ST case traces to an issue, the spec, or an AR row
- [ ] Spec tests written before implementation and seen failing (red)
- [ ] All pass after implementation (green)
- [ ] Impl tests for the edges
- [ ] No regressions (`make gate` per phase; the close-out `make gate`, whose selection runs `asan` and `verify` once each)
