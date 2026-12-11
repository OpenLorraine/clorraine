# Ambiguity Register: v1.5.0 Candidate follow-ups

> **Status**: ✅ GATE PASSED — all 19 decisions resolved (AR-13–AR-15 and the revised AR-02, AR-03, AR-04, AR-06, AR-12, AR-13, AR-14 come from preflight iterations 1–2)
> **Last Updated**: 2026-12-11 18:27
> **Discovery baseline**: `1b981b46` (`develop`)
> **Authority mode**: `--auto-design` (policy v1, root invocation `followups-2026-12-11-c13e9b7b`); reserved rows cite the owner

**Planning target:** the follow-up batch the owner chose on 2026-12-11 ("do the follow-up batch"): #284, #288, #287 and a diagnostic stopgap for #283, as proposed in the batch table that preceded the request.

**Context:** the [candidate close-out](../v1.5.0-candidate-closeout/00-index.md) rulings and findings, the [release ladder](../v1.5.0-release/00-index.md), the frozen `spec/`, `compiler/src/own/`, `compiler/runtime/`, and the existing suites.

**Modification set:** this plan, its roadmap row and the release-index link during authoring. No frozen-spec edit is authorized or needed: each fix brings the implementation to rules the spec already states (AR-12).

| # | Category | Decision | Resolution | Status |
|---|---|---|---|---|
| AR-01 | Scope (reserved) | Which issues does the batch fix? | #284, #288, #287, and a diagnostic stopgap for #283. Out: #286, #285, #236's milestone, the lowering fix for #283, #289, #290, and generic #269. **Authority:** owner, 2026-12-11 ("using codeops, do the follow-up batch"), referring to the proposed batch (#284, #288, #287, #283 stopgap; #286 and #285 to wait). | ✅ Resolved |
| AR-02 | Technical (diagnostic rule) | #283: which raw stores does the stopgap reject? | Reject every store whose target path crosses a raw pointer into a view-like element when the **final lowered** stored value is backed by a compiler-generated owner that will not outlive the target. The crossing is explicit (`*p = v`, `(*p)[i] = v`) or implied (`p[i] = v`, `q.names[0] = v`, `h.ptr[0] = v`), and the check applies on all three store paths: the explicit-dereference branch, `emit_indexed_store`, and `emit_assigned`. A target rooted at a **frame-local** binding rejects every generated owner except a body-scope (kept) owner. Any other root rejects every generated owner: a global, a parameter (lifted captures are parameters, `lower.rs:2099`), a call result (`*pick(p)`), or another pointer expression. A store the existing escape check already rejects (a `borrow` caller slot, `expr.rs:2382-2392`; a global indexed or member store, `E10033`) is not judged again. Report `E10030` at the value. The kept mark is set on the `Binding` in `move_binding_to_body_scope`, with no change to lowering output. Delegated — see D-02. | ✅ Resolved (revised by PF-001, PF-002, PF-012, PF-013, PF-022, PF-026, PF-027, PF-028) |
| AR-03 | Technical (diagnostic text) | #283: message and help | `E10030` with the existing rendering for a generated owner: `borrow of a compiler-generated owner does not live long enough` (`owner_subject`, `liveness.rs:613-619`; registry template `borrow of '{name}' does not live long enough`, which already renders generated owners unquoted at `expr.rs:3998-4004`). Keep the registry help `finish the use before the owner's scope ends`. Documented workaround: keep the value in a named `String` that outlives every read of the stored view. Delegated — see D-03. | ✅ Resolved (revised by PF-012) |
| AR-04 | Technical (check rule) | #284: which writes through a raw pointer stop counting as writes to a read-only parameter? | The first-hop rule: a write whose binding's own type is `raw` and whose projection path is non-empty writes the pointee. It skips the `E10024` read-only-parameter report and nothing else. `is_readonly_param` covers plain and `const` parameter modes (`place.rs:334-337`), so both get the lift. Copy-captured lambda bindings are rejected earlier in sema (`E10402`, spec 06 L-4; `sema/mod.rs:1898-1915`) and stay rejected. Whole-binding writes (`p = q`) keep `E10024`. View-element stores the lift newly reaches are judged by AR-02's parameter rule. The global rule `writes_through_raw_global` (`expr.rs:4950`) also lifts `const`; local `const` raw bindings stay stricter by AR-05. Delegated — see D-04. | ✅ Resolved (revised by PF-002, PF-011, PF-017) |
| AR-05 | Scope boundary (reserved) | Should #284's rule also lift `E10023` (`const` raw local) and the raw field of a read-only struct parameter (`h.ptr.f`)? | No; they are outside #284's stated case. They stay rejected, with the accepted explicit spelling `(*q).f` / `(*h.ptr).f`. Tracked as #290 and documented. **Authority:** AR-01's strict scope; the challenger's recommendation to fold `E10023` in is recorded in D-04 and not adopted. | ✅ Resolved; residual #290 |
| AR-06 | Technical (check rule) | #288: how does an `unsafe` prefix apply to a bare dereference store target? | The prefix covers the target's dereference whether or not the target has projections: `unsafe *p = v`, `unsafe *p += v`, `(unsafe *p) = v`. Update spellings need no change: `unsafe (*p)++` is already accepted, and `unsafe *p++` parses as `*(p++)` (`spec/grammar.ebnf.md:357-378`) and stays `E10222`. The right-hand side stays outside the prefix (spec 04 §7), so `unsafe *p = *q` still reports `E10600` at `*q`. Delegated — see D-06. | ✅ Resolved (revised by PF-004) |
| AR-07 | Technical (runtime) | #287: how does the host runtime keep stdout output before a fault? | `cl_trap` and `cl_panic` in `compiler/runtime/shim_host.c` call `fflush(stdout)` before writing their stderr line. The Amiga shim already flushes stdout (`shim_hosted_amiga.c:1248,1279`), and the freestanding shim writes unbuffered (`shim_freestanding.c:249,268`), so only the host shim changes. Delegated — see D-07. | ✅ Resolved |
| AR-08 | Testing strategy | Spec tests and evidence | One new suite, `compiler/tests/candidate_followups_spec_test.rs`, that references `RDC_ASAN`/`RDC_UBSAN` so the sanitizer runners include it. It is red on the plan baseline before each fix, and green with the fix. Also strict C on every applicable profile, the base/head emission comparison (ST-07), and independent reviews per the AGENTS.md dispatch rules in waves of at most two. Delegated (testing strategy). | ✅ Resolved |
| AR-09 | Verification commands | Task and gate commands | Task verify: `make -C docker exec CMD="cargo test --test candidate_read_checks_spec_test --test candidate_diagnostics_spec_test -- --test-threads=1"` (92 tests observed on the baseline; see 99). Gate: `make gate BASE=<phase baseline tree>`, with the close-out gate from the plan baseline. Detected from AGENTS.md; the owner's standing rule uses `make gate`, not `make verify`, unless the selector chooses it. | ✅ Resolved |
| AR-10 | Release placement (reserved) | Where do the fixes land, and who closes the issues? | They land on `develop` under `CHANGELOG.md` [Unreleased]; `release-1.5.0` owns publication. Issue closes and project-card changes need the owner's ruling at close-out, as in the previous plan's AR-09. **Authority:** owner's standing release and tracker rules (AGENTS.md; candidate close-out AR-09). | ✅ Resolved |
| AR-11 | Architecture (file size) | `own/expr.rs` (5,899 lines) and `own/place.rs` (5,143) exceed the size signal; `runtime/shim_host.c` is 740 | Defer splitting the two `own/` files to G1 (#147 crate split). The owner's release ladder forbids `own/` restructuring before B1+G0 is green, so no split happens here. `shim_host.c` is recorded keep-whole: it is one runtime unit embedded whole into emitted C (`compiler/src/profile.rs:10`). | ✅ Resolved |
| AR-12 | Pre-gate compliance | Do the fixes stay inside the B1/G0 rules? | Yes. #283 adds a diagnostic and changes no lowering. #284 and #288 correct false rejections through existing emitter paths: `q->f = 4` for the raw local, and the block form for the prefix. #287 is a runtime-shim fix. The release index's gate table allows runtime shims (`v1.5.0-release/00-index.md:43`), and its B1 exit row (`:113`) refers to compiler-generated C; the B1 shim fixes already in v1.5.0 (#105, #107) set the precedent. Programs already accepted keep their C, except that host units carry the changed `cl_trap`/`cl_panic` shim text. No `codegen/` or `ir/` change. Delegated — see D-12. | ✅ Resolved (revised by PF-007, PF-016) |
| AR-13 | Scope boundary | What does the stopgap leave unchecked? | Two things. (1) A body-scope (kept) owner stored through a **frame-local** raw pointer that names storage outside the frame, such as a pointer copied from a parameter or global, then `q[0] = view(stringOf(..))`. Kept owners come from all four `move_binding_to_body_scope` callers (`lower.rs:5162`, `:5701`, `:7394`, `:7428`). (2) Named-owner stores (`*p = s`), which fall under the `unsafe` contract (spec 03 §8). The checker cannot see where a frame-local raw pointer points, and rejecting kept owners at frame-local roots would reject the `keep-owner-raw-store` oracle. This stays part of #283, which remains open for the G2 lowering fix, and is documented on both limitations pages with the named-`String` workaround. Delegated — see D-13. | ✅ Resolved; residual in #283 (revised by PF-001, PF-022, PF-026, PF-028) |
| AR-14 | Behavior (compatibility) | The stopgap rejects `unsafe { *pv = stringOf("t"); println(v); }`, which runs clean today, and, after R3, the body-level `unsafe *pv = stringOf("t")` (`E10600` today) | Reject them. A raw pointer names storage whose lifetime the checker cannot see, as an out-slot does. The out-slot rule already rejects a statement temporary's view there (`E10030 … statement temporary`, `expr.rs:3998-4004`), and spec 03 §5 (D5) drops temporaries at the statement end. ST-01 and ST-01b pin them. `CHANGELOG.md` gives the block-local form a **Breaking** note; the body-level form never built. Delegated — see D-14. | ✅ Resolved (revised by PF-022, PF-024) |
| AR-15 | Process | Plan baseline, shared-host controls, and evidence records | The plan baseline is the worktree snapshot taken at execution start (after the preflight commit); phase 1 uses it. Probes and gates run with `timeout`, `nice`, `ulimit -f 1048576`, with scratch under `$CODEOPS_TMPDIR` or `build/tmp`, at most two reviewers at a time, and no worktree writes during a gate. Delegated (process within the owner's standing rules). | ✅ Resolved (PF-014) |
| AR-16 | Technical (runtime) | Phase 1 review RV-001: a kept owner made in a loop iteration or a `defer` block does not live until return; fix or document? | Fix: `move_binding_to_body_scope` sets `kept_owner` only outside every loop scope (`Scope::in_loop`), outside a `defer` body, and outside a `defer` exit-edge replay (`active_defer_checks`); no lowering change. Conservatively rejects a constant-pointer loop store that ran clean (changelog **Breaking**). Three ST-01 rows pin it. Delegated — see D-16. | ✅ Resolved (runtime) |
| AR-17 | Technical (runtime) | Close-out RV-001 / SR-001: R2 and R3 newly accept struct stores that carry a generated owner's view (`p[0] = Holder { names: [view(stringOf(..)), "u"] }`) because R1 checked only view-like targets; fix or document? | Fix: both R1 call sites gate on `can_hold_view` and walk struct and array literals by declared field and element type; at a view position an owning call result with no owner counts as an unreleased backing. Owning fields and non-literal struct values are not judged. No lowering change. Delegated — see D-17. | ✅ Resolved (runtime) |
| AR-18 | Technical (runtime) | Close-out RV-003: R2 newly accepts non-literal values that hold a generated owner's view through a raw parameter (a named local, a call result, a conditional of literals); fix or document? | Fix the conditional (walk both arms). Document a named local and a call result as part of the #283 residual: tracing their backing needs the G2 lowering work, and their explicit `*p = …` twins were already accepted use-after-frees on the base. Delegated — see D-18. | ✅ Resolved (runtime) |
| AR-19 | Technical (runtime) | Close-out memory audit F1–F3: a conditional view inside a literal (`p.names = [flag ? n : view(stringOf(..)), "u"]`), a member of an owning call in a literal (`[mkH().name, "u"]`), and a conditional of owning struct literals with a view field, through a raw parameter | Fix F1 and F2: at a view position, also count a call argument filled into a named generated owner and treat a member of an owning call result as an unreleased backing (all call arguments walked). Document F3 under #283: the owning arm is moved in through a generated owner of struct type whose views only a backing trace can tell from the safe static-field form; its explicit `*p = …` twin was already an accepted use-after-free on the base. Delegated — see D-19. | ✅ Resolved (runtime) |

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
Objective: reject every raw store whose stored view's compiler-generated backing is released before the function returns (AR-13 bounds the reach; AR-14 records the conservative edge).
Decision: judge the final lowered stored value on every store path whose target crosses a raw pointer: the explicit-dereference branch, `emit_indexed_store` (called at `expr.rs:2518`, view arm `:5484-5492`) and `emit_assigned` (`:2527-2528`, for constant indexes and members). A frame-local root rejects generated owners that `move_binding_to_body_scope` (callers at `lower.rs:5162`, `:5701`, `:7394`, `:7428`) did not mark kept. Every other root (global, parameter or capture, call result, other pointer expression) rejects every generated owner. Stores the existing caller-slot or global escape check already rejects are skipped. Report `E10030` at the value. The kept mark lives on the `Binding`, so lambda lowering's save and restore of `bindings` (`lower.rs:2005`) keeps it consistent; the early return at `:7517` is split so the mark is set after the `defer` check and before the body-scope early return.
Evidence: probes on `c13e9b7b`, confirmed by the blind challenger. `*pv = stringOf(..)`, `flag ? s : stringOf(..)`, `flag ? v : view(stringOf(..))`, `view(flag ? s : stringOf(..))`, `mkH().name`, array literals of `stringOf` and `(*pa)[0] = stringOf(..)` are each a heap-use-after-free. `*pv = view(stringOf(..))` (the spec oracle `keep-owner-raw-store`), `*pv = s`, string literals and view-of-view arrays run clean. `*pv = $"t{n}"` is no use-after-free but leaks (#289). The scoped owner comes from `materialize_scoped_owner` (`lower.rs:7478-7502`); kept owners move to the body scope (`lower.rs:7513`).
Rejected alternatives: (A) a source-type rule misses the `str`-typed use-after-free shapes and rejects the safe template. (B) source provenance never yields `Provenance::Temp` (`place.rs:1069-1165`), so it cannot fire. (C) the escaping-view-store rule rejects named locals and the keep-owner oracle. A scope-only test (`scope != body`) misses statement-scoped owners declared at body level and every parameter target (preflight iteration 2).
Strongest counterargument: the rule depends on where lowering places owners, so the accepted set can shift if lowering changes.
Confidence: Med — the ST-01/ST-02 matrix pins the accepted set; a failing keep-owner control or a missed shape reopens it.
Hardening: blind challenger verdict "D" (2026-12-11).
Policy version: 1
Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: any ST-01 shape accepted, any ST-02 control rejected, or a lowering change to `materialize_scoped_owner` or `move_binding_to_body_scope`.
Preflight: PF-001, PF-002 and PF-022 extended the rule to every raw-crossing path and to body-level and parameter roots; R1 lands no later than R2 and R3.

**D-03 (AR-03)**
Authority: AI — delegated by --auto-design
Eligibility: diagnostic wording within the registry template (spec 14 §1).
Decision: `borrow of a compiler-generated owner does not live long enough`, with the registry help.
Evidence: the out-slot rule already reports `borrow of a statement temporary does not live long enough` for the named twin (`expr.rs:3998-4003`), and `owner_subject` renders generated owners (`liveness.rs:613`).
Rejected alternatives: a new code (needs a frozen-spec change); `E10033` (its registry meaning is a field or global escape).
Strongest counterargument: the user did not write an owner, so "compiler-generated owner" is abstract; the documented workaround names the fix.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: an owner ruling on diagnostic wording.

**D-04 (AR-04)**
Authority: AI — delegated by --auto-design
Eligibility: ownership-check mechanism for an owner-approved false-rejection fix.
Decision: a first-hop raw binding with non-empty projections skips the `E10024` report in `write_place` (`compiler/src/own/place.rs:183`), for plain and `const`-mode parameters. Copy captures stay `E10402` in sema.
Evidence: the local raw copy `q.f = 4` is accepted and emits `q->f = 4`; a `borrow` raw parameter is accepted. `p.f = 4`, `p.f += 4`, `p.f++`, `p[1] = 4` and `unsafe p.f = 4` all report `E10024` today; the whole-binding write `p = p` must stay rejected. Globals use a first-hop rule that also lifts `const` (`expr.rs:4944-4957`). The lift also newly accepts `p[0] = stringOf(..)` with `p: raw str`, a use-after-free that R1's indexed-path coverage rejects in the same change (PF-002).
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
Evidence: `unsafe *p = 6` and `unsafe *p += 1` report `E10600` today; `unsafe { *p = 6; }` is accepted; `unsafe (*s).f = 6`, `unsafe p[0] = 6` and `unsafe (*p)++` are accepted.
Rejected alternatives: keep the limitation and document it, which contradicts the spec rule.
Strongest counterargument: the comment at `:1971-1972` names the bare-target limit as deliberate, but no ruling or test records it; the spec rule wins.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: an accepted ST-05 store whose run result differs from its block twin. A C difference other than `#line` directives is recorded as ST-07 evidence.

**D-07 (AR-07)**
Authority: AI — delegated by --auto-design
Eligibility: runtime mechanism for an owner-approved fix.
Decision: `fflush(stdout)` at the start of the host `cl_trap` and `cl_panic`, before the stderr line.
Evidence: piped stdout loses `before` before `panic: b` (exit 134). The Amiga shim flushes stdout before exiting; freestanding writes unbuffered. Host oracles that expect printed text before a fault rely on a test-only `probe_flush()` (`evaluation_order_and_temporaries_spec_test.rs:919`, `front_end_limits_spec_test.rs:1247`). No oracle expects lost output; fuzz fault seeds compare only the fault line (`tools/fuzz/fuzz.py:702-711`).
Rejected alternatives: unbuffered stdout at startup (changes every host program's I/O cost); flushing after stderr (the stdout text could then follow the fault line in a merged stream).
Strongest counterargument: a program that redirects stdout to a slow pipe now blocks briefly before reporting the fault; that is the normal `exit()` behavior.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: a host oracle that pins empty stdout after printed output.

**D-08 (AR-08)**
Authority: AI — delegated by --auto-design
Eligibility: testing strategy.
Decision: one new spec suite, red on the plan baseline per phase, strict C, sanitizer runner hooks, the ST-07 base/head comparison, and reviews per the AGENTS.md dispatch.
Evidence: the same structure verified the candidate close-out (its `07-testing-strategy.md`).
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: a spec test that cannot fail on the baseline for its stated reason.

**D-12 (AR-12)**
Authority: AI — delegated by --auto-design
Eligibility: implementation sequencing within the owner's release ladder.
Decision: diagnostic-only and check-only `own/` changes plus the host shim fix; no `codegen/`, `ir/` or lowering change.
Evidence: release index gate table and B1 row (`v1.5.0-release/00-index.md:43`, `:113`); the shim precedent of #105 and #107.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: any lowering or emitter edit becoming necessary.

**D-13 (AR-13)**
Authority: AI — delegated by --auto-design
Eligibility: diagnostic reach of an owner-approved stopgap; no product-behavior expansion.
Decision: reject every generated owner at non-frame-local roots, and non-kept owners at frame-local roots. Leave the kept owner stored through a frame-local raw pointer that names outside storage, and named-owner stores, to #283's G2 fix and the `unsafe` contract, and document them.
Evidence: preflight probes e1–e3 (a helper `*pv = view(stringOf(..))` is a use-after-free; the same store in `main` runs clean); the oracle `keep-owner-raw-store` (`evaluation_order_and_temporaries_spec_test.rs:3012`) needs body-scope owners accepted.
Rejected alternatives: rejecting every generated owner breaks the oracle; whole-program pointer tracking is a new analysis (complexity gate).
Strongest counterargument: a helper store of a generated owner's view is invisible to the user and still dangles.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: the G2 lowering fix lands, or an owner ruling widens the stopgap.

**D-14 (AR-14)**
Authority: AI — delegated by --auto-design
Eligibility: applying an existing spec rule (spec 03 §5, D5/OW-13) in a diagnostic; not a compatibility policy choice.
Decision: reject the block-local and body-level statement-temporary stores and give them a **Breaking** changelog note; the grounding is the out-slot analogy plus D5.
Evidence: spec 03:208 and :341; the out-slot twin reports `E10030` (`expr.rs:3998-4004`). A named local destination (`v = stringOf(..); println(v)`) is accepted, because the compiler adopts its backing for the local's whole scope; raw storage has no such scope.
Rejected alternatives: accept block-local uses, which would need a check that the raw target is not read after the block — impossible for raw storage.
Strongest counterargument: the program runs clean today.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: an owner ruling that the implementation's block-end lifetime is the language rule.

**D-16 (AR-16)**
Authority: AI — delegated by --auto-design
Eligibility: technical correction of the approved stopgap; closes accepted use-after-free shapes inside the owner-approved scope; no lowering change.
Objective: make `kept_owner` mean what the check assumes, an owner the function keeps until it returns.
Decision: no kept mark inside a loop scope, a `defer` body, or a `defer` exit-edge replay.
Evidence: on `5ce3a3e0`, `(*pa)[i] = view(stringOf("x"))` in a `while` and `defer { unsafe { *pv = view(stringOf("x")); } }` are accepted heap-use-after-frees (ASan); after the fix both report one `E10030`. The suite is 45/45.
Rejected alternatives: widen the #283 residual — leaves accepted use-after-frees in the function's own storage, which the stopgap is meant to close.
Strongest counterargument: a constant pointer stored on every pass (`while … { *pv = view(stringOf("x")); }`) ran clean and is now rejected.
Confidence: High.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: an accepted loop or `defer` use-after-free, or an owner ruling that loop stores through a constant pointer must stay accepted.

**D-17 (AR-17)**
Authority: AI — delegated by --auto-design
Eligibility: technical correction inside the approved stopgap; closes use-after-free and leak shapes the R2/R3 spellings newly accept; no lowering change.
Objective: R1 judges every store that can carry a view, as D-04 assumes.
Decision: gate on `can_hold_view`; walk struct and array literals by declared types; treat an owning call result at a view position as an unreleased backing.
Evidence: on `8b963988`, `p[0] = Holder{…}`, `unsafe *p = Holder{…}`, `p.h = Holder{…}`, `p.hs[0] = Holder{…}` (use-after-free) and `p[0] = Holder { names: [stringOf("t"), "u"] }` (leak) are accepted through a raw parameter; after the fix each reports one `E10030`, while the same store through a frame-local pointer with a kept owner still runs (`t`). Suite 53/53.
Rejected alternatives: narrowing the #283 claim leaves newly accepted unsafe programs; widening `lowered_owner_bindings` would also change `adopt_view_backings`, a lowering change.
Strongest counterargument: the walk relies on declared field types, so a struct value that is not a literal (a call result holding views) is still not judged.
Confidence: Med-High — corrected by AR-18: R2 also newly reaches non-literal values (a named local, a call result) through a raw parameter; their explicit `*p = …` twins were already accepted on the base.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: an accepted struct or array store through a non-frame-local root whose view dangles.

**D-18 (AR-18)**
Authority: AI — delegated by --auto-design
Eligibility: technical correction and residual scope inside the approved stopgap; the owner already approved #283's G2 fix as the real remedy.
Objective: close what the lowered value shows; document what needs backing traces.
Decision: walk conditional arms; document named locals and call results under #283.
Evidence: on `3bbc4b90`, `p[0] = flag() ? Holder{view…} : Holder{…}` is an accepted use-after-free and now reports one `E10030`; `p[0] = w` with a named view local and `p[0] = mk(view(stringOf("t")))` stay accepted use-after-frees, as `*p = w` and `*p = mk(…)` already were on `de87c869`. Suite 55/55.
Rejected alternatives: keep `E10024` for every view-carrying R2 store — rejects safe stores of named and static views and changes the approved R2 scope; trace named locals — a backing-provenance change beyond a check.
Strongest counterargument: R2 adds new spellings of an accepted use-after-free.
Confidence: Med — the residual is documented on both pages and on #283.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: an owner ruling that R2 must not add any spelling of the residual.

**D-19 (AR-19)**
Authority: AI — delegated by --auto-design
Eligibility: technical correction and residual scope inside the approved stopgap.
Objective: close what the lowered value shows at a view position.
Decision: `collect_nested_view_backings` adds named-owner materializations and members of owning call results; F3 is documented.
Evidence: on `f5f8c0d7` F1 is an accepted use-after-free and F2 a leak; both now report one `E10030`. Controls stay accepted and clean: a static conditional in a literal, the keep-owner oracle shape, `mk(a)` with a named argument, `mk("lit")`. Suite 57/57; 9 oracle suites green.
Rejected alternatives: keep `E10024` for every view-carrying R2 store (changes approved rows and rejects safe stores); reject every generated owner moved into a view-carrying struct (rejects the static owning conditional that runs clean).
Strongest counterargument: R2 still adds spellings of the documented residual.
Confidence: Med.
Policy version: 1 · Root invocation ID: followups-2026-12-11-c13e9b7b
Reopen triggers: an accepted raw-parameter store whose lowered value shows a released backing at a view position.
