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
- `Checker::overlay_reached` (`sema/mod.rs:1107`) and `overlay_reached_type` (`types/mod.rs:1044`)
  walk struct fields, elements, and `Box` elements, with a 32-level cutoff and no memo.
- `box_rule_violation_at` (`types/mod.rs:965`) restarts `overlay_reached_type` at every `Box`, so a
  type with two recursive `Box` fields does about 2^32 steps.
- `check_box_element` (`sema/items.rs:349-406`) and the per-instance audit (`own.rs:607,647`) call
  it.

### Proposed Changes
1. **Fact `reaches-overlay`.**
   - Leaf: a struct declared with a `volatile` field (an overlay type).
   - Edges: by-value substituted fields, fixed-array elements, `Box` elements. Not `raw` pointees,
     function types, or slices.
   - Witness: the overlay type's name, the first reached in field order.

   `overlay_reached` and `overlay_reached_type` become `table.overlay_reached(ty) -> Option<String>`.
   The name in E10207's message comes from the witness, so the message is unchanged for every
   program the cutoff did not affect (AR-21).
2. **Fact `box-rule`.** "Some `Box` node reachable from this type has an element that violates a
   rule".
   - Edges, as today: struct fields, elements, `raw`, function signatures, `Box` elements.
   - Per `Box` node, the element predicates:
     - `type_contains_non_static_view` (a tree walk, unchanged, bounded by the type term);
     - `reaches-overlay` of the element (from the engine, not restarted);
     - `contains_closure`.
   - The witness carries the first violation in today's DFS order, so it reports the same code and
     message (E10227, then E10207, then E10306, the order `types/mod.rs:973-993` checks them).

   `box_rule_violation` keeps its signature.
3. **Polymorphic recursion.** Summaries make `struct L<T> { next: Box<L<L<T>>>?; }` finite. The
   declaration is accepted (AR-12). A use reports E10305 from the existing instance collector once
   the collector reaches its bound (the front-end-limits plan's `MAX_INSTANCES` and
   `instance_over_cap`). The by-value form reports E10305 from 03-02 (growing cycle, AR-27).
4. **Report counts.** Each site reports as it does for a shallow type today, for example:
   - a by-value overlay local: one E10207;
   - a by-value overlay parameter: one E10207;
   - a `take b: Box<S>` parameter with a deep overlay: two (the parameter and the `Box` rule).

   The engine changes only whether the answer is found, not where it is reported (AR-21).

## Implementation Details

### New Functions/Methods
- `TypeTable::overlay_reached(&self, ty: &Ty) -> Option<String>`.
- `facts/defs.rs`: `REACHES_OVERLAY`, `BOX_RULE` definitions.

### Integration Points
- `sema/mod.rs:1093-1125` (`check_overlay_value`), `sema/items.rs:349-406` (`check_box_element`),
  `own.rs:599-660` (per-instance audit), `types/mod.rs:960-1069` (callers and the deleted walkers).

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| Overlay by value at any depth | E10207, same site and count as a shallow type | AR-6, AR-21 |
| `Box` element violation at any depth | First violation in today's order | AR-21 |
| Polymorphic recursion through `Box`/`raw` | Declaration accepted; use reports E10305 | AR-12 |
| Polymorphic recursion by value | E10305 once per cycle (03-02) | AR-27 |

## Testing Requirements
- ST-38..ST-45 in [07](07-testing-strategy.md).
- Unit pins:
  - the `reaches-overlay` witness name for corpus overlay types;
  - the `box-rule` order;
  - counters bounded on the binary and 4-ary trees.
