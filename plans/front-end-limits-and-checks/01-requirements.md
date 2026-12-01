# Requirements: Front-end limits and checks

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

Theme #43 (remediation R4) is to bound the front end and enforce its checks on every route. Five
assessment findings are in scope (AR-1), and all five reproduce at HEAD dd51e13e:
- two are critical: `clc` aborts or hangs;
- one is major: a silently wrong value;
- two are minor: an accepted program the spec rejects, and a stable chapter the compiler does not
  implement.

The preflight ([00-preflight-report.md](00-preflight-report.md)) found sibling crash and hang shapes in
the same classes. Each is folded in below or recorded as a known limitation by owner ruling.

## Functional Requirements

### Must Have
- [ ] **FR-1** No source nesting crashes `clc`, `clorraine` (`build`, `run`, `emit`, `--doc`), or
      `clorraine-lsp`. The parser bounds both its own recursion and the height of every tree it
      builds, and reports E20009 at the limit, on every parse route (AR-2, AR-8; PF-001, PF-003).
      Speculative parsing attempts each site at most once, so no nesting makes it exponential
      (PF-002).
- [ ] **FR-2** Every level of source nesting counts one, and the limit is 1,024 (AR-9). The levels
      are:
      - a parenthesis or bracket;
      - an argument, element, operand, or `?:` arm;
      - a statement together with its block;
      - each element of an operator chain, a postfix chain, or an `else if` chain.

      Written types have their own limit of 64 levels, also E20009 (AR-10). The outermost type is
      level 1, and each type argument, array element, `raw` target, and function parameter or result
      is one level deeper (PF-004).
- [ ] **FR-3** E20009 is reported once per file, at the token that crosses the limit, including
      inside a speculative parse or a template placeholder. After it the parser reports nothing more
      for that file. The compiler drops the file like a syntax error; the LSP keeps the tree truncated
      at the limit and keeps serving requests (AR-11, AR-22; PF-005).
- [ ] **FR-4** The three binaries run the pipeline on a thread named `main`, spawned once, in each
      binary's entry point. Its stack is the largest stack any construct needs at the limit (worst
      per-level cost on Linux debug and Windows release × 1,024), times 4, rounded up to a power of
      two MiB. It is measured before the thread is wired in.
      - A failed spawn prints `error: cannot start the compiler thread: <reason>` and exits 1.
      - A panic keeps exit status 101 and its `thread 'main' panicked` message (AR-12, AR-24; PF-017,
        PF-019).
- [ ] **FR-5** Polymorphic recursion and instantiated type size never hang:
      - An explicit type argument that strictly contains the function's own type parameter is E10305.
      - The type stage, where it builds instantiated types, and every instantiation collector
        (functions and structs) stop with E10305 when an instance's type arguments are deeper than
        96 type levels (`MAX_INSTANCE_DEPTH`), or at a measured type-size or instance-count cap. The report is at the site that crossed the bound.
      - The borrow predicates run in polynomial time.
      - Concrete arguments (`g<i32>`) and permutations stay allowed (AR-3, AR-13, AR-27; PF-008,
        PF-009).
- [ ] **FR-6** A decimal literal that ends at its `i32` default and does not fit is E10202. That
      covers `let`, an untyped local `const`, a template placeholder, and a negated value below the
      minimum.
      - **Unchanged:** `-2147483648`; an operator operand that adapts; a literal typed later by
        generic inference or checked per instance in a generic body; a cast operand; hex and binary
        literals; every annotated context.
      - The integer literal node carries its radix (AR-6, AR-14, AR-15, AR-26; PF-010, PF-011).
- [ ] **FR-7** A field path may be moved out of a temporary: a call result, a conditional, a struct
      literal, or an `unsafe` expression, at any depth. A path through an index stays an element move
      (E10026).
      - **Spec ruling:** the spec says the rest of the temporary is released when its statement ends,
        and E10026 keeps every case it covers today (AR-20).
      - **Compiler today:** it releases the rest at scope exit. That is recorded as a known limitation
        (#157), and this plan does not change the lowering (AR-29).
- [ ] **FR-8** `embed` is staged, and chapter 13 is marked staged.
      - `embed` in a constant context as `spec/04` §16 defines it (a module `const`, an array extent,
        a `case` label, an enum member value) reports E90006, from one reporter per site.
      - Every other position, including a local `const` and a module-level `let`, keeps E10213
        (owner ruling R-6).
      - The E10214 golden stays excluded (AR-5, AR-18, AR-28).
- [ ] **FR-9** Docs follow the code: `CHANGELOG.md`, known limitations (docs and site), spec mirrors,
      and `AGENTS.md` where it names behavior (AR-19).

### Won't Have (Out of Scope)
- Implementing `embed` (AR-5; #158).
- Iterative rewrites of the recursive stages (AR-2; that is the #147 track).
- Flattening emitted nesting for vbcc's 128-block limit or clang's 256-bracket default (#50;
  recorded, AR-19).
- Oversized hex or binary literals (#155; AR-6 keeps them unchanged).
- A new instantiation collector algorithm beyond the caps (AR-10, AR-13).
- The ownership loop fixpoint's exponential cost on nested loops (#156; AR-30).
- Statement-end release of a field-move remainder (#157; AR-29).
- Inferred type depth that grows through long statement chains (#159).

## Technical Requirements

### Performance
- Accepted programs' emitted C is byte-identical to the base (Phases 1, 2, 3, and 5).
- The deep-nesting and recursion cases each finish within 10 seconds on the debug `clc` (FR-1,
  FR-5).
- Stack: reserved, not committed; peak RSS grows only with the depth used (AR-12).

### Compatibility
- **Programs that compile today and stop compiling:**
  - programs nested deeper than 1,024 levels (E20009);
  - unannotated out-of-range decimal literals (E10202);
  - written types deeper than 64 levels (E20009);
  - explicit growing polymorphic recursion, and instantiated types beyond the caps (E10305).
- **Changed code:** `embed` in a module `const`, array extent, `case` label, or enum member value
  reports one E90006 where it reported E10224; a `case` label no longer also reports E10213; E10213
  is otherwise unchanged.
- All of these are named in the CHANGELOG (AR-19).
- Windows x64 and Linux x86_64 binaries both get the stack thread (AR-7, AR-12).

### Security
- Untrusted source cannot crash `clc`, `clorraine`, or the LSP through nesting depth.
- It cannot hang them through polymorphic recursion, speculative parsing, or instantiated type size
  (FR-1, FR-5). No new input surface.
- Known exceptions, recorded as known limitations by owner ruling (AR-30): nested loops (#156) and
  long inferred-type statement chains (#159).

## Scope Decisions

The register owns every decision; see AR-1..AR-30 in
[00-ambiguity-register.md](00-ambiguity-register.md). The preflight's delegated mechanism decisions
are recorded in [00-preflight-report.md](00-preflight-report.md).
- **Spec rulings:**
  - AR-2 (E20009);
  - AR-5/AR-18 and AR-28 (chapter 13 staged, E90006 in spec/04's constant contexts, the `staged`
    status);
  - AR-20 and AR-29 (field moves out of temporaries; the release-point known limitation).
- **Oracle amendment authorized:** AR-28 (which supersedes AR-21) covers the module-`const` assertion in
  `def_strict_build_integrity_spec_test.rs` and its implementation pin.

## Acceptance Criteria

1. [ ] Issues #62, #63, and #73 can be closed, and the R4 items of #89 and #90 can be ticked (with
       owner approval).
2. [ ] Every ST case in [07](07-testing-strategy.md) passes. Each non-guard case failed before its
       fix, and each guard case passed before and after. The accepted sizes of ST-1..ST-5 may already
       pass on the base where the stack suffices; their failing counterpart is ST-6.
3. [ ] `make check` and `make asan` pass per phase, and `make verify` at the end. The deep cases pass
       on the Windows test host (AR-7).
4. [ ] Documentation updated per FR-9.
