# RD-02: Single drop authority and IR verifier (G2)

> **Document**: RD-02-single-drop-authority.md
> **Status**: Ready for planning — owner resolved [AR-14](00-ambiguity-register.md) after the requirements preflight (2026-12-12)
> **Created**: 2026-12-12
> **Project**: Clorraine — IR as the backend contract (#147)
> **Depends On**: RD-01
> **CodeOps Artifact Schema**: 1

---

## Feature Overview

Spec 17 §2 says every owned place carries an explicit `drop` in the IR on every path that leaves its scope, and that the emitter never re-discovers drops. Today the backend still answers type questions with `needs_drop` (93 token occurrences in `codegen` — 91 call sites plus the definition and a doc link: `function` 39, `guards` 17, `program` 16, `drop` 12, `cleanup` 9) and decides from them some releases of its own: the old value of an assigned place, superseded and reassigned temporaries, return-source emptying, conditional stores. G2 makes the IR the single authority for drops, assignment releases, temporary releases and emptying (AR-15), proves the switch with a shadow compare, and adds an IR verifier that follows spec 17's "zero is empty" model. Behavior is preserved except for listed drop-defect fixes.

**AR-14 — late IR-level monomorphization.** For `sink<T>(take value: T)` that simply returns, `sink<String>` must release `value` and `sink<i32>` must not. Today the C backend resolves that difference. G2 specializes the generic body in the IR after instance collection. The verifier and emitter consume the same concrete actions.

---

## Functional Requirements

### Must Have
- [ ] **Concrete instances** (AR-14): analyze and lower a generic body once. Reuse the existing collector's distinct instances and lifted-lambda specializations. Resolve their types and cleanup before crossing the backend boundary. Share immutable structure where practical; each instance has its own answers. (L)
- [ ] **Classification**: every one of the 93 `needs_drop` uses (and every use of `duplicable`, `emits_drop`, `maybe_owns` and similar type predicates in the backend) is classified as scope drop, assignment release, temporary release, move/emptying, drop-helper body, or a non-drop type question, with the IR fact that replaces each decision. (M)
- [ ] **Explicit IR facts**: the IR states each release the backend performs today: scope-exit drops (with the place and the drop helper or the type it derives from), the release of an assigned place's old value (spec 17 §2 `assign`, O3), temporary releases, and emptying of a moved or returned source. (L)
- [ ] **Shadow mode**: compare the new IR actions with the old backend's independent decisions at its release and emptying sites. Match by function or initializer, concrete instance (including lambda site and enclosing instance where applicable), scope or exit edge, operation, place and action kind. Preserve order and multiplicity; exclude the label-discovery walk with output suppressed. Report every disagreement, including a missing or extra instance. Run over `spec/tests/{corpus,run,staged}`, `examples/**`, `benchmarks/**` and the fuzzer smoke matrix on every profile where they build. (M)
- [ ] Resolve every disagreement before the switch. Fix IR defects in the front end. For a backend defect, record the issue, regression test, expected C difference and explicit owner approval before changing output. (L)
- [ ] **The switch**: the backend translates concrete IR actions, including initializer cleanup, the fields and elements to release and any helper required. It does not specialize function bodies or decide ownership. Supply concrete calling-convention facts where removing a predicate also affects parameter passing (e.g. by pointer or by value). (L)
- [ ] **IR verifier** (AR-10, AR-14): check every emitted body, including each concrete specialization, against spec 17 §4–§6:
  - every owned place has a drop or an explicit transfer on every path that leaves its scope through the cleanup ladder (return, break, continue, falling off the end);
  - a transfer empties the source where required before later cleanup, including guarded transfers. Check execution order: store a return value before its cleanup ladder, and account for a pending result superseded by `defer`;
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

### Specialization
- Preserve discovery order, deduplication and identity, including closure site and enclosing instance. A lifted lambda independent of the enclosing type arguments still has one shared emission. Preserve `E10305` and its bounds (96 levels, 1,024 type nodes, 4,096 combined function/struct instances). Never specialize or verify a rejected partial set.
- Resolve ownership-relevant projections, loop element placeholders, nullable arms and temporary fills (including guarded fills) in the IR. An unresolved cleanup obligation is an internal compiler error before emission in any build. It must never default to a copy or skipped release. This is separate from the debug verifier; a legitimate `null` or an unrelated opaque type is not itself an unresolved obligation.
- No runtime type descriptors, generic dispatch, ownership flags, extra allocations or type-dependent runtime branches. Existing null, alias and control-flow checks retain their semantics.

### Verifier
- Derive obligations from concrete places, parameter modes and transfers independently of the actions being checked. Distinguish borrowed slots, deleter parameters and adopted temporaries from local owners.
- Compiled under `cfg(debug_assertions)`, so debug builds and every test suite run it; release `clc` has no verifier cost (AR-10).
- Deterministic: the same program gives the same verdict and report text.
- Its failure is a panic with the fixed text `internal compiler error: IR verifier: <invariant> in <function> at <IR position>`; clc's panic handling re-raises it (exit status 101); no output file (AR-10).

---

## Integration Points

### With RD-01
- Uses the facade and the emission-diff tool. New instance data uses the `ir` tag; the non-IR surface may only shrink (AR-09).

### With RD-03
- RD-03 extends the verifier with the statement-level-effects invariant and uses the vbcc metric.

---

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
|---|---|---|---|---|
| G2-batch issues | Close all; triage | Triage | The authority fixes a class | AR-06 |
| Verifier build | Release too; debug assertions only | Debug assertions; internal error | No release cost; never emits C from a broken IR | AR-10 |
| #46 | Moves too; drops and emptying | Drops and emptying; moves split | Keeps G2 bounded | AR-15 |
| Generic drops | A: late IR specialization; B: instance-conditional IR drops | A: specialize before the backend | The verifier sees exactly the actions the backend translates | AR-14 |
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
2. [ ] The shadow comparison reports zero unresolved disagreements before the switch. A test that swaps the cleanup actions of two instances fails even when the program-wide counts match. Each resolved disagreement is recorded with its outcome.
3. [ ] After the switch the G1 `drops` entries are gone. The facade, including every `TypeTable` view and every `raw` item's `pub` surface, exposes none of the drop-deciding predicates (`needs_drop`, `duplicable`, `emits_drop`, or an accessor computing the same answer). The backend consumes concrete instances and spells the helpers the IR names; it cannot reclassify generic drops or source emptying.
4. [ ] The emission-diff tool (base = the G2 plan baseline) shows byte-identical C on all four profiles, including forced drop helpers, except for the explicitly approved differences in criterion 2. Spec-test fragments require a separate ruling per case (AR-16).
5. [ ] Verifier unit tests on hand-built IR: a missing drop on a `break` path, a double release of a non-empty value, and a read of a moved-from place each produce the named invariant; a conditional move followed by a scope-exit drop, an early exit past an unassigned owner (spec 17 §4), and a drop of a partially moved struct each pass. One driver-level test through a forcing switch that exists only with debug assertions shows stderr containing the fixed internal-error text (after the panic header), exit status 101, and no output file.
6. [ ] With the verifier on, `cargo test --workspace`, `make asan`, `make ubsan`, `make drop-helpers` and `make fuzz-smoke` pass with no verifier report. Removing only one owning instance's required source emptying while retaining the transfer and subsequent drop fails verification for that instance.
7. [ ] `make bench-compare` against the G2 baseline passes the 1% guard, now including vbcc text size. Measure release `clc` wall time and peak resident memory before and after on `make bench-compile` and a substantial generic body with hundreds of distinct owning and copyable instances. Record debug `cargo test --workspace` wall time too (compiler measurements have no threshold).
8. [ ] #46 carries a comment with G2's evidence and a link to the new move-decision issue; every snapshotted G2-batch issue is closed with a test or re-batched with a recorded reason.
9. [ ] The plan closes with `make verify`.
10. [ ] Security requirements verified: sanitizer legs green; no new dependency.
11. [ ] Before emission, inspect one generic body used at `String`, `i32` and a view type, including a repeated call and a type-dependent lifted lambda. Assert one specialization per distinct instance, exactly-once release of live owners, emptying only on owning transfers and no cleanup of integers or views. Cover reassignment, a projected or guard-filled temporary and a returned source. A malformed instance with an unresolved obligation stops both debug and release builds before any C is written.
