# IR records: Typed C emission (G4)

> **Document**: 03-01-ir-records.md
> **Parent**: [Index](00-index.md)

## Overview

Phase 2 removes every front-end lookup from the emitter. It runs inside today's three crates, so the later crate split only moves files.

## 1. Vocabulary (AR-10, AR-11)

- `ops`: `Mode`, `ScalarType`, `BinaryOp`, `UnaryOp`, `AssignOp`, `Radix`. `ast` and `token` re-export them.
- `types`: `Ty`, `TyKind`, `FuncParam`, `FuncTy`, `ClosureTy`, the keys, and every helper that takes neither `TypeTable` nor `Expr`; also `Graph` and `is_view_like`. These stay in the front end's own modules: `project_place_path`, `box_rule_violation`, `int_literal_value`, the instance caps and the layout code.

## 2. Declaration records (AR-06)

`ir::declarations::collect(loaded, sema, ownership, concrete) -> Declarations` runs once, after planning.

| Record | Content | Order and rule |
|---|---|---|
| `ModuleDecl` | name, `embedded`, declaration span | module-name order |
| `FunctionDecl` | module, name, type parameters, parameters (name, type, mode), return type, `exported`, `span`, `name_span` | prototypes by (module, name); bodies keep the prepared order |
| `StructDecl` | name, ordered type parameters, fields (name, declared type, `volatile`) | by name; field types may hold `Param`, never a silent `Unknown` |
| `EnumDecl` | name, `typedef_backing` (first declaration), `abi_backing` (table), members with folded values | by name; two backings until #148 is fixed |
| `GlobalDecl` | id, type, `volatile` | by (module, name) |
| `FfiDecl` | module, name, parameters, return type, `name_span` | module and item order; types as the literal-only resolver gives them, `Unknown` allowed |
| `handles`, `boxes`, `struct_instances`, `lifted` | as the facade lists them today | unchanged |
| `init_order` | module names | the order `init.rs` computes today |
| `initializer_slices` | slice element types per module | today's walk (AR-07) |
| `entry` | module, name, span, or none | today's lookup until the switch (AR-08) |

`ConcreteBody` gains `frame_bytes`, summed as `function/entry.rs` does now. `W10004` is still reported for declared functions and instances only.

A field query for an unknown struct or field is an internal error; today's fallbacks to `Unknown` are kept only where the front end can produce them, and each kept case has a comment and a test.

## 3. Resolutions (AR-05)

```rust
/// What each written name of one module's bodies stands for.
pub struct Resolutions {
    callees: BTreeMap<String, Callee>,
    values: BTreeMap<String, ValueName>,
}
/// The answers a call may use, in the order the emitter asks.
pub struct Callee {
    pub global: Option<GlobalId>,
    pub function: Option<FunctionId>,
    pub ffi: Option<FfiId>,
}
pub enum ValueName {
    Enum { name: String, value: Option<i128> },
    Function(FunctionId),
    Global { id: GlobalId, fields: Vec<String> },
    Unresolved,
}
```

- The collector visits every callee and path in the graphs, plan conditions and initializer bodies, and copies the search order of `resolve_function`, `ffi_callee_signature`, `func_global_binding`, `path` and `global_binding_path`.
- The emitter still asks its own locals, parameters and captures at the point it does today.
- A name with no entry stops with `internal compiler error: no resolution for '<name>' in module '<module>'`.

## 4. C names as identities (AR-09)

`ClosureForm`, `HookPlan`, `CallbackPlan` and the box allocation record carry the lambda site, instance key, hook id and element type. The graph's `cl_hookwrap_<n>` and `cl_hooktramp_<n>` callees become `$cl_hook…` names like the other synthetic callees.

## 5. Emitter input

```rust
pub struct Program<'a> {
    pub declarations: &'a Declarations,
    pub functions: &'a [Function],
    pub bodies: &'a ConcreteProgram,
    pub plan: PlanView<'a>,
    pub sources: &'a SourceMap,
}
pub fn emit(program: Program<'_>, profile: Profile, diagnostics: &mut Diagnostics) -> String;
```

Test support takes the same records; tests in the top crate plan and collect first.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| Name without an entry; unknown struct or field | internal error naming it, before any C is written | AR-05, AR-06 |
| `ffi` or generic-name clash | `E11101` as today, emission continues | AR-19 |

## Testing Requirements
- ST-32, ST-33 and the phase's implementation tests in [07](07-testing-strategy.md).
