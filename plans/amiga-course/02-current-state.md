# Current State: Clorraine Amiga Developer

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)
> **Baseline**: `6c9d8614` plus the local Coming Soon site changes on `amiga-course`

## Existing Delivery and Evidence

| Surface | What exists | Limit for the course |
|---|---|---|
| [Course preview](../../site/course/index.md), [VitePress config](../../site/.vitepress/config.ts), [Pages workflow](../../.github/workflows/docs.yml) | A numbered, local curriculum preview; shared Markdown renderer and documented deployment. | No released course lessons. The normal site build verifies links, not learner instructions or guest behaviour. |
| [Linux CLI](../../docs/linux-cli.md), [emulator runner](../../compiler/src/clorraine/emulator/mod.rs#L275) | Public install and A1200/KS3.1 launch path. | The installed runner does not select A500 or start Workbench. Installing and staging a lab on the Linux learner host is separate from a developer gate (AR-2, GAP-01). |
| [Paddle](../../examples/amiga/paddle.clo), [A500 Paddle gate](../../Makefile#L359) | The A500 gate compares a held frame and a report of audio API results. | Hearing the original and edited hit cues and testing active playback at exit are separate learner checks (ST-01, ST-03). |
| [Clorraine Studio](../../examples/amiga/gui-showcase.clo), [A1200 Workbench gate](../../Makefile#L394) | Public screen and native GadTools example; separate gates boot Workbench and post test messages. | Fixture messages and a static capture do not exercise the learner's repaint and resize path (GAP-02/07). |
| [BOOPSI wrapper](../../stdlib/std.amiga.boopsi.clo), [built-in gadget example](../../examples/amiga/optional-boopsi.clo) | The hosted wrapper creates, reads and disposes a `strgclass` object. | Tag list crossing, real keyboard input, notifications and authoring a class still need Clorraine proof (GAP-03/04). |
| [SDK registry](../../docs/amiga-sdk/registry.tsv), [accepted limitations](../../docs/known-limitations.md) | The registry points to concrete gates for the covered Amiga SDK calls. | An accepted row is evidence of its stated scope. The register's GAP-01–18 leads identify further course outcomes to prove. |
| [Site player](../../site/.vitepress/theme/components/AmigaPlayer.vue), [First Light](../../site/examples/first-light.md) | A Copperline/AROS browser showcase with a bundled state. | AR-4 records the fixed guest, muted player and media provenance limits. The table of contents does not establish rights for new downloads. |
| [Full verification](../../Makefile#L296), [Docker Compose wrapper](../../docker/Makefile#L29) | Host and guest gates exist and use locally supplied licensed media. | Coordinate shared Docker and emulator resources across worktrees. The host CI workflow is not a substitute for target verification (AR-10). |

## Scope of Reconnaissance

- **Compiler and language:** Clorraine source, FFI and generated diagnostics
  determine what the labs can demonstrate. The course does not change frozen
  rules; a confirmed compiler or ABI blocker follows AR-7.
- **Web:** Browser navigation, media compatibility, link state, and Pages
  deployment are covered by the existing static-site path.
- **Concurrent behaviour:** Exec messages, device completion, interrupts,
  audio lifetimes, and combined application event loops need guest evidence.
- **Data and compatibility:** ILBM, MOD, release packages and lesson edition
  pins have format and ownership constraints. Data handling and rollback are
  covered in the [delivery specification](03-01-lesson-delivery.md).

Shared toolchain and media availability are prerequisites, not results of
this reconnaissance. No guest or clean-host rehearsals have been run for
this course plan.
