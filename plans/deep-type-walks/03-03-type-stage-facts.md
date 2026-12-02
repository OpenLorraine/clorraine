# Type-stage facts: Deep type walks

> **Document**: 03-03-type-stage-facts.md
> **Parent**: [Index](00-index.md)

## Overview

Moves the type stage's remaining walks onto the engine (FR-6):
- the by-value overlay check (E10207);
- the `Box` element rules (E10227, E10207, E10306).

This fixes:
- the binary-tree hang (#168);
- the polymorphic-recursion hangs (AR-12);
- the deep overlay and `Box` cases that are accepted today (02 Gap 1).

## Architecture

### Current Architecture
- `Checker::overlay_reached` (`sema/mod.rs:1107-1128`) and `overlay_reached_type`
  (`types/mod.rs:1044-1069`) walk struct fields, every array element (fixed and slice), and `Box`
  elements, with a 32-level cutoff and no memo; both stop at `raw`.
- `box_rule_violation_at` (`types/mod.rs:965-1018`) restarts `overlay_reached_type` at every `Box`,
  so a type with two recursive `Box` fields does about 2^32 steps.
- `check_box_element` (`sema/items.rs:390-415`, called at `:350`) and the per-instance audit
  (`own.rs:599-660`) call it.

### Proposed Changes
1. **Fact `reaches-overlay`.**
   - Leaf: a struct declared with a `volatile` field (an overlay type).
   - Edges, exactly as today: by-value substituted fields, every array element (fixed and slice),
     `Box` elements. Not `raw` pointees or function types. `func f(x: Ov[])` keeps its E10207.

   `overlay_reached` and `overlay_reached_type` become `table.overlay_reached(ty) -> Option<String>`.
   The name in E10207's message is the report-time witness (03-02 §Witnesses at report time), so the
   message is unchanged for every program the cutoff did not affect, including an overlay reached
   through a type argument before a declared one (`Q<Ov2>` reports `'Ov2'`) (AR-21).
2. **Element facts.** `type_contains_non_static_view` and `contains_closure` become facts with the
   same leaf rules as today (they follow the written term, and `Array`'s argument for views); a
   `Param` contributes a dependency, so a summary can say "the `Box<T>` field violates the rule when
   `T` is a non-static view".
3. **Fact `box-rule`.** "Some `Box` node reachable from this type has an element that violates a
   rule".
   - Edges, as today: struct fields, array elements, `raw`, function signatures, `Box` elements.
   - At each `Box` node with element X, the node satisfies the fact when non-static-view(X),
     reaches-overlay(X), or contains-closure(X) holds, or when box-rule(X) does. When X is a
     parameter, these become the summary's dependencies `(non-static-view, i)`,
     `(reaches-overlay, i)`, `(contains-closure, i)`, and `(box-rule, i)` (03-02 §Declaration graph
     and summaries). `Holder<T> { b: Box<T>; }` used as `Holder<str>` therefore reports E10227, as
     the spec suite requires (`v11_language_surfaces_spec_test.rs:963-972`).
   - The report-time witness visits each `Box` node's element tests in today's order (E10227, then
     E10207, then E10306, `types/mod.rs:973-993`) before its element, and builds the message from
     the concrete node: E10306 keeps `inner.display()`.

   `box_rule_violation` keeps its signature and returns the witness's code and message.
4. **Polymorphic recursion.** Summaries make `struct L<T> { next: Box<L<L<T>>>?; }` finite. The
   declaration is accepted (AR-12). A use reports E10305 from the existing instance collector once
   the collector reaches its bound (the front-end-limits plan's `MAX_INSTANCES` and
   `instance_over_cap`). The by-value form reports E10305 from 03-02 (an expanding cycle, AR-27),
   with or without a use.
5. **Report counts.** Each site reports as it does for a shallow type today, for example:
   - a by-value overlay local: one E10207;
   - a by-value overlay parameter: one E10207;
   - a `take b: Box<S>` parameter with a deep overlay: two (the parameter and the `Box` rule);
   - a recursive `struct N { s: S0; next: Box<N>?; }` with `take x: Box<N>`: three (the `next`
     field's `Box<N>?`, the parameter, and its `Box`).

   The engine changes only whether the answer is found, not where it is reported (AR-21).

## Implementation Details

### New Functions/Methods
- `TypeTable::overlay_reached(&self, ty: &Ty) -> Option<String>`,
  `TypeTable::box_rule_violation(&self, ty: &Ty) -> Option<(&'static str, String)>`.
- `facts/defs.rs`: `REACHES_OVERLAY`, `NON_STATIC_VIEW`, `CONTAINS_CLOSURE`, `BOX_RULE`
  definitions; `facts/witness.rs`: the overlay and `Box` rule witnesses.

### Integration Points
- `sema/mod.rs:1092-1128` (`check_overlay_value`), `sema/items.rs:390-415` (`check_box_element`),
  `own.rs:599-660` (per-instance audit), `types/mod.rs:953-1069` (callers and the deleted walkers;
  each old walker first moves into the `#[cfg(test)]` reference module, 07 §Old-vs-new comparisons).

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| Overlay by value at any depth, including through a slice | E10207, same site, count, and name as a shallow type | AR-6, AR-21 |
| `Box` element violation at any depth or through a type argument | First violation in today's order, today's message | AR-21 |
| Polymorphic recursion through `Box`/`raw` | Declaration accepted; use reports E10305 | AR-12 |
| Polymorphic recursion by value | E10305 once per cycle (03-02), with or without a use | AR-27 |

## Testing Requirements
- ST-38..ST-45, ST-36b, ST-70, and ST-71 in [07](07-testing-strategy.md).
- Unit pins:
  - the `reaches-overlay` witness name for corpus overlay types and for `Q<Ov2>`;
  - the `box-rule` order and messages, including E10306's element display;
  - counters bounded on the binary and 4-ary trees;
  - old-vs-new answers and witnesses through the reference module.