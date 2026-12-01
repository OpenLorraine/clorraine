# Front-End Limits and Checks Implementation Plan

> **Feature**: Bound the front end and enforce its checks on every route:
> - no source nesting crashes `clc`, `clorraine`, or the language server;
> - polymorphic recursion, speculative parsing, and instantiated type size cannot hang them;
> - unannotated out-of-range decimal literals are E10202;
> - field moves out of temporaries enter the spec;
> - `embed` is marked staged with its own diagnostic.
>
> **Status**: Done (2026-12-01; commits 26368877, a67b3373, 0369f7dd, a7c444c8, c6d34bcd, 06916094)
> **Created**: 2026-12-01
> **Implements**: none (standalone plan; no RD) — remediation R4, theme #43; closes DEF-590 (#62), DEF-591 (#63), DEF-601 (#73), and the R4 items of #89 (ASM-WS1-003) and #90 (ASM-WS2-002)
> **CodeOps Artifact Schema**: 1

## Overview

The independent assessment found that small inputs can crash or hang the compiler's front end, and
that it accepts some programs the spec rejects. Five findings are in scope:
- **Critical:** moderately deep nesting overflows the stack of `clc` and of the language server, which
  runs the same analysis on every keystroke.
- **Critical:** polymorphic recursion with explicit type arguments hangs it.
- **Major:** an unannotated decimal literal above `i32` silently wraps.
- **Minor:** field moves out of temporaries are accepted against the spec's wording.
- **Minor:** chapter 13 (`embed`) reads stable while the compiler rejects every `embed`.

The coverage hunt showed that the parser itself overflows, so the depth bound lives in the parser and
covers every route. The preflight showed three more things:
- a running counter cannot bound left-nested trees, so the parser also bounds tree height;
- speculative parsing and the borrow predicates are exponential, so both are fixed;
- instantiated types blow up in the type stage before any collector runs, so the caps apply there
  too.

The field-move finding is closed by a spec ruling. About 430 test uses pin the accepted behavior, and
it is sound; its late release is recorded as a known limitation.

## Minimum-Sufficient Baseline

**Original goal:** Bound the front end and enforce its checks on every route (theme #43): fix the five
findings so that each closes its whole failure class, not only its reproducer.

**Smallest viable design** (no new subsystem):
- **Parser:** height and descent bounds, plus a memo of failed speculative attempts, in the existing
  parser; one large-stack thread helper (03-01).
- **Instantiation:** a containment check in the existing call checker; caps where instantiated types
  are built and in the existing collectors; a per-query memo in the existing borrow predicates
  (03-02).
- **Literals:** a radix on the existing literal node and a scoped deferred fit check in the existing
  checker (03-03).
- **Field moves:** spec text (03-04).
- **`embed`:** a staged diagnostic from the existing constant folder (03-05).

**Excluded machinery:**
- iterative rewrites of the recursive stages (the #147 track; AR-2);
- a new instantiation algorithm (AR-13);
- implementing `embed` (AR-5, #158);
- the ownership loop fixpoint (#156, AR-30);
- a statement-end release of a field-move remainder (#157, AR-29).

**Approved complexity:** none.

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 36 candidates (merged into 12 register rows, AR-8..AR-19; 1 sibling defect filed as #155) · 5 residual limits · Effort: C1–C3 high→high, C4 xhigh→xhigh · Independence: mixed-effort (general agents in the preflight-auditor role; the catalog auditor is not in this host's dispatch list)
> **Freshness**: Coverage as of 2026-12-01; artifacts: this register (AR-1..AR-7), issues #43, #62, #63, #73, #89, #90, HEAD dd51e13e. The preflight ([00-preflight-report.md](00-preflight-report.md), e55cc689) added AR-27..AR-30 and filed #156–#159.

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| C1 Product and scope | Scope, spec status, registry text, docs | Spec ch. 01/03/04/13/14, `spec/README.md`, `check.sh`, goldens, compile-fail harness, issues, CHANGELOG, known limitations; probes (nesting, type depth, literal positions, field moves) | LSP over stdio; Windows | 9 → AR-8, AR-9, AR-10, AR-11, AR-14, AR-16, AR-18, AR-19; #155 | Type-depth timing (400 levels: 27 s) | high |
| C2 Behavior and edges | Parser recursion, failure state, literal edges, instantiation, move shapes, `embed` positions | Parser, AST, analysis/driver/LSP routes, sema literal and call paths, `own/generics.rs`, harness; probes with gdb, ASan, three C compilers | Windows; per-stage stack at the limit (plan task) | 9 → AR-8, AR-9, AR-11, AR-12, AR-13, AR-14, AR-15, AR-16, AR-18, AR-19 | vbcc rejects >128 nested blocks (AR-19) | high |
| C3 Technical and data | Stage locations, registry, goldens, naming | Entry points, LSP walkers, `sema/call.rs`, `own/generics.rs`, `sema/ops.rs`, `consts`, spec registry, spec tests; probes incl. gdb on three hangs | Windows frame sizes; corpus scan for field moves (plan task) | 11 → AR-8, AR-9, AR-12, AR-13, AR-14, AR-15, AR-16, AR-17, AR-18 | Hang located in `collect_ir_instances`/`collect_struct_instances` | high |
| C4 Risk and stakeholders | DoS by depth/instantiation, compatibility, stack cost, docs | Routes, parser, instantiation, literals, stdlib/examples/fuzz/docs scans; ten bounded probes with gdb | Windows; `make bench-compile`; LSP end to end | 7 → AR-8, AR-10, AR-12, AR-13, AR-14, AR-19 | `stdlib/std.iff.clo:324` `u32(2166136261)` | high |

**Residual limits:**
- No Windows run; AR-7 makes it a plan task.
- The per-stage stack cost at the limit was not yet measured; AR-12 makes it a plan task, measured
  before wiring (03-01).
- The LSP was not exercised over stdio; ST-14 and ST-60 cover it.
- `make bench-compile` was not run.

**Source note:** each register row's coverage-hunt sources:
- AR-8 ← C1 CV-003, C2 CV-001, C3 CV-001/CV-002, C4 CV-001
- AR-9 ← C2 CV-001, C3 CV-003, C4 CV-006
- AR-10 ← C1 CV-004, C4 CV-004
- AR-11 ← C1 CV-007, C2 CV-002
- AR-12 ← C2 CV-003, C3 CV-004, C4 CV-005
- AR-13 ← C2 CV-007, C3 CV-005/CV-006, C4 CV-003
- AR-14 ← C1 CV-005, C2 CV-005/CV-006, C3 CV-007, C4 CV-002
- AR-15 ← C2 CV-005, C3 CV-007
- AR-16 ← C1 CV-006, C2 CV-008, C3 CV-009
- AR-17 ← C3 CV-008
- AR-18 ← C1 CV-001/CV-002, C2 CV-009, C3 CV-010/CV-011
- AR-19 ← C1 CV-008/CV-009, C2 CV-004, C4 CV-007

No Discovery keys (chat only).

## Document Index

| # | Document | Description |
|---|---|---|
| AR | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions (AR-1..AR-30) |
| PF | [Preflight Report](00-preflight-report.md) | Preflight findings PF-001..PF-028 and their resolutions |
| 00 | [Index](00-index.md) | This document |
| 01 | [Requirements](01-requirements.md) | FR-1..FR-9, scope, acceptance |
| 02 | [Current State](02-current-state.md) | Routes, files, the five gaps as measured |
| 03-01 | [Nesting limits](03-01-nesting-limits.md) | Height and descent bounds, speculation memo, E20009, large-stack thread |
| 03-02 | [Generic recursion](03-02-generic-recursion.md) | Explicit containment check, type-stage and collector caps, borrow-predicate memo |
| 03-03 | [Literals](03-03-literals.md) | Radix, scoped deferred default fit check |
| 03-04 | [Field moves out of temporaries](03-04-temporary-field-moves.md) | Spec ruling, pins, known limitations |
| 03-05 | [`embed` staged](03-05-embed-staged.md) | Staged status, E90006 in spec/04's constant contexts |
| 03-06 | [Docs and gates](03-06-docs-and-gates.md) | Docs, gates, reviews, close-out |
| 07 | [Testing Strategy](07-testing-strategy.md) | ST-1..ST-74 (ST-61 unused) |
| 99 | [Execution Plan](99-execution-plan.md) | 6 phases, 40 tasks |

## Quick Reference

### Key Decisions

| Decision | Outcome |
|---|---|
| Depth bound | In the parser, on every route. Node height plus descent depth, 1,024 levels (one per source nesting level, parentheses included); written types 64 levels; E20009 once per file, even while speculating (AR-8..AR-11, AR-22, AR-23; PF-001..PF-005) |
| Speculation | Each speculative site is attempted at most once (PF-002) |
| Stack | One helper in the three binary entry points; thread named `main`; size = largest stack at the limit × 4, measured before wiring (AR-12, AR-24; PF-017, PF-019) |
| Polymorphic recursion | Explicit containment check; depth (96), type-size, and count caps in the type stage and every collector; E10305; memoized borrow predicates (AR-13, AR-25, AR-27; PF-007..PF-009) |
| Literals | Radix on the node; E10202 where a decimal keeps its `i32` default; entries cleared by any later integer typing and scoped per full expression (AR-14, AR-15, AR-26; PF-010, PF-011) |
| Field moves out of temporaries | Admitted by spec ruling; the remainder's late release is a known limitation, #157 (AR-20, AR-29) |
| `embed` | Chapter staged; E90006 in spec/04's constant contexts; E10213 elsewhere, including a local `const` and a module `let` (AR-18, AR-28) |
| Out of scope | Nested-loop cost (#156) and inferred statement chains (#159), as known limitations (AR-30) |

## Specialist Agents

**None** — the capability-gap check found no gap that a standing specialist would close.

_Detection evidence:_
- The changes are parser, type-checker, borrow-predicate, ownership-collector, spec, and test work.
  The existing reviewers in AGENTS.md's dispatch cover them (correctness, semantics, memory-safety,
  emission-integrity; `.opencode/agents/`).
- No Amiga surface is touched, so `amiga-platform-reviewer` does not apply.
- The installer-integrity candidate from the 2026-12-01 specialist check concerns `tools/setup/`,
  which this plan does not touch.

## Related Files

- **`compiler/src/`:** `parse/`, `analysis.rs`, `stack.rs` (new), `main.rs`, `clorraine_main.rs`,
  `lsp_main.rs`, `token.rs`, `lex/`, `ast/expr.rs`, `sema/` (`expr.rs`, `ops.rs`, `call.rs`,
  `stmt.rs`, `items.rs`), `types/mod.rs`, `borrow.rs`, `own/generics.rs`, `own.rs`, `consts/mod.rs`
- **`compiler/tests/`:**
  - new: `front_end_limits_spec_test.rs`, `front_end_limits_impl_test.rs`;
  - changed: `lsp_spec_test.rs`, `compile_fail_spec_test.rs`, `stage_spec_test.rs`,
    `dx_tooling_impl_test.rs`, `def_strict_build_integrity_{spec,impl}_test.rs`
- **`spec/`:** `README.md`, `01-lexical.md` (§12 table), `03-ownership.md`, `04-expressions.md`,
  `07-structs.md`, `13-data-inclusion.md`, `14-diagnostics.md`, `16-borrow-rules.md`,
  `decisions.md`; three new goldens under `tests/compile-fail/`
- **Docs:** `CHANGELOG.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`
