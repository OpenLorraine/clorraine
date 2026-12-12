# Ambiguity Register: Backend boundary (G1, RD-01)

> **Gate**: ✅ GATE PASSED (2026-12-12) — 12 rows: behavior and scope fixed by RD-01 and the requirements register (AR-01..AR-23 there); 9 delegated technical decisions; 0 open, 0 deferred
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
| AR-10 | Testing | Verify commands | Task verify: the touched suites in the container; phase gate `make gate BASE=<phase base>`; close-out `make verify` (RD-01 AC-8) plus the emission diff from the plan baseline | AI — delegated by --auto-design | ✅ Resolved |
| AR-11 | Process | Review dispatch | Each phase: correctness reviewer + emission-integrity auditor (codegen moves); phases 3–4 add the memory-safety auditor's base/head ASan spot check; at most two at a time | AI — delegated by --auto-design | ✅ Resolved |
| AR-12 | Process | Commit and push | Commit mode is chosen when execution starts (exec-plan); pushes are batched (project rule) | Project rules | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 7 candidates · 2 residual limits · Effort: high→unknown · Independence: uniform-effort (the RD passed three independent preflight iterations)
> **Freshness**: Coverage as of 2026-12-12; artifacts: RD-01, requirements register and preflight report, `compiler/src/lib.rs`, `codegen` reach measurements, Makefile cargo invocations, `compiler/tests` `clc::` imports

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | RD-01 coverage | Every RD-01 Must and AC mapped to a task | — | CV-01 (docs sweep size) | 99 §Phase 4 | High |
| Behavior and edges | Byte identity | Emission diff, LSP/docgen/driver suites, dist | Behavior of third-party editors | CV-02 (`#line` paths), CV-03 (`include_str!` paths) | AR-05, RD-01 | High |
| Technical and data | Reach and visibility | `self.sema.*`, `self.ownership.*`, `self.loaded.*`, 108 `&TypeTable` helper parameters, `escape_c_name` the only `clc::codegen` test import | Exact accessor count (measured in phase 2) | CV-04 (TypeTable view), CV-05 (pub surface for the top crate) | AR-04, AR-08 | Med |
| Risk and stakeholders | Build, gates, review cost | `--workspace` cargo invocations, gate rules, Windows cross build | Physical hardware | CV-06 (gate legs), CV-07 (merge conflicts with parallel work) | AR-03, RD-01 | High |

**Source note:** CV-01 → Phase 4; CV-02, CV-03 → AR-05 and task 3.2.1; CV-04 → AR-04; CV-05 → AR-08; CV-06 → task 4.2.1; CV-07 → AR-03.

## Resolution notes (delegated)

Every note: **Authority**: AI — delegated by --auto-design · **Policy version**: 1 · **Root invocation ID**: ad-20261212-rd01 · **Eligibility**: implementation mechanism inside RD-01; no behavior, scope, spec or dependency change.

### AR-03 — Phase order
- **Decision**: (1) emission-diff tool; (2) facade and views inside the one crate, `codegen` and `abi` converted to use only them; (3) crate split (`clc-front`, `clc-cbackend`, `clc`); (4) enforcement tests, gate rules, docs sweep; (5) close-out.
- **Evidence**: the tool is the proof every later step needs; converting to the facade while still one crate keeps every step compilable and byte-identical, and makes the split a file move; splitting first would force most `pub(crate)` front-end items used by `codegen` to become `pub` (challenger, requirements AR-02).
- **Rejected**: split first, then add the facade (large temporary `pub` surface); one big change (unreviewable, unbisectable).
- **Strongest counterargument**: two moves of the same code (convert, then relocate) cost review time. Answer: phase 3's diff is mostly renames.
- **Confidence**: High. **Reopen trigger**: phase 2 cannot reach a facade-only `codegen` without behavior change.

### AR-04 — Facade module and view names
- **Decision**: module `clc_front::backend` (in phase 2 `crate::backend`), with view types `Program<'a>` (the entry view the driver builds from `Loaded`, `SemaOutput`, `OwnershipOutput`, `SourceMap`), `Types<'a>` (over `TypeTable`), `Modules<'a>` (over `Loaded`'s modules and declarations), `Ownership<'a>` (over `OwnershipOutput`: functions, monomorphization, hook wrappers, the laundering flag), `Sema<'a>` (closures, casts, lambda spans, constant results), `Consts<'a>` (over `ConstFolder`). `codegen::emit` takes a `Program<'_>`, the `Profile` and the `Diagnostics`.
- **Evidence**: today's reach (`self.sema.table` 125, `closures` 5, `type_casts`, `lambda_spans`, `const_results`; `self.ownership.monomorphization` 13, `functions` 5, `hook_wrappers` 4, `launders_view_pointers`; `self.loaded.module` 8, `modules` 7, `has_module` 2).
- **Rejected**: one flat view (would mix every concern into one allowlist group); a view per field (noise).
- **Confidence**: High.

### AR-05 — Emission-diff tool
- **Decision**: `tools/emission/emission_diff.py` (Python 3 stdlib, like the other tools), unit tests in `tools/emission/tests/`, `make emission-diff BASE=<commit>` and `make emission-diff-test` (added to `make check`). It builds the base `clc` in a scratch worktree under `build/tmp/emission/` (`cargo build --bin clc` with its own target directory), then runs the base and head binaries from the head repository root on the same relative input paths (so `#line` text matches) for `spec/tests/{corpus,run,staged,compile-fail}`, `examples/**`, `benchmarks/**` and the fuzzer seed programs, on the four profiles, and compares emitted C, exit status and stderr byte for byte. It prints a summary (jobs, identical, differing) and exits non-zero on any difference. A `gate.py` rule maps `tools/emission/*` to `emission-diff-test`.
- **Evidence**: the emission-integrity auditors' manual procedure (candidate-cleanup review: 900 compilations); `#line` embeds input paths.
- **Rejected**: a Rust test (cannot build a base commit); comparing whole output trees by hash only (loses the first differing line).
- **Confidence**: High. **Reopen trigger**: a profile needs per-input flags the tool cannot reproduce.

### AR-06 — Allowlist record
- **Decision**: `compiler/front/src/backend/ALLOWLIST` (in phase 2 `compiler/src/backend/ALLOWLIST`), one line per item: `<kind> <tag> <path>` with kind `view` / `raw` / `constructor` / `method` (a view accessor) / `member` (a raw item's `pub` method or field) and tag `ir` or `rd02` / `rd03` / `rd04`. The allowlist test (std-only) reads the facade sources and the raw items' definitions, derives the same list, and compares both directions; it also checks that every `clc-front` type named in a raw item's public fields or signatures, or in a view accessor's signature, is itself listed.
- **Rejected**: counting only (preflight PA-03); a generated record nobody reviews.
- **Confidence**: Med — deriving `pub` surfaces from source needs a small Rust-item scanner; reopen if it cannot be made exact for the raw items used.

### AR-07 — Boundary test
- **Decision**: `compiler/tests/backend_boundary_spec_test.rs` (the RD-01 acceptance suite): scans every `.rs` file under `compiler/cbackend/src` (including `cfg(test)` modules), strips comments and string literals, and rejects any reach into `clc-front` that is not `clc_front::backend::…` (in `use` trees, aliases, globs, leading `::`, `extern crate`), plus `include!`/`#[path]` outside `compiler/cbackend/src`; reads `compiler/cbackend/Cargo.toml` and rejects any dependency other than `clc-front = { path = "../front" }`. Probe cases are fixtures under `compiler/tests/fixtures/backend_boundary/`.
- **Confidence**: High.

### AR-08 — Visibility in the split
- **Decision**: front-end items stay as visible as today inside `clc-front`; an item becomes `pub` only when the top crate (driver, `clorraine`, LSP, docgen) or a spec test names it; the facade wraps `pub(crate)` items (it lives in `clc-front`); `codegen` and `abi` items the top crate names (`emit`, `escape_c_name`, the shim accessors, the test-support module) are `pub` in `clc-cbackend`.
- **Confidence**: High.

### AR-09 — File-size verdicts
- **Decision**: every file this plan moves keeps its content (moves are whole); the earlier `deferred — split belongs to G1` verdicts (own/expr.rs, sema/call.rs, codegen.rs, …) are re-deferred to the phase that edits each file's logic (G2–G4), because splitting while moving would hide behavior changes in a move diff. Files phase 2 edits (`codegen/*.rs` signatures) are judged at phase end as usual.
- **Rejected**: splitting large files in G1 (unreviewable alongside a crate move).
- **Confidence**: High.
