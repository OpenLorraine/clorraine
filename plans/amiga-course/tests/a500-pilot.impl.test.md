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
