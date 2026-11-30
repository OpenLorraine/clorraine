# Ambiguity Register: Evaluation Order and Temporaries

> **Status**: ✅ GATE PASSED — all 28 items resolved (AR-1, AR-2 from the user's invocation; AR-3..AR-7 by the user on 2026-11-28; AR-27, AR-28 and the AR-7/AR-25 updates by the user in a follow-up round the same day; AR-8..AR-26 delegated by `--auto-design`, provenance below; no complexity escalation); runtime items AR-29..AR-38 resolved during execution (delegated, provenance in their notes; AR-33 amended after the Phase 2 review)
> **Last Updated**: 2026-11-29 (preflight amendments: AR-5, AR-8..AR-12, AR-14..AR-24, AR-26, AR-27 reopened or refined and re-resolved; see §Preflight amendments. Execution adds runtime items from AR-29, root invocation `ad-ep-eot-7f3a91c2`)
> **Mode**: `--auto-design` (policy version 1, root invocation `ad-eot-eca2bb29`); scope mode strict
> **Baseline**: `main` at `a995cd87`

| # | Category | Ambiguity / Gap | Options Presented | User Decision | Status |
|---|----------|-----------------|-------------------|---------------|--------|
| 1 | Scope | Planning target | issue #41 as filed / a subset | **User (invocation):** `make-plan evaluation-order-and-temporaries` for theme issue #41, which closes ASM-WS1-002 (DEF-583, #55), ASM-WS2-001 (DEF-584, #56), ASM-WS3-003 (DEF-602, #74) | ✅ Resolved |
| 2 | Scope | Commit behaviour of this planning run | ask / commit the plan and push | **User (invocation):** `--auto-commit` — commit and push the finished plan documents; plan execution is a separate `exec-plan` run | ✅ Resolved |
| 3 | Behavioral (reserved: language semantics) | When a temporary created in an `if`/`while`/`do`/`for` condition, a `for` step clause, or a `switch` scrutinee drops; spec/04 §3 says only "end of that statement" (assessment SQ-WS2-1) | A) after each evaluation of the condition, scrutinee, or step, before the body / B) at the end of the whole statement (after the taken branch; per iteration in loops) | **User:** A — "After the condition"; recorded in the plan and in the user docs, `spec/` unchanged ("Plan and user docs") | ✅ Resolved |
| 4 | Scope (reserved) | Include the recorded use-after-free where a reassignment's right side reads a view of the old value (`let v: str = s; s = stringOf(v);`) | include / leave for a later plan | **User:** include it — the right side is evaluated before the old value is released | ✅ Resolved |
| 5 | Scope (reserved) | Module-level initializers (`cl_init_<module>`, a separate walk) keep the wrong argument order, late temporary drops, and raw value-position `++` (CV-1, CV-14, CV-24) | all three fixes / order and increments only / exclude | **User:** all three fixes in the initializer walk _(amended by preflight PF-010; §Preflight amendments)_ | ✅ Resolved |
| 6 | Scope (reserved) | Breadth of the order fix beyond "two or more effectful positions": hoisted runtime checks; reads of state a later operand changes (globals, address-taken locals, views, `take` moves, captures); volatile accesses; compound assignment's old-value read (CV-4, CV-10, CV-11, CV-14, CV-22, CV-32) | every order spec/04 §3 fixes / only the issue's trigger | **User:** every order spec/04 §3 fixes | ✅ Resolved |
| 7 | Scope (reserved) | Adjacent defects in the rewritten code: (a) `unsafe { (*q)++; }` emits no code; (b) a nested generated owner behind a view stored in a loop is a use-after-free after the loop; (c) `assert(cond, msg)` evaluates `msg` before `cond` | include each / leave each | **User:** include (a) and (b); (c) was first left out, then included in the follow-up round (AR-27) | ✅ Resolved |
| 8 | Technical | How generated owners (`__cl_ownedN`) reach statement-end release while every program accepted today stays accepted and memory-correct (CV-3, CV-7, CV-8, CV-16, CV-17, CV-25, CV-30) | A) provenance walks / B) adopt into the receiving binding's scope / C) type-based per statement / C′) type-based with transfer and return clauses / D) convert to `__cl_tmpN` | **AI — delegated by --auto-design:** C′ — a statement whose full expression stores, `take`-passes, or returns a value that can hold a view or `raw` pointer keeps today's owner placement; every other statement releases its owners at its end, newest first _(amended by preflight PF-001, PF-002, PF-004, PF-005; §Preflight amendments)_ | ✅ Resolved |
| 9 | Technical | The operand-ordering rule and the stability test (CV-4, CV-10, CV-11, CV-12, CV-14, CV-20, CV-21, CV-22, CV-28) | A) one-sided "later operand observable" / A′) symmetric conflict rule / B″) pin every non-stable operand when any is an effect / C) full A-normal form / D) issue trigger only | **AI — delegated by --auto-design:** A′ with the E/T/S/R classifier _(amended by preflight PF-006, PF-033; §Preflight amendments)_ | ✅ Resolved |
| 10 | Technical | The IR form of a value-position integer `++`/`--` and its place (CV-18, CV-19) | `Unary` gains a temp / a `Materialize` over the update with an unsigned fill / a new `ValueKind` | **AI — delegated by --auto-design:** a `Materialize` whose fill renders the unsigned two-step form; the place's pointer or index is pinned first _(amended by preflight PF-007, PF-031; §Preflight amendments)_ | ✅ Resolved |
| 11 | Edge cases | Where "statement end" falls for an element-loop iterable and a `for` init clause (CV-2, CV-15) | loop statement end / header drain | **AI — delegated by --auto-design:** the iterable's owners release after the loop statement; a `for` init clause is its own statement under AR-8 _(amended by preflight PF-003; §Preflight amendments)_ | ✅ Resolved |
| 12 | Behavioral | `return e` and `defer` ordering (CV-6) | return temporaries before the scope's defers / after them | **AI — delegated by --auto-design:** a `return` statement's temporaries and owners release after the value is stored and before the cleanup ladder (defers and locals); each `defer`-body statement releases its own at its end _(amended by preflight PF-004; §Preflight amendments)_ | ✅ Resolved |
| 13 | Naming | Terms and C spellings for the four temporary families (CV-23) | keep the existing spellings / rename | **AI — delegated by --auto-design:** keep `__cl_tmpN`, `__cl_ownedN`, `__cl_itmpN`, and their numbering; define the terms in 01 | ✅ Resolved |
| 14 | Technical | Where the new code lives (CV-24) | new focused submodules / extend the large files | **AI — delegated by --auto-design:** `own/sequencing.rs` (classifier and pin decision), `own/statement_owners.rs` (AR-8 classification and drain), `codegen/updates.rs` (update fills) _(amended by preflight PF-010, PF-017; §Preflight amendments)_ | ✅ Resolved |
| 15 | Technical | Pin form per context and the deferred-fill interleaving (CV-12, CV-20) | per-context pins with eager settling of deferred fills / defer every pin | **AI — delegated by --auto-design:** eager statement pins in eager contexts, deferred fills in guarded and loop contexts, and a bare deferred `Materialize` settled at its own position _(amended by preflight PF-032; §Preflight amendments)_ | ✅ Resolved |
| 16 | Process | Verification gates (CV-26) | per AGENTS.md / plus `make verify` | **AI — delegated by --auto-design:** phase gates per 99; final gate `make verify` plus `make asan`, `make ubsan`, `make corpus-amiga`, `make bench`/`bench-compare`, `make bench-compile`, `make toolchain-check` (rc24) _(amended by preflight PF-019, PF-022; §Preflight amendments)_ | ✅ Resolved |
| 17 | Non-functional | Size and instruction policy (CV-28) | minimal pins, existing guard / broad pins with a recorded cost | **AI — delegated by --auto-design:** AR-9's rule leaves the benchmark hot loops unpinned; `make bench-compare` keeps its 1% guard; a breach is escalated to the user; `-O0` size is recorded, not gated _(amended by preflight PF-023; §Preflight amendments)_ | ✅ Resolved |
| 18 | Non-functional | Frame growth from function-scope temporaries on 4 KB Amiga stacks (CV-29) | slot reuse / block-scoped pins / measure and document | **AI — delegated by --auto-design:** no slot reuse; measure the `-O0` frame change on the examples and demos; document only if a program grows past the existing W10004 threshold _(amended by preflight PF-019; §Preflight amendments)_ | ✅ Resolved |
| 19 | Integration | Boundary with the single-drop-authority plan (CV-31) | remove redundant codegen releases now / leave them | **AI — delegated by --auto-design:** leave codegen's derived releases (null-safe no-ops for released owners); record the count for that plan _(amended by preflight PF-024; §Preflight amendments)_ | ✅ Resolved |
| 20 | UX | User-facing docs that change (CV-5, CV-33) | known limitations only / plus the site pages that show the old drop | **AI — delegated by --auto-design:** known limitations (both files), `site/examples/hello.md`, a "when temporaries drop" paragraph in `site/language/ownership.md`, one evaluation-order sentence in `site/language/from-c.md` _(amended by preflight PF-005, PF-018, PF-024, PF-035; §Preflight amendments)_ | ✅ Resolved |
| 21 | Stakeholder | Immutable spec tests that pin generated names, numbering, labels, and phrases (CV-30) | design constraint / ask for a ruling | **AI — delegated by --auto-design:** design constraint; a spec test that would change stops the task for a user ruling _(amended by preflight PF-011, PF-030; §Preflight amendments)_ | ✅ Resolved |
| 22 | Technical | vbcc coverage for the new forms (CV-27) | vbcc build-only leg in the new spec suite / extend the shape fixture / static argument | **AI — delegated by --auto-design:** a vbcc build-only leg in the new spec suite, following the existing pattern _(amended by preflight PF-016; §Preflight amendments)_ | ✅ Resolved |
| 23 | Non-functional | Compile-time criterion (CV-34) | `--limit` against base / advisory | **AI — delegated by --auto-design:** `compile_time.py compare --limit 10` against base at 21 runs on min-CPU; the deep-chain stack threshold is probed before and after and recorded _(amended by preflight PF-019; §Preflight amendments)_ | ✅ Resolved |
| 24 | Technical | How AR-7b is fixed | owner outlives the view / E10030 like the single-level form | **AI — delegated by --auto-design:** E10030, the existing rule for the single-level form _(amended by preflight PF-027; §Preflight amendments)_ | ✅ Resolved |
| 25 | Scope | Pre-existing defects found by the hunt and the challengers (the `assert` message order, an `E10035` message naming `__cl_owned0`, an 11-byte leak in `xs.push(stringOf("xy"))` on `Array<str>`) | fix here / known-limitations row and filing | **User (follow-up round):** fix the first two here (AR-27, AR-28); the push leak stays out: a known-limitations row, filed for the single-drop-authority plan | ✅ Resolved |
| 26 | Process | Test file names and legs | per the project's feature-suite convention | **AI — delegated by --auto-design:** `compiler/tests/evaluation_order_and_temporaries_{spec,impl}_test.rs`; legs host debug and release, `RDC_ASAN`, `RDC_UBSAN`, hosted-amiga and hosted-amiga-13 under `vamos`, vbcc build-only; m68k and vbcc legs skip without the SDK _(amended by preflight PF-012, PF-013, PF-014, PF-021; §Preflight amendments)_ | ✅ Resolved |
| 27 | Behavioral (reserved: language semantics) | `assert(cond, msg)` evaluates `msg` before `cond`, so a passing assertion with an effectful message can trap; whether `msg` is evaluated always or only on failure | always, after the condition / only on failure (a spec change) | **User:** always, after the condition (normal call semantics; spec unchanged) _(amended by preflight PF-009; §Preflight amendments)_ | ✅ Resolved |
| 28 | UX & presentation | `E10035` names the generated owner `__cl_owned0` (`ys[0] = mk("xy").v; return ys[0];`) | follow the existing spec-test rule / leave | **User:** fix it, following the existing spec-test rule (mechanism read from that rule in AR-28's note) | ✅ Resolved |
| 29 | Process (runtime) | `--auto-commit` says commit and push after each verified task, but tasks 1.1.1, 2.1.1, 3.1.1, and 4.1.1 add spec tests that are red until their phase's implementation lands, so a per-task push would put a red `make check` on `main` | per task / per phase after the gate and review | **AI — delegated by --auto-design:** one commit and push per phase, after the phase gate and the phase review, plus follow-up commits for review fixes (see note) | ✅ Resolved |
| 30 | Technical (runtime) | Task 1.3.1 showed `while (i + id(i++) < 3)` reading the left `i` after the update: a call argument's location pin (`pin_operand_location` → `settle_projection_base`) settles a deferred `Materialize` into a statement whenever `defer_move_outs == 0`, also inside a loop condition, so the now-deferred update ran in the loop head ahead of the condition's earlier per-iteration fill (and the loop lost its structured shape) | settle only in eager contexts / keep the update a bare `Unary` in loop conditions / special-case update arguments in `own/call.rs` | **AI — delegated by --auto-design:** keep an integer update's fill deferred inside a loop condition: `settle_projection_base` does not settle a loop-condition `Materialize` whose value is an update; every other fill settles as before (narrowed after the Phase 1 review, see note) | ✅ Resolved |
| 31 | Testing (runtime) | The Phase 1 reviews found order shapes inside FR-1 that no ST case covers: a loop-condition operand that must run before a later loop-head statement (a settled index base or a by-value fixed-array argument), and a direct read before an update inside a guarded or loop operand (`c && i + i++ == 2` is `false` today) | add spec cases / add impl tests only / leave | **AI — delegated by --auto-design:** add ST-52 and ST-53 to Phase 2's spec set (see note) | ✅ Resolved |
| 32 | Technical (runtime) | ST-52 and ST-53 stay red with deferred pins alone: a loop condition's later argument with no C value form is bound by a loop-head statement that runs before an earlier operand's per-iteration fill, and a guarded pin of a pure read is a no-op | statement pins for a loop condition that emits head statements anyway, and a forced deferred fill for a guarded pure read / defer the head statements into the prefill | **AI — delegated by --auto-design:** the first option (see note) | ✅ Resolved |
| 33 | Technical (runtime) | AR-4's mechanism (evaluate every non-stable right side before releasing the old value) breaks the immutable `codegen_run_spec_test.rs:488-515` (`assignment_drops_the_old_value`: `f = OpenFile();` must print `open, close, open, close`, "Assigning to a live owned target releases the old value first") | release first unless the right side can reach the old value / temporary first for every non-stable right side (needs a spec-test change) | **AI — delegated by --auto-design:** release first unless the right side reads storage that can reach the old value (a view, pointer, or handle, a loop alias, or any read when the destination is a global); surfaced to the owner (see note) | ✅ Resolved |
| 34 | Technical (runtime) | The pin sweep found (1) a fixed-array literal whose element emits pins while it is lowered runs those pins ahead of an earlier element's store-time parts (`[P { a: s(1), b: s(2) }, P { a: s(3), b: s(4) }]` ran `1324`), and (2) an owning element store through a pointer released the old element before a right side that may reach it (a pinned view in a temporary, or any call when the container is not local) | flattened leaf pins and the save path for such element stores / leave both | **AI — delegated by --auto-design:** the first option (see note) | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters · 12/12 categories · 34 candidates (all material; merged into AR-5..AR-26) · 9 residual limits · Effort: high/xhigh→unavailable · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-11-28 22:10; artifacts issue #41 and #55/#56/#74, the assessment probes WS1/WS2/WS3, `spec/04`, `spec/05`, `spec/17`, `compiler/src/own/`, `compiler/src/codegen/`, `compiler/tests/`, `benchmarks/`, `examples/`, `docs/`, `site/`

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| C1 Product and scope | ordered constructs, docs, strict-scope boundary | spec/04 §3, spec/05, the module-init path, about 20 host probes, docs and site pages | vbcc runtime (build-only); m68k legs for its own probes | 6 (CV-1..CV-6 → AR-5, AR-11, AR-8, AR-6, AR-20, AR-12) | general agent with the preflight-auditor brief | high |
| C2 Behavior and edges | view escape, release events, stable rule, guarded pins, loops | `own/` producers, liveness, about 40 host ASan/UBSan probes, immutable lifetime spec tests | m68k, vbcc, freestanding, FS-UAE; lambdas and `defer` bodies lightly | 9 (CV-7..CV-15 → AR-8, AR-7, AR-9, AR-6, AR-15, AR-5, AR-11) | no spec test pins condition-temporary timing (bears on AR-3) | high |
| C3 Technical and data | release IR, adoption, update IR form, fill order, naming, module layout | the IR, `own/`, `codegen/`, 9 host probes, file sizes | m68k; full loop-condition fill interleaving | 9 (CV-16..CV-24 → AR-8, AR-10, AR-15, AR-5, AR-9, AR-13, AR-14) | out of cluster: AR-7a, AR-7c, an index guard/read race (in AR-6) | high |
| C4 Risk and stakeholders | memory safety, m68k size and stack, vbcc, gates, the single-drop-authority plan, docs | emission counts over benchmarks/corpus/examples, synthetic m68k size and frame probes, gate sources, spec-test pins | post-change emission unmeasured; FS-UAE and `make bench` not run; `-O0` slot sharing unverified | 10 (CV-25..CV-34 → AR-8, AR-16, AR-22, AR-17, AR-18, AR-21, AR-19, AR-6, AR-20, AR-23) | predictions, not measurements | medium |

**Source note:** CV numbering is run-wide in cluster order (C1 → CV-1..CV-6, C2 → CV-7..CV-15, C3 → CV-16..CV-24, C4 → CV-25..CV-34). No Discovery keys. Residual limits: vbcc runtime, m68k probes, FS-UAE, `make bench`, lambdas and `defer` bodies, full loop-fill interleaving, post-change emission, `-O0` slot sharing, the rc24 install.

### Resolution Notes

**AR-1:** Authority: the user's invocation. Re-run on `a995cd87` (2026-11-28 21:30, release `clc`):
probes WS1/021 and 066 print `2 1` and `321` on host, hosted-amiga, and hosted-amiga-13 (debug
and release); probes WS2/219, 226, 227, 228, 229, 246, 247, and 260 show owned temporaries
released at scope end (260 reads 0 bytes back); probe WS3/310 reports a UBSan signed overflow at
`return ++y;`. Probe WS2/248 (E10026) belongs to the front-end plan and is not in this plan.

**AR-2:** Authority: the user's invocation. `--auto-commit` is not a make-plan option; it is read
as permission to commit and push the plan artifacts once the plan is complete. It grants nothing
for plan execution.

**AR-3:** Authority: the user (2026-11-28, question round). Options shown: A "Drop right after
each evaluation of the condition, scrutinee or step, before the body runs … Matches Rust and C++
full expressions"; B "after the taken branch; loops at the end of each iteration … the literal
reading for `if`". Hardening: a blind design challenger (Rust Reference temporary scopes; the
stdlib `Lock` and `File` handles; `else if` accumulation; `do`/`while` irregularity) recommended
A, confidence high. Consequence: a condition, scrutinee, or step expression is a full expression;
its temporaries and owners drop when that evaluation completes, in reverse creation order, before
the body runs or control leaves the statement, and again on every evaluation. The `for` init
clause is a statement of its own (AR-11). Where it is written: this register,
`site/language/ownership.md` (AR-20). `spec/` is unchanged.

**AR-4:** Authority: the user. The right side of an assignment is evaluated before the old value
of the target is released (spec/04 §3 assignment row), which removes the `docs/known-limitations.md`
§8 row for `s = stringOf(v)`. Evidence (C1): the emitted C is
`if (s) { FreeString(s); } s = NULL; s = cl_std_text_stringOf(v);`.

**AR-5:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: the user. The initializer walk (`compiler/src/codegen/program.rs:1140-1176`,
`:2902-3027`, "A module initializer has no IR function body") gets the AR-9 order rule, a release
of each initializer's `__cl_itmpN` owners after that initializer's own store, and the AR-10
unsigned increment.

**AR-6:** Authority: the user. Every ordered construct of spec/04 §3 follows AR-9, including the
hoisted-guard, read-versus-effect, move, view, address-taken, capture, volatile, and
compound-assignment shapes.

**AR-7:** Authority: the user (multiple choice). (a) the place-less arm of `check_update`
(`compiler/src/own/expr.rs:4666-4674`) only evaluates the operand, so a statement update through a
dereference emits nothing; it is fixed in Phase 1. (b) fixed per AR-24 in Phase 3. (c) first left
out, then fixed per AR-27 (follow-up round).

**AR-8:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design.
Eligibility: compiler mechanism inside the frozen spec, the AR-18 (`runtime-value-integrity`) and
AR-B2 (`eval-emission-integrity`) user rulings, and the confirmed scope; it neither rejects nor
newly accepts any program.
Objective: statement-end release in reverse creation order (spec/04 §3, spec/17:80, D5, PF-040)
with no new use-after-free and no change to today's accept/reject set.
Decision: classify each full expression (a `let` initializer, an expression statement, `return e`,
a condition, scrutinee, or step, a `for` init clause, an element-loop iterable). If it stores a
value whose type can hold a view or a `raw` pointer into a binding, element, or field, passes
such a value to a `take` parameter (instantiated type), or returns one, every generated owner it
created keeps today's placement and timing. Otherwise each such owner joins the per-statement
release list (newest first) with a recorded release event for its binding, leaves its scope's
ladder list, and is copied onto early edges and `Return.releases`. Owners keep their
`__cl_ownedN` spelling and are declared in every lowering pass. Inside generic bodies a type that
mentions a type parameter counts as able to hold a view.
Evidence: owners are generated locals moved to the body scope (`compiler/src/own/lower.rs:7171-7186`);
statement temporaries already drain with release events (`compiler/src/own.rs:2222-2295`); the
challenger measured that owners behind call-carried views have no loan the checker can see, so a
missed escape is a silent use-after-free (a `defer { v = bytes(stringOf(..)); }` probe), that a
provenance walk misses a `func`-value callee (`own/lower.rs:4677-4679`), and that
`xs.push(take toCString(stringOf("r")))` keeps a view without any store; immutable tests
`codegen_run_spec_test.rs:1141-1155, 1355-1396`, `non_lexical_lifetimes_spec_test.rs` (21 `held`
programs), `slice_temporary_integrity_spec_test.rs:1177`, the "a compiler-generated owner" phrase,
`conditional_projection_residue_spec_test.rs:3284-3314`.
Rejected alternatives: A (provenance walks give no "unknown" signal and miss shapes); B (moves
owners into nested scopes, breaks the inner-block-then-outer-read shape silently); C as first
written (misses `take` transfers and `raw`); D (breaks the `__cl_owned0` pin and the generated-owner
phrase; temporaries have no place state for partial move-outs).
Strongest counterargument: coarse — a statement that stores a view keeps unrelated owners (a
`File`, a `Tok`) until today's release point, which still departs from spec/04 §3 for that
statement.
Confidence: Med-High — a transfer path outside the three clauses would change it.
Hardening: blind design challenger (xhigh) recommended this rule (C′) over A–D; adopted unchanged.
The coarse case is a residual row in `docs/known-limitations.md` (AR-20).
Policy version: 1 · Root invocation ID: ad-eot-eca2bb29
Reopen triggers: an accepted program that becomes a use-after-free or gains a diagnostic under the
rule; a view-transfer path outside the three clauses; a spec test that changes.

**AR-9:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design.
Eligibility: compiler mechanism that implements AR-6 within spec/04 §3.
Objective: every observable order matches source order with the fewest pins.
Decision: classify each operand from the AST before lowering: E (call, closure call, intrinsic
other than `sizeof`, `offsetof`, `len`, `embed`, `++`/`--`, assignment, template, volatile access, a consumed or writably
lent non-duplicable place, a `borrow` capture), T (a run-time index; `/` or `%` unless the divisor is a
constant other than `0` and, for a signed type, `-1`; a float-to-integer conversion), S (literal, folded constant, or a by-value duplicable
local or parameter that is never address-taken in the function and that no operand of the
construct updates, moves, lends writably, or captures; pure non-trapping operators, members, and
casts over S), R (every other read: globals, views, raw dereferences, lent-parameter projections,
values of generic type). Operand *i* (never the last) is pinned when some later operand *j* has
(*i* is E and *j* is not S) or (*i* is not S and *j* is E); a T operand never counts as S. Today's
pin triggers (`contains_update`, statement-fill positions, hook callbacks) stay. A value operand
pins its value; a place operand (a lend, `take`, an index or member base, an assignment target)
pins only its location. Compound assignment treats the old-value read as the operand before the
right side. The rule covers call callee, receiver, and arguments; closure-call and intrinsic
arguments; non-short-circuit binary operands; index base and index; struct and array literal
operands; assignment and compound assignment; and, through AR-5, the initializer walk.
Evidence: `pair(next(), counter + 0)` → `1 0` defeats the one-sided rule; `pair(counter + 0,
next())` → `1 1`; `g += bumpG()` → 111; `pair(say(1), xs[i])` traps first; `pairv(len(s), eat(take
s))`, `pairv(i32(v[0]), setFirst(borrow buf))`, `pair(x, poke(&x))`, a `borrow` capture, owned
`ps2(mkS(), dig(mkS()))`, and the module-level forms (C2, C3, challenger probes); capturing closures
cannot be bound or passed as plain `func` (E10404, E10400) and globals cannot be lent (E10038), so
only `&` needs a whole-function scan.
Rejected alternatives: A (one-sided, unsound); B″ (sound, more pins after the last effect: about
47 example lines); C (rewrites every expression kind, largest debug size and stack); D (leaves the
AR-6 shapes broken).
Strongest counterargument: correctness rests on the S verdict; a wrong S silently reorders.
Confidence: High that A′ beats A/C/D; Med-High against B″ — the measured `-O0` size difference
would change it.
Hardening: blind design challenger (xhigh) found the one-sided rule unsound and proposed A′;
adopted. The aliasing spec tests (07) are the oracle for the S verdict.
Policy version: 1 · Root invocation ID: ad-eot-eca2bb29
Reopen triggers: a wrong-order program under the rule; a `make bench-compare` breach traced to pins.

**AR-10:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design.
Eligibility: IR and codegen mechanism for AR-1's DEF-602 within spec/04 §5 and spec/17 §14.
Decision: a value-position `++`/`--` on an integer place lowers to a `Materialize` whose value is
the update; its fill renders `t = P; P = (T)((uN)t ± 1u)` for postfix (value `t`) and
`t = (T)((uN)P ± 1u); P = t` for prefix, with `unsigned int` for types narrower than 32 bits, like
the existing binary path (`compiler/src/codegen/expr.rs:1066-1100`). In a guarded or loop context
the fill is the existing comma form. The place's pointer or run-time index is pinned first with
the existing helpers (`pin_operand_location`, `pin_deref_projection`), so `(*p())++` calls `p`
once. Floats keep the C operator (no overflow undefined behaviour).
Evidence: `codegen/expr.rs:807-810` renders raw `++(x)`; the renderer cannot allocate;
`Materialize` already means "a value stored into a compiler temporary … yielding the temporary"
(`compiler/src/ir.rs:295-345`); probe `(*p())++` (C3); C4 measured that the comma forms build
warning-free on host GCC 15.2, m68k GCC 16.2.0b, and vbcc, and are UBSan-clean at `INT_MAX` and on
`i8`.
Rejected alternatives: a temp field on `Unary` (76 match sites in 11 files); a new `ValueKind`
(more surface); a per-type C helper (a call per update on vbcc).
Strongest counterargument: three fill sites must learn the update form.
Confidence: High. Hardening: in-context layers; no challenger (reversible, contained).
Policy version: 1 · Root invocation ID: ad-eot-eca2bb29
Reopen triggers: a fill site that cannot express the form; a vbcc warning.

**AR-11:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Eligibility: edge-case mechanism; only one
viable option for the iterable. Decision: an element-loop iterable's owners release after the
loop statement (today's iterable temporary already does, `compiler/src/own/loops.rs:745-781`); a
`for` init clause is a full expression under AR-8 (a view-storing `let` keeps its owners).
Evidence: `for (b in bytes(stringOf("hi")))` reads `__cl_owned0` in the body (C1). Rejected: a
header drain (frees what the body reads). Confidence: High. Policy version: 1 · Root
ad-eot-eca2bb29 · Reopen: a loop header shape outside both.

**AR-12:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Eligibility: derived from spec/04 §3 and
spec/05 §15; the existing `__cl_tmpN` path already releases return temporaries before the ladder
(`compiler/src/codegen/cleanup.rs:374-536`, `:734-743`). Decision: a `return` statement's
temporaries and owners release after the value is stored, before defers and locals; each
statement inside a `defer` body releases its own at its end, in every ladder copy. Evidence:
probe `work()` prints `drop 8` after the defer today (C1). Rejected: after the defers (contradicts
statement end and reverse creation order). Confidence: High. Policy version: 1 · Root
ad-eot-eca2bb29 · Reopen: a spec test that pins the old order.

**AR-13:** Authority: AI — delegated by --auto-design. Decision: terms — *statement temporary*
(`__cl_tmpN`, a `TempId`), *generated owner* (`__cl_ownedN`, a generated local), *module-init
temporary* (`__cl_itmpN`), *pin* (evaluate an operand into a temporary at its own position).
Evidence: spec tests pin the spellings and the two phrases (`conditional_projection_residue_spec_test.rs:10345,
10496, 10524, 19140, 19172`; `codegen_run_spec_test.rs:1384`). Rejected: renaming owners to
`__cl_tmpN` (breaks them). Confidence: High. Policy version: 1 · Root ad-eot-eca2bb29 · Reopen:
none expected.

**AR-14:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Decision: new submodules in the existing
`impl FunctionChecker` / `impl Emitter` split pattern: `compiler/src/own/sequencing.rs` (E/T/S/R
classifier, pin decision; also called by the initializer walk), `compiler/src/own/statement_owners.rs`
(AR-8 classification and owner drain), `compiler/src/codegen/updates.rs` (update fill rendering).
Evidence: `own/lower.rs` 7,568 lines, `own/expr.rs` 5,648, `codegen/function.rs` 5,666,
`codegen/program.rs` 5,371, `codegen/guards.rs` 2,285; precedent `own/instance_check.rs`. `order`
is avoided as a name because it already means registration order (`compiler/src/ir.rs:480-483`).
Confidence: Med (the split may follow the code during execution). Policy version: 1 · Root
ad-eot-eca2bb29 · Reopen: a module whose content fits better in an existing file under 700 lines.

**AR-15:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Decision: in an eager context a pin is a
statement emitted at the operand's own position; inside an `&&`/`||` right operand, a `?:` arm, or
a loop condition the pin is a deferred `Materialize` filled in tree order (`emit_guards`, the
loop prefill); a bare deferred `Materialize` produced in an eager context (`own/lower.rs:405-412`,
`own/call.rs:715-731`, `materialize_guard_operand`) is settled at its own position through the
emitter's fill path (`prefilled_materializations`, `compiler/src/codegen/guards.rs:519-591`).
Owned operands are bound at their own position, not in the call's later mode pass
(`own/call.rs:704-710`); an adopted pin is not released. Evidence: `three(c ? len(m[next()]) : 0,
next(), 0)` would reorder under mixed pins (C3); `t() && pairv(next(), next()) == 12` and the
`while` form reverse today (C2). Rejected: deferring every pin (changes eager emission widely).
Confidence: Med-High. Policy version: 1 · Root ad-eot-eca2bb29 · Reopen: an order regression in a
guarded or loop shape.

**AR-16:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design (testing strategy; commands from `AGENTS.md`
and the `Makefile`, all with `IMAGE=clorraine-sdk:windows-cli`). Phase gates per 99; the final
gate runs `make verify` (it includes `make check`, `bench-shape`, every FS-UAE leg,
`differential`, `corpus-fs-uae`, `run-fault-amiga`) because only those legs run the 113 owned
temporaries in 26 example programs on target (C4), plus `make asan`, `make ubsan`,
`make corpus-amiga`, `make bench`, `make bench-base COMMIT=a995cd87`, `make bench-compare`,
`make bench-compile` (AR-23), and `make toolchain-check TOOLCHAIN=$HOME/.local/share/clorraine/toolchains/rc24`.
Precedent: `eval-emission-integrity` AR-B14 (`make verify` at close-out). Reopen: a leg that
cannot run on this host.

**AR-17:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Decision: AR-9 pins nothing in the
benchmark hot loops (no effectful later operand); `make bench-compare` keeps its 1% instruction and
`.text` guard (`tools/perf/bench.py:681-688`); a breach is a finding escalated to the user, never
waived here. The `-O0` (`m68k_debug`) size change is recorded in the phase notes. Evidence: C4
counts (no value-position update and no call with two effectful operands in `benchmarks/` or the
corpus; GCC and vbcc `-O2` neutral to pins). Policy version: 1 · Root ad-eot-eca2bb29 · Reopen: a
guard breach.

**AR-18:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Decision: no temporary-slot reuse (no new
machinery); the final phase measures the `-O0` frame of every example and demo before and after;
a function that crosses the existing W10004 warning threshold gets a known-limitations note.
Evidence: 250 pins grow a frame by 1,000 bytes at `-O0` (C4); AR-9's rule pins rarely (76 of 2,136
example calls under the broader draft). Rejected: slot reuse (new allocator machinery). Policy
version: 1 · Root ad-eot-eca2bb29 · Reopen: a demo or example over the threshold.

**AR-19:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Decision: codegen's derived releases
(`codegen/guards.rs:455-498`, `codegen/function.rs:1896-1931`, `codegen/cleanup.rs:693-743`) stay;
for a released owner they are null-safe no-ops. The final phase records how many remain for the
single-drop-authority plan. Evidence: drops zero their place (`compiler/src/codegen/drop.rs:27-39`).
Rejected: removing them here (that plan's scope). Policy version: 1 · Root ad-eot-eca2bb29 ·
Reopen: a bench breach caused by them.

**AR-20:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design (AGENTS.md "Docs follow the code").
Decision: `docs/known-limitations.md` (remove the AR-4 row; add rows for the AR-8 coarse case, a
temporary `cstring` handed to an API that keeps the pointer — `openScreen`'s title,
`stdlib/std.amiga.intuition.clo:108-111`, and `CreatePort`'s name, `stdlib/std.amiga.exec.clo:143-144`
— and the AR-25 defects; re-check §2's loop-condition text); `site/guide/known-limitations.md`
re-evaluated; `site/examples/hello.md` (`:64-109` shows and describes the exit-path release);
`site/language/ownership.md` gains a short "when temporaries drop" paragraph carrying AR-3;
`site/language/from-c.md` gains one sentence that operands evaluate left to right. Rejected: a
README or status-page note (the changelog is written at release time). Policy version: 1 · Root
ad-eot-eca2bb29 · Reopen: another page that states the old behaviour.

**AR-21:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Decision: the immutable spec tests that pin
generated spellings, numbering, labels, and phrases (`slice_temporary_integrity_spec_test.rs:1177`,
`def_backlog_closeout_spec_test.rs:615,622,628`, `def_backlog_completion_spec_test.rs:702-767`,
`def_raw_store_integrity_spec_test.rs:729`, `codegen_run_spec_test.rs:1141-1155, 1355-1396`,
`stage_spec_test.rs:1490-1494, 2621`, `non_lexical_lifetimes_spec_test.rs`, the phrase tests in
AR-13) are design constraints listed in each phase's acceptance; a task that would change one
stops and asks the user. Impl-test pins change only for the intended emission change
(AGENTS.md). Policy version: 1 · Root ad-eot-eca2bb29 · Reopen: a spec test in conflict with the
spec text itself.

**AR-22:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Decision: the spec suite carries a vbcc
build-only leg (`vbcc +aos68k -c99 -O2 -cpu=68000`, no warnings) for the increment, order, and
owner programs, following `compiler/tests/c_name_integrity_spec_test.rs:395-442`. Rejected:
editing the shape fixture (tooling change); the static argument. Policy version: 1 · Root
ad-eot-eca2bb29 · Reopen: vbcc missing from the image.

**AR-23:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design. Decision: `make bench-compile`, then
`compile_time.py compare --limit 10 --metric min_cpu_ns` against the `a995cd87` compiler at 21
runs per side (the method the `c-name-integrity` final gate used); a left-associated
effectful-operand chain is probed before and after and the stack-overflow threshold recorded in
the phase notes (no new generated workload). Policy version: 1 · Root ad-eot-eca2bb29 · Reopen: a
threshold drop that makes an existing test overflow.

**AR-24:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design (mechanism for the user's AR-7b choice).
Decision: a view stored past its statement whose backing is a nested generated owner reports
`E10030`, as its single-level form does. Evidence: `while (i < 2) { u = stringOf($"m{i}"); … }
println(u);` is accepted and an ASan heap-use-after-free (`__cl_owned1` released on the loop
`continue` path); `u = stringOf("m")` and `u = clone(stringOf("m"))` report `E10030` (probe
2026-11-28 22:20); AR-18 (`runtime-value-integrity`) rules a use of a view of a released
temporary after its statement is `E10030`; `conditional_projection_residue_spec_test.rs:3284-3314`
expects it for a loop element store. Rejected: keeping the owner alive past the loop (diverges from
the single-level rule). Confidence: High. Policy version: 1 · Root ad-eot-eca2bb29 · Reopen: a
nested shape that is memory-correct today and would gain the error.

**AR-25:** Authority: the user (follow-up round, 2026-11-28). The `assert` order and the `E10035`
name are fixed here (AR-27, AR-28). The `Array<str>` push leak stays out: in
`fill(borrow xs) { xs.push(stringOf("xy")); }` the caller later reads the pushed view, which is
valid only because the `String` is never freed (probe 2026-11-28 22:55, LeakSanitizer 11 bytes,
no use-after-free); a safe fix rejects such pushes or tracks the owner through the container, a
language decision for the single-drop-authority plan. It gets a `docs/known-limitations.md` row in
Phase 5 and is listed for filing.

**AR-27:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: the user. `assert` is an intrinsic "callable as free functions" (spec/04
§11), so its arguments follow the call row of spec/04 §3: the condition, then the message, and
the message is evaluated whether or not the condition holds. Evidence (probe 2026-11-28 22:52):
`assert(counter == 0, $"message {next()}");` traps with `E11213` today because the message's
template pieces are pinned before the condition and the emitter renders only the condition
(`compiler/src/codegen/function.rs:1336-1344`). Mechanism (delegated): `assert`'s two arguments go
through the AR-9 rule like any intrinsic call, so a non-S condition is pinned before an E message.
Evaluating the message only on failure was rejected because it needs a spec change.

**AR-28:** Authority: the user chose to fix the message by the existing spec-test rule;
mechanism AI — delegated by --auto-design. The rule (`conditional_projection_residue_spec_test.rs:1953-1961`,
`:2039-2063`, `:912-930`): one `E10030` when the backing is compiler-generated and no named local
carries the view, one `E10035` naming the local when the view derives from a named local. Probes
(2026-11-28 22:58): `return mk("xy").v;` reports the generated-owner `E10030` (correct);
`let b: str = mk("xy").v; return b;` reports `E10035` for `'b'` (correct);
`ys[0] = mk("xy").v; return ys[0];` reports `E10035` for `'__cl_owned0'`. Decision: when the
local-owner judgment finds a generated owner, it names the user local the returned view derives
through (`'ys'`), as in the `names` precedent; with no such local it stays the generated-owner
`E10030`. No diagnostic text names a `__cl_` spelling. Correction disclosed: the question round
described the fix as "report as E10030"; the full rule gives `E10035` naming `ys` for this shape.
Policy version: 1 · Root ad-eot-eca2bb29 · Reopen: a spec test that expects otherwise.

**AR-26:** _(Amended by §Preflight amendments; where this note disagrees with that section or with the 03 documents, they win.)_ Authority: AI — delegated by --auto-design (testing strategy; the project's
`<feature>_spec_test.rs` / `<feature>_impl_test.rs` convention). Programs, including the `Tok`
helper module, are written inline into the scratch folder at test time. Policy version: 1 · Root
ad-eot-eca2bb29.

**AR-29 (runtime, exec-plan 2026-11-29):** Authority: AI — delegated by --auto-design.
Eligibility: implementation sequencing of the commit operation the user authorized
(`--auto-commit`); it changes no product behaviour, scope, or gate. Objective: every pushed
commit leaves `main` green while the work is committed and pushed promptly. Decision: commit and
push once per phase, after the phase gate passes and the phase review's findings are resolved;
review fixes are follow-up commits. Evidence: the spec tasks add red cases by design (07
§Red-phase notes); the `c-name-integrity` plan ran `--auto-commit` the same way ("one commit and
push per phase … so `main` never carries a red spec test", its 99 §Rules); `.github/workflows/check.yml`
runs `cargo test --workspace` on push. Rejected alternatives: per task (pushes a red suite);
`#[ignore]` on red cases until green (edits the oracle's run state). Strongest counterargument: a
crash mid-phase leaves the phase's work uncommitted (the files stay on disk and the plan marks
say where it stopped). Confidence: High. Hardening: in-context; reversible. Policy version: 1 ·
Root invocation ID: ad-ep-eot-7f3a91c2 · Reopen triggers: the user asks for per-task commits.

**AR-30 (runtime, exec-plan 2026-11-29):** Authority: AI — delegated by --auto-design.
Eligibility: compiler mechanism inside AR-15 (a deferred fill is settled at its own position only
in an eager context; guarded and loop contexts keep deferred fills in tree order); a necessary
correction of a regression the Phase 1 change exposed, no scope change. Objective: FR-1 order in
loop conditions with no new pin form and no change for programs without `++`/`--`. Decision (as
narrowed after the Phase 1 review): `settle_projection_base` (`compiler/src/own/lower.rs`) does
not settle a `Materialize` whose value is an integer update while `in_loop_condition` holds; every
other deferred fill settles exactly as at `a995cd87`. The first form (no settling at all inside a
loop condition) reordered `while (f3(arr()[bump() % 4], arr3(), c) < …)` to arr3, arr, bump (review
finding SR-002): a later by-value fixed-array argument is still a loop-head statement, so every
argument before it must settle too. An update inside a loop condition was always a per-iteration
fill before this plan (base `pin_update_value` → `materialize_loop_condition_operand`), so the
narrowed rule keeps base behaviour for every shape; mixed shapes such as
`f(i++, arr()[bump()])` in a loop condition stay misordered as on base and belong to task 2.2.5. Evidence: the impl pin `should_fill_an_updating_loop_condition_per_iteration`
failed with `__cl_tmp1 = i; i = …; __cl_tmp0 = i;` in a flat `goto` loop; after the change the loop
is `while (1) { __cl_tmp0 = i; __cl_tmp1 = i; i = …; … }` again; the function's own doc already
exempts guarded operands for the same reason. Rejected alternatives: no settling at all inside a loop
condition (the first form; SR-002); keeping a raw `Unary` update in loop conditions (leaves the
signed C operator there, against FR-7); a special case for update
arguments in `own/call.rs` (the same defect stays for any deferred argument fill in a loop
condition). Strongest counterargument: other loop-condition shapes that settled a fill before now
keep it deferred, which can move their impl pins. Confidence: High. Hardening: in-context;
reversible; the full gate and the phase review check the blast radius. Policy version: 1 · Root
invocation ID: ad-ep-eot-7f3a91c2 · Reopen triggers: an order regression in a loop condition.

**AR-31 (runtime, exec-plan 2026-11-29):** Authority: AI — delegated by --auto-design.
Eligibility: testing strategy inside FR-1 and AR-15 (no product, scope, or spec change; no existing
case changes). Objective: the spec suite is the oracle for every FR-1 context the reviews showed
broken. Decision: ST-52 (three loop-condition shapes, from the Phase 1 semantics re-review) and
ST-53 (four guarded and loop shapes, from the Phase 1 correctness review's PE-1) join Phase 2's
spec, red, and green sets; acceptance criterion 1 reads ST-1..ST-53. Evidence: the re-review
probes print `f4 0 0 1`, `two 1 0` (head = base); PE-1 prints `false` for `c && i + i++ == 2`.
Rejected alternatives: impl tests only (emitted-C text does not judge behaviour; the spec suite
is where FR-1 is pinned); leaving them (the phase would ship knowing an FR-1 context is broken).
Strongest counterargument: the spec set grows during execution. Confidence: High. Hardening:
in-context. Policy version: 1 · Root invocation ID: ad-ep-eot-7f3a91c2 · Reopen triggers: a case
the front end rejects for an unrelated reason (reported, never rewritten).

**AR-32 (runtime, exec-plan 2026-11-29):** Authority: AI — delegated by --auto-design.
Eligibility: compiler mechanism inside AR-15 (pin form per context). Objective: FR-1 order in loop
conditions and guarded operands (ST-52, ST-53) with no new pin form. Decision: (1) a loop condition
whose lowering emits loop-head statements anyway — an eagerly evaluated call argument or dot
receiver with no C value form (`argument_needs_statement_position`), or an element or member of a
by-value fixed-array call result — is lowered with statement pins (`loop_condition_statements`):
its pins and settles become head statements in source order, which rerun before every test
because such a loop already takes the flat `goto` form; every other loop condition keeps deferred
per-iteration fills; (2) a guarded pin of a pure, copyable scalar read is a forced deferred fill
(`materialize_forced`), so `c && i + i++ == 2` reads `i` first. Evidence: before the change ST-52(a)
printed `arr 10` before `say 0` (the argument's `__cl_ownedN` binding was a head statement) and
ST-53 printed `false 2`; after it ST-1..ST-53 pass on every leg in all three runs. Rejected
alternatives: moving the head statements into the prefill (the owned-argument and fixed-array
bindings have no deferred form; a large change); statement pins for every loop condition
(flattens every loop with a pin, and orders badly against the deferred owned-call fills
`materialize_owned_calls` creates). Strongest counterargument: a nested shape whose head statement
comes from a construct the predicate does not see keeps the base mixing. Confidence: Med-High.
Hardening: in-context; the phase review checks loop-condition shapes. Policy version: 1 · Root
invocation ID: ad-ep-eot-7f3a91c2 · Reopen triggers: a loop-condition order regression; a loop that
loses its structured shape without needing head statements.

**AR-33 (runtime, exec-plan 2026-11-29; surfaced to the owner, confirmed 2026-11-29):** Authority: AI — delegated by
--auto-design. Eligibility: compiler mechanism for the user's AR-4 ruling ("include" the recorded
use-after-free of a right side that reads a view of the old value); constrained by AR-21 (an
immutable spec test may not change). Objective: the AR-4 use-after-free fixed, every spec test
unchanged. Decision: `emit_assign` releases the old value first, as spec/03 O3 says ("Assignment
drops the live old value of the target first, then stores the new value"), unless the right side
can reach the old value: it reads a place or temporary whose type can hold a view, a pointer, or a
handle (anything but scalars and fixed arrays or structs built only from them), or the destination
is not a local (a global, a pointer target, a loop alias). Then the right side is evaluated into a
`__cl_new` scratch local, the old value is released, and the scratch value is stored. Evidence:
the plan's broader form ("every right side that is not stable") made `f = OpenFile();` print
`open, open, close, close`, failing `codegen_run_spec_test.rs:488-515`; with this rule that test
and ST-24 (`s = stringOf(v)`, ASan clean, `abc`) both pass; spec/04 §3 says only that the old value
"is dropped before the store". Rejected alternatives: the broader form (needs a spec-test change,
which is reserved); triggering only on named view bindings (misses a view the order pins already
copied into a `__cl_tmpN`). Strongest counterargument: AR-4's wording reads "the right side is
evaluated before the old value is released" for every right side; with this rule a right side
that cannot observe the old value (a call over constants) still runs after the release, so a
deleter's effects come first there, exactly as the immutable test requires. Confidence: High.
Hardening: in-context; surfaced in the session summary for the owner. Policy version: 1 · Root
invocation ID: ad-ep-eot-7f3a91c2 · Reopen triggers: the owner prefers the broader order (it needs
the spec-test change); an accepted program whose right side reaches the old value through storage
this rule does not count.

**AR-34 (runtime, exec-plan 2026-11-29):** Authority: AI — delegated by --auto-design.
Eligibility: compiler mechanism inside FR-1, FR-2, and AR-33; necessary corrections of problems the
Phase 2 change exposed. Decision: (1) the outermost fixed-array literal in an eager context decides
order pins over all of its leaf elements at once (nested rows flattened, `literal_leaf_pins`): a
non-stable leaf is pinned whole when a later leaf may emit statements while it is lowered (its own
order pins, an update, an effectful template part, an owned call argument's binding); rows are
never copied, and a leaf's own nested literals decide their own pins; (2) `StorePointer` keeps the
old element alive until the right side has run (its existing save path) also when the right side
reads storage that can reach the element and the element belongs to a local or temporary, or, for
any other container, whenever the right side is not a constant — the AR-33 rule for element stores.
Evidence: the executor's probe (`1324` against `1234` at base); after the change `p 1234`, `q 1234`,
`f 12 34`, `g 1 2 3 4`, `r 123456`, `h 1 2 3 3` on host `-O0`/`-O2` under ASan and UBSan; the
rejected first form (pin any leaf before an effectful leaf) added a temporary to every literal with
two calls and moved 19 more pins. Rejected alternatives: per-field stores for struct elements
(emitter machinery); leaving the element-store order (a pinned view argument would reach freed
memory). Strongest counterargument: the may-emit-statements predicate mirrors the pin sites and must
follow them if they change. Confidence: Med-High. Hardening: in-context; impl test
`should_evaluate_fixed_array_literal_leaves_in_order_when_an_element_emits_statements`; the phase
review checks literal shapes. Policy version: 1 · Root invocation ID: ad-ep-eot-7f3a91c2 · Reopen
triggers: a fixed-array literal evaluated out of order; a pin site added without the predicate.

**AR-33 (amended after the Phase 2 review, SR-006):** the "can reach the old value" test is
narrowed. A read counts only when its type can hold a view or a pointer: a string or array view, a
`cstring`, a `raw` pointer, a closure, a type parameter, or an aggregate that holds one (owned
handles, boxes of such types, function pointers, and `static str` no longer count; a recursive
struct is walked once). Every destination but a global is treated as a local: a parameter, an
out-slot, a capture, and a loop alias are reachable only through what the right side reads, since a
global cannot be lent. A store through a `raw` pointer or into a global keeps the save path for
any right side that is not a constant. Evidence: the review's `a = mk2(4, b)` (an unrelated `Tok`),
`a = mk(idOf(b) + 3)`, and the `borrow Tok?` out-parameter flipped to right-side-first at the
reviewed head; after the change they release first again, as at `911f87c1` and as spec/06 §4
states for out-parameters (ST-61 `drop 3`, `mk 4 5`, `drop 19`, `mk 20`), while every AR-4 view
shape and a right side that names the destination itself (`a = stringOf(a)`, `a = mk2(4, a)`,
`ss[0] = mk2(5, ss[0])`, the existing `__cl_save` path) stay ASan clean. Strongest
counterargument: a right side that reaches the old value through a global `raw` pointer to an
address-taken local still releases first (unsafe code; the slot is cleared, so it reads an empty
value, not freed memory). Confidence: Med-High. Reopen triggers: unchanged, plus an accepted safe
program whose right side reaches the old value through a handle.

**AR-35 (runtime, exec-plan 2026-11-29, Phase 2 review fixes):** Authority: AI — delegated by
--auto-design. Eligibility: necessary corrections of 🔴/🟠 review findings inside FR-1, FR-2,
FR-11, AR-4, AR-27, and AR-34; no spec change and no new pin form. Decisions: (1) a guarded order
pin of a non-duplicable or maybe-owning place, member, element, or dereference read leaves it a
read of its container (a copy into an owning temporary freed the element twice); (2) a writable
lend or a `take` of a duplicable value binds a copy, so it pins like any value; only a
non-duplicable lend keeps its location and only a moving `take` keeps its place; (3) the AR-34
may-emit-statements predicate also counts a call argument or dot receiver with no C value form;
(4) an index base that is a view descriptor is copied; (5) an `assert` message with no effect still
runs its runtime checks (lowered as a discarded value); (6) a literal operand in a statement-mode
loop condition pins as in an eager context; (7) an element store's bounds check runs at the target's
position whenever the right side emits statements of its own; a compound element assignment pins
the old element when the right side could change it; a nested element target settles its base
before its index; (8) a path `regs.a` whose head is a local overlay pointer is an effect; (9) a
deferred loop condition settles no `Materialize` into a loop-head statement; (10) a struct-literal
store whose type needs a release builds into a scratch local unless the store is stable. Evidence:
each review reproduction fails on the reviewed state and passes after the change (ST-54..ST-61,
impl cases `reviewcompound`, `reviewoverlay`, `reviewplainstore`); ASan and UBSan clean. Left as a
documented limitation (pre-existing, base behaves the same): SR-005, a guarded struct literal with
a fixed-array field (row widened in `docs/known-limitations.md` §8). Strongest counterargument: the
predicates of (3), (7), and (9) mirror pin sites and must follow them. Confidence: Med-High.
Hardening: one re-review of the fix diff. Policy version: 1 · Root invocation ID:
ad-ep-eot-7f3a91c2 · Reopen triggers: a guarded or loop-condition order regression; a bounds check
after a right-side effect.

**AR-35 (continued, after the Phase 2 re-review):** the single re-review found residuals of the
same findings; each got a delegated fix with no further re-review (policy): (11) an owned store
into a parameter or captured destination evaluates the right side first when it reads a
parameter, a capture, or a temporary whose type could carry or reach the old value (the caller may
lend the old value alongside, `g(x, x.s)`, which the checker accepts); (12) string and array views
count as reaching only when the destination's type can be viewed (`String`, `Buffer`, fixed arrays,
boxes, and aggregates or type parameters holding them), so reopening an opaque handle through a
view parameter (spec/06 §4 `openInto`) releases first again; (13) a path through an overlay struct
rooted at a module `const raw` or `let` base is an effect, and a path through any `raw` pointer is
never Stable; (14) the may-emit-statements predicate counts the callable value's and dot receiver's
order pins; (15) the raw-dereference element store emits the target's bounds check at the target
position like the plain store; (16) an `assert` condition with its own runtime check is stored
before the message's checks; (17) an indexed fixed-array literal pins its copyable elements before
the index; (18) a fixed-array `take` or writable lend keeps its place under a pin, as an unpinned
one does. Evidence: ST-62..ST-67 and impl case `reviewconstoverlay` (each reproduction failed on
the re-reviewed head); `cargo test --workspace` exit 0. Left documented (pre-existing, base
behaves the same): a store through a view reassigned by its own index, a struct literal with a
fixed-array field read as a value, and the unsafe-only reaches of the global-`raw` row.

**AR-36 (runtime, exec-plan 2026-11-29, Phase 3 implementation):** Authority: AI — delegated by
--auto-design. Where 03-03 was silent, the drain keeps today's placement whenever the
classification is unsure: (1) any `raw` argument is view-carrying whatever its pointee; (2) a
lambda with a `borrow` capture, an unknown callee mode or type, and a mode list that does not match
the arguments are view-carrying; (3) an element loop whose element type is lend-capable treats its
iterable as view-carrying (the body may copy an element that views the iterable's backing into an
outer place); (4) a view-carrying condition or init keeps today's timing for its temporaries as well as its
owners (moving those temporaries would newly reject accepted programs with `E10030` or open a
use-after-free); an iterable's temporaries are always releases of the loop scope; (5) a loop whose condition drains takes the flat `goto`
form, because storing the value and draining puts statements in the head; (6) owners are declared in
every pass (task 3.2.5): aligning the passes' binding ids alone reports `E10030` twice in three
immutable `v1_production_readiness_review2_spec_test` cases, so the explicit loop-owner escape
check records the owners it reported and liveness skips them (rejected: deleting the explicit
check, which moves `rr1-loop-escape-local`'s report from `v = inner` to `let inner`). Rejected alternatives: following the design clauses literally (a missed
escape path is a silent use-after-free); a codegen drain inside the structured `while (1)` loop
(more code for a shape no benchmark loop has). Strongest counterargument: the cautious readings
keep some temporaries alive to the end of scope that the spec would release at the statement end.
Confidence: Medium. Reopen trigger: an accepted program whose owner is released late only because
of readings (1)–(3), or a hot loop whose condition creates an owner. Evidence: the plan spec suite
72/74 on plain, ASan, and UBSan (the two failures are 3.2.5 and 3.2.6); 33 moved impl pins, each
compiled with both compilers and run under ASan, UBSan, and LeakSanitizer with identical output.

**AR-37 (runtime, exec-plan 2026-11-29, Phase 3 review fixes):** Authority: AI — delegated by
--auto-design. The Phase 3 review found accepted programs that the drain turned into
use-after-frees (memory-safety F1–F3, semantics SR-001, correctness RV-001); each got a delegated
fix that keeps today's placement: (1) every operand of a call through a callable value (a local,
parameter, module binding, or field of function, closure, or type-parameter type, or a callee
expression that is not a name) is judged with an unknown mode, since the target may be a closure
that stores what it is handed into a `borrow` capture; (2) an operand whose type holds a `raw`
pointer at any depth (fields, elements, boxes, type arguments; a type parameter or unknown type
counts) is view-carrying; (3) in a function that takes the address of storage able to hold a view,
every call's operands are judged with an unknown mode; (4) an element loop whose element's address
the function takes treats its iterable as view-carrying. Also: (5) a `return` truncates its own
pending releases once its edge carries them (no no-op release on the join path); (6) a flat loop
header that stores a `left && right` condition whose right side fills a temporary splits it like
the structured `while` header (left stored and tested, the right side's fills as statements), so
GCC 15 accepts it again under `-Werror` (the debug build's flags). The re-review found
unsafe reaches that no call site shows (a pointer another function stored in a module `raw`
global, an address `main` takes before another function's call, an address a helper returns, a
`raw u8` into a view's bytes stored through a pointer to a struct). **Ruled by the user
(2026-11-29): the whole-program rule.** (7) When the program's own code (any non-embedded module)
has an expression of type `raw T` whose `T` can hold a view or a pointer, or a `raw` cast of a view,
every call in the program judges its operands with an unknown mode, so those programs keep today's
placement everywhere; the embedded standard library is audited and exports no such pointer, so its
casts do not count (`ProgramInfo::launders_view_pointers`, `borrow::can_hold_view`,
`borrow::can_hold_pointer`). Rule (3) also counts storage that can hold a pointer. Outside the
guarantee stays only what 01 §Security names: a contracted `ffi` function. (8) The emission audit
found that a draining inner loop, now in the flat form, hung or failed to compile inside a
structured outer loop (an existing emitter defect, reachable from ordinary code after this phase):
a loop whose body made a flat loop takes the flat form too (`settle_loop_shape`), which also fixes
the pre-existing owner-making inner-condition shapes. (9) A loop condition whose only pending
entries free nothing (a generated owner with no drop) is not stored or drained, so the loop keeps
its structured form.
Rejected alternatives: a whole-program or interprocedural unsafe-write analysis (complexity
escalation); counting every handle operand (makes ST-26's `idOf(tok(7))` view-carrying).
Strongest counterargument: (1), (3), and (7) keep owners to the function's end in code that
never stores a view. Confidence: Medium. Reopen trigger: an accepted program with no contracted
`ffi` pointer that the drain turns into a use-after-free. Evidence: ST-68..ST-75 and impl cases
`drift` and `flatsplit` (each reproduction failed on the reviewed head).

**AR-38 (runtime, exec-plan 2026-11-29, Phase 4 implementation):** Authority: AI — delegated by
--auto-design. Where 03-04 was silent or wrong: (1) an operand is judged by what the walk left
inline, a later operand by its whole value (no pin before a read the walk already stored); (2)
`classify_value` is an emitter method so a `volatile` global or overlay field is an effect, as in
the function path, and a `const` global with no field path, a function or enum path, and a
capture-less lambda are stable; (3) intrinsic arguments and closure calls are pinned too (AR-9
lists them); (4) fixed-array values, values of unknown type, and owned values whose store
registers an owner are never pinned; (5) guarded pins and updates use the walk's existing guarded
statement form; (6) category 2 of 03-04 is `raw` pointers and duplicable aggregates holding one —
the document's `Array<str>` example cannot be a module `let` (`E11106`) and is corrected there;
(7) category 1's residual-field roots keep their release at the end of the init function, as the
code always did (03-04's "freed inline after the store" describes no existing code); (8) a
fixed-array or struct literal whose elements are stored one by one pins every earlier non-stable
element when a later element is bound by a statement first, so
`let g: i32[3] = [next(), counter, next()];` is `1 1 2` as in a function body (issue #104, found
by the executor; 03-04's premise that such literals need no pin was false). Rejected alternatives:
judging every operand by its whole value (redundant pins); leaving #104 for a later plan
(module-initializer order is this phase's requirement). The Phase 4 review found (4)'s premise false
and further gaps; each got a delegated fix: (9) an initializer keeps its owners to the end of the
init function when the program's own code handles view pointers (the user-ruled whole-program rule
of AR-37 (7), carried to codegen as `OwnershipOutput.launders_view_pointers`), closing a new
use-after-free; (10) a field or element read is stable only when it never steps through a `raw`
pointer or a `Box`; (11) a later operand that emits a bounds, division, float-to-integer, or view
check in an eager position orders the earlier effects before it, in fixed-array literals and
field-by-field struct literals, in any field order; (12) an owning struct literal, or a conditional
between such values, is pinned with a copy that registers no owner (its fields have theirs); (13)
an update through a dereferenced call stores the pointer once; (14) a `raw` cast of a `String`
counts for the whole-program rule (a pointer into a String's storage), user handles stay excluded;
(15) the init walk's zero values come from `empty_state`, so the freestanding profile (no `false`)
builds; (16) a short-circuit's decision is stored once and its right side runs guarded by it, so
its owners release after the initializer's store; (17) the function path's `slice`, `rawSlice`,
and `rawStr` arguments take the order pins (a fixed-array source by location only); (18) the
array-of-structs order case is kept as a guard and a shape the Phase 3 compiler gets wrong is
added. The single re-review found one more (memory-safety 🔴) and the correctness re-review a
pre-existing silent check omission (issue #116); delegated fixes, no further re-review: (19) a
pinned owning literal's copy takes over ownership — it is the registered owner and the literal's
field sources are emptied right after the store on the same guarded path (only the chosen arm's for
a conditional), accepted only when every owned field is an init local, a field of one, a fresh
result, a null, or a nested literal of the same kind — so moving the copy into a field-by-field or
element-by-element store releases each handle once (rejected: skipping the pin for moving
consumers, which must recognize every moving consumer, and a miss is a silent double free); (20) a
field-by-field literal emits each plain field's runtime checks right before the field's store,
inside its guarded block, and the three conditional element stores of the store core run their
arms' element checks (function bodies unaffected: the flag is off there). Strongest
counterargument: (9) and (14) keep owners to the end of initialization in programs that never
store a view. Confidence: Medium. Reopen trigger: an initializer whose observable order
differs from the same expression in a function body. Evidence: the plan spec suite (ST-41..ST-45
and the #104 case), the initializer impl cases, and sanitizer probes against the Phase 3 compiler.

**Owner rulings on the surfaced items (2026-11-29):** Authority: the user, who asked the
orchestrator to choose the best option for both and accepted that choice.
- **AR-33 (owned-store order): confirmed as amended.** An owned assignment releases the old value
  first (spec/03 O3, spec/06 §4, the immutable `codegen_run_spec_test.rs:488-515`), and evaluates
  the right side first only when it can reach the old value (a view, a `raw` pointer, or a parameter
  or capture that may alias it). Rejected: right side first for every non-stable value, which needs
  a spec-test change and opens a new file before closing the old one (`f = createFile(p)`), so an
  exclusive `MODE_NEWFILE` reopen of the same file fails on AmigaDOS.
- **SR2-005 (a struct literal with a fixed-array field, or with two or more effectful owned fields,
  inside a short-circuit right side, a `?:` arm, or a loop condition, or read as a value): kept as
  the documented limitation** (`docs/known-limitations.md` §8 row and its workaround), filed as a
  follow-up issue at plan close-out, not fixed in this plan. Reasons: pre-existing (the base
  compilers behave the same), a narrow shape, host and m68k GCC evaluate the fields left to right,
  and the fix would rework the guarded fill machinery under strict scope. Rejected: fixing it here
  (complexity escalation for a pre-existing defect).

**AR-23 outcome (owner ruling, 2026-11-30):** the compile-time criterion (`--limit 10`, min CPU, 21
runs against `a995cd87`) failed reproducibly on `generated/mixed-4000` (+12%) and
`generated/calls-4000` (+11%) while real programs and the corpus stayed within noise and the m68k
code was unchanged. The user accepted the cost and asked for a follow-up (issue #118) instead of an
optimization round in this plan. The stack threshold rose from 1170 to 1220 terms, so AR-23's
reopen trigger did not fire.

## Preflight amendments

Preflight (`00-preflight-report.md`, `--auto-design`, policy version 1, root invocation
`ad-pf-eot-5c1d8e27`, 2026-11-29) found new codebase evidence that reopens AR-8, AR-9, AR-10, and
AR-11 and refines AR-5, AR-12, AR-14..AR-24, AR-26, and AR-27. **Where an original note above
disagrees with this section or with the 03 documents, this section and the 03 documents win.**
Every amendment is `Authority: AI — delegated by --auto-design`, eligibility "compiler mechanism,
testing strategy, or implementation sequencing inside the confirmed scope"; none changes `spec/`,
a spec test, or the user's rulings AR-1..AR-7, AR-25, AR-27, AR-28, and none accepts risk. The
full evidence, rejected options, and challenger verdicts are in the report's findings.

**AR-8 (reopened, PF-001, PF-002, PF-004, PF-005):** its reopen trigger fired — accepted,
ASan-clean programs that hand a lend past the statement outside the three clauses: a callee that
stores a lent view into a writable-lend parameter (`add(borrow xs, view(stringOf("hello")))`), a
store through `*p`, a `raw` argument the callee writes through, an `Array<str>` result
(`may_carry_view` sees only struct fields), and a stored `Screen?` that keeps its title pointer.
Decision: a full expression is view-carrying when it (i) stores a lend-capable value into any
assignment target, (ii) `take`-passes one, (iii) returns one, or (iv) writably lends a
lend-capable place that outlives the statement, or passes a `raw` argument whose pointee is
lend-capable. *Lend-capable* is one shared predicate in `compiler/src/borrow.rs`: leaves `str`,
`static str`, `cstring`, `T[]`, `raw T`, every handle, `Box<T>`; it looks through fixed-array
elements, struct fields, `T?`, and every type argument; a type that mentions a type parameter
counts. A struct with a handle field is therefore lend-capable, so every `Array<T>` is, through
its `Buffer` field (coarse, safe); `i32[4]` and a struct of scalars are not. Every full
expression — conditions, scrutinees, steps, `return`, and element-loop iterables included — is
classified first; the AR-3/AR-11/AR-12 drain points apply to the others. 01 §Security names the
one case outside the guarantee: a contracted `ffi` function that keeps a pointer against its
contract (spec/12 §7 defers `stores`, E90003). Rejected: a clause (iv) over every writable lend
(probe WS2/260's temporary `File` would stay open, ST-31); rejecting the storing callee (rejects
accepted programs; out of strict scope); a user risk acceptance (not needed once handles count).
Strongest counterargument: still a list of escape paths, and coarser (every handle store keeps
today's placement). Confidence: Med-High. Hardening: challenger converged and added the `raw`
argument path. Reopen triggers: a fifth transfer path; a stdlib wrapper that keeps a pointer
inside a handle it is only read-lent.

**AR-9 (refined, PF-006, PF-033):** S is limited to scalar locals and parameters that are never
the operand of `&` in the function; every member or element read of an aggregate (fixed-array
parameters included, which C receives as pointers) is R. Evidence: `&s.a`, `&xs[0]`, a `raw` cast
of a fixed array, and a fixed-array parameter all reorder today (`10 0`, ST-49). The classifier is
a `FunctionChecker` method (type-name calls are casts through `sema.type_casts`). Rejected:
widening the address-taken definition (one missed form reorders silently). Confidence: Med.
Challenger: converged on the scalar rule.

**AR-10 (refined, PF-007, PF-031):** in an eager context a value-position update is pinned into a
fresh statement temporary by a `Statement::Assign` at its own position and rendered
`t = P; P = (T)((uN)t ± 1u)` (prefix: `t = (T)((uN)P ± 1u); P = t`); `Materialize` is used only
in guarded and loop-condition contexts, where `pin_update_value` already returns it; the
loop-condition prefill renders statements. Evidence: a `Materialize` in an eager context is
filled after the statement's other pins, so `three(gi++, readG(), 0)` would print `200` in
Phase 1 (`300` today, ST-51). Confidence: High. Challenger: chose this form.

**AR-11 (reopened, PF-003):** the element-loop iterable's temporary and owners are releases of the
loop's own scope (`own/loops.rs:646-647`), so the ladder releases them on the normal exit, on
`break`, and on `return` after the body's scopes, and never on `continue`; a view-carrying
iterable expression keeps today's placement for its owners, and only its temporary is a
loop-scope release (ST-37(m)). Evidence: the
iterable's `__cl_tmpN` is a pending release copied onto every early edge today, so an owned
iterable segfaults after a `continue` and before a body `defer` (ST-48(a), (b), (f)); keeping the
new owners pending would extend the defect to views. This is the same rule issue #41 states (a
temporary lives to the end of its statement), so it is in scope. Rejected: tagging pending entries
with an exit depth (the same rule spread over every exit site). Confidence: High. Challenger:
converged and extended it to the temporary.

**AR-12 (refined, PF-004):** a view-carrying `return` keeps today's placement; every other
`return` releases its owners after the value is stored and before the ladder.

**AR-5 / AR-14 (refined, PF-010, PF-017):** the initializer walk keeps its `init_retain_owners`
(`codegen/program.rs:1236-1241`) owners retained; an initializer whose global is lend-capable but
not retained keeps the end-of-init release; every other initializer releases its owners after its
own store. `classify_value` lives in codegen next to `init_operand_is_pure`; `own/sequencing.rs`
stays private and `own.rs` re-exports `OperandClass` and `pin_positions`. An operand the walk
already emits as its own statement in source order is not pinned. Challenger: converged (three
categories).

**AR-27 (refined, PF-009):** the emitter evaluates the message on every path (today it renders
only `args[0]`). Consequence, stated in FR-11 and ST-46(d): a message whose own evaluation faults
(`$"bad {10 / z}"` with `z == 0`) faults although the condition holds — the direct result of the
user's "always evaluated" ruling. Reopen trigger: the user prefers the message only on failure
(a spec change).

**AR-15, AR-16, AR-17, AR-18, AR-19, AR-21, AR-22, AR-23, AR-24, AR-26, AR-20 (refined):**
AR-15's prefill path is the `prefilled_materializations` set (`codegen.rs:254`) with
`is_prefilled_materialization` and `prefill_loop_condition_materializations`
(`codegen/guards.rs:519, 538`) (PF-032). AR-16's final gate adds the probe runner of 01 acceptance
criterion 2 (PF-022). AR-17's hot-loop check is "the sieve and local-table loop bodies gain no
pin or temporary" (the sieve already pins `j` today) (PF-023). AR-18 and AR-23 get exact methods
and commands in 03-05 §Final gate, run after `make bench-base` (PF-019). AR-19 no longer records
a release count (strict scope, PF-024). AR-21 adds `def_zero_critical_spec_test.rs:474-499` and
counts 33 `let held` bindings (PF-011, PF-030). AR-22's vbcc leg counts only the exit status, as
the leg it copies does (PF-016). AR-24 applies to a view stored in a loop whose backing is a
scoped owner with nested owners in its producing call (PF-027). AR-26's fixtures use a linked C
stub with non-libc names (`probe_tok_alloc`, `probe_tok_free`, `probe_flush`), red and green run
plain and under each sanitizer, and each case is one program with its own `main` (PF-012..PF-014,
PF-021). AR-20's docs land in the phase that changes the behaviour, the `site/language/from-c.md`
sentence is dropped (no page states the old order; strict scope), the retained-`cstring` row
describes the stored-handle case, and two existing use-after-free shapes get rows (PF-005,
PF-018, PF-024, PF-035).
