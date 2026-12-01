# Findings ledger: Amiga shim protocol fixes

| Finding | Phase | Severity | Area | Ruling |
| ------- | ----- | -------- | ---- | ------ |
| RV-001 | 1 | MINOR | Makefile, AGENTS.md, docker/scripts/irq-chain.c | fixed |
| RV-002 | 1 | MINOR | docker/scripts/irq-chain-check.sh | fixed |
| SR-001 | 2 | MAJOR | compiler/runtime/shim_hosted_amiga.c, docs/known-limitations.md | fixed |
| SR-002 | 2 | MINOR | compiler/runtime/shim_hosted_amiga.c | fixed |
| SR-003 | 2 | MINOR | docs/amiga-sdk/registry.tsv | fixed |
| SA-001 | 2 | MINOR | compiler/runtime/shim_hosted_amiga.c | fixed |
| RV-001 | 2 | MINOR | docs/known-limitations.md, registry.tsv, docker/scripts/a600-addons-smoke.sh | fixed |
| SR-001 | 3 | MINOR | docs/known-limitations.md | fixed |
| RV-001 | 3 | MINOR | compiler/runtime/shim_hosted_amiga_optional_ui.c | deferred |
| SR-001 | 4 | MINOR | stdlib/std.amiga.exec.clo, docs/known-limitations.md, compiler/runtime/shim_hosted_amiga.c | fixed |
| SR-002 | 4 | MINOR | docker/scripts/fault-cleanup-walker.c | deferred |
| SR-003 | 4 | MINOR | docker/scripts/a500-fault-cleanup-smoke.sh | fixed |
| SR-001 | 5 | MINOR | compiler/runtime/shim_hosted_amiga_optional_services.c, stdlib/std.amiga.clipboard.clo, docs/known-limitations.md | fixed |
| SR-002 | 5 | MINOR | docker/scripts/a600-addons-smoke.sh | fixed |
| GATE-001 | 6 | MINOR | compiler/runtime/shim_hosted_amiga.c (escaped from Phase 4: `(void)unused;` in `cl_dos_restore_dir` is a vbcc "statement has no effect" warning; the Phase 4 gate did not run `corpus-amiga`; caught by the Phase 6 `make verify`) | fixed |
