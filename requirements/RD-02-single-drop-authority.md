# RD-02: Single drop authority and IR verifier (G2)

> **Document**: RD-02-single-drop-authority.md
> **Status**: Draft (revised after preflight iterations 1–3) — one named deferral (AR-14) blocks this RD's plan
> **Created**: 2026-12-12
> **Project**: Clorraine — IR as the backend contract (#147)
> **Depends On**: RD-01
> **CodeOps Artifact Schema**: 1

---

## Feature Overview

Spec 17 §2 says every owned place carries an explicit `drop` in the IR on every path that leaves its scope, and that the emitter never re-discovers drops. Today the backend still answers type questions with `needs_drop` (93 token occurrences in `codegen` — 91 call sites plus the definition and a doc link: `function` 39, `guards` 17, `program` 16, `drop` 12, `cleanup` 9) and decides from them some releases of its own: the old value of an assigned place, superseded and reassigned temporaries, return-source emptying, conditional stores. G2 makes the IR the single authority for drops, assignment releases, temporary releases and emptying (AR-15), proves the switch with a shadow compare, and adds an IR verifier that follows spec 17's "zero is empty" model. Behavior is preserved except for listed drop-defect fixes.

> **⏸ Open owner decision (AR-14):** generic bodies are lowered once and monomorphized in the backend, so a `T`-typed place's drop is decided per instance there. Before this RD's `make-plan` the owner chooses IR-level monomorphization or an IR instance-conditional drop resolved by a pure type fact. Criteria 2, 3, 4, 5 and 6 depend on that choice (how a `T`-typed place is released and whether the verifier treats it as owned).

---

## Functional Requirements

### Must Have
- [ ] **Classification**: every one of the 93 `needs_drop` uses (and every use of `duplicable`, `emits_drop`, `maybe_owns` and similar type predicates in the backend) is classified as scope drop, assignment release, temporary release, move/emptying, drop-helper body, or a non-drop type question, with the IR fact that replaces each decision. (M)
- [ ] **Explicit IR facts**: the IR states each release the backend performs today: scope-exit drops (with the place and the drop helper or the type it derives from), the release of an assigned place's old value (spec 17 §2 `assign`, O3), temporary releases, and emptying of a moved or returned source. (L)
- [ ] **Shadow mode**: before the switch, the compiler records, for every function, the IR's releases and the backend's releases as comparable records (function, scope or exit edge, place, release kind), the backend side captured where it writes a release; it reports each disagreement; run over `spec/tests/{corpus,run,staged}`, `examples/**`, `benchmarks/**` and the fuzzer smoke matrix on every profile where they build. (M)
- [ ] Every shadow disagreement is resolved before the switch: an IR defect is fixed in the ownership stage; a backend defect gets an issue and its intended C change is listed. (L)
- [ ] **The switch**: the backend performs a release only from an IR fact and has no decision of its own; the drop-deciding type predicates leave the facade (RD-01 record tag RD-02). (L)
- [ ] **IR verifier** (AR-10), checking, against spec 17 §4–§6:
  - every owned place has a drop or an explicit transfer on every path that leaves its scope through the cleanup ladder (return, break, continue, falling off the end);
  - a drop targets a place that is live or provably empty (moved from, emptied, or zero-initialized at declaration) — dropping an empty place is valid (spec 17 §5);
  - no read of a moved-from place before it is re-initialized, except by its drop;
  - no release of the same non-empty value twice;
  - exempt: paths that abort without the ladder (`panic`, a failed `assert`, runtime traps E11210–E11212, calls to `never` functions);
  - in scope: statement temporaries (`ReleaseTemp`), conditionally registered `defer` entries, and field-level partial moves (P3). (L)
- [ ] The verifier's statement is reviewed by the semantics reviewer against spec 17 §4–§6 before this RD's plan is executed. (S)
- [ ] **vbcc size** (AR-17): `bench.py` measures the vbcc text-section size of the benchmark fixtures and `bench-compare` includes it in the 1% guard; the baseline is recorded before G3 starts. (M)
- [ ] **#46** (AR-15): the backend's remaining move decisions are filed as a new issue linked from #46; #46 is commented with G2's evidence and stays open until both parts are done. (S)
- [ ] **Batch triage** (AR-06): the G2 plan snapshots the G2-batch issue list (source and date) at its baseline; each issue is closed with a test when the authority removes its cause, else re-batched with a reason. (M)

### Should Have
- [ ] The shadow compare stays available as a debug switch until G2's close-out, then is removed with the old decision sites.

### Won't Have (Out of Scope)
- Backend move decisions beyond emptying (new issue, AR-15).
- Evaluation-order or temporary changes, and the statement-level-effects invariant (RD-03; #147 listed it for phase 2, AR-01).
- Fixing every G2-batch issue (AR-06).

---

## Technical Requirements

### Verifier
- Compiled under `cfg(debug_assertions)`, so debug builds and every test suite run it; release `clc` has no verifier cost (AR-10).
- Deterministic: the same program gives the same verdict and report text.
- Its failure is a panic with the fixed text `internal compiler error: IR verifier: <invariant> in <function> at <IR position>`; clc's panic handling re-raises it (exit status 101); no output file (AR-10).

---

## Integration Points

### With RD-01
- Uses the facade and the emission-diff tool; removes the predicates tagged RD-02 from the allowlist.

### With RD-03
- RD-03 extends the verifier with the statement-level-effects invariant and uses the vbcc metric.

---

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
|---|---|---|---|---|
| G2-batch issues | Close all; triage | Triage | The authority fixes a class | AR-06 |
| Verifier build | Release too; debug assertions only | Debug assertions; internal error | No release cost; never emits C from a broken IR | AR-10 |
| #46 | Moves too; drops and emptying | Drops and emptying; moves split | Keeps G2 bounded | AR-15 |
| Generic drops | Decide now; defer | Defer to this RD's plan | Needs a design choice | AR-14 |
| vbcc | Drop from guard; add metric | Add metric | AR-05 relies on it | AR-17 |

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

1. [ ] The classification table covers all 93 `needs_drop` uses and every other drop-deciding predicate use in the backend, each with its replacing IR fact.
2. [ ] The shadow compare over the inputs above reports 0 unresolved disagreements before the switch (generic places per AR-14); every resolved one is listed with its outcome.
3. [ ] After the switch (generic places per AR-14), the facade, including every `TypeTable` view and every `raw` item's `pub` surface, exposes none of the drop-deciding predicates (`needs_drop`, `duplicable`, `emits_drop`, or an accessor computing the same answer), so the backend cannot call them; drop-helper bodies spell helpers the IR names.
4. [ ] The emission-diff tool (base = the G2 plan baseline) shows byte-identical C for every accepted program except those listed under criterion 2's backend defects.
5. [ ] Verifier unit tests on hand-built IR: a missing drop on a `break` path, a double release of a non-empty value, and a read of a moved-from place each produce the named invariant; a conditional move followed by a scope-exit drop, an early exit past an unassigned owner (spec 17 §4), and a drop of a partially moved struct each pass. One driver-level test through a forcing switch that exists only with debug assertions shows stderr containing the fixed internal-error text (after the panic header), exit status 101, and no output file.
6. [ ] With the verifier on, `cargo test --workspace`, `make asan`, `make ubsan`, `make drop-helpers` and `make fuzz-smoke` pass with no verifier report.
7. [ ] `make bench-compare` against the G2 baseline passes the 1% guard, now including vbcc text size; release `clc` compile time on `make bench-compile` inputs and the debug `cargo test --workspace` wall time are measured and recorded before and after (no threshold).
8. [ ] #46 carries a comment with G2's evidence and a link to the new move-decision issue; every snapshotted G2-batch issue is closed with a test or re-batched with a recorded reason.
9. [ ] The plan closes with `make verify`.
10. [ ] Security requirements verified: sanitizer legs green; no new dependency.
