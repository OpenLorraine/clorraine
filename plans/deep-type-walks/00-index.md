# Deep Type Walks Implementation Plan

> **Feature**: Make every recursive question the compiler asks about a type exact at any depth, linear in the type's size, and bounded in stack, through one type-facts engine and size-bounded drop emission
> **Status**: Done (all 60 tasks; Phases 1-7 committed and pushed, c350970f..4dbfe53a; `make verify` passed; issues closed with the owner's approval; see [99-execution-plan.md](99-execution-plan.md))
> **Created**: 2026-12-02
> **Implements**: none (standalone plan; no RD) — closes issues #161, #162, #168, #170, #171, #172, #173, and #174
> **CodeOps Artifact Schema**: 1

## Overview

The compiler answers questions such as "does this type copy or move?", "how big is it?", "does it
reach a volatile overlay?", and "can a store through it read the old value?" with about twenty
separate recursive walks over the type. Most of them stop after 32 levels and then guess. Several
guesses are unsafe: past the cutoff a struct holding a `String` is treated as copyable, so the
emitted C leaks it or frees it twice (#161), and a `volatile` field deep inside a `Box` element is
accepted. Some walks have no memo, so they double their work per level (#162, and wide or
"diamond" struct types). Some have no bound at all, so an ordinary binary tree hangs the compiler
(#168), a growing generic struct hangs it, and a long by-value struct cycle crashes it. `sizeof` in
an array extent depends on declaration order (#170).

This plan replaces the walks with one type-facts engine: sizes are folded inside the type-table
build in dependency order, and every reachability question is answered from per-declaration
summaries computed once, iteratively, by a worklist. Each fact keeps the exact leaf rules of the
walk it replaces, so emitted C is unchanged for every existing program apart from the intended
changes listed in [01 §Compatibility](01-requirements.md#compatibility). Drops whose inline
expansion would be large are emitted through per-type helpers, so emitted C is linear in the
type's size, and the emitter's struct order becomes linear (#171). Spec rulings add diagnostics for
a struct that contains itself by value (E10228) and a type larger than 2^31 − 1 bytes (E11202).

The owner asked for a thorough plan over a quick one and moved the v1.4.0 release after it.

## Minimum-Sufficient Baseline

**Original goal:** a struct nested deeper than 32 levels that holds an owned value must move, drop,
and copy as the spec says (issue #161).
**Smallest viable design:** remove the 32-level cutoff from `TypeTable::duplicable_at` and memoize
it. The coverage hunt showed that this alone leaves the compiler wrong, exponential, or unbounded in
about twenty sibling walks, and that a memo per walk caches wrong answers inside cycles (AR-5,
AR-6).
**Excluded machinery:** drop helpers for every struct (rejected, AR-7); a declaration-chain depth
limit (rejected, AR-15); a cap kept for generic growth (rejected, AR-6).
**Approved complexity:** AR-6 (the type-facts engine), AR-7 (drop helpers above a threshold); both
approved by the owner after an independent challenger's endorse-with-changes verdict. The preflight
refined their mechanisms (substitution-aware by-value edges, `(fact, parameter)` dependencies,
report-time witnesses, a worklist fixpoint, the drop cost computed in the emitter) without adding
machinery beyond them; the owner added the struct order to the scope (AR-29).

## Planning Coverage

> **Coverage**: 12/12 clusters · 12/12 categories · 63 candidates · 6 residual limits · Effort: high/xhigh→unavailable (fail-open) · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-02; artifacts: the ambiguity register, the scope packet, a 75-walk inventory

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| C1 | Feature gaps | 72 recursive type walks; DAG, chain, array and generic probes | m68k on deep member paths | 6 | four unguarded own/codegen walks; cycle crash | high |
| C2 | Scope | register vs owner instruction; walk scan; probes | hotspots (no `perf`) | 7 | diamonds exponential; drop C size; cap of 8 | high |
| C3 | UX & presentation | diagnostics, counts, spans, CHANGELOG, known limitations | host profile only | 5 | deep overlay accepted at 40 | high |
| C4 | Behavioral gaps | termination, memo correctness, extreme depth | post-fix behavior | 7 | generic growth defeats a visiting set | high |
| C5 | Edge cases | cycles, trees, DAGs, arrays, enums, sizes, long chains | post-fix timings | 9 | binary tree hang (#168) | high |
| C6 | Integration points | stage agreement, LSP, profiles, toolchains | target runs | 7 | `borrow` signature change; endless drop emission | high |
| C7 | Technical unknowns | termination, memo lifetime, stack, emission cost | frame sizes | 6 | polymorphic hang (gdb) | high |
| C8 | Data & state | memo ownership, build order, determinism | post-fix cost | 4 | `sizeof` order bug (#170) | high |
| C9 | Naming & terminology | "level", memo key, stale names | no probes | 4 | E10305 meaning | medium |
| C10 | Security & compliance | ASan leaks, hangs, recursion | m68k | 6 | leak in arrays, `Box`, generics | high |
| C11 | Non-functional | uncapped scratch build, stack frames, C toolchains, W10004 | release frames, Windows | 7 | quadratic memo; C compilers on long chains | high |
| C12 | Stakeholder conflicts | spec vs code, #147, v1.4.0, Amiga users | post-fix | 3 | spec gap for cycles; #147 placement | medium |

**Source note:** see the register's coverage map for the `CV-*` to AR routing.

## Document Index

| # | Document | Description |
|---|---|---|
| AR | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions (audit trail) |
| PF | [Preflight Report](00-preflight-report.md) | The preflight's findings, rulings, and fixes |
| 00 | [Index](00-index.md) | This document |
| 01 | [Requirements](01-requirements.md) | Requirements and scope |
| 02 | [Current State](02-current-state.md) | The 75 walks, measured defects, and risks |
| 03-01 | [Sizes and layout](03-01-sizes-and-layout.md) | The by-value fact, extents in dependency order, exact sizes, E11202, enum backing, W10004 |
| 03-02 | [Facts engine](03-02-facts-engine.md) | Summaries, the worklist, witnesses, duplicability, E10228, the growth check |
| 03-03 | [Type-stage facts](03-03-type-stage-facts.md) | Overlay, Box rule, polymorphic recursion |
| 03-04 | [Ownership-stage facts](03-04-ownership-facts.md) | Borrow predicates, raw-pointer search, view carriers |
| 03-05 | [Emitter facts](03-05-emitter-facts.md) | Store-order walks (#162), view storage, drop decisions |
| 03-06 | [Drop helpers and struct order](03-06-drop-helpers.md) | Per-type drop helpers above a threshold, the forced-helper switch, the linear struct order |
| 03-07 | [Bounds, docs, and gates](03-07-bounds-docs-gates.md) | Stack margin, linearity proof, docs, reviews, close-out |
| 07 | [Testing Strategy](07-testing-strategy.md) | ST cases and verification |
| 99 | [Execution Plan](99-execution-plan.md) | Phases and task checklist |

## Quick Reference

### Usage Examples

```clorraine
// Moves at every depth: the String is released exactly once (#161).
func peel(take x: S40): i32 { return 1; }

// A binary tree no longer hangs the compiler (#168).
struct T { l: Box<T>?; r: Box<T>?; v: i32; }

// A struct that contains itself by value reports E10228 once.
struct A { b: B; }
struct B { a: A; }   // error E10228: struct 'A' contains itself by value through 'A.b', 'B.a'
```

### Key Decisions

| Decision | Outcome |
|---|---|
| Architecture | One type-facts engine, per-declaration summaries with `(fact, parameter)` dependencies, computed by a worklist (AR-6) |
| Drop code size | Per-type helpers only above a threshold; existing emission byte-identical (AR-7) |
| Sizes | Folded in dependency order inside the build, for fields, globals, enum members, and signatures; E11202 above 2^31 − 1 bytes (AR-8, AR-13, AR-30) |
| Borrow predicates and the raw-pointer search | Moved onto the engine, uncapped (AR-9, AR-10) |
| By-value cycles | Found from substituted fields; back to the same type: E10228; growing: E10305 (AR-11, AR-27) |
| Struct order | Linear, the same order (AR-29, #171) |
| Stack | No new limit; a margin test on a 100,000-struct chain (AR-15) |

## Specialist Agents

**None** — the capability-gap check found no gap a standing specialist would close. The phase
reviews use the existing roster: correctness reviewer, memory-safety auditor, emission-integrity
auditor, and semantics-reviewer with the `spec/17` ABI lens (AR-18).

_Detection evidence: the change surface is compiler-internal (types, sema, own, codegen) and
already covered by `.opencode/agents/{correctness-reviewer,semantics-reviewer,memory-safety-auditor,emission-integrity-auditor}.md`;
no `std.amiga.*`, hosted-amiga shim, FS-UAE gate, or SDK registry row changes, so
`amiga-platform-reviewer` is not required (AGENTS.md "Phase-review dispatch")._

## Related Files

- New: `compiler/src/types/facts.rs` (with submodules, including the test-only `reference.rs`),
  `compiler/tests/deep_type_walks_spec_test.rs`, `compiler/tests/deep_type_walks_impl_test.rs`, the
  base size table fixture, two compile-fail goldens, `docker/scripts/drop-helpers.sh`.
- Changed: `compiler/src/types/{table,mod,layout}.rs`, `compiler/src/sema/{mod,items}.rs`,
  `compiler/src/borrow.rs`, `compiler/src/own/{lower,call_check,statement_owners,program}.rs`,
  `compiler/src/own.rs`, `compiler/src/codegen.rs`, `compiler/src/codegen/{function,drop,program,types}.rs`,
  `compiler/src/consts/mod.rs`, `compiler/src/diag/registry.rs`, registry consumers in
  `compiler/tests/`, `compiler/tests/front_end_limits_impl_test.rs` (margin test),
  `compiler/tests/v1_language_impl_test.rs` (the user-`Box` cycle code), `tools/perf/compile_time.py`,
  `Makefile`, `AGENTS.md`, `plans/00-roadmap.md`.
- Spec: `spec/07-structs.md` §10-§11, `spec/14-diagnostics.md`, `spec/15-profiles.md`.
- Docs: `CHANGELOG.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`,
  `site/language/profiles.md`.
