# Findings: Per-Instance Check Completion

> **Document**: 05-findings.md
> **Parent**: [Index](00-index.md)
> **Status**: Complete — all seven phases closed.

## Phase Findings

| Finding | Phase | Severity | Area | Disposition |
|---------|-------|----------|------|-------------|
| SR-001 | 1 | MAJOR | sema/ops.rs | fixed (user ruling 2026-12-06: fix in Phase 1) |
| SR-002 | 1 | MINOR | own/instance_check.rs | fixed (user ruling: fix now) |
| RV-001 | 1 | MINOR | own/instance_check.rs | fixed (same root as SR-002) |
| RV-002 | 1 | MINOR | own/instance_check.rs | fixed (user ruling: fix now) |
| SR-P1 | 1 | pre-existing | own/instance_check.rs | deferred: filed #225, known-limitations row added |
| SR-P2 | 1 | pre-existing | own/instance_check.rs | deferred to Phase 2 (#220) |
| SR-P3 | 1 | pre-existing | codegen | deferred: open #221 |
| SR-P4 | 1 | pre-existing | own/instance_check.rs | deferred: filed #226, known-limitations row added |
| RV-003 | 2 | MAJOR | known-limitations | fixed: #224 row widened to nested arithmetic (docs only; prime directive); #224 commented |
| RV-004 / SR-005 | 2 | MINOR | own/instance_check.rs | fixed: a literal beside an untyped rejected operation keeps its default type and is fit-checked there |
| RV-005 | 2 | MINOR | sema/ops.rs | fixed: the default fit honours the hex/binary full `u32` width (`fits_default`) |
| RV-006 / SR-006 | 3 | MAJOR | own/instance_check.rs | fixed: a condition on a generic operation value is judged by what the operator gives it (never `bool` when accepted); #224 rows narrowed back; #224 commented |
| RV-008 | 4 | MAJOR | sema/{expr,call}.rs | fixed: a dot call through a provenance local drops the call member (`d.twice()`, `d.v.inc()`) |
| SR-008 | 4 | MAJOR | known-limitations | fixed: #199 rows state `i32` emission (float truncation, struct build failure) and the unchecked uses; #199 commented; AR-25 and release roadmap updated |
| RV-009 / SR-009 | 5 | MAJOR | own/instance_check.rs, sema/ops.rs | fixed: index steps report `E10209` and `E10216`; reads wrapped in `unsafe` reach every operand audit |
| RV-010 / SR-010 | 5 | MINOR | own/instance_check.rs | fixed: a raw index outside `unsafe` reports `E10602` |
| SR-011 | 5 | MINOR | own/instance_check.rs | fixed: the walk reports a later missing member or index error before an earlier `unsafe` gate |
| SR-012 | 5 | MAJOR | sema/{expr,ops}.rs, own/instance_check.rs | fixed after re-review (no third pass): a destination value or `?:` arm wrapped in `unsafe` is judged through its read (`OpaqueMemberUse.read`, `then_read`/`else_read`) |
| SR-013 | 5 | MINOR | own/instance_check.rs | fixed after re-review: an out-of-range index also reports a later missing member |
| SR-014 | 6 | MAJOR | sema/ops.rs | fixed: arithmetic resolves a `-`/`~`/shift of a member read through the read (`-c.v + 4`) |
| SR-015 / RV-011 | 6 | MINOR | own/instance_check.rs | fixed: a hex/binary literal beside a float member uses its full default width (no false `E10202`) |
| RV-007 | 3 | pre-existing | own/instance_check.rs | deferred to #224 (per-instance result type of an operation, AR-27): unary over a fallback-typed operation; row widened, issue commented |
| SR-P5 | 2 | pre-existing | sema/ops.rs | deferred: filed #227 (compound store not checked per instance), known-limitations row added |

## Review Log

| Review | Scope | Result | Date |
|--------|-------|--------|------|
| correctness-reviewer (generic fallback, brief loaded) | Phase 1 diff | 0 critical/major, 2 minor (RV-001, RV-002) | 2026-12-06 |
| semantics-reviewer (generic fallback, brief loaded) | Phase 1 diff | 1 major (SR-001), 1 minor (SR-002), 3 pre-existing | 2026-12-06 |
| Phase 1 gate, pre-fix | `make verify` | pass (52 min) | 2026-12-06 |
| Phase 1 gate, post-fix | `make check && make ubsan` (AR-28) | pass, 193 suites | 2026-12-06 |
| correctness-reviewer (generic fallback) | Phase 2 diff | 1 major (docs gap, RV-003), 1 minor (RV-004) | 2026-12-06 |
| semantics-reviewer | Phase 2 diff | 1 minor (= RV-004), pre-existing compound gap filed #227 | 2026-12-06 |
| Phase 2 gate | `make gate BASE=9041ef79` → check + ubsan | pass | 2026-12-06 |
| correctness-reviewer re-review (one pass) | Phase 2 fix diff | RV-003/RV-004 resolved; 1 minor (RV-005, fixed and verified by targeted tests, no third pass) | 2026-12-06 |
| Phase 3 gate | `make gate BASE=e1758343` → check + ubsan | pass | 2026-12-06 |
| correctness-reviewer | Phase 3 diff | 1 major (RV-006) | 2026-12-06 |
| semantics-reviewer | Phase 3 diff | clean code; 1 minor docs (= RV-006 shape) | 2026-12-06 |
| correctness-reviewer re-review (one pass) | Phase 3 fix diff | clean; one older unary gap folded into #224 | 2026-12-06 |
| Phase 4 gate | `make gate BASE=032509e9` → check + ubsan | pass | 2026-12-06 |
| correctness-reviewer | Phase 4 diff | 1 major (RV-008) | 2026-12-06 |
| semantics-reviewer | Phase 4 diff | clean code; 1 major docs (SR-008) | 2026-12-06 |
| correctness-reviewer re-review (one pass) | Phase 4 fix diff | clean | 2026-12-06 |
| Phase 5 gate | `make gate BASE=f669d6ef` → check + ubsan | pass | 2026-12-06 |
| correctness-reviewer | Phase 5 diff | 1 major (RV-009), 1 minor (RV-010) | 2026-12-06 |
| semantics-reviewer | Phase 5 diff | 1 major (SR-009), 2 minor (SR-010, SR-011) | 2026-12-06 |
| Phase 6 gate | `make gate BASE=e625c607` → check + ubsan | pass | 2026-12-06 |
| correctness-reviewer | Phase 6 diff | clean (one pre-existing hex note = SR-015) | 2026-12-06 |
| semantics-reviewer | Phase 6 diff | 1 major (SR-014), 1 minor (SR-015) | 2026-12-06 |
| Close-out gate | `make verify && make asan` | pass (verify: all legs passed; asan clean), 67 min | 2026-12-07 |
| semantics-reviewer re-review (one pass) | Phase 6 fix diff | clean | 2026-12-06 |
| semantics-reviewer re-review (one pass) | Phase 5 fix diff | fixes confirmed; SR-012 (major) and SR-013 remained, fixed and verified by targeted suites and probes | 2026-12-06 |
| semantics-reviewer re-review (one pass) | Phase 1 fix diff | clean: SR-001, SR-002, RV-001, RV-002 resolved; one pre-existing gap filed as #226 | 2026-12-06 |

## Close-out Summary

- **Result:** 31/31 tasks. The specification suite `compiler/tests/per_instance_check_completion_spec_test.rs`
  has 71 cases, each defect case recorded red before its fix; module-local tests in
  `own/instance_check.rs` cover the new records, verdicts, resolvers, and lookups.
- **Gates:** each phase closed with `make gate` (selected `make check` + `make ubsan`, AR-28);
  the close-out ran `make verify` (all legs passed) and `make asan` (clean) on 2026-12-07.
- **Reviews:** every phase had the correctness and semantics reviewers (generic subagents with
  the repository briefs; the named agents were not available) plus one re-review of each fix
  diff. Every critical/major finding was fixed; no finding was waived.
- **Issues fully addressed:** #212, #213, #216, #220 (no remaining known-limitations rows).
- **Issues narrowed, kept open (post-G4, AR-25–AR-27):** #199 (the local is emitted as `i32`),
  #203 (valid dot-call dispatch), #217 (`i32` result typing at non-`i32` integer members).
- **Filed during execution:** #224 (mixed generic operation as an operand), #225 (literal beside
  a parameter at a float instance), #226 (generic pointer arithmetic outside `unsafe`), #227
  (generic compound assignment store); each has a known-limitations row.
- **Known divergences kept by the plan:** a wide literal beside a float member keeps its sole
  `E10202` (PF-003); concrete-checker cascades (#222) are not repeated.
- **Tooling added on the owner's request:** `make gate` (`tools/gate/`), roadmap T-12.
