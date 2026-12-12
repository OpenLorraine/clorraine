# Testing strategy

Spec suite: `compiler/tests/backend_boundary_spec_test.rs` (RD-01 acceptance), plus `tools/emission/tests/` and `tools/gate/tests/test_gate.py`.

| ST | Input | Expected | Trace |
|---|---|---|---|
| ST-01 | `emission_diff.py` with two fake compilers that agree / differ in one byte of C / differ in exit status / differ in stderr | 0 differences / 1 reported with the first differing line / 1 / 1; exit 0 / 1 / 1 / 1 | R1, AC-2 |
| ST-02 | `make emission-diff BASE=<plan baseline>` after each phase | 0 differences over all inputs and four profiles | R12, AC-2 |
| ST-03 | Workspace manifests | Members `compiler`, `compiler/front`, `compiler/cbackend`; cbackend's only dependency `clc-front = { path = "../front" }`; front has none; no `build.rs`, no external dependency | R4, AC-1 |
| ST-04 | Boundary probes: `use clc_front::sema::SemaOutput;`, `use clc_front as f;`, `use clc_front::*;`, `::clc_front::ast::Expr`, `extern crate clc_front as x;`, renamed dependency, `include!("../../front/src/ast.rs")`, each inside a `cfg(test)` module too | Each rejected; delivered tree accepted | R8, AC-4 |
| ST-05 | Allowlist: add an accessor without a record line; a record line with no item; a `raw` item gains a `pub` method; remove item and line together; a view accessor returning an unlisted front-end type | fail / fail / fail / pass / fail; `TypeTable`, `ConstFolder` only as views | R3, AC-5 |
| ST-06 | Member roots | Each has `#![forbid(unsafe_code)]` | R9, AC-7 |
| ST-07 | Top crate manifest | `clc-cbackend`'s `test-support` feature only under `[dev-dependencies]`; the normal dependency has no features | R6, AC-11 |
| ST-08 | Source-scanning tests | Walk all three members' `src`; find `parse/mod.rs` | R7, AC-9 |
| ST-09 | `make gate DRY=1` per moved directory, root file and shim | At least the base legs; `ir.rs`/`own.rs` check+ubsan+asan; `codegen.rs` asan+corpus-amiga+differential | R10, AC-6 |
| ST-10 | Existing suites (`lsp_spec_test`, `docgen_spec_test`, `clorraine` suites, all spec suites) | Pass with unchanged expectations | R12, AC-3 |
| ST-11 | `make dist`, `make dist-verify`, Windows cross check | Same four assets; pass | R12, AC-3, AC-8 |
| ST-12 | Docs sweep grep | No moved `compiler/src/<module>` path outside historical plans and changelog | R11, AC-10 |

## Red phase
ST-01 against the empty tool; ST-03..ST-08 against the one-crate tree (fail: no members, no facade); ST-09 against today's `gate.py` (new paths select fewer legs). ST-02 and ST-10/ST-11 are invariants (green before and after).

## Commands
- Task verify: `make -C docker exec CMD="cargo test --test backend_boundary_spec_test"` (from phase 2: the in-crate allowlist unit test), `make emission-diff-test`.
- Task verify evidence: recorded at execution start (the suite does not exist yet; `make emission-diff-test` from phase 1).
- Phase gate: `make gate BASE=<phase base>` plus `make emission-diff BASE=<plan baseline>`; close-out `make verify`.
