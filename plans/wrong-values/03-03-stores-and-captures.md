# Stores through pointers, and captures: Wrong values and memory errors

> **Document**: 03-03-stores-and-captures.md
> **Parent**: [Index](00-index.md)

## Verifier first (AR-24)

- A slot that holds the old value of a destination is **stale** once the same destination is saved again. Releasing a stale slot is `double release`.
- A store `*p = call(…)` whose call may reach the storage needs the second save. A destination that is no `&name` counts as reachable by every call that gets a `raw`, a writable lend, or runs code that may hold a global `raw`.
- Two seeded defects: a plan with one save for `*p = renew(borrow *p)`, and a plan that releases both saves.

## Stores (R5, R6)

| Issue | Rule |
|---|---|
| #392, AR-12 | the old value is saved again after any call that may reach the storage, not only for `&name` |
| #393 | a move out of `p.x`, `*q` or an element through a pointer counts as a move out of the destination when both may be one storage |
| #395 | a whole `*p` takes part in the comparison of addresses before the source is emptied, for arrays and structs |
| #394 | a returned dereference copies the elements into the result, and the planner empties an owned source |
| #396 | `&x` of an array parameter is the parameter's pointer value, cast to the array's pointer type |

## Captures (R7)

A capture list is read when the lambda is made: each name is a use, so a moved local reports `E10020` with the text of `spec/14`.
