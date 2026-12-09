# Requirements: v1.5.0 Candidate Fixes

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

Close the fifteen in-control candidate issues (AR-1) inside the pre-IR-gate rule, and keep the
five out-of-control or later-batch issues documented (AR-2).

## Functional Requirements

### Must Have

- [ ] **R1 — `case` labels follow the initializer rule** (#233, #234): every label is judged as an
  initializer of the scrutinee's type, and duplicate detection compares the converted values
  (AR-7; 03-01 §Labels; ST-1..ST-4).
- [ ] **R2 — generic bodies report what their concrete twins report** (#224, #229, #231, #237):
  each instance is judged as its concrete twin for the forms in the issues (AR-12; 03-01
  §Instances; ST-5..ST-9).
- [ ] **R3 — imported names behave like module-local ones** (#230, #232): an imported or
  module-qualified enum's `len()` or missing member, and an imported built-in `Box` used as a
  value, report what the module-local spelling reports (AR-12; 03-01 §Names; ST-10..ST-12).
- [ ] **R4 — valid unsafe pointer arithmetic is accepted** (#235, #236): `p += n` inside
  `unsafe`, and generic `x + n` at a `raw` instance inside `unsafe` (AR-13; 03-01 §Unsafe;
  ST-13, ST-14). **Runtime ruling AR-21:** the generic half (#236) is deferred to G4 (it needs an
  emission change); ST-14 stays in the suite, ignored.
- [ ] **R5 — `ffi` bindings to header macros are rejected** (#240): `E11101` at the `ffi`
  declaration whose name a compile leg of the compiling profile defines as a function-like macro
  (AR-3, AR-6; 03-02; ST-15..ST-17).
- [ ] **R6 — `readFile` reports read errors** (#66): `-1` on a read error, `0` at end of file
  (AR-8; 03-03; ST-18..ST-20).
- [ ] **R7 — gate scripts and fixtures select their gates** (#241) (AR-9; 03-04 §Gate;
  ST-21..ST-23).
- [ ] **R8 — vbcc reads its configuration every time** (#103) (AR-10; 03-04 §vbcc; ST-24, ST-25).
- [ ] **R9 — `gui.clo` passes string literals directly** (#194) (AR-11; 03-04 §Example; ST-26).

### Won't Have (Out of Scope)

- #242, #97, #101, #238, #239 (AR-2; documented in the known limitations where user-visible).
- Emitting converted `case` labels or header-safe `ffi` prototypes (emission changes; AR-3, AR-7).
- A `Status`-returning read API (AR-8).
- The other examples that also spell `toCString(stringOf("…"))` (AR-11).

## Technical Requirements

### Performance
- No change to emitted C for any program the compiler accepts today and still accepts (R1–R5);
  the m68k and host benchmark outputs are unchanged.

### Compatibility
- Programs rejected by R2, R3, and R5 build invalid C or compute a wrong value today. R1 also
  rejects a typed constant label of another type whose value happens to fit (`case K:` with
  `K: u8 = 100` on an `i8` scrutinee builds today), exactly as `let m: i8 = K;` is rejected
  (AR-7); in-tree code has no such label (the only non-literal labels, in
  `spec/tests/corpus/string-parser`, are `TokenKind` members on a `TokenKind` scrutinee).
- No program that stays accepted is emitted differently.
- `readFile` callers that stop on `<= 0` keep working (R6).

### Security
- No new input path. The gate rules (R7) and vbcc invocations (R8) take repository paths only.

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
| -------- | ------------------ | ------ | --------- | ------ |
| Scope | candidates by control and pre-gate rule | 15 fixed, 5 deferred | owner's instruction | AR-1, AR-2 |
| #240 | reject / build | reject | build changes emitted C | AR-3 |
| #234 | reject / defer | reject by the initializer rule | one rule with #233 | AR-4, AR-7 |
| #66 | `-1` / `Status` API | `-1` | callers keep working; `recvSocket` precedent | AR-5, AR-8 |
| Macro data | committed list / every NDK call | committed list | build-machine independent | AR-6 |
| Gate legs | own gate / always `verify` | own gate | smallest covering gate | AR-9 |
| vbcc | explicit config, drop retries / keep retries | drop retries | retries hide nothing once fixed | AR-10 |
| #194 | gui.clo only | gui.clo only | issue scope | AR-11 |

> **Traceability:** every scope decision cites its AR row in `00-ambiguity-register.md`.

## Acceptance Criteria

1. [ ] ST-1..ST-26 pass; each fails on the base tree before its fix, except the controls named in
   07 §Coverage Goals.
2. [ ] `make gate` passes per phase; the close-out runs `make gate`, `make asan`, and one
   `make verify` (AR-15); the close-out `make gate` selects `asan` and `verify` itself, so each
   runs once (99 task 6.1).
3. [ ] The fixed issues' known-limitations rows are removed (docs and site); CHANGELOG, the std.io
   doc comment, the appendix-stdlib `readFile` row, the release index, and the roadmap are
   updated (AR-18).
4. [ ] Reviews per AR-14 report no open critical or major finding.
5. [ ] The fifteen issues are closed after the owner's confirmation (AR-17).
