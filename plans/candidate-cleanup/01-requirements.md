# Requirements: Candidate cleanup

## Issue sources

| Ref | External | Provenance |
|---|---|---|
| gh:296 | OpenLorraine/clorraine#296 | Flaky driver unit test, filed in the G0 leftovers close-out |
| gh:261 | OpenLorraine/clorraine#261 | Volatile intrinsics as dot calls rejected (B1 Candidate) |
| gh:294 | OpenLorraine/clorraine#294 | Store/read `unsafe` prefix mismatch, found in the G0 leftovers phase 1 review |
| gh:263 | OpenLorraine/clorraine#263 | `textWidth` wraps for wide strings (B1 Candidate) |

## Requirements

| ID | Requirement | Source |
|---|---|---|
| R1 | `a_host_linker_that_accepts_gc_sections_keeps_the_gnu_line` does not fail under parallel test load: a stand-in compiler is executable before the driver probes it (gh:296) | AR-02, AR-15 |
| R2 | A plain or compound store judges each raw step as the read of the same spelling does: covered only inside the `unsafe` prefix's operand; a top-level prefix still covers the whole target (gh:294) | AR-05, AR-11 |
| R3 | `x.readVolatileN()` and `x.writeVolatileN(v)` are the free forms `readVolatileN(x)` / `writeVolatileN(x, v)` at every dot-call entry point and for generic receivers: same diagnostics (same code and message, at the free form's operand or call site, including `E10604`), same emitted C; a callable field of that name still wins; another argument count reports `E10308` (gh:261) | AR-03, AR-04, AR-12, AR-19, AR-20 |
| R4 | `textWidth` returns the exact width of any text the program can hold, with no 16-bit wrap and no 32,767-character clamp; saturates at `i32` max (gh:263) | AR-06, AR-13 |
| R5 | R4 is proven on A500/KS1.3 with a fixed-width and a proportional font | AR-07, AR-14 |
| R6 | Every program accepted today keeps byte-identical C on all four profiles, except the R2 rejections; already-rejected programs keep their diagnostics except the R2 store and update rows and unprefixed dereference stores that gain the read's step reports (`(*pw).p.f = 4`: 1 → 2 reports) | AR-04, AR-05, PF-07 |
| R7 | CHANGELOG [Unreleased] (Fixed; Breaking for R2), both known-limitations pages, `site/language/mmio.md` (dot spelling), and the roadmap follow the change | AGENTS.md, PF-10 |

## Out of scope

- #264 runtime clipping (AR-01); #297 `unsafe f();` (AR-10); #298 duplicate update reports (AR-18); #299 free-form arity (AR-19); file splits (AR-08); a driver change for #296 (AR-02).

## Acceptance criteria

- ST-01..ST-11 green; red evidence for ST-01, ST-03..ST-08 (ST-01 probabilistic, AR-15).
- Phase gates and the close-out `make gate` pass; the corpus emission diff from the plan base has no difference.
- #296, #261, #294, #263 closed with evidence; limitation rows for #261, #263, #294 removed.
