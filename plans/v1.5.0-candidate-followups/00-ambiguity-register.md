# Ambiguity Register: v1.5.0 Candidate follow-ups

> **Status**: ✅ GATE PASSED — all 12 decisions resolved
> **Last Updated**: 2026-12-11 14:19
> **Discovery baseline**: `1b981b46` (`develop`)
> **Authority mode**: `--auto-design` (policy v1, root invocation `followups-2026-12-11-c13e9b7b`); reserved rows cite the owner

**Planning target:** the follow-up batch the owner chose on 2026-12-11 ("do the follow-up batch"): #284, #288, #287 and a diagnostic stopgap for #283, as proposed in the batch table that preceded the request.

**Context:** the [candidate close-out](../v1.5.0-candidate-closeout/00-index.md) rulings and findings, the [release ladder](../v1.5.0-release/00-index.md), the frozen `spec/`, `compiler/src/own/`, `compiler/runtime/`, and the existing suites.

**Modification set:** this plan, its roadmap row and the release-index link during authoring. No frozen-spec edit is authorized or needed: each fix brings the implementation to rules the spec already states (AR-12).

| # | Category | Decision | Resolution | Status |
|---|---|---|---|---|
| AR-01 | Scope (reserved) | Which issues does the batch fix? | #284, #288, #287, and a diagnostic stopgap for #283. Out: #286, #285, #236's milestone, the lowering fix for #283, #289, #290, and generic #269. **Authority:** owner, 2026-12-11 ("using codeops, do the follow-up batch"), referring to the proposed batch (#284, #288, #287, #283 stopgap; #286 and #285 to wait). | ✅ Resolved |
| AR-02 | Technical (diagnostic rule) | #283: which raw-dereference stores does the stopgap reject? | Reject a raw-dereference store into a view-like target when the **lowered** stored value's backing is a compiler-generated owner that does not live in the function body scope. That covers a non-empty `lowered_temp_owners`, or an owner binding from `lowered_owner_bindings` whose scope is not the body scope. Report `E10030` at the value. Delegated — see record D-02. | ✅ Resolved |
| AR-03 | Technical (diagnostic text) | #283: message and help | Use the existing `E10030` registry template `borrow of {subject} does not live long enough` with `subject` from `owner_subject` ("a compiler-generated owner" or "a statement temporary"). Keep the registry help `finish the use before the owner's scope ends`. Workaround documented: bind the value to a named local first. Delegated — see D-03. | ✅ Resolved |
| AR-04 | Technical (check rule) | #284: which writes through a raw pointer stop counting as writes to a read-only parameter? | The first-hop rule: a write whose binding's own type is `raw` and whose projection path is non-empty writes the pointee. It skips the `E10024` read-only-parameter report and nothing else. This mirrors `writes_through_raw_global` (`compiler/src/own/expr.rs:4950`). Whole-binding writes (`p = q`) keep `E10024`. Delegated — see D-04. | ✅ Resolved |
| AR-05 | Scope boundary (reserved) | Should #284's rule also lift `E10023` (`const` raw local) and the raw field of a read-only struct parameter (`h.ptr.f`)? | No; they are outside #284's stated case. They stay rejected, with the accepted explicit spelling `(*q).f` / `(*h.ptr).f`. Tracked as #290 and documented. **Authority:** AR-01's strict scope; the challenger's recommendation to fold `E10023` in is recorded in D-04 and not adopted. | ✅ Resolved; residual #290 |
| AR-06 | Technical (check rule) | #288: how does an `unsafe` prefix apply to a bare dereference store target? | The prefix covers the target's dereference whether or not the target has projections (`unsafe *p = v`, `unsafe *p += v`, `(unsafe *p) = v`, update operators). The right-hand side stays outside the prefix (spec 04 §7), so `unsafe *p = *q` still reports `E10600` at `*q`. Delegated — see D-06. | ✅ Resolved |
| AR-07 | Technical (runtime) | #287: how does the host runtime keep stdout output before a fault? | `cl_trap` and `cl_panic` in `compiler/runtime/shim_host.c` call `fflush(stdout)` before writing their stderr line. The Amiga shim already flushes stdout (`shim_hosted_amiga.c:1248,1279`), and the freestanding shim writes unbuffered (`shim_freestanding.c:249,268`), so only the host shim changes. Delegated — see D-07. | ✅ Resolved |
| AR-08 | Testing strategy | Spec tests and evidence | One new suite, `compiler/tests/candidate_followups_spec_test.rs`, that references `RDC_ASAN`/`RDC_UBSAN` so the sanitizer runners include it. It is red on the plan baseline before each fix, and green with the fix. Also strict C on every applicable profile, the base/head emission comparison (ST-07), and independent reviews per the AGENTS.md dispatch rules in waves of at most two. Delegated (testing strategy). | ✅ Resolved |
| AR-09 | Verification commands | Task and gate commands | Task verify: `make -C docker exec CMD="cargo test --test candidate_read_checks_spec_test --test candidate_diagnostics_spec_test -- --test-threads=1"` (92 tests observed on the baseline; see 99). Gate: `make gate BASE=<phase baseline tree>`, with the close-out gate from the plan baseline. Detected from AGENTS.md; the owner's standing rule uses `make gate`, not `make verify`, unless the selector chooses it. | ✅ Resolved |
| AR-10 | Release placement (reserved) | Where do the fixes land, and who closes the issues? | They land on `develop` under `CHANGELOG.md` [Unreleased]; `release-1.5.0` owns publication. Issue closes and project-card changes need the owner's ruling at close-out, as in the previous plan's AR-09. **Authority:** owner's standing release and tracker rules (AGENTS.md; candidate close-out AR-09). | ✅ Resolved |
| AR-11 | Architecture (file size) | `own/expr.rs` (5,899 lines) and `own/place.rs` (5,143) exceed the size signal; `runtime/shim_host.c` is 740 | Defer splitting the two `own/` files to G1 (#147 crate split). The owner's release ladder forbids `own/` restructuring before B1+G0 is green, so no split happens here. `shim_host.c` is recorded keep-whole: it is one runtime unit embedded whole into emitted C (`compiler/src/profile.rs:10`). | ✅ Resolved |
| AR-12 | Pre-gate compliance | Do the fixes stay inside the B1/G0 rules? | Yes. #283 adds a diagnostic and changes no lowering. #284 and #288 correct false rejections through existing emitter paths: `q->f = 4` for the raw local, and the `unsafe { *p = v; }` block form. #287 is a runtime-shim fix, like the B1 shim fixes already in v1.5.0 (#105, #107). Programs already accepted emit byte-identical C, except that host units carry the two shim lines. No `codegen/` or `ir/` change. Delegated. | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 9 candidates · 2 residual limits · Effort: high→unknown (host disclosure unavailable) · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-11; artifacts: issues #283, #284, #287, #288 and the discovery probes behind AR-02–AR-07

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | Batch membership and residuals | AR-01 batch list; #286, #285 and #236 excluded | — | CV-01 (`E10023`/`h.ptr.f` scope), CV-02 (template leak) | Both became residual issues #290 and #289 | High |
| Behavior and edges | #283 value shapes; #284/#288 spellings | Calls, conditionals (owner, mixed, view of mixed), field of a fresh struct, array literals and elements, templates, keep-owner controls; compound, update and prefix forms; whole-binding writes | Generic `raw T` view targets, by reasoning only (the view branch is not taken in a generic body) | CV-03 (mixed conditional is a UAF), CV-04 (template must stay accepted), CV-05 (keep-owner oracle), CV-06 (`unsafe *p = *q` RHS) | ST-01–ST-05 pin each | Med |
| Technical and data | Emission, runtime shims, gate legs | `own/expr.rs:1973`, `own/place.rs:183`, `lower.rs:4671,4768,7513`; the Amiga and freestanding shims; the `gate.py` runtime rule | — | CV-07 (host-only shim change), CV-08 (host C differs only by the shim lines) | ST-07 | High |
| Risk and stakeholders | Oracles, compatibility, pre-gate rule | The `probe_flush` suites; the `spec/tests/run` fault goldens print nothing before faulting; release ladder | Physical hardware not involved | CV-09 (existing oracles that pin empty stdout before a fault) | None found; ST-06 controls | High |

**Source note:** CV-01 → AR-05; CV-02 → #289 (out of scope); CV-03, CV-04, CV-05 → AR-02/ST-01–ST-02; CV-06 → AR-06/ST-05; CV-07, CV-08 → AR-07/AR-12/ST-07; CV-09 → AR-07/ST-06.

## Delegated resolutions

**D-02 (AR-02)**
Authority: AI — delegated by --auto-design
Eligibility: compiler diagnostic mechanism within the owner-approved stopgap scope; no lowering change.
Objective: reject every raw-dereference store whose stored view dangles, without rejecting a valid program.
Decision: judge the lowered stored value's backing, after the existing lowering in the raw-store view branch of `check_assign` (`compiler/src/own/expr.rs`), and report `E10030` when the backing is a compiler-generated owner outside the function body scope.
Evidence: probes on `c13e9b7b`, confirmed by the blind challenger. `*pv = stringOf(..)`, `flag ? s : stringOf(..)`, `flag ? v : view(stringOf(..))`, `view(flag ? s : stringOf(..))`, `mkH().name`, array literals of `stringOf` and `(*pa)[0] = stringOf(..)` are each a heap-use-after-free. `*pv = view(stringOf(..))` (the spec oracle `keep-owner-raw-store`), `*pv = s`, string literals and view-of-view arrays run clean. `*pv = $"t{n}"` is no use-after-free but leaks (#289). The scoped owner comes from `materialize_scoped_owner` (`lower.rs:7478-7502`); kept owners move to the body scope (`lower.rs:7513`).
Rejected alternatives: (A) a source-type rule misses the `str`-typed use-after-free shapes and rejects the safe template. (B) source provenance never yields `Provenance::Temp` (`place.rs:1069-1165`), so it cannot fire. (C) the escaping-view-store rule rejects named locals and the keep-owner oracle.
Strongest counterargument: the rule depends on where lowering places owners, so the accepted set can shift if lowering changes.
Confidence: Med — the ST-01/ST-02 matrix pins the accepted set; a failing keep-owner control or a missed shape reopens it.
Hardening: blind challenger verdict "D" (2026-12-11).
Policy version: 1
Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: any ST-01 shape accepted, any ST-02 control rejected, or a lowering change to `materialize_scoped_owner` or `move_binding_to_body_scope`.

**D-03 (AR-03)**
Authority: AI — delegated by --auto-design
Eligibility: diagnostic wording within the registry template (spec 14 §1).
Decision: the `E10030` template with `owner_subject`'s generated-owner phrase and the registry help.
Evidence: the out-slot rule already reports `borrow of a statement temporary does not live long enough` for the named twin (`expr.rs:3998-4003`), and `owner_subject` renders generated owners (`liveness.rs:613`).
Rejected alternatives: a new code (needs a frozen-spec change); `E10033` (its registry meaning is a field or global escape).
Strongest counterargument: the user did not write an owner, so "compiler-generated owner" is abstract; the documented workaround names the fix.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: an owner ruling on diagnostic wording.

**D-04 (AR-04)**
Authority: AI — delegated by --auto-design
Eligibility: ownership-check mechanism for an owner-approved false-rejection fix.
Decision: first-hop raw binding with non-empty projections skips the `E10024` report in `write_place` (`compiler/src/own/place.rs:183`).
Evidence: the local raw copy `q.f = 4` is accepted and emits `q->f = 4`; a `borrow` raw parameter is accepted. `p.f = 4`, `p.f += 4`, `p.f++`, `p[1] = 4` and `unsafe p.f = 4` all report `E10024` today; the whole-binding write `p = p` must stay rejected. Globals use the same rule (`expr.rs:4950-4957`).
Rejected alternatives: (B) any raw hop on the path: semantically wider, but it makes locals and parameters more permissive than the global rule and needs a type walk that loses the type after an element hop (`expr.rs:5595-5600`). (C) a docs-only change contradicts spec 04's implied-dereference row. The challenger's suggestion to also lift `E10023` is out of scope (AR-05).
Strongest counterargument: `h.ptr.f` stays a false rejection while `(*h.ptr).f` is accepted.
Confidence: High.
Hardening: blind challenger verdict "A" (2026-12-11).
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: a parameter ABI that const-qualifies the pointee, or an owner ruling that widens #284.

**D-06 (AR-06)**
Authority: AI — delegated by --auto-design
Eligibility: check mechanism; the spec rule already decides the semantics (spec 04 §7: the prefix wraps one unary expression).
Decision: drop the `!projections.is_empty()` condition at `compiler/src/own/expr.rs:1973`, so the prefix covers a bare dereference target the way it covers a projected one.
Evidence: `unsafe *p = 6` and `unsafe *p += 1` report `E10600` today; `unsafe { *p = 6; }` is accepted; `unsafe (*s).f = 6` and `unsafe p[0] = 6` are accepted.
Rejected alternatives: keep the limitation and document it, which contradicts the spec rule.
Strongest counterargument: the comment at `:1971-1972` names the bare-target limit as deliberate, but no ruling or test records it; the spec rule wins.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: an ST-05 C comparison that is not byte-identical to the block form.

**D-07 (AR-07)**
Authority: AI — delegated by --auto-design
Eligibility: runtime mechanism for an owner-approved fix.
Decision: `fflush(stdout)` at the start of the host `cl_trap` and `cl_panic`, before the stderr line.
Evidence: piped stdout loses `before` before `panic: b` (exit 134). The Amiga shim flushes stdout before exiting; freestanding writes unbuffered. Host oracles that expect printed text before a fault rely on a test-only `probe_flush()` (`evaluation_order_and_temporaries_spec_test.rs:919`, `front_end_limits_spec_test.rs:1247`). No oracle expects lost output.
Rejected alternatives: unbuffered stdout at startup (changes every host program's I/O cost); flushing after stderr (the stdout text could then follow the fault line in a merged stream).
Strongest counterargument: a program that redirects stdout to a slow pipe now blocks briefly before reporting the fault; that is the normal `exit()` behavior.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: a host oracle that pins empty stdout after printed output.
