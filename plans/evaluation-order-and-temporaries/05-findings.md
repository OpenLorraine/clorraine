# Findings ledger: evaluation-order-and-temporaries

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | 1 | MAJOR | compiler/src/own/expr.rs | fixed |
| SR-001 | 1 | MAJOR | compiler/src/own/expr.rs | fixed |
| SR-002 | 1 | MAJOR | compiler/src/own/lower.rs | fixed |
| RV-004 | 1 | MAJOR | compiler/src/own/lower.rs | fixed |
| RV-002 | 1 | MINOR | compiler/tests/evaluation_order_and_temporaries_impl_test.rs | fixed |
| RV-003 | 1 | MINOR | plans/00-roadmap.md | fixed |
| MS-001 | 2 | CRITICAL | compiler/src/own/lower.rs | fixed (AR-35 (1)) |
| MS-002 | 2 | MAJOR | compiler/src/codegen/function.rs | fixed (AR-35 (10)) |
| RV2-001 | 2 | CRITICAL | compiler/src/own/lower.rs | fixed (same root as MS-001) |
| RV2-002 | 2 | MAJOR | compiler/src/own/call.rs | fixed (AR-35 (2)) |
| RV2-003 | 2 | MAJOR | compiler/src/own/sequencing.rs | fixed (AR-35 (3)) |
| RV2-004 | 2 | MAJOR | compiler/src/own/lower.rs | fixed (AR-35 (4)) |
| RV2-005 | 2 | MAJOR | compiler/src/own/statements.rs | fixed (AR-35 (5)) |
| RV2-006 | 2 | MINOR | compiler/src/own/lower.rs | fixed (AR-35 (6)) |
| RV2-007 | 2 | MINOR | compiler/tests/evaluation_order_and_temporaries_impl_test.rs | fixed |
| RV2-008 | 2 | MINOR | plans/evaluation-order-and-temporaries/99-execution-plan.md | fixed |
| SR2-001 | 2 | MAJOR | compiler/src/own/expr.rs | fixed (AR-35 (7)) |
| SR2-002 | 2 | MAJOR | compiler/src/own/expr.rs | fixed (AR-35 (7)); also fixes the pre-existing P-1 update statement |
| SR2-003 | 2 | MAJOR | compiler/src/own/sequencing.rs | fixed (AR-35 (8)) |
| SR2-004 | 2 | MAJOR | compiler/src/own/sequencing.rs | fixed (AR-35 (3)) |
| SR2-005 | 2 | MAJOR | compiler/src/own/lower.rs | pre-existing (base same); documented limitation, surfaced to the owner |
| SR2-006 | 2 | MAJOR | compiler/src/codegen/function.rs | fixed (AR-33 amended) |
| EI2-001 | 2 | MAJOR | compiler/src/own/expr.rs | fixed (AR-35 (7)) |
| EI2-P2 | 2 | MAJOR | compiler/src/own/lower.rs | fixed (AR-35 (9)); pre-existing at base |
| MS2-R1 | 2 (re-review) | MAJOR | compiler/src/codegen/function.rs | fixed (AR-35 (11)) |
| RV2-009 | 2 (re-review) | MAJOR | compiler/src/codegen/function.rs | fixed (AR-35 (11)); same root as MS2-R1 |
| RV2-010 | 2 (re-review) | MAJOR | compiler/src/own/sequencing.rs | fixed (AR-35 (14)) |
| RV2-011 | 2 (re-review) | MINOR | compiler/src/own/statements.rs | fixed (AR-35 (16)) |
| SR2-R1 | 2 (re-review) | MAJOR | compiler/src/own/sequencing.rs | fixed (AR-35 (13)) |
| SR2-R2 | 2 (re-review) | MAJOR | compiler/src/codegen/function.rs | fixed (AR-35 (12)) |
| SR2-N1 | 2 (re-review) | MINOR | compiler/src/own/call.rs | fixed (AR-35 (18)); the base write-through deviation stays (02 §Out of scope) |
| SR2-N2 | 2 (re-review) | MINOR | compiler/src/own/expr.rs | pre-existing; documented limitation |
| SR2-N3 | 2 (re-review) | MINOR | docs/known-limitations.md | fixed (row widened) |
| EI2-R1 | 2 (re-review) | MAJOR | compiler/src/own/expr.rs | fixed (AR-35 (15)) |
| EI2-R2 | 2 (re-review) | MINOR | compiler/src/own/sequencing.rs | accepted: a redundant adjacent bounds check when a call sits in a `?:` arm; no behaviour change, no benchmark path |
| MS2-IDX | 2 (re-review) | MAJOR | compiler/src/own/lower.rs | fixed (AR-35 (17)); a Phase 2 regression of `[a, b][f() - g()]` |
