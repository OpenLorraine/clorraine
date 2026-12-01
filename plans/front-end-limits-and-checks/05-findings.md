# Findings Ledger: Front-end limits and checks

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | 1 | MAJOR | parse/expr.rs placeholder speculation | fixed (AR-33; ST-76) |
| RV-002 | 1 | MINOR | docs/known-limitations.md | fixed |
| RV-003 | 1 | MINOR | parse/mod.rs descent guard | accepted |
| RV-004 | 1 | MINOR | parse/expr.rs | fixed |
| PE-1 | 1 | MINOR | parse/expr.rs placeholder diagnostics | fixed (with RV-001) |
| SR-001 | 1 | MINOR | parse/types.rs speculative type levels | deferred (#160; known limitation) |
| MS-none | 1 | — | memory safety | no findings |
| RV-005 | 1 | MAJOR | parse/expr.rs placeholder speculation (re-review) | fixed (AR-33 revision) |
| RV-006 | 1 | MINOR | parse/expr.rs placeholder lexer diagnostics (re-review) | fixed |
| RV-001 | 2 | MINOR | sema/call.rs explicit check at a wrong count | fixed |
| RV-002 | 2 | MINOR | ir/mono.rs trip name | fixed |
| RV-003 | 2 | MINOR | docs/known-limitations.md §24 | fixed |
| RV-004 | 2 | MINOR | own.rs early-return pin | fixed (mutant-checked) |
| SR-001 | 2 | MINOR | sema/call.rs result-type cap | fixed |
| SR-002 | 2 | MINOR | sema/call.rs double report | fixed |
| SR-003 | 2 | MINOR | sema/call.rs (same as RV-001) | fixed |
| SR-004 | 2 | MINOR | sema/call.rs comment; CHANGELOG; §24 | fixed |
| SR-P01 | 2 | MINOR | sema/call.rs inferred self-call (pre-existing) | deferred (known limitation §24) |
| EI-001 | 2 | MINOR | sema/call.rs qualified self-call match | fixed |
| MS-P01 | 2 | CRITICAL | types/table.rs duplicable_at (pre-existing) | deferred (#161; known limitation) |
| MS-P02 | 2 | MINOR | codegen/function.rs type_reaches_storage_in (pre-existing) | deferred (#162; known limitation) |
| RV-001 | 3 | MAJOR | sema/expr.rs, sema/call.rs cast operands | fixed (pins in sema/tests.rs) |
| RV-002 | 3 | MINOR | sema/mod.rs flush double report | fixed (has_any_error_at) |
| SR-001 | 3 | MINOR | sema/ops.rs float/bool operand (same root as RV-002) | fixed |
| SR-002 | 3 | MINOR | CHANGELOG.md | fixed |
| SR-003 | 3 | MINOR | docs/known-limitations.md #155 row | fixed |
| PE-1 | 3 | MINOR | sema/ops.rs generic operand in an i32 instance (pre-existing) | deferred (#163; known limitation) |
| PE-2 | 3 | MINOR | consts enum vs const fold (pre-existing) | deferred (#165) |
| PX-1 | 3 | MINOR | sema/call.rs T(7) cast (pre-existing) | deferred (#164; known limitation) |
| MS-none | 3 | — | memory safety | no findings |
| EI-none | 3 | — | emission integrity | no findings |
| RV-003 | 3 | MAJOR | sema/ops.rs float/bool release of a negated literal (re-review) | fixed (no third review; pinned) |
| RV-004 | 3 | MINOR | sema/ops.rs comment (re-review) | fixed |
| PX-2 | 3 | MINOR | sema/ops.rs bool == integer (pre-existing) | deferred (#166; known limitation) |
| PX-3 | 3 | MINOR | sema/call.rs imported enum cast (pre-existing) | deferred (#150 comment; §8 row corrected) |
| RV-001 | 4 | MAJOR | spec/07 §4 intro, spec/03 move table, spec/lineage.md | fixed (AR-36) |
| SR-001 | 4 | MAJOR | spec/03 §4, STR-11, O4 conditional wording | fixed (AR-36) |
| RV-002 | 4 | MINOR | docs/known-limitations.md #157 row | fixed |
| SR-002 | 4 | MINOR | docs/known-limitations.md #150 row | fixed (#150 comment) |
| SR-003 | 4 | MINOR | known-limitations release point | fixed |
| SR-004 | 4 | MINOR | spec/03 §4 take parameter | fixed |
| SR-005 | 4 | MINOR | spec/03 §4 state rules scope | fixed |
| RV-003 | 4 | MINOR | 99 task 4.2.1 count | fixed |
| RV-004 | 4 | MINOR | front_end_limits_spec_test.rs format! | fixed |
| RV-005 | 4 | MINOR | known-limitations #157 row: early release depends on an owned argument, not dot syntax (re-review) | fixed |
| MS-none | 4 | — | memory safety | no findings (the one leak is the existing #110 row) |
| MS-none | 5 | — | memory safety | no findings; pre-existing duplicate `case` values emit invalid C → #167 with a known-limitations row |
| SR-001 | 5 | MINOR | `embed` inside a non-constant form reports only E10224 | docs §25 narrowed |
| SR-002 | 5 | MINOR | ch13 module `let`/local `const` vs ch04 §16; E10213 help; README `staged` wording | pre-existing conflict, owner ruling needed; recorded on #158 |
| SR-003 | 5 | MINOR | §25 workaround for a module `const` array literal | fixed ("in a `let`") |
| RV-001 | 5 | MINOR | 99 header progress and time stamp | fixed |
| RV-002 | 5 | MINOR | folder and `require_constant` doc comments omit E90006 (and E10202) | fixed |
| RV-003 | 5 | MINOR | another non-constant operand folded first wins over E90006 | docs §25 narrowed |
| RV-004 | 5 | MINOR | a lambda body in a `case` label inherits the constant context, so its `embed` loses E10213 (E10224 remains) | accepted: same as a module `const` initializer on the base; still rejected, nothing false reported |
