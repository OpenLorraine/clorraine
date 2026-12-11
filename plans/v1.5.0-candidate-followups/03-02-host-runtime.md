# Host Runtime: v1.5.0 Candidate follow-ups

> **Parent**: [Index](00-index.md)

## Flush stdout before a host fault (R4; AR-07)

- In `compiler/runtime/shim_host.c`, `cl_trap` and `cl_panic` call `fflush(stdout)` first, then write and flush their stderr line, then `abort()`. Update the comments to say that output already written to stdout is kept.
- Leave the Amiga shim (which already flushes) and the freestanding shim (unbuffered) unchanged.
- Host emitted C changes only by these shim lines; ST-07 checks that no other text differs.
