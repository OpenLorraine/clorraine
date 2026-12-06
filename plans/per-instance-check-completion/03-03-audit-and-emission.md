# Audit and Diagnostics: Per-Instance Check Completion

> **Parent**: [Index](00-index.md)

## Audit order and dependency tracking

`compiler/src/own/instance_check.rs:61–71` currently checks comparisons before
arithmetic. Move the arithmetic audit before comparisons, unary and conversions
in Phase 2, then wire in the condition audit in Phase 3. Preserve existing null
and conditional diagnostics. Use the existing per-instance rejected-operation
identities and negation propagation (AR-12); keep state for every offending
instance even when only the first diagnostic at a site is emitted (AR-13).

The literal in `(x + 1) == 2` is recorded at `2`, so checking the rejected set
against the literal's span cannot find the failed addition. Carry the sibling's
expression span through `adapt_operands` to both literal recording paths in
[Operation Recording](03-01-operation-recording.md#recording-points). In
`(x + 1) == 2` and `-(x + 1) == 2` the sibling has the declaration's parameter
type, so the record comes from `record_literal_operand`. Compare the sibling
span to the rejected set for the same instance; retain the existing check
against the conversion's own span. For the new sibling-based suppression,
select the conversion verdict first. Suppress only the dependent equality
`E10200` when the rejected arithmetic operator leaves its result untyped in
the concrete checker. Preserve the untyped-result state through the existing
dependent negation chain. Do not infer that state from rejection alone: a
shift returns its left operand type even after an operator error
(`sema/ops.rs:617–623`). Preserve existing literal-fit and conversion errors for
such typed results. ST-31–ST-33 prove the suppression; ST-49–ST-50 prove both
kinds of independent diagnostics survive (PF-006).

## Comparisons and unary operators

Record operator availability for all six comparisons, even beside integer
literals. Preserve `Eq`/`Ne` null handling. Judge unsupported operators before
dependent literal conversions; do not report the same bool/integer `E10200`
from both the comparison and the literal conversion. Use the original literal
classification to distinguish context typing from a nonliteral written `i32`.
Keep operands in source order for the concrete rule and report its code, message,
and operand location (AR-3–AR-5).

For `-` and `~` use the concrete numeric and integer predicates. Deduplicate
by site and skip a report downstream of a rejected operand. Resolve direct
opaque member operands through their own projection. An opaque arithmetic result
with a declaration fallback type is not evidence that the substituted result
has that type. Do not issue an ordering conversion error from such a fallback
when the resolved result type is not available (AR-11, AR-27).

## Numeric unification and #217

After operator availability and pointer-offset rules, apply `unify_numeric`
on resolved nonliteral numeric pairs for `+ - * /` and `% & | ^`. Shifts keep
the integer-only rule. For `% & | ^` pin the concrete diagnostic behavior before
changing precedence; preserve any independent operand report. Retain the
existing per-instance integer literal-fit checks and leave the bare-parameter
literal cases on their existing path (AR-6).

In Phase 6, distinguish an integer literal beside a direct opaque member from
an ordinary `i32` operand. Apply the existing default-`i32` literal-fit verdict
first for the float/member pairing. When it fails, leave the fit report to the
deferred conversion at the literal: emit only `E10202`, with no mismatch and no
suppression of that conversion. For a fitting literal, report the concrete
`E10200` (`f64` to `i32` with the member on the left), mark the operation rejected,
and suppress its dependent reports. Keep the existing fit behavior for integer
members and current `i32` emission. ST-46 pins the existing sole fit error from
`v141_residuals_spec_test.rs` (PF-003).
No accepted-path propagation, backend override, or IR change is part of this
work (AR-11, AR-27).

## Conditions

Capture the operand expression and its exact projection identity when recording
`if`, `while`, `do-while`, `for`, `&&`, `||`, unary `!`, and the `assert`
condition. The conditional expression keeps its existing duty so its condition
does not report twice. Report `E10218` only for a resolved non-`bool` operand
that did not already fail (AR-7).

## Tests

[Testing strategy](07-testing-strategy.md): ST-1–ST-21 excluding ST-19, ST-31–ST-35,
ST-39–ST-42, ST-46, and ST-49–ST-50. Internal tests live beside private verdict
and audit code.
