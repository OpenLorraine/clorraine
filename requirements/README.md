# Clorraine compiler — Requirements Documents

> **Project**: Clorraine — the IR as the C backend's only contract (#147, gate batches G1–G4)
> **Status**: Complete (RD-03 carries one named deferral, AR-04)
> **Created**: 2026-12-12
> **Architecture**: std-only Rust workspace (today one crate, `compiler/`), emitting one C99 translation unit per program for four profiles
> **CodeOps Artifact Schema**: 1

---

## Overview

The compiler decides evaluation order, moves, drops, runtime checks and high-level lowering partly in the ownership stage's typed IR and partly again in the C emitter, which also reads the AST and the semantic tables. The v1.x defect history (163 memory-safety and 118 invalid-C defects fixed shape by shape) comes from that split. These requirements make the typed IR the only input of the C backend, in four phases that each keep the compiler shippable.

C stays the target. The backend becomes replaceable because the boundary removes per-shape decisions from it, not because a second backend is planned.

## Minimum-Sufficient Baseline

**Original goal:** the C backend reads only the IR; no drop, order or lowering decision remains in it (#147).

**Smallest viable design:** four phases on the existing IR: a rustc-enforced backend boundary behind one facade (RD-01), the IR as the single drop authority with a verifier (RD-02), A-normal-form lowering in the IR (RD-03), and a typed C printer that ends the facade's front-end part (RD-04).

**Excluded support machinery:** an IR interpreter (AR-03); a second backend; external crates or build scripts (AR-11); a full front-end crate split before the facade empties (AR-02).

**Approved complexity:** None beyond #147's own phases (the crate structure is AR-02/AR-07).

## Domain Glossary

| Term | Definition |
|---|---|
| IR | The ownership stage's typed control-flow IR (`compiler/src/ir.rs`, spec/17-codegen.md §2) |
| Backend | The C emitter (`compiler/src/codegen*`), its C name data and the C runtime shims |
| Facade | The one module of `clc-front` through which `clc-cbackend` may reach the front end; the allowlist of that reach |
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
| **RD-02** | [Single drop authority](RD-02-single-drop-authority.md) | G2: IR drops only, shadow compare, IR verifier (#46) | RD-01 |
| **RD-03** | [A-normal-form lowering](RD-03-anf-lowering.md) | G3: effects sequenced in the IR; templates, closures, intrinsics lowered | RD-02 |
| **RD-04** | [Typed C printer](RD-04-typed-c-printer.md) | G4: backend reads only the IR; typed C tree (#45); `ir` crate | RD-03 |

## Dependency Graph

```
RD-01 (G1 boundary) → RD-02 (G2 drops) → RD-03 (G3 ANF) → RD-04 (G4 printer, ir crate)
```

## Suggested Implementation Order

| Phase | Documents | Description |
|---|---|---|
| **G1** | RD-01 | Boundary and allowlist; behavior-preserving (release cut 1.6.0 or later, with G2) |
| **G2** | RD-02 | Drop authority; behavior-preserving |
| **G3** | RD-03 | Sequencing; may change emitted C under guards (1.7.0 or later, with G4) |
| **G4** | RD-04 | Printer and `ir` crate; gate complete |

## Key Architecture Decisions

| Decision | Choice | Rationale |
|---|---|---|
| Boundary enforcement | Leaf backend crate behind one facade (AR-02) | rustc catches field and method reach that a text ratchet misses; avoids a premature `types`/`ir` crate |
| Crate names | `clc`, `clc-front`, `clc-cbackend` (AR-07) | Top crate keeps the `clc` library name, so tests and imports keep working |
| Facade growth | Non-IR part only shrinks; IR items may be added (AR-09) | The IR legitimately grows as it takes over decisions |
| Verifier | Debug and test builds; ICE on violation (AR-10) | No release cost; a broken invariant never becomes C |
| G3 emitted C | May change under the 1% guard and unchanged program output (AR-05) | Temporaries are the point of ANF |
| §2 ruling | Deferred to RD-03's plan (AR-04) | Only G3 adds statements |

## How to Use These Documents

Each RD feeds one `make-plan` run; start with RD-01. Later RDs may be revised (through `add_requirement`/review) before their own plans.
