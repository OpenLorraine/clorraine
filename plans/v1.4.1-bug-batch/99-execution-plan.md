# Task T-08: Fix the nine post-1.4.0 defects and ship v1.4.1

> **Type**: Task (lightweight) · **CodeOps Artifact Schema**: 1
> **Progress**: 15/15 tasks (100%)
> **Reasoning**: high — parser, sema, ownership, codegen, and constant-folding changes, then a patch release
> **Preflight**: [00-preflight-report.md](00-preflight-report.md)
> **Phase baseline tree**: 77436cc7f1c5d1ef65f71a938626cbc43ab44872 (branch `release-1.4.1`; scope mode: strict; the untracked `amiga-starter/` is unrelated user work and excluded)
> **Last Updated**: 2026-12-03 21:40

## Objective

Fix the nine defects filed after v1.4.0 (#185–#193). Each fix comes with a
regression test that fails before the fix. Then release v1.4.1 as a patch
release of the developer preview.

**Smallest viable design:** one new regression suite with one case group per
issue, plus one focused fix in each stage that owns a root cause. No new
dependency, no new compiler pass, no new test hook in the compiler, and no
specification change. Three fixes are larger than a local correction:

- #189 keys each opaque projection by its member path.
- #193 adds a constant-name index with a dependency-order work list, and
  memoizes the lowering stability walk.
- #192 resolves the callee's own return type.

Everything else is a local correction in an existing function.

**Out of scope.** These are filed as issues, not fixed (see
[Follow-ups](#follow-ups)):

- every other open issue, including #169, #172, #175, #182, and #183;
- the #186 argument sites (for example `f(G<S0> {})`) and local `const`
  bindings;
- the `global_init_order` quadratic, which hits any large set of globals;
- the performance themes;
- a global alpha-rename of type parameters.

There is no blog post: a patch release does not need one.

## Analysis

All nine reproduce on the current tree with the 1.4.0 compiler
(`target/debug/clc`, compiler sources unchanged since `282d1869`):

| Issue | Reproduction today | Root cause | Fix | Regression |
|---|---|---|---|---|
| #185 | `Box<G<T>>?` exits 1 with `E10011` on `G<T>`. `Box<Box<G>>?` reports `E10012`. `G<G<i32>>[2]` reports `E10200` against `G<G<i32>[2]>` (the case from the issue thread). | After a split `>>` (`expect_type_args_close`, `compiler/src/parse/types.rs:309`), the inner type still takes the suffix that belongs to the enclosing type: the `?` (`parse_type`, `:35`) and the extents loop (`parse_type_atom`, `:74`). | Take neither `?` nor `[` while `pending_gt > 0`. The enclosing type takes them once its close is reconciled. | The three shapes are accepted. `G<T>?` inside the list is still accepted. `Box<G<H<T>>?>` still binds `?` to `G<…>`. |
| #186 | The three inferred locals are accepted with no diagnostic. | The inferred `let` branch (`compiler/src/sema/stmt.rs:129`) never checks the value's type. Only declared types call `check_overlay_value` (`compiler/src/sema/mod.rs:1117`). The literal check (`compiler/src/sema/expr.rs:1457`) already reports a literal whose own struct is the overlay. | Call `check_overlay_value` on the inferred type, except when the initializer is a struct literal whose own struct is an overlay, because the literal check already reported it. | Exactly one `E10207` per local, at the name span. A one-report control `let v = S0 {}`. A clean control with no overlay. The unit pin `compiler/src/sema/tests.rs:326–337` (`["E10203","E10207"]`) stays green. |
| #187 | `EC {}` emits `(ClEC){ 0, {0} }`. Strict C fails with "braces around scalar initializer". | `empty_state` returns `{0}` for `TyKind::Enum` (`compiler/src/codegen/types.rs:446`). | Return `0` for an enum, as for any other scalar. | Strict C build and run. |
| #188 | `ClSlice_Ov` is never declared. Strict C fails with "parameter names (without types)". | `collect_slice_types` ignores `TyKind::Func` (`compiler/src/codegen/types.rs:472`). `slice_element_types` never walks struct field types (`compiler/src/codegen/program.rs:305`). | Recurse into function parameters and the return type. Collect the field types of every struct unit, including generic instances. | `ClSlice_Ov` comes before `ClS`. Strict build for the struct field, the generic `W<func(Ov[]): u8>`, and the plain parameter `func use(f: func(Ov[]): u8)`. |
| #189 | `c.v.v` on `U = W<i32>` is accepted, and the emitted C names no such member. On `U = W<W<i32>>` the same body is wrongly rejected with `E10200`, which is the related false rejection in the issue. | A dotted chain passes one shared `name.span` for every segment (`compiler/src/sema/expr.rs:782–795`). The first read records a projection (`:1038` for a `raw` parameter, `:1059` otherwise), but the second read on that base is `Unknown` and records none (`:1005`). Uses find their projection by name plus span start (`compiler/src/own/instance_check.rs:2324–2328`), so they resolve one level short. | Record the outermost read of an opaque chain at both recording sites (`:1038`, `:1059`) with its member path. Key projections by path plus the read's start; the AST keeps only the whole-name span (`QualifiedName`, `compiler/src/ast/mod.rs:45–50`), so no parser change is needed. Update all five readers: `check_opaque_projections` (`instance_check.rs:2014`), `check_opaque_member_uses` (`:2312`), `resolved_conditional_arm` (`:2412`), `check_text_call` (`sema/call.rs:1766`, reading at `:1798`), and `check_template` (`sema/expr.rs:1805`, reading at `:1832`). Resolve the path per instance. Report `E10212` at the whole read span, as the concrete form does (`sema/expr.rs:795`). Require `unsafe` at every raw step, as the concrete form does with `E10600`. | `E10212` on `W<i32>`, at the span of `c.v.v`. `W<W<i32>>` is accepted and prints 7. A single-member control. The related `g(x, x.v)` with `idOf(c.v.v)` is accepted. The store `c.v.v = 1` and `(c.v).v` are rejected on `W<i32>`. A raw step without `unsafe` reports `E10600`. |
| #190 | The 1,000-level chain takes 3.8 s and 90 MB in GCC. 5,000 levels take 662 s and 1.4 GB. | `cl_zero_` spells a nested `{0}` initializer for every struct (`compiler/src/codegen/program.rs:949–955`). | Zero through the existing `cl_zero(&value)` macro (`memset`). It is defined in all three shims (`shim_host.c:20`, `shim_hosted_amiga.c:888`, `shim_freestanding.c:91`). | The 5,000-level chain builds strict, under a 60 s CPU limit on `cc`. |
| #191 | A user `ffi` function named `box` is shadowed. Strict C fails with "called object 'box' is not a function". | `cl_box_drop__` names its parameter `box` (`compiler/src/codegen/program.rs:808`, `:825`). The other helpers use the reserved spelling `__cl_p`. | Rename the parameter to `__cl_box` (five spellings, `:808–830`). | The `box` deleter program builds strict and runs. |
| #192 | `tree<T>` with `arrayNew<Box<GB<T>>>()` emits `GB<Box<GB<i32>>>`. Strict C fails with incompatible `ClArray` types. | `materialized_ty` applies the callee's type-parameter bindings by name to the call's result type, which is already substituted, so it captures the enclosing `T` (`compiler/src/own/lower.rs:2776–2798`). The struct field itself is correct; the temporary is wrong. | Resolve the callee's declared return type in the callee's declaring module and parameter scope, then substitute. Follow the declaring-module pattern in `compiler/src/own/call.rs:964–990`. There is no name-skipping fallback. | The repro builds and runs. The `GN<T> { kids: Array<GN<T>> }` variant builds and runs. A control with non-colliding names stays accepted. |
| #193 | 5,000 constants take 2.7 s and 49 MB peak RSS (about 24 MB of stack). 30,000 take about 110 s and 142 MB of stack. | `fold_module_const` scans `module.items` on every lookup (`compiler/src/consts/mod.rs:459`, scan at `:487`) and recurses once per chain link through `fold_name` (`:405`). Lowering recurses once per link a second time: `fold_global_const_read` (`own/lower.rs:966`) calls `value_initializer_is_stable` (`:7791`), which calls `stable_const_initializer` (`:7857`). Each read gets a fresh visited set and a fresh `ConstFolder` (`:989`). | Build one index of const declarations by module and name per compilation. Fold the dependency closure in order with an explicit work list, reusing `Graph` (`types/facts/graph.rs`) and the `expr_deps` rules (`types/table/sizes.rs:294–335`). Detect cycles inside the work list with `Graph::components`. Cache finished results, failures included, in one per-compilation table keyed by `GlobalId` that every `ConstFolder` reads, so a lowering read never refolds the chain prefix. Memoize the stability result per `GlobalId` in the same pass, and walk it iteratively. | A 5,000-constant chain compiles in-process on a 2 MiB stack (impl test). The spec suite runs a CPU-bounded child. A long chain with a non-constant head and a long cycle keep their diagnostics. |

Classified initializer shapes for #193: any reference to a module constant by
name, in the same module or another one, inside a literal, unary, binary, cast,
or parenthesized initializer. Cycles among classified shapes are found by the
work list, which keeps the stack bounded. Only an initializer the walker cannot
classify keeps the existing recursion. Its known-limitations text names that
residual.

**Evidence.** The reproductions are in `build/tmp/v141-repro/` and are not
versioned. `b187`–`b192` were built with `cc -std=c99 -O0 -Wall -Wextra
-Werror -c` and failed with the messages above. `b190` and `b193` were timed
with `/usr/bin/time`.

Measured in preflight:

- 30,000 constants with no references between them take 75 s (debug) and
  12.3 s (release). That cost comes after sema and is mostly
  `global_init_order` (`compiler/src/codegen/init.rs:69–121`), which is out of
  scope.
- With the helper patched, the 5,000-level #190 chain builds strict in about
  2.7 s.

## Decisions

These are the choices a reviewer is most likely to challenge. Each records the
alternative that was rejected.

- **D1. Task lane, not a feature plan.** The batch adds no capability and has
  no requirements document. The layout convention routes a bugfix batch to one
  mini-plan (`_shared/layout-convention.md`, "Lightweight tasks"). There is no
  RD, no Zero-Ambiguity Gate, and no `00–07` set.
- **D2. One batch suite.** `compiler/tests/v141_bug_batch_spec_test.rs` holds
  nine issue groups. Its oracle is each issue's Expected section plus the frozen
  spec (E10207: `spec/07-structs.md:178`; E10212: `spec/04-expressions.md:195`).
  Other batch suites, such as `def_backlog_closeout_spec_test.rs`, follow the
  same naming. It has 27 spec cases:

  | Issue | #185 | #186 | #187 | #188 | #189 | #190 | #191 | #192 | #193 |
  |---|---|---|---|---|---|---|---|---|---|
  | Cases | 5 | 3 | 1 | 3 | 7 | 1 | 1 | 3 | 3 |

  The suite reads `RDC_ASAN` and `RDC_UBSAN`:
  - The strict compile-only build (`-std=c99 -O0 -Wall -Wextra -Werror -c`)
    always runs, so a warning-shaped failure such as #187 stays red under the
    sanitizers too.
  - Without either variable, a case that runs its program links with the strict
    flags and runs it, as `deep_type_walks_spec_test.rs:410–411` does.
  - Under either variable, the sanitized link and run replace the strict link
    (patterns: `deep_type_walks_spec_test.rs:398–408`,
    `compiler_robustness_spec_test.rs:114,280`).

  Internals get impl tests in their owning modules. Spreading nine unrelated
  cases over six large suites would make the release oracle hard to name and to
  run.
- **D3. #189 checks the path instead of rejecting the body.** The alternative,
  "reject any member read on an unconstrained parameter", is smaller. But it
  would reject valid nested accesses that every instance supports, a regression
  the frozen tests do not allow. The related false rejection has the same root
  cause, the shared span with a name-plus-start match, so it is covered here.
  The via-local shape `let d = c.v; return d.v;` needs origin tracking, so it is
  filed.
- **D4. #190 uses `cl_zero`, not a static zero object.** `cl_zero` is already
  the runtime idiom on host, hosted-amiga, and freestanding, and needs no new
  symbol per struct. A `static const` object would also fix the compile time,
  but it adds storage and a second zeroing convention.
- **D5. #193 keeps the recursive folder only for unclassified shapes.** The
  work list covers the classified shapes listed above, and the stability walk
  is memoized. The work list detects cycles among classified shapes. Only an
  unclassified initializer falls back to the existing recursion. Diagnostics
  for cycles and forward references keep their codes and spans. A full
  constant-evaluation rewrite and the `global_init_order` quadratic are out of
  scope.
- **D6. #192 corrects the substitution, not the naming scheme.** A global
  alpha-rename of type parameters would remove the whole class of name capture,
  but it touches every stage. The batch resolves the callee's own declared
  return type, which is the authoritative shape. It adds no name-based fallback,
  because skipping a colliding name would silently read the callee's `T` as the
  enclosing `T`.
- **D7. Patch release, no blog.** `RELEASE.md` step 2 exempts patch releases
  from the post. The release still moves every current-version mention and
  re-evaluates the known limitations.
- **D8. Windows acceptance is the owner's call.** The v1.4.0 waiver applied only
  to that release. T-08.14 runs Windows acceptance only if the owner asks. A
  waiver is recorded in the release commit message and the roadmap row, as
  v1.4.0 did (`282d1869`), and step 11 then installs on Linux only.

## Tasks

Rules for every bug task:

- It starts with its failing regression. A fix is done only when that case
  group and the batch suite are green.
- In the same commit, it narrows or removes its own rows in
  `docs/known-limitations.md` and `site/guide/known-limitations.md`, and the
  commit message says "known limitations: updated".
- Every bug task (T-08.1–T-08.9) changes parsing, diagnostics, emitted C, or
  constant evaluation, so it runs `cargo test --workspace` in the container
  before it commits.
- Commit through the git-commit skill after each green task.
- Update this plan's progress line after each task.

T-08.1 comes first. T-08.2–T-08.9 then run one at a time, in any order.
T-08.10 follows them all, and T-08.11–T-08.15 run in order. Each **approval**
step stops for the owner's explicit go-ahead.

- [x] T-08.1 #185: ✅ (completed: 2026-12-03 12:40)
  - Create the branch `release-1.4.1` from `main` and do all batch work on it,
    as the v1.3.0 release did with `release-1.3.0`. Commits stay local until an
    approval step pushes them.
  - Move the roadmap row T-08 to 🔄.
  - Create `compiler/tests/v141_bug_batch_spec_test.rs` with the child-process,
    strict-build, sanitizer, and run helpers. Copy `run_bounded` (CPU limit
    through `ulimit -S -t`) from `compiler/tests/deep_type_walks_spec_test.rs:160–226`,
    and also route `cc` through it.
  - Add the failing `>>?`, `>>>?`, and `>>[2]` cases.
  - Guard `?` and the extents loop in the parser.
  - Green.
- [x] T-08.2 #186: ✅ (completed: 2026-12-03 13:05)
  - Add the three-locals case, the `let v = S0 {}` one-report control, and the
    clean control.
  - Check the inferred `let` type, skipping a literal that is itself an overlay.
  - Do not change the literal check.
  - Green, with `compiler/src/sema/tests.rs:326–337` unchanged.
- [x] T-08.3 #187: ✅ (completed: 2026-12-03 13:30)
  - Add the enum-field zero case.
  - Change `empty_state`.
  - Add an enum assertion to `empty_states_match_the_drop_contract`
    (`compiler/src/codegen/types.rs:566`).
  - Green.
- [x] T-08.4 #188: ✅ (completed: 2026-12-03 14:05)
  - Add the struct-field, generic, and plain-parameter cases.
  - Recurse into `Func` and collect the field types of every struct unit.
  - Green.
- [x] T-08.5 #189: ✅ (completed: 2026-12-03 17:05; the two sema readers, `check_text_call` and `check_template`, match by span containment, which the whole-read span keeps correct, so they needed no change)
  - Add the cases:

    | Kind | Cases |
    |---|---|
    | Negative | `E10212` span |
    | Positive | prints 7 |
    | Control | single member |
    | Related | `g(x, x.v)` |
    | Rejected | store and parenthesized forms |
    | Unsafe | raw-step `E10600` |

  - Key projections by path plus the read's start, and update the five
    readers.
  - Add impl tests for path resolution.
  - Green.
- [x] T-08.6 #190: ✅ (completed: 2026-12-03 15:10; strict build of the 5,000-level chain measured at 2.8 s CPU in the container, so the 60 s bound stands)
  - Add the 5,000-level chain case, with `cc` under a 60 s CPU limit. The basis
    is about 2.7 s after the fix against 662 s before. If the time measured in
    the container after the fix is above 12 s, raise the bound to five times
    that time and record it.
  - Zero the struct helper through `cl_zero`.
  - Leave `deep_type_walks_spec_test.rs:2273–2294` (the 500-level cap) unchanged.
  - Green.
- [x] T-08.7 #191: ✅ (completed: 2026-12-03 14:35)
  - Add the `box` deleter case.
  - Rename the helper parameter to `__cl_box`.
  - These three pins are an intended emission change, so update them:
    - `compiler/tests/v11_language_surfaces_impl_test.rs:213`
    - `compiler/tests/deep_type_walks_impl_test.rs:563`
    - `compiler/tests/deep_type_walks_impl_test.rs:568`
  - Green.
- [x] T-08.8 #192: ✅ (completed: 2026-12-03 15:55; the `GN<T>` variant has the same cause, so the row is removed)
  - Add the repro, the `GN<T>` variant, and the non-colliding-name control.
  - Correct `materialized_ty` by resolving in the callee's declaring module.
  - Green.
  - If `GN<T>` turns out to have a different cause, narrow the row instead of
    removing it, and file the case.
- [x] T-08.9 #193: ✅ (completed: 2026-12-03 18:40; profile by difference at 10,000 constants on a debug build: independent constants 6.8 s, chain 8.0 s, chain plus a read 9.2 s, so the only costs specific to constants were the fold scan and the lowering read, and no third hot spot; 5,000-chain bound 12 s from a measured 2.2 s; 30,000 chain by hand: 77 s, all in global ordering, on a 2 MiB stack; the time half of #193 has no regression test, because the 5,000 chain also finishes within its bound on the base compiler, and a meaningful time test needs #200 fixed first)
  - First profile a 10,000-constant chain to confirm that no third hot spot is
    specific to constants. If one is, stop and report it.
  - Add the spec case, a CPU-bounded child run of a 5,000-constant chain. Size
    the bound at five times the measured time after the fix, and record that
    basis in the test. The CPU bound guards against a hang. The red-before-fix
    signal comes from the stack test below, because 5,000 constants take only
    2.7 s before the fix.
  - Add the impl test: the chain compiled in-process with
    `clc::stack::spawn_with_stack(COMPILER_STACK_BYTES / 256, …)` (the pattern
    in `compiler/tests/front_end_limits_impl_test.rs:192–213`), with a
    10-constant control on the same stack. If the control needs more stack,
    use the smallest divisor at which the control passes that stays four times
    under the 24 MB needed before the fix.
  - Add the non-constant-head and long-cycle cases.
  - Put the name index and dependency walker in `compiler/src/consts/deps.rs`,
    because they are a separate concern. Keep the per-compilation result table
    keyed by `GlobalId` there, shared by every `ConstFolder`. Memoize the
    stability walk in `own/lower.rs` against the same table.
  - Add impl tests for the work list, including a cycle.
  - Run a 30,000-constant chain once by hand and record its time and stack in
    the commit message.
  - Green.
- [x] T-08.10 Known limitations sweep and follow-ups: ✅ (completed: 2026-12-03 19:05; filed #195 `>=` split, #196 double report, #197 overlay argument and `const` sites, #198 row-slice ordering, #199 #189 through a local, #200 `global_init_order`, #201 the 500-level cap; rows added or re-cited for #195–#200)
  - Re-read both known-limitations files against all nine fixes.
  - Keep the narrowed residual rows:
    - #186 argument and `const` sites;
    - #190 deep-type locals that still spell `{0}`;
    - #193 unclassified shapes plus `global_init_order`;
    - any narrowed #192 row.
  - Correct the stack row (`docs/known-limitations.md:670`).
  - File the [Follow-ups](#follow-ups) issues (standing permission in
    `AGENTS.md`). Give each user-visible follow-up a row in both files that
    cites its issue: the `>=`/`>>=` split, the declared-form double report, the
    row-slice ordering, #189 through a local, and `global_init_order`. The
    500-level cap is internal to a test and gets no row.
- [x] T-08.11 Batch gate: ✅ (completed: 2026-12-03 21:40; v141 suite 28/28; `make check` 5,049 passed with fuzz smoke 28/0, `make asan` 42 suites, `make ubsan` 14 suites, all exit 0; `bench-compare` against v1.4.0 (`1f31a768`) passed with 0.0% m68k instruction and `.text` deltas on all eight benchmarks, emitted C +60, +15, and +13 bytes on three of them from the `cl_zero` helper; `bench-flags` tables identical on base and head, freestanding image unchanged at 208 B `.text` and 1,552 B, and the `host/lookup` floor fails on both, a known pre-existing failure tracked in #88 (ASM-WS0-001); reviews: correctness, memory-safety, emission-integrity, and semantics, one shared major defect fixed in `660efac9`, re-review clean, ledger in [05-findings.md](05-findings.md))
  - Run the new suite, `make check`, `make asan`, and `make ubsan`.
  - Run `make bench-base COMMIT=v1.4.0`, `make bench`, and `make bench-compare`
    (host and hosted-amiga). A failed comparison stops the gate. Only the owner
    can accept a regression, with the reason recorded.
  - Run `make bench-flags`, which includes the freestanding leg, on the base and
    on the head, and record the freestanding size change from #190.
  - Dispatch the read-only reviews (correctness, memory-safety,
    emission-integrity, semantics). Give each the blast-radius and
    test-integrity packets, and the emission diff covering the `empty_state`
    and `cl_zero_` changes.
  - Fix critical and major findings, re-evaluate the known limitations, and
    re-run the gate.
Phase C (T-08.12–T-08.15) covers both batches: this plan's fixes and the
residuals of `plans/v1.4.1-residuals/` (Phase B and B2). It was deferred
until both were done, and runs once for the combined v1.4.1.

- [x] T-08.12 Release prep: ✅ (completed: 2026-12-04; `a394a02d`; no rebase needed, `origin/main` was an ancestor; `make site-check` passed)
  - `RELEASE.md` step 1: freeze `main`, so nothing else is pushed to it until
    step 10. Rebase `release-1.4.1` onto `origin/main`, as the v1.3.0 release
    did, so that step 10 can fast-forward.
  - Step 2: set `1.4.1` in `compiler/Cargo.toml`, `Cargo.lock`,
    `tools/vscode/package.json`, and `tools/vscode/package-lock.json`.
  - Replace `CHANGELOG.md` `[Unreleased]` with a 1.4.1 entry, add a
    `tools/vscode/CHANGELOG.md` entry, and write `RELEASE-NOTES.md`. Both
    list both batches. Under "Changed": #155, #164, #166, #195, #197, #204,
    #207, #208, #210, #211, and #163's typing change (a literal next to a `T`
    operand is typed `T`: a float instance no longer truncates, #209, and a
    narrow integer instance wraps at its own width).
  - Move every current-version mention. Check with a grep sweep for `1.4.0`
    that excludes `site/blog/`, the changelog history, and every
    `package-lock.json` except `tools/vscode/package-lock.json`, because the
    others hold third-party versions. Then run
    `make site-check`.
  - No blog post.
- [x] T-08.13 Release gate and extension (`RELEASE.md` steps 3–6): ✅ (completed: 2026-12-04; `make verify` all legs passed on `a394a02d`; tag `v1.4.1` pushed; `make vscode-check` passed; publish run 47361678508, VSIX SHA-256 `901d9fd5a0434fb21270d1d62b783e674a1316137a0ebed920216d3adbdd60ad`; Marketplace lists 1.4.1)
  - Run `make verify` on the release commit.
  - **Approval:** tag `v1.4.1` and push the tag.
  - Run `make vscode-check`.
  - **Approval:** publish the extension. It is irreversible.
  - Record the run and the VSIX SHA-256, and confirm the Marketplace lists
    1.4.1.
- [x] T-08.14 Candidate and acceptance (`RELEASE.md` steps 7–9): ✅ (completed: 2026-12-04; `make dist` and `make dist-verify` passed; Linux acceptance automated matrix passed, evidence `build/acceptance/20261204T151657Z`; the in-person editor check and Windows acceptance were waived by the owner, so the record keeps `editor_build_run: false` and `make acceptance-check` was not run to completion)
  - Run `make dist` and `make dist-verify`, and fill the notes table.
  - Linux acceptance, with the owner's editor check and `make acceptance-check`.
  - Windows acceptance only on the owner's ruling (D8). Afterwards remove rc24
    and `C:\ProgramData\Clorraine`.
- [x] T-08.15 Publish and close out (`RELEASE.md` steps 10–12): ✅ (completed: 2026-12-04; prerelease `v1.4.1` with four assets and `SHA256SUMS`, downloaded copies verified; `main` fast-forwarded; issues closed as listed below)
  - Issues to leave open (their rows still cite them): #190 (deep-chain locals and zero literals) and #193 (unclassified initializers). #186 and #189 close: their residuals are filed as #197, #199, and #203.
  - **Approval:** create the prerelease with the four assets and `SHA256SUMS`.
  - Commit the roadmap row T-08 as ✅ (with any Windows waiver note) and the
    plan's final progress on `release-1.4.1`.
  - **Approval:** fast-forward `main` to `release-1.4.1` and push.
  - Confirm the `check` and `docs` runs.
  - Install from the published release on Linux, plus Windows only if it was
    not waived.
  - **Approval:** close #185–#193, the Phase B issues (#141, #143, #155,
    #160, #163, #164, #166, #169, #207, #208), the Phase B2 issues (#195,
    #196, #197, #201, #204, #210, #211), #209, and #205, with a link to the
    release. Leave open #190, #193, and #198, and any issue whose fix was
    narrowed.
  - Leave the Discord text for the owner to paste.

**Task verify:**

- Every task: `make -C docker exec CMD="cargo test --test v141_bug_batch_spec_test"`.
  The suite reads `RDC_ASAN` and `RDC_UBSAN`, so `make asan` and `make ubsan`
  include it with sanitized child builds.
- T-08.1–T-08.9, before commit: `make -C docker exec CMD="cargo test --workspace"`.

**Verify (gate):** `make check && make asan && make ubsan`, plus the bench
comparison and the reviews at T-08.11. `make verify` and `make site-check` run
on the release commit, per `RELEASE.md` step 3.

## Follow-ups

These issues are filed at T-08.10, out of scope for this batch:

| Defect found in preflight | Evidence |
|---|---|
| `>=` or `>>=` right after a type argument list is a syntax error (`let a: G<i32>= …`) | `expect_type_args_close` does not split `GtEq`/`ShrEq` (`compiler/src/parse/types.rs:309–325`) |
| The declared form `let w: S0 = S0 {};` reports `E10207` twice | `sema/mod.rs:1117` and `sema/expr.rs:1457` both report it |
| An overlay value passed as an argument, or bound by a local `const`, is accepted | `check_const` (`sema/stmt.rs:172`) never calls `check_overlay_value` |
| A row slice inside a function-pointer field (`func(P[][2]): u8`) is declared after the struct | `compiler/src/codegen.rs:868–870` |
| #189 via a local variable (`let d = c.v; return d.v;`) is not checked per instance | needs origin tracking such as `declare_with_origin` |
| `global_init_order` is quadratic in the number of globals | `compiler/src/codegen/init.rs:69–121`; 30,000 independent constants take 75 s in debug |
| `deep_type_walks_spec_test.rs` still caps its strict build at 500 levels, citing #190 | `:2273–2294`; raising it changes a spec suite and needs a ruling |

## Risks and guards

| Risk | Guard |
|---|---|
| #189 changes the opaque-projection key used by five readers | Keep the single-member diagnostics and the unsafe gate pinned. The positive instance test must run. The semantics review checks every reader. |
| #193 changes constant evaluation and lowering | Existing `consts` unit tests and the extent and enum suites stay unchanged. The work list keeps cycle and forward-reference diagnostics for classified shapes, and the recursive fallback handles only unclassified ones. The negative-cache and long-cycle cases are new. |
| #190 changes emitted C for every struct | The strict builds in `make check`. `bench-shape` (m68k GCC, vbcc, freestanding) in the release `make verify`. `bench-compare` at T-08.11. The emission diff in the phase review. |
| #187 changes `empty_state` for every enum-typed hoisted local and temporary (about 70 callers through `compiler/src/codegen.rs:1000`) | The emission diff and the strict builds. The new enum unit assertion. |
| #192 changes IR types for generic calls | The new repro, the `GN<T>` variant, and the non-colliding control. Existing generic suites. The emission-integrity review. |
| Emission changes break existing text pins | `cargo test --workspace` before each bug-task commit. Only the three #191 pins are expected to change. |
| The release repeats the v1.4.0 acceptance traps | Do not put `ulimit -f` around acceptance. Confirm no `fs-uae`/`Xvfb` process survives before a rerun. |
| Actions minutes are limited | Batch pushes. Do not push only to see CI. The local `make verify` is the gate. |
