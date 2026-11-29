# Lesson Delivery: Clorraine Amiga Developer

> **Document**: 03-01-lesson-delivery.md
> **Parent**: [Index](00-index.md)

## Lesson and Source

Use one Markdown page under `site/course/` per published lesson and keep its
curriculum number stable. Link it from `site/course/index.md` when ready.
Keep its runnable source and assets under `examples/amiga/course/<number>/`,
or link to a pinned existing example if it provides the whole exercise.
Use the existing `DocFigure` and, for qualifying payloads, `AmigaPlayer`.
Continue building through the current VitePress configuration (AR-1,
AR-4, AR-13, AR-14, AR-16).

A practical page has: an outcome; prerequisites and exact target;
Clorraine source and assets; commands from a clean learner setup; the visible,
audible or textual result; one learner edit and how to check it; and
recovery and cleanup steps relevant to that lab. Teach platform concepts
where they explain the observed result. Use source and captured views from
the same exercise version (AR-1, AR-2, AR-6, AR-13, AR-14).

## Version Pins and Media

Each released page identifies the exact tested Clorraine installer release,
required tool versions, example/asset revision and guest setup.
Use immutable repository links to source and versioned or checksum-verified
references to external inputs where available. Keep older lesson links
traceable to their verified revision when switching to a newer edition.
If a published route fails on an update, restore the previously verified
instructions and links or return the affected route to planned until it passes
(AR-1, AR-5, AR-6, AR-10, AR-16).

Label browser playback as Copperline/AROS and guest runs with their emulator
and Kickstart/Workbench configuration. Claim physical evidence only when
independently established (AR-4, AR-6).

| Public payload | Required evidence |
|---|---|
| Browser state | Record the exact state and dependencies. Clear the state, bundled or embedded firmware, program and assets for redistribution. Restore the state from a fresh browser load and exercise the advertised controls. |
| Downloadable ADF or hosted disk fallback | Clear the exact disk, including its bootblock, executable, and every other disk entry. Cold-boot the downloaded ADF without restoring a saved state. If a separate hosted boot fallback is advertised, exercise that route as well. |
| Executable or package | Clear the exact executable and linked third-party bytes, including any native library objects present in the binary. Review [third-party notices](../../THIRD_PARTY_NOTICES.md) and the [output exception](../../LICENSE-EXCEPTION.md#3-third-party-material). A notice alone is not clearance. |
| FS-UAE capture | Use a cleared still, frame sequence or sound excerpt that shows the required result. Explain what to see or hear and label the guest setup. |

Record clearance and playback or boot evidence per payload and version
(ST-08, ST-37). Record the expected checksum of each verified package and
compare the actual publication candidate to that pin (ST-48).
Keep licensed ROM and Workbench images local, including
copies embedded in other files. The current `AmigaPlayer` needs an ADF and
offers it as a fallback, so use it only if both its state and exact disk
qualify. Its muted playback cannot serve as audible evidence.

If a media route does not qualify, use the cleared FS-UAE capture with the
verified source route. This does not qualify a binary download. A missing
prerequisite or broken source pin keeps that learner route planned
(AR-4, AR-6, AR-16).

## Gap Handling

Run the smallest learner workflow in Clorraine. Capture the commands, exact
version and configuration, expected result, actual result, minimal source
and the affected lesson. Search the [register](00-ambiguity-register.md#course-capability-findings)
and existing [roadmap](../00-roadmap.md) before assigning the finding.
Distinguish an instructional or media issue from a required product gap.
If existing Clorraine code can produce the same required result, teach that
route. If not, obtain separate scope approval for compiler, library, runtime,
or tool support. On integration, rerun the original reproduction and full
learner workflow on the fixed revision. Record the evidence and dependency
before resuming affected work. An internal fixed revision can clear the
development blocker. Its learner route qualifies for publication only after
the fix ships through the [product release process](../../RELEASE.md) and a
clean Linux rehearsal passes using that exact released installer. Reuse
the project's specialist dispatch for any separately approved product diff
(AR-2, AR-5, AR-7, AR-10, AR-14, AR-16).

## Review and Publication

Prepare a separate technical proof and learner walkthrough. The technical
review checks the source, guest evidence and the claims it supports. The
learner walkthrough uses the published instructions from a clean setup,
without author assistance. Include the exercise result and recovery path.
Report the scope and versions of both checks. For the pilot milestone, use
the host coverage in AR-17 (AR-2, AR-6, AR-10, AR-13, AR-17).

1. Review and verify the exercise source and assets. If they are new, make
   those exact files reachable at a durable public commit through the
   authorized repository integration path. Keep the page and curriculum link
   in draft through this first integration. If the files are already pinned
   at a reachable revision, reuse it.
2. Pin that reachable commit in the lesson. Run the learner walkthrough
   with those files and the identified released installer. Verify the actual
   lesson page and applicable gates in
   [verification](07-testing-strategy.md#verification). A pin to a local or
   replaced commit is insufficient; verify the public link before publication.
3. Once the lesson, prerequisites and advertised routes pass, integrate
   its page and curriculum link together through `main`. That branch triggers
   the [Pages deployment](../../.github/workflows/docs.yml). Planned titles
   stay visible without dead links. Release individual ready lessons
   independently of other lessons in their phase.

For the first live lesson, update the course badge and frontmatter
description, the Amiga sidebar label in `site/.vitepress/config.ts`, the
homepage teaser, and the public roadmap in the same site change. The
rendered site and social preview must show that at least one lesson is
available, with unfinished lessons still marked planned. Later lessons
keep the existing per-lesson rollout (AR-13, AR-16; ST-07).

Use the existing commit and integration approvals at both handoffs
(AR-1, AR-4, AR-10, AR-13, AR-16).

The site remains static: no accounts, learner data collection, dynamic
back end or new dependencies. Use controlled relative paths for local
assets and keep machine-local paths, licensed media and credentials out
of source and evidence. Supply original or permitted assets. Do not run
arbitrary downloaded binaries as a substitute for following the pinned
learner build (AR-1, AR-4, AR-6, AR-10).
