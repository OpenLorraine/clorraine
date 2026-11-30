# Clipboard: Amiga shim protocol fixes

> **Document**: 03-05-clipboard.md
> **Parent**: [Index](00-index.md)

## Overview

The 2.0+ clipboard device keeps only IFF clips. `clipboardWrite` stops reporting success for data
the device drops (FR-14), and `clipboardClear` writes a clip the device keeps (FR-15).

## Write

**Decision per AR-4:** `cl_clipboard_write` (`shim_hosted_amiga_optional_services.c:793-826`)
checks the data before it opens the unit. A clip is accepted when all hold:

| Check | Rule |
| ----- | ---- |
| Length | `length >= 12` |
| Header | bytes 0-3 are `FORM` |
| Size | `size` = big-endian bytes 4-7; `size >= 4` and `length == 8 + size + (size & 1)` (IFF pads an odd chunk to even) |

Otherwise it returns FALSE without opening the unit or sending a request. An accepted clip is
written exactly as today (`io_ClipID = 0`, `CMD_WRITE`, `CMD_UPDATE`, bounded retries) and the
return value is unchanged.

**Ruling per AR-4:** spec §14.18 ("starts a fresh clip, writes the whole clip, and sends
`CMD_UPDATE`") is unchanged; the `bool` reports a clip the device keeps. The `clipboardWrite` doc
says the data must be one IFF `FORM` (for text, `FORM … FTXT` with a `CHRS` chunk) and that other
data returns false and writes nothing. The module doc's sentence on non-IFF clips is updated.

## Clear

**Decision per AR-5:** `cl_clipboard_clear` (`:869-872`) writes the 12-byte empty text clip
`FORM`, `00 00 00 04`, `FTXT` through the same write path. **Ruling per AR-5:** this is the spec's
"empty clip"; the `clipboardClear` doc says so.

## Programs that change

- `examples/amiga/optional-services.clo:160-174` writes a 24-byte `FORM`(16) `FTXT` `CHRS`(4)
  `clip` clip instead of raw `clip`; its line `clip: ok n 4` is unchanged.
- `examples/robustness/crash-safety/clip-raw.clo`: its raw writes now return false; its line
  becomes `clipraw: ok w2 false` and its header comment says raw clips are refused.
- The build-only spec program at `compiler/tests/amiga_optional_spec_test.rs:690-697` is not run
  and is not changed.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| Data not a well-formed `FORM` | FALSE, unit not opened | AR-4 |
| Empty data | FALSE (length < 12) | AR-4 |
| Clear on a unit that cannot open | FALSE, as today | AR-5 |

## Testing Requirements
ST-21..ST-23 in [07](07-testing-strategy.md).
