# File-size decisions

> Written only by the `assess-file-size` skill. One row per file; the newest verdict wins.
> **CodeOps Artifact Schema**: 1

| Path | Verdict | Reason | Lines | Date |
|------|---------|--------|-------|------|
| compiler/cbackend/src/codegen/shadow.rs | keep-whole | debug-only recorder and comparison of one temporary check; retired with the legacy decision path at the authority switch close-out | 1104 | 2026-12-14 |
| compiler/front/src/backend/ALLOWLIST | keep-whole | One exact facade inventory. The boundary audit compares totals and public names together; splitting would add a loader and fragment the non-IR budget. | 892 | 2026-12-12 |
| compiler/front/src/ir.rs | keep-whole | Core graph schema and builder enforce one block/terminator contract. New specialization records belong in focused child modules; extracting builder internals would expose the unfinished graph. | 939 | 2026-12-12 |
| compiler/front/src/ir/actions.rs | keep-whole | the planner's public operation, recipe and plan types plus the entry walk; each decision family already lives in ir/actions/ submodules | 908 | 2026-12-14 |
| compiler/front/src/ir/shadow.rs | keep-whole | expected-manifest builder for the debug-only comparison; retired with it at the authority switch close-out | 852 | 2026-12-14 |
| compiler/runtime/shim_host.c | keep-whole | One host runtime unit embedded whole into emitted C; static inline helpers the emitter includes as a single file | 740 | 2026-12-11 |
| compiler/tests/approved_corrections_spec_test.rs | keep-whole | one independently written oracle for the approved corrections sharing one strict-C and sanitizer harness; splitting would export the harness | 1748 | 2026-12-14 |
| compiler/tests/concrete_actions_impl_test.rs | keep-whole | one planner concern with a small shared harness; groups of 60-120 lines would duplicate or export it | 446 | 2026-12-13 |
| compiler/tests/concrete_actions_spec_test.rs | keep-whole | one independently written oracle; the only seam would export the whole copied plan model and its invariant harness | 1850 | 2026-12-13 |
| compiler/tests/initializer_actions_spec_test.rs | keep-whole | one independently written oracle for initializer plans with a shared runtime and plan harness | 1440 | 2026-12-14 |
| compiler/tests/shadow_comparison_spec_test.rs | keep-whole | one oracle for the comparison with a shared manifest builder | 648 | 2026-12-14 |
| compiler/tests/shadow_replay_spec_test.rs | keep-whole | one replay oracle sharing the job runner and activation controls | 881 | 2026-12-14 |
| tools/perf/tests/test_vbcc.py | keep-whole | One specification suite for the linked vbcc text guard; its builders and measure test serve that single requirement | 410 | 2026-12-13 |
