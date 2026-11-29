# Amiga Course Findings

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| SR-001 | 1 | MAJOR | source-handoff | fixed |
| SR-002 | 1 | MINOR | timer-drop-order | deferred |
| SR-003 | 1 | MINOR | learner-setup | fixed |
| SR-004 | 1 | MINOR | floppy-startup | fixed |

The independent source review and one recheck closed SR-001 on
2026-11-29. The source-only export of `5ba8b5aa` plus the reviewed Paddle
source passed `make site-check` with no lesson 03 HTML route or sitemap
entry; the draft build contained both. The actual integration candidate
must repeat those absence checks. The timer still drops when `main`
returns; the observed audio-completion and screen-close order does not
depend on its position relative to the final audio and sample release.
