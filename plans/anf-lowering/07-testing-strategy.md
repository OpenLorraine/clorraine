# Testing Strategy: A-normal-form lowering and move authority (G3)

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)
> **References**: RD-03 Acceptance Criteria, requirements AR-05/16/17/18, plan AR-02..AR-13

## Testing Overview

### Coverage goals

| Code type | Target |
|---|---|
| IR verifier, plan facts and lowering (front end) | every new invariant/state has an ST and a negative seed/mutation |
| Emitted C behavior | every order/guard/lowering issue in the snapshot has a runtime ST case on host strict C99 and m68k where feasible, plus ASan/UBSan controls |
| API/facade | exact `ALLOWLIST` and no-backend-classifier source checks |
| Output preservation | corpus/run/staged goldens, differential, fuzzer smoke, FS-UAE gate lines compared to baseline |

Test names state behavior. No test map or substitute task command exists: phases gate with
`make gate BASE=<phase baseline>` and `make emission-diff BASE=<plan baseline>`; final acceptance is
`make verify`, `make asan`, `make ubsan`, `make bench-compare`, `make fuzz-smoke`.

## Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

Expectations come from RD-03, `spec/04` §3/§4, `spec/17` §2/§10/§11 (AR-04 ruling), requirements
AR-05/18 and issue #337. Do not change an expectation to match implementation.

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-01 | `let r: S = S { a: next(), b: [mk(1), mk(2)], c: next() };` with side-effecting calls; #128/#331 shapes | Calls print in field/source order; constructed values correct; no fixed-array field call runs after a later field; strict C builds | RD-03 Must/AC2; #128, #331; AR-02 |
| ST-02 | `useS(*(pickP(p)), next())` (#132); `x[i()] += g()` (spec 04 §4); `fs[i()](a())` | Pointer/index/side-effect order matches source left-to-right; compound target/index evaluated once before `g()`; same result on host and hosted-amiga | RD-03 AC2; #132; spec/04 §3/§4; AR-04/05 |
| ST-03 | `names[j];` with `j == names.len()` (#133), and a discarded index in a statement | Program faults with E11211 (`index out of range`) at the discarded index before any later output; untaken value is not optimized away | RD-03 AC2; #133; AR-05 |
| ST-04 | `false && xs[9]` and `true || div(1,0)`, each with a taken control; `c ? xs[9] : 0` with `c=false`; taken `xs[9]`, `1/0`, `MIN/-1`, `i8(1e30)`; a `defer` before the guarded operation | Untaken paths do not fault; taken paths abort with E11211/E11210/E11212 (first stderr line starts `error E112xx: `); no cleanup ladder/defer runs | spec/17 §10; AR-05; requirements AR-18 |
| ST-05 | Safe constants: `xs[2]` on `i32[4]`, `1 / 2`, `let n: i32 = 4; xs[n]`; an out-of-range constant index | In-range constant index emits no check and reads correctly; out-of-range constant still faults E11211; non-zero constant divisor needs no zero check; signed -1 check remains where applicable | spec/17 §10; AR-05 |
| ST-06 | Emit a program with a bounds/division/float fault; inspect C with a line directive | C has a standalone `if (<pure condition>) cl_trap("E112xx", "<message>");` at the guarded source line; no guard expression is embedded in a value; `#line N` repeats for sequenced statements/checks of one source statement and never maps them to another line | AR-04/AR-05; spec/17 §11 |
| ST-07 | Inject a `Call` into a binary operand, conditional arm, `Check.condition`, a template/closure/intrinsic value and an update node into a clean ANF graph; also a clean ANF graph | Each malformed graph reports `internal compiler error: IR verifier: nested effect in <function> at <position>` in debug/test builds (exit 101, no C); clean graph passes | RD-03 Must/AC1; AR-04 |
| ST-08 | Template `$"a{next()}b{borrow xs[0]}c"`; template through raw deref (#289) with `String` ownership; `assert(cond(), msg())` and `panic` path | Placeholders evaluate left-to-right once; result text is `a1b2c`; no leak/UAF under ASan; template source ownership released once; assert evaluates condition then message; panic aborts without cleanup ladder | RD-03 Must; #289; AR-07 |
| ST-09 | Capturing closure `let f = [x] (a: i32) => a + x; f(next())`; capture-less lambda passed as value; `len`, `sizeof`, `offsetof`, `embed`, volatile read/write intrinsic forms | Output and diagnostics equal baseline; captures evaluated in source order; closure call reaches lifted function; intrinsics produce the same values/diagnostics without backend intrinsic lowering | RD-03 Must; AR-07 |
| ST-10 | ANF-heavy generic program with nested calls, conditionals, templates and closures, instantiated at `i32`, `String` and `str`; compile twice across profiles | Byte-identical C between runs; stable temp numbering and block order; generic instances differ only by concrete decisions | RD-03 Must `determinism`; AR-04/AR-09 |
| ST-11 | Generic loop/conditional shapes: `while (k < 2 && view<T>(run ? xs[k] : b, k++) >= 0)` at `T=String`; `let d = cond ? [mk()] : [mk2()]`; #306/#326/#327/#329/#334 programs | No double free/UAF/leak under ASan; emitted C builds strictly; generic `T` fixed-array discard uses the concrete instance form; values/order match spec | #306, #323, #326, #327, #329, #334; #337; AR-06 |
| ST-12 | #129 global raw-pointer reassign, #325 raw pointer taken before statement, raw alias store `p.f = (*q).f`; a `take` in conditional arm | Plan records source/alias capture; runtime saves/compares/empties exactly once; value and output match spec; ASan clean; no lost release of consumed range | #129, #325, #337; AR-06 |
| ST-13 | Plan-fact removal seeds: delete `MovePlan.source`, `MovePlan.empties`, `AliasCapture`, `MoveStrategy`, `DiscardForm`, each initializer `InitMove` in a clean plan | Each seed reports `IR verifier: invalid move in <function> at <site>`; unchanged plan verifies clean | #337 acceptance 3; AR-06 |
| ST-14 | Snapshot issue programs: #108, #110, #115, #117, #130, #134, #136, #139, #157, #202, #328, #306 (remaining shapes) | Each program exits cleanly with expected output and no leak/double release under strict C99 host + ASan/UBSan and m68k/vamos where the suite supports it; #130/#134 order matches spec | AR-08; RD-03 Must |
| ST-15 | Source scan of `compiler/cbackend/src` and facade `ALLOWLIST`; run boundary suites | No backend guard/template/closure/intrinsic/move-classification function remains; no `order`-tagged facade rows remain; `backend_boundary_spec_test` passes with updated exact counts; `drop_boundary_spec_test` and ST-11 authority checks stay green | RD-03 AC6; #337; AR-13 |
| ST-16 | Cross-profile output comparison over spec corpus, run/staged cases, examples, fuzzer seeds, benchmarks and FS-UAE gate lines | Goldens and outputs are unchanged from the G3 baseline; only #128, #132 and #133 test expectations differ as listed; `make differential` matches host vs hosted-amiga | RD-03 Must/AC3; AR-02 |
| ST-17 | `make bench-compare` against the G3 baseline; AR-23 spike table | m68k GCC `.text`, vbcc `.text` and vamos instructions stay within 1% per benchmark and total; the recorded spike (+0.08% GCC `.text`, +0.22% vbcc `.text`) remains the pre-plan reference | RD-03 AC4; AR-09; AR-23 |
| ST-18 | Release/close checks: G3 issue list disposition, #337/#46/#147 state, docs/limitations, Windows cross build, `make dist-check` | Every snapshot issue has a test or a recorded re-batch reason; #337 and #46 close only after all acceptance criteria; #147 stays open for G4; limitations/CHANGELOG/roadmap/release index are reconciled; Windows cross build and dist-check pass | RD-03 AC5/8; AR-08/AR-13; requirements AR-15 |

### Additional controls

- **ST-01/ST-02**: keep existing `evaluation_order_and_temporaries_spec_test.rs` and
  `eval_emission_integrity_spec_test.rs` pins green; add controls that verify a pure conditional
  still uses no extra blocks and a pure operator produces the same C.
- **ST-04/ST-05**: include loop conditions (structured and multi-block `for`), guarded operands with
  materialized values, and a check after a defer to prove no cleanup-ladder run.
- **ST-07/ST-13**: run verifier removal seeds in debug and release-forced-driver tests; assert the
  fixed panic text and exit 101 via the driver test.
- **ST-11/ST-12**: run under both ordinary and forced drop-helper modes (`make drop-helpers`,
  `CLORRAINE_FORCE_DROP_HELPERS=1`) and ASan/UBSan; output must match baseline except approved
  order fixes.

## Test Files and Slices

| File | Role | Cases |
|---|---|---|
| `compiler/tests/anf_lowering_spec_test.rs` | New runtime/spec oracle for sequencing, checks, lowering, order/lowering issues and #line | ST-01–ST-06, ST-08–ST-10, ST-14 |
| `compiler/tests/anf_lowering_impl_test.rs` | Plan/IR/emitter shape checks, driver verifier forcing, temp numbering | ST-06, ST-07, ST-10 |
| `compiler/tests/move_authority_spec_test.rs` | Plan facts + runtime/emission behavior for #337 and move issues | ST-11–ST-14 |
| `compiler/tests/move_authority_impl_test.rs` | Plan-view lookups, ALLOWLIST wiring, source-scan absence of classifiers | ST-13, ST-15 |
| `compiler/tests/evaluation_order_and_temporaries_spec_test.rs` | Existing order oracle extended with ANF cases | ST-01–ST-04 |
| `compiler/tests/eval_emission_integrity_spec_test.rs` | Strict C / emission integrity pins (rewrite impl pins with reasons) | ST-01, ST-02, ST-06 |
| `compiler/tests/ir_verifier_spec_test.rs`, `ir_verifier_impl_test.rs` | `nested effect` and `invalid move` seeds, forcing | ST-07, ST-13 |
| `compiler/tests/determinism_spec_test.rs` | ANF-heavy generic determinism | ST-10 |
| `compiler/tests/backend_boundary_spec_test.rs`, `drop_boundary_spec_test.rs` | Facade/authority checks | ST-15 |
| `compiler/tests/cleanup_shapes_runtime_spec_test.rs`, `callable_release_integrity_spec_test.rs`, `approved_corrections_spec_test.rs` | Ownership/move/runtime controls (extend as needed) | ST-11, ST-12, ST-14 |
| `tools/perf/bench.py`, `tools/emission/emission_diff.py`, `tools/fuzz/fuzz.py` | Size guard, emission diff, fuzz matrix | ST-16, ST-17 |

## Test Data and Fixtures

- Existing `spec/tests/{run,staged,corpus,compile-fail}`, `examples/`, `benchmarks/`, and
  `tools/fuzz/seeds` are the preservation corpus; no golden is edited.
- New runtime fixtures use only standard library/FFI stubs already supported by the test harness;
  no emulator/media fixture changes (AR-10).
- No new mocks; use the existing counted-handle/print probe pattern for drop/leak assertions.

## Verification Checklist

- [ ] All ST cases defined with concrete input/output pairs
- [ ] Every ST case traces to RD-03, spec 04/17, requirements AR or #337
- [ ] Specification tests written before the corresponding implementation and red result recorded
- [ ] All specification tests pass after implementation (green)
- [ ] Implementation tests written for internals/edge cases in `*_impl_test.rs`
- [ ] `make gate BASE=<phase baseline>` green for every phase
- [ ] `make emission-diff BASE=<plan baseline>` identical except approved corrections
- [ ] `make verify`, `make asan`, `make ubsan`, `make bench-compare`, `make fuzz-smoke` green at close
- [ ] Spec-test C fragments preserved; any unexpected change stops for owner ruling
- [ ] No new warnings/dead code; `#336` split modules remain coherent
