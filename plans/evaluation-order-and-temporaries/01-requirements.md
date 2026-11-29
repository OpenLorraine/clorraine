# Requirements: Evaluation Order and Temporaries

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

The compiler must make the emitted C follow the evaluation and lifetime rules of the frozen spec:
operands in source order (spec/04 §3), temporaries released at the end of the statement that
created them in reverse creation order (spec/04 §3, spec/17:80, spec/03:189, D5, PF-040), and
integer `++`/`--` defined at the limit in every position (spec/04 §5, spec/17 §14). The behaviour
is the same on every profile and both build modes. This document owns the requirements; the
design is in the 03 documents and the expected behaviour in 07.

## Terms

Per AR-13:

| Term | Meaning |
|---|---|
| Statement temporary | A compiler temporary `__cl_tmpN` (an IR `TempId`), already released per statement |
| Generated owner | A compiler-generated local `__cl_ownedN` that owns a call result, guard carrier, or literal-read base |
| Module-init temporary | A local `__cl_itmpN` of a `cl_init_<module>` function |
| Full expression | A `let` initializer, an expression statement, `return e`, an `if`/`while`/`do`/`for` condition, a `switch` scrutinee, a `for` step clause, a `for` init clause, an element-loop iterable. The condition of `?:`, `&&`, `||`, `!`, and `assert` is an operand of its enclosing full expression, not a full expression of its own |
| Pin | Evaluate an operand into a temporary at its own position, so later operands cannot run before it |
| Lend-capable type | A type that can hold a view, pointer, or handle: `str`, `static str`, `cstring`, `T[]`, `raw T`, a handle, `Box<T>`, or a fixed array, struct, `T?`, or generic instance that contains one through an element, a field, or a type argument (every `Array<T>` counts, through its `Buffer` handle field); inside a generic body, a type that mentions a type parameter. `i32[4]` and a struct of scalars are not (AR-8 as amended) |
| View-carrying statement | A full expression that (i) stores a lend-capable value into any assignment target, (ii) passes one to a `take` parameter, (iii) returns one, or (iv) passes a writable lend of a lend-capable place that outlives the statement, or a `raw` argument whose pointee is lend-capable (AR-8 as amended) |

## Functional Requirements

### Must Have

- [ ] **FR-1 Order.** Every ordered construct of spec/04 §3 evaluates its operands in source
  order in the emitted C: call callee, receiver, and arguments; closure-call and intrinsic
  arguments; non-short-circuit binary operands; index base then index; struct and array literal
  operands; assignment target location then value; compound assignment's target location, old
  value, then right side (AR-6, AR-9). This includes runtime checks of a later operand (AR-6),
  reads of state a later operand changes (AR-6), `take` moves and writable lends (AR-9), volatile
  accesses (AR-6), and every context: eager, `&&`/`||` right operands, `?:` arms, and loop
  conditions (AR-15).
- [ ] **FR-2 Assignment.** An assignment evaluates its right side before it releases the old
  value of the target (AR-4).
- [ ] **FR-3 Statement-end release.** A generated owner created by a full expression that is not
  view-carrying is released at the end of that full expression, in reverse creation order, on
  every path (AR-8). A view-carrying statement keeps today's owner placement (AR-8).
- [ ] **FR-4 Conditions.** Owners and statement temporaries created by an `if`, `while`, `do`, or
  `for` condition, a `for` step clause, or a `switch` scrutinee are released right after each
  evaluation, before the body runs or control leaves the statement (AR-3), unless that condition,
  scrutinee, or step is view-carrying, in which case it keeps today's placement (AR-8).
- [ ] **FR-5 Loops, return, defer.** An element-loop iterable's temporary and owners are released
  when control leaves the loop statement — at its normal end, on `break`, and on `return` after the
  body's scopes — and never on `continue`; an inner loop's exit never releases an enclosing loop's
  iterable (AR-11). A view-carrying iterable expression keeps today's placement for its owners; its
  temporary is still released by the loop's scope. A `for` init clause is its own full expression (AR-11). A `return` statement's
  owners release after the value is stored and before the cleanup ladder unless the `return` is
  view-carrying; each `defer`-body statement releases its own at its end (AR-12).
- [ ] **FR-6 Nested owner behind a loop-carried view.** A view stored past its statement inside a
  loop, whose backing is a scoped owner (the String-to-`str` conversion of a call result) and whose
  producing call has generated owners in its arguments (`u = stringOf($"m{i}")`), reports
  `E10030` exactly where its single-level form (`u = stringOf("m")`) does (AR-7b, AR-24). A view
  stored by a view-carrying statement outside that shape (ST-37) stays accepted.
- [ ] **FR-7 Value-position updates.** A value-position `++`/`--` on an integer place wraps
  through the unsigned form; the place is evaluated once (AR-1, AR-10). Floats keep the C
  operator (AR-10).
- [ ] **FR-8 Statement update through a dereference.** `(*q)++;`, `(*p())--;`, and the other
  statement updates through a dereference update the place, once (AR-7a).
- [ ] **FR-9 Module initializers.** FR-1, FR-7, and a release of each initializer's module-init
  temporaries after that initializer's own store hold in `cl_init_<module>` (AR-5).
- [ ] **FR-10 Docs.** The documents listed in AR-20 and the known-limitations rows of AR-8, AR-20,
  and AR-25 are updated in the phase that changes the behaviour.
- [ ] **FR-11 `assert` order.** `assert(cond, msg)` evaluates `cond`, then `msg`, and `msg` is
  evaluated whether or not `cond` holds, a non-template message included; a passing assertion
  never traps with `E11213` because of the evaluation order. A message whose own evaluation faults
  (`$"bad {10 / z}"` with `z == 0`) faults on every path (AR-27).
- [ ] **FR-12 `E10035` names a user local.** A returned view that derives through a named local
  reports `E10035` with that local's name; no diagnostic names a generated `__cl_` spelling (AR-28).

### Should Have

- [ ] The `-O0` size and frame change of the examples and demos is recorded (AR-17, AR-18), with
  the methods of 03-05 §Final gate.

### Won't Have (Out of Scope)

- The `Array<str>` push leak (AR-25; a known-limitations row, filed for the single-drop-authority plan).
- Evaluating an `assert` message only on failure (AR-27; a spec change).
- Removing codegen's derived releases (AR-19); full A-normal form; an IR conflict validator;
  temporary-slot reuse (00 §Excluded machinery).
- The spec/04 §3 fill row and the "statement pure conditional fill" limitation (strict scope).
- Front-end limits (E10026, deep recursion), which the front-end plan owns.
- Any change to `spec/` (AR-3).

## Technical Requirements

### Performance

- `make bench-compare` against `a995cd87` passes its 1% instruction and `.text` guard; a breach
  is escalated, not waived (AR-17).
- The compile-time comparison of 03-05 §Final gate (step 4) passes a 10% `min_cpu_ns` limit
  against a release `clc` built at `a995cd87`, both measured at 21 runs (AR-23).
- The hot-loop bodies of `benchmarks/sieve` and `benchmarks/local-table` gain no pin or temporary
  (AR-9, AR-17).

### Compatibility

- Every program accepted today stays accepted, except the AR-24 shapes, which are
  use-after-free today; no program rejected today becomes accepted (AR-8).
- Immutable spec tests keep passing, including the spellings, numbering, labels, and phrases of
  AR-21; generated spellings stay `__cl_tmpN`, `__cl_ownedN`, `__cl_itmpN` (AR-13).
- Emitted C stays valid C99, warning-free under the strict host flags and m68k GCC, builds with
  vbcc (exit status 0; the NDK headers carry vbcc warnings of their own, AR-22), and is
  byte-for-byte deterministic.

### Security

The security boundary is memory safety of accepted programs. No change may introduce a
use-after-free, double free, or leak — on the host under ASan, and on the m68k targets, where the
sanitizers do not run (the stdlib wrappers that keep a pointer argument keep it inside a handle
they return, `openScreen`, `createPublicPort`, or a handle they take by writable lend,
`audioPlay`; the view-carrying rule keeps the owners of a statement that stores, returns, or
writably lends a handle, and a discarded handle result is released before the arguments it was
made from) — nor undefined behaviour under UBSan. The one case outside the guarantee is a
contracted `ffi` function whose C code keeps a pointer argument past the call against its
contract: spec/12 §7 defers such `stores` contracts (E90003). The compiler reads only source text;
there is no network, credential, or user-data surface.

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
| -------- | ------------------ | ------ | --------- | ------ |
| Planning target | issue #41 / subset | issue #41 | invocation | AR-1 |
| Condition temporaries | after condition / after statement | after condition | user ruling | AR-3 |
| Reassignment use-after-free | include / leave | include | user | AR-4 |
| Module initializers | all / order and increments / exclude | all | user | AR-5 |
| Order breadth | every spec/04 §3 order / issue trigger | every order | user | AR-6 |
| Adjacent defects | (a), (b), (c) | all three | user (c in a follow-up round) | AR-7, AR-27 |
| `assert` message | always / only on failure | always, after the condition | user | AR-27 |
| `E10035` wording and the push leak | fix / leave | fix the wording; leave the leak | user | AR-25, AR-28 |

> **Traceability:** every technical decision is an AR entry in `00-ambiguity-register.md`
> (AR-8..AR-26, delegated by `--auto-design` with provenance).

## Acceptance Criteria

1. [ ] ST-1..ST-67 pass on every leg that 07 names for them (07).
2. [ ] The assessment probes WS1/021, 066, WS2/219, 226, 227, 228, 229, 246, 247, 260, and
   WS3/310 pass under their own runner with the sanitizer lines, in the SDK container:
   `mkdir -p build/tmp/assessment/WS2` (probe 260 writes there), then
   `python3 plans/independent-assessment/probes/WS1/probe.py plans/independent-assessment/probes/<WS> --clc target/release/clc --sanitize --only <ids>`
   for each workstream, on the profiles each `.expected` file names (AR-1). WS3/310's defect shows
   only under `--sanitize`.
3. [ ] The AR-21 spec tests and every other existing spec test pass unchanged.
4. [ ] The final gate of AR-16 passes, with the bench and compile-time criteria above.
5. [ ] The documents of AR-20 and the rows of AR-8, AR-20, AR-25 are updated; both
   known-limitations files are re-evaluated in every phase (AGENTS.md prime directive).
6. [ ] Each phase is reviewed per AGENTS.md (correctness reviewer, memory-safety auditor,
   emission-integrity auditor, semantics reviewer).
