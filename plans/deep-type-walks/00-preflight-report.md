## Preflight Report: Deep Type Walks (implementation plan)

> **Status**: ✅ PREFLIGHT PASSED — all 42 findings resolved (2 critical, 15 major, 22 minor, 3 observation)
> **Iteration**: 3.
> - Iteration 1 was the first scan, with fixes applied.
> - Iteration 2 was a verification re-scan by two independent verifiers. It reopened PF-009 at 🟠 and PF-033 on authority, found 12 partial fixes, and found three new root causes (PF-040..PF-042); all were fixed.
> - Iteration 3 was a bounded check by the lead of PF-009's reopened fix (the ST-36b and ST-67b placement), which found it clean.
> **Artifact**: implementation plan at `plans/deep-type-walks/` (thirteen documents)
> **Audited revision**: commit `dae3d9f1`; blobs `00-ambiguity-register.md` d3ee827b, `00-index.md` 497bceb5, `01-requirements.md` ce3458e4, `02-current-state.md` 83d10cb7, `03-01-sizes-and-layout.md` 4e4b005c, `03-02-facts-engine.md` a49e963f, `03-03-type-stage-facts.md` 22821422, `03-04-ownership-facts.md` 5e680e63, `03-05-emitter-facts.md` e9ecf545, `03-06-drop-helpers.md` 576a93a3, `03-07-bounds-docs-gates.md` 72311eb0, `07-testing-strategy.md` 7d0baa38, `99-execution-plan.md` 03bf6ff9
> **Codebase Grounded**: compiler, spec, tests, docs, and issues at `dae3d9f1` (the compiler is unchanged since c6d34bcd, a consts-only change). About 200 file:line references were checked, and about 70 bounded probes ran with the debug `clc` (gdb samples; one m68k-amigaos-gcc run in the SDK container).
> **Independence**: uniform-effort. Five general agents ran the preflight-auditor brief, one per dimension cluster, plus one blind design challenger. They are the same model family as the planner, in a separate session from the plan's authoring.
> Effort: high→unavailable (fail-open: `$CODEOPS_TMPDIR` was not exported to the shell, so the effort helper could not record the level)
> **Mode**: `--auto-design` (policy version 1, root invocation `ad-pf-dtw-dae3d9f1`), strict scope, `--auto-commit`. Two reserved decisions (PF-016 scope, PF-017 spec ruling) were ruled by the owner as AR-29 and AR-30. One spec-text change the delegated scope could not cover (PF-033) was withdrawn and filed for the owner as #175. Fixes were applied under the user's `--auto-commit` instruction.
> **Passed revision**: the commit that adds this report. A later change to any plan document makes the pass stale for the changed sections; re-check them before execution.
> **Last Updated**: 2026-12-02

⚠️ The plan was written earlier the same day by the same model family, in a separate session.
- **Mitigations:** independent cluster auditors and a blind challenger reduce same-agent bias, but
  do not remove it.
- **Behavior still unverified:**
  - vbcc's object-size limit (m68k GCC's is verified: 2^31 − 1 bytes);
  - post-fix timings and stack frames (the plan measures them in its phases);
  - release-build and Windows frame sizes.

**Audit target:** the thirteen plan documents.

**Context documents (evidence only):**
- `AGENTS.md`
- `compiler/src/{types,sema,own,codegen,consts,parse}/**`, `borrow.rs`, `analysis.rs`, `codegen.rs`,
  `own.rs`, `profile.rs`, `stack.rs`
- `compiler/tests/{front_end_limits_spec,front_end_limits_impl,v1_language_impl,v11_language_surfaces_spec,compile_fail_spec,stage_spec,dx_tooling_impl,codegen_run_spec,corpus_spec,run_fault_spec,eval_emission_integrity_spec}_test.rs`
- `spec/{02,07,14,15}`, `spec/lineage.md`, `stdlib/std.mem.clo`
- `docs/known-limitations.md`, `site/guide/known-limitations.md`, `Makefile`,
  `docker/scripts/asan-suite.sh`, `.opencode/agents/emission-integrity-auditor.md`
- issues #147, #161, #162, #167, #168, #169, #170

**Modification set:**
- the plan folder;
- `plans/00-roadmap.md`;
- `docs/known-limitations.md` and `site/guide/known-limitations.md`: rows for #168, #170, #171, #172,
  #173, and #174, and a qualified §23 sentence: limitations the plan fixes but that users meet
  until it lands (AGENTS.md prime directive);
- issues #171, #172, #173, #174, and #175, filed under the standing permission in AGENTS.md
  (#175 is a question for the owner, not a defect the plan closes).

**Domain lenses:**
- **Compiler and language** (selected): type-graph algorithms, fixpoints and their termination,
  monotonicity, substitution, diagnostics (sites, counts, messages), emitted-C validity on host GCC
  and m68k GCC, and spec-oracle consistency.
- **Data and migration:** does not apply. No persisted format changes; the changed diagnostics and
  the emitted signature are listed in the CHANGELOG plan.
- **Distributed and concurrent:** does not apply. The new `RefCell` caches live in a table no
  thread shares.

### Codebase Context Summary

**Tech Stack:** a std-only Rust workspace (`compiler/`). It has three binaries over one library;
the goldens and `*_spec_test.rs` suites are an immutable oracle, and the tests spawn the debug
binaries.

**Architecture:**
- **Type stage.** `TypeTable::build` runs once per profile (`sema/mod.rs:481`). It resolves field
  types against a half-built table, re-folds struct fields and globals but never signatures
  (`types/table.rs:168-392`), and answers duplicability and sizes with 32-level cutoffs.
  `embeds_by_value` substitutes instance arguments and also reports non-cyclic growth
  (`sema/items.rs:441-493`).
- **Ownership stage.** It runs only on a clean type stage (`analysis.rs:153-161`), collects the
  instances, and audits the `Box` rule per instance (`own.rs:572-660`).
- **Emitter.** It orders struct units by repeated passes (`codegen/program.rs:5654`), walks types
  with a visiting stack (`codegen/function.rs:1842-2010`), inlines drops
  (`codegen/drop.rs`), and emits `static inline` `Box` helpers in one block
  (`codegen/program.rs:792-823`).

**Key Files Examined:**
- `types/{table,layout,mod}.rs`, `sema/{items,mod}.rs`, `borrow.rs`, `own/{statement_owners,lower,call_check}.rs`
- `codegen/{drop,function,program,types}.rs`, `codegen.rs:1636-1645`, `own.rs:560-664,1991`
- `consts/mod.rs:530-716`, `parse/mod.rs:39-70`, `profile.rs:205-211`
- `compiler/tests/front_end_limits_spec_test.rs` (timeout, harness, `Tok`, the doubling-chain case at
  :1023), `front_end_limits_impl_test.rs:172-345`
- spec rows E10207, E10224, E10226, E10227, E10305, E11200-E11201; spec 07 §2, §9-§11

### Summary by Dimension

| # | Dimension | Findings | Highest Severity |
|---|-----------|----------|-----------------|
| 1 | Ambiguities | 2 | 🟡 |
| 2 | Implicit Assumptions | 2 | 🔴 |
| 3 | Logical Contradictions | 4 | 🟠 |
| 4 | Completeness Gaps | 9 | 🟠 |
| 5 | Dependency Issues | 1 | 🟠 |
| 6 | Feasibility Concerns | 3 | 🟠 |
| 7 | Testability | 7 | 🟠 |
| 8 | Security Blind Spots | 1 | 🔴 |
| 9 | Edge Cases | 2 | 🟡 |
| 10 | Scope Creep Indicators | 0 (PF-013's harness was reduced to the approved scope) | — |
| 11 | Ordering & Sequencing | 3 | 🟠 |
| 12 | Consistency | 2 | 🟡 |
| 13 | Codebase Alignment | 6 | 🟠 |

Each finding is counted once, under its primary dimension.

### Summary by Severity

| Severity | Count | Status |
|----------|-------|--------|
| CRITICAL | 2 | all resolved and applied |
| MAJOR | 15 | all resolved and applied (two by owner ruling; PF-009 reopened in iteration 2 and fixed) |
| MINOR | 22 | all resolved and applied |
| OBSERVATION | 3 | all applied |

### Delegated decisions

Unless a finding says otherwise, its resolution was selected under `--auto-design` with this
provenance:

```text
Authority: AI — delegated by --auto-design
Eligibility: implementation mechanism, testing strategy, or document correction inside the
  confirmed goals (AR-5) and approvals (AR-6, AR-7, AR-14, AR-22); no product behavior, scope, spec
  text beyond the owner's rulings, or public compatibility decision
Policy version: 1
Root invocation ID: ad-pf-dtw-dae3d9f1
Reopen triggers: a probe or phase review shows the chosen mechanism changes an answer for a type
  the old walk finished, or emitted C outside 01 §Compatibility's list
```

The single blind challenger received every critical and major finding with its options and none of
the lead's picks; per-finding verdicts are given below.

---

### PF-001: By-value cycles and size-graph edges were by declaration name 🔴 CRITICAL

**Dimension:** 2 Implicit Assumptions (and 13)
**Location:** 03-02 §By-value cycles ("by declaration name"); 03-01 §Proposed Changes 2 (size-graph edges); 99 task 2.2.4
**Codebase Evidence:** `sema/items.rs:466-482` substitutes instance arguments into fields; probes: `struct W<T>{v:T;} struct A{w:W<A>;}` → E10305 today; `struct Node{kids:Array<Node>;}` (`stdlib/std.mem.clo:23-26`), `struct M{q:P<M>;}` with `P<T>{p:raw T;}`, `struct A{x:u8[sizeof(raw A)]; next: raw A;}`, and `struct N{kids:u8[sizeof(Box<N>)]; b:Box<N>?;}` are accepted; `compiler/tests/v1_language_impl_test.rs:309-330` expects E10305 for a user `Box<T>` cycle.
**The Problem:** Edges taken by the field's own struct name miss a cycle through a type argument (`A{w:W<A>}`), so own and codegen would run on an infinite struct (an unbounded inline drop, a C build failure), which breaks AR-20's safety argument. Edges taken by every name in the arguments would instead reject `Array<Node>` and `P<M>`, and a name-based `sizeof` operand edge would turn `sizeof(raw A)` into a false cycle (E10224).
**Resolution:** A substitution-aware **by-value fact** ("holds declaration D and parameter i by value"), computed first in the build with argument mappings on its edges, drives both the cycle check and the size graph. `sizeof(T)` adds edges only to what `T` holds by value. ST-62..ST-65 and the v1 test update are added (03-01 §2-3, 03-02 §By-value structure and §By-value cycles, 07, 99 1.2.1-1.2.2, 2.2.4).
**User Decision:** Authority: AI — delegated by --auto-design. Decision: substitution-aware edges from an engine fact, built in Phase 1. Rejected: an instance-expanding walk like `embeds_by_value` (quadratic on chains, exponential on branching generics, needs caps). Strongest counterargument: Phase 1 now carries engine code, so a summary bug can corrupt sizes too. Confidence: High — a pending extent that changes what is held by value would change it. Hardening: challenger converged, adding "build the fact in Phase 1" and "carry argument mappings on edges" (both applied). Challenger: converged.

### PF-002: The summary shape could not express the `Box` rule or today's witnesses 🔴 CRITICAL

**Dimension:** 8 Security Blind Spots (and 6)
**Location:** 03-02 §Declaration graph and summaries (`depends` on the same fact, one stored witness); 03-03 §1-2
**Codebase Evidence:** `types/mod.rs:974-993` (the element's non-static-view, overlay, and closure tests; E10306 embeds `inner.display()`); `v11_language_surfaces_spec_test.rs:963-972` (`Holder<str>` must report E10227); probe: `struct Q<T>{x:T; y:Ov1;}` used as `Q<Ov2>` reports `'Ov2'`.
**The Problem:** A `depends` set that only names the same fact cannot say "the `Box<T>` field violates when `T` is a view". So `Holder<str>` would be accepted, a boxed view that can outlive its storage. A summary witness cannot carry E10306's concrete display, and it names `Ov1` where DFS order gives `Ov2`, so messages would change even for shallow types.
**Resolution:** Dependencies are keyed by `(fact, parameter)`, and the element predicates become facts with parameter dependencies. Summaries hold no witness. Witnesses are extracted at report time by an explicit-stack search over the concrete type in today's order. It enters only children whose cached fact is true, skips visited instances and children past `instance_over_cap`, and falls back to the summary's `first` field. ST-71 and witness pins are added (03-02, 03-03, 07, 99 2.2.1-2.2.2, 3.2.1-3.2.2).
**User Decision:** Authority: AI — delegated by --auto-design. Decision: `(fact, parameter)` dependencies plus report-time witnesses. Rejected: evaluating the `Box` rule and overlay facts only by a memoized fold over concrete instances (brings back cycle handling and provisional answers, AR-20). Strongest counterargument: the witness code gains a fallback path. Confidence: High on the shape, Med that the fallback is ever reached. Hardening: the challenger added the instance-cap skip and the `first` fallback, because a visited set alone does not stop a search down growing `Box` instances (applied). Challenger: converged.
**Iteration 2 evidence (partial, fixed):** the `first` fallback was recorded only for `holds`, so a fact true only through a parameter had no fallback. A growing `Box` chain (`S_k<T> { f: Box<S_{k-1}<W<T>>>?; }` used as `S100<Ov>`) leaves no path inside the instance cap. Each worklist entry now records its justifying field when it rises, and the shape is pinned (03-02).

### PF-003: Deleting `embeds_by_value` dropped the only E10305 for a non-cyclic growing chain 🟠 MAJOR

**Dimension:** 4 Completeness Gaps (and 13 Test Impact)
**Location:** 03-02 §By-value cycles ("replaces `embeds_by_value`"); 99 task 2.2.4
**Codebase Evidence:** `sema/items.rs:75-86,459-461`; probe: `struct S{k}<T> { f: S{k-1}<P<T,T>>; }` → E10305 at the field type span (help "break the generic recursion"); frozen spec test `front_end_limits_spec_test.rs:1023`. The challenger's probe found the branching non-cyclic `xchain(k)` already exponential today (k = 16: 26 s; k = 18: over 30 s).
**The Problem:** The summary engine builds no instance, so after the deletion the frozen spec test fails; and the branching chain has no bound at all.
**Resolution:** New FR-13, a growth check on the acyclic by-value graph. It expands each declaration with an explicit stack and a shared memo keyed by the instance term with parameters renamed by position. It reports E10305 at the field whose arguments pass `instance_over_cap` (today's site and help), and stops without a report after `MAX_INSTANCES` instances per declaration (a use still reports, AR-12). ST-67 is added (01, 03-02 §Growth without a cycle, 07, 99 2.2.4).
**User Decision:** Authority: AI — delegated by --auto-design. Decision: keep a linear, budgeted growth check. Rejected: accept until used (needs a spec-test change, an owner ruling). Strongest counterargument: a growth hidden past the budget is not reported at the declaration. Confidence: Med — an owner preference for "report when the budget runs out" would flip that sub-choice. Challenger: converged, adding the positional memo key and the budget (applied).
**Iteration 2 evidence (partial, fixed):** the uncapped check would newly reject an unused wrapping chain of 120 declarations (it passes the 96-level bound at step 96; it is accepted today, because `embeds_by_value` stops at 32 steps), against FR-13's "as today" and AR-12's "accept until used". Delegated resolution: keep today's 32-step reporting window, which decides only where E10305 appears, never an answer. Later growth is accepted until used, and the site and name are stated (today's: the checked declaration's own field, naming that declaration). ST-67a pins the wrapping chain as accepted. Rejected: reporting growth at any depth (new rejections of programs accepted today, a product-behavior change reserved for the owner). Reopen trigger: the owner prefers rejecting unused deep growth at the declaration.

### PF-004: `W^64` and `W^95` fixtures cannot be written 🟠 MAJOR

**Dimension:** 6 Feasibility Concerns (and 7)
**Location:** 07 §Fixtures, ST-6, ST-8, ST-51; 03-07 margin and bench shapes; AR-17 (`W^n` 31/33/64/96)
**Codebase Evidence:** `parse/mod.rs:46-50` (64 written levels); probe: written `W^64<i32>` → E20009; `W^95` built by 95 inferred `wrap<T>` calls is accepted, and `W^96` reports E10305 at `pass`.
**The Problem:** As written, these immutable spec cases would report E20009 instead of the behavior under test.
**Resolution:** For n ≥ 64, `W^n` is built by inference with `wrap<T>`, and the functions that take it are generic. AR-17's boundary is corrected to 95 (07 §Fixtures, ST-6a/6b, ST-8, ST-51, 03-07).
**User Decision:** Authority: AI — delegated by --auto-design. Only viable option; considered and dropped: raising the written-type limit (out of scope, a front-end-limits ruling). Confidence: High. Challenger: not challenged separately (single viable path).

### PF-005: The per-component fixpoint was quadratic on a large component 🟠 MAJOR

**Dimension:** 6 Feasibility Concerns
**Location:** 03-02 §Components ("at most component size × facts × parameters rounds")
**Codebase Evidence:** the plan's own bound; a valid ring `C_i { n: Box<C_{i+1}>?; }` is one component; today it is cheap only because of the cutoff.
**The Problem:** Re-evaluating the whole component each round is quadratic, so a 20,000-struct ring would be a new near-hang, against 01's linear-time requirement. The counters tested no large component.
**Resolution:** A worklist over `(declaration, fact, holds | (G, i))` entries with reverse edges, where each entry rises once. Facts need no SCC pass of their own. `ring(k)` is added to the counters, ST-68, the margin test, and the bench (03-02, 03-07, 07).
**User Decision:** Authority: AI — delegated by --auto-design. Decision: worklist. Rejected: per-fact SCC decomposition (a `Box` ring stays one component; the `Box` rule's cross-fact edges break per-fact splitting). Strongest counterargument: one more algorithm to review. Confidence: High. Challenger: converged.

### PF-006: Instance sizes could hang on branching growth, and the build-time memo was ambiguous 🟠 MAJOR

**Dimension:** 6 Feasibility Concerns (and 9)
**Location:** 03-01 §4 (iterative post-order; cache "filled only after `build` returns")
**Codebase Evidence:** probes: `xchain` (02 Gap 3); `sizeof(X<i32>)` is fast today only because `size_of_at` aborts on the first unknown (`types/table.rs:585-588`).
**The Problem:** A post-order that expands all children sees 2^d distinct instances under both instance bounds. Without a memo during the build, `sizeof(P^30<u8>)` is exponential.
**Resolution:** One shared cache of known answers during and after the build (known answers are final in dependency order), with a debug assertion. An instance of a by-value-cyclic declaration answers unknown at once, unknown ends the traversal, and a per-query `MAX_INSTANCES` budget answers unknown (E10224 at a `sizeof`, recorded as a known limitation) (03-01 §5).
**User Decision:** Authority: AI — delegated by --auto-design. Rejected: a per-traversal map only (still exponential across `sizeof` sites). Strongest counterargument: a wrong edge could cache a known answer early (the assertion catches it). Confidence: Med. Challenger: converged, replacing the per-traversal map by the shared known-answer cache and adding the budget (applied).
**Iteration 2 evidence (partial, fixed):** the per-query budget had no ST case, no unit pin, and no known-limitations task, and FR-3 did not name it. ST-67a gains `const N: usize = sizeof(X24<i32>);` (exactly one E10224), FR-3 names the exception, and task 1.3.1 adds the row.

### PF-007: Extents outside struct fields stayed order-dependent 🟠 MAJOR

**Dimension:** 13 Codebase Alignment (Impact Blindness)
**Location:** FR-2; 03-01 §1-3; 02 §The type table build
**Codebase Evidence:** signatures are resolved in pass 2 and never re-folded (`types/table.rs:262-291`); globals are re-folded before struct updates (`:382-391`); `len(G)` reads the global's recorded type (`consts/mod.rs:704-712`); enum members fold in extent mode (`:546-558`). Probes: `func f(x: u8[sizeof(B)])` before `B` → false E10200; `len(g)` folds to 0 while C has `u8 g[8]`.
**The Problem:** FR-2 says every extent, but the design reordered only struct fields, leaving a false rejection and a silently wrong value.
**Resolution:** Module `let`/`const` types with pending extents, pending extents themselves, and enum member values become size-graph nodes. Function signatures are resolved after sizes are final. ST-69 covers all four forms in both orders (01, 02, 03-01, 07).
**User Decision:** Authority: AI — delegated by --auto-design. Decision: a hybrid (globals and enums as nodes, signatures as consumers). Rejected: signatures as nodes (nothing folds a signature). Confidence: High. Challenger: diverged — it showed that globals must be nodes because `len(G)` can sit in an extent, and that enum members need edges. The lead's pick (all as consumers) was revised to the hybrid.
**Iteration 2 evidence (partial, fixed):** ST-69(d)'s enum shape printed `8` on the base in both orders. It is replaced by `struct C { z: u8[usize(E.a)]; } enum E: u32 { a = sizeof(A) } struct A { buf: u8[sizeof(B)]; }`, which prints `0` on the base.

### PF-008: `reaches-overlay` dropped the slice edge 🟠 MAJOR

**Dimension:** 3 Logical Contradictions (and 13)
**Location:** 03-03 §1 ("Not … slices") against AR-21 and 03-02 §Facts
**Codebase Evidence:** `sema/mod.rs:1114`, `types/mod.rs:1051` match every array; probe: `struct Ov{r: volatile u16;} func f(x: Ov[])` → E10207 today.
**The Problem:** `f(x: Ov[])` would silently start being accepted, an unreviewed language change with no test to catch it.
**Resolution:** The edges are every array element, as today; guard ST-70 is added (03-03, 07).
**User Decision:** Authority: AI — delegated by --auto-design. Only viable option (AR-21 requires the old leaf rules). Confidence: High.

### PF-009: Half of ST-6 could not pass in Phase 2 🟠 MAJOR

**Dimension:** 11 Ordering & Sequencing
**Location:** 99 2.1.1, 2.1.2, 2.2.5; 07 ST-6
**Codebase Evidence:** probes: `W^n<Tok>` through `pass<T>` takes 0.35 s / 1.45 s / 4.96 s at n = 12 / 14 / 16, and gdb samples sit in `codegen::Emitter::type_viewable_in` (`codegen/function.rs:1918`), which Phase 5 replaces.
**The Problem:** At n = 31 the `pass` half takes days, so the Phase 2 green and its "guard" both fail.
**Resolution:** ST-6 is split: ST-6a (copy then use) stays in Phase 2 as written, and ST-6b (`pass`) moves to Phase 5 with no guard label (07, 99).
**User Decision:** Authority: AI — delegated by --auto-design. Only viable option. Confidence: High.
**Iteration 2 evidence (reopened 🟠, fixed):** the same root cause recurred in two cases the fixes added. ST-36's use program (`L<i32>`) cannot pass before the overlay walk is replaced (Phase 3; gdb on the base sits in `Checker::overlay_reached`, `sema/mod.rs:1107`). ST-67's use program (`borrow X24<i32>`) cannot pass before the ownership stage's view-carrier walk is replaced (Phase 4). Both are split: ST-36a/ST-67a stay in Phase 2, ST-36b moves to Phase 3, and ST-67b to Phase 4 (07, 99, 03-02..03-04). **Iteration 3:** a bounded check of the two placements. After Phase 3, the type stage is linear on `L<i32>` and its E10305 comes from the Phase 2 cycle check, so the ownership stage never runs. After Phase 4, the ownership walks are facts and the instance collector trips `MAX_INSTANCES` for one E10305; the size budget keeps E11202 quiet, and codegen is not reached. Clean.

### PF-010: The phase reviewers contradicted AGENTS.md's dispatch 🟠 MAJOR

**Dimension:** 3 Logical Contradictions (and 4)
**Location:** 03-07 §Reviews; AR-18
**Codebase Evidence:** `AGENTS.md` "Phase-review dispatch": emission or ownership changes need the memory-safety auditor; evaluation-order changes need the semantics reviewer. Phase 1 changes emitted extents and W10004, Phase 3 changes `own.rs:599-660`, and Phase 5 changes store order.
**The Problem:** No routing file overrides this table, so the executor would skip required reviews.
**Resolution:** The memory-safety auditor is added to Phases 1 and 3, and the semantics reviewer to Phases 1, 3, and 5 (03-07, 99).
**User Decision:** Authority: AI — delegated by --auto-design. Only viable option (AGENTS.md governs). Confidence: High.

### PF-011: ST-14 and ST-15 could not meet the 10 s compiler timeout 🟠 MAJOR

**Dimension:** 7 Testability
**Location:** 07 §Timing, ST-14, ST-15; 03-07 §Proof of linear time
**Codebase Evidence:** `front_end_limits_spec_test.rs:25,142-182` (a 10 s limit on every run); base probes: `chain(n, v: i32)` takes 4.74 s at n = 20,000 and 27.75 s at n = 100,000 (linear).
**The Problem:** ST-15 fails by timeout whatever the fix, and ST-14 would be flaky.
**Resolution:** ST-15 is retired into the in-process quarter-stack margin test (AR-15's approved proof, which already runs `driver::run` to emitted C). ST-14 runs under a stated `LONG_CHAIN_TIMEOUT` of 60 s (03-07, 07, 99 7.1.1).
**User Decision:** Authority: AI — delegated by --auto-design. Decision: the margin test proves the 100,000-struct chain. Rejected: a 120 s per-case bound for ST-15 (duplicates the margin test and adds about 30 s to every `make check`). Strongest counterargument: the proof moves from an immutable spec suite to a mutable implementation test. Confidence: Med-High. Challenger: diverged — it preferred the margin test, the lead had preferred a longer bound, and the lead adopted the challenger's pick.
**Iteration 2 evidence (partial, fixed):** ST-14 passes on the base (4.45 s) and on every intermediate head (an `i32` leaf has no drops), so it is labelled a guard.

### PF-012: "Each of 4,096 leaves released once" was unobservable 🟠 MAJOR

**Dimension:** 7 Testability
**Location:** 07 §Fixtures (Drop tracing), ST-55, ST-58, `arrays(d)`
**Codebase Evidence:** `front_end_limits_spec_test.rs:1229-1270` (`tok(id: u8)`); `String` releases print nothing, and `A0 {}` owns nothing.
**The Problem:** 4,096 leaves cannot have distinct `u8` ids, so a helper that double-frees one leaf and skips another passes.
**Resolution:** The suite's own `Tok` copy uses `u32` ids, builders give each leaf a distinct id, and the stub prints alloc and free totals. `arrays(d)` uses a `Tok` leaf (07, ST-46, ST-47, ST-55, ST-58).
**User Decision:** Authority: AI — delegated by --auto-design. Only viable option. Confidence: High. Challenger: converged, adding the totals (applied).

### PF-013: The old-vs-new comparisons could not be built where they were placed 🟠 MAJOR

**Dimension:** 7 Testability (and 10, 11)
**Location:** 07 Implementation Tests (an integration test); 03-02 Testing; 99 2.2.3, 3.2.1/3.3.1, 4.2.1/4.3.1, 5.3.1
**Codebase Evidence:** an integration test sees neither `#[cfg(test)]` nor `pub(crate)` items; `TypeTable.structs` is private (`types/table.rs:107`); several old walks are stage-object methods (`own/lower.rs:4898`, `codegen/function.rs:1842`). Tasks 3.2.1 and 4.2.1 delete walks before 3.3.1 and 4.3.1 compare against them, and "every … type" was undefined.
**The Problem:** The plan's main guard against its top risk could not be written. As specified it was also a large harness that no AR approved.
**Resolution:** In-crate unit tests. Each replacing task first moves its walk into `types/facts/reference.rs` (`#[cfg(test)]`, returning `None` past the old cutoff). One comparison loads the emission set, the standard library, and the ST shapes through the analysis entry, and compares facts and witnesses on declared structs, collected instances, signatures, and globals. A base size table is recorded in 1.1.2. Whole-program identity stays with the emission diff (AR-21) (07 §Old-vs-new comparisons, 99).
**User Decision:** Authority: AI — delegated by --auto-design (the smaller option; no new approval needed). Rejected: a shadow check at every query site (a new harness that needs owner approval, ships dead code, and runs the exponential old walks). Strongest counterargument: it checks a chosen type set, not every query. Confidence: High. Challenger: converged, adding the `None`-at-cutoff rule and the instance, signature, and global types (applied).
**Iteration 2 evidence (partial, fixed):** a reference walk that returns `None` at its old cutoff bounds depth, not work (the `Box` rule on `tree2` is about 2^32 steps), so the comparison could hang. Each reference walk now also has a step budget (100,000 steps per query).

### PF-014: The drop-cost fold needed engine features Phase 2 does not build 🟠 MAJOR

**Dimension:** 5 Dependency Issues (and 11)
**Location:** 03-06 §1-2, 99 6.2.1
**Codebase Evidence:** the Phase 2 engine is boolean, per declaration, and built in sema (`sema/mod.rs:481`); concrete instances exist only after `own.rs:577`; K, D, and the switch are emitter state (03-06 §6). K and D were to be measured before any helper existed.
**The Problem:** Phase 6 would have had to rework the Phase 2 engine, and the measurement could not be checked.
**Resolution:** An explicit-stack post-order in the emitter, memoized per concrete type, computes `leaves`, `depth`, and `no_expression`. K and D are measured in the new task 6.2.5, after helpers, array helpers, and the switch exist. AR-7's substance (bottom-up, a helper counts once) is kept (03-06, 99, AR-7 note).
**User Decision:** Authority: AI — delegated by --auto-design. Rejected: an integer fold over concrete instances in the engine (more machinery; crosses #147's direction). Strongest counterargument: it departs from AR-7's literal "by the engine". Confidence: High. Challenger: converged.

### PF-015: The forced-helper leg had no ASan mechanism 🟠 MAJOR

**Dimension:** 4 Completeness Gaps
**Location:** 03-06 §6, 07 Integration, 99 6.2.4
**Codebase Evidence:** `codegen_run_spec_test.rs:140`, `corpus_spec_test.rs:102`, `run_fault_spec_test.rs:86` build with plain `cc` and do not reference `RDC_ASAN`; `docker/scripts/asan-suite.sh:30-45` discovers suites by that marker; `Makefile:239` `PASSTHROUGH`.
**The Problem:** Setting the switch and rerunning the suites would not run ASan, which is the plan's only memory-safety check of the helper path.
**Resolution:** `docker/scripts/drop-helpers.sh` installs a `cc` wrapper that adds ASan to C99 builds only, as `asan-suite.sh` does, and proves ASan is active with a probe. It runs the three suites unchanged (`detect_leaks=0` for run-fault) and `fuzz-smoke`, with the switch passed through `PASSTHROUGH` (03-06, 07, 99).
**User Decision:** Authority: AI — delegated by --auto-design. Rejected: adding `RDC_ASAN` branches to three immutable spec suites (changes oracle files, and `make asan` would pick them up in normal mode). Confidence: Med-High. Challenger: diverged — it proposed the wrapper (a new option, better than both listed); adopted.

### PF-016: The emitter's struct ordering is quadratic (#171) 🟠 MAJOR

**Dimension:** 13 Codebase Alignment (Scope vs. Reality)
**Location:** 02 §The walks (absent); 03-07 timing evidence (the `S0..Sn` fixtures sort favourably)
**Codebase Evidence:** `codegen/program.rs:5654-5681`, called three times through `struct_units()`; probes: a reverse-named chain takes 6.0 s at 2,000 structs and 25.6 s at 4,000 (gdb in `order_struct_units`), against 0.83 s with favourable names.
**The Problem:** The plan's no-hang and linearity claims would depend on how users name structs, and the Phase 6 work reads `struct_units()`.
**Resolution:** AR-29: a linear pass that keeps today's order exactly (pass numbers in one dependency-order traversal, sorted by pass and input index), `struct_units()` computed once, ST-72, and a reverse-named margin shape and bench entry (01 FR-14, 03-06 §8, 07, 99 6.2.1). Filed as #171.
**User Decision:** ✅ User (2026-12-02): **Include in plan** (reserved: scope). Challenger: converged (include).
**Iteration 2 evidence (partial, fixed):** the struct-order comparison was placed in the integration test, which cannot see the private old pass (PF-013's root cause), and Success Criterion 4 required removing a reference that no task removed. It is now a `codegen` unit test against a `#[cfg(test)]` copy that task 7.3.1 removes. The pass formula now counts only the dependencies that are other units, as today's code does.

### PF-017: E11202's limit let 2-4 GiB types reach a toolchain that rejects them (#172) 🟠 MAJOR

**Dimension:** 2 Implicit Assumptions (and 9)
**Location:** 03-01 §5 ("`u32::MAX` … the `usize` every profile has, `spec/02-types.md`"); ST-26..ST-29
**Codebase Evidence:** SDK container probe: m68k-amigaos-gcc reports `type 'struct Big2' is too large` at 2^31 bytes and `size of array is too large` at 3 GiB, while host GCC accepts both; `spec/02-types.md:52` makes `usize` pointer-sized; the emitter types `usize`/`isize` as 32-bit (`types/layout.rs:20-24`).
**The Problem:** Programs between 2^31 and 2^32 − 1 bytes would be accepted and emit C the Amiga toolchain rejects, and ST-27 would pin that.
**Resolution:** AR-30: E11202 above 2^31 − 1 bytes on every profile, worded per profile ("larger than the largest size the profile's `isize` holds"). ST-26..ST-29 and the golden move to the 2^31 boundary, and ST-27 also builds the boundary type with m68k GCC (01 FR-4, 03-01 §6, 07). Filed as #172.
**User Decision:** ✅ User (2026-12-02): **2^31 − 1 on every profile** (reserved: spec ruling). Challenger: converged.

### PF-018: The E10228 report site's order was defined three ways 🟡 MINOR

**Dimension:** 1 Ambiguities
**Location:** AR-11 ("declaration order"), 03-02 ("table order (module, then declaration)"), AR-6 ("declaration/`BTreeMap` order")
**Codebase Evidence:** `TypeTable.structs` is a `BTreeMap` (`types/table.rs:107`), so it is alphabetical.
**Resolution:** Source order: modules in `loaded.modules` order, then declaration order. ST-33 and ST-63 gain reversed-order programs (03-02, 07).
**User Decision:** Authority: AI — delegated by --auto-design (applies AR-11's "declaration order"). Confidence: High.
**Iteration 2 evidence (partial, fixed):** AR-6's note now states the source order too.

### PF-019: One `has-drop` fact stood for two walks with different rules 🟡 MINOR

**Dimension:** 13 Codebase Alignment (Stale Assumptions)
**Location:** 03-05 §3
**Codebase Evidence:** `codegen/drop.rs:248-280` (`emits_drop`: arrays false) against `:49,91,168,232` (the `needs_drop` gate: true for an array of owners); `needs_drop` and `owns_drop` are identical wrappers (`drop.rs:283-289`, `own.rs:1991-1997`).
**Resolution:** `needs_drop` and `owns_drop` stay wrappers over the cached `duplicable`, and a separate `emits-drop` fact keeps the array arm (03-05, 99 5.2.3).
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-020: References and names that did not match the code 🟡 MINOR

**Dimension:** 12 Consistency (and 13 Phantom References)
**Location:** 03-01 (`abi_align_of`); 02 / AR-19 ("one table serves the host and the target layouts", `table.rs:1125-1130`); 03-03 line ranges; 03-02 `BitSet`/`ParamSet` and `reaches_overlay`/`overlay_reached`; 03-06 ("struct-unit order" for `Box` helpers); 00 Related Files; 99 Dependencies ("needs exact sizes for cycle marking"); 72 vs 75 walks
**Codebase Evidence:** only `AbiLayout::align_of` exists (`types/layout.rs:73`); the table is built once per profile (`sema/mod.rs:481`), and `:1115-1131` is a unit test; `check_box_element` is at `sema/items.rs:390-415`; `Box` helpers are sorted by element key (`codegen/program.rs:793-798`).
**Resolution:** Each reference is corrected. `ParamSet` and `overlay_reached` are used throughout. Related Files gains `codegen.rs`, `own/program.rs`, `v1_language_impl_test.rs`, `docker/scripts/drop-helpers.sh`, `AGENTS.md`, the roadmap, and `site/language/profiles.md`. The dependency note is restated, and 02 explains the 72-of-75 count.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.
**Iteration 2 evidence (partial, fixed):** AR-19 gains the correction note; 03-06's description of the `Box` block now matches `program.rs:802-822` (every prototype before any body); and ST-61 and ST-60 are named in the spec-author tasks.

### PF-021: The intended emitted-C changes were listed six different ways 🟡 MINOR

**Dimension:** 3 Logical Contradictions
**Location:** AR-21, 01 Compatibility and AC-3, FR-9, 00 Overview, 99 2.3.2/4.3.2, 03-07 Docs
**Resolution:** One list in 01 §Compatibility (#170 extents, #161 drops, the `borrow` signature, AR-9/AR-10 owner lifetimes, helpers), cited everywhere; AR-21 points to it.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-022: The emission-diff program set was undefined 🟡 MINOR

**Dimension:** 1 Ambiguities
**Location:** AR-4, AR-7, 01, 03-06 §2, 03-07 §Gates ("the stdlib", "all four profiles")
**Codebase Evidence:** `.opencode/agents/emission-integrity-auditor.md:30-32`; freestanding rejects `String` and `Box` (`spec/15-profiles.md:50-51`).
**Resolution:** The **emission set** is each program in `spec/tests/{run,corpus}/`, `examples/`, and `benchmarks/`, on each profile where the base accepts it. The standard library is covered through them, and the set is recorded in 1.1.2.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-023: FR-4 contradicted AR-28 on E11202's sites 🟡 MINOR

**Dimension:** 3 Logical Contradictions
**Location:** 01 FR-4 ("once, at its declaration") against AR-28, 03-01, ST-28, ST-29
**Resolution:** FR-4 restates AR-28's sites.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-024: The guard lists were incomplete 🟡 MINOR

**Dimension:** 7 Testability
**Location:** 99 red-phase tasks; 01 AC-2; 07 Timing (ST-25 as timing evidence)
**Codebase Evidence:** base probes: ST-25 prints `1048576` at once; ST-27, ST-30, ST-45, ST-46, and ST-53 already pass.
**Resolution:** 07 §Guards lists every guard, and each red-phase task names its own. ST-25 is a guard for FR-3, not timing evidence.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.
**Iteration 2 evidence (partial, fixed):** ST-13 (1.06-1.24 s) and ST-14 pass on the base, and ST-49 does by reasoning (a `raw` leaf answers "yes" at every depth), so all three are guards. Phase 4's open clause ("any case already equal at both depths") is now written into 07 §Guards. Red phases after Phase 1 run on the previous phase's head (1.1.2).

### PF-025: "Growing arguments" was tested per edge, against AR-27 for cycles that close 🟡 MINOR

**Dimension:** 9 Edge Cases
**Location:** 03-02 §By-value cycles ("an argument term strictly contains a parameter")
**Codebase Evidence:** probe: `struct A<T>{ b: B<W<T>>; } struct B<U>{ a: A<i32>; }` reports E10305 twice today, though its instances close at `A<i32>`.
**Resolution:** A parameter expansion graph: E10305 only for a cycle through an expanding edge, otherwise E10228. ST-66 is added.
**User Decision:** Authority: AI — delegated by --auto-design (applies AR-27's wording). Confidence: High.

### PF-026: Existing unit tests the design breaks were not listed 🟡 MINOR

**Dimension:** 13 Codebase Alignment (Test Impact)
**Location:** 03-04 Testing ("carried over unchanged"); 99 2.3.1
**Codebase Evidence:** `borrow.rs:452-572` passes made-up `fields` closures, and `:559-571` pins the cutoff's `true`; `types/table.rs:902-1187` builds tables by hand with `structs.insert`.
**Resolution:** The borrow tests are rebuilt from source and the cutoff test is inverted. The hand-built table tests are rebuilt through `TypeTable::build` (the `consts/tests.rs:146` pattern) (03-02, 03-04, 07, 99).
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-027: Drop-helper design gaps 🟡 MINOR

**Dimension:** 4 Completeness Gaps (and 3)
**Location:** 03-06 §3-5, Overview; 01 FR-12; 03-07 §Stack bound
**Codebase Evidence:** `drop.rs:179-183,216-243` (the expression form's `None`); `codegen/guards.rs:2029-2032` (a fixed-array temporary in the expression form); `program.rs:802-822` (`Box` prototypes and bodies in one block); helpers and `Box` helpers call each other.
**Resolution:**
- a `no_expression` result in the cost pass;
- array helpers for both the statement and the expression form;
- one block with every prototype before any body;
- FR-12 and 03-07 name D as the second stack bound;
- the 4,095-character claim narrowed to what K and D can guarantee.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-028: New user-visible rejections were missing from the change list 🟡 MINOR

**Dimension:** 4 Completeness Gaps
**Location:** AR-25, 03-07 Docs, AR-24 matrix
**Codebase Evidence:** probe: a 40-level owned module `let` is accepted today and 3 levels gives E11106; `sema/call.rs:2239-2245` (the hook ABI check) reads `duplicable`; a `sizeof` cycle reports E10226 today.
**Resolution:** ST-74 is added. CHANGELOG "Changed" lists E11106, the hook ABI rejection, E10226 → E10224, and the code change for a cycle through an argument.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-029: Drop-helper names needed family-prefix reservation 🟡 MINOR

**Dimension:** 13 Codebase Alignment (Convention Violations)
**Location:** 03-06 §3 (exact names only)
**Codebase Evidence:** `GENERATED_HELPER_FAMILIES` (`codegen.rs:1641-1645`); probe: a generic `drop<T>` instance is emitted as `cl_drop__S`.
**Resolution:** `cl_drop__` and `cl_drop_arr__` join the families, with a pin that a user `drop<T>` keeps one symbol in both modes.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-030: Where the work counter lived contradicted itself 🟡 MINOR

**Dimension:** 7 Testability
**Location:** 03-02 (`#[cfg(test)]` or `pub(crate)`), 03-07 ("impl tests"), 07 (unit tests)
**Resolution:** A `#[cfg(test)]` field on each `TypeFacts`, read by unit tests in `types/facts`, one per table, so parallel tests do not disturb each other.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-031: Some expected outputs were not concrete, and ST-7 narrowed AR-24 🟡 MINOR

**Dimension:** 7 Testability (and 12)
**Location:** 07 ST-7, ST-30, ST-45
**Codebase Evidence:** probes: ST-45 gives three E10207 today; ST-30's second program adds an E10224.
**Resolution:** ST-7 runs AR-24's full matrix (including copy-then-use and the conditional drop) at chain 31, 32, 40, and 64, with chain 31 as the oracle. ST-30 and ST-45 give exact diagnostics.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-032: The task verify named a suite that did not exist yet, and no step captured base sizes 🟡 MINOR

**Dimension:** 11 Ordering & Sequencing
**Location:** 99 Task verify; 1.3.1
**Resolution:** 1.1.1 creates both suites (the impl suite empty), and 1.1.2 records the base size table and the emission set.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-033: The spec amendment list was incomplete 🟡 MINOR

**Dimension:** 4 Completeness Gaps
**Location:** 99 1.1.1, 2.1.1; 03-07 Docs
**Codebase Evidence:** `spec/07-structs.md:255-292` (§10 says self-reference only through `raw`; §11's table); `spec/15-profiles.md:32-39,133-138`; `site/language/profiles.md:76`; `spec/lineage.md:95` (`Box<Node>?`).
**Resolution:** The amendments are added:
- the §11 row;
- the spec-15 rule row and table row;
- the site list;
- §10's opening sentence naming `Box<T>?` beside `raw`. That sentence is part of writing STR-26 into §10 under AR-11, and its help text already names `Box<T>?`; the semantics reviewer checks it.
**User Decision:** Authority: AI — delegated by --auto-design (within the owner's AR-11 and AR-13 rulings). Confidence: Med — the owner may prefer §10's sentence unchanged.
**Iteration 2 evidence (reopened on authority, fixed):** rewriting §10's opening sentence changes normative chapter text beyond AR-11's ruling, which covered STR-26, its code, its message, and its help. The delegated scope excludes that. The change is withdrawn (§10's sentence stays), and the question is filed for the owner as #175. The other amendments (the §11 row, the spec-15 rows, the site list) stand under AR-11 and AR-13.

### PF-034: `stores_view_storage` had no spec case 🟡 MINOR

**Dimension:** 4 Completeness Gaps
**Location:** 07 (no global in any ST); FR-8
**Codebase Evidence:** `codegen/program.rs:2921-2939` (no memo); probe: a `diamond(22)` global takes 13.6 s.
**Resolution:** ST-75 (a deep chain global and a `diamond(22)` global), in Phase 5.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.
**Iteration 2 evidence (partial, fixed):** ST-75's `diamond(22)` global took 11.8 s on the base, a marginal red signal; it now uses `diamond(24)` (about 45 s).

### PF-035: The new suite's ASan and runner conventions were unstated 🟡 MINOR

**Dimension:** 7 Testability
**Location:** 07 §Fixtures (Builds; ST-20 runs on hosted-amiga and freestanding)
**Codebase Evidence:** `front_end_limits_spec_test.rs:248-292`; `amiga_a500_spec_test.rs:90`; `eval_emission_integrity_spec_test.rs:515`.
**Resolution:** The suite builds strict always and ASan when `RDC_ASAN` is set. Hosted-amiga cases skip without the toolchain, and freestanding cases use the host freestanding build.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.
**Iteration 2 evidence (partial, fixed):** the stated strict flags now include `-Wall -Wextra -Werror`, as `accept_and_run` passes.

### PF-036: A by-value cycle left unrelated extents unresolved 🟡 MINOR

**Dimension:** 9 Edge Cases
**Location:** 03-01 §3 (a cyclic component leaves its pending extents unresolved)
**Resolution:** Pending extents are their own size-graph nodes, so only extents inside a cycle stay unresolved. ST-73 adds `u8[N]` inside a by-value cycle (one E10228, no E10224).
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-037: The by-value polymorphic form with a use had no case 🟡 MINOR

**Dimension:** 4 Completeness Gaps
**Location:** 02 Gap 3; 07 ST-36
**Codebase Evidence:** probes: `struct L<T> { v: T; next: L<L<T>>; }` reports one E10305 alone, and hangs with `func f(take w: L<i32>)`.
**Resolution:** 02's wording is corrected, and ST-36 gains the use (exactly one E10305 within 10 s).
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-038: `holds_raw_pointer` and `can_hold_pointer` have identical rules 🔵 OBSERVATION

**Dimension:** 13 Codebase Alignment (Redundancy)
**Codebase Evidence:** `own/statement_owners.rs:401-418`, `borrow.rs:230-252` (uncapped, the same leaves and edges).
**Resolution:** One fact serves both wrappers (03-04, 99 4.2.2).
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-039: Three separate SCC passes were planned 🔵 OBSERVATION

**Dimension:** 11 Ordering & Sequencing
**Location:** 03-01 (`size_components`), 03-02 (`facts/graph.rs`, `facts/cycles.rs`)
**Resolution:** One iterative SCC routine in `types/facts/graph.rs`, created in Phase 1 and shared by the size graph and the cycle check. Facts use the worklist (PF-005).
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.


### PF-040: Known limitations missed confirmed defects, and §23 claimed no stack overflow 🟡 MINOR

**Dimension:** 4 Completeness Gaps
**Location:** the modification set (AGENTS.md prime directive); `docs/known-limitations.md` §23 ("cannot overflow their stack on deep input")
**Codebase Evidence:** probe: `cycle(40)` with `func f(v: C0): C0` aborts with "thread 'main' has overflowed its stack" (`cycle(3)` and `cycle(33)` report E10305 once per member). Also, with no row and no issue: a 40-level `volatile` overlay is accepted; `sizeof` of a 40-level chain reports a false E10224; diamonds and branching chains are exponential; and the polymorphic `Box` hang. The #170 row added in iteration 1 placed the false E10200 at the declaration, but it occurs at a call.
**Resolution:** filed #173 (the crash) and #174 (the other cutoff symptoms). Added their §8 rows and site bullets, qualified §23's sentence, and corrected the #170 row. 03-07 and the docs tasks remove or narrow each row in the phase that fixes it.
**User Decision:** Authority: AI — delegated by --auto-design (the AGENTS.md prime directive and the standing issue permission). Confidence: High.

### PF-041: Phase 7 had no review or commit step 🟡 MINOR

**Dimension:** 4 Completeness Gaps
**Location:** 99 Phase 7 (present at dae3d9f1); 03-07 §Reviews assigns Phase 7 a correctness reviewer
**Resolution:** task 7.3.2 now runs the plan gate, then the review, then the commit and push (still 60 tasks).
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

### PF-042: Status drift between the index, the report, and the roadmap 🔵 OBSERVATION

**Dimension:** 12 Consistency
**Location:** 00-index status; this report's status; `plans/00-roadmap.md:650-654`
**Resolution:** the index and this report both say Plan Preflighted. The roadmap rows PLAN-54 and DEF-613..616 move to 🔬 in the same commit, and rows for #171..#174 are added.
**User Decision:** Authority: AI — delegated by --auto-design. Confidence: High.

---

### Adversarial questions

- *What assumption from planning is the review confirming?* That "summaries per declaration" is the
  right abstraction. PF-001 and PF-002 show it holds only with substitution-aware edges and
  dependencies keyed across facts. The probes used shapes the plan did not write (types reached
  through arguments, the closing mixed cycle, the branching chain).
- *What standard might this violate?* C99's translation limits and the target toolchains' object
  limits. m68k GCC's limit was verified; vbcc's was not.
- *What would a domain expert flag?* The termination of witness search on growing instances (the
  instance-cap skip) and the budget-unknown → E10224 mapping. Both are recorded with reopen
  triggers.
