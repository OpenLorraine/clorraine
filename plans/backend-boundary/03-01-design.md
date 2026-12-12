# Design

## D1 — Emission-diff tool (AR-05)
`tools/emission/emission_diff.py run --base <commit> [--profiles …] [--out build/tmp/emission]`: worktree at base, `cargo build --bin clc --target-dir build/tmp/emission/base-target` there, head `clc` from `target/debug/clc`; inputs enumerated from the head tree (sorted); each input × profile run by both binaries from the head root with the same relative path into separate output files; compare C bytes, exit status and stderr; report counts and the first differing line per job; exit 1 on any difference. `emission_diff.py selftest` and `tools/emission/tests/` cover input enumeration, comparison and reporting with fake compilers. Make targets `emission-diff`, `emission-diff-test` (in `make check`).

## D2 — Facade (AR-04, AR-06)
- `crate::backend` (phase 2) / `clc_front::backend` (phase 3): view structs with private fields over the front-end outputs, accessors returning plain data (`raw` items) or other views; `TypeTable` and `ConstFolder` only through `Types` and `Consts`.
- `codegen` and `abi` name only `crate::backend::…` (phase 2) and keep their own modules otherwise; free helpers take `Types<'_>` instead of `&TypeTable`.
- `ALLOWLIST` record and the allowlist test (phase 2 in-crate unit test; phase 4 moves it to the spec suite).

## D3 — Crate split (AR-08)
- `compiler/front/` (`clc-front`): the 20 front-end modules + `backend`; `compiler/cbackend/` (`clc-cbackend`): `codegen` (with the C name data files), `abi`, `shim` (accessors over `compiler/runtime/` via `include_str!("../../runtime/…")`), `test_support` (feature `test-support`, `#[doc(hidden)]`); `compiler/` (`clc`): `driver`, `clorraine`, `lsp`, binaries, re-exports `pub use clc_front::{ast, …}` and `pub use clc_cbackend::codegen` so `clc::…` paths keep working.
- `include_str!` paths updated; `#line` strings unchanged; `forbid(unsafe_code)` in each root.

## D4 — Enforcement (AR-07)
- `backend_boundary_spec_test.rs`: manifest checks, boundary scan with probe fixtures, allowlist (moved from phase 2), `forbid` check, `test-support` dev-dependency check, source-scan coverage (finds `parse/mod.rs`).
- `gate.py` rules for `compiler/front/src/{own,ir}/*` and root files, `compiler/cbackend/src/*`, `compiler/runtime/*` unchanged, `tools/emission/*`; `test_gate.py` cases.
- Docs sweep per RD-01.
