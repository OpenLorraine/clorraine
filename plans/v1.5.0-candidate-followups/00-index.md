# v1.5.0 Candidate follow-ups

> **Feature**: Fix #284 and #288, keep host stdout before a fault (#287), and stop the #283 use-after-free with a diagnostic
> **Status**: Plan Preflighted — three iterations, all findings resolved (2026-12-11)
> **Created**: 2026-12-11
> **Implements**: gh:283, gh:284, gh:287, gh:288
> **Partial issue**: #283 (diagnostic stopgap only; the lowering fix stays with G2)
> **CodeOps Artifact Schema**: 1

## Overview

The [candidate close-out](../v1.5.0-candidate-closeout/00-index.md) reviews filed four defects that small, pre-gate fixes can close. #284 and #288 are false rejections of raw-pointer stores that the spec allows. #287 loses host output printed before a fault. #283 accepts a store that leaves a view pointing at freed memory. The owner chose this batch (AR-01). Changes land on `develop` for `release-1.5.0` to publish (AR-10).

## Minimum-Sufficient Baseline

**Original goal:** fix #284, #288 and #287, and turn #283's silent use-after-free into a compile error, without crossing the pre-IR rules.
**Smallest viable design:** three local changes to ownership checks (one condition, one first-hop rule, one diagnostic on the existing lowered value), plus two `fflush(stdout)` calls in the host shim. All of it reuses existing emitter paths and diagnostics.
**Excluded machinery:** the lowering fix for #283 (G2), any new diagnostic code, and an `own/` file split (AR-11).
**Approved complexity:** None.

## Planning Coverage

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 9 candidates · 2 residual limits · Effort: high→unknown (host disclosure unavailable) · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-11; artifacts: issues #283, #284, #287, #288 and the discovery probes behind AR-02–AR-07

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | Batch membership and residuals | AR-01 batch list; #286, #285 and #236 excluded | — | CV-01, CV-02 | Residuals filed as #290 and #289 | High |
| Behavior and edges | #283 value shapes; #284/#288 spellings | Calls, conditionals, fresh-struct fields, arrays, templates, keep-owner controls; compound, update and prefix forms | Generic `raw T` targets, by reasoning only | CV-03–CV-06 | ST-01–ST-05 | Med |
| Technical and data | Emission, runtime shims, gate legs | Cited `own/`, `lower.rs` and shim lines; `gate.py` runtime rule | — | CV-07, CV-08 | ST-07 | High |
| Risk and stakeholders | Oracles, compatibility, pre-gate rule | The `probe_flush` suites; the run-fault goldens; release ladder | — | CV-09 | ST-06 | High |

**Source note:** CV-01 → AR-05; CV-02 → #289; CV-03–CV-05 → AR-02; CV-06 → AR-06; CV-07, CV-08 → AR-07/AR-12; CV-09 → AR-07.

## Document Index

| # | Document | Description |
|---|---|---|
| AR | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions and delegated records |
| PF | [Preflight Report](00-preflight-report.md) | Independent audit and resolutions |
| 01 | [Requirements](01-requirements.md) | R1–R4, scope, acceptance criteria |
| 02 | [Current State](02-current-state.md) | Code facts, probes, file-size verdicts |
| 03-01 | [Compiler checks](03-01-compiler-checks.md) | R1–R3 design |
| 03-02 | [Host runtime](03-02-host-runtime.md) | R4 design |
| 07 | [Testing Strategy](07-testing-strategy.md) | ST-01–ST-07 and commands |
| 99 | [Execution Plan](99-execution-plan.md) | Phases and task checklist |

## Quick Reference

### Key decisions

| Decision | Outcome |
|---|---|
| #283 rule | `E10030` on every raw-crossing store path when the final lowered view is backed by a statement-scoped generated owner, or by any generated owner at a parameter root (AR-02); a kept owner through a local raw pointer naming caller storage stays with #283 (AR-13); block-local and body-level reads are rejected (AR-14) |
| #284 rule | A first-hop raw binding write skips `E10024` only, for plain and `const`-mode parameters (AR-04); copy captures stay `E10402`; the `const` local `E10023` and `h.ptr.f` → #290 (AR-05) |
| #288 rule | The prefix covers a bare dereference target for `=`, compound and parenthesized stores; the RHS stays outside (AR-06) |
| #287 rule | Host `cl_trap`/`cl_panic` flush stdout first (AR-07) |

## Specialist Agents

**None** — the capability-gap check found no gap a standing specialist would close. The required reviewers already exist: `correctness-reviewer`, `memory-safety-auditor`, `semantics-reviewer` and `emission-integrity-auditor`. `amiga-platform-reviewer` is not required: no `std.amiga.*`, hosted-Amiga shim, FS-UAE gate or SDK registry path changes.

_Detection evidence: `codeops/codeops.json` routing; AGENTS.md "Phase-review dispatch"; the modification set in [03-01](03-01-compiler-checks.md) and [03-02](03-02-host-runtime.md)._

## Related Files

`compiler/src/own/expr.rs`, `compiler/src/own/place.rs`, `compiler/runtime/shim_host.c`, `compiler/tests/candidate_followups_spec_test.rs` (new), `CHANGELOG.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, `codeops/file-size-decisions.md`.
