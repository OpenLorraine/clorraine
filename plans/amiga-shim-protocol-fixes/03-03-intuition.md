# Intuition: Amiga shim protocol fixes

> **Document**: 03-03-intuition.md
> **Parent**: [Index](00-index.md)

## Overview

Three fixes in the Intuition wrappers: classic menu layout (FR-8), the arrow pointer image
(FR-9), and the GadTools gadget count (FR-10).

## Menu layout

**Decision per AR-14:** geometry comes from the window's screen font, read through the screen's
`RastPort` (`screen->RastPort`, whose font Intuition uses for the bar and for items whose
`ITextFont` is NULL). Only V33 calls are used (`TextLength`, `RastPort.TxHeight`,
`RastPort.TxWidth`).

| Quantity | Rule |
| -------- | ---- |
| `pad` | `TxWidth` of the screen font (8 for topaz 8) |
| Header `Width` | `TextLength(title) + 2 * pad` |
| Header `LeftEdge` | 0 for the first menu; otherwise the previous header's `LeftEdge + Width` |
| Header `Height` | `TxHeight + 2` |
| Item `TopEdge` | `index * (TxHeight + 2)`, index counted within the menu |
| Item `Height` | `TxHeight + 2` |
| Command-key column `cw` | 0 when no item in the menu has a key; else the Amiga-key image width, `COMMWIDTH` (27) on a `HIRES` screen and `LOWCOMMWIDTH` (16) otherwise, plus the widest `TextLength` of the menu's command characters (8 for topaz 8) |
| Item `Width` (every item of the menu) | `max(TextLength(label)) + 2 * pad + cw`, recomputed for the whole menu on each add, while the strip is detached |
| Item text | `IntuiText.LeftEdge = pad`, `TopEdge = 1` |

- `cl_window_add_menu` (`shim_hosted_amiga.c:2710-2759`) walks the existing nodes first, computes
  `index` and the new `LeftEdge`, and returns -1 (allocating nothing) when
  `LeftEdge + Width > screen->Width`. `CL_MENU_WIDTH` and `CL_MENU_HEIGHT` are removed.
- `cl_window_add_menu_item_internal` (`:2763-2866`) sets `TopEdge`, `Height`, and the item text
  offsets, then, still inside the existing `cl_window_menu_detach`/`_set` bracket, sets `Width` on
  every item of that menu. The rollback path re-runs the same width pass after unlinking the node.
- **Decision per AR-32:** before linking, the item is refused (FALSE, menu unchanged) when the
  drawn menu box would pass the screen. Intuition draws the box around the item select boxes
  with `screen->MenuHBorder` and `screen->MenuVBorder` on each side, under the header at its
  on-screen position `screen->BarHBorder + LeftEdge` (all `struct Screen` fields from V33). The
  refusals are therefore:
  - right edge: `BarHBorder + LeftEdge + new menu width + 2 * MenuHBorder > screen->Width`;
  - bottom edge: `TopEdge + Height + 2 * MenuVBorder > screen->Height - (screen->BarHeight + 1)`.

  The `addMenuItem` and `addMenuItemKey` docs say so. `addMenu`'s bar rule above is unchanged:
  it measures the header select box from the bar's origin, as Intuition's `LeftEdge` is, so
  ST-15's count does not depend on `BarHBorder`. A header that ends within `BarHBorder` of the
  edge may be drawn slightly clipped in the title bar, which is cosmetic; the item boxes are
  what must fit, and the refusals above cover them. The `addMenu` doc states the rule in these
  terms.
- A header that never gets an item is not linked into the strip (`cl_window_menu_link` skips
  it), but it keeps its place in the bar: later headers' `LeftEdge` counts it. The `addMenu` doc
  says so.
- The rule check of the menu crops (03-06) measures positions relative to the bar's first
  header, so a non-zero `BarHBorder` does not move the expected values.
- The `addMenu` doc comment says headers are laid out side by side from the screen font and that
  it returns -1 when the bar would pass the screen width; its sentence that command keys are not
  part of the surface is corrected (they are, through `addMenuItemKey`).

## Arrow pointer

**Decision per AR-16:** `CL_WINDOW_POINTER_BYTES` becomes 72. The 32-word template
(`:2998`) keeps the 16 rows; the buffer holds two zero control words, the rows, and two zero
terminator words:

```c
handle->pointer = (UWORD *)AllocMem(CL_WINDOW_POINTER_BYTES, MEMF_CHIP | MEMF_CLEAR);
memcpy(handle->pointer + 2, cl_window_pointer_template, sizeof cl_window_pointer_template);
SetPointer(handle->window, handle->pointer, 16, 16, 0, 0);
```

- The copy size is `sizeof` the template (64), never the macro, so nothing reads past the template.
- The free at `:2035-2037` uses the same macro, so it frees 72.
- `cl_window_destroy` (`:2013-2042`) calls `WaitTOF()` before that `FreeMem` whenever an image
  was allocated, so sprite DMA has moved to the image `ClearPointer` installed before the chip
  memory is released (PF-031). Graphics is open on every window path (a custom screen opens it at
  `:1643`, a Workbench window at `:1950`). The existing order pin
  (`amiga_intuition_impl_test.rs:612-616`) still holds; a function-scoped pin adds
  `ClearPointer` → `WaitTOF` → `FreeMem(handle->pointer`.
- The comment at `:2995-2998` describes the full sprite layout; the code and docs call it the
  arrow pointer.

## GadTools

**Decision per AR-8:**
- `cl_gt_build` (`optional_ui.c:228-256`): the chain is the context gadget plus `count` gadgets,
  so `AddGList`, `RefreshGList` get `count + 1`; the `AddGList(...) == 0` failure test is removed
  (the call returns a position and cannot fail).
- A `CreateGadgetA` failure part-way frees the partial chain (`FreeGadgets(list->glist)`), sets
  `glist` to NULL and every `item->gadget` to NULL, and returns FALSE with `built` still 0, so a
  later `buildGadgets` starts clean.
- `cl_gt_free` (`:259-292`) passes `count + 1` to `RemoveGList`.
- `cl_boopsi_attach` (`:579-582`) drops its `== 0` failure test the same way.
- The `buildGadgets` doc keeps its contract ("false on a null/empty/already-built list or a
  creation failure") and adds that a failed build may be retried.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| Menu bar would pass the screen width | `addMenu` returns -1, nothing allocated | AR-14 |
| An item box would extend past the screen (right or bottom) | `addMenuItem`/`addMenuItemKey` return false; the menu is unchanged | AR-32 |
| `CreateGadgetA` fails part-way | partial chain freed, list left unbuilt and retryable | AR-8 |
| Pointer allocation fails | unchanged: `setPointer` does nothing | AR-16 |
| Window closes while the pointer image is installed | `ClearPointer`, then a frame wait before the image is freed | PF-031 |

## Testing Requirements
ST-13..ST-17 in [07](07-testing-strategy.md).
