# Execution Plan: Front-end limits and checks

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-01 23:33
> **Progress**: 40/40 tasks (100%)
> **CodeOps Artifact Schema**: 1

## Overview

Six phases, by severity:
1. The critical nesting finding.
2. The critical generic-recursion finding.
3. The literal fix.
4. The field-move spec ruling.
5. The staged `embed`.
6. The close-out.

Each feature phase follows spec tests → red → implement → green → implementation tests → gate, and
lands in one commit with its docs. The preflight report ([00-preflight-report.md](00-preflight-report.md))
records the corrections folded in here.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
|---|---|---|
| 1 | Nesting limits (#62) | 10 |
| 2 | Generic recursion and instantiation size (#63) | 9 |
| 3 | Literals (#73) | 7 |
| 4 | Field moves out of temporaries (#90 item) | 5 |
| 5 | `embed` staged (#89 item) | 6 |
| 6 | Close-out | 3 |

**Total: 40 tasks across 6 phases**

> **⚠️ EXECUTION RULE — APPLIES TO EVERY AGENT EXECUTING THIS PLAN:**
>
> The task checkboxes below are the **single source of truth** for progress. Every task line
> appears exactly once. The executing agent MUST:
>
> 1. **On implementation:** mark the task `[~]` with a timestamp —
>    `- [~] 1.1.1 Task description ⏳ (implemented: YYYY-MM-DD HH:MM)`
> 2. **On verify pass:** promote it to `[x]` —
>    `- [x] 1.1.1 Task description ✅ (completed: YYYY-MM-DD HH:MM)`
> 3. **Update the Progress header** and the Last Updated stamp after EVERY task.
> 4. **Resume** at the first `[~]` task, else the first `[ ]` task.
> 5. **On blocker:** mark `[!]` and append `Blocked: <short reason>`.
>
> Timestamps come from `date '+%Y-%m-%d %H:%M'` — never invented.

---

## Phase 1: Nesting limits

> **Phase baseline tree**: 2bbd7d198ef8d29c6be9e7088ba38dda8442887f (scope: strict; expected set: `compiler/src/parse/`, `compiler/src/analysis.rs`, `compiler/src/{lib,stack,main,clorraine_main,lsp_main}.rs`, `compiler/tests/{front_end_limits_spec,front_end_limits_impl,lsp_spec,compile_fail_spec,stage_spec,dx_tooling_impl}_test.rs`, `spec/01-lexical.md`, `spec/14-diagnostics.md`, `spec/tests/compile-fail/E20009_nesting_too_deep.clo`, `CHANGELOG.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan)
> **Reasoning**: xhigh — parser and entry-point change on every route; tree-height and speculation bounds; stack sizing; adversarial inputs

### Step 1.1: Specification tests

**Reference**: [03-01](03-01-nesting-limits.md) · AR-2, AR-8..AR-12, AR-22..AR-24 · PF-001..PF-006, PF-017, PF-019

- [x] 1.1.1 [spec-author] Spec text, registry consumers, and the new suites: ✅ (completed: 2026-12-01 12:55)
  - Spec rows: the E20009 row in `spec/14-diagnostics.md` §12 (AR-11 text) and in the `spec/01-lexical.md` §12 code table.
  - The golden `spec/tests/compile-fail/E20009_nesting_too_deep.clo` (1,100 parentheses inside `main`).
  - Registry consumers: `"E20009"` in `ASSERTED_CODES` and in `stage_spec_test.rs` `UNACCEPTABLE_CODES`; `dx_tooling_impl_test.rs:53` counts 118 rows. (Execution note: the unit test `diag/registry.rs:164` pins the same count and moves to 118 too, in 1.2.1.)
  - `compiler/tests/front_end_limits_spec_test.rs`, holding:
    - an `RDC_ASAN` branch, a `try_wait` time limit, `VmHWM` polling, and the source generators;
    - the `#[ignore]` writer of the ST-1..ST-6 inputs for the Windows run;
    - ST-1..ST-13, ST-50, and ST-51..ST-59; ST-75 added at run time (AR-32).
  - `compiler/tests/front_end_limits_impl_test.rs`, holding its module doc only.
  - ST-14 and ST-60 in `compiler/tests/lsp_spec_test.rs`.
  - Source: 07 §Nesting.
- [x] 1.1.2 Red phase: run the new cases on the base compiler. Record which ones crash, hang, or fail, and why. The guard ST-9 passes; the accepted sizes of ST-1..ST-5 may already pass where the stack suffices (ST-5 does), and their failing counterpart is ST-6. ✅ (completed: 2026-12-01 12:55)
  - Spec tests written inline (no structured quality profile, so no spec-author dispatch).
  - Base debug `clc`, 8 MB main stack. **Stack overflow (rc 134):** ST-1, ST-2, ST-4, ST-6 (calls at 1,100 first), ST-7, ST-8, ST-11, ST-12, ST-13, ST-51, ST-52, ST-54, ST-55, ST-59, and the E20009 golden. **Hang (>10 s):** ST-56 (1,000 nested `[`), ST-57 (400 `x < y[`). **Accepted with no diagnostic:** ST-53 (assignment chain). **Wrong diagnostic:** ST-10 (W10006 only; the 65-level type is accepted), ST-58 (W10006 + E10200; no E20009). **LSP:** ST-14 and ST-60 — the server dies (stdout closed).
  - ST-75 (added at run time, AR-32): stack overflow on the base.
  - **Pass before implementation:** ST-9 (guard); ST-3 and ST-5 (the base stack suffices; their failing counterpart is ST-6); ST-50, because `--explain` reads the registry row added in 1.1.1, with no compiler change.

### Step 1.2: Implementation

- [x] 1.2.1 Parser bounds ✅ (completed: 2026-12-01 13:05; verified with a 1 GiB `ulimit -s`, since the compiler thread arrives in 1.2.4: the new spec suite, LSP, compile-fail, stage, and library unit tests pass; the default-stack workspace run passes every other suite) — `compiler/src/parse/{mod,expr,stmt,types,items}.rs`, `compiler/src/lex/{mod,literals}.rs`, `compiler/src/analysis.rs` (03-01 §Proposed 1–4):
  - the unit of nesting;
  - node heights;
  - the descent counter at every child start;
  - the type levels, with the reset at an extent and the count toward `depth`;
  - E20009 at the first crossing, even while speculating;
  - `too_deep`, which stops building nodes, drops later parser diagnostics, and returns `None` for the abandoned statement;
  - the template sub-parser hands `too_deep` back to the enclosing parser;
  - the `volatile` recursion in `parse_statement` and `parse_item` becomes a loop (a recursion cycle with no descent point);
  - the lexer's template-nesting bound (AR-32).
- [x] 1.2.2 The failed-speculation memo ✅ (completed: 2026-12-01 13:05; ST-56 and ST-57 pass, 400 levels in 0.6 s debug), keyed by position, kind, `angle_depth`, and `pending_gt`, including the caller's rewind at `parse/expr.rs:422`; and the descent guard while an attempt has already failed (03-01 §Proposed 5) — `compiler/src/parse/{mod,expr,types}.rs`
- [x] 1.2.3 Measure the stack ✅ (completed: 2026-12-01 13:42; table in 03-01 §Measured stack: worst 86.1 KiB/level, `COMPILER_STACK_BYTES` = 512 MiB; the temporary scripts stayed under `build/tmp`) on the 1.2.2 build, before the helper exists, and record the table in 03-01 §Measured stack. Any instrumentation stays uncommitted. (03-01 §Proposed 7.)
  - **Linux debug:** per construct at exactly the limit, the smallest `ulimit -s` that passes, by binary search on the main thread. Include the LSP walkers and the drop of a maximum-height tree.
  - **Windows release:** the per-level cost from the overflow depth of the `make dist` `clc.exe` on its fixed main-thread stack.
  - **Constant:** compute `COMPILER_STACK_BYTES` (worst per-level cost × 1,024 × 4, rounded up to a power of two MiB).
- [x] 1.2.4 `compiler/src/stack.rs` ✅ (completed: 2026-12-01 13:44) and its use in the three binary entry points only (03-01 §Proposed 6) — `compiler/src/{lib,stack,main,clorraine_main,lsp_main}.rs`:
  - `spawn_with_stack`, on a thread named `main`, that re-raises a panic;
  - `run_on_compiler_stack`, which on a failed spawn prints `error: cannot start the compiler thread: <reason>` and exits 1;
  - `COMPILER_STACK_BYTES` from 1.2.3.
- [x] 1.2.5 Green phase: ST-1..ST-14, ST-50, ST-51..ST-60, and ST-75 pass. On the Windows test host, the head `make dist` release `clc.exe` passes the ST-1..ST-6 inputs at full stack (03-06 §Gates). Record the Windows table in this task's note. ✅ (completed: 2026-12-01 13:44)
  - Linux (debug, default stack): the new spec suite (24 cases, the Windows writer ignored), the two LSP cases, compile-fail (with the E20009 golden), stage, and the library unit tests pass.
  - Windows (Win11Dev, over SSH; `clc.exe` from `cargo build --release --target x86_64-pc-windows-gnu`, SHA-256 `007887ba9c8145d9aeb5c6d7bf8f41310877786e15e5c00b38ec2c515101af32`; C built with the toolkit's w64devkit GCC, `-std=c99 -O0`):

    | Input | clc exit | E20009 | Program |
    |---|---|---|---|
    | calls-1000 | 0 | 0 | exit 0, `1` |
    | plus-chain-1000 | 0 | 0 | exit 0, `1000` |
    | parens-1000 | 0 | 0 | exit 0, `1` |
    | blocks-1000 | 0 | 0 | exit 0, no output |
    | else-if-1000 | 0 | 0 | exit 0, `999` |
    | calls-1100, plus-chain-1100, parens-1100, blocks-1100, else-if-1100 | 1 each | 1 each | — |

### Step 1.3: Implementation tests and gate

- [x] 1.3.1 Implementation pins ✅ (completed: 2026-12-01 13:48) (07 §Implementation tests: per-construct boundaries, height and descent, memo, sub-parser, routes, stack helper, the margin test at a quarter of the stack, entry points) — `compiler/tests/front_end_limits_impl_test.rs`, and unit tests in `parse/` and `stack.rs` that run at the limit only on `spawn_with_stack`
- [x] 1.3.2 Docs (03-06): ✅ (completed: 2026-12-01 13:48; `docs/known-limitations.md` §23 and the site's "Nesting limits" table; no existing row went stale)
  - `CHANGELOG.md` `[Unreleased]`: E20009 and its limits.
  - Known limitations, docs and site: the nesting and type limits with their workarounds (a design limit, no issue); the stack reservation; the vbcc 128-block and clang 256-bracket rows (#50).
- [x] 1.3.3 Phase gate: `make check` and `make asan`; an empty base/head emitted-C diff; reviews per 03-06 §Reviews; fix findings; commit ✅ (completed: 2026-12-01 15:27)
  - Gate on the final tree: `make check` rc 0, `make asan` rc 0 (the new suite runs under ASan); base/head emitted C over the corpus, `examples/`, and `benchmarks/` × four profiles: 89 files, 172 accepted pairs, 0 differences.
  - Reviews: correctness, semantics (generic fallback agents with the project briefs), memory-safety auditor. Findings and rulings in [05-findings.md](05-findings.md): RV-001 🟠 fixed (AR-33, ST-76); one re-review of the fix found RV-005 🟠 and RV-006 🟡, both fixed; SR-001 🟡 deferred to #160 with a known-limitations row; RV-002, RV-004 fixed; RV-003 accepted.
  - The SDK image: the local `clorraine-sdk:dev` predated the Windows layer; with the owner's approval it was retagged from `clorraine-sdk:windows-cli` (the old image kept as `clorraine-sdk:dev-2026-10-08`).

**Verify (gate)**: `make check && make asan`

---

## Phase 2: Generic recursion and instantiation size

> **Phase baseline tree**: 5b882f4b765f1a91a8a6625941be63b4092c7d9c (scope: strict; expected set: `compiler/src/{sema/call.rs,sema/items.rs,types/mod.rs,borrow.rs,own/generics.rs,own.rs}` and their callers, `compiler/tests/front_end_limits_{spec,impl}_test.rs`, `CHANGELOG.md`, both known-limitations files, this plan)
> **Reasoning**: high — type-stage, borrow-predicate, and ownership-stage changes with termination arguments

### Step 2.1: Specification tests

**Reference**: [03-02](03-02-generic-recursion.md) · AR-3, AR-13, AR-25, AR-27 · PF-007..PF-009, PF-021

- [x] 2.1.1 [spec-author] ✅ (completed: 2026-12-01 15:30) Write ST-15..ST-23 and ST-62..ST-64 in `compiler/tests/front_end_limits_spec_test.rs` (07 §Generic recursion)
- [x] 2.1.2 Red phase ✅ (completed: 2026-12-01 15:30). Record the results:
  - ST-15, ST-16, ST-19..ST-22, and ST-63 time out on the base; ST-64 runs slowly or exhausts memory.
  - ST-23 and ST-62 time out on the base (borrow predicates).
  - ST-17 and ST-18 pass (guards); ST-9 still passes.
  - **Observed on the base (debug):** ST-15, ST-16 (array; the `raw` variant hangs too, probed separately), ST-19 (and ST-20, probed separately), ST-21, ST-22 (122 MB at the 10 s limit), ST-23, ST-63 (1.19 GB at 10 s), and ST-64 (139 MB) time out; ST-17, ST-18, and every Phase 1 case pass. ST-62 is not reached (ST-23 in the same test times out first).

### Step 2.2: Implementation

- [x] 2.2.1 ✅ (completed: 2026-12-01 15:31) The explicit-argument containment check in the explicit branches, `sema/call.rs:631-649` and `:1219-1238` (03-02 §Proposed 1) — `compiler/src/sema/call.rs`
- [x] 2.2.2 ✅ (completed: 2026-12-01 15:41) The per-query memo by (type, depth) in `lend_capable_within`, `can_hold_view_within`, `can_hold_pointer_within`, and `embeds_by_value`, with identical answers (03-02 §Proposed 3, 5) — `compiler/src/borrow.rs`, `compiler/src/sema/items.rs`
- [x] 2.2.3 ✅ (completed: 2026-12-01 15:45) Measure the largest instance type size and instance count over the spec corpus, `examples/`, `benchmarks/`, and the standard library, with uncommitted instrumentation, and record them in 03-02 §Measured caps. Then (03-02 §Proposed 2, 3, 6) — `compiler/src/types/mod.rs`, `compiler/src/sema/{call,items}.rs`:
  - set the caps in `types/mod.rs`: `MAX_INSTANCE_DEPTH = 96`, `MAX_INSTANCE_TYPE_SIZE`, `MAX_INSTANCES`;
  - add the type-stage caps at instantiated call types and at struct-field substitution, with E10305 and the unknown type after a report.
- [x] 2.2.4 ✅ (completed: 2026-12-01 16:05; mechanism per AR-34: the caps and the trip live in `Monomorphization`, the walkers set the site, and `own::check` reports the trip; hash-set dedup added) The collector backstops (03-02 §Proposed 4) — `compiler/src/own/generics.rs`, `compiler/src/own.rs`:
  - `Diagnostics` and site spans threaded through the three collectors;
  - the depth, size, and count tests;
  - the `tripped` flag;
  - `own::check` returns right after collection when the flag is set;
  - the doc comments at `own/generics.rs:9-10` and `:136-145` corrected.
- [x] 2.2.5 Green phase: ST-15..ST-23 and ST-62..ST-64 pass ✅ (completed: 2026-12-01 16:05; debug timings: mutual inferred 1.0 s, raw field 0.35 s, doubling 0.12 s, nested `dup` 0.01 s, declaration chain 0.05 s; the whole workspace passes)

### Step 2.3: Implementation tests and gate

- [x] 2.3.1 ✅ (completed: 2026-12-01 16:07; unit pins in `types/tests.rs`, `sema/call.rs`, `ir/mono.rs`, `borrow.rs`; docs §24 and the site row) Implementation pins: containment per constructor; the type-stage caps; the collectors' flag and early return; the memo gives the same answers. Docs:
  - `CHANGELOG.md`.
  - Known limitations: the instantiation caps and their values; the conservative answer for types deeper than 32 levels. Keep the nested-loop (#156) and inferred-chain (#159) rows that the preflight added to §8 and the site summary.
  - Files: `compiler/tests/front_end_limits_impl_test.rs`, `CHANGELOG.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`.
- [x] 2.3.2 Phase gate: `make check` and `make asan`; reviews per 03-06, with the emission-integrity auditor and an empty base/head diff; fix findings; commit ✅ (completed: 2026-12-01 18:00)
  - Gate on the final tree: `make check` rc 0, `make asan` rc 0; base/head emitted C: 89 files, 172 accepted pairs, 0 differences (the emission auditor also compared 5,265 programs, including 5,052 harvested from the test suites, on four profiles: identical).
  - Reviews: correctness, semantics (generic fallback agents with the project briefs), memory-safety and emission-integrity auditors. No 🔴/🟠 in the diff. Ten 🟡 fixed (RV-001..RV-004, SR-001..SR-004, EI-001; RV-004 checked with a temporary mutant). Pre-existing: a double free for owned structs nested past 32 levels (🔴, #161) and the exponential emitter storage walk (#162), both recorded as known limitations; the inferred self-call rule (SR-P01) documented. Ledger: [05-findings.md](05-findings.md).

**Verify (gate)**: `make check && make asan`

---

## Phase 3: Literals

> **Phase baseline tree**: 4b2dd5ff4aca316ee21d6826ad6bfb026120e605 (scope: strict; expected set: `compiler/src/{token.rs,lex/,ast/expr.rs}` and every `Int` pattern site, `compiler/src/sema/{expr,ops,call,stmt,items,mod}.rs`, `compiler/tests/front_end_limits_{spec,impl}_test.rs`, `spec/tests/compile-fail/E10202_unannotated_literal_overflow.clo`, `CHANGELOG.md`, both known-limitations files, this plan)
> **Reasoning**: high — AST representation change across the compiler; scoped checker state

### Step 3.1: Specification tests

**Reference**: [03-03](03-03-literals.md) · AR-6, AR-14, AR-15, AR-26 · PF-010..PF-012

- [x] 3.1.1 [spec-author] ✅ (completed: 2026-12-01 18:02) Add the golden `spec/tests/compile-fail/E10202_unannotated_literal_overflow.clo`. Write ST-24..ST-36, ST-65..ST-68, and ST-74 in `compiler/tests/front_end_limits_spec_test.rs` (07 §Literals).
- [x] 3.1.2 Red phase. Record the results: ST-24..ST-28 fail on the base (accepted, or invalid C); ST-29..ST-36, ST-65..ST-68, and ST-74 pass (guards). ✅ (completed: 2026-12-01 18:02; observed: ST-24..ST-28 and the new golden fail (each program is accepted with warnings only); every guard passes, ST-36 including the m68k `-mcrt=nix13` build)

### Step 3.2: Implementation

- [x] 3.2.1 ✅ (completed: 2026-12-01 18:17; emitted C identical to the base) `Radix` on `TokenKind::Int` and `ExprKind::Int`; every pattern site and unit test updated. The emitted C for the spec corpus, `examples/`, and `benchmarks/` is byte-identical to the base (03-03 §Proposed 1). Files: `compiler/src/{token.rs,lex/,ast/expr.rs}` and the pattern sites.
- [x] 3.2.2 ✅ (completed: 2026-12-01 18:34; flushed per statement and per item, which covers every full expression in them; the whole workspace passes) Pending defaults (03-03 §Proposed 2) — `compiler/src/sema/{expr,ops,call,stmt,items,mod}.rs`:
  - recorded only when there is no expected type, and never in a type-parameter context;
  - cleared by any later integer typing and by casts;
  - the negation rule;
  - the per-full-expression mark and flush, including module-level initializers.
- [x] 3.2.3 Green phase: ST-24..ST-36, ST-65..ST-68, and ST-74 pass ✅ (completed: 2026-12-01 18:34; also `let a = [3000000000];` now reports E10202, which the base silently wrapped)

### Step 3.3: Implementation tests and gate

- [x] 3.3.1 ✅ (completed: 2026-12-01 18:35; pins in `lex/tests.rs` and `sema/tests.rs`; docs: CHANGELOG, the #155 row) Implementation pins (the radix for each form; pending defaults recorded, cleared, and scoped). Docs: `CHANGELOG.md` (programs that compiled before now fail); known limitations (the oversized hex and binary row, #155).
- [x] 3.3.2 Phase gate: `make check` and `make asan`; an empty base/head emitted-C diff; reviews per 03-06, with the emission-integrity auditor; fix findings; commit ✅ (completed: 2026-12-01 19:56)
  - Gate on the final tree: `make check` rc 0, `make asan` rc 0; base/head emitted C: 89 files, 172 accepted pairs, 0 differences (the emission auditor: 22,096 program/profile pairs, every accepted pair identical, every new rejection a correct E10202).
  - Reviews: correctness and semantics (generic fallback agents with the project briefs), memory-safety and emission-integrity auditors (no findings). RV-001 🟠 (casts other than the scalar cast held their literal operand to `i32`) fixed; the one re-review found RV-003 🟠 in that fix (a negated literal next to a float was released), corrected and pinned without a third review. Minors fixed (RV-002, RV-004, SR-001..SR-003). Pre-existing problems filed with known-limitation rows: #163, #164, #166; #165 filed; the #150 imported-cast row corrected. Ledger: [05-findings.md](05-findings.md).

**Verify (gate)**: `make check && make asan`

---

## Phase 4: Field moves out of temporaries

> **Phase baseline tree**: e244df2dfde46b94fe78bfe9b69c87c14d5687de (scope: strict; expected set: `spec/{03-ownership,07-structs,14-diagnostics,16-borrow-rules,decisions}.md`, `compiler/tests/front_end_limits_spec_test.rs`, `CHANGELOG.md`, both known-limitations files, this plan)
> **Reasoning**: medium — spec text and pinning tests; no lowering change (AR-29)

### Step 4.1: Specification tests

**Reference**: [03-04](03-04-temporary-field-moves.md) · AR-20, AR-29 · PF-013, PF-014

- [x] 4.1.1 [spec-author] ✅ (completed: 2026-12-01 19:58; ST-42's parameters made `take` per AR-35) Apply the spec amendments (03-04 §Spec amendments). Write ST-37..ST-44 and ST-69 in `compiler/tests/front_end_limits_spec_test.rs`, with the `Tok` fixture (07 §Field moves).
- [x] 4.1.2 ✅ (completed: 2026-12-01 19:58; all nine pass on the base build, also under `RDC_ASAN=1` with leak detection: no admitted shape is rejected, leaks, or is released twice) Red phase: run ST-37..ST-44 and ST-69 on the base, under ASan too. All are expected to pass, since the spec now admits behavior the compiler already has. If an admitted shape is rejected, leaks, or is released twice, mark this task `[!]` and return to the owner with the evidence (03-04 §Code).

### Step 4.2: Green

- [x] 4.2.1 Green phase: ST-37..ST-44 and ST-69 pass, with the `make asan` evidence recorded ✅ (completed: 2026-12-01 19:58; `RDC_ASAN=1 cargo test --test front_end_limits_spec_test`: 7 field-move tests (9 cases) pass, no sanitizer report; the phase gate re-runs them under `make asan`)

### Step 4.3: Docs and gate

- [x] 4.3.1 ✅ (completed: 2026-12-01 19:58; rows for #157 and the array-literal element (#150); the #108, #110, #136 rows marked as deviations) Docs: `CHANGELOG.md` (field moves out of temporaries are part of the language). Known limitations, docs and site (03-04 §Known limitations): the late release (#157), `[mk(1)][0].a` (#150), and the existing #108, #110, and #136 rows named as deviations.
- [x] 4.3.2 ✅ (completed: 2026-12-01 21:14; `make check` rc 0, `make asan` rc 0; reviews: memory safety none, correctness RV-001 🟠 and semantics SR-001 🟠 fixed by AR-36 and re-reviewed clean, minors fixed) Phase gate: `make check` and `make asan`; reviews per 03-06; fix findings; commit

**Verify (gate)**: `make check && make asan`

---

## Phase 5: `embed` staged

> **Phase baseline tree**: b4a465c58bf18ad5d5bdfcf0ab90cb2a39944491 (scope: strict; expected set: `spec/{README,04-expressions,13-data-inclusion,14-diagnostics}.md`, `spec/tests/compile-fail/E90006_embed_staged.clo`, `compiler/src/{consts/mod.rs,sema/expr.rs,sema/stmt.rs,sema/items.rs,diag/registry.rs}`, `compiler/tests/{front_end_limits_spec,compile_fail_spec,stage_spec,dx_tooling_impl,def_strict_build_integrity_spec,def_strict_build_integrity_impl}_test.rs`, `CHANGELOG.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan)
> **Reasoning**: medium — spec status and one diagnostic reporter; one authorized oracle amendment

### Step 5.1: Specification tests

**Reference**: [03-05](03-05-embed-staged.md) · AR-5, AR-18, AR-28 (supersedes AR-21) · PF-015, PF-016

- [x] 5.1.1 [spec-author] ✅ (completed: 2026-12-01 21:17; spec check OK, 117 compile-fail tests)
  - Apply the spec amendments (03-05 §Spec amendments).
  - Add the golden `E90006_embed_staged.clo`.
  - Registry consumers: `"E90006"` in `ASSERTED_CODES` and in `stage_spec_test.rs` `UNACCEPTABLE_CODES`; the E10214 exclusion reason; `dx_tooling_impl_test.rs:53` counts 119 rows, and so does the unit test at `diag/registry.rs:164`.
  - Amend the module-`const` test in `def_strict_build_integrity_spec_test.rs` (AR-28).
  - Write ST-45..ST-49 and ST-70..ST-73 in `compiler/tests/front_end_limits_spec_test.rs`.
- [x] 5.1.2 ✅ (completed: 2026-12-01 21:17; ST-45, ST-49, ST-71..ST-73, the golden, and the amended module-`const` assertion fail with E10224 (the case label with E10224 and E10213); ST-46..ST-48 pass as guards; ST-70 passes already, because `--explain` reads the registry embedded from the amended spec at build time) Red phase. Record the results: ST-45, ST-49, ST-70..ST-73 and the amended assertion fail on the base; ST-46..ST-48 pass (guards).

### Step 5.2: Implementation

- [x] 5.2.1 ✅ (completed: 2026-12-01 21:19; `ConstError::EmbedStaged` from `fold_intrinsic` and `fold_len`, reported as E90006 by the folder's one reporter; sema sets the constant context for `case` labels) E90006 from the constant folder wherever it folds an `embed` (module `const`, array extent, `case` label, enum member value, nested `len`). Sema reports E10213 only outside a constant context and sets the context for `case` labels (03-05 §Code). Files: `compiler/src/consts/mod.rs`, `compiler/src/sema/{expr,stmt,items}.rs`.
- [x] 5.2.2 ✅ (completed: 2026-12-01 21:19; the six embed tests, the amended module-`const` test, the golden suite, and the stage suite pass) Green phase: ST-45..ST-49, ST-70..ST-73, and the amended assertion pass

### Step 5.3: Implementation tests and gate

- [x] 5.3.1 ✅ (completed: 2026-12-01 21:19; the module-`const` pin expects one E90006 at the `embed` and no E10224; a folder unit pin for one E90006 through `len` and `+`; the existing `an_unknown_intrinsic_is_not_constant` pin used `embed` as its example and now uses `readVolatile32`; CHANGELOG, docs §25, site row) Amend the module-`const` pin and its doc comment in `def_strict_build_integrity_impl_test.rs` (`:259-299`, AR-28), and add a pin for the single report per site. Docs: `CHANGELOG.md`; known limitations (`embed` staged, #158).
- [x] 5.3.2 ✅ (completed: 2026-12-01 22:29; `make check` rc 0, `make asan` rc 0, emitted C 172 pairs, 0 differences; reviews: correctness 4 🟡, semantics 3 🟡, memory safety none; all fixed or recorded in 05; pre-existing duplicate `case` values filed as #167; the ch13/ch04 module-`let` conflict recorded on #158) Phase gate: `make check` and `make asan`; an empty base/head emitted-C diff; reviews per 03-06; fix findings; commit

**Verify (gate)**: `make check && make asan`

---

## Phase 6: Close-out

> **Phase baseline tree**: bb24982c9a834aee7d078bbfcaece167c5da353d (scope: strict; expected set: `CHANGELOG.md`, `docs/known-limitations.md`, `site/`, `spec/` mirrors, `AGENTS.md`, `plans/00-roadmap.md`, this plan)
> **Reasoning**: medium — docs and evidence; no behavior change

- [x] 6.1.1 ✅ (completed: 2026-12-01 22:29; CHANGELOG: the `case`-label E10213 change, the place-arm and `take` wording of the field-move entry, consistent bullets; AGENTS.md layout names the new `stack` module; known limitations and the spec mirrors already current from each phase) Final docs pass: `CHANGELOG.md`, both known-limitations files, the spec mirrors, and `AGENTS.md`; nothing stale (03-06 §Docs)
- [x] 6.1.2 ✅ (completed: 2026-12-01 23:21; `make verify` rc 0 at c6d34bcd plus the 6.1.1 docs edits (the `floors`/`repeat` FAILED lines are the bench harness's negative fixtures). Windows: release `clc.exe` built from c6d34bcd as `make dist` builds it, SHA-256 ea9e6e32598209e5c6b272f28dd42d2c7236f5b44160b1ff7de30a2b27584e50, run on the Windows test host:

  | Input | clc exit | E20009 | Program |
  |---|---|---|---|
  | calls-1000 | 0 | 0 | run 0, prints `1` |
  | plus-chain-1000 | 0 | 0 | run 0, prints `1000` |
  | parens-1000 | 0 | 0 | run 0, prints `1` |
  | blocks-1000 | 0 | 0 | run 0, prints nothing |
  | else-if-1000 | 0 | 0 | run 0, prints `999` |
  | calls-1100, plus-chain-1100, parens-1100, blocks-1100, else-if-1100 | 1 | 1 | — |
  ) Plan gate: `make verify`. The final `make dist` Windows release `clc.exe` passes the ST-1..ST-6 inputs on the Windows test host; record its table.
- [x] 6.1.3 ✅ (completed: 2026-12-01 23:33; owner approved; #62, #63, #73 closed citing 26368877, a67b3373, 0369f7dd; ASM-WS1-003 ticked on #89 (c6d34bcd) and ASM-WS2-002 on #90 (a7c444c8); #43 commented with the five-finding table and closed; roadmap rows and index status Done) Close-out, once the phase commits are on `origin/main` (pushing needs the owner's approval) (03-06 §Issue close-out):
  - update the roadmap rows and the index status;
  - with the owner's approval, close #62, #63, and #73, tick the R4 items on #89 and #90, and comment on #43 (closing it), citing the commit hashes.

**Verify (gate)**: `make verify`

---

## Dependencies

```
Phase 1 (nesting; the parser's type limit bounds Phase 2's containment walk)
    ↓
Phase 2 ── Phase 3 ── Phase 4 ── Phase 5   (no code dependency between them; run in this order)
    ↓
Phase 6
```

---

## Success Criteria

**Feature is complete when:**

1. ✅ All phases completed
2. ✅ `make verify` passes, and the Windows deep cases pass
3. ✅ No warnings or errors on any leg
4. ✅ No dead code; no measurement instrumentation left behind
5. ✅ No source nesting crashes `clc`, `clorraine`, or the LSP. Polymorphic recursion, speculative parsing, and instantiated type size cannot hang them. The nested-loop (#156) and inferred-chain (#159) costs are recorded as known limitations (AR-30).
6. ✅ Documentation updated in each phase's commit
7. ✅ Each phase reviewed per 03-06
8. ✅ Post-completion project re-analysis (handled by the exec-plan skill)
