# Per-Instance Check Completion Implementation Plan

> **Feature**: Complete the per-instance operator, condition, path, and diagnostic checks that the concrete checker already applies
> **Status**: Planning Complete
> **Created**: 2026-12-04
> **Implements**: —
> **CodeOps Artifact Schema**: 1

## Overview

The type stage keeps a declaration accepted when an operand is a type parameter or a
member read on one; the instance decides whether the substituted type supports the
operation. A first audit already re-applies the arithmetic, bitwise, shift, and
member-path rules after monomorphization. Seven gaps remain: comparisons and unary
operators, mixed-sign numeric unification, conditions, member-read arithmetic, reads
through a local, member paths through `unsafe` and index steps, and a duplicate
diagnostic after a rejected operation.

This plan closes those seven gaps without changing the language, the specification,
or the ownership/drop contract. Each check mirrors the concrete checker's own rule at
the same site, once per site, at the first offending instance. Two small emission paths
are included because the accepted issues require them: a generic dot-call receiver and
the arithmetic type of a member-read literal. The IR gate's typed printer will later
absorb both.

## Minimum-Sufficient Baseline

**Original goal:** fix the seven accepted G0 defects (#199, #203, #212, #213, #216,
#217, #220) so each instance reports or emits what its concrete twin does.
**Smallest viable design:** extend the existing `Opaque*` records and the existing
`own/instance_check.rs` audit; reuse the concrete rule functions in `sema/ops.rs` and
the bounded origin/projection machinery already used for raw casts. No new pass, no new
diagnostic code, no new dependency.
**Excluded machinery:** a second semantic checker, a new IR pass, a new test framework,
and an origin system separate from `RawCastOperand`.
**Approved complexity:** none beyond the existing recorded-instance audit. The two
targeted emission paths are accepted as G0 exceptions by the 1.5.0 content (AR-2,
AR-14, AR-23).

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 15 candidates · 0 residual limits · Effort: high→high · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-04; artifacts issues #199/#203/#212/#213/#216/#217/#220, `compiler/src/own/instance_check.rs`, `compiler/src/sema/ops.rs`, `compiler/src/sema/call.rs`, `compiler/src/codegen/expr.rs`, `compiler/src/codegen/calls.rs`, `compiler/tests/v141_residuals_spec_test.rs`

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| C1 Product and scope | The seven accepted issues; G0 boundary; release context | All seven issue bodies and their affected files; the 1.5.0 release roadmap | No user interview beyond the accepted 1.5.0 content | AR-1, AR-2, AR-23, AR-24 | The scope is exactly the accepted G0 set; no optional additions | high |
| C2 Behavior and edges | Concrete operator rules, condition positions, first-offending-instance, diagnostic suppression | `sema/ops.rs`, `sema/mod.rs`, `sema/stmt.rs`, `own/instance_check.rs`, `spec/04`, `spec/14` | No runtime or codegen execution probe yet | AR-3, AR-4, AR-6, AR-7, AR-12, AR-13, AR-15 | The concrete checker is the oracle; the audit mirrors it | high |
| C3 Technical and data | Records, projection steps, through-local origins, generic dot calls, arithmetic emission | The existing `Opaque*` records, `resolve_projection_path`, `RawCastOperand`, `codegen/expr.rs::binary`, `sema/call.rs::check_generic_dot_call` | No new IR pass or spec change | AR-5, AR-8, AR-9, AR-10, AR-11, AR-14 | Reuse the recorded-instance audit and bounded shapes | high |
| C4 Risk and stakeholders | Rework versus G4, false positives, compile time, test strength | The 1.5.0 gate rule; the G4 typed-printer scope; the existing test harness | No benchmark or FS-UAE run needed: no runtime, ABI, or Amiga surface | AR-16, AR-17, AR-18, AR-19, AR-20, AR-21, AR-22 | Two emission paths are the only gate exception | high |

**Source note:** merged `CV-*` identifiers are not used; the 15 candidates map to AR-1..AR-24. The hunt ran inline (the `preflight-auditor` subagent is not available in this session); independence is `uniform-effort`.

## Document Index

| #   | Document | Description |
|-----|----------|-------------|
| AR  | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions and coverage map |
| 00  | [Index](00-index.md) | This document — overview and navigation |
| 01  | [Requirements](01-requirements.md) | Scope, functional and technical requirements |
| 02  | [Current State](02-current-state.md) | Existing records, audit, and gaps |
| 03-01 | [Operation Recording](03-01-operation-recording.md) | Comparison, unary, numeric, and condition records |
| 03-02 | [Path Resolution](03-02-path-resolution.md) | Projection steps, local origins, generic dot calls |
| 03-03 | [Audit and Emission](03-03-audit-and-emission.md) | Audit order, suppression, targeted emission |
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
| Paths | Add `ProjectionStep`; reuse the bounded `RawCastOperand` origin (AR-8, AR-9) |
| Dot calls | Record the resolved callee and emit it per instance (AR-10) |
| Emission | Only #203's receiver and #217's arithmetic type (AR-2, AR-14) |
| Verification | New spec suite, then `make check`, `make asan`, `make ubsan` (AR-17) |

## Specialist Agents

| Role | Kind | Use | AR Ref |
|------|------|-----|--------|
| correctness-reviewer | reviewer | Phase reviews and final gate | AR-13, AR-20 |
| semantics-reviewer | reviewer | Operator, condition, and path rule parity | AR-3, AR-4, AR-6, AR-7, AR-9 |
| emission-integrity-auditor | reviewer | #203 dot-call and #217 arithmetic emission | AR-2, AR-10, AR-11, AR-14 |
| memory-safety-auditor | reviewer | Final gate; confirm no drop/ownership change | AR-2, AR-23 |

_Detection evidence: the project dispatch table in `AGENTS.md` requires correctness plus
semantics for language-rule changes, adds the emission-integrity auditor for codegen
changes, and keeps the memory-safety auditor for the final gate. The two emission paths are
the only codegen surface; the ownership/drop stage is untouched._

## Related Files

- `compiler/src/own/instance_check.rs` — recorded-instance audits and resolvers
- `compiler/src/sema/mod.rs`, `sema/ops.rs`, `sema/expr.rs`, `sema/stmt.rs`, `sema/call.rs` — records and concrete rules
- `compiler/src/codegen/expr.rs`, `codegen/calls.rs` — two targeted emission paths
- `compiler/tests/per_instance_check_completion_spec_test.rs` — new specification suite
- `compiler/tests/per_instance_check_completion_impl_test.rs` — new implementation suite
- `docs/known-limitations.md`, `site/guide/known-limitations.md` — removed rows
