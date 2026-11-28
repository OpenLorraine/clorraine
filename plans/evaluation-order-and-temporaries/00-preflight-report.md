## Preflight Report: Evaluation Order and Temporaries (implementation plan)

> **Status**: ✅ PREFLIGHT PASSED — all 39 findings resolved (iteration 2 verification and a bounded iteration 3 below)
> **Iteration**: 3 (first scan, fixes applied, verification re-scan, bounded check of its two majors)
> **Artifact**: implementation plan at `plans/evaluation-order-and-temporaries/` (all eleven documents)
> **Audited revision**: commit `2638cc78`; blobs `00-ambiguity-register.md` 55179fa9, `00-index.md` 699c8b05, `01-requirements.md` e7b1b6ec, `02-current-state.md` ba57b589, `03-01-updates.md` 40e147e9, `03-02-evaluation-order.md` 0f8f916b, `03-03-statement-temporaries.md` 5193b595, `03-04-module-initializers.md` a1043978, `03-05-docs-and-gates.md` c361c6c1, `07-testing-strategy.md` 1c990bb0, `99-execution-plan.md` 89ad04c7
> **Codebase Grounded**: compiler at `2638cc78`, unchanged under `compiler/`, `stdlib/`, `spec/` since the plan's baseline `a995cd87`; about 150 file:line references checked (136 held, 11 wrong or stale, 1 unverified, corrected below); about 60 host probes with the release `clc` (plain, `-O2`, ASan, UBSan, `stdbuf` for crash cases) and m68k GCC/vbcc probes in `clorraine-sdk:windows-cli`
> **Independence**: uniform-effort (five clustered general agents with the preflight-auditor brief, two blind design challengers, one iteration-2 verifier; same model family as the planner)
> **Mode**: `--auto-design` (policy version 1, root invocation `ad-pf-eot-5c1d8e27`), strict scope; fixes applied under the user's `--auto-commit` instruction
> **Last Updated**: 2026-11-29

⚠️ The plan was written in an earlier session (2026-11-28) by the same model family. A fresh
session, independent clustered auditors, and two blind challengers reduce the same-agent bias
risk; they do not remove it. The plan changes when every owned temporary is released, which is
memory-safety critical, so a human compiler reviewer is worth adding before Phase 3.

Audit target: the eleven plan documents. Context documents (evidence only): `spec/03`, `spec/04`,
`spec/05`, `spec/06`, `spec/08`, `spec/12`, `spec/14`, `spec/17`, `compiler/src/**`,
`compiler/tests/**`, `compiler/runtime/shim_host.c`, `compiler/runtime/shim_hosted_amiga.c`,
`stdlib/std.amiga.{intuition,exec,audio}.clo`, `stdlib/std.mem.clo`, `stdlib/std.io.clo`,
`tools/perf/compile_time.py`, `Makefile`, `docker/Makefile`, `docs/known-limitations.md`,
`site/`, `plans/independent-assessment/probes/**`, `plans/00-roadmap.md`, AGENTS.md. Modification
set: the plan folder and `plans/00-roadmap.md`.

Domain lenses: compiler and language (evaluation order, lifetimes, IR lowering, emitted C), with
memory safety as the security boundary; data and migration does not apply (the emitted C is
regenerated on every build; no persisted format). The plan's coverage map selected the same.

### Codebase Context Summary

**Tech Stack:** std-only Rust workspace (`compiler/`), C99 runtime shims, emitted C built by host
GCC, m68k GCC (nix20, nix13, `-fwrapv`), and vbcc.
**Architecture:** `clc` pipeline lex → parse → load/resolve → sema → own (IR lowering, ownership,
NLL liveness) → codegen. Generated owners `__cl_ownedN` are moved to the function body scope
(`own/lower.rs:7171-7186`); statement temporaries drain per statement through `pending_releases`
(`own.rs:2222-2295`), copied onto every early edge (`own.rs:2253-2262`,
`own/statements.rs:1855-1890`). Module initializers are lowered by codegen's own walk
(`codegen/program.rs:1227`, `lower_global` `:3794`) with an existing retained-owner test
(`init_retain_owners`, `:1236-1241`). The borrow checker's `is_lend_candidate`
(`borrow.rs:108-125`) already treats handles, `raw`, `cstring`, `Box`, and `Array` as lifetime
candidates; the plan's `may_carry_view` (`own/lower.rs:4557-4569`) does not.
**Key Files Examined:** `own/{lower,call,expr,statements,loops,liveness,flow,instance_check}.rs`,
`own.rs`, `ir.rs`, `borrow.rs`, `codegen/{expr,guards,function,cleanup,control,program,render,init}.rs`,
`codegen.rs`, `sema/{ops,stmt}.rs`, the runtime shims, `stdlib/std.{mem,io,text}.clo` and the
Amiga wrappers, the spec suites the plan pins (`codegen_run`, `stage`, `non_lexical_lifetimes`,
`conditional_projection_residue`, `def_zero_critical`, `eval_emission_integrity`,
`store_emission_integrity`, `c_name_integrity`, `borrow_store_integrity`), the 18 impl suites with
`__cl_owned` pins, `tools/perf/compile_time.py`, the probe runner `probes/WS1/probe.py`.

**Confirmed claims:** every gap probe of 02 reproduces (`2 1`, `321`, late drops, `read 0`, the
UBSan overflow at `return ++y;`, the loop use-after-free, `E10035` naming `'__cl_owned0'`); the
spec/04 §3, §4, §11 readings; 49 tasks; AR-1..AR-28; the ST expected values computed from the
stated rules; the language forms the ST cases use (`first<i32>(…)`, `getF(1)(say(2))`, a user
`struct Box`, an immediately invoked `[borrow x]` lambda, `-32768` as `i16`, `unsafe &cell`); the
roadmap rows PLAN-51, DEF-583, DEF-584, DEF-602.

### Summary by Dimension

| # | Dimension | Findings | Highest Severity |
|---|-----------|----------|-----------------|
| 1 | Ambiguities | 4 (PF-006, PF-025, PF-026, PF-039) | 🟠 |
| 2 | Implicit Assumptions | 2 (PF-009, PF-034) | 🟠 |
| 3 | Logical Contradictions | 3 (PF-004, PF-005, PF-027) | 🟠 |
| 4 | Completeness Gaps | 1 (PF-008) | 🟠 |
| 5 | Dependency Issues | 2 (PF-017, PF-038) | 🟡 |
| 6 | Feasibility Concerns | 0 (no complexity escalation) | — |
| 7 | Testability | 8 (PF-013, PF-014, PF-015, PF-019..PF-023) | 🟠 |
| 8 | Security Blind Spots | 3 (PF-001, PF-002, PF-035) | 🔴 |
| 9 | Edge Cases | 1 (PF-003) | 🔴 |
| 10 | Scope Creep Indicators | 1 (PF-024) | 🟡 |
| 11 | Ordering & Sequencing | 3 (PF-007, PF-018, PF-037) | 🟠 |
| 12 | Consistency | 4 (PF-028..PF-031) | 🟡 |
| 13 | Codebase Alignment | 7 (PF-010, PF-011, PF-012, PF-016, PF-032, PF-033, PF-036) | 🟠 |

### Summary by Severity

| Severity | Count | Status |
|----------|-------|--------|
| CRITICAL | 3 | all resolved (delegated, challenger converged) and applied |
| MAJOR | 14 | all resolved (delegated; the challengers agreed on 10, settled PF-006 and PF-007 where the lead had not picked, and diverged on PF-013, whose challenger pick was adopted; PF-036 from iteration 2) and applied |
| MINOR | 22 | all resolved (delegated) and applied (PF-037..PF-039 from iteration 2) |
| OBSERVATION | 0 | — |

Every resolution below is `Authority: AI — delegated by --auto-design`, policy version 1, root
invocation `ad-pf-eot-5c1d8e27`, eligibility "compiler mechanism, testing strategy, or
implementation sequencing inside the confirmed scope (issue #41 and the user's AR-3..AR-7, AR-25,
AR-27, AR-28)". None changes `spec/`, a spec test, or a user ruling, and none accepts risk: the
one case left outside the memory-safety guarantee (PF-005) is the spec's own deferral (spec/12 §7,
`stores`). Hardening: challenger 1 received PF-001..PF-010, PF-012, PF-013, PF-016 without the
picks; challenger 2 received PF-011, PF-014, PF-015. The register's §Preflight amendments records
the reopened and refined decisions.

---

### PF-001: The view-carrying rule misses a lend handed onward through a callee 🔴 CRITICAL

**Dimension:** Security Blind Spots · **Location:** AR-8; 01 Terms and FR-3; 03-03 §View-carrying statements
**Codebase Evidence:** `func add(borrow xs: Array<str>, v: str): void { xs.push(v); }` is accepted today (against BR-5); `add(borrow xs, view(stringOf("hello")))` followed by a read of `xs` prints `after`, `hello` and is ASan-clean; simulated with the plan's statement-end drain it is a heap use-after-free. The same holds inside an `if` condition, for `unsafe { *p = view(stringOf("x")); }` (not "a binding, element, or field"), and for `st(q, view(..))` where `st(p: raw str, v: str)` writes `*p = v` (challenger probe).
**The Problem:** none of the three clauses (store, `take`, return) sees these transfers, so the plan would free storage a named binding still reads — a silent use-after-free in accepted, correct programs, against 01 §Security and AR-8's own objective.

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Clause (iv): a writable lend of a lend-capable place that outlives the statement, or a `raw` argument whose pointee is lend-capable; clause (i) over every assignment target | closes every found path; keeps WS2/260 (its temporary `File` is the statement's own owner) | still an enumerated list |
| B | Clause (iv) over every writable lend | simpler | keeps 260's `File` open: ST-31 fails |
| C | Reject the storing callee (BR-5) | principled | rejects accepted programs; out of strict scope |

**Recommendation:** Option A.
**Resolution:** Authority: AI — delegated. Decision: A, with the challenger's `raw`-argument path. Rejected: B, C. Strongest counterargument: a later fifth path is again silent (reopen trigger). Confidence: Med-High. Hardening: challenger converged and added the `raw` path. Applied: AR-8 amendment; 01 Terms (lend-capable, view-carrying); 03-03 §View-carrying statements; ST-37(g), (h), (j), (k); task 3.2.2.

### PF-002: The type test misses `Array<str>` and handles 🔴 CRITICAL

**Dimension:** Security Blind Spots · **Location:** 03-03 §View-carrying statements ("`may_carry_view` extended to `raw T`, `T?`, `Box<T>`"); AR-8
**Codebase Evidence:** `struct Array<T> { data: Buffer; count: usize; }` (`stdlib/std.mem.clo:23-26`); `may_carry_view` recurses only into fields (`own/lower.rs:4557-4569`), so `Array<str>` is false; `let ys: Array<str> = one(view(stringOf("hello")))` is ASan-clean today and a use-after-free under the plan. `is_lend_candidate` (`borrow.rs:108-125`) already lists handles, `raw`, `cstring`, `Box`, `Array`.
**The Problem:** a `let` that stores a view-holding container is drained while the container still points into the owner.

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | One shared lend-capable predicate in `borrow.rs`: leaves `str`, `static str`, `cstring`, `T[]`, `raw`, handles, `Box`; look through fixed-array elements, struct fields, `T?`, type arguments; type parameters count | one test for the checker and the init walk; covers containers and retained-pointer handles | coarser: every handle store keeps today's placement |
| B | Extend `may_carry_view` by type arguments only | narrower | the handle cases of PF-005 stay a use-after-free |

**Recommendation:** Option A (not `is_lend_candidate` verbatim: it counts every fixed array, `i32[4]` included).
**Resolution:** Authority: AI — delegated. Decision: A as refined by the challenger. Rejected: B. Confidence: High on type arguments, Med-High on handles. Hardening: challenger converged and refined the leaf set. Applied: 03-03 (`is_lend_capable`), 01 Terms, ST-37(i), task 3.2.2, 02 §The view test.

### PF-003: Element-loop iterables are freed on `continue` and before a body `defer` 🔴 CRITICAL

**Dimension:** Edge Cases · **Location:** AR-11; FR-5; 03-03 §The release list (step 3 "copies it onto every early edge"); AR-12
**Codebase Evidence:** the iterable's temporary is a pending release (`materialize_value_type`, `own/lower.rs:4906-4909`, from `own/loops.rs:666`); `check_continue`/`check_break` (`own/statements.rs:1855-1890`) and the return path emit every pending release (`own.rs:2253-2262`). Probes: `for (borrow t in two())` over `Tok[2]` segfaults after `continue` and when a body `defer` reads `t` after `return` (`drop 1`, `drop 2`, then a crash), and an inner loop's `continue` frees its own iterable. The plan would add the iterable's owners to the same pending list, extending the defect to views (C4 simulation: heap use-after-free).
**The Problem:** the plan never says which exits leave the loop statement; its copy rule frees the iterable mid-loop.

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Make the iterable's temporary and owners releases of the loop's own scope (`own/loops.rs:646-647`): the ladder releases them on exit, `break`, `return`; `continue` keeps them (`continue_floor = floor + 1`, `:697`) | reuses the ladder; fixes today's defect too | a scope that holds a temporary release is new plumbing in `own/flow.rs` |
| B | Tag pending entries with the exit-frame depth | no scope change | the same rule spread over every exit site |

**Recommendation:** Option A.
**Resolution:** Authority: AI — delegated. Decision: A, extended to the temporary. Eligibility: issue #41's rule (a temporary lives to the end of its statement) covers the defect; AR-11 already claimed the iterable releases after the loop. Confidence: High. Hardening: challenger converged. Applied: AR-11 amendment, FR-5, 03-03 §Element-loop iterables, 02 Gap 10, ST-48, task 3.2.4.

### PF-004: Conditions, steps, and `return` are both classified and drained unconditionally 🟠 MAJOR

**Dimension:** Logical Contradictions · **Location:** AR-8 (lists them as classified full expressions) against FR-4, FR-5, AR-12, the AR-3 consequence text, the 03-03 drain table, task 3.2.3
**Codebase Evidence:** accepted and correct today: a `for` step `u = view(stringOf($"s{i}"))` (prints `init s1 s2 s3`); `if (pushed(borrow ys, view(stringOf("hello")))) {…}` with `pushed(…, take v: str)`; a view-returning `return pick(p, idOf(tok(1)))`.
**The Problem:** two faithful executors differ; the drain reading turns these into use-after-frees or new `E10030`s.
**Options:** A) classify every full expression first, drain only the others; B) always drain and reject the escaping shapes (rejects accepted programs).
**Recommendation:** A. AR-3's user ruling is about when non-escaping temporaries drop; keeping a handed-on lend alive is AR-8's existing rule, which already named conditions and steps.
**Resolution:** Authority: AI — delegated. Decision: A. Confidence: High. Hardening: challenger converged. Applied: FR-4, FR-5, 03-03 drain table preamble, AR-12 amendment, ST-37(h), (l), task 3.2.3.

### PF-005: A documented retained-pointer row contradicts "no new use-after-free" 🟠 MAJOR

**Dimension:** Logical Contradictions · **Location:** 01 §Security; AR-8 objective and reopen trigger; 99 success criterion 5; against AR-20 and the 03-05 retained-`cstring` row
**Codebase Evidence:** `openScreen` keeps the title pointer (`stdlib/std.amiga.intuition.clo:105-115`, `shim_hosted_amiga.c:1660-1663`), `createPublicPort` the name (`std.amiga.exec.clo:138-146`), `audioPlay` the sample (`std.amiga.audio.clo:55-57`); `let s: Screen? = openScreen(…, toCString(stringOf("T")))` frees the title only at the end of the function today; `Screen?` is not view-like, so the plan would free it at the statement's end while Intuition holds it (m68k only; ASan cannot see it).
**Options:** A) handles in the type test (PF-002) so storing, returning, `take`-passing, or writably lending a handle keeps the statement's owners, and 01 §Security excludes only an `ffi` function that keeps a pointer against its contract (spec/12 §7 `stores`, E90003); B) a user risk acceptance; C) keep owners for any statement passing a `cstring` or `raw` (probe 260 passes a `cstring` literal path: ST-31 fails).
**Recommendation:** A — no risk acceptance is needed once the audited wrappers are covered; a discarded handle result is released before its arguments (reverse creation order).
**Resolution:** Authority: AI — delegated. Decision: A. Confidence: Med-High. Hardening: challenger converged; it noted two residuals that are use-after-frees today too (a returned retaining handle; a module-level `openScreen` with a temporary title), which the reworded row covers. Applied: 01 §Security, AR-8 and AR-20 amendments, 03-05 Phase 3 row, 03-03 error table, an impl test that pins the hosted-amiga `openScreen` emit (07, task 3.3.1).

### PF-006: "Address-taken" leaves aggregate reads stable and reorders them 🟠 MAJOR

**Dimension:** Ambiguities · **Location:** 03-02 S row; AR-9 ("only `&` needs a whole-function scan"); `FunctionFacts`
**Codebase Evidence:** accepted today and wrong-order (`10 0`, spec/04 §3 requires `1 0`): `pair(s.a, poke(&s.a))`, `pair(xs[0], poke(&xs[0]))`, `let r: raw i32 = unsafe raw i32(ys); pair(ys[0], poke(r))`, and a fixed-array parameter, which C receives as a pointer.
**Options:** A) define address-taken as any `&` rooted at the local plus `raw` casts of fixed arrays, fixed-array parameters R; B) S only for scalar locals and parameters never `&`-taken; every aggregate member or element read R.
**Recommendation:** B — a scalar has exactly one address form, so the S verdict is checkable; A's list keeps growing (implicit slices, `unsafe` writes through views next).
**Resolution:** Authority: AI — delegated. Decision: B. Strongest counterargument: more pins before a later effectful operand (`-O0` size and frame; not in the bench hot loops). Confidence: Med. Hardening: the lead had not settled between A and B; the challenger chose B on the grounds above; adopted. Applied: AR-9 amendment, 03-02 S and R rows, ST-49, task 2.2.1, the classifier impl rows.

### PF-007: Phase 1's `Materialize` reorders an update before its later operands' pins 🟠 MAJOR

**Dimension:** Ordering & Sequencing · **Location:** 03-01 fill table (eager fill in `emit_guards`); task 1.2.1; settling only in task 2.2.5
**Codebase Evidence:** `pin_update_value` returns a `Materialize` unchanged (`own/lower.rs:2799`) and pins an update at its position only while it is a `Unary` (`:2788`); deferred fills run after a statement's eager pins (02). `gi = 1; three(gi++, readG(), 0)` prints `300` today (`__cl_tmp0 = (cl_Probe_Main_gi)++;` first); Phase 1 as designed prints `200`, and no test has the shape.
**Options:** A) move the settle-at-position mechanism into Phase 1; B) keep an eager update as a pinned `Statement::Assign` rendered in the unsigned form, `Materialize` only in guarded and loop contexts (where `pin_update_value` already returns one).
**Recommendation:** B.
**Resolution:** Authority: AI — delegated. Decision: B, with a fresh temporary (`y = y++` cannot reuse the target). Confidence: High. Hardening: challenger chose B. Applied: AR-10 amendment, 03-01 §Proposed Changes, ST-51 (`300`, `1010`), tasks 1.1.1, 1.2.1, 1.2.2, 1.2.4.

### PF-008: No spec case covers the dot-call receiver's order 🟠 MAJOR

**Dimension:** Completeness Gaps · **Location:** FR-1 and 03-02 list the receiver; ST-8..ST-25 cover none
**Codebase Evidence:** the receiver has its own lowering path (`own/call.rs:401-412, 451-459`); `next().plus(next())` prints `21` today (`cl_Probe_Main_plus(cl_Probe_Main_next(), cl_Probe_Main_next())`).
**Resolution:** the only option considered: add ST-50 (`12`, plus an effectful-receiver variant) and a receiver impl test. Authority: AI — delegated. Confidence: High. Challenger converged. Applied: 07 ST-50, task 2.1.1, 2.3.1.

### PF-009: The `assert` message is never emitted, and FR-11 promises too much 🟠 MAJOR

**Dimension:** Implicit Assumptions · **Location:** 03-02 §`assert`; FR-11; ST-46; task 2.2.7
**Codebase Evidence:** the `"assert"` arm renders only `args.first()` (`codegen/function.rs:1336-1344`); `assert(true, msgOf())` never calls `msgOf`. Under "always evaluated", `assert(z == 0, $"bad {10 / z}")` with `z == 0` faults with `E11210` (it exits 0 today), contradicting "a passing assertion never traps".
**Resolution:** the only option: the emitter evaluates the message on every path (guards, the discarded value, an owned `String`'s release) before the trap test; FR-11 says "never traps with `E11213` because of the evaluation order" and states the faulting-message consequence; ST-46(c), (d) added. Authority: AI — delegated; the consequence follows from the user's AR-27 ruling ("always, after the condition") and is surfaced, not decided (reopen trigger: the user prefers evaluation only on failure, a spec change). Confidence: High. Challenger converged on the mechanism. Applied: 03-02, FR-11, ST-46, task 2.2.7, AR-27 amendment.

### PF-010: 03-04 misdescribes what the initializer walk does with view-carrying owners 🟠 MAJOR

**Dimension:** Codebase Alignment · **Location:** 03-04 §Current Architecture, §Per-initializer release, §New Functions; 99 Phase 4
**Codebase Evidence:** `init_retain_owners = stores_view_storage(declared)` (`codegen/program.rs:1236-1241`, `:2855-2873`) retains such owners for the program (never in `init_owners`, `:2378-2383`, `:3668-3670`); residual fields are freed inline (`:1285-1291`); impure index, divisor, and cast operands are already stored at position (`:2902-2925`); the walk lowers through `lower_global` (`:3794`); `own/` submodules are private (`own.rs:43-54`), and `may_carry_view` is a checker method.
**Options:** A) rebase 03-04 on `init_retain_owners` with three categories, `classify_value` in codegen next to `init_operand_is_pure` (`:5228`), `OperandClass` and `pin_positions` re-exported; B) the same with `classify_value` in `own/sequencing.rs` made `pub(crate)`.
**Recommendation:** A.
**Resolution:** Authority: AI — delegated. Decision: A with the challenger's third category (an initializer that is lend-capable but not retained, such as an `Array<str>` global, keeps the end-of-init release). Confidence: Med-High. Challenger converged. Applied: 03-04 rewritten, 02 §Module initializers, AR-5/AR-14 amendments, tasks 4.2.1, 4.2.2, 4.3.1.

### PF-011: An immutable spec test pins initializer temporary numbering and is unlisted 🟠 MAJOR

**Dimension:** Codebase Alignment · **Location:** 02 §Test pins; AR-21; Phase 4 acceptance
**Codebase Evidence:** `def_zero_critical_spec_test.rs:474-499` asserts `__cl_itmp1.a = NULL;` and `FreeString(__cl_itmp1.b)`; the literal's fields are E, E under the rule, so a literal pin renumbers the struct local to `__cl_itmp2`.
**Options:** A) list it and exempt an operand the walk already emits as its own statement in source order (per-field literals, element-wise arrays; a single C compound literal still pins); B) list it only and rely on the stop rule.
**Recommendation:** A.
**Resolution:** Authority: AI — delegated. Decision: A, keyed on the emitted form (challenger 2's refinement). Confidence: High. Challenger 2 converged. Applied: 02, 03-04, AR-21 amendment, tasks 4.2.1, 4.2.3, 4.3.1.

### PF-012: The Tok fixture does not compile on the m68k legs 🟠 MAJOR

**Dimension:** Codebase Alignment · **Location:** 07 §Fixtures ("exactly as `tok.clo`"); the 03-03/03-04 legs
**Codebase Evidence:** `tok.clo` declares `ffi strdup`; `m68k-amigaos-gcc -mcrt=nix20/nix13` rejects it against libnix `string.h:53` (`conflicting types for 'strdup'`); the WS2 probes are host-only.
**Options:** A) a linked C stub with non-libc names (`probe_tok_alloc`, `probe_tok_free`), the `codegen_run_spec_test.rs:196-197` pattern, smoke-tested on every leg first; B) host-only Tok cases.
**Recommendation:** A.
**Resolution:** Authority: AI — delegated. Decision: A. Confidence: High. Challenger converged. Applied: 07 §Fixtures, task 2.1.1, AR-26 amendment.

### PF-013: The host leg cannot see output printed before a fault 🟠 MAJOR

**Dimension:** Testability · **Location:** ST-11(a)/(b), ST-46(b) and their legs
**Codebase Evidence:** host `cl_trap` writes stderr and calls `abort()` without flushing stdout (`compiler/runtime/shim_host.c:39-45`); hosted-amiga writes the fault to stdout and exits 20 (`shim_hosted_amiga.c:864-872`); piped stdout was lost in every probe.
**Options:** A) per-leg observables, with the order signal only on `vamos`; B) the fixture's `say` flushes through the stub (`probe_flush()`); C) flush in the host shim (a runtime change; strict scope).
**Recommendation:** B with per-leg fault observables.
**Resolution:** Authority: AI — delegated. Decision: B (challenger's pick; the lead had leaned to A — B keeps the order signal on the host and sanitizer legs, so a shared expectation cannot pass falsely). Confidence: Med. Hardening: `Challenger: diverged — chose B; adopted`. Applied: 07 §Legs (runtime faults per leg), §Fixtures.

### PF-014: The declared red-phase command cannot turn the sanitizer-only cases red 🟠 MAJOR

**Dimension:** Testability · **Location:** 07 §Test Slices; tasks 1.1.2, 2.1.2, 3.1.2, 4.1.2
**Codebase Evidence:** ST-1, ST-2, ST-5, ST-7, ST-44 print the right values on plain host and m68k (`-fwrapv`) builds; only UBSan reports; ST-24 is reliably red only under ASan; the declared command sets no `RDC_*` variable; `docker/Makefile:74` forwards only `PASSTHROUGH` variables.
**Options:** 1) three runs of the file (plain, `RDC_ASAN=1`, `RDC_UBSAN=1` inside `CMD`), `-no-pie` in the suite, sanitizer controls; 2) `make asan`/`make ubsan` for red; 3) unconditional sanitizer legs.
**Recommendation:** 1.
**Resolution:** Authority: AI — delegated. Decision: 1 with challenger 2's controls (a known overflow and a known use-after-free must report). Confidence: High. Challenger 2 converged. Applied: 07 §Test Slices, red-phase notes, the four red tasks.

### PF-015: Four spec programs are rejected by today's front end as written 🟠 MAJOR

**Dimension:** Testability · **Location:** ST-14, ST-24 (loop half), ST-37(e), ST-37(f)
**Codebase Evidence:** `let v: u8[] = buf;` is `E10200`; every loop form of ST-24 is `E10031`; `println` of a `cstring` is `E10200` and no stdlib helper converts it; ST-37(f) needs `std.mem`'s `get`. Under 07's authoring rule each is a blocker during execution.
**Options:** 1) write the exact accepted programs now; 2) drop the clauses; 3) leave it to the author's hedge.
**Recommendation:** 1.
**Resolution:** Authority: AI — delegated. Decision: 1, with challenger 2's corrections: ST-14 uses a non-duplicable `struct B { xs: u8[2]; s: String; }` and `slice(b.xs, 0, 2)` (a `borrow` of a duplicable `u8[2]` writes a copy under spec/03 and spec/06, so the first draft did not test order; it prints `90 1` today); ST-24 repeats the two statements in sequence; ST-37(e) walks the whole text bytewise. Confidence: High (ST-14 Med-High). Challenger 2 converged. Applied: 07 ST-14, ST-24, ST-37(e), (f).

### PF-016: The vbcc "no warnings" leg can never pass 🟠 MAJOR

**Dimension:** Codebase Alignment · **Location:** AR-22; 07 §Legs; 01 §Compatibility; AR-10's reopen trigger
**Codebase Evidence:** the cited leg counts only the exit status "because the NDK headers carry vbcc warnings of their own" (`c_name_integrity_spec_test.rs:390-394`); `vc +aos68k` on a trivial hosted-amiga program warns in `devices/timer.h:80`.
**Options:** A) exit status only, as the leg it copies; B) filter warnings to the emitted file.
**Recommendation:** A.
**Resolution:** Authority: AI — delegated. Decision: A. Confidence: Med-High. Challenger converged. Applied: 07 §Legs, 01 §Compatibility, AR-22 amendment.

### PF-017: Module visibility, modification sets, and release consumers 🟡 MINOR

**Dimension:** Dependency Issues · **Location:** 99 Phase 1/2/3/4 modification sets; 00-index §Related Files; 03-03 §Integration Points
**Evidence:** `own` submodules are private (`own.rs:43-54`); task 2.2.1 names `own.rs` outside Phase 2's set; Phase 4 cannot reach `own/sequencing.rs`; the `Release.temp` consumers include `own/tests.rs:893, 924` and `codegen/cleanup.rs:378, 579, 620, 657`.
**Resolution:** delegated: Phase 1 no longer creates `sequencing.rs` (PF-007); Phase 2 declares it and re-exports `OperandClass`/`pin_positions` from `own.rs`; Phase 3 adds `borrow.rs`, `own/flow.rs`, `own/tests.rs`; the consumer list is in 03-03; Related Files completed.

### PF-018: Site docs land only in Phase 5 🟡 MINOR

**Dimension:** Ordering & Sequencing · **Location:** FR-10; 03-05; tasks 5.1.x
**Evidence:** after Phase 3, `site/examples/hello.md:92, 109` are false and the site deploys from `main`; AGENTS.md "Docs follow the code".
**Resolution:** delegated: 03-05's table names each edit's phase; `hello.md`, the `ownership.md` paragraph, and the §2 re-check move to task 3.3.3 with `make site-check`; Phase 5 re-checks.

### PF-019: Measurements run before their inputs, and have no method 🟡 MINOR

**Dimension:** Testability · **Location:** 99 5.2.1 and 5.3.1; 03-05 §Final gate; 07 coverage goals
**Evidence:** `make bench` and `make bench-base` ran only in 5.3.1; `make bench-compile` is fixed at 5 runs (`Makefile:213-214`); `bench-base` builds a debug `base-clc`; no coverage tool exists.
**Resolution:** delegated: Phase 5 runs the bench and compile-time steps first (5.1.1); exact commands for release compilers at `a995cd87` and head (21 runs, `compile_time.py run/compare`); frame method (`-O0 -fstack-usage`, base against head, `W10004`); stack-threshold bisection; coverage goals restated as required tests.

### PF-020: The red-phase lists are wrong 🟡 MINOR

**Dimension:** Testability · **Location:** 07 red notes; tasks 1.1.2, 2.1.2
**Evidence:** ST-3 passes on every leg, UBSan included (narrow types promote to `int`); all of ST-4 passes (line 3 by the existing pin); ST-21, ST-11(c), ST-36, ST-40, the second half of ST-17 pass today and were unlisted.
**Resolution:** delegated: 07 §Red-phase notes rewritten from the probes; tasks updated.

### PF-021: Program boundaries and diagnostic contracts are unstated 🟡 MINOR

**Dimension:** Testability · **Location:** 07 ST cases
**Evidence:** ST-41, ST-42, ST-45 share `counter`; ST-47 lacks `main` (`E11104`); W10006/W10000 warnings in the probe programs; ST-38 has no count; ST-20 describes two programs; ST-16 has one accepted form; ST-21 names no function.
**Resolution:** delegated: 07 §Legs "Program contract" (one program per case with its own `main`; warnings allowed unless a case names a diagnostic); ST-16, ST-20, ST-21, ST-38, ST-47 made exact.

### PF-022: Acceptance criterion 2 names no runner 🟡 MINOR

**Dimension:** Testability · **Location:** 01 acceptance criterion 2; phase deliverables
**Evidence:** WS3/310 fails only under `probe.py --sanitize` (`probes/WS1/probe.py:31-35`); probe 260 writes to `build/tmp/assessment/WS2`.
**Resolution:** delegated: the exact `probe.py` command, `--sanitize`, and the folder in 01; deliverables and 5.3.1 point to it.

### PF-023: "No pin in the benchmark hot loops" is false today 🟡 MINOR

**Dimension:** Testability · **Location:** 01 §Performance; AR-17; 07
**Evidence:** the sieve loop already emits `__cl_tmp0 = j;`.
**Resolution:** delegated: "the sieve and local-table hot-loop bodies gain no pin or temporary compared with the `a995cd87` compiler".

### PF-024: Two items exceed the confirmed scope 🟡 MINOR

**Dimension:** Scope Creep Indicators · **Location:** AR-19 (record a release count for another plan); AR-20 (`site/language/from-c.md` sentence)
**Evidence:** neither is part of issue #41 or a user ruling; no page states the old order (grep).
**Resolution:** delegated: both removed (strict scope). No machinery involved.

### PF-025: Condition store and loop form are ambiguous 🟡 MINOR

**Dimension:** Ambiguities · **Location:** 03-03 §Full expressions
**Evidence:** "a condition's value is first stored in a `bool`" (always?); `switch` accepts enum and `bool` scrutinees (`sema/stmt.rs:278-285`); the cited `while (1)` form is printed by `codegen/control.rs:146-180` only for a header without statements (`loop_shape`, `own/loops.rs:834-850`).
**Resolution:** delegated: store only when something drains, in the scrutinee's own type; a draining loop keeps the label-and-`goto` form it has today.

### PF-026: "A condition" includes operator conditions 🟡 MINOR

**Dimension:** Ambiguities · **Location:** 01 Terms; AR-8
**Evidence:** spec/04 §6 calls the operands of `?:`, `&&`, `||`, `!`, and `assert` conditions too.
**Resolution:** delegated: 01 Terms names the statement conditions and says operator conditions are operands.

### PF-027: FR-6/AR-24 read literally would reject ST-37 🟡 MINOR

**Dimension:** Logical Contradictions · **Location:** FR-6; AR-24
**Resolution:** delegated: restated in 03-03's terms (a view stored inside a loop, backed by a scoped owner whose producing call has nested owners).

### PF-028: The AR-7 note says (c) is not fixed 🟡 MINOR

**Dimension:** Consistency · **Resolution:** delegated: "(c) first left out, then fixed per AR-27".

### PF-029: The baseline omits AR-27 and AR-28 🟡 MINOR

**Dimension:** Consistency · **Location:** 00-index §Minimum-Sufficient Baseline · **Resolution:** delegated: both added, with their mechanisms.

### PF-030: Test-pin counts and the owner producers drift 🟡 MINOR

**Dimension:** Consistency · **Location:** 02 §Test pins; AR-21
**Evidence:** `__cl_owned` is 280 occurrences in 18 impl suites (the "292 in 22" included four spec suites); 30 `(i)++` lines of 33 raw-update lines; 33 `let held` bindings, not 21 programs; `adopt_view_backings` (`own/lower.rs:5357-5361`) also produces owners; the update rejection spec tests (`eval_emission_integrity`, `store_emission_integrity`) were unnamed.
**Resolution:** delegated: 02 corrected; the four spec suites are excluded from every pin sweep.

### PF-031: Fill form and legs disagree between documents 🟡 MINOR

**Dimension:** Consistency · **Location:** AR-10 against 03-01; 03-02/03-03 legs against 07
**Resolution:** delegated: the loop-condition prefill renders statements (03-01); every spec case runs on every leg of 07 §Legs unless noted.

### PF-032: Wrong names and lines 🟡 MINOR

**Dimension:** Codebase Alignment · **Location:** 03-01, 03-02, 03-04, AR-15
**Evidence:** `Scalar` → `ScalarType` (`codegen/render.rs:54`); `pin_deref_projection` is `own/lower.rs:5010`, private, takes `defer`; `emit_compound_store` is `own/expr.rs:4813` (`:4611` is `check_update`); `prefilled_materializations` is a field (`codegen.rs:254`) with `is_prefilled_materialization` and `prefill_loop_condition_materializations` (`codegen/guards.rs:519, 538`); `emit_global_init` is `codegen/program.rs:1227`; `global_init_order` is `codegen/init.rs:69`.
**Resolution:** delegated: corrected.

### PF-033: The classifier signature cannot implement its table 🟡 MINOR

**Dimension:** Codebase Alignment · **Location:** 03-02 §New Types
**Evidence:** conversions are `ExprKind::Call` recognised through `sema.type_casts` (`own/lower.rs:20-28, 186-190`); the existing free predicates count every call as an effect (`own/call.rs:1477-1481`).
**Resolution:** delegated: a `FunctionChecker` method; a type-name call is a cast.

### PF-034: The `stage_spec_test.rs:2621` rationale is wrong 🟡 MINOR

**Dimension:** Implicit Assumptions · **Location:** 03-02 §Assignment order
**Evidence:** `b = Box<String> { value: b.value };` moves a field out of the target, so it is not S.
**Resolution:** delegated: the temporary-first path must never write `__cl_save`; an impl test pins it.

### PF-035: Two accepted use-after-frees that "today's placement" keeps are unrecorded 🟡 MINOR

**Dimension:** Security Blind Spots · **Location:** AR-20; 03-05
**Evidence:** a `defer` body that stores a view of a temporary into a local a later `defer` reads, and a `borrow`-capture lambda that stores one into the captured local, are heap use-after-frees today (C4 probes).
**Resolution:** delegated: `docs/known-limitations.md` rows in task 3.3.3 and listed for filing (as AR-25's push leak); not fixed here (strict scope).

---

### Out of scope, recorded for filing (not findings)

These pre-existing defects surfaced during the audit and are listed in 02 §Out of scope for the
user to file: the BR-5 checker gap (a callee may store a lent parameter into a writable lend); a
writable lend of a duplicable fixed array writes through to the caller, and read-only fixed-array
parameters are passed by pointer; the `E10031` rejection of a loop that reassigns `s` from a view
of `s`; `Array<u8[]>` emitting an undefined `ClSlice_u8`.

### Iteration 2

> **Previous Iteration**: 35 findings — all resolved and applied
> **This Iteration**: 4 new findings (PF-036..PF-039); 7 partial fixes reopened under their own ids
> **Carried Forward**: none

An independent verifier checked every fix across all eleven documents, the task and ST
structure (49 tasks; ST-1..ST-51, each in exactly one spec task and one green task), and the new
file:line references, and re-ran the key probes on today's compiler (ST-49 `10 0`, ST-50 `21`,
ST-51 `300`/`1010`, ST-48(a), (b), (f) segfault, ST-37(e)–(l) accepted and ASan-clean, ST-14 `90 1`).
28 of the 35 fixes held. Each item below was fixed (delegated, same root invocation):

- **PF-004 reopened 🟠:** the element-loop iterable lacked the "unless view-carrying" exception, so
  `for (x in pushGet(borrow outer, view(stringOf("a"))))` would free `outer`'s view at loop exit.
  Fixed in FR-5, 03-03 (table row and §Element-loop iterables), task 3.2.4, the AR-8/AR-11
  amendments; guard ST-37(m) added (accepted today, prints `1`, `2`, `a`).
- **PF-036 new 🟠:** 03-03 said `Array<i32>` is not lend-capable, but `Buffer` is a handle
  (`stdlib/std.mem.clo:11`) and fields are looked through, so every `Array<T>` is; a carve-out
  would drain a title held in a struct field (`W { s: openScreen(…) }`). Fixed: 03-03, 01 Terms,
  the AR-8 amendment state that every `Array<T>` is lend-capable through its `Buffer` (coarse,
  safe); `i32[4]` and a struct of scalars are not.
- **PF-007 🟡:** 03-01 "Before building the `Materialize`" now names both pin forms.
- **PF-010/PF-033 🟡:** 03-02 says the walk calls its own `classify_value` and the re-exported
  `pin_positions`.
- **PF-011 🟡:** 03-04 exempts every operand the walk already emits as its own statement
  (per-field literals via `struct_literal_needs_stores`, `codegen/program.rs:3376`; element-wise
  arrays; the stored index, divisor, and cast operands, `:2902-2925`); a single compound literal
  still pins.
- **PF-017 🟡:** `own.rs:2211-2215` (`has_pending_release`) added to the `Release.temp` consumers.
- **PF-020 🟡:** task 2.1.2 says ST-24 is reliably red under ASan and its plain result is
  undefined.
- **PF-037 new 🟡:** the `module_initializer_integrity_impl_test.rs:1836` pin is `__cl_tmp0 = (i)++`
  in the ordinary function `fromupdate`, so Phase 1 (task 1.3.1) owns it; removed from 03-04,
  task 4.3.1, and Phase 4's set.
- **PF-038 new 🟡:** task 1.1.1 writes the stub-free helpers `pair` and `three`; the stub-link
  precedent is `codegen_run_spec_test.rs:136` (host only), with the m68k and vbcc legs adding the
  stub to their compile command.
- **PF-039 new 🟡:** the Phase 3 coarse-case row says "stores, returns, or `take`-passes …, or
  writably lends one held by a place that outlives the statement".

**Iteration 3 (bounded to PF-004 and PF-036 and their direct surface):** every iterable passage
(FR-5, 03-03 §Full expressions and §Element-loop iterables, task 3.2.4, the AR-8 and AR-11
amendments, 00-index) carries the view-carrying exception, and no passage still calls
`Array<i32>` non-lend-capable (grep over the folder). No new finding.

### Final status

✅ PREFLIGHT PASSED — all 39 findings resolved (3 critical, 14 major, 22 minor), every fix applied
and verified; no observation open; no complexity escalation; no user decision outstanding.

**Surfaced for the owner (no decision required):** under AR-27 "always evaluated", a passing
`assert` whose message itself faults (`$"bad {10 / z}"` with `z == 0`) now faults (PF-009,
ST-46(d)). The register records it as a reopen trigger in case evaluation only on failure (a spec
change) is preferred.

Known limitations: unchanged by this preflight (plan documents only); the plan's Phase 2, 3, and 5
tasks carry the edits.
