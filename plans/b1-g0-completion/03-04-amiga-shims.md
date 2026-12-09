# Amiga Shims

> **Document**: 03-04-amiga-shims.md
> **Parent**: [Index](00-index.md)

All hosted-amiga shim and `std.amiga.*` edits land in this phase (AR-37). Proof per fix follows
AR-41: an existing gate where one observes it, a `vamos` case where `vamos` can, otherwise a source
pin plus a known-limitations "not proven on a target" note.

## Halves of phase 3 items

- **#105** (AR-19): a non-trapping shim entry `cl_buffer_try_new` in `shim_host.c` and
  `shim_hosted_amiga.c` allocates the descriptor and the data without trapping, frees the descriptor
  when the data allocation fails, and returns `NULL`; `std.mem` binds it as `Buffer?` for `bufferNew`
  and `bufferFrom` (`bufferFrom` returns `null` before writing). `cl_buffer_new` (used by `arrayNew`)
  keeps trapping. Proof: host under `ulimit -v` → `null`; `vamos` with a request larger than its
  memory → `null`.
- **WS5-021**: the same `n == 0` guards in the hosted-amiga `cl_memcpy` copies.
- **WS6-003**: hosted-amiga `cl_text_f64` prints `nan`, `inf`, `-inf`. Proof: `vamos`.

## #256 — failed seek (AR-12, AR-29)

`cl_dos_seek`, `cl_dos_tell`, `cl_dos_file_length`: read `ferror` before the call; after a failing
`fseek`/`ftell` that set it, call `clearerr` and `fseek` back to the position `ftell` returned
before the call. An error present before the call stays (the #66 sticky `-1`). Docs
(`std.amiga.dos`, known limitations #256) drop the sticky-state text. Proof: source pin; `vamos`
cannot model a seek error (AR-41).

## WS5-020 — extend `***Break` (AR-15)

The waits that still ignore Ctrl-C route through `cl_wait_or_break` / `cl_wait_io_or_break`: the
audio waits, the serial/parallel/printer waits, `delayTicks`, and the requester waits; each is
listed against today's code first. Exec docs and known limitations §16 name the covered waits.
Proof: source pins; the `sdk-a500-fault-cleanup` break probes stay green.

## WS5-015 — commodity broker (AR-31)

`ActivateCxObj(broker, TRUE)` after the broker is built; the port stays the caller's; the docs say
the port's owner replies queued messages. Proof: source pin; the A600 services line unchanged.

## WS5-019 (AR-8, AR-40)

| # | Fix | Proof |
|---|---|---|
| a | the shim ends a failed `BeginUpdate` with `EndUpdate(l, FALSE)` and returns `false` (AR-32) | source pin |
| b | `openDisplay` uses `InitView`'s default position (AR-9); Boing, image viewer, scroller goldens recaptured (AR-20) | `sdk-a500-boing`, `-assets`, `-text` |
| c | restore the previous DMACON on close; known limitations §16 updated (AR-22) | the three gates; source pin |
| d | order `RectFill` coordinates in `layerFill` | source pin |
| e | bound the two remaining `TextLength` lengths (`cl_text_width`, the menu path) to 32767 | source pin |
| f | V44 `WBAPPICONA_PropagatePosition` only on V44+; `ASLFR_DoSaveMode` only on V38+, a save request below V38 returns `null` (AR-21) | A600 addons line; source pin |
| g | an AppWindow records its window; closing the window removes the AppWindow first (AR-22) | A1200 Workbench line; source pin |
| i | `"DH0:foo"` splits into drawer `DH0:` and file `foo` | source pin |
| j | a foreign ARexx message's reply carries `rm_Result1`/`rm_Result2` | source pin |
| m | the requested baud is set after `OpenDevice`, before `SDCMD_SETPARAMS` | source pin |
| n | closed with evidence: no `DTM_DRAW` since the redesign (`optional.c:1342`) | — |
| o | `narrator.device` joins the extended-request list after its request size is checked | source pin |
| p | the `DateStamp` prototype's return type matches the NDK | strict m68k build |

## #107 — audio (AR-7, AR-30)

Run the issue's probe first (record the result). Then `audioPlay` issues its `CMD_WRITE` with
`BeginIO` (amiga.lib; the vbcc leg checked) so `ADIOF_PERVOL` survives; if FS-UAE still plays no
tone, issue `ADCMD_PERVOL` inside `audioPlay`; if neither changes the recording, close #107 as an
emulator limit with the recordings. Proof: the recorded probe (440 Hz without `audioControl`);
`sdk-a500-paddle` unchanged; `runtime_size_spec_test` unchanged.
