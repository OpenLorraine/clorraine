# Execution Plan: Deep type walks

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-03 07:23
> **Progress**: 60/60 tasks (100%)
> **CodeOps Artifact Schema**: 1

## Overview

Seven phases replace the compiler's recursive type walks with exact, linear, stack-bounded answers
([00](00-index.md), [01](01-requirements.md)). Each phase is spec tests → red → implement →
green → pins and docs → gate and reviews → commit. ST cases are assigned to the phase in which they
turn green; a timed shape that needs several phases is written in the last of them. Guards (07
§Guards) pass before and after.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---|
| 1 | Sizes and layout (#170, E11202, W10004), the by-value fact | 10 |
| 2 | Facts engine, duplicability (#161), by-value cycles (E10228), growth (E10305) | 9 |
| 3 | Type-stage facts (#168, overlays, Box rules) | 7 |
| 4 | Ownership-stage facts (borrow predicates, raw-pointer search, view carriers) | 8 |
| 5 | Emitter facts (#162) | 8 |
| 6 | Drop helpers and struct order (#171) | 10 |
| 7 | Bounds, docs, plan gate, close-out | 8 |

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

**Task verify**: `make -C docker exec CMD="cargo test --test deep_type_walks_spec_test --test deep_type_walks_impl_test --test compile_fail_spec_test --test stage_spec_test"` plus the suites a task names (03-07 §Gates); both `deep_type_walks` suites exist from task 1.1.1
**Task verify evidence**: 59 tests observed in `compile_fail_spec_test` + `stage_spec_test`, 2026-12-02
**Verify (gate)**: `make check && make asan` and the base/head emitted-C diff over the emission set (01 §Compatibility) per phase; from Phase 6 also `make drop-helpers`; `make verify` as the plan gate (AR-4)

---

## Phase 1: Sizes and layout

> **Phase baseline tree**: 74060efd14cc21650b86e2ae42d0165a5e836ece (base commit 86e075c0; scope mode: strict)
> **Reasoning**: high — reorders the type-table build; layouts must stay byte-identical

### Step 1.1: Specification tests

**Reference**: [03-01](03-01-sizes-and-layout.md) · AR-8, AR-13, AR-16, AR-23, AR-28, AR-30

- [x] 1.1.1 [spec-author] Spec amendments for E11202 at 2^31 − 1 bytes (`spec/14-diagnostics.md` §11 row; `spec/15-profiles.md` target-size sentence, a rule row, and the §5 table row; `site/language/profiles.md`'s diagnostics list); golden `spec/tests/compile-fail/E11202_type_too_large.clo` (ST-61); registry consumers (`ASSERTED_CODES`, `UNACCEPTABLE_CODES`, the two registry counts 119 → 120); create `compiler/tests/deep_type_walks_spec_test.rs` with the 07 §Fixtures helpers (the widened `Tok` fixture, builders, the `RDC_ASAN` convention, profile skips, `LONG_CHAIN_TIMEOUT`) and ST-20..ST-31, ST-59, ST-64, ST-69; create an empty `compiler/tests/deep_type_walks_impl_test.rs` ✅ (completed: 2026-12-02 10:45)
- [x] 1.1.2 Red phase: run the Phase 1 cases on the base (each later phase's red phase runs on the previous phase's head); record which fail and why (guards: ST-25, ST-27, ST-30, ST-31 at n = 2, ST-64; ST-23 reports E10226 today); record the emission set (01 §Compatibility) and, from the baseline tree, the base size table (07 §Old-vs-new comparisons) ✅ (completed: 2026-12-02 10:45)
  - Red (on 86e075c0): ST-20 (`4 12`), ST-21 and ST-22 (the C build rejects an extent too small), ST-23 (E10226), ST-24 (E10224 past the cutoff), ST-26, ST-28, ST-29 (accepted), ST-31 at n = 31 (no W10004), ST-69 (signature: false `E10200 ... 'u8[0]'`), ST-61 (golden accepted).
  - Guards pass: ST-25, ST-27, ST-30, ST-31 at n = 2, ST-64. ST-59 passes before implementation because `--explain` reads the registry row 1.1.1 added to spec 14.
  - Emission set: 196 (profile, program) pairs, [emission-set.txt](emission-set.txt). Base size table: `compiler/tests/fixtures/deep_type_walks/base-sizes.txt` (154 rows: the emission set plus two layout zoos, both layouts).
  - Observed: the base hangs on `struct Node { s: String; next: Box<Node>?; kids: Array<Node>; }` (the `Box` rule follows `raw` pointees, so it fans out like #168); Phase 3 covers it.

### Step 1.2: Implementation

**Reference**: 03-01 §Proposed Changes 1-9

- [x] 1.2.1 Pending extents in struct fields and module `let`/`const` types; the declaration graph, the shared iterative SCC routine, the worklist, and the by-value fact with argument mappings — `compiler/src/types/table.rs`, `compiler/src/types/facts.rs`, `compiler/src/types/facts/graph.rs` ✅ (completed: 2026-12-02 10:57)
- [x] 1.2.2 The size graph (struct, pending-extent, global, `const`, and enum nodes; substitution-aware edges) and the component pass in reverse topological order, resolving extents and enum member values with `ConstFolder::for_extents` against finished sizes and recording packed and ABI sizes (`resolve_sizes` replaces `resolve_constant_extents`); function signatures resolved afterwards — `compiler/src/types/table.rs`, `compiler/src/consts/mod.rs` ✅ (completed: 2026-12-02 10:57)
- [x] 1.2.3 Size queries read recorded sizes; instance sizes by explicit-stack post-order with the known-answer cache, the cyclic-component and budget rules, and the build-time assertion; delete `size_of_at`'s and `AbiLayout`'s depth cutoffs — `compiler/src/types/{table,layout}.rs` ✅ (completed: 2026-12-02 10:57)
- [x] 1.2.4 E11202 above 2^31 − 1 bytes: `too_large` recording and the sema reports at AR-28's sites; enum backing stored unknown on E10211 (AR-23) — `compiler/src/types/table.rs`, `compiler/src/sema/items.rs` ✅ (completed: 2026-12-02 10:57)
- [x] 1.2.5 W10004 uses exact sizes and skips only an unknown local — `compiler/src/codegen/function.rs` ✅ (completed: 2026-12-02 10:57)
- [x] 1.2.6 Green phase: ST-20..ST-31, ST-59, ST-61, ST-64, ST-69 pass; the workspace suite passes ✅ (completed: 2026-12-02 10:57) — emission diff empty (C and diagnostics, 196 pairs)

### Step 1.3: Implementation tests, docs, gate

- [x] 1.3.1 Pins: sizes, alignments, and offsets against the base size table; component order; the by-value fact on small graphs (a type argument held and not held by value, `Array<T>`, `raw`, `Box`); W10004 with one unknown local; the build-time cache assertion; docs: CHANGELOG (#170 for fields, globals, enum members, and signatures; E11202; the E10226 → E10224 change; W10004), known limitations (the #170 and #172 rows removed; the #174 row narrowed (deep `sizeof`); a row for the per-query instance budget of a `sizeof`; docs and site) re-evaluated ✅ (completed: 2026-12-02 11:29)
- [x] 1.3.2 Phase gate (`make check`, `make asan`, emission diff: empty), reviews per 03-07 (correctness, memory-safety, emission-integrity, semantics), fix findings, commit and push (git-commit skill in push mode) ✅ (completed: 2026-12-02 13:17) — gate: `make check`, `make asan`, emission diff empty; reviews: 1 critical, 3+3 major, 6 minor, all fixed ([05-findings](05-findings.md), AR-31); one re-review; issues #176–#181 filed

---

## Phase 2: Facts engine, duplicability, by-value cycles

> **Phase baseline tree**: eb9774884b7993425c42143aedfe88ff3b92ebd5 (head c350970f; scope mode: strict)
> **Reasoning**: xhigh — new engine; memory-safety fix; an intended emitted-signature change

### Step 2.1: Specification tests

**Reference**: [03-02](03-02-facts-engine.md) · AR-6, AR-11, AR-18, AR-20, AR-27

- [x] 2.1.1 [spec-author] Spec amendments for E10228 (`spec/07-structs.md` §10 rule STR-26, its opening sentence unchanged (#175), and the §11 table row; `spec/14-diagnostics.md` §5 row); golden `E10228_struct_contains_itself.clo` (ST-60); registry consumers (counts 120 → 121); ST-1..ST-5, ST-6a, ST-7..ST-9, ST-32..ST-35, ST-36a, ST-37, ST-60, ST-62, ST-63, ST-65, ST-66, ST-67a, ST-73, ST-74 ✅ (completed: 2026-12-02 13:23)
- [x] 2.1.2 Red phase: record results (guards: ST-1; ST-4 and ST-6a at n = 31; ST-5 at n = 15; ST-7's chain-31 cells; ST-8; ST-36a; ST-74 at n = 3; the frozen `should_report_a_declaration_chain_that_doubles`) ✅ (completed: 2026-12-02 13:23)
  - Red (on c350970f): ST-2, ST-3 (`allocs 1 frees 0`), ST-4 at 32+ (accepted), ST-5 at 16 (accepted), ST-6a at 33 (no answer within 10 s), ST-7 (deep cells leak), ST-9 (by-value prototype at 40), ST-32..ST-35, ST-62, ST-63, ST-65, ST-66, ST-73 (E10305 once per member), ST-60 (golden reports E10305), ST-67a (`xchain(24)` no answer within 10 s), ST-74 at 40 (accepted).
  - Guards pass: ST-1, ST-4 at 31, ST-5 at 15, ST-6a at 31, ST-8, ST-36a, ST-74 at 3, and the frozen `should_report_a_declaration_chain_that_doubles`. ST-37 passes before implementation because `--explain` reads the registry row 2.1.1 added.
  - ST-7: the depth-31 cells of six containers are guards; the `array` (`S31[2]`) and `field` (`H { s: S31; }`) cells already leak on the base, because the container adds the 32nd level, so they are not guards (all 40 depth-31 programs were checked valid).

### Step 2.2: Implementation

**Reference**: 03-02 §Proposed Changes

- [x] 2.2.1 Engine summaries: fact definitions, `(fact, parameter)` dependencies, the worklist fixpoint over reverse edges, the concrete fold, post-build caches, the test-only counter on `TypeFacts` — `compiler/src/types/facts/{summary,defs}.rs` ✅ (completed: 2026-12-02 13:42)
- [x] 2.2.2 Report-time witnesses: the explicit-stack search in today's order, the visited set, the instance-cap skip, the `first` fallback — `compiler/src/types/facts/witness.rs` ✅ (completed: 2026-12-02 13:42)
- [x] 2.2.3 Duplicability from the engine (`owns-move-only`); move `duplicable_at` into the `#[cfg(test)]` reference module and delete it from the table; E11106 and the hook-callback ABI check follow the exact answer — `compiler/src/types/table.rs`, `compiler/src/types/facts/reference.rs` ✅ (completed: 2026-12-02 13:42)
- [x] 2.2.4 By-value cycles from the by-value fact: E10228 or E10305 by the expansion graph, one per cycle, at 03-02's site with the hop path; the growth check with today's 32-step reporting window (FR-13); `embeds_by_value` and its memo moved to the reference module and deleted from sema; the user-`Box` cycle test updated to E10228 — `compiler/src/types/facts/cycles.rs`, `compiler/src/sema/items.rs`, `compiler/tests/v1_language_impl_test.rs` ✅ (completed: 2026-12-02 13:42)
- [x] 2.2.5 Green phase: the Phase 2 cases of 2.1.1 pass; the workspace suite passes ✅ (completed: 2026-12-02 13:42) — 37/37 spec cases, workspace green, emission diff empty

### Step 2.3: Implementation tests, docs, gate

- [x] 2.3.1 Pins: the old-vs-new comparison (07 §Old-vs-new comparisons) for duplicability and the cycle check; summary unit tests (chains, diamonds, `Box` cycles, rings, polymorphic recursion, type arguments held and not held by value); the worklist on a 20,000-struct ring; counters linear; the expansion-graph classification; the `borrow` pointer signature at 31/32/40; the hand-built table tests rebuilt from source; replace the inverted test at `types/table.rs:1229-1246` and the stale "depth-limited" docs; docs: CHANGELOG (#161, E10228, the E11106 and hook-ABI rejections, the signature change, the cycle-through-argument code change), known limitations (#161 and #173 rows and the §23 sentence on #173 removed; the #174 row narrowed (branching chains); docs and site) ✅ (completed: 2026-12-02 14:17)
- [x] 2.3.2 Phase gate (emission diff: empty except the pinned signature change, none expected in the emission set), reviews per 03-07 (with the `spec/17` ABI lens), fix findings, commit and push ✅ (completed: 2026-12-02 16:01) — gate: `make check` (173 suites), `make asan` (41 suites), emission diff empty; reviews: correctness 1 major + 2 minor, semantics 4 minor, memory-safety and emission-integrity clean, fix re-review 2 minor; all fixed or ruled ([05-findings](05-findings.md), AR-32..AR-34); #182 (STR-26 wording) is the owner's question; pre-existing #183, #184 filed; PE-301 (a Phase 1 compile-time regression) scheduled into Phase 3

---

## Phase 3: Type-stage facts

> **Phase baseline tree**: 70240da8be08208a9bfcf0ce2d71635b14bb8724 (head 53a689ca; scope mode: strict)
> **Reasoning**: high — diagnostics must keep their sites, counts, and messages

### Step 3.1: Specification tests

**Reference**: [03-03](03-03-type-stage-facts.md) · AR-6, AR-12, AR-21

- [x] 3.1.1 [spec-author] ST-38..ST-45, ST-36b, ST-70, ST-71 ✅ (completed: 2026-12-02 16:04) — 11 cases; ST-38 also covers `struct A { f: func(A): A; b: Box<A>?; v: i32; }` (the #168 comment); PE-301 pinned in `deep_type_walks_impl_test` (1,000-level wrapping chain within 10 s of CPU)
- [x] 3.1.2 Red phase: record results (guards: ST-43; ST-44 at n = 31; ST-45; ST-70; ST-71's (a), (b) at n = 3, and (c) at n = 3) ✅ (completed: 2026-12-02 16:04)
  - Red (on 53a689ca): ST-38 (tree2 and the `func(A): A` node), ST-39, ST-40, ST-41/ST-42 and ST-36b do not finish within 10 s of CPU; ST-44 at 40 (accepted); ST-71 (b) at 40 (accepted) and (c) at 40 (instances past the cutoff unreported); the PE-301 pin does not finish within 10 s of CPU.
  - Guards pass: ST-43, ST-44 at 31 (all three programs), ST-45, ST-70, ST-71 (a), (b) at 3, (c) at 3.

### Step 3.2: Implementation

- [x] 3.2.1 Element facts (non-static view, closure) and `reaches-overlay` (every array element, fixed and slice) with its report-time witness; `TypeTable::overlay_reached`; move `Checker::overlay_reached` and `overlay_reached_type` to the reference module and delete them — `compiler/src/types/facts/{defs,witness}.rs`, `compiler/src/sema/mod.rs`, `compiler/src/types/mod.rs` ✅ (completed: 2026-12-02 16:12) — `reaches-overlay`, `non-static-view`, `contains-closure` facts in `defs.rs` (overlay declarations recorded in the engine); `TypeTable::overlay_reached` from the report-time witness; the old walks are in `reference.rs`
- [x] 3.2.2 `box-rule` fact with cross-fact dependencies, today's order and messages; `box_rule_violation` on the engine (type stage and `own.rs:599-660`); the old walker moved to the reference module — `compiler/src/types/mod.rs`, `compiler/src/sema/items.rs`, `compiler/src/own.rs` ✅ (completed: 2026-12-02 16:12) — `box-rule` fact; `box_rule_violation` reports at the `Box` whose element fails, in the old order (E10227, E10207 with the overlay witness, E10306 with the element's display); PE-301 fixed in `struct_measure` (an instance that holds a type parameter inline is not measured): the 1,000-level wrapping chain takes 1.20 s of CPU (base 1.66 s), 2,000 levels 2.45 s
- [x] 3.2.3 Green phase: ST-38..ST-45, ST-36b, ST-70, ST-71 pass; the workspace suite passes ✅ (completed: 2026-12-02 16:45) — the workspace suite passes (`make check`: 173 suites); `make asan` 41 suites; emission diff empty

### Step 3.3: Implementation tests, docs, gate

- [x] 3.3.1 Pins: overlay witnesses of corpus overlay types and of `Q<Ov2>`; `box-rule` order and messages, including E10306's element display; counters bounded on `tree2` and `tree4`; old-vs-new answers and witnesses; docs: CHANGELOG (#168, polymorphic hangs, deep overlays), known limitations (the #168 row removed; the #174 row narrowed (deep overlays, the polymorphic `Box` hang); docs and site) ✅ (completed: 2026-12-02 16:12) — pins in `engine_tests.rs` (overlay witnesses incl. `Q<Ov2>` and a 200-level chain; `box-rule` order and messages incl. E10306's display; folds ≤ 64 on `tree2`/`tree4`; old-vs-new over the emission set and five shapes); the evaluation-count pins scaled by the number of facts; docs: CHANGELOG (Changed: overlays and `Box` rules at any depth; Fixed: #168 and the polymorphic hangs), known limitations (#168 row removed, #174 row narrowed to the diamond drop emission; docs and site)
- [x] 3.3.2 Phase gate (emission diff: empty), reviews per 03-07 (with the memory-safety auditor), fix findings, commit and push ✅ (completed: 2026-12-02 18:51) — gate: `make check` (173 suites), `make asan` (41 suites), emission diff empty; reviews: correctness 1 major + 3 minor, semantics 1 major + 2 minor, memory-safety and emission-integrity clean, fix re-review 3 minor; all fixed ([05-findings](05-findings.md), AR-35); issues #185–#188 filed; known-limitations rows added for #169 and #176–#181, which Phase 1 had left without one

---

## Phase 4: Ownership-stage facts

> **Phase baseline tree**: 9050698d7383f7f2a0a8045ef18625a4122220f9 (head 701c5d3f; scope mode: strict)
> **Reasoning**: xhigh — owner lifetimes change past the old cutoffs

### Step 4.1: Specification tests

**Reference**: [03-04](03-04-ownership-facts.md) · AR-9, AR-10, AR-21

- [x] 4.1.1 [spec-author] ST-46..ST-49, ST-67b ✅ (completed: 2026-12-02 18:52) — ST-46 (boxed token list), ST-47/ST-48 (three temporaries at 40 and 12 levels against 3), ST-49 (`raw` beside the token), ST-67b
- [x] 4.1.2 Red phase: record results (guards: ST-46, ST-49, and any program of ST-47 or ST-48 already equal at both depths on the Phase 3 head, 07 §Guards) ✅ (completed: 2026-12-02 18:52)
  - Red (on 701c5d3f): ST-47 at 40 and ST-48 at 12: the `look(mk())` temporary is released when the function returns instead of at the end of its statement (the raw-pointer search's cap of 8 answers "may hold a pointer").
  - Guards pass: ST-46; ST-49; ST-47/ST-48's field-read and `take` programs (equal outputs at every depth on the Phase 3 head). ST-67b already passes on the Phase 3 head (one E10305 in about 3 s of CPU): the type-stage fan-out it pinned was removed in Phase 3.

### Step 4.2: Implementation

- [x] 4.2.1 Audit every `fields` closure passed to the borrow predicates (`own/statement_owners.rs:243,467`, `own/program.rs:1238`, `codegen/program.rs:1227`) and record that each is the table's substituted fields; move the three walks to the reference module; move `is_lend_capable`, `can_hold_view`, `can_hold_pointer` onto the engine; delete `LEND_CAPABLE_DEPTH`, the `Memo`, and the comment at `borrow.rs:131-135`; rewrite the borrow tests to build from source, inverting `borrow.rs:559-571` — `compiler/src/borrow.rs`, callers ✅ (completed: 2026-12-02 18:54) — audit: `statement_owners.rs` (`is_lend_capable_ty`, `can_hold_view`) passed `FunctionChecker::instance_fields` (`own/lower.rs`, declared fields with the instance's arguments substituted); `own/program.rs` (`launders_view_pointers`) passed `TypeTable::instance_field` over the declared fields, called only on struct types; `codegen/program.rs` substituted the declared fields itself: all four are the table's substituted fields, so the parameter is gone; facts `lend-capable`, `can-hold-view`, `can-hold-pointer` (Param, a missing argument, and `Unknown` answer yes), `TypeTable::{is_lend_capable, can_hold_view, can_hold_pointer}`; the walks, `LEND_CAPABLE_DEPTH`, the memo, and the false comment removed from `borrow.rs`; the borrow tests rebuilt from source in `engine_tests.rs` with the deep `W^63` case inverted to the exact `false`
- [x] 4.2.2 `holds_raw_pointer` on the shared can-hold-pointer fact; delete `RAW_SEARCH_DEPTH`; the old walk moved to the reference module — `compiler/src/own/statement_owners.rs` ✅ (completed: 2026-12-02 18:54) — `TypeTable::holds_raw_pointer` reads the `can-hold-pointer` fact; `RAW_SEARCH_DEPTH` and the walk removed
- [x] 4.2.3 `may_carry_view`, `has_owned_viewable_storage`, `may_view_from_storage` on the engine; the old walks moved to the reference module — `compiler/src/own/{lower,call_check}.rs` ✅ (completed: 2026-12-02 18:54) — facts `may-carry-view`, `owned-viewable-storage`, `view-from-storage`; the three methods are thin wrappers over the table; the old walks (all seven) are `reference::owner_walk`
- [x] 4.2.4 Green phase: ST-46..ST-49, ST-67b pass; the workspace suite passes ✅ (completed: 2026-12-02 19:26) — the workspace suite passes (`make check`: 173 suites, including the five Phase 4 cases); `make asan` 41 suites; emission diff empty

### Step 4.3: Implementation tests, docs, gate

- [x] 4.3.1 Pins: old-vs-new answers; the borrow module's tests; deep `Box` lists; docs: CHANGELOG (owners of deep view-free types released at statement end), known limitations (the borrow-cutoff row removed, docs and site) ✅ (completed: 2026-12-02 18:54) — pins: the old-vs-new comparison over the emission set extended to the seven walks; the borrow tests (`a_lend_capable_type_is_…`, the wrapped-type comparison, the inverted deep case); a recursive `Box` list and 64-level chains answer exactly; a `raw` pointer 12 levels deep is still found; docs: CHANGELOG (deep view-free owners released at statement end), known limitations (the borrow-cutoff row removed)
- [x] 4.3.2 Phase gate (emission diff: empty for the emission set; any difference explained by AR-9/AR-10 and pinned), reviews per 03-07, fix findings, commit and push ✅ (completed: 2026-12-02 20:54) — gate: `make check` (173 suites), `make asan` (41 suites), emission diff empty; reviews: correctness 3 minor (fixed), memory-safety, emission-integrity, and semantics clean; one drop-order case added for `Box` list temporaries ([05-findings](05-findings.md)); a pre-existing loop-condition leak added to #117

---

## Phase 5: Emitter facts

> **Phase baseline tree**: 911daafab6a998b12f571a144542cc504f6ae16f (head bf974831; scope mode: strict)
> **Reasoning**: high — store-order decisions must stay byte-identical

### Step 5.1: Specification tests

**Reference**: [03-05](03-05-emitter-facts.md) · AR-6, AR-19, AR-21

- [x] 5.1.1 [spec-author] ST-50..ST-54, ST-6b, ST-10, ST-12, ST-68, ST-75 ✅ (completed: 2026-12-02 20:55) — 9 cases (ST-6b and ST-50 share one case over n = 20, 31, 33, 64, 95)
- [x] 5.1.2 Red phase: record results (guard: ST-53) ✅ (completed: 2026-12-02 20:55)
  - Red (on bf974831): ST-6b/ST-50 (`pass-wrapped-20`), ST-51 (`pass-string-64`), ST-52 (`replace-40`; depth 3 runs), ST-54 do not finish within 10 s of CPU (the emitter's store-order walks).
  - Guard passes: ST-53. Already green on the Phase 4 head: ST-10, ST-12, ST-68, ST-75 (the earlier phases removed the duplicability, overlay, and borrow fan-outs they pinned).

### Step 5.2: Implementation

- [x] 5.2.1 `holds-handle`, `viewable`, `reaches-storage(views)` facts keyed by the substituted type; the three codegen walks become lookups and move to the reference module — `compiler/src/codegen/function.rs`, `compiler/src/types/facts/defs.rs` ✅ (completed: 2026-12-02 21:01) — facts `holds-handle`, `viewable`, `reaches-storage` and `reaches-storage` without views (a type parameter and an unknown type answer yes); the three codegen walks are lookups on `self.substitute(ty)` (closure instances tagged)
- [x] 5.2.2 `stores_view_storage` fact over declared fields; the old walk moved to the reference module — `compiler/src/codegen/program.rs` ✅ (completed: 2026-12-02 21:01) — fact `stores-view-storage` over declared fields (a type parameter stops the walk, so the arguments never count)
- [x] 5.2.3 The `emits-drop` fact (the array arm answers false); `needs_drop` and `owns_drop` stay wrappers over the cached `duplicable` — `compiler/src/codegen/drop.rs` ✅ (completed: 2026-12-02 21:01) — fact `emits-drop` (handles and boxes hold, substituted fields followed, arrays and views stop); `emits_drop` is `needs_drop(ty) && table.emits_drop(ty)`
- [x] 5.2.4 Green phase: ST-50..ST-54, ST-6b, ST-10, ST-12, ST-68, ST-75 pass; the workspace suite passes ✅ (completed: 2026-12-02 21:01) — the nine Phase 5 cases pass with the deep type walks suites (spec 63/63, impl 17/17); the workspace suite runs in the phase gate

### Step 5.3: Implementation tests, docs, gate

- [x] 5.3.1 Pins: old-vs-new answers per `views` value and for `emits-drop`; substituted keys across two instances; counters linear in `W^n`; run every comparison a last time, then remove the reference module (the base size table stays); docs: CHANGELOG (#162), known limitations (#162 row removed; the #174 row narrowed (diamond copies); docs and site) ✅ (completed: 2026-12-02 21:01) — old-vs-new for the six emitter walks over the emission set and wrapped shapes ran green with every earlier comparison (575 library tests), then the reference module and the five comparison tests were removed (the diff with them is kept for the reviewers); pins: two instances of one generic shape, work linear in `W^n`; docs: CHANGELOG (#162: `W^40<String>` 0.65 s, the wrapping-chain local at 40 levels 0.11 s), known limitations (#162 row removed; the #174 row narrowed to the diamond drop emission, whose copy now takes no time; docs and site)
- [x] 5.3.2 Phase gate (emission diff: empty), reviews per 03-07 (with the semantics reviewer), fix findings, commit and push ✅ (completed: 2026-12-02 23:14) — gate: `make check` (173 suites), `make asan` (41 suites), emission diff empty, before and after the review fixes; reviews (run together): correctness 4 minor (fixed or recorded), semantics 1 minor (fixed) and 1 major from Phase 2 (SR-702, exponential summaries of a deep written generic field, fixed by a per-field memo), emission-integrity the same major, memory-safety clean ([05-findings](05-findings.md)); #189 filed, #185 commented

---

## Phase 6: Drop helpers and struct order

> **Phase baseline tree**: a21f8e0ba268605cf7857992f8ab4aa77916ecc9 (head f6758b54; scope mode: strict)
> **Reasoning**: high — a new emission path, byte-identical for existing programs

### Step 6.1: Specification tests

**Reference**: [03-06](03-06-drop-helpers.md) · AR-7, AR-21, AR-22, AR-29

- [x] 6.1.1 [spec-author] ST-55..ST-58, ST-72, ST-11, ST-13, ST-14 ✅ (completed: 2026-12-02 23:40) — eight cases in `deep_type_walks_spec_test.rs` (Drop helpers and struct order)
- [x] 6.1.2 Red phase: record results (guards: ST-13, ST-14) ✅ (completed: 2026-12-02 23:40)
  - Red (on f6758b54): ST-55 (C 1,903,352 bytes > 200 KB), ST-56 and ST-11 (no answer within 10 s of CPU), ST-57 (a 16,033-character drop line), ST-58 (C 2,372,282 bytes > 100 KB), ST-72 (no answer within 10 s of CPU). Guards pass: ST-13, ST-14. Log: `build/tmp/dtw/red6.log`

### Step 6.2: Implementation

- [x] 6.2.1 The linear struct order (#171) with `struct_units()` computed once per emission; the old pass kept as a `#[cfg(test)]` reference and a `codegen` unit test comparing the two orders — `compiler/src/codegen/program.rs` ✅ (completed: 2026-12-02 23:58) — `order_struct_units` computes each unit's pass in one dependency-order traversal (the shared SCC routine) and sorts by (pass, input index); `struct_units()` cached per emission; the old pass kept as `order_struct_units_by_passes` (`#[cfg(test)]`); two unit tests compare the orders on 400 generated graphs, chosen shapes, and every emission-set program, and the generated-graph test fails with the `[d follows u]` term removed
- [x] 6.2.2 The cost pass in the emitter (`leaves`, `depth`, `no_expression`; explicit-stack post-order per concrete type) and the helper plan — `compiler/src/codegen/drop.rs` ✅ (completed: 2026-12-02 23:58) — `compute_drop_plan` in `codegen/drop.rs`: roots are the struct units, boxed elements, and the fixed-array types of every emitted body; a work list finds the nested inline types, the SCC routine marks every struct on a growable-array cycle, and an explicit-stack post-order costs the rest (`leaves`, `depth`, `no_expression`)
- [x] 6.2.3 Struct and array helpers, the joint prototype block, name reservation and the `cl_drop__`/`cl_drop_arr__` family prefixes, the expression form — `compiler/src/codegen/{drop,program}.rs`, `compiler/src/codegen.rs` ✅ (completed: 2026-12-02 23:58) — struct helpers `cl_drop__<key>(T *p)` and array helpers `cl_drop_arr__<key>(E (*p)[N]…)` (one loop per extent) in one block after the struct definitions, every prototype first; names reserved in `generated_helper_symbols`; `cl_drop__`/`cl_drop_arr__` join `GENERATED_HELPER_FAMILIES`; the expression form calls the helper as `(helper(&(x)), 0)` and keeps `None` through `no_expression`; a struct on a growable-array cycle always has a helper, which also ends the #184 hang
- [x] 6.2.4 The forced switch (`CLORRAINE_FORCE_DROP_HELPERS=1`), `docker/scripts/drop-helpers.sh` (the ASan `cc` wrapper and its self-check, the three suites unchanged, `fuzz-smoke`), the `make drop-helpers` leg (`PASSTHROUGH`; `corpus-amiga` and `run-fault-amiga` forced on hosted-amiga and hosted-amiga-13), added to `make verify`; AGENTS.md command table — `compiler/src/codegen/drop.rs`, `Makefile`, `docker/scripts/drop-helpers.sh`, `AGENTS.md` ✅ (completed: 2026-12-02 23:58) — `CLORRAINE_FORCE_DROP_HELPERS=1` (K = D = 0); `docker/scripts/drop-helpers.sh` (ASan `cc` wrapper for `-std=c99` builds, a use-after-free activation probe, the three suites unchanged, `fuzz-smoke`); `make drop-helpers` adds `corpus-amiga` and `run-fault-amiga` forced (`PASSTHROUGH`) and is in `make verify`; AGENTS.md updated. First run: 54 + 6 + 6 tests, fuzz 28 cases 0 failures, corpus-amiga match, 16 + 15 faults match
- [x] 6.2.5 Measure K and D (the smallest values with an empty emission diff over the emission set) and record them in 03-06 — `compiler/src/codegen/drop.rs`, `plans/deep-type-walks/03-06-drop-helpers.md` ✅ (completed: 2026-12-02 23:58) — measured over the emission set with no bound: 12 leaves, depth 1; K = 64, D = 32 chosen above them (AR-37), recorded in 03-06; emission diff empty
- [x] 6.2.6 Green phase: ST-55..ST-58, ST-72, ST-11, ST-13, ST-14 pass; `make drop-helpers` passes ✅ (completed: 2026-12-02 23:58) — ST-55..ST-58, ST-72, ST-11, ST-13, ST-14 pass (`build/tmp/dtw/green6.log`, run before ST-72's build moved to 500 levels; the 500-level form passes in the Phase 6 gate); ST-72's build runs at 500 levels (AR-36, #190); `make drop-helpers` passes

### Step 6.3: Implementation tests, docs, gate

- [x] 6.3.1 Pins: helper text for a small type in forced mode; the joint prototype block for a `Box`-recursive type; the array helper; E11101 on an `ffi` declaration that spells an emitted helper; a generic user `drop<T>` keeping one symbol in both modes; the expression form's `None` cases; forced-mode stdout identical to normal mode for the run goldens; docs: CHANGELOG (drop-code size, #171), known limitations (the #171 and #174 rows removed; a helper-name row beside the `Box` helper row; docs and site) ✅ (completed: 2026-12-02 23:58) — pins: the small-type helper text in forced mode only; the joint prototype block for `struct T { l: Box<T>?; s: String; }`; the array helper loop for `String[100]`; E11101 on an `ffi` declaration of `cl_drop_arr__arr100_String`; a generic `drop<T>` instance keeping one renamed symbol in both modes; the expression form's `None` for `Array`-holding structs in both modes; a `Node { kids: Array<Node>; t: Tok; }` tree released once (#184); docs: CHANGELOG (drop helpers, #171, #174, #184), known limitations (the #171, #174, #184 rows removed; drop-helper names row; the #190 GCC row; docs and site)
- [x] 6.3.2 Phase gate (`make check`, `make asan`, `make drop-helpers`, emission diff: empty), reviews per 03-07, fix findings, commit and push ✅ (completed: 2026-12-03 03:32) — gate on the final tree: `make check` (173 suites), `make asan` (41 suites), `make drop-helpers` (5 suites under ASan forced, fuzz 28/0, corpus-amiga, run-fault-amiga 16 + 15), emission diff empty; reviews (run together): semantics 1 critical, 1 major, 1 minor; correctness the same critical plus 4 minor; memory-safety and emission-integrity clean on the fixed binary; one fix re-review: pass, 2 minor fixed ([05-findings](05-findings.md)); issues #190, #191, #192 filed, #115 commented

---

## Phase 7: Bounds, docs, plan gate, close-out

> **Phase baseline tree**: 6e727e1922333cee24a0b3489fbf59030fb1a0f9 (head ff70d571; scope mode: strict)
> **Reasoning**: medium — tests, measurement, and docs

### Step 7.1: Margin shapes

**Reference**: [03-07](03-07-bounds-docs-gates.md) · AR-14, AR-15, AR-25

- [x] 7.1.1 Extend the quarter-stack margin test with the 03-07 shapes (the 100,000-struct chain, also named against its dependency order; `tree4`; `diamond(24)`; `ring(20000)`; `W^95<String>` built by inference) — `compiler/tests/front_end_limits_impl_test.rs` ✅ (completed: 2026-12-03 03:44) — `deep_type_shapes()` in `front_end_limits_impl_test.rs`: the 100,000-struct chain and its reverse-named form (each with a `take` parameter and a `pass<T>` call), `tree4`, `diamond(24)`, `ring(20000)`, and `W^95<String>` built by inference, each compiled in-process to emitted C (on a quarter of the compiler stack; after the Phase 7 review, RV-703, the chains, ring, tree, and diamond on 1/64, 8 MiB, and `W^95` on a quarter)
- [x] 7.1.2 Red phase: record the result on the base and on the Phase 6 head ✅ (completed: 2026-12-03 03:44) — Phase 6 head (ff70d571): the extended margin test passes (80 s with its build). Base 86e075c0 with `base-clc` (its full 512 MiB thread, 120 s CPU each): the forward 100,000-chain compiles (25 s, 329 MB); the reverse-named chain, `tree4`, `diamond(24)`, `ring(20000)`, and `W^95` give no answer within 120 s. The 20,000-struct ring took 16.7 s on the Phase 6 head (`record_box` scanned the recorded elements); the timed pin `should_record_the_boxed_elements_of_a_long_ring_in_linear_time` failed there at its 10 s CPU bound

### Step 7.2: Implementation

- [x] 7.2.1 `bench-compile` shapes (a 5,000-struct chain, the same chain named against its dependency order, `diamond(20)`, `W^64<String>` built by inference, `tree2`, `ring(5000)`) — `tools/perf/compile_time.py`; run `make bench-compile` and record peak RSS and times in 03-07 ✅ (completed: 2026-12-03 03:46) — six `deep-*` workloads in `tools/perf/compile_time.py` (unit tests extended); `make bench-compile` passes; times and peak RSS recorded in 03-07; the quadratic `record_box` found while measuring the ring fixed with a set (pin `should_record_the_boxed_elements_of_a_long_ring_in_linear_time`, red at 10 s CPU on ff70d571; emitted C byte-identical)
- [x] 7.2.2 Green phase: the margin test passes; any failure is fixed in the stage it names ✅ (completed: 2026-12-03 03:49) — `front_end_limits_impl_test` 9/9 (the margin test with the six shapes), `deep_type_walks_impl_test` 24/24, `deep_type_walks_spec_test` 76/76; no stage failed on the quarter stack (and, after RV-703, on 8 MiB for all but `W^95`: 9/9)

### Step 7.3: Docs, plan gate, close-out

- [x] 7.3.1 Final docs pass and cleanup: CHANGELOG (Changed/Fixed per 03-07 §Docs), `docs/known-limitations.md` (§23 stack statement restated with both bounds, the §24 and §8 rows this plan fixes gone), `site/guide/known-limitations.md`, AGENTS.md layout row for `types/facts`; remove the `#[cfg(test)]` struct-order reference; nothing stale ✅ (completed: 2026-12-03 03:49) — CHANGELOG checked against 03-07 §Docs (every Changed and Fixed item present; the older deep-generic entry merged into #162; the ring fix added); known limitations: §23's compiler-stack row names both bounds (nesting and instance limits; the 32-field drop depth) and the 100,000-chain margin, the rows for #161, #162, #168, #170, #171, #173, #174, #184 and the borrow cutoff are gone, #172's row is accurate as narrowed (docs and site); AGENTS.md layout row names `types/facts/`; the `#[cfg(test)]` reference struct-order pass removed and its comparison tests turned into property tests (dependencies first on 400 generated acyclic graphs and every emission-set program; exact orders for chosen shapes)
- [x] 7.3.2 Plan gate: `make verify` (includes `make drop-helpers`); reviews per 03-07 (correctness reviewer), fix findings, commit and push ✅ (completed: 2026-12-03 04:58) — `make verify` exit 0, every leg passed (191 suite results with 0 failures; fuzz 0 failures; `ubsan` 13 suites; `drop-helpers`; bench-shape warning-free on GCC, vbcc, nix13, freestanding; differential; every FS-UAE smoke from A500/KS1.3 to the A4000 Picasso IV; corpus-fs-uae; run-fault-amiga); review (correctness): 1 major (the §23 stack sentence) and 3 minor, fixed; fix re-review pass with 2 minor fixed ([05-findings](05-findings.md)); the fixes touch tests and docs only, and `make check` passes on the final tree (173 suites, fuzz 0); #193 filed, #82 commented
- [x] 7.3.3 Close-out, once the phase commits are on `origin/main`, with the owner's approval (03-07 §Issue close-out): roadmap rows and index status Done; close #161, #162, #168, #170, #171, #172, #173, #174 citing commits; comment on #147 ✅ (completed: 2026-12-03 07:23) — owner approved the proposal: closed #161, #162, #168, #170, #171, #173, #174, and #184 (found during the plan, fixed in Phase 6) with commit-citing comments; #172 kept open with a status comment (written types report E11202; a never-written type of that size remains, as the known-limitations row says); #147 commented; #175 left to the owner
- [x] 7.3.4 Post-completion project re-analysis (exec-plan skill) ✅ (completed: 2026-12-03 04:59) — `analyze-project`: the AGENTS.md managed section is current (the `make drop-helpers` command row, its place in `make verify`, the `types/facts/` layout row; every recorded command ran in `make verify`); `analyze-agents`: 2 plans new since the last check (`deep-type-walks`, `front-end-limits-and-checks`); result **None** — the recurring finding area (super-linear compile time: PE-301, SR-702, PE-701, #193, #82) is the installed `performance-auditor` role's scope, so the smallest step is routing it into phase reviews of type-walk and emitter changes (an owner choice through `setup-routing`), not a new specialist; check state written (107 plan folders) and the coverage line set to 2026-12-03

**Verify (gate)**: `make verify`

---

## Dependencies

```
Phase 1 (by-value fact, sizes in dependency order)
    ↓
Phase 2 (engine, duplicability, cycles)  ← facts read final field types; the cycle check reads the by-value fact
    ↓
Phase 3 (type-stage facts)  ← uses the engine's cross-fact dependencies and witnesses
    ↓
Phase 4 (ownership facts)
    ↓
Phase 5 (emitter facts)  ← removes the reference walks
    ↓
Phase 6 (drop helpers, struct order)  ← the cost pass reads the exact needs_drop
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
5. ✅ No accepted program leaks or frees twice because of depth; no source hangs or overflows the compiler through a type walk or the struct order
6. ✅ Documentation updated in each phase's commit
7. ✅ Each phase reviewed per 03-07
8. ✅ Post-completion project re-analysis (exec-plan skill)