# Testing Strategy: Amiga shim protocol fixes

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

| Code type | Target |
| --------- | ------ |
| The fourteen fixed paths | every changed branch exercised by an ST case or an impl pin |
| Existing behaviour of the same entries | unchanged: every existing gate line and golden stays green, except the lines and goldens this plan changes on purpose (ST-4, ST-8, ST-9, ST-23) |

- Rust test names state behaviour (`the_interrupt_servers_return_through_the_z_setting_stub`).
- Hardware behaviour runs on FS-UAE. `vamos` has no graphics, layers, clipboard, NV, or
  interrupts, so the Rust spec suite only proves that every probe builds cleanly (ST-24).

## Test Slices & Groups

| Slice | Tier | Test Files | Sources | Depends On | Gate |
| ----- | ---- | ---------- | ------- | ---------- | ---- |
| protocol (build, pins) | task | `compiler/tests/amiga_protocol_{spec,impl}_test.rs` and the existing impl pins named below | `compiler/runtime/shim_hosted_amiga*.c`, `examples/robustness/protocol/` | — | task |
| A500 probes | release | `docker/scripts/a500-fault-cleanup-smoke.sh`, `fault-cleanup-walker.c`, `irq-chain.c` | same | task | `make sdk-a500-fault-cleanup` |
| A500 GUI crops | release | `docker/scripts/a500-gui-smoke.sh` | same + `examples/amiga/gui.clo` | task | `make sdk-a500-gui` |
| A600 probes | release | `a600-addons-smoke.sh`, `a600-ks31-addons-smoke.sh`, `a600-services-smoke.sh` | same | task | the three `make sdk-a600-*` targets |
| A1200 probes | release | `a1200-addons-smoke.sh`, `a1200-workbench-smoke.sh`, `a1200-ks30-addons-smoke.sh` | same | task | the three `make sdk-a1200-*` targets |

**Task verify**: `make check` (AGENTS.md). **Task verify evidence**: 180 test groups observed in
the `make check` part of the 2026-11-30 final gate of the previous plan, on `c9136c3a`.
**Gate**: `make verify` (AR-25).

## 🚨 Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

> Derived from [01](01-requirements.md), the 03 documents, and the register. **Immutable oracle:**
> if the implementation disagrees, the implementation is wrong. Test code and gate scripts quote
> the behaviour in plain language, never an ST/AR identifier or a `plans/` path. A gate-script
> assertion is the spec test for target behaviour; the gate script is its file.

### Exec and services

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-1 | `sdk-a500-fault-cleanup` (A500/KS1.3): `irq-chain` started with `Run`, then `irq-probe` (`hosted-amiga-13`) | probe prints `irq: ok ticks <T> ports <N>` with T ≥ 90; fixture prints `irqchain: ok seen <S> missed <M> pcalls <P>` with S ≥ 90, M ≤ 1, P ≥ N; walker before = after | FR-1, AR-10..AR-12, AR-31 |
| ST-2 | `sdk-a1200-addons` (A1200/KS3.1): the same pair, `hosted-amiga` | same assertions as ST-1 | FR-1, AR-12, AR-31 |
| ST-3 | `card-twice` on `sdk-a1200-addons` | `card: ok a true b true` | FR-2, AR-9 |
| ST-4 | `services` on `sdk-a600-services` and `sdk-a1200-workbench` | `svc: ok icon 3 exp 2 man 2011 prod 82 card 1 status <S> key 1`, where `<S>` is the value observed after the fix on each machine, recorded only after checking that its card-detect bit (`0x40`) is clear (no card is inserted in FS-UAE) | FR-2, AR-9 |
| ST-5 | `nv-pad` on `sdk-a600-ks31-addons` (A600/KS3.1) | `nvpad: ok size 30 pad 0` | FR-3, AR-20 |
| ST-6 | existing `optional-nonvolatile` on the same gate | `nv: ok n 23 size 30` (unchanged) | FR-3 |

### Graphics

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-7 | `blit-race` on `sdk-a500-fault-cleanup` | `blitrace: ok same true` | FR-5, AR-13 |
| ST-8 | `sdk-a1200-workbench`: `cscr2png.py --palette 4 workbench.cscr` | `aaaaaa`, `000000`, `ffffff`, `6688bb`; then the regenerated `a1200-workbench.png` and `-icon.png` compare AE 0 | FR-6, AR-6, AR-7 |
| ST-9 | `sdk-a1200-ks30-addons` and `sdk-a600-addons`: `--palette 4` of `a1200-ks30-boopsi.cscr` and `a600-intuition.cscr` | the same four entries; the regenerated `a1200-ks30-boopsi.png` compares AE 0 | FR-6, AR-7 |
| ST-10 | one-off: each regenerated golden vs its previous golden | same width, height, and index image; only the colours differ, one-to-one | AR-7 |
| ST-11 | `sdk-a500-gui` native capture | `a500-gui.png` byte-identical to today's | FR-6, AR-7 |
| ST-12 | `sprite-close` on `sdk-a500-fault-cleanup`, `chip` case | `spriteclose: ok`; walker before = after including `sprites`, `chip`, `mem` | FR-7, AR-30 |

### Intuition

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-13 | `sdk-a500-gui`: right button held over `File`, then over `Help` (topaz 8, lowres screen) | the File header box spans x 0..47 and the Help header starts at x 48; File's items `Hello` and `Quit` are stacked 10 px apart with one shared width of 72 (`max(40, 32) + 16 + 16`); crops equal `a500-gui-menu-file.png` and `a500-gui-menu-help.png` (AE 0) after the rule check | FR-8, AR-14, AR-15 |
| ST-14 | `sdk-a500-gui`: pointer crop at the fixed mouse spot | the 16 rows equal the arrow template in pens 17 (white) and 18 (black); nothing visible below row 15; crop equals `a500-gui-pointer.png` (AE 0) | FR-9, AR-15, AR-16 |
| ST-15 | `menu-limits` on `sdk-a500-fault-cleanup` (320-wide screen, titles `M00`… are 24 px + 16) | `menulimits: ok menus 8 long false` (the ninth `addMenu` returns -1; the 60-character item is refused) | FR-8, AR-14, AR-32 |
| ST-16 | `sdk-a600-addons`: `a600-intuition.cscr` at scale 2, crop `160x40+16+176` (the integer gadget at 8,88, 80×20) | at least two colours (the gadget's frame is drawn) | FR-10, AR-8 |
| ST-17 | existing lines `gt: ok gad 4` (A600) and `boopsi: ok val 42` (A1200/KS3.0) | unchanged | FR-10 |

### DOS and devices

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-18 | `cd-twice` (`ok`), `cd-fault` (`fail`), `cd-break` (`break`) on `sdk-a500-fault-cleanup` | each probe's output as its case declares; walker before = after, including the `cd` field | FR-11, AR-17 |
| ST-19 | `chip-io` on `sdk-a500-fault-cleanup` with 512 KB slow memory | `chipio: ok dos 1 buf 1` | FR-13, AR-18 |
| ST-20 | existing `sdk-a500-exec` and `sdk-a500-assets` | lines and goldens unchanged | FR-11..FR-13 |

### Clipboard

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-21 | `clip-reject` on `sdk-a1200-addons` (KS3.1) and `sdk-a600-addons` (KS2.05) | `clipreject: ok w1 false w2 true r1 24 r2 12` | FR-14, FR-15, AR-4, AR-5 |
| ST-22 | `clip-iff` on both machines; `svc-clip` on A600 | `clip: ok r1 8 r2 24 r3 24 c 109` and `clip: ok n 4` (unchanged) | FR-14 |
| ST-23 | `clip-raw` on `sdk-a1200-addons` | `clipraw: ok w2 false` | FR-14, AR-4 |

### Build

| # | Input / Scenario | Expected Output / Behavior | Source |
|---|---|---|---|
| ST-24 | every probe in `examples/robustness/protocol/`, built with `clc` on its profile and `m68k-amigaos-gcc` (`nix13` for `hosted-amiga-13`, `nix20` for `hosted-amiga`) at debug `-Werror` and release | zero diagnostics; both builds succeed | AR-28 |

**Red-phase expectations:**
- Fail before the fix: ST-1 (`missed` ≈ `seen`), ST-2 (same; PORTS too where N > 0), ST-3
  (`b false`), ST-5 (`pad 7`), ST-8, ST-9 (palette `aaaa00 …`), ST-13 (headers and items overlap),
  ST-14 (row 0 lost, rows below 15), ST-15 (`menus 12 long true`), ST-16 (one colour), ST-18 (`cd`
  differs after the probe), ST-21 (`w1 true`, `r2` not 12), ST-23 (`w2 true`), ST-24 (the probes
  do not exist yet).
- May pass before the fix, justified: ST-7 (the race depends on blitter timing; probable, not
  certain); ST-19 (the heap buffer may land in chip memory); ST-4, ST-6, ST-10, ST-11, ST-12,
  ST-17, ST-20, ST-22 are regression guards (ST-12: the DMA read of freed memory is not visible to
  the walker). A guard that passes in the red run is recorded with this reason.
- PORTS (AR-31): if N is 0 on both machines in the red run, PORTS rests on ST-1/ST-2's shared stub
  and the impl pin; the execution plan records it.

## Test Categories

### Specification Tests

| Test File | ST Cases Covered | Component |
| --------- | ---------------- | --------- |
| `compiler/tests/amiga_protocol_spec_test.rs` | ST-24 | probes |
| `docker/scripts/a500-fault-cleanup-smoke.sh` (+ walker, `irq-chain.c`) | ST-1, ST-7, ST-12, ST-15, ST-18, ST-19 | A500 |
| `docker/scripts/a500-gui-smoke.sh` | ST-11, ST-13, ST-14 | A500 GUI |
| `docker/scripts/a600-addons-smoke.sh`, `a600-ks31-addons-smoke.sh`, `a600-services-smoke.sh` | ST-4, ST-5, ST-6, ST-9, ST-16, ST-17, ST-21, ST-22 | A600 |
| `docker/scripts/a1200-addons-smoke.sh`, `a1200-workbench-smoke.sh`, `a1200-ks30-addons-smoke.sh` | ST-2, ST-3, ST-4, ST-8, ST-9, ST-17, ST-21, ST-22, ST-23 | A1200 |

### Implementation Tests

| Test File | Description | Priority |
| --------- | ----------- | -------- |
| `compiler/tests/amiga_protocol_impl_test.rs` | pins: the stub words `0x4E91, 0x7000, 0x4E75` and the `is_Code`/`is_Data` assignments; no `RemResource`; NV pad copy; `MEMF_PUBLIC` sites; `WaitBlit` in the three layer helpers and the capture; `GetRGB32` only under `lib_Version >= 39` and no byte-triple read (AR-23); the sprite blank helper in close and detach; no `CL_MENU_WIDTH`, `TextLength` in the menu path, the AR-32 refusals; pointer 72 bytes and the copy to word 2; GadTools `count + 1`, no `== 0`, the partial-build cleanup; the start-directory restore record; no stack `FileInfoBlock`; the bounce below V36; the `FORM` check and the empty FTXT clear | High |
| `compiler/tests/amiga_workbench_impl_test.rs:519-532` | the `RemResource` pin becomes an absence pin | High |
| `compiler/tests/amiga_intuition_impl_test.rs:455-503`, `:583-615` | menu and pointer pins updated for the intended change | High |
| `docker/scripts/cscr2png.py` unit check | `--palette` prints the header's entries (added to the existing setup test pattern if one covers the script; otherwise exercised by the gates) | Med |

### End-to-End Tests

The FS-UAE gates above are the end-to-end tests; `make verify` runs them all.

## Test Data

### Fixtures Needed
`docker/scripts/irq-chain.c` (test-only, never shipped); the new probes; the new GUI crop goldens
and the regenerated A1200 goldens (03-06).

### Mock Requirements
None; target behaviour runs on FS-UAE with the licensed media under `~/amiga`.

## Verification Checklist
- [ ] All ST cases defined with concrete input/output pairs
- [ ] Every ST case traces to a requirement or AR entry
- [ ] Spec tests written before implementation; red phase run and recorded per phase
- [ ] All spec tests pass after implementation
- [ ] Impl pins written; existing pins updated only for the intended change
- [ ] `make verify` passes
