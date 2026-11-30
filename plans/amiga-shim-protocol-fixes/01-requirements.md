# Requirements: Amiga shim protocol fixes

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

The hosted-amiga shims skip AmigaOS protocols in fourteen places. Each one either misbehaves on
a real machine (a missing gadget, overlapping menus, wrong capture colours, a corrupted pointer,
a clip the device drops) or affects state outside the program (a system resource removed, other
interrupt servers skipped, the launcher's directory changed, DMA into the wrong memory, sprite
DMA reading freed chip memory). This plan makes each wrapper follow the documented protocol,
with no stdlib signature change. The only spec text change is one §14.18 table cell, which the
owner ruled during preflight (AR-5 amendment, PF-008).

Source: theme issue #48 (remediation roadmap R9) and tracking issue #92. Findings: ASM-WS5-023
(#67, DEF-595), ASM-WS5-008 (#69, DEF-597), ASM-WS5-012 (#70, DEF-598), ASM-WS5-007 (#71,
DEF-599), ASM-WS5-009 (#72, DEF-600), ASM-WS5-017 (#77, DEF-605), ASM-WS5-018 (#78, DEF-606),
ASM-WS5-010 (#79, DEF-607), and the minor items ASM-WS5-003, -011, -014, -019h, -019k, -019l
(#92). No RD upstream; this document is the owning requirements document. Scope per AR-1.

## Functional Requirements

### Must Have

Exec and services ([03-01](03-01-exec-and-services.md)):
- [ ] **FR-1** The VBlank and PORTS interrupt servers always return with Z set, so every server
      after them on the chain runs; a PORTS server never claims the interrupt (#72; AR-10, AR-11).
- [ ] **FR-2** `cardPresent` and `cardStatus` leave `card.resource` in the system; repeated calls
      give the same answer (#71; AR-9).
- [ ] **FR-3** `storeNonvolatile` never reads past the caller's slice; the padding up to the ten-byte unit
      is zero (019k; AR-20).
- [ ] **FR-4** The sites AR-21 names are allocated in public memory: the semaphore, the commodity
      record and the service strings (which also hold the ARexx host and extension names), and
      the ARexx handle and lifetime record. The free-while-owned rule stays the caller's
      contract (019l; AR-21).

Graphics ([03-02](03-02-graphics.md)):
- [ ] **FR-5** `layerFill`, `layerClear`, and `layerText` return only after the blitter is done,
      and the screen capture waits for the blitter before reading planes (#77; AR-13). The other
      layer operations (move, size, create, delete) are a recorded residual, issue #141.
- [ ] **FR-6** `saveScreen` and `savePublicScreen` record the screen's true colours on every
      Kickstart: `GetRGB32` on graphics V39+, `GetRGB4` below (#69; AR-6, AR-7). The capture
      opens graphics itself, so it works when it is the program's first library call.
- [ ] **FR-7** Closing a screen, and `spriteDetach`, blank each sprite channel attached to that
      screen and wait a frame before the screen link is cleared. The channel stays reserved and
      may be attached again. Freeing a sprite waits a frame before its chip image is released
      (019h; AR-30, which supersedes AR-19).

Intuition ([03-03](03-03-intuition.md)):
- [ ] **FR-8** Classic menus are laid out from the screen font: headers side by side, items one
      below another, a command-key column when a menu has a keyed item; `addMenu` returns -1 when
      the new header's select box would end past the screen's width (measured from the bar's
      origin, as Intuition's `LeftEdge` is); `addMenuItem` and `addMenuItemKey` return false and
      leave the menu unchanged when the drawn menu box would pass the screen's right or bottom
      edge (#78; AR-14, AR-32).
- [ ] **FR-9** The arrow pointer image is a complete sprite definition: control words, 16 rows,
      terminator; when the window closes, the image is freed a frame after the pointer is
      cleared (#79; AR-16).
- [ ] **FR-10** `buildGadgets` attaches, renders, and `freeGadgetList` removes and frees every
      gadget the program created; a failed build leaves the list clean for a retry; a BOOPSI
      attach is not refused for a valid list position (#70; AR-8).

DOS and devices ([03-04](03-04-dos-and-devices.md)):
- [ ] **FR-11** `setCurrentDir` never releases the directory the program started in, and every
      exit (normal, fault, Ctrl-C) restores it (003; AR-17, AR-29).
- [ ] **FR-12** The DOS helpers' `FileInfoBlock`s are longword-aligned by construction (011; AR-22).
- [ ] **FR-13** Below exec V36, device I/O moves data through chip memory: `deviceSetBuffer`
      allocates chip, and `deviceDoIO` with a buffer outside chip memory copies through a chip
      bounce buffer in both directions (014; AR-18).

Clipboard ([03-05](03-05-clipboard.md)):
- [ ] **FR-14** `clipboardWrite` returns false and writes nothing unless the data is a well-formed
      IFF `FORM` (#67; AR-4).
- [ ] **FR-15** `clipboardClear` writes the empty FTXT form, so the earlier clip is no longer
      current; the spec table cell for `clipboardClear` says so (AR-5 and its amendment).

Evidence ([03-06](03-06-gates-and-docs.md)):
- [ ] **FR-16** Every fix has target evidence on the existing FS-UAE gates that passes after it
      and fails before it, or carries the justification 07 records (a timing race that may not
      show, a DMA read the walker cannot see). AR-21, AR-22 and AR-23 record impl-only evidence
      (AR-4, AR-5, AR-7, AR-8, AR-9, AR-12, AR-13, AR-14, AR-15, AR-17, AR-18, AR-20, AR-30,
      AR-32).

### Should Have

- [ ] **FR-17** Each phase leaves the docs current in its own commit: stdlib doc comments,
      `docs/known-limitations.md`, `site/guide/known-limitations.md`, the SDK registry rows (with
      `make sdk-registry`), the AGENTS.md gate rows, the gate and Makefile comments, and the
      site's GUI page and screenshot describe the new behaviour (AR-27, AR-29).

### Won't Have (Out of Scope)

- ASM-WS5-015 (commodity activation), ASM-WS5-019 a–g, i, j, m–p, and ASM-WS5-021 (host and
  freestanding edges): they stay open on #92 (AR-1).
- A text-level clipboard API (FTXT helpers); a later issue (AR-4).
- A Workbench-launch probe for `setCurrentDir` (AR-29).
- Any stdlib signature change, and any `spec/` text change other than the §14.18
  `clipboardClear` table cell the owner ruled (AR-27, AR-5 amendment).

## Technical Requirements

### Performance
- Programs that call none of the changed entries do not change size. The release `.text` delta
  of each demo using a changed API is recorded (AR-24). The layer helpers add one `WaitBlit` call
  each; no per-pixel path gains a library call (AR-13).

### Compatibility
- Kickstart 1.3 (`hosted-amiga-13`) through 3.1, gcc with `-mcrt=nix13` and `nix20`, and the
  vbcc build leg. Every call that needs V36 or V39 runs behind a runtime version check (AR-23).
- Emitted C and the shims stay valid C99 and build under `-Werror` on every leg.

### Security
- The safe stdlib surface is the memory-safety boundary: no fix may let a safe program make the
  OS or the DMA hardware read or write memory the program does not own (FR-3, FR-6, FR-7, FR-9,
  FR-13).

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
| -------- | ------------------ | ------ | --------- | ------ |
| Scope | majors + harmful minors / whole theme / majors only | majors + harmful minors | harm first; cosmetic items tracked | AR-1 |
| Raw clipboard data | reject / wrap / wrap and unwrap | reject | true means the device kept it | AR-4 |
| Clear | empty FTXT / keep / out | empty FTXT | same root cause | AR-5 |
| Capture colours | GetRGB32 on V39+ / GetRGB4 | GetRGB32 on V39+ | CSCR is 8-bit | AR-6 |
| Interrupt return | stub / asm / C | 3-word stub | compiler-independent | AR-10 |
| Blitter wait | producer / consumer | producer + capture | no per-pixel call | AR-13 |
| Menu layout | measured / fixed | measured | 64-byte labels, command keys | AR-14 |
| Chip buffers below V36 | bounce / reject / document | bounce | users cannot place arrays | AR-18 |
| Sprite at screen close | blank, keep channel / FreeSprite at close | blank on close and on detach, channel kept | DMA stops reading the image; a detached sprite may outlive its screen | AR-30 (supersedes AR-19) |
| Spec | change / rulings | rulings, plus one table cell | AR-4 and AR-18 are rulings; the owner amended the `clipboardClear` cell | AR-27, AR-5 |

> **Traceability:** every scope decision references the Ambiguity Register entry that resolved it.

## Acceptance Criteria

1. [ ] Every ST case in [07](07-testing-strategy.md) passes, and each red-capable one was seen to
       fail before its fix (or carries the justification 07 records).
2. [ ] Every other gate in `make verify` still passes; the A500 GUI native golden is byte-identical.
3. [ ] `make verify` passes; the size deltas are recorded (AR-24).
4. [ ] Every phase commit leaves the known limitations, registry rows, and AGENTS.md gate rows
       current for the behaviour it ships (AGENTS.md prime directive).
5. [ ] Docs, registry rows, and known limitations updated (FR-17); issues #67, #69, #70, #71, #72,
       #77, #78, #79 closed, #92 updated, and #48 commented on (closed once its items are done),
       with the owner's approval.
