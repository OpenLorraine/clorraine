# Current state (base `a965a141`)

## Layout
- One crate `compiler/` (`clc`, lib `clc`, binaries `clc`, `clorraine`, `clorraine-lsp`); `lib.rs` declares 25 `pub mod`s and `#![forbid(unsafe_code)]`.
- Cargo is always invoked with `--workspace` or a unique `--bin` (Makefile lines 73–315), so more members need no Makefile change.

## Backend reach
- `codegen::emit(loaded, sema, ownership, profile, sources, diagnostics)` (`codegen.rs:418`), called only from `driver.rs:243`.
- Field reach: `self.sema.table` 125, `closures` 5, `type_casts`, `lambda_spans`, `const_results` 1 each; `self.ownership.monomorphization` 13, `functions` 5, `hook_wrappers` 4, `launders_view_pointers` 1; `self.loaded.module` 8, `modules` 7, `has_module` 2.
- `&self.sema.table` is passed as an argument 108 times; 12 helper parameters are typed `&TypeTable` (`codegen/types.rs:100,147,189,200,217,248,333,350,368,402`, `program.rs:5684,5715`); `TypeTable` methods used: `duplicable`, `struct_fields`, `size_of`, `windows`, `viewable`, `struct_type_params`, `stores_view_storage`, `reaches_storage`, `is_overlay`, `is_lend_capable`, `instance_field`, `holds_handle`, `enum_backing`, `emits_drop`, and others found in phase 2.
- Front-end functions called with raw outputs: `init_graph::resolve_global` (`program.rs:4463`), `ConstFolder::new` (`codegen.rs:829`), `sema::call::infer_type_args` (`pub(crate)`), `own::lifted_needs_specialization` (`pub(crate)`), `pin_positions` (`own/sequencing.rs:93`).
- Also reached: `self.sources` (`location`, `path`), `self.diagnostics.push`, `self.profile` (`shim*`, `stack_frame_limit`), and about 35 front-end free functions (`types::{type_key, substitute, resolve_ty_folded, view_type, …}`, `init_graph::{resolve_name_global, module_dependencies, global_reads}`, `borrow::{is_view, is_view_like}`, `ir::value_has_materialize`, `types::facts::graph::Graph::new`, `diag::Diagnostic::{error, warning}`); 15 places pass the whole `self.loaded` to front-end functions.
- `pub(crate)` types codegen uses that must become `pub` items to be re-exported: `own::OperandClass` (defined `own/sequencing.rs:49`, `pub(crate) use` at `own.rs:55`), `types::facts::graph::Graph` (`graph.rs:14`), and the `pub(crate)` functions `type_component`, `type_key`, `view_type` (`types/keys.rs:39,79,164`), `contains_param` (`types/mod.rs:914`) are wrapped.
- `abi` is used only by `codegen`.
- Outside `codegen`, nothing uses `codegen` items except `driver.rs` (`emit`) and tests (`escape_c_name`, `c_name_integrity_impl_test.rs`).

## Embedded files
- Shims: `profile.rs:10–69` (`include_str!("../runtime/…")`), accessors `Profile::shim`, `shim_suffix`, `shim_suffix_pieces` (`profile.rs:169–199`); emitted as `#line 1 "compiler/runtime/<file>"` (`codegen.rs:920`).
- C name data: `codegen.rs:1770–1906`.
- Other `include_str!`: `stdlib.rs` (`../../stdlib/…`), `diag/registry.rs:15`, `clorraine/new.rs`, `clorraine/emulator/mod.rs:45`.

## Tests
- 190 files in `compiler/tests`; `clc::` imports: `lsp` 18, `profile` 16, `clorraine` 16, `stdlib` 15, `driver` 8, `stack` 4, `codegen` 4, `analysis` 2, `span` 1, `diag` 1.
- Tests reading moved sources by path: `c_name_integrity_impl_test.rs`, `candidate_fixes_impl_test.rs:538`, `front_end_limits_impl_test.rs:270,308`; in-tree units using `CARGO_MANIFEST_DIR`: `types/table/sizes.rs:804`, `stdlib.rs:1407`, `codegen/program.rs:6504`.
### Test modules (all move to the top crate in 3.2.2, AR-13)

| Module | Needs |
|---|---|
| `codegen.rs:1939` | IR builder (`ir::Builder`), front-end pipeline |
| `codegen/drop.rs:680`, `:697` | `analysis::analyze`, `stack`, `Emitter::new`, `compute_drop_plan_with`, `drop_plan_cache`, `drop_expr_text`, `planned_drop_helpers` |
| `codegen/function.rs:5774` | `ast::ScalarType`, `ir::Value` |
| `codegen/program.rs:6298`, `:6380`, `:6406` | pipeline, `stack`, `unordered_struct_units`, `CARGO_MANIFEST_DIR` |
| `codegen/types.rs:506` | `TypeTable::default()` (5 uses) |
| `abi.rs:120` | `abi` internals |

### Allowed test edits (3.2.2)
- Phase 2: the moved backend test modules' call sites and imports, updated with the signatures they call (AR-13).
- `Profile::shim_suffix`/`shim`/`shim_suffix_pieces` calls: `amiga_optional_spec_test.rs:302–312`, `amiga_optional_impl_test.rs:92`, `amiga_rtg_impl_test.rs:80,167–171`, `amiga_workbench_impl_test.rs:103,196,203`, `stdlib.rs:1496`.
- Path-only: `c_name_integrity_impl_test.rs` (`../src/codegen/*.txt`), `candidate_fixes_impl_test.rs:538`, `front_end_limits_impl_test.rs:270,308`, `types/table/sizes.rs:804`, `stdlib.rs:1407`.
- Doctests: `stack.rs:38`, `types/mod.rs:862` (paths); `codegen.rs:1571` (becomes a unit test).

## Emission-diff inputs
- 237 `.clo` files (corpus 7, run 6, staged 3, compile-fail 121, examples 79, benchmarks 9, fuzzer seeds 12); every input is one file; three carry `// cli:` flags; `clc` reads only its named inputs and writes only with `-o`; `CLORRAINE_FORCE_DROP_HELPERS` (`codegen/drop.rs:41,408`) switches drop emission; a compiler panic exits 101 with a source path in its message.

## Gate rules
- `tools/gate/gate.py:171` (`compiler/runtime/shim_hosted_amiga*` → verify); `:255–266` (`compiler/src/{ir,own,codegen}/*`, `compiler/runtime/*` → asan, with an `except_patterns` entry for `own/instance_check.rs`); `:268–280` (`compiler/src/codegen/*`, `compiler/runtime/*`, `abi*`, `profile*` → corpus-amiga, differential); `:284` (`compiler/*` → check, ubsan). So `codegen/*` and `runtime/*` select check, ubsan, asan, corpus-amiga, differential; `abi*`/`profile*` select check, ubsan, corpus-amiga, differential. Root files `codegen.rs`, `ir.rs`, `own.rs` match no specific rule.

## File-size verdicts

| File | Lines | Verdict |
|---|---|---|
| `compiler/src/codegen.rs` and every `codegen/*.rs` over the signal | 2,087 (codegen.rs) | `deferred` — moved whole; judged in the phase that edits its logic (AR-09) |
| `compiler/src/own/*`, `sema/*`, `types/*` over the signal | — | `deferred` — same (AR-09; earlier G1 deferrals re-deferred) |
