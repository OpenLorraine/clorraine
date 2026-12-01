# `embed` staged: Front-end limits and checks

> **Document**: 03-05-embed-staged.md
> **Parent**: [Index](00-index.md)

## Overview

Closes the R4 item of ASM-WS1-003 (#89). The spec states that `embed` is staged, and the compiler
reports a staged diagnostic, E90006, wherever `spec/04-expressions.md` §16 makes `embed` a constant
context (FR-8; AR-5, AR-18, AR-28). Every other position keeps E10213, as owner ruling R-6 decided
(`plans/def-critical-major-closeout/00-ambiguity-register.md` AR-23). Implementing `embed` stays out
of scope (#158).

## Spec amendments

| File | Change | Source |
|---|---|---|
| `spec/README.md:16` | The status vocabulary gains `staged`: specified, not implemented, and reports an `E90xxx` code. | AR-18 |
| `spec/README.md:80`, `spec/13-data-inclusion.md:3` | Chapter 13 status becomes `staged`. | AR-5, AR-18 |
| `spec/13-data-inclusion.md` §1 | A note: until the feature lands (#158), `embed` reports E90006 in a constant context as `spec/04` §16 defines it (a module `const`, an array extent, a `case` label, an enum member value), and E10213 (DI-4) everywhere else. The local `const` and module-level `let` examples describe the feature as specified; ruling R-6 keeps them at E10213 until it lands. DI-5 (E10214) applies when the feature lands. | AR-18, AR-28 |
| `spec/13-data-inclusion.md` §7 | The chapter's diagnostics table gains E90006. | PF-025 |
| `spec/14-diagnostics.md` §13 | Row E90006. Feature: `embed` (data inclusion). First line: `'embed' is not yet supported`. Help: `load the asset at run time; `embed` is staged for a later release`. | AR-18 |
| `spec/04-expressions.md:253,361,377` | Each mention says that `embed` is staged (E90006). §16's definition of constant contexts (`:376-379`) is unchanged. | AR-18, AR-28 |

## Code

- **One reporter per site.** The constant folder (`consts/mod.rs`) recognizes an `embed` call
  wherever it folds:
  - a module `const` initializer;
  - an array extent (`sema/items.rs:163-178`, `:280`);
  - a `case` label;
  - an enum member value;
  - the same positions nested inside `len(…)`.

  At each one it reports E90006 itself, once per site, instead of E10224. The folder runs before
  sema's `embed` arm (`sema/items.rs:154-157`), so the folder is the single reporter in constant
  contexts.
- **Sema's `embed` arm** (`sema/expr.rs:1735-1750`) reports E10213 only outside a constant context.
  Sema sets its constant-context flag while it checks a `case` label (`sema/stmt.rs:283-284`), so that
  position gets only the folder's E90006. Enum member values reach only the folder (`sema/items.rs:93`;
  `check_enum` does not type them). A local `const`
  (`sema/stmt.rs:164-186`) and a module-level `let` keep E10213.
- **Tests.** `compiler/tests/compile_fail_spec_test.rs`:
  - `ASSERTED_CODES` gains `"E90006"`;
  - the module comment and the E10214 exclusion reason say "data inclusion is staged (E90006)".

  The E10214 golden (a module `const`) now reports E90006 and stays excluded.
- **Golden.** `spec/tests/compile-fail/E90006_embed_staged.clo` (a module `const` with `embed`).
- **Registry counts.**
  - `compiler/tests/stage_spec_test.rs` `UNACCEPTABLE_CODES` gains `"E90006"`.
  - `compiler/tests/dx_tooling_impl_test.rs:53` counts 119 live registry rows.
- **Oracle amendments** (AR-28, which supersedes AR-21):
  - In `def_strict_build_integrity_spec_test.rs`, only the module-`const` test changes.
    `should_keep_the_module_const_embed_at_e10224` (`:369-407`) is renamed
    `should_report_the_module_const_embed_as_staged` and expects one E90006, no E10224, and no
    E10213. Its `st33control` case (`:397-406`) is unchanged. Its doc comment (`:368`) and the
    comment above the embed tests (`:327`) are updated.
    `st33let`, `st33const` (local `const`), and `st33global` (module `let`) in
    `should_reject_embed_outside_a_constant_context` (`:330-365`) are unchanged (E10213).
  - In `def_strict_build_integrity_impl_test.rs`, the module-`const` case of
    `should_pin_the_embed_context_diagnostics`, labelled `st33const` there (`:280-299`), expects
    E90006 instead of E10224. Its doc comment (`:259-260`) is updated.

## Error Handling

| Position | Result | Source |
|---|---|---|
| Module `const` | One E90006, no E10224 | AR-18, AR-28 |
| Module `const N: usize = len(embed(...));` | One E90006, no E10224 | AR-18 |
| Array extent (`u8[len(embed(...))]` in a struct field or a local `let` type) | One E90006, no E10224 | AR-28 |
| `case len(embed(...)):` | One E90006, no E10213 or E10224 | AR-28 |
| Enum member value (`enum E : u32 { A = len(embed(...)), B }`) | One E90006, no E10224 | AR-28 |
| Local `const`, module-level `let`, local `let`, call argument, template placeholder | One E10213 (unchanged; the E10213 golden is unchanged) | AR-18, AR-28 |

## Testing Requirements
- ST-45..ST-49, ST-70..ST-73 in [07](07-testing-strategy.md).
- ST-50 (`--explain E20009`) runs in Phase 1.
