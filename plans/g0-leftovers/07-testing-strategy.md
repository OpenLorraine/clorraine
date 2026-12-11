# Testing Strategy: G0 leftovers

> **Parent**: [Index](00-index.md)

All specification tests live in `compiler/tests/g0_leftovers_spec_test.rs` (AR-13); the data exactness cases extend `compiler/tests/c_name_integrity_impl_test.rs`. The suite references `RDC_ASAN` and `RDC_UBSAN`. Host runnable controls build with `cc -std=c99 -O0 -g -Wall -Wextra -Werror -fwrapv`. A rejection test pins its exact code, message and `line:column`, that it is the only error, and that no C was written. Expectations come from the spec, the concrete or free-form twin, and the owner rulings.

## 🚨 Specification Test Cases

| ID | Input | Expected | Source |
|---|---|---|---|
| ST-01 | Generic `f<T>(c: T)` with `if (c.v + 1) { }` and with `assert(c.v + 1, "m")`, at `S { v: raw u8 }`; separate control programs: generic `let q = c.v + 1;` and `if ((c.v + 1) == c.v) { }` outside `unsafe` at the same instance | First two: exactly `E10218 condition must be 'bool'` at `c.v + 1`. Controls: `E10602` at `c.v + 1` (the comparison control is accepted otherwise). | R1, AR-05 |
| ST-02 | `unsafe *hp.ptr = 11;` and `unsafe (*hp.ptr).a = 11;` (`hp: raw HP`, `HP { ptr: raw i32 }` / `raw A`); controls `*hp.ptr = 11;` without `unsafe`, `unsafe *hp.ptr = *q;` | First two accepted, strict-build, run with the block twin's result. Controls: exactly two `E10600`, at `*hp` and at `hp.ptr`; exactly one `E10600`, at `*q`. | R2, AR-06 |
| ST-03 | `unsafe { h.ptr.f = 4; }` in `put(h: H)`; `unsafe { h.ptr[0] = 4; }` with `ptr: raw i32`; `const q: raw S` then `unsafe { q.f = 5; }`; `[p] () => { unsafe { p.f = 4; } }` called directly; controls `h.ptr = r` (read-only param), `q = r` (`const`), `[p, r] () => { p = r; }`, `h.s.f = 1` (non-raw field), `h.ptr.f = 4` outside `unsafe`, `unsafe { h.ptr[0] = stringOf("t"); }` with `ptr: raw str`, `[p] () => { unsafe { p[0] = view(stringOf("x")); } }` with `p: raw str`, and in `main` `const q: raw str = pv; unsafe { q[0] = view(stringOf("x")); }` | First four accepted, strict-build, run, and the caller observes the stored values. Controls: `E10024`, `E10023`, `E10402`, `E10024`, `E10600`, `E10030 borrow of a compiler-generated owner does not live long enough`, `E10030` — each the only error; the last is accepted and runs clean (the kept-owner #283 residual, as its `let` twin). | R3, AR-03, AR-07, PF-017 |
| ST-04 | `null.panic();` | Exactly `E10012 'null' is not allowed here` at `null`, as `panic(null)`. | R4, AR-11 |
| ST-05 | Host: `ffi c { func size_t(): u32; }`, `func FILE(): u32;`, `func div_t(): u32;`; hosted-amiga: an NDK typedef from the derived list that host does not declare; controls: host `func abs(x: i32): i32;` (header-declared, matching) and the hosted-amiga typedef name on host | Each listed name: exactly `E11101 duplicate declaration of '<name>' in module 'm'` with the new help line, no C. Controls accepted; the host ones pass the strict build. Exactness cases: the derived list equals `c_decls.txt` (SDK image; rc24 under `CLORRAINE_RC24_ROOT`). | R5, AR-08 |
| ST-06 | Host: `func sqrt(x: i32): i32;` and `func __builtin_expect(x: i32, y: i32): i32;` (host `LONG` is `int`, GCC expects `long int(long int, long int)`); hosted-amiga: `func sqrt(x: i32): i32;`; controls: host `func sqrt(x: f64): f64;`, hosted-amiga `func __builtin_expect(x: i32, y: i32): i32;` (`LONG` is `long` there) | Mismatches: exactly `E11101` with the new help line, no C. Controls accepted; the host control passes the strict build (`-lm`), the hosted-amiga control passes the m68k strict compile when the SDK compiler is present. Exactness cases: the derived list equals `c_builtins.txt`. | R6, AR-02, AR-09 |
| ST-07 | Imported `Color` (`lib.clo`: `export enum Color: u8 { red, green, blue }`): `$"{arr[0]}"` with `let arr = [Color.red, Color.blue];`; `let q = Color.green; q = 1.5;`; `q.name()`; `q.red`; `q.len()`; `q.assert("m")`; `(Color.red).assert("m")`; `(ok ? Color.red : Color.blue).assert("m")`; `(Color.red).panic()`; `if (ok ? Color.blue : null)`; `ok ? Color.green : x.c` in a generic body as a condition | Each reports exactly what its module-local twin reports (measured on the twin at test time and pinned: `E10500`, `E10200 cannot convert 'f64' to 'Color' implicitly`, `E10212`, `E10212`, the twin's `len` report, `E10218`, `E10218`, `E10218`, `E10212 'panic' is not a member of 'Color'`, `E10218`, the twin's report), at the same column, and writes no C. | R7, AR-10, AR-19 |
| ST-08 | `f(Color.red)` and `let q = Color.green; f(q)` with `func f<T>(x: T): T`, compared with `== Color.red`; controls `g(1, Color.red)` and `let x: i32 = 2; g(x, Color.blue)` with `func g<T>(a: T, b: T): T` | The first two accepted, strict-build, and run with the twin's result. Controls: exactly the twin's `E10200`, no C (Breaking, AR-19). | R7, AR-10, AR-19 |
| ST-09 | `func h<T>(x: T): void { x.panic(); }` at `h("s")` and `h(1)` | `h("s")` accepted; stderr's first line `panic: s`, abnormal exit. `h(1)` reports what `panic(x)` reports there (`E10200 cannot convert 'i32' to 'str' implicitly`, at the same span class). | R4, AR-11 |
| ST-10 | `c.v.assert("m")` with `c: T` at `C { v: bool }` (true and false) and at `C { v: i32 }` | `bool`: accepted; true runs clean, false traps `E11213` as the free form does. `i32`: exactly `E10218` at the instance, as `assert(c.v, "m")`. | R4, AR-11 |
| ST-11 | `c.m.panic()` with `c: T` and `m: cstring` | Unchanged `E10212` (residual with #203; its free form emits invalid C). | AR-11, PF-003 |
| ST-12 | `c.assert(1)` with `c: T` at `S { assert: func(i32): void }` (shape 3); `c.v.assert("called")` with `c: T` at `C { v: F }`, `F { assert: func(str): void }` | Shape 3 unchanged `E10218`. The second: exactly `E10218` at the instance (today accepted with invalid C). | AR-01, AR-11, PF-004 |
| ST-13 | Field-first control: a concrete `s.assert(1)` with a callable `assert` field | Accepted; calls the field. | AR-11 |
| ST-14 | Generic scrutinees at `C { v: f64, w: f64 }` / `f64[2]`: `switch (id(c.v))`, `switch (c.v.val())` with `func val(x: f64): f64`, `switch (ok ? c.v : c.w)`, `switch (c.v[0] + c.v[1])`, `switch (c.v[0] * 2)`, `switch ((c.v + c.w) * (c.v - c.w))`, `switch (-(c.v * c.v))`; at a struct member `C { v: P }`: `switch (id(c.v))`, `switch (ok ? c.v : c.w)` | Each: exactly `E10222 operator 'switch' is not defined for 'f64'` (or `'P'`) at the scrutinee, once, no C. | R8, AR-12 |
| ST-15 | The ST-14 shapes at `i32` and `u8` members; the call, dot-call and conditional shapes at `bool` and enum members; the arithmetic shapes at `bool` | Integer members: accepted, strict-build, run with the concrete twin's result. `bool`/enum call, dot-call, conditional: accepted and run. Arithmetic at `bool`: the twin's operator `E10222` only, no `switch` report. | R8, AR-12, PF-006 |
| ST-16 | Regression controls: the existing `E10222` forms (`f64`, `f32`, `T = f64`, `static str`), `if (id(c.v))` | Unchanged. | R8 |
| ST-17 | Base (plan baseline `clc`, `22a7d2e9`) against head: emitted C for `spec/tests/{corpus,run,staged,compile-fail}`, examples, benchmarks, fuzz inputs, on `host`, `hosted-amiga`, `hosted-amiga-13` and `freestanding` | Programs accepted by both are byte-identical; programs rejected by both keep identical stderr. Any status change is only in an ST input shape; newly rejected programs write no C. | AR-14 |

## Execution notes

- ST-16's `if (id(c.v))` control is not pinned: that condition is accepted (a pre-existing #203 gap found in testing, documented); the suite pins `if (ok ? c.v : c.w)` instead.
- ST-09's raw-pointer row (SR-002) pins `E10200` at the instance; ST-15 also covers dot calls at `bool` and enum members and `c.xs[0] * 2` at an integer member; ST-07 gains loop elements (`for (x in [Color.red, Color.blue])`, CR-01).
- The final suite has 60 tests.

## Red-phase evidence

Run each phase's new cases against the phase-baseline sources before its fix. Every R-case fails for the reason its row states (acceptance, or the stated baseline code); every unchanged control passes. A crash, harness error, or skip does not count as red. Record the red tree, the test blob and the counts in the execution plan.

## Verification commands

| Scope | Command |
|---|---|
| Task verify | `make -C docker exec CMD="cargo test --test g0_leftovers_spec_test --test candidate_followups_spec_test --test b1_g0_completion_spec_test -- --test-threads=2"` |
| Oracles most likely affected | The AR-17 pins (`candidate_followups_spec_test`, `candidate_read_checks_spec_test`, `b1_g0_completion_impl_test`), `candidate_diagnostics_spec_test`, `b1_g0_completion_spec_test`, `c_name_integrity_impl_test`, `c_name_integrity_spec_test`, `candidate_fixes_*`, `per_instance_check_completion_spec_test`, `front_end_diagnostics_spec_test`, `conditional_projection_residue_*`, `closure_integrity_*`, `checker_conformance_spec_test`, `compile_fail_spec_test`, `stage_spec_test`, `lib` unit tests |
| New suite under sanitizers | `RDC_ASAN=1` / `RDC_UBSAN=1` on the new suite |
| Phase gates | `make gate BASE=<phase baseline tree>` |
| Close-out gate | `make gate BASE=<plan baseline>` plus `make site-check` if a changed public page is not selected |
