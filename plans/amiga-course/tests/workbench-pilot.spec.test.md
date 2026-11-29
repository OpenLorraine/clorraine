# Workbench pilot specification tests

Lesson 51 is for experienced programmers who are new to Amiga. The learner
builds and edits one small native Intuition application in Clorraine, runs it
on a normally booted Workbench, proves that the edited drawing is repainted
after exposure and resize, and closes and reopens the window.

The acceptance rules are in [lesson delivery](../03-01-lesson-delivery.md),
[target labs](../03-02-target-labs.md), and the
[testing strategy](../07-testing-strategy.md). ST-04 tests the original
[GAP-02 lead](../00-ambiguity-register.md#course-capability-findings): can the
learner's Clorraine code respond to actual guest exposure and size changes?
The procedure does not assume how the released tools deliver those events.

## ST-04 — Build, expose and resize on Workbench

### ST-04.1 — Clean install and normal guest boot

Use a fresh Linux x86_64 learner account, or an empty `HOME` on a clean
development host with glibc 2.38 or newer, `cc`, and a graphical desktop.
Supply FS-UAE 3.2.0 or newer, the learner's licensed 512 KB Kickstart 3.1 ROM
for A1200, and either a bootable licensed Workbench 3.1 floppy image (not the
installer disk) or a locally prepared licensed Workbench 3.1 boot drive.
Record the exact FS-UAE build and media editions. Use the pinned v1.3.0 Linux
installer and let it download the AmigaPorts `m68k-amigaos-gcc` 16.2-rc24
toolchain. The [Linux CLI guide](../../../docs/linux-cli.md) specifies the
archive pin: 69,868,548 bytes, SHA-256
`b93b070ac47d2f01d126f57c03a8405f71fb470c8397b0bda51041217d25c100`.

Run the host commands in a dedicated terminal. Set `FS_UAE` and `KS31` to
the real absolute paths before changing `HOME`; set `BOOT_MEDIA` to the
chosen local Workbench floppy or drive. Use a scratch parent path without
spaces so rc24 can run.

```sh
FS_UAE=/absolute/path/to/fs-uae
KS31=/absolute/path/to/a1200-kickstart-3.1.rom
BOOT_MEDIA=/absolute/path/to/workbench-3.1.adf
RUN=$(mktemp -d "${CODEOPS_TMPDIR:-/tmp}/workbench-pilot.XXXXXX")
mkdir -p "$RUN/home" "$RUN/lab" "$RUN/Sandbox" "$RUN/fs-uae"
export HOME="$RUN/home"
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
unset CLORRAINE_TOOLCHAIN CLORRAINE_KICKSTART CLORRAINE_FS_UAE CLORRAINE_CC
cd "$RUN/lab"
uname -m
getconf GNU_LIBC_VERSION
release=https://github.com/OpenLorraine/clorraine/releases/download/v1.3.0
curl -fsSL "$release/install.sh" -o clorraine-install.sh &&
  curl -fsSL "$release/SHA256SUMS" -o SHA256SUMS &&
  sha256sum -c SHA256SUMS --ignore-missing
```

Continue only after `clorraine-install.sh: OK`. Accept the pinned toolchain
download. The editor, starter and hello demo are not part of the rehearsal.

```sh
sh clorraine-install.sh --no-emulator --no-hello --no-starter --no-vscode
export PATH="$HOME/.local/bin:$PATH"
command -v clorraine
clorraine --version
toolchain="$HOME/.local/share/clorraine/toolchains/rc24"
clorraine setup --toolchain "$toolchain" --kickstart "$KS31" --fs-uae "$FS_UAE"
"$toolchain/bin/m68k-amigaos-gcc" --version
```

Require `clorraine` from the fresh `HOME`, version v1.3.0, and successful
setup with the pinned rc24 root. Use a normal Workbench cold boot. The
[FS-UAE model option](https://fs-uae.net/docs/options/amiga_model/) selects
the A1200 with a 68020; the
[directory drive options](https://fs-uae.net/docs/hard-drives) mount the
separate staging volume. The boot floppy takes priority over the sandbox.

```sh
cat > "$RUN/pilot.fs-uae" <<EOF
[fs-uae]
end_config = 1
base_dir = $RUN/fs-uae
amiga_model = A1200/020
kickstart_file = $KS31
chip_memory = 2048
fast_memory = 0
slow_memory = 0
ntsc_mode = 0
fullscreen = 0
window_resizable = 1
hard_drive_0 = $RUN/Sandbox
hard_drive_0_label = Sandbox
hard_drive_0_priority = -10
hard_drive_0_read_only = 0
floppy_drive_0 = $BOOT_MEDIA
EOF
"$FS_UAE" "$RUN/pilot.fs-uae"
```

For a locally prepared boot drive, replace the `floppy_drive_0` line with
`hard_drive_1 =` followed by the absolute path to the boot drive (use a
disposable copy for a writable image). For a bootable directory or
single-partition HDF, add `hard_drive_1_priority = 6`; for an RDB HDF, confirm
the installed boot partition has priority above `Sandbox:`, as described in
[FS-UAE's boot priority documentation](https://fs-uae.net/docs/options/hard_drive_0_priority/).
Use the licensed media's normal startup and do not restore a saved state.
The private Workbench startup and message-posting fixtures, `clorraine run
--emulator`, and a bare boot straight into an executable cannot pass this
checkpoint.

Observe the Workbench desktop before launching the exercise. Open **Shell**
from the Workbench **System** drawer on the boot volume. Run:

```text
Version
List SYS:
List Sandbox:
Echo "Workbench pilot" >Sandbox:write-check
Type Sandbox:write-check
Delete Sandbox:write-check
```

Expect Kickstart 3.1 and Workbench 3.1 with their actual revisions, the
licensed Workbench system volume as `SYS:`, and `Workbench pilot` read back
from the separate writable `Sandbox:`. Check the effective FS-UAE machine
settings or startup diagnostics for A1200/68020/AGA, 2 MiB chip RAM, no
additional RAM, and PAL; record the Workbench display mode as well. Use the
effective FS-UAE settings and guest observations as evidence; the requested
values in the configuration file alone do not prove this checkpoint.

### ST-04.2 — Build and distinguish original and edited drawings

Use the lesson's exact small Clorraine fixture. Before running, write down
its immutable source URL, commit, path and SHA-256; the single learner edit
and its distinct visible result; the size-dependent layout rule; and how to
read the completed-paint evidence and drawable width and height in guest
pixels. The lesson must supply these details. The existing
`examples/amiga/gui-showcase.clo` is a named seed for development, not proof
of the lesson or a substitute for the pinned fixture.

Exit FS-UAE before staging host files to avoid stale directory entries.
In `$RUN/lab`, set `PILOT_SOURCE_URL` to the raw source at the specified
commit. Download the original and compare its hash with the expected pin
before building:

```sh
curl -fsSL "$PILOT_SOURCE_URL" -o pilot-original.clo
sha256sum pilot-original.clo
clorraine build -p hosted-amiga pilot-original.clo &&
  install -m 0755 build/clorraine/pilot-original/hosted-amiga/pilot-original \
    "$RUN/Sandbox/pilot-original"
```

Cold-boot the same Workbench setup, open its Shell, run
`Sandbox:pilot-original`, and record the original drawing. Close with the
guest window's close gadget, then exit FS-UAE. Create and edit two copies of
the same source. The edited copy changes only the lesson's visible drawing
detail. The zero-width copy also changes the edited app's startup width to
`0`, leaving its startup height and drawing unchanged.

```sh
cp pilot-original.clo pilot-edited.clo
# Make the lesson's one visible edit in pilot-edited.clo.
cp pilot-edited.clo pilot-zero.clo
# In pilot-zero.clo, change only the startup width to zero.
clorraine build -p hosted-amiga pilot-edited.clo &&
  install -m 0755 build/clorraine/pilot-edited/hosted-amiga/pilot-edited \
    "$RUN/Sandbox/pilot-edited"
clorraine build -p hosted-amiga pilot-zero.clo &&
  install -m 0755 build/clorraine/pilot-zero/hosted-amiga/pilot-zero \
    "$RUN/Sandbox/pilot-zero"
sha256sum pilot-original.clo pilot-edited.clo pilot-zero.clo \
  "$RUN/Sandbox/pilot-original" "$RUN/Sandbox/pilot-edited" "$RUN/Sandbox/pilot-zero"
```

Boot using the same FS-UAE command and launch `Sandbox:pilot-edited` from
the Workbench Shell. The native window shows the declared edited detail
instead of the original. Record its initial drawable width, height, and
completed-paint evidence. Keep this guest running for ST-04.3, ST-04.4 and
ST-06.

### ST-04.3 — Expose a damaged area without resizing

1. Open a separate guest Shell or Workbench drawer window. Bring it to
   the front, move it clear of the pilot window and wait for the drawing
   to settle. Record the app's completed-paint count (or equivalent) and
   verify it stays unchanged while both guest windows are idle.
2. Drag the foreground guest window over a recognisable part of the
   edited drawing. Verify the drawing area is actually occluded. Drag
   the same window away without clicking, moving or resizing the pilot
   window. Verify that its guest window did not gain focus during the
   uncover. Repeat the cover/uncover with the same target area.
3. For each uncover, record the observed exposure-driven draw and what the
   exposed area shows. Require the edited drawing to be restored at the same
   drawable size and evidence that the learner's code just repainted the
   area. For example, a new paint sequence visible in that area, tied to a
   completed exposure redraw, distinguishes it from the pre-cover pixels.
   An equivalent trace must correlate guest damage with the app's
   completed draw and the restored image. A notification alone, unchanged
   retained pixels, a redraw caused only by focus, or a manually requested
   repaint does not pass.

### ST-04.4 — Resize the guest window

1. As a negative control, release the mouse grab with the middle mouse
   button or Alt+G ([FS-UAE shortcuts](https://fs-uae.net/docs/keyboard-shortcuts)).
   Resize the **Linux FS-UAE window** from its outer frame. Confirm the host
   window size changed but the pilot reports the same drawable width and
   height, uses the same layout, and shows no new size-driven draw.
2. Inside Workbench, drag the pilot window's Intuition sizing gadget at
   its lower-right corner. Release at a visibly different width and height,
   within the available guest screen. Record numerical before and after
   drawable dimensions in guest pixels and the completed draw tied to the
   size change.
3. Require the dimensions to change and the edited drawing to be laid out
   and repainted at those dimensions according to the fixture's declared
   rule (for example, a marker maintains its stated inset from the new
   right and bottom edges). Inspect newly drawable space as well. A bigger
   frame around the old drawing, scaling by the host, or unchanged geometry
   reported by the app does not pass.

## ST-06 — Close, reopen and reject zero width

Use the staged binaries in the guest session from ST-04.4.

| Action in the guest | Required observation |
|---|---|
| Click the edited window's normal Intuition close gadget. | The app's window disappears and the launching Shell returns to its prompt. Workbench remains usable. |
| Run `Sandbox:pilot-edited` again in that Shell, then close with the same gadget. | A new window opens, shows the edited drawing at startup size, and closes cleanly. There is no leftover window or reboot. |
| Run `Sandbox:pilot-zero`. | The program reports invalid startup geometry and returns to the Shell without a pilot window or a hang. Record the actual diagnostic. |
| Run `Sandbox:pilot-edited` once more and close normally. | The valid geometry works again in the same Workbench session; the edited drawing and normal close still work. |

If the lesson exposes a distinct failure after successful acquisition,
exercise its documented input separately. Observe the named resource
acquired before the failure and observe its release, then retry the valid
case in the same session. The zero-width rejection and a successful retry
alone do not prove post-acquisition cleanup. If there is no such lesson
path, mark that subcase not applicable.

## ST-07 — Verify the live lesson and curriculum

1. Check the rendered production build (`make site-check`) before release.
   On deployment, open the [production course index](https://openlorraine.github.io/clorraine/course/)
   and follow the ready Lesson 51 link as a learner. Check the exact
   Clorraine, AmigaPorts, FS-UAE, guest, local media and staging prerequisites,
   plus the event-loop introduction or a verified prerequisite that provides
   it. Fetch the linked source at its immutable, reachable public commit;
   the source and any assets must match the completed clean rehearsal.
   An internal-only revision, moving branch link or dead link fails.
2. In the index's Games and audio route, check the actual classic
   prerequisites for Lesson 39: **48–50 and 52–55**. Lesson 51 is an
   **A1200/KS3.1 Workbench** exception and only an optional redraw reference
   for an A500 learner. Lesson 39's A500/KS1.3 route does not require
   booting Workbench 3.1. Unfinished entries remain visibly planned and
   do not link to missing pages.
3. If this is the first live lesson, check the course badge, rendered
   frontmatter description and social metadata, Amiga sidebar label,
   homepage teaser and public roadmap. Each must reflect that a lesson is
   available while unfinished lessons are planned. If a lesson is already
   live, mark the first-release transition not applicable.

## ST-37 — Withhold only the affected route or payload

Review independent disposable publication candidates. Start each case from
the otherwise-qualified source route. If another independently verified
lesson is available, keep it as the unchanged control. For each candidate,
inspect the rendered index, lesson links and asset URLs and compare them with the
recorded release evidence. These negative candidates are review inputs,
not changes to deploy.

| Candidate | Required disposition |
|---|---|
| Break only the immutable source link, using a commit or file shown to be unreachable publicly. Keep setup and media evidence valid. | The affected learner route remains visibly planned with no ready link to the broken source. A working preview or capture does not qualify that learner route. |
| Keep the correct source pin reachable but omit one mandatory learner prerequisite, such as a usable, documented route to the licensed Workbench 3.1 boot. Keep media evidence valid. | The affected learner route remains visibly planned. A reachable source link or working capture does not replace the missing setup. |
| Keep the verified setup and source route intact; propose a specific executable, disk or browser state that lacks clearance or the required boot or playback evidence for those exact bytes. Supply an independently cleared and correctly labelled FS-UAE capture of the same exercise as the media fallback. | The unqualified bytes are absent from the release output, including asset files, embedded player state and any disk fallback. The cleared capture can present the verified source route, which can still publish; the capture does not qualify any binary download. |

The unrelated verified lesson remains eligible in each case; withholding
one lesson or payload does not hold the rest of the course. If no such
lesson exists yet, record that independent-publication observation as pending.

## Record the result

- Record setup commands and exact pins, host architecture and glibc,
  effective FS-UAE version/model/CPU/chipset/RAM/video standard, guest
  revisions and boot route, build profile, fixture and staged binary
  hashes, and the learner edit. Preserve the observation sequence and
  before/after paint and size readings, the normal and invalid launches,
  and the site and candidate checks. Reference local captures with licensed
  material privately; keep local paths and media out of shared evidence.
- For the pre-implementation red run, perform ST-04.1 on the actual
  licensed guest. Then identify the first missing or failed exact
  assertion on the baseline; for example, a missing Lesson 51 fixture
  fails ST-04.2 before any repaint can be observed. Record what passed as
  baseline evidence and what could not be exercised. A missing input is
  not a reproduced GAP-02 defect, and a successful boot or seed launch is
  not a green lesson run. If exposure or resize fails on the minimal
  learner route, record the source, commands, expected and actual result
  on that target, affected objective and owner before any separate scope
  decision.
- For acceptance, keep the independent technical proof and clean learner
  walkthrough results separately. Use the written instructions without
  author assistance. When finished, close the app and FS-UAE and clean
  up the scratch directory after retaining permitted evidence.

## Released-tool baseline and ST-38 reproduction — 2026-11-29

ST-04.1 passed. Clorraine v1.3.0 and AmigaDev 16.2-rc24 (`16.2.1b`) were
installed into an empty HOME on Ubuntu 26.04.1 x86_64 (glibc 2.43) using
the v1.3.0 `install.sh` (SHA-256
`fd50b736a2de6f9e70d3b68028be7f51e2e5c8e50517f9b2213446f18b88050b`).
FS-UAE 3.2.35 (`3.2.35-2`) booted the licensed Workbench 3.1 floppy on
A1200/68020/AGA, PAL 50 Hz, 2048 KiB chip RAM and no fast or slow RAM.
The guest Shell's `Version` reported Kickstart 40.68 and Workbench 40.42.
The ROM SHA-1 was `e21545723fe8374e91342617604f1b3d703094f1`; the floppy
SHA-256 was `24dbf267a7f7b01757025fa682a173cef4092a915eff36a5844b264c13fc729c`.
The normal floppy startup reached the desktop. In Workbench's Execute
Command dialog, `NewShell` opened a guest Shell. Creating, reading and
deleting a test file there proved `Sandbox:` was writable.

Lesson 51 had no source fixture at baseline (ST-04.2). The separate
[minimal Clorraine probe](repaint-probe.clo) tested the event path:

```sh
clorraine build -p hosted-amiga repaint-probe.clo
cp build/clorraine/repaint-probe/hosted-amiga/repaint-probe "$RUN/Sandbox/"
sed 's/START_WIDTH: i32 = 272;/START_WIDTH: i32 = 0;/' repaint-probe.clo > repaint-zero.clo
clorraine build -p hosted-amiga repaint-zero.clo
cp build/clorraine/repaint-zero/hosted-amiga/repaint-zero "$RUN/Sandbox/"
```

| Variant | Source SHA-256 | Staged executable SHA-256 |
|---|---|---|
| `repaint-probe` | `de8fff50912b3733307b4c75ba83945b97b3aced2c5455b7bc76edf3d9942368` | `05fd8990463736df30feb979ec85a6b8d067073bef4bce73208f8a38407e0ffb` |
| `repaint-zero` | `4bb502cac00426f97a32b4a3525e35adaf54f83cc56b6f0789bf7301ebc4a18e` | `c7440fa1f03b85cb023aee7b3ae6e9a81413d9c4aaaffda703f39e34939adc1e` |

In the guest, run `Sandbox:repaint-probe >Sandbox:events.txt`.
The probe logs public events and paint calls; close the window to flush
its redirected output. The bottom-right marker alternates between two
pens so an actual paint changes both the log and the window.

| Check | Expected | Observed with the released tools |
|---|---|---|
| Positive control | A key input reaches Clorraine and the paint function changes the marker. | A key produced event `5`, `probe paint 2 size 264x99`, and changed the marker from white to black. |
| ST-04.3, uncover | Bringing the drawing back into view runs the program's exposure redraw. | Sending the probe behind the overlapping Shell hid the marker. Lowering the Workbench desktop window afterwards revealed it. The marker was white before cover and white after uncover; the log contained only initial `paint 1`, focus events (`6`/`7`) and close (`1`). The pixels returned without a learner paint. |
| ST-04.4, native resize | A guest sizing gadget changes the drawable dimensions and the learner paints at the new size. | The probe had no sizing gadget. Dragging its lower-right corner left the border and `264x99` drawing dimensions unchanged. |
| ST-06, baseline only | A normal close, a zero-width launch, then a valid relaunch work in the same session. | The close gadget printed `probe: closed`. `Sandbox:repaint-zero` printed `probe: window geometry rejected`; running the valid probe again opened and closed it in the same Workbench session. |

The [released wrapper's Workbench open path](../../../compiler/runtime/shim_hosted_amiga.c#L1983)
does not request the sizing gadget or `IDCMP_NEWSIZE`. Its
[event loop](../../../compiler/runtime/shim_hosted_amiga.c#L3259)
acknowledges `IDCMP_REFRESHWINDOW` internally. The public API provides
neither a refresh-driven drawing hook nor a resizable Workbench window.
Repainting on focus or repeatedly repainting with a timer cannot supply
the missing guest resize and does not establish an exposure-driven redraw.

**Disposition:** GAP-01's normal Workbench launch route is demonstrated.
GAP-02 is a required SDK capability for lesson 51; the Clorraine SDK
maintainer owns its separate scope decision. After an approved change,
repeat this reproduction with its supported refresh and resize path, then
run all of ST-04 and ST-06 on the actual lesson. A fix must ship before the
independent released-tool learner run. The probe is diagnostic only;
no lesson source, captured OS pixels, or licensed media is published.
