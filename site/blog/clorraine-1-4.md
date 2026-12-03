---
title: "Clorraine 1.4: Harder to Break"
description: "What an independent assessment found, what v1.4.0 fixes, and why a compiler for a 7 MHz machine has to be boring in the best way."
date: 2026-12-03
author: Gevik
lastUpdated: false
---

# Clorraine 1.4: Harder to Break

*What an independent assessment found, and what v1.4.0 fixes*

::: tip v1.4.0 is out
Clorraine v1.4.0 is a developer preview for Linux and Windows. If you already
have Clorraine, run the installer again. If you don't, it's
[one command](#try-it).
:::

## Asking someone to look

Before the developer preview went out, I asked for an independent assessment
of Clorraine: a fresh look, with no stake in the code, at the compiler, the C
it writes, the Amiga runtime, the standard library, and the speed of the
result. It came back with 58 findings that survived a second check, and 12 of
them were critical.

That stung a little, and it was exactly what I asked for. A compiler that
agents and people will build an operating system with has to be boring in the
best way: it does what you wrote, every time, or it tells you clearly why it
won't.

v1.3.0 already fixed the first two groups, the ones that could crash a real
Amiga: a program that faulted with an interrupt still installed, or drew text
past the edge of the screen. v1.4.0 fixes the next five groups, and closes 30
issues on the way.

## It runs in the order you wrote

Take `f(next(), next())`. You read it left to right, so the first `next()`
should run first. In v1.3.0 the order was up to the C compiler, and it often
picked right to left. Now call arguments, operands, literal elements, and
module initializers all run in source order.

Temporaries changed too. A `String` built only to pass to a call used to live
until the function returned. On an A500 with 512 KB of chip memory, holding
on to memory you no longer need is expensive. Now a temporary is freed at the
end of its statement.

## Names that can't collide

A local called `int`, `EOF`, or `memcpy` is fine in Clorraine, but not in the
C it becomes. Such names are now written with a `_0` suffix. Enum constants
are emitted as values instead of macros, and the compiler's own generated
symbols can no longer meet yours. If the C compiler does complain, its message
now points at the right line of your `.clo` file.

## A compiler that doesn't fall over

This was the humbling part. A binary tree:

```clorraine
struct Tree { left: Box<Tree>?; right: Box<Tree>?; value: i32; }
```

That is about the most ordinary data structure there is, and it made the
compiler hang. So did a few kinds of generic recursion. Very deep nesting
crashed it, and some deep types took time that doubled with every level.

Underneath, the cause was the same: every part of the compiler asked its own
questions about types, each with its own shortcuts and its own depth limit.
They now ask one engine that answers each question once, exactly, in time
that grows with the size of your program instead of exploding. The tree
compiles in a blink. Input that really is too deep gets one clear error
instead of a hang.

## Amiga fixes

Running on a real machine, emulated or not, turned up its own list:

- A Clorraine interrupt server no longer stops the servers after it.
- Classic menus are laid out properly instead of every item drawing in one
  spot.
- The last GadTools gadget is drawn. It had been hiding the Quit button in our
  own screenshot.
- Layer drawing waits for the blitter before your code reads the bitmap.
- The clipboard only accepts clips the device will really keep.

## What might break

A few programs that v1.3.0 accepted are now rejected, because they were wrong
or could never have built on the Amiga. The most likely one is a big decimal
literal: `let a = 2147483648;` doesn't fit the default `i32`, so write
`let a: u32 = 2147483648;`. The
[release notes](https://github.com/OpenLorraine/clorraine/releases/tag/v1.4.0)
list the others.

## How we know

Every fix in this release comes with a test that fails without it. Before a
release, the full gate boots emulated A500, A600, A1200, and A4000 machines and
checks what the programs actually do there. Then the release is installed fresh
on Linux and Windows and tried by hand.

## What's next

The assessment's remaining findings are mostly about speed. String templates
(`$"…"`) and `Array` still cost a third or more extra 68000 instructions compared with the
equivalent hand-written C, and some code takes longer to compile than it
should. On a 7 MHz machine that matters, so it's high on the list.

## Try it

On Linux:

```sh
curl -fsSL https://github.com/OpenLorraine/clorraine/releases/download/v1.4.0/install.sh -o clorraine-install.sh && sh clorraine-install.sh
```

On Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy ByPass -c "irm https://github.com/OpenLorraine/clorraine/releases/download/v1.4.0/install.ps1 | iex"
```

The [quick start](/guide/quick-start) walks you through your first program,
and the [changelog](https://github.com/OpenLorraine/clorraine/blob/v1.4.0/CHANGELOG.md)
has every detail. If something breaks, I'd like to hear about it on
[GitHub](https://github.com/OpenLorraine/clorraine/issues).
