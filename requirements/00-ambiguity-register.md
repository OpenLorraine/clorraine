# Ambiguity Register: IR as the backend contract (#147)

> **Gate**: ✅ GATE PASSED (2026-12-12) — 12 rows: 11 resolved, 1 named deferral (AR-04, owner-approved, blocks only RD-03's plan); owner confirmed the complete register
> **Mode**: normal (every material decision is the owner's)
> **Lenses**: compiler and language (primary); data and migration (emitted-C goldens and pins as the version boundary between phases)
> **CodeOps Artifact Schema**: 1

| # | Category | Item | Resolution | Decided by | Status |
|---|---|---|---|---|---|
| AR-01 | Scope | How much of #147 the set covers | One RD per gate phase: RD-01 boundary (G1), RD-02 single drop authority + IR verifier (G2), RD-03 A-normal-form lowering (G3), RD-04 typed C printer (G4). RD-01 is planned first; later RDs may be revised before their own plans | Owner, 2026-12-12 | ✅ Resolved |
| AR-02 | Architecture | How the G1 boundary is enforced | A leaf backend crate behind a facade: `codegen/`, its C name data and the runtime shims move to `clc-cbackend`, which sees the front end only through one facade module of `clc-front`; rustc enforces field, method and path access; the facade is the allowlist. The `ir`/`types` crate split waits for the end of G4. (Challenger: agree with changes, ~70%: a source-text path ratchet would miss field and method reach) | Owner, 2026-12-12 | ✅ Resolved |
| AR-03 | Scope | IR interpreter | Out of G1–G4; a later option with its own issue | Owner, 2026-12-12 | ✅ Resolved |
| AR-04 | Spec | `spec/17-codegen.md` §2 ruling for A-normal form (a runtime-check statement; temporaries as `assign`) | ⏸ Named deferral to G3: RD-03 records it as an open owner ruling that blocks only RD-03's plan. Owner: the project owner. Trigger: before RD-03's `make-plan`. G1 and G2 do not depend on it | Owner, 2026-12-12 | ⏸ Deferred |
| AR-05 | Behavior | Emitted C in G3 | G3 may change emitted C where it sequences effects; affected emitted-C pins are rewritten in G3 only; every accepted program's observable output is unchanged (corpus, differential, fuzzer goldens); code size and instruction counts stay within the 1% bench guard on m68k GCC and vbcc | Owner, 2026-12-12 | ✅ Resolved |
| AR-06 | Scope | The 28 G2-batch issues | RD-02 commits to #46 (single drop authority), the shadow compare, the IR verifier and deleting the codegen drop decisions; the G2 plan triages the batch: an issue whose cause the authority removes is closed with a test, any other is re-batched with a reason | Owner, 2026-12-12 | ✅ Resolved |
| AR-07 | Naming | Workspace members | `compiler/` stays the top crate `clc` (lib name `clc`; binaries `clc`, `clorraine`, `clorraine-lsp`; driver, `clorraine`, LSP, docgen); `compiler/front/` = `clc-front`; `compiler/cbackend/` = `clc-cbackend`. Std-only, no build scripts (unchanged workspace rule) | Owner, 2026-12-12 | ✅ Resolved |
| AR-08 | Behavior | What G1 preserves (CV-03) | G1 changes no observable behavior: emitted C byte-identical on all four profiles, and identical `clc`/`clorraine` output, exit codes, diagnostics, LSP responses and docgen output; the release assets keep their names and layout | Owner, 2026-12-12 (confirmed) | ✅ Resolved |
| AR-09 | Architecture | Facade growth after G1 (CV-06) | The facade's front-end part (everything that is not an `ir` item) only shrinks from G1 on; `ir` items may be added in G2–G3 as the IR takes over decisions; at the end of G4 only `ir` (and the types it needs) remains, which then becomes its own crate | Owner, 2026-12-12 (confirmed) | ✅ Resolved |
| AR-10 | Behavior | IR verifier failure (CV-07) | The verifier runs in debug and test builds only (release `clc` unchanged); a violation stops compilation as an internal compiler error naming the function, the invariant and the IR position; no C is written | Owner, 2026-12-12 (confirmed) | ✅ Resolved |
| AR-11 | Constraint | Pre-existing project rules that bind every RD | No `spec/` change without an owner ruling; no plan identifiers in source or doc comments; emitted-C pins change only in the phase that intends the change; each phase's plan closes with `make verify`; the bench 1% no-regression guard; the Windows cross build and `make dist` keep working | AGENTS.md, #147 | ✅ Resolved |
| AR-12 | Scope | Release cuts | Unchanged ladder: G1 + G2 → 1.6.0 or later, G3 + G4 → 1.7.0 or later; the owner is not releasing now | `plans/v1.5.0-release/00-index.md`; owner, 2026-12-12 | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 9 candidates · 2 residual limits · Effort: high→unknown (host disclosure unavailable) · Independence: uniform-effort (plus one independent challenger on AR-02)
> **Freshness**: Coverage as of 2026-12-12; artifacts: #147 and its comments, `plans/v1.5.0-release/00-index.md`, `spec/17-codegen.md` §2, the measured module reach of `codegen`, `ir` and `types`

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | Phases, interpreter, release cuts, G2 batch | #147, release index | — | CV-01 (cuts), CV-02 (G2 batch) | AR-06, AR-12 | High |
| Behavior and edges | What each phase preserves | Emitted C, pins, goldens, diagnostics, LSP | Freestanding ABI beyond today's profile | CV-03, CV-04 (G3 C changes) | AR-05, AR-08 | High |
| Technical and data | Module reach, shims, C name data, facade | `codegen` 15 modules, `ir` → `types`/`span`/`ast`, `types` → 7 front-end modules; shims in `profile.rs`; `ffi` check in `codegen` | Exact facade item count (measured in RD-01's plan) | CV-05 (shims), CV-06 (facade growth), CV-07 (verifier failure) | AR-02, AR-09, AR-10 | Med |
| Risk and stakeholders | Build, cross target, dist, gate cost | Windows cross build, `make dist`, `make verify` per phase | Physical hardware | CV-08 (cross build), CV-09 (vbcc size) | AR-11 | High |

**Source note:** CV-01 → AR-12; CV-02 → AR-06; CV-03 → AR-08; CV-04 → AR-05; CV-05 → AR-02; CV-06 → AR-09; CV-07 → AR-10; CV-08, CV-09 → AR-11.
