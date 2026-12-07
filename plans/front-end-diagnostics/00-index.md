# Front-End Diagnostics Implementation Plan

> **Feature**: Fix the v1.5.0 B1 front-end defects where the checker accepts what it should reject, cascades, or rejects a valid program
> **Status**: Planning Complete
> **Created**: 2026-12-07
> **Implements**: gh:215, gh:219, gh:222, gh:167, gh:228, gh:172, gh:176, gh:177, gh:193, gh:225, gh:226, gh:227
> **CodeOps Artifact Schema**: 1

## Overview

v1.5.0 B1 front-end work (`plans/v1.5.0-release/00-index.md`). Twelve issues where the concrete
checker, the specification, and the per-instance audit disagree: type names used as values (#215),
operator cascades (#222), negated hex literals beside a float (#219), duplicate `case` and `default`
labels (#167, #228; new codes `E10229`, `E10230`), `sizeof` operands in extents (#176), a false
`E10205` (#177), recursion through intrinsics and enum members (#193, stack part), too-large types
that are never written (#172), and three per-instance parity gaps (#225 narrowed, #226, #227).
#159 moved to B2/R14 (AR-4); #224 stays with G4.

## Minimum-Sufficient Baseline

**Goal:** reject each defect once, with the concrete twin's code and site, and accept the valid
programs; no emitted-C change for any program accepted today (AR-5).
**Smallest viable design:** extend the existing checks in `sema/`, the folder's dependency walker,
and the existing diagnostic audit in `own/instance_check.rs`; two new spec codes. No new pass, no
new harness, no instance-to-call link; two fields on `OpaqueArithmetic` and one sema
site record for generic-body sizes in the existing `opaque_*` pattern (preflight PF-002).
**Excluded machinery:** an explicit-stack folder; shared folder caches (the #193 time cost, B2);
per-instance switch-label checks (#229); emitter changes.
**Approved complexity:** none beyond the baseline.

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 27 candidates · 4 residual limits · Effort: high/xhigh→unavailable · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-07; artifacts: the register (AR-1–AR-22 as drafted), issue bodies #167, #172, #176, #177, #193, #215, #219, #222, #224–#227, HEAD `target/debug/clc`

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| C1 Product and scope | Scope, issues, release records | Issue bodies, release index, roadmap, limitations rows | — | 6 | Qualified names, count pins, issue closure; #228 found and filed | high |
| C2 Behavior and edges | Concrete/generic parity, spec-test pins | ~90 HEAD probes, v1.4.1 and G0 spec suites | #193 shapes (C3); m68k builds | 11 | Three spec-test conflicts went to the user (AR-14, AR-25, AR-30 kept the pin); #229 filed | high |
| C3 Technical and data | Folder, walker, records, mono links | `consts/`, `types/`, `ir/mono.rs`, `own/generics.rs`, `sema/mod.rs`; chain timings | Stack depth inferred from code | 6 | #193 split into stack and time (AR-24); AR-10 site | high |
| C4 Risk and stakeholders | Compatibility, cost, release, freestanding | 102-file HEAD sweep, stdlib generics, fuzz templates, release surfaces | m68k GCC for near-limit globals | 4 | No in-tree accepted program hits a newly rejected shape; emission check (AR-39) | medium |

**Source note:** the CV-to-AR mapping is in the register's coverage map. Residual limits: #229, the
near-limit toolchain cases, the #193 time and enum→enum remainder, #224.

## Document Index

| #   | Document | Description |
|-----|----------|-------------|
| AR  | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions (AR-1–AR-39) and coverage map |
| 00  | [Index](00-index.md) | This document |
| 01  | [Requirements](01-requirements.md) | R1–R13, scope, acceptance |
| 02  | [Current State](02-current-state.md) | Existing checks and the gaps per issue |
| 03-01 | [Concrete Checks](03-01-concrete-checks.md) | #215, #222, #219, #167, #228, spec |
| 03-02 | [Constants and Sizes](03-02-constants-and-sizes.md) | #176, #177, #193, #172 |
| 03-03 | [Instance Parity](03-03-instance-parity.md) | #225, #226, #227 |
| 07  | [Testing Strategy](07-testing-strategy.md) | ST-1–ST-59 and verification |
| 99  | [Execution Plan](99-execution-plan.md) | Phases, tasks, progress |
| PF  | [Preflight Report](00-preflight-report.md) | Post-creation audit: PF-001–PF-010 and resolutions |

`05-findings.md` is created at the first phase review.

## Quick Reference

### Usage Examples

```clo
struct W { v: i32; }
func f(n: i32): i32 {
    let y = W;               // E10219 'W' is not declared
    switch (n) {
        case 8: return 1;
        case 4 * 2: return 2; // E10229 duplicate case value 8
        default: return 0;
    }
}
```

### Key Decisions

| Decision | Outcome |
|----------|---------|
| Scope | Twelve issues; #159 to B2; #225 narrowed (AR-1, AR-4, AR-14, AR-23, AR-24) |
| New codes | `E10229 duplicate case value {value}`, `E10230 duplicate default label` (AR-2, AR-23) |
| Type names as values | `E10219` with the spec template; `Color.len()` keeps `E10200` (AR-6, AR-30) |
| Operators | All six integer-only operators return unknown after `E10222`; G0 shift pins updated (AR-7, AR-25) |
| #172 generic site | Once at the literal or written type in the body, naming the instance; sema site record (AR-10, PF-002) |
| #193 | Stack only; time and enum→enum to B2/R14 (AR-24) |
| Boundary | No `codegen/`, `ir/`, or `own/` move/drop/lowering change; emission check (AR-5, AR-39) |
| Verification | `make gate` per phase; close-out `make gate` + `make asan` + emission check (AR-18) |

## Specialist Agents

| Role | Kind | Use | AR Ref |
|------|------|-----|--------|
| correctness-reviewer | reviewer | Every phase review and the close-out | AR-18 |
| semantics-reviewer | reviewer | Language-rule parity and the spec wording | AR-2, AR-6, AR-7, AR-14, AR-23 |

_Detection evidence: the plan changes compiler diagnostics, one spec chapter pair, and the
constant folder. No `std.amiga.*`, shim, FS-UAE, or SDK registry path changes, so the
amiga-platform reviewer is not needed; no emission, ownership, or IR change, so the memory-safety
and emission-integrity auditors are replaced by the AR-39 emission check. Specialist check: None —
the existing reviewers cover every surface._

## Related Files

- `compiler/src/sema/{expr,ops,stmt,items,mod}.rs`, `compiler/src/consts/{mod,deps}.rs`,
  `compiler/src/own/instance_check.rs`
- `spec/05-statements.md`, `spec/14-diagnostics.md`, `spec/tests/compile-fail/`
- `compiler/tests/front_end_diagnostics_{spec,impl}_test.rs` (new),
  `compiler/tests/per_instance_check_completion_spec_test.rs` (AR-25)
- `docs/known-limitations.md`, `site/guide/known-limitations.md`, `CHANGELOG.md`
