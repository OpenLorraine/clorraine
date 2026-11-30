# Module initializers: Evaluation Order and Temporaries

> **Document**: 03-04-module-initializers.md
> **Parent**: [Index](00-index.md)

## Overview

Module-level initializers run in the generated `cl_init_<module>` functions, which the emitter
writes from its own walk because "a module initializer has no IR function body"
(`compiler/src/codegen/program.rs:1142-1143`). The user put all three rules in scope there (AR-5):
source order, a release of each initializer's module-init temporaries after its own store, and the
unsigned value-position update. Behaviour: ST-41..ST-45.

## Architecture

### Current Architecture
`emit_init_functions` (`codegen/program.rs:1141-1176`) emits each global's initializer in
`global_init_order` (`codegen/init.rs:69`) through `emit_global_init` (`program.rs:1227`). The walk
lowers each initializer with codegen's own `lower_global` (`:3794`), not through `own/`, and binds
owning call results to `__cl_itmpN` locals through `materialize_init_value` (`:2929`). Its owners
fall into two groups today:

- **Retained.** When the global's declared type stores view storage,
  `init_retain_owners = stores_view_storage(declared)` (`:1236-1241`; `stores_view_storage`,
  `:2855-2873`, covers `str`, `cstring`, `static str`, slices, arrays, and struct fields). Retained
  owners never join `init_owners` (`:2378-2383`, `:3668-3670`) and live for the whole program; a
  member projection of a fresh owned root frees its residual fields inline, right after the store
  (`retain_view_member_root`, `:1285-1291`; pinned by `def_zero_critical_spec_test.rs:474-499`).
- **Released at the end of init.** Every other owner joins `init_owners` and is released in
  reverse creation order once, at the end of the whole function (`:1167-1172`).

The walk already stores impure index, divisor, and cast operands at their position (`:2902-2925`)
and stores array and struct literal elements one by one in source order. Call arguments, the
callee, and binary operands are left in one C expression, whose order C leaves unspecified.
`init_operand_is_pure` (`:5228`) is the walk's purity test.

### Proposed Changes

**Order (AR-5, AR-9).** `materialize_init_value` classifies the operands of each construct the
walk leaves in one C expression (call arguments and callee, binary operands, index base and index)
with `classify_value`, a value-level variant of the 03-02 classifier that lives in codegen next to
`init_operand_is_pure`, and applies the shared `pin_positions` rule (re-exported from `own` as
`own.rs` already re-exports items, so `own/sequencing.rs` stays private). Classes for an IR value:
E — a call, a non-pure intrinsic, an update, a template; T — a run-time index, `/` or `%` per 03-02,
a float-to-integer conversion; S — a literal, a folded constant, or an `__cl_itmpN` local; R —
everything else, globals included (conservative: the code runs once). A pinned operand is bound to
a fresh `__cl_itmpN` local at its own position, in the guarded comma form inside a conditional
(the walk's existing `guard` parameter). An operand the walk already emits as its own statement in
source order needs no pin — a literal bound field by field (`struct_literal_needs_stores`,
`:3376`) or element by element, and the impure index, divisor, and cast operands it already
stores at their position (`:2902-2925`) — so their `__cl_itmpN` numbering is unchanged; a struct
literal emitted as one C compound literal still pins (C99 6.7.8p23 leaves its order unspecified).

**Per-initializer release (AR-5, AR-8).** Each initializer's owners fall into one of three
categories:

1. **Retained** (`init_retain_owners`): unchanged — retained for the program, residual fields freed
   inline after the store.
2. **View-carrying but not retained**: the global's type is lend-capable under the shared
   predicate of 03-03 but `stores_view_storage` is false. _(Corrected at execution by runtime
   AR-38: a module-level `let` must be duplicable, so `Array<str>` is rejected with `E11106`; the
   reachable types are `raw` pointers and duplicable structs or arrays that hold one, for example
   `let p: raw u8 = …;`.)_ Its owners keep today's release at the end of the init function, so a
   later initializer that reads the global still sees live storage.
3. **Everything else**: the owners the initializer created are released newest first right after
   that initializer's own store.

The function-end release loop then covers only category 2.

**Updates (AR-5, AR-10).** A value-position integer update in an initializer (`let b: i32 = a++;`)
renders through `update_fill_statements` / `update_fill_expression` (03-01) with an `__cl_itmpN`
local as its temporary.

## Implementation Details

### New Functions/Methods

```rust
// compiler/src/codegen/program.rs, next to `init_operand_is_pure`
/// The class of an initializer operand, from its lowered value.
fn classify_value(value: &Value) -> OperandClass;
```

The per-initializer owner list replaces the single `init_owners` drain inside
`emit_init_functions`; the names follow the code at execution (AR-14).

### Integration Points
- `emit_global_init` (`codegen/program.rs:1227`) and `materialize_init_value` (`:2929`).
- `OperandClass` and `pin_positions`, re-exported from `compiler/src/own.rs`.
- The lend-capable predicate in `compiler/src/borrow.rs` (03-03).
- `update_fill_*` from `codegen/updates.rs` (03-01).

## Code Examples

```c
static void cl_init_Probe_Main(void)
{
    i32 __cl_itmp0 = 0;
    Tok __cl_itmp1 = NULL;
    __cl_itmp0 = cl_Probe_Main_next();
    cl_Probe_Main_g = cl_Probe_Main_pair(__cl_itmp0, cl_Probe_Main_next());
    __cl_itmp1 = cl_Probe_Tok_tok(1);
    cl_Probe_Main_a = cl_Probe_Tok_idOf(__cl_itmp1);
    if (__cl_itmp1) { cl_Probe_Tok_dropTok(__cl_itmp1); }
    __cl_itmp1 = NULL;
    cl_Probe_Main_b = cl_Probe_Main_say(9);
}
```

Illustrative; the exact text is whatever the walk's renderers produce.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| A retained initializer (`init_retain_owners`) | unchanged: retained for the program | AR-5 |
| A view-carrying initializer that is not retained | owners keep the end-of-function release | AR-5, AR-8 |
| An operand the value classifier cannot decide | R (conservative) | AR-9 |
| A runtime fault in an initializer | no release (spec/05 §15) | AR-5 |

> **Traceability:** AR-5, AR-8, AR-9, AR-10, AR-14.

## Testing Requirements
- Spec: ST-41..ST-45 (07).
- Impl: the emitted init order and the three release categories; a literal stored element by
  element gets no pin. (The `module_initializer_integrity_impl_test.rs:1836` pin,
  `__cl_tmp0 = (i)++` inside the ordinary function `fromupdate`, changes with Phase 1's update
  rendering and is updated in task 1.3.1.)
- Immutable: `def_zero_critical_spec_test.rs:474-499` keeps passing unchanged (AR-21).
