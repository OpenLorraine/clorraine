# Testing Strategy: Per-Instance Check Completion

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

| Code type | Target |
|-----------|--------|
| Public behavior (the seven issues) | 100% of the ST cases |
| Internal resolvers and records | every new branch has an impl test |
| Error paths | every named diagnostic is asserted by code, message, and count |
| Accepted paths | strict C build and run output for every accepted program |

- Test names state behavior: `should_<expected>_when_<condition>`.
- The specification suite runs the built `clc` as a bounded child process, compiles
  accepted output with `-std=c99 -O0 -g -Wall -Wextra -Werror`, runs accepted programs,
  and reads the exact error lines and sites for rejected programs.
- `make asan` and `make ubsan` run the same suite with the sanitizer legs.
- There is no test map; the suite is selected by `make check` through the workspace
  tests. `N/A — full verify only` for a scoped selector.
- Security cases: `N/A` — the change has no user input, network, authentication,
  authorization, storage, credential, or infrastructure surface (AR-3, AR-15).

## Test Slices & Groups

| Slice | Tier | Test Files | Sources | Depends On | Gate |
|-------|------|------------|---------|------------|------|
| per-instance spec | task | `compiler/tests/per_instance_check_completion_spec_test.rs` | `compiler/src/own/instance_check.rs`, `sema/`, `codegen/` | none | task |
| per-instance impl | task | `compiler/tests/per_instance_check_completion_impl_test.rs` | the new records and resolvers | spec | task |
| release | release | the workspace suites | all | full `make check`, `make asan`, `make ubsan` |

## 🚨 Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

> These cases come from the seven accepted issues, the frozen concrete rules in
> `compiler/src/sema/ops.rs`, and the existing concrete suite. They define the expected
> behavior before implementation. Do not change an expectation to match an
> implementation.

### #212 — comparisons and unary operators

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|------------------|----------------------------|--------|
| ST-1 | `struct S { v: i32; } func eq<T>(x: T): bool { return x == 1; }`, called `eq(S { v: 1 })` | `clc` rejects with one `E10222` `operator '==' is not defined for 'S'` at the operand; no C | #212, concrete `binary_result` |
| ST-2 | `func lt<T>(x: T): bool { return x < 1; }`, called `lt(S { v: 1 })` | one `E10222` `operator '<' is not defined for 'S'` | #212 |
| ST-3 | `func same<T>(x: T, y: T): bool { return x == y; }`, called `same("a", "b")` | one `E10222` for `'str'` at the left operand | #212 |
| ST-4 | `func neg<T>(x: T): T { return -x; }`, called `neg(S { v: 1 })` | one `E10222` `operator '-' is not defined for 'S'` | #212 |
| ST-5 | `func bitNot<T>(x: T): T { return ~x; }`, called `bitNot(1.5)` | one `E10222` `operator '~' is not defined for 'f64'` | #212 |
| ST-6 | `func lt<T>(x: T): bool { return x < 1; }`, called `lt(true)` | one `E10222` `operator '<' is not defined for 'bool'`; the declaration is not accepted to run | #212 |
| ST-7 | The ST-1 function called twice with two `S` values | exactly one `E10222` at the one body site | #212, AR-13 |
| ST-8 | Accepted controls: `eq<i32>(1)`, `lt<i32>(1)`, `neg<i32>(1)`, `bitNot<u32>(1)` | all build under strict flags and run with the expected values | #212 |

### #213 — mixed-sign numeric unification

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|------------------|----------------------------|--------|
| ST-9 | `func g<T>(x: T, n: i32): bool { return x + n > 0; }`, called `g(u, -5)` with `u: u32` | one `E10200` `cannot convert 'u32' to 'i32' implicitly` at the left operand | #213 |
| ST-10 | `func add<T, U>(x: T, y: U): T { return x + y; }`, called with `f64` and `i32` | one `E10200` at the left operand | #213 |
| ST-11 | `func rem<T>(x: T, n: i32): T { return x % n; }`, called with `u32` | one `E10200` at the left operand | #213 |
| ST-12 | Accepted controls: `same<u32>(1, 2)`, `plus<u8>(1)` with `func plus<T>(x: T): T { return x + 1; }` | builds and runs; the literal takes the instance type | #213, #163 |

### #216 — conditions

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|------------------|----------------------------|--------|
| ST-13 | `func g<U>(c: U): bool { if (c) { return true; } return false; }`, called `g(1)` | one `E10218` `condition must be 'bool'` at `c` | #216 |
| ST-14 | `func f<U>(c: U, b: bool): bool { return c && b; }`, called `f(1, true)` | one `E10218` at `c` | #216 |
| ST-15 | `func h<U>(c: U): bool { if (c.v) { return true; } return false; }`, called `h(S { v: 1 })` | one `E10218` at `c.v` | #216 |
| ST-16 | `func not<U>(c: U): bool { return !c; }`, called `not(1)` | one `E10218` at `c` | #216 |
| ST-17 | Accepted controls: `g(true)`, `h(S { v: true })`, `w(true)` with `while (c)`, `assert(true, "m")` | builds and runs; no report | #216 |

### #217 — member-read arithmetic type

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|------------------|----------------------------|--------|
| ST-18 | `struct F { v: f64; } func gt<U>(c: U): bool { return c.v + 4 > c.v; }`, called with `F { v: 2147483646.0 }` | one `E10200` at the member-read operation; no C | #217 |
| ST-19 | `struct U32 { v: u32; } func lt<U>(c: U): bool { return c.v - 4 < c.v; }`, called with `U32 { v: 9 }` | builds under strict flags; runs and prints `true` | #217 |
| ST-20 | `struct I { v: i32; }` with the ST-19 body | builds and runs; prints `true` | #217 |
| ST-21 | `c.v + 300` with a `u8` member | one `E10202` at the literal, as before #217 | #163, #217 |

### #199 — read through a local origin

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|------------------|----------------------------|--------|
| ST-22 | `func g<U>(c: U): i32 { let d = c.v; return d.v; }`, called with `W<i32>` where `W<T> { v: T; }` | one `E10212` `'v' is not a member of 'i32'` at `d.v` | #199 |
| ST-23 | The ST-22 body called with `W<W<i32>>` | builds and runs; returns the inner value | #199 |
| ST-24 | Two calls to the ST-22 body at the same site | exactly one report for the site | #199, AR-13 |

### #203 — paths and generic dot calls

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|------------------|----------------------------|--------|
| ST-25 | `struct R { v: raw W<i32>; } func g<U>(c: U): i32 { return (unsafe c.v).v; }`, called with `R` | builds and runs; prints the inner value | #203 |
| ST-26 | The ST-25 body without `unsafe`: `return c.v.v;` | one `E10600` at the raw step | #203 |
| ST-27 | `struct A { v: W<i32>[2]; } func g<U>(c: U): i32 { return c.v[1].w; }`, called with `A` | one `E10212` `'w' is not a member of 'W<i32>'` at the read | #203 |
| ST-28 | `func g<U>(c: U): i32 { return c.v[1].v; }`, called with `A` | builds and runs; no false `E10200`; prints the element | #203 |
| ST-29 | `func first<T>(w: W<T>): T { return w.v; } func g<U>(c: U): i32 { return c.v.first(); }`, called with a struct holding `W<i32>` | builds and runs; prints the value; no undeclared `cl_m_first` | #203 |
| ST-30 | `func g<U>(c: U): i32 { return c.v.missing(); }`, called with the ST-29 receiver type | one `E10212` (or the concrete E10309 for a non-callable member); no C | #203 |

### #220 — one report after a rejected operation

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|------------------|----------------------------|--------|
| ST-31 | `func f<T>(x: T): bool { return (x + 1) == 2; }`, called `f(true)` | exactly one `E10222` at `x`; no `E10200` | #220 |
| ST-32 | `func f<T>(x: T): bool { return -(x + 1) == 2; }`, called `f(true)` | exactly one `E10222`; no `E10200` | #220 |
| ST-33 | `f(true)` and `f(1)` in one program | one `E10222` at the bool site; no report for the `i32` site | #220, AR-13 |

### Controls

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|------------------|----------------------------|--------|
| ST-34 | Concrete twins: `S { v: 1 } == 1`, `S { v: 1 } < 1`, `-S { v: 1 }`, `~1.5`, `if (1)`, `(1 + 1) == 2` | each reports the same diagnostic the concrete checker reports today, or builds and runs | concrete `ops.rs` rules |
| ST-35 | Generic accepted controls from ST-8, ST-12, ST-17, ST-20, ST-23, ST-25, ST-28, ST-29 | every accepted program builds under the strict flags and runs with the expected output | the seven issues |

## Test Categories

### Specification Tests (from ST-cases above)

| Test File | ST Cases Covered | Component |
|-----------|------------------|-----------|
| `compiler/tests/per_instance_check_completion_spec_test.rs` | ST-1..ST-35 | all seven issues |

The new file copies the bounded harness shape from
`compiler/tests/v141_residuals_spec_test.rs`: `ScratchDir`, `run_bounded`,
`compile_within`, `accept`, `reject`, `strict_object`, `accept_and_run`, and the
sanitizer flags. It does not edit the v1.4.1 file.

### Implementation Tests (edge cases, internals)

| Test File | Description | Priority |
|-----------|-------------|----------|
| `compiler/tests/per_instance_check_completion_impl_test.rs` | `rejected_comparison_operand`, `rejected_unary_operand`, `numeric_unification_report`, `resolve_steps`, the origin walker, the dot-call record, and the rejection set | High |

### Integration Tests

| Test | Components | Description |
|------|------------|-------------|
| strict-build matrix | sema, own, codegen | every accepted ST case builds under `-Wall -Wextra -Werror` |
| runtime parity | sema, own, codegen | every accepted case's output matches its concrete twin |

### End-to-End Tests

| Scenario | Steps | Expected Result |
|----------|-------|-----------------|
| The seven issue reproductions | compile with `clc`, build with `cc`, run where accepted | the expected diagnostic or output |
| Sanitizer legs | `make asan`, `make ubsan` | the same suite passes, no sanitizer report |

## Test Data

### Fixtures Needed

- A `W<T>` wrapper, an `R { v: raw W<i32> }` raw holder, an `A { v: W<i32>[2] }` array
  holder, an `F { v: f64 }`, a `U32 { v: u32 }`, and an `I { v: i32 }`.
- A generic `first<T>(w: W<T>)` free function for the dot-call cases.
- The concrete twins from ST-34.

### Mock Requirements

None. The cases use the built `clc`, the host C compiler, and the real program output.

## Verification Checklist

- [ ] All 35 ST cases are defined with concrete input/output pairs.
- [ ] Every ST case traces to an issue or a concrete rule.
- [ ] The specification tests are written before implementation.
- [ ] The specification tests fail red before implementation.
- [ ] All specification tests pass after implementation.
- [ ] The implementation tests cover the new internal branches.
- [ ] `make check`, `make asan`, and `make ubsan` pass.
- [ ] The concrete-twin controls are unchanged.
