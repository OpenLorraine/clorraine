# Review findings: v1.5.0 Candidate follow-ups

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | 1 | MAJOR | loop and `defer` kept owners | accepted, fixed (AR-16); re-review: closed |
| SR-001 | 1 | MINOR | Breaking note completeness | accepted, docs fixed |
| MS-001 | 2 | MINOR | fault after a closed stdout reader | accepted, documented |
| RV-001 / SR-001 (close-out) | 3 | MAJOR | struct stores carrying a view through a raw parameter | accepted, fixed (AR-17) |
| SR-002 (close-out) | 3 | MINOR | field store reading an aliased old value | accepted, #129 row extended |
| SR-003 (close-out) | 3 | MINOR | Breaking list completeness | accepted, reworded as examples |
| RV-002 (close-out) | 3 | MINOR | register count and stamp | accepted, fixed |
| RV-003 (close-out) | 3 | MAJOR | non-literal view-carrying values through a raw parameter | accepted: conditional fixed, named local and call result documented under #283 (AR-18) |
| MS-F1, MS-F2, MS-F3 (close-out) | 3 | MAJOR, MINOR, MAJOR | nested conditional view, member of owning call, owning struct conditional | F1 and F2 fixed; F3 documented under #283 (AR-19) |
| EI-M1, EI-M2 (close-out) | 3 | MINOR | scalar call argument walked; view field of an owning result | M1 fixed (walk only view-holding or owning arguments); M2 documented as a conservative rejection |

## Phase 1

**Correctness review (`de87c869..5ce3a3e0`).** R2 and R3 are clean: no false rejection in about 33 base/head probes, every `write_place` caller covered, the structural `.len` path keeps `E10024`. RV-001: a kept owner made in a loop iteration is replaced by the next iteration, so `(*pa)[i] = view(stringOf("x"))` in a `while` was an accepted use-after-free in the function's own storage, which the new docs claimed rejected. Fixed by AR-16; three ST-01 rows pin the loop, constant-pointer loop, and `defer` shapes.

**Memory-safety audit.** No defect introduced: about 80 probes; every newly accepted R2/R3 owning store runs ASan-clean, every generated-owner view through a parameter or prefix target reports `E10030`. Pre-existing, outside the phase: the `defer` raw-store use-after-free (commented on #121; closed for raw stores by AR-16), a leak when a `String` is passed to a generic `take v: T` at `T = str` (filed #291, documented), and a local-alias read of an empty value (commented on #129).

**Correctness re-review of the RV-001 fix (`5ce3a3e0..0d0ed4ef`).** Closed: the three new rows are red on `5ce3a3e0` and green on `0d0ed4ef`; the reviewer's loop reproductions (`*q = …; q = q + 1`, a pointer declared in the loop, `for (borrow e in ps) { *e.p = … }`) each report one `E10030`; `kept_owner` is read only by the raw-store check, so loop and `defer` owners elsewhere are unaffected.

**Semantics review.** R1–R3 follow the frozen spec at every traced stage (52 base/head probes, generic instances, lambdas, the stage cutoff, evaluation order, all four profiles); `spec/` is unchanged. SR-001 (minor): the **Breaking** note and the #283 limitation text omitted a call argument's view stored through a parameter, capture, global, or call result and read before the function returns, which ran clean; both pages and the changelog now list it.

**Emission-integrity audit.** No findings: 1,968 corpus jobs and 19,592 inline-program jobs on four profiles, every program accepted by both byte-identical with no status change; 77 variant probes, all newly accepted ones strict-build and match on `vamos`, newly rejected ones write no C. Pre-existing, outside the phase: a `volatile` global's address drops the qualifier and a run-time integer converted to a raw pointer fails the host build (commented on #150, documented); an `unsafe` prefix does not cover a dereference inside the store's pointer expression (filed #292, documented).

**Phase 1 gate** (`make gate BASE=c6a3cb65`, tree `790d609c` at `cf8af563`): `check`, `ubsan` (22 suites), `asan` (50 suites); 8,651 Rust test passes; snapshot unchanged.

## Phase 2

**Correctness review (`d2021d6c..6878b62a`).** No findings. The four ST-06 tests fail against the old shim (SIGABRT, exact stderr line, empty stdout) and pass with the fix; every host abort path goes through `cl_trap` or `cl_panic`; the Amiga and freestanding shims are unchanged and already correct; no oracle depended on lost stdout.

**Memory-safety audit.** No defect: seven programs in six stdout modes and five sanitizer suites are clean. MS-001 (minor): when the stdout reader has already exited, the new flush raises `SIGPIPE` before the fault line reaches stderr (exit 141 instead of 134). Accepted and documented on the authoritative limitations page; ignoring `SIGPIPE` needs POSIX definitions the C99 shim does not use, and writing stderr first would reverse merged output.

**Phase 2 gate** (`make gate BASE=23c82dad`, tree `32b0c86b` at `6878b62a`): `check`, `ubsan` (22 suites), `asan` (50 suites), `corpus-amiga`, `differential`; 8,663 Rust test passes; snapshot unchanged.

## Close-out

**Whole-diff correctness review (`de87c869..8b963988`).** The suite was red on the base (33 of 33 R1–R4 rows fail, 16 controls pass) and green on head, also under ASan and UBSan. RV-001 (major): R1 checked only view-like targets, so a struct holding a view array stored through a raw parameter (`p[0] = Holder { names: [view(stringOf("t")), "u"] }`, `unsafe *p = …`, `p.h = …`) was newly accepted by R2/R3 and was a use-after-free, or a leak with a bare `stringOf`. Fixed by AR-17. RV-002 (minor): the register's count and stamp were stale; fixed.

**Whole-diff semantics review.** R3 and R4 match the spec; `spec/` is unchanged. SR-001 (major) is RV-001. SR-002 (minor): an implied `p.s = clone(r.s)` with `r` aliasing `p` reads the cleared old value, as the raw-local form already did on the base; the #129 row now names it. SR-003 (minor): the Breaking list is reworded as examples and adds stores whose view is never read. Pre-existing: the copy-capture `p.f` rejection (`E10402`) is added to the #290 row.

**Re-review of the AR-17 fix (`8b963988..3bbc4b90`).** RV-001 closed: every reported struct shape reports one `E10030`; eleven owning, generic, non-literal and kept-owner controls stay accepted and sanitizer-clean. RV-003 (major): R2 also reaches non-literal values that hold a generated owner's view (a named local, a call result, a conditional of literals). The conditional is now walked; the named local and the call result are documented as part of the #283 residual (their explicit twins were already accepted on the base).

**Whole-diff memory-safety audit (`de87c869..f5f8c0d7`).** R2/R3 owning stores, static and owning conditionals, R4 fault paths, and the suite under both sanitizers are clean. F1 (major): a conditional view in a literal through a raw parameter was a use-after-free; F2 (minor): a member of an owning call in a literal leaked; both fixed by AR-19. F3 (major): a conditional of owning struct literals with a view field is moved in through a generated owner of struct type; documented under #283 with its pre-existing explicit twin.

**Whole-diff emission-integrity audit (`de87c869..d1101025`).** No critical or major finding: 1,968 corpus and 20,724 inline jobs on four profiles, no status or diagnostic change; Amiga and freestanding units byte-identical; host units differ only in the R4 shim lines; every newly accepted probe strict-builds and runs sanitizer-clean, and newly rejected ones write no C. EI-M1: the nested walk also followed a scalar argument (`pickN(count(stringOf("abc")))`); now only arguments that can hold a view or own storage are walked, and a suite control pins it. EI-M2: a view-typed field of an owning call result (`*pv = mkRec().name[0]`) is rejected although safe; listed among the conservative rejections on the authoritative page and on #283.
