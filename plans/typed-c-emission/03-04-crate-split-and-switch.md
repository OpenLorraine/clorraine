# Crate split and switch: Typed C emission (G4)

> **Document**: 03-04-crate-split-and-switch.md
> **Parent**: [Index](00-index.md)

## 1. `clc-ir` (AR-10)

`compiler/ir`: std-only, no build script, no dependency, `forbid(unsafe_code)`, `doctest` as in `clc-front`, the same version and licence lines as the other members.

| `clc-ir` module | From | Stays in `clc-front` |
|---|---|---|
| `span`, `diag` with `registry`, `profile` | whole files | — |
| `ops`, `types` | phase 2 modules | `TypeTable`, facts, layout, type-table helpers |
| `graph` | `ir.rs` data, `ir/{place,global,control,origins}.rs` | `ir/modifies.rs` |
| `concrete` | `ConcreteBody`, `ConcreteProgram`, sites, site index | `prepare`, `Slots`, `Context` |
| `plan` | plan and recipe records, views | planner passes, recipe building |
| `decls` | records, resolutions, `Program`; `StructInstance`, `LiftedSpecialization`, `Instance` | `collect`, the rest of `mono.rs` |
| `build` | `Builder`, constructors, listing and mutation traits | — |

`ir/verify*` stays: it reads the type table and the ownership output. Initializer plan records keyed by AST address stay too; the backend reads only an initializer's `BodyPlan`.

Inherent methods must move with their type. `ConcreteBody::slots` becomes a free function in the front end.

## 2. Keeping the backend out of `build` (AR-12)

- `clc-ir` has the feature `build`, off by default; `clc-front` enables it.
- `make check` adds `cargo check -p clc-cbackend`, which resolves `clc-ir` without the feature.
- The boundary test bans the path `clc_ir::build` in `compiler/cbackend/src`.
- `ActionPlan::recipes`, `recipe_ids`, `BodyPlan::sites`, `conditional_sites`, `HelperKey` fields and `RecipeId::new` are reachable only through `build`.

## 3. What goes and what follows

- Deleted: `compiler/front/src/backend.rs`, `backend/ALLOWLIST`, the facade fixtures.
- Rewritten under the owner's approval (AR-03): the five spec-test files. The new boundary suites check four members, the backend's single dependency, no facade, `forbid(unsafe_code)`, no way around the crate, no drop-deciding predicate, no recipe listing or lookup by type, and no buildable lookup key.
- Updated in the same phase (AR-32): `tools/gate/gate.py` and its tests (`compiler/ir/src/*` gets the legs `compiler/front/src/ir*` has), `AGENTS.md`, `RELEASE.md` version list, `THIRD_PARTY_NOTICES.md`, `tools/assessment/`, the reviewer briefs that name moved paths, `requirements/README.md` glossary, source scans in `front_end_limits_impl_test.rs` and `move_authority_impl_test.rs`.

## 4. Switch changes

Each is one step with its own commit, its own emission diff against the previous step, and a size record (AR-27).

| # | Change | Closes | Allowed differences |
|---|---|---|---|
| S1 | Dependency order for type declarations (§5) | #125, #198 | programs whose C did not build |
| S2 | Structs named in an initializer or constant are declared; no instance is recorded, so `E10305` cannot appear | #178 | same |
| S3 | Zero values and literal types spelled from the type | #179, #181 | literals with a nested aggregate zero |
| S4 | A null of unknown type is `(void *)0` where the profile spells null as `0`; a dereferenced `Box` place casts to its element | #332, part of #114 | programs with these shapes |
| S5 | `??` broken in program literals | #346 | literals holding `??` |
| S6 | Resolution order: own function, own `ffi`, import (function or `ffi`), then unique elsewhere; enum values from the module's own or imported declaration; a function name as receiver | #238, #218, part of #148 | programs with these shapes |
| S7 | Compiler helper calls use `$cl_…` callees; the entry is the checked `main` | #348, #349 | programs that failed |
| S8 | A close line updates the line memory | #344 | `#line` lines only (`--ignore-line-directives` shows 0) |
| S9 | Precedence check on in debug builds, after its offenders are grouped | — | each offender listed |

A difference outside its row is a defect of the step.

## 5. Declaration order (AR-22)

Units: slice typedefs, struct definitions, closure structs. Edges:

- **complete**: a by-value member; the element of an array, including the row of a row slice.
- **named**: a pointer target; a parameter or result of a function-pointer type.

Forward struct typedefs already satisfy "named" for structs. For a slice, "named" needs its typedef first. Order is the stable one `order_struct_units` uses: the input order is today's, and a unit moves only when an edge requires it. Zero helpers follow their group as today.

When a slice is on a cycle, its typedef is split:

```c
typedef struct ClSlice_S__2 ClSlice_S__2;
struct ClS { u8 x; u8 (*f)(ClSlice_S__2); };
struct ClSlice_S__2 { ClS (*ptr)[2]; usize len; };
```

C allows the incomplete type in a function-pointer parameter.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| A fix breaks the 1% guard | rework or re-batch; only the owner waives | AR-28 |
| A further spec test fails | stop for a ruling | AR-03 |
| A by-value struct cycle | unreachable (`E10228`, `E10305`); order keeps input order as today | AR-22 |

## Testing Requirements
- ST-09 to ST-30 in [07](07-testing-strategy.md).
