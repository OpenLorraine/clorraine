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
Makefile's recipe for that script), plus fixture rules, plus a shared-helper rule selecting
`verify` for `emulator.sh`, `init-env.sh`, `workbench-media.sh`, `build-bundle9-demos.sh`, and
`cscr2png.py`. A target *uses* a file when its own recipe, its script (or a script that script
sources), or the recipe of one of its make prerequisites compiles or runs it; a compile break in
a prerequisite fails every dependent target, because the fixtures build with `-Werror`. From the
Makefile (`sdk-advanced-build` is a prerequisite of `sdk-a600-services`, `sdk-a1200-workbench`,
and `sdk-a1200-addons`):

| File | Selects |
|---|---|
| `rtg-smoke.sh` | `sdk-a1200-rtg`, `sdk-a4000-rtg-piv` (both entry scripts `exec` it) |
| `fault-cleanup-walker.c`, `irq-chain.c` | `sdk-a500-fault-cleanup`, `sdk-a600-services`, `sdk-a1200-workbench`, `sdk-a1200-addons` |
| `irq-chain-check.sh` | `sdk-a500-fault-cleanup`, `sdk-a1200-addons` (sourced by their scripts) |
| `workbench-start.c`, `workbench-post.c`, `wb-resize-driver.c` | `sdk-a600-services`, `sdk-a1200-workbench`, `sdk-a1200-addons` |
| `colorwheel-probe.c` | `sdk-a1200-ks30-addons` |

The Amiga-platform rule drops its `docker/scripts/sdk-*` pattern (it matches no file) and its
`docker/scripts/workbench-*` pattern (the fixtures and `workbench-media.sh` are covered above);
`*fs-uae*` (`corpus-fs-uae.sh`) stays, and `cscr2png.py` moves to the shared-helper rule. `Makefile` keeps its `check` default.
Each new leg is a make target (the selector runs `make <leg>`, `gate.py:302`); it is added to
`LEG_ORDER` (`gate.py:37`) before `verify`, and to `SUBSUMED_BY["verify"]`, so a change that
also selects `verify` does not run the gate twice. The module docstring's `verify` paragraph
names the per-gate legs.

**Completeness check:** a unit test in `tools/gate/tests/` lists `docker/scripts/` and asserts
that every file selects at least one leg through a rule other than the `check` fallback, or is
on the test's explicit list of host-tool scripts that need no Amiga leg (`asan-suite.sh`,
`ubsan-suite.sh`, `drop-helpers.sh`, `bench-base.sh`, `bench-shape.sh`, `smoke-test.sh`,
`run.sh`), so a new script fails `make gate-test` until someone places it (ST-23).

Examples are out of #241's scope: `examples/amiga/*` keeps selecting `verify`
(`gate.py:133`), so a change to `examples/amiga/gui.clo` runs the full `verify`.

## §vbcc — explicit configuration (#103, AR-10)

Every vbcc invocation passes `+/opt/amiga/bin/vc.config` when that file exists, as
`compiler/tests/evaluation_order_and_temporaries_spec_test.rs:429` already does, and `+aos68k`
otherwise. The six invokers and their retries:

| Invoker | Today | Change |
|---|---|---|
| `compiler/tests/c_name_integrity_spec_test.rs` (`vbcc_leg`, :399–421) | `+aos68k`; one retry | explicit config; retry removed |
| `compiler/tests/evaluation_order_and_temporaries_spec_test.rs` (:429–467) | explicit config; one retry (:465) | retry removed |
| `docker/scripts/corpus-amiga.sh` (:33, :71–81) | `+aos68k`; `retry_vbcc` | explicit config; retry removed |
| `docker/scripts/bench-shape.sh` (:29, :45–55) | `+aos68k`; one retry | explicit config; retry removed |
| `docker/scripts/smoke-test.sh` (:74–86) | probes `+aos68k`, then `+a68k` | tries the explicit config first, then the probe loop |
| `tools/assessment/emit-all.sh` (:33, :45) | `+aos68k`; one retry in `compile` | explicit config; retry removed |

The two spec-test edits change how the harness invokes `vc`, not what either test asserts; AR-10
authorizes them. `tools/assessment/template/03-01-method-and-evidence.md:26`, which documents the
retry, states the explicit configuration instead; the historical copies under
`plans/independent-assessment/probes/` stay as recorded.

Not invokers, and unchanged: `compiler/tests/c_name_integrity_impl_test.rs` runs GCC's
preprocessor the way vbcc reads the unit (`vc +aos68k` is only named in a comment, :227), and
`compiler/tests/clorraine_driver_spec_test.rs:504` pins the user-facing compile-matrix row of the
frozen `spec/17-codegen.md:394` (`vc +aos68k …`), which needs a spec ruling to change. Because
that documented line still finds its configuration through `vc`'s own lookup, a
known-limitations row says that a bare `vc +aos68k` in the SDK image can report
`No config file!` at random and that `+/opt/amiga/bin/vc.config` avoids it.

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
