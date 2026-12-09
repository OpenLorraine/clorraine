# Findings Ledger: v1.5.0 Candidate Fixes

| Finding | Phase | Severity | Area | Ruling |
|---------|-------|----------|------|--------|
| SR-001 | 1 | MAJOR | own/instance_check.rs comparison_report | fixed |
| SR-002 | 1 | MAJOR | sema/expr.rs imported_or_qualified_enum | fixed |
| SR-003 | 1 | MINOR | sema/ops.rs record_literal_beside_member; CHANGELOG | fixed |
| SR-004 | 1 | MINOR | own/instance_check.rs docs | fixed |
| SR-005 | 1 | MINOR | CHANGELOG | fixed |
| RV-001 | 1 | MINOR | own/instance_check.rs operation_instance_type | fixed |
| RV-002 | 1 | MINOR | own/instance_check.rs docs | fixed |
| RV-003 | 1 | MINOR | plans 99 task 1.3.1 | fixed |
| RV-004 | 1 | MINOR | docs/known-limitations.md (#246) | fixed |
| SR-001 (p2) | 2 | MAJOR | sema/ops.rs check_assign compound null | fixed |
| RV-001 (p2) | 2 | MINOR | plans 99 task 2.3.2 text | fixed |
| RV-001 (p3) | 3 | MINOR | docs/known-limitations.md macro scope | fixed |
| RV-002 (p3) | 3 | MINOR | codegen.rs clash order | fixed |
| RV-003 (p3) | 3 | MINOR | codegen.rs docs | fixed |
| RV-004 (p3) | 3 | MINOR | plans/independent-assessment probe 050 | deferred |
| EI-1 (p3) | 3 | MINOR | c_macros.txt suffix over-approximation | accepted |
| EI-2 (p3) | 3 | MINOR | docs/known-limitations.md vbcc row | fixed |
| SR-001 (p3) | 3 | MINOR | spec/14 E11101 wording | deferred |
| RV-001 (p4) | 4 | MINOR | runtime shims Read ferror pre-check | fixed |
| RV-002 (p4) | 4 | MINOR | known limitations statement | fixed |
| SR-001 (p4, amiga) | 4 | MINOR | std.amiga.dos seek error state (#256) | fixed |
| SR-002 (p4, amiga) | 4 | MINOR | candidate_fixes_impl_test comment | fixed |
| RV-001 (p5) | 5 | MAJOR | tools/gate run.sh placement | fixed |
| RV-002 (p5) | 5 | MINOR | tools/gate/gate.py comment | fixed |
| RV-003 (p5) | 5 | MINOR | tools/gate/tests comment | fixed |
| SR-001 (p5, amiga) | 5 | MAJOR | vbcc configuration path (AR-22) | fixed |
| SR-002 (p5, amiga) | 5 | MAJOR | tools/gate run.sh (same as RV-001) | fixed |
| SR-003 (p5, amiga) | 5 | MINOR | bench-shape/smoke-test leg placement (#257) | deferred |
| RV-001 (close-out) | 6 | MINOR | CHANGELOG #240 vbcc names; KL #243 row | fixed |
| RV-002 (close-out) | 6 | MINOR | CHANGELOG case-label Breaking marker | fixed |
| RV-003 (close-out) | 6 | MINOR | KL #148 row | fixed |
| SR-001 (close-out) | 6 | MINOR | CHANGELOG label claim; KL #258 | fixed |
| SR-002 (close-out) | 6 | MINOR | KL #236 comparison form | fixed |
| SR-001 (close-out, amiga) | 6 | MINOR | CHANGELOG/KL vbcc scope | fixed |
| SR-002 (close-out, amiga) | 6 | MINOR | std.amiga.dos seekFile doc | fixed |
