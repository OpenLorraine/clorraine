# Testing Strategy: B1 + G0 Completion

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Coverage Goals

Every ST case fails on its phase baseline before its fix (red). The exceptions are the controls,
which pass on the base and guard what must not change:

- the accepted halves of ST-3, ST-6, ST-10 and ST-12 (except ST-12's statement-position field
  control, which is red on the base: the AR-18 codegen guard fixes it), ST-3's
  `case lib.Color.blue:` keeping `E10224`, ST-12's `n.panic()` keeping `E10212`, and ST-18's
  `bufferNew(0)`;
- ST-17;
- the `Makefile` and existing-selection cases of ST-14;
- ST-21's `spec/check.sh`;
- the gate and review cases ST-29 and ST-30.

How each kind of case is checked:

- **Compiler cases** run `clc` and compare the exit code and the first diagnostic lines (code,
  message fragment, site).
- **Accepted programs** are built with `cc -std=c99 -Wall -Wextra -Werror` and run. The ST-10
  controls are only "accepted, C written": a host `strlen` with a non-header signature does not
  build, and `AvailMem` does not link on host.
- **Source pins** are scoped to one function body, through the existing `shim_function()`/`body()`
  helpers.

## Specification Test Cases (IMMUTABLE ORACLE)

Expected reports are what each form's module-local or concrete twin reports on `develop` 9f871fb1.
In-code comments state behavior, never these IDs.

### Phase 1 — G0 (`compiler/tests/b1_g0_completion_spec_test.rs`, ST-11 in `c_name_integrity_impl_test.rs`)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-1 | `lib`: `export enum Color: u8 { red, green, blue }`; `import { Color } from lib;`. Uses: `let f: f64 = Color.blue;`, `let s: bool = Color.red;`, `return Color.blue;` from `func r(): i32`, an argument to `func t(x: u8)`, a struct-literal field of type `u8`, an `f64[2]` array-literal element, a conditional arm against `1.0` | each: exit 1, the twin's `E10200 cannot convert 'Color' to '…' implicitly` at the member (the conditional: the twin's reports); no C | #258, AR-25 |
| ST-2 | The same import. Uses: `case Color.green:` on an `i32` scrutinee; `let n = Color.blue + 1;`; `-Color.blue`; `x += Color.blue`; `Color.red < Color.blue`; `if (Color.blue)`; `!Color.blue`; `assert(Color.blue, "m")`; `println($"{Color.blue}")`; `text(Color.blue)` | the label: `E10200 'Color'→'i32'`. The operators: the twin's `E10222`. The conditions: the twin's `E10218`. The placeholder and `text()`: the twin's `E10500` | #258, AR-25 |
| ST-3 | Bindings: `let q = Color.green;`, then `let f: f64 = q;`, `q + 1`, `$"{q}"`, `text(q)`, and `let r = q; let g: f64 = r;`; `let c = ok ? Color.green : Color.blue;` then `$"{c}"`. Controls: `let q = Color.green; if (q == Color.green)`; `switch (q) { case Color.green: … }`; `case Color.blue:` on a `Color` scrutinee; `u8(Color.blue)`. Unchanged false rejection: `case lib.Color.blue:` | each binding use: the twin's report (`E10200`, `E10222`, `E10500`). The controls are accepted, build strict and select their branches. The qualified label keeps today's `E10224` | #258, AR-25, AR-42 |
| ST-4 | imported `Color` and `func name(c: Color): i32`; `Color.green.name()` | the module-local twin's reports (codes and order) | #244, AR-17 |
| ST-5 | `struct C { v: f64; }`, `func a<U>(c: U): bool { return c.v == - -0xFFFFFFFF; }` with `C { v: -1.0 }` | exactly one `E10202 literal does not fit 'i32'` at the inner `-0xFFFFFFFF` | #246, AR-26 |
| ST-6 | `switch` on an `f64`, a `str`, a struct, a `raw u8`. Generic `switch (x)`, `switch (c.v)`, `switch (c[0])`, `switch (c + c)` and `switch (id(c))` at an `f64` instance, each with a `case 1:` label. Controls: `u8`, an enum, `bool`, an imported-enum binding scrutinee | `E10222 operator 'switch' is not defined for '{type}'` at the scrutinee, once each (generic: once, with no label `E10200`). The controls are accepted and run | #247, AR-16, AR-27 |
| ST-7 | `let b = std.mem.Box;` | `E10219` "is a type, not a value" at the path | #248 |
| ST-8 | `func lib(): i32` then `let n = lib.Color.len();`; a struct global `lib` without a `Color` field, then the same call | exactly one `E10212` each | #249 |
| ST-9 | `let z = null; z += null;`; `let z = null; z += 1;` | `E10012 'null' is not allowed here` at `z`, once each | #250, AR-36 |
| ST-10 | `ffi c { func EOF(): u32; }` on host; `func MEMF_ANY(): u32;` on hosted-amiga; `func _Alignof(): u32;`, `func inline(): u32;`, `func __inline(): u32;` and `func __func__(): u32;` on every profile. Controls: `strlen` and `AvailMem` on host; `__reg` on host | `E11101 duplicate declaration of '…' in module '…'`, with the macro help (macros) or the keyword help (keywords). The controls are accepted and C is written | #252, AR-4, AR-23, AR-28 |
| ST-11 | `c_macros.txt` against the unit `-dM` of every pinned SDK leg (plus the rc24 legs when `CLORRAINE_RC24_ROOT` is set) | Every function-like and object-like macro, reserved-shaped names included, is listed for the leg's profile. The alias filter is applied: the body is one declared function identifier that is not itself a macro and not a `__*_va` stub, and there is no filter on vbcc. Every listed entry is derived by some leg of its profile (exact both ways). The replaced guard test is gone | AR-23 |

### Phase 2 — B1 and tooling

| # | Input | Expected | Source |
|---|---|---|---|
| ST-12 | `ok.assert("must hold")` with `ok = true`, then `println("done")`; `false.assert("bad")`; `"boom".panic()`; `G.assert(flip())`, where `flip` sets the global `G` to false; `check().assert(log())` with printing effects; `n.assert("m")` and `n.panic()` with `n: i32`. Controls: `struct S { assert: func(i32): i32; panic: func(i32): i32; }`, with `s.assert(1)` and `s.panic(2)` as statements and `let r = s.assert(41)` | `ok` prints `done`. The second and third fault exactly as `assert(false, "bad")` and `panic("boom")` do (same fault line and exit code). `G.assert(flip())` behaves as `assert(G, flip())`: it reads `G` first and prints `done`. The receiver's effect comes before the message's. `n.assert` reports `E10218`, as `assert(n, "m")` does. `n.panic()` keeps `E10212`. Each field call calls the field (statement position: red on the base) | #126, AR-18, AR-45 |
| ST-13 | #127's program. Also `cube[a][b][c] = 3`, `cube[p][0][0] += 2`, `s[a].v[0] = 3`, `let d: i32; grid[d][1] = 3;`, and `let t = s; grid[s.len()][1] = 3;` | No `W10000`, and #127's program prints `say 1`, `say 0`, `3 4 5`. The uninitialized outer index reports `E10021` and the moved one `E10020`, as their inner-index twins do | #127, AR-44 |
| ST-14 | `gate.select` of `asan-suite.sh`, `ubsan-suite.sh`, `drop-helpers.sh`, `bench-shape.sh`, `run-fault-amiga.sh` | `{asan}`, `{ubsan}`, `{verify}`, `{verify}`, `{corpus-amiga, differential, run-fault-amiga}`; the existing selections unchanged | #257 |
| ST-15 | probe 050 run with `probe.py --only 050 --contrast` in the container (task evidence, not a Rust test) | the contrast seed binds `strchr`, `clc` accepts it, and the C build fails | #251 |
| ST-16 | `site/project/credits.md`; `make site-check`; the recorded upstream checks | The page exists, sits in the sidebar after "Licensing and provenance" and in the footer, and `licensing.md` links it. Every entry's name, role, licence (or the consistent no-licence rule) and link were checked upstream and recorded. The build passes with no dead link | #39, AR-35 |
| ST-17 | `make bench-flags` | passes (control) | WS0-001, AR-34 |

### Phase 3 — runtime and spec (host, freestanding)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-19 | host: `0.0/0.0`, `-(0.0/0.0)`, `1.0/0.0` and `-1.0/0.0`, through a template and through `text()` | `nan`, `nan`, `inf`, `-inf`, each way | WS6-003, AR-6, AR-33 |
| ST-20 | function-scoped source pins: host `cl_memcpy`, `cl_buffer_write`, `cl_buffer_append` and `Write`; the freestanding unit | `cl_memcpy` and `cl_buffer_append` return before `memcpy` when `n == 0`, `cl_buffer_write` skips its copy, and `Write` returns -1 for `len < 0` and 0 for `len == 0` before `fwrite` (AR-50). The freestanding unit defines `memmove`, and `_start` is defined only in the m68k, x86-64 Linux and AArch64 Linux branches, never in the generic `#else` branch | WS5-021 |
| ST-21 | the spec rows; `./spec/check.sh` | present: the float spelling rows; the V37 minimums (the table and `appendix-amiga.md:27`); the 2.04 ASL save rows (both appendices); the `take value: T` and `borrow box: Box<T>` rows (`appendix-stdlib.md` and `11-memory.md`). The check passes | AR-6, AR-21 |

### Phase 4 — Amiga shims

| # | Input | Expected | Source |
|---|---|---|---|
| ST-18 | host, plain leg only (skipped under `RDC_ASAN`/`RDC_UBSAN`): `bufferNew(67108864)` under `ulimit -v 32768`; `bufferNew(0)` | `null buffer`, exit 0; a non-null empty buffer. `bufferFrom`'s null path is a source pin: it returns `null` before writing, and the descriptor is freed | #105, AR-19 |
| ST-20 (Amiga half) | function-scoped pins of the hosted-amiga `cl_memcpy`, `cl_buffer_write`, `cl_buffer_append` and `Write` | as ST-20 | WS5-021 |
| ST-22 | `hosted-amiga` and `hosted-amiga-13` under `vamos`: `bufferNew` larger than `vamos` memory | `null buffer` on both | #105, AR-19 |
| ST-23 | `hosted-amiga` and `hosted-amiga-13` under `vamos`: ST-19's values | `nan`, `nan`, `inf`, `-inf` on both | WS6-003 |
| ST-24 | function-scoped pins of `cl_dos_seek`, `cl_dos_tell`, `cl_dos_file_length` | The stream is settled first with a seek to its own position (AR-51), which writes a write stream's pending bytes and keeps a write error. An error set by the failing seek is cleared and the position restored. A failing pre-seek `ftell` returns `FALSE` without seeking. A failing restore keeps the error. `tell` only clears its own error. An earlier error stays | #256, AR-29 |
| ST-25 | the waits AR-15 (narrowed) lists | `audioStop`'s breakable finish variant and each device wait use the break helpers. The drop's finish keeps a plain `WaitIO`. `delayTicks` waits in slices of at most 10 ticks, with `cl_check_break()` and `cl_irq_check_fault()` after each, and never `Delay(0)`. `sdk-a500-fault-cleanup` passes | AR-15 |
| ST-26 | commodities source | `ActivateCxObj(…, TRUE)` after `CxBroker`; the A600 services line unchanged | WS5-015, AR-31 |
| ST-27 | WS5-019 items (03-04 table) | Each fixed item is pinned in its function body, including j's placement. `sdk-a500-boing`, `-assets` and `-text` pass with recaptured goldens. The A600 addons line compares the ASL path exactly with `CNEXT:asl.txt`. The other A600/A1200 lines are unchanged | AR-40, AR-20 |
| ST-28 | #107's probe, the unchanged variant (no `audioControl`), on A1200/KS3.1 recorded with OpenAL's wave writer | a ~440 Hz dominant tone in the recording, or #107 closed as an emulator limit with the recordings (AR-30) | #107, AR-7 |

### Plan-wide

| # | Input | Expected | Source |
|---|---|---|---|
| ST-29 | base vs head `clc` over `examples/`, `spec/tests/{run,staged,corpus,compile-fail}`, `benchmarks/` and the fuzz seeds, for the four profiles. Each tree's embedded shim bytes are removed from its unit before the diff | For every program both accept, any difference outside the `cl_std_*` definitions and the stdlib `ffi` prototypes they reach is a finding, except: the AR-18 guard's change for a field named `assert`/`panic`; and, under AR-44's contingent exception, only the removal of a drop of a definitely-moved binding. A local respelled by a `c_names.txt` addition is a finding unless the review accepts it | AR-24, AR-18, AR-44 |
| ST-30 | close-out `make gate BASE=<plan tree>`, after the phase 5 review fixes and docs | passes (selects `asan` and `verify` once) | AR-11 |

## Test Categories

| File | Cases |
|---|---|
| `compiler/tests/b1_g0_completion_spec_test.rs` | ST-1..ST-10, ST-12, ST-13, ST-18, ST-19 |
| `compiler/tests/b1_g0_completion_impl_test.rs` (created by task 1.1.1) | ST-20 (both halves), ST-21, ST-24..ST-27 source pins; ST-22, ST-23 (`vamos`, skipped without the SDK); the dot/free-form C identity for #126; edge cases |
| `compiler/tests/c_name_integrity_impl_test.rs` | ST-11 |
| `tools/gate/tests/test_gate.py` | ST-14 |
| task evidence, reviews and gates | ST-15, ST-16, ST-17, ST-28, ST-29, ST-30 |
