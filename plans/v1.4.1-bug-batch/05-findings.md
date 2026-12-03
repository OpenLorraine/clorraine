# Findings ledger: v1.4.1 bug batch

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | T-08.11 | MAJOR | compiler/src/sema/call.rs | fixed |
| RV-002 | T-08.11 | MINOR | compiler/tests/v141_bug_batch_spec_test.rs | accepted |
| RV-003 | T-08.11 | MINOR | docs/known-limitations.md | fixed |
| SA-001 | T-08.11 | MAJOR | compiler/src/sema/call.rs | fixed |
| SA-002 | T-08.11 | MAJOR | compiler/src/own | deferred |
| SR-001 | T-08.11 | MAJOR | compiler/src/sema/call.rs | fixed |
| SR-002 | T-08.11 | MAJOR | compiler/src/sema/expr.rs | deferred |
| PE-001 | T-08.11 | MAJOR | compiler/src/sema/call.rs | fixed |
| PE-002 | T-08.11 | MAJOR | compiler/src/own/instance_check.rs | deferred |
| RV-004 | T-08.11 | MINOR | compiler/src/sema/call.rs | fixed |
| RV-005 | T-08.11 | MINOR | docs/known-limitations.md | fixed |

Key: RV = correctness review, SA = memory-safety audit (SA-001 is its MEM-001, SA-002 its PRE-001 → #202), SR = semantics review (SR-002 is its SR-P1–P4 → #203), PE = emission-integrity audit (PE-001 is its EMI-001, PE-002 its PRE-2 → #204). RV-001, SA-001, SR-001, and PE-001 are one defect: a dot call on a member path (`c.v.len()`) was rejected after the #189 fix; fixed by `drop_dot_call_member` with the spec case `should_keep_accepting_a_dot_call_on_a_member_path`. Deferred rows are pre-existing on v1.4.0 and filed. Authority for the fix choice: AI, delegated by --auto-design (technical correction inside the approved #189 scope); no finding was waived.

Re-review of 660efac9 (one pass): no critical or major finding. RV-004 (its RV-001: `check_call` lost its doc comment) and RV-005 (its RV-002: the #203 row must cover every dot call on a member path) are fixed; #203 is widened by comment.
