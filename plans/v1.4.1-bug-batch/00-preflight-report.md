# Preflight Report: T-08 v1.4.1 bug batch

> **Status**: ✅ PREFLIGHT PASSED: all 34 findings resolved (3 iterations; see the final verdict at the end)
> **Iteration**: 1 (first scan), then 2 and 3 below
> **Artifact**: lightweight task mini-plan at `plans/v1.4.1-bug-batch/99-execution-plan.md` (git blob `003772f175dfbab9119df15975db926dfd38c9af`, untracked)
> **Audit target**: that one file. **Context documents**: issues #185–#193 and their comments, `RELEASE.md`, `AGENTS.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, `compiler/src/**`, `compiler/tests/**`, `compiler/runtime/*.c`, `docker/scripts/{asan,ubsan}-suite.sh`, and `plans/vscode-marketplace-v1.3.0/99-execution-plan.md` (as an example of an earlier release plan).
> **Codebase grounded**: about 40 source and test files examined; 31 references checked (24 correct, 4 with the wrong line, 3 ambiguous). Four claims were reproduced with `target/debug/clc` at `282d1869`.
> **Independence**: uniform-effort (same model, separate contexts: 4 cluster auditors and 1 blind challenger)
> **Mode**: `--auto-design` (root invocation `preflight-v141-20261203`, policy version 1); strict scope. `--auto-commit` is not a preflight option and gives no commit authority here.
> **Last Updated**: 2026-12-03

The plan was written in an earlier session, so this is not a same-session review. Domain lenses: compiler and language, plus the release process.

## Codebase Context Summary

**Tech stack:** a std-only Rust workspace (`compiler/`) that emits C99. The runtime shims are C. Gates run in the Docker SDK.
**Architecture:** lex → parse → resolve → sema → own (instance checks, lowering) → ir → codegen. Constants are folded in `consts/`. The whole compiler runs on one 512 MiB stack thread (`compiler/src/stack.rs:25`).
**Key files:** `parse/types.rs`, `sema/{stmt,expr,mod,call,tests}.rs`, `codegen/{types,program,init}.rs`, `own/{instance_check,lower,call}.rs`, `consts/mod.rs`, `types/table/sizes.rs`, `types/facts/graph.rs`, `compiler/tests/{deep_type_walks_spec_test,front_end_limits_impl_test,v11_language_surfaces_impl_test,deep_type_walks_impl_test}.rs`.

**Confirmed claims:** every root-cause function the plan names exists, at about the line it gives. The `cl_zero` macro exists in all three shims, and the freestanding shim defines its own `memset`. Zeroing with `memset` gives the same result as `= {0}` for every emitted field kind. `empty_state` returns `{0}` for enums. `collect_slice_types` ignores `Func`. #192's root cause is in `own/lower.rs`, not in `ir/mono.rs`. The `RELEASE.md` step ranges, the version files, and the "both changelogs" (`RELEASE.md:47`) are correct. The Task verify command is valid. The `?` guard for #185 is correct on its own.

## Summary by Dimension

| # | Dimension | Findings | Highest |
|---|---|---|---|
| 1 | Ambiguities | 3 | 🟠 |
| 2 | Implicit Assumptions | 2 | 🟠 |
| 3 | Logical Contradictions | 2 | 🟠 |
| 4 | Completeness Gaps | 6 | 🟠 |
| 5 | Dependency Issues | 1 | 🟡 |
| 6 | Feasibility Concerns | 1 | 🟠 |
| 7 | Testability | 3 | 🟠 |
| 8 | Security Blind Spots | 1 | 🟠 |
| 9 | Edge Cases | 2 | 🟡 |
| 10 | Scope Creep Indicators | 0 | — |
| 11 | Ordering & Sequencing | 2 | 🟠 |
| 12 | Consistency | 1 | 🟡 |
| 13 | Codebase Alignment | 1 | 🟡 |

## Summary by Severity

| Severity | Count | Status |
|---|---|---|
| CRITICAL | 0 | — |
| MAJOR | 11 | Resolution recorded for all 11 (delegated); fixes not applied |
| MINOR | 14 | Resolution recorded for all 14 (delegated); fixes not applied |
| OBSERVATION | 0 | — |

**Shared provenance for every delegated resolution below.**

| Field | Value |
|---|---|
| Authority | AI, delegated by `--auto-design` |
| Policy version | 1 |
| Root invocation ID | `preflight-v141-20261203` |
| Objective | Fix #185–#193, each with a regression that fails before its fix, and ship v1.4.1 without leaving stale known-limitations rows or wrongly closed issues |
| Eligibility | Testing strategy, compiler mechanism, or implementation sequencing, inside the plan's confirmed scope (the nine issues' Expected sections) |
| Common reopen trigger | The owner narrows or widens the batch scope, or a reproduction contradicts the evidence cited |

Out-of-scope defects are filed as issues under the standing permission in `AGENTS.md`; none is fixed in this batch. Each per-finding entry adds its own decision, evidence, rejected options, strongest counterargument, confidence, and reopen trigger.

---

## MAJOR

### PF-001: Known-limitations edits come after nine per-task commits 🟠 MAJOR
**Dimension:** Ordering and sequencing / logical contradiction
**Location:** plan lines 89–91 ("Commit … after each green task"), and T-08.10 (lines 118–121, "the batch commit")
**Codebase evidence:** the prime directive in `AGENTS.md` says the edits go in the same change. Every issue has live rows: `docs/known-limitations.md:356–359,364,367–369,670–671`, mirrored in `site/guide/known-limitations.md:128–169`.
**Problem:** with the current order, each fix commit ships a row that describes a bug the same commit fixed. The plan also mentions a "batch commit" that does not exist in a per-task model.
**Options:** (A) each fix task edits its own rows in both files in the same commit; T-08.10 becomes a final sweep; T-08.11 re-evaluates after review fixes. (B) one squash commit for the whole batch.
**Recommendation:** A. It keeps per-task commits (easy to bisect and revert) and follows the prime directive.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. Evidence: `AGENTS.md` prime directive and the rows listed above. Rejected: B (loses per-task bisect and revert). Counterargument: nine edits each to two docs files. Confidence: High. Hardening: Challenger converged. Reopen: the owner prefers one squash commit.

### PF-002: #185 array suffix has the same root cause and is not guarded 🟠 MAJOR
**Dimension:** Completeness gap
**Location:** Analysis row #185 (line 32); T-08.1
**Codebase evidence:** the extents loop `parse/types.rs:74` runs while `pending_gt > 0`, in the same way `?` is taken at `:35`. Reproduced: `let a: G<G<i32>>[2]` reports `E10200 … 'G<G<i32>>[2]' to 'G<G<i32>[2]>'`. A comment on #185 reports this shape.
**Problem:** guarding only `?` fixes half of #185, but T-08.15 would close the issue.
**Options:** (A) guard the extents loop too and add a `[2]` case. (B) scope the shape out, file it, and keep #185 open.
**Recommendation:** A. It is the same one-condition guard in the same function, for a shape the issue itself reports.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. The comma form (`P<i32, G<i32>>, y`, issue #169) and the `>=`/`>>=` split stay out of scope: #169 is already open, and `>=`/`>>=` gets a new issue. Counterargument: it widens a parser change. The existing extent suites and the spec corpus guard against regressions. Confidence: High. Hardening: Challenger converged. Reopen: the extents guard breaks a spec golden.

### PF-003: #186 fix double-reports and breaks an existing pin 🟠 MAJOR
**Dimension:** Logical contradiction / test impact
**Location:** Analysis row #186 (line 33); T-08.2 (lines 98–100)
**Codebase evidence:** `sema/expr.rs:1457–1463` (the literal check already reports `E10207` for `let v = Ov {}`). `sema/stmt.rs:129–140` (the inferred branch). `sema/tests.rs:326–337` pins exactly `["E10203","E10207"]` for `let regs = Reg { ctrl: 0 };`. Measured today: the declared form `let w: S0 = S0 {};` already reports twice.
**Problem:** the plan's reason for its design ("the declared form keeps one report") is wrong. Its fix would add a second report on the common inferred shape and fail the unit pin. The regression ("E10207 at each local") gives no count or span, so a duplicate report would still pass.
**Options:** (A) skip the inferred check when the initializer is a struct literal whose own struct is the overlay. Pin exactly one report per local at the name span, and add `let v = S0 {}` as a one-report control. (B) accept two reports and update the pin. (C) generic dedupe of diagnostics by site.
**Recommendation:** A. The pin stays green without an edit, and the rule is exact. C would be new infrastructure.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. A wrapper literal (`Wrap { r: Reg {} }`) reports both the inner and the containment violation, by design. The existing double report on the declared form gets a new issue. Rejected: B (changes a pinned count), C (new infrastructure). Counterargument: the rule is a special case. Confidence: High. Hardening: Challenger converged. Reopen: STR-16 text requires one report per statement.

### PF-004: #189 design: projections matched by name + start; readers incomplete 🟠 MAJOR
**Dimension:** Codebase alignment (stale assumption, impact blindness) / feasibility
**Location:** Analysis row #189 (line 36); D3 (lines 61–66); T-08.5 ("both audits")
**Codebase evidence:** a dotted chain passes one shared `name.span` for every segment (`sema/expr.rs:782–795`). Uses match a projection by name and `span.start` (`own/instance_check.rs:2324–2328`). There are five readers: `instance_check.rs:2014`, `:2312`, `:2412`, `sema/call.rs:1798`, and `sema/expr.rs:1832`. Reproduced: with `U = W<W<i32>>`, `c.v.v` is wrongly **rejected** (`E10200`), which is the plan's own "accepted and prints 7" case. With `U = W<i32>` it is wrongly accepted. The store shape `c.v.v = 1` and the parenthesized shape `(c.v).v` are also accepted, and their emitted C does not build.
**Problem:** adding a path to `OpaqueProjection` without changing the matching key leaves the positive case red. D3's "file it if a different cause" resolves to "same cause". "Both audits" leaves out three readers.
**Options:** (A) key projections by the full path (segment spans), update all five readers, make the related false rejection and the store and parenthesized shapes required cases, pin the `E10212` span, and file the via-local shape (`let d = c.v; d.v`). (B) fix only the reported negative and file the rest.
**Recommendation:** A. B cannot pass the plan's own positive case.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. Rejected: B (infeasible against the positive case). Counterargument: it is the largest change in a patch batch. Confidence: Med-High, which would change if segment spans are not available at the `Qualified` site. Hardening: Challenger converged. Reopen: segment spans cannot be recovered without a parser change.

### PF-005: #189 path resolution can skip the `unsafe` gate through a raw step 🟠 MAJOR
**Dimension:** Security blind spot
**Location:** T-08.5
**Codebase evidence:** `struct R { v: raw W<i32>; }` passed to `g<U>(c: U) { let q = c.v.v; }` is accepted. The concrete form reports `E10600`. The gate checks only the projection base (`instance_check.rs:2036`), and `resolved_member_ty` steps through `Raw` without a check (`:2394–2400`).
**Problem:** a path resolver that reuses `resolved_member_ty` approves the chain while skipping a required `unsafe`.
**Options:** (A) check `unsafe` at every raw step in the new resolver, and add a negative case. (B) file it separately, keep a known-limitations row, and require only that the resolver adds no new bypass.
**Recommendation:** A. #189's Expected section asks that the instance be checked "as … does for a concrete value", and the concrete value reports `E10600`. So this falls inside the issue's own acceptance text, not outside it. The check sits in code the batch rewrites anyway.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. Rejected: B (it ships a known soundness gap through rewritten code, against the issue's own Expected section). Counterargument (challenger): it is a different gate that exists independently, and strict scope says to file it. Reconciliation: before this batch the chain is never resolved, so the bypass is part of the unchecked-chain defect itself. Confidence: Med, which would change if the owner reads #189 narrowly. Hardening: **Challenger diverged** (picked B). The pick was kept, with the reasoning above. Reopen: the owner narrows #189 to the missing-member diagnostic.

### PF-006: #193 root cause is incomplete; the plan's fix cannot meet its bound 🟠 MAJOR
**Dimension:** Feasibility / codebase alignment (scope vs reality)
**Location:** Analysis row #193 (line 40); D5 (lines 71–75)
**Codebase evidence:** 30,000 constants that do not reference each other already take 75 s in debug and 12.3 s in release, and the time is spent after sema. The O(n²) `global_init_order` is at `codegen/init.rs:69–121`. The second per-link recursion runs `own/lower.rs:966` → `value_initializer_is_stable` `:7791` → `stable_const_initializer` `:7857`, with a fresh visited set on each read and a fresh `ConstFolder` at `:989`. The first two measurements were reproduced; the profile split is unverified.
**Problem:** fixing only `consts/mod.rs` leaves both the stack growth and a quadratic walk in lowering. "Unclassified references" are not defined.
**Options:** (A) profile, then fix folding, the lowering recursion, and the init-order loop. (B) fix folding only, bound a sema-only run, and file the rest. (C) fix folding and the lowering recursion (memoize per `GlobalId`, iterative); file the `global_init_order` quadratic, which also hits non-chained globals, and narrow the known-limitations row to it.
**Recommendation:** C, after a quick profile that confirms there is no third hot spot. It meets the issue's "bounded stack" Expected text. The init-order cost is a separate defect that is not specific to constants.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: C, plus a profiling step at the start of T-08.9 and a definition of the classified initializer shapes (any module-constant name reference inside arithmetic, cast, or parenthesized initializers, in the same module or another). Rejected: A (widens into codegen ordering for all globals), B (leaves the stack hazard). Counterargument: whole-compile "linear time" stays unmet until the filed issue is fixed. Confidence: Med-High. Hardening: Challenger converged. Reopen: the profile shows a third hot spot specific to constants.

### PF-007: #193 test design: "test-only depth pin" and "time bound" are undefined 🟠 MAJOR
**Dimension:** Testability / Complexity Escalation Gate
**Location:** Analysis row #193 (line 40); T-08.9 (lines 114–117)
**Codebase evidence:** the spec suite runs `clc` as a child process, where `#[cfg(test)]` code does not exist. An existing hook fits: `spawn_with_stack(COMPILER_STACK_BYTES / divisor, …)` at `compiler/tests/front_end_limits_impl_test.rs:192–213`. A 30,000-constant debug run takes at least 75 s after the fix, because of the init-order cost.
**Problem:** if the "pin" is a new compiler hook, it is an unapproved new test surface. Otherwise it cannot be seen. The time bound has no value, so neither the red run nor the green run is defined.
**Options:** (A) in an impl test, compile a 5,000-constant chain in-process on `COMPILER_STACK_BYTES / 256` (2 MiB; about 24 MB is needed before the fix), with a 10-constant control on the same stack. In the spec suite, add a CPU-bounded child run whose bound comes from the measured post-fix time, and state that basis. Run 30,000 once by hand and record it as evidence. (B) a new compiler test hook (needs owner approval).
**Recommendation:** A. No new surface, and the stack test checks both PF-006 fixes.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. Rejected: B (needs a complexity approval that auto-design cannot give). Counterargument: a smaller n does not show the 30,000 case directly; the manual evidence run covers that. Confidence: Med, which would change if the driver needs more than 2 MiB for the control. Then use the smallest divisor at which the control passes, with a 4× margin under the pre-fix need. Hardening: the challenger converged and refined the n and stack size.

### PF-008: #190 time bound undefined; the red run hangs without a limit 🟠 MAJOR
**Dimension:** Testability / feasibility
**Location:** Analysis row #190 (line 37); T-08.6 (lines 108–109)
**Codebase evidence:** the pattern to copy bounds `clc` and the built program (`deep_type_walks_spec_test.rs:160–226`, constants `:48`, `:55`), but `build_c` (`:334–349`) runs `cc` without a limit. Before the fix, 5,000 levels take 662 s and 1.4 GB in GCC. After the patch they take about 2.7 s.
**Problem:** before the fix, the case hangs for about 11 minutes, or until the sanitizer suite times out at 900 s. It does not fail cleanly.
**Options:** (A) run `cc` through `run_bounded` with a named 60 s CPU limit (basis: about 2.7 s fixed against 662 s broken; it matches `LONG_CHAIN_TIMEOUT`). (B) add a tight 1,000-level red case as well.
**Recommendation:** A. One case gives a clean red and a clear basis.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. Rejected: B (a second case for little extra signal in a patch batch). Counterargument: a 60 s bound would let a partial regression to 30 s pass. Confidence: High. Hardening: Challenger converged. Reopen: the post-fix time under the Docker SDK is more than 12 s.

### PF-009: Emission-changing tasks would commit with broken existing pins 🟠 MAJOR
**Dimension:** Completeness gap (test impact) / ordering
**Location:** Analysis row #191 (line 38); D2 (lines 56–60); the Task verify line (line 144)
**Codebase evidence:** the `box` rename breaks `compiler/tests/v11_language_surfaces_impl_test.rs:213` and `compiler/tests/deep_type_walks_impl_test.rs:563,568`. The scoped Task verify runs only the new suite.
**Problem:** T-08.7 would commit a red tree, which would first show at T-08.11. Pins that are not named would invite an unplanned "fix the test" edit.
**Options:** (A) name the three pins as intended updates in T-08.7. Tasks that change emission or diagnostics (T-08.2, .3, .4, .5, .6, .7, .8) run `cargo test --workspace` before they commit. (B) keep the scoped verify and accept breakage until T-08.11.
**Recommendation:** A. A scoped verify is not safe for shared emission code, under the test-selection rules.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. Rejected: B (commits a red tree). Counterargument: it adds minutes to each task. Confidence: High. Hardening: Challenger converged.

### PF-010: #192 fallback is unsafe, and the GN<T> variant is not covered 🟠 MAJOR
**Dimension:** Edge cases / completeness gap
**Location:** Analysis row #192 (line 39); D6; T-08.8
**Codebase evidence:** `materialized_ty` exists because a dot-call result can still name the callee's type parameter (`own/lower.rs:2776–2798`). Resolving in the callee's declaring module is feasible through the pattern at `own/call.rs:964–990`. The issue and `docs/known-limitations.md:357` name `GN<T> { kids: Array<GN<T>> }`.
**Problem:** the fallback ("skip a callee name that is also an enclosing type parameter") leaves the callee's `T` in place to be read as the enclosing `T`. For scalars, that is a silent wrong type. The plan gives no trigger for it. Without a `GN<T>` case, the row cannot honestly be removed and #192 cannot honestly be closed.
**Options:** (A) drop the fallback, resolve in the callee module, and add a `GN<T>` case (narrow the row and file if it has a different cause). (B) keep the fallback with an explicit trigger.
**Recommendation:** A.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. Rejected: B (a heuristic that can produce a silent wrong type). Counterargument: callee-scope resolution touches every generic call; the emission-integrity review and the generic suites guard it. Confidence: Med-High. Hardening: Challenger converged.

### PF-011: Release control gaps 🟠 MAJOR
**Dimension:** Ordering and sequencing / completeness gap
**Location:** D8 (lines 83–85); T-08.12–T-08.15 (lines 126–142)
**Codebase evidence:** `RELEASE.md:5–6` requires go-ahead for every step that publishes or pushes. Step 1 at `:44` has no task. Step 11 at `:90–91` installs on Linux and Windows. Step 12 at `:92` closes issues. A published Marketplace version cannot be published again (`:102–104`). The v1.4.0 waiver was recorded in commit `282d1869`.
**Problem:** irreversible steps (tag push, Marketplace publish, `gh release create`, the `main` fast-forward) have no approval stops. Step 1 is missing, and so is the release branch that "fast-forward `main`" implies. D8's "records nothing" contradicts the earlier practice. Step 11 Windows conflicts with a waived step 9. "Post the issue comments" does not match step 12.
**Options:** (A) add the missing steps and approval stops to the plan. (B) rely on `RELEASE.md` by reference.
**Recommendation:** A. The plan is the executor's checklist, and the publish cannot be undone.
**User Decision:** Authority: AI, delegated by --auto-design. Decision: A. Add step 1 with a named release branch. Mark the tag push, the extension publish, the release creation, and the `main` push as approval steps. Close the fixed issues with a release link after approval. Run step 11 on Linux only when Windows is waived. Record any waiver in the release commit and the roadmap row. Confidence: High. Hardening: Challenger converged. This records the plan text only; every publish action still needs the owner's go-ahead at the time.

## MINOR

All MINOR findings use the shared provenance above with the confirmed resolution "apply the fix". No challenger was needed, by policy.

| ID | Dimension | Location | Problem (evidence) | Resolution |
|---|---|---|---|---|
| PF-012 | Dependency / consistency | lines 91, 96, 38 | "T-08.1–T-08.9 are independent", but T-08.1 creates the suite. The `:2191` cite is `emitted_within`, not the CPU limit. The CPU limit is `run_bounded` at `deep_type_walks_spec_test.rs:160–226`. The `box` parameter is at `program.rs:808,825`, not `:829`. | "T-08.1 first; then T-08.2–T-08.9 in any order". Correct the citations. |
| PF-013 | Testability | D2; T-08.1 | Naming `RDC_ASAN` or `RDC_UBSAN` only enrolls the suite (`asan-suite.sh:45`, `ubsan-suite.sh:71`). The pattern to copy reads only `RDC_ASAN` and drops `-Werror` under it (`:398–408`). So under ASan the #187 case cannot fail before its fix. | Always run the strict compile-only build (`STRICT_FLAGS`). Add the sanitized build and run on top of it, reading both variables (UBSan pattern: `compiler_robustness_spec_test.rs:114,280`). |
| PF-014 | Consistency | lines 13, 58, 145 | "one case per issue" and "9 cases" are wrong: there are at least 15. D2 cites `empty_state` unit pins as an example, but no test in `compiler/tests` pins `empty_state`. | Say "nine issue groups" and state the real case count after the fixes. Drop the `empty_state` example. |
| PF-015 | Completeness | #188 row; T-08.4 | No case covers the generic `W<func(Ov[]): u8>` from the issue or the plain parameter `func use(f: func(Ov[]): u8)`. A row slice inside a function-pointer field (`func(P[][2]): u8`) is still emitted after the struct (`codegen.rs:868–870`). | Add both cases. File the row-slice ordering issue and give it a known-limitations row. |
| PF-016 | Convention | T-08.9 (lines 116–117) | `consts/mod.rs` is already 774 lines. The standard says to assess a file at about 700 lines and to split by concern, not because it passes an "about 850" mark. | Put the dependency walker in `consts/deps.rs` because it is a separate concern. Drop the 850 trigger. |
| PF-017 | Redundancy | #193 row | `SizeGraph`/`expr_deps` (`types/table/sizes.rs:212–219,294–335`) and the explicit-stack Tarjan (`types/facts/graph.rs:14–60`) already exist. Where the index is built is not stated, so it may be rebuilt for every `ConstFolder` (`lower.rs:989`). | Reuse `Graph` and follow the `expr_deps` rules. Build the index once per compilation, or lazily per module. |
| PF-018 | Ambiguity | lines 20–21 | "#186's argument and literal call sites" is not defined. Local `const` bindings never call `check_overlay_value` (`sema/stmt.rs:172`). | Give examples of the excluded shapes (`f(G<S0> {})`). File one issue for the argument and `const` sites. Narrow row `:368` instead of removing it. |
| PF-019 | Completeness | Tasks | There is no implementation-test step. `empty_states_match_the_drop_contract` (`codegen/types.rs:566–575`) has no enum case. The consts work list and the #189 path resolution have no unit tests. | Add impl tests: an enum assertion, unit tests for the work list (including cycles), and unit tests for path resolution. |
| PF-020 | Completeness | Tasks | The plan does not say when the T-08 roadmap row and the plan's progress header change (`plans/00-roadmap.md:686`). | Move the row to 🔄 at T-08.1 and to ✅ at T-08.15. Update the progress header after each task. |
| PF-021 | Completeness | T-08.12 | The plan has no `make site-check`, no sweep for old version strings, and no replacement of `CHANGELOG.md` `[Unreleased]`. These files still say 1.4.0: `README.md`, `docs/`, `site/status.md`, `site/project/brief.md`, `HomePage.vue`, and `Layout.vue`. `site/blog/` is history and must stay unchanged. | Add `make site-check` and a grep sweep that excludes `site/blog/`. Replace `[Unreleased]` with a 1.4.1 entry. |
| PF-022 | Completeness (impact) | Risks table | The `empty_state` change reaches about 70 callers through `codegen.rs:1000`, and every enum-typed hoisted local changes from `{0}` to `0`. The Risks table does not list it. | Add a Risks row guarded by the emission diff at T-08.11. |
| PF-023 | Implicit assumption | Risks (#190 row) | Freestanding builds with `-fno-builtin` (`bench-shape.sh:30`), so `cl_zero` becomes a call to a byte loop. `bench-compare` is not part of the gate. The helper is called only on closing and unreachable returns (`cleanup.rs:533,913`). | Run `make bench` and `bench-compare` against 1.4.0 at T-08.11, and record the size change. |
| PF-024 | Edge case | T-08.10 | After #190, a deep-type local `let v: S5000 = S5000 {}` still spells `{0}`. That adds about 20 s and hits `-Wmissing-braces` (the #179 family). `deep_type_walks_spec_test.rs:2273–2294` caps its strict build at 500 levels, citing #190. | T-08.10 keeps a narrowed #190 row for deep-type locals. Leave the spec suite as it is: raising its cap needs a ruling, so file it. |
| PF-025 | Edge case | D5 | Only successful folds are cached (`consts/mod.rs:519–524`). A long chain with a non-constant head, or a long cycle, still recurses through the fallback. | Cache finished negative results per key and detect cycles inside the work list. Add a case for a non-constant head and a case for a long cycle. |

## Adversarial checklist

| Question | Result |
|---|---|
| What assumption did the plan's author confirm without testing? | "One focused fix per root cause". Four root causes were wider than the plan says (PF-002, PF-004, PF-006, PF-010). |
| What standard might it break? | Spec STR-16 (`spec/07-structs.md:178`) for the report count, and C99 initializer rules. Both were checked against the text and the strict builds. |
| What would a disagreeing expert flag? | PF-005 scope (the challenger diverged). It is recorded with the reasoning and a reopen trigger. |

## Iteration 1 verdict

❌ BLOCKED: resolutions were recorded but not yet applied. The owner then chose "Apply, re-scan, commit".

---

## Preflight Report: T-08 v1.4.1 bug batch, Iteration 2

> **Status**: 25 resolutions applied (19 fully, 6 partly). The re-scan found 9 new findings: 3 MAJOR and 6 MINOR.
> **Previous iteration**: 25 findings, all resolved in the plan text.
> **This iteration**: an independent re-scan of all 13 dimensions plus a reference spot-check. All the cited `file:line` references resolve, except one weak citation, which was fixed under PF-004.
> **Carried forward (partial)**: PF-014 (case count), PF-015 (rows for follow-ups), PF-023 (freestanding size source), PF-025 (cycle handling). All four were completed in this iteration.

| ID | Sev | Problem | Resolution applied |
|---|---|---|---|
| PF-026 | 🟠 | D2 ran only a compile-only build when no sanitizer was set. So the run-and-print cases (#189, #191, #192) were never run in `cargo test`. | Default mode now links with the strict flags and runs the program (`deep_type_walks_spec_test.rs:410–411`). The sanitized link replaces it, and the strict compile-only build always runs. |
| PF-027 | 🟠 | The #189 "per-segment spans" design needs a parser/AST change, because `QualifiedName` keeps only a whole span (`ast/mod.rs:45–50`; PF-004's reopen trigger). The span pinned for `E10212` would also differ from the concrete form. | Projections are keyed by path plus the read's start, with no parser change. `E10212` is reported at the whole read span, as the concrete form does (`sema/expr.rs:795`). Both recording sites (`:1038`, `:1059`) are named. |
| PF-028 | 🟠 | Each lowering read builds a fresh `ConstFolder`, whose cache lives inside it (`own/lower.rs:989`; `consts/mod.rs:92–102`). Time stays quadratic even with a bounded stack. | One per-compilation result table keyed by `GlobalId`, in `consts/deps.rs` and shared by every folder. The stability memo uses the same table. |
| PF-029 | 🟡 | The plan described two contradictory designs for long cycles. | The work list detects cycles among classified shapes with `Graph::components`; the fallback handles only unclassified shapes. The Risks row is aligned. |
| PF-030 | 🟡 | No rebase before the fast-forward, and the ✅ roadmap commit came after the approved push. | Rebase onto `origin/main` at the freeze. The ✅ row and the waiver note are committed before the approved `main` push. |
| PF-031 | 🟡 | The two lists of tasks that run the full suite disagreed. T-08.1 changes the parser but skipped the workspace tests. | One list: T-08.1–T-08.9. |
| PF-032 | 🟡 | `bench`/`bench-compare` do not measure freestanding (`tools/perf/bench.py:523`), and the plan did not say what a failed comparison means. | Freestanding is measured through `make bench-flags` on the base and the head. A failed `bench-compare` stops the gate, and only the owner can accept a regression. |
| PF-033 | 🟡 | The `1.4.0` sweep matched third-party lockfile entries. | Lockfiles other than `tools/vscode/package-lock.json` are excluded. |
| PF-034 | 🟡 | The two sema readers had confusable names. | Readers are named by function: `check_text_call` (`sema/call.rs:1766`) and `check_template` (`sema/expr.rs:1805`). |

The iteration-2 resolutions are technical corrections that use the same delegated provenance as iteration 1, with Confidence: High. No challenger was needed: no new decision was contested, and PF-027 follows the reopen trigger already recorded for PF-004.

## Iteration 3 (limited to PF-026–PF-028)

| Check | Evidence | Result |
|---|---|---|
| PF-026: a default-mode run exists in the pattern | `compiler/tests/deep_type_walks_spec_test.rs:410` | Verified |
| PF-027: no parser change is needed; whole-span reporting matches the concrete form | `compiler/src/ast/mod.rs:45–50`; `compiler/src/sema/expr.rs:795`, `:1038`, `:1059` | Verified |
| PF-028: the cache sits inside each folder today, so a shared table removes the refold | `compiler/src/consts/mod.rs:92–102`; `compiler/src/own/lower.rs:989` | Verified; the design is feasible without a new pass |
| The changed text introduced no new contradiction | the edited plan sections: D2, D5, the #189 and #193 rows, T-08.5, T-08.9–T-08.15, Risks | None found |

## Final verdict

✅ **PREFLIGHT PASSED.** All 34 findings are resolved (14 MAJOR, 20 MINOR; 0 accepted as notes).

- Authority: delegated under `--auto-design`. The owner explicitly authorized applying the fixes. The PF-005 pick was kept against the challenger's divergent pick; its reasoning and reopen trigger are recorded above.
- Audited revision: the plan as committed with this report. If the plan changes before `exec-plan` starts, the parts that changed need a targeted re-check.
- Independence: uniform-effort (same model, separate contexts). The plan touches the ownership audit and emitted C, so a human review of PF-004/PF-027 (the #189 design) and PF-006/PF-028 (the #193 design) is worth considering before execution.
