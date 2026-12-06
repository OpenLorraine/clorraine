# Operation Recording: Per-Instance Check Completion

> **Document**: 03-01-operation-recording.md
> **Parent**: [Index](00-index.md)

## Overview

This component records the comparison, unary, and condition duties whose rule the
declaration cannot decide, and it gives the audit shared helpers that mirror the concrete
checker. It owns #212, #213, #216, and the record side of #220. The audit itself is in
`03-03-audit-and-emission.md`; the path and origin records are in
`03-02-path-resolution.md`.

## Architecture

### Current Architecture

- `OpaqueComparison` (`compiler/src/sema/mod.rs:481-489`) has two `OpaqueOperand`s and no
  operator. `check_binary` records it only for `Eq`/`Ne` (`sema/ops.rs:235-262`).
- `OpaqueArithmetic` (`sema/mod.rs:507-519`) carries its operator and is recorded by
  `record_opaque_arithmetic` (`sema/ops.rs:296-345`) for the arithmetic, bitwise, and
  shift operators.
- `OpaqueConversion` (`sema/mod.rs:342-380`) carries a literal operand and an optional
  member read; `check_deferred_conversions` judges it per instance.
- `require_bool` (`sema/expr.rs:2050-2066`) returns for a parameter or unknown type
  without recording a duty.
- The concrete rules are in `sema/ops.rs`: `binary_result` (`:533`), `arithmetic`
  (`:643`), `integer_result` (`:682`), `orderable` (`:1166`), `comparable` (`:1175`), and
  `unary_spelling` (`:1226`).

### Proposed Changes

1. Add the operator to the comparison record and record every comparison operator whose
   operand is a type parameter or an opaque member read. Include literal pairs;
   the old integer-literal exclusion cannot decide operator availability.
2. Add a unary record for `-` and `~`.
3. Add a condition record for an opaque condition operand.
4. Add concrete-rule helpers next to `rejected_arithmetic_operand`:
   `rejected_comparison_operand`, `rejected_unary_operand`, and a numeric-unification
   helper. The audit calls these helpers; the checker keeps its own reporting.
5. Record the arithmetic operator's per-instance numeric unification duty. Reuse the
   existing `OpaqueArithmetic` record; no new arithmetic record is needed.

## Implementation Details

### New Types/Interfaces

```rust
/// One comparison whose operator or operand surface an instance decides.
pub struct OpaqueComparison {
    pub function: String,
    /// The comparison operator.
    pub op: crate::ast::BinaryOp,
    pub left: OpaqueOperand,
    pub right: OpaqueOperand,
}

/// One unary `-` or `~` whose operand surface an instance decides.
pub struct OpaqueUnary {
    pub function: String,
    pub op: crate::ast::UnaryOp,
    pub operand: OpaqueOperand,
    /// The whole unary expression, parentheses included.
    pub span: Span,
}

/// One condition whose operand surface an instance decides.
pub struct OpaqueCondition {
    pub function: String,
    /// The operand's declared type; unknown for an opaque member read.
    pub ty: Ty,
    /// The member a read on an opaque base names, with its projection span.
    pub member: Option<(String, Span)>,
    /// The condition operand's span.
    pub span: Span,
}
```

The existing `OpaqueOperand` (`sema/mod.rs:493-503`) is reused. The existing
`OpaqueArithmetic` is unchanged; it already carries `op`, `left`, and `right`.

### New Functions/Methods

```rust
/// True when a unary `-` or `~` rejects the resolved operand.
pub(crate) fn rejected_unary_operand(op: UnaryOp, operand: &Ty) -> bool;

/// The concrete numeric unification verdict for an arithmetic pair.
pub(crate) fn numeric_unification_report(
    op: BinaryOp,
    left: &Ty,
    right: &Ty,
) -> Option<(Ty, bool)>;
```

The comparison verdict mirrors `binary_result`'s `Eq`/`Ne` and ordering arms:
`comparable` for equality, `orderable` for ordering, and the bool/integer pairing for
`Eq`/`Ne`. `rejected_unary_operand` mirrors `require_numeric` for `-` and
`require_integer` for `~`. `numeric_unification_report` mirrors `arithmetic` and
`integer_result`: `+ - * /` use `unify_numeric`; `% & | ^` require integers and then
`unify_numeric`; shifts keep the integer-only rule.

### Recording Points

| Site | Record | Condition |
|------|--------|-----------|
| `sema/ops.rs::check_binary` comparison arm | `OpaqueComparison { op, left, right }` | `op` is `Eq`, `Ne`, `Lt`, `Le`, `Gt`, or `Ge`, and an operand contains a parameter or is an opaque member read; a literal operand keeps its own conversion record |
| `sema/ops.rs::check_unary` `Neg`/`BitNot` arms | `OpaqueUnary { op, operand, span }` | the operand type is a parameter or an opaque member read |
| `sema/expr.rs::require_bool` and the condition callers | `OpaqueCondition { ty, member, span }` | the type is a parameter or an opaque member read; a conditional condition keeps its `OpaqueConditional.condition` record; a logical operand keeps `judged_operand` |
| `sema/ops.rs::record_opaque_arithmetic` | `OpaqueArithmetic` | preserve integer-literal provenance for numeric pair judgment |
| `sema/ops.rs::adapt_operands` → `adapt_literal` → `record_literal_operand` | `OpaqueConversion` | carry the sibling's whole expression span when a literal next to a bare type parameter takes that parameter's type; this is the route for `2` in ST-31 and ST-32 (AR-12, PF-006) |
| `sema/ops.rs::adapt_operands` → `record_literal_beside_member` | `OpaqueConversion` | preserve the literal-fit check and carry the sibling span on the opaque-member route (AR-12, PF-006) |

Pass the sibling span on both the left- and right-literal paths in
`adapt_operands`. Callers of `adapt_literal` without a sibling expression,
including the compound-assignment path, leave the dependency absent.

The condition record is pushed in one place: `require_bool` cannot push because it has no
access to the enclosing function name at every call site, so the condition callers record
through a small helper on `Checker`:

```rust
fn record_opaque_condition(&mut self, operand: &Expr, ty: &Ty);
```

The helper is called after `check_condition_value` in `stmt.rs` (if/while/do/for), in
`check_unary` for `!`, in `check_binary` for the logical operands, and in the `assert`
intrinsic. `require_bool` keeps its existing report; the record is additive.

### Integration Points

- `SemaOutput` gains `opaque_unaries` and `opaque_conditions` next to
  `opaque_comparisons` (`sema/mod.rs:148-156`); `Checker` drains them in `check_module`
  (`:628-690`).
- The audit entry (`own/instance_check.rs:46-78`) calls the new audits after the existing
  comparison/arithmetic duties. The order is specified in `03-03`.
- The record carries the function name, so the audit can find the monomorphization
  instances through `program.callee`.

## Code Examples

```clo
struct S { v: i32; }

func eq<T>(x: T): bool { return x == 1; }      // #212: E10222 at the S instance
func lt<T>(x: T): bool { return x < 1; }       // #212: E10222 at the S instance
func neg<T>(x: T): T { return -x; }            // #212: E10222 at the S instance
func g<T>(x: T, n: i32): bool { return x + n > 0; } // #213: E10200 at the u32 instance
func h<U>(c: U): bool { if (c) { return true; } return false; } // #216: E10218
func f<T>(x: T): bool { return (x + 1) == 2; } // #220: one E10222 at the bool instance
```

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|------------|-------------------|--------|
| Unsupported comparison operator at an instance | `E10222` at the operand, first offending instance | AR-3, AR-4, AR-13 |
| Unsupported unary operator at an instance | `E10222` at the operand, first offending instance | AR-3, AR-4, AR-13 |
| Mixed-sign numeric operands | `E10200` at the operand the concrete rule names | AR-3, AR-6 |
| Non-bool condition | `E10218` at the condition operand, first offending instance | AR-3, AR-7 |
| Rejected arithmetic operand in a comparison/conversion | suppress the dependent equality `E10200` only for an untyped result; keep independent literal checks | AR-12, PF-006 |
| Operand still unresolved at an instance | no report; another rule owns it | AR-13 |

> **Traceability:** every decision above cites the Ambiguity Register entry that resolved
> it.

## Testing Requirements

- Specification cases ST-1–ST-17, ST-31–ST-34, ST-39–ST-42, ST-49–ST-50 in
  `07-testing-strategy.md`.
- Implementation tests for the three rule helpers and the record shapes.
- Strict C build and run for every accepted program; error sites for every rejected one.
