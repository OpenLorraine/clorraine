# Nesting limits: Front-end limits and checks

> **Document**: 03-01-nesting-limits.md
> **Parent**: [Index](00-index.md)

## Overview

Closes ASM-WS1-004 (#62): no source nesting crashes `clc`, `clorraine`, or `clorraine-lsp`
(FR-1..FR-4). Two parts: the parser bounds nesting while it descends (AR-8, AR-9, AR-10, AR-11),
and every binary runs the pipeline on a thread whose stack holds the bounded depth with a 4x
margin (AR-12).

## Architecture

### Current
Recursive descent with no counter (`parse/{expr,stmt,types}.rs`); later stages recurse over the
tree; the main thread's default stack (8 MB Linux, 1 MB Windows) sets the crash point (02 §Gap 1).

### Proposed
1. **Parser nesting counter** (`compiler/src/parse/mod.rs`, `Parser`). Per AR-23:
   - `nesting: u32` rises by one on each recursive descent into an expression, statement, block,
     or initializer element, and by one for each additional element of an operator chain or
     `else if` chain; it falls when that construct's parse returns. At every point it is at least
     the depth of the tree node being built, so no later stage recurses deeper than the counter
     reached.
   - `type_nesting: u32` rises by one on each nested type (generic argument list, array element,
     `raw`, nullable, `func` parameter or result) and falls on return (AR-10).
   - The template-placeholder sub-parser (`parse/expr.rs:562-573`) starts from the enclosing
     parser's counters, so a placeholder cannot reset the bound.
2. **The limits** (`parse/mod.rs` constants): `MAX_NESTING = 1024` (AR-9), `MAX_TYPE_NESTING = 64`
   (AR-10).
3. **Crossing the limit** (AR-11, AR-22): the first crossing reports one E20009 at the crossing
   token and sets `too_deep`. The parser then stops descending: the construct being parsed
   becomes `ExprKind::Error` / the statement `Error` node, and the parser skips to the end of the
   file without building further nodes. The returned tree is therefore bounded. The compiler drops
   the file (its error count rose, `analysis.rs:210`); the LSP's partial parse keeps the truncated
   tree. Because every route builds a `Parser` (`analysis.rs:209,254`), `clc`, `--parse-only`,
   `clorraine --doc`, the standard-library loads, the LSP partial parse, and the LSP workspace
   index all share the bound.
4. **Large-stack thread** (AR-12, AR-24): a helper `run_on_compiler_stack(f)` in a new
   `compiler/src/stack.rs` spawns one thread with `COMPILER_STACK_BYTES`, runs `f`, joins it, and
   returns its result. A panic in `f` is re-raised on the calling thread with its original payload,
   so the message and exit status 101 are unchanged; a failed spawn prints
   `error: cannot start the compiler thread: <reason>` to stderr and exits with status 1. Callers:
   `driver::run` (`clc`), the `clorraine` CLI entry (`clorraine_main.rs`, so `build`, `run`, `emit`,
   `--doc` share it), and the LSP stdio loop (`lsp_main.rs` → the whole handler loop; the reader
   thread at `server.rs:59` is unchanged).
5. **Stack size** (AR-12): `COMPILER_STACK_BYTES` = the largest stack, measured per construct
   (calls, operator chain, parentheses, blocks, `else if`, struct/array literals, written types at
   64) at the limit on the Linux **debug** build and the Windows **release** build, times 4,
   rounded up to a power of two MiB. The measurement and its numbers are recorded in this
   document's §Measured stack (task 1.2.4) before the constant is set.

## Implementation Details

### New items
- `compiler/src/parse/mod.rs`: `const MAX_NESTING: u32 = 1024;`,
  `const MAX_TYPE_NESTING: u32 = 64;`, fields `nesting`, `type_nesting`, `too_deep`; helpers
  `enter_nesting(&mut self, span) -> bool` / `leave_nesting(&mut self)` and the type twins.
- `compiler/src/stack.rs`: `pub const COMPILER_STACK_BYTES: usize`;
  `pub fn run_on_compiler_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T`.
- `spec/14-diagnostics.md` §12: row E20009 (AR-11 text); `compiler/tests/compile_fail_spec_test.rs`
  `ASSERTED_CODES` gains `"E20009"`; golden `spec/tests/compile-fail/E20009_nesting_too_deep.clo`
  (1,100 nested parentheses).

### Integration points
- `--explain E20009` reads the spec registry (`diag/registry.rs`), so no separate table.
- `--diagnostics=json` renders any coded diagnostic.
- The fuzzer generates no deep nesting; no seed changes.

## Error Handling

| Error case | Handling | AR |
|---|---|---|
| Nesting reaches 1,025 (or a type 65) | one E20009 at the crossing token; the rest of the file is skipped; the file is dropped (compiler) or kept truncated (LSP) | AR-9, AR-10, AR-11, AR-22 |
| Two deep sites in one file | one E20009 (the first) | AR-11 |
| Deep nesting inside a template placeholder | counted with the enclosing nesting; same E20009 | AR-23 |
| The compiler thread cannot start | `error: cannot start the compiler thread: <reason>`, exit 1 | AR-24 |
| A panic in the compiler thread | re-raised with its payload; message and exit 101 unchanged | AR-12, AR-24 |
| Emitted C nested deeper than vbcc's 128 blocks | out of scope; known-limitations row citing #50 | AR-19 |

## Measured stack

_(filled by task 1.2.4: per-construct minimum stack at the limit, Linux debug and Windows release,
the maximum, and the chosen `COMPILER_STACK_BYTES`)_

## Testing Requirements
ST-1..ST-14 in [07](07-testing-strategy.md); impl pins for the counter placement, the
sub-parser inheritance, and the thread helper.
