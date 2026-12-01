## Preflight Report: Front-End Limits and Checks (implementation plan)

> **Status**: ✅ PREFLIGHT PASSED — all 28 findings resolved (2 critical, 16 major, 9 minor, 1 observation)
> **Iteration**: 3. Iteration 1 was the first scan, with fixes applied. Iteration 2 was a verification re-scan by two independent verifiers. It reopened PF-010 at 🟠 and ten other findings as partial fixes, all fixed. Iteration 3 was a bounded check of PF-010's fix, which found it clean.
> **Artifact**: implementation plan at `plans/front-end-limits-and-checks/` (twelve documents)
> **Audited revision**: commit `e55cc689`; blobs `00-ambiguity-register.md` 0531791d, `00-index.md` b9fe1850, `01-requirements.md` b5d2056f, `02-current-state.md` 065d5022, `03-01-nesting-limits.md` 361322d4, `03-02-generic-recursion.md` 563674cf, `03-03-literals.md` 67c5c1c1, `03-04-temporary-field-moves.md` a5ca1edd, `03-05-embed-staged.md` e3ad0d5c, `03-06-docs-and-gates.md` 793a3fad, `07-testing-strategy.md` 6aa8ac82, `99-execution-plan.md` 2ceaf033
> **Codebase Grounded**: compiler, spec, tests, docs, and issues at `e55cc689` (the compiler is unchanged since dd51e13e). About 170 file:line references were checked. About 40 bounded probes ran with the current debug and release `clc` (gdb, host ASan, `ulimit -s` searches).
> **Independence**: uniform-effort. Thirteen general agents ran the preflight-auditor brief, one per dimension (`--thorough`), plus one blind design challenger. They are the same model family as the planner, in a separate session.
> **Mode**: `--auto-design` (policy version 1, root invocation `ad-pf-fel-e55cc689`), strict scope. Four reserved decisions (PF-007, PF-013, PF-015, PF-018) were ruled by the owner. Fixes were applied under the user's `--auto-commit` instruction.
> **Passed revision**: the commit that adds this report. A later change to any plan document makes the pass stale for the changed sections; re-check them before execution.
> **Last Updated**: 2026-12-01

⚠️ The plan was written earlier the same day by the same model family, in a separate session.
- **Mitigations:** independent per-dimension auditors and a blind challenger reduce same-agent bias,
  but do not remove it.
- **Behavior still unverified:**
  - the stack measurements on Windows (task 1.2.3);
  - the exact node-building sites of the height bound (task 1.2.1);
  - clang's bracket-depth behavior on the emitted C (no clang on the host).

**Audit target:** the twelve plan documents.

**Context documents (evidence only):**
- `AGENTS.md`
- `compiler/src/{parse,lex,sema,own,consts,types,ir,lsp}/**`, `analysis.rs`, `driver.rs`,
  `borrow.rs`, `token.rs`, and the binary entry points
- `compiler/tests/{compile_fail,stage,dx_tooling,def_strict_build_integrity,lsp,evaluation_order_and_temporaries,c_name_integrity}_*`
- `spec/{README,01,03,04,06,07,13,14,16,17}`, `spec/decisions.md`, `spec/check.sh`,
  `spec/tests/compile-fail/*`
- `docs/known-limitations.md`, `site/guide/known-limitations.md`, `CHANGELOG.md`, `Makefile`
- `plans/def-critical-major-closeout/00-ambiguity-register.md` (ruling R-6), `plans/00-roadmap.md`
- issues #43, #50, #62, #63, #73, #89, #90, #147, #150, #155

**Modification set:**
- the plan folder;
- `plans/00-roadmap.md`;
- `docs/known-limitations.md` and `site/guide/known-limitations.md`: two rows for limitations the
  preflight exposed that this plan does not fix (#156, #159), under the AGENTS.md prime directive;
- issues #156, #157, #158, and #159, filed, and comments on #50 and #150, all under the standing
  permission in AGENTS.md.

**Domain lenses:**
- **Compiler and language** (selected): the parse-tree shape, recursion bounds and their units,
  speculation, the instantiation termination arguments, literal typing order, diagnostics (one per
  site, cascades), and spec-oracle consistency.
- **Distributed and concurrent:** applies only to the stack thread's spawn, join, and panic path,
  which is covered under PF-019.
- **Data and migration:** does not apply. No persisted format changes, and the changed diagnostics
  are named in the CHANGELOG.

### Codebase Context Summary

**Tech Stack:** a std-only Rust workspace (`compiler/`, `#![forbid(unsafe_code)]`). There are three
binaries (`clc`, `clorraine`, `clorraine-lsp`) over one library. The goldens and the spec are an
immutable oracle, and the tests spawn the debug binaries.

**Architecture:**
- **Parser.** A recursive-descent parser whose precedence and postfix loops build left-nested trees.
  `speculate()` backtracks for lambdas at every `[` and for type arguments after `name <`, and the
  template placeholders use an inner parser.
- **Type stage.** Sema types literals by context, checks operands without context first, and
  re-checks generic arguments after inference.
- **Ownership stage.** It lowers to IR, then collects instances in three fixpoint collectors with no
  bound, then runs per-instance audits.
- **Constant folder.** It runs before sema's `embed` arm for a module `const`.

**Key Files Examined:**
- `parse/{mod,expr,stmt,types}.rs`
- `analysis.rs:170-260`
- `driver.rs:147-260`, `lsp/server.rs:40-110`
- `sema/{expr.rs:680-712,1725-1755; ops.rs:25-80,200-280; call.rs:620-800,950-975,1210-1330; items.rs:40-70,140-180,400-430; stmt.rs:160-190}`
- `borrow.rs:125-260`
- `own/generics.rs:25-260,760-870,1170-1440`, `own.rs:520-590`
- `ir.rs:190-215,565-580`, `ir/mono.rs:680-715`
- `consts/mod.rs:675-725`
- `token.rs:205-218`
- `compile_fail_spec_test.rs:1-70`, `dx_tooling_impl_test.rs:45-58`,
  `def_strict_build_integrity_{spec,impl}_test.rs`
- spec rows E10026, E10202, E10213, E10224, E10305, E90000-E90005, STR-11/12, O4, §16 of chapter 04

**Confirmed claims:**
- Every route builds a `Parser`.
- `driver::run` takes owned arguments, and every closure the helper needs is `Send + 'static`.
- No `catch_unwind` or panic hook exists, and no test pins `thread 'main'`.
- E20009 and E90006 are free codes.
- `spec/check.sh` checks only that a Status line exists.
- The literal baseline in 02 Gap 3 matches HEAD.
- Field moves out of temporaries are accepted and ASan-clean.
- The red-phase claims for ST-15, ST-16, ST-19..ST-22, ST-24..ST-28, and ST-45 hold.
- No unannotated decimal literal above `i32` exists in the tests, examples, stdlib, or fuzz seeds.

### Summary by Dimension

| # | Dimension | Findings | Highest Severity |
|---|-----------|----------|-----------------|
| 1 | Ambiguities | 3 (PF-004, PF-011, PF-023) | 🟠 |
| 2 | Implicit Assumptions | 3 (PF-009, PF-018, PF-019) | 🟠 |
| 3 | Logical Contradictions | 4 (PF-006, PF-007, PF-014, PF-027) | 🟠 |
| 4 | Completeness Gaps | 3 (PF-010, PF-020, PF-026) | 🟠 |
| 5 | Dependency Issues | 1 (PF-016) | 🟠 |
| 6 | Feasibility Concerns | 2 (PF-008, PF-017) | 🟠 |
| 7 | Testability | 2 (PF-012, PF-022) | 🟠 |
| 8 | Security Blind Spots | 1 (PF-002) | 🔴 |
| 9 | Edge Cases | 1 (PF-001) | 🔴 |
| 10 | Scope Creep Indicators | 0 (the unbounded-measurement and open-ended-fix candidates are folded into PF-017 and PF-013) | — |
| 11 | Ordering & Sequencing | 2 (PF-024, PF-028) | 🟡 |
| 12 | Consistency | 1 (PF-025) | 🟡 |
| 13 | Codebase Alignment | 5 (PF-003, PF-005, PF-013, PF-015, PF-021) | 🟠 |

Each finding is listed under its primary dimension; most also touch others.

### Summary by Severity

| Severity | Count | Status |
|----------|-------|--------|
| CRITICAL | 2 | All resolved (delegated) |
| MAJOR | 16 | All resolved (12 delegated, 4 owner rulings; PF-010 reopened in iteration 2 and fixed) |
| MINOR | 9 | All resolved (delegated) |
| OBSERVATION | 1 | Resolved (delegated) |

**Hardening:** one blind challenger handled the whole critical and major batch (decisions A–L).
- **Converged** on every pick but one, and added conditions that were adopted:
  - the memo covers a rewound type-argument list (PF-002);
  - the descent guard stops a failed speculation early (PF-002);
  - type levels count toward the main bound (PF-005);
  - the borrow-predicate memo is keyed by (type, depth) (PF-008);
  - `embeds_by_value` gets the same memo (PF-009);
  - the margin is checked with a unit test at a quarter of the stack (PF-017).
- **Diverged** on PF-007: 96 (derived from the written-type limit) instead of the lead's 128. 96 was
  adopted, and the owner chose it.

Delegated resolutions use this record:

```text
Authority: AI — delegated by --auto-design
Policy version: 1 · Root invocation ID: ad-pf-fel-e55cc689
```

These two lines apply to every finding marked "Resolved — delegated". Each finding records its own
eligibility, evidence, rejected alternatives, counterargument, confidence, and reopen triggers.

---

## 🔴 CRITICAL

### PF-001: The running counter cannot bound the tree height, so left-nested chains still crash 🔴 CRITICAL

**Dimension:** 9 Edge Cases (also 2, 13)
**Location:**
- `03-01` §Proposed 1, which claims "at every point it is at least the depth of the tree node being
  built"
- AR-23
- `07` (no case combines constructs)

**Codebase Evidence:**
- `parse_binary` (`parse/expr.rs:74-94`) and `parse_postfix` (`:158-206`) build left-nested trees in
  loops.
- For `((…(1 + 1 …) + 1 …) + 1 …)` with k parenthesis levels of c terms each, the planned counter
  peaks near k + c, but the tree is about k × c deep.
- Probe: k = c = 40 crashes the full pipeline (rc 134, verified by the lead). k = c = 500 crashes
  `--parse-only` in the AST drop (auditor D9).

**The Problem:** Any input that mixes the shapes passes a 1,024 counter with a tree hundreds of times
deeper, so FR-1 fails on every route.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Keep a descent counter for the parser's recursion, and bound each built node's height (1 + the greatest child height; parentheses one level) | Exact; bounds every later stage and the drop | Touches most node-building sites |
| B | Never decrement chain elements until the statement ends | Small | Over-counts wide statements (1,100 elements of `a+1` would be rejected) |
| C | A post-parse iterative height walk, with an iterative or leaked drop | No parser change | Needs a walker over every AST node; the drop is still recursive |

**Recommendation:** Option A. It is the only measure that sees left-nested trees and bounds what
later stages recurse over.

**Resolution:**
- **Decision:** Resolved — delegated: Option A (03-01 §Proposed 2–3).
- **Eligibility:** compiler mechanism inside AR-8/AR-9, refining the delegated AR-23.
- **Evidence:** the probes above; parentheses leave no AST node (02 Gap 1).
- **Rejected:** B over-counts legitimate table-like code; C cannot bound the parser itself and still
  drops recursively.
- **Counterargument:** a missed construction site under-counts. Per-construct boundary pins and a
  debug comparison with a recursive height walk guard it.
- **Confidence:** High; it would change if a stage recursed on something that is not an AST child.
- **Hardening:** Challenger: converged (A, with the descent counter on every recursion cycle).
- **Reopen trigger:** a stack overflow on an input the parser accepted.

### PF-002: Speculative parsing is exponential far below the limit 🔴 CRITICAL

**Dimension:** 8 Security Blind Spots (also 6)
**Location:**
- `03-01` (absent)
- `99` 1.2.3, which measures array literals at the limit
- `01` Security

**Codebase Evidence:**
- `try_lambda` speculates at every `[` (`parse/expr.rs:598-612`).
- `try_type_args` speculates after `name <` (`types.rs:239-247`), and the caller rewinds a closed
  list at `expr.rs:422`.
- `speculate()` lets a failed attempt run to the end and then re-parses (`mod.rs:286-303`).
- Probes, `--parse-only`:
  - nested `[` literals: 40 levels 2.7 s, ×3.4 per 4 levels (lead);
  - `x < y[x < y[…]]`: debug 20 levels 4.9 s, release 22 levels 3.7 s (D8, challenger);
  - the closed-then-rewound variant grows at the same rate.

**The Problem:**
- About 50 nesting levels hang `clc` and the LSP on every keystroke.
- The nesting limit does not help.
- Task 1.2.3 cannot measure array literals at 1,024.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Memoize failed attempts by position, kind, and parser state; count a rewound list as a failure; stop descending once an attempt has failed | Guarantees one attempt per site | Needs a careful key |
| B | A bracket-balanced plausibility pre-scan | Fast on ordinary code | Input can pass the scan and still fail late |
| C | Abort a speculation at its first failure | Small | Does not help `<`, which fails only at its end |

**Recommendation:** Option A.

**Resolution:**
- **Decision:** Resolved — delegated: Option A (03-01 §Proposed 5; ST-56, ST-57).
- **Eligibility:** compiler mechanism. It is a necessary correction: the plan's goal ("no nesting
  hangs") and task 1.2.3 are infeasible without it.
- **Evidence:** the probes and code above.
- **Rejected:** B alone can be beaten; C does not cover `<`.
- **Counterargument:** the memo key must include every piece of state an attempt reads. Pins cover
  `angle_depth` and `pending_gt`.
- **Confidence:** High.
- **Hardening:** Challenger: converged, adding the rewind and the descent guard, both adopted.
- **Reopen trigger:** any parse-time growth faster than quadratic in nesting.

## 🟠 MAJOR

### PF-003: The counter's placement list misses parser recursion cycles 🟠 MAJOR

**Dimension:** 13 Codebase Alignment
**Location:** `03-01` §Proposed 1; AR-23; `07` (no prefix, `?:`, assignment, or postfix case)

**Codebase Evidence:**
- `parse_unary` self-recursion, for prefix operators and `unsafe` (`expr.rs:123-155`).
- `parse_conditional` (`:56-62`) and `parse_assignment` (`:13-29`).
- The postfix loop.
- Probes, `--parse-only` (lead): `!`, `-`, `unsafe`, `?:`, and `=` chains crash at 20,000;
  `f()()()` crashes at 200,000, in `drop_glue`.

**The Problem:** "+1 per recursive descent into an expression, statement, block, or initializer
element" leaves these cycles uncounted.

**Recommendation:** the only viable path. Put a counting point at every child start, so every
recursion cycle passes one: `parse_assignment`, `parse_conditional`, `parse_unary` with every
primary, statements, blocks, `parse_if`, `parse_type`. Pin each construct.

**Resolution:**
- **Decision:** Resolved — delegated (03-01 §Proposed 3; ST-51..ST-53; per-construct pins).
- **Eligibility:** compiler mechanism inside AR-8/AR-9.
- **Rejected:** none viable.
- **Counterargument:** pass-through precedence calls must not count, or the unit inflates. The unit
  is defined in PF-004.
- **Confidence:** High.
- **Hardening:** Challenger: converged (condition on D-A).
- **Reopen trigger:** a parser stack overflow below the limit.

### PF-004: The unit is ambiguous, and as written it counts nested blocks twice 🟠 MAJOR

**Dimension:** 1 Ambiguities (also 3)
**Location:**
- AR-9/FR-2 ("every nesting level counts one") against AR-23 and 03-01 §Proposed 1, which add one
  per statement and one per block
- ST-4
- ST-9 and ST-10, where the type level is unspecified
- 03-06 ("nesting units")

**Codebase Evidence:**
- `parse_statement` → `parse_block` → `parse_statement` (`stmt.rs:13`, `:64`).
- Initializer elements go through `parse_expression` (`expr.rs:461`, `:488`, `:493`).

**The Problem:**
- ST-4, with 1,000 nested blocks, reaches about 2,000 units, so the oracle and the design cannot both
  pass.
- The docs would promise 1,024 while blocks trip at about 512.
- An off-by-one in the type level flips ST-9 and ST-10.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | One unit per level of source nesting, each construct counted once; exact accepted/rejected pins per construct; the type level defined | Matches AR-9 (an owner decision) | Careful wording |
| B | Keep the double counting and restate ST-4 and the docs | No redesign | Contradicts AR-9 |

**Recommendation:** Option A.

**Resolution:**
- **Decision:** Resolved — delegated: Option A (03-01 §Proposed 1; FR-2; the per-construct pins).
- **Eligibility:** mechanism inside AR-9.
- **Rejected:** B contradicts an owner decision.
- **Counterargument:** none material.
- **Confidence:** High.
- **Hardening:** Challenger: converged.
- **Reopen trigger:** a documented limit that differs from the measured threshold.

### PF-005: What happens after the first crossing is unspecified, and contradicts the code 🟠 MAJOR

**Dimension:** 13 Codebase Alignment (also 4)
**Location:** `03-01` §Proposed 3; AR-22; ST-6, ST-8, ST-11

**Codebase Evidence:**
- `report()` suppresses diagnostics while speculating (`mod.rs:230-236`), so a crossing inside
  `try_type_args` would be swallowed and backtracked.
- The placeholder sub-parser is a fresh `Parser` (`expr.rs:562-573`), whose flag is not handed back.
- Unwinding closers at end of file each report E20000.
- `Stmt` has no `Error` variant (`ast/mod.rs:411-431`; `:354` is `TypeKind::Error`).

**The Problem:** "Exactly one E20009 and no other diagnostic" cannot be met. A deep explicit type
argument would surface as E20000.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | A crossing is definitive even while speculating (pushed directly); the sub-parser hands `too_deep` back; after it, no further parser diagnostics, and an abandoned statement returns `None`; type levels count toward the main bound and reset at extents | Correct diagnostic for `f<W<…>>(x)` | Needs the descent guard (PF-002) to avoid false crossings inside failed attempts |
| B | A crossing inside a speculation only fails the attempt, and the re-parse reports it | Cannot produce a false E20009 | Deep explicit type arguments surface as E20000 |

**Recommendation:** Option A.

**Resolution:**
- **Decision:** Resolved — delegated: Option A (03-01 §Proposed 3–4; ST-58, ST-59).
- **Eligibility:** failure and recovery design inside AR-11/AR-22.
- **Rejected:** B gives the wrong diagnostic.
- **Counterargument:** B's safety. The descent guard removes the false-crossing path.
- **Confidence:** Med, until the per-construct pins land.
- **Hardening:** Challenger: converged, with two conditions, both adopted.
- **Reopen trigger:** an E20009 on an input below the limit.

### PF-006: The ST-7 input never reaches expression parsing 🟠 MAJOR

**Dimension:** 3 Logical Contradictions (also 7)
**Location:** `07` ST-7, reused by ST-12, ST-13, and ST-14

**Codebase Evidence:** `return` followed by 500,000 `(` at file level prints 500,001 E20000 in 10–12 s
(D1, D3, D13). Inside `func main(): i32 {` it overflows (rc 134).

**Recommendation:** the only viable fix. The file becomes `module m;`, `func main(): i32 {`, then
`return` and 500,000 `(`.

**Resolution:**
- **Decision:** Resolved — delegated (07 ST-7).
- **Eligibility:** test data that keeps the case's intent.
- **Confidence:** High.
- **Hardening:** none needed.
- **Reopen trigger:** none.

### PF-007: The instance depth cap of 32 contradicts ST-9's accepted 64-level type 🟠 MAJOR

**Dimension:** 3 Logical Contradictions
**Location:** AR-13 and 03-02 (depth 32, tested before recording any instance) against AR-10 and
ST-9 (64 levels accepted)

**Codebase Evidence:** `collect_struct_instances` records `W<W^63<i32>>` from that parameter
(`own/generics.rs:94-120`, `:187-217`).

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Cap = `MAX_TYPE_NESTING` + 32 = 96 | Every writable type instantiates; recursion still gets 32 levels of growth | A deeper path to E10305 (ST-15, ST-21 timing) |
| B | Keep 32; ST-9 expects E10305 | No change to AR-13 | Wrong diagnostic for a type the user wrote |
| C | Lower the written-type limit to 32 | Consistent | Changes AR-10; non-recursive substitution still passes 32 |

**Recommendation:** Option A.

**User Decision:** Option A — "Cap = 64 + 32 = 96" (owner, 2026-12-01; register AR-27).
- **Hardening:** Challenger: diverged from the lead's earlier pick of 128 and proposed 96, which was
  adopted.

### PF-008: The borrow predicates are exponential, so ST-23 can never pass 🟠 MAJOR

**Dimension:** 6 Feasibility (also 7, 8)
**Location:** `07` ST-23; `99` 2.1.2 (which recorded ST-23 as a passing guard); 03-02

**Codebase Evidence:**
- `lend_capable_within`, `can_hold_view_within`, and `can_hold_pointer_within` (`borrow.rs:175-257`)
  recurse into the type arguments and the fields; only `LEND_CAPABLE_DEPTH = 32` bounds them.
- Probe: `id(a)` with `a: W<…<i32>…>` took 0.86 s at 16 levels and 3.5 s at 18 (lead); over 60 s at
  30 (D6, D7).

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | A per-query memo keyed by (type, depth) in the three predicates | Same answers; polynomial | Touches borrow code |
| B | Lower ST-23 to 16 or fewer levels; known limitation and issue | No code | Leaves a hang inside AR-25's objective |

**Recommendation:** Option A, with the same memo for `embeds_by_value`.

**Resolution:**
- **Decision:** Resolved — delegated: Option A (03-02 §Proposed 5; ST-23, ST-62).
- **Eligibility:** compiler mechanism. It is a necessary correction inside AR-25's objective ("no
  instantiation shape exhausts time or memory").
- **Rejected:** B narrows an owner-approved objective.
- **Counterargument:** equality of unshared `Ty` trees has a cost; the size cap bounds it.
- **Confidence:** High.
- **Hardening:** Challenger: converged, keyed by (type, depth).
- **Reopen trigger:** the memo changes an answer (the pin compares them) or emitted C changes.

### PF-009: Instantiated types blow up in the type stage, before any collector cap 🟠 MAJOR

**Dimension:** 2 Implicit Assumptions (also 8)
**Location:** `03-02` (caps only in the ownership collectors); AR-13 ("type-size blow-up with
`P<T,T>`"); AR-25's objective

**Codebase Evidence:**
- 14 nested `dup(…)` calls returning `P<T, T>` take more than 40 s on the full pipeline (lead); 22
  levels in the type stage take 14.6 s and 2.4 GB (D8).
- An 18-deep declaration chain `Sk<T> { f: S(k-1)<P<T, T>>; }` takes 11 s and 268 MB in
  `embeds_by_value` (`sema/items.rs:408-428`).
- A long chain of `let aK = [aK-1];` statements is super-linear (1,500 statements: 3.1 s, 3.5 MB of
  C).

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Apply the depth and size caps where substitution builds instantiated types (generic call results, struct-field substitution), with E10305 and the unknown type after a report; record the linear statement-chain cost as a known limitation with an issue | Closes the shape AR-13 names | E10305's text says "recursive" for a non-recursive program |
| B | Narrow FR-5 and record everything as limitations | No code | Leaves AR-13's named shape open |

**Recommendation:** Option A. E10305 is already the code AR-13 (owner) chose for the size cap.

**Resolution:**
- **Decision:** Resolved — delegated: Option A (03-02 §Proposed 2–3; ST-63, ST-64). The statement
  chain is issue #159 plus a known-limitations row.
- **Eligibility:** inside AR-13 and AR-25.
- **Rejected:** B.
- **Counterargument:** the message wording; the code and its help are unchanged.
- **Confidence:** Med; it would change if the owner wants a dedicated code.
- **Hardening:** Challenger: converged.
- **Reopen trigger:** a legitimate program reports E10305 from a size cap.

### PF-010: The pending literal check misses clearing points, so valid programs would be rejected 🟠 MAJOR

**Dimension:** 4 Completeness Gaps (also 9, 13)
**Location:** `03-03` §Proposed 2; AR-26; `07` (no guard cases)

**Codebase Evidence:**
- Generic arguments are checked without context (`sema/call.rs:693-695`) and then again after
  inference (`:756-777`); the dot route is the same (`:1302`).
- Negation with a context still checks its operand without context (`ops.rs:59`).
- Probes, accepted today: `pick(u, 3000000000)`, `u.pick(3000000000)`, `let m: i32 = -2147483648;`
  (pinned at `generated_c_optimization_spec_test.rs:680`), and `u32(-2147483649)`.

**Recommendation:** the only robust option. Any later integer typing of the same literal removes its
entry; a cast removes its operand's entry; a literal directly under minus records nothing of its own.
Enumerating clearing sites was rejected, because it misses routes.

**Resolution:**
- **Decision:** Resolved — delegated (03-03 §Proposed 2; ST-65, ST-67, ST-68).
- **Eligibility:** mechanism inside AR-26.
- **Counterargument:** a typing route that bypasses the helpers would report falsely; the guard
  cases cover it.
- **Confidence:** High.
- **Hardening:** Challenger: converged (H1, plus the cast clear, which was already in the plan).
- **Reopen trigger:** a false E10202.

### PF-011: "End of each full expression" is undefined in sema 🟠 MAJOR

**Dimension:** 1 Ambiguities (also 4)
**Location:** `03-03` §Proposed 2; AR-26

**Codebase Evidence:**
- Sema has no full-expression hook; one exists only in `own/statement_owners.rs`.
- A lambda block body is checked inline (`sema/expr.rs:289-296`) before `adapt_operands`
  (`ops.rs:136`).
- Probe: `3000000000 + ap(u, (n: u32) => { let z: u32 = n; return z; })` is accepted today and prints
  `3000000001` (D1, D4, D13).
- `let f: f64 = 3000000000;` reports only E10200 today.

**Recommendation:** the only viable option.
- **What to scope:** the pending set, per statement-level check, with a mark and truncate.
- **Nested statements:** they flush only their own entries.
- **When to record:** only with no expected type.
- **Module-level initializers:** they flush at their end.

**Resolution:**
- **Decision:** Resolved — delegated (03-03 §Proposed 2; ST-66, ST-68).
- **Eligibility:** mechanism inside AR-26.
- **Confidence:** High.
- **Hardening:** Challenger: converged.
- **Reopen trigger:** a context that types a literal after its statement ends.

### PF-012: ST-34 and ST-35 use `i64`, which is not a type 🟠 MAJOR

**Dimension:** 7 Testability
**Location:** `07` ST-34, ST-35; the `03-03` table

**Codebase Evidence:** `let x: i64 = 3000000000;` reports E10219 `'i64' is not declared`. The scalars
are listed at `parse/mod.rs:419-435`.

**Recommendation:** the only viable fix: `u32`. Verified: `let x: u32 = 3000000000;` and
`f(3000000000)` with a `u32` parameter both print `3000000000`.

**Resolution:**
- **Decision:** Resolved — delegated (07 ST-34, ST-35; 03-03).
- **Eligibility:** test data that keeps the intent ("annotated contexts unchanged").
- **Confidence:** High.
- **Hardening:** none needed.
- **Reopen trigger:** none.

### PF-013: The remainder is released at scope exit, not at statement end as AR-20 states 🟠 MAJOR

**Dimension:** 13 Codebase Alignment (also 3, 7)
**Location:**
- AR-20
- `02` Gap 4
- `03-04` §Code ("No change is planned … R2 releases statement temporaries at statement end")
- `07` ST-37..ST-41
- `99` Phase 4 (medium)

**Codebase Evidence:**
- With the Tok fixture under ASan (D1, D7, D9, D13), `let t: Tok = makePair(1,2).a; show(t);
  println("end");` prints `use 1, end, drop 1, drop 2`.
- The emitted C frees `__cl_owned0.b` at the function cleanup, after `println("end")` (lead,
  `rel.c:801`, `:814`). Only `return mk().a` releases at its statement.
- D10 also raised Phase 4's open-ended `own/` fix, which had no stop rule.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | The spec keeps the statement-end rule (PF-040); the late release becomes a known limitation and an issue; the ST cases pin acceptance, exactly-once release, field order, and ASan, not timing; no lowering change | Spec consistent; no test changes | The spec promises more than the compiler does |
| B | Implement statement-end release in `own/` and amend tests whose drop order moves | Fulfils AR-20 | A lowering change across ~430 uses |
| C | The spec codifies scope-exit release | Matches the compiler | Contradicts PF-040 and spec/17 |

**Recommendation:** Option A.

**User Decision:** Option A — "Spec rule + known limitation" (owner, 2026-12-01; register AR-29).
- **Applied:** issue #157 filed; 03-04 rewritten; ST-37..ST-42 re-specified; task 4.1.2 stops and
  goes back to the owner if a shape is rejected, leaks, or is released twice.
- **Hardening:** Challenger: converged.

### PF-014: The 03-04 spec amendment text is wrong or incomplete 🟠 MAJOR

**Dimension:** 3 Logical Contradictions (also 12)
**Location:** `03-04` §Spec amendments and §Error Handling

**Codebase Evidence and problems:**
- **The E10026 trigger.** The proposed text ("…or out of a place that is not a temporary") makes the
  legal top-level field move of STR-11 E10026, read one way, or inverts AR-20, read the other (D3,
  D12).
- **STR-12 and the examples.** STR-12 (`spec/07:107`), the examples (`spec/07:116-117`), and
  `spec/03:146` are missing, though each says nested paths are E10026.
- **"Array literal".** It is not in AR-20 or FR-7. `[mk(1)][0].a` is accepted today while
  `mka()[0].a` is E10026, and neither is pinned (lead probes).
- **Invalid syntax.** `unsafe { mk() }.a` is E20000; the expression form is `(unsafe mk()).a`.
- **Release order.** "In reverse creation order" governs statement temporaries; a temporary's own
  fields drop in declaration order (O2; D1).

**Recommendation:** the only viable path.
- **Trigger text:** "neither a top-level field of an owned local or `take` parameter nor a field path
  out of a temporary".
- **The list:** the AR-20 list exactly, with `.` projections only; an index stays E10026.
- **Missing places:** amend STR-12, the examples, and `spec/03:146`.
- **Order:** "remaining fields in declaration order (O2)".
- **First line:** keep it; E10026 fires only where it stays accurate.
- **Tests and limitations:** pin `mka()[0].a`; record `[mk(1)][0].a` as a known limitation citing
  #150, where a comment was added.

**Resolution:**
- **Decision:** Resolved — delegated (03-04; ST-69).
- **Eligibility:** wording that carries out AR-20 faithfully; no new rule.
- **Counterargument:** keeping a first line that mentions only top-level fields; it is explained in
  03-04.
- **Confidence:** High.
- **Hardening:** Challenger: n/a.
- **Reopen trigger:** the owner wants `[x][0].a` admitted.

### PF-015: AR-21 contradicts spec/04 §16 and an earlier owner ruling (R-6) 🟠 MAJOR

**Dimension:** 13 Codebase Alignment (also 3)
**Location:** AR-21; `03-05`; `01` FR-8; `07` ST-46, ST-47

**Codebase Evidence:**
- `spec/04-expressions.md:376-379`: "a local `const` may also have a runtime initializer (V2), and a
  module-level `let` initializer is runtime too; neither is a constant context".
- `plans/def-critical-major-closeout/00-ambiguity-register.md` AR-23 (preflight R-6, 2026-10-24): the
  owner chose spec/04, so a module-level `let embed` reports E10213.
- AR-21 cited only spec/13 and left spec/04 unamended (D11).

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Follow R-6 and spec/04: E90006 in spec/04's constant contexts; a local `const` and a module `let` keep E10213 | No spec/04 change; no st33const or st33global changes | Reverses AR-21 |
| B | Keep AR-21 and amend spec/04 with an `embed` exception | Follows spec/13's examples | A further spec ruling; supersedes R-6 |

**Recommendation:** Option A.

**User Decision:** Option A — "Follow R-6 / spec/04" (owner, 2026-12-01; register AR-28; AR-21 is
superseded).
- **Hardening:** Challenger: converged.

### PF-016: The `embed` mechanism depends on a report order the code does not have 🟠 MAJOR

**Dimension:** 5 Dependency Issues (also 13)
**Location:** `03-05` §Code; `99` 5.2.1 (lists only `sema/expr.rs` and `consts/mod.rs`)

**Codebase Evidence:**
- `check_global` runs `require_constant` (the folder, which reports E10224) before
  `check_into_slot` reaches the `embed` arm (`sema/items.rs:154-157`).
- Array extents reach only the folder (`items.rs:163-178`, `:280`). Today `u8[len(embed(..))]`
  reports E10224 only, and `case len(embed(..))` reports E10224 and E10213 (D2, D13).
- The local-`const` path never sets the flag (`sema/stmt.rs:164-186`).

**Recommendation:** the only viable path.
- **One reporter:** the folder recognizes `embed` wherever it folds and reports E90006 itself, once
  per site.
- **Sema:** it sets the constant context for `case` labels and enum member values.
- **Task scope:** 5.2.1 lists `sema/{expr,stmt,items}.rs`.
- **Tests:** ST-71 and ST-72 cover extents and `case` labels.

**Resolution:**
- **Decision:** Resolved — delegated (03-05 §Code; 99 5.2.1).
- **Eligibility:** mechanism inside AR-18 and AR-28.
- **Confidence:** High.
- **Hardening:** Challenger: converged (it is J2's mechanism).
- **Reopen trigger:** an `embed` site with zero or two diagnostics.

### PF-017: The stack measurement cannot run as ordered, and has no method 🟠 MAJOR

**Dimension:** 6 Feasibility (also 11, 7)
**Location:** `99` 1.2.2 → 1.2.3; `03-01` §Proposed 5; AR-12 (formula) against 03-01 §5 (a
different formula); the Windows step

**Codebase Evidence:**
- After 1.2.2 the pipeline runs on a fixed `const` stack, so `ulimit -s` no longer applies, and the
  Windows main-thread stack is fixed at link time.
- No override exists, and adding one would be new product surface (D5, D6, D11, D2).
- Base debug cost at 1,000 levels: calls about 87 MB, `f(…).v` about 149 MB.
- Nothing checks the 4x margin. The Windows inputs, runner, and pass rule were undefined (D5, D7).

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Measure before wiring: Linux debug `ulimit -s` search on the bounded parser; Windows per-level cost from the release overflow depth; one formula; a margin unit test at a quarter of the stack; temporary instrumentation only; a defined Windows runner and record | No product knob; the margin is proven | Windows numbers come from a build without the thread |
| B | Wire with a placeholder and rebuild per trial size | Measures the final shape | Many rebuilds, especially on Windows |
| C | A runtime override for measurement | Easy to measure | New product surface |

**Recommendation:** Option A.

**Resolution:**
- **Decision:** Resolved — delegated: Option A (03-01 §Proposed 7; 99 1.2.3–1.2.5; 03-06 §Gates).
- **Eligibility:** implementation sequencing and testing strategy inside AR-12.
- **Rejected:** B is costly; C adds a product surface.
- **Counterargument:** Windows frames may change later. The head `make dist` binary is re-run at
  full stack.
- **Confidence:** High.
- **Hardening:** Challenger: converged (including the LSP walkers and the drop of a maximum-height
  tree in the measurement).
- **Reopen trigger:** a crash at the limit on any build.

### PF-018: Nested loops hang the ownership check, contradicting the plan's claims 🟠 MAJOR

**Dimension:** 2 Implicit Assumptions (also 6, 8)
**Location:** `01` Security; `99` success criterion 5; the 00-index feature line

**Codebase Evidence:**
- `loop_entry_state` (`own.rs:1685-1739`) re-checks each loop body, and `own/loops.rs:28` and `:76`
  check it again.
- Probes: 10, 12, and 14 nested `while` take 0.20, 0.77, and 3.2 s (lead); release, 20 levels take
  36.8 s (D2, D6).

**Options:**

| Option | Description |
|---|---|
| A | Narrow the claims to the hangs this plan bounds; known limitation; issue |
| B | Extend the scope to cache the loop fixpoint |

**Recommendation:** Option A, because it is outside AR-1's five findings.

**User Decision:** Option A — "Narrow claims + issue" (owner, 2026-12-01; register AR-30).
- **Applied:** issues #156 (nested loops) and #159 (inferred statement chains); FR-1, the Security
  section, success criterion 5, and the index feature line narrowed. Under the AGENTS.md prime
  directive, both rows were added now to `docs/known-limitations.md` §8 and the site summary,
  because they describe current behavior this plan does not change.
- **Hardening:** Challenger: converged.

## 🟡 MINOR

### PF-019: The wrapping layer, the test threads, the failure paths, and the panic message 🟡 MINOR
**Dimension:** 2 Implicit Assumptions
**Evidence:**
- **Wrapping layer.** 03-01 wraps both `driver::run` and the `clorraine` entry, but
  `clorraine/build.rs:81` calls `driver::run` in process, which nests two large stacks. Tests call
  `driver::run` in process too (`c_name_integrity_impl_test.rs:270`).
- **Test threads.** The debug parser needs about 7–8 KB per level, so in-process tests at the limit
  overflow libtest's 2 MiB threads (D2, D13).
- **Failure paths.** The helper exits the process itself, so its failure path is untestable (D7).
- **Panic message.** An unnamed thread prints `thread '<unnamed>' panicked` (D2, D6, D13).

**Resolution:**
- **Decision:** Resolved — delegated:
  - wrap the three binary entry points only;
  - split out `spawn_with_stack(...) -> io::Result<T>`, which is unit-testable;
  - name the thread `main`;
  - run tests at the limit on the helper or in the binary (03-01 §Proposed 6; 07 §Implementation
    tests).
- **Confidence:** High.

### PF-020: Existing pins and lists that the plan never names 🟡 MINOR
**Dimension:** 4 Completeness Gaps
**Evidence:**
- `dx_tooling_impl_test.rs:53` asserts 117 live registry rows; that becomes 118 in Phase 1 and 119 in
  Phase 5. The plan's own checklist forbade the change.
- `stage_spec_test.rs:30-49` (`UNACCEPTABLE_CODES`) must gain E20009 and E90006 (D4, D5).

**Resolution:**
- **Decision:** Resolved — delegated (tasks 1.1.1 and 5.1.1; the 07 checklist names these pins).
- **Confidence:** High.

### PF-021: Collector details: shared state, spans, citations, stale comments 🟡 MINOR
**Dimension:** 13 Codebase Alignment
**Evidence:**
- **Duplicate reports.** `collect_struct_instances` runs twice and `collect_ir_instances` once with
  no early return (`own.rs:532`, `:572`, `:577`), so one program can get two or three E10305s.
- **Partial set.** The per-instance audits would run on a partial set (`own.rs:581-645`,
  `own/instance_check.rs`).
- **Missing spans.** `record_instance` and `record_struct_type` take no span, and IR calls have none
  (`ir.rs:570-572`).
- **Wrong citations.** The containment check was cited at `sema/call.rs:790`/`:1321`, which are on
  the inferred path; the explicit branches are `:631-649` and `:1219-1238` (verified).
- **Stale comment.** `own/generics.rs:9-10` goes stale.
- **Off-by-one wording.** FR-5 said "at depth 32"; the rule is "> 32".

**Resolution:**
- **Decision:** Resolved — delegated:
  - a `tripped` flag and an early return in `own::check`;
  - threaded `Instr` and field spans;
  - corrected citations;
  - both comments corrected;
  - "depth 96" stated as a cap (03-02 §Proposed 4).
- **Confidence:** High.

### PF-022: Test-harness gaps 🟡 MINOR
**Dimension:** 7 Testability
**Evidence:**
- **ASan discovery.** The new suite needs its own `RDC_ASAN` branch, or `make asan` skips it
  silently (Makefile:234-238).
- **Fixture.** The `Tok` fixture lives only in `evaluation_order_and_temporaries_spec_test.rs:895-962`.
- **Memory measurement.** ST-22's RSS has no mechanism: no `/usr/bin/time` in the image, no
  `getrusage` in std, and `ulimit -v` counts the stack reservation.
- **Missing test target.** `front_end_limits_impl_test` did not exist until task 1.3.1, so the
  task-verify command would fail.
- **Untestable failure path.** FR-4's failure path could not be triggered (D5, D7, D10, D11, D13).

**Resolution:**
- **Decision:** Resolved — delegated:
  - the suite's `RDC_ASAN` branch;
  - the copied fixture;
  - `VmHWM` polling;
  - both suites created in 1.1.1;
  - `spawn_with_stack` unit tests (07 §Testing Overview; 99 1.1.1).
- **Confidence:** High.

### PF-023: ST expectations that are not concrete, or whose spelling is invalid 🟡 MINOR
**Dimension:** 1 Ambiguities
**Evidence:**
- ST-1 and ST-3 (whether "prints" means the exit status or output);
- ST-17 and ST-18 ("runs");
- ST-38 (field order);
- ST-41 and ST-42 (no sequence; `mk<T>` undefined);
- ST-16 (`raw T(&x)` reports E10601 and E10603);
- ST-14 (no `exit` notification);
- AC-2 ("each failed before its fix", against the guard cases);
- ST-50 tests a Phase 1 code in Phase 5 (D1, D7, D11).

**Resolution:**
- **Decision:** Resolved — delegated:
  - every case rewritten with full programs and outputs;
  - guards marked;
  - AC-2 reworded;
  - ST-50 moved to Phase 1, with ST-70 (`--explain E90006`) in Phase 5.
- **Confidence:** High.

### PF-024: Gates and reviewers do not match AGENTS.md 🟡 MINOR
**Dimension:** 11 Ordering & Sequencing
**Evidence:**
- **Phase 5 auditor.** Phase 5 lacked the memory-safety auditor, which the language-rule dispatch
  requires.
- **Phase 5 diff.** 07 required an emitted-C diff in Phase 5 that no task ran.
- **Phase 2 auditor.** Phase 2 (instance sets and borrow predicates feed emission) lacked the
  emission-integrity auditor.
- **Task-verify evidence.** It cited `stage_spec_test`, which the task-verify command did not run
  (D3, D12).

**Resolution:**
- **Decision:** Resolved — delegated (03-06 §Reviews and §Gates):
  - an empty emission diff in Phases 1, 2, 3, and 5;
  - the auditors added;
  - `stage_spec_test` added to the task-verify command.
- **Confidence:** High.

### PF-025: Spec chapter code tables and the chapter-01 row 🟡 MINOR
**Dimension:** 12 Consistency
**Evidence:**
- `spec/01-lexical.md` §12 lists every E200xx code, and `spec/13` §7 lists chapter 13's codes; the
  plan updated only spec/14.
- 02 listed `spec/01-lexical.md` for change with no ruling (D10, D12).

**Resolution:**
- **Decision:** Resolved — delegated: E20009 in spec/01 §12, E90006 in spec/13 §7, and 02 names the
  table only (03-01, 03-05, 02).
- **Confidence:** High.

### PF-026: Known-limitations rows: issue citations and missing rows 🟡 MINOR
**Dimension:** 4 Completeness Gaps
**Evidence:**
- **Citations.** Since dd51e13e every fixable row cites an issue; the nesting and `embed` rows had
  none.
- **clang.** Clang's default 256-bracket depth sits next to the vbcc row (D2, D6; documented
  default, not run).
- **Existing rows.** The #108, #110, and #136 rows and the statement-owner row (`:308`) relate to the
  new field-move rule.
- **LSP.** The LSP walkers on an accepted deep file were not tested (D4).
- **Stack reservation.** The address-space reservation interacts with `ulimit -v` and strict
  overcommit (D2).

**Resolution:**
- **Decision:** Resolved — delegated:
  - citations: #158, #50, #156, #157, #159, and #150 (the #150 and #50 comments were added); the
    nesting and type limits are a design limit with no issue (iteration 2: #147 is the IR backend
    boundary, not iterative front-end walks);
  - the stack-reservation and conservative-borrow rows;
  - ST-60 for the LSP (03-06 §Docs; 03-04 §Known limitations).
- **Confidence:** High.

### PF-027: Naming and cross-reference drift 🟡 MINOR
**Dimension:** 3 Logical Contradictions
**Evidence:**
- **Task numbers.** 03-01 cited task 1.2.4 and 03-02 cited 2.2.3 for measurements.
- **Type names.** `Token::Int` (the type is `TokenKind::Int`) in 02, 03-03, and 99.
- **AR range.** 01 cited AR-1..AR-21.
- **Test labels.** `st33const` names a different case in the spec and impl files.
- **Template placeholder.** `'<name>'` against the registry's `'{name}'`.
- **Units.** "Nesting units" against "levels".
- **Column name.** "trigger" for the §13 "Feature" column.
- **Compatibility note.** 01 said `embed` "E10224 → E90006" with E10213 unclear.
- **Dependencies.** "Independent" phases, against Phase 1 → Phase 2.
- **Statement node.** A "statement `Error` node" that does not exist (D1, D3, D12, D13).

**Resolution:**
- **Decision:** Resolved — delegated: corrected throughout in the rewrite.
- **Confidence:** High.

## 🔵 OBSERVATION

### PF-028: Issue close-out was not sequenced after the push 🔵 OBSERVATION
**Dimension:** 11 Ordering & Sequencing
**Evidence:** No task pushes, and 6.1.3 closes public issues (D11).

**Resolution:**
- **Decision:** Resolved — delegated: 6.1.3 runs once the phase commits are on `origin/main`, with
  the owner's approval to push, and cites the hashes (03-06; 99).

---

## Iteration 2 — verification re-scan

> **Previous iteration**: 28 findings, all resolved and applied
> **This iteration**: 1 🟠 reopened (PF-010) and 10 partial fixes reopened under their existing identifiers; no new root cause, so no new `PF` number
> **Carried forward**: none; every reopened finding was fixed and checked directly

Two independent verifiers ran.
- **V1** checked every resolution against all twelve documents. It counted 40 task lines (10, 9, 7,
  5, 6, 3), confirmed unique ST definitions, and checked the AR, issue, and E-code references.
- **V2** re-checked every new code reference (about 90; most held) and probed the guard ST cases at
  HEAD:
  - ST-9, ST-17, ST-18, ST-29..ST-35, ST-46..ST-48, and ST-65..ST-69 all matched 07 exactly;
  - ST-68 already passes, so it is now marked a guard.

**Reopened (iteration 2 evidence; fixed):**
- **PF-010 🟠** (V2-001, V2-002). A literal whose fit is decided per instance in a generic body would
  get a false E10202. Two cases:
  - in `func h<T>(x: T): T { return pick(x, 3000000000); }`, the re-check skips a parameter that
    still names a type parameter (`sema/call.rs:766`);
  - for `x == 3000000000` with `x: T`, `adapt_literal` (`ops.rs:238-245`) does nothing.

  Both compile today. **Fix:** a type-parameter context records no pending entry; the inference
  re-check (`:756-777`) or the deferred per-instance check (`:835-850`, `:1379-1385`;
  `sema/expr.rs:549-555`) decides the fit. The dot route types a receiver-bound literal at
  `:1292-1298`, not `:1302`. Guard ST-74 is added and probed: it prints `3000000000 false`. 03-03,
  02, 01 FR-6, and 99 Phase 3 are updated.
- **PF-001** (V1). The debug height-walk comparison is now an implementation pin (07).
- **PF-005** (V1-010). The AR-22 row is marked refined: an abandoned statement returns `None`.
- **PF-015** (V2-006). The module-`const` test spans `:369-407`, and its `st33control` case is
  unchanged.
- **PF-016** (V1-002, V2-004, V2-005). Enum member values:
  - added as a position, with ST-73, an Error Handling row, a 02 baseline (E10224 only), and the
    compatibility and CHANGELOG text;
  - they reach only the folder (`sema/items.rs:93`), so sema's flag is set only around a `case` label
    (`sema/stmt.rs:283-284`);
  - a `case` label no longer also reports E10213.
- **PF-017** (V1-003, V1-004, V1-005):
  - the margin test runs the full `driver::run` pipeline, through emitted C;
  - the worst base construct is `f(…).v` (about 149 KB per level in debug, which suggests 1 GiB);
  - Windows has a rule for a construct that does not overflow below the limit;
  - 02's stack table is headed "at 1,000 levels".
- **PF-021** (V1, V2-003, V2-009):
  - FR-5 says "deeper than 96 type levels", and 03-02 states that 96 is accepted and 97 is rejected;
  - spans: `terminator_span` for terminator values; the declaration's `name_span` for an instance's
    parameters, locals, and temporaries; the direct `record_call_instance` call (`:1044`);
  - the containment constructors are struct, array or slice, `raw`, `Box`, `func`, and closure
    (`TyKind` has no nullable or slice variant), built on `types::contains_param`.
- **PF-022** (V1-008, V2-007). The fixture comes from `:895-962` and `:2607-2614`; `show`,
  `consume`, and `makeOuter` are new helpers.
- **PF-023** (V1-001). ST-37..ST-42 and ST-68 are marked guards, and ST-5 is noted as passing on the
  base. AC-2, the 07 checklist, and tasks 1.1.2 and 3.1.2 state that the accepted sizes of
  ST-1..ST-5 may already pass, with ST-6 as their failing counterpart.
- **PF-024** (V1-011). Task 3.3.2 names the empty emitted-C diff.
- **PF-026** (V1-009). #147 is no longer cited; the nesting limit is a design limit.
- **PF-027** (V1-006, V1-007, V1-012, V2-008):
  - ST-61 is marked unused;
  - AR-21 is cited only as superseded by AR-28;
  - the 03-02 §5 heading says "polynomial";
  - the radix site count is about 40 sites in 20 files (`parse/tests.rs` has none).

## Iteration 3 — bounded check of the reopened 🟠

Scope: PF-010's fix and its direct dependents only (03-03 §Proposed 2, 02 Gap 3, 01 FR-6, 07 ST-74,
99 Phase 3).
- The wording is consistent across all five places, and no "both routes" text remains.
- An untyped `let a = 3000000000;` inside a generic body is not a type-parameter context, so it still
  reports E10202.
- ST-74, written exactly as 07 specifies, compiles and prints `3000000000 false` with the current
  `clc`.

No new or remaining 🔴/🟠 findings.

## Out-of-scope notes (not findings)

- **Not re-litigated.** AR-2 (iterative rewrites excluded), AR-5 (`embed` not implemented), and
  AR-10/AR-12 (the limits) stand.
- **Known limitation, not code.** The `E10213` help text ("use it in `const` or a module-level
  initializer") predates this plan and was recorded by R-6; it is left unchanged.
- **Owner-ruled scope.** The ownership loop fixpoint (#156) and inferred statement chains (#159) are
  out of scope by ruling AR-30.

## Adversarial checklist

- **Assumption I might be confirming:** that a height bound of 1,024 is enough for every later stage
  on every build. The margin unit test and the measurement at the limit, including the LSP walkers
  and the drop, are the proof. A stage that recurses more than once per AST level would show up
  there.
- **External standard unverified:** clang's default `-fbracket-depth` of 256 is quoted from clang's
  documentation, not run, because there is no clang on the host. The `--parse-only` path of Rust's
  `drop_glue` was observed, not reasoned from memory.
- **Expert objection:** a compiler engineer might prefer making the recursive stages iterative (the
  #147 track) to bounding them. AR-2 excluded that, and the bound stays valid after #147.
