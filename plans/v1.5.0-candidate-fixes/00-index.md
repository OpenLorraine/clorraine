# v1.5.0 Candidate Fixes Implementation Plan

> **Feature**: Fix the 15 v1.5.0 candidate issues that are in the project's control: accepted programs that emit invalid C or wrong values, two false rejections, an `ffi` binding that breaks the m68k build, `readFile` read errors, and three tooling defects
> **Status**: Done 2026-12-09 (36/37; 6.4 closes the issues after the owner confirms); preflight passed with notes ([report](00-preflight-report.md))
> **Created**: 2026-12-08
> **Implements**: none (issue-driven; scope from AR-1)
> **Release**: v1.5.0 milestone (Committed); B1 + G0 — diagnostics, false-rejection fixes, stdlib/shim, and tooling; no change to emitted C shapes, `own/` move/drop/lowering, or `ir/`
> **CodeOps Artifact Schema**: 1

## Overview

After the v1.5.0 committed scope closed (27/27), the owner asked to fix every remaining candidate
issue that is in the project's control and to document and defer the rest (AR-1, AR-2). Fifteen
issues remain. Eight are G0 gaps where an accepted program builds invalid C or computes a wrong
value, and the checker owes the report its concrete or module-local twin already gives (#224,
#229, #230, #231, #232, #233, #234, #237). Two are false rejections of valid unsafe pointer
arithmetic (#235, #236). One is an `ffi` binding to an OS call the NDK defines as a macro, which
the checker must reject (#240). One is a standard-library contract gap: `readFile` cannot tell a
read error from end of file (#66). Three are tooling defects: the gate selector skips the FS-UAE
legs for gate scripts and fixtures (#241), vbcc misses its configuration at random (#103), and an
example teaches the most expensive string spelling (#194).

Every fix stays inside the pre-IR-gate rule: diagnostics, false-rejection fixes that reach no
emitted C shape, the stdlib and runtime shims, and tools.

## Minimum-Sufficient Baseline

**Original goal:** Fix the in-control v1.5.0 candidate issues so no accepted program builds
invalid C, valid unsafe code is accepted, read errors are visible, and the gates select and run
reliably.
**Smallest viable design:** Reuse the checker's existing rules at the sites that skip them: the
initializer conversion rule for `case` labels (03-01 §Labels), the per-instance audit records for
generic parity (03-01 §Instances), the module-local name checks for imported names (03-01
§Names), the `unsafe` depth for compound pointer stores (03-01 §Unsafe), the existing `E11101`
`ffi` clash check with one more data list (03-02), a `-1` return in the existing `Read` shims
(03-03), and new patterns in the existing gate rules (03-04).
**Excluded machinery:** emitting converted `case` labels or unprefixed `ffi` prototypes (both
change emitted C; AR-3, AR-7); a `Status`-returning read API (AR-8); a full `verify` for every
gate-script change (AR-9).
**Approved complexity:** AR-6 (the `c_macros.txt` list, the existing `c_names.txt` pattern).

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 4 candidates · 1 residual limit · Effort: high→high · Independence: uniform-effort (inline fallback)
> **Freshness**: Coverage as of 2026-12-08; artifacts: issue bodies #66 #103 #194 #224 #229–#237 #240 #241, `compiler/src/codegen.rs`, `compiler/src/sema/stmt.rs`, `stdlib/std.io.clo`, `tools/gate/gate.py`

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| Product and scope | the 15 issues against AR-1 | every issue reproduced on develop 8834ef36 | — | CV-1 (#233 and #234 share one rule) | → AR-7 | high |
| Behavior and edges | `readFile` callers; partial read then error; `case` label folding | the three callers stop on `<= 0` | freestanding has no files (traps E11214) | CV-2 (error after a partial read) | → AR-8 | high |
| Technical and data | `E11101` sites; header macro data; gate rules; vbcc callers | `codegen.rs` ffi clash check; `c_names.txt`; `gate.py` RULES; six `vc` invokers (eight first counted; corrected by preflight PF-002) | vbcc's headers use prototypes, not macros | CV-3 (macro data source) | → AR-6 | medium |
| Risk and stakeholders | rejecting programs that work today | no in-tree `ffi` block binds an NDK macro name | — | CV-4 (gate cost of per-gate legs) | → AR-9 | high |

**Source note:** CV-1 → AR-7; CV-2 → AR-8; CV-3 → AR-6; CV-4 → AR-9. Residual limit: the hunt ran
inline (no `preflight-auditor` agent in this environment).

## Document Index

| #   | Document | Description |
| --- | -------- | ----------- |
| AR  | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions (audit trail) |
| 00  | [Index](00-index.md) | This document |
| 01  | [Requirements](01-requirements.md) | Requirements and scope |
| 02  | [Current State](02-current-state.md) | Reproductions and code sites |
| 03-01 | [Checker parity](03-01-checker-parity.md) | #224, #229–#237 |
| 03-02 | [Header macros](03-02-header-macros.md) | #240 |
| 03-03 | [Read errors](03-03-read-errors.md) | #66 |
| 03-04 | [Tooling](03-04-tooling.md) | #241, #103, #194 |
| 07  | [Testing Strategy](07-testing-strategy.md) | ST-1..ST-26 |
| 99  | [Execution Plan](99-execution-plan.md) | Phases and tasks |

## Quick Reference

### Key Decisions

| Decision | Outcome |
| -------- | ------- |
| `case` labels | judged as initializers of the scrutinee's type (AR-7) |
| `ffi` to a header macro | `E11101` at the declaration (AR-3, AR-6) |
| `readFile` error | `-1`; `0` is end of file (AR-8) |
| Gate scripts | each selects its own `sdk-*` target (AR-9) |
| vbcc | explicit `+/opt/amiga/bin/vc.config`, no retries (AR-10) |

## Specialist Agents

| Role | Kind | Use | AR Ref |
| ---- | ---- | --- | ------ |
| `amiga-platform-reviewer` | reviewer | phases 4 and 5 (hosted-amiga shim `Read`, FS-UAE gate rules, the A500 GUI example) | AR-14 |

No new specialist is needed: the existing reviewers (correctness, semantics, memory-safety,
emission-integrity, amiga-platform) cover every surface this plan changes.

_Detection evidence: `.opencode/agents/` holds the five reviewers named in AGENTS.md
§Phase-review dispatch; `codeops/codeops.json` routes `amiga-platform-reviewer` for
`compiler/runtime/shim_hosted_amiga*` and `docker/scripts/*`._

## Related Files

`compiler/src/sema/stmt.rs`, `compiler/src/sema/expr.rs`, `compiler/src/sema/call.rs`,
`compiler/src/sema/ops.rs`, `compiler/src/sema/mod.rs`, `compiler/src/own/expr.rs`,
`compiler/src/own/instance_check.rs`, `compiler/src/codegen.rs`,
`compiler/src/codegen/c_macros.txt` (new), `compiler/tests/c_name_integrity_impl_test.rs`,
`compiler/tests/candidate_fixes_spec_test.rs` (new), `compiler/tests/candidate_fixes_impl_test.rs`
(new), `stdlib/std.io.clo`, `compiler/runtime/shim_host.c`, `compiler/runtime/shim_hosted_amiga.c`,
`spec/appendix-stdlib.md`, `docs/c-to-clorraine.md`, `site/language/from-c.md`,
`tools/gate/gate.py`, `tools/gate/tests/`, the six vbcc invokers and the assessment template
(03-04 §vbcc), `examples/amiga/gui.clo`, `docs/known-limitations.md`,
`site/guide/known-limitations.md`, `CHANGELOG.md`.
