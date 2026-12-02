# Execution Plan: Deep type walks

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-02 02:15
> **Progress**: 0/60 tasks (0%)
> **CodeOps Artifact Schema**: 1

## Overview

Seven phases replace the compiler's recursive type walks with exact, linear, stack-bounded answers
([00](00-index.md), [01](01-requirements.md)). Each phase is spec tests → red → implement →
green → pins and docs → gate and reviews → commit. ST cases are assigned to the phase in which they
turn green; a timed shape that needs several phases is written in the last of them.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---|
| 1 | Sizes and layout (#170, E11202, W10004) | 10 |
| 2 | Facts engine, duplicability (#161), by-value cycles (E10228) | 9 |
| 3 | Type-stage facts (#168, overlays, Box rules) | 7 |
| 4 | Ownership-stage facts (borrow predicates, raw-pointer search, view carriers) | 8 |
| 5 | Emitter facts (#162) | 8 |
| 6 | Drop helpers | 9 |
| 7 | Bounds, docs, plan gate, close-out | 9 |

**Total: 60 tasks across 7 phases**

> **⚠️ EXECUTION RULE — APPLIES TO EVERY AGENT EXECUTING THIS PLAN:**
>
> The task checkboxes in the phase sections below are the **single source of truth** for
> progress. Every task line appears exactly once in this document. The executing agent MUST:
>
> 1. **On implementation:** mark the task `[~]` with a timestamp —
>    `- [~] 1.1.1 Task description ⏳ (implemented: YYYY-MM-DD HH:MM)`
> 2. **On verify pass:** promote it to `[x]` —
>    `- [x] 1.1.1 Task description ✅ (completed: YYYY-MM-DD HH:MM)`
> 3. **Update the Progress header** and the Last Updated stamp after EVERY task. Only `[x]` counts.
> 4. **Resume** at the first `[~]` task, else the first `[ ]` task.
> 5. **On blocker:** mark the task `[!]` and append `Blocked: <short reason>`.
>
> Timestamps come from `date '+%Y-%m-%d %H:%M'` — never invented.

**Task verify**: `make -C docker exec CMD="cargo test --test deep_type_walks_spec_test --test deep_type_walks_impl_test --test compile_fail_spec_test --test stage_spec_test"` plus the suites a task names (03-07 §Gates)
**Task verify evidence**: 59 tests observed in `compile_fail_spec_test` + `stage_spec_test`, 2026-12-02 (the two `deep_type_walks` suites are created in 1.1.1 and 1.3.1)
**Verify (gate)**: `make check && make asan` and the base/head emitted-C diff (four profiles) per phase; from Phase 6 also `make drop-helpers`; `make verify` as the plan gate (AR-4)

---

## Phase 1: Sizes and layout

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: high — reorders the type-table build; layouts must stay byte-identical

### Step 1.1: Specification tests

**Reference**: [03-01](03-01-sizes-and-layout.md) · AR-8, AR-13, AR-16, AR-23, AR-28

- [ ] 1.1.1 [spec-author] Spec amendments for E11202 (`spec/14-diagnostics.md` §11 row; one sentence in `spec/15-profiles.md`); golden `spec/tests/compile-fail/E11202_type_too_large.clo`; registry consumers (`ASSERTED_CODES`, `UNACCEPTABLE_CODES`, the two registry counts 119 → 120); create `compiler/tests/deep_type_walks_spec_test.rs` with the 07 §Fixtures helpers and ST-20..ST-31, ST-59, ST-61
- [ ] 1.1.2 Red phase: run the Phase 1 cases on the base; record which fail and why (ST-31 n = 2 is a guard)

### Step 1.2: Implementation

**Reference**: 03-01 §Proposed Changes 1-7

- [ ] 1.2.1 Pending extents in two-step field resolution, and the size graph (structs, enums, the constants extents read) — `compiler/src/types/table.rs`
- [ ] 1.2.2 The iterative component pass in reverse topological order, resolving extents with `ConstFolder::for_extents` against finished sizes and recording packed and ABI sizes (`resolve_sizes` replaces `resolve_constant_extents`) — `compiler/src/types/table.rs`, `compiler/src/consts/mod.rs`
- [ ] 1.2.3 Size queries read recorded sizes; instance sizes by iterative post-order with the post-build cache; delete `size_of_at`'s and `AbiLayout`'s depth cutoffs — `compiler/src/types/{table,layout}.rs`
- [ ] 1.2.4 E11202: `too_large` recording and the sema reports at AR-28's sites; enum backing stored unknown on E10211 (AR-23) — `compiler/src/types/table.rs`, `compiler/src/sema/items.rs`
- [ ] 1.2.5 W10004 uses exact sizes and skips only an unknown local — `compiler/src/codegen/function.rs`
- [ ] 1.2.6 Green phase: ST-20..ST-31, ST-59, ST-61 pass; the workspace suite passes

### Step 1.3: Implementation tests, docs, gate

- [ ] 1.3.1 Create `compiler/tests/deep_type_walks_impl_test.rs`: recorded `size_of`/`abi_size_of`/`abi_align_of` of every corpus, example, benchmark, and stdlib type equal the base values; component order pin; W10004 with one unknown local; docs: CHANGELOG (#170, E11202, W10004), known limitations (docs and site) re-evaluated
- [ ] 1.3.2 Phase gate (`make check`, `make asan`, emission diff: empty), reviews per 03-07, fix findings, commit and push (git-commit skill in push mode)

---

## Phase 2: Facts engine, duplicability, by-value cycles

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: xhigh — new engine; memory-safety fix; an intended emitted-signature change

### Step 2.1: Specification tests

**Reference**: [03-02](03-02-facts-engine.md) · AR-6, AR-11, AR-18, AR-20, AR-27

- [ ] 2.1.1 [spec-author] Spec amendments for E10228 (`spec/07-structs.md` §10 rule STR-26; `spec/14-diagnostics.md` §5 row); golden `E10228_struct_contains_itself.clo`; registry consumers (counts 120 → 121); ST-1..ST-9, ST-32..ST-37, ST-60
- [ ] 2.1.2 Red phase: record results (ST-1, ST-4..ST-6 at their lowest n, ST-8, ST-36 are guards)

### Step 2.2: Implementation

**Reference**: 03-02 §Proposed Changes

- [ ] 2.2.1 Engine graph: the declaration graph and the iterative Tarjan pass in table order — `compiler/src/types/facts.rs`, `compiler/src/types/facts/graph.rs`
- [ ] 2.2.2 Engine summaries: fact definitions, the per-component fixpoint, the concrete fold, post-build caches, the test-only work counter — `compiler/src/types/facts/{summary,defs}.rs`
- [ ] 2.2.3 Duplicability from the engine (`owns-move-only`); delete `duplicable_at`; keep the old walk as a test-only reference — `compiler/src/types/table.rs`
- [ ] 2.2.4 By-value cycles: E10228 and E10305, one per cycle, at AR-11's site with the hop path; `embeds_by_value` and its per-field memo deleted — `compiler/src/types/facts/cycles.rs`, `compiler/src/sema/items.rs`
- [ ] 2.2.5 Green phase: ST-1..ST-9, ST-32..ST-37, ST-60 pass; the workspace suite passes

### Step 2.3: Implementation tests, docs, gate

- [ ] 2.3.1 Pins: old-vs-new duplicability over every corpus, example, benchmark, and stdlib type; summary unit tests (chains, diamonds, `Box` cycles, polymorphic recursion); counters linear; the `borrow` pointer signature at 31/32/40; replace the inverted test at `types/table.rs:1229-1246` and the stale "depth-limited" docs; docs: CHANGELOG (#161, E10228, the signature change), known limitations (#161 row removed, docs and site)
- [ ] 2.3.2 Phase gate (emission diff: empty except the pinned signature change, none expected in the corpus), reviews per 03-07 (with the `spec/17` ABI lens), fix findings, commit and push

---

## Phase 3: Type-stage facts

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: high — diagnostics must keep their sites, counts, and messages

### Step 3.1: Specification tests

**Reference**: [03-03](03-03-type-stage-facts.md) · AR-6, AR-12, AR-21

- [ ] 3.1.1 [spec-author] ST-38..ST-45
- [ ] 3.1.2 Red phase: record results (ST-43 and ST-44 at n = 31 are guards)

### Step 3.2: Implementation

- [ ] 3.2.1 `reaches-overlay` fact with its witness; `TypeTable::overlay_reached`; `Checker::overlay_reached` and `overlay_reached_type` deleted — `compiler/src/types/facts/defs.rs`, `compiler/src/sema/mod.rs`, `compiler/src/types/mod.rs`
- [ ] 3.2.2 `box-rule` fact in today's violation order; `box_rule_violation` on the engine (type stage and `own.rs:599-660`) — `compiler/src/types/mod.rs`, `compiler/src/sema/items.rs`, `compiler/src/own.rs`
- [ ] 3.2.3 Green phase: ST-38..ST-45 pass; the workspace suite passes

### Step 3.3: Implementation tests, docs, gate

- [ ] 3.3.1 Pins: overlay witnesses of corpus overlay types; `box-rule` order; counters bounded on `tree2` and `tree4`; old-vs-new answers over corpus types; docs: CHANGELOG (#168, polymorphic hangs, deep overlays), known limitations (docs and site)
- [ ] 3.3.2 Phase gate (emission diff: empty), reviews per 03-07, fix findings, commit and push

---

## Phase 4: Ownership-stage facts

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: xhigh — owner lifetimes change past the old cutoffs

### Step 4.1: Specification tests

**Reference**: [03-04](03-04-ownership-facts.md) · AR-9, AR-10, AR-21

- [ ] 4.1.1 [spec-author] ST-46..ST-49
- [ ] 4.1.2 Red phase: record results (any case already equal at both depths is a guard)

### Step 4.2: Implementation

- [ ] 4.2.1 Audit every `fields` closure passed to the borrow predicates (`own/statement_owners.rs:243,467`, `own/program.rs:1238`, `codegen/program.rs:1227`) and record that each is the table's substituted fields; move `is_lend_capable`, `can_hold_view`, `can_hold_pointer` onto the engine; delete `LEND_CAPABLE_DEPTH`, the `Memo`, and the comment at `borrow.rs:131-135` — `compiler/src/borrow.rs`, callers
- [ ] 4.2.2 `holds_raw_pointer` on the engine; delete `RAW_SEARCH_DEPTH` — `compiler/src/own/statement_owners.rs`
- [ ] 4.2.3 `may_carry_view`, `has_owned_viewable_storage`, `may_view_from_storage` on the engine — `compiler/src/own/{lower,call_check}.rs`
- [ ] 4.2.4 Green phase: ST-46..ST-49 pass; the workspace suite passes

### Step 4.3: Implementation tests, docs, gate

- [ ] 4.3.1 Pins: old-vs-new answers over corpus types; the borrow module's tests carried over; deep `Box` lists; docs: CHANGELOG, known limitations (the borrow-cutoff row removed, docs and site)
- [ ] 4.3.2 Phase gate (emission diff: empty for the corpus; any difference explained by AR-9/AR-10 and pinned), reviews per 03-07, fix findings, commit and push

---

## Phase 5: Emitter facts

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: high — store-order decisions must stay byte-identical

### Step 5.1: Specification tests

**Reference**: [03-05](03-05-emitter-facts.md) · AR-6, AR-19, AR-21

- [ ] 5.1.1 [spec-author] ST-50..ST-54, ST-10, ST-12
- [ ] 5.1.2 Red phase: record results

### Step 5.2: Implementation

- [ ] 5.2.1 `holds-handle`, `viewable`, `reaches-storage(views)` facts keyed by the substituted type; the three codegen walks become lookups — `compiler/src/codegen/function.rs`, `compiler/src/types/facts/defs.rs`
- [ ] 5.2.2 `stores_view_storage` fact over declared fields — `compiler/src/codegen/program.rs`
- [ ] 5.2.3 `needs_drop` and `emits_drop` from the engine; merge with `owns_drop` only if the diff and a unit comparison show them identical — `compiler/src/codegen/drop.rs`, `compiler/src/own.rs`
- [ ] 5.2.4 Green phase: ST-50..ST-54, ST-10, ST-12 pass; the workspace suite passes

### Step 5.3: Implementation tests, docs, gate

- [ ] 5.3.1 Pins: old-vs-new answers per `views` value; substituted keys across two instances; counters linear in `W^n`; remove the test-only reference walks (Phases 2-5); docs: CHANGELOG (#162), known limitations (#162 row removed, docs and site)
- [ ] 5.3.2 Phase gate (emission diff: empty), reviews per 03-07, fix findings, commit and push

---

## Phase 6: Drop helpers

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: high — a new emission path, byte-identical for existing programs

### Step 6.1: Specification tests

**Reference**: [03-06](03-06-drop-helpers.md) · AR-7, AR-21, AR-22

- [ ] 6.1.1 [spec-author] ST-55..ST-58, ST-11, ST-13, ST-14
- [ ] 6.1.2 Red phase: record results

### Step 6.2: Implementation

- [ ] 6.2.1 The cost fold (`leaves`, `depth`) on the engine; measure and record K and D in 03-06 (the smallest values with an empty emission diff on all four profiles and every line under 4,095 characters) — `compiler/src/types/facts/defs.rs`, `plans/deep-type-walks/03-06-drop-helpers.md`
- [ ] 6.2.2 Helper emission (`static inline void cl_drop__{key}`), name reservation, the expression form — `compiler/src/codegen/{drop,program}.rs`
- [ ] 6.2.3 Fixed-array drop loops above the threshold — `compiler/src/codegen/drop.rs`
- [ ] 6.2.4 The forced switch (`CLORRAINE_FORCE_DROP_HELPERS=1`) and the `make drop-helpers` leg (run, corpus, run-fault, fuzz-smoke under ASan; `corpus-amiga` and `run-fault-amiga` on hosted-amiga and hosted-amiga-13), added to `make verify`; AGENTS.md command table — `compiler/src/codegen/drop.rs`, `Makefile`, `AGENTS.md`
- [ ] 6.2.5 Green phase: ST-55..ST-58, ST-11, ST-13, ST-14 pass; `make drop-helpers` passes

### Step 6.3: Implementation tests, docs, gate

- [ ] 6.3.1 Pins: helper text for a small type in forced mode; loop form; E11101 on an `ffi` declaration that spells an emitted helper; the expression form's `None` cases; forced-mode stdout identical to normal mode for the run goldens; docs: CHANGELOG (drop-code size), known limitations (a helper-name row beside the `Box` helper row; docs and site)
- [ ] 6.3.2 Phase gate (`make check`, `make asan`, `make drop-helpers`, emission diff: empty), reviews per 03-07, fix findings, commit and push

---

## Phase 7: Bounds, docs, plan gate, close-out

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: medium — tests, measurement, and docs

### Step 7.1: Specification tests

**Reference**: [03-07](03-07-bounds-docs-gates.md) · AR-14, AR-15, AR-25

- [ ] 7.1.1 [spec-author] ST-15
- [ ] 7.1.2 Red phase: record the result on the Phase 6 head (it may already pass)

### Step 7.2: Implementation

- [ ] 7.2.1 Extend the quarter-stack margin test with the 03-07 shapes — `compiler/tests/front_end_limits_impl_test.rs`
- [ ] 7.2.2 `bench-compile` shapes (a 5,000-struct chain, `diamond(20)`, `W^64<String>`, `tree2`) — `tools/perf/compile_time.py`; run `make bench-compile` and record peak RSS and times in 03-07
- [ ] 7.2.3 Green phase: ST-15 and the margin test pass

### Step 7.3: Docs, plan gate, close-out

- [ ] 7.3.1 Final docs pass: CHANGELOG (Changed/Fixed per AR-25), `docs/known-limitations.md` (§23 stack statement restated, §24 rows gone), `site/guide/known-limitations.md`, AGENTS.md layout row for `types/facts`; nothing stale
- [ ] 7.3.2 Plan gate: `make verify` (includes `make drop-helpers`)
- [ ] 7.3.3 Close-out, once the phase commits are on `origin/main`, with the owner's approval (03-07 §Issue close-out): roadmap rows and index status Done; close #161, #162, #168, #170 citing commits; comment on #147
- [ ] 7.3.4 Post-completion project re-analysis (exec-plan skill)

**Verify (gate)**: `make verify`

---

## Dependencies

```
Phase 1 (sizes in dependency order)
    ↓
Phase 2 (engine, duplicability)  ← needs exact sizes for cycle marking
    ↓
Phase 3 (type-stage facts)  ← uses the engine
    ↓
Phase 4 (ownership facts)
    ↓
Phase 5 (emitter facts)  ← removes the reference walks
    ↓
Phase 6 (drop helpers)  ← the cost fold uses the engine
    ↓
Phase 7 (bounds, docs, plan gate)
```

---

## Success Criteria

**Feature is complete when:**

1. ✅ All phases completed
2. ✅ `make verify` passing, including `make drop-helpers`
3. ✅ No warnings or errors in the strict host and m68k legs
4. ✅ No dead code: the old walks, cutoffs, memos, and reference implementations removed
5. ✅ No accepted program leaks or frees twice because of depth; no source hangs or overflows the compiler through a type walk
6. ✅ Documentation updated in each phase's commit
7. ✅ Each phase reviewed per 03-07
8. ✅ Post-completion project re-analysis (exec-plan skill)
