## Preflight Report: v1.5.0 Candidate Fixes — Iteration 2

> **Status**: ✅ PREFLIGHT PASSED WITH NOTES — 9 resolved, 1 observation accepted
> **Iteration**: 2 (iteration 1 full scan; iteration 2 verified the fixes and rescanned the changed sections)
> **Artifact**: implementation plan at `plans/v1.5.0-candidate-fixes/` (audit target: the whole folder; modification set: the same folder)
> **Scan-start revision**: `dee0be8b`; blobs `00-ambiguity-register` be2b5cfbab34, `00-index` c6b6a05bf2b2, `01-requirements` 2d9754cc28ca, `02-current-state` c3eba9ed1480, `03-01` 6ffcd52ee8d5, `03-02` 16c2a21c6a1d, `03-03` 3ae5c023623c, `03-04` 8c1503577961, `07` 6bac1e3e429a, `99` 4a68c8478c40
> **Codebase Grounded**: 31 source, test, script, and spec files examined; 58 references verified; 14 compiler probes run on the host `clc` and 3 preprocessor probes in the SDK image
> **Independence**: uniform-effort (same model family as the plan's author, a different session); one independent challenger on the major batch
> **Mode**: `--auto-design` (root invocation `preflight-v150cf-20261208-2204`); every resolution below is delegated, none is reserved
> **Last Updated**: 2026-12-08

### Codebase Context Summary

**Tech Stack:** std-only Rust workspace (`compiler/`), C99 runtime shims, Python gate selector (`tools/gate/gate.py`), shell FS-UAE gates under `docker/scripts/`.
**Architecture:** sema (`sema/stmt.rs` `check_switch` :335, `check_distinct_label` :386) → ownership stage (`own/expr.rs` unsafe gates :765, :839, :1762, :5435; `emit_compound_store` :4879) → per-instance audit (`own/instance_check.rs`, once-per-site convention via `reported_sites` :240–243) → codegen (`codegen.rs` `check_ffi_collisions` :586, `c_names.txt` :1666). Hosted-amiga units put the shim prefix before the program and append the 2.0+/optional pieces after it (`profile.rs:24–27`).
**Key Files Examined:** the files above, plus `c_name_integrity_impl_test.rs` (:127–351, :700–860), `c_name_integrity_spec_test.rs` (:393–421, :1190), `stage_spec_test.rs` (:286–321, :1640–1670), `checker_conformance_spec_test.rs` (:985–1010), `front_end_diagnostics_spec_test.rs` (:747–960, :1370–1395), `evaluation_order_and_temporaries_spec_test.rs` (:420–475), `clorraine_driver_spec_test.rs` (:490–510), `spec/17-codegen.md:394`, `spec/04` §4 §7, `spec/05` §10, `spec/appendix-stdlib.md` §4 §11 §14.21, `stdlib/std.io.clo`, both shims' `Read`, `tools/gate/gate.py`, `tools/gate/tests/test_gate.py`, `Makefile` (:360–500), the vbcc callers, `examples/amiga/gui.clo`, `docs/c-to-clorraine.md`, `site/language/from-c.md`, both known-limitations pages.

**Probes (host `clc`, built from `44c5c19b`; later commits touch only plans and docs):** #235 `unsafe { p += 1; }` → `E10602` (reproduced); #236 → `E10200 'i32' to 'raw i32'`; #232 and #230 accepted (reproduced); ST-1/ST-2 forms accepted (red holds); ST-3 already reports `E10229` and ST-4 is accepted (controls); the initializer twins report exactly 03-01's table; a generic `x + 1` at a `raw` instance emits `(x + 1)` and runs (so #236 needs no new shape). SDK preprocessor: the union of function-like macros over the hosted-amiga, hosted-amiga-13, host, and mingw units at `-O0/-O2/-Os` plus the vbcc include tree holds 1638 names; its intersection with the 105 in-tree user `ffi` names is `{abs}`, from the vbcc tree only (`#define abs(x) __asm_abs(x)`).

### Summary by Dimension

| # | Dimension | Findings | Highest Severity |
|---|-----------|----------|-----------------|
| 1 | Ambiguities | 1 (PF-009) | 🟡 |
| 2 | Implicit Assumptions | 1 (PF-001) | 🟠 |
| 3 | Logical Contradictions | 2 (PF-003, PF-005) | 🟠 |
| 4 | Completeness Gaps | 1 (PF-009) | 🟡 |
| 5 | Dependency Issues | 0 | — |
| 6 | Feasibility Concerns | 0 | — |
| 7 | Testability | 2 (PF-005, PF-008) | 🟡 |
| 8 | Security Blind Spots | 0 | — |
| 9 | Edge Cases | 1 (PF-006) | 🟡 |
| 10 | Scope Creep Indicators | 0 | — |
| 11 | Ordering & Sequencing | 0 | — |
| 12 | Consistency | 1 (PF-007) | 🟡 |
| 13 | Codebase Alignment | 5 (PF-001, PF-002, PF-004, PF-006, PF-007) | 🟠 |

### Summary by Severity

| Severity | Count | Status |
|----------|-------|--------|
| CRITICAL | 0 | — |
| MAJOR | 3 | all resolved (applied, verified in iteration 2) |
| MINOR | 6 | all resolved (applied, verified in iteration 2) |
| OBSERVATION | 1 | accepted |

---

### PF-001: The macro list's source and profile scope would reject programs that build today 🟠 MAJOR

**Dimension:** Codebase Alignment, Implicit Assumptions
**Location:** 03-02 §Proposed Changes ("from the same `-dM` output it already reads"; "the check applies on every profile"); 01 R5; 07 ST-16, ST-17
**Codebase Evidence:** `c_name_integrity_impl_test.rs:771–779` merges each leg's `-dM` names with the vbcc leg's whole-directory scan (`define_names_under`, :336; `define_dir` :247); the vbcc tree defines `abs(x)`; `c_name_integrity_spec_test.rs:1190–1198` (immutable) binds `ffi c { func abs }` on host and expects it to run; `defined_name` (:321) cannot tell function-like from object-like macros; the hosted-amiga prefix includes `proto/exec.h`, `graphics.h`, `intuition.h`, `layers.h`, `diskfont.h` (`shim_hosted_amiga.c:20–54`), whose inline macros (`Wait`, `Text`, `Move`, …) a union checked on host would reject.
**The Problem:** Read literally, the plan puts `abs` in the list and checks it on host, which breaks an immutable spec test. A union checked on every profile also rejects host programs that bind their own `Wait` or `Text` and build today, contradicting 01 §Compatibility ("programs rejected by R5 build invalid C today").

**Options:**

| Option | Description | Pros | Cons |
|--------|-------------|------|------|
| A | Unit `-dM` only, each name tagged with its profiles, checked for the compiling profile | Matches AR-6 ("extracted with `-dM`") and 01 §Compatibility; robust even if the vbcc leg's own `-dM` holds `abs` | One tab-separated column in the list |
| B | Unit `-dM` only, untagged union, checked on every profile | Smallest change | Still rejects Amiga macro names on host; still breaks `abs` if the vbcc unit `-dM` holds it |

**Recommendation:** Option A.

**Resolution:** Resolved — applied (03-02, 01 R5, 02 relevant-files and risk rows, 07 ST-16/ST-17, 99 3.2.1/3.2.2/3.3.1). The plan now names the spec tests that must stay green (`abs`, `Write`, `Open`/`Read`/`Close`).

```text
Authority: AI — delegated by --auto-design
Eligibility: data format and lookup mechanism (internal interface) inside AR-6's committed-list decision; serves R5 and 01 §Compatibility as written
Objective: reject exactly the ffi bindings a profile's headers break, without false rejections
Decision: Option A
Evidence: c_name_integrity_impl_test.rs:247, :321, :336, :771–779; c_name_integrity_spec_test.rs:1190; profile.rs:24–27; SDK probe intersection {abs} (vbcc tree only)
Rejected alternatives: B (false rejections on host; abs risk); keep the plan (breaks an immutable spec test)
Strongest counterargument: a portable program should not bind a name that breaks on another profile; the union catches that early
Confidence: Med — would change if the owner wants portability-first rejection (reopen as a product ruling)
Hardening: challenger verdict "real, MAJOR"; recommended this hybrid; its added "optional shim" gap was rejected because suffix pieces follow user code (profile.rs:24–27)
Policy version: 1
Root invocation ID: preflight-v150cf-20261208-2204
Reopen triggers: a spec test binding a listed name fails; a profile's unit puts header macros after user code changes order; the owner rules for union rejection
```

### PF-002: The vbcc caller list names two non-invokers, one of them a frozen spec row 🟠 MAJOR

**Dimension:** Codebase Alignment
**Location:** 03-04 §vbcc; 02 relevant-files row; 07 ST-25; 99 5.2.2; index "eight callers"
**Codebase Evidence:** `c_name_integrity_impl_test.rs:227` names `vc +aos68k` only in a comment (no `vc` run); `clorraine_driver_spec_test.rs:504` pins `spec/17-codegen.md:394`'s user-facing row `vc +aos68k …`; `evaluation_order_and_temporaries_spec_test.rs:465` keeps a retry although "the existing one stays as it is" while AR-10 removes every retry; `tools/assessment/emit-all.sh:45` retries; `smoke-test.sh:74` probes `+aos68k`/`+a68k`; `tools/assessment/template/03-01-method-and-evidence.md:26` documents the retry.
**The Problem:** Following the list would edit an immutable spec test's expectation and the frozen spec's compile matrix, and would leave one retry AR-10 removes.

**Recommendation (only viable option):** list the six real invokers with their exact changes; leave `spec/17` and the driver spec test byte-identical; remove the `evaluation_order` retry; update the assessment template; run `make -C docker smoke` and `make bench-shape`; add a known-limitations row for a bare `vc +aos68k`. Considered and dropped: changing the documented line (needs a spec ruling, and the path exists only inside the SDK image).

**Resolution:** Resolved — applied (03-04 §vbcc table, 02, 07 ST-25, 99 5.2.2/5.3.2, index and coverage counts).

```text
Authority: AI — delegated by --auto-design
Eligibility: implementation sequencing and file targeting within AR-10; no spec or product change
Objective: vbcc reads its configuration every time in the repository's harnesses (R8)
Decision: six invokers; spec/17 and the driver spec test unchanged; known-limitations row for the documented line
Evidence: the file:line citations above
Rejected alternatives: keeping the eight-caller list (spec-immutability breach)
Strongest counterargument: the documented user line stays flaky in the image
Confidence: High — documented as a known limitation; a root-cause image change is outside AR-10
Hardening: challenger verdict "real, MAJOR defensible"; same six invokers
Policy version: 1
Root invocation ID: preflight-v150cf-20261208-2204
Reopen triggers: a new vc invoker appears; the owner rules to change spec/17's compile matrix
```

### PF-003: "Once per site and instance" contradicts the audit's once-per-site convention 🟠 MAJOR

**Dimension:** Logical Contradictions
**Location:** 03-01 §Instances (#224 "once per offending instance", #229 "converted duplicates → `E10229`", "once per site and instance"); Error Handling table
**Codebase Evidence:** `own/instance_check.rs:240–243`, :313 (`reported_sites`), doc comments :558, :1519, :3815 ("one site reports once, at its first offending instance"); `sema/stmt.rs:382–402`; `front_end_diagnostics_spec_test.rs` `should_reject_a_repeated_label_in_a_generic_body_once` expects one `E10229` across `i32` and `u8` instances.
**The Problem:** Per-instance reporting repeats a site's diagnostic for each offending instance and double-reports duplicates sema already reported, breaking the established convention and an existing spec test. Under AR-7 an accepted label converts without changing its value, so an audit-side `E10229` can never find a new duplicate.

**Recommendation (only viable option):** once per site, at the first offending instance; no audit-side `E10229`; a site sema reported is not re-reported; an impl case with two offending instances yields one report.

**Resolution:** Resolved — applied (03-01 §Instances and Error Handling, 07 impl row, 99 1.3.1).

```text
Authority: AI — delegated by --auto-design
Eligibility: diagnostic-reporting mechanism matching the existing convention; AR-12 (the twin's report) unchanged
Objective: each generic site reports what its twin reports, once
Decision: once per site at the first offending instance; no audit E10229
Evidence: instance_check.rs:240–243, :558, :1519, :3815; sema/stmt.rs:382–402; the spec test above
Rejected alternatives: per-instance reporting (duplicates; spec test breaks)
Strongest counterargument: a concrete twin per instance would report per function
Confidence: High
Hardening: challenger verdict "real, MAJOR"; recommended dropping audit E10229 entirely
Policy version: 1
Root invocation ID: preflight-v150cf-20261208-2204
Reopen triggers: the owner rules generic diagnostics should repeat per instance
```

### PF-004: #235 code sites are stale 🟡 MINOR

**Dimension:** Codebase Alignment
**Location:** 02 own/expr.rs row; 03-01 §Unsafe; 99 2.2.1
**Codebase Evidence:** `own/expr.rs:765` is the raw-index gate and already checks `unsafe_depth`; the plain `p ± n` gate is :839; :5435 is the element-store gate and already checks the depth; only `check_assign` (:1762) skips it.
**Recommendation (only viable option):** fix the references; 2.2.1 touches :1762 only.
**Resolution:** Resolved — applied. AR-13's decision text keeps its original citation; the decision (a diagnostic-only fix) is unchanged. `Authority: AI — delegated by --auto-design`; Confidence: High; Root invocation ID: preflight-v150cf-20261208-2204.

### PF-005: Red-phase rules contradict the controls 🟡 MINOR

**Dimension:** Testability, Logical Contradictions
**Location:** 99 1.1.2 ("every case fails"), 5.1.2; 01 acceptance 1; 07 §Coverage Goals; 99 success criterion 1
**Codebase Evidence:** probes: ST-3 already reports `E10229 duplicate case value 1`; ST-4 is accepted; ST-16, ST-19 and the outside-`unsafe` halves are controls the plan names elsewhere.
**Recommendation (only viable option):** name the controls once (07 §Coverage Goals) and reference them.
**Resolution:** Resolved — applied. `Authority: AI — delegated by --auto-design`; Confidence: High.

### PF-006: Gate rules miss the Makefile's prerequisite chain and leave overlapping patterns 🟡 MINOR

**Dimension:** Codebase Alignment, Edge Cases
**Location:** 03-04 §Gate; 07 ST-22, ST-23
**Codebase Evidence:** `Makefile:441–445` (`sdk-advanced-build` compiles `workbench-start.c`, `workbench-post.c`, `irq-chain.c`, `fault-cleanup-walker.c`, `wb-resize-driver.c` with `-Werror`) is a prerequisite of `sdk-a600-services`, `sdk-a1200-workbench`, `sdk-a1200-addons`; `gate.py:135` `docker/scripts/sdk-*` matches no file; `gate.py:137` `workbench-*` sends the fixtures to `verify`; ST-23's "gate script, fixture, or shared helper" class cannot be enumerated by a test.
**Recommendation (only viable option):** define *uses* (own recipe, script or sourced script, or a prerequisite's recipe), a per-file table, drop the two broad patterns, and an explicit host-tool allowlist for ST-23.
**Resolution:** Resolved — applied. `Authority: AI — delegated by --auto-design`; Confidence: High.

### PF-007: Gate lines misstate what runs; the close-out runs `verify` twice 🟡 MINOR

**Dimension:** Consistency, Codebase Alignment
**Location:** 99 Phase 5 verify line; 99 6.1 and Phase 6 verify line; 01 acceptance 2; 07 checklist
**Codebase Evidence:** `gate.py:133` maps `examples/amiga/*` to `verify` (not `sdk-a500-gui`); the plan's whole diff holds `shim_hosted_amiga.c`, `shim_host.c`, `own/expr.rs`, and `gui.clo`, so `make gate BASE=<plan baseline>` selects `asan` and `verify` itself (`test_gate.py:30–35`), and 6.1 then ran both again.
**Recommendation (only viable option):** correct the Phase 5 line; 6.1 previews with `DRY=1` and runs `make gate` once, adding `make asan`/`make verify` only for an unselected leg. This keeps AR-15's "one `make verify`". Phases 4 and 5 each still select `verify` through their gates, as AR-15 decided.
**Resolution:** Resolved — applied. `Authority: AI — delegated by --auto-design`; Confidence: High.

### PF-008: ST-13/ST-14 never run the newly accepted pointer arithmetic 🟡 MINOR

**Dimension:** Testability
**Location:** 07 ST-13, ST-14; 03-01 §Unsafe
**Codebase Evidence:** accepting `p += 1` reaches `emit_compound_store` (`own/expr.rs:4879`) with a `raw` target for the first time (today `p += …` is `E10602` and `p++` is `E10222`); ST-13's `&v` makes `p += 1` a one-past pointer.
**Recommendation (only viable option):** run over an array, print the element (`20`, `30`), compare the emitted store with the `p = p + 1` twin, and stop for a ruling if a new emitted shape is needed (pre-gate rule). The phase gate's `asan` leg (selected for `own/`) covers memory safety.
**Resolution:** Resolved — applied. `Authority: AI — delegated by --auto-design`; Confidence: High.

### PF-009: The read-error contract misses two guide pages and has no appendix home 🟡 MINOR

**Dimension:** Completeness Gaps, Ambiguities
**Location:** 03-03 §Proposed Changes; 99 4.2.2; index related files
**Codebase Evidence:** `docs/c-to-clorraine.md:126–128`, :290 and `site/language/from-c.md:180–182` say callers cannot tell end of file from an error; `spec/appendix-stdlib.md` has no `std.io` section (§4 convention, §14.21 `recvSocket` row at :1070).
**Recommendation (only viable option):** update both guide pages; add the row in a new `### 4.1 Byte transfers (std.io)` after the §4 table, in the §14.21 shape.
**Resolution:** Resolved — applied. `Authority: AI — delegated by --auto-design`; Confidence: High.

### PF-010: The unit-wide `-dM` over-approximates what can rewrite a prototype 🔵 OBSERVATION

**Location:** 03-02
**Evidence:** `profile.rs:24–27`: the hosted-amiga suffix pieces follow the program, so their macros cannot rewrite a user prototype, yet they appear in the unit's `-dM`.
**Resolution:** Accepted — conservative by design; recorded in 03-02 as the documented cost. Phase 3's known-limitations update describes the rejection.

---

### Iteration 2 evidence

- Every PF-001…PF-009 edit was re-read in place; a grep for the stale phrases (`eight`, `once per site and instance`, `once per offending`, `selects sdk-a500-gui`, `same -dM output`, `every profile`) finds only the coverage notes that now record the correction, and AR-13's preserved citation.
- Regression check: the new control list matches every case marked as a control in 99; ST-22's sets match the 03-04 table and the Makefile; ST-23's allowlist plus the rules cover all 42 files in `docker/scripts/`; the 03-02 profile tags keep ST-15 (rejected on hosted-amiga) and ST-16 (accepted on host) consistent; R5 and 03-02 now say the same thing.
- No new finding. Adversarial checklist: (1) a bias toward the plan's union design was tested by the challenger and reversed; (2) C preprocessor behavior (function-like macros expand only when followed by `(`) is standard C99 §6.10.3 behavior; the conclusions rest on the probes, not memory; (3) an expert might prefer portability-first union rejection: recorded as PF-001's reopen trigger.
