# Current State: Wrong values and memory errors

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

Lines are those of `develop` at `91a4bda2`.

## What discovery measured

| 8,000 random one-statement functions | v1.5.0 | `develop` | prototypes |
|---|---:|---:|---:|
| wrong output | 60 | 43 | 1 (loop condition order, AR-12) |
| double free or use after free | 114 | 0 | 0 |
| leak | 11 | 2 | 0 |
| does not build | 26 | 0 | 0 |

The table leaves out #372, which alone makes 1 of 10 functions wrong. #372 came in with `45e78a08`, #371 with `2b9b2966`, both on 2026-12-21.

**Why the gates missed them.** The existing fuzzer fills fixed templates. The suites hold fixed programs. The emission comparison of G4 started from a commit that already had the defects. The memory audit did find #371 to #373, but the reports called them older leaks and were not run against v1.5.0.

## Causes

| Issue | Place | Cause |
|---|---|---|
| #421 | `own/lower/value.rs:1247` | `len` of a part of a call binds the call's result at once, also in a skippable operand |
| #421 | `own/lower/sequence.rs:1375` | a returned `&&` or `\|\|` gets a branch only when its right side makes no owner |
| #421 | `own/lower/` (a scalar conditional as an operand) | `c ? eatP(mkP(4)) : z[1]`: the fill of one arm is emitted before the branch when the other arm is an element at a constant index; an index at run time is right. Found by the generator in phase 1; the prototype does not fix it, place to be confirmed in 2.2.1 |
| #371 | `own/loops/shape.rs:36` | `loop_test` returns the loop head although the condition has branched; a flat inner loop is not counted as flat, so an outer loop can repeat without end |
| #391 | `own/lower/materialize.rs:365` | a `take` argument of a type parameter's type counts as copyable |
| #312 | the discarded struct conditional | a conditional field of the arm that is not chosen is settled before the branch |
| #372 | `own/lower/sequence.rs:1412` | `purify_return_value` moves an owned element without looking at the return type; conditional arms do so through `emit_assigned_into_target` |
| #420, #331 | `own/lower/value.rs:773`, `:969` | settling in order is all or nothing: one operand that no list names turns it off for the literal |
| AR-12 | `own/lower/value.rs:499`, `:513`, `:553` | settling of binary operands is off in loop conditions |
| #422 | `own/lower/cfg_checks.rs:344` | the `Member` arm does not bind the literal's root |
| #423 | `own/lower/` (`len` of a conditional) | the arms' owner is not registered when the condition branches; found last, cause to be confirmed in 3.2.6 |
| #392 | `ir/actions/pointer_stores.rs:139` | the old value is saved again only for `&name` |
| #393 | `ir/actions/conditionals.rs:167`, `ir/modifies.rs:42` | only named places count as moved from |
| #395 | `ir/actions/stores.rs:100`, `:149` | a whole `*p` is left out of the comparison before emptying |
| #373 | `own/expr.rs:753` | captures are never read as uses |
| #394 | `cbackend/…/cleanup/returns.rs:364`, `ir/actions/exits.rs:436` | a dereference falls into the last arm |
| #396 | `cbackend/…/expr/operators.rs` (`AddressOf`) | the address of C's pointer variable |
| #123 | `ir/actions.rs:349`, `cbackend/…/types.rs:233` | an array decays to its address in every mode |
| #148 | `sema/mod.rs:961` | only structs, and only handles among themselves, are compared |
| #342, #111 | `own/lower/checks.rs:467` | the dividend's type instead of the operation's |
| #348 | `ir/resolutions.rs` | `cl_…` names go through the search of user functions |
| #347 | `own/lower/value.rs:246`, `:1329`, `materialize.rs:405`, `discards.rs:324`; `cl_str` | lossy conversion to UTF-8; the view's length is measured with `strlen` |
| #377 | `init_graph.rs` (`note_read`) | reads inside any lambda order nothing |
| #341 | `own/call.rs` (`slice`) | a part of a call as the source is settled after the bounds |

## The complete suite on the prototypes

6,472 tests pass and 60 fail: 38 implementation tests, 4 unit tests of the verifier, 18 specification tests. The implementation tests are sorted in the phase that moves them; each must only pin C text.

| Specification tests | Reason | Where it is settled |
|---|---|---|
| 7 on arrays | AR-07 | 5.1.2 |
| 1 on arrays, found here | AR-33 | 5.1.2 |
| 3 of `drop_boundary` | AR-13 | 5.2.2 |
| 5 on discarded struct conditionals and guarded literals | the assertion finds what is left of #312: a field of an arm runs before the branch | 2.2.4 before 2.2.5 |
| 1 of `typed_c_source` | the prototype builds a name with `format!` in the backend | 5.2.3 |
| 1 on a view array in a loop | **a use after free that the prototype of the order rule adds**: the owner behind a view that a loop alias keeps is released in the loop | 3.2.2, ST-29 |

`should_record_the_boxed_elements_of_a_long_ring_in_linear_time` passed its limit of 10 s CPU. The cause is open: load, or the caller analysis that AR-08 drops. Checked in 5.3.2.

## File-size verdicts

| Path | Lines | Verdict | Reason |
|---|---:|---|---|
| `own/expr.rs`, `own/statements.rs`, `own/call.rs` | 6,275 / 3,057 / 2,147 | keep-whole in this plan (AR-31) | a few lines in one function each |
| `sema/mod.rs`, `types/table.rs` | 2,485 / 1,462 | keep-whole in this plan (AR-31) | one more query beside the present one |
| `own/sequencing.rs`, `own.rs`, `own/lower/checks.rs` | 990 / 757 / 747 | keep-whole in this plan (AR-31) | the plan removes more than it adds |
| `tools/fuzz/fuzz.py` | 1,014 | keep-whole | the model goes into its own file |

## Risks

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| A fix of the order moves or drops a release | Medium | High | generator with AddressSanitizer after every task; memory-safety auditor per phase |
| The verifier shares the planner's blind spot | Medium | High | AR-24: seeded defects first |
| Array copies cost too much in drawing code | Medium | Medium | AR-08, AR-27; the guide names the slice |
| A view outlives the copy | Medium | High | AR-09, AR-25 |
| The generator makes `make check` slow | Low | Medium | AR-22 |
