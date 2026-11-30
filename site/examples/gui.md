---
title: Intuition GUI
description: "Clorraine Studio: a native Intuition window built from standard GadTools controls on an A1200 / Kickstart 3.1 Workbench screen."
---

# Intuition GUI

**Clorraine Studio** is the native Intuition showcase: a normal Workbench
window with text gadgets, a string field, and Build and Quit buttons. The window opens
on the default public screen. Intuition draws the frame, title bar, close
gadget, palette, and font; the program defines no colours and no custom gadget
images.

<DocFigure
  src="/screenshots/gui31-showcase.png"
  alt="Clorraine Studio on a real Kickstart 3.1 Workbench screen: the Workbench backdrop with the CNEXT icon, and the Clorraine Studio window with text gadgets, a string field, and Build and Quit buttons."
  caption="Real A1200 / Kickstart 3.1 Workbench 3.1 screen, saved with the runtime's native screen capture. The grey/blue palette, icon, and window frame belong to Workbench; the application sets no colours."
/>

## What it exercises

| Capability | Use in the demo |
|---|---|
| Screen | The default public screen (Workbench) through `openWorkbenchWindow` |
| Window | Native Kickstart 3.1 frame, drag bar, depth gadget, and close gadget |
| Gadgets | GadTools text labels, a string field, and Build and Quit buttons |
| Menu | The source also attaches a Project menu with Build and Quit items |
| Colours | None set by the application; Intuition's `DrawInfo` owns them |
| Event loop | `gadgetWaitEvent` until the close gadget or a Quit action |
| Profile | `hosted-amiga`; GadTools is a Kickstart 2.0 library |

The important difference from the other showcases is what the program does
**not** do. It does not open a custom screen, does not call `setColor`, and does
not contain a gadget image. The window is a guest on the Workbench screen, so
it inherits the user's palette, font, and window decorations.

## A source excerpt

```clorraine
let window: Window? =
    openWorkbenchWindow(80, 40, 420, 190, toCString(title));
if (window == null) {
    println("gui-showcase: no Workbench screen");
    return 1;
}

let list: GadgetList = newGadgetList(window, toCString(fontName), 8);
addText(list, 1, toCString(heading), 16, 14, 300, 12);
addString(list, 4, toCString(initial), 64, 16, 70, 380, 18);
addButton(list, 5, toCString(buildLabel), 16, 108, 90, 20);
buildGadgets(list);
```

`openWorkbenchWindow` locks the default public screen and opens a plain
`NewWindow` on it. `std.amiga.gadtools` creates the controls with the screen's
`VisualInfo`, so the labels and gadgets use the Workbench font and palette.
The source is
[`examples/amiga/gui-showcase.clo`](https://github.com/OpenLorraine/clorraine/blob/main/examples/amiga/gui-showcase.clo).

## Run it

Download [`gui-showcase.clo`](https://github.com/OpenLorraine/clorraine/blob/main/examples/amiga/gui-showcase.clo)
and build it:

```sh
clorraine build -p hosted-amiga gui-showcase.clo
```

The Amiga binary is written to
`build/clorraine/gui-showcase/hosted-amiga/gui-showcase`. Start it from a booted
Workbench 3.x system. The program needs a
running public Workbench screen. `clorraine run --emulator` boots straight into
the program without Workbench, so the program prints
`gui-showcase: no Workbench screen` and exits there; boot an A1200 with your own
Workbench 3.1 setup instead.

## What to inspect

- The title bar, borders, depth gadget, and close gadget are Intuition's, not a
  toolkit drawn by the application.
- The string field accepts typed text, and the Build and Quit buttons show the
  normal pressed state.
- The palette is whatever the Workbench screen uses. The grey/blue colours in
  the capture are the Workbench 3.1 default, not an application theme.
- The event loop is a normal `while` loop over `gadgetWaitEvent`; closing the
  window ends it.
- The source also builds a Project menu with Build and Quit items, so a real
  Workbench boot can exercise menu events.

The acceptance GUI (`examples/amiga/gui.clo`) is a separate, gated program. It
keeps the 640×256 / 8-colour A500 / Kickstart 1.3 baseline and exercises
requesters and command-key menus. This page shows the visual showcase.

## Learn more

- [SDK coverage](/amiga/sdk-coverage)
- [Amiga profiles](/amiga/profiles)
- [Emulator workflow](/amiga/emulator)
- [`std.amiga.gadtools`](https://github.com/OpenLorraine/clorraine/blob/main/stdlib/std.amiga.gadtools.clo)
