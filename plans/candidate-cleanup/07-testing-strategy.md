# Testing strategy

Spec suite: `compiler/tests/candidate_cleanup_spec_test.rs` (ST-03..ST-08), using the helper pattern of `g0_leftovers_spec_test.rs`. ST-01/ST-02 are unit tests in `compiler/src/clorraine/build.rs`. ST-10 runs on FS-UAE.

| ST | Input | Expected | Trace |
|---|---|---|---|
| ST-01 | Four threads spawn `true` in a loop while 40 GNU stand-ins are written and compiled in release mode | Every recorded line is `-std=c99 -O2 -ffunction-sections -fdata-sections -Wl,--gc-sections -s -o … emitted.c` | R1, AR-15 |
| ST-02 | The existing five `build::tests` | Unchanged and green | R1 |
| ST-03 | Stores `(unsafe p).f = 4`, `(unsafe p).q.f = 4`, `(unsafe pw).p.f = 4` (2 reports), `(unsafe *pw).p.f = 4`, `(unsafe *pw).p.q.f = 4`, `(unsafe (*pw).p).f = 4`, `(unsafe p).f += 1`, `(unsafe pw).p.f += 1` (2), `(unsafe *pw).p.f += 1`, `(*pw).p.f = 4` (2); the read twins pinned alongside | `E10600` at the target's start, as many as the read twin reports; no C | R2 |
| ST-03c | Parity rows: `(unsafe *p).arr[*q] = 1`, `(unsafe *hp).ptr[0] = 5`, `(unsafe hp).ptr[0] = 5`, `(unsafe *hp).ptr[0] += 5` against `let r = <target>;` | Same codes, counts and columns relative to the target | R2, PF-04 |
| ST-04 | `(unsafe h.ptr)[0] = 5`, `(unsafe h.ptr)[0] += 1` | `E10602`, as the read | R2 |
| ST-05 | Controls: `unsafe p.f = 4`, `unsafe *h.ptr = 5`, `(unsafe *p).f = 4`, `(unsafe *p).q.f = 4`, `unsafe (*pw).p.f = 4`, `unsafe { (unsafe p).f = 4; }`, `unsafe *hp.ptr = 11` | Build and run; stored values observed | R2, #292 |
| ST-05b | Updates `(unsafe p.q).f++`, `--(unsafe p.q).f`, `(unsafe (*pw).p.q).f++` accepted; `(unsafe p).f++`, `(unsafe h.ptr)[0]++` report as `p.f++`, `h.ptr[0]++`; `(unsafe (*pw).p).f++` one `E10600` | As the read twins | R2, AR-11 |
| ST-06 | `let v = unsafe p.readVolatile8();` / 16 / 32 on `raw u8/u16/u32` locals; `unsafe { p.writeVolatile8(9); }` / 16 / 32; `(p).readVolatile8()`; a struct-field receiver `h.p.readVolatile8()`; a call-result receiver; a module `const` raw receiver `R8.readVolatile8()`, `Probe.Main.R8.readVolatile8()` and an imported `Hw.REG.readVolatile16()` (statements and values) | Builds and runs (host), values read and written | R3, PF-02 |
| ST-07 | Each ST-06 program and its free-form twin, each emitted as `main.clo` in its own directory | Identical emitted C (host and hosted-amiga) | R3, R6, PF-10 |
| ST-08 | `p.readVolatile8()` outside `unsafe`; `(unsafe p).readVolatile8()`; `p.readVolatile16()` on `raw u8`; `n.readVolatile8()` on an `i32`; `q.readVolatile8()` on `raw u8?` (accepted as the free form); `p.writeVolatile8(300)` | Same code and message as the free twin, at the free form's site (`E10604` ×2; `E10200`; `E10200`; accepted; `E10200`) | R3, PF-09 |
| ST-08a | `p.readVolatile8(1)`, `p.writeVolatile8()`, `p.writeVolatile8(1, 2)` | `E10308` | R3, AR-19 |
| ST-08b | `func gd<T>(x: T): u8 { return unsafe x.readVolatile8(); }` at `raw u8` and `func gm<U>(c: U): u8 { return unsafe c.p.readVolatile8(); }` at `C { p: raw u8 }` run and emit the free form's C; `gd` at `i32` reports `E10200` at the instance | Free-form parity | R3, AR-20, PF-01 |
| ST-09 | A struct with a callable field `readVolatile8` | `f.readVolatile8()` calls the field (runs, returns 7) | R3 |
| ST-10 | FS-UAE `text-width` probe (A500/KS1.3) | `textwidth: ok topaz 40000 320000 diamond true true` | R4, R5 |
| ST-11 | Corpus emission diff, plan base vs head, four profiles | 0 differences | R6 |

## Red phase

ST-03, ST-03c, ST-04, ST-05b (accept rows), ST-06..ST-08b fail at base (accepted, or `E10212`); ST-05 controls pass at base. ST-01: run the test against the old helper repeatedly and record the failure count (AR-15). ST-10 at base: a negative or clamped width, observed by building the probe against the base shim.

## Commands

- Task verify: `make -C docker exec CMD="cargo test --lib clorraine::build"` (5 tests at base, 2026-12-12) and `cargo test --test candidate_cleanup_spec_test`.
- Phase gate: `make gate BASE=<phase base>`; close-out `make gate BASE=<plan base>`.
- ST-11: build `clc` from the phase (or plan) baseline in a scratch worktree, emit every `spec/tests/corpus` and `spec/tests/run` program on the four profiles with both compilers, and compare: accepted programs byte-identical, rejected programs with identical diagnostics except the R2 rows (the emission-integrity auditor's procedure).
