# Design

## D1 — Emission-diff tool (AR-05)

- `tools/emission/emission_diff.py` (Python 3 stdlib), run inside the SDK container. `make emission-diff BASE=<commit>` first builds head (`cargo build --bin clc`), then the base `clc` in a guarded scratch worktree under `build/tmp/emission/` with its own target directory, reusing the recipe of `docker/scripts/bench-base.sh` (commit validated, symlinked paths refused, stale worktrees pruned, cleanup on exit). `BASE` must be a commit; a tree or unknown ref is rejected with a message.
- Inputs: every `.clo` under `spec/tests/{corpus,run,staged,compile-fail}`, `examples/**`, `benchmarks/**` and the fuzzer seed programs (237 files at `a965a141`), sorted; `// cli:` lines in an input are honoured as extra arguments.
- Runs, each by both binaries from the head repository root on the same relative path, with a cleaned environment (`env -i PATH=… HOME=…`), a per-job timeout and a 1 GiB file-size limit:
  - every input × `host`, `hosted-amiga`, `hosted-amiga-13`, `freestanding`, with `CLORRAINE_FORCE_DROP_HELPERS` unset and with it set to `1`;
  - every input × `host` with `--diagnostics=json`.
- Compared byte for byte: emitted C, exit status, stderr. Exit status 101 (a compiler panic) is reported as its own category. The summary prints jobs per mode, identical, differing, panics, both binaries' sha256 and git revision, and whether head is dirty; the first differing line of each differing job; exit 1 on any difference or panic.
- The base `clc` is cached under `build/tmp/emission/<base-sha>/base-clc` and reused on the next run against the same commit (runtime refinement: the build, not the outputs, is the expensive part).
- Unit tests (`tools/emission/tests/`, fake compilers): enumeration, `// cli:` handling, modes, comparison, panic category, commit validation, reporting. `make emission-diff-test` runs them and is part of `make check`.
- Gate: `tools/emission/*` → `emission-diff-test`; the leg is added to `LEG_ORDER` and to `SUBSUMED_BY` for `check` and `verify`.

## D2 — Facade (AR-04, AR-06, AR-13, AR-14)

- `crate::backend` (phase 2) / `clc_front::backend` (phase 3): views `Lowered`, `Types`, `Modules`, `Ownership`, `Sema`, `Consts`, `Sources` (source locations and paths), plus re-exported raw items and wrapped front-end functions.
- `codegen` and `abi` non-test code names only `crate::backend::…`; free helpers take `Types<'_>` (12 `&TypeTable` parameters today, 108 `&self.sema.table` arguments). `Types::new(&TypeTable)` is a recorded `constructor` (AR-13); unconverted modules call converted helpers through it during conversion, and afterwards only `Lowered` and the moved tests use it.
- `Diagnostics` and `Profile` are passed to `emit` directly as `raw` items (reports and profile facts the backend needs).
- `pub(crate)` types that become raw items (`own::OperandClass`, `types::facts::graph::Graph`, …) are made `pub` items in place (their modules stay as they are); `pub(crate)` functions are wrapped by facade functions (AR-14).
- `ALLOWLIST`: see AR-06.

## D3 — Crate split (AR-08)

- `compiler/front/` (`clc-front`), `compiler/cbackend/` (`clc-cbackend`), `compiler/` (`clc`) per RD-01's table; each `Cargo.toml` has a literal `version = "1.5.0"` line (no workspace inheritance; `Makefile:35`, `stage.mjs`, `acceptance.sh`, `publish-vscode.yml` read `compiler/Cargo.toml` and keep working); `clc-cbackend` has `[lib] doctest = false`, and the doctest at `codegen.rs:1571` becomes a unit test; the doctests at `stack.rs:38` and `types/mod.rs:862` get `clc_front::` paths.
- `include_str!` paths updated (stdlib, spec registry, shims, C name data); `#line` text unchanged.
- `test_support` module in `clc-cbackend`, `#[doc(hidden)]`, behind feature `test-support`, enabled only by `clc`'s `[dev-dependencies]`; it provides `pub` wrapper functions over the `pub(crate)` internals the moved tests call (`with_emitter`, `drop_expr_text`, `planned_drop_helpers`, `unordered_struct_units`, `order_struct_units`, a `StructUnit` builder, …) that take `Lowered`/`Profile`/`Diagnostics` and return data, since methods and fields cannot be re-exported (AR-13).
- Re-exports in `clc` keep every `clc::…` path tests use.

## D4 — Enforcement (AR-07)

- `backend_boundary_spec_test.rs` holds the manifest, `forbid`, dev-dependency, source-scan, boundary and allowlist checks.
- Boundary scanner (over all of `compiler/cbackend/src`, `cfg(test)` included): rejects `clc_front` reach outside `clc_front::backend::…` (paths, `use` trees, aliases, globs, leading `::`, `extern crate`), `include!`/`include_str!`/`include_bytes!` with a non-literal path or a path outside `compiler/cbackend/src` and `compiler/runtime/`, `#[path]` and `cfg_attr(…, path = …)` outside `compiler/cbackend/src`, a dependency other than `clc-front = { path = "../front" }`, `doctest` enabled, and `cfg(feature = "test-support")` anywhere but the `test_support` module declaration. Probe fixtures are scanned as if they lived at `compiler/cbackend/src/probe.rs`.
- Gate rules (phase 3): `compiler/front/src/{own,ir}/*` and the root files `own.rs`, `ir.rs` → asan (the `instance_check.rs` exception moves to `compiler/front/src/own/instance_check.rs`); `compiler/cbackend/src/**` (codegen and `abi`) and the facade `compiler/front/src/backend*` (root file and directory) → asan, corpus-amiga, differential; `compiler/front/src/profile*` → corpus-amiga, differential; `compiler/runtime/*` unchanged; `compiler/*` keeps check, ubsan for every member; old-path cases in `test_gate.py` move with them.
- The phase-2 in-crate facade-only check (which also rejects `super::` paths leaving `codegen`/`abi`) is removed in 4.2.1, when the boundary scanner supersedes it.
