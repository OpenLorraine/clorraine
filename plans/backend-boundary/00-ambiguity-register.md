# Ambiguity Register: Backend boundary (G1, RD-01)

> **Gate**: ✅ GATE PASSED (2026-12-12; re-passed after plan preflight iterations 1–3) — 14 rows: behavior and scope fixed by RD-01 and the requirements register (AR-01..AR-23 there); 11 delegated technical decisions; 0 open, 0 deferred
> **Mode**: auto-design (owner, 2026-12-12) · **Root invocation ID**: ad-20261212-rd01 · **Policy version**: 1
> **CodeOps Artifact Schema**: 1

| # | Category | Item | Resolution | Authority | Status |
|---|---|---|---|---|---|
| AR-01 | Scope | What this plan implements | RD-01 in full (requirements AR-02, AR-07, AR-08, AR-09, AR-13, AR-20, AR-21, AR-22) | Requirements (owner) | ✅ Resolved |
| AR-02 | Behavior | Observable change | None: emitted C, exit status, diagnostics, LSP, docgen, `clorraine` output and release assets identical (requirements AR-08) | Requirements (owner) | ✅ Resolved |
| AR-03 | Technical | Phase order | See note AR-03 | AI — delegated by --auto-design | ✅ Resolved |
| AR-04 | Technical | Facade module and view names | See note AR-04 | AI — delegated by --auto-design | ✅ Resolved |
| AR-05 | Technical | Emission-diff tool design | See note AR-05 | AI — delegated by --auto-design | ✅ Resolved |
| AR-06 | Technical | Allowlist record format and test | See note AR-06 | AI — delegated by --auto-design | ✅ Resolved |
| AR-07 | Technical | Boundary test design | See note AR-07 | AI — delegated by --auto-design | ✅ Resolved |
| AR-08 | Technical | Visibility changes in the crate split | See note AR-08 | AI — delegated by --auto-design | ✅ Resolved |
| AR-09 | Architecture | File-size verdicts for moved files | See note AR-09 | AI — delegated by --auto-design | ✅ Resolved |
| AR-10 | Testing | Verify commands | See note AR-10 | AI — delegated by --auto-design | ✅ Resolved |
| AR-11 | Process | Review dispatch | See note AR-11 | AI — delegated by --auto-design | ✅ Resolved |
| AR-13 | Technical | Backend test modules and test-only reach | See note AR-13 | AI — delegated by --auto-design | ✅ Resolved |
| AR-14 | Technical | Visibility of raw items | See note AR-14 | AI — delegated by --auto-design | ✅ Resolved |
| AR-12 | Process | Commit and push | Commit mode is chosen when execution starts (exec-plan); pushes are batched (project rule) | Project rules | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 7 candidates · 2 residual limits · Effort: high→unknown · Independence: uniform-effort (the RD passed three independent preflight iterations)
> **Freshness**: Coverage as of 2026-12-12; artifacts: RD-01, requirements register and preflight report, `compiler/src/lib.rs`, `codegen` reach measurements, Makefile cargo invocations, `compiler/tests` `clc::` imports

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | RD-01 coverage | Every RD-01 Must and AC mapped to a task | — | CV-01 (docs sweep size) | 99 §Phase 4 | High |
| Behavior and edges | Byte identity | Emission diff, LSP/docgen/driver suites, dist | Behavior of third-party editors | CV-02 (`#line` paths), CV-03 (`include_str!` paths) | AR-05, RD-01 | High |
| Technical and data | Reach and visibility | `self.sema.*`, `self.ownership.*`, `self.loaded.*`, 108 `&self.sema.table` arguments and 12 `&TypeTable` parameters, `escape_c_name` the only `clc::codegen` test import | Exact accessor count (measured in phase 2) | CV-04 (TypeTable view), CV-05 (pub surface for the top crate) | AR-04, AR-08 | Med |
| Risk and stakeholders | Build, gates, review cost | `--workspace` cargo invocations, gate rules, Windows cross build | Physical hardware | CV-06 (gate legs), CV-07 (merge conflicts with parallel work) | AR-03, RD-01 | High |

**Source note:** CV-01 → Phase 4; CV-02, CV-03 → AR-05 and task 3.2.1; CV-04 → AR-04; CV-05 → AR-08; CV-06 → task 3.2.3; CV-07 → AR-03.

## Resolution notes (delegated)

Every note: **Authority**: AI — delegated by --auto-design · **Policy version**: 1 · **Root invocation ID**: ad-20261212-rd01 · **Eligibility**: implementation mechanism inside RD-01; no behavior, scope, spec or dependency change.

### AR-10 — Verify commands
- **Decision**: per-phase task-verify commands (07 §Commands), each recorded when its suite is created; phase gate `make gate BASE=<phase baseline commit>` plus `make emission-diff BASE=<plan baseline commit>`; close-out `make verify` (RD-01 AC-8) plus release `make bench-compile` and the deep fixtures (recorded).
- **Evidence**: no suite exists before its task (authoring run found 0 tests); `make verify` is the project's close-out gate; release-only effects of the crate boundary (inlining, stack) are invisible to debug runs.
- **Rejected**: one task-verify command for the whole plan (its suite would not exist in phase 1–2).
- **Confidence**: High. **Reopen trigger**: a phase's suite cannot run in the container.

### AR-11 — Review dispatch
- **Decision**: every phase that edits or moves emitter code (2, 3) gets the correctness reviewer and the emission-integrity auditor, then the memory-safety auditor (AGENTS.md dispatch for codegen changes), two at a time; phase 1 and phase 4 get the correctness reviewer; phase 5 a whole-diff review.
- **Evidence**: AGENTS.md "IR, codegen, or symbol-name changes: those two + emission-integrity auditor"; plan preflight PE-03/PG-09.
- **Rejected**: memory-safety only in phases 3–4 (contradicts AGENTS.md).
- **Confidence**: High. **Reopen trigger**: none.

### AR-13 — Backend test modules
- **Decision**: all nine `cfg(test)` modules of `codegen`/`abi` (02 §Test modules) move to the top crate in 3.2.2 through the `test-support` feature; until then they are exempt from the phase-2 facade-only scan but keep compiling: phase 2 updates their call sites and imports together with the signatures it changes (recorded as edits to moved backend tests). `Types::new(&TypeTable)` stays as a recorded `constructor` (the product uses it to build `Lowered`'s `Types`, and the `types.rs` tests use it from the top crate). `test_support` exposes `pub` wrapper functions over the `pub(crate)` internals the tests call (`with_emitter`, `drop_expr_text`, `planned_drop_helpers`, `unordered_struct_units`, `order_struct_units`, a `StructUnit` builder, …), because methods and fields cannot be re-exported and `pub use` of a `pub(crate)` item is E0364. The top-crate tests run the front-end pipeline themselves and build `Lowered`; the wrappers take `Lowered`/`Profile`/`Diagnostics` (and plain inputs) and return data (C text, key lists, units), so neither the `Emitter` nor a front-end pipeline call crosses into `clc-cbackend`'s public surface. Moved tests live in `compiler/tests/` (`codegen_internals_impl_test.rs`), the stdlib/shim cross-check in `compiler/tests/stdlib_shim_impl_test.rs`.
- **Evidence**: `types.rs` tests build `TypeTable::default()`, `codegen.rs` tests use `ir::Builder`, drop/program tests drive the pipeline (plan preflight PE-02/PG-04).
- **Rejected**: test-only facade items (none needed beyond `Types::new`, which the product uses); rewriting the `types.rs` tests to drive the pipeline (larger, weaker unit tests); a per-module mix (two rules to check).
- **Strongest counterargument**: tests further from their code. Answer: they test through `test_support`, which names exactly what they need.
- **Confidence**: High. **Reopen trigger**: a test needs a backend item that cannot be reached through `test_support` without widening beyond `pub(crate)`.
- **Execution revision (3.2.2)**: only the tests that cannot use the facade move: the drop-plan tests and the emission-set struct-order test (they drive the pipeline), the five `types.rs` tests that need a type table, and the two body-index tests that build IR with `ir::Builder`, into `compiler/tests/codegen_internals_impl_test.rs`. The rest (`abi`, `function`, the guard-constant tests, the pure struct-order tests, `drop`'s `suffix_base` tests, the other `codegen.rs` and `types.rs` tests) stay in `clc-cbackend` and use only the facade, which RD-01 allows ("`clc-cbackend`'s own unit tests use only the facade"); the `Profile` shim tests move into `shim.rs` with the accessors. Moving all nine would have needed wrappers for about thirty internals; the split needs six. `test_support` sits at `clc_cbackend::codegen::test_support`, a child of `codegen`, so it reaches `Emitter::new`, the drop-plan cache and the `pub(super)` helpers of `codegen`'s private submodules without widening them; three private functions became `pub(super)` (`compute_drop_plan_with`, `unordered_struct_units`, `order_struct_units`) and `StructUnit`'s `symbol` and `deps` `pub(super)`. From 3.2.2 the backend reach scan reads `clc-cbackend`'s test code too (the exemption ended with the move), and its `super::` depth rule is gone, since a `super::` path cannot leave the backend's crate. `Types::new` is a normal (not test-only) constructor again, since the top crate's tests build it against the front end's normal build. The `escape_c_name` doctest became a unit test (`clc-cbackend` runs no doctests).

### AR-14 — Visibility of raw items
- **Decision**: a `pub(crate)` type that becomes a raw facade item is made a `pub` item in place, and any `pub(crate) use` on its path to the facade becomes `pub use` (for example `OperandClass`, defined at `own/sequencing.rs:49`; `own.rs:55` is split into `pub use sequencing::OperandClass;` and `pub(crate) use sequencing::pin_positions;`, since the wrapped `pin_positions` stays `pub(crate)`); its module keeps its visibility; a `pub(crate)` function the backend calls is wrapped by a facade function and stays `pub(crate)`.
- **Evidence**: `pub use` of a `pub(crate)` item is error E0364; types cannot be wrapped without copying their data (plan preflight PG-06).
- **Rejected**: newtype wrappers for every type (large, changes signatures across the emitter).
- **Execution note (2.2.2)**: a raw item's methods the emitter calls are made `pub` too (`Graph::new`, `add_edge`, `successors`, `components`, `is_cyclic`; `OperandClass::join`, found by the correctness review). Inside one crate rustc cannot see the emitter call a `pub(crate)` member, so that reach is enforced from the crate split on (a remaining one fails to compile).
- **Confidence**: High. **Reopen trigger**: a made-`pub` type exposes a drop- or order-deciding method (then it becomes a view).

### AR-03 — Phase order
- **Decision**: (1) emission-diff tool; (2) facade and views inside the one crate, `codegen` and `abi` converted to use only them; (3) crate split (`clc-front`, `clc-cbackend`, `clc`) with the gate rules for the moved paths; (4) boundary scanner, allowlist spec test, docs sweep; (5) close-out.
- **Evidence**: the tool is the proof every later step needs; converting to the facade while still one crate keeps every step compilable and byte-identical, and makes the split a file move; splitting first would force most `pub(crate)` front-end items used by `codegen` to become `pub` (challenger, requirements AR-02).
- **Rejected**: split first, then add the facade (large temporary `pub` surface); one big change (unreviewable, unbisectable).
- **Strongest counterargument**: two moves of the same code (convert, then relocate) cost review time. Answer: phase 3's diff is mostly renames.
- **Confidence**: High. **Reopen trigger**: phase 2 cannot reach a facade-only `codegen` without behavior change.

### AR-04 — Facade module and view names
- **Decision**: module `clc_front::backend` (in phase 2 `crate::backend`), with view types `Lowered<'a>` (the entry view the driver builds from `Loaded`, `SemaOutput`, `OwnershipOutput`, `SourceMap`), `Types<'a>` (over `TypeTable`), `Modules<'a>` (over `Loaded`'s modules and declarations), `Ownership<'a>` (over `OwnershipOutput`: functions, monomorphization, hook wrappers, the laundering flag), `Sema<'a>` (closures, casts, lambda spans, constant results), `Consts<'a>` (over `ConstFolder`), `Sources<'a>` (source locations and paths). `codegen::emit` takes a `Program<'_>`, the `Profile` and the `Diagnostics`.
- **Evidence**: today's reach (`self.sema.table` 125, `closures` 5, `type_casts`, `lambda_spans`, `const_results`; `self.ownership.monomorphization` 13, `functions` 5, `hook_wrappers` 4, `launders_view_pointers`; `self.loaded.module` 8, `modules` 7, `has_module` 2).
- **Rejected**: one flat view (would mix every concern into one allowlist group); a view per field (noise).
- **Confidence**: High. **Reopen trigger**: a view needs to return a drop- or order-deciding front-end type.

### AR-05 — Emission-diff tool
- **Decision**: `tools/emission/emission_diff.py` (Python 3 stdlib, like the other tools), unit tests in `tools/emission/tests/`, `make emission-diff BASE=<commit>` and `make emission-diff-test` (added to `make check`). It builds the base `clc` in a scratch worktree under `build/tmp/emission/` (`cargo build --bin clc` with its own target directory), then runs the base and head binaries from the head repository root on the same relative input paths (so `#line` text matches) for `spec/tests/{corpus,run,staged,compile-fail}`, `examples/**`, `benchmarks/**` and the fuzzer seed programs, on the four profiles, and compares emitted C, exit status and stderr byte for byte. It prints a summary (jobs, identical, differing) and exits non-zero on any difference. A `gate.py` rule maps `tools/emission/*` to `emission-diff-test`.
- **Evidence**: the emission-integrity auditors' manual procedure (candidate-cleanup review: 900 compilations); `#line` embeds input paths.
- **Rejected**: a Rust test (cannot build a base commit); comparing whole output trees by hash only (loses the first differing line).
- **Confidence**: High. **Reopen trigger**: a profile needs per-input flags the tool cannot reproduce.

### AR-06 — Allowlist record
- **Decision**: `compiler/front/src/backend/ALLOWLIST` (in phase 2 `compiler/src/backend/ALLOWLIST`), one line per item: `<kind> <tag> <path>` with kind `view` / `raw` / `function` (a front-end free function the facade re-exports or wraps) / `constructor` / `method` (a view accessor) / `variant` (an enum variant of a raw item, with its fields as `member` lines) / `member` (a raw item's `pub` method or field, or a non-derivable trait impl such as `Index`, `From`, `Deref`, `Iterator`) and tag `ir` or `drops` / `order` / `printer` (see the refinement); derivable std traits (`Clone`, `Copy`, `PartialEq`, `Eq`, `Hash`, `Debug`, `Display`, `Default`, `PartialOrd`, `Ord`) are not listed. A header states counts per kind and tag, checked by the test. Expected size: several hundred to about 2,000 lines (the AST, IR and type items the raw closure reaches). The allowlist test (std-only) reads the facade sources and the raw items' definitions, derives the same list, and compares both directions; it also checks that every `clc-front` type named in a raw item's public fields or signatures, or in a view accessor's signature, is itself listed.
- **Evidence**: requirements AR-22 (raw closure), plan preflight PG-05 (free functions, variants, trait impls).
- **Rejected**: counting only (preflight PA-03); a generated record nobody reviews.
- **Confidence**: Med — deriving `pub` surfaces needs a small Rust-item scanner that follows `impl` blocks across files. **Reopen trigger**: the scanner cannot be exact for the items used.
- **Execution refinement (2.2.2, revised after the phase-2 correctness review)**:
  - Tags are spelled `drops`, `order`, `printer` (the phases that remove the item: single drop authority, sequenced lowering, typed printer) and `ir` (kept), because source files may not carry requirement identifiers. No item may expose an item whose tag leaves earlier (checked), so the IR's own closure (`Ty`, `TyKind`, `Span`, the operator enums, …) is `ir`; a view takes the tag of its latest-leaving accessor. The module-initializer records (`expr_types`, `type_casts`, `init_lambdas`, `init_graph`) are `printer`: they serve the AST walk the typed printer ends. `holds_handle` and `reaches_storage` are `order` (the store-before-release aliasing decision).
  - Names are the facade paths the backend writes (`backend::types::Ty`), and an item derived or re-exported twice fails.
  - Exposure covers full signatures as RD-01 states: parameters and returns of a raw item's `pub` methods, of view accessors, of facade functions and of re-exported front-end functions; `pub` field types; variant payloads; trait-impl headers and associated types. Constructors are exempt (they take the outputs only the driver holds). `Diagnostics` became a `Reports` view (`push` only) because its `render` methods take `SourceMap`; the first refinement that counted return types only is withdrawn.
  - Names resolve through the exposing file's `use` trees (aliases included), then the same module, then the same top-level module, otherwise every definition; facade text resolves through its own re-exports, private `use super::…` statements and qualifiers.
  - Every `pub`/`pub(…)` facade item must be a view, a function, a re-export or an inline module; a view's fields are private and it has no non-derivable trait impl; `VIEW_ONLY` covers the outputs (`Loaded`, `SemaOutput`, `OwnershipOutput`, `SourceMap`, `Monomorphization`, `Diagnostics`) besides `TypeTable` and `ConstFolder`. Every type and item-position `impl` in the facade must be one the scan read (no `impl` in a function body or an anonymous `const` block, no private inline module, no `enum`/`trait`/`macro_rules!`); a receiver is read past generic parameters, a receiver-less associated function must return its view, and a signature ends at its depth-0 body. Views are exposure targets and no accessor's tag may outlive its view's. An `impl` written in another module counts when its target resolves there to the item. Source locations, diagnostics (`Sources`, `Reports`, `Diagnostic`) and profile facts are tagged `ir` until the deferred RD-04 placement decision. The scanner fails closed: text under `#[cfg(test)]` that it cannot delimit as an item, a field, a `let` or a block statement stays visible, a private item in a view `impl` other than a function fails, and a facade `use` may not rename. Views and view impls take lifetime parameters only; a constructor returns exactly its view, and its parameters are exposures except a plain reference to a view-only output; a view may not share a name with a front-end type (the program view is `Lowered`, since `ast::Program` exists); a trait is never re-exported; a type's header (generics, bounds, defaults) is exposed; `impl` targets resolve through aliases and `type` aliases; generic arguments do not end an item header (`Wrap<{ 0 }, T>`); `cr"…"` is a raw string. A constructor's whole signature (generics, `where`, parameters, return) is an exposure except a plain reference to a view-only output. A `<` opens generics only after a name and not as `<<`/`<=`, and a header whose `<` never closes ends at its first `;` or `}`, so no item swallows the ones after it; a view header has no `where` clause and closed generics; `include!`, a `path` attribute and any `mod` the scan did not read fail in the facade, and `include!` and `path` fail in the emitter; a `type` alias reads generics after its `=`. Each rule has a fixture test that fails without it (mutation-checked for twenty-seven).
  - **Residual (accepted under this decision)**: the checker is a text scanner that guards against mistakes in a reviewed file, not a Rust parser; facade text written to evade it can still exist. From the crate split on, rustc enforces the crate boundary, and the boundary scanner checks every path `clc-cbackend` writes. Three adversarial verification rounds closed every bypass they found (5 + 12 + 5), including all plausible-mistake shapes. **Reopen trigger**: a bypass that ordinary (non-obfuscated) facade code can hit.

- **Close-out refinement (runtime)**: ordinary out-of-module impls reopened the check. Keep view implementations beside the views so the existing field and signature checks see every accessor. Collect imports per inline module as well as per file, and retain unresolved impl names through aliases because the separate facade is deliberately absent from the front-end index. This reuses the existing resolver without a second facade index or parser dependency.

### AR-07 — Boundary test
- **Decision**: `compiler/tests/backend_boundary_spec_test.rs` (the RD-01 acceptance suite): scans every `.rs` file under `compiler/cbackend/src` (including `cfg(test)` modules), strips comments and string literals, and rejects any reach into `clc-front` that is not `clc_front::backend::…` (in `use` trees, aliases, globs, leading `::`, `extern crate`), plus `include!`/`#[path]` outside `compiler/cbackend/src`; reads `compiler/cbackend/Cargo.toml` and rejects any dependency other than `clc-front = { path = "../front" }`. Probe cases are fixtures under `compiler/tests/fixtures/backend_boundary/`, scanned as if at `compiler/cbackend/src/probe.rs`; full bypass list in 03 D4.
- **Evidence**: requirements preflight PB-12, plan preflight PG-12/PG-13.
- **Rejected**: relying on rustc privacy alone (top crate needs `pub` front-end modules).
- **Confidence**: High. **Reopen trigger**: a bypass found in review.
- **Execution refinement (4.3.1, runtime)**: the std-only manifest reader accepts only the existing section forms, with no assignments before the first section. Cargo accepts inline dependency maps at the root, so checking section names alone misses them. Recognize `feature` predicates inside configuration attributes and `cfg!`, not ordinary identifiers. Keep the existing text scanner rather than adding TOML or Rust parser dependencies. Verify both with fixture mutations.

### AR-08 — Visibility in the split
- **Decision**: front-end items stay as visible as today inside `clc-front`; an item becomes `pub` only when the top crate (driver, `clorraine`, LSP, docgen) or a spec test names it; the facade wraps `pub(crate)` items (it lives in `clc-front`); `codegen` and `abi` items the top crate names (`emit`, `escape_c_name`, the shim accessors, the test-support module) are `pub` in `clc-cbackend`.
- **Evidence**: the top crate names only already-`pub` front-end items (plan preflight PG grounding); `driver.rs:243` is the only `emit` caller.
- **Rejected**: making whole front-end modules `pub(crate)` (the top crate needs them).
- **Confidence**: High. **Reopen trigger**: a top-crate use of a `pub(crate)` item appears.

### AR-09 — File-size verdicts
- **Decision**: every file this plan moves keeps its content (moves are whole); the earlier `deferred — split belongs to G1` verdicts (own/expr.rs, sema/call.rs, codegen.rs, …) are re-deferred to the phase that edits each file's logic (G2–G4), because splitting while moving would hide behavior changes in a move diff. Files phase 2 edits (`codegen/*.rs` signatures) are judged at phase end as usual.
- **Evidence**: earlier verdicts `deferred — split belongs to G1` (g0-leftovers, candidate-cleanup 02 §File-size verdicts).
- **Rejected**: splitting large files in G1 (unreviewable alongside a crate move).
- **Confidence**: High. **Reopen trigger**: a phase-2 conversion grows a file by more than its signal.
