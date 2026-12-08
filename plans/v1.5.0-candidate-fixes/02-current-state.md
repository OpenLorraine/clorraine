# Current State: v1.5.0 Candidate Fixes

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

## Existing Implementation

Reproduced on `develop` 8834ef36 (2026-12-08) with `target/debug/clc --profile host` and a strict
`cc -std=c99 -Wall -Wextra -Werror` build (#240 with `m68k-amigaos-gcc -mcrt=nix20`).

| Issue | Today | Twin / expected (from the compiler at 8834ef36) |
|---|---|---|
| #224 | accepted; C fails (`different signedness`) | `(a + b) < c` concrete: `E10200 cannot convert 'u32' to 'i32' implicitly` at `(a + b)` |
| #229 | accepted; C fails (`switch-outside-range`) | `switch` on `u8` with `case 257:`: `E10202 literal does not fit 'u8'`; on `u32` with `case -1:`: `E10202 literal does not fit 'u32'` |
| #230 | accepted; link fails (undeclared `len`) | module-local `E.len()`: `E10200 len is not defined for 'E'` |
| #231 | accepted; prints `true` (wrapped `-1`) | `f == - -0xFFFFFFFF` with `f: f64`: `E10202 literal does not fit 'i32'` at the inner literal |
| #232 | accepted; C fails (`'Box' undeclared`) | unimported `let b = Box;`: `E10219 'Box' is a type, not a value` |
| #233 | accepted; C fails (`switch-outside-range`) | `let m: i8 = K;` with `K: u8`: `E10200 cannot convert 'u8' to 'i8' implicitly` |
| #234 | accepted; C fails (`switch-outside-range`) | `let a: u8 = ~0;`: `E10200 cannot convert 'i32' to 'u8' implicitly`; `let b: u8 = 300;`: `E10202 literal does not fit 'u8'` |
| #235 | rejected: `E10602` | accepted (spec 04 §4, §7) |
| #236 | rejected: `E10200 cannot convert 'i32' to 'raw i32'` | accepted (the concrete twin is) |
| #237 | rejected: only `E10200 cannot convert 'f64' to 'i32'` at `c.v` | decimal generic twin `c.v < -4294967295`: `E10202 literal does not fit 'i32'` at the literal |
| #240 | accepted; m68k C fails (`expected identifier … before '{'` at the prototype) | rejected at the `ffi` declaration (AR-3) |

### Relevant Files

| File | Purpose | Changes Needed |
| ---- | ------- | -------------- |
| `compiler/src/sema/stmt.rs` | `check_switch` (:335), `check_distinct_label` (:386, `E10229`) | judge each label with the initializer rule; compare converted values (#233, #234) |
| `compiler/src/own/instance_check.rs` | per-instance audit: literal conversions, float member pairs (:4024), pointer-arithmetic gate (:2950, :3972) | `case` labels of a `T` scrutinee (#229); mixed operand of an ordering (#224); double negation (#231); hex beside a float member (#237); raw-instance result type (#236) |
| `compiler/src/sema/ops.rs` | `adapt_literal` (:584), `literal_fits_default` (:1319), `negated_bit_pattern_literal` (:1340) | record the forms the audit needs (#224, #231, #236, #237) |
| `compiler/src/types/mod.rs` | `int_literal_value` (:1178): plain or singly negated literals only | accept nested negation for the audit record (#231) |
| `compiler/src/sema/expr.rs` | `check_name_read` (:153), `qualified_receiver_type` (:1121) | imported/qualified enum receivers and an imported built-in `Box` (#230, #232) |
| `compiler/src/sema/call.rs` | dotted callee typing | `len()` on an imported/qualified enum (#230) |
| `compiler/src/sema/mod.rs` | `name_is_value` (:1889), `is_box_name` (:1934) | the import of `std.mem`'s `Box` (#232) |
| `compiler/src/own/expr.rs` | `check_assign`'s compound pointer-arithmetic gate (:1762) reports without consulting `unsafe_depth`; the plain `p ± n` gate (:839), the raw-index gate (:765), and the element-store gate (:5435) already consult it | consult the `unsafe` depth at :1762 (#235) |
| `compiler/src/codegen.rs` | `ffi` clash check, `E11101` (:600–640); `C_NAMES` (:1666) | reject a header function-like macro name (#240) |
| `compiler/src/codegen/c_names.txt` | header and runtime names, kept complete by the C-name integrity suite | unchanged; a sibling `c_macros.txt` is added (AR-6) |
| `compiler/tests/c_name_integrity_impl_test.rs` | re-derives the header names per leg (`-dM` at :772, plus the vbcc leg's directory scan at :777) | also derive the function-like macro names from the unit `-dM` alone, with each leg's profile, and check `c_macros.txt` |
| `stdlib/std.io.clo` | `readFile` (:50), doc comment (:47–49, module :9–11) | state the `-1` contract (#66) |
| `compiler/runtime/shim_host.c` | `Read` (:645) = `fread` count | `-1` on `ferror` with no bytes moved (#66) |
| `compiler/runtime/shim_hosted_amiga.c` | `Read` (:1944) = `fread` count | the same (#66) |
| `compiler/runtime/shim_freestanding.c` | `Read` (:300) traps `E11214` | unchanged |
| `spec/appendix-stdlib.md` | §4 status convention; no `std.io` rows | a `readFile` row (AR-8) |
| `tools/gate/gate.py` | RULES (:126); the Amiga rule matches `docker/scripts/sdk-*`, which no gate script is named | per-gate legs (#241) |
| `compiler/tests/{c_name_integrity_spec,evaluation_order_and_temporaries_spec}_test.rs`, `docker/scripts/{corpus-amiga,smoke-test,bench-shape}.sh`, `tools/assessment/emit-all.sh` | the six vbcc invokers (one already uses the explicit config; five keep a `No config file!` retry) | explicit `+/opt/amiga/bin/vc.config`; drop every retry (#103; 03-04 §vbcc table) |
| `examples/amiga/gui.clo` | 19 `toCString(stringOf("…"))` call arguments | pass the literals (#194) |

## Gaps Identified

The gaps are the "Today" column above; the governing designs are 03-01..03-04.

## Dependencies

### Internal Dependencies
- The per-instance audit (`own/instance_check.rs`) records written by sema (`sema/ops.rs`);
  #224, #229, #231, #236, #237 extend both sides.
- `make gate` (`tools/gate/gate.py`) selects the legs for this plan's own phases; #241 changes
  the selector, so its own tests (`make gate-test`) run in that phase.

### External Dependencies
- The SDK image's GCC preprocessor (`-dM`) for `c_macros.txt` (03-02); vbcc's `vc` for #103.

## Risks and Concerns

| Risk | Likelihood | Impact | Mitigation |
| ---- | ---------- | ------ | ---------- |
| R1 rejects a fitting typed-constant label someone relies on | Low | Low | in-tree code has none (01 §Compatibility); CHANGELOG names it |
| `c_macros.txt` includes object-like macros or misses a leg | Med | Med | the integrity suite extracts only `#define NAME(` and runs on every leg (03-02) |
| The list rejects a binding that builds today (a vbcc directory-scan macro such as `abs`, or an Amiga-only macro on `host`) | Med | High | unit `-dM` only, tagged by profile and checked for the compiling profile; the spec tests binding `abs`, `Write`, `Open`, `Read`, `Close` stay green (03-02) |
| A `Read` error return breaks a caller that adds the count | Low | Med | all three callers stop on `<= 0` (02, checked) |
| Per-gate legs miss a shared helper | Med | Med | unit tests over every file in `docker/scripts/` (ST-23) |
| The A1200 Workbench gate stall (#242) during the close-out `verify` | Med | Low | the gate retries once (7e55eb5f) |
