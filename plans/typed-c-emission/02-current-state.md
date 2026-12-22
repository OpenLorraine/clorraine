# Current State: Typed C emission and `clc-ir` (G4)

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)
> **Discovery baseline**: `5c795872` on `develop` (after G3; compiler sources last changed in `69c92535`)
> **G4 baseline commit**: `2f7d21e5` since the fix of #356 (AR-47); `8e3204e1` before it, for the measurements too (compiler sources as at `69c92535`); fallback release cut `5c795872`

## Existing Implementation

### What Exists

- **Emitter**: `compiler/cbackend/src/codegen*`, 45 Rust files, about 15,700 lines, 622 `format!` and 17 `push_str`. Values, places and types return `String`; statements call `push(&str)` 624 times into one buffer.
- **Facade**: `compiler/front/src/backend.rs` with its exact record `backend/ALLOWLIST`. Rows still tagged `printer`: 4 views, 1 constructor, 12 methods, 18 functions, 49 raw items, 93 variants, 200 members.
- **IR and plans**: `compiler/front/src/ir*`. `BodyPlan`, `ActionPlan` and `ConcreteBody` have private fields filled by the planner; the verifier's tests change them through 13 `#[cfg(test)]` methods, and spec tests through public `#[doc(hidden)]` methods such as `forget_move`.
- **Proof tools**: `make emission-diff` (2,133 comparisons at G3's close), `make bench-compare`, `make bench-compile`.

### Where the emitter still reads front-end facts

| Fact | Used by | Resolver today |
|---|---|---|
| Module and item walk, `embedded`, declaration spans | `setup.rs`, `program/declarations.rs`, `program/init_functions.rs`, `init.rs` | — |
| Function and global types | `helpers.rs` (`resolve_in_module`), `setup.rs` (`record_global`) | folded, module-aware |
| `ffi` types, enum backings | `program/declarations.rs`, `function/calls.rs`, `setup.rs` | literal-only; ignores import aliases |
| Struct fields, instance fields, `volatile` flags | `program/declarations.rs`, `expr.rs`, `expr/calls.rs`, `function/{struct_store,array_fill}.rs` | type table, AST |
| Enum members and backing | `setup.rs` (first declaration wins); `ffi` prototypes (table, last wins) | constant folder, table |
| Names of callees and paths | `helpers.rs`, `expr/operators.rs`, `expr/calls.rs`, `program/bodies.rs` (`main`) | module, imports, then a unique match anywhere |
| Slice types in global initializers | `program/typedefs.rs` (`collect_init_slice_types`) | checked expression types; written type arguments through the literal-only resolver |
| Sizes | `function/entry.rs` (`W10004`), `program/constant_arrays.rs` | type table |
| Module initializer graphs | `program/init_functions.rs` | `initializer_functions`, a map apart from `functions` |
| Initialization order | `init.rs` | `init_graph::module_dependencies` |

### Text the emitter inspects

- `same text` decides ownership work at `arms.rs:63,179`, `array_arms.rs:73,91`, `function/array_store.rs:241`, `function/array_fill.rs:72`, `function.rs:96,194`, `function/statements.rs:238`, `function/take_moves.rs:113`. `function/queries.rs` peels `*(&(…))`, `&(…)` and `(…)` on some sides of some of these.
- `drop.rs:304` groups a base by its first character; `program/struct_units.rs:23` looks for a trailing `*`, which the contract type `struct Library *` also has.
- C type text decides casts at `calls.rs:135,160` and `program/bodies.rs:156,181`, and `E11101` at `setup.rs:240` and `names.rs:380-412`.
- Nameless declarators are printed with an empty name and trimmed (`types.rs:231-235`, `program/declarations.rs:81-83`, `program.rs:81`).
- The null spelling is compared at `helpers.rs:114` and `expr/operators.rs:312`; struct dependencies are matched by symbol text (`struct_units.rs`).

### Behavior the conversion must keep

- `emit_structured_body` (`control.rs:84-107`) walks each body twice and keeps `used_names` and the template counter between the walks, so names such as `__cl_elems_3` depend on both.
- Indentation is written per call site and does not follow nesting.
- Pointer spacing differs by route: `u8 *x`, `u8 * f(void)`, `T * *elems`.
- `#line`: statements skip a repeated line, items never do, and close lines use the span's last byte and leave the memory alone.
- After a backend `E11101` the emitter still runs to the end.

### Planning measurements

- **Tree depth** (each statement, expression and parenthesis is one node): `~` and `-` on unsigned values cost 5 nodes per source level, `i32 +`, `<<` and `switch` 4. At the parser's limit `~` on `u8` gives 5,109 nodes and builds under `-Wall -Wextra -Werror`. Returning `defer` bodies add up: six of 250 levels give 3,005.
- **Cycle**: `struct S { x: u8; f: func(S[][2]): u8; }` is accepted; its row typedef needs `S` complete while `S` needs the typedef's name.
- **Compilers** (preflight probes): the split slice typedef and the spelled zero values of [03-04](03-04-crate-split-and-switch.md) build under `-Wall -Wextra -Werror` on host GCC 12 and m68k GCC, and on vbcc. On hosted-amiga a comparison of a `BPTR` with `(void *)0` fails.
- **Order without a struct**: a slice of `func(i32[]): i32` is declared before `ClSlice_i32` and fails the C build.

## File-size verdicts

| Path | Lines | Verdict | Reason / AR |
|---|---:|---|---|
| `compiler/cbackend/src/codegen/expr.rs` | 750 | keep-whole (recorded) | rendering and the type resolver it calls; re-judged at the end of phase 4 |
| `compiler/front/src/ir.rs`, `ir/actions.rs`, `ir/actions/{moves,initializers}.rs` | 1,162 / 1,657 / 793 / 943 | keep-whole (current rows) | data moves to `clc-ir` as RD-04 requires; both halves are measured at the end of phase 7 |
| `compiler/front/src/ir/mono.rs` | 1,050 | keep-whole (recorded) | one instantiation record; only the records the backend reads move |
| `compiler/front/src/types/mod.rs` | 1,193 | keep-whole (recorded) | one type vocabulary; type-table helpers stay behind |
| `compiler/tests/backend_boundary/{audit,rules}.rs` | 1,840 / 941 | not judged | rewritten in phase 7 (AR-03); measured there |
| `compiler/tests/drop_boundary_spec_test.rs` | 1,776 | keep-whole (recorded) | judged again after its phase 7 rewrite |
| `compiler/front/src/own/call.rs`, `compiler/tests/concrete_instances_spec_test.rs` | 2,105 / 1,186 | not judged | a few lines change (hook callee names; one path) |

Every other touched file is under the size signal or has a current row in `codeops/file-size-decisions.md`.

## Gaps Identified

### Gap 1: The emitter resolves names, types and declarations
**Required:** it reads records (AC1). **Fix:** [03-01](03-01-ir-records.md), phase 2.

### Gap 2: C is text
**Required:** one tree, one printer, one identifier module (AC2, AC4). **Fix:** [03-02](03-02-c-tree.md), [03-03](03-03-conversion.md), phases 3–6.

### Gap 3: The boundary is a source scan
**Required:** `clc-cbackend` depends only on `clc-ir`. **Fix:** [03-04](03-04-crate-split-and-switch.md), phase 7.

### Gap 4: Declaration order, names and spellings that emit wrong or invalid C
**Required:** AC5 and the batch. **Fix:** [03-04](03-04-crate-split-and-switch.md) §4, phase 8.

## Dependencies

### Internal Dependencies
- G2 plans and verifier, G3 IR, the emission diff, the benchmark harness, `tools/gate/gate.py`.

### External Dependencies
- The pinned SDK image; for the close-out, FS-UAE and the licensed media.

## Risks and Concerns

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Byte identity holds on the corpus but not on a rare shape | Medium | High | fixture set, whose entries must compile (AR-25, AR-42); the 200 test suites also run at each gate |
| A comparison changes meaning and with it ownership work | Medium | High | AR-15 operations on printed text, mutation runs in phase 5, ASan and drop-helper legs |
| Wrong tree hidden by the text bridge | Medium | Medium | the converted-file rule (AR-14); the bound applies to the emitter only after the bridges are gone |
| The crate split breaks paths used by tests | Medium | Medium | re-export modules (AR-10); the vocabulary moves and builds alone before the IR moves |
| Compiler time or memory grows | Medium | Medium | four measurement points; functions are printed and dropped one at a time |
| Phase 5 is long | High | Medium | every module is its own verified step; the plan can pause after any phase |
