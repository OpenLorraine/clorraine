# Ambiguity register: single drop authority

> **Gate**: ✅ 9 resolved; no outstanding rulings
> **Last Updated**: 2026-12-12
> **Mode**: auto-design · **Root invocation ID**: ad-20261212-rd02 · **Policy version**: 1
> **CodeOps Artifact Schema**: 1

Target: [RD-02](../../requirements/RD-02-single-drop-authority.md). Context:
[owner rulings](../../requirements/00-ambiguity-register.md), G1, spec 17,
the three crates, the benchmark and comparison tools and the delivery board.
Author this plan and sync its tracking documents; no upstream RD or spec edits.

| # | Category | Question | Resolution | Authority | Status |
|---|---|---|---|---|---|
| AR-01 | Scope | What ships? | RD-02 only. Keep #147 and #46 open. Local phase commits. | Owner, requirements AR-01/06/12/14/15, session | ✅ Resolved |
| AR-02 | Behavior | What changes in C? | Only necessary changes for #183, #291, #303, #304, #305, #306 and #129 (narrowed). Preserve other behavior and all specification expectations. | Owner, 2026-12-12: four fixes approved on resumption; #291 approved separately ("do the #291 correction"); 2026-12-13: #306 included ("include #306 into G2"); 2026-12-13: #129 approved, narrowed ("Approve #129, narrowed") | ✅ Resolved |
| AR-03 | Architecture | Concrete instance identity and sharing | See resolution notes. | AI — delegated by --auto-design | ✅ Resolved |
| AR-04 | Data | Releases, helpers, ABI and initializers | See resolution notes. | AI — delegated by --auto-design | ✅ Resolved |
| AR-05 | Integration | Shadow evidence and retirement | See resolution notes. | AI — delegated by --auto-design | ✅ Resolved |
| AR-06 | Behavior | Verification and failure path | See resolution notes; requirements AR-10. | AI — delegated by --auto-design | ✅ Resolved |
| AR-07 | Performance | Comparable size and throughput | See resolution notes. | AI — delegated by --auto-design | ✅ Resolved |
| AR-08 | Process | Baselines, gates and review | See resolution notes. | AI — delegated by --auto-design | ✅ Resolved |
| AR-09 | Architecture | File boundaries | Keep unrelated splits out of the drop migration. See previews below. | AI — delegated by --auto-design; no extra refactoring authorized | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters · 12/12 categories · 10 candidates · 2 residual limits · Effort: high/high/high/xhigh→unavailable · Independence: uniform-effort (inherited model, no applied mapping)
> **Freshness**: 2026-12-12; RD-02, G1 compiler at `7ea452d6`, delivery project 1, spec 17 and local SDK.

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| C1 | Feature, scope, UX | Board, profiles, debug switches | — | CV-01 generated profiles, CV-02 retirement | AR-01,05 | High |
| C2 | Behavior, edges, integration | Early and sibling returns, hoists, guard paths | Exhaustive path execution | CV-03 registration, CV-04 guard identity | AR-02,05,06 | High |
| C3 | Technical, state, naming | Forced helpers, pins, deleters | — | CV-05 expression legality, CV-06 initializer life, CV-07 target identity | AR-04 | High |
| C4 | Security, performance, stakeholders | Bench inputs, sanitizer scope, owner exceptions | End-to-end head cost | CV-08 matched runs, CV-09 vbcc metric, CV-10 full diff | AR-02,07,08 | High |

**Source note:** Four fresh read-only reviewers. CV-01/02 → AR-05; CV-03 → AR-02/06;
CV-04 → AR-05; CV-05/06/07 → AR-04; CV-08/09 → AR-07; CV-10 → AR-02.

## Resolution notes

### AR-02 — approved corrections

Reproduced on the G1 compiler (`7ea452d6`, identical compiler at `f6893613`)
using `clc --profile host`, C99 with `-Wall -Wextra -Werror -O0 -g
-fsanitize=address -no-pie` and leak detection.

| Issue | Observed | Allowed change |
|---|---|---|
| [#183](https://github.com/OpenLorraine/clorraine/issues/183) | `v = mk()` overwrites the only `String[1]` field without releasing the old one; 10 bytes leaked in one allocation. | Release the old owned contents of structs reached through fixed-array fields on replacement, preserving RHS dependencies and self-alias checks. No change to copies. |
| [#291](https://github.com/OpenLorraine/clorraine/issues/291) | An owned `String` passed to `take str` (directly or at a generic `T = str`) is cleared after the call without release; 10 bytes leaked per value. | The caller keeps and releases the `String`. Generic move-outs follow the instance's formal type. Fixed before phase 1; no change to the existing corpus. |
| [#303](https://github.com/OpenLorraine/clorraine/issues/303) | Early and late calls both print `registered`; two sibling calls print `first, second, second`. | Skip unreached defers and sibling registrations. Route affected edges to the reached prefix and lexical continuation; only necessary jumps, labels, actions and associated source mappings may differ. |
| [#304](https://github.com/OpenLorraine/clorraine/issues/304) | A reached clause defer is skipped on normal continuation. | Run reached clause cleanup once before fallthrough or switch exit. Preserve explicit exits and warnings. |
| [#306](https://github.com/OpenLorraine/clorraine/issues/306) | In a generic body a lent `T` argument followed by an argument that needs its own statement (`k++`, a fresh `String`) is copied into a generated owner and released; at `T = String` the caller's value is released twice. In a loop the snapshot is also released before each re-fill. | An order-pin snapshot of a lent read whose type may own is a non-owning temporary at every instance. Fixed before phase 1; no change to the existing corpus. |
| [#129](https://github.com/OpenLorraine/clorraine/issues/129) (narrowed) | `w.xs = p.xs` with `p: raw Wrap = &w` releases `w.xs` first and loses the moved value (exit 254 instead of 0, no ASan report); `p.xs = clone(r.xs)` with `p`, `r` naming one struct reads an empty value. | An owned store or move whose right side reads a projection through a raw binding, into a destination reachable through one (its root's address taken in the body, itself reached through a raw binding, or a global), saves the old value, stores, compares addresses, then empties the source and releases the save (equal addresses keep the value and empty the duplicate save). The explicit spelling `(*p).f` is the same projection. Every other store keeps its form (`s = clone(p.xs)` with `s` unrelated is unchanged; a bare pointee move `s = *q` stays with #129 after G2). The opaque-handle view shapes of #129 stay out of scope. |
| [#305](https://github.com/OpenLorraine/clorraine/issues/305) | An owned loop initializer leaks on the false condition edge and on a flat loop's taken break. | Release it once on exit, including zero trips and the shared flat exit. Preserve structured break cleanup and `continue`. |

Use the unfiltered emission diff. For **each** differing job capture and review
the entire C diff against this table, record profile, mode, affected function,
issue and test. No path-wide exception, diagnostic drift, unapproved behavior,
or spec-test fragment change. A new defect reopens this row before the switch.

**#304:**
With `switch (1) { case 1: defer { return 7; } } return 0;`,
the host binary exits 0 instead of 7. Bracing the clause returns 7.
Print-only bodies are skipped on fallthrough to a label and out of a last
case or default. An explicit `break` executes the registration.
Emit the reached clause cleanup once immediately before normal continuation
to the next label or switch exit, using the existing clause scope in
`own/statements.rs:1885–1924`. Preserve `W10002` and explicit exit behavior.

**#305:**
On the same host compiler a three-clause `for` with an owned `String`
initializer, a false condition, a `break` in its body and a following `if`
leaked 25 bytes in one allocation. Removing the `break` or the following
branch, or taking the break, gave clean controls for the structured loop.
With a call such as `step()` in the step clause, the flat loop's taken
break and false test both jump to the same exit without releasing the
initializer. The issue's acceptance criteria include break. Release once
on that shared exit; a structured break already cleans up inline. This
is separate from #134.

### AR-02 — #291 correction

[#291](https://github.com/OpenLorraine/clorraine/issues/291): a `String`
widened to a `take str` view is a loan, so the caller keeps and releases
it. The owner approved this fix on 2026-12-12. It was made before phase 1
as its own commit, `46ea9064`. Direct, dot, indirect, guarded, initializer and generic
calls take the lend path. In a generic body the move-out carries the
callee's formal type, so `T = str` keeps the owner and `T = String` still
transfers it. Diagnostics are unchanged.

`make emission-diff BASE=f6893613` must show no difference for the existing
corpus. The approved C differences appear only in the new #291 specification
tests. `f6893613` stays the original baseline. The phase 4 shadow comparison
uses the corrected emitter and records the #291 mismatch as baseline evidence.
See [PF-017](00-preflight-report.md#pf-017--owner-decision).

### AR-02 — #306 correction

[#306](https://github.com/OpenLorraine/clorraine/issues/306): the owner
included it in G2 on 2026-12-13. It is a front-end lowering defect: the
order pin of a lent read of type `T` (or a member, element or pointee of
one) stored a snapshot that the call-argument binding then adopted as a
generated owner. Both legacy emission and the planned actions read the same
lowered graph, so the shadow comparison could not show it; it is therefore
corrected before phase 1 as its own commit, like #291 (AI, delegated by
--auto-design: same sequencing rationale). The snapshot is a non-owning
temporary: the eager pin stores it without releasing an earlier value, a
loop-condition fill neither releases the previous snapshot nor the last one,
and a lent argument position passes it unchanged. At copy and view instances
the snapshot still fixes the evaluation order. The emitter's non-releasing
store copies a fixed-array instance with `memcpy` (review RV-001: the plain
assignment was invalid C at `T = i32[2]`). Reviews: correctness (RV-001
major, fixed and pinned; RV-002 minor, emission diff re-run), memory safety
(same finding, no memory defect) and emission integrity.

**Remaining #306 shapes (runtime, AI — delegated by --auto-design).** The
emission audit found the same defect when the pinned lend is a conditional
(`pair<T>(run ? a : b, k++)`), when an arm is a fresh call, and in an `&&`
loop condition; all fail identically on the original compiler. A pre-phase
attempt to treat a conditional of lent reads as lent regressed two shapes
(recheck R1: a loop-condition conditional read after a later update; R2: a
struct-literal field that owns the conditional lost its move), because the
pin cannot see whether its consumer owns the value and the legacy emitter
decides the arm move itself. Rejected: an extra IR flag on the pre-switch
emitter (a new facade surface outside this correction). Chosen: keep the
verified place, member, index and deref fix, and correct the conditional
shapes with the concrete per-instance actions in phase 4 (task 4.2.9),
where the consumer's ownership is known. Reopen if phase 4 cannot express
the non-owning selection without a new IR construct.

A separate pre-existing front-end gap found by the same audit, a lend and a
move of one place in one call, is filed as #307 and is outside G2. `make emission-diff
BASE=f6893613` must show no difference for the existing corpus; the approved
differences appear only in the #291 and #306 specification tests. The
verifier (phase 5) treats a lent snapshot temporary as a second name for the
place's value, never as an owner.

### Delegated decisions

Authority for AR-03–09: AI — delegated by --auto-design, policy 1, root
`ad-20261212-rd02`. Each is an internal mechanism to meet the cited RD-02
criteria. No new dependencies, runtime support, services or public options.
Confidence is high subject to the stated reopen triggers. Hardening: fresh
architecture challenge plus C1–C4, and separate file-boundary challenge.

| Row / eligibility and objective | Decision and evidence | Rejected alternative and strongest counterargument | Hardening and reopen trigger |
|---|---|---|---|
| AR-03 · representation, AC11 | Use indexed overlays over one graph per declaration, from the audited collector, with concrete slots and nested occurrence paths. `ir/mono.rs:729–835`, `program.rs:5168–5215`. | Retained clones simplify the printer but cost 145 vs 29 MiB at 1,024 instances in the requirements probe. Type-only maps conflate views and moved places. | Challenger agrees. Reopen for key collision, changed discovery or graph-sized duplication per instance. |
| AR-04 · boundary, AC1/3 | Bind per-operation recipes to shared release descriptions before emission. Precompute parameter passing, initializer slots and release points. `drop.rs:241–247,410–537`, `program.rs:1244–1294`, `types.rs:101`. | A type-indexed yes/no lookup is smaller but merely renames `needs_drop`; helper selection alone cannot tell whether an expression is legal. | C3 and challenger agree; preserve qualification, helper roots and expression legality. Reopen on any decision requiring C text or extra non-IR entry. |
| AR-05 · test sequencing, AC2/4 | Independently compare concrete manifests and per-edge ordered events including guards. Use the existing emission job runner and generated smoke inputs. Retire the debug-only comparison and legacy path together at switch close-out. | Keeping a reference backend longer helps debugging but breaches AC3; counting final calls hides swapped sites. | C1/C2: ignore `control.rs:88–105` discovery, test a guard shift. Reopen on any unmatched action or unobserved body. |
| AR-06 · verifier, AC5/6/11 | Independent binding/transfer obligations, path-sensitive forward fixed point over actual cleanup continuations. All-build completeness first; debug checks before rendering. `own.rs:1339–1351,1502–1596`, `own/lower.rs:1976`, `driver.rs:233–255`. | Raw marker order is easy to traverse but puts cleanup before evaluation. Exhaustive path enumeration diverges on loops. | Challenger: retain owner origins, hoists and pending returns. Reopen for false positives, missing mutation detection or unbounded state. |
| AR-07 · measurement, AC7 | Extend existing measure/compare and synthetic documents. SDK `vc` plus `m68k-amigaos-size` succeeded on all nine linked programs, including calibration. Match release runs separately. | File length conflates data and text. A cached base is fast but `docker/scripts/bench-base.sh:48–55` builds debug. | C4: require same tool and flags; remeasure on mismatch. Reopen if section extraction or paired compilation fails. |
| AR-08 · sequencing and evidence, AC4–10 | Measure first, specialize, plan, compare, verify, switch, close. Use project `make gate BASE=…`, independent semantics before execution and strict phase reviews. Separate ASan plus `make verify` at the end. | One atomic rewrite reduces temporary code but destroys the live independent oracle. `Makefile:68–79,340–366` alone misses the standalone ASan leg. | C4: full delta review. Reopen if a required leg is missing or not active. |
| AR-09 · layout, AC1/3 | Edit migration sites in place; new front-end work lives in single-concern modules. See file-size verdicts in the current-state document. | Moving unrelated code first would shrink several large files but enlarge the diff outside the authority transfer. | Boundary challenger favors keeping structural work separate. Reopen if implementation requires a new seam beyond RD-02. |
