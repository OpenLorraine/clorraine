# Requirements: B1 + G0 Completion

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

Close the in-control B1 and G0 items of the delivery board (AR-1) inside the pre-IR-gate rule as
AR-24 defines it.

## Functional Requirements

### Must Have

- [ ] **R1 — imported enum members are judged** (#258): conversions, `case` labels, operators,
  and templates with an imported or qualified enum member report what the module-local twin
  reports; a qualified member folds as a constant label (AR-3, AR-25, AR-42; ST-1..ST-3).
- [ ] **R2 — the remaining checker gaps report** (#244, #246, #247, #248, #249, #250): each as its
  twin, once (AR-16, AR-17, AR-26, AR-27, AR-36; ST-4..ST-9).
- [ ] **R3 — `ffi` names a profile's headers own are rejected** (#252): object-like macros and C
  keywords, `E11101` (AR-4, AR-23, AR-28; ST-10, ST-11).
- [ ] **R4 — assert and panic dot calls** (#126) are accepted (AR-18, AR-38; ST-12).
- [ ] **R5 — no false unused-local warning** for an outer store index (#127; ST-13).
- [ ] **R6 — tooling**: runner scripts select their legs (#257; ST-14); probe 050's seed (#251;
  ST-15); the credits page (#39; ST-16); WS0-001 verified (ST-17).
- [ ] **R7 — `bufferNew`/`bufferFrom` return `null` on allocation failure** on host and the Amiga
  profiles (#105, AR-19; ST-18, ST-22).
- [ ] **R8 — runtime edges** (WS5-021; ST-20) and **non-finite floats** print `nan`, `inf`, `-inf`
  (WS6-003, AR-6, AR-33; ST-19, ST-23).
- [ ] **R9 — spec corrections** (WS6-005, the ASL row, the float spelling; AR-6, AR-21; ST-21).
- [ ] **R10 — Amiga shim fixes**: #256 (AR-12, AR-29; ST-24), the `***Break` extension (AR-15;
  ST-25), WS5-015 (AR-31; ST-26), WS5-019 (AR-8, AR-9, AR-20, AR-22, AR-32, AR-40; ST-27), #107
  (AR-7, AR-30; ST-28).

### Won't Have (Out of Scope)

AR-2: #236, #245, #253, #242, #101, WS6-004, G1–G4, B2. The #258 generic-call residue, the #244
false rejection, #252's typedef/object names, and volatile dot calls are filed (AR-39).

## Technical Requirements

- **Emission**: the compiler-generated program C is byte-identical for every program that stays
  accepted (AR-24); the #126 route reaches the existing lowering only (AR-18).
- **Compatibility**: newly rejected programs build invalid C today, except the parity rejections
  the CHANGELOG marks **Breaking:** (#258 conversions and labels that build today; AR-3).
- **Kickstart**: every Amiga fix uses calls available on the profile's minimum (V33/V34 on
  hosted-amiga-13; the 2.0+ pieces for commodities, AppWindow, ASL).

## Scope Decisions

| Decision | Chosen | AR Ref |
| -------- | ------ | ------ |
| Scope | all three groups | AR-1, AR-2 |
| #258 depth | diagnostics only | AR-3, AR-25 |
| Ctrl-C | extend `***Break` | AR-15 |
| #247 | every non-integer/enum/bool scrutinee | AR-16 |
| #252 data | exact `-dM` macros + keywords | AR-23 |
| Spec edits | appendix corrections + float spelling | AR-6, AR-21 |

## Acceptance Criteria

1. [ ] ST-1..ST-30 pass; each fails on its phase baseline first, except the controls named in 07.
2. [ ] `make gate` passes per phase; the close-out `make gate` passes (it selects `verify` once).
3. [ ] Known limitations re-evaluated (docs and site); CHANGELOG; spec rows per AR-6/AR-21.
4. [ ] Phase reviews report no open critical or major finding.
5. [ ] The fixed issues are closed after one owner confirmation (AR-13); follow-ups filed (AR-39).
