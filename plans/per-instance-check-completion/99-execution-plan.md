# Execution Plan: Per-Instance Check Completion

> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-07 00:58
> **Progress**: 31/31 tasks (100%)
> **CodeOps Artifact Schema**: 1

## Execution rules

Run on `develop`, in order, through `exec-plan`. The invocation controls commit
mode. Use `git-commit` for authorized commits. Phases 1–6 use these separate
checkpoints (AR-17, PF-002):

1. **Author tests in isolation.** Build and record the phase-start `clc` in the
   pinned SDK (`cargo build --bin clc`, with no compiler edits in the phase).
   Copy the existing G0 test file to a dedicated scratch directory under
   `build/tmp` and append the new cases there; create the file there in Phase 1.
   The test file uses the bounded, std-only v1.4.1 harness pattern. Do not
   register the draft in `compiler/tests/` yet.
2. **Verify expected red.** From `/work` in the SDK, with `SCRATCH` set to the
   dedicated scratch directory's absolute `/work/build/tmp/...` path:

   ```sh
   set -eu
   export CARGO_BIN_EXE_clc=/work/target/debug/clc
   export TMPDIR="$SCRATCH"
   rustc --edition=2021 --test "$SCRATCH/per_instance_check_completion_spec_test.rs" -o "$SCRATCH/g0-spec"
   "$SCRATCH/g0-spec" --list
   timeout --kill-after=5s 240 "$SCRATCH/g0-spec" --test-threads=1
   ```

   Compare the actual failing case names and their diagnostics or outputs with
   the expected baseline list. The named defect cases must fail for their
   specified reasons and the controls and previous cases must pass. Zero tests,
   an unexpected failure, a build failure, crash, or timeout blocks this
   checkpoint. Record test and compiler SHA-256, phase-start tree, scratch path, and
   outcomes; record any passing baseline case with its reason. The ordinary task
   gate for both author and red tasks runs on the still-green primary tree.
3. **Implement and verify green.** At the start of the implementation task,
   install the verified test file byte-for-byte in `compiler/tests/` and check its
   hash before touching compiler source. Copying verified tests is a handoff;
   test authoring and red verification are already complete. Apply the phase fix,
   run `make -C docker exec CMD="cargo test --test per_instance_check_completion_spec_test"`,
   then the normal task gate. Do not commit or push between test installation
   and green verification. Add private `#[cfg(test)]` tests only after green.

Keep the scratch copy until the handoff so the phase can resume. If lost,
repeat authoring and the red checkpoint on the same baseline before resuming.
Remove the scratch copy after the handoff. No new runner or workspace
configuration is required.

Record the phase-start tree. Re-read both known-limitations files after each
change; update them when the affected behavior is verified. For each phase,
run the phase gate (`make gate BASE=<phase baseline tree>`, which selects the
legs from the changed paths; the full `make verify` and `make asan` run once, at
close-out, per AR-28) and dispatch the correctness and semantics reviewers under the
strict profile. Include call-site coverage and test-integrity evidence in the
packets. Record rulings in [05-findings.md](05-findings.md) and stop for
unresolved critical/major findings under the applicable commit and design modes.

The checkboxes below own progress. On implementation mark `[~]` with a
timestamp, then `[x]` after verification, and update the progress and last
updated lines. Resume the first `[~]`, otherwise the first `[ ]`. Mark blockers
`[!]` with the reason. Expected-red evidence is not a green verification.

## Phase 1 — Operators (#212)

> **Reasoning**: high — preserve literal and null precedence
> **Phase baseline tree**: cb4b2533667bd648fcc0132d5a908597d488a1f2
> **Expected modification set** (scope: strict): `compiler/src/sema/{mod,ops}.rs`, `compiler/src/own/instance_check.rs`, `compiler/tests/per_instance_check_completion_spec_test.rs`, this plan folder, both known-limitations files

- [x] 1.1.1 Author ST-1–ST-8 and concrete operator controls from ST-34 in the isolated spec file; reuse the bounded harness pattern. ✅ (completed: 2026-12-06 11:27)
- [x] 1.1.2 Run the bounded suite; record expected operator failures and current passing controls. ✅ (completed: 2026-12-06 11:27)

> **Red checkpoint (Phase 1)**: scratch `/work/build/tmp/pic-spec`; test SHA-256
> `e7c67603a3bb724d23020b52378a660155cb6251ad030a72ebfbe4e87f6f8891`; phase-start `clc`
> SHA-256 `67867c8b3a278556b332ee90e26694d3b59991d959b91a2160b0799e9bd5935e`; tree
> `cb4b2533`. 9 tests listed. Expected red (accepted by `clc`, so `reject` fails):
> ST-1 `should_reject_equality_when_the_instance_is_a_struct`, ST-2
> `…ordering_when_the_instance_is_a_struct`, ST-3 `…equality_of_two_parameters_…static_str`,
> ST-4 `…negation_…struct`, ST-5 `…bitwise_not_…float`, ST-6 `…ordering_…bool`, ST-7
> `should_report_one_comparison_site_once_…`. Passing baseline: ST-8
> `should_accept_comparisons_and_unary_operators_…` (valid instances already build and run)
> and the ST-34 operator twins `should_keep_the_concrete_operator_reports` (concrete rule
> unchanged). Primary tree: no compiler change; the task gate for 1.1.x is the unchanged
> primary tree. Per AR-17, the implementation task gate is the new spec suite; the phase
> gate runs at phase exit (AR-28).
> **Runtime note (mechanical)**: Phase 1 already runs the arithmetic audit before
> comparisons and passes its rejected set, so a comparison or unary over a rejected
> operation adds no dependent report (03-03 places the move in Phase 2; the final design is
> unchanged).
- [x] 1.2.1 Update comparison and unary recording and the instance verdicts in `compiler/src/sema/{mod,ops}.rs` and `compiler/src/own/instance_check.rs` (AR-3–AR-5, AR-13). ✅ (completed: 2026-12-06 11:43; test file installed byte-for-byte, SHA-256 `e7c67603…f8891` verified; new suite 9/9; v141 residuals/bug-batch and lib unit tests green)
- [x] 1.2.2 Verify the phase cases green before adding internal tests. ✅ (completed: 2026-12-06 11:45; `cargo test --test per_instance_check_completion_spec_test` 9/9; edge probes match concrete twins)
- [x] 1.3.1 Add module-local record and verdict tests; run the phase gate and record review evidence. ✅ (completed: 2026-12-06 20:56; eight `instance_check` unit tests; #212 row replaced by the #224 residual; #225 and #226 filed with rows; reviews in 05-findings.md; phase gate `make check && make ubsan` passed)

**Verify (gate)**: `make gate BASE=<phase baseline tree>` (AR-28)

## Phase 2 — Numeric pairs and duplicate errors (#213, #220)

> **Reasoning**: high — preserve independent errors and suppress dependent errors
> **Phase baseline tree**: 9041ef79ebeb434bea68b4ea0c0e74daac3c3dbc
> **Expected modification set** (scope: strict): `compiler/src/sema/{mod,ops}.rs`, `compiler/src/own/instance_check.rs`, `compiler/tests/per_instance_check_completion_spec_test.rs`, this plan folder, both known-limitations files

- [x] 2.1.1 Add ST-9–ST-12, ST-31–ST-33, ST-49–ST-50 and the matching ST-34 controls. ✅ (completed: 2026-12-06 20:57)
- [x] 2.1.2 Record expected red results for mixed numeric pairs and duplicate reports. ✅ (completed: 2026-12-06 20:57)

> **Red checkpoint (Phase 2)**: scratch `/work/build/tmp/pic-spec2`; test SHA-256
> `2cd52e2eff5abe98b2ab096097a73edc05677c5bda50dffd856e6f322926dbe9`; phase-start `clc`
> SHA-256 `53b0fafd890c808e335f5aa40d99850076bbc536c219d4f4a161cd884ca7c6a2`; tree
> `9041ef79`. 26 tests listed. Expected red: ST-9 accepted; ST-10 and ST-11 report the
> return conversion's `E10200` with the wrong message (`'i32' to 'f64'`, `'i32' to 'u32'`)
> instead of the concrete operation report; ST-31–ST-33 add the dependent `E10200` at the
> literal. Passing baseline: ST-12 (same-kind instances), ST-49 and ST-50 (independent
> reports already match their twins), the mixed-arithmetic and rejected-sum twins, and all
> Phase 1 cases.
- [x] 2.2.1 Add numeric pair judgment, arithmetic-first audit ordering, and sibling dependency tracking through both literal recording paths in `compiler/src/sema/{mod,ops}.rs` and `compiler/src/own/instance_check.rs`. Suppress the dependent `E10200` only for an untyped result (AR-6, AR-12, PF-006). ✅ (completed: 2026-12-06 20:59; tests installed byte-for-byte, SHA-256 `2cd52e2e…26dbe9` verified)
- [x] 2.2.2 Verify both sets of cases green. ✅ (completed: 2026-12-06 20:59; spec suite 26/26; lib 598; v141 suites; probes match twins)
- [x] 2.3.1 Add module-local tests for numeric verdicts and per-instance rejection; run the phase gate and record review evidence. ✅ (completed: 2026-12-06 21:33; three `instance_check` unit tests; #213 rows removed, #224 row widened, #227 filed with rows; gate `make gate` (check + ubsan) passed; review fixes verified by targeted suites; `sema/expr.rs` joined the modification set for the new record fields)

**Verify (gate)**: `make gate BASE=<phase baseline tree>` (AR-28)

## Phase 3 — Conditions (#216)

> **Reasoning**: high — cover every condition position once
> **Phase baseline tree**: e1758343119eaa34818c480929fcffd8d425ef52
> **Expected modification set** (scope: strict): `compiler/src/sema/{mod,stmt,ops,expr}.rs`, `compiler/src/own/instance_check.rs`, `compiler/tests/per_instance_check_completion_spec_test.rs`, this plan folder, both known-limitations files

- [x] 3.1.1 Add ST-13–ST-17, ST-39–ST-42 and the matching ST-34 controls. ✅ (completed: 2026-12-06 21:34; the `?:` condition, a `require_bool` site under AR-7, has its own case)
- [x] 3.1.2 Record expected red results and any passing condition controls. ✅ (completed: 2026-12-06 21:34)

> **Red checkpoint (Phase 3)**: scratch `/work/build/tmp/pic-spec3`; test SHA-256
> `b474b74f50e3cd68aa2f2a6003acae6ed40e6254f0489babb67be3203fbb958c`; phase-start `clc`
> SHA-256 `261057ff0167b73c5c077def3c8b700bd3462daf8a05c324a57277d0237f1568`; tree
> `e1758343`. 37 tests listed. Expected red (accepted by `clc`): `if`, `&&`, member-read,
> `!`, `?:`, the loop/`assert` group, and the once-per-site case. Passing baseline: every
> `bool` instance (ST-17, ST-39–ST-42 accepted halves), the concrete twins, and all earlier
> cases.
- [x] 3.2.1 Record and audit opaque conditions through `compiler/src/sema/{mod,stmt,ops,expr}.rs` and `compiler/src/own/instance_check.rs` (AR-7, AR-12). ✅ (completed: 2026-12-06 21:37; tests installed byte-for-byte, SHA-256 `b474b74f…b958c` verified)
- [x] 3.2.2 Verify the condition cases green. ✅ (completed: 2026-12-06 21:37; spec suite 37/37; lib 601; v141 suites; dedup probes match twins)
- [x] 3.3.1 Add module-local record and conditional-dedup tests; run the phase gate and record review evidence. ✅ (completed: 2026-12-06 22:06; two `instance_check` unit tests; #216 rows removed; gate `make gate` (check + ubsan) passed; review fix (conditions over operation values) verified by targeted suites, re-review clean; unary-over-fallback folded into #224)

**Verify (gate)**: `make gate BASE=<phase baseline tree>` (AR-28)

## Phase 4 — Through-local diagnostics (#199)

> **Reasoning**: high — a binding's inferred type must survive assignment and shadowing
> **Phase baseline tree**: 032509e96ff5107b76f6d6a13a2f79dc46a20ca5
> **Expected modification set** (scope: strict): `compiler/src/sema/{mod,expr,stmt}.rs`, `compiler/src/own/instance_check.rs`, `compiler/tests/per_instance_check_completion_spec_test.rs`, this plan folder, both known-limitations files

- [x] 4.1.1 Add ST-22, ST-24, ST-43–ST-45 and the corresponding direct concrete control in the isolated spec file. ✅ (completed: 2026-12-06 22:08)
- [x] 4.1.2 Record expected red results for the missing-member diagnostic. ✅ (completed: 2026-12-06 22:08)

> **Red checkpoint (Phase 4)**: scratch `/work/build/tmp/pic-spec4`; test SHA-256
> `1ae796451bb2ab823dc5b0fe80bce237716d68683f038caeaa092f6a917eacff`; phase-start `clc`
> SHA-256 `5b9144e11bcbbacbce1e72e270bcd6b6129fc2ab28bf21f644cce27207dc76a0`; tree
> `032509e9`. 46 tests listed. Expected red (accepted by `clc`): ST-22, ST-24, ST-43,
> ST-44. Passing baseline: ST-45 (no report at `d.v`, a no-report control), the concrete
> twin, and all earlier cases.
- [x] 4.2.1 Record the initializer's type provenance in `compiler/src/sema/{mod,expr,stmt}.rs`; cover qualified and postfix reads and resolve their diagnostic types in `compiler/src/own/instance_check.rs` (AR-8, AR-25, PF-001). ✅ (completed: 2026-12-06 22:10; tests installed byte-for-byte, SHA-256 `1ae79645…eacff` verified; `OpaqueProjection.origin` + binding provenance; one shared base resolver with the depth bound)
- [x] 4.2.2 Verify the diagnostic cases green. ✅ (completed: 2026-12-06 22:10; spec suite 46/46; lib 603; v141 suites; valid/chain/shadow probes)
- [x] 4.3.1 Add module-local origin tests; narrow the documented #199 limitation and run the phase gate and reviews. ✅ (completed: 2026-12-06 22:40; two `instance_check` unit tests; #199 rows rewritten (i32 emission, unchecked uses); gate `make gate` (check + ubsan) passed; dot-call fix in `sema/call.rs` verified by targeted suites, re-review clean)

**Verify (gate)**: `make gate BASE=<phase baseline tree>` (AR-28)

## Phase 5 — Member paths and invalid dot calls (#203)

> **Reasoning**: xhigh — scope, lookup precedence, and false acceptance/rejection
> **Phase baseline tree**: f669d6ef703c7caf28df5c723c91c179e91e4b44
> **Expected modification set** (scope: strict): `compiler/src/sema/{mod,expr,call}.rs`, `compiler/src/own/instance_check.rs`, `compiler/tests/per_instance_check_completion_spec_test.rs`, this plan folder, both known-limitations files

- [x] 5.1.1 Add ST-25–ST-28, ST-30, ST-36–ST-38 and ST-47–ST-48 with concrete controls. ✅ (completed: 2026-12-06 22:43)
- [x] 5.1.2 Record expected red results, including the false E10200 at the indexed destination. ✅ (completed: 2026-12-06 22:43)

> **Red checkpoint (Phase 5)**: scratch `/work/build/tmp/pic-spec5`; test SHA-256
> `d6248125dae6170e34e548d741c1d697ee6d00ad7507ee8012e1af430f6f72ed`; phase-start `clc`
> SHA-256 `111dfe78c4dbf85d49c2a66de14cfd29c344efa915df23de363f59f1fde77c10`; tree
> `f669d6ef`. 57 tests listed. Expected red: ST-25 and ST-37 accepted (no per-step
> `unsafe` scope), ST-27 accepted (no index step), ST-28 rejected with the false
> `E10200 cannot convert 'W<i32>[2]' to 'i32'`, ST-30/ST-48 and ST-38 accepted (no
> dot-call judgment). Passing baseline: ST-26, ST-36, ST-47 (both forms), the concrete twins,
> and all earlier cases.
- [x] 5.2.1 Resolve steps and audit invalid calls based on substituted receiver and caller-module visibility in `compiler/src/sema/{mod,expr,call}.rs` and `compiler/src/own/instance_check.rs` (AR-9, AR-10, AR-26, PF-004). ✅ (completed: 2026-12-06 22:48; tests installed byte-for-byte, SHA-256 `d6248125…f72ed` verified; `ProjectionStep` with per-step `unsafe`, index steps, member-before-gate order; `OpaqueDotCall` duty on the qualified, postfix, and local routes)
- [x] 5.2.2 Verify exact diagnostics and strict-build/run parity for the accepted paths. ✅ (completed: 2026-12-06 22:48; spec suite 57/57 incl. ST-28/ST-36 runs and the ST-47 twin run; lib 605; v141 suites)
- [x] 5.3.1 Add module-local path and call-lookup tests; narrow the documented #203 limitation and run the phase gate and reviews. ✅ (completed: 2026-12-06 23:23; three `instance_check` unit tests (extended for index checks and the gate order); #203 rows narrowed to valid dispatch; gate `make gate` (check + ubsan) passed; review fixes (index checks, E10602, gate order, `unsafe`-wrapped operands, destinations, and arms) verified by targeted suites, spec suite 64/64)

**Verify (gate)**: `make gate BASE=<phase baseline tree>` (AR-28)

## Phase 6 — Member/literal arithmetic diagnostics (#217)

> **Reasoning**: high — diagnose float mismatch while retaining integer fit checks
> **Phase baseline tree**: e625c6076b6aad1362d6de91f4ed1a539744a397
> **Expected modification set** (scope: strict): `compiler/src/own/instance_check.rs`, `compiler/tests/per_instance_check_completion_spec_test.rs`, this plan folder, both known-limitations files

- [x] 6.1.1 Add ST-18, ST-20, ST-21 and the matching ST-34 controls; include the existing wide-literal regression as ST-46 and assign ST-35 to the combined strict-build/run check. ✅ (completed: 2026-12-06 23:23; ST-35 is carried by every accepted case's strict build and run, ST-20 here)
- [x] 6.1.2 Record expected red results for the float mismatch and green results for existing integer controls. ✅ (completed: 2026-12-06 23:23)

> **Red checkpoint (Phase 6)**: scratch `/work/build/tmp/pic-spec6`; test SHA-256
> `c3bff92119c8884b3a6ff8ca6ea2681f0f02bc81c38674d79b3daec323e7338f`; phase-start `clc`
> SHA-256 `845462644d9c49fa931d854a0ee0e2e8d57569f526a1e453ab7a1b3ad8664a82`; tree
> `e625c607`. 69 tests listed. Expected red: ST-18 (accepted, runs `false`). Passing
> baseline: ST-20, ST-21, ST-46 (sole `E10202`, as PF-003 pins; the concrete twin reports
> `E10200`, a recorded divergence kept by the plan), the float twin, and all earlier cases.
- [x] 6.2.1 Preserve the existing sole fit error before judging mismatches in `compiler/src/sema/ops.rs` and `compiler/src/own/instance_check.rs` (AR-11, AR-27, PF-003). ✅ (completed: 2026-12-06 23:25; tests installed byte-for-byte, SHA-256 `c3bff921…e7338f` verified; the literal's own default fit is checked first through its conversion record)
- [x] 6.2.2 Verify exact diagnostics and accepted `i32` behavior. ✅ (completed: 2026-12-06 23:25; spec suite 69/69; lib 608; v141 suites incl. the wide-literal regression)
- [x] 6.3.1 Add module-local numeric cases; narrow the documented #217 limitation and run the phase gate and reviews. ✅ (completed: 2026-12-06 23:51; one `instance_check` unit test; #217 rows rewritten; gate `make gate` (check + ubsan) passed; review fixes (`-c.v + 4`, hex width) verified by targeted suites, re-review clean)

**Verify (gate)**: `make gate BASE=<phase baseline tree>` (AR-28)

## Phase 7 — Close-out

> **Reasoning**: high — verify remaining limitations and the full release gate

- [x] 7.1.1 Run the final gates and record the results, accepted controls, phase review dispositions, and retained limitations. Update the roadmap only after verification and review. ✅ (completed: 2026-12-07 00:58; `make verify` all legs passed and `make asan` passed, 67 min; close-out in 05-findings.md; roadmaps updated)

**Verify (gate)**: `make verify && make asan`
