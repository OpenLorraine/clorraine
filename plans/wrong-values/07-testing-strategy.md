# Testing Strategy: Wrong values and memory errors

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

Specification cases run on the host with the strict flags and with the sanitizers, and on `hosted-amiga` under `vamos`, unless the row says otherwise. Helpers: `P { s: String; n: i32 }`; `mkP()`, `ns()`, `own()` print and return a new value; `eat` takes a `String`; `nb(v)` prints and returns `v`.

- The generator (R1) proves R2 to R5 and R8 as far as its families reach (AR-16).
- Coverage goal: every row of the causes table in [02](02-current-state.md) has a case that fails before its fix.

## 🚨 Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

### Generator

| # | Input | Expected | Source |
|---|---|---|---|
| ST-01 | Model of `P { s: mkP(1).s, n: ni(2) }` and of `nb(1, false) && eat(ns(2)) > 0` | `P1`, `i2`; `b1` only | R1; spec 04 §3 |
| ST-02 | The same family and seed on two Python versions | byte-equal programs and outputs | AR-22 |
| ST-03 | A pack with one function whose expected output is changed by hand | the report names that function, its seed, both lines, and exits 1 | R1 |
| ST-04 | A debug run on a program that stops with `nested effect`; one that stops with another message | allowed; reported | AR-18 |

### Skipped operands

| # | Input | Expected | Source |
|---|---|---|---|
| ST-10 | `c ? 1 : i32(len(mkP().s))` and `c \|\| len(mkP().s) > 0` with `c` true | `mkP` does not run | R2; #421 |
| ST-11 | `return c && eat(ns()) > 0;` and `return (c && e) && eat(ns()) > 0;` with `c` false | `ns` does not run | R2; #421 |
| ST-12 | `for (let i: i32 = 5; i > 0 && len(same(own(i))) > 9; i--) { k++; }` | `own 5` once, `k` is 0 | R2; #371 |
| ST-13 | `for (; len(same(own(1))) > 9; )` | one `own`, no leak, accepted by a debug `clc` | R2; #371 |
| ST-14 | `while (i < 2) { i++; let j: i32 = 0; do { j++; n++; } while (j < 2 && len(own(j)) > 0); }` | ends; `n` is 4 | R2; #371 |
| ST-15 | `c && eatT<T>(!c ? mk("x") : a) > 0` at `String`, `c` false | `mk` does not run, no leak | R2; #391 |
| ST-16 | `ok ? Pair { a: c ? say("BAD") : say("bad"), b: say("x") } : Pair { a: say("good"), b: say("y") };` with `ok` false | `good`, `y` | R2; #312 |
| ST-18 | `x = 1 + (c ? eatP(mkP(4)) : z[1]);`, also with the arms exchanged, with a field `r.a[1]` and as the condition of an `if`; `c` picks the element | `mkP` does not run | R2; #421 |
| ST-19 | `yes() && xs[idx()].n > 0`, `i < 0 ? 0 : i32(len(names[i]))`, `i32(len(c ? a[0] : s))`, in every kind of statement | the element the index names; every array and variable is the same afterwards | R2, R5; #425; spec 03 |
| ST-17 | Every skippable position with every effect (call, owned call, part of a call, `++`, trap) | nothing of the skipped side runs or traps | R2 |

### Order, views, roots

| # | Input | Expected | Source |
|---|---|---|---|
| ST-20 | `a = [mkP(1).s, same(ns(2))];` and `eatP(P { s: mkQ(1).p.s, n: i32(len(ns(2))) });` | source order | R3; #420 |
| ST-21 | `p = P { s: c ? ns(1) : ns(2), n: mkP(3).n };` as `let`, assignment, argument, element | source order | R3; #420 |
| ST-22 | `G { i: [I { x: c ? n("1") : n("0"), y: n("2") }], s: n("3") }` | `1`, `2`, `3` | R3; #331 |
| ST-23 | `l("1") != i32(len(ns("2")))` as the condition of `for`, `while` and `do` | `1`, `2` in each round | R3; AR-12 |
| ST-24 | `Z { z: g, n: bump() }`, where `bump` changes the module array `g` | the elements before the change | R3; AR-19 |
| ST-25 | `[; ticks]` with a `volatile` module value | one read in the C, before the stores | R3; AR-20 |
| ST-26 | `slice(mkS().a, lo(), hi())` with a fixed array `a` | `mkS`, `lo`, `hi` | R3; #341 |
| ST-27 | `func first(a: String[2]): str { return a[0]; }`, also `a[i]`, `a[1][0]`, a conditional, a loop, `borrow a` | the caller's element is unchanged; no leak | R4; #372 |
| ST-28 | `c ? P { s: own(), n: 3 }.n : re(borrow p).n`; `i32(len((f \|\| g) ? same(ns(1)) : same(ns(2))))` | 3 each, no leak | R5; #422, #423 |
| ST-28a | `$"{(g ? mkP(1) : mkP(2)).s}"`, `let v: String = (c ? mkH().p : P { … }).s;`, `[(c ? p : mkP(3)).s]`, `P { s: c ? mkP(1).s : own(2), n: 3 };` | one release each; the variable `p` keeps its field, or the program is rejected | R5; #426, #429, #430 |
| ST-28b | `lend(mk(1)[ix(1)])`; `for (borrow x in c ? HS { a: mkS(), n: one() }.a : h.a)` | `mk` before `ix`; the literal is made once | R3; #428, #427 |
| ST-29 | `for (borrow row in outer) { row = [mk().v]; }` with `outer: str[1][1]` read after the loop | `E10030` (AR-34) | R5; #424; spec 03, 16 |

### Stores and captures

| # | Input | Expected | Source |
|---|---|---|---|
| ST-30 | `*p = renew(borrow *p)` with a callee that replaces an owned field | `three`; one release each | R5; #392 |
| ST-31 | `*p = renew()` with a callee that reaches the storage through a module `raw` | as ST-30 | R5; AR-12 |
| ST-32 | `h = yes() ? H { x: p.x, y: mk("four") } : …` and `a = yes() ? [*q, *p] : …` | the moved parts live on | R5; #393 |
| ST-33 | `a = *p`, `d = *p`, `e = *p` with `p` pointing at the destination: array, struct, `String` | the value stays, no leak | R5; #395 |
| ST-34 | `return *p;` of `i32[2]`, of `String[2]`, in a conditional, in a generic body | the elements | R6; #394 |
| ST-35 | `*(&x)` and `let p = &x; (*p)[2]` of an array parameter | the elements | R6; #396 |
| ST-36 | `[borrow s] (k: i32) => …` after `eat(s)`, called and stored | `E10020` | R7; #373 |
| ST-37 | The two seeded plans of [03-03](03-03-stores-and-captures.md) | `double release`; missing second save reported | AR-24 |

### Arrays

| # | Input | Expected | Source |
|---|---|---|---|
| ST-40 | `func f(borrow b: u8[2]): i32 { b[0] = 90; return 1; }`, the same with `take` | the caller prints 10; `W10001` for `borrow` | R8; #123; spec 03 §2 |
| ST-41 | A write through `slice(x, 0, 2)` of the parameter, in the body and in a callee | the caller's array is unchanged | R8; AR-08 |
| ST-42 | A parameter read after a call that changes the caller's array through a module `raw` | the value at the call | R8 |
| ST-43 | `func st(borrow t: i32[2]): static str { t[0] = 7; return "ok"; }` | the caller's array is unchanged | R8; AR-09 |
| ST-44 | `func h(borrow b: u8[4]): u8[] { b[0] = 9; return slice(b, 0, 1); }`; the same without the store | `E10030`; accepted, a view of the caller's array | AR-09 |
| ST-45 | Rows, forwarding, function values, generic `T` at `i32[2]`, `const` | as ST-40 | R8 |
| ST-46 | `borrow x: String[2]` | the caller sees the change: a true lend | R8; spec 03 §2 |
| ST-47 | A function that only sums the elements | no copy in the C | AR-08 |
| ST-48 | An `ffi` function with an array argument | a pointer, as today | R8 |

### Names, numbers, texts, initialization

| # | Input | Expected | Source |
|---|---|---|---|
| ST-50 | Two enums of one name; an enum and a struct; `struct File` beside `std.io` | `E11101` at the user's declaration, help names the other module | R9; AR-14 |
| ST-51 | `i8(-128) / i32(-1)`, `i16`, `%`, in a module initializer | 128, 32768, 0; no trap | R10; #342 |
| ST-52 | `i32(-2147483648) / -1` with values known at run time | `E11210`, exit as for a division by zero | R10; spec 04 |
| ST-53 | `i32(small) / zz` with `small: u8` | strict GCC and vbcc builds without a warning | R10; #111 |
| ST-54 | `func cl_assert_fail(): void { }` and a failing `assert`; a user `cl_string_len` and `panic` | `E11213`; the full message | R11; #348 |
| ST-55 | `println("\xE9"); println("a\0b");`, also in a template and by `len` | bytes `E9 0A 61 00 62 0A`; lengths 1 and 3 | R12; #347 |
| ST-56 | `let x: i32 = (() => k)() + 1; let k: i32 = one() + 3;` | `x` is 5 | R13; #377 |
| ST-57 | `let f: func(i32): i32 = (n: i32) => n == 0 ? 7 : f(n - 1);` and `let h = apply((n) => n + h);` | accepted, as today | R13; AR-17 |

## Test files

| File | Cases |
|---|---|
| `tools/fuzz/tests/test_model.py` | ST-01 to ST-04 |
| `compiler/tests/skipped_operands_spec_test.rs` | ST-10 to ST-17 |
| `compiler/tests/operand_order_spec_test.rs` | ST-20 to ST-29 |
| `compiler/tests/pointer_stores_spec_test.rs` | ST-30 to ST-36 |
| `compiler/tests/pointer_reach_spec_test.rs`, `storage_order_spec_test.rs` | what the generator and the reviews of phase 4 found around ST-30 to ST-36 |
| `compiler/front/src/ir/verify/seeds_*.rs` | ST-37 |
| `compiler/tests/array_copies_spec_test.rs` | ST-40 to ST-48 |
| `compiler/tests/names_and_numbers_spec_test.rs` | ST-50 to ST-57 |
| `*_impl_test.rs` beside each | emitted shapes: no copy where none is needed, one read of a volatile fill, the assertion |

**Test slices:** N/A — the named suites per task, `make gate` per phase.

## Specification tests that change (owner: AR-05, AR-07, AR-13, AR-33, AR-34)

- `codegen_run_spec_test`: `element_loops_copy_and_write_through`, `element_loop_write_back_survives_break_and_continue`
- `evaluation_order_and_temporaries_spec_test`: `should_keep_the_owner_alive_when_another_function_made_the_pointer`
- `conditional_projection_residue_spec_test`: `should_accept_a_static_or_parameter_backed_element_store_into_a_global_field_or_out_slot`
- `generated_c_optimization_spec_test`: `should_fill_an_adjusted_parameter_and_a_return_slot`
- `constant_array_residuals_spec_test`: `should_run_an_adjusted_array_parameter_table`
- `nested_fill_compaction_spec_test`: `should_zero_an_array_parameter`
- `checker_conformance_spec_test`: `should_context_type_a_literal_at_a_generic_concrete_parameter`
- `cleanup_shapes_runtime_spec_test`: the two entries of `KNOWN_DEVIATIONS`
- `drop_boundary_spec_test`: lines of `offered.txt` and `refused.rs`
- `should_fail_the_c_build_when_an_enum_member_is_missing_from_the_emitted_enum` (an implementation test) and the fixture `same_named_enums`: expect `E11101`

Any other specification test that fails stops for a ruling.

## Verification Checklist

- [ ] Every ST case fails before its fix, or its row says why not
- [ ] Every ST case passes on its profiles
- [ ] The generator finds nothing (requirement 2 of the acceptance criteria)
- [ ] No specification test changed beyond the list above
