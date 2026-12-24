# Wrong values and memory errors (T-15.1) Implementation Plan

> **Feature**: Ordinary programs that compile print the right values, run exactly the parts the language says, and release every value once
> **Status**: Planning Complete
> **Created**: 2026-12-25
> **Implements**: gh:111, gh:123, gh:148, gh:312, gh:331, gh:341, gh:342, gh:347, gh:348, gh:371, gh:372, gh:373, gh:377, gh:391, gh:392, gh:393, gh:394, gh:395, gh:396, gh:420, gh:421, gh:422, gh:423
> **Mode**: auto-design (`ad-20261224-t151`), strict scope · **Effort**: X
> **CodeOps Artifact Schema**: 1

## Overview

While this plan was prepared, random programs with a known output showed six regressions since v1.5.0: loops that ignore half of their condition, skipped operands that run, a borrowed array that loses an element, two leaks, and a wrong order. None is in a release, and no gate had seen them. The same programs show that the restructuring of the compiler removed far more defects than it added.

The plan first makes that generator a permanent gate. Then it repairs the regressions and the order of evaluation, the stores through raw pointers, the passing of arrays, and six smaller defects. Prototypes of nearly all fixes exist and were tested together: 1 of 8,000 new random functions was still wrong, by a defect that has its own task.

## Minimum-Sufficient Baseline

**Original goal:** ordinary Clorraine programs that compile must print the right values, run exactly the parts the language says, and neither free memory twice nor leak it.
**Smallest viable design:** targeted fixes in the lowering, the planner and three backend functions, proven by a generator that knows the expected output.
**Excluded machinery:** one lowering rule for all skipped operands (AR-28), an analysis of all callers for array copies (AR-08), a struct wrapper for arrays, a second type identity for enums (AR-03).
**Approved complexity:** None.

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 32 candidates · 4 residual limits · Effort: high/xhigh→unavailable · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-25; artifacts: discovery brief, prototypes and their reports, spec 01, 03–06, 08, 10, 14, 16, 17, `compiler/{ir,front,cbackend}` at `91a4bda2`, `tools/{fuzz,gate}`

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| C1 Product and scope | scope, texts, guides | brief, limitation pages, changelog, spec, examples | issue texts; the course, which is another repository | 8 | AR-09 to AR-12, AR-14 to AR-16 | high |
| C2 Behavior and edges | loops, initializers, lambdas, arrays, volatile | prototypes, lowering, spec | hook trampolines | 8 | AR-08, AR-09, AR-11, AR-17 to AR-20 | high |
| C3 Technical and data | generator, gate, boundary lists, strings | tools, tests, `clc-ir` | running time of the gate | 8 | AR-12, AR-13, AR-16, AR-18, AR-21 to AR-24 | high |
| C4 Risk and stakeholders | memory safety, cost, users | patches, verifier, benchmarks | nothing was run | 8 | AR-08, AR-09, AR-16, AR-24 to AR-27 | high |

**Source note:** the 32 candidates were merged by root cause. The lead ran the disputed programs: a write through a slice of the parameter and a write in a function that returns a view both reached the caller in the prototype, which led to AR-08 and AR-09. LorraineOS has no Clorraine source yet.

## Document Index

| # | Document | Description |
|---|---|---|
| AR | [Ambiguity Register](00-ambiguity-register.md) | Decisions, owner rulings, coverage |
| 00 | [Index](00-index.md) | This document |
| 01 | [Requirements](01-requirements.md) | R1 to R13, issues, acceptance |
| 02 | [Current State](02-current-state.md) | Measurements, causes with their places, risks |
| 03-01 | [Generator](03-01-generator.md) | Model, families, running |
| 03-02 | [Lowering](03-02-lowering.md) | Skipped operands, order, views, roots |
| 03-03 | [Stores and captures](03-03-stores-and-captures.md) | Verifier, raw pointers, captures |
| 03-04 | [Array copies](03-04-array-copies.md) | When an array is copied, checks, cost |
| 03-05 | [Names, numbers, texts](03-05-names-numbers-texts.md) | The smaller changes |
| 07 | [Testing Strategy](07-testing-strategy.md) | Specification cases, tests that change |
| 99 | [Execution Plan](99-execution-plan.md) | 80 tasks in 7 phases |

## Quick Reference

### Key Decisions

| Decision | Outcome |
|---|---|
| Arrays passed to functions (owner) | copied; shared only when nobody can see the difference by looking at the function alone |
| A changed array and a returned view of it (owner) | `E10030` |
| Two types of one name in two modules (owner) | `E11101`, handles too |
| `\xE9` in a text (owner) | the single byte |
| A lambda called in an initializer (owner) | orders the initialization |
| Skipped operands / order of literals | targeted fixes / one rule |

### Usage Example

```clo
func reset(borrow b: u8[16]): void { b[0] = 0; }   // changes its own copy (W10001)
func resetAll(borrow b: u8[]): void { b[0] = 0; }  // a slice: changes the caller's bytes
```

## Specialist Agents

**None new.** The memory-safety and emission-integrity auditors, the semantics, correctness and Amiga reviewers exist and are named per phase.

_Detection evidence: `.opencode/agents/` holds all five; the surfaces are those of the dispatch list in `AGENTS.md`._

## Related Files

`tools/fuzz/`, `tools/gate/gate.py`, `compiler/front/src/{own,ir,sema}`, `compiler/front/src/init_graph.rs`, `compiler/ir/src/{graph,plan,build}`, `compiler/cbackend/src/codegen`, `spec/01-lexical.md`, `spec/10-modules.md`
