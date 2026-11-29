# Target Labs: Clorraine Amiga Developer

> **Document**: 03-02-target-labs.md
> **Parent**: [Index](00-index.md)

## Learner Setup and Pilots

Start from the released Linux install on a clean x86_64 learner setup.
Use the local FS-UAE build with licensed media appropriate to the lesson.

| Pilot staging route to qualify first | Local prerequisites and learner action |
|---|---|
| A500/KS1.3 PAL | Use licensed Kickstart 1.3 and a local boot floppy image. Stage the newly built Hunk executable on the learner's local floppy and boot it. Start from the mechanics of the existing Paddle floppy gate if its staging utility is suitable for the learner host; qualify that utility and version. |
| A1200/KS3.1 Workbench | Boot the learner's licensed Workbench 3.1 media with the matching Kickstart. Attach a separate, writable scratch directory drive, put the rebuilt executable there, and launch it from the guest Shell. Qualify this normal boot without the repository's private Workbench startup/post fixtures. |

Pin the released installer, FS-UAE and any staging utility; record the
effective CPU, RAM, chipset and video standard and the required local
media in the successful rehearsal. Missing licensed media blocks the setup;
only a reproduced learner tool or product failure triggers gap handling.
A mentor's Docker build or prebuilt binary does not prove this workflow.
Teach icon startup and ToolTypes separately
(AR-2, AR-4, AR-6, AR-7, AR-8, AR-10, AR-11, AR-17).

| Pilot | Curriculum entry and source seed | Test cases |
|---|---|---|
| A500 picture and sound edit | Lesson 3: use the [paddle source](../../examples/amiga/paddle.clo) to develop a small, repeatable visual and audio edit. Include the setup needed before lesson 2 is published. | ST-01, ST-03 |
| Workbench window repaint and cleanup | Lesson 51: A1200/KS3.1 Workbench. Use the [Workbench window example](../../examples/amiga/gui-showcase.clo) as a starting point. First prove the required event path in a minimal Clorraine program, then teach state-driven redraw and close/reopen in one session. Include prerequisite setup and a short introduction to the event loop. | ST-04, ST-06 |

The pilots are the first delivery work. Their evidence and publication
conditions are distinct (AR-8, AR-16, AR-17). Reuse the working lesson pages
in their numbered places as the surrounding material is released.

## Target Matrix

| Route | Guest and profile | Distinguishing evidence |
|---|---|---|
| Foundations, raster, games, Paula, classic Intuition/Exec (except lesson 51) | FS-UAE A500, 68000, OCS, KS1.3 PAL; `hosted-amiga-13` | Baseline gameplay, event and audio measurements on the A500 configuration. Higher-memory variants name their separate RAM requirement. |
| Release 2+ and ECS | FS-UAE A600, 68000, ECS, KS2.05; `hosted-amiga` | Workbench/service minima and an ECS display with an OCS control. |
| Workbench pilot, advanced app and native AGA | FS-UAE A1200, AGA, KS3.1; `hosted-amiga` | Workbench boot and interaction; distinct AGA depth and precision proof. |
| Timing comparison | Named FS-UAE PAL and NTSC guest configurations | Record actual video standard, frame intervals, and the separate audio timing effect. |
| RTG | FS-UAE A1200/KS3.1 with UAEGFX and the tested Picasso96 package | A chunky RTG result under the named licensed setup. No RTG hardware extrapolation. |

Record CPU, RAM, guest model, ROM/OS, display/timing standard, profile, and
tool versions with each run. Use the [published SDK evidence](../../docs/amiga-sdk/coverage.md)
as a starting point, then run the exact course exercise (AR-6, AR-9, AR-10).

## Track Dependencies

The curriculum route table defines the high-level learner order (AR-13).
Before publishing either lesson 39 or 51, update the Games and audio
route in `site/course/index.md`: lessons 48–50 and 52–55 are the classic
prerequisites for lesson 39. Label 51 as an A1200/KS3.1 Workbench exercise
and an optional redraw reference on the A500 route. The current preview's
48–55 span is not the runnable A500 prerequisite list (AR-6, AR-13, AR-16).

Respect these practical dependencies before marking an exercise ready
(AR-5, AR-11, AR-14, AR-15, AR-16):

| Branch | Dependency |
|---|---|
| Graphics and games | Foundations before raster/planar work; raster and controls before complete games. Lesson 39 uses the classic A500 Intuition material and proves cover/uncover and close on A500. Lesson 51 is a reference for the redraw concept, not a required Workbench run on the A500 route. The optional persistent score depends on DOS paths. |
| Sound | Sample playback and channel ownership before music integration. Qualify the smallest Clorraine playback route with the ST-17 fixture before authoring the integration exercise. A failed probe follows the gap process; the later demo sequence also depends on this proof. |
| Intuition and Workbench | Classic events and repaint before the Workbench UI. DOS paths and ILBM decoding before the save/reopen exercise. Exec signals and device I/O before the combined event loop. |
| BOOPSI | Attributes and keyboard events before notifications and class authoring. A standalone lesson can use a verified fixture before the build exercise. Use the private-class lifecycle below. |
| Chipsets and effects | Compare PAL and NTSC using the separate timing references in ST-18. Prove the chosen ECS feature and OCS control separately. AGA needs a native mode and effective palette test (ST-32); workshop interrupt and DMA checks are also separate (ST-34, ST-40). CPU-target proof and RTG proof are independent (ST-33, ST-46). |
| Packaging and capstones | Verify lessons 95–97 against earlier verified examples for each advertised route (ST-36), so they can ship without waiting for a capstone. Apply the same packaging procedure to the exact capstone builds and then check each track outcome separately (ST-43–45). |

## CPU Comparison

For lesson 84, first qualify the
[documented back-end opt-in](../../spec/17-codegen.md#L426): emit once from
the same `.clo` source and hosted profile with `clorraine emit`, and use the
pinned Amiga GCC to build the unchanged output with `-m68000` and `-m68020`.
Keep other flags and libraries equal. Pin a fixture whose relevant
disassembly makes the comparison useful. Log the effective flags and
disassembly and run each binary on the named guest. A 68000 build running
on A1200 is not a 68020 build test. If the route cannot be qualified, follow
AR-5 and AR-7; do not infer a driver feature from the lesson (ST-33; AR-6,
AR-9, AR-14).

## Bounded Workbench Exercises

- **ILBM Save As:** Use a controlled drawer and a staging file on the
  destination volume. Validate the input before writing. Check write counts,
  close the staging file, and reopen and validate its dimensions, pixels and
  edited palette. Publish only with a same-volume rename proved to refuse an
  existing destination. After error, remove only the staging file owned by
  that attempt; leave the original and any existing destination untouched.
  Prove the later-write failure after bytes reach the guest staging file,
  on disposable media (ST-23). If the smallest Clorraine route cannot meet
  it, follow AR-5 and AR-7 (GAP-14).
- **Private BOOPSI class:** Keep the class unnamed; install its dispatcher
  and construct instances by private class handle. Dispose instances before
  releasing the class. Inspect the
  [RKM class-creation procedure](https://bastya.net/AmigaDevDocs/lib_12.html)
  for the private handle and public-registration distinction. ST-26 checks
  an actual guest dispatch after setup returns (AR-12, AR-14; GAP-04).
- **ARexx caller:** First qualify an unchanged, permitted external verifier
  that can drive the Clorraine app. Pin its source or installed version and
  document the guest `RexxMast` setup and caller commands. The learner's app
  remains Clorraine. Without a qualifying verifier, keep lesson 62 planned.
  If the verifier is not a script, update the lesson and curriculum wording
  to name the actual caller before publishing. Supplying a new
  non-Clorraine fixture requires a separate, narrow user ruling
  (AR-7, AR-14, AR-16; GAP-18, ST-24).

## Failure Cases

Bound input sizes and check format, allocation, version and I/O failures
before use. Reject malformed assets without updating an existing output
file. Keep Workbench-owned arguments valid until copied or consumed, reply
once, reclaim owned messages, drain device completion before release, and
stop playback before freeing sample storage. Validate recoveries with the
normal learner route, including close/reopen. These checks belong to the
affected target labs and any separately scoped product specification
(AR-5, AR-7, AR-10, AR-11, AR-12, AR-14, AR-15; GAP-08/12/14/15/16/18).
