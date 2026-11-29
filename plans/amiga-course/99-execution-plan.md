# Execution Plan: Clorraine Amiga Developer

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-11-29 13:42
> **Progress**: 9/145 tasks (6%)
> **CodeOps Artifact Schema**: 1

## Implementation Phases

| Phase | Delivery | Tasks |
|---|---|---:|
| 1 | A500 picture and sound pilot | 8 |
| 2 | Workbench repaint pilot | 9 |
| 3 | Common foundations | 22 |
| 4 | Raster, games and sound | 33 |
| 5 | Classic Intuition and systems | 21 |
| 6 | Workbench, BOOPSI and library authoring | 21 |
| 7 | Chipsets and effects workshop | 20 |
| 8 | Packaging and capstones | 11 |

> **Execution rule:** This checklist is the sole task record. Mark a task `[~]`
> when implemented and `[x]` when verified, with the actual timestamp on the
> same line. Update Progress and Last Updated after each transition. Mark a
> blocker `[!]` with its reason. Resume the first in-progress task, then the
> first available unchecked task; do not bypass a dependency or a review.

**Read first:** [Lesson delivery](03-01-lesson-delivery.md),
[target labs and dependencies](03-02-target-labs.md), and
[ST cases and verification](07-testing-strategy.md). Lesson IDs and titles
come from the [public curriculum](../../site/course/index.md#full-curriculum).
In the task lines, `NN` identifies the lesson page `site/course/NN.md`
and, when needed, its example in `examples/amiga/course/NN/`.

### Working Rules

- Start both pilots before expanding foundations (AR-8, AR-17). The pilots
  and later track branches can progress independently of one another where
  dependencies allow. Coordinate guest runs; branch isolation does not
  isolate the SDK (AR-10).
- At the start of each phase record its baseline as directed by `exec-plan`.
  The two reviews in the delivery specification apply to each publishable
  lesson; the repository's phase review applies at each phase closeout.
- Write and run the phase's spec procedures before its lesson changes.
  Execute the applicable green cases for each changed lesson as well as the
  aggregate green task. Keep ready lessons moving through the publication
  path as soon as their own prerequisites, checks and reviews qualify
  (AR-10, AR-16). Phase completion is the course progress checkpoint.
- Follow the [source and publication handoffs](03-01-lesson-delivery.md#review-and-publication).
  The pilot checklists separate them. Before starting a later `Write NN`
  task, record its publication checkpoint in this checklist. Where new
  source or assets are required, verify and review them before integrating
  the source revision. After it is public, independently rehearse from
  that pin with the exact released installer. Check and review the page
  before integrating it with the index. Existing reachable pins can start
  at the publication handoff. Update phase counts if splitting adds a
  task; pass the phase aggregate at closeout. The first published lesson's
  site change includes the status updates tested in ST-07 (AR-10, AR-16).
- On a reproduced required-lab blocker, record its failing ST-38 procedure
  and classify it via [gap handling](03-01-lesson-delivery.md#gap-handling).
  List every affected task ID, including dependent lessons, publication
  and aggregate checks. Mark those tasks `[!]` with their specific blocker
  and retain their evidence. Keep independent tasks eligible. If resume
  order would still select an affected task or gated phase first, get an
  authorized checkpoint or checklist reorder before resuming independent
  work. Do not leave a blocked prerequisite marked `[~]` and try to skip
  past it, or record a failing aggregate as complete. After a separate fix,
  rerun ST-38 and the applicable lesson proofs before reopening dependent
  tasks (AR-5, AR-7, AR-14, AR-16).
- **Task verify**: Use `make site-check` for site changes, plus the
  applicable written target/learner cases for changed exercises. Use the
  [full gate](07-testing-strategy.md#verification) at phase closeout and
  before publication or integration as required by the repository.

## Phase 1: A500 Picture and Sound Pilot

> **Lenses**: Amiga target, learner walkthrough, audio lifetime
> **Reasoning**: high — first clean-host path to a different guest than the installer default
> **Phase baseline tree**: 81e1d5a627b0ea132e23d01a65e223b703c042c0
> **Scope mode**: strict
> **Expected modification set**: A500 procedures and evidence under
> `plans/amiga-course/tests/`, phase and roadmap records, lesson 03 and its
> source/assets, the curriculum index, and first-release status in the site's
> configuration, homepage, and public roadmap. Update both known-limitations
> pages when the released-target probes expose a product limitation.

### Step 1.1: Specification Tests

- [x] 1.1.1 [spec-author] Write ST-01 and ST-03 and the applicable ST-07/37 checks — `tests/a500-pilot.spec.test.md`. ✅ (completed: 2026-11-29 11:47)
- [x] 1.1.2 Run red from the released tools using the local A500 boot floppy staging route in the target spec; record setup prerequisites and the first failed step or baseline pass — `tests/a500-pilot.spec.test.md`. ✅ (completed: 2026-11-29 11:54)

### Step 1.2: Implementation

- [x] 1.2.1 Write and stage lesson 03 using the pilot contract; prove the A500 route in Clorraine — `site/course/03.md`, `examples/amiga/course/03/` (GAP-01). ✅ (completed: 2026-11-29 12:09)
- [x] 1.2.2 Run the pilot cases green with the lesson source and named guest — `tests/a500-pilot.spec.test.md`. ✅ (completed: 2026-11-29 12:40)

### Step 1.3: Implementation Tests & Hardening

- [x] 1.3.1 Check the actual audio and display teardown and rerun paths — `tests/a500-pilot.impl.test.md`. ✅ (completed: 2026-11-29 12:43)
- [x] 1.3.2 Verify the development candidate on Linux and record the existing Paddle gate comparison — `tests/a500-pilot.impl.test.md`. ✅ (completed: 2026-11-29 12:50)
- [x] 1.3.3 Verify and review lesson 03 source and assets. Build the source-only integration candidate and check that lesson 03 is absent as both a direct route and a sitemap entry. Record the durable public source revision after authorized integration — `examples/amiga/course/03/` (AR-1, AR-16). ✅ (completed: 2026-11-29 13:01)
- [!] 1.3.4 Independently rehearse on Linux from the reachable source pin with the exact released installer; verify and publish the page and index link together once ready — `site/course/03.md`, `site/course/index.md` (AR-16). Blocked: owner redistribution clearance for the two exact WebMs. Independent rehearsal and private publication dry run passed.

**Verify**: `make sdk-a500-paddle`, `make site-check`, ST-01, ST-03 and applicable ST-07/37, `make verify`.

## Phase 2: Workbench Repaint Pilot

> **Lenses**: Amiga target, events and cleanup, learner walkthrough
> **Reasoning**: high — the installed runner skips Workbench and a static capture cannot prove repaint
> **Authorized checkpoint**: Phase 2 can proceed while task 1.3.4 waits
> for owner clearance (AR-19). Phase 3 still follows both pilots.
> **Phase baseline tree**: e563856ba37aa48a78d02814a71f2d419c818603
> **Scope mode**: strict
> **Expected modification set**: Workbench procedures and evidence under
> `plans/amiga-course/tests/`, phase and roadmap records, lesson 51 and its
> source/assets, and curriculum and applicable first-release status.
> Update both known-limitations pages for any confirmed user-facing limit.

### Step 2.1: Specification Tests

- [x] 2.1.1 [spec-author] Write ST-04 and ST-06 and the applicable ST-07/37 checks — `tests/workbench-pilot.spec.test.md`. ✅ (completed: 2026-11-29 13:28)
- [x] 2.1.2 Run red from the released tools with normal licensed Workbench boot, scratch directory drive and guest Shell launch. Probe guest expose, true size change and learner-controlled redraw with the smallest Clorraine window; record the first failure — `tests/workbench-pilot.spec.test.md` (GAP-02). ✅ (completed: 2026-11-29 13:42; expected red confirmed)

### Step 2.2: Implementation

- [!] 2.2.1 Write lesson 51 and its edit, expose, resize and close path — `site/course/51.md`, `examples/amiga/course/51/` (GAP-01/02/07). Blocked: separately approved SDK support for exposure-driven drawing and native Workbench window resize (GAP-02, AR-20).
- [!] 2.2.2 Run the pilot cases green with the lesson source and named guest — `tests/workbench-pilot.spec.test.md`. Blocked: lesson 51 and a passing ST-38 rerun (2.2.1).

### Step 2.3: Implementation Tests & Hardening

- [!] 2.3.1 Check the app's actual redraw, message handling and resource release paths — `tests/workbench-pilot.impl.test.md`. Blocked: working lesson 51 redraw and resize (2.2.2).
- [!] 2.3.2 Verify the development candidate on Linux and record the Workbench gate comparison — `tests/workbench-pilot.impl.test.md`. Blocked: verified lesson 51 candidate (2.3.1).
- [!] 2.3.3 Verify and review lesson 51 source and assets, then record their durable public revision after authorized integration — `examples/amiga/course/51/` (AR-1, AR-16). Blocked: verified lesson 51 source and assets (2.3.2).
- [!] 2.3.4 Independently rehearse on Linux from the reachable source pin with the exact released installer; verify and publish the page and the A1200 lesson label and A500 route correction from the target spec — `site/course/51.md`, `site/course/index.md` (AR-6, AR-16). Blocked: public source pin (2.3.3) and a released SDK that passes ST-38.
- [!] 2.3.5 Review the two pilot walkthroughs for repeated authoring issues and record whether a reusable teaching skill would address them — pilot review evidence. Blocked: the independent Workbench walkthrough (2.3.4).

**Verify**: `make sdk-a1200-workbench`, `make site-check`, ST-04, ST-06 and applicable ST-07/37, `make verify`.

## Phase 3: Common Foundations

> **Lenses**: Amiga target, compiler and language, static web, asset format
> **Reasoning**: high — foundations establish the workflow and assumptions reused throughout

### Step 3.1: Specification Tests

- [ ] 3.1.1 [spec-author] Write lesson cases from ST-07–11 and ST-37; reuse pilot proof for lesson 03 — `tests/foundations.spec.test.md`.
- [ ] 3.1.2 Run red on the unimplemented lesson paths and justify any baseline passes — `tests/foundations.spec.test.md`.

### Step 3.2: Implementation

- [ ] 3.2.1 Write 01, browser or capture orientation with separately verified public payloads (ST-08, ST-37, GAP-11).
- [ ] 3.2.2 Write 02, Clorraine and emulator setup (GAP-01).
- [ ] 3.2.3 Write 04, first debugger frame (GAP-10).
- [ ] 3.2.4 Write 05, CPU and custom chips.
- [ ] 3.2.5 Write 06, 68000 registers and addressing.
- [ ] 3.2.6 Write 07, byte order and alignment.
- [ ] 3.2.7 Write 08, calls, stack frames and executable layout.
- [ ] 3.2.8 Write 09, Clorraine types and modules.
- [ ] 3.2.9 Write 10, ownership, borrowing and handles.
- [ ] 3.2.10 Write 11, trace the AmigaOS library call (GAP-10).
- [ ] 3.2.11 Write 12, first screen and picture.
- [ ] 3.2.12 Write 13, one-bitplane silhouette.
- [ ] 3.2.13 Write 14, bitplane indices and palettes.
- [ ] 3.2.14 Write 15, original art and dithering.
- [ ] 3.2.15 Write 16, stride, masks and clipping.
- [ ] 3.2.16 Write 17, ILBM and ByteRun1 input.
- [ ] 3.2.17 Write 18, art packaging and Chip RAM budget.
- [ ] 3.2.18 Run the foundations checks green — `tests/foundations.spec.test.md`.

### Step 3.3: Implementation Tests & Hardening

- [ ] 3.3.1 Check failure paths in the actual setup and art-loading examples — `tests/foundations.impl.test.md`.
- [ ] 3.3.2 Verify the phase and curriculum entry points, including lesson 03 in sequence — `tests/foundations.impl.test.md`.

**Verify**: `make sdk-a500-smoke`, `make site-check`, ST-07–11 and ST-37, `make verify`.

## Phase 4: Raster, Games and Sound

> **Lenses**: Amiga target, audio timing and ownership, module format
> **Reasoning**: high — graphics, input and audio must agree with visible and audible evidence

### Step 4.1: Specification Tests

- [ ] 4.1.1 [spec-author] Write the applicable ST-12–14 and ST-16–18 checks — `tests/game-audio.spec.test.md`.
- [ ] 4.1.2 Run red before each new exercise; qualify the minimal ST-17 playback and cue route before lesson 46 and preserve evidence for unresolved playback or scroll failures — `tests/game-audio.spec.test.md`.

### Step 4.2: Implementation

- [ ] 4.2.1 Write 19, raster beam and blanking.
- [ ] 4.2.2 Write 20, Copper instructions.
- [ ] 4.2.3 Write 21, scanline palette effect.
- [ ] 4.2.4 Write 22, bitmap copies.
- [ ] 4.2.5 Write 23, shifted and masked blits.
- [ ] 4.2.6 Write 24, hidden frame and flip.
- [ ] 4.2.7 Write 25, frame measurement and tearing.
- [ ] 4.2.8 Write 26, input devices.
- [ ] 4.2.9 Write 27, hardware sprite.
- [ ] 4.2.10 Write 28, attachment and collision.
- [ ] 4.2.11 Write 29, sprite versus blitter object.
- [ ] 4.2.12 Write 30, tile map.
- [ ] 4.2.13 Write 31, coarse and fine scroll (GAP-05).
- [ ] 4.2.14 Write 32, dual playfields (GAP-05).
- [ ] 4.2.15 Write 33, game loop boundaries.
- [ ] 4.2.16 Write 34, fixed-point movement.
- [ ] 4.2.17 Write 35, collision rules.
- [ ] 4.2.18 Write 36, game states.
- [ ] 4.2.19 Write 37, scoring.
- [ ] 4.2.20 Write 38, levels and enemies.
- [ ] 4.2.21 Write 40, deterministic input replay.
- [ ] 4.2.22 Write 41, signed 8-bit sample.
- [ ] 4.2.23 Write 42, pitch and sample period.
- [ ] 4.2.24 Write 43, `audio.device` start and stop.
- [ ] 4.2.25 Write 44, audio channels and sound-effect priority.
- [ ] 4.2.26 Write 45, original ProTracker module.
- [ ] 4.2.27 Write 46, music with gameplay sound, after the channel and timing proof (ST-17, GAP-08).
- [ ] 4.2.28 Write 47, PAL/NTSC sound and buffer cleanup using the independent timing and pitch checks (ST-17/18, GAP-08).
- [ ] 4.2.29 Run the raster, game, and audio checks green — `tests/game-audio.spec.test.md`.

### Step 4.3: Implementation Tests & Hardening

- [ ] 4.3.1 Check actual game boundary and replay conditions, timing, channel ownership and cleanup — `tests/game-audio.impl.test.md`.
- [ ] 4.3.2 Verify the phase; preserve the target records for the later workshop — `tests/game-audio.impl.test.md`.

**Verify**: `make sdk-a500-boing`, `make sdk-a500-sprites`, `make sdk-a500-paddle`, applicable ST-12–14 and ST-16–18, `make site-check`, `make verify`.

## Phase 5: Classic Intuition and Systems

> **Lenses**: Amiga target, concurrency, native event and device lifetime
> **Reasoning**: high — correct close paths and ownership must hold under real user input

### Step 5.1: Specification Tests

- [ ] 5.1.1 [spec-author] Write ST-15, ST-19, ST-27–29 and ST-42 — `tests/systems.spec.test.md`.
- [ ] 5.1.2 Run red and record which baseline API checks the existing gates already prove — `tests/systems.spec.test.md`.

### Step 5.2: Implementation

- [ ] 5.2.1 Write 48, classic screen and window.
- [ ] 5.2.2 Write 49, IDCMP event and reply.
- [ ] 5.2.3 Write 50, `RastPort` and layers.
- [ ] 5.2.4 Write 52, font metrics and fallback.
- [ ] 5.2.5 Write 53, basic controls.
- [ ] 5.2.6 Write 54, menus and requesters, with distinct A500 mouse-selected actions, shortcut and requester checks (ST-42).
- [ ] 5.2.7 Write 55, startup failure and shutdown.
- [ ] 5.2.8 Write 39, game in an A500 Intuition window with its own redraw and close proof; include the curriculum route correction in this lesson's publication checks (ST-15).
- [ ] 5.2.9 Write 70, DOS path and saved score.
- [ ] 5.2.10 Write 71, directory and asset iteration (GAP-17).
- [ ] 5.2.11 Write 72, versioned library opening.
- [ ] 5.2.12 Write 73, Exec message and reply.
- [ ] 5.2.13 Write 74, signal and queue handling.
- [ ] 5.2.14 Write 75, tasks, processes and the hosted context (GAP-09).
- [ ] 5.2.15 Write 76, device I/O request.
- [ ] 5.2.16 Write 77, I/O cancellation and completion.
- [ ] 5.2.17 Run classic app and systems checks green — `tests/systems.spec.test.md`.

### Step 5.3: Implementation Tests & Hardening

- [ ] 5.3.1 Check edge input, deferred completion and cleanup for the implemented examples — `tests/systems.impl.test.md`.
- [ ] 5.3.2 Verify the phase and the route labels; reference lesson 51 for the redraw concept without requiring an A1200 boot for lesson 39 — `tests/systems.impl.test.md`, `site/course/index.md`.

**Verify**: `make sdk-a500-gui`, `make sdk-a500-text`, `make sdk-a500-diskfont`, `make sdk-a500-exec`, ST-15, ST-19, ST-27–29 and ST-42, `make site-check`, `make verify`.

## Phase 6: Workbench, BOOPSI and Library Authoring

> **Lenses**: Amiga target, concurrency, ABI, compatibility, file-format integrity
> **Reasoning**: high — native event, startup, dispatch and save paths have unproved support

### Step 6.1: Specification Tests

- [ ] 6.1.1 [spec-author] Write ST-20–26, ST-30, ST-41 and ST-47 — `tests/workbench.spec.test.md`.
- [ ] 6.1.2 Run red on the learner examples; qualify the unchanged external verifier for ST-24 before lesson 62. Capture first failing steps and coordinate separate support decisions — `tests/workbench.spec.test.md`.

### Step 6.2: Implementation

- [ ] 6.2.1 Write 56, public Workbench screen.
- [ ] 6.2.2 Write 57, GadTools with two Workbench appearance settings and every control exercised (ST-20).
- [ ] 6.2.3 Write 58, ASL file requester with separate selection and cancel proof (ST-41).
- [ ] 6.2.4 Write 59, project icon and ToolTypes (GAP-16).
- [ ] 6.2.5 Write 60, Workbench icon drops (GAP-12).
- [ ] 6.2.6 Write 61, palette edit and bounded ILBM Save As with reopen and failed-write preservation proof (ST-23, GAP-14).
- [ ] 6.2.7 Write 78, combined window, AppMessage and timer loop, with idle and overlapping-event checks (ST-47, GAP-15).
- [ ] 6.2.8 Write 62, external ARexx commands after the verifier qualifies. Match the published lesson and curriculum wording to the verified caller; without one keep the lesson planned (ST-24, GAP-18).
- [ ] 6.2.9 Write 63, objects and classes.
- [ ] 6.2.10 Write 64, BOOPSI tag lists (GAP-03).
- [ ] 6.2.11 Write 65, keyboard-driven numeric gadget (GAP-03).
- [ ] 6.2.12 Write 66, notification to dispatcher trace (GAP-04).
- [ ] 6.2.13 Write 67, attributes and methods for the private class (GAP-04).
- [ ] 6.2.14 Write 68, create the unnamed private class and install the Clorraine dispatcher; clarify its private scope in the curriculum before publishing the page (ST-26, GAP-04).
- [ ] 6.2.15 Write 69, instances, superclass and teardown, with Intuition-initiated dispatch after setup (ST-26, GAP-04).
- [ ] 6.2.16 Write 79, build and call the AmigaOS library (GAP-13).
- [ ] 6.2.17 Run the Workbench, class, and library checks green — `tests/workbench.spec.test.md`.

### Step 6.3: Implementation Tests & Hardening

- [ ] 6.3.1 Check the actual application state and close paths against failed writes, pending events and repeated opens — `tests/workbench.impl.test.md`.
- [ ] 6.3.2 Verify the phase and the A600/A1200 minimum claims with separate target evidence — `tests/workbench.impl.test.md`.

**Verify**: `make sdk-a600-services`, `make sdk-a1200-workbench`, `make sdk-a1200-ks30-addons`, `make sdk-a1200-addons`, ST-20–26, ST-30, ST-41 and ST-47, `make site-check`, `make verify`.

## Phase 7: Chipsets and Effects Workshop

> **Lenses**: Amiga target, timing, hardware lifecycle
> **Reasoning**: high — mode, palette and hardware state need independent guest evidence

### Step 7.1: Specification Tests

- [ ] 7.1.1 [spec-author] Write the timing and hardware/effect cases ST-18, ST-31–35, ST-40 and ST-46 — `tests/chipsets.spec.test.md`.
- [ ] 7.1.2 Run the red comparisons and negative controls. Qualify the direct CPU build route from the target spec before authoring lesson 84 — `tests/chipsets.spec.test.md`.

### Step 7.2: Implementation

- [ ] 7.2.1 Write 80, PAL/NTSC port of the timing exercise (GAP-08).
- [ ] 7.2.2 Write 81, ECS feature and OCS comparison (GAP-05).
- [ ] 7.2.3 Write 82, eight-plane native AGA display with the bit-7 pixel comparison and independently identified native mode (ST-32, GAP-05).
- [ ] 7.2.4 Write 83, least-significant-bit proof in each effective AGA palette component (ST-32, GAP-05).
- [ ] 7.2.5 Write 84, 68000 and 68020 builds with verified compiler selection, disassembly and guest evidence (ST-33).
- [ ] 7.2.6 Write 85, chunky Picasso96 display with independent RTG proof (ST-46).
- [ ] 7.2.7 Write 86, compatibility and observed fallbacks (ST-31, ST-46).
- [ ] 7.2.8 Write 87, display ownership and DMA restoration from a distinguishing initial state (ST-40, GAP-06).
- [ ] 7.2.9 Write 88, interrupt lifecycle with independently counted before, during and after windows (ST-34, GAP-06).
- [ ] 7.2.10 Write 89, palette cycling.
- [ ] 7.2.11 Write 90, Extra Half-Brite and Hold-And-Modify.
- [ ] 7.2.12 Write 91, chunky-to-planar conversion.
- [ ] 7.2.13 Write 92, starfield.
- [ ] 7.2.14 Write 93, perspective floor.
- [ ] 7.2.15 Write 94, demo timing to tracker music (GAP-08).
- [ ] 7.2.16 Run chipset and workshop checks green — `tests/chipsets.spec.test.md`.

### Step 7.3: Implementation Tests & Hardening

- [ ] 7.3.1 Check the actual mode detection, interrupt removal, state restoration and fallback paths — `tests/chipsets.impl.test.md`.
- [ ] 7.3.2 Verify the phase and the distinct ECS, AGA, NTSC and RTG evidence — `tests/chipsets.impl.test.md`.

**Verify**: `make sdk-a500-fault-cleanup`, `make sdk-a1200-rtg`, ST-18, ST-31–35, ST-40 and ST-46, `make site-check`, `make verify`.

## Phase 8: Packaging and Capstones

> **Lenses**: Asset rights, format and compatibility, site publication, target boot
> **Reasoning**: high — the release evidence must match the exact bytes learners receive

### Step 8.1: Specification Tests

- [ ] 8.1.1 [spec-author] Write the earlier-example packaging and per-capstone cases ST-36/37/39, ST-43–45 and ST-48, plus ST-07/08 publication checks. Include ST-38 evidence only for separately approved fixes that occurred — `tests/edition.spec.test.md`.
- [ ] 8.1.2 Run red with a runnable but wrong candidate built from an earlier example (ST-48); verify the actual release checks reject it because of the wrong pin or contents — `tests/edition.spec.test.md`.

### Step 8.2: Implementation

- [ ] 8.2.1 Write 95, build and measure a release of an earlier verified example (ST-36).
- [ ] 8.2.2 Write 96, package earlier verified examples for each advertised disk or Workbench route and record exact-payload rights (ST-08, ST-36/37, GAP-11).
- [ ] 8.2.3 Write 97, verify those earlier example packages in clean named guests, with physical evidence only if claimed (ST-36).
- [ ] 8.2.4 Write 98, original demo capstone; run packaging and motion/frame-budget acceptance on its exact package (ST-36, ST-43).
- [ ] 8.2.5 Write 99, playable game capstone; run packaging and control, score, restart and asset acceptance on its exact package (ST-36, ST-44).
- [ ] 8.2.6 Write 100, Workbench Palette Inspector capstone; run packaging and ILBM edit/save/reopen acceptance on its exact package (ST-36, ST-45).
- [ ] 8.2.7 Run the exact release candidate and route checks green, including rejection of the wrong runnable package — `tests/edition.spec.test.md`.

### Step 8.3: Implementation Tests & Hardening

- [ ] 8.3.1 Check the actual release archive contents, cold boots, edition pins and recovery — `tests/edition.impl.test.md`.
- [ ] 8.3.2 Verify edition and public routes; record the clean learner rehearsals and full verification — `tests/edition.impl.test.md`, `site/course/index.md`.

**Verify**: ST-07/08, ST-36/37/39, ST-43–45 and ST-48, plus prior ST-38 cases where applicable, named capstone target runs, `make site-check`, `make verify`.

## Dependencies and Completion

Phases 1 and 2 precede Phase 3. Phase 4 and the classic systems work in Phase 5
use the foundations. Lesson 39 also needs the earlier game exercises.
The open Phase 1 and Phase 2 publication gates hold the start of Phase 3
(3.1.1) and the phases that depend on it. GAP-02's A1200 result does not
substitute for lesson 39's separate A500 redraw proof (5.2.8, ST-15).
Phase 6 uses Phase 5 and the ILBM foundation, and Phase 7 uses earlier
graphics and audio proof. In Phase 8, lessons 95–97 need earlier verified
examples for their advertised routes. Each capstone needs its own verified
track; neither the packaging lessons nor an independent capstone waits for
all three capstones to ship. Individual lesson publication follows AR-16.

Completion requires the [requirements](01-requirements.md) and the
[verification gates](07-testing-strategy.md#verification) on the tested
edition, all tasks verified, independent reviews closed, and project
limitations and public documentation checked against the delivered course.
