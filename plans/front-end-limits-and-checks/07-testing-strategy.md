# Testing Strategy: Front-end limits and checks

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

| Code type | Target |
|---|---|
| Changed parser, checker, collector, and predicate paths | Every changed branch exercised by an ST case or an implementation pin |
| Existing behavior of the touched paths | Unchanged; every existing suite passes (`make check`) |

- **Naming.** Test names state behavior: `should_<expected>_when_<condition>`.
- **Accepted cases.** Every "accepted" case also builds the emitted C with the host strict line.
  When it runs a program, it also runs under host AddressSanitizer through the suite's own `RDC_ASAN`
  branch, copied from `conditional_projection_integrity_spec_test.rs:212-215`. That branch makes
  `make asan` discover the suite.
- **Time limits.** Each deep or recursive case runs the debug `clc` (the build the suites spawn)
  under a 10-second limit, polled with `try_wait`. A timeout or a signal fails the case.
- **Peak memory.** ST-22 polls `/proc/<pid>/status` (`VmHWM`) while the child runs, and takes the
  largest value seen.
- **Where cases at the limit run.** They spawn the binary, or run in process on
  `stack::spawn_with_stack`, never on the 2 MiB libtest thread.

## Test Slices & Groups

| Slice | Tier | Test files | Sources | Gate |
|---|---|---|---|---|
| front-end limits | task | `compiler/tests/front_end_limits_spec_test.rs`, `compiler/tests/front_end_limits_impl_test.rs`, `compiler/tests/compile_fail_spec_test.rs`, `compiler/tests/stage_spec_test.rs` | `parse/`, `analysis.rs`, `stack.rs`, `sema/`, `types/`, `borrow.rs`, `own/generics.rs`, `consts/` | task |
| whole compiler | release | `make check`, `make asan`, `make verify` | all | phase / plan |

**Task verify evidence**: `compile_fail_spec_test` + `stage_spec_test`: 59 tests observed,
2026-12-01 10:04 (the new suites are added by task 1.1.1).

## 🚨 Specification Test Cases

> Derived from 01-requirements, the 03 documents, the frozen spec, the register, and the preflight
> report. **Immutable oracle:** an implementation that does not match is wrong. Test code quotes the
> behavior in plain language, never these IDs.

- **Programs.** Each case is a complete file: `module m;`, the imports it needs
  (`import { println } from std.io;`), and `func main(): i32 { … return 0; }`. It uses the `host`
  profile unless stated.
- **"Accepted"** means `clc` exits 0, the C builds under the strict host line, and the stated output
  appears.
- **"Guard"** marks a case that already passes at HEAD and must keep passing.

### Nesting (03-01)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-1 | `func id(x: i32): i32 { return x; }`; in `main`: `let x: i32 = id(id(…id(1)…));` with 1,000 nested calls, then `println($"{x}");` | Accepted; prints `1` | AR-9, AR-12 |
| ST-2 | `let x: i32 = 1 + 1 + … + 1;` with 1,000 terms; `println($"{x}");` | Accepted; prints `1000` | AR-9 |
| ST-3 | `let x: i32 = ((…(1)…));` with 1,000 nested parentheses; `println($"{x}");` | Accepted; prints `1` | AR-9 |
| ST-4 | 1,000 nested blocks `{ { … } }` in `main`, then `return 0;` | Accepted | AR-9, PF-004 |
| ST-5 | `let v: i32 = 999;` and an `if (v == 0) { println("0"); } else if (v == 1) …` chain of 1,000 arms, each printing its index | Accepted; prints `999` (passes on the base too) | AR-9 |
| ST-6 | ST-1..ST-5 with 1,100 instead of 1,000 | Each: exactly one `error E20009: nesting is deeper than the compiler supports`, nonzero exit, no C file | AR-2, AR-9, AR-11 |
| ST-7 | The file `module m;` + newline + `func main(): i32 {` + newline + `    return ` followed by 500,000 `(` and nothing else (no closers) | Exactly one E20009 and no other diagnostic, nonzero exit, no signal, under 10 s | AR-8, AR-22, PF-006 |
| ST-8 | `println($"{((…1…))}");` with 1,100 parentheses inside the placeholder | Exactly one E20009 | AR-23, PF-005 |
| ST-9 | `struct W<T> { v: T; }`; a function parameter of type `W<…<i32>…>` with 63 `W` (64 levels) | Accepted (guard) | AR-10, AR-27 |
| ST-10 | The same type with 64 `W` (65 levels) | Exactly one E20009 | AR-10 |
| ST-11 | Two functions, each with 1,100 nested parentheses | Exactly one E20009 and no other diagnostic from that file | AR-11, AR-22, PF-005 |
| ST-12 | `clc --parse-only` on the ST-7 file | Exactly one E20009, nonzero exit, no signal | AR-8 |
| ST-13 | `clorraine --doc` on the ST-7 file | Exactly one E20009, no signal | AR-8 |
| ST-14 | The LSP: `didOpen` of the ST-7 file, then `textDocument/documentSymbol` and `hover` on that file, then `shutdown` and `exit` | A `publishDiagnostics` with E20009; both requests answered; exit code 0 | AR-8, AR-11, AR-12 |
| ST-50 | `clc --explain E20009` | Prints its registry row: the first line and the help | AR-11, PF-023 |
| ST-51 | `let x: i32 = - - … - 1;` (1,000 minus signs, each followed by a space); `let b: bool = !…!true;` (1,000 `!`) | Accepted; prints `1 true`. With 1,100: exactly one E20009 | PF-003 |
| ST-52 | `let c: bool = true; let x: i32 = c ? 1 : c ? 1 : … : 0;` with 1,000 arms | Accepted; prints `1`. With 1,100: exactly one E20009 | PF-003 |
| ST-53 | `--parse-only` on `x = x = … = 1;` (1,100 assignments) and on `f()()…()` (1,100 calls) | Exactly one E20009 each, no signal | PF-001, PF-003 |
| ST-54 | `let x: i32 = ((… (1 + 1 … + 1) + 1 … + 1) …);` with k = 20 parenthesis levels, each followed by c = 20 `+ 1` terms | Accepted; prints `401` | PF-001 |
| ST-55 | The ST-54 shape with k = c = 40 (tree height about 1,600) | Exactly one E20009, no signal (today: stack overflow) | PF-001 |
| ST-56 | `--parse-only` on `let a = [[…[1]…]];` with 1,000 nesting levels, and separately with 1,100 | 1,000: exit 0. 1,100: exactly one E20009. Each under 10 s | PF-002 |
| ST-57 | `--parse-only` on `let v = x < y[x < y[ … 0 … ]];` with 400 levels | Exit 0, under 10 s | PF-002 |
| ST-58 | `func id<T>(x: T): T { return x; }`; in `main`, `id<W<…<i32>…>>(w)` with 65 type levels | Exactly one E20009 and no E20000 (the speculative path reports it) | PF-005 |
| ST-59 | `println($"{((…1…))} {((…1…))}");`, two placeholders each holding 1,100 parentheses | Exactly one E20009 | AR-11, PF-005 |
| ST-75 | `--parse-only` on `let s = $"{$"{…1…}"}";` with 100,000 nested templates | One E90005 (the first nested template) and exactly one E20009, no other diagnostic, nonzero exit, no signal, under 10 s | AR-32 |
| ST-76 | `--parse-only` on `let v = $"{a < b[$"{a < b[…0…]}"]}";` with 30 template levels, and on 150 levels of `a < b[` around one placeholder holding 150 levels of `x < y[` | Each under 10 s, no signal; the first reports exactly 29 E90005 lines (one per nested template) and nothing else, the second exits 0 | AR-33 |
| ST-60 | The LSP: `didOpen` of the ST-1 input and of the ST-5 input; `documentSymbol`, `hover`, and `definition` on each; `shutdown`, `exit` | Every request answered; no E20009; exit code 0 | PF-026 |

ST-61 is unused (retired during the preflight).

ST-1..ST-6 also run on the Windows test host with the Windows release `clc` (AR-7; 03-06 §Gates).
The results are recorded in 99, not in the Rust suite.

### Generic recursion (03-02)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-15 | `func g<T>(x: T, n: i32): i32 { if (n == 0) { return 0; } let w: W<T> = W<T> { v: x }; return g<W<T>>(w, n - 1); }` called as `g<i32>(1, 3)` | Exactly one E10305 naming `g`, under 10 s | AR-3, AR-13 |
| ST-16 | The same with `let w: T[1] = [x]; … g<T[1]>(w, n - 1)` and, separately, `let w: raw T = unsafe &x; … g<raw T>(w, n - 1)` | Exactly one E10305 each and no other error | AR-13, PF-023 |
| ST-17 | Inside `g<T>(x: T, n: i32): i32`, a call `g<i32>(1, n - 1)` when `n > 0`; `main` prints `g<i32>(5, 2)` | Accepted; prints `0` (guard) | AR-3 (DEF-397) |
| ST-18 | Inside `g<T, U>(x: T, y: U, n: i32): i32`, a call `g<U, T>(y, x, n - 1)` when `n > 0`; `main` prints `g<i32, bool>(1, true, 2)` | Accepted; prints `0` (guard) | AR-13 |
| ST-19 | `f<T>` calls `h<W<T>>`, and `h<U>` calls `f<U>` (explicit) | Exactly one E10305, under 10 s | AR-13 |
| ST-20 | The same with inferred type arguments (`h(W<T> { v: x }, n)`) | Exactly one E10305, under 10 s | AR-13 |
| ST-21 | `struct L<T> { v: T; next: raw L<W<T>>; }` and a local `L<i32>` | Exactly one E10305, under 10 s | AR-13 |
| ST-22 | `f<T>` calls `f<P<T, T>>` through a second function (doubling) | Exactly one E10305, under 10 s, peak RSS under 1 GiB | AR-13, AR-25 |
| ST-23 | A local `W<…<i32>…>` value 30 levels deep passed to `func id<T>(x: T): T` | Accepted, under 10 s (today: about 2^30 work) | AR-25, PF-008 |
| ST-62 | The same with a value of 64 levels (63 `W`) | Accepted, under 10 s | AR-27, PF-008 |
| ST-63 | `struct P<A, B> { a: A; b: B; }`, `func dup<T>(x: T): P<T, T>`, and `let x = dup(dup(…dup(1)…));` with 20 calls | Exactly one E10305 naming `dup`, under 10 s | PF-009 |
| ST-64 | `struct P<A, B> { a: A; b: B; }`, `struct S0<T> { v: T; }`, and `struct Sk<T> { f: S(k-1)<P<T, T>>; }` for k = 1..20, used nowhere | E10305, no other error code, under 10 s | PF-009 |

### Literals (03-03)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-24 | `let a = 2147483648;` | E10202 (golden `E10202_unannotated_literal_overflow.clo`) | AR-6 |
| ST-25 | `let c = 4294967296;` | E10202 | AR-6 |
| ST-26 | `const C = 3000000000;` inside a function | E10202 | AR-14 |
| ST-27 | `println($"{3000000000}");` | E10202 | AR-14 |
| ST-28 | `let a = -2147483649;` and, separately, `let b = -3000000000;` | E10202 each | AR-14 |
| ST-29 | `let a = -2147483648;` printed | Accepted; prints `-2147483648` (guard) | AR-6 |
| ST-30 | `let a = 2147483647;` printed | Accepted; prints `2147483647` (guard) | AR-6 |
| ST-31 | `let u: u32 = 1;` then `println($"{u + 4000000000} {u > 3000000000}");`, then `u += 3000000000;` and `println($"{u}");` | Accepted; prints `4000000001 false` then `3000000001` (guard) | AR-14, AR-26 |
| ST-32 | `let h: u32 = u32(2166136261);` printed | Accepted; prints `2166136261` (guard) | AR-14 |
| ST-33 | `let b = 0xFFFFFFFF;` and `let c = 0b11111111111111111111111111111111;` printed | Accepted; prints `-1 -1` (guard; unchanged) | AR-6 |
| ST-34 | `let x: u32 = 3000000000;` printed | Accepted; prints `3000000000` (guard) | AR-6, PF-012 |
| ST-35 | `func f(x: u32): u32 { return x; }` and `f(3000000000)` printed | Accepted; prints `3000000000` (guard) | AR-14, PF-012 |
| ST-36 | A program importing `std.iff` and calling its hash (`stdlib/std.iff.clo:324`) on `hosted-amiga-13` | Accepted: emit and m68k build (guard) | AR-14 |
| ST-65 | `func pick<T>(a: T, b: T): T { return b; }`, `let u: u32 = 1;`, then `println($"{pick(u, 3000000000)} {u.pick(3000000000)}");` | Accepted; prints `3000000000 3000000000` (guard) | PF-010 |
| ST-66 | `func ap(x: u32, f: func(u32): u32): u32 { return f(x); }`, `let u: u32 = 1;`, `let r: u32 = 3000000000 + ap(u, (n: u32) => { let z: u32 = n; return z; });` printed | Accepted; prints `3000000001` (guard) | PF-011 |
| ST-67 | `let m: i32 = -2147483648;` and `let k: u32 = u32(-2147483649);` printed | Accepted; prints `-2147483648 2147483647` (guard) | PF-010 |
| ST-68 | `let a = 2147483648 - 1;` and, separately, `let f: f64 = 3000000000;` | Exactly one E10202; exactly one E10200 and no E10202 (guard) | PF-010, PF-011 |
| ST-74 | `func pick<T>(a: T, b: T): T { return b; }`, `func h<T>(x: T): T { return pick(x, 3000000000); }`, `func eq<T>(x: T): bool { return x == 3000000000; }`, `let u: u32 = 1;`, then `println($"{h(u)} {eq(u)}");` | Accepted; prints `3000000000 false` (guard) | PF-010 |

### Field moves out of temporaries (03-04)

**Fixture.** `Tok`, `tok`, `idOf`, and `dropTok` are copied from
`evaluation_order_and_temporaries_spec_test.rs:895-962`, and `Pair` and `makePair` from `:2607-2614`;
`show`, `consume`, and `makeOuter` are new helpers:
- `Tok` is a handle whose deleter prints `drop <n>`;
- `struct Pair { a: Tok; b: Tok; }`;
- `makePair(x, y)` returns `Pair { a: tok(x), b: tok(y) }`;
- `show(t)` borrows and prints `use <n>`; `consume(take t)` prints `use <n>` and drops `t`.

**What the cases pin.** Acceptance, that every token is dropped exactly once, the order of the
remainder's fields, and ASan cleanliness. They do not pin *when* the remainder is released. Today
that is at scope or function exit, not at the end of the statement (AR-29; known limitation #157).

| # | Input | Expected | Source |
|---|---|---|---|
| ST-37 | `let t: Tok = makePair(1, 2).a; show(t); println("end");` | Accepted; `use 1` before `end`; `drop 1` and `drop 2` each exactly once; ASan clean (guard) | AR-20, AR-29 |
| ST-38 | `let t: Tok = makeOuter(1, 2, 3).p.a;` (`Outer { p: Pair; c: Tok; }`), then `show(t); println("end");` | Accepted; `use 1` before `end`; `drop 1`, `drop 2`, `drop 3` each exactly once, `drop 2` before `drop 3`; ASan clean (guard) | AR-20, AR-29 |
| ST-39 | `let c = true; let t: Tok = (c ? makePair(1, 2) : makePair(3, 4)).a; show(t);` | Accepted; prints `use 1`; `drop 1` and `drop 2` each exactly once; no `drop 3` or `drop 4`; ASan clean (guard) | AR-20 |
| ST-40 | `let t: Tok = Pair { a: tok(1), b: tok(2) }.a; show(t);` | Accepted; `use 1`; `drop 1` and `drop 2` each exactly once; ASan clean (guard) | AR-20 |
| ST-41 | `consume(makePair(1, 2).a);` then `show(ret());` with `func ret(): Tok { return makePair(3, 4).a; }` | Accepted; `use 1`, `use 3`; `drop 1`, `drop 2`, `drop 3`, `drop 4` each exactly once; ASan clean (guard) | AR-20 |
| ST-42 | `struct Two<T> { a: T; b: T; }`, `func mk<T>(take x: T, take y: T): Two<T> { return Two<T> { a: x, b: y }; }`, `func first<T>(take x: T, take y: T): T { return mk<T>(x, y).a; }`; `show(first<Tok>(tok(1), tok(2)));` (parameters `take` per AR-35) | Accepted; prints `use 1`; `drop 1` and `drop 2` each exactly once; ASan clean (guard) | AR-20 |
| ST-43 | `let x: String = job.inner.name;` (owned local, nested path) | E10026 (golden `E10026_nested_partial_move.clo` unchanged) (guard) | AR-20 |
| ST-44 | `let t: Tok = xs[0].a;` (element of a local array of `Pair`) | E10026 (guard) | AR-20 |
| ST-69 | `func mka(): Pair[1] { return [makePair(1, 2)]; }`; `let t: Tok = mka()[0].a;` | E10026 (guard) | AR-20, PF-014 |

### `embed` (03-05)

| # | Input | Expected | Source |
|---|---|---|---|
| ST-45 | Module `const LEVEL: u8[16] = embed("assets/logo.bin");` | Exactly one `error E90006: 'embed' is not yet supported`, no E10224, no C (golden `E90006_embed_staged.clo`) | AR-18, AR-28 |
| ST-46 | Function-local `const DATA: u8[16] = embed("assets/logo.bin");` | Exactly one E10213 (guard) | AR-28 |
| ST-47 | Module `let palette: u8[64] = embed("assets/logo.bin");` | Exactly one E10213 (guard) | AR-28 |
| ST-48 | Function-local `let data: u8[16] = embed("assets/logo.bin");` | Exactly one E10213 (golden unchanged) (guard) | AR-18 |
| ST-49 | Module `const N: usize = len(embed("assets/logo.bin"));` | Exactly one E90006, no E10224 | AR-18 |
| ST-70 | `clc --explain E90006` | Prints its registry row: the first line and the help | AR-18, PF-023 |
| ST-71 | `struct S { d: u8[len(embed("assets/logo.bin"))]; }`, and separately a local `let a: u8[len(embed("assets/logo.bin"))] = …;` | Exactly one E90006 each, no E10224 | AR-28, PF-016 |
| ST-72 | `switch (n) { case len(embed("assets/logo.bin")): … }` | Exactly one E90006, no E10213 or E10224 | AR-28, PF-016 |
| ST-73 | `enum E : u32 { A = len(embed("assets/logo.bin")), B }` | Exactly one E90006, no E10224 | AR-28, PF-016 |

## Test Categories

### Specification tests
| File | ST cases |
|---|---|
| `compiler/tests/front_end_limits_spec_test.rs` | ST-1..ST-13, ST-15..ST-59, ST-62..ST-76 (ST-61 is unused) |
| `compiler/tests/lsp_spec_test.rs` (new cases) | ST-14, ST-60 |
| `spec/tests/compile-fail/` new goldens | E20009, E90006, E10202 (unannotated) |
| Amended (AR-28, which supersedes AR-21) | `def_strict_build_integrity_spec_test.rs`: the module-`const` test only |

### Implementation tests (`compiler/tests/front_end_limits_impl_test.rs` and unit tests)
| Pin | Priority |
|---|---|
| Per counted construct: the deepest input that is accepted, and one level deeper reports E20009 | High |
| Height and descent bounds agree; a left-nested chain is bounded by height; in debug builds a recursive walk recomputes each returned tree's height and asserts it equals the height the parser tracked | High |
| The failed-speculation memo: each site is attempted once; a rewound type-argument list counts as a failure | High |
| The sub-parser hands back `too_deep`; no parser diagnostic after E20009 | High |
| Every route builds a `Parser` (no route parses without the bound) | High |
| `spawn_with_stack`: an impossible size returns `Err`; a panic is re-raised (`catch_unwind`); the thread is named `main` | High |
| The margin: the worst constructs at the limit pass the full `driver::run` pipeline on `spawn_with_stack(COMPILER_STACK_BYTES / 4, …)` | High |
| The three binary entry points call `run_on_compiler_stack`; `driver::run` and `clorraine::run` do not | High |
| The explicit containment check covers each `TyKind` constructor | High |
| The type-stage caps at instantiated types; the collectors' `tripped` flag and `own::check`'s early return | High |
| The borrow predicates' memo gives the same answers as without it | High |
| The lexer sets `Radix` for each form; `ExprKind::Int` carries it | Med |
| Pending defaults: recorded only without context and never in a type-parameter context; cleared by integer typing and casts; scoped per full expression | High |
| `embed` reports from one place per site (no E10224 after E90006; no E10213 in a `case` label) | Med |

### Integration and end-to-end
- `make check` and `make asan` per phase; `make verify` at the end (AR-7).
- Emission integrity: the base/head emitted-C diff over the spec corpus, `examples/`, and
  `benchmarks/` is empty for Phases 1, 2, 3, and 5 (accepted programs unchanged).
- Windows: the ST-1..ST-6 inputs with the Windows release `clc` (AR-7; 03-06 §Gates).

## Test Data
- The test helpers build the generated sources; there are no large fixture files, apart from the three
  goldens.
- An `#[ignore]` test writes the ST-1..ST-6 inputs for the Windows run.

## Verification Checklist
- [ ] All ST cases defined with concrete input/output pairs
- [ ] Every ST case traces to the register or the preflight report
- [ ] Spec tests written before implementation; red phase run and recorded per phase
- [ ] Every non-guard case failed before its fix; every guard case passed before and after; the accepted sizes of ST-1..ST-5 may already pass on the base where the stack suffices (their failing counterpart is ST-6)
- [ ] All spec tests pass after implementation
- [ ] Implementation pins written. Existing pins change only where this plan names them: AR-28,
      the registry row count (`dx_tooling_impl_test.rs:53`), and `stage_spec_test.rs`
      `UNACCEPTABLE_CODES`
- [ ] `make verify` passes
