# Evaluation Order and Temporaries Implementation Plan

> **Feature**: Evaluate every operand in source order, release temporaries at the end of their statement, and emit value-position `++`/`--` without signed overflow
> **Status**: Done (2026-11-30; commits `911f87c1`, `5ba8b5aa`, `710dcbdf`, `cc923ac5`, and the close-out commit)
> **Created**: 2026-11-28
> **Implements**: none (standalone plan; no RD) — closes DEF-583, DEF-584, DEF-602 and theme issue #41 (findings #55, #56, #74)
> **CodeOps Artifact Schema**: 1

## Overview

Clorraine promises strict left-to-right evaluation with no implementation-defined order, and
temporaries that drop at the end of the statement that created them (spec/04 §3, spec/17:80). The
emitted C keeps neither promise. Call arguments, binary operands, and initializer lists are left
inside one C expression whose order C leaves unspecified, so `pair(next(), next())` prints `2 1`
on every shipped profile. An index check or a read of a global can run before an earlier operand's
call. Owned temporaries (`__cl_ownedN`) are bound at function scope and released at function exit,
so a temporary `File` is still open when the same function reopens the path.

A third defect sits beside them: a `++`/`--` used as a value is emitted as the C operator on the
signed type, which is undefined at the limit on the host and vbcc legs, while every other
arithmetic form already wraps through an unsigned form.

The plan pins operands into statement temporaries only where a later operand conflicts with an
earlier one (AR-9), releases each generated owner at its statement's end unless that statement
hands a view onward (AR-8), drops condition temporaries right after each evaluation (AR-3, the
user's ruling), lowers value-position updates through the unsigned form (AR-10), evaluates an
assignment's right side before releasing the old value (AR-4), and applies all three to module
initializers (AR-5). It also fixes a silently dropped `(*q)++;` statement, rejects a loop
use-after-free with `E10030` (AR-7, AR-24), evaluates an `assert` condition before its message
(AR-27), stops `E10035` from naming a generated owner (AR-28), and stops an element loop from
freeing its iterable on `continue` (AR-11 as amended by the preflight). No spec chapter or spec
test changes.

## Minimum-Sufficient Baseline

**Original goal:** Issue #41: "Sequence effects in source order and release temporaries at
statement end: lower effectful subexpressions into ordered temporaries (A-normal form), give owned
temporaries statement scope, and emit value-position `++`/`--` through the unsigned form", closing
ASM-WS1-002, ASM-WS2-001, ASM-WS3-003 (AR-1), widened by the user to the order shapes of AR-6, the
reassignment of AR-4, module initializers (AR-5), AR-7a/b, the `assert` order (AR-27), and the
`E10035` name (AR-28).
**Smallest viable design:** one AST operand classifier with a symmetric pin rule that reuses the
existing at-position pins and deferred `Materialize` fills (03-02); the existing per-statement
release list extended to name generated owners, with one per-statement view-carrying
classification over a shared lend-capable type test, and the element-loop iterable released by
the loop's own scope (03-03); value-position updates pinned at their position and rendered in the
unsigned form (03-01); the same pin rule and a per-initializer release in the initializer walk,
on its existing retained-owner test (03-04); `assert`'s message evaluated by the emitter (03-02);
the local-owner judgment naming the user local (03-03). It reuses `pin_update_value`,
`pin_operand_location`, `materialize_owned_argument`, the `pending_releases` drain, the scope
ladder, `emit_guards`, `is_lend_candidate`'s leaf set, `stores_view_storage`, and the unsigned
binary rendering.
**Excluded machinery:** full A-normal form of every expression (AR-9); an IR validator for
conflicting inline operands (behavioural and emitted-C tests instead, AR-9); temporary-slot reuse
(AR-18); a new compile-time workload or shape-fixture edit (AR-22, AR-23); removing codegen's
derived releases (the single-drop-authority plan, AR-19).
**Approved complexity:** None.

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 34 candidates (all material; merged into AR-5..AR-26) · 9 residual limits · Effort: high/xhigh→unavailable · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-11-28 22:10; artifacts issue #41 and #55/#56/#74, the assessment probes WS1/WS2/WS3, `spec/04`, `spec/05`, `spec/17`, `compiler/src/own/`, `compiler/src/codegen/`, `compiler/tests/`, `benchmarks/`, `examples/`, `docs/`, `site/`

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| C1 Product and scope | ordered constructs, docs, strict-scope boundary | spec/04 §3, spec/05, the module-init path, about 20 host probes, docs and site pages | vbcc runtime (build-only); m68k legs for its own probes | 6 (CV-1..CV-6) | general agent with the preflight-auditor brief | high |
| C2 Behavior and edges | view escape, release events, stable rule, guarded pins, loops | `own/` producers, liveness, about 40 host ASan/UBSan probes, immutable lifetime spec tests | m68k, vbcc, freestanding, FS-UAE; lambdas and `defer` bodies lightly | 9 (CV-7..CV-15) | no spec test pins condition-temporary timing | high |
| C3 Technical and data | release IR, adoption, update IR form, fill order, naming, module layout | the IR, `own/`, `codegen/`, 9 host probes, file sizes | m68k; full loop-condition fill interleaving | 9 (CV-16..CV-24) | out of cluster: AR-7a, AR-7c, an index guard/read race | high |
| C4 Risk and stakeholders | memory safety, m68k size and stack, vbcc, gates, the single-drop-authority plan, docs | emission counts over benchmarks/corpus/examples, synthetic m68k probes, gate sources, spec-test pins | post-change emission unmeasured; FS-UAE and `make bench` not run | 10 (CV-25..CV-34) | predictions, not measurements | medium |

**Source note:** per-row CV mapping in [the register's coverage map](00-ambiguity-register.md#coverage-map). No Discovery keys.

## Document Index

| #     | Document                                                  | Description                                                  |
| ----- | --------------------------------------------------------- | ------------------------------------------------------------ |
| AR    | [Ambiguity Register](00-ambiguity-register.md)            | Zero-Ambiguity Gate decisions (audit trail)                  |
| 00    | [Index](00-index.md)                                      | This document — overview and navigation                      |
| 01    | [Requirements](01-requirements.md)                        | Requirements, scope, terms, acceptance                       |
| 02    | [Current State](02-current-state.md)                      | How the compiler orders operands and releases temporaries    |
| 03-01 | [Value-position updates](03-01-updates.md)                | Unsigned `++`/`--` in value position; statement update through a dereference |
| 03-02 | [Evaluation order](03-02-evaluation-order.md)             | Operand classifier, pin rule, contexts, assignment order     |
| 03-03 | [Statement-end release](03-03-statement-temporaries.md)   | Generated owners on the statement drain; conditions; loops; return and defer; AR-24 |
| 03-04 | [Module initializers](03-04-module-initializers.md)       | The three rules in the initializer walk                      |
| 03-05 | [Docs and gates](03-05-docs-and-gates.md)                 | Known limitations, site pages, final gate, close-out         |
| 07    | [Testing Strategy](07-testing-strategy.md)                | ST cases, suites, legs                                       |
| 99    | [Execution Plan](99-execution-plan.md)                    | Phases, steps, task checklist                                |

## Quick Reference

### Usage Examples

```clorraine
pair(next(), next());                  // prints "1 2": arguments left to right
counter + next();                      // the read of counter happens first
println($"{idOf(tok(7))}");            // "7", then "drop 7", before the next statement
if (idOf(tok(3)) == 3) { body(); }     // "drop 3" before the body runs (AR-3)
let old: i32 = y++;                    // wraps at the limit; no signed overflow in C
let v: u8[] = bytes(stringOf("hi"));   // a stored view keeps its backing alive (AR-8)
```

### Key Decisions

| Decision | Outcome |
| -------- | ------- |
| Condition temporaries | Drop after each evaluation, before the body (AR-3, user) |
| Order breadth | Every order spec/04 §3 fixes (AR-6, user), symmetric conflict rule (AR-9) |
| Owner release | Statement end unless the statement stores, returns, `take`-passes, or writably lends a view, pointer, or handle (AR-8 as amended) |
| Element-loop iterable | Released by the loop's own scope: on exit, `break`, and `return`, never on `continue` (AR-11 as amended) |
| Stable operands | Only scalar locals and parameters never taken with `&` (AR-9 as amended) |
| Value-position updates | Pinned at their position with an unsigned rendering; `Materialize` only in guarded and loop contexts (AR-10 as amended) |
| Module initializers | All three rules (AR-5, user) |
| `assert` | Condition, then message, always evaluated (AR-27, user) |
| Final gate | `make verify` plus sanitizers, corpus, bench, compile time, rc24 (AR-16) |

## Specialist Agents

**None** — the capability-gap check found no gap a standing specialist would close.

_Detection evidence: lenses selected are compiler and language (evaluation order, lifetimes, IR
lowering) and memory safety; the project already carries `semantics-reviewer`,
`memory-safety-auditor`, and `emission-integrity-auditor` (`.opencode/agents/`), and AGENTS.md
§CodeOps routes ownership, emission, and language-rule changes to exactly those; no
`std.amiga.*`, shim, FS-UAE gate, or SDK registry row is in the modification set, so
`amiga-platform-reviewer` is not required. Disqualifier: a new role would restate these briefs._

## Related Files

- `compiler/src/own/sequencing.rs` (new), `compiler/src/own/statement_owners.rs` (new),
  `compiler/src/codegen/updates.rs` (new)
- `compiler/src/own/{lower,call,expr,statements,loops,liveness,instance_check,flow,tests}.rs`,
  `compiler/src/own.rs`, `compiler/src/ir.rs`, `compiler/src/borrow.rs`
- `compiler/src/codegen/{expr,guards,function,cleanup,program}.rs`, `compiler/src/codegen.rs`
- `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs` (new); impl-test pins in
  the suites listed in 02 §Test pins
- `docs/known-limitations.md`, `site/guide/known-limitations.md`, `site/examples/hello.md`,
  `site/language/ownership.md`
- `plans/00-roadmap.md`
