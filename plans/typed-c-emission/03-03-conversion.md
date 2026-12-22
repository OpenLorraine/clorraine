# Converting the emitter: Typed C emission (G4)

> **Document**: 03-03-conversion.md
> **Parent**: [Index](00-index.md)

## Overview

Phases 4 to 6 replace `String` results by tree nodes, one module at a time. Every step leaves the emitted C byte-identical to the G4 baseline.

## 1. Bridges (AR-14)

- **Text → tree**: `CExpr::Verbatim(String)` and `CStmt::Verbatim(String)`, for text from an unconverted callee.
- **Tree → text**: `bridge_text` for an expression, a type or declarator, and an identifier, for an unconverted caller.

Conversion runs bottom-up, so the number of bridge uses rises before it falls. The rule is therefore by file. A fixture lists the converted files and only grows; a file joins it at its last step in §2. An implementation test checks at every step that `bridge_text` appears only in files not on the list and `Verbatim` only in files on it. A converted function that still has unconverted callers keeps a text entry point beside its tree form, which wraps the text in `Verbatim` itself. Phase 6 deletes the bridges and these entry points.

## 2. Order

| Phase | Step | Files under `codegen/` |
|---|---|---|
| 4 | statement sink, line nodes, bridges | `helpers.rs`, `codegen.rs`, `setup.rs`, `checks.rs`, `cleanup.rs` (their `push` and `#line` paths only) |
| 4 | names, symbols and types | `types.rs`, `names.rs`, `helpers.rs`, `codegen.rs`, `../abi.rs` |
| 4 | literals, updates, checks | `render.rs`, `updates.rs`, `checks.rs`, `expr/constants.rs` |
| 4 | the expression cycle, entry by entry | `expr.rs`, `expr/operators.rs`, `function/views.rs`, `calls.rs`, `expr/calls.rs` |
| 5 | releases | `drop.rs` |
| 5 | arms and targets | `arms.rs`, `array_arms.rs`, `function/{array_target,queries}.rs` |
| 5 | stores | `function/{assign,conditional_move,take_moves,struct_store}.rs` |
| 5 | array stores | `function/{array_store,array_fill,zero_fill}.rs` |
| 5 | statements | `function.rs`, `function/{statements,calls}.rs` |
| 5 | cleanup, then control flow | `cleanup.rs`, `cleanup/returns.rs`, `control.rs` |
| 6 | bodies | `function/entry.rs`, `program/{init_functions,constant_arrays}.rs` |
| 6 | declarations | `program/{typedefs,struct_units,declarations}.rs` |
| 6 | helpers, hooks, entry, driver | `program.rs`, `program/bodies.rs`, `setup.rs`, `test_support.rs` |

The sink comes first. Statement emitters return nothing: they append through `push`, blocks span modules, and `#line` skips a repeated line at emission time. The first step replaces `out` and `push` by a sink of nodes, with a nested form and a discarding form for the first walk. An unconverted `push` adds a `CStmt::Verbatim` line; the wrapping happens inside `ctree`. Both line-directive helpers add line nodes, so one memory owns every directive from that step on.

Files that only query (`plan.rs`, `init.rs`, `function/unread.rs`, `program/init_helpers.rs`) change only their inputs in phase 2.

## 3. Rules for every step

1. The two walks stay (AR-16), and so does the flag that `cleanup/returns.rs` reads to tell them apart.
2. A text comparison becomes the operation listed for it in [03-02](03-02-c-tree.md) §6.
3. A text-shape test becomes a node test: `suffix_base` asks for a dereference or address node, the trailing-`*` test asks the declarator. On a `Verbatim` node it keeps today's text test until the bridges are gone.
4. Emitted-C pins do not change.
5. The step ends with `make emission-diff BASE=<G4 baseline commit>` at 0 differences, which includes the fixture set, and its own commit.

## 4. End state (RD-04 AC2)

`format!`, `write!`, `writeln!` and `push_str` appear in the non-test code of `clc-cbackend` only in `ctree/print.rs`, `ctree/ident.rs`, and these uses, which the source test lists by function:

| Site | Text |
|---|---|
| `setup.rs`, `program/typedefs.rs` | `E11101` message |
| `function/entry.rs` | `W10004` message |
| `names.rs` (`spelled_type`) | the lookup key for the committed built-in table |
| `setup.rs` | joined shim text for the reserved-name scan; the runtime file name of a suffix piece |

A `panic!` that formats an internal error is allowed anywhere, because its text never reaches C.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| A step shows a difference | fix the step; never the baseline | AR-14 |
| A serious existing defect appears | file and hold; stop for the owner if it is memory safety or a silent miscompile | AR-29 |

## Testing Requirements
- ST-33 at every step; ST-31, ST-34 and ST-35 at the ends of their phases.
