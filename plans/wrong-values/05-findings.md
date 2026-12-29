# Findings: Wrong values and memory errors

> **Parent**: [Index](00-index.md)
> **CodeOps Artifact Schema**: 1

Red records, baselines, changed comparison jobs, review rulings and the acceptance matrix are recorded here during execution.

## Phase 1: Generator and baselines

### Red record of ST-01 to ST-04 (task 1.1.2)

Run on `8c242ae0` before `model.py`, `values.py` and `packs.py` existed: `ModuleNotFoundError: No module named 'model'`, 1 error. The expected lines were written from the rules of the specification, not from a run.

### Changes to the design (task 1.2)

- A pack whose build or run fails is halved until single functions remain; a pack with only wrong outputs is judged at once.
- The model has a production that changes `x` inside an expression (`++x`, `x++`) and one that changes `p` (`upP(borrow p)`), so reads beside a change are generated too.
- Views that a variable keeps are generated in the five forms the language accepts. A view of an existing string names `t`, which nothing stores to, because of #124.
- ST-02 was run on Python 3.14.4 and 3.11.2: the same digest over 400 functions.

### What 8,000 functions find (task 1.2.4)

Seeds 0 to 7,999 of the family `values`, 200 packs of 40, AddressSanitizer, UndefinedBehaviorSanitizer and leaks. ST-01 to ST-04 are green; 58 tests of the fuzzer pass.

| Compiler | Sanitizer | Wrong output | C does not build | Total | Time |
|---|---|---|---|---|---|
| v1.5.0 | 234 | 60 | 25 | 319 | 16 min |
| `develop` at `8c242ae0` | 1,013 | 71 | 0 | 1,084 | 37 min |
| Combined prototypes | 81 | 1 | 0 | 82 | 6 min; 8 of the packs also on m68k, with no other result |
| Combined prototypes, debug build | 81 | 1 | 0 | 82 | 11 min; 114 functions not judged because of `nested effect` (T-15.3) |

- The shortest failures of `develop` are all views of an element of a fixed array (#372), then the order in literals (#420).
- The 81 of the prototypes are ST-29, the use after free their order rule adds. The 1 is ST-18, a new shape of #421.
- The first run also rejected 3 functions because the generator named a variable `u8`. The generator is corrected, and the 3 are not in the table.
- A run reports how many functions it did not judge because of an allowed stop (`not-judged`).

### Compile time before the first fix (task 1.3.3)

`make bench-compile` on `ea41a0a8`, whose compiler is that of `8c242ae0`; release `clc`, median of 5 runs in ms and the largest memory in MB.

| Workload | Time | Memory |
|---|---|---|
| `benchmark/calibration` | 5.9 | 17 |
| `benchmark/container` | 13.0 | 17 |
| `benchmark/local-table` | 8.6 | 17 |
| `benchmark/lookup` | 67.7 | 17 |
| `benchmark/matrix` | 8.6 | 17 |
| `benchmark/moves` | 9.1 | 17 |
| `benchmark/sieve` | 13.9 | 17 |
| `benchmark/strings` | 9.0 | 17 |
| `benchmark/text-scan` | 10.1 | 17 |
| `corpus` | 553.6 | 17 |
| `generated/calls-4000` | 357.0 | 81 |
| `generated/deep-chain-5000` | 290.3 | 38 |
| `generated/deep-chain-reversed-5000` | 282.4 | 38 |
| `generated/deep-diamond-20` | 9.3 | 18 |
| `generated/deep-ring-5000` | 406.0 | 59 |
| `generated/deep-tree-2` | 5.0 | 18 |
| `generated/deep-wrapped-64` | 573.6 | 23 |
| `generated/functions-1000` | 98.8 | 34 |
| `generated/functions-2000` | 188.0 | 60 |
| `generated/functions-4000` | 380.2 | 110 |
| `generated/functions-8000` | 763.3 | 212 |
| `generated/locals-4000` | 519.1 | 69 |
| `generated/mixed-4000` | 1147.4 | 184 |
| `generated/statements-4000` | 149.3 | 47 |
| `real/boing` | 38.6 | 17 |
| `real/exec-demo` | 45.4 | 17 |
| `real/gui` | 41.6 | 17 |
| `real/imageviewer` | 92.7 | 21 |
| `real/services` | 15.0 | 17 |
| `real/workbench` | 38.4 | 17 |

### Benchmarks before the first fix (task 1.3.3)

`make bench` on the same commit: instructions under `vamos` without the start of the program, code size in bytes with GCC and vbcc.

| Program | Instructions | GCC text | vbcc text |
|---|---|---|---|
| `container` | 64,825 | 7,188 | 85,240 |
| `local-table` | 2,828 | 7,700 | 85,756 |
| `lookup` | 8,684 | 23,016 | 100,024 |
| `matrix` | 9,278 | 6,724 | 88,056 |
| `moves` | 44,543 | 6,812 | 84,240 |
| `sieve` | 1,040,000 | 6,944 | 92,088 |
| `strings` | 995,912 | 7,104 | 84,124 |
| `text-scan` | 375,212 | 7,260 | 84,876 |

### Review of the generator's tooling (task 1.3.4)

Correctness review: no critical finding, 3 major, 6 minor. All nine are fixed.

| # | Severity | Finding | Fix |
|---|---|---|---|
| RV-001 | major | A failure that only the whole pack shows was dropped, and the run ended with 0 | Reported as a finding of the pack |
| RV-002 | major | A program that prints bytes that are no text ended the run without a report | Such bytes are shown escaped and compared; an error of the tool is a finding of its pack |
| RV-003 | major | Most of the judging had no test | A fake compiler plants one defect at a time: 12 cases on the host, 2 on the target; 16 mutations of the tool are all noticed |
| RV-004 | minor | The probe of `asan-defaults.sh` did not go through the wrapper | It is built with the finished wrapper |
| RV-005 | minor | A run that judges nothing ended with 0 | It fails; counts must be at least 1 |
| RV-006 | minor | Reports did not name the leg; `vamos` leak lines were ignored | Both fixed; the summary counts the m68k packs |
| RV-007 | minor | Text outside the known sections was ignored | The whole output is compared too |
| RV-008 | minor | `FUZZ_MODEL_ARGS` replaced the defaults | It is added to them |
| RV-009 | minor | `drop-helpers` under `verify` had no test | Test added |

RV-005 changed the input of ST-04: its fake compiler now stops on one of two functions, because a run in which every function stops is a failure. What ST-04 expects is the same.

### Review of the model (task 1.3.4)

Semantics review, against chapters 3 to 6, 8 and 16: no production predicts a wrong value. Every production of the first version was generated and run.

| # | Severity | Finding | Result |
|---|---|---|---|
| M1 | major | Views kept past their statement contradict "temporaries drop at the statement end" | No change: an earlier ruling says that a value captured by a local or literal belongs to a generated owner with the scope of that local. The comment in `values.py` now says so |
| M2 | major | The same as RV-001 | Fixed there |
| M3 | major | `continue` and exits from inner blocks were hardly tested | `break`, `continue` and `return` stand in any block of a loop or `switch`, also below `defer` |
| M4 | major | Order of fields, of placeholders and of an index before the stored value could not be seen | Fields in either order, two placeholders, an index that prints |
| M5 | major | Ten broken rules passed the tests | Hand-computed tests; 19 mutations of the rules are all noticed |
| m1 | minor | Python integers do not wrap | A value past 32 bits is an error of the model |
| m2 | minor | No moves of named variables; only `x +=` | Moves on one path or on all with a store after them; `p.n +=`, `z[i] +=`. A writable lend of a copied value comes with the family `arrays`, traps with ST-17 and `division` |

The numbers of task 1.2.4 are those of the first version: the same seed now names another function.

### What the check for returned stack frames found (task 1.3.2)

`make asan` with the new option fails one specification test, `should_keep_a_view_array_element_alias_memory_clean`. The leak is real, also in v1.5.0; the stack held a stale pointer that hid it. Filed as #424; the owner ruled that the program is rejected (AR-34), so the test fails until phase 3. All other tests of the three runs pass with the option.

### The time of the sanitizer runs

The owner asked for faster tests. Half of both runs was one suite that also builds each program for the Amiga and emulates it, which a sanitizer cannot see and `make check` repeats. The runners now hide the Amiga tools and run as many tests at a time as there are processors; no test file changed.

| Run | Before | After | Tests | Failures |
|---|---|---|---|---|
| `make asan` | 1,854 s | 528 s | 2,552, the same names | the one of #424, both times |
| `make ubsan` | 1,289 s | 282 s | 1,087, the same names | none |
| `make drop-helpers` | 316 s | not changed | | none |

Other projects used the machine during all runs (load 9 before, 12 to 16 after).

### Gate of phase 1 (task 1.3.4)

`make gate BASE=8c242ae0` selects `check`, `ubsan`, `asan` and `drop-helpers`.

| Leg | Result |
|---|---|
| `check` | 2,002 s; all workspace tests and the Windows check pass. `fuzz-test` failed on a helper that an edit of the tests had removed (committed in `d2900b04` after a run of only part of the suite); restored, then `fuzz-test` (77), `fuzz-smoke`, `gate-test` and `emission-diff-test` pass |
| `ubsan`, `drop-helpers` | pass |
| `asan` | the one failure of #424, expected until phase 3 |

`make check` runs the short tool suites first now, so such a mistake shows before the workspace tests.

## Phase 2: Skipped operands

### Red record of ST-10 to ST-18 (task 2.1.2)

Run on `576095a1`: all 9 tests of `skipped_operands_spec_test.rs` fail, each for the reason it names: the skipped calls print (`mkP 2`, `own 1`, `BAD`), the generic argument leaks, and three programs with a value in a loop condition stop a debug compiler with `missing drop`.

### Causes and fixes (tasks 2.2.1 to 2.2.5)

| Issue | Cause | Fix |
|---|---|---|
| #421 | `len` of a part of a call bound the call's result at once | deferred when the operand may be skipped (`lower/value.rs`) |
| #421 | a returned `&&` or `\|\|` got a branch only when its right side owned nothing | every right side that needs a statement gets a branch (`lower/sequence.rs`) |
| #421, ST-18 | `own_ownerless_arm` ran a deferred value of an arm at once; added in `45e78a08` | the value stays deferred, as in v1.5.0 (`lower/view_arms.rs`) |
| #371 | the loop's shape was put on the loop head although the condition had branched | it belongs to the block the condition ends in; the temporaries of a condition belong to the scope around the loop (`loops.rs`, `loops/shape.rs`) |
| #391 | a `take` argument of a type parameter's type counted as copyable | every operand that may be skipped is deferred, whatever its type (`lower/materialize.rs`) |
| #312 | the conditional field of an arm was settled when the arm was lowered | only when the arm has a block (`lower/discards.rs`) |
| none, found by the guard | a conditional of fixed arrays whose element is read was stored at once: `g && (c ? [f(1), f(2)] : [3, 4])[0] > 0` | deferred like an array literal (`lower/reads.rs`) |

The guard is a `debug_assert!` in `emit`: a statement written while an operand that may be skipped is lowered stops a debug compiler. The full suite tripped it once, on the last row, which no test had seen because its calls print nothing.

### Hardening (task 2.3)

- The matrix of ST-17 has 8 effects, 17 conditions that skip them and 17 places. It uses arrays, conditionals of arrays, struct literals, arguments, templates and indexes since the guard found the last row.
- Each fix was taken out on its own: at least one test fails without it, and for four of the six files the guard fires too.
- Comparison jobs: 2,331 identical, 0 changed.
- Generator: 7,916 functions without a view of a borrowed array's element (#372), debug compiler: none fails because of a skipped operand, the guard never fires. 96 leaks and 15 wrong orders belong to phase 3; 23 stops with `nested effect` to T-15.3. The generator makes conditionals of number arrays now.

### Reviews (task 2.3.4)

Three reviews of `b9cb4a09`: correctness, memory safety, emitted C. None found a leak, double free or use after free that the commit causes. The emission review found one wrong value that it did cause, and the memory review one loop that no longer ended.

| Finding | Severity | Since | Result |
|---|---|---|---|
| `len(mk().a[i])` in a skipped operand reads element 0 | critical | this phase | fixed with #425 |
| Reading a part of an owned element behind `&&`, `\|\|`, `? :` or in a `return` moves the element out, and a variable index moves element 0: `return i < 0 ? 0 : i32(len(names[i]));` (#425) | critical | after v1.5.0 | fixed: `materialize_check_result` copies what is read from its place and leaves it there |
| `len(c ? a[0] : s)` moves the chosen place | critical | after v1.5.0 | fixed with #425 |
| A loop in a loop or an `if` in `defer` never ends | major | v1.5.0 | fixed: the end of a deferred copy jumps past the pieces printed after it |
| Under `len` in a loop condition both arms run | major | v1.5.0 | fixed |
| The matrix could not see updates in a `return`; no test of the guard | minor | | the place `return` checks its own variable; taking out a fix makes the guard fire in four files |
| Debug stops with `missing drop` at `continue` and `break` | minor | after v1.5.0 | added to #384, T-15.3 |
| #426, #428, #430, and the arm of #423 | critical to minor | after v1.5.0 | phase 3 |
| #427, #429 | major | v1.5.0 | phase 3 |
| #431 (false `E10021`), #432 (vbcc warning), #433 (`#line`) | minor | #432 after v1.5.0 | T-15.3 |

A second safety net: the verifier reports `invalid move` for a move out of an element whose index the place does not know, because its C would empty element zero.

The tests now have 14 cases. The new ones read an element in 15 ways under 7 conditions, in 13 ways in 10 kinds of statement, and choose between places in 9 ways in 11 positions. The generator reads elements at computed indexes and lengths of choices between places since then: 5,308 functions, no emptied value.

### Gate of phase 2 (task 2.3.4)

`make gate BASE=576095a1` selects `check`, `ubsan` and `asan`; run on `1bdb226c`.

| Leg | Result |
|---|---|
| `check` | passes, 2,013 s. A first run on `b9cb4a09`, beside three reviews, failed one test on its limit of 10 s CPU time (`should_record_the_boxed_elements_of_a_long_ring_in_linear_time`); it passes on the quiet machine |
| `ubsan` | passes, 214 s |
| `asan` | 361 s; the one failure of #424, expected until phase 3 |

Closed: #312, #371, #391, #421, #425.

## Phase 3: Order, views, roots

### Red record of ST-20 to ST-29 (task 3.1.2)

On `3a2cd17d`, 13 of the 14 cases failed for the reason they were written for. The `slice` program did not compile because of a mistake in the program; it was corrected and then failed for its own reason. Five cases were added while the phase went on, each from a program that failed on `3a2cd17d` or on the work in progress: `should_run_a_chosen_array_before_the_next_field`, `should_read_an_element_of_a_chosen_array_where_it_is`, `should_run_what_a_constant_length_measures`, `should_return_what_a_part_of_a_chosen_value_gives`, `should_run_an_array_literal_arm_on_its_path`.

### Causes and fixes (tasks 3.2.1 to 3.2.6)

| Issue | Cause | Fix |
|---|---|---|
| #372 | a `return` stored the element in a temporary of the element's own type, which moves it | the temporary has the type of the returned view (`purify_returned` in `lower/sequence.rs`) |
| #420, #331 | a list of shapes said which operands of a literal settle early; the rest stayed in the literal and ran after later ones | one rule for every operand: what has an effect is stored before the next operand is lowered (`settle_literal_operand` in `lower/pins.rs`); 330 lines of shape tests are gone |
| #428, #341 | the index, or the bounds of `slice`, was stored while the base was still waiting | the base settles first, also when it is a choice between new arrays |
| AR-12 | a loop condition had no order of its own | operands settle into the loop head when one with an effect stands before one that makes a value (`loop_condition_needs_order`) |
| AR-19, AR-20 | an array was read when the literal was stored; a `volatile` fill was read once per element | the array is copied if a later operand can change it; the fill is stored once |
| #422, #423, #426, #430 | a new value in an arm had no owner when only a part, or the length, was used | the arm that makes a value gets a temporary the statement releases, a variable stays where it is (`settle_chosen_read` in `lower/cfg_checks.rs`) |
| #429 | the check did not see that a part of a chosen variable moves into an array literal | the literal's elements use the same list of moved places as a `let` |
| #427 | a chosen literal was still to be made when the loop read its elements | it is stored before the loop |
| #424 | the view's value had no owner because the target is an element alias | the value ends with the round, and the store is `E10030` (AR-34) |

### What the wider generator found

The generator could not choose between arrays, read a part of a chosen variable, measure a new array, or build a struct of views. Since it can, it found:

| Finding | Since | Result |
|---|---|---|
| `lend((c ? a : b)[0])` empties the chosen array, and a later use is refused (#434) | v1.5.0 | fixed: the element is read in the chosen array. One implementation test asserted the refusal, no specification test did |
| An array of `str` that a condition chooses, as a field, ran after the next field | work in progress | fixed; a pinned C text showed it first |
| `while (len(new value) == 2)` ran nothing, or leaked | work in progress | fixed |
| A pure operand of a constant `len` left an unused variable in the C (#436); a discarded conditional of arrays did too, and vbcc warned (#432) | v1.5.0; after v1.5.0 | fixed in the backend |
| A struct literal with an array of views of a local is refused as an argument (#437) | v1.5.0 | T-15.3 |
| An element move out of a conditional of new arrays is accepted (#435; a row of #150 names it) | v1.5.0 | `E10026` (AR-35) |

The run of task 3.3.3 (seeds 800,000 to 819,999, 240 of them also on m68k) has no finding. The matrix of 641 pairs of arms in 15 positions, which the memory review of phase 2 wrote, is clean: 641 of 641, against 567 at the start of the hardening. `make check` runs 2,000 functions with the debug compiler, which takes about a minute.

The first gate failed on that run: 1,000 of the 2,000 functions had only been checked with the release compiler, which has no verifier. The debug compiler stopped with `invalid move` at a discarded literal with a chosen array in it, `W { v: c ? mkV(1) : ["a", "b"], n: z[1] };`. The C was right; the verifier did not expect a destination when the literal owns nothing. The same literal without views left an unused variable in the C, which the strict build refuses (v1.5.0 does not). Both are fixed, and 10,000 functions pass with the debug compiler; it cannot judge 38 of them because of #374 and #416.

A copy out of a `volatile` array failed the strict build in every form (a row of #150). The rule for AR-19 made one more program do so, which a specification test showed, so the backend copies such an array element by element now and the row is gone.

### Programs that check more than their tests do

`build/tmp/wv/allp.py` takes the 5,293 complete programs out of the test sources, builds each with the compiler of phase 2 and with the new one, runs both under ASan and UBSan with leak detection, and compares the results. It found one double free that only a pinned C text had shown (`Holder { row: c ? a.row : mkBox().row, tag: 2 }`). Three programs differ at the end, each on purpose: `built_literal_nested_arrays` runs in source order, the program of #424 is refused, and one that #434 refused runs.

### Changed comparison jobs (task 3.3.4)

41 of 2,331 jobs change, all of five fixtures. No program of `spec/`, `examples/` or `benchmarks/` changes.

| Fixture | Jobs | Change |
|---|---|---|
| `deep_array_drops`, `text_array_drops` | 9, 7 | a call fills the temporary the literal takes over directly; 106 lines become 11, and 173 become 25 |
| `owned_chains` | 9 | nested literals are stored field by field in place, without temporaries of their own |
| `null_conditionals`, `null_text_and_boxes` | 9, 7 | fewer temporaries for conditions, so the numbers of the others change |

### Tests that changed (AR-05, AR-20, AR-33, AR-34)

One specification test: `should_keep_a_view_array_element_alias_memory_clean` is `should_refuse_a_view_of_a_new_value_stored_through_an_element_alias` (AR-34). The two entries of `KNOWN_DEVIATIONS` are gone, so both programs are held to the output the language gives. 23 implementation tests pin new C text, each compared line by line with the old: other numbers of temporaries, a copy less, `a.v` in the arms instead of `(c ? a : b).v`, and for AR-20 one read of the `volatile` value. Four fixtures of the verifier's tests build the literal that a temporary takes over in the way the compiler does now.

### Reviews (task 3.3.6)

Four read-only reviews looked at `3a2cd17d..de20ad6c`: semantics, correctness, memory safety and emission. All four said the phase was not clean, and they were right: it had added wrong values of its own. The generator had not found them, because it did not build the shapes. The fixes follow the phase commits in one commit of their own.

New in this phase, or wrongly described by it:

| Finding | Severity | Result |
|---|---|---|
| Checks of an operand vanished in a loop condition that runs in order (`while (ni(1) + a[i] + …)`) | critical | fixed: an operand that is stored brings its checks (`pin_update_value`); an operand that can stop the program counts as one that needs an order |
| `lend((c ? mk() : q).a[at(1)])` emptied `q.a`; with a lent `q` the caller read freed memory | critical | fixed: a part of a choice with a variable in it is read in place (`reads_from_a_chosen_place`) |
| A view of a part of a new value in a literal, `[view(mk().s), view(s)]`, or of a mixed choice, was accepted and dangled | critical | `E10030`: what a stored view reads is noted for every temporary (`note_carried_owners`) |
| A row or an array field of a chosen variable moved without a judgement, and `[(c ? m : w)[i]]` was freed twice | critical | the move is judged like a field; the row moves out of the arm that ran. moving a chosen row out of a variable is `E10026` since the ruling of AR-35 |
| An array that is a part of a call's result ran after the next operand (`N { v: mk(k).v, n: ++k }`) | critical | fixed in `settle_literal_operand` |
| `slice` of a chosen array ran its bounds first, or emptied the variable | critical | fixed: the source settles first and is lent (`settle_view_source`) |
| A writable lend of a chosen place took no loan of the arms | critical | `E10032`, as for the variable (`lent_targets`) |
| The condition of a choice was read again after a later operand (`f(flag ? a : b, turn())`) | major | stored when an arm is a variable; a choice between new values needs no copy |
| A chosen or read array in a literal that may be skipped, returned or tested by a loop was read too late | major | copied where it stands, on the path that runs (`freeze_literal_operand`) |
| A call in an ordered loop condition leaked its value in every round | major | the value gets its owner when the operand is stored |
| `c ? a : v` with a `volatile` array still failed the strict build | major | the arms copy element by element too; the changelog said so before it was true |
| A debug compiler stopped at `(c ? p : q).n` after `p.s` moved | major | the read stands in the arms |
| An array copy that a quiet call cannot reach | minor | kept: the compiler does not know what a call changes. GCC removes the copy, vbcc pays 83 to 166 instructions for 256 bytes. For the speed batch |

Older, found on the way:

| Finding | Since | Result |
|---|---|---|
| `p = T { a: [mk()], n: i32(len(p.a[0])) }` read freed memory | after v1.5.0 | fixed: the number is computed before the target is released |
| `if (g) { v = c ? view(mk()) : "k"; }` read freed memory after the block | after v1.5.0 (v1.5.0: `E10030`) | accepted now; the owner lives as long as `v`. In a loop it stays `E10030` |
| The same in a `defer` block, also without a choice | v1.5.0 | `E10030` |
| `c ? view(same(mk())) : view(same(take s))` freed twice | v1.5.0 | fixed |
| `slice([mk(), mk()], 0, 2)` failed the C build | v1.5.0 | fixed |
| `[(c ? p : q).numbers, …]` failed the C build; `c ? b : m[i];` left an unused index | v1.5.0; after v1.5.0 | fixed |
| The verifier did not follow a condition that stands in a temporary and stopped at right programs in loops | after v1.5.0 | fixed in `verify/reads.rs` |
| A read-only parameter can be lent for writing | v1.5.0 | `E10024` (AR-38, #438) |
| A value moved in both arms is refused | v1.5.0 | #439, T-15.3 |
| vbcc `-O2` reads zero from an array of views that a call returned | v1.5.0 | #440: a vbcc defect that our C triggers |
| An array field of a nested choice with a call arm fails the C build | v1.5.0 | #441 |
| A debug compiler stops at a discarded nested choice of struct arrays | after v1.5.0 | #442 |
| `let v: str = view(mk().s);` is `E10030` | after v1.5.0 | #443: safe, but v1.5.0 accepted it; fixed after the second review |

### Second review (task 3.3.6)

A correctness review of the fixes found no new wrong value in them, but places the fixes had not reached. All are repaired:

| Finding | Since | Fix |
|---|---|---|
| In a literal that may be skipped, `[a[k], b[++k]]` checked `a[1]` and read `a[2]`; `[flag ? a : b, ns(turn())]` moved the other string | after v1.5.0 | `freeze_literal_operand` stores the index and the condition of what a literal views, and moves what it takes |
| `c && f(flag ? x : y, turn())` read `flag` after `turn()` when `x` and `y` are arrays of numbers | v1.5.0 | the condition is stored; an array of the module is copied, because a call may change it |
| A debug compiler stopped at `let v: i32 = pick(yes() ? a : b, turn());` in a module | after v1.5.0 | the record of the initializer's order knows arrays and literals that are stored |
| `clear(borrow slice(c ? x : y, 0, 2))` skipped the checks of a writable lend | v1.5.0 | `lent_targets` looks through calls that return a view |
| A writable `slice` beside a live view of the same array | v1.5.0 | #445, T-15.4 |

A memory-safety audit of the same range found one new use after free and older ones:

| Finding | Severity | Since | Result |
|---|---|---|---|
| A view kept over the rounds of a loop was accepted when a literal in the loop chose a new value | critical | the fixes | fixed: the first pass over a loop makes the same owners as the second, because the loans name them |
| `V { v: [c ? view(mk().a[1]) : "x"], … }` dangled | critical | phase 3 | fixed: the root of a chain is looked for below every field and index |
| A struct that keeps a view of a part of a new value, `keep(view(mk().s))`, dangled | critical | after v1.5.0 | fixed at the root, with #443: when a statement hands a view onward, what it reads through a field gets an owner like what it reads whole. What still ends with the statement is `E10030` |
| The same struct stored by a `defer` block | critical | v1.5.0 | `E10030` |
| `show(c ? null : o.s)` emptied `o.s` | critical | v1.5.0 | fixed |
| The compiler panicked on two stores of views in a loop | major | v1.5.0; one of them after it | `E10030` |
| `[view(q), gone(take q)]` is accepted and dangles | critical | after v1.5.0; v1.5.0 showed an empty string | comment on #307, T-15.4 |
| `xs.push(view(mk(i)))` in a loop; a struct with a view of an earlier round | critical | v1.5.0 | comment on #370, T-15.4 |
| The compiler hangs on `z = V { v: [c ? "k" : view(mk()), z.v[0]], n: 1 }` in a loop | major | after v1.5.0 | #446 |
| A nested literal in an arm leaked the value its view reads | major | v1.5.0 | fixed |
| `V { s: …, v: [view(mk().s)] }` with an owned field, chosen by a condition, dangled | critical | phase 3 | fixed: a value that a literal takes over notes what its views read |
| In a literal arm the owners of views were made before earlier calls ran | major | v1.5.0 | fixed (`own_positions` in `lower/view_arms.rs`) |
| Compile time doubles with every nested `defer` | minor | v1.5.0 | comment on #386 |

The auditor's generator writes functions about how long a stored view's owner lives, with an interpreter as the model. On the state it audited, 12 of its first 800 functions read freed memory. Nearly all held `view(same(mk()))`: the result of a call that takes its argument was a statement temporary. When a statement hands a view onward, such a result is a kept owner now, and a view read from a struct that a call returned is traced to the call's arguments. The first form of that rule was too wide. It also kept what a statement makes that stores a handle, not a view (`let r: Tok = look(TP { … });`), so values were released at the end of the function instead of the end of the statement, and a choice that a generic function lends was released twice. Seven specification tests failed; they were right. The rule now asks whether what is stored can hold a view that ends (`statement_stores_view` in `statement_owners.rs`), and all of them pass unchanged.

For some hours the rule also kept new arrays, and three older expectations of `E10030` were changed to fit: two unit tests and one case of this phase. The full run then failed on the specification test that says a new array ends with its statement. The rule was corrected and the expectations are back as they were.

With the narrower rule the generator ran over 3,500 functions, and a small reducer cut each failure down to one or two statements. What that found:

| Finding | Severity | Since | Result |
|---|---|---|---|
| `c ? f((d ? q : view(q)), v) : …` emptied `q`, which the call only reads | critical | phases 1 and 2 | fixed: an arm of a stored view lends its value |
| `view((c ? mk() : other()))`, `keep((c ? view(mk().s) : mk2()))` | critical or refused | v1.5.0 | accepted; the new value gets a kept owner on its path |
| A stored view of an element of a new array, behind a condition or a call | critical | v1.5.0 | `E10030`, as without them |
| A view read through a struct or a view variable that a call hands on, `v = pair(l.v[0], l.v[1]).v[1]` out of a block | critical | v1.5.0 | accepted, or `E10030` |
| A stored view in a `defer` block that reads a value the block makes | critical | v1.5.0 | `E10030`, which also settles #121 |
| The same into an element, when a condition chooses a part of a call's result: a second record of the element's loans replaced the first | critical | v1.5.0 | `E10030` (#447) |
| The debug compiler stopped with "read after move" at `let l: str = c ? z.v[0] : mk();` in a loop | minor, debug only | after v1.5.0 | fixed: the verifier follows the side of a condition it already knows, also through a copy, and checks the other side only when no path reaches it |

Accepted of the 3,500 functions, each compiled alone with a limit of six seconds:

| Compiler | accepted | refused | no answer in time |
|---|---|---|---|
| v1.5.0 | 1,401 | 1,866 | 233 |
| before these fixes (`ab64f52c`) | 1,482 | 2,002 | 16 |
| now | 1,552 | 1,930 | 18 |

Of the programs v1.5.0 accepted, 52 ran right and are refused now. Twelve were reduced: nine store a struct with a view of a value that ends with the statement or the `defer` block and never read it, one hands such a view on after the block, and two pass it through a call whose result the check cannot tell apart (`w = pair(pair(own(1), mk()[1]).v[1], "k").v[1];`).

What is left are three programs with a view and a `take` of one value in one expression (#307), one with a struct kept over the rounds of a loop (#370), three on which the compiler does not end (#446) and one false alarm of the debug verifier.

The random run after these fixes found that a constant `len` ran nothing of its operand's operators (`len([a() + b()])`, v1.5.0 too). The calls and updates in them run now. An operator that only reads is folded away with its check, as two older specification tests demand.

Of the 134 assertions in `operand_order_edges_spec_test.rs` at the time of the first review, 74 fail with the compiler before the fixes, at least one in every test.

### Rulings on #435 and #438 (AR-35, AR-38)

The owner left both to the best option. The first version of each rule was wider and was measured before it was kept: over the 5,469 programs in the tests and 311 `.clo` files of the specification, examples, benchmarks and fuzzer. Refusing the lend of a handle broke four tests, among them an approved Amiga program (`func run(screen: Screen)`), and refusing an element of a literal broke four specification tests. Both parts were dropped. A third part came out of the matrix of chosen values: `xs.get(i)` on a read-only `Array`, which no program of the tree has, was refused; it is accepted. What remains changes three of the 5,469 programs, the ones #435 names and the pin of their C, and none of the 311.

### About the probes

Not every probe of the reviewers was right. Scalars are copied in every mode (chapter 3), so `flip(borrow d)` does not change `d`; one probe expected `a` where it prints `b`; and about a dozen use forms the language refuses, such as a template inside a template.

`operand_order_edges_spec_test.rs` holds the programs in 14 cases; their output was worked out from the specification, not copied from a run. The generator has the missing shapes since then: numbers that change inside an expression, rows of arrays, structs with an array of numbers, `slice`, a struct that reads the one it replaces, and a view that a block stores for later. That is how it found the double free, the verifier's gap and the `slice` of a literal above.

The fixes were checked like the phase itself, and that found four mistakes in them before the commit: a view stored through a raw pointer from a block was accepted (four specification tests), `slice` of an array field of a chosen struct wrote into a copy (a test of phase 2), a chosen array in a skipped array literal was read too late, and the elements of a new array in `slice(c ? [x, a[i]] : …)` lost their checks. The last one shows a gap: the generator builds no program that stops at a check. `should_check_the_elements_of_a_new_array_in_every_position` covers 18 positions with three kinds of check instead.

### Gate of phase 3 (task 3.3.6)

`make gate BASE=3a2cd17d` selects five legs; run on 2026-12-27 on the state of `c0cb983e`, on a machine with a load of 12 to 19.

| Leg | Result |
|---|---|
| `check` | The first run stopped after 2,193 s at `should_empty_the_element_that_moved`, a test of this phase that moved an element out of a chosen array, which AR-35 refuses now. The test uses a legal move since then. All suites were run again without stopping at a failure: 228 groups pass. The remaining parts passed on their own: `cargo check` for Windows, `fuzz-smoke`, `fuzz-model-smoke`, `spec/check.sh` |
| `ubsan` | passes, 311 s |
| `asan` | passes, 574 s |
| `corpus-amiga` | passes, 25 s |
| `differential` | passes, 11 s |
| emission comparison with `3a2cd17d` | 41 of 2,331 jobs differ, all in the five fixtures named above; no panic |
| random functions | 10,000 with the debug compiler, no finding |
| chosen values | 641 cases with 9,615 functions, all right. Two earlier runs of this matrix had tested nothing, because the compiler was named without its path |
| programs of the tests | 5,294 against the compiler before the phase: the three expected differences and the program that AR-35 refuses |

Closed: #121, #331, #341, #372, #420, #422, #423, #424, #426 to #430, #432, #434, #435, #436, #438, #443, #447.

## Phase 4: Stores through pointers, captures

### Red record of ST-30 to ST-37 (task 4.1.2)

`pointer_stores_spec_test.rs` on `6e120437`: all 7 tests fail. ST-30 and ST-31 free the field the callee replaced a second time; ST-32 frees what moved out of the destination; ST-33 empties a value stored into itself; ST-34 and ST-35 do not build as C; ST-36 is accepted. Two programs of the first draft were wrong and were corrected: `[p[1], p[0]]` is `E10026` in every version, and a capturing lambda needs a generic parameter.

The two seeded plans of ST-37 passed the verifier before the phase: it asked only for a second save when the store named its destination.

### Causes and fixes (tasks 4.2.1 to 4.2.7)

| Issue | Cause | Fix |
|---|---|---|
| #392 | the old value was saved again only for a store through `&name` | `may_modify_stored` in `actions/conditionals.rs`: any call that gets a pointer, a writable lend or a closure, for a destination without a name |
| AR-12 | a function without arguments was taken to change nothing | `calls_with_module_pointer`: a function of the program may use a pointer that a module-level binding can hold; it counts when the destination's address was taken |
| #393 | a move out of `p.x` or `*q` did not count as a move out of the destination | `moves_through_pointer` |
| #395 | only a part read through a pointer was compared with the destination, not a whole `*p` | the comparison covers every value read through a dereference |
| #394 | a returned dereference had no array store | `returns.rs` copies it like a place; the planner releases and empties |
| #396 | `&x` of an array parameter was the address of the C pointer | the parameter's value, cast |
| #373 | a capture list was not a use | `read_borrow_captures` |

The verifier derives the rule on its own (`reaches_unnamed` and `reaches_by_module` in `verify/changes.rs`): a call that can reach the storage needs a second save, and a second save of one storage makes the first one stale, so releasing both is `double release`. Both seeded plans fail without these lines.

The emitted C of all 2,331 comparison jobs is identical to `6e120437`. One implementation test changed: `should_record_a_raw_arm_source_and_ignore_an_unrelated_take` pinned the C of a value that was lost when it was stored into itself; the value stays now, and the test runs the program.


### What the `pointers` family found (tasks 4.3.1 to 4.3.3)

`tools/fuzz/pointers.py` adds pointers to every variable, stores through them, self-stores, literals that take parts of what they replace, and callees that change or read `p` through a lend of the pointee or a module-level pointer. Its unit tests give the expected values by hand.

| Found | In v1.5.0 | Fix |
|---|---|---|
| `p.s = f(v.s)` with `p = &v`: the text is empty when `f` runs | yes | `reached_through_raw`: a destination behind a pointer may be any variable the value names |
| `v.s = f()` and `v[i].s = f()` where `f` reads `v` through a module-level pointer (found by hand after the family pointed at the case; the family now has such callees) | yes; `v.s = c ? f() : …` was right there and wrong on `develop` | `store_value_is_stable` and `element_store_reads_old_value` count such calls |
| `q = Q { p: P { s: c ? … }, a: …, m: len(r.p.s) }` with `r = &q` reads the released text | yes (`11`, not `12`) | `store_value_is_stable` counts reads through a pointer |
| a chosen literal with an array field stored through a pointer | no: debug builds only, "a release in a body names its planned recipe" | the planner builds every such literal in its own storage, as the emitter does |
| a pointer declared in a loop: the verifier took what one round moved out for the next | no: a false alarm since phase 4 | an assigned pointer forgets what was known about its old target |
| `p = c ? rebuild(p) : …` (in `cleanup_shapes_runtime_spec_test`) | no: a false alarm since phase 4 | a named destination counts pointer arguments only through `changes` |
| `r.s = r.s`, `r.xs = r.xs` (#317) and a discarded `W { v: f(), n: len(r.s) }` do not build as strict C | the first two | `unread.rs` does not count a store of a place into itself; the use marker covers lengths and arithmetic |

The third row was found by a new rule of the verifier (`verify/early.rs`): a plan may release the destination before the value is computed only when the value cannot read it, by name, through a pointer or view, or in a function that can use a module-level pointer. The rule has a test that plants the mistake in seven programs. It reports none of the 5,294 programs in the test files and none of the comparison jobs.

Filed, not fixed here: #451 (a capturing lambda called with a chosen array), #452 (`p.s` through a raw parameter or module pointer is refused, `(*p).s` is not).

### Reviews of `6e120437..c8aaad41` (task 4.3.4)

Three independent reviews (correctness, memory safety, emission) agreed: the shapes of the issues were fixed, their neighbours were not. None of the three verdicts was "ready". What they found, with what a table of 130 programs added:

| Finding | In v1.5.0 | Change |
|---|---|---|
| double free: `p[0] = f(p)`, `p.s = f(p)`, `*k.p = f(k)`, `*p = f(arr)`, a pointer from a call, arithmetic or a parameter | yes | one module, `ir/actions/reach.rs`, answers "what else reaches this storage"; the alias analysis over `&name` (about 170 lines) is gone |
| double free in safe code: `a[0] = f(borrow slice(a, 0, 2))` (found by the table) | yes | a writable slice counts as a lend of its array |
| **new in this phase:** `*gp = f()` where `f` changes `gp` stored into the new target; `gp.s = f()` always did | partly | `own/lower/target_pointers.rs` reads the last pointer of a target before the value, when the value may change it (chapter 4 §3) |
| wrong value: `a[i] = f(a[1])` in a `[borrow a]` lambda, an element loop in one, `v.s = f(k.p.s)`, a function that reads a lent variable through the module | yes | the same module: captures, loop elements, lent parameters and pointers at any step count |
| lost value: `p.s = v.s`, `p[0] = v`, `*p = c ? v : …` with `p = &v` | yes | moves compare the addresses whenever the destination is behind a pointer |
| use after free: `f((*p).s, p)` with a `take` parameter | yes | the value moves into a temporary before the call when the callee can reach its place |
| **new in this phase:** the verifier refused `[mk("x"), mk("y")]` for a struct that holds a view | no | a part that is only moved in is not read |
| the verifier refused `Q { a: (*r).a, m: 9 }` in a `return` | no (phase 3) | a release before a store into the same field is the field's |
| a discarded literal with a choice, rows and generic arrays stored into themselves (#317) | partly | the use marker covers the condition; `unread.rs` compares places, not spellings |
| `const REGS: raw T = raw T(0xDFF096)` counted as a pointer into the program | no | a number cast to a pointer names no storage |

The verifier now derives all of this by itself (`verify/storage.rs`, `verify/early.rs`), with one more rule: a store that empties a source which may be its destination compares the addresses first. The planted mistakes cover eighteen programs.

A second round of the same three reviews on `9568ae75` confirmed the answers above and found the next layer. All of it is in the emitted C of v1.5.0 as well, unless noted:

| Finding | Change |
|---|---|
| safe code: `a = [5, w[0]]` with `w` a slice of `a`; `a = [P { s: …, n: i32(vw(a[0].s)[0]) }]` read freed text (`a = [5, f(slice(a, 0, 2))[0]]` was right in v1.5.0) | an array literal that reads through a slice, a view or a pointer is computed first, except for the first value of a local, which the lowering now records (`origins.initializers`) |
| **new in phase 2:** `P { s: (*p).xs[1], n: 1 }` released the element twice | a part behind a pointer moves where it is read |
| `P { s: (*p).s, n: f(p) }` read `s` after `f` had run | the same |
| `x = gp.a[f()]`, `gp.a[f()] = x`, `w[0] = f()` where `f` moves `gp` or `w` | the last pointer or slice of a path is read before the index and before the value (`target_pointers.rs`) |
| `*p = h()` with a lambda parameter `h` that holds `p` | calling a closure counts as handing out a pointer |
| `w[i] = f(p)` with `w` a slice of the array that `p` points into | an element of a slice counts as storage with another name |
| `p.f((*p).s)`, `f((*p).s, borrow *p)`, `f((*p).s, g(p))`, `xs.push(*p)` | a `take` argument leaves its place when anything beside it can reach it |
| `&v.s` did not mark `v` as shared | `root_name` knows a qualified path |
| the verifier refused `[P { s: …, n: i32(len(vw(s))) }]` | only an element or a field selected through a view reads what it names |
| needless saves for `f(borrow slice(ks, 0, 2))` with numbers, `gp.n = i++` | only a slice of owners, and only code, count |

The third and last round, on `c01d5ed4`, found no regression of the round before in ordinary programs, except in the C of volatile and large arrays, and these leftovers:

| Finding | In v1.5.0 | Change |
|---|---|---|
| **new in round 2:** a literal computed first reached a volatile array through `memcpy`, and `[; p.n]` put an array of any size on the stack | no | volatile arrays are written element by element; a fill and the written elements wait in one local each |
| an element taken through a pointer in a guarded operand or an arm was released twice (`c ? id((*p).xs[0]) : …`), since phase 2 | no | `settle_taken_argument` and the fills of guarded operands empty the element where it is read |
| safe code: `r[1][0] = yes() ? plus(r[1][0]) : …` worked on a copy of the row, since 2026-12-21 | no | the bounds check of a row gets its type only |
| safe code: `c ? T { p: P { s: …, n: v.n }, k: bump(borrow v) } : …` read `v.n` last | no | the literal in a literal settles its operands in an arm too |
| safe code: `for (borrow e in r) { e = [9, r[1][0]]; }` read what it had stored | yes | a literal stored into a loop element is computed first when it reads an array that can hold the element |
| a lent array and a raw pointer to it, a captured array and its slice | yes | the same rule covers both |

Each finding has its programs in `storage_order_spec_test.rs` and its shape in the generator. The reviewers' tools after the fixes: 397 of 397 accepted `take` and literal programs right (109 were wrong), 700 self-referring literals without a difference, 1,500 functions without `unsafe` with one stop (#454). Filed: #454; two more shapes on #416.

The reviewers' own tools ran on the result of the second round: 1,214 combinations of targets and values (four differ: they write through `&s` of a lent text, which chapter 3 forbids) and 2,400 random functions (nothing but refusals of invalid programs).

A writable lend is exclusive (chapter 3), so a function that reaches a lent variable through a pointer of the module breaks the caller's promise. It gets the right value anyway: the order costs nothing, because the new value waits in one temporary instead of the old one.

`compiler/tests/pointer_reach_spec_test.rs` and `storage_order_spec_test.rs` hold the programs. The generator's `pointers` family has the new shapes: 400 functions find 28 failures in `c8aaad41` 16 in `9568ae75` and 12 in `c01d5ed4`, and 20,000 find none now. The emitted C of all 2,331 comparison jobs is still identical to `6e120437`. Filed: #453 (`memcpy` of an array onto itself through two pointers).

### Gate of phase 4 (task 4.3.4)

On `498908c0`, base `6e120437`: `make gate` selects `check`, `ubsan`, `asan`, `corpus-amiga` and `differential`; all five pass (2,498 s, 277 s, 542 s, 23 s, 9 s; 27 and 58 sanitizer suites). Three rounds of correctness, memory-safety and emission reviews; the last two reviewers asked for no further round once their programs and tools ran clean, which they do. After the last review the two rules of `9df60a1b` were narrowed, because pinned C showed temporaries that nothing needs; three implementation tests changed on purpose (two number their temporaries differently, one copies a row less), and `should_evaluate_the_duplicable_self_read_into_a_temporary` reads a fill once.

Known limitations read again: the rows of #307, #374, #384, #441, #442, #445 and #446 still hold. New: #450 to #454.

## Phase 5: arrays are copied

Base: `cb06d928` (`q4-clc`).

### Red result (task 5.1.3)

`array_copies_spec_test.rs`: 6 of 9 tests fail on the base for the reason they name (the caller's array changes, or a view of a changed parameter is accepted); the three that pin existing behavior pass (`W10001`, a lend of owners and of a slice, an `ffi` call). The eight corrected tests of AR-07 and AR-33 fail on the base where they expect the caller's values to stay.

### What was built

- `ir/array_params.rs` answers for one body which parameters it changes and which ones a returned view may name. It follows views and pointers through variables, containers, calls and lambdas, without regard to order. Both users ask it: `ir/actions/array_copies.rs` (the plan) and `own/array_views.rs` (`E10030`).
- `ir/actions/array_copies.rs` adds whether the body, or one that it calls, writes memory outside itself. A number in a module variable or in a lent struct is no part of an array and does not count. A lambda that a generic function gets is followed by its type; a function value, an `ffi` function and a hook count as writing.
- `ir/verify/array_copies.rs` derives the need on its own, along each path and in order: `uncopied array`. Four groups of seeded defects.
- Differences from the design: a `slice` of the parameter is no change by itself, only a write through it; a returned text does not name an array without bytes.

AR-09 says "as for a view of any local array". A view of a local is in fact `E10035`; the ruling names `E10030`, so that is what the compiler reports.

### Existing programs

4 of 2,331 comparison jobs differ, all of `examples/amiga/prism.clo`, which copies 7 bytes in one function. Of 5,294 programs in the tests, 8 give another result: the corrected tests, and four implementation tests that filled the caller's array.

### The generator

A third family, `arrays`: a function with a random body gets an array, a pointer to the caller's array, a writable slice of it and a pointer of the module. The base gets 97 of 200 functions wrong; 11,000 functions find nothing now, beside 8 stops on a nested effect (#416). `upZ` of the `values` family takes a slice, so that it still changes its caller's array.

### Cost (task 5.3.2, AR-26 and AR-27)

One call of a function on the 68000 (`vamos`, the shipped GCC flags with `-fno-inline`), in instructions. *Read* uses the caller's array, *copy* writes one element of its copy, *slice* writes the caller's array through a slice.

| Array | Read | Slice | Copy |
|---|---|---|---|
| 16 bytes, `i32` / `u8` | 23 / 22 | 32 / 29 | 33 / 42 |
| 64 bytes | 23 / 22 | 32 / 29 | 46 / 95 |
| 256 bytes | 23 / 22 | 35 / 32 | 101 / 303 |
| 1 KB | 23 / 22 | 35 / 32 | 305 / 1,119 |

A copied parameter adds about 60 bytes of code with GCC and 100 with vbcc. The freestanding `memcpy` copies byte by byte. Each function of a call chain that copies has its own array on the stack: three functions with 1 KB arrays need 3 KB where they needed none, and `W10004` names each one, as it did before.

Compile time, release compilers of `cb06d928` and `ec1d0aaa`, smallest CPU time of 12 alternating runs on a loaded machine: corpus 15.9 and 14.2 ms, benchmarks 130.3 and 121.3 ms, the 30 Amiga examples 74.8 and 73.6 ms, 1,500 functions with array parameters 50.7 and 50.9 ms. No increase can be measured.

### Reviews of cb06d928..cad1eb44

Correctness, memory safety and semantics (the last by reading only). They found the same causes independently:

| Finding | In v1.5.0 | Change |
|---|---|---|
| **new:** a view of a copied parameter left through a lent container, a returned container or a lambda and named a dead copy (`c.push(slice(x, 0, 2))`) | right | a view that leaves the function in any way keeps the caller's array when the parameter is unchanged, and is `E10030` when it is changed |
| **new:** a call of `push`, of a function that takes a slice and only reads it, or of one that returns a `str[2]` counted as a change or as a view of every argument, so valid programs were refused or stopped the debug compiler | right | the analysis follows what each called function does with each argument; functions that call each other are asked in rounds until nothing grows |
| a later argument changed an array that a `borrow` or `take` parameter gets: `f(borrow a, set(…))`, `f(a, a[0]++)` | wrong | such an array is read at its position, as a struct is |
| a write by the function that releases a handle, or through a slot that can become null; `*p = v` in the verifier | wrong | counted as writes |
| found while fixing: `return h(a, next());` returned a view of a temporary of the caller | dangling | an array whose view may leave the call keeps its place |
| found while fixing: a generic function that only copies an element out (`let t: T = x[0];`) did not name its parameter | wrong | a move names what it reads |
| three corrected specification tests had lost what they were about | | restored |

Their programs are in `array_copies_spec_test.rs`, and the generator makes later arguments with effects, containers of views and lambdas that keep one. The 213 programs of the memory-safety audit and 1,200 functions of its generator run clean, beside a raw pointer to a parameter that is stored (changed in the next round, AR-39) and a view of a local array in a lent container, which is as old as #120.

### Second review: `d6efa1a6`, and the Amiga review

Correctness (RV-010 to RV-016), memory safety (N1 to N6), emission (4 findings) and the platform (SR-001 to SR-006). The first three found the same causes in the fixes above:

| Finding | In v1.5.0 | Change |
|---|---|---|
| **new:** an array whose view "may leave" kept its place by the type of the result alone, so `name(a, a[0]++)` with a `str` result read the changed array | right | the array keeps its place only when something that leaves can name its bytes: a text can only name an array of bytes |
| **new:** the same rule kept `c.get(0)[0].v` in place, and a later argument that grows or ends the container freed it | right | only an array in a variable of the function keeps its place; one behind a view or pointer is copied |
| **new:** the receiver of a dot call, a `raw` pointer to a container and a module pointer were no way out: `c.keep(borrow x, use())` | right for `borrow` and `take` | all operands are looked at |
| **new:** a view that a lambda returns to a generic function (`c.push(g())`) was lost | right | a call by the name of a parameter adds what the lambda captured |
| **new:** `for (borrow r in m) { c.push(slice(r, 0, 2)); }` with a changed `m` was not refused | dangling | the address of a row counts as a view |
| **new:** functions that call each other with their slices swapped: an answer could shrink, and callers kept an old one | right | answers only grow, and whoever used one is asked again |
| **new:** the verifier stopped the debug compiler on correct programs that read a parameter after a view of it had left | right | it judges only parameters that no view can name |
| **new:** `gp = &x[0]` and `u32(&x[0])` of an unchanged parameter named a copy that ends with the call | right | AR-39: the caller's array |
| the pages did not say that a wrapper around an `ffi` function, a file read or a register block needs a slice, nor what an interrupt handler or a small stack has to expect | | written down |
| no gate leg builds the shape fixture when the lowering changes | | `make gate` selects `bench-shape` |
| `c ? f(a, a[0]++) : 0`, `c && f(a, a[0]++)`: the array was read after the later argument when the call runs on one path only (emission audit) | wrong | copied at its position, as a number or a struct is |
| `fill(borrow a, i++)` with an `ffi` function got a copy, so what it wrote was lost (emission audit) | wrong | the array keeps its place |
| `return &x[0]` in a generic function was the address of a temporary (emission audit); new since v1.5.0, by `ecd5d394` | right | an address is stored as it is |

Left as they are:

- A `func` value that keeps a slice through a pointer of a module (N3 of the correctness review). It breaks the lend of the slice, and treating every function value as a keeper would give wrong values in safe programs.
- `c.push(slice(x, 0, 2))` in a loop over a container that another argument replaces (N6a) belongs to #449.
- vbcc misreads an array that a lambda copies out of a captured struct (#455, new; the C is valid and v1.5.0 does the same). An `ffi` function as a value is #418, vbcc's limits on large units #50.
- A debug compiler stops at `c ? f(g[1][1], g[1][1]++) : 0` (nested effect, #416), as the base does.
- A view of a fresh array: `return h(y ? x : [5, 6], 1);`, `h(borrow c, mk(3), use());`. They dangle in v1.5.0 as well (#120, #338).

Result: the reviewer's 24 programs and the auditor's 213 and 76 programs; its argument matrix, 3,404 of 3,404 accepted programs clean; its call chains, 1,660 of 1,660 accepted chains clean (418 of them dangle on the base). The generator has a function that returns a text beside a later effect, alone, in an arm and behind `&&`: 54 of 120 functions of `d6efa1a6` are wrong, none of 5,600 now. The emission audit found nothing in the copy itself: names, sizes, warnings at every optimization level, both m68k compilers and the freestanding profile. Comparison with `cb06d928`: the same 4 jobs of `prism.clo`.

### Third review: `060a6335`

Correctness (RV-017 to RV-023). The caller decided by the types of the call whether an array argument keeps its place. That was wrong in both directions:

| Finding | In v1.5.0 | Change |
|---|---|---|
| **new:** a view of an array behind a slice, a pointer or a container named a temporary: `views.push(all(borrow c.get(j)[0].px, bump()))` gave `12 12 12` | right | AR-40: the called function's body decides, after every body is lowered |
| a later argument still changed the array where the types could name it: a type parameter as result, a lent `Array<i32[]>` that the function does not use, a module pointer to a container anywhere in the program | right | the same |
| **new:** the address of a parameter that is returned, or kept in an `Array<raw i32>`, named the function's copy; with a later argument also one that is stored | right | both count as an address that leaves, and the body decides |
| **new:** a view that leaves through a pointer in a struct, in the module or in a lambda | right | the same |
| `on ? f(on ? a : b, a[0]++) : 0`, and a guarded call in a generic body, read the array late | wrong | the chosen array and an array of a type parameter are copied too |
| the test for functions that call each other passed without the fix | | two element types, as in the finding |
| the row about late reads did not name functions that hand out the address | | added |

Result: all 18 programs of the review, its matrix of 324 programs (254 of 254 accepted ones right; v1.5.0 has 151, `060a6335` 112), the argument matrix (3,404 of 3,404), the call chains (472 of 472), 5,600 random functions, 5,294 programs of the tests without a new difference, and the comparison with `cb06d928` (the same 4 jobs).

### Fourth review: `ecacaac8`

Correctness (RV-024 to RV-029). Asking the called body is right; how the array was put back was not:

| Finding | In v1.5.0 | Change |
|---|---|---|
| **new:** a later argument that writes any container kept the copy: `o.push(headB(borrow c.get(j)[0].v, next(borrow ids)))` gave `12 12 12` | right | a `borrow` or `take` parameter gets the array itself, as in v1.5.0 |
| **new:** the container was grown in a nested choice, by a lambda or through a pointer, and the array was put back: freed memory; `head(s.v, eat(take s))` read zeros | right | every statement between the argument and the call is looked at, on all paths, with the analysis that the plan uses for writes; a moved variable counts |
| **new:** a later argument that turns the slice or pointer elsewhere gave the call another array | right | the caller stores the address of the array at the argument's position |
| **new:** one decision for all instances of a generic function: freed memory at `String` because `i32` needs the copy | right at `String` | each instance has its own, in its plan |
| calls in module initializers were not visited | right | they are |
| a `func` value that keeps the address of its parameter | right | cannot be seen in the type: known limitation |
| a function that changes its parameter and stores its address read the array late | wrong | it hands out the address of its own copy, so the caller copies |

What stays as in v1.5.0 and is written down: an array in a container that a later argument of the same call grows. With `borrow` or `take` the view names freed memory (#131), with a plain parameter it names a copy that ends with the calling function.

Result: the 17 programs of the review beside the function value, the 18 and 24 of the rounds before, its matrix (254 of 254 accepted programs right), the argument matrix (3,404 accepted; 20 use freed memory because the later argument grows the container under a `borrow` or `take`, on the base as well), 5,294 programs of the tests without a new difference, and the comparison with `cb06d928` (the same 4 jobs).

### Fifth review: `56274e92`

Correctness (RV-030 to RV-034). "As in v1.5.0" was only true outside arms: in `?:`, `&&` and `||` v1.5.0 passed the array itself, in every mode.

| Finding | In v1.5.0 | Change |
|---|---|---|
| a chosen array in a guarded call stayed a copy, because each branch fills the temporary | right | a temporary may stand for several arrays; each branch stores its address |
| a plain parameter in an arm got the copy, and a view in a loop or a container named a dead one; at `String` a snapshot named released text | right | the lowering marks the copies that it makes in a guarded position, and they are handed over by address when a view leaves |
| a container that grew under a view that leaves the caller too was handed over | right while the function ran | removed; the copy stays, as in v1.5.0 |
| `W10004` counted an address as a whole array | no warning | the frame counts a pointer |

Whether a later argument "may end the storage" now asks only that: a store of a number through a pointer does not count, a release, a replaced owner or an unknown function does.

The rule that closes the phase: no accepted program that v1.5.0 or `cb06d928` runs correctly gets worse, except where AR-08, AR-09 and AR-39 say so and for the function value of the fourth review. The reviewer's generator (`gen.py`: 5 element types, 18 places, 3 modes, 16 callees, 12 later arguments, 16 contexts) checks it.

Result: the reviewer's generator with its two seeds and a new one, 2,920 programs: none that v1.5.0 or the base runs correctly is wrong; 18 are refused with `E10030`, because the function changes the parameter whose view it hands out (AR-09). The programs of all five reviews beside the function value and N3; the argument matrix and the call chains fail only where the base does (20 of 3,404 and 12 of 483: the container grows under a `borrow` or `take`, or a view of a local array); 5,294 programs of the tests without a new difference.

### Closing review: `388fcc8f`

Correctness (RV-035, RV-036), by the rule above; its programs and generators (`gen2.py`, `own.py`) decide, no further review.

| Finding | In v1.5.0 | Change |
|---|---|---|
| a choice with an arm in a container was handed over in a guarded call or for `borrow`, and the later argument grew the container | right: only choices of the function's own arrays kept their place | a plain parameter: judged like an eager one; `borrow`: the call reads the choice itself after the later arguments, as it did |
| a later argument whose function moves the container out through a raw pointer (`let u = *gc;`, `eat(take *gc)`) did not count | right | an owner that a body reads as a whole from storage that is not its own counts as ended |

The review asks for one reading of AR-09: `o.push(head(c.get(0)[0].v, bump())); grow(borrow c);` read the right value in v1.5.0, because the caller happened to copy the array for `bump()`; with a constant in its place it read freed memory there too. A function that leaves its parameter alone hands out a view of the caller's storage (AR-09), so the view ends with the container. Written down in the known limitations, and reported to the owner.

The reviewer's profile for chosen arrays (`gen2.py` with its contexts) showed that a copy for `borrow` was worse as well: a view that left the function dangled. Released versions gave such a choice to the call unread.

A second seed showed that a plain parameter, too, was worse than in v1.5.0 (on the base already): `on && keep(borrow o, on ? c.get(0)[0].v : l, next(borrow ids))` copied the array because `next` grows `ids`. The caller compares now which variables the array lies in with the ones that a freeing call gets. On the way, `get` turned out to count as a function that writes and frees, because the list of library functions that only read lacked `cl_buffer_ptr` and `cl_buffer_len`: a function that reads a container beside an array parameter copied the array for nothing.

Result: 2,700 programs of the profile for chosen arrays and 2,500 of the general one. None that `cb06d928` runs correctly is wrong. Seven are right in v1.5.0 only: the call runs in an arm, gets a choice with an arm in a container, and a later argument grows that same container (#131, written down). 18 are refused with `E10030` (AR-09). The argument matrix and the call chains fail only where the base does; 5,294 programs of the tests without a new difference; the comparison with `cb06d928`: the same 4 jobs of `prism.clo`.

### Gate of phase 5 (task 5.3.4)

On `db906114`, base `cb06d928`, 2026-12-29: `bench-shape`, `corpus-amiga`, `differential` and `ubsan` pass. `asan`: 57 of 58 suites; `should_build_the_deepest_complement_chain_the_parser_accepts` passed its limit of CPU time under load, and its suite passes alone (72 of 72). `check`: every step passes; the test suites ran with `--no-fail-fast`, and three tests of `front_end_limits_spec_test` passed the same kind of limit. They pass alone. The machine was busy with other builds; #457 asks for limits with room.

Issues: #123 is closed. New since phase 4: #455 (vbcc and a captured struct), #457, #458 (`make emission-diff` drops the records of other worktrees).

For the owner: AR-39 (an address names the caller's array), and the reading of AR-09 that a view which a function hands out ends with the container of the array, also when the container grows after the call.

### Memory audit of the end of phase 5 (after the gate)

The audit of `ecacaac8..db906114` ended after the phase was closed and pushed, and found that it was not done: `stays_apart` said "apart" for containers that a later argument frees, so the call got the address of freed memory. F1 to F6 (twelve programs, five of them without `unsafe`) read freed memory on `db906114` and were right in v1.5.0 and on `cb06d928`. No release had it. The analysis followed the stores that it knew and said yes when it found no connection; every way that it did not know was a hole: a view that `push` or a lambda stores, a loop over pointers, a container that moved, a callback called by its name, a call without arguments, a cast pointer, a handle whose function ends a container. Two more were found while repairing it: a container that moves inside a loop over its elements, and one container that the caller lends twice, once for reading.

| Finding | Change |
|---|---|
| F1 to F6 and the two others | `ir/array_params/containers.rs` lists what proves that a container stays: the array is reached from variables through owners, `get` or a loop; what the later calls get lies in other variables and leads nowhere else; no body that then runs handles a pointer, a function that is not known, or a foreign function of the program (`Direct::strays`). Everything else counts as if it may end |
| a parameter array and its container, both lent by the caller (`f(c.get(0)[0].v, borrow c)`) | counts too, by the types |
| G1: `on ? first(borrow (on ? c.get(0)[0].v : l), grow(borrow c)) : 0` read the element after `grow`, also on `cb06d928` | a choice for `borrow` is left to the call only outside a guarded call and a loop condition; there it is copied |
| G2: a choice of arrays of a type parameter in a guarded call was read after the later arguments, also on `cb06d928` | copied where the elements copy; for owners the call gets the array itself |
| an array of owners has no copy, only a second name for its values: right when the container grows, wrong when an element is replaced (76 generated programs, 12 of them wrong before too) | the call gets the place when something that runs before it replaces or moves an owner (`Direct::replaces`), and the second name when a container only grows |
| found beside G2, as old as v1.5.0: a choice of `String[2]` for a plain parameter of a generic function emptied the chosen array | it is lent |

What stays is #131: an array of owners in a container that grows in the same call.

Checked on the repaired tree, 2026-12-29: `check` with every suite, `bench-shape`, `corpus-amiga` and `differential` pass. 11,170 generated programs (7,170 of the auditor, 4,000 new ones) ran with AddressSanitizer: none is worse than in v1.5.0, except the container that grows in the same call (#131) and the views that AR-08 and AR-09 refuse. 36 programs with a chosen array for `borrow` behind a pointer read freed memory as in v1.5.0; `388fcc8f` had copied them.

### Second memory audit: `af6c6454`

F1 to F6, G1 and G2 hold, and so does the question whether a body strays. Three wrong answers were left; all of them trusted names where only types can tell.

| Finding | Change |
|---|---|
| H1: a loop names an element, and its container has moved or changed places with another | where a loop names one of the two, the types tell them apart (`apart`) |
| H2: an element and its container are lent to two `borrow` parameters, which `E10032` does not see (#131) | two variables of the caller are told apart by their types only, whatever their modes |
| H3: the array is the caller's own (a parameter, or captured), and a callback or a pointer of the module leads to its container; since the first build of phase 5 | `may_end` asks for such an array whether anything that a later call gets, captured or finds (`Direct::finds`, `captured`) can hold it, by the types. A view of a lent array still leaves the function beside anything that can not |
| D1: `o = mk(on ? stringOf("b") : stringOf("c"));` in an inner block released the chosen text at the end of the block, since phase 4; v1.5.0 kept it. Also in an arm and in a loop, and with a variable in an arm in v1.5.0 too | a chosen value that is kept lasts as long as the function, as AR-37 says (`keep_chosen_owners`); a view that a loop replaces, and one that is stored through a raw pointer, is still refused |

Two types share a container when one is a part of the other or both own a container of one type. What a foreign function kept of an earlier call is not known.

12,982 generated programs, the auditor's new sets among them, ran against the repair. None reads freed memory where v1.5.0 does not, except in a container that grows in the same call (#131). 16 are refused that v1.5.0 ran: their result holds a raw pointer into the bytes of a temporary (`E10030` since phase 4).

Found on the way, as old as v1.5.0: a view of an array in a struct that is passed by value, pushed into a container of the caller (#120, noted there and in its row).

## Phase 6: names, numbers, texts, initialization

Base: `db906114`.

### Red result (task 6.1.2)

`names_and_numbers_spec_test.rs`: 9 of 13 tests fail on the base for the reason they name: two enums, a struct and an enum, or a library type and the program's are accepted; `i8(-128) / i32(-1)` stops; a widened dividend fails the strict build; `cl_assert_fail` of the program takes the compiler's call; bytes above `\x7F` and after `\0` are lost; a called lambda reads a later binding as zero. The other four pin what must stay: a struct named `String`, a function with the name of a type, a stored lambda that names its own binding, and the trap for a quotient that does not fit.

### What was built

- **Types of one name:** the type table records every declaration with its module and kind. Where two modules declare one name, `E11101` stands at the program's declaration, or at the later module's, and the modules are not checked further: every other report would follow from the mixed type. The language declares the handle `String` itself; a struct or an enum of that name stays allowed.
- **Division:** the check looks at both operands' types. The overflow part stays only where the dividend can be the least number of the operation's type. An operand that is compared and is no plain variable or cast of one is stored first.
- **The compiler's own calls** have the callee `$cl_runtime__…`, which no declaration can have; the backend drops the prefix.
- **Texts** are bytes in the IR. A literal with a zero byte is written with its length.
- **Initializers:** a lambda in the place of the callee counts what it reads.

Differences from the design: the range analysis of the first draft (`&`, `|`, `^`, `>>`, choices) is gone. The generator found one more form after each fix (`x ^ 65535`, `65535 - x`, an `i8` cast twice), because GCC follows expressions further than their types. A stored operand has only its type.

### The generator

A fourth family, `divisions`: variables of all six integer types, often at the end of their range, divided through casts, bit operations, shifts, choices and compound assignments. 8,400 functions find nothing, on the host with sanitizers and `-Werror`, 360 of them also on m68k. It found the forms above and #456, an old warning of GCC for `(a / b) | u16(65535)`.

### Existing programs

50 of 2,331 comparison jobs differ. `E11210_division_by_zero.clo` and four examples that divide a constant by zero on purpose lose the overflow part of the check (25 jobs). Four examples compute a compared operand such as `z + CAMERA` once and store it (16 jobs): `boing-showcase`, `first-light`, `hello-intro` and `cube`, where the frame that `W10004` reports for `drawScene` grows from 1,465 to 1,473 bytes. The fixture with three enums of one name is refused (9 jobs); it has three names now. The 5,294 programs in the tests give the same results as after phase 5.

Seven implementation tests moved: the names of the compiler's calls, the check of a constant dividend, and four that had two types of one name in two modules.

### Semantics review of `e1cdc899`

| Finding | Change |
|---|---|
| the lambda that is passed on and reads a later binding (AR-17) was written down nowhere | a row in both limitation pages |
| `let x: i32 = (() => x)();` is refused now and was not marked **Breaking** | marked; `01-requirements.md` counts three |
| `i32(level) / n` with an enum failed the strict build, as in v1.5.0 (#111) | an enum is stored first, and the generator has two enums: it finds 39 of 400 functions in `e1cdc899` and none now |
| the sentence about `\xHH` stood in section 10 and contradicted LEX-3 | beside LEX-3, as an exception to it (AR-10) |
| the sentence in chapter 10 did not say what the reading does; a called lambda that only writes its own binding was refused | the effect is named, in the words of AR-04; a plain assignment reads nothing |
| `enum String` was accepted and could not be used | `E11101`; a struct of that name stays allowed |
| one shared name hid every other error, and a third declaration of it | every declaration of the program is reported, and every error that does not name the type |
| the texts spoke of library modules that a program imports | of those that it loads |
| #382 (`a / (b - b)`) builds now, because the divisor is stored | the row is gone, a test holds it |

### Correctness review of `e1cdc899`

RV-001 to RV-009. No wrong value, no operand evaluated twice or in another order, no memory error; 19,678 divisions with values at the ends of every range agree with the reviewer's own model. RV-001 to RV-005 and RV-008 are the points of the semantics review. Beside them:

| Finding | Change |
|---|---|
| the row of #456 did not say with which types the build fails | said |
| the test about an enum member that no enum has lost its subject | it stands on the program of #387, which still gets there |
| a branch and a count for enums of one name in several modules can no longer be reached | removed |

As old as v1.5.0 and not made worse: a `volatile` divisor or index is read up to three times (#459, new, with a row); a constant that is zero or overflows fails the strict build.

### Emission audit of `b2e93ff4`

One finding in phase 6, five older ones; 7,080 random divisions agree with the auditor's own model, 210 runs of texts and 240 of runtime names are right.

| Finding | Change |
|---|---|
| F1 and O1: C counts `sizeof` and `offsetof` in 64 bits on the host, a `usize` has 32. `(sizeof(i32) - a) / a` gave 2454267025 for 613566756; v1.5.0 divided right and shifted and compared wrong | both are cast to `usize` where they are written |
| O2: `let o: O = named(stringOf("p"));` was `E10030` since phase 4 when `O` has a `String` and a `static str` | the temporaries of a call count only for a result that can hold a view that ends |
| O3: a division in a `case` label stopped a debug compiler since phase 2 | a label is a constant, so the verifier does not ask for its check |
| O4: a foreign function of the program named like one of the runtime (`FreeString`) fails the C build, as in v1.5.0 | noted in #411 |
| O5: `~u32(!b)`, `u8(255) < b` and `~a != b` of two widths fail the strict build with right values, as in v1.5.0 | noted in #221 and its row |
