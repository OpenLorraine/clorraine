# Execution Plan: Amiga shim protocol fixes

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-01 09:06
> **Progress**: 57/57 tasks (100%)
> **CodeOps Artifact Schema**: 1

## Overview

Six phases (AR-26):
1. Exec and services: interrupt servers (#72), `card.resource` (#71), NV padding, public memory.
2. Graphics: blitter waits (#77), capture colours and goldens (#69), sprites at screen close.
3. Intuition: menu layout (#78), arrow pointer (#79), GadTools (#70).
4. DOS and devices: starting directory, `FileInfoBlock`, chip memory below V36.
5. Clipboard: refuse non-IFF writes (#67), clear with the empty FTXT clip, the spec table cell.
6. Closeout: final docs pass, registry, size evidence, `make verify`.

Feature phases 1–5 follow the specification-first order. Each ends with a docs task, so its commit
leaves the known limitations, registry rows, and AGENTS.md rows current (AGENTS.md prime
directive). Phase 6 adds no behaviour.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
| ----- | ----- | ----- |
| 1 | Exec and services | 12 |
| 2 | Graphics | 10 |
| 3 | Intuition | 11 |
| 4 | DOS and devices | 10 |
| 5 | Clipboard | 9 |
| 6 | Closeout | 5 |

**Total: 57 tasks across 6 phases.**

> **⚠️ EXECUTION RULE — APPLIES TO EVERY AGENT EXECUTING THIS PLAN:**
>
> The task checkboxes in the phase sections below are the **single source of truth** for
> progress. Every task line appears exactly once in this document. The executing agent MUST:
>
> 1. **On implementation:** mark the task `[~]` with a timestamp —
>    `- [~] 1.1.1 Task description ⏳ (implemented: YYYY-MM-DD HH:MM)`
> 2. **On verify pass:** promote it to `[x]` —
>    `- [x] 1.1.1 Task description ✅ (completed: YYYY-MM-DD HH:MM)`
> 3. **Update the Progress header** (`> **Progress**: X/Y tasks (Z%)`) and the Last Updated
>    stamp after EVERY task — never batch updates. Only `[x]` counts as complete.
> 4. **Resume** by scanning the phase sections top-to-bottom: the first `[~]` task is resumed
>    first, else the first `[ ]` task.
> 5. **On blocker:** mark the task `[!]` and append `Blocked: <short reason>` on the same line.
>    The plan lifecycle is `Ready`, `Executing`, `Done`, or `Blocked`, derived from these markers.
>
> Timestamps come from `date '+%Y-%m-%d %H:%M'` — never invented. Failure to keep the marks
> current means progress is invisible after crashes, context resets, or session handoffs.

Rules for every task:
- **Commits.** One commit per phase, in every commit mode, after the phase gate and review, so
  `main` never carries a red gate. With `--auto-commit` the commit is also pushed.
- **Docker image.** `make check` and the other `make -C docker exec` steps run with
  `IMAGE=clorraine-sdk:windows-cli` until the shared `clorraine-sdk:dev` image gains the
  `x86_64-pc-windows-gnu` target. The FS-UAE gate scripts read `IMAGE` from `docker/.env`
  (`clorraine-sdk:dev`, which has the m68k toolchain and FS-UAE); the make variable does not
  reach them.
- **No plan identifiers.** Source, tests, gate scripts, and doc comments restate rationale in
  plain language. They never cite AR/ST/ASM/DEF/PF identifiers or `plans/` (AGENTS.md).
- **Scratch.** Probe and scratch output goes under `build/tmp`. One-off check scripts live there
  and are deleted after their result is recorded here.
- **Review.** Each phase gets the dispatch AR-25 names: the correctness reviewer plus
  `amiga-platform-reviewer`; Phases 2, 4 and 5 add the memory-safety auditor. Packets include
  the blast-radius step (every caller and parallel path of the changed function) and the
  test-integrity step (an assertion must fail without the fix).
- **Displays.** FS-UAE gates run on private Xvfb displays, except `sdk-a500-exec` and
  `sdk-a500-text`, which use the desktop display: check that no interactive FS-UAE window is open
  first.
- **Red results.** A red-phase result that differs from 07's expectation is recorded with its
  evidence; a spec test is never edited to match the code.
- **Pins.** An existing impl pin whose text a task changes is updated in that same task, so the
  task verify stays green.
- **Spec suite.** Every red and green step also runs
  `cargo test --test amiga_protocol_spec_test` in the container (ST-24).

---

## Phase 1: Exec and services

> **Phase baseline tree**: c9467dad049c6fc9c60eb6e5e655cb0936e4df31 (commit `8c617014`; it is also the size-delta base of 6.1.3)
> **Scope mode**: strict · expected modification set: the task target paths below, plus `plans/amiga-shim-protocol-fixes/` and `plans/00-roadmap.md`
> **Reasoning**: high — the interrupt stub is hand-assembled code on every hosted-amiga build, proven across two machines and two C compilers.

### Step 1.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-1..ST-6, ST-24 · [03-06 §Probes](03-06-gates-and-docs.md#probes), [§Interrupt-chain fixture](03-06-gates-and-docs.md#interrupt-chain-fixture) · AR-9, AR-12, AR-20, AR-28, AR-31

- [x] 1.1.1 [spec-author] Write the probes `irq-probe`, `card-twice`, `nv-pad` and the ST-24 build test for them (SDK skip as the crash-safety suite does) — `examples/robustness/protocol/`, `compiler/tests/amiga_protocol_spec_test.rs` ✅ (completed: 2026-11-30 22:36)
- [x] 1.1.2 [spec-author] Write the test-only fixture and wire it: ✅ (completed: 2026-11-30 22:36)
  - **Fixture.** `irq-chain` counts inside its −10 servers while the Clorraine node is present,
    notes the nodes in between, runs its probe with `Execute`, removes its servers, then prints.
  - **A500.** It is built in the A500 gate's build step. A new `irq` case kind runs it between
    the walkers and parses both lines with ST-1's assertions; `probe_source()` gains a
    `protocol/` branch; every case starts with `CD SYS:`.
  - **A1200.** It is built in the `sdk-advanced-build` recipe and run on `sdk-a1200-addons` with
    ST-2's assertions.

  Files: `docker/scripts/irq-chain.c`, `docker/scripts/a500-fault-cleanup-smoke.sh`,
  `docker/scripts/a1200-addons-smoke.sh`, `Makefile`
- [x] 1.1.3 [spec-author] Add the ST-3 and ST-5 lines to their gates. `card-twice` and `irq-probe` join a new `PROTOCOL_A1200` list, built by a second `foreach` over `examples/robustness/protocol/` in the `sdk-a1200-addons` recipe; `nv-pad` is built in the `sdk-a600-ks31-addons` recipe — `docker/scripts/a1200-addons-smoke.sh`, `docker/scripts/a600-ks31-addons-smoke.sh`, `Makefile` ✅ (completed: 2026-11-30 22:36)
- [x] 1.1.4 Red phase: `cargo test --test amiga_protocol_spec_test` (in the container) and `make sdk-a500-fault-cleanup sdk-a1200-addons sdk-a600-ks31-addons`. Record ST-1 and ST-2 failing (V against T; N, BP and any `between` lines per machine, for AR-31), ST-3 and ST-5 failing, and the existing legs passing ✅ (completed: 2026-11-30 22:36)

> **Red phase (1.1.4), 2026-11-30:** `amiga_protocol_spec_test` 2/2 pass (ST-24 guard: the
> probes were written first). Gates:
> - **ST-1 (A500/KS1.3):** `irq: ok ticks 104 ports 30`; fixture `irqchain: err absent`, rc fail:
>   its −10 servers never ran while the Clorraine nodes were present (V = 0, P = 0). Walker
>   before = after. Red.
> - **ST-2 (A1200/KS3.1):** `irq: ok ticks 101 ports 23`; fixture `irqchain: err absent`. Red.
>   The fixture's rc 20 stops the startup-sequence, so `done.txt` is also missing.
> - **ST-3:** `card: ok a true b false`. Red.
> - **ST-5:** `nvpad: ok size 30 pad 5` (07 predicted `pad 7`; the count is the non-zero bytes
>   that followed the slice in memory). Red.
> - Existing legs: every other A500 case, the A1200 legs and crash-safety probes, and the A600
>   `ll`/`nv` lines pass.
> - **Gate fix (AR-33):** the first A500 run stopped at `xdftool` (the HDF copy had 25 KB free);
>   the gate now deletes six unused applications from its copy.
>
> **Task verify (runtime note):** each spec task is verified by the protocol spec suite and its
> red gates; `make check` runs after each implementation step and at the phase gate, before the
> phase's single commit.

### Step 1.2: Implementation

**Reference**: [03-01](03-01-exec-and-services.md) · AR-9..AR-11, AR-20, AR-21

- [x] 1.2.1 Route both servers through the three-word stub; dispatch functions in `is_Data`; stdlib interrupt doc (a PORTS handler runs on every level-2 interrupt no higher-priority server claims, never claims one, and must be short) — `compiler/runtime/shim_hosted_amiga.c`, `stdlib/std.amiga.interrupt.clo` ✅ (completed: 2026-11-30 23:03)
- [x] 1.2.2 Remove both `RemResource` calls; turn the `RemResource` pin into an absence pin — `compiler/runtime/shim_hosted_amiga_20.c`, `compiler/tests/amiga_workbench_impl_test.rs` ✅ (completed: 2026-11-30 23:03)
- [x] 1.2.3 Zero-padded NV store copy; `storeNonvolatile` doc; the `DeleteNV` D2 barrier (AR-34) — `compiler/runtime/shim_hosted_amiga_optional_services.c`, `stdlib/std.amiga.nonvolatile.clo` ✅ (completed: 2026-11-30 23:03)
- [x] 1.2.4 `MEMF_PUBLIC` at the AR-21 sites (semaphore, `cl_service_strdup`, commodity record, ARexx handle and lifetime record); the semaphore doc restates the caller rule — `compiler/runtime/shim_hosted_amiga_optional.c`, `compiler/runtime/shim_hosted_amiga_optional_services.c`, `stdlib/std.amiga.semaphore.clo` ✅ (completed: 2026-11-30 23:03)
- [x] 1.2.5 Green phase. ST-1, ST-2, ST-3, ST-5, ST-6 and ST-24 pass. Then: ✅ (completed: 2026-11-30 23:03)
  - run `make sdk-a600-services sdk-a1200-workbench` and check that the observed `status` has
    bit `0x40` clear;
  - set ST-4's expected lines in both scripts, and the `svc:` pins at
    `amiga_workbench_impl_test.rs:669` and `:689`;
  - if the status is non-zero, correct the `cardStatus` doc in `std.amiga.expansion.clo:64-66`;
  - record the values and the AR-31 PORTS status here.

  Files: `docker/scripts/a600-services-smoke.sh`, `docker/scripts/a1200-workbench-smoke.sh`,
  `compiler/tests/amiga_workbench_impl_test.rs`, `stdlib/std.amiga.expansion.clo`

> **Green phase (1.2.5), 2026-11-30:** spec suite 2/2; gates:
> - **ST-1 (A500/KS1.3):** `ok ticks 107 vblank 107 ports 30/30 between 1 0`; walker before =
>   after. One VERTB node sits between: `UAE heart beat` at −10, inserted before the fixture's
>   node at the same priority.
> - **ST-2 (A1200/KS3.1):** `ok ticks 101 vblank 101 ports 23/23 between 1 0` (the same UAE node).
> - **AR-31 PORTS status:** BP = 0 on both machines, so P == N is asserted (30/30, 23/23). The red
>   run's `err absent` means both chains were cut off at the Clorraine node.
> - **ST-3:** `card: ok a true b true`. **ST-4:** status observed 0 on A600/KS2.05 and
>   A1200/KS3.1 (bit `0x40` clear); the `svc:` lines and their pins are unchanged, and the
>   `cardStatus` doc stays correct.
> - **ST-5:** `nvpad: ok size 30 pad 0` after AR-34 (the `DeleteNV` D2 barrier) and the probe's
>   fill-literal correction; clean red `pad 7`. **ST-6:** `nv: ok n 23 size 30`.
> - `sdk-a600-services` and `sdk-a1200-workbench` pass unchanged.

### Step 1.3: Implementation tests, docs, and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests) · [03-06 §Docs](03-06-gates-and-docs.md#docs)

- [x] 1.3.1 Write the phase's function-scoped impl pins — `compiler/tests/amiga_protocol_impl_test.rs` ✅ (completed: 2026-11-30 23:03)
- [x] 1.3.2 Docs for this phase: re-evaluate both known-limitations files; update the Phase 1 rows of 03-06 §Docs, then run `make sdk-registry` — `docs/known-limitations.md`, `site/guide/known-limitations.md`, `docs/amiga-sdk/registry.tsv`, `docs/amiga-sdk/coverage.md`, `AGENTS.md`, `docker/scripts/a500-fault-cleanup-smoke.sh`, `docker/scripts/a1200-addons-smoke.sh`, `Makefile` ✅ (completed: 2026-11-30 23:04)
- [x] 1.3.3 Phase gate: `make check`, `make corpus-amiga` (vbcc builds the shim with the stub), `make sdk-a500-exec sdk-a500-fault-cleanup sdk-a1200-addons sdk-a600-addons sdk-a600-ks31-addons sdk-a600-services sdk-a1200-workbench corpus-fs-uae`; then the phase review ✅ (completed: 2026-11-30 23:24)

> **Phase gate (1.3.3), 2026-11-30:** `make check` 169 suites, 4747 passed, 0 failed;
> `make corpus-amiga` (gcc + vbcc) all match; `sdk-a500-exec`, `sdk-a500-fault-cleanup`,
> `sdk-a1200-addons`, `sdk-a600-addons`, `sdk-a600-ks31-addons`, `sdk-a600-services`,
> `sdk-a1200-workbench`, `corpus-fs-uae` all OK; no golden changed.
> **Review:** correctness reviewer (general agent with the project brief; the catalog role is not a
> subagent type here) and `amiga-platform-reviewer`: 0 critical, 0 major; RV-001, RV-002 minor,
> fixed ([05-findings.md](05-findings.md)). The platform reviewer's two questions were answered:
> the AR-31 fallback stays, and the A500 `irq` case now says its rc check sees the fixture.

**Deliverables**:
- [x] ST-1..ST-6, ST-24 (phase probes) green; PORTS evidence status recorded (AR-31); Phase 1 docs current

**Task verify**: `make check`
**Verify (gate)**: as 1.3.3

---

## Phase 2: Graphics

> **Phase baseline tree**: 57ebeba9a82953def1ec96dc38d29f1833b0155c (commit `92da0fb9`)
> **Reasoning**: high — goldens are regenerated, so the independent palette and pixel checks must hold before any golden changes.

### Step 2.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-7..ST-12, ST-24, ST-25 · [03-06 §Palette checks](03-06-gates-and-docs.md#palette-checks) · AR-7, AR-13, AR-30

- [x] 2.1.1 [spec-author] Write the probes `blit-race` (reading the fill's last pixel at once, then the checksums) and `sprite-close`, their ST-24 entries, and their A500 cases (ST-7, ST-12) — `examples/robustness/protocol/`, `compiler/tests/amiga_protocol_spec_test.rs`, `docker/scripts/a500-fault-cleanup-smoke.sh` ✅ (completed: 2026-11-30 23:33)
- [x] 2.1.2 [spec-author] Add `--palette N` to the CSCR converter and the ST-8/ST-9 palette assertions, placed before each golden compare — `docker/scripts/cscr2png.py`, `docker/scripts/a1200-workbench-smoke.sh`, `docker/scripts/a1200-ks30-addons-smoke.sh`, `docker/scripts/a600-addons-smoke.sh` ✅ (completed: 2026-11-30 23:33)
- [x] 2.1.3 Red phase: the spec suite and `make sdk-a500-fault-cleanup sdk-a1200-workbench sdk-a1200-ks30-addons sdk-a600-addons sdk-a1200-addons`. Record ST-8 and ST-9 failing (`aaaa00 …`), ST-7's result, and ST-12 and ST-25 as guards ✅ (completed: 2026-11-30 23:33)

> **Red phase (2.1.3), 2026-11-30:** spec suite 2/2. Gates:
> - **ST-8 (A1200/KS3.1) and ST-9 (A1200/KS3.0, A600/KS2.05):** red on all three captures,
>   with palette `aaaa00 00ffff 66bb00 ffffff` against `aaaaaa 000000 ffffff 6688bb`.
> - **ST-7:** `blitrace: ok last true same true` before the fix. The A500 blitter finished the
>   full-screen fill before the CPU read it; 07 lists this as a timing race that may pass.
> - **Guards:** ST-12 `spriteclose: ok` with walker before = after, including chip and mem.
>   ST-25 (`pub:` line and CSCR header) passes, and every other leg passes.

### Step 2.2: Implementation

**Reference**: [03-02](03-02-graphics.md) · AR-6, AR-13, AR-23, AR-30

- [x] 2.2.1 `WaitBlit` at the end of the three layer helpers; in `cl_screen_save_native`, open graphics (FALSE before any file on failure), then `WaitBlit`, before any plane is read; update `region-free.clo`'s comment — `compiler/runtime/shim_hosted_amiga.c`, `examples/robustness/crash-safety/region-free.clo` ✅ (completed: 2026-11-30 23:45)
- [x] 2.2.2 Capture palette through `GetRGB32` (V39+) or `GetRGB4`, with `GetRGB32` declared under `#ifndef` with the exact NDK 3.x prototype; remove the byte-triple branch; update the doc comment at `amiga_intuition_impl_test.rs:619` — `compiler/runtime/shim_hosted_amiga.c`, `compiler/tests/amiga_intuition_impl_test.rs` ✅ (completed: 2026-11-30 23:45)
- [x] 2.2.3 Sprite blank in screen close (every sprite, then one frame wait) and in `spriteDetach`; frame wait before freeing images; sprite docs — `compiler/runtime/shim_hosted_amiga.c`, `stdlib/std.amiga.sprite.clo` ✅ (completed: 2026-11-30 23:45)
- [x] 2.2.4 Green phase. ST-7, the ST-8/ST-9 palette lines, ST-12 and ST-25 pass. Then: ✅ (completed: 2026-11-30 23:45)
  - regenerate the three A1200 goldens with `CAPTURE_GOLDEN=1`;
  - run the ST-10 one-off index-image check;
  - confirm ST-11 (`a500-gui.png` byte-identical);
  - record the results here.

> **Green phase (2.2.4), 2026-11-30:** spec suite 2/2. Gates:
> - **ST-8:** `CAPTURE_GOLDEN=1 make sdk-a1200-workbench` passed its palette assertion and then
>   wrote the two goldens; the normal run compares AE 0.
> - **ST-9:** the same for `a1200-ks30-boopsi.png`; the A600 palette check passes.
> - **ST-10:** `a1200-workbench.png` 1280x512 and `-icon.png` 160x120 map 3 colours one-to-one
>   (`00ffff→000000`, `66bb00→ffffff`, `aaaa00→aaaaaa`); `a1200-ks30-boopsi.png` 640x400 maps 2
>   (`00ffff→000000`, `aaaa00→aaaaaa`). Same size and index image.
> - **ST-11:** `a500-gui.png` byte-identical; `sdk-a500-gui` OK.
> - **ST-7:** `blitrace: ok last true same true`. **ST-12:** `spriteclose: ok`, walker equal
>   including chip and mem. **ST-25:** `sdk-a1200-addons` OK.

### Step 2.3: Implementation tests, docs, and hardening

- [x] 2.3.1 Write the phase's function-scoped impl pins, including AR-23's guard and version-check pin and the capture's open → wait → `fopen` order — `compiler/tests/amiga_protocol_impl_test.rs` ✅ (completed: 2026-11-30 23:45)
- [x] 2.3.2 Docs for this phase: both known-limitations files (sprites, the capture, the other layer operations as #141); the Phase 2 rows of 03-06 §Docs; stdlib docs `layers`, `intuition` (`saveScreen`), `workbench` (`savePublicScreen`); then `make sdk-registry` — `docs/known-limitations.md`, `site/guide/known-limitations.md`, `docs/amiga-sdk/registry.tsv`, `docs/amiga-sdk/coverage.md`, `AGENTS.md`, `stdlib/std.amiga.layers.clo`, `stdlib/std.amiga.intuition.clo`, `stdlib/std.amiga.workbench.clo` ✅ (completed: 2026-11-30 23:45)
- [x] 2.3.3 Phase gate: `make check`, `make corpus-amiga` (the `GetRGB32` declaration on vbcc), `make sdk-a500-fault-cleanup sdk-a500-gui sdk-a500-sprites sdk-a500-text sdk-a500-assets sdk-a600-addons sdk-a1200-addons sdk-a1200-workbench sdk-a1200-ks30-addons`; then the phase review ✅ (completed: 2026-12-01 00:03)

> **Phase review, 2026-12-01:** correctness reviewer (general agent with the project brief),
> `amiga-platform-reviewer`, and `memory-safety-auditor`. **SR-001 (major, delegated ruling):**
> the claim that a freed sprite channel can keep naming its freed blank buffer was tested with a
> test-only probe:
> - On A600/KS3.1 (graphics V40), `copinit` channel 2 reads `sprstop` before, the image when shown,
>   and the blank when blanked. It is back on `sprstop` after `FreeSprite`, both with the screen
>   open and after `CloseScreen` (`FreeSprite` alone repoints it).
> - On A500/KS1.3, `copinit` never names the channel, so that model does not apply;
>   `SimpleSprites[2]` is 0 after `FreeSprite`.
>
> No code change for the hazard; the comments and known limitations now state only what was
> measured, and 1.3 stays the plan's residual limit 6. The minors SR-002, SR-003, SA-001 and
> RV-001 are fixed (wording; guards labelled as guards). Ledger: [05-findings.md](05-findings.md).

> **Phase gate (2.3.3), 2026-12-01:** `make check` 169 suites, 4750 passed, 0 failed;
> `make corpus-amiga` (gcc + vbcc, with the `GetRGB32` declaration) all match;
> `sdk-a500-sprites`, `sdk-a500-text`, `sdk-a500-assets` OK. Green-phase runs on the final
> runtime: `sdk-a500-fault-cleanup`, `sdk-a500-gui`, `sdk-a600-addons`, `sdk-a1200-addons`,
> `sdk-a1200-workbench`, `sdk-a1200-ks30-addons` OK (later changes: comments and docs only).

**Deliverables**:
- [x] ST-7..ST-12 and ST-25 green; three goldens regenerated with ST-10 evidence; Phase 2 docs current

**Task verify**: `make check`
**Verify (gate)**: as 2.3.3

---

## Phase 3: Intuition

> **Phase baseline tree**: 8a1971cc05fbc4facdff4e2c0c6165fcabb42d83 (commit `bcdf0cf1`)
> **Reasoning**: high — new host-window capture evidence and layout rules checked independently before their goldens exist.

### Step 3.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-13..ST-17, ST-24 · [03-06 §Gate-script changes](03-06-gates-and-docs.md#gate-script-changes), [§Menu and pointer captures](03-06-gates-and-docs.md#menu-and-pointer-captures) · AR-8, AR-14..AR-16, AR-32

- [x] 3.1.1 [spec-author] Write `menu-limits`, its ST-24 entry and A500 case (ST-15) — `examples/robustness/protocol/menu-limits.clo`, `compiler/tests/amiga_protocol_spec_test.rs`, `docker/scripts/a500-fault-cleanup-smoke.sh` ✅ (completed: 2026-12-01 00:19)
- [x] 3.1.2 [spec-author] Add the pointer and menu captures to the GUI gate, after the About leg, following 03-06 §Menu and pointer captures: ✅ (completed: 2026-12-01 00:19)
  - Intuition's keyboard controls and no host warps;
  - each crop retaken until two in a row match;
  - the pixel mapping;
  - a `CAPTURE_GOLDEN=1` path for the three goldens.

  Run the feasibility check (two identical runs, comparing the menu crops and pointer rows
  0–15 before the fix; the step counts; `(Xd, Yd)`; which Amiga key 1.3 accepts). If neither the
  keyboard controls nor host mouse with an input grab gives identical runs, mark this task `[!]`
  and stop for an owner ruling. Write the one-off rule-check script under `build/tmp`.
  File: `docker/scripts/a500-gui-smoke.sh`
- [x] 3.1.3 [spec-author] Add the integer-gadget region check (ST-16, crop `160x40+24+198`) — `docker/scripts/a600-addons-smoke.sh` ✅ (completed: 2026-12-01 00:19)
- [x] 3.1.4 Red phase: the spec suite and `make sdk-a500-fault-cleanup sdk-a600-addons`, plus `CAPTURE_GOLDEN=1 make sdk-a500-gui` (the red crops go to the rule check and are not committed; restore `docs/amiga-sdk/` afterwards). Record ST-15 and ST-16 failing, and the rule check failing on the ST-13/ST-14 crops (overlapping headers and items; pointer row 0 lost) ✅ (completed: 2026-12-01 00:19)

> **Feasibility and red phase (3.1.2, 3.1.4), 2026-12-01:**
> - **Keyboard controls (AR-35):** Intuition's keyboard controls did not move the pointer or
>   press the menu button on FS-UAE/KS1.3, and the 640x256 `--crop=1` window did not show the
>   bar. So the gate uses the named fallback: host mouse under `--initial-input-grab=1` in a
>   640x512 window with `--zoom=640x512`.
> - **Feasibility:** two full `CAPTURE_GOLDEN=1` runs gave identical crops (pointer, File,
>   Help: AE 0). The red crops were not committed, and `docs/amiga-sdk/` was restored.
> - **ST-13 rule check, red:** only `Help` is drawn, at x 0, over `File`; the menu box is a
>   one-glyph box.
> - **ST-14 rule check, red:** stray pointer pixels below the arrow.
> - **ST-15:** `menulimits: ok menus 12 long true` (red). **ST-16:** the integer-gadget region
>   has 1 colour (red).
> - Spec suite 2/2; every other leg passes.

### Step 3.2: Implementation

**Reference**: [03-03](03-03-intuition.md) · AR-8, AR-14, AR-16, AR-32

- [x] 3.2.1 Menu layout from the screen font, with the command-character width in the key column, the AR-32 refusals measured on the drawn menu box (`BarHBorder`, `MenuHBorder`, `MenuVBorder`), and empty headers keeping their place; update the menu pins for the intended change; menu docs — `compiler/runtime/shim_hosted_amiga.c`, `compiler/tests/amiga_intuition_impl_test.rs`, `stdlib/std.amiga.intuition.clo` ✅ (completed: 2026-12-01 00:28)
- [x] 3.2.2 72-byte arrow pointer image; a frame wait between `ClearPointer` and freeing the image; update the pointer pins for the intended change — `compiler/runtime/shim_hosted_amiga.c`, `compiler/tests/amiga_intuition_impl_test.rs` ✅ (completed: 2026-12-01 00:28)
- [x] 3.2.3 GadTools `count + 1`, no `== 0` tests, partial-build cleanup; `buildGadgets` doc — `compiler/runtime/shim_hosted_amiga_optional_ui.c`, `stdlib/std.amiga.gadtools.clo` ✅ (completed: 2026-12-01 00:28)
- [x] 3.2.4 Green phase. ST-15, ST-16 and ST-17 pass, and the rule check passes on the new crops. Then: ✅ (completed: 2026-12-01 00:28)
  - write the crops with `CAPTURE_GOLDEN=1 make sdk-a500-gui` as
    `docs/amiga-sdk/a500-gui-{pointer,menu-file,menu-help}.png`;
  - rerun `make sdk-a500-gui` for ST-13 and ST-14 (AE 0) and ST-11;
  - record the results here.

> **Green phase (3.2.4), 2026-12-01:**
> - `CAPTURE_GOLDEN=1 make sdk-a500-gui` wrote `a500-gui-{pointer,menu-file,menu-help}.png`, and
>   the rerun compares AE 0 (ST-13, ST-14); the native `a500-gui.png` is unchanged (ST-11).
> - ST-15 `menulimits: ok menus 8 long false`. ST-16: the integer-gadget region is drawn. ST-17:
>   `gt: ok gad 4`, `boopsi: ok val 42`.
> - **Rule check (one-off script, deleted), for the gate's topaz 9 (AR-36):**
>   - headers side by side: `File` highlight 1..60, `Help` 61..120;
>   - items 11 apart, command characters whole, menu box about 100 wide;
>   - pointer: 16 rows of the arrow, 0 pixels below row 15. **Pass.**
> - Found: the labels are invisible (pen 1 on a pen-1 box), which predates the fix; filed as
>   #142.

### Step 3.3: Implementation tests, docs, and hardening

- [x] 3.3.1 Write the phase's function-scoped impl pins — `compiler/tests/amiga_protocol_impl_test.rs` ✅ (completed: 2026-12-01 00:28)
- [x] 3.3.2 Docs for this phase: ✅ (completed: 2026-12-01 00:29)
  - both known-limitations files, the Phase 3 rows of 03-06 §Docs, then `make sdk-registry`;
  - the site's GUI page and screenshots page and the README name the Build and Quit buttons;
  - recapture `gui31-showcase.png` (1280×512, four colours, same framing) from an A1200/KS3.1
    Workbench run of `gui-showcase`.

  Files: `docs/known-limitations.md`, `site/guide/known-limitations.md`,
  `docs/amiga-sdk/registry.tsv`, `docs/amiga-sdk/coverage.md`, `AGENTS.md`,
  `site/examples/gui.md`, `site/amiga/screenshots.md`, `site/public/screenshots/gui31-showcase.png`,
  `README.md`, `docker/scripts/a500-gui-smoke.sh` (its header comment)
- [x] 3.3.3 Phase gate: `make check`, `make site-check`, `make sdk-a500-gui sdk-a500-fault-cleanup sdk-a600-addons sdk-a1200-ks30-addons`; then the phase review ✅ (completed: 2026-12-01 00:42)

> **Phase gate (3.3.3), 2026-12-01:** `make check` 169 suites, 4753 passed, 0 failed;
> `make site-check` OK. Green-phase runs on the final runtime: `sdk-a500-gui`,
> `sdk-a500-fault-cleanup`, `sdk-a600-addons`, `sdk-a1200-ks30-addons` OK (later changes: docs
> only).
> **Review:** correctness reviewer (general agent with the project brief): no findings in the
> phase; one older defect (GadTools labels) filed as #143. `amiga-platform-reviewer`: SR-001
> minor (the bottom-edge refusal has no target run; now stated in known limitations).
> Questions answered: the item refusal is conservative (stated); 2.0+ menus are scoped to 1.3
> evidence in §21; the nix13 include tree is NDK 3.2 (filed #144).

**Deliverables**:
- [x] ST-13..ST-17 green; three new GUI goldens checked against the rules; Phase 3 docs and site current

**Task verify**: `make check`
**Verify (gate)**: as 3.3.3

---

## Phase 4: DOS and devices

> **Phase baseline tree**: dfc37a9b205ec2e2971f878048593c1f4d900290 (commit `25447f2d`)
> **Reasoning**: high — exit-path ordering and a DMA bounce buffer on the break path.

### Step 4.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-18..ST-20, ST-24 · [03-06 §Gate-script changes](03-06-gates-and-docs.md#gate-script-changes) · AR-17, AR-18

- [x] 4.1.1 [spec-author] Write `cd-twice`, `cd-fault`, `cd-break` (outputs as ST-18 states), their ST-24 entries and cases; add the walker's `cd` field before `chip` (from `Examine` of `Lock("")`, `?` on failure) — `examples/robustness/protocol/`, `compiler/tests/amiga_protocol_spec_test.rs`, `docker/scripts/fault-cleanup-walker.c`, `docker/scripts/a500-fault-cleanup-smoke.sh` ✅ (completed: 2026-12-01 00:48)
- [x] 4.1.2 [spec-author] Write `chip-io`, its ST-24 entry and its case as the last case; pin `--slow-memory=512` in the A500 fault-cleanup gate — `examples/robustness/protocol/chip-io.clo`, `compiler/tests/amiga_protocol_spec_test.rs`, `docker/scripts/a500-fault-cleanup-smoke.sh` ✅ (completed: 2026-12-01 00:48)
- [x] 4.1.3 Red phase: the spec suite and `make sdk-a500-fault-cleanup`; record ST-18 failing (`cd` differs) and ST-19's result (a crash with no `chipio` line is an accepted red result) ✅ (completed: 2026-12-01 00:48)

> **Red phase (4.1.3), 2026-12-01:** spec suite 2/2. `sdk-a500-fault-cleanup`:
> - **ST-18:** `cd-twice`, `cd-fault`, and `cd-break` fail the walker compare (`cd Workbench1.3`
>   before, `cd l` after), each with its expected output and rc.
> - **ST-19:** `chipio: ok dos 0 buf 0`. Both reads missed the bootblock; no crash.
> - Every other case passes with the new `cd` field (irq 102 = 102, ports 29/29).

### Step 4.2: Implementation

**Reference**: [03-04](03-04-dos-and-devices.md) · AR-17, AR-18, AR-22

- [x] 4.2.1 Starting-directory ownership and exit restore; `setCurrentDir` doc — `compiler/runtime/shim_hosted_amiga.c`, `stdlib/std.amiga.dos.clo` ✅ (completed: 2026-12-01 00:54)
- [x] 4.2.2 `AllocMem` `FileInfoBlock`s in the three DOS helpers (name helpers return 0 on failure; the volume helper allocates on its fallback path only) — `compiler/runtime/shim_hosted_amiga.c` ✅ (completed: 2026-12-01 00:54)
- [x] 4.2.3 Chip buffers and the bounce below V36, with the bounce freed after the wait and in `cl_device_close`; update the pins at `amiga_exec_impl_test.rs:427` and `:431`; device docs — `compiler/runtime/shim_hosted_amiga.c`, `compiler/tests/amiga_exec_impl_test.rs`, `stdlib/std.amiga.exec.clo` ✅ (completed: 2026-12-01 00:54)
- [x] 4.2.4 Green phase: ST-18, ST-19, ST-20 pass ✅ (completed: 2026-12-01 00:54)

> **Green phase (4.2.4), 2026-12-01:** `sdk-a500-fault-cleanup` OK:
> - `cd-twice`, `cd-fault`, and `cd-break` leave `cd Workbench1.3` (ST-18);
> - `chipio: ok dos 1 buf 1` with 512 KB of slow RAM pinned (ST-19).
>
> `sdk-a500-exec` and `sdk-a500-assets` are unchanged (ST-20).

### Step 4.3: Implementation tests, docs, and hardening

- [x] 4.3.1 Write the phase's function-scoped impl pins, including the bounce free in `cl_device_close` (the only evidence for Ctrl-C during a bounced request) — `compiler/tests/amiga_protocol_impl_test.rs` ✅ (completed: 2026-12-01 00:54)
- [x] 4.3.2 Docs for this phase: both known-limitations files (the starting directory, the Workbench-launch row, the chip bounce and the `io_Data` note); the Phase 4 rows of 03-06 §Docs; then `make sdk-registry` — `docs/known-limitations.md`, `site/guide/known-limitations.md`, `docs/amiga-sdk/registry.tsv`, `docs/amiga-sdk/coverage.md`, `AGENTS.md`, `docker/scripts/a500-fault-cleanup-smoke.sh`, `Makefile` (the fault-cleanup comment) ✅ (completed: 2026-12-01 00:54)
- [x] 4.3.3 Phase gate: `make check`, `make sdk-a500-fault-cleanup sdk-a500-exec sdk-a500-assets run-fault-amiga`; then the phase review ✅ (completed: 2026-12-01 01:11)

> **Phase gate (4.3.3), 2026-12-01:**
> - `make check`: 169 suites, 4756 passed, 0 failed. `make run-fault-amiga`: all faults match
>   (16 on `hosted-amiga`, 15 on `hosted-amiga-13`).
> - `sdk-a500-fault-cleanup` OK on the final tree, with the slow-RAM assertion for `chip-io`.
> - `sdk-a500-exec` and `sdk-a500-assets` are OK from the green run on the final runtime; only
>   comments and docs changed since.
>
> **Review:** correctness reviewer (general agent with the project brief) and the memory-safety
> auditor found nothing. `amiga-platform-reviewer` raised three minors:
> - SR-001: the docs now tie the version boundary to trackdisk-class reads and writes, and the
>   2.0+ raw DMA gap is filed as #145.
> - SR-002: the walker compares only the directory name; deferred, and stated in known
>   limitations.
> - SR-003: the gate now asserts that the A500 has slow RAM for `chip-io`.

**Deliverables**:
- [x] ST-18..ST-20 green; Phase 4 docs current

**Task verify**: `make check`
**Verify (gate)**: as 4.3.3

---

## Phase 5: Clipboard

> **Phase baseline tree**: 90ce5b31259fe85e6c7012b8128c542c1e2bdf40 (commit `3623bf9a`)
> **Reasoning**: medium — a local input check and one fixed clip, on two device versions.

### Step 5.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-21..ST-24 · [03-05](03-05-clipboard.md) · AR-4, AR-5 (amended)

- [x] 5.1.1 [spec-author] Prepare the probes and gate lines: ✅ (completed: 2026-12-01 01:18)
  - write `clip-reject`, its ST-24 entry, and its lines on both gates; it joins
    `PROTOCOL_A1200` and is built in the `sdk-a600-addons` recipe beside `clip-iff`;
  - change `clip-raw` so a refused first write no longer ends it and its second write is the
    24-byte FTXT clip, with the header comment saying why; its line `clipraw: ok w2 true` is
    unchanged.

  Files: `examples/robustness/protocol/clip-reject.clo`,
  `examples/robustness/crash-safety/clip-raw.clo`, `compiler/tests/amiga_protocol_spec_test.rs`,
  `docker/scripts/a1200-addons-smoke.sh`, `docker/scripts/a600-addons-smoke.sh`, `Makefile`
- [x] 5.1.2 [spec-author] Amend the §14.18 table cell, by the owner's ruling: the `clipboardClear` Rules cell changes from "zero-length clip" to "empty FTXT form (`FORM`, size 4, `FTXT`)". No other spec text changes; run `./spec/check.sh` — `spec/appendix-stdlib.md` ✅ (completed: 2026-12-01 01:18)
- [x] 5.1.3 Red phase: the spec suite and `make sdk-a1200-addons sdk-a600-addons`; record ST-21 failing and ST-23 holding (a guard) ✅ (completed: 2026-12-01 01:18)

> **Red phase (5.1.3), 2026-12-01:** spec suite 2/2; `./spec/check.sh` OK with the amended
> cell. ST-21 is red on both machines: `clipreject: ok w1 true w2 true r1 24 r2 8` on A1200/KS3.1
> and A600/KS2.05 (the raw write is accepted, and the zero-length clear reads back 8 bytes).
> ST-23 (`clipraw: ok w2 true`, the changed probe) and ST-22 (`clip-iff`, `svc-clip`) hold as
> guards.

### Step 5.2: Implementation

**Reference**: [03-05](03-05-clipboard.md) · AR-4, AR-5

- [x] 5.2.1 `FORM` check before the write; empty FTXT clear; clipboard docs — `compiler/runtime/shim_hosted_amiga_optional_services.c`, `stdlib/std.amiga.clipboard.clo` ✅ (completed: 2026-12-01 01:23)
- [x] 5.2.2 `optional-services` writes an FTXT clip — `examples/amiga/optional-services.clo` ✅ (completed: 2026-12-01 01:23)
- [x] 5.2.3 Green phase: ST-21, ST-22, ST-23 pass ✅ (completed: 2026-12-01 01:23)

> **Green phase (5.2.3), 2026-12-01:** `sdk-a1200-addons` and `sdk-a600-addons` OK:
> - ST-21: `clipreject: ok w1 false w2 true r1 24 r2 12` on both machines;
> - ST-22: `clip-iff` and `svc-clip` (`clip: ok n 4`, now an FTXT write) unchanged;
> - ST-23: `clipraw: ok w2 true`.

### Step 5.3: Implementation tests, docs, and hardening

- [x] 5.3.1 Write the phase's function-scoped impl pins — `compiler/tests/amiga_protocol_impl_test.rs` ✅ (completed: 2026-12-01 01:23)
- [x] 5.3.2 Docs for this phase: both known-limitations files (§5 clipboard rows, and §4's Clipboard row with the hold-off's new wording); the Phase 5 rows of 03-06 §Docs; then `make sdk-registry` — `docs/known-limitations.md`, `site/guide/known-limitations.md`, `docs/amiga-sdk/registry.tsv`, `docs/amiga-sdk/coverage.md`, `AGENTS.md`, `Makefile` (the A600 clipboard comment) ✅ (completed: 2026-12-01 01:23)
- [x] 5.3.3 Phase gate: `make check`, `make sdk-a1200-addons sdk-a600-addons`; then the phase review ✅ (completed: 2026-12-01 01:35)

> **Phase gate (5.3.3), 2026-12-01:**
> - `make check`: 169 suites, 4757 passed, 0 failed.
> - `sdk-a1200-addons` and `sdk-a600-addons` OK from the green run on the final runtime; only
>   comments and docs changed since.
>
> **Review:**
> - The correctness reviewer (general agent with the project brief) and the memory-safety auditor
>   found nothing. The auditor ran a host ASan/UBSan check of the FORM test's edge cases.
> - `amiga-platform-reviewer` raised two minors, both fixed:
>   - SR-001: the docs now give the library's own contract (one `FORM`; `CAT`/`LIST` refused)
>     instead of "the devices keep only IFF clips", since the devices discard raw data on an
>     empty unit and store it padded otherwise;
>   - SR-002: the A600 gate's header comment.

**Deliverables**:
- [x] ST-21..ST-23 green; the spec cell amended; Phase 5 docs current

**Task verify**: `make check`
**Verify (gate)**: as 5.3.3

---

## Phase 6: Closeout

> **Phase baseline tree**: 4a8c6a028cda2996d15c009c804bd29d3e3ac3f7 (commit `b4cf5f66`)
> **Reasoning**: medium — docs and evidence; no behaviour change.

### Step 6.1: Final docs pass, evidence, and the plan gate

**Reference**: [03-06 §Docs](03-06-gates-and-docs.md#docs) · AR-24, AR-27, AR-29

- [x] 6.1.1 Final pass: both known-limitations files, every AGENTS.md gate row, gate and Makefile comment, and stdlib doc the plan touched; correct anything still stale — `docs/known-limitations.md`, `site/guide/known-limitations.md`, `AGENTS.md` ✅ (completed: 2026-12-01 01:37)
- [x] 6.1.2 Final registry pass; `make sdk-registry` regenerates the coverage page — `docs/amiga-sdk/registry.tsv`, `docs/amiga-sdk/coverage.md` ✅ (completed: 2026-12-01 01:37)
- [x] 6.1.3 Size evidence (AR-24), following the crash-safety plan's method: ✅ (completed: 2026-12-01 01:44)
  - run `make bench-base COMMIT=<Phase 1 baseline tree>`, then `make bench` and
    `make bench-compare` (empty `REQUIRE`);
  - record the release `.text` at base and head (`-O2`, section GC, measured unstripped) of
    `gui`, `scroller`, `exec-demo`, `sprite-demo`, `imageviewer` (`hosted-amiga-13`) and
    `services`, `workbench`, `optional-intuition`, `optional-services`, `optional-nonvolatile`,
    `optional-exec20`, `optional-boopsi`, `gui-showcase` (`hosted-amiga`).
  Evidence (2026-12-01): `bench-compare` passed, instructions and benchmark `.text` +0.0%, generated C +3.9–4.2% (advisory); release `.text` deltas from -56 B (`services`) to +768 B (`gui-showcase`, +2.2%); full table in [07 §Size evidence](07-testing-strategy.md#size-evidence).
- [x] 6.1.4 Plan gate: `make verify` and `make corpus-amiga` ✅ (completed: 2026-12-01 02:38)
  Evidence (2026-12-01): the first `make verify` passed `check` and every FS-UAE leg and failed at `corpus-amiga` on a vbcc "statement has no effect" warning from Phase 4's `cl_dos_restore_dir` (GATE-001 in [05](05-findings.md), fixed with the `#ifndef __VBCC__` idiom; GCC output unchanged); then `check` (169 suites, 0 failed), `corpus-amiga` (no vbcc warning), `differential`, `corpus-fs-uae`, and `run-fault-amiga` (16 + 15 faults) all passed.
- [x] 6.1.5 Close-out: ✅ (completed: 2026-12-01 09:06)
  - update the roadmap rows (DEF-595, DEF-597..DEF-600, DEF-605..DEF-607, the plan row) and the
    index status;
  - with the owner's approval, close #67, #69, #70, #71, #72, #77, #78, #79, tick the six minor
    items on #92, and comment on theme #48 (close it once all its items are done);
  - file the clipboard text-helper (FTXT) follow-up issue that AR-4 promised, after searching
    for an existing one;
  - reference #141 for the remaining layer operations.

**Deliverables**:
- [x] Docs, registry, known limitations current; `make verify` green

**Verify (gate)**: `make verify && make corpus-amiga`

---

## Dependencies

```
Phase 1 (fixture, probe dir, protocol test files, PROTOCOL_A1200)
    ↓
Phase 2 (palette checks and the capture's graphics open, before Phase 3's A600 region check reuses the capture)
    ↓
Phase 3 ── Phase 4 ── Phase 5   (independent of each other; run in this order)
    ↓
Phase 6
```

---

## Success Criteria

**Feature is complete when:**

1. ✅ All phases completed
2. ✅ `make verify` and `make corpus-amiga` pass
3. ✅ No warnings or errors on any leg (`-Werror` gcc nix13 and nix20, vbcc build)
4. ✅ No dead code: the removed constants and branches are gone, no unused helpers
5. ✅ No safe program can make the OS or DMA reach memory it does not own through the changed entries; the remaining layer operations are recorded as #141
6. ✅ Documentation updated in each phase's commit (FR-17)
7. ✅ Each phase reviewed per AR-25
8. ✅ Post-completion project re-analysis (handled by the exec-plan skill)
