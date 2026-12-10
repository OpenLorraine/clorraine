# Runtime, Standard Library, and Spec (host, freestanding)

> **Document**: 03-03-runtime-stdlib.md
> **Parent**: [Index](00-index.md)

Phase 3 changes only the host and freestanding shim text, `c_names.txt` and the spec text. The
hosted-amiga halves are in 03-04 (AR-37).

## #105

All of #105 lands in phase 4 (03-04). The `std.mem` binding is shared by every profile, so the
host and hosted-amiga shim entries must arrive together (AR-37).

## WS5-021 — host and freestanding edges

- **Zero-length copies.** `cl_memcpy` and `cl_buffer_append` (host `shim_host.c:106-109`, `:212`)
  return without calling `memcpy` when `n == 0`, and `cl_buffer_write` (`:229`) skips only its
  copy, so an empty write still extends the length to its offset (AR-50); a NULL source is then
  legal.
  - `cl_memcpy` has no caller today.
  - `bufferFrom` reaches `cl_buffer_write` with `src.ptr`, and the zero-state empty view has a
    NULL pointer (`shim_host.c:60-62`).
- **Negative and empty lengths.** The host `Write` (`shim_host.c:667-670`) returns -1 for
  `len < 0` and 0 for `len == 0`, before `fwrite` (AR-50); `Read` returns 0 for both. Today it casts a negative `int` to `size_t`. `writeBytes` passes
  `i32(len(buf))` (`std.io.clo:68`), which wraps negative for a slice of 2 GiB or more.
- **Freestanding.** The freestanding shim gains `memmove` (GCC may emit calls to it).
  - `_start` (`shim_freestanding.c:331-334`, unconditional today) is defined only for the m68k,
    x86-64 Linux and AArch64 Linux branches (`:108`, `:129`, `:151`). The generic `#else` branch
    (`:177`), whose platform C runtime supplies the entry, defines none.
  - The emitted text still holds every branch, so the spec-test substring checks
    (`freestanding_spec_test.rs:240`, `stage_spec_test.rs:2016`) still pass.

The hosted-amiga copies of these helpers, and its `Write`, change in phase 4. Any new file-scope
shim name is added to `compiler/src/codegen/c_names.txt` (`c_name_integrity_impl_test.rs:828-850`),
and any new shim macro to `c_macros.txt` (the AR-23 exact check).

## WS6-003 — non-finite floats (AR-6, AR-33)

The host `cl_text_f64` serves templates and `text()`; `f32` values are promoted to `double`. It
formats NaN as `nan` (no sign), +∞ as `inf` and −∞ as `-inf`, detected by bit tests before `%g`.
The hosted-amiga shim changes in phase 4.

## Spec text (AR-6, AR-21; the owner's rulings)

- **Float spelling.** `spec/04-expressions.md`, beside the float text rule (S2a, `:288-289`), and
  `spec/appendix-stdlib.md`, beside the `text(v)` row (§5, `:130`): non-finite values print `nan`,
  `inf` and `-inf` on every profile that formats.
- **Kickstart minimums.**
  - `spec/appendix-amiga.md:235-250`: each minimum says 2.04 (V37) where the code opens V37.
  - `spec/appendix-amiga.md:27`: "Kickstart 2.0+ Workbench surface" says 2.04 (V37), since
    workbench, icon, expansion and keymap open at V37.
- **ASL save mode.** The save mode works on the module's minimum (2.04) through `ASLFR_Flags1 =
  FRF_DOSAVEMODE` (AR-21 reopened). There is no `null` contract.
  - The appendix-amiga ASL row keeps "save mode 2.04" and its minimum becomes 2.04.
  - `spec/appendix-stdlib.md:919` ("Save mode is V38/2.04+") says 2.04+.
  - `:923` stays consistent with that.
- **`Box` rows.** `spec/appendix-stdlib.md:89-92` spell `take value: T` and `borrow box: Box<T>`,
  with the parameter mode first, as `spec/grammar.ebnf.md:86` requires. The four parallel rows in
  `spec/11-memory.md:109-112` are respelled the same way (AR-21 as extended, 2026-12-10).

`./spec/check.sh` stays green.
