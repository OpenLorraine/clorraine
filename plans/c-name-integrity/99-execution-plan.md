# Execution Plan: C Name Integrity

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-11-28 20:40
> **Progress**: 44/44 tasks (100%)
> **CodeOps Artifact Schema**: 1

## Overview

The plan has five phases:
1. The name list and source-name escaping for locals and parameters (#61).
2. Fields, captures, and enum constants (#61, the rest of "every").
3. Generated symbols (#64).
4. Line mapping (ASM-WS3-005).
5. Driver paths, docs, and the final gate (ASM-WS3-006).

Every feature phase follows the specification-first order. Each phase's docs step changes only
documentation.

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
| ----- | ----- | ----- |
| 1 | Name list; locals and parameters | 10 |
| 2 | Fields, captures, enum constants | 10 |
| 3 | Generated symbols | 8 |
| 4 | Line mapping | 8 |
| 5 | Driver paths, docs, final gate | 8 |

**Total: 44 tasks across 5 phases.**

> **⚠️ EXECUTION RULE — APPLIES TO EVERY AGENT EXECUTING THIS PLAN:**
>
> The task checkboxes in the phase sections below are the **single source of truth** for
> progress. Every task line appears exactly once in this document. The executing agent MUST:
>
> 1. **On implementation:** mark the task `[~]` with a timestamp —
>    `- [~] 1.1.1 Task description ⏳ (implemented: YYYY-MM-DD HH:MM)`
> 2. **On verify pass:** promote it to `[x]` —
>    `- [x] 1.1.1 Task description ✅ (completed: YYYY-MM-DD HH:MM)`
> 3. **Update the Progress header** (`> **Progress**: X/Y tasks (Z%)`) and the Last Updated
>    stamp after EVERY task — never batch updates. Only `[x]` counts as complete.
> 4. **Resume** by scanning the phase sections top-to-bottom: the first `[~]` task is resumed
>    first, else the first `[ ]` task.
> 5. **On blocker:** mark the task `[!]` and append `Blocked: <short reason>` on the same line.
>    The plan lifecycle is `Ready`, `Executing`, `Done`, or `Blocked`, derived from these markers.
>
> Timestamps come from `date '+%Y-%m-%d %H:%M'` — never invented. Failure to keep the marks
> current means progress is invisible after crashes, context resets, or session handoffs.

Rules for every task:
- Commits (`--auto-commit`): one commit and push per phase through the git-commit skill in push
  mode, after the phase gate and review, so `main` never carries a red spec test. Gates run with
  `IMAGE=clorraine-sdk:windows-cli`.
- Known limitations (AGENTS.md prime directive): before each phase commit, re-read
  `docs/known-limitations.md` and `site/guide/known-limitations.md` against the phase's change,
  make the edits [03-04 §Docs](03-04-driver-paths-and-docs.md#docs-ar-14-ar-22-ar-23-agentsmd-prime-directive)
  lists for that phase (and any other it makes stale), and otherwise write "known limitations:
  unchanged" in the commit message.
- Source, tests, and doc comments restate rationale in plain language. They never cite AR/ST/ASM/
  DEF/PF identifiers or `plans/` (AGENTS.md).
- Probe and scratch output goes under `build/tmp`, under `timeout` and `ulimit -f 1048576`.
- Review dispatch per phase (AGENTS.md, codegen and symbol-name changes): correctness reviewer,
  memory-safety auditor, emission-integrity auditor; plus `amiga-platform-reviewer` in Phases 1
  and 4 ([00-index §Specialist Agents](00-index.md#specialist-agents)). Each packet carries the
  blast-radius and test-integrity steps.
- Pins: impl and unit pins that change are updated as intended and listed in the phase notes; a
  spec-test pin conflict stops the phase for a ruling (AR-25).
- rc24 completeness command (Phases 1 and 5; AR-27, runtime): the rc24 GCC needs glibc 2.38 and
  does not run inside the image, so the test is built in the container and run on the host:
  `make -C docker exec IMAGE=clorraine-sdk:windows-cli CMD="cargo test --no-run --test c_name_integrity_impl_test"`,
  then on the host
  `CLORRAINE_RC24_ROOT=$HOME/.local/share/clorraine/toolchains/rc24 "$(ls -t target/debug/deps/c_name_integrity_impl_test-* | grep -v '\.d$' | head -1)" --exact <rc24 test name>`
  (the name is recorded in the notes below). The test fails, not skips, when the variable is set
  and the root is unusable.

---

## Phase 1: Name list; locals and parameters

> **Phase baseline tree**: c6d6b785ba8b08de419a1a41a3f307d3226c58db
> **Expected modification set**: `compiler/tests/c_name_integrity_{spec,impl}_test.rs`, `compiler/tests/fixtures/c_name_integrity/`, `compiler/src/codegen/c_names.txt`, `compiler/src/{codegen,ir,own}.rs`, `compiler/src/own/lower.rs`, `compiler/src/codegen/{expr,function}.rs`, pinned impl tests under `compiler/tests/`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: xhigh — a cross-leg data extraction plus a naming change every program's C goes through.

### Step 1.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-1..ST-6, ST-11, ST-25 · [03-01](03-01-source-names.md) · AR-2, AR-5, AR-17..AR-19

- [x] 1.1.1 [spec-author] Write the fixtures (probes 340 and 341 copies; the ST-3..ST-6, ST-11, and ST-25 programs) and the spec tests for ST-1..ST-6, ST-11, ST-25 with the three-profile runner and the vbcc build (skip, one retry on `No config file!`, exit status only), SDK skip — `compiler/tests/c_name_integrity_spec_test.rs`, `compiler/tests/fixtures/c_name_integrity/` ✅ (completed: 2026-11-28 12:05; delegated to the spec-test-author role, implementation-blind; eight fixtures, probe copies byte-identical)
- [x] 1.1.2 Red phase: `cargo test --test c_name_integrity_spec_test`; record each case failing except ST-11 and ST-25 (guards) ✅ (completed: 2026-11-28 12:05; 2 passed, 6 failed: ST-1..ST-6 fail on every leg they run with C compiler errors (`restrict`/`_Bool` declarators, `NULL`/`TRUE` macros, `__LINE__`/`__func__`, `called object 'memcpy'`, `FreeString`/`libnix`/`textPen`, the `EOF`/`restrict` prototype); ST-11 and ST-25 pass)

### Step 1.2: Implementation

**Reference**: [03-01 §Proposed Changes](03-01-source-names.md#proposed-changes) · AR-5..AR-7, AR-17..AR-19, AR-26

- [x] 1.2.1 Write the sample program and run the AR-19 extraction (macros `-dM`, functions `-aux-info`, typedefs/objects/enumerators by the 03-01 scan) for every leg in the SDK image and against the rc24 root; record the exact commands in the notes below; write the sorted union — `compiler/src/codegen/c_names.txt` ✅ (completed: 2026-11-28 12:07; 8,721 names; both completeness cases and the recall case pass in the image and, for rc24, on the host)
- [x] 1.2.2 Implement the escape classes, the lazily parsed list with binary search, and `escape` (`_0` rule, `""` → `_0`); retire the `cl_` keyword prefix — `compiler/src/codegen.rs` ✅ (completed: 2026-11-28 12:09; task check: `cargo build --workspace` and the `escape_c_name` doc examples; the stale `cl_` unit asserts are 1.3.2's pins)
- [x] 1.2.3 Add `generated: bool` to `ir::Local` (set from the binding; `Builder::add_local` defaults to `false`); add the source-name entry point and route non-generated locals (`function.rs:197-203,296-304`) and every parameter list through it, with the counter skipping class members; keep generated locals on plain `unique_local` and the not-in-table fallbacks on plain `sanitize` — `compiler/src/{ir,own,codegen}.rs`, `compiler/src/own/lower.rs`, `codegen/{expr,function}.rs` ✅ (completed: 2026-11-28 12:10; `source_c_name` / `unique_source_local` / `first_free_spelling` in `codegen.rs`, one `name_locals` for functions and lifted lambdas in `function.rs`; `expr.rs` needed no change because its fallbacks keep plain `sanitize_identifier`; build clean)
- [x] 1.2.4 Green phase: ST-1..ST-6, ST-11, ST-25 pass ✅ (completed: 2026-11-28 12:10; `cargo test --test c_name_integrity_spec_test`: 8 passed, 0 failed, every leg including vbcc)

### Step 1.3: Implementation tests and hardening

**Reference**: [07 §Implementation Tests](07-testing-strategy.md#implementation-tests-edge-cases-internals)

- [x] 1.3.1 Write the completeness test (every available leg, the scanner's recall against `-aux-info`, rc24 with `CLORRAINE_RC24_ROOT`, sorted, unique, `_0` invariant), the escape-function tests (incl. `""`, triple shadowing), and the generated-name tests (incl. generated vs source `__cl_owned0`, every source local in the table) — `compiler/tests/c_name_integrity_impl_test.rs` ✅ (completed: 2026-11-28 12:14; 10 cases pass; the counter-skip case over `DAY_1..DAY_7` is a `codegen.rs` unit test in 1.3.2, because the counter is internal; note: when a source local already holds `__cl_owned0`, the IR names the generated owner `__cl_owned0#<n>`, spelled `__cl_owned0_<n>` as before)
- [x] 1.3.2 Update the pins that intentionally change (`codegen.rs:1300-1307`, the doc comment at `codegen_ownership_impl_test.rs:381`, any stdlib parameter spelling such as `index`, `socket`) and list them below — `compiler/tests/`, `compiler/src/codegen.rs` ✅ (completed: 2026-11-28 12:20; a full `cargo test --workspace --no-fail-fast` found five failing targets, all impl or unit pins and no spec test; list in the notes; the five targets pass)
- [x] 1.3.3 Known limitations: re-evaluate both files; update `docs/known-limitations.md` §7 for escaped locals and parameters — `docs/known-limitations.md`, `site/guide/known-limitations.md` if stale ✅ (completed: 2026-11-28 12:22; §7 retitled "C names: source names, runtime symbols, and generated helpers" with a locals-and-parameters part: the classes, the `_0` spelling, the retired `cl_` prefix, the committed list and its test, and four limits (fields/captures/enum constants still raw until Phase 2, other C libraries and toolchains, vbcc predefines, locals spelled like the program's own symbols); the site summary has no naming rows and no stale statement, unchanged)
- [x] 1.3.4 Phase gate: `make check`; the rc24 completeness command ✅ (completed: 2026-11-28 12:28; `make check IMAGE=clorraine-sdk:windows-cli` rc=0 (165 suites ok, fuzz smoke 28 cases, 0 failures; the `floors`/`repeat` FAILED lines are the bench harness unit tests' expected fixture output); rc24 completeness case passes on the host)

**Deliverables**:
- [x] ST-1..ST-6, ST-11, ST-25 green; the list committed and complete for every leg

**Verify (gate)**: `make check` and the rc24 completeness command

**Review (2026-11-28)**: correctness reviewer (general agent with the
`correctness-reviewer` brief; the role is not a registered subagent here), memory-safety
auditor, emission-integrity auditor, amiga-platform-reviewer, dispatched in parallel on the
phase diff from baseline `c6d6b785`. Correctness: RV-001..RV-004 minor (vacuous template check,
no lambda-local test, a doc comment ahead of Phase 2, an enum-constant local not in §7).
Memory safety: no defect; RV-005 minor (no committed ASan run of the runtime-names fixture;
probe clean; accepted, report-only). Emission: 9,744 base/head pairs, 99 differ, all intended
spelling changes; no finding; pre-existing: the `ffi abs` fixture conflicts with libnix's `abs`
on m68k (base too; outside this plan). Amiga: SR-001 major (the impl test's `vamos --version`
probe made both m68k runs skip), SR-002..SR-004 minor. Auto-design rulings: every finding but
RV-005 fixed (fix baseline `00edfd70`). Re-review (amiga-platform-reviewer, once, on the fix
diff): all eight resolved with evidence (the m68k runs now execute and fail on a wrong value);
SR-005 minor (the 03-01 vbcc row was stale) fixed in the plan doc.

---

## Phase 2: Fields, captures, enum constants

> **Phase baseline tree**: 7e42ce9f83b26a18b89f72be409e38a27b19cd6a (after Phase 1 commit `e42730c2`)
> **Expected modification set**: `compiler/tests/c_name_integrity_{spec,impl}_test.rs`, `compiler/tests/fixtures/c_name_integrity/`, `compiler/src/codegen.rs`, `compiler/src/codegen/{program,expr,drop,guards,calls,function,cleanup}.rs`, pinned impl tests under `compiler/tests/` (incl. `compiler_robustness_impl_test.rs`, `checker_conformance_impl_test.rs`), `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: high — many emission sites must spell one member name the same way.

### Step 2.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-7..ST-10 · [03-01](03-01-source-names.md) · AR-2, AR-15, AR-16, AR-18

- [x] 2.1.1 [spec-author] Add the ST-7..ST-10 fixtures and spec tests (ST-10 in the default and `--release` builds) — `compiler/tests/c_name_integrity_spec_test.rs`, `compiler/tests/fixtures/c_name_integrity/` ✅ (completed: 2026-11-28 13:24; delegated to the spec-test-author role, implementation-blind; four fixtures, five tests (ST-10 default and release); ST-7 also checks both module-level structs field by field, ST-8 also writes a `borrow` capture named `restrict`, ST-9 also checks every profile's emission for enum `#define`s)
- [x] 2.1.2 Red phase: run the declared spec file; record ST-7..ST-10 failing ✅ (completed: 2026-11-28 13:24; 8 passed, 5 failed: ST-7 `two or more data types` (field `long`/`int`) and the `EOF` macro; ST-8 the capture struct's `int`/`restrict` fields; ST-9 `"INT_MIN"`/`"INT_MAX"`/`"MEMF_CHIP"` redefined and four enum `#define`s on every profile; ST-10 default `"A_B_C" redefined` and the `Color_Red` macro in the local's declaration; ST-10 release the `Color_Red` build error)

### Step 2.2: Implementation

**Reference**: [03-01 §Source-name entry point](03-01-source-names.md#source-name-entry-point-ar-17) · AR-16, AR-18

- [x] 2.2.1 Add the member-spelling helper; spell struct members through it at the definition (`program.rs:886-889`, names at `:954`) and the expression sites (`expr.rs:66-70,205-210,583-636,711-735`) — `compiler/src/codegen/{program,expr}.rs` ✅ (completed: 2026-11-28 13:30; `member_c_name` and `member_path` in `codegen.rs`; the struct definition (`program.rs`), `ValueKind::Member`, `Projection::Field`, and the local and global dotted paths (`expr.rs`) spell members through it)
- [x] 2.2.2 Spell members through the helper at every other site (drops, guards, `offsetof`, `program.rs:1468,1551,2781`, `function.rs:3148`); record the grep of `\.\{|->\{|offsetof` over `compiler/src/codegen/` and its result in the notes as the site audit — `compiler/src/codegen/{drop,guards,calls,function,program}.rs` ✅ (completed: 2026-11-28 13:30; drops (`drop.rs:95,236`), literal field stores (`guards.rs:1564,1639`), `offsetof` (`calls.rs:497`, also the constant-context lowering, which reaches the same renderer), projection accessors (`program.rs:1522`), initializer and statement field stores (`program.rs:2752`, `function.rs:3157`); site audit in the notes)
- [x] 2.2.3 Spell capture fields through the helper at the environment definition and every capture read — `compiler/src/codegen/{program,expr,function}.rs` ✅ (completed: 2026-11-28 13:30; the environment struct field (`program.rs` closure declarations), `PlaceBase::EnvField` reads, and the func-typed capture callee (`expr.rs`); environment literals are positional)
- [x] 2.2.4 Emit each enum constant use as its parenthesized folded value and remove the `#define` loop; update the seven enum-spelling pins (`compiler_robustness_impl_test.rs:449-450,465-466,576-577`, `checker_conformance_impl_test.rs:1510`) — `compiler/src/codegen/{program,expr}.rs`, `compiler/tests/{compiler_robustness,checker_conformance}_impl_test.rs` ✅ (completed: 2026-11-28 13:30; each enum keeps its folded member values on `EnumInfo` (folded once in `collect`); `path()` writes `(<value>)`; `emit_enum` writes only the typedef; seven pins updated, listed in the notes)
- [x] 2.2.5 Green phase: ST-1..ST-11, ST-25 pass ✅ (completed: 2026-11-28 13:30; spec file 13 passed, 0 failed; `cargo test --workspace --no-fail-fast` rc=0 after the seven enum pins)

### Step 2.3: Implementation tests and hardening

- [x] 2.3.1 Add impl tests: keyword-named and class-3 fields through every member form (07 list) built with the strict host and m68k flags; a capture through each capture site; update and list pins — `compiler/tests/c_name_integrity_impl_test.rs` ✅ (completed: 2026-11-28 13:35; two cases: every member form plus copy, func-typed, and borrow captures (`13 4 13 5 8 4 30 12 7 9` on host, nix20, nix13; the emitted C shows `rows.register_0[0]`, `FreeString(owner.int_0)`, `offsetof(ClInner, EOF_0)`, `(__env->register_0)(x)`, `(*__env->restrict_0)`), and the runtime members `ptr`/`len`/`fn`/`env` kept by the escape; no further pins)
- [x] 2.3.2 Known limitations: re-evaluate both files; update §7 for fields, captures, and enum constants emitted as values ✅ (completed: 2026-11-28 13:35; §7 part retitled "Source names: locals, parameters, fields, and captures", fields and captures described, enum constants emitted as values, the fields/captures/enum limit row removed; §8's "an enum macro agrees with `sizeof`" corrected to the emitted value; site summary re-read: no naming rows, its enum bullets stay true, unchanged)
- [x] 2.3.3 Phase gate: `make check` ✅ (completed: 2026-11-28 13:41; `make check IMAGE=clorraine-sdk:windows-cli` rc=0, 165 suites ok, fuzz 28 cases 0 failures)

**Verify (gate)**: `make check`

**Review (2026-11-28)**: correctness reviewer (general agent with the brief), memory-safety
auditor, emission-integrity auditor, in parallel on the phase diff from baseline `7e42ce9f`.
Memory safety: no finding (sibling owned fields `int`/`int_0` probed under ASan; a deliberate
wrong-member mutation was caught). Emission: 20,328 base/head emissions, every difference an
intended member spelling or enum value; one MINOR, the same root as RV-006. Correctness: RV-006
major (an enum member the emitter's same-named enum lacks became a silent `(0)`, where base failed
the C build); RV-007 minor (the member-form test reached 10 of 18 member sites); RV-008 minor (two
comments still named the enum macros). Auto-design rulings (fix baseline `842266f2`): RV-006 fixed
by keeping the undeclared `<Enum>_<Member>` spelling for a missing member, with a regression case;
RV-007 fixed by adding module-initializer, func-typed-field, conditional-literal, and qualified
shapes, mutation-checked: the projection accessor and the module-initializer field store are now
caught; the `path()` field branches, the guarded literal stores (`guards.rs:1564,1639`), and the
drop-expression form (`drop.rs:236`) are reached by no source form found and stay covered by
inspection and the two auditors' sweeps, and the test's doc comment names only what it proves;
RV-008 fixed; RV-009 (the pre-existing enum and vbcc `offsetof` defects both auditors found) recorded
in `docs/known-limitations.md` §8. Re-review (correctness reviewer, once, on the fix diff):
RV-006 and RV-008 resolved; RV-010 minor (a missing member's `<Enum>_<Member>` spelling could still
meet a same-named local or header macro) fixed by writing it as `__cl_undeclared_<Enum>_<Member>`,
which nothing declares, with the regression case beside a local `Color_Blue`, and the §8 row
corrected (with the `E10212` case); RV-011 minor (`guards.rs:1564` and `drop.rs:236` are reachable:
a view-array struct literal and an owned struct literal with a guarded field in a short-circuit
operand) fixed by adding both shapes, mutation-checked as caught; RV-012 minor (the mutation script
restored files with their old timestamps, so cargo kept a library built from the last mutant)
fixed by touching the restored files, a fresh rebuild before every later run, and a script that
updates the timestamp on restore. Still unreached and covered by inspection: the `path()` field
branches (`expr.rs` local dotted path and `global_binding_path`) and `guards.rs:1639` (an omitted
literal field, unreachable from source because a literal lists every field, E10203).

---

## Phase 3: Generated symbols

> **Phase baseline tree**: 6f98e09aad09a70acc76431c3a0df2dcff115a69 (after Phase 2 commit `4240d4de`)
> **Expected modification set**: `compiler/tests/c_name_integrity_{spec,impl}_test.rs`, `compiler/tests/fixtures/c_name_integrity/`, `compiler/src/codegen.rs`, `compiler/src/codegen/{program,expr,function,drop}.rs`, pinned impl tests under `compiler/tests/`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: high — symbol reservation with loops that must terminate and stay exact.

### Step 3.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-12..ST-17, ST-26, ST-27 · [03-02](03-02-generated-symbols.md) · AR-3, AR-8, AR-20

- [x] 3.1.1 [spec-author] Add the ST-12..ST-17, ST-26, ST-27 fixtures and spec tests (multi-file sources passed together to `clc`) — `compiler/tests/c_name_integrity_spec_test.rs`, `compiler/tests/fixtures/c_name_integrity/` ✅ (completed: 2026-11-28 15:51; delegated to the spec-test-author role, implementation-blind; nine tests (ST-16 as two), five multi-file fixture folders, four single files)
- [x] 3.1.2 Red phase: run the declared spec file; record ST-12..ST-16, ST-26, ST-27 failing (ST-16 (b) with the duplicate `cl_lambda_0__i32`), ST-17 passing (guard) ✅ (completed: 2026-11-28 15:51; 14 passed, 8 failed on every leg: conflicting types for `cl_get__Point` (ST-12, ST-13), `cl_box_alloc__i32` (ST-14, ST-16 a), `cl_zero_ClRec` (ST-15), `cl_get__Holder__i32` (ST-26), `cl_string_view` (ST-27), and `redefinition of cl_lambda_0__i32` (ST-16 b); ST-17 passes)

### Step 3.2: Implementation

**Reference**: [03-02 §Proposed Changes](03-02-generated-symbols.md#proposed-changes) · AR-20

- [x] 3.2.1 Build the instance symbol map before emission in monomorphization order (earlier instances, helper families, shim set, fixed prelude helpers) and route the four sites through it — `compiler/src/codegen.rs`, `codegen/{program,expr,function}.rs` ✅ (completed: 2026-11-28 15:55; `assign_instance_symbols` builds `instance_symbols` in `collect`, in monomorphization order; prototypes, definitions, calls, and private references read it through `instance_symbol`)
- [x] 3.2.2 Add the trigger families and the fixed prelude names; build the exact generated sets (zero helpers per emitted struct unit plus `cl_zero_ClStr`); make `is_taken_symbol`, the instance loop, and `check_ffi_collisions` use them — `compiler/src/codegen.rs` ✅ (completed: 2026-11-28 15:55; `generic_prefixes`, `GENERATED_HELPER_FAMILIES` (`cl_box_alloc__`, `cl_box_drop__`, `cl_zero_Cl`, `cl_lambda_`, `cl_hook_`), `FIXED_PRELUDE_HELPERS` (`cl_str`, `cl_string_view`, `cl_zero_ClStr`, plus the always-written `cl_string_ptr`/`cl_string_len` prototypes), and the exact `generated_symbols` from `generated_helper_symbols` (Box pairs per key, zero helpers per struct unit and slice, lifted symbols, hook support); `is_reserved_symbol`, `is_taken_symbol`, the instance loop, and `check_ffi_collisions` use them)
- [x] 3.2.3 Green phase: ST-1..ST-17, ST-25..ST-27 pass ✅ (completed: 2026-11-28 15:55; spec file 22 passed; `cargo test --workspace --no-fail-fast` rc=0 with no pin change)

### Step 3.3: Implementation tests and hardening

- [x] 3.3.1 Add impl tests: every generated family in the exact sets, a `__user` candidate equal to a real helper (an unmoved `struct Rec__user` beside `module zero; func ClRec`), an `ffi` literal equal to an instance or an emitted helper (E11101), loop termination; update and list pins — `compiler/tests/c_name_integrity_impl_test.rs` ✅ (completed: 2026-11-28 16:03; four cases: a `__user` candidate equal to an emitted helper (`module box; func alloc` spells the shim's `cl_box_alloc`, whose candidate `cl_box_alloc__user` is the Box helper of a boxed `struct user`, so the function becomes `cl_box_alloc__user_`; prints `6 4` on host, nix20, nix13), `ffi` literals spelling an instance, a zero helper, and a fixed prelude helper (E11101) and an unemitted Box helper (legal), hook support beside `module hook; func env_find` (host, linked with the hook fixture, `15 7`), and the `ClRec`/`ClRec__user`/`ClRec__user_` loop; every family also has a spec case (instances ST-12/13/26, Box ST-14/16a, zero ST-15, lambda ST-16b, prelude ST-27). Runtime note (mechanical): the plan's `struct Rec__user` cannot meet `cl_zero_ClRec__user`, because a struct name holding `__` is length-prefixed (`Clu9_Rec__user`), so the Box case stands in for it. The first run found `check_ffi_collisions` missing the fixed prelude set; fixed by one `is_emitted_symbol` predicate. No pins changed)
- [x] 3.3.2 Known limitations: re-evaluate both files; add the §7 instance and helper rows and narrow the §11 "Hook symbol names" and "Box helper names" rows ✅ (completed: 2026-11-28 16:03; §7 "Runtime symbols and generated helpers" rewritten for the families, the instance map and its order, six new rows, and the `ffi` rule; §11 rows narrowed to helpers the program does not emit; site summary has no symbol rows, unchanged)
- [x] 3.3.3 Phase gate: `make check` ✅ (completed: 2026-11-28 16:10; rc=0, 165 suites ok, fuzz 28 cases 0 failures)

**Verify (gate)**: `make check`

**Review (2026-11-28)**: correctness reviewer (general agent with the brief), memory-safety
auditor, emission-integrity auditor, in parallel on the phase diff from baseline `6f98e09a`.
Memory safety: no finding (owning instances, colliding Box/zero/lambda/hook shapes, a four-way
instance chain in four discovery orders, all clean under ASan and on vamos; a misroute mutation was
caught). Emission: no non-colliding program changed over the corpus and 5,428 captured test
programs; every difference a collision rename fixing a base build failure; MINOR-1 (the §7
"non-colliding … keep their symbol" sentence is false for family-only spellings) and MINOR-2 (a
doc comment split around the new function), the same as RV-014 and RV-015. Correctness: RV-013
major (the slice-zero, lifted-lambda, and hook-support exact sets were pinned by no test; a mutant
without them let `ffi cl_lambda_0` silently run the lifted lambda); RV-014..RV-017 minor (the §7
sentence, the split doc comment, a false `Rec__user` doc example, and E11101 help that advised
importing a stdlib module for a generated-symbol clash). Auto-design rulings (fix baseline
`35629034`): RV-013 fixed by three `ffi` rows (`cl_lambda_0`, `cl_hook_env_find` in a capturing-hook
program, `cl_zero_ClSlice_u8` with a `u8[]` signature), each caught by its own single-family mutant
in a copy of the tree; RV-014 fixed (§7 now says a family spelling takes the suffix even without a
matching helper); RV-015 fixed (the function moved above `lifted_emissions`' doc); RV-016 fixed (the
Box example); RV-017 fixed (the help names the generated symbol when that is the cause, asserted by
the test); RV-018 (pre-existing: an `ffi` literal equal to one of the program's own mangled symbols
fails the C build) recorded in §7. Re-review (correctness reviewer, once, on the fix diff):
RV-014..RV-016 resolved, RV-017 resolved for the phase's generated symbols; RV-013 only partly:
RV-019 major (the hook wrapper and trampoline entries were still unpinned; a mutant without them
lets `ffi cl_hooktramp_0` bind to the generated trampoline); RV-020 minor (`cl_init_<module>` clashes
still got the stdlib-import help, and the runtime side of the help split was unpinned); RV-021 minor
(§7 listed `cl_init_*` as a family; it is an exact set); RV-022 minor (the same-shape `ffi` literal
binds to the user's function rather than failing). The re-review cap is spent, so auto-design
selected one technical correction and no third pass ran: `cl_hookwrap_0` and `cl_hooktramp_0` rows
(a copy-based mutant without the wrapper loop is caught on `cl_hookwrap_0`); `is_module_initializer`
classifies `cl_init_<module>` as generated before the runtime branch, with a `cl_init_FfiMeets` row
(generated help) and a `cl_free` row (runtime help); §7 corrected for RV-021 and RV-022.
`make check` rc=0 after the correction.

---

## Phase 4: Line mapping

> **Phase baseline tree**: f757095422366ce7a2502d00fd916b0d2cde6240 (after Phase 3 commit `a6796469`)
> **Expected modification set**: `compiler/tests/c_name_integrity_{spec,impl}_test.rs`, `compiler/src/profile.rs`, `compiler/src/codegen.rs`, `compiler/src/codegen/{program,function,cleanup}.rs`, `compiler/src/sema/mod.rs`, `compiler/src/types/mod.rs` (and any sema site that builds a `ClosureSite`), pinned impl tests under `compiler/tests/`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, this plan folder · scope mode: strict
> **Reasoning**: medium — directive placement plus a new profile accessor for the suffix.

### Step 4.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-18..ST-20 · [03-03](03-03-line-mapping.md) · AR-9, AR-21

- [x] 4.1.1 [spec-author] Add the ST-18..ST-20 spec tests — `compiler/tests/c_name_integrity_spec_test.rs` ✅ (completed: 2026-11-28 17:26; delegated to the spec-test-author role, implementation-blind; fixture `line_mapping.clo` (`twice` line 5, `thrice` 9, `main` 13, lambda 15) and a documented top-level-item scanner)
- [x] 4.1.2 Red phase: run the declared spec file; record ST-18..ST-20 failing ✅ (completed: 2026-11-28 17:26; 22 passed, 3 failed: ST-18 the entry stub, every function header, and the lambda follow `}` with no directive; ST-19 no `#line 1 "compiler/runtime/…"`; ST-20 GCC names `line_mapping.clo:4967`)

### Step 4.2: Implementation

**Reference**: [03-03 §Proposed Changes](03-03-line-mapping.md#proposed-changes) · AR-21

- [x] 4.2.1 Add the suffix-pieces accessor beside the unchanged `shim_suffix()` (same `include_str!` constants, join-equality unit test) and write `#line 1 "compiler/runtime/<file>"` before each named piece in the emitter's suffix step — `compiler/src/profile.rs`, `compiler/src/codegen.rs` ✅ (completed: 2026-11-28 17:35; `SuffixPiece` and `shim_suffix_pieces()` in `profile.rs`; the pieces are the one source and `shim_suffix()` joins them once into a static, keeping its `&'static str` signature and bytes without embedding the files twice; `emit_shim_suffix` writes `#line 1 "compiler/runtime/<file>"` before each named piece; join-and-order unit test)
- [x] 4.2.2 Record the lambda span on `ClosureSite` and the hook lambda span on its hook call site; write the per-item `#line` for initializers, functions and instances, lifted lambdas, hook support, and the entry stub — `compiler/src/sema/mod.rs`, `compiler/src/types/mod.rs`, `compiler/src/codegen/{program,function}.rs` ✅ (completed: 2026-11-28 17:35; `#line` before each module initializer (the module declaration, through a new `load::Module::decl_span`), function and instance header (`FuncDecl.span`), lifted lambda, hook trampoline and wrapper (the callback lambda), the env-stack items (the first hook lambda, repeated), and the entry stub (`main`); mechanism notes below)
- [x] 4.2.3 Green phase: ST-1..ST-20, ST-25..ST-27 pass; `stage_spec_test`, `windows_cli_spec_test`, and `amiga_optional_spec_test` still pass ✅ (completed: 2026-11-28 17:35; spec file 25 passed; stage 25, windows_cli 32, amiga_optional 56 passed; `cargo test --workspace --no-fail-fast` rc=0 with no pin change)

### Step 4.3: Implementation tests and hardening

- [x] 4.3.1 Add the every-item-has-a-directive impl test over one corpus program per profile; update and list pins — `compiler/tests/c_name_integrity_impl_test.rs` ✅ (completed: 2026-11-28 17:36; buffer-container (host), string-parser (hosted-amiga), file-copier (hosted-amiga-13), freestanding, and a capturing-hook program; each scan finds a floor of items; seven runtime directives on hosted-amiga only; no pins changed)
- [x] 4.3.2 Known limitations: re-evaluate both files; add the runtime-file `#line` mapping and its debugger residual to §7 ✅ (completed: 2026-11-28 17:36; §7 "Line mapping of emitted C" with the runtime-file and pre-first-`#line` limits; site summary has no line-mapping row, unchanged)
- [x] 4.3.3 Phase gate: `make check`; `make corpus-amiga` ✅ (completed: 2026-11-28 17:42; `make check` rc=0, 165 suites, fuzz 0 failures; `make corpus-amiga` rc=0, all portable programs match on hosted-amiga)

**Verify (gate)**: `make check && make corpus-amiga`

**Review (2026-11-28)**: correctness reviewer (general agent with the brief), memory-safety
auditor, emission-integrity auditor, amiga-platform-reviewer, in parallel on the phase diff from
baseline `f7570954`. Amiga: no finding (suffix byte-identical after removing the directives; GCC
and vbcc name each runtime file and line for an injected error in all seven files; `-g` debug info
and gdb name the runtime files; release executables unchanged). Memory safety: no finding (10,546
units byte-identical to base once `#line` is removed; ASan unchanged); pre-existing: a reassignment
that reads a view of the old value is a heap use-after-free (recorded in §8). Correctness and
emission: RV-023 major (both reviewers: a capture-less lambda's `#line` came from a sema map keyed
by a different numbering, so mixed, initializer, `defer`, and multi-file programs got another
lambda's line, another file, or none); RV-024 major (the vbcc warning-free checks in
`corpus-amiga.sh` and `bench-shape.sh` matched only the program's file name, so warnings in the
runtime files, now attributed to `compiler/runtime/…`, went unseen; the amigaguide and rtg checks
were already blind to the suffix on base, reported, not changed under strict scope); RV-025 minor
(§7 overclaimed hoisted-declaration lines). Auto-design rulings (fix baseline `fe3cb952`): RV-023
fixed by `ir::Function::lambda_span`, with a regression case mixing module-level, capturing,
capture-less, initializer, and `defer` lambdas on host and hosted-amiga; RV-024 fixed by matching
`compiler/runtime/` too; RV-025 fixed in §7, with the pre-existing initializer-lambda body mapping
recorded. `docker/scripts/{corpus-amiga,bench-shape}.sh` and `compiler/src/{ir,own/lower}.rs` join
the phase's modification set. Re-review (correctness reviewer, once, on the fix diff): RV-023
and RV-025 resolved (a three-file probe with `defer`, loop, nested, generic, and initializer
lambdas maps all 17 lifted lambdas to their own line and file; the new case fails on the pre-fix
tree); RV-024 resolved for the runtime files; RV-026 major (the file-copier check still missed a
warning in a stdlib function header, now attributed to `stdlib/std.*.clo`); RV-027 minor (the
initializer-lambda row was too narrow). The re-review cap is spent, so auto-design selected one
correction and no third pass ran: both checks match `\.clo"|compiler/runtime/` (any `.clo`
source or runtime file, not an NDK header), with a corrected comment; the §7 row reworded. Gate
after the correction: `make check` rc=0, `make corpus-amiga` rc=0 (every vbcc leg warning-free),
`make bench-shape` rc=0. The amigaguide and rtg vbcc checks, already blind to their program body
and the suffix on base, are reported, not changed (strict scope).

---

## Phase 5: Driver paths, docs, final gate

> **Phase baseline tree**: 228bc5495c82995039d688142bf07d9005bda1b5 (after Phase 4 commit `fc6b064c`)
> **Expected modification set**: `compiler/tests/c_name_integrity_{spec,impl}_test.rs`, `compiler/src/clorraine/{platform,build,run,cli,mod}.rs` and the driver's source-reading path, `docs/known-limitations.md`, `site/guide/known-limitations.md`, `THIRD_PARTY_NOTICES.md`, `plans/00-roadmap.md`, this plan folder · scope mode: strict
> **Reasoning**: medium — a contained driver change, docs, then the full matrix.

### Step 5.1: Specification tests

**Reference**: [07](07-testing-strategy.md) ST-21..ST-24 · [03-04](03-04-driver-paths-and-docs.md) · AR-10, AR-24

- [x] 5.1.1 [spec-author] Add the ST-21..ST-24 driver spec tests (working folder set as in `clorraine_driver_spec_test.rs:58-66`) — `compiler/tests/c_name_integrity_spec_test.rs` ✅ (completed: 2026-11-28 19:39; delegated to spec-test-author; four cases written inline in the suite, projects built in the scratch folder at test time)
- [x] 5.1.2 Red phase: run the declared spec file; record ST-21..ST-23 failing, ST-24 passing (guard) ✅ (completed: 2026-11-28 19:39; 26 passed, 3 failed: ST-21, ST-22, ST-23 name the absolute scratch path in `#line`; ST-24 passes as the guard)

### Step 5.2: Implementation

**Reference**: [03-04 §Driver path rewrite](03-04-driver-paths-and-docs.md#driver-path-rewrite-ar-24) · AR-24

- [x] 5.2.1 Add the pure relative-path function (taking `HostOs`) and rewrite source paths inside the working folder in the driver for `build`, `run`, and `emit` — `compiler/src/clorraine/platform.rs`, `compiler/src/clorraine/` ✅ (completed: 2026-11-28 19:50; `platform::relative_source_path` plus `working_folder_sources`/`inside_spelling` in `clorraine/mod.rs`, applied once in `invoke` after the `new`/`setup` returns. Two refinements of 03-04's rule: only the directory holding a source is canonicalized and the written file name is kept, so a symbolic link keeps its name and the artifact stem is unchanged; a relative spelling whose first component starts with `-` is written `./-…`, because the in-process `clc` parser has no `--` and read `-entry.clo` as an option — caught by `editor_sources_spec_test`'s literal-name fixtures)
- [x] 5.2.2 Green phase: ST-1..ST-27 pass ✅ (completed: 2026-11-28 19:50; spec suite 29/29; `cargo test --workspace --no-fail-fast` 165 suites ok, no pin changed)

### Step 5.3: Implementation tests, docs, and the plan gate

- [x] 5.3.1 Add the driver impl tests (both host families' separators, canonicalization failure, outside folder, a relative path holding a quote or backslash still escaped in `#line`) — `compiler/tests/c_name_integrity_impl_test.rs` ✅ (completed: 2026-11-28 19:58; three cases: a 25-row table of `relative_source_path` over both host families (separators, ASCII case, roots, UNC, component prefix, `..`, empty components, leading `-`, `\` as a Unix name byte); `emit` through the real driver for a missing file (read error names the written spelling), an outside source (kept absolute) and `../proj/main.clo` (becomes `main.clo`); and, on Unix, a symbolic link (keeps its name), `-dash.clo` (`./-dash.clo`) and `q"uo\te.clo` (escaped in `#line`, builds under `cc -Werror`). 22/22 pass)
- [x] 5.3.2 Known limitations and notices: re-evaluate both files; add the driver rule and the residual list to §7, and the provenance note — `docs/known-limitations.md`, `site/guide/known-limitations.md` if stale, `THIRD_PARTY_NOTICES.md` ✅ (completed: 2026-11-28 19:58; `docs/known-limitations.md` §7 gains "Source paths in emitted C" with the driver rule and four residual rows (outside source, direct `clc`, missing source, DWARF `DW_AT_comp_dir`); the other residuals (other C libraries and toolchains, vbcc predefines, runtime files not on disk) were already recorded by Phases 1 and 4; `THIRD_PARTY_NOTICES.md` gains the identifier-list provenance note; the site summary has no naming or path rows and nothing in it is stale, so it is unchanged)
- [x] 5.3.3 Final gate: `make check`, `make asan`, `make ubsan`, `make corpus-amiga`, `make bench-shape`, `make differential`, `make bench-compile`, `make toolchain-check TOOLCHAIN=<rc24 root>`, the rc24 completeness command ✅ (completed: 2026-11-28 20:34; all with `IMAGE=clorraine-sdk:windows-cli`: `make check` rc=0, `make asan` rc=0, `make ubsan` rc=0, `make corpus-amiga` rc=0, `make bench-shape` rc=0, `make differential` rc=0, `make toolchain-check TOOLCHAIN=~/.local/share/clorraine/toolchains/rc24` rc=0, rc24 completeness case passes; `make bench-compile` failed the 10% comparison against base on a start-up cost (see Review), fixed, and passes at 21 runs per side; after the fix `make check` re-ran rc=0 (165 suites, fuzz 0 failures) and the rc24 case passes again; the fix emits byte-identical C for every committed program, so the sanitizer, corpus, shape, differential, and toolchain results carry over)
- [x] 5.3.4 Close out: roadmap rows (plan, DEF-589, DEF-592) and the plan status; issues are closed only with the user's approval — `plans/00-roadmap.md`, `plans/c-name-integrity/00-index.md` ✅ (completed: 2026-11-28 20:40; PLAN-50, DEF-589, DEF-592 Done in the roadmap, its progress header corrected to 607/636 done and 2 planned (it still counted PLAN-50 as planned); the index status is Done; issues #42, #61, #64 closed after the owner approved, each with a comment naming its commits, and #91 commented for ASM-WS3-005 and ASM-WS3-006)

**Deliverables**:
- [x] ST-1..ST-27 green; docs and notices updated; final gate green

**Verify (gate)**: `make check && make asan && make ubsan && make corpus-amiga && make bench-shape && make differential && make bench-compile && make toolchain-check TOOLCHAIN=<rc24 root>` and the rc24 completeness command

**Review (2026-11-28)**: correctness reviewer (general agent with the brief) on the phase diff from
baseline `228bc549`, read-only in its own scratch copy while the final gate ran. No critical or
major finding. It reproduced the red phase on base (ST-21..ST-23 fail, ST-24 passes; both driver
impl cases fail), probed `./`, `../`, symbolic-link folders, `-`-led folders, directories, JSON
diagnostics, `--emit-c`, `--capture`, and the hosted-amiga and freestanding profiles, and judged
both refinements sound and pinned. Minor: RV-028 (the plan header lagged the ticks), RV-029 (the
notice left out GCC's own headers and predefines, which the extraction reads), RV-030 (§7 stated
the Windows rules as behaviour though no Windows host ran the driver). Auto-design rulings: all
three fixed (header; notice names GCC's headers and predefines; §7 says the Windows rules are
tested through the path function on Linux and fall back to the given spelling). Fix-only text
changes; `make check` re-runs on the final tree. Final-gate finding (`make bench-compile`, AR-26;
the plan named no numeric guard, so the gate compares base `c9c6027e` and head in one session at
10%): the min-CPU comparison failed on the small workloads and the corpus (+11.4%); a per-commit
bisect put a fixed +0.5 ms per compile in Phase 1, and a variant without the list lookup ran at
base speed. Cause: `is_listed_c_name` split the 8,721-line list into a `Vec` at start-up. Fix: the
embedded sorted text is binary-searched in place by line (AR-26's "checked sorted at test time"
form; the list test already checks the order), with a unit test that every listed name is found
and its neighbours only when listed. After: small compiles equal base (hello 2.55 vs 2.48 ms, 80
runs each). The harness at its default 5 runs per side still failed the 10% min-CPU guard on four
workloads (container +10.4%, sieve +11.7%, strings +12.9%, functions-2000 +14.8%), inside the ±11%
spread a base-against-base control showed at that run count, so the guard was judged on min-CPU at
21 runs per side, where every workload passes; the remaining increases are the large generated
inputs (+5.7% to +7.4%, a per-function cost of the per-item `#line`, escapes, and instance map)
and `real/services` (+8.6% min-CPU; +11.4% median wall time on the same data), accepted under
the guard. Emission is unchanged: every committed program on four profiles emits
byte-identical C to the `fc6b064c` compiler (282 identical, 266 rejected identically). One
re-review of this fix and the RV-028..RV-030 text fixes: all resolved, the search correct (a
1.2 million-probe comparison with a set lookup on four line-ending shapes, every behaviour-changing
mutant fails the unit test, emission identical); RV-031 minor (the notice left out newlib's headers
in the SDK's m68k toolchain) and RV-032 minor (this record omitted the 5-run result and
`real/services`), both fixed in the record and the notice.

---

## Dependencies

```
Phase 1 (list, escape, entry point)
    ↓
Phase 2 (fields, captures use escape; enum constants as values)
    ↓
Phase 3 (generated symbols)
    ↓
Phase 4 (line mapping)
    ↓
Phase 5 (driver, docs, final gate)
```

Phases 3 and 4 do not depend on Phase 2's code, but run in order so each phase's emission diff is
reviewed against a stable base.

---

## Success Criteria

**Feature is complete when:**

1. ✅ All phases completed
2. ✅ The AR-12 final gate passes
3. ✅ No warnings or errors on the strict legs
4. ✅ No dead code: `is_c_keyword` and the `cl_` prefix path removed or folded into the classes; the enum `#define` loop removed
5. ✅ No user text reaches a shell; absolute paths stay out of driver-built C
6. ✅ `docs/known-limitations.md` (and `site/guide/known-limitations.md` where stale) and `THIRD_PARTY_NOTICES.md` updated, phase by phase
7. ✅ Each phase reviewed per AGENTS.md dispatch
8. ✅ Post-completion project re-analysis (exec-plan)

## Notes

- Extraction commands (1.2.1), run 2026-11-28 from the repository root. The per-leg compiler
  flags are the leg table in `compiler/tests/c_name_integrity_impl_test.rs` (`sdk_legs`,
  `rc24_legs`): host `cc -std=c99`; MinGW `x86_64-w64-mingw32-gcc -std=c99`; m68k GCC with
  `-std=c99 -mcrt=nix20|nix13 -m68000 -fwrapv`; freestanding m68k
  `-std=c99 -ffreestanding -fno-builtin -nostdlib -m68000 -fwrapv` and host `cc` with the same
  no-libc flags; vbcc as GCC's preprocessor
  `-std=c99 -nostdinc -undef -D__VBCC__ -D__M68K__ -D__M68000=1 -D__INTSIZE=32 -I<ndk-include> -I<vbcc/include>`
  (the `aos68k` config that `vc +aos68k` reads, and `vbccm68k -cpu=68000`'s non-trivial
  predefines; corrected after review SR-003, which found the first run modelled `vc.config`)
  plus every `#define` name under the vbcc include directory; rc24 the root's
  `m68k-amigaos-gcc` with the two hosted lines. Every GCC leg is read at `-O0`, `-O2`, and
  `-Os` (added after review SR-002; no new name appeared). Each leg emits the
  inline sample (`module Sample; func main(): i32 { return 0; }`, no imports, so only the
  prefix, the emitter's fixed typedefs and helpers, and the suffix are read) through the `clc`
  library, then takes `-E -dM`, `-fsyntax-only -aux-info`, and the depth-0 scan of `-E`;
  `cl_Sample_*`, `cl_init_*`, `cl_std_*`, keywords, and reserved shapes are left out.
  ```
  : > compiler/src/codegen/c_names.txt
  make -C docker exec IMAGE=clorraine-sdk:windows-cli CMD="cargo test --test c_name_integrity_impl_test" > build/tmp/cni-exec/extract-1.log 2>&1
  grep -oP '^missing: \K\S+' build/tmp/cni-exec/extract-1.log | LC_ALL=C sort -u > compiler/src/codegen/c_names.txt
  make -C docker exec IMAGE=clorraine-sdk:windows-cli CMD="cargo test --no-run --test c_name_integrity_impl_test"
  CLORRAINE_RC24_ROOT=$HOME/.local/share/clorraine/toolchains/rc24 TMPDIR=$PWD/build/tmp "$(ls -t target/debug/deps/c_name_integrity_impl_test-* | grep -v '\.d$' | head -1)" --exact should_list_every_rc24_header_name_when_the_rc24_root_is_given > build/tmp/cni-exec/extract-rc24.log 2>&1
  ( cat compiler/src/codegen/c_names.txt; grep -oP '^missing: \K\S+' build/tmp/cni-exec/extract-rc24.log ) | LC_ALL=C sort -u > build/tmp/cni-exec/c_names.new && mv build/tmp/cni-exec/c_names.new compiler/src/codegen/c_names.txt
  ```
  Result: 8,700 names from the SDK legs, 21 more from rc24 (`LINE_MAX`, `NAME_MAX`, `PIPE_BUF`,
  `memmem`, `strlcat`, `strndup`, `_sfdc_vararg`, …): 8,721 names, 116,471 bytes, byte-sorted.
  The scan's recall against `-aux-info` on hosted-amiga is complete. No common parameter
  spelling was collected (`count`, `width`, `height`, `value`, `x` are absent; `index` is the
  libc function).
- rc24 test name (for the rc24 completeness command): `should_list_every_rc24_header_name_when_the_rc24_root_is_given`.
- Sequencing (1.2.1, implementation sequencing): the scanner, the leg table, and the two
  completeness cases and the recall case are written in 1.2.1, because the list is produced by
  the same extraction the test re-runs; 1.3.1 adds the remaining impl cases.
- Counter rule (1.2.2, mechanical reading of 03-01 §Spelling): the uniqueness counter skips a
  candidate that is a C keyword or a listed name. Reserved-shaped candidates are not skipped:
  an escaped reserved name stays reserved-shaped by design (`__LINE___0`), so skipping class 2
  would never terminate.
- Member-site audit (2.2.2): `grep -nE '\.\{|->\{|offsetof' compiler/src/codegen/*.rs compiler/src/codegen.rs`
  after the change gives 26 lines: every member write (`drop.rs:95,236`, `expr.rs:68,70,209,211`
  (`ValueKind::Member`, `Projection::Field`), `expr.rs:268,270,1403,1405` (captures),
  `expr.rs:647` (local dotted path), `function.rs:3157`, `guards.rs:1564,1639`,
  `program.rs:1522,2752`, `calls.rs:497` (`offsetof`)) spells the member through
  `member_c_name`/`member_path`; `expr.rs:635` joins a global's field path that
  `global_binding_path` already spelled with `member_path`; the rest are comments, the
  `offsetof` intrinsic name, its field-name extractor, and `program.rs:4206` (a module-qualified
  lookup key, not C). The struct definition (`program.rs` `emit_struct_definitions`) and the
  closure environment definition use `declarator(…, &member_c_name(…))`; struct and environment
  literals are positional and carry no member names.
- Pins updated, Phase 1 (each a source name that is now escaped by design; no spec-test pin
  changed):
  - `compiler/src/codegen.rs` unit tests: `cl_int`/`cl_return`/`cl_while` → `int_0`/`return_0`/
    `while_0` through `source_c_name`; `sanitize_identifier("")` `cl_` → `_0`; new counter case
    over `DAY_1..DAY_7`.
  - `callable_release_integrity_impl_test.rs` (`should_spell_a_generated_owner_apart_from_a_colliding_source_local`):
    the source local `__cl_owned0` → `__cl_owned0_0` (declaration and its two releases); the
    generated owner stays `__cl_owned0_1`.
  - `conditional_projection_residue_impl_test.rs` (`should_keep_a_source_condition_binding_out_of_the_generated_condition`):
    the source `__cl_cond` → `__cl_cond_0`; the generated condition stays `__cl_cond_1`.
  - `constant_array_residuals_impl_test.rs` (`should_not_shadow_a_user_local_template_name`):
    the source `__cl_ctmpl_1` → `__cl_ctmpl_1_0`; the template may now keep `__cl_ctmpl_1`, so
    the absence check names the escaped spelling.
  - `eval_emission_integrity_impl_test.rs` (`should_reserve_the_generated_spellings`): the
    parameters `__cl_ret` → `__cl_ret_0` (was `__cl_ret_1`) and `__cl_tmp0` → `__cl_tmp0_0` (was
    `__cl_tmp0_1`), the local `__env` → `__env_0` (was `__env_1`).
  - `codegen_ownership_impl_test.rs:381`: doc comment `cl_int` → `int_0`.
  - No test pins a stdlib parameter spelling (`index`, `socket`); none failed.
- Phase 4 mechanism notes (implementation mechanism, same behaviour as 03-03): a lifted lambda
  carries its own span on `ir::Function::lambda_span`, set in `lift_lambda` from the lambda
  expression (corrected after review RV-023: a first version looked the span up in a sema map by
  the lifted site number, but the ownership stage numbers a capture-less lambda's site apart from
  sema's, so mixed programs got another lambda's line or none); `sema` records every lambda's span
  in `SemaOutput::lambda_spans`, which the hook trampolines, wrappers, and env-stack items read by
  their callback's closure id (a capturing lambda's sema site), so the hook call site needs no span
  field; module initializers use a
  new `load::Module::decl_span` (the first file's `module` declaration), because the merged
  module did not keep it — `compiler/src/load/mod.rs` joins the phase's modification set;
  `shim_suffix()` is the join of the pieces (one source, a static `OnceLock`) instead of a second
  `concat!`, which would embed every runtime file twice.
- Pins updated, Phase 2 (enum constants emitted as values; no spec-test pin changed):
  - `compiler_robustness_impl_test.rs`: `should_emit_folded_enum_members` (`#define E_A 5`/`E_B 6`
    → `(i32)((5))`/`(i32)((6))`, no `#define E_`); `should_emit_in_range_enum_macros` renamed
    `should_emit_in_range_enum_values`, its program reads both members (`(i32)((254))`,
    `(i32)((255))`); `should_emit_a_cross_module_enum_member` (`#define E_A 3`/`E_B 4` →
    `(i32)((3))`/`(i32)((4))`).
  - `checker_conformance_impl_test.rs:1510`: `e = E_B;` → `e = (1);`.
