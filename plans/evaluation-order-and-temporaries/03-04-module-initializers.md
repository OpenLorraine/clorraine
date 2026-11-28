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
`global_init_order`, binds owning call results to `__cl_itmpN` locals (`:3668-3683`) through
`materialize_init_value` (`:2929-3027`), and releases every init owner in reverse creation order
once, at the end of the whole function (`:1167-1172`). Operand order is whatever the C compiler
picks; `init_operand_is_pure` (`:5228`) is the walk's purity test.

### Proposed Changes

**Order (AR-5, AR-9).** `materialize_init_value` classifies the operands of each ordered construct
it walks (call arguments and callee, binary operands, index base and index, struct and array
literal operands) with a value-level variant of the 03-02 classifier, `classify_value` in
`own/sequencing.rs`, and applies the same `pin_positions` rule. Classes for an IR value: E — a call,
a non-pure intrinsic, an update, a template; T — a run-time index, `/` or `%` per 03-02, a
float-to-integer conversion; S — a literal, a folded constant, or an `__cl_itmpN` local; R —
everything else, globals included (conservative: the code runs once). A pinned operand is bound to
a fresh `__cl_itmpN` local at its own position, in the guarded comma form inside a conditional
(the walk's existing `guard` parameter).

**Per-initializer release (AR-5, AR-8).** The walk records the init owners each global's
initializer creates. After that initializer's own store, it releases them newest first, unless
the initializer is view-carrying — it stores into the global a value whose type may hold a view or
pointer (03-03 §View-carrying statements) — in which case its owners keep today's release at the end
of the init function. The function-end release loop then covers only those kept owners.

**Updates (AR-5, AR-10).** A value-position integer update in an initializer (`let b: i32 = a++;`)
renders through `update_fill_statements` / `update_fill_expression` (03-01) with an `__cl_itmpN`
local as its temporary.

## Implementation Details

### New Functions/Methods

```rust
// compiler/src/own/sequencing.rs
/// The class of an initializer operand, from its lowered value.
pub(crate) fn classify_value(value: &Value) -> OperandClass;
```

The per-initializer owner list replaces the single `init_owners` drain inside
`emit_init_functions`; the names follow the code at execution (AR-14).

### Integration Points
- `emit_global_init` and `materialize_init_value` (`codegen/program.rs:2902-3027`).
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
| A view-carrying initializer | owners keep the end-of-function release | AR-5, AR-8 |
| An operand the value classifier cannot decide | R (conservative) | AR-9 |
| A runtime fault in an initializer | no release (spec/05 §15) | AR-5 |

> **Traceability:** AR-5, AR-8, AR-9, AR-10, AR-14.

## Testing Requirements
- Spec: ST-41..ST-45 (07).
- Impl: the emitted init order and per-initializer release; the view-carrying initializer keeps
  the function-end release; `module_initializer_integrity_impl_test.rs:1836` pin updated.
