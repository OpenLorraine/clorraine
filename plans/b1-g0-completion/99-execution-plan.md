# Execution Plan: B1 + G0 Completion

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-09
> **Progress**: 0/40 tasks (0%)
> **CodeOps Artifact Schema**: 1

## Overview

Implement the remaining in-control B1 and G0 items (01 R1–R10) in five phases (AR-11, AR-37).

**🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
| ----- | ----- | ----- |
| 1 | G0 checker gaps (#258, #244, #246, #247, #248, #249, #250, #252) | 10 |
| 2 | B1 fixes and tooling (#126, #127, #257, #251, #39, WS0-001) | 9 |
| 3 | Runtime and spec, host and freestanding (WS5-021, WS6-003, spec rows) | 6 |
| 4 | Amiga shims (#105, #256, WS6-003, WS5-021, WS5-020, WS5-015, WS5-019, #107) | 10 |
| 5 | Close-out | 5 |

**Total: 40 tasks across 5 phases**

> **⚠️ EXECUTION RULE:** the task checkboxes below are the single source of truth. On
> implementation mark `[~]` with a timestamp; on verify pass promote to `[x]`; update the Progress
> header and Last Updated after every task; on a blocker mark `[!]` with `Blocked: <reason>`.
> Timestamps come from `date '+%Y-%m-%d %H:%M'`.

---

## Phase 1: G0 checker gaps

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: high — checker rules across sema, the instance audit, and the codegen-stage ffi check; parity with existing twins

### Step 1.1: Specification tests
**Reference**: 03-01 · AR-3, AR-4, AR-16, AR-17, AR-23, AR-25..AR-28, AR-36, AR-42
- [ ] 1.1.1 Write ST-1..ST-10 in `compiler/tests/b1_g0_completion_spec_test.rs` and ST-11 in `compiler/tests/c_name_integrity_impl_test.rs`
- [ ] 1.1.2 Run them on the phase baseline — red except the controls (07 §Coverage Goals); record the observed outputs

### Step 1.2: Implementation
- [ ] 1.2.1 #258 judgment route and the qualified label fold — `sema/expr.rs`, `sema/stmt.rs`, `sema/ops.rs`, `consts/` (03-01 §#258)
- [ ] 1.2.2 #244, #248, #249 — `sema/expr.rs`, `sema/call.rs` (03-01)
- [ ] 1.2.3 #246, #247, #250 — `sema/ops.rs`, `sema/stmt.rs`, `own/instance_check.rs` (03-01)
- [ ] 1.2.4 #252: object-like macros in `c_macros.txt` (derived by the integrity suite, alias filter, exact match), the keyword set, help texts, binary search — `codegen.rs`, `codegen/c_macros.txt`, `c_name_integrity_impl_test.rs` (03-01 §#252)
- [ ] 1.2.5 ST-1..ST-11 green; the workspace suites stay green

### Step 1.3: Implementation tests & hardening
- [ ] 1.3.1 Impl cases: aliases (`import { Color as C }`), a local shadowing the head, generic instances, once-per-site, `fopen`-style alias macros stay bindable — `compiler/tests/b1_g0_completion_impl_test.rs`
- [ ] 1.3.2 Known limitations (rows removed or narrowed; #258 residue; #252 typedef/object names); CHANGELOG ("now rejected"; **Breaking:** for the #258 parity rejections of programs that build today); file the AR-39 follow-ups
- [ ] 1.3.3 Phase review: correctness + semantics reviewer + emission-integrity auditor (ST-29 over the phase); fixes for critical/major findings

**Task verify**: `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test --test b1_g0_completion_impl_test --test c_name_integrity_impl_test"`
**Task verify evidence**: the two new suites are created by 1.1.1; `c_name_integrity_impl_test` runs 25 tests today (2026-12-09)
**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 2: B1 fixes and tooling

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: high — an approved `own/` route for intrinsic dot calls plus small tooling edits

### Step 2.1: Specification tests
**Reference**: 03-02 · AR-18, AR-34, AR-35, AR-38
- [ ] 2.1.1 Write ST-12, ST-13 in the spec suite; ST-14 in `tools/gate/tests/test_gate.py`; ST-15 in the impl suite
- [ ] 2.1.2 Run them on the phase baseline — red except the controls; record

### Step 2.2: Implementation
- [ ] 2.2.1 #126 sema dot-call resolution and the `own/` route to the existing lowering — `sema/call.rs`, `sema/expr.rs`, `own/statements.rs`, `own/lower.rs` (03-02)
- [ ] 2.2.2 #127 — `own/` use tracking (03-02)
- [ ] 2.2.3 #257 rules and `HOST_TOOLS`; #251 probe seed; ST-12..ST-15 green — `tools/gate/`, `plans/independent-assessment/probes/WS1/050-ffi-all-modules.expected`
- [ ] 2.2.4 #39 credits page, sidebar, footer, licensing link; `make site-check` (ST-16) — `site/` (03-02)
- [ ] 2.2.5 WS0-001: `make bench-flags` recorded (ST-17)

### Step 2.3: Implementation tests & hardening
- [ ] 2.3.1 Impl cases: `assert` with a non-bool receiver reports as `assert(x, m)` does; `panic` on a `String`; nested and generic receivers; a local used in both indexes — impl suite
- [ ] 2.3.2 Known limitations; CHANGELOG; phase review: correctness + semantics + emission-integrity (the #126 route); fixes

**Task verify**: `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test --test b1_g0_completion_impl_test"` and `make gate-test`
**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 3: Runtime and spec (host, freestanding)

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: medium — local shim edits and owner-ruled spec text

### Step 3.1: Specification tests
**Reference**: 03-03 · AR-6, AR-21, AR-33
- [ ] 3.1.1 Write ST-19 in the spec suite; ST-20, ST-21 in the impl suite
- [ ] 3.1.2 Run them on the phase baseline — red; record

### Step 3.2: Implementation
- [ ] 3.2.1 WS6-003 host `cl_text_f64`; WS5-021 host `cl_memcpy` guards, freestanding `memmove`, generic `_start` — `shim_host.c`, `shim_freestanding.c` (03-03)
- [ ] 3.2.2 Spec rows (AR-6, AR-21): `spec/04-expressions.md`, `spec/appendix-stdlib.md`, `spec/appendix-amiga.md`; `./spec/check.sh`; ST-19..ST-21 green

### Step 3.3: Implementation tests & hardening
- [ ] 3.3.1 Impl cases: `f32` non-finite values; a NaN with a payload; a zero-length copy from a slice of an empty buffer under ASan
- [ ] 3.3.2 Known limitations; CHANGELOG; phase review: correctness + memory-safety auditor; fixes

**Task verify**: `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test --test b1_g0_completion_impl_test"` and `./spec/check.sh`
**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 4: Amiga shims

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: high — Kickstart 1.3–3.1 protocols, FS-UAE goldens, and the break path

### Step 4.1: Specification tests
**Reference**: 03-04 · AR-7, AR-9, AR-12, AR-15, AR-19..AR-22, AR-29..AR-32, AR-40, AR-41
- [ ] 4.1.1 Write ST-18 in the spec suite; ST-22..ST-27 in the impl suite; run #107's probe on the baseline and record the recording (ST-28 red)
- [ ] 4.1.2 Run them on the phase baseline — red; record

### Step 4.2: Implementation
- [ ] 4.2.1 #105 (both shims, `std.mem`); WS6-003 and WS5-021 hosted-amiga halves — `shim_host.c`, `shim_hosted_amiga.c`, `stdlib/std.mem.clo` (03-04)
- [ ] 4.2.2 #256 seek/tell/length — `shim_hosted_amiga.c`, `stdlib/std.amiga.dos.clo` (03-04)
- [ ] 4.2.3 WS5-020 `***Break` extension; WS5-015 broker activation — the shims, `std.amiga.exec` docs (03-04)
- [ ] 4.2.4 WS5-019 a, c–g, i, j, m, o, p; n closed with evidence (03-04 table)
- [ ] 4.2.5 WS5-019 b `openDisplay` and the Boing, image viewer, scroller golden recapture (AR-9, AR-20)
- [ ] 4.2.6 #107 per AR-30; ST-28 recorded; ST-18, ST-22..ST-28 green

### Step 4.3: Implementation tests & hardening
- [ ] 4.3.1 Impl cases: a seek error after an earlier read error keeps `-1`; `bufferFrom` of an empty slice; the break helpers' coverage list
- [ ] 4.3.2 Known limitations (§16 break coverage, DMACON, AppWindow, #256, the "not proven on a target" notes per AR-41); CHANGELOG (the visible `openDisplay` change); phase review: correctness + memory-safety + amiga-platform reviewer; fixes

**Task verify**: `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test --test b1_g0_completion_impl_test --test runtime_size_spec_test"`
**Verify (gate)**: `make gate BASE=<phase baseline tree>` (selects `verify`)

---

## Phase 5: Close-out

> **Phase baseline tree**: _(recorded by the exec-plan skill)_
> **Reasoning**: medium — whole-plan gate and bookkeeping

- [ ] 5.1 Close-out gate: preview `make gate BASE=<plan baseline> DRY=1`, then run it once (ST-30)
- [ ] 5.2 Whole-diff review (correctness + semantics + amiga-platform); ST-29 base/head emission diff; fixes for critical/major findings
- [ ] 5.3 Known limitations re-evaluated (docs and site); CHANGELOG reconciled with the commits; release index and roadmap updated
- [ ] 5.4 Ask the owner once, then close the fixed issues with their commits, tick the #92/#93/#88 items, close finished trackers; board cards to Done (AR-13)
- [ ] 5.5 Release decision point for the owner (AR header: release decided after this cycle)

**Verify (gate)**: `make gate BASE=<plan baseline>` (selects `verify` once)

---

## Dependencies

```
Phase 1 → Phase 2 → Phase 3 → Phase 4 → Phase 5
```

Phase 1 lands #252 before phase 2 re-checks #251's seed; phase 3 keeps every hosted-amiga edit
for phase 4 so `verify` runs at phase 4 and close-out only (AR-37).

## Success Criteria

1. ✅ ST-1..ST-30 pass, each seen failing first except the named controls
2. ✅ `make gate` per phase; one close-out `make gate`
3. ✅ No warnings; no dead code
4. ✅ Known limitations, CHANGELOG, spec rows, release index, roadmap updated
5. ✅ Reviews with no open critical or major finding
6. ✅ Fixed issues closed after the owner's confirmation; follow-ups filed
