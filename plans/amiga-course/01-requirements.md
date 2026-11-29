# Requirements: Clorraine Amiga Developer

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)
> **Requirement**: REQ-AMIGA-COURSE

The [public numbered curriculum](../../site/course/index.md#full-curriculum)
owns the lesson inventory. The [register](00-ambiguity-register.md) owns the
approved choices. Each requirement below traces to those choices.

## Functional Requirements

| ID | Required outcome | Authority |
|---|---|---|
| R1 | Browse the course by numbered part and follow an ordered route to a demo, game, or Workbench Palette Inspector. Find each released lesson from the curriculum. | AR-1, AR-13, AR-16 |
| R2 | Follow a practical lesson from prerequisites to running Clorraine source, observe the result, then make a change with a checkable effect. Learn the Amiga chips, timing, OS services, and 68000 execution through the same work. | AR-3, AR-6, AR-13, AR-14 |
| R3 | Rehearse the A500 game/audio and AmigaOS window pilots before scaling course authoring. | AR-2, AR-8, AR-17 |
| R4 | Build Amiga graphics and playable games with sound. Demonstrate ECS and native AGA features, ProTracker integration and a focused PAL/NTSC comparison. | AR-6, AR-9, AR-15 |
| R5 | Build with classic Intuition, Workbench, GadTools and BOOPSI; use AmigaDOS, Exec and devices. Build and test one private palette-swatch class and use the Palette Inspector to edit and save ILBM images. | AR-3, AR-11, AR-12, AR-14 |
| R6 | Try eligible demos in Copperline. Where it cannot deliver the lesson result, see or hear a target capture with its provenance labelled. Read the course without licensed media. | AR-4, AR-6 |
| R7 | Trace any required-lab blocker to a reproducible case and a separate product decision. Resume dependent work only after rerunning the blocked lab successfully. | AR-5, AR-7, AR-14 |
| R8 | Obtain the tested source, tools and assets for each published lesson and tell which builds and target routes have actually been verified. Ship and rehearse all three capstones. | AR-1, AR-2, AR-6, AR-10, AR-16, AR-17 |

## Scope Boundaries

- Keep examples, exercises and their course-side support in Clorraine.
  Teach 68000 behaviour with debugger and disassembly views (AR-14).
- Teach freestanding development as a contrast to hosted AmigaOS. Bootable
  LorraineOS labs and general-purpose BOOPSI class syntax are outside this
  plan (AR-3, AR-12).
- The tracker exercise owns the composition and integration, not the
  implementation or adoption of a replay engine (AR-15). Product changes
  and new dependencies require their own approval (AR-7).
- No required physical hardware. Claims about particular hardware, timing,
  display modes or frame budgets must be limited to the evidence from the
  named configuration (AR-6).

## Acceptance

The [testing strategy](07-testing-strategy.md) owns the checkable acceptance
cases. A lesson may ship before the rest of its part (AR-16). The course
edition is complete once the whole numbered curriculum and three capstones
pass their checks and the edition passes AR-10.
