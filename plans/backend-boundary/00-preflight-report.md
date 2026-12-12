# Preflight Report: backend-boundary (G1 plan)

> **Audit target**: `plans/backend-boundary/` (implements RD-01; the requirements set is context)
> **Independence**: ⚠️ written in the same session under auto-design; every scan ran in fresh read-only agents (two clustered auditors in iteration 1, one in iteration 2)
> **Result**: ✅ PREFLIGHT PASSED WITH NOTES — 0 critical; 11 major and all minors resolved across iterations 1–2; iteration 3 (scoped) verified every iteration-2 resolution and found 2 minor and 4 notes, all applied
> **Date**: 2026-12-12
> **CodeOps Artifact Schema**: 1

## Iteration 1 (soundness PE-01..PE-17, grounding PG-01..PG-17)

| Finding | Sev | Resolution |
|---|---|---|
| Gate rules after phase 3's own gate (PE-01, PG-08) | 🟠 | Moved into phase 3 (task 3.2.3) |
| Backend test modules vs the facade check; `TypeTable::default()` (PE-02, PG-04) | 🟠 | All nine move to the top crate through `test-support` (AR-13) |
| Review dispatch vs AGENTS.md; no phase-4 review (PE-03, PG-09) | 🟠 | AR-11; task 4.3.1 |
| `make dist` not run (PE-04) | 🟠 | 3.3.1 compares asset names with the baseline |
| Incomplete delegated notes (PE-05) | 🟠 | Every note completed |
| Emission diff: drop-helper mode, environment, fresh head, base recipe (PG-01, PG-02) | 🟠 | D1 |
| Allowlist kinds: functions, variants, trait impls (PG-05) | 🟠 | AR-06 |
| Minors (traceability, task verify, gate bookkeeping, JSON pass, commit BASE, scanner bypasses, doctests, versions, `pub(crate)` re-exports, docs sweep, release checks, inventories) | 🟡/🔵 | Applied (D1–D4, 02, 07, 99) |

## Iteration 2 (PH-01..PH-11)

| Finding | Sev | Resolution |
|---|---|---|
| PH-01 phase 2 breaks the test modules' compile; no `Types` from a bare table | 🟠 | Test call sites follow the signatures in phase 2; `Types::new(&TypeTable)` stays as a recorded constructor (AR-13) |
| PH-02 `test_support` cannot re-export methods/fields | 🟡 | `pub` wrapper functions (D3, AR-13) |
| PH-03 `OperandClass` path | 🟡 | `pub use` on its path (AR-14); citation fixed |
| PH-04, PH-05 stale references; 14 → 12 parameters | 🟡 | Fixed |
| PH-06 gate-rule details | 🟡 | D4 and 02 corrected; `instance_check.rs` exception placed |
| PH-07 `parse_module` shared | 🟡 | Copied; `ffi_symbols` moved |
| PH-08 ST-13 vs new files | 🟡 | New suite and fixtures allowed; re-run in 5.1.1 |
| PH-09 report missing | 🟡 | This report |
| PH-10, PH-11 | 🔵 | Baseline `dist` recipe; `super::` check; in-crate check removed in 4.2.1 |

## Iteration 3 (PI-01..PI-06, scoped to iteration-2 resolutions)

| Finding | Sev | Resolution |
|---|---|---|
| PI-01 statuses and report | 🟡 | Index, register and report name iterations 1–3 |
| PI-02 facade root file `backend.rs` gate legs | 🟡 | D4 `compiler/front/src/backend*`; ST-09 case |
| PI-03 citation order, leg sources | 🔵 | 02 corrected |
| PI-04 `own.rs:55` names `pin_positions` too | 🔵 | Line split (AR-14) |
| PI-05 where moved tests go | 🔵 | `codegen_internals_impl_test.rs`, `stdlib_shim_impl_test.rs` (AR-13, ST-13) |
| PI-06 `with_emitter` crossing | 🔵 | Wrappers take `Program` and return data (AR-13, D3) |

## Notes
- Every iteration-2 resolution is a text change or a recorded delegated decision within the iteration-2 scope; no new behavior.
- Issue capture: repo integration not configured.
