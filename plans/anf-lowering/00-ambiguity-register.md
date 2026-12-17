# Ambiguity Register: A-normal-form lowering and move authority (G3, RD-03)

> **Gate**: ✅ GATE PASSED — all 14 items resolved (4 inherited from the owner's requirements and AR-04 ruling; 10 technical decisions delegated by the active planning directive)
> **Mode**: auto-design (`ad-20261217-rd03`) · **Policy version**: 1
> **Last Updated**: 2026-12-17 11:03
> **CodeOps Artifact Schema**: 1

| # | Category | Ambiguity / Gap | Resolution | Authority | Status |
|---|---|---|---|---|---|
| AR-01 | Scope | What this plan implements | RD-03 in full plus #337 (move authority); the G3-batch issues are snapshotted and triaged in the plan and findings | Requirements (owner) and planning directive | ✅ Resolved |
| AR-02 | Behavior | Emitted C and program output | AR-05/AR-18: emitted C may change where effects are sequenced; program output, corpus goldens, differential, fuzzer goldens and FS-UAE lines stay unchanged except the listed order defects (#128, #132, #133), each with a test | Requirements (owner) | ✅ Resolved |
| AR-03 | Spec | §2/§11 wording for ANF (requirements AR-04) | Resolved by the owner 2026-12-17: §2 adds the `check` statement (E11210–E11212; abort before the guarded operation, no cleanup ladder) and states temporaries are ordinary places written with `assign`/`move` and released by explicit `drop`; §11 maps one source statement to one source line | Requirements (owner) | ✅ Resolved |
| AR-04 | Technical | ANF IR statement/value shape and sequencing | Add `Statement::Check` with a pure condition and `Statement::CheckCode`; add pure `ValueKind::IsNaN`; sequence every effect into a compiler temporary and statements in source order; lower short-circuit and `?:` effects through explicit blocks and a join temporary; retire nested effect value forms; stable temp ids in source order | AI — delegated by --auto-design | ✅ Resolved |
| AR-05 | Technical | Runtime-check placement and rendering | Checks are lowered in `own/lower/checks.rs` as `Check` statements at the guarded evaluation position (including discarded indexes and loop conditions); condition formulas and code-to-message mapping preserve E11210–E11212; the backend only renders `Check` and loses all guard decisions | AI — delegated by --auto-design | ✅ Resolved |
| AR-06 | Technical | Move-authority representation (#337) | Record per-site move facts (`MovePlan`: source, consumed storage, alias capture, strategy; `DiscardForm`; conditional form) in `BodyPlan` and `InitializerPlan`, computed by the front-end planner from the concrete instance; expose read-only facts through `PlanView`/`RecipeView`; the emitter reads them; verifier gains removal seeds | AI — delegated by --auto-design | ✅ Resolved |
| AR-07 | Technical | Template, closure and intrinsic lowering | Lower templates, closures with captures and intrinsics in the front-end lowering to ordinary statements/values (temporaries, calls, aggregates); remove `Template`/`Closure`/`ClosureCall`/`Intrinsic` lowering and those value forms from the backend contract; no backend heuristic remains | AI — delegated by --auto-design | ✅ Resolved |
| AR-08 | Scope | G3 issue batch disposition | Snapshot the 24 G3-batch issues at baseline; every one is fixed with a test or re-batched with a recorded reason in `05-findings.md`; #337 closes when its acceptance criteria and emission proof pass | AI — delegated by --auto-design | ✅ Resolved |
| AR-09 | Testing | Verification and measurements | Extend the existing order/emission/corpus/differential/fuzzer/FS-UAE suites and add `anf_lowering_spec_test.rs`, `move_authority_spec_test.rs`, and their implementation suites; each phase gates with `make gate BASE=<phase baseline>` and `make emission-diff BASE=<plan baseline>`; close with `make verify`, `make bench-compare`, `make asan`, `make ubsan`. AR-23 spike: m68k GCC +0.08%, vbcc +0.22% total (all programs within 1%); the 1% guard stays | AI — delegated by --auto-design | ✅ Resolved |
| AR-10 | Process | Review dispatch | AGENTS.md compiler dispatch applies: correctness reviewer + emission-integrity auditor, plus memory-safety auditor and semantics-reviewer on lowering/ordering/runtime-check changes; no `amiga-platform-reviewer` because no `std.amiga.*`, hosted-amiga shim or FS-UAE gate changes | Project rules | ✅ Resolved |
| AR-11 | Technical | File-size verdicts for touched legacy files | New ANF/move modules are single-concern and under the 700-line signal. `own/lower/value.rs` keeps its recorded keep-whole verdict. Legacy files over the signal that #336 did not cover are deferred to a post-G3 split follow-up with the owner; G3 edits only named hook sites. `own/sequencing.rs` is rewritten/shrunk by Phase 3 and judged at phase end | AI — delegated by --auto-design | ✅ Resolved |
| AR-12 | Spec tests | Spec-test C fragments (AR-16) | Preserve every spec-test C fragment. No spec-test expectation change is planned; if any phase discovers one, execution stops and records the case for the owner's explicit ruling before editing it | Requirements (owner, AR-16) | ✅ Resolved |
| AR-13 | Compatibility | Facade, boundary and build constraints | Remove every `order`-tagged facade item (`Ownership::hook_wrappers`, `Sema::closures`, `Sema::lambda_spans`, `own::pin_positions`, `own::HookCallback`, `own::HookWrapper`, `own::OperandClass` members) as the backend stops using them; update `backend.rs` and `backend/ALLOWLIST` counts; keep the facade non-IR part shrinking only; no new dependency, build script, crate or unsafe code; Windows cross build and freestanding stay green | Requirements (owner, AR-09/11) | ✅ Resolved |
| AR-14 | Technical | Complexity escalation | No new harness, service, crate or dependency is added; reuse `ir/verify`, the existing plan views, `bench.py`, `emission_diff.py` and the gate. No escalation packet is needed | Project rules | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 7 candidates · 2 residual limits · Effort: high/xhigh→unavailable · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-17; artifacts: RD-03, requirements ambiguity register, `spec/17-codegen.md` §2/§10/§11, `benchmarks/`, `compiler/front/src/{ir,own}`, `compiler/cbackend/src/codegen`, `compiler/tests/`, AR-23 spike documents

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| C1 Product and scope | RD-03 Musts, #337, G3 issue batch, facade tags | RD-03, requirements register, issue titles/reasons, `backend/ALLOWLIST` | Individual issue bodies read only by title/reason | CV-01 batch scope (AR-08), CV-02 facade shrink (AR-13) | Inline review; baseline is `9fcd32eb` | High |
| C2 Behavior and edges | sequencing order, short-circuit/conditional paths, checks, `#line`, output exceptions | spec/04 §3/§4, spec/17 §2/§10/§11, existing order/eval suites | Exhaustive m68k execution beyond benchmark/vamos | CV-03 check placement (AR-05), CV-04 conditional form (AR-04) | Output rule fixed by AR-05/18 | High |
| C3 Technical and data | IR shape, planner facts, emitter reads, verifier seeds | `ir.rs`, `ir/actions*`, `ir/verify`, `own/lower/*`, `codegen/*` | Concrete implementation line edits | CV-05 move facts (AR-06), CV-06 lowering split (AR-07) | AR-04 ruling already applied; #336 split is in place | High |
| C4 Risk and stakeholders | size guard, compiler cost, reviews, verification, legacy files | `.text` baselines, AR-23 spike, gate rules, file sizes | Final G3 post-implementation size | CV-07 legacy file split (AR-11) | Spike totals +0.08% GCC / +0.22% vbcc; 1% guard remains | Medium |

**Source note:** CV-01 → AR-08; CV-02 → AR-13; CV-03 → AR-05; CV-04 → AR-04; CV-05 → AR-06; CV-06 → AR-07; CV-07 → AR-11. No Discovery keys.

## Resolution notes

### AR-04 — ANF IR shape
- **Decision**: add `Statement::Check { code: CheckCode, condition: Value }` to `ir.rs`; `CheckCode` maps `Division`, `Bounds`, `FloatRange` to E11210, E11211, E11212. A sequenced result is a compiler temporary (`TempId`/compiler place) written by `Statement::Assign` (or `StorePointer`/`Adopt`/`Move` where the store form requires it), released by `drop`/`ReleaseTemp` as G2 plans. Effectful subexpressions are never nested in a `Value`: calls, updates, templates, closures, closure calls and intrinsics become statement effects sequenced in source order. Short-circuit `&&`/`||` and `?:` that contain an effect or a check lower into explicit IR blocks with a join temporary so skipped paths run no effect or check. Add pure `ValueKind::IsNaN` so the float range check condition is a pure IR value. Retire `ValueKind::{Template, Closure, ClosureCall, Intrinsic, DiscardThen, Materialize}` and `Statement::Guards` after their lowerings move.
- **Evidence**: RD-03 Functional Requirements; spec/17 §2/§10/§11 as ruled 2026-12-17; `ir.rs` effectful `ValueKind` inventory; `own/lower/value.rs` dispatch; `codegen/guards.rs`; `codegen/expr/calls.rs`.
- **Rejected**: keeping guard formulas in the backend; encoding a check as `branch`+`call` (loses code/placement and keeps a backend decision); reusing `Materialize` as the ANF temporary (it is a guarded fill form, not an ordinary statement).
- **Confidence**: High. **Reopen trigger**: a required statement form cannot be expressed by `Check` plus existing statements without changing language output.

### AR-05 — Runtime checks
- **Decision**: front-end lowering builds the check condition with concrete-instance types and emits `Check` at the exact evaluation point; `own/lower/checks.rs` owns the former formula logic from `codegen/guards/checks.rs` (division/remainder zero and MIN/-1; index < 0 or >= extent; `IsNaN` or out of range for float-to-integer). The backend's `codegen/checks.rs` prints `if (condition) cl_trap("E112xx", message)` under the statement's source line; it never walks a value to decide guards. Loop-condition checks live in condition blocks; discarded expressions sequence their checks before discarding (#133). Remove `ir/guards.rs` value-walking predicates and `backend::ir::{value_needs_guards, value_has_materialize}`.
- **Evidence**: `codegen/guards/checks.rs` formulas; `codegen/guards.rs`/`guards/emit.rs`; `own/loops.rs`; `function/statements.rs`; E11210–E11212 spec §10.
- **Confidence**: High. **Reopen trigger**: a runtime fault shape cannot be represented by a pure `Check` condition.

### AR-06 — Move authority
- **Decision**: `BodyPlan` and `InitializerPlan` gain per-site `MovePlan` records: `source: MoveSource` (place, temp, pointee, projection chain), `empties: Vec<Target>` (consumed storage including raw pointees and field chains), `alias: Option<AliasCapture>` (whether a runtime comparison capture is needed and which operands), `strategy: MoveStrategy` (`Direct`, `Saved`, `CompareAddresses`, `Conditional { form, save, arm }`, `CallArm`, `Local`/`Expression` as concrete sub-forms), and `DiscardForm` (`Value`, `Destination`, `FixedArrayDestination`). The planner fills them from its existing concrete-instance analysis (`ir/actions/analysis.rs` and the conditional/initializer planners); `PlanView`/`RecipeView` expose read-only lookups; the emitter reads them everywhere #337 lists; remove `planned_or`/`init_carries_owner` fallbacks and the emitter predicates; add `Invariant::InvalidMove` ("invalid move") seeds removing each fact. Template/closure preconditions are decided per instance in the front end.
- **Evidence**: issue #337 areas 1–6; current post-#336 paths (`codegen/function/queries.rs`, `array_store.rs`, `conditional_move.rs`, `take_moves.rs`, `guards/storage.rs`, `cleanup/returns.rs`, `program/init_*`); `ir/actions/analysis.rs` already computes the front-end counterparts.
- **Rejected**: keeping shape predicates behind a facade flag (still a backend decision); duplicating the planner logic in emitter helpers.
- **Confidence**: High. **Reopen trigger**: a move form needs a new emitter shape not expressible by the existing `Operation`/`MoveStrategy` vocabulary.

### AR-07 — Template, closure and intrinsic lowering
- **Decision**: lower templates to the string-builder/text-conversion calls and temporary stores they already mean; lower capturing closures to lifted-function calls with environment aggregates/captures set in IR statements (capture-less closures to function values); lower intrinsics to ordinary calls/statements/values (`assert`/`panic`/`len`/`sizeof`/`text`/volatile forms) with the existing semantics. `codegen/expr/calls.rs` loses template/closure/intrinsic emission paths; no backend lowering remains. Intrinsic diagnostics and messages stay unchanged.
- **Evidence**: `own/lower/materialize.rs`, `own/lower/lambdas.rs`, `own/call.rs`, `own/lower/value.rs`, `codegen/expr/calls.rs`, `codegen/expr/constants.rs`.
- **Confidence**: High. **Reopen trigger**: an intrinsic's C spelling depends on a target fact not present in the IR.

### AR-08 — Issue batch
- **Decision**: snapshot at baseline: #108, #110, #115, #117, #128, #129, #130, #132, #133, #134, #136, #139, #157, #202, #289, #306, #323, #325, #326, #327, #328, #329, #331, #334, plus #337. Each gets a test in the relevant phase; Phase 6 records fix/re-batch dispositions in `05-findings.md`. Ordering fixes #128/#132/#133 get dedicated ST cases (AR-02); move-form issues #306/#323/#326/#327/#329/#334 get move-authority tests.
- **Evidence**: `plans/single-drop-authority/05-findings.md` re-batch table; RD-03 Must "Batch triage"; #337 body.
- **Confidence**: High. **Reopen trigger**: a snapshot issue's cause is outside ANF/move authority.

### AR-09 — Testing and measurements
- **Decision**: Phase gates use `make gate BASE=<phase baseline>`; compiler phases also run `make emission-diff BASE=<plan baseline>` and categorize every delta; final acceptance is `make verify`, `make bench-compare`, `make asan`, `make ubsan`, `make fuzz-smoke`. Spec tests: extend `evaluation_order_and_temporaries_spec_test.rs` and `eval_emission_integrity_spec_test.rs`; add `anf_lowering_spec_test.rs` and `move_authority_spec_test.rs`; extend `ir_verifier_spec_test.rs` and `determinism_spec_test.rs`. Implementation tests: `anf_lowering_impl_test.rs`, `move_authority_impl_test.rs`. AR-23 spike is recorded in `05-findings.md`; its worst-case full-sequencing model stays below the 1% guard (totals +0.08% m68k GCC `.text`, +0.22% vbcc `.text`).
- **Evidence**: RD-03 acceptance criteria; `benchmarks/README.md`; `tools/perf/bench.py`; AR-23 spike tables.
- **Confidence**: High. **Reopen trigger**: `make bench-compare` exceeds 1% on a program after sequencing.

### AR-11 — File-size verdicts
- **Decision**: see `02-current-state.md` §File-size verdicts. New files are one concern each. `compiler/front/src/own/lower/value.rs` keeps its recorded keep-whole verdict (1,054 lines; the `lower_value` dispatch). Existing huge legacy files not split by #336 (`own/expr.rs`, `own/place.rs`, `own/call.rs`, `own/statements.rs`, `own/call_check.rs`) are deferred to a post-G3 split follow-up; G3 edits only the named lowering/check hook functions. `own/sequencing.rs` is rewritten/shrunk in Phase 3 and re-judged at that phase end.
- **Evidence**: `wc -l` inventory at `9fcd32eb`; `codeops/file-size-decisions.md`; #336 result.
- **Confidence**: High. **Reopen trigger**: a new file exceeds 700 lines or a touched hook needs a multi-concern rewrite.

### AR-12 — Spec-test fragments
- **Decision**: no spec-test expectation changes are planned. Any unexpected spec-test C-fragment failure stops execution and is recorded for the owner's case-by-case ruling under requirements AR-16; implementation-test C pins may be rewritten with their reason in Phase 5.
- **Evidence**: requirements AR-16; `compiler/tests/*_spec_test.rs` inventory.
- **Confidence**: High. **Reopen trigger**: a spec test asserts an old C shape that G3 must change.

### AR-13 — Facade and compatibility
- **Decision**: remove `order`-tagged items in Phase 5 after backend uses disappear; update `backend.rs`, `backend/ALLOWLIST` counts and boundary-test records; keep `ir` items and non-IR shrinking; no new dependency, build script or `unsafe`; Windows cross build and freestanding stay green.
- **Evidence**: `compiler/front/src/backend/ALLOWLIST` tags; RD-03 acceptance 6; requirements AR-09/11.
- **Confidence**: High. **Reopen trigger**: removing an `order` item requires a new facade surface to replace it.

### AR-14 — Complexity escalation
- **Decision**: no complexity escalation exists; all work reuses existing IR, plan views, verifier, emitter modules, benchmark harness and gate legs.
- **Evidence**: `00-index.md` Minimum-Sufficient Baseline; requirements AR-21.
- **Confidence**: High. **Reopen trigger**: a new harness, crate, service or dependency is proposed.
