# Ownership-stage facts: Deep type walks

> **Document**: 03-04-ownership-facts.md
> **Parent**: [Index](00-index.md)

## Overview

Moves these predicates onto the engine, uncapped and exact (FR-7):
- the borrow predicates;
- the raw-pointer search;
- the view-carrier walks the ownership stage uses.

The owner reopened the borrow cutoff because every `Box`-recursive type reaches it (AR-9) and
removed the raw-pointer search's cap of 8 (AR-10). The answers change only where a cutoff answered
"yes" cautiously; each such change is pinned and reviewed (AR-18, AR-21).

## Architecture

### Current Architecture

| Predicate | File:line | Today |
|---|---|---|
| `can_hold_view`, `can_hold_pointer`, `is_lend_capable` | `borrow.rs:166-283` | follow type arguments and substituted fields (supplied by a `fields` closure) and `Box`; `(Ty, depth)` memo per query; past depth 32 answer **true** |
| `holds_raw_pointer` | `own/statement_owners.rs:401` | type arguments and fields; past depth 8 answers **true**; no memo |
| `may_carry_view` | `own/lower.rs:4898` | substituted fields and fixed-array elements; no bound, no memo |
| `has_owned_viewable_storage`, `may_view_from_storage` | `own/call_check.rs:1581,1600` | fields and elements; no bound, no memo |

Callers:
- `own/statement_owners.rs:241-308` and `:467`;
- `own/program.rs:1238`;
- `codegen/program.rs:1227`;
- about 37 callers of `may_carry_view`, and the `call_check.rs` frame-owner logic.

All of them pass the table's substituted fields today; the implementation task confirms this for
each `fields` closure before removing the parameter.

### Proposed Changes
1. **One fact per predicate**, each with its exact leaf rules: `Param`/`Unknown` answers,
   type-argument edges, `Box` edges, view leaves (03-02 §Facts). Where the old answer at depth was
   the cautious "true", the new answer is the exact one.
2. **APIs.**
   - `borrow::is_lend_capable(ty, fields)`, `can_hold_view(ty, fields)`, and
     `can_hold_pointer(ty, fields)` become `table.is_lend_capable(ty)`, `table.can_hold_view(ty)`,
     and `table.can_hold_pointer(ty)`. The `fields` closure parameter is removed once every caller
     is shown to pass the table's substituted fields.
   - `borrow.rs` keeps its non-recursive helpers (`is_view_like`, `is_elided_view`).
   - The `LEND_CAPABLE_DEPTH` constant, the `Memo`, and the false comment at `borrow.rs:131-135` go
     (AR-9, AR-25).
3. **`holds_raw_pointer`** becomes `table.holds_raw_pointer(ty)`; `RAW_SEARCH_DEPTH` goes (AR-10).
   Uncapped, its rules are exactly `can_hold_pointer`'s (`raw`, `Param`, and `Unknown` true; arrays
   including slices, `Box`, type arguments, and substituted fields followed;
   `own/statement_owners.rs:401-418`, `borrow.rs:230-252`), so both wrappers read one fact.
4. **`may_carry_view`, `has_owned_viewable_storage`, `may_view_from_storage`** become facts. Their
   `self.instance_fields` reads are the substituted fields the engine already follows.
5. **Behavior change, by construction.**
   - A deep type that holds no view now answers "cannot hold a view", where the cutoff said "can".
   - A type deeper than 8 levels that holds no `raw` pointer now answers "holds no raw pointer".

   Owners in such programs may be released earlier (statement end instead of scope end). That is
   what the spec says for a type without a view (`spec/03-ownership.md` D5). Every such program in
   the test matrix is pinned with a drop-tracing fixture and runs ASan clean (AR-9, AR-10, AR-24).

## Implementation Details

### New Functions/Methods
- `TypeTable::{is_lend_capable, can_hold_view, can_hold_pointer, holds_raw_pointer, may_carry_view,
  has_owned_viewable_storage, may_view_from_storage}`, each `(&self, ty: &Ty) -> bool`.
- `facts/defs.rs`: one definition per predicate, `holds_raw_pointer` and `can_hold_pointer` sharing
  one.

### Integration Points
- `own/statement_owners.rs`, `own/program.rs`, `own/lower.rs`, `own/call_check.rs`,
  `codegen/program.rs:1227`, and `borrow.rs`. Each old walk first moves into the `#[cfg(test)]`
  reference module (07 §Old-vs-new comparisons), in the task that replaces it.
- `borrow.rs`'s tests move to `facts` tests. The `memo_tests` (`borrow.rs:452-572`) pass a made-up
  `fields` closure, so they are rewritten to build their types from source; their expectations stay,
  except `should_answer_a_deep_type_conservatively_and_quickly` (`:559-571`), which pins the cutoff's
  `true` for `W^63<i32>` and is inverted to the exact `false` (AR-9).

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| A caller's `fields` closure is not the table's substituted fields | Stop and record it; the closure stays for that caller | AR-21 |
| An answer changes for a type at or under the old cutoff | Treated as a defect: the fact must reproduce the walk | AR-21 |
| An answer changes past the old cutoff | Intended; pinned with a drop-order fixture and ASan | AR-9, AR-10 |

## Testing Requirements
- ST-46..ST-49 and ST-67b in [07](07-testing-strategy.md).
- Unit pins:
  - the old-vs-new comparison through the reference module (07 §Old-vs-new comparisons);
  - the borrow module's tests carried over as described above, with the one inversion;
  - deep `Box` lists answering exactly.
