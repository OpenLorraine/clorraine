# Current State: Amiga shim protocol fixes

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

All locations are at HEAD `c9136c3a`. Every finding was re-checked against this tree; none is
fixed. "Shim" is `compiler/runtime/shim_hosted_amiga.c` unless a file is named.

## Existing Implementation

### Relevant Files

| File | Purpose | Changes Needed |
| ---- | ------- | -------------- |
| `compiler/runtime/shim_hosted_amiga.c` (7335 lines) | core hosted-amiga shim, shared by `hosted-amiga` and `hosted-amiga-13` (`compiler/src/profile.rs:172`) | servers, layers, capture, sprites, menus, pointer, DOS, devices |
| `compiler/runtime/shim_hosted_amiga_20.c` | 2.0+ suffix | `card.resource` |
| `compiler/runtime/shim_hosted_amiga_optional.c` | optional suffix | semaphores |
| `compiler/runtime/shim_hosted_amiga_optional_ui.c` | GadTools, BOOPSI, ASL | gadget counts |
| `compiler/runtime/shim_hosted_amiga_optional_services.c` | clipboard, NV, commodities, ARexx | clipboard write/clear, NV pad, `MEMF_PUBLIC` |
| `stdlib/std.amiga.{interrupt,nonvolatile,semaphore,sprite,layers,intuition,gadtools,dos,exec,clipboard,workbench}.clo` | wrappers and doc comments | doc comments only; `std.amiga.expansion.clo` only if ST-4's observed status is non-zero |
| `spec/appendix-stdlib.md:992` | §14.18 table row for `clipboardClear` ("zero-length clip") | the Rules cell, by owner ruling (AR-5 amendment) |
| `docker/scripts/*-smoke.sh`, `fault-cleanup-walker.c`, `cscr2png.py`, `Makefile` | FS-UAE gates | probes, checks, goldens |
| `compiler/tests/amiga_*_impl_test.rs` | pins of shim text | pins that encode the defects change: `amiga_workbench_impl_test.rs:519-532` (`RemResource`), `:669`, `:689` (the `svc: … status 0 key 1` gate lines); `amiga_exec_impl_test.rs:427` (`device->buffer = AllocMem(length, MEMF_PUBLIC | MEMF_CLEAR);`), `:431` (`device->request.io_Data = data;`); `amiga_intuition_impl_test.rs:455-503`, `:583-615`, and the doc comment at `:619`; the sprite order pins in `amiga_fault_cleanup_impl_test.rs:827-840` and the public-screen order pin in `amiga_crash_safety_impl_test.rs:72-88` still hold |

### Code Analysis

**#72 interrupt servers.** `cl_vblank_code` and `cl_ports_code` (`:926-938`) are `static void`
functions that call the user handler; at `-O2` gcc emits a tail call, so the server returns with
the handler's flags. `cl_add_handler`/`cl_add_port_handler` (`:958-996`) register them at
priority 0 with `is_Data = NULL`. No other interrupt code exists in the runtime. No gate checks
the chain: `exec-demo.clo:236-244` (`sdk-a500-exec`), `spec/tests/corpus/interrupt-counter`
(`corpus-fs-uae`), and three fault-cleanup probes install handlers and only count ticks.

**#71 `card.resource`.** `cl_card_present` and `cl_card_status` (`_20.c:429-456`) call
`RemResource(card)` after `OpenResource`. `amiga_workbench_impl_test.rs:519-532` pins
`"RemResource(card);"`. `services.clo:50-56` calls `cardPresent` then `cardStatus`; the second
`OpenResource` fails, so `status 0` in both gates' line `svc: ok icon 3 exp 2 man 2011 prod 82
card 1 status 0 key 1` (`a600-services-smoke.sh:25`, `a1200-workbench-smoke.sh:28`) is a
symptom.

**019k NV.** `cl_nv_store` (`optional_services.c:1236-1237`) passes the caller's pointer with
`units = (length + 9) / 10`; `StoreNV` reads `units * 10` bytes. Gate line `nv: ok n 23 size 30`.

**019l semaphores.** `optional.c:43-65` allocates with `MEMF_ANY` and frees without an owner check
(spec §14.4 makes release-before-free the caller's rule). `MEMF_ANY` also at
`optional_services.c:34`, `:83`, `:467`, `:472`.

**#77 blitter.** `cl_layer_fill` (`:7177-7186`), `cl_layer_clear` (`:7189-7197`), `cl_layer_text`
(`:7200-7219`) return without `WaitBlit`. The shim already waits in `cl_video_bitmap_fill`
(`:4802`), `_blit` (`:4977`), `_blit_masked` (`:5009`), `cl_text_draw_clipped` (`:6951`). CPU
readers of `cl_video_bitmap` (`:4740-5042`) do not wait. `region-free.clo:9-10` works around the
defect with a scratch `bitmapFill`. `cl_screen_save_native` reads screen planes with the CPU and
does not wait. The other layer operations also return without a wait: `MoveLayer` (`:7146`),
`SizeLayer` (`:7167`), `CreateUpfrontLayer` (`:7062`), `DeleteLayer` (`:7109`); they are outside
#77 and AR-1, and are filed as issue #141.

**#69 capture colours.** `cl_screen_save_native` (`:3034-3149`) reads `ColorTable` as words when
`Type == 0` and as byte triples otherwise (`:3122-3126`, with a wrong comment). Goldens recorded
through the wrong branch: `docs/amiga-sdk/a1200-workbench.png` and `a1200-workbench-icon.png`
(`a1200-workbench-smoke.sh`, AE 0), `a1200-ks30-boopsi.png` (`a1200-ks30-addons-smoke.sh`, AE 0).
The A600 capture is only checked for at least two colours (`a600-addons-smoke.sh:267-272`). The
A500 golden `a500-gui.png` takes the correct branch. `cl_save_public_screen` (`_20.c:533-553`)
opens only Intuition before it calls `cl_screen_save_native`, and `GfxBase` starts NULL
(`:1620`); `examples/robustness/crash-safety/pubscreen-wb.clo` makes that capture the program's
first library call, so today's capture makes no graphics call and any added graphics call must
open the library first. The NDK 1.3 headers that `hosted-amiga-13` builds against declare
`GetRGB4` but not `GetRGB32`.

**019h sprites.** `cl_sprite_screen_closing` (`:5753-5765`, called from `cl_release_screen`
`:1633` before `CloseScreen`) only clears `owns_sprites_flag` and `sprite->screen`.
`cl_sprite_destroy` (`:5621-5652`) then skips the blanking `ChangeSprite` (it needs a screen),
calls `FreeSprite`, and frees the chip image and blank with no frame wait.

**#78 menus.** `cl_window_add_menu` (`:2710-2759`) sets `LeftEdge = index * CL_MENU_WIDTH` while
`index` is still 0 (`:2742`), then computes it. Items (`:2763-2866`) get `Width = 48`,
`Height = 11` (`:1748-1749`) and no `TopEdge`. `amiga_intuition_impl_test.rs:455-503` pins the
chain, not the geometry. `sdk-a500-gui` selects menus with Amiga-key shortcuts and captures
bitplanes before any menu opens.

**#79 pointer.** `CL_WINDOW_POINTER_BYTES 64` (`:1747`); a 32-word template (`:2998`) copied to a
64-byte chip buffer and passed to `SetPointer(…, 16, 16, 0, 0)` (`:3022-3030`). Sprite DMA needs
two control words before and two zero words after the rows. The shim's own sprite code follows
that layout (`cl_sprite_image_bytes` `:5560-5564`, `cl_sprite_pack` `:5566-5592`). Impl pins at
`amiga_intuition_impl_test.rs:583-615`.

**#70 GadTools.** `cl_gt_build` (`optional_ui.c:237-255`) passes `count` to `AddGList` and
`RefreshGList`; `cl_gt_free` (`:269`) passes it to `RemoveGList`. The chain holds the context
gadget plus `count` gadgets. `AddGList(...) == 0` is treated as failure (`:250`, and
`cl_boopsi_attach` `:579-582`). A partial `CreateGadgetA` failure leaves `glist` set and
`built` 0. `optional-intuition.clo` prints the constant `gt: ok gad 4`.

**003 current directory.** `cl_dos_set_current_dir` (`:756-773`) does `CurrentDir(lock)` and
`UnLock`s the returned old lock: on the first call that is the launcher's lock. Nothing restores
it at exit. Only caller: `imageviewer.clo:65`, `:79` (`sdk-a500-assets`).

**011 FIB.** `struct FileInfoBlock fib;` locals in `cl_dos_volumeinfo_new` (`:621`),
`cl_dos_current_dir_name` (`:779`), `cl_dos_parent_dir_name` (`:805`). `cl_dos_pathinfo_new`
(`:535-567`) uses an `AllocMem`'d block.

**014 device buffers.** `cl_device_set_buffer` (`:4264`) allocates `MEMF_PUBLIC | MEMF_CLEAR`;
`cl_device_do_io` (`:4310-4333`) passes the caller's slice as `io_Data`, then `SendIO` and the
break-aware wait (`cl_wait_io_or_break`, `:322-340`). The device's exit release
(`cl_release_device` → `cl_device_close`, `:4142-4171`) frees only `device->buffer`. `exec-demo.clo:256-284` reads 512 bytes from
trackdisk and checks only the error code and length.

**#67 clipboard.** `cl_clipboard_write` (`optional_services.c:793-826`) sends the caller's bytes
with `io_ClipID = 0`, `CMD_WRITE`, `CMD_UPDATE`, and returns TRUE. `cl_clipboard_clear`
(`:869-872`) is a zero-length write. Gate lines: `clip: ok n 4` (`optional-services.clo:160-174`,
constant, `sdk-a600-addons`), `clipraw: ok w2 true` (`clip-raw.clo`, `sdk-a1200-addons`), the
clip-iff line on both machines. The build-only spec program at
`amiga_optional_spec_test.rs:690-697` writes raw `"clip"`.

## Gaps Identified

Each gap's required behaviour is FR-1..FR-15 in [01](01-requirements.md); the gate gap common to
all of them: **the current gates cannot go red.** They print constants (`gt: ok gad 4`,
`menu 2`, `clip: ok n 4`), compare against goldens recorded with the defect (#69), or cannot see
the object (menus, pointer, the interrupt chain). FR-16 and [03-06](03-06-gates-and-docs.md)
close that gap.

## Dependencies

### Internal Dependencies
- The exit registry (`cl_res_track`, the exit hook) from the fault-exit-cleanup plan, for 003 and
  014's break path.
- The fault-cleanup walker and its A500 gate; the A1200 add-ons gate and its probe list
  (`CRASH_SAFETY_A1200`); the A500 GUI gate's private Xvfb.

### External Dependencies
- The licensed Kickstart and Workbench media under `~/amiga`; FS-UAE in the SDK image.

## Risks and Concerns

| Risk | Likelihood | Impact | Mitigation |
| ---- | ---------- | ------ | ---------- |
| A regenerated golden freezes a wrong fix | Med | High | independent palette and pixel checks first (AR-7, AR-15) |
| The FS-UAE A500's memory map changes, so 014 cannot go red | Low | Med | the default A500 already has 512 KB slow RAM (`fault-cleanup-walker.c:19-21`); `--slow-memory=512` pins it in the gate (AR-18) |
| The interrupt stub misbehaves with 68020+ caches | Low | High | A1200/KS3.1 leg of the chain fixture (AR-12) |
| Host-window crops are flaky | Med | Med | private Xvfb, fixed window geometry, the pointer driven by Intuition's keyboard controls with no host warps, each crop retaken until two in a row match, and two identical runs before any golden (AR-15) |
| Gate run time grows | High | Low | probes folded into existing boots (AR-24) |
