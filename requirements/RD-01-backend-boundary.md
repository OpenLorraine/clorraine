# RD-01: Backend boundary (G1)

> **Document**: RD-01-backend-boundary.md
> **Status**: Draft (revised after preflight iterations 1–3)
> **Created**: 2026-12-12
> **Project**: Clorraine — IR as the backend contract (#147)
> **Depends On**: —
> **CodeOps Artifact Schema**: 1

---

## Feature Overview

Today the C emitter is a module of the one `clc` crate. Its source names 15 other modules (text counts of `crate::X`: `ast` 72, `types` 55, `ir` 28, `span` 12, `init_graph` 9, `diag` 9, `load` 7, `own` 5, `abi` 4, `sema` 3, `profile` 3, `borrow` 3, `stack` 2, `analysis` 2, `consts` 1), and it reaches much more through the fields and methods of the front-end outputs it is handed (`Loaded`, `SemaOutput`, `OwnershipOutput`). G1 makes that reach explicit and enforced by rustc: the backend moves into its own crate and receives the front end only as facade view types whose accessor methods are the allowlist (AR-02, AR-13). G1 changes no behavior (AR-08). Its entry condition is met (AR-20).

---

## Functional Requirements

### Must Have
- [ ] **Members** (AR-07): `clc` (`compiler/`), `clc-front` (`compiler/front/`), `clc-cbackend` (`compiler/cbackend/`), with every current module placed as below. (M)
- [ ] **Dependencies**: `clc-cbackend` depends on `clc-front` only (and std), under the dependency key `clc-front` with no `package` rename; `clc-front` depends on no workspace member; `clc` depends on both. (S)
- [ ] **Facade** (AR-13): one module of `clc-front` defines wrapper view types over the front-end outputs (`Loaded`, `SemaOutput`, `OwnershipOutput`, and any other output codegen reads) with private fields and named accessor methods; codegen receives only these views; every other facade item is re-exported one by one (no module or glob re-export). (L)
- [ ] **Returned types** (AR-22): an accessor may return a front-end type only if that type is a facade item; types that decide drops, order or lowering (`TypeTable`, `ConstFolder`, and similar) get their own views and are never returned as-is; plain data returned as-is (`Ty`/`TyKind`, AST and `load` nodes, IR types) is a `raw` facade item. (M)
- [ ] **Allowlist** (AR-09, AR-13, AR-22): a checked-in record lists every facade item and accessor by name with a kind — `view`, `raw` (with the full list of its `pub` methods and fields), or `constructor` (what the driver uses to build views) — and a tag: `ir` (kept; moves to `clc-ir` in RD-04) or the phase expected to remove it (RD-02, RD-03 or RD-04); a test fails when the facade, a raw item's `pub` surface and the record differ in any name, in either direction, or when a `clc-front` type named in a raw item's public fields or method signatures, or in a view accessor's signature, is not itself a recorded facade item. (S)
- [ ] **Boundary test**: over all of `clc-cbackend`'s sources, `cfg(test)` modules included, it fails on any reach into `clc-front` other than the facade: a `clc_front::` path outside the facade path (in `use` trees, aliases and globs), a leading `::clc_front`, `extern crate`, a renamed dependency in `Cargo.toml`, and `include!` or `#[path]` that points outside `compiler/cbackend/src`; comments and string literals are ignored. (M)
- [ ] **Backend tests** that drive the front-end pipeline (`analysis::analyze`, `stack::run_on_compiler_stack`, for example `codegen/drop.rs:700`, `codegen/program.rs:6409`) move to the top crate; the backend internals they use (`Emitter::new`, drop-plan accessors, …) are reached through a `#[doc(hidden)]` test-support module of `clc-cbackend` compiled only with a `test-support` feature that only the top crate's tests enable; `clc-cbackend`'s own unit tests use only the facade. (M)
- [ ] **Runtime shims and C name data** (AR-21): the shim files stay in `compiler/runtime/` and the C name data files move with the backend sources; `clc-cbackend` embeds both; `Profile`'s shim accessors (`shim`, `shim_suffix`, `shim_suffix_pieces`) become `clc-cbackend` functions taking a `Profile`; the stdlib/shim cross-check unit test (`stdlib.rs:1488–1517`) moves to the top crate; `compiler/runtime/emulator_runner.c` stays with the top crate's `clorraine` driver. The emitted `#line 1 "compiler/runtime/<file>"` text is unchanged. (M)
- [ ] **No observable change** (AR-08): emitted C, exit status and diagnostics byte-identical on `host`, `hosted-amiga`, `hosted-amiga-13`, `freestanding`; identical `clorraine` output, LSP responses and docgen output; the release assets keep their names and layout. (M)
- [ ] **Emission-diff tool** (AR-21): a checked-in, deterministic tool with its own unit tests and a `make` target compares a base commit's `clc` (built in a scratch worktree) with the working tree's over `spec/tests/{corpus,run,staged,compile-fail}`, `examples/**`, `benchmarks/**` and the committed fuzzer seeds on the four profiles, compiling the same relative paths, and reports every difference in emitted C, exit status or diagnostics. RD-02–RD-04 reuse it. (M)
- [ ] **Gate rules** (AR-21): `tools/gate/gate.py` maps every moved path to at least the legs its old path selected (including `compiler/runtime/*` and `compiler/runtime/shim_hosted_amiga*`), also closing today's gap where `compiler/src/codegen.rs`, `ir.rs` and `own.rs` match no specific rule; `tools/gate/tests/test_gate.py` covers each new path; the emission-diff tool gets its own rule. (S)
- [ ] **`#![forbid(unsafe_code)]`** in the root of each member, checked by a test. (S)
- [ ] **Std-only**, no build scripts; the Windows cross build and `make dist` keep working (AR-11). (S)
- [ ] **Tests and imports**: existing `clc::…` imports keep working through the top crate's re-exports; the only test edits allowed are calls to the moved shim accessors, moved test files, and path-only edits in tests that read moved sources (`c_name_integrity_impl_test.rs`, `candidate_fixes_impl_test.rs`, `front_end_limits_impl_test.rs`) and in unit tests that move with their module and build repository paths from `CARGO_MANIFEST_DIR` (`types/table/sizes.rs`, `stdlib.rs`); non-test `include_str!` paths in moved files (`stdlib.rs`, `diag/registry.rs`, the shim includes) get their new relative paths; a test that scans compiler sources walks all three members' `src` and asserts it found `parse/mod.rs`; no spec-test expectation changes. (S)
- [ ] **Docs and paths sweep** (docs follow code), for every moved path (front-end modules, backend, C name data): AGENTS.md (layout table, review dispatch), `THIRD_PARTY_NOTICES.md` paths, `codeops/specialists/*` and `.opencode/agents/*` scope paths, `codeops/file-size-decisions.md` paths, `tools/assessment/`, docs and site pages that name `compiler/src/codegen*` or the shims, and the G1 row of `plans/v1.5.0-release/00-index.md` (which still describes an `ir` crate); known limitations re-evaluated. (S)

#### Module placement

| Crate | Modules |
|---|---|
| `clc-front` | `lex`, `token`, `parse`, `ast`, `load`, `resolve`, `sema`, `types`, `consts`, `own`, `ir`, `borrow`, `init_graph`, `ffi`, `diag`, `span`, `profile` (the `Profile` enum and checker facts), `stdlib`, `stack`, `analysis`, and the facade |
| `clc-cbackend` | `codegen` (with `c_names.txt`, `c_macros.txt`, `c_decls.txt`, `c_builtins.txt`), `abi` (used only by codegen), the shim accessors |
| `clc` | `driver`, `clorraine` (with `clorraine::docgen` and the emulator runner), `lsp`, the three binaries, re-exports, and the pipeline-driven backend tests |

A module not listed is placed by the plan with the same rule: front-end facts in `clc-front`, C spelling in `clc-cbackend`, tools and binaries in `clc`.

### Should Have
- [ ] The facade groups its items by front-end source (`ast`, `types`, `ir`, `sema`, `own`, …) so a later phase can remove a group at a time.

### Won't Have (Out of Scope)
- Shrinking the facade beyond moving code (RD-02–RD-04).
- A separate `ir` or `types` crate (RD-04, AR-19).
- Any change to emitted C, diagnostics or IR shape.
- The IR interpreter (AR-03, #302).

---

## Technical Requirements

### Facade
- The views borrow the front-end outputs; constructing them costs nothing at run time; their accessors return what codegen reads today (fields, table lookups, type facts), so emission is unchanged.
- The front-end outputs keep the `pub` fields the top crate (driver, LSP, docgen) needs; the backend cannot name them because it never receives the outputs themselves.

### Measurement
- The plan records the initial allowlist (names and counts, `ir` and front-end) as the baseline later phases shrink. The module counts above are text counts, not reach.

---

## Integration Points

### With RD-02 (Single drop authority)
- RD-02 removes the drop-deciding accessors (type-fact predicates such as `needs_drop`, `duplicable`, `emits_drop`) tagged for it; it may add `ir` items.

### With RD-04 (Typed C printer)
- RD-04 ends the facade's front-end part and splits `clc-ir` (AR-19).

---

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
|---|---|---|---|---|
| Enforcement | Full split now; leaf crate + facade; semantic ratchet | Leaf crate + facade | rustc enforces reach | AR-02 |
| Facade mechanism | `pub use` + inventory; opaque view types | Opaque view types | `pub use` exposes every `pub` field | AR-13 |
| Names | `clc-front`/`clc-cbackend`; `clc-core`/`clc-c` | `clc`, `clc-front`, `clc-cbackend` | Top crate keeps `clc` | AR-07 |
| Behavior | Small changes allowed; none | None | Byte-identical proves the move | AR-08 |
| Facade growth | Free; frozen; non-IR shrinks only | Non-IR part shrinks only | The IR grows legitimately | AR-09 |
| Shim files | Move with the backend; stay in `compiler/runtime/` | Stay | Keeps `#line` text and repository paths | AR-21 |
| Entry | Finish B1/G0 follow-ups first; start now | Start now | Open items are independent | AR-20 |

---

## Security Considerations

- **Data sensitivity**: N/A — no data handled.
- **Input validation**: N/A — the same source input as today.
- **Authentication & authorization**: N/A.
- **Injection risks**: N/A — emitted C byte-identical.
- **Encryption needs**: N/A.
- **Rate limiting**: N/A.
- **Infrastructure**: std-only with no build scripts and `forbid(unsafe_code)` in every member, so no new supply-chain or unsafe surface (AR-11). The gate-rule update keeps the sanitizer and Amiga legs selected for ownership and emission changes.

---

## Acceptance Criteria

1. [ ] `Cargo.toml` lists exactly the members `compiler`, `compiler/front`, `compiler/cbackend`; `compiler/cbackend/Cargo.toml` has exactly one dependency, `clc-front = { path = "../front" }` with no `package` key; `compiler/front/Cargo.toml` has none; no member has a `build.rs` or an external dependency.
2. [ ] The emission-diff tool, run with the plan baseline as base, reports 0 differences in emitted C, exit status and diagnostics across `spec/tests/{corpus,run,staged,compile-fail}`, `examples/**`, `benchmarks/**` and the fuzzer seeds on all four profiles; its unit tests include a case where an injected one-byte change is reported.
3. [ ] `lsp_spec_test`, `docgen_spec_test`, the `clorraine` driver suites and every other spec suite pass with unchanged expectations; `make dist-verify` passes and `make dist` writes the same four asset names.
4. [ ] The boundary test fails for each of these probe files in `clc-cbackend` and passes on the delivered tree: `use clc_front::sema::SemaOutput;`, `use clc_front as f;`, `use clc_front::*;`, `::clc_front::ast::Expr`, `extern crate clc_front as x;`, a `Cargo.toml` dependency `front = { package = "clc-front", … }`, and `include!("../../front/src/ast.rs")`.
5. [ ] The allowlist test fails when one accessor is added to a view without a record entry, fails when a record entry names no facade item, fails when a `raw` item gains a `pub` method not in its record, and passes when an item and its entry are removed together; the record states the initial counts per kind and tag; `TypeTable` and `ConstFolder` appear only as views.
6. [ ] For one file in each moved directory and each shim, `make gate DRY=1` selects at least the legs the base tree selected for the old path; the moved `ir.rs` and `own.rs` root files select their directories' legs (`check`, `ubsan`, `asan`), and `codegen.rs` selects the backend's (`asan`, `corpus-amiga`, `differential`); `make gate-test` passes with the new cases.
7. [ ] Each member root contains `#![forbid(unsafe_code)]`, asserted by a test.
8. [ ] `make check` (including `cargo check --workspace --target x86_64-pc-windows-gnu`) and `make dist-check` pass; the plan closes with `make verify`.
9. [ ] The only changed lines in existing test files are the moved shim-accessor calls, the moved backend tests and the path-only edits named above (including `types/table/sizes.rs` and `stdlib.rs`); the source-scanning test finds `parse/mod.rs`; no spec-test expectation changes.
10. [ ] The docs sweep leaves no reference to a moved `compiler/src/<module>` path or the old shim accessors in AGENTS.md, `THIRD_PARTY_NOTICES.md`, `codeops/`, `.opencode/agents/`, `tools/assessment/`, `docs/` or `site/`, except in historical plans and changelog entries.
11. [ ] Security requirements verified: no new dependency or build script; `forbid(unsafe_code)` in every member; the top crate enables `clc-cbackend`'s `test-support` feature only under `[dev-dependencies]`, and a test asserts that the release binaries' dependency on `clc-cbackend` has no features.
