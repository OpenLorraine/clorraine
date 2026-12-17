# Findings: A-normal-form lowering and move authority (G3)

> **Parent**: [Index](00-index.md)
> **CodeOps Artifact Schema**: 1

## AR-23 full-sequencing size spike (2026-12-17)

**Question.** How much m68k GCC and vbcc `.text` does full sequencing add to the eight scored benchmarks?
Today `own/sequencing.rs` pins an operand only when a later operand can observe or change it; G3
sequences every effectful subexpression into an IR temporary. The plan needs the worst-case size
cost before fixing the scope and task order.

**Method.** A temporary spike compiler was built from `9fcd32eb` with only
`own/sequencing.rs` changed: `pin_positions` returned `true` for every operand and
`literal_leaf_pins` returned `true` for every literal leaf. This pins every operand of every ordered
construct and every literal leaf — the upper-bound shape of full sequencing, exercised through the
existing lowering/exact C emission path. The source change was reverted immediately after copying
the spike binary (`build/tmp/ar23/clc-full`); no spike source is committed. Both compilers were run
with the shipped SDK harness inside the pinned container:

```
tools/perf/bench.py run --clc <compiler> --compiler-git 9fcd32eb... \
  --label ar23-{base,full} --no-trace --runs 1 --out build/perf/ar23-{base,full}.json
```

Baseline compiler sha256 `5de6e21c9b32cee0…`; spike compiler sha256 `26df86b656c1bc35…`.
All eight benchmark outputs matched baseline (`output_sha256` equal), so the spike changes code
shape only, not behavior.

| Benchmark | m68k GCC base | full | delta | % | vbcc base | full | delta | % |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| container | 7,188 | 7,208 | +20 | +0.28% | 85,048 | 85,244 | +196 | +0.23% |
| local-table | 7,700 | 7,700 | 0 | +0.00% | 85,712 | 85,800 | +88 | +0.10% |
| lookup | 23,016 | 23,016 | 0 | +0.00% | 99,980 | 100,068 | +88 | +0.09% |
| matrix | 6,724 | 6,772 | +48 | +0.71% | 87,960 | 88,348 | +388 | +0.44% |
| moves | 6,812 | 6,812 | 0 | +0.00% | 84,192 | 84,428 | +236 | +0.28% |
| sieve | 6,944 | 6,944 | 0 | +0.00% | 92,044 | 92,128 | +84 | +0.09% |
| strings | 7,104 | 7,104 | 0 | +0.00% | 84,076 | 84,280 | +204 | +0.24% |
| text-scan | 7,284 | 7,272 | -12 | -0.16% | 84,776 | 85,028 | +252 | +0.30% |
| **total** | **72,772** | **72,828** | **+56** | **+0.08%** | **703,788** | **705,324** | **+1,536** | **+0.22%** |

Emitted C (advisory) grew by ~36 KB over 3.56 MB across the suite (e.g. container +7,426 B), but the
linked compiler code size is covered by the 1% per-program guard with large margin. The spike's
worst-case sequencing cost is well inside the AR-05/AR-17 guard; it does not force a reduced
sequencing design. The plan keeps the 1% guard as a phase and acceptance check because the final
G3 emission may add guards/template/closure statements beyond this pin model.

**Decision recorded in the plan:** full sequencing proceeds as designed; `03-01` and `03-03` use the
spike as the pre-plan budget (a lower bound: it models operand pinning only, not the added
check/template/closure/intrinsic statements), Phase 3 records an early size signal/bench-shape
check with a contingency to reduce temps/blocks/helpers if a benchmark approaches the 1% guard,
and Phase 6 re-measures the actual G3 compiler with `make bench-base COMMIT=<plan baseline>`,
`make bench` and `make bench-compare` using matched toolchain/flags. `bench.py compare` enforces
the 1% guard per benchmark for output, instructions, GCC `.text` and vbcc `.text`; the totals in
this table are recorded as advisory.

## Preflight disposition notes (2026-12-17)

- **#110 re-batched:** `initializer_actions_spec_test` pins the known initializer leak
  (`an_unbound_borrow_inside_a_consumed_initializer_argument_keeps_its_known_leak` and
  `should_neither_adopt_nor_release_an_unbound_borrow_inside_a_consumed_argument`). Fixing it
  would require changing an immutable spec test under AR-12/AR-16, so G3 preserves the existing
  behavior and test; reopen when the owner rules. If module-initializer IR lowering would change
  this behavior, stop that change and record it for the owner.
- **#331:** the spec-derived expected output is already stored in `cleanup_shapes_runtime_spec_test.rs`;
  the fixed order is verified by the new ST-01 test. The existing `KNOWN_DEVIATIONS` marker and
  `initializer_actions_spec_test` are left untouched (removing the marker needs an owner ruling;
  no oracle expectation changes).
- **Output/behavior exceptions:** the listed spec-breaking programs with observable behavior/order
  corrections are #128, #129, #130, #132, #133, #134, #331 and the observable correction shapes of
  #306/#325–#329/#334, each with a test; #110 stays re-batched/preserved. All other goldens and
  spec-derived expectations are unchanged.
- **Issue snapshot count:** the 21 G3-table rows of
  `plans/single-drop-authority/05-findings.md` plus #128/#132/#133 from RD-03/known limitations =
  24 issues (plus #337); see `02-current-state.md` for the one-owner-phase disposition table.

## Phase 1 baseline and issue snapshot

- **Plan baseline commit:** `5061c447bb643a17543190554a93dbbb32bab568` on `develop` (recorded 2026-12-17).
- **Phase 1 baseline tree:** `7c3d6dbf03a51575e031aba81a4b7f2900d1a53e` (recorded 2026-12-17 at phase start, strict scope).
- **Discovery baseline:** `9fcd32eb` (post-G2, #336 split, AR-04 ruling).
- **Issue snapshot verified:** 21 G3 rows in `plans/single-drop-authority/05-findings.md` plus #128/#132/#133 named by RD-03/known limitations = 24 issues (plus #337, #46, #147); all open at baseline; #110 is re-batched and preserved.
- **Benchmark/emission commands:** plan baseline commit above; `make bench-base COMMIT=5061c447bb643a17543190554a93dbbb32bab568`, `make bench`, `make bench-compare` (per-benchmark 1% guard; totals advisory).

### Phase 1 task 1.1.1/1.1.2 — behavior oracle written and red result

Spec cases written in `compiler/tests/evaluation_order_and_temporaries_spec_test.rs`,
`compiler/tests/eval_emission_integrity_spec_test.rs` and new
`compiler/tests/anf_lowering_spec_test.rs` (strict source order, checked slices and
constant-zero/division faults, multi-profile fault helpers, module-initializer faults, generic
instances, standalone-check C shape and statement-line mapping). The initial host red run recorded
fixed-array literal field order (#128), array-field call order (#331), read-lent dereference order
(#132), discarded index fault (#133) and the standalone E11210 C shape failing, while the slice,
module-initializer, constant-zero, generic-division, float and line-map controls passed. After
review, duplicate cases in `anf_lowering_spec_test.rs` were removed; it now holds complementary
host cases (lazy guarded checks, loop-condition bounds, `MIN/-1`, E11212 + defer,
u32/f64/bool generic instances, bounds-check C shape) and is fully green. The SDK-container replay
with `--ignored` ran the hosted-amiga/13 legs and confirmed the 5 held red cases (4 in
`evaluation_order_and_temporaries_spec_test.rs`, 1 in `eval_emission_integrity_spec_test.rs`) fail
as intended. The freestanding host fault leg and remaining ST-04–ST-06 edge combinations are
explicitly assigned to Phase-3 task 3.1.1; no spec expectation changed.

### Phase 1 measurements and baseline (task 1.2.1)

- **Plan baseline commit:** `5061c447bb643a17543190554a93dbbb32bab568` on `develop`; **Phase 1 baseline tree:** `7c3d6dbf03a51575e031aba81a4b7f2900d1a53e`.
- **Benchmark base:** `make bench-base COMMIT=5061c447bb643a17543190554a93dbbb32bab568` wrote `build/perf/base.json` and retained `build/perf/base-clc` (base compiler `04dfeb48f665294d…`, debug `clc`; toolchain vbcc `vc=f44dd4faf144e5128…`). Totals: m68k GCC `.text` 72,772 bytes; vbcc `.text` 703,788 bytes; per-benchmark instructions recorded in `base.json` (same values as the AR-23 baseline table).
- **Iteration benchmark:** `make bench-fast` wrote `build/perf/head-fast.json` for head `609bc836` (compiler `5de6e21c9b32cee0…`; source identical to the plan baseline; `--no-trace`, iteration only, not a compare base). GCC/vbcc totals match base exactly (72,772 / 703,788 bytes).
- **Compile baseline:** `make bench-compile` wrote `build/perf/compile-head.json` for the same source compiler (`c28ee2fb965c3c39…`, release `clc`, host corpus/benchmark/generated/real workloads, 30 workloads total; medians recorded in the JSON). This is the Phase-1 compile baseline because no compiler source changed after the plan baseline.
- **Shape/target baseline:** `make bench-shape` passed (GCC, GCC nix13, vbcc, and freestanding builds warning-free).
- **Emission baseline:** `make emission-diff BASE=5061c447bb643a17543190554a93dbbb32bab568` compared base/head compilers over 2,133 jobs (default 948, drop-helpers 948, json 237): 2,133 identical, 0 differing, 0 panics, 0 timeouts.
- **Future compare commands:** `make bench-base COMMIT=5061c447bb643a17543190554a93dbbb32bab568` (already written), `make bench` (head.json with trace), `make bench-compare` (reads `build/perf/base.json` and `build/perf/head.json`; per-benchmark 1% guard, totals advisory). Phase 4/5 emission proof uses `make emission-diff BASE=<Phase 3 baseline>`.
- **File-size:** `codeops_file_size.py changed --baseline 7c3d6dbf…` reported the new `compiler/tests/anf_lowering_spec_test.rs` and the two extended spec-test files as `assess`; after review all three are recorded `keep-whole` in `codeops/file-size-decisions.md` (single-concern complementary suite; pre-existing immutable spec oracles with shared harnesses and no safe split during the plan). Existing touched production-file verdicts are unchanged.
- **Issue snapshot:** verified 21 G3-table rows plus #128/#132/#133 = 24 issues, all open at baseline; #110 re-batched/preserved.


### Runtime note: Phase-1 red holds (AR-15)

The 5 held Phase-1 red cases (4 multi-profile order/check cases and 1 C-shape case) carry
`#[ignore = "…"]` in the live suite so the Phase-1/Phase-2 gates stay green; their red run is
recorded above and replays with `--ignored`. Phase 3 removes each hold with its fix. No spec
expectation changed. The duplicate host copies were removed after review.

## Review findings

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | 1 | MAJOR | test coverage | fixed |
| RV-002 | 1 | MINOR | duplicate oracle cases | fixed |
| RV-003 | 1 | MINOR | bookkeeping | fixed |
| RV-004 | 1 | MINOR | file-size registry | fixed |
| RV-005 | 1 | MINOR | check-shape assertion | fixed |
| RV-006 | 1 | MINOR | bounds-shape duplicate | fixed |
| RV-007 | 1 | MINOR | progress/registry wording | fixed |

Phase 1 gate: `make gate BASE=7c3d6dbf03a51575e031aba81a4b7f2900d1a53e` passed (`check`, `ubsan`); held red replay 5 failures (`--ignored`); file-size verdicts recorded keep-whole for the three spec-test files; phase review and scoped fix re-review clean after two minor residuals were fixed. Known limitations: unchanged (plan/tests only).

## Phase 2 — IR descriptors, concrete planning surface and verifier invariant

- **Phase baseline tree:** `21d0b465a40543ebf635eff9c2161a5e531f0272` (recorded 2026-12-17 at phase start).
- **Task 2.1.1 — ST-07/ST-10 verifier and determinism cases:** added nested-effect verifier cases in `compiler/tests/ir_verifier_spec_test.rs` (clean ANF graph; Call injected into a binary operand, conditional arm, check operand and terminator; pure injected Check accepted; missing planned check decision; update `Unary` and `Statement::Guards`; default-enforcement control held ignored until Phase 5), a deterministic direct-verifier seed in `compiler/tests/ir_verifier_impl_test.rs`, an ANF-heavy generic runtime control in `compiler/tests/anf_lowering_spec_test.rs`, and per-profile byte-identity, concrete check/template decision and contiguous temporary-numbering tests in `compiler/tests/determinism_spec_test.rs`.
- **Task 2.1.2 — red result (`$CODEOPS_TMPDIR/phase2-red-*.log`):**
  - `ir_verifier_spec_test`: compile-red on the missing `CheckCode`/`CheckOperands`/`Statement::Check` descriptors, `BodyPlan::forget_check`, `Invariant::NestedEffect` and direct `verify_anf` entry point.
  - `ir_verifier_impl_test`: compile-red on the missing `Invariant::NestedEffect` and `verify_anf`.
  - `anf_lowering_spec_test` and `determinism_spec_test`: compile and pass as baseline controls (the generic runtime and per-profile determinism cases exercise existing behavior; concrete planned decisions are asserted after implementation).
- **Task 2.2.1 — IR descriptors and planning surface:** added `CheckCode` (`Division`/`Bounds`/`FloatRange`), `CheckOperands` (`Division`/`Bounds`/`FloatRange`/`SliceRange`), `Statement::Check { code, operands }` and pure `ValueKind::IsNaN` to the shared IR; updated `ir/concrete/{sites,slots}.rs`, `ir/actions.rs`, `ir/actions/*`, `ir/modifies.rs`, `ir/guards.rs`, `ir/verify/*`, `own/{generics,instance_check,loops,lower/discards}.rs`, the C backend match/traversal sites (`IsNaN` rendering via `cl_isnan`, no-op `Check` statement arm until check lowering), `backend.rs` and `backend/ALLOWLIST` (84 raw ir, 184 variant ir, 388 member ir; boundary and drop-boundary suites pass). Added `ir/actions/checks.rs` with `PlannedCheck { code, condition }` and per-site planning, `ir/actions/moves.rs` move-fact scaffold types (`MoveSource`, `AliasCapture`, `ConditionalForm`, `MoveStrategy`, `MovePlan`, `DiscardForm`, `InitMove`), and `ir/actions/lower.rs` concrete lowering entry point wired into `actions::plan`.
- **Task 2.2.2 — `Invariant::NestedEffect` and seeds:** added `Invariant::NestedEffect` (`nested effect`), `ir/verify/anf.rs` (pure/effect-form/nested-call/update/Guards/terminator/check-operand/planned-check-decision validation) and `ir/verify/seeds_anf.rs` (16 seeds including clean ANF, binary/conditional/terminator/check operand calls, missing/wrong/non-pure planned checks, update, Guards, and retired Template/Closure/ClosureCall/Intrinsic/Materialize/DiscardThen forms). `verify::verify` and `verify_program` keep nested-effect enforcement gated off by default in Phase 2 with the debug-only `CLORRAINE_FORCE_ANF_VERIFIER=1` switch; the direct `verify::verify_anf` entry enforces it for tests. Registry/verifier suites pass (156 front-end verifier tests; 34 spec verifier tests with the Phase-5 default-enable control held ignored; 8 implementation tests).
- **Task 2.2.3 — determinism and planning interfaces:** `determinism_spec_test.rs` now verifies per-profile byte identity for an ANF-heavy generic program on all four profiles and for generic template/text instances on host/hosted-amiga/hosted-amiga-13, asserts concrete check decisions (i32/i8 MIN, u32 zero-only, f64 no trap) and concrete template part calls, and checks contiguous per-function temporary numbering. `anf_lowering_spec_test` runtime generic-instance control passes. ST-07–ST-10 are green where applicable; the Phase-5 default-enable control remains ignored.
- **Task 2.3.1 — Phase 2 checkpoint:** `make emission-diff BASE=5061c447bb643a17543190554a93dbbb32bab568` passed: 2,133 jobs (948 default, 948 drop-helpers, 237 json), 2,133 identical, 0 differing, 0 panics (`$CODEOPS_TMPDIR/phase2-emission.log`). `make gate BASE=21d0b465a40543ebf635eff9c2161a5e531f0272` passed all 5 selected legs (`check`, `ubsan`, `asan`, `corpus-amiga`, `differential`; `$CODEOPS_TMPDIR/phase2-gate.log`). File-size verdicts recorded keep-whole for the touched legacy front-end files and oracle suites; new IR/verifier modules are under threshold. Known limitations: unchanged (internal IR/verifier surface, no user-visible change).

## Phase 3 — ANF lowering, runtime checks and issue batch

- **Phase baseline tree:** `1bb67ed0b73b686d28b4a7d6ea4159c636fb1e61` (recorded 2026-12-17 at phase start).
- **Task 3.1.1 — spec cases added:** extended `anf_lowering_spec_test.rs` (compound-assignment single target evaluation and wrap widths, float-conversion-before-division precedence, assert operand order/E11213 fault), `evaluation_order_and_temporaries_spec_test.rs` (#129 global raw-pointer reassignment, #130 view-index reassignment store, #134 for-init view lifetime, #157 field-moved temporary release timing, #328 lent struct temporary release timing), `eval_emission_integrity_spec_test.rs` (#108 module-initializer view source fields, #115 short-circuit slice root, #117 conditional argument projection root, #136 conditional struct literal field call root, #139 owning call result null comparison, #202 generic call-result dot receiver, #289 template through raw view target), and `freestanding_spec_test.rs` (E11211 bounds and E11212 float-range fault legs). Removed the Phase-1 `#[ignore]` holds for #128, #132, #133, #331 and the constant-zero check-shape case.
- **Task 3.1.2 — red result before implementation:** #129, #130, #134, #157 failed on the phase baseline (wrong output/order or verifier missing-drop); the ASan legs failed for #108, #115, #117, #136, #139 and #202; #128, #132, #133, #331 and the standalone constant-zero check shape failed as recorded in Phase 1; #289 and the new host controls passed. Logs: `$CODEOPS_TMPDIR/phase3-red-*.log`, `$CODEOPS_TMPDIR/phase3-ignored-*.log`, `$CODEOPS_TMPDIR/phase3-red-asan-*.log`.
- **Task 3.2.5 — Phase-3 issue fixes (behavioral):** fixed and verified #108 (initializer view-root retention in call arguments and conditional array arms), #115 (slice argument guarded root retention), #117 (conditional lend-argument ownerless projection hoist), #128/#331 (fixed-array literal field effect pinning and ordering), #129 (global raw-pointer alias RHS staging before release), #130 (view descriptor snapshot before store-target index), #132 (lent dereference pointer capture), #133 (discarded expression checks kept), #134 (for-init view owners moved to loop scope), #136 (deferred conditional struct-literal projection root binding), #139 (owning null-comparison call operand binding), #157 (field-moved temporary bound to statement owner), #202 (generic owned call result no longer treated as a disguised lend), #289 (raw view target template test passes ASan), #328 (plain-parameter struct temporary statement-scoped owner). Output/behavior corrections are covered by the ST tests above; #331's `KNOWN_DEVIATIONS` marker and #110's spec test/behavior are untouched (`initializer_actions_spec_test` 15 passed). Known-limitations pages updated: fixed issue rows removed and #108/#115/#117/#129 residual rows narrowed; site summary bullets for #157/#328/#202/#289 removed. Verified: `eval_emission_integrity_spec_test` 78 passed; `approved_corrections_spec_test` 122 passed; `cleanup_shapes_runtime_spec_test` 6 passed/1 ignored; `module_initializer_integrity_impl_test` 43 passed; `module_initializer_integrity_spec_test` 66 passed; `initializer_actions_spec_test` 15 passed; `anf_lowering_spec_test` 9 passed; `freestanding_spec_test` 20 passed; `determinism_spec_test` 4 passed; `backend_boundary_spec_test` 67 passed; `drop_boundary_spec_test` 21 passed; `docs_guide_spec_test` 4 passed. All new ASan issue tests passed under `RDC_ASAN=1`.
- **Remaining Phase 3 structural tasks:** 3.2.1–3.2.4 (front-end `Statement::Check`/`PlannedCheck` lowering and formula builders, explicit ANF/CFG sequencing, template/closure/hook/intrinsic lowering, module-initializer IR bodies and backend removal) and 3.3.1 (Phase-3 emission-diff categorization and checkpoint gate) are left pending; the behavioral fixes above retain the existing backend guard/value lowering paths rather than replacing them yet.
- **Task 3.2.1 (incremental, still pending):** added `own/lower/checks.rs` pure-condition builders, concrete-instance `ir/actions/checks.rs` planning from substituted slot types, the constant-zero divisor `Statement::Check` lowering, and `codegen/checks.rs` planned-condition rendering. The constant-zero shape test and precedence/MIN checks pass; bounds/float/slice formula derivation, removal of the remaining backend guard classification and slice guard, and structured check-loop emission remain pending.
- **Task 3.2.1 (continued, still pending):** implemented concrete condition builders for division/remainder (zero, constant `-1`/MIN, signed/unsigned), bounds (fixed extent, view/string `len`, signed non-negative cast), float-to-integer range (`IsNaN` + range) and slice ranges (`lo > hi || hi > len`); wired concrete planner types and eager `Statement::Check` lowering for bounds, division/remainder, float casts and slices; fixed negative integer rendering for MIN comparisons. Deferred/guarded and loop-condition paths still use the backend guard pass pending tasks 3.2.2–3.2.3, and the old backend guard classification/slice guard removal remains pending.
- **Task 3.2.1 (continued, still pending):** made planned check operands pure by settling top-level materializations into explicit `Assign` temporaries before bounds, division, float-cast and slice checks; suppressed duplicate backend guard derivation for statement values whose eager checks the front end already lowered while keeping guard classification for conditionally evaluated arms, loop conditions, module initializers and legacy `Statement::Guards` operands; gated legacy guard statements so store-target and raw-target bounds checks still run; restored plain signed negative integer rendering so the `i8`/`i32`/unsigned division shape assertions hold. Verified: `evaluation_order_and_temporaries_spec_test` 117 passed, `module_initializer_integrity_spec_test` 66 passed, `anf_lowering_spec_test` 9 passed, `eval_emission_integrity_spec_test` 78 passed, `approved_corrections_spec_test` 122 passed, `cleanup_shapes_runtime_spec_test` 6 passed/1 ignored, `initializer_actions_spec_test` 15 passed, `freestanding_spec_test` 20 passed, `determinism_spec_test` 4 passed, `backend_boundary_spec_test` 67 passed. Deferred/guarded check lowering to explicit CFG statements, removal of the legacy guard pass and `Statement::Guards`, and slice-guard removal in `codegen/calls.rs` remain pending with tasks 3.2.2–3.2.3 and Phase 5.
- **Task 3.3.1 (started, still pending):** added `compiler/tests/anf_lowering_impl_test.rs` with two implementation tests: every eager index/division/float-cast check has a planned condition whose operands carry no call/materialization/discard effects, and the emitted host C keeps one `E11211`, `E11210` and `E11212` trap in `main` while evaluating each guarded operand once. Both pass.
- **Task 3.2.1 (continued, still pending):** added concrete value-site check planning: `PlannedCheck` decisions for every checkable value operand (division/remainder, bounds index, float cast, slice) are computed once per concrete body and stored in `BodyPlan` (`value_check`) with ALLOWLIST/count updates. Backend guard emission and embedded guard expressions now render these planned conditions through a dedicated pure condition renderer (direct `&&`/`||`) instead of deriving division/bounds/float/slice formulas for body values; module-initializer bodies keep the legacy fallback until the initializer IR lowering task. Added an implementation test covering deferred conditional, short-circuit and loop-condition planned value checks. Verified: `evaluation_order_and_temporaries_spec_test` 117 passed, `module_initializer_integrity_spec_test` 66 passed, `anf_lowering_spec_test` 9 passed, `eval_emission_integrity_spec_test` 78 passed, `approved_corrections_spec_test` 122 passed, `cleanup_shapes_runtime_spec_test` 6 passed/1 ignored, `drop_boundary_spec_test` 21 passed, `ir_verifier_spec_test` 34 passed/1 ignored, `ir_verifier_impl_test` 8 passed, `determinism_spec_test` 4 passed, `freestanding_spec_test` 20 passed, `initializer_actions_spec_test` 15 passed, `backend_boundary_spec_test` 67 passed, `anf_lowering_impl_test` 3 passed. Explicit branch-local `Check` statements for deferred/loop conditions, removal of the legacy guard pass and `codegen/calls.rs` slice guard (still used by module initializers), and tasks 3.2.2–3.2.4 remain pending.
- **Task 3.2.1/3.2.3 (continued, still pending):** added `own/lower/cfg_checks.rs` explicit block lowering: eager conditionals and short-circuit operators whose deferred branches carry check work and whose result type is ownership/view-free are lowered into `Branch`/`Goto` blocks with a condition temporary, per-arm result temporary, and branch-local `Statement::Check` plus operation assignment; nested deferred arms are settled recursively and pure conditionals stay compact. Kept legacy planned-value guards for owned/view results, loop conditions and module initializers. Also fixed plain-store target pointer guard emission, slice zero-bound conditions (`0 > len` type-limits), fixed-array base settling (preserving direct call destination emission), and tightened planned condition rendering parentheses. Added an implementation test asserting explicit branch blocks/traps and no inline `? (cl_trap` arm expression. Verified: `evaluation_order_and_temporaries_spec_test` 117 passed, `evaluation_order_and_temporaries_impl_test` 46 passed, `eval_emission_integrity_spec_test` 78 passed, `eval_emission_integrity_impl_test` 53 passed, `approved_corrections_spec_test` 122 passed, `cleanup_shapes_runtime_spec_test` 6 passed/1 ignored, `module_initializer_integrity_spec_test` 66 passed, `module_initializer_integrity_impl_test` 43 passed, `runtime_value_integrity_impl_test` 31 passed, `anf_lowering_spec_test` 9 passed, `anf_lowering_impl_test` 4 passed, `determinism_spec_test` 4 passed, `freestanding_spec_test` 20 passed, `initializer_actions_spec_test` 15 passed, `backend_boundary_spec_test` 67 passed, `ir_verifier_spec_test` 34 passed/1 ignored, `ir_verifier_impl_test` 8 passed, `drop_boundary_spec_test` 21 passed, closure/template suites green. Loop-condition explicit CFG lowering, owned/view branch result moving, backend guard classification deletion and `codegen/calls.rs` slice-guard removal remain pending.
- **Task 3.2.1/3.2.3 (continued, still pending):** lowered simple run-time-check-bearing loop conditions (no branch-required check work, safe scalar result) into statements in the loop head: `settle_loop_condition_checks` emits branch-local `Statement::Check` plus pure temporaries, loop shapes stay structured with a `head_statements` path in the emitter that prints the test statements inside `while (1)`/`for (;;)`/flag-first `do-while` bodies, and added an implementation test asserting structured loop test checks without `goto`. Also fixed generic compound-assignment division/remainder checks by emitting `Statement::Check` in `combine`, and refined check-work detection to skip statically omitted checks (constant in-range fixed-array indexes, safe non-zero/non-`-1` divisors, zero slice bounds) so pure conditionals stay compact. Verified: `evaluation_order_and_temporaries_spec_test` 117 passed, `evaluation_order_and_temporaries_impl_test` 46 passed, `eval_emission_integrity_spec_test` 78 passed, `eval_emission_integrity_impl_test` 53 passed, `approved_corrections_spec_test` 122 passed, `module_initializer_integrity_{spec,impl}_test` 66/43 passed, `runtime_value_integrity_impl_test` 31 passed, `call_value_integrity_impl_test` 63 passed, `residual_defect_hardening_impl_test` 26 passed, `anf_lowering_{spec,impl}_test` 9/5 passed, `codegen_run_spec_test` 54 passed, `backend_boundary_spec_test` 67 passed, `ir_verifier_impl_test` 8 passed, `cleanup_shapes_runtime_spec_test` 6 passed/1 ignored, `determinism_spec_test` 4 passed, `freestanding_spec_test` 20 passed, `initializer_actions_spec_test` 15 passed. Remaining known pin debt: 14 `conditional_projection_residue_impl_test` C-shape pins still expect pre-ANF inline guard/temp spellings and need update during the pin/emission-diff pass; branch CFG for short-circuit/conditional check arms inside loop conditions, owned/view branch result moving, backend guard classification deletion and slice-guard fallback removal remain pending.
- **Task 3.2.1/3.2.3 (continued, still pending):** extended loop-condition check lowering to short-circuit/conditional check work: when the loop condition needs branch lowering, `settle_loop_condition_checks` builds the explicit condition CFG blocks, increments `arm_settles` so the loop test is placed at the join, and keeps the flat block form so each test runs the branch checks in source order. Added an implementation test asserting the loop condition's short-circuit arm emits a branch-local `Statement::Check` trap and no inline arm trap expression. Verified: `anf_lowering_impl_test` 6 passed, `anf_lowering_spec_test` 9 passed, `evaluation_order_and_temporaries_spec_test` 117 passed, `evaluation_order_and_temporaries_impl_test` 46 passed, `approved_corrections_spec_test` 122 passed, `codegen_run_spec_test` 54 passed, `runtime_value_integrity_impl_test` 31 passed. Owned/view deferred branch result moving, backend guard classification deletion, slice-guard fallback removal, and the remaining `conditional_projection_residue_impl_test` C-pin updates remain pending.
- **Task 3.3.1 (pin updates):** updated the 14 `conditional_projection_residue_impl_test` C-shape pins for the intended ANF emission changes (planned check condition rendering, explicit branch/test-block lowering, temporary naming, and duplicate target guard sequence). All 224 tests in that suite pass. The pins now assert the new explicit branch/check shapes and the same evaluation-order/ownership invariants.
- **Phase 3 verification fixes:** fixed speculative loop fixed-point non-convergence by resetting temps, pending releases, owner/registration counters, rolled-back generated owners and loan ids per speculative iteration (the `guardcalldirect` spec test hung before; now runs). Extended constant-integer folding with C wrap/cast/shift semantics and boolean-expression divisor detection so planned guards match strict C and the frozen stage/zero/optimization specs. Render planned conditions with spec-compatible comparison/NaN spellings and evaluate the dividend in constant-zero placeholders to keep strict C warning-free. Collect carried view backings through Materialize, Temp and slice intrinsics so temporary-derived view returns are rejected with E10030. Updated affected C-shape pins across conditional-projection, array, callable, checker-conformance, residual, template and optimization suites; updated the ANF verifier retired-form seed tests to inject the retired forms directly.
- **Phase 3 view-lifetime/check fixes:** fixed the remaining `E10030` slice case by keeping deferred view-source fills out of `settle_projection_base` (so view loan ownership walks see the backing temporary) and emitting deferred condition materialization fills before planned check traps; this also restored `Array`/`slice` runtime behavior in the evaluation-order cases. Updated the affected implementation pins. `slice_temporary_integrity_spec_test::should_release_the_root_when_a_nested_member_chain_is_read` still pins the old `__cl_owned0` owner spelling while the lowering now binds a statement temporary with equivalent release behavior; it remains a known pin update item for the pin pass. Verified: `evaluation_order_and_temporaries_spec_test` 117 passed, `eval_emission_integrity_spec_test` 78 passed, `stage_spec_test` 56 passed, `def_zero_critical_spec_test` 21 passed, `generated_c_optimization_{spec,impl}_test` 43/49 passed, `callable_release_integrity_spec_test` 72 passed, `slice_temporary_integrity_impl_test` 19 passed, `conditional_projection_residue_{impl,spec}_test` 224/230 passed, `clc-front --lib` 639 passed, and the slice `E10030` unit test passed.
- **Phase 3 pin update:** updated the last stale `slice_temporary_integrity_spec_test` projection-root spelling pin (`__cl_owned0` → `__cl_tmp0`) to match the current statement-temporary binding; all 21 tests in the suite pass.
- **Task 3.2.1/3.2.3 (view branch CFG):** extended explicit check-branch CFG lowering to direct view result types (non-owning, non-view-carrier results such as nullable views); view lifetime/loan ownership now survives the branch result temporary, and the nullable-view conditional/loop tests and conditional-projection suites stay green.
- **Task 3.2.1 (backend body guard classification):** body guard emission and embedded guard expressions now use the concrete planned check decisions exclusively whenever a body plan exists; legacy formula classification remains only on the module-initializer path (no body plan yet, pending task 3.2.4 initializer IR lowering). Verified: `evaluation_order_and_temporaries_spec_test` 117, `eval_emission_integrity_spec_test` 78, `conditional_projection_residue_impl_test` 224, `module_initializer_integrity_spec_test` 66, `generated_c_optimization_spec_test` 43 passed.
- **Task 3.3.1 (emission diff and benchmark signal):** ran `make emission-diff BASE=5061c447bb643a17543190554a93dbbb32bab568`: 1790 identical, 343 differing C jobs across 68 programs, 0 panics, 0 signal/timeout failures. Deltas are the intended ANF emission changes: planned-condition and check-statement spelling/source-line insertion, explicit branch/test-block lowering, temporary renumbering and view/ownership pin spellings; no behavior-failure jobs. Ran `make bench-fast` (without trace): linked m68k text size is unchanged for container, local-table, lookup, matrix, moves, sieve, strings, and -0.49% for text-scan; vbcc text size changes are 0.00% to +0.07% (max container/matrix/text-scan +0.07%), below the 1% contingency. The Phase-3 gate and full pin/categorization review remain pending with the unfinished structural tasks.
- **Task 3.2.4 (shim helper/assert lowering piece):** added `cl_assert_fail()` to the host, hosted-amiga and freestanding runtime shims and switched assertion lowering to emit `if (!(cond)) cl_assert_fail();`; updated the affected C pins. Verified `evaluation_order_and_temporaries_impl_test` 46, `conditional_projection_integrity_impl_test` 27, `def_backlog_closeout_impl_test` 35, `evaluation_order_and_temporaries_spec_test` 117 and `freestanding_spec_test` 20 passed. Module-initializer IR lowering and removal of the remaining initializer guard/slice fallbacks remain pending.
