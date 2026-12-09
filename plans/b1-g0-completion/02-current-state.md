# Current State: B1 + G0 Completion

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

Reproduced on `develop` 9f871fb1 (2026-12-09) by the coverage hunt (register Coverage Map).

| Item | Today | Site |
|---|---|---|
| #258 | `let f: f64 = Color.blue;`, `case Color.green:` on `i32`, `Color.blue + 1` accepted; `$"{Color.blue}"` emits `cl_text_unknown`; `f(Color.red)` emits `cl_f__unknown`; `case lib.Color.blue:` false `E10224` | `sema/expr.rs:1007-1022`, `:1087` (`Ty::unknown()`); `consts/` |
| #244 | `Color.green.name()` (imported) emits `'Color' undeclared` | `sema/expr.rs:1214` |
| #246 | `c.v == - -0xFFFFFFFF` at a float member prints `true` | `sema/ops.rs:536` (`record_literal_beside_member`) |
| #247 | `switch` on `f64`, `str`, struct, array, `raw` accepted; C: `switch quantity not an integer` | `sema/stmt.rs:340-341` |
| #248 | `let b = std.mem.Box;` emits `'std' undeclared` | `sema/expr.rs:961-1088` |
| #249 | two identical `E10212` | `sema/expr.rs:1191` + `sema/call.rs` |
| #250 | `let z = null; z += null;` accepted, invalid C; `z += 1` reports at the value | `sema/ops.rs:1258` |
| #252 | `EOF`, `INT_MAX`, `NULL`, `int`, `_Bool`, `inline`, `restrict`, `_Alignof`, `_Generic`, `_Noreturn` accepted, invalid C | `codegen.rs:621`, `:1618-1627`; `c_macros.txt` |
| #126 | `ok.assert(…)` `E10212` | `sema/call.rs:1797-1806` (dot table: `len` only); lowering `own/statements.rs:310-366`, `own/lower.rs:1400` |
| #127 | `W10000` for `d`, `e` | `own/` `binding.used` sites |
| #105 | host and hosted-amiga `cl_buffer_new` trap (`cl_alloc`) | `shim_host.c:131-138`; `shim_hosted_amiga.c:1425-1433`; `std.mem.clo:47-53`, `:109-113` |
| #257 | five runner scripts select a leg that does not run them | `tools/gate/gate.py`, `tests/test_gate.py` `HOST_TOOLS` |
| #251 | probe 050 seed `strlen` | `plans/independent-assessment/probes/WS1/050-ffi-all-modules.expected` |
| #39 | no credits page | `site/project/`, `site/.vitepress/config.ts:232`, `:276` |
| WS0-001 | fixed (d84c2883) | `tools/perf/flag_audit.py:31-35`, `:450-455` |
| WS5-021 | `cl_memcpy` unguarded; no freestanding `memmove`; generic `_start` | `shim_host.c:106-109`; `shim_hosted_amiga.c` (same helpers); `shim_freestanding.c:182-192`, `:325-333` |
| WS6-003 | host `-nan`; Amiga `NaN`/`Inf` | `shim_host.c:539-543`; `shim_hosted_amiga.c:1842-1846` |
| WS6-005 | appendix minimums say 2.0 where the code opens V37; `Box` rows say `value: take T`; ASL "save mode 2.04" (V38) | `spec/appendix-amiga.md:235-250`; `spec/appendix-stdlib.md:88-90` |
| #256 | a failed seek leaves `__SERR`; reads return -1 | `shim_hosted_amiga.c:668-724` |
| WS5-020 | the shipped `***Break` covers most waits; audio, the services devices, `delayTicks`, requesters do not break | `shim_hosted_amiga.c:489-568` and the listed sites |
| WS5-015 | broker never activated | `shim_hosted_amiga_optional_services.c:100-133` |
| WS5-019 | a partial, b–g open, i, j partial, m, o open, n resolved, p mostly | coverage hunt C2 CV-008 |
| #107 | `SendIO` zeroes `io_Flags`, dropping `ADIOF_PERVOL` | `shim_hosted_amiga.c:7040-7050` |

## Risks

| Risk | Mitigation |
|---|---|
| A judged site in #258 needs the recorded type | AR-25 reopen trigger; the emission audit compares base/head C |
| The `c_macros.txt` growth causes a false `E11101` | the alias filter and the exact-match check (AR-23) |
| #126 changes lowering beyond the route | emission-integrity audit (AR-18) |
| Amiga fixes no gate observes | source pins + "not proven on a target" notes (AR-41) |
| Golden recapture hides a regression | the recaptured images are reviewed by the amiga-platform reviewer (AR-20) |
