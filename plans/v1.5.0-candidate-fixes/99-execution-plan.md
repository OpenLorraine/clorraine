# Execution Plan: v1.5.0 Candidate Fixes

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-09 20:03
> **Progress**: 37/37 tasks (100%)
> **CodeOps Artifact Schema**: 1

## Overview

Fix the fifteen in-control v1.5.0 candidate issues (01 R1–R9) inside the pre-IR-gate rule, in six
phases (AR-14).

**🚨 Update this document after EACH completed task!**

---

## Implementation Phases

| Phase | Title | Tasks |
| ----- | ----- | ----- |
| 1 | Checker parity: labels, generics, imported names (#233, #234, #224, #229, #231, #237, #230, #232) | 8 |
| 2 | False rejections (#235, #236) | 6 |
| 3 | Header macros (#240) | 6 |
| 4 | Read errors (#66) | 6 |
| 5 | Tooling (#241, #103, #194) | 7 |
| 6 | Close-out | 4 |

**Total: 37 tasks across 6 phases**

> **⚠️ EXECUTION RULE — APPLIES TO EVERY AGENT EXECUTING THIS PLAN:**
>
> The task checkboxes in the phase sections below are the **single source of truth** for
> progress. Every task line appears exactly once in this document. The executing agent MUST:
>
> 1. **On implementation:** mark the task `[~]` with a timestamp —
>    `- [~] 1.1.1 Task description ⏳ (implemented: YYYY-MM-DD HH:MM)`
> 2. **On verify pass:** promote it to `[x]` —
>    `- [x] 1.1.1 Task description ✅ (completed: YYYY-MM-DD HH:MM)`
> 3. **Update the Progress header** and the Last Updated stamp after EVERY task. Only `[x]`
>    counts as complete.
> 4. **Resume** at the first `[~]` task, else the first `[ ]` task.
> 5. **On blocker:** mark the task `[!]` and append `Blocked: <short reason>`.
>
> Timestamps come from `date '+%Y-%m-%d %H:%M'` — never invented.

---

## Phase 1: Checker parity

> **Phase baseline tree**: b0454fd07dc07b7777eaf994bc79b110d6870d62
> **Expected modification set**: `compiler/src/sema/{stmt,ops,expr,call,mod}.rs`, `compiler/src/types/mod.rs`, `compiler/src/own/instance_check.rs`, `compiler/tests/candidate_fixes_{spec,impl}_test.rs`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, `CHANGELOG.md`, this plan · Scope mode: strict
> **Reasoning**: high — language-rule diagnostics across sema and the per-instance audit; parity with existing twins

### Step 1.1: Specification tests

**Reference**: 03-01 §Labels, §Instances, §Names · AR-7, AR-12

- [x] 1.1.1 [spec-author] Write ST-1..ST-12 in `compiler/tests/candidate_fixes_spec_test.rs`, one group per issue ✅ (completed: 2026-12-09 08:48; written inline — no spec-test-author agent in this environment)
- [x] 1.1.2 Run them on the phase baseline — every case fails (red) except the controls ST-3, ST-4, and the accepted half of ST-5 (07 §Coverage Goals); record the observed outputs ✅ (completed: 2026-12-09 08:48; 16 cases: 12 red — ST-1, ST-2, ST-5 reject half, ST-6, ST-7, ST-8, ST-10 ×2, ST-11, ST-12 accepted (exit 0); ST-9 hex and binary report only `E10200 cannot convert 'f64' to 'i32'` at `c.v`; 4 controls pass — ST-3 `E10229`, ST-4 widening and the `string-parser` corpus, ST-5 `u32,u32,u32` prints `true`)

### Step 1.2: Implementation

- [x] 1.2.1 `case` labels by the initializer rule; `E10229` on converted values — `compiler/src/sema/stmt.rs` (03-01 §Labels) ✅ (completed: 2026-12-09 08:49; ST-1, ST-2, ST-6, ST-7 green; ST-3, ST-4 controls green; front_end_diagnostics, checker_conformance, compile_fail, stage, per_instance_check_completion, corpus suites green)
- [x] 1.2.2 Generic parity for #224, #229, #231, #237 — `compiler/src/sema/ops.rs`, `compiler/src/types/mod.rs`, `compiler/src/own/instance_check.rs` (03-01 §Instances) ✅ (completed: 2026-12-09 09:08; ST-5..ST-9 green (ST-6/ST-7 through the label rule); cargo test --workspace --no-fail-fast: every suite green except the four ST-10..ST-12 cases owned by 1.2.3)
- [x] 1.2.3 Imported enum receivers and the imported built-in `Box` — `compiler/src/sema/expr.rs`, `compiler/src/sema/call.rs`, `compiler/src/sema/mod.rs` (03-01 §Names) ✅ (completed: 2026-12-09 09:23; ST-10..ST-12 green; module-qualified own-module `m.Color.len()` and `m.Color.blue` report too; only `sema/expr.rs` changed; a still-accepted imported-enum program emits byte-identical C)
- [x] 1.2.4 ST-1..ST-12 pass (green); the corpus and spec suites stay green ✅ (completed: 2026-12-09 09:23; 16/16 spec cases green; cargo test --workspace --no-fail-fast: 182/182 targets ok)

### Step 1.3: Implementation tests & hardening

- [x] 1.3.1 Impl cases for the label conversion edges and nested negation, and for multiplicity: `sw<T>` with `case 257:` called at `u8` and at `i8` reports one `E10202`, at the first instance, and `lt` called with two offending triples reports one `E10200` — `compiler/tests/candidate_fixes_impl_test.rs` ✅ (completed: 2026-12-09 09:24; 10 impl cases at completion, 17 after the extended #224 shapes and the review fixes; with the 16 spec cases)
- [x] 1.3.2 Remove the known-limitations rows for #224, #229–#234, #237 (docs and site); CHANGELOG "now rejected"; phase review (correctness + semantics reviewer, AR-14); fixes for critical/major findings ✅ (completed: 2026-12-09 10:32; rows removed for #224, #229–#234, #237; residues #244–#249 filed and documented; CHANGELOG; review: correctness (RV-001..004 minor) + semantics (SR-001, SR-002 major; SR-003..005 minor), all fixed in de56ec68, one re-review clean; ledger 05-findings.md; phase gate make gate BASE=b0454fd0 (check + ubsan) passed)

**Task verify**: `cargo test --test candidate_fixes_spec_test --test candidate_fixes_impl_test` (in the container)
**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 2: False rejections

> **Phase baseline tree**: 9759743baf953f9e2913a0912defd4a52796916b
> **Expected modification set**: `compiler/src/own/expr.rs`, `compiler/src/own/instance_check.rs`, `compiler/src/sema/ops.rs`, `compiler/tests/candidate_fixes_{spec,impl}_test.rs`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, `CHANGELOG.md`, this plan · Scope mode: strict
> **Reasoning**: high — the ownership stage's unsafe gate and the per-instance conversion; must not widen what `unsafe` allows

### Step 2.1: Specification tests

**Reference**: 03-01 §Unsafe · AR-13

- [x] 2.1.1 [spec-author] Write ST-13, ST-14 in `compiler/tests/candidate_fixes_spec_test.rs` ✅ (completed: 2026-12-09 10:32; 4 cases; written inline)
- [x] 2.1.2 Run them on the phase baseline — the accepted forms fail (red); the outside-`unsafe` controls already report `E10602` ✅ (completed: 2026-12-09 10:32; red: ST-13 accepted form E10602; ST-14 accepted form E10200 'i32'→'raw i32' at both bodies; ST-14 outside-unsafe half reports E10602 plus the same false E10200 (red); control ST-13 outside half reports E10602 (passes))

### Step 2.2: Implementation

- [x] 2.2.1 Compound pointer arithmetic consults the `unsafe` depth — `compiler/src/own/expr.rs` (`check_assign`, :1762; the other gates already consult it) ✅ (completed: 2026-12-09 10:45; ST-13 green (emitted C identical to the p = p + 1 twin apart from #line file names; prints 20); p *= 2 still E10222; workspace: only the two #236 cases fail)
- [x] 2.2.2 ~~A `raw` instance's `x + n` is typed `raw`~~ — **deferred to G4 by the owner (AR-21)**: accepting it needs an emission change; today's rejection stays, the two generic ST-14 cases stay in the suite `#[ignore]`d with the reason, the #236 known-limitations row is narrowed (it also names the accepted-but-invalid `let r = x + y;` store), and #236 stays open ✅ (completed: 2026-12-09 12:32; ruling recorded; no code change)

### Step 2.3: Implementation tests & hardening

- [x] 2.3.1 Impl cases: `p -= n`, `n + p`, nested `unsafe`, a lambda inside `unsafe` — `compiler/tests/candidate_fixes_impl_test.rs` ✅ (completed: 2026-12-09 12:33; impl 20/20: compound vs plain parity (p -= n, nested unsafe, if inside unsafe, outside unsafe, a borrow-capture lambda inside unsafe); n + p; outside report site)
- [x] 2.3.2 Remove the #235 known-limitations rows and narrow the #236 row (AR-21); CHANGELOG "Fixed"; phase review (correctness + semantics reviewer); fixes ✅ (completed: 2026-12-09 13:26; #235 rows removed, #236 row narrowed (AR-21), #250 filed and documented; CHANGELOG Fixed; review: correctness (RV-001 minor) + semantics (SR-001 major: p += null) fixed in aa0346a9, one re-review clean; phase gate make gate BASE=9759743b (check + ubsan + asan) passed)

**Task verify**: `cargo test --test candidate_fixes_spec_test --test candidate_fixes_impl_test`
**Verify (gate)**: `make gate BASE=<phase baseline tree>` (selects `ubsan`/`asan` for `own/`)

---

## Phase 3: Header macros

> **Phase baseline tree**: fa90408d6141cd13d6b070d0b71f283c28224fe1
> **Expected modification set**: `compiler/src/codegen.rs`, `compiler/src/codegen/c_macros.txt` (new), `compiler/tests/c_name_integrity_impl_test.rs`, `compiler/tests/candidate_fixes_{spec,impl}_test.rs`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, `CHANGELOG.md`, this plan · Scope mode: strict
> **Reasoning**: high — a codegen-stage check and a new committed data list kept complete per compile leg

### Step 3.1: Specification tests

**Reference**: 03-02 · AR-3, AR-6

- [x] 3.1.1 [spec-author] Write ST-15, ST-16 in `compiler/tests/candidate_fixes_spec_test.rs` and ST-17 in `compiler/tests/c_name_integrity_impl_test.rs` ✅ (completed: 2026-12-09 13:28; ST-15, ST-16 in candidate_fixes_spec_test; ST-17 (list shape + per-leg completeness, and the rc24 case) in c_name_integrity_impl_test)
- [x] 3.1.2 Run them on the phase baseline — ST-15 and ST-17 fail (red); ST-16 passes (control) ✅ (completed: 2026-12-09 13:28; red: ST-15 accepted (exit 0); ST-17 list check and completeness fail (2329 name/profile pairs missing from the empty list); control ST-16 passes)

### Step 3.2: Implementation

- [x] 3.2.1 Extract the function-like macros from each leg's unit `-dM` (not the vbcc directory scan) with their profiles in the C-name integrity suite and write `compiler/src/codegen/c_macros.txt` from its report (03-02) ✅ (completed: 2026-12-09 13:41; c_macros.txt written from the suite's missing: report: 1522 names (hosted-amiga+13 735, hosted-amiga 612 incl. vbcc's abs/strlen, host 145, host+amiga 18, all four 12))
- [x] 3.2.2 Reject a user `ffi` name listed for the compiling profile with `E11101` and the macro help — `compiler/src/codegen.rs`; ST-15..ST-17 pass (green); the spec tests 03-02 names (`abs`, `Write`, `Open`/`Read`/`Close`) stay green ✅ (completed: 2026-12-09 13:41; is_header_macro in check_ffi_collisions with the macro help; ST-15..ST-17 green; workspace 183/183 incl. the abs/Write/Open/Read/Close spec tests)

### Step 3.3: Implementation tests & hardening

- [x] 3.3.1 Impl cases: the list is sorted, free of object-like macros, and every profile tag is a known profile; an embedded module's `ffi` is not checked — `compiler/tests/candidate_fixes_impl_test.rs` ✅ (completed: 2026-12-09 13:41; candidate_fixes_impl 23/23 (tag format, no stdlib ffi binds a listed macro — the embedded exemption is never load-bearing); c_name_integrity_impl 25/25 (no object-like macro listed); the sorted check lives in ST-17)
- [x] 3.3.2 Known limitations (§ emitted names: the macro case); CHANGELOG "now rejected"; phase review (correctness + semantics + emission-integrity auditor); fixes ✅ (completed: 2026-12-09 14:59; known limitations §7 rule + limit rows; CHANGELOG; review: correctness (RV-001..004 minor; RV-004 filed #251) + emission-integrity (clean; 1,068 emissions byte-identical) + semantics (SR-001 minor → #254); pre-existing filed #252–#255; phase gate make gate BASE=fa90408d (check, ubsan, asan, corpus-amiga, differential) passed)

**Task verify**: `cargo test --test candidate_fixes_spec_test --test c_name_integrity_impl_test`
**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 4: Read errors

> **Phase baseline tree**: e029e5568382cb257842450ac251634fe1af8d60
> **Expected modification set**: `compiler/runtime/shim_host.c`, `compiler/runtime/shim_hosted_amiga.c`, `stdlib/std.io.clo`, `spec/appendix-stdlib.md` (AR-8 ruling), `docs/c-to-clorraine.md`, `site/language/from-c.md`, `compiler/tests/candidate_fixes_{spec,impl}_test.rs`, `CHANGELOG.md`, this plan · Scope mode: strict
> **Reasoning**: medium — two shim functions and a documented contract; the Amiga platform review applies

### Step 4.1: Specification tests

**Reference**: 03-03 · AR-8

- [x] 4.1.1 [spec-author] Write ST-18, ST-19 in `compiler/tests/candidate_fixes_spec_test.rs` (ST-20 is the existing corpus) ✅ (completed: 2026-12-09 15:00; ST-18, ST-19 in candidate_fixes_spec_test (ST-20 is the existing corpus))
- [x] 4.1.2 Run them on the phase baseline — ST-18 fails (prints `0`) (red); ST-19 passes (control) ✅ (completed: 2026-12-09 15:00; red: ST-18 prints 0 (expected -1); control ST-19 prints 5 then 0)

### Step 4.2: Implementation

- [x] 4.2.1 `Read` returns `-1` on an error with no bytes moved — `compiler/runtime/shim_host.c`, `compiler/runtime/shim_hosted_amiga.c` (03-03) ✅ (completed: 2026-12-09 15:12; both shims: len <= 0 returns 0; fread 0 with ferror returns -1; ST-18 green; workspace 183/183 (runtime_size, kickstart13 shim checks included))
- [x] 4.2.2 The contract in `stdlib/std.io.clo` (module and `readFile` doc comments), an appendix-stdlib `readFile` row in a new §4.1, `docs/c-to-clorraine.md`, and `site/language/from-c.md` (AR-8; 03-03); ST-18..ST-20 pass (green) ✅ (completed: 2026-12-09 15:25; std.io module + readFile doc comments; spec/appendix-stdlib.md §4.1 (AR-8 ruling); docs/c-to-clorraine.md §3 and the error-shape table; site/language/from-c.md; ST-18..ST-20 green (corpus_spec_test in the workspace run, 183/183))

### Step 4.3: Implementation tests & hardening

- [x] 4.3.1 Impl case pinning both shims' `Read` (`ferror`, `-1`, zero length) — `compiler/tests/candidate_fixes_impl_test.rs` ✅ (completed: 2026-12-09 15:25; impl 24/24: both shims' Read pinned (empty request 0; got == 0 && ferror → -1); freestanding has no fread)
- [x] 4.3.2 CHANGELOG "Fixed"; phase review (correctness + memory-safety auditor + amiga-platform reviewer); fixes ✅ (completed: 2026-12-09 16:41; CHANGELOG Fixed; review: correctness (RV-001 ferror pre-check fixed in d2e8a5b5, RV-002) + memory-safety (clean) + amiga-platform (SR-001 → doc sentence, #256 and known-limitations row; SR-002 comment); phase gate make gate BASE=e029e556 (asan + full verify) passed on d2e8a5b5; the later doc-comment and test-comment edits are covered by the close-out gate)

**Task verify**: `cargo test --test candidate_fixes_spec_test --test candidate_fixes_impl_test --test corpus_spec_test`
**Verify (gate)**: `make gate BASE=<phase baseline tree>` (selects `verify` for the hosted-Amiga shim)

---

## Phase 5: Tooling

> **Phase baseline tree**: 2ab7359c9c2b0f8502b526e366b887f5166f037f
> **Expected modification set**: `tools/gate/gate.py`, `tools/gate/tests/test_gate.py`, `AGENTS.md`, `compiler/tests/{c_name_integrity_spec,evaluation_order_and_temporaries_spec}_test.rs` (vbcc invocation only, AR-10), `docker/scripts/{corpus-amiga,bench-shape,smoke-test}.sh`, `tools/assessment/emit-all.sh`, `tools/assessment/template/03-01-method-and-evidence.md`, `examples/amiga/gui.clo`, `compiler/tests/candidate_fixes_impl_test.rs`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, `CHANGELOG.md`, this plan · Scope mode: strict
> **Reasoning**: medium — gate rules, vbcc invocations, and one example; bounded and mechanical

### Step 5.1: Specification tests

**Reference**: 03-04 · AR-9, AR-10, AR-11

- [x] 5.1.1 [spec-author] Write ST-21..ST-23 in `tools/gate/tests/` and ST-25, ST-26 (source checks) in `compiler/tests/candidate_fixes_impl_test.rs` ✅ (completed: 2026-12-09 16:42; ST-21..ST-23 as GateScriptTest in tools/gate/tests/test_gate.py; ST-25, ST-26 source checks (plus the frozen vbcc row control) in candidate_fixes_impl_test)
- [x] 5.1.2 Run them on the phase baseline — all fail (red) except the controls (the `Makefile` case of ST-22, the unchanged-capture half of ST-26) ✅ (completed: 2026-12-09 16:42; red: ST-21, ST-22 (fixtures select check), ST-23 (unplaced scripts) fail; ST-25 (no config path, retries) and ST-26 (19 toCString(stringOf literal arguments) fail; controls pass: Makefile → check, the frozen vbcc row)

### Step 5.2: Implementation

- [x] 5.2.1 Per-gate rules, fixture rules, the shared-helper rule; new legs in `LEG_ORDER` and `SUBSUMED_BY["verify"]` — `tools/gate/gate.py`; AGENTS.md's `make gate` row (03-04 §Gate) ✅ (completed: 2026-12-09 16:42; per-gate rules for 18 scripts, fixture rules (rtg-smoke, walker/irq-chain, irq-chain-check, Workbench fixtures, colorwheel), shared-helper rule → verify; 18 sdk-* legs in LEG_ORDER and SUBSUMED_BY[verify]; AGENTS.md make gate row; make gate-test passes (ST-21..ST-23 green))
- [x] 5.2.2 Explicit `+/opt/amiga/bin/vc.config` in the six invokers; remove the retries and update the assessment template (03-04 §vbcc table); run `make -C docker smoke`, `make bench-shape`, and the two spec tests' vbcc legs once; record ST-24's 400-compile run ✅ (completed: 2026-12-09 16:47; six invokers name +/opt/amiga/bin/vc.config when it exists, retries removed, template updated; ST-24: 400 compiles vc +/opt/amiga/bin/vc.config -c99 -c → 0 failures; make bench-shape ok; repository smoke-test.sh in the container ok (uses the explicit config; the image's baked copy updates at the next image build); c_name_integrity_spec 29/29 and evaluation_order spec 103/103 vbcc legs ok; ST-25 green)
- [x] 5.2.3 Direct literals in `examples/amiga/gui.clo` (03-04 §Example); ST-21..ST-26 pass (green) ✅ (completed: 2026-12-09 16:47; 19 literal arguments; the stringOf/toCString imports stay for the intentional String uses; builds warning-free for hosted-amiga and hosted-amiga-13; ST-21..ST-25 and ST-26's source half green; ST-26's capture half runs in the phase gate (sdk-a500-gui inside verify))

### Step 5.3: Implementation tests & hardening

- [x] 5.3.1 Gate selector unit tests for overlapping rules (a shim plus a gate script selects `verify` once) — `tools/gate/tests/` ✅ (completed: 2026-12-09 16:48; gate-test 20/20: shim + gate script → asan, verify once; two gate scripts in order; shared fixture + its gate script → each gate once; every sdk-* leg is a Makefile target)
- [x] 5.3.2 CHANGELOG; the known-limitations row for a bare `vc +aos68k` (03-04 §vbcc; docs and site); phase review (correctness + amiga-platform reviewer); fixes ✅ (completed: 2026-12-09 18:34; CHANGELOG; known-limitations row for a hand-typed vc +aos68k (docs and site); review: correctness (RV-001 major run.sh, RV-002/003 minor; fixed in f4e9bbde, re-review clean) + amiga-platform (SR-001 major → AR-22 explicit /opt/amiga/bin/aos68k, SR-002 = RV-001, SR-003 → #257); phase gate make gate BASE=2ab7359c (verify, incl. sdk-a500-gui: capture, crops, and report line unchanged — ST-26) passed; after AR-22: ST-24 rerun 400/400, bench-shape, repo smoke, corpus-amiga, c_name_integrity spec 29/29, evaluation_order spec 103/103 pass)

**Task verify**: `make gate-test` and `cargo test --test candidate_fixes_impl_test`
**Verify (gate)**: `make gate BASE=<phase baseline tree>` (selects `verify` for `examples/amiga/gui.clo`, which runs `sdk-a500-gui`, and for the changed gate scripts)

---

## Phase 6: Close-out

> **Phase baseline tree**: plan baseline b0454fd07dc07b7777eaf994bc79b110d6870d62 (the phase 1 tree, commit 842fa63f)
> **Reasoning**: medium — whole-plan gates and bookkeeping

- [x] 6.1 Close-out gate: preview `make gate BASE=<plan baseline> DRY=1` and confirm it selects `asan` and `verify` (the plan's diff holds both shims, `own/expr.rs`, and `gui.clo`), then run `make gate BASE=<plan baseline>`, which runs each once; run `make asan` or `make verify` directly only for a leg the preview did not select, so `verify` runs once (AR-15) ✅ (completed: 2026-12-09 19:45; DRY preview selected asan + verify (shims, own/expr.rs, gui.clo, std.amiga.dos); make gate BASE=b0454fd0 ran asan then verify once — all legs passed, incl. every FS-UAE gate and sdk-a500-gui (gui: ok win 1 gad 2 menu 2 str 3 req 2); no tracked file changed by the run. Docs-only commits landed while it ran (CHANGELOG, known limitations, a std.amiga.dos doc comment); the docs/stdlib suites were re-run green for them)
- [x] 6.2 Whole-diff review (correctness + semantics + amiga-platform); fixes for critical/major findings ✅ (completed: 2026-12-09 18:49; whole diff 842fa63f..HEAD: correctness (RV-001..003 minor, docs), semantics (SR-001/002 minor, docs; PRE-001 filed #258), amiga-platform (SR-001/002 minor, docs) — no critical or major; all fixed (988b502e, e6af55d9, this commit); ledger 05-findings.md)
- [x] 6.3 Known limitations re-evaluated (docs and site); CHANGELOG reconciled with the commits; release index and roadmap updated (AR-18) ✅ (completed: 2026-12-09 19:45; known limitations re-evaluated in every phase and at close-out (docs and site; rows removed for the fixed issues, residues #236 #244–#258 documented); CHANGELOG reconciled with the fix commits (compound-by-null entry added, Breaking markers); release index row, #66 rows, G4 deferral list (#236, #245) and roadmap T-09.7 updated)
- [x] 6.4 Ask the owner once, then close the fifteen issues, each with its commits; move their board cards to Done (AR-17) ✅ (completed: 2026-12-09 20:03; owner confirmed once (2026-12-09); closed #233 #234 #229 #224 #231 #237 #230 #232 #235 #240 #66 #241 #103 #194, each with its commits; 14 board cards moved to Done; #236 stays open (G4, AR-21); follow-ups #244–#258 added to the board as Inbox with a proposed batch, Release Later)

**Verify (gate)**: `make gate BASE=<plan baseline>`, which selects `asan` and `verify` (6.1); `verify` runs once

---

## Dependencies

```
Phase 1 → Phase 2 → Phase 3 → Phase 4 → Phase 5 → Phase 6
```

Phases 1–3 touch the checker and are ordered to keep each phase's review small; phase 4 changes
the shims; phase 5 changes the gate selector, so the phases before it use the current selector.

---

## Success Criteria

1. ✅ All phases completed; ST-1..ST-26 pass, each seen failing first except the named controls
2. ✅ `make gate` per phase; close-out `make gate`, `make asan`, `make verify`
3. ✅ No warnings; no dead code
4. ✅ Known limitations, CHANGELOG, std.io and appendix-stdlib, release index, roadmap updated
5. ✅ Reviews per AR-14 with no open critical or major finding
6. ✅ The fifteen issues closed after the owner's confirmation
