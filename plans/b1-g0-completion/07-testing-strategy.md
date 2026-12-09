# Testing Strategy: B1 + G0 Completion

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Coverage Goals

Every ST case fails on its phase baseline before its fix (red), except the controls, which pass on
the base and guard what must not change: the accepted halves of ST-3, ST-6, ST-10, ST-12; ST-17;
the `Makefile`/existing-selection cases of ST-14; ST-21's `spec/check.sh`; ST-29. Compiler cases run
`clc` and compare the exit code and the first diagnostic lines (code, message fragment, site);
accepted programs are built with `cc -std=c99 -Wall -Wextra -Werror` and run.

## Specification Test Cases (IMMUTABLE ORACLE)

Expected reports are what each form's module-local or concrete twin reports on `develop`
9f871fb1. In-code comments state behavior, never these IDs.

### Phase 1 — G0 (`compiler/tests/b1_g0_completion_spec_test.rs`, ST-11 in `c_name_integrity_impl_test.rs`)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-1 | `lib`: `export enum Color: u8 { red, green, blue }`; `import { Color } from lib;` then `let f: f64 = Color.blue;`, `let s: bool = Color.red;`, `return Color.blue;` from `func r(): i32`, an argument to `func t(x: u8)`, a struct-literal field of type `u8` | each: exit 1, the twin's `E10200 cannot convert 'Color' to '…' implicitly` at the member; no C | #258, AR-25 |
| ST-2 | the same import; `case Color.green:` on an `i32` scrutinee; `let n = Color.blue + 1;`; `println($"{Color.blue}");` | `E10200 'Color'→'i32'` at the label; the twin's `E10222` for `+`; the twin's `E10500` for the placeholder | #258, AR-25 |
| ST-3 | `case lib.Color.blue:` on a `Color` scrutinee; control: `let q = Color.green;` and `if (q == Color.green)` | the label is accepted, builds strict, selects its branch; the control is accepted and builds | #258, AR-42 |
| ST-4 | imported `Color` and `func name(c: Color): i32`; `Color.green.name()` | the module-local twin's reports (codes and order) | #244, AR-17 |
| ST-5 | `struct C { v: f64; }`, `func a<U>(c: U): bool { return c.v == - -0xFFFFFFFF; }` with `C { v: -1.0 }` | exactly one `E10202 literal does not fit 'i32'` at the inner `-0xFFFFFFFF` | #246, AR-26 |
| ST-6 | `switch` on an `f64`, a `str`, a struct, a `raw u8`; a generic `switch (x)` at an `f64` instance; controls: `u8`, an enum, `bool` | `E10222 operator 'switch' is not defined for '{type}'` at the scrutinee, once each (generic once); the controls accepted and run | #247, AR-16, AR-27 |
| ST-7 | `let b = std.mem.Box;` | `E10219` "is a type, not a value" at the path | #248 |
| ST-8 | `func lib(): i32` then `let n = lib.Color.len();` | exactly one `E10212` | #249 |
| ST-9 | `let z = null; z += null;`; `let z = null; z += 1;` | `E10012 'null' is not allowed here` at `z`, once each | #250, AR-36 |
| ST-10 | `ffi c { func EOF(): u32; }` on host; `func MEMF_ANY(): u32;` on hosted-amiga; `func _Alignof(): u32;` and `func inline(): u32;` on every profile; controls: `strlen` on host, `AvailMem` on host | `E11101 duplicate declaration of '…' in module '…'` with the macro help (macros) or the keyword help (keywords); the controls accepted, C written | #252, AR-4, AR-23, AR-28 |
| ST-11 | `c_macros.txt` against every SDK leg's unit `-dM` | every function-like and object-like macro (alias filter applied) is listed for the leg's profile, and every listed entry is derived by some leg of that profile (exact both ways) | AR-23 |

### Phase 2 — B1 and tooling

| # | Input | Expected | Source |
|---|---|---|---|
| ST-12 | `ok.assert("must hold")` with `ok = true` then `println("done")`; `false.assert("bad")`; `"boom".panic()`; control: `struct S { assert: func(i32): i32; }` and `s.assert(1)` | prints `done`; the second and third fault exactly as `assert(false, "bad")` and `panic("boom")` (same fault line and exit code); the control calls the field | #126, AR-18 |
| ST-13 | #127's program | no `W10000`; prints `say 1`, `say 0`, `3 4 5` | #127 |
| ST-14 | `gate.select` of `asan-suite.sh`, `ubsan-suite.sh`, `drop-helpers.sh`, `bench-shape.sh`, `run-fault-amiga.sh` | `{asan}`, `{ubsan}`, `{verify}`, `{verify}`, `{corpus-amiga, differential, run-fault-amiga}`; the existing selections unchanged | #257 |
| ST-15 | probe 050's `.expected` | the contrast seed binds `strchr`, and `strchr` is listed for no profile | #251 |
| ST-16 | `site/project/credits.md`; `make site-check` | the page exists, is in the sidebar after "Licensing and provenance" and in the footer, `licensing.md` links it; the build passes with no dead link | #39, AR-35 |
| ST-17 | `make bench-flags` | passes (control) | WS0-001, AR-34 |

### Phase 3 — runtime and spec (host, freestanding)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-19 | host: `0.0/0.0`, `-(0.0/0.0)`, `1.0/0.0`, `-1.0/0.0` through a template and `text()` | `nan`, `nan`, `inf`, `-inf` each way | WS6-003, AR-6, AR-33 |
| ST-20 | host `cl_memcpy` with `n == 0`; freestanding unit | no `memcpy` call for zero bytes (ASan-clean NULL source); the freestanding unit defines `memmove` and the generic fallback no `_start` | WS5-021 |
| ST-21 | spec rows; `./spec/check.sh` | the float spelling rows, the V37 minimums, the V38 ASL save row, the `take value: T` Box rows are present; the check passes | AR-6, AR-21 |

### Phase 4 — Amiga shims

| # | Input | Expected | Source |
|---|---|---|---|
| ST-18 | host: `bufferNew(67108864)` and `bufferFrom` of a large slice under `ulimit -v 32768` | prints `null buffer` for each, exit 0 | #105, AR-19 |
| ST-22 | hosted-amiga under `vamos`: `bufferNew` larger than `vamos` memory | prints `null buffer` | #105, AR-19 |
| ST-23 | hosted-amiga under `vamos`: ST-19's values | `nan`, `nan`, `inf`, `-inf` | WS6-003 |
| ST-24 | `shim_hosted_amiga.c` seek/tell/length source | an error set by the failing call is cleared and the position restored; an earlier error stays | #256, AR-29 |
| ST-25 | the waits AR-15 lists | each uses the break helper; `sdk-a500-fault-cleanup` passes | AR-15 |
| ST-26 | commodities source | `ActivateCxObj(…, TRUE)` after `CxBroker`; the A600 services line unchanged | WS5-015, AR-31 |
| ST-27 | WS5-019 items (03-04 table) | each fixed item pinned in source; `sdk-a500-boing`, `-assets`, `-text` pass with recaptured goldens; the A600/A1200 lines unchanged | AR-40, AR-20 |
| ST-28 | #107's probe, unchanged variant (no `audioControl`) | a ~440 Hz dominant tone in the recording (or #107 closed as an emulator limit with the recordings, AR-30) | #107, AR-7 |

### Plan-wide

| # | Input | Expected | Source |
|---|---|---|---|
| ST-29 | base vs head `clc` over `examples/`, `spec/tests/{run,staged,corpus,compile-fail}`, `benchmarks/`, fuzz seeds, four profiles | the program C of every program both accept is identical (runtime and stdlib text excepted), apart from the #126 route's own shape | AR-24, AR-18 |
| ST-30 | close-out `make gate BASE=<plan tree>` | passes (selects `verify` once) | AR-11 |

## Test Categories

| File | Cases |
|---|---|
| `compiler/tests/b1_g0_completion_spec_test.rs` | ST-1..ST-10, ST-12, ST-13, ST-18, ST-19 |
| `compiler/tests/b1_g0_completion_impl_test.rs` | ST-15, ST-20, ST-21, ST-24..ST-27 source pins; ST-22, ST-23 (`vamos`, skipped without the SDK); edge cases |
| `compiler/tests/c_name_integrity_impl_test.rs` | ST-11 |
| `tools/gate/tests/test_gate.py` | ST-14 |
| reviews and gates | ST-16, ST-17, ST-28, ST-29, ST-30 |
