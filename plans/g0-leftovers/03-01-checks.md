# Design: G0 leftovers checks

> **Parent**: [Index](00-index.md)

## R1 — #286 condition before `unsafe` (AR-05)

- In `own/instance_check.rs` `check_opaque_arithmetic`, an accepted non-compound pointer operation that is itself (or through its `unsafe`/`-`/`~` wrappers) a recorded condition's value skips its `E10602`: its result is a pointer, so the condition audit reports `E10218` at that instance. The condition audit keeps consuming the arithmetic rejections; an operation nested inside a condition (`(c.v + 1) == c.v`) keeps its `E10602`.

## R2 — #292 prefix covers the pointer expression (AR-06)

- In `own/expr.rs` (raw-dereference store, `:1974-1985`), evaluate `pointer_expr` inside the prefix's `unsafe_depth` window. The right-hand side keeps its own judgment. Update the comment.

## R3 — #290 pointee writes (AR-03, AR-07)

- Add a projection walk: from the binding's declared type, follow member and element projections through the sema type table; the write is a pointee write when a `raw` value is reached before the last projection. Replace `writes_through_raw_binding` with it, and use it before the `E10023` report too.
- In sema `reject_capture_write`, skip `E10402` when the target path crosses a `raw` value before its last step (the same rule on the AST path, from the capture's type).
- The #283 stopgap already judges every raw-crossing store path with a non-frame-local root; ST-03 pins that a newly accepted `h.ptr[0] = stringOf("t")` through a parameter reports its `E10030`.

## R4 — #269 dot forms (AR-11)

- `null.panic()`: route a literal-`null` receiver of `panic` to the free form's `E10012` report, as `literal_null_assert` already does for `assert`.
- `x.panic()` with a type-parameter receiver: record it as the free form (`dot_intrinsic_calls`) and record the message requirement the free form records, so each instance reports what `panic(x)` reports.
- `c.v.assert(m)`: sema records it as the free form (`dot_intrinsic_calls`, a condition requirement on the opaque member, and the message requirement); each instance judges the condition as `assert(c.v, m)`. Because the recorded call lowers as the intrinsic at every instance, an instance whose receiver type has an `assert` or `panic` field reports `E10218` (shape 3's report) instead of emitting invalid C (PF-004).
- `c.m.panic()` stays `E10212`: its free form emits invalid C at a `String` or view member (PF-003).

## R5 — #260 header declarations (AR-08)

- New data `compiler/src/codegen/c_decls.txt`: sorted `name<TAB>profiles` (`profile:rc24` marks as in `c_macros.txt`), the typedef, object and enumerator names each GCC leg's unit declares at file scope, excluding the runtime's own names (already `reserved_symbols`), macros, and program prefixes. Derivation: the scan's names, filtered by a probe unit per leg (`int NAME(void);` appended to the unit; GCC reports `redeclared as different kind of symbol` exactly for typedefs, objects and enumerators). vbcc is not judged.
- `check_ffi_collisions` gains a branch after the macro check: a listed name on the compiling profile reports `E11101` with a new help line naming the cause (a type, object, or constant the C headers declare).
- `c_name_integrity_impl_test.rs` re-derives the list and asserts exactness (SDK image only, skipped without `m68k-amigaos-gcc`, as for the macro list; rc24 under `CLORRAINE_RC24_ROOT`).

## R6 — #266 GCC built-ins (AR-02, AR-09)

- New data `compiler/src/codegen/c_builtins.txt`, keyed by leg (each leg line names its profile; rc24 legs marked): every GCC built-in function the leg's unit does not declare, with GCC's whole type string, plus the leg's canonical spelling of each ABI typedef an `ffi` prototype uses (`LONG`, `ULONG`, `WORD`, `UWORD`, `BYTE`, `UBYTE`, `APTR`, `char *`, the float types, `void`).
- `check_ffi_collisions` spells the binding's prototype per leg in GCC's form (`double(double)`) and reports `E11101` with a new help line when, on any GCC leg of the compiling profile, the name is listed and the spelling differs, or a part has no canonical spelling.
- The derivation (SDK image; rc24 under `CLORRAINE_RC24_ROOT`): candidates are the pinned `cc1`'s `__builtin_*` names and their library spellings; one batched probe unit per leg (appended to the unit) declares each candidate with one more parameter than any built-in takes, so GCC prints `conflicting types for built-in function 'NAME'; expected 'T'`; a name reported as an ordinary conflict is header-declared and excluded. The scalar spellings come from the same unit (`__typeof__` probes).

## R7 — #258 imported members (AR-10)

- Extend `judged_type`/`judged_enum` use to: assignment into a judged local (`check_assign`); member reads and dot calls through a judged local (`q.red`, `q.len()`, `q.name()`, `q.assert(m)`); the `assert`/`panic` dot receiver (`check_dot_intrinsic` asks `judged_type` before the unknown early return); array literals of judged members and their elements; a conditional with a `null` arm or an opaque member arm.
- Generic inference binds a type parameter from the judged enum type of an argument, so `f(Color.red)` instantiates `f<Color>`, and a mixed call (`g(1, Color.red)`) reports the twin's `E10200` (AR-19).
- The module-qualified `case` label is unchanged (AR-18).
- The recorded type stays `unknown`; no emission change for accepted programs.

## R8 — #247 generic scrutinees (AR-12)

- Sema records the opaque scrutinee's shape: `Call { callee, args }` (the callee's function key), `DotCall` (receiver plus the candidate function the dot-call audit repeats), `Conditional`, `Negate`, `Index`, `Operand` (an `OpaqueOperand`), or `Operation` (a recorded operation's span).
- The audit resolves the shape per instance: a generic callee's type arguments are re-derived by matching its declared parameter types against the arguments' instance types, then its return type is substituted; a concrete callee's return type is read from its declaration; a conditional through both arms (the twin's unification); a negation through its operand; an index through the element type; an operation through `switch_operation_type`. A non-switchable result reports `E10222` once per site at the first instance; an unresolved shape stays accepted and is documented. No `ir/` record is added.
