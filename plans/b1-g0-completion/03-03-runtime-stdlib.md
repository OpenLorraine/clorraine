# Runtime, Standard Library, and Spec (host, freestanding)

> **Document**: 03-03-runtime-stdlib.md
> **Parent**: [Index](00-index.md)

Phase 3 changes only host and freestanding shim text and spec text; the hosted-amiga halves are in
03-04 (AR-37).

## #105

All of #105 lands in phase 4 (03-04): the `std.mem` binding is shared by every profile, so the host
and hosted-amiga shim entries must arrive together (AR-37).

## WS5-021 — host and freestanding edges

`cl_memcpy` (host) returns without calling `memcpy` when `n == 0` (a NULL source is then legal);
negative lengths are rejected where an `int` length reaches `size_t` (`Read`/`Write` already guard);
the freestanding shim gains `memmove` (GCC may emit calls to it) and the generic fallback drops its
`_start`. The hosted-amiga copies of these helpers change in phase 4.

## WS6-003 — non-finite floats (AR-6, AR-33)

Host `cl_text_f64` (templates and `text()`) formats NaN as `nan` (no sign), +∞ as `inf`, −∞ as
`-inf`, detected by bit tests, before `%g`. The hosted-amiga shim changes in phase 4.

## Spec text (AR-6, AR-21)

- `spec/04-expressions.md` beside the float text rule (S2a), and `spec/appendix-stdlib.md` beside
  the text conversion row: non-finite values print `nan`, `inf`, `-inf` on every profile that
  formats.
- `spec/appendix-amiga.md:235-250`: each Kickstart minimum says 2.04 (V37) where the code opens
  V37; the ASL row says the save mode needs V38 and a save request below V38 returns `null`.
- `spec/appendix-stdlib.md:88-90`: the `Box` rows say `take value: T`.
`./spec/check.sh` stays green.
