# Single drop authority and IR verifier (G2)

> **Feature**: Resolve ownership operations before C emission
> **Status**: [Preflight passed](00-preflight-report.md); #291 and the #306 place reads corrected before phase 1; [execution progress](99-execution-plan.md)
> **Created**: 2026-12-12
> **Implements**: RD-02
> **Source**: [RD-02](../../requirements/RD-02-single-drop-authority.md)
> **Mode**: auto-design (`ad-20261212-rd02`)
> **CodeOps Artifact Schema**: 1

## Overview

The front end specializes the existing typed graphs and records concrete
cleanup operations. An independent comparison with the running emitter
precedes the change of authority. The compiler and language lens governs
ownership, diagnostics and the four profiles. The data and migration lens
governs generated C, facade names and paired benchmark documents.

## Minimum-Sufficient Baseline

**Original goal:** [RD-02](01-requirements.md) after [G1](../backend-boundary/00-index.md).

**Smallest viable design:** retain the collector, shared graphs and C printer.
Prepare instance-specific operations in `clc-front`, use the existing facade,
and compare before removing the old decisions (AR-03–06).

**Excluded machinery:** no new crate, interpreter, runtime state or persistent
second compiler. Keep structural work outside the migration (AR-01/09).

**Approved complexity:** late specialization (requirements AR-14); only
[AR-02](00-ambiguity-register.md#ar-02--approved-corrections) permits C changes
(#183, #291, #303, #304, #305 and #306).

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 10 candidates · 2 residual limits · Effort: high/high/high/xhigh→unavailable · Independence: uniform-effort (inherited model, no applied mapping)
> **Freshness**: 2026-12-12; RD-02, G1 compiler at `7ea452d6`, delivery project 1, spec 17 and local SDK.

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| C1 | Feature, scope, UX | Board, profiles, debug switches | — | CV-01 generated profiles, CV-02 retirement | AR-01,05 | High |
| C2 | Behavior, edges, integration | Early and sibling returns, hoists, guard paths | Exhaustive path execution | CV-03 registration, CV-04 guard identity | AR-02,05,06 | High |
| C3 | Technical, state, naming | Forced helpers, pins, deleters | — | CV-05 expression legality, CV-06 initializer life, CV-07 target identity | AR-04 | High |
| C4 | Security, performance, stakeholders | Bench inputs, sanitizer scope, owner exceptions | End-to-end head cost | CV-08 matched runs, CV-09 vbcc metric, CV-10 full diff | AR-02,07,08 | High |

**Source note:** Four fresh read-only reviewers. CV-01/02 → AR-05; CV-03 → AR-02/06;
CV-04 → AR-05; CV-05/06/07 → AR-04; CV-08/09 → AR-07; CV-10 → AR-02.

## Document Index

| Document | Owns |
|---|---|
| [Register](00-ambiguity-register.md) | Authority, exceptions and reopen triggers |
| [Scope](01-requirements.md) | Acceptance mapping |
| [Baseline](02-current-state.md) | Decision inventory, board snapshot and file boundaries |
| [Instances](03-01-instances.md) | Identity, concrete occurrences and origin records |
| [Actions](03-02-actions.md) | Releases, transfers, ABI and switch |
| [Proof](03-03-proof.md) | Independent comparison and verifier |
| [Measurements](03-04-measurements.md) | Target guard and compiler cost |
| [Testing](07-testing-strategy.md) | Observable expectations |
| [Execution](99-execution-plan.md) | Ordered work and checkpoints |

## Specialist Agents

None missing. Existing correctness and semantics briefs plus the emission
integrity and memory safety auditors cover the Rust and generated-C changes.
The benchmark uses the existing SDK; no Amiga shim, module, registry or
emulator gate changes are required (AR-08).
