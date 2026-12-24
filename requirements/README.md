# Clorraine compiler — Requirements Documents

> **Project**: Clorraine — the IR as the C backend's only contract (#147, gate batches G1–G4)
> **Status**: Complete — [preflight passed with notes](00-preflight-report.md); all 23 ambiguity rows are resolved (AR-14 for RD-02, AR-04 for RD-03, and AR-19a/AR-19b for RD-04 ruled 2026-12-22). RD-01..RD-03 are complete; RD-04 is ready for its plan.
> **Created**: 2026-12-12
> **Architecture**: std-only Rust workspace (`clc`, `clc-ir`, `clc-front`, `clc-cbackend`), emitting one C99 translation unit per program for four profiles
> **CodeOps Artifact Schema**: 1

---

## Overview

The compiler decides evaluation order, moves, drops, runtime checks and high-level lowering partly in the ownership stage's typed IR and partly again in the C emitter, which also reads the AST and the semantic tables. The v1.x defect history (163 memory-safety and 118 invalid-C defects fixed shape by shape) comes from that split. These requirements make the typed IR the only input of the C backend, in four phases that each keep the compiler shippable.

C stays the target. The backend becomes replaceable because the boundary removes per-shape decisions from it, not because a second backend is planned.

## Minimum-Sufficient Baseline

**Original goal:** the C backend reads only the IR; no drop, order or lowering decision remains in it (#147).

**Smallest viable design:** four phases on the existing IR: a rustc-enforced backend boundary behind one facade of view types (RD-01), the IR as the single authority for drops and releases with a verifier (RD-02), A-normal-form lowering and runtime checks in the IR (RD-03), and a typed C printer that ends the facade's front-end part (RD-04).

**Excluded support machinery:** an IR interpreter (AR-03); a second backend; external crates or build scripts (AR-11); a full front-end crate split before the facade empties (AR-02).

**Approved complexity:** Three crates (AR-02/AR-07) and late specialization of recorded generic instances in the IR (AR-14).

## Domain Glossary

| Term | Definition |
|---|---|
| IR | The ownership stage's typed control-flow representation (`compiler/ir/src/graph.rs`, spec/17-codegen.md §2) |
| Backend | The C emitter (`compiler/cbackend/src/codegen*`), its C name data and the C runtime shims |
| Monomorphization | Specializing a generic body for each distinct set of concrete type arguments the program uses |
| Facade | Until G4, the one module of `clc-front` through which `clc-cbackend` reached the front end. G4 replaced it with the crate `clc-ir`, the only member the backend depends on |
| Drop authority | The single place that decides which owned places are released where |
| Shadow compare | Running the old and new decision side by side and comparing them before switching |
| IR verifier | A debug/test-build check of IR invariants after lowering |
| A-normal form (ANF) | IR where every effectful subexpression is sequenced into a temporary in source order |
| Typed C printer | A small typed C syntax tree that the backend builds and prints, instead of formatting strings |
| Emitted-C pin | An implementation test that asserts emitted C text |

## Document Index

| # | Document | Description | Depends On |
|---|---|---|---|
| **AR** | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions | — |
| **RD-01** | [Backend boundary](RD-01-backend-boundary.md) | G1: `clc-front` / `clc-cbackend` / `clc` crates, facade allowlist | — |
| **RD-02** | [Single drop authority](RD-02-single-drop-authority.md) | G2: concrete IR instances, explicit releases, shadow compare, IR verifier (#46) | RD-01 |
| **RD-03** | [A-normal-form lowering](RD-03-anf-lowering.md) | G3: effects sequenced in the IR; templates, closures, intrinsics lowered | RD-02 |
| **RD-04** | [Typed C printer](RD-04-typed-c-printer.md) | G4: backend reads only the IR; typed C tree (#45); `ir` crate | RD-03 |

## Dependency Graph

```
RD-01 (G1 boundary) → RD-02 (G2 drops) → RD-03 (G3 ANF) → RD-04 (G4 printer, ir crate)
```

## Suggested Implementation Order

| Phase | Documents | Description |
|---|---|---|
| **G1** | RD-01 | Boundary and allowlist; behavior-preserving (release cut 1.6.0 or later, with G2). Entry condition met (AR-20) |
| **G2** | RD-02 | Specialize in the IR and resolve cleanup before emission; preserve behavior except for explicitly approved drop-defect fixes |
| **G3** | RD-03 | Sequencing and runtime checks; may change emitted C under guards; fixes the listed order defects (1.7.0 or later, with G4) |
| **G4** | RD-04 | Printer and `ir` crate; gate complete |

## Key Architecture Decisions

| Decision | Choice | Rationale |
|---|---|---|
| Boundary enforcement | Leaf backend crate behind one facade of view types (AR-02, AR-13, AR-22) | rustc plus the boundary test bound field, method and path reach; avoids a premature `types`/`ir` crate |
| Crate names | `clc`, `clc-front`, `clc-cbackend` (AR-07), and `clc-ir` since G4 | Top crate keeps the `clc` library name, so tests and imports keep working |
| Facade growth | Non-IR part only shrinks; IR items may be added (AR-09) | The IR legitimately grows as it takes over decisions |
| Generic instances | Lower once, specialize in the IR and share immutable structure where practical (AR-14) | The verifier and emitter consume the same concrete cleanup actions |
| Verifier | Debug assertions; internal error on violation; spec 17 "zero is empty" model (AR-10, AR-21) | No release cost; in debug and test builds a broken invariant never becomes C |
| G3 emitted C | May change under the 1% guard and unchanged program output (AR-05) | Temporaries are the point of ANF |
| §2/§11 ruling | Ruled 2026-12-17: `check` runtime-check statement, temporaries as `assign`, one source statement maps to one source line (AR-04) | G3's ANF contract; spec 17 §2/§11 updated before the plan |
| Spec-test C fragments | Preserved; per-case owner ruling (AR-16) | Spec tests are the oracle |
| vbcc | Size metric in the 1% guard from G2 (AR-17) | AR-05 relies on it |

## How to Use These Documents

Each RD feeds one `make-plan` run. [G1 is complete](../plans/backend-boundary/00-index.md); RD-02 is next. Later RDs may be revised before their own plans.
