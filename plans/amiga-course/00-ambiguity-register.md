## Ambiguity Register: Clorraine Amiga Developer — Zero to Hero

> **Status**: ✅ GATE PASSED — all 17 items resolved
> **Last Updated**: 2026-11-29 08:23 CET

**Planning target:** The full visual-first Amiga development course for experienced programmers, with all learner examples and labs in Clorraine. The [public curriculum preview](../../site/course/index.md) is the current, numbered topic inventory.

**Context artifacts:** The learner site, SDK registry and target gates, language specification, current compiler and standard library, CLI guides and known limitations, Copperline integration, and classic Amiga hardware and AmigaOS references.

**Modification set:** This course plan in `plans/amiga-course/`. Product changes found while building the course require separate scope approval. Work stays in the `amiga-course` worktree, and runs that use the shared Docker and FS-UAE setup are coordinated with the compiler session.

**Confirmation:** The user confirmed the eight initial recommendations, entries 1–3 and 6–10 below. Entries 4, 5, and 11–13 were resolved by earlier instructions. The direction to teach with Clorraine and omit C examples resolves AR-14 and updates the delivery of AR-3 and AR-12. The user chose per-lesson publication in AR-16 and accepted AR-15 and AR-17. The later “that is better” confirmed the proposed Linux-only first edition and supersedes the Windows rehearsal requirement in AR-2 and AR-17. This repository register carries forward the earlier OpenCode discovery record.

| # | Category | Ambiguity / gap | Options presented | User decision | Status |
|---|---|---|---|---|---|
| 1 | Scope | Publication home and edition identity | Existing site and repository with edition pins; separate publication | Confirmed: use the existing Clorraine VitePress site and repository. Pin the course source, build tools, and lab assets per edition. | ✅ Resolved |
| 2 | Integration | Learner host for the first edition | Verify Linux only; verify Linux and Windows | User confirmed a Linux-only first edition. Test and document the learner edit-to-boot workflow on Linux x86_64. | ✅ Resolved |
| 3 | Feature | Systems track depth | Hosted AmigaOS and Workbench; also require bootable freestanding LorraineOS work | Confirmed: deliver hosted AmigaOS systems lessons and a Workbench capstone in Clorraine (AR-14). Explain freestanding development; bootable LorraineOS labs are separate scope. | ✅ Resolved |
| 4 | Compliance | Public demos and media fallback | Qualify Copperline per demo and use FS-UAE captures when live playback is unavailable | The user specifically requested live Copperline demos if possible and FS-UAE screenshots otherwise. | ✅ Resolved |
| 5 | Behaviour | Blocking product gaps | Close the blocker and rerun the lab before continuing dependent work | The user explicitly required that gaps and shortcomings be fixed or supported before dependent course work proceeds. | ✅ Resolved |
| 6 | Non-functional | Guest baselines and hardware evidence | Named FS-UAE matrix and evidence for hardware claims; require a physical-machine release matrix | Confirmed: A500/OCS/KS1.3 PAL, A600/ECS/KS2.05, A1200/AGA/KS3.1, plus a focused NTSC exercise. Provide physical-machine evidence for any physical-machine claim. | ✅ Resolved |
| 7 | Technical | Authorization for discovered product work | Scope confirmed blockers separately; preauthorize bounded product work | Confirmed: give each confirmed required-lab blocker a separately scoped fix or support decision. Verify the failure and rerun the lab after the fix before resuming dependent work. | ✅ Resolved |
| 8 | Learner experience | First delivery | Pilot a visual game/audio lab and a hosted application; build the full foundations first | Confirmed: build the A500 game/audio and AmigaOS window pilots before expanding the common foundation. | ✅ Resolved |
| 9 | Scope | Minimum advanced graphics and audio outcomes | Require working ECS, AGA, and ProTracker labs; use current supported examples with conceptual advanced examples | Confirmed: require a working ECS feature, a native AGA feature, and verified ProTracker playback in the full course. | ✅ Resolved |
| 10 | Non-functional | Verification | Site build, named target testing, clean-host rehearsal, full repository gate | Confirmed: use `make site-check`, the lab's named target runs, clean-host learner rehearsals, and the full `make verify` repository gate. | ✅ Resolved |
| 11 | Feature | Intuition and BOOPSI application coverage | A practical native application sequence spanning classic Intuition and Release 2+ | User explicitly requested how to build Intuition and BOOPSI apps. | ✅ Resolved |
| 12 | Scope | Custom BOOPSI class | Prototype one private palette-swatch class | The private class remains the approved prototype. Learners build it in Clorraine (AR-14). Any missing ABI or library support is a separate product decision. A general class API or language change is outside this approval. | ✅ Resolved |
| 13 | Learner experience | Make the planned course visible | A Coming Soon page with a complete sequenced curriculum and links to existing demos | User asked for the curriculum up front, citing Racing the Beam. The [local preview](../../site/course/index.md) has already passed the site build and independent review. | ✅ Resolved |
| 14 | Scope | Language of examples and required labs | Course examples, lab solutions and any course-side support code use Clorraine; alternatively, include native comparisons and adapters. | The user rejected C examples and directed the course to teach Amiga programming in Clorraine. Reproduce any blocked lab and investigate the smallest Clorraine compiler or library change needed. Use 68000 disassembly to teach the machine without requiring learners to write or link another language. | ✅ Resolved |
| 15 | Feature | What learners implement in the ProTracker playback lab | Compose and integrate a tune; also write the replay logic for the course module. | User accepted the recommendation: learners compose and integrate a tune and verify timing, sound-effect interaction and cleanup. Writing the replay engine is outside the exercise. Prove the smallest Clorraine route under AR-14. | ✅ Resolved |
| 16 | Learner experience | When verified lessons become public | Per-lesson publication as soon as ready; publish verified batches after both pilots; publish a complete edition at once. | The user said to “publish lessons as soon as any is ok to publish”. Publish each usable, verified lesson when it is ready, without waiting for its batch, the other pilot, or the full edition. Keep unfinished lessons marked planned. | ✅ Resolved |
| 17 | Non-functional | Evidence required to pass the pilot milestone | Independent clean-host rehearsals, with learner platform coverage governed by AR-2. | Independently rehearse both pilots from the written steps on Linux. On A500/KS1.3 PAL, an edit changes the paddle lab's visible and audible result. On A1200/KS3.1 in booted Workbench, an edit changes the window's output, which redraws after uncover and resize; the window closes and reopens in the same guest session. Each pilot can publish when its own checks pass (AR-16). | ✅ Resolved |

### Resolution notes

- **AR-1:** The site already hosts executable examples, matches its editor grammar, and deploys from `main`. The course preview has an existing home, Amiga sidebar, and public roadmap link.
- **AR-2:** The current public starter launches A1200/KS3.1. That does not establish A500/KS1.3 behaviour. The maintained Docker gates are not clean-installed learner workflows. Linux-only applies to course learner instructions and rehearsals; the project's product support and full verification still follow AR-10.
- **AR-3:** Hosted AmigaOS, direct custom-chip programming, and the freestanding LorraineOS ABI are distinct environments.
- **AR-4:** The current site player is pinned to Copperline 1.1.0 and A500/PAL with AROS, and is muted. Its save states include AROS ROM bytes. Checked-in ADFs contain a matching 38-byte `boot1x` sequence whose redistribution provenance was not established. A public payload must qualify independently; FS-UAE output for motion and audio requires more than a still.
- **AR-5:** Course objectives stay visible when blocked. A media publication issue can change the delivery method without proving a product defect.
- **AR-6:** Record the build profile, guest chipset and CPU, RAM, timing standard, ROM/OS revision, and which evidence came from browser, named emulation, or hardware.
- **AR-7:** Record a minimal reproduction, expected result, observed result, affected objective and target, and owner before proposing product changes.
- **AR-8:** Each pilot must prove the learner can edit, build, boot, and observe the relevant result.
- **AR-9:** The current native display is limited to five planes and RGB4. An eight-plane bitmap or an OCS program running on the A1200 does not prove native AGA. The existing audio SDK proves sample playback; no native ProTracker player was identified in the SDK.
- **AR-10:** `Makefile:296` and `Makefile:463` own the detected full and site checks. The other session uses the original checkout and its SDK setup; a separate Git worktree does not isolate Docker projects or host-wide emulator checks.
- **AR-11:** Grow one useful app across classic Intuition, Workbench and GadTools, then BOOPSI. Use the existing `strgclass` gate as evidence for set/get and disposal only; prove real keyboard editing, event routing, exposure, and resize separately.
- **AR-12:** The [Commodore BOOPSI chapter](https://bastya.net/AmigaDevDocs/lib_12.html) distinguishes using a built-in object from implementing a class dispatcher. Test the dispatcher ABI, callback lifetime, fallback to the superclass, and teardown before publishing the lab. The native adapter from the initial proposal is no longer a course deliverable. If a small ABI bridge is needed inside the SDK, justify and scope it separately after reproducing the blocker.
- **AR-13:** [Racing the Beam](https://blendsdk.github.io/racing-the-beam/) is the precedent for the numbered course map, exact commands, visible results, exercises, and explicit lesson status.
- **AR-14:** Try existing Clorraine language and library features first. Record the smallest failing Clorraine program when support is missing. Any separately approved compiler, runtime, or SDK change must be exercised through a Clorraine-facing interface; generated C and native runtime internals are not learner source.
- **AR-15:** A ProTracker `.mod` stores instruments as samples and music as patterns of notes and effects. Replay code turns those patterns into timed Paula playback. The [audio API](../../stdlib/std.amiga.audio.clo#L53) plays individual samples. Teaching integration lets learners put music and sound effects into a program while learning about timing and channel limits. Writing the replayer would add parsing and playback semantics to the lesson. No player implementation or dependency has been selected.
- **AR-16:** Publication is per lesson. Apply the evidence and media checks in AR-4, AR-6, and AR-10 to the lesson and its advertised routes, and make its required prerequisites available. The [Pages workflow](../../.github/workflows/docs.yml#L3) deploys site changes from `main` when Pages is enabled.
- **AR-17:** `make sdk-a500-paddle` and `make sdk-a1200-workbench` provide baseline target evidence. The [Workbench gate](../../Makefile#L394) uses fixture-driven coverage. It does not prove that a learner can start Workbench, launch the rebuilt program, or perform the repaint exercise. Linux rehearsals must still cover the complete learner workflow and both named guests.

The independent discovery review supported one course plan with staged lesson batches and separately scoped product prerequisites. It recommended two review briefs per batch: Amiga technical verification and a learner walkthrough. Evaluate the need for a reusable teaching skill after the pilot reviews, when recurring authoring problems can be identified.

### Course capability findings

These are discovery leads or existing repository findings. They are not authorizations to change the product. No new emulator probes have run.

| ID | Classification | Outcome to prove |
|---|---|---|
| GAP-01 | Learner-tooling limit | The installed runner hardcodes A1200 and omits Workbench (`compiler/src/clorraine/emulator/mod.rs:275`). Prove that learners can boot their own A500 build and launch through a booted Workbench. Try manual staging before proposing driver work. |
| GAP-02 | Intuition API gap | The window event loop consumes refresh and omits resize from the exposed event set (`compiler/runtime/shim_hosted_amiga.c:3216`). Prove correct repaint on exposure and resize, plus cleanup. |
| GAP-03 | BOOPSI tag lists and interaction | `std.amiga.utility` can build tag lists, but the shipped `strgclass` wrapper builds its own. Prove that a Clorraine-built tag list can set a BOOPSI attribute and that the learner can read it back. Separately, prove typed input commits the expected gadget ID and display change; invalid input leaves the existing value intact. |
| GAP-04 | BOOPSI dispatch and class authoring | Trace an attribute change through dispatch and notification. Try debugger observation before proposing new API. Create the private class and install its dispatcher from Clorraine, as tested by ST-26. Do not keep a synchronous capturing hook after it returns (`spec/12-ffi-contracts.md:150`). |
| GAP-05 | Chipset graphics coverage | Prove hardware scroll, ECS, and AGA features separately. Current `openDisplay` caps at five planes and RGB4 (`compiler/runtime/shim_hosted_amiga.c:5220`, `:5294`). ST-32 distinguishes all eight planes and least-significant bits in each RGB component. |
| GAP-06 | DMA defect candidate and known interrupt defect | Probe the register address and semantics of `setDma` (`stdlib/std.amiga.custom.clo:19`) and distinguish the active DMA state from its restored state (ST-40). Reuse DEF-600 for the lower-priority server test before, during and after handler registration (ST-34). |
| GAP-07 | Known capture defect | Reuse DEF-597: compare 2.0+ native CSCR colours with a known swatch against an independent capture or readback before using it as an oracle. |
| GAP-08 | Tracker support and PAL/NTSC | First prove a Clorraine playback route for one original ProTracker module with gameplay sound (ST-17). Use independent references for ST-18; `timerWait` has a fixed 50 Hz conversion (`stdlib/std.amiga.timer.clo:28`). |
| GAP-09 | Hosted systems API boundary | A plain Exec task lacks DOS process context. A lab requiring background DOS I/O must prove a real DOS process and its cleanup. |
| GAP-10 | Debugging workflow | Source-line mappings exist; prove clean-setup `.clo` stepping before claiming it. Verify the symbol, memory, and 68000 disassembly tools used to trace a Clorraine call into AmigaOS. |
| GAP-11 | Browser and public artifacts | Separate browser state restore, advertised disk boot, and distribution checks for exact published bytes (ST-08, ST-37). Use cleared FS-UAE evidence when the browser media cannot be offered. |
| GAP-12 | Workbench drop payload | `appMessageArgCount` lacks an indexed name/lock accessor (`stdlib/std.amiga.workbench.clo:120–148`). Drop same-named files from two drawers; open the correct files and reply without retaining unowned message data. |
| GAP-13 | AmigaOS library authoring | The [specified entry stub](../../spec/17-codegen.md#L91) calls the executable's `main`. Check whether the current tools can produce a small disk-loadable AmigaOS library from Clorraine. Prove that a Clorraine app can open it, call one versioned entry, close it, and handle a missing library. If the build or ABI blocks the lab, capture the failing step before proposing support. |
| GAP-14 | ILBM authoring | Existing loaders have no writer. Prove bounded Save As and non-overwriting publication with unchanged original and prior destination bytes on failure (ST-23); evaluate course-local Clorraine support first. |
| GAP-15 | Combined application event loop | Prove a blocking loop can wait for window input, a Workbench message and a timer notification without starving another source or busy-polling. |
| GAP-16 | Workbench launch and ToolTypes | `std.amiga.icon` exposes type but not ToolTypes (`stdlib/std.amiga.icon.clo:36–43`); no public startup-argument accessor was found. Double-click a project icon; verify the right file, its `ZOOM` value and defined invalid/missing fallback; confirm Shell launch separately. |
| GAP-17 | Directory iteration | `pathInfo` examines a named path (`stdlib/std.amiga.dos.clo:106–139`). Prove directory iteration with an ordinary drawer, an empty one and a read failure. |
| GAP-18 | ARexx interoperability | The gate loops back a packet inside one program and exposes no public result setters (`examples/amiga/optional-services.clo:106–158`, `stdlib/std.amiga.arexx.clo:65–98`). Qualify an unchanged permitted external verifier for ST-24 before writing the lesson. No qualifying verifier has been identified. |

### Proof order

Use the lesson numbers in the [public curriculum](../../site/course/index.md#full-curriculum).
Each proof comes before work that depends on its outcome (AR-5 and AR-7).
Only a reproduced failure on the required target and learner route opens a
separate product-work decision. Record that decision with the affected lesson.

| Where to investigate | Lesson outcomes and leads |
|---|---|
| First pilots | Learner edit-to-boot (2–3, GAP-01); window events, repaint and cleanup (49–51, 55–56, GAP-01/02/07). Check the capture path only if using it as the result oracle. |
| Foundations and releases | Debugger and AmigaOS calls (4, 8, 11, GAP-10); browser and package eligibility (1, 96–97, GAP-11). |
| Graphics and sound | Hardware scroll and chipset distinctions (31–32, 81–83, GAP-05); tracker replay and PAL/NTSC timing (45–47, 80, 94, GAP-08); DMA and interrupt lifecycle (87–88, GAP-06). For the ECS probe, SuperHires is a candidate: use a fine pattern and a matched OCS control, and verify the actual guest display mode independently of host scaling. |
| Apps and systems | Workbench startup and drops (59–60, GAP-12/16); edit and save (61, 100, GAP-14); external ARexx (62, GAP-18); BOOPSI attribute and keyboard input (64–65, GAP-03); notification, dispatch and private classes (66–69, GAP-04); drawer scan (71, GAP-17); DOS process context (75, GAP-09); combined event loop (78, GAP-15); build and call an AmigaOS library (79, GAP-13). |

**Curriculum checks:** Use existing Topaz and diskfont examples for font measurement, clipping and fallback.
