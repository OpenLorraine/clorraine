# `embed` staged: Front-end limits and checks

> **Document**: 03-05-embed-staged.md
> **Parent**: [Index](00-index.md)

## Overview

Closes the R4 item of ASM-WS1-003 (#89): the spec states that `embed` is staged, and the compiler
reports a staged diagnostic in every constant context (FR-8; AR-5, AR-18, AR-21). Implementing
`embed` stays out of scope.

## Spec amendments

| File | Change | AR |
|---|---|---|
| `spec/README.md:16` | status vocabulary gains `staged` (specified, not implemented; reports an `E90xxx` code) | AR-18 |
| `spec/README.md:80`, `spec/13-data-inclusion.md:3` | chapter 13 status `staged` | AR-5, AR-18 |
| `spec/13-data-inclusion.md` §1 | a note: every `embed` in a constant context reports E90006 until the feature lands; DI-4 (E10213) still applies outside a constant context; DI-5 (E10214) applies when it lands | AR-18 |
| `spec/14-diagnostics.md` §13 | row E90006 — trigger: `embed` (data inclusion); first line: `'embed' is not yet supported`; help: `load the asset at run time; `embed` is staged for a later release` | AR-18 |
| `spec/04-expressions.md:253,361,377` | mention that `embed` is staged (E90006) | AR-18 |

## Code

- `sema/expr.rs:1734-1750`: in a constant context (module `const`, local `const`, module-level
  `let` initializer, per spec ch. 13 §1), report E90006 once at the `embed` call; outside one,
  keep E10213 (AR-18, AR-21).
- `consts/mod.rs:684-686,715`: the constant folder no longer reports E10224 for an `embed` that
  already reported E90006 (one diagnostic per site), including nested forms such as
  `len(embed(...))` and array-extent positions.
- `compiler/tests/compile_fail_spec_test.rs`: `ASSERTED_CODES` gains `"E90006"`; the module comment
  and the E10214 exclusion reason say "data inclusion is staged (E90006)".
- Golden `spec/tests/compile-fail/E90006_embed_staged.clo` (a module `const` with `embed`).
- Oracle amendments (AR-21): `def_strict_build_integrity_spec_test.rs` st33const and st33global
  (E10213 → E90006) and `should_keep_the_module_const_embed_at_e10224` (E10224 → E90006, renamed to
  match); the matching pins in `def_strict_build_integrity_impl_test.rs:259-307`.

## Error Handling

| Position | Result | AR |
|---|---|---|
| module `const`, local `const`, module-level `let` | one E90006 | AR-18, AR-21 |
| local `let`, call argument, template placeholder | one E10213 (golden unchanged) | AR-18 |
| `len(embed(...))` in a constant context | one E90006, no E10224 | AR-18 |

## Testing Requirements
ST-45..ST-50 in [07](07-testing-strategy.md).
