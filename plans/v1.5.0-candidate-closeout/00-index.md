# v1.5.0 Candidate close-out

> **Feature**: Small B1 and G0 fixes before `release-1.5.0`
> **Status**: Done — 28/28 tasks verified; close-out gate passed and release handoff recorded (2026-12-11)
> **Created**: 2026-12-11
> **Implements**: gh:262, gh:264, gh:265, gh:270, gh:271, gh:275, gh:280, gh:281, gh:282
> **Partial issue**: #269 (concrete `cstring` only; remains open under AR-04)
> **CodeOps Artifact Schema**: 1

## Overview

Finish the owner-approved Candidate fixes on `develop`, using existing compiler
checks and Amiga gates. The remaining generic #269 cases stay open with #203;
the concrete `cstring` fix ships in this batch (AR-04). The
[release roadmap](../v1.5.0-release/00-index.md) owns publication and acceptance.

## Minimum-Sufficient Baseline

**Original goal:** Fix the Candidate defects and the small related issues that
can survive the #147 IR changes (AR-01).

**Smallest viable design:** Extend the existing intrinsic, qualified-path
and constant validation checks, reuse the per-instance audit, and repair two
ownership reads. Fix one private Amiga register overlay and use the existing
A500 protocol gate and inventory to verify it. Correct applicable platform
documentation and registry metadata (AR-02–AR-07, AR-10–AR-11).

**Excluded machinery:** New call identity for generic instances, new IR or
backend shapes, a new emulator harness, and a runtime graphics clipping path.
**Approved complexity:** None. AR-04 and AR-05 authorize specific ownership
read changes only.

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 10 candidates · 4 residual limits · Effort: high/xhigh → runtime variant not exposed · Independence: separate sessions, inherited model
> **Freshness**: 2026-12-11; `fec22d59`, AR-01–AR-10, issue bodies, sources, oracles and gate runners

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---:|---|---|
| C1 | Product, scope, diagnostics | Confirmed scope, frozen promises, precedence and message judgments | Runtime and strict C | 3 | AR-10 added and confirmed; message controls follow AR-03 | High |
| C2 | Behavior, edges, integration | Null reads, operation fallbacks, DMA restoration and gate outputs | Live guest readback | 4 | Controls follow AR-04, AR-06–AR-08 | High |
| C3 | Technical details, data, names | Existing type and instance records, path precedence, SDK registry consumers | Accepted-program emission comparison | 2 | Shared findings deduplicated against C1/C2; remaining controls follow AR-01 and AR-06 | High |
| C4 | Safety, gate cost and release | Gate modes, frozen oracles, review and release boundaries | Full local acceptance | 1 | Comparison-mode control follows AR-08 | High |

**Source note:** C1 graphics ruling → AR-10. Other candidates clarified the controls for existing
rulings without enlarging the modification set.

## Document Index

| Document | Purpose |
|---|---|
| [Ambiguity register](00-ambiguity-register.md) | Owner rulings, coverage findings, and backlog disposition |
| [Requirements](01-requirements.md) | Issue scope, acceptance and release criteria |
| [Current state](02-current-state.md) | Baseline evidence, affected paths, and post-IR dependencies |
| [Compiler checks](03-01-compiler-checks.md) | Diagnostics, instance judgment, and ownership reads |
| [Amiga corrections](03-02-amiga-corrections.md) | DMA, drawing documentation, and SDK registry |
| [Review findings](05-findings.md) | Review rulings, documented limits, and repair evidence |
| [Testing strategy](07-testing-strategy.md) | Spec-first cases and evidence requirements |
| [Execution plan](99-execution-plan.md) | Phases and task checklist |
| [Preflight report](00-preflight-report.md) | Independent findings, decisions, and verification of corrections |

## Specialist Agents

| Existing role | Use |
|---|---|
| `correctness-reviewer`, `semantics-reviewer` | Compiler behavior, frozen rules, and close-out |
| `memory-safety-auditor`, `emission-integrity-auditor` | Ownership and accepted-program behavior; whole-diff emission audit |
| `amiga-platform-reviewer` | Register access, SDK capability rows, and A500 protocol integration |

**Specialist check:** None new. The existing project lenses and specialist
briefs cover compiler semantics, ownership, accepted C, and Amiga target
behavior. See [project guidance](../../AGENTS.md#codeops) for dispatch rules.
