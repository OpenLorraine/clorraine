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
- `needs_drop` (`codegen/drop.rs:283`) duplicates `owns_drop` (`own.rs:1991`); `emits_drop`
  (`drop.rs:254`) calls it per level.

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
   - `needs_drop` answers from `table.duplicable` (now exact) and the view and unknown checks it has
     today.
   - `emits_drop` and the drop-emission family ask the engine once per type through a fact
     `has-drop` instead of calling `needs_drop` per level.
   - `needs_drop` and `owns_drop` are merged only if the base/head emission diff and a unit
     comparison over the corpus types show them identical; otherwise both stay, each answered from
     the engine (AR-21).
4. **Emission identity.** The expected base/head emitted-C diff of this phase is empty for the
   corpus, examples, and benchmarks on all four profiles (AR-21).

## Implementation Details

### New Functions/Methods
- `TypeTable::{holds_handle, viewable, reaches_storage(ty, views), stores_view_storage, has_drop}`.
- `codegen/function.rs`: `type_holds_handle`, `type_viewable`, `type_reaches_storage` keep their
  names and call the table with `self.substitute(ty)`.

### Integration Points
- `codegen/function.rs:1810-2010`, `codegen/program.rs:2918-2935`, `codegen/drop.rs:20-290`,
  `own.rs:1991`.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| An answer differs from the old walk for a type the old walk finished | Defect; the fact is fixed, not the expectation | AR-21 |
| `needs_drop` and `owns_drop` differ on some type | Both stay, each on the engine; the difference is recorded | AR-21 |

## Testing Requirements
- ST-50..ST-54 in [07](07-testing-strategy.md).
- Unit pins:
  - old-vs-new answers over corpus types for each `views` value;
  - substituted keys across two instances of one generic function;
  - counters linear in `W^n`.
