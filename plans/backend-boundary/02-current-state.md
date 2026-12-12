# Current state (base `a965a141`)

## Layout
- One crate `compiler/` (`clc`, lib `clc`, binaries `clc`, `clorraine`, `clorraine-lsp`); `lib.rs` declares 25 `pub mod`s and `#![forbid(unsafe_code)]`.
- Cargo is always invoked with `--workspace` or a unique `--bin` (Makefile lines 73–315), so more members need no Makefile change.

## Backend reach
- `codegen::emit(loaded, sema, ownership, profile, sources, diagnostics)` (`codegen.rs:418`), called only from `driver.rs:243`.
- Field reach: `self.sema.table` 125, `closures` 5, `type_casts`, `lambda_spans`, `const_results` 1 each; `self.ownership.monomorphization` 13, `functions` 5, `hook_wrappers` 4, `launders_view_pointers` 1; `self.loaded.module` 8, `modules` 7, `has_module` 2.
- `&TypeTable` is passed to free helpers 108 times (`codegen/types.rs`); `TypeTable` methods used: `duplicable`, `struct_fields`, `size_of`, `windows`, `viewable`, `struct_type_params`, `stores_view_storage`, `reaches_storage`, `is_overlay`, `is_lend_capable`, `instance_field`, `holds_handle`, `enum_backing`, `emits_drop`, and others found in phase 2.
- Front-end functions called with raw outputs: `init_graph::resolve_global` (`program.rs:4463`), `ConstFolder::new` (`codegen.rs:829`), `sema::call::infer_type_args` (`pub(crate)`), `own::lifted_needs_specialization` (`pub(crate)`), `pin_positions` (`own/sequencing.rs:93`).
- `abi` is used only by `codegen`.
- Outside `codegen`, nothing uses `codegen` items except `driver.rs` (`emit`) and tests (`escape_c_name`, `c_name_integrity_impl_test.rs`).

## Embedded files
- Shims: `profile.rs:10–69` (`include_str!("../runtime/…")`), accessors `Profile::shim`, `shim_suffix`, `shim_suffix_pieces` (`profile.rs:169–199`); emitted as `#line 1 "compiler/runtime/<file>"` (`codegen.rs:920`).
- C name data: `codegen.rs:1770–1906`.
- Other `include_str!`: `stdlib.rs` (`../../stdlib/…`), `diag/registry.rs:15`, `clorraine/new.rs`, `clorraine/emulator/mod.rs:45`.

## Tests
- 190 files in `compiler/tests`; `clc::` imports: `lsp` 18, `profile` 16, `clorraine` 16, `stdlib` 15, `driver` 8, `stack` 4, `codegen` 4, `analysis` 2, `span` 1, `diag` 1.
- Tests reading moved sources by path: `c_name_integrity_impl_test.rs`, `candidate_fixes_impl_test.rs:538`, `front_end_limits_impl_test.rs:270,308`; in-tree units using `CARGO_MANIFEST_DIR`: `types/table/sizes.rs:804`, `stdlib.rs:1407`, `codegen/program.rs:6504`.
- Pipeline-driven backend unit tests: `codegen/drop.rs:700–713`, `codegen/program.rs:6409,6504–6518`.

## Gate rules
- `tools/gate/gate.py:171` (`compiler/runtime/shim_hosted_amiga*` → verify), `:255–280` (`compiler/src/{ir,own}/*` → check, ubsan, asan; `compiler/src/codegen/*`, `abi*`, `profile*`, `compiler/runtime/*` → asan, corpus-amiga, differential); root files `codegen.rs`, `ir.rs`, `own.rs` match no specific rule.

## File-size verdicts

| File | Lines | Verdict |
|---|---|---|
| `compiler/src/codegen.rs` and every `codegen/*.rs` over the signal | 2,087 (codegen.rs) | `deferred` — moved whole; judged in the phase that edits its logic (AR-09) |
| `compiler/src/own/*`, `sema/*`, `types/*` over the signal | — | `deferred` — same (AR-09; earlier G1 deferrals re-deferred) |
