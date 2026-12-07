# Ambiguity Register: Per-Instance Check Completion

> **Status**: ✅ GATE PASSED — 25 resolved (AR-28 added during execution), 3 explicitly deferred
> **Last Updated**: 2026-12-05 01:22

| # | Category | Ambiguity / Gap | Options Presented | User Decision | Status |
|---|----------|-----------------|-------------------|---------------|--------|
| AR-1 | Scope | Which issues are in G0? | Seven issues / add #137, #223 / larger batch | User accepted the 1.5.0 content on 2026-12-04: #199, #203, #212, #213, #216, #217, #220. | ✅ Resolved |
| AR-2 | Scope | Which work belongs before #147? | Keep diagnostics and path checking in G0; defer accepted-path work that needs lowering, move/drop, or IR-contract changes / broaden the pre-gate exception | User accepted the recommendation to keep diagnostic and path work in G0 and defer accepted-path work that needs those changes. The individual dispositions are AR-25–AR-27. | ✅ Resolved |
| AR-3 | Behavioral | Which diagnostic codes and messages do the new checks use? | New codes / reuse concrete codes | Reuse the concrete codes and messages: E10200, E10212, E10218, E10222, E10600; no spec change. | ✅ Resolved |
| AR-4 | Behavioral | Which operators does #212 cover? | Comparisons only / comparisons and unary / every operator | `==`, `!=`, `<`, `<=`, `>`, `>=`, unary `-`, and unary `~`; `!` stays a condition rule (E10218). | ✅ Resolved |
| AR-5 | Technical | How are per-instance operators recorded? | Extend each existing record / one new record | Extend `OpaqueComparison` with its operator and add `OpaqueUnary`; reuse `OpaqueOperand`. | ✅ Resolved |
| AR-6 | Technical | Which numeric rule does #213 apply per instance? | Ad-hoc sign check / reuse the concrete rules | Reuse `unify_numeric` and the concrete `arithmetic`/`integer_result` rules for `+ - * / % & | ^`; shifts keep the integer-only rule. | ✅ Resolved |
| AR-7 | Technical | How is a condition on an opaque value recorded? | Reuse `OpaqueConversion` / new `OpaqueCondition` | Add `OpaqueCondition { function, ty, member, span }` and record it where `require_bool` sees an opaque operand. | ✅ Resolved |
| AR-8 | Technical | How does a local that holds an opaque member carry its origin? | Reuse the initializer's projection identity / reuse the mutable raw-cast value origin | Bind diagnostic type provenance to the initializer and cover qualified and postfix reads. Keep the mutable raw-cast origin separate (PF-001). | ✅ Resolved |
| AR-9 | Technical | How are `unsafe` and index steps in a projection recorded? | Flatten to a dotted path / record lexical unsafe context at each dereference and resolve index elements | Concrete parity requires lexical scope: `(unsafe c.v).v` reports `E10600`, `unsafe c.v.v` builds and runs, and the wrapped missing-member case reports `E10212`. This corrects the earlier proposed step that granted `unsafe` to the following access. | ✅ Resolved |
| AR-10 | Technical | What can G0 check for #203 dot calls? | Check missing/non-callable members in G0 and defer valid-call resolution / also resolve and emit valid calls in G0 | Use substituted-receiver and caller-module lookup to prove absence; honor field precedence and abstain if unresolved (PF-004). Valid dispatch is deferred by AR-26. | ✅ Resolved |
| AR-11 | Technical | What can G0 check for #217? | Diagnose the float/integer mismatch and retain the accepted-path limitation / also propagate the result type in G0 | Keep the sole existing `E10202` when the literal fails its default fit; report the new `E10200` only if it fits (PF-003). Accepted-path result typing is deferred by AR-27. | ✅ Resolved |
| AR-12 | Technical | How is the duplicate E10200 in #220 suppressed? | Reorder the audits / pass the rejected set | Run arithmetic first. Record the sibling span in both literal routes, and suppress only the dependent equality `E10200` when the rejected sibling has no concrete result type. Preserve fit errors and conversions independent of that rejection (PF-006). | ✅ Resolved |
| AR-13 | Behavioral | How many reports does one site produce? | One per instance / one per site | One per site, at the first offending instance, matching the existing audits. | ✅ Resolved |
| AR-14 | Technical | What emission changes remain in the G0 plan? | No direct codegen changes / keep a separately proven narrow exception | Restore the diagnostic and path-checking boundary. No direct C emission changes. A corrected false rejection may reach the existing emitter. | ✅ Resolved |
| AR-15 | Behavioral | Does the plan change the specification? | No / add rules | No. The concrete checker is the oracle; no `spec/` change. | ✅ Resolved |
| AR-16 | Technical | Where do the tests live and how are they structured? | Existing suite / new suite | New `compiler/tests/per_instance_check_completion_spec_test.rs`, one group per issue, plus a bounded impl suite for the resolvers. | ✅ Resolved |
| AR-17 | Technical | Which commands and checkpoints verify the work? | Isolated expected-red checkpoint plus full verification / activate deliberately failing tests before the normal task gate | Author and verify red in a scratch directory with the phase-start `clc`; normal task gates run on the primary tree. Install the same tests at the start of implementation and verify green before internal tests. Keep full `make verify` and final `make asan` (PF-002). | ✅ Resolved |
| AR-18 | Non-functional | Does the audit add compile-time risk? | Ignore / bound and dedup | Keep the existing first-offending-instance scan; add a per-site reported set; no new dependency. | ✅ Resolved |
| AR-19 | Technical | What docs change? | None / update known limitations | Update `docs/known-limitations.md` and `site/guide/known-limitations.md` for the fixed rows; no new limitation is expected. | ✅ Resolved |
| AR-20 | Process | What commit mode applies? | Ask per verified task / explicit execution flag | The previous `--auto-commit` applied to plan creation. Execution uses the mode supplied to `exec-plan`; no automatic push is authorized by this revision. | ✅ Resolved |
| AR-21 | Naming | What are the plan and test names? | Free choice / given name | Plan folder `per-instance-check-completion`; test files use the same stem. | ✅ Resolved |
| AR-22 | Integration | How does this plan link to the roadmap? | New top-level row / under T-09 | Link under `T-09` (v1.5.0, G0) and update the release roadmap's G0 entry. | ✅ Resolved |
| AR-23 | Risk | Where are gate-dependent accepted paths tracked? | Record explicit follow-ups against #147 / leave them in G0 | Keep the original three issues open, narrow their limitations only after G0 verification, and track the remaining work in the release roadmap. | ✅ Resolved |
| AR-24 | Scope | What is explicitly excluded? | Everything not listed / a named list | #198, #202, #137, #148, #149, #221, #223, #75, #158, and every other open issue. | ✅ Resolved |
| AR-25 | Scope | #199: is valid through-local code generation a G0 requirement? | Defer valid-local typing / add it to G0 | ⏸ Deferred — type and emit valid opaque-member locals; the C build can still fail, and a float member is silently truncated (found in Phase 4 review; #199 commented) · owner: repository owner · revisit: after #147 G4. | ⏸ Deferred |
| AR-26 | Scope | #203: is valid opaque dot-call dispatch a G0 requirement? | Defer valid dispatch / add instance discovery and call emission to G0 | ⏸ Deferred — discover and emit the valid generic dot call; C can still name an undeclared callee · owner: repository owner · revisit: after #147 G4. | ⏸ Deferred |
| AR-27 | Scope | #217: is accepted arithmetic result typing a G0 requirement? | Defer accepted-path result typing / add result type propagation to G0 | ⏸ Deferred — type and emit accepted member/literal arithmetic; valid `u32` cases may still fail C or destination conversion · owner: repository owner · revisit: after #147 G4. | ⏸ Deferred |
| AR-28 | Process (runtime) | Which gate closes each phase? | Full `make verify` per phase / smallest gate that covers the change | Owner directive 2026-12-06: do not run the 50-minute `make verify` unless strictly needed. Each of Phases 1–6 closes with `make gate BASE=<phase baseline tree>`, which selects the legs from the changed paths (front-end diagnostics: `make check` + `make ubsan`; a change that reaches codegen or the runtime adds `asan`, `corpus-amiga`, and `differential`). The full `make verify` and `make asan` run once in Phase 7. Supersedes the per-phase `make verify` in AR-17. | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters · 12/12 categories · 15 candidates · 0 residual limits · Effort: high→high · Independence: uniform-effort
> **Freshness**: Initial coverage below was rechecked on 2026-12-05 against the seven issue bodies, concrete-twin compiler and strict-C probes, and the confirmed split. AR-25–AR-27 name the three limits outside G0.

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| C1 Product and scope | The seven accepted issues; G0 boundary; release context | All seven issue bodies and their affected files; the 1.5.0 release roadmap | No user interview beyond the accepted 1.5.0 content | AR-1, AR-2, AR-23, AR-24 | The scope is exactly the accepted G0 set; no optional additions | high |
| C2 Behavior and edges | Concrete operator rules, condition positions, first-offending-instance, diagnostic suppression | `sema/ops.rs`, `sema/mod.rs`, `sema/stmt.rs`, `own/instance_check.rs`, `spec/04`, `spec/14` | No runtime or codegen execution probe yet | AR-3, AR-4, AR-6, AR-7, AR-12, AR-13, AR-15 | The concrete checker is the oracle; the audit mirrors it | high |
| C3 Technical and data | Records, projection steps, through-local origins, generic dot calls, arithmetic emission | The existing `Opaque*` records, `resolve_projection_path`, `RawCastOperand`, `codegen/expr.rs::binary`, `sema/call.rs::check_generic_dot_call` | No new IR pass or spec change | AR-5, AR-8, AR-9, AR-10, AR-11, AR-14 | Reuse the recorded-instance audit and bounded shapes | high |
| C4 Risk and stakeholders | Rework versus G4, false positives, compile time, test strength | The 1.5.0 gate rule; the G4 typed-printer scope; the existing test harness | No benchmark or FS-UAE run needed: no runtime, ABI, or Amiga surface | AR-16, AR-17, AR-18, AR-19, AR-20, AR-21, AR-22 | Two emission paths are the only gate exception | high |

**Source note:** merged `CV-*` identifiers are not used; the 15 candidates map to AR-1..AR-24. The hunt ran inline (the `preflight-auditor` subagent is not available in this session); independence is `uniform-effort`.

## Resolution Notes

The notes below record the initial planning decisions. For reopened or superseded decisions,
the register table above controls.

The owner replied “i confirm the split” to the named G0/post-G4 dispositions. The revised
roadmaps remove the old emission exceptions; the compiler and frozen specification are unchanged.

### P1 — Scope, authority, and process

**AR-1:** The user accepted the 1.5.0 content on 2026-12-04, with G0 defined as #212, #213, #216, #217, #199, #203, and #220. This is the scope baseline.
**AR-2:** The 1.5.0 release roadmap initially described G0 as diagnostic-only. The accepted issues #203 and #217 include a generic dot-call emission and a member-read arithmetic emission. The plan treats those two paths as the only emission exception. It changes no drop, move, lowering, or IR-contract decision. Authority: AI — delegated by `--auto-design` for the mechanism; the scope itself is the user's accepted issue list.
**AR-24:** Excluded by the accepted G0 set: #198 (G4), #202 (G2), #137, #148, #149, #221, #223, #75, #158, and every other open issue.

```text
Authority: AI — delegated by --auto-design
Eligibility: scope mechanism and technical boundary; the seven-issue scope is user-owned and unchanged
Objective: close the seven accepted per-instance defects without expanding G0 or the IR contract
Decision: keep #203/#217 with two targeted emission paths; exclude every other issue
Evidence: issue bodies; plans/v1.5.0-release/00-index.md; plans/00-roadmap.md
Rejected alternatives: diagnostic-only G0 (fails #203/#217); move both to G4 (drops accepted user-visible fixes)
Strongest counterargument: the two emission paths may be rewritten in G4
Confidence: High — the fixes are localized and the user explicitly included them
Hardening: inline review by the author; no independent challenger was required for a bounded, reversible fix
Policy version: 1
Root invocation ID: mp-per-instance-20261204-2136
Reopen triggers: a preflight finding that the emission exception changes a drop/lowering contract, or a G4 plan that absorbs the paths earlier
```

### P2 — Operation records and concrete rules

**AR-3:** Reuse E10200 for conversions and bool/integer pairings, E10212 for unknown members, E10218 for non-bool conditions, E10222 for unsupported operators, and E10600 for a raw step outside `unsafe`. The messages are the existing concrete messages; no new code.
**AR-4:** #212 covers `Eq`, `Ne`, `Lt`, `Le`, `Gt`, `Ge`, `Neg`, and `BitNot`. `Not` remains the E10218 condition rule. The concrete `binary_result` and `check_unary` are the oracle.
**AR-5:** Add `op: BinaryOp` to `OpaqueComparison`; add `OpaqueUnary { function, op, operand, span }` for `-`/`~`; reuse `OpaqueOperand` for member reads.
**AR-6:** #213 uses `unify_numeric` for `+ - * /` and the concrete `integer_result` rule for `% & | ^`; shifts keep the concrete `require_integer` rule. The report lands where the concrete rule lands (left operand first).
**AR-7:** Add `OpaqueCondition { function, ty, member, span }`. Record at `require_bool`/`check_condition_value` only when the operand type is a parameter or an opaque member read. A conditional condition keeps its existing `OpaqueConditional.condition` record; a logical operand keeps `judged_operand`.
**AR-12:** Run the arithmetic audit before the comparison, unary, condition, and conversion audits; pass the rejected `(instance, span)` set to each. A comparison, unary, or condition whose operand is a rejected arithmetic operation reports nothing more. A literal conversion records its sibling operation's span (`dependent_on`) and is skipped when that sibling was rejected, which is the #220 case.
**AR-13:** Each audit keeps a per-site reported set and breaks at the first offending instance, matching `check_opaque_arithmetic`, `check_opaque_projections`, and the other audits.

```text
Authority: AI — delegated by --auto-design
Eligibility: compiler mechanisms and internal interfaces within the accepted behavior
Objective: mirror the concrete checker per instance with the smallest new records
Decision: extend the existing records; reuse the concrete rules; no new diagnostic codes
Evidence: compiler/src/sema/ops.rs (binary_result, arithmetic, integer_result, rejected_arithmetic_operand); compiler/src/own/instance_check.rs (check_opaque_arithmetic, check_opaque_comparisons, check_deferred_conversions); spec/04-expressions.md; spec/14-diagnostics.md
Rejected alternatives: a new diagnostic code per issue (spec change); a second checker pass (duplicate work); ad-hoc sign checks (diverges from the concrete rule)
Strongest counterargument: extending the existing records increases their optional fields
Confidence: High — every rule already exists in the concrete checker
Hardening: grounded in the concrete functions; no independent challenger required for a direct rule reuse
Policy version: 1
Root invocation ID: mp-per-instance-20261204-2136
Reopen triggers: a concrete rule that cannot be reused without changing the spec, or a per-instance record that misses an operator form
```

### P3 — Paths, origins, and dot calls

**AR-8:** Reuse the bounded `RawCastOperand` shape as an origin for an inferred local whose initializer is an opaque member read. The local's declaration stores the origin; a later member read through the local records an `OpaqueProjection` with that origin. The depth limit is the existing `RAW_CAST_OPERAND_DEPTH_LIMIT`.
**AR-9:** Add `ProjectionStep::{Member(String), Index, Unsafe}`. The existing `path: Vec<String>` remains for the member list used by arithmetic/comparison lookups; the new steps carry the full shape for #203.
**AR-10:** A generic dot call on an opaque member records the resolved callee (the generic function instance) and the receiver path. The instance audit resolves the receiver on the substituted type; the emitter uses the resolved symbol. If the receiver's type has no such function, report the concrete E10212/E10309 at the call.
**AR-11:** For #217, record the operation's per-instance member type and mark the binary value with that type; `codegen/expr.rs::binary` uses the recorded type instead of the declaration-time `i32`. The fallback path for an unknown whole type already exists; this records the concrete type for the member-read case.

```text
Authority: AI — delegated by --auto-design
Eligibility: internal data structures, audit resolution, and targeted emission mechanisms within the accepted behavior
Objective: make the existing projection/origin machinery cover the full path shapes without a second origin system
Decision: extend `OpaqueProjection` with step kinds; reuse `RawCastOperand` as the bounded origin; record the resolved dot-call callee; record the per-instance arithmetic type
Evidence: compiler/src/own/instance_check.rs (resolve_projection_path, resolve_raw_cast_operand, opaque_member_type); compiler/src/sema/expr.rs (check_member, check_let); compiler/src/sema/call.rs (check_generic_dot_call); compiler/src/codegen/expr.rs (binary, resolved_value_ty); compiler/src/codegen/calls.rs
Rejected alternatives: flattening index/unsafe into dotted names (loses the raw gate and the row type); a new origin type (duplicates `RawCastOperand`); rejecting generic dot calls (fails #203's expected behavior)
Strongest counterargument: the path-step extension touches the projection lookups used by three audits
Confidence: Med-High — the existing resolvers already walk member/index/raw steps for raw casts
Hardening: bounded depth; existing first-offending-instance pattern; targeted emission only
Policy version: 1
Root invocation ID: mp-per-instance-20261204-2136
Reopen triggers: a path shape the step enum cannot represent without a new semantic rule
```

### P4 — Test, verification, and documentation

**AR-16:** New `compiler/tests/per_instance_check_completion_spec_test.rs`, modeled on `v141_residuals_spec_test.rs`: bounded `clc` runs, strict C build for accepted programs, run output for accepted programs, error sites for rejected programs. Add `per_instance_check_completion_impl_test.rs` for the internal resolvers and record shapes.
**AR-17:** Task verify: `cargo test --test per_instance_check_completion_spec_test` (run under the Docker SDK). Phase gate: `make check`, `make asan`, `make ubsan`. These match AGENTS.md's commands; the new suite is not in the test map yet, so `make check` runs it through the workspace tests.
**AR-18:** The audit is a linear scan over recorded sites and instances; the per-site reported set is a `BTreeSet`. No new dependency. No benchmark gate is needed: the change does not alter the emitted code of ordinary programs except the two named paths.
**AR-19:** Update the known-limitations rows for #199, #203, #212, #213, #216, #217, and #220 in both `docs/known-limitations.md` and `site/guide/known-limitations.md`. Remove a row only when its reproduction is covered by the new suite. No new limitation is expected; if a residual appears, file an issue and add a row.

```text
Authority: AI — delegated by --auto-design
Eligibility: testing strategy, verification commands, and documentation structure within the accepted behavior
Objective: prove each issue with a red-first specification test and keep the full gate green
Decision: new spec suite plus a bounded impl suite; reuse the existing bounded-process harness; task verify is the new suite, phase gate is check/asan/ubsan
Evidence: compiler/tests/v141_residuals_spec_test.rs; AGENTS.md commands; the issue bodies' expected diagnostics
Rejected alternatives: editing the v1.4.1 suite (mixes releases); a new test framework (unnecessary); no C-build check (misses invalid C)
Strongest counterargument: the new suite duplicates some harness code from the v1.4.1 suite
Confidence: High — the harness is a direct reuse and the repo already accepts multiple spec suites
Hardening: red-first; strict C build; sanitizer legs; once-per-site assertions
Policy version: 1
Root invocation ID: mp-per-instance-20261204-2136
Reopen triggers: the test map selects a narrower gate, or the new suite cannot run under the Docker SDK
```

### P5 — Commit and roadmap integration

**AR-20:** The user requested `--auto-commit` in the objective. The plan-creation change commits and pushes on `develop`; during execution the exec-plan commit mode is `--auto-commit` (commit and push after each verified task). The plan text contains no raw git commands.
**AR-21:** Plan folder `plans/per-instance-check-completion/`; spec and impl test files share the stem.
**AR-22:** The plan has no RD. It links under the existing `T-09` row (v1.5.0, G0) in `plans/00-roadmap.md` and updates the release roadmap's G0 entry with the plan link.
**AR-23:** The two targeted emission paths are recorded as an accepted G4 rework risk in the release roadmap. They are small, localized, and replaced by the typed printer.

```text
Authority: User decision for commit mode; AI — delegated by --auto-design for the plan/roadmap mechanics
Eligibility: process and roadmap mechanics; no product behavior
Objective: make the plan durable and executable under the accepted commit mode
Decision: auto-commit on develop; link under T-09; record the G4 rework risk
Evidence: user objective 2026-12-04; plans/00-roadmap.md T-09; plans/v1.5.0-release/00-index.md
Rejected alternatives: a new top-level PLAN row (no RD); no roadmap link (loses G0 traceability)
Strongest counterargument: auto-commit can publish a plan before preflight
Confidence: High — the user asked for it explicitly; preflight follows before execution
Hardening: none required; the plan is reversible in git history
Policy version: 1
Root invocation ID: mp-per-instance-20261204-2136
Reopen triggers: the user changes the commit mode, or preflight rejects the plan
```
