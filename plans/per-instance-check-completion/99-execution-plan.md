# Execution Plan: Per-Instance Check Completion

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-04 21:36
> **Progress**: 0/55 tasks (0%)
> **CodeOps Artifact Schema**: 1

## Overview

Close the seven accepted G0 per-instance defects in seven phases, each with the
specification-first order: specification tests, red phase, implementation, implementation
tests, gate. The concrete checker is the oracle; no specification, ownership, drop, or IR
contract changes.

**Commit mode:** the user requested `--auto-commit`. Commit after each verified task through
the git-commit skill in auto-commit mode (commit and push on `develop`). This plan contains
no raw git commands; the git-commit skill owns them.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
|-------|-------|-------|
| 1 | Comparisons and unary operators (#212) | 10 |
| 2 | Numeric unification and diagnostic suppression (#213, #220) | 8 |
| 3 | Conditions (#216) | 7 |
| 4 | Read through a local origin (#199) | 7 |
| 5 | Path steps and generic dot calls (#203) | 9 |
| 6 | Member-read arithmetic emission (#217) | 7 |
| 7 | Final gate, documentation, and roadmap | 7 |

**Total: 55 tasks across 7 phases**

> **⚠️ EXECUTION RULE — APPLIES TO EVERY AGENT EXECUTING THIS PLAN:**
>
> The task checkboxes in the phase sections below are the **single source of truth** for
> progress. Every task line appears exactly once in this document. The executing agent MUST:
>
> 1. **On implementation:** mark the task `[~]` with a timestamp —
>    `- [~] 1.1.1 Task description ⏳ (implemented: YYYY-MM-DD HH:MM)`
> 2. **On verify pass:** promote it to `[x]` —
>    `- [x] 1.1.1 Task description ✅ (completed: YYYY-MM-DD HH:MM)`
> 3. **Update the Progress header** (`> **Progress**: X/Y tasks (Z%)`) and the Last Updated
>    stamp after EVERY task — never batch updates. Only `[x]` counts as complete.
> 4. **Resume** by scanning the phase sections top-to-bottom: the first `[~]` task is resumed
>    first, else the first `[ ]` task.
> 5. **On blocker:** mark the task `[!]` and append `Blocked: <short reason>` on the same line.
>
> Timestamps come from `date '+%Y-%m-%d %H:%M'` — never invented.

---

## Phase 1: Comparisons and Unary Operators (#212)

> **Phase baseline tree**: (recorded by exec-plan at phase start)
> **Lenses**: correctness, semantics
> **Reasoning**: high — operator parity across all comparison and unary forms

### Step 1.1: Specification Tests and Red Phase

**Reference**: [03-01 §Recording Points](03-01-operation-recording.md) · [03-03 §Comparison Audit, §Unary Audit](03-03-audit-and-emission.md) · [07 ST-1..ST-8](07-testing-strategy.md) · AR-3, AR-4, AR-5, AR-13
**Objective**: Write the first specification group, including the bounded harness, and prove
it fails for the expected reasons.

- [ ] 1.1.1 [spec-author] Create `compiler/tests/per_instance_check_completion_spec_test.rs` with the bounded harness copied from the v1.4.1 suite — `compiler/tests/per_instance_check_completion_spec_test.rs`
- [ ] 1.1.2 [spec-author] Add the #212 group (ST-1..ST-8) with the shared `W`/`S` fixtures — `compiler/tests/per_instance_check_completion_spec_test.rs`
- [ ] 1.1.3 [spec-author] Run the new suite and record the red evidence: each #212 case fails for the missing per-instance report — `compiler/tests/per_instance_check_completion_spec_test.rs`
- [ ] 1.1.4 [spec-author] Confirm the accepted controls in ST-8 build and run with the current compiler — `compiler/tests/per_instance_check_completion_spec_test.rs`

**Deliverables**:
- [ ] The #212 group and the shared harness exist and are red for the right reason

**Test slices**: per-instance spec — `compiler/tests/per_instance_check_completion_spec_test.rs`
**Verify (gate)**: `make check`

### Step 1.2: Implementation

**Reference**: [03-01 §Recording Points](03-01-operation-recording.md) · AR-4, AR-5
**Objective**: Record every comparison and unary form and judge it per instance.

- [ ] 1.2.1 Add `op: BinaryOp` to `OpaqueComparison` and record all six comparisons in `check_binary` when an operand is a parameter or an opaque member read — `compiler/src/sema/mod.rs`, `compiler/src/sema/ops.rs`
- [ ] 1.2.2 Add `OpaqueUnary` and record `-`/`~` in `check_unary` when the operand is a parameter or an opaque member read — `compiler/src/sema/mod.rs`, `compiler/src/sema/ops.rs`
- [ ] 1.2.3 Add `rejected_comparison_operand` and `rejected_unary_operand` next to `rejected_arithmetic_operand`; reuse `comparable`, `orderable`, `require_numeric`, and `require_integer` — `compiler/src/sema/ops.rs`
- [ ] 1.2.4 Extend `check_opaque_comparisons` for the comparison operator and add `check_opaque_unaries`; report once per site at the first offending instance — `compiler/src/own/instance_check.rs`

**Deliverables**:
- [ ] Every #212 ST case reports or accepts as expected

**Verify (gate)**: `make check`

### Step 1.3: Implementation Tests and Gate

**Reference**: [07 §Implementation Tests](07-testing-strategy.md) · AR-16, AR-17
**Objective**: Pin the internal records and helpers, then run the phase gate.

- [ ] 1.3.1 Add implementation tests for `rejected_comparison_operand`, `rejected_unary_operand`, and the two record shapes — `compiler/tests/per_instance_check_completion_impl_test.rs`
- [ ] 1.3.2 Run the new spec suite, `make check`, and commit the phase — `compiler/tests/`, `compiler/src/sema/`, `compiler/src/own/`

**Deliverables**:
- [ ] Phase 1 green; commit recorded

**Verify (gate)**: `make check`

---

## Phase 2: Numeric Unification and Diagnostic Suppression (#213, #220)

> **Phase baseline tree**: (recorded by exec-plan at phase start)
> **Lenses**: correctness, semantics
> **Reasoning**: high — numeric parity and the one-report rule

### Step 2.1: Specification Tests and Red Phase

**Reference**: [03-03 §Audit Order, §Diagnostic Suppression](03-03-audit-and-emission.md) · [07 ST-9..ST-12, ST-31..ST-33](07-testing-strategy.md) · AR-6, AR-12
**Objective**: Add the numeric and suppression cases and prove them red.

- [ ] 2.1.1 [spec-author] Add the #213 and #220 groups (ST-9..ST-12, ST-31..ST-33) to the spec suite — `compiler/tests/per_instance_check_completion_spec_test.rs`
- [ ] 2.1.2 [spec-author] Run the suite and record the red evidence for the missing E10200 and the duplicate report — `compiler/tests/per_instance_check_completion_spec_test.rs`

**Deliverables**:
- [ ] The new groups fail for the expected reasons

**Test slices**: per-instance spec
**Verify (gate)**: `make check`

### Step 2.2: Implementation

**Reference**: [03-03 §Comparison Audit, §Diagnostic Suppression](03-03-audit-and-emission.md) · AR-6, AR-12
**Objective**: Apply the concrete numeric rule per instance and suppress dependent reports.

- [ ] 2.2.1 Extend `check_opaque_arithmetic` with `unify_numeric` for `+ - * /` and the integer-result rule for `% & | ^`; exempt a literal operand, which keeps its conversion duty — `compiler/src/own/instance_check.rs`
- [ ] 2.2.2 Move the arithmetic audit before comparisons, unary, conditions, and conversions in the audit entry — `compiler/src/own/instance_check.rs`
- [ ] 2.2.3 Add `dependent_on: Option<Span>` to `OpaqueConversion`; set it in `record_literal_operand` and `record_literal_beside_member`; skip the conversion when the sibling operation is rejected — `compiler/src/sema/mod.rs`, `compiler/src/sema/ops.rs`, `compiler/src/own/instance_check.rs`
- [ ] 2.2.4 Pass the rejected set to the comparison, unary, and condition audits and skip a dependent site — `compiler/src/own/instance_check.rs`

**Deliverables**:
- [ ] #213 reports E10200 at the concrete operand; #220 reports one E10222

**Verify (gate)**: `make check`

### Step 2.3: Implementation Tests and Gate

**Reference**: [07 §Implementation Tests](07-testing-strategy.md) · AR-16, AR-17
**Objective**: Pin the rejection set and the dependent conversion, then run the phase gate.

- [ ] 2.3.1 Add implementation tests for `numeric_unification_report`, the rejected set, and `dependent_on` — `compiler/tests/per_instance_check_completion_impl_test.rs`
- [ ] 2.3.2 Run the new spec suite, `make check`, and commit the phase — `compiler/tests/`, `compiler/src/`

**Deliverables**:
- [ ] Phase 2 green; commit recorded

**Verify (gate)**: `make check`

---

## Phase 3: Conditions (#216)

> **Phase baseline tree**: (recorded by exec-plan at phase start)
> **Lenses**: correctness, semantics
> **Reasoning**: high — every condition position must report once

### Step 3.1: Specification Tests and Red Phase

**Reference**: [03-01 §Recording Points](03-01-operation-recording.md) · [07 ST-13..ST-17](07-testing-strategy.md) · AR-7
**Objective**: Add the condition cases and prove them red.

- [ ] 3.1.1 [spec-author] Add the #216 group (ST-13..ST-17) to the spec suite — `compiler/tests/per_instance_check_completion_spec_test.rs`
- [ ] 3.1.2 [spec-author] Run the suite and record the red evidence — `compiler/tests/per_instance_check_completion_spec_test.rs`

**Deliverables**:
- [ ] The #216 group fails for the missing E10218

**Verify (gate)**: `make check`

### Step 3.2: Implementation

**Reference**: [03-01 §Recording Points, §New Types/Interfaces](03-01-operation-recording.md) · AR-7
**Objective**: Record every opaque condition operand and judge it per instance.

- [ ] 3.2.1 Add `OpaqueCondition` and `opaque_conditions` to `SemaOutput`; drain it in `check_module` — `compiler/src/sema/mod.rs`
- [ ] 3.2.2 Add `record_opaque_condition` and call it from `if`/`while`/`do`/`for`, `!`, the logical operands, and `assert` — `compiler/src/sema/stmt.rs`, `compiler/src/sema/ops.rs`, `compiler/src/sema/expr.rs`
- [ ] 3.2.3 Add `check_opaque_conditions` with member resolution, the rejected-set skip, and the E10218 report; keep the `OpaqueConditional.condition` form as the only report for a conditional — `compiler/src/own/instance_check.rs`

**Deliverables**:
- [ ] #216 reports E10218 at each condition operand, once per site

**Verify (gate)**: `make check`

### Step 3.3: Implementation Tests and Gate

**Reference**: [07 §Implementation Tests](07-testing-strategy.md) · AR-16, AR-17
**Objective**: Pin the condition record and dedup, then run the phase gate.

- [ ] 3.3.1 Add implementation tests for the condition record and the conditional dedup — `compiler/tests/per_instance_check_completion_impl_test.rs`
- [ ] 3.3.2 Run the new spec suite, `make check`, and commit the phase — `compiler/tests/`, `compiler/src/`

**Deliverables**:
- [ ] Phase 3 green; commit recorded

**Verify (gate)**: `make check`

---

## Phase 4: Read Through a Local Origin (#199)

> **Phase baseline tree**: (recorded by exec-plan at phase start)
> **Lenses**: correctness, semantics, memory safety
> **Reasoning**: high — an origin must not confuse ownership or report a false member

### Step 4.1: Specification Tests and Red Phase

**Reference**: [03-02 §Recording Points](03-02-path-resolution.md) · [07 ST-22..ST-24](07-testing-strategy.md) · AR-8
**Objective**: Add the through-local cases and prove them red.

- [ ] 4.1.1 [spec-author] Add the #199 group (ST-22..ST-24) to the spec suite — `compiler/tests/per_instance_check_completion_spec_test.rs`
- [ ] 4.1.2 [spec-author] Run the suite and record the red evidence — `compiler/tests/per_instance_check_completion_spec_test.rs`

**Deliverables**:
- [ ] The #199 group fails for the missing E10212

**Verify (gate)**: `make check`

### Step 4.2: Implementation

**Reference**: [03-02 §New Types/Interfaces, §Recording Points](03-02-path-resolution.md) · AR-8
**Objective**: Attach the bounded origin to the local and resolve it per instance.

- [ ] 4.2.1 Add `origin: Option<Rc<RawCastOperand>>` to `OpaqueProjection`; record the local's binding origin in `check_member` when the base is a local whose type is unknown — `compiler/src/sema/mod.rs`, `compiler/src/sema/expr.rs`
- [ ] 4.2.2 Keep the origin on an inferred `let`/`const` whose initializer is an opaque member read, reusing `needs_raw_cast_origin`/`declare_with_origin` — `compiler/src/sema/stmt.rs`, `compiler/src/sema/mod.rs`
- [ ] 4.2.3 Resolve the origin through the bounded `resolve_raw_cast_operand`, then the projection's steps — `compiler/src/own/instance_check.rs`

**Deliverables**:
- [ ] #199 reports at the substituted local member; the valid nested shape is accepted

**Verify (gate)**: `make check`

### Step 4.3: Implementation Tests and Gate

**Reference**: [07 §Implementation Tests](07-testing-strategy.md) · AR-16, AR-17
**Objective**: Pin the origin walker and the depth bound, then run the phase gate.

- [ ] 4.3.1 Add implementation tests for the origin walker and the depth limit — `compiler/tests/per_instance_check_completion_impl_test.rs`
- [ ] 4.3.2 Run the new spec suite, `make check`, and commit the phase — `compiler/tests/`, `compiler/src/`

**Deliverables**:
- [ ] Phase 4 green; commit recorded

**Verify (gate)**: `make check`

---

## Phase 5: Path Steps and Generic Dot Calls (#203)

> **Phase baseline tree**: (recorded by exec-plan at phase start)
> **Lenses**: correctness, semantics, emission integrity
> **Reasoning**: xhigh — one C-emission path and a full path resolver

### Step 5.1: Specification Tests and Red Phase

**Reference**: [03-02 §New Types/Interfaces](03-02-path-resolution.md) · [07 ST-25..ST-30](07-testing-strategy.md) · AR-9, AR-10
**Objective**: Add the path and dot-call cases and prove them red.

- [ ] 5.1.1 [spec-author] Add the #203 group (ST-25..ST-30) to the spec suite — `compiler/tests/per_instance_check_completion_spec_test.rs`
- [ ] 5.1.2 [spec-author] Run the suite and record the red evidence, including the undeclared `cl_m_first` — `compiler/tests/per_instance_check_completion_spec_test.rs`

**Deliverables**:
- [ ] The #203 group fails for the expected reasons

**Verify (gate)**: `make check`

### Step 5.2: Implementation

**Reference**: [03-02 §New Types/Interfaces, §Recording Points](03-02-path-resolution.md) · AR-9, AR-10
**Objective**: Record and resolve the whole path, then emit the resolved dot-call instance.

- [ ] 5.2.1 Add `ProjectionStep` and `steps` to `OpaqueProjection`; record member, index, and unsafe steps in `check_member`/`check_index` — `compiler/src/sema/mod.rs`, `compiler/src/sema/expr.rs`
- [ ] 5.2.2 Add `resolve_steps`; use it in `check_opaque_projections` and `check_opaque_member_uses`, including the raw gate and the row element type — `compiler/src/own/instance_check.rs`
- [ ] 5.2.3 Add `OpaqueDotCall`; record it in `check_generic_dot_call` and resolve the receiver and callee instance in the audit — `compiler/src/sema/mod.rs`, `compiler/src/sema/call.rs`, `compiler/src/own/instance_check.rs`
- [ ] 5.2.4 Emit the resolved generic dot-call symbol in `render_call` — `compiler/src/codegen/expr.rs`
- [ ] 5.2.5 Update the member-use lookup to use the full path, removing the false E10200 after an index step — `compiler/src/own/instance_check.rs`

**Deliverables**:
- [ ] #203 reports E10600/E10212 at the right read and resolves the dot-call instance

**Verify (gate)**: `make check`

### Step 5.3: Implementation Tests and Gate

**Reference**: [07 §Implementation Tests](07-testing-strategy.md) · AR-16, AR-17
**Objective**: Pin the step resolver, the unsafe gate, and the dot-call record, then run the
phase gate.

- [ ] 5.3.1 Add implementation tests for `resolve_steps`, the unsafe gate, the index element, and the dot-call record — `compiler/tests/per_instance_check_completion_impl_test.rs`
- [ ] 5.3.2 Run the new spec suite, `make check`, and commit the phase — `compiler/tests/`, `compiler/src/`

**Deliverables**:
- [ ] Phase 5 green; commit recorded

**Verify (gate)**: `make check`

---

## Phase 6: Member-Read Arithmetic Emission (#217)

> **Phase baseline tree**: (recorded by exec-plan at phase start)
> **Lenses**: emission integrity, correctness
> **Reasoning**: xhigh — the only arithmetic-emission change in G0

### Step 6.1: Specification Tests and Red Phase

**Reference**: [03-03 §Targeted Emission](03-03-audit-and-emission.md) · [07 ST-18..ST-21](07-testing-strategy.md) · AR-11
**Objective**: Add the member-read arithmetic cases and prove them red.

- [ ] 6.1.1 [spec-author] Add the #217 group (ST-18..ST-21) to the spec suite — `compiler/tests/per_instance_check_completion_spec_test.rs`
- [ ] 6.1.2 [spec-author] Run the suite and record the red evidence: the wrong `f64` value and the strict-build failure at `u32` — `compiler/tests/per_instance_check_completion_spec_test.rs`

**Deliverables**:
- [ ] The #217 group fails for the expected reasons

**Verify (gate)**: `make check`

### Step 6.2: Implementation

**Reference**: [03-03 §Targeted Emission](03-03-audit-and-emission.md) · AR-11, AR-14
**Objective**: Resolve the member type per instance and use it in the arithmetic emission.

- [ ] 6.2.1 Record the member-read operation type on the existing `OpaqueArithmetic`/projection data; add the audit helper that resolves it per instance — `compiler/src/own/instance_check.rs`, `compiler/src/sema/ops.rs`
- [ ] 6.2.2 Add `resolved_opaque_member_ty` to the codegen context and use it in `binary` when the whole type is the declaration-time `i32` — `compiler/src/codegen/expr.rs`
- [ ] 6.2.3 Ensure the literal operand follows the resolved type in the emitted C; keep the `i32` spelling unchanged — `compiler/src/codegen/expr.rs`

**Deliverables**:
- [ ] #217 reports E10200 at `f64` and builds/runs at `u32` and `i32`

**Verify (gate)**: `make check`

### Step 6.3: Implementation Tests and Gate

**Reference**: [07 §Implementation Tests](07-testing-strategy.md) · AR-16, AR-17
**Objective**: Pin the resolver and the emission branch, then run the phase gate.

- [ ] 6.3.1 Add implementation tests for `resolved_opaque_member_ty` and the `i32` fallback — `compiler/tests/per_instance_check_completion_impl_test.rs`
- [ ] 6.3.2 Run the new spec suite, `make check`, and commit the phase — `compiler/tests/`, `compiler/src/`

**Deliverables**:
- [ ] Phase 6 green; commit recorded

**Verify (gate)**: `make check`

---

## Phase 7: Final Gate, Documentation, and Roadmap

> **Phase baseline tree**: (recorded by exec-plan at phase start)
> **Lenses**: correctness, semantics, emission integrity, memory safety
> **Reasoning**: high — the plan-wide gate and the independent reviews

### Step 7.1: Documentation and Roadmap

**Reference**: [01 §Acceptance Criteria](01-requirements.md) · AR-19, AR-22
**Objective**: Remove the fixed rows and record the G0 completion.

- [ ] 7.1.1 Remove or narrow the #199/#203/#212/#213/#216/#217/#220 rows in `docs/known-limitations.md` and `site/guide/known-limitations.md` — `docs/known-limitations.md`, `site/guide/known-limitations.md`
- [ ] 7.1.2 Update the G0 entry in the release roadmap with this plan's link and the two accepted emission paths — `plans/v1.5.0-release/00-index.md`
- [ ] 7.1.3 Link this plan under `T-09` in the roadmap — `plans/00-roadmap.md`

**Deliverables**:
- [ ] The documentation and roadmap reflect the completed G0 work

**Verify (gate)**: `make check`

### Step 7.2: Full Gate and Reviews

**Reference**: [01 §Acceptance Criteria](01-requirements.md) · AR-17, AR-20
**Objective**: Run the full gate and the independent reviews.

- [ ] 7.2.1 Run `make check`, `make asan`, and `make ubsan` on the final tree — repository root
- [ ] 7.2.2 Dispatch the correctness, semantics, and emission-integrity reviews; fix every critical and major finding — `plans/per-instance-check-completion/05-findings.md`
- [ ] 7.2.3 Re-run the full gate after the review fixes and re-evaluate both known-limitations files — repository root

**Deliverables**:
- [ ] Gate green; no open critical or major review finding

**Verify (gate)**: `make check && make asan && make ubsan`

### Step 7.3: Close-out

**Reference**: [01 §Acceptance Criteria](01-requirements.md) · AR-20
**Objective**: Record the final evidence and close the plan.

- [ ] 7.3.1 Write the close-out summary in `05-findings.md` and mark the plan complete — `plans/per-instance-check-completion/05-findings.md`, `plans/per-instance-check-completion/00-index.md`

**Deliverables**:
- [ ] Plan complete; evidence recorded

**Verify (gate)**: `make check`

---

## Dependencies

```
Phase 1 (records + #212)
    ↓
Phase 2 (#213/#220, audit order)
    ↓
Phase 3 (#216 conditions)
    ↓
Phase 4 (#199 origin)
    ↓
Phase 5 (#203 paths + dot call)
    ↓
Phase 6 (#217 emission)
    ↓
Phase 7 (gate + docs)
```

The phases share the audit entry and the projection record, so they run in order. Phase 2
sets the audit order that Phases 3–6 rely on. Phase 5 adds the step resolver that Phase 6's
member lookup uses.

## Success Criteria

**Feature is complete when:**

1. ✅ All 35 ST cases pass; the concrete-twin controls are unchanged.
2. ✅ `make check`, `make asan`, and `make ubsan` pass.
3. ✅ No new diagnostic code and no `spec/` change.
4. ✅ The two emission paths build under the strict C flags and run correctly.
5. ✅ No ownership, drop, or IR-contract change.
6. ✅ Both known-limitations files are updated.
7. ✅ The release roadmap and `plans/00-roadmap.md` link the completed G0 plan.
8. ✅ The plan's findings file records the reviews and the close-out evidence.
