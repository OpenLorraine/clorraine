# G0 Checker Gaps

> **Document**: 03-01-g0-checker.md
> **Parent**: [Index](00-index.md)

Every fix in this phase is a diagnostic. The program C of a program that stays accepted is
byte-identical (AR-24).

## #258 — imported enum members (AR-3, AR-25, AR-42)

`check_qualified` validates an imported or module-qualified member and returns `Ty::unknown()`
(`sema/expr.rs:1087`). That recorded type stays as it is, because `own/` reads `expr_types` for
every expression (AR-25). A judgment-only lookup answers one question: what type is this
expression judged as? For an imported or qualified member, the answer is `Ty::enum_(name)`, from
`imported_or_qualified_enum` on the path head. For a binding inferred from such a member, the
answer comes from the binding:

- **Bindings:** a `let` whose initializer the lookup judges as the enum gives the binding a
  judgment-only enum type in sema's scope. That covers a member (`let q = Color.green;`), a
  conditional of members (`let q = ok ? Color.green : Color.blue;`) and a plain copy
  (`let r = q;`). Name reads of `q` still record `unknown`, so emission does not change.

The lookup runs at every site where the module-local twin reports, and each report appears once,
at the twin's span:

- **conversions:** a `let` initializer, assignment, return, call argument, struct-literal field,
  array-literal element and conditional arm, through `check_into_position` (`sema/expr.rs:720-773`)
  before its opaque-member early return (`:747-760`). Report: `E10200 cannot convert 'Color' to
  'f64' implicitly`.
- **`case` labels:** the label rule (an initializer of the scrutinee's type).
- **operators:** binary, unary, compound and ordering (`Color.blue + 1`, `-Color.blue`,
  `x += Color.blue`, `Color.red < Color.blue`). Report: the twin's `E10222`.
- **conditions:** `if`, `while`, `!` and `assert`, at the `require_bool` sites that accept
  `unknown` today (`:2344-2347`). Report: the twin's `E10218`.
- **text:** `text(Color.blue)` and `$"{Color.blue}"`. Report: the twin's `E10500`. Both emit
  `cl_text_unknown` today, which is invalid C.

What stays open (#258 stays open, narrowed, AR-39):

- a generic call (`f(Color.red)`, `f(q)`), which instantiates `unknown`;
- a binding from an array literal of members (`let arr = [Color.red, Color.blue];` then
  `$"{arr[0]}"`), whose element type stays `unknown`;
- a module-qualified or alias-imported member used as a value (#150's limitation: the emitter
  writes the dotted name);
- `case lib.Color.blue:`, which keeps today's `E10224` (AR-42 reversed). A label is lowered as a
  value (`own/statements.rs:1781-1785`), and `lib.Color.blue` renders literally, so folding it in
  sema would emit invalid C.

If a binding site can be judged only through its recorded type, or judging it changes emission,
the binding stays part of the documented residue (AR-25's reopen trigger).

## #244 — dot call on an imported enum member (AR-17)

`Color.green.name()` (imported, or `lib.Color.red.name()`) reports what the module-local twin
reports. The codes and spans: `E10212` at the member path, `E10212` for the call name, and
`E10309`, all at one span. The false rejection of both spellings is filed (AR-39).

## #246 — doubly negated literal beside a float member (AR-26)

`record_literal_beside_member` returns early for a nested negation, because `int_literal_value`
reads one `-`. Record the innermost `-literal` of a hex or binary literal under a further `-`
beside a member read as a float-only conversion (the #231 record, with `expected_member`). A float
member instance then reports `E10202 literal does not fit 'i32'` at the inner negation, once, as
the concrete twin does.

## #247 — switch scrutinee (AR-16, AR-27)

`check_switch` judges the scrutinee:

- An integer, an enum or `bool` is accepted.
- An unknown or type-parameter type is exempt at the declaration, as `require_bool` exempts it
  (`sema/expr.rs:2344-2347`). An imported member, or a binding from one, is judged through the
  #258 lookup.
- Anything else (float, `str`, struct, array, `raw`, a view) reports `E10222 operator 'switch' is
  not defined for '{type}'` at the scrutinee, and the labels are not judged further.

A generic scrutinee of any shape (`switch (x)`, `switch (c.v)`, `c[0]`, `c + c`, `id(c)`) is
recorded as an opaque operand, the `OpaqueCondition` pattern (`own/instance_check.rs:4569-4613`).
The instance audit reports `E10222` once, at the first offending instance. At an instance whose
scrutinee is rejected, it suppresses the labels' deferred conversions, as the concrete twin does.
Runtime (AR-47): an operation over member reads (`c.v * c.v`) and an indexed member read
(`c.v[0]`) are recorded too; `id(c.v)`, a conditional of member reads, arithmetic over indexed
reads, and a negated operation stay #247's documented residue, and #247 stays open, narrowed.

## #248 — `std.mem.Box` as a value

A module path that reaches the built-in `Box` (`std.mem.Box`) in a value position reports
`E10219 'Box' is a type, not a value` at the path, as the bare and imported names do.

## #249 — duplicate `E10212`

A value-headed dotted call whose receiver has no such member reports once. The receiver walk
(`qualified_receiver_type`, called at `sema/call.rs:303`) and the later `check_value(callee)`
(`:487`) share one report: dedupe from a mark taken before `:301`, as `items.rs:335-339` does. This
covers both shapes: a function `lib`, and a struct global or local `lib` without a `Color` field.

## #250 — null-shaped target (AR-36)

The compound branch reports `E10012` at the target when the target is null-shaped, whether the
value is null-shaped or concrete, as `z = z + null` and `z = z + 1` report at `z`.

## #252 — `ffi` names a profile's headers own (AR-4, AR-23, AR-28)

- **The list.** `c_macros.txt` also lists each leg's **object-like** `-dM` macros, tagged by
  profile.
  - The set is derived the same way as the function-like list today: from the whole unit, so a
    hosted-amiga macro that only the 2.0+ suffix defines is listed too. That is the same
    conservative over-approximation as before, documented in known limitations §7.
  - Reserved-shaped names (`__x`, `_X`) are listed.
  - An object-like macro is skipped (the alias filter) only when its body is one identifier the leg
    declares as a function, that identifier is not itself a macro, and it is not a `__*_va`
    varargs stub. The vbcc leg has no declaration scan, so none of its aliases are skipped.
  - Measured cost, reconfirmed by the owner (AR-23): about 8,200 lines and 285 KB embedded, and
    about 50 compiler lines.
- **The check.** The C-name integrity suite derives both kinds and checks the list both ways (exact
  match) on the pinned SDK legs only. A missing or stale entry fails with `missing:`/`stale:`
  lines.
  - The rc24 legs (when `CLORRAINE_RC24_ROOT` is set) check every rc24 macro missing-only.
  - Runtime ruling (AR-46): rc24 defines 40 names the SDK legs do not, so those entries are tagged
    `profile:rc24`. The image's case checks the untagged entries both ways; the host's rc24 case
    checks the tagged entries both ways. The compiler matches a token's profile part.
  - The guard test `should_list_no_object_like_macro_when_the_sdk_legs_define_it`
    (`c_name_integrity_impl_test.rs:2264-2301`) is replaced.
  - The "function-like" comments are updated: `codegen.rs:585-587`, `:613-614`, `:1671-1681`;
    `c_name_integrity_impl_test.rs:31-33`, `:2138-2147`; `candidate_fixes_impl_test.rs:537`.
- **The rejection.** `check_ffi_collisions` rejects a listed name for the compiling profile with
  the existing `HEADER_MACRO_HELP`. The text a user sees is unchanged, because it already says "as
  a macro". It also rejects a keyword, with a keyword help:
  - **Every profile:** `is_c_keyword` (`codegen.rs:1618`); the C11 words `_Alignas _Alignof
    _Atomic _Generic _Noreturn _Static_assert _Thread_local`; `_Pragma`; and GCC's C reserved
    words.
    - The GCC words come from GCC's C reserved-word table for the pinned GCC versions (the SDK
      image's m68k and host compilers, and CI's). Task 1.2.4 probes each spelling with `extern int
      NAME(void);` on the pinned legs.
    - The list starts from the spellings already seen failing: `__attribute__ __attribute __asm__
      __asm __extension__ __typeof__ __typeof __typeof_unqual__ __inline__ __inline __restrict__
      __restrict __const __const__ __volatile __volatile__ __signed __signed__ __alignof__
      __alignof __label__ __real__ __real __imag__ __imag __thread __int128 __auto_type
      __complex__ __complex __float128 __float80 __bf16 _Float16 _Float32 _Float32x _Float64
      _Float64x _Float128 _Decimal32 _Decimal64 _Decimal128 _BitInt __builtin_offsetof
      __builtin_va_arg __builtin_va_list __builtin_types_compatible_p __builtin_choose_expr
      __builtin_complex __builtin_shuffle __builtin_shufflevector __builtin_convertvector
      __builtin_call_with_static_chain __builtin_tgmath __builtin_has_attribute
      __builtin_assoc_barrier __func__ __FUNCTION__ __PRETTY_FUNCTION__ __GIMPLE __RTL`.
    - A newer host GCC can add words; known limitations §7 says so.
  - **`hosted-amiga` only:** the vbcc keywords `__reg __chip __far __near __saveds __stdargs
    __interrupt`.
  - The list lookup is a binary search. The check runs after the runtime-symbol check, as #240's
    does.
- Typedef and object names (`size_t`, `FILE`) stay a documented limitation (filed, AR-39).
