# Current State: G0 leftovers

> **Parent**: [Index](00-index.md)
> **Discovery baseline**: `22a7d2e9` (`develop`); probes used the `target/debug/clc` built from it, host strict C (`cc -std=c99 -O0 -Wall -Wextra -Werror -fwrapv`)

## Existing implementation

| Issue | Where | What happens today |
|---|---|---|
| #247 | `own/instance_check.rs` `check_opaque_switches` (`:4728`), `switch_operation_type` (`:4811`), `switch_operand_type` (`:4839`); sema records `OpaqueSwitch` (`sema/mod.rs:741`) | A type-parameter scrutinee, a member read, and operations over them are judged per instance. A call, dot call, conditional, negation, operation over operations, or indexed arithmetic resolves to `unknown` and is accepted. |
| #258 | `sema/expr.rs` `judged_type`/`judged_enum` (`:339-373`), `check_qualified` (`:1078`); `sema/call.rs` `check_dot_intrinsic` (`:1442`); `consts` | The recorded type stays `unknown` by design so emission is unchanged; conversions, `case` labels, operators, conditions and formatting judge the enum. Generic inference, assignment into a judged local, member reads/dot calls through it, dot-intrinsic receivers, array literals, conditionals with a `null`/opaque arm, and the qualified label are not judged. |
| #260 | `codegen.rs` `check_ffi_collisions` (`:589`), `is_header_macro` (`:1753`); data `codegen/c_names.txt` (no profiles, mixes functions), `codegen/c_macros.txt` (per profile) | Macros and reserved words report `E11101`; typedef, object and enumerator names do not. |
| #266 | same | No built-in check. The prototype is spelled with the ABI typedefs (`LONG sqrt(LONG);`, `abi.rs:41-101`). |
| #269 | `sema/call.rs` `check_dot_intrinsic` (`:1442-1504`); `own/instance_check.rs` `check_opaque_dot_calls` (`:2777`), `dot_call_report` (`:2813`) | `panic` needs a known text receiver, so `x.panic()` with `x: T` reports `E10212`. The per-instance dot-call lookup does not know the intrinsics (`c.v.assert`, `c.m.panic`). `null.panic()` reaches the ownership null check (`E10010`). |
| #286 | `own/instance_check.rs` `check` (`:46-95`): `check_opaque_arithmetic` runs before `check_opaque_conditions` | `E10602` then `E10218` at one span. |
| #290 | `own/place.rs` `write_place` (`:165-200`): `E10023` before any raw rule, `E10024` lifted only by `writes_through_raw_binding` (`own/expr.rs:5214`, first hop); `sema/mod.rs` `reject_capture_write` (`:1901-1917`) | `h.ptr.f = 4`, `const q: raw S` + `q.f = 5`, and `[p] … p.f = 4` are rejected. |
| #292 | `own/expr.rs:1974-1985` | The prefix covers `check_deref_raw` and the index reads, but `self.eval(pointer_expr)` runs outside it. |

## Probe evidence (baseline compiler)

| Probe | Result |
|---|---|
| #247 `switch (id(c.v))`, `switch (ok ? c.v : c.w)`, `switch ((c.v + c.w) * (c.v - c.w))`, `switch (-(c.v * c.v))` at `C { v: f64, w: f64 }` | accepted; `switch quantity not an integer` |
| #247 `switch (c.v[0] * 2)` at `f64[2]` | accepted; builds and switches on a truncated value |
| #247 `float`, `f32`, generic `T = f64`, `static str` scrutinee | `E10222` (fixed earlier) |
| #258 `f(Color.red)`, `f(q)` | accepted; `cl_f__unknown` implicit declaration |
| #258 `let arr = [Color.red, Color.blue]; $"{arr[0]}"` | accepted; `cl_text_unknown`; twin `E10500` |
| #258 `let q = Color.green; q = 1.5;` | accepted, runs; twin `E10200 cannot convert 'f64' to 'Color'` |
| #258 `q.name()`, `q.red` | accepted, invalid C; twin `E10212` |
| #258 `(Color.red).assert("m")` | accepted, traps `E11213` without evaluating `m`; twin `E10218` |
| #258 `(ok ? Color.red : Color.blue).assert("m")`, `(Color.red).panic()`, `if (ok ? Color.blue : null)` | accepted, invalid C; twins `E10218`, `E10212`, `E10218` |
| #258 `case lib.Color.blue:` on a `Color` scrutinee / on `u8` | `E10224` / `E10224` + `E10200`; twins accept / `E10200` |
| #260 `func size_t(): u32; func FILE(): u32;` | accepted; `redeclared as different kind of symbol` |
| #266 `func sqrt(x: i32): i32;` / `func sqrt(x: f64): f64;` | accepted, `-Werror=builtin-declaration-mismatch` / builds and runs |
| #269 `x.panic()` with `x: T` | `E10212 'panic' is not a member of 'T'`; `panic(x)` panics at `h("s")`, `E10200` at `h(1)` |
| #269 `c.v.assert("m")` with `c: T` | `E10212 'assert' is not a member of 'bool'`; `assert(c.v, "m")` accepted |
| #269 `null.panic()` | `E10010`; `panic(null)` reports `E10012 'null' is not allowed here` |
| #286 generic `if (c.v + 1)` at `raw u8` | `E10602`, `E10218` |
| #290 `unsafe { h.ptr.f = 4; }`, `const q: raw S; unsafe { q.f = 5; }`, `[p] () => { unsafe { p.f = 4; } }` | `E10024`, `E10023`, `E10402` |
| #292 `unsafe *hp.ptr = 11;` | `E10600` at `hp.ptr`; the block form runs |

## File-size verdicts

| File | Lines | Verdict |
|---|---|---|
| `compiler/src/own/expr.rs` | 6,173 | `deferred` — split belongs to G1 (#147 crate split) (AR-16) |
| `compiler/src/own/instance_check.rs` | 5,219 | `deferred` — same (AR-16) |
| `compiler/src/own/place.rs` | 5,145 | `deferred` — same (AR-16) |
| `compiler/src/sema/call.rs` | 3,171 | `deferred` — same (AR-16) |
| `compiler/src/sema/expr.rs` | 2,684 | `deferred` — same (AR-16) |
| `compiler/src/sema/mod.rs` | 2,346 | `deferred` — same (AR-16) |
| `compiler/src/codegen.rs` | 1,980 | `deferred` — same (AR-16) |
| `compiler/tests/c_name_integrity_impl_test.rs` | >2,000 | `deferred` — same (AR-16) |

## Dependencies and risks

- **Data drift (R5, R6):** the lists follow the pinned compilers; the exactness checks run only in the SDK image (the host-only CI skips them, `22a7d2e9`).
- **#290 reach:** newly accepted raw-field stores of views must meet the #283 stopgap (non-frame-local root).
- **#247/#269 instance resolution:** depends on the instance's callee identity; unresolved shapes stay documented.
