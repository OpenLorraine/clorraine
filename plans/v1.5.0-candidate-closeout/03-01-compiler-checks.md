# Compiler Checks: v1.5.0 Candidate close-out

> **Parent**: [Index](00-index.md)

## Intrinsic judgments (R1; AR-02, AR-03, AR-11)

- Check the written arity in both the free-intrinsic and resolved dot routes.
  Interpret the receiver as the implicit first operand. A recognized `panic`
  receiver with excess arguments is still an intrinsic for `E10308`. Resolve
  existing module, field, and receiver-taking free-function candidates first.
- Share the message predicate, with the free-`panic` raw compatibility case
  distinguished by call form. Use the existing semantic enum judgment for a
  known enum member; leave its recorded type unchanged. For a type parameter,
  recorded projection or recorded operation, judge the result at the instance,
  including an already-resolved dot `assert` with a generic **message**. Reuse
  the operation result audit; a provisional declaration type does not settle
  the message type. Account for raw plus a literal as well as two typed
  operands. An untyped operation error or missing projection owns its report.
- At the offending message apply AR-11: untyped `null` (`E10012`), then
  unsupported type (`E10200`), then explicit nullability on a supported type
  without narrowing (`E10010`). Read the ownership narrowing at use; bare
  empty `str` and `cstring` have no explicit `T?`. A sema error prevents
  ownership from running, so an invalid concrete condition and a supported
  nullable message produce no later ownership diagnostic.
- At the existing bare-`T` assertion site, judge the condition first at the
  instance. If `T` is Boolean, judge the message; if the condition fails,
  keep its `E10218`, including for the deferred callable-field case. Do not
  select a generic dot **callee**. After ordinary lookup, recognize only a
  literal null-shaped dot assertion for the `E10218` condition diagnostic
  when its receiver type is otherwise unknown. Preserve current operand
  order, evaluation count and fault text. Do not duplicate message errors.
- Update only the arity and message contract in `spec/grammar.ebnf.md` §7 and
  `spec/04-expressions.md` §11. Existing one-argument and null-arm tests are
  oracles. No parser grammar mechanism, diagnostic code, or runtime changes
  are needed to add these judgments.

## Recorded conditions and qualified paths (R4, R5; AR-06)

- Find the arithmetic operation by its recorded span, independent of whether
  the declaration's result fell back to a concrete type. Preserve the report
  span separately when a supported wrapper changes the operand's span.
  Defer only that `bool` check, including the independent checks for logical
  operands and all statement and expression conditions in ST-08. At an
  instance, use the actual result or the concrete operator's typed rejection
  result; do not infer a numeric type from the absence of a rejection record.
  An untyped error or unresolved projection does not add `E10218`. For dot
  `assert`, preserve an ordinary call only where the declaration already
  resolved that call and the existing lowering emits it correctly. A raw
  result can have a callable pointee field, but finding it only at the
  instance cannot replace the declaration's intrinsic lowering. In that
  case keep the existing diagnostic on previously rejected forms, including
  the provisional `(c.v + 1).assert()` raw-field case. Do not recover any
  previously broken opaque raw-field call into an accepted ordinary call;
  that residual follows #203. The new condition check may add diagnostics
  for actual intrinsic arithmetic conditions without setting a lowering
  marker or changing the call target.
- After normal lexical, module and declaration lookup, reject a continuation
  beyond the selected enum member or a visible built-in Box used as a value.
  Cover value paths and call receivers where the path appears. In the
  existing scope-aware constant validation, diagnose an enum continuation
  before trusting a fold in an extent or enum initializer. Use the full
  written path span where segment positions are unavailable; identify the
  offending segment in the diagnostic even when using that span. Keep
  earlier missing-name or missing-member errors primary. Preserve #259 and the
  existing qualified-case-label `E10224` oracle. Do not retype valid enum
  values or change legal type/generic use (`Box<T>`, `boxNew`, or casts).

## Ownership read repairs (R2, R3; AR-04, AR-05)

- Route only a resolved concrete `cstring` `.panic()` to the existing
  intrinsic. The ownership read of its named or postfix receiver must match
  the free message read, including the bare empty state, while retaining
  real intermediate null and raw dereference checks and explicit `T?`
  narrowing. Apply R1 arity after concrete `cstring` resolves; keep `len`'s
  existing empty-pointer judgment. Keep the receiver's evaluation and source
  location.
- Replace the partial RHS walk in the non-self-copy raw store branch with
  one ordinary read walk after target reads. Do not also run the old helper
  on that path. Leave raw-place identity, unsafe scope, guard order, store
  consumption, and drops with their existing owners. A target-only `unsafe`
  prefix must not cover an RHS dereference; the ordinary RHS check applies
  narrowing and unsafe-scope rules at the read. Verify compounds, nested
  projected targets and valid owning/view stores as well as direct copies.
- Stop for an owner decision if accepted output changes outside AR-04 or
  the fix needs new move or drop rules, call identity, lowering, or IR
  machinery. The #269 generic residual and other pre-existing behavior
  remain tied to the [accepted triage](00-ambiguity-register.md#accepted-backlog-triage-for-ar-01-and-ar-04).
