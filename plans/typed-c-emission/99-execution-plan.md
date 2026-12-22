# Execution Plan: Typed C emission and `clc-ir` (G4)

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-22 11:20
> **Progress**: 0/88 tasks (0%)
> **CodeOps Artifact Schema**: 1

## Overview

The emitter first reads only records, then builds a C tree, then moves behind `clc-ir`; phases 2 to 7 change no byte of emitted C. Phase 8 makes the listed changes. Work may pause after any phase: each ends with a compiler that behaves as at the baseline.

Paths starting with `codegen/` are under `compiler/cbackend/src/`.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---|
| 1 | Baseline, red specifications and proof tools | 7 |
| 2 | Records and resolutions | 14 |
| 3 | C tree, identifiers and printer | 9 |
| 4 | Types and expressions converted | 9 |
| 5 | Statements converted | 11 |
| 6 | Program level converted, bridges removed | 9 |
| 7 | `clc-ir` and the end of the facade | 12 |
| 8 | The switch | 12 |
| 9 | Acceptance and close-out | 5 |

**Total: 88 tasks across 9 phases** · **Effort**: XL

> **⚠️ EXECUTION RULE — APPLIES TO EVERY AGENT EXECUTING THIS PLAN:**
>
> The task checkboxes in the phase sections below are the **single source of truth** for
> progress. Every task line appears exactly once in this document. The executing agent MUST:
>
> 1. **Record every transition with one call** —
>    `python3 "${CODEOPS_PLUGIN_ROOT}/scripts/codeops_plan.py" mark --plan <this plan's folder>
>    --task <id> --state implemented` on implementation (`[~]`), `--state done` on verify pass
>    (`[x]`), `--state blocked --note "<short reason>"` on a blocker (`[!]`). Never batch or
>    hand-edit updates (the one exception: restoring a resolved `[!]` task to `[ ]`).
> 2. **Resume** by scanning the phase sections top-to-bottom: the first `[~]` task is resumed
>    first, else the first `[ ]` task.
>
> Failure to keep the marks current means progress is invisible after crashes, context resets, or
> session handoffs.

---

## Phase 1: Baseline, red specifications and proof tools

> **Phase baseline tree**: _(recorded by the exec-plan skill at phase start)_
> **Reasoning**: high — fixes the oracle and the baseline every later step is measured against

### Step 1.1: Specification tests

**Reference**: 07 §Specification Test Cases · AR-03, AR-19, AR-25
**Objective**: Pin the end state before anything moves

- [ ] 1.1.1 [spec-author] Write ST-07 and ST-09–ST-28; hold those that need phase 8 — `compiler/tests/typed_c_emission_spec_test.rs`
- [ ] 1.1.2 [spec-author] Write ST-32 with the baseline's exact diagnostics — `compiler/tests/typed_c_emission_spec_test.rs`
- [ ] 1.1.3 Run the held cases with `--ignored`; record red, and the green controls ST-07, ST-26–ST-28, ST-32 — `05-findings.md`

### Step 1.2: Baseline and tools

**Reference**: 03-03 §3 · AR-25, AR-26, AR-30
**Objective**: Record the baseline and widen the byte-identity proof

- [ ] 1.2.1 Record the G4 baseline commit (also the fallback release cut), the issue snapshot, `make bench-base`, `make bench-compile` and the 512-wrapper workload — `02-current-state.md`, `05-findings.md`
- [ ] 1.2.2 Add `--inputs DIR` and `--ignore-line-directives` with unit tests — `tools/emission/emission_diff.py`, `tools/emission/tests/`
- [ ] 1.2.3 Write the fixture programs for shapes the corpus lacks — `compiler/tests/fixtures/typed_c_emission/`

### Step 1.3: Checkpoint

**Reference**: 07
**Objective**: Close the phase

- [ ] 1.3.1 Run the phase gate and review; file the deep `{0}` local of #190 as its own issue — `05-findings.md`

**Emission**: No compiler change; no emission diff needed.
**Verify (gate)**: `make gate BASE=<phase 1 baseline>`

---

## Phase 2: Records and resolutions

> **Phase baseline tree**: _(recorded by the exec-plan skill at phase start)_
> **Reasoning**: xhigh — copies five lookup orders and several resolvers exactly

### Step 2.1: Specification tests

**Reference**: 03-01 · AR-05–AR-09
**Objective**: State what the emitter may read

- [ ] 2.1.1 [spec-author] Write the held check that no `printer` facade row remains, and the ST-35 counters — `compiler/tests/typed_c_source_spec_test.rs`
- [ ] 2.1.2 Run them and record red — `05-findings.md`

### Step 2.2: Implementation

**Reference**: 03-01 §1–§5
**Objective**: Replace every front-end lookup by a record

- [ ] 2.2.1 Extract `ops`; re-export from `ast` and `token` — `compiler/front/src/{ops,token}.rs`, `ast/{mod,expr}.rs`
- [ ] 2.2.2 Separate the pure type vocabulary, `Graph` and `is_view_like` from type-table helpers — `compiler/front/src/types/`, `borrow.rs`
- [ ] 2.2.3 Add the declaration records and collect modules, functions, structs, enums and globals — `compiler/front/src/ir/{decls,declarations}.rs`
- [ ] 2.2.4 Collect `ffi`, handles, initialization order, entry, initializer slices, and `frame_bytes` — `compiler/front/src/ir/{declarations,concrete}.rs`
- [ ] 2.2.5 Collect the callee and value resolutions — `compiler/front/src/ir/resolutions.rs`
- [ ] 2.2.6 Carry closure, hook and box names as identities — `compiler/front/src/ir/actions/{lower,calls,hooks}.rs`, `own/call.rs`, `codegen/expr/calls.rs`
- [ ] 2.2.7 Read declarations in the emitter — `codegen/setup.rs`, `codegen/init.rs`, `codegen/program/*.rs`
- [ ] 2.2.8 Read struct, enum and `ffi` facts in the emitter — `codegen/{expr,types}.rs`, `codegen/expr/calls.rs`, `codegen/function/{calls,struct_store,entry}.rs`
- [ ] 2.2.9 Read resolutions in the emitter; delete the module and import searches — `codegen/helpers.rs`, `codegen/expr/{operators,calls}.rs`
- [ ] 2.2.10 Take `Program` in `emit` and test support; delete every `printer` row and accessor — `compiler/front/src/backend.rs`, `backend/ALLOWLIST`, `codegen.rs`, `codegen/test_support.rs`, `compiler/src/driver.rs`

### Step 2.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Prove the copies

- [ ] 2.3.1 Test each record's order and resolver and each lookup order, including a missing entry — `compiler/tests/typed_c_emission_impl_test.rs`
- [ ] 2.3.2 Lift the hold, run the phase gate and review — `05-findings.md`

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: `make gate BASE=<phase 2 baseline>`

---

## Phase 3: C tree, identifiers and printer

> **Phase baseline tree**: _(recorded by the exec-plan skill at phase start)_
> **Reasoning**: high — new modules, unused by the emitter until phase 4

### Step 3.1: Specification tests

**Reference**: 03-02 · AR-02, AR-13, AR-15, AR-17, AR-21
**Objective**: Specify the printer on hand-built trees

- [ ] 3.1.1 [spec-author] Write ST-01–ST-06, ST-08 and ST-34 — `compiler/tests/typed_c_tree_spec_test.rs`
- [ ] 3.1.2 Run them and record red (the modules do not exist) — `05-findings.md`

### Step 3.2: Implementation

**Reference**: 03-02 §1–§7
**Objective**: Build the tree and its one printer

- [ ] 3.2.1 Identifier and type-name constructors — `codegen/ctree/ident.rs`
- [ ] 3.2.2 C types and declarators with spacing forms — `codegen/ctree/ty.rs`
- [ ] 3.2.3 Expressions with stored depth, `peel`, `same_c`, `same_object` — `codegen/ctree/expr.rs`
- [ ] 3.2.4 Statements and items with literal layout and the line nodes — `codegen/ctree/{stmt,item}.rs`
- [ ] 3.2.5 The printer: escapers, `#line` memory, the bound and its debug fault — `codegen/ctree/print.rs`, `compiler/src/driver.rs`

### Step 3.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Cover every node

- [ ] 3.3.1 Unit tests for every node kind and layout form — `codegen/ctree/*`
- [ ] 3.3.2 Run ST-01–ST-06, ST-08, ST-34 green, then the phase gate and review — `05-findings.md`

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: `make gate BASE=<phase 3 baseline>`

---

## Phase 4: Types and expressions converted

> **Phase baseline tree**: _(recorded by the exec-plan skill at phase start)_
> **Reasoning**: xhigh — a recursive module group converted without a byte of difference

### Step 4.1: Specification tests

**Reference**: 03-03 §1 · AR-14
**Objective**: Hold the bridges

- [ ] 4.1.1 [spec-author] Turn on the ST-35 counters with the first allowed counts — `compiler/tests/typed_c_source_spec_test.rs`
- [ ] 4.1.2 Record the counters red on a deliberate extra bridge — `05-findings.md`

### Step 4.2: Implementation

**Reference**: 03-03 §2, §3
**Objective**: One byte-identical step and commit per task

- [ ] 4.2.1 Names and types — `codegen/{types,names}.rs`
- [ ] 4.2.2 Literals, updates, checks, constants — `codegen/{render,updates,checks}.rs`, `codegen/expr/constants.rs`
- [ ] 4.2.3 Places and values — `codegen/expr.rs`
- [ ] 4.2.4 Operators and store views — `codegen/expr/operators.rs`, `codegen/function/views.rs`
- [ ] 4.2.5 Calls, closures, templates, literals — `codegen/calls.rs`, `codegen/expr/calls.rs`

### Step 4.3: Implementation tests and hardening

**Reference**: 07 · AR-26
**Objective**: Checkpoint

- [ ] 4.3.1 Test the converted spellings that no pin covers — `compiler/tests/typed_c_emission_impl_test.rs`
- [ ] 4.3.2 Measure compiler time and memory; run the phase gate and review; judge `expr.rs` again — `05-findings.md`

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: `make gate BASE=<phase 4 baseline>`

---

## Phase 5: Statements converted

> **Phase baseline tree**: _(recorded by the exec-plan skill at phase start)_
> **Reasoning**: xhigh — text comparisons that decide ownership work become tree operations

### Step 5.1: Specification tests

**Reference**: 03-02 §6 · AR-15
**Objective**: Pin the comparisons first

- [ ] 5.1.1 [spec-author] Add store, restore and self-move programs for each comparison site, with counted releases under ASan — `compiler/tests/typed_c_emission_spec_test.rs`
- [ ] 5.1.2 Run them on the baseline (they must pass) and against a mutated `same_c` (they must fail); record both — `05-findings.md`

### Step 5.2: Implementation

**Reference**: 03-03 §2, §3
**Objective**: One byte-identical step and commit per task

- [ ] 5.2.1 Releases — `codegen/drop.rs`
- [ ] 5.2.2 Arms and targets — `codegen/{arms,array_arms}.rs`, `codegen/function/{array_target,queries}.rs`
- [ ] 5.2.3 Scalar and struct stores — `codegen/function/{assign,conditional_move,take_moves,struct_store}.rs`
- [ ] 5.2.4 Array stores and fills — `codegen/function/{array_store,array_fill,zero_fill}.rs`
- [ ] 5.2.5 Statement dispatch and calls — `codegen/function.rs`, `codegen/function/{statements,calls}.rs`
- [ ] 5.2.6 Cleanup and returns — `codegen/cleanup.rs`, `codegen/cleanup/returns.rs`
- [ ] 5.2.7 Control flow and the discarded first walk — `codegen/control.rs`, `codegen/helpers.rs`

### Step 5.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Checkpoint

- [ ] 5.3.1 Test label, ladder and defer-copy layout forms — `compiler/tests/typed_c_emission_impl_test.rs`
- [ ] 5.3.2 Run the phase gate, `make drop-helpers` and review — `05-findings.md`

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: `make gate BASE=<phase 5 baseline>`

---

## Phase 6: Program level converted, bridges removed

> **Phase baseline tree**: _(recorded by the exec-plan skill at phase start)_
> **Reasoning**: high — finishes the tree and turns the bound on

### Step 6.1: Specification tests

**Reference**: 03-03 §4 · RD-04 AC2
**Objective**: Specify the end state

- [ ] 6.1.1 [spec-author] Write ST-31, held — `compiler/tests/typed_c_source_spec_test.rs`
- [ ] 6.1.2 Run it and record red — `05-findings.md`

### Step 6.2: Implementation

**Reference**: 03-03 §2, §4
**Objective**: One byte-identical step and commit per task

- [ ] 6.2.1 Bodies, initializers, constant arrays — `codegen/function/entry.rs`, `codegen/program/{init_functions,constant_arrays}.rs`
- [ ] 6.2.2 Typedefs, struct units, declarations — `codegen/program/{typedefs,struct_units,declarations}.rs`
- [ ] 6.2.3 Drop and box helpers, hooks, entry stub — `codegen/program.rs`, `codegen/program/bodies.rs`
- [ ] 6.2.4 The run order, runtime text items, print-and-drop per function — `codegen/setup.rs`, `codegen/test_support.rs`
- [ ] 6.2.5 Delete both bridges; make the comparisons structural; turn the bound on — `codegen/ctree/*`

### Step 6.3: Implementation tests and hardening

**Reference**: 07 · AR-02, AR-26
**Objective**: Checkpoint

- [ ] 6.3.1 Add the deep programs to the tests (ST-07, 250-level returning defers) — `compiler/tests/typed_c_emission_impl_test.rs`
- [ ] 6.3.2 Lift the ST-31 hold; measure time and memory; add the bound to both known-limitations pages; run the phase gate and review — `05-findings.md`, `docs/`, `site/`

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: `make gate BASE=<phase 6 baseline>`

---

## Phase 7: `clc-ir` and the end of the facade

> **Phase baseline tree**: _(recorded by the exec-plan skill at phase start)_
> **Reasoning**: xhigh — moves the IR across a crate line and rewrites the boundary oracle

### Step 7.1: Specification tests

**Reference**: 03-04 §2, §3 · AR-03, AR-12
**Objective**: Rewrite the boundary under the owner's approval

- [ ] 7.1.1 [spec-author] Rewrite the member, dependency and way-around checks (ST-29) — `compiler/tests/backend_boundary_spec_test.rs`, `backend_boundary/`, `fixtures/backend_boundary/`
- [ ] 7.1.2 [spec-author] Rewrite the drop-authority checks over `clc-ir` (ST-30), mapping every old check to a new one — `compiler/tests/drop_boundary_spec_test.rs`, `fixtures/drop_boundary/`
- [ ] 7.1.3 Path-only edit of `type_key` — `compiler/tests/concrete_{actions,actions_stores,instances}_spec_test.rs`
- [ ] 7.1.4 Run them and record red — `05-findings.md`

### Step 7.2: Implementation

**Reference**: 03-04 §1–§3
**Objective**: Move, re-export, delete

- [ ] 7.2.1 Create the crate; move `span`, `diag`, `profile`, `ops`, `types` — `compiler/ir/`, `Cargo.toml`, `compiler/front/`
- [ ] 7.2.2 Move `graph`, `concrete` and `decls` data — `compiler/ir/src/`, `compiler/front/src/ir/`
- [ ] 7.2.3 Move plan data and views; add `build` behind its feature — `compiler/ir/src/{plan,build}.rs`, `compiler/front/src/ir/`
- [ ] 7.2.4 Point the backend and driver at `clc-ir`; delete the facade and its record — `compiler/cbackend/`, `compiler/src/`, `compiler/front/src/backend*`
- [ ] 7.2.5 Add the isolated backend check to `make check`; extend the gate rules and their tests — `Makefile`, `tools/gate/`
- [ ] 7.2.6 Update the documents that name members or paths — list in 03-04 §3

### Step 7.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Checkpoint

- [ ] 7.3.1 Extend the source-scanning tests to the new crate — `compiler/tests/{front_end_limits,move_authority}_impl_test.rs`
- [ ] 7.3.2 Run the phase gate, `make dist-check` and the Windows cross check; review; judge the moved files — `05-findings.md`

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: `make gate BASE=<phase 7 baseline>`

---

## Phase 8: The switch

> **Phase baseline tree**: _(recorded by the exec-plan skill at phase start)_
> **Reasoning**: xhigh — the only phase that changes emitted C

### Step 8.1: Specification tests

**Reference**: 07 · 03-04 §4
**Objective**: Confirm the oracle

- [ ] 8.1.1 Run every held case again and confirm it is still red for its own reason — `05-findings.md`

### Step 8.2: Implementation

**Reference**: 03-04 §4, §5 · AR-17, AR-20–AR-24, AR-27
**Objective**: One listed change, commit, emission diff and size record per task; each lifts its holds and updates its limitation rows

- [ ] 8.2.1 S1 declaration order and split typedefs (ST-09–ST-13) — `codegen/program/{struct_units,typedefs,declarations}.rs`
- [ ] 8.2.2 S2 structs named only in constants (ST-14) — `compiler/front/src/ir/declarations.rs`
- [ ] 8.2.3 S3 zero values and literal types (ST-20, ST-21) — `codegen/{types,helpers}.rs`, `codegen/expr/calls.rs`
- [ ] 8.2.4 S4 typed null and box dereference (ST-22, ST-24) — `codegen/expr.rs`, `codegen/expr/operators.rs`
- [ ] 8.2.5 S5 trigraphs in program literals (ST-23) — `codegen/ctree/print.rs`
- [ ] 8.2.6 S6 resolution order, enum values, function receivers (ST-15–ST-17) — `compiler/front/src/ir/resolutions.rs`
- [ ] 8.2.7 S7 helper callees and the entry record (ST-18, ST-19) — `compiler/front/src/own/`, `compiler/front/src/ir/{resolutions,declarations}.rs`
- [ ] 8.2.8 S8 close lines update the line memory (ST-25) — `codegen/ctree/print.rs`
- [ ] 8.2.9 S9 group the precedence offenders and turn the debug check on — `codegen/drop.rs`, `codegen/ctree/print.rs`

### Step 8.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Checkpoint

- [ ] 8.3.1 One pin per change; list every rewritten pin with its reason — `compiler/tests/typed_c_emission_impl_test.rs`, `05-findings.md`
- [ ] 8.3.2 Run the phase gate, `make bench-compare` and review; check every difference against 03-04 §4 — `05-findings.md`

**Emission**: every difference is in 03-04 §4 (each task diffs against the previous one)
**Verify (gate)**: `make gate BASE=<phase 8 baseline>`

---

## Phase 9: Acceptance and close-out

> **Phase baseline tree**: _(recorded by the exec-plan skill at phase start)_
> **Reasoning**: high — evidence, triage and final review

### Step 9.1: Measurements and triage

**Reference**: 01 §Issue dispositions · AR-04, AR-26
**Objective**: Settle numbers and issues

- [ ] 9.1.1 Run `make bench`, `make bench-compare` (ST-36), `make bench-compile`, `make asan`; report compiler cost on #340 — `05-findings.md`
- [ ] 9.1.2 Record ASM-WS3-008 on #50; close or re-batch every issue in 01 with its test or reason; add the correctness batch before B2 — `plans/00-roadmap.md`, `plans/v1.5.0-release/00-index.md`
- [ ] 9.1.3 Re-check both known-limitations pages, `CHANGELOG.md`, RD-04 and the requirements index — `docs/`, `site/`, `requirements/`

### Step 9.2: Final verification

**Reference**: 07
**Objective**: Close

- [ ] 9.2.1 Run `make verify` and record the acceptance matrix; close #45 and phase 4 of #147 — `05-findings.md`
- [ ] 9.2.2 Whole-plan review; reconcile findings; mark the plan complete — `99-execution-plan.md`, `plans/00-roadmap.md`

**Emission**: as phase 8
**Verify (gate)**: `make verify`

---

## Dependencies

```
1 baseline → 2 records → 3 tree → 4 expressions → 5 statements → 6 program level → 7 clc-ir → 8 switch → 9 close-out
```

Phase 3 needs only phase 1 and may run before or beside phase 2.

---

## Success Criteria

**Feature is complete when:**

1. ✅ All phases completed and every phase gate green
2. ✅ RD-04 acceptance criteria 1–8 and the plan-local criteria are evidenced in `05-findings.md`
3. ✅ `make verify` passes
4. ✅ No warnings, no dead code, no bridge, no facade
5. ✅ Security: escaping and boundary cases pass; no new dependency
6. ✅ Documentation updated in the phase that changed it
7. ✅ Phase and whole-plan reviews have no open critical or major finding
