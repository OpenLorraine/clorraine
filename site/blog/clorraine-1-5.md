---
title: "Clorraine 1.5: Down to the A500"
description: "An emulated Amiga 500 one command away, programs a third of their old size, and the last checks the compiler owed before it changes its insides."
date: 2026-12-11
author: Gevik
lastUpdated: false
---

# Clorraine 1.5: Down to the A500

*An emulated A500 one command away, smaller programs, and a stricter compiler*

::: tip v1.5.0 is out
Clorraine v1.5.0 is a developer preview for Linux and Windows. If you already
have Clorraine, run the installer again. If you don't, it's
[one command](#try-it).
:::

## The machine most of us had

Clorraine has targeted the Amiga 500 since the `hosted-amiga-13` profile
arrived: a 68000, the original chipset, 512 KB of chip memory, and
Kickstart 1.3. But until now, pressing Run still booted an emulated A1200. The
code was right for an A500; the machine it ran on wasn't.

Now `clorraine run --emulator -p hosted-amiga-13` boots an A500 with your own
Kickstart 1.3 ROM. Tell Clorraine where the ROM is once, together with the
toolchain the installer set up (this is its Linux location):

```sh
clorraine setup --toolchain ~/.local/share/clorraine/toolchains/rc24 \
  --kickstart13 ~/amiga/kick13.rom
```

In VS Code, the new `clorraine.kickstart13.path` setting does the same for the
Run in FS-UAE button. Choose the `hosted-amiga-13` profile and you're on the
machine that started it for most of us.

## A third of the size

A `hello` for the Amiga used to be 23 KB of code. Most of it wasn't yours: the
runtime pulled in `printf` to print a fault line that almost never appears,
and amiga.lib's helpers to set up message ports. On a machine with 512 KB, that
matters.

The runtime now writes its own fault line and calls the system libraries
directly, so a program only carries what it uses. A release `hello` for
`hosted-amiga` is now 6,676 bytes of code. Printing numbers on the 68000 got
faster too: below 65,536 it divides in 16 bits, which the 68000 does natively.

## Before the compiler changes its insides

The next big piece of work rebuilds how the compiler turns a checked program
into C. Before starting it, I wanted the checks in front of it to be complete,
so the rewrite has a firm contract to keep.

So 1.5 finishes them. `assert` and `panic` now check their messages. A `switch`
rejects two `case` labels with the same value and checks every label against
what it switches on. Enum paths, generic code at each concrete type, and `ffi`
names that collide with C header macros are judged properly, instead of
producing C that doesn't build.

Stores through raw pointers got the most attention. A store like
`unsafe { *p = s; }` now gets the same checks as an ordinary assignment, and
a view stored through a raw pointer whose backing the compiler would free too
early is rejected instead of leaving a dangling pointer. That last check is a
stopgap: a few shapes still get through, and they're listed in the
[known limitations](/guide/known-limitations). The real fix is part of the
rebuild.

## Amiga fixes

- Workbench windows can have a sizing gadget, with proper refresh and resize
  events.
- The clipboard reads and writes plain text.
- Ctrl-C stops audio, serial, parallel, printer, and delay calls.
- `setDma` really switches copper DMA. It had been writing the wrong register;
  an emulated A500 now checks the change.
- A fault inside an interrupt handler no longer takes the machine down.
- Menu labels show on custom screens and on Workbench.

## What might break

Some programs that 1.4 accepted are now rejected. Most of them never built, or
read memory that was already freed. A few did run, such as an `assert` with a
number as its message, or a `case 1:` on an enum. The
[release notes](https://github.com/OpenLorraine/clorraine/releases/tag/v1.5.0)
list them with the fix for each.

If you run A500 programs from the command line, note that
`-p hosted-amiga-13` now wants the Kickstart 1.3 ROM, not 3.1.

## How we know

Every fix comes with a test that fails without it. Independent reviewers went
over each change looking for ways to break it, and found several that the first
fixes missed. The full gate boots emulated A500, A600, A1200, and A4000
machines and checks what the programs do there. Then the release is installed
fresh on Linux and Windows and tried by hand.

## What's next

The rebuild. It gives the compiler one place that decides when a value is
freed, and a typed way of writing C. Most of the bugs still on the list,
including the raw-pointer stragglers, can only be fixed properly there.

## Try it

On Linux:

```sh
curl -fsSL https://github.com/OpenLorraine/clorraine/releases/download/v1.5.0/install.sh -o clorraine-install.sh && sh clorraine-install.sh
```

On Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy ByPass -c "irm https://github.com/OpenLorraine/clorraine/releases/download/v1.5.0/install.ps1 | iex"
```

The [quick start](/guide/quick-start) walks you through your first program,
and the [changelog](https://github.com/OpenLorraine/clorraine/blob/v1.5.0/CHANGELOG.md)
has every detail. If something breaks, I'd like to hear about it on
[GitHub](https://github.com/OpenLorraine/clorraine/issues).
