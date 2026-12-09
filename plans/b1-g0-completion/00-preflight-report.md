## Preflight Report: B1 + G0 Completion — Iteration 3

> **Status**: ✅ PREFLIGHT PASSED WITH NOTES. 37 findings: 36 resolved and applied, 1 observation accepted with no change (PF-032). Iteration 2 reopened 16 of them (10 substantive, 6 citation or wording nits), and all are closed again; no new root cause
> **Iteration**: 3. Iteration 1 was a full 13-dimension scan. Iteration 2 verified the fixes and rescanned the changed sections with an independent verifier. Iteration 3 was a bounded check of the iteration-2 fixes.
> **Artifact**: the implementation plan at `plans/b1-g0-completion/`. Audit target: the whole folder. Modification set: the same folder.
> **Scan-start revision**: `dcc8dc33`. Blobs at scan start:
> - `00-ambiguity-register` 8de924d0a510
> - `00-index` fce3ae07e1be
> - `01-requirements` 863a222c4510
> - `02-current-state` 6ba600bab51d
> - `03-01` 8261264af797
> - `03-02` 0ef0657cb97b
> - `03-03` 0eb5fe5a6796
> - `03-04` 5f043870b8d1
> - `07` 7119c72ec7d9
> - `99` 14fecf8254c0
> **Codebase Grounded**: about 70 source, test, script, spec and header files examined; about 140 references verified; about 60 `clc` probes on the host (built from develop at `7ab0293b`; later commits touch only plans and docs); one SDK-image `-dM` derivation over every leg.
> **Independence**: uniform-effort. The four cluster auditors (generic agents carrying the preflight-auditor packet) and one blind challenger on the major batch were the same model family as the plan's author, in a different session. Not a same-session review.
> **Mode**: `--auto-design` (root invocation `preflight-b1g0-20261209-2106`, policy version 1). Six reserved decisions were the owner's, made in chat on 2026-12-09: PF-004, PF-005, PF-008, PF-009, PF-013 and PF-026. Every other resolution is delegated. `--auto-commit`: the fixes were applied and committed.
> **Last Updated**: 2026-12-09

### Codebase Context Summary

**Tech Stack:** a std-only Rust workspace (`compiler/`), C99 runtime shims (`compiler/runtime/`), an embedded `.clo` standard library, a Python gate selector (`tools/gate/gate.py`), and shell FS-UAE gates (`docker/scripts/`).

**Architecture:** sema (`sema/expr.rs` `check_qualified` :961 → `Ty::unknown()` :1087; `check_into_position` :720-773 with the opaque-member return :747-760; `require_bool` :2344-2347; `sema/stmt.rs` `check_switch` :340) → the ownership stage (`own/` reads `sema.expr_types` for every expression, `own/expr.rs:35-41`; `indexed_target` `own/expr.rs:5131-5166`; case labels lowered as values `own/statements.rs:1781-1785`) → the instance audit (`own/instance_check.rs`, `OpaqueCondition` :4569-4613) → codegen (`check_ffi_collisions` `codegen.rs:588`; `emit_call` `codegen/function.rs:1340-1354`; `c_macros.txt`, 1,522 function-like `name<TAB>profiles` lines; `c_names.txt`). Hosted-amiga units put the shim prefix before the program and the 2.0+/optional suffix after it (`profile.rs:24-28`).

**Key Files Examined:** the files above, plus:
- **Shims:** `shim_host.c`, `shim_hosted_amiga.c` (break helpers :489-568, seek :668-724, buffers :1425-1524, text :1842, layers :7928-7951, audio :6950-7050, requesters :3504/:3545), `shim_hosted_amiga_optional{,_ui,_services}.c`, `shim_hosted_amiga_20.c`, `shim_freestanding.c`.
- **Stdlib:** `std.mem.clo`, `std.amiga.{layers,asl,video,interrupt,workbench,dos}.clo`.
- **Spec:** `spec/14-diagnostics.md`, `spec/appendix-{amiga,stdlib}.md`, `spec/04-expressions.md`, `spec/grammar.ebnf.md`.
- **Tests:** `c_name_integrity_impl_test.rs`, the `amiga_*_impl_test.rs` pins, `runtime_size_spec_test.rs`, `candidate_fixes_*_test.rs`.
- **Tools and gates:** `tools/gate/gate.py` and its tests, the `a500-*` and `a600-addons` smoke scripts.
- **References:** the NDK 3.2 `libraries/asl.h`, `asl.doc`, `devices/audio.h`, `dos.doc`.
- **Issues:** #39, #105, #107, #126, #127, #150, #244, #246-#252, #256-#258.

### Summary by Dimension

| # | Dimension | Findings | Highest Severity |
|---|-----------|----------|-----------------|
| 1 | Ambiguities | 3 (PF-004, PF-018, PF-035) | 🟠 |
| 2 | Implicit Assumptions | 8 (PF-001, PF-002, PF-004, PF-005, PF-010, PF-014, PF-017, PF-018) | 🟠 |
| 3 | Logical Contradictions | 2 (PF-002, PF-006) | 🟠 |
| 4 | Completeness Gaps | 8 (PF-001, PF-012, PF-016, PF-021, PF-026, PF-027, PF-033, PF-036) | 🟠 |
| 5 | Dependency Issues | 2 (PF-002, PF-022) | 🟠 |
| 6 | Feasibility Concerns | 4 (PF-004, PF-007, PF-013, PF-017) | 🟠 |
| 7 | Testability | 9 (PF-015, PF-016, PF-017, PF-021, PF-022, PF-023, PF-025, PF-028, PF-034) | 🟡 |
| 8 | Security Blind Spots | 3 (PF-011, PF-016, PF-018) | 🟠 |
| 9 | Edge Cases | 8 (PF-001, PF-009, PF-010, PF-014, PF-017, PF-018, PF-029, PF-037) | 🟠 |
| 10 | Scope Creep Indicators | 0 | — |
| 11 | Ordering & Sequencing | 1 (PF-024) | 🟡 |
| 12 | Consistency | 5 (PF-013, PF-024, PF-026, PF-027, PF-036) | 🟡 |
| 13 | Codebase Alignment | 14 (PF-003, PF-006, PF-007, PF-008, PF-009, PF-013, PF-019, PF-020, PF-021, PF-022, PF-030, PF-031, PF-032, PF-037) | 🟠 |

A finding is listed under every dimension it touches, so the column does not sum to 37.

### Summary by Severity

| Severity | Count | Status |
|----------|-------|--------|
| CRITICAL | 0 | — |
| MAJOR | 12 | All resolved and applied; 4 by the owner's ruling (PF-004, PF-005, PF-008, PF-009) |
| MINOR | 17 | All resolved and applied; 2 by the owner's ruling (PF-013, PF-026) |
| OBSERVATION | 8 | 7 resolved and applied; 1 accepted with no change (PF-032) |

The challenger ran once, on the 12 major findings: it converged on 10, picked a different mechanism for PF-007, and proposed the binding extension now in PF-002 (both adopted). Its pick was hidden from it, so the agreement is independent. Disclosure: `Challenger: converged` except where a finding says otherwise.

---

### PF-001: #258's judgment route skips sites where the twin reports, one of which emits invalid C 🟠 MAJOR

**Dimension:** Implicit Assumptions, Completeness, Edge Cases
**Location:** 03-01 §#258 (four site kinds); 01 R1; 07 ST-2
**Codebase Evidence:** On develop, with `Color` imported, the local twin reports each of these:
- `text(Color.blue)` is accepted and emits `cl_text_unknown` (`cc`: implicit declaration). The twin reports `E10500`.
- `if (Color.blue)`, `!Color.blue` and `assert(Color.blue, …)` are accepted. The twin reports `E10218`.
- `-Color.blue`, `x += Color.blue` and `Color.red < Color.blue` are accepted. The twin reports `E10222`.
- `[Color.blue, 1.0]` into `f64[2]` and `true ? Color.blue : 1.0` are accepted. The twin reports `E10200`.

`check_into_position` returns early for an opaque member read (`sema/expr.rs:747-760`), and `require_bool` accepts `unknown` (`:2344-2347`).
**The Problem:** `text()` is in the invalid-C class the plan exists to close. The other forms are parity gaps that R1 claims to close. AR-3's own text is "judge with the enum type where the module-local twin reports".

| Option | Description |
|---|---|
| A | Judge at every site the twin reports, before the opaque-member return, with ST-2 rows and **Breaking:** entries |
| B | Cover `text()` only; document the rest as residue |

**Recommendation:** A. B contradicts AR-3, and A is the same lookup at a few more sites.
**Resolution:** Resolved and applied (03-01, R1, ST-1, ST-2, task 1.2.1, AR-25 amended). Authority: AI, delegated by `--auto-design`. Confidence: High. Challenger: converged.

### PF-002: A binding inferred from an imported member stays unjudged and still emits invalid C; the plan contradicts itself on #258's fate 🟠 MAJOR

**Dimension:** Implicit Assumptions, Logical Contradictions, Dependency
**Location:** 03-01 §#258; P-25 ("#258 stays open, narrowed") vs AR-39 ("file the #258 generic-call residue"); task 5.4; ST-3's control
**Codebase Evidence:** `let q = Color.green;` with `Color` imported: `let f: f64 = q`, `q + 1` and `$"{q}"` are all accepted. `$"{q}"` emits `cl_text_unknown` (`cc` fails). The twin reports `E10200`, `E10222` and `E10500`.
**The Problem:** The plan names only the generic-call residue, so the known-limitations text and the follow-up would understate what stays broken. #258 would also be both kept open and replaced by a new issue.

| Option | Description |
|---|---|
| A | Keep #258 open, narrowed, and name every residue |
| B | Close #258 and file one residue issue |
| C (challenger's proposal) | A, plus give the binding (and plain `let` copies) a judgment-only enum type in sema's scope, without touching `expr_types`, so its uses are judged at the PF-001 sites |

**Recommendation:** C. It closes the invalid-C path for bindings inside AR-3, and the fallback (the binding stays residue) is kept as a reopen trigger.
**Resolution:** Resolved and applied: the binding judgment (03-01, ST-3) and #258 kept open, narrowed (AR-39 amended; R1, 01 Won't Have, 5.4). Authority: AI, delegated. Confidence: Med (judging a binding without its recorded type is new). Hardening: the challenger's extension was added. Challenger: converged on A, then proposed C; C adopted.

### PF-003: AR-42's qualified-label fold would turn a false rejection into invalid C 🟠 MAJOR

**Dimension:** Codebase Alignment (stale assumption)
**Location:** AR-42; 03-01 §#258; 01 R1; 07 ST-3
**Codebase Evidence:**
- A case label is lowered as a value (`own/statements.rs:1781-1785`, "keep the written label as a value").
- `let b: Color = lib.Color.blue;` emits `b = lib.Color.blue;` (`lib` undeclared), which is #150's known limitation.

So a sema-only fold emits `case lib.Color.blue:` in the C, and ST-3's "builds strict, selects its branch" cannot be met without an `own/` lowering change. P-42's reopen trigger fired.

| Option | Description |
|---|---|
| A | No fold: `case lib.Color.blue:` keeps `E10224` and joins the #258 residue |
| B | Fold, and change the `own/` label lowering (needs a pre-gate exception for a #150 residue) |

**Recommendation:** A. It stays inside the pre-gate rule. The label and the #150 value rendering get fixed together after the IR gate.
**Resolution:** Resolved and applied (AR-42 reversed; 03-01, ST-3, R1). Authority: AI, delegated. Confidence: High. Challenger: converged.

### PF-004: AR-15's requester, alert and `Delay` waits cannot use the break helpers 🟠 MAJOR

**Dimension:** Feasibility, Implicit Assumptions, Ambiguity
**Location:** AR-15; 03-04 §WS5-020 ("each is listed against today's code first"); ST-25; task 4.2.3
**Codebase Evidence:**
- `AutoRequest` (`shim_hosted_amiga.c:3504`), `DisplayAlert` (`:3545`), `AslRequest` (`optional_ui.c:466`; no abort call before V44) and DOS `Delay` (`:195-199`) all block inside the OS. The helpers (`:527`, `:550`) wrap `Wait`/`WaitIO`.
- `sdk-a500-gui` answers `askYesNo` with Amiga-key shortcuts (`a500-gui-smoke.sh:232-244`).
- A break inside the audio drop (`cl_audio_finish_channel` after `cl_res_remove`, `:6950-6980`) would leave channels allocated system-wide.
- `dos.doc`: `Delay(0)` is unreliable on 1.2 and 1.3.

| Option | Description |
|---|---|
| A | Narrow AR-15: user-visible audio waits (release paths keep a plain `WaitIO`), device waits, and `delayTicks` as `Delay` slices with a break check (never `Delay(0)`). The requesters, alert, clipboard and sockets are documented as unbreakable |
| B | A, plus rewrite `askYesNo` on `BuildSysRequest` (new machinery; GUI-gate risk) |

**Recommendation:** A.
**Owner Decision:** **A** (2026-12-09, chat). Applied in 03-04, ST-25, 4.2.3, 4.3.2, R10, 01 Won't Have, and AR-15 amended. Challenger: converged.

### PF-005: AR-21's ASL ruling rests on a false premise: save mode works on 2.04 🟠 MAJOR

**Dimension:** Implicit Assumptions
**Location:** AR-21, AR-40 f, 03-03 spec bullet, 03-04 row f
**Codebase Evidence:** NDK `libraries/asl.h`:
- `ASLFR_Flags1 = ASL_TB+20` (:113) has the same value as the V36 `ASL_FuncFlags = ASL_Dummy+20` (:507).
- `FRF_DOSAVEMODE = 1<<5` (:146) has the same value as `FILF_SAVE` (:520).

`asl.doc` :257-259 marks `ASLFR_Flags1` as "(V36)". At :99-100 it warns only against mixing it with V38 Do* tags. The shim sets no other option tag (`optional_ui.c:416-433`).

| Option | Description |
|---|---|
| A | Reopen: `ASLFR_Flags1 = FRF_DOSAVEMODE` on every version, `ASLFR_DoSaveMode` dropped; no `null` contract |
| B | Keep AR-21 (V38 only, `null` below), and add `appendix-stdlib.md:919`/`:923` to the edits |

**Recommendation:** A. It replaces a worse user-facing contract that rests on a false premise.
**Owner Decision:** **A** (2026-12-09, chat). Applied in 03-03, 03-04 f, ST-21, R9, 01 §Kickstart, and AR-21 amended. Not proven on a target: no gate uses save mode. Challenger: converged.

### PF-006: AR-32 rests on a stale stdlib contract and would double `EndUpdate` 🟠 MAJOR

**Dimension:** Logical Contradictions, Codebase Alignment (impact blindness)
**Location:** AR-32/P-32; 03-04 row a
**Codebase Evidence:**
- `std.amiga.layers.clo:84-94` says "call `layerEndUpdate` after the redraw". "Skip the end call" was the text at e24a8752.
- `cl_layer_begin_update` records `updating` whatever `BeginUpdate` returns, and `cl_layer_end_update` calls `EndUpdate(l, TRUE)` unconditionally (`:7928-7951`).
- `scroller.clo:104-125` and `amiga_text_spec_test.rs:125-129` call the end whatever the begin returned.

If the begin also ended a failed update, the program's own end call would be a second `EndUpdate`.

| Option | Description |
|---|---|
| A | Record the begin result. The end calls `EndUpdate(l, FALSE)` after a failed begin, `TRUE` after a successful one, and nothing when no update is open |
| B | As planned, plus an end that does nothing unless `updating` is set |

**Recommendation:** A. It matches the autodoc's BUGS note and today's contract.
**Resolution:** Resolved and applied (03-04 a, AR-32 amended; the pin `amiga_crash_safety_impl_test.rs:233-245` changes as intended). Authority: AI, delegated. Confidence: High. Challenger: converged. It also asks the semantics reviewer to confirm that `appendix-stdlib.md:1357` stays true.

### PF-007: The #126 route is underspecified: one cited site is wrong, and nothing tests evaluation order or C identity 🟠 MAJOR

**Dimension:** Feasibility, Codebase Alignment (impact blindness)
**Location:** 03-02 §#126; 02 row #126; task 2.2.1; ST-12, ST-29
**Codebase Evidence:**
- `own/lower.rs:1400` is a module-initializer read check, not the intrinsic lowering.
- The dot form arrives as `ExprKind::Call`, while `own/` has 24 `IntrinsicCall` arms in 9 files.
- The free form pins its condition against later effects (`own/statements.rs:318-338`): `assert(G, flip())` reads `G` first. In `G.assert(…)` the receiver has no `Expr` node of its own.
- Sema maps are keyed by `Expr` address, and no pass rewrites the AST after sema.

| Option | Description |
|---|---|
| A | Rewrite the dot call into the free form before `own/` (infeasible: synthesized nodes would have no recorded types) |
| B | Handle the dot form in each `own/` walk, like the `len` precedent |
| C (challenger) | A `SemaOutput` record plus one statement route in `emit_expr_statement` beside the `s.len()` route, with factored free-form helpers and the receiver pin. Other positions report in sema. Tests for effect order and dot/free-form C identity |

**Recommendation:** C.
**Resolution:** Resolved and applied (03-02, AR-45 added, ST-12, task 2.2.1, 2.3.1). Authority: AI, delegated. Confidence: Med. Hardening: the pick changed from A to C. Challenger: diverged on the mechanism; its C was adopted.

### PF-008: A statement-position call of a callable field named `assert`/`panic` miscompiles today 🟠 MAJOR

**Dimension:** Codebase Alignment (test impact)
**Location:** 03-02 §#126; ST-12's control (listed as passing on the base); AR-18
**Codebase Evidence:** `emit_call` (`codegen/function.rs:1340-1354`) matches `"assert"`/`"panic"` before the ordinary arm, whatever the receiver.
- `s.assert(0)` emits `if (!(0)) cl_trap("E11213", …)`, and the field is never called.
- `s.panic(2)` emits invalid C.
- A value-position call works.
- Ordinary functions cannot be named `assert` (`E20006`).

| Option | Description |
|---|---|
| A | Widen AR-18 to one guard: the arms apply only without a receiver |
| B | A new diagnostic rejecting such calls; the emitter is untouched |
| C | File it and keep only a value-position control |

**Recommendation:** A. It fixes silent wrong code with one condition on the arm the #126 review already audits.
**Owner Decision:** **A** (2026-12-09, chat). Applied in 03-02, ST-12 (statement-position control red first), ST-29, 01 §Emission, task 2.2.1, and AR-18 amended. Challenger: converged.

### PF-009: #127's root cause is a missing read walk on outer indexes 🟠 MAJOR

**Dimension:** Codebase Alignment (stale assumption), Edge Cases
**Location:** 03-02 §#127 ("only `binding.used` changes"); 02 row #127; ST-13; task 2.2.2
**Codebase Evidence:** `indexed_target` (`own/expr.rs:5131-5166`) runs `self.eval` on the innermost index only (:5163-5165). On develop:
- `let d: i32; grid[d][1] = 3;` gives only `W10000`, where the inner-index twin reports `E10021`.
- `let t = s; grid[s.len()][1] = 3;` is accepted, where the twin reports `E10020`.
- `cube[a][b][c] = 3`, `cube[p][0][0] += 2` and `s[a].v[0] = 3` warn falsely.

| Option | Description |
|---|---|
| A | Run the existing walk on every index (any depth, member steps, compound stores), under a contingent pre-gate exception |
| B | Fix only the warning; file the missing read checks |

**Recommendation:** A. B would remove the only signal and leave accepted unsound programs.
**Owner Decision:** **A** (2026-12-09, chat), contingent: a C change is allowed only if ST-29 shows none, or only the removal of a drop of a definitely-moved binding; otherwise stop. Applied in 03-02, AR-44 added, R5, ST-13, ST-29, task 2.2.2, 2.3.2 (**Breaking:**). Challenger: converged.

### PF-010: #247's rule falsely rejects unknown scrutinees and misses generic shapes 🟠 MAJOR

**Dimension:** Implicit Assumptions, Edge Cases
**Location:** 03-01 §#247; AR-16, AR-27; ST-6
**Codebase Evidence:**
- `let q = Color.green; switch (q) { … }` with an imported `Color` builds and runs today, so an "anything else" rule would reject it falsely.
- Generic `switch (c.v)`, `c[0]`, `c + c` and `id(c)` at an `f64` instance are accepted and fail `cc`.
- At a generic instance the label's deferred `E10200` would also fire, unlike the concrete twin.
- `require_bool` exempts unknown and type-parameter types (`sema/expr.rs:2344-2347`). `OpaqueCondition` (`own/instance_check.rs:4569-4613`) covers any operand shape.

| Option | Description |
|---|---|
| A | Exempt unknown and type-parameter types at the declaration; record the scrutinee as an opaque operand; suppress the labels' deferred conversions at a rejected instance |
| B | Bare `T` only; document the other shapes |

**Recommendation:** A. Inside AR-16/AR-27 ("per generic instance").
**Resolution:** Resolved and applied (03-01, AR-27 amended, ST-6, task 1.2.3). Authority: AI, delegated. Confidence: High. Challenger: converged.

### PF-011: WS5-019 j, read literally, writes past a foreign message 🟠 MAJOR

**Dimension:** Security
**Location:** 03-04 row j; ST-27
**Codebase Evidence:**
- In this codebase "foreign" means a non-`RexxMsg` message of 20–24 bytes (`optional_services.c:317-330`), replied through `cl_rexx_return` (`:595-599`, `:518`).
- `rm_Result1` and `rm_Result2` sit at offsets 32 and 36, so a write there corrupts the sender's memory.
- The exit filter's `mn_Length >= sizeof(struct RexxMsg) && IsRexxMsg` (`:271-282`) is the right precedent.

| Option | Description |
|---|---|
| A | Set `0`/`0` only on a received, valid `IsRexxMsg` command packet that the program does not own, never in `cl_rexx_return`; pin the placement |
| B | Drop item j (`rexxsyslib.doc` does not promise cleared fields) |

**Recommendation:** A.
**Resolution:** Resolved and applied (03-04 j, ST-27, AR-40 amended). Authority: AI, delegated. Confidence: High. Challenger: converged. It notes that a reply then reports RC 0, which the docs state.

### PF-012: AR-35 narrows #39's own acceptance criteria 🟠 MAJOR

**Dimension:** Completeness
**Location:** AR-35; 03-02 §#39; ST-16; task 2.2.4
**Codebase Evidence:**
- #39's Rules say: "Verify every name, role, license, and link against the upstream's own README or site before merging".
- Its criteria include "The page is live after merge to `main`".
- `THIRD_PARTY_NOTICES.md` has no licence source for GCC, binutils, libnix, vbcc, the NDK, FS-UAE, amitools, VitePress, Shiki, VHS, ffmpeg or Chrome.

| Option | Description |
|---|---|
| A | Restore the criteria: check upstream and record it; use one consistent no-licence rule; close when the page is live on `main` |
| B | Keep AR-35 and tell the owner the criteria were narrowed |

**Recommendation:** A. Acceptance criteria are reserved, so delegated authority cannot narrow them, and A restores the owner's own text.
**Resolution:** Resolved and applied (03-02, ST-16, tasks 2.2.4, 5.4, AR-35 amended, 01 acceptance 5). Authority: AI, delegated. Confidence: High. Challenger: converged.

---
### PF-013: The object-like macro data (AR-23) is underspecified and its cost is understated 🟡 MINOR

**Dimension:** Codebase Alignment (test impact, scope vs reality), Feasibility
**Location:** 03-01 §#252; AR-23, AR-28; 07 ST-11; 99 task 1.2.4
**Codebase Evidence:**
- `c_name_integrity_impl_test.rs:2264-2301` (`should_list_no_object_like_macro_when_the_sdk_legs_define_it`) asserts the opposite invariant and fails by design.
- Doc comments that say "function-like": `codegen.rs:585-587`, `:613-614`, `:1671-1681`; `c_name_integrity_impl_test.rs:31-33`, `:2138-2147`; `candidate_fixes_impl_test.rs:537`; `docs/known-limitations.md` §7; `site/guide/known-limitations.md:193-197`.
- `HEADER_MACRO_HELP` (`codegen.rs:1673`) already reads "the target's C headers define this name as a macro", so the "widened help" changes nothing a user sees.
- A1 measured the derivation over every SDK leg: today's function-like list matches exactly. Adding object-like macros gives about 8,200 lines and 285 KB, against AR-23's approved estimate of about 7,000 lines and 150 KB. 1,882 of the names are reserved-shaped (`__x`, `_X`); P-28 rules out a reserved-shape rule, so they must be listed.
- Hosted-amiga units put the 2.0+ and optional headers after the program (`profile.rs:24-28`). A macro those headers define cannot expand a user prototype, so listing it is a false `E11101`. The function-like list already over-approximates this way (`CxFilter`, `CxSender`).
- Reserved-shaped predefines vary by GCC version (GCC 12 in the SDK image, 13 on CI, 15 on this host). An exact check that runs on whatever host legs are present fails on CI.
- The vbcc leg has no declaration scan (`aux_info: false`, `:250`), so the alias filter cannot see vbcc's `#define acosl acos`. An alias whose target is itself a function-like macro still breaks the prototype. The filter also keeps about 25 hosted-amiga varargs stubs bindable (`EasyRequest` → `__EasyRequest_va`), which `ffi` cannot declare (`spec/12-ffi-contracts.md:272`).
- The rc24 case (`:2120-2136`) checks only the missing direction.

**Options:**

| Option | Description |
|---|---|
| A | Keep AR-23 with the measured cost. Reserved-shaped names are listed (a complete list, so the exact check needs no filter) |
| B | Leave the reserved-shaped names out and document them as residue |

**Recommendation:** A.

**Owner Decision:** **A, keep AR-23** (2026-12-09, chat). Applied in 03-01 §#252, ST-11, task 1.2.4, AR-23 amended and 00-index.

**Delegated details:**
- Task 1.2.4 names the guard test it replaces and the comments it updates, and says the help text is unchanged.
- The object-like set comes from the whole unit, as the function-like list does. On `hosted-amiga`, a name that only the 2.0+ suffix defines is therefore also listed. This is the conservative over-approximation the previous plan's preflight accepted (v1.5.0-candidate-fixes PF-010). It is documented in known limitations §7 and in 01 §Compatibility, and the measured cost the owner approved stands.
- The alias filter keeps a name only when its body is one identifier the leg declares as a function, that identifier is not itself a macro, and it is not a `__*_va` stub.
- The two-way exact check runs on the pinned SDK legs only. The rc24 legs keep the missing-only check, and task 1.2.4 records that the rc24 set is a subset of the SDK set; an rc24-only name stops the task (iteration 2).

Hardening: a part-of-unit derivation (only the headers before the program) was considered and rejected. It would need a second derivation mode and make the two lists disagree.

### PF-014: The #252 keyword set misses about thirty GCC keyword spellings and puts vbcc words on host 🟡 MINOR

**Dimension:** Implicit Assumptions, Edge Cases
**Location:** 03-01 §#252 keyword list; AR-28
**Codebase Evidence:** A host prototype `extern int32_t NAME(void);` fails `cc -std=c99` for `__inline`, `__restrict`, `__typeof`, `__asm`, `__const`, `__volatile__`, `__signed__`, `__alignof`, `__alignof__`, `__attribute`, `__label__`, `__real__`, `__imag__`, `__thread`, `__int128`, `__auto_type`, `__complex__`, `__builtin_{offsetof,va_arg,va_list,types_compatible_p,choose_expr}`, `__float128`, `__bf16`, `_Float32`, `_Float64`, `_Decimal32`, `_BitInt`, `__func__`, `__FUNCTION__` and `__PRETTY_FUNCTION__`; `clc` accepts each as an `ffi` name. `is_c_keyword` (`codegen.rs:1618`) already holds the C99 words. The vbcc words (`__reg`, `__chip`, …) are keywords only in the vbcc leg, which builds hosted-amiga, so rejecting them on host would reject programs that build today.
**Resolution (delegated):** The set is `is_c_keyword`, plus the C11 `_X` words and `_Pragma`, plus GCC's C reserved-word table for the pinned GCC versions, on every profile. Task 1.2.4 probes each spelling on the pinned legs, starting from the roughly 55 spellings seen failing (iteration 2 added about 23 more). The vbcc words apply on `hosted-amiga` only. It is fixed data, not new machinery. Known limitations §7 says a newer host GCC can add words. ST-10 adds `__inline` and `__func__`, and a host control for `__reg`.

### PF-015: ST-10's host controls cannot be built and run 🟡 MINOR

**Dimension:** Testability
**Location:** 07 §Coverage Goals ("accepted programs are built … and run"); ST-10 controls
**Codebase Evidence:** `ffi c { func strlen(s: cstring): usize; }` on host is accepted, but `cc` fails with "conflicting types for 'strlen'". `AvailMem` on host cannot link.
**Resolution (delegated):** The ST-10 controls are "accepted and C written" only, as ST-10's own Expected cell already says. §Coverage Goals names the exception.

### PF-016: The WS5-021 fix misses the reachable copy sites and the unguarded `Write`, and ST-20 cannot be red first 🟡 MINOR

**Dimension:** Completeness, Testability, Security
**Location:** 03-03 §WS5-021 ("`Read`/`Write` already guard"); 03-04 §Halves; ST-20; task 3.3.1
**Codebase Evidence:**
- Nothing binds `cl_memcpy`. The reachable copies are `cl_buffer_write` and `cl_buffer_append`: host `shim_host.c:212`, `:229`; hosted-amiga `shim_hosted_amiga.c:1507`, `:1524`.
- `Write` casts a negative `int` straight to `size_t` (`shim_host.c:667-670`, `shim_hosted_amiga.c:1966-1969`). `writeBytes` passes `i32(len(buf))` (`std.io.clo:68`), which wraps negative for a slice of 2 GiB or more.
- ASan does not report a zero-length `memcpy` from NULL, so ST-20's "ASan-clean" case is green on the baseline.
**Resolution (delegated):** The `n == 0` guard goes into `cl_memcpy`, `cl_buffer_write` and `cl_buffer_append` on both shims, and both `Write` functions return -1 for `len < 0`, as `Read` does. ST-20 becomes source pins scoped to those function bodies (host and freestanding in phase 3; hosted-amiga in a phase 4 pin). "ASan-clean" is removed.

### PF-017: #105's ST-18 is fragile and the zero-size case is unspecified 🟡 MINOR

**Dimension:** Testability, Edge Cases
**Location:** 03-04 §#105; ST-18; task 4.3.1
**Codebase Evidence:**
- `cl_alloc` maps size 0 to 1 byte (`shim_host.c:74-80`, `shim_hosted_amiga.c:1369-1375`). A try-allocator that calls `malloc(0)` may return NULL for `bufferNew(0)`.
- Runtime paths select the `asan` leg (`gate.py:242-253`), and `make asan` reruns any suite that references `RDC_ASAN`. An ASan child cannot reserve its shadow memory under `ulimit -v 32768`.
- A `bufferFrom` source larger than the limit cannot be built under the same limit.
- `vamos` returns 0 from a failing `AllocMem` (amitools `ExecLibrary.py:440-443`), so ST-22 is feasible.
**Resolution (delegated):** `cl_buffer_try_new` keeps the 1-byte rule, and `bufferNew(0)` and `bufferFrom` of an empty slice return a non-null empty buffer (task 4.3.1). ST-18 is `bufferNew(67108864)` under `ulimit -v 32768` on the plain host leg, skipped under `RDC_ASAN`/`RDC_UBSAN`. `bufferFrom`'s null path gets a source pin: the null return comes before any write, and the descriptor is freed when the data allocation fails.

### PF-018: #256's clear-and-restore rule leaves four failure paths open 🟡 MINOR

**Dimension:** Edge Cases, Security
**Location:** 03-04 §#256; AR-29; ST-24
**Codebase Evidence:** `cl_dos_seek`, `cl_dos_tell`, `cl_dos_file_length` (`shim_hosted_amiga.c:668-724`). libnix `fseek` calls `__fflush` before `lseek`, and `__fflush` sets `__SERR` on a real write error.
**Problems:**
- The `ftell` before the call can itself fail.
- The restoring `fseek` can fail.
- For `cl_dos_tell`, the failing call is `ftell`, so there is no earlier position.
- A write stream's flush error is "set by the failing call", so it would be cleared and the lost write would go unreported.
**Resolution (delegated):**
- On a write-mode stream, a seek first calls `fflush`, and any error it reports stays.
- The clear-and-restore applies only to the seek's own failure.
- When the pre-seek `ftell` fails, the call returns `FALSE` without seeking.
- When the restoring `fseek` fails, the error stays and the call returns `FALSE`.
- `cl_dos_tell` only clears an error that its own failing `ftell` set.
- ST-24 pins each path.

### PF-019: Several WS5-019 item fixes are wrong, incomplete, or not defects 🟡 MINOR

**Dimension:** Codebase Alignment (stale assumptions, blast radius, redundancy)
**Location:** 03-04 §WS5-019 table; AR-22, AR-40
**Codebase Evidence and resolution (delegated) per item:**
- **c:** the shim changes only `DMAF_SETCLR | DMAF_RASTER` (`:6078-6079`). Restoring a whole DMACON snapshot would also flip disk, audio, blitter and sprite DMA that the OS changed in the meantime. Fix: read `dmaconr` before the first set. At free, after `LoadView(old_view)`, clear `DMAF_RASTER` only if this display turned it on.
- **d:** the same unordered `RectFill` is in `cl_fill` (`:2082-2089`) and `cl_window_fill` (`:2556-2565`). Fix: order the coordinates in all three fill paths (the parallel paths of the same defect). File the possibly unclipped screen `fill`/`draw` (WS5-004 evidence) as an issue.
- **e:** the menu path is already bounded (`CL_WINDOW_TEXT_MAX`, `:2129`, `:2742-2743`, `:3245-3247`). Two `Text()` paths are unbounded: `cl_window_text_draw` (`:7707-7723`) and `cl_layer_text` (`:7907-7927`). Fix: bound `cl_text_width`, `cl_window_text_draw` and `cl_layer_text`, and record the menu bound as evidence. File the `WORD` wrap of `TextLength`'s result (`:7405-7416`) as a follow-up (PF-037).
- **g:** `cl_window_retain_ui` and `cl_window_release_ui` (`:2479-2528`) already defer a window's close until its UI handles are gone. A close that removes the AppWindow would make the later drop call `RemoveAppWindow` on a freed object. Fix: the AppWindow retains its window and releases it on removal, so the window really closes only after `RemoveAppWindow` (AR-22's "removed before the window closes"). Pin that the drop releases the window after removal.
- **i:** with the split fixed, `cl_asl_path` (`optional_ui.c:487-494`) would return `CNEXT:/asl.txt`. Fix: join as `AddPart` does (no `/` after `:` or `/`), and update the doc line (`std.amiga.asl.clo:41`). The A600 addons assertion (`a600-addons-smoke.sh:273`, today a substring match) becomes an exact comparison with `CNEXT:asl.txt`, so an existing gate proves it (AR-41; iteration 2).
- **n:** the reference is `compiler/runtime/shim_hosted_amiga_optional.c:1342`, and there is no `DTM_DRAW` call anywhere. Closed with evidence.
- **p:** the GCC inline declares `d0` clobbered and ignores the return value, and the vbcc stub ABI is the same. Not a defect: closed with evidence under AR-8, with no edit.

### PF-020: The #107 fix would add a link stub the shim deliberately avoids, and the size test would not notice 🟡 MINOR

**Dimension:** Codebase Alignment (convention), Testability
**Location:** 03-04 §#107; AR-30
**Codebase Evidence:** The shim avoids extern amiga.lib references because each one links an archive member into every program (`shim_hosted_amiga.c:63-76`). `runtime_size_spec_test.rs:247-265` pins hello's links, but `BeginIO` is not on its list. The shim comment at `:7047` gives the wrong `ADIOF_PERVOL`/`ADIOF_NOWAIT` values (NDK `devices/audio.h:31-36`: `1<<4`, `1<<6`) and says `SendIO` keeps `ADIOF_PERVOL`, which `exec.doc` contradicts.
**Resolution (delegated):** Under GCC, the shim calls the device's `BEGINIO` vector inline (`cl_begin_io`, the `CL_DOS_CALL` pattern). The vbcc leg keeps the amiga.lib stub. `BeginIO` joins hello's no-link list in an impl pin, and the comment is corrected.

### PF-021: The golden recapture needs new crop geometry, the site screenshots, and doc updates 🟡 MINOR

**Dimension:** Completeness, Testability
**Location:** 03-04 row b; AR-20; task 4.2.5; 00-index Related Files
**Codebase Evidence:**
- The goldens are fixed host-window crops: `408x438+418+102` (`a500-boing-smoke.sh:187`, `a500-text-smoke.sh:181`) and `414x410+418+98` (`a500-assets-smoke.sh:186`). They frame today's offset display, and none of the three scripts has a `CAPTURE_GOLDEN` mode.
- The site uses `site/public/screenshots/a500-{boing,assets,text}.webp`, at the same sizes as the goldens.
- `std.amiga.video.clo:289-293` and the shim comment at `:6002` describe the old offset as intended.
**Resolution (delegated):** Task 4.2.5 re-derives the crop geometry from a kept `screen.png`, updates the three scripts, recaptures the six goldens in `docs/amiga-sdk/` and the three webp images, and corrects the two comments. The amiga-platform reviewer views the new images (AR-20).

### PF-022: The task verify commands miss suites the phases change, and the tests that must change are not named 🟡 MINOR

**Dimension:** Dependency, Testability, Codebase Alignment (test impact)
**Location:** 99 Task verify lines (phases 1, 3, 4) and "Task verify evidence"; tasks 3.2.1, 4.2.x
**Codebase Evidence:**
- `b1_g0_completion_impl_test` gets its first case only in 1.3.1, so phase 1's task verify fails with "no test target" until then.
- Phase 1 changes the list that `candidate_fixes_{spec,impl}_test` guard.
- `c_names.txt` lists shim symbols, and `c_name_integrity_impl_test.rs:828-850` fails on a new file-scope name that is not listed (for example `cl_buffer_try_new`).
- Pins phases 3 and 4 change: `amiga_fault_cleanup_impl_test.rs:678`, `:1380-1388`, `:1408-1422`; `amiga_crash_safety_impl_test.rs:233-245`; `amiga_workbench_impl_test.rs:397`, `:409-423`, `:792`; `amiga_protocol_impl_test.rs:213`, `:575-600`; `amiga_optional_impl_test.rs:187`, `:695`.
**Resolution (delegated):** Task 1.1.1 creates the impl suite file. Phase 1's verify adds both `candidate_fixes` suites. Tasks 3.2.1 and 4.2.x name the `c_names.txt` (and, after phase 1, `c_macros.txt`) edits. Phase 3's verify adds `c_name_integrity_impl_test`, and phase 4's adds it plus the `amiga_*_impl_test` suites above. Each pin changes only as an intended change.

### PF-023: ST-15 would read a `plans/` file from a Rust test and checks only text 🟡 MINOR

**Dimension:** Testability, Convention
**Location:** 07 ST-15; Test Categories; task 2.1.1
**Codebase Evidence:** AGENTS.md: never reference `plans/` in source code. A runner already exists: `probes/WS1/probe.py <dir> --clc … --only 050 --contrast` (`:226-235`).
**Resolution (delegated):** ST-15 is a task-level run of `probe.py` in task 2.2.3, inside the container, recorded as evidence. The contrast must reach the C build and fail there, not with `E11101`. It is removed from the impl suite.

### PF-024: Phase 5 runs its gate before its review, and the review dispatch does not follow AGENTS.md 🟡 MINOR

**Dimension:** Ordering, Consistency (convention)
**Location:** 99 tasks 1.3.3, 2.3.2, 5.1-5.3; 00-index §Specialist Agents
**Codebase Evidence:**
- AGENTS.md §CodeOps dispatch: codegen or symbol-name changes need the correctness reviewer, the memory-safety auditor and the emission-integrity auditor. Language-rule changes add `semantics-reviewer` to the first two.
- Phase 1 (`codegen.rs` check) and phase 2 (the `own/` route) leave out the memory-safety auditor.
- 5.1 runs the gate before 5.2's review and fixes, so a fix made in 5.2 is never gated.
- 5.2 asks for ST-29 without the emission-integrity auditor, which runs it.
- The phase 4 gate selects `asan` as well as `verify`.
- The owner's host rule allows at most two reviewers at once when the load is high.
**Resolution (delegated):**
- Phase 1 review: correctness, memory-safety, emission-integrity and semantics.
- Phase 2 review: the same four.
- Phase 5 order: whole-diff review plus ST-29 (by the emission-integrity auditor), then fixes, then the single close-out gate, then docs and issues.
- Reviewers run in waves of two when the load is 10 or higher.
- The phase 4 gate line says "selects `asan` and `verify`".

### PF-025: ST-29 cannot be run mechanically as written 🟡 MINOR

**Dimension:** Testability
**Location:** 07 ST-29
**Codebase Evidence:**
- Every unit embeds the shim text.
- #105 rewrites the emitted `cl_std_mem_*` bodies and their `ffi` prototypes in nine programs (`buffer-container`, `file-copier`, `imageviewer`, `first-light`, `boing-showcase`, `hello-intro`, `prism`, `optional-rtg`, `chip-io`).
- `c_names.txt` additions can respell a user local.
- #126 programs are rejected on the base, so the "#126 route's own shape" clause never applies.
**Resolution (delegated):**
1. Emit each program with the base and head compilers for each profile.
2. Remove each tree's embedded shim bytes.
3. Treat any difference outside `cl_std_*` definitions and the stdlib `ffi` prototypes they reach as a finding.

The #126 clause is dropped, and the dot and free forms' C identity becomes an impl test (PF-007). A respelled local is a finding unless the review accepts it as an intended `c_names.txt` consequence.

### PF-026: The spec and doc corrections stop short of the rows that say the same thing 🟡 MINOR

**Dimension:** Completeness, Consistency
**Location:** 03-03 §Spec text; AR-21; 03-04 rows f, g; task 4.3.2
**Codebase Evidence:**
- `spec/appendix-stdlib.md:89-92` spells `box: borrow Box<T>`, with the mode after the colon. The grammar puts it first (`spec/grammar.ebnf.md:86`), and the plan's line reference should be :89-92.
- `spec/appendix-stdlib.md:919`/`:923` hold the ASL save text.
- `spec/appendix-amiga.md:27` says "Kickstart 2.0+ Workbench surface" for modules opened at V37 (`shim_hosted_amiga_20.c:17`, `:101`, `:365`, `:453`).
- The gadtools, asl, regions and commodities module headers say "Kickstart 2.0+".
- Known limitations has no AppWindow statement; it lives in `spec/appendix-stdlib.md:652`, `:664` and `std.amiga.workbench.clo:13-14`.
**Recommendation:** extend AR-21's spec ruling to the three rows that state the same facts.

**Owner Decision:** **all three approved** (2026-12-09, chat): the `borrow box: Box<T>` rows, `appendix-amiga.md:27` (2.04, V37), and the appendix-stdlib ASL rows (:919, :923, following PF-005). Applied in 03-03, ST-21, task 3.2.2, and AR-21 amended.

**Delegated:** the stdlib module headers (gadtools, asl, regions, commodities) say "Kickstart 2.04+" (03-04), and the AppWindow text is updated in the module doc only (03-04 g). The spec rows `appendix-stdlib.md:652`, `:664` stay unchanged: they remain true, and no ruling covers them (iteration 2).

### PF-027: The CHANGELOG **Breaking:** list misses parity rejections that build today 🟡 MINOR

**Dimension:** Consistency, Completeness
**Location:** 01 §Technical Requirements (Compatibility); task 1.3.2
**Codebase Evidence:** Probes on `develop`, all compiled with `cc -std=c99 -Wall -Werror`:
- `let n = Color.blue + 1;` with `Color` imported builds and prints `3`.
- `if (Color.blue)`, `!Color.blue`, `-Color.blue` and `Color.red < Color.blue` build too (PF-001).
- #246's form builds and compares the wrapped value (`known-limitations.md:399`).
**Resolution (delegated):** 01 §Compatibility and task 1.3.2 list as **Breaking:** every #258 parity rejection of a program that builds today (conversions, labels, operators, conditions, and the PF-001 sites), plus #246.

### PF-028: The `vamos` cases skip `hosted-amiga-13` 🟡 MINOR

**Dimension:** Testability
**Location:** 07 ST-22, ST-23
**Codebase Evidence:** AR-19 and AR-33 name `hosted-amiga-13`, which already runs under `vamos` in `run-fault-amiga`.
**Resolution (delegated):** ST-22 and ST-23 run on both Amiga profiles.

### PF-029: A `panic` dot call would add new accepted spellings that build invalid C 🟡 MINOR

**Dimension:** Edge Cases
**Location:** 03-02 §#126; task 2.3.1
**Codebase Evidence:** `panic(3)`, `panic(true)` and `panic(1.5)` are accepted today, and the C fails (`cl_panic` receives an integer or a double). Sema checks `panic`'s argument only generically (`sema/expr.rs:2173-2176`).
**Resolution (delegated):** `m.panic()` is routed only for `str`, `static str` and `String` receivers, and other receivers keep `E10212`. The free-form defect is filed under the standing permission.

---

### PF-030: ST-8 covers one of #249's two shapes 🔵 OBSERVATION
The issue also names a struct global `lib` that has no `Color` field. **Resolution (delegated):** ST-8 adds that shape. The fix dedupes from a mark taken before `sema/call.rs:301`, as `items.rs:335-339` does.

### PF-031: "`lib.Box` re-exported" cannot occur 🔵 OBSERVATION
Clorraine has no re-export (`export { Box };` → `E20000`). **Resolution (delegated):** the case is dropped from 03-01 §#248.

### PF-032: #257 maps two scripts to `verify` 🔵 OBSERVATION
`drop-helpers.sh` and `bench-shape.sh` could become cheaper legs, but the issue's Expected asks for `verify`. **Resolution:** keep as planned (strict scope). No change.

### PF-033: The phase tasks do not name every known-limitations surface 🔵 OBSERVATION
**Resolution (delegated):** Each phase's known-limitations task names `site/guide/known-limitations.md`, and the relevant sections: §7 macro text, §8 rows, §16 Ctrl-C and the interrupt-fault `delayTicks` bullet.

### PF-034: Source pins must be scoped to one function body 🔵 OBSERVATION
`EndUpdate(layer->layer, FALSE)` already appears at `:7800`, so a file-wide pin is green on the baseline. **Resolution (delegated):** ST-20 and ST-24-ST-27 use the existing `shim_function()`/`body()` helpers.

### PF-035: ST-28 does not name its machine or how the tone is measured 🔵 OBSERVATION
**Resolution (delegated):** Task 4.1.1 records the machine (A1200/KS3.1, as #107) and the method: OpenAL's wave writer, with the dominant frequency measured near 440 Hz.

### PF-036: Index references 🔵 OBSERVATION
The Specialist Agents table cites AR-11 for `amiga-platform-reviewer` (AR-11 is about phases and gates), and the 03-04 index row leaves out the WS5-021 hosted-amiga half. **Resolution (delegated):** cite AGENTS.md's dispatch rule, and add WS5-021.

### PF-037: `TextLength`'s result can still wrap 🔵 OBSERVATION
`cl_text_width` returns a `WORD` result as `LONG` (`:7405-7416`), so a long string's width wraps negative. This is outside item e (input lengths). **Resolution (delegated):** file it as a follow-up (AR-39).

---

### Iteration 2 evidence

An independent verifier (a fresh generic agent with the preflight-auditor packet) checked every resolution against the plan files.
- **Result:** 33 resolutions in place and 4 partly in place (PF-016, PF-019, PF-024, PF-033).
- **Rescan:** it raised 15 items. Each one shares the root cause of an existing finding, so each reopened that `PF-NNN`; no new root cause was found. All are fixed:

- **PF-026 (reopened, 🟠):** 03-04 g had edited the AppWindow spec rows (`appendix-stdlib.md:652`, `:664`), which no ruling covers. Those rows now stay unchanged (they remain true), and only `std.amiga.workbench.clo:13-14` changes. Row j's doc is named as `std.amiga.arexx.clo`.
- **PF-019 (reopened):** `a600-addons-smoke.sh:273` is a substring match (`grep -aq 'asl.txt'`) that also passes for `CNEXT:/asl.txt`. Task 4.2.4 makes it an exact comparison, and 4.1.2 records today's path.
- **PF-002 (reopened):** a conditional-of-members binding (`let q = ok ? Color.green : Color.blue;` then `$"{q}"`) emits `cl_text_unknown`. The binding rule now covers any initializer the lookup judges as the enum, and array-literal bindings join the residue (03-01, R1, ST-3, 1.3.2, AR-25).
- **PF-014 (reopened):** about 23 more GCC spellings were seen failing (`__complex`, `_Float16`, `__builtin_shuffle`, …). The set now comes from GCC's reserved-word table for the pinned versions, with each spelling probed in task 1.2.4, and a newer host GCC is documented.
- **PF-013 (reopened):** the rc24 rule is now stated: missing-only, plus a recorded check that the rc24 set is a subset of the SDK set; an rc24-only name stops the task.
- **PF-004 (reopened):** the breakable audio site is named: `audioStop`'s finish variant, with the drop keeping the plain one; `audioPlay` and `audioControl` never block. `delayTicks` now has its rules stated: slices of at most 10 ticks, the remainder last, `cl_check_break()` and `cl_irq_check_fault()` after each slice, `delayTicks(0)` without `Delay`. The new interrupt-fault bullet text is given. ST-25 pins all of it.
- **PF-016 (reopened):** the freestanding `_start` is defined only in the m68k, x86-64 Linux and AArch64 Linux branches, never in the generic `#else` branch (today it is unconditional, `shim_freestanding.c:331-334`). ST-20 gets an Amiga half, written in 4.1.1.
- **PF-024 (reopened):** the emission-integrity auditor joins the phase 3 and 4 reviews, because of the `c_names.txt`/`c_macros.txt` changes. Phase 5 now runs its docs task before the single gate (5.1 review, 5.2 docs, 5.3 gate), and 01's acceptance line says `asan` and `verify`.
- **PF-027 (reopened):** a `hosted-amiga` `ffi` name that only the suffix defines builds today, so it joins the **Breaking:** list (01, 1.3.2).
- **PF-015 (reopened):** three more controls are listed: ST-3's qualified label, ST-12's `n.panic()` and ST-18's `bufferNew(0)`.
- **Nits:**
  - PF-007: `lower_dot_receiver` with receiver ordering at `own/call.rs:405-412`; `call_operand_pins` (`own/sequencing.rs:401-431`) for a qualified receiver; the `for`-step and void-lambda positions.
  - PF-022: `c_macros.txt` for a new shim macro; `amiga_video_impl_test` and `amiga_exec_impl_test` in phase 4's verify; `amiga_optional_impl_test.rs:187` dropped from the changing pins.
  - PF-034: the helpers are per file.
  - PF-005: f's save mode is not proven on a target.
  - PF-006: the `std.amiga.layers.clo:87` doc line, and the `:1357` check in task 5.1.
  - PF-033: task 2.3.2 names both known-limitations pages.
  - PF-014 and PF-019: the register's AR-28 and AR-40 amendments carry the help and item-f clauses.

### Iteration 3 (bounded)

The lead re-read every iteration-2 edit in place.
- A grep for the stale phrases (`run by 5.2`, `selects verify once)`, `named at its item`, `existing #if guard`, `stays under its guard`, `user-visible waits only`, `checks the exact`, `prefix`, `before the program`) finds none.
- 99 holds 40 tasks (10/9/6/10/5), and every ST-1..ST-30 has a task that writes or runs it and one that makes it green.
- No 🔴 or 🟠 remains.

### Adversarial checklist

1. **An assumption I might be confirming:** that the plan's "smallest viable" framing is right. The reviewers pushed the other way, and the owner chose the larger fixes for #126 and #127 in full knowledge of the pre-gate rule.
2. **External standards:** the AmigaOS claims rest on the NDK 3.2 headers and autodocs in `build/distribution/reference-20261117` (`asl.h`, `asl.doc`, `audio.h`, `dos.doc`, `exec.doc`), cited by line, not on memory. Narrator's request size is still to be checked against `devices/narrator.h` during the task.
3. **What an expert might flag:** the judgment-only binding type (PF-002) is a second type notion inside sema. Its reopen trigger (any binding site that needs the recorded type, or any emission change) is recorded in P-25a, and ST-29 audits emission.
4. **Not proven on a target:** several Amiga fixes are proven by source pins only (AR-41), so the known-limitations notes carry "not proven on a target". A human Amiga expert's look at the WS5-019 g (AppWindow retain) and j (ARexx reply) designs is recommended, alongside the amiga-platform reviewer.

**Effort:** high, as recommended for this skill; no `--auto-effort` level was active.
