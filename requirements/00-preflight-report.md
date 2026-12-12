# Preflight Report: requirements (IR as the backend contract, #147)

> **Audit target**: `requirements/` (README.md, 00-ambiguity-register.md, RD-01..RD-04)
> **Context documents**: #147, #45, #46, `spec/17-codegen.md`, `spec/04-expressions.md`, `plans/v1.5.0-release/00-index.md`, `compiler/`, `tools/gate/gate.py`, `tools/perf/bench.py`
> **Independence**: ⚠️ the artifact was written in the same session; every scan ran in fresh read-only agents (two clustered auditors in iteration 1, one in iterations 2 and 3)
> **Result**: ✅ PREFLIGHT PASSED WITH NOTES — 3 critical and 24 major resolved across 3 iterations; minors fixed; 0 open
> **Date**: 2026-12-12
> **CodeOps Artifact Schema**: 1

## Iteration 1 (clustered: soundness PA-01..PA-33, grounding PB-01..PB-22)

| Merged finding | Sev | Resolution |
|---|---|---|
| Facade `pub use` exposes every `pub` field (PB-01/PA-02) | 🔴 | Opaque view types (AR-13, owner) |
| Verifier contradicts spec 17 §4–§6 "zero is empty" (PA-01/PB-02) | 🔴 | RD-02 verifier restated; positive fixtures (AR-21) |
| Generic code monomorphized in the backend (PB-03) | 🔴 | Named deferral to RD-02's plan (AR-14, owner) |
| Count-based allowlist (PA-03) | 🟠 | Exact-name record (AR-13, AR-21) |
| Shim move breaks `#line` and `Profile` methods (PA-04/PB-05) | 🟠 | Shim files stay in `compiler/runtime/`; accessors move to the backend (AR-21) |
| `gate.py` would lose legs (PA-05/PB-06) | 🟠 | Gate rules move with the code (RD-01) |
| Shadow compare undefined; 93 sites not all drops (PA-06/PB-04) | 🟠 | Record unit and classification (RD-02) |
| `assign`'s old-value release implicit (PA-07) | 🟠 | Explicit IR fact (RD-02) |
| G3 output rule contradicts #128/#132/#133 (PA-08) | 🟠 | Narrowed (AR-18, owner) |
| Spec 17 §11 not in the deferral (PA-09) | 🟠 | AR-04 widened (AR-18, owner) |
| Runtime checks unowned (PA-10) | 🟠 | RD-03 Must (AR-18, owner) |
| G4 end state; `types` reach (PA-11/PB-15) | 🟠 | Named deferral AR-19a (owner) |
| vbcc not measured (PA-12/PB-08) | 🟠 | vbcc metric in RD-02 (AR-17, owner) |
| Nesting bound undefined (PA-13) | 🟠 | Named deferral AR-19b (owner) |
| No emission-diff tool (PB-07) | 🟠 | RD-01 Must (AR-21) |
| Spec tests pin C (PB-09) | 🟠 | Preserve; per-case ruling (AR-16, owner) |
| #46 covers moves (PB-04) | 🟠 | Drops + emptying; moves split (AR-15, owner) |
| Minors (module table, bypasses, `forbid(unsafe_code)`, docs sweep, ICE channel, exemptions, triage, numbering, order suites, printer details, #45 scope, `make verify`, entry condition, …) | 🟡 | Applied (AR-20, AR-21) |

## Iteration 2 (PC-01..PC-12)

| ID | Sev | Resolution |
|---|---|---|
| PC-01 raw front-end types re-expose `pub` surfaces (`TypeTable`) | 🟠 | Returned-type rule; `view`/`raw`/`constructor` kinds; raw surfaces recorded (AR-22) |
| PC-02 no existing internal-error path | 🟠 | Panic with fixed text, exit 101 (AR-10, owner) |
| PC-03 tests read moved sources | 🟠 | Path-only edits allowed in named files |
| PC-04..PC-11 | 🟡/🔵 | Applied (test-support feature, gate legs, sweep, tags, register order, counts, docgen) |
| PC-12 size spike only a Should | 🔵 | Must before RD-03's plan (AR-23, owner) |

## Iteration 3 (PD-01..PD-05; scoped to iteration-2 fixes)

| ID | Sev | Resolution |
|---|---|---|
| PD-01 moved unit tests use `CARGO_MANIFEST_DIR` (`types/table/sizes.rs:804`, `stdlib.rs:1407`) | 🟠 | Path-only edits allowed; verified by grep: no other in-tree use besides `codegen/program.rs:6504`, whose test moves to the top crate |
| PD-02 types named by raw items not recorded | 🟡 | Allowlist test requires them to be facade items |
| PD-03 AC-6 widened legs | 🟡 | Root files select their directories' legs |
| PD-04 `test-support` in release | 🟡 | Dev-dependency only, asserted by a test |
| PD-05 stale status lines | 🟡 | Updated; RD-03 banner names the AR-23 spike |
| Note: panic header precedes the text | 🔵 | AC-5 checks that stderr contains the text |

## Notes

- At preflight: AR-04 (+ AR-23 spike) → RD-03; AR-14 → RD-02; AR-19 a/b → RD-04. **Subsequent owner ruling (2026-12-12):** [AR-14](00-ambiguity-register.md) resolved in favor of late IR-level monomorphization. [RD-02](RD-02-single-drop-authority.md) now reflects that decision.
- Verified facts: module reach counts (text counts), 93 `needs_drop` tokens (91 calls), 764 `format!`, `driver.rs:243` the only `codegen::emit` caller, exit 101 on a compiler-thread panic (`stack.rs:51`).
- Issue capture: repo integration is not configured; no candidates.
