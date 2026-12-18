# Testing Strategy: A-normal-form lowering and move authority (G3)

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)
> **References**: RD-03 Acceptance Criteria, requirements AR-05/16/17/18, plan AR-02/AR-04..AR-14
> **CodeOps Artifact Schema**: 1

## Testing Overview

### Coverage goals

| Code type | Target |
|---|---|
| IR verifier, concrete check/effect planning, plan facts and lowering (front end) | every new invariant/state has an ST and a negative seed/mutation; generic instances and module initializers are covered |
| Emitted C behavior | every order/guard/lowering/initializer issue in the snapshot has a runtime ST case on host strict C99 and m68k where feasible, plus ASan/UBSan controls; per-profile fault contract is asserted with existing helpers |
| API/facade | exact `ALLOWLIST` (zero `order` rows, new `ir` rows/counts) and no-backend-classifier source checks |
| Output preservation | spec-derived goldens, corpus/run/staged expectations, differential, fuzzer smoke, FS-UAE gate lines compared to baseline; listed spec-breaking output exceptions have tests; #110 fixed under the 2026-12-18 owner ruling |
| Implementation pins | inventory of affected `*_impl_test.rs` pins rewritten only in the phase that changes C, each with its reason; spec tests untouched |

Test names state behavior. No test map or substitute task command exists: phases gate with
`make gate BASE=<phase baseline>`, Phase 2 expects no C change, Phase 3 runs
`make emission-diff BASE=<plan baseline>` and categorizes every expected ANF C delta (not a
byte-identity requirement), Phases 4/5 run `make emission-diff BASE=<Phase 3 baseline>` and require
byte-identical C except approved corrections with tests. Final acceptance is `make verify`,
`make bench-base COMMIT=<plan baseline>`, `make bench`, `make bench-compare`, `make asan`,
`make ubsan`, `make fuzz-smoke`.

Spec-test policy (AR-12): spec-derived expectations and C fragments are immutable oracles. No
spec-test expectation change is planned. Red cases that cannot pass until Phase 3 are held with
`#[ignore = "<reason>"]` in the live suite (AR-15); their red run uses `cargo test ... -- --ignored`,
and Phase 3 removes each hold before promoting them green. #110 was re-batched until the owner ruled on 2026-12-18 to fix it and update its spec test.
leak; #331's spec-derived output is already stored, the new ST-01 test verifies the fixed order,
and the existing `KNOWN_DEVIATIONS` marker is left untouched pending an owner ruling. Any
unexpected spec-test failure stops execution and is recorded for the owner's per-case ruling.

## Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

Expectations come from RD-03, `spec/04` §3/§4, `spec/17` §2/§8/§10/§11 (AR-04 ruling),
requirements AR-05/18, and issue #337. Do not change an expectation to match implementation.

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-01 | `let r: S = S { a: next(), b: [mk(1), mk(2)], c: next() };` with side-effecting calls; #128/#331 shapes; a pure literal control | Calls print in field/source order; constructed values correct; no fixed-array field call runs after a later field; strict C builds; pure literal uses no extra blocks | RD-03 Must/AC2; #128, #331; AR-02 |
| ST-02 | `useS(*(pickP(p)), next())` (#132); `x[i()] += g()` (spec 04 §4); `fs[i()](a())`; value/statement `++`/`--` and compound assignments on integer/float/pointer places | Pointer/index/side-effect order matches source left-to-right; compound target/index evaluated once before `g()`, old/new value and wrap width correct; updates lowered to statements (no update value node); same result on host and hosted-amiga | RD-03 AC2; #132; spec/04 §3/§4; AR-04/05 |
| ST-03 | `names[j];` with `j == names.len()` (#133), and a discarded index in a statement | Program faults with E11211 (`index out of range`) at the discarded index before any later output; untaken value is not optimized away | RD-03 AC2; #133; AR-05 |
| ST-04 | `false && xs[9]`, `true \|\| div(1,0)`, `c ? xs[9] : 0`, loop-condition faults (structured/multi-block), slice bounds on eager/lazy paths, module-initializer faults; taken `xs[9]` (runtime index), `1/0`, `MIN/-1`, `i8(1e30)`, `false && slice(xs, 0, 99)` and taken slice fault; a `defer` before the guarded operation; generic instances at i32/u32/f64/bool | Untaken paths do not fault; taken paths abort with E11211/E11210/E11212 on each profile's fault channel (host: first stderr line `error E112xx: ...` + abnormal status; hosted-amiga: fault line on stdout after expected output + exit 20; freestanding: documented report channel + exit 1); no cleanup ladder/defer runs; structured loop conditions emit no non-cleanup `goto` | spec/17 §10/§11; AR-05; requirements AR-18 |
| ST-05 | Safe constants: `xs[2]` on `i32[4]` (literal), `1 / 2`, runtime local `let n: i32 = 4; xs[n]`; a constant out-of-range fixed-array index; a view/string constant index; constant-zero and `MIN/-1` division/remainder; a float-cast zero divisor | Literal in-range fixed-array index emits no check; runtime local index still emits a check and reads correctly; constant out-of-range/negative fixed-array index is compile-time **E10216**, not a runtime E11211; view/string runtime indices are checked unless statically safe; non-zero constant divisor needs no zero check; signed `-1` check remains; constant-zero/`MIN/-1` lower without C `/0` to strict-C-safe code with the source fault order (divisor's E11212 check before E11210 trap) | spec/17 §10; spec/14 E10216/E1121x; AR-05 |
| ST-06 | Emit programs with bounds/division/float/slice faults and multi-line source statements; inspect C with line directives | C has a standalone `if (<pure planned condition>) cl_trap("E112xx", "<message>");` at the guarded source line; no guard expression is embedded in a value; a constant-zero division has no `/0`/inline trap and uses a typed zero placeholder; `#line N` repeats for sequenced statements/checks of one source statement, attributes multi-line generated statements/checks to that source statement's line, and never maps them to another line; `PlanView` exposes every `PlannedCheck` decision | AR-04/AR-05; spec/17 §11 |
| ST-07 | Inject a `Call` into a binary operand, conditional arm and a `Check` operand; a clean ANF graph; test retired-form absence and gating | Each malformed graph reports `internal compiler error: IR verifier: nested effect in <function> at <position>` in debug/test builds (exit 101, no C); clean graph passes; retired variants/`Statement::Guards` are absent by compile/source scan; `NestedEffect` default enforcement is off for ordinary Phase-2 compiles and enabled only by the Phase-5 task (direct verifier tests run in debug) | RD-03 Must/AC1; AR-04 |
| ST-08 | Template `$"a{next()}b{borrow xs[0]}c"`; template through raw deref (#289) with `String` ownership; module-initializer template; `assert(cond(), msg())` and `panic` path; `rawSlice`/`rawStr`/`slice` view construction | Placeholders evaluate left-to-right once; result text is `a1b2c`; no leak/UAF under ASan; placeholder copies released once; concrete template part calls/shapes preserved; assert evaluates condition then message and traps E11213 without cleanup; panic prints pointer/length message and aborts; slice/view values match baseline and slice E11211 faults on the evaluated path | RD-03 Must; #289; AR-07 |
| ST-09 | Capturing closure `let f = [x] (a: i32) => a + x; f(next())`; capturing closure passed as a value/parameter and called indirectly (including fixed-array return); borrow/write captures; FFI hook callback with live and expired environment (E11215); `len`, `sizeof`, `offsetof`, `embed`, volatile read/write intrinsic forms; `boxAlloc`; `$text` explicit text | Output and diagnostics equal baseline; captures evaluated in source order; closure calls reach the lifted function/specialization with environment argument; no double free/UAF; hook trampoline/wrapper matches spec §17 §8 and E11215 live-env rule; every intrinsic lowers through ordinary IR/shims with strict C and volatile semantics preserved | RD-03 Must; AR-07; spec/17 §8/§9 |
| ST-10 | ANF-heavy generic program with nested calls, conditionals, templates, closures, checks and intrinsics, instantiated at `i32`, `u32`, `i8`, `f64`, `bool`, `String`, `str` and a fixed-array type; compile twice on each profile with identical source/profile/flags | Per-profile byte-identical C between runs; stable temp numbering, block order and symbols; generic instances differ only by concrete planned decisions; check conditions/omitted checks and template conversion calls differ correctly per concrete type | RD-03 Must `determinism`; AR-04/AR-09 |
| ST-11 | Generic loop/conditional/move shapes: `while (k < 2 && view<T>(run ? xs[k] : b, k++) >= 0)` at `T=String`; `let d = cond ? [mk()] : [mk2()]`; #306/#326/#327/#329/#334 programs; generic fixed-array discard #323 | No double free/UAF/leak under ASan; emitted C builds strictly; generic `T` fixed-array discard uses the concrete instance form; loop conditions stay structured without non-cleanup `goto`; values/order match spec | #306, #323, #326, #327, #329, #334; #337; AR-06 |
| ST-12 | #129 global raw-pointer reassign, #325 raw pointer taken before statement, raw alias store `p.f = (*q).f`; a `take` in conditional arm | Plan records source/alias capture; runtime saves/compares/empties exactly once; value and output match spec; ASan clean; no lost release of consumed range; output exceptions listed with tests | #129, #325, #337; AR-06 |
| ST-13 | Plan-fact removal/corruption seeds with `#[doc(hidden)]` helpers: missing `BodyPlan.moves` entry, corrupted `MovePlan.source`/`empties`, missing `AliasCapture`, wrong/removed `MoveStrategy`, missing/wrong `DiscardForm`, missing `InitMove` and each initializer field, missing `PlannedCheck` at a Check site | Each seed reports `IR verifier: invalid move in <function> at <position>` (or `nested effect`/planning error for a missing check decision) with position text `block B statement I`, `block B terminator`, or `initializer <occurrence> slot <slot>`; unchanged plan verifies clean; verifier independently derives obligations and does not trust plan facts | #337 acceptance 3; AR-06 |
| ST-14 | Snapshot issue programs and initializer cases: #108, #115, #117, #130, #134, #136, #139, #157, #202, #328, #306 (remaining shapes); #128/#132/#133/#331 in ST-01/02/03; #289 in ST-08; #129/#325 in ST-12; #323/#326/#327/#329/#334 in ST-11; module initializer effects/checks/moves/templates/closures/slice faults; #110's updated spec test records the fixed cleanup and broad runtime shapes | Each fixed program exits cleanly with expected output and no leak/double release under strict C99 host + ASan/UBSan and m68k/vamos where supported; #130/#134/#331 order/output matches spec; initializer faults trap on the evaluated path; #110's borrowed temporaries are released once under the owner ruling | AR-08; RD-03 Must |
| ST-15 | Source scan of `compiler/cbackend/src`, `compiler/front/src/ir`/`own`, and facade `ALLOWLIST`; run boundary suites | Explicit removed-symbol list (all guard/template/closure/intrinsic/`$text`/slice/assert/panic/initializer AST-lowering predicates and heuristics) is absent; no `order`-tagged facade rows remain (including `ClosureSite`/`CaptureInfo`); new IR rows/counts are exact and no new non-IR row exists; no retired `ValueKind`/`Statement::Guards` remains; `backend_boundary_spec_test`/`drop_boundary_spec_test` pass and ST-11 authority checks stay green | RD-03 AC6; #337; AR-13 |
| ST-16 | Cross-profile output comparison over spec corpus, run/staged cases, examples, fuzzer seeds, benchmarks, initializer suites and FS-UAE gate lines; `make differential` | Spec-derived outputs/goldens/expectations unchanged; only listed spec-breaking programs' observable corrections differ (#128, #129, #130, #132, #133, #134, #331 and observable batch corrections #306/#325–#329/#334), each covered by a test; #110 fixed with its owner-authorized spec update; `make differential` matches host vs hosted-amiga; other spec tests/known-deviation markers untouched | RD-03 Must/AC3; AR-02/AR-12 |
| ST-17 | Record plan baseline commit in `05-findings.md`; run `make bench-base COMMIT=<plan baseline>`, `make bench`, `make bench-compare` with matched toolchain/flags; AR-23 spike table; Phase-3 early size signal | Per-benchmark output, net instructions, m68k GCC `.text` and vbcc `.text` stay within 1% (`bench.py compare`); totals are recorded advisory and the recorded spike (+0.08% GCC `.text`, +0.22% vbcc `.text`) remains the pre-plan reference/lower bound; early Phase-3 signal/contingency recorded if a program approaches 1% | RD-03 AC4; AR-09; AR-23 |
| ST-18 | Release/close checks: G3 issue list disposition, #337/#46/#147 state, docs/limitations, Windows cross build, `make dist-check`, implementation pin inventory | Every snapshot issue has a test or a recorded re-batch reason (#110 fixed under the owner ruling); #337 and #46 close only after all acceptance criteria; #147 stays open for G4; limitations/CHANGELOG/roadmap/release index reconciled; Windows cross build and dist-check pass; every rewritten implementation pin listed with its reason; the only spec expectation change is the owner-ruled #110 update | RD-03 AC5/8; AR-08/AR-12/AR-13; requirements AR-15 |

### Additional controls

- **ST-01/ST-02**: keep existing `evaluation_order_and_temporaries_spec_test.rs` and
  `eval_emission_integrity_spec_test.rs` expectations green; add controls that verify a pure
  conditional still uses no extra blocks and a pure operator produces the same C; add update/
  compound-assignment cases with single target/index evaluation and wrap widths.
- **ST-03–ST-06**: include loop conditions (structured and multi-block `for`), guarded operands
  with materialized values, module initializers, slice lazy paths, generic check instances and a
  check after a defer to prove no cleanup-ladder run; assert per-profile fault helper behavior
  (`check_host_fault`/`check_amiga_fault`).
- **ST-07/ST-13**: run verifier seeds and direct verifier tests in debug builds only (release
  builds ignore `CLORRAINE_FORCE_IR_VERIFIER`); assert fixed panic text/exit 101 for nested effect
  and `invalid move` positions; do not use retired value forms in final seeds.
- **ST-08/ST-09**: run under both ordinary and forced drop-helper modes (`make drop-helpers`,
  `CLORRAINE_FORCE_DROP_HELPERS=1`) and ASan/UBSan; output must match baseline except approved
  corrections; cover template/initializer/closure/hook/volatile/view-builder shapes and impl pin
  changes with reasons.
- **ST-11/ST-12**: run under both helper modes and ASan/UBSan; generic fixed-array discard planner/
  emitter agreement; include closure/hook fixed-array returns.
- **ST-16–ST-18**: these are gate/manual/script checks, not tests written into
  `move_authority_impl_test.rs`; run the commands and record evidence in `05-findings.md`.

## Test Files and Slices

| File | Role | Cases |
|---|---|---|
| `compiler/tests/anf_lowering_spec_test.rs` | New runtime/spec oracle for sequencing, checks, lowering, order/lowering issues, module initializers and #line | ST-01–ST-06, ST-08–ST-10, ST-14 |
| `compiler/tests/anf_lowering_impl_test.rs` | Plan/IR/emitter shape checks, driver verifier forcing, temp numbering, structured loops, source scan | ST-06, ST-07, ST-10, ST-15 |
| `compiler/tests/move_authority_spec_test.rs` | Plan facts + runtime/emission behavior for #337 and move issues | ST-11–ST-14 |
| `compiler/tests/move_authority_impl_test.rs` | Plan-view lookups, ALLOWLIST wiring, initializer InitMove keys, source-scan absence of classifier predicates | ST-13, ST-15 |
| `compiler/tests/evaluation_order_and_temporaries_spec_test.rs` | Existing order oracle extended with ANF cases | ST-01–ST-04 |
| `compiler/tests/eval_emission_integrity_spec_test.rs` | Strict C / emission behavior spec oracle (preserved expectations) | ST-01, ST-02, ST-06 |
| `compiler/tests/eval_emission_integrity_impl_test.rs` | Existing implementation C pins (rewrite pins with reasons in the changing phase) | ST-01, ST-02, ST-06 |
| `compiler/tests/ir_verifier_spec_test.rs`, `ir_verifier_impl_test.rs` | `nested effect` and `invalid move` seeds, forcing, invariant registry/positions | ST-07, ST-13 |
| `compiler/tests/determinism_spec_test.rs` | ANF-heavy generic determinism per profile | ST-10 |
| `compiler/tests/backend_boundary_spec_test.rs`, `drop_boundary_spec_test.rs` | Facade/authority checks, exact ALLOWLIST rows/counts | ST-15 |
| `compiler/tests/initializer_actions_spec_test.rs`, `module_initializer_integrity_spec_test.rs`, `module_initializer_integrity_impl_test.rs` | Initializer ownership/effects/checks/moves; #110 fixed | ST-08, ST-14, ST-16 |
| `compiler/tests/template_direct_formatting_{spec,impl}_test.rs`, `template_placeholder_*_{spec,impl}_test.rs`, `runtime_value_integrity_{spec,impl}_test.rs`, `candidate_diagnostics_spec_test.rs` | Template/converter/panic/assert/volatile behavior and existing implementation pins | ST-08, ST-09 |
| `compiler/tests/cleanup_shapes_runtime_spec_test.rs`, `callable_release_integrity_spec_test.rs`, `approved_corrections_spec_test.rs` | Ownership/move/runtime controls (extend as needed; #331 known-deviation marker untouched) | ST-11, ST-12, ST-14, ST-16 |
| `compiler/tests/evaluation_order_and_temporaries_impl_test.rs`, `codegen_internals_impl_test.rs`, `store_emission_integrity_impl_test.rs`, other `*_impl_test.rs` pins | Implementation C-pin inventory; rewrite only in the phase that changes C with reasons | ST-06, ST-08, ST-09, ST-15 |
| `tools/perf/bench.py`, `tools/emission/emission_diff.py`, `tools/fuzz/fuzz.py` | Size guard, emission diff, fuzz matrix | ST-16, ST-17 |

## Test Data and Fixtures

- Existing `spec/tests/{run,staged,corpus,compile-fail}`, `examples/`, `benchmarks/`, and
  `tools/fuzz/seeds` are the preservation corpus; no golden or spec expectation is edited.
- New runtime fixtures use only standard library/FFI stubs already supported by the test harness;
  no emulator/media fixture changes (AR-10).
- No new mocks; use the existing counted-handle/print probe pattern for drop/leak assertions and
  the existing `Expect::Fault` per-profile helpers.

## Verification Checklist

- [ ] All ST cases defined with concrete input/output pairs and per-profile fault/determinism rules
- [ ] Every ST case traces to RD-03, spec 04/17, requirements AR or #337, or a snapshot issue
- [ ] Specification tests written before the corresponding implementation and red result recorded
- [ ] All specification tests pass after implementation (green); no spec-test expectation changed
- [ ] Implementation tests written for internals/edge cases in `*_impl_test.rs`; pin inventory and reasons recorded
- [ ] Phase-2 verifier invariant gated; Phase-3 emission deltas categorized; Phase-4/5 emission-diff against Phase-3 baseline
- [ ] `make bench-base COMMIT=<plan baseline>`, `make bench`, `make bench-compare` run with matched toolchain/flags
- [ ] `make verify`, `make asan`, `make ubsan`, `make bench-compare`, `make fuzz-smoke` green at close
- [ ] #110 fixed under the 2026-12-18 owner ruling; #331 known-deviation marker untouched; other spec tests preserved
- [ ] No new warnings/dead code; `#336` split modules remain coherent; ALLOWLIST/order counts exact
