# Compiler Checks: v1.5.0 Candidate follow-ups

> **Parent**: [Index](00-index.md)

## Raw-store temporary view stopgap (R1; AR-02, AR-03)

- Judge the **final** lowered stored value on every store path whose target crosses a raw pointer into a view-like element. Those paths are the non-self-copy explicit-dereference branch (view arm and whole-array `consume_place` arm), `emit_indexed_store`, and `emit_assigned` for constant indexes and members (`expr.rs:2518-2528`). Detect the crossing from the target expression's base types (a base whose type is `raw`), not from the projection type walk. Classify the root: a frame-local binding rejects the generated owners in `lowered_owner_bindings` that are not marked kept. Every other root (global, parameter or capture, call result, other pointer expression) rejects every generated owner. Skip a store the existing caller-slot or global escape check already rejects, so it keeps one report (`expr.rs:2382-2392`; the global store sites `:2776`, `:2786`). Add the `lowered_temp_owners` half only if an ST-01 shape reaches it. Use the existing lowering result and do not change it.
- Mark kept owners on the `Binding` (a boolean field) in `move_binding_to_body_scope`, which has four callers (`lower.rs:5162`, `:5701`, `:7394`, `:7428`). Split its combined early return at `:7517`: a `defer` body keeps no owner, and the mark is set before the body-scope early return. Keeping the mark on the binding makes lambda lowering's save and restore of `bindings` (`:2005`) carry it. This changes no lowering output.
- Report once per store as `borrow of a compiler-generated owner does not live long enough` (AR-03). A rejected store emits no C: an ownership error stops the compile before C is written (`place.rs:4162-4167`).
- Leave unchanged the view stores whose backing is a place or a static literal, and a body-scope (kept) owner at a frame-local root (the keep-owner oracle; AR-13). Owning-target stores (`raw String`) and templates (#289) are also unchanged.

## Raw parameter pointee writes (R2; AR-04)

- Add a first-hop helper beside `writes_through_raw_global`: true when the binding's own type is `raw` and the projections are non-empty. In `write_place`, skip only the `E10024` read-only-parameter report when it holds; this covers plain and `const`-mode parameters (AR-04). Copy captures keep sema's `E10402`. The `E10023` report for a `const` local is unchanged (AR-05). Land R2 together with R1's parameter-root rule (PF-002).
- No lowering change: the accepted store reaches the existing raw-pointer member path (`q->f = …`).

## Prefix on a bare dereference target (R3; AR-06)

- At `compiler/src/own/expr.rs:1971-1977`, set `prefixed` from `has_unsafe_prefix(target)` alone and update the comment. The right-hand side keeps its own `unsafe` judgment (the Phase 2 ordinary read walk).
- The accepted spellings run with the same result as their block twins (ST-05). The C comparison with `#line` removed is ST-07 evidence.
