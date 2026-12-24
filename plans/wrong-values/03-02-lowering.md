# Skipped operands and order: Wrong values and memory errors

> **Document**: 03-02-lowering.md
> **Parent**: [Index](00-index.md)

## Skipped operands (R2, AR-28)

| Fix | Where |
|---|---|
| `len` of a part of a call defers the binding of the call's result when the operand may be skipped | `own/lower/value.rs` |
| A returned `&&` or `\|\|` whose right side has an effect becomes a branch, whoever owns what it makes | `own/lower/sequence.rs` |
| `loop_test` returns the block the condition ends in; a loop whose condition branches, or whose inner loop is flat, is flat itself; the temporaries of a condition belong to the loop's scope | `own/loops.rs`, `own/loops/shape.rs` |
| A `take` argument of a type parameter's type is judged as an owner | `own/lower/materialize.rs` |
| The conditional field of a discarded struct conditional is settled inside its arm | `own/lower/discards.rs`, `own/lower/conditionals.rs` |

**The assertion.** While a skippable operand is lowered, the builder counts it, and a statement emitted into the block before the branch stops a debug `clc`. It is a `debug_assert!` with a fixed text. `check_work_needs_branch` and `arm_settles`, which nothing reads afterwards, are deleted.

## Order (R3, AR-29)

One rule replaces the four lists of shapes in `own/lower/value.rs` and `own/sequencing.rs`: **in an eager position, each operand with an effect settles into its temporary before the next operand is lowered; a read is pinned only when a later operand has an effect.** It holds for struct and array literals, arguments, binary operands and `slice`, and in loop conditions, whose statements stand in the loop's head. A read of an array pins the array when a later operand may change it (AR-19). A `volatile` fill is read once (AR-20).

In a skippable position the operand is still deferred; there the first table applies.

## Views and roots (R4, R5)

- `purify_return_value` and the conditional arms move a place out only when the function's return type owns the value. A view of an owned place borrows it.
- The `Member` arm of `cfg_checks.rs` binds the root of a projected literal as `settle_branch_expression` does, so the other fields are released.

## Error handling

| Case | Handling | AR |
|---|---|---|
| A statement before the branch of a skippable operand | debug `clc` stops with a fixed text; exit 101 | AR-28 |
| A shape the rule cannot settle | `IR verifier: nested effect`, as today | AR-18 |
