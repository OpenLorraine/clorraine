# Clorraine v1.4.1 developer preview

This is a public **developer preview** for **Linux x86_64** and **Windows 11
x64**. It is not the latest stable release; `v1.1.2` remains Latest.

v1.4.1 is a patch release. It fixes the nine defects found after v1.4.0
(#185–#193) and the residuals their fixes left (#141, #143, #155, #160,
#163, #164, #166, #169, #195–#197, #201, #204, #207–#211). Most of them made
the compiler accept a program whose emitted C did not build, or computed a
wrong value; those programs are now reported with a clear diagnostic.

## Install

Linux:

```sh
curl -fsSL https://github.com/OpenLorraine/clorraine/releases/download/v1.4.1/install.sh -o clorraine-install.sh && sh clorraine-install.sh
```

Windows, in Windows PowerShell (not as administrator):

```powershell
powershell -ExecutionPolicy ByPass -c "irm https://github.com/OpenLorraine/clorraine/releases/download/v1.4.1/install.ps1 | iex"
```

Both installers take you from nothing to your own Amiga program in five steps:
the CLI, the rc24 Amiga toolchain, FS-UAE with your licensed Kickstart 3.1
ROM, a hello on the PC and on an emulated Amiga 1200, and a starter project
with the VS Code extension. On Windows, installing rc24 asks for administrator
approval once. Clorraine never bundles or mirrors the toolchain or the ROM.

## What's new

- **Generics checked at each instance.** A literal next to a `T` operand
  takes type `T`, so `x + 3` computes at the instance's own width: a float
  instance no longer truncates, and a narrow integer wraps at its own width
  (#163, #209). Member reads, arithmetic, bitwise operators, and the
  `bool`/integer pairing of `==` are judged for each instance, and report
  what the same code with real types reports (#189, #204, #208, #210).
- **Literals that fit.** Hex and binary literals wider than 32 bits, and
  wide literals hidden in a cast, report `E10202` instead of being silently
  truncated (#155, #211).
- **Fewer emitted-C build failures.** `bool == 2` (#166), a type parameter
  used as a value or a cast target (#164, #207), an overlay held by value
  (#186, #197), an enum field's zero value (#187), a slice used only in a
  function-pointer type (#188), the Box helper beside an `ffi box` (#191),
  and a self-holding generic literal (#192).
- **Parsing.** `Box<G<T>>?`, a parameter type ending in `>>`, and
  `let a: G<i32>= …` parse as written; a type argument after `a <` no longer
  counts an extra level toward the 64-level limit (#160, #169, #185, #195).
- **Compile time.** Deep struct chains and long `const` chains compile
  faster and no longer grow the compiler's stack (#190, #193).
- **Amiga.** Moving, sizing, creating, and deleting a layer wait for the
  blitter (#141), and GadTools text and string gadgets no longer draw a
  stray clipped label (#143).

## Upgrading from v1.4.0

Run the installer again. It installs v1.4.1 beside v1.4.0 and switches to it;
VS Code updates the extension from the Marketplace.

Some programs that v1.4.0 accepted are now rejected, because their C did not
build or computed a wrong value:

- `==` or `!=` between a `bool` and an integer reports `E10200`; compare with
  `true`/`false` or convert explicitly.
- A literal that does not fit its type reports `E10202`: a hex or binary
  literal wider than 32 bits, `u32(5000000000)`, and, in a generic, a
  literal that does not fit the instance (`x + 300` at `u8`).
- A type parameter used as a value reports `E10219`, and a cast to one
  reports `E10201`.
- An overlay struct bound by a local `const` or passed by value to a generic
  function reports `E10207`; pass a `raw` pointer.
- A generic operator the instance's type does not have reports `E10222`.

One program changes its result: a generic `x + 3` at a float instance now
keeps the fraction. The full list of changes is in the
[changelog](https://github.com/OpenLorraine/clorraine/blob/v1.4.1/CHANGELOG.md).

## Known limitations

The extension is on the Visual Studio Marketplace only, so VSCodium and other
Open VSX editors cannot install it yet. macOS is on the way. The full list is
in [known limitations](https://openlorraine.github.io/clorraine/guide/known-limitations).

## Assets

PENDING-CHECKSUMS: the release steps replace this line with the asset table
from `build/dist/SHA256SUMS` before publication.
