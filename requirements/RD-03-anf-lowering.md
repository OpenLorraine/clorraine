# RD-03: A-normal-form lowering (G3)

> **Document**: RD-03-anf-lowering.md
> **Status**: Draft — one named deferral (AR-04) blocks this RD's plan
> **Created**: 2026-12-12
> **Project**: Clorraine — IR as the backend contract (#147)
> **Depends On**: RD-02
> **CodeOps Artifact Schema**: 1

---

## Feature Overview

IR expressions are still trees (`Call`, `Binary`, `Conditional`, `Template`, `Closure`), so evaluation order and the C shape of effectful expressions are settled in the backend. G3 sequences every effectful subexpression into an IR temporary in source order (spec 04 §3) and lowers templates, closures and intrinsics in the IR, so the backend only prints. Unlike G1 and G2, G3 may change emitted C where it sequences effects (AR-05).

> **⏸ Open owner ruling (AR-04):** how spec/17-codegen.md §2 states the A-normal-form statement set — whether runtime checks become a statement of their own and how temporaries are stated. This must be ruled before this RD's `make-plan`.

---

## Functional Requirements

### Must Have
- [ ] After lowering, no IR expression contains a call, an update (`++`/`--`), an assignment, or another effect except as the whole right-hand side of a statement; effects appear in source order (spec 04 §3). (L)
- [ ] Templates, closures (including captures) and intrinsics are lowered to plain IR statements and values; the backend has no template, closure or intrinsic lowering of its own. (L)
- [ ] The IR verifier (RD-02) gains the invariant "effects only at statement level". (S)
- [ ] Every accepted program's observable output is unchanged: corpus goldens, run tests, `make differential`, fuzzer goldens, FS-UAE gate lines (AR-05). (M)
- [ ] Emitted C may change where effects are sequenced; affected emitted-C pins are rewritten in G3 only, each with the reason (AR-05, AR-11). (M)
- [ ] Code size and instruction counts stay within the 1% bench guard on m68k GCC and vbcc (`make bench-compare`, `make bench-shape`). (M)
- [ ] The facade loses the front-end items the backend used for order and lowering decisions. (S)

### Should Have
- [ ] Temporaries get stable, deterministic names so emitted C stays reproducible (`determinism` suite).

### Won't Have (Out of Scope)
- The typed C printer (RD-04).
- Optimizations beyond what the 1% guard requires.

---

## Technical Requirements

- Sequencing follows spec 04 §3 exactly; any case the spec leaves open is an owner ruling before the plan, not an implementation choice.
- The statement set follows the AR-04 ruling.

---

## Integration Points

### With RD-02
- Extends the verifier; keeps the drop authority (temporaries that own values get IR drops).

### With RD-04
- The printer receives IR with statement-level effects only.

---

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
|---|---|---|---|---|
| Emitted C | Byte-identical until G4; may change under guards | May change under guards | Temporaries are the point of ANF | AR-05 |
| §2 ruling | Rule now; defer | Defer to this RD's plan | Only G3 needs it | AR-04 |

---

## Security Considerations

- **Data sensitivity**: N/A.
- **Input validation**: N/A — no new input.
- **Authentication & authorization**: N/A.
- **Injection risks**: N/A.
- **Encryption needs**: N/A.
- **Rate limiting**: N/A.
- **Infrastructure**: N/A. Evaluation-order defects are correctness and memory-safety risks in emitted programs; sanitizer legs and the fuzzer are the evidence.

---

## Acceptance Criteria

1. [ ] The verifier's statement-level-effects check passes on every program of the corpus, run tests, examples, benchmarks and the fuzzer smoke matrix, and a negative IR fixture with a call nested in a binary operand produces the internal compiler error.
2. [ ] Order tests: for `f(a(), b())`, `x[i()] = g()`, `t = $"{a()}{b()}"`, `c ? a() : b()`, `a() && b()`, the program's printed side-effect order equals spec 04 §3's order on host and hosted-amiga.
3. [ ] Corpus goldens, `make differential`, fuzzer seed goldens and every FS-UAE gate line are unchanged.
4. [ ] `make bench-compare` against the G3 baseline passes the 1% guard for m68k GCC and vbcc code size and the vamos instruction count.
5. [ ] Every rewritten emitted-C pin is listed in the plan with the reason; no pin outside the sequencing change is touched.
6. [ ] The backend contains no lowering of templates, closures or intrinsics (named functions listed in the plan are deleted).
7. [ ] Security requirements verified: sanitizer legs and `make fuzz-smoke` green.
