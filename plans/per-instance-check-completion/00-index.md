# Per-Instance Check Completion Implementation Plan

> **Feature**: Complete the per-instance operator, condition, path, and diagnostic checks that the concrete checker already applies
> **Status**: Complete (executed 2026-12-06/07; close-out gate passed)
> **Created**: 2026-12-04
> **Implements**: gh:212, gh:213, gh:216, gh:220
> **CodeOps Artifact Schema**: 1

## Overview

The type stage keeps a declaration accepted when an operand is a type parameter or a
member read on one; the instance decides whether the substituted type supports the
operation. A first audit already re-applies the arithmetic, bitwise, shift, and
member-path rules after monomorphization. Seven gaps remain: comparisons and unary
operators, mixed-sign numeric unification, conditions, member-read arithmetic, reads
through a local, member paths through `unsafe` and index steps, and a duplicate
diagnostic after a rejected operation.

This plan delivers the G0 diagnostic and path-checking work across those seven
issues. Each check mirrors the concrete rule once per site. The three
accepted-path follow-ups for #199, #203, and #217 are tracked after #147 G4
(AR-25–AR-27).

## Minimum-Sufficient Baseline

**Goal:** diagnose invalid instances and correct the indexed member check in G0;
retain the documented limitations for the three post-G4 follow-ups.
**Smallest viable design:** extend the existing `Opaque*` records and the existing
`own/instance_check.rs` audit; reuse the concrete rule functions in `sema/ops.rs` and
the bounded projection machinery. No new pass, no new
diagnostic code, no new dependency.
**Excluded machinery:** a second semantic checker, a new IR pass, a new test framework,
and data-flow analysis for local provenance.
**Approved complexity:** extend the existing recorded-instance audit (AR-2, AR-14).

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 15 candidates · 0 residual limits · Effort: high→high · Independence: uniform-effort
> **Freshness**: The initial coverage below was rechecked on 2026-12-05 against issue bodies, concrete-twin compiler and strict-C probes, and the confirmed split. AR-25–AR-27 name the three limits outside G0.

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| C1 Product and scope | Issues, release gate, confirmed deferrals | Seven issue bodies and both roadmaps | Post-G4 implementation design | AR-1, AR-2, AR-23–AR-27 | Keep all three partially fixed issues open | high |
| C2 Behavior and edges | Operators, conditions, paths, suppression | Frozen rules; concrete and generic host probes | Accepted-path limitations outside G0 | AR-3, AR-4, AR-6, AR-7, AR-9, AR-12, AR-13, AR-15 | Use the concrete twins as the oracle | high |
| C3 Technical and data | Records, paths, local origins, call lookup | `Opaque*`, `RawCastOperand`, `instance_check`, `sema/call`, instance discovery and C emission | Deferred type propagation machinery | AR-5, AR-8, AR-9, AR-10, AR-11, AR-14 | Changes stay in sema and the existing diagnostic audit | high |
| C4 Risk and stakeholders | Rework, false positives, gate evidence | Release boundary, baseline probes, test harness, phase gates | No implementation evidence yet | AR-16–AR-23, AR-25–AR-27 | Run the full gate before phase closure | high |

**Source note:** merged `CV-*` identifiers are not used; the 15 candidates map to AR-1..AR-24. The hunt ran inline (the `preflight-auditor` subagent is not available in this session); independence is `uniform-effort`.

## Document Index

| #   | Document | Description |
|-----|----------|-------------|
| AR  | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions and coverage map |
| 00  | [Index](00-index.md) | This document — overview and navigation |
| 01  | [Requirements](01-requirements.md) | Scope, functional and technical requirements |
| 02  | [Current State](02-current-state.md) | Existing records, audit, and gaps |
| 03-01 | [Operation Recording](03-01-operation-recording.md) | Comparison, unary, numeric, and condition records |
| 03-02 | [Path Resolution](03-02-path-resolution.md) | Projection steps, local origins, dot-call diagnostics |
| 03-03 | [Audit and Diagnostics](03-03-audit-and-emission.md) | Audit order, numeric checks, suppression |
| 05  | [Findings](05-findings.md) | Phase review records and close-out |
| 07  | [Testing Strategy](07-testing-strategy.md) | Specification cases and verification |
| 99  | [Execution Plan](99-execution-plan.md) | Phases, tasks, and progress |

## Quick Reference

### Usage Examples

A generic comparison is accepted at the declaration and judged at each instance:

```clo
struct S { v: i32; }
func eq<T>(x: T): bool { return x == 1; }

func main(): i32 {
    // eq(S { v: 1 }) reports E10222: operator '==' is not defined for 'S'.
    // eq<i32>(1) is accepted.
    return 0;
}
```

A member read through a local carries its origin:

```clo
struct W<T> { v: T; }
func g<U>(c: U): i32 {
    let d = c.v;
    return d.v; // the instance resolves d's origin, then the member
}
```

### Key Decisions

| Decision | Outcome |
|----------|---------|
| Diagnostics | Reuse E10200, E10212, E10218, E10222, E10600; no new code (AR-3) |
| Operators | Comparisons and unary `-`/`~`; `!` remains E10218 (AR-4) |
| Numeric rule | Reuse `unify_numeric` and `integer_result` per instance (AR-6) |
| Conditions | New `OpaqueCondition` at the existing condition positions (AR-7) |
| Paths | Add `ProjectionStep`; record the initializer's projection identity for local diagnostics (AR-8, AR-9, PF-001) |
| Dot calls | Diagnose missing/non-callable members; defer valid dispatch (AR-10, AR-26) |
| Emission | Use the existing emitter after correcting a false path rejection (AR-2, AR-14) |
| Verification | Bounded spec runs, full phase/final `make verify`, final `make asan` (AR-17) |

## Specialist Agents

| Role | Kind | Use | AR Ref |
|------|------|-----|--------|
| correctness-reviewer | reviewer | Phase reviews and final gate | AR-13, AR-20 |
| semantics-reviewer | reviewer | Operator, condition, and path rule parity | AR-3, AR-4, AR-6, AR-7, AR-9 |

_Detection evidence: the changes affect compiler diagnostics and concrete-rule parity.
The repository already has the required correctness and semantics reviewers._

## Related Files

- `compiler/src/own/instance_check.rs` — recorded-instance audits and resolvers
- `compiler/src/sema/mod.rs`, `sema/ops.rs`, `sema/expr.rs`, `sema/stmt.rs`, `sema/call.rs` — records and concrete rules
- `compiler/tests/per_instance_check_completion_spec_test.rs` — new specification suite
- `compiler/src/sema/` and `compiler/src/own/` — internal tests beside the code
- `docs/known-limitations.md`, `site/guide/known-limitations.md` — fixed and remaining cases
