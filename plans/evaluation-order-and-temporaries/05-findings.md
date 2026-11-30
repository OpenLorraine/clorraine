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
| SR2-005 | 2 | MAJOR | compiler/src/own/lower.rs | pre-existing (base same); documented limitation, kept by the owner's ruling (2026-11-29); filed at close-out |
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
| MS3-F1 | 3 | CRITICAL | compiler/src/own/statement_owners.rs | fixed (AR-37 (1)); ST-68 |
| MS3-F2 | 3 | MAJOR | compiler/src/own/statement_owners.rs | fixed (AR-37 (2)); ST-69 |
| SR3-001 | 3 | CRITICAL | compiler/src/own/statement_owners.rs | fixed (AR-37 (2), (3)); ST-69, ST-70; handle-reinterpretation residual documented (spec/03 §8) |
| RV3-001 | 3 | MAJOR | compiler/src/own/statement_owners.rs | fixed (same as SR3-001) |
| PIN3-GCC15 | 3 | MAJOR | compiler/src/codegen/control.rs | fixed (AR-37 (6)); impl `flatsplit` |
| MS3-F3 | 3 | MINOR | compiler/src/own/statement_owners.rs | fixed (AR-37 (4)); ST-71 |
| RV3-002 | 3 | MINOR | docs/known-limitations.md | fixed |
| SR3-002 | 3 | MINOR | site/language/ownership.md | fixed |
| RV3-003 | 3 | MINOR | plans/evaluation-order-and-temporaries/00-ambiguity-register.md | fixed |
| RV3-004 | 3 | MINOR | compiler/tests/evaluation_order_and_temporaries_impl_test.rs | fixed; impl `drift` |
| RV3-005 | 3 | MINOR | compiler/src/own/statements.rs | fixed (AR-37 (5)) |
| EI3-001 | 3 | CRITICAL | compiler/src/own/loops.rs | fixed (AR-37 (8)); ST-72, ST-75 (also RV3-007) |
| EI3-002 | 3 | MAJOR | compiler/src/codegen/control.rs | fixed (AR-37 (6)); impl `flatsplit`; m68k GCC 16.2 `-Werror` clean |
| EI3-003 | 3 | MINOR | compiler/src/own/statement_owners.rs | fixed (AR-37 (9)) |
| EI3-005 | 3 | MINOR | docs/known-limitations.md | fixed |
| SR3-R1 | 3 | MAJOR | compiler/src/own/program.rs | fixed by the user's ruling (AR-37 (7)); ST-74 |
| RV3-006 | 3 | MAJOR | compiler/src/borrow.rs | fixed (AR-37 (3), (7)); ST-73 |
| RV3-008 | 3 | MINOR | docs/known-limitations.md | fixed (§2) |
| MS3-R1 | 3 | MINOR | compiler/src/own/program.rs | fixed (AR-37 (7)); ST-74 |
| MS4 | 4 | — | memory-safety audit | clean (no Phase 4 defect); pre-existing filed: #109, #110, comments on #106 and #108 |
| RV4-001 | 4 | CRITICAL | compiler/src/codegen/program.rs | fixed (AR-38 (9)); ST-80 (also SR4-001) |
| RV4-P1 | 4 | MAJOR | compiler/src/codegen/program.rs | fixed (AR-38 (10)); ST-82 (also EI4-F2) |
| RV4-P2 | 4 | MAJOR | compiler/src/codegen/program.rs | fixed (AR-38 (11)); ST-83 (also EI4-F4) |
| RV4-P3 | 4 | MAJOR | compiler/src/codegen/program.rs | fixed (AR-38 (12)); ST-84 (also SR4-002, EI4-F3) |
| SR4-003 | 4 | MAJOR | compiler/src/codegen/program.rs | fixed (AR-38 (13)); ST-85 |
| EI4-F1 | 4 | MAJOR | compiler/src/codegen/program.rs | fixed (AR-38 (15)); impl freestanding case |
| EI4-P1 | 4 | MAJOR | compiler/src/own/call.rs | fixed (AR-38 (17)); ST-86 (pre-existing, function-body order) |
| EI4-P2 | 4 | MINOR | compiler/src/codegen/program.rs | fixed (AR-38 (16)); ST-87 |
| SR4-PE2 | 4 | MINOR | compiler/src/own/program.rs | fixed (AR-38 (14)); ST-81 |
| RV4-002 | 4 | MINOR | compiler/tests/evaluation_order_and_temporaries_spec_test.rs | fixed (AR-38 (18)); ST-79 (also SR4-004, EI4 minor) |
| RV4-003 | 4 | MINOR | plans/evaluation-order-and-temporaries/99-execution-plan.md | fixed (modification set) |
| RV4-O1/O2 | 4 | — | pre-existing | filed #111, #112 |
| SR4-PE1 | 4 | — | pre-existing | filed #113 |
| MS4-R1 | 4 | CRITICAL | compiler/src/codegen/program.rs | fixed (AR-38 (19)); ST-88 (re-review finding, no further re-review) |
| RV4-R1 | 4 | MAJOR | compiler/src/codegen/program.rs | fixed (AR-38 (20)); ST-89; issue #116 (pre-existing) |
| SR4-R | 4 | — | semantics re-review | clean |
| EI4-R | 4 | — | emission re-review | clean; 🟡 doc wording fixed; pre-existing leaks: comment on #110, issue #117 |
