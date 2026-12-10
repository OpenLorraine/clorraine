# Amiga Shims

> **Document**: 03-04-amiga-shims.md
> **Parent**: [Index](00-index.md)

Every hosted-amiga shim and `std.amiga.*` edit lands in this phase (AR-37). Each fix gets its
proof by AR-41:

- an existing gate, where one observes the fix;
- a `vamos` case, where `vamos` can observe it;
- otherwise a source pin scoped to the function body (the existing `shim_function()`/`body()`
  helpers), plus a known-limitations note "not proven on a target".

Any new file-scope shim name is added to `c_names.txt`, and any new shim macro to `c_macros.txt`
(the AR-23 exact check). Existing implementation pins that a fix changes are updated as intended
changes. They are listed here:

- `amiga_fault_cleanup_impl_test.rs:678`, `:1380-1388`, `:1408-1422`
- `amiga_crash_safety_impl_test.rs:233-245`
- `amiga_workbench_impl_test.rs:397`, `:409-423`, `:792`
- `amiga_protocol_impl_test.rs:213`, `:575-600`
- `amiga_optional_impl_test.rs:695`
- `amiga_video_impl_test.rs:297` (the raster flip)
- `amiga_exec_impl_test.rs:644` (`cl_delay_ticks`)

`shim_function()` and `body()` are helpers local to each test file, so the new impl suite copies
one.

## Halves of phase 3 items

- **#105 (AR-19).** A non-trapping shim entry, `cl_buffer_try_new`, goes into `shim_host.c` and
  `shim_hosted_amiga.c`.
  - **Allocation:** it allocates the descriptor and the data without trapping. It frees the
    descriptor when the data allocation fails and returns `NULL`.
  - **Size 0:** it keeps `cl_alloc`'s 1-byte rule (`shim_host.c:74-80`,
    `shim_hosted_amiga.c:1369-1375`). `bufferNew(0)` and `bufferFrom` of an empty slice therefore
    return an empty non-null buffer.
  - **Binding:** `std.mem` binds it for `bufferNew` and `bufferFrom`. Both already return
    `Buffer?`, and the spec already promises `null` (`spec/appendix-stdlib.md:40-41`).
    `bufferFrom` returns `null` before writing.
  - **What stays the same:** `cl_buffer_new` (used by `arrayNew`) keeps trapping.
  - **Proof:**
    - host under `ulimit -v`, on the plain leg only;
    - `vamos` with a request larger than its memory, on both Amiga profiles;
    - a source pin for `bufferFrom`'s null path.
- **WS5-021.** The same guards go into the hosted-amiga `cl_memcpy` (`:1401`),
  `cl_buffer_append` (`:1507`) and `cl_buffer_write` (`:1524`), with the host's rules (AR-50:
  `cl_buffer_write` skips only its copy). `Write` (`:1966-1969`) returns -1 for `len < 0` and 0
  for `len == 0`. Proof: function-scoped source pins, the Amiga half of ST-20, written in task
  4.1.1.
- **WS6-003.** The hosted-amiga `cl_text_f64` prints `nan`, `inf` and `-inf`. Proof: `vamos`, on
  both Amiga profiles.

## #256 — failed seek (AR-12, AR-29)

Covers `cl_dos_seek`, `cl_dos_tell` and `cl_dos_file_length` (`shim_hosted_amiga.c:668-724`).

- **Write-mode streams.** A seek first settles the stream with `fseek(stream, 0L, SEEK_CUR)` (AR-51; it was `fflush`, which C leaves undefined on the `"rb"` streams and vbcc's drops the read buffer), and any error that reports stays: a
  lost write is never cleared.
- **The seek.** Read `ferror` and `ftell` before the call.
  - If that `ftell` fails, return `FALSE` without seeking.
  - After a failing `fseek` that set the error, call `clearerr`, then `fseek` back to the position
    read before. If that restoring `fseek` fails, the error stays and the call returns `FALSE`.
- **`cl_dos_tell`.** It only clears an error that its own failing `ftell` set; there is no position
  to restore.
- **Earlier errors.** An error present before the call stays (the #66 sticky `-1`).
- **Docs.** `std.amiga.dos` and the known-limitations #256 row drop the sticky-state text.
- **Proof:** function-scoped source pins of each path. `vamos` cannot model a seek error (AR-41).

## WS5-020 — extend `***Break` (AR-15, narrowed by the owner)

These waits route through the existing break helpers (`cl_wait_or_break`,
`cl_wait_io_or_break`, `cl_check_break`, `shim_hosted_amiga.c:489-568`):

- **Audio.**
  - `audioStop` (`cl_audio_stop`, `:7055-7064`) uses a breakable variant of
    `cl_audio_finish_channel`, whose `WaitIO` goes through `cl_wait_io_or_break`.
  - The drop (`cl_audio_free`, after `cl_res_remove`, `:6967-6980`) keeps the plain variant, so a
    break can never leave channels allocated system-wide.
  - `audioPlay`'s `WaitIO` follows a non-NULL `CheckIO`, so it never blocks. `audioControl` is a
    `DoIO` of the immediate `ADCMD_PERVOL`. Neither changes.
- **The serial, parallel and printer device waits.**
- **`delayTicks`** (`:195-199`).
  - It waits in `Delay` slices of at most 10 ticks, the last slice being the remainder.
  - After each slice it calls `cl_check_break()`, then `cl_irq_check_fault()`.
  - `delayTicks(0)` returns at once, with no `Delay`. A zero-length slice is never issued, because
    `dos.doc` says `Delay(0)` is unreliable on 1.2 and 1.3.

These stay unbreakable, documented with the reason in known limitations §16:

- the requesters: `AutoRequest` (`:3504`), and `AslRequest` (`optional_ui.c:466`; asl.library has
  no abort call before V44);
- the alert (`DisplayAlert`, `:3545`);
- the clipboard;
- the sockets.

Docs to update:

- the exec docs;
- known limitations §16 (the covered waits);
- the interrupt-fault bullet in `std.amiga.interrupt.clo:29-30` and §16. It now reads
  "`delayTicks` (after its current slice of at most 10 ticks)", replacing "`delayTicks` (once the
  whole delay has passed)".

Proof: function-scoped source pins of the breakable `audioStop` variant, the plain drop variant,
and the slice loop with both checks and no `Delay(0)`. The `sdk-a500-fault-cleanup` break probes
stay green.

## WS5-015 — commodity broker (AR-31)

Call `ActivateCxObj(broker, TRUE)` after the broker is built. The port stays the caller's, and
the docs say the port's owner replies queued messages. Proof: a source pin; the A600 services line
is unchanged.

## WS5-019 (AR-8, AR-40)

| # | Fix | Proof |
|---|---|---|
| a | `cl_layer_begin_update` records whether `BeginUpdate` succeeded. `cl_layer_end_update` calls `EndUpdate(l, FALSE)` after a failed begin, `EndUpdate(l, TRUE)` after a successful one, and nothing when no update is open (AR-32). The scroller and `amiga_text_spec_test.rs:125-129` already call the end whatever the begin returned. The `std.amiga.layers.clo:87` doc line now says so ("call `layerEndUpdate` after `layerBeginUpdate`, whatever it returned"). The semantics reviewer confirms that `spec/appendix-stdlib.md:1357` stays true (task 5.1). The pin `amiga_crash_safety_impl_test.rs:233-245` is updated | source pin (the `sdk-a500-text` scroller, which takes the success path, stays green) |
| b | `openDisplay` uses `InitView`'s default position (AR-9). The Boing, image viewer and scroller goldens are recaptured (AR-20); task 4.2.5 lists the steps | `sdk-a500-boing`, `-assets`, `-text` |
| c | Read `dmaconr` before the first set. At free, after `LoadView(old_view)`, clear `DMAF_RASTER` only if this display turned it on, never the whole register (AR-22). Known limitations §16 is updated | the three gates; source pin |
| d | Order the `RectFill` coordinates in `layerFill` and in its parallel paths, `cl_fill` (`:2082-2089`) and `cl_window_fill` (`:2556-2565`). The possibly unclipped screen `fill`/`draw` is filed (AR-39) | source pins |
| e | Bound the remaining unbounded text lengths to 32767: `cl_text_width`, `cl_window_text_draw` (`:7707-7723`) and `cl_layer_text` (`:7907-7927`). The menu path is already bounded (`CL_WINDOW_TEXT_MAX`, `:2129`, `:2742-2743`, `:3245-3247`), which is recorded as evidence. The `WORD` wrap of `TextLength`'s result is filed (AR-39) | source pins |
| f | Pass the V44 `WBAPPICONA_PropagatePosition` only on V44+. ASL save mode uses `ASLFR_Flags1 = FRF_DOSAVEMODE` on every version, and `ASLFR_DoSaveMode` is dropped (AR-21 reopened). `std.amiga.asl.clo:1`, `:27` say "save mode 2.04+" | A600 addons line (a load requester); source pins. Save mode is not proven on a target: no gate uses it (`optional-intuition.clo:121`) |
| g | The AppWindow retains its window through the existing `cl_window_retain_ui`/`cl_window_release_ui` (`:2479-2528`) and releases it after `RemoveAppWindow`, so the window really closes only after the AppWindow is removed (AR-22). No hook into the 2.0 suffix is needed, and there is no double removal. `std.amiga.workbench.clo:13-14` is updated. The spec rows (`spec/appendix-stdlib.md:652`, `:664`) stay as they are: they remain true, only stricter than needed, and changing them would need a spec ruling | A1200 Workbench line; source pin |
| i | `"DH0:foo"` splits into the drawer `DH0:` and the file `foo`. `cl_asl_path` (`optional_ui.c:487-494`) joins as `AddPart` does (no `/` after `:` or `/`), and `std.amiga.asl.clo:41` says so. `a600-addons-smoke.sh:273` (today a substring `grep -aq 'asl.txt'`, which also passes for the wrong `CNEXT:/asl.txt`) becomes an exact comparison with `CNEXT:asl.txt`. Today's `asl-path.txt` is recorded in task 4.1.2 | `sdk-a600-addons` (exact path); source pin |
| j | For a received, valid `IsRexxMsg` command packet that the program does not own, the reply sets `rm_Result1 = 0` and `rm_Result2 = 0` (in `cl_rexx_reply` and in the drop/delete branch). This is never done in `cl_rexx_return`, or on the non-packet ("foreign", 20–24 bytes) path. The exit filter's `mn_Length >= sizeof(struct RexxMsg) && IsRexxMsg` test (`optional_services.c:271-282`) is the precedent. The module doc (`std.amiga.arexx.clo`) says a reply reports RC 0 | source pin of the placement |
| m | Set the requested baud after `OpenDevice`, before `SDCMD_SETPARAMS` | source pin |
| n | Closed with evidence: there is no `DTM_DRAW` since the redesign (`compiler/runtime/shim_hosted_amiga_optional.c:1342`) | — |
| o | Add `narrator.device` to the extended-request list after checking its request size against the NDK's `devices/narrator.h` | source pin |
| p | Closed with evidence: the GCC inline declares `d0` clobbered and ignores the return value, and the vbcc stub ABI is the same. Not a defect, so no edit (AR-8) | — |

The stdlib module headers of gadtools, asl, regions, commodities, workbench, icon and expansion
say "Kickstart 2.04+", since each opens V37 (phase 3 review RV-002). The `openDisplayAt` doc (`std.amiga.video.clo:289-293`) and the shim comment at
`:6002` stop describing the old offset as intended.

## #107 — audio (AR-7, AR-30)

1. Run the issue's probe first on an A1200 with Kickstart 3.1, as in #107. Record it with OpenAL's
   wave writer and measure the dominant frequency near 440 Hz.
2. `audioPlay` issues its `CMD_WRITE` through `BeginIO`, so `ADIOF_PERVOL` survives:
   - under GCC, an inline call of the device's `BEGINIO` vector (`cl_begin_io`, the
     `CL_DOS_CALL` pattern), keeping the shim's no-stub rule (`shim_hosted_amiga.c:63-76`);
   - under vbcc, the amiga.lib stub.

   `BeginIO` joins hello's no-link list in `runtime_size_spec_test.rs:247-265`. The comment at
   `:7047` is corrected: `ADIOF_PERVOL` is `1<<4` and `ADIOF_NOWAIT` is `1<<6`, and `SendIO` zeroes
   `io_Flags`.
3. If FS-UAE still plays no tone, issue `ADCMD_PERVOL` inside `audioPlay`.
4. If neither changes the recording, close #107 as an emulator limit, with the recordings.

Proof: the recorded probe (440 Hz without `audioControl`); `sdk-a500-paddle` unchanged;
`runtime_size_spec_test` green with the new pin.
