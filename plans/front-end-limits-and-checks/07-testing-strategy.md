# Testing Strategy: Front-end limits and checks

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

| Code type | Target |
|---|---|
| Changed parser, checker, and collector paths | every changed branch exercised by an ST case or an impl pin |
| Existing behavior of the touched paths | unchanged; every existing suite passes (`make check`) |

- Test names state behavior: `should_<expected>_when_<condition>`.
- Every "accepted" case also builds the emitted C with the host strict line and, where it runs a
  program, under host AddressSanitizer (the suite's existing `RDC_ASAN` mechanism).
- Each deep or recursive case runs under a 10-second timeout on the debug `clc` (the build the
  suites spawn); a timeout or a signal fails the case.

## Test Slices & Groups

| Slice | Tier | Test files | Sources | Gate |
|---|---|---|---|---|
| front-end limits | task | `compiler/tests/front_end_limits_spec_test.rs`, `compiler/tests/front_end_limits_impl_test.rs`, `compiler/tests/compile_fail_spec_test.rs` | `parse/`, `analysis.rs`, `stack.rs`, `sema/`, `own/generics.rs`, `consts/` | task |
| whole compiler | release | `make check`, `make asan`, `make verify` | all | phase / plan |

**Task verify evidence**: `compile_fail_spec_test` + `stage_spec_test`: 59 tests observed,
2026-12-01 10:04 (the new suites are added by tasks 1.1.1 and onward).

## 🚨 Specification Test Cases

> Derived from 01-requirements, the 03 documents, the frozen spec, and the register. **Immutable
> oracle:** an implementation that does not match is wrong. Test code quotes the behavior in plain
> language, never these IDs.

Programs use the `host` profile unless stated. "Accepted" means `clc` exits 0, the C builds under
the strict host line, and the stated output appears.

### Nesting (03-01)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-1 | `main` returns `id(id(…id(1)…))`, 1,000 nested calls (`func id(x: i32): i32`) and prints it | accepted; prints `1` | AR-9, AR-12 |
| ST-2 | `let x: i32 = 1 + 1 + … + 1;` with 1,000 terms; prints `x` | accepted; prints `1000` | AR-9, AR-23 |
| ST-3 | `return` of 1,000 nested parentheses around `1` (printed) | accepted; prints `1` | AR-9 |
| ST-4 | 1,000 nested blocks `{ { … } }` in `main`, then `return 0;` | accepted | AR-9 |
| ST-5 | `v = 999` and an `if (v == 0) … else if (v == 1) …` chain of 1,000 arms, each printing its index | accepted; prints `999` | AR-9 |
| ST-6 | ST-1..ST-5 with 1,100 instead of 1,000 | each: exactly one `error E20009: nesting is deeper than the compiler supports`, nonzero exit, no C file | AR-2, AR-9, AR-11 |
| ST-7 | a file of `return ` followed by 500,000 `(` | exactly one E20009, nonzero exit, no signal, under 10 s | AR-8, AR-22 |
| ST-8 | `println($"{((…1…))}");` with 1,100 parentheses inside the placeholder | exactly one E20009 | AR-23 |
| ST-9 | a parameter of type `W<W<…<i32>…>>` 64 levels deep (`struct W<T> { v: T; }`) | accepted | AR-10 |
| ST-10 | the same type 65 levels deep | exactly one E20009 | AR-10 |
| ST-11 | two functions, each with 1,100 nested parentheses | exactly one E20009 and no other diagnostic from that file | AR-11, AR-22 |
| ST-12 | `clc --parse-only` on the ST-7 file | exactly one E20009, nonzero exit, no signal | AR-8 |
| ST-13 | `clorraine --doc` on the ST-7 file | exactly one E20009, no signal | AR-8 |
| ST-14 | the LSP: `didOpen` of the ST-7 file, then `textDocument/documentSymbol` and `hover` on that file, then `shutdown` | a `publishDiagnostics` with E20009; both requests answered; clean exit | AR-8, AR-11, AR-12 |

ST-1..ST-6 also run on the Windows test host with the Windows release `clc` (AR-7); results are
recorded in 99, not in the Rust suite.

### Generic recursion (03-02)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-15 | `func g<T>(x: T, n: i32): i32 { if (n == 0) { return 0; } let w: W<T> = W<T> { v: x }; return g<W<T>>(w, n - 1); }` called as `g<i32>(1, 3)` | exactly one E10305 naming `g`, under 10 s | AR-3, AR-13 |
| ST-16 | the same with `g<T[1]>` and, separately, `g<raw T>` | E10305 each | AR-13 |
| ST-17 | inside `g<T>`, a call `g<i32>(1, n - 1)` | accepted; runs | AR-3 (DEF-397) |
| ST-18 | inside `g<T, U>`, a call `g<U, T>(y, x, n - 1)` | accepted; runs | AR-13 |
| ST-19 | `f<T>` calls `h<W<T>>`, `h<U>` calls `f<U>` (explicit) | exactly one E10305, under 10 s | AR-13 |
| ST-20 | the same with inferred type arguments (`h(W<T> { v: x }, n)`) | exactly one E10305, under 10 s | AR-13 |
| ST-21 | `struct L<T> { v: T; next: raw L<W<T>>; }` and a local `L<i32>` | exactly one E10305, under 10 s | AR-13 |
| ST-22 | `f<T>` calls `f<P<T, T>>` through a second function (doubling) | exactly one E10305, under 10 s, peak RSS under 1 GiB | AR-13, AR-25 |
| ST-23 | a finite chain: `W<…<i32>…>` 30 levels deep passed to a generic function | accepted | AR-25 |

### Literals (03-03)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-24 | `let a = 2147483648;` | E10202 (golden `E10202_unannotated_literal_overflow.clo`) | AR-6 |
| ST-25 | `let c = 4294967296;` | E10202 | AR-6 |
| ST-26 | `const C = 3000000000;` inside a function | E10202 | AR-14 |
| ST-27 | `println($"{3000000000}");` | E10202 | AR-14 |
| ST-28 | `let a = -2147483649;` and, separately, `let b = -3000000000;` | E10202 each | AR-14 |
| ST-29 | `let a = -2147483648;` printed | accepted; prints `-2147483648` | AR-6 |
| ST-30 | `let a = 2147483647;` printed | accepted; prints `2147483647` | AR-6 |
| ST-31 | `let u: u32 = 1;` then `println($"{u + 4000000000} {u > 3000000000}");` and `u += 3000000000;` printed | accepted; prints `4000000001 false` then `3000000001` | AR-14, AR-26 |
| ST-32 | `let h: u32 = u32(2166136261);` printed | accepted; prints `2166136261` | AR-14 |
| ST-33 | `let b = 0xFFFFFFFF;` and `let c = 0b11111111111111111111111111111111;` printed | accepted; prints `-1 -1` (unchanged) | AR-6 |
| ST-34 | `let x: i64 = 3000000000;` printed | accepted; prints `3000000000` | AR-6 |
| ST-35 | `func f(x: i64): i64 { return x; }` and `f(3000000000)` printed | accepted; prints `3000000000` | AR-14 |
| ST-36 | a program importing `std.iff` and calling its hash (`stdlib/std.iff.clo:324`) on `hosted-amiga-13` | accepted (emit + m68k build) | AR-14 |

### Field moves out of temporaries (03-04)

`Tok` is a handle whose deleter prints `drop <n>`; `Pair { a: Tok; b: Tok; }`; `makePair(x, y)`
returns `Pair { a: tok(x), b: tok(y) }`; `show(t)` prints `use <n>`.

| # | Input | Expected | Source |
|---|---|---|---|
| ST-37 | `let t: Tok = makePair(1, 2).a; show(t); println("end");` | accepted; prints `drop 2`, `use 1`, `end`, `drop 1`; ASan clean | AR-20 |
| ST-38 | `let t: Tok = makeOuter(1, 2, 3).p.a;` (`Outer { p: Pair; c: Tok; }`) then `show(t); println("end");` | accepted; the remainder (`2`, `3`) dropped before `use 1`; `drop 1` after `end`; ASan clean | AR-20 |
| ST-39 | `let t: Tok = (c ? makePair(1, 2) : makePair(3, 4)).a;` with `c = true` | accepted; `drop 2` before `use 1`; ASan clean | AR-20 |
| ST-40 | `let t: Tok = Pair { a: tok(1), b: tok(2) }.a;` | accepted; `drop 2` before `use 1`; ASan clean | AR-20 |
| ST-41 | `consume(makePair(1, 2).a);` (a `take` parameter) and `return makePair(3, 4).a;` | accepted; the remainder of each dropped at its statement's end; ASan clean | AR-20 |
| ST-42 | `func first<T>(x: T, y: T): T { return mk<T>(x, y).a; }` with `T = String` | accepted; prints the first string; ASan clean | AR-20 |
| ST-43 | `let x: String = job.inner.name;` (owned local, nested path) | E10026 (golden `E10026_nested_partial_move.clo` unchanged) | AR-20 |
| ST-44 | `let t: Tok = xs[0].a;` (element of a local array of `Pair`) | E10026 | AR-20 |

### `embed` (03-05)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-45 | module `const LEVEL: u8[16] = embed("assets/logo.bin");` | exactly one `error E90006: 'embed' is not yet supported`, no E10224, no C (golden `E90006_embed_staged.clo`) | AR-18 |
| ST-46 | function-local `const DATA: u8[16] = embed("assets/logo.bin");` | exactly one E90006 | AR-21 |
| ST-47 | module `let palette: u8[64] = embed("assets/logo.bin");` | exactly one E90006 | AR-21 |
| ST-48 | function-local `let data: u8[16] = embed("assets/logo.bin");` | exactly one E10213 (golden unchanged) | AR-18 |
| ST-49 | module `const N: usize = len(embed("assets/logo.bin"));` | exactly one E90006, no E10224 | AR-18 |
| ST-50 | `clc --explain E20009` and `clc --explain E90006` | each prints its registry row (first line and help) | AR-11, AR-18 |

## Test Categories

### Specification tests
| File | ST cases |
|---|---|
| `compiler/tests/front_end_limits_spec_test.rs` | ST-1..ST-13, ST-15..ST-50 |
| `compiler/tests/lsp_spec_test.rs` (new case) | ST-14 |
| `spec/tests/compile-fail/` new goldens | E20009, E90006, E10202 (unannotated) |
| amended (AR-21) | `def_strict_build_integrity_spec_test.rs` st33const, st33global, module const |

### Implementation tests (`compiler/tests/front_end_limits_impl_test.rs` and unit tests)
| Pin | Priority |
|---|---|
| the parser counters rise and fall per construct; the sub-parser inherits them | High |
| every route builds a `Parser` (no route parses without the bound) | High |
| `run_on_compiler_stack` re-raises a panic payload; a spawn failure path prints the message | High |
| the three entry points call `run_on_compiler_stack` | High |
| the explicit containment check covers each `TyKind` constructor | High |
| the three collectors take `Diagnostics` and test the three caps | High |
| `Radix` is set by the lexer for each form; `ExprKind::Int` carries it | Med |
| pending defaults are cleared by adaptation and casts | High |
| `embed` reports from one place per site (no E10224 after E90006) | Med |

### Integration and end-to-end
- `make check`, `make asan` per phase; `make verify` at the end (AR-7).
- Emission-integrity: base/head emitted-C diff over the spec corpus, `examples/`, `benchmarks/`
  is empty for Phases 3 and 5 (accepted programs unchanged).
- Windows: ST-1..ST-6 inputs with the Windows release `clc` (AR-7).

## Test Data
Generated sources are built by the test helpers (no large fixture files), except the three goldens.

## Verification Checklist
- [ ] All ST cases defined with concrete input/output pairs
- [ ] Every ST case traces to the register
- [ ] Spec tests written before implementation; red phase run and recorded per phase
- [ ] All spec tests pass after implementation
- [ ] Impl pins written; existing pins changed only where AR-21 authorizes
- [ ] `make verify` passes
