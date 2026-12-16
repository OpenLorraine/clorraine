# Execution Plan: Single drop authority (G2)

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-16 19:53
> **Progress**: 53/53 tasks (100%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `7ea452d6` on `develop`
> **Plan baseline commit**: `e274d5bc` (reviewed plan `23274626` plus the #291 and #306 corrections); original emission baseline `f6893613`

## Overview

Follow [AR-01–09](00-ambiguity-register.md). Require independent preflight,
architecture and semantics sign-off on [03-03](03-03-proof.md#verifier)
before starting. Each phase depends on its predecessor. Run tasks in order:
session 1 establishes the [specification checks](07-testing-strategy.md),
session 2 implements and turns them green, session 3 hardens and verifies.

## Implementation Phases

| Phase | Subject | Tasks |
|---|---|---:|
| 1 | Target and compiler baselines | 5 |
| 2 | Shared concrete instances | 7 |
| 3 | Operation planning | 9 |
| 4 | Independent shadow comparison and corrections | 11 |
| 5 | Verifier | 6 |
| 6 | Authority switch | 8 |
| 7 | Acceptance and triage | 4 |

**Total: 50 tasks across 7 phases**

> **Execution rule:** these checkboxes are the sole progress record. After
> each transition use `python3 "${CODEOPS_PLUGIN_ROOT}/scripts/codeops_plan.py" mark --plan plans/single-drop-authority --task <id> --state <state>`.
> Mark `implemented` `[~]`, then `done` `[x]` after verification, or
> `blocked` `[!]` with `--note`. This updates the time and progress header.
> Resume the first `[~]`, then the first `[ ]`. Never batch marks.

### Checkpoint rules (AR-08/09)

Record a phase-start tree for `BASE` in each phase. Use AGENTS.md bounds,
SDK, scratch and review routing. Inspect both limitations pages after every
task. Each checkpoint includes size assessment, independent review of the
whole phase, caller and negative-control checks, and resolution of critical
or major findings. Add memory safety and emission integrity auditors for
compiler changes. Use `make emission-diff BASE=<plan baseline commit>` for
each compiler phase and [AR-02](00-ambiguity-register.md) for all differences.
Record results in `05-findings.md`. Use the git-commit skill locally after
a green gate. Keep #147 open.

## Phase 1: Target and compiler baselines

> **Reasoning**: high — reject incomparable measurements before migration
> **Phase baseline tree**: 8ae2bc0c4f050d702a4c110ab6e81219a992457d
> **Expected modifications**: `tools/perf/bench.py`, `tools/perf/tests/{test_vbcc,test_bench}.py`, `benchmarks/README.md`, `site/project/verification.md`, `AGENTS.md` (bench rows), `plans/single-drop-authority/{99-execution-plan,05-findings}.md`, `codeops/file-size-decisions.md` · scope mode: strict

- [x] 1.1.1 [spec-author] Write ST-01 in `tools/perf/tests/test_vbcc.py`; run `make bench-test` red on the missing guard. ✅ (completed: 2026-12-13 13:06; ST-01 red: make bench-test 51 failures, 2 errors, all test_vbcc (missing guard))
- [x] 1.2.1 Measure the linked artifact and record tool and flags in `tools/perf/bench.py` (03-04, AR-07); extend synthetic documents in `test_bench.py`. ✅ (completed: 2026-12-13 13:06; vbcc_release measured with vc; identity and flags recorded; synthetic documents extended; bench-test 130 OK)
- [x] 1.2.2 Enforce and display the guard in `bench.py`; run ST-01 green and document regeneration in the benchmark guidance. ✅ (completed: 2026-12-13 13:06; guard enforced and shown; ST-01 green (130 OK); regeneration documented in benchmarks/README, site verification, AGENTS.md)
- [x] 1.3.1 Check build and missing-metric failure paths; capture matched target, release and warm debug baselines in `05-findings.md` (03-04, ST-13). ✅ (completed: 2026-12-13 13:26; matched target compare passed; old documents refused with regeneration; compile, wrapper (2.70 s, 258 MB) and warm test (712.5 s, 5758/0/4) baselines in 05-findings)
- [x] 1.3.2 Review the baseline and run the checkpoint rules. ✅ (completed: 2026-12-13 13:53; review clean; file-size: test_vbcc keep-whole, bench/test_bench deferred (AR-09); make gate check+ubsan passed)

**Verify (gate)**: `make gate BASE=<phase 1 baseline>`

## Phase 2: Shared concrete instances

> **Reasoning**: xhigh — preserve identity and failure behavior for every emission

- [x] 2.1.1 [spec-author] Write ST-02 identity, ST-03 and ST-10 unresolved type controls in `compiler/tests/concrete_instances_spec_test.rs`; demonstrate missing preparation in debug and release. ✅ (completed: 2026-12-13 14:07; 16 tests; red in debug and release with only E0432 (clc::ir::concrete missing); two E10305 guards green by design)
- [x] 2.2.1 Index ordinary, generic and lifted bodies from the collector in `ir/concrete.rs` (03-01, AR-03). ✅ (completed: 2026-12-13 14:19; concrete/origins suites green debug+release; front unit 483 OK; boundary OK; emission-diff e274d5bc 2133 identical, 0 panics)
- [x] 2.2.2 Number shared nested operands and specialize slots, signatures and closure sites in `ir/concrete/` (ST-02). ✅ (completed: 2026-12-13 14:19; concrete/origins suites green debug+release; front unit 483 OK; boundary OK; emission-diff e274d5bc 2133 identical, 0 panics)
- [x] 2.2.3 Resolve projections and producer-dependent fills in `ir/concrete/`; check contextual null and opaque controls (ST-03). ✅ (completed: 2026-12-13 14:19; concrete/origins suites green debug+release; front unit 483 OK; boundary OK; emission-diff e274d5bc 2133 identical, 0 panics)
- [x] 2.2.4 Preserve registration, drain positions, promotion and pre-move-out call modes in `own.rs`, `own/{flow,statement_owners,call,statements,lower,loops}.rs`; test origins and normal exit positions (AR-06). ✅ (completed: 2026-12-13 14:19; concrete/origins suites green debug+release; front unit 483 OK; boundary OK; emission-diff e274d5bc 2133 identical, 0 panics)
- [x] 2.2.5 Carry lifted origins through `own/lower.rs`; prepare after success in `driver.rs` and the internals test path. Keep legacy output; ST-02/03 green. ✅ (completed: 2026-12-13 14:19; concrete/origins suites green debug+release; front unit 483 OK; boundary OK; emission-diff e274d5bc 2133 identical, 0 panics)
- [x] 2.3.1 Check graph sharing, origin rollback, bounds and deterministic order in front-end tests; run ST-10 type controls also with `--release` and apply checkpoint rules. ✅ (completed: 2026-12-13 15:33; sharing, rollback, order and bounds tests; ST-10 release green; reviews: RV minor fixed, no major; audits clean; gate check+ubsan+asan passed)

**Verify (gate)**: `make gate BASE=<phase 2 baseline>`

## Phase 3: Operation planning

> **Reasoning**: xhigh — resolve concrete ownership independently of emission
> **Phase baseline tree**: bd2f647066ce68c4427cecabe594097f0426cfa2
> **Expected modifications**: `compiler/front/src/ir/actions*`, `compiler/front/src/ir/concrete*`, `compiler/front/src/{ir,own}*.rs` (planning inputs), `compiler/src/driver.rs`, `compiler/tests/concrete_actions_{spec,impl}_test.rs`, `compiler/cbackend/src/codegen/test_support.rs` (read-only helper access), plan documents, `codeops/file-size-decisions.md` · scope mode: strict

- [x] 3.1.1 [spec-author] Extend ST-02 and write ST-04/05 and ST-10 missing decision controls in `concrete_actions_spec_test.rs`; show absent operations fail in debug and release. ✅ (completed: 2026-12-13 16:49; 24 tests in concrete_actions_spec_test.rs (E0432-red in debug and release) plus 16 ST-04 store tests in concrete_actions_stores_spec_test.rs by an independent author (two were red on 915e6069 and one exposed the raw-projection move); ST-05 initializer rows move to 4.2.10)
- [x] 3.2.1 Encode ordered operations and concrete parameter forms in `ir/actions.rs` (03-02, AR-04). ✅ (completed: 2026-12-13 16:03; verified 2026-12-13: ST-02/04/05/10 24/24 debug+release, impl 8/8, front 483, boundary 67; 11,728-job ICE sweep clean; emission-diff 2133 identical)
- [x] 3.2.2 Build field, element and deleter recipes in `ir/actions/recipes.rs`; check ST-05 targets. ✅ (completed: 2026-12-13 16:03; verified 2026-12-13: ST-02/04/05/10 24/24 debug+release, impl 8/8, front 483, boundary 67; 11,728-job ICE sweep clean; emission-diff 2133 identical)
- [x] 3.2.3 Compute roots, costs and normal/forced helper inventories in `ir/actions/helpers.rs`; verify expression legality separately. ✅ (completed: 2026-12-13 16:03; verified 2026-12-13: ST-02/04/05/10 24/24 debug+release, impl 8/8, front 483, boundary 67; 11,728-job ICE sweep clean; emission-diff 2133 identical; the helper plan lives with the recipes in `ir/actions/recipes.rs`)
- [x] 3.2.4 Plan replacement, transfer and address alternatives in `ir/actions/stores.rs`; check ST-04. ✅ (completed: 2026-12-13 16:03; verified 2026-12-13: ST-02/04/05/10 24/24 debug+release, impl 8/8, front 483, boundary 67; 11,728-job ICE sweep clean; emission-diff 2133 identical)
- [x] 3.2.5 Bind discards, refills and guarded materializations in `ir/actions/temps.rs`; check ST-02/04. ✅ (completed: 2026-12-13 16:03; verified 2026-12-13: ST-02/04/05/10 24/24 debug+release, impl 8/8, front 483, boundary 67; 11,728-job ICE sweep clean; emission-diff 2133 identical; discards in `ir/actions/discards.rs`)
- [x] 3.2.6 Derive effective cleanup and result continuations in `ir/actions/exits.rs` (AR-02/06); test both reached prefixes. ✅ (completed: 2026-12-13 16:03; verified 2026-12-13: ST-02/04/05/10 24/24 debug+release, impl 8/8, front 483, boundary 67; 11,728-job ICE sweep clean; emission-diff 2133 identical)
- [x] 3.2.7 Plan initializer modes, independent pin origins and residuals in `ir/actions/initializers.rs`; require complete decisions before emission; ST-02/04/05 green. ✅ (completed: 2026-12-13 16:03; verified 2026-12-13: ST-02/04/05/10 24/24 debug+release, impl 8/8, front 483, boundary 67; 11,728-job ICE sweep clean; emission-diff 2133 identical. Scope narrowed at the checkpoint (review RV-005): occurrence types, recipes, named-call modes and retention landed; pins, residuals, field transfers, release order and the ST-05 initializer rows move to 4.2.10)
- [x] 3.3.1 Compare the 02 inventory with the planned operations, run ST-10 missing decision controls also with `--release` and apply checkpoint rules. ✅ (completed: 2026-12-13 19:06; inventory mapped (03-02 Inventory coverage); ST-10 controls green with --release; correctness review (3 rounds) and #129 owner ruling closed; memory-safety audit (MS-1/MS-2 fixed and confirmed); emission audit clean (2,133 identical, 7,138 test programs, deep chains; cost CPU 1.06x, RSS 1.37x); file-size verdicts recorded; make gate BASE=bd2f6470 passed on a0e52d82 (check, ubsan, asan))

**Verify (gate)**: `make gate BASE=<phase 3 baseline>`

## Phase 4: Independent shadow comparison and corrections

> **Reasoning**: xhigh — prevent a shared mistake from validating itself
> **Phase baseline tree**: e47de26af4b45dc40dadc78f0e1b16112105f7d0

- [x] 4.1.1 [spec-author] Write ST-06/07 mutation controls for `codegen/shadow.rs` and ST-12 runtime suites. Record red behavior before any fixes. ✅ (completed: 2026-12-13 20:46; shadow_comparison (16, E0432 red debug+release), shadow_replay (8: 6 red in debug, release green as required), approved_corrections (22: 17 red with the issue symptoms, 5 controls green))
- [x] 4.2.1 Pass the expected manifest through `backend.rs` and `backend/ALLOWLIST`; compare independently collected actual events in `codegen/shadow.rs` (03-03, AR-05). ✅ (completed: 2026-12-13 20:52; ir::shadow manifest + SiteIndex, codegen::shadow::compare (LCS-aligned, per statement and per exit), facade + ALLOWLIST (45 ir entries); ST-06 16/16; boundary 67)
- [x] 4.2.2 Instrument actual body, store, clear and exit paths in `function.rs`, `guards.rs`, `cleanup.rs`; test suppressed walks. ✅ (completed: 2026-12-13 22:30; instrumented body, store, clear, exit, ladder, defer and arm paths; suppressed walks record nothing (pending fragments commit only when written); ST-07 activation controls green)
- [x] 4.2.3 Capture committed expression, helper and initializer events in `expr.rs`, `drop.rs`, `program.rs`; run ST-06 and the first ST-07 replay. Initializer events are compared from 4.2.10 on, once the initializer plan exists. ✅ (completed: 2026-12-13 22:30; expression-form releases and emptyings committed through pending fragments; helper calls recorded at the outermost drop; initializer events compared in 4.2.10)
- [x] 4.2.4 Record every disagreement in `05-findings.md`; correct candidate errors at their source and apply AR-02 before any legacy change. ✅ (completed: 2026-12-13 22:30; every disagreement recorded in 05-findings; candidate rules corrected (exit drops, literal fields, temporaries, arms, fixed-array conditionals); non-AR-02 differences zero over the corpus (4 profiles x 2 modes) and 10,448 embedded-program jobs; #312 filed; emitted C identical)
- [x] 4.2.5 Correct #183 in `function.rs` and the relevant release logic; run aggregate replacement and alias controls under ASan. ✅ (completed: 2026-12-13 22:35; emitter: a struct that needs a drop emits it on replacement (drop.rs emits_drop); ST-12 #183 tests green (4); C differs in exactly the 11 #183 programs (10,448-job host diff vs c4ad5d6d), each diff the old-element release)
- [x] 4.2.6 Correct #303 in `cleanup.rs`; run early, sibling and nested exits under strict C. ✅ (completed: 2026-12-13 22:46; reached-defer exits inline, rungs link to the enclosing scope; ST-12 #303 4/4; C differs in exactly the 9 #303 programs beyond #183; defer/cleanup/exit/return suites green)
- [x] 4.2.7 Correct #304 at normal switch clause exits in `own/statements.rs` and cleanup rendering; check fallthrough, last label, explicit exit and warning controls. ✅ (completed: 2026-12-13 22:51; clause scope-end marker when the clause registered cleanup; ST-12 #304 2/2; C differs in exactly the 3 #304 programs; switch/defer/compile-fail/stage suites green)
- [x] 4.2.8 Correct #305 at false exits and shared flat break exits in `own/loops.rs` and cleanup rendering; check structured break and continue under ASan. Confirm ST-12 green. ✅ (completed: 2026-12-13 22:54; loop initializer scope-end marker at the exit; ST-12 #305 3/3; C differs in exactly the 3 #305 programs; loop suites green; ST-12 now red only on #129 (4.2.11))
- [x] 4.2.9 Correct the remaining #306 shapes (pinned lend of a conditional of `T` reads, a fresh-call arm, an `&&` loop condition) through the per-instance actions: a non-owning selection where the consumer lends, the arm move where it owns; keep evaluation order (AR-02 #306 note). ✅ (completed: 2026-12-13 23:19; lend-position pin snapshots a conditional of lent reads without owning; ST-12 30/30 (6 new #306 tests red at 895eb870); C unchanged on the sweep; shadow 0)
- [x] 4.2.11 Correct #129 (narrowed, AR-02) in `function.rs` store and move paths: a raw-projection right side (`p.f` or `(*p).f`) into a raw-reachable destination saves, stores, compares addresses, then empties the source and releases the save; run the raw-alias probes under ASan and confirm `s = clone(p.xs)` with an unrelated `s` keeps its C. ✅ (completed: 2026-12-13 23:08; emitter raw_alias_store + compare-first save form on assign/move/direct array store; ST-12 22/22; shadow 0 differences on 10,448 jobs; ST-07 8/8; C differs in exactly the 5 #129 programs)
- [x] 4.2.10 Build the full module initializer plan in `ir/actions/initializers.rs` (pins, residuals, field transfers, release order, indirect and closure call modes; 03-02 Initializers) following the 03-02 initializer rules; [spec-author] write the ST-05 initializer rows first (07 ST-05 and its additional controls). The instrumented initializer events are used only to compare, never to derive the plan. ✅ (completed: 2026-12-14 04:43; initializer slots/releases/calls/module releases derived from the AST and 03-02 rules; ST-05 15/15; initializer shadow entries: 0 differences on 10,466 jobs, OMIT controls live; C identical on 10,468 host + 1,350 m68k/freestanding corpus jobs)
- [x] 4.3.1 Replay ST-07 with the real negative control and clean build. Require zero unresolved differences and full C review before checkpoint. ✅ (completed: 2026-12-14 06:47; clean container build; ST-07 --include-ignored 8/8; emission diff vs 6e4373bc only the approved #303 message-drop line; full C review by correction; correctness and semantics reviews closed in 3 rounds; memory-safety and emission audits clean (doc and comparison findings handled, shared-exit gaps -> 5.2.5); make gate BASE=e47de26a passed (check, ubsan, asan, corpus-amiga, differential))

**Verify (gate)**: `make gate BASE=<phase 4 baseline>`

## Phase 5: Verifier

> **Reasoning**: xhigh — detect missing ownership work on branches and loops
> **Phase baseline tree**: cccac92ec4bb54f7f50747281e5391be1505b064

- [x] 5.1.1 [spec-author] Write ST-08/09 hand-built graph tests and ST-10 driver forcing in `ir_verifier_spec_test.rs`; run red. ✅ (completed: 2026-12-14 07:12; ir_verifier_spec_test.rs 26 tests, E0432/E0599 red in debug and release; always-clean stub fails all 17 violation tests and the forced driver test; always-violation stub fails the 5 clean-shape tests)
- [x] 5.2.1 Derive independent obligations and place states in `ir/verify.rs` (03-03, AR-06); check sibling recipe coverage, initializer pin deletion, transfer and read failures. ✅ (completed: 2026-12-14 08:26; ir_verifier_spec 26/26 debug+release; workspace debug run with the verifier on: no report; 10,514 sweep jobs, 2,133 corpus, 2,048 fuzz jobs: 0 reports; C byte-identical vs 37e03bc7)
- [x] 5.2.2 Propagate guarded alternatives, joins and loop exits in `ir/verify/flow.rs`; check ST-08/09. ✅ (completed: 2026-12-14 08:26; ir_verifier_spec 26/26 debug+release; workspace debug run with the verifier on: no report; 10,514 sweep jobs, 2,133 corpus, 2,048 fuzz jobs: 0 reports; C byte-identical vs 37e03bc7)
- [x] 5.2.3 Interpret cleanup continuations, statement owners and pending results in `ir/verify/cleanup.rs`; check ST-09. ✅ (completed: 2026-12-14 08:26; ir_verifier_spec 26/26 debug+release; workspace debug run with the verifier on: no report; 10,514 sweep jobs, 2,133 corpus, 2,048 fuzz jobs: 0 reports; C byte-identical vs 37e03bc7)
- [x] 5.2.4 Wire debug verification and forcing in `driver.rs`; exercise all-build completeness separately; ST-08–10 green. ✅ (completed: 2026-12-14 08:26; ir_verifier_spec 26/26 debug+release; workspace debug run with the verifier on: no report; 10,514 sweep jobs, 2,133 corpus, 2,048 fuzz jobs: 0 reports; C byte-identical vs 37e03bc7)
- [x] 5.2.5 Close the shared-exit attribution gaps of the shadow comparison: an edge written inside a ladder rung that several exits enter (phase 4 RV-009, `rung(k)`) and a flat `for` loop's `break` whose initializer release is written once at the loop exit's scope end (emission audit, `flat(n)` in 05-findings); expand such shared releases per incoming exit in `codegen/shadow.rs`, add both shapes to ST-07, and keep emitted C unchanged. ✅ (completed: 2026-12-14 08:35; rung edges expanded per entry, scope-end sharing for ordinary jumps; both shapes in ST-07 (red at ed710db3); shadow sweep 0; C unchanged)
- [x] 5.3.1 Add determinism and bounded-loop controls; rerun shadow with verification active and apply checkpoint rules. ✅ (completed: 2026-12-15 14:30; determinism and bounded-work controls 6/6; shadow with verification active 0 reports and 0 differences on workspace, sweep, corpus and fuzz; semantics review clean; make gate BASE=cccac92e passed at 7a0e8ae5)

**Verify (gate)**: `make gate BASE=<phase 5 baseline>`

## Phase 6: Authority switch

> **Reasoning**: xhigh — remove every legacy decision without changing the printer contract

> **Phase baseline tree**: d0b1e8f1fdfc18a1362ed1a2933b65b2392fd439

> **Entry condition**: every known plan/printer disagreement is resolved before
> 6.1.1 freezes the comparison evidence: the #323 shapes (a returned literal's
> owned fixed-array field, a generic discard at a fixed-array `T`) and the
> returned struct conditional with an owned `?:` field are mirrored by the plan
> and listed in the shadow replay inputs; #312 and #110 stay mirrored. A
> documented defect whose program the debug verifier stops on and whose
> release C does not build either way (#327) has no comparison to resolve and
> does not hold the switch. A new disagreement found later reopens this
> condition (the array-literal field with two or more `take`-call elements in
> a literal arm is the latest; it is mirrored before 6.1.1). A debug verifier
> stop on an accepted program where plan and printer agree holds the switch
> until it is fixed as a false report or exempted for a documented defect.

- [x] 6.1.1 [spec-author] Write ST-11 in `drop_boundary_spec_test.rs`; show red on real legacy access. Freeze clean comparison evidence first. ✅ (completed: 2026-12-15 14:41; ST-11 drop_boundary_spec_test.rs red at c84cfc85 on the 7 drops entries, the duplicable/emits_drop methods and forwarders, and the two debug-comparison rows (Lowered::with_shadow, ir::place_spelling) retired in 6.2.6; mutation controls green; clean comparison evidence frozen in 858ae4e7)
- [x] 6.2.1 Disable shadow with the first replacement. Consume concrete bodies and types in `codegen.rs`, `program.rs`, `function.rs` (03-01/02, AR-03/04); compare emitted symbols. ✅ (completed: 2026-12-15 18:48; emitter consumes prepared concrete bodies and types; emission-diff c84cfc85 0/2133, embedded 0/10654, symbols 0/12100; comparison kept live until the first ownership decision (6.2.3))
- [x] 6.2.2 Use planned ABI in `types.rs`, `calls.rs` and `function.rs`; verify prototype and call agreement. ✅ (completed: 2026-12-15 21:42; planned parameter forms and call type arguments; emission-diff c84cfc85 0/2133, embedded 0/10654; prototype/call agreement over 12,100 jobs identical to reference; comparison live and clean)
- [x] 6.2.3 Render stores, temp releases and clears in `function.rs`, `guards.rs` and `expr.rs`; run ST-04/12. ✅ (completed: 2026-12-16 00:19; stores, temp releases and clears from the plan inside statements; comparison off; emission-diff c84cfc85 0/2133, embedded 0/10654; frozen sweeps clean; ST-04 18/18, ST-12 75/75)
- [x] 6.2.4 Consume initializer and effective exit plans in `program.rs` and `cleanup.rs`; run ST-05/12. ✅ (completed: 2026-12-16 03:01; exit cleanup, returns and module initializers from the plan (per-occurrence records, owns removed); emission-diff c84cfc85 0/2133, embedded 0/10662; frozen sweeps clean; ST-05 15/15, ST-12 75/75)
- [x] 6.2.5 Spell recipes and planned helper bodies in `drop.rs`, `program.rs` and test support; verify both modes. ✅ (completed: 2026-12-16 03:54; recipes and helper bodies from the plan in both modes; needs_drop/duplicable gone from the backend, drops rows removed; emission-diff c84cfc85 0/2133, embedded 0/10662; make drop-helpers green; ST-11 10/11 (two debug-comparison rows left for 6.2.6))
- [x] 6.2.6 Retire comparison instrumentation with its legacy sites. Remove residual shadow module, facade decisions and exact allowlist entries; ST-11 green. ✅ (completed: 2026-12-16 04:34; comparison retired (recorder, manifest, facade rows, migration-only units); ST-11 11/11; releases spell their operation's recipe; non-IR facade 424 rows; emission-diff c84cfc85 0/2133, embedded 0/10664; make drop-helpers green)
- [x] 6.3.1 Audit all inventory consumers and exact non-IR set. Run both complete post-switch comparisons (03-03), checkpoint rules and ST-12. ✅ (completed: 2026-12-16 12:59; ST-11 21/21, ST-12 114/114; both comparisons recorded; correctness review clean at 8d6ece78, memory audit clean at b9fc1471; make gate BASE=d0b1e8f1 passed at 8d6ece78)

**Verify (gate)**: `make gate BASE=<phase 6 baseline>`

## Phase 7: Acceptance and triage

> **Reasoning**: high — reconcile tracked evidence with the actual shipping compiler

> **Phase baseline tree**: dea95b175f69fb6c030405ae31097e8216bdc3c7

- [x] 7.1.1 Recheck ST-13 prerequisites and both proof baselines in `05-findings.md`; no new behavior in this phase. ✅ (completed: 2026-12-16 13:56; target and cost baselines, frozen reference binaries and both proof baselines present and matching their recorded hashes)
- [x] 7.2.1 Reproduce and disposition every snapshot row, #291, #303, #304, #305 and #306; file the remaining move issue and link from #46 with evidence. Respect issue-close authority (AR-01). ✅ (completed: 2026-12-16 16:32; 46 issues triaged; 10 closed with owner approval; #119 regression fixed; move issue #337 linked from #46; #336-#339 filed)
- [x] 7.2.2 Update both limitations pages and affected guides; record paired target and compiler results, package layout and final emission evidence (03-04). ✅ (completed: 2026-12-16 18:22; target guard passed, all deltas +0.0%; compiler cost recorded, growth filed as #340; emission identical to c84cfc85, 4 #303 jobs against e274d5bc; dist and dist-verify passed; limitations pages updated through the phase)
- [x] 7.3.1 Complete whole-change review, `make asan`, `make dist`, `make dist-verify` and final acceptance. Reconcile `05-findings.md`, roadmap and release index. ✅ (completed: 2026-12-16 19:53; whole-change review clean; make asan passed; make verify passed at de9e09c0; dist and dist-verify passed; ledger, roadmap and release index reconciled)

**Verify (gate)**: `make gate BASE=<phase 7 baseline>` then `make verify`

## Success criteria

Close only with evidence for [all eleven criteria](01-requirements.md),
including the review of approved differences and the recorded issue outcomes.
