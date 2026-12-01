# Literals: Front-end limits and checks

> **Document**: 03-03-literals.md
> **Parent**: [Index](00-index.md)

## Overview

Closes ASM-WS1-001 (#73). A decimal literal whose type ends at the `i32` default and whose value does
not fit is E10202 (spec LEX-14, LEX-15), in every position (FR-6; AR-6, AR-14, AR-15, AR-26).

## Architecture

### Current
- **Literal typing.** `check_int` (`sema/expr.rs:690-706`) checks fit only when an expected integer
  type is present. With no context it returns `i32`.
- **Positions checked without context first:**
  - operator operands are checked without context and then adapted to the other operand
    (`sema/ops.rs:131-135`, `:217-265`);
  - negation checks its operand without context, even when the negation itself has an integer
    context (`ops.rs:49-61`);
  - casts check their operand without context (`sema/expr.rs:1159`);
  - a literal argument at a type parameter is checked without context and checked again after
    inference on the direct route (`sema/call.rs:693-695`, then `:756-777`). The re-check skips a
    parameter that still names a type parameter (`:766`), and in a generic body the literal's fit is
    decided per instance by the deferred conversion check (`sema/call.rs:835-850`, `:1379-1385`;
    `sema/expr.rs:549-555`). The dot route types a receiver-bound literal with context
    (`:1292-1298`) and defers the rest (`:1302`, `:1350-1391`);
  - a lambda block body is checked inline (`sema/expr.rs:289-296`), before the enclosing operator
    adapts its operands.
- **No radix.** The token and the AST carry no radix (`TokenKind::Int(u64)` at `token.rs:212`;
  `ExprKind::Int(u64)` at `ast/expr.rs:19`).

### Proposed
1. **Radix on the literal** (AR-15). `TokenKind::Int(u64, Radix)` and `ExprKind::Int(u64, Radix)`,
   with `enum Radix { Decimal, Hex, Binary }` in `token.rs`, re-exported for the AST.
   - The lexer sets it.
   - Every pattern site is updated mechanically (`ExprKind::Int(v)` → `ExprKind::Int(v, _)`). That is
     about 40 sites in 20 non-test files under `compiler/src/` (37 `ExprKind::Int` lines and 3
     `TokenKind::Int` lines), plus the unit tests in `lex/tests.rs`, `types/tests.rs`, and
     `consts/tests.rs`; `make check` compiles them all.
   - A literal the compiler builds itself is `Decimal`.
   - Nothing downstream changes meaning, so emitted C is byte-identical.
2. **Deferred default check** (AR-26; refined by preflight PF-010 and PF-011).
   - **Record.** A decimal literal checked with **no** expected type (`check_int` with `None`) whose
     value does not fit `i32` records a *pending default*, keyed by its span. Two cases record
     nothing:
     - A non-integer expected type. The caller reports the conversion error, as today, so
       `let f: f64 = 3000000000;` keeps exactly one E10200.
     - A type-parameter context: an argument whose parameter names a type parameter (direct and dot
       routes), or an operand whose other operand is a type parameter. There the call's re-check
       after inference (`sema/call.rs:756-777`, which already reports E10202 for `id(3000000000)`) or
       the per-instance deferred conversion check decides the fit. So
       `func h<T>(x: T): T { return pick(x, 3000000000); }` and `x == 3000000000` with `x: T` stay
       legal.
   - **Clear.** Any later typing of the same literal with an integer context removes its entry. That
     covers the `Some` branch of `check_int`, `literal_type` (operand adaptation and compound
     assignment), a negation with an integer context, and the dot route's receiver-bound typing
     (`sema/call.rs:1292-1298`). A cast removes the entry of its operand literal, because a cast never
     re-types its operand. So `u + 4000000000`, `pick(u, 3000000000)`, `u.pick(3000000000)`, and
     `u32(2166136261)` stay legal.
   - **Negation.** A literal directly under unary minus never records an entry of its own.
     - With no context, the minus computes the negated value and records at most one entry, on its
       own span, when that value falls outside `i32`: `-2147483648` fits; `-2147483649` does not.
     - With an integer context, the existing check (`ops.rs:49-58`) applies:
       `let m: i32 = -2147483648;` stays legal.
   - **Flush scope.** The pending set is scoped per full expression.
     - Each statement-level check marks the set's length on entry. These are a `let` or `const`
       initializer, an expression statement, a `return` value, a condition, a `for` part, a `switch`
       scrutinee or `case` label, and each module-level initializer.
     - On exit, the check reports E10202, with the existing message, at each entry above its mark,
       then truncates the set to the mark.
     - A statement checked inside the expression (a lambda block body) flushes only its own entries.
       An outer literal still waiting for adaptation is untouched.
   - **Hex and binary** literals never record a pending default (AR-6; #155 tracks their width).
3. **Golden.** `spec/tests/compile-fail/E10202_unannotated_literal_overflow.clo`
   (`let a = 2147483648;`), added per AR-6.

## Error Handling

| Case | Result | Source |
|---|---|---|
| `let a = 2147483648;`, `let c = 4294967296;` | E10202 | AR-6 |
| Untyped local `const C = 3000000000;` | E10202 | AR-14 |
| `$"{3000000000}"` | E10202 | AR-14 |
| `let a = -2147483649;`, `-3000000000` | E10202 | AR-14 |
| `let a = 2147483648 - 1;` | Exactly one E10202 (adaptation reports it and clears the entry) | PF-010 |
| `let a = -2147483648;`; `let m: i32 = -2147483648;` | Accepted, prints `-2147483648` | AR-6, PF-010 |
| `u + 4000000000`, `u > 3000000000`, `u += 3000000000` (`u: u32`) | Accepted | AR-14, AR-26 |
| `pick(u, 3000000000)`, `u.pick(3000000000)` (`pick<T>(a: T, b: T): T`) | Accepted, prints `3000000000` | PF-010 |
| In a generic body: `return pick(x, 3000000000);` and `return x == 3000000000;` (`x: T`), instantiated with `u32` | Accepted, unchanged (prints `3000000000`; `false`) | PF-010 |
| `3000000000 + ap(u, (n: u32) => { let z: u32 = n; return z; })` into a `u32` | Accepted, prints `3000000001` | PF-011 |
| `u32(2166136261)`; `u32(-2147483649)` | Accepted, unchanged (prints `2166136261`; `2147483647`) | AR-14, PF-010 |
| `let f: f64 = 3000000000;` | Exactly one E10200, no E10202 (unchanged) | PF-011 |
| `let b = 0xFFFFFFFF;`, binary of 32 ones | Unchanged (prints `-1`) | AR-6 |
| Annotated contexts (`let x: u32 = 3000000000;`) | Unchanged | AR-6 |

## Testing Requirements
- ST-24..ST-36, ST-65..ST-68, and ST-74 in [07](07-testing-strategy.md).
- The emission-integrity corpus diff is empty.
