# Testing Strategy: Typed C emission and `clc-ir` (G4)

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

| Code type | Target |
|---|---|
| Printer, identifiers, declarators, equality | every node kind and constructor has a test; 90% |
| Records and resolutions | every record and each lookup order has a test; 90% |
| Emitter conversion | byte identity on the corpus and the fixture set; existing suites unchanged |
| Switch changes | each has a program that fails at the baseline, and a strict C build |

Tests in `clc` drive the compiler; `codegen::ctree` is public in the backend crate so its spec test can build trees. End-to-end coverage is the existing corpus, differential and FS-UAE legs.

## Test Slices & Groups

N/A — full verify only. The project has no test map; phases gate with `make gate`.

## 🚨 Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

> **IMMUTABLE ORACLE RULE:** Do not change these expectations to match the implementation.

### Printer and tree

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-01 | Identifier constructors: locals `int`, `count`, `EOF_2`, `__LINE__`; function `run` of module `Demo.Copy` | `int_0`, `count`, `EOF_2_0`, `__LINE___0`; `cl_Demo_Copy_run` | RD-04 AC4 |
| ST-02 | `a - group(b - c)`; `group(a)`; `member(group(*p), x)` | `a - (b - c)`; `(a)`; `(*p).x` | RD-04 AC4 |
| ST-03 | Program literal bytes `"`, `\`, newline, tab, `0xE9`, then `7` | `\"`, `\\`, `\n`, `\t`, `\351`, `7` | RD-04 AC4; AR-21 |
| ST-04 | `#line 3` for the paths `C:\a"b.clo`, `a??=b.clo` and one holding a tab | `C:\\a\"b.clo`, `a?\?=b.clo`, `\011` in the third | RD-04 AC4 |
| ST-05 | A tree of 65,536 levels, then 65,537, in function `f`, on a 128 MiB stack; and `clc` in a debug build with `CLORRAINE_FORCE_C_NESTING=1` | the first prints and drops; the second panics with `internal compiler error: C printer: nesting deeper than 65536 levels in f`; `clc` exits 101 and writes no file | RD-04 AC4; AR-02 |
| ST-06 | Statement lines 4, 4, 5 in one body; a close line; two item lines with the same line | directives 4, 5; the close line prints and uses the span's last byte; both item lines print | AR-17; spec 17 §11 |
| ST-07 | `func f(x: u8): u8` returning 1,021 chained `~` on `x` | compiles; the C is the baseline's and builds under `-Wall -Wextra -Werror` | AR-02; RD-04 AC3 |
| ST-08 | Declarators: `i32[2][3]`, `raw i32[3]`, a function returning `raw u8`, a function returning a function pointer, an array of function pointers, a boxed value | `i32 x[2][3]`, `i32 (*x)[3]`, `u8 * x(void)`, `i32 (*x(void))(i32)`, `i32 (*x[2])(i32)`, `void * x` | AR-13 (today's text) |

### Declarations

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-09 | `struct P { x: u8; } struct S { f: func(P[][2]): u8; }` | builds under `-Werror` on host and m68k GCC | RD-04 AC5; #198 |
| ST-10 | `struct S { x: u8; f: func(S[][2]): u8; }`; and `struct A { x: u8; f: func(B[][2]): u8; } struct B { a: A; }` | both build on host GCC, m68k GCC and vbcc | AR-22 |
| ST-11 | #125's `Array<u8[]>` program | builds and prints `98` | #125 |
| ST-12 | `func f(fs: (func(i32[]): i32)[]): i32` | builds under `-Werror` | AR-22 |
| ST-13 | Every emission-diff input whose C built before the ordering step | the step reports no difference for it | AR-22; RD-04 AC3 |
| ST-14 | `struct W<T> { v: T; } const N: usize = sizeof(W<u8>);`, print `N` | builds and prints `1` | #178 |

### Names

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-15 | #238's module with its own `Write(n: i32)` and `std.io`, printing `v: {Write(1)}` | builds and prints `v: 2` | #238 |
| ST-16 | `dbl.ap(3)` with `ap<T>(f: func(T): i32, x: T)` | builds and prints `6` | #218 |
| ST-17 | #148's modules `a` (`Color.Red = 1`) and `b` (`Color.Red = 7`) | prints `a 1 b 7` | spec 10; #148 |
| ST-18 | A user `cl_assert_fail(p: raw u8, n: u32)` and a failing `assert(x == 2, "boom")` | the program stops with `error E11213` and prints nothing after it | #348 |
| ST-19 | #349's three modules with `import { helper as main }` | builds and exits 0 | #349 |

### Spelling

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-20 | `S {}` with `m: u8[8][3]`; `C {}` over nested structs; a literal that omits such a field | builds under `-Wall -Wextra -Werror` on host and m68k GCC, and on vbcc; the fields read 0 | #179; AR-23 |
| ST-21 | `make<E>()` with `let w: T = T {};` | builds; `main` returns 0 | #181 |
| ST-22 | `let z = c ? null : null;` on hosted-amiga | builds with m68k GCC and vbcc; prints `n` under vamos | #332 |
| ST-23 | `println("a??=b")`; a template literal holding `??/` | builds under `-Werror`; prints the source characters | #346 |
| ST-24 | `let b: Box<i32> = boxNew<i32>(41); let u: i32 = unsafe (*b)++;` | builds and `u` is 41 | #114 |
| ST-25 | #344's `helper` with the call on line 4 and the brace on line 5 | directives 4, 5, 4 in its body, the last before `return;` | #344 |

### Controls that pass at the baseline

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-26 | #106: array literals as an argument and indexed in module initializers | prints `123 2` | #106 |
| ST-27 | #113: `P { a: counter, b: next() }.a` and `Inner { row: [3, 4] }.row[0]` | print `0` and `3`; vbcc builds both | #113 |
| ST-28 | #190: a 1,000-level struct chain with only a `take` parameter | the C builds in under 10 s | #190 |

### Boundary and process

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-29 | Manifests and crate roots | `clc-cbackend` depends only on `clc-ir`; `clc-ir` on no member; both forbid unsafe code; no facade module | RD-04 AC1 |
| ST-30 | A backend copy that names `clc_ir::build`, lists recipes, or builds a `RecipeId` | the isolated `cargo check -p clc-cbackend` fails; the source test rejects each | AR-12 |
| ST-31 | Source scan of `clc-cbackend` | `format!`, `write!`, `push_str` only where [03-03](03-03-conversion.md) §4 lists them; no `Verbatim`, no `render` bridge | RD-04 AC2 |
| ST-32 | A program with two `ffi` clashes and one generic-name clash: human, JSON, `--max-errors=1` | code, text, order and count equal the baseline's; exit status equal; no C file | AR-19 |
| ST-33 | `make emission-diff` against the G4 baseline at every step before phase 8, and on the fixture set | 0 differences | RD-04 AC3 |
| ST-34 | `same_c` and `same_object` on generated tree pairs | equal to comparing the printed and the peeled text | AR-15 |
| ST-35 | Bridge use counts | never grow between steps; zero after phase 6 | AR-14 |
| ST-36 | `make bench-compare` against the G4 baseline | within 1% for GCC and vbcc text and vamos instructions | RD-04 AC6 |

## Test Categories

### Specification Tests

| Test File | ST Cases | Component |
|---|---|---|
| `compiler/tests/typed_c_tree_spec_test.rs` | ST-01–ST-06, ST-08, ST-34 | tree, printer |
| `compiler/tests/typed_c_emission_spec_test.rs` | ST-07, ST-09–ST-28, ST-32 | emitted C |
| `compiler/tests/typed_c_source_spec_test.rs` | ST-31, ST-35 | backend sources |
| `compiler/tests/backend_boundary_spec_test.rs`, `drop_boundary_spec_test.rs` (rewritten, AR-03) | ST-29, ST-30 | crate boundary |

ST-13, ST-33 and ST-36 are command runs recorded in `05-findings.md`. Cases for a later phase are held with `#[ignore = "<reason>"]`; the phase that fixes them removes the hold.

### Implementation Tests

| Test File | Description | Priority |
|---|---|---|
| `compiler/tests/typed_c_emission_impl_test.rs` | record orders and resolvers, lookup orders, order stability, one pin per switch change | High |
| unit tests in `codegen/ctree/*` | every node kind and layout form | High |
| `tools/emission/tests/` | the two new flags | Medium |

### Integration Tests

| Test | Components | Description |
|---|---|---|
| ASan, UBSan, drop-helper legs | emitter and runtime | ownership code is unchanged by the comparisons |
| `make differential`, `make corpus-amiga` | host and m68k | same output on both |

### End-to-End Tests

| Scenario | Steps | Expected Result |
|---|---|---|
| Full acceptance | `make verify` at close-out | every leg passes |

## Test Data

### Fixtures Needed
- `compiler/tests/fixtures/typed_c_emission/`: programs for shapes the corpus lacks: `ffi` with an aliased enum, a `const`-sized slice in an initializer, same-named enums with different backings, hooks, closures in generic bodies, returning defers, `Box` chains, forced drop helpers over deep arrays, null conditionals.

### Mock Requirements
- None.

## Verification Checklist
- [ ] All ST cases have concrete inputs and outputs and a source
- [ ] Specification tests written before implementation, red result recorded
- [ ] All specification tests pass after implementation, unchanged
- [ ] Implementation tests cover edge cases and internals
- [ ] No regressions; no spec test changed beyond AR-03
- [ ] Escaping and boundary cases (ST-03, ST-04, ST-23, ST-29, ST-30) pass
