# Gates and docs: Amiga shim protocol fixes

> **Document**: 03-06-gates-and-docs.md
> **Parent**: [Index](00-index.md)

## Overview

Every fix gets evidence on an existing `make verify` gate. The evidence fails before the fix,
unless [07](07-testing-strategy.md) records why it cannot (FR-16). No new gate target is added;
probes join existing boots (AR-24). This document owns:
- the probe programs and the test-only fixture;
- the gate-script changes;
- the golden procedure;
- the per-phase docs updates.

## Probes

**Decision per AR-28:** new probe programs live in `examples/robustness/protocol/`; each prints one
`<tag>: ok …` line. The values each line must show are in [07](07-testing-strategy.md).

| Probe | Profile | Gate | Purpose |
| ----- | ------- | ---- | ------- |
| `irq-probe.clo` | `hosted-amiga-13` and `hosted-amiga` | `sdk-a500-fault-cleanup`, `sdk-a1200-addons`; always run by `irq-chain` (below) | VBlank handler `ticks = ticks + 1` and PORTS handler `ports = ports + 1` installed for 100 frames (`delayTicks(100)`), then removed; prints `irq: ok ticks <T> ports <N>` (AR-12, AR-31) |
| `card-twice.clo` | `hosted-amiga` | `sdk-a1200-addons` | `cardPresent` twice (AR-9) |
| `nv-pad.clo` | `hosted-amiga` | `sdk-a600-ks31-addons` | stores 23 bytes of a 30-byte array whose bytes 23..29 are `0xAA`, reads the item back, counts non-zero bytes at 23..29, deletes the item (AR-20) |
| `blit-race.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup` | 320×256×1 bitmap, layer over it, `layerFill` of the whole layer, then at once `bitmapPlaneBit(bm, 0, 319, 255)` (the last pixel the fill writes) and `bitmapChecksum`, `delayTicks(2)`, checksum again; prints `blitrace: ok last <bool> same <bool>` (AR-13) |
| `sprite-close.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup` (`chip` case) | sprite attached to a screen, the screen dropped first, then the sprite (AR-30) |
| `menu-limits.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup` | 320×200 screen and window; `addMenu` with titles `M00`, `M01`, … until -1 (at most 12 tries); one 60-character item on the first menu (AR-14, AR-32) |
| `cd-twice.clo`, `cd-fault.clo`, `cd-break.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup` (`ok`, `fail`, `break` cases) | `setCurrentDir("SYS:Devs")` then `setCurrentDir("SYS:L")`, then, in turn: print `cdtwice: ok a <bool> b <bool>` and return; an integer division by zero; or `println("waiting")` and a 60-second `timerWait` ended by Ctrl-C, as `break-timer.clo` does (AR-17) |
| `chip-io.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup`, the last case | trackdisk unit 1 (the formatted capture disk in DF1): `deviceDoIO` `CMD_READ` of block 0 into a heap buffer, then the async path through `deviceSetBuffer`; checks the first three bytes are `DOS` (AR-18) |
| `clip-reject.clo` | `hosted-amiga` | `sdk-a1200-addons` (after `clip-iff`), `sdk-a600-addons` (after `clip-iff`) | raw `abcd` write; IFF `FORM`(16) `FTXT` `CHRS`(4) `wxyz` write; read into 32 bytes; `clipboardClear`; read into 32 bytes (AR-4, AR-5) |

Other programs change only as 03-03, 03-05, and this document say:
- `examples/amiga/services.clo`, `optional-services.clo`, `optional-intuition.clo`, `gui.clo`;
- `crash-safety/clip-raw.clo`: a refused first write no longer ends it, and its second write is
  the FTXT clip (03-05, PF-001);
- `crash-safety/region-free.clo`: its comment only.

## Interrupt-chain fixture

**Decision per AR-12, AR-31, made exact and synchronous at preflight (PF-004):**
`docker/scripts/irq-chain.c` is test-only, like `workbench-start.c` and the walker.

- **Servers.** It installs a VERTB and a PORTS server at priority −10, each through the same
  three-word stub pattern as the shim, so the fixture itself returns Z set. A Clorraine server
  sits at priority 0, so every pass that reaches −10 has already passed it.
- **Counting inside the server.** Each server checks, inside the server, whether
  `clorraine.vblank` (or `clorraine.ports`) is on its own list, and counts only those calls:
  - `V`: VERTB calls while the Clorraine VBlank node is present;
  - `P`: PORTS calls while the Clorraine PORTS node is present.

  Exec changes these lists under `Disable`, so one walk of a chain sees a consistent list. The
  Clorraine handler is set before `AddIntServer` and cleared after `RemIntServer`
  (`shim_hosted_amiga.c:966-973`, `:1006-1016`). So with the fix, `V` equals the probe's tick
  count `T` exactly, and `P` equals its port count `N` exactly.
- **Nodes in between.** While the Clorraine node is present, each server also notes the nodes
  that sit between that node and its own on the list, by position rather than by priority
  (equal priorities are ordered by insertion): their count, and the name and priority of up to
  four.
- **Running the probe.** The fixture runs the probe itself and synchronously:
  `irq-chain ><its output> "<probe command with its own output redirect>"` calls
  `Execute(command, 0, 0)`.
  On 1.3 that needs `C:Run`, which the Workbench 1.3.5 HDF and the 3.1 install both have. After
  `Execute` returns, the fixture removes its servers and then prints:
  - `irqchain: ok vblank <V> ports <P> between <BV> <BP>`;
  - one `irqchain: between <vertb|ports> <name> <pri>` line per noted node.

  It prints `irqchain: err execute` and returns 20 when `Execute` fails, and
  `irqchain: err absent` when the Clorraine VBlank node was never seen.
- **Build.** For the A500 gate it is built in that gate's build step, beside the walker
  (`-std=c99 -mcrt=nix13 -m68000 -fwrapv -O2 -Wall -Wextra -Werror -s`). For the A1200 gate it is
  built in the `sdk-advanced-build` recipe, beside `workbench-start` (`Makefile:400-405`, with
  that recipe's nix20 flags), and copied to the gate's disk like the other fixtures.

## Gate-script changes

| Gate | Change |
| ---- | ------ |
| `sdk-a500-fault-cleanup` (`a500-fault-cleanup-smoke.sh`, `fault-cleanup-walker.c`) | See the details below the table. |
| `sdk-a1200-addons` (`a1200-addons-smoke.sh`; Makefile: a new `PROTOCOL_A1200` list built by a second `foreach` in the same recipe over `examples/robustness/protocol/`, beside the `CRASH_SAFETY_A1200` one over `crash-safety/`) | the startup-sequence runs `irq-chain` with `irq-probe` as its command, both writing to the gate's output directory, and the gate asserts ST-2 (no walker on this gate); `card-twice` and `clip-reject` lines; `clip-raw`'s line stays `clipraw: ok w2 true` (03-05) |
| `sdk-a600-addons` (`a600-addons-smoke.sh`; its Makefile recipe builds `protocol/clip-reject.clo` beside `clip-iff`, `Makefile:424`) | `clip-reject` after `clip-iff`; palette check and integer-gadget region check on `a600-intuition.cscr` (ST-9, ST-16) |
| `sdk-a600-ks31-addons` (`a600-ks31-addons-smoke.sh`; its Makefile recipe gains a build of `protocol/nv-pad.clo`, since it depends only on `sdk-bundle9-build`) | `nv-pad` line |
| `sdk-a600-services`, `sdk-a1200-workbench` | the `svc:` line's status value per AR-9; the Workbench palette check before the golden compare |
| `sdk-a1200-ks30-addons` | the BOOPSI palette check before the golden compare |
| `sdk-a500-gui` (`a500-gui-smoke.sh`) | the menu and pointer captures (§Menu and pointer captures) and a `CAPTURE_GOLDEN=1` path for their three goldens, as the A1200 gates have; the native `a500-gui.png` compare is unchanged |

Details for `sdk-a500-fault-cleanup`:
- **New cases.** New `CASES` entries for the A500 probes above. `probe_source()`
  (`a500-fault-cleanup-smoke.sh:69-74`) gains a `protocol/` branch.
- **Directory reset.** The startup-sequence runs `CD SYS:` before every case's "before" walker,
  so a case never starts in a directory an earlier probe left.
- **The `irq` case.** A new case kind runs `SYS:fc/irq-chain >DF1:<id>.irq "SYS:fc/irq-probe >DF1:<id>.out"`
  between the two walkers. AmigaDOS 1.x recognises a redirection only right after the command
  name, as the gate's walker lines already do (`a500-fault-cleanup-smoke.sh:166`). The gate parses both files: `T ≥ 90`, `V == T`, and `P == N` when
  `BP` is 0; otherwise it records the `between` lines and relies on the VERTB proof. This is in
  place of the literal output compare; the walker lines are compared as for every case.
- **Walker `cd` field.** The walker prints `cd <name>` before `chip`, so the strip of the
  memory fields for non-`chip` cases (`:328-332`) keeps it. `<name>` is the `fib_FileName` of
  `Examine` on `Lock("", SHARED_LOCK)`, its process's current directory, or `?` when that fails.
- **Case order.** `chip-io` is the last case, after `text-clip`, so a crash in its red run loses
  no other case's evidence.
- **Memory map.** FS-UAE gets an explicit `--slow-memory=512`, which pins the A500's existing
  default.

## Palette checks

**Decision per AR-7:** `docker/scripts/cscr2png.py` gains `--palette N`. With it, the converter
prints the first `N` palette entries of a CSCR as `RRGGBB` hex, one per line. The existing
positional `png` argument stays required, so the gates pass a scratch path. The gates assert:

| Capture | Entries 0..3 |
| ------- | ------------ |
| `workbench.cscr` (A1200/KS3.1, Workbench 3.1 defaults) | `aaaaaa 000000 ffffff 6688bb` |
| `a1200-ks30-boopsi.cscr` (KS3.0 custom screen, default palette) | `aaaaaa 000000 ffffff 6688bb` |
| `a600-intuition.cscr` (KS2.05 custom screen, default palette) | `aaaaaa 000000 ffffff 6688bb` |

The oracle is the documented Kickstart 2.0-3.1 default palette (`0AAA 0000 0FFF 068B`). The
host-window screenshot `site/public/screenshots/gui31-showcase.png` shows the same four colours.

**Golden regeneration (one-off, recorded in the execution plan):**
1. Only after the palette assertion passes, regenerate `a1200-workbench.png`,
   `a1200-workbench-icon.png`, and `a1200-ks30-boopsi.png` with the gates' `CAPTURE_GOLDEN=1`.
2. Prove that each new PNG's pixels map one-to-one onto the old golden's pixels (same index
   image, colours remapped), with a throwaway script under `build/tmp`.
3. Check that `docs/amiga-sdk/a500-gui.png` stays byte-identical.

## Menu and pointer captures

> **Runtime amendment (AR-35):** the keyboard controls below did not reach Intuition on
> FS-UAE/KS1.3, and the 640x256 `--crop=1` window did not show the menu bar. The gate uses the
> named fallback instead: a 640x512 window with `--zoom=640x512` (screen (x, y) is host
> (2x, 2y)), host mouse motion under `--initial-input-grab=1` in 16-unit steps (4 screen
> pixels), and button 3 as the menu button. The procedure is otherwise unchanged.

**Decision per AR-15, made reproducible at preflight (PF-005):** the three host-window crops are
taken after the demo's About leg (`gui-about`) and before its Quit leg. By then the string
gadget activated at `gui.clo:213` is no longer active and no requester is open.

**Input.** The pointer is moved and the menu button held through Intuition's keyboard controls,
not host mouse motion:
- Amiga + cursor keys move the pointer; with Shift, the steps are larger.
- Right Amiga + Right Alt is the menu button. The 1.x Intuition manual names the right-hand keys
  for the menu button; the 2.x manual accepts either Amiga key.

On this host mapping Right Amiga is the `Menu` keysym, Left Amiga is `Super_L`, and Right Alt is
`Alt_R`; the gate already proves key delivery. The feasibility run confirms which Amiga key
Kickstart 1.3 accepts for each control, and records it in the script. From homing
to the last capture there are no host pointer warps: `focus()`'s `mousemove` is not called, and
keys are sent with `xdotool` to the focused window.

**Procedure:**
1. Home the pointer with repeated Amiga+Shift+Up and Amiga+Shift+Left until it clamps at the
   screen's top-left.
2. Capture the FS-UAE window with `import -window` and crop the pointer. Its hotspot offset is
   0,0, so the image sits at the screen's top-left.
3. Hold Right Amiga + Right Alt and move right, by the step count measured in the feasibility run
   (step 7), into the `File` header. Capture and crop the open menu.
4. Move right into `Help`. Capture and crop.
5. Release over the bar with no item highlighted. The demo ignores menu id 0
   (`gui.clo:251-266`). Then continue to the Quit leg.
6. Retake each capture until two in a row match, at most 10 tries; a crop that never settles
   fails the gate.
7. Before any golden is committed, run a feasibility check: two full runs must give identical
   crops. Before the pointer fix, sprite DMA reads past the 64-byte image, so the pointer crop's
   rows below 15 may differ between runs; the pre-fix check compares the menu crops and pointer
   rows 0–15 only. Task 3.2.4's rerun against the freshly written goldens is the full identity
   check after the fix. If the keyboard controls do not reach Intuition, the fallback is host mouse motion
   with an explicit FS-UAE input-grab option and the same homing. If neither gives identical
   runs, execution stops for an owner ruling (AR-15 reopened).

The goldens are `docs/amiga-sdk/a500-gui-pointer.png`, `a500-gui-menu-file.png`, and
`a500-gui-menu-help.png`, written by `CAPTURE_GOLDEN=1`.

**Pixel mapping.** The demo's screen is lowres (`ViewModes` 0, `gui.clo:90`) in a 640×256
FS-UAE window at scale 1 with `--crop=1`, so screen x maps to host x as `2·x + Xd`, and screen y
to host y as `y + Yd`. `(Xd, Yd)` is the bar's top-left pixel, measured once in the feasibility
run and fixed in the script. The window size is checked before every crop. As in
`sdk-a500-text`, a mismatch fails at once.

**Rule check.** Before the three crops are committed, their content is checked against the
rules, not just captured. The check is a one-off script under `build/tmp`; its result is recorded
in the execution plan. It checks:
- **Menu crops** (03-03's table for topaz 8, positions relative to the bar's first header):
  - the `File` header box spans 48 screen pixels, and `Help` starts 48 pixels after `File`;
  - `File`'s two items are stacked 10 pixels apart in a menu box whose items are 80 wide;
  - each command character is drawn whole inside the box.
- **Pointer crop:** its 16 rows match the template in pens 17 (white) and 18 (black), with
  nothing below row 15.

## Docs

**Decision per AR-27, applied per phase at preflight (PF-006, PF-016):** each feature phase's docs
task, run before its gate, updates every doc the phase makes stale. It runs `make sdk-registry`
after any registry edit (`registry_test.sh` in `make check` rejects a stale `coverage.md`), and
keeps `site/guide/known-limitations.md` in step with `docs/known-limitations.md`. Phase 6 is a
final pass.

| Phase | Known limitations (docs + site) | Registry rows | AGENTS.md rows | Other |
| ----- | ------------------------------- | ------------- | -------------- | ----- |
| 1 | the PORTS handler never claims an interrupt and runs on every level-2 interrupt no higher server claims (AR-11); NV zero padding | SDK-WBK-009 (`svc:` status), the interrupt rows, the nonvolatile row | `sdk-a500-fault-cleanup` (the irq case), `sdk-a1200-addons` (the fixture, `card-twice`), `sdk-a600-ks31-addons` (the `nvpad` line) | stdlib docs `interrupt`, `nonvolatile`, `semaphore`, and `expansion` (`cardStatus`) if the observed status is non-zero; the header comments of `a500-fault-cleanup-smoke.sh:9-25` (the irq case), `a1200-addons-smoke.sh:41-46`, and `Makefile:433-434` (the protocol list) |
| 2 | §16: sprites are blanked on screen close and detach; the capture holds the drawing finished before the call; the other layer operations do not wait for the blitter (#141) | rows that quote the capture or palette | `sdk-a1200-workbench` and `sdk-a1200-ks30-addons` (palette checks), `sdk-a600-addons` (palette check), `sdk-a500-fault-cleanup` (`blit-race`, `sprite-close`) | stdlib docs `sprite`, `layers` (the three helpers return after the blitter), `intuition` (`saveScreen`), `workbench` (`savePublicScreen`) |
| 3 | menu layout and its refusals; GadTools builds every gadget | SDK-INT-006 (GadTools), the menu and pointer rows, with the new goldens | `sdk-a500-gui` and the Testing bullet that says the GUI artifact is "not a host-window screenshot" (it now also compares three host-window crops); `sdk-a600-addons` (integer-gadget check); `sdk-a500-fault-cleanup` (`menu-limits`) | stdlib docs `intuition`, `gadtools`; the header comment of `a500-gui-smoke.sh:8-10` ("not from a host-window screenshot"). The site's GUI page (`site/examples/gui.md`), `site/amiga/screenshots.md`, and `README.md:70` name the Build and Quit buttons; `site/public/screenshots/gui31-showcase.png` is recaptured at the same 1280×512, four-colour framing from an A1200/KS3.1 Workbench run of `gui-showcase` |
| 4 | §16: the starting directory is restored; a Workbench-launched `setCurrentDir` is untested (AR-29); device I/O bounces through chip memory below Kickstart 2.0, and a command whose device keeps `io_Data` stays outside the safe surface | DOS and device rows that quote changed behaviour | `sdk-a500-fault-cleanup` (the `cd` field, the cd cases, a third break probe, `chip-io` as the last case) | stdlib docs `dos`, `exec`; the comments that name `text-clip` as the last case and count the break probes: `a500-fault-cleanup-smoke.sh:9-13, :23-25` and `Makefile:386-389` |
| 5 | §5 clipboard rows: raw clips are refused, clear writes the empty FTXT form; §4's Clipboard row in the runtime-proof table (`docs/known-limitations.md:52`): the hold-off reads "a refused raw write, a read on the empty unit, an IFF write that returns" | SDK-WBK-006 (clipboard, the `clipreject` line) | `sdk-a1200-addons` (probe list), `sdk-a600-addons` (`clip-reject`) | stdlib doc `clipboard`; the spec table cell (03-05); the A600 clipboard comment `Makefile:422` |
| 6 | final pass over every row above | final pass; `make sdk-registry` | final pass | the size deltas (AR-24) |

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| `irq-chain` cannot run the probe | prints `irqchain: err execute`, returns 20; the gate fails | AR-12 |
| `irq-chain` never sees the Clorraine server | prints `irqchain: err absent`; the gate fails | AR-12 |
| A node lies between the Clorraine PORTS node and the fixture's | the gate records it and does not assert `P == N` (AR-31 fallback) | AR-31 |
| A host-window capture has the wrong size | the gate fails before cropping | AR-15 |
| A crop does not settle in 10 tries | the gate fails | AR-15 |
| A palette assertion fails | the gate fails before any golden compare | AR-7 |
