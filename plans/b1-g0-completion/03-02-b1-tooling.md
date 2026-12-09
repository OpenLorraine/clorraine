# B1 Fixes and Tooling

> **Document**: 03-02-b1-tooling.md
> **Parent**: [Index](00-index.md)

## #126 — `assert` and `panic` dot calls (AR-18, AR-38)

`x.assert(m)` resolves to `assert(x, m)` and `m.panic()` to `panic(m)` when no method, field, or
UFCS function of that name applies (a struct field named `assert` of function type keeps its call).
Sema types the dot call as the intrinsic; the ownership stage routes it to the existing intrinsic
lowering (`own/statements.rs:310-366`, `own/lower.rs:1400`), so the emitted C is the free-call
form's. Volatile dot calls are filed (AR-39).

## #127 — unused local in an outer store index

The outer index of a nested element-store target marks the bindings it reads as used, as the
single-level store does (`own/`; only `binding.used` changes, no lowering).

## #257 — runner scripts (AR-1)

`tools/gate/gate.py`: `asan-suite.sh` → `asan`; `ubsan-suite.sh` → `ubsan`; `drop-helpers.sh` and
`bench-shape.sh` → `verify` (only `verify` runs them); `run-fault-amiga.sh` → `run-fault-amiga`
(plus its existing `corpus-amiga`, `differential`). `HOST_TOOLS` keeps `bench-base.sh` and
`smoke-test.sh`.

## #251 — assessment probe 050

The contrast seed binds `strchr` (`func strchr(s: cstring, c: i32): u16;`), which no profile's
list holds after #252 (checked when phase 1 is done).

## #39 — credits page (AR-35)

`site/project/credits.md`, grouped by role, from the issue's table and `THIRD_PARTY_NOTICES.md`
(how Clorraine uses each: shipped, downloaded by the installer, used in development and tests, used
for the site or videos); licence names as the notices state them, no further licensing claim; a
sidebar entry after "Licensing and provenance", a footer link, and a "See also" line in
`site/project/licensing.md`. Closed after `make site-check` on `develop`.

## WS0-001 (AR-10, AR-34)

Already fixed (d84c2883): run `make bench-flags` once and record the result; close under #88.
