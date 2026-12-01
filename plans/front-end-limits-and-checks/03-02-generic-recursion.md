# Generic recursion: Front-end limits and checks

> **Document**: 03-02-generic-recursion.md
> **Parent**: [Index](00-index.md)

## Overview

Closes ASM-WS1-005 (#63) and the sibling shapes found by the coverage hunt and the preflight
(02 §Gap 2). No polymorphic recursion, and no growth of instantiated type size, hangs `clc` or the
LSP. Each case reports E10305, under spec STR-24 and G-7 with the existing registry row; there is no
spec change. Requirements: FR-5; AR-3, AR-13, AR-25, AR-27.

## Architecture

### Current
- **What sema reports today.** The type stage reports E10305 in two cases:
  - a self-call whose *inferred* argument is not the function's own parameter
    (`sema/call.rs:957-972`, used at `:790` and `:1323`);
  - by-value struct self-embedding (`sema/items.rs:52-68`; `raw` is exempt).

  The explicit type-argument branches (`sema/call.rs:631-649` direct, `:1219-1238` dot) skip that
  check by design (DEF-397).
- **Instantiation collection has no bound.** The collectors in `own/generics.rs` (`collect` :33,
  `collect_struct_instances` :74, `collect_ir_instances` :764) loop until no new instance appears.
  They have no bound and take no diagnostics. `own.rs` calls `collect` (:532), then
  `collect_ir_instances` (:572), then `collect_struct_instances` (:577) again.
- **Growth starts in the type stage.** Substitution builds unshared `Ty` trees there before any
  collector runs:
  - a nested call such as `dup(dup(…))` (with `func dup<T>(x: T): P<T, T>`) doubles its result type
    at each level;
  - `embeds_by_value` (`sema/items.rs:408-428`) substitutes every field of a declaration chain such
    as `Sk<T> { f: S(k-1)<P<T, T>>; }` with only a depth bound.
- **Exponential borrow predicates.** `lend_capable_within`, `can_hold_view_within`, and
  `can_hold_pointer_within` (`borrow.rs:175-257`) recurse into both a struct's type arguments and its
  substituted fields. A finite `W<…<i32>…>` value passed to a generic function therefore costs about
  2^depth (02 §Gap 2).

### Proposed
1. **Explicit-argument check (type stage).** This goes in `sema/call.rs`, in the explicit branches
   of both routes (`:631-649` and `:1219-1238`). For a call to the function being checked with an
   explicit type-argument list, report E10305 when some explicit argument *strictly contains* one of
   the function's own type parameters. Containment counts through any type constructor: generic
   struct, array (slices included), `raw`, `Box`, `func`, or closure. A nullable `T?` is the
   `Ty.nullable` flag on one of these. The helper builds on `types::contains_param`
   (`types/mod.rs:839-855`).

   Two forms stay allowed (AR-13):
   - an argument equal to a parameter (a permutation such as `g<U, T>`);
   - an argument that mentions no parameter (`g<i32>`, DEF-397).
2. **Shared caps.** `compiler/src/types/mod.rs` holds the constants and one test,
   `instance_over_cap(ty) -> Option<&'static str>`, used by both the type stage and the ownership
   stage:
   - `MAX_INSTANCE_DEPTH = MAX_TYPE_NESTING + 32 = 96` type levels (AR-27). Any type a user may write
     (64 levels) can be instantiated, and generic recursion still gets 32 levels of growth before
     E10305: type arguments 96 levels deep are accepted, and 97 report E10305.
   - `MAX_INSTANCE_TYPE_SIZE`: the node count of an instance's type arguments (AR-25).
   - `MAX_INSTANCES`: the total of function and struct instances (AR-25).
3. **Caps where the type stage builds instantiated types** (preflight PF-009). The depth and size
   tests run at two points:
   - when a generic call's substituted parameter and result types are built (explicit or inferred;
     direct and dot routes; `sema/call.rs`);
   - when `embeds_by_value` substitutes a struct's fields.

   A type over a cap reports E10305 at the call or at the field's type, and is not expanded further:
   the call's type becomes the unknown type, so enclosing calls do not report again. AR-13 already
   makes E10305 the code for the size cap. `embeds_by_value` also memoizes its
   result per (type, depth), as in step 5.
4. **Backstop in every collector (ownership stage).** The three collectors take `&mut Diagnostics`.
   - **Tests.** Before an instance is recorded, they check `instance_over_cap` and
     `MAX_INSTANCES`.
   - **Report.** The first test that trips reports one E10305 (`instantiation of '{name}' is
     recursive beyond the limit`) at the site whose instantiation crossed the bound:
     - in the IR walk, the span of the enclosing `ir::Instr` (`ir.rs:570-572`) or, for a value in a
       terminator, the block's `terminator_span` (`ir.rs:631`). The span is threaded through
       `walk_function` → `walk_value` → `record_call_instance` → `record_instance`, and through
       `walk_function`'s direct `record_call_instance` call (`own/generics.rs:1044`). The struct types
       recorded for an instance's parameters, locals, and temporaries (`:1017-1026`) carry no span,
       so they use the function declaration's `name_span`;
     - in the struct fixpoint, the field type's span;
     - in the declaration walk, the written type's span.
   - **Stop.** The trip sets a `tripped` flag on `Monomorphization`; every later collector returns
     at once when the flag is set, and `own::check` returns right after collection. So one program
     gets one E10305, and the per-instance audits (`own.rs:581-645`, `own/instance_check.rs`) never
     run on a partial set.
   - **Pipeline.** The ownership error stops the pipeline before code generation (`driver.rs`).
5. **Borrow predicates in polynomial time** (preflight PF-008). `lend_capable_within`,
   `can_hold_view_within`, and `can_hold_pointer_within` memoize their result per (type, depth) for
   one query. The answers are identical, because the depth cutoff makes a result depend on depth, and
   the work becomes polynomial. `LEND_CAPABLE_DEPTH` stays 32: a type deeper than 32 levels is still
   answered conservatively (`true`), which can keep an owner longer. That conservative answer is
   recorded in the known limitations.
6. **Cap values** (AR-25). `MAX_INSTANCE_TYPE_SIZE` and `MAX_INSTANCES` are each 10x the largest
   value measured over the spec corpus, `examples/`, `benchmarks/`, and the standard library, with
   floors of 1,024 and 4,096. They are measured in task 2.2.3 with temporary, uncommitted
   instrumentation, and the method, the values, and the chosen caps are recorded in §Measured caps.

## Implementation Details
- **`sema/call.rs`:**
  - the helper `strictly_contains_param(ty, params) -> bool`, built on `types::contains_param` and
    recursive over `TyKind`; its depth is bounded by the parser's type limit of 64 (03-01);
  - the cap test on built instance types.
- **`sema/items.rs`:** the cap test and the memo in `embeds_by_value`.
- **`types/mod.rs`:** the constants and `instance_over_cap`.
- **`borrow.rs`:** the per-query memo in the three predicates.
- **`own/generics.rs` and `own.rs`:**
  - `Diagnostics` and site spans threaded through the collectors and their callers (`own.rs:532-577`);
  - the `tripped` flag and the early return.
- **Doc comments corrected to state the bound:** the module comment `own/generics.rs:9-10` ("the type
  stage owns E10305") and the termination comment `own/generics.rs:136-145`.

## Error Handling

| Case | Handling | Source |
|---|---|---|
| `g<W<T>>`, `g<T[1]>`, `g<raw T>` inside `g<T>` | E10305 in the type stage | AR-13 |
| `g<i32>`, `g<U, T>` inside `g<T, U>` | Accepted | AR-3, AR-13 |
| Mutual recursion, explicit or inferred | E10305 from the backstop at the closing call | AR-13 |
| `struct L<T> { next: raw L<W<T>>; }` used as `L<i32>` | E10305 from the struct collector at the field type | AR-13 |
| Doubling `P<T, T>` recursion | E10305 from the size cap before memory grows | AR-13, AR-25 |
| 20 nested `dup(…)` calls returning `P<T, T>` | E10305 from the type-stage size cap | PF-009 |
| A declaration chain `Sk<T> { f: S(k-1)<P<T, T>>; }`, 20 deep | E10305 from `embeds_by_value`'s size cap | PF-009 |
| A parameter of a 64-level written generic type | Accepted | AR-10, AR-27 |
| A finite `W<…<i32>…>` value 30 or 64 levels deep passed to a generic function | Accepted, under 10 s | AR-25, PF-008 |

## Measured caps

Measured by task 2.2.3 (2026-12-01) on the debug `clc` after tasks 2.2.1–2.2.2, with temporary
instrumentation after `own::check`'s collection (removed before commit). The instrumentation printed the
function and struct instance counts and, over every instance, the node count of its type arguments
(the type size) and their depth. Inputs: every `.clo` under `spec/tests/corpus`, `spec/tests/run`,
`examples/`, and `benchmarks/` (95 files) for each of the four profiles; the standard library is
measured through the programs that import it (199 runs reached the collection).

| Measure | Largest | Where |
|---|---|---|
| Function instances | 3 | `benchmarks/container/program.clo` (host) |
| Struct instances | 1 | same |
| Function + struct instances | 4 | same |
| Type size of one instance's arguments | 1 | same |
| Depth of one instance's arguments | 1 | same |

**Caps** (AR-25: 10× the largest, with floors): `MAX_INSTANCE_TYPE_SIZE` = max(10, 1,024) =
**1,024**; `MAX_INSTANCES` = max(40, 4,096) = **4,096**; `MAX_INSTANCE_DEPTH` = 96 (AR-27). The
floors decide both caps, so they leave room for programs far more generic than today's corpus.

## Testing Requirements
ST-15..ST-23 and ST-62..ST-64 in [07](07-testing-strategy.md).
