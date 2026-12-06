# Requirements: Per-Instance Check Completion

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

The concrete checker rejects an operation, condition, or member read when the type does
not support it. A generic declaration keeps the check open because a type parameter or a
member read on one has no concrete type yet; the per-instance audit must re-apply the same
rule after monomorphization. Existing audits cover arithmetic, bitwise, shifts, member
paths, conditionals, and some conversions. G0 adds the missing diagnostics and
corrects indexed member checking. The valid cases deferred by AR-25–AR-27
remain tracked in the release roadmap.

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
- [ ] **R4 — Member-read arithmetic diagnostics (#217).** Report `E10200` for the
  reproduced float/integer mismatch. Keep existing literal-fit checks and `i32`
  behavior. Correct unsigned result typing after G4 (AR-27).
- [ ] **R5 — Read through a local origin (#199).** An inferred local whose initializer
  reads an opaque member keeps that projection as diagnostic type provenance. Later
  reads through the local report `E10212` when the inferred type has no such field.
  Valid nested-local emission is deferred by AR-25.
- [ ] **R6 — Paths through unsafe and index steps, and generic dot calls (#203).** A
  member path on an opaque value through an `unsafe` wrapper, an index step, or a generic
  dot call resolves the whole path per instance. A raw step outside `unsafe` reports
  `E10600`; a missing member reports `E10212`; a use after an index step takes the row's
  member type (no false `E10200`). A clearly invalid call gives the concrete diagnostic;
  valid dot-call resolution is deferred by AR-26.
- [ ] **R7 — Suppress a dependent report after a rejected operation (#220).** An
  equality comparing a literal with a rejected arithmetic result that has no type
  adds no dependent `E10200`. Keep independent errors, including those from a
  literal beside a rejected shift whose result retains the left operand type.
- [ ] **R8 — Concrete parity.** Each audit uses the concrete rule as its oracle, reports
  at the same operand and span, once per site, at the first offending instance, and adds
  no new diagnostic code or specification change.
- [ ] **R9 — Tests and documentation.** New specification tests are written first and fail
  red; implementation tests cover the internal resolvers; the affected known-limitations
  rows are removed or narrowed.

### Should Have

- [ ] **S1.** The audit remains a linear scan over recorded sites and instances; no new
  dependency and no measurable compile-time regression.
- [ ] **S2.** The release roadmap and known limitations retain the three post-G4
  follow-ups (AR-23, AR-25–AR-27).

### Won't Have (Out of Scope)

- #198, #202, #137, #148, #149, #221, #223, #75, #158, and every other open issue.
- Any change to the ownership/drop stage, the IR contract, or the emitted C of ordinary
  programs.
- Any new diagnostic code, any `spec/` change, and any new language behavior.
- Type propagation for valid opaque locals, valid generic dot-call dispatch, and
  valid member/literal arithmetic result typing (AR-25–AR-27).

## Technical Requirements

### Performance

The audit is a scan over recorded sites and monomorphization instances, with one
`BTreeSet` per audit for the once-per-site rule. No benchmark gate is required because
the change does not alter the emitted C of previously accepted programs. G0's
accepted controls must still pass the strict build and runtime checks.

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
| Emission boundary | Existing emitter | G0 checks diagnostics and paths | AR-2, AR-14, AR-23 |
| Diagnostic codes | Reuse the concrete codes | No spec change; parity with concrete twins | AR-3 |
| Operator set | Comparisons and unary `-`/`~`; `!` is E10218 | The concrete rules define the split | AR-4 |
| Records | Extend `OpaqueComparison`; add `OpaqueUnary` and `OpaqueCondition` | Reuse the recorded-instance audit | AR-5, AR-7 |
| Numeric rule | Reuse `unify_numeric` and `integer_result` | Concrete parity, no new rule | AR-6 |
| Paths and origins | `ProjectionStep` and diagnostic initializer provenance | Full path shape; an assignment cannot change the inferred type | AR-8, AR-9, PF-001 |
| Dot calls | Diagnose missing and non-callable members | Preserve concrete lookup precedence | AR-10, AR-26 |
| Member/literal arithmetic | Reject the reproduced float/integer mismatch | Accepted result typing follows G4 | AR-11, AR-27 |
| Diagnostic suppression | Arithmetic first; pass the rejected set | #220's duplicate report | AR-12 |
| Once per site | First offending instance, per-site set | Existing audit pattern | AR-13 |
| Tests | New spec suite plus impl suite | Clear red-first proof per issue | AR-16 |
| Verification | New suite, full `make verify`, final `make asan` | Project gate commands | AR-17 |
| Documentation | Update both known-limitations files | Fixed rows must not linger | AR-19 |
| Commit mode | Selected at `exec-plan` invocation | Planning approval is distinct from execution | AR-20 |

> **Traceability:** every decision above cites the Ambiguity Register entry that resolved
> it. See `00-ambiguity-register.md`.

## Acceptance Criteria

1. [ ] Every ST case in `07-testing-strategy.md` passes, and the concrete-twin controls
   stay unchanged.
2. [ ] The new specification suite fails before the implementation and passes after it.
3. [ ] Full `make verify` and final `make asan` pass.
4. [ ] `clc` emits no new diagnostic code and no `spec/` file changes.
5. [ ] Both known-limitations files remove only the proven fixes and retain the three
   post-G4 follow-ups.
6. [ ] Accepted G0 controls build under strict C flags and produce the expected values;
   no direct C emission, move, drop, lowering, or IR changes.
7. [ ] The release roadmap and `plans/00-roadmap.md` link this plan under G0.
