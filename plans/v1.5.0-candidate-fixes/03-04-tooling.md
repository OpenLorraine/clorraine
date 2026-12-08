# Tooling: v1.5.0 Candidate Fixes

> **Document**: 03-04-tooling.md
> **Parent**: [Index](00-index.md)

## §Gate — gate scripts and fixtures select their gates (#241, AR-9)

**Current:** `tools/gate/gate.py` RULES (:126). The Amiga-platform rule matches
`docker/scripts/sdk-*`, `*fs-uae*`, `workbench-*`, and `cscr2png.py`; the gate scripts are
named `a500-*-smoke.sh`, `a600-*-smoke.sh`, `a1200-*-smoke.sh`, `a4000-*-smoke.sh`, and
`rtg-smoke.sh`, and the fixtures `fault-cleanup-walker.c`, `irq-chain.c`, `irq-chain-check.sh`,
`wb-resize-driver.c`, and `colorwheel-probe.c` match nothing, so they select `check` only.

**Change:** one rule per gate script, selecting the make target that runs it (read from the
Makefile's recipe for that script), plus fixture rules selecting every gate whose recipe or
script uses the fixture, plus a shared-helper rule selecting `verify` for `emulator.sh`,
`workbench-media.sh`, `build-bundle9-demos.sh`, `cscr2png.py`, and `init-env.sh`. A script that
runs under two targets selects both (`rtg-smoke.sh` → `sdk-a1200-rtg`, `sdk-a4000-rtg-piv`).
`Makefile` keeps its `check` default. Each new leg is a make target (the selector runs
`make <leg>`, `gate.py:302`); it is added to `LEG_ORDER` (`gate.py:37`) before `verify`, and to
`SUBSUMED_BY["verify"]`, so a change that also selects `verify` does not run the gate twice.

**Completeness check:** a unit test in `tools/gate/tests/` lists `docker/scripts/` and asserts
that every gate script, fixture, and shared helper selects at least one Amiga leg, so a new
script that no rule covers fails `make gate-test` (ST-23).

## §vbcc — explicit configuration (#103, AR-10)

Every vbcc invocation passes `+/opt/amiga/bin/vc.config` when that file exists, as
`compiler/tests/evaluation_order_and_temporaries_spec_test.rs:429` already does, and `+aos68k`
otherwise:

- `compiler/tests/c_name_integrity_spec_test.rs`, `compiler/tests/c_name_integrity_impl_test.rs`,
  `compiler/tests/clorraine_driver_spec_test.rs` (the existing one stays as it is);
- `docker/scripts/corpus-amiga.sh`, `docker/scripts/smoke-test.sh`,
  `docker/scripts/bench-shape.sh`, `tools/assessment/emit-all.sh`.

The `No config file!` retry blocks in `corpus-amiga.sh` (:72–81) and `bench-shape.sh` (:46–55)
are removed; any other one-retry workaround the callers keep for this failure is removed too.

## §Example — direct literals in `gui.clo` (#194, AR-11)

In `examples/amiga/gui.clo` only, the literal `toCString(stringOf("…"))` call arguments become
the literal itself, at the lines the issue lists. The intentional `String` uses stay
(`screenTitle`, `longTitle`, `path`) and so does the `stringOf` import. The A500 GUI gate's
native capture, crops, and report line must not change.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| A new `docker/scripts/` file no rule covers | `make gate-test` fails | AR-9 |
| `/opt/amiga/bin/vc.config` absent (outside the SDK image) | `+aos68k`, as today | AR-10 |

## Testing Requirements
- ST-21..ST-26 (07).
