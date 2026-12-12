# Testing strategy

Spec suite: `compiler/tests/backend_boundary_spec_test.rs` (RD-01 acceptance), `tools/emission/tests/`, `tools/gate/tests/test_gate.py`.

| ST | Input | Expected | Trace |
|---|---|---|---|
| ST-01 | `emission_diff.py` with fake compilers: agree; one byte of C differs; exit status differs; stderr differs; one exits 101; an input with `// cli: --deny-warnings`; `FORCE_DROP_HELPERS` mode differs only; JSON mode differs only; `BASE` is a tree id | 0 differences, exit 0 / 1 difference with the first differing line, exit 1 / 1 / 1 / panic category, exit 1 / flag passed to both / reported under its mode / reported under its mode / rejected with a message | R1, AC-2 |
| ST-02 | `make emission-diff BASE=<plan baseline>` at every phase end | 0 differences, 0 panics, in all modes | R12, AC-2 |
| ST-03 | Workspace manifests | Members `compiler`, `compiler/front`, `compiler/cbackend`; cbackend's only dependency `clc-front = { path = "../front" }`; front has none; literal `version` lines; no `build.rs`, no external dependency | R4, AC-1 |
| ST-04 | Boundary probes (each also inside a `cfg(test)` module, scanned as `compiler/cbackend/src/probe.rs`): `use clc_front::sema::SemaOutput;`, `use clc_front as f;`, `use clc_front::*;`, `::clc_front::ast::Expr`, `extern crate clc_front as x;`, a renamed dependency, `include!("../../front/src/ast.rs")`, `include!(concat!(env!("X"), "/a.rs"))`, `#[path = "../../front/src/ast.rs"] mod a;`, `#[cfg_attr(test, path = "../x.rs")] mod b;`, `doctest = true`, `#[cfg(feature = "test-support")]` on another item; and the allowed `include_str!("../../runtime/shim_host.c")` | Each probe rejected; the allowed include and the delivered tree accepted | R8, AC-4 |
| ST-05 | Allowlist, with a fixture facade: an accessor added without a record line; a record line naming no item; a raw item gains a `pub` method; a raw item's public field names an unlisted front-end type; a view accessor returns an unlisted front-end type; a glob or module re-export in the facade; item and line removed together; the record's per-kind/tag counts | fail / fail / fail / fail / fail / fail / pass / counts match; `TypeTable`, `ConstFolder` only as views | R3, AC-5 |
| ST-06 | Member roots | Each has `#![forbid(unsafe_code)]` | R9, AC-7 |
| ST-07 | Top crate manifest | `test-support` only under `[dev-dependencies]`; the normal `clc-cbackend` dependency has no features | R6, AC-11 |
| ST-08 | Source-scanning tests | Walk all three members' `src`; find `parse/mod.rs` | R7, AC-9 |
| ST-09 | `test_gate.py` `select([...])` cases for one file in each moved directory, the root files (`own.rs`, `ir.rs`, `codegen.rs`, `backend.rs`), the facade directory, the shims, `tools/emission/*` | At least the base legs; `ir.rs`/`own.rs` check+ubsan+asan; `codegen.rs`, cbackend, facade asan+corpus-amiga+differential; tool → emission-diff-test | R10, AC-6 |
| ST-10 | Existing suites (`lsp_spec_test`, `docgen_spec_test`, `clorraine` suites, every spec suite); the `make asan`/`ubsan`/`drop-helpers` runners' `cargo test --test X` calls | Pass with unchanged expectations; the runners select the same suites | R12, AC-3 |
| ST-11 | `make dist` at the plan baseline and at head; `make dist-verify`; Windows cross check | Same four asset names; pass | R12, AC-3, AC-8 |
| ST-12 | Docs sweep grep | No moved `compiler/src/<module>` path or old shim accessor name (`Profile::shim`, `shim_suffix`, `shim_suffix_pieces`) outside historical plans and changelog | R11, AC-10 |
| ST-13 | `git diff <plan baseline> -- compiler/tests` (3.3.1 and 5.1.1) | Changes to existing files are only the listed allowed edits (02 §Allowed test edits) and moved backend tests; new files are only `backend_boundary_spec_test.rs`, its fixtures, `codegen_internals_impl_test.rs` and `stdlib_shim_impl_test.rs` (the moved tests) | R7, AC-9 |

## Red phase
ST-01 against the missing tool; ST-05 against today's tree (no facade); ST-03, ST-06–ST-08 against the one-crate tree; ST-09 against today's `gate.py` (moved paths select fewer legs); ST-04 against a scanner stub. ST-02, ST-10, ST-11 are invariants.

## Commands
- Task verify, phase 1: `make -C docker exec CMD="python3 -m unittest discover -s tools/emission/tests -t tools/emission"`; phase 2: `make -C docker exec CMD="cargo test -p clc --lib backend::"`; from 3.1.1: `make -C docker exec CMD="cargo test -p clc --test backend_boundary_spec_test"`.
- Task verify evidence: recorded at each phase's first task (each command's suite is created by that task; the plan's authoring run found 0 tests for all three, so none is claimed before then).
- Phase gate: `make gate BASE=<phase baseline commit>` and `make emission-diff BASE=<plan baseline commit>`; close-out `make verify`, plus release `make bench-compile` and the deep-input fixtures with release `clc`.
