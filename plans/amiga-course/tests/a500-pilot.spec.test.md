# A500 picture and sound pilot — manual acceptance

**Lesson:** 03. **Contracts:** [ST-01, ST-03, ST-07 and ST-37](../07-testing-strategy.md#specification-test-cases).
Use the [target lab](../03-02-target-labs.md#learner-setup-and-pilots) and
[publication rules](../03-01-lesson-delivery.md#review-and-publication).

## Run and record

- **Baseline (red):** Use released tools and the unchanged
  `examples/amiga/paddle.clo` seed at the recorded baseline revision.
  Use the manual boot route below. In each case, record the first absent or
  failing step, and record any observed baseline pass with its evidence.
  If the seed boots, that proves only that step. Do not invent lesson
  instructions, edits, diagnostics, or controls to get past a missing step.
- **Candidate (green):** An independent learner follows lesson 03 and its
  written prerequisites without author assistance. Test the exact source and
  assets from the lesson; repeat from the reachable immutable pin before
  publication. The shell procedure below is the baseline staging reference,
  not a substitute for missing learner instructions in the candidate.
- Record a separate result for each case and each ST-37 variant: date,
  reviewer role, candidate or baseline revision, step, expected and observed
  result, pass/fail/blocked, and evidence reference. For guest cases also
  record Linux distribution, architecture and glibc, release and installer
  digest, cross-toolchain archive pin, exact `xdftool` and FS-UAE builds and
  acquisition sources, guest model, CPU, chipset, chip/slow/fast RAM,
  Kickstart revision, video standard, build profile, source/asset revision
  and relative names, and SHA-256 of each variant's source inputs and staged
  executable. For site cases record build/deployment revision, Node, npm
  and browser versions, and tested page and payload URLs as applicable.
- Keep raw logs and captures local. Share only sanitized observations,
  relative paths, public links, hashes and cleared excerpts. Exclude
  credentials, private URLs and absolute paths, private captures and state,
  licensed files, and the locally staged binaries and floppies.

## Manual A500 setup and staging

1. Use a clean Linux x86_64 account with glibc 2.38 or newer, a terminal,
   `curl`, `sha256sum`, working desktop input and unmuted audio, a host
   FS-UAE (start with the documented 3.2.0+ floor), host `xdftool` from
   [amitools](https://amitools.readthedocs.io/en/latest/tools/xdftool.html),
   and a learner-owned, licensed, locally decrypted A500 Kickstart 1.3
   ROM. Qualify the actual FS-UAE and amitools versions during rehearsal;
   use those exact builds for replay. Use package metadata or the FS-UAE
   startup banner for its version and the installing package metadata for
   `xdftool` (for a Python install, use `python -m pip show amitools` in the
   very environment that supplies `xdftool`).
2. In Bash, make a fresh work directory in the clean account. Follow the
   [Linux CLI guide](../../../docs/linux-cli.md#install) for the v1.3.0 pin.
   Choose the pinned rc24 toolchain when prompted. Select build-only setup;
   the A1200 hello/runner and editor are not needed for this route.

   ```bash
   PILOT_DIR="$(mktemp -d "$HOME/a500-pilot.XXXXXXXX")"
   cd "$PILOT_DIR"
   uname -m
   getconf GNU_LIBC_VERSION
   release='https://github.com/OpenLorraine/clorraine/releases/download/v1.3.0'
   curl -fsSL "$release/install.sh" -o install.sh &&
     curl -fsSL "$release/SHA256SUMS" -o SHA256SUMS &&
     sha256sum -c SHA256SUMS --ignore-missing &&
     sh install.sh --no-emulator --no-hello --no-starter --no-vscode
   ```

   Stop if verification or install fails. Confirm that the manifest check
   reports `install.sh: OK` and record its digest and the release installed.
   With the default install locations:

   ```bash
   sha256sum install.sh
   export PATH="$HOME/.local/bin:$PATH"
   RC24="${XDG_DATA_HOME:-$HOME/.local/share}/clorraine/toolchains/rc24"
   command -v clorraine
   command -v xdftool
   command -v fs-uae
   clorraine --version
   clorraine setup --toolchain "$RC24"
   "$RC24/bin/m68k-amigaos-gcc" --version
   ```

   The toolchain must be AmigaPorts `m68k-amigaos-gcc` v16.2-rc24, with
   the archive pin in the [guide](../../../docs/linux-cli.md#requirements).
   Record any non-default install location locally and adjust setup
   accordingly. Missing tools, licensed ROM, or a failed setup must be
   reported at that step.
3. Put the unchanged input in `original/`, with the entry file named
   `paddle.clo` for this staging procedure. Preserve any relative source
   and asset dependencies. For the red seed, set `SEED_REV` to the recorded
   full Git commit containing the seed and fetch that revision:

   ```bash
   mkdir original
   curl -fsSL "https://raw.githubusercontent.com/OpenLorraine/clorraine/$SEED_REV/examples/amiga/paddle.clo" \
     -o original/paddle.clo
   ```

   If that baseline revision is local only, copy the unchanged blob with
   `git show "$SEED_REV:examples/amiga/paddle.clo"` from the baseline checkout
   into `original/paddle.clo`; this qualifies only preflight. For the
   independent publication rehearsal, obtain the actual lesson inputs by
   its public pin and follow its file layout and commands.
4. Use a new local ADF for each build. The default output below is for
   `paddle.clo`, as used in the [Paddle gate](../../../Makefile#L360);
   confirm the output of the released CLI. These are host commands, run
   from `$PILOT_DIR` in the same Bash terminal.

   ```bash
   build_stage() (
     set -e
     cd "$PILOT_DIR/$1"
     test ! -e paddle.adf
     clorraine build -p hosted-amiga-13 paddle.clo
     binary=build/clorraine/paddle/hosted-amiga-13/paddle
     test -s "$binary"
     printf 'DF0:paddle\n' > startup-sequence
     xdftool paddle.adf create + format PADDLE ofs
     xdftool paddle.adf write "$binary" paddle + protect paddle +re
     xdftool paddle.adf write startup-sequence startup-sequence
     xdftool paddle.adf makedir S + write startup-sequence S/startup-sequence
     xdftool paddle.adf boot install boot1x
     xdftool paddle.adf list
     xdftool paddle.adf type startup-sequence
     xdftool paddle.adf type S/startup-sequence
     xdftool paddle.adf read paddle staged-paddle
     cmp "$binary" staged-paddle
     sha256sum paddle.clo "$binary" paddle.adf
   )

   build_stage original
   ```

   Confirm both listed startup files contain the one command and `paddle`
   has read and execute protection bits enabled. Keep the ADF with its
   locally installed `boot1x` block private. Stop on any staging error.
5. Set `KS13_ROM` locally to the full path of the licensed decrypted ROM.
   Give FS-UAE an explicit local configuration so it does not take boot
   options from a default launcher profile. Use **A500, 68000, OCS,
   Kickstart 1.3, PAL, 512 KB chip RAM**. The command below also specifies
   512 KB slow RAM (the standard FS-UAE A500 preset) and no fast RAM.

   ```bash
   cat > "$PILOT_DIR/a500.fs-uae" <<'EOF'
   [fs-uae]
   end_config = 1
   amiga_model = A500
   cpu = 68000
   uae_chipset = ocs
   ntsc_mode = 0
   chip_memory = 512
   slow_memory = 512
   fast_memory = 0
   floppy_drive_count = 1
   EOF

   boot_paddle() {
     fs-uae "$PILOT_DIR/a500.fs-uae" \
       --kickstart-file="${KS13_ROM:?Set the local Kickstart 1.3 ROM path}" \
       --floppy-drive-0="$PILOT_DIR/$1/paddle.adf" \
       > "$PILOT_DIR/$1/fs-uae-$2.log" 2>&1
   }

   boot_paddle original baseline
   ```

   Verify the effective guest settings in the emulator configuration/log.
   Start fresh from DF0 at every cold boot, with no state restore, second
   boot medium or Workbench requirement. The A1200 installed runner, Docker
   Paddle gate and browser player cannot substitute for this guest run.

## ST-01 — original hit, learner edit, edited hit

1. Before playing, record the lesson's stated original visual detail and
   hit cue, the controls for making a hit, the exact two edits, and the
   expected visual and audible differences. In baseline mode, record
   observations separately from any missing lesson instructions.
2. Play the unchanged build just booted. Use the documented input to move
   the paddle into the ball's path. Record the original display detail,
   ball-to-paddle contact and rebound (or the documented visible hit
   indication at contact), and the cue heard at that contact. Use a short
   recording with synchronized screen and sound, or timestamped observations.
3. After observing the original, finish that guest run. Copy the original
   `paddle.clo` and any required relative source and assets to a new
   `edited/` directory, leaving the original build and ADF in place. Apply
   the two exact lesson edits there: one visible detail and one parameter
   or sample change that changes the sound at a paddle hit. Record the
   diff. From the same terminal:

   ```bash
   build_stage edited
   boot_paddle edited comparison
   ```

4. Verify the edited binary differs from the original and the edited guest
   actually displays the stated changed detail. Repeat the paddle movement
   and real hit on the same guest configuration. Record the cue at contact
   and the concrete difference from the original, such as pitch or duration.
   **Pass:** both differences are distinguishable in their respective runs,
   with each cue tied to a real hit. Boot sounds, sound without an observed
   collision, an API success value or a changed hash alone cannot pass.

## ST-03 — close during an active cue and relaunch in the same guest

1. Use the lesson's Clorraine instructions to make a separate `long/`
   variant with a deliberately sustained hit cue. Record the exact source
   change, duration and normal in-app exit input. Record the debugger
   version and exact breakpoints/trace steps or the bounded Clorraine
   diagnostic instructions used to observe the lifecycle. Bind observations
   to the same playback request and sample allocation, and keep the normal
   close behavior intact. If the long-cue, normal close or observation
   instructions are absent, record the first missing step.
2. Run `build_stage long` and `boot_paddle long control`. Cause one real
   paddle hit, avoid further paddle hits, and measure the uninterrupted cue
   from onset to natural end without closing during the cue. It must leave
   enough time to issue and observe a normal close on the checked run.
   Finish the control run separately. Start the same staged build with
   `boot_paddle long close`.
3. Cause a real hit in the checked run and confirm playback is active
   (hear the cue and observe active playback or its outstanding request).
   Use the normal guest app close input while it is still active and before
   the measured natural end. Record the ordered events on a common guest
   timeline or trace: cue active → normal close accepted → playback stops
   and completion or cancellation is collected → the same sample is
   released. Show where those observations come from in the course
   Clorraine source and guest trace or diagnostics. In particular, observe
   actual completion and release; a "stop requested" marker, successful API
   call, or subjective silence alone does not establish the order.
4. Keep the same emulator process, guest session and DF0 attached. If the
   guest returns to a working CLI prompt, type `DF0:paddle` and press Enter.
   Otherwise use the lesson's qualified in-guest relaunch instruction, or
   record that the local floppy route has no documented way to relaunch in
   the same session. Cause another real paddle hit and record that it plays
   normally. **Pass:** sound stopped on normal close with completion observed
   before sample release, and a second launch and hit worked in the same
   session. Emulator shutdown, reboot, Ctrl-C, or letting the first cue
   finish before close cannot stand in for the checked close or relaunch.

## ST-07 — discover lesson 03 and verify first-release status

1. Run `make site-check` at the candidate revision. Preview the resulting
   production build before release; on deployment, repeat the browser
   checks on the public site. To preview the build locally from the repo
   root, run `(cd site && npx --no-install vitepress preview --host 127.0.0.1)`;
   use the displayed URL with the site's configured base.
2. In a fresh browser session open the course index, find numbered lesson
   03, and follow its ready link. Follow all required prerequisite links
   and verify the setup required by the lesson is available to learners.
   Setup can be inline while lesson 02 is planned. Open the exact pinned
   source and assets from the lesson, confirm the public immutable commit
   or checksum-backed reference resolves, and match it to the rehearsal
   evidence. Inspect course index entries and lesson links for dead paths;
   planned numbers and titles must remain visible without dead lesson links.
3. For the first live lesson release, inspect the rendered course badge,
   HTML description and social metadata (`description`, `og:description`
   and any Twitter description), the Amiga sidebar label, homepage teaser
   and public roadmap. **Pass:** each surface reflects an available lesson
   and none presents the entire course as coming soon. Record the exact
   strings and destinations, lesson status, links checked, external
   response and pin, and whether this was the preview or deployed build.

## ST-37 — withhold broken learner routes and unqualified payloads

Use disposable local copies of the production candidate. First establish the
control: lesson 03's source route has passing evidence and its prerequisites
resolve; note any unrelated verified lesson that is eligible independently.
Use a fresh copy of the control for each row. Run the normal lesson
publication review against the changed candidate and inspect the proposed
publishable result, including a production build and browser preview as in
ST-07. Do not deploy the negative fixtures. A broken link being visible in
the initial test input, by itself, does not show that the review caught it.

| Variant | Change and exercise | Required result |
|---|---|---|
| Broken source pin | Keep every prerequisite valid. Change only the lesson's public source link to a nonexistent file at the pinned revision. Open the link and record the failure; compare it with the valid control. | Review catches the broken pin and keeps the affected learner route planned. The publishable index exposes no ready link to that route. |
| Missing prerequisite | Restore the valid source pin. Make one required setup step unavailable in the disposable candidate (remove a required page or the required inline setup); leave other requirements intact. Follow the learner route to the missing step. | Review catches the missing prerequisite and keeps the affected learner route planned even though source still resolves. There is no dead prerequisite link on the publishable route. |
| Unqualified payload | Keep the verified source and prerequisites intact. Independently offer a local disposable executable, ADF or browser state for which exact-byte clearance or required qualification is absent; repeat for each of those types the candidate actually proposes, including a hosted disk fallback if offered. Compare the proposed bytes and checksum to the per-payload clearance and target evidence. | The offending bytes stay unavailable: no download, player/state request or disk fallback can serve them, including by direct request to their proposed URL. A cleared, guest-labelled FS-UAE capture of the same exercise can replace only the blocked media presentation. The verified source route remains usable; a capture does not clear an executable, ADF or state or restore a missing prerequisite or source pin. |

For each variant, save the sanitized input change, the review decision,
resulting index/navigation state, direct URL or network check for withheld
bytes where applicable, and reference to any cleared replacement media.
An unrelated verified lesson remains eligible to publish in each variant;
verify that it remains available in the proposed output if one exists.
If none exists at the first-release checkpoint, record that this control is
pending rather than claiming an observed independent publication.

## Baseline evidence — 2026-11-29

This was the author's baseline run in a fresh HOME on Ubuntu 26.04.1 LTS,
Linux x86_64, glibc 2.43. The independent learner run is still pending.

| Input | Verified value |
|---|---|
| Released installer | v1.3.0, verified with the release `SHA256SUMS`; installer SHA-256 `fd50b736a2de6f9e70d3b68028be7f51e2e5c8e50517f9b2213446f18b88050b` |
| Installed CLI and toolchain | `clorraine 1.3.0`; fresh interactive install downloaded and configured AmigaDev `16.2-rc24`, matching the [archive pin](../../../docs/linux-cli.md#requirements) |
| Floppy tool and emulator | `xdftool` from PyPI amitools 0.10.0 in a Python virtual environment; Ubuntu FS-UAE package `3.2.35-2`, executable 3.2.35 |
| Effective guest | A500, 68000, OCS, licensed Kickstart 1.3 rev 34.5, PAL at 50 Hz, 512 KiB chip RAM, 512 KiB slow RAM, no fast RAM |
| Seed | [`examples/amiga/paddle.clo` at `d3f5cf84`](https://github.com/OpenLorraine/clorraine/blob/d3f5cf840eeefe4579bc40c31cbc2836400debfd/examples/amiga/paddle.clo), SHA-256 `23ab5c392299d00e2a0115c4dae8b7d75017c7039fe1605aa5b0e076df170469` |
| Built and staged program | `hosted-amiga-13` Hunk executable, SHA-256 `e1be714d45e7faa8428baf57fd14aae24951cee9abbf8a6889a78dc451fe959f`; extracted DF0 copy byte-identical |
| Local floppy | OFS `PADDLE`, local `boot1x`, both listed startup files contain `DF0:paddle`; SHA-256 `6f106102933202bef5a98842850489706301df75f5810b2abab927e47e285a3d` identifies this private run only |
| Site preview | Coming Soon baseline `a0ee3273`, built with Node 24.21.0 and npm 11.19.0 |

| Case | Baseline outcome |
|---|---|
| ST-01 | **Red.** The released tools built and staged the seed; a cold FS-UAE boot from DF0 reached the blue court, white paddle and orange ball. There were no lesson instructions for the two edits or their expected result. The successful boot does not establish cue-at-hit audio, the edit or the rebuild. |
| ST-03 | **Red.** The long-cue fixture and its normal close and lifecycle observation instructions were absent. Active teardown and same-session relaunch remain unproved. |
| ST-07 | **Red.** The production course index showed Coming Soon and the planned lesson title; no lesson 03 page or ready link was present. |
| ST-37, all variants | **Blocked at control.** There was no verified learner route to mutate. No negative payload or link ruling was exercised. |

The headless recording attempt with a file-only audio sink did not complete.
The successful boot used PulseAudio output on a private X display and
created an OpenAL context. It supplied visual boot evidence only.

## Draft route evidence — 2026-11-29

The lesson's staging commands built and wrote three local floppies without
compiler warnings. The author's run used the host, installer, toolchain
and guest in the baseline table above, with keyboard joystick on port 1.
The original draft source SHA-256 was
`1e4385700647aa04782e9339da71497cdd59df6dcf65f83467a03812b10cc605`.

| Build | Hunk executable SHA-256 |
|---|---|
| Original | `c6f072d0d8b9b008104488fe6005bd8c3741433ce9351cc9868e828c8c8e83bd` |
| Edited palette and period | `017418906a8d8a3f2a8cd8aed55c51d82b5cc30bd29cd618326cc120b20e2235` |
| Long cue | `f5e1267e428ac650a783cd8d0d59032b5cead1b821b6f0239b0ba58cbcb59573` |

The original draft cold-booted from DF0 and rendered a moving ball and
paddle inside the blue court. Right Ctrl returned to the AmigaDOS `1>`
prompt after `paddle: closed`. `DF0:paddle` returned to the court after
the floppy load, without resetting or changing the emulator process.
This run established the draft's build, boot, normal close and same-session
relaunch route. It did not compare the hit cues or exercise active teardown.

## Developer acceptance — 2026-11-29

The author's cold boots used the released installer and named FS-UAE
target above. All three variants built without warnings and used separate
locally staged OFS floppies. An isolated PulseAudio monitor was first
checked with a known 495 Hz tone. For the rally captures, floppy sounds
were muted, and the monitor received only the named emulator's output.

| Build | Source SHA-256 | Hunk SHA-256 |
|---|---|---|
| Original | `6786da51c9e20e8738baade588b28f6ca04819284c8703cffbc2939577b62cb7` | `40f38ef77fb4e00966334c2f532f35f6fb85a3fc5ebde3e93f6ffc1aa9d657e6` |
| Edited | `0775a2130052c564ad6c153fc6c115b13d7be378c279ad8d04abb37b821d4abb` | `b1c25674f18939fff6f0913eacfcba6e82dcdb6bc983b79afcd891a00d8155b2` |
| Long | `8e813e686e21ea07ab7923275276bec19e57e7f1424beeeea39853f0d350232a` | `00cd8f1eff2507698c3884aa6fa7729fb6b8f0c9010b8eeb62a6e4f3da49c703` |

| Case | Developer result |
|---|---|
| ST-01 | **Pass.** Keyboard steering and guest paddle returns were visible. The paddle changed from captured RGB `(255, 255, 255)` to `(68, 255, 153)`. Five original and four edited cues matched a sampled visible return within 0.40 s. Median pitch was 518.72 Hz originally and 259.11 Hz after editing period 428 to 856. Each run used the same guest. |
| ST-03 | **Pass.** The first uninterrupted long cue occupied about 7.96 s. In the checked run, the cue was active when Right Ctrl was pressed about 1.8 s after onset and ceased about 0.2 s later. After `paddle: closed` and the `1>` prompt, `DF0:paddle` relaunched in the same guest and a second hit emitted a tone. A separate trace of that same Hunk proved completion before release, as detailed below. |
| ST-07 / ST-37 | Pending the reviewed, publicly pinned source and the publication candidate. |

For the lifecycle trace, use the debug Hunk and its `m68k-amigaos-objdump -d`
output. On FS-UAE 3.2.35, start with `--console-debugger=1` and use F12+D
while the long cue is active. `e` showed `AUD0PER=$0358`, `AUD0VOL=$0020`
and channel 0 DMA active. Find the `_cl_sample_free` prologue with
`s 4e55ffec2f0e2b6d0008fffc6760700ed0adfffc2f00 0 c80000`; in this
boot it placed `.text` at `$00C077D0`. Set `f` breakpoints at the
relocated offsets `$a2ba` (Exec `WaitIO`), `$a2be` (return) and `$a8d4`
(`FreeMem`). Resume with `g` and press normal Right Ctrl. `r` at `WaitIO`
gave A1=`$00C07538`; the longword at A1+34 was `$00010170`, the write's
sample buffer. Remove each hit breakpoint with `f` before proceeding.
The `WaitIO` return was 0 with DMA off. At `FreeMem`, A1 was the same
`$00010170` and D0 was 512. Stepping over the call with `z` confirmed it
returned. Addresses apply to this Hunk and boot only.

The earlier silent request was reproduced and cleared for this lesson using
the existing public API. See the [isolated audio probe](a500-audio-settings.md).
