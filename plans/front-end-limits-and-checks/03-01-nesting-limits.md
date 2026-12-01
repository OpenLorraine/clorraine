# Nesting limits: Front-end limits and checks

> **Document**: 03-01-nesting-limits.md
> **Parent**: [Index](00-index.md)

## Overview

Closes ASM-WS1-004 (#62): no source nesting crashes `clc`, `clorraine`, or `clorraine-lsp`
(FR-1..FR-4). Three parts:
- the parser bounds both its own recursion and the height of every tree it builds (AR-8, AR-9,
  AR-10, AR-11);
- speculative parsing never re-parses a nested construct more than once (preflight PF-002);
- every binary runs the pipeline on a thread whose stack holds the bounded depth with a 4x margin
  (AR-12).

## Architecture

### Current
Recursive descent with no counter (`parse/{expr,stmt,types}.rs`). Later stages recurse over the
tree, and the main thread's default stack (8 MB Linux, 1 MB Windows) sets the crash point
(02 §Gap 1). The precedence loop (`parse/expr.rs:74-94`) and the postfix loop (`:158-206`) build
left-nested trees without recursing, so a tree can be far deeper than the parser's own recursion.
`speculate()` (`parse/mod.rs:286-303`) lets a failed attempt run to its end and then re-parses the
same text. That makes nested `[` (lambda attempts, `expr.rs:598-612`) and `x < y[…]` (type-argument
attempts, `types.rs:239-247`, plus the caller's rewind at `expr.rs:422`) exponential.

### Proposed

1. **Unit of nesting** (AR-9; preflight PF-004). One unit is one level of source nesting, and every
   construct counts once:
   - a parenthesized expression is one level on top of its inner expression (the parser adds the
     level itself, because parentheses leave no node);
   - each argument, index, element, field initializer, operand, and `?:` arm is one level below the
     node that holds it;
   - each element of a left-associated operator chain, and each element of a postfix chain (call,
     index, member, `++`/`--`), is one level on top of its left operand;
   - a statement and the block it introduces count one level together, so `{ { … } }` costs one per
     brace pair;
   - each `else if` arm is one level on top of the next arm.

   The function body block is level 1. `MAX_NESTING = 1024`.

   Written types have their own unit and limit (AR-10). The outermost type is level 1, and each type
   argument, array element, `raw` target, and function parameter or result is one level deeper. So
   `W<…<i32>…>` with 63 `W` is 64 levels. `MAX_TYPE_NESTING = 64`.
2. **Height bound** (preflight PF-001; refines AR-23). Every expression, statement, and block the
   parser builds carries a height in the unit above, kept alongside the node inside the parser (no
   new AST field): a leaf is 1, any other node is 1 + the greatest height of its children. A node
   whose height would pass `MAX_NESTING` is not built. Instead the parser reports E20009 at the token
   that completes it (step 4). Every tree the parser returns therefore has height at most 1,024,
   which bounds every later stage's recursion, including the drop of the tree.
3. **Descent bound** (preflight PF-003). A height is known only after the subtree exists, so a
   second counter `depth` bounds the parser's own recursion on the way down. It rises by one at each
   point where the parser starts a child one level below its parent:
   - a parenthesized, bracketed, braced, or argument sub-expression;
   - the operand of a prefix operator or `unsafe`;
   - the arms of `?:` and the right side of an assignment;
   - a statement body or block, and the next `else if` arm;
   - a type level.

   It falls when that child returns. Every recursion cycle in the parser passes through such a point
   (`parse_assignment`, `parse_conditional`, `parse_unary` with every primary, statements, blocks,
   `parse_if`, `parse_type`), and an implementation pin proves it per construct. Because a descent
   point is also a level of height, `depth` never passes the height of the tree being built, and the
   two bounds agree on the limit. Pass-through calls in the precedence chain do not count.

   Type levels count toward `depth` too. The separate `type_depth` counter (limit 64) is saved and
   reset to zero at an expression boundary inside a type (an array extent), so interleaved types and
   expressions stay bounded by `MAX_NESTING` overall.
4. **Crossing the limit** (AR-11, AR-22; preflight PF-005). The first crossing reports one E20009 at
   the crossing token and sets `too_deep`. A crossing can come from `depth`, from a node's height, or
   from a type level. It is definitive even inside a speculative parse: E20009 is pushed directly
   (bypassing the speculation suppression in `report()`), and that speculation fails.

   After `too_deep` the parser builds nothing more:
   - every parse function returns at once (`ExprKind::Error`, `TypeKind::Error`, or `None` from
     `parse_statement`, which already returns `Option<Stmt>`; there is no statement `Error` node);
   - the cursor moves to the end of the file;
   - `report()` drops every later parser diagnostic for that file, so the unwinding closers add no
     E20000.

   The template-placeholder sub-parser (`parse/expr.rs:558-595`) starts from the enclosing parser's
   counters and hands its `too_deep` and its E20009 back to the enclosing parser, which then stops
   too. That is one E20009 per file.

   The compiler drops the file, because its error count rose (`analysis.rs:210`). The LSP's partial
   parse keeps the truncated tree. Every route builds a `Parser` (`analysis.rs:209`, `:254`), so
   `clc`, `--parse-only`, `clorraine --doc`, the standard-library loads, the LSP partial parse, and
   the LSP workspace index all share the bound.
5. **Speculation runs once per site** (preflight PF-002). A failed speculative attempt is recorded
   by its start position, its kind (lambda or type arguments), and the parser state it reads
   (`angle_depth`, `pending_gt`). A recorded failure is not attempted again. (Execution note: the
   key holds `angle_depth > 0`, not the depth itself. An attempt reads the depth only through the
   `>= 2` test at its own list's close, so all starting depths of 1 or more behave alike; keying on
   the exact depth repeated equivalent attempts at every enclosing depth and left ST-57 cubic,
   about 38 s at 400 levels in debug.) A type-argument list that
   closes but is rewound by its caller (`parse/expr.rs:422`, where `<` was a comparison after all) is
   recorded as a failure too. While an attempt has already failed (`speculation > 0 &&
   speculation_failed`), the descent check stops descending, so the attempt ends early. Each site is
   then attempted at most once, and parse time stays polynomial in the nesting depth (ST-56, ST-57).
6. **Large-stack thread** (AR-12, AR-24; preflight PF-019). `compiler/src/stack.rs` has two functions:
   - `spawn_with_stack(bytes, f) -> io::Result<T>` spawns one thread named `main` with that stack
     size, runs `f`, joins it, and returns its result. It re-raises a panic in `f` on the calling
     thread with `std::panic::resume_unwind`. Because the thread is named `main`, the hook's message
     (`thread 'main' panicked at …`) and exit status 101 are unchanged.
   - `run_on_compiler_stack(f) -> T` calls `spawn_with_stack(COMPILER_STACK_BYTES, f)`. If the spawn
     fails it prints `error: cannot start the compiler thread: <reason>` to stderr and exits with
     status 1.

   The callers are the three binary entry points only:
   - `main.rs` around `driver::run`;
   - `clorraine_main.rs` around `clorraine::run`, so `build`, `run`, `emit`, and `--doc` share it;
   - `lsp_main.rs` around `lsp::run_stdio`, covering the whole handler loop; the reader thread at
     `lsp/server.rs:59` is unchanged.

   `driver::run` and `clorraine::run` are not wrapped. So `clorraine build`, which calls
   `driver::run` in process (`clorraine/build.rs:81`), runs one compiler thread, not two, and
   in-process test callers keep their own thread.
7. **Stack size** (AR-12; preflight PF-017). `COMPILER_STACK_BYTES` is the largest stack any
   construct needs at the limit (the worst per-level cost × 1,024), times 4, rounded up to a power of
   two MiB. It is measured before the helper exists, on the build that has the parser bounds (task
   1.2.3):
   - **Linux debug:** for each construct at exactly the limit, the smallest `ulimit -s` that passes,
     found by binary search on the main thread. The constructs are calls, a `+` chain, parentheses,
     blocks, `else if`, struct and array literals, prefix and postfix chains, `?:`, a call result's
     field (`f(…).v`), and written types at 64 levels. Also measured: the LSP walkers
     (`lsp/symbols.rs`, `lsp/source_references.rs`) on the same inputs, and dropping a tree at the
     maximum height.
   - **Windows release:** the per-level cost from the depth at which the release `make dist` `clc`
     overflows its fixed main-thread stack (the reserve shown by `objdump -p`). If a construct does not
     overflow at 1,024, its cost is recorded as below reserve ÷ 1,024 and that bound is used.

   Any instrumentation used to measure is temporary and is not committed. The result is recorded in
   §Measured stack before the constant is set. Base-build probes suggest the worst construct,
   `f(…).v`, costs about 149 KB per level in debug, which gives 1 GiB. The stack is reserved, not
   committed.

   A unit test proves the margin: it runs the worst constructs at the limit through the full
   `driver::run` pipeline, through emitted C, in process with
   `spawn_with_stack(COMPILER_STACK_BYTES / 4, …)`. The head `make dist` release
   `clc` runs the ST-1..ST-6 inputs on the Windows test host at full stack.

## Implementation Details

### New items
- `compiler/src/parse/mod.rs`:
  - constants `MAX_NESTING: u32 = 1024` and `MAX_TYPE_NESTING: u32 = 64`;
  - fields `depth`, `type_depth`, `too_deep`, and the failed-speculation memo;
  - helpers to enter and leave a level, to compute a node's height, and to report a crossing.
- `compiler/src/stack.rs`:
  - `pub const COMPILER_STACK_BYTES: usize`;
  - `pub fn spawn_with_stack<T: Send + 'static>(bytes: usize, f: impl FnOnce() -> T + Send + 'static) -> std::io::Result<T>`;
  - `pub fn run_on_compiler_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T`.
- Spec text:
  - `spec/14-diagnostics.md` §12: row E20009 (AR-11 text);
  - `spec/01-lexical.md` §12: the chapter's code table gains E20009.
- Registry consumers:
  - `compiler/tests/compile_fail_spec_test.rs` `ASSERTED_CODES` gains `"E20009"`;
  - the golden `spec/tests/compile-fail/E20009_nesting_too_deep.clo` (1,100 nested parentheses
    inside `main`);
  - `compiler/tests/stage_spec_test.rs` `UNACCEPTABLE_CODES` (`:30-49`) gains `"E20009"`;
  - `compiler/tests/dx_tooling_impl_test.rs:53` counts 118 live registry rows.

### Integration points
- `--explain E20009` reads the spec registry (`diag/registry.rs:15`, embedded at build time), so it
  works as soon as the row lands (ST-50, Phase 1).
- `--diagnostics=json` renders any coded diagnostic.
- The fuzzer generates no deep nesting, so no seed changes.

## Error Handling

| Error case | Handling | Source |
|---|---|---|
| Nesting reaches 1,025 levels, or a type 65 | One E20009 at the crossing token; the rest of the file is skipped; the file is dropped (compiler) or kept truncated (LSP) | AR-9, AR-10, AR-11, AR-22 |
| A shallow descent that builds a deep left-nested tree (`((…)+1…)+1…`, `f()()()…`) | E20009 from the height bound at the node that passes 1,024 | PF-001 |
| Two deep sites in one file | One E20009 (the first) | AR-11 |
| A crossing inside a speculative parse (`f<W<…65 levels…>>(x)`) | One E20009 at the crossing token, not swallowed by the speculation | PF-005 |
| Deep nesting inside a template placeholder | Counted with the enclosing nesting; same E20009; the enclosing parser stops | AR-23, PF-005 |
| The compiler thread cannot start | `error: cannot start the compiler thread: <reason>`, exit 1 | AR-24 |
| A panic in the compiler thread | Re-raised with its payload; `thread 'main' panicked at …` and exit 101 unchanged | AR-12, AR-24 |
| Emitted C nested deeper than vbcc's 128 blocks or clang's default bracket depth of 256 | Out of scope; known-limitations rows citing #50 | AR-19, PF-026 |

## Measured stack

Measured by task 1.2.3 on the 1.2.2 build, before the helper existed (2026-12-01).

- **Linux debug** (SDK container, `target/debug`): each construct at exactly the limit (the count
  shown is the largest the parser accepts; one more is E20009), with the smallest main-thread
  `ulimit -s` (64 KiB steps) with which the full pipeline (`clc --profile host -o out.c`) passes,
  and the same for `clorraine-lsp` answering `documentSymbol`, `hover`, and `definition` on the
  file. The LSP walkers never needed more than the compiler; the drop of the maximum-height tree
  is part of both runs.
- **Windows release** (`cargo build --release --target x86_64-pc-windows-gnu`, as `make dist`
  builds it; `clc.exe` SHA-256 `4bc89695…5ada0e08`; `SizeOfStackReserve` 2 MiB): per construct, the
  largest count that passes and the smallest that overflows (`thread 'main' has overflowed its
  stack`, exit -1), on an 8-count ladder; the cost bound is 2 MiB ÷ the passing count's levels.

| Construct | Count at limit | Linux debug stack (KiB) | Linux KiB/level | Windows release |
|---|---|---|---|---|
| Nested calls `id(id(…))` | 1,021 | 88,190 | 86.1 | passes 176, overflows 184 → ≤ 11.6 KiB/level |
| Array literals `f([f([…])])` | 510 | 79,038 | 77.2 | passes 96, overflows 104 → ≤ 10.6 KiB/level |
| Call result field `mk(…).v` | 510 | 76,286 | 74.5 | passes 104, overflows 112 → ≤ 9.8 KiB/level |
| Struct literals `g(S { v: … })` | 510 | 76,286 | 74.5 | passes 104, overflows 112 → ≤ 9.8 KiB/level |
| `+` chain | 1,022 | 64,511 | 63.0 | passes 288, overflows 296 → ≤ 7.1 KiB/level |
| Prefix `- - …` | 1,021 | 64,511 | 63.0 | passes 288, overflows 296 → ≤ 7.1 KiB/level |
| `?:` chain | 1,021 | 64,511 | 63.0 | passes 288, overflows 296 → ≤ 7.1 KiB/level |
| Postfix dot-calls `.id()` | 510 | 46,399 | 45.3 | passes 176, overflows 184 → ≤ 5.8 KiB/level |
| Blocks | 1,023 | 17,471 | 17.1 | passes 344, overflows 352 → ≤ 5.9 KiB/level |
| Parentheses | 1,021 | 11,711 | 11.4 | passes 728, overflows 736 → ≤ 2.8 KiB/level |
| `else if` | 1,020 | 4,223 | 4.1 | passes 856, overflows 864 → ≤ 2.4 KiB/level |
| Written types (64 levels) | 63 `W` | 319 | — | no overflow at the limit |

**Worst per-level cost:** 86.1 KiB (nested calls, Linux debug); the Windows release worst is 11.6
KiB. `COMPILER_STACK_BYTES` = 86.1 KiB × 1,024 × 4 = 344.5 MiB, rounded up to a power of two:
**512 MiB** (reserved address space, not committed memory).

## Testing Requirements
- **Spec tests:** ST-1..ST-14, ST-50, and ST-51..ST-60 in [07](07-testing-strategy.md).
- **Implementation pins:**
  - per-construct boundaries (the deepest input that is accepted, and one level deeper reports
    E20009);
  - the height and descent bounds;
  - the failed-speculation memo;
  - the sub-parser's `too_deep` hand-back and diagnostic suppression;
  - the stack helper, including the margin test at a quarter of the stack.
- **Where tests run:** cases at the limit spawn the binary or run on `spawn_with_stack`, never on the
  2 MiB libtest thread.
