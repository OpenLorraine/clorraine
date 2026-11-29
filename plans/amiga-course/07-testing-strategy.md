# Testing Strategy: Clorraine Amiga Developer

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

The coverage goal is a concrete check for each published lesson, each
claimed route, and each capstone. Use the cases below as acceptance
contracts. Where a row covers several lessons, write a separate case for
each learner action and its expected result before writing that lesson.
Avoid percentage coverage goals for prose and screenshots.

## 🚨 Specification Test Cases

| ID | Input or action | Expected observation | Source |
|---|---|---|---|
| ST-01 | From the written clean Linux setup, build and play the original on A500/KS1.3 PAL. Note the display detail and the cue at a real paddle hit. Edit both, rebuild, stage and repeat the hit. | The learner's edited binary boots on the same target. The edited visual detail and changed hit cue are distinguishable from the baseline; a startup sound or API result alone does not satisfy the audio check. | R2–3; AR-17 |
| ST-02 | Retired when the first edition became Linux-only. | Not run. | AR-2, AR-17 |
| ST-03 | On the Linux learner route, trigger a deliberately long hit cue and confirm playback is active. Close normally during that cue, then relaunch in the same guest. | Playback stops on close and its completion is observed before the sample is released. A hit in the second run plays normally. | R2–3; AR-8, AR-17 |
| ST-04 | From clean Linux, build an edited Clorraine window and launch it on booted A1200/KS3.1 Workbench. Force a damaged area by covering and uncovering it. Resize the actual Intuition window inside the guest and measure the drawable dimensions again. | The edited drawing is restored by the learner's redraw code after exposure. The drawable dimensions change, and the app lays out and redraws for the new size. Preserved pixels or resizing the emulator's host window do not pass. | R2–3; AR-17, GAP-02 |
| ST-05 | Retired when the first edition became Linux-only. | Not run. | AR-2, AR-17 |
| ST-06 | On the Linux route, close and relaunch the edited app in the same Workbench session. Try zero width for a deterministic startup rejection, then retry with valid geometry. If the lesson has a failure path after resource acquisition, exercise it separately. | Relaunch succeeds. Invalid geometry is reported and the program exits; the next valid launch works. A failure after acquisition also releases the resources acquired before that failure. | R2–3; AR-8, AR-11, AR-17 |
| ST-07 | Browse the production site from the course index through a ready lesson with its prerequisites. On the first live release also inspect the course badge, social metadata, sidebar, homepage and public roadmap. | The ready link reaches its lesson and pinned source. The first live release no longer describes the whole course as coming soon. Unfinished entries are visibly marked planned and do not link to missing pages. | R1, R8; AR-13, AR-16 |
| ST-08 | Check clearance against the exact public payloads. For a Copperline candidate, restore the exact state from a fresh browser load and exercise its claimed controls. For any disk route, cold-boot the exact downloadable ADF without a saved state and exercise any advertised hosted disk fallback separately. | Each advertised route passes its own check. If the current player lacks a qualified state or disk, the verified source route can show a cleared FS-UAE capture. The media and labels match the named guest and the visual or audible result. | R6; AR-4, AR-6, GAP-11 |
| ST-09 | From the setup and first-frame lessons, edit the first visible detail and find the relevant frame or instruction in the described debugger. | The edited binary boots, and a reader can identify the observed display state with the documented tools. | R2; AR-6, AR-8, AR-14 |
| ST-10 | Follow the CPU and language examples in lessons 5–11: inspect a call and data bytes, and build the type, module and ownership examples. | The observed registers, bytes, control transfers, and resource ownership match the exercise; the AmigaOS library call is recognisable in the debugger. | R2; AR-3, AR-14 |
| ST-11 | Use a known index pattern and palette in the pixel labs; load a valid compressed ILBM and a truncated input. | Expected pixels, colours, clipping and memory budget are demonstrated. The invalid file is rejected without drawing from incomplete data. | R2, R4–5; curriculum 12–18 |
| ST-12 | Rerun a raster, Copper and blitter example with changed timing or mask inputs. Compare an update with double buffering against the exercise's reference. | The changed scanline or mask has the expected result. The flip presents a complete hidden frame on the named baseline. | R4; curriculum 19–25 |
| ST-13 | Drive the sprite and scroll examples with the stated input, including a corner or edge case. | Direction, collision and coarse/fine scroll changes match the learner's exercise; the two playfields move independently. | R4; curriculum 26–32, GAP-05 |
| ST-14 | Replay a recorded game input, then trigger collision, restart, and score changes. | Repeated inputs produce the same game result; each documented state transition and score change is observable. | R4; curriculum 33–38, 40 |
| ST-15 | Follow the A500 route from the production curriculum, then cover and uncover the windowed game's drawing area and close it on A500/KS1.3. | The route does not require lesson 51 or a Workbench 3.1 boot. The game restores its drawing after uncover and exits normally on the A500. | R4–5; curriculum 39, AR-6, AR-11 |
| ST-16 | Play the signed 8-bit cue, change its period, then start and stop it while checking channel ownership. | The expected pitch change is audible; the effect respects the declared channel and priority and is stopped before its buffer is released. | R4; curriculum 41–44 |
| ST-17 | On the A500, play the short original module in [timing fixtures](#timing-fixtures). Trigger a distinct game cue during a sustained note, on a channel reserved for the effect, then exit while playback is active. | The note markers land at the reference interval, the cue and tune are audible together without losing the expected notes, and replay scheduling and active audio stop before their data is released. | R4; AR-9, AR-15, GAP-08 |
| ST-18 | Run the same frame-paced Clorraine example and repeating waveform on the named non-interlaced PAL and NTSC guests. Trace its visible update marker against 60 consecutive, independently observed VBlank intervals on each target. Measure tone frequency separately using the [timing fixtures](#timing-fixtures). | The app makes exactly one update in each interval on both guests. Video cadence and pitch each meet their own target bounds. A fixed-50 Hz app loop fails the NTSC update check even if native video and Paula pitch are correct. | R4; curriculum 47, 80, AR-6, GAP-08 |
| ST-19 | Use the classic Intuition exercises on A500/KS1.3 to draw, enter text and close after a failed startup or a successful run. | Events and their replies, clipped drawing, font fallback and teardown match the described paths on the A500. ST-42 checks its menus and requesters separately. | R5; curriculum 48–50, 52–55, AR-11 |
| ST-20 | Open the same compiled app on the named Workbench screen with its baseline font and palette, then with a second pinned font, size and visibly different colours. Inspect every GadTools control, including the final one, and operate every interactive control. | The window and controls use the selected font, size and palette on each run. All controls are visible, including the last; each interactive control yields its documented result. A fixed Topaz font, a missing final gadget or evidence from the faulty CSCR palette alone cannot pass. | R5; curriculum 56–57, AR-11, DEF-597/598 |
| ST-21 | Launch a project icon with `ZOOM`, without it, and with invalid input. Launch through the Shell as well. | The intended file opens, the valid value is used and invalid or missing values take the documented fallback. Shell launch also works. | R5; curriculum 59, GAP-16 |
| ST-22 | Drop two same-named files from different drawers, including while another source has pending events. | The app resolves the two distinct names and locks correctly and replies to the messages without retaining unowned data. | R5; curriculum 60, GAP-12/15 |
| ST-23 | Edit a known ILBM and Save As to a free name. Repeat with an occupied name and a malformed input. In a separate run on disposable guest media, independently read a nonempty, incomplete prefix from the guest staging file before inducing a later write failure. Snapshot the original and any prior destination bytes first. | Successful output reopens with unchanged dimensions and pixel indices and the exact edited palette. Every failure preserves the original and any prior destination byte-for-byte, leaves no incomplete final output, and cleans up staging files owned by that attempt. A positive buffered write result alone does not prove the partial-write case. | R5; curriculum 61, GAP-14 |
| ST-24 | With a qualified unchanged external verifier and the documented `RexxMast` setup, query a known app value, then send an unknown command. Exit and open the app again. | The verifier receives the exact expected value and a rejection for the unknown command. The port reopens and answers the same query. The in-process packet gate cannot pass this case. | R5; curriculum 62, AR-14, GAP-18 |
| ST-25 | Build a tag list in Clorraine, change a BOOPSI attribute and read it; type a valid then invalid value into `strgclass`. | The attribute round-trips. Valid input commits the expected gadget ID and changes the displayed value; invalid input preserves it. | R5; curriculum 63–65, GAP-03 |
| ST-26 | Create an unnamed private palette-swatch class and two instances by handle. After setup returns, use an Intuition interaction to change one swatch and trace the method, arguments and notification. Exercise an inherited operation, then close and reopen. | Intuition invokes the installed dispatcher with the expected method and arguments. Only the selected swatch changes, superclass dispatch completes, and both instances are disposed before class release. Direct calls from the lesson do not pass as native dispatch evidence. | R5; curriculum 66–69, AR-12, GAP-04 |
| ST-27 | Exercise named DOS paths, then scan a drawer with files, an empty drawer and a read failure. Reopen the saved high score. | Paths and versioned library opens are handled correctly; the scan distinguishes entries, exhaustion and error, and the score persists. | R5; curriculum 70–72, GAP-17 |
| ST-28 | Send an Exec message, wait for its signal, drain the queue, and reclaim the reply. | The receiver handles and replies once and the sender reclaims the reply without retaining a foreign message. ST-47 verifies the combined event loop separately. | R5; curriculum 73–74, AR-11 |
| ST-29 | Contrast the task and process exercises; issue a device request and cancel an outstanding one. | The lesson distinguishes DOS process context from a plain task. Completion or cancellation is collected before closing the device. | R5; curriculum 75–77, GAP-09 |
| ST-30 | Build and install the lesson's AmigaOS library from Clorraine. Call it from the Clorraine client, then repeat without the library. | The named entry returns its documented value at the supported version, closes cleanly, and the missing-library path is handled. | R5; curriculum 79, GAP-13 |
| ST-31 | Run the selected ECS feature on the named ECS guest and the control on OCS. | The ECS-specific mode and visual distinction are observed and independent of host scaling. The control follows its documented fallback. | R4; curriculum 81, GAP-05 |
| ST-32 | Render patches at pen 1 and pen 129 with distinct colours. Then compare RGB `$80/$80/$80` to three swatches, raising exactly one component to `$81` in each. Check active video mode and effective palette through an independent emulator observation. | The active native display has eight planes and renders the two indices differently. The effective palette preserves bit 0 in red, green and blue independently. A software palette shadow or the RGB4 CSCR capture alone does not pass. | R4; curriculum 82–83, GAP-05 |
| ST-33 | Emit the same hosted-profile Clorraine source once. Build with the pinned Amiga GCC and the two CPU flags from the [CPU comparison](03-02-target-labs.md#cpu-comparison); record flags, relevant disassembly and the named guest runs. | Evidence distinguishes the CPU builds and both run on their designated guests. Merely running the 68000 artifact on an A1200 does not pass. | R4; curriculum 84, AR-6, AR-14 |
| ST-34 | On the A500, use a verified independent lower-priority VBlank server. Pin the Clorraine handler fixture and optimized baseline whose nonzero counter update exposes the condition-code failure recorded in DEF-600. Count both servers over 60 independently observed frame starts before setup, during registration and after removal, excluding transition frames. | The control runs exactly once on every frame in all three windows. The Clorraine handler runs once on each of the 60 registered frames and on none before setup or after removal. A second call to the same Clorraine registration wrapper does not supply an independent control. | R4; curriculum 88, GAP-06, DEF-600 |
| ST-35 | Change the palette cycle, pixel conversion, or effect input in the workshop exercises; run the final music sequence. | The expected frame difference is visible on the named configuration. The final demo's transitions follow the audible cues. | R4; curriculum 89–94, AR-15 |
| ST-36 | For each packaging route advertised by lessons 95–97, start from an earlier verified example, build and measure a release, make the boot disk or Workbench application package, and run it in a clean named guest. | The release and measured result match the exercise evidence. The exact ADF cold-boots or the packaged app launches on booted Workbench and reproduces its known result. Each route can pass before any capstone package exists and must qualify any distributed bytes. | R1, R8; curriculum 95–97, AR-4, AR-6, AR-16 |
| ST-37 | Check separate candidate cases: broken source pin or missing prerequisite, and unqualified media or executable payload. Compare the published candidates with the per-payload evidence. | The missing prerequisite or pin keeps its learner route planned. An uncleared executable, disk or state stays unavailable; a cleared capture only replaces a media route. Unrelated verified lessons can still publish. | R1, R6–8; AR-4, AR-5, AR-16 |
| ST-38 | Reproduce a required-lab failure before and after its separately approved change. | The original failing step now passes, and the full learner workflow passes on that revision before dependent work resumes. | R7; AR-5, AR-7, AR-14 |
| ST-39 | Read an earlier lesson's published link after changing the toolchain pin, then try the revised path. | Earlier evidence still traces to the original artifact; the revised route earns new evidence or is restored to the last verified path. | R8; AR-1, AR-10 |
| ST-40 | In a controlled A500 guest, record the original bits the effect will modify in `DMACONR` with raster DMA initially clear. Confirm raster DMA turns on for the exercise, then close and read the bits again. | The active state differs from the initial state. The affected bits and prior display state are restored after close. The probe verifies the `setDma` address and set/clear behaviour before relying on it. | R4; curriculum 87, GAP-06 |
| ST-41 | In the Workbench lesson, choose a known file with ASL and verify the loaded file. Open ASL again and cancel. | Selection opens the exact file; cancellation preserves the already loaded file and app state. This does not substitute for the GadTools checks. | R5; curriculum 58, AR-11 |
| ST-42 | On A500/KS1.3, mouse-select two distinct entries under one Intuition menu header. If the lesson teaches multiple headers, visit each by mouse. Separately use the documented keyboard shortcuts and exercise positive and cancel requester outcomes. | The two pointer-selected items are separately reachable and produce their distinct predeclared actions. The shortcuts produce their matching actions, and requester confirmation and cancel have their own results. A shortcut-only pass misses the layout check. | R5; curriculum 54, AR-11, DEF-606 |
| ST-43 | Cold-boot the exact packaged demo on its named guest. Measure visible update intervals using the independent guest reference, with the target cadence and frame budget specified before authoring. | The original scene shows the declared raster effects and motion within its specified cadence. Its explanation relates measured update intervals and the work done per frame to the target frame budget. | R1, R4, R8; curriculum 98, AR-6 |
| ST-44 | Boot the exact packaged game on its named guest. Start, move, cause a specified scoring event, hear its cue, and restart. Inspect the package's art and sound provenance. | Controls work, the event yields the predeclared score change, and restart restores the documented initial state. The art and sound used in the accepted package are original. | R1, R4, R8; curriculum 99, AR-4, AR-6 |
| ST-45 | Launch the exact packaged Palette Inspector on booted Workbench. Open a known indexed ILBM, edit a specified swatch, save and reopen the result. | The reopened file has the exact specified RGB change, identical dimensions and pixel indices, and the other expected palette entries. The original remains intact. | R1, R5, R8; curriculum 100, GAP-14 |
| ST-46 | Run the selected chunky exercise on the named A1200/KS3.1 UAEGFX and Picasso96 setup, then repeat on its no-RTG control. | The RTG run displays the declared chunky pixels. The no-RTG run takes the documented fallback. Neither outcome is inferred from the 68000/68020 comparison. | R4; curriculum 85–86, AR-6, AR-9 |
| ST-47 | Observe the combined event loop with no ready source for 60 guest frames. Then make a window event, Workbench drop and timer completion overlap; trace queue service from the first wake with an independent frame count. | The idle app blocks instead of polling. With overlapping work, every source is serviced within 60 frames of the first wake in this fixture, without requiring a dispatch order. Messages and completions are reclaimed and the loop returns to waiting. | R5; curriculum 78, GAP-15 |
| ST-48 | Put an earlier valid binary in place of the expected one in a disposable release package. Establish that it still boots or launches on the named guest, then run the actual candidate pin and content checks. | The wrong runnable package is rejected before release because it differs from the pinned expected content. An absent or unbootable archive alone does not exercise this check. | R8; curriculum 95–100, AR-1, AR-10, AR-16 |

### Timing Fixtures

- **Tracker (ST-17):** Use an original MOD with starts of two distinct notes
  at rows 0 and 16, six ticks per row, and no timing effects between them.
  Pin the selected replay mode and its reference tick interval before
  writing the lesson. The separation is 96 reference ticks, with one
  reference tick of tolerance. Derive the tick interval from the
  independently observed guest frame interval for VBlank replay, or from
  the configured tempo for timer-driven replay. Name which Paula channels
  carry music and reserve one for the audible game cue. Observe note
  transitions and cue overlap in captured audio, independently of the
  Clorraine timer used by the program under test.
- **PAL/NTSC (ST-18):** Have the comparison example advance an observable
  counter with its visible update. Count one vertical blank per
  non-interlaced frame independently of `timerWait`, and correlate the
  update marker with those frame boundaries. Expect 50 ±1 frames per guest
  second in PAL and 60 ±1 in NTSC. Play one cycle in a 32-byte repeating waveform
  with period 320. From the
  [Hardware Reference Manual's Paula clocks](https://bastya.net/AmigaDevDocs/hard_5.html)
  (3,546,895 Hz PAL and 3,579,545 Hz NTSC), expect about 346.38 Hz and
  349.56 Hz respectively (`clock / (320 × 32)`). Require the measured pitch
  within 0.25% of its respective value. Measure on an independent emulator
  time base without host rate compensation, using enough observed cycles
  to distinguish the two pitches.

## Test Procedures and Evidence

- Write the cases to the phase's `*.spec.test.md` before implementing the
  lesson. Use these Markdown files for human-run cases that require emulator
  input, sight, sound, or a clean learner machine. Each case names exact
  commands, fixture input, expected observation, and the affected lesson.
- On the red run record the absent or failing learner step and why the assertion
  tests it. Record and justify any baseline success; leave frozen spec and
  existing gate goldens intact. Keep implementation checks in the phase's
  `*.impl.test.md`, after green, and reuse existing automation for checks it
  already performs.
- Keep evidence with the corresponding phase checks: versions, captured
  output or measurements, fixture identity, which claims were exercised and
  the independent readers' result. Reference large media instead of
  storing private or unapproved images. For a product change, use that
  plan's spec and impl test conventions in addition to ST-38.
- Use original and bounded test inputs. Include failures only where the
  lesson has a corresponding input, ownership or I/O contract. There is
  no backend, authentication or user data to mock.

## Verification

| Gate | Use |
|---|---|
| `make site-check` | Production build and internal links. Inspect the rendered lesson and its curriculum entry, links, target labels, and media. |
| Named guest and learner runs | Run the phase's written cases. Reuse the applicable gate and fixture commands from the [Makefile](../../Makefile#L296) as baseline evidence. Use the actual lesson's input and pins for acceptance. |
| Independent review | Technical test and learner walkthrough from [lesson delivery](03-01-lesson-delivery.md#review-and-publication). Verify negative cases as applicable. |
| `make verify` | Full project acceptance at phase closeout and before publication or integration as required by the repository. Coordinate the shared SDK and licensed emulator resources. Record missing evidence as blocked; no host-only substitution for the named guest. |

Review [known limitations](../../docs/known-limitations.md) and the
[site summary](../../site/guide/known-limitations.md) before declaring tasks
complete, and keep them current when behaviour changes.
