# Field moves out of temporaries: Front-end limits and checks

> **Document**: 03-04-temporary-field-moves.md
> **Parent**: [Index](00-index.md)

## Overview

Closes ASM-WS2-002 (#90 item) by spec ruling (AR-20, AR-29). A field path may be moved out of a
temporary. The compiler already accepts these moves, releases the rest of the temporary exactly once,
and is ASan-clean (02 §Gap 4). The work is the spec text, spec tests that pin acceptance and the
E10026 boundary, and the known limitations (FR-7).

The spec keeps the general rule that a statement temporary is released when its statement ends
(PF-040, `spec/17-codegen.md:80,225`). Today the compiler releases the rest of the temporary later,
at scope or function exit; only `return mk().a` releases at its statement. By owner ruling (AR-29)
this plan does not change that. It is recorded as a known limitation (#157) and is not pinned by the
spec tests.

## Spec amendments (AR-20, AR-29)

| File | Change |
|---|---|
| `spec/03-ownership.md` §4 (prose `:146`, rule row `:150`) | A partial move takes one of two forms. It can take one top-level field out of an owned local or a `take` parameter. It can also take a field path (one or more `.` projections) out of a temporary: a call result, a conditional, a struct literal, or an `unsafe` expression. As for every statement temporary, the rest of the temporary is released when its statement ends, its remaining fields in declaration order (O2). A path that indexes (`xs[0].a`, `mka()[0].a`) is an element move and stays E10026. The section gains one example (`let t: String = mk().a;`). |
| `spec/07-structs.md` §4: STR-11 (`:106`), STR-12 (`:107`), examples (`:116-117`), E10026 row (`:285`) | STR-11 states the same rule. STR-12 becomes "Nested-path moves of an owned local or `take` parameter, and element moves, are deferred to a later version". The examples gain one accepted temporary line. The E10026 row reads as in the next row. |
| `spec/14-diagnostics.md:57`, `spec/16-borrow-rules.md:208` | The E10026 trigger becomes "Partial move that is neither a top-level field of an owned local or `take` parameter nor a field path out of a temporary". The first line (`partial moves are limited to top-level fields in v1`) and the help stay. E10026 still fires only on owned-local nested paths and element moves, where that line stays accurate, so the compiler message and the golden are unchanged. |
| `spec/decisions.md` O4 (`:82`) | Adds the temporary case and its release rule. |

E10026 keeps every case it covers today:
- nested paths of an owned local (`spec/tests/compile-fail/E10026_nested_partial_move.clo`, unchanged);
- element moves, including an element of a call result (`mka()[0].a`);
- a field of a borrowed or viewed place.

## Code

No lowering change (AR-29). The ownership pass already accepts and lowers these moves
(`own/lower.rs:6066-6080`). The red phase (task 4.1.2) runs every case under host AddressSanitizer.
If an admitted shape is rejected, leaks, or is released twice, that is new evidence against AR-20:
the task is marked `[!]` and goes back to the owner. It is not fixed inside this phase.

## Known limitations (task 4.3.1)

- **Late release.** The §8 statement-owner row (`docs/known-limitations.md:308`) also names field
  moves out of temporaries: the rest of the temporary is released at scope or function exit (in a
  loop, when the next iteration refills it), not when the statement ends (#157).
- **Array-literal element.** A new §8 row: `[mk(1)][0].a` (a field out of an element of an
  array-literal temporary) is accepted, although the amended spec makes it an element move (#150).
- **Existing deviations.** The §8 rows for #108, #110, and #136 (module-initializer and conditional
  leaks of a temporary's other fields) are named as deviations of the new rule.

## Error Handling

| Case | Result | Source |
|---|---|---|
| `let t: String = mk().a;` | Accepted; `mk()`'s other owned fields are released exactly once | AR-20, AR-29 |
| `mk().p.a`, `(c ? p1 : p2).a`, `Pair { … }.a`, `pp.dot().a`, `(unsafe mk()).a` | Accepted, same release rule | AR-20 |
| As an argument, a return value, or a field initializer | Accepted | AR-20 |
| Generic `mk<T>(x, y).a` with `T` a handle | Accepted per instance | AR-20 |
| `let x: String = job.inner.name;` (owned local, nested) | E10026 (unchanged) | AR-20 |
| `xs[0].a` (element of a local array); `mka()[0].a` (element of a call result) | E10026 (unchanged) | AR-20 |
| `[mk(1)][0].a` | Accepted today; known limitation (#150) | PF-014 |

## Testing Requirements
- ST-37..ST-44 and ST-69 in [07](07-testing-strategy.md).
- Host AddressSanitizer for every accepted shape.
- The suite's `Tok` fixture is copied from `evaluation_order_and_temporaries_spec_test.rs:895-962`.
