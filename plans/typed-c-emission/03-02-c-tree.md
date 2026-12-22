# The C tree and its printer: Typed C emission (G4)

> **Document**: 03-02-c-tree.md
> **Parent**: [Index](00-index.md)

## Overview

`compiler/cbackend/src/codegen/ctree/` holds the only code that turns structure into C text. It lives under `codegen` because the boundary scan accepts no other backend root before phase 7.

| Module | Owns |
|---|---|
| `ident` | `CIdent`, `CTypeName` and every constructor; replaces the spelling half of `names.rs` and `mangle_module`; the reserved-name tables stay in `names.rs` |
| `ty` | `CType` and `CDeclarator` |
| `expr` | `CExpr` |
| `stmt` | `CStmt` |
| `item` | `CItem` |
| `print` | text, escaping, `#line`, the bound |

## 1. Identifiers (RD-04 Must 1, 2)

`CIdent` has no public text constructor. Constructors name what is spelled: `source_local`, `member`, `generated`, `temp`, `label`, `user_symbol`, `instance_symbol`, `lambda`, `env`, `closure`, `hook`, `helper`, `runtime(&'static str)`, `ffi`. They keep today's sanitizing, escaping and collision suffixes. An `ffi` name is written as declared; the clash checks guard it (AR-19).

## 2. Nodes (AR-13)

- `CExpr`: name, integer (value and suffix), float, string, group, unary, binary, assignment, conditional, call, index, member (`.` or `->`), cast, `sizeof`, `offsetof`, compound literal, initializer list, comma.
- `CStmt`: an indent in columns and a kind: expression, declaration, `if` (block, inline-block and one-line forms), `while`, `do`, `for`, `switch` with cases, block, label, `goto`, `return`, `break`, `continue`, fallthrough comment, line node.
- `CItem`: typedef, forward typedef, struct, prototype, function, global, blank line, comment, line node, runtime text (`&'static str` from the shims only).
- `CDeclarator`: base, pointers, arrays and parameter lists around a name, with the spacing form its route uses.
- A `Group` is never added or removed by the printer.

## 3. Depth (AR-02)

Each node stores `1 + max(children)`. Types count. The printer reads the root's depth before it recurses:

`internal compiler error: C printer: nesting deeper than 65536 levels in <function>`

For an item outside a function the text ends in `in <item name>`. The channel is a panic: exit 101 and no C file, like the IR verifier. A debug build forces it with `CLORRAINE_FORCE_C_NESTING=1`; a release build ignores the variable. The check is switched on when the last bridge is gone, because `Verbatim` hides depth.

## 4. Strings and floats (AR-21)

Two escapers, both moved as they are: program literals (octal for bytes from 0x80, `\n`, `\r`, `\t`) and `#line` paths (`??` broken, UTF-8 kept, control bytes octal).

## 5. Lines (AR-17)

`LineNode::{Item(Span), Statement(Span), Close(Span), Runtime(&'static str)}`. The printer keeps one memory per body, reset at each function.

## 6. Equality (AR-15)

`same_c(a, b)` and `same_object(a, b)`; `peel` removes exactly what `target_object_text` strips. No node derives `PartialEq`.

## 7. Memory

A function is built, printed and dropped before the next. The suppressed walk builds into a sink that keeps nothing.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| Tree over the bound | fixed-text internal error, no C | AR-02 |
| Child binds looser than its parent without a `Group` | printed as is; debug-only failure from phase 8 | AR-20 |

## Testing Requirements
- ST-01 to ST-08 in [07](07-testing-strategy.md).
