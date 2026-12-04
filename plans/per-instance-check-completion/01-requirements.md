# Requirements: Per-Instance Check Completion

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

The concrete checker rejects an operation, condition, or member read when the type does
not support it. A generic declaration keeps the check open because a type parameter or a
member read on one has no concrete type yet; the per-instance audit must re-apply the same
rule after monomorphization. Existing audits cover arithmetic, bitwise, shifts, member
paths, conditionals, and some conversions. This feature completes the remaining seven
gaps so a generic spelling and its concrete twin accept, reject, diagnose, and compute
the same way.

## Functional Requirements

### Must Have

- [ ] **R1 — Comparisons and unary operators (#212).** For `==`, `!=`, `<`, `<=`, `>`,
  `>=`, unary `-`, and unary `~`, an instance whose substituted operand type does not
  support the operator reports `E10222` at the operand, once per site. `!` remains the
  condition rule.
- [ ] **R2 — Mixed-sign numeric unification (#213).** For `+ - * / % & | ^`, an instance
  whose resolved numeric operands cannot unify reports `E10200` at the operand where the
  concrete rule reports. Shifts keep their integer-only rule. A same-kind instance stays
  accepted.
- [ ] **R3 — Conditions (#216).** A condition whose operand is a type-parameter value or a
  member read on one reports `E10218` at the condition operand when the instance is not
  `bool`. This covers `if`, `while`, `do-while`, `for`, logical operands, unary `!`, and
  the `assert` condition. A `bool` instance stays accepted.
- [ ] **R4 — Member-read arithmetic type (#217).** Arithmetic between a member read on an
  opaque base and an integer literal is judged and emitted at the instance's member type:
  `E10200` at an `f64` member, a `u32` literal takes `u32` and builds, an `i32` member is
  unchanged.
- [ ] **R5 — Read through a local origin (#199).** A local that holds a member read on an
  opaque value carries that origin; a later member read through the local is checked per
  instance, reporting `E10212` when the substituted member has no such field.
- [ ] **R6 — Paths through unsafe and index steps, and generic dot calls (#203).** A
  member path on an opaque value through an `unsafe` wrapper, an index step, or a generic
  dot call resolves the whole path per instance. A raw step outside `unsafe` reports
  `E10600`; a missing member reports `E10212`; a use after an index step takes the row's
  member type (no false `E10200`); a generic dot call reaches the resolved instance.
- [ ] **R7 — One report after a rejected operation (#220).** A comparison or conversion
  whose operand is an arithmetic operation already rejected at the same instance adds no
  second `E10200`. The site reports the one `E10222`.
- [ ] **R8 — Concrete parity.** Each audit uses the concrete rule as its oracle, reports
  at the same operand and span, once per site, at the first offending instance, and adds
  no new diagnostic code or specification change.
- [ ] **R9 — Tests and documentation.** New specification tests are written first and fail
  red; implementation tests cover the internal resolvers; the affected known-limitations
  rows are removed or narrowed.

### Should Have

- [ ] **S1.** The audit remains a linear scan over recorded sites and instances; no new
  dependency and no measurable compile-time regression.
- [ ] **S2.** The two targeted emission paths stay local to `codegen/expr.rs::binary` and
  the dot-call emitter, with no drop, move, lowering, or IR-contract change.
- [ ] **S3.** The release roadmap records the two emission paths as accepted G4 rework.

### Won't Have (Out of Scope)

- #198, #202, #137, #148, #149, #221, #223, #75, #158, and every other open issue.
- Any change to the ownership/drop stage, the IR contract, or the emitted C of ordinary
  programs.
- Any new diagnostic code, any `spec/` change, and any new language behavior.
- The G4 typed printer; it replaces the two targeted emission paths later.

## Technical Requirements

### Performance

The audit is a scan over recorded sites and monomorphization instances, with one
`BTreeSet` per audit for the once-per-site rule. No benchmark gate is required because
the change does not alter the emitted C of ordinary programs; the two targeted paths are
covered by the strict build and the runtime cases.

### Compatibility

The change applies to every profile (`host`, `hosted-amiga`, `hosted-amiga-13`,
`freestanding`) through the shared semantic and ownership stages. It adds no ABI change,
no runtime shim change, and no Amiga-specific path.

### Security

There is no user-input, network, credential, or storage surface. The change only adds
compile-time checks. No secret, path, or environment data is involved.

### Specification

`spec/` is frozen. The concrete checker in `compiler/src/sema/ops.rs` and the frozen
operator table are the oracle; the plan adds no rule.

## Scope Decisions

| Decision | Chosen | Rationale | AR Ref |
|----------|--------|-----------|--------|
| Issue set | The seven accepted G0 issues | User accepted the 1.5.0 content | AR-1, AR-24 |
| Emission boundary | Only #203's receiver and #217's arithmetic type | The accepted issues require them; no drop/lowering change | AR-2, AR-14, AR-23 |
| Diagnostic codes | Reuse the concrete codes | No spec change; parity with concrete twins | AR-3 |
| Operator set | Comparisons and unary `-`/`~`; `!` is E10218 | The concrete rules define the split | AR-4 |
| Records | Extend `OpaqueComparison`; add `OpaqueUnary` and `OpaqueCondition` | Reuse the recorded-instance audit | AR-5, AR-7 |
| Numeric rule | Reuse `unify_numeric` and `integer_result` | Concrete parity, no new rule | AR-6 |
| Paths and origins | `ProjectionStep` plus the bounded `RawCastOperand` origin | One origin language; full path shape | AR-8, AR-9 |
| Dot calls | Resolve and emit the instance callee | The issue expects the call to reach the instance | AR-10 |
| Arithmetic emission | Record the instance member type and use it | #217's wrong value and strict build | AR-11 |
| Diagnostic suppression | Arithmetic first; pass the rejected set | #220's duplicate report | AR-12 |
| Once per site | First offending instance, per-site set | Existing audit pattern | AR-13 |
| Tests | New spec suite plus impl suite | Clear red-first proof per issue | AR-16 |
| Verification | New suite, `make check`, `make asan`, `make ubsan` | Project gate commands | AR-17 |
| Documentation | Update both known-limitations files | Fixed rows must not linger | AR-19 |
| Commit mode | `--auto-commit` | User objective, 2026-12-04 | AR-20 |

> **Traceability:** every decision above cites the Ambiguity Register entry that resolved
> it. See `00-ambiguity-register.md`.

## Acceptance Criteria

1. [ ] Every ST case in `07-testing-strategy.md` passes, and the concrete-twin controls
   stay unchanged.
2. [ ] The new specification suite fails before the implementation and passes after it.
3. [ ] `make check`, `make asan`, and `make ubsan` pass.
4. [ ] `clc` emits no new diagnostic code and no `spec/` file changes.
5. [ ] `docs/known-limitations.md` and `site/guide/known-limitations.md` no longer list
   the fixed rows.
6. [ ] The two targeted emission paths build under the strict C flags and produce the
   expected values; no ownership or drop path changes.
7. [ ] The release roadmap and `plans/00-roadmap.md` link this plan under G0.
