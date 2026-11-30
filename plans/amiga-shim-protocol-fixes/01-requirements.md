# Requirements: Amiga shim protocol fixes

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

The hosted-amiga shims skip AmigaOS protocols in fourteen places. Each one either misbehaves on
a real machine (a missing gadget, overlapping menus, wrong capture colours, a corrupted pointer,
a clip the device drops) or affects state outside the program (a system resource removed, other
interrupt servers skipped, the launcher's directory changed, DMA into the wrong memory, sprite
DMA reading freed chip memory). This plan makes each wrapper follow the documented protocol,
with no stdlib signature change and no spec text change.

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
- [ ] **FR-4** Semaphores and the commodity and ARexx objects other tasks read are allocated in
      public memory; the free-while-owned rule stays the caller's contract (019l; AR-21).

Graphics ([03-02](03-02-graphics.md)):
- [ ] **FR-5** `layerFill`, `layerClear`, and `layerText` return only after the blitter is done,
      and the screen capture waits for the blitter before reading planes (#77; AR-13).
- [ ] **FR-6** `saveScreen` and `savePublicScreen` record the screen's true colours on every
      Kickstart: `GetRGB32` on graphics V39+, `GetRGB4` below (#69; AR-6, AR-7).
- [ ] **FR-7** Closing a screen blanks and releases any sprite channel attached to it before the
      screen goes; later calls on that sprite do nothing; freeing a sprite waits a frame before
      its chip image is released (019h; AR-19).

Intuition ([03-03](03-03-intuition.md)):
- [ ] **FR-8** Classic menus are laid out from the screen font: headers side by side, items one
      below another, a command-key column when a menu has a keyed item; `addMenu` returns -1 when
      the bar would pass the screen's width (#78; AR-14).
- [ ] **FR-9** The arrow pointer image is a complete sprite definition: control words, 16 rows,
      terminator (#79; AR-16).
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
      current (AR-5).

Evidence ([03-06](03-06-gates-and-docs.md)):
- [ ] **FR-16** Every fix has target evidence that fails before and passes after it, on the
      existing FS-UAE gates, except where AR-21, AR-22 and AR-23 record impl-only evidence
      (AR-7, AR-8, AR-9, AR-12, AR-15, AR-17, AR-18, AR-19, AR-20).

### Should Have

- [ ] **FR-17** Stdlib doc comments, `docs/known-limitations.md`, `site/guide/known-limitations.md`,
      the SDK registry rows, and AGENTS.md's A600 wording describe the new behaviour (AR-27, AR-29).

### Won't Have (Out of Scope)

- ASM-WS5-015 (commodity activation), ASM-WS5-019 a–g, i, j, m–p, and ASM-WS5-021 (host and
  freestanding edges): they stay open on #92 (AR-1).
- A text-level clipboard API (FTXT helpers); a later issue (AR-4).
- A Workbench-launch probe for `setCurrentDir` (AR-29).
- Any `spec/` text change or stdlib signature change (AR-27).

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
  OS or the DMA hardware read or write memory the program does not own (FR-3, FR-7, FR-9, FR-13).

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
| Sprite at screen close | blank at close / in destroy | blank at close | channel never outlives its screen | AR-19 |
| Spec | change / rulings | rulings only | AR-4, AR-5, AR-18 | AR-27 |

> **Traceability:** every scope decision references the Ambiguity Register entry that resolved it.

## Acceptance Criteria

1. [ ] Every ST case in [07](07-testing-strategy.md) passes, and each red-capable one was seen to
       fail before its fix (or carries the justification 07 records).
2. [ ] Every other gate in `make verify` still passes; the A500 GUI native golden is byte-identical.
3. [ ] `make verify` passes; the size deltas are recorded (AR-24).
4. [ ] Docs, registry rows, and known limitations updated (FR-17); issues #67, #69, #70, #71, #72,
       #77, #78, #79 closed and #92 updated, with the owner's approval.
