# Ambiguity Register: IR as the backend contract (#147)

> **Gate**: ✅ GATE PASSED (2026-12-12; re-passed after preflight iterations 1 and 2; owner confirmed every row and subsequently resolved AR-14 and AR-04) — 23 rows: 22 resolved, 1 named deferral (AR-19 (a, b) → RD-04's plan)
> **Mode**: normal (every material decision is the owner's)
> **Lenses**: compiler and language (primary); data and migration (emitted-C goldens and pins as the version boundary between phases)
> **CodeOps Artifact Schema**: 1

| # | Category | Item | Resolution | Decided by | Status |
|---|---|---|---|---|---|
| AR-01 | Scope | How much of #147 the set covers | One RD per gate phase: RD-01 boundary (G1), RD-02 single drop authority + IR verifier (G2), RD-03 A-normal-form lowering (G3), RD-04 typed C printer (G4). RD-01 is planned first; later RDs may be revised before their own plans | Owner, 2026-12-12 | ✅ Resolved |
| AR-02 | Architecture | How the G1 boundary is enforced | A leaf backend crate behind a facade: `codegen/`, its C name data and the runtime shims move to `clc-cbackend`, which sees the front end only through one facade module of `clc-front`; rustc enforces field, method and path access; the facade is the allowlist. The `ir`/`types` crate split waits for the end of G4. (Challenger: agree with changes, ~70%: a source-text path ratchet would miss field and method reach.) Mechanism amended by AR-13 (preflight PB-01): `pub use` alone does not bound field and method reach | Owner, 2026-12-12 | ✅ Resolved |
| AR-03 | Scope | IR interpreter | Out of G1–G4; a later option with its own issue | Owner, 2026-12-12 | ✅ Resolved |
| AR-04 | Spec | `spec/17-codegen.md` §2 ruling for A-normal form (a runtime-check statement; temporaries as `assign`) and the §11 mapping sentence ("one source statement maps to one emitted statement"), widened by AR-18 | Ruled 2026-12-17: §2 adds a `check` runtime-check statement (E11210–E11212; abort before the guarded operation without the cleanup ladder) and states sequenced temporaries are ordinary IR places written with `assign` and released by explicit `drop`; §11 maps one source statement to one source line, with sequenced temporaries and checks attributed to that line. AR-23 size spike remains before RD-03's plan | Owner, 2026-12-17 | ✅ Resolved |
| AR-05 | Behavior | Emitted C in G3 | G3 may change emitted C where it sequences effects; affected emitted-C pins are rewritten in G3 only; every accepted program's observable output is unchanged (corpus, differential, fuzzer goldens); code size and instruction counts stay within the 1% bench guard on m68k GCC and vbcc | Owner, 2026-12-12 | ✅ Resolved |
| AR-06 | Scope | The 28 G2-batch issues | RD-02 commits to #46 (single drop authority), the shadow compare, the IR verifier and deleting the codegen drop decisions; the G2 plan triages the batch: an issue whose cause the authority removes is closed with a test, any other is re-batched with a reason | Owner, 2026-12-12 | ✅ Resolved |
| AR-07 | Naming | Workspace members | `compiler/` stays the top crate `clc` (lib name `clc`; binaries `clc`, `clorraine`, `clorraine-lsp`; driver, `clorraine`, LSP, docgen); `compiler/front/` = `clc-front`; `compiler/cbackend/` = `clc-cbackend`. Std-only, no build scripts (unchanged workspace rule) | Owner, 2026-12-12 | ✅ Resolved |
| AR-08 | Behavior | What G1 preserves (CV-03) | G1 changes no observable behavior: emitted C byte-identical on all four profiles, and identical `clc`/`clorraine` output, exit codes, diagnostics, LSP responses and docgen output; the release assets keep their names and layout | Owner, 2026-12-12 (confirmed) | ✅ Resolved |
| AR-09 | Architecture | Facade growth after G1 (CV-06) | The facade's front-end part (everything that is not an `ir` item) only shrinks from G1 on; `ir` items may be added in G2–G3 as the IR takes over decisions; at the end of G4 only `ir` (and the types it needs) remains, which then becomes its own crate | Owner, 2026-12-12 (confirmed) | ✅ Resolved |
| AR-10 | Behavior | IR verifier failure (CV-07) | The verifier runs in builds with debug assertions (`cfg(debug_assertions)`: debug builds and the test suites; release `clc` unchanged); a violation stops compilation as an internal compiler error on stderr naming the function, the invariant and the IR position, by panicking with the fixed text `internal compiler error: IR verifier: <invariant> in <function> at <IR position>` (clc's panic handling re-raises it: exit status 101); no C is written; the forcing switch for the driver-level test exists only with debug assertions (amended by preflight PA-19/PB-18/PC-02; channel chosen by the owner 2026-12-12) | Owner, 2026-12-12 (confirmed) | ✅ Resolved |
| AR-11 | Constraint | Pre-existing project rules that bind every RD | No `spec/` change without an owner ruling; no plan identifiers in source or doc comments; emitted-C pins change only in the phase that intends the change; each phase's plan closes with `make verify`; the bench 1% no-regression guard; the Windows cross build and `make dist` keep working | AGENTS.md, #147 | ✅ Resolved |
| AR-12 | Scope | Release cuts | Unchanged ladder: G1 + G2 → 1.6.0 or later, G3 + G4 → 1.7.0 or later; the owner is not releasing now | `plans/v1.5.0-release/00-index.md`; owner, 2026-12-12 | ✅ Resolved |
| AR-13 | Architecture | How the facade bounds field and method reach (PB-01/PA-02) | Opaque view types: the facade defines its own wrapper types around the front-end outputs (private field, e.g. `Sema<'a>(&'a SemaOutput)`) and exposes only the accessor methods codegen uses; codegen receives only these views; facade items are re-exported one by one (no module or glob re-export); the allowlist is the exact set of facade item and accessor names, which rustc enforces | Owner, 2026-12-12 | ✅ Resolved |
| AR-14 | Architecture | Where generic code becomes concrete (PB-03) | **Option A: late IR-level monomorphization** ([RD-02](RD-02-single-drop-authority.md)). Analyze and lower each body once. Specialize only recorded instances, including lifted lambdas, before the backend; share immutable structure where practical. The IR resolves drops, assignment and temporary releases, and source emptying. The verifier checks concrete instances. No backend ownership classification or runtime type machinery. Preserve emitted C except for explicitly approved drop-defect fixes. AR-15 still bounds moves. | Owner, 2026-12-12 | ✅ Resolved |
| AR-15 | Scope | #46 asks for one place deciding moves and drops (PB-04) | RD-02 covers drops, assignment release, temporary release and the emptying sites; the backend's remaining move decisions go to a new issue; #46 closes only when both are done (RD-02 links and comments instead of closing) | Owner, 2026-12-12 | ✅ Resolved |
| AR-16 | Constraint | Spec tests that assert emitted C fragments (PB-09) | RD-03 and RD-04 preserve spec-test C fragments by construction; any spec-test change needs the owner's explicit ruling per case, listed in the phase plan before execution | Owner, 2026-12-12 | ✅ Resolved |
| AR-17 | Testing | vbcc code size (PA-12/PB-08): the bench guard measures vamos instructions and m68k GCC `.text` only | RD-02 adds a vbcc text-section size metric for the benchmark fixtures to `bench.py`/`bench-compare` under the 1% guard; G3 and G4 use it | Owner, 2026-12-12 | ✅ Resolved |
| AR-18 | Behavior | RD-03 corrections (PA-08, PA-10, PA-09) | (1) Goldens stay unchanged; program output changes only for listed programs that break spec 04 §3/§9 today (at least #128, #132, #133), each with a test. (2) RD-03 owns runtime checks: index, division and conversion guards become IR statements (form per AR-04) and the backend makes no guard decision. (3) AR-04 is widened to spec 17 §11 | Owner, 2026-12-12 | ✅ Resolved |
| AR-19 | Architecture | RD-04 end state (PA-11/PB-15) and the printer's nesting bound (PA-13) | ⏸ Named deferrals before RD-04's `make-plan`: (a) what `clc-ir` contains (`types`, `Profile`, `Diagnostics`, spans, operator enums, or an IR-own representation) given `types` reaches 8 front-end modules; (b) the nesting bound's value and failure channel (reuse E20009, an internal error, or flattening) | Owner, 2026-12-12 | ⏸ Deferred |
| AR-20 | Process | G1 entry condition ("no G1–G4 work before B1+G0 is green", PA-31) | Met: #264 is independent of the gate, #269's residual belongs to G4, and #297–#301 are check-only follow-ups that may land in parallel | Owner, 2026-12-12 | ✅ Resolved |
| AR-21 | Correction | Necessary corrections from preflight iteration 1 that need no ruling (presented to the owner 2026-12-12) | RD-01: shim files stay in `compiler/runtime/` (embedded by `clc-cbackend`; `#line` text unchanged), `Profile`'s shim accessors become backend functions; a module → crate table; `gate.py` rules move with the code; exact-name allowlist; boundary-test bypasses; a checked-in emission-diff tool; `forbid(unsafe_code)` per crate; backend tests that drive the front end move to the top crate; docs/paths sweep. RD-02: verifier invariants follow spec 17 §4–§6 (zero is empty); shadow-compare record and the classification of the 93 `needs_drop` uses; explicit old-value release on `assign`; compiler-enforced predicate removal. RD-03/RD-04: batch triage like AR-06; stable temporary numbering; existing order suites; printer grouping, escaping and declaration order; #45's vbcc finding moves to #50 | Preflight; owner informed | ✅ Resolved |
| AR-22 | Architecture | Front-end types an accessor returns as-is (PC-01) | An accessor may return a front-end type only if that type is itself a facade item. Types that decide drops, order or lowering (`TypeTable`, `ConstFolder`, and similar) get their own views and are never returned as-is; plain data returned as-is (`Ty`/`TyKind`, AST and `load` nodes, IR types) is marked `raw` in the record with its full `pub` method list, which the allowlist test checks. Paths into `clc-front` modules the top crate needs `pub` are blocked by the boundary test, not by rustc | Preflight correction; owner informed 2026-12-12 | ✅ Resolved |
| AR-23 | Testing | RD-03 size spike (PC-12) | Required before RD-03's `make-plan`: measure m68k GCC and vbcc text size of full sequencing on the benchmarks; the result feeds the plan | Owner, 2026-12-12 | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 9 candidates · 2 residual limits · Effort: high→unknown (host disclosure unavailable) · Independence: uniform-effort (plus one independent challenger on AR-02)
> **Freshness**: Coverage as of 2026-12-12; artifacts: #147 and its comments, `plans/v1.5.0-release/00-index.md`, `spec/17-codegen.md` §2, the measured module reach of `codegen`, `ir` and `types`

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | Phases, interpreter, release cuts, G2 batch | #147, release index | — | CV-01 (cuts), CV-02 (G2 batch) | AR-06, AR-12 | High |
| Behavior and edges | What each phase preserves | Emitted C, pins, goldens, diagnostics, LSP | Freestanding ABI beyond today's profile | CV-03, CV-04 (G3 C changes) | AR-05, AR-08 | High |
| Technical and data | Module reach, shims, C name data, facade | `codegen` 15 modules, `ir` → `types`/`span`/`ast`, `types` → 8 front-end modules (`ast`, `load`, `span`, `parse`, `diag`, `profile`, `consts`, `borrow`; text counts of `crate::X`, not reach); shims in `profile.rs`; `ffi` check in `codegen` | Exact facade item count (measured in RD-01's plan) | CV-05 (shims), CV-06 (facade growth), CV-07 (verifier failure) | AR-02, AR-09, AR-10 | Med |
| Risk and stakeholders | Build, cross target, dist, gate cost | Windows cross build, `make dist`, `make verify` per phase | Physical hardware | CV-08 (cross build), CV-09 (vbcc size) | AR-11 | High |

**Source note:** CV-01 → AR-12; CV-02 → AR-06; CV-03 → AR-08; CV-04 → AR-05; CV-05 → AR-02; CV-06 → AR-09; CV-07 → AR-10; CV-08, CV-09 → AR-11.

## AR-14: cost of retaining function bodies

At `7ea452d6`, a temporary host probe linked the SDK's release `clc-front`
and ran full analysis on `sink<T>(take x0: T)` with 64 successive
`let xN: T = xPrevious;` bindings and `return 0;`. Each call used a distinct
single-field struct, alternating `i32` and `String`. For every recorded
instance, the probe substituted slot types and recorded active scope drops
and source emptying by instruction. It checked 65 drop sites (including
emptied places) and 64 clears per owning instance, and neither for copies.

| Instances | Analysis only | Shared body | Same records plus one retained graph clone per instance |
|---:|---:|---:|---:|
| 128 | 8.32 MiB | 9.39 MiB / 4.04 ms | 23.77 MiB / 15.12 ms |
| 512 | 13.75 MiB | 17.76 MiB / 15.67 ms | 75.63 MiB / 53.01 ms |
| 1,024 | 21.03 MiB | 28.98 MiB / 34.22 ms | 144.73 MiB / 108.67 ms |

Medians of five fresh processes per case, rotating order. Memory is process
peak RSS (`/usr/bin/time -f %M` converted to MiB); time covers only building
and checking the instance records, including cloning where applicable.
This isolates the cost of retaining graphs. It does not measure a complete
specializer, verifier or C emission. RD-02 criterion 7 measures the compiler.
