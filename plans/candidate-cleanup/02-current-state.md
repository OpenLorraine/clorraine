# Current state (base `b448988e`)

## #296 — flaky GNU-line test

- `compiler/src/clorraine/build.rs` `compile` (line 89) probes `links_with_section_gc` (line 127); any probe failure, including a spawn error, selects the plain line.
- Test helpers `stand_in_compiler` (line 237) write and `chmod` a script; `compile_stand_in` (line 268) retries the whole `compile` on "Text file busy". A busy *probe* spawn is not retried: it silently picks the plain line, which then succeeds (the observed failure).
- No other unit test spawns a script it just wrote from the same process.

## #294 — prefix on an inner store base

Probes (host, `clc` at base): store vs read of the same spelling.

| Spelling | Store | Read |
|---|---|---|
| `(unsafe p).f` | accepted | E10600 |
| `(unsafe h.ptr)[0]` | accepted | E10602 |
| `(unsafe *pw).p.f` | accepted | E10600 |
| `(unsafe p).q.f` | accepted | E10600 |
| `(unsafe pw).p.f` | accepted | E10600 |
| `(unsafe *pw).p.q.f` | accepted | E10600 |
| `(unsafe (*pw).p).f` | accepted | E10600 |
| `(unsafe p).f += 1`, `(unsafe h.ptr)[0] += 1`, `(unsafe *pw).p.f += 1` | accepted | (read twins E10600/E10602) |
| `(unsafe *p).f`, `(unsafe *p).q.f`, `unsafe p.f`, `unsafe (*pw).p.f`, `unsafe *h.ptr` | accepted | accepted |
| `(unsafe p).f++`, `++(unsafe p).f`, `(unsafe h.ptr)[0]++`, `(unsafe *pw).p.f++` | E10600/E10602 | — (already match) |
| `unsafe p += 1`, `(*(unsafe pw)).p.f = v` | E10602 / E10600 | same |

Found while implementing (base behavior): `(*pw).p.f = 4` reports one `E10600` (the dereference) where its read reports two; the dereference path never judged a raw step after the dereference. `(unsafe p.q).f++` is *rejected* (`E10600`) while its read and store are accepted: `check_update` → `check_place_raw` ignored an inner prefix. `p.f++` outside `unsafe` reports `E10600` twice (pre-existing, filed #298; out of scope).

Index expressions above a prefix (preflight PF-04): `(unsafe *p).arr[*q] = 1` was accepted (read `E10600` at `*q`), `(unsafe *hp).ptr[0] = 5` accepted (read `E10602`), `(unsafe hp).ptr[0] = 5` accepted (read `E10600` + `E10602`); compound forms alike. Top-level `unsafe (*p).arr[*q] = 1` and `unsafe p.arr[*q] = 1` are accepted with their reads.

Cause: `has_unsafe_prefix` (`own/expr.rs:6005`) returns true when *any* base is prefixed; `check_assign` (line 1885) then raises `unsafe_depth` for the whole target (line 1895) and for the dereference path (line 1975). The dereference path does not judge a raw step after the dereference separately.

## #261 — volatile dot calls

- `p.readVolatile8()` → `E10212 'readVolatile8' is not a member of 'raw u8'`; same for the write forms and inside `unsafe`.
- Free forms are `ExprKind::IntrinsicCall`, checked in `sema/expr.rs:2395` and lowered to `ValueKind::Intrinsic` (`own/lower.rs:809`); `E10604` reported at `own/expr.rs:1097` and `own/lower.rs:1402`; emitted by name in `codegen/calls.rs:538`.
- Precedent: dot `len`/`slice`/`rawSlice` route to `ValueKind::Intrinsic` in `own/call.rs` (~line 1081); sema's dot resolution checks `len` (`sema/call.rs` ~1440). `dot_intrinsic_calls` covers `assert`/`panic` statements only.
- Free form in a generic body is judged per instance (accepts `raw u8`, `E10200` at `i32`); a module `const` raw receiver works with the free form; a callable struct field named `readVolatile8` is legal and called through.
- `unsafe writeVolatile8(p, v);` as a statement reports `E10217` (pre-existing, any void call; #297).
- Sema dot-call entry points (`sema/call.rs`): a `Member` callee (~162, receiver expression known); a dotted value path (~417, the common `p.readVolatile8()`, no receiver expression); a module-path receiver (~308–376, `Hw.REG.readVolatile16()` reports `E10219` today).
- Generic receivers: `x.readVolatile8()` with `x: T` reports `E10212` at the declaration; `c.p.readVolatile8()` with `c: U` is recorded and reports `E10212` at the instance (`own/instance_check.rs` `dot_call_report`, ~2812); `lower_intrinsic_call` refuses a callee or field of type-parameter type (`own/call.rs` ~1055).
- The free forms check no argument count (`writeVolatile8(p)` stores 0): #299. A nullable `raw u8?` address gets no non-null check in the free form; the `len` route adds one (`own/call.rs` ~1163).
- `emit_expr_statement` (`own/statements.rs` ~271) already calls `lower_intrinsic_call`, so a value route also covers statements.
- `site/language/mmio.md` shows the free forms only.

## #263 — `textWidth`

- `cl_text_width` (`compiler/runtime/shim_hosted_amiga.c:7592`) clamps the count to 32,767 and returns `(LONG)TextLength(...)`, a `WORD`.
- `cl_menu_text_width` (line 3317) also narrows `TextLength` to `WORD`, for menu labels that `menu-limits` bounds; out of scope. `cl_font_wrap` (line 7506) is the only `cl_font` creation point (`openFont`, `openDiskFont`, `defaultFont`); `MEMF_CLEAR`.
- `std.amiga.text.textWidth` (`stdlib/std.amiga.text.clo:60`) passes `u32(len(text))`.
- Target coverage today: `text-clip` probe prints `w 32` for "CLIP" in topaz 8 (`sdk-a500-fault-cleanup`, chip-memory checked). The fault-cleanup gate assigns `FONTS: SYS:Fonts` and boots the Workbench 1.3.5 HDF (diamond.font present; the diskfont gate opens diamond 12).

## Gate selection

`tools/gate/gate.py`: `stdlib/std.amiga.*`, `compiler/runtime/shim_hosted_amiga*`, `examples/robustness/*` select `verify`. `own/` and `sema/` select `check`, `ubsan`, `asan` (not the corpus legs, which come from `codegen`, `abi`, `profile`, `runtime` paths; `instance_check.rs` is excepted from `asan`); `clorraine/build.rs` selects `check` and `ubsan`. ST-11 is therefore the only corpus evidence for phases 2–3.

## File-size verdicts

| File | Lines | Verdict |
|---|---|---|
| `compiler/src/own/expr.rs` | 6,171 | `deferred` — split belongs to G1 (#147 crate split) (AR-08) |
| `compiler/src/sema/call.rs` | 3,373 | `deferred` — same (AR-08) |
| `compiler/src/own/call.rs` | 1,614 | `deferred` — same (AR-08) |
| `compiler/runtime/shim_hosted_amiga.c` | 8,256 | `deferred` — a subsystem split changes every hosted-amiga build input; own follow-up (AR-08) |

`build.rs` (375), `std.amiga.text.clo` (98) and `a500-fault-cleanup-smoke.sh` (512) are under the threshold.
