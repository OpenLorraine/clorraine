# Review findings: v1.5.0 Candidate follow-ups

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | 1 | MAJOR | loop and `defer` kept owners | accepted, fixed (AR-16); re-review: closed |
| SR-001 | 1 | MINOR | Breaking note completeness | accepted, docs fixed |

## Phase 1

**Correctness review (`de87c869..5ce3a3e0`).** R2 and R3 are clean: no false rejection in about 33 base/head probes, every `write_place` caller covered, the structural `.len` path keeps `E10024`. RV-001: a kept owner made in a loop iteration is replaced by the next iteration, so `(*pa)[i] = view(stringOf("x"))` in a `while` was an accepted use-after-free in the function's own storage, which the new docs claimed rejected. Fixed by AR-16; three ST-01 rows pin the loop, constant-pointer loop, and `defer` shapes.

**Memory-safety audit.** No defect introduced: about 80 probes; every newly accepted R2/R3 owning store runs ASan-clean, every generated-owner view through a parameter or prefix target reports `E10030`. Pre-existing, outside the phase: the `defer` raw-store use-after-free (commented on #121; closed for raw stores by AR-16), a leak when a `String` is passed to a generic `take v: T` at `T = str` (filed #291, documented), and a local-alias read of an empty value (commented on #129).

**Correctness re-review of the RV-001 fix (`5ce3a3e0..0d0ed4ef`).** Closed: the three new rows are red on `5ce3a3e0` and green on `0d0ed4ef`; the reviewer's loop reproductions (`*q = …; q = q + 1`, a pointer declared in the loop, `for (borrow e in ps) { *e.p = … }`) each report one `E10030`; `kept_owner` is read only by the raw-store check, so loop and `defer` owners elsewhere are unaffected.

**Semantics review.** R1–R3 follow the frozen spec at every traced stage (52 base/head probes, generic instances, lambdas, the stage cutoff, evaluation order, all four profiles); `spec/` is unchanged. SR-001 (minor): the **Breaking** note and the #283 limitation text omitted a call argument's view stored through a parameter, capture, global, or call result and read before the function returns, which ran clean; both pages and the changelog now list it.

**Emission-integrity audit.** No findings: 1,968 corpus jobs and 19,592 inline-program jobs on four profiles, every program accepted by both byte-identical with no status change; 77 variant probes, all newly accepted ones strict-build and match on `vamos`, newly rejected ones write no C. Pre-existing, outside the phase: a `volatile` global's address drops the qualifier and a run-time integer converted to a raw pointer fails the host build (commented on #150, documented); an `unsafe` prefix does not cover a dereference inside the store's pointer expression (filed #292, documented).

**Phase 1 gate** (`make gate BASE=c6a3cb65`, tree `790d609c` at `cf8af563`): `check`, `ubsan` (22 suites), `asan` (50 suites); 8,651 Rust test passes; snapshot unchanged.
