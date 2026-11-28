# Statement-end release: Evaluation Order and Temporaries

> **Document**: 03-03-statement-temporaries.md
> **Parent**: [Index](00-index.md)

## Overview

Generated owners must drop at the end of the full expression that created them, in reverse
creation order (spec/04 §3, spec/17:80), without making any program accepted today unsafe or
rejected (AR-8). Conditions release right after each evaluation (AR-3); loops, `return`, and
`defer` follow AR-11 and AR-12; a loop-carried view of a nested owner reports `E10030` (AR-24).
Behaviour: ST-26..ST-40 and ST-47.

## Architecture

### Current Architecture
02 §Temporaries: owners live in the function body scope; statement temporaries already drain per
statement; conditions drain after the whole statement or at re-fill.

### Proposed Changes

#### The release list names owners too

The per-statement release list (`pending_releases`, `compiler/src/own.rs:865-874, 2222-2295`)
and the IR release entries it produces (`Statement::ReleaseTemp`, `Return.releases`, the early-edge
copies; `compiler/src/ir.rs:76-81, 492, 579-585, 853-881`) gain an entry kind for a generated
owner's binding next to the existing temp entry. Draining an owner:

1. removes the binding from its scope's cleanup order and from the flow state, so no ladder rung
   or scope-end drop is emitted for it;
2. records a release event for the binding, so liveness sees it (`own/liveness.rs:364-395`);
3. emits the release where the drain runs, null-safely (drops already zero their place,
   `codegen/drop.rs:27-39`), and copies it onto every early edge and onto `Return.releases`,
   deduplicated by place.

Owners keep their `__cl_ownedN` spelling, numbering, and function-top declaration, and are
declared in every lowering pass, speculative ones included, as `materialize_scoped_owner`
already does (`own/lower.rs:7130-7135`) (AR-8, AR-13). Codegen's derived re-fill releases stay
and become null-safe no-ops for a released owner (AR-19).

#### View-carrying statements (AR-8)

`own/statement_owners.rs` records the owners each full expression creates (a floor, like the
release list's) and, when the full expression ends, decides:

- **View-carrying** — the full expression (i) stores a value whose type may hold a view or pointer
  into a binding, element, or field; (ii) passes such a value to a `take` parameter, judged by the
  parameter's instantiated type; or (iii) returns such a value. Its owners keep today's placement
  and timing, unchanged.
- **Otherwise** — its owners are drained, newest first, at that point.

"May hold a view or pointer" is `may_carry_view` (`own/lower.rs:4557-4569`) extended to `raw T`,
`T?` and `Box<T>` of such a type, and, inside a generic body, any type that mentions a type
parameter.

#### Full expressions and their drain points

| Full expression | Drain point |
|---|---|
| `let` initializer, expression statement, assignment | after the statement |
| `return e` | after the value is stored, before the cleanup ladder (defers and locals) (AR-12) |
| `if` condition, `switch` scrutinee | after the condition value (or scrutinee value) is computed, before the branch is chosen (AR-3) |
| `while` condition, three-clause `for` middle clause | after each evaluation, before the body and before leaving the loop (AR-3) |
| `do`/`while` condition | after each evaluation, before the next body pass and before leaving the loop (AR-3) |
| `for` step clause | after each evaluation (AR-3) |
| `for` init clause | after the clause, under the AR-8 classification (a view-storing `let` keeps its owners) (AR-11) |
| element-loop iterable `for (x in E)` | after the loop statement (AR-11) |
| each statement of a `defer` body | after that statement, in every ladder copy (AR-12) |

The condition rule applies to statement temporaries (`__cl_tmpN`) and generated owners alike. A
condition's value is first stored in a `bool` (a scrutinee's in its integer type), then the drain
runs, then the branch reads the stored value. For loops this fits the existing
`while (1) { fills; test; if (!c) break; body }` form (`own/loops.rs:828-833`). Nothing from a
condition is pending while the body runs, so the do-while release copies onto body returns
(`append_condition_releases`, `own/loops.rs:190-265`) hold nothing and are removed; codegen's
derived re-fill releases stay and are null-safe no-ops for condition owners (AR-19).

#### Conditionally created owners

An owner created inside an `&&`/`||` right operand or a `?:` arm exists on some paths only. It is
declared empty at function top and released null-safely at the drain point, so an unevaluated
path releases nothing (AR-8; the AR-5 rule of `runtime-value-integrity`).

#### Nested owners behind a loop-carried view (AR-24)

When a view stored past its statement is backed by a scoped owner (`materialize_scoped_owner`,
the String-to-`str` conversion path), the view binding carries that owner's loan whether or not the
producing call has nested generated owners in its arguments, so liveness reports `E10030` exactly as
for the single-level form (`u = stringOf("m")`). The first task of this step locates why the nested
form loses the loan (the probe in 02 §Gap 4 is its red test) before changing it.

#### `E10035` names a user local (AR-28)

The local-owner judgment at a `return` (`own/statements.rs:2390-2410`, and its generic-instance
twin `own/instance_check.rs:1371`) takes its name from the binding that owns the view. When that
binding is a generated owner, it names instead the user local the returned value derives through
(the `ys` of `ys[0] = mk("xy").v; return ys[0];`), as the existing rule does for
`let names: str[1] = [mk().v]; return names;`. With no such local the site is already the
generated-owner `E10030`. The code, count, and position of every other report are unchanged.

#### Interaction with the order rule

Pins of owned operands (03-02 §Pin form) create owners at their own position; they join the same
floor and drain with the statement. An adopted pin is excluded from the drain (03-02).

## Implementation Details

### New Types/Interfaces

```rust
// compiler/src/ir.rs — a release entry names a statement temporary or a generated owner's place
// (a `PlaceBase::Local` of a generated local; `emit_drop` already accepts any place)
pub enum ReleaseTarget { Temp(TempId), Owner(Place) }
// compiler/src/own/statement_owners.rs
/// The owners created since the current full expression began.
struct OwnerFloor { start: usize }
/// True when the full expression hands a view or pointer past its end.
fn is_view_carrying(&self, facts: &FullExpressionFacts) -> bool;
/// Drains the owners above `floor`, newest first.
fn drain_owners(&mut self, floor: OwnerFloor);
```

Names are final at execution if the code suggests better ones (AR-14). `FullExpressionFacts` is
filled where the store, `take`, and return sites are lowered.

### Integration Points
- `check_stmt` (`own/statements.rs:135-160`) opens and closes the floor per statement; the
  condition, step, init, and iterable sites in `own/statements.rs` and `own/loops.rs` open and
  close their own.
- `run_scope_cleanup` (`own.rs:1411-1475`) skips a drained owner.
- Codegen: `ReleaseTemp` rendering (`codegen/function.rs:1301-1309`), the return path
  (`codegen/cleanup.rs:374-536, 734-743`), and the early-edge copies handle the owner kind.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| A statement that hands a view onward | owners keep today's placement | AR-8 |
| An owner whose statement cannot be classified | treated as view-carrying (today's placement) | AR-8 |
| A loop-carried view of a nested owner | `E10030`, "borrow of a compiler-generated owner does not live long enough" (existing message) | AR-24 |
| A runtime fault mid-statement | no ladder, no drain (spec/05 §15) | AR-8 |
| A spec test that would change | stop the task and ask the user | AR-21 |

> **Traceability:** AR-3, AR-8, AR-11, AR-12, AR-13, AR-19, AR-21, AR-24, AR-28.

## Testing Requirements
- Spec: ST-26..ST-40 and ST-47 (07) on host debug and release, `RDC_ASAN`, `RDC_UBSAN`, hosted-amiga and
  hosted-amiga-13 under `vamos`, vbcc build-only.
- Impl: one release per owner per path; no ladder rung for a drained owner; the early-edge copies;
  the speculative-pass owner identity; the AR-8 classification per clause; the updated pins.
