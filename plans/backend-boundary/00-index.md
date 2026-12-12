# Backend boundary (G1)

> **Feature**: The C backend becomes a leaf crate that sees the front end only through facade views
> **Status**: Done on `develop` (18/18, 2026-12-12); [verification](05-findings.md#verification)
> **Created**: 2026-12-12
> **Implements**: RD-01
> **Source**: [RD-01](../../requirements/RD-01-backend-boundary.md)
> **Mode**: auto-design (root `ad-20261212-rd01`); behavior and scope fixed by RD-01 and the requirements register
> **CodeOps Artifact Schema**: 1

## Overview

G1 of the IR gate (#147). The emitter moves into `clc-cbackend`, which reaches the front end (`clc-front`) only through `clc_front::backend` view types whose names form an exact allowlist; the top crate `clc` keeps the binaries, the driver, `clorraine`, the LSP and the `clc::…` paths tests use. Nothing observable changes (requirements AR-08), proven by a new emission-diff tool.

## Minimum-Sufficient Baseline

**Original goal:** RD-01.
**Smallest viable design:** views written once in the facade, `codegen` converted in place, then a file-level crate split; std-only tools and tests.
**Excluded machinery:** a separate `ir`/`types` crate (RD-04); file splits (AR-09); any emission change.
**Approved complexity:** the three-crate workspace and the facade (requirements AR-02, AR-07, AR-13).

## Planning Coverage

See [00-ambiguity-register.md §Coverage Map](00-ambiguity-register.md#coverage-map) (4/4 clusters, inline fallback, 7 candidates, 2 limits).

## Document Index

| # | Document | Description |
|---|---|---|
| AR | [Ambiguity Register](00-ambiguity-register.md) | Delegated decisions AR-03..AR-11, AR-13, AR-14 |
| PF | [Preflight Report](00-preflight-report.md) | Plan preflight and resolutions |
| 01 | [Requirements](01-requirements.md) | RD-01 mapped to plan requirements |
| 02 | [Current State](02-current-state.md) | Reach, layout, tests, tools, file sizes |
| 03-01 | [Design](03-01-design.md) | Tool, facade, split, enforcement |
| 05 | [Findings](05-findings.md) | Review findings and resolutions |
| 07 | [Testing Strategy](07-testing-strategy.md) | ST-01..ST-13 |
| 99 | [Execution Plan](99-execution-plan.md) | Phases and tasks |

## Specialist Agents

**None** — no gap: correctness reviewer, emission-integrity auditor and memory-safety auditor cover the change; `amiga-platform-reviewer` is not required (no `std.amiga.*`, shim content, FS-UAE gate or SDK registry change; shim files only change their embedding crate).
