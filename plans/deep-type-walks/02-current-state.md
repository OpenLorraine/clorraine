# Current State: Deep type walks

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

All observations are at main 51ca42d8 (debug `clc`, SDK container or host), from the plan's own
probes and the coverage hunt (register §Coverage Map). Timings vary about ±2× on the shared host.

## Existing Implementation

### The walks

The compiler has 75 recursive functions over types. Most are linear walks over one written or
instance type and are bounded by the parser's 64-level written-type limit or the 96-level instance
limit (`types/mod.rs:838`); they are out of scope. The ones below follow **struct fields**, so their
depth is bounded only by the declaration graph. "Fan-out" means the walk visits a field type once
per path, so two fields of the same type double the work per level.

| Walk | File:line | Decides | Bound today | Past the bound | Memo |
|---|---|---|---|---|---|
| `TypeTable::duplicable_at` | `types/table.rs:485` | copy or move (~121 callers, incl. `needs_drop`, `copies_whole_value`, `codegen/types.rs:100` borrow-parameter ABI, `sema/call.rs:2245`) | depth 32 | **copyable** (unsafe) | none |
| `TypeTable::size_of_at` | `types/table.rs:556` | packed size, `sizeof`, W10004 | depth 32 | unknown (false E10224; W10004 silent) | none |
| `AbiLayout::size_at`, `struct_size`, `align_at` | `types/layout.rs:104,158,174` | ABI size/alignment for extents and `offsetof` | depth 32 | unknown | none; `struct_size` calls both per field |
| `Checker::overlay_reached` | `sema/mod.rs:1107` | E10207 by value | depth 32 | **no overlay** | none |
| `overlay_reached_type` | `types/mod.rs:1044` | overlay inside a `Box` element | depth 32, restarted per `Box` | **no overlay** | none |
| `box_rule_violation_at` | `types/mod.rs:965` | E10227/E10207/E10306 for `Box` (type stage and `own.rs:607,647`) | depth 32 | **no violation** | none |
| `embeds_by_value` | `sema/items.rs:441` | E10305 for a by-value cycle | depth 32 | **not embedded** | `(Ty, depth)`, per field |
| `can_hold_view_within`, `can_hold_pointer_within`, `lend_capable_within` | `borrow.rs:186,230,255` | borrow predicates | depth 32 | true (cautious) | `(Ty, depth)`, per query |
| `holds_raw_pointer` | `own/statement_owners.rs:401` | an operand carries a lend | depth **8** (`:508`) | true (cautious) | none; args and fields |
| `may_carry_view` | `own/lower.rs:4898` | a type carries a view | **none** | — | none |
| `has_owned_viewable_storage`, `may_view_from_storage` | `own/call_check.rs:1581,1600` | frame owners, view sources | **none** | — | none |
| `type_holds_handle_in`, `type_viewable_in`, `type_reaches_storage_in` | `codegen/function.rs:1842,1918,1968` | store order and aliasing (#162) | visiting `Vec` (revisit → false) | — | none; args **and** fields |
| `stores_view_storage` | `codegen/program.rs:2921` | a global keeps owners alive | **none** (declared, unsubstituted fields) | — | none |
| `emits_drop`, `emit_drop_expr` family, `drop_expr_text` family | `codegen/drop.rs:254,32-122,149-243` | drop decisions and inline drop text | **none** | — | none; calls `needs_drop` per level |

`needs_drop` (`codegen/drop.rs:283`) duplicates `owns_drop` (`own.rs:1991`). The ownership stage
and the emitter run only on a program the type stage accepted (`analysis.rs:153-161`).

### The type table build

`TypeTable::build` (`types/table.rs:168`) inserts empty struct entries first (`:183`), resolves field
types against the half-built table (`:241`), then `resolve_constant_extents` (`:322`) folds `sizeof`
through `ConstFolder::for_extents` (`consts/mod.rs:656-657`) and rewrites fields afterwards
(`:382-386`). One table serves the host and the target layouts (`:1125-1130`); `AbiLayout` is
`Copy` and stateless (`layout.rs:25`). An enum's backing is stored unvalidated (`:256-260`).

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
- `struct L<T> { v: T; next: Box<L<L<T>>>?; }`, alone or with `func f(take w: L<i32>)`, hangs; the
  by-value form hangs instead of reporting E10305.

### Gap 4: sizes depend on declaration order (#170)
- `struct A { buf: u8[sizeof(B)]; } struct B { x: u32; c: u8[sizeof(C)]; } struct C { a: u32; b: u32; }`
  emits `u8 buf[4]` while `sizeof(B)` is 12.
- Reverse-order chains emit `u8 z[0]` (rc 0) and fold `sizeof(A)` to 0.

### Gap 5: missing diagnostics
- A by-value cycle reports E10305 "instantiation … beyond the limit" once per member, a code the
  spec gives only to instantiation recursion (`spec/14-diagnostics.md:124`); spec 07 §10 forbids
  it without a code.
- A type over the target's address space folds silently (`u8 x[2]` from an 8 GiB fold).
- An enum backing cycle is stopped only by the cutoff.
- W10004 is silent for deep types.

### Gap 6: drop code size
- Inline drops grow with the number of owned leaves at every site: exponential for diamonds,
  quadratic for long chains (chain 4,000: 49 MB for one site; `gcc -O2` over 300 s; lines past
  C99's 4,095-character minimum at about 1,000 levels), per element for nested fixed arrays.
- Once #161 is fixed, deep chains get drops for the first time, so this becomes reachable from every
  deep owned type.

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
