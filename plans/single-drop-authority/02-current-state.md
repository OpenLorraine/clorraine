# Current state: two cleanup decisions

> **Parent**: [Index](00-index.md)

Source coordinates below are at `7ea452d6`, the G1 compiler. Front paths
start at `compiler/front/src/`; emitter paths at `compiler/cbackend/src/codegen/`.

## Issue snapshot

2026-12-12, [Clorraine Delivery](https://github.com/orgs/OpenLorraine/projects/1),
repository `OpenLorraine/clorraine`, `batch=G2`, all statuses. **28 issues**:
25 Backlog, 3 Inbox (#283, #289, #291). The release index's shorter list
is historical. #303, #304 and #305 were filed after discovery and are additional to the 28.
#291 was corrected before phase 1 (AR-02). #306, a separate double free of
a lent generic argument found during that fix, was included on 2026-12-13;
its place-read shapes were corrected before phase 1 and its conditional
shapes are task 4.2.9 (AR-02).
Grouping below is a hypothesis for reproductions, not a close decision (AR-01).

| IDs | What to distinguish at close-out |
|---|---|
| #46 | Drop/emptying evidence versus the separate remaining move decisions |
| #108, #109, #110, #140 | Module initializer residual fields, backing lifetimes, borrowed arguments and pointer escape |
| #115, #117, #136, #139, #157, #202 | Guarded, projected, compared or borrowed temporary: missing owner vs wrong release point |
| #119, #121, #122, #135, #149, #283, #289, #291 | View escapes and backing retention. Releasing leaked storage alone can invalidate a view. |
| #120, #124, #131, #137 | Loan judgments and loop analysis; an emission change cannot fix a missing or false diagnostic |
| #123 | Duplicable array lend ABI versus intended copy |
| #129, #130 | Old-value reads and target selection versus evaluation order |
| #134 | `continue` and lifetime of loop initializer backing |
| #183 | Confirmed assignment regression, AR-02 |

## Decision inventory

AR-04. Each number is a baseline line containing exactly one `needs_drop`
token. **91 calls + definition + documentation = 93**. A row assigns the
primary responsibility; e.g. a store may require both release and emptying.
Names below describe the concrete result, never a new predicate on a type.

| File | Lines | Class | Replacement |
|---|---|---|---|
| function.rs | 612 | Non-drop | Unread-local use marker for the resolved slot |
| function.rs | 888,897,918,930 | Move/empty | Runtime-address guard, identical-place skip, place/value clears |
| function.rs | 1029,1033,1037 | Assignment | Pointer-store old target and saved source plan |
| function.rs | 1162,1206,1225,1276,1405 | Temporary | Discard destination release for literal, call or selected arm |
| function.rs | 1669,1919 | Assignment | Old value release and evaluation barrier |
| function.rs | 2014,2084,2146 | Move/empty | Pointee, field and place clear list |
| function.rs | 2226,2326,2354,2370,2458,2523 | Assignment | Array destination, overlap, staged replacement and arm plan |
| function.rs | 2640,2657 | Temporary | Discarded array arm destination versus existing storage |
| function.rs | 3021,3025 | Move/empty | Array arm transfer source and clear |
| function.rs | 3236,3287,3339,3358 | Assignment | Literal field store, staging and old field release |
| function.rs | 3378,3482,3923,4063 | Move/empty | Consumed addresses, take alias and projected clears |
| function.rs | 4378,4599,4632 | Move/empty | Prefix copy form and per-element storage transfer |
| guards.rs | 189,316,334,383,475,498 | Temporary | Selected refill, takeover, legal hoist or no release |
| guards.rs | 1058,1167,1289,1305,1349,1596,1633 | Move/empty | Guarded arm, row, element and literal source actions |
| guards.rs | 1962,2028,2097,2106 | Temporary | Inline guarded materialization and adoption actions |
| program.rs | 1621,2100,2132,2504,2603,2740 | Temporary | Retained projection root, fill, field and synthetic owner slots |
| program.rs | 2930,2952 | Move/empty | Initializer field transfer and clear |
| program.rs | 3517,3631,3678,3694,3730,3804,3835,4309 | Temporary | Initializer pin ownership, source takeover, registration and release boundary |
| cleanup.rs | 407,467,469,492,494,547,555,563 | Move/empty | Result storage and source clears, including borrowed out-slots |
| cleanup.rs | 694 | Assignment | Superseded pending result release |
| drop.rs | 143,155,183,266,279,328 | Drop helper | Statement and expression traversal of recorded element and field recipes |
| drop.rs | 344,351,355 | Assignment | Documentation, refinement and definition retire with the predicate |
| drop.rs | 551,564,573 | Drop helper | Concrete child dependencies of the helper graph |

### Parallel questions and sinks

| File and lines | Question → result |
|---|---|
| function.rs:1973,1993; drop.rs:350–356 | `emits_drop` and `duplicable` → replacement recipe, including #183. Distinguish storage identity from actual nonempty leaf work. |
| function.rs:691–708 | `W10004` → preserve recorded frame inputs after substitution, before filling unknown types. |
| control.rs:88–118; cleanup.rs:693–705 | Result release → record the out-edge gate and prior deferred stores in printer order, separately from path liveness. |
| drop.rs:149–160,214–231,277–287 | Growable buffer and count → select statement, expression or helper recipe before rendering. |
| drop.rs:357–360 | `is_view`, unknown, parameter and void exclusions → concrete no-work or a rejected unresolved obligation (03-01). |
| function.rs:863–865,4010; program.rs:2703 | `is_view_like` → resolved view store or retained element backing. Null-shaped arm without storage → no source clear. |
| function.rs:3577–3597,4023–4030; guards.rs:1692–1739,1772–1815 | Aliased source versus save → explicit restore, save clear and range decisions (03-02). |
| program.rs:53–102,5898–5909,6086–6176 | Field/index/fill selection and stored pin identity → initializer occurrence. Checks, overlay reads and operand pinning remain order inputs; release decisions use their resolved positions. |
| program.rs:371–457,732–779,1064–1096; expr.rs:1213–1348 | Slice discovery, environment, prototype, call instance and ABI → concrete inventory and call key (03-01). |
| function.rs:4716,4746 | `duplicable` → permitted byte/typed fill strategy; preserve compact fills |
| types.rs:103,223; calls.rs:244,248; function.rs:192; codegen.rs:1158 | `duplicable` → formal parameter passing at declaration, indirect signature, body and call |
| function.rs:1809–1891 | `holds_handle`, `viewable`, `reaches_storage` → old-read hazard for store staging; never use to classify drops |
| program.rs:1287,1293,1359,2987 | Pointer laundering, `is_lend_capable`, `stores_view_storage` → initializer retention and release boundary |
| program.rs:2965–2975,3052–3089,3116–3135,4089–4134 | Named, indirect and closure argument modes → consumed subtree vs lent pin; template source vs retained copy → distinct release points |
| function.rs:898,983,1080,2366,2858–2896,3577,5453–5479 | Exact vs address-normalized object identity → self-store, guard evaluation, restore or runtime comparison |
| function.rs:2333,2361,2977,2996,4122 | Fixed-array scratch zeroing → explicit representation step, including copy-only arrays |
| drop.rs:611–624 | Deleter map → qualified release target |
| cleanup.rs:42–112,341–349,735–738; function.rs:1313 | Scope/defer registration and inline releases → edge and statement actions |
| drop.rs:111–340,403–537; program.rs:803,5548 | Both print forms, box bodies and helper reservations → same release recipe and named inventory |
| guards.rs:1672–1823,1981,2029; expr.rs:1113–1151; function.rs:4857–4968 | Expression/statement zero and drop text → render explicit guarded steps only |

No backend `maybe_owns` or `owns_drop` call. Inspect indirect calls and new
sites again at switch; spelling predicates (`is_fixed_array`, `is_struct_view`)
are not substitute evidence of ownership. G1 has 396 IR and 442 other entries
(401 printer, 34 order, 7 drops). Compare the non-IR **set**, not just totals.

## File-size verdicts

AR-09. No project maximum. `measure`, history with rename tracking and
source inspection on 2026-12-12. Physical lines / commits (90 days = total);
depth is approximate lexical nesting with quoted C text removed. The separate
structural extractions below are outside this migration. Keep public paths
stable; new IR modules contain the migrated decisions. No split tasks.

| Path | Lines / commits | Longest function (start); depth @ line | Verdict and boundary evidence |
|---|---|---|---|
| backend/ALLOWLIST | 892 / 2 | data | Keep whole: counts 20–41 and names checked together by one exact audit |
| ir.rs | 939 / 45 | append_return_releases 896; 5@915 | Keep whole: core graph and builder 684–936 share unfinished blocks; child modules already isolate distinct contracts |
| own.rs | 2519 / 126 | check 338; 8@2172 | Separate global use collection 187–312 could become a private child. G2 needs binding origins, not global discovery changes. |
| own/lower.rs | 7991 / 185 | lower_value 91; 10@888 | Stability analysis 7815–7987 could move separately. Limit edits to lifted binding handoff, lifetime and call origins (290–350). |
| own/call.rs | 1686 / 78 | lower_call 408 | Preserve modes before place/pointee selection (1462–1542); leave intrinsic lowering separate from this work. |
| own/statements.rs | 2829 / 132 | check_return 2244 | Record call and exit origins at existing sites, including clause cleanup. Do not extract let or store checking. |
| own/loops.rs | 1143 / 48 | check_for_in 561 | Record condition-return and loop exit origins alongside the existing builder operations. Iterable lowering is a separate concern. |
| ../codegen.rs (backend root) | 2046 / 81 | new 431; 7@557 | C identifier policy 1483–1925 → names module with existing re-exports; independent header-name history |
| function.rs | 5915 / 168 | emit_statement 714; 8@1279 | Unread-local walk 5043–5138,5608–5765 → private unread module; declaration emission consumes its set |
| program.rs | 6499 / 102 | materialize_init_value 3044; 9@4539 | Hook support 5223–5444 → sibling emitter impl, shared prototype methods; separate hook history |
| guards.rs | 2303 / 73 | emit_guards 26; 10@298 | Runtime trap checks 2133–2303 → sibling impl; both expression and statement paths call them |
| cleanup.rs | 1019 / 45 | emit_return 374; 9@495 | Reachability 975–1009 shared with control.rs:110,255; separate graph helpers if still needed after migration |
| expr.rs | 2309 / 98 | constant_integer 2097; 8@1696 | Constant evaluator 1806–2309 → private constants module with sibling re-exports; independent divisor fixes |
| own/sequencing.rs | 923 / 6 | classify_operand 648; 6@297 | AST walker 174–368 (`for_each_child`, `visit_block_exprs`, `visit_expr_tree`) → `ast/walk.rs`; already used by `statement_owners.rs`, `own/program.rs` and `ir/actions/initializers.rs`. **Deferred** (AR-09) to #311; phase-3 judge recommended the split |
| codegen.rs, codegen/{cleanup,drop,function,guards,program}.rs, own/{loops,statements}.rs | 2129 / 1444 / 730 / 6092 / 2343 / 6566 / 1149 / 2855 | phase 4 touched (corrections and shadow hooks) | Legacy decision paths that phase 6 replaces with plan reads. **Deferred** (AR-09): split after the authority switch, when the retired predicates and shadow hooks are gone |
| tools/perf/bench.py | 819 / 8 | command_compare 653; 5@506 | Comparison policy 538–756 → separate comparison module; preserve imports for flag_audit and benchmark tests. **Deferred** (AR-09); phase-1 judge agreed (split preview in 05-findings) |
| tools/perf/tests/test_bench.py | 575 / 9 | measurement test 482; 5@515 | Comparison cases 198–441 could use a separate suite sharing synthetic documents. **Deferred** (AR-09); phase-1 judge agreed (split preview in 05-findings) |

Below the signal: driver, backend facade, own/flow and statement_owners,
control, calls, drop, init, test_support, types, existing codegen internals
tests and compile_time. Docs excluded. Re-measure new and changed files at
phase boundaries. Collector, instance audits and frozen tests are inputs.
