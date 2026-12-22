# Requirements: Typed C emission and `clc-ir` (G4)

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)
> **Source**: [RD-04](../../requirements/RD-04-typed-c-printer.md) — the OWNING requirements doc

## Scope of this plan (delta view)

### In this plan
- Every RD-04 Must, its Should (one step per backend module), and acceptance criteria 1–8.
- The switch changes in [03-04](03-04-crate-split-and-switch.md) §4.

### Out of this plan
- RD-04's exclusions: a second backend, the IR interpreter (#302), #50 itself.
- Front-end typing, ABI and language-rule changes (AR-24).

## Plan-local decisions

| Decision | Chosen | AR Ref |
|---|---|---|
| Which batch issues are fixed | Cause removed, or a backend-only listed fix | AR-24 |
| Re-batched silent wrong results | Correctness batch before B2 | AR-04, AR-40 |
| #344 | In scope through RD-04 AC4 | AR-18 |

## Issue dispositions

Snapshot: the 30 open rows with Batch G4 on the delivery board on 2026-12-22 (the roadmap's cut table said 27), each re-run at `5c795872` where it has a reproduction.

### Fixed or closed by this plan

| Issue | State at HEAD | Closed by |
|---|---|---|
| #45 | theme | Phase 9, after ASM-WS3-008 is recorded on #50 |
| #106, #113 | already build and run correctly (G3) | ST-26, ST-27 as controls |
| #190 | the original case builds in 0.3 s | ST-28; the deep `{0}` local is filed separately for B2 |
| #125, #198 | reproduce | declaration order, ST-09–ST-12 |
| #178 | reproduces | declaration collection, ST-14, ST-38; the instances that grow without end get their own issue in 8.2.2 |
| #179, #181 | reproduce | zero and literal spelling, ST-20, ST-21; the literals over the S3 limit get their own issue in 8.2.3 |
| #238 | reproduces | resolutions, ST-15 |
| #332 | reproduces on hosted-amiga | typed null, ST-22 |

Outside the batch and also closed: #344 (AR-18), and #346 and #349, found while planning, whose causes are the escaper and the entry lookup this plan rewrites. S1 also fixes the ordering half of #353. #354 and #356, found while executing phases 1 and 3, are fixed ahead of the conversion (AR-44, AR-47).

Outside the batch and not fixed here: #347 and #350 (literal handling in the front end), #351 (AR-18), #352 (an alias the type checker leaves unknown) and the cycle half of #353. They stay open on the tracker.

### Re-batched

| Issue | Reason | Destination |
|---|---|---|
| #199, #203, #217, #223, #236, #245, #269, #293 | need the operation or member typed per instance in the front end | Correctness batch |
| #253, #295 | the front end infers the wrong type for a local (an `ffi` function value; an imported enum member) | Correctness batch |
| #123 | copying a lent fixed array changes the ABI and its cost | Correctness batch |
| #148 | two enums of one name share one type in `TyKind`, `TypeTable` and the constant folder. Correcting only the printed member would leave constants and array extents of the same module on the other enum's value | Correctness batch |
| #218 | the receiver and the type arguments are lost in lowering (`own/call.rs`); no name table can restore them | Correctness batch |
| #348 | not in the batch, and no RD-04 requirement asks for it. A user function without parameters silently replaces the failure action | Correctness batch |
| #111 | the check formula is planned in the front end; same function as #342 | Correctness batch, with #342 |
| #112 | whether `raw u8(v)` on a view is legal is unsettled in spec 02/04 | Correctness batch, after a ruling |
| #114 | the checker leaves `*b` on a `Box` untyped, so any emission fix gives wrong results for elements other than `i32` (AR-46) | Correctness batch |
| #221 | the meaning of mixed-sign equality and missing diagnostics for pointer pairs | Correctness batch, after a ruling |
| #243 | needs the C types of header functions as new data | Correctness batch |
| #151 | only `-Wunused-function` on `static inline` helpers (69 of 69 under clang 14); a shim or driver-flag decision | Later (toolchain) |

## Acceptance Criteria

RD-04 owns its criteria. Plan-local:

1. [ ] Every row above is closed with a test or re-batched on its issue with the reason, and #50 carries ASM-WS3-008.
2. [ ] The boundary test rejects a backend use of `clc_ir::build` and of the plan's listing and mutating methods (AR-12).
3. [ ] No bridge remains (AR-14), and backend diagnostics are unchanged (AR-19).
4. [ ] Compiler time and memory are recorded at four points (AR-26); each switch change with an affected program that built before has a size record (AR-27).
5. [ ] Each phase's entry in `05-findings.md` names the documents checked and changed (AR-32).
