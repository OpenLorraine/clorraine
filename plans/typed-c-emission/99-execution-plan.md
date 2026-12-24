# Execution Plan: Typed C emission and `clc-ir` (G4)

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-24 16:31
> **Progress**: 99/99 tasks (100%)
> **CodeOps Artifact Schema**: 1

## Overview

The emitter first reads only records, then builds a C tree, then moves behind `clc-ir`; phases 2 to 7 change no byte of emitted C, with one listed exception for C that never built (AR-44). Phase 8 makes the listed changes. Work may pause after any phase: phases 1 to 7 end with a compiler that behaves as at the baseline, phase 8 with the listed changes.

Paths starting with `codegen/` are under `compiler/cbackend/src/`.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---|
| 1 | Baseline, red specifications and proof tools | 7 |
| 2 | Records and resolutions | 14 |
| 3 | C tree, identifiers and printer | 9 |
| 4 | Types and expressions converted | 10 |
| 5 | Statements converted | 12 |
| 6 | Program level converted, bridges removed | 9 |
| 7 | `clc-ir` and the end of the facade | 12 |
| 8 | The switch | 11 |
| 9 | Acceptance and close-out | 5 |

**Total: 99 tasks across 9 phases** · **Effort**: XL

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

## Verification

> **Task verify** (AR-43): the workspace builds without warnings, the suites that read or pin what the task changes pass, and from phase 2 on the phase's **Emission** line holds. The **Verify (gate)** command of a phase runs in full at the phase end. **Phases 4 to 7** close without `make gate` (AR-54): their C is byte-identical, so its sanitizer and Amiga legs would run the same C again. A phase that changes an ownership rule adds `make asan`. Phase 8 runs the full gate, phase 9 `make verify`.

---

## Dispatch

> Owner's choice, 2026-12-22. The `executor` role runs on a cheaper model (`codeops/codeops.json`). It takes only the units below, one packet each, with the marker `[codeops-effort: max]`. The lead session runs on a stronger model and does everything else.

| Units | Runs on |
|---|---|
| 1.2.2, 1.2.3 | `executor` |
| 3.2.1–3.2.5, 3.3.1: the trial | `executor` |
| 4.2.1–4.2.6, 5.2.1, 5.2.6, 5.2.7, 5.3.1, 6.2.1–6.2.5, 6.3.1 | `executor`, one task per dispatch, only after the trial passes |
| 5.2.2–5.2.5, which hold the ownership comparisons | lead |
| Every `[spec-author]` task, every red record and mutation run, phases 2, 7, 8 and 9, all gates and reviews | lead |

- **Order:** phase 3 runs after phase 1 and before phase 2, so the trial comes early.
- **The trial passes** when the phase 3 cases are green with no spec test changed, the review has no critical or major finding, and the executor reported its blockers instead of guessing. Otherwise the lead takes the rest. The result goes into `05-findings.md`. **Result: not passed (AR-48); every unit marked `executor` below phase 3 runs on the lead.**
- **After each unit** the lead reads the diff and runs the emission diff itself before it marks the task done.
- **A unit goes back to the lead** after two failed attempts.

---

## Phase 1: Baseline, red specifications and proof tools

> **Phase baseline tree**: e49f65dc32323e999884d72ac59e3399cab34267
> **Reasoning**: high — fixes the oracle and the baseline every later step is measured against

### Step 1.1: Specification tests

**Reference**: 07 §Specification Test Cases · AR-03, AR-19, AR-25, AR-42
**Objective**: Pin the end state before anything moves

- [x] 1.1.1 [spec-author] Write ST-07, ST-09–ST-12, ST-14, ST-15, ST-19–ST-28, ST-37–ST-40, ST-43 and ST-44; hold those that need phase 8 — `compiler/tests/typed_c_emission_spec_test.rs` ✅ (completed: 2026-12-22 16:07; 19 held, gate passed)
- [x] 1.1.2 [spec-author] Write ST-32 with the baseline's exact diagnostics — `compiler/tests/typed_c_emission_spec_test.rs` ✅ (completed: 2026-12-22 16:07)
- [x] 1.1.3 Run the held cases with `--ignored`; record red, and the green controls ST-07, ST-26–ST-28, ST-32, ST-39, ST-40, ST-44 — `05-findings.md` ✅ (completed: 2026-12-22 16:07)

### Step 1.2: Baseline and tools

**Reference**: 03-03 §3 · AR-25, AR-26, AR-30
**Objective**: Record the baseline and widen the byte-identity proof

- [x] 1.2.1 Record the G4 baseline commit (also the fallback release cut), the issue snapshot, `make bench-base`, `make bench-compile` and the 512-wrapper workload — `02-current-state.md`, `05-findings.md` ✅ (completed: 2026-12-22 16:15)
- [x] 1.2.2 Add the fixture directory to the inputs and the flag `--ignore-line-directives`, passed through `make emission-diff ARGS=…`, with unit tests — `tools/emission/emission_diff.py`, `tools/emission/tests/`, `Makefile` ✅ (completed: 2026-12-22 16:18)
- [x] 1.2.3 Write the fixture programs for shapes the corpus lacks, and the test that every entry compiles — `compiler/tests/fixtures/typed_c_emission/`, `compiler/tests/typed_c_emission_impl_test.rs` ✅ (completed: 2026-12-22 16:28)

### Step 1.3: Checkpoint

**Reference**: 07
**Objective**: Close the phase

- [x] 1.3.1 Run the phase gate and review; file the deep `{0}` local of #190 as its own issue; add the missing limitation rows for #347, #348 and #350–#353 — `05-findings.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md` ✅ (completed: 2026-12-22 17:27)

**Emission**: No compiler change; no emission diff needed.
**Verify (gate)**: `make gate BASE=<phase 1 baseline>`

---

## Phase 2: Records and resolutions

> **Phase baseline tree**: 97b7d72bf11bd96f35ca2859ad2a45e48f0a5757
> **Reasoning**: xhigh — copies five lookup orders and several resolvers exactly

### Step 2.1: Specification tests

**Reference**: 03-01 · AR-05–AR-09, AR-35
**Objective**: State what the emitter may read

- [x] 2.1.1 [spec-author] Write ST-41, held (AR-03) — `compiler/tests/backend_boundary_spec_test.rs` ✅ (completed: 2026-12-22 19:59)
- [x] 2.1.2 Run it and record red — `05-findings.md` ✅ (completed: 2026-12-22 19:59)

### Step 2.2: Implementation

**Reference**: 03-01 §1–§6
**Objective**: Replace every front-end lookup by a record. Every task that adds, moves or drops a facade item also changes `backend.rs`, `ALLOWLIST` and the counts in `move_authority_impl_test.rs` (03-01 §6)

- [x] 2.2.1 Extract `ops`; re-export from `ast` and `token` — `compiler/front/src/{ops,token}.rs`, `ast/{mod,expr}.rs` ✅ (completed: 2026-12-22 20:21)
- [x] 2.2.2 Separate the pure type vocabulary, `Graph` and `is_view_like` from type-table helpers — `compiler/front/src/types/`, `borrow.rs` ✅ (completed: 2026-12-22 20:40)
- [x] 2.2.3 Add the declaration records, collect modules, functions, structs, enums and globals, and hand the records to the emitter through `Lowered` — `compiler/front/src/ir/{decls,declarations}.rs`, `compiler/front/src/backend.rs`, `codegen.rs`, `compiler/src/driver.rs`, `compiler/tests/{codegen_internals,concrete_actions}_impl_test.rs` ✅ (completed: 2026-12-22 21:13)
- [x] 2.2.4 Collect `ffi`, handles, initialization order, entry, initializer slices, and `frame_bytes` — `compiler/front/src/ir/{declarations,concrete}.rs` ✅ (completed: 2026-12-22 21:13)
- [x] 2.2.5 Collect the callee and value resolutions — `compiler/front/src/ir/resolutions.rs` ✅ (completed: 2026-12-22 21:13)
- [x] 2.2.6 Carry closure, hook and box names as identities; the hook callees in the graph keep their names — `compiler/front/src/ir/actions/{lower,calls,hooks}.rs`, `codegen/expr/calls.rs`, `codegen/program.rs`, `codegen/program/{bodies,declarations}.rs`, `compiler/tests/anf_lowering_impl_test.rs` ✅ (completed: 2026-12-22 21:33)
- [x] 2.2.7 Read declarations in the emitter — `codegen.rs`, `codegen/{setup,init,names,helpers}.rs`, `codegen/program/*.rs` ✅ (completed: 2026-12-22 21:13)
- [x] 2.2.8 Read struct, enum and `ffi` facts in the emitter — `codegen/{expr,types}.rs`, `codegen/expr/calls.rs`, `codegen/function/{calls,struct_store,array_fill,entry}.rs` ✅ (completed: 2026-12-22 21:13)
- [x] 2.2.9 Read resolutions in the emitter; delete the module and import searches — `codegen/helpers.rs`, `codegen/expr/{operators,calls}.rs` ✅ (completed: 2026-12-22 21:13)
- [x] 2.2.10 Read the records in test support; delete every facade item without a consumer and retag the pure vocabulary to `ir` — `compiler/front/src/backend.rs`, `backend/ALLOWLIST`, `codegen/test_support.rs`, `compiler/tests/{codegen_internals,concrete_actions}_impl_test.rs` ✅ (completed: 2026-12-22 21:13)

### Step 2.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Prove the copies

- [x] 2.3.1 Test each record's order and resolver, each lookup order, a missing entry, the module the entry and slice lookups start from, and the kept import-alias literal (#352) — `compiler/tests/declaration_records_impl_test.rs`, `compiler/front/src/ir/resolutions.rs` ✅ (completed: 2026-12-22 21:47)
- [x] 2.3.2 Lift the hold, run the phase gate and review — `05-findings.md` ✅ (completed: 2026-12-23 01:15)

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: `make gate BASE=<phase 2 baseline>`

---

## Phase 3: C tree, identifiers and printer

> **Phase baseline tree**: 02f8d46c28ff8ac4138eb3222737520c1f226f8d
> **Reasoning**: high — new modules, unused by the emitter until phase 4

### Step 3.1: Specification tests

**Reference**: 03-02 · AR-02, AR-13, AR-15, AR-17, AR-21
**Objective**: Specify the printer on hand-built trees

- [x] 3.1.1 [spec-author] Write ST-01–ST-04, ST-05a, ST-06, ST-08 and ST-34 — `compiler/tests/typed_c_tree_spec_test.rs` ✅ (completed: 2026-12-22 17:55)
- [x] 3.1.2 Run them and record red (the modules do not exist) — `05-findings.md` ✅ (completed: 2026-12-22 17:27; red: ctree does not exist)

### Step 3.2: Implementation

**Reference**: 03-02 §1–§7
**Objective**: Build the tree and its one printer

- [x] 3.2.1 The public `ctree` module; identifier and type-name constructors — `codegen.rs`, `codegen/ctree/ident.rs` ✅ (completed: 2026-12-22 17:55)
- [x] 3.2.2 C types and declarators with spacing forms — `codegen/ctree/ty.rs` ✅ (completed: 2026-12-22 17:55)
- [x] 3.2.3 Expressions with stored depth and list forms, `same_c`, `same_object` — `codegen/ctree/expr.rs` ✅ (completed: 2026-12-22 17:55)
- [x] 3.2.4 Statements and items with literal layout and the line nodes — `codegen/ctree/{stmt,item}.rs` ✅ (completed: 2026-12-22 17:55)
- [x] 3.2.5 The printer: entry points, escapers, `#line` memory and the bound; measure the stack that printing and dropping 65,536 levels takes in a debug build — `codegen/ctree/print.rs` ✅ (completed: 2026-12-22 17:55)

### Step 3.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Cover every node

- [x] 3.3.1 Unit tests for every node kind and layout form — `codegen/ctree/*` ✅ (completed: 2026-12-22 17:55)
- [x] 3.3.2 Run ST-01–ST-04, ST-05a, ST-06, ST-08 and ST-34 green, then the phase gate and review — `05-findings.md` ✅ (completed: 2026-12-22 19:58)

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: `make gate BASE=<phase 3 baseline>`

---

## Phase 4: Types and expressions converted

> **Phase baseline tree**: e2e5bf1fc10312357fb4f87ad981068424cc325e
> **Reasoning**: xhigh — a recursive module group converted without a byte of difference

### Step 4.0: Defects found by the phase 2 reviews

**Reference**: AR-50
**Objective**: Correct the text before the conversion copies it; one commit per task

- [x] 4.0.1 [spec-author] Write the specification tests and record them red — `compiler/tests/{call_target,name_scope}_spec_test.rs`, `05-findings.md` ✅ (completed: 2026-12-23 01:20)
- [x] 4.0.2 #360, #363: a call through an import alias carries its declaration's full name — `compiler/front/src/own/call.rs` ✅ (completed: 2026-12-23 01:36)
- [x] 4.0.3 #361: a binding keeps its meaning beside a module and a local of its name — `compiler/front/src/init_graph.rs`, `compiler/front/src/own/{call,call_check,program}.rs`, `compiler/front/src/ir/actions/{initializers,initializers/type_args}.rs` ✅ (completed: 2026-12-23 01:20)
- [x] 4.0.4 #364 and the enum members of #150: resolve a qualified or aliased member of an enum name that one module declares — `compiler/front/src/ir/resolutions.rs`, `codegen/expr/operators.rs` ✅ (completed: 2026-12-23 01:54)
- [x] 4.0.5 #365: a qualified call names its module for the initialization order — `compiler/front/src/init_graph.rs` ✅ (completed: 2026-12-23 01:38)
- [x] 4.0.6 #357: a closure parameter's own signature converts its arguments — `codegen/expr/calls.rs`, `codegen/function/calls.rs` ✅ (completed: 2026-12-23 01:42)
- [x] 4.0.7 #359: sequence the receiver of a returned dot call — `compiler/front/src/own/` ✅ (completed: 2026-12-23 02:00)
- [x] 4.0.8 #366: a deferred block reads its own binding — `compiler/front/src/own/` ✅ (completed: 2026-12-23 02:06)
- [x] 4.0.9 Move the typing rules out of the type vocabulary — `compiler/front/src/types/{ty,rules}.rs` ✅ (completed: 2026-12-23 02:18)

### Step 4.1: Specification tests

**Reference**: 03-03 §1 · AR-14
**Objective**: Hold the bridges

- [x] 4.1.1 [spec-author] Write ST-35, held; it turns red when 4.2.1 adds the bridges — `compiler/tests/typed_c_source_spec_test.rs` ✅ (completed: 2026-12-23 02:24)
- [x] 4.1.2 Add the converted-file rule with an empty list; record it red on a deliberate misplaced bridge — `compiler/tests/typed_c_conversion_impl_test.rs`, `05-findings.md` ✅ (completed: 2026-12-23 02:24)

### Step 4.2: Implementation

**Reference**: 03-03 §1–§3 · AR-14, AR-38
**Objective**: One byte-identical step and commit per task; each adds the files it finishes to the converted list

- [x] 4.2.1 The node sink (nested and discarding forms), line nodes for every `#line`, and the bridges — `codegen/{helpers,checks,cleanup,setup}.rs`, `codegen.rs`, `codegen/ctree/*` ✅ (completed: 2026-12-23 04:31)
- [x] 4.2.2 Names, symbols and types — `codegen/{types,names,helpers}.rs`, `codegen.rs`, `compiler/cbackend/src/abi.rs` ✅ (completed: 2026-12-23 09:57)
- [x] 4.2.3 Literals, updates, checks, constants — `codegen/{render,updates,checks}.rs`, `codegen/expr/constants.rs` ✅ (completed: 2026-12-23 10:13)
- [x] 4.2.4 Places and values — `codegen/expr.rs` ✅ (completed: 2026-12-23 10:19)
- [x] 4.2.5 Operators and store views — `codegen/expr/operators.rs`, `codegen/function/views.rs` ✅ (completed: 2026-12-23 10:35)
- [x] 4.2.6 Calls, closures, templates, literals — `codegen/calls.rs`, `codegen/expr/calls.rs` ✅ (completed: 2026-12-23 10:59)

### Step 4.3: Implementation tests and hardening

**Reference**: 07 · AR-26
**Objective**: Checkpoint

- [x] 4.3.1 Test each type and declarator route of `types.rs` from its `Ty`, and each form of the sink — `compiler/tests/typed_c_emission_impl_test.rs` ✅ (completed: 2026-12-23 11:00)
- [x] 4.3.2 Measure compiler time and memory; run the phase gate and review; judge `expr.rs` again — `05-findings.md` ✅ (completed: 2026-12-23 15:56)

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: every workspace suite (`cargo test --workspace --no-fail-fast`) and the emission comparison (AR-54); `make asan` once, because Step 4.0 changed ownership rules

---

## Phase 5: Statements converted

> **Phase baseline tree**: commit `6dd9b9e5`, the close of phase 4
> **Reasoning**: xhigh — text comparisons that decide ownership work become tree operations

### Step 5.1: Specification tests

**Reference**: 03-02 §6 · AR-15, AR-36
**Objective**: Pin the comparisons first

- [x] 5.1.1 [spec-author] Write ST-42; the suite reads `RDC_ASAN` — `compiler/tests/typed_c_emission_spec_test.rs` ✅ (completed: 2026-12-23 15:27)
- [x] 5.1.2 [spec-author] Teach the "spelled C" rule the tree result types, with its control (AR-03; 03-04 §3) — `compiler/tests/drop_boundary_spec_test.rs` ✅ (completed: 2026-12-23 15:27)
- [x] 5.1.3 Run the programs on today's emitter (they must pass) and with each text comparison forced to true and to false (each site must fail at least once); record both — `05-findings.md` ✅ (completed: 2026-12-23 15:27)

### Step 5.2: Implementation

**Reference**: 03-03 §2, §3
**Objective**: One byte-identical step and commit per task

- [x] 5.2.1 Releases — `codegen/drop.rs` ✅ (completed: 2026-12-23 15:27)
- [x] 5.2.2 Arms and targets — `codegen/{arms,array_arms}.rs`, `codegen/function/{array_target,queries}.rs` ✅ (completed: 2026-12-23 15:39)
- [x] 5.2.3 Scalar and struct stores — `codegen/function/{assign,conditional_move,take_moves,struct_store}.rs` ✅ (completed: 2026-12-23 15:49)
- [x] 5.2.4 Array stores and fills — `codegen/function/{array_store,array_fill,zero_fill}.rs` ✅ (completed: 2026-12-23 15:56)
- [x] 5.2.5 Statement dispatch and calls — `codegen/function.rs`, `codegen/function/{statements,calls}.rs` ✅ (completed: 2026-12-23 16:10)
- [x] 5.2.6 Cleanup and returns — `codegen/cleanup.rs`, `codegen/cleanup/returns.rs` ✅ (completed: 2026-12-23 16:24)
- [x] 5.2.7 Control flow and the discarded first walk — `codegen/control.rs` ✅ (completed: 2026-12-23 16:55)

### Step 5.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Checkpoint

- [x] 5.3.1 Test label, ladder and defer-copy layout forms — `compiler/tests/typed_c_emission_impl_test.rs` ✅ (completed: 2026-12-23 17:01)
- [x] 5.3.2 Repeat 5.1.3 with `same_c`, `same_object` and `names_object` forced each way; run the phase gate, `make drop-helpers` and review — `05-findings.md` ✅ (completed: 2026-12-23 21:36)

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: every workspace suite (`cargo test --workspace --no-fail-fast`) and the emission comparison (AR-54)

---

## Phase 6: Program level converted, bridges removed

> **Phase baseline tree**: commit `36b162b4`, the end of phase 5
> **Reasoning**: high — finishes the tree and turns the bound on

### Step 6.1: Specification tests

**Reference**: 03-03 §4 · RD-04 AC2
**Objective**: Specify the end state

- [x] 6.1.1 [spec-author] Write ST-31 and ST-05b, held — `compiler/tests/typed_c_source_spec_test.rs`, `compiler/tests/typed_c_emission_spec_test.rs` ✅ (completed: 2026-12-23 17:16)
- [x] 6.1.2 Run them and ST-35, and record red — `05-findings.md` ✅ (completed: 2026-12-23 17:16)

### Step 6.2: Implementation

**Reference**: 03-03 §2, §4
**Objective**: One byte-identical step and commit per task

- [x] 6.2.1 Bodies, initializers, constant arrays — `codegen/function/entry.rs`, `codegen/program/{init_functions,constant_arrays}.rs` ✅ (completed: 2026-12-23 17:27)
- [x] 6.2.2 Typedefs, struct units, declarations; an `ffi` function returning a function pointer prints a valid prototype (AR-44), with a test — `codegen/program/{typedefs,struct_units,declarations}.rs` ✅ (completed: 2026-12-23 17:48)
- [x] 6.2.3 Drop and box helpers, hooks, entry stub — `codegen/program.rs`, `codegen/program/bodies.rs` ✅ (completed: 2026-12-23 18:00)
- [x] 6.2.4 The run order, runtime text items, print-and-drop per function — `codegen/setup.rs`, `codegen/test_support.rs` ✅ (completed: 2026-12-23 18:22)
- [x] 6.2.5 Delete the bridges, the converted-file rule and the unchecked print form; add the debug fault for the bound — `codegen/ctree/*`, `compiler/src/driver.rs`, `compiler/tests/typed_c_emission_impl_test.rs` ✅ (completed: 2026-12-23 18:46)

### Step 6.3: Implementation tests and hardening

**Reference**: 07 · AR-02, AR-26
**Objective**: Checkpoint

- [x] 6.3.1 Add the deep programs to the tests (ST-07, 250-level returning defers) — `compiler/tests/typed_c_emission_impl_test.rs` ✅ (completed: 2026-12-23 18:59)
- [x] 6.3.2 Lift the holds of ST-05b, ST-31 and ST-35; measure time and memory; add the bound to both known-limitations pages; run the phase gate and review — `05-findings.md`, `docs/`, `site/` ✅ (completed: 2026-12-24 04:23)

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: every workspace suite (`cargo test --workspace --no-fail-fast`) and the emission comparison (AR-54)

---

## Phase 7: `clc-ir` and the end of the facade

> **Phase baseline tree**: commit `f35d6689`, the end of phase 6 but for its last review
> **Reasoning**: xhigh — moves the IR across a crate line and rewrites the boundary oracle

### Step 7.1: Specification tests

**Reference**: 03-04 §2, §3 · AR-03, AR-12, AR-36
**Objective**: Rewrite the boundary under the owner's approval

- [x] 7.1.1 [spec-author] Rewrite the member, dependency and way-around checks (ST-29); ST-41 goes with the record it reads — `compiler/tests/backend_boundary_spec_test.rs`, `backend_boundary/`, `fixtures/backend_boundary/` ✅ (completed: 2026-12-24 04:23)
- [x] 7.1.2 [spec-author] Rewrite the drop-authority checks over `clc-ir` (ST-30), mapping every old check to a new one — `compiler/tests/drop_boundary_spec_test.rs`, `fixtures/drop_boundary/` ✅ (completed: 2026-12-24 04:23)
- [x] 7.1.3 Path-only edit of `type_key` — `compiler/tests/concrete_{actions,actions_stores,instances}_spec_test.rs` ✅ (completed: 2026-12-24 04:23)
- [x] 7.1.4 Run them and record red — `05-findings.md` ✅ (completed: 2026-12-24 04:23)

### Step 7.2: Implementation

**Reference**: 03-04 §1–§3 · AR-10, AR-37
**Objective**: Move, re-export, delete; the workspace builds after each task

- [x] 7.2.1 Create the crate; move `span`, `diag`, `profile`, `ops`, `types` and build it alone — `compiler/ir/`, `Cargo.toml`, `compiler/front/` ✅ (completed: 2026-12-24 04:23)
- [x] 7.2.2 Move `graph` and `concrete` data with their part of `build` — `compiler/ir/src/`, `compiler/front/src/ir/` ✅ (completed: 2026-12-24 04:23)
- [x] 7.2.3 Move plan and initializer records and views with their part of `build` — `compiler/ir/src/{plan,build}.rs`, `compiler/front/src/ir/` ✅ (completed: 2026-12-24 04:23)
- [x] 7.2.4 Move `decls` with `Program`; give `emit` its final signature; point the backend, driver and test support at `clc-ir`; delete the facade and its record — `compiler/ir/src/decls.rs`, `compiler/cbackend/`, `compiler/src/`, `compiler/front/src/backend*`, `compiler/tests/{codegen_internals,concrete_actions,concrete_instances}_impl_test.rs` ✅ (completed: 2026-12-24 04:23)
- [x] 7.2.5 Extend the gate rules and their tests — `tools/gate/` ✅ (completed: 2026-12-24 04:23)
- [x] 7.2.6 Update the documents that name members or paths — list in 03-04 §3 ✅ (completed: 2026-12-24 04:23)

### Step 7.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Checkpoint

- [x] 7.3.1 Extend the source-scanning tests to the new crate — `compiler/tests/{front_end_limits,move_authority}_impl_test.rs` ✅ (completed: 2026-12-24 04:23)
- [x] 7.3.2 Run the phase gate, `make dist-check` and the Windows cross check; review; judge the moved files — `05-findings.md` ✅ (completed: 2026-12-24 06:40)

**Emission**: `make emission-diff BASE=<G4 baseline commit>` = 0 differences (ST-33)
**Verify (gate)**: every workspace suite (`cargo test --workspace --no-fail-fast`) and the emission comparison (AR-54)

---

## Phase 8: The switch

> **Phase baseline tree**: commit `e5cb7a9b`, the end of phase 7
> **Reasoning**: xhigh — the only phase that changes emitted C

### Step 8.1: Specification tests

**Reference**: 07 · 03-04 §4
**Objective**: Confirm the oracle

- [x] 8.1.1 Run every held case again and confirm it is still red for its own reason — `05-findings.md` ✅ (completed: 2026-12-24 07:52)

### Step 8.2: Implementation

**Reference**: 03-04 §4–§8 · AR-17, AR-21–AR-24, AR-27, AR-39, AR-41
**Objective**: One listed change, commit, emission diff and size record per task; each lifts its holds and updates its limitation rows (#178 and #179 are narrowed, not removed)

- [x] 8.2.1 S1 declaration order and split typedefs (ST-09–ST-13, ST-37) — `codegen/program/{struct_units,typedefs,declarations}.rs`, `codegen/setup.rs` ✅ (completed: 2026-12-24 07:52)
- [x] 8.2.2 S2 structs named only in constants (ST-14, ST-38) — `compiler/front/src/ir/declarations.rs`, `codegen/program/declarations.rs` ✅ (completed: 2026-12-24 07:52)
- [x] 8.2.3 S3 zero values and literal types (ST-20, ST-21) — `codegen/{types,helpers}.rs`, `codegen/expr/calls.rs`, `codegen/function/array_store.rs`, `codegen/cleanup/returns.rs` ✅ (completed: 2026-12-24 07:52)
- [x] 8.2.4 S4 typed null (ST-22, ST-39, ST-44) — `codegen/expr.rs`, `codegen/expr/{operators,calls}.rs`, `codegen/calls.rs`, `codegen/function/{views,struct_store}.rs`, `codegen/cleanup/returns.rs` ✅ (completed: 2026-12-24 07:52)
- [x] 8.2.5 S5 trigraphs in program literals (ST-23) — `codegen/ctree/print.rs` ✅ (completed: 2026-12-24 07:52)
- [x] 8.2.6 S6 callee order (ST-15) — `compiler/front/src/ir/{resolutions,concrete,modifies}.rs`, `compiler/front/src/ir/verify/changes.rs` ✅ (completed: 2026-12-24 07:52)
- [x] 8.2.7 S7 hook and box names and the entry record (ST-19, ST-43) — `compiler/front/src/own/call.rs`, `compiler/front/src/ir/{declarations,resolutions}.rs`, `codegen/{expr,function}.rs`, `codegen/expr/{calls,operators}.rs`, `codegen/program/bodies.rs` ✅ (completed: 2026-12-24 07:52)
- [x] 8.2.8 S8 a close line clears the line memory (ST-25, ST-40) — `codegen/ctree/print.rs` ✅ (completed: 2026-12-24 07:52)
- [x] 8.2.9 #362: modules `a.b` and `a_b` get distinct C names or a diagnostic (AR-50) — `codegen/types.rs` ✅ (completed: 2026-12-24 07:52)

### Step 8.3: Implementation tests and hardening

**Reference**: 07
**Objective**: Checkpoint

- [x] 8.3.1 One pin per change; list every rewritten pin with its reason — `compiler/tests/typed_c_emission_impl_test.rs`, `05-findings.md` ✅ (completed: 2026-12-24 07:52)
- [x] 8.3.2 Run the phase gate, `make bench`, `make bench-compare` and review; check every difference against 03-04 §4 — `05-findings.md` ✅ (completed: 2026-12-24 12:25)

**Emission**: every difference is in 03-04 §4 (each task diffs against the previous one)
**Verify (gate)**: `make gate BASE=<phase 8 baseline>`

---

## Phase 9: Acceptance and close-out

> **Phase baseline tree**: the commit that closes phase 8
> **Reasoning**: high — evidence, triage and final review

### Step 9.1: Measurements and triage

**Reference**: 01 §Issue dispositions · AR-04, AR-26
**Objective**: Settle numbers and issues

- [x] 9.1.1 Run `make bench`, `make bench-compare` (ST-36), `make bench-compile`, `make asan`; report compiler cost on #340 — `05-findings.md` ✅ (completed: 2026-12-24 12:58)
- [x] 9.1.2 Record ASM-WS3-008 on #50; close or re-batch every issue in 01 with its test or reason; add the correctness batch before B2 — `plans/00-roadmap.md`, `plans/v1.5.0-release/00-index.md` ✅ (completed: 2026-12-24 12:30)
- [x] 9.1.3 Re-check both known-limitations pages, `CHANGELOG.md`, RD-04 and the requirements index — `docs/`, `site/`, `requirements/` ✅ (completed: 2026-12-24 16:31)

### Step 9.2: Final verification

**Reference**: 07
**Objective**: Close

- [x] 9.2.1 Run `make verify` and record the acceptance matrix; close #45 and phase 4 of #147 — `05-findings.md` ✅ (completed: 2026-12-24 16:31)
- [x] 9.2.2 Whole-plan review; reconcile findings; mark the plan complete — `99-execution-plan.md`, `plans/00-roadmap.md` ✅ (completed: 2026-12-24 16:31)

**Emission**: as phase 8
**Verify (gate)**: `make verify`

---

## Dependencies

```
1 baseline → 2 records → 3 tree → 4 expressions → 5 statements → 6 program level → 7 clc-ir → 8 switch → 9 close-out
```

Phase 3 needs only phase 1 and may run before phase 2, not beside it: both change `codegen.rs`, and a gate measures one tree.

---

## Success Criteria

**Feature is complete when:**

1. ✅ All phases completed and every phase gate green
2. ✅ RD-04 acceptance criteria 1–8 and the plan-local criteria are evidenced in `05-findings.md`
3. ✅ `make verify` passes
4. ✅ No warnings, no dead code, no bridge, no facade, no Cargo feature in `clc-ir`
5. ✅ Security: escaping and boundary cases pass; no new dependency
6. ✅ Documentation updated in the phase that changed it
7. ✅ Phase and whole-plan reviews have no open critical or major finding
