# Statement-end release: Evaluation Order and Temporaries

> **Document**: 03-03-statement-temporaries.md
> **Parent**: [Index](00-index.md)

## Overview

Generated owners must drop at the end of the full expression that created them, in reverse
creation order (spec/04 §3, spec/17:80), without making any program accepted today unsafe or
rejected (AR-8). Conditions release right after each evaluation (AR-3); loops, `return`, and
`defer` follow AR-11 and AR-12; a loop-carried view of a nested owner reports `E10030` (AR-24).
Behaviour: ST-26..ST-40, ST-47, and ST-48.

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
   `codegen/drop.rs:27-39`), and copies it onto every early edge that leaves the full expression
   and onto `Return.releases`, deduplicated by place. Pending entries belong to the statement
   being checked; an element-loop iterable's entries are never pending while its body runs
   (§Element-loop iterables).

Owners keep their `__cl_ownedN` spelling, numbering, and function-top declaration, and are
declared in every lowering pass, speculative ones included, as `materialize_scoped_owner`
already does (`own/lower.rs:7130-7135`) (AR-8, AR-13). Codegen's derived re-fill releases stay
and become null-safe no-ops for a released owner (AR-19).

#### View-carrying statements (AR-8)

`own/statement_owners.rs` records the owners each full expression creates (a floor, like the
release list's) and, when the full expression ends, decides:

- **View-carrying** — the full expression (i) stores a lend-capable value into any assignment
  target (a binding, an element, a field, or a dereferenced `raw` pointer; a `let` initializer
  stores into its binding); (ii) passes a lend-capable value to a `take` parameter, judged by the
  parameter's instantiated type; (iii) returns a lend-capable value; or (iv) passes to a call a
  writable lend (`borrow`) of a place that outlives the statement — a named binding, a field or
  element of one, or a dereferenced pointer — whose type is lend-capable, or a `raw` argument
  whose pointee type is lend-capable. Its owners keep today's placement and timing, unchanged.
- **Otherwise** — its owners are drained, newest first, at that point.

**Lend-capable** is one shared predicate, a free function next to `is_lend_candidate` in
`compiler/src/borrow.rs` (`:108-125`), so the checker and the initializer walk (03-04) use the same
test. Its leaves are `str`, `static str`, `cstring`, slices `T[]`, `raw T`, every handle (`String`
included), and `Box<T>`. It looks through fixed-array elements, the substituted fields of a struct,
`T?`, and every type argument of a generic instance (so a user `Pair<str>` whose fields are
scalars and a `str` is lend-capable through its argument as well as its field), and, inside a
generic body, any type that mentions a type parameter counts. It replaces `may_carry_view`
(`own/lower.rs:4557-4569`) for this decision only. Because handles are leaves and fields are looked
through, a struct with a handle field is lend-capable, so every `Array<T>` is, through its
`Buffer` field (`stdlib/std.mem.clo:11, 23-24`), `Array<i32>` included (coarse, and safe); a fixed
array of scalars such as `i32[4]` and a struct of scalars are not.

Handles are leaves because an audited stdlib wrapper may keep a pointer argument inside the handle
it returns (`openScreen`'s title, `stdlib/std.amiga.intuition.clo:105-115`; `createPublicPort`'s
name, `stdlib/std.amiga.exec.clo:138-146`) or inside a handle it is lent (`audioPlay`'s sample,
`stdlib/std.amiga.audio.clo:55-57`, through the named `borrow audio`). Clause (iv) is limited to
places that outlive the statement because a lend of the statement's own generated owner dies with
the statement: probe WS2/260 passes its temporary `File` by `borrow` to `writeBytes` and must still
close it at the statement's end (ST-31).

#### Full expressions and their drain points

Every full expression is classified first. A view-carrying one keeps today's owner placement
wherever it appears, a condition, step, or `return` included; the drain points below apply to the
others. (A condition cannot store through an assignment, since an assignment has no value,
spec/04 §4, E10217, but it can reach clauses (ii) and (iv) through a call.)

| Full expression | Drain point |
|---|---|
| `let` initializer, expression statement, assignment | after the statement |
| `return e` | after the value is stored, before the cleanup ladder (defers and locals) (AR-12) |
| `if` condition, `switch` scrutinee | after the condition value (or scrutinee value) is computed, before the branch is chosen (AR-3) |
| `while` condition, three-clause `for` middle clause | after each evaluation, before the body and before leaving the loop (AR-3) |
| `do`/`while` condition | after each evaluation, before the next body pass and before leaving the loop (AR-3) |
| `for` step clause | after each evaluation (AR-3) |
| `for` init clause | after the clause (AR-11) |
| element-loop iterable `for (x in E)` | when control leaves the loop statement (§Element-loop iterables); a view-carrying iterable's owners keep today's placement (AR-11) |
| each statement of a `defer` body | after that statement, in every ladder copy (AR-12) |

The condition rule applies to statement temporaries (`__cl_tmpN`) and generated owners alike. When
a condition, scrutinee, or step has temporaries or owners to drain, its value is first stored in a
temporary of its own type (`bool` for a condition; the scrutinee's type, which may be an integer,
an enum, or `bool`, sema/stmt.rs:278-285), then the drain runs, then the branch reads the stored
value; a condition with nothing to drain is emitted as today. A loop header that holds statements
already takes the flat label-and-`goto` form (`loop_shape`, `own/loops.rs:834-850`, keeps the
structured `while (1)` shape printed by `codegen/control.rs:146-180` only for a header with no
statements), so a draining loop condition keeps the form such a loop has today. Nothing from a
non-view-carrying condition is pending while the body runs, so the do-while release copies onto
body returns (`append_condition_releases`, `own/loops.rs:190-265`) hold nothing for it; the copies
are removed only if no view-carrying condition still needs them. Codegen's derived re-fill releases
stay and are null-safe no-ops for drained owners (AR-19).

#### Element-loop iterables (AR-11)

The iterable's statement temporary (the `__cl_tmpN` that `materialize_for_in_iterable` binds,
`own/loops.rs:666`, `own/lower.rs:4906-4909`) and the generated owners its expression creates are
registered as rungs of the scope `check_for_in` pushes around the whole loop
(`own/loops.rs:646-647`), not on the statement release list. The iterable expression is
classified like every full expression: when it is view-carrying
(`for (x in pushGet(borrow outer, view(stringOf("a"))))` hands the view to `outer`, clause (iv)),
its owners keep today's placement and only its temporary becomes a loop-scope rung (ST-37(m)). The existing ladder then releases
them in reverse creation order when control leaves the loop statement: on the normal exit, on
`break` (which unwinds to the loop's floor) and on `return`, after the body's own scopes (their
defers and locals), and never on `continue`, whose floor keeps the loop scope
(`continue_floor = floor + 1`, `:697`). An inner loop's `continue` or `break` therefore never
releases an enclosing loop's iterable.

This also fixes a defect in today's iterable temporary: it is a pending release, so `check_continue`
and `check_break` (`own/statements.rs:1855-1890`) and the return path release it on every early
edge (`own.rs:2253-2262`). An owned iterable is freed by a `continue` before the next iteration and
by a `return` before the body's `defer` reads its element (ST-48(a), (b), (f) segfault today). The
temporary keeps its `TempId` and `__cl_tmpN` spelling.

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
// compiler/src/borrow.rs — the shared lend-capable test, with the struct-field lookup passed in
pub fn is_lend_capable(ty: &Ty, fields: &dyn Fn(&Ty, &str) -> Vec<(String, Ty)>) -> bool;
// compiler/src/own/statement_owners.rs
/// The owners created since the current full expression began.
struct OwnerFloor { start: usize }
/// True when the full expression hands a lend past its end (clauses (i)–(iv)).
fn is_view_carrying(&self, facts: &FullExpressionFacts) -> bool;
/// Drains the owners above `floor`, newest first.
fn drain_owners(&mut self, floor: OwnerFloor);
// compiler/src/own/flow.rs — a scope's own releases, emitted by its ladder after its bindings
pub(super) struct Scope { /* … */ releases: Vec<Release> }
```

Names are final at execution if the code suggests better ones (AR-14). `FullExpressionFacts` is
filled where the store, `take`, return, writable-lend, and `raw`-argument sites are lowered.

### Integration Points
- `check_stmt` (`own/statements.rs:135-160`) opens and closes the floor per statement; the
  condition, step, init, and iterable sites in `own/statements.rs` and `own/loops.rs` open and
  close their own.
- `run_scope_cleanup` (`own.rs:1411-1475`) skips a drained owner and emits a scope's own
  `releases` (the element-loop iterable's) after its bindings, on every path that unwinds the
  scope.
- Every consumer of `Release.temp` handles the owner kind: `ir.rs:76-81, 492, 579-585, 853-881`
  (the deduplication keys on the target); `own.rs:874, 2211-2215` (`has_pending_release`, the
  double-owning-binding guard), `2222-2229, 2253-2262, 2269-2295` (the
  release event names `LoanOwner::Binding` for an owner, `LoanOwner::Temp` for a temporary);
  `own/loops.rs:253`; `codegen/function.rs:1301-1309`; `codegen/cleanup.rs:378, 579, 620, 657,
  734-743`; the unit tests `own/tests.rs:893, 924`. `codegen/program.rs:505` and
  `own/generics.rs:1070` match `ReleaseTemp(_)` and are unaffected.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| A statement that hands a lend onward (clauses (i)–(iv)) | owners keep today's placement | AR-8 |
| An owner whose statement cannot be classified | treated as view-carrying (today's placement) | AR-8 |
| A loop-carried view of a nested owner | `E10030`, "borrow of a compiler-generated owner does not live long enough" (existing message) | AR-24 |
| A runtime fault mid-statement | no ladder, no drain (spec/05 §15) | AR-8 |
| An early exit from an element loop | the loop scope's ladder releases the iterable; `continue` keeps it | AR-11 |
| A contracted `ffi` function that keeps a pointer argument past the call against its contract | outside the guarantee: spec/12 §7 defers `stores` (E90003) | AR-8 |
| A spec test that would change | stop the task and ask the user | AR-21 |

Two accepted programs are use-after-frees today and keep today's placement, so they stay so: a
`defer` body that stores a view of a temporary into a local a later `defer` reads, and a lambda
with a `borrow` capture that stores a view of a temporary into the captured local. They get a
`docs/known-limitations.md` row in Phase 3 and are listed for filing (like AR-25's push leak).

> **Traceability:** AR-3, AR-8, AR-11, AR-12, AR-13, AR-19, AR-21, AR-24, AR-28.

## Testing Requirements
- Spec: ST-26..ST-40, ST-47, and ST-48 (07) on every leg of 07 §Legs.
- Impl: one release per owner per path; no ladder rung for a drained owner; the early-edge copies;
  the loop-scope iterable releases; the speculative-pass owner identity; the AR-8 classification
  per clause and per type-test leaf; the updated pins.
