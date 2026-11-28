# Docs and gates: Evaluation Order and Temporaries

> **Document**: 03-05-docs-and-gates.md
> **Parent**: [Index](00-index.md)

## Overview

The user-visible behaviour changes in three ways: operands now evaluate left to right where C had
picked another order, temporaries drop at statement end (condition temporaries before the body),
and one loop shape now reports `E10030`. The docs change with the code (AGENTS.md), and the plan
closes with the full matrix (AR-16). Decisions AR-16..AR-20, AR-23, AR-25.

## Documentation (AR-20, AR-25)

Each phase re-reads both known-limitations files (AGENTS.md prime directive) and edits what its
change makes stale. Phase 5 makes the complete pass:

| File | Change |
|---|---|
| `docs/known-limitations.md` §8 | remove the row "A reassignment whose right side reads a view of the old value" (fixed, AR-4); add a row for the AR-8 coarse case (a statement that stores a view keeps every owner it created until today's release point); add a row for a temporary `cstring` handed to an API that keeps the pointer (`openScreen`'s title, `stdlib/std.amiga.intuition.clo:108-111`; `CreatePort`'s name, `stdlib/std.amiga.exec.clo:143-144`) — "pass a named local that outlives the screen or port"; add the three AR-25 rows (`assert` message order, the `E10035` generated-owner name, the `Array<str>` push leak); add a row only if AR-18's frame measurement finds a function past W10004 |
| `docs/known-limitations.md` §2 | re-check the loop-condition text (GCC 15 split) against the new condition form |
| `site/guide/known-limitations.md` | re-evaluate; add a summary row only for a row that changes what a user must do (the retained-`cstring` row) |
| `site/examples/hello.md` | regenerate the C excerpt (`:64-90`) and correct ":92" ("released once, on the exit path") and ":109" ("released at scope exit") to the statement-end release |
| `site/language/ownership.md` | a short "When temporaries drop" paragraph: at the end of the statement, in reverse creation order; a condition, `switch` scrutinee, or `for` step drops its temporaries right after each evaluation, before the body (AR-3); a view stored in a binding keeps its backing alive |
| `site/language/from-c.md` | one sentence: Clorraine evaluates operands and arguments left to right, where C leaves the order unspecified |

No CLI, installer, platform, or version text changes. The changelog is written at release time.

## Final gate (AR-16, AR-17, AR-23)

All with `IMAGE=clorraine-sdk:windows-cli`, `TMPDIR` and `CODEOPS_TMPDIR` in `build/tmp`:

1. `make verify` (includes `make check`, `bench-shape`, every FS-UAE leg, `differential`,
   `corpus-fs-uae`, `run-fault-amiga`; needs the SDK X display and the licensed media under
   `~/amiga`).
2. `make asan`, `make ubsan`, `make corpus-amiga`.
3. `make bench`, `make bench-base COMMIT=a995cd87`, `make bench-compare` (1% guard; a breach is
   escalated to the user, AR-17).
4. `make bench-compile`, then `python3 tools/perf/compile_time.py compare --limit 10 --metric
   min_cpu_ns` against the `a995cd87` compiler, both at `--runs 21` (AR-23).
5. `make toolchain-check TOOLCHAIN=$HOME/.local/share/clorraine/toolchains/rc24`.

Measurements recorded in the execution plan (not gates): the `m68k_debug` size change per
benchmark (AR-17); the `-O0` frame size of every example and demo before and after (AR-18); the
count of codegen-derived releases left for the single-drop-authority plan (AR-19); the
left-associated effectful-chain stack-overflow threshold before and after (AR-23).

## Close-out

- `plans/00-roadmap.md`: the plan row and DEF-583, DEF-584, DEF-602 move to Done.
- `00-index.md` status.
- Issues #41, #55, #56, #74 are closed only with the user's approval; the AR-25 defects are listed
  for the user to file.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| A gate leg that cannot run on this host | stop and report; never skip silently | AR-16 |
| A bench guard breach | finding escalated to the user | AR-17 |
| A demo golden that changes with order | stop; it needs an Amiga reviewer and a user ruling | AR-16, AR-21 |

> **Traceability:** AR-16..AR-20, AR-23, AR-25.
