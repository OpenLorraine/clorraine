# File-size decisions

> Written only by the `assess-file-size` skill. One row per file; the newest verdict wins.
> **CodeOps Artifact Schema**: 1

| Path | Verdict | Reason | Lines | Date |
|------|---------|--------|-------|------|
| compiler/cbackend/src/codegen/ctree/ident.rs | keep-whole | the one place that builds C names: every constructor shares the escaping and the suffix rule, and a split would open the private text of a name | 779 | 2026-12-24 |
| compiler/cbackend/src/codegen/expr.rs | keep-whole | value and place rendering share one dispatch with the instance type resolver they both call; converted in place and re-judged at phase end | 750 | 2026-12-22 |
| compiler/front/src/ir/actions.rs | keep-whole | the planner's entry walk and the state its decision modules share; conditionals, moves, initializers and recipes are child modules and the records are in clc-ir | 822 | 2026-12-24 |
| compiler/front/src/ir/actions/conditionals.rs | keep-whole | one conditional planner: arm plans, consumed ranges and saves share the same arm walk | 893 | 2026-12-21 |
| compiler/front/src/ir/actions/initializers.rs | keep-whole | the initializer plan's public records and slot registry; the walk, literals and type arguments already live in child modules | 943 | 2026-12-21 |
| compiler/front/src/ir/actions/initializers/walk.rs | keep-whole | one initializer evaluation walk in source order; literal and lowering helpers already live in walk/ children | 863 | 2026-12-21 |
| compiler/front/src/ir/actions/moves.rs | keep-whole | one canonical move-fact schema and its per-body fill over the concrete graph and planned operations; splitting would duplicate the walk and fact tables | 824 | 2026-12-21 |
| compiler/front/src/ir/mono.rs | keep-whole | one instantiation record: instances and the per-instance requirements the ownership stage records and the audits read; the backend-read records move with the crate split | 1050 | 2026-12-22 |
| compiler/front/src/ir/verify/init_exprs.rs | keep-whole | the independent initializer obligation walk; settle and leak exemptions already live in init_exprs/ submodules | 729 | 2026-12-15 |
| compiler/front/src/own/generics.rs | keep-whole | pre-existing legacy generic walker; G3 changes only the new Check/IsNaN arm; split follow-up is deferred per the recorded plan scope | 1666 | 2026-12-17 |
| compiler/front/src/own/initializer_lowering.rs | keep-whole | one module-initializer lowering and view-retention walk over shared FunctionChecker state; splitting would export private fields and cross-file flows | 1399 | 2026-12-21 |
| compiler/front/src/own/instance_check.rs | keep-whole | pre-existing legacy instance checker; G3 edits only the new Check/IsNaN arm; split follow-up is deferred per the recorded plan scope | 5356 | 2026-12-17 |
| compiler/front/src/own/lower/cfg_checks.rs | keep-whole | one check-CFG settlement walk over shared FunctionChecker state and branch builders; splitting would export internals and split one flow | 1745 | 2026-12-21 |
| compiler/front/src/own/lower/discards.rs | keep-whole | one discarded-expression lowering and statement-owner settlement dispatch over shared FunctionChecker state; splitting would export private fields and cross-file flows | 997 | 2026-12-21 |
| compiler/front/src/own/lower/sequence.rs | keep-whole | one source-order settlement dispatch shares FunctionChecker state and recursive helpers; splitting would export private fields and cross-file flows | 2412 | 2026-12-21 |
| compiler/front/src/own/lower/value.rs | keep-whole | one expression-lowering dispatch method plus its cast, box allocation and global const fold helpers; splitting it would extract match arms from a single function body | 1701 | 2026-12-21 |
| compiler/front/src/types/mod.rs | keep-whole | one checked-type vocabulary and its pure queries; the crate split moves the vocabulary and leaves only the type-table helpers | 1193 | 2026-12-22 |
| compiler/ir/src/graph.rs | keep-whole | the graph schema: values, statements and terminators name each other and passes match them whole; places, control and origins are child modules, the builder is in build | 881 | 2026-12-24 |
| compiler/ir/src/plan.rs | keep-whole | one body plan and one action plan whose accessors share private maps; the record types of moves, checks, calls, closures, parts and recipes are already child modules | 820 | 2026-12-24 |
| compiler/ir/src/types/ty.rs | keep-whole | the type universe with its constructors, substitution and shape questions; one vocabulary both sides read, with no typing rule in it | 721 | 2026-12-24 |
| compiler/runtime/shim_host.c | keep-whole | One host runtime unit embedded whole into emitted C; static inline helpers the emitter includes as a single file | 740 | 2026-12-11 |
| compiler/tests/anf_lowering_impl_test.rs | keep-whole | one plan implementation pin suite sharing its compile/emit/assert harness; splitting would duplicate private harness state | 6327 | 2026-12-21 |
| compiler/tests/anf_lowering_spec_test.rs | keep-whole | one complementary host behavior-oracle suite sharing its own compile/run helper; splitting would export private harness state | 356 | 2026-12-17 |
| compiler/tests/approved_corrections_spec_test.rs | keep-whole | one runtime oracle per approved correction sharing the counted-handle fixture and both-helper-mode runner | 4063 | 2026-12-16 |
| compiler/tests/backend_boundary/audit.rs | keep-whole | one source scanner for the two boundary suites: comment and test stripping, items, impls and use trees share their brace and bracket matching | 1006 | 2026-12-24 |
| compiler/tests/backend_boundary/surface.rs | keep-whole | one reader of what a crate offers, with its own example | 344 | 2026-12-24 |
| compiler/tests/backend_boundary_spec_test.rs | keep-whole | one boundary rule set with its forbidden-use probes; the scanner, the rules and the refused names are modules | 373 | 2026-12-24 |
| compiler/tests/c_name_integrity_spec_test.rs | keep-whole | one oracle for C names: every case shares the leg matrix and the fixture loader | 1781 | 2026-12-24 |
| compiler/tests/cleanup_shapes_runtime_spec_test.rs | keep-whole | one runtime-control oracle for the cleanup shapes sharing the compile, strict-build, sanitizer and expectation harness across profiles | 2906 | 2026-12-15 |
| compiler/tests/concrete_actions_impl_test.rs | keep-whole | implementation checks of the planner's records against one shared program-planning harness | 1333 | 2026-12-16 |
| compiler/tests/concrete_actions_spec_test.rs | keep-whole | one planner oracle: copied plan model, invariants and the helper inventory read from emitted C | 2186 | 2026-12-16 |
| compiler/tests/concrete_actions_stores_spec_test.rs | keep-whole | one store-planning oracle sharing the copied plan model and invariant checks | 1796 | 2026-12-16 |
| compiler/tests/concrete_instances_impl_test.rs | keep-whole | implementation checks of the prepared concrete program sharing one analysis harness | 465 | 2026-12-16 |
| compiler/tests/declaration_records_impl_test.rs | keep-whole | one check of the declaration records over one analysis helper | 324 | 2026-12-24 |
| compiler/tests/determinism_spec_test.rs | keep-whole | one determinism oracle suite sharing one compile-matrix helper; splitting would duplicate private harness state | 354 | 2026-12-17 |
| compiler/tests/drop_boundary_spec_test.rs | keep-whole | one authority check: every rule reads one source index and changed copies prove it red; scanner and surface reader are modules, a split would export the index | 1581 | 2026-12-24 |
| compiler/tests/eval_emission_integrity_spec_test.rs | keep-whole | one shared strict-C/run harness across many spec cases has no small-interface seam; splitting would export private harness state and touch an immutable spec oracle during the plan | 5511 | 2026-12-17 |
| compiler/tests/evaluation_order_and_temporaries_spec_test.rs | keep-whole | one shared multi-profile compile-matrix harness across order cases has no small-interface seam; splitting would export private harness state and touch an immutable spec oracle during the plan | 4707 | 2026-12-17 |
| compiler/tests/initializer_actions_spec_test.rs | keep-whole | one independently written oracle for initializer plans with a shared runtime and plan harness | 1440 | 2026-12-14 |
| compiler/tests/ir_verifier_impl_test.rs | keep-whole | determinism, bounded-work and entry-point controls sharing one program builder | 477 | 2026-12-17 |
| compiler/tests/ir_verifier_spec_test.rs | keep-whole | one independently written verifier oracle sharing the seeded-plan harness and driver controls; splitting would export private harness state | 2067 | 2026-12-17 |
| compiler/tests/move_authority_spec_test.rs | keep-whole | one specification suite for move authority sharing its plan, verifier-corruption and strict-C sanitizer runtime harness | 801 | 2026-12-21 |
| compiler/tests/typed_c_emission_impl_test.rs | keep-whole | one fixture harness and the emitter's implementation tests that read the same entries; the length is the entry and compiler-run helpers | 372 | 2026-12-22 |
| compiler/tests/typed_c_emission_spec_test.rs | keep-whole | one oracle for the emitted C: every case shares the compile matrix, the counting handle and the run legs; a split would export the harness | 1961 | 2026-12-24 |
| tools/emission/tests/test_emission_diff.py | keep-whole | one suite around one fake-compiler harness for one tool; every case drives the same fixture root | 391 | 2026-12-22 |
| tools/perf/tests/test_vbcc.py | keep-whole | One specification suite for the linked vbcc text guard; its builders and measure test serve that single requirement | 410 | 2026-12-13 |
