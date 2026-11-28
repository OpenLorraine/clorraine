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
| Full expression | A `let` initializer, an expression statement, `return e`, a condition, scrutinee, or `for` step, a `for` init clause, an element-loop iterable |
| Pin | Evaluate an operand into a temporary at its own position, so later operands cannot run before it |
| View-carrying statement | A full expression that stores, `take`-passes, or returns a value whose type can hold a view or `raw` pointer (AR-8) |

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
  evaluation, before the body runs or control leaves the statement (AR-3).
- [ ] **FR-5 Loops, return, defer.** An element-loop iterable's owners release after the loop
  statement; a `for` init clause is its own full expression (AR-11). A `return` statement's owners
  release after the value is stored and before the cleanup ladder; each `defer`-body statement
  releases its own at its end (AR-12).
- [ ] **FR-6 Nested owner behind a loop-carried view.** A view stored past its statement whose
  backing is a nested generated owner reports `E10030`, like its single-level form (AR-7b, AR-24).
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
  evaluated whether or not `cond` holds; a passing assertion never traps (AR-27).
- [ ] **FR-12 `E10035` names a user local.** A returned view that derives through a named local
  reports `E10035` with that local's name; no diagnostic names a generated `__cl_` spelling (AR-28).

### Should Have

- [ ] The `-O0` size and frame change of the examples and demos is recorded (AR-17, AR-18), and
  the count of codegen-derived releases left for the single-drop-authority plan (AR-19).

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
- `make bench-compile` passes a 10% min-CPU comparison against `a995cd87` at 21 runs (AR-23).
- No pin in the benchmark hot loops (AR-9, AR-17).

### Compatibility

- Every program accepted today stays accepted, except the AR-24 shapes, which are
  use-after-free today; no program rejected today becomes accepted (AR-8).
- Immutable spec tests keep passing, including the spellings, numbering, labels, and phrases of
  AR-21; generated spellings stay `__cl_tmpN`, `__cl_ownedN`, `__cl_itmpN` (AR-13).
- Emitted C stays valid C99, warning-free under the strict host flags, m68k GCC, and vbcc
  (AR-22), and byte-for-byte deterministic.

### Security

The security boundary is memory safety of accepted programs. No change may introduce a
use-after-free, double free, or leak under ASan, nor undefined behaviour under UBSan. The compiler
reads only source text; there is no network, credential, or user-data surface.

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

1. [ ] ST-1..ST-47 pass on every leg that 07 names for them (07).
2. [ ] The assessment probes WS1/021, 066, WS2/219, 226, 227, 228, 229, 246, 247, 260, and
   WS3/310 print their expected output (AR-1).
3. [ ] The AR-21 spec tests and every other existing spec test pass unchanged.
4. [ ] The final gate of AR-16 passes, with the bench and compile-time criteria above.
5. [ ] The documents of AR-20 and the rows of AR-8, AR-20, AR-25 are updated; both
   known-limitations files are re-evaluated in every phase (AGENTS.md prime directive).
6. [ ] Each phase is reviewed per AGENTS.md (correctness reviewer, memory-safety auditor,
   emission-integrity auditor, semantics reviewer).
