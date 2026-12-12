# Design

## R1 — #296 (AR-02, AR-15)

`stand_in_compiler` returns only after one run of the new script succeeds to spawn (retry on `ExecutableFileBusy`, bounded), so no forked child still holds a write handle when the driver probes it. `compile_stand_in` becomes a plain `compile` call. No driver change.

## R2 — #294 (AR-05, AR-11)

`own/expr.rs`:
- New `unsafe_steps_above(target) -> Option<usize>`: walk from the target through `Member`/`Index` bases, counting steps, until an `Unsafe` node (return the count) or anything else (return `None`); do not descend into a dereference's operand.
- `check_assign`: drop the whole-target `unsafe_depth` raise. Pass the count to `check_place_raw`, which treats projection `i` of `n` as inside `unsafe` when `i < n - k`.
- Dereference path: the dereference is covered when the count is `Some`; each projection after it that steps through a raw value is judged with the same rule (`E10600` member, `E10602` index).
- Each index expression on the path is evaluated with its own position's coverage (`(unsafe *p).arr[*q] = 1` reports `*q`).
- `check_update` shares `check_place_raw`, so updates follow the same rule.
- A top-level prefix yields `Some(0)`: everything covered, as today (#292 behavior unchanged).

## R3 — #261 (AR-03, AR-04, AR-12)

- `sema/call.rs`, all three dot-call entry points (a `Member` callee, a dotted value path, a module-path receiver): when no field or function resolves and the name is one of the six volatile intrinsics, the call is the free form. The receiver is judged by its known type against `raw uN` (the free form's `E10200`, reported at the receiver), the written arguments by the intrinsic's grammar (`E10308` for another count, AR-19), a write's value against `uN`. A type-parameter receiver defers the conversion to the instance as the free form's operand does (AR-20).
- `own/instance_check.rs` `dot_call_report`: the six names are the intrinsic at an instance; the receiver's instance type is judged against `raw uN`.
- `own/call.rs` `lower_intrinsic_call`: next to the `len`/`slice` route, lower such a call to `ValueKind::Intrinsic { name, args: [receiver, value?] }`, reporting `E10604` outside `unsafe`; the same shadow guards as `len` (a callable field or func binding of that name is a call through it); no non-null check (the free form has none); a type-parameter receiver is routed as the free form's operand.
- `own/expr.rs` eval: the `E10604` report reaches the dot form as it reaches the free form.
- No codegen change: `codegen/calls.rs` already emits `ValueKind::Intrinsic` by name.

## R4 — #263 (AR-06, AR-13)

`shim_hosted_amiga.c`:
- `cl_font` gains `UWORD chunk;` set in `cl_font_wrap` from the per-glyph bound.
- `cl_text_width` loops: `n = min(remaining, chunk)`, `part = TextLength(..., n)`; before adding, `if (part > 0 && sum > 0x7FFFFFFF - part) return 0x7FFFFFFF;`, and a negative running sum (possible only with negative kerning) is kept as is (no lower saturation; a chunk's magnitude is at most 32,767 and the count at most 2^32, so it cannot wrap below `LONG_MIN` for any text an Amiga can hold); no count clamp.
- `std.amiga.text.clo`: doc comment of `textWidth` states the result is exact and saturates at `i32` max.

## R5 — probe (AR-07, AR-14)

`examples/robustness/crash-safety/text-width.clo` plus one `CASES` row (after `text-clip`; `chip-io` stays last) and source mapping in `docker/scripts/a500-fault-cleanup-smoke.sh`; AGENTS.md's `sdk-a500-fault-cleanup` description names the new case. Text and output: AR-14.

## R7 — docs

`site/language/mmio.md` gains the dot spelling next to the free form; CHANGELOG, both known-limitations pages.
