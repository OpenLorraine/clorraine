# Execution Plan: Amiga shim protocol fixes

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-11-30 18:04
> **Progress**: 0/51 tasks (0%)
> **CodeOps Artifact Schema**: 1

## Overview

Six phases (AR-26):
1. Exec and services: interrupt servers (#72), `card.resource` (#71), NV padding, public memory.
2. Graphics: blitter waits (#77), capture colours and goldens (#69), sprites at screen close.
3. Intuition: menu layout (#78), arrow pointer (#79), GadTools (#70).
4. DOS and devices: starting directory, `FileInfoBlock`, chip memory below V36.
5. Clipboard: refuse non-IFF writes (#67), clear with the empty FTXT clip.
6. Closeout: docs, registry, size evidence, `make verify`.

Feature phases 1–5 follow the specification-first order. Phase 6 adds no behaviour.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
| ----- | ----- | ----- |
| 1 | Exec and services | 11 |
| 2 | Graphics | 9 |
| 3 | Intuition | 10 |
| 4 | DOS and devices | 9 |
| 5 | Clipboard | 7 |
| 6 | Closeout | 5 |

**Total: 51 tasks across 6 phases.**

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
- Commits follow the exec-plan commit mode; with `--auto-commit`, one commit and push per phase,
  after the phase gate and review, so `main` never carries a red gate. Gates run with
  `IMAGE=clorraine-sdk:windows-cli` until the shared `clorraine-sdk:dev` image gains the
  `x86_64-pc-windows-gnu` target.
- Source, tests, gate scripts, and doc comments restate rationale in plain language. They never
  cite AR/ST/ASM/DEF identifiers or `plans/` (AGENTS.md).
- Probe and scratch output goes under `build/tmp`; one-off check scripts live there and are deleted
  after their result is recorded here.
- Review dispatch per phase (AR-25): correctness reviewer plus `amiga-platform-reviewer`; phases 2, 4
  and 5 add the memory-safety auditor. Packets include the blast-radius step (every caller and
  parallel path of the changed function) and the test-integrity step (an assertion must fail
  without the fix).
- FS-UAE gates run on private Xvfb displays, except `sdk-a500-exec` and `sdk-a500-text`, which use
  the desktop display: check that no interactive FS-UAE window is open first.
- A red-phase result that differs from 07's expectation is recorded with its evidence; a spec test
  is never edited to match the code.

---

## Phase 1: Exec and services

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: high — the interrupt stub is hand-assembled code on every hosted-amiga build, proven across two machines and two C compilers.

### Step 1.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-1..ST-6, ST-24 · [03-06 §Probes](03-06-gates-and-docs.md#probes), [§Interrupt-chain fixture](03-06-gates-and-docs.md#interrupt-chain-fixture) · AR-9, AR-12, AR-20, AR-28, AR-31

- [ ] 1.1.1 [spec-author] Write the probes `irq-probe`, `card-twice`, `nv-pad` and the ST-24 build test for them (SDK skip as the crash-safety suite does) — `examples/robustness/protocol/`, `compiler/tests/amiga_protocol_spec_test.rs`
- [ ] 1.1.2 [spec-author] Write the test-only fixture and wire it: `irq-chain` built for both gates; the A500 case flag that starts it with `Run`; the ST-1 and ST-2 assertions — `docker/scripts/irq-chain.c`, `docker/scripts/a500-fault-cleanup-smoke.sh`, `docker/scripts/a1200-addons-smoke.sh`, `Makefile`
- [ ] 1.1.3 [spec-author] Add the ST-3 and ST-5 lines to their gates — `docker/scripts/a1200-addons-smoke.sh`, `docker/scripts/a600-ks31-addons-smoke.sh`, `Makefile`
- [ ] 1.1.4 Red phase: `cargo test --test amiga_protocol_spec_test` (in the container) and `make sdk-a500-fault-cleanup sdk-a1200-addons sdk-a600-ks31-addons`; record ST-1/ST-2 (`missed`, and N per machine for AR-31), ST-3, ST-5 failing, with the existing legs passing

### Step 1.2: Implementation

**Reference**: [03-01](03-01-exec-and-services.md) · AR-9..AR-11, AR-20, AR-21

- [ ] 1.2.1 Route both servers through the three-word stub; dispatch functions in `is_Data`; stdlib interrupt doc — `compiler/runtime/shim_hosted_amiga.c`, `stdlib/std.amiga.interrupt.clo`
- [ ] 1.2.2 Remove both `RemResource` calls — `compiler/runtime/shim_hosted_amiga_20.c`
- [ ] 1.2.3 Zero-padded NV store copy; `storeNonvolatile` doc — `compiler/runtime/shim_hosted_amiga_optional_services.c`, `stdlib/std.amiga.nonvolatile.clo`
- [ ] 1.2.4 `MEMF_PUBLIC` for the semaphore, commodity, and ARexx records; semaphore doc restates the caller rule — `compiler/runtime/shim_hosted_amiga_optional.c`, `compiler/runtime/shim_hosted_amiga_optional_services.c`, `stdlib/std.amiga.semaphore.clo`
- [ ] 1.2.5 Green phase: ST-1, ST-2, ST-3, ST-5, ST-6, ST-24 pass; run `make sdk-a600-services sdk-a1200-workbench`, check the observed `status` has bit `0x40` clear, then set ST-4's expected lines in both scripts and record the values here

### Step 1.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests)

- [ ] 1.3.1 Write the phase's impl pins; turn the `RemResource` pin into an absence pin — `compiler/tests/amiga_protocol_impl_test.rs`, `compiler/tests/amiga_workbench_impl_test.rs`
- [ ] 1.3.2 Phase gate: `make check`, `make corpus-amiga` (vbcc builds the shim with the stub), `make sdk-a500-exec sdk-a500-fault-cleanup sdk-a1200-addons sdk-a600-ks31-addons sdk-a600-services sdk-a1200-workbench corpus-fs-uae`; then the phase review

**Deliverables**:
- [ ] ST-1..ST-6, ST-24 (phase probes) green; PORTS evidence status recorded (AR-31)

**Task verify**: `make check`
**Verify (gate)**: as 1.3.2

---

## Phase 2: Graphics

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: high — goldens are regenerated, so the independent palette and pixel checks must hold before any golden changes.

### Step 2.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-7..ST-12, ST-24 · [03-06 §Palette checks](03-06-gates-and-docs.md#palette-checks) · AR-7, AR-13, AR-30

- [ ] 2.1.1 [spec-author] Write the probes `blit-race`, `sprite-close`, their ST-24 entries, and their A500 cases (ST-7, ST-12) — `examples/robustness/protocol/`, `compiler/tests/amiga_protocol_spec_test.rs`, `docker/scripts/a500-fault-cleanup-smoke.sh`
- [ ] 2.1.2 [spec-author] Add `--palette N` to the CSCR converter and the ST-8/ST-9 palette assertions, placed before each golden compare — `docker/scripts/cscr2png.py`, `docker/scripts/a1200-workbench-smoke.sh`, `docker/scripts/a1200-ks30-addons-smoke.sh`, `docker/scripts/a600-addons-smoke.sh`
- [ ] 2.1.3 Red phase: `make sdk-a500-fault-cleanup sdk-a1200-workbench sdk-a1200-ks30-addons sdk-a600-addons`; record ST-8/ST-9 failing (`aaaa00 …`), ST-7's result, and ST-12 as a guard

### Step 2.2: Implementation

**Reference**: [03-02](03-02-graphics.md) · AR-6, AR-13, AR-30

- [ ] 2.2.1 `WaitBlit` at the end of the three layer helpers and before the capture reads planes; update `region-free.clo`'s comment — `compiler/runtime/shim_hosted_amiga.c`, `examples/robustness/crash-safety/region-free.clo`
- [ ] 2.2.2 Capture palette through `GetRGB32` (V39+) or `GetRGB4`; remove the byte-triple branch — `compiler/runtime/shim_hosted_amiga.c`
- [ ] 2.2.3 Sprite blank helper in screen close and `spriteDetach`; frame wait before freeing images; sprite docs — `compiler/runtime/shim_hosted_amiga.c`, `stdlib/std.amiga.sprite.clo`
- [ ] 2.2.4 Green phase: ST-7, ST-8/ST-9 palette lines, ST-12 pass; then regenerate the three A1200 goldens with `CAPTURE_GOLDEN=1`, run the ST-10 one-off index-image check, and confirm ST-11 (`a500-gui.png` byte-identical); record the results here

### Step 2.3: Implementation tests and hardening

- [ ] 2.3.1 Write the phase's impl pins, including AR-23's version-check pin for `GetRGB32` — `compiler/tests/amiga_protocol_impl_test.rs`
- [ ] 2.3.2 Phase gate: `make check`, `make sdk-a500-fault-cleanup sdk-a500-gui sdk-a500-sprites sdk-a500-text sdk-a500-assets sdk-a600-addons sdk-a1200-addons sdk-a1200-workbench sdk-a1200-ks30-addons`; then the phase review

**Deliverables**:
- [ ] ST-7..ST-12 green; three goldens regenerated with ST-10 evidence

**Task verify**: `make check`
**Verify (gate)**: as 2.3.2

---

## Phase 3: Intuition

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: high — new host-window capture evidence and layout rules checked independently before their goldens exist.

### Step 3.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-13..ST-17, ST-24 · [03-06 §Gate-script changes](03-06-gates-and-docs.md#gate-script-changes), [§Menu and pointer goldens](03-06-gates-and-docs.md#menu-and-pointer-goldens) · AR-8, AR-14..AR-16, AR-32

- [ ] 3.1.1 [spec-author] Write `menu-limits`, its ST-24 entry and A500 case (ST-15) — `examples/robustness/protocol/menu-limits.clo`, `compiler/tests/amiga_protocol_spec_test.rs`, `docker/scripts/a500-fault-cleanup-smoke.sh`
- [ ] 3.1.2 [spec-author] Add the pointer and menu host-window captures to the GUI gate (ST-13, ST-14), comparing to the new golden paths, and write the one-off rule-check script under `build/tmp` — `docker/scripts/a500-gui-smoke.sh`
- [ ] 3.1.3 [spec-author] Add the integer-gadget region check (ST-16) — `docker/scripts/a600-addons-smoke.sh`
- [ ] 3.1.4 Red phase: `make sdk-a500-fault-cleanup sdk-a500-gui sdk-a600-addons`; record ST-15, ST-16 failing and the rule check failing on the ST-13/ST-14 crops (overlapping headers and items; pointer row 0 lost)

### Step 3.2: Implementation

**Reference**: [03-03](03-03-intuition.md) · AR-8, AR-14, AR-16, AR-32

- [ ] 3.2.1 Menu layout from the screen font, with the AR-32 refusals; menu docs — `compiler/runtime/shim_hosted_amiga.c`, `stdlib/std.amiga.intuition.clo`
- [ ] 3.2.2 72-byte arrow pointer image — `compiler/runtime/shim_hosted_amiga.c`
- [ ] 3.2.3 GadTools `count + 1`, no `== 0` tests, partial-build cleanup; `buildGadgets` doc — `compiler/runtime/shim_hosted_amiga_optional_ui.c`, `stdlib/std.amiga.gadtools.clo`
- [ ] 3.2.4 Green phase: ST-15, ST-16, ST-17 pass; the rule check passes on the new crops; commit them as `docs/amiga-sdk/a500-gui-{pointer,menu-file,menu-help}.png` and rerun `make sdk-a500-gui` for ST-13/ST-14 (AE 0) and ST-11; record here

### Step 3.3: Implementation tests and hardening

- [ ] 3.3.1 Write the phase's impl pins; update the menu and pointer pins for the intended change — `compiler/tests/amiga_protocol_impl_test.rs`, `compiler/tests/amiga_intuition_impl_test.rs`
- [ ] 3.3.2 Phase gate: `make check`, `make sdk-a500-gui sdk-a500-fault-cleanup sdk-a600-addons sdk-a1200-ks30-addons`; then the phase review

**Deliverables**:
- [ ] ST-13..ST-17 green; three new GUI goldens checked against the rules

**Task verify**: `make check`
**Verify (gate)**: as 3.3.2

---

## Phase 4: DOS and devices

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: high — exit-path ordering and a DMA bounce buffer on the break path.

### Step 4.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-18..ST-20, ST-24 · [03-06 §Gate-script changes](03-06-gates-and-docs.md#gate-script-changes) · AR-17, AR-18

- [ ] 4.1.1 [spec-author] Write `cd-twice`, `cd-fault`, `cd-break`, their ST-24 entries and cases; add the walker's `cd` field — `examples/robustness/protocol/`, `compiler/tests/amiga_protocol_spec_test.rs`, `docker/scripts/fault-cleanup-walker.c`, `docker/scripts/a500-fault-cleanup-smoke.sh`
- [ ] 4.1.2 [spec-author] Write `chip-io`, its ST-24 entry and case; pin `--slow-memory=512` in the A500 fault-cleanup gate — `examples/robustness/protocol/chip-io.clo`, `compiler/tests/amiga_protocol_spec_test.rs`, `docker/scripts/a500-fault-cleanup-smoke.sh`
- [ ] 4.1.3 Red phase: `make sdk-a500-fault-cleanup`; record ST-18 failing (`cd` differs) and ST-19's result

### Step 4.2: Implementation

**Reference**: [03-04](03-04-dos-and-devices.md) · AR-17, AR-18, AR-22

- [ ] 4.2.1 Starting-directory ownership and exit restore; `setCurrentDir` doc — `compiler/runtime/shim_hosted_amiga.c`, `stdlib/std.amiga.dos.clo`
- [ ] 4.2.2 `AllocMem` `FileInfoBlock`s in the three DOS helpers — `compiler/runtime/shim_hosted_amiga.c`
- [ ] 4.2.3 Chip buffers and the bounce below V36; device docs — `compiler/runtime/shim_hosted_amiga.c`, `stdlib/std.amiga.exec.clo`
- [ ] 4.2.4 Green phase: ST-18, ST-19, ST-20 pass

### Step 4.3: Implementation tests and hardening

- [ ] 4.3.1 Write the phase's impl pins — `compiler/tests/amiga_protocol_impl_test.rs`
- [ ] 4.3.2 Phase gate: `make check`, `make sdk-a500-fault-cleanup sdk-a500-exec sdk-a500-assets run-fault-amiga`; then the phase review

**Deliverables**:
- [ ] ST-18..ST-20 green

**Task verify**: `make check`
**Verify (gate)**: as 4.3.2

---

## Phase 5: Clipboard

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: medium — a local input check and one fixed clip, on two device versions.

### Step 5.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-21..ST-24 · AR-4, AR-5

- [ ] 5.1.1 [spec-author] Write `clip-reject`, its ST-24 entry, and its lines on both gates; set `clip-raw`'s expected line to `clipraw: ok w2 false` — `examples/robustness/protocol/clip-reject.clo`, `compiler/tests/amiga_protocol_spec_test.rs`, `docker/scripts/a1200-addons-smoke.sh`, `docker/scripts/a600-addons-smoke.sh`, `Makefile`
- [ ] 5.1.2 Red phase: `make sdk-a1200-addons sdk-a600-addons`; record ST-21 and ST-23 failing

### Step 5.2: Implementation

**Reference**: [03-05](03-05-clipboard.md) · AR-4, AR-5

- [ ] 5.2.1 `FORM` check before the write; empty FTXT clear; clipboard docs — `compiler/runtime/shim_hosted_amiga_optional_services.c`, `stdlib/std.amiga.clipboard.clo`
- [ ] 5.2.2 `optional-services` writes an FTXT clip; `clip-raw`'s header comment — `examples/amiga/optional-services.clo`, `examples/robustness/crash-safety/clip-raw.clo`
- [ ] 5.2.3 Green phase: ST-21, ST-22, ST-23 pass

### Step 5.3: Implementation tests and hardening

- [ ] 5.3.1 Write the phase's impl pins — `compiler/tests/amiga_protocol_impl_test.rs`
- [ ] 5.3.2 Phase gate: `make check`, `make sdk-a1200-addons sdk-a600-addons`; then the phase review

**Deliverables**:
- [ ] ST-21..ST-23 green

**Task verify**: `make check`
**Verify (gate)**: as 5.3.2

---

## Phase 6: Closeout

> **Phase baseline tree**: _(recorded by exec-plan)_
> **Reasoning**: medium — docs and evidence; no behaviour change.

### Step 6.1: Docs, evidence, and the plan gate

**Reference**: [03-06 §Docs](03-06-gates-and-docs.md#docs) · AR-24, AR-27, AR-29

- [ ] 6.1.1 Known limitations (docs and site), AGENTS.md's A600 row, and a final pass over every stdlib doc the plan touched — `docs/known-limitations.md`, `site/guide/known-limitations.md`, `AGENTS.md`
- [ ] 6.1.2 Registry rows; `make sdk-registry` regenerates the coverage page — `docs/amiga-sdk/registry.tsv`, `docs/amiga-sdk/coverage.md`
- [ ] 6.1.3 Record the release `.text` deltas of `gui`, `scroller`, `exec-demo`, `sprite-demo`, `imageviewer`, `services`, `optional-intuition`, `optional-services`, `workbench` against the plan base (AR-24); `make bench-compare` with an empty `REQUIRE`
- [ ] 6.1.4 Plan gate: `make verify` and `make corpus-amiga`
- [ ] 6.1.5 Close-out: roadmap rows (DEF-595, DEF-597..DEF-600, DEF-605..DEF-607, the plan row), the index status, and, with the owner's approval, close #67, #69, #70, #71, #72, #77, #78, #79 and tick the six minor items on #92

**Deliverables**:
- [ ] Docs, registry, known limitations current; `make verify` green

**Verify (gate)**: `make verify && make corpus-amiga`

---

## Dependencies

```
Phase 1 (fixture, probe dir, protocol test files)
    ↓
Phase 2 (palette checks before the Phase 3 A600 region check reuses the capture)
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
3. ✅ No warnings or errors on any leg (`-Werror` gcc, vbcc build)
4. ✅ No dead code: the removed constants and branches are gone, no unused helpers
5. ✅ No safe program can make the OS or DMA reach memory it does not own through the changed entries
6. ✅ Documentation updated (FR-17)
7. ✅ Each phase reviewed per AR-25
8. ✅ Post-completion project re-analysis (handled by the exec-plan skill)
