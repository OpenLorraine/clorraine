# Preflight Report: Typed C emission and `clc-ir` (G4, RD-04)

> **Status**: ✅ PREFLIGHT PASSED — all 37 findings resolved (0 critical, 19 major, 18 minor, 0 observations)
> **Iteration**: 3 (1: full 13-dimension scan, one auditor per dimension; 2: fix verification and bounded re-scan of all 13 dimensions by three auditors; 3: corrective re-check of the reworked switch rules)
> **Artifact**: implementation plan at `plans/typed-c-emission/` (ten documents, plus this report)
> **Scan-start revision**: `42fc1ccd` (compiler sources last changed in `69c92535`)
> **Scan-start blobs**: `00-ambiguity-register` 45bc83cd4474, `00-index` 54bec8674350, `01-requirements` 328b3ced4735, `02-current-state` 63476cf65a7d, `03-01-ir-records` 0ad3319a6dd3, `03-02-c-tree` 7e3aae0cf9ef, `03-03-conversion` 41cde89ac981, `03-04-crate-split-and-switch` e8df3d256905, `07-testing-strategy` 23ba4de584e5, `99-execution-plan` f2e39f528f38
> **Audit target**: `plans/typed-c-emission/` only. **Context documents**: RD-04, the requirements register, `spec/`, the known limitations, the G1–G3 plans, `AGENTS.md`, compiler sources, tests and tools. **Modification set**: the plan directory, and the RD-04, G4 and correctness-batch rows of the roadmap and the release index.
> **Scope mode**: strict; optional additions are not reported.
> **Mode**: `--thorough --auto-design --auto-commit` (policy version 1; root invocation `preflight-typed-c-emission-20261222`). Following the G3 preflight, `--auto-commit` applies the resolved plan fixes and commits them locally; nothing is pushed.
> **Codebase Grounded**: thirteen auditors read the backend, facade, IR, front-end, test and tool sources; the lead compiled about 70 probe programs with `clc` at HEAD and checked C shapes with host GCC 12.2, m68k GCC and vbcc.
> **Independence**: uniform-effort — seventeen fresh-context auditor runs and one blind challenger, same model family. The plan was written in an earlier session on the same day. The last correction to S4, made after iteration 3, was verified by the lead with compiled programs, not by another auditor.
> Effort: xhigh→unknown (recorded by `codeops_effort.py`; the host showed no capability line)
> **Plan digest**: dfb75e256eb6a72fe83afd1bfc6fda3ee80b45f4c60206d93bfed288df6e7b24
> **After the pass**: A Dispatch section was added to 99 at the owner's request; no design, task or test changed
> **Last Updated**: 2026-12-22

Repo integration is off — run setup-repo to enable issue capture and CI watching.

## Codebase Context Summary

**Tech Stack:** std-only Rust workspace (`clc`, `clc-front`, `clc-cbackend`; resolver 2), C99 runtime shims, Python tools, Docker SDK with host GCC, m68k GCC and vbcc.

**Architecture:** the driver runs `ir::concrete::prepare` and `ir::actions::plan`, then `codegen::emit` through the facade `clc_front::backend`, whose exact record `ALLOWLIST` two spec suites enforce. The emitter appends text to one buffer, walks each body twice, and decides some ownership work by comparing rendered text.

**Key Files Examined:** `compiler/cbackend/src/**`; `compiler/front/src/{backend.rs,backend/ALLOWLIST,ir.rs,ir/**,types/**,ast/**,token.rs,borrow.rs,span.rs,diag*,profile.rs,consts/**,own/**,sema/**}`; `compiler/src/{lib,driver}.rs`; the manifests; `compiler/tests/{backend_boundary*,drop_boundary*,concrete_*,move_authority_*,ir_verifier_*,initializer_actions_*,codegen_internals_*,deep_type_walks_*,anf_lowering_*}`; `tools/{emission,gate,perf,assessment}`; `Makefile`; spec 04, 10, 14, 17 and the grammar.

**Reference Verification:** every path, line reference and count in the plan was checked. Wrong: the emitter file count, the claim that `abi.rs` returns fixed names, the claim that plan mutators are `#[cfg(test)]`, the example typedef name, and the file-size statement. Issues #106, #113, #125, #148, #178, #179, #181, #198, #218, #238, #332, #344, #346, #348 and #349 were compiled and behave as the plan or this report says.

## Summary by Dimension

| # | Dimension | Findings | Highest Severity |
|---|---|---|---|
| 1 | Ambiguities | 6 (PF-005, 011, 012, 024, 026, 028) | 🟠 |
| 2 | Implicit Assumptions | 8 (PF-001, 003, 004, 022, 023, 024, 025, 026) | 🟠 |
| 3 | Logical Contradictions | 8 (PF-001, 003, 004, 005, 007, 018, 031, 035) | 🟠 |
| 4 | Completeness Gaps | 8 (PF-001, 003, 019, 022, 032, 033, 036, 037) | 🟠 |
| 5 | Dependency Issues | 6 (PF-001, 002, 003, 004, 022, 029) | 🟠 |
| 6 | Feasibility Concerns | 6 (PF-004, 005, 006, 010, 027, 028) | 🟠 |
| 7 | Testability | 8 (PF-005, 007, 008, 016, 017, 018, 019, 034) | 🟠 |
| 8 | Security Blind Spots | 4 (PF-008, 009, 021, 033) | 🟠 |
| 9 | Edge Cases | 8 (PF-009, 011, 012, 013, 014, 026, 030, 037) | 🟠 |
| 10 | Scope Creep Indicators | 4 (PF-003, 015, 020, 035) | 🟠 |
| 11 | Ordering & Sequencing | 8 (PF-001, 002, 004, 005, 006, 008, 021, 029) | 🟠 |
| 12 | Consistency | 5 (PF-003, 005, 018, 033, 036) | 🟠 |
| 13 | Codebase Alignment | 12 (PF-001, 002, 003, 004, 012, 017, 019, 023, 026, 032, 036, 037) | 🟠 |

A finding is listed under every dimension that reported it.

## Summary by Severity

| Severity | Count | Status |
|---|---|---|
| 🔴 CRITICAL | 0 | — |
| 🟠 MAJOR | 19 | ✅ all resolved |
| 🟡 MINOR | 18 | ✅ all resolved |
| 🔵 OBSERVATION | 0 | — |

## Iterations 2 and 3

No finding had a new root cause; residues reopened their original finding.

| Finding | What was still wrong | Evidence | Correction |
|---|---|---|---|
| PF-010 🟠 (iteration 2) | `{0}` also fails for a field whose struct starts with a float and has more members, and for one that starts with a `static str` | `Line {}` over two `f32` pairs fails on host and m68k GCC | rule restated on the C type; compiled for 400 random struct types on host and m68k GCC and 193 on vbcc |
| PF-011 🟠 (iterations 2 and 3) | an all-null conditional also fails as a return, a literal field and an argument; the field-by-field form of a literal knows only the value's type, so the rule would have broken a `File?` field that builds today | nine programs on up to three Amiga profiles | the arm follows the declared type of its destination (03-04 §8). With that text every failing program builds and every building program keeps its C; ST-22, ST-44 |
| PF-005, PF-006 | functions with unconverted callers, files converted in two steps, the bridge's name | `drop.rs:47`; `setup.rs:145-149` | text entry points; a file is listed at its last step; `bridge_text` |
| PF-008, PF-034 | the one-sided comparison had no name; the comparison programs had no case | `arms.rs:63` | `names_object`; ST-42 |
| PF-009, PF-014 | S2 left a slice row incomplete; a cycle of complete edges may hold a slice | probes compile in `clc` and fail in C | 03-04 §5, §6; ST-38 |
| PF-016 | "entry" and the profiles were undefined | `emission_diff.py:107-112` | side modules sit in `modules/`; all four profiles |
| PF-018 | the name in the depth error was undefined for the prelude | `typedefs.rs:107-113` | ST-05b names `cl_str` |
| PF-031 | the box allocation goes through the lookup too | a user `cl_box_alloc__i32` captures `boxNew<i32>` | today's answer is recorded until S7; ST-43 |
| PF-032, PF-035, PF-037 | two tests and several files named late; no rule for the rest of a partly fixed issue; `T {}` for a struct or an array; a third copy of the callee order | `make<S>()` and `make<i32[3]>()` fail today | 99; 01; 03-04 §7 and S6 |
| PF-003 | the `build` inventory was incomplete | `concrete.rs:353`; `concrete_actions_spec_test.rs:324` | 03-04 §2 |

Iteration 4 was not started. The last S4 correction is a text rule checked directly on emitted C; the declared type is available at each site (`struct_store.rs:331`, `return_ty`, the parameter lists).

## Findings

Every resolution below is a delegated technical decision:

> **Authority: AI — delegated by --auto-design** · Eligibility: implementation mechanism, sequencing or test strategy inside RD-04 and the owner's rulings · Objective: RD-04 · Policy version: 1 · Root invocation: `preflight-typed-c-emission-20261222`

Major findings went to one blind challenger as a batch. "Challenger" gives its verdict and confidence.

### PF-001: Phase 2 cannot pass the boundary suites as planned 🟠
- **Where:** 03-01 §5; 99 task 2.2.10. **Code:** `backend_boundary/audit.rs:627-636,1583-1650`; `drop_boundary_spec_test.rs:1200-1202,1447-1451`; `concrete_actions_spec_test.rs:758`.
- **Problem:** `Program` and `emit` name `SourceMap` and `Diagnostics`, which the facade may expose only through views. Dropping `Lowered` and keeping it unused each fail one check. Deleting every `printer` row removes `type_key`, which three spec tests use until phase 7.
- **Options:** A keep `Lowered`, `Sources` and `Reports` as carriers until phase 7 and retag pure vocabulary to `ir`; B rewrite the suites before phase 2 (their end state needs `clc-ir`).
- **Resolution:** A (AR-35). Against it: the signature changes twice. Confidence: High. Challenger: converged (90%).

### PF-002: Converting `drop.rs` breaks the drop-authority pins 🟠
- **Where:** 99 task 5.2.1. **Code:** `drop_boundary_spec_test.rs:807-827,912-915`; `codegen/drop.rs:278,287`.
- **Problem:** the suite accepts only `String` results as spelled C. Tree results turn `emit_release` and `release_expr_text` into unpinned receivers.
- **Options:** A a spec-author task before the conversion that accepts exact tree types, with a control; B keep strings until phase 6 (fails there instead).
- **Resolution:** A (AR-36), inside AR-03's approval. Against it: the oracle is edited while drop code moves. Confidence: High. Challenger: converged (85%).

### PF-003: The `build` feature is unapproved machinery and breaks spec tests outside AR-03 🟠
- **Where:** AR-12; 03-04 §2. **Code:** `move_authority_spec_test.rs:130-392`, `ir_verifier_spec_test.rs:488,1760`, `initializer_actions_spec_test.rs:955`; `ir/actions/view.rs:20`.
- **Problem:** a trait method needs its trait in scope, so three spec tests that may not change stop compiling. The feature, the traits and a second build configuration also had no owner approval.
- **Complexity gate:** Original goal: the backend depends only on `clc-ir` and cannot decide drops. Extra system: a Cargo feature, extension traits, an extra `make check` leg. Why it may be needed: rustc would reject a use. Evidence: `PlanView` is already opaque and the backend holds shared references only; `RecipeId::new` is the one new opening. Smallest solution: a plain `build` module, inherent methods, a source test. Extra cost: one feature, a second configuration and trait imports in every test that lists plans. Independent verdict: **Unnecessary**. Decision: the smaller solution, which auto-design may choose.
- **Resolution:** the smaller solution (AR-12 amended). Against it: a source scan can miss what rustc rejects. Confidence: High. Challenger: converged (80%).

### PF-004: Leaving the initializer records in `clc-front` makes a crate cycle 🟠
- **Where:** 03-04 §1; 99 tasks 7.2.2–7.2.3. **Code:** `ir/actions.rs:734-745`; `ir/actions/view.rs:34-71`.
- **Problem:** `ActionPlan` owns `InitializerPlan` and `PlanView` returns it. `Program` also moved before the `PlanView` it holds.
- **Options:** A move the records, which are plain data; B a front-end wrapper (breaks `move_authority_spec_test.rs:378`).
- **Resolution:** A, with modules moved in dependency order (AR-37). Confidence: High. Challenger: converged (92%).

### PF-005: The bridge count cannot "never grow" 🟠
- **Where:** AR-14; 03-03 §1; ST-35. **Code:** callers of `c_type`, `declarator`, `value` and `place` in about 25 unconverted files.
- **Problem:** bottom-up conversion adds a tree-to-text bridge at every unconverted caller, so an immutable test fails at the first step. No bridge existed for types.
- **Options:** A a growing list of converted files, `render` outside it and `Verbatim` inside it; B ceilings per step; C only "zero after phase 6".
- **Resolution:** A as an implementation test, C as the spec test (AR-14 amended). Confidence: High. Challenger: converged (75%; noted that C alone meets AC2).

### PF-006: The statement sink and shared spelling code are converted last 🟠
- **Where:** 03-03 §2; 99 tasks 4.2.2 and 5.2.1–5.2.7. **Code:** `helpers.rs:23-29,150-161`; `checks.rs:98-106`; `arms.rs:79-82`.
- **Problem:** statement emitters append text through `push`, blocks span modules, and `#line` is skipped at emission time. A converted module had nowhere to put a statement node.
- **Resolution:** the sink, line nodes and bridges become the first step of phase 4; `helpers.rs`, `codegen.rs` and `abi.rs` get steps (AR-38). Only viable path: printing each statement at once needs the same capture. Confidence: High.

### PF-007: Structural equality would change ownership code 🟠
- **Where:** AR-15; 03-02 §6; 99 task 6.2.5; ST-34. **Code:** `function/queries.rs:10-35`; `drop.rs:200`.
- **Problem:** trees that print the same can differ in structure, so the planned switch could turn "same" into "different" and drop self-store handling.
- **Options:** A printed text for good; B structure with restricted tests; C group everything first (changes C).
- **Resolution:** A (AR-15 amended; its reopen condition was met). Confidence: High. Challenger: converged (90%).

### PF-008: The mutation run that guards the comparisons cannot fail 🟠
- **Where:** 99 task 5.1.2. **Code:** all ten sites are converted in 5.2.2–5.2.5.
- **Problem:** nothing calls `same_c` before then, `same_object` was not mutated, and the suite was not tied to ASan.
- **Resolution:** force today's text comparisons each way in 5.1.3, repeat with both operations in 5.3.2, and make the suite read `RDC_ASAN`. Confidence: High.

### PF-009: S2 has no bound 🟠
- **Where:** 03-04 S2; ST-14. **Code:** `own/generics.rs:149-172`; `ir/mono.rs:755-800`. **Probe:** `sizeof(L<u8>)` with `struct L<T> { v: T; next: raw L<L<T>>; }` is accepted today.
- **Problem:** recording an instance is what stops expansion, and S2 records none. A collector that follows fields would never end on accepted source.
- **Options:** A follow complete edges only, forward typedefs for the rest, stop at the existing bounds; B report `E10305` (changes diagnostics); C re-batch #178.
- **Resolution:** A (AR-39), ST-38. Confidence: High. Challenger: converged and added the stop rule (75%); the lead confirmed that growth through `func(L<L<T>>[2])` is accepted too.

### PF-010: S3 writes exponential C 🟠
- **Where:** AR-23; 03-04 S3. **Code:** `deep_type_walks_spec_test.rs:2112-2150`. **Probe:** `D24 {}` prints `(ClD24){ {0}, {0} }`; spelled out it has 16.7 million leaves.
- **Options:** A spell from the type up to 256 nodes, then keep `{0}`; B `cl_zero` and field stores (an expression has no statement position); C re-batch #179.
- **Resolution:** A, only for the fields strict C rejects (AR-23 amended; rule corrected in iteration 2). Confidence: High. Challenger: converged and narrowed the fields (78%).

### PF-011: S4 as worded breaks null tests on hosted-amiga 🟠
- **Where:** 03-04 S4. **Code:** `sema/expr.rs:57`; `expr.rs:83`; `spec/tests/corpus/file-copier/program.clo:19`. **Probe:** m68k GCC rejects `BPTR == (void *)0`.
- **Problem:** every written `null` has the unknown type, so the rule also reached comparisons and `ffi` arguments.
- **Options:** A stores into a null-shaped destination only; B type every null from its sibling or parameter; C type the arms of a conditional from the declared type of its destination.
- **Resolution:** C (AR-41), ST-22, ST-39 and ST-44. A was adopted first and widened in iterations 2 and 3. Confidence: High. Challenger: diverged from the first wording and proposed the store destination, on which C builds (78%).

### PF-012: S6 cannot fix #218 🟠
- **Where:** 03-04 S6; ST-16. **Code:** `own/call.rs:37-61,635`. **Probe:** `clc` emits `dbl.ap(3)`.
- **Problem:** the receiver and type arguments are lost in lowering, so no name table can restore them. AR-24 excludes such a fix.
- **Resolution:** re-batched (AR-40); ST-16 withdrawn. Confidence: High. Challenger: converged (92%).

### PF-013: A partial #148 makes one module disagree with itself 🟠
- **Where:** 01; 03-04 S6; ST-17. **Code:** `consts/mod.rs:751-765`. **Probe:** module `b`'s `Color.Red` is 1 in a path, a constant and an array extent; 7 is right.
- **Problem:** S6 would correct only the path.
- **Resolution:** all of #148 re-batched (AR-40); ST-17 withdrawn. Confidence: High. Challenger: converged (88%).

### PF-014: S1 misses arrays inside function-pointer types 🟠
- **Where:** 03-04 §5; AR-22. **Probe:** `struct A { f: func(B[2]): u8; } struct B { x: u8; }` fails today with an incomplete element type.
- **Problem:** the plan called every parameter "named", but C needs a complete element there.
- **Options:** A an array element is always "complete", slice-free cycles are documented; B also print a one-extent array parameter as a pointer.
- **Resolution:** A (AR-22 amended), ST-37; #353 filed. Confidence: High. Challenger: converged (88%).

### PF-015: S9 is an unrequested validator that changes C 🟠
- **Where:** 03-04 S9; AR-20; 99 task 8.2.9.
- **Problem:** no requirement, issue, ST case or known offender, and RD-04 AC3 needs every switch difference listed.
- **Resolution:** S9 and the check are removed. Confidence: High. Challenger: converged (90%).

### PF-016: The fixture set can prove nothing without anyone noticing 🟠
- **Where:** AR-25; 03-03 §3; 99 task 1.2.2. **Code:** `emission_diff.py:148-202`; `Makefile:94-97`. **Probe:** #148's main file exits 1 alone and 0 with its modules.
- **Problem:** the tool compiles one file per job and counts two equal rejections as identical, and the make target could not pass `--inputs`. Name resolution is the riskiest copy and needs several modules.
- **Resolution:** the fixtures join the tool's inputs, each entry names its modules in `// cli:`, and a test requires every entry to compile (AR-42). Confidence: High.

### PF-017: Two test expectations contradict the language 🟠
- **Where:** ST-08, ST-20. **Code:** `spec/grammar.ebnf.md:214`. **Probe:** `raw i32[3]` prints `i32 * x[3]`; a literal that omits a field is rejected with `E10203`.
- **Problem:** both are immutable oracles.
- **Resolution:** ST-08 is stated on nodes with both shapes; the omitted-field case is gone. Confidence: High.

### PF-018: ST-05 is due three phases before its behavior exists 🟠
- **Where:** 03-02 §3; ST-05; 99 tasks 3.3.2 and 6.2.5.
- **Problem:** the bound was off until phase 6 and the emitter does not print through the tree in phase 3, so `clc` could pass only through a stub.
- **Resolution:** the public print functions always check (ST-05a, phase 3); the driver case is ST-05b, phase 6. Confidence: High.

### PF-019: ST-31 cannot turn green 🟠
- **Where:** 03-03 §2, §4. **Code:** `abi.rs:55-89`; `codegen.rs:422`; `helpers.rs:204-308`; `names.rs:412`.
- **Problem:** three files that build C text had no conversion step, and one legitimate use was not listed.
- **Resolution:** steps and exceptions added; ST-31 also pins where runtime text is built. Confidence: High.

### Minor findings 🟡

| ID | Finding and evidence | Resolution |
|---|---|---|
| PF-020 | #348 is outside the batch and its fix changes lowering (`own/statements.rs:433-533`). Probe: a user `cl_assert_fail()` silently replaces the failure action | re-batched (AR-40); confirmed on the issue. Challenger: converged (65%, "a scope call"). The owner may still pull it into the switch: it is an S task |
| PF-021 | `suffix_base` as a node test misses `Verbatim` bases (`function.rs:143,230`) | today's text test stays for `Verbatim` (03-03 §3) |
| PF-022 | `Program` lacked initializer graphs and resolutions; `FunctionId` and `FfiId` were undefined; the collector lacked the plan; no source for the constant-array element size | 03-01 §2, §5 |
| PF-023 | "Today's lookup" depends on the emitter's current module: empty during slice collection, the last body's at the entry stub; `ffi` clashes have their own order (`setup.rs:213-224`) | 03-01 §2; AR-07, AR-08 |
| PF-024 | An empty `Callee` had two meanings, and names the compiler builds would stop the build | 03-01 §3; AR-05 |
| PF-025 | A struct literal through an import alias reaches the "unknown struct" error in accepted source | kept fallback with a test; #352 filed |
| PF-026 | Comparisons of C type text, trimmed nameless declarators, the `*` in `struct Library *` and the one-sided `arms.rs:63` were not listed | 02; 03-02 §1, §6 |
| PF-027 | Initializer lists have two layouts, and a local may be `static const` (`constant_arrays.rs:103-107`) | 03-02 §2 |
| PF-028 | The depth unit was undefined and "types count" went past the ruling; a 128 MiB stack leaves 2 KiB per level | 03-02 §3; the compiler stack in ST-05a; measured in 3.2.5 |
| PF-029 | The printer's line lookup would tie an immutable test to a type phase 7 deletes | line nodes hold a path and a line (03-02 §5) |
| PF-030 | S8 as planned drops the directive in `} foo();`, printed today | a close line clears the memory; ST-40. Challenger: converged (93%) |
| PF-031 | Renaming the hook callees in phase 2 can change C | the rename moves to S7 (AR-09) |
| PF-032 | Implementation tests that use the facade, its counts or changed records were unnamed | named in 2.2.3–2.2.10 and 7.2.4 |
| PF-033 | `profile.rs` would lose its m68k gate legs | 03-04 §3 |
| PF-034 | Several ST cases were not concrete; ST-13 had two owners; the facade check had no number and no end | 07; ST-41 |
| PF-035 | Process gaps: size records for programs that never built, `bench-compare` without a new `head.json`, phase 3 reviewers, no rule for partial fixes, an unbounded test task, an unmeasured coverage target | AR-24, AR-27; 00-index; 07; 8.3.2; 4.3.1 |
| PF-036 | Wrong or missing text: `ClSlice_S__2`, file counts, AR-03's scope in 03-04, `THIRD_PARTY_NOTICES.md`, file-size rows, related files, dispositions of #347 and #350, two omitted path lists | corrected in place |
| PF-037 | `T {}` had a rule for an enum only; S6 named no order for the module's own `ffi` and left two front-end copies behind | 03-04 §4, §7 |

### Auditor claims not carried
- "Eleven comparison sites, not ten": `arms.rs:179` is in the plan's list.
- "vbcc support for the split typedef is assumed": it builds on all three compilers.
- "The pre-B2 batch is wider than the owner's ruling": roadmap row T-15 records that list under the ruling.
- "`f == (c ? null : null)` needs a control": the checker rejects it (`E10012`).

## Tracker

Filed: #352 (struct literal through an import alias), #353 (fixed array in a function-pointer field). Commented: #348. No finding was deferred, so there are no issue candidates.

## For the owner

- #148, #218 and #348 moved to the correctness batch (roadmap T-15, release index).
- The limitation rows for #347, #348 and #350 to #353 are missing today; task 1.3.1 adds them.
