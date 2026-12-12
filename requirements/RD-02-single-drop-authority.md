# RD-02: Single drop authority and IR verifier (G2)

> **Document**: RD-02-single-drop-authority.md
> **Status**: Draft
> **Created**: 2026-12-12
> **Project**: Clorraine — IR as the backend contract (#147)
> **Depends On**: RD-01
> **CodeOps Artifact Schema**: 1

---

## Feature Overview

Spec 17 §2 says every owned place carries an explicit `drop` in the IR on every path that leaves its scope and that the emitter never re-discovers drops. Today the emitter still decides drops itself with `needs_drop` (93 uses in `codegen`), next to the ownership stage's own decisions, so the two can disagree and a disagreement is a leak or a double release. G2 makes the IR the single drop authority (#46): the backend emits exactly the drops the IR records, a shadow compare proves the switch, and an IR verifier guards the invariants in every debug and test build.

---

## Functional Requirements

### Must Have
- [ ] Shadow mode: before the switch, the compiler records the IR's drops and the backend's `needs_drop` decisions side by side for every function and reports each disagreement (function, place, path); run over the spec corpus and run tests, `examples/**`, `benchmarks/**` and the fuzzer smoke matrix. (M)
- [ ] Every disagreement found in shadow mode is resolved before the switch: an IR defect is fixed in the ownership stage; a backend defect is recorded (issue) and its intended C change listed. (L)
- [ ] The switch: the backend emits a drop only from an IR drop (or a drop helper the IR names) and has no drop decision of its own; the `needs_drop` decision sites in the backend are deleted. (L)
- [ ] The IR verifier (AR-10) runs after lowering in debug and test builds and checks: every owned place is dropped exactly once on every path that leaves its scope (return, break, continue, falling off the end; `panic`/`assert` failure paths excepted, as they abort without the cleanup ladder per spec 04 §11); no read of a moved-from place before it is re-initialized; no drop of a moved-from or never-initialized place. (L)
- [ ] A verifier violation is an internal compiler error naming the function, the invariant and the IR position; no C is written. (S)
- [ ] Emitted C is byte-identical for every program where the shadow compare agreed; any C change is limited to the recorded backend defects, each with a test. (M)
- [ ] The facade loses its drop-related front-end items (RD-01 AR-09); `ir` items may be added. (S)
- [ ] #46 is closed; the G2 plan triages the G2-batch issues: an issue whose cause the authority removes is closed with a test, any other is re-batched with a reason (AR-06). (M)

### Should Have
- [ ] The shadow compare stays available as a debug switch until G2's close-out, then is removed with the old sites.
- [ ] `make drop-helpers` and the fuzzer's ASan/UBSan legs run with the verifier on.

### Won't Have (Out of Scope)
- Evaluation-order or temporary changes (RD-03).
- The statement-level-effects invariant (RD-03 adds it to the verifier).
- Fixing every G2-batch issue (AR-06).

---

## Technical Requirements

### Drop facts
- The IR states, per drop, the place and the drop helper (or the type the helper is derived from); the backend maps that to C without consulting ownership or type facts about whether to drop.

### Verifier
- Debug-assertion builds and `cargo test` builds only; release `clc` has no verifier cost (AR-10).
- Deterministic: the same program gives the same verdict and the same report text.

---

## Integration Points

### With RD-01
- Uses the facade; removes the drop-deciding front-end items from it.

### With RD-03
- RD-03 extends the verifier with the statement-level-effects invariant.

---

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
|---|---|---|---|---|
| G2-batch issues | Close all 28; triage | Triage | The authority fixes a class; unrelated defects keep their own plans | AR-06 |
| Verifier | Release too; debug/test only | Debug/test only, ICE | No release cost; never emits C from a broken IR | AR-10 |

---

## Security Considerations

- **Data sensitivity**: N/A.
- **Input validation**: N/A — no new input.
- **Authentication & authorization**: N/A.
- **Injection risks**: N/A.
- **Encryption needs**: N/A.
- **Rate limiting**: N/A.
- **Infrastructure**: N/A. The phase reduces memory-safety risk in emitted programs (leaks, double releases); `make asan`, `make ubsan` and `make drop-helpers` are the evidence.

---

## Acceptance Criteria

1. [ ] The shadow compare over the corpus, run tests, examples, benchmarks and the fuzzer smoke matrix (all four profiles where they build) reports 0 unresolved disagreements before the switch; every resolved one is listed in the plan with its outcome.
2. [ ] After the switch, `grep -c needs_drop` over `compiler/cbackend/src` is 0 (93 uses in `codegen` at 2026-12-12), and no other backend function decides whether a place is dropped.
3. [ ] A base/head emission diff (base = the G2 plan baseline) shows byte-identical C for every accepted program except the programs listed under criterion 1's backend defects.
4. [ ] Verifier negative tests: an IR fixture that omits a drop on a `break` path, one that drops a place twice, and one that reads a moved-from place each produce the internal compiler error naming the invariant, and no C file.
5. [ ] With the verifier on, `cargo test --workspace`, `make asan`, `make ubsan`, `make drop-helpers` and `make fuzz-smoke` pass with no verifier report.
6. [ ] `make bench-compare` against the G2 baseline passes the 1% guard; release `clc` compile time on `make bench-compile` inputs is measured and recorded before and after (no threshold is set).
7. [ ] #46 is closed with evidence; every G2-batch issue is closed with a test or re-batched with a recorded reason.
8. [ ] Security requirements verified: sanitizer legs green; no new dependency.
