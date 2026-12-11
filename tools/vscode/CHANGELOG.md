# Changelog

## 1.5.0

- The version follows Clorraine 1.5.0.
- New setting `clorraine.kickstart13.path`: your licensed Kickstart 1.3 ROM.
  Run in FS-UAE with the `hosted-amiga-13` profile passes it and boots an
  Amiga 500; `clorraine.kickstart.path` stays the Kickstart 3.1 ROM for the
  Amiga 1200 with `hosted-amiga`.

## 1.4.1

- The version follows Clorraine 1.4.1; the extension itself is unchanged.

## 1.4.0

- The version follows Clorraine 1.4.0; the extension itself is unchanged.
  The 1.4.0 compiler and language server, which the installers bring, no
  longer hang or crash on deeply nested or recursive code.

## 1.3.0

- Published on the Visual Studio Marketplace; the Clorraine installers now
  install and update the extension from there.
- Windows 11 x64 is supported alongside Linux x86_64.
- New `clorraine.driverPath` command, used by the starter project's tasks so
  they work on any machine with Clorraine installed.
- Missing-tool errors offer **Open install guide**.
- A notice appears once per session when the installed Clorraine tools are
  older than the extension.

## 1.2.0

- First release: compiler diagnostics, hover, go to definition, completion,
  document symbols, and syntax highlighting for `.clo` files.
- **Build**, **Run**, and **Run in FS-UAE** for the active program.
