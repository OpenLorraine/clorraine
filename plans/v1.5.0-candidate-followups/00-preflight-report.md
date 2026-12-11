# Preflight Report: v1.5.0 Candidate follow-ups

> **Audit target**: `plans/v1.5.0-candidate-followups/` (all plan documents), iteration 1 at commit `9866d1ee`
> **Context documents**: AGENTS.md, `plans/v1.5.0-candidate-closeout/`, `plans/v1.5.0-release/00-index.md`, `spec/`, `compiler/src/own/`, `compiler/runtime/`, `compiler/tests/`, `tools/gate/gate.py`
> **Mode**: `--auto-design` (root `followups-2026-12-11-c13e9b7b`); strict scope; fixes authorized by the owner's request to preflight and then execute the plan
> **Independence**: ⚠️ SAME-SESSION AUTHOR — mitigated by two fresh-context auditors (clusters: soundness+grounding, dimensions 1–5 and 13; delivery+risk+fit, 6–12) with uniform effort
> **Effort**: high requested → application unknown (no host disclosure)
> **Status**: ✅ PASS — iterations 1–3 complete; every finding resolved; iteration 3's fixes verified against baseline probes (2026-12-11 14:55)

## Codebase context summary

Every cited code reference resolves (auditor A, dimension 13). The plan touches the `check_assign` raw-store paths (`compiler/src/own/expr.rs`), `write_place` (`compiler/src/own/place.rs:165-193`), and the host shim (`compiler/runtime/shim_host.c:39-68`). No existing oracle conflicts with the planned behavior: the `E10024` pins all use non-raw bindings, the bare-prefix stores sit in `unsafe` blocks, no test pins host shim text, and the fault goldens print nothing before faulting.

## Findings

| ID | Severity | Dimension | Finding | Resolution |
|---|---|---|---|---|
| PF-001 | 🟠 MAJOR | Security / edge cases | The stopgap covered only explicit `*` stores. `pv[0] = stringOf(..)` through a raw binding takes `emit_indexed_store` (`expr.rs:2206`, `:5484-5492`) and is a use-after-free (probed). | AR-02 and D-02 cover both raw-store paths; ST-01 adds the indexed rows. |
| PF-002 | 🟠 MAJOR | Security | R2 would newly accept `p[0] = stringOf(..)` through a read-only `raw str` parameter, a use-after-free. | R1's indexed coverage lands no later than R2 (task 1.2.2); ST-01 adds the parameter row. |
| PF-003 | 🟠 MAJOR | Testability | `pa: raw str[2]` is an array of pointers (`spec/grammar.ebnf.md:187-196`). The generic `put<T>(p: raw T, v: T)` reports `E10034`. `unsafe *p++` parses as `*(p++)` and reports `E10222`. | The pointer to an array is inferred, the generic takes `take v: T`, and `unsafe *p++` became an `E10222` control. |
| PF-004 | 🟠 MAJOR | Testability | Byte-identity with the block twin fails on `#line`. Update forms (`unsafe (*p)++`) are already accepted, so they cannot be red. | ST-05 compares run results; the C comparison with `#line` removed is ST-07 evidence. R3 and AR-06 cover only `=`, compound and parenthesized stores. |
| PF-005 | 🟠 MAJOR | Assumptions / completeness | A body-scope owner still dangles after return when the raw pointer names caller storage (helper `*pv = view(stringOf(..))`, probed). A helper-framed keep-owner control would fail on the baseline. | AR-13 and D-13 bound the stopgap and keep the residual in #283, documented. ST-01 and ST-02 name where each store and read happens. |
| PF-006 | 🟡 MINOR | Testability | ST-02's byte-identity cannot be checked inside the suite. | ST-07 includes the ST-02, ST-03 and ST-05 programs. |
| PF-007 | 🟡 MINOR | Testability / security | A build-only template case dropped its use-after-free check. | ST-02a runs it under ASan with `detect_leaks=0`. |
| PF-008 | 🟡 MINOR | Consistency | The host shim's comments are embedded in host C, so the claim "only the `fflush` lines" was false. | ST-07, 01 and 03-02 now say "only the `cl_trap`/`cl_panic` shim text". |
| PF-009 | 🟡 MINOR | Ordering / gate | Phase 2 also selects `corpus-amiga` and `differential` (`gate.py:262-279`). | Legs are listed per phase in 07. |
| PF-010 | 🟡 MINOR | Edge cases / migration | The stopgap rejects `unsafe { *pv = stringOf("t"); println(v); }`, which runs clean. | AR-14 and D-14: spec D5 (`spec/03-ownership.md:208`) makes the read invalid. ST-01 pins it, and the changelog gets **Breaking**. |
| PF-011 | 🟡 MINOR | Edge cases | `is_readonly_param` also covers `const`-mode parameters and copy captures (`place.rs:334-337`; `lower.rs:2077-2100`). | AR-04 states the lift; ST-03 adds both rows. |
| PF-012 | 🟡 MINOR | Testability | ST-01's messages were not pinned per shape. The `lowered_temp_owners` half had no reaching case. AR-03 mis-stated `owner_subject`. | One message is pinned. The temp half is included only if a case reaches it. AR-03 is corrected. |
| PF-013 | 🟡 MINOR | Feasibility (clarity) | The whole-array store uses the `consume_place` arm (`expr.rs:2186-2195`). | 02, 03-01 and AR-02 cover both arms on the final lowered value. |
| PF-014 | 🟡 MINOR | Consistency / format | The plan baseline was undefined; start conditions, the 07 heading, the slices line, and the D-records for AR-08 and AR-12 were missing. | AR-15; start conditions; the heading and slices line; D-08 and D-12. |
| PF-015 | 🟡 MINOR | Granularity | Task 1.2.1 bundled three fixes and the docs. | Split into 1.2.1 (R1) and 1.2.2 (R2+R3, land). |
| PF-016 | 🟡 MINOR | Testability | ST-06's `xs[i];` statement drops its bounds check (#133), so it never faults. | `let k: i32 = xs[i];`. |
| PF-017 | 🟡 MINOR | Completeness | No task named the limitation rows for #289 and #290. | Tasks 1.2.2 and 3.1.1 name them. |
| PF-018 | 🔵 OBS | Fit | AR-12 should cite both release-index rows. | Cited (`:43`, `:113`). |
| PF-019 | 🔵 OBS | Consistency | The global rule also lifts `const`; locals stay stricter. | Recorded in AR-04 and D-04. |
| PF-020 | 🔵 OBS | Testability | The task verify omits the oracles most at risk. | Listed in 07's "Oracles most likely affected". |
| PF-021 | 🔵 OBS | Evidence | A third `probe_flush` helper exists (`deep_type_walks_spec_test.rs:564`). | Cited in D-07. |

## Resolution ledger

All 5 major and 12 minor findings are resolved by plan edits under the delegated policy. No resolution needed a reserved decision: AR-14 applies an existing spec rule, and AR-13 keeps the stopgap inside the owner-approved scope. The 4 observations are applied.

## Iteration 2

A fresh auditor verified iteration 1's resolutions with about 60 baseline probes. It confirmed PF-003–PF-010, PF-012–PF-014 and PF-016–PF-021. It reopened four findings and found five new ones:

| ID | Severity | Finding | Resolution |
|---|---|---|---|
| PF-001 (reopened) | 🟠 MAJOR | Constant-index and member stores (`pv[0]`, `q.names[0]`, `q.names = [..]`, `h.ptr[0]`) take `emit_assigned` (`expr.rs:2527-2528`), not `emit_indexed_store`; each is a use-after-free on the baseline. The `:2206` citation was wrong. | AR-02, D-02 and 03-01 cover every raw-crossing store path, with the crossing detected from the target's base types. ST-01 adds the member and deeper-hop rows. The citation is corrected. |
| PF-002 (reopened) | 🟠 MAJOR | R2 would accept body-level stores through a raw parameter, whose body-scope owner dies at return. | AR-02: a parameter root rejects every generated owner. ST-01b pins the parameter rows. |
| PF-011 (reopened) | 🟠 MAJOR | Copy-captured writes are `E10402` in sema (spec 06 L-4), so they are outside a `place.rs` lift. | Dropped from AR-04, D-04, R2 and the index; ST-04 pins `E10402`. |
| PF-015 (reopened) | 🟡 MINOR | Task 1.2.1 could not verify the rows that need R2 or R3. | 1.2.1 verifies ST-01 and ST-02; ST-01b is verified in 1.2.2. |
| PF-022 | 🟠 MAJOR | R3 would accept the body-level `unsafe *p = stringOf(..)`, a statement-scoped owner in the body scope; ST-02 pinned it as accepted. | AR-02 rejects statement-scoped owners wherever they land. Kept call-argument owners are recorded as bookkeeping in `move_binding_to_body_scope` and allowed only at local roots. The row moved to ST-01b. |
| PF-023 | 🟡 MINOR | Some "controls" are red today because of R2 or R3, or carry different baseline codes. | ST-01b, ST-03 and ST-05 state each row's baseline code; the red rule distinguishes cases from unchanged controls. |
| PF-024 | 🟡 MINOR | AR-14's D5 grounding does not match how the implementation adopts named locals. | AR-14 and D-14 are grounded in the out-slot analogy (raw storage has no visible lifetime), with D5 as support. |
| PF-025 | 🔵 OBS | Only two suites define `probe_flush`; `deep_type_walks` only consumes stdout reports. | Corrected in 07, 99 and D-07. |

## Iteration 3

A fresh auditor rescanned the iteration-2 findings and the sections they touched, with about 50 baseline probes. It confirmed that the revised rule is feasible on all three store paths (`expr.rs:2178-2195`, `:5492`/`:5515`, `statements.rs:716-718`) and that both keep-owner oracles stay accepted. It resolved PF-001, PF-002, PF-011, PF-015, PF-024 and PF-025, reopened two minor findings and found three new ones:

| ID | Severity | Finding | Resolution |
|---|---|---|---|
| PF-022 (reopened) | 🟡 MINOR | AR-14 said "ST-01 pins both" after the body-level row moved to ST-01b; that row is `E10600` today, so it is not **Breaking**. | AR-14 cites ST-01 and ST-01b; **Breaking** covers only the block-local form. |
| PF-023 (reopened) | 🟡 MINOR | ST-04's `p.f = 4` outside `unsafe` reports `E10600` and `E10024` today, so R2 changes it. | Moved to ST-03: `E10600` + `E10024` today, exactly `E10600` after R2. |
| PF-026 | 🟠 MAJOR | Global and call-result roots also name storage outside the frame: `*gp = view(stringOf(..))` and `*pick(p) = view(stringOf(..))` in a helper are accepted use-after-frees the rule did not cover. | AR-02, D-02, R1 and 03-01: every root that is not a frame-local binding (global, parameter or capture, call result, other pointer expression) rejects every generated owner. ST-01 adds both rows. |
| PF-027 | 🟡 MINOR | A `borrow` raw-parameter store (`E10030`, statement temporary) and a global indexed store (`E10033`) are already rejected, so R1 could double-report. | R1 skips stores the existing caller-slot or global escape check rejects; ST-04 pins each as exactly one error. |
| PF-028 | 🟡 MINOR | `move_binding_to_body_scope` has four callers, its early return is combined, and lambda lowering saves and restores `bindings`. | 03-01, AR-02, AR-13 and D-02 say "body-scope (kept) owner", list the four callers, split the early return, and keep the mark on the `Binding`. |

The protocol does not start a fourth audit automatically. The author applied the fixes and reproduced the auditor's evidence for every changed row with the baseline compiler (`build/tmp/pf-iter3-verify`):

| Probe | Baseline result | Plan row |
|---|---|---|
| `*gp = view(stringOf("x"))` in a helper, global root | accepted; ASan heap-use-after-free | ST-01 (R1 rejects) |
| `*pick(p) = view(stringOf("x"))` in `put(p: raw str)` | accepted; ASan heap-use-after-free | ST-01 (R1 rejects) |
| `p[0] = stringOf("t")` in `h(borrow p: raw str)` | exactly `E10030 borrow of a statement temporary does not live long enough` | ST-04 control |
| `gp[0] = stringOf("t")` in a helper | exactly `E10033 borrow of 'gp' escapes its scope` | ST-04 control |
| `p.f = 4` outside `unsafe`, read-only `p: raw S` | `E10600` and `E10024` | ST-03 |

The phase 1 red run (task 1.1.2) re-checks every row against the baseline sources, and the phase reviews check the rule on the implementation.

## Verdict

✅ **PASS.** 7 major, 15 minor and 5 observation-level findings across three iterations are resolved by plan edits under the delegated policy; none needed a reserved decision. Residual: #283 stays open for the kept owner stored through a frame-local raw pointer that names outside storage (AR-13); #289 and #290 track the template leak and the `const` and nested raw-write false rejections.
