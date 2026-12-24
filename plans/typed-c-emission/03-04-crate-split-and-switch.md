# Crate split and switch: Typed C emission (G4)

> **Document**: 03-04-crate-split-and-switch.md
> **Parent**: [Index](00-index.md)

## 1. `clc-ir` (AR-10)

`compiler/ir`: std-only, no build script, no dependency, no Cargo feature, `forbid(unsafe_code)`, `doctest` as in `clc-front`, the same version and licence lines as the other members.

The modules move in this order; each row uses only rows above it.

| `clc-ir` module | From | Stays in `clc-front` |
|---|---|---|
| `span`, `diag` with `registry`, `profile` | whole files | — |
| `ops`, `types` | phase 2 modules | `TypeTable`, facts, layout, type-table helpers |
| `graph` | `ir.rs` data, `ir/{place,global,control}.rs`, the data of `ir/origins.rs` with `ProgramPoint` | `ir/modifies.rs` |
| `concrete` | `ConcreteBody`, `ConcreteProgram`, sites, site index | `prepare`, `Slots`, `Context` |
| `plan` | plan and recipe records, views, and the initializer records (`InitializerPlan`, `Init*`, `Slot*`, `Occurrence`, `CallKind`) | planner passes, recipe building, the initializer walks |
| `decls` | records, resolutions, `Program`; `StructInstance`, `LiftedSpecialization`, `Instance` | `collect`, the rest of `mono.rs` |

The initializer records move because `ActionPlan` owns them and `PlanView` returns them. Their AST addresses are plain `usize` keys, so no AST type follows.

`ir/verify*` stays: it reads the type table and the ownership output.

Inherent methods must move with their type. `ConcreteBody::slots` becomes a free function in the front end.

## 2. Keeping the backend from building or listing plans (AR-12)

- `clc_ir::build` is a plain public module. It holds what the front end needs across the crate line: `Builder`, the access to a graph's origin records, constructors for `ConcreteBody`, `ConcreteProgram`, `BodyPlan` with its part types, `ParameterForms`, `ActionPlan` and `InitializerPlan`, `helper_key`, and `recipe_id`, which replaces `RecipeId::new`. It arrives with the types it builds. `HelperKey` keeps its public fields, which a spec test reads, and becomes `#[non_exhaustive]`, so no other crate can build one without `helper_key`.
- Methods keep their names and stay inherent, so spec tests outside AR-03 (`move_authority`, `ir_verifier`, `initializer_actions`) compile unchanged. The planner's `pub(crate)` setters, the verifier's `pub(crate)` readers (`part_ranges`, `part_regions`, `field_range_sites`, `unreached`, `bound`) and its `#[cfg(test)]` mutators become `#[doc(hidden)] pub`, as `forget_move` is today: a `cfg(test)` method does not exist for another crate.
- `PlanView` keeps its private field, and the backend receives only `PlanView`, `&BodyPlan` and `&ConcreteBody`. It can therefore neither list recipes nor change a plan.
- The boundary test rejects, in `compiler/cbackend/src`, the path `clc_ir::build` in every form the scanner knows (alias, group, nested `use`), and a use of `recipes`, `recipe_ids` or a mutator, called as a method or as `Type::method`.

## 3. What goes and what follows

- Deleted: `compiler/front/src/backend.rs`, `backend/ALLOWLIST`, the facade fixtures.
- Changed under the owner's approval (AR-03): `backend_boundary_spec_test.rs` and `drop_boundary_spec_test.rs` are rewritten; three files get a path-only edit. The new boundary suites check four members, the backend's single dependency, no facade, `forbid(unsafe_code)`, no way around the crate, no drop-deciding predicate, no recipe listing or lookup by type, no buildable lookup key, and the pinned readers and receivers of helper keys and recipe types.
- `drop_boundary_spec_test.rs` changes twice. Phase 5 teaches its "spelled C" rule the exact names `CExpr`, `CIdent` and their `Option` forms, with a control that a `bool` or aliased result still counts as handing on a key.
- Updated in the same phase (AR-32): `tools/gate/gate.py` and its tests (`compiler/ir/src/*` gets the legs `compiler/front/src/ir*` has; `compiler/ir/src/profile*` and `decls*` also get `corpus-amiga` and `differential`), `AGENTS.md`, `RELEASE.md` version list, `tools/assessment/`, the agent briefs that name moved paths, `codeops/file-size-decisions.md`, `requirements/README.md` glossary, source scans in `front_end_limits_impl_test.rs` and `move_authority_impl_test.rs`, and the facade paths in `codegen_internals_impl_test.rs`, `concrete_actions_impl_test.rs` and `concrete_instances_impl_test.rs`.

## 4. Switch changes

Each is one step with its own commit and its own emission diff against the previous step, whose differing inputs are listed in `05-findings.md`. A step also records the size of one affected program that built before it (AR-27); S1, S2 and S8 have none.

| # | Change | Closes | Allowed differences |
|---|---|---|---|
| S1 | Dependency order for type declarations (§5) | #125, #198, order part of #353 | programs whose C did not build |
| S2 | Structs named only in an initializer or constant are declared (§6) | #178 | same |
| S3 | Zero values and literal types spelled from the type (§7) | #179 up to the limit, #181 | literals with a field §7 spells out; literals `T {}` of a type parameter |
| S4 | A null arm of a conditional is typed by the declared type of its destination (§8). | #332 | programs with these shapes |
| S5 | `??` broken in program literals | #346 | literals holding `??` |
| S6 | Callee order: own function, own `ffi`, import (function, then `ffi`), as `resolved_callee` in `own/call.rs`; then a unique function elsewhere, else a unique `ffi`, as today. The copies in `ir/concrete.rs`, `ir/modifies.rs` and `ir/verify/changes.rs` follow it | #238 | programs where two of these share a name |
| S7 | The hook wrapper, the trampoline path and the box allocation become `$cl_…` names that skip the lookup and that `ident` spells; the entry is the checked `main` | #349 | programs that declare a function of such a name; programs that failed |
| S8 | A close line clears the line memory | #344 | `#line` lines only (`--ignore-line-directives` shows 0) |

One change comes earlier, with task 6.2.2 (AR-44): an `ffi` function that returns a function pointer prints the valid prototype `LONG (*pick(void))(LONG)`, and so does one that takes a function pointer whose own type returns one: `void visit(LONG (*(*)(LONG (*)(LONG)))(LONG))`. Their programs never built. Pointers to rows and functions inside other types (#354, #356) were fixed before the conversion.

Two more came with the issues and findings the phase took along; each has its own commit, its comparison and its row in `05-findings.md`:

| Change | Closes | Allowed differences |
|---|---|---|
| The types of `ffi` prototypes: escaped names, and an enum that an import renames | #406, #407, #409 | programs whose C did not build |
| The branch of an `else if` takes the line of the inner `if` | RV-820 | `#line` lines only |

A difference outside its row is a defect of the step.

S8 clears the memory and does not store the closing line: generated cleanup follows a close line, so in `} foo();` the call still needs its own directive.

## 5. Declaration order (AR-22)

Units: slice typedefs, struct definitions, closure structs. Edges:

- **complete**: a by-value member; the element of a fixed array wherever the array is spelled, which includes a parameter or result of a function-pointer type, the row of a row slice, and a pointer to an array.
- **named**: any other pointer target, parameter or result; a plain slice element.

Forward struct typedefs already satisfy "named" for structs. For a slice, "named" needs its typedef first. Order is the stable one `order_struct_units` uses: the input order is today's, and a unit moves only when an edge requires it. A zero helper that moves follows its own definition; the others keep their group.

Every slice in a cycle is split. Its forward typedef goes with the struct forward typedefs:

```c
typedef struct ClSlice_arr2_S ClSlice_arr2_S;
struct ClS { u8 x; u8 (*f)(ClSlice_arr2_S); };
struct ClSlice_arr2_S { ClS (*ptr)[2]; usize len; };
```

C allows the incomplete type in a function-pointer parameter. Host GCC, m68k GCC and vbcc accept this form.

A cycle of complete edges only, with or without a slice, has no valid order: `struct S { x: u8; f: func(S[2]): u8; }`, or a generic struct that holds a row slice of its user by value. It keeps the input order, fails the C build as today, and is documented (#353).

## 6. Structs named only in constants and initializers (S2)

The collector adds to `Declarations`, never to the instance record, so no diagnostic changes. It declares the named instance, every instance reachable from it over complete edges, and every instance a slice typedef needs complete, when a declared field names that slice. Every other instance it names gets a forward typedef only.

Complete edges can grow without end in accepted source (`struct L<T> { v: T; f: func(L<L<T>>[2]): u8; }`). The same bounds stop both parts of the walk. When the walk from one constant or initializer passes `instance_over_cap` or `MAX_INSTANCES`, it adds nothing for it: the C fails as today, and the limitation row for #178 is narrowed to this case.

## 7. Zero values (S3, AR-23)

Strict C rejects some nested `{0}`: `-Wmissing-braces` when the first member of the field's type is itself an aggregate, and `-Wmissing-field-initializers` when it is a float and members follow. The rule reads the C type:

| Field type | Text |
|---|---|
| scalar, enum, pointer, handle, `Box`, function pointer | its own zero, unchanged |
| array of any type in the first row; `static str`; struct whose first member is an integer or a pointer, or whose only member is a float | `{0}` (unchanged) |
| array of arrays, structs or views: `u8[8][3]` | one element, spelled by this table: `{{0}}` |
| struct whose first member is an array, a struct or a `static str`: `struct B { a: A; b: A; }` | every member, spelled by this table: `{ {0}, {0} }` |
| struct whose first member is a float, with more members: `struct P { x: f32; y: f32; }` | every member: `{0, 0}` |

The preflight compiled this rule under the strict flags for 400 generated struct types with host GCC and m68k GCC, and for 193 of them small enough for its stack with vbcc.

A literal is spelled out up to 256 nodes, where a node is one printed zero or one brace list. Over that, all its fields keep `{0}`: a 24-level diamond has 16.7 million leaves, and accepted programs with a 10-second limit hold such a literal. The count stops at the limit, so counting is bounded too. The limitation row for #179 is narrowed to these literals.

A literal `T {}` in a generic body takes its type from the active substitution of `T`: for a struct, its literal spelled by this section; `0` for a scalar, an enum and a handle that is an integer; the profile's null for a pointer, handle, box or function pointer; the zero helper for a view. A fixed array (`make<i32[3]>()`, accepted today) has no expression form in C, so its store and its return write the zero through the existing fill.

Hoisted locals keep `{0}`, which every compiler accepts at the top level.

## 8. Null arms of a conditional (S4, AR-41)

Where the profile spells null as `0`, `(c ? 0 : 0)` has the type `int`, which no pointer accepts. The arm takes its text from the **declared** type of the destination:

| Destination | Declared type from |
|---|---|
| a local of the null shape | the local, which is `void *` |
| a returned value | the function's return type |
| a struct-literal field, in the expression form and in the field-by-field form | the struct's field, not the value stored: the field-by-field form has only the value's type today |
| an argument of a user function, a func value or a closure | the parameter |

If that type is a pointer in C on the profile, the arm is `(void *)0`, or today's typed zero for `raw` and `cstring`; this includes `Box<T>?` and every handle that is a pointer. `BPTR` is an integer on the two hosted-amiga profiles, where the arm stays `0`, and a pointer on freestanding. `ffi` arguments, comparisons, empty states and a null outside a conditional do not change.

The preflight applied this text to the emitted C of nine programs on up to three Amiga profiles with m68k GCC: every program that fails today builds, and every program that builds today keeps its C.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| A fix breaks the 1% guard | rework or re-batch; only the owner waives | AR-28 |
| A further spec test fails | stop for a ruling | AR-03 |
| A by-value struct cycle | unreachable (`E10228`, `E10305`); order keeps input order as today | AR-22 |

## Testing Requirements
- ST-09 to ST-15, ST-19 to ST-30, ST-37 to ST-40, ST-43 and ST-44 in [07](07-testing-strategy.md).
