# Amiga Shim Protocol Fixes Implementation Plan

> **Feature**: Make the hosted-amiga shim wrappers follow the AmigaOS protocols they skip: interrupt-server return, `card.resource`, NV padding, public memory, blitter waits, capture colours, sprite channels, menu layout, the arrow pointer, GadTools counts, the starting directory, `FileInfoBlock` alignment, chip memory below V36, and IFF-only clipboard writes
> **Status**: Complete (2026-12-01; 57/57 tasks; `make verify` and `make corpus-amiga` green at 76c4098d; #67, #69, #70, #71, #72, #77, #78, #79 closed; #92 items 003, 011, 014 ticked and 019 h/k/l reported; theme #48 stays open for 015, 019 rest, 021)
> **Created**: 2026-11-30
> **Implements**: none (standalone plan; no RD) — closes DEF-595, DEF-597, DEF-598, DEF-599, DEF-600, DEF-605, DEF-606, DEF-607 (issues #67, #69, #70, #71, #72, #77, #78, #79) and six minor items of #92 (ASM-WS5-003, -011, -014, -019h, -019k, -019l); theme issue #48
> **CodeOps Artifact Schema**: 1

## Overview

The hosted-amiga shims skip documented AmigaOS protocols in fourteen places. Some make a program
look wrong on a real machine: the last GadTools gadget is missing, menus overlap, 2.0+ captures
record the wrong colours, the arrow pointer shows garbage rows, and a raw clipboard write reports
success for a clip the device drops. Others affect the machine beyond the program: one call
removes `card.resource` until reboot, a Clorraine VBlank handler can stop lower-priority servers
from running, `setCurrentDir` leaves the launcher in another directory, 1.3 device I/O can DMA into
non-chip memory, sprite DMA can read freed chip memory, and the NV store reads past the caller's
slice.

The plan fixes each inside the existing shim functions, with no stdlib signature change. AR-4 and
AR-18 are recorded rulings, and the owner amended one spec table cell for `clipboardClear` (AR-5).
The interrupt servers return through
a three-word stub so Z is set whatever the compiler emits (AR-10). Captures read colours through
graphics, which the capture opens itself (AR-6). Menus are laid out from the screen font (AR-14). Below V36, device I/O bounces
through chip memory (AR-18). The clipboard accepts only IFF `FORM` clips (AR-4).

Every fix gets evidence on an existing `make verify` gate. The evidence fails before the fix
unless 07 records why it cannot (a timing race, a DMA read the walker cannot see). It comes from
four sources:
- new probes in `examples/robustness/protocol/`;
- a test-only interrupt-chain fixture that runs its probe synchronously;
- palette assertions in place of goldens that pinned the defect;
- host-window crops of the menus and the pointer, driven by Intuition's keyboard controls
  (AR-7, AR-12, AR-15).

Each phase updates the known limitations, registry rows, and AGENTS.md rows it makes stale in its
own commit.

## Minimum-Sufficient Baseline

**Original goal:** Follow the AmigaOS protocols the remaining shim wrappers skip (theme #48), for
the majors and the harmful minors (AR-1).
**Smallest viable design:** Local fixes in the existing shim functions and stdlib doc comments;
evidence through probes and checks added to existing FS-UAE gates, reusing the fault-cleanup
walker, the A1200 probe list, the GUI gate's private Xvfb, and the `workbench-start.c` fixture
pattern.
**Excluded machinery:** new gate targets; an IFF library or text clipboard API (AR-4); a
compiler-specific assembly layer (AR-10); a Workbench-launch probe (AR-29).
**Approved complexity:** None.

## Planning Coverage

> **Coverage**: 4/4 clusters · 12/12 categories · 48 candidates (26 register rows after dedupe) · 6 residual limits · Effort: high/high/high/xhigh→applied as requested · Independence: uniform-effort (same model, separate sessions)
> **Freshness**: Coverage as of 2026-11-30; artifacts: AR-1 scope packet, HEAD `c9136c3a` shim/stdlib/spec/gate sources

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---------|------|----------|----------------------|------------|---------------|------------|
| C1 Product and scope | APIs, docs, registry | every in-scope shim site, stdlib docs, spec §8.4/§14.4/§14.18, gate scripts, registry rows, known limitations | sprite gate script; FS-UAE memory map; nothing run | 12 | merged into AR-4, 6, 7, 8, 9, 11, 13, 14, 15, 17, 18, 19, 21, 27 | high |
| C2 Behavior and edges | failure paths, KS/compiler matrix | every in-scope function, exit registry and break exit, spec rows | libnix/vbcc startup order; FS-UAE A500 memory map | 11 | merged into AR-4, 5, 6, 8, 10, 11, 14, 17, 18, 19, 20, 21 | medium-high |
| C3 Technical and data | mechanisms, goldens, naming | shim sites, toolchain flags, cscr2png, golden logic, examples | no target runs; walker and sprite gate | 14 | merged into AR-6, 7, 9, 10, 12, 14, 15, 16, 18, 20, 22, 28 | high |
| C4 Risk and stakeholders | spec conflicts, memory safety, KS matrix, size | shim sites, spec devices/semaphore/clipboard/NV rows, gate scripts, bench guard, golden histograms | no m68k/vbcc assembly generated; trackdisk V33 autodoc | 11 | merged into AR-5, 7, 10, 18, 19, 23, 24, 25 | medium-high |

**Residual limits:** (1) exec's server loop testing the CCR is from autodocs, proven only by AR-12's fixture; (2) the FS-UAE A500 slow-RAM mapping is unverified until AR-18's gate change; (3) libnix/vbcc startup restore order for AR-17 is verified on target for libnix only; (4) vbcc output is built, never run; (5) the Workbench-launch path of AR-17 is untested (AR-29); (6) AR-30's DMA read of freed memory is not directly observable; evidence is the walker plus impl pins.

**Source note:** CV IDs per row — AR-4: C1-001, C2-001, C4-003; AR-5: C2-002, C4-003; AR-6: C1-002, C2-011, C3-003, C4-005; AR-7: C1-002, C3-003, C3-004, C4-006; AR-8: C1-008, C2-003, C3-006; AR-9: C1-003, C3-005; AR-10: C1-004, C2-007, C3-001, C4-004; AR-11: C1-004, C2-007, C3-001; AR-12: C3-002, C1-004; AR-13: C1-005, C3-009, C4-009; AR-14: C1-006, C2-010, C3-007, C4-011; AR-15: C1-006, C1-007, C3-007, C3-008; AR-16: C3-008, C4-010; AR-17: C1-009, C2-004, C3-012, C4-008; AR-18: C1-010, C2-006, C3-010, C4-001, C4-002; AR-19: C1-011, C2-005, C3-013, C4-007; AR-20: C2-008, C3-011, C4-010; AR-21: C1-011, C2-009, C3-013; AR-22: C3-012, C4-005; AR-23: C4-005; AR-24: C4-009; AR-25: C4 assumptions; AR-26: lead; AR-27: C1-012; AR-28: C3-014, C3-008; AR-29: C4-008. No Discovery keys (chat only).

## Document Index

| #   | Document | Description |
| --- | -------- | ----------- |
| AR  | [Ambiguity Register](00-ambiguity-register.md) | Zero-Ambiguity Gate decisions (32 rows; AR-5 and AR-27 amended at preflight) |
| PF  | [Preflight Report](00-preflight-report.md) | 37 findings over two iterations, all resolved; one owner ruling (PF-008) |
| 00  | [Index](00-index.md) | This document |
| 01  | [Requirements](01-requirements.md) | FR-1..FR-17, scope, acceptance |
| 02  | [Current State](02-current-state.md) | Every finding re-checked at `c9136c3a` |
| 03-01 | [Exec and services](03-01-exec-and-services.md) | interrupt stub, `card.resource`, NV pad, public memory |
| 03-02 | [Graphics](03-02-graphics.md) | blitter waits, capture palette, sprite channels |
| 03-03 | [Intuition](03-03-intuition.md) | menu layout, arrow pointer, GadTools |
| 03-04 | [DOS and devices](03-04-dos-and-devices.md) | starting directory, FIB, chip bounce |
| 03-05 | [Clipboard](03-05-clipboard.md) | `FORM` check, empty FTXT clear |
| 03-06 | [Gates and docs](03-06-gates-and-docs.md) | probes, fixture, gate changes, goldens, docs |
| 07  | [Testing Strategy](07-testing-strategy.md) | ST-1..ST-25 |
| 99  | [Execution Plan](99-execution-plan.md) | 6 phases, 57 tasks |

## Quick Reference

### Usage Examples

```
// A text clip is an IFF FORM; anything else is refused.
let ok: bool = clipboardWrite(clip, slice(ftxt, 0, 24));   // true: FORM(16) FTXT CHRS(4) "wxyz"
let no: bool = clipboardWrite(clip, slice(raw, 0, 4));     // false: not a FORM, nothing written
```

### Key Decisions

| Decision | Outcome |
| -------- | ------- |
| Scope | 8 majors + 6 harmful minors (AR-1) |
| Raw clipboard data | refused (AR-4); clear writes the empty FTXT clip, and the spec table cell says so (AR-5, amended) |
| Interrupt return | `jsr (a1); moveq #0,d0; rts` stub; PORTS never claims (AR-10, AR-11) |
| Capture colours | `GetRGB32` on V39+ (declared under `#ifndef` for the 1.3 headers), `GetRGB4` below; the capture opens graphics; goldens regenerated after palette checks (AR-6, AR-7, AR-23) |
| Blitter wait | after layer drawing and before the capture; move, size, create, delete are residual #141 (AR-13) |
| Menus | laid out from the screen font, with the command character in the key column; oversize headers and menu boxes refused (AR-14, AR-32) |
| Sprites | blanked on screen close and detach, channel kept (AR-30) |
| Chip memory below V36 | bounce buffer (AR-18) |

## Specialist Agents

**None** — the capability-gap check found no gap a standing specialist would close.

_Detection evidence: the project already has `amiga-platform-reviewer` (`codeops/specialists/amiga-platform-reviewer.md`; required by AGENTS.md for `std.amiga.*`, hosted-amiga shims, FS-UAE gates, and registry rows), which covers the Kickstart availability matrix, m68k C crossing rules, and FS-UAE gate mechanics this plan touches; the correctness reviewer and memory-safety auditor are catalog roles dispatched per AR-25. No other recurring domain without a reviewer appears in this plan._

## Related Files

- `compiler/runtime/shim_hosted_amiga.c`, `shim_hosted_amiga_20.c`, `shim_hosted_amiga_optional.c`, `shim_hosted_amiga_optional_ui.c`, `shim_hosted_amiga_optional_services.c`
- `stdlib/std.amiga.{interrupt,nonvolatile,semaphore,sprite,layers,intuition,gadtools,dos,exec,clipboard,workbench}.clo`, and `std.amiga.expansion.clo` if the observed card status is non-zero
- `spec/appendix-stdlib.md` (the §14.18 `clipboardClear` table cell, owner ruling)
- `examples/robustness/protocol/` (new), `examples/amiga/optional-services.clo`, `examples/robustness/crash-safety/{clip-raw,region-free}.clo`
- `docker/scripts/irq-chain.c` (new), `fault-cleanup-walker.c`, `cscr2png.py`, and the `a500-fault-cleanup`, `a500-gui`, `a600-addons`, `a600-ks31-addons`, `a600-services`, `a1200-addons`, `a1200-workbench`, `a1200-ks30-addons` smoke scripts; `Makefile`
- `compiler/tests/amiga_protocol_{spec,impl}_test.rs` (new), `amiga_workbench_impl_test.rs`, `amiga_intuition_impl_test.rs`, `amiga_exec_impl_test.rs`, `amiga_crash_safety_impl_test.rs`
- `docs/amiga-sdk/` goldens, `registry.tsv`, `coverage.md`; `docs/known-limitations.md`, `site/guide/known-limitations.md`, `AGENTS.md`
- `site/examples/gui.md`, `site/amiga/screenshots.md`, `site/public/screenshots/gui31-showcase.png`, `README.md`
