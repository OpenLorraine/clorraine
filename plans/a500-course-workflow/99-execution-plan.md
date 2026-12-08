# Task T-09.6: A500 course workflow (#99, #100)

> **Type**: Task (lightweight) · **CodeOps Artifact Schema**: 1
> **Progress**: 4/6 tasks (67%)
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
- [ ] 2.1 Review (correctness + amiga-platform), gate (`make gate`, selects `verify`)
- [ ] 2.2 Close #99 and #100; the course-side rerun (ST-38 and the lesson) needs a released installer and stays with the course

**Verify**: `make gate BASE=<task baseline tree>`
