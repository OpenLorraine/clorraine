# G0 leftovers

> **Feature**: Close the eight open G0 issues with check-only changes before G1
> **Status**: Done — close-out gate passed (2026-12-12); seven issues fixed, #269 narrowed
> **Created**: 2026-12-11
> **Implements**: gh:247, gh:258, gh:260, gh:266, gh:269, gh:286, gh:290, gh:292
> **Partial issue**: #269 (shape 3 and `c.m.panic()` stay with #203); the qualified `case` label of #258 moves to #150 (AR-18)
> **Issue map**: 1.1.1, 1.2.1 → gh:286, gh:292, gh:290, gh:269 · 2.1.1, 2.2.1 → gh:260, gh:266 · 3.1.1, 3.2.1 → gh:258, gh:269 · 4.1.1, 4.2.1 → gh:247
> **CodeOps Artifact Schema**: 1

## Overview

The v1.5.0 cycle narrowed eight G0 issues to residual shapes and documented them. The owner chose to close them before G1 (AR-01): every shape a check can fix, or that emits invalid C today and can use the existing emitter, with byte-identical C for every program accepted today (AR-14). Changes land on `develop` under `CHANGELOG.md` [Unreleased] and are pushed once at the end (AR-04).

## Minimum-Sufficient Baseline

**Original goal:** close #247, #258, #260, #266, #269, #286, #290 and #292 within the G0 rules.
**Smallest viable design:** local check changes in `sema/`, the per-instance audit, the write checks, and the `ffi` collision check, plus two committed data lists derived from the pinned compilers.
**Excluded machinery:** any lowering, `ir/` or emission change; recording the imported member's type; a C compiler run inside `clc`; file splits (G1).
**Approved complexity:** None.

## Planning Coverage

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 8 candidates · 3 residual limits · Effort: high→unknown (host disclosure unavailable) · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-11; artifacts: the eight issues, their limitation rows, and the discovery probes in [02](02-current-state.md)

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | Which residual shapes each issue still has | Every shape on the eight limitation rows, reproduced on `22a7d2e9` | — | CV-01, CV-02 | AR-01 | High |
| Behavior and edges | Twins, controls, newly reachable stores | Module-local twins (#258), free forms (#269), block twins (#292), write-report controls, the #283 stopgap reach (#290) | Shapes outside the rows | CV-03, CV-04 | AR-03, AR-07 | Med |
| Technical and data | Header data, GCC built-ins, profiles | `c_names.txt`, `c_macros.txt` and their derivation; `ffi_signature`; GCC's `expected '…'` | vbcc (no built-ins) | CV-05, CV-06 | AR-08, AR-09 | Med |
| Risk and stakeholders | Pre-gate rule, compatibility, CI | Release ladder; SDK-only data checks | Physical hardware | CV-07, CV-08 | AR-14, AR-13 | High |

**Source note:** CV-01 → AR-01; CV-02 → AR-01/AR-11; CV-03 → AR-03; CV-04 → AR-07; CV-05 → AR-08; CV-06 → AR-09; CV-07 → AR-14; CV-08 → AR-08/AR-09.

## Document Index

| # | Document | Description |
|---|---|---|
| AR | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions and delegated records |
| PF | [Preflight Report](00-preflight-report.md) | Independent audit and resolutions |
| 01 | [Requirements](01-requirements.md) | R1–R8, scope, acceptance criteria |
| 02 | [Current State](02-current-state.md) | Code facts, probes, file-size verdicts |
| 03-01 | [Design](03-01-checks.md) | R1–R8 design |
| 07 | [Testing Strategy](07-testing-strategy.md) | ST-01–ST-17 and commands |
| 99 | [Execution Plan](99-execution-plan.md) | Phases and task checklist |

## Quick Reference

| Decision | Outcome |
|---|---|
| Scope | Check-only, all reachable; #269 shape 3 and `c.m.panic()` stay with #203; the qualified label stays with #150 (AR-01, AR-11, AR-18) |
| #266 | `E11101` on a signature mismatch only (AR-02, AR-09) |
| #290 | Pointee writes through a raw value on the path are accepted, including copy captures (AR-03, AR-07) |
| #258 | Judged type everywhere; recorded type unchanged; twin-parity rejections are Breaking (AR-10, AR-19) |
| Delivery | `--auto-commit`, one push at the end, close fixed issues with evidence (AR-04) |

## Specialist Agents

**None** — the capability-gap check found no gap a standing specialist would close. The required reviewers exist: `correctness-reviewer`, `memory-safety-auditor`, `semantics-reviewer` and `emission-integrity-auditor`. `amiga-platform-reviewer` is not required: no `std.amiga.*`, hosted-Amiga shim, FS-UAE gate or SDK registry path changes (phase 2 reads the hosted-Amiga headers only to derive data).

_Detection evidence: `codeops/codeops.json` routing; AGENTS.md "Phase-review dispatch"; the modification set in [03-01](03-01-checks.md)._

## Related Files

`compiler/src/own/{instance_check,expr,place}.rs`, `compiler/src/sema/{call,expr,mod}.rs`, `compiler/src/consts`, `compiler/src/codegen.rs`, `compiler/src/codegen/c_decls.txt` (new), `compiler/src/codegen/c_builtins.txt` (new), `compiler/tests/g0_leftovers_spec_test.rs` (new), `compiler/tests/c_name_integrity_impl_test.rs`, `CHANGELOG.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`.
