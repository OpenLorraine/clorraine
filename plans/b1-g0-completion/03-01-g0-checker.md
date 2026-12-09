# G0 Checker Gaps

> **Document**: 03-01-g0-checker.md
> **Parent**: [Index](00-index.md)

Every fix is a diagnostic or a constant fold; the program C of a program that stays accepted is
byte-identical (AR-24).

## #258 — imported enum members (AR-3, AR-25, AR-42)

`check_qualified` validates an imported or module-qualified member and then returns
`Ty::unknown()` (`sema/expr.rs:1087`). Keep that recorded type. Add a judgment-only lookup: the
member's enum (`imported_or_qualified_enum` on the path head) gives `Ty::enum_(name)` for:

- **conversions**: `let x: T = Color.blue`, assignment, return, call argument, struct-literal field
  → the `check_conversion` the module-local twin reaches (`E10200 cannot convert 'Color' to 'f64'`);
- **`case` labels**: the label rule (initializer of the scrutinee's type);
- **operators**: `Color.blue + 1` → the twin's `E10222`;
- **templates**: `$"{Color.blue}"` → the twin's `E10500`.

Each report is at the twin's span and once. `f(Color.red)` for a generic `f` stays a documented
residue (#258 narrowed, filed per AR-39). `case lib.Color.blue:` folds in the constant folder like
the module-local member (AR-42).

## #244 — dot call on an imported enum member (AR-17)

`Color.green.name()` (imported, or `lib.Color.red.name()`) reports what the module-local twin
reports (its codes and spans: `E10212` at the member path, `E10212` for the call name, `E10309`).
The false rejection of both spellings is filed (AR-39).

## #246 — doubly negated literal beside a float member (AR-26)

`record_literal_beside_member` returns early for a nested negation (`int_literal_value` reads one
`-`). Record the innermost `-literal` of a hex or binary literal under a further `-` beside a
member read as a float-only conversion (the #231 record, with `expected_member`), so a float member
instance reports `E10202 literal does not fit 'i32'` at the inner negation, once, as the concrete
twin.

## #247 — switch scrutinee (AR-16, AR-27)

`check_switch` judges the scrutinee: an integer, an enum, or `bool` is accepted; anything else
(float, `str`, struct, array, `raw`, a view, a nullable) reports `E10222 operator 'switch' is not
defined for '{type}'` at the scrutinee, and the labels are not judged further. A `T` scrutinee is
recorded; the audit reports the same at the first offending instance, once.

## #248 — `std.mem.Box` as a value

A module path that reaches the built-in `Box` (`std.mem.Box`, or `lib.Box` re-exported) in a value
position reports `E10219 'Box' is a type, not a value` at the path, as the bare and imported names.

## #249 — duplicate `E10212`

A value-headed dotted call whose receiver has no such member reports once: the receiver walk in
`qualified_receiver_type` and the dotted-call path in `sema/call.rs` share one report (dedupe at
the site, as `require_constant` does).

## #250 — null-shaped target (AR-36)

The compound branch reports `E10012` at the target when the target is null-shaped (with a
null-shaped or concrete value), as `z = z + null` / `z = z + 1` report at `z`.

## #252 — `ffi` names a profile's headers own (AR-4, AR-23, AR-28)

- `c_macros.txt` also lists each leg's **object-like** `-dM` macros, tagged by profile; an
  object-like macro whose body is one identifier the leg declares as a function is skipped (alias
  filter). The C-name integrity suite derives both kinds and checks the list **both ways** when all
  SDK legs are present (exact match); a missing or stale entry fails with `missing:`/`stale:` lines.
- `check_ffi_collisions` rejects a listed name for the compiling profile (help widened: "the target's
  C headers define this name as a macro") and a keyword from an explicit set (C99, C11 `_Alignas
  _Alignof _Atomic _Generic _Noreturn _Static_assert _Thread_local`, `_Pragma`, GCC `__attribute__
  __asm__ __extension__ __typeof__ __inline__ __restrict__`, vbcc `__reg __chip __far __near __saveds
  __stdargs __interrupt`) with a keyword help. The lookup is a binary search. Order: after the
  runtime-symbol check (as #240).
- Typedef and object names (`size_t`, `FILE`) stay a documented limitation (filed, AR-39).
