# Ambiguity Register: v1.5.0 Candidate close-out

> **Status**: ✅ GATE PASSED — all 11 decisions resolved
> **Last Updated**: 2026-12-11 02:52 CET
> **Discovery baseline**: `fec22d59` (`develop`)

**Planning target:** the six issues named at the [B1 + G0 close-out](../b1-g0-completion/99-execution-plan.md#phase-5-close-out), plus a read-only triage of adjacent open issues for small, durable fixes.

**Context:** [release boundary](../v1.5.0-release/00-index.md#gate-rule), the previous [rulings](../b1-g0-completion/00-ambiguity-register.md), the frozen `spec/`, the compiler and stdlib sources and suites, and the 119 open issues in `OpenLorraine/clorraine`. Project 1's `Candidate` field is evidence for triage; it does not replace the owner's named priority list.

**Modification set:** this plan and its roadmap links during authoring. AR-02, AR-07, and AR-10 identify the only authorized frozen-spec edits at execution.

The owner replied **“i confirm - proceed”** on 2026-12-11 to the register and the explicit release decisions. This confirms the recommended option for each row and the named deferrals in the triage table.

After preflight, the owner replied **“I confirm and approve the corrections, proceed.”** on 2026-12-11. This confirms AR-11 and authorizes the plan corrections in the [preflight report](00-preflight-report.md).

| # | Category | Decision | Owner-confirmed ruling | Status |
|---|---|---|---|---|
| AR-01 | Scope | Which adjacent fixes join the batch? | Add #262 to #270 and #265 to #282. Add #264 as a documentation correction and #275 as a registry correction in the same platform phase as #281. Accept the triage below. | ✅ Resolved |
| AR-02 | Compatibility / frozen grammar | #270: strict two-argument `assert`, or preserve one-argument `assert`? | Preserve `assert(cond[, message])` and `cond.assert([message])`. Require one message for free `panic` and zero written arguments for its resolved dot form. Report `E10308` for other counts. Authorize the optional message in `spec/grammar.ebnf.md` §7 and align the intrinsic table in `spec/04-expressions.md` §11. Leave the existing specification tests intact. | ✅ Resolved |
| AR-03 | Behavior / diagnostics | #270/#262: accepted message types and null states | Accept `str`, `static str`, `String`, and `cstring`; preserve typed empty views and bare `cstring`'s empty-message behavior. Preserve the existing raw-pointer form of free `panic` as a compatibility case; do not extend it to dot calls or to `assert`. Apply the message precedence in AR-11, including deferred checks at concrete instances. Keep `E10218` for a non-`bool` assertion condition; preserve message evaluation after the condition, even on a true assertion. | ✅ Resolved |
| AR-04 | Scope / pre-IR boundary | #269: concrete `cstring` plus three generic cases, or defer the generic cases? | Fix concrete `cstring` parity through the existing intrinsic route. Approve stripping the artificial final callee hop for this intrinsic in ownership, preserving genuine intermediate null checks and normal field and free-function precedence. Keep #269 open for generic `T.panic()`, opaque-member `assert`, and callable-field precedence; the owner revisits them with #203 when per-instance callee identity can reach lowering. They remain rejected until then. | ✅ Resolved; generic work deferred |
| AR-05 | Technical / pre-IR exception | #271: authorize the ordinary RHS read walk in the existing raw-deref store path, or defer the unsafe-path defect? | Authorize one ordinary read walk in place of `eval_raw_deref_sources`, after all target reads and before existing RHS consumption and lowering. Preserve self-copy, target checks, drop rules, guards, order, and emitted C for programs that remain accepted. Stop if that boundary cannot be kept. | ✅ Resolved |
| AR-06 | Behavior / diagnostic parity | #280 and #265/#282: how far do the rejection fixes go? | For recorded generic arithmetic used as a condition, apply the concrete `E10218` rule at the instance, including arithmetic in an intrinsic dot `assert` and in `&&`/`||`. Keep the prior operation error when the arithmetic yields no type; no inferred-type or C change for accepted input. For invalid enum continuations report `E10212` at the offending segment or path; for a visible built-in Box type followed as a value or receiver report `E10219`. Preserve shadowing, legal enum reads and Box usage, and the existing #259 enum dot-call behavior. | ✅ Resolved |
| AR-07 | Behavior / frozen MMIO examples | #281: hardware contract, example correction, and evidence | Use a single `volatile u16` overlay based at write-only DMACON (`$DFF096`). Enable with `$8080`; disable with `$0080`; do not read DMACON or affect other enable bits. Authorize correction of the examples in both appendices, `spec/07-structs.md` §7, and the volatile-MMIO corpus README. Preserve the corpus program and stdout golden. Add a protocol case to `make sdk-a500-fault-cleanup` to prove both transitions by reading `DMACONR` (`$DFF002`) and restoring the original COPEN bit. The release remains blocked on this fix under the prior ruling. | ✅ Resolved |
| AR-08 | Integration / verification | Review and release evidence | Spec-first regressions, then `make gate BASE=<phase baseline>` per phase and a close-out gate from the plan baseline. Preview the selector; it can choose `verify` for the platform phase. Check strict C on affected profiles and compare emission for accepted controls where the compiler changes. Run independent reviews in waves of at most two and resolve all critical/major findings. Bound probes with `timeout`, `nice`, and a memory limit appropriate to the sanitizer; no writes to the worktree during a gate. Recheck both limitations pages. Fixes must fail their new regression on the baseline. | ✅ Resolved |
| AR-09 | Naming / workflow | Plan name and release tracking | Use `v1.5.0-candidate-closeout`. When ready, link the plan under the existing `T-09` release roadmap and from the release index, recording any approved residuals. Record evidence with each issue and request owner approval for closes and board changes in the close-out. | ✅ Resolved |
| AR-10 | Frozen specification / #264 | The frozen graphics appendix also promises clipping for screen calls; AR-01 did not name this paragraph. | Correct `spec/appendix-stdlib.md` §9's paragraph after the drawing table: callers keep screen `fill`/`draw` coordinates within the screen bitmap; window drawing retains layer clipping. No runtime, signature, or oracle change. | ✅ Resolved |
| AR-11 | Behavior / diagnostics | PF-002: message-error precedence and the existing generic primary diagnostic | Report `E10012` for untyped `null`, then `E10200` for an unsupported message type, then `E10010` for an admissible explicitly nullable message without narrowing. Preserve the existing stage cutoff: a sema failure does not run ownership. At an existing bare-`T` dot `assert`, judge the condition before its message at the instance: keep `E10218` on the deferred callable-field case, and report `E10200` for the same scalar message with a Boolean receiver. For literal `null.assert`, give `E10218` after ordinary lookup via a diagnostic route limited to that null shape. | ✅ Resolved |

## Resolution notes

- **AR-02:** The [grammar](../../spec/grammar.ebnf.md#7-intrinsic-calls-and-templates) requires two arguments, but `compiler/tests/conditional_projection_integrity_spec_test.rs:2191` runs a one-argument `assert` successfully. `compiler/tests/template_placeholder_residuals_iii_spec_test.rs:765` uses the same spelling for the generic null-arm diagnostic; `spec/04-expressions.md:340` also documents `assert(null)`. Strict two-argument arity would require an explicit breaking change and separate rulings on the affected oracle cases.
- **AR-03:** `compiler/tests/template_placeholder_residuals_ii_spec_test.rs:944` and `compiler/tests/template_placeholder_residuals_iii_spec_test.rs:1056` require empty view and `cstring` panic messages to work. The free-form raw pointer route is explicit in `compiler/src/codegen/function.rs:1466`. `compiler/src/own/statements.rs:346` evaluates assertion messages in source order but does not print them on assertion failure; the public fault remains `E11213`. Apply the new checks only after intrinsic resolution. A non-string `.panic()` that does not resolve keeps the `E10212` member diagnostic pinned at `compiler/tests/b1_g0_completion_spec_test.rs:1282`; fields and ordinary functions retain their existing signature checks.
- **AR-04:** `compiler/src/own/instance_check.rs:2772` only reports diagnostics. `compiler/src/own/statements.rs:245` selects intrinsic lowering by an expression site, shared by every instance. Removing the generic error alone does not select a working call target; a single site can require a field call at one instance and an intrinsic at another. The independent pre-IR challenger recommended the split. Full generic parity before release would need a separate design and owner decision on the expanded #147 boundary.
- **AR-05:** The previous AR-44 covers target indexes. `compiler/src/own/expr.rs:1965` walks only raw pointer sources on the RHS. The challenger confirmed the narrow replacement and warned against running both walks (duplicate effects or loans). Pin moved-value, moved-view, and uninitialized-read diagnostics and the absence of false `W10000` for a valid RHS. Verify valid copy, compound, self-copy, view, and owning-store controls, including right-hand side effects that have to run once. G2/G3 may replace the plumbing; the diagnostics and source order survive.
- **AR-06:** `compiler/src/sema/ops.rs:173` records a parameter or member read as a condition; `compiler/src/sema/stmt.rs:449` already recognizes recorded operations for `switch`. `compiler/src/own/instance_check.rs:4574` already distinguishes typed and untyped prior rejections. Compile-only baseline probes with the existing host `clc` accepted the `i32` member sum in `if`, free `assert`, dot `assert`, and `&&`. `compiler/src/sema/expr.rs:1084`, `:1109`, `:1167`, and `:1308` show the exact-length Box check and the enum last-segment shortcut. Compile-only probes accepted the invalid Box and enum continuations as well as a valid local `std` shadow. Preserve the #259 checks at `compiler/tests/b1_g0_completion_spec_test.rs:776`.
- **AR-07:** `stdlib/std.amiga.custom.clo:19` puts DMACON at offset zero from `$DFF000` and performs a read-modify-write. The bad hardware examples are in `spec/07-structs.md:169–196`, `spec/appendix-amiga.md:349–392` (including a nonexistent `enableCopper` import), and `spec/appendix-stdlib.md:141–159`. `spec/tests/corpus/volatile-mmio/README.md:24` describes the wrong operation and `:50` documents the plain-memory `vamos` limit. Retaining an overlay preserves that corpus coverage; `setColor` still exercises the standalone volatile intrinsic. Correct the public overlay syntax in `site/language/mmio.md:12–23`. `compiler/tests/fixtures/deep_type_walks/base-sizes.txt:113` pins the old private overlay size and must be reviewed as an intended implementation-only change. The independent platform reviewer confirmed the one-store design and the existing A500/KS1.3 protocol gate. The fixture starts from a known COPEN-off state, checks off → on → off with unrelated control bits unchanged (mask transient status bits), and restores the original COPEN bit before reporting, even on a mismatch. This proves emulated chipset state; it does not prove a physical-hardware run or automatic restoration by the wrapper.
- **AR-08:** `tools/gate/gate.py:167` schedules full verification for `std.amiga.*` or SDK registry tooling. At `:254`, ownership changes select ASan; the diagnostic-only instance audit is exempt from that rule. A platform phase can batch #281, #264 documentation, and #275 so they run one phase gate.
- **AR-10:** `spec/appendix-stdlib.md:373–377` says that graphics.library clips coordinates outside the target after a table that lists both screen and window calls. The screen routines at `compiler/runtime/shim_hosted_amiga.c:2245–2264` pass straight to an unlayered screen RastPort; `stdlib/std.amiga.graphics.clo:37–50` repeats the false promise. Correcting only those comments would leave a conflicting frozen contract.
  The owner explicitly chose **“Correct paragraph (Recommended)”** on 2026-12-11.
- **AR-11:** `compiler/src/analysis.rs:153–160` runs ownership only after successful sema. The existing per-instance length check tests type eligibility before narrowing (`compiler/src/own/instance_check.rs:3375–3403`). Preserving that order lets a nullable non-text message receive the type error without requiring ownership flow. The approved condition-first instance check changes no generic callee selection.

## Coverage Map

> **Coverage**: 4/4 clusters · 12/12 categories · 10 candidates · 4 residual limits · Effort: high/xhigh → runtime variant not exposed · Independence: separate sessions, inherited model
> **Freshness**: 2026-12-11; `fec22d59`, AR-01–AR-10, issue bodies, sources, oracles and gate runners

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---:|---|---|
| C1 | Product, scope, diagnostics | Confirmed scope, frozen promises, precedence and message judgments | Runtime and strict C | 3 | AR-10 added and confirmed; message controls follow AR-03 | High |
| C2 | Behavior, edges, integration | Null reads, operation fallbacks, DMA restoration and gate outputs | Live guest readback | 4 | Controls follow AR-04, AR-06–AR-08 | High |
| C3 | Technical details, data, names | Existing type and instance records, path precedence, SDK registry consumers | Accepted-program emission comparison | 2 | Shared findings deduplicated against C1/C2; remaining controls follow AR-01 and AR-06 | High |
| C4 | Safety, gate cost and release | Gate modes, frozen oracles, review and release boundaries | Full local acceptance | 1 | Comparison-mode control follows AR-08 | High |

**Source note:** C1 graphics ruling → AR-10. Other candidates clarified the controls for existing
rulings without enlarging the modification set.

The coverage review added AR-10 and identified these acceptance controls already covered by
AR-03–AR-08:

- **C1, messages (AR-03):** Judge the semantic type of imported/qualified enum members, not only
  their deliberately untyped emission record (`sema/expr.rs:325–356`). Check a generic message at
  a dot `assert` site whose callee is already resolved; this does not select a generic receiver's callee.
- **C2, `cstring` (AR-04):** `own/call_check.rs:360–402` already strips the callee segment but still
  insists that bare `cstring` be non-null in both receiver spellings. Apply the panic-message rule
  to the final read; preserve ordinary nullable intermediate hops and `T?` narrowing.
- **C2, conditions (AR-06):** Also defer a recorded arithmetic condition with a provisional concrete
  type. If the operation eventually reports without producing a type, do not add `E10218`. The
  arithmetic exception for an unknown dot receiver is limited to the recorded operation.
- **C2, DMA (AR-07):** Verify the final readback against the saved bit, including an originally-on
  restoration, before reporting success. The existing walker does not record COPEN.
- **C2, gate outputs (AR-08):** The existing RTG scripts write two tracked-path PNGs during `verify`
  (`docker/scripts/rtg-smoke.sh:13–35,325`). Use a disposable Git worktree with the exact candidate tree and resolvable baseline for
  gates that select `verify`; retain capture evidence outside the candidate tree. No runner rewrite.
- **C3, reuse boundaries (AR-03/06):** A message is not a conversion to one destination, and a
  recorded operation's report span can differ from its type operand span. Use the existing
  diagnostic audit for both; do not change instance identity, receiver lowering or expression
  types. A missing projection must not produce an extra condition diagnostic. `QualifiedName`
  has only a whole-path span (`compiler/src/ast/mod.rs:43–49`); use it for the continuation errors.
- **C3, metadata (AR-01):** Both the capability label and its `min_os` can state a floor. Align
  both where they disagree. Keep capability/status/evidence meanings and the tested-ROM labels.
- **C4, golden comparison (AR-08):** Disable `CAPTURE_GOLDEN` in both the invoking environment and
  the disposable tree's SDK settings. The A500 GUI and A1200 add-ons runners can otherwise replace
  expected images instead of comparing them. After the gate, allow only the named RTG output paths
  to differ from the candidate snapshot; any modified oracle invalidates the run.

## Accepted backlog triage for AR-01 and AR-04

| Issues | Disposition | Reason and revisit point |
|---|---|---|
| #262, #265 | Include with #270 and #282 respectively | Same diagnostic paths and test controls; G1 only moves the code, and G2–G4/B2 do not supply these source-language checks. |
| #264 | Include the documentation remedy | `stdlib/std.amiga.graphics.clo:40,47` promises clipping for screen calls; the screen RastPort has no layer and the shim does not clip. State the caller's coordinate bounds. Leave runtime clipping for a separately approved graphics change with target proof. Window clipping is a different API. |
| #275 | Include the registry correction | `tools/amiga-sdk/registry.sh:40` lacks `2.04`, and `:194–200` does not display capability minima. Show the minimum per capability; align the V37 rows and Bundle 8 with the approved minima. Keep Bundle 9 at 1.3 because it includes diskfont, and keep the combined utility/pool row at V39/3.0. Preserve tested-ROM evidence and hardware prerequisites. No shim or compiler change. |
| #259, #261, #268 and generic #269 | Keep open | Correct enum/volatile dot forms need valid call resolution and lowering; `panic` divergence changes definite-init flow and exits. Revisit with #203 and G2/G3/G4 as appropriate. |
| #260, #266 and older #238/#243/#253–#255 | Keep out of this batch | C namespace, foreign signatures, compiler-specific declarations, or their editor diagnostics. Revisit with the G4 name/declaration boundary or a coordinated FFI check. |
| #263, #274, #276, #277, #279 | Separate platform work | Metric overflow versus clamping, AmigaDOS path semantics, audio/sample release order, libnix seek behavior, and vbcc buffer semantics need separate contracts and target evidence. #276 is a runtime lifetime defect independent of #147. |
| #272, #273, #278 | Separate stdlib/toolchain work | Settle the large-transfer return contract and boundary fixture (#272), freestanding soft-float support (#273), or vbcc optimization policy (#278). None is solved by the IR cut. |
| #247, #258, #199, #203, #217 and older compiler/performance backlog | Keep the prior split | Do not reopen resolved diagnostic subsets. Remaining per-instance typing, C validity, drop/order, and scaling work belongs to the existing G2–G4/B2 batches or their recorded follow-ups. |
| #39, #101, #242 and outstanding test or assessment trackers | Keep their triggers | Credits publication on `main`, bootblock provenance, emulator flakiness, and remaining assessment/test work are separate delivery items. |
