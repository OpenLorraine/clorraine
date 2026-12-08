# Read Errors: v1.5.0 Candidate Fixes

> **Document**: 03-03-read-errors.md
> **Parent**: [Index](00-index.md)

## Overview

#66: `readFile` returns `fread`'s count on the host and hosted-Amiga profiles, so a read error and
end of file both return `0`. The owner's ruling (AR-8): `readFile` returns `-1` on a read error.

## Contract (AR-8)

| Situation | `readFile` returns |
|---|---|
| bytes moved | the count (1..`len(buf)`) |
| end of file, no bytes moved | `0` |
| read error, no bytes moved | `-1` |
| bytes moved, then an error | the count; the next call returns `-1` |
| empty `buf` | `0` (no read is attempted) |

## Proposed Changes

- `compiler/runtime/shim_host.c` `Read` (:645) and `compiler/runtime/shim_hosted_amiga.c` `Read`
  (:1944): after `fread`, return `-1` when no bytes were moved and the stream's error indicator
  is set (`ferror`); otherwise the count. The error indicator stays set, so a call after a
  partial read that hit an error returns `-1`. A `len` of zero returns `0` without calling `fread`.
- `compiler/runtime/shim_freestanding.c` `Read` is unchanged (file I/O traps `E11214`).
- `stdlib/std.io.clo`: the module comment and the `readFile` doc comment state the contract.
- `spec/appendix-stdlib.md`: the appendix has no `std.io` section, so a new `### 4.1 Byte
  transfers (std.io)` subsection after the §4 convention table holds a `readFile` row in the
  §14.21 table shape (`readFile(borrow, buf)` | `i32` | bytes, 0 EOF, -1 error) (the owner's
  ruling; the `recvSocket` row at §14.21 is the precedent).
- `docs/c-to-clorraine.md` (§3 after the `readFile` sample, and the "Count plus status" row of the
  error-shape table) and `site/language/from-c.md` (after its `readFile` sample) say today that a
  count of zero or less is end of file or an error and that a caller must wrap the count to tell
  them apart; both state the new contract instead (`0` end of file, `-1` a read error).
- `writeBytes` is unchanged (out of scope, AR-1).

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| Read error before any byte | `-1` | AR-8 |
| Read error after some bytes | the count, then `-1` on the next call | AR-8 |

## Testing Requirements
- ST-18..ST-20 (07): on the host, a directory opened for reading fails with `EISDIR`; on
  hosted-amiga, where a read error cannot be produced from a program (opening a directory fails
  first), the shim's `Read` is pinned in source and the `file-copier` corpus output stays
  unchanged under `vamos` and FS-UAE.
