# Field moves out of temporaries: Front-end limits and checks

> **Document**: 03-04-temporary-field-moves.md
> **Parent**: [Index](00-index.md)

## Overview

Closes ASM-WS2-002 (#90 item) by spec ruling (AR-20): a field may be moved out of a temporary,
and the rest of the temporary is released when its statement ends. The compiler already accepts
these moves (02 §Gap 4); the work is the spec text, spec tests that pin the shapes and their
release points, and any code change those tests show is needed (FR-7).

## Spec amendments (AR-20)

| File | Change |
|---|---|
| `spec/03-ownership.md` §4 | prose and rule row: a partial move takes one top-level field out of an owned local or a `take` parameter, **or one field, at any depth, out of a temporary** (a call result, a conditional, a struct or array literal, an `unsafe` block); the rest of the temporary is released when its statement ends, in reverse creation order; one example |
| `spec/07-structs.md` §4, STR-11, the E10026 row (`:285`) | same rule; E10026 now reads "Partial move outside a top-level field of an owned local or `take` parameter, or out of a place that is not a temporary" |
| `spec/decisions.md` O4 | adds the temporary case |
| `spec/16-borrow-rules.md:208` | E10026 row text as in spec/07 |
| `spec/14-diagnostics.md:57` | E10026 trigger text as in spec/07; first line and help unchanged |

E10026 keeps every case it covers today: nested paths of an owned local
(`spec/tests/compile-fail/E10026_nested_partial_move.clo`, unchanged), element moves, and a field of
a borrowed or viewed place.

## Code

No change is planned: the ownership pass already lowers these moves (`own/lower.rs:6066-6080`) and
R2 releases statement temporaries at statement end. If a spec test shows the remainder released
later than its statement, or a shape rejected, the fix goes in `own/lower.rs` /
`own/statement_owners.rs` within this phase (FR-7).

## Error Handling

| Case | Result | AR |
|---|---|---|
| `let t: String = mk().a;` | accepted; `mk()`'s other owned fields released at the end of the statement | AR-20 |
| `mk().p.a`, `(c ? p1 : p2).a`, `Pair { … }.a`, `pp.dot().a`, `unsafe { mk() }.a` | accepted, same release rule | AR-20 |
| as an argument, a return value, a field initializer | accepted | AR-20 |
| generic `mk<T>(x, y).a` with `T = String` | accepted per instance | AR-20 |
| `let x: String = job.inner.name;` (owned local, nested) | E10026 (unchanged) | AR-20 |
| `xs[0].a` (element) | E10026 (unchanged) | AR-20 |

## Testing Requirements
ST-37..ST-44 in [07](07-testing-strategy.md); host AddressSanitizer for every accepted shape.
