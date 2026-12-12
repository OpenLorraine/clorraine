# Candidate cleanup

> **Feature**: Fix the four B1/G0 Candidates before G1: the flaky driver test, the store `unsafe` prefix, volatile dot calls, and wide-text widths
> **Status**: Preflight passed after iteration 1 (11 findings resolved, [report](00-preflight-report.md)); executing
> **Created**: 2026-12-12
> **Implements**: gh:296, gh:294, gh:261, gh:263
> **Issue map**: 1.1.1, 1.2.1 → gh:296 · 2.1.1, 2.2.1, 2.3.1 → gh:294 · 3.1.1, 3.2.1, 3.3.1 → gh:261 · 4.1.1, 4.2.1, 4.3.1 → gh:263
> **Mode**: auto-design (root `ad-20261212-candidate-cleanup`); the owner decided AR-01..AR-09
> **CodeOps Artifact Schema**: 1

## Overview

The owner chose a short cleanup batch before G1 (AR-01), mainly to stop #296 from failing the long G1 gates. #264 (runtime clipping) stays out. The changes are check-only or route to the existing emitter (AR-04); every program accepted today keeps byte-identical C except the #294 stores the owner ruled Breaking (AR-05).

## Minimum-Sufficient Baseline

**Original goal:** close #296, #294, #261 and #263.
**Smallest viable design:** a test-helper readiness wait; a coverage count in the store checks; the `len` dot route reused for the six volatile intrinsics; a chunked `TextLength` sum with a per-font bound, proven by one test-only FS-UAE probe.
**Excluded machinery:** driver changes for #296; codegen changes; file splits; a new FS-UAE gate (the probe joins `sdk-a500-fault-cleanup`).
**Approved complexity:** None.

## Planning Coverage

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 9 candidates · 3 residual limits · Effort: high→unknown (host disclosure unavailable) · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-12; artifacts: issues #296 #261 #294 #263, `build.rs`, `sema/call.rs`, `own/call.rs`, `own/expr.rs`, `shim_hosted_amiga.c`, the fault-cleanup gate, and the probes in [02](02-current-state.md)

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | The four issues, nothing more | Issue bodies; limitation rows; #264 exclusion | — | CV-01 (#297 found) | AR-01, AR-10 | High |
| Behavior and edges | Store/read parity; dot vs free form; long text | 26 store/read/update probes (#294); dot, free, generic, const, field-shadow probes (#261); count > 32,767 and empty text (#263) | Kerning pairs (Amiga fonts have none: kern is per glyph) | CV-02..CV-05 | AR-03, AR-05, AR-06 | High |
| Technical and data | TextLength formula, `cl_font`, test helpers | `cl_font_wrap` single creation point; `TextFont` tables; existing `len` dot route | The ROM's exact proportional branch (bound made conservative instead) | CV-06, CV-07 | AR-12, AR-13 | Med |
| Risk and stakeholders | Pre-gate rule, Breaking, gate cost, reviewers | Release ladder; `gate.py` rules; reviewer routing | Physical hardware | CV-08, CV-09 | AR-04, AR-05, AR-09 | High |

**Source note:** CV-01 → AR-10; CV-02, CV-03 → AR-05/AR-11; CV-04 → AR-03; CV-05 → AR-06; CV-06 → AR-13; CV-07 → AR-12; CV-08 → AR-05; CV-09 → AR-09.

## Document Index

| # | Document | Description |
|---|---|---|
| AR | [Ambiguity Register](00-ambiguity-register.md) | Gate decisions; delegated records AR-11..AR-17, AR-20 |
| PF | [Preflight Report](00-preflight-report.md) | Independent audit and resolutions |
| 01 | [Requirements](01-requirements.md) | R1–R7, scope, acceptance |
| 02 | [Current State](02-current-state.md) | Code facts, probes, file-size verdicts |
| 03-01 | [Design](03-01-design.md) | R1–R5 design |
| 07 | [Testing Strategy](07-testing-strategy.md) | ST-01–ST-11 and commands |
| 99 | [Execution Plan](99-execution-plan.md) | Phases and task checklist |

## Quick Reference

| Decision | Outcome |
|---|---|
| #296 | Test-only readiness wait + stress test (AR-02) |
| #294 | Stores judge as reads (spec 04 §7); Breaking (AR-05) |
| #261 | Dot form is the free form, via the `len` route (AR-03, AR-04) |
| #263 | Exact chunked sum; proven with topaz and diamond on A500 (AR-06, AR-07) |
| Delivery | `--auto-commit`; one push at the end; issues closed with evidence (AR-09) |

## Specialist Agents

**None** — no capability gap. The required reviewers exist: `correctness-reviewer`, `semantics-reviewer`, `memory-safety-auditor`, `emission-integrity-auditor`, and `amiga-platform-reviewer` (required for phase 4: hosted-amiga shim and FS-UAE gate).
