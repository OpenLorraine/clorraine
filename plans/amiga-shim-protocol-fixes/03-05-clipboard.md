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

**Spec amendment (owner ruling at preflight, PF-008):** the §14.18 table row said
`clipboardClear(borrow)` → `bool` → "zero-length clip" (`spec/appendix-stdlib.md:992`), which a
12-byte write would contradict. Task 5.1.2 changes only that Rules cell, to
"empty FTXT form (`FORM`, size 4, `FTXT`)". The prose at `:984` ("writes an empty clip") and every
other spec text stay as they are.

## Programs that change

- `examples/amiga/optional-services.clo:160-174` writes a 24-byte `FORM`(16) `FTXT` `CHRS`(4)
  `clip` clip instead of raw `clip`; its line `clip: ok n 4` is unchanged.
- `examples/robustness/crash-safety/clip-raw.clo` (PF-001). It is the only probe that reads unit
  0 while it is still empty and then writes; that is the hold-off guard it exists for, because
  `clip-iff` reads only after its own writes. Its first raw write would now return false, and
  today the probe then prints `clipraw: err w1` and stops (`:26-29`). It changes in two places:
  - a refused first write no longer ends it; the result is discarded, as the read counts already
    are;
  - its second write becomes the 24-byte `FORM`(16) `FTXT` `CHRS`(4) clip, the same bytes as
    `clip-iff.clo:34-35`, so the write after the empty-unit read still reaches the device and must
    return.

  Its line stays `clipraw: ok w2 true`, so no gate assertion, registry row, or AGENTS.md text
  changes. Its header comment says raw clips are refused and why the second write is an IFF clip.
  ST-23 becomes a guard; #67's red evidence is `clip-reject`'s `w1` (ST-21).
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
