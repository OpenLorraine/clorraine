# Ambiguity Register: G0 leftovers

> **Status**: ✅ GATE PASSED — all 20 decisions resolved (AR-17–AR-19 and the revised AR-08–AR-12 come from preflight iteration 1)
> **Last Updated**: 2026-12-11
> **Discovery baseline**: `22a7d2e9` (`develop`)
> **Authority mode**: `--auto-design` (policy v1, root invocation `g0-leftovers-2026-12-11-22a7d2e9`) for eligible technical rows; reserved rows cite the owner

**Planning target:** the eight open G0 issues the owner named on 2026-12-11 ("using codeops, create a plan, preflight, execute and deliver the 8 leftovers: #247, #258, #260, #266, #269, #286, #290, #292 first"), before G1.

**Context:** the eight issue bodies and comments, `docs/known-limitations.md` §7–§8 rows for each issue, the [release ladder](../v1.5.0-release/00-index.md) and its after-G4 table, the [candidate follow-ups](../v1.5.0-candidate-followups/00-index.md) rulings (AR-04, AR-05, AR-06), the frozen `spec/`, `compiler/src/{sema,own,codegen}`, and the existing suites.

**Modification set:** this plan, its roadmap row, and the release index's record section. No frozen-spec edit is authorized or needed (AR-14).

| # | Category | Decision | Resolution | Status |
|---|---|---|---|---|
| AR-01 | Scope (reserved) | How far does the batch go, given the earlier post-G4 deferrals of the generic #269 shapes and the per-instance typing #247/#258 need? | **Check-only, all reachable.** Fix every shape that a check fixes, or that today emits C that does not build and can go through the existing emitter. Programs accepted today keep byte-identical C. Only #269 shape 3 (a callable `assert` field at a generic instance, which needs per-instance emission) stays open with #203. **Authority:** owner, 2026-12-11 (question round, option "Check-only, all reachable"). | ✅ Resolved |
| AR-02 | Behavior (reserved) | #266: which rule for an `ffi` binding to a GCC built-in the headers do not declare? | `E11101` only when the binding's C prototype differs from GCC's built-in type; a matching binding (`sqrt(x: f64): f64` on host) keeps building. The built-in list with GCC's types is committed data per profile, derived from the pinned compilers and checked exactly in the SDK image. **Authority:** owner, 2026-12-11 ("E11101 on mismatch only"). | ✅ Resolved |
| AR-03 | Behavior (reserved) | #290: a pointee write through a copy-captured raw pointer | Accepted: `p.f = v` through a `[p]` capture writes the pointee, not the captured binding (spec 06 L-4 governs the binding). A whole-binding write keeps `E10402`. **Authority:** owner, 2026-12-11 ("Accept the pointee write"). | ✅ Resolved |
| AR-04 | Delivery (reserved) | Commits, push, issue closes | `exec-plan --auto-commit` on `develop`, one commit per verified task group. One batched push at the end. Close every fully fixed issue with evidence; an issue with a residual stays open with a status comment. **Authority:** owner, 2026-12-11 ("Commit on develop, no push" with the stated one-push-at-the-end and close-with-evidence description). | ✅ Resolved |
| AR-05 | Technical (check rule) | #286: how does the instance stop adding `E10602` before `E10218`? | The condition audit's verdicts are computed before the arithmetic audit reports, and an operation whose value is a rejected condition at that instance adds no `unsafe` report; every other operation keeps its `E10602`. Delegated — D-05. | ✅ Resolved |
| AR-06 | Technical (check rule) | #292: what does an `unsafe` prefix on a raw store cover? | The whole target expression, as spec 04 §7 says (the prefix wraps one unary expression): the pointer expression's own implied or explicit dereferences are evaluated under the prefix. The right-hand side stays outside. Delegated — D-06. | ✅ Resolved |
| AR-07 | Technical (check rule) | #290: which writes count as pointee writes? | A write whose projection path crosses a `raw` value before its last step: the first hop of a `raw` binding (already the #284 rule), a `raw` field or element on the path (`h.ptr.f`, `hs[0].ptr.f`), for parameters, `const` locals, and copy captures. It lifts only `E10024`, `E10023` and `E10402`; a write that stops at the raw value itself (`h.ptr = q`, `q = r`, `p = q` in a lambda) keeps its report. View-element stores the lift reaches are judged by the #283 stopgap's non-frame-local-root rule. Delegated — D-07. | ✅ Resolved |
| AR-08 | Technical (check rule) | #260: data and rule | A new committed list `compiler/src/codegen/c_decls.txt`: `name<TAB>profiles` (with `:rc24` marks as in `c_macros.txt`), the typedef, object and enumerator names each GCC leg's unit declares. The derivation (in `c_name_integrity_impl_test.rs`) takes the scan's names minus macros and keeps a name only when a probe unit per leg (`int NAME(void);` after the unit) makes GCC report `redeclared as different kind of symbol`; it asserts exactness in the SDK image (skipped without `m68k-amigaos-gcc`) and for rc24 under `CLORRAINE_RC24_ROOT`. vbcc is not judged (documented). `check_ffi_collisions` reports `E11101` with a new help line. Delegated — D-08. | ✅ Resolved (revised by PF-008, PF-011) |
| AR-09 | Technical (check rule) | #266: how is "differs from GCC's type" decided without a C compiler? | A committed list `compiler/src/codegen/c_builtins.txt` keyed by **leg** (each leg names its profile; rc24 legs marked): every GCC built-in function the leg's unit does not declare, with GCC's type string, plus each leg's canonical spelling of the ABI typedefs the `ffi` prototype uses. A profile rejects a binding with `E11101` when, on any of its GCC legs, the name is listed and the binding's canonically spelled type differs (an unspellable part counts as different). Derivation: candidates are the pinned `cc1`'s `__builtin_*` names and their library spellings; one batched probe unit per leg declares each candidate with an extra parameter, so GCC prints the whole `expected '…'` type; a name GCC reports as an ordinary conflict (header-declared) is excluded. Exactness checked in the SDK image and for rc24. vbcc is not GCC and is not judged. Delegated — D-09. | ✅ Resolved (revised by PF-005, PF-008, PF-010) |
| AR-10 | Technical (check rule) | #258: where is an imported member judged, and how does a generic call instantiate? | Keep the recorded type `unknown`. Extend the judged type to every remaining position on the limitations row: assignment into a judged local, member reads and dot calls through it (`q.red`, `q.len()`, `q.name()`, `q.assert(m)`), the `assert`/`panic` dot receiver, array literals of members and their elements, a conditional with a `null` or opaque-member arm. A generic call binds a type parameter from the judged enum as the twin does, so `f(Color.red)` instantiates the enum instance and `g(1, Color.red)` reports the twin's `E10200` (AR-19). The module-qualified `case` label is excluded (AR-18). Delegated — D-10. | ✅ Resolved (revised by PF-002, PF-007, PF-009) |
| AR-11 | Technical (check rule) | #269: which dot forms reach their free forms? | `null.panic()` reports `E10012` as `panic(null)`. `x.panic()` with `x: T` is the free form `panic(x)`, judged per instance. `c.v.assert(m)` on an opaque member is the free form `assert(c.v, m)` at each instance whose member type has no `assert` field; an instance whose receiver type has an `assert`/`panic` field reports the free form's report there (`E10218` for `assert`, whose receiver is no `bool`; `E10200` for `x.panic()`, whose receiver is no text), because lowering cannot pick the field per instance (PF-004, RV-004). `c.m.panic()` stays `E10212`: its free form emits invalid C (PF-003). Shape 3 stays (AR-01). Delegated — D-11. | ✅ Resolved (revised by PF-003, PF-004) |
| AR-12 | Technical (check rule) | #247: how does an instance type the remaining scrutinee shapes? | Sema records the opaque scrutinee's shape: a call (its callee key and argument shapes), a dot call, a conditional, a negation, an index, an operand, or a recorded operation. The audit resolves it per instance: a generic callee's type arguments are re-derived by matching its declared parameter types against the arguments' instance types, a concrete callee by its declaration; a conditional through both arms; a negation through its operand; an index through the element type; operations through `switch_operation_type`. No `ir/` record. An unresolved shape stays accepted and documented. Delegated — D-12. | ✅ Resolved (revised by PF-012) |
| AR-13 | Testing strategy | Spec tests and evidence | One new suite `compiler/tests/g0_leftovers_spec_test.rs`, referencing `RDC_ASAN`/`RDC_UBSAN`, red on each phase baseline before its fix; strict C on every applicable profile; the base/head emission comparison (ST-17); reviews per the AGENTS.md dispatch, at most two at a time. The data-file exactness cases extend `c_name_integrity_impl_test.rs`. Delegated (testing strategy). | ✅ Resolved |
| AR-14 | Pre-gate compliance | Do the fixes stay inside the G0 rules? | Yes. Every change is in `sema/`, the instance audit in `own/instance_check.rs`, the write checks in `own/place.rs`/`own/expr.rs`, or the `ffi` collision check in `codegen.rs`, which writes no C. Newly accepted programs (#290, #292, #258 generic call and qualified label, #269 dot forms, the #247 integer instances already accepted) use emitter paths their concrete or free-form twins use. No lowering, `ir/`, or C-shape change; accepted programs keep byte-identical C (ST-17). No spec change: each fix applies a rule the spec states. Delegated — D-14. | ✅ Resolved |
| AR-15 | Verification commands | Task and gate commands | Task verify: `make -C docker exec CMD="cargo test --test g0_leftovers_spec_test --test candidate_followups_spec_test --test b1_g0_completion_spec_test -- --test-threads=2"` (84 tests observed on the baseline before the new suite exists). Gate: `make gate BASE=<phase baseline tree>`; close-out `make gate BASE=<plan baseline>`. Detected from AGENTS.md; the owner's standing rule. | ✅ Resolved |
| AR-16 | Architecture (file size) | Every touched compiler file is over the size signal (`own/expr.rs` 6,173, `own/instance_check.rs` 5,219, `own/place.rs` 5,145, `sema/call.rs` 3,171, `sema/expr.rs` 2,684, `sema/mod.rs` 2,346, `codegen.rs` 1,980; tests `c_name_integrity_impl_test.rs`) | `deferred` to G1 (#147 crate split), as in the previous plans; no restructuring before the gate. The new suite is created with one concern. | ✅ Resolved |
| AR-17 | Scope (pins) | Existing spec tests pin behavior this plan reverses | Rewrite with the fix, naming the replacement: `candidate_followups_spec_test` `should_keep_rejecting_a_write_through_{a_raw_field_of_a_read_only_parameter,a_const_raw_local,a_copy_captured_raw_pointer}` → `should_accept_…` (run and observe the store; task 1.2.1); `candidate_read_checks_spec_test` `should_keep_the_generic_dot_call_rejections` and `b1_g0_completion_impl_test` (`x.panic()` → `E10212`) → the per-instance free-form judgment (task 3.2.1). The module-qualified label pins (`b1_g0_completion_spec_test:744`, `candidate_diagnostics_spec_test:874`) stay (AR-18). **Authority:** owner, AR-01 and AR-03 (each pin documented the limitation its issue tracks). | ✅ Resolved (PF-001) |
| AR-18 | Scope boundary | The module-qualified `case` label (`case lib.Color.blue:`) | Stays `E10224`: the label is lowered as a written value and a qualified enum path is not emittable (#150). Recorded on #150; removed from the #258 row. Applies AR-01's no-emitter-change rule. Delegated — D-18. | ✅ Resolved (PF-002, PF-022) |
| AR-19 | Behavior (compatibility) | #258 newly rejects programs that build today (`q = 1.5` into a local inferred from an imported member; `g(1, Color.red)`, `g(x, Color.blue)`) | Reject them as the module-local twin does (spec 02 conversions); `CHANGELOG.md` lists them as **Breaking**. The compatibility clause reads: accepted programs keep byte-identical C; newly rejected programs are the twin-parity rejections listed in ST-07/ST-08. Delegated — D-19. | ✅ Resolved (PF-009, PF-021) |
| AR-20 | Process | Gating phases 2–4 | Phases 2–4 were built and reviewed together while the phase 1 gate ran (shared host, hours per gate); one `make gate BASE=<phase 1 commit>` gates them, then the close-out gate from the plan baseline. Residuals found in review are filed (#293, #294, #295) or commented (#203, #150) and documented. Delegated (process within the owner's standing gate rule). | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 8 candidates · 3 residual limits · Effort: high→unknown (host disclosure unavailable) · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-11; artifacts: issues #247, #258, #260, #266, #269, #286, #290, #292, their limitation rows, and the discovery probes in [02](02-current-state.md)

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | Which residual shapes each issue still has | Every shape on the eight limitation rows, reproduced on `22a7d2e9` | — | CV-01 (post-G4 deferrals), CV-02 (#269 shape 3) | AR-01 | High |
| Behavior and edges | Twins, controls, newly reachable stores | Module-local twins for #258; free forms for #269; block twins for #292; `E10023`/`E10024`/`E10402` controls; the #283 stopgap reach for #290 | Shapes outside the rows (by reasoning only) | CV-03 (#290 copy capture), CV-04 (#290 view stores reach the #283 rule) | AR-03, AR-07 | Med |
| Technical and data | Header data, GCC built-ins, profiles | `c_names.txt`/`c_macros.txt` and their derivation; `ffi_signature` spelling (`LONG`, `APTR`); the GCC `expected '…'` diagnostic | vbcc (no built-ins) | CV-05 (#260 data source), CV-06 (#266 canonical spelling) | AR-08, AR-09 | Med |
| Risk and stakeholders | Pre-gate rule, compatibility, CI runner | Release ladder; the host-only CI skips SDK-only data checks (22a7d2e9) | Physical hardware not involved | CV-07 (emission compatibility), CV-08 (data checks only in the SDK image) | AR-14, AR-13 | High |

**Source note:** CV-01 → AR-01; CV-02 → AR-01/AR-11; CV-03 → AR-03; CV-04 → AR-07; CV-05 → AR-08; CV-06 → AR-09; CV-07 → AR-14; CV-08 → AR-08/AR-09.

## Delegated resolutions

**D-05 (AR-05)**
Authority: AI — delegated by --auto-design
Eligibility: instance-audit ordering; diagnostic only.
Decision: compute condition verdicts first and skip the `E10602` report for an operation whose value is a condition rejected at the same instance.
Evidence: on `22a7d2e9` the generic `if (c.v + 1)` reports `E10602` then `E10218`; the concrete twin reports only `E10218` because ownership checks stop after a semantic error.
Rejected alternatives: suppress `E10602` for every generic operation inside a rejected condition's function — hides independent errors.
Strongest counterargument: two independent errors at one span are both true; the twin shows only one.
Confidence: High.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: a generic program whose concrete twin reports both codes.

**D-06 (AR-06)**
Authority: AI — delegated by --auto-design
Eligibility: check mechanism; spec 04 §7 decides the semantics.
Decision: evaluate the store's pointer expression under the prefix's `unsafe_depth` (`own/expr.rs:1974-1985`).
Evidence: `unsafe *hp.ptr = 11` reports `E10600` at `hp.ptr`; `unsafe { *hp.ptr = 11; }` runs.
Rejected alternatives: document that the pointer operand is judged separately — contradicts the spec's one-unary-expression rule.
Confidence: High.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: a prefixed store whose run differs from its block twin.

**D-07 (AR-07)**
Authority: AI — delegated by --auto-design (copy-capture semantics: owner, AR-03)
Eligibility: write-check mechanism for owner-approved false-rejection fixes.
Decision: a type walk over the write's projections from the binding's declared type; a `raw` value reached before the last projection makes it a pointee write. Applied in `write_place` (`E10023`, `E10024`) and in sema's `reject_capture_write` (`E10402`).
Evidence: `(*q).f = 4` and `(*h.ptr).f = 4` are accepted and run; a `const` raw global already writes its pointee (`writes_through_raw_global`).
Rejected alternatives: first-hop only (leaves `h.ptr.f`, the issue's case).
Strongest counterargument: a walk through an element hop must keep the element type; the walk uses the sema type table, not the projection's recorded type.
Confidence: High.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: a newly accepted view-element store that dangles (the #283 stopgap must reject it).

**D-08 (AR-08)**
Authority: AI — delegated by --auto-design
Decision: per-profile list of typedef/object/enumerator names; exactness checked in the SDK image.
Evidence: `c_names.txt` mixes functions (a matching function binding is the point of `ffi`) and has no profiles; `c_macros.txt` is the per-profile precedent (`7cf4c41a`, `22a7d2e9`).
Rejected alternatives: reject every `c_names.txt` name — rejects `puts` and every header function binding.
Confidence: High.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: a listed name that no leg declares, or a leg that declares an unlisted one.

**D-09 (AR-09)**
Authority: AI — delegated by --auto-design (rule: owner, AR-02)
Decision: GCC type strings from the pinned compilers; canonical prototype spelling from a committed per-profile scalar table; unspellable types count as different.
Evidence: `sqrt(x: i32): i32` emits `LONG sqrt(LONG);` and GCC reports `expected 'double(double)'`; `sqrt(f64): f64` builds.
Rejected alternatives: run GCC from `clc` (emission must not depend on the build machine); reject every built-in name (owner chose AR-02).
Strongest counterargument: a GCC upgrade changes the list; the SDK-image exactness check catches it, as for the macro list.
Confidence: Med — the canonical spelling table is the risk; ST-06 pins both directions per profile.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: a binding the list accepts that fails `-Werror=builtin-declaration-mismatch`, or one it rejects that builds.

**D-10 (AR-10)**
Authority: AI — delegated by --auto-design
Decision: extend the judged type; instantiate a generic from it; fold the qualified member.
Evidence: the module-local twins on `22a7d2e9` report `E10500`, `E10200`, `E10212`, `E10218` for the residual shapes and run the generic call; the declared-type form `let r: Color = Color.red; f(r)` already emits `ClColor` and runs.
Rejected alternatives: record the enum type — changes C for accepted programs (`i32 q` → `ClColor q`), against AR-14.
Confidence: Med-High.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: an imported form whose report or run differs from its twin.

**D-11 (AR-11)**
Authority: AI — delegated by --auto-design
Decision: route the generic dot forms to the free forms' per-instance judgments and lowering; keep the field-first lookup.
Evidence: `panic(x)` with `x: T` panics at `h("s")` and reports `E10200` at `h(1)`; `assert(c.v, "m")` reports `E10218` at an `i32` member.
Rejected alternatives: keep the post-G4 deferral (owner chose AR-01).
Confidence: Med — depends on the lowering of the recorded free form at an instance; ST-10–ST-12 pin the runs.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: a dot form whose run or report differs from its free form.

**D-12 (AR-12)**
Authority: AI — delegated by --auto-design
Decision: a bounded per-instance scrutinee resolver; unresolved shapes stay accepted and documented.
Evidence: the emitter already resolves `id(c.v)` at the instance (the C calls the `f64` instance), so the callee identity exists after monomorphization.
Rejected alternatives: reject unresolved generic scrutinees at the declaration — false rejections at integer instances.
Confidence: Med.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: an ST-14 shape accepted, or an ST-15 integer instance rejected.

**D-18 (AR-18)**
Authority: AI — delegated by --auto-design (applies owner rule AR-01)
Decision: keep `E10224` for the qualified label; record it on #150.
Evidence: `own/statements.rs:1850-1853` lowers labels as written values; `let x: Color = lib.Color.blue;` already emits `lib` undeclared (#150).
Confidence: High.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: a G4 emitter change that spells qualified enum paths.

**D-19 (AR-19)**
Authority: AI — delegated by --auto-design
Decision: twin parity wins; Breaking entries in the changelog.
Evidence: module-local twins report `E10200`; the imported forms truncate a float or bind `T = i32` silently.
Strongest counterargument: these programs build and run today.
Confidence: High.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: an owner ruling that imported members convert implicitly.

**D-14 (AR-14)**
Authority: AI — delegated by --auto-design
Decision: check-only changes plus existing emitter paths; ST-17 proves byte-identical C for programs accepted by both compilers.
Evidence: release index gate table and the G0 rule (`v1.5.0-release/00-index.md:113-114`).
Confidence: High.
Policy version: 1 · Root invocation ID: g0-leftovers-2026-12-11-22a7d2e9
Reopen triggers: any lowering, `ir/`, or emitter edit becoming necessary.
