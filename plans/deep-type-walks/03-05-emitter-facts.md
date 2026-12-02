# Emitter facts: Deep type walks

> **Document**: 03-05-emitter-facts.md
> **Parent**: [Index](00-index.md)

## Overview

The emitter's own walks are moved onto the engine (FR-8):
- the store-order and aliasing walks (#162);
- the global view-storage walk;
- the drop decisions.

After this phase the emitter re-derives no type property by walking struct fields; it reads facts
from the table it already receives, which is the direction of issue #147 (AR-6).

## Architecture

### Current Architecture
- `type_holds_handle_in`, `type_viewable_in`, `type_reaches_storage_in` (`codegen/function.rs:1842,
  1918,1968`):
  - each first runs `self.substitute(ty)`, then walks type arguments **and** substituted fields;
  - a visiting `Vec` answers false on a revisit; there is no memo;
  - #162: `W<…n…<String>>` doubles per level;
  - `views` changes the answer for `str`, `cstring`, and slices.
- `stores_view_storage` (`codegen/program.rs:2921`) walks **declared, unsubstituted** fields on
  purpose (`:2918-2920`).
- `needs_drop` (`codegen/drop.rs:283`) and `owns_drop` (`own.rs:1991`) are the same one-line
  wrapper over `duplicable`. `emits_drop` (`drop.rs:254-280`) is a walk with its own leaf rules
  (`Handle` and `Box` true, a struct when any substituted field is, every array false) and calls
  `needs_drop` per level; the drop-emission family gates each field with `needs_drop`
  (`drop.rs:49,91,168,232`), which is true for an array of owners.

### Proposed Changes
1. **Facts** `holds-handle`, `viewable`, `reaches-storage(views)` (two facts, one per value of
   `views`), each with its walk's exact rules: type-argument edges, field edges, `Box` edges (for
   reaches-storage), and leaf answers per `views` (03-02 §Facts). The key of a concrete answer is
   the **substituted** type, after `tag_closure_instance` (`codegen.rs:924-942`), so one instance's
   answer is never given to another (AR-19). The three walks become one-line calls; their visiting
   stacks go.
2. **`stores_view_storage`** becomes a fact over **declared** fields, keeping today's deliberate
   unsubstituted reading (AR-21).
3. **Drop decisions.**
   - `needs_drop` and `owns_drop` stay the wrappers they are, now over the exact, cached
     `duplicable`, so each field gate costs one lookup.
   - `emits_drop` becomes a fact `emits-drop` with today's rules (the array arm answers false), so
     the scratch-local decision of a struct holding an array of owners is unchanged.
   - The drop-emission family keeps its per-field `needs_drop` gate; its recursion is bounded by the
     drop-helper threshold D from Phase 6 (03-06).
4. **Emission identity.** The expected base/head emitted-C diff of this phase is empty for the
   emission set (01 §Compatibility) (AR-21).
5. **Evaluation order.** The store-order walks decide whether a value is evaluated before an old
   value is released; an exact answer must give the same order as today for every type the old walk
   finished (ST-52, ST-53), and the semantics reviewer checks the change (03-07 §Reviews).

## Implementation Details

### New Functions/Methods
- `TypeTable::{holds_handle, viewable, reaches_storage(ty, views), stores_view_storage, emits_drop}`.
- `codegen/function.rs`: `type_holds_handle`, `type_viewable`, `type_reaches_storage` keep their
  names and call the table with `self.substitute(ty)`.

### Integration Points
- `codegen/function.rs:1810-2010`, `codegen/program.rs:2918-2935`, `codegen/drop.rs:20-290`,
  `own.rs:1991`.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| An answer differs from the old walk for a type the old walk finished | Defect; the fact is fixed, not the expectation | AR-21 |

## Testing Requirements
- ST-50..ST-54, ST-6b, ST-10, ST-12, ST-68, and ST-75 in [07](07-testing-strategy.md).
- Unit pins:
  - old-vs-new answers through the reference module for each `views` value, and for `emits-drop`;
  - substituted keys across two instances of one generic function;
  - counters linear in `W^n`.
