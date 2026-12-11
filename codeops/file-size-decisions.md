# File-size decisions

> Written only by the `assess-file-size` skill. One row per file; the newest verdict wins.
> **CodeOps Artifact Schema**: 1

| Path | Verdict | Reason | Lines | Date |
|------|---------|--------|-------|------|
| compiler/runtime/shim_host.c | keep-whole | One host runtime unit embedded whole into emitted C; static inline helpers the emitter includes as a single file | 740 | 2026-12-11 |
