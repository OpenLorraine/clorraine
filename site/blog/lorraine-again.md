---
title: "Lorraine, Again"
description: "How Clorraine started, how it gets built, and why it's out today: the story behind the developer-preview release."
date: 2026-11-28
author: Gevik
lastUpdated: false
---

# Lorraine, Again

*How Clorraine started, how it gets built, and why it's out today*

::: tip Developer preview
With this story, Clorraine is released as a developer preview. It runs on
Linux and Windows, installs with one command, and creates a starter Amiga
project that runs in FS-UAE with one click. Everything you need to try it is
[at the end](#try-the-developer-preview).
:::

## A ball on four breadboards

In January 1984, a small company from Santa Clara brought a computer to the
Consumer Electronics Show that didn't fit in a case yet. Its custom chips were
still sprawling boards of logic, so fragile that, as the story goes, the
prototype had its own seat on the plane. The machine was code-named
**Lorraine**, after Lorraine Morse, the wife of the company's president. To show
what it could do, the team ran a demo of a red-and-white checkered ball bouncing
across the screen. Visitors looked behind the booth for the "real" computer.
That was the real computer.

Lorraine became the Amiga, and the ball became its logo.

I was a young kid when the Amiga mesmerised me. It did things I had never seen a
machine do before. Three decades of programming later, it still hasn't let go.
What I wanted is easy to say and was hard to get: to write software for the
Amiga in a modern way. I wanted modern syntax and a compiler that catches my
mistakes before the machine shows a Guru Meditation, without losing the
closeness to the hardware that made the Amiga magic.

For a long time, it didn't feel like the moment to want that.

## The long winter

After Commodore went bankrupt in 1994, the Amiga's history became a list of
owners: Escom, Gateway, Amiga Inc., and the companies that followed. After the
owners came the lawyers. In 2007 Amiga Inc. sued Hyperion Entertainment over
AmigaOS 4, and a settlement followed in 2009. In 2017 the dispute came back,
with Cloanto and the Amiga parties on one side and Hyperion on the other, and it
ran for years in the federal court in Seattle.

For almost twenty years, anyone who loved the platform learned to ask one
question before starting something serious: *who owns this, and will it still
be allowed tomorrow?*

## August 2026

On 4 August 2026, Amiga Corporation announced two agreements: a licensing
agreement with Commodore International, and a settlement with Hyperion that
replaced the 2009 agreement and ended the litigation.

- Hyperion keeps AmigaOS 4, now free to target any processor except the 68K.
- Hyperion's rights to sell AmigaOS 3.2 and 3.3 end on 31 December 2027.
- Amiga Corporation directs the future of AmigaOS on the 68K.
- Hyperion hands over the AmigaOS 3.1.4 source.
- Developers held back by old contracts are free to work with Amiga again.
- The trademarks go home.

In the weeks after, Mike Battilana, the head of Amiga Corporation, made the
rounds: the Kickstart Amiga expo in Derby, *This Week in Retro*, and a live Q&A
with AmigaBill that ran close to three hours. I watched all of it. One sentence
stayed with me:

> "Now there should be absolutely no excuse to not start a project with Amiga."

He talked about AI projects already appearing in the community, and about AI
tools that help people solve hard problems. He also repeated something he once
said at an event in Germany: even if we can't be big, we should be "beautiful
with grace, like a small bonsai."

I'm not claiming he endorsed anything I'm doing. But I heard what I had been
waiting for. The fog had lifted, the 68K had a future that someone was openly
steering, and building for the Amiga with AI was nothing to hide. For me, it was
a green light.

## The most obvious task

So I did what any reasonable person would do: I decided to write a new
operating system.

I say "obvious" the way climbing a mountain is obvious when you live next to
one. The question I want to answer is this: with three decades of programming
behind me and today's AI agents beside me, can a complete operating system for
the Amiga, and later for ARM64, be built by AI with a human orchestrating it? I
named it **LorraineOS**, after the 1984 prototype where the Amiga itself began.

I want to be honest about where it stands. LorraineOS has no prototype. What it
has is a **Gate Zero**, a feasibility test that passed on 31 August 2026. The
test didn't ask "can we build an OS?" It asked something much smaller: can this
way of working, AI agents with me steering, do the following?

- Build a tiny bare-metal ROM of our own.
- Boot it on an emulated Amiga 1200.
- Find and fix a deliberately hard failure without me touching the low-level
  code.
- Leave enough evidence for an independent reviewer to check every step.

It could, and the reviewer found nothing to fix. I launched the ROM myself and
watched a blue screen come up with a yellow-and-black checkerboard in the
middle. It isn't much to look at, but it was ours.

Everything else is still on paper: engineering guides, research notes, a
knowledge catalog where every claim cites its source, and a clean-room policy
that keeps original AmigaOS source out of the room. No production code gets
written until the licence, the provenance rules, the first requirements and an
independently reviewed plan are in place.

So the real first step isn't code. An AI doesn't become an operating-system
developer because you ask it nicely. It has to be taught:

- how Exec schedules tasks;
- what a 68000 does on a bus error;
- what Kickstart 1.3 does and doesn't provide;
- how to prove a compatibility claim from recorded evidence instead of from its
  own memory.

I have to learn as well: how to orchestrate the whole assembly, so that many
agents doing careful, narrow work add up to one coherent system.

Researching all of that taught me one more thing. An operating system is
written *in* something, and I didn't have the right something.

## Somewhere between C++ and Rust

C is the Amiga's native language, and I love it. But C trusts you completely,
and an operating system that agents will write needs a compiler that trusts
nobody. C++ is a language you can spend a career learning. Rust gets memory
safety right, but it asks you to carry lifetime annotations, traits and bounds
in your head. I wanted something in between: as plain to read as C, safe the
way Rust is safe, and small enough to be a systems language on a 7 MHz 68000.

So Clorraine keeps Rust's rules and drops most of its ceremony:

- Every value has one owner, and moving a value invalidates the old name.
- A value has many readers or one writer, never both.
- Values are released at the end of their scope, in a fixed order, on every way
  out.
- There are no lifetime annotations, no traits, no exceptions and no async.
- The words are plain: `let` and `const`, `borrow` when you lend something to be
  written, `take` when ownership moves.

Here is what that buys you. This program ships with Clorraine as an example:

```clorraine
// A move-then-use program: the compiler rejects it with E10020, which is the
// safety a plain C compiler cannot give.
module demo.OwnershipFail;

func observe(s: String): void {
}

func main(): i32 {
    let n: u32 = 1;
    let s: String = $"n={n}";
    let t: String = s;      // move: s is invalid from here
    observe(s);             // E10020: use after move
    observe(t);
    return 0;
}
```

The compiler's answer:

```text
error E10020: 's' was moved and cannot be used
  --> examples/ownership-fail.clo:12:13
  help: re-initialize the binding or use a view
```

A C compiler accepts the equivalent code, and the bug shows up later on a real
Amiga as corrupted memory. Clorraine refuses to compile it and points at the
line. In VS Code, the Clorraine extension shows the same error in the editor,
before you ever build:

<DocFigure
  src="/screenshots/vscode-ownership-error.webp"
  alt="VS Code with a Clorraine file open. The use of a moved string is underlined, and the Problems panel shows error E10020: 's' was moved and cannot be used, with the hint to re-initialize the binding or use a view."
  caption="The same mistake in VS Code: the extension underlines it and explains it in the Problems panel."
/>

I named it **Clorraine**: a **C**-style language for **Lorraine**OS. Nostalgic,
and a little poetic, if you ask me.

## Standing on the shoulders of C

The most important engineering decision came early. A real optimising compiler
for the 68000 takes years of work by people with deep compiler knowledge. It
takes an army, and I am one person.

But that army already exists. GCC and vbcc carry decades of 68000 optimisation
work. So Clorraine compiles to plain C and lets them do what they're good at.
The borrow checker runs *before* any C is written, so the C that comes out has
already passed every ownership check.

On top sits a standard library that turns the Amiga's own libraries into
something friendlier: the display, sprites, sound, joysticks, text, windows,
Exec tasks, Workbench icons and graphics cards. This excerpt is from the starter
project that `clorraine new` creates. It paints a sunset sky with the copper,
the Amiga's display co-processor, so it costs the CPU nothing:

```clorraine
func buildCopper(): Copper? {
    let copper: Copper? = newCopper();
    if (copper == null) {
        return null;
    }
    let y: i32 = 4;
    while (y < GROUND) {
        copperWait(copper, y);
        copperRgb(copper, PEN_SKY, skyAt(y));
        copperRgb(copper, PEN_TEXT, rainbowAt(y / 4 * 3));
        y = y + 4;
    }
    // Below the horizon, pen 0 also colours the screen border; match it to
    // the ground.
    copperWait(copper, GROUND + 2);
    copperRgb(copper, PEN_SKY, GROUND_COLOUR);
    copperEnd(copper);
    return copper;
}
```

<DocFigure
  src="/screenshots/vscode-editor.webp"
  alt="VS Code showing the buildCopper function of the Clorraine starter project with syntax highlighting, and the Clorraine: Run in FS-UAE button in the editor title bar."
  caption="The starter project in VS Code. One click on Run in FS-UAE builds it and boots it on an emulated Amiga."
/>

Did the bet pay off? The first independent assessment measured it. Six of eight
benchmarks came within 10% of equivalent hand-written C on the 68000, or beat
it. That's good enough for a Boing demo, *Neon Horizon*, to run in 32 colours on
a stock Amiga 500.

Clorraine also already has a freestanding profile, with no C library at all, for
a LorraineOS interface that so far exists only on paper.

## Four days without a compiler

The first commit landed on **14 September 2026**: six weeks after the settlement
announcement, and two weeks after Gate Zero passed. It wasn't a compiler. It was
a Docker image that builds the Amiga toolchain the same way every time. The same
day came a small program in plain C that opened and released AmigaOS resources
along every success and failure path: twelve acquisitions, twelve releases. It
ran on both compilers, under `vamos` (a tool that runs Amiga programs on a PC),
and on an emulated Amiga booted from a floppy image.

When I say "we", I mean me and the agents. For the next three days, we wrote no
compiler code. We wrote the language.

- **A decision ledger** came first: every choice about the language, one row
  each, each with its reason. Rust became the official reference for what
  ownership means, pinned to specific chapters of the Rust Reference and the
  Rust Book.
- **An ergonomics review** followed. Five imagined programmers, with backgrounds
  in C#/TypeScript, Pascal, Go, Amiga C and Python, judged six hand-written
  workloads and argued about what felt wrong. A separate reviewer challenged
  every recommendation they made.
- **Then the specification itself.** We froze the grammar, wrote eighteen
  chapters, and wrote over a hundred small programs that the compiler *must
  reject*, each with its exact error code.

Only on **18 September** did we plan the compiler. Even then, the first programs
were written for a compiler that didn't exist yet: a file copier, an interrupt
counter, a string parser and a buffer container. Each was checked by hand, line
by line, against the specification.

Four small experiments then ran against the real Amiga toolchains, and one of
them turned up a small, stubborn problem. Clorraine promises that converting a
NaN ("not a number", what you get from 0/0) into an integer stops the program
with an error. On the PC, it did. On the Amiga, it didn't: one build printed a
garbage number and kept going, and under the other the tool running it crashed.
Even *making* a NaN was tricky, because one compiler quietly turned 0.0 / 0.0
into 1.0. Remember that NaN; it comes back.

The first working compiler was finished on **21 September**, one week after the
first commit.

If you're shocked by how fast this is going, you're in for a surprise. You
haven't yet seen how fast things can move with AI.

## How a decision gets made

People ask me who decides. The answer is simple: **the agents propose, and I
decide.**

The machinery behind that is
**[CodeOps](https://github.com/blendsdk/opencode-codeops)**, an open-source
plugin for [OpenCode](https://opencode.ai) that gives the agents a disciplined
way of working. I designed CodeOps, and I use it every day in my professional
software development work. Clorraine didn't get a process invented for the
occasion. It got the same one I rely on at work.

Every open question goes into an *ambiguity register*, one row per question,
holding the options, a recommendation and my ruling. The NaN problem became one
of those rows:

- **Option one:** keep the check as written and record that it can't be
  verified on the Amiga.
- **Option two:** add a tiny runtime test that recognises a NaN by its bit
  pattern instead of by comparisons, so it behaves the same on every machine.

The recommendation was option two, and I ruled for it on 18 September. Changing
the frozen specification always needs my explicit ruling, and this was one. More
than 700 decisions have been recorded this way.

Around the register sit a few guard rails. A *Zero-Ambiguity Gate* stops
planning until every question has an answer that traces back to a ruling. For
decisions that matter, a *design challenger* agent gets the problem and the
options but not the option we lean towards, so it can't simply agree. If a
solution grows beyond the smallest one that works, the work stops and asks me
first. I can hand purely technical choices to the agents. Scope, the
specification, anything a user will see, legal risk, and anything that leaves
the repository always come back to me.

## How a plan becomes code

In CodeOps, a feature moves through three skills:

1. **make-plan** interviews me, writes the requirements, studies the current
   code, and produces a design, a testing strategy and an execution plan broken
   into tasks.
2. **preflight** attacks that plan before anyone builds it. It hunts for gaps,
   contradictions and claims the code doesn't support.
3. **exec-plan** carries it out one task at a time. Each task gets a real
   timestamp, taken from the clock and never invented, so a crash in the middle
   of a long session loses nothing.

Inside every phase, the order is strict: **specification tests first.** A
separate agent writes them from the specification alone. It works under a list
of implementation files it may not open, and its tests *must fail* before the
implementation exists. Then the code is written until they pass.

More than a hundred plans have gone through this loop, each one tracked on the
project roadmap.

## The review room

After every phase, the change goes to reviewers that didn't write it. Each has
one job:

- One checks correctness against the specification and walks every place the
  change could reach.
- One tries to break the language rules with tiny programs.
- One compiles probe programs with AddressSanitizer, a tool that catches memory
  errors the moment they happen.
- One builds the old and the new compiler side by side and compares every line
  of C they generate.
- One checks every Amiga call against what Kickstart 1.3 through 3.1 actually
  provide.

All of them are read-only: they can report, but never change anything. And one
rule binds them all: *a test must fail without the fix.* A test that passes
either way proves nothing.

Here is how the NaN story ended. When that phase was done, the reviewer
recomputed all 31 values in the arithmetic table on its own and found them
correct. Then it found something we had missed: the chapter on expressions
still described the old check. The ruling had changed one chapter but not the
other. It's a small thing, but it is exactly the kind of drift that becomes a
miscompile months later. The reviewer marked it major, I ruled, and the sentence
was fixed. Because the fix only carried an approved ruling into one more
chapter, no second round was needed. Any fix that changes behaviour goes back to
the reviewers.

Most findings are less polite. DEF-13 was a loop of the form
`for (borrow e in xs)` that freed the same element twice. It was marked
critical, fixed on 28 September and confirmed clean under AddressSanitizer.
Every defect gets a number and goes through the same loop. Hundreds have so far.

::: info How Clorraine is tested
- More than 4,500 Rust tests, with about twice as much test code as compiler
  code.
- Over a hundred programs the compiler must reject, each with its exact error.
- AddressSanitizer and UndefinedBehaviorSanitizer runs, plus a deliberately
  broken probe that proves the sanitizers are really on.
- A fuzzer that generates programs and compares their results on the PC and on
  the 68000.
- Benchmarks counted in executed 68000 instructions, with a 1% no-regression
  guard.
- Gates that boot real Kickstart ROMs in FS-UAE, from a 512 KB Amiga 500 on
  Kickstart 1.3 to an A4000 with a Picasso IV graphics card.
- A real Windows 11 PC that accepts the installer under a standard user account.
:::

## Fresh eyes

Reviewing every phase catches a lot. But reviewers who watch a project grow can
start sharing its blind spots. So every so often we stop building and run an
**independent assessment** of the whole project: the compiler, the C it
generates, the runtime and the standard library. It starts from a clean slate
and works in separate workstreams. It measures the generated code against
hand-written C on the 68000, and a finding only counts once it survives
independent verification.

The assessment is built to be repeated, either in full, for one area, or only
for what changed since the last run. Its findings go onto the roadmap and get
fixed through their own plans, with the same tests, reviews and rulings as
everything else.

One rule is not negotiable: **after every change, re-read the known-limitations
list.** Add what the change exposes, remove what it fixes, and correct what it
made stale. The list is public, so what Clorraine can't do yet is always written
down [where you can see it](/guide/known-limitations).

## From first commit to developer preview

I still remember the night the hello program first ran in FS-UAE. It was two in
the morning. An emulated Amiga booted, and a line of text appeared that had
started life as Clorraine source code. For a moment I was that kid again,
watching a machine do something I had never seen before.

Every installation now ends with a brighter version of that moment. After it
sets up the Amiga toolchain, the installer says hello on your PC, then builds a
small demo-scene intro and boots it on an emulated Amiga 1200:

<DocFigure
  src="/screenshots/hello-intro.webp"
  alt="An Amiga screen with a chrome CLORRAINE logo, three raster bars, and the greeting Hello, Amiga, from Clorraine! over a starfield, above the line Your Amiga toolchain is ready."
  caption="The installer's last step: this intro, built with your new toolchain and running on an Amiga 1200 in FS-UAE."
/>

Version 1.0.0 was tagged on 4 November 2026, fifty-one days after the first
commit. Each release after it added more: one-command installers for Linux and
Windows, a VS Code extension on the Marketplace, and a starter Amiga project
that runs in FS-UAE with one click. That is the developer preview you can
install today. The most common kind of commit in the project isn't a feature or
a fix. It's documentation.

What does it feel like? I don't type most of the code. I read it, ask
questions, rule, and say no. The agents never get tired, and they are sometimes
wrong, and everything in this story exists *because* they are sometimes wrong.
The rulings are mine, and so are the mistakes I let through.

In a way, Clorraine is also my school. Every plan, ruling and review teaches me
how to orchestrate agents on something large. It also shows me what they need
to be taught, written down in guides they read before they start. LorraineOS
will need all of it.

## A home on AmigaDev

Every Clorraine program for the Amiga is finally compiled by
[m68k-amigaos-gcc](https://github.com/AmigaPorts/m68k-amigaos-gcc), the GCC
toolchain that the AmigaPorts team keeps alive. Without it, Clorraine wouldn't
exist. When the first preview was ready, I wrote to them to say thank you, and
to ask whether they were happy for our installer to download their toolchain
straight from their own releases page.

A day later, the folks at AmigaPorts, who run the AmigaDev Discord, gave
Clorraine a home: its own
[#clorraine channel](https://discord.gg/7ckPjharmD), right next to the people
who build the toolchain it stands on. For a young project, I can't imagine a
better place to live. It's their house and their rules, and we're grateful
guests. Thank you.

## Lorraine, again

On an emulated Amiga 500 with half a megabyte of chip memory, a chrome ball
bounces over a neon horizon. It is written in a language named after the 1984
prototype that showed the first bouncing ball, and compiled by tools that AI
built with a human holding the pen.

<DocFigure
  src="/screenshots/boing.webp"
  alt="A chrome ball bouncing above a neon sunset grid on an Amiga 500 screen."
  caption="Boing: Neon Horizon, written in Clorraine, on an Amiga 500 in 32 colours."
/>

LorraineOS is still a checkerboard and a shelf of documents. Before it can
become more, I have to turn the AI into an OS developer, and myself into its
conductor. That is a different story, and I hope I can tell it some day.

Until then, I'll take Mike's advice. We may never be big, but we can try to be
beautiful, like a small bonsai.

## Try the developer preview

Clorraine is a developer preview: tested on real Kickstart ROMs, and still
changing. It runs on Linux x86_64 and Windows 11 x64; macOS is on the way.

- **Install** with one command. The [quick start](/guide/quick-start) takes you
  from the toolchain to a demo booting in FS-UAE. You bring your own licensed
  Kickstart ROM; Clorraine never bundles one.
- **Play first:** run the A500 demos [in your browser](/examples/).
- **Write code** in VS Code with the
  [Clorraine extension](https://marketplace.visualstudio.com/items?itemName=openlorraine.clorraine).
- **Read** the [documentation](/), the
  [language specification](https://github.com/OpenLorraine/clorraine/tree/main/spec),
  and the [known limitations](/guide/known-limitations).
- **Download** from the
  [releases page](https://github.com/OpenLorraine/clorraine/releases). Clorraine
  is open source under the Apache License 2.0, with an exception for compiler
  output.
- **Talk** to us in
  [#clorraine on the AmigaDev Discord](https://discord.gg/7ckPjharmD), and tell
  me what breaks.

::: info By the numbers, at the developer-preview release
| | |
|---|---|
| First commit → v1.0.0 | 14 September → 4 November 2026 |
| Commits | about 1,800 |
| Compiler / test code | about 97,600 / 189,000 lines of Rust |
| Rust tests | 4,500+ |
| Kickstart gates in FS-UAE | 18 |
| Plans | 100+ |
| Recorded design decisions | 700+ |
| Numbered defects found and fixed | 570+ |
:::

## Sources

- Amiga Corporation,
  [Amiga August 2026 Update](https://amiga.com/news/20260804-amiga-update)
- GenerationAmiga,
  [Full breakdown of the agreement](https://www.generationamiga.com/2026/08/05/amiga-and-hyperion-agreement-full-breakdown-of-amigaos-rights/);
  amiga-news.de,
  [Settlement publicly available](https://www.amiga-news.de/en/news/AN-2026-08-00028-EN.html)
- AmigaBill Live Q&A with Mike Battilana, 16 August 2026
  ([cleaned-up transcript by Steven Solie](https://solie.ca/amigabill-2026-08-16.html));
  The Oasis BBS on
  [This Week in Retro](https://theoasisbbs.com/this-week-in-retro-talks-amiga-deals-with-mike-battilana)
- [Amiga Inc. v. Hyperion VOF](https://dockets.justia.com/docket/washington/wawdce/2:2007cv00631/143245)
  (2007); Hyperion,
  [2009 settlement announcement](https://www.hyperion-entertainment.com/index.php/news/38-corporate/134-hyperion-entertainment-cvba-and-amiga-inc-reach-settlement)
- Wikipedia, [Amiga](https://en.wikipedia.org/wiki/Amiga); Ars Technica,
  [A history of the Amiga, part 2](https://arstechnica.com/gadgets/2007/08/a-history-of-the-amiga-part-2)
- CodeOps:
  [github.com/blendsdk/opencode-codeops](https://github.com/blendsdk/opencode-codeops)
