## Ambiguity Register: Front-end limits and checks

> **Status**: ✅ GATE PASSED — all 30 items resolved (AR-4, AR-16, AR-17 superseded by AR-20; AR-21 superseded by AR-28; AR-27..AR-30 are owner rulings from the preflight) (AR-8..AR-19 from the coverage hunt; AR-8, AR-13, AR-14, AR-16, AR-18 refine AR-2, AR-3, AR-6, AR-4, AR-5 on new evidence)
> **Last Updated**: 2026-12-01 12:55 (AR-31..AR-36 added during execution)

| # | Category | Ambiguity / Gap | Options Presented | User Decision | Status |
|---|----------|-----------------|-------------------|---------------|--------|
| 1 | Scope | What R4 covers | The five findings of theme #43 (strict scope) | User accepted: **the five findings of #43**: ASM-WS1-004 (#62, DEF-590), ASM-WS1-005 (#63, DEF-591), ASM-WS1-001 (#73, DEF-601), ASM-WS2-002 (#90 item), ASM-WS1-003 (#89 item) | ✅ Resolved |
| 2 | Technical | How deep nesting stops crashing `clc`, `clorraine`, and the LSP | Big stack + depth limit / big stack only / iterative walks | User accepted recommendation: **run the pipeline on a thread with a large explicit stack in all three binaries, and check tree depth after parsing with a new coded diagnostic (E20009, "nesting is deeper than the compiler supports"); the limit is set from measurement so every stage fits with a 4x margin and is at least 1,000 levels.** Spec ruling: add E20009 to `spec/14-diagnostics.md` | ✅ Resolved |
| 3 | Technical | How polymorphic recursion with explicit type arguments stops hanging | Explicit check + backstop / explicit check only | User accepted recommendation: **report E10305 when an explicit type argument wraps the function's own type parameter (`g<W<T>>` inside `g<T>`; `g<i32>` stays allowed per DEF-397), plus a backstop in instantiation collection: type-argument nesting deeper than 32 reports E10305 (covers mutual recursion). No spec change: the spec leaves the cap's value to the implementation (STR-24, G-7)** | ✅ Resolved |
| 4 | Behavioral | A field move out of a call result (`makePair().a`, `mk().p.a`) | Reject E10026 / spec ruling to admit | User accepted recommendation: **reject with E10026 as spec §3 rule 4 and STR-11 require; check the corpus, examples, stdlib, and fuzzer seeds first; release notes mention it** | ⏭ Superseded by AR-20 |
| 5 | Scope | `embed` is rejected with E10224 while chapter 13 reads stable | Mark staged / implement chapter 13 / document only | User accepted recommendation: **spec ruling: chapter 13 status becomes staged; every `embed` reports a staged diagnostic (E90006, "embed is not yet supported") instead of E10224/E10213; the E10214 golden stays excluded with that reason; a known-limitations entry is added** | ✅ Resolved |
| 6 | Behavioral | Unannotated decimal literal above `i32` | Single path per LEX-14/LEX-15 | User confirmed: **`let a = 2147483648;` and `4294967296` report E10202; `-2147483648` stays accepted; hex and binary literals unchanged; annotated contexts unchanged; add a compile-fail golden for the unannotated case** | ✅ Resolved |
| 7 | Technical | Verify gates | check per phase + verify at end / check only | User accepted recommendation: **task verify = the plan's targeted cargo tests; phase gate = `make check` and `make asan`; plan gate = `make verify`; the deep-nesting cases also run on the Windows test host** | ✅ Resolved |
| 8 | Technical (refines AR-2; new evidence) | The parser itself overflows (debug `--parse-only`: 1,500 parens; release: 4,000 parens, 10,000 `raw` tokens), and parentheses leave no AST node, so a check *after* parsing cannot bound input or cover `--parse-only`, `--doc`, and the LSP's partial parse | Depth counter inside the parser / post-parse walk + stack only | User accepted recommendation: **a depth counter in the parser's recursion (expressions, statements, blocks, types, and the template-placeholder sub-parser) stops descending at the limit and reports E20009; it lives in the shared parse entry, so `clc`, `--parse-only`, `clorraine --doc`, the LSP partial parse, and the LSP workspace index all get it** (refines AR-2's "after parsing") | ✅ Resolved |
| 9 | Behavioral | What counts toward the depth limit, and its value | Count every nesting level and every element of a flat chain (operator chains, `else if` arms) — 1,024 / 4,096 | User accepted recommendation: **every nesting level and every element of a flat chain (operator chains, `else if` arms) counts one; limit 1,024 levels**; chains of 1,025+ that compile in release today become E20009 (release note; workaround `switch` or smaller functions) | ✅ Resolved |
| 10 | Edge case | Deeply written types (`W<W<…>>`) are super-linear (depth 300: 8 s; 500: >60 s) | Separate type-nesting limit 64 (E20009) / share the expression limit / rely on the instantiation backstop | User accepted recommendation: **a separate written-type nesting limit of 64, reported as E20009** | ✅ Resolved |
| 11 | UX & presentation | E20009 behaviour after the first violation and its registry text | One report per file, file abandoned, LSP keeps a truncated tree / one per site | User accepted recommendation: **one E20009 per file at the token that crosses the limit; the compiler drops that file like a syntax error; the LSP keeps the tree truncated at the limit. Registry row — trigger: `Source nesting exceeds the compiler's limit`; first line: `nesting is deeper than the compiler supports`; help: `split it into smaller expressions, blocks, or types (`let` bindings, helper functions, `switch`)`. The numbers live in the known limitations, not the message** | ✅ Resolved |
| 12 | Integration | Where the large-stack thread lives and what its size is measured on | Library entry points, sized from the worst of Linux debug and Windows release / the three `main`s, release only | User accepted recommendation: **spawn the large-stack thread in the shared entry points (the `clc` driver, the `clorraine` CLI, the LSP stdio loop); size = worst per-level cost of the Linux debug build and the Windows release build x the limit x 4; a failed spawn prints an error and exits; a panic keeps today's exit status 101 and message** | ✅ Resolved — refined by preflight PF-017, PF-019 |
| 13 | Technical (refines AR-3; new evidence) | More hang shapes: explicit `g<T[1]>`, struct recursion through `raw`, mutual recursion (explicit and inferred), type-size blow-up with `P<T,T>`; the hang is in `collect_ir_instances`/`collect_struct_instances`, not `collect` | Strict containment + caps in all collectors (depth 32 + total instances) / depth cap in the function collector only | User accepted recommendation: **the explicit check rejects an explicit type argument that strictly contains the function's own type parameter through any constructor (struct, array, `raw`, nullable, `func`, `Box`); permutations and concrete arguments stay allowed. Backstops in every instantiation collector (functions and structs): type-argument depth over 32, or a total instance/type-size cap set from measurement, reports E10305 at the site that closes the cycle; the collectors gain access to diagnostics** (refines AR-3) | ✅ Resolved — depth value superseded by AR-27 |
| 14 | Behavioral (refines AR-6) | Which positions the literal rule covers: local `const`, template placeholders, `-2147483649`, cast operands (`u32(2166136261)` in `stdlib/std.iff.clo:324`), operator operands that adapt (`u + 4000000000`) | Listed positions report, casts and adapting operands keep today's behaviour / other | User accepted recommendation: **E10202 wherever a decimal literal ends at its `i32` default: `let`, untyped local `const`, template placeholders, negated values below the minimum (`-2147483649`). Unchanged: `-2147483648`, an operator operand that adapts to the other operand (`u + 4000000000`), a cast operand (`u32(2166136261)`), every annotated context** (refines AR-6) | ✅ Resolved |
| 15 | Technical | How the checker knows a literal was written in decimal (the token and AST drop the radix) | Radix on the literal node / side table of non-decimal spans | User accepted recommendation: **the lexer records the radix and the integer literal node carries it (mechanical change at the pattern sites, compiler-checked)** | ✅ Resolved |
| 16 | Behavioral (refines AR-4) | Which field-move shapes report E10026 (call, dot call, conditional, struct literal, `unsafe`; let, argument, return, field init; the generic maybe-owning route) and which stay legal | Every non-place root in every move position / call results only | User accepted recommendation: **E10026 for a field moved out of a call, dot call, conditional, struct literal, or `unsafe` block, at any depth, in every move position (let, argument, return, field initializer), including the generic route checked per owning instance; reads, borrows, views, and copies of duplicable fields stay legal** (refines AR-4) | ⏭ Superseded by AR-20 |
| 17 | Data & state (oracle) | Existing spec tests pin acceptance of call-result field moves (`conditional_projection_residue_spec_test.rs:701`, `:9589-9628`; `residual_defect_completion_spec_test.rs`; `module_initializer_integrity_spec_test.rs`) | Amend them to E10026 / narrow AR-4 | User authorized: **amend exactly the existing spec-test assertions that pin acceptance of these moves (`conditional_projection_residue_spec_test.rs:701`, `:9589-9628`, and the hits in `residual_defect_completion_spec_test.rs` and `module_initializer_integrity_spec_test.rs`) to expect E10026, or bind the temporary to a local where the test's purpose is something else; the plan lists each by file and line** | ⏭ Superseded by AR-20 |
| 18 | Data & state (refines AR-5; oracle) | The live E10213 golden and `def_strict_build_integrity_{spec,impl}_test.rs` assert E10213/E10224 for `embed`; "staged" is not an allowed chapter status; mirrors in `spec/README.md:80`, `spec/04-expressions.md:253,361,377` | E10213 kept for non-constant positions, E90006 replaces E10224 + amend the module-const assertion + add `staged` to the status vocabulary / every embed E90006 + exclude the E10213 golden | User accepted recommendation: **E10213 keeps reporting `embed` outside a constant context (golden untouched); E90006 `'embed' is not yet supported` (help: `load the asset at run time; `embed` is staged for a later release`) replaces E10224 in constant contexts; amend the module-const assertion in `def_strict_build_integrity_{spec,impl}_test.rs`; add `staged` to the status vocabulary in `spec/README.md`, mark chapter 13 staged, update the mirrors (`spec/README.md:80`, `spec/04-expressions.md:253,361,377`)** (refines AR-5) | ✅ Resolved |
| 19 | UX & presentation | Docs and release notes: only AR-4 and AR-5 name any; vbcc rejects emitted C nested deeper than 128 blocks (C99 guarantees 127) | Name CHANGELOG + known limitations for all five changes and every new limit, vbcc row citing #50 / rely on review | User accepted recommendation: **CHANGELOG `[Unreleased]` entries for all five changes; known limitations (docs and site) for the depth and type limits, the instantiation caps, and staged `embed`; a row that vbcc rejects emitted C nested deeper than 128 blocks, citing #50; file an issue for oversized hex literals that silently truncate** | ✅ Resolved |
| 20 | Behavioral (new evidence; supersedes AR-4, AR-16, AR-17) | Field moves out of temporaries appear about 430 times in 33 test files (208 in `conditional_projection_residue_spec_test.rs`); earlier plans (DEF-257..) made them work deliberately; corpus, examples, and stdlib use none; the semantics are sound and ASan-clean | Spec ruling admitting them / keep rejecting and rewrite the suites | User accepted recommendation: **spec ruling — amend spec/03 §4, STR-11 (spec/07), decision O4, and the E10026 rows (spec/14, spec/07, spec/16): a field may also be moved out of a temporary (a call result, conditional, struct literal, or `unsafe` block, at any depth); the rest of the temporary is released when its statement ends. E10026 keeps covering nested paths of owned locals, element moves, and everything else it covers today (its golden is unchanged). R4 adds spec tests pinning the admitted shapes and their releases; no existing test changes** | ✅ Resolved — release-point premise corrected by AR-29 |
| 21 | Data & state (refines AR-18; oracle) | Spec ch. 13 makes a local `const` and a module-level `let` constant contexts for `embed`, but `def_strict_build_integrity_spec_test.rs` (st33const, st33global) and its impl pins assert E10213 for both | Follow the spec (E90006) / keep the tests (E10213) | User accepted recommendation: **module `const`, local `const`, and module-level `let` report E90006; only non-constant positions (a local `let`, a call argument) report E10213, as the E10213 golden tests; amend the st33const, st33global, and module-const assertions and their impl pins to E90006; no spec text change beyond AR-18** | ⏭ Superseded by AR-28 |
| 22 | Technical (runtime, delegated) | What the parser does after the first E20009 | Skip to end of file / resynchronize at the matching closer | Authority: AI — delegated by --auto-design (see the AR-22 note) — **stop descending, make the construct an `Error` node, skip to the end of the file; the returned tree is bounded** | ✅ Resolved — refined by preflight PF-005 (an abandoned statement returns `None`) |
| 23 | Technical (runtime, delegated) | How the counter measures nesting so it bounds every later stage | Running counter of recursive entries plus chain elements / post-hoc tree depth | Authority: AI — delegated by --auto-design (see the AR-23 note) — **one running counter: +1 per recursive descent (expression, statement, block, initializer element) and per additional operator-chain or `else if` element, −1 when the construct returns; the template sub-parser inherits it; a separate type counter** | ✅ Resolved — refined by preflight PF-001, PF-003..PF-005 |
| 24 | Technical (runtime, delegated) | Shape of the large-stack helper and its failure paths | One helper used by the three entries / per-binary code | Authority: AI — delegated by --auto-design (see the AR-24 note) — **`stack::run_on_compiler_stack` re-raises a panic with its payload (exit 101 unchanged); a failed spawn prints `error: cannot start the compiler thread: <reason>` and exits 1** | ✅ Resolved |
| 25 | Technical (runtime, delegated) | The breadth caps AR-13 leaves to measurement | Type-size and instance-count caps at 10x the measured maximum / depth cap only | Authority: AI — delegated by --auto-design (see the AR-25 note) — **`MAX_INSTANCE_TYPE_SIZE` and `MAX_INSTANCES` = 10x the largest value over the spec corpus, examples, benchmarks, and stdlib, floors 1,024 and 4,096; first cap to trip reports E10305 and stops collection** | ✅ Resolved |
| 26 | Technical (runtime, delegated) | When the default-`i32` fit check fires so adapting operands and casts keep working | Deferred pending-default check at the end of each full expression / check at each binding site | Authority: AI — delegated by --auto-design (see the AR-26 note) — **a decimal literal checked without context records a pending default when it does not fit `i32`; adaptation and casts clear it; the rest report E10202 at the end of the full expression** | ✅ Resolved — refined by preflight PF-010, PF-011 |
| 27 | Technical (preflight PF-007; AR-10 and AR-13 conflict) | AR-13 caps instantiation depth at 32 before any instance is recorded, but AR-10/ST-9 accept a written 64-level generic type, whose parameter records an instance 63 levels deep | Cap = written-type limit + 32 (96) / keep 32 and reject written types deeper than 32 with E10305 / lower the written-type limit to 32 | User accepted recommendation (preflight, 2026-12-01): **`MAX_INSTANCE_DEPTH = MAX_TYPE_NESTING + 32 = 96`**; every writable type instantiates, and generic recursion still gets 32 levels of growth before E10305 | ✅ Resolved |
| 28 | Data & state (preflight PF-015; new evidence against AR-21) | AR-21 follows spec/13 §1 (local `const`, module `let` are constant contexts for `embed`), but spec/04 §16 (`:376-379`) says neither is, and owner ruling R-6 (`plans/def-critical-major-closeout/00-ambiguity-register.md` AR-23, 2026-10-24) chose spec/04 | Follow R-6/spec/04 / keep AR-21 and amend spec/04 | User accepted recommendation (preflight, 2026-12-01): **follow R-6 and spec/04: E90006 in spec/04's constant contexts (module `const`, array extent, `case` label, enum member value); a local `const`, a module-level `let`, and every runtime position keep E10213; only the module-`const` assertion and its impl pin are amended; spec/04 §16 is unchanged** | ✅ Resolved |
| 29 | Behavioral (preflight PF-013; new evidence against AR-20's premise) | AR-20 says the rest of the temporary is released when its statement ends; probes show the compiler releases it at scope or function exit (exactly once, ASan clean); only `return mk().a` releases at its statement | Spec rule + known limitation / implement statement-end release / spec codifies today's release | User accepted recommendation (preflight, 2026-12-01): **the spec keeps the statement-end rule (consistent with PF-040 and spec/17); today's late release is a known limitation (#157); Phase 4's spec tests pin acceptance, exactly-once release, field order, and ASan cleanliness, not the timing; no lowering change and no existing test changes** | ✅ Resolved |
| 30 | Scope (preflight PF-018) | Nested loops are exponential in the ownership loop fixpoint (`own/loops.rs:28,:76`) far below the nesting limit, but the plan claimed no nesting can hang `clc` | Narrow the claims + known limitation + issue / extend the scope to fix the fixpoint | User accepted recommendation (preflight, 2026-12-01): **narrow FR-1's security sentence and success criterion 5 to the hangs this plan bounds; known-limitations rows and issues #156 (nested loops) and #159 (inferred statement chains)** | ✅ Resolved |
| 31 | Technical (runtime, delegated) | `--auto-commit` asks for a commit and push after each verified task, but 99 says each phase lands in one commit, and a task commit in the middle of a phase would put red spec tests on `main` (the push CI and `make check` fail) | Commit and push per task / commit and push once per phase, after its gate | Authority: AI — delegated by --auto-design (see the AR-31 note) — **one commit per phase, made and pushed after the phase gate and the review fixes pass; task marks are still updated in real time** | ✅ Resolved |
| 32 | Technical (runtime, delegated; necessary correction under FR-1) | The lexer recurses once per nested template (`scan_template_body` ↔ `scan_placeholder_body`, `lex/literals.rs:201,281,321`) before the parser runs, so 10,000 nested `$"{` overflow `clc --parse-only` (debug, 8 MB); no parser bound can see it | Bound the lexer's template nesting at `MAX_NESTING` with E20009 / rewrite the nested-template skip as an explicit-stack loop | Authority: AI — delegated by --auto-design (see the AR-32 note) — **the lexer counts template nesting; past 1,024 it reports one E20009, stops lexing, and drops its later diagnostics; the parser then starts abandoned (it builds nothing and reports nothing), so the file reports E20009 once; new case ST-75** | ✅ Resolved |
| 33 | Technical (runtime, delegated; review RV-001) | Placeholder sub-parsers start with an empty failed-attempt record and absorb their diagnostics even inside a speculative attempt, so comparisons nested through template placeholders stay exponential (30 levels: hours) and leak early syntax errors | Share the record (keyed by byte offset) and let placeholder parse errors fail the enclosing attempt / defer with an issue and narrow the claim | Authority: AI — delegated by --auto-design (see the AR-33 note) — **the memo key is the attempt's byte offset; a placeholder's parser takes the enclosing record and hands it back; inside a speculative attempt the placeholder's diagnostics are held pending, kept if the attempt succeeds and dropped with a discarded reading (re-review RV-005, RV-006: an earlier draft let them fail the attempt, which broke lambda parsing); new case ST-76** | ✅ Resolved |
| 34 | Technical (runtime, delegated) | 03-02 §Proposed 4 threads `Diagnostics` and a site span through about twenty collector signatures | Thread them as written / keep the caps and the first trip in `Monomorphization`, set the site in the walkers, report from `own::check` | Authority: AI — delegated by --auto-design (see the AR-34 note) — **`Monomorphization::record` and `record_struct` test the caps and record the first trip (name and current site); the walkers set the site (instruction, terminator, declaration, written type); `own::check` pushes one E10305 and returns; also a hash-set index for both dedups (the linear scan made mutual recursion take 2.8 s in debug)** | ✅ Resolved |
| 35 | Technical (runtime, delegated; test data) | ST-42 declares `mk<T>(x: T, y: T)` and `first<T>(x: T, y: T)` with by-value parameters, which lend; storing them into `Two<T>` is E10034 for `T = Tok`, independent of field moves | Make the parameters `take` / drop the case | Authority: AI — delegated by --auto-design — **the parameters become `take` (the case keeps its intent: a field moved out of a generic call's result, per instance); no compiler change** | ✅ Resolved |
| 36 | Data & state (runtime, delegated application of the AR-20 owner ruling; reviews SR-001, RV-001) | The Phase 4 amendment left three passages restating the old rule (spec/07 §4 intro, spec/03's move-situations table, spec/lineage.md), and its "a conditional" admitted `(c ? p1 : p2).a` with owned-local arms, which the compiler treats as a partial move of that place (and `(c ? o1 : o2).p.a` as E10026) | Align the passages and narrow to "a conditional whose arms are temporaries" / leave them | Authority: AI — delegated by --auto-design; applies the AR-20 owner ruling (field moves out of temporaries) consistently, with no behavior change and no new admitted shape — **the three passages restate the amended rule; the temporary forms read "a conditional whose arms are temporaries", and spec/03 §4 says a conditional with a place arm follows the owned-local form; the §4 state rules are scoped to that form** | ✅ Resolved (flagged to the owner in the session summary) |

## Coverage Map

> **Coverage**: 4/4 clusters · 12/12 categories · 36 candidates (merged into 12 register rows, AR-8..AR-19; 1 sibling defect filed as #155) · 5 residual limits · Effort: C1–C3 high→high, C4 xhigh→xhigh · Independence: mixed-effort (general agents in the preflight-auditor role; the catalog auditor is not in this host's dispatch list)
> **Freshness**: Coverage as of 2026-12-01; artifacts: this register (AR-1..AR-7), issues #43, #62, #63, #73, #89, #90, HEAD dd51e13e

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| C1 Product and scope | scope, spec status, registry text, docs | spec ch. 01/03/04/13/14, `spec/README.md`, `check.sh`, goldens, compile-fail harness, issues, CHANGELOG, known limitations; probes (nesting, type depth, literal positions, field moves) | LSP over stdio; Windows | 9 → AR-8, AR-9, AR-10, AR-11, AR-14, AR-16, AR-18, AR-19; #155 | type-depth timing (400 levels: 27 s) | high |
| C2 Behavior and edges | parser recursion, failure state, literal edges, instantiation, move shapes, embed positions | parser, AST, analysis/driver/LSP routes, sema literal and call paths, `own/generics.rs`, harness; probes with gdb, ASan, three C compilers | Windows; per-stage stack at the limit (plan task) | 9 → AR-8, AR-9, AR-11, AR-12, AR-13, AR-14, AR-15, AR-16, AR-18, AR-19 | vbcc rejects >128 nested blocks (AR-19) | high |
| C3 Technical and data | stage locations, registry, goldens, naming | entry points, LSP walkers, `sema/call.rs`, `own/generics.rs`, `sema/ops.rs`, `consts`, spec registry, spec tests; probes incl. gdb on three hangs | Windows frame sizes; corpus scan for field moves (plan task) | 11 → AR-8, AR-9, AR-12, AR-13, AR-14, AR-15, AR-16, AR-17, AR-18 | hang located in `collect_ir_instances`/`collect_struct_instances` | high |
| C4 Risk and stakeholders | DoS by depth/instantiation, compatibility, stack cost, docs | routes, parser, instantiation, literals, stdlib/examples/fuzz/docs scans; ten bounded probes with gdb | Windows; `make bench-compile`; LSP end to end | 7 → AR-8, AR-10, AR-12, AR-13, AR-14, AR-19 | `stdlib/std.iff.clo:324` `u32(2166136261)` | high |

**Residual limits:** no Windows run (AR-7 makes it a plan task); per-stage stack cost at the limit not yet measured (AR-12 makes it a plan task); the LSP not exercised over stdio; `make bench-compile` not run; the corpus/examples/stdlib/fuzzer scan for field moves out of temporaries is an execution task (AR-4).

**Source note:** AR-8 ← C1 CV-003, C2 CV-001, C3 CV-001/CV-002, C4 CV-001; AR-9 ← C2 CV-001, C3 CV-003, C4 CV-006; AR-10 ← C1 CV-004, C4 CV-004; AR-11 ← C1 CV-007, C2 CV-002; AR-12 ← C2 CV-003, C3 CV-004, C4 CV-005; AR-13 ← C2 CV-007, C3 CV-005/CV-006, C4 CV-003; AR-14 ← C1 CV-005, C2 CV-005/CV-006, C3 CV-007, C4 CV-002; AR-15 ← C2 CV-005, C3 CV-007; AR-16 ← C1 CV-006, C2 CV-008, C3 CV-009; AR-17 ← C3 CV-008; AR-18 ← C1 CV-001/CV-002, C2 CV-009, C3 CV-010/CV-011; AR-19 ← C1 CV-008/CV-009, C2 CV-004, C4 CV-007. No Discovery keys (chat only).

## Resolution Notes

**AR-22 (delegated):**
```text
Authority: AI — delegated by --auto-design
Eligibility: failure and recovery design inside AR-11 (one report per file, file dropped, LSP keeps a truncated tree)
Objective: no route can build or walk an unbounded tree after the limit
Decision: stop descending, Error node, skip to end of file
Evidence: ast/expr.rs:142 and ast/mod.rs:354 have Error nodes; analysis.rs:210 drops a file whose error count rose; operator and else-if chains have no closer to resynchronize on
Rejected alternatives: resynchronize at the matching closer (chains have no closer; a closer search over 1 MB of input is itself a recursion/scan risk and keeps parsing pathological input)
Strongest counterargument: the LSP loses symbols after the deep site in that file
Confidence: High — would change if an editor workflow needs symbols past a 1,024-deep construct
Hardening: in-context (bounded failure path, no challenger required)
Policy version: 1
Root invocation ID: r4-plan-20261201
Reopen triggers: a user report of lost LSP symbols in a file that is not pathological
```

**AR-23 (delegated):**
```text
Authority: AI — delegated by --auto-design
Eligibility: compiler mechanism inside AR-8/AR-9 (counter in the parser; every level and every chain element counts)
Objective: the counter is never below the depth any later stage recurses to
Decision: a running counter of recursive entries plus chain elements, inherited by the template sub-parser; a separate type counter
Evidence: parentheses leave no AST node (02 Gap 1), so only a parse-time count sees them; left-associated chains and else-if chains become nested nodes whose depth is their length
Rejected alternatives: post-parse tree depth (misses parentheses, runs after the parser already overflowed — AR-8)
Strongest counterargument: the counter over-counts some shapes (a chain inside a chain), so a program slightly below 1,024 real tree depth can be rejected
Confidence: High — over-counting only makes the bound safer; ST cases accept 1,000 of every single construct
Hardening: in-context
Policy version: 1
Root invocation ID: r4-plan-20261201
Reopen triggers: a stage found that recurses on something the counter does not count
```

**AR-24 (delegated):**
```text
Authority: AI — delegated by --auto-design
Eligibility: concurrency and failure design inside AR-12
Objective: every binary runs the pipeline on the measured stack with unchanged panic behavior
Decision: one helper in compiler/src/stack.rs; panic re-raised with its payload; spawn failure → message + exit 1
Evidence: no catch_unwind or panic hook exists today, so a re-raised payload keeps today's message and exit 101; std::thread::Builder::spawn returns an io::Error on failure
Rejected alternatives: per-binary copies (three places to keep in step); catching panics and converting them (changes today's behavior)
Strongest counterargument: a spawn failure has no existing exit-code convention
Confidence: High
Hardening: in-context
Policy version: 1
Root invocation ID: r4-plan-20261201
Reopen triggers: a host where a large reserved stack cannot be spawned
```

**AR-25 (delegated):**
```text
Authority: AI — delegated by --auto-design
Eligibility: compiler mechanism inside AR-13 ("a total instance or type-size cap set from measurement")
Objective: no instantiation shape exhausts time or memory before E10305
Decision: type-size and instance-count caps at 10x the measured maximum over the corpus, examples, benchmarks, and stdlib (floors 1,024 / 4,096)
Evidence: Ty is an unshared tree, so P<T,T> reaches 2^32 leaves at depth 32 (02 Gap 2); dedup is a linear scan (ir/mono.rs:690-711)
Rejected alternatives: depth only (misses doubling); a fixed guess (unrelated to real programs)
Strongest counterargument: a future large program could exceed 10x today's maximum
Confidence: Med — would change with a real program near the cap
Hardening: in-context
Policy version: 1
Root invocation ID: r4-plan-20261201
Reopen triggers: a legitimate program reports E10305 from a breadth cap
```

**AR-26 (delegated):**
```text
Authority: AI — delegated by --auto-design
Eligibility: compiler mechanism inside AR-6/AR-14 (which positions report and which stay legal are already ruled)
Objective: E10202 exactly where a decimal literal keeps its i32 default, in every position, with no false reports
Decision: deferred pending-default entries, cleared by operand adaptation and casts, reported at the end of the full expression
Evidence: operands are checked without context and adapted later (sema/ops.rs:131-135,217-245); casts check without context (sema/expr.rs:1159); an eager check would reject u + 4000000000 and u32(2166136261) (stdlib/std.iff.clo:324)
Rejected alternatives: a check at each binding site (let/const/template) — misses positions (returns, arguments to non-generic i32 parameters, nested defaults) and needs a list kept in step with the grammar; an eager check in check_int — false reports
Strongest counterargument: one more piece of checker state to keep correct across nested expressions
Confidence: High — would change if a context assigns a literal's type after the full expression ends
Hardening: in-context; the spec tests cover both the rejected and the accepted positions
Policy version: 1
Root invocation ID: r4-plan-20261201
Reopen triggers: a literal typed by a context outside its full expression
```

**AR-31 (delegated, runtime):**
```text
Authority: AI — delegated by --auto-design
Eligibility: implementation sequencing; commit permission comes from the user's --auto-commit, not from this policy
Objective: every commit on main passes its gate; each phase is one reviewable unit
Decision: one commit per phase, made after the phase gate (make check, make asan) and the review fixes pass, then pushed
Evidence: 99 Overview ("lands in one commit with its docs"); task 1.1.2 leaves red spec tests by design; .github/workflows/check.yml runs the workspace tests on push
Rejected alternatives: a commit per task (puts red tests and a failing check on main between tasks)
Strongest counterargument: a crash mid-phase leaves the phase work uncommitted; the real-time plan marks and the working tree still preserve it
Confidence: High
Hardening: in-context
Policy version: 1
Root invocation ID: exec-front-end-limits-20261201
Reopen triggers: the owner asks for per-task commits
```

**AR-32 (delegated, runtime):**
```text
Authority: AI — delegated by --auto-design
Eligibility: compiler mechanism inside AR-8/AR-9 (the depth bound lives in the shared parse entry and covers every route); a necessary correction, since FR-1 fails without it
Objective: no source nesting crashes clc, clorraine, or the LSP
Decision: a template-nesting counter in the lexer, limit MAX_NESTING; the crossing reports E20009 once, moves the lexer to the end of its range, and suppresses its later diagnostics; Parser::new starts abandoned when its lexer crossed
Evidence: debug clc --parse-only aborts (rc 134) on 10,000 and 100,000 nested templates; every nested template level is already E90005, so no valid program nests templates
Rejected alternatives: an explicit-stack skip loop (more lexer code for input that is always an error; the parser's placeholder sub-parsers would still re-lex every level)
Strongest counterargument: a second place that knows the limit; it shares the parser's constant and diagnostic constructor
Confidence: High
Hardening: in-context
Policy version: 1
Root invocation ID: exec-front-end-limits-20261201
Reopen triggers: nested templates become legal (E90005 lifted)
```

**AR-33 (delegated, runtime; review finding RV-001):**
```text
Authority: AI — delegated by --auto-design
Eligibility: compiler mechanism inside 03-01 §Proposed 5 (each speculative site attempted at most once); a necessary correction of a 🟠 finding, not a waiver
Objective: no nesting makes speculative parsing exponential, including through template placeholders
Decision: key failed attempts by byte offset; the placeholder parser takes the enclosing record and returns it; inside an attempt its diagnostics are held pending (kept on success, dropped on failure), so they never decide the attempt and are reported once
Revision: the first draft let placeholder parse errors fail the enclosing attempt; the re-review (RV-005) showed it changed lambda parsing (a lambda with a syntax error in a template re-parsed as a parenthesized expression, 1 → 12 errors), so the pending list replaced it, which also fixed RV-006 (lexer errors repeated per reading)
Evidence: 20 levels of $"{a < b[…]}" took 15 s with 262,144 diagnostics (base 0.78 s at 16 levels, doubling); after the fix 60 levels take 0.05 s
Rejected alternatives: issue + narrowed claim (leaves a hang the phase goal excludes)
Strongest counterargument: one more piece of parser state (the pending list) to keep in step with speculation
Confidence: High
Hardening: one re-review of the fix diff
Policy version: 1
Root invocation ID: exec-front-end-limits-20261201
Reopen triggers: parse time faster than quadratic in nesting through placeholders
```

**AR-34 (delegated, runtime):**
```text
Authority: AI — delegated by --auto-design
Eligibility: compiler mechanism inside 03-02 §Proposed 4 (outcome unchanged: one E10305 at the crossing site, a tripped flag, collectors stop, own::check returns before the audits)
Objective: every collector ends with one report, at the smallest change surface
Decision: the cap test and the first trip live in Monomorphization (record, record_struct); walkers set the current site; own::check reports and returns; hash-set dedup indexes
Evidence: all three collectors record only through those two methods; ST-19..ST-22 pass; mutual inferred recursion fell from 2.8 s to 1.0 s with the hash index
Rejected alternatives: threading Diagnostics and spans through every walker signature (same behavior, about twenty signatures changed)
Strongest counterargument: the site is implicit state that a new walker must remember to set; an unset site reports at the last site set, never panics
Confidence: High
Hardening: in-context
Policy version: 1
Root invocation ID: exec-front-end-limits-20261201
Reopen triggers: an E10305 from the backstop reported at an unrelated site
```
