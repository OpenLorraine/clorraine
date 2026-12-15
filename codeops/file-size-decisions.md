# File-size decisions

> Written only by the `assess-file-size` skill. One row per file; the newest verdict wins.
> **CodeOps Artifact Schema**: 1

| Path | Verdict | Reason | Lines | Date |
|------|---------|--------|-------|------|
| compiler/cbackend/src/codegen/shadow.rs | keep-whole | debug-only recorder of one temporary check; retired with the legacy decision path at the authority switch close-out | 944 | 2026-12-15 |
| compiler/front/src/backend/ALLOWLIST | keep-whole | one exact facade inventory compared as a whole by the boundary audit | 945 | 2026-12-15 |
| compiler/front/src/ir.rs | keep-whole | core graph schema and builder enforce one block/terminator contract; specialization records live in focused child modules | 976 | 2026-12-15 |
| compiler/front/src/ir/actions.rs | keep-whole | the planner's public operation, recipe, arm and field-range types plus the entry walk; each decision family already lives in ir/actions/ submodules | 1012 | 2026-12-15 |
| compiler/front/src/ir/shadow.rs | keep-whole | expected-manifest builder for the debug-only comparison; retired with it at the authority switch close-out | 781 | 2026-12-15 |
| compiler/front/src/ir/verify/init_exprs.rs | keep-whole | the independent initializer obligation walk; settle and leak exemptions already live in init_exprs/ submodules | 729 | 2026-12-15 |
| compiler/runtime/shim_host.c | keep-whole | One host runtime unit embedded whole into emitted C; static inline helpers the emitter includes as a single file | 740 | 2026-12-11 |
| compiler/tests/approved_corrections_spec_test.rs | keep-whole | one independently written oracle for the approved corrections sharing one strict-C and sanitizer harness; splitting would export the harness | 2940 | 2026-12-15 |
| compiler/tests/cleanup_shapes_runtime_spec_test.rs | keep-whole | one runtime-control oracle for the cleanup shapes sharing the compile, strict-build, sanitizer and expectation harness across profiles | 2906 | 2026-12-15 |
| compiler/tests/concrete_actions_impl_test.rs | keep-whole | one planner concern with a small shared harness; groups of 60-120 lines would duplicate or export it | 446 | 2026-12-13 |
| compiler/tests/concrete_actions_spec_test.rs | keep-whole | one independently written oracle; the only seam would export the whole copied plan model and its invariant harness | 1850 | 2026-12-13 |
| compiler/tests/initializer_actions_spec_test.rs | keep-whole | one independently written oracle for initializer plans with a shared runtime and plan harness | 1440 | 2026-12-14 |
| compiler/tests/ir_verifier_impl_test.rs | keep-whole | determinism, bounded-work and entry-point controls sharing one program builder | 399 | 2026-12-15 |
| compiler/tests/ir_verifier_spec_test.rs | keep-whole | one independently written verifier oracle sharing the seeded-plan harness and the driver forcing controls | 1690 | 2026-12-15 |
| compiler/tests/shadow_comparison_spec_test.rs | keep-whole | one oracle for the comparison with a shared manifest builder | 648 | 2026-12-14 |
| tools/perf/tests/test_vbcc.py | keep-whole | One specification suite for the linked vbcc text guard; its builders and measure test serve that single requirement | 410 | 2026-12-13 |
