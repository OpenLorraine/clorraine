---
title: Credits and thanks
description: "The projects and people Clorraine builds on, what each one does for Clorraine, and where to find them."
---

# Credits and thanks

Clorraine stands on decades of Amiga and open-source work. This page names the
projects it builds on, ships, or downloads, says how Clorraine uses each one,
and thanks the people behind them.

This page is a thank-you, not a licence statement. It grants and claims
nothing. The authoritative record is
[Licensing and provenance](./licensing) and
[THIRD_PARTY_NOTICES.md](https://github.com/OpenLorraine/clorraine/blob/main/THIRD_PARTY_NOTICES.md).
A licence is given below only where the project's own pages state it.

## Toolchain

**m68k-amigaos-gcc**, by AmigaPorts, continuing Stefan "Bebbo" Franke's
amiga-gcc.
- **What it is:** the GNU C compiler with binutils, libnix, and other tools for
  cross-compiling AmigaOS software.
- **How Clorraine uses it:** the installers download its release build, which
  compiles the C that Clorraine emits for the Amiga profiles. The SDK image
  builds it from source for development and testing.
- **Licence:** GPL-2.0 for the build repository; GCC, binutils, and libnix keep
  their own licences.
- **Link:** [github.com/AmigaPorts/m68k-amigaos-gcc](https://github.com/AmigaPorts/m68k-amigaos-gcc)

**vbcc**, by Volker Barthelmann, with the vasm assembler and Frank Wille's
vlink linker.
- **What it is:** a portable, highly optimizing ISO C compiler.
- **How Clorraine uses it:** the SDK image builds it as a second compiler for
  the `hosted-amiga` profile, used in development and testing.
- **Link:** [compilers.de/vbcc.html](http://www.compilers.de/vbcc.html)

**AmigaOS 3.2 NDK**, by Hyperion Entertainment, on Aminet.
- **What it is:** the Native Developer Kit: the AmigaOS headers and developer
  documentation.
- **How Clorraine uses it:** the SDK image installs its headers for
  development and testing. Clorraine does not redistribute it.
- **Link:** [aminet.net/package/dev/misc/NDK3.2](https://aminet.net/package/dev/misc/NDK3.2)

## Emulation and testing

**FS-UAE**, by Frode Solheim.
- **What it is:** a cross-platform Amiga emulator.
- **How Clorraine uses it:** the installers use it for the Amiga hello check,
  the Windows installer downloads it, the VS Code extension's
  "Run in FS-UAE" command starts it, and the SDK image runs the emulator gates
  with it.
- **Licence:** GPL-2.0 or later.
- **Link:** [fs-uae.net](https://fs-uae.net/)

**amitools and vamos**, by Christian Vogelgsang and contributors.
- **What it is:** tools for working with AmigaOS programs on other platforms;
  vamos runs AmigaOS command-line programs directly on the host.
- **How Clorraine uses it:** the SDK image installs AmigaPorts' fork, which
  runs Clorraine's tests and benchmarks without an emulator.
- **Licence:** GPL-2.0 or later.
- **Link:** [github.com/cnvogelg/amitools](https://github.com/cnvogelg/amitools)

**Copperline**, by the Copperline contributors.
- **What it is:** an Amiga emulator that runs in the browser.
- **How Clorraine uses it:** this site's live demos run in its browser build,
  which the site ships. Copperline lists Clorraine on its
  [projects page](https://copperline.dev/projects/).
- **Licence:** GPL-3.0 or later.
- **Link:** [copperline.dev](https://copperline.dev/)

**AROS**, by the AROS Development Team.
- **What it is:** an open AmigaOS-compatible operating system.
- **How Clorraine uses it:** its m68k ROMs come with Copperline's browser
  build and are inside the demo save states.
- **Licence:** AROS Public License 1.1.
- **Link:** [github.com/aros-development-team/AROS](https://github.com/aros-development-team/AROS)

## Libraries and headers

**Picasso96 developer files**, published on Aminet by Jens Schönfeld (iComp);
the P96 API definitions are by Alexander Kneer and Tobias Abt.
- **What it is:** the development files for P96, the Amiga RTG graphics
  software.
- **How Clorraine uses it:** the compiler ships a minimal header derived from
  them for the RTG support.
- **Licence:** CC BY 4.0.
- **Link:** [aminet.net/package/dev/misc/P96Develop](https://aminet.net/package/dev/misc/P96Develop)

## Examples

**Hamurabi**, by Michael C. Martin, from the Bumbershoot Software repository.
- **What it is:** his C99 port of the Creative Computing game.
- **How Clorraine uses it:** `examples/amiga/hamurabi.clo` is a Clorraine port
  of it.
- **Licence:** MIT.
- **Link:** [github.com/michaelcmartin/bumbershoot](https://github.com/michaelcmartin/bumbershoot)

## Built with

**VitePress**, by the Vue team.
- **What it is:** a static site generator.
- **How Clorraine uses it:** it builds this site.
- **Licence:** MIT.
- **Link:** [vitepress.dev](https://vitepress.dev/)

**Shiki**, by the Shiki team.
- **What it is:** a syntax highlighter.
- **How Clorraine uses it:** syntax highlighting on this site and in the demo
  videos.
- **Licence:** MIT.
- **Link:** [shiki.style](https://shiki.style/)

**VHS**, by Charm.
- **What it is:** a tool that records terminal sessions from a script.
- **How Clorraine uses it:** it records the terminal parts of the demo videos.
- **Licence:** MIT.
- **Link:** [github.com/charmbracelet/vhs](https://github.com/charmbracelet/vhs)

**FFmpeg**, by the FFmpeg project.
- **What it is:** a toolkit for recording, converting, and streaming audio
  and video.
- **How Clorraine uses it:** it encodes the demo videos.
- **Licence:** LGPL-2.1 or later, with optional GPL-2.0-or-later parts.
- **Link:** [ffmpeg.org](https://ffmpeg.org/)

**Google Chrome**, run headless.
- **What it is:** Google's web browser.
- **How Clorraine uses it:** it renders the demo frames and the channel
  images.
- **Link:** [google.com/chrome](https://www.google.com/chrome/)

## Community

**Aminet**, by Urban Müller and the Aminet team: the Amiga software archive,
where the NDK and the P96 developer files come from.
[aminet.net](https://aminet.net/)

And thank you to the wider Amiga community, who keep the machines, the
software, and the knowledge alive.
