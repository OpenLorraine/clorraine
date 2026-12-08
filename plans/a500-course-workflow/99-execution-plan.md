# Task T-09.6: A500 course workflow (#99, #100)

> **Type**: Task (lightweight) · **CodeOps Artifact Schema**: 1
> **Progress**: 6/6 tasks (100%)
> **Reasoning**: high — public driver options, a spec addition, and two emulator recipes
> **Release**: v1.5.0 milestone (Committed); B1 — driver, runtime shim, stdlib, VS Code extension, docs

## Objective

Give the classic course an installed A500 edit-and-run loop (#100) and the
Workbench course lab a real repaint and native resize path (#99).

**Smallest viable design** (owner rulings, 2026-12-08):

- **#100** — the machine follows the profile: `run --emulator -p hosted-amiga-13`
  boots FS-UAE's A500 (68000, OCS, PAL) with a Kickstart 1.3 ROM from
  `--kickstart13`, `CLORRAINE_KICKSTART13`, or `setup --kickstart13`; a missing
  ROM, a 512 KB ROM, a non-34.x plain ROM, or a wrong size is an actionable
  error before the build. Kickstart 1.3 has no `SystemTagList`, so the guest
  wrapper (built with the 1.3 runtime) raises the script's fail level and
  records the program's return code from the CLI around a script line that
  runs the program. The VS Code extension passes `clorraine.kickstart13.path`
  for the `hosted-amiga-13` profile.
- **#99** — `openWorkbenchWindowSizable` (spec appendix §8, owner ruling) opens a
  simple-refresh window with a sizing gadget; `EVENT_REFRESH` is delivered after
  `BeginRefresh` and the next event call (or close) ends the refresh;
  `EVENT_RESIZE` reports a native resize. Existing windows are unchanged.

## Tasks

- [x] 1.1 #100 driver, setup, and VS Code changes with spec cases ✅ fs_uae_spec_test 21/21 (A500 recipe, wrong-ROM errors), first_run_spec_test 13/13 (setup --kickstart13), driver suites green; a real run on the host's FS-UAE 3.2.35 with the licensed Kickstart 1.3 ROM printed the program's line, rc 0, private run removed; exit 5 and a runtime fault (exit 20) reported as guest failures; the emulator log shows KS 1.3 rev 34.5, CPU 68000 cycle-exact, chipset OCS, PAL 50 Hz, 512 KB chip
- [x] 1.2 #99 shim, stdlib, and spec rows ✅ spec check OK; kickstart13 and C-name checks green
- [x] 1.3 #99 A1200/KS3.1 gate: `wb-resize` probe + test-only `wb-resize-driver` fixture ✅ `make sdk-a1200-workbench`: `wbresize: ok bad true refreshed true resized true painted true dw 100 dh 40`, `wbdriver: ok found 1 covered 1 drawn 1 widened 1`
- [x] 1.4 Docs: Linux and Windows CLI guides, CHANGELOG, VS Code README, AGENTS.md gate rows ✅
- [x] 2.1 Review (correctness + amiga-platform), gate (`make gate`, selects `verify`) ✅ three review rounds, no open critical/major; `make verify` passed on d841b553; on 7e55eb5f `make check`, `make site-check`, and `sdk-a1200-workbench` twice (one #242 stall recovered by the retry)
- [x] 2.2 Close #99 and #100; the course-side rerun (ST-38 and the lesson) needs a released installer and stays with the course ✅ closed 2026-12-08

**Verify**: `make gate BASE=<task baseline tree>`

## Owner rulings (2026-12-08)

- **#100** — `-p hosted-amiga-13` emulator runs boot an A500 with a Kickstart 1.3 ROM from `--kickstart13`, `CLORRAINE_KICKSTART13`, or `setup --kickstart13`; `-p hosted-amiga` keeps the A1200.
- **#99** — `openWorkbenchWindowSizable` and `EVENT_REFRESH` / `EVENT_RESIZE` (§8). Amended the same day: `EVENT_REFRESH` is acknowledged by the runtime (`BeginRefresh` + `EndRefresh`) before delivery and means "redraw the window's contents", because a `BeginRefresh` left in effect locks the screen's layers while program code runs.

## Final review (60d8eaad..d84c2883)

| Finding | Severity | Disposition |
|---|---|---|
| Platform SR-001 / correctness RV-005: refresh lock held across user code | major | Fixed under the amended ruling. SR-005: the GadTools loop keeps acknowledging every refresh itself and never delivers `EVENT_REFRESH` (delivering it invited a full redraw that wipes the gadgets, re-review SR-009); documented in the known limitations |
| Platform SR-004 / correctness RV-004: stale emulator docs, no #99 limitation | major | Fixed: known limitations (guest media, emulator runs, sizable windows), site emulator, CLI reference, status, quick start, known-limitations summary, `--help` |
| Correctness RV-001: VS Code `PathSetting` lacked `kickstart13.path` | major | Fixed; `tsc --noEmit` clean |
| Platform SR-006: 2.0+ evidence on a 1.3 core row | minor | New registry row SDK-INT-010 (2.0, proven on 3.1 only) |
| Correctness RV-008: A500 version check reopened the ROM by path | minor | Reads the validated handle |
| Correctness RV-009: CHANGELOG omitted the breaking part | minor | Added |
| Correctness RV-010: fixture error paths leaked | minor | Fixed in both fixtures |
| Platform Q1/Q2: A500 slow RAM; encrypted ROM version unchecked | question | Documented in the known limitations |

## Re-review (b5875ba5)

| Finding | Severity | Disposition |
|---|---|---|
| SR-007: the A500 header read moved the ROM handle's offset, so a copied ROM (path ending in a space) lost its first 16 bytes | major | Fixed: the check rewinds the handle and the copy seeks to 0; spec case `a_copied_kickstart_13_rom_is_the_whole_image` (fails without the fix) |
| SR-008: `dt-order` could not see a leaked screen | minor | The A1200 gate runs the test-only walker before and after `dt-order` and requires equal screen and window counts |
| SR-009: GadTools refresh delivery invited a redraw that wipes gadgets | minor | GadTools delivery reverted; documented |
| SR-010: §14.8 understated the lifetime rule | minor | Amended under the owner's ruling of 2026-12-08 |
| SR-011: a failed re-layout left the previous screen untracked | minor | A failed layout releases the picture |
| SR-012: SDK-INT-010 in a core bundle | minor | Moved to `8-workbench` (advanced, 2.0) |

## Second re-review (44c5c19b) and gate

- No blocking findings; SR-007, SR-008, SR-011, SR-012 resolved. Minors fixed: the GadTools test now also asserts the loop never names `CL_EVENT_REFRESH` or `sizable` (it passed on the old body); the known limitations say a failed layout releases the picture; the walker's descriptions name its A1200 use.
- `make gate BASE=b5875ba5` failed in `sdk-a1200-workbench` with "the run did not finish": the driver's report was in, the resize probe's was not; the probe reports about three emulated seconds after the resize, past the 90-second wall-clock bound on the loaded host. The bound is now 180 seconds (the loop still ends as soon as every report is in).
- Pre-existing gate-selector gap filed as #241.
- The 180-second bound did not help: `make verify` failed the same way again. Diagnosis (alone runs of `sdk-a1200-workbench`): the probe stops before closing its window when the boot shell ends right after the driver (seen with the original probe inside `verify`, and alone twice when the probe polled `pathInfo`); with the shell kept alive until the probe closes its window, it passed five of five. The gate now runs `wb-resize-driver trace` after the driver, which waits for the probe and records its task state; the probe's loop is bounded by steps and prints a detail line the gate shows on mismatch. Root cause unknown: #242 (on the board, B1 Candidate), with a known-limitations entry.
- Platform review of 50a60ec2/d841b553: no critical or major findings; the four minors are fixed (the trace waits until the probe's task is gone; the probe ends after 1000 idle ticks without a resize, so a lost resize reports `resized false`; the #242 wording; the gate checks for `import` and names the screenshot only when written).
- The next standalone run stalled with the boot shell alive, which refuted the "shell ends" correlation. Decisive experiment: a plain C twin of the probe (no Clorraine runtime) through the same harness, alternating with the Clorraine probe, six rounds each: each stalled once (C: a `Delay` that never returned, window open; Clorraine: task `READY` after `SIGF_INTUITION` for two minutes while the trace task kept running). The stall is in the emulated system or harness, not in Clorraine (evidence and source on #242). The gate now retries a run that does not finish once, in a fresh emulator, keeping the first attempt under `build/amiga-sdk/a1200-workbench-attempt1`.

