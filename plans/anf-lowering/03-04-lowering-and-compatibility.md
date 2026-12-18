# Lowering, facade and compatibility: A-normal-form lowering (G3)

> **Document**: 03-04-lowering-and-compatibility.md
> **Parent**: [Index](00-index.md)
> **References**: AR-02/AR-04/AR-07/AR-08/AR-10/AR-11/AR-12/AR-13; RD-03 Must/AC; issue #337
> **CodeOps Artifact Schema**: 1

## Overview

This component covers concrete-instance lowering of templates, closures, FFI hooks and intrinsics,
module-initializer lowering, removal of their backend lowering paths, removal of `order`-tagged
facade items, and the G3 issue-batch disposition. It also states compatibility and documentation
rules for phase gates.

## 0. Concrete-instance lowering contract (generic bodies)

- **Fact:** `ir/concrete.rs` lowers a generic declaration **once** into a shared graph (after the
  ownership stage) and records per-instance slot types/substitutions in `ConcreteBody`;
  `ir/actions::plan` then builds one `BodyPlan` per `ConcreteBody`. Type-dependent facts (integer
  signedness/width for checks and wrappers, fixed-array extents, float conversion bounds, scalar
  template/converter selection, lifted-lambda/closure instance symbol suffixes, `boxAlloc`
  helper keys, hook wrapper facts) are not known in the pre-specialization `own/lower` pass.
- **Design:** keep the shared graph for type-independent sequencing and analysis. Add
  `compiler/front/src/ir/actions/checks.rs` and `ir/actions/lower.rs` (single-concern modules)
  invoked from `ir/actions::plan` per `ConcreteBody`, using `ConcreteBody::slots`/substitution to:
  - build `PlannedCheck` conditions or omissions for `Statement::Check` sites (03-02);
  - materialize type-dependent effect/template/closure/hook/intrinsic descriptors into ordinary
    IR statements/values and plan facts (`BodyPlan` expansions/records keyed by `OperandSite`)
    before verification and emission.
  The verifier validates the materialized statements/values/conditions; the emitter prints only
  ordinary IR and plan facts. No new crate, dependency, harness or new IR statement beyond the
  ruled `check` is added (AR-14); `Function`/`Builder`, `ConcreteBody`, `BodyPlan`, `PlanView` and
  the existing shims are reused (the AR-14 reuse evidence is explicit).
- **Tests:** every generic lowering case instantiates at `i32`, `u32`, `i8`, `f64`, `bool`,
  `String`, `str` and a fixed-array type as applicable (division/bounds/float/slice checks,
  templates, closures, intrinsics, `boxAlloc`, hook wrappers), plus ST-10 determinism per profile.

## 1. Template, closure, hook and intrinsic lowering

### Current state

- `ValueKind::Template(Vec<ValuePiece>)`, `ValueKind::Closure { site, captures }`,
  `ValueKind::ClosureCall { callable, args }`, `ValueKind::Intrinsic { name, args, type_arg }`,
  `ValueKind::Call` and `ValueKind::Materialize` are created in `own/lower/*`/`own/call.rs` and
  lowered/rendered by `codegen/expr/calls.rs`, `codegen/expr/operators.rs`, `codegen/guards*`,
  `codegen/program/*`, `codegen/function/*`.
- Templates are rendered by `codegen/expr/calls.rs::{template, text_call, scalar_text, $text}` as
  `cl_string_concat((ClStrPart[]){...}, N)` with concrete-type part constructors
  (`cl_str_part_bytes`/`_owned`/`_i32`/`_u32`/`_bool`/`_f64`); `stdlib/std.text.clo` and
  `stdlib/std.fmt.clo` expose no builder API (only `cl_string_new`/`cl_string_append`/`cl_text_*`
  helpers), and `$text` selects converters from substituted types.
- `codegen/expr/calls.rs::{render_call, closure_value, closure_call_with_destination,
  environment_literal}` and `codegen/function/calls.rs` render two-word `ClClosure_*`/`ClEnv_*`
  closure values/calls; `Sema::{closures, lambda_spans}` and `Ownership::hook_wrappers` plus
  `backend::sema::ClosureSite`/`backend::types::CaptureInfo` are `order`-tagged facade items.
  Synchronous FFI hooks generate trampolines/wrappers and `E11215` live-environment rules.
- `codegen/calls.rs::intrinsic` renders `len`, `rawSlice`, `rawStr`, `slice`, `sizeof`,
  `offsetof` and volatile access; `slice` has a separate backend guard
  (`emit_slice_guard`/`slice_guard_condition`). `codegen/function.rs::emit_call` and
  `function/calls.rs::emit_panic` special-case `assert` (E11213) and `panic`.
- Module initializers are lowered from AST by `program/global_lower.rs`,
  `program/global_intrinsics.rs`, `program/init_templates.rs`, `program/init_materialize.rs`,
  `program/init_views.rs`, `program/init_literal.rs`, `program/init_pins.rs`,
  `program/global_init.rs` and `program/constant_arrays.rs`; they emit templates, closures,
  intrinsics, checks and move heuristics in the backend (see §4).

### Target lowering

- **Templates:** concrete-instance lowering turns a template into a pure `TemplateBuild` value
  whose parts are explicit shim part constructor calls chosen for the concrete placeholder type
  (`cl_str_part_bytes`, `cl_str_part_owned`, `cl_str_part_i32`, `cl_str_part_u32`,
  `cl_str_part_bool`, `cl_str_part_f64`) and explicit source copies (`cl_string_copy` /
  `cl_text_str`), with placeholder ownership decided by the planner; a literal-only template
  becomes a plain `str` view literal. `TemplateBuild` is a concrete pure IR node/lowering fact
  that the emitter spells as the existing `cl_string_concat((ClStrPart[]){...}, N)` call; the
  backend never inspects placeholder types, chooses converters, or copies sources. Explicit
  `text`/`$text` calls lower to explicit concrete shim conversion calls. Remove `template`,
  `text_call`, `scalar_text`, `$text` handling from `codegen/expr/calls.rs`/`program/init_templates.rs`.
  Preserve the existing template `ClStrPart` shapes and allocation behavior (implementation pins
  updated only with a recorded reason).
- **Closures and FFI hooks:** capture-less lambdas lower to function-value paths; capturing lambdas
  lower to lifted-function calls with explicit environment aggregates and capture copies/addresses
  in source order. Extend the ordinary call representation with an explicit front-end-decided call
  target/environment form (`CallTarget`/`CallForm` IR facts; e.g. direct named call, func-pointer
  call, closure `.fn(.env, args)` call with explicit env argument) so calls through closure-typed
  locals, parameters, fields, conditionals and fixed-array-return callables carry the callable and
  environment in IR; the concrete-instance lowerer supplies lifted symbol/instance suffixes,
  `ClClosure_*`/`ClEnv_*` aggregate types/initializers and fixed-array hidden destinations. The
  emitter renders the planned call form and never inspects `ValueKind` shape or closure-typed
  parameters by name. Synchronous FFI hooks keep the spec/17 §8 C ABI: move `hook_wrappers`
  metadata (callee, params, modes, callbacks, returns, closure capture modes, E11215 live-env
  rule) and closure/lambda metadata (`ClosureSite` params/captures, `lambda_spans`, init lambdas)
  into IR-tagged plan facts (`HookPlan`/`CallbackPlan`/closure facts exposed through `PlanView`);
  `program/declarations.rs`, `program/bodies.rs`, `function/entry.rs`, `function/calls.rs`,
  `helpers.rs` read those plan facts and render trampolines/wrappers/spans without order facade
  items. Remove closure/hook special-case shape decisions and facade order items (see §2).
- **Intrinsics:** each intrinsic currently reaching `ValueKind::Intrinsic`/`codegen/calls.rs::intrinsic`
  gets an explicit lowering (no backend intrinsic decision remains):
  - `len`: fixed-array structural extent -> typed constant; `str`/view/Array -> field/count read;
    `String` -> `cl_string_view`/`cl_string_len`-style ordinary call/field; `CString` ->
    `cl_cstring_len` call; concrete-instance lowering chooses the form.
  - `slice`/`rawSlice`/`rawStr`: lower to explicit pure view-construction values/calls (built-in
    view `ptr`/`len` aggregate construction; concrete element type/C typedef spelling in the
    concrete lowerer); `slice` emits `Statement::Check` with `SliceRange` bounds at its source
    position before constructing `{ptr + lo, hi - lo}`; no backend `emit_slice_guard`/`intrinsic`.
  - `sizeof`/`offsetof`: pure target-expression IR values `ValueKind::SizeOf(Ty)` and
    `ValueKind::OffsetOf { ty, field }`; emitter spells `sizeof`/`offsetof` from the concrete
    substituted type and field name (C99 constant expressions; no front-end ABI layout guess).
  - `embed`: lower per spec data-inclusion rules to the staged constant/byte value the front end
    already resolves; no backend intrinsic path.
  - `assert`: evaluate condition/message operands in source order (messages are discarded
    expressions), then lower to explicit IR branch CFG whose failure block calls a small
    `static inline void cl_assert_fail(void)` shim helper (added to all three shims; it calls
    `cl_trap("E11213", "assertion failed")`). E11213 diagnostic/message/no-ladder behavior is
    unchanged; no new `CheckCode`/spec §2 statement is added.
  - `panic`: lower to ordinary IR statements/values preparing pointer/length (string literal,
    view, `String`, `CString`/raw or empty fallback) and a `Statement::Call` to `cl_panic`; remove
    `function.rs::emit_call`/`function/calls.rs::emit_panic` special-casing and `function.rs`
    assert branch. Implementation C pins are rewritten with reasons; runtime output/diagnostics
    match baseline.
  - volatile reads/writes: lower to ordinary calls to new small `static inline` shim helpers
    `cl_volatile_read8/16/32` and `cl_volatile_write8/16/32` (volatile-qualified dereference in
    the shim, added to all profiles), so C `volatile` semantics are preserved without a new IR
    statement or spec change; emit calls with the raw address/value and result type in IR.
  - `boxAlloc`: front-end lowers to the generated helper call as today; concrete-instance lowering
    resolves the element-keyed helper name (remove backend `render_call` type-key substitution).
  - `$text`: remove the sentinel; explicit concrete `cl_text_*`/`cl_string_copy`/`cl_text_str`
    calls are emitted by lowering.
- **Retired backend paths:** delete template/closure/intrinsic/`$text`/hook/assert/panic emission
  and type-shape decisions from `codegen/expr/calls.rs` (keep normal `render_call` for user/ffi/
  func-typed calls only), `codegen/expr/operators.rs` text helpers, `codegen/expr.rs` retired value
  rendering, `codegen/calls.rs::{emit_slice_guard, slice_guard_condition, intrinsic}`,
  `codegen/function.rs`/`function/calls.rs` assert/panic special cases, `codegen/guards*` retired
  value arms, `codegen/program/*` initializer lowerers (see §5), `codegen/helpers.rs`/
  `function/entry.rs`/`program/declarations.rs`/`program/bodies.rs` order-facade uses. Front-end
  matches/seeds on retired `ValueKind`/`Statement` variants are cleaned in the same phases.
- **Spec tests preserved:** spec-derived outputs/expectations and C fragments do not change;
  the existing `KNOWN_DEVIATIONS` stays; #110's spec-test expectations were updated under the owner ruling of 2026-12-18 (AR-12).

## 2. Entity and facade shrink

At Phase 5, after all backend uses are gone:

- Remove **every** `order`-tagged item from `backend.rs` and `backend/ALLOWLIST`:
  `backend::Ownership::hook_wrappers`, `backend::Sema::{closures, lambda_spans}`,
  `backend::sema::ClosureSite` (raw + `captures`/`id`/`params`/`returns`),
  `backend::types::CaptureInfo` (raw + `mode`/`name`/`ty`), `backend::own::pin_positions`,
  `backend::own::{HookCallback, HookWrapper, OperandClass}` and all recorded variants/members
  (`OperandClass::{Effect, Read, Stable, Trap, join}`; `HookCallback::*`; `HookWrapper::*`), and
  update the `# count ... order` lines to zero (`method order 0`, `function order 0`, `raw order
  0`, `variant order 0`, `member order 0`; drop the tag when no rows remain if the record format
  allows; keep the audit schema compatible).
- Add the new IR-tagged rows (`Statement::Check`, `CheckCode`, `CheckOperands`, `PlannedCheck`,
  `ValueKind::IsNaN`, `ValueKind::SizeOf`, `ValueKind::OffsetOf`, `TemplateBuild` facts,
  `CallTarget`/`CallForm`, `MoveSource`/`MovePlan`/`AliasCapture`/`MoveStrategy`/`ConditionalForm`/
  `DiscardForm`/`InitMove`, `HookPlan`/closure plan facts, `PlanView`/`BodyPlan` move/check lookups,
  `InitializerPlan` lookups) as `ir` rows and update their `# count ... ir` lines. The `order` tag
  disappears; `printer` rows wait for G4; `ir` rows remain. There is **no new non-IR facade item**
  (requirements AR-09 permits new `ir` rows and requires the non-IR part to shrink only); the
  facade's non-IR part shrinks, and `backend_boundary_spec_test` must pass with the updated exact
  record. No new crate, dependency or `unsafe` code; the `printer`/`drops` tags do not grow.
- Remove backend calls to facade helpers that disappear; closure/hook data now comes from IR plan
  facts (`PlanView`), and guard/type decisions from planned facts. Update
  `backend_boundary_spec_test` and `drop_boundary_spec_test` records/tests as needed (records only;
  no weakening of the boundary).

## 3. G3 issue batch fixes

`02-current-state.md` snapshots the 24 issues (the 21 G3 rows of
`plans/single-drop-authority/05-findings.md` plus #128/#132/#133 from RD-03/known limitations).
One owner phase per issue (or explicit sub-shape split with a test):

- **ANF/order and checks (Phase 3):** #108, #115, #117, #128, #129, #130, #132, #133, #134, #136,
  #139, #157, #202, #289, #328, #331. #108/#115/#117/#136/#139/#157/#202/#328 include module
  initializer and conditional/ownership fixes; #128/#129/#130/#132/#133/#134/#331 are order/
  placement fixes with dedicated ST cases.
- **Move authority (Phase 4):** #306, #323, #325, #326, #327, #329, #334. #306/#325 combine ANF
  sequencing with the concrete move plan; tests live in `move_authority_spec_test.rs` and ST-11/
  ST-12.
- **Fixed by owner ruling (2026-12-18):** #110 — `initializer_actions_spec_test` pinned the
  known leak; the owner ruled to fix it and update the immutable spec-test expectations. Borrowed
  temporaries inside `take` arguments are owned and released, matching a function body.
- **Triage (Phase 6):** Phase 6 records fix/re-batch dispositions in `05-findings.md`; #337
  closes when its acceptance criteria and emission proof pass; #46 closes when #337 passes
  (requirements AR-15); #147 stays open for G4.

Every fix adds or keeps a focused regression in `anf_lowering_spec_test.rs`,
`move_authority_spec_test.rs`, `evaluation_order_and_temporaries_spec_test.rs`, or an existing
runtime/initializer suite. Goldens and spec-derived expected outputs are unchanged; the programs
whose observable behavior/order improves are explicitly listed with tests (spec 04 §3/§9
violations today: #128, #129, #130, #132, #133, #134, #331 and the observable correction shapes of
#306/#325–#329/#334); #110 is fixed under the owner ruling of 2026-12-18.

## 4. Module initializer lowering

Module initializers have no IR function body today. To make the IR the sole authority and remove
backend template/closure/intrinsic/guard/move lowerers without dropping initializer checks:

- Add `own/initializer_lowering.rs` (single concern): lower each module initializer expression
  sequence into the existing IR `Function`/`Builder` body form with an initializer origin marker
  (module/global order, no params, global places/temps, source statement lines). The lowering
  reuses the same ANF sequencing/CFG/template/closure/hook/intrinsic/check lowering and
  concrete-instance planning as function bodies; `Statement::Check`, `Assign`/`Adopt`/
  `StorePointer`/`Call`/`MoveOut`/`MoveOutValue`/`ReleaseTemp`/`Drop` cover the initializer's
  effects, checks and moves. `InitializerPlan` keeps owner slots/releases/retained/kept flags and
  gains `InitMove`/literal-compound flags keyed by occurrence/slot; `ir/verify` verifies the
  initializer bodies and `verify_program` preserves its initializer oracle (source/expression
  checks) without changing spec expectations.
- Emitter `program/init_functions.rs` prints `static void cl_init_<module>(void)` using the same
  statement/renderer paths and plan facts as function bodies; remove backend AST expression and
  guard/template/closure/intrinsic/move lowering (`global_lower.rs`, `global_intrinsics.rs`,
  `init_templates.rs`, `init_materialize.rs`, `init_pins.rs`, `init_literal.rs`,
  `constant_arrays.rs` expression lowering, `global_init.rs` lowering calls,
  `operand_classes.rs`). `init_views`/`init_helpers` may remain only as plan-driven C spelling
  helpers for IR values/releases (never AST lowering or guard/template/move decisions); the
  earlier "keep `init_views`/`init_materialize`" wording is withdrawn.
- Keep the consumed argument's value with the callee while the temporaries it only borrows stay
  owned and released by the initializer (the 2026-12-18 owner ruling fixed #110 and authorized the
  matching `initializer_actions_spec_test` update).
- Add/extend ST cases for module initializer bounds/division/float/slice faults, templates,
  closures, hooks, intrinsics, conditional/short-circuit laziness, ownership/moves and release
  placement; include `initializer_actions_spec_test.rs`, `module_initializer_integrity_spec_test.rs`
  and `module_initializer_integrity_impl_test.rs` in the test plan.

## 5. Compatibility and documentation

- **Build matrix:** host debug/release, hosted-amiga, hosted-amiga-13, freestanding; strict C99
  builds through existing shape/differential gates; Windows cross build and `make dist-check`
  unaffected (no dependency/manifest changes). New shim helpers (`cl_assert_fail`,
  `cl_volatile_read{8,16,32}`, `cl_volatile_write{8,16,32}`) are `static inline` in all three
  shims and preserve strict `-Werror` builds; update shim/impl tests that pin shim text.
- **Python/bench:** `bench.py` flags and toolchain identity unchanged; AR-23 spike recorded in
  `05-findings.md` as a pre-plan lower bound; record the plan baseline commit and run
  `make bench-base COMMIT=<plan baseline>`, `make bench`, `make bench-compare`; `bench.py compare`
  enforces 1% per benchmark (output/instructions/GCC `.text`/vbcc `.text`), totals are advisory.
  Add an early Phase-3 size signal/bench-shape check and a contingency to reduce temps/blocks if a
  benchmark approaches 1% before Phase 5.
- **Docs/limitations:** re-evaluate `docs/known-limitations.md` and
  `site/guide/known-limitations.md` at every task, remove/narrow rows fixed by G3 (all fixed
  snapshot issues and #337), remove #110's row (fixed), add rows for any remaining limitation
  or deferral, update `CHANGELOG.md`, `plans/00-roadmap.md`, `plans/v1.5.0-release/00-index.md`,
  and `requirements/RD-03` status only if required on close.
- **Spec tests and pins:** preserve spec-test expectations/C fragments and existing known-
  deviation markers; no expectation changes planned (AR-12). Any unexpected spec-test failure stops
  for owner ruling (AR-16). Inventory affected implementation C pins in each phase that changes C
  (`eval_emission_integrity_impl_test.rs`, `evaluation_order_and_temporaries_impl_test.rs`,
  `codegen_internals_impl_test.rs`, `store_emission_integrity_impl_test.rs`, template/initializer/
  runtime/amiga impl tests as applicable) and rewrite each with its reason; the spec test
  `eval_emission_integrity_spec_test.rs` itself is not rewritten.
- **Emission proof:** Phase 2 expects no C change; Phase 3 runs `make emission-diff BASE=<plan
  baseline>` and categorizes every expected ANF delta against source order/source-line rules
  (not a byte-identity requirement); Phases 4 and 5 run `make emission-diff BASE=<Phase 3
  baseline>` and require byte-identical C except approved corrections with tests. Record the
  baseline commits in `05-findings.md`.

## Error Handling

| Error case | Handling | AR Ref |
|---|---|---|
| Backend still sees a retired value form or intrinsic/template/closure/guard decision | Front-end compile error/verifier nested-effect/absence scan; remove lowering path before deleting the variant | AR-04/AR-07 |
| Emitter calls a removed facade order item | Boundary/ALLOWLIST test fails; remove the call and record the count update | AR-13 |
| Concrete-instance fact missing for a generic/initializer site | Planning/verifier error before C; no silent backend fallback | AR-04/AR-06 |
| Spec-test C fragment or expectation changes | Stop; record the case for owner ruling (AR-12/AR-16); #110 updated under the 2026-12-18 ruling | AR-12 |
| #110 behavior changes under initializer lowering | Fixed by owner ruling: borrowed temporaries are released and the spec test records that behavior | AR-12 |
| Issue batch item not fixed | Re-batch with a one-line reason in `05-findings.md`; never silently drop | AR-08 |
| Closure/hook ABI or new facade non-IR item would be needed | Stop for owner ruling/escalation; preserve spec §8 C ABI | AR-13/AR-14 |

> **Traceability:** Every lowering/facade/documentation rule references AR-04/AR-07/AR-08/
> AR-12/AR-13/AR-14.

## Testing Requirements

- ST-08–ST-10 and ST-14–ST-18 in `07-testing-strategy.md`.
- `anf_lowering_spec_test.rs` (template/closure/hook/intrinsic behavior, order/lowering issues and
  #128/#132/#133/#331), `move_authority_spec_test.rs` (#306/#323/#325–#329/#334),
  `initializer_actions_spec_test.rs`/`module_initializer_integrity_spec_test.rs` (initializer
  effects/checks/moves, releasing #110's borrowed temporaries), `backend_boundary_spec_test`, `drop_boundary_spec_test`,
  `determinism_spec_test`, `template_*`/`runtime_value_integrity_*`/`candidate_diagnostics_*`
  as affected, `make emission-diff`, and strict C/SDK gates. Implementation C pin updates are
  inventoried and reason-recorded.
