# Docs and gates: Evaluation Order and Temporaries

> **Document**: 03-05-docs-and-gates.md
> **Parent**: [Index](00-index.md)

## Overview

The user-visible behaviour changes in four ways: operands now evaluate left to right where C had
picked another order, temporaries drop at statement end (condition temporaries before the body),
an `assert` message is always evaluated after its condition, and one loop shape now reports
`E10030`. The docs change in the phase that changes the behaviour (FR-10, AGENTS.md "Docs follow
the code"), and the plan closes with the full matrix (AR-16). Decisions AR-16..AR-20, AR-23, AR-25.

## Documentation (AR-20, AR-25)

Each phase re-reads both known-limitations files (AGENTS.md prime directive) and edits what its
change makes stale. The edits fall in these phases; Phase 5 re-checks them all against the final
code:

| Phase | File | Change |
|---|---|---|
| 2 | `docs/known-limitations.md` §8 | remove the row "A reassignment whose right side reads a view of the old value" (fixed, AR-4) |
| 3 | `docs/known-limitations.md` §8 | add a row for the AR-8 coarse case (a statement that stores, returns, or `take`-passes a view, pointer, or handle, or writably lends one held by a place that outlives the statement, keeps every owner it created until today's release point); add a row for a temporary `cstring` handed to an API that keeps the pointer (`openScreen`'s title, `stdlib/std.amiga.intuition.clo:105-115`; `createPublicPort`'s name, `stdlib/std.amiga.exec.clo:138-146`): when the handle is stored the title lives until the end of the function that opened it, as today, so a screen or port that outlives that function needs a named title that outlives it; add the two existing use-after-free rows (a `defer` store and a `borrow`-capture store of a view of a temporary, 03-03 §Error Handling), listed for filing |
| 3 | `docs/known-limitations.md` §2 | re-check the loop-condition text (GCC 15 split) against the condition drain |
| 3 | `site/examples/hello.md` | regenerate the C excerpt (`:64-90`) and correct ":92" ("released once, on the exit path") and ":109" ("released at scope exit") to the statement-end release |
| 3 | `site/language/ownership.md` | a short "When temporaries drop" paragraph: at the end of the statement, in reverse creation order; a condition, `switch` scrutinee, or `for` step drops its temporaries right after each evaluation, before the body (AR-3); a value stored in a binding that can hold a view, pointer, or handle keeps its backing alive |
| 5 | `docs/known-limitations.md` §8 | add the AR-25 row for the `Array<str>` push leak (filed for the single-drop-authority plan); add a row only if AR-18's frame measurement finds a function past W10004 |
| every | `site/guide/known-limitations.md` | re-evaluate; add a summary row only for a row that changes what a user must do (the retained-`cstring` row) |

Each phase that edits `site/` runs `make site-check`. No CLI, installer, platform, or version text
changes. The changelog is written at release time.

## Final gate (AR-16, AR-17, AR-23)

All with `IMAGE=clorraine-sdk:windows-cli`, `TMPDIR` and `CODEOPS_TMPDIR` in `build/tmp`:

1. `make verify` (includes `make check`, `bench-shape`, every FS-UAE leg, `differential`,
   `corpus-fs-uae`, `run-fault-amiga`; needs the SDK X display and the licensed media under
   `~/amiga`).
2. `make asan`, `make ubsan`, `make corpus-amiga`.
3. `make bench`, `make bench-base COMMIT=a995cd87`, `make bench-compare` (1% guard; a breach is
   escalated to the user, AR-17). `bench-base` also keeps the base compiler at
   `build/perf/base-clc` (a debug build), which the measurements below use for the "before" C.
4. Compile time (AR-23). `make bench-compile` runs 5 runs and takes no run count
   (`Makefile:213-214`), and `bench-base` builds a debug compiler, so both sides are measured
   directly at 21 runs with release compilers, in the container:
   `mkdir -p build/tmp/eot-base && git archive a995cd87 | tar -x -C build/tmp/eot-base` (a new,
   empty folder), then
   `cargo build --release --manifest-path build/tmp/eot-base/Cargo.toml --target-dir build/tmp/eot-base/target`;
   `python3 tools/perf/compile_time.py run --clc build/tmp/eot-base/target/release/clc --label compile-base --runs 21 --out build/perf/compile-base.json`;
   `python3 tools/perf/compile_time.py run --clc target/release/clc --label compile-head --runs 21 --out build/perf/compile-head.json`;
   `python3 tools/perf/compile_time.py compare --limit 10 --metric min_cpu_ns build/perf/compile-base.json build/perf/compile-head.json`.
5. `make toolchain-check TOOLCHAIN=$HOME/.local/share/clorraine/toolchains/rc24`.

Measurements recorded in the execution plan (not gates), taken after steps 3 and 4 so the base
compilers exist:

- **Size (AR-17):** the `m68k_debug` section sizes per benchmark from `build/perf/base.json` and
  `build/perf/head.json`.
- **Frames (AR-18):** for every program under `examples/` on `hosted-amiga` and
  `hosted-amiga-13`, emit the C with `build/perf/base-clc` and with the head `clc`, build each with
  the profile's m68k GCC at `-O0 -fstack-usage`, and record every function whose frame grows by
  more than 64 bytes, plus every `W10004` report (`codegen/function.rs:686-712`) either compiler
  writes.
- **Stack threshold (AR-23):** generate `let x: i32 = next() + next() + … ;` with N terms, and
  bisect the largest N each release compiler of step 4 compiles without a stack overflow (powers
  of two, then halving); record both values.

## Close-out

- `plans/00-roadmap.md`: the plan row and DEF-583, DEF-584, DEF-602 move to Done.
- `00-index.md` status.
- Issues #41, #55, #56, #74 are closed only with the user's approval; the AR-25 push leak and the
  defects in 02 §Out of scope are listed for the user to file.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| A gate leg that cannot run on this host | stop and report; never skip silently | AR-16 |
| The stack threshold drops so far that an existing test overflows | stop; reopen AR-23 | AR-23 |
| A bench guard breach | finding escalated to the user | AR-17 |
| A demo golden that changes with order | stop; it needs an Amiga reviewer and a user ruling | AR-16, AR-21 |

> **Traceability:** AR-16..AR-20, AR-23, AR-25.
