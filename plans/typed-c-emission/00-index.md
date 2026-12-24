# Typed C emission and `clc-ir` (G4, RD-04) Implementation Plan

> **Feature**: The C backend reads only the IR and prints through one typed C tree; the IR becomes the crate `clc-ir`
> **Status**: Complete (2026-12-24, 99/99 tasks; acceptance matrix in [05-findings.md](05-findings.md)); preflighted ([report](00-preflight-report.md))
> **Created**: 2026-12-22
> **Implements**: RD-04
> **Tracking issue**: gh:147
> **Mode**: auto-design (`ad-20261222-rd04`), strict scope · **Effort**: XL
> **CodeOps Artifact Schema**: 1

## Overview

G1 put the C backend behind a facade, G2 moved drops into the plan, and G3 moved order and runtime checks into the IR. The backend still builds C from strings at 622 `format!` sites, still looks up names, types and declarations in the front end, and in ten places compares rendered text to decide ownership work.

This plan replaces those lookups by records, then the strings by a small C tree with one printer, then the facade by the crate `clc-ir`. The emitted C stays byte-identical through all of that. One switch phase then makes eight listed changes: declaration order (#198, #125), names, zero values, nulls, trigraphs and `#line`.

It closes #45 and phase 4 of #147, and unblocks #50.

## Minimum-Sufficient Baseline

**Original goal:** RD-04: the backend reads only the IR and prints C through a typed tree; `clc-cbackend` depends only on `clc-ir`.
**Smallest viable design:** move the existing vocabulary and IR data into `clc-ir`, project the facts the emitter still looks up into records, and convert the existing emitter module by module to one small tree and printer.
**Excluded machinery:** a parallel second emitter, a builders crate, per-operand target records, a Cargo feature for plan construction, a precedence validator (AR-34).
**Approved complexity:** None beyond RD-04 (the crate, tree and printer are its requirements).

## Planning Coverage

> **Coverage**: 12/12 clusters · 12/12 categories · 63 candidates · 4 residual limits · Effort: high/xhigh→unavailable · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-22; artifacts: RD-04, requirements register, `compiler/{front,cbackend}` at `5c795872`, the 30 G4 board rows, spec 04/14/17, G2/G3 plans

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| C1 Feature gaps | RD-04 Musts and ACs against the design | facade, `setup`, `program/*`, driver | tracker text | 6 | AR-07, AR-09, AR-12, AR-21 | high |
| C2 Scope | dispositions, switch list | release index, limitations, spec cast tables | issue bodies | 6 | AR-18, AR-24 | high |
| C3 UX & presentation | error text, `#line`, documents | driver, `diag`, docs, site | live output | 4 | AR-17, AR-19, AR-32; #351 filed | high |
| C4 Behavioral | walks, names, lines, comparisons | `control`, `cleanup`, `arms`, `function/*` | `updates`, `checks` read in part | 6 | AR-15, AR-16, AR-17, AR-19–AR-21 | high |
| C5 Edge cases | ordering, escaping, depth | `typedefs`, `types`, parser, `drop` | row-pointer declarators unproven | 5 | AR-02, AR-22; #347, #350 filed | medium |
| C6 Integration | crate line, tools, tests | manifests, tests, gate, scripts | no compile probe | 6 | AR-03, AR-10–AR-12 | high |
| C7 Technical | exact text, tables, equality | `expr*`, `calls`, `types` | no build | 6 | AR-05, AR-13–AR-15, AR-17 | high |
| C8 Data & state | records, identity, order | `table`, `actions`, `concrete` | verifier only searched | 6 | AR-05, AR-06, AR-08, AR-12 | high |
| C9 Naming | module and term collisions | crate roots, spec-test imports | no compile probe | 5 | AR-09, AR-10 | high |
| C10 Security | text reaching C unescaped | `names`, `render`, lexer, notices | derived-list licensing not reviewed | 5 | AR-21, AR-26; #346–#348, #350 filed | high |
| C11 Non-functional | time, memory, size | `bench`, `compile_time`, G2/G3 data | no measurement | 3 | AR-23, AR-26, AR-27 | high |
| C12 Stakeholders | releases, B2, reviewers | registers, roadmap, `RELEASE.md` | board not read | 5 | AR-04, AR-28–AR-31 | high |

**Source note:** candidates were merged by root cause into AR-02 to AR-32. Two were resolved from evidence alone (closing rows for ASM-WS3-008 and the #190 residual) and became tasks. No optional candidate was reported (strict scope).

## Document Index

| # | Document | Description |
|---|---|---|
| AR | [Ambiguity Register](00-ambiguity-register.md) | Decisions, owner rulings, coverage |
| 00 | [Index](00-index.md) | This document |
| 01 | [Requirements](01-requirements.md) | Scope delta and issue dispositions |
| 02 | [Current State](02-current-state.md) | What the emitter reads and inspects, measurements, risks |
| 03-01 | [IR records](03-01-ir-records.md) | Declarations, resolutions, emitter input |
| 03-02 | [C tree](03-02-c-tree.md) | Nodes, identifiers, printer, bound |
| 03-03 | [Conversion](03-03-conversion.md) | Bridges, order, rules, end state |
| 03-04 | [Crate split and switch](03-04-crate-split-and-switch.md) | `clc-ir`, `build`, S1–S8, declaration order, zero values |
| 07 | [Testing Strategy](07-testing-strategy.md) | Specification cases and test files |
| 99 | [Execution Plan](99-execution-plan.md) | Phases and task checklist |
| PF | [Preflight report](00-preflight-report.md) | Findings and their resolutions |

## Quick Reference

### Usage Examples

```c
/* struct S { x: u8; f: func(S[][2]): u8; } after the switch */
typedef struct ClSlice_arr2_S ClSlice_arr2_S;
struct ClS { u8 x; u8 (*f)(ClSlice_arr2_S); };
struct ClSlice_arr2_S { ClS (*ptr)[2]; usize len; };
```

### Key Decisions

| Decision | Outcome |
|---|---|
| Nesting bound (owner) | 65,536 levels, a stack guard (AR-02) |
| Spec tests (owner) | five files may change, named in AR-03 |
| Re-batched wrong results (owner) | correctness batch before B2 (AR-04) |
| Names | per-module callee and value resolutions (AR-05) |
| Conversion | bottom-up; bridges allowed by a list of converted files (AR-14) |
| Equality | "prints the same", for good; never derived (AR-15) |
| Plan construction | in `clc_ir::build`, which the boundary test bans in the backend (AR-12) |
| Re-batched | #148, #218 and #348 go to the correctness batch (AR-40) |

## Specialist Agents

| Role | Kind | Use | AR Ref |
|---|---|---|---|
| correctness-reviewer | reviewer | every phase | AR-33 |
| memory-safety-auditor | reviewer | phases 2–8 | AR-33 |
| emission-integrity-auditor | reviewer | phases 2–8 | AR-33 |
| semantics-reviewer | reviewer | phase 8 | AR-33 |

No new specialist: the four installed roles cover the IR, emission, ownership and language surfaces. `amiga-platform-reviewer` is not triggered.

_Detection evidence: `AGENTS.md` review dispatch; the modification set holds no `std.amiga.*` module, hosted-amiga shim, FS-UAE gate or SDK registry row._

## Related Files

- New: `compiler/ir/`, `compiler/cbackend/src/codegen/ctree/`, `compiler/front/src/ops.rs`, `compiler/front/src/ir/{decls,declarations,resolutions}.rs`, four test files
- Moved to `compiler/ir/`: `compiler/front/src/{span,diag,profile}.rs`, `diag/registry.rs`, the IR and plan data, the type vocabulary
- Changed: `compiler/cbackend/src/{codegen*,abi.rs}`, `compiler/front/src/{ir*,types*,ast/,token.rs,borrow.rs,own/call.rs}`, `compiler/src/{lib,driver}.rs`, the four manifests, `tools/{emission,gate,assessment}/`, `Makefile`, the tests named in [99](99-execution-plan.md), the documents in [03-04](03-04-crate-split-and-switch.md) §3
- Deleted: `compiler/front/src/backend.rs`, `compiler/front/src/backend/ALLOWLIST`
