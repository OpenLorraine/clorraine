# A-normal-form lowering and runtime checks (G3, RD-03)

> **Feature**: Make the IR the sole authority for effects, runtime checks and moves before C emission
> **Status**: ✅ Complete 2026-12-22 — 38/38 tasks verified; #345 Slice 2 retired the remaining `Closure`/`ClosureCall`/`Text`/`TemplateBuild` carriers and backend helpers into ordinary synthetic calls plus concrete plan facts; final emission diff 2,133 identical / 0 differing; covering gate legs (`check`, `ubsan`, `asan`, `corpus-amiga`, `differential`) and `make verify` passed; plan closed with #345
> **Created**: 2026-12-17
> **Implements**: RD-03, gh:337
> **Tracking issue**: gh:147
> **Source**: [RD-03](../../requirements/RD-03-anf-lowering.md)
> **Mode**: auto-design (`ad-20261217-rd03`; preflight root `preflight-anf-lowering-20261217`)
> **Basis**: discovery baseline `9fcd32eb` on `develop`; AR-04 ruling in `spec/17-codegen.md`
> **CodeOps Artifact Schema**: 1

## Overview

The ownership stage already decides drops and releases before C emission (G2). It still leaves
effectful expressions as nested value trees and leaves runtime guards, templates, closures,
hooks, intrinsics and several move-form choices to the C backend, and lowers module initializers
entirely in the backend. G3 lowers effectful subexpressions into compiler temporaries in source
order (A-normal form), resolves concrete-instance checks/effects per `ConcreteBody`, lowers
templates, closures, hooks and intrinsics to ordinary IR statements/values, makes runtime checks
explicit `check` statements with per-instance planned conditions, lowers module initializers into
existing IR bodies, and moves every move decision into the concrete per-instance plan (#337).
The emitter only spells the plan.

The plan also snapshots and disposes of the G3 issue batch (the 21 G3-table issues from
`plans/single-drop-authority/05-findings.md` plus #128/#132/#133 from RD-03, 24 total) and closes
the move half of #46 through #337. #110 was re-batched because its immutable spec test
pinned the known leak; the owner ruled on 2026-12-18 to fix it and update that test.

## Minimum-Sufficient Baseline

**Original goal:** RD-03: sequence effects in source order, resolve concrete-instance lowering
and runtime checks, make high-level lowering IR statements, and move the remaining move decisions
out of the emitter (#337).

**Smallest viable design:** extend the existing typed IR with `Statement::Check` descriptors plus
pure `IsNaN`/target expressions; resolve concrete check/template/closure/hook/intrinsic facts per
`ConcreteBody` through existing `ir/actions`/`BodyPlan`/`PlanView` surfaces; lower module
initializers into the existing IR `Function`/`Builder` body form; reuse the G2 concrete-instance
plan and verifier; use the existing `own/lower/*` modules (now split by #336), the existing
`codegen/guards.rs`/`function.rs`/`program.rs` modules and the existing shims (`cl_assert_fail`,
`cl_volatile_read/write*` helpers only); prove behavior with `make emission-diff`, per-phase
baselines and the existing order/verifier/initializer suites.

**Excluded machinery:** no new compiler crate (G4), no IR interpreter (AR-03 of the requirements
set), no new test harness or benchmark suite, no changed language surface or diagnostics, no new
dependency or build script, and no new IR statement beyond the ruled `check`. The AR-23 spike
model reuses `bench.py` and the R05 SDK flags.

**Approved complexity:** None beyond RD-03's existing IR/plan/shim surfaces; the preflight
resolutions reuse existing `Function`/`Builder`, `ConcreteBody`, `ir/actions::plan`, `BodyPlan`,
`PlanView`, `ir/verify` and shims (AR-14). AR-04 ruling and the owner's issue triage govern scope.

## Planning Coverage

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 7 candidates · 2 residual limits · Effort: high/xhigh→unavailable · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-17 (preflight `preflight-anf-lowering-20261217`); artifacts: RD-03, requirements ambiguity register, spec/17 §2/§10/§11, `benchmarks/`, `compiler/front/src/{ir,own}`, `compiler/cbackend/src/codegen`, `compiler/tests/`, AR-23 spike

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| C1 Product and scope | RD-03 Musts, #337, G3 issue batch, facade tags | RD-03, requirements register, issue titles/reasons, `backend/ALLOWLIST`, re-batch table | Individual issue bodies read only by title/reason | CV-01 batch scope (AR-08), CV-02 facade shrink (AR-13) | Inline review; baseline is `9fcd32eb` | High |
| C2 Behavior and edges | sequencing order, short-circuit/conditional paths, checks, `#line`, output exceptions | spec/04 §3/§4, spec/17 §2/§10/§11, existing order/eval suites, runtime shims | Exhaustive m68k execution beyond benchmark/vamos | CV-03 check placement (AR-05), CV-04 conditional form (AR-04) | Output rule fixed by AR-05/18; per-profile fault channels covered | High |
| C3 Technical and data | IR shape, concrete instance planning, planner facts, emitter reads, verifier seeds | `ir.rs`, `ir/actions*`, `ir/concrete*`, `ir/verify`, `own/lower/*`, `codegen/*` | Concrete implementation line edits | CV-05 move facts (AR-06), CV-06 lowering split (AR-07) | AR-04 ruling already applied; #336 split is in place; per-instance check/effect planning added | High |
| C4 Risk and stakeholders | size guard, compiler cost, reviews, verification, legacy files | `.text` baselines, AR-23 spike, gate rules, file sizes | Final G3 post-implementation size | CV-07 legacy file split (AR-11) | Spike totals +0.08% GCC / +0.22% vbcc; 1% per-benchmark guard remains | Medium |

**Source note:** CV-01 → AR-08; CV-02 → AR-13; CV-03 → AR-05; CV-04 → AR-04; CV-05 → AR-06; CV-06 → AR-07; CV-07 → AR-11. No Discovery keys.

## Document Index

| # | Document | Owns |
|---|---|---|
| AR | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions, preflight corrections and coverage map |
| PF | [Preflight Report](00-preflight-report.md) | Independent audit, findings and resolutions |
| 00 | [Index](00-index.md) | Overview, baseline and navigation |
| 01 | [Requirements](01-requirements.md) | RD-03 delta scope, issue sources and plan-local decisions |
| 02 | [Current State](02-current-state.md) | Post-G2/#336 implementation, issue snapshot, file-size verdicts, gaps |
| 03-01 | [ANF IR](03-01-anf-ir.md) | Statement set, effects at statement level, concrete-instance checks, module initializer bodies, CFG lowering, determinism |
| 03-02 | [Runtime checks](03-02-runtime-checks.md) | `Check` descriptors/planning, formulas, slice/constant-zero rules, placement, removal of backend guard decisions |
| 03-03 | [Move authority](03-03-move-authority.md) | #337 canonical move facts, plan records, emitter reads, verifier seeds |
| 03-04 | [Lowering and compatibility](03-04-lowering-and-compatibility.md) | Concrete-instance lowering, templates, closures/hooks, intrinsics, module initializers, facade shrink, issue batch and gates |
| 05 | [Findings](05-findings.md) | AR-23 size spike, issue dispositions and execution findings ledger |
| 07 | [Testing Strategy](07-testing-strategy.md) | ST cases, test files, legs and verification checklist |
| 99 | [Execution Plan](99-execution-plan.md) | Phases, sessions, task checklist |

## Quick Reference

### Usage Examples

```clorraine
// Full sequencing: operands evaluate in source order; effects and checks become statements.
f(x[i()], g());                      // x base, i(), bounds check + element read temp, g(), f
x[i()] += g();                       // target/index evaluated once, then g(), then the store
names[j];                            // a discarded index still checks bounds (E11211)
```

### Key Decisions

| Decision | Outcome |
|---|---|
| IR statement set (AR-04 ruling) | Shared `Statement::Check { code, operands }` descriptors; per-instance `PlannedCheck` in `BodyPlan`; explicit compiler temporaries as `assign`/`move`/`adopt`/`store`; all effects at statement level; updates/compound assignment as statements; `Materialize`/`DiscardThen`/`Guards` retired with explicit statement/CFG mappings |
| Generic concrete facts | Shared graph + concrete-instance check/effect planning in existing `ir/actions` (no whole-body clone, no new crate/layer) |
| Runtime checks | Shared descriptors + concrete planner formulas including slice bounds and constant-zero placeholders; backend prints only planned conditions; structured loops carry check blocks without new `goto` |
| Move authority (#337) | Canonical per-instance `MovePlan`/`InitMove`/`DiscardForm` facts in `BodyPlan`/`InitializerPlan`, exposed through `PlanView`; #323 planner concrete type fix; full backend predicate inventory |
| High-level lowering | Concrete-instance plan facts for templates, text conversion, closures and generic panic (`TextForm`, `CallForm`/`ClosureForm`, `PanicForm`), hook plan facts, explicit IR/shims for every intrinsic, module initializers lowered into existing IR `Function`/`Builder` bodies |
| Output rule | Goldens/spec-derived outputs unchanged; observable behavior/order changes only for listed spec-breaking issues (#128, #129, #130, #132, #133, #134, #331 and observable batch corrections with tests); #110 fixed with the owner's spec-test update; other spec tests preserved |
| Size budget | AR-23 spike +0.08% m68k GCC / +0.22% vbcc total (lower bound); `make bench-base COMMIT=<plan baseline>` + `make bench` + `make bench-compare` per-benchmark 1% guard; totals advisory; early Phase 3 size signal |
| Issue batch | 21 G3-table + #128/#132/#133 = 24 snapshot; Phase 3 owns 16, Phase 4 owns 7, #110 fixed by owner ruling; every disposition recorded in findings |

## Specialist Agents

| Role | Kind | Use | AR Ref |
|---|---|---|---|
| correctness-reviewer | reviewer | every phase touching IR/lowering/codegen | AR-10 |
| semantics-reviewer | reviewer | Phase 2–4 lowering, ordering and runtime-check semantics | AR-10 |
| emission-integrity-auditor | reviewer | Phase 2–5 emitted-C integrity and strict C build | AR-10 |
| memory-safety-auditor | reviewer | Phase 2–5 runtime checks/temporaries/ownership | AR-10 |

No new specialist is proposed; `amiga-platform-reviewer` is not triggered because no
`std.amiga.*`, hosted-amiga shim, FS-UAE gate or SDK registry row changes (the only shim additions
are profile helpers `cl_assert_fail`/`cl_volatile_read/write*`).

_Detection evidence: AGENTS.md compiler dispatch requires correctness + emission integrity plus
memory-safety for ownership/emission; G3 changes language-rule lowering (evaluation order,
captures, runtime checks) so semantics-reviewer is added; no Amiga platform file is in the
modification set (see `02-current-state.md`)._

## Related Files

- `spec/17-codegen.md` §2/§10/§11 (AR-04 ruling), `spec/04-expressions.md` §3/§4
- `requirements/RD-03-anf-lowering.md`, `requirements/00-ambiguity-register.md`
- `compiler/front/src/ir.rs`, `ir/actions*` (`checks.rs`, `lower.rs`, `moves.rs`, `view.rs`), `ir/verify*`, `ir/guards.rs`, `ir/concrete*`, `ir/modifies.rs`
- `compiler/front/src/own/{lower/* (checks.rs, sequence.rs, value.rs, materialize.rs, conditionals.rs), sequencing.rs, call.rs, expr.rs, place.rs, statements.rs, loops/*, initializer_lowering.rs, emission.rs, generics.rs, instance_check.rs}`
- `compiler/cbackend/src/codegen/{checks.rs,guards*,function/*,program/*,expr/*,cleanup/*,arms.rs,array_arms.rs,plan.rs}`
- `compiler/front/src/backend.rs`, `compiler/front/src/backend/ALLOWLIST`
- `compiler/runtime/shim_{host,hosted_amiga,freestanding}.c`
- `compiler/tests/{evaluation_order_and_temporaries,eval_emission_integrity,initializer_actions,module_initializer_integrity,ir_verifier,determinism,backend_boundary,drop_boundary,anf_lowering,move_authority}_{spec,impl}_test.rs`
- `tools/perf/bench.py`, `docker/scripts/{bench-base,bench-shape}.sh`
