# Requirements: Front-end limits and checks

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

Theme #43 (remediation R4): bound the front end and enforce its checks on every route. Five
assessment findings are in scope (AR-1); all five reproduce at HEAD dd51e13e. Two are critical
(`clc` aborts or hangs), one is major (a silent wrong value), two are minor (an accepted program
the spec rejects, and a stable chapter the compiler does not implement).

## Functional Requirements

### Must Have
- [ ] **FR-1** No source nesting crashes `clc`, `clorraine` (build, run, emit, `--doc`), or
      `clorraine-lsp`. The parser counts nesting while it descends and reports E20009 at the
      limit, on every parse route (AR-2, AR-8).
- [ ] **FR-2** Every nesting level and every element of a flat chain (operator chains, `else if`
      arms) counts one; the limit is 1,024 (AR-9). Written type nesting has its own limit of 64,
      also E20009 (AR-10).
- [ ] **FR-3** E20009 is reported once per file at the token that crosses the limit; the
      compiler drops that file like a syntax error; the LSP keeps the tree truncated at the limit
      and keeps serving requests (AR-11).
- [ ] **FR-4** The three binaries run the pipeline on a thread whose stack is sized from the
      worst measured per-level cost (Linux debug, Windows release) times the limit times 4. A
      failed spawn prints an error and exits; a panic keeps exit status 101 and its message
      (AR-12).
- [ ] **FR-5** Polymorphic recursion never hangs: an explicit type argument that strictly contains
      the function's own type parameter is E10305; every instantiation collector (functions and
      structs) stops at type-argument depth 32 or at a measured total instance/type-size cap with
      E10305 at the site that closes the cycle. Concrete arguments (`g<i32>`) and permutations stay
      allowed (AR-3, AR-13).
- [ ] **FR-6** A decimal literal that ends at its `i32` default and does not fit is E10202 (`let`,
      untyped local `const`, template placeholders, negated values below the minimum). Unchanged:
      `-2147483648`, adapting operator operands, cast operands, hex and binary literals, every
      annotated context (AR-6, AR-14). The integer literal node carries its radix (AR-15).
- [ ] **FR-7** A field may be moved out of a temporary (call result, conditional, struct literal,
      `unsafe` block, at any depth); the rest of the temporary is released when its statement
      ends. The spec says so (spec ruling); E10026 keeps every case it covers today (AR-20).
- [ ] **FR-8** `embed` is staged: chapter 13 is marked staged; every `embed` in a constant context
      (module `const`, local `const`, module-level `let`) reports E90006; a non-constant position
      keeps E10213; the E10214 golden stays excluded (AR-5, AR-18, AR-21).
- [ ] **FR-9** Docs follow the code: CHANGELOG, known limitations (docs and site), spec mirrors,
      and AGENTS.md where it names behaviour (AR-19).

### Won't Have (Out of Scope)
- Implementing `embed` (AR-5).
- Iterative rewrites of the recursive stages (AR-2; that is the #147 track).
- Flattening emitted `else if` chains for vbcc's 128-block limit (#50; recorded, AR-19).
- Oversized hex or binary literals (#155; AR-6 keeps them unchanged).
- The super-linear instantiation collector algorithm beyond the caps (AR-10, AR-13).

## Technical Requirements

### Performance
- Accepted programs' emitted C is byte-identical to the base (AR-15 is a representation change).
- The deep-nesting and recursion cases each finish within 10 seconds on the debug `clc` (FR-1,
  FR-5).
- Stack: reserved, not committed; peak RSS grows only with the depth used (AR-12).

### Compatibility
- Programs that compile today and stop compiling: chains of 1,025 or more elements (E20009);
  unannotated out-of-range decimal literals (E10202); written types deeper than 64 (E20009);
  explicit growing polymorphic recursion (E10305). `embed` changes code (E10224 → E90006). All
  are named in the CHANGELOG (AR-19).
- Windows x64 and Linux x86_64 binaries both get the stack thread (AR-7, AR-12).

### Security
- Untrusted source cannot crash or hang `clc`, `clorraine`, or the LSP through nesting depth or
  polymorphic recursion (FR-1, FR-5). No new input surface.

## Scope Decisions

The register owns every decision; see AR-1..AR-21 in
[00-ambiguity-register.md](00-ambiguity-register.md). Spec rulings: AR-2 (E20009), AR-5/AR-18
(chapter 13 staged, E90006, `staged` status), AR-20 (field moves out of temporaries). Oracle
amendments authorized: AR-21 (three `def_strict_build_integrity` assertions and their impl pins).

## Acceptance Criteria

1. [ ] Issues #62, #63, #73 closable; the R4 items of #89 and #90 tickable (with owner approval).
2. [ ] Every ST case in [07](07-testing-strategy.md) passes; each failed before its fix.
3. [ ] `make check` and `make asan` per phase; `make verify` at the end; the deep cases pass on
       the Windows test host (AR-7).
4. [ ] Documentation updated per FR-9.
