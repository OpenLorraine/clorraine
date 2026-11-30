# Gates and docs: Amiga shim protocol fixes

> **Document**: 03-06-gates-and-docs.md
> **Parent**: [Index](00-index.md)

## Overview

Every fix gets evidence on an existing `make verify` gate that can fail before the fix (FR-16).
No new gate target is added; probes join existing boots (AR-24). This document owns the probe
programs, the test-only fixture, the gate-script changes, the golden procedure, and the docs sweep.

## Probes

**Decision per AR-28:** new probe programs live in `examples/robustness/protocol/`; each prints one
`<tag>: ok …` line. The values each line must show are in [07](07-testing-strategy.md).

| Probe | Profile | Gate | Purpose |
| ----- | ------- | ---- | ------- |
| `irq-probe.clo` | `hosted-amiga-13` and `hosted-amiga` | `sdk-a500-fault-cleanup`, `sdk-a1200-addons` | VBlank handler `ticks = ticks + 1` and PORTS handler `ports = ports + 1` installed for 100 frames (`delayTicks(100)`), then removed; prints ticks and ports (AR-12, AR-31) |
| `card-twice.clo` | `hosted-amiga` | `sdk-a1200-addons` | `cardPresent` twice (AR-9) |
| `nv-pad.clo` | `hosted-amiga` | `sdk-a600-ks31-addons` | stores 23 bytes of a 30-byte array whose bytes 23..29 are `0xAA`, reads the item back, counts non-zero bytes at 23..29, deletes the item (AR-20) |
| `blit-race.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup` | 320×256×1 bitmap, layer over it, `layerFill` of the whole layer, `bitmapChecksum` at once, `delayTicks(2)`, checksum again (AR-13) |
| `sprite-close.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup` (`chip` case) | sprite attached to a screen, the screen dropped first, then the sprite (AR-30) |
| `menu-limits.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup` | 320×200 screen and window; `addMenu` with titles `M00`, `M01`, … until -1 (at most 12 tries); one 60-character item on the first menu (AR-14, AR-32) |
| `cd-twice.clo`, `cd-fault.clo`, `cd-break.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup` (`ok`, `fail`, `break` cases) | `setCurrentDir("SYS:Devs")` then `setCurrentDir("SYS:L")`, then a normal return, a runtime fault, or a wait ended by Ctrl-C (AR-17) |
| `chip-io.clo` | `hosted-amiga-13` | `sdk-a500-fault-cleanup` | trackdisk unit 1 (the formatted capture disk in DF1): `deviceDoIO` `CMD_READ` of block 0 into a heap buffer, then the async path through `deviceSetBuffer`; checks the first three bytes are `DOS` (AR-18) |
| `clip-reject.clo` | `hosted-amiga` | `sdk-a1200-addons` (after `clip-iff`), `sdk-a600-addons` (after `clip-iff`) | raw `abcd` write; IFF `FORM`(16) `FTXT` `CHRS`(4) `wxyz` write; read into 32 bytes; `clipboardClear`; read into 32 bytes (AR-4, AR-5) |

`examples/amiga/services.clo`, `optional-services.clo`, `optional-intuition.clo`, `gui.clo`, and
`crash-safety/clip-raw.clo` change only as 03-03, 03-05, and this document say.

## Interrupt-chain fixture

**Decision per AR-12, AR-31:** `docker/scripts/irq-chain.c` (test-only, like `workbench-start.c`):

- Installs a VERTB and a PORTS server at priority −10, each through the same three-word stub
  pattern as the shim (so the fixture itself returns Z set), each counting its calls.
- Runs in the background (`Run`) before the probe. Each frame (`WaitTOF`) it walks the VERTB and
  PORTS lists under `Disable` and notes whether `clorraine.vblank`/`clorraine.ports` is present;
  frames with the Clorraine VBlank server present are `seen`, and those of them in which its own
  VBlank counter did not advance are `missed`. PORTS calls counted while `clorraine.ports` is
  present are `pcalls`.
- Ends once the Clorraine servers have appeared and gone, or after 1500 frames, and prints
  `irqchain: ok seen <S> missed <M> pcalls <P>` (or `irqchain: timeout`), then removes its servers.
- Built `-mcrt=nix13 -m68000 -O2 -Wall -Wextra -Werror -s` in the A500 gate's build step, and
  `-mcrt=nix20` with the Makefile's test-fixture rule for the A1200 gate.

## Gate-script changes

| Gate | Change |
| ---- | ------ |
| `sdk-a500-fault-cleanup` (`a500-fault-cleanup-smoke.sh`, `fault-cleanup-walker.c`) | new `CASES` entries for the A500 probes above; a case flag that starts `irq-chain` with `Run` before the probe and collects its output file; the walker prints a `cd <name>` field (the `fib_FileName` of `Examine` on its process's current directory); FS-UAE gets an explicit `--slow-memory=512` so the default memory map is pinned |
| `sdk-a1200-addons` (`a1200-addons-smoke.sh`, Makefile `CRASH_SAFETY_A1200` and a `PROTOCOL_A1200` list) | `irq-chain` started with `Run` before `irq-probe`; `card-twice`, `clip-reject` probe lines; `clip-raw`'s expected line `clipraw: ok w2 false` |
| `sdk-a600-addons` (`a600-addons-smoke.sh`) | `clip-reject` after `clip-iff`; palette check and integer-gadget region check on `a600-intuition.cscr` |
| `sdk-a600-ks31-addons` (`a600-ks31-addons-smoke.sh`) | `nv-pad` line |
| `sdk-a600-services`, `sdk-a1200-workbench` | the `svc:` line's status value per AR-9; the Workbench palette check before the golden compare |
| `sdk-a1200-ks30-addons` | the BOOPSI palette check before the golden compare |
| `sdk-a500-gui` (`a500-gui-smoke.sh`) | after `gui-ready` and before any key input: move the mouse to a fixed spot, `import -window` the FS-UAE window and crop the arrow pointer; then hold the right button over `File`, capture and crop the open menu, move to `Help`, capture and crop, release over the bar (no selection); compare the three crops with AE 0 to new goldens `docs/amiga-sdk/a500-gui-pointer.png`, `a500-gui-menu-file.png`, `a500-gui-menu-help.png`; the native `a500-gui.png` compare is unchanged |

The crop geometry is fixed in the script with the FS-UAE window at 640×256, scale 1 (the gate's
current flags), and every capture waits for the window size check that `sdk-a500-text` uses.

## Palette checks

**Decision per AR-7:** `docker/scripts/cscr2png.py` gains `--palette N`, printing the first `N`
palette entries of a CSCR as `RRGGBB` hex, one per line. The gates assert:

| Capture | Entries 0..3 |
| ------- | ------------ |
| `workbench.cscr` (A1200/KS3.1, Workbench 3.1 defaults) | `aaaaaa 000000 ffffff 6688bb` |
| `a1200-ks30-boopsi.cscr` (KS3.0 custom screen, default palette) | `aaaaaa 000000 ffffff 6688bb` |
| `a600-intuition.cscr` (KS2.05 custom screen, default palette) | `aaaaaa 000000 ffffff 6688bb` |

The oracle is the documented Kickstart 2.0-3.1 default palette (`0AAA 0000 0FFF 068B`), the same
four colours the host-window screenshot `site/public/screenshots/gui31-showcase.png` shows.

**Golden regeneration (one-off, recorded in the execution plan):** only after the palette
assertion passes, regenerate `a1200-workbench.png`, `a1200-workbench-icon.png`, and
`a1200-ks30-boopsi.png` with the gates' `CAPTURE_GOLDEN=1`, then prove that each new PNG's
pixels map one-to-one onto the old golden's pixels (same index image, colours remapped) with a
throwaway script under `build/tmp`. `docs/amiga-sdk/a500-gui.png` must stay byte-identical.

## Menu and pointer goldens

**Decision per AR-15:** before the three new `sdk-a500-gui` crops are committed, their content is
checked against the rules, not just captured: the header and item boxes in the menu crops sit at
the positions 03-03's table gives for topaz 8 on that screen, and the pointer crop's 16 rows match
the template drawn in pens 17 (white) and 18 (black) with nothing below row 15. The check is a
one-off script under `build/tmp`; its result is recorded in the execution plan.

## Docs

**Decision per AR-27:**
- `docs/known-limitations.md`: §5 clipboard rows (raw clips refused, clear writes the empty FTXT
  form, the hold-off text), the nonvolatile row (zero padding); §16 (the starting directory is
  restored; sprite channels are blanked on screen close); a new row for a Workbench-launched
  `setCurrentDir` (AR-29) and for the PORTS handler never claiming an interrupt (AR-11); and every
  row this plan makes stale. `site/guide/known-limitations.md` summary in step.
- `docs/amiga-sdk/registry.tsv`: rows that quote changed lines or claims — SDK-WBK-006 (clipboard),
  SDK-WBK-009 (`svc:` line), the GadTools row SDK-INT-006, the interrupt rows, the nonvolatile
  row — then `make sdk-registry` regenerates `docs/amiga-sdk/coverage.md`.
- Stdlib doc comments named in 03-01..03-05.
- AGENTS.md: the `sdk-a600-addons` row says what the capture check now asserts.
- No `spec/` text change; AR-4, AR-5, AR-18 are recorded rulings.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| `irq-chain` never sees the Clorraine server | prints `irqchain: timeout`; the gate fails | AR-12 |
| A host-window capture has the wrong size | the gate fails before cropping | AR-15 |
| A palette assertion fails | the gate fails before any golden compare | AR-7 |
