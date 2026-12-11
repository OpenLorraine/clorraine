# Host Runtime: v1.5.0 Candidate follow-ups

> **Parent**: [Index](00-index.md)

## Flush stdout before a host fault (R4; AR-07)

- In `compiler/runtime/shim_host.c`, `cl_trap` and `cl_panic` call `fflush(stdout)` first, then write and flush their stderr line, then `abort()`. Update their comments to say that output already written to stdout is kept.
- Leave the Amiga shim (which already flushes) and the freestanding shim (unbuffered) unchanged.
- Host emitted C changes only in the `cl_trap`/`cl_panic` shim text (the embedded shim includes its comments); ST-07 checks that no other text differs.
