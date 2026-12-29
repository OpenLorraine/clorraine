# Execution Plan: Wrong values and memory errors

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-29 11:36
> **Progress**: 64/80 tasks (80%)
> **CodeOps Artifact Schema**: 1

## Overview

The generator comes first, so that every later fix is judged by programs nobody wrote by hand. Then the regressions and the order of evaluation, the stores through pointers, the array copies, and the smaller defects. Work may pause after any phase.

**🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---|
| 1 | Generator and baselines | 10 |
| 2 | Skipped operands | 12 |
| 3 | Order, views, roots | 15 |
| 4 | Stores through pointers, captures | 14 |
| 5 | Arrays are copied | 13 |
| 6 | Names, numbers, texts, initialization | 11 |
| 7 | Close-out | 5 |

**Total: 80 tasks across 7 phases**

> **⚠️ EXECUTION RULE — APPLIES TO EVERY AGENT EXECUTING THIS PLAN:**
> The checkboxes below are the single source of truth. Record every transition with `python3 "${CODEOPS_PLUGIN_ROOT}/scripts/codeops_plan.py" mark --plan plans/wrong-values --task <id> --state implemented|done|blocked`. Resume at the first `[~]`, else the first `[ ]`.
>
> The prototypes on the local branch `wrong-values-prototype` are a reference (AR-30): tests first, then only what they need.

---

## Phase 1: Generator and baselines

> **Reasoning**: high — the model must be right on its own, since later phases trust it

### Step 1.1: Specification tests

**Reference**: 03-01 · AR-18, AR-21, AR-22

- [x] 1.1.1 [spec-author] Write ST-01 to ST-04 — `tools/fuzz/tests/test_model.py` ✅ (completed: 2026-12-25 09:30)
- [x] 1.1.2 Run them and record the red result — `05-findings.md` ✅ (completed: 2026-12-25 09:30)

### Step 1.2: Implementation

**Reference**: 03-01 §Rules, §Programs, §Families, §Running

- [x] 1.2.1 Write the model and the `values` family — `tools/fuzz/model.py`, `tools/fuzz/values.py` ✅ (completed: 2026-12-25 09:30)
- [x] 1.2.2 Write the packer, the comparison per function and the shortest report — `tools/fuzz/packs.py` ✅ (completed: 2026-12-25 09:30)
- [x] 1.2.3 Add the subcommand and `make fuzz-model`; run a few packs on m68k — `tools/fuzz/fuzz.py`, `Makefile` ✅ (completed: 2026-12-25 10:51)
- [x] 1.2.4 Run ST-01 to ST-04 green; record what 8,000 functions find on `develop` and on v1.5.0 — `05-findings.md` ✅ (completed: 2026-12-25 10:51)

### Step 1.3: Hardening and baselines

**Reference**: AR-25 to AR-27

- [x] 1.3.1 Unit tests of each production against hand-computed output — `tools/fuzz/tests/test_model.py` ✅ (completed: 2026-12-25 10:51)
- [x] 1.3.2 Turn on `detect_stack_use_after_return` in the sanitizer legs, with a probe — `docker/scripts/asan-suite.sh`, `tools/fuzz/fuzz.py` ✅ (completed: 2026-12-25 12:02)
- [x] 1.3.3 Record compile time and benchmarks before the first fix — `05-findings.md` ✅ (completed: 2026-12-25 10:51)
- [x] 1.3.4 Phase gate and review — `05-findings.md` ✅ (completed: 2026-12-25 12:40)

**Verify (gate)**: `make gate BASE=<phase start>`

---

## Phase 2: Skipped operands

> **Reasoning**: high — control flow of every loop form

### Step 2.1: Specification tests

**Reference**: 07 §Skipped operands

- [x] 2.1.1 [spec-author] Write ST-10 to ST-18 (gh:421, gh:371, gh:391, gh:312) — `compiler/tests/skipped_operands_spec_test.rs` ✅ (completed: 2026-12-25 14:28)
- [x] 2.1.2 Run them and record the red result — `05-findings.md` ✅ (completed: 2026-12-25 14:28)

### Step 2.2: Implementation

**Reference**: 03-02 §Skipped operands · AR-28

- [x] 2.2.1 Defer `len` of a part of a call; branch a returned `&&` and `||`; run an arm beside an element at a constant index on its own path (gh:421) — `own/lower/value.rs`, `own/lower/sequence.rs` ✅ (completed: 2026-12-25 14:28)
- [x] 2.2.2 Return the block a loop condition ends in; flat inner loops; the scope of its temporaries (gh:371) — `own/loops.rs`, `own/loops/shape.rs` ✅ (completed: 2026-12-25 14:28)
- [x] 2.2.3 Judge a `take` argument of a type parameter's type as an owner (gh:391) — `own/lower/materialize.rs` ✅ (completed: 2026-12-25 14:28)
- [x] 2.2.4 Settle a conditional field inside its arm (gh:312) — `own/lower/discards.rs`, `own/lower/conditionals.rs` ✅ (completed: 2026-12-25 14:28)
- [x] 2.2.5 Add the assertion; delete the predicates nothing reads — `own/emission.rs`, `own/lower/cfg_checks.rs` ✅ (completed: 2026-12-25 14:28)
- [x] 2.2.6 Run ST-10 to ST-18 green — `05-findings.md` ✅ (completed: 2026-12-25 14:28)

### Step 2.3: Hardening

- [x] 2.3.1 Implementation tests of the emitted loops and of the assertion — `compiler/tests/skipped_operands_impl_test.rs` ✅ (completed: 2026-12-25 14:28)
- [x] 2.3.2 Run the generator; list changed comparison jobs — `05-findings.md` ✅ (completed: 2026-12-25 14:28)
- [x] 2.3.3 Limitation pages, changelog, close the issues — `docs/`, `site/`, `CHANGELOG.md` ✅ (completed: 2026-12-25 17:37)
- [x] 2.3.4 Phase gate; correctness, memory-safety and emission reviews — `05-findings.md` ✅ (completed: 2026-12-25 17:37)

**Verify (gate)**: `make gate BASE=<phase start>`

---

## Phase 3: Order, views, roots

> **Reasoning**: xhigh — order and ownership change together

### Step 3.1: Specification tests

**Reference**: 07 §Order, views, roots · AR-05

- [x] 3.1.1 [spec-author] Write ST-20 to ST-29 (gh:420, gh:331, gh:341, gh:372, gh:422, gh:423, gh:424) — `compiler/tests/operand_order_spec_test.rs` ✅ (completed: 2026-12-26 03:24)
- [x] 3.1.2 Run them and record the red result — `05-findings.md` ✅ (completed: 2026-12-26 03:24)

### Step 3.2: Implementation

**Reference**: 03-02 §Order, §Views and roots · AR-29

- [x] 3.2.1 Return a view of an owned place without moving it (gh:372) — `own/lower/sequence.rs` ✅ (completed: 2026-12-26 03:24)
- [x] 3.2.2 Settle each operand of a literal before the next, and the base of an element before its index (gh:420, gh:331, gh:428) — `own/lower/value.rs`, `own/sequencing.rs` ✅ (completed: 2026-12-26 03:24)
- [x] 3.2.3 The same for operands of loop conditions — `own/lower/value.rs`, `own/loops.rs` ✅ (completed: 2026-12-26 03:24)
- [x] 3.2.4 The same for the source of `slice` (gh:341) — `own/call.rs` ✅ (completed: 2026-12-26 03:24)
- [x] 3.2.5 Pin an array read before a later change; read a volatile fill once — `own/lower/value.rs`, `own/lower/pins.rs` ✅ (completed: 2026-12-26 03:24)
- [x] 3.2.6 Release what conditional arms make: the root of a projected literal (gh:422), the operand of `len` (gh:423), a field of a chosen call, variable or literal (gh:426, gh:429, gh:430); make a chosen literal once for a loop (gh:427); refuse a view of a new value that a loop keeps through a literal (gh:424, AR-34) — `own/lower/cfg_checks.rs`, `own/lower/value.rs`, `borrow/` ✅ (completed: 2026-12-26 03:24)
- [x] 3.2.7 Run ST-20 to ST-29 green — `05-findings.md` ✅ (completed: 2026-12-26 03:24)

### Step 3.3: Hardening

- [x] 3.3.1 New fixtures for the verifier's unit tests; implementation tests — `ir/verify/seeds_adopt.rs`, `ir/verify/seeds_values.rs`, `compiler/tests/operand_order_impl_test.rs` ✅ (completed: 2026-12-26 03:24)
- [x] 3.3.2 Remove the two entries of `KNOWN_DEVIATIONS` — `compiler/tests/cleanup_shapes_runtime_spec_test.rs` ✅ (completed: 2026-12-26 03:24)
- [x] 3.3.3 Run the generator over 20,000 functions; let `make check` run it; gate selector — `Makefile`, `tools/gate/gate.py` ✅ (completed: 2026-12-26 03:24)
- [x] 3.3.4 List every changed comparison job with its reason — `05-findings.md` ✅ (completed: 2026-12-26 03:24)
- [x] 3.3.5 Limitation pages, changelog, close the issues — `docs/`, `site/`, `CHANGELOG.md` ✅ (completed: 2026-12-26 03:24)
- [x] 3.3.6 Phase gate; correctness, memory-safety, emission and semantics reviews — `05-findings.md` ✅ (completed: 2026-12-27 14:14)

**Verify (gate)**: `make gate BASE=<phase start>`

---

## Phase 4: Stores through pointers, captures

> **Reasoning**: xhigh — double frees, and the verifier changes

### Step 4.1: Specification tests

**Reference**: 07 §Stores and captures

- [x] 4.1.1 [spec-author] Write ST-30 to ST-36 (gh:392, gh:393, gh:394, gh:395, gh:396, gh:373) — `compiler/tests/pointer_stores_spec_test.rs` ✅ (completed: 2026-12-27 15:31)
- [x] 4.1.2 Write the seeded plans of ST-37; run all and record the red result — `ir/verify/seeds_moves.rs`, `05-findings.md` ✅ (completed: 2026-12-27 15:31)

### Step 4.2: Implementation

**Reference**: 03-03 · AR-24

- [x] 4.2.1 Stale saves and the needed second save in the verifier — `ir/verify/{flow,sites,ops}.rs` ✅ (completed: 2026-12-27 15:31)
- [x] 4.2.2 Save again after any call that may reach the storage (gh:392) — `ir/actions/pointer_stores.rs`, `ir/modifies.rs` ✅ (completed: 2026-12-27 15:31)
- [x] 4.2.3 Moves out of the destination through a pointer (gh:393) — `ir/actions/conditionals.rs`, `ir/modifies.rs` ✅ (completed: 2026-12-27 15:31)
- [x] 4.2.4 Compare a whole `*p` before emptying (gh:395) — `ir/actions/stores.rs` ✅ (completed: 2026-12-27 15:31)
- [x] 4.2.5 Return a dereferenced fixed array (gh:394) — `codegen/cleanup/returns.rs`, `ir/actions/exits.rs` ✅ (completed: 2026-12-27 15:31)
- [x] 4.2.6 The address of an array parameter (gh:396) — `codegen/expr/operators.rs` ✅ (completed: 2026-12-27 15:31)
- [x] 4.2.7 Captures are uses (gh:373) — `own/expr.rs` ✅ (completed: 2026-12-27 15:31)
- [x] 4.2.8 Run ST-30 to ST-37 green — `05-findings.md` ✅ (completed: 2026-12-27 15:31)

### Step 4.3: Hardening

- [x] 4.3.1 The generator's `pointers` family — `tools/fuzz/model.py` ✅ (completed: 2026-12-27 20:10)
- [x] 4.3.2 Implementation tests; limitation pages (also the rows of #129 and #318), changelog, close the issues — `compiler/tests/pointer_stores_impl_test.rs`, `docs/`, `site/` ✅ (completed: 2026-12-27 20:10)
- [x] 4.3.3 Run the generator; list changed comparison jobs — `05-findings.md` ✅ (completed: 2026-12-27 20:10)
- [x] 4.3.4 Phase gate; correctness, memory-safety and emission reviews — `05-findings.md` ✅ (completed: 2026-12-28 09:58)

**Verify (gate)**: `make gate BASE=<phase start>`

---

## Phase 5: Arrays are copied

> **Reasoning**: xhigh — a visible language change with a cost on the 68000

### Step 5.1: Specification tests

**Reference**: 07 §Arrays, §Specification tests that change · AR-07 to AR-09, AR-13

- [x] 5.1.1 [spec-author] Write ST-40 to ST-48 (gh:123) — `compiler/tests/array_copies_spec_test.rs` ✅ (completed: 2026-12-28 13:00)
- [x] 5.1.2 [spec-author] Correct the tests the owner named (AR-07, AR-33) — the files in 07 ✅ (completed: 2026-12-28 13:00)
- [x] 5.1.3 Run them and record the red result — `05-findings.md` ✅ (completed: 2026-12-28 13:00)

### Step 5.2: Implementation

**Reference**: 03-04

- [x] 5.2.1 The answer per function: what changes the parameter, what writes other memory — `ir/actions/array_copies.rs` ✅ (completed: 2026-12-28 13:00)
- [x] 5.2.2 The record in the plan and the boundary lists — `clc-ir` `plan.rs`, `build/plan.rs`, `offered.txt`, `refused.rs` ✅ (completed: 2026-12-28 13:00)
- [x] 5.2.3 The copy at entry — `codegen/function/entry.rs` ✅ (completed: 2026-12-28 13:00)
- [x] 5.2.4 `E10030` for a returned view of a changed parameter — `own/` (the view return check) ✅ (completed: 2026-12-28 13:00)
- [x] 5.2.5 The verifier's own derivation, with seeded defects — `ir/verify/` ✅ (completed: 2026-12-28 13:00)
- [x] 5.2.6 Run ST-40 to ST-48 green — `05-findings.md` ✅ (completed: 2026-12-28 13:00)

### Step 5.3: Hardening

- [x] 5.3.1 The generator's `arrays` family; implementation tests — `tools/fuzz/model.py`, `compiler/tests/array_copies_impl_test.rs` ✅ (completed: 2026-12-28 13:16)
- [x] 5.3.2 Measure instructions, size, stack and compile time (AR-26, AR-27) — `05-findings.md` ✅ (completed: 2026-12-28 13:17)
- [x] 5.3.3 **Breaking** entry, C guide, ownership page, limitation pages; close the issue — `CHANGELOG.md`, `docs/c-to-clorraine.md`, `site/language/` ✅ (completed: 2026-12-29 11:36)
- [x] 5.3.4 Phase gate; correctness, memory-safety, emission, semantics and Amiga reviews — `05-findings.md` ✅ (completed: 2026-12-29 11:36)

**Verify (gate)**: `make gate BASE=<phase start>`

---

## Phase 6: Names, numbers, texts, initialization

> **Reasoning**: medium — six small, separate changes

### Step 6.1: Specification tests

**Reference**: 07 §Names, numbers, texts, initialization

- [ ] 6.1.1 [spec-author] Write ST-50 to ST-57; change the enum test of AR-13 (gh:148, gh:342, gh:111, gh:348, gh:347, gh:377) — `compiler/tests/names_and_numbers_spec_test.rs`
- [ ] 6.1.2 Run them and record the red result — `05-findings.md`

### Step 6.2: Implementation

**Reference**: 03-05

- [ ] 6.2.1 The division check (gh:342, gh:111) — `own/lower/checks.rs`, `ir/actions/checks.rs`
- [ ] 6.2.2 The prefix of the compiler's own calls (gh:348) — `own/statements.rs`, `own/call.rs`, `ir/resolutions.rs`, `codegen/expr/calls.rs`
- [ ] 6.2.3 `E11101` for types of one name (gh:148) — `sema/mod.rs`, `types/table.rs`
- [ ] 6.2.4 Initialization order of called lambdas; the sentence in spec 10 (gh:377) — `init_graph.rs`, `spec/10-modules.md`
- [ ] 6.2.5 Bytes in string literals, `cl_str_bytes`; the sentence in spec 01 (gh:347) — `clc-ir` `graph.rs`, `own/lower/`, `codegen/expr.rs`, `codegen/program/prelude.rs`, `spec/01-lexical.md`
- [ ] 6.2.6 Run ST-50 to ST-57 green — `05-findings.md`

### Step 6.3: Hardening

- [ ] 6.3.1 The generator's `division` family; implementation tests and moved pins — `tools/fuzz/model.py`, `compiler/tests/names_and_numbers_impl_test.rs`
- [ ] 6.3.2 Limitation pages, **Breaking** entry for types of one name, changelog; close the issues, narrow #148 — `docs/`, `site/`, `CHANGELOG.md`
- [ ] 6.3.3 Phase gate; correctness, memory-safety, emission and semantics reviews — `05-findings.md`

**Verify (gate)**: `make gate BASE=<phase start>`

---

## Phase 7: Close-out

> **Reasoning**: high — whole-plan evidence

- [ ] 7.1.1 `make bench`, `make bench-compare`, `make bench-compile`; compare with 1.3.3 — `05-findings.md`
- [ ] 7.1.2 Generator over 20,000 functions per family, release and debug; compare all test programs with v1.5.0 — `05-findings.md`
- [ ] 7.1.3 Whole-plan review; reconcile findings — `05-findings.md`
- [ ] 7.1.4 `make asan` and `make verify`; the acceptance matrix — `05-findings.md`
- [ ] 7.1.5 Issues, roadmap, release index; remove scratch and the prototype branch; mark the plan complete — `plans/00-roadmap.md`, `plans/v1.5.0-release/00-index.md`

**Verify (gate)**: `make verify`

---

## Dependencies

```
1 generator → 2 skipped operands → 3 order → 4 pointers → 5 arrays → 6 names, numbers, texts → 7 close-out
```

Phases 4 and 6 need only phase 1; they run after phase 3 so that one tree is measured at a time.

---

## Success Criteria

1. ✅ All phases completed and every phase gate green
2. ✅ The acceptance criteria of [01](01-requirements.md) are evidenced in `05-findings.md`
3. ✅ No warnings, no dead code: the four lists of shapes and the unread predicates are gone
4. ✅ Memory safety: sanitizers and the verifier's seeded defects pass; no new input or dependency
5. ✅ Documentation updated in the phase that changed it
6. ✅ No open critical or major finding
