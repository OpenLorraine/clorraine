# Task T-09.4: Amiga runtime size, format, and fixes (#85, #86, #87, #142, #145, #95, #146)

> **Type**: Task (lightweight) · **CodeOps Artifact Schema**: 1
> **Progress**: 12/12 tasks (100%)
> **Reasoning**: high — runtime shim change on every Amiga program; measured on the bench lens
> **Release**: v1.5.0 milestone (Committed); B1 — runtime shim only, no `codegen/`, `ir/`, or `own/` change

## Objective

Cut the fixed cost every hosted-amiga program pays for the runtime, and the
per-digit cost of integer formatting on the 68000, without changing any
program's output.

**Smallest viable design:**

- **#85** — the fault line `error CODE: message` is written with `fputs`/`fputc`
  (main task and worker paths share one helper), so libnix's formatted-output
  engine is linked only by a program that formats a float.
- **#86** — the shim's dos.library calls become inline vector calls under GCC
  (the NDK inline-header pattern; vbcc keeps its prototypes), and
  `CreatePort`/`DeletePort` become shim-local functions with amiga.lib's
  semantics, so a program links no amiga.lib member it does not use.
- **#87** — `cl_format_u32` divides by 10 in 32 bits only above 0xFFFF and
  uses the 68000's 16-bit `divu` below.

## Tasks

- [x] 1.1 Spec suite `compiler/tests/runtime_size_spec_test.rs`: no formatted-output engine with only a fault line (float control still links it); exact fault line and exit 20; hello links no amiga.lib port or DOS stub; integer boundary values on both profiles, debug and release ✅ red on base: the engine, `CreatePort`, and `Lock` are linked (nm)
- [x] 1.2 #85 + #87 in `compiler/runtime/shim_hosted_amiga.c` ✅ fault tests green
- [x] 1.3 #86 inline DOS calls and shim-local ports (main shim and the optional services suffix) ✅ suite 4/4; vbcc builds the shim; hello `.text` 23,680 → 6,676 (hosted-amiga), 23,628 → 6,624 (hosted-amiga-13)
- [x] 1.4 #142 menu labels in the screen's DetailPen ✅ regenerated `sdk-a500-gui` menu crops show Hello/Quit/About; pointer crop unchanged
- [x] 1.5 #145 trackdisk raw commands through chip memory on every Kickstart ✅ `trackdisk_raw_commands_go_through_chip_memory_on_every_kickstart` (amiga_exec_impl_test); the 2.0+ raw path is source-tested only (known limitations)
- [x] 1.6 #95 interrupt-handler faults reported by the main task ✅ `a_fault_inside_an_interrupt_handler_is_reported_by_the_main_task`; FS-UAE case `irq-handler-fault` passed on A500/KS1.3
- [x] 1.7 #146 clipboard text helpers ✅ spec appendix §14.18 rows added under the owner's ruling of 2026-12-08 (this session: `clipboardWriteText(borrow, text: str): bool`, `clipboardReadText(borrow, buf: u8[]): i32`, bytes unchanged); `clip-text` passed on A600/KS2.05 and A1200/KS3.1
- [x] 1.8 #153 datatypes draw and colorwheel explanation ✅ `drawDTObject` lays out for the window's screen and blits the remapped bitmap (the 3.1 class's DTM_DRAW draws nothing); `sdk-a1200-addons` checks the drawn picture and its golden; test-only colorwheel probe on `sdk-a1200-ks30-addons`: `wheel: ok hue 40 sat c0 hsb 40 c0 small 0` (32-bit fractions; 42 reads back 0)
- [x] 2.1 Bench: `make bench-base COMMIT=<develop>` + `make bench` + `make bench-compare` with `REQUIRE` on `strings` instructions and the scored `.text` ✅ `compare: passed`: `.text` −42.4% to −71.7% on all eight; `strings` −18.5% net instructions
- [x] 2.2 Amiga platform: corpus-amiga, run-fault-amiga, and the FS-UAE legs that use ports and DOS (`make gate` selects `verify`) ✅ combined `make gate BASE=ddca0a5d` (asan, verify, site-check) passed on `3ee533c1`, incl. `irq-handler-fault` (A500/KS1.3), `clip-text` (A1200), the regenerated menu crops
- [x] 2.3 Review: correctness reviewer + amiga-platform-reviewer ✅ platform review: SR-001..004 minors fixed; correctness review: RV-RT-01 (spec ruling recorded above), RV-RT-02..05 fixed; the #153 and #100/#99 additions get their own review
- [x] 2.4 Known limitations re-evaluated; CHANGELOG; close #85, #86, #87 ✅ closed 2026-12-08 with #95, #142, #145, #146, #153 (each comment names its commits); final re-reviews clean; `make verify` passed on d841b553

**Verify**: `make gate BASE=<task baseline tree>` (selects `verify` for runtime paths); `make bench-compare REQUIRE=…`

## Owner rulings (2026-12-08)

- **§14.18 clipboard text** — the two rows `clipboardWriteText` / `clipboardReadText` (task 1.7), and the narrowed sentence "for a clip whose declared size matches its data it never reads past the clip's end"; the foreign-clip case is in the known limitations' clipboard hold-off entry.
- **§14.8 datatypes** — `drawDTObject` lays the object out for the window's screen (`PDTA_Screen`, `PDTA_Remap`, `DTM_PROCLAYOUT`) and blits with `BltBitMapRastPort`; false for a null object or window or no bitmap; a drawn object keeps its window open until disposed, so its pens are released before the screen closes; Rules cell `layout + blit`. Amended the same day after the re-review, with the owner's own approval of the replacement sentence (asked and answered in this session): the window kept open is the one last drawn into (drawing into another window releases it), and a custom screen that closes first releases the object, after which `drawDTObject` returns false.

## Final review (60d8eaad..d84c2883, #153 part)

- Platform SR-002 / correctness RV-003 (major): a remapped picture could outlive its screen. Fixed: the picture retains its window (`cl_window_retain_ui`), and a closing custom screen releases its pictures first through a screen-close hook; new A1200 probe `dt-order` (`dtorder: ok first true again false`; on base the second draw is true).
- Platform SR-003 (major): §14.8 still said `DTM_DRAW`. Fixed under the ruling above.
- Correctness RV-002 (critical): the §14.18 narrowing had no recorded ruling. Ruling recorded above.

