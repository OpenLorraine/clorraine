## Ambiguity Register: Amiga shim protocol fixes

> **Status**: ✅ GATE PASSED — all 36 items resolved (AR-33..AR-36 added during execution)
> **Last Updated**: 2026-11-30 19:22 (preflight amendments: AR-5, AR-27 by the owner; delegated notes on AR-4, AR-12, AR-13, AR-15, AR-18, AR-23, AR-31, AR-32; see [00-preflight-report.md](00-preflight-report.md))

| # | Category | Ambiguity / Gap | Options Presented | User Decision | Status |
|---|----------|-----------------|-------------------|---------------|--------|
| 1 | Scope | Which of theme #48's findings this plan covers | Majors + harmful minors / whole theme / majors only | User chose **Majors + harmful minors**: #67, #69, #70, #71, #72, #77, #78, #79 and minors 003, 011, 014, 019h, 019k, 019l from #92; 015, 019 a–g, i, j, m–p and 021 stay open on #92 | ✅ Resolved |
| 2 | Stakeholder conflicts | An outside user asked to work on #70 (comment 19 s after the issue was created, no PR, no assignee) | Include and comment first / leave #70 to them / include silently | User chose **Include #70, comment first**; comment posted on #70 on 2026-11-30 | ✅ Resolved |
| 3 | Naming | Plan folder name | `amiga-shim-protocol-fixes` | User chose **`plans/amiga-shim-protocol-fixes/`** | ✅ Resolved |
| 4 | Behavioral / Stakeholder | #67: what `clipboardWrite` does with data that is not an IFF `FORM` | Reject / wrap non-FORM as FTXT / wrap and unwrap | User chose **Reject non-IFF**: false and nothing written unless the data is a well-formed `FORM`; spec §14.18 text unchanged (ruling: the `bool` reports a clip the device keeps); text helpers are a later issue | ✅ Resolved |
| 5 | Edge case | #67: `clipboardClear` writes a zero-length raw clip, which the device drops | Empty FTXT form / keep and document / out of scope | User chose **Empty FTXT form**: the 12-byte `FORM`(4) `FTXT` clip; ruling: this is the spec's "empty clip", no spec text change. **Amended at preflight (PF-008), owner, 2026-11-30:** the §14.18 table row (`spec/appendix-stdlib.md:992`) said "zero-length clip"; its Rules cell changes to "empty FTXT form (`FORM`, size 4, `FTXT`)", and the `:984` prose stays | ✅ Resolved (amended) |
| 6 | Technical | #69: palette source for the capture | `GetRGB32` on V39+ / `GetRGB4` everywhere | User chose **`GetRGB32` when graphics is V39 or later, `GetRGB4` below** | ✅ Resolved |
| 7 | Data & state | #69: independent oracle for regenerated goldens | Palette + pixel checks / regenerate + owner sign-off | User chose **Palette + pixel checks** before regenerating `a1200-workbench.png`, `a1200-workbench-icon.png`, `a1200-ks30-boopsi.png`; the A500 GUI golden stays byte-identical | ✅ Resolved |
| 8 | Behavioral | #70: count form, `AddGList == 0`, partial failure, evidence | Single path | User accepted recommendation: **`count + 1` for add, refresh and remove; drop the `== 0` test in `cl_gt_build` and `cl_boopsi_attach`; a partial build frees its chain and clears the item pointers; the A600 capture asserts the fourth gadget's frame** | ✅ Resolved |
| 9 | Data & state | #71: expected lines and red-capable evidence | Single path | User accepted recommendation: **delete both `RemResource` calls; a probe calls `cardPresent` twice; the demo's expected status becomes the observed value after checking the card-detect bit is clear** | ✅ Resolved |
| 10 | Technical | #72: how the servers return with Z set | 3-word stub / per-compiler asm / C + disassembly test | User chose **Fixed 3-word stub**: `jsr (a1); moveq #0,d0; rts` (`4E91 7000 4E75`) as const data, `is_Data` = the C dispatch function, casts through `ULONG` | ✅ Resolved |
| 11 | Behavioral | #72: PORTS "handled" result | Single path | User accepted recommendation: **always "not handled" (Z set); docs say the handler runs on every level-2 interrupt and must be cheap** | ✅ Resolved |
| 12 | Integration | #72: target evidence | Single path | User accepted recommendation: **test-only C fixture with priority −10 VERTB and PORTS counter servers while a Clorraine handler with a non-zero increment runs; A500/KS1.3 (`sdk-a500-fault-cleanup`) and A1200/KS3.1 (`sdk-a1200-addons`)** | ✅ Resolved |
| 13 | Scope / Non-functional | #77: where `WaitBlit` goes | Producer side + capture / consumer side | User chose **After layer ops + capture**: `WaitBlit` at the end of `layerFill`, `layerClear`, `layerText`, and at the start of the screen capture | ✅ Resolved |
| 14 | Feature gap / UX | #78: menu layout rules | Measured / fixed constants | User chose **Measure from the screen font**: running `TextLength` + padding for headers; items at index × (font height + 2); per-menu widest label plus a command-key column when any item has a key, recomputed on each add; `addMenu` returns −1 past the screen width; V33 calls only | ✅ Resolved |
| 15 | Integration | #78/#79: target evidence | Host-window crops / impl pins only | User chose **Host-window crops** in `sdk-a500-gui` (right button held with `xdotool`; open-menu crop and pointer crop vs new goldens checked against the layout rules first) | ✅ Resolved |
| 16 | Technical / Naming | #79: pointer image layout and term | Single path | User accepted recommendation: **72 bytes: two zero control words, 16 rows, two zero terminator words; template copied to word 2; called the "arrow pointer"** | ✅ Resolved |
| 17 | Behavioral / Integration | 003: lock ownership, restore, evidence | Single path | User accepted recommendation: **keep the original lock and never unlock it; unlock only shim-made locks; restore through the exit registry on normal exit, fault and Ctrl-C; the fault-cleanup walker records the shell's current directory around a normal, a fault and a break probe** | ✅ Resolved |
| 18 | Stakeholder (spec) / Edge | 014: chip memory below V36 | Chip bounce / reject / document | User chose **Chip bounce below V36**: when exec < V36 and `TypeOfMem` is not chip, `deviceDoIO` copies through a temporary chip buffer both ways, freed before a Ctrl-C exit; `deviceSetBuffer` allocates chip below V36; ruling: the spec wording holds (data ends in the caller's buffer); evidence: A500 exec gate with slow RAM and a bootblock content check | ✅ Resolved |
| 19 | Behavioral | 019h: sprite channel at screen close | Blank at screen close / blank in destroy only | User chose **Blank at screen close**: blank image, `WaitTOF`, `FreeSprite` in the close hook; later calls on the sprite are no-ops; destroy waits a frame before freeing; walker's sprite check on target | ⏭ Superseded by AR-30 |
| 20 | Edge case | 019k: NV padding | Single path | User accepted recommendation: **zero-padded copy of units × 10 bytes when `len % 10 ≠ 0`; `len 0` unchanged; probe on A600/KS3.1 reads the pad back as zeros** | ✅ Resolved |
| 21 | Behavioral | 019l: semaphore freed while owned | Single path | User accepted recommendation: **keep the caller contract; `MEMF_PUBLIC` for cross-task objects; impl pins only** | ✅ Resolved |
| 22 | Technical | 011: FIB allocation | Single path | User accepted recommendation: **`AllocMem` on every version; impl test asserts no stack FIB** | ✅ Resolved |
| 23 | Non-functional | Kickstart availability of new calls | Single path | User accepted recommendation: **every V36+/V39 call added sits behind a runtime version check, asserted by a test** | ✅ Resolved |
| 24 | Non-functional | Size and cycle acceptance | Single path | User accepted recommendation: **record release `.text` deltas of the demos using the changed APIs (precedent)** | ✅ Resolved |
| 25 | Process | Reviewers and verify commands | Single path | User accepted recommendation: **correctness-reviewer + amiga-platform-reviewer every phase; memory-safety-auditor on graphics, DOS/devices and clipboard phases; task verify `make check`; gate `make verify`** | ✅ Resolved |
| 26 | Process | Phase order | Single path | User accepted recommendation: **1 exec/services, 2 graphics, 3 Intuition, 4 DOS/devices, 5 clipboard, 6 closeout** | ✅ Resolved |
| 27 | UX / Docs | Docs sweep and spec text | Single path | User accepted recommendation: **known limitations (docs + site), registry rows, stdlib docs, AGENTS.md A600 wording; no spec text change (AR-4, AR-5, AR-18 are rulings)**. **Amended at preflight:** the owner ruled one spec table cell (AR-5 amendment, PF-008); the docs land in each phase's commit, and the sweep covers every AGENTS.md gate row, gate comment, and site page the plan makes stale (PF-006, PF-016, delegated) | ✅ Resolved (amended) |
| 28 | Naming | Probe location, names, line format | Single path | User accepted recommendation: **`examples/robustness/protocol/`, `<tag>: ok …` lines, `compiler/tests/amiga_protocol_{spec,impl}_test.rs`** | ✅ Resolved |
| 29 | Scope | 003 under a Workbench launch has no gate | Known-limitations row / new probe | User accepted recommendation: **known-limitations row, no new probe** | ✅ Resolved |
| 30 | Behavioral (authoring) | AR-19 vs the stdlib promise that a detached sprite may outlive its screen; `spriteDetach` leaves the channel live too | Blank, keep channel / keep AR-19 | User chose **Blank, keep channel**: screen close and `spriteDetach` blank the channel on that viewport and `WaitTOF`, then clear the screen link; the channel stays reserved (re-attach allowed); `freeSprite` waits a frame before freeing the chip image. Supersedes AR-19's "FreeSprite at close; later calls no-ops" | ✅ Resolved |
| 31 | Integration (authoring) | AR-12: on an A500 the CIA-A server above ours claims CIA-A interrupts, so a PORTS counter may never see a call; PORTS red evidence may be impossible | Assert m ≥ n, red where n > 0 / VERTB only | User chose **Assert m ≥ n, red if n > 0**: the Clorraine PORTS handler counts its calls (n), the priority −10 fixture server counts (m); both machines assert m ≥ n and print n; a leg with n > 0 in the red run is PORTS red evidence; if n is 0 on both, PORTS rests on the shared stub's VERTB proof plus an impl pin, recorded in 07 | ✅ Resolved |
| 32 | Edge case (authoring) | #78: an item box that would extend past the screen (64-byte labels; many items) | Reject the item / clamp the width | User chose **Reject the item**: `addMenuItem`/`addMenuItemKey` return false and leave the menu unchanged when header `LeftEdge` + item width > screen width, or item `TopEdge` + height > screen height − bar height − 1; docs say so | ✅ Resolved |
| 33 | Technical (runtime) | The A500 fault-cleanup gate writes every probe to a copy of the Workbench 1.3.5 HDF, which has 25 KB free; the plan's new fixture and probes (about 280 KB over Phases 1–4) do not fit | Delete unused applications from the disposable copy / put the probes on the DF1 capture disk | Authority: AI — delegated by --auto-design (see the AR-33 note) — **the gate deletes six applications no probe uses from its HDF copy** | ✅ Resolved |
| 34 | Technical (runtime) | ST-5's probe printed an impossible count: on A600/KS3.1, nonvolatile.library 40 `DeleteNV` returns with D2 changed (`0xFFFFFFFE`), so `deleteNonvolatile` corrupts a caller's register local | Register barrier in `cl_nv_delete` / change the probe so nothing is live across the call | Authority: AI — delegated by --auto-design (see the AR-34 note) — **`cl_nv_delete` names D2 as clobbered right after the call, so GCC saves and restores it** | ✅ Resolved |
| 35 | Technical (runtime) | The GUI crops of 03-06 assume the 640x256 `--crop=1` window shows the menu bar and that Intuition's Amiga+cursor and Amiga+Alt keys drive the pointer; on FS-UAE/KS1.3 neither held | Pin a 640x512 window with `--zoom=640x512` and drive the pointer with host mouse motion under `--initial-input-grab=1` (the plan's named fallback) / stop for an owner ruling | Authority: AI — delegated by --auto-design (see the AR-35 note) — **640x512 window and zoom; host mouse with input grab; 16-unit steps** | ✅ Resolved |
| 36 | Technical (runtime) | ST-13's expected numbers (headers 48 wide, items 10 apart, width 80) assume topaz 8, but the GUI gate boots a bare ADF with no `system-configuration`, so the screen font is Kickstart 1.3's default topaz 9 (10 px wide, 9 high) | Evaluate the same rules for the observed font / change the gate's boot disk to set topaz 8 | Authority: AI — delegated by --auto-design (see the AR-36 note) — **the rule check uses the gate's actual screen font: headers 60 wide, Help at 60, items 11 apart, item width 96** | ✅ Resolved |

## Coverage Map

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

### Resolution Notes

**AR-1:** In scope, with the current locations at HEAD `c9136c3a`:
- #67 `clipboardWrite` writes raw bytes that the 2.0+/3.1 clipboard device discards or pads
  (`compiler/runtime/shim_hosted_amiga_optional_services.c:793-826`).
- #69 the 2.0+ branch of `cl_screen_save_native` reads `ColorTable` as byte triples
  (`compiler/runtime/shim_hosted_amiga.c:3112-3136`).
- #70 `cl_gt_build`/`cl_gt_free` pass `count` where the chain has `count + 1` gadgets, and treat
  `AddGList == 0` as failure (`shim_hosted_amiga_optional_ui.c:237-272`, `:579-582`).
- #71 `cardPresent`/`cardStatus` call `RemResource` (`shim_hosted_amiga_20.c:429-456`).
- #72 the VBlank and PORTS servers are `void` functions that return the handler's condition codes
  (`shim_hosted_amiga.c:926-996`).
- #77 `layerFill`/`layerClear`/`layerText` return without `WaitBlit` (`shim_hosted_amiga.c:7177-7219`).
- #78 menu headers all get `LeftEdge` 0 and items never get `TopEdge` (`shim_hosted_amiga.c:2710-2880`).
- #79 the pointer image has no control words or terminator (`shim_hosted_amiga.c:1747`, `:2995-3032`).
- 003 `setCurrentDir` unlocks the launcher's directory lock and never restores it (`:756-773`).
- 011 three DOS helpers keep a `FileInfoBlock` on the stack (`:621`, `:779`, `:805`).
- 014 device buffers and caller slices are not chip memory on the 1.3 profile (`:4264`, `:4321-4325`).
- 019h the sprite channel is not blanked when its screen closes, and the chip image is freed while
  a copper list may still point at it (`:5621-5765`).
- 019k `cl_nv_store` rounds the length up so `StoreNV` reads past the caller's slice
  (`shim_hosted_amiga_optional_services.c:1236-1237`).
- 019l a semaphore can be freed while owned or waited on; cross-task objects use `MEMF_ANY`
  (`shim_hosted_amiga_optional.c:43-65`; `shim_hosted_amiga_optional_services.c:34`, `:83`, `:467`, `:472`).

**AR-4:** The spec test program in `compiler/tests/amiga_optional_spec_test.rs:690-697` that writes
raw `"clip"` is build-only (`cross_build`), so it is not a runtime oracle and stays unchanged.
`examples/amiga/optional-services.clo:160-174` changes to an FTXT clip. **Corrected at preflight
(PF-001, delegated):** `clip-raw.clo` is the only probe that reads the empty unit and then writes
(the hold-off guard); `clip-iff` reads only after its own writes. So `clip-raw` keeps its line
`clipraw: ok w2 true`: a refused first raw write no longer ends it, and its second write becomes
the 24-byte FTXT clip, so the write after the empty-unit read still reaches the device. #67's red
evidence is `clip-reject`'s `w1`.

**AR-10:** Exec calls a server with A1 = `is_Data`, A5 = `is_Code`; D0, D1, A0, A1, A5, A6 are
scratch. The stub calls the C dispatch through A1, then `moveq #0,d0` sets Z before `rts`.

**AR-18:** On a break, `cl_wait_io_or_break` aborts and collects the request before
`cl_break_exit`; the bounce buffer is freed between those steps (or tracked by the exit registry).
**Preflight notes (PF-011, PF-021, delegated):**
- **Evidence gate.** The evidence runs on `sdk-a500-fault-cleanup` (probe `chip-io`), not on
  the exec gate: that gate's DF1 holds a disk formatted by `xdftool`, whose bootblock starts
  `DOS`. `sdk-a500-exec` stays an unchanged guard (ST-20).
- **Memory map.** The FS-UAE A500 already has 512 KB slow RAM; `--slow-memory=512` pins that
  default.
- **Break path.** `cl_device_close` frees the bounce after the request is reaped.

**AR-36 (runtime, delegated):**
- Authority: AI — delegated by --auto-design
- Eligibility: testing strategy (an oracle's environment assumption). FR-8's rule ("laid out from
  the screen font") is unchanged; only the font-derived numbers differ.
- Objective: ST-13 checks the layout rule on the gate as it runs.
- Decision: the rule check uses the GUI gate's screen font, the 1.3 ROM default topaz 9
  (TxWidth 10, TxHeight 9). That gives `File` 0..59 and `Help` from 60 (each `TextLength` + 2 ×
  10), items 11 apart, and item width `max(50, 40) + 20 + (16 + 10) = 96`; the command characters
  are drawn whole. `menu-limits` (ST-15) runs on the Workbench 1.3.5 HDF, whose
  `system-configuration` selects topaz 8, and keeps its literal `menus 8`.
- Evidence: the bar title `Clorraine` in the committed `a500-gui.png` is 10 px per character,
  and the green crops agree:
  - the `File` highlight spans screen x 1..60 and the `Help` highlight 61..120;
  - the command-key images sit on rows 15–20 and 26–31;
  - the menu box is about 100 px wide (96 plus 2 × `MenuHBorder`);
  - nothing of the pointer shows below row 15.
- Rejected alternative: give the GUI boot disk a `system-configuration` with topaz 8 (it changes
  the existing native golden's title-bar font and adds licensed-media handling to a bare-ADF
  gate).
- Strongest counterargument: the oracle numbers in 07 were written for topaz 8; restating them is
  only valid because the rule, not the number, is the requirement (FR-8).
- Confidence: High.
- Policy version: 1 · Root invocation ID: ad-ex-asp-5c2e91a7
- Reopen triggers: the GUI gate boots with a different default font.
- Also found: the item labels are invisible because their pen equals the menu box's pen
  (pre-existing; outside FR-8). Filed as issue #142 and recorded as a known limitation.

**AR-35 (runtime, delegated):**
- Authority: AI — delegated by --auto-design
- Eligibility: testing strategy (gate mechanics). It is within AR-15's recorded fallback (host
  mouse with an input grab); no product behaviour or scope change.
- Objective: reproducible host-window crops of the pointer and both menus on `sdk-a500-gui`.
- Decision:
  - The GUI gate's FS-UAE window becomes 640x512 with `--zoom=640x512`, so screen (x, y) is host
    (2x, 2y) with no offset, and gains `--initial-input-grab=1`.
  - After the About leg the gate homes the pointer with twelve `mousemove_relative -200 -200`,
    crops the pointer (32x40+0+0), and holds button 3.
  - It moves right in 16-unit steps (4 screen pixels each): 4 steps to x 16 for `File`, then 12
    more to x 64 for `Help`. It crops 320x100+0+0 each time, then releases over the bar.
  - The native CSCR compare is unaffected by the window.
- Evidence (exploratory runs, uncommitted scripts):
  - `--crop=1` at 640x256 showed the screen only from about line 57, and an 800x300 window
    without crop kept the aspect ratio and cut the top too.
  - Left Amiga + Shift + cursor and single Amiga+cursor taps did not move the pointer
    measurably. Menu, Super_L, and Super_R with Alt_R or Alt_L never opened the menu bar; the
    `Alt_R` keysym exists in the Xvfb keymap.
  - With the grab, relative motion moved the pointer linearly (16 units → 4 screen pixels), and
    button 3 opened the menu bar.
  - Feasibility: two full `CAPTURE_GOLDEN=1` runs gave identical pointer and menu crops (AE 0);
    the pre-fix crops show `Help` drawn over `File` at x 0 and stray pointer pixels below the
    arrow.
- Rejected alternatives: keep the keyboard controls (they did not reach Intuition); a native
  CSCR capture while a menu is open (needs a change to the demo; the pointer is a sprite and is
  not in the bitmap).
- Strongest counterargument: host mouse motion depends on FS-UAE's mouse scaling; a changed
  FS-UAE build could move the targets. The two-in-a-row retake, the window-size check, and the
  goldens catch that as a failure, not a false pass.
- Confidence: High — would change if a repeat run's crops differ.
- Hardening: two identical feasibility runs; no challenger (test-only, reversible).
- Policy version: 1 · Root invocation ID: ad-ex-asp-5c2e91a7
- Reopen triggers: a crop that does not settle, or golden drift with no runtime change.

**AR-34 (runtime, delegated):**
- Authority: AI — delegated by --auto-design
- Eligibility: necessary correction (failure design inside an in-scope wrapper); the `nv-pad`
  probe is the plan's own evidence for the NV store, and a safe program calling
  `deleteNonvolatile` had a local silently changed. No spec, API, or scope change.
- Objective: ST-5 passes truthfully, and no NV call changes a caller's registers.
- Decision: `cl_nv_delete` stores the result, then runs `__asm volatile ("" : : : "d2")` under
  `__GNUC__`, so no value live across the call sits in D2 and GCC saves and restores it.
- Evidence: the green run printed `pad 4294967294` and the red `pad 5` (−2 + 7). The release
  disassembly kept the count in D2 across `cl_nv_delete`, which tail-calls the libamiga glue;
  the glue is correct. A test-only register probe on A600/KS3.1 (D2–D7 and A4 set to markers
  around each vector) showed `StoreNV`, `GetCopyNV`, and `FreeNVData` clean and `DeleteNV`
  returning with D2 = `fffffffe`. With the barrier: `nvpad: ok size 30 pad 0`.
- Rejected alternatives: change the probe so no value is live across the call (hides a real
  corruption of user locals); a hand-assembled save stub like the interrupt stub (more code for
  one register; GCC is the compiler that runs on target).
- Strongest counterargument: vbcc builds keep the corruption. vbcc output is built, never run
  (a recorded limitation); the gap is stated in the known limitations.
- Confidence: High — would change if another NV vector or Kickstart version clobbers more
  registers.
- Hardening: target measurement above; no challenger (local, reversible).
- Policy version: 1 · Root invocation ID: ad-ex-asp-5c2e91a7
- Reopen triggers: a register probe shows another NV call changing D2–D7 or A2–A6.
- Also found: `nv-pad` first used `[0xAA; 30]` and `[0; 32]`, which spec §8 reads as a one-element
  prefix plus a fill of 30 / 32. The probe now uses `[; 0xAA]` and `[; 0]`, as ST-5 describes; the
  clean red run with the delete fix in place printed `pad 7`.

**AR-33 (runtime, delegated):**
- Authority: AI — delegated by --auto-design
- Eligibility: testing strategy (gate mechanics); no product behaviour, scope, or spec change.
- Objective: the A500 fault-cleanup gate runs every probe the plan adds from `SYS:fc/`.
- Decision: the gate's HDF commands first delete `AmigaBASIC`, `PCUtil/PCCopy`,
  `PCUtil/PCFormat`, `Tools/MEmacs`, `Tools/IconEd` and `Utilities/Notepad` from its disposable
  copy (about 340 KB). No probe, the walker, or the startup-sequence uses them.
- Evidence: the first red run stopped at `xdftool` with exit 3; `xdftool info` on the gate's
  copy showed 50 free blocks (25 KB); after the deletes, 1288 blocks (644 KB) are free before
  the probes are written.
- Rejected alternatives: probes on the DF1 capture ADF (changes every probe's load path; `chip-io`
  reads that disk and the host greps it raw for markers); a larger HDF (needs re-partitioning the
  licensed image).
- Strongest counterargument: the boot volume differs from the shipped Workbench 1.3.5 layout;
  only applications that are never loaded are removed, so the system state the walker reads is
  unchanged.
- Confidence: High — would change if a later probe needs one of the deleted programs.
- Hardening: no challenger (reversible, test-only).
- Policy version: 1 · Root invocation ID: ad-ex-asp-5c2e91a7
- Reopen triggers: the HDF runs out of space again, or a probe needs a deleted program.

**AR-12, AR-31 (preflight, PF-004, delegated):**
- **Synchronous run.** The fixture runs the probe itself (`Execute`), then removes its servers,
  then prints, so the walker never sees its servers.
- **Exact counts.** Its −10 servers count, inside the server, the calls made while the
  Clorraine node is on the list. With the fix, VERTB calls equal the probe's ticks and PORTS
  calls equal its port count.
- **Intermediate nodes.** Nodes between the two on a list are printed. The PORTS equality is
  asserted only when none lies between, with AR-31's VERTB fallback.

**AR-13 (preflight, PF-032):** The other layer operations (`MoveLayer`, `SizeLayer`,
`CreateUpfrontLayer`, `DeleteLayer`) also return without `WaitBlit`. They are outside #77's three
helpers and AR-1, so they are recorded as a known limitation and filed as issue #141.

**AR-15 (preflight, PF-005, delegated):**
- **Input.** The pointer is moved and the menu button held through Intuition's keyboard
  controls (Amiga + cursor keys; Right Amiga + Right Alt), after the About leg.
- **Stability.** Crops are retaken until two in a row match.
- **Feasibility run.** Two identical runs must come first. If neither keyboard control nor host
  mouse with an input grab gives that, the owner rules.

**AR-32 (preflight, PF-030, PF-037, delegated):** The refusal measures the drawn menu box, not
the raw select boxes. An item is refused when
`BarHBorder + LeftEdge + menu width + 2 * MenuHBorder > screen->Width`, or when
`TopEdge + Height + 2 * MenuVBorder > screen->Height - (BarHeight + 1)`. The command-key column
includes the widest command character. `addMenu` keeps the select-box rule measured from the bar
origin, so a header may end clipped within `BarHBorder` of the edge (cosmetic), and ST-15 does not
depend on that value.

**AR-23 (preflight, PF-002, delegated):** `GetRGB32` is not declared by the NDK 1.3 headers the
`hosted-amiga-13` build uses. The shim declares it under `#ifndef GetRGB32` with the exact
NDK 3.x prototype, as it does for `LockPubScreen`, and the AR-23 pin checks the guard.
