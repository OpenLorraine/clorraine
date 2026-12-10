# B1 + G0 Completion Implementation Plan

> **Feature**: Empty the B1 and G0 columns of the delivery board: the remaining checker gaps that accept programs whose C does not build, the small B1 fixes and tooling, the runtime and standard-library defects, and the Amiga shim minors from the independent assessment
> **Status**: Done (2026-12-10): 40/40; close-out review passed and close-out `make gate` (asan, verify, site-check) passed; preflight passed with notes (2026-12-09, [report](00-preflight-report.md))
> **Created**: 2026-12-09
> **Implements**: none (issue-driven; scope from AR-1)
> **Release**: decided after this cycle (the owner: implement as much as possible, then decide)
> **CodeOps Artifact Schema**: 1

## Overview

The v1.5.0 committed scope is done. The owner asked to implement every remaining in-control B1
and G0 item before going further (AR-1). Eight G0 issues accept programs whose C does not build or
miss a report their module-local twin gives (#258, #244, #246, #247, #248, #249, #250, #252). Four
B1 issues are small fixes (#126, #127, #105, #39), two are tooling (#257, #251). The rest are
runtime, standard-library, and Amiga shim defects from the independent assessment (#92's WS5-015,
WS5-019, WS5-020, WS5-021; #93's WS6-003, WS6-005; #88's WS0-001), #256, and #107.

## Minimum-Sufficient Baseline

**Original goal:** No accepted program in these shapes builds invalid C; the B1 runtime, tooling,
and Amiga defects are fixed; the pre-IR-gate rule holds (AR-24).
**Smallest viable design:** Reuse the checker's existing rules and data: a judgment-only lookup
feeding the twin's existing checks for imported enum members and bindings inferred from them
(AR-25), the per-instance audit and its opaque-operand record (#247, #246), the existing `E11101`
check with the existing per-profile list (AR-23), the existing assert/panic lowering (AR-18,
AR-45), the existing read walk for store indexes (AR-44), the existing `***Break` helpers where a
wait can reach them (AR-15), and local shim fixes per the AmigaOS autodocs (AR-40).
**Excluded machinery:** a new gate or harness (AR-7, AR-41), a new diagnostic code (AR-16), typing
imported enum members for emission (AR-3), a `breakRequested()` API (AR-15), a requester rewrite
(AR-15), a second name list (AR-23).
**Approved complexity:** AR-23 (the existing `c_macros.txt` grows to object-like macros, with an
alias filter and an exact-match check; measured cost ~8,200 lines / ~285 KB / ~50 compiler lines,
reconfirmed by the owner in preflight). **Owner pre-gate exceptions:** AR-18 (the #126 `own/`
route and one `emit_call` receiver guard), AR-44 (the #127 read walk, contingent on ST-29).

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 28 candidates · 4 residual limits · Effort: high/xhigh→high/xhigh · Independence: uniform-effort (generic agents carrying the preflight-auditor packet)
> **Freshness**: Coverage as of 2026-12-09; see the register's Coverage Map for artifacts and the source note

| Cluster | Area | Candidates | Notes / limit | Confidence |
|---------|------|------------|---------------|------------|
| C1 Product and scope | every G0/B1 item reproduced | 11 | #39 upstream facts unverified | high |
| C2 Behavior and edges | shims, stdlib, waits, OOM, seek | 11 | no FS-UAE runs | high |
| C3 Technical and data | fix sites, emission effect, data | 10 | vbcc `-dM` not measured | high |
| C4 Risk and stakeholders | release rule, gate cost, goldens, spec | 5 | hosted-amiga-13 size deltas unmeasured | high |

## Document Index

| #   | Document | Description |
| --- | -------- | ----------- |
| AR  | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions and the coverage map |
| 00  | [Index](00-index.md) | This document |
| 01  | [Requirements](01-requirements.md) | Requirements and scope |
| 02  | [Current State](02-current-state.md) | Reproductions and code sites |
| 03-01 | [G0 checker gaps](03-01-g0-checker.md) | #258, #244, #246, #247, #248, #249, #250, #252 |
| 03-02 | [B1 fixes and tooling](03-02-b1-tooling.md) | #126, #127, #39, #257, #251, WS0-001 |
| 03-03 | [Runtime, stdlib, spec](03-03-runtime-stdlib.md) | WS5-021, WS6-003 (host, freestanding), spec rows |
| 03-04 | [Amiga shims](03-04-amiga-shims.md) | #105, #256, WS6-003 and WS5-021 Amiga halves, WS5-015, WS5-019, WS5-020, #107 |
| 07  | [Testing Strategy](07-testing-strategy.md) | ST-1..ST-30 |
| 99  | [Execution Plan](99-execution-plan.md) | Phases and tasks |
| PF  | [Preflight Report](00-preflight-report.md) | 37 findings, resolutions, owner rulings |

## Quick Reference

| Decision | Outcome |
|---|---|
| Imported enum member | judged with the enum type at every twin site, and through inferred bindings; emission unchanged; `case lib.Color.blue:` keeps `E10224` (AR-3, AR-25, AR-42) |
| `switch` scrutinee | integer, enum, or `bool` only; `E10222` otherwise (AR-16) |
| `ffi` macro/keyword names | `E11101`; object-like `-dM` macros join `c_macros.txt` (AR-4, AR-23) |
| Ctrl-C | the shipped `***Break` exit, extended to audio, device, and `delayTicks` waits; requesters, the alert, clipboard, sockets stay unbreakable (AR-15 narrowed) |
| ASL save mode | `ASLFR_Flags1 = FRF_DOSAVEMODE` on 2.04+; no `null` contract (AR-21 reopened) |
| #126 / #127 | dot calls as the free forms plus the `emit_call` receiver guard (AR-18); the read walk on every store index (AR-44) |
| Non-finite floats | `nan`, `inf`, `-inf` (AR-6) |
| `openDisplay` | default position; three goldens recaptured (AR-9, AR-20) |

## Specialist Agents

| Role | Kind | Use | AR Ref |
| ---- | ---- | --- | ------ |
| `amiga-platform-reviewer` | reviewer | phase 4 (every hosted-amiga shim and `std.amiga.*` change, the goldens) and close-out | AGENTS.md §CodeOps dispatch |
| `emission-integrity-auditor` | auditor | phases 1 and 2 (codegen `E11101` check, the #126 route and guard, the #127 walk) and close-out (ST-29) | AR-18, AR-24, AR-44 |
| `memory-safety-auditor` | auditor | phases 1–4 and close-out (AGENTS.md: with every codegen, `own/`, and shim change) | AR-19 |

Specialist check: None new — the five existing reviewers (correctness, semantics, memory-safety,
emission-integrity, amiga-platform under `.opencode/agents/`) cover every surface this plan changes.

## Related Files

`compiler/src/sema/{expr,ops,stmt,call,mod}.rs`, `compiler/src/own/instance_check.rs`,
`compiler/src/own/{statements,call,expr}.rs` (#126, #127), `compiler/src/codegen.rs`,
`compiler/src/codegen/function.rs` (the `emit_call` guard), `compiler/src/codegen/{c_macros,c_names}.txt`,
`compiler/runtime/shim_{host,freestanding,hosted_amiga*}.c`, `stdlib/std.{mem,amiga.*}.clo`,
`spec/{04-expressions,appendix-amiga,appendix-stdlib}.md`, `tools/gate/`, `tools/perf/flag_audit.py`,
`site/project/{credits,licensing}.md`, `site/.vitepress/config.ts`,
`docker/scripts/a500-{boing,assets,text}-smoke.sh` (crop geometry), `docker/scripts/a600-addons-smoke.sh`,
the goldens in `docs/amiga-sdk/` and `site/public/screenshots/a500-{boing,assets,text}.webp`,
`docs/known-limitations.md`, `site/guide/known-limitations.md`, `CHANGELOG.md`, the new tests
`compiler/tests/b1_g0_completion_{spec,impl}_test.rs`, and the pins updated as intended changes in
`compiler/tests/{c_name_integrity,candidate_fixes,amiga_fault_cleanup,amiga_crash_safety,amiga_workbench,amiga_protocol,amiga_optional}_impl_test.rs`.
