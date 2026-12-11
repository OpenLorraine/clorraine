# Clorraine v1.5.0 developer preview

This is a public **developer preview** for **Linux x86_64** and **Windows 11
x64**. It is not the latest stable release; `v1.1.2` remains Latest.

v1.5.0 makes the emulator path reach the Amiga 500, makes Amiga programs much
smaller, and closes the last set of checks the compiler owed before its
internal rewrite. Most of the compiler fixes turn a program whose emitted C did
not build, computed a wrong value, or read freed memory into a clear
diagnostic. The [v1.5.0 milestone](https://github.com/OpenLorraine/clorraine/milestone/1)
lists the issues it closes.

## Install

Linux:

```sh
curl -fsSL https://github.com/OpenLorraine/clorraine/releases/download/v1.5.0/install.sh -o clorraine-install.sh && sh clorraine-install.sh
```

Windows, in Windows PowerShell (not as administrator):

```powershell
powershell -ExecutionPolicy ByPass -c "irm https://github.com/OpenLorraine/clorraine/releases/download/v1.5.0/install.ps1 | iex"
```

Both installers take you from nothing to your own Amiga program in five steps:
the CLI, the rc24 Amiga toolchain, FS-UAE with your licensed Kickstart 3.1
ROM, a hello on the PC and on an emulated Amiga 1200, and a starter project
with the VS Code extension. On Windows, installing rc24 asks for administrator
approval once. Clorraine never bundles or mirrors the toolchain or the ROM.

## What's new

- **The Amiga 500 in the emulator.** `clorraine run --emulator -p
  hosted-amiga-13` boots an emulated A500 (68000, OCS, PAL) with your
  Kickstart 1.3 ROM. Set it once with `clorraine setup --kickstart13 PATH`;
  the VS Code extension's new `clorraine.kickstart13.path` setting passes it
  to Run in FS-UAE (#100).
- **Smaller Amiga programs.** The runtime no longer pulls in `printf` and
  amiga.lib's port helpers, so a program links only what it uses: a release
  `hello` for `hosted-amiga` drops from 23,680 to 6,676 bytes of code (#85,
  #86), and integer formatting on the 68000 is faster (#87).
- **Amiga additions and fixes.** Sizable Workbench windows (#99), clipboard
  text (#146), Ctrl-C in audio, serial, parallel, printer, and delay calls
  (#92), ASL save requesters from Kickstart 2.04 (#93), `setDma` really
  switching copper DMA (#281), trackdisk raw I/O in chip memory on every
  Kickstart (#145), menu labels that show on custom screens and Workbench
  (#142), and a fault inside an interrupt handler that no longer crashes the
  machine (#95).
- **Checks the compiler owed.** `assert` and `panic` check their messages
  (#262, #270); `switch` rejects duplicate `case` values and `default` labels
  (#167, #228) and checks each label against the scrutinee's type; enum and
  `Box` paths, generic instances, and `ffi` bindings that collide with C
  header macros are judged instead of emitting C that does not build.
- **Raw pointers.** The right-hand side of a store through a raw pointer gets
  an ordinary store's checks (#271), and a view stored through a raw pointer
  whose compiler-made backing is freed too early reports `E10030` (#283,
  partly; the rest is documented). Inside `unsafe`, `p.f = v` through a raw
  parameter (#284) and `unsafe *p = v` (#288) are accepted.
- **Host output before a fault.** Text printed before a `panic` or runtime
  fault is no longer lost when stdout is piped (#287).

## Upgrading from v1.4.1

Run the installer again. It installs v1.5.0 beside v1.4.1 and switches to it;
VS Code updates the extension from the Marketplace.

- **A500 runs.** For `-p hosted-amiga-13`, `--kickstart` is now a usage error
  and the remembered Kickstart 3.1 ROM no longer applies; remember the 1.3 ROM
  once with `clorraine setup --toolchain PATH --kickstart13 PATH`.
- **Display position.** `openDisplay` shows the whole view at the system's
  normal position, up and left of where v1.4.1 put it;
  `openDisplayAt(front, back, 0x81, 0x2c)` keeps the old placement.

Some programs that v1.4.1 accepted are now rejected. Most of them built C
that did not compile or read freed memory; the ones that ran are marked
**Breaking** in the changelog. The most likely to meet:

- An `assert` message that is not text (`assert(ok, 3)`), an extra argument,
  or `null` reports `E10200`, `E10308`, or `E10012`.
- A `case` label that is not a valid initializer of the scrutinee's type
  (`case 1:` on an enum or `bool`), a duplicate label, or a float, `str`, or
  struct scrutinee is rejected.
- A dereference to the right of an `unsafe`-prefixed store target
  (`unsafe (*p).f = *q;`) needs its own `unsafe`.
- A view of a compiler-made temporary stored through a raw pointer
  (`unsafe { *pv = stringOf("t"); }`) reports `E10030`; keep the value in a
  named `String` that outlives every read.
- An `ffi` binding to a name the profile's C headers define as a macro reports
  `E11101`.

The full list is in the
[changelog](https://github.com/OpenLorraine/clorraine/blob/v1.5.0/CHANGELOG.md).

## Known limitations

The extension is on the Visual Studio Marketplace only, so VSCodium and other
Open VSX editors cannot install it yet. macOS is on the way. Some raw-pointer
stores of a compiler-made view are still accepted (#283); the full list is in
[known limitations](https://openlorraine.github.io/clorraine/guide/known-limitations).

## Assets

PENDING-CHECKSUMS: the release steps replace this line with the asset table
from `build/dist/SHA256SUMS` before publication.
