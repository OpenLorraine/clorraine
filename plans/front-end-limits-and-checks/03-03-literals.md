# Literals: Front-end limits and checks

> **Document**: 03-03-literals.md
> **Parent**: [Index](00-index.md)

## Overview

Closes ASM-WS1-001 (#73): a decimal literal whose type ends at the `i32` default and whose value
does not fit is E10202 (spec LEX-14, LEX-15), in every position (FR-6; AR-6, AR-14, AR-15).

## Architecture

### Current
`check_int` (`sema/expr.rs:684-708`) checks fit only when an expected integer type is present;
with no context it returns `i32`. Operator operands are first checked without context and then
adapted to the other operand (`sema/ops.rs:131-135, 217-245`); negation checks its operand without
context (`ops.rs:44-67`); casts check their operand without context (`sema/expr.rs:1159`). The
token and AST carry no radix (`token.rs:212`, `ast/expr.rs:19`).

### Proposed
1. **Radix on the literal** (AR-15): `Token::Int(u64, Radix)` and `ExprKind::Int(u64, Radix)` with
   `enum Radix { Decimal, Hex, Binary }` (in `token.rs`, re-exported for the AST). The lexer sets
   it; every pattern site is updated mechanically (`ExprKind::Int(v)` → `ExprKind::Int(v, _)`), and
   `cargo check` finds them all. Nothing downstream changes meaning, so emitted C is byte-identical.
2. **Deferred default check** (AR-26): a decimal literal checked with no context records a
   *pending default* `(span, value)` when its value does not fit `i32`, instead of reporting at once.
   - Operand adaptation (`adapt_operands`) and compound assignment remove the entry when they give
     the literal the other operand's type (`u + 4000000000` stays legal).
   - A cast operand removes it (`u32(2166136261)` stays legal; AR-14).
   - Negation of a decimal literal with no context computes the negated value and records a pending
     default only when it falls outside `i32` (`-2147483648` fits; `-2147483649` does not).
   - At the end of each full expression the checker reports E10202 for every entry still pending,
     with the existing E10202 message, at the literal's span. That covers `let`, an untyped local
     `const`, a template placeholder, a returned or passed default, and any other position where the
     literal keeps its `i32` default.
   - Hex and binary literals never record a pending default (AR-6; #155 tracks their width).
3. **Golden**: `spec/tests/compile-fail/E10202_unannotated_literal_overflow.clo`
   (`let a = 2147483648;`), added per AR-6.

## Error Handling

| Case | Result | AR |
|---|---|---|
| `let a = 2147483648;`, `let c = 4294967296;` | E10202 | AR-6 |
| untyped local `const C = 3000000000;` | E10202 | AR-14 |
| `$"{3000000000}"` | E10202 | AR-14 |
| `let a = -2147483649;`, `-3000000000` | E10202 | AR-14 |
| `let a = -2147483648;` | accepted, prints `-2147483648` | AR-6 |
| `u + 4000000000`, `u > 3000000000`, `u += 3000000000` (u: u32) | accepted | AR-14, AR-26 |
| `u32(2166136261)` | accepted | AR-14 |
| `let b = 0xFFFFFFFF;`, binary of 32 ones | unchanged (prints `-1`) | AR-6 |
| annotated contexts (`let x: i64 = 3000000000;`) | unchanged | AR-6 |

## Testing Requirements
ST-24..ST-36 in [07](07-testing-strategy.md); the emission-integrity corpus diff is empty.
