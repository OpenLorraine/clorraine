# Concrete Checks: Front-End Diagnostics

> **Document**: 03-01-concrete-checks.md
> **Parent**: [Index](00-index.md)

## Overview

Phases 1 and 2: type names as values (R1), the integer-only operator cascade (R2), negated
literals beside a float (R3), and the two new switch-label codes (R4, R5). All changes are in
`sema/` and `spec/`, plus the one verdict line in `own/instance_check.rs` that follows R2.

## Architecture

### Current Architecture

See [02-current-state.md](02-current-state.md) §What Exists (name checks, operators, switch).

### Proposed Changes

#### §1 Type names as values (R1)

- `check_name`: when the name resolves to no value and only to a struct, enum, or `handle`
  (declared, imported, or module-qualified through `check_qualified`), report `E10219` with the
  spec 14 template `'{name}' is not declared` and the resolver's help, then type the value unknown
  (AR-6, AR-26).
- Dotted paths and dot calls: a path or dot call headed by a struct or `handle` name (`W.v`,
  `W.len()`) reports `E10219` at the head. A dot call headed by an enum (`Color.len()`) keeps its
  existing `E10200 len is not defined for 'Color'` (AR-30). Enum member paths are unchanged.
- `len(W)`, `len(Color)`: the argument is a value position, so `E10219` (AR-37).
- Constant contexts keep their existing `E10224` only; a visible local of the same name (captured
  or not) shadows the type (AR-37).
- The type-parameter precedent (`reject_type_param_value`) is the model; reuse its reporting
  helper rather than adding a second one.

#### §2 Integer-only operators (R2)

- `integer_result` and the shift arm of `binary_result` return `Ty::unknown()` after an operand
  report, as `arithmetic` does; compound forms share the path through `check_assign` (AR-7).
- The per-instance typed/untyped verdict for a rejected integer-only operator
  (`own/instance_check.rs:2187-2206`) becomes untyped, so the audit adds no dependent report
  (AR-7, AR-25).
- `check_name`'s built-in `Box` check runs only when no module or imported declaration named `Box`
  exists (AR-7); its message is unchanged (AR-27).

#### §3 Negated literals beside a float (R3)

- In `adapt_literal`, beside a float, a negated integer literal is judged by its folded value
  (sign applied) against `i32`, as the decimal twin is: outside the `i32` range (below `i32::MIN`,
  or above `i32::MAX` after a double negation such as `- -0xFFFFFFFF`) → `E10202 literal does not
  fit 'i32'` at the literal. The operator then reports what the decimal twin reports (AR-8).
- "Negated literal" means any operand that folds to a negation of an integer literal:
  `-0xFFFFFFFF`, `-(0xFFFFFFFF)`, `- -0xFFFFFFFF`, and the right side of a compound assignment
  (AR-33).

#### §4 Duplicate labels and defaults (R4, R5)

- In `check_switch`, after each label's constant check, fold the label with the profile's folder
  (enum members to their values) and insert into a per-switch map keyed by value; a hit reports
  `E10229 duplicate case value {value}` at the later label. `{value}` is decimal, as the
  scrutinee's type reads it; in a generic body (a `T` scrutinee) the labels' own type (AR-9,
  AR-35). A label whose own check already reported (it does not fold, or it does not fit the
  scrutinee's type, such as `case 256:` on a `u8`) is skipped. The map compares the folded values
  themselves, never values wrapped to the scrutinee's type.
- Count `default` labels per switch; each one after the first reports `E10230 duplicate default
  label` (AR-23).
- Nested switches have their own map and counter.

#### §5 Specification and code lists (R4, R5, R13)

- `spec/05-statements.md` §10: one sentence — "Two labels of one `switch` must not have the same
  value after folding (E10229), and a `switch` has at most one `default` (E10230)." §17: a rule row
  `STMT-18 | switch labels are distinct; one default | E10229, E10230`.
- `spec/14-diagnostics.md`, after E10228:
  - `| E10229 | Two case labels of one switch with the same value after folding | duplicate case value {value} | give every label a distinct value |`
  - `| E10230 | A second default label in one switch | duplicate default label | keep one default per switch |`
- Goldens `spec/tests/compile-fail/E10229_duplicate_case_value.clo` and
  `E10230_duplicate_default_label.clo` in the existing golden format.
- Code lists and counts per AR-28: `diag/registry.rs` and `dx_tooling_impl_test.rs` 121 → 123;
  `compile_fail_spec_test.rs:38`; `stage_spec_test.rs:41`. `--explain` and the LSP read spec 14
  and need no edit. If spec 14 states a code total elsewhere, update it in the same task.

## Implementation Details

### New Types/Interfaces

None.

### New Functions/Methods

At most one small helper in `sema/stmt.rs` for the label map; names follow the surrounding code.

### Integration Points

`sema/expr.rs`, `sema/ops.rs`, `sema/stmt.rs`, `own/instance_check.rs` (verdict only),
`spec/05-statements.md`, `spec/14-diagnostics.md`, the goldens, and the four code-list sites.

## Code Examples

### Example 1: Type name as a value

```clo
struct W { v: i32; }
func main(): i32 {
    let y = W;          // E10219 'W' is not declared
    let t = W.v + 1;    // E10219 at W, nothing else
    return 0;
}
```

### Example 2: Duplicate labels

```clo
const A: i32 = 4;
func f(n: i32): i32 {
    switch (n) {
        case 8: return 1;
        case A * 2: return 2;   // E10229 duplicate case value 8
        default: return 0;
        default: return 3;      // E10230 duplicate default label
    }
}
```

## Error Handling

| Situation | Behavior | AR |
|-----------|----------|----|
| Type name in a value position | `E10219`, value typed unknown | AR-6 |
| Enum-headed dot call | Existing `E10200` | AR-30 |
| Integer-only operator rejected | One `E10222`, result unknown | AR-7, AR-25 |
| Negated literal below `i32::MIN` beside a float | `E10202`; operator as the decimal twin | AR-8, AR-33 |
| Label that does not fold or does not fit the scrutinee | Already reported; skipped by the map | AR-9 |

> **Traceability:** every choice above cites its AR entry.

## Testing Requirements

ST-1–ST-27, ST-57, and ST-58 in [07-testing-strategy.md](07-testing-strategy.md); module-local unit tests for the
label map, the `Box` precedence, and the negated-literal fold.
