# Task T-09.3: v1.5.0 small fixes (#138, #154, #144, #214, #152)

> **Type**: Task (lightweight) · **CodeOps Artifact Schema**: 1
> **Progress**: 11/11 tasks (100%)
> **Reasoning**: medium — five bounded fixes, each with its own regression check
> **Release**: v1.5.0 milestone (Committed); B1 gate rule — no `codegen/`, `ir/`, or `own/` move/drop/lowering change

## Objective

Close the five small B1 items in the v1.5.0 milestone, each with a regression check
that fails without the fix and a known-limitations update.

**Smallest viable design:**

- **#138** — the `text` intrinsic reached through an `ffi` block named `text` applies the
  profile's availability rule: on `freestanding` it reports
  `E11200 'text' is not available on profile 'freestanding'` (spec 14 template, spec 15
  PR-3), as the `std.fmt.text` path and a template placeholder already do. Host behavior
  (pinned by ST-48) is unchanged. Sema only.
- **#154** — the Linux host release/size flags are chosen by probing the linker once
  (`-Wl,--gc-sections` accepted) instead of by OS; a rejected probe falls back to the
  existing `-O2`-only flags. Driver only.
- **#144** — the nix13 leg's header limit becomes a documented contract plus a source
  check that the shared shim uses no V36+ structure field, flag, or constant outside its
  2.0+ guards (V34 headers are licensed NDK content the image cannot ship).
- **#214** — recapture `site/public/screenshots/gui31-showcase.png` from an A1200/KS3.1
  Workbench run of `gui-showcase` with the fixed shim.
- **#152** — on Windows, Ctrl+C during `run --emulator` stops FS-UAE and removes the
  temporary folder, as a normal end does.

## Tasks

- [x] 1.1 #138 spec test: `text(7)` through `ffi text { … }` on freestanding reports exactly one `E11200 'text' is not available on profile 'freestanding'` (red) ✅ red on base: exit 0
- [x] 1.2 #138 fix in `compiler/src/sema/call.rs`; the test is green; ST-48 (host) stays green ✅ freestanding suite 18/18, ST-48 green; std.fmt import and path spellings still report once
- [x] 2.1 #154 driver test: a host compiler whose linker rejects `--gc-sections` gets the fallback flags (red) ✅ red: `ld: unknown option: --gc-sections`
- [x] 2.2 #154 probe in `compiler/src/clorraine/toolchain.rs`; test green; docs §14 row narrowed or removed ✅ probe in `build::compile`; driver lib 70/70, driver spec 22/22; GNU `cc` keeps the full line (logged); §14 row removed
- [x] 3.1 #144 source check: the shared hosted-amiga shim names no V36+ field, flag, or constant outside its 2.0+ guards (test fails on a seeded violation) ✅ `kickstart13_shim_impl_test.rs` 4/4: reviewed uses LockPubScreen/UnlockPubScreen/GetRGB32 with their guards; seeded `WFLG_NEWLOOKMENUS` caught; all 347 bodies scanned
- [x] 3.2 #144 docs: known-limitations states the nix13 leg checks prototypes only and names the source check ✅ §22 rewritten as a design limit naming the check; site summary updated
- [x] 4.1 #214 recapture `gui31-showcase.png` from the A1200/KS3.1 Workbench run; inspect it for the stray labels ✅ the program's native `gui31.cscr` from an A1200/KS3.1 ROM-Workbench boot (release build), `cscr2png.py --scale 2` → 1280x512, default palette; no label left of the text and string gadgets
- [x] 5.1 #152 reproduce on winbox; implement console-control handling that stops FS-UAE and removes the folder ✅ the crate forbids unsafe, so no console handler: the driver starts itself as a guard (`__emulator-guard`) in a separate process group, holding a pipe; no `done` before EOF ⇒ kill FS-UAE, remove the run (only a `clorraine-emulator-*` dir directly in the temp folder). Linux spec case (SIGINT to the driver's group, emulator ignoring it) red on base (emulator outlives), green in 0.4 s
- [x] 5.2 #152 verify on winbox (desktop session); docs §17 and `docs/windows-cli.md` updated ✅ real CTRL_C_EVENT to the driver console, pinned rc24 + FS-UAE 3.2.35: base left `clorraine-emulator-7796-0`; head left 0 emulators and 0 folders; winbox restored (rc24 uninstalled, ProgramData and kit removed); docs rows removed
- [x] 6.1 Known limitations re-evaluated (both files); CHANGELOG Unreleased entries ✅ #138 and #152 rows removed, §14 #154 row removed and the release-programs row states the plain-line case, §22 rewritten (#144); CHANGELOG entries for #138, #152, #154
- [x] 6.2 Gate (`make gate BASE=<task baseline>`), review per AGENTS.md dispatch, close the five issues ✅ `make gate BASE=ddca0a5d` → check + ubsan + site-check passed on `cbd1874f`; after the review fixes the combined gate (asan 46 suites, full `verify`, site-check) passed on `3ee533c1`; correctness review: 4 minors fixed

**Verify**: `make gate BASE=<task baseline tree>`; FS-UAE capture for #214; winbox run for #152

## Review

Correctness review of `8d568aa5~1..cbd1874f`: no critical or major findings; four minors, all fixed:

| ID | Severity | Area | Disposition |
|---|---|---|---|
| RV-B1-01 | MINOR | `build.rs` debug-probe test could not fail; no test for an accepted probe | fixed: the stand-in records its arguments before rejecting; new GNU-accepting case; ETXTBSY retry for the parallel stand-ins |
| RV-B1-02 | MINOR | guard armed after the emulator is reaped; freed-PID kill | fixed: the guard is released right after termination; Linux kills only a process running in the run folder, Windows filters `taskkill` by the emulator's image name |
| RV-B1-03 | MINOR | §14 release-programs row and CHANGELOG wording | fixed |
| RV-B1-04 | MINOR | #144 docs claimed more than the listed-name check | fixed: docs say "a listed 2.0+ name in a function body"; list extended with the reviewer's names and the `GT_` prefix |
