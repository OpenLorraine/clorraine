# A500 paddle implementation checks

## Normal teardown and relaunch

Use the released-toolchain A500 guest and the [long variant and Hunk
digest](a500-pilot.spec.test.md#developer-acceptance--2026-11-29) from the
developer acceptance. Verify the close sequence in two runs:

1. With the isolated audio monitor, first measure the natural cue duration
   without closing. In a fresh run, confirm audio is present, press Right
   Ctrl well before the reference duration, and observe the cue stop and
   the AmigaDOS prompt return. In the same FS-UAE process type
   `DF0:paddle`, wait for its floppy load, and check another real hit.
2. In a separate run with the console debugger, use the acceptance
   procedure's `WaitIO` and `FreeMem` breakpoints on the active long cue.
   Also set a breakpoint at relocated `.text` offset `$1f20`, the
   Intuition `CloseScreen` call (`jsr -66(a6)`), and step over the call
   before continuing. Require the audio reply to have been collected
   before reaching it and the custom screen to close before the cue
   buffer is released. Compare the post-close guest screen to the CLI
   prompt observed in step 1. Confirm that the breakpoint's A0 is a
   nonzero screen pointer and that the release receives the same sample
   pointer recorded on the request.

| Observation on FS-UAE 3.2.35, 2026-11-29 | Result |
|---|---|
| Long cue and close, without a debugger | The reference tone lasted about 7.96 s. Right Ctrl during the checked cue returned to `1>` after `paddle: closed`. The same guest launched again from DF0 and emitted a second hit cue. |
| Active guest audio before close | `AUD0VOL=$0020`, `AUD0PER=$0358`, channel 0 DMA on. |
| Guest close sequence | `WaitIO` returned 0 for request `$00C07538`, DMA was off, then `CloseScreen` returned for screen `$00C23350`. `FreeMem` was subsequently called with that request's sample storage `$00010170` and length 512. The call returned and the `1>` prompt was visible. |
| Check sensitivity | The sample-release assertion depends on the same request and buffer addresses. Reaching `FreeMem` before the `WaitIO` return or without the `CloseScreen` breakpoint would fail the order check. The [silent positive API result](a500-audio-settings.md) did not pass the audio-output check. |

The addresses are observations from the specified Hunk and one cold boot.
These checks exercise normal close. The repository's existing failure-path
and legacy Paddle gates keep their own inputs and assertions.

## Linux development candidate and legacy gate

| Check on 2026-11-29 | Result and scope |
|---|---|
| Released installer and learner build | The fresh Linux HOME installed v1.3.0 and rc24; original, edited and long variants built as `hosted-amiga-13` Hunk executables and staged on separate local disks. |
| Development guest | The developer runs and matching binary hashes are in [the acceptance record](a500-pilot.spec.test.md#developer-acceptance--2026-11-29). ST-01 and ST-03 passed. |
| Production site build | `make site-check` passed, including the local unlinked lesson draft and its Clorraine source include. |
| Existing `make sdk-a500-paddle` | Passed inside the Windows-capable SDK's full gate on a private X display: `a500-paddle-smoke: OK`. The legacy seed's held frame and report line matched its two existing goldens. |

The legacy comparison is a separate baseline. It does not prove an audible
cue at contact, the learner's edits, active close, or the released-tool
setup. Full project acceptance, the independent rehearsal and publication
remain separate checks.

## Public source handoff

- `make verify` passed with the pinned SDK and private X display before
  the verified checkpoints were pushed. The source-only branch uses the
  same compiler, runtime, SDK files and verification commands.
- The published [immutable Clorraine source](https://github.com/OpenLorraine/clorraine/blob/ddbdf1076bbc62b76699cbc919e6f4664c358b11/examples/amiga/course/03/paddle.clo)
  was retrieved over HTTPS and matched the reviewed source byte for byte
  (SHA-256 `6786da51c9e20e8738baade588b28f6ca04819284c8703cffbc2939577b62cb7`).
- The exercise synthesizes its graphics and sample in Clorraine and has no
  separate learner assets. The source-only branch does not contain the
  lesson page or the private recordings. Its production site build passed
  with neither a lesson 03 route nor a sitemap entry.

## Private source-only candidate

The export of `5ba8b5aa` with the reviewed `paddle.clo` and the two
candidate clips passed `make site-check`. It contains no lesson 03 page
and neither a lesson 03 route nor a `/course/03` sitemap entry. The
reviewed published candidate must repeat these checks.

The clips use the exact original and edited builds from the developer
acceptance. They contain the drawn court only during the rally, cropped
to 664 × 460 to omit the guest pointer and emulator controls. Audio is
from the isolated emulator playback stream with floppy sounds muted.
No executable, boot floppy, ROM or state is part of either candidate.
Both exact WebM files played in headless Chromium; a separate decode
confirmed the frames and the change in cue pitch. Redistribution
clearance and integration are still pending.

| Candidate | Bytes | SHA-256 | Decoded evidence |
|---|---:|---|---|
| `paddle-original.webm` | 60,139 | `0ada0751485c02f0c7d89cab8aa59c263439026145fe2eb685472a0851bd6880` | White paddle, 133 frames, about 517.5 Hz |
| `paddle-edited.webm` | 62,010 | `aeccfce79d1806f57c0dfa614727896e62d746550ca4940eff192a7c00388bba` | Mint-green paddle, 145 frames, about 260.2 Hz |

An independent technical check matched both hashes and the decoded
frame counts. It measured approximately 517.8 Hz and 259.3 Hz. The
reviewed frames showed the court, ball and paddle; the audio also has
a brief low-frequency onset. The review did not grant redistribution
clearance.
