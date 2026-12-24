# Testing Strategy: Typed C emission and `clc-ir` (G4)

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

| Code type | Target |
|---|---|
| Printer, identifiers, declarators, equality | every node kind and constructor has a test |
| Records and resolutions | every record and each lookup order has a test |
| Emitter conversion | byte identity on the corpus and the fixture set; existing suites unchanged except the two boundary suites (AR-03) |
| Switch changes | each has a program that fails at the baseline, and a strict C build |

Tests in `clc` drive the compiler; `codegen::ctree` is public in the backend crate so its spec test can build trees. End-to-end coverage is the existing corpus, differential and FS-UAE legs.

## Test Slices & Groups

N/A — full verify only. The project has no test map; phases gate with `make gate`.

## 🚨 Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

> **IMMUTABLE ORACLE RULE:** Do not change these expectations to match the implementation.

A case named by its issue uses the issue's program unchanged; the test file holds the text. ST-16, ST-17, ST-18 and ST-24 are withdrawn because their issues are re-batched ([01](01-requirements.md)); the numbers are not reused.

### Printer and tree

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-01 | Identifier constructors: locals `int`, `count`, `EOF_2`, `__LINE__`; function `run` of module `Demo.Copy` | `int_0`, `count`, `EOF_2_0`, `__LINE___0`; `cl_Demo_Copy_run` | RD-04 AC4 |
| ST-02 | `a - group(b - c)`; `group(a)`; `member(group(*p), x)` | `a - (b - c)`; `(a)`; `(*p).x` | RD-04 AC4 |
| ST-03 | Program literal bytes `"`, `\`, newline, tab, `0xE9`, then `7` | `\"`, `\\`, `\n`, `\t`, `\351`, `7` | RD-04 AC4; AR-21 |
| ST-04 | `#line 3` for the paths `C:\a"b.clo`, `a??=b.clo` and one holding a tab | `C:\\a\"b.clo`, `a?\?=b.clo`, `\011` in the third | RD-04 AC4 |
| ST-05a | A `return` statement over nested groups, 65,536 levels in all, then 65,537, in function `f`, on the compiler stack (`run_on_compiler_stack`) | the first prints and drops; the second panics with `internal compiler error: C printer: nesting deeper than 65536 levels in f` | RD-04 AC4; AR-02 |
| ST-05b | `clc` in a debug build with `CLORRAINE_FORCE_C_NESTING=1` on a one-function program; the same program without it | exits 101 with `internal compiler error: C printer: nesting deeper than 1 levels in cl_str`, the first function of the prelude, and writes no file; exits 0 | RD-04 AC4; AR-02 |
| ST-06 | In one body: statement lines 4, 4, 5, then a close line 5 as the last node; two item lines 7, 7 in one print call | `#line` 4, 5, 5; then 7, 7 | AR-17; spec 17 §11 |
| ST-07 | `func f(x: u8): u8` returning 1,021 chained `~` on `x` | compiles and builds under `-Wall -Wextra -Werror`; the program is also in the fixture set of ST-33 | AR-02; RD-04 AC3 |
| ST-08 | Declarator nodes for `x`: array 2×3 of `i32`; array 3 of pointer to `i32` (the source type `raw i32[3]`); pointer to an `i32` array of 3; function returning a pointer to `u8`; function returning a function pointer; array of 2 function pointers; a boxed value; the initializer lists `{0}`, `{ 1, 2 }` and nine values in rows | `i32 x[2][3]`; `i32 * x[3]`; `i32 (*x)[3]`; `u8 * x(void)`; `i32 (*x(void))(i32)`; `i32 (*x[2])(i32)`; `void * x`; the lists as written, the last as a row of eight and a row of one, each ending in a comma | AR-13 (today's text); spec grammar (`raw u8[4]` is an array of pointers) |

### Declarations

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-09 | `struct P { x: u8; } struct S { f: func(P[][2]): u8; }` | builds under `-Werror` on host and m68k GCC | RD-04 AC5; #198 |
| ST-10 | `struct S { x: u8; f: func(S[][2]): u8; }`; and `struct A { x: u8; f: func(B[][2]): u8; } struct B { a: A; }` | both build on host GCC, m68k GCC and vbcc | AR-22 |
| ST-11 | #125's `Array<u8[]>` program | builds and prints `98` | #125 |
| ST-12 | `func f(fs: (func(i32[]): i32)[]): i32` | builds under `-Werror` | AR-22 |
| ST-37 | `struct A { f: func(B[2]): u8; } struct B { x: u8; }`; and `struct A<T> { p: raw T; }` with `struct Z { x: i32; }`, used as `A<Z[2]>` | builds under `-Werror` on host and m68k GCC | AR-22; #353 |
| ST-13 | Every emission-diff input whose C built before the ordering step | the step reports no difference for it | AR-22; RD-04 AC3 |
| ST-14 | `struct W<T> { v: T; } const N: usize = sizeof(W<u8>);`, print `N`; the same with `let n: usize = sizeof(W<u8>);` | builds and prints `1` | #178 |
| ST-38 | `struct P<T> { v: T; } struct B<T> { p: P<T>; }` with `const N: usize = sizeof(B<u8>)`; `struct L<T> { v: T; next: raw L<L<T>>; }` with `const N: usize = sizeof(L<u8>)`; `struct F<T> { v: T; f: func(F<F<T>>[2]): u8; }` with `const N: usize = sizeof(F<u8>)`; `struct M<T> { v: T; } struct G<T> { v: T; f: func(M<T>[][2]): u8; }` with `const N: usize = sizeof(G<u8>)` | all but `F` build under `-Werror`; `clc` ends within 10 s with exit 0 on all four | #178; AR-39 |

### Names

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-15 | #238's module with its own `Write(n: i32)` and `std.io`, printing `v: {Write(1)}` | builds and prints `v: 2` | #238 |
| ST-19 | #349's three modules with `import { helper as main }` | builds and exits 0 | #349 |
| ST-43 | `func cl_box_alloc__i32(): raw u8` that prints `captured`, and `let b: Box<i32> = boxNew<i32>(41);` | builds under `-Werror`, prints nothing, exits 0 | AR-09; PF-031 |

### Spelling

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-20 | `S {}` with `m: u8[8][3]`; `C {}` with `struct A { a: i32; b: i32; } struct B { a: A; b: A; } struct C { a: B; b: B; }`; `Line {}` with `struct P { x: f32; y: f32; } struct Line { a: P; b: P; }`; a literal whose field starts with a `static str` | builds under `-Wall -Wextra -Werror` on host and m68k GCC, and on vbcc; the fields read 0 | #179; AR-23 |
| ST-21 | `func make<T>(): i32 { let w: T = T {}; return 0; }` with `enum E: u8 { a, b }` and `struct S { v: i32; }`: `make<E>()`, `make<i32>()`, `make<S>()` and `make<i32[3]>()` | builds; `main` returns 0 | #181 |
| ST-22 | On hosted-amiga: #332's program; and `c ? null : null` as a returned `String?`, as a `String?` argument, as a returned `Box<i32>?`, and as a `String?` field of `struct H { a: i32; f: String?; }` in `H { a: 1, f: … }` and in `H { f: …, a: 1 }` | builds with m68k GCC and vbcc; the first prints `n` under vamos | #332; AR-41 |
| ST-23 | `println("a??=b")`; a template literal holding `??/` | builds under `-Werror`; prints the source characters | #346 |
| ST-25 | #344's `helper` with the call on line 4 and the brace on line 5 | directives 4, 5, 4 in its body, the last before `return;` | #344 |

### Controls that pass at the baseline

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-26 | #106: array literals as an argument and indexed in module initializers | prints `123 2` | #106 |
| ST-27 | #113: `P { a: counter, b: next() }.a` and `Inner { row: [3, 4] }.row[0]` | print `0` and `3`; vbcc builds both | #113 |
| ST-28 | #190: a 1,000-level struct chain with only a `take` parameter | the C builds in under 10 s | #190 |
| ST-39 | On hosted-amiga: `let f: File? = null; if (f == null) { let r: i32 = unsafe Probe(null); return r; }` with `import { File } from std.io` and `ffi amiga { func Probe(f: File?): i32; }` | builds under `-Werror`; the comparison is `(f == 0)` and the call `Probe(0)`, before and after S4 | AR-41 |
| ST-44 | On hosted-amiga: `c ? null : null` as a returned `File?`, as a `File?` argument, and as a `File?` field in both literal forms of ST-22 | builds under `-Werror`; the C is the same before and after S4 | AR-41 |
| ST-40 | A block that owns a `String` and ends in `} foo();` | a directive for that line stands directly before the `foo` call, after the block's cleanup, before and after S8 | AR-17; spec 17 §11 |

`deep_type_walks_spec_test.rs` (`D20 {}`, `D24 {}`, `V8 {}` in 10 s each) is the control for the limit of S3.

### Boundary and process

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-29 | Manifests and crate roots | `clc-cbackend` depends only on `clc-ir`; `clc-ir` on no member; both forbid unsafe code; no facade module | RD-04 AC1 |
| ST-30 | Backend source text that names `clc_ir::build` (directly, by alias, in a group), calls `recipes` or `recipe_ids`, or calls a mutator as a method or as `Type::method`; and the real sources | the boundary test rejects each and accepts the real sources | AR-12 |
| ST-31 | Source scan of `clc-cbackend` | `format!`, `write!`, `writeln!`, `push_str` only where [03-03](03-03-conversion.md) §4 lists them; runtime text items built only in `setup.rs`; no `Verbatim`, no `bridge_text` | RD-04 AC2, Must 1 |
| ST-32 | A program with two `ffi` clashes and one generic-name clash: human, JSON, `--max-errors=1` | code, text, order and count equal the baseline's; exit status equal; no C file | AR-19 |
| ST-33 | `make emission-diff` against the G4 baseline at every step before phase 8, and on the fixture set | 0 differences | RD-04 AC3 |
| ST-34 | `same_c` and `same_object` on tree pairs: equal trees; `a[i]` with `*(&(a[i]))`; `(a)` with `a`; `-5` as an integer and as a negated 5; `a - b - c` nested left and, without a group, right; `a` with `b` | `same_c`: yes, no, no, yes, yes, no; `same_object`: yes, yes, yes, yes, yes, no | AR-15 |
| ST-35 | Bridges after phase 6 | neither `bridge_text` nor `Verbatim` is defined or used | AR-14 |
| ST-42 | For each of the ten comparison sites in [02](02-current-state.md): a program that stores a value of a counted handle type into the place it came from (a local, a struct field, an array element, a conditional arm, a fill, a take through a raw pointer), and one that stores a different value there | every handle is released exactly once, under ASan; the first program's value is unchanged | AR-15 |
| ST-36 | `make bench-compare` against the G4 baseline | within 1% for GCC and vbcc text and vamos instructions | RD-04 AC6 |
| ST-41 | The facade record after phase 2 | no `printer` row; none of `Consts`, `Modules`, `Sema`, `Types`, `load`, `init_graph`, `resolve_ty`, `resolve_ty_folded`, `int_literal_value` or an `ast` item outside `ops` | RD-04 Must 5; AR-05, AR-06 |

## Test Categories

### Specification Tests

| Test File | ST Cases | Component |
|---|---|---|
| `compiler/tests/typed_c_tree_spec_test.rs` | ST-01–ST-04, ST-05a, ST-06, ST-08, ST-34 | tree, printer |
| `compiler/tests/typed_c_emission_spec_test.rs` | ST-05b, ST-07, ST-09–ST-12, ST-14, ST-15, ST-19–ST-28, ST-32, ST-37–ST-40, ST-42–ST-44 | emitted C |
| `compiler/tests/typed_c_source_spec_test.rs` | ST-31, ST-35 | backend sources |
| `compiler/tests/backend_boundary_spec_test.rs`, `drop_boundary_spec_test.rs` (rewritten, AR-03) | ST-29, ST-30; ST-41 until phase 7 rewrites the suite | crate boundary |

ST-13, ST-33 and ST-36 are command runs recorded in `05-findings.md`. Cases for a later phase are held with `#[ignore = "<reason>"]`; the phase that fixes them removes the hold.

### Implementation Tests

| Test File | Description | Priority |
|---|---|---|
| `compiler/tests/declaration_records_impl_test.rs` | record orders and resolvers, lookup orders, where the entry and slice lookups start, names and fields without a record |
| `compiler/tests/typed_c_conversion_impl_test.rs` | the converted-file rule ([03-03](03-03-conversion.md) §1) |
| `compiler/tests/typed_c_emission_impl_test.rs` | order stability, one pin per switch change; every fixture entry compiles with exit 0 on the profiles it is for (all four unless its `// profiles:` line names fewer, AR-45) and is rejected on the others, so a rejected fixture cannot count as identical | High |
| unit tests in `codegen/ctree/*` | every node kind and layout form | High |
| `tools/emission/tests/` | the fixture directory in the inputs; the new flag | Medium |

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
- `compiler/tests/fixtures/typed_c_emission/`: programs for shapes the corpus lacks: `ffi` with an aliased enum, a `const`-sized slice in an initializer, same-named enums with different backings, hooks, closures in generic bodies, returning defers, `Box` chains, forced drop helpers over deep arrays, an array of `Library` handles, null conditionals, import aliases of a function, a type and a struct literal (#352), functions named `cl_hooktramp_0` and `cl_box_alloc__i32`, a slice of `const` extent in an initializer.
- An entry is a file directly in that directory. The emission diff compiles one file per job, so an entry of several modules names the others, which sit in `modules/`, in its `// cli:` line. The tool and the compile test take the entries only.

### Mock Requirements
- None.

## Verification Checklist
- [x] All ST cases have concrete inputs and outputs and a source
- [x] Specification tests written before implementation, red result recorded
- [x] All specification tests pass after implementation, unchanged but for the rulings in the last but one row; two cases stay ignored for #114 and #148
- [x] Implementation tests cover edge cases and internals
- [x] No regressions; no spec test changed beyond AR-03 and the owner's later rulings (AR-51, AR-55, AR-56)
- [x] Escaping and boundary cases (ST-03, ST-04, ST-23, ST-29, ST-30) pass
