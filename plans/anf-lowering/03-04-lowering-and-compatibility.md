# Lowering, facade and compatibility: A-normal-form lowering (G3)

> **Document**: 03-04-lowering-and-compatibility.md
> **Parent**: [Index](00-index.md)
> **References**: AR-02/AR-07/AR-08/AR-10/AR-11/AR-12/AR-13; RD-03 Must/AC; issue #337

## Overview

This component covers the front-end lowering of templates, closures and intrinsics, the removal of
their backend lowering paths, the removal of `order`-tagged facade items, and the G3 issue-batch
disposition. It also states the compatibility and documentation rules for the phase gates.

## 1. Template, closure and intrinsic lowering

### Current state

- `ValueKind::Template(Vec<ValuePiece>)`, `ValueKind::Closure { site, captures }`,
  `ValueKind::ClosureCall { callable, args }`, `ValueKind::Intrinsic { name, args, type_arg }`,
  `ValueKind::Call` and `ValueKind::Materialize` are created in `own/lower/*`/`own/call.rs` and
  lowered or rendered by `codegen/expr/calls.rs`, `codegen/expr/operators.rs`,
  `codegen/guards*`, `codegen/program/*`, `codegen/function/*`.
- Capture lifting and `HookCallback`/`HookWrapper`/`OperandClass`/`pin_positions`/`Sema::{closures,
  lambda_spans}` are `order`-tagged facade items.

### Target lowering

- **Templates**: `own/lower` lowers every `Template` into the string-builder calls and temporary
  stores it already means (`std.fmt`/`std.text` builder calls, `text` source copies and
  placeholder conversions). Placeholder operands are sequenced in source order into temporaries
  before the append/toText calls; placeholder ownership (`owned`) is decided by the planner, not
  the emitter. The result is a pure `str`/`String` view value in a temporary.
- **Closures**: capture-less lambdas lower to a pure function-value path (or `ValueKind::Path`
  referencing the lifted function symbol; no `Closure` node). Capturing lambdas lower to ordinary
  statements that build the environment/callable value (aggregate literal/temp or explicit fields)
  and a `Statement::Call`/`Assign` to the lifted function with environment and arguments sequenced
  in source order; capture modes/copies are decided in the front end. `ClosureCall` becomes a
  normal `Statement::Call` (or call RHS), so the backend has no closure lowering or callable-shape
  decision.
- **Intrinsics**: each intrinsic is lowered in its front-end handler (`own/call.rs`,
  `own/lower/value.rs`, `own/lower/templates` helpers, `own/lower/statements.rs`) to ordinary
  values/statements: `len`/`sizeof`/`offsetof`/`embed` to typed constants or pure expressions;
  `text`/string formatting to calls; `assert`/`panic` to branch/trap/panic calls with existing
  diagnostics and no-ladder abort; volatile read/write intrinsics to ordinary calls/assigns. The
  backend `ValueKind::Intrinsic` renderer is removed.
- **Retired backend paths**: delete template/closure/intrinsic emission from
  `codegen/expr/calls.rs` (`render_call`, `closure_value`, `closure_call`, `environment_literal`,
  `template`, etc. only where no longer used), `codegen/expr/operators.rs` text helpers,
  `codegen/guards` discard/move paths, and `program/init_*` initializer heuristics. Keep pure
  operators/casts/literals and normal `Call` rendering.

## 2. Entity and facade shrink

At Phase 5, after all backend uses are gone:

- Remove `order`-tagged items from `backend.rs` and `backend/ALLOWLIST`:
  `backend::Ownership::hook_wrappers`, `backend::Sema::{closures, lambda_spans}`,
  `backend::own::{pin_positions, HookCallback, HookWrapper, OperandClass}` and all its recorded
  variants/members (`OperandClass::{Effect, Read, Stable, Trap, join}`; `HookCallback::*`;
  `HookWrapper::*`), and update the `# count ...` lines.
- The `order` tag disappears from the allowlist after its last row is removed; `printer` rows wait
  for G4; `ir` rows remain. `backend_boundary_spec_test` must pass with the updated record and with
  no new facade item (`AR-13`).
- Remove backend calls to façade helpers that disappear; keep the facade's non-IR part shrinking
  only (AR-09 of requirements). No new crate, dependency or `unsafe` code.

## 3. G3 issue batch fixes

`02-current-state.md` snapshots the 24 G3 issues. The plan maps them to phases and tests:

- **ANF/order and checks (Phase 3)**: #108, #110, #115, #117, #128, #129, #130, #132, #133, #134,
  #136, #139, #157, #202, #289, #306, #325, #328, #331.
- **Move authority (Phase 4)**: #306, #323, #325, #326, #327, #329, #334.
- **Triage (Phase 6)**: each issue is closed with a test or re-batched with a reason recorded in
  `05-findings.md`; #337 closes when its acceptance criteria and emission proof pass; #46 closes
  when #337 passes (requirements AR-15). #147 stays open for G4.

Every fix adds or keeps a focused regression in `anf_lowering_spec_test.rs`,
`move_authority_spec_test.rs`, `evaluation_order_and_temporaries_spec_test.rs`, or an existing
runtime suite. Goldens and expected outputs change only for #128, #132, #133 (AR-02).

## 4. Compatibility and documentation

- **Build matrix**: host debug/release, hosted-amiga, hosted-amiga-13, freestanding; strict C99
  builds through the existing shape/differential gates; Windows cross build and `make dist-check`
  unaffected (no dependency/manifest changes).
- **Python/bench**: `bench.py` flags and toolchain identity unchanged; AR-23 spike recorded in
  `05-findings.md`; final `make bench-compare` must pass the 1% guard.
- **Docs/limitations**: re-evaluate `docs/known-limitations.md` and
  `site/guide/known-limitations.md` at every task, remove/narrow rows fixed by G3 (at least
  #128/#129/#130/#132/#133/#134/#136/#139/#157/#202/#289/#306/#323/#325/#326/#327/#328/#329/#331/#334
  and #337), add rows for any remaining limitation or deferral, update `CHANGELOG.md`,
  `plans/00-roadmap.md`, `plans/v1.5.0-release/00-index.md`, and `requirements/RD-03` status if
  required on close.
- **Spec tests**: preserve spec-test C fragments; no expectation changes planned (AR-12). Any
  unexpected failure stops for the owner's per-case ruling (AR-16 of requirements).

## Error Handling

| Error case | Handling | AR Ref |
|---|---|---|
| Backend still sees a retired value form | Front-end compile error/verifier nested-effect; remove lowering path before deleting the variant | AR-04/AR-07 |
| Emitter calls a removed facade order item | Boundary/ALLOWLIST test fails; remove the call and record the count update | AR-13 |
| Spec-test C fragment changes | Stop; record the case for owner ruling (AR-16) | AR-12 |
| Issue batch item not fixed | Re-batch with a one-line reason in `05-findings.md`; never silently drop | AR-08 |

> **Traceability:** Every lowering/facade/documentation rule references AR-07/AR-08/AR-12/AR-13.

## Testing Requirements

- ST-10–ST-12, ST-17–ST-18 in `07-testing-strategy.md`.
- `anf_lowering_spec_test.rs` (template/closure/intrinsic behavior, order and #128/#132/#133/#331),
  `move_authority_spec_test.rs` (#306/#323/#325–#329/#334),
  `backend_boundary_spec_test`, `drop_boundary_spec_test`, `determinism_spec_test`,
  `make emission-diff` and strict C/SDK gates.
