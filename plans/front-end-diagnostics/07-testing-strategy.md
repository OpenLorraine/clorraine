# Testing Strategy: Front-End Diagnostics

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

Every changed check has a defect case that is red before its fix, an accepted control that builds
under `cc -std=c99 -Wall -Wextra -Werror` and runs, and a report-count assertion (exactly the
listed codes, in order). Test names state behavior (`should_… _when_…`). The concrete twin is the
oracle unless a row cites the AR that fixes the rule differently.

## Test Slices & Groups

| Slice | Tier | Test Files | Sources | Gate |
| ----- | ---- | ---------- | ------- | ---- |
| front-end diagnostics | task | `compiler/tests/front_end_diagnostics_spec_test.rs`, `--lib` | `compiler/src/{sema,consts,types}/`, `own/instance_check.rs` | task |
| bounded stack | task | `compiler/tests/front_end_diagnostics_impl_test.rs` | `compiler/src/consts/` | task (Phase 3 on) |
| whole workspace | phase | `make gate BASE=<phase baseline tree>` | all | phase |
| close-out | release | `make gate BASE=<plan baseline tree>`, `make asan`, emission check (AR-39) | all | close-out |

**Task verify**: `make -C docker exec CMD="cargo test --lib && cargo test --test front_end_diagnostics_spec_test"`
(Phase 3 on, add `&& cargo test --test front_end_diagnostics_impl_test`).
**Task verify evidence**: 609 lib tests observed, 2026-12-07 (the spec suite is created in Phase 1).

## 🚨 Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

> Derived from the issues, spec 05/14, and the register. **Immutable oracle**: if the
> implementation disagrees, the implementation is wrong. In-code comments restate the behavior in
> plain language, never an ST/AR id. "Exactly" means the program's full list of error codes, as the G0 harness collects them; warnings such as `W10000` and `W10004` are not counted.
> Programs use the suite's `module m;` wrapper with `import { println } from std.io;` where they
> print.

### R1 — Type names used as values (#215)

| #    | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-1 | `struct W { v: i32; }`; `let y = W;` | Exactly `E10219 'W' is not declared` at `W` | R1, AR-6 |
| ST-2 | `enum Color: u8 { red, green }`; `let z = Color;` | Exactly `E10219 'Color' is not declared` at `Color` | R1, AR-6 |
| ST-3 | `let t = W.v + 1;` | Exactly one `E10219` at `W` (nothing for `+`) | R1, AR-6 |
| ST-4 | A `handle H` declaration; `let h = H;` | Exactly `E10219` at `H` | R1, AR-6 |
| ST-5 | Module `lib` declares `W` and `Color`; `main` imports them: `let y = W;`; and qualified `let q = lib.W;`, `let r = lib.Color;`, `let s = lib.W.v;` | One `E10219` per statement, at the (qualified) name | R1, AR-6, AR-26 |
| ST-6 | `let n = len(W);`, `let k = len(Color);`, `let m = W.len();` | One `E10219` per statement, at the type name | R1, AR-6, AR-37 |
| ST-7 | Controls: `Color.len()` | Exactly `E10200 len is not defined for 'Color'` (unchanged) | AR-30 |
| ST-8 | Controls: `const K: i32 = W;` | Exactly `E10224` (no `E10219`) | AR-37 |
| ST-9 | Controls: `let Color: i32 = 1; let y = Color;`; `Color.green`; `W` and `Color` in type positions | Accepted, strict C build, runs | AR-6, AR-37 |

### R2 — Integer-only operators (#222)

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-10 | `let x: bool = true; let a = x & 1;` | Exactly `E10222 operator '&' is not defined for 'bool'` at `x` | R2, AR-7 |
| ST-11 | `let y: i32 = 1; let b = y + (x & 1);` | Exactly one `E10222` (for `&`) | R2, AR-7 |
| ST-12 | With `x: bool`: `x % 2`, `x \| 1`, `x ^ 1`, `x << 1`, `x >> 1`; with `z: f64`: `z %= 2` | Exactly one `E10222` per statement | R2, AR-7 |
| ST-13 | `enum Box: u8 { a }`; `let n = Box.len();` | Exactly `E10200 len is not defined for 'Box'` | R2, AR-7, AR-27 |
| ST-14 | G0 suite: `cmp-after-shift`, `twin-after-shift`, `dup-shift-fit`, `dup-shift-bool`, `cond-shift-struct` | Exactly `["E10222"]` each, at the shift operand | R2, AR-25 |
| ST-57 | New suite: `func f<T>(x: T, n: i32): bool { return (x & 1) != n; }` called as `f(true, 1)`; its concrete twin `(b & 1) != n` with `b: bool`, `n: i32` | Exactly `["E10222"]` each, at `x & 1` and `b & 1` (today two and three reports) | R2, AR-7 |

### R3 — Negated literals beside a float (#219)

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-15 | `f: f64`: `f == -0xFFFFFFFF`, `-0xFFFFFFFF == f`, `f != -0x80000001`, `f == -0b100000000000000000000000000000001` | Exactly `E10202 literal does not fit 'i32'` at the literal, per statement | R3, AR-8 |
| ST-16 | Twin oracle: `f < -0xFFFFFFFF`, `f + -0xFFFFFFFF`, `f == -(0xFFFFFFFF)`, `f == - -0xFFFFFFFF`, `f += -0xFFFFFFFF`, each beside its decimal twin in a separate program | The code list equals the decimal twin's, and the twin's is non-empty | R3, AR-8, AR-33 |
| ST-17 | Controls: `f == -0x7FFFFFFF`; `let u: u32 = 0xFFFFFFFF;` | Accepted, strict build, runs | AR-8 |

### R4, R5 — Duplicate labels (#167, #228)

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-18 | #167 reproduction (`case 8:` then `case A * 2:`, `const A: i32 = 4`) | Exactly `E10229 duplicate case value 8` at the second label | R4, AR-2, AR-9 |
| ST-19 | `case 0x10:` then `case 16:` | Exactly `E10229 duplicate case value 16` at `16` | R4, AR-9 |
| ST-20 | Color scrutinee: `case Color.red:` twice | Exactly `E10229 duplicate case value 0` at the second | R4, AR-9 |
| ST-21 | Three `case 1:` labels | Two `E10229`, at the second and third | R4, AR-9 |
| ST-22 | `i8` scrutinee: `case -1:` twice | `E10229 duplicate case value -1` | R4, AR-9 |
| ST-23 | `func sw<T>(x: T)` with `case 1:` twice, instantiated at `i32` and `u8` | Exactly one `E10229 duplicate case value 1` | R4, AR-35 |
| ST-24 | `case n:` (a local) beside `case 1:` and another `case n:` | Exactly the existing `E10224` reports (no `E10229`) | AR-9 |
| ST-25 | #228 reproduction (two `default`); then three `default` | `E10230 duplicate default label` at the second; two reports for three | R5, AR-23 |
| ST-26 | Controls: distinct labels with `default` first, in the middle, last; a nested switch reusing an outer label value | Accepted, strict build, runs with the expected output | AR-9, AR-23 |
| ST-58 | `u8` scrutinee: `case 0:`, `case 256:`, `case 255:`, `case -1:` | Exactly two `E10202 literal does not fit 'u8'`, at `256` and `-1` (no `E10229`: a label whose own check reported is not compared) | AR-9 |
| ST-27 | `./spec/check.sh`; `clorraine --explain E10229`, `--explain E10230` | Check passes with both goldens; each explain prints the spec 14 row and help | AR-2, AR-23, AR-28 |

### R6, R7 — Extents and the const-extent field (#176, #177)

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-28 | `let G: usize = 4; struct X { v: u8[sizeof(u8[G])]; }` used in `main` | Exactly `E10224` at `G` | R6, AR-11 |
| ST-29 | `struct Gn<T> { buf: u8[sizeof(T)]; v: T; }`, with and without a `struct T { a: u32; }` in the module | Exactly `E10224` at `sizeof(T)` in both | R6, AR-11 |
| ST-30 | Generic struct extents `sizeof(T[4])`, `len(T[2])`, with and without a `struct T { a: u32; }` in the module | `E10224` at each intrinsic in both (today `sizeof(T[4])` measures the struct `T` when it exists; the other three already report) | R6, AR-34 |
| ST-31 | Controls: generic struct extents `sizeof(raw T)`, `sizeof(T[])`, `sizeof(func(T): T)`; concrete `u8[sizeof(u8[len(G2)])]` with `let G2: u8[4]` | Accepted, strict build, runs; lengths equal the concrete twins'; the last is 4 | AR-11, AR-34 |
| ST-32 | #177 reproduction at `V<u8>` and `V<i32>` (`const K: usize = 4`) | Accepted, strict build, runs; `len(v.a)` prints `4` | R7, AR-12 |
| ST-33 | `struct R<T> { a: T[]; }` at `R<u8>` | `E10205 view-typed field 'a' is not allowed` (unchanged) | AR-12 |

### R8 — Bounded-stack folding (#193)

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-34 | 40-link chains printing the last constant: (a) `const C_k: usize = sizeof(u8[C_{k-1}]);` (b) `struct S_k { a: u8[C_{k-1}]; b: u8; }`, `const C_k: usize = offsetof(S_k, b);` (c) `enum E_k: i32 { a = C_{k-1} }`, `const C_k: i32 = i32(E_k.a) + 1;` (d) with a module `let G: u8[4] = [; 0];`, `const C_k: usize = C_{k-1} + len(G);` | Accepted; prints the expected final value (`C0` for a and b; `C0 + 40` for c; `C0 + 160` for d) | R8, AR-13 |
| ST-35 | `enum E: u8 { a = 1, b, c = K }`, `const K: u8 = u8(E.b) + 10`; print `K` and `u8(E.c)` | Accepted; prints `12 12` | AR-13 |
| ST-36 | Impl suite: each ST-34 shape at 600 links, `clc::driver::run` on `COMPILER_STACK_BYTES / 256` | Exit 0 and C emitted | R8, AR-38 |
| ST-37 | Impl suite control: each shape at 10 links on the same stack | Exit 0 and C emitted | AR-38 |

### R9 — Too-large unwritten types (#172)

`A` is a module `let a: u8[1073741824]` (1 GiB); `struct Mid { b: u8[1073741824]; }`;
`struct W2<T> { x: T; y: T; }`. Messages follow `type '{type}' is too large for profile 'host' ({size} bytes)`.

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-38 | `let b = [a, a];` | Exactly `E11202 type 'u8[2][1073741824]' … (2147483648 bytes)` at `[a, a]` | R9, AR-10 |
| ST-39 | `let w = W2<Mid> {};` | Exactly `E11202` naming `W2<Mid>` at the literal | R9, AR-10 |
| ST-40 | `sz([a, a])`, `[a, a][1][0]`, `len([a, a])` | One `E11202` per statement, at the literal | R9, AR-36 |
| ST-41 | `c ? [a, a] : [a, a]` | Two `E11202`, one per arm | AR-36 |
| ST-42 | `[[a, a]]` | Exactly one `E11202`, at the inner literal | AR-36 |
| ST-43 | `func make<T>(): i32 { let w = W2<T> {}; return 0; }` called as `make<u8[1073741824]>()` twice | Exactly one `E11202` naming `W2<u8[1073741824]>` at `W2<T> {}` | R9, AR-10 |
| ST-44 | `func sz<T>(x: T): i32 { return 0; }` called as `sz([a, a])` | Exactly one `E11202`, at the argument | AR-36 |
| ST-45 | Controls: `let b = [a];`, `W2<u8[1024]> {}`, `make<u8[1024]>()`; and the written `let b: u8[2][1073741824];` | The first three accepted (strict build on host); the last reports exactly one `E11202`, as today | AR-10, AR-36 |
| ST-59 | `func hold<T>(): i32 { let w: W2<T>; return 0; }` called as `hold<u8[1073741824]>()` twice | Exactly one `E11202` naming `W2<u8[1073741824]>`, at the written `W2<T>` (today accepted with `W10004`) | R9, AR-10 |

### R10–R12 — Instance parity (#225, #226, #227)

`struct W<T> { v: T; }`; `struct C<T> { v: T; }`.

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-46 | `func lt<U>(c: U): bool { return c.v < 1; }` at `W<f64>`; also `<=`, `>`, `>=`, and `1 > c.v` | Exactly `E10200 cannot convert 'f64' to 'i32' implicitly` at `c.v`, per function | R10, AR-14 |
| ST-47 | `c.v < 3000000000` at `W<f64>` | Exactly `E10202` (unchanged) | AR-14 |
| ST-48 | Controls: #225 reproduction (`x < 1`, `x + 1` with `x: T` at `f64`); `1 >= x`; `c.v < 1` with `c: C<T>` at `C<f64>` | Accepted, strict build, runs; #225 reproduction prints `false 3.5` | AR-14 |
| ST-49 | #226 reproduction | Exactly `E10602 pointer arithmetic requires 'unsafe'` at `x + 1` | R11, AR-15 |
| ST-50 | At a `raw i32` instance outside `unsafe`: `1 + x`, `x - 1` | `E10602` at each operation | R11, AR-31 |
| ST-51 | Controls: the same inside `unsafe { }`; inside a lambda written in `unsafe { }`; at an `i32` instance; `x - y` at two `raw i32` (expected: exactly the existing `E10222`) | First three accepted, strict build, run | AR-15, AR-31 |
| ST-52 | #227 reproduction (`z += n` at `i8`) | Exactly `E10200 cannot convert 'i32' to 'i8' implicitly` at `n` | R12, AR-16 |
| ST-53 | `z += y` at `(f32, f64)`; `z \|= y` at `(u8, u16)` | `E10200 … 'f64' to 'f32' …`; `E10200 … 'u16' to 'u8' …` | R12, AR-16 |
| ST-54 | `d.v += n` with `d: C<T>` at `C<i8>`; `z[0] += n` with `z: T[2]` at `i8` | `E10200` at `n`, per statement | R12, AR-32 |
| ST-55 | Controls: `z += 1` at `i8` and at `f64`; `z += n` at `i32` | Accepted, strict build, runs with the plain form's values | AR-16 |
| ST-56 | `z += n` at `bool`; and one failing store reached by two instances (`i8`, `i16`) | Exactly the existing `E10222` (no `E10200`); the two-instance program reports exactly one `E10200`, at the site, for the first offending instance | AR-16 |

## Test Categories

### Specification Tests

| Test File | ST Cases Covered | Component |
|-----------|------------------|-----------|
| `compiler/tests/front_end_diagnostics_spec_test.rs` | ST-1–ST-13, ST-15–ST-26, ST-28–ST-35, ST-38–ST-59 | 03-01, 03-02, 03-03 |
| `compiler/tests/per_instance_check_completion_spec_test.rs` (edit, AR-25) | ST-14 | 03-01 §2 |
| `spec/tests/compile-fail/E10229_*.clo`, `E10230_*.clo` via `spec/check.sh` and `compile_fail_spec_test.rs` | ST-27 | 03-01 §5 |
| `compiler/tests/front_end_diagnostics_impl_test.rs` | ST-36, ST-37 | 03-02 §3 |

### Implementation Tests

| Location | Description | Priority |
|----------|-------------|----------|
| `sema/stmt.rs` tests | Label map: nested switches, unfolded labels skipped | High |
| `sema/expr.rs` / `sema/ops.rs` tests | `Box` precedence; negated-literal fold; type-name value typing | High |
| `consts/deps.rs` tests | Walker edges for `sizeof`/`offsetof` operands and the enum prefix | High |
| `own/instance_check.rs` tests | Untyped verdict for integer-only operators; record fields; compound store skip | Medium |

### Integration and End-to-End Tests

The spec suite runs `clc` end to end and builds accepted programs with the host C compiler; the
emission check (AR-39) compares emitted C across four profiles. No new harness.

## Test Data

Inline programs in the suites; the two goldens. No mocks.

## Verification Checklist

- [ ] All ST cases defined with concrete input/output pairs
- [ ] Every ST case traces to a requirement or AR entry
- [ ] Spec tests written before implementation and red before each fix
- [ ] All spec tests green after implementation
- [ ] Implementation tests written after green
- [ ] Phase gates and the close-out gate pass; emission check clean
