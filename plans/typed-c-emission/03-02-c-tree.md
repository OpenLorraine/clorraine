# The C tree and its printer: Typed C emission (G4)

> **Document**: 03-02-c-tree.md
> **Parent**: [Index](00-index.md)

## Overview

`compiler/cbackend/src/codegen/ctree/` holds the only code that turns structure into C text. It lives under `codegen` because the boundary scan accepts no other backend root before phase 7. The module is public, so its spec test can build trees.

| Module | Owns |
|---|---|
| `ident` | `CIdent`, `CTypeName` and every constructor; replaces the spelling half of `names.rs`, `mangle_module` and the names `abi.rs` builds; the reserved-name tables stay in `names.rs` |
| `ty` | `CType` and `CDeclarator` |
| `expr` | `CExpr` |
| `stmt` | `CStmt` |
| `item` | `CItem` |
| `print` | text, escaping, `#line`, the bound |

Print entry points: `print::expr`, `print::ty`, `print::declarator`, `print::statements` and `print::item`, each from a node and the name of what it belongs to, to a `String`. The name is used only in the depth error.

## 1. Identifiers (RD-04 Must 1, 2)

`CIdent` has no public text constructor. Constructors name what is spelled: `source_local`, `member`, `generated`, `temp`, `label`, `user_symbol`, `instance_symbol`, `lambda`, `env`, `closure`, `hook`, `helper`, `runtime(&'static str)`, `ffi`. They keep today's sanitizing, escaping and collision suffixes. An `ffi` name is written as declared; the clash checks guard it (AR-19).

A contract type is modelled by its parts: `Library` is a pointer to `struct Library`, so a pointer to it prints `struct Library **` as today.

## 2. Nodes (AR-13)

- `CExpr`: name, integer (plain or unsigned), float, string, group, unary, binary, assignment, conditional, call, index, member (`.` or `->`), cast, `sizeof`, `offsetof`, compound literal, initializer list, comma.
- An initializer list carries its form: inline (`{0}`, `{ a, b }`) or rows of eight with trailing commas.
- `CStmt`: an indent in columns and a kind: expression, declaration (with an optional `static const`), `if` (block, inline-block and one-line forms), `while`, `do`, `for`, `switch` with cases, block, label, `goto`, `return`, `break`, `continue`, fallthrough comment, line node.
- `CItem`: typedef, forward typedef, struct, prototype, function, global, blank line, comment, line node, runtime text. Runtime text is a `&'static str` and is built only where `setup.rs` writes the shims; the fixed prelude is built from typedef, struct and function items.
- `CDeclarator`: base, pointers, arrays and parameter lists around an optional name, with the spacing form its route uses.
- An unnamed fixed array has two spacings: `i32 [3]` in a parameter and `i32[3]` in `sizeof`. A `for` header keeps the space after each semicolon; `for (;;)` is a form of its own. Only expressions, `goto`, `return` and `break` have a one-line form inside an `if`.
- A `Group` is never added or removed by the printer. A child that needs one and has none is printed as is (AR-20).

## 3. Depth (AR-02)

Each node stores `1 + max(children)`. Every `CExpr` and `CStmt` counts one level, groups and initializer lists included. Items, declarators, types, clauses of a `switch` and line nodes add none; the label of a clause counts as a child of the `switch`. The first statement of a function body is level 1. The printer reads the root's depth before it recurses:

`internal compiler error: C printer: nesting deeper than 65536 levels in <function>`

The name is the one given to the entry point: the function's C name, or the item's. The channel is a panic: exit 101 and no C file, like the IR verifier.

The public print entry points always check. The emitter calls an unchecked form while bridges remain, because `Verbatim` hides depth; the step that deletes the last bridge also deletes that form. From then on a debug build lowers the limit to 1 in the emitter's own print call with `CLORRAINE_FORCE_C_NESTING=1`; a release build ignores the variable.

## 4. Strings and floats (AR-21)

Two escapers, both moved as they are: program literals (`\n`, `\r`, `\t`; octal for other control bytes and from 0x7F) and `#line` paths (`??` broken, UTF-8 kept, control bytes octal).

## 5. Lines (AR-17)

`LineNode::{Item(Line), Statement(Line), Close(Line), Runtime(&'static str)}`, where `Line` holds a path and a line number. The emitter fills it from the IR span, a close line from the span's last byte; an empty span at offset 0 gives no close node. The printer therefore needs no source map, and its spec test does not depend on a type phase 7 removes. The printer keeps one memory per body, reset at each function.

## 6. Equality (AR-15)

`same_c(a, b)` is true when both print the same text. `same_object(a, b)` compares after peeling both texts exactly as `target_object_text` does. `names_object(arm, target)` compares the unpeeled arm with the peeled target. All three stay defined on printed text. No node derives `PartialEq`.

| Site | Operation |
|---|---|
| `arms.rs:63` | `same_c(arm, target)` or `names_object(arm, target)` |
| `arms.rs:179`, `array_arms.rs:73`, `array_store.rs:241`, `array_fill.rs:72`, `take_moves.rs:113` | `same_c` |
| `array_arms.rs:91`, `function.rs:96`, `function.rs:194`, `statements.rs:238` | `same_object` |
| C types: `calls.rs:135`, `program/bodies.rs:156,181` | `same_c` on types |
| Prototype clash: `setup.rs:240`, `names.rs:380-412`; `calls.rs:160` | the printed type, compared with the committed tables or `APTR` |

## 7. Memory

A function is built, printed and dropped before the next. The suppressed walk builds into a sink that keeps nothing.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| Tree over the bound | fixed-text internal error, no C | AR-02 |

## Testing Requirements
- ST-01 to ST-06, ST-08 and ST-34 in [07](07-testing-strategy.md).
