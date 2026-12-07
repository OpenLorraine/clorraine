## Preflight Report: Front-End Diagnostics

> **Status**: ✅ PREFLIGHT PASSED — all 10 findings resolved (2 major, 8 minor; fixes applied and re-checked)
> **Iteration**: 2 (first scan, then a bounded re-scan of the applied fixes)
> **Artifact**: implementation plan at `plans/front-end-diagnostics/` (audit target: the whole plan folder; scanned at tree `f49668a6`, commit `d811f54d`)
> **Context documents**: `AGENTS.md`, `plans/v1.5.0-release/00-index.md`, `plans/per-instance-check-completion/99-execution-plan.md`, `docs/known-limitations.md`, issues #172, #193, #225, #226, #227
> **Codebase Grounded**: 21 source and test files examined, 63 references verified; 24 HEAD `clc` probes
> **Independence**: uniform-effort (the plan was written by an earlier session of the same model family; one independent challenger reviewed the major findings)
> Effort: high→unavailable (fail-open: no CodeOps temp directory in this session)
> **Mode**: `--auto-design` (root invocation `pf-fed-2026-12-07`, policy version 1); strict scope; `--auto-commit` read as authorization to apply the resolved fixes to the plan folder and commit them
> **Last Updated**: 2026-12-07

### Codebase Context Summary

**Tech Stack:** std-only Rust workspace (`compiler/`, crate `clc` 1.4.1), C99 emission, pinned Docker SDK.
**Architecture:** `sema/` checks concrete code and records per-site `opaque_*` facts on `SemaOutput`; `own/instance_check.rs` judges those records per monomorphized instance (diagnostics only); `consts/` folds constants through a shared result table, with `deps.rs` ordering classified initializers; `ir/` values carry no source span.
**Key Files Examined:** `sema/{expr,ops,stmt,mod,items}.rs`, `consts/{mod,deps}.rs`, `own/instance_check.rs`, `ir.rs`, `ir/mono.rs`, `stack.rs`, `diag/registry.rs`, `tools/gate/gate.py`, `docker/scripts/bench-base.sh`, `spec/05-statements.md`, `spec/14-diagnostics.md`, `spec/check.sh`, `compiler/tests/{per_instance_check_completion_spec,v141_residuals_spec,v141_bug_batch_impl,compile_fail_spec,stage_spec,dx_tooling_impl,ownership_drop_spec}_test.rs`.

**Verified:** every cited line range at `23e8e6aa` (the plan's HEAD; `d811f54d` changed no code); E10229/E10230 are free and E10228 is the last 102xx row; STMT-18 is the next spec 05 rule id; the code-list sites match the E10228 precedent (`53a689ca`); `make bench-base` keeps `build/perf/base-clc`; the gate maps `sema/`/`consts/` to `check` + `ubsan`. Behavior confirmed on HEAD: #215, #219 (hex accepted, decimal twin `E10202`), #222 cascades, #167/#228 accepted, #176, #177 (`E10205`), #172 (literal and generic sites accepted), #225 (`c.v < 1` accepted, `c.v + 1` → `E10200` at `c.v`), #226, #227 (name, member, element targets), the concrete twins of ST-52/ST-53, and the ST-9, ST-35, ST-56 controls.

### Summary by Dimension

| # | Dimension | Findings | Highest Severity |
|---|-----------|----------|-----------------|
| 1 | Ambiguities | 2 (PF-007, PF-010) | 🟡 |
| 2 | Implicit Assumptions | 1 (PF-003) | 🟡 |
| 3 | Logical Contradictions | 1 (PF-001) | 🟠 |
| 4 | Completeness Gaps | 0 | — |
| 5 | Dependency Issues | 0 | — |
| 6 | Feasibility Concerns | 0 | — |
| 7 | Testability | 2 (PF-004, PF-005) | 🟡 |
| 8 | Security Blind Spots | 0 | — |
| 9 | Edge Cases | 2 (PF-006, PF-008) | 🟡 |
| 10 | Scope Creep Indicators | 0 | — |
| 11 | Ordering & Sequencing | 0 | — |
| 12 | Consistency | 1 (PF-009) | 🟡 |
| 13 | Codebase Alignment | 1 (PF-002) | 🟠 |

### Summary by Severity

| Severity | Count | Status |
|----------|-------|--------|
| CRITICAL | 0 | — |
| MAJOR | 2 | All resolved and applied |
| MINOR | 8 | All resolved and applied |
| OBSERVATION | 0 | — |

---

### PF-001: Known-limitations edits deferred to the close-out phase 🟠 MAJOR

**Dimension:** Logical Contradictions (against the project's prime directive)
**Location:** `99-execution-plan.md` Execution rules ("the edits land in Phase 6 unless a phase changes a row's truth earlier"), tasks 1.3.3 ("note the rows Phase 6 removes"), 2.3.2, 3.3.2, 4.3.2, 5.3.2, 6.1; Phases 1–5 modification sets
**Codebase Evidence:** `AGENTS.md` §Prime directive ("Make those edits in the same change", before the change is reported done or committed); rows for the fixed issues at `docs/known-limitations.md:299-301, 352-370`; the G0 plan listed both files in every phase's modification set (`plans/per-instance-check-completion/99-execution-plan.md:70, 102, 126, 148, 169, 192`).
**The Problem:** Every feature phase fixes issues that have limitation rows, and execution commits per task, so Phases 1–5 would commit fixes with stale rows. The exception clause ("unless a phase changes a row's truth earlier") applies to every phase, so the plan's rule and its tasks contradict each other.

**Options:** (1) each feature phase removes or narrows its own rows in both files, and Phase 6 keeps the CHANGELOG and a consistency re-read; (2) batch in Phase 6 and forbid commits before it (conflicts with the commit modes and puts a whole plan's work at risk).

**Recommendation:** Option 1. It is the directive's literal requirement and the G0 precedent.
Confidence: High. The only thing that would change it is an owner exemption from the prime directive.
Hardening: no change. Challenger: converged (option 1, High).

**User Decision:** Authority: AI — delegated by --auto-design · Eligibility: implementation sequencing that implements an owner directive; no scope change · Objective: AR-5's objective plus the AGENTS.md prime directive · Decision: option 1 · Evidence: as above · Rejected alternatives: option 2 (commit-mode conflict) · Strongest counterargument: one docs commit avoids churn if a later phase reopens a fix · Confidence: High · Hardening: challenger converged · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07` · Reopen triggers: the owner exempts this plan from per-change limitation edits. **Applied:** both files are now in the Phase 1–5 modification sets; tasks 1.3.3, 2.3.2, 3.3.2, 4.3.2, and 5.3.2 make the row edits; 6.1 adds the CHANGELOG entry and re-reads the rows; the AR-19 note is updated.

### PF-002: The #172 generic-body site cannot come from the reused IR walk 🟠 MAJOR

**Dimension:** Codebase Alignment (stale assumption)
**Location:** `03-02-constants-and-sizes.md` §4 second bullet ("reusing the `check_fill_instances` walk"); ST-43 ("at `W2<T> {}`"); AR-10 (user: "at the type or literal written in the generic body"); `00-index.md` baseline ("no new record type")
**Codebase Evidence:** `own/instance_check.rs:1547-1559, 1603-1616` pass the enclosing `instr.span` to every value and look only at fill literals; `ir.rs:647` `Local` has no span. Probe: the existing per-instance `E10215` for `let w: T[2] = [; a];` reports at 4:5 (the `let`), not at the literal (4:19). Probe: `let w: W2<T>;` in a generic body at `u8[1073741824]` is accepted today with only `W10004` and emits a 2 GiB local, so the written-type case is real and is not reachable through IR values.
**The Problem:** The planned mechanism cannot report at the literal that ST-43 pins (and the test becomes immutable once installed), and it cannot see annotated local types, which AR-10 covers.

**Options:** (1) sema records each generic-body array or struct literal and each annotated local type that mentions a type parameter (function, span, type), in the existing `opaque_*` pattern; the instance audit substitutes, measures, and reports once per site; (2) keep the IR walk, report at the statement, and re-pin ST-43 (this narrows the user's AR-10 ruling, which is reserved authority); (3) walk the generic AST in the audit through `sema.expr_types` (keyed by node address; this repeats sema's walk and is more fragile).

**Recommendation:** Option 1. It keeps the user's ruling and the exact site, and follows the established sema-records/audit-judges pattern. It needs no change to `ir/` or `own/generics.rs`. It is not a complexity escalation: it adds a record list beside the nine existing ones, with no new layer, dependency, or harness.
Confidence: Med-High. It would change if a type became too large only through nested generic structs that the table measures wrongly after substitution; the IR walk has the same dependency.
Hardening: added option 3 and the written-local case (ST-59). Challenger: converged (option 1, Medium-High).

**User Decision:** Authority: AI — delegated by --auto-design · Eligibility: compiler mechanism within the user's AR-10 site ruling; the "no new record type" baseline line was itself a delegated mechanism statement · Objective: AR-10/AR-36 as ruled · Decision: option 1 · Evidence: as above · Rejected alternatives: option 2 (narrows a user ruling), option 3 (address-keyed AST re-walk) · Strongest counterargument: records are taken before substitution · Confidence: Med-High · Hardening: challenger converged · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07` · Reopen triggers: the record cannot carry a site's written type, or an emitted-C difference appears (AR-39). **Applied:** 03-02 §4, Implementation Details, and Error Handling; 00-index baseline and Key Decisions; 02 Dependencies; AR-10 mechanism note; Phase 4 modification set and tasks 4.1.1, 4.1.2, 4.2.2, 4.3.1; new ST-59.

### PF-003: The Phase 3 reduced-stack red checkpoint cannot run as written 🟡 MINOR

**Dimension:** Implicit Assumptions
**Location:** `99-execution-plan.md` Execution rules step 2; tasks 3.1.1, 3.1.2
**Codebase Evidence:** `v141_bug_batch_impl_test.rs:13` imports `clc::stack` and calls `clc::driver::run`, so a plain `rustc --test` build fails without the library (`target/debug/libclc.rlib` exists after a build). An overflow aborts the whole test process.
**The Problem:** By the plan's own rule, a build failure blocks the checkpoint. With all shapes in one process, the first abort hides the red state of the other shapes.
**Recommendation (sole viable fix):** build with `--extern clc=/work/target/debug/libclc.rlib -L dependency=/work/target/debug/deps`, write one `#[test]` per shape, and run each with `--exact` in its own process, recording the signal.
**User Decision:** Authority: AI — delegated by --auto-design (testing strategy) · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07`. **Applied.**

### PF-004: ST-30 is already green on HEAD 🟡 MINOR

**Dimension:** Testability
**Location:** `07-testing-strategy.md` ST-30; task 3.1.2 ("ST-28–ST-30 … fail")
**Codebase Evidence:** Probe: `struct H<T> { a: u8[sizeof(T[4])]; b: u8[len(T[2])]; }` already reports `E10224` at both intrinsics. With a `struct T` in the module, `sizeof(T[4])` is accepted (it measures the struct) while `len(T[2])` still reports.
**The Problem:** The red checkpoint would find an unexpected pass.
**Recommendation (sole viable fix):** run ST-30 with and without a `struct T`. Its struct-`T` `sizeof(T[4])` is the red case and the other three are already green.
**User Decision:** Authority: AI — delegated by --auto-design (testing strategy) · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07`. **Applied** (ST-30, task 3.1.2).

### PF-005: ST-14 edits a G0 case that does not exist 🟡 MINOR

**Dimension:** Testability (phantom reference)
**Location:** `07-testing-strategy.md` ST-14; tasks 1.1.1, 1.1.2 ("the six ST-14 cases")
**Codebase Evidence:** `per_instance_check_completion_spec_test.rs` has no generic `(x & 1) != n` test; the five AR-25 shift tests are at :534, :565, :696, :710, :892. Probe: generic `(x & 1) != n` at `bool` reports `E10222` + `E10200` today, and the concrete twin reports three diagnostics.
**The Problem:** The task tells the executor to change a G0 case that does not exist. Adding a new G0 pin would also go beyond the user's AR-25 ruling, which covers five tests.
**Recommendation (sole viable fix):** limit ST-14 to the five AR-25 tests and add the `&` case, with its concrete twin, as ST-57 in the new suite.
**User Decision:** Authority: AI — delegated by --auto-design (test layout) · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07`. **Applied.**

### PF-006: The duplicate-label map does not define labels that fold but do not fit 🟡 MINOR

**Dimension:** Edge Cases
**Location:** `03-01-concrete-checks.md` §4; AR-9 ("as the scrutinee's type reads it"; "A label that does not fold … is skipped")
**Codebase Evidence:** Probe: on a `u8` scrutinee, `case 256:` and `case -1:` each report `E10202` today. If values were read in the scrutinee's type, `256` would wrap to `0` and add a second report for `case 0:`.
**Recommendation (sole viable fix):** compare the folded values without wrapping, and skip any label whose own check reported (no fold or no fit). New test ST-58: exactly two `E10202` and no `E10229`.
**User Decision:** Authority: AI — delegated by --auto-design (compiler mechanism under AR-9) · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07`. **Applied** (03-01 §4, AR-9, ST-58, tasks 2.1.1, 2.1.2).

### PF-007: `len` in the dependency walker 🟡 MINOR

**Dimension:** Ambiguities
**Location:** `03-02-constants-and-sizes.md` §3 ("`len` folds no constant recursively … Neither needs an edge"); AR-13
**Codebase Evidence:** `consts/deps.rs:198-234` returns `false` for every intrinsic call, which leaves the whole initializer unclassified and recursive. `consts/mod.rs:769-786` (`fold_len`) reads only literals and resolved global types.
**The Problem:** If `len` stays unclassified, a chain such as `C_k = C_{k-1} + len(G)` still recurses once per link. The narrowed #193 row ("enum→enum chains and the compile-time cost") would then be false.
**Recommendation (sole viable fix):** classify `len` as a leaf with no edges, and add chain shape (d) to ST-34. ST-36 and ST-37 run every shape.
**User Decision:** Authority: AI — delegated by --auto-design (mechanism under AR-13, within AR-24's stack scope) · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07`. **Applied** (03-02 §3, AR-13, ST-34, tasks 3.2.3, 3.3.1).

### PF-008: The negated-literal rule names only the lower bound 🟡 MINOR

**Dimension:** Edge Cases
**Location:** `03-01-concrete-checks.md` §3; AR-8 ("below `i32::MIN`")
**Codebase Evidence:** Probe: `f == - -0xFFFFFFFF` is accepted, while its decimal twin `f == - -4294967295` reports `E10202`. The folded value is above `i32::MAX`.
**Recommendation (sole viable fix):** state the rule as "outside the `i32` range". ST-16 already uses the twin oracle.
**User Decision:** Authority: AI — delegated by --auto-design · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07`. **Applied.**

### PF-009: Count and ST-range drift across documents 🟡 MINOR

**Dimension:** Consistency
**Location:** `01-requirements.md` and `99-execution-plan.md` say "thirteen" defects, while the index lists twelve issues. The testing-requirements ranges are off by one in 03-01 (ST-27 missing), 03-02 (ST-27–ST-44; should be ST-28–ST-45), and 03-03 (ST-45–ST-56; should be ST-46–ST-56).
**Recommendation (sole viable fix):** correct the counts and ranges, and add ST-57 to ST-59 where they belong.
**User Decision:** Authority: AI — delegated by --auto-design · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07`. **Applied.**

### PF-010: "Exactly" counted warnings 🟡 MINOR

**Dimension:** Ambiguities
**Location:** `07-testing-strategy.md` preamble ("the full diagnostic code list of the program")
**Codebase Evidence:** The G0 harness counts error lines only (`per_instance_check_completion_spec_test.rs:106-110`). ST-38 to ST-44 and ST-59 programs also produce `W10004` and `W10000`.
**Recommendation (sole viable fix):** define "Exactly" as the full list of error codes; warnings are not counted.
**User Decision:** Authority: AI — delegated by --auto-design (testing strategy) · Policy version: 1 · Root invocation ID: `pf-fed-2026-12-07`. **Applied.**

---

### Iteration 2 (re-scan of the fixes)

Each fix was checked in place. ST-57 to ST-59 are referenced by their tasks, by the design documents' testing requirements, and by the suite table. The task count is unchanged at 44. No AR row's decision changed; the AR-8, AR-9, AR-10, AR-13, and AR-19 notes were refined. No new critical or major finding.

### Adversarial checklist

- **Assumption confirmed by habit:** that the existing instance walk can serve as a site-precise reporter. It cannot (PF-002).
- **External standard:** C99 duplicate `case` and `default` labels are constraint violations (C99 6.8.4.2p3), which matches AR-2 and AR-23. This was checked against the cited clause numbering from memory; the full standard text was not consulted.
- **Domain-expert dissent:** a compiler engineer might prefer judging switch labels per instance now rather than deferring that to #229. This is already a user-visible known limitation, so it is not re-litigated.

### Compiler-and-language lens

Diagnostics stability (one report per cause, no cascades), constant-evaluation order, and parity between the concrete and per-instance checks were each checked against code and HEAD probes. Emitted-C stability is covered by AR-39. There are no grammar, ABI, or IR changes.
