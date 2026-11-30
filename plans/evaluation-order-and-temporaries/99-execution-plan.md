# Execution Plan: Evaluation Order and Temporaries

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-11-30 15:40 (complete)
> **Progress**: 49/49 tasks (100%)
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

> **Phase baseline tree**: 3cd85ae0b7a747eb5e8e2ecd8a7bf123b9b0acce (after Phase 1 commit `911f87c1`)
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, `compiler/src/own.rs` (module list and re-exports), `compiler/src/own/{sequencing,lower,call,expr,statements}.rs`, `compiler/src/own/loops.rs` and `compiler/src/own/program.rs` (added at execution: the loop-condition statement flag and the `volatile` global flag), `compiler/src/codegen/function.rs` (`codegen/guards.rs` was planned and needed no change), impl suites whose order pins change, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: xhigh — adversarial ordering rule; a wrong stability verdict silently reorders.

### Step 2.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-8..ST-25, ST-46, ST-49, ST-50, ST-52, ST-53, §Fixtures · [03-02](03-02-evaluation-order.md) · AR-4, AR-6, AR-9, AR-15, AR-27

- [x] 2.1.1 [spec-author] Build the probe stub, the Tok module, and the sequence helpers of 07 §Fixtures and smoke-test the stub on host, both `vamos` profiles, and vbcc; then write ST-8..ST-25, ST-46, ST-49, ST-50, ST-52, and ST-53 (07 legs; the fault cases with the per-leg observable of 07 §Legs) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs` ✅ (completed: 2026-11-29 05:44; delegated to the spec-test-author role, implementation-blind; probe stub `probe_stub.c` linked on every leg (host `cc`, m68k GCC, vbcc), `Probe.Tok` over the stub through an `ffi` block, sequence helpers written per program, a fixture smoke test on every leg, 34 case tests; harness gained multi-source builds, extra C files, and per-leg fault checks; no existing test or expectation changed)
- [x] 2.1.2 Red phase: the three runs of 07 §Test Slices; record the failures (ST-24 is reliably red under ASan; its plain result is undefined, record it) and the already-green cases 07 lists (ST-9 except its first line, ST-11(c), the second half of ST-17, ST-18, ST-21, ST-25) ✅ (completed: 2026-11-29 05:44; plain, ASan, and UBSan agree: the 8 value-update tests, the sanitizer control, the smoke test, and the guards ST-11(c), ST-18, ST-21, ST-25 pass; ST-52(b) also passes today (a postfix argument already updates at its position; kept as a guard against a late or single update); every other new case fails by value or fault on every run leg (ST-8 `2 1`/`321`, ST-9 first line `4`, ST-10, ST-11(a)(b) fault without `say 1`, ST-12 `20 0`, ST-13 `0 7`, ST-14 `90 1`, ST-15, ST-16, ST-17 `111`, ST-19, ST-20 `2 2`, ST-22 `210`, ST-23, ST-24 (garbage plain, heap-use-after-free under ASan), ST-46(a)–(d), ST-49(a)–(d) `10 0`, ST-50 `21`, ST-52(a)(c), ST-53); orchestrator spot check plain: 15 passed, 28 failed)

### Step 2.2: Implementation

**Reference**: [03-02 §Proposed Changes](03-02-evaluation-order.md#proposed-changes) · AR-4, AR-9, AR-14, AR-15, AR-27

- [x] 2.2.1 Add the E/T/S/R classifier as a `FunctionChecker` method (S only for scalar locals and parameters; a type-name call is a cast), the construct write facts, the function's `&`-operand set, and `pin_positions`, with unit tests per class; declare `mod sequencing;` and re-export `OperandClass` and `pin_positions` — `compiler/src/own/sequencing.rs`, `compiler/src/own.rs` ✅ (completed: 2026-11-29 06:48; implemented 2026-11-29 05:48; verified by the green phase in 2.2.8; the `OperandClass`/`pin_positions` re-export from `own.rs` moves to Phase 4, where the initializer walk first uses it — an unused re-export warns; `GlobalInfo` gains `volatile` in `own/program.rs`, added to the phase's set)
- [x] 2.2.2 Apply the rule to calls (callee, receiver, arguments; owned arguments bound at their own position), closure calls, and intrinsic arguments — `compiler/src/own/call.rs`, `compiler/src/own/lower.rs` ✅ (completed: 2026-11-29 06:48; implemented 2026-11-29 05:59; verified by the green phase in 2.2.8; `call_operand_pins` (callable or dot receiver, then arguments, with the callee's modes) feeds the existing per-position pin path; closure-call arguments and intrinsic arguments pin through `operand_pins`)
- [x] 2.2.3 Apply the rule to binary operands, index base and index, and struct and array literal operands — `compiler/src/own/lower.rs` ✅ (completed: 2026-11-29 06:48; implemented 2026-11-29 05:59; verified by the green phase in 2.2.8; binary left operand, index base (location for a fixed array, evaluated once for a call result, copied for a view), struct-literal fields, and array-literal elements and fill)
- [x] 2.2.4 Apply the rule to assignment and compound assignment (location, old-value read, right side) — `compiler/src/own/statements.rs`, `compiler/src/own/expr.rs` ✅ (completed: 2026-11-29 06:48; implemented 2026-11-29 05:59; verified by the green phase in 2.2.8; compound assignment pins the old-value read when the right side could change it (`emit_assigned`, and the raw-dereference compound path); plain targets already pin their location)
- [x] 2.2.5 Use deferred pins in guarded and loop contexts and settle a bare deferred `Materialize` at its own position — `compiler/src/own/lower.rs`, `compiler/src/codegen/guards.rs` ✅ (completed: 2026-11-29 06:48; implemented 2026-11-29 05:59; verified by the green phase in 2.2.8; an eager pin of a bare deferred scalar fill settles at its position; a guarded pin of a pure scalar read is a forced deferred fill (fixes `c && i + i++ == 2`); a loop condition that emits head statements anyway lowers its pins as head statements (runtime AR-32))
- [x] 2.2.6 Evaluate an assignment's right side before releasing the old value, in the ownership record and the emitter (AR-4) — `compiler/src/codegen/function.rs`, `compiler/src/own/statements.rs` ✅ (completed: 2026-11-29 06:48; implemented 2026-11-29 06:12; verified by the green phase in 2.2.8; `emit_assign` releases first only for a stable value (a constant, or a bare move or copy of a place or temporary that cannot point into storage); every other owning store evaluates into a `__cl_new` scratch local, releases the old value, then stores; the `__cl_save` path is unchanged; the ownership pass records no old-value release before the right side, so it needed no change)
- [x] 2.2.7 Lower `assert` so the condition is pinned before the message, and make the emitter evaluate the message on every path (its guards, the discarded value, the release of an owned `String`) before it tests the condition (AR-27) — `compiler/src/own/lower.rs`, `compiler/src/codegen/function.rs` ✅ (completed: 2026-11-29 06:48; implemented 2026-11-29 06:12; verified by the green phase in 2.2.8; the condition is pinned when the message could observe or change it, the message runs through the discarded-expression lowering (guards, effects, release of an owned result) on every path, and the `assert` statement then tests the condition — the emitter's rendering is unchanged (mechanical: the same behaviour without a new emitter path))
- [x] 2.2.8 Green phase: ST-8..ST-25, ST-46, ST-49, ST-50, ST-52, and ST-53 pass on every leg (all three runs); ST-1..ST-7, ST-51, and the AR-21 spec tests pass ✅ (completed: 2026-11-29 06:48; the spec suite passes 43/43 plain, under `RDC_ASAN=1`, and under `RDC_UBSAN=1`, every leg; a full `cargo test --workspace --no-fail-fast` shows every spec suite and the library unit tests passing (including `codegen_run_spec_test`'s old-value release order, `conditional_projection_residue_spec_test`, `nested_fill_compaction_spec_test`, `slice_temporary_integrity_spec_test`, and the classifier unit tests); the failures left are 53 impl-test pins in 14 suites, task 2.3.2)

### Step 2.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals) · AR-17, AR-21

- [x] 2.3.1 Write the order impl tests (classifier per class and construct row, the benchmark hot-loop bodies gain no pin or temporary, emitted order for the GCC-luck shapes including the callee before its arguments and the dot receiver, volatile reads, intrinsic arguments, deferred-fill settling, a direct read before an update inside a guarded or loop operand, no `__cl_save` for `b = Box<String> { value: b.value };`, determinism) — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs` ✅ (completed: 2026-11-29 06:54; seven cases in `evaluation_order_and_temporaries_impl_test.rs` over one program with a function per shape: call arguments per class (effects, stable scalar, global, member, cast, nested call, trapping index checked and read before the later call, reads only), binary, struct compound literal, dot receiver, callee value, volatile global, settled divisor, `assert` order and message release, guarded direct read before an update, the owned-assignment order with and without a reachable old value and no `__cl_save` for the field move, the sieve and local-table hot loops (only the existing `__cl_tmp0 = j;`), determinism; the suite passes 19/19)
- [x] 2.3.2 Update the existing impl pins that the intended order change moves, suite by suite, with the reason in each changed assertion's comment, in batches of at most five suites recorded in the notes — the impl suites under `compiler/tests/` ✅ (completed: 2026-11-29 07:44; batch 1 (delegated executor, all 14 failing suites: `borrow_generic_integrity`, `call_value_integrity`, `callable_release_integrity`, `checker_conformance`, `conditional_projection_integrity`, `conditional_projection_residue`, `def_backlog_closeout`, `def_backlog_completion`, `def_conditional_value_integrity`, `generated_c_robustness`, `runtime_value_integrity`, `slice_temporary_integrity`, `template_placeholder_residuals`, `template_placeholder_residuals_ii`): 45 pins updated with a reason comment, 7 cleared by the narrowed temporary-destination rule; the executor flagged one real regression (a fixed-array literal of struct literals ran element 1's first field before element 0's second, `1324`), fixed by the leaf rule of runtime AR-34; batch 2 (orchestrator): the two pins the AR-34 fixes moved (`conditional_projection_residue` element store through a pointer now saves first; `slice_temporary_integrity` sti-impl17 renumbered); `cargo test --workspace --no-fail-fast` exit 0, 167 binaries)
- [x] 2.3.3 Known limitations: remove the reassignment row (AR-4); re-evaluate both files — `docs/known-limitations.md`, `site/guide/known-limitations.md` ✅ (completed: 2026-11-29 06:55; `docs/known-limitations.md` §8: the reassignment row removed; one row added for an owned-field struct literal in declaration order inside a short-circuit right side or a `?:` arm, still one C compound literal (GCC evaluates it left to right; pinning owned fields there would need an adopting deferred fill); §2 unaffected; the site summary lists neither row and is unchanged)
- [x] 2.3.4 Phase gate passes ✅ (completed: 2026-11-29 09:51; on the final tree after the review fixes: `make check` exit 0 (167 suites, fuzz smoke 28/0), `make asan` exit 0 (39 suites), `make ubsan` exit 0 (13 suites), `make corpus-amiga` exit 0 (all portable programs match on hosted-amiga); the plan spec suite passes 57/57, the impl suite 24/24)

**Deliverables**:
- [x] ST-8..ST-25, ST-46, ST-49, ST-50, and ST-52..ST-67 green (ST-54..ST-67 added by the phase review and its re-review, runtime AR-35); probes WS1/021 and 066 pass under the probe runner (01 acceptance criterion 2)
- [x] All verification passing

**Verify (gate)**: `make check && make asan && make ubsan && make corpus-amiga`

**Review (2026-11-29)**: correctness reviewer (general agent with the brief), memory-safety
auditor, emission-integrity auditor, and semantics reviewer (general agent with the brief), in
parallel, on `build/tmp/eot/review/phase2.diff` (reviewed tree `e6495eb5`). Findings (ledger
`05-findings.md`): 🔴 MS-001/RV2-001, a guarded order pin copied a lent owned element into an
owning temporary (double free); 🟠 MS-002 (struct-literal store use-after-free), RV2-002..RV2-005,
SR2-001..SR2-006, EI2-001 (element-store bounds check after right-side effects); 🟡 RV2-006..008.
Auto-design rulings (runtime AR-35 and the AR-33 amendment): all fixed except SR2-005 (a guarded
struct literal with a fixed-array field; pre-existing, base same), which is a widened
`docs/known-limitations.md` §8 row, surfaced to the owner; ST-54..ST-61 added. Re-review (once, on
`build/tmp/eot/review/phase2-fix.diff`, tree `e3134512`, all four reviewers): every first-round
🔴/🟠 resolved with evidence, with residuals of the same findings — MS2-R1/RV2-009 (a parameter or
captured destination aliasing a lent argument, reopened by the AR-33 narrowing), RV2-010 (callee and
receiver pins missing from the may-emit-statements predicate), SR2-R1 (overlay path from a module
`const raw` base), SR2-R2 (a view-reading reopen of an opaque handle evaluated first), EI2-R1 (the
raw-dereference element store), and the indexed-literal order (MS2-IDX, a Phase 2 regression) —
each fixed by a delegated ruling (AR-35 (11)–(18)) with ST-62..ST-67 and impl case
`reviewconstoverlay`, no further re-review (policy); the re-review's 🟡 items are fixed, accepted
(EI2-R2), or documented. Pre-existing defects the reviewers found are in 02 §Out of scope. Test
integrity: every new spec reproduction fails on the state it guards (reviewed or re-reviewed head),
the five reverted impl suites are byte-identical to `911f87c1`, and no existing spec test changed.
`cargo test --workspace` exit 0 on the final tree; the gate result is recorded on task 2.3.4.

---

## Phase 3: Statement-end release

> **Phase baseline tree**: d3938b5ecd45d2516275d66774f57fe8b736323d (after Phase 2 commit `5ba8b5aa`)
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, `compiler/src/ir.rs`, `compiler/src/borrow.rs`, `compiler/src/own.rs`, `compiler/src/own/{statement_owners,statements,loops,lower,call,liveness,instance_check,flow,tests}.rs`, `compiler/src/codegen/{function,cleanup,guards}.rs`, impl suites whose `__cl_owned` placement pins change, `docs/known-limitations.md`, `site/guide/known-limitations.md`, `site/examples/hello.md`, `site/language/ownership.md`, this plan folder · scope mode: strict
> **Reasoning**: xhigh — memory-safety critical: an early release behind an unseen view is a silent use-after-free.

### Step 3.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-26..ST-40, ST-47, ST-48 · [03-03](03-03-statement-temporaries.md) · AR-3, AR-8, AR-11, AR-12, AR-24, AR-28

- [x] 3.1.1 [spec-author] Write ST-26..ST-40, ST-47, and ST-48 (07 legs; ST-38 and ST-47 compile-only; ST-31 on host and hosted-amiga) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs` ✅ (completed: 2026-11-29 10:40; delegated to the spec-test-author role, implementation-blind; 17 tests (ST-37 13 parts, ST-38 3 parts, ST-48 6 parts); helpers `assert_build_on_legs` (ST-31 runs host legs and hosted-amiga, vbcc build kept), `assert_tok_program`, `assert_no_failed_parts`, and the compile-only `assert_rejected` (host, hosted-amiga, hosted-amiga-13: exactly one error with the named code, no C written, no `__cl_` in any diagnostic); the probe programs' unused `show` import dropped; no existing test changed)
- [x] 3.1.2 Red phase: the three runs of 07 §Test Slices; record the failures and the already-green regression guards (ST-36, all of ST-37, ST-40, ST-48(c)–(e)) ✅ (completed: 2026-11-29 10:40; plain, ASan, and UBSan agree: 60 passed, 14 failed; green as 07 lists: ST-36, ST-37(a)–(m), ST-40, ST-48(c)–(e); red: ST-26..ST-35 and ST-39 (releases at scope end, e.g. ST-26 `7,next,end,drop 7`), ST-31 `read 0` on every run leg, ST-38(a)–(c) accepted, ST-47 `E10035` naming `__cl_owned0`, ST-48(a)(b) host segfault / ASan SEGV / UBSan null load, m68k `use 0`, ST-48(f) host only; logs `build/tmp/eot/p3-red-{plain,asan,ubsan}.log`)

### Step 3.2: Implementation

**Reference**: [03-03 §Proposed Changes](03-03-statement-temporaries.md#proposed-changes) · AR-3, AR-8, AR-11, AR-12, AR-13, AR-19, AR-24, AR-28

- [x] 3.2.1 Let release entries, early-edge copies, and `Return.releases` name a generated owner's place, updating every `Release.temp` consumer of 03-03 §Integration Points; render them null-safely — `compiler/src/ir.rs`, `compiler/src/own.rs`, `compiler/src/own/loops.rs`, `compiler/src/own/tests.rs`, `compiler/src/codegen/function.rs`, `compiler/src/codegen/cleanup.rs` ✅ (completed: 2026-11-29 11:45; implemented 2026-11-29 11:45; verified by the green phase in 3.2.7; delegated executor; `ReleaseTarget { Temp, Owner(Place) }` with `Release::place()`, deduplicated by target; the checker's pending list holds `PendingRelease { release, owner }` so the release event names `Binding(id)` or `Temp(t)`; codegen drops and zeroes `release.place()`; an owner release counts as a read for `unread_locals`)
- [x] 3.2.2 Add the shared lend-capable predicate, the owner floor, the view-carrying classification (clauses (i)–(iv)), and the drain (owner leaves its scope's cleanup order, release event recorded, owners declared in every pass), wired into `check_stmt` — `compiler/src/borrow.rs`, `compiler/src/own/statement_owners.rs`, `compiler/src/own/statements.rs`, `compiler/src/own/lower.rs` ✅ (completed: 2026-11-29 11:45; implemented 2026-11-29 11:45; verified by the green phase in 3.2.7; delegated executor; `is_lend_capable` beside `is_lend_candidate` with unit tests; owners logged with their position among the pending temporaries and drained in reverse creation order, interleaved with temporaries; view-carrying test over the AST, the callee's declared modes, and the dot receiver; delegated reading (AR-36): any `raw` argument, a `borrow`-capture lambda, an unknown mode or type, and a lend-capable element type count as view-carrying; owners are not declared in speculative passes yet (doing so double-reports E10030 in three immutable tests; moved to 3.2.5))
- [x] 3.2.3 Drain non-view-carrying conditions, scrutinees, and `for` steps after each evaluation, storing the value first only when something drains (AR-3, AR-8); remove the do-while condition-release copies (`append_condition_releases`) unless a view-carrying condition still needs them; codegen's derived re-fill releases stay (AR-19) — `compiler/src/own/statements.rs`, `compiler/src/own/loops.rs` ✅ (completed: 2026-11-29 11:45; implemented 2026-11-29 11:45; verified by the green phase in 3.2.7; delegated executor; `drain_condition` for `if`, `else if`, `switch`, `while`, `do`, and the `for` condition and steps: the value is stored first only when something drains; `append_condition_releases` is a no-op unless the condition is view-carrying; a loop whose condition drains takes the flat `goto` form (AR-36))
- [x] 3.2.4 Drain `for` init clauses, `return` before the ladder, and each `defer`-body statement; make the element-loop iterable's temporary and owners releases of the loop's own scope, so `break`, `return`, and the normal exit release them and `continue` does not, except that a view-carrying iterable's owners keep today's placement (AR-11, AR-12) — `compiler/src/own/loops.rs`, `compiler/src/own/flow.rs`, `compiler/src/own.rs`, `compiler/src/own/statements.rs`, `compiler/src/codegen/cleanup.rs` ✅ (completed: 2026-11-29 11:45; implemented 2026-11-29 11:45; verified by the green phase in 3.2.7; delegated executor; `for` init clauses drain (a `let` init by the `let` rule); `return` hands its owners to `Return.releases`, before the defers and locals; each `defer`-body statement drains; the element-loop iterable's temporaries and non-view-carrying owners are `Scope.releases` of the loop scope, emitted as its `Drop`, with a `ScopeEnd` on the normal exit (fixes the ST-48(a), (b), (f) segfaults))
- [x] 3.2.5 Locate why a nested owner behind a loop-carried view loses its loan, then record it so `E10030` reports as for the single-level form (AR-24) — `compiler/src/own/lower.rs`, `compiler/src/own/liveness.rs` ✅ (completed: 2026-11-29 12:55; implemented 2026-11-29 12:48; delegated executor; root cause: the loop's speculative passes and its real pass gave the scoped owner different binding ids (`materialize_owned_argument` and four arm/root fills returned early under `speculative_lowering`), so the exit state carried a loan the real pass never created and `escapes_owner` could not see it; any earlier owner in the loop body drifted the ids the same way; fix: owners are declared in every pass (`own/lower.rs`), and the explicit loop-owner escape check records the owners it reported (`reported_escape_owners`) so liveness does not report `E10030` twice (AR-36 (6)); 13 newly rejected shapes, each a heap use-after-free on the base compiler; no emitted-C or diagnostic change over 201 corpus programs)
- [x] 3.2.6 Make the local-owner judgment name the user local a returned view derives through instead of a generated owner (AR-28) — `compiler/src/own/statements.rs`, `compiler/src/own/instance_check.rs` ✅ (completed: 2026-11-29 12:55; implemented 2026-11-29 12:48; delegated executor; `reported_local_owner` (`own/place.rs`) names the user view root whose loans or provenance reach a generated owner; used by the declaration `E10035` and the generic-instance `view_return_local_owner` (`own/statements.rs`); `instance_check.rs` unchanged; ST-47 reports `'ys'`, other positions and forms unchanged)
- [x] 3.2.7 Green phase: ST-26..ST-40, ST-47, and ST-48 pass on every leg (all three runs); ST-1..ST-25, ST-46, ST-49..ST-67, and the AR-21 spec tests pass ✅ (completed: 2026-11-29 12:55; plain 74/74, `RDC_ASAN=1` 74/74, `RDC_UBSAN=1` 74/74 (logs `build/tmp/eot/g-*.log`, 12:25–12:47); one first ASan run failed a vbcc leg of ST-48 with `vc: No config file!` (toolchain configuration, not a sanitizer report), passed alone and on a full rerun; `cargo test --workspace --no-fail-fast`: every `*_spec_test.rs` suite passes, 33 impl failures in 8 suites, the intended placement change (3.3.2))

### Step 3.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals) · AR-8, AR-21

- [x] 3.3.1 Write the drain impl tests (one release per owner per path, no ladder rung for a drained owner, the loop-scope iterable releases, speculative-pass identity, each AR-8 clause and type-test leaf including the hosted-amiga `openScreen` emit, the coarse mixed statement) — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs` ✅ (completed: 2026-11-29 13:10; seven tests over `DRAIN_SOURCE` (host) and `SCREEN_SOURCE` (hosted-amiga): one release per owner per path with no exit rung and one owner name across the loop's passes (`drainpaths`); the element-loop iterable released on `break` and the normal exit, not on `continue` (`drainiterable`); the `return` and `defer`-body drains (`drainreturn`); a stored view, a writable lend, a `take` in a condition, and the coarse mixed statement keep their owners on the ladder (`drainviews`); `i32[4]` and a struct of scalars drain (`drainscalars`); the `openScreen` title owner released after the screen closes (`drainscreen`); determinism; plan impl suite 31/31; the drain assertions fail on the Phase 2 compiler, the placement-kept ones pass there by design; observed: a `return` drain inside an `if` leaves a no-op release of the never-set owner on the other exit path)
- [x] 3.3.2 Update the existing `__cl_owned` placement pins for the intended change, suite by suite, in batches of at most five `*_impl_test.rs` suites recorded in the notes (the four spec suites with `__cl_owned` text are never edited) — the impl suites in 02 §Test pins ✅ (completed: 2026-11-29 14:40; delegated pin updater; batch 1 (5 suites, 9 tests): `call_value_integrity` 3, `callable_release_integrity` 1, `def_backlog_closeout` 2, `def_backlog_completion` 2, `residual_defect_completion` 1; batch 2 (3 suites, 24 tests): `residual_defect_hardening` 4, `runtime_value_integrity` 2, `conditional_projection_residue` 18; categories: a condition stored, released, then branched on; a draining loop in the flat form; a condition temporary released after each evaluation; `return` releasing before the ladder (`__cl_return_N`); every program compiled with both compilers and run under ASan, UBSan, and LeakSanitizer with identical output; one assertion removed without a counterpart (the newest-first order at a nested early return, which no longer releases anything); two tests stopped on a host GCC 15 `-Werror=sequence-point` regression in a flat loop condition, fixed in codegen (AR-37 (6)) and passing with their original assertions; `loopcondwalk` re-pinned for the restored split; the four spec suites with `__cl_owned` text untouched)
- [x] 3.3.3 Docs: add the coarse-case row, the retained-`cstring` row, and the two existing use-after-free rows (03-05 §Documentation, Phase 3); re-check §2's loop-condition text; correct `site/examples/hello.md` and add the "When temporaries drop" paragraph to `site/language/ownership.md`; run `make site-check`; re-evaluate both known-limitations files — `docs/known-limitations.md`, `site/guide/known-limitations.md`, `site/examples/hello.md`, `site/language/ownership.md` ✅ (completed: 2026-11-29 13:10; `docs/known-limitations.md` §8: five rows (the coarse case; the retained-`cstring` title or port name; the `defer`-store and `borrow`-capture use-after-frees; a view-carrying loop condition that frees the previous iteration's owner), each reproduced on head and the Phase 2 compiler; §2: a draining loop condition is emitted as a flat loop, so the GCC 15 split does not apply; `site/guide/known-limitations.md`: the retained-`cstring` bullet; `site/examples/hello.md`: regenerated excerpt and the statement-end release text; `site/language/ownership.md`: "When temporaries drop"; `make site-check` exit 0; the executor's C-style `for` init leak did not reproduce and is not documented)
- [x] 3.3.4 Phase gate passes ✅ (completed: 2026-11-29 15:53; on the final tree: `make check` exit 0 (167 suites, fuzz smoke 28/0), `make asan` exit 0 (39 suites), `make ubsan` exit 0 (13 suites); `make corpus-amiga` exit 0 (every portable program matches on hosted-amiga) and `make run-fault-amiga` exit 0 (16 on hosted-amiga, 15 on hosted-amiga-13) on the same compiler source; an earlier run failed `check` and `ubsan` only on the vbcc `No config file!` flake, whose cause is now fixed in the suite's vbcc leg)

**Deliverables**:
- [x] ST-26..ST-40, ST-47, ST-48, and ST-68..ST-75 green (ST-68..ST-75 added by the phase review and its re-review, runtime AR-37); probes WS2/219, 226, 227, 228, 229, 246, 247, 260 pass under the probe runner (01 acceptance criterion 2)
- [x] All verification passing

**Verify (gate)**: `make check && make asan && make ubsan && make corpus-amiga && make run-fault-amiga`

**Review (2026-11-29)**: correctness reviewer (general agent with the brief), memory-safety
auditor, emission-integrity auditor, and semantics reviewer (general agent with the brief), in
parallel, on `build/tmp/eot/review/phase3.diff` (reviewed tree `faed5d2f`). Findings (ledger
`05-findings.md`): 🔴 MS3-F1 (a call through a callable type parameter drained an owner a
`[borrow]` closure kept), SR3-001 (a `raw` pointer inside a struct or array argument), EI3-001 (a
draining inner loop in the flat form hung or failed to compile inside a structured loop); 🟠
MS3-F2/RV3-001 (same root as SR3-001), EI3-002 and the pin update's GCC 15 / m68k GCC 16.2
`-Werror=sequence-point` regression; 🟡 MS3-F3, RV3-002..RV3-005, SR3-002, EI3-003..EI3-005.
Auto-design rulings (runtime AR-36, AR-37 (1)–(6), (8), (9)) fixed them; ST-68..ST-71 and impl cases
`drift` and `flatsplit` added. Re-review (once per reviewer; memory, semantics, and correctness on
`phase3-fix.diff`, tree `72ce294c`; emission on `phase3-fixall.diff`, tree `d56a85cc`): every
first-round 🔴/🟠 resolved with evidence; residuals — RV3-007 (the nested-loop hang, seen by
correctness), RV3-006 (a pointer into a view's bytes stored through a pointer to a struct), SR3-R1
and MS3-R1 (unsafe reaches no call site shows: a pointer another function made) — fixed by the
user's ruling for the whole-program rule (AR-37 (7)) and by AR-37 (3), (8), with ST-72..ST-75, no
further re-review (policy); the re-review's 🟡 items are fixed. Pre-existing defects the reviewers
found are in 02 §Out of scope and, where users can hit them, `docs/known-limitations.md` §8. Test
integrity: every new spec reproduction fails on the reviewed head and passes on head (the
reviewers ran each on both); the 33 pin updates were read hunk by hunk by the correctness re-review
and none is weakened; no existing spec test changed. The plan suite's vbcc leg now names the image's
`vc.config` (`vc`'s own `+aos68k` lookup misses it at random: 16/400 runs, 0/400 named).

---

## Phase 4: Module initializers

> **Phase baseline tree**: `88d7544b7cd3d130752b358f0acd37a15d46dc5e` (2026-11-29 15:55, after `710dcbdf`)
> **Expected modification set**: `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`, the initializer impl suites whose pins the intended change moves, `compiler/src/codegen/{program,updates}.rs`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder (`compiler/src/own.rs` and `compiler/src/borrow.rs` are used, not changed) _(at execution: `compiler/src/own.rs` (the re-export and the ownership output's whole-program flag), `compiler/src/codegen.rs` (`init_fill_rows`), `compiler/src/own/program.rs` and `compiler/src/own/call.rs` (review fixes AR-38 (14), (17)) also changed)_ · scope mode: strict
> **Reasoning**: high — compiler-semantics change in a separate emitter walk.

### Step 4.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-41..ST-45 · [03-04](03-04-module-initializers.md) · AR-5

- [x] 4.1.1 [spec-author] Write ST-41..ST-45 (07 legs) — `compiler/tests/evaluation_order_and_temporaries_spec_test.rs` ✅ (completed: 2026-11-29 16:45; delegated to the spec-test-author role, implementation-blind; five tests in a new "Module initializers" section (`sequence_program` with the `Counter`, `Next`, `Three`, `Say` helpers; ST-43 through `assert_tok_program`; ST-44 through the plain wrap path, whose UBSan leg fails on any report); readings: initializers within a module run in source order (spec/10 §6 orders whole modules only; 03-04 states source order), `counter` is the helper global declared before the initializers)
- [x] 4.1.2 Red phase: the three runs of 07 §Test Slices; record the failures (ST-44 only under UBSan) ✅ (completed: 2026-11-29 16:45; plain 83/4, ASan 83/4, UBSan 82/5; red: ST-41 `210` (arguments right to left), ST-42 `110`, ST-43 `say 9, drop 1, main 1 9` (released at the end of the init function), ST-45 `210`, on every running leg; ST-44 green plain and ASan, red only under UBSan (`signed integer overflow: 2147483647 + 1`), as 07 states; every existing test green)

### Step 4.2: Implementation

**Reference**: [03-04 §Proposed Changes](03-04-module-initializers.md#proposed-changes) · AR-5, AR-8, AR-9, AR-10

- [x] 4.2.1 Add `classify_value` next to `init_operand_is_pure` and apply the shared `pin_positions` rule in `materialize_init_value` to the constructs the walk leaves in one C expression; an operand the walk already emits as its own statement in source order is not pinned — `compiler/src/codegen/program.rs` ✅ (completed: 2026-11-29 18:20; implemented 2026-11-29; delegated executor; `own.rs` re-exports `OperandClass` and `pin_positions`; `codegen/program.rs`: `classify_value` (an emitter method: volatile globals and overlay fields are effects; a field or constant of an init local is stable) next to `init_operand_is_pure`, `init_operand_classes`, `pin_init_operand`; `materialize_init_value` pins the callee and arguments, closure calls, intrinsic arguments, an index base, a non-short-circuit binary's left side, and a struct literal kept as one compound literal; guarded contexts take the walk's existing guarded form; a fixed-array literal takes `materialize_init_fixed_literal`, which pins earlier non-stable elements before a later element the fill binds first (issue #104; new `Emitter` field `init_fill_rows`); AR-38)
- [x] 4.2.2 Apply the three release categories of 03-04 (retained unchanged; view-carrying but not retained keep the function-end release; every other initializer's owners released after its own store) and render initializer updates through the update fills — `compiler/src/codegen/program.rs`, `compiler/src/codegen/updates.rs` ✅ (completed: 2026-11-29 18:20; implemented 2026-11-29; delegated executor; `emit_init_functions` releases each initializer's owners newest first after its store unless `init_keeps_owners` (retained globals unchanged; a lend-capable global, in practice a `raw` pointer or an aggregate holding one, keeps the end-of-function release); `store_init_update` renders updates through `integer_update` / `update_fill_statements` (`updates.rs` unchanged))
- [x] 4.2.3 Green phase: ST-41..ST-45 pass on every leg (all three runs); ST-1..ST-40, ST-46..ST-75, and the AR-21 spec tests pass, `def_zero_critical_spec_test.rs:474-499` included ✅ (completed: 2026-11-29 18:20; plan spec suite 90/90 on plain, `RDC_ASAN=1`, and `RDC_UBSAN=1` (ST-41..ST-45 and ST-76..ST-78 added for #104); `cargo test --workspace --no-fail-fast` exit 0 (167 groups); `def_zero_critical_spec_test` 21/21 unchanged; `module_initializer_integrity_spec_test` 66/66, `constant_array_*` suites pass, also under ASan (and UBSan for the spec suites))

### Step 4.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals)

- [x] 4.3.1 Write the initializer impl tests (order, the three release categories, no pin for an operand the walk already emits as its own statement) and update any initializer pin the intended change moves — `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`, the initializer impl suites ✅ (completed: 2026-11-29 18:20; initializer impl cases in the plan impl suite (40/40): operand order, release after the store, the kept-owners category, the update fill, the element-order fill (fail on the Phase 3 compiler), the element-by-element no-pin guard and determinism (pass there by design); one moved pin, `module_initializer_integrity_impl_test::should_bind_a_lambda_valued_global_to_the_lifted_identity` (the callable global is read at its own position before an effectful argument))
- [x] 4.3.2 Known limitations: re-evaluate both files — `docs/known-limitations.md`, `site/guide/known-limitations.md` ✅ (completed: 2026-11-29 18:20; `docs/known-limitations.md` §8: the coarse row gains the module-level `raw`-holding `let`; new rows for a module `raw` pointer into its own initializer's temporary (pre-existing use-after-free, reproduced on the Phase 3 compiler), #106 (a fixed-array literal argument in an initializer is invalid C), and #108 (a view initializer reading one field of a fresh struct leaks the other fields); lifted: #104 and the fill and nested-row orders; `site/guide/known-limitations.md` unchanged (no row changes what a user must do there))
- [x] 4.3.3 Phase gate passes ✅ (completed: 2026-11-30 09:30; on the final tree: `make check` exit 0 (167 suites; fuzz smoke cases=28 host=28 sanitizer=16 target=16 failures=0), `make asan` exit 0 (39 suites), `make ubsan` exit 0 (13 suites); two earlier runs failed only on executor edits in progress and were discarded)

**Deliverables**:
- [x] ST-41..ST-45 and ST-76..ST-89 green (ST-76..ST-89 added during the phase, its review, and its re-review, runtime AR-38)
- [x] All verification passing

**Verify (gate)**: `make check && make asan && make ubsan`

**Review (2026-11-29/30)**: correctness reviewer (general agent with the brief), memory-safety
auditor, emission-integrity auditor, and semantics reviewer (general agent with the brief), in
parallel, on `build/tmp/eot/review/phase4.diff` (reviewed tree `fe81795c`). Findings (ledger
`05-findings.md`): 🔴 RV4-001/SR4-001 (an initializer released a temporary a `raw` pointer in a
view-laundering program still reached); 🟠 SR4-003 (an update through a dereferenced call ran the
call twice), EI4-F1 (`false` on freestanding), and the order gaps RV4-P1..P3 / EI4-F2..F4 /
SR4-002 and EI4-P1 (function-body `slice` arguments) that the Phase 3 compiler shares; 🟡
RV4-002/SR4-004, RV4-003, EI4-P2, SR4-PE2. The memory-safety audit was clean. Auto-design rulings
(runtime AR-38 (9)–(18)) fixed them all; ST-79..ST-87 added. Re-review (once per reviewer, on
`phase4-fix.diff`, tree `f7c38629`): every first-round 🔴/🟠 resolved with evidence; residuals — a
double free when a pinned owning literal then moved (MS4-R1, 🔴) and a pre-existing silent
omission of a `?:`-arm field-by-field literal's checks (RV4-R1, 🟠, issue #116) — fixed by AR-38
(19), (20) with ST-88, ST-89, no further re-review (policy). Pre-existing defects the reviews
found are filed (#106, #108–#117, comments on #106, #108, #110) and documented in
`docs/known-limitations.md` §8. Test integrity: every new spec case fails on the state it guards
(reviewed head or base) and passes on head; the moved pins keep their run checks; no existing spec
test changed; `def_zero_critical_spec_test.rs:474-499` unchanged and green.

---

## Phase 5: Measurements, docs, final gate

> **Phase baseline tree**: `ace6ba05e5b92a88d414966276435db58c66139f` (2026-11-30, after `cc923ac5`)
> **Expected modification set**: `docs/known-limitations.md`, `site/guide/known-limitations.md`, the site pages of Phase 3 (only if the re-check finds them stale), `plans/00-roadmap.md`, this plan folder · scope mode: strict
> **Reasoning**: medium — measurements, the final docs pass, and the full gate matrix.

### Step 5.1: Measurements

**Reference**: [03-05 §Final gate](03-05-docs-and-gates.md#final-gate-ar-16-ar-17-ar-23) · AR-17, AR-18, AR-23

- [x] 5.1.1 Run `make bench`, `make bench-base COMMIT=a995cd87`, `make bench-compare` (1% guard; a breach is escalated to the user), and the compile-time comparison of 03-05 §Final gate step 4 (release compilers at `a995cd87` and head, 21 runs each, `compare --limit 10 --metric min_cpu_ns`) ✅ (completed: 2026-11-30 11:10; `make bench` exit 0; `make bench-base COMMIT=a995cd87` exit 0; `make bench-compare` exit 0 (1% guard passed: generated C +0.1% at most, m68k instruction counts identical, outputs identical); compile time (release compilers, 21 runs each, `compare --limit 10 --metric min_cpu_ns`) breached the limit reproducibly on two synthetic inputs — `generated/mixed-4000` +12.8% / +12.2% (515 → 578 ms) and `generated/calls-4000` +10.7% / +11.0% — over two runs in opposite order; `generated/statements-4000` +9.2%, `functions-*` +4–7%, `corpus` +2.1% / −0.6%, real programs within noise (±15–23% swings in both directions on 3–50 ms inputs); **accepted by the user (2026-11-30)**, follow-up issue #118 (cross-linked with #53, #82))
- [x] 5.1.2 Record the `m68k_debug` size change per benchmark, the `-O0` frames of every program under `examples/` (base `build/perf/base-clc` against head), and the effectful-chain stack threshold of both release compilers, with the methods of 03-05 §Final gate — this plan folder (notes below) ✅ (completed: 2026-11-30 11:10; **Size (AR-17):** `m68k_debug` text per benchmark: container +36 B (+0.03%), moves +16, strings +16, local-table, lookup, matrix, sieve −12, text-scan −8; `m68k_release` text identical for all eight; instruction counts identical. **Frames (AR-18):** 100 example units on `hosted-amiga` and `hosted-amiga-13` (24 per side skipped identically: 2.0+ programs on 1.3 and the compile-fail sample) — no function's `-O0` frame grows by more than 64 bytes; per-unit totals −4 to +100 bytes, +712 bytes over all units; the only `W10004` is `graphics/cube` `drawScene` (1445 bytes) on both compilers. **Stack threshold (AR-23):** the largest `next() + … + next()` chain each release compiler compiles at `ulimit -s` 8192: `a995cd87` 1170 terms, head 1220)

### Step 5.2: Documentation

**Reference**: [03-05 §Documentation](03-05-docs-and-gates.md#documentation-ar-20-ar-25) · AR-20, AR-25

- [x] 5.2.1 Complete the known-limitations pass (the AR-25 push-leak row; a W10004 row only if 5.1.2 finds a function past the threshold), re-check every doc edit of Phases 2–3 against the final code, re-evaluate the site summary, and run `make site-check` if `site/` changed — `docs/known-limitations.md`, `site/guide/known-limitations.md` ✅ (completed: 2026-11-30 11:30; `docs/known-limitations.md` §8: the AR-25 push-leak row (issue #119, still reproduced on the final compiler: 11 bytes); no W10004 row (5.1.2 found no new report); every Phase 2–4 row re-checked against the final code (each phase's reviewers confirmed them, and Phase 4 touched only the rows it updated); §2 accurate; `site/guide/known-limitations.md` re-evaluated, unchanged; `site/examples/hello.md`'s excerpt still matches the emitted `main`; no `site/` change in Phase 5, so no `make site-check`)

### Step 5.3: Final gate and close-out

**Reference**: [03-05 §Final gate](03-05-docs-and-gates.md#final-gate-ar-16-ar-17-ar-23), [§Close-out](03-05-docs-and-gates.md#close-out) · AR-16

- [x] 5.3.1 Final gate: `make verify`, `make asan`, `make ubsan`, `make corpus-amiga`, `make toolchain-check TOOLCHAIN=$HOME/.local/share/clorraine/toolchains/rc24`, and the probe runner of 01 acceptance criterion 2 for every listed probe (the bench and compile-time steps passed in 5.1.1) ✅ (completed: 2026-11-30 15:40; on `cc923ac5` plus the Phase 5 docs: `make verify` exit 0 (`make check` 180 groups, fuzz smoke 28/0, bench-shape, every FS-UAE leg, differential, corpus-fs-uae, run-fault-amiga 16 + 15), `make asan` exit 0 (39 suites), `make ubsan` exit 0 (13 suites), `make corpus-amiga` exit 0, `make toolchain-check TOOLCHAIN=$HOME/.local/share/clorraine/toolchains/rc24` exit 0; acceptance criterion 2: all eleven probes pass under their runner with `--sanitize` (WS1 16/16, WS2 34/34, WS3 8/8 lines); bench and compile time per 5.1.1)
- [x] 5.3.2 Close out: roadmap rows (the plan, DEF-583, DEF-584, DEF-602) and the index status; issues #41, #55, #56, #74 are closed only with the user's approval, and the AR-25 push leak and the defects in 02 §Out of scope that still reproduce on the final compiler are filed as GitHub issues (standing permission, AGENTS.md; search first, one issue per defect, with a reproduction), each issue number recorded in 02 — `plans/00-roadmap.md`, `plans/evaluation-order-and-temporaries/00-index.md` ✅ (completed: 2026-11-30 15:40; roadmap rows (PLAN-51, DEF-583, DEF-584, DEF-602) and the index status set to Done; with the user's approval (2026-11-30) issues #41, #55, #56, and #74 closed with comments naming the four phase commits and the residual issues; the AR-25 push leak and every 02 §Out of scope defect that still reproduces are filed (#119, #120–#138, #139, #140; comment on #115; four entries fixed by the plan; the vbcc optimizer crash not reproduced, not filed), each number recorded in 02 and in its `docs/known-limitations.md` row)

**Deliverables**:
- [x] ST-1..ST-89 green; docs updated; final gate green
- [x] Measurements recorded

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
