## Preflight Report: Clorraine Amiga Developer

> **Status**: ✅ PREFLIGHT PASSED — all 23 findings resolved
> **Iteration**: 1 + scoped correction-batch rechecks and final whole-plan regression check
> **Artifact**: Full implementation plan at `plans/amiga-course/` — eight plan files, excluding this report
> **Audit fingerprint**: `a94e513f3c5578a7d597e43a97954a121c93ce1c499dd7215cb0c241e356ec63` (SHA-256 of the ordered file checksum listing for the eight plan files)
> **Linux-only scope revision fingerprint**: `8aaedf6bac3cf40f93e183a4e3b39ab9012e303c364fd506a4fcf2558613008e` (same eight files and checksum order)
> **First correction batch fingerprint**: `f543cde96e739963c27b95e51694b14ac3882cbb7e6a1621bf4d2ebdf129fe16` (same eight files and checksum order)
> **First batch follow-up fingerprint**: `e5231dc1c96b0fec6b56fe5c2631d237187a709cd3fe40e15255bfda5d46baeb` (same eight files and checksum order)
> **Second correction batch fingerprint**: `27b1c576bce3db079241f2ebcb3b29a587c39be29e911ca9bfde29746b5a8cb6` (same eight files and checksum order)
> **Second batch follow-up fingerprint**: `0b4515416cffbc1112aef344f1f5a6514b3f0101cb98988ebbcc86935fbb3f46` (same eight files and checksum order)
> **Final correction batch fingerprint**: `ea43e313f4db5a81fb521a5098bd4f23be200326eb209a591470f1a46942cc6a` (same eight files and checksum order)
> **Codebase baseline**: `6c9d8614`, branch `amiga-course`, with local Coming Soon changes
> **Last Updated**: 2026-11-29 08:45 CET

The lead authored the plan in this session. Independent read-only reviewers
own the five preflight clusters; the lead owns structural checks and
consolidation. The target is the plan corpus. The curriculum, code and
tooling are context; findings do not authorize modifying them or expanding
the scope. The approved plan edits are listed under Ruling Batches.

### Codebase Context

The public course uses VitePress 1.6.4
([site/package.json](../../site/package.json)) and the existing
[Pages workflow](../../.github/workflows/docs.yml). The separate std-only
[Rust workspace](../../Cargo.toml) builds the compiler and learner driver.
Use [the current-state analysis](02-current-state.md) for the checked
source, site, SDK and media paths. The approved baseline is the
[ambiguity register](00-ambiguity-register.md); no additional machinery is
approved.

| Lens | Codebase surface |
|---|---|
| Web | VitePress lesson routes, build and base paths, Copperline/AROS state loading and static media deployment |
| Compiler and language | Installed CLI and profile behaviour, Clorraine FFI and standard library, executable entry points versus library and BOOPSI authoring |
| Concurrency and lifetime | Intuition refresh/reply, Exec signals and messages, device and DMA teardown, audio channels and sample buffers |
| Data and compatibility | ILBM and MOD input, licensed or original payloads, target configurations, retained lesson pins and rollback |

### Validation Before Independent Audit

| Check | Result |
|---|---|
| Standalone plan documents, local file links and decision register | Present; all 17 decisions resolved |
| Plan coverage and ordering | 100 lesson tasks within 143 unique tasks; eight phases with spec-first red and green ordering; 39 consecutive specification cases |
| Existing verification commands | All 16 named Make targets found in the repository |
| Installed CodeOps status command | Reads 143 tasks, but exits 1 because the index has no parser-recognised `Implements` target. The local standalone-requirement naming option has been checked against the parser. |
| Site build and tracked whitespace | `make site-check` and `git diff --check` passed; new plan files also checked for trailing whitespace |
| Full repository and learner-target tests | Pending. No course phase has run. The shared Docker and FS-UAE gate must be coordinated before use. |

### Independent Scan

| Cluster | Dimensions | State |
|---|---|---|
| Document soundness | 1, 3, 12 | Complete |
| Grounding | 2, 13 | Complete |
| Delivery | 4, 5, 11 | Complete |
| Risk | 6, 8, 9 | Complete |
| Fit | 7, 10 | Complete |

The five independent reviews returned findings across all four selected
lenses. The independent challenger kept 18 major findings and downgraded
PF-010 to minor: there is a documented 68020 back-end opt-in to try, though
its historical proof is build-only. The initial audit had 18 major and
five minor findings. Twenty-two corrections were approved and verified;
PF-004 was superseded by the approved Linux-only scope. None remain open.

### Linux-only Scope Recheck

The user approved a Linux-only first edition (AR-2 and AR-17). The plan
retains the two independent Linux pilot rehearsals and their distinct
guest checks; the two Windows cases, ST-02 and ST-05, are retired. No pilot
publication task waits on a Windows rehearsal. This supersedes PF-004.
`make site-check` passed, and the rendered preview names Linux x86_64.
This was a scope recheck, not a second full scan. Citations below describe
the initially audited plan unless noted.

### First Correction Batch Recheck

PF-001–003 and PF-005–007 were applied as authorized plan edits.
The installed plan parser now accepts `REQ-AMIGA-COURSE` and reports
145 tasks with no structural problems. The count increased by two because
each pilot now has a separate source integration and publication handoff.
Local validation confirms unique task IDs, all 100 lesson tasks, and
specification-first ordering in eight phases. `make site-check` passed.
The independent scoped recheck cleared PF-001, PF-002, PF-005 and PF-007.

| Still open after first recheck | Follow-up applied within the same ruling |
|---|---|
| PF-003: The working rules ambiguously put the learner walkthrough before the public source pin. | The two handoffs now have distinct checks. Review the source before its integration. Independently rehearse from the reachable source pin and exact released installer before publishing either lesson. |
| PF-006: The preview still groups 48–55 and ST-19 still included 51. | Both publication paths require the route correction in the curriculum before either lesson can go live. ST-15 verifies the production A500 route; ST-19 explicitly covers 48–50 and 52–55. The current preview is context; this ruling authorized plan changes only. |

Both follow-up changes passed local validation and independent recheck.
The first batch is resolved. These checks establish the plan text and
ordering; the guest and learner workflows are execution work.

### Second Correction Batch Recheck

Applied PF-008/009/011–015 as authorized plan edits. The test strategy
now has 38 active cases and two retired cases. ST-40 separates DMA
restoration from ST-34 interrupt chaining. Checks verified the installed
CodeOps parse, all 145 tasks and 100 lesson authoring entries, local links,
and the non-overlapping PAL/NTSC pitch bounds from the hardware reference.
`make site-check` passed. The independent Amiga recheck cleared PF-009,
PF-013, PF-014 and PF-015, with a minor wording follow-up for PF-014.

| Recheck item | Follow-up applied within the same ruling |
|---|---|
| PF-008: Native guest cadence and tone pitch could pass even with incorrect game pacing. | ST-18 correlates an observable Clorraine update with each of 60 independent VBlank intervals on both standards. |
| PF-011: A Clorraine handler that briefly ran, or one that masked the known fault, could pass. | ST-34 requires every-frame counts for both servers where active, and pins a handler and optimized baseline that expose DEF-600. |
| PF-012: A nonzero buffered write did not prove a partially written guest file. | ST-23 requires independently reading a nonempty, incomplete prefix in the guest staging file before a later write fails. |
| PF-014 (minor direct consequence): A non-script verifier could leave the public wording promising a script. | The target spec and lesson 62 task require matching the lesson and curriculum wording to the verified caller before release. |

All four follow-ups passed local validation and independent recheck.
All seven findings in this batch are resolved. These are plan checks, not
target lab results.

### Final Correction Batch Recheck

Applied PF-010 and PF-016–023 as authorized plan edits. The installed
CodeOps parser accepts the revised plan. Local checks confirm 17 user
decisions, 145 unique tasks, all 100 lessons, and 46 active specification
cases across eight specification-first phases. The eight new cases are
wired into their execution steps. All named Make targets and local
document links resolve, `make site-check` passed, and `git diff --check`
is clean. Known limitations are unchanged.

The independent final recheck cleared all nine findings and found no
blocking or minor regressions in the eight plan files. It confirmed the
Linux-only learner scope, separate A500 and Workbench proofs, Clorraine-only
course source, exact-payload clearance, independent per-lesson publishing,
and specification-first execution. Guest acceptance and the full
repository gate are execution work.

### Consolidated Audit Evidence

The numbering is stable across rulings and rechecks. Findings concern the
audited plan; they do not establish new product defects or authorize product
work. A target probe can prove an existing route or reproduce a blocker.

| Finding | Problem in the audited plan | Evidence |
|---|---|---|
| PF-001 | The installed CodeOps status command rejects the plan: `00-index.md` lacks a recognised `Implements` identifier. | `codeops_plan.py --root . --plan plans/amiga-course --json` exits 1. Its parser accepts a named `REQ-*` target and does not accept `PLAN-*`. |
| PF-002 | The checklist says independent branches can proceed, but does not specify what happens to dependent tasks and aggregate phase checks when a lab fails, or when to author the blocker case. | `99-execution-plan.md:22–26,37–48,169–184,309–312`; installed `exec-plan/execution-protocol.md:11–17,122–123,256–276`. |
| PF-003 | The publication workflow cannot yet pin newly introduced source and distinguish a fix verified on a private branch from the released installer a learner can get. | `03-01-lesson-delivery.md:23–32,45–57,68–74`; `.github/workflows/docs.yml:3–11,47–58`; `RELEASE.md:65–83`. |
| PF-004 | The execution order waits for both hosts before a pilot can publish, although AR-16/17 allow a verified advertised route to go live while the two-host milestone remains open. | `99-execution-plan.md:75–79,98–103`; `00-ambiguity-register.md:31–32`. |
| PF-005 | The Workbench pilot can appear green without a true size change or a Clorraine repaint. Its negative fixture assumes an unbooted Workbench means there is no public screen. Dual-host cases do not explicitly run the close/relaunch step on both. | `07-testing-strategy.md:19–21`; `shim_hosted_amiga.c:1946–1960,1983–1997,3278–3285`; `shim_hosted_amiga_optional_ui.c:307–319`; [LockPubScreen notes](https://d0.se/autodocs/intuition.library/LockPubScreen). |
| PF-006 | The A1200 Workbench proof for lesson 51 is treated as part of the A500 classic path, including the prerequisite for the windowed game. | `03-02-target-labs.md:17–33,42–50`; `99-execution-plan.md:227`; `site/course/index.md:36–45,141–150`; `compiler/runtime/shim_hosted_amiga.c:1953–1958`. |
| PF-007 | The A500 paddle gate and existing teardown checks can pass without hearing the edited hit cue or closing with sound active. | `02-current-state.md:13`; `07-testing-strategy.md:16–18`; `examples/amiga/paddle.clo:174–206,232–247`; `docker/scripts/a500-paddle-smoke.sh:171–187`. |
| PF-008 | Tracker and timing cases lack a channel-coexistence and independent timing oracle. | `07-testing-strategy.md:31–33`; `stdlib/std.amiga.audio.clo:35–58`; `stdlib/std.amiga.timer.clo:28–36`. |
| PF-009 | A pen above 31 and a vague low-RGB distinction do not prove eight active bitplanes or eight bits in each palette component. | `03-02-target-labs.md:52`; `07-testing-strategy.md:47`; `compiler/runtime/shim_hosted_amiga.c:3114–3126,5220–5230,5294–5303`. |
| PF-010 | A 68000 binary booting on a 68020 guest satisfies part of ST-33 without proving the distinct 68020 build. | `07-testing-strategy.md:48`; `99-execution-plan.md:284`; `compiler/src/clorraine/toolchain.rs:59–63`; `spec/17-codegen.md:426–430`. |
| PF-011 | ST-34 can miss DEF-600 and leave raster DMA unrestored. It does not require fixed measurement windows while installed or an initial bit state that exposes missing restoration. | `07-testing-strategy.md:49`; `plans/00-roadmap.md:625`; `compiler/runtime/shim_hosted_amiga.c:953–974,5417–5427,5453–5466`; `docs/known-limitations.md:422–424`. |
| PF-012 | An immediate save failure cannot prove that the original and existing output remain intact if writing starts and then fails. | `07-testing-strategy.md:38`; `03-02-target-labs.md:55–63`; `stdlib/std.io.clo:24–43`; `compiler/runtime/shim_hosted_amiga.c:1565–1593`. |
| PF-013 | “Register” could imply making a private BOOPSI class public; ST-26 could pass a direct call without an Intuition-originated dispatcher call. | `00-ambiguity-register.md:27,65`; `07-testing-strategy.md:41`; `99-execution-plan.md:255–257`; `spec/12-ffi-contracts.md:150–175`; [RKM chapter 12](https://bastya.net/AmigaDevDocs/lib_12.html). |
| PF-014 | The ARexx exercise relies on an external script but does not name a permitted fixture within the Clorraine-only scope; the shipped gate does not use an external caller. | `01-requirements.md:23–26`; `07-testing-strategy.md:39`; `site/course/index.md:160`; `examples/amiga/optional-services.clo:106–158`. |
| PF-015 | The saved state, downloadable disk, linked executable and fallback are not qualified as distinct published payloads. A broken source pin or prerequisite must not pass via the media fallback. | `03-01-lesson-delivery.md:34–43`; `07-testing-strategy.md:23,51–52`; `AmigaPlayer.vue:45–52,315–329,462–470`; `LICENSE-EXCEPTION.md:31–34`; `THIRD_PARTY_NOTICES.md:8–23`. |
| PF-016 | ST-20 allows a fixed font or missing final GadTools control to pass the promised use of Workbench's fonts and controls. | `07-testing-strategy.md:35`; `examples/amiga/gui-showcase.clo:38–39`; `compiler/runtime/shim_hosted_amiga_optional_ui.c:91–119,144–152,237–269`; `plans/independent-assessment/findings/WS5-shims.md:294–311` (DEF-598). |
| PF-017 | ST-19 can pass via shortcuts or a requester without exposing a mouse-menu layout defect. | `07-testing-strategy.md:34`; `docker/scripts/a500-gui-smoke.sh:207–210`; `compiler/runtime/shim_hosted_amiga.c:2717–2759,2797–2846` (DEF-606). |
| PF-018 | Capstone tests can pass without the demo's measured frame budget, scoring and original game assets, or the inspector's full edit-and-save path. | `07-testing-strategy.md:51`; `site/course/index.md:30–34,214–216`. |
| PF-019 | Lessons 95–97 are implemented before the capstone packages their only concrete green case expects. | `99-execution-plan.md:44–48,314–322`; `07-testing-strategy.md:51`. |
| PF-020 | The first lesson could be reachable while the course badge, metadata and sidebar still say it is entirely coming soon. | `07-testing-strategy.md:22`; `site/course/index.md:1–17`; `site/.vitepress/config.ts:197–204`. |
| PF-021 | The combined loop could pass after servicing its sources one by one, without proving idle behaviour or service with overlapping events. | `07-testing-strategy.md:43`; `00-ambiguity-register.md:76`; `stdlib/std.amiga.exec.clo:179–192`; `stdlib/std.amiga.intuition.clo:331–335`. |
| PF-022 | Edition red checks only an absent package, and the final ST-38 wording implies a blocker fix must have occurred. | `99-execution-plan.md:311–312`; `07-testing-strategy.md:53,70–71`. |
| PF-023 | Manual staging prerequisites are too generic to distinguish the actual A500 floppy path from a normal Workbench boot plus a separate staging drive. | `03-02-target-labs.md:8–15,28–36`; `docker/scripts/a500-paddle-smoke.sh:101–134`; `docker/scripts/a1200-workbench-smoke.sh:76–86,125–130`. |

### Recommended Resolutions

Each row is a plan correction for the associated evidence. Confidence is
high on the plan defects and proposed corrections, except PF-014: no
qualifying ARexx fixture has been identified. The table proposes no new
compiler or SDK work. Any decision to apply plan changes is recorded here
before editing and rechecking the audited files.

| Finding | Severity · Primary dimension | Recommendation and rationale | User decision |
|---|---|---|---|
| PF-001 | 🟠 Major · 13 Codebase alignment | Give the existing standalone requirements in `01-requirements.md` the umbrella identifier `REQ-AMIGA-COURSE`, declare it on the index's `Implements` line, and rerun the installed status check. A separate RD would duplicate requirements ownership for no benefit to this plan. | Resolved — approved, applied, independently verified. |
| PF-002 | 🟠 Major · 11 Ordering | Keep one checklist. When a required blocker is reproduced, instantiate ST-38 then, record affected lesson and aggregate tasks as blocked with reasons, and use an authorized checkpoint or reorder for the independent tasks. This respects the actual executor's resume rules; multiple plan fragments would split progress authority. | Resolved — approved, applied, independently verified. |
| PF-003 | 🟠 Major · 5 Dependencies | Make verified lesson source and assets reachable at a durable public commit before publishing the page and index link against it through `main`. Treat an internal fixed revision as proof of the fix; publish the affected learner route once the exact released installer containing the fix has passed rehearsal. This uses the existing product release and site paths. | Resolved — approved, applied, independently verified after follow-up. |
| PF-004 | 🟠 Major · 3 Contradictions | The initial recommendation was to separate host publication checkpoints from the two-host milestone. The revised scope has one learner host. | Superseded by the user-approved Linux-only scope (AR-2, AR-17); narrow recheck passed. |
| PF-005 | 🟠 Major · 6 Feasibility | Probe genuine damaged-area repaint and a real resize on booted Workbench: observe learner code redrawing the edited state at the new drawable dimensions. Close and reopen in the same guest session on the Linux route. Use a deterministic startup-failure fixture, such as invalid geometry for rejection; test resource cleanup separately if failure occurs after acquisition. Reproduce any API blocker before scoping work. | Resolved — approved, applied, independently verified. |
| PF-006 | 🟠 Major · 12 Consistency | Label lesson 51 as an A1200/KS3.1 exception. Make lesson 39 prove cover/uncover and close on its own A500 route; reference 51 for the repaint concept. This preserves the approved Workbench pilot and the A500 path without requiring an otherwise unnecessary second resize lab. | Resolved — approved, applied, independently verified after follow-up. |
| PF-007 | 🟠 Major · 7 Testability | On the Linux learner route, repeat a real hit with the original and edited cues. Exercise a deliberately long, confirmed-active cue during normal close, verify stop and completion before release, then relaunch in the same guest. Record the existing gate as image and API-report evidence. | Resolved — approved, applied, independently verified. |
| PF-008 | 🟠 Major · 7 Testability | Specify an original MOD with known timing markers and a named channel policy; require an audible game cue during uninterrupted music and active stop-before-free proof. Use independent frame and audio timing references with expected values and tolerances. Probe the smallest Clorraine playback path before seeking support. | Resolved — approved, applied, independently verified after follow-up. |
| PF-009 | 🟠 Major · 7 Testability | Require rendered pens 1 and 129, which differ only in the eighth plane, and known colour pairs differing only in the least significant bit of each RGB component. Verify the effective native mode and palette independently of CSCR or a software shadow. | Resolved — approved, applied, independently verified. |
| PF-010 | 🟡 Minor · 2 Assumptions | First try the opt-in pinned GCC CPU route on one unchanged unit emitted from Clorraine. Verify the flags and a relevant disassembly, then run both builds in the named guests. If the route fails, record separate support evidence; keep the RTG test independent. | Resolved — approved, applied, independently verified. |
| PF-011 | 🟠 Major · 9 Edge cases | Count an independent lower-priority server over fixed frame windows before, during and after installation; prove the tested handler stops after removal. Separately seed a DMA state that changes during the lab and read back the affected bits after close. These controls expose faults a later or occasional callback misses. | Resolved — approved, applied, independently verified after follow-up. |
| PF-012 | 🟠 Major · 9 Edge cases | Use a bounded Save As: stage on the same guest volume, validate the completed bytes, then use a verified non-overwriting rename. Force failure after a nonzero write and test malformed input separately. Compare the original and any existing destination bytes and check that no incomplete final file is left. Prove this with current Clorraine before asking for support. | Resolved — approved, applied, independently verified after follow-up. |
| PF-013 | 🟠 Major · 1 Ambiguities | Use “create a private class and install its dispatcher.” Instantiate by class handle, prove an Intuition-originated call after setup, and check superclass delegation, separate state and disposal before class release. This matches the private-class ruling and tests the native boundary. | Resolved — approved, applied, independently verified. |
| PF-014 | 🟠 Major · 10 Scope | First qualify an unchanged, permitted guest script or caller as an external verifier, with published setup, a returned result, rejection, and a port reopen. If no fixture fits, keep the lesson planned and ask the owner before supplying a non-Clorraine fixture. The current in-process test cannot prove this route. | Resolved — approved, applied, independently verified, including the wording follow-up. |
| PF-015 | 🟠 Major · 8 Security and compliance | Qualify exact published state, disk, executable, and linked or embedded components. Test browser state restore and cold boot of an advertised ADF separately. An unqualified media payload can use cleared capture; a broken prerequisite, source pin or uncleared binary does not pass through that fallback. | Resolved — approved, applied, independently verified. |
| PF-016 | 🟠 Major · 7 Testability | Re-run the same build with a different Workbench font and palette. Check each rendered and interactive control, including the last, and test ASL success and cancel separately. This detects fixed fonts and the missing-control case. | Resolved — approved, applied, independently verified. |
| PF-017 | 🟠 Major · 7 Testability | Mouse-select at least two items under one menu header and check distinct actions on the A500. Reach each header by mouse if more than one is taught. Check shortcuts and requester cases separately. | Resolved — approved, applied, independently verified. |
| PF-018 | 🟠 Major · 4 Completeness | Give each capstone its own packaged acceptance: measured motion and frame-budget explanation; game controls, changing score, restart and original art/sound; Workbench open, edit, save and reopen with the expected palette and unchanged pixels and dimensions. | Resolved — approved, applied, independently verified. |
| PF-019 | 🟠 Major · 11 Ordering | Qualify packaging lessons 95–97 with small, earlier verified examples. Repeat those checks on the exact capstone packages later. This makes the packaging lessons independently publishable. | Resolved — approved, applied, independently verified. |
| PF-020 | 🟡 Minor · 12 Consistency | Include first-publication badge, social metadata and sidebar label updates in the first live lesson's release check. Verify that other entries remain visibly planned. | Resolved — approved, applied, independently verified. |
| PF-021 | 🟡 Minor · 7 Testability | Check the combined event loop both idle and with overlapping window, drop and timer input. Define a bounded time to service each source in the written case. | Resolved — approved, applied, independently verified. |
| PF-022 | 🟡 Minor · 7 Testability | Run one meaningful release red case against a runnable package with wrong content. Apply ST-38 at closeout only where separate blocker fixes occurred, and carry forward the original reproduction and rerun evidence. | Resolved — approved, applied, independently verified. |
| PF-023 | 🟡 Minor · 5 Dependencies | Start with locally staged A500 floppy boot and a separately booted licensed Workbench 3.1 plus scratch directory drive and Shell launch. Pin the Linux staging tools and guest settings; distinguish missing media from a reproduced tool failure. | Resolved — approved, applied, independently verified. |

## Ruling Batches

1. The user answered “ok” to applying PF-001–003 and PF-005–007 as plan
   edits. All six are applied, structurally verified and independently
   rechecked. PF-004 is superseded by the Linux-only scope revision.
2. The user answered “please do” to applying PF-008/009/011–015 as plan
   edits (tracker, AGA, interrupts and DMA, ILBM, BOOPSI, ARexx, and media).
   All seven applied, structurally verified and independently rechecked.
   The related wording follow-up also passed.
3. The user answered “apply” to PF-016–019 and the five minor findings
   (PF-010 and PF-020–023), as plan edits. Applied and structurally verified;
   all nine passed independent recheck. Product changes require separate scope
   approval.
