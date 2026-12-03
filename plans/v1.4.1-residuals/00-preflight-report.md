# Preflight Report: T-08 Phase B (v1.4.1 residuals)

> **Status**: ✅ PREFLIGHT PASSED — all 19 findings resolved (2 iterations)
> **Audit target**: `plans/v1.4.1-residuals/99-execution-plan.md` and `00-ambiguity-register.md`
> **Context documents**: #205 and the eight issues, `AGENTS.md`, `spec/`, both known-limitations files, `compiler/src/**`, `compiler/tests/**`, `compiler/runtime/*.c`, the A500 fault-cleanup and A600 add-ons gate scripts, `examples/robustness/protocol/blit-race.clo`, `examples/amiga/optional-intuition.clo`, the Phase A plan and suite
> **Baseline**: Phase A head `e95fe03f` on `release-1.4.1`
> **Independence**: uniform-effort (same model, separate contexts: five cluster auditors). ⚠️ SAME-SESSION REVIEW: the plan was written in this session; consider a fresh-session review for independence.
> **Mode**: normal (no `--auto-design`); strict scope. Every 🟠 ruling is the owner's.
> **Last Updated**: 2026-12-03

## Codebase context summary

The plan touches the parser (`parse/types.rs`, `parse/mod.rs`: the split-`>>` guards #185 added and the speculation and nesting machinery), sema (`sema/expr.rs` `check_int`, `sema/ops.rs` `adapt_literal`/`binary_result`, `sema/mod.rs` `callee_type`, `sema/call.rs`), the per-instance audit (`own/instance_check.rs` opaque conversions), and two hosted-Amiga shims (`shim_hosted_amiga.c` layer helpers, `shim_hosted_amiga_optional_ui.c` `cl_gt_add`). Auditors reproduced every compiler claim with the baseline `clc`. A scratch build that rejects every `bool`/integer `==` passed `cargo test --workspace`, and no in-tree `.clo` file compares a `bool` with an integer, so AR-3 has no in-tree fallout.

## Findings (merged from the five clusters; PA ids in brackets)

| PF | Sev | Area | Finding | Resolution |
|---|---|---|---|---|
| PF-001 | 🟠 | #163 | The `E10200` for `u8` + `300` is the return conversion of `x + lit`, which is typed `i32` (`ops.rs:406–410`); recording the literal alone cannot meet #163's expectations, and `return x + 3` is rejected for every non-`i32` instance (c1 PA-001, c2 PA-001, c4 PA-001) | Owner: type `T op literal` as `T`, per spec 04 §5 → AR-17; controls added |
| PF-002 | 🟠 | #163 | The audit rejects an integer literal at any non-integer destination, so float, enum, and `raw` instances would change (c1 PA-002, c2 PA-002, c4 PA-002) | Owner: judge integer instances and `bool` `==`/`!=` only → AR-18; controls added |
| PF-003 | 🟠 | #143 | The A600 crop cannot fail before the fix: gadgets at x=8 put the label under the border; the current unfixed capture is clean (c5 PA-001, c4 PA-008, c3 PA-003, c1 PA-004) | Owner: move the text and string gadgets to x=48, pin the crop, run red first → AR-19 |
| PF-004 | 🟡 | #141/#143 tests | Source-shape pins are internals; they belong in `amiga_protocol_impl_test.rs` (c5 PA-002) | Owner: move → AR-20 |
| PF-005 | 🟡 | Reviews | `AGENTS.md` adds the memory-safety auditor for language-rule changes (c3 note) | Owner: add, plus emission-integrity for AR-17 → AR-21 |
| PF-006 | 🟡 | #141 | Needles unnamed; second `DeleteLayer` on `cl_layer_new`'s failure path (`:7357`); `cl_layer_move` returns `MoveLayer` directly; a forward search could match a later `WaitBlit` (c5 PA-003, c1 PA-003, c2 PA-005, c4 PA-007) | Applied to T-08B.9 |
| PF-007 | 🟡 | #141 gate | No geometry, predicate, or expected line for `blit-race` (c5 PA-004) | Applied: 160×128 layer, the four operations, the new line |
| PF-008 | 🟡 | #160 | Exact counts and the control's shape unstated; the scan ignored `(`/`[` and `>>` past depth zero; a 70-element list shape untested (c5 PA-005, c1 PA-006, c4 PA-003, c2 PA-006) | Applied to T-08B.2, including scan stop rules and unit-test inputs |
| PF-009 | 🟡 | #169 | No `,` controls (c5 PA-006) | Applied: two controls |
| PF-010 | 🟡 | #166 | Dropping the `bool` clear in `adapt_literal` would double-report (c2 PA-003); the generic non-literal pairing stays (c4 PA-006) | Applied: keep the clear; filed #208, then added to the batch by the owner (AR-23, T-08B.6) |
| PF-011 | 🟡 | #164 | Fix location is `callee_type` in `sema/mod.rs:1531`; guard by `!name_is_value`; a type parameter as a value stays (c2 PA-004, c4 PA-004, c4 PA-005) | Applied to T-08B.7; filed #207, then added to the batch by the owner (AR-22, T-08B.8) |
| PF-012 | 🟡 | Docs | `std.amiga.layers` comment, `registry.tsv` SDK-TXT-004, `blit-race` header, `AGENTS.md`/`Makefile` gate text (c3 PA-001) | Applied to T-08B.9 and T-08B.10 |
| PF-013 | 🟡 | Hand-off | Phase A's T-08.12/T-08.15 list only Phase A; #205 gate correction not recorded; roadmap row only at hand-off (c3 PA-002, PA-004, PA-005, c1 PA-005) | Applied to T-08B.1 and T-08B.12 |
| PF-014 | 🟡 | Analysis | `offsetof` reports `E10219`, not `E20000`; #141 range is `7324–7460` (c2 PA-004) | Applied |

## Iteration 1 verdict

❌ BLOCKED until the owner ruled on PF-001–PF-005; the rulings were given on 2026-12-03 and every resolution above is applied to the plan and register.

**Scope change after iteration 1 (owner, 2026-12-03):** #207 and #208 added over #205's cap (AR-22, AR-23); new tasks T-08B.6 (#208) and T-08B.8 (#207); later tasks renumbered (the plan now has 12 tasks).

## Iteration 2

Verified PF-001–PF-014 applied (each mapped to its plan and register line); checked the consequences of AR-17–AR-23 against the code (the #160 scan rules match the cases; the A600 move to x=48 fits the 320×200 window and leaves the integer crop; the 160×128 blit-race layer stays inside the bounds checks; the #207/#208 tasks are feasible); a brief re-scan of all 13 dimensions found nothing beyond:

| PF | Sev | Area | Finding | Resolution |
|---|---|---|---|---|
| PF-015 | 🟠 | #163 / AR-17 | Typing `T op literal` as `T` changes run-time values of accepted generic programs: a `T = f64` instance stops truncating (`4` → `4.5`, a silent bug), and a `T = u8` instance wraps (`258` → `2`); no case pinned either (it2 PA-001) | Owner: pin both and announce them → AR-24; float truncation filed as #209, fixed by this batch |
| PF-016 | 🟡 | #141 gate | A layer moved over the full pen-1 fill copies 1-bits onto 1-bits, so the checks could never fail (it2 PA-002) | Applied: clear the bitmap and fill only the new layer first |
| PF-017 | 🟡 | #207 | `T.v` goes through `check_qualified`, not `check_name`; callable-bound `F` as a value had no case (it2 PA-003) | Owner: cover both (AR-22 widened) |
| PF-018 | 🟡 | #208 | An opaque member read `c.v == b` is typed `unknown`, so the rule misses it; `w.v == b` and an `f64` control had no case (it2 PA-004) | Owner: add the cases; file `c.v == b` as #210 |
| PF-019 | 🟡 | Consistency | Titles, coverage text, and AR-21 counts still said eight or six issues; no Analysis rows for #207/#208 (it2 PA-005) | Applied |

## Final verdict

✅ **PREFLIGHT PASSED — all 19 findings resolved** (4 🟠 by owner ruling, 15 🟡 applied; 0 accepted as notes). Two iterations; iteration 2 found one 🟠 (PF-015), resolved by the owner's ruling AR-24, whose edits are wording, cases, and controls in the plan with no new mechanism, so no third iteration is needed. Same-session review (see the header): the independent post-phase reviews at T-08B.11 (correctness, memory-safety, semantics, emission-integrity, amiga-platform) are the remaining independence check.
