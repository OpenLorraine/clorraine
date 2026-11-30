# Graphics: Amiga shim protocol fixes

> **Document**: 03-02-graphics.md
> **Parent**: [Index](00-index.md)

## Overview

Three fixes in the graphics paths: the blitter wait after layer drawing (FR-5), the capture
palette (FR-6), and the sprite channel when its screen goes (FR-7).

## Blitter wait

**Decision per AR-13:** `WaitBlit()` is the last graphics call in `cl_layer_fill`,
`cl_layer_clear`, and `cl_layer_text` (`shim_hosted_amiga.c:7177-7219`), after the drawing call
(for `cl_layer_text`, before the font is restored, which does not blit). `cl_screen_save_native`
calls `WaitBlit()` once after its argument checks and before it reads any plane. The existing
waits (`:4802`, `:4977`, `:5009`, `:6950`) are the pattern; graphics is open on every path that
reaches these helpers (they draw through it). No CPU reader gains a wait.

The workaround in `examples/robustness/crash-safety/region-free.clo:9-10, 26-29` (a scratch
`bitmapFill` before each checksum) stays: it is a probe of other behaviour and is harmless; its
comment changes to say the layer calls now wait, and the fill keeps the probe identical to its
recorded runs.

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
- `GetRGB32` is a V39 call in the shared shim; it runs only behind the version check, which AR-23's
  test asserts. The CSCR format (header, 8-bit triples, planes) does not change, and neither does
  `cscr2png.py`'s decoding.
- `savePublicScreen` (`_20.c:534-553`) inherits the fix.

**Decision per AR-7:** goldens recorded through the wrong branch are regenerated only after the
gate asserts their palette independently ([03-06 §Palette](03-06-gates-and-docs.md#palette-checks)).

## Sprite channel when its screen goes

**Decision per AR-30 (refines AR-19):** one static helper blanks a channel on its viewport:

```c
/* Point the channel at its blank image and wait a frame, so DMA no longer reads the image. */
static void cl_sprite_blank_on(cl_sprite *sprite);   /* ChangeSprite(vp, &simple, blank); WaitTOF(); */
```

- `cl_sprite_screen_closing` (`:5753-5765`, runs before `CloseScreen`) calls it for each sprite on
  the closing screen, then clears `owns_sprites_flag` and `screen` as today.
- `cl_sprite_detach` (`:5742-5750`) calls it before `cl_sprite_release_mode` and clearing
  `screen`. The channel stays reserved; `spriteAttachScreen` to another screen works as before.
- `cl_sprite_destroy` (`:5621-5652`): after `FreeSprite` and `RethinkDisplay`, it calls `WaitTOF()`
  before `FreeMem` of the image and blank, whether or not a screen is attached. The existing
  blank-and-wait for an attached sprite stays.
- Sprite calls on a detached sprite keep today's behaviour (`cl_sprite_move_apply` and friends
  return when `screen` is NULL).
- The `spriteDetach` and `spriteAttachScreen` doc comments say the channel is blanked on detach
  and when the screen closes.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| Capture on a screen whose ColorMap is shorter than `1 << depth` | black past `Count`, as today | AR-6 |
| `GetRGB4` returns -1 (index past Count) | cannot happen: the loop stops at `count` | AR-6 |
| Graphics not open when a sprite is blanked | the sprite paths already require graphics (`cl_video_ensure_graphics`); the blank helper calls it and skips the wait when it fails | AR-30 |

## Testing Requirements
ST-7..ST-12 in [07](07-testing-strategy.md).
