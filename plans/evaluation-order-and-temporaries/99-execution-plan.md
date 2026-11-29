# Execution Plan: Evaluation Order and Temporaries

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-11-29 04:15 (executing Phase 1)
> **Progress**: 9/49 tasks (18%)
> **CodeOps Artifact Schema**: 1

## Overview

Five phases: value-position updates (03-01), evaluation order (03-02), statement-end release
(03-03), module initializers (03-04), then measurements, docs, the final gate, and close-out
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
| 5 | Measurements, docs, final gate | 5 |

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

**Commits** (`--auto-commit`, AR-29): one commit and push per phase after its gate and review, so
`main` never carries a red spec test; review fixes are follow-up commits.

**Review per phase** (AGENTS.md §CodeOps): Phases 1–4 — correctness reviewer (general agent with
`.opencode/agents/correctness-reviewer.md`), `memory-safety-auditor`, `emission-integrity-auditor`,
and `semantics-reviewer` (general agent with `.opencode/agents/semantics-reviewer.md`, with the
spec/17 lowering lens); Phase 5 — correctness reviewer. Packets carry the blast-radius and
test-integrity steps. An `amiga-platform-reviewer` joins only if a phase touches `std.amiga.*`, a
shim, an FS-UAE gate, or a golden (03-05 §Error Handling).

---

## Phase 1: Value-position updates

> **Phase baseline tree**: ed9c1a85c708b4b64a50df10b994e39b8e7bd3bc (at `6c9d8614`)
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, `compiler/src/own/{lower,expr}.rs`, `compiler/src/codegen/{updates,guards,expr,function}.rs`, `compiler/src/codegen/control.rs` (the `for` step header; added at execution), `compiler/src/codegen.rs` (module list), the impl suites that pin `(i)++` (02 §Test pins), `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: high — compiler-semantics change to the update lowering and three renderers.

### Step 1.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-1..ST-7, ST-51 · [03-01](03-01-updates.md) · AR-7, AR-10, AR-22, AR-26

- [x] 1.1.1 [spec-author] Write ST-1..ST-7 and ST-51 with the legs of 07 §Legs, including the suite's own sanitizer controls, `-no-pie` sanitizer links, and the stub-free sequence helpers ST-4 and ST-51 use (`pair`, `three`; 07 §Fixtures) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs` ✅ (completed: 2026-11-29 04:17; written inline after the spec-test-author dispatch stopped on a usage limit before writing anything — the author is therefore not implementation-blind; expectations copied verbatim from 07)
- [x] 1.1.2 Red phase: run the declared spec file plain, with `RDC_ASAN=1`, and with `RDC_UBSAN=1` (07 §Test Slices); record the failures (expected: ST-1, ST-2, ST-5, ST-7 under UBSan only; ST-6 by value) and the cases already green today (ST-3, ST-4, ST-51, 07 §Red-phase notes) ✅ (completed: 2026-11-29 04:17; run on a clean `6c9d8614` worktree, because the main tree already held the implementation: plain 8 passed / 1 failed, ASan 8/1, UBSan 4/5; the statement update through a dereference fails by value on every run and every run leg (`0`, `0 0`, `-2147483648`); the wrap, i32 value, dereference value, and `&&` cases fail under UBSan only, each with `signed integer overflow: 2147483647 + 1`; the narrow-width, position, and global-read cases pass today as guards; both sanitizer activation controls pass; the m68k and vbcc legs ran)

### Step 1.2: Implementation

**Reference**: [03-01 §Proposed Changes](03-01-updates.md#proposed-changes) · AR-10, AR-15

- [x] 1.2.1 Pin every value-position integer `++`/`--` into a fresh statement temporary — an eager `Statement::Assign` at the update's own position, the existing `Materialize` in guarded and loop contexts — pinning the place's pointer or run-time index first; floats unchanged — `compiler/src/own/lower.rs` ✅ (completed: 2026-11-29 04:18; implemented 2026-11-29 04:17; verified by the green phase in 1.2.4; `lower_integer_update` pins the update through `pin_update_value` (an eager `Statement::Assign`, or the deferred fill in guarded and loop contexts) after pinning a non-stable deref pointer; an element index is not pinned, since a side-effecting index already fills its temporary once through the update statement's guards (mechanical refinement); a scalar that is already a deferred fill is not re-wrapped by a guarded binary pin)
- [x] 1.2.2 Render an update into its temporary at the eager store, the guarded comma form, and the loop-condition prefill through `update_fill_statements` / `update_fill_expression` — `compiler/src/codegen/updates.rs`, `compiler/src/codegen/function.rs`, `compiler/src/codegen/guards.rs`, `compiler/src/codegen.rs` ✅ (completed: 2026-11-29 04:18; implemented 2026-11-29 04:17; verified by the green phase in 1.2.4; `codegen/updates.rs` (`integer_update`, `update_fill_statements`, `update_fill_expression`) rendered at the eager store (`function.rs`), the guarded comma fill and the statement fill that the loop prefill also uses (`guards.rs`), and the `for` step header (`control.rs`))
- [x] 1.2.3 Lower a statement update through a dereference as the unsigned compound store through the pinned pointer, with `pin_deref_projection` made `pub(super)` (AR-7a) — `compiler/src/own/expr.rs`, `compiler/src/own/lower.rs` ✅ (completed: 2026-11-29 04:18; implemented 2026-11-29 04:17; verified by the green phase in 1.2.4; `emit_deref_update` writes through the pinned pointer with the compound read-modify-write)
- [x] 1.2.4 Green phase: ST-1..ST-7 and ST-51 pass on every leg (all three runs); the existing update spec tests of 02 §Test pins keep their single report ✅ (completed: 2026-11-29 04:18; plain, `RDC_ASAN=1`, and `RDC_UBSAN=1`: 9 passed, 0 failed each, every leg incl. both `vamos` profiles and vbcc; `eval_emission_integrity_spec_test` 68 passed and `store_emission_integrity_spec_test` 32 passed, unchanged; probe WS3/310 under the probe runner with `--sanitize`: 8 pass, 0 fail)

### Step 1.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals) · AR-21

- [x] 1.3.1 Write the update impl tests (each fill site and width, a volatile field read once and written once, no raw integer `++(`/`)++` in the emitted corpus and examples) and update the `(i)++` pins for the intended change — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`, the three suites in 02 §Test pins ✅ (completed: 2026-11-29 04:25; `evaluation_order_and_temporaries_impl_test` 9 cases (every width eager, the guarded and `?:` comma form with one temporary, the loop and `do` prefill, the `for` header, the dereferenced-call pointer pinned once as value and statement, the float operator kept, a volatile overlay field read once and written once, determinism, and a corpus-and-examples sweep with no raw `++(`/`)++`/`--(`/`)--`); 11 pins updated for the intended spelling in `conditional_projection_integrity_impl_test.rs` (2), `conditional_projection_residue_impl_test.rs` (8), `module_initializer_integrity_impl_test.rs` (1, the ordinary function `fromupdate`); the four suites pass)
- [x] 1.3.2 Known limitations: re-evaluate both files for this phase — `docs/known-limitations.md`, `site/guide/known-limitations.md` ✅ (completed: 2026-11-29 04:25; both files re-read: no row describes the value-position `++`/`--` overflow or the dropped `(*q)++;`, and §2 (the GCC 15 loop-condition split) is unaffected; known limitations unchanged for Phase 1)
- [x] 1.3.3 Phase gate passes ✅ (completed: 2026-11-29 04:33; `make check IMAGE=clorraine-sdk:windows-cli` exit 0 (167 suites ok; fuzz smoke 28 cases, 0 failures) and `make ubsan` exit 0 (13 suites, the new spec suite included))

**Deliverables**:
- [x] ST-1..ST-7 and ST-51 green; probe WS3/310 passes under the probe runner with `--sanitize` (01 acceptance criterion 2)
- [x] All verification passing

**Verify (gate)**: `make check && make ubsan`

**Notes (Phase 1)**: the spec-test-author dispatch stopped on a usage limit before writing
anything, so the orchestrator wrote the suite inline from 07 (not implementation-blind; the red
phase ran on a clean `6c9d8614` worktree because the main tree already held the implementation).
Mechanical refinement: an element index is not pinned for a value-position update (a
side-effecting index already fills its temporary once through the update statement's guards).
Runtime AR-30 (loop-condition settling) and AR-29 (per-phase commits).

**Review (2026-11-29)**: correctness reviewer (general agent with the brief), memory-safety
auditor, emission-integrity auditor, and semantics reviewer (general agent with the brief), in
parallel on the phase diff from baseline `ed9c1a85`. Findings: RV-001/SR-001 (also emission F-1)
🟠 a statement update through a dereferenced element ran a side-effecting index twice; SR-002 🟠
the first form of AR-30 reordered a no-update loop condition (`f3(arr()[bump() % 4], arr3(), c)`);
RV-004 (emission F-2) 🟠 a generic body's `return y++` kept the raw C operator (also on base,
inside FR-7); RV-002 🟡 the corpus sweep is only a regression guard; RV-003 🟡 roadmap row stale.
Memory safety: no finding; the guarded-pin change removes a base double free in a generic
instance. Auto-design rulings: all fixed (fix baseline `90ad3560`): `pin_store_target` in
`emit_deref_update`, AR-30 narrowed to integer-update fills, the pinned path for type-parameter
updates, three impl cases (`should_pin_the_index_once_…`, `should_wrap_at_the_instance_width_…`,
`should_keep_argument_order_when_a_loop_condition_settles_without_an_update`), the sweep's doc
comment, the roadmap row. Pre-existing defects found by the reviewers are in 02 §Out of scope.
Re-review (once, on the fix diff: semantics reviewer and emission-integrity auditor): SR-001,
SR-002, RV-001/F-1, and RV-004/F-2 resolved with evidence (`2 2 2 1`; `log=123` in `while`, `do`,
`for`; `probe.min1` exit 110; integer generic instances unsigned, float instances keep the C
operator); no new finding; the corpus emission is byte-identical to base apart from the intended
shapes. Gate after the fixes: `make check` exit 0 (167 suites, fuzz smoke 28/0) and `make ubsan`
exit 0 (13 suites). Three loop-condition mixed-order shapes the re-review confirmed as
pre-existing (an update or read before a loop-head statement) join the Phase 2 red set.

---

## Phase 2: Evaluation order

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, `compiler/src/own.rs` (module list and re-exports), `compiler/src/own/{sequencing,lower,call,expr,statements}.rs`, `compiler/src/codegen/{guards,function}.rs`, impl suites whose order pins change, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: xhigh — adversarial ordering rule; a wrong stability verdict silently reorders.

### Step 2.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-8..ST-25, ST-46, ST-49, ST-50, §Fixtures · [03-02](03-02-evaluation-order.md) · AR-4, AR-6, AR-9, AR-15, AR-27

- [ ] 2.1.1 [spec-author] Build the probe stub, the Tok module, and the sequence helpers of 07 §Fixtures and smoke-test the stub on host, both `vamos` profiles, and vbcc; then write ST-8..ST-25, ST-46, ST-49, and ST-50 (07 legs; the fault cases with the per-leg observable of 07 §Legs) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs`
- [ ] 2.1.2 Red phase: the three runs of 07 §Test Slices; record the failures (ST-24 is reliably red under ASan; its plain result is undefined, record it) and the already-green cases 07 lists (ST-9 except its first line, ST-11(c), the second half of ST-17, ST-18, ST-21, ST-25)

### Step 2.2: Implementation

**Reference**: [03-02 §Proposed Changes](03-02-evaluation-order.md#proposed-changes) · AR-4, AR-9, AR-14, AR-15, AR-27

- [ ] 2.2.1 Add the E/T/S/R classifier as a `FunctionChecker` method (S only for scalar locals and parameters; a type-name call is a cast), the construct write facts, the function's `&`-operand set, and `pin_positions`, with unit tests per class; declare `mod sequencing;` and re-export `OperandClass` and `pin_positions` — `compiler/src/own/sequencing.rs`, `compiler/src/own.rs`
- [ ] 2.2.2 Apply the rule to calls (callee, receiver, arguments; owned arguments bound at their own position), closure calls, and intrinsic arguments — `compiler/src/own/call.rs`, `compiler/src/own/lower.rs`
- [ ] 2.2.3 Apply the rule to binary operands, index base and index, and struct and array literal operands — `compiler/src/own/lower.rs`
- [ ] 2.2.4 Apply the rule to assignment and compound assignment (location, old-value read, right side) — `compiler/src/own/statements.rs`, `compiler/src/own/expr.rs`
- [ ] 2.2.5 Use deferred pins in guarded and loop contexts and settle a bare deferred `Materialize` at its own position — `compiler/src/own/lower.rs`, `compiler/src/codegen/guards.rs`
- [ ] 2.2.6 Evaluate an assignment's right side before releasing the old value, in the ownership record and the emitter (AR-4) — `compiler/src/codegen/function.rs`, `compiler/src/own/statements.rs`
- [ ] 2.2.7 Lower `assert` so the condition is pinned before the message, and make the emitter evaluate the message on every path (its guards, the discarded value, the release of an owned `String`) before it tests the condition (AR-27) — `compiler/src/own/lower.rs`, `compiler/src/codegen/function.rs`
- [ ] 2.2.8 Green phase: ST-8..ST-25, ST-46, ST-49, and ST-50 pass on every leg (all three runs); ST-1..ST-7, ST-51, and the AR-21 spec tests pass

### Step 2.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals) · AR-17, AR-21

- [ ] 2.3.1 Write the order impl tests (classifier per class and construct row, the benchmark hot-loop bodies gain no pin or temporary, emitted order for the GCC-luck shapes including the callee before its arguments and the dot receiver, volatile reads, intrinsic arguments, deferred-fill settling, a direct read before an update inside a guarded or loop operand, no `__cl_save` for `b = Box<String> { value: b.value };`, determinism) — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`
- [ ] 2.3.2 Update the existing impl pins that the intended order change moves, suite by suite, with the reason in each changed assertion's comment, in batches of at most five suites recorded in the notes — the impl suites under `compiler/tests/`
- [ ] 2.3.3 Known limitations: remove the reassignment row (AR-4); re-evaluate both files — `docs/known-limitations.md`, `site/guide/known-limitations.md`
- [ ] 2.3.4 Phase gate passes

**Deliverables**:
- [ ] ST-8..ST-25, ST-46, ST-49, and ST-50 green; probes WS1/021 and 066 pass under the probe runner (01 acceptance criterion 2)
- [ ] All verification passing

**Verify (gate)**: `make check && make asan && make ubsan && make corpus-amiga`

---

## Phase 3: Statement-end release

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, `compiler/src/ir.rs`, `compiler/src/borrow.rs`, `compiler/src/own.rs`, `compiler/src/own/{statement_owners,statements,loops,lower,call,liveness,instance_check,flow,tests}.rs`, `compiler/src/codegen/{function,cleanup,guards}.rs`, impl suites whose `__cl_owned` placement pins change, `docs/known-limitations.md`, `site/guide/known-limitations.md`, `site/examples/hello.md`, `site/language/ownership.md`, this plan folder · scope mode: strict
> **Reasoning**: xhigh — memory-safety critical: an early release behind an unseen view is a silent use-after-free.

### Step 3.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-26..ST-40, ST-47, ST-48 · [03-03](03-03-statement-temporaries.md) · AR-3, AR-8, AR-11, AR-12, AR-24, AR-28

- [ ] 3.1.1 [spec-author] Write ST-26..ST-40, ST-47, and ST-48 (07 legs; ST-38 and ST-47 compile-only; ST-31 on host and hosted-amiga) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs`
- [ ] 3.1.2 Red phase: the three runs of 07 §Test Slices; record the failures and the already-green regression guards (ST-36, all of ST-37, ST-40, ST-48(c)–(e))

### Step 3.2: Implementation

**Reference**: [03-03 §Proposed Changes](03-03-statement-temporaries.md#proposed-changes) · AR-3, AR-8, AR-11, AR-12, AR-13, AR-19, AR-24, AR-28

- [ ] 3.2.1 Let release entries, early-edge copies, and `Return.releases` name a generated owner's place, updating every `Release.temp` consumer of 03-03 §Integration Points; render them null-safely — `compiler/src/ir.rs`, `compiler/src/own.rs`, `compiler/src/own/loops.rs`, `compiler/src/own/tests.rs`, `compiler/src/codegen/function.rs`, `compiler/src/codegen/cleanup.rs`
- [ ] 3.2.2 Add the shared lend-capable predicate, the owner floor, the view-carrying classification (clauses (i)–(iv)), and the drain (owner leaves its scope's cleanup order, release event recorded, owners declared in every pass), wired into `check_stmt` — `compiler/src/borrow.rs`, `compiler/src/own/statement_owners.rs`, `compiler/src/own/statements.rs`, `compiler/src/own/lower.rs`
- [ ] 3.2.3 Drain non-view-carrying conditions, scrutinees, and `for` steps after each evaluation, storing the value first only when something drains (AR-3, AR-8); remove the do-while condition-release copies (`append_condition_releases`) unless a view-carrying condition still needs them; codegen's derived re-fill releases stay (AR-19) — `compiler/src/own/statements.rs`, `compiler/src/own/loops.rs`
- [ ] 3.2.4 Drain `for` init clauses, `return` before the ladder, and each `defer`-body statement; make the element-loop iterable's temporary and owners releases of the loop's own scope, so `break`, `return`, and the normal exit release them and `continue` does not, except that a view-carrying iterable's owners keep today's placement (AR-11, AR-12) — `compiler/src/own/loops.rs`, `compiler/src/own/flow.rs`, `compiler/src/own.rs`, `compiler/src/own/statements.rs`, `compiler/src/codegen/cleanup.rs`
- [ ] 3.2.5 Locate why a nested owner behind a loop-carried view loses its loan, then record it so `E10030` reports as for the single-level form (AR-24) — `compiler/src/own/lower.rs`, `compiler/src/own/liveness.rs`
- [ ] 3.2.6 Make the local-owner judgment name the user local a returned view derives through instead of a generated owner (AR-28) — `compiler/src/own/statements.rs`, `compiler/src/own/instance_check.rs`
- [ ] 3.2.7 Green phase: ST-26..ST-40, ST-47, and ST-48 pass on every leg (all three runs); ST-1..ST-25, ST-46, ST-49..ST-51, and the AR-21 spec tests pass

### Step 3.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals) · AR-8, AR-21

- [ ] 3.3.1 Write the drain impl tests (one release per owner per path, no ladder rung for a drained owner, the loop-scope iterable releases, speculative-pass identity, each AR-8 clause and type-test leaf including the hosted-amiga `openScreen` emit, the coarse mixed statement) — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`
- [ ] 3.3.2 Update the existing `__cl_owned` placement pins for the intended change, suite by suite, in batches of at most five `*_impl_test.rs` suites recorded in the notes (the four spec suites with `__cl_owned` text are never edited) — the impl suites in 02 §Test pins
- [ ] 3.3.3 Docs: add the coarse-case row, the retained-`cstring` row, and the two existing use-after-free rows (03-05 §Documentation, Phase 3); re-check §2's loop-condition text; correct `site/examples/hello.md` and add the "When temporaries drop" paragraph to `site/language/ownership.md`; run `make site-check`; re-evaluate both known-limitations files — `docs/known-limitations.md`, `site/guide/known-limitations.md`, `site/examples/hello.md`, `site/language/ownership.md`
- [ ] 3.3.4 Phase gate passes

**Deliverables**:
- [ ] ST-26..ST-40, ST-47, and ST-48 green; probes WS2/219, 226, 227, 228, 229, 246, 247, 260 pass under the probe runner (01 acceptance criterion 2)
- [ ] All verification passing

**Verify (gate)**: `make check && make asan && make ubsan && make corpus-amiga && make run-fault-amiga`

---

## Phase 4: Module initializers

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, the initializer impl suites whose pins the intended change moves, `compiler/src/codegen/{program,updates}.rs`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder (`compiler/src/own.rs` and `compiler/src/borrow.rs` are used, not changed) · scope mode: strict
> **Reasoning**: high — compiler-semantics change in a separate emitter walk.

### Step 4.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-41..ST-45 · [03-04](03-04-module-initializers.md) · AR-5

- [ ] 4.1.1 [spec-author] Write ST-41..ST-45 (07 legs) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs`
- [ ] 4.1.2 Red phase: the three runs of 07 §Test Slices; record the failures (ST-44 only under UBSan)

### Step 4.2: Implementation

**Reference**: [03-04 §Proposed Changes](03-04-module-initializers.md#proposed-changes) · AR-5, AR-8, AR-9, AR-10

- [ ] 4.2.1 Add `classify_value` next to `init_operand_is_pure` and apply the shared `pin_positions` rule in `materialize_init_value` to the constructs the walk leaves in one C expression; an operand the walk already emits as its own statement in source order is not pinned — `compiler/src/codegen/program.rs`
- [ ] 4.2.2 Apply the three release categories of 03-04 (retained unchanged; view-carrying but not retained keep the function-end release; every other initializer's owners released after its own store) and render initializer updates through the update fills — `compiler/src/codegen/program.rs`, `compiler/src/codegen/updates.rs`
- [ ] 4.2.3 Green phase: ST-41..ST-45 pass on every leg (all three runs); ST-1..ST-40, ST-46..ST-51, and the AR-21 spec tests pass, `def_zero_critical_spec_test.rs:474-499` included

### Step 4.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals)

- [ ] 4.3.1 Write the initializer impl tests (order, the three release categories, no pin for an operand the walk already emits as its own statement) and update any initializer pin the intended change moves — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`, the initializer impl suites
- [ ] 4.3.2 Known limitations: re-evaluate both files — `docs/known-limitations.md`, `site/guide/known-limitations.md`
- [ ] 4.3.3 Phase gate passes

**Deliverables**:
- [ ] ST-41..ST-45 green
- [ ] All verification passing

**Verify (gate)**: `make check && make asan && make ubsan`

---

## Phase 5: Measurements, docs, final gate

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Expected modification set**: `docs/known-limitations.md`, `site/guide/known-limitations.md`, the site pages of Phase 3 (only if the re-check finds them stale), `plans/00-roadmap.md`, this plan folder · scope mode: strict
> **Reasoning**: medium — measurements, the final docs pass, and the full gate matrix.

### Step 5.1: Measurements

**Reference**: [03-05 §Final gate](03-05-docs-and-gates.md#final-gate-ar-16-ar-17-ar-23) · AR-17, AR-18, AR-23

- [ ] 5.1.1 Run `make bench`, `make bench-base COMMIT=a995cd87`, `make bench-compare` (1% guard; a breach is escalated to the user), and the compile-time comparison of 03-05 §Final gate step 4 (release compilers at `a995cd87` and head, 21 runs each, `compare --limit 10 --metric min_cpu_ns`)
- [ ] 5.1.2 Record the `m68k_debug` size change per benchmark, the `-O0` frames of every program under `examples/` (base `build/perf/base-clc` against head), and the effectful-chain stack threshold of both release compilers, with the methods of 03-05 §Final gate — this plan folder (notes below)

### Step 5.2: Documentation

**Reference**: [03-05 §Documentation](03-05-docs-and-gates.md#documentation-ar-20-ar-25) · AR-20, AR-25

- [ ] 5.2.1 Complete the known-limitations pass (the AR-25 push-leak row; a W10004 row only if 5.1.2 finds a function past the threshold), re-check every doc edit of Phases 2–3 against the final code, re-evaluate the site summary, and run `make site-check` if `site/` changed — `docs/known-limitations.md`, `site/guide/known-limitations.md`

### Step 5.3: Final gate and close-out

**Reference**: [03-05 §Final gate](03-05-docs-and-gates.md#final-gate-ar-16-ar-17-ar-23), [§Close-out](03-05-docs-and-gates.md#close-out) · AR-16

- [ ] 5.3.1 Final gate: `make verify`, `make asan`, `make ubsan`, `make corpus-amiga`, `make toolchain-check TOOLCHAIN=$HOME/.local/share/clorraine/toolchains/rc24`, and the probe runner of 01 acceptance criterion 2 for every listed probe (the bench and compile-time steps passed in 5.1.1)
- [ ] 5.3.2 Close out: roadmap rows (the plan, DEF-583, DEF-584, DEF-602) and the index status; issues #41, #55, #56, #74 are closed only with the user's approval, and the AR-25 push leak and the defects in 02 §Out of scope are listed for filing — `plans/00-roadmap.md`, `plans/evaluation-order-and-temporaries/00-index.md`

**Deliverables**:
- [ ] ST-1..ST-51 green; docs updated; final gate green
- [ ] Measurements recorded

**Verify (gate)**: 5.1.1 and the AR-16 matrix in 5.3.1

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
Phase 5 (measurements, docs, final gate)
```

Within a phase, tasks run in the listed order; 2.2.1 precedes 2.2.2–2.2.7, 3.2.1 precedes 3.2.2–3.2.6.

---

## Success Criteria

**Feature is complete when:**

1. ✅ All phases completed
2. ✅ All verification passing (the AR-16 final gate)
3. ✅ No warnings/errors
4. ✅ No dead code — the do-while condition-release copies are removed where no view-carrying condition needs them, not left unused; the stale "owns its storage only until the statement ends" comment (`own/lower.rs:5178-5180`) is true again
5. ✅ Security hardened — no use-after-free, double free, leak, or undefined behaviour under the sanitizers for any accepted program
6. ✅ Documentation updated (AR-20)
7. ✅ Code reviewed per phase (AGENTS.md dispatch)
8. ✅ Post-completion project re-analysis (handled by the exec-plan skill)

## Notes

_(Phase notes, review records, and the Phase 5 measurements are added here during execution.)_
