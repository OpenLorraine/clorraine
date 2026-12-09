# Current State: B1 + G0 Completion

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

Reproduced on `develop` 9f871fb1 (2026-12-09) by the coverage hunt (register Coverage Map).

| Item | Today | Site |
|---|---|---|
| #258 | `let f: f64 = Color.blue;`, `case Color.green:` on `i32`, `Color.blue + 1`, `if (Color.blue)`, `-Color.blue`, `Color.red < Color.blue` accepted; `$"{Color.blue}"` and `text(Color.blue)` emit `cl_text_unknown`; `let q = Color.green;` stays unknown, so `let f: f64 = q` and `$"{q}"` (invalid C) are unjudged; `f(Color.red)` emits `cl_f__unknown`; `case lib.Color.blue:` false `E10224` (a label lowers as a value, and `lib.Color.blue` renders literally, #150) | `sema/expr.rs:1007-1022`, `:1087` (`Ty::unknown()`), `:747-760` (opaque-member return), `:2344-2347` (`require_bool`); `own/statements.rs:1781-1785` |
| #244 | `Color.green.name()` (imported) emits `'Color' undeclared` | `sema/expr.rs:1214` |
| #246 | `c.v == - -0xFFFFFFFF` at a float member prints `true` | `sema/ops.rs:536` (`record_literal_beside_member`) |
| #247 | `switch` on `f64`, `str`, struct, array, `raw` accepted; C: `switch quantity not an integer` | `sema/stmt.rs:340-341` |
| #248 | `let b = std.mem.Box;` emits `'std' undeclared` | `sema/expr.rs:961-1088` |
| #249 | two identical `E10212` | `sema/expr.rs:1191` + `sema/call.rs` |
| #250 | `let z = null; z += null;` accepted, invalid C; `z += 1` reports at the value | `sema/ops.rs:1258` |
| #252 | `EOF`, `INT_MAX`, `NULL`, `int`, `_Bool`, `inline`, `restrict`, `_Alignof`, `_Generic`, `_Noreturn` accepted, invalid C | `codegen.rs:621`, `:1618-1627`; `c_macros.txt` |
| #126 | `ok.assert(…)` `E10212`; a statement-position call of a field named `assert` traps, `s.panic(2)` invalid C | `sema/call.rs:1797-1806` (dot table: `len` only); free-form lowering `own/statements.rs:310-366`, dot route site `:259-269`; `codegen/function.rs:1340-1354` (`emit_call` matches the names before the receiver) |
| #127 | `W10000` for `d`, `e`; an uninitialized or moved local in an outer index accepted | `own/expr.rs:5131-5166` (`indexed_target`: `eval` on the innermost index only) |
| #105 | host and hosted-amiga `cl_buffer_new` trap (`cl_alloc`) | `shim_host.c:131-138`; `shim_hosted_amiga.c:1425-1433`; `std.mem.clo:47-53`, `:109-113` |
| #257 | five runner scripts select a leg that does not run them | `tools/gate/gate.py`, `tests/test_gate.py` `HOST_TOOLS` |
| #251 | probe 050 seed `strlen` | `plans/independent-assessment/probes/WS1/050-ffi-all-modules.expected` |
| #39 | no credits page | `site/project/`, `site/.vitepress/config.ts:232`, `:276` |
| WS0-001 | fixed (d84c2883) | `tools/perf/flag_audit.py:31-35`, `:450-455` |
| WS5-021 | `cl_memcpy`, `cl_buffer_write`, `cl_buffer_append` unguarded for `n == 0`; `Write` casts a negative length; no freestanding `memmove`; generic `_start` | `shim_host.c:106-109`, `:212`, `:229`, `:667-670`; `shim_hosted_amiga.c:1507`, `:1524`, `:1966-1969`; `shim_freestanding.c:182-192`, `:325-333` |
| WS6-003 | host `-nan`; Amiga `NaN`/`Inf` | `shim_host.c:539-543`; `shim_hosted_amiga.c:1842-1846` |
| WS6-005 | appendix minimums say 2.0 where the code opens V37; `Box` rows say `value: take T` and `box: borrow Box<T>`; ASL save mode passes the V38 `ASLFR_DoSaveMode` (the V36 `ASLFR_Flags1 = FRF_DOSAVEMODE` works on 2.04) | `spec/appendix-amiga.md:27`, `:235-250`; `spec/appendix-stdlib.md:89-92`, `:919`, `:923`; `optional_ui.c:431` |
| #256 | a failed seek leaves `__SERR`; reads return -1 | `shim_hosted_amiga.c:668-724` |
| WS5-020 | the shipped `***Break` covers most waits; audio, the services devices, `delayTicks`, requesters do not break; requesters, the alert, and `Delay` block inside the OS | `shim_hosted_amiga.c:489-568`, `:195-199`, `:3504`, `:3545`; `optional_ui.c:466` |
| WS5-015 | broker never activated | `shim_hosted_amiga_optional_services.c:100-133` |
| WS5-019 | a (`EndUpdate(l, TRUE)` after a failed begin), b–g, i, j, m, o open; n resolved (no `DTM_DRAW`); p not a defect | coverage hunt C2 CV-008; preflight PF-006, PF-011, PF-019 |
| #107 | `SendIO` zeroes `io_Flags`, dropping `ADIOF_PERVOL` | `shim_hosted_amiga.c:7040-7050` |

## Risks

| Risk | Mitigation |
|---|---|
| A judged binding site needs the recorded type | the binding stays residue (AR-25 reopen trigger) |
| The #127 read walk changes drops beyond AR-44's exception | ST-29 over phase 2; stop for a ruling |
| A judged expression site in #258 needs the recorded type | AR-25 reopen trigger; the emission audit compares base/head C |
| The `c_macros.txt` growth causes a false `E11101` | the alias filter and the exact-match check (AR-23) |
| #126 changes lowering beyond the route | the dot/free-form C identity test; emission-integrity audit (AR-18, AR-45) |
| Amiga fixes no gate observes | source pins + "not proven on a target" notes (AR-41) |
| Golden recapture hides a regression | the recaptured images are reviewed by the amiga-platform reviewer (AR-20) |
