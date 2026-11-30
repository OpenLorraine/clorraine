# Graphics: Amiga shim protocol fixes

> **Document**: 03-02-graphics.md
> **Parent**: [Index](00-index.md)

## Overview

Three fixes in the graphics paths: the blitter wait after layer drawing (FR-5), the capture
palette (FR-6), and the sprite channel when its screen goes (FR-7).

## Blitter wait

**Decision per AR-13:** `WaitBlit()` is the last graphics call in `cl_layer_fill`,
`cl_layer_clear`, and `cl_layer_text` (`shim_hosted_amiga.c:7177-7219`), after the drawing call
(for `cl_layer_text`, before the font is restored, which does not blit). The existing waits
(`:4802`, `:4977`, `:5009`, `:6951`) are the pattern. Graphics is open on every path to the
three layer helpers, because they draw through it.

The capture is different (PF-003). `cl_save_public_screen` (`_20.c:533-553`) opens only
Intuition, and `pubscreen-wb.clo` makes the capture a program's first library call.
`cl_screen_save_native` therefore does three things, in this order:
1. after its argument and geometry checks, it opens graphics with
   `cl_lib_open(&GfxBase, "graphics.library", 33)` and returns FALSE when that fails, before
   any file is opened;
2. it calls `WaitBlit()` once;
3. it reads the palette and the planes.

The order is pinned, function-scoped. No CPU reader gains a wait.

The wait covers blits that finished being queued before the call. The capture then writes the
planes with DOS I/O, during which other tasks (Workbench on a public screen) can still draw. The
`saveScreen` and `savePublicScreen` docs say the capture holds the drawing finished before the
call. The shim does not hold `LockLayerInfo` across DOS I/O, because a DOS requester on that
screen could then deadlock.

The other layer operations (`MoveLayer` `:7146`, `SizeLayer` `:7167`, `CreateUpfrontLayer`
`:7062`, `DeleteLayer` `:7109`) also return without a wait. They are outside #77's three helpers
and AR-1, so this plan records them as a known limitation, and issue #141 tracks them.

The workaround in `examples/robustness/crash-safety/region-free.clo:9-10, 26-29` (a scratch
`bitmapFill` before each checksum) stays: it is a probe of other behaviour and is harmless; its
comment changes to say the layer calls now wait, and the fill keeps the probe identical to its
recorded runs.

**Declaring `GetRGB32` (PF-002).** The NDK 1.3 headers that `hosted-amiga-13` builds against
first (`-mcrt=nix13`) declare `GetRGB4` but not `GetRGB32`, so the shared shim would not compile
on that profile. The shim declares the call itself, following the `LockPubScreen`/
`UnlockPubScreen` pattern (`shim_hosted_amiga.c:1930-1937`), with the exact NDK 3.x prototype,
including `CONST`; a mismatch makes vbcc warn about a redeclaration:

```c
#ifndef GetRGB32
extern VOID __stdargs GetRGB32(CONST struct ColorMap *cm, ULONG firstcolor, ULONG ncolors,
                               ULONG *table);
#endif
```

This builds and links on gcc nix13 and nix20 (debug and release) and on vbcc; the 1.3 link
resolves the `amiga.lib` stub. The doc comment of
`the_intuition_shim_has_no_20_plus_calls` (`amiga_intuition_impl_test.rs:619`) becomes "no
unguarded 2.0+ call".

## Capture palette

**Decision per AR-6:** the palette loop in `cl_screen_save_native` (`:3112-3136`) reads each
entry through graphics, not through `ColorTable`:

```c
if (GfxBase->LibNode.lib_Version >= 39) {
    ULONG rgb32[3];
    GetRGB32(colormap, index, 1, rgb32);        /* left-justified 32-bit components */
    rgb[0] = (UBYTE)(rgb32[0] >> 24); rgb[1] = (UBYTE)(rgb32[1] >> 24); rgb[2] = (UBYTE)(rgb32[2] >> 24);
} else {
    ULONG color = GetRGB4(colormap, index);     /* 0x0RGB; -1 for an index past Count */
    ...each nibble * 17, as the 1.3 branch does today
}
```

- `count = min(colormap->Count, 1 << depth)` and black past `count` stay as today.
- The byte-reading branch and its wrong comment are removed; the 1.3 output is unchanged because
  `GetRGB4` returns the same `0x0RGB` word the `Type == 0` branch reads.
- `GetRGB32` is a V39 call in the shared shim; it runs only behind the version check. AR-23's
  test asserts the guard and the check. The CSCR format (header, 8-bit triples, planes) does not
  change, and neither does `cscr2png.py`'s decoding.
- `savePublicScreen` (`_20.c:533-553`) inherits the fix. The capture opens graphics itself (see
  §Blitter wait), and the existing `pub: ok unknown false wb true` line and CSCR header check of
  `sdk-a1200-addons` guard that path (ST-25).

**Decision per AR-7:** goldens recorded through the wrong branch are regenerated only after the
gate asserts their palette independently ([03-06 §Palette](03-06-gates-and-docs.md#palette-checks)).

## Sprite channel when its screen goes

**Decision per AR-30 (refines AR-19):** one static helper points a channel at its blank image
on its viewport, without waiting; the caller waits once:

```c
/* Point the channel at its blank image (VSTART 0, so nothing is shown). The caller waits a
   frame before the screen link goes, so DMA no longer reads the visible image. */
static void cl_sprite_blank(cl_sprite *sprite);   /* ChangeSprite(vp, &simple, blank); */
```

- `cl_sprite_screen_closing` (`:5753-5765`, runs before `CloseScreen`) blanks every sprite on the
  closing screen first, then calls `WaitTOF()` once when it blanked any (so a screen with eight
  sprites waits one frame, not eight), then clears `owns_sprites_flag` and `screen` as today.
- `cl_sprite_detach` (`:5742-5750`) blanks, waits a frame, then calls `cl_sprite_release_mode`
  and clears `screen`. The channel stays reserved; `spriteAttachScreen` to another screen works as
  before.
- `cl_sprite_destroy` (`:5621-5652`): after `FreeSprite` and `RethinkDisplay`, it calls `WaitTOF()`
  before `FreeMem` of the image and blank, whether or not a screen is attached. The existing
  blank-and-wait for an attached sprite stays.
- The mechanism: the hardware sprite pointers come from the copper list, and the finding behind
  this fix (#92, item 019h) says DMA reads the freed image "until the next `MrgCop`". The
  `RethinkDisplay` after `FreeSprite` runs `MrgCop`, and the frame wait lets the rebuilt list take
  effect before the image is freed. That this leaves no pointer to the freed blank is not directly
  observable (residual limit 6); the evidence is the walker plus function-scoped pins of the
  order `FreeSprite` → `RethinkDisplay` → `WaitTOF` → `FreeMem`.
- Sprite calls on a detached sprite keep today's behaviour (`cl_sprite_move_apply` and friends
  return when `screen` is NULL).
- The `spriteDetach` and `spriteAttachScreen` doc comments say the channel is blanked on detach
  and when the screen closes.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| Capture on a screen whose ColorMap is shorter than `1 << depth` | black past `Count`, as today | AR-6 |
| `GetRGB4` returns -1 (index past Count) | cannot happen: the loop stops at `count` | AR-6 |
| Graphics not open when a sprite is blanked | the sprite paths already require graphics (`cl_video_ensure_graphics`); the callers call it and skip the wait when it fails | AR-30 |
| Graphics cannot be opened when a capture starts | `saveScreen`/`savePublicScreen` return false; no file is created | PF-003 |

## Testing Requirements
ST-7..ST-12 and ST-25 in [07](07-testing-strategy.md).
