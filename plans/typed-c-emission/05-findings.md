# Findings: Typed C emission and `clc-ir` (G4)

> **Parent**: [Index](00-index.md)
> **CodeOps Artifact Schema**: 1

Review rulings, red records, baselines and issue dispositions recorded during execution.

## Review findings

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-101 | 1 | MAJOR | ST-24, own/lower/sequence.rs | fixed (withdrawn, AR-46) |
| RV-102 | 1 | MINOR | ST-24 | fixed |
| RV-103 | 1 | MINOR | known-limitations #353 | fixed |
| RV-104 | 1 | MINOR | known-limitations #351 | fixed |
| RV-105 | 1 | MINOR | fixture markers | fixed |
| RV-106 | 1 | MINOR | fixture rejection status | fixed |
| RV-107 | 1 | MINOR | emission_diff.py empty inputs | fixed |
| RV-108 | 1 | MINOR | plan documents, roadmap | fixed |
| RV-121 | 1 (re-review) | MAJOR | AR-46, Box element type | fixed (withdrawn, AR-46) |
| RV-122 | 1 (re-review) | MINOR | AR-46, cstring update | fixed (withdrawn) |
| RV-123 | 1 (re-review) | MINOR | site known-limitations | fixed |
| RV-124 | 1 (re-review) | MINOR | plan scope lists | fixed (withdrawn) |
| RV-301 | 3 | MAJOR | ctree/ty.rs, sizeof of an array | fixed |
| RV-302 | 3 | MAJOR | types.rs, sizeof of row pointers (#356) | fixed (AR-47) |
| RV-303 | 3 | MINOR | ctree/stmt.rs, label depth | fixed |
| RV-304 | 3 | MINOR | ST-06 | fixed |
| RV-305 | 3 | MINOR | ctree, unused forms | fixed |
| RV-306 | 3 | MINOR | ctree documentation | fixed |
| RV-321 | 3 (re-review) | MAJOR | types.rs, pointers to arrays of such pointers | fixed |
| RV-322 | 3 (re-review) | MINOR | known-limitations #353, ST-37 | fixed |
| RV-323 | 3 (re-review) | MINOR | AR-44 | fixed |
| RV-201 | 2 | MAJOR | program/bodies.rs, entry stub calls an import aliased `main` | fixed |
| RV-202 | 2 | MINOR | ir/resolutions.rs, hook callee records nobody reads | fixed |
| RV-221 | 2 | MAJOR | same defect as RV-201 | fixed |
| RV-225 | 2 (re-review) | MINOR | known-limitations #361 too narrow | fixed |
| RV-226 | 2 (re-review) | MINOR | known-limitations #318, capture case | fixed |
| RV-401 | 4.0 | MAJOR | init_graph.rs, an `ffi` function by its full name beside a binding | fixed |
| RV-402 | 4.0 | MAJOR | sema and own, a private function hides a binding's field | fixed |
| RV-403 | 4.0 | MAJOR | init_graph.rs, #365 beside a binding of the module's name | fixed |
| RV-404 | 4.0 | MINOR | init_graph.rs, a module named by a written type | fixed |
| RV-405 | 4.0 | MINOR | ir/resolutions.rs, a mixed enum member finds another answer | fixed |
| RV-406 | 4.0 | MINOR | known limitations, `case` labels | fixed |
| RV-421 | 4.0 | CRITICAL | own/lower, a returned view behind two calls reads freed memory (regression of #359) | fixed |
| RV-422 | 4.0 | MAJOR | own/generics.rs, #360 in an initializer | fixed |
| RV-423 | 4.0 | MAJOR | init_graph.rs, a module named inside a lambda | fixed after the owner's ruling (AR-51) |
| RV-424 | 4.0 | MAJOR | own/lower/owners.rs, escapes through an alias or a full name | fixed |
| RV-441 | 4.0 (re-review) | MAJOR | own/lower/pins.rs, a view pinned before a later call | fixed |
| RV-442 | 4.0 (re-review) | MAJOR | five more shapes of an escaping view, older | struct results fixed; the rest in #370 |
| RV-443 | 4.0 (re-review) | MINOR | a struct result is judged as holding the view | documented |
| RV-444 | 4.0 (re-review) | MINOR | consts/mod.rs, a private constant folds | fixed |
| RV-445 | 4.0 (re-review) | MINOR | ir/verify/init_exprs.rs, a private function's mode | fixed |
| RV-446 | 4.0 (re-review) | MINOR | init_graph.rs, a measured type orders modules | fixed |
| RV-447 | 4.0 (re-review) | MINOR | own/call.rs, the mode of an unrelated function | #376 |
| GT-401 | 4.0 (phase 4 gate) | MAJOR | load/mod.rs, a private function behind a type's name was no longer reached | fixed; the older rule against MOD-4 is #378 |
| RV-451 | 4.0 (phase 4 review) | MAJOR | own/lower/owners.rs, a number read from a struct that holds a view is rejected (regression of RV-442) | fixed |
| RV-452 | 4.0 (phase 4 review) | MAJOR | init_graph.rs, the type of a cast no longer names its module (regression of RV-446) | fixed |
| RV-453 | 4.0 (phase 4 review) | MINOR | init_graph.rs, a measured type against the wording of chapter 10 | behavior of v1.5.0 kept; ruling asked in #379 |
| RV-454 | 4.0 (phase 4 review) | MINOR | name_scope_spec_test.rs, no case for a private constant as an index | added |
| RV-455 | 4 (phase 4 review) | MINOR | the converted-file test does not see `print::` in a converted file | fixed: the text entry points are listed by name |
| RV-456 | 4 (phase 4 review) | MINOR | comments that name a renderer | fixed |
| RV-457 | 4.0 (phase 4 review) | MAJOR | load/mod.rs, the first fix of GT-401 let a private function hide an enum member; never committed | fixed |
| RV-458 | 4.0 (phase 4 review) | MINOR | own/lower/owners.rs, a `static str` read from a struct that holds a view is rejected (regression of RV-442) | fixed |
| RV-459 | 4.0 (phase 4 review) | MINOR | own/lower/owners.rs, a `raw` result made from a view of a temporary is accepted again | as in v1.5.0; documented |
| RV-460 | older | MAJOR | nine more shapes of a view that outlives its temporary | #370, for the batch (AR-52); the documentation named four of them as rejected, corrected |
| RV-461 | older | MINOR | a module reached only through a value's type | added to #379 |

## Phase 1: baseline, red specifications and proof tools

### Red record (1.1.3)

`cargo test --test typed_c_emission_spec_test` at `304263dd` plus the new suite: 9 passed, 19 held. With `--ignored`: 0 passed, 19 failed (18 since ST-24 was withdrawn). Each held case fails for its own reason:

| Case | Failure today |
|---|---|
| ST-09, ST-10 (2), ST-12 | host GCC: `parameter names (without types) in function declaration` |
| ST-11 | host GCC: `unknown type name 'ClSlice_u8'` |
| ST-37 | host GCC: `array type has incomplete element type 'ClB'` |
| ST-14 (2), ST-38 | host GCC: `'ClW__u8'`, `'ClB__u8'` undeclared |
| ST-15 | host GCC: `passing argument 1 of 'cl_app_Write'` |
| ST-19 | host GCC: implicit declaration of `cl_other_main` |
| ST-43 | host GCC: implicit declaration of `cl_cl_box_alloc__i32__i32` |
| ST-20 | host GCC: `missing braces around initializer` |
| ST-21 | host GCC: `'ClT' undeclared` |
| ST-22 (2) | host builds and runs; m68k GCC: pointer from integer without a cast |
| ST-23 | host GCC: `trigraph ??= converted to #` |
| ST-25 | the body's directives are 4, 5 instead of 4, 5, 4 |

Green controls: ST-07, ST-26, ST-27, ST-28, ST-32, ST-39, ST-40, ST-44, and the ST-38 program `F`, for which only the time limit and the exit status are specified. They also pass with `RDC_ASAN=1`.

Every running case is built with m68k GCC as well as host GCC, because AGENTS.md requires emitted C to pass both.

### Baseline (1.2.1)

- **G4 baseline commit:** `8e3204e1` (the compiler, standard library and runtime are those of `69c92535`). Every `make emission-diff` of phases 2 to 7 uses it.
- **Fallback release cut:** `5c795872`. `make verify` passed on its compiler tree at G3's close (`plans/anf-lowering/05-findings.md`, task 6.3.1); later commits before G4 change only documents, agents and tests.
- **Issue snapshot, 2026-12-22:** 129 open issues. All 30 rows of the G4 batch named in 01 are open, and so are #344, #346 to #353 and #340.
- **`make bench-base COMMIT=8e3204e1`:** kept as `build/perf/g4/base.json` and `build/perf/g4/base-clc`; the documents that were there before are in `build/perf/pre-g4/`.

| Program | Net instructions | GCC release `.text` | vbcc linked `.text` |
|---|---:|---:|---:|
| container | 64,825 | 7,188 | 85,240 |
| local-table | 2,828 | 7,700 | 85,756 |
| lookup | 8,684 | 23,016 | 100,024 |
| matrix | 9,278 | 6,724 | 88,056 |
| moves | 44,543 | 6,812 | 84,240 |
| sieve | 1,040,000 | 6,944 | 92,088 |
| strings | 995,912 | 7,104 | 84,124 |
| text-scan | 375,212 | 7,260 | 84,876 |

- **`make bench-compile`** (release `clc`, sha256 `4d35a269…5e3c`): kept as `build/perf/g4/compile-baseline.json`.

| Workload | Median ms | CPU ms | Peak RSS KB |
|---|---:|---:|---:|
| benchmark/calibration | 7.2 | 5.4 | 17,444 |
| benchmark/container | 14.4 | 12.0 | 17,444 |
| benchmark/local-table | 8.5 | 7.6 | 17,392 |
| benchmark/lookup | 71.9 | 67.2 | 18,140 |
| benchmark/matrix | 9.5 | 8.3 | 17,444 |
| benchmark/moves | 10.1 | 8.5 | 17,392 |
| benchmark/sieve | 15.7 | 13.9 | 17,444 |
| benchmark/strings | 11.4 | 8.4 | 17,444 |
| benchmark/text-scan | 11.2 | 9.6 | 17,444 |
| corpus | 679.4 | 502.0 | 17,444 |
| generated/calls-4000 | 331.3 | 329.4 | 73,688 |
| generated/deep-chain-5000 | 302.2 | 280.0 | 37,820 |
| generated/deep-chain-reversed-5000 | 298.0 | 272.5 | 37,984 |
| generated/deep-diamond-20 | 9.3 | 5.8 | 18,240 |
| generated/deep-ring-5000 | 389.6 | 376.3 | 58,208 |
| generated/deep-tree-2 | 4.6 | 3.7 | 18,240 |
| generated/deep-wrapped-64 | 601.3 | 555.9 | 23,352 |
| generated/functions-1000 | 114.2 | 99.3 | 34,772 |
| generated/functions-2000 | 202.1 | 195.1 | 60,584 |
| generated/functions-4000 | 428.9 | 379.8 | 110,292 |
| generated/functions-8000 | 762.7 | 757.7 | 211,460 |
| generated/locals-4000 | 542.0 | 517.2 | 62,676 |
| generated/mixed-4000 | 1136.4 | 1060.2 | 177,264 |
| generated/statements-4000 | 142.9 | 140.5 | 44,556 |
| real/boing | 44.8 | 39.2 | 17,444 |
| real/exec-demo | 50.4 | 47.2 | 17,448 |
| real/gui | 47.5 | 43.7 | 17,448 |
| real/imageviewer | 101.1 | 96.1 | 20,992 |
| real/services | 14.7 | 13.5 | 17,452 |
| real/workbench | 38.9 | 36.8 | 17,452 |

- **512-wrapper workload** (the generator of `plans/single-drop-authority/05-findings.md`, kept as `build/perf/g4/g2cost.py`): median 4,145 ms, CPU 4,019 ms, peak RSS 647,104 KB, emitted C sha256 `c75c0ae3…e8dd`, program exit 0.

### Fixtures and proof tools (1.2.2, 1.2.3)

- `make emission-diff BASE=8e3204e1` with an unchanged compiler: 2,304 jobs over 256 inputs, 0 differences, 4 min 41 s.
- Nineteen fixture entries. Five name their profiles, because `freestanding` rejects `String`, `Box` and placeholders (AR-45). `box_chains`, `text_array_drops`, `null_text_and_boxes` and `formatted_templates` were also built strictly and run under ASan and UBSan: clean.
- Both units ran on the `executor`. The lead added the hosted entries and the profile rule.

### Checkpoint (1.3.1)

- **Gate:** `make gate BASE=e49f65dc` (`check`, `ubsan`): all selected legs passed, 51 min 16 s, on the tree before the review fixes. The fixes change tests, the diff tool and documents; `emission-diff-test` (24), both typed C suites and `docs_guide_spec_test` passed after them.
- **Review:** correctness reviewer, 1 major and 7 minor findings, all fixed. The scoped re-review found that the first resolution of RV-101 would turn build failures into wrong results (RV-121); ST-24 and the box half of S4 are withdrawn and #114 is re-batched (AR-46). No memory-safety or emission auditor: no compiler change.
- **File size:** three test files keep-whole, judged by the lead without a subagent.
- **Issues filed:** #354 (declarator of an array of row pointers), #355 (deep zero local, split from #190).
- **Documents:** both known-limitations pages gained #344, #346 to #354 and lost #106; AGENTS.md describes the new inputs and `ARGS`. RD-04, README, CHANGELOG and the guides: checked, unchanged.

## Phase 3: C tree, identifiers and printer

- **Red (3.1.2):** `typed_c_tree_spec_test` did not compile at `221e23ce`: `ctree` missing in `codegen`.
- **Implementation (3.2, 3.3.1):** one executor dispatch, packet by the lead; ten spec cases green unchanged, 78 unit tests. The lead corrected the `for` header rule of its own packet and added the fixture `loop_headers`.
- **Stack, debug build, 65,536 levels:** printing needs 64 MiB for groups, prefix operators, branches and calls; dropping needs 8 to 32 MiB. The compiler thread has 512 MiB.
- **Trial:** not passed. The review has two major findings, both from the lead's packet and register; by the owner's rule the lead takes the remaining units (AR-48).
- **#356:** a silent wrong `sizeof`, fixed at `2f7d21e5` on the owner's decision (AR-47) with `pointer_array_declarator_spec_test.rs` (red first). The fix also closes #354. The re-review found the same flaw one level out (RV-321), fixed at `6722b8bf`. The emission baseline moves from `8e3204e1` to `6722b8bf`; both emit the same C for all 2,313 jobs.
- **Gate (3.3.2):** `make gate BASE=02f8d46c` at the last phase 3 commit (`check`, `ubsan`, `asan`, `corpus-amiga`, `differential`): all selected legs passed, 78 min. Emission diff: 2,313 identical, 0 differences.
- **Reviews:** correctness reviewer (2 major, 4 minor), then one scoped re-review by the emission-integrity auditor (1 major, 2 minor); all fixed. RV-321 was fixed after the last allowed review pass and is covered by its own specification case, the emission diff and the gate. The memory-safety auditor was not dispatched: the emitter does not use the tree, and the pointer fixes change declarators only; the `asan` leg passed.
- **File size:** nothing to assess.
- **Documents:** both known-limitations pages lost #354 and widened #353; 03-02 records the spacing forms. Others checked, unchanged.

## Phase 2: records and resolutions

- **Red (2.1.2):** ST-41 at `b51350c0` fails: 377 rows still offer a lookup. The other boundary cases pass.
- **Implementation (2.2, 2.3.1):** `d98a012d`, `fe2414cf`, `3b5226c1`. The record and its readers landed together, because a facade row needs a consumer. The record tests are in a file of their own. ST-41 passes without its hold.
- **Found by the lead's own audit:** the collector missed box allocations in module initializers. Only `std.mem` can write that call, so no program reached it.
- **Reviews at `3b5226c1`:** correctness reviewer (1 major, 1 minor), emission-integrity auditor (1 major, the same defect), memory-safety auditor (none). Fixed at `7dc054c2`: the stub spells `main` again, a test checks the emitted line, and the fixture `entry_alias` puts the shape into the comparison, which grows to 2,322 jobs.
- **Why the comparison missed it:** no program of the set imported a function under the alias `main`.
- **Baseline compiler:** `build/perf/g4/base-clc` predates the pointer fixes and serves as the performance baseline only. The emission baseline is the compiler built at `6722b8bf`.
- **Older defects found by the reviews:** #357, #359, #360, #361 and #362 filed, #318 widened. #358, a silent wrong result, is fixed now on the owner's decision (AR-49) with `qualified_value_scope_spec_test.rs` (three cases red first, one control).
- **Gate (2.3.2):** `make gate BASE=97b7d72b` at `4708ebbc` (`check`, `ubsan`, `asan`, `corpus-amiga`, `differential`): all selected legs passed, 84 min, no failed test. Emission diff: 2,322 identical, 0 differences. `make site-check` passed.
- **Re-review at `4708ebbc`:** the emission-integrity auditor, no major finding, two documentation findings, fixed. 55 scope probes with known values, 300 random program pairs and the 600 name-collision programs: every difference from the baseline is the intended one of #358.
- **Older defects found by the re-review:** #363, #364, #365 and #366 filed, #361 and #318 widened; Step 4.0 fixes them (AR-50).
- **File size:** `types/ty.rs` (1,004 lines, new): split. The conversion, widening, null and conditional rules (`integer_scalar` to `int_fits`) are used by the checker and the ownership stage only, the rest also by the IR and the backend; task 4.0.9 moves the rules out before `ty.rs` goes to the IR crate. The other changed files over the signal have a recorded verdict or were not grown.
- **Documents:** both known-limitations pages. AGENTS.md, README and the guides checked, unchanged.

## Phase 4, step 4.0: defects found by the phase 2 reviews

- **Red (4.0.1):** nine specification cases in `call_target_spec_test.rs` and `name_scope_spec_test.rs`, each red at `1679da77` for its issue's reason: C build errors (#357, #360, #361), a debug internal error (#359), wrong results (#363, #365), a false rejection (#366), an undeclared name (#364).
- **Fixes:** #361 `ca539866`, #360 and #363 `a6e09c32`, #365 `9a041215`, #357 `b16ca461`, #364 and the enum members of #150 `14535a6e`, #359 `eed86888`, #366 `2ea24b38`.
- **Kept out:** a qualified member of an enum name that two modules declare stays unresolved and fails the C build, because half a fix of #148 would let one module disagree with itself (AR-40).
- **Listed difference:** only `14535a6e` changes the C of the comparison set: 18 of 2,322 jobs, in the fixtures `ffi_aliased_enum` (`Tint.green` becomes `(2)`) and `import_aliases` (`State.on` becomes `(1)`). Neither built before. **The emission baseline is `14535a6e` from here on** (AR-50).
- **Shared rules:** five copies of the module-path rule and two of the module order are one function each in `init_graph.rs`; the typing rules left the type vocabulary (`types/rules.rs`), a pure move.
- **Correctness review at `dd91bad7`:** 3 major, 3 minor; two of the major ones were regressions of `ca539866`. What a module path reaches was decided in three places by three rules; `Loaded::path_reaches` is now the one rule for the resolver, the checker and the lowering. Three specification cases and one record case were red at `dd91bad7` first.
- **Older defects found by it:** #367 (needs a ruling: does a lambda in an initializer name a module?), #368, #369.
- **Memory audit at `dd91bad7`:** 2,475 probes; 1 critical, 3 major. Fixed at `3b7bae13`. The lead ran the auditor's 2,473 programs on the fixed compiler: none that ran before is rejected, 6 give the new initialization order, 50 that used freed memory on both compilers are now rejected with `E10030`, 89 that stopped the debug compiler now run.
- **Older defects found by it:** #370 to #373 (memory and ownership), #374, #375; #307 and #367 extended.
- **Re-review at `17099453`:** no regression of memory safety; 2 major and 5 minor findings. The lead's fixes ran on 2,008 programs of the auditor: 251 more programs that read freed memory are rejected, 2 valid ones are (RV-443), and none changes its result. 120 programs still read freed memory; all are the shapes of #370 or older entries, and the compiler before this step accepts them too.

## Phase 4: types and expressions converted

- **Held (4.1.1):** ST-35 (`typed_c_source_spec_test.rs`). No bridge exists yet, so it would pass today; the first bridge of 4.2.1 turns it red: with the sink it names `CStmt::verbatim` and its node, five uses, all in `ctree`.
- **Converted-file rule (4.1.2):** `typed_c_conversion_impl_test.rs` with an empty list. Its second test gives the rule one misplaced bridge of each kind and one inside `ctree`, and it reports exactly the first two.
- **Sink (4.2.1):** `ctree/sink.rs`. File-scope C is appended at once, a function body is collected and printed as one list, the planning walk keeps nothing. The printer's memory now decides every repeated `#line`. An unconverted `push` inside a body adds a `Verbatim` statement. The expression bridges come with the first converted file that needs one.
- **Types and names (4.2.2):** `value_type`, `declared_type`, `parameter_type` and `function_type` in `types.rs` and `ffi_ctype` in `abi.rs` replace the text rules; `c_type`, `declarator` and `ffi_type_with` print them for unconverted callers. Locals, symbols and most helper names are `CIdent`s, which read as text (`Display`, `Deref`) until the last file is converted. `box_helper` stays text: the drop-boundary specification accepts only spelled C from it until task 5.1.2. `helpers.rs`, `names.rs` and `types.rs` are on the converted list.
- **Checks and updates (4.2.3):** `checks.rs`, `updates.rs`, `render.rs`; `expr/constants.rs` wrote no C. A check is a `short_branch` node, an update a pair of assignments.
- **Values and places (4.2.4):** `value` and `place` return nodes. `value_text` and `place_text` print them for the statement emitters. The printer lets attached extents touch a separated star (`void *[3]`), so `sizeof` needs no rule of its own for arrays of row and function pointers.
- **Operators and stores (4.2.5):** a member that a same-named enum lacks keeps its reserved name (`CIdent::undeclared_member`); the narrow and the signed arithmetic rule were written twice and are one each.
- **Calls and literals (4.2.6):** `call_text` and `call_closure_text` are the text entries left; the three named wrappers around one call function are gone. The empty state of a type is an enum, not a text that callers compare.
- **Bridges now:** `Verbatim` is made in `expr/calls.rs` (a caller's destination), `types.rs` (a declared name) and the sink; `bridge_text` is read in `control.rs`.
- **Tests (4.3.1):** every type and declarator route from its `Ty` in `codegen_internals_impl_test.rs`, beside the type tests already there; the sink's forms in its own module, because no other crate can name it.
- **`expr.rs`, judged again (4.3.2):** split. After the conversion its 737 lines held two concerns: the resolver of instance types (275 lines, no call into the builders, used by seven other files) moved to `expr/resolve.rs`; 463 lines are left.
- **Compile time and memory (4.3.2),** release builds measured one after another on an idle machine, 30 workloads of `bench-compile`. The rebuilt baseline is bit-identical to the one of phase 1. Files: `build/perf/g4/compile-{8e3204e1,e2e5bf1f,phase4}.json`, `wrappers-*.json`.

| | G4 baseline `8e3204e1` | phase 4 start `e2e5bf1f` | phase 4 end `1b1cda31` |
|---|---:|---:|---:|
| CPU, sum of the workloads (best run) | 5,927 ms | 5,762 ms | 5,972 ms |
| CPU, geometric mean against the baseline | 1 | 0.967 | 1.003 |
| Peak memory, geometric mean against the baseline | 1 | 1.006 | 1.011 |
| 512 wrappers, median CPU / peak memory | 4,092 ms / 646,928 KB | 3,916 ms / 647,316 KB | 4,080 ms / 647,588 KB |

  The phase costs 3.7 % CPU: a statement emitter prints every expression it embeds, and the statement is printed again from its line. Phases 5 and 6 remove that second pass.
- **Gate, first run at `9fa36557`:** stopped in `make check` after 22 min: `candidate_diagnostics_spec_test` had one red case, `should_keep_ordinary_qualified_function_resolution_inside_fold_only_arrays`, since `aa134ef6` of step 4.0. `path_reaches` refused every private function of another module; the case reaches two behind the name of an enum. The suite was not in the list the lead runs per task. The rule now refuses a private function only where it would hide a binding's field or where the path starts with an undeclared name. The case contradicts MOD-4 of `spec/10-modules.md`: #378 asks for the ruling. A change to the front end is checked with every workspace suite from here on, without stopping at the first failure.
- **Correctness review at `9fa36557`:** no difference in the emitted C: 2,184 new shapes on the host, 546 of them on every profile, 5,090 older audit probes on two. Two major findings, both regressions of the front-end commit `735608db`, which no reviewer had seen. A value that can hold neither a view nor a pointer now carries no owner, and a result that cannot hold a view hands none out (`returned_view_owners`). `evaluation_order_and_temporaries_impl_test` was red (6 of 46) and is green.
- **Emission audit at `9fa36557`:** 1,938 generated programs, 5,730 comparisons, no difference from the conversion; 6,328 programs of the test suites, 279 programs of several modules and 70 random module graphs differ only where a front-end fix changed the answer. Its major finding is RV-451.
- **Older defects found by it:** #380 (a silent wrong value in release builds: a null `static str?` field in a struct literal), #381 (a panic), #382, #383; #362 and #374 extended. #380 is fixed (AR-53): the expression form of a literal wrote a field as a bare value, and the field-by-field form typed the store by the value and did not build; both now store a view field by its declared type.
- **All suites at the first fix** (`cargo test --workspace --no-fail-fast`, 6,493 tests): red were the six cases of RV-451 and `should_accept_a_thousand_term_plus_chain`, which reached its 10 s limit under a load of 16 on 4 cores. That program takes the same CPU time on the baseline (3.08 s in a debug build, 0.35 s in a release build).
- **Memory audit at `9fa36557` and of the fixed rules:** no regression of memory safety. 1,936 programs that let views escape, 93 of module initializers and 856 ownership shapes under AddressSanitizer; 10,854 programs compared with the phase base, 6,798 accepted by both, none with different C. Of 4,751 programs the reviewed compiler rejects, the fixed one accepts 60, all clean. A `static str` now counts as a view that cannot end (`FactId::CanHoldEndingView`), apart from the facts the borrow rules read.

- **Closed (4.3.2)** by the lighter close of AR-54, at `6dd9b9e5`: every workspace suite (221 suites, 6,504 tests, no failure), the emission comparison (2,322 identical), `make asan` (57 suites, 2,485 tests, no failure) and the three reviews. The later commits up to the close are phase 5 steps with their own checks.

## Phase 5: statements converted

- **Stores that may name their own source (5.1.1, ST-42):** nine cases in `typed_c_emission_spec_test.rs` with a handle that counts its releases, on the host, under AddressSanitizer and on m68k. All pass on today's emitter.
- **Each text comparison forced (5.1.3)** in a scratch copy of the compiler, the nine cases run under AddressSanitizer:

| Comparison | forced equal | forced different |
|---|---|---|
| 1 `arms.rs`, an arm names the target | 3 cases fail | 2 fail |
| 2 `arms.rs`, the save's destination | none | 1 fails (double free) |
| 3 `array_arms.rs`, same text | 1 fails | none: comparison 4 catches it |
| 4 `array_arms.rs`, same object | 1 fails | 1 fails |
| 5 `array_store.rs` | 3 fail | 1 fails |
| 6 `array_fill.rs` | 1 fails | none |
| 7 `function.rs`, a fixed array through a pointer | 1 fails | none |
| 8 `function.rs`, an owned value through a pointer | 1 fails | none |
| 9 `statements.rs`, a move | 2 fail | none |
| 10 `take_moves.rs` | 1 fails | none |

  Every comparison fails at least one case. The outcomes no case notices do not occur: over 6,244 programs of the test suites, the corpus, the examples and the fuzzer seeds, 769 reach a comparison, 6 to 10 are never equal there and 2 is never different, because the front end answers a store of a place into itself before the emitter sees it.
- **Spelled C (5.1.2):** `CExpr`, `CIdent` and their `Option` forms count as text does; a control gives eight other results, two of them aliases with a node's name.
- **Releases (5.2.1):** `drop.rs` and `array_target.rs` build nodes. In the same step store targets, sources, saves and the take captures became nodes in every statement file, because these files call each other with them; the ten comparisons are `same_c`, `same_object` and `names_object` from here on. Files that still write text lines read a node through `Display`. Nothing wraps finished text into an expression any more, so `CExpr::Verbatim` and five text entry points are gone two phases early; `CStmt::Verbatim` stays for the lines of unconverted files.
- **Statement files (5.2.2 to 5.2.7):** all build nodes; `self.push(` is left only in `function/entry.rs` and the program files. `else if` chains and nested `if` up to the parser's limits give the baseline's bytes.
- **Layout (5.3.1):** the fixture `flow_layout.clo` and a test pin the labels at column 0, the way from rung to rung, the labels of two copies of one deferred block, the flag-first `do` loop, the loops tested in their body and the clauses of a `switch`. The comparison has 2,331 jobs with it.
- **Forced comparisons repeated (5.3.2)** on `same_c`, `same_object` and `names_object`: the table of 5.1.3 holds row by row. The two halves of comparison 1 cover each other in the nine cases (either alone forced to "different" changes nothing, both together fail two), and over 3,783 programs `names_object` never says yes alone.
- **Gate (5.3.2)** at `36b162b4`: every workspace suite (221 suites, 6,515 tests, no failure), the emission comparison (2,331 identical) and `make drop-helpers` in its three legs (5 suites under AddressSanitizer with the fuzzer smoke matrix, the hosted-amiga corpus, 31 runtime faults), all with no failure. The reviews are recorded below when they are done.
- **Correctness review:** no critical or major finding. RV-501 (minor): the converted-file rule did not see `emitter.push(` in a closure; no file held one, and 6.2.5 deleted the rule. About 3,600 further programs compared identical. Two older debug-build panics, both correct C in a release build: #384 (the verifier rejects a bare `return` after a condition that consumed an owned temporary) and #385 (a pointee store whose literal arm has an owned array field).
- **Memory review:** no finding in the phase. 41,497 probes, 22,799 accepted with identical C, 13,365 run under AddressSanitizer with an exact allocation count. Nine older defects, each reproduced by the lead with release builds: #389 and #390 (double frees in safe code), #391, #392, #393, #397, #394, #395, #396. v1.4.0 and v1.5.0 have all of them except the leak of #390 and #397, which came after v1.5.0: a bisection over 279 commits names `45e78a08` for the leak and `3f99b0f5` for #397, both of the ANF lowering. They stop for the owner (AR-29).
- **Emission review:** no finding. 10,585 programs, among them those of 198 test suites, 720 generated ones and 1,454 with the changed shapes; every job gives the baseline's C, exit status and messages, where 58 programs that differ from `14535a6e` by older front-end fixes were compared with the phase start. Six older shapes fail the C build, each reproduced by the lead: #398 and #399 (regressions since v1.5.0), #400, and two on #150. They fail visibly, so they are held for phase 8 (AR-29).
- **Closed (5.3.2)** at `36b162b4`: gate and three reviews done, no open finding.

## Phase 6: program level

- **Red (6.1.2):** ST-31 finds 102 places that build text outside the printer, ST-35 finds 7 uses of a bridge, ST-05b gets no error because the fault does not exist. The controls of ST-31 (each form found, comments and unit tests skipped, a function allowed in one file only) pass.
- **Program level (6.2.1 to 6.2.5):** every declaration, helper and function is an item. The compiler named each bridge as unused after 6.2.3, so 6.2.4 and 6.2.5 only delete. ST-05b, ST-31 and ST-35 pass when run with `--ignored`; their holds go with 6.3.2. The one listed difference (AR-44): `LONG (*pick(LONG))(LONG);` where the baseline wrote `LONG (*)(LONG) pick(LONG);`, which GCC rejects, and the same for a parameter whose own type returns a function pointer; no compared job holds such a declaration.
- **A slip the comparison caught (6.2.2):** the release helper of an array of library handles was first written `struct Library * *__cl_p`; the stars touch in the baseline (`CType::attached`).
- **Deep programs (6.3.1):** ST-07 stands in the specification suite and the fixture set. Three deferred blocks that return under 250 `if`s each nest 750 levels, build under `-Werror` and run. Six blocks, the size the plan names, do not finish on the baseline either: each block doubles the C (#386).
- **Compile time and memory (6.3.2),** release builds measured in turn, twice, best run of each; the machine was shared, so CPU time counts. Files: `build/perf/g4/p6-*.json`, `p6w-*.json`.

| | G4 baseline `8e3204e1` | phase 4 start `e2e5bf1f` | phase 6 end `b9effd61` |
|---|---:|---:|---:|
| CPU, sum of 30 workloads | 5,863 ms | 5,769 ms | 6,048 ms |
| CPU, geometric mean against the baseline | 1 | 0.979 | 1.022 |
| Peak memory, geometric mean against the baseline | 1 | 1.003 | 1.032 |
| 512 wrappers, CPU / peak memory | 3,886 ms / 646,684 KB | 3,895 ms / 647,180 KB | 4,078 ms / 647,708 KB |

  The forecast of phase 4, that phases 5 and 6 would win its 3.7 % back, was wrong. The examples and benchmarks take the same time as before (within 1.3 ms); the cost sits in generated programs with thousands of structs or statements (a ring of 5,000 structs: +71 ms, about 14 µs per struct), where each declaration is a tree before it is text. AR-26 sets no limit.
- **Gate (6.3.2)** at `2b0678d1`, with the fix of #378: every workspace suite (220 suites, 6,522 tests, no failure) and the emission comparison (2,331 identical).
- **Correctness review:** no critical or major finding, three minor. RV-601: the function pointer an `ffi` function returns has a valid prototype since AR-44 but cannot be stored on the Amiga profiles; no version builds it, documented and filed as #404. RV-602: the source rule missed text joined without a format string; it now finds `concat`, `join`, `to_string`, `String::from`, `push` and `repeat`, and names the six functions that build keys (`f35d6689`). RV-603: an exemption in the same rule had no use and is gone. Two older defects filed: #402, #403.
- **Memory review:** no finding in the phase. One older defect in safe code, also in v1.4.0 and v1.5.0: #401, documented, for the owner to place.
- **Emission review:** no critical or major finding, one minor. RV-604: the listed difference also covers an `ffi` function that takes a function pointer whose own type returns one; the wording is wider now and the form has a test. Beyond the AR-55 rejections, every difference in about 94,000 jobs is such a prototype: host GCC rejects all 587 old texts and accepts all new ones, and 3,776 new prototypes match an independent spelling. Older defects, each reproduced by the lead on v1.4.0, v1.5.0 and `develop`: #405 (`volatile` on a pointer qualifies the pointee: a silent wrong result, for the owner to place), #406, #407, and wider reach of #148 and #404. A sixth, `S {}` with an array of structs behind the first field, belongs to #179 and is fixed by S3.
- **Last run (6.3.2, AR-54):** on `eb7dc5f5`, which holds phases 6 and 7: 223 suites, 6,474 tests, no failure (two tests of `front_end_limits_spec_test` passed 10 s on the loaded machine and pass alone); `make asan` over 58 suites, 2,504 tests, no failure; 2,331 of 2,331 comparison jobs identical.
- **Closed (6.3.2)** at `eb7dc5f5`: gate and three reviews done, no open finding.

## Phase 7: `clc-ir` and the end of the facade

- **Red (7.1.4):** the rewritten suites were run on the sources of `f35d6689` before the crate existed. `backend_boundary_spec_test`: 11 of 21 fail, each because the crate, its manifest line or the absence of the facade is missing; the 10 that pass test the scanner and the 39 probes. `drop_boundary_spec_test`: 6 of 13 fail for the same reason.
- **Every check of the old drop suite and where it went (7.1.2):**

| Old check, over the facade and its record | New check, over `clc-ir` |
|---|---|
| no record entry is tagged with the drop decisions | gone with the record; the crate depends on nothing, so it cannot reach the type table that decides |
| no facade item is a drop-deciding predicate | no function or field of the crate has such a name (six names, two of them new) |
| no facade item forwards one | no function of the crate calls one, or a front-end function that forwards one |
| the non-IR part of the record only shrinks | everything the crate offers is on a record of 787 lines (`fixtures/drop_boundary/offered.txt`): a new function, constant, field, variant, trait impl or re-export fails until it is put there (since RV-701) |
| no item lists recipes or finds one by type | the same rule over every public function, field and payload outside `build`, and over a method written in `build` for a type defined elsewhere (since RV-702) |
| no lookup key can be built by the backend | the same rule; `HelperKey` is also `non_exhaustive` |
| only pinned functions read keys and recipe types | unchanged |
| only spelled C keeps a key from being handed on | unchanged |
| every row has a consumer, every use is a row | gone: a line of the new record without a consumer is not reported, because rustc does not report unused public items of a library |
| 12 mutation controls | 35 changes to the real sources and 9 backend programs, each rejected with its own finding |
| (new) | a method that changes a record is one the backend may not name (36), the three refused types are handed on by nothing, a macro, a trait definition or an `impl` inside another item is an error in the crate, and a macro in the backend |

- **The input record:** `Program` also carries the struct instances, the boxed types and the lifted lambdas, which the sketch in [03-01](03-01-ir-records.md) §5 left out. `emit` keeps the nesting bound of phase 6 as its last argument. With a full program always at hand, the emitter's plan is no longer optional.
- **One commit for 7.1.1 to 7.2.6:** the tests do not build without the crate, and the crate does not build with the facade's tests, so the steps share `f4b21cca`. Each step was built on its own on the way: leaf modules, graph, concrete bodies, plans, declarations.
- **Emission (7.2.4):** 2,331 of 2,331 identical. Unit tests: 734 before and after.
- **The baseline of phase 7** is `f35d6689`. The last full run of phase 6 and the gate of phase 7 are one run on the tree of phase 7, which holds both (see the gate below).
- **Correctness review:** no critical finding, three major, six minor. The backend decides no drop today and the move is clean; the major ones were holes in the two rewritten suites. The reviewer proved each with a change that rustc accepts and both suites passed.

| Finding | Fix |
|---|---|
| RV-701 (major) the list of questions about a type missed a key as text, a type or text as the result, a recipe by position, a visitor, `PartialEq<Ty>`, constants, macros, `extern` functions, aliases and record fields; seven of ten tried routes failed the old suite | the list is replaced by a record of everything the crate offers, compared as text, so the check judges no names and no result types; what it cannot read is an error |
| RV-702 (major) methods written inside `build` for a type of another module were exempt | they are on the record and under every rule; only the types `build` defines are exempt |
| RV-703 (major) `build` could get a second path by an alias or a glob | the word `build` stands at two pinned places outside the module; globs of whole modules are not handed on, and the crate or a parent module gets no new name |
| RV-704 (minor) a macro in the backend could put a refused method together | the backend may define no macro |
| RV-705 (minor) six branches of the checks had no example | each has one |
| RV-706 (minor) the passing form of a struct tells whether it is copied, and a comment said nothing did | the comment is gone; the three functions that ask for a form are pinned |
| RV-707 (minor) four statements here and one in `AGENTS.md` said more than the suites checked | corrected |
| RV-708 (minor) stale rows of the file-size record | judged again: eight rows new or replaced, two removed |
| RV-709 (minor) unused scanner code | removed |

  The review also listed older holes: a type beside its recipe in the initializer plan (`occurrences`, `slots`), a key or type read by the path of the method, through a helper bound to the name `body`, in a constant, or behind another name of its type. They are closed too. One stays: `BodyPlan::default()` gives the backend an empty plan, which it cannot fill. All 34 changes of the review were run again; every other one fails a suite now.
- **Emission review:** nothing in the emitted C, the exit status or stderr changed: 5,922 of 5,922 jobs over 423 programs outside the comparison set, on all four profiles, also with forced helpers, JSON diagnostics, `--deny-warnings`, `--max-errors` and the forced nesting limit; the driver, the documentation and the language server too. One minor finding, RV-710: `body_plan` filled nine fields with `..Default::default()`, so a new one could stay empty unseen; they are named now.
- **Memory lens:** the same review ran 342 programs under AddressSanitizer and UndefinedBehaviorSanitizer with leak detection, plain and with forced helpers: no double free and no use after free; nine leak as #109 says. With `make asan` and equal C this stands for the memory review of the phase.
- **Older defects found by it:** #408 (a `sizeof` divided by a `sizeof`, a regression since v1.5.0 that is in no release), #409, #410 and #411 filed.
- **Gate:** on `eb7dc5f5`: every suite of the workspace (223 suites, 6,474 tests; two cases of `front_end_limits_spec_test` hit their 10 s limit under load and pass alone), `make asan` (58 suites, 2,504 tests), 2,331 of 2,331 comparison jobs identical, the Windows cross check and `make dist-check` (441 checks). After the review fixes: both boundary suites.

## Phase 8: the switch

- **Baseline of the phase:** `e5cb7a9b`, the commit that closes phase 7. Its compiler writes the C of `14535a6e` for all 2,331 comparison jobs.
- **Held cases (8.1.1):** all 19 were run on the baseline with `--ignored`; each failed with the message its hold names (an undeclared type, an incomplete element type, a missing brace, a trigraph, a captured call, a missing `#line`). Each step lifted its own; none is held now.

### Changes and their differences

Each step is one commit and was compared with the step before it. "Jobs" counts the 2,331 comparison jobs that change.

| Step | Commit | Jobs that change | Programs | Size of a program that built before |
|---|---|---:|---|---|
| S1 declaration order | `1f6ea9ff` | 0 | none; of 500 generated programs 157 build now that did not, 41 built before with the same C, and 77 fail only because two types need each other complete | – |
| S5 trigraphs | `01847eeb` | 0 | none holds such a literal | GCC 69,272 and vbcc 184,076 bytes, before and after |
| S8 line memory | `f5764063` | 495, `#line` only (0 with `--ignore-line-directives`) | 110 programs with a statement after a closing brace on an earlier line | – |
| S2 structs of initializers | `04f13cb5` | 0 | none | – |
| S3 zero values | `ea4e3d39` | 0 | none | GCC 69,292 and vbcc 187,268, before and after |
| S4 nulls of a conditional | `3cbde72c` | 13 | `null_conditionals.clo`, `null_text_and_boxes.clo`, which did not build on the Amiga profiles | – |
| S6 call order | `68c5c90b` | 0 | none | – |
| S7 compiler names, entry | `17c6c398` | 25 | `box_helper_name.clo`, `entry_alias.clo`, `helper_names.clo` | – |
| #362 module paths | `5a59ea9e` | 0 | none | – |
| #398, #399, #400 | `b3d961ff` | 0 | none | – |
| #406, #407 | `72be2f14` | 0 | none | – |
| #408, #409, #410 | `608b8c69` | 9 | `ffi_aliased_enum.clo`, which did not build | – |
| #401 | `13365d1a` | 0 | none | – |
| #405 | `57df7d1d` | 0 | none has a volatile pointer | – |
| review fixes RV-801 to RV-823 | `918d9017`, `32cc523b` | no job that S8 had not changed; the branch of an `else if` has its own `#line` (RV-820) | – | – |
| call lookup, dot calls (phase 9) | `036eeffd`, `65890885`, `e25184c8` | 0 | none | – |

Together 533 jobs change; 47 without the `#line` directives, all of the six fixtures above. Every one is in the table of [03-04](03-04-crate-split-and-switch.md) §4 or belongs to an issue in it.

### Found on the way

- **S6 fixed silent wrong calls too.** Where the types agreed, the wrong function ran: a program with its own `abs` got 95 from the library's `abs(-5)` instead of 5.
- **S4 missed one shape at first.** A conditional of nulls held in a temporary was stored in a `File` field as a `void *`. The fixture showed it when it was built and not only compared; 120 generated programs (ten destination types, twelve positions) found no other.
- **#362 is wider than two modules:** `A.B` with `c` and `A` with `B_c` meet too. Whoever comes later in the record order takes the `__user` suffix that every other clash has.
- **#398 to #400, #406 to #410** came from the reviews of phases 5 to 7 and were held for this phase (AR-29). #411 stays open: the emitter would need the prototypes of library modules a program does not load.
- **#401 and #405 on the owner's decision (AR-58).** #401: the release of a growable array of fixed arrays read the buffer through a pointer to the innermost element. #405: `volatile` stood in front of a pointer's declaration, where C applies it to the target. m68k GCC with `-O2` kept one of two stores to a field and none to a module binding, vbcc one of two to the binding; both keep all of them now.

### Checkpoint (8.3.2)

- **Tests:** every suite of the workspace on `44c0250e`: 223 suites, 6,513 tests, none failed.
- **`make bench` and `make bench-compare`** against the G4 baseline `8e3204e1`: passed. Net instructions, GCC `.text` and linked vbcc text are the same to the byte for all eight programs; the C text grows by 58 to 89 bytes, the `#line` directives of S8. The host times of this run are higher and say nothing: three reviews ran beside it.
- **Gate** (`make gate BASE=e5cb7a9b` on `32cc523b`, after the review fixes): `make check` with 223 suites and 6,524 tests, `make ubsan` with 27 suites and 1,087 tests, `make asan` with 58 suites and 2,546 tests, `make corpus-amiga` and `make differential`; nothing failed. The machine ran out of memory through another process during `make asan` and the run was stopped after 30 suites; the other 28 suites and the last two legs were run afterwards on the same tree.
- **Cases that stay** have issues of their own: #413 (from #178), #414 (from #179), #415 (from #181), and the cycle half of #353.

### Rewritten pins (8.3.1)

| Test | Why |
|---|---|
| `ctree/print/tests.rs`, the line memory | S8: a close line clears the memory |
| `declaration_records_impl_test.rs`, `should_stop_at_the_ffi_function_a_module_declares_or_imports` | S6: it pinned that a function elsewhere is asked before the module's own `ffi` function |
| `declaration_records_impl_test.rs`, `should_enter_the_only_function_declared_as_main` | S7: it pinned the lookup from the module written last |
| `declaration_records_impl_test.rs`, `should_resolve_an_ffi_type_like_the_type_of_any_other_declaration` | #409: it pinned that an `ffi` type was read without the constants and aliases of its module; the C of a constant extent is the same |
| `ctree/item.rs`, the volatile member | #405: it pinned `volatile u8 *p;` |
| `anf_lowering_impl_test.rs`, the wrapper's name | S7: `$cl_hookwrap__<n>` in the graph; the C name is the same |
| `fixtures/drop_boundary/offered.txt` | S2 adds the structs of initializers, S6 a flag on a call's origin, S7 removes `box_elements`; none says whether a value is released |

New: one pin for each change in `typed_c_emission_impl_test.rs`, `should_write_the_pinned_c_of_each_switch_change`.

### Reviews of phase 8

**Correctness review:** no critical finding, five major, six minor.

| Finding | Fix |
|---|---|
| RV-801 (major, new) a debug `clc` stopped when an unrelated module has a function value with the name of the `ffi` function that is called: the verifier took the modes from that value | the recorded call says that it is an `ffi` one before anything else is asked |
| RV-802 (major, new) `E11101` of #407 refused bindings that agree in C: `void *` under the names of two handles and `raw` | the prototypes are compared with their typedefs replaced; 1,318 pairs of types on two profiles get the answer of GCC |
| RV-803 (major, older) an `ffi` function used as a value was taken for another module's function value (95 instead of 5) | a name bound to an `ffi` function in scope is written as it stands |
| RV-804 (major, older) a generic function still captured a library's `ffi` call | the instance collector asks the same question as the other lookups |
| RV-805 (major, older) a dot call could run an unrelated module's private function value | the lowering names the function its check found by its full path where the name alone is not enough; this also fixes #376 and #369 |
| RV-806 (minor, older) nulls passed to a lambda with captures failed on the Amiga | one function types the nulls of every call; this fixes the first case of #375 |
| RV-807 (minor, new) the help of the new `E11101` proposed to import an `ffi` function, which is not allowed | it proposes an exported function |
| RV-808 (minor, new) the row of #353 left out generic structs that point at an array of the struct | added |
| RV-809 (minor, new) six parts had no test that fails without them | tests for the verifier's `ffi` flag, `struct` names in prototypes, `T {}` as a result and as a field, and the limit of zeros; undoing the `ffi` question in `modifies.rs` and `concrete.rs` changes no program anyone found, it only makes them ask what the others ask |
| RV-810 (minor, new) two branches looked redundant | one was and is gone; the other is what types a null `Box` behind a function value, which has a test now |
| RV-811 (minor, older) a debug `clc` stops on a lambda called in a discarded `&&` | filed with a second shape as #416 |

**Memory review:** no critical finding; no double free and no use after free in 453 programs, plain and with forced helpers.

| Finding | Fix |
|---|---|
| RV-812 (major, new) `T {}` stored over an owning fixed array through a pointer or into an element chosen at run time leaked the old elements; a debug `clc` stopped | the old value is saved, the zeros are written and the save is released, as the plan says |
| RV-813 (major, a regression since v1.5.0 that is in no release) a call whose result is a fixed array at the instance could not fill an element or a field of a literal | the temporary takes the result through the call's hidden destination |
| RV-814 (minor, older) `T {}` in an arm failed at a fixed-array instance; `return [T {}, u]` stopped a debug `clc` | both work |
| RV-815 (minor, older) a forced drop helper does not take a `volatile` field | not fixed: the variable is a test switch, and a large struct that gets a helper without it builds |
| RV-816 (minor, older) a user function named `boxPtr` in an earlier module | known as #310 |

**Emission review:** no critical finding, three major, five minor. The C of every program that built before is the same or differs by a listed change.

| Finding | Fix |
|---|---|
| RV-817 (major, new) a dot call reached the caller's own `ffi` function of the method's name (1007 instead of 7) | the rule of RV-805, which asks what the checker asks: an `ffi` function is never what a dot call reaches |
| RV-818 (major) `E11101` of #407, and `ffi` functions as values | the same as RV-802, RV-807 and RV-803 |
| RV-819 (minor, new) a whole array of `volatile` pointers can no longer be copied | not fixed: every other `volatile` array has this limit (#150), and before #405 the copy built because the pointers were not volatile; the row and the changelog say so |
| RV-820 (minor, older) the branch of an `else if` had the line of the last statement of the arm before it; S8 made it visible again | the lowering takes the line of the inner `if` |
| RV-821 (minor, new) the search for the structs of initializers was slow for a type with many permuted instances: 22.6 s for 20 constants in a debug build | sets in place of lists, and a type is walked once: 1.6 s |
| RV-822 (minor, older) nulls of closures, and `T {}` in an arm | the same as RV-806 and RV-814 |
| RV-823 (minor, new) one pin passed without its change, and casts and locals of initializers had no test | the pin is rewritten, two tests are new |

Every test of the phase was run against the compiler of phase 7: each fails there but the one of RV-801, whose defect came with S6. Two older things seen on the way: an `ffi` function used as a value does not build on the Amiga profiles (filed), and two modules that export one method name failed on dot calls, which RV-805 fixes.

The proof for RV-812 to RV-814 is a matrix of 399 generated programs (57 positions, seven types), plain and with forced helpers, under both sanitizers with a count of handles made and released: 778 of 798 runs are clean and 20 are programs the language rejects. Before the fixes 584 were clean. #417 (an unused null local) was found on the way.

## Phase 9: acceptance and close-out

- **Baseline of the phase:** `a3dc0c0b`, the commit that closes phase 8.
- **`make bench`, `make bench-compare` (9.1.1, ST-36)** on `036eeffd` against the G4 baseline: passed; instructions, GCC `.text` and linked vbcc text are the same to the byte for all eight programs.
- **`make asan` (9.1.1):** 58 suites, 2,546 tests, on `32cc523b` (gate of phase 8).
- **Compile time and memory (9.1.1, AR-26):** release builds measured in turn, twice, best run of each. A first round showed `mixed-4000` (4,000 functions, one call of each) at 1,293 ms where phase 6 had 1,115 ms: phase 8 asked for each call whether it names an `ffi` function by walking the whole module. It is a lookup now (`036eeffd`). Files: `build/perf/g4/p9-*.json`, `p9w-*.json`.

| | G4 baseline `8e3204e1` | end of the plan `036eeffd` |
|---|---:|---:|
| CPU, sum of 30 workloads | 5,857 ms | 6,217 ms |
| CPU, geometric mean against the baseline | 1 | 1.032 |
| Peak memory, geometric mean against the baseline | 1 | 1.027 |
| CPU of the 16 real programs, benchmarks and the corpus, geometric mean | 1 | 0.993 |
| 512 wrappers, CPU / peak memory | 4,004 ms / 646,772 KB | 4,149 ms / 648,512 KB |

  The cost sits in generated programs with thousands of declarations (`mixed-4000` +128 ms, a ring of 5,000 structs +55 ms), where each declaration is a tree before it is text. Reported on #340.
- **Triage (9.1.2):** #106, #113 and #190 closed with ST-26 to ST-28; 20 issues carry the reason of their re-batch or, #151, why they wait for toolchain work. Of 62 reproductions from about 50 open issues, only #375 (first case) and #404 (host half) behave differently from the baseline. ASM-WS3-008 is on #50 with its limit measured again: 126 arms build with vbcc, 127 crash it, 128 are rejected.

### Review of the fix commits

The commits that fixed the review findings of phase 8 (`918d9017`, `32cc523b`) and the lookup of `036eeffd` were reviewed on their own: one critical finding, one major, three minor. `make verify` was running on that tree and was stopped.

| Finding | Fix |
|---|---|
| RV-824 (critical, new in `036eeffd`, in no release) the table of declarations gives the name of an `ffi` block the same kind as its functions, so a dot call named like the caller's own block (`ffi renew { … }`, `h.renew()`) was planned as a C call: a double free in safe code, and generic instances that were not recorded | an `ffi` name counts only when a block declares a function of that name; the walk through the blocks runs for such names only |
| RV-825 (major, older; for an `ffi` function new since v1.5.0, in no release) a dot call on a member of a type parameter's value took the name by scope and could run the caller's own C function or an unrelated function value | such a call names the exported function; at an instance of another module's type the C build fails, it no longer runs something else |
| RV-826 (minor, older) array calls in module initializers beside a clash of names | function bodies, generic bodies and initializers ask one rule (`own/methods.rs`) |
| RV-827 (minor, new) messages showed the full path of a dot call when another module has the name | they show the name as written |
| RV-828 (minor, new) no test for the scalars that share a type | `bool` against `i32`: accepted on the host, `E11101` on the Amiga |

The commit with those fixes (`65890885`) was reviewed twice more, before `make verify` went on: each round found the same rule asked in yet another place, so the places ask one module now and three copies of the lookup are gone.

| Finding | Fix |
|---|---|
| RV-829 (major, new in `65890885`, in no release) with two modules that export a name, a dot call on a member of a type parameter's value ran the one whose module name sorts first | only the function that takes a struct of its own module is reached by the type; when none or several do, the C names a function nothing declares and its build fails, as in v1.5.0 |
| RV-830 (major, older; beside an own `ffi` function new since v1.5.0, in no release) a dot call on a receiver written with its module (`lib.count.twice()`) ran the caller's function of the name, or the one of the type's module | it names the function of the written module, as the checker does; also through a raw pointer and on a view's `len` and `ptr` |
| RV-831 (major, older) module initializers looked such a call up by its bare name in three more places: the modes of its arguments, the checks for a global that is lent, and type arguments | they ask the one rule; without it a lent owner lost its release, which the verifier stopped |
| RV-832 (minor, older) the checker took a parameter or a local with the name of a module for that module, as the head of a dot call's receiver | the local shadows the module |
| RV-833 (minor, older) a generic function that only an initializer calls by its module's full name had no instance, so the C did not build | the initializer walk types such a path; this fixes the second case of #375 as well |
| RV-834 (minor) `E10039` in an initializer showed the full path; no test for an array call in an initializer beside an `ffi` function, nor for the file handle's C type | fixed, with a test for each |
| RV-835 (minor, new, never committed) the shared lookup lost a binding with the name of a module whose function has the name of the field | the binding is read where the path spells a function |

### Whole-plan review

The review of the whole plan at `e25184c8` read the code against RD-04 and the success criteria: every criterion is met by the code. Its findings:

| Finding | Fix |
|---|---|
| RV-901 (critical by the rule of AR-03) the ignored case `should_update_the_value_a_box_holds` (ST-24) was removed under AR-46, which is not an owner's ruling | the case is back and stays ignored until #114 types a dereferenced box; a search through the history of the suites found one more, `should_keep_the_values_of_two_enums_of_one_name_apart` (#148), also back and ignored. All other removed cases are in the two suites of AR-03 |
| RV-902 (major) the last `make asan` ran before the commits of phase 9, which change the lowering | run again on the final commit; see the acceptance matrix |
| RV-903 (minor) the list of the switch's changes missed two rows | added here and in 03-04 §4 |
| RV-904 (minor) the changelog missed #389, #367 and the new rejections of escaping views, and named #398, which no release had | corrected |
| RV-905 (minor) the row of #340 had old figures | replaced by those of phase 9 |
| RV-906 (minor) four functions of `clc-ir` had no caller, or only a test | removed with the three fields that only they read |
| RV-907 (minor) three module comments described an older split | corrected |
| RV-908 (minor) `AGENTS.md` still held the rule for work before the gate | changed with the close-out |
| RV-909 (minor) two rows of the findings table had run into one | restored |

### Acceptance matrix

Every leg of `make verify` and `make asan` passed on `5a1b20af`, which has the plan's last change of code, on 2026-12-24. `make verify` did not pass in one go:

- The run of 14:36 passed every leg up to `sdk-a500-text` and stopped at `sdk-a500-assets`: 22 seconds after the start the emulator's window on the desktop could not be captured any more, and the gate compared the boot screen until its time was up (#419).
- The legs from `sdk-a500-assets` on, and `make asan`, ran one by one from 15:39 on a private display. `corpus-fs-uae` failed there before its program started, because the shell that started the legs named an old X cookie; it passed with the right one at 16:31.

| Leg | Result |
|---|---|
| `make check` | passed |
| `bench-shape`, `ubsan`, `drop-helpers` | passed; with `make check` 7,803 tests, none failed; `ubsan` 27 suites |
| A500 / Kickstart 1.3: smoke, boing, sprites, paddle, text, assets, gui, exec, fault cleanup, diskfont | passed |
| A600: services, addons, Kickstart 3.1 addons | passed |
| A1200: Workbench, Kickstart 3.0 addons, addons, RTG; A4000 RTG | passed |
| `differential`, `corpus-fs-uae`, `run-fault-amiga` | passed; 16 faults on `hosted-amiga`, 15 on `hosted-amiga-13` |
| `make asan` | passed; 58 suites, 2,553 tests |
| Comparison with the C of `e5cb7a9b` | 1,798 of 2,331 jobs identical; 533 differ, 47 of them outside `#line`, all in six fixtures |

| RD-04 criterion | Evidence |
|---|---|
| 1 crates | the four manifests, `forbid(unsafe_code)`, `backend_boundary_spec_test.rs` |
| 2 C text only in the printer | `typed_c_source_spec_test.rs`; the six other uses of `format!` are listed in 03-03 §4 |
| 3 identical until the switch | the comparisons of phases 1 to 7; "Changes and their differences" for phase 8 |
| 4 printer tests | `typed_c_tree_spec_test.rs`, the unit tests of `ctree/print`, ST-05b, ST-23, ST-25 |
| 5 #198 | ST-09 on the host and on m68k GCC |
| 6 benchmarks, `make verify` | 9.1.1 and the table above |
| 7 issues | #45 closed; ASM-WS3-008 on #50; the triage of 9.1.2 |
| 8 security | the escaping tests of criterion 4; `Cargo.lock` gains `clc-ir` only, no external crate |

## Owner rulings of 2026-12-23

- **#378 (AR-55):** `path_reaches` has no exception any more. Six shapes the old compiler accepted are rejected (`E10212`, or `E10219` behind a struct), and the exported calls still run. #387 filed: a function value by its full path beside such an enum fails the C build, on the baseline too.
- **#379 (AR-56):** one sentence in chapter 10; `should_accept_two_modules_that_measure_types_of_each_other` pins it. A module reached only through the type of a value stays a documented limitation: the initializer writes none of its names.

## Older defects fixed by ruling (AR-57)

- **#389, a double free in safe code:** an arm that builds an array in place stored element by element into the destination while the save still held the same values; an element that is chosen, called for or moved in releases what it replaces, and the save released it again. The destination is emptied after the save. `should_release_the_old_elements_once_when_an_arm_builds_the_array` has five shapes; the first aborts on the old compiler. All 14 probe programs of the review are clean or rejected (`E10034`). The comparison set is unchanged, so the baseline stays `14535a6e`.
- **#397, a place lowered as a value:** wider than reported, all of it new since v1.5.0 and in no release. The per-path lowering made a temporary of an element that an address or a view names, so a write through it went into the copy. Four symptoms: `c ? &a[i] : …` gave the address of a copy; `slice(m[i], …)` and a lent row wrote into a copy, or read freed memory when the row held strings; the array a conditional chose was copied before it was lent; and `c ? &m[i][0] : …` had no bounds check. The operand of an address and the source of a view now stay the place they name, with their indexes checked and evaluated once, in order. `lent_places_spec_test` (5 tests) covers them; no test had taken a view of a row chosen at run time. 30 suites under AddressSanitizer pass (1,077 tests; the deepest complement chain needed a second run alone, it hit its 10 s limit on the loaded machine). The comparison set is unchanged.
- **#390, a field read straight from a struct literal:** wider than reported; ordinary code is hit too, and v1.5.0 has it. Building the literal moves its fields in, and a conditional arm that read one field from it inline left the moved values in the variables they came from, so both were released. The check that decides whether the literal needs a temporary asked only whether *another* field owns, and took a type parameter as one that does not. A literal that owns, or may own at an instance, is now always bound, so it releases what is not taken. The leak through an element chosen at run time (new since `45e78a08`) and the one behind `&&` had the same question in two other places. 61 probe programs, generic and concrete, are clean on `develop`; 14 of them aborted before. `should_move_one_field_out_of_a_struct_literal_and_release_the_others_once` has six shapes in both forms. The comparison set is unchanged.
