# Clorraine v1.4.0 developer preview

This is a public **developer preview** for **Linux x86_64** and **Windows 11
x64**. It is not the latest stable release; `v1.1.2` remains Latest.

v1.4.0 is a correctness and robustness release. An independent assessment of
the compiler and its Amiga runtime found problems that a real program could
hit; this release fixes the next five groups of them and closes 30 issues.
The story behind it is on the
[blog](https://openlorraine.github.io/clorraine/blog/clorraine-1-4).

## Install

Linux:

```sh
curl -fsSL https://github.com/OpenLorraine/clorraine/releases/download/v1.4.0/install.sh -o clorraine-install.sh && sh clorraine-install.sh
```

Windows, in Windows PowerShell (not as administrator):

```powershell
powershell -ExecutionPolicy ByPass -c "irm https://github.com/OpenLorraine/clorraine/releases/download/v1.4.0/install.ps1 | iex"
```

Both installers take you from nothing to your own Amiga program in five steps:
the CLI, the rc24 Amiga toolchain, FS-UAE with your licensed Kickstart 3.1
ROM, a hello on the PC and on an emulated Amiga 1200, and a starter project
with the VS Code extension. On Windows, installing rc24 asks for administrator
approval once. Clorraine never bundles or mirrors the toolchain or the ROM.

## What's new

- **Source order, as written.** Call arguments, operands, literal elements,
  and module initializers are evaluated left to right, and owned temporaries
  are released at the end of their statement instead of when the function
  returns (#41, #55, #56). A `++` or `--` used as a value no longer risks a
  signed overflow in the C (#74).
- **Names that cannot collide.** A local, parameter, field, or capture named
  like a C keyword or a header name (`int`, `EOF`, `memcpy`) is written with
  a `_0` suffix, enum constants are emitted as values, and generated symbols
  stay apart from yours (#42, #61, #64). C compiler messages point at the
  right `.clo` line, and the emitted C no longer holds your absolute paths.
- **A compiler that does not fall over.** Deeply nested code, polymorphic
  recursion, and very deep or recursive types used to crash or hang `clc`
  and the language server. They now compile quickly or report one clear
  diagnostic (#62, #63, #161, #162, #168, #171, #173, #174, #184).
- **Exact answers about types.** `sizeof` and `offsetof` in array extents no
  longer depend on declaration order (#170), a struct that contains itself
  reports `E10228`, a type too large for the target reports `E11202`, and a
  struct holding an owned value at any depth is released exactly once
  (#161).
- **Amiga fixes.** Interrupt servers no longer stop the ones after them
  (#72), `card.resource` stays installed (#71), layer drawing waits for the
  blitter (#77), classic menus and the arrow pointer are complete (#78,
  #79), every GadTools gadget is attached and freed (#70), the screen capture
  reads 2.0+ colours (#69), and the clipboard only accepts clips it can keep
  (#67).
- **Installer.** Both installers say why the emulator and hello steps are
  skipped when you decline the toolchain (#98).

## Upgrading from v1.3.0

Run the installer again. It installs v1.4.0 beside v1.3.0 and switches to it;
VS Code updates the extension from the Marketplace.

Some programs that v1.3.0 accepted are now rejected, because they were wrong
or could not be built:

- A decimal literal that keeps the default `i32` type must fit it:
  `let a = 2147483648;` reports `E10202`. Write the type
  (`let a: u32 = 2147483648;`) or a cast.
- Source nests at most 1,024 levels and written types at most 64; deeper
  input reports `E20009`.
- Generic instantiation is bounded (96 type levels, 1,024 type nodes, 4,096
  instances per program); past that, and for a generic call that grows its
  own type argument, `E10305`.
- A struct that contains itself by value reports `E10228`; a written type
  larger than 2^31 − 1 bytes reports `E11202`.
- `embed` in a constant context reports the staged diagnostic `E90006`.

The emitted C spells some names differently (`int_0`, enum values instead of
macros). That matters only if you read or patch the generated C. The full
list of changes is in the
[changelog](https://github.com/OpenLorraine/clorraine/blob/v1.4.0/CHANGELOG.md).

## Known limitations

The extension is on the Visual Studio Marketplace only, so VSCodium and other
Open VSX editors cannot install it yet. macOS is on the way. The full list is
in [known limitations](https://openlorraine.github.io/clorraine/guide/known-limitations).

## Assets

PENDING-CHECKSUMS: the release steps replace this line with the asset table
from `build/dist/SHA256SUMS` before publication.
