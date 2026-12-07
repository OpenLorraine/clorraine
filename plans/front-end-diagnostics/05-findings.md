# Findings Ledger: Front-End Diagnostics

| Finding | Phase | Severity | Area | Ruling |
|---------|-------|----------|------|--------|
| SR-001 | 1 | MAJOR | sema/ops.rs check_assign, ++ | fixed |
| SR-002 | 1 | MAJOR | sema/expr.rs module_type_path | fixed |
| SR-003 | 1 | MAJOR | sema/ops.rs adapt_literal (AR-40) | fixed |
| SR-004 | 1 | MINOR | sema/ops.rs adapt_literal | fixed |
| SR-005 | 1 | MINOR | own/instance_check.rs docs | fixed |
| SR-006 | 1 | MINOR | known-limitations (#230, #231) | fixed |
| RV-001 | 1 | MAJOR | sema/ops.rs check_assign (= SR-001) | fixed |
| RV-002 | 1 | MAJOR | sema/expr.rs module_type_path (= SR-002) | fixed |
| RV-003 | 1 | MAJOR | sema/ops.rs adapt_literal (= SR-003) | fixed |
| RV-004 | 1 | MINOR | sema/expr.rs, own/instance_check.rs docs | fixed |
| RV-101 | 1 | MINOR | sema/expr.rs reports_module_type_path | fixed (Phase 2 start) |
| RV-102 | 1 | MINOR | stacked-negation site pin | fixed (Phase 2 start) |
| RV-201 | 2 | MAJOR | sema/stmt.rs check_distinct_label (target ABI folder) | fixed |
| RV-202 | 2 | MINOR | sema/stmt.rs E10230 span | fixed |
| SR-201 | 2 | MINOR | case label conversion (#233) | deferred |
| SR-202 | 2 | MINOR | sema/stmt.rs bool labels | fixed |
| RV-301 | 2 | MINOR | E10230 span end not pinned | fixed (Phase 3 start) |
| SR-301 | 3 | MAJOR | consts/deps.rs by-value walk (= RV-401) | fixed |
| RV-401 | 3 | MAJOR | consts/deps.rs false cycles | fixed |
| RV-402 | 3 | MAJOR | sema/items.rs require_constant duplicate | fixed |
| SR-302 | 3 | MINOR | consts/deps.rs type parameter scope | fixed |
| RV-501 | 3 | MAJOR | consts/deps.rs function-field extents (AR-44) | fixed |
| RV-502 | 3 | MINOR | consts/deps.rs offsetof slowdown (AR-44) | fixed |
| SR-401 | 4 | MAJOR | sema/mod.rs written types in generic functions (= RV-601) | fixed |
| SR-402 | 4 | MAJOR | own/instance_check.rs written-type parts | fixed |
| RV-601 | 4 | MAJOR | generic return literal | fixed |
| SR-403 | 4 | MINOR | sema/items.rs inferred-context skip (= RV-602) | deferred |
| RV-602 | 4 | MINOR | sema/items.rs inferred-context skip | deferred |
| RV-701 | 4 | MINOR | own/instance_check.rs report site doc | fixed |
| SR-501 | 5 | MAJOR | own/instance_check.rs declared-raw E10602 | fixed |
| RV-801 | 5 | MINOR | own/instance_check.rs compound integer += raw | fixed |
| SR-502 | 5 | MINOR | one report per operation site (= RV-802) | fixed |
| RV-802 | 5 | MINOR | one report per operation site | fixed |
| SR-503 | 5 | MINOR | compound E10602 span | fixed |
| SR-504 | 5 | MINOR | rejected-operand skip test | fixed |
| RV-803 | 5 | MINOR | known-limitations #235 | fixed |
| RV-F01 | 6 | MINOR | CHANGELOG examples already rejected at the base; #193 enum→enum exception | fixed |
| RV-F02 | 6 | MINOR | sema/expr.rs `is_type_param_path` → `is_type_name_path` | fixed |
| RV-F03 | 6 | MINOR | sema/mod.rs stale size-site comments (signature types) | fixed |
| SR-F01 | 6 | MINOR | negated hex beside a generic float member read judged by bit pattern | deferred (#237, limitations row; `c.v` wording narrowed) |
| SR-F02 | 6 | MINOR | CHANGELOG `lib.W.v` message | fixed |
