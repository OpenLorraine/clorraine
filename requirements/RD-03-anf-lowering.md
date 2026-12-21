# RD-03: A-normal-form lowering and runtime checks in the IR (G3)

> **Document**: RD-03-anf-lowering.md
> **Status**: Executing — plan `plans/anf-lowering` (36/38 tasks; #345 Slice 1 complete — `Materialize` and backend guard traversal retired; covering gate legs passed; residual closure/closure-call/template/text/panic carriers open; Phase 5 commit `7174df8f`; `make verify` passed)
> **Created**: 2026-12-12
> **Project**: Clorraine — IR as the backend contract (#147)
> **Depends On**: RD-02
> **CodeOps Artifact Schema**: 1

---

## Feature Overview

IR expressions are still trees (`Call`, `Binary`, `Conditional`, `Template`, `Closure`, `ClosureCall`, `Intrinsic`), and the backend still decides the runtime guards (index, division, float conversion; `codegen/guards.rs`), so evaluation order, guards and the C shape of effectful expressions are settled in the backend. G3 sequences every effectful subexpression into an IR temporary in source order (spec 04 §3), lowers templates, closures and intrinsics in the IR, and makes the runtime checks IR statements (AR-18). Unlike G1 and G2, G3 may change emitted C where it sequences effects (AR-05), and fixes the order defects deferred to it.

> **§2/§11 ruling (AR-04, resolved by the owner 2026-12-17):** `spec/17-codegen.md` §2 adds a `check` runtime-check statement (E11210–E11212; abort before the guarded operation without the cleanup ladder) and states that A-normal-form temporaries are ordinary IR places written with `assign` and released by explicit `drop`. §11 maps one source statement to one source line: the sequenced temporaries and checks are attributed to that line.

---

## Functional Requirements

### Must Have
- [ ] After lowering, no IR expression contains a call, an update (`++`/`--`), an assignment or another effect except as the whole right-hand side of a statement; effects appear in source order (spec 04 §3, including compound assignment's single target evaluation, §4). (L)
- [ ] Templates, closures (with captures) and intrinsics are lowered to plain IR statements and values; the backend has no template, closure or intrinsic lowering of its own. (L)
- [ ] **Runtime checks** (AR-18, AR-04): index, division and conversion guards (E11210–E11212) are `check` IR statements; the backend makes no guard decision. (L)
- [ ] The IR verifier (RD-02) gains the invariant "effects only at statement level". (S)
- [ ] **Output** (AR-05, AR-18): corpus goldens, run-test outputs, `make differential`, fuzzer seed goldens and FS-UAE gate lines are unchanged; program output changes only for listed programs that break spec 04 §3 or §9 today — at least #128 (struct-literal field order), #132 (raw-dereference argument order) and #133 (a discarded index skips its bounds fault) — each with a test. (M)
- [ ] Emitted C may change where effects are sequenced; affected implementation-test pins are rewritten in G3 only, each with the reason; spec-test C fragments are preserved, and any spec-test change needs the owner's ruling per case, listed in the plan before execution (AR-16). (M)
- [ ] **Stable temporary numbering** (spec 17 §11): temporaries are numbered deterministically; the `determinism` suite is extended with an ANF-heavy program and a generic one. (S)
- [ ] Code size and instruction counts stay within the 1% bench guard on m68k GCC and vbcc (AR-17) and the vamos instruction count. (M)
- [ ] The facade loses the accessors tagged RD-03 (order and lowering decisions). (S)
- [ ] **Batch triage** (like AR-06): the G3 plan snapshots the G3-batch issues at its baseline (at least #128, #132, #133) and closes each with a test or re-batches it with a reason. (S)

- [ ] **Size spike** (AR-23): before the plan, a spike measures m68k GCC and vbcc text size of full sequencing on the benchmarks (today `own/sequencing.rs` pins operands only where order is observable); the result feeds the plan. (S)

### Should Have
- [ ] None beyond the Must list.

### Won't Have (Out of Scope)
- The typed C printer (RD-04).
- Optimizations beyond what the 1% guard requires.

---

## Technical Requirements

- Sequencing follows spec 04 §3 and §4 exactly; a case the spec leaves open is an owner ruling before the plan.
- The statement set and line mapping follow the AR-04 ruling.

---

## Integration Points

### With RD-02
- Extends the verifier; keeps the drop authority (temporaries that own values get IR drops); uses the vbcc metric.

### With RD-04
- The printer receives IR whose effects and checks are statements.

---

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
|---|---|---|---|---|
| Emitted C | Byte-identical until G4; may change under guards | May change under guards | Temporaries are the point of ANF | AR-05 |
| Output rule | Every output unchanged; goldens unchanged with listed fixes | Goldens unchanged, listed fixes | #128/#132/#133 must change | AR-18 |
| Runtime checks | Leave in backend; IR statements | IR statements | #147 boundary | AR-18 |
| §2/§11 ruling | Rule now; defer | Ruled 2026-12-17: `check` statement, temporaries as `assign`, one source statement → one source line | Spec 17 §2/§11 updated before the plan | AR-04 |
| Spec-test C | Rewrite; preserve with rulings | Preserve; per-case ruling | Spec tests are the oracle | AR-16 |

---

## Security Considerations

- **Data sensitivity**: N/A.
- **Input validation**: N/A — no new input.
- **Authentication & authorization**: N/A.
- **Injection risks**: N/A.
- **Encryption needs**: N/A.
- **Rate limiting**: N/A.
- **Infrastructure**: N/A. Evaluation-order and guard defects are correctness and memory-safety risks in emitted programs (#133 skips a bounds check); sanitizer legs and the fuzzer are the evidence.

---

## Acceptance Criteria

1. [ ] The verifier's statement-level-effects check passes on every program of the corpus, run tests, examples, benchmarks and the fuzzer smoke matrix; a negative IR fixture with a call nested in a binary operand produces the named invariant.
2. [ ] `evaluation_order_and_temporaries_spec_test` and `eval_emission_integrity_spec_test` pass on every leg; new order tests cover, with the printed order spec 04 §3/§4 gives: `x[i()] += g()` (target evaluated once), a struct literal with effectful fields (#128), `fs[i()](a())`, `useS(*(pickP(p)), next())` (#132), and a discarded `names[j];` that faults with E11211 when `j` is out of range (#133).
3. [ ] Corpus goldens, run-test outputs, `make differential`, fuzzer seed goldens and every FS-UAE gate line are unchanged, except the listed programs' outputs.
4. [ ] `make bench-compare` against the G3 baseline passes the 1% guard for m68k GCC and vbcc text size and the vamos instruction count.
5. [ ] Every rewritten implementation pin is listed with its reason; no spec-test expectation changes without a recorded owner ruling.
6. [ ] The backend contains no template, closure, intrinsic or guard lowering (the removed functions are listed in the plan); the facade lost every accessor tagged RD-03.
7. [ ] The extended `determinism` suite passes.
8. [ ] The plan closes with `make verify`.
9. [ ] Security requirements verified: sanitizer legs and `make fuzz-smoke` green.
