# Execution Plan: Front-end limits and checks

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-01 10:30
> **Progress**: 0/38 tasks (0%)
> **CodeOps Artifact Schema**: 1

## Overview

Six phases, by severity: the two critical findings first, then the literal fix, the field-move
spec ruling, the staged `embed`, and the close-out. Each feature phase follows spec tests → red →
implement → green → impl tests → gate, and lands in one commit with its docs.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---|
| 1 | Nesting limits (#62) | 9 |
| 2 | Generic recursion (#63) | 7 |
| 3 | Literals (#73) | 7 |
| 4 | Field moves out of temporaries (#90 item) | 6 |
| 5 | `embed` staged (#89 item) | 6 |
| 6 | Close-out | 3 |

**Total: 38 tasks across 6 phases**

> **⚠️ EXECUTION RULE — APPLIES TO EVERY AGENT EXECUTING THIS PLAN:**
>
> The task checkboxes below are the **single source of truth** for progress. Every task line
> appears exactly once. The executing agent MUST:
>
> 1. **On implementation:** mark the task `[~]` with a timestamp —
>    `- [~] 1.1.1 Task description ⏳ (implemented: YYYY-MM-DD HH:MM)`
> 2. **On verify pass:** promote it to `[x]` —
>    `- [x] 1.1.1 Task description ✅ (completed: YYYY-MM-DD HH:MM)`
> 3. **Update the Progress header** and the Last Updated stamp after EVERY task.
> 4. **Resume** at the first `[~]` task, else the first `[ ]` task.
> 5. **On blocker:** mark `[!]` and append `Blocked: <short reason>`.
>
> Timestamps come from `date '+%Y-%m-%d %H:%M'` — never invented.

---

## Phase 1: Nesting limits

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: xhigh — parser and entry-point change on every route; stack sizing; adversarial inputs

### Step 1.1: Specification tests

**Reference**: [03-01](03-01-nesting-limits.md) · AR-2, AR-8..AR-12, AR-22..AR-24

- [ ] 1.1.1 [spec-author] Add the E20009 row to `spec/14-diagnostics.md` §12 (AR-11 text), the golden `spec/tests/compile-fail/E20009_nesting_too_deep.clo`, `"E20009"` in `ASSERTED_CODES`; write ST-1..ST-13 in `compiler/tests/front_end_limits_spec_test.rs` and ST-14 in `compiler/tests/lsp_spec_test.rs` (07 §Nesting)
- [ ] 1.1.2 Red phase: run the new cases on the base compiler; record which crash, which pass (ST-1..ST-5 at 1,000 may already pass on some shapes), and why

### Step 1.2: Implementation

- [ ] 1.2.1 Parser counters, limits, E20009 report, and the bounded skip to end of file; the template sub-parser inherits the counters (03-01 §Proposed 1–3) — `compiler/src/parse/{mod,expr,stmt,types}.rs`, `compiler/src/analysis.rs`
- [ ] 1.2.2 `compiler/src/stack.rs` with `run_on_compiler_stack` (panic re-raised, spawn failure message, exit 1) and its use in `driver::run`, the `clorraine` entry, and the LSP stdio loop (03-01 §Proposed 4) — `compiler/src/{lib,stack,driver,main,clorraine_main,lsp_main}.rs`, `compiler/src/lsp/server.rs`
- [ ] 1.2.3 Measure the per-construct stack at the limit on the Linux debug build and the Windows release build (`make dist` candidate on the Windows test host); set `COMPILER_STACK_BYTES`; record the table in 03-01 §Measured stack
- [ ] 1.2.4 Green phase: ST-1..ST-14 pass; ST-1..ST-6 inputs pass on the Windows test host; record both in this task's note

### Step 1.3: Implementation tests and gate

- [ ] 1.3.1 Impl pins (07 §Implementation tests: counters, routes, sub-parser, stack helper, entry points) — `compiler/tests/front_end_limits_impl_test.rs`, unit tests in `parse/` and `stack.rs`
- [ ] 1.3.2 Docs: CHANGELOG `[Unreleased]` (E20009 and its limits); known limitations, docs and site (nesting and type limits with workarounds; the vbcc 128-block row citing #50) (03-06)
- [ ] 1.3.3 Phase gate: `make check` and `make asan`; reviews per 03-06 §Reviews; fix findings; commit

**Verify (gate)**: `make check && make asan`

---

## Phase 2: Generic recursion

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: high — type-stage and ownership-stage changes with termination arguments

### Step 2.1: Specification tests

**Reference**: [03-02](03-02-generic-recursion.md) · AR-3, AR-13, AR-25

- [ ] 2.1.1 [spec-author] Write ST-15..ST-23 in `compiler/tests/front_end_limits_spec_test.rs` (07 §Generic recursion)
- [ ] 2.1.2 Red phase: ST-15, ST-16, ST-19..ST-22 time out on the base; ST-17, ST-18, ST-23 pass (guards); record

### Step 2.2: Implementation

- [ ] 2.2.1 Explicit-argument containment check on the direct and dot routes (03-02 §Proposed 1) — `compiler/src/sema/call.rs`
- [ ] 2.2.2 Measure the largest instance type size and instance count over the spec corpus, `examples/`, `benchmarks/`, and the standard library; set the caps; record in 03-02 §Measured caps; thread `Diagnostics` through the three collectors and add the depth, type-size, and count caps with E10305 (03-02 §Proposed 2–3) — `compiler/src/own/generics.rs`, `compiler/src/own.rs`
- [ ] 2.2.3 Green phase: ST-15..ST-23 pass

### Step 2.3: Implementation tests and gate

- [ ] 2.3.1 Impl pins (containment per constructor; collectors' caps and diagnostics) and docs (CHANGELOG; known limitations: the instantiation caps and values) — `compiler/tests/front_end_limits_impl_test.rs`, `CHANGELOG.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`
- [ ] 2.3.2 Phase gate: `make check` and `make asan`; reviews per 03-06; fix findings; commit

**Verify (gate)**: `make check && make asan`

---

## Phase 3: Literals

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: high — AST representation change across the compiler; checker state

### Step 3.1: Specification tests

**Reference**: [03-03](03-03-literals.md) · AR-6, AR-14, AR-15, AR-26

- [ ] 3.1.1 [spec-author] Add the golden `spec/tests/compile-fail/E10202_unannotated_literal_overflow.clo`; write ST-24..ST-36 in `compiler/tests/front_end_limits_spec_test.rs` (07 §Literals)
- [ ] 3.1.2 Red phase: ST-24..ST-28 fail on the base (accepted or invalid C); ST-29..ST-36 pass (guards); record

### Step 3.2: Implementation

- [ ] 3.2.1 `Radix` on `Token::Int` and `ExprKind::Int`; every pattern site updated; emitted C for the spec corpus, `examples/`, and `benchmarks/` byte-identical to the base (03-03 §Proposed 1) — `compiler/src/{token.rs,lex/,ast/expr.rs}` and the pattern sites
- [ ] 3.2.2 Pending-default check, cleared by adaptation and casts, reported at the end of each full expression; negation rule (03-03 §Proposed 2) — `compiler/src/sema/{expr,ops,mod}.rs`
- [ ] 3.2.3 Green phase: ST-24..ST-36 pass

### Step 3.3: Implementation tests and gate

- [ ] 3.3.1 Impl pins (radix per form; pending defaults cleared) and docs (CHANGELOG: programs that compiled before now fail; known limitations: the oversized hex/binary row citing #155)
- [ ] 3.3.2 Phase gate: `make check` and `make asan`; reviews per 03-06 (with the emission-integrity auditor); fix findings; commit

**Verify (gate)**: `make check && make asan`

---

## Phase 4: Field moves out of temporaries

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: medium — spec text and pinning tests; code only if the tests show a gap

### Step 4.1: Specification tests

**Reference**: [03-04](03-04-temporary-field-moves.md) · AR-20

- [ ] 4.1.1 [spec-author] Apply the spec amendments (03-04 §Spec amendments); write ST-37..ST-44 in `compiler/tests/front_end_limits_spec_test.rs` (07 §Field moves)
- [ ] 4.1.2 Red phase: run ST-37..ST-44 on the base; the spec now admits behavior the compiler already has, so passing cases are expected — record each, and any case whose release point or acceptance differs

### Step 4.2: Implementation

- [ ] 4.2.1 Fix every difference the red phase recorded (release at statement end; acceptance of each shape) in `compiler/src/own/`, or record "none"
- [ ] 4.2.2 Green phase: ST-37..ST-44 pass

### Step 4.3: Implementation tests and gate

- [ ] 4.3.1 Impl pins for any code change from 4.2.1 (or record none); docs (CHANGELOG: field moves out of temporaries are part of the language)
- [ ] 4.3.2 Phase gate: `make check` and `make asan`; reviews per 03-06; fix findings; commit

**Verify (gate)**: `make check && make asan`

---

## Phase 5: `embed` staged

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: medium — spec status and diagnostics; authorized oracle amendments

### Step 5.1: Specification tests

**Reference**: [03-05](03-05-embed-staged.md) · AR-5, AR-18, AR-21

- [ ] 5.1.1 [spec-author] Apply the spec amendments (03-05 §Spec amendments); add the golden `E90006_embed_staged.clo` and `"E90006"` to `ASSERTED_CODES`; update the E10214 exclusion reason; amend the three `def_strict_build_integrity_spec_test.rs` assertions (AR-21); write ST-45..ST-50 in `compiler/tests/front_end_limits_spec_test.rs`
- [ ] 5.1.2 Red phase: ST-45..ST-47, ST-49, ST-50 (E90006) and the amended assertions fail on the base; ST-48 passes (guard); record

### Step 5.2: Implementation

- [ ] 5.2.1 E90006 in constant contexts, E10213 outside, no E10224 after E90006 (03-05 §Code) — `compiler/src/sema/expr.rs`, `compiler/src/consts/mod.rs`
- [ ] 5.2.2 Green phase: ST-45..ST-50 and the amended assertions pass

### Step 5.3: Implementation tests and gate

- [ ] 5.3.1 Amend the matching pins in `def_strict_build_integrity_impl_test.rs` (AR-21) and add a pin for the single report per site; docs (CHANGELOG; known limitations: `embed` staged)
- [ ] 5.3.2 Phase gate: `make check` and `make asan`; reviews per 03-06; fix findings; commit

**Verify (gate)**: `make check && make asan`

---

## Phase 6: Close-out

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: medium — docs and evidence; no behavior change

- [ ] 6.1.1 Final docs pass: CHANGELOG, both known-limitations files, spec mirrors, AGENTS.md; nothing stale (03-06 §Docs)
- [ ] 6.1.2 Plan gate: `make verify`; the Windows release `clc` from `make dist` passes the ST-1..ST-6 inputs on the Windows test host
- [ ] 6.1.3 Close-out: roadmap rows and index status; with the owner's approval, close #62, #63, #73, tick the R4 items on #89 and #90, and comment on (and close) #43 (03-06 §Issue close-out)

**Verify (gate)**: `make verify`

---

## Dependencies

```
Phase 1 (nesting; the parser type limit bounds Phase 2's containment walk)
    ↓
Phase 2 ── Phase 3 ── Phase 4 ── Phase 5   (independent; run in this order)
    ↓
Phase 6
```

---

## Success Criteria

**Feature is complete when:**

1. ✅ All phases completed
2. ✅ `make verify` passes; the Windows deep cases pass
3. ✅ No warnings or errors on any leg
4. ✅ No dead code
5. ✅ No input can crash or hang `clc`, `clorraine`, or the LSP through nesting or polymorphic recursion
6. ✅ Documentation updated in each phase's commit
7. ✅ Each phase reviewed per 03-06
8. ✅ Post-completion project re-analysis (handled by the exec-plan skill)
