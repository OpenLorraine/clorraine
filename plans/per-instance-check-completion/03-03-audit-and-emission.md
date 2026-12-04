# Audit and Emission: Per-Instance Check Completion

> **Document**: 03-03-audit-and-emission.md
> **Parent**: [Index](00-index.md)

## Overview

This component owns the audit order, the diagnostic precedence, and the two targeted
emission paths. It turns the records from `03-01` and `03-02` into per-instance reports
that match the concrete checker, then makes #217 and #203 emit the type and callee their
instances resolve. It owns the audit side of #212, #213, #216, #217, #220 and the
emission side of #203/#217.

## Architecture

### Current Architecture

The audit entry (`compiler/src/own/instance_check.rs:46-78`) calls the duties in this
order: projections, raw casts, indexes, member uses, conditionals, null comparisons,
comparisons, arithmetic, length, template placeholders, deferred conversions, store and
ownership duties. `check_opaque_arithmetic` returns `Vec<(usize, Span)>` of rejected
operations (`:3060-3151`); `check_deferred_conversions` consumes it (`:3321-3408`).
`check_opaque_comparisons` runs before arithmetic and only checks the bool/integer
pairing (`:3183-3228`). The binary emission (`codegen/expr.rs:989-1103`) uses
`self.substitute(&whole.ty)`; the dot-call renderer (`codegen/expr.rs:1153-1225`) uses
the written callee.

### Proposed Changes

1. Move the arithmetic audit before comparisons, unary, conditions, and conversions.
2. Pass the rejected-operation set to the comparison, unary, condition, and conversion
   audits. A dependent operand adds no report.
3. Record the literal conversion's sibling operation span, so #220's literal conversion
   is skipped when its sibling arithmetic operation was rejected.
4. Add the comparison, unary, and condition audits.
5. Add `resolved_opaque_member_ty` to the codegen context and use it in `binary` for
   #217.
6. Resolve the generic dot-call instance in the call renderer for #203.

## Implementation Details

### Audit Order

| Order | Duty | Reports | Receives rejected set |
|-------|------|---------|-----------------------|
| 1 | `check_opaque_projections` | E10212/E10600 | no |
| 2 | `check_raw_cast_requirements` | E10201 | no |
| 3 | `check_opaque_indexes` | E10216 | no |
| 4 | `check_opaque_member_uses` | E10200/E10010 | no |
| 5 | `check_opaque_conditionals` | E10218/E10012/E10200/E10010 | no |
| 6 | `check_opaque_null_comparisons` | E10012 | no |
| 7 | `check_opaque_arithmetic` | E10222, E10200 | returns the set |
| 8 | `check_opaque_comparisons` | E10222, E10200 | yes |
| 9 | `check_opaque_unaries` | E10222 | yes |
| 10 | `check_opaque_conditions` | E10218 | yes |
| 11 | `check_len_operand_requirements` | E10200/E10010 | no |
| 12 | `check_template_placeholder_requirements` | E10500/E10010 | no |
| 13 | `check_deferred_conversions` | E10200/E10202/E10012 | yes |
| 14 | storage and ownership duties | unchanged | no |

The reorder is safe because each duty reads its own recorded sites and the rejected set
only suppresses dependent reports. `check_opaque_member_uses` runs before arithmetic
because its E10200 is a conversion at a destination, not an operator report; a member use
that is also a rejected operation is handled by the operation's own record.

### Comparison Audit

For each `OpaqueComparison`:

1. Skip when either operand's span is in the rejected set at this instance
   (`rejected.iter().any(|(at, span)| *at == index && (*span == left.span || *span == right.span))`).
2. Resolve both operands with `OpaqueOperand` (`opaque_member_type` for a member, else
   `substitute`); a still-open operand is `Unresolved` and reports nothing.
3. Apply the concrete verdict:
   - `Eq`/`Ne`: `comparable(left)` else E10222 at left; `comparable(right)` else E10222
     at right; then the bool/integer pairing -> E10200 at the integer operand.
   - `Lt`/`Le`/`Gt`/`Ge`: `orderable(left)` else E10222 at left; `orderable(right)` else
     E10222 at right; then, when both are numeric, `unify_numeric` is None -> E10200 at
     left.
4. Report once per site, at the first offending instance; `break` after a report.

The helper `rejected_comparison_operand` returns an enum:

```rust
enum ComparisonVerdict {
    Improper { left: bool, ty: Ty },
    Conversion { ty: Ty, left: bool },
}
```

`Improper` selects E10222; `Conversion` selects E10200. The audit keeps the existing
bool/integer report for `Eq`/`Ne` and adds the ordering unification for the other four
operators.

### Unary Audit

For each `OpaqueUnary`:

1. Skip when the operand span is in the rejected set at this instance (this includes a
   recorded negation of a rejected operation, because `check_opaque_arithmetic` pushes the
   whole negation spans).
2. Resolve the operand.
3. `Neg`: not numeric -> E10222 at the operand with `-`.
4. `BitNot`: not integer -> E10222 at the operand with `~`.
5. Report once per site, first offending instance.

The concrete `require_numeric`/`require_integer` messages are reused; no new spelling.

### Condition Audit

For each `OpaqueCondition`:

1. Skip when the operand span is in the rejected set at this instance.
2. Resolve a member read through its projection; a still-open operand reports nothing.
3. `bool` -> accepted; every other resolved type -> E10218 `condition must be 'bool'` at
   the operand.

The conditional form keeps `OpaqueConditional.condition`; the new record is not created
for a `?:` expression. A logical operand is recorded by `check_judged_condition_value`;
the `judged_operand` flag on the conditional record still owns the conditional case.
`assert` records through its `check_condition_value` call.

### Diagnostic Suppression (#220)

`check_opaque_arithmetic` returns the rejected operations. The comparison, unary,
condition, and conversion audits skip a site whose operand or sibling operation is in that
set. For a literal conversion, the record carries the sibling operation's span:

```rust
pub struct OpaqueConversion {
    // ...
    /// The operation this literal is an operand of, when the declaration could not
    /// type it. The conversion is skipped when that operation is rejected at the
    /// instance, so the site reports one E10222 and no second E10200.
    pub dependent_on: Option<Span>,
}
```

`record_literal_operand` and `record_literal_beside_member` set `dependent_on` to the
sibling operation's whole span. `check_deferred_conversions` skips the conversion when
`rejected_arithmetic` contains that span at the instance.

### Targeted Emission

**#217 — member-read arithmetic.** Add the resolver to the codegen context:

```rust
/// The type of the member read at `span` on the current instance.
pub(super) fn resolved_opaque_member_ty(&self, span: Span, member: &str) -> Option<Ty>;
```

`binary` (`codegen/expr.rs:989-1103`) calls it when the whole type is a declaration-time
`i32` and the operation has an opaque member-read operand. A resolved `f64` takes the
float spelling; a resolved `u32` takes the unsigned spelling; an `i32` keeps today's
spelling. The fallback `resolved_value_ty` path (`:1019-1028`) stays for an unknown whole
type. The record is the projection already used by the audit; no IR change.

**#203 — generic dot call.** `render_call` (`codegen/expr.rs:1153-1225`) resolves the
callee through the program's function-instance table when the written callee is a generic
function and the receiver is an opaque member read. The receiver's substituted type fixes
the first argument; the instance symbol is the same one a direct generic call emits. If
the concrete receiver has no such function, the sema audit reports E10212/E10309 and no C
is emitted for that instance.

## Code Examples

```clo
struct F { v: f64; }
struct U32 { v: u32; }

func gt<U>(c: U): bool { return c.v + 4 > c.v; }
// f64: E10200 at the member-read operation (the concrete twin rejects it).
// u32: emits `(u32)c.v + 4u` and prints true.

func first<T>(w: W<T>): T { return w.v; }
func dot<U>(c: U): i32 { return c.v.first(); }
// resolves the `first<i32>` instance, not `cl_m_first`.
```

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|------------|-------------------|--------|
| Rejected arithmetic operand in a comparison | skip the comparison; the one E10222 stands | AR-12 |
| Rejected arithmetic operand in a unary/condition | skip; the one E10222 stands | AR-12 |
| Rejected arithmetic sibling of a literal conversion | skip the conversion; the one E10222 stands | AR-12 |
| A comparison operand still open | no report; another instance or rule owns it | AR-13 |
| A condition on a `?:` expression | keep the existing `OpaqueConditional.condition` report; no new record | AR-7 |
| An opaque member-read arithmetic at an accepted instance | emit at the resolved type | AR-11 |
| A generic dot call whose instance is missing | no C; report E10212/E10309 at the call | AR-10 |

> **Traceability:** every decision above cites the Ambiguity Register entry that resolved
> it.

## Testing Requirements

- Specification cases ST-1..ST-16, ST-17..ST-27, and ST-28..ST-31 in
  `07-testing-strategy.md`.
- Implementation tests for the verdict helpers, the rejection set, and the two emission
  resolvers.
- Strict C build and run for every accepted program; exact error sites and counts for
  every rejected one.
