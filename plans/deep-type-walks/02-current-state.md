# Current State: Deep type walks

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

All observations are at main 51ca42d8 (debug `clc`, SDK container or host), from the plan's own
probes and the coverage hunt (register §Coverage Map). Timings vary about ±2× on the shared host.

## Existing Implementation

### The walks

The compiler has 75 recursive functions over types (the coverage hunt examined 72 of them; the
preflight re-scanned `compiler/src` for field-following recursion and found no other). Most are
linear walks over one written or instance type and are bounded by the parser's 64-level
written-type limit or the 96-level instance limit (`types/mod.rs:838`); they are out of scope,
including `type_contains_non_static_view` and `contains_closure` (`types/mod.rs:935-951,1026-1041`),
which the `Box` rule applies to an element's written term. The ones below follow **struct fields**,
so their depth is bounded only by the declaration graph. "Fan-out" means the walk visits a field
type once per path, so two fields of the same type double the work per level.

| Walk | File:line | Decides | Bound today | Past the bound | Memo |
|---|---|---|---|---|---|
| `TypeTable::duplicable_at` | `types/table.rs:485` | copy or move (~121 callers, incl. `needs_drop`, `copies_whole_value`, `codegen/types.rs:100` borrow-parameter ABI, `sema/call.rs:2245`) | depth 32 | **copyable** (unsafe) | none |
| `TypeTable::size_of_at` | `types/table.rs:556` | packed size, `sizeof`, W10004 | depth 32 | unknown (false E10224; W10004 silent) | none |
| `AbiLayout::size_at`, `struct_size`, `align_at` | `types/layout.rs:104,158,174` | ABI size/alignment for extents and `offsetof` | depth 32 | unknown | none; `struct_size` calls both per field |
| `Checker::overlay_reached` | `sema/mod.rs:1107` | E10207 by value | depth 32 | **no overlay** | none |
| `overlay_reached_type` | `types/mod.rs:1044` | overlay inside a `Box` element | depth 32, restarted per `Box` | **no overlay** | none |
| `box_rule_violation_at` | `types/mod.rs:965` | E10227/E10207/E10306 for `Box` (type stage and `own.rs:607,647`) | depth 32 | **no violation** | none |
| `embeds_by_value` | `sema/items.rs:441` | E10305 for a by-value cycle (substituting instance arguments into fields, so `A { w: W<A>; }` is caught); also E10305 at the field type for a non-cyclic chain whose substituted arguments pass `instance_over_cap` (`:75-86,459-461`), the only producer of that report (`front_end_limits_spec_test.rs:1023`) | depth 32, instance caps | **not embedded** | `(Ty, depth)`, per field |
| `can_hold_view_within`, `can_hold_pointer_within`, `lend_capable_within` | `borrow.rs:186,230,255` | borrow predicates | depth 32 | true (cautious) | `(Ty, depth)`, per query |
| `holds_raw_pointer` | `own/statement_owners.rs:401` | an operand carries a lend | depth **8** (`:508`) | true (cautious) | none; args and fields |
| `may_carry_view` | `own/lower.rs:4898` | a type carries a view | **none** | — | none |
| `has_owned_viewable_storage`, `may_view_from_storage` | `own/call_check.rs:1581,1600` | frame owners, view sources | **none** | — | none |
| `type_holds_handle_in`, `type_viewable_in`, `type_reaches_storage_in` | `codegen/function.rs:1842,1918,1968` | store order and aliasing (#162) | visiting `Vec` (revisit → false) | — | none; args **and** fields |
| `stores_view_storage` | `codegen/program.rs:2921` | a global keeps owners alive | **none** (declared, unsubstituted fields) | — | none |
| `emits_drop`, `emit_drop_expr` family, `drop_expr_text` family | `codegen/drop.rs:254,32-122,149-243` | drop decisions and inline drop text | **none** | — | none; calls `needs_drop` per level |
| `order_struct_units` (not recursive; repeated passes) | `codegen/program.rs:5654` | struct definition order; called by `struct_units()` three times (helper names, forward typedefs, definitions) | passes until no progress | quadratic when names sort against dependency order | none |

`needs_drop` (`codegen/drop.rs:283`) and `owns_drop` (`own.rs:1991`) are the same one-line wrapper
over `duplicable`. `emits_drop` is the walk, and its leaf rules differ: a fixed array answers false
(`drop.rs:248-280`), while the drop family gates each field with `needs_drop`, which is true for an
array of owners. Besides moves and drops, `duplicable` decides the module-level `let` rule (E11106)
and the hook-callback ABI check (`sema/call.rs:2239-2245`). The ownership stage and the emitter run
only on a program the type stage accepted (`analysis.rs:153-161`).

### The type table build

`TypeTable::build` (`types/table.rs:168`) inserts empty struct entries first (`:183`), resolves field
types against the half-built table (`:241`), then `resolve_constant_extents` (`:322`) folds `sizeof`
through `ConstFolder::for_extents` (`consts/mod.rs:656-657`) and rewrites fields afterwards
(`:382-386`). Function signatures are resolved in the second pass against the half-built table and
never re-folded (`:262-291`); module `let` and `const` types are re-folded in the same sweep as the
struct fields, before the struct updates are written (`:382-391`). Enum member values fold in
extent mode (`consts/mod.rs:546-558`), and `len(G)` of a module array reads the table's recorded
global type (`consts/mod.rs:704-712`). The table is built once per profile with that profile's
layout (`sema/mod.rs:481`); `AbiLayout` is `Copy` and stateless (`layout.rs:25`), and its
`size_of`, `align_of`, and `offset_of` can measure a table under any layout (the unit test at
`table.rs:1115-1131` measures one table under both). An enum's backing is stored unvalidated
(`:256-260`).

### Drop emission

Drops are inlined as one field path per owned leaf at every drop site (`codegen/drop.rs:76-97`,
`:216-243`); fixed arrays are unrolled per element (`:104-112`). The only generated drop helpers
are the `Box` helpers `cl_box_drop__{key}` (`codegen/program.rs:804-814`), whose names are reserved
up front (`generated_helper_symbols`, `:5499-5505`).

### W10004

`check_stack_frame` (`codegen/function.rs:689-711`) returns early, with no warning, when any local's
size is unknown.

## Gaps Identified

### Gap 1: wrong answers past the cutoff (#161 and siblings)
- A `String` held 32 struct levels deep (`S0 { s: String; }`, `S_i { a: S_{i-1}; }`, n ≥ 32) leaks on
  a plain `take` move; copy then use is accepted (n = 31: E10020). Array-wrapped chains fail from
  16 levels; `W<…<String>>` from 33; also fixed arrays, `Box`, and `pass<T>` (LSan).
- A `volatile` field 40 levels deep is accepted as a local, a by-value parameter, and a `Box<S40>`
  (31 levels: E10207).
- A module-level `let g: S40 = S40 {};` holding a `String` 40 levels deep is accepted (3 levels:
  E11106); the hook-callback ABI check flips the same way.
- `sizeof(S40)` of an all-`u32` chain reports E10224.
- A 40-struct by-value cycle is accepted (rc 0) and the C fails; with a by-value use the compiler
  overflows its stack (`may_carry_view`); with a `take` parameter it recurses without end in
  `emit_drop_expr`.

### Gap 2: exponential and quadratic time
- Diamonds `D_i { a: D_{i-1}; b: D_{i-1}; }`: `u32` leaf n = 18 about 9 s; `String` leaf n = 16
  about 9 s and 9.6-19 MB of C; n = 18 over 60 s.
- `W^n<String>` through `pass<T>` (#162): n = 16 about 2-5 s, doubling per level.
- 7 fields per level, 8 levels: 75 s.
- A declaration chain is quadratic: 4,000 structs 1.5 s, 8,000 structs 5.6 s.
- Removing the cap naively (scratch build): 5,000 declarations 51 s debug; 400 locals 22 s release.

### Gap 3: hangs and unbounded recursion today
- `struct T { l: Box<T>?; r: Box<T>?; v: i32; }` hangs at the declaration (#168).
- `struct L<T> { v: T; next: Box<L<L<T>>>?; }`, alone or with `func f(take w: L<i32>)`, hangs. The
  by-value form `struct L<T> { v: T; next: L<L<T>>; }` reports one E10305 alone, and hangs once a
  function takes `L<i32>`.
- A non-cyclic chain that branches, `struct X{k}<T> { a: X{k-1}<A<T>>; b: X{k-1}<B<T>>; }`, is
  exponential although unused: k = 16 takes 26 s and k = 18 over 30 s; its terms stay under both
  instance bounds.
- A large component through `Box` (a ring `C_i { n: Box<C_{i+1}>?; }`) is cheap today only because
  of the cutoff; any per-component iteration that re-evaluates the whole component per round is
  quadratic on it.

### Gap 4: sizes depend on declaration order (#170)
- `struct A { buf: u8[sizeof(B)]; } struct B { x: u32; c: u8[sizeof(C)]; } struct C { a: u32; b: u32; }`
  emits `u8 buf[4]` while `sizeof(B)` is 12.
- Reverse-order chains emit `u8 z[0]` (rc 0) and fold `sizeof(A)` to 0.
- `func f(x: u8[sizeof(B)])` declared before `struct B { x: u32; y: u32; }` reports a false
  `E10200 cannot convert 'u8[8]' to 'u8[0]'` at a call.
- `let g: u8[sizeof(A)]` before `struct A { buf: u8[sizeof(B)]; }` folds `len(g)` to 0 while the
  emitter writes `u8 g[8]`.
- Today's size walks stop at `raw`, `Box`, handles, and functions, so `struct A { x: u8[sizeof(raw A)];
  next: raw A; }` and `struct N { kids: u8[sizeof(Box<N>)]; b: Box<N>?; }` are accepted; so is
  `struct Node { kids: Array<Node>; v: i32; }` (`Array<T>` holds no `T` by value,
  `stdlib/std.mem.clo:23-26`).

### Gap 5: missing diagnostics
- A by-value cycle reports E10305 "instantiation … beyond the limit" once per member, a code the
  spec gives only to instantiation recursion (`spec/14-diagnostics.md:124`); spec 07 §10 forbids
  it without a code.
- A by-value cycle through a type argument (`struct W<T> { v: T; } struct A { w: W<A>; }`) reports
  E10305, as does a mixed cycle that closes (`struct A<T> { b: B<W<T>>; } struct B<U> { a: A<i32>; }`,
  twice).
- A `sizeof` cycle (`struct A { x: u8[sizeof(A)]; }`) reports E10226, not E10224.
- A type over the target's address space folds silently (`u8 x[2]` from an 8 GiB fold); a type of
  2-4 GiB is accepted and emitted, and m68k-amigaos-gcc rejects it ("type is too large"; its object
  limit is 2^31 − 1 bytes; host GCC accepts).
- An enum backing cycle is stopped only by the cutoff.
- W10004 is silent for deep types.

### Gap 6: drop code size
- Inline drops grow with the number of owned leaves at every site: exponential for diamonds,
  quadratic for long chains (chain 4,000: 49 MB for one site; `gcc -O2` over 300 s; lines past
  C99's 4,095-character minimum at about 1,000 levels), per element for nested fixed arrays.
- Once #161 is fixed, deep chains get drops for the first time, so this becomes reachable from every
  deep owned type.

### Gap 7: struct emission order (AR-29)
- `order_struct_units` re-scans every remaining unit per pass. A chain whose names sort against its
  dependency order needs one pass per struct: 2,000 structs 6.0 s, 4,000 structs 25.6 s (debug),
  against 0.83 s for the same chain named `S0..S4000`. The plan's `S0..Sn` fixtures sort favourably
  (at most six passes for 100,000 structs), so they never show it.

### Gap 8: diagnostics that need a concrete witness
- The `Box` rule's E10306 message embeds the concrete element type (`types/mod.rs:984-991`), and
  E10207 names the first overlay in depth-first field order, which can come from a type argument:
  `struct Q<T> { x: T; y: Ov1; }` used as `Q<Ov2>` reports `overlay type 'Ov2'`.
- `Holder<T> { b: Box<T>; }` used as `Holder<str>` must report E10227
  (`v11_language_surfaces_spec_test.rs:963-972`); the violation depends on a different predicate
  (non-static view) of the argument than the `Box` rule itself.

## Dependencies

### Internal Dependencies
- The instance limits from the front-end-limits plan (`MAX_INSTANCE_DEPTH`, `instance_over_cap`,
  `MAX_INSTANCES`).
- The compiler stack thread (`compiler/src/stack.rs`) and its margin test
  (`front_end_limits_impl_test.rs:172-197`).
- `tools/perf/compile_time.py` (`make bench-compile`).

### External Dependencies
- None.

## Risks and Concerns

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| A fact changes a walk's leaf rule and silently changes emitted C | Med | High | Each fact reproduces its walk (AR-21); per-phase base/head emission diff on four profiles; unit pins comparing old and new answers on the corpus types |
| The drop-helper path rots because no existing program crosses the threshold | High | Med | The forced-helper switch and legs (AR-7, AR-22) |
| Uncapping the borrow predicates or the raw-pointer search changes owner lifetimes | Med | Med | Semantics reviewer; drop-order pins; ASan (AR-9, AR-10, AR-18) |
| Reordering extent resolution changes an accepted program's layout | Low | High | Only programs that hit #170 change; emission diff; ST cases for both orders |
| New W10004 warnings break a `-Werror`-style workflow | Low | Low | Warnings only; documented (AR-16, AR-25) |
| The engine's memory on very large programs | Low | Med | Facts per declaration plus instances reached, bounded by `MAX_INSTANCES`; `bench-compile` records peak RSS |
| The by-value graph misses a cycle through a type argument, or invents one through `Array<T>` or `raw` | Med | High | Substitution-aware edges from a "holds parameter i by value" fact (03-02); ST-62..ST-65 |
| A summary changes which overlay or `Box` violation a diagnostic names | Med | Med | Witnesses extracted at report time from the concrete type in today's order (03-02); ST-71 and the witness pins |
