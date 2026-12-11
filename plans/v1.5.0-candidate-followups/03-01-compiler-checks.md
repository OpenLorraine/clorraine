# Compiler Checks: v1.5.0 Candidate follow-ups

> **Parent**: [Index](00-index.md)

## Raw-store temporary view stopgap (R1; AR-02, AR-03)

- In the non-self-copy raw-store branch of `check_assign`, after the stored value is lowered for a view-like target, inspect the lowered value. Report `E10030` at the value span when it names a compiler-generated owner that will not live until the function returns. That means a temp in `lowered_temp_owners`, or a binding from `lowered_owner_bindings` whose scope is not the function body scope. Use the existing lowering result and do not change it.
- Report once per store, with the `E10030` registry template and `owner_subject`'s generated-owner phrase (AR-03). A rejected store must emit no C: the error stops the compile as other ownership errors do.
- Leave unchanged the view stores whose backing is a place, a static literal, or an owner already in the body scope (the keep-owner path), plus owning-target stores (`raw String`) and templates (#289).

## Raw parameter pointee writes (R2; AR-04)

- Add a first-hop helper beside `writes_through_raw_global`: true when the binding's own type is `raw` and the projections are non-empty. In `write_place`, skip only the `E10024` read-only-parameter report when it holds. The `E10023` `const` report is unchanged (AR-05).
- No lowering change: the accepted store reaches the existing raw-pointer member path (`q->f = …`).

## Prefix on a bare dereference target (R3; AR-06)

- At `compiler/src/own/expr.rs:1971-1977`, set `prefixed` from `has_unsafe_prefix(target)` alone and update the comment. The right-hand side keeps its own `unsafe` judgment (the Phase 2 ordinary read walk).
- Verify that the accepted spellings' function bodies are byte-identical to the block form (ST-05).
