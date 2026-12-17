# Requirements: A-normal-form lowering and move authority (G3)

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)
> **Source**: [RD-03](../../requirements/RD-03-anf-lowering.md) — the owning requirements doc
> **Issue source**: gh:337 — [move authority follow-up of #46](https://github.com/OpenLorraine/clorraine/issues/337)
> **CodeOps Artifact Schema**: 1

## Scope of this plan (delta view)

### In this plan

- **RD-03** Must-Have requirements: A-normal-form sequencing of every effect in source order;
  template, closure and intrinsic lowering in the front end; runtime checks as IR `check`
  statements (AR-18/AR-04); the IR verifier invariant “effects only at statement level”; unchanged
  goldens/outputs except #128, #132, #133; emitted C may change where sequenced with 1% bench guard;
  stable temporary numbering/determinism; facade loses `order`-tagged accessors; G3-batch triage;
  AR-23 size spike (completed, `05-findings.md`).
- **#337** move authority: every backend move decision in its six areas becomes a concrete
  per-instance plan fact (source, consumed storage, alias capture, conditional strategy, initializer
  moves, discard form); the emitter reads those facts; verifier seeds remove and report each fact;
  emission diff is byte-identical except approved corrections.
- **G3-batch issues** snapshotted at baseline in `02-current-state.md`: #108, #110, #115, #117,
  #128, #129, #130, #132, #133, #134, #136, #139, #157, #202, #289, #306, #323, #325, #326, #327,
  #328, #329, #331, #334. Each is fixed with a test or re-batched with a reason in `05-findings.md`.

### Deferred / out of this plan

- RD-04 typed C printer, `clc-ir` crate, printer-only nesting bound (requirements AR-19 a/b) — G4.
- New language features, new diagnostics, or language-surface changes beyond the already ruled
  `spec/17-codegen.md` §2/§11 wording (AR-03).
- View-lifetime/loan issues re-batched to Later (#119, #120–#122, #124, #131, #135, #149, #283)
  and the compiler cost follow-up #340.
- Split of legacy files not covered by #336 (`own/expr.rs`, `own/place.rs`, `own/call.rs`,
  `own/statements.rs`, `own/call_check.rs`) — deferred after G3 (AR-11).

## Plan-local decisions

| Scope | Decision | Verification |
|---|---|---|
| IR shape | AR-04 ruling; `Statement::Check`, `CheckCode`, pure `IsNaN`, statement-level effects, CFG for short-circuit/conditional (AR-04) | `03-01`, ST-01–ST-08 |
| Runtime checks | Front-end check lowering and formulas; backend prints only (AR-05) | `03-02`, ST-04–ST-06 |
| Move authority | Per-instance `MovePlan`, `AliasCapture`, `MoveStrategy`, `DiscardForm` in `BodyPlan`/`InitializerPlan` (AR-06) | `03-03`, ST-13–ST-16 |
| High-level lowering | Templates, closures, intrinsics lowered in front end; backend removal (AR-07) | `03-04`, ST-10–ST-12 |
| Compatibility | Remove `order`-tagged facade items; update ALLOWLIST counts (AR-13) | `03-04`, ST-17 |
| Output / spec tests | Preserve goldens and spec-test C fragments; rewrite implementation pins only (AR-02, AR-12) | `07`, ST-17–ST-18 |
| Verification | Existing suites extended; new ANF/move suites; phase gate + emission diff; final `make verify` (AR-09) | `07`, `99` |

## Acceptance criteria

Use [RD-03 Acceptance Criteria](../../requirements/RD-03-anf-lowering.md#acceptance-criteria) as
written (all nine), plus #337:

1. No backend function classifies a value as a move, or chooses which storage a move empties, from
   its spelling; the six #337 areas read plan facts.
2. `make emission-diff` against the G3 baseline is byte-identical except approved corrections, each
   with a test.
3. The verifier gains seeds that remove each new move fact and are reported.
