# Requirements: Front-End Diagnostics

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

Thirteen v1.5.0 B1 defects where the front end accepts a program it should reject, reports a
defect more than once, or rejects a valid program. Each fix brings the concrete checker, the
specification, and the per-instance audit into agreement. The concrete twin of a generic form is
the oracle unless the register says otherwise. Scope: AR-1–AR-4, AR-23, AR-24.

## Functional Requirements

### Must Have

- [ ] **R1 — Type names used as values (#215).** A name that names only a type (struct, enum,
  `handle`; bare, imported, or module-qualified) in a value position reports `E10219` once and
  types the value unknown. Enum-headed dot calls, constant contexts, and shadowing keep today's
  reports. AR-6, AR-26, AR-30, AR-37.
- [ ] **R2 — Integer-only operators stop the cascade (#222).** `% & | ^ << >>` (and their compound
  forms) report one `E10222` and no dependent report, in concrete code and per instance; a user
  `Box` declaration takes precedence over the built-in `Box` value check. AR-7, AR-25, AR-27.
- [ ] **R3 — Negated hex/binary literals beside a float (#219).** Judged by folded value, with
  the decimal twin as the oracle. AR-8, AR-33.
- [ ] **R4 — Duplicate case values (#167).** New `E10229`, at each later label. AR-2, AR-9, AR-35.
- [ ] **R5 — Duplicate `default` labels (#228).** New `E10230`, at each later `default`. AR-23.
- [ ] **R6 — `sizeof`/`offsetof`/`len` operands in extents (#176).** A non-constant inner extent
  or a parameter-dependent measure reports `E10224`; a struct named like a type parameter is not
  captured. AR-11, AR-34.
- [ ] **R7 — Generic field with a const extent (#177).** `struct V<T> { a: T[K]; }` is accepted,
  builds, and runs; real view fields still report `E10205`. AR-12.
- [ ] **R8 — Bounded-stack constant folding (#193 remainder).** Constants reached through
  `sizeof`/`offsetof` operands and through enum member values fold in dependency order. AR-13,
  AR-24, AR-38.
- [ ] **R9 — Too-large types that are never written (#172).** `E11202` at the literal that builds
  the type, and once in a generic body for an instance-only type. AR-3, AR-10, AR-36.
- [ ] **R10 — Ordering on a member read at a float member (#225, narrowed).** `c.v < 1` with
  `c: U` at an `f64` member reports what `c.v + 1` already reports. AR-14.
- [ ] **R11 — Generic pointer arithmetic outside `unsafe` (#226).** `E10602` per instance. AR-15,
  AR-31.
- [ ] **R12 — Generic compound stores (#227).** The store back into the target is judged per
  instance. AR-16, AR-32.
- [ ] **R13 — Docs and records.** Limitations, CHANGELOG, spec, code lists, issues. AR-19, AR-28,
  AR-29.

### Should Have

None.

### Won't Have (Out of Scope)

- #159 (moved to B2/R14, AR-4); #224 (G4, AR-1); #200 and the #193 compile-time cost and
  enum→enum chains (B2/R14, AR-24); #229 per-instance switch labels (filed, AR-35).
- Changing the v1.4.1 rule that a literal beside a bare `T` takes the instance type (AR-14).
- Any `codegen/`, `ir/`, or `own/` move/drop/lowering change; any emitted-C change for a program
  accepted today (AR-5).
- An instance-to-call origin link (AR-10).
- The site's "Common codes" table (AR-19); the built-in `Box` message wording (AR-27).

## Technical Requirements

### Performance

- The duplicate-label check uses one map per `switch` (AR-9); the size and store checks are linear
  in the sites they visit. No compile-time target beyond today's (the #193 time cost is out of
  scope, AR-24).
- The bounded-stack cases compile on a 2 MiB thread (`COMPILER_STACK_BYTES / 256`, AR-38).

### Compatibility

- No program in `spec/tests/corpus`, `examples/`, `benchmarks/`, `stdlib/`, or the fuzz seeds
  is newly rejected (coverage C4 sweep), and every accepted program emits byte-identical C on all
  four profiles (AR-39).
- Immutable spec tests stay green, except the five G0 shift assertions the user changed (AR-25).

### Security

Compiler front end, no trust boundary. The safety-relevant items are R11 (pointer arithmetic
outside `unsafe`) and the wrong-value acceptances (R1, R3, R12), each a rejection of an accepted
program.

## Scope Decisions

| Decision | Outcome | AR |
|----------|---------|----|
| Issue set | #215, #219, #222, #167, #228, #172, #176, #177, #193 (stack), #225 (narrowed), #226, #227 | AR-1, AR-4, AR-14, AR-23, AR-24 |
| New codes | `E10229`, `E10230` (spec 05, spec 14) | AR-2, AR-23 |
| Boundary | `sema/`, `consts/`, `types/`, diagnostic `own/instance_check.rs`, `spec/`, tests, docs | AR-5 |
| Verification | Task/phase `make gate`; close-out `make gate` + `make asan` + emission check | AR-18, AR-39 |

> **Traceability:** Every scope decision references the Ambiguity Register entry that resolved it.

## Acceptance Criteria

1. Every ST case in [07-testing-strategy.md](07-testing-strategy.md) passes; every defect case was
   red before its fix.
2. `make gate BASE=<plan baseline tree>` and `make asan` pass at close-out.
3. The emission check (AR-39) finds no difference for any program both compilers accept.
4. Both known-limitations files, `CHANGELOG.md`, and spec 05/14 reflect R1–R12 (AR-19).
