# Execution Plan: Evaluation Order and Temporaries

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-11-28 23:00
> **Progress**: 0/49 tasks (0%)
> **CodeOps Artifact Schema**: 1

## Overview

Five phases: value-position updates (03-01), evaluation order (03-02), statement-end release
(03-03), module initializers (03-04), then docs, measurements, the final gate, and close-out
(03-05). Each feature phase is spec tests → red → implement → green → impl tests → gate.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
| ----- | ----- | ----- |
| 1 | Value-position updates | 9 |
| 2 | Evaluation order | 14 |
| 3 | Statement-end release | 13 |
| 4 | Module initializers | 8 |
| 5 | Docs, measurements, final gate | 5 |

**Total: 49 tasks across 5 phases**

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
>    The plan lifecycle is `Ready`, `Executing`, `Done`, or `Blocked`, derived from these markers.
>
> Timestamps come from `date '+%Y-%m-%d %H:%M'` — never invented. Failure to keep the marks
> current means progress is invisible after crashes, context resets, or session handoffs.

**Standing rules for every phase** (AGENTS.md and AR-21): all commands run through
`make -C docker exec IMAGE=clorraine-sdk:windows-cli CMD="..."` or the `make` targets with
`IMAGE=clorraine-sdk:windows-cli`, with `TMPDIR` and `CODEOPS_TMPDIR` under `build/tmp`; scratch
goes in `build/tmp/`. A spec test that fails is an implementation defect, never a test edit; a
task that would change an existing spec test (the AR-21 list in 02 §Test pins) stops and asks the
user. Impl-test pins change only for the intended emission change. No plan or requirement
identifier enters source, tests, or doc comments. Before each phase's gate, re-read
`docs/known-limitations.md` and `site/guide/known-limitations.md` (prime directive).

**Review per phase** (AGENTS.md §CodeOps): Phases 1–4 — correctness reviewer (general agent with
`.opencode/agents/correctness-reviewer.md`), `memory-safety-auditor`, `emission-integrity-auditor`,
and `semantics-reviewer` (general agent with `.opencode/agents/semantics-reviewer.md`, with the
spec/17 lowering lens); Phase 5 — correctness reviewer. Packets carry the blast-radius and
test-integrity steps. An `amiga-platform-reviewer` joins only if a phase touches `std.amiga.*`, a
shim, an FS-UAE gate, or a golden (03-05 §Error Handling).

---

## Phase 1: Value-position updates

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, `compiler/src/own/{lower,expr,sequencing}.rs`, `compiler/src/codegen/{updates,guards,expr}.rs`, `compiler/src/codegen.rs` (module list), the impl suites that pin `(i)++` (02 §Test pins), `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: high — compiler-semantics change to the IR and three fill renderers.

### Step 1.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-1..ST-7 · [03-01](03-01-updates.md) · AR-7, AR-10, AR-22, AR-26

- [ ] 1.1.1 [spec-author] Write ST-1..ST-7 with the legs of 07 §Legs (host debug and release, UBSan, hosted-amiga, hosted-amiga-13 under `vamos`, vbcc build-only) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs`
- [ ] 1.1.2 Red phase: run the declared spec file; record which cases fail (expected: ST-1, ST-2, ST-3, ST-5, ST-6, ST-7 under UBSan or by value) and justify any that pass

### Step 1.2: Implementation

**Reference**: [03-01 §Proposed Changes](03-01-updates.md#proposed-changes) · AR-10, AR-15

- [ ] 1.2.1 Lower a value-position integer `++`/`--` to a `Materialize` over the update, pinning the place's pointer or run-time index first; floats unchanged — `compiler/src/own/lower.rs`, `compiler/src/own/sequencing.rs`
- [ ] 1.2.2 Render the update fill at the eager, guarded, and loop-prefill sites through `update_fill_statements` / `update_fill_expression` — `compiler/src/codegen/updates.rs`, `compiler/src/codegen/guards.rs`
- [ ] 1.2.3 Lower a statement update through a dereference as the unsigned compound store through the pinned pointer (AR-7a) — `compiler/src/own/expr.rs`
- [ ] 1.2.4 Green phase: ST-1..ST-7 pass on every leg

### Step 1.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals) · AR-21

- [ ] 1.3.1 Write the update impl tests (each fill site and width, a volatile field read once and written once, no raw integer `++(`/`)++` in the emitted corpus and examples) and update the `(i)++` pins for the intended change — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`, the three suites in 02 §Test pins
- [ ] 1.3.2 Known limitations: re-evaluate both files for this phase — `docs/known-limitations.md`, `site/guide/known-limitations.md`
- [ ] 1.3.3 Phase gate passes

**Deliverables**:
- [ ] ST-1..ST-7 green; probe WS3/310 clean under UBSan
- [ ] All verification passing

**Verify (gate)**: `make check && make ubsan`

---

## Phase 2: Evaluation order

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, `compiler/src/own/{sequencing,lower,call,expr,statements}.rs`, `compiler/src/codegen/{guards,function}.rs`, impl suites whose order pins change, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: xhigh — adversarial ordering rule; a wrong stability verdict silently reorders.

### Step 2.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-8..ST-25, ST-46 · [03-02](03-02-evaluation-order.md) · AR-4, AR-6, AR-9, AR-15, AR-27

- [ ] 2.1.1 [spec-author] Write ST-8..ST-25 and ST-46 (07 legs; ST-11 and ST-46(b) on host and hosted-amiga) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs`
- [ ] 2.1.2 Red phase: run the declared spec file; record the failures and the GCC-luck passes 07 lists (ST-18, ST-25, parts of ST-4/ST-9)

### Step 2.2: Implementation

**Reference**: [03-02 §Proposed Changes](03-02-evaluation-order.md#proposed-changes) · AR-4, AR-9, AR-14, AR-15, AR-27

- [ ] 2.2.1 Add the E/T/S/R classifier, the construct write facts, the function's address-taken set, and `pin_positions`, with unit tests per class — `compiler/src/own/sequencing.rs`, `compiler/src/own.rs`
- [ ] 2.2.2 Apply the rule to calls (callee, receiver, arguments; owned arguments bound at their own position), closure calls, and intrinsic arguments — `compiler/src/own/call.rs`, `compiler/src/own/lower.rs`
- [ ] 2.2.3 Apply the rule to binary operands, index base and index, and struct and array literal operands — `compiler/src/own/lower.rs`
- [ ] 2.2.4 Apply the rule to assignment and compound assignment (location, old-value read, right side) — `compiler/src/own/statements.rs`, `compiler/src/own/expr.rs`
- [ ] 2.2.5 Use deferred pins in guarded and loop contexts and settle a bare deferred `Materialize` at its own position — `compiler/src/own/lower.rs`, `compiler/src/codegen/guards.rs`
- [ ] 2.2.6 Evaluate an assignment's right side before releasing the old value, in the ownership record and the emitter (AR-4) — `compiler/src/codegen/function.rs`, `compiler/src/own/statements.rs`
- [ ] 2.2.7 Lower `assert` so the condition is pinned before the message, the message is evaluated on every path, and the guard tests the pinned condition (AR-27) — `compiler/src/own/lower.rs`, `compiler/src/codegen/function.rs`
- [ ] 2.2.8 Green phase: ST-8..ST-25 and ST-46 pass on every leg; the AR-21 spec tests pass

### Step 2.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals) · AR-17, AR-21

- [ ] 2.3.1 Write the order impl tests (classifier per construct, no pin in the benchmark hot loops, emitted order for the GCC-luck shapes, volatile reads, intrinsic arguments, deferred-fill settling, determinism) — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`
- [ ] 2.3.2 Update the existing impl pins that the intended order change moves, suite by suite, with the reason in each changed assertion's comment, in batches of at most five suites recorded in the notes — the impl suites under `compiler/tests/`
- [ ] 2.3.3 Known limitations: remove the reassignment row (AR-4); re-evaluate both files — `docs/known-limitations.md`, `site/guide/known-limitations.md`
- [ ] 2.3.4 Phase gate passes

**Deliverables**:
- [ ] ST-8..ST-25 and ST-46 green; probes WS1/021 and 066 print their expected output
- [ ] All verification passing

**Verify (gate)**: `make check && make asan && make ubsan && make corpus-amiga`

---

## Phase 3: Statement-end release

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, `compiler/src/ir.rs`, `compiler/src/own.rs`, `compiler/src/own/{statement_owners,statements,loops,lower,call,liveness,instance_check}.rs`, `compiler/src/codegen/{function,cleanup,guards}.rs`, impl suites whose `__cl_owned` placement pins change, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: xhigh — memory-safety critical: an early release behind an unseen view is a silent use-after-free.

### Step 3.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-26..ST-40, ST-47 · [03-03](03-03-statement-temporaries.md) · AR-3, AR-8, AR-11, AR-12, AR-24, AR-28

- [ ] 3.1.1 [spec-author] Write ST-26..ST-40 and ST-47 (07 legs; ST-38 and ST-47 compile-only; ST-31 on host and hosted-amiga) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs`
- [ ] 3.1.2 Red phase: run the declared spec file; record the failures (ST-37 passes today as a regression guard)

### Step 3.2: Implementation

**Reference**: [03-03 §Proposed Changes](03-03-statement-temporaries.md#proposed-changes) · AR-3, AR-8, AR-11, AR-12, AR-13, AR-19, AR-24, AR-28

- [ ] 3.2.1 Let release entries, early-edge copies, and `Return.releases` name a generated owner's place; render them null-safely — `compiler/src/ir.rs`, `compiler/src/own.rs`, `compiler/src/codegen/function.rs`, `compiler/src/codegen/cleanup.rs`
- [ ] 3.2.2 Add the owner floor, the view-carrying classification, and the drain (owner leaves its scope's cleanup order, release event recorded, owners declared in every pass), wired into `check_stmt` — `compiler/src/own/statement_owners.rs`, `compiler/src/own/statements.rs`, `compiler/src/own/lower.rs`
- [ ] 3.2.3 Drain conditions, scrutinees, and `for` steps after each evaluation (AR-3); remove the do-while condition-release copies (`append_condition_releases`), which hold nothing once conditions drain; codegen's derived re-fill releases stay (AR-19) — `compiler/src/own/statements.rs`, `compiler/src/own/loops.rs`
- [ ] 3.2.4 Drain `for` init clauses, element-loop iterables after the loop, `return` before the ladder, and each `defer`-body statement (AR-11, AR-12) — `compiler/src/own/loops.rs`, `compiler/src/own/statements.rs`, `compiler/src/codegen/cleanup.rs`
- [ ] 3.2.5 Locate why a nested owner behind a loop-carried view loses its loan, then record it so `E10030` reports as for the single-level form (AR-24) — `compiler/src/own/lower.rs`, `compiler/src/own/liveness.rs`
- [ ] 3.2.6 Make the local-owner judgment name the user local a returned view derives through instead of a generated owner (AR-28) — `compiler/src/own/statements.rs`, `compiler/src/own/instance_check.rs`
- [ ] 3.2.7 Green phase: ST-26..ST-40 and ST-47 pass on every leg; ST-1..ST-25, ST-46, and the AR-21 spec tests pass

### Step 3.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals) · AR-8, AR-21

- [ ] 3.3.1 Write the drain impl tests (one release per owner per path, no ladder rung for a drained owner, speculative-pass identity, each AR-8 clause, the coarse mixed statement) — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`
- [ ] 3.3.2 Update the existing `__cl_owned` placement pins for the intended change, suite by suite, in batches of at most five suites recorded in the notes — the impl suites in 02 §Test pins
- [ ] 3.3.3 Known limitations: add the coarse-case row and the retained-`cstring` row (AR-20); re-evaluate both files — `docs/known-limitations.md`, `site/guide/known-limitations.md`
- [ ] 3.3.4 Phase gate passes

**Deliverables**:
- [ ] ST-26..ST-40 and ST-47 green; probes WS2/219, 226, 227, 228, 229, 246, 247, 260 print their expected output
- [ ] All verification passing

**Verify (gate)**: `make check && make asan && make ubsan && make corpus-amiga && make run-fault-amiga`

---

## Phase 4: Module initializers

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, `compiler/tests/module_initializer_integrity_impl_test.rs`, `compiler/src/own/sequencing.rs`, `compiler/src/codegen/{program,updates}.rs`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: high — compiler-semantics change in a separate emitter walk.

### Step 4.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-41..ST-45 · [03-04](03-04-module-initializers.md) · AR-5

- [ ] 4.1.1 [spec-author] Write ST-41..ST-45 (07 legs) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs`
- [ ] 4.1.2 Red phase: run the declared spec file; record the failures

### Step 4.2: Implementation

**Reference**: [03-04 §Proposed Changes](03-04-module-initializers.md#proposed-changes) · AR-5, AR-8, AR-9, AR-10

- [ ] 4.2.1 Add `classify_value` and apply the pin rule in `materialize_init_value` — `compiler/src/own/sequencing.rs`, `compiler/src/codegen/program.rs`
- [ ] 4.2.2 Release each initializer's module-init temporaries after its own store (view-carrying ones keep the function-end release) and render initializer updates through the update fills — `compiler/src/codegen/program.rs`, `compiler/src/codegen/updates.rs`
- [ ] 4.2.3 Green phase: ST-41..ST-45 pass on every leg; ST-1..ST-40, ST-46, ST-47, and the AR-21 spec tests pass

### Step 4.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals)

- [ ] 4.3.1 Write the initializer impl tests (order, per-initializer release, view-carrying initializer) and update the `module_initializer_integrity_impl_test.rs:1836` pin — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`, `compiler/tests/module_initializer_integrity_impl_test.rs`
- [ ] 4.3.2 Known limitations: re-evaluate both files — `docs/known-limitations.md`, `site/guide/known-limitations.md`
- [ ] 4.3.3 Phase gate passes

**Deliverables**:
- [ ] ST-41..ST-45 green
- [ ] All verification passing

**Verify (gate)**: `make check && make asan && make ubsan`

---

## Phase 5: Docs, measurements, final gate

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Expected modification set**: `docs/known-limitations.md`, `site/guide/known-limitations.md`, `site/examples/hello.md`, `site/language/ownership.md`, `site/language/from-c.md`, `plans/00-roadmap.md`, this plan folder · scope mode: strict
> **Reasoning**: medium — docs and the full gate matrix.

### Step 5.1: Documentation

**Reference**: [03-05 §Documentation](03-05-docs-and-gates.md#documentation-ar-20-ar-25) · AR-20, AR-25

- [ ] 5.1.1 Complete the known-limitations pass (AR-20, AR-25 rows; §2 loop-condition text) and the site summary — `docs/known-limitations.md`, `site/guide/known-limitations.md`
- [ ] 5.1.2 Update the hello example, add the "when temporaries drop" paragraph and the evaluation-order sentence, and run `make site-check` — `site/examples/hello.md`, `site/language/ownership.md`, `site/language/from-c.md`

### Step 5.2: Measurements

**Reference**: [03-05 §Final gate](03-05-docs-and-gates.md#final-gate-ar-16-ar-17-ar-23) · AR-17, AR-18, AR-19, AR-23

- [ ] 5.2.1 Record the `m68k_debug` size change per benchmark, the `-O0` frame of every example and demo before and after, the count of codegen-derived releases left for the single-drop-authority plan, and the effectful-chain stack threshold before and after; add a known-limitations note only if a function crosses W10004 — this plan folder (notes below), `docs/known-limitations.md`

### Step 5.3: Final gate and close-out

**Reference**: [03-05 §Final gate](03-05-docs-and-gates.md#final-gate-ar-16-ar-17-ar-23), [§Close-out](03-05-docs-and-gates.md#close-out) · AR-16

- [ ] 5.3.1 Final gate: `make verify`, `make asan`, `make ubsan`, `make corpus-amiga`, `make bench` + `make bench-base COMMIT=a995cd87` + `make bench-compare`, `make bench-compile` + the 21-run `compile_time.py compare --limit 10 --metric min_cpu_ns` against `a995cd87`, `make toolchain-check TOOLCHAIN=$HOME/.local/share/clorraine/toolchains/rc24`
- [ ] 5.3.2 Close out: roadmap rows (the plan, DEF-583, DEF-584, DEF-602) and the index status; issues #41, #55, #56, #74 are closed only with the user's approval, and the AR-25 push leak is listed for filing — `plans/00-roadmap.md`, `plans/evaluation-order-and-temporaries/00-index.md`

**Deliverables**:
- [ ] ST-1..ST-47 green; docs and notices updated; final gate green
- [ ] Measurements recorded

**Verify (gate)**: the AR-16 matrix in 5.3.1

---

## Dependencies

```
Phase 1 (updates: the update is an E operand and has its own pins)
    ↓
Phase 2 (order: owned pins create owners at their own position)
    ↓
Phase 3 (statement-end release: drains the owners Phase 2 places)
    ↓
Phase 4 (initializers: reuses the classifier, the update fills, and the AR-8 test)
    ↓
Phase 5 (docs, measurements, final gate)
```

Within a phase, tasks run in the listed order; 2.2.1 precedes 2.2.2–2.2.7, 3.2.1 precedes 3.2.2–3.2.6.

---

## Success Criteria

**Feature is complete when:**

1. ✅ All phases completed
2. ✅ All verification passing (the AR-16 final gate)
3. ✅ No warnings/errors
4. ✅ No dead code — the do-while condition-release copies are removed, not left unused; the stale "owns its storage only until the statement ends" comment (`own/lower.rs:5178-5180`) is true again
5. ✅ Security hardened — no use-after-free, double free, leak, or undefined behaviour under the sanitizers for any accepted program
6. ✅ Documentation updated (AR-20)
7. ✅ Code reviewed per phase (AGENTS.md dispatch)
8. ✅ Post-completion project re-analysis (handled by the exec-plan skill)

## Notes

_(Phase notes, review records, and the Phase 5 measurements are added here during execution.)_
