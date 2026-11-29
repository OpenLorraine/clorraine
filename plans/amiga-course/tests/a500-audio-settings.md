# A500 audio settings — minimal reproduction

**Scope:** ST-38 / lesson 03. See the [A500 procedure](a500-pilot.spec.test.md)
for the exact v1.3.0 installer, rc24, host `xdftool`, local floppy commands
and FS-UAE 3.2.35 A500/KS1.3 PAL settings. Use a fresh floppy per build.

Save the following as `original/paddle.clo` in a disposable lab directory.
Run the procedure's `build_stage original` and `boot_paddle original`.
Record only the emulator's output with floppy sounds muted. First use a
known tone and, separately, unmuted floppy noise to check the recording
path. The success predicate is a tone near 518 Hz during the five-second
wait. A successful `audioPlay` result only shows that the API accepted
the request.

```clorraine
module probe.PaddleCue;

import { Audio, Sample, audioChannels, audioPlay, audioStop, freeAudio,
         freeSample, newSample, openAudio } from std.amiga.audio;
import { println } from std.io;
import { slice } from std.mem;
import { Timer, openTimer, timerWait } from std.amiga.timer;

func main(): i32 {
    let timer: Timer? = openTimer();
    let audio: Audio? = openAudio(4);
    let data: u8[512] = [; 0];
    let i: i32 = 0;
    while (i < 512) {
        data[usize(i)] = u8(64 + (i / 8 % 2) * 128);
        i = i + 1;
    }
    let cue: Sample? = newSample(slice(data, 0, 512), 428, 64, 64);
    if (timer == null || audio == null || cue == null) {
        println("cue: setup failed");
        return 1;
    }
    let played: bool = audioPlay(audio, 0, cue);
    let mask: i32 = i32(audioChannels(audio));
    if (played) {
        println($"cue: requested, mask {mask}");
    } else {
        println($"cue: rejected, mask {mask}");
    }
    timerWait(timer, 250);
    audioStop(audio, 0);
    freeAudio(audio);
    freeSample(cue);
    println("cue: returned");
    return 0;
}
```

Copy the source to `edited/paddle.clo`, import `audioControl` from
`std.amiga.audio`, then insert `audioControl(audio, 0, 428, 64);` immediately
before `timerWait`. Run `build_stage edited` and `boot_paddle edited` on
the same guest. Rerun the full original/edited hit and active-close lab
when changing its playback route.

| Run on 2026-11-29 | Observation |
|---|---|
| Released `audioPlay` only | Guest printed `cue: requested, mask 15` and returned. The 48 kHz isolated recording was all zero. FS-UAE's `e` while the cue was pending showed `AUD0LEN=$0100`, channel 0 DMA on, and `AUD0VOL=$0000`. |
| With `audioControl` | Same sample and guest produced a measurable tone near 520 Hz. The complete lesson then verified the original and edited cues and active stop before release. |

This observation is scoped to the tested released-toolchain and emulated
guest combination. The course uses the verified public-call sequence;
the compiler, runtime, and SDK were not modified.
