# Checker Parity: v1.5.0 Candidate Fixes

> **Document**: 03-01-checker-parity.md
> **Parent**: [Index](00-index.md)

## Overview

Ten issues where the checker skips a rule it already applies elsewhere (#224, #229–#237). The
fix in every case is to apply the existing rule at the skipped site, with the existing codes and
messages (AR-12). No new diagnostic code, no spec change, no emission change.

## §Labels — `case` labels use the initializer rule (#233, #234)

**Current:** `check_switch` (`sema/stmt.rs:335`) checks a literal label's fit (`E10202`) but
types a constant-expression or typed-constant label on its own; `check_distinct_label` (:386)
folds each label at its own width.

**Change (AR-7):** each label is checked as the initializer of a binding of the scrutinee's type,
through the same path `let x: T = label;` takes, so it reports exactly what that initializer
reports:

| Label on scrutinee | Report |
|---|---|
| `case 300:` on `u8` | `E10202 literal does not fit 'u8'` (unchanged) |
| `case ~0:` on `u8` | `E10200 cannot convert 'i32' to 'u8' implicitly` |
| `case 200 + 100:` on `u8` | `E10200 cannot convert 'i32' to 'u8' implicitly` |
| `case K:` with `const K: u8 = 200` on `i8` | `E10200 cannot convert 'u8' to 'i8' implicitly` |
| `case TokenKind.Word:` on `TokenKind` | accepted (unchanged) |

A label that reports is not entered into the duplicate set. `E10229` compares each accepted
label's value converted to the scrutinee's type, so `case -1:` and `case K:` with
`K: u32 = 4294967295` on `i32` are judged after conversion (the `case K:` label itself reports
`E10200`, `u32 → i32`).

## §Instances — generic bodies report as their twins (#224, #229, #231, #237)

The per-instance audit (`own/instance_check.rs`) judges records sema writes for operations whose
types depend on a type parameter. Each issue is a form sema does not record or records with the
wrong type:

- **#224** `(x + y) < z`: the ordering's left operand is an operation over two parameter-typed
  values. Record the ordering with the operation's per-instance result type (the type the instance
  computes for `x + y`), not the declaration's fallback (`sema/ops.rs`), so the audit applies the
  concrete numeric-unification check: at `T = U = u32, V = i32`, `E10200 cannot convert 'u32' to
  'i32' implicitly` at `(x + y)`, at the first offending instance.
- **#229** `switch (x)` with `x: T`: record the switch's labels with the scrutinee's parameter
  type; at each instance apply §Labels' conversion with the instance's scrutinee type: `u8` with
  `case 257:` → `E10202 literal does not fit 'u8'`; `u32` with `case -1:` → `E10202 literal does
  not fit 'u32'`. The audit reports no `E10229`: sema already reports a repeated label in a
  generic body once, folded in the label's own type (`sema/stmt.rs:382–402`), and an accepted
  label converts without changing its value (AR-7), so an instance can never create a new
  duplicate.
- **#231** `x == - -0xFFFFFFFF` with `x: T`: `int_literal_value` (`types/mod.rs:1178`) and the
  literal record accept any number of nested negations, with the value folded (`- -L` = `L`), so
  at a float instance the audit judges the inner literal by value as the concrete form does:
  `E10202 literal does not fit 'i32'` at the inner `-0xFFFFFFFF`.
- **#237** `c.v < -0xFFFFFFFF` with `c: U`, `U = C { v: f64 }`: the float-member pairing
  (`float_member_pairs_fitting_literal`, `instance_check.rs:4024`) judges a negated hex or binary
  literal by its value (`negated_bit_pattern_literal`, `sema/ops.rs:1340`), as the decimal twin
  and the concrete form do: `E10202 literal does not fit 'i32'` at the literal.

Every report follows the audit's convention: one site reports once, at its first offending
instance in instantiation order (`own/instance_check.rs:240–243` `reported_sites`; doc comments
at :558, :1519, :3815), at the span the twin uses, so the first offending instance decides the
message's type name. A site sema already reported is not reported again by the audit. The spec
test `should_reject_a_repeated_label_in_a_generic_body_once`
(`front_end_diagnostics_spec_test.rs`) stays green unchanged.

## §Names — imported names behave like module-local ones (#230, #232)

- **#230**: `qualified_receiver_type` (`sema/expr.rs:1121`) and the dotted-callee path in
  `sema/call.rs` resolve an imported (`import { Color } from lib;` then `Color.len()`) or
  module-qualified (`lib.Color.len()`, `m.E.len()`) enum receiver to the enum type, as a
  module-local name does. Then `len()` reports `E10200 len is not defined for 'Color'`, and a
  member the enum does not have (`Color.blue`) reports `E10212`, as the module-local spellings do.
- **#232**: `check_name_read` (`sema/expr.rs:153`) applies the built-in `Box` value check when
  the name is an import of `std.mem`'s `Box` (`is_box_name`, `sema/mod.rs:1934`): `let b = Box;`
  after `import { Box } from std.mem;` reports `E10219 'Box' is a type, not a value`.

## §Unsafe — valid pointer arithmetic is accepted (#235, #236)

- **#235**: the compound pointer-arithmetic gate in `check_assign` (`own/expr.rs:1762`, the only
  gate that skips the depth) consults the enclosing `unsafe` depth, as the plain `p + n` gate
  does (`own/expr.rs:839`); the raw-index (:765) and element-store (:5435) gates already consult
  it and do not change. `unsafe { p += 1; }` is accepted; outside `unsafe` it still reports
  `E10602`. The accepted store lowers through `emit_compound_store` (`own/expr.rs:4879`), which
  no accepted program reaches with a `raw` target today, so ST-13 runs the result and compares
  the emitted statement with the `p = p + 1` twin's. If the accepted form needs an emitted shape
  the twin does not already produce, stop for a ruling: that is an emission change the pre-gate
  rule forbids.
- **#236** (**deferred to G4 by AR-21**: accepting it needs the instance to emit the sum as pointer
  arithmetic, an emission change): the deferred conversion of an opaque operation's value
  (`own/instance_check.rs`) types `x + n` at a `raw` instance as `raw` (pointer plus integer),
  not as the integer operand's type, so `return x + n;` inside `unsafe` at `T = raw i32` is
  accepted, as its concrete twin is; the same for `c.v + x` at `W<raw i32>`. Outside `unsafe`,
  `E10602` stays.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| Label that does not convert | the initializer's report; label excluded from the duplicate set | AR-7 |
| Generic form whose twin reports | the twin's report at the twin's span, once per site, at the first offending instance | AR-12 |
| Imported name used as its module-local twin | the module-local report | AR-12 |
| Valid unsafe pointer arithmetic | accepted; outside `unsafe` still `E10602` | AR-13 |

## Testing Requirements
- Spec cases ST-1..ST-14 (07) in `compiler/tests/candidate_fixes_spec_test.rs`.
- Impl cases (07 §Implementation Tests) for the label conversion helper and the audit records.
