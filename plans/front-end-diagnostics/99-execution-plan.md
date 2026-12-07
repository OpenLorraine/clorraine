# Execution Plan: Front-End Diagnostics

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-07 20:39
> **Progress**: 44/44 tasks (100%)
> **CodeOps Artifact Schema**: 1

## Overview

Six phases fix the twelve B1 front-end issues (AR-22): concrete checks, switch labels with the
spec change, constants and extents, unwritten too-large types, per-instance parity, and the
close-out. **🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
| ----- | ----- | ----- |
| 1 | Concrete checks (#215, #222, #219) | 9 |
| 2 | Switch labels and spec (#167, #228) | 8 |
| 3 | Constants and extents (#176, #177, #193) | 8 |
| 4 | Unwritten too-large types (#172) | 7 |
| 5 | Instance parity (#225, #226, #227) | 8 |
| 6 | Close-out | 4 |

**Total: 44 tasks across 6 phases**

## Execution rules

Run on `develop`, in order, through `exec-plan`; the invocation controls commit mode, and
`git-commit` makes authorized commits. Every feature phase follows the specification-first ordering
with the isolated red checkpoint the G0 plan used:

1. **Author tests in isolation.** Build and record the phase-start `clc` in the pinned SDK
   (`cargo build --bin clc`, no compiler edits yet). Write the phase's cases in a copy of the suite
   under a dedicated `build/tmp/fed-spec-<phase>` directory (create the file there in Phase 1), with
   the bounded, std-only harness pattern of `per_instance_check_completion_spec_test.rs`. Do not
   register the draft in `compiler/tests/` yet.
2. **Verify expected red.** From `/work` in the SDK, with `SCRATCH` set to the scratch directory's
   `/work/build/tmp/...` path:

   ```sh
   set -eu
   export CARGO_BIN_EXE_clc=/work/target/debug/clc
   export TMPDIR="$SCRATCH"
   rustc --edition=2021 --test "$SCRATCH/front_end_diagnostics_spec_test.rs" -o "$SCRATCH/fed-spec"
   "$SCRATCH/fed-spec" --list
   timeout --kill-after=5s 600 "$SCRATCH/fed-spec" --test-threads=1
   ```

   The named defect cases must fail for their stated reasons; controls and earlier cases must pass.
   Zero tests, an unexpected failure, a build failure, or a timeout blocks the checkpoint. Record
   the test and compiler SHA-256, the phase-start tree, the scratch path, and the outcomes under the
   phase heading. The reduced-stack impl suite (Phase 3) links the compiler library, which the
   phase-start build leaves at `/work/target/debug/libclc.rlib`; build it with
   `rustc --edition=2021 --test "$SCRATCH/front_end_diagnostics_impl_test.rs" --extern clc=/work/target/debug/libclc.rlib -L dependency=/work/target/debug/deps -o "$SCRATCH/fed-impl"`.
   An overflow aborts the whole process, so the suite has one `#[test]` per shape and each runs in
   its own process (`"$SCRATCH/fed-impl" --exact <test> --test-threads=1` under the same
   `timeout`); a shape is red when its process dies on the overflow signal. Record the signal per
   shape.
3. **Implement and verify green.** Install the verified test file byte-for-byte in
   `compiler/tests/` (check its hash) before touching compiler source, implement, run the task
   verify, and do not commit between installation and green. Add private `#[cfg(test)]` tests only
   after green. Remove the scratch copy after the handoff.

**Task verify**: `make -C docker exec CMD="cargo test --lib && cargo test --test front_end_diagnostics_spec_test"`
(from Phase 3 add `&& cargo test --test front_end_diagnostics_impl_test`; Phase 1 also runs
`cargo test --test per_instance_check_completion_spec_test --test v141_residuals_spec_test`).
**Task verify evidence**: 609 lib tests observed, 2026-12-07.
**Verify (gate)**: `make gate BASE=<phase baseline tree>` at each phase exit (AR-18).

Each phase exit: re-read both known-limitations files against the change and, in the same phase,
remove or narrow the rows it lifts in both files (AGENTS.md prime directive: the edits land in the
same change, before any commit of the fix; Phase 6 adds the CHANGELOG entry and re-reads every
touched row for consistency), run the gate,
and dispatch the correctness reviewer and the semantics reviewer (at most two at once, capped
CPU/memory) with blast-radius and test-integrity steps. Record findings in `05-findings.md` and stop
on unresolved critical/major findings under the commit and design modes in effect.

The checkboxes own progress: mark `[~]` with a timestamp on implementation, `[x]` after verify,
and update the Progress and Last Updated lines after every task. Resume the first `[~]`, else the
first `[ ]`. Mark blockers `[!]` with the reason. Expected-red evidence is not a green verification.

---

## Phase 1 — Concrete checks (#215, #222, #219)

> **Reasoning**: high — several value-position and operator paths; keep the v1.4.1 pins green
> **Expected modification set**: `compiler/src/sema/{expr,ops,mod}.rs`, `compiler/src/own/instance_check.rs` (verdict only), `compiler/tests/front_end_diagnostics_spec_test.rs` (new), `compiler/tests/per_instance_check_completion_spec_test.rs` (five shift tests, AR-25), both known-limitations files, this plan folder
> **Phase baseline tree**: 5dd3262a2149f5fd82d1ef292e276d43ca840830 (HEAD `80a41c40`; also the plan baseline tree) · scope mode: strict

**Red checkpoint evidence (2026-12-07 11:10).** Scratch `build/tmp/fed-spec-1`; phase-start `clc`
SHA-256 `5342c3e1…1865`; `front_end_diagnostics_spec_test.rs` `c3246f09…02c9` (17 tests: 13 fail —
type names ×6, integer-only operators ×5, negated literals ×2 — each for its stated reason: accepted,
an extra `E10200`/`E10212`/`E10309`, or the twin's `E10202` missing; 4 controls pass);
`per_instance_check_completion_spec_test.rs` copy `1eb99a8c…62d1` (71 tests: the five shift pins
fail with `E10222` plus `E10200`/`E10202`/`E10218`; 66 pass). The two G0 shift tests that pinned a
kept report were renamed to state the new behavior (AR-25).

### Step 1.1: Specification tests

**Reference**: 03-01 §1–§3 · AR-6, AR-7, AR-8, AR-25, AR-26, AR-27, AR-30, AR-33, AR-37

- [x] 1.1.1 [spec-author] Author ST-1–ST-13, ST-15–ST-17, and ST-57 in the isolated `front_end_diagnostics_spec_test.rs`; copy the G0 suite to the same scratch directory and change only its five shift tests to ST-14's expectation (AR-25). ✅ (completed: 2026-12-07 11:10)
- [x] 1.1.2 Red checkpoint for both files: ST-1–ST-6, ST-10–ST-13, ST-15, ST-16, ST-57 and the five ST-14 cases fail for their stated reasons; ST-7–ST-9 and ST-17 pass; record the evidence. ✅ (completed: 2026-12-07 11:10)

### Step 1.2: Implementation

**Reference**: 03-01 §1–§3

- [x] 1.2.1 Install both test files; type names as values in `check_name`, `check_qualified`, and the dot-path/dot-call heads (03-01 §1) — `compiler/src/sema/expr.rs`. ✅ (completed: 2026-12-07 11:34)
- [x] 1.2.2 Integer-only operators return unknown after a report; untyped audit verdict; user `Box` precedence (03-01 §2) — `compiler/src/sema/ops.rs`, `compiler/src/sema/expr.rs`, `compiler/src/own/instance_check.rs`. ✅ (completed: 2026-12-07 11:34)
- [x] 1.2.3 Negated literals beside a float judged by folded value (03-01 §3) — `compiler/src/sema/ops.rs`. ✅ (completed: 2026-12-07 11:34)
- [x] 1.2.4 Green: the new suite, the G0 suite, and `v141_residuals_spec_test` pass. ✅ (completed: 2026-12-07 11:34)

### Step 1.3: Internal tests and phase exit

- [x] 1.3.1 Module-local tests: `Box` precedence, negated-literal fold, type-name value typing, the untyped verdict (replaces the in-module verdict test's old expectation). ✅ (completed: 2026-12-07 11:36; the verdict pins in `own/instance_check.rs` were updated with 1.2.2)
- [x] 1.3.2 Phase gate `make gate BASE=<phase baseline tree>`; correctness + semantics reviews; findings recorded. ✅ (completed: 2026-12-07 12:27; `make gate` → check + ubsan passed on `47c3e9b8`; reviews: SR-001–SR-006, RV-001–RV-004 fixed in `cb103887`/`47c3e9b8`, one re-review clean of blocking findings; RV-101/RV-102 minor, fixed at Phase 2 start; ledger `05-findings.md`)
- [x] 1.3.3 Known limitations: remove the #215, #219, and #222 rows from both files and re-read the neighbouring rows. ✅ (completed: 2026-12-07 12:27; #215/#219 rows removed, no #222 row existed; review added #230, #231, #232)

**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 2 — Switch labels and spec (#167, #228)

> **Reasoning**: medium — one check site plus a spec change
> **Expected modification set**: `compiler/src/sema/stmt.rs`, `spec/05-statements.md`, `spec/14-diagnostics.md`, `spec/tests/compile-fail/E10229_duplicate_case_value.clo`, `spec/tests/compile-fail/E10230_duplicate_default_label.clo`, `compiler/src/diag/registry.rs`, `compiler/tests/{compile_fail_spec_test,stage_spec_test,dx_tooling_impl_test,front_end_diagnostics_spec_test}.rs`, both known-limitations files, this plan folder
> **Phase baseline tree**: 2bb5239eb9756c6f534dd403d8b4f753b3ce408a (HEAD `97d86651`) · scope mode: strict · expected set also covers the Phase 1 minor follow-ups (`compiler/src/sema/expr.rs`, the spec suite; `7ff4f346`)

**Red checkpoint evidence (2026-12-07 12:29).** Scratch `build/tmp/fed-spec-2`; phase-start `clc` (`7ff4f346`) SHA-256
`768977d6…`; draft suite `73c3492e…` (32 tests): the 7 duplicate-label cases (ST-18–ST-23, ST-25) fail as
accepted (exit 0) and the explain case (ST-27) fails with exit 2 (unknown code); ST-24, ST-26, ST-58
and the 21 earlier cases pass. Goldens drafted beside the suite.

### Step 2.1: Specification tests

**Reference**: 03-01 §4–§5 · AR-2, AR-9, AR-23, AR-28, AR-35

- [x] 2.1.1 [spec-author] Author ST-18–ST-26 and ST-58 in the isolated suite; draft both goldens in the scratch directory. ✅ (completed: 2026-12-07 12:29)
- [x] 2.1.2 Red checkpoint: ST-18–ST-23 and ST-25 fail (accepted today); ST-24, ST-26, and ST-58 pass; record the evidence. ✅ (completed: 2026-12-07 12:29)

### Step 2.2: Implementation

**Reference**: 03-01 §4–§5

- [x] 2.2.1 Install the suite; spec text (spec 05 §10 sentence and STMT-18 row, spec 14 rows) and the two goldens — `spec/05-statements.md`, `spec/14-diagnostics.md`, `spec/tests/compile-fail/`. ✅ (completed: 2026-12-07 12:32)
- [x] 2.2.2 Code lists and the 121 → 123 counts (AR-28) — `compiler/src/diag/registry.rs`, `compiler/tests/{compile_fail_spec_test,stage_spec_test,dx_tooling_impl_test}.rs`. ✅ (completed: 2026-12-07 12:32)
- [x] 2.2.3 Duplicate-label map and `default` count in `check_switch` — `compiler/src/sema/stmt.rs`. ✅ (completed: 2026-12-07 12:32)
- [x] 2.2.4 Green: the new suite, `compile_fail_spec_test`, `stage_spec_test`, `dx_tooling_impl_test`, and `./spec/check.sh` (ST-27) pass. ✅ (completed: 2026-12-07 12:32; two ST-21/ST-23 site needles aligned with the other label cases, AR-41)

### Step 2.3: Internal tests and phase exit

- [x] 2.3.1 Module-local tests for the label map (nested switches, unfolded labels skipped). ✅ (completed: 2026-12-07 12:32; in `sema/regressions.rs`)
- [x] 2.3.2 Phase gate; correctness + semantics reviews (semantics checks the spec wording); findings recorded; known limitations: remove the #167 and #228 rows from both files (the #229 row stays). ✅ (completed: 2026-12-07 13:12; `make gate` → check + ubsan passed on `ec69baa0`; RV-201 major fixed, RV-202/SR-202 fixed, SR-201 deferred to #233 with a limitations row, #234 filed; one re-review clean; RV-301 minor fixed at Phase 3 start)

**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 3 — Constants and extents (#176, #177, #193)

> **Reasoning**: high — the folder feeds emission; prove no emitted-C change
> **Expected modification set**: `compiler/src/consts/{mod,deps}.rs`, `compiler/src/types/table.rs` (only if the parameter list must be threaded), `compiler/src/own/instance_check.rs` (`check_view_fields`), `compiler/tests/front_end_diagnostics_{spec,impl}_test.rs`, both known-limitations files, this plan folder
> **Phase baseline tree**: 5fd067f7919d57f06dc7ef3a0a05980423f63718 (HEAD `4614e756`) · scope mode: strict · also covers the Phase 2 minor follow-up (RV-301 test, the spec suite) · mechanical expansion: `compiler/src/sema/{mod,items}.rs` hand the declaration's type parameters to both constant folders (sema's folder reports the extents)

**Red checkpoint evidence (2026-12-07 13:15).** Scratch `build/tmp/fed-spec-3`; phase-start `clc` SHA-256 `61e63d0b…`;
spec draft `22375544…` (43 tests): ST-28, the struct-`T` variants of ST-29 and ST-30, and ST-32 fail
(accepted, one `E10224` instead of two, a false `E10205`); ST-31, ST-33–ST-35 and every earlier case
pass. Impl draft `257c2cf3…`, one process per test, divisor 256, 600 links written last link first
(AR-42): the `sizeof`, enum, and `len` chains abort with "has overflowed its stack" (exit 134); the
`offsetof` chain passes (it does not recurse per link on HEAD; kept as a guard); the 10-link controls
pass. Divisor probes: 512–2048 no change for the other shapes in declaration order; 4096 overflows
the control.

### Step 3.1: Specification tests

**Reference**: 03-02 §1–§3 · AR-11, AR-12, AR-13, AR-24, AR-34, AR-38

- [x] 3.1.1 [spec-author] Author ST-28–ST-35 in the isolated spec suite and ST-36–ST-37 in a new isolated `front_end_diagnostics_impl_test.rs` (the `v141_bug_batch_impl_test.rs` reduced-stack pattern, one `#[test]` per shape). ✅ (completed: 2026-12-07 13:15)
- [x] 3.1.2 Red checkpoint: ST-28, ST-32, and the struct-`T` variants of ST-29 and ST-30 fail; the variants without the struct (already `E10224`) and ST-31, ST-33–ST-35 pass; each ST-36 shape aborts on overflow in its own process (if a shape does not overflow at 600 links, raise the divisor and record it, AR-38); ST-37 passes; record the evidence. ✅ (completed: 2026-12-07 13:15)

### Step 3.2: Implementation

**Reference**: 03-02 §1–§3

- [x] 3.2.1 Install both suites; type parameters in scope and strict inner extents in `resolve_const_type`; parameter-dependent measures report `E10224` (03-02 §1) — `compiler/src/consts/mod.rs`. ✅ (completed: 2026-12-07 13:22)
- [x] 3.2.2 `check_view_fields` judges the folded field type (03-02 §2) — `compiler/src/own/instance_check.rs`; if #177's C does not build, mark `[!]` and escalate (AR-5). ✅ (completed: 2026-12-07 13:22)
- [x] 3.2.3 Walker edges for `sizeof`/`offsetof` operands and the enum-member prefix; `len` classified as a leaf (03-02 §3) — `compiler/src/consts/deps.rs`. ✅ (completed: 2026-12-07 13:22)
- [x] 3.2.4 Green: both new suites and the earlier phases' suites pass. ✅ (completed: 2026-12-07 13:22; #177's C builds under the strict flags and runs, no escalation)

### Step 3.3: Internal tests and phase exit

- [x] 3.3.1 Module-local tests for the walker edges (operand extents, nested struct fields, enum prefix without later members, `len` as a leaf). ✅ (completed: 2026-12-07 13:23; `consts/deps.rs` tests)
- [x] 3.3.2 Emission check (AR-39) against the Phase 3 baseline `clc`: byte-identical C on four profiles for every program both accept; phase gate; correctness + semantics reviews; findings recorded; known limitations: remove the #176 and #177 rows and narrow the #193 row (enum→enum chains and the compile-time cost, with #200; drop "a conditional") in both files. ✅ (completed: 2026-12-07 14:48; emission check vs `4614e756`: 404 compiles, 0 status and 0 C changes; `make gate` → check + ubsan passed on `c9487263`; SR-301/RV-401/RV-402/RV-501 majors fixed (AR-44 replaced the struct-field walk), SR-302/RV-502 minors fixed; one re-review used; rows #176/#177 removed and #193 narrowed with the fix)

**Verify (gate)**: `make gate BASE=<phase baseline tree>` plus the AR-39 emission check

---

## Phase 4 — Unwritten too-large types (#172)

> **Reasoning**: high — new report sites in sema and the instance audit; one report per cause
> **Expected modification set**: `compiler/src/sema/items.rs` (and the literal check's call sites in `sema/`), `compiler/src/sema/mod.rs` (the generic-body size-site record), the recording sites in `compiler/src/sema/{expr,stmt}.rs`, `compiler/src/own/instance_check.rs`, `compiler/tests/front_end_diagnostics_spec_test.rs`, both known-limitations files, this plan folder
> **Phase baseline tree**: 8724b81feccbf517d37f13844195688fa542c7f6 (HEAD `7604ff73`) · scope mode: strict

**Red checkpoint evidence (2026-12-07 14:48).** Scratch `build/tmp/fed-spec-4`; phase-start `clc` SHA-256 `8f599a5b…`;
draft suite `1ba12284…` (55 tests): ST-38–ST-44 and ST-59 fail as accepted (exit 0); ST-45 and the 46
earlier cases pass. The 1 GiB value `a` is a local of `main` (AR-43: a module 1 GiB fill does not
finish, #180).

### Step 4.1: Specification tests

**Reference**: 03-02 §4 · AR-3, AR-10, AR-36

- [x] 4.1.1 [spec-author] Author ST-38–ST-45 and ST-59 in the isolated suite. ✅ (completed: 2026-12-07 14:48)
- [x] 4.1.2 Red checkpoint: ST-38–ST-44 and ST-59 fail (accepted today); ST-45 passes; record the evidence. ✅ (completed: 2026-12-07 14:48)

### Step 4.2: Implementation

**Reference**: 03-02 §4

- [x] 4.2.1 Install the suite; concrete literal sites (03-02 §4 first bullet) — `compiler/src/sema/items.rs`. ✅ (completed: 2026-12-07 15:28)
- [x] 4.2.2 Generic-body size sites: sema records each array or struct literal and each annotated local type that mentions a type parameter; the instance audit judges them with the argument dedupe (03-02 §4 second bullet) — `compiler/src/sema/{mod,expr,stmt}.rs`, `compiler/src/own/instance_check.rs`. ✅ (completed: 2026-12-07 15:28)
- [x] 4.2.3 Green: the suite and the earlier phases' suites pass. ✅ (completed: 2026-12-07 15:28; cargo test --workspace: 179 binaries pass; a literal whose type is its context's written type leaves the report to that type, keeping `deep_type_walks_spec_test` single-report)

### Step 4.3: Internal tests and phase exit

- [x] 4.3.1 Module-local tests for the innermost-literal rule, the size-site record, and the argument dedupe. ✅ (completed: 2026-12-07 15:29; `own/instance_check.rs` and `sema/regressions.rs` tests)
- [x] 4.3.2 Phase gate; correctness + semantics reviews; findings recorded; known limitations: narrow the #172 row in both files to the near-limit local and global toolchain cases. ✅ (completed: 2026-12-07 17:03; `make gate` → check + ubsan passed on `a3234b5f`; SR-401/SR-402/RV-601 majors fixed (every written type in a generic function is a size site), RV-701 documented, SR-403/RV-602 deferred; one re-review clean; #172 row narrowed with the fix)

**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 5 — Instance parity (#225, #226, #227)

> **Reasoning**: high — per-instance rules must mirror the concrete twins exactly
> **Expected modification set**: `compiler/src/sema/{mod,ops}.rs`, `compiler/src/own/instance_check.rs`, `compiler/tests/front_end_diagnostics_spec_test.rs`, both known-limitations files, this plan folder
> **Phase baseline tree**: 0ae97ee5dfbd4831aec1973833ac1a13848fa00c (HEAD `0355bbc9`) · scope mode: strict

**Red checkpoint evidence (2026-12-07 17:03).** Scratch `build/tmp/fed-spec-5`; phase-start `clc` SHA-256 `1dfadfe4…`;
draft suite `72a4db91…` (67 tests): ST-46, ST-49, ST-50, ST-52–ST-54 and the two-instance part of ST-56
fail as accepted; ST-47, ST-48, ST-51, ST-55, the `bool` part of ST-56 and the 56 earlier cases pass.
The left-literal ordering follows its concrete twin (AR-45).

### Step 5.1: Specification tests

**Reference**: 03-03 §1–§4 · AR-14, AR-15, AR-16, AR-31, AR-32

- [x] 5.1.1 [spec-author] Author ST-46–ST-56 in the isolated suite. ✅ (completed: 2026-12-07 17:03)
- [x] 5.1.2 Red checkpoint: ST-46, ST-49, ST-50, ST-52–ST-54 and the two-instance part of ST-56 fail; ST-47, ST-48, ST-51, ST-55 and the `bool` part of ST-56 pass; record the evidence. ✅ (completed: 2026-12-07 17:03)

### Step 5.2: Implementation

**Reference**: 03-03 §1–§4

- [x] 5.2.1 Install the suite; member ordering at a float member (03-03 §1) — `compiler/src/own/instance_check.rs`. ✅ (completed: 2026-12-07 17:19)
- [x] 5.2.2 `in_unsafe` and `compound` on `OpaqueArithmetic`; `E10602` per instance (03-03 §2–§3) — `compiler/src/sema/{mod,ops}.rs`, `compiler/src/own/instance_check.rs`. ✅ (completed: 2026-12-07 17:19)
- [x] 5.2.3 Compound store check (03-03 §4) — `compiler/src/own/instance_check.rs`. ✅ (completed: 2026-12-07 17:19)
- [x] 5.2.4 Green: the suite, the G0 suite, `v141_residuals_spec_test`, and the earlier phases' suites pass. ✅ (completed: 2026-12-07 17:19; cargo test --workspace --no-fail-fast: 179 binaries pass)

### Step 5.3: Internal tests and phase exit

- [x] 5.3.1 Module-local tests: record fields set at construction, lambda unsafe inheritance, the rejected-operation skip. ✅ (completed: 2026-12-07 17:20; `own/instance_check.rs` tests)
- [x] 5.3.2 Phase gate; correctness + semantics reviews; findings recorded; known limitations: remove the #226 and #227 rows and replace the #225 row with the by-design note (AR-14) in both files. ✅ (completed: 2026-12-07 18:22; `make gate` → check + ubsan passed on `6f4b77b7`; SR-501 major and the minors fixed; one re-review clean; #225 replaced by the by-design note, #226/#227 removed, #235 added; #236 filed)

**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 6 — Close-out

> **Reasoning**: medium — docs, final gates, issue records

- [x] 6.1 Docs (AR-19): `CHANGELOG.md` Unreleased; re-read for consistency every known-limitations row Phases 1–5 removed or narrowed in both files (#159 and #229 stay). ✅ (completed: 2026-12-07 18:22; CHANGELOG Unreleased written; rows re-read for consistency; #236 row added)
- [x] 6.2 Emission check (AR-39) against the plan baseline `clc`, four profiles. ✅ (completed: 2026-12-07 18:24; base `80a41c40` vs `0243ad17`: 404 compiles over the corpus, examples, benchmarks, and fuzz sources on host, hosted-amiga, hosted-amiga-13, freestanding — 0 status changes, 0 emitted-C changes)
- [x] 6.3 Close-out gate: `make gate BASE=<plan baseline tree>` and `make asan`; final correctness + semantics review of the whole diff; findings recorded. ✅ (completed: 2026-12-07 19:12; `make gate BASE=5dd3262a` → check + ubsan passed on `4fc4f83f`; `make asan` 45 suites passed; final correctness + semantics reviews: no critical/major; RV-F01–F03 and SR-F02 fixed, SR-F01 deferred to #237 with a limitations row; the fix delta verified by the sema, front-end, docs-guide, and v1.4.1-residual suites plus the Linux and Windows workspace builds)
- [x] 6.4 Issues (AR-29): ask the owner once, then close the fixed issues with commit references, close #225 as narrowed, comment on #193; set the plan status to Done and sync the roadmap row. ✅ (completed: 2026-12-07 20:39; owner approved; closed #215, #219, #222, #167, #228, #176, #177, #226, #227, #172 with commit references and #225 as narrowed; commented on #193, open for B2/R14; project board items moved to Done)

**Verify (gate)**: `make gate BASE=<plan baseline tree>`, `make asan`, the AR-39 emission check

---

## Dependencies

```
Phase 1 → Phase 2 → Phase 3 → Phase 4 → Phase 5 → Phase 6
```

Phase 3 changes the folder Phase 2's label map uses; Phase 5 extends the instance walk Phase 4 uses.

## Success Criteria

1. ✅ All phases completed; every ST case green, each defect case red first.
2. ✅ Close-out gate, `make asan`, and the emission check pass.
3. ✅ No warnings; no dead code.
4. ✅ Known limitations, CHANGELOG, spec 05/14 current.
5. ✅ Reviews recorded in `05-findings.md`; no open critical/major finding.
