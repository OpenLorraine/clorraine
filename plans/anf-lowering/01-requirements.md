# Requirements: A-normal-form lowering and move authority (G3)

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)
> **Source**: [RD-03](../../requirements/RD-03-anf-lowering.md) — the owning requirements doc
> **Issue source**: gh:337 — [move authority follow-up of #46](https://github.com/OpenLorraine/clorraine/issues/337)
> **CodeOps Artifact Schema**: 1

## Scope of this plan (delta view)

### In this plan

- **RD-03** Must-Have requirements: A-normal-form sequencing of every effect and every operand
  whose read/trap can be observed by a later effect/check in source order (spec 04 §3/§4,
  including compound-assignment single target evaluation); concrete-instance check/template/
  closure/hook/intrinsic resolution for generics; template, closure, hook and intrinsic lowering
  in the front end (including `slice`/view builders, volatile access, `sizeof`/`offsetof`,
  `assert`/`panic`, `len`, `boxAlloc`, `$text`); runtime checks as IR `check` descriptors with
  concrete-instance `PlannedCheck` (division/MIN-1/zero placeholder, bounds, float range, slice
  range) and no backend guard decision; module initializers lowered into existing IR bodies;
  the IR verifier invariant “effects only at statement level” (implemented in Phase 2, default
  enforcement enabled after lowering/retirement); unchanged spec-derived goldens/expectations
  with listed spec-breaking issue corrections (#128, #129, #130, #132, #133, #134, #331 and
  observable batch corrections) each tested; emitted C may change where sequenced with the 1%
  per-benchmark guard; stable temporary numbering/spans/determinism; facade loses all
  `order`-tagged accessors with new IR rows counted; G3-batch triage (21 G3-table + #128/#132/#133
  = 24; #110 fixed by the owner ruling of 2026-12-18); AR-23 size spike (completed, `05-findings.md`).
- **#337** move authority: every backend move decision in its six areas becomes a concrete
  per-instance plan fact (canonical `MovePlan`/`MoveSource`/`AliasCapture`/`MoveStrategy`/
  `ConditionalForm`/`DiscardForm`/`InitMove`, lookups on `BodyPlan`/`InitializerPlan`/`PlanView`);
  #323 planner discard classification uses the concrete type; every backend predicate is
  inventoried and mapped/removed; the emitter reads plan facts; verifier seeds remove/corrupt each
  fact and report `invalid move`; `emission-diff` against the Phase-3 baseline is byte-identical
  except approved corrections with tests.
- **G3-batch issues** snapshotted at baseline in `02-current-state.md`: #108, #110, #115, #117,
  #128, #129, #130, #132, #133, #134, #136, #139, #157, #202, #289, #306, #323, #325, #326, #327,
  #328, #329, #331, #334. Each is fixed with a test or re-batched with a reason in
  `05-findings.md`; #110 was re-batched until the owner ruled on 2026-12-18 to fix it and update its spec test.

### Deferred / out of this plan

- RD-04 typed C printer, `clc-ir` crate, printer-only nesting bound (requirements AR-19 a/b) — G4.
- New language features, new diagnostics, or language-surface changes beyond the already ruled
  `spec/17-codegen.md` §2/§11 wording (AR-03). No new IR statement beyond `check`; no spec §2/§8
  change.
- View-lifetime/loan issues re-batched to Later (#119, #120–#122, #124, #131, #135, #149, #283)
  and the compiler cost follow-up #340. #110 is fixed under the owner ruling of 2026-12-18.
- Split of legacy files not covered by #336 (`own/expr.rs`, `own/place.rs`, `own/call.rs`,
  `own/statements.rs`, `own/call_check.rs`) — deferred after G3 (AR-11).

## Plan-local decisions

| Scope | Decision | Verification |
|---|---|---|
| IR shape | AR-04 ruling; shared `Statement::Check` descriptors + per-instance `PlannedCheck`, pure `IsNaN`/`SizeOf`/`OffsetOf`, statement-level effects, explicit CFG for short-circuit/conditional, `Materialize`/`DiscardThen`/`Guards` mappings, update/compound statements, module initializer IR bodies, source-line spans (AR-04) | `03-01`, ST-01–ST-10 |
| Runtime checks | Shared check descriptors; concrete-instance formula/omit planner; slice range; constant-zero/`MIN/-1` placeholder; backend renders planned condition only; structured loops without new `goto`; per-profile fault contract (AR-05) | `03-02`, ST-03–ST-06, ST-11, ST-14–ST-15 |
| Move authority | Canonical `MovePlan`/`InitMove`/`DiscardForm` in `BodyPlan`/`InitializerPlan`/`PlanView`; #323 concrete discard fix; all backend predicates inventoried; verifier seeds (AR-06) | `03-03`, ST-11–ST-15, ST-17 |
| High-level lowering | Concrete-instance `ir/actions` lowering for checks/effects; templates to `TemplateBuild` shim part calls; closures/hooks to IR callable/hook plan facts; each intrinsic explicitly lowered (incl. `slice`/view builders/volatile/`sizeof`/`offsetof`/`assert`/`panic`/`len`/`$text`); module initializers to IR bodies; backend removal (AR-07) | `03-04`, ST-08–ST-10, ST-14–ST-15 |
| Compatibility | Remove every `order`-tagged facade item (incl. `ClosureSite`/`CaptureInfo`), add IR rows/counts, no new non-IR item; no new dependency/build script/unsafe; Windows/freestanding green (AR-13) | `03-04`, ST-15, ST-17 |
| Output / spec tests | Preserve spec-derived outputs/expectations and C fragments; list spec-breaking observable corrections with tests; #110 fixed under the owner ruling that updated its spec test; #331 known-deviation marker untouched; inventory/rewrite implementation C pins only in the phase that changes C (AR-02, AR-12) | `07`, ST-16–ST-18 |
| Verification | Existing suites extended; new ANF/move/initializer/generic cases; Phase 3 categorized emission diff; Phase 4/5 byte-identical against Phase-3 baseline; `make bench-base COMMIT=<baseline>`, `make bench`, `make bench-compare`; final `make verify` (AR-09) | `07`, `99` |

## Acceptance criteria

Use [RD-03 Acceptance Criteria](../../requirements/RD-03-anf-lowering.md#acceptance-criteria) as
written (all nine), plus #337:

1. No backend function classifies a value as a move, or chooses which storage a move empties, from
   its spelling; the six #337 areas read plan facts (full predicate inventory removed/mapped).
   Module initializers are lowered in the front end, not in backend AST/expression lowerers.
2. `make emission-diff BASE=<Phase 3 baseline>` is byte-identical except approved corrections,
   each with a test; Phase 3 expected ANF C deltas are categorized against source order/source-line
   rules and recorded in `05-findings.md`.
3. The verifier gains seeds that remove/corrupt each new move fact and are reported (`invalid
   move`), plus `nested effect` seeds on surviving forms and pure check operands/planned decisions.
4. Output and diagnostics follow AR-18: spec-derived expectations/goldens unchanged; the
   observable corrections of spec-breaking batch issues are listed with tests; #110 is fixed and
   re-batched/preserved until owner ruling; no spec-test expectation changes.
