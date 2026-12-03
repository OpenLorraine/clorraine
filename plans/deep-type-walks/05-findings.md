# Findings Ledger: Deep type walks

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| SR-001 | 1 | CRITICAL | types/table/sizes.rs, sema/items.rs | fixed (AR-31) |
| EI-001 | 1 | MAJOR | types/table/sizes.rs | fixed (merged with SR-001) |
| SR-002 | 1 | MAJOR | docs/known-limitations.md, CHANGELOG.md, spec/15-profiles.md | fixed (narrowed #172 row) |
| RV-001 | 1 | MAJOR | docs/known-limitations.md, site/guide/known-limitations.md | fixed (merged with SR-002) |
| EI-002 | 1 | MINOR | docs/known-limitations.md | fixed (merged with SR-002) |
| SR-003 | 1 | MINOR | sema/items.rs | fixed |
| SR-004 | 1 | MINOR | sema/items.rs | fixed |
| RV-002 | 1 | MINOR | types/table.rs, CHANGELOG.md | fixed |
| RV-003 | 1 | MINOR | types/table.rs | fixed |
| MS-none | 1 | — | memory-safety audit | clean |
| RV-101 | 1 | MAJOR | types/table/sizes.rs (re-review) | fixed (AR-31 refined) |
| RV-102 | 1 | MAJOR | types/table/sizes.rs, consts/mod.rs (re-review) | fixed (AR-31 refined) |
| RV-103 | 1 | MAJOR | types/table.rs (re-review) | fixed (AR-31 refined) |
| RV-104 | 1 | MINOR | sema/items.rs (re-review) | fixed |
| RV-201 | 2 | MAJOR | types/facts/cycles.rs, types/table/sizes.rs | fixed (AR-32): the path search enters only instances that lead back into the cycle, counts only generic ones, and falls back to the declaration path; the by-value fact is read again from the final field types |
| SR-201 | 2 | MINOR | types/facts/cycles.rs | fixed (merged with RV-201) |
| RV-202 | 2 | MINOR | types/facts/cycles.rs | fixed: membership through a set; 10k/20k/40k rings compile in 0.70/1.43/3.01 s of CPU (was 1.5/4.2/20.2 s in the classification alone) |
| RV-203 | 2 | MINOR | types/facts/engine_tests.rs | fixed: the doubling chain and the D/U/V shape compared, with at least three growth sites asserted |
| SR-202 | 2 | MINOR | types/facts/cycles.rs | fixed (AR-33): a growth memo per declaration |
| SR-203 | 2 | MINOR | spec/07-structs.md | owner question: #182 (once per group, not per cycle) |
| SR-204 | 2 | MINOR | types/facts/cycles.rs, spec/07-structs.md | comment fixed (module-name order); spec wording in #182 |
| MS-none | 2 | — | memory-safety audit | clean; pre-existing #183 (fixed-array reassign leak) and #184 (`Array<Self>` drop hang) filed |
| PE-201 | 2 | — | #168 | pre-existing `func(A): A` + `Box<A>?` hang, commented on #168, added to Phase 3 |
| OPS-201 | 2 | — | types/facts/reference.rs | the old-vs-new comparison's reference walk built doubling terms without a size bound and exhausted host memory twice (kernel OOM kills at 15:07 and 15:16); bounded at the instance limits, and tests and probes now run under an address-space cap |
| EI-none | 2 | — | emission-integrity audit | clean: 196-pair set identical; 2,036 tracked pairs identical; 159 of 6,444 inline programs differ, all intended; pre-existing `C {}` missing-braces shape added to #179 |
| RV-301 | 2 (fix re-review) | MINOR | CHANGELOG.md | fixed: "the path is never empty; past the instance budget, a hop through a generic struct outside the cycle is named by the field that holds it" |
| RV-302 | 2 (fix re-review) | MINOR | plans/deep-type-walks/03-02-facts-engine.md | fixed: the growth memo bullet follows AR-33 |
| PE-301 | 1 (found in the Phase 2 fix re-review) | — | sema/mod.rs `check_written_size`, types/table.rs `measure_struct` | regression from c350970f: a wrapping generic chain `S_k<T> { f: S_{k-1}<W<T>>; }` takes 15 s CPU for 1,000 declarations (base 1.85 s) because each field's instance chain is measured again down to the 96-level cap for every declaration; scheduled into Phase 3 with a red-phase measurement and a pin |
| RV-401 | 3 | MAJOR | types/table.rs | fixed (AR-35): measures keyed by the instance with the arguments not held by value erased; wrapping chain with a `raw`/`Box` leaf 14.7 s → 1.14 s for 1,000 levels; pinned with both leaves |
| RV-402 | 3 | MINOR | types/facts/witness.rs | fixed: a `Box` violation found by a search that skipped nothing is kept for every struct on its path; 2,000-instance audit 30.9 s → 0.82 s; pinned |
| RV-403 | 3 | MINOR | types/facts.rs, types/table.rs | fixed: the stale comment and the two `allow(dead_code)` attributes removed |
| RV-404 | 3 | MINOR | types/facts/engine_tests.rs | fixed: the `str_ty` doc comment |
| MS-none | 3 | — | memory-safety audit | clean (14 accepted probes under ASan with leak detection); pre-existing #185 (`?` after `>>`) filed |
| SR-401 | 3 | MAJOR | types/facts/witness.rs | fixed: both witness searches count generic instances against `MAX_INSTANCES`, and the first-field fallback stops at an instance past the instance bounds, so a use past them falls to the collector's E10305 (AR-12); doubling `raw` chain at 18/22 levels 0.07/0.08 s (was 6.77 s / out of memory), branching chain at 100 levels 7.8 s and E10305 (was no answer); pinned at 20 levels; the Phase 2 witness pin inverted to match |
| SR-402 | 3 | MINOR | types/facts/witness.rs | fixed: a skip only spoils the path entries between a struct and its first visit; a chain with `raw` self-links reports 1,001 E10227 in 0.62 s (was 13.84 s); pinned |
| SR-403 | 3 | MINOR | docs/known-limitations.md, site | fixed: a #178 row naming the newly reachable shape; #178 commented |
| EI-401 | 3 | MINOR | (same as SR-403) | merged with SR-403 |
| EI-none | 3 | — | emission-integrity audit | otherwise clean: the 196-pair set identical; no concrete size, alignment, or offset moved (55 host probes, 104 m68k assertions per profile) |
| PE-401 | 3 | — | known limitations | pre-existing issues without rows: rows added for #169, #176, #177, #178, #179, #180, #181; new issues #186 (overlay in an inferred local), #187 (enum-field zero literal), #188 (slice inside a function-pointer type) filed with rows; #162 row widened and commented; #169 commented |
| RV-501 | 3 (fix re-review) | MINOR | types/facts/witness.rs | fixed: an answer whose search met a cycle back to the node is kept only for a query of that node (`box_violations_at_root`); answers reused mid-search come from searches that skipped nothing; the `A`/`M` raw-cycle repro pinned in both orders |
| RV-502 | 3 (fix re-review) | MINOR | compiler/tests, types/facts/engine_tests.rs | fixed: the budget pinned through `box_rule_search` with a budget of 64 and a test-only visit counter (about 150 instances lie within the bounds); the raw-cycle pin raised to 2,000 levels |
| RV-503 | 3 (fix re-review) | MINOR | types/facts/witness.rs, docs | fixed: a budget-stopped answer is kept per queried type and the overlay name per type (two `Box` sites of the 100-level branching chain: 8.05 s, was 11.6 s); a known-limitations row records the single search's cost (about 8 s, 300 MB) |
| MS-none | 4 | — | memory-safety audit | clean (about 20 probe programs at depths 3-64 under ASan with leak detection; deep outputs equal depth 3); the recursive `Box` list effect added to the CHANGELOG; pre-existing loop-condition leak (two-level field read through a call result in a `while` condition) added to #117 and its known-limitations row |
| RV-601 | 4 | MINOR | own/statement_owners.rs, codegen/program.rs | fixed: doc links point at `TypeTable::{is_lend_capable, can_hold_view, can_hold_pointer}` |
| RV-602 | 4 | MINOR | CHANGELOG.md, plan record | fixed: a deep temporary lived until its function returned; types that contain themselves through a `Box` counted as deep |
| RV-603 | 4 | MINOR | compiler/tests/deep_type_walks_spec_test.rs | fixed: `should_release_a_boxed_list_temporary_when_its_statement_ends` (a `Box` list temporary lent to `borrow` and plain parameters; red on 701c5d3f: drops after `after`) |
| SR-none | 4 | — | semantics review | clean; the `is_lend_capable` doc sentence on type parameters tightened (a function type that mentions one answers no) |
| EI-none | 4 | — | emission-integrity audit | clean: the 196-pair set identical and 196/196 strict builds; 37 variant programs at the moved release points build and run on host, freestanding, and both m68k crts |
| SR-701 | 5 | MINOR | compiler/tests/deep_type_walks_spec_test.rs | fixed: the parameter-aliasing store at depth 40 (`g(x, x.s)`) pinned, `read 1` before `drop 1`, equal to depth 4 |
| SR-702 | 2 (found in the Phase 5 semantics review) | MAJOR | types/facts/summary.rs | fixed: the summary pass folds each `(fact, subterm)` once per field evaluation (facts that follow type arguments met each argument twice, doubling per level: a written `W^20<i32>` field took 6.6 s); pinned by folds at 10 and 20 levels (unfixed: 14,537 and 14,680,415) |
| RV-701 | 5 | MINOR | CHANGELOG.md, known limitations | fixed: "no longer doubles per level", 95 levels about 8 s; a known-limitations row for a value near the instance limit until Phase 6 |
| RV-702 | 5 | MINOR | compiler/tests/deep_type_walks_spec_test.rs | fixed: ST-68 uses the 10 s bound |
| RV-703 | 5 | MINOR | compiler/tests (ST-6b, ST-51 at 95 levels) | recorded: 8.3 s of the 10 s CPU bound; re-measured after Phase 6's drop helpers |
| RV-704 | 5 | MINOR | types/facts/defs.rs | fixed: the `opaque` doc names the emitter's store-order questions |
| EI-701 | 5 | MAJOR | types/facts/summary.rs | same defect as SR-702, fixed by the per-field memo; rebuilt and re-timed: a written `W^n<i32>` field at 20/30/40 levels 0.01/0.02/0.05 s (was 6.58 s at 20, over 118 s at 40); otherwise clean (the 196-pair set identical, 54 strict builds, store-order and drop decisions equal to bf974831); `>>>>[2]` parse shape added to #185 |
| MS-none | 5 | — | memory-safety audit | clean (about 30 probes to depth 95 under ASan; wrong-order mutations of the emitted C are caught); pre-existing: a field access on a type-parameter value is not checked per instance, filed as #189 with a known-limitations row |
| SR-801 | 6 | CRITICAL | codegen/drop.rs, codegen/program.rs | fixed: the array helper takes the decayed array and is called with the place unadorned; `&(a)` of a C array parameter (a `take` array parameter at scope end or reassigned, a superseded `__cl_ret`) passed `E **` (strict build failed; without `-Werror` it freed a stack slot); spec case `should_release_a_large_fixed_array_parameter_once` (65-token parameter, scope end and reassignment) |
| SR-802 | 6 | MAJOR | codegen/drop.rs, codegen/program.rs | fixed: helpers return `int` 0 and the expression form is the bare call; `(helper(&(x)), 0)` in a guarded `?:` arm tripped `-Werror=unused-value`; spec case `should_release_a_large_struct_built_in_a_conditional_arm_once` |
| SR-803 | 6 | MINOR | codegen/program.rs | fixed: the helper parameter is `__cl_p`, so a user `ffi` function `p` is not hidden; impl pin `should_not_let_a_drop_helper_hide_a_user_function_named_like_its_parameter` |
| SR-804 | 6 | — | known limitations | recorded: releasing a deep `Box` list or `Array` tree recurses on the C stack (row added, docs and site); pre-existing `box` parameter shadowing of the Box helper filed as #191 with a row |
| CR6-1..CR6-2 | 6 | CRITICAL, MINOR | codegen/drop.rs, codegen/program.rs | same defects as SR-801 and SR-803, fixed with them; the correctness review adds `return local` (`__cl_ret`), a generic instance parameter, and `boxNew<T[N]>`: spec case `should_release_a_large_fixed_array_returned_or_passed_generically_once` (red on the reviewed binary: four strict-build errors; the base frees 195 of 195) |
| CR6-3 | 6 | MINOR | docker/scripts/drop-helpers.sh | fixed: the forced leg also runs `array_value_integrity_spec_test` and `deep_type_walks_spec_test`, which pass, return, and box owned fixed arrays and deep structs |
| CR6-4..CR6-5 | 6 | MINOR | plan records, 03-06 | fixed: the ledger rows now match landed code and pins; 6.2.6 notes which log is the 5,000-level build; 03-06 says `while` loops and 64 leaves per field in a helper body |
| CR6-pre | 6 | — | #115 | pre-existing: `if (c && mkIn(30).n > 0)` leaks the call result (base too); commented on #115 and widened its known-limitations row |
| MS-none | 6 | — | memory-safety audit | clean on the fixed tree (about 20 probe families and a 1,197-program sweep of 11 suites, ASan in both modes; the three fixes confirmed); pre-existing: a self-referential generic struct literal inside a generic function names the wrong instance type, filed as #192 with a known-limitations row |
| RV6F-001 | 6 (fix re-review) | MINOR | docs/known-limitations.md | fixed: the C-stack row states the measured threshold (a 1,000-node `Box` list overflowed the 4 KB Shell stack under vamos at `-O0` and `-O2`; 200 fit) |
| RV6F-002 | 6 (fix re-review) | MINOR | 03-06, 07 | fixed: 03-06 item 5 marked amended (bare-call expression form); the drop-helpers leg lists its five suites in 03-06 and 07 |
| RV6F-none | 6 (fix re-review) | — | fix diff | pass: SR-801..SR-803 and CR6-1..CR6-3 fixed and complete; each new pin fails on the reviewed snapshot; probes of 1-D `Box` arrays, 2-D/3-D token arrays, struct arrays, expression forms, and borrowed rows clean in both modes on host, nix20 (vamos), nix13, vbcc, and freestanding |
| PE-701 | 7 (found preparing the margin shapes) | MAJOR | ir/mono.rs | fixed in 7.2.1 (a `known_boxes` set; 20,000-ring 16.7 s → 5.4 s; pinned): `Monomorphization::record_box` de-duplicates boxed element types with a linear scan, so a 20,000-struct `Box` ring takes 16.7 s of CPU in a debug build, roughly n^1.5 (5,000 structs 1.9 s, 10,000 5.5 s); the declarations alone show it; pre-existing |
| RV-701 | 7 | MAJOR | docs/known-limitations.md §23 | fixed: the stack sentence is scoped to the type questions and drops; a `const` chain recurses (pre-existing, filed as #193) and has its own row (docs and site) |
| RV-702 | 7 | MINOR | codegen/program.rs (tests) | fixed: exact case `[X(), Y(X), Z()]` → `X, Y, Z` pins today's order against plain longest-path layering |
| RV-703 | 7 | MINOR | front_end_limits_impl_test.rs | fixed: the chain, reversed chain, ring, tree, and diamond shapes run on 1/64 of the reservation (8 MiB; the base needed 32.9 MB on the chain), `W^95` on a quarter; the comment no longer says tree and diamond recursed |
| RV-704 | 7 | MINOR | CHANGELOG.md | fixed: the ring entry compares with the release (1,000 structs gave no answer within a minute), not the unreleased Phase 6 head |
| RV-7pre | 7 | — | #82 | pre-existing: lambda specializations de-duplicated by scans (`record_lifted`, `has_lifted_specialization`) cost quadratic time; measured and commented on #82 |
| RV7F-none | 7 (fix re-review) | — | fix diff | pass: RV-701..RV-704 fixed; the 8 MiB claim holds for both chains on host, hosted-amiga, and freestanding (252 KiB used) |
| RV7F-B1 | 7 (fix re-review) | MINOR | 03-07, plan records | fixed: 03-07 and the 7.1.1/7.2.2 notes state the 1/64 and quarter stacks; header refreshed |
| RV7F-B2 | 7 (fix re-review) | MINOR | front_end_limits_impl_test.rs | fixed: the comment says what a recursing walk needed, not "before this work"; the const row's unit corrected to 139 MiB |
