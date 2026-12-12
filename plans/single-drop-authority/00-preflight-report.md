# Preflight report: single drop authority

> **Audit target**: `plans/single-drop-authority/`, ten design documents
> (numbered Markdown excluding this report and the execution ledger).
> **Context**: RD-02 and requirements register, spec 05 and 17, compiler,
> benchmark, emission tools and tests on `develop` at `f6893613`.
> **Date**: 2026-12-12 · **CodeOps Artifact Schema**: 1
> **Status**: ✅ PREFLIGHT PASSED — all 17 findings resolved.
> **Rescan**: 13 dimensions; 14 major and 3 minor resolved, no critical findings.
> **Reviewed content**: `8f45c39352fd20eb35142e6d50b73b5a8aeae5d34f1ef930dfb90d0da2efa334`
> (SHA-256 of the ten documents concatenated in filename order).
> **Independence**: fresh session, independent read-only reviewers using
> the project briefs on inherited models. Effort: high → unknown (recorded
> request, no applied mapping); challenger requested xhigh.

## Codebase context

The three std-only Rust crates separate analysis, C translation and the
driver. The compiler, spec, Makefile and tools match `7ea452d6`. The
collector has the instances; the emitter still decides releases. The
inventory matches all 93 tokens by file and line. The contract is spec 17
§2 (explicit IR drops), §4 CL-3/5 (shared reverse order, reached entries
only), §5 (zero is empty), §6 (structural order and statement lifetime)
and spec 05 §§10,13 (fallthrough and defer). No spec edits.

Initial concatenated SHA-256, sorted by filename:
`b7a9a09e5854003f9fd4950f3a4ea01aae118041b422104f3b59f01c70493457`.
The resumed draft differed (`1870c9e499628eff416fb743a53ea8495c631e5d3f5609a2fff4b9c6fe0b6a89`).
Rechecked the full set in five clusters plus compiler and migration lenses.
Only the selected plan is under audit. Its tracking and limitations pages
follow the repository workflow.

## Findings and resolution ledger

PF-001 is the owner's explicit approval on resumption. For PF-002–016:
**AI — delegated by --auto-design**, policy 1, `ad-20261212-g2-resume`.
Strict scope: technical corrections to satisfy existing acceptance criteria
using the collector, shared graph, printer and test tools. The last column
gives the selected correction and the reason the simpler alternative fails.
Reopen on any failed control or unclassified difference. No risk waived.

| ID | Severity | Dimension and location | Resolution and evidence |
|---|---|---|---|
| PF-001 | Major | 1 · AR-02, 99 phase 4 | Four owner-approved corrections only. Replayed all four on host: #183 leaks 10 bytes, #303 prints `registered` early, #304 returns 0, #305 leaks 25 bytes. Distinct fixes and controls; no broad path waiver. |
| PF-002 | Major | 6 · 03-01 shared graph | Share declaration structure; resolve nested occurrences, lifted stamps and producer fills before crossing. Full clones multiply graph cost; type-only maps lose occurrence context (`ir/mono.rs:645–835`, `program.rs:5168–5215`). |
| PF-003 | Major | 4 · 03-01 origins | Record registrations, promotion, drain positions and pre-clear call modes, preserving rollback. Include retroactive condition obligations on direct and deferred returns (`own/loops.rs:221–296`, `ir.rs:896–923`). The final release list cannot expose its own omissions. |
| PF-004 | Major | 9 · 03-02 exits, 03-03 verifier | Separate reached continuations from printer order. Check neutral defers permanently, including normal deferred tails. Balanced ownership alone misses swapped effects (`cleanup.rs:341–349,856–895`, `own/statements.rs:1950–1998`). |
| PF-005 | Major | 3 · 03-02 stores, ST-04 | Ordinary assignment staging does not cover dependent pointer stores or direct call slots. Preserve both, array out-slots, static and normalized identity, runtime comparisons, range saves and guard differences (`function.rs:983–1116,1378–1417,2858–2896`). |
| PF-006 | Major | 7 · 03-03 verifier, ST-08/09 | Track live occupants through transfers and saves. Check pending-result overwrite at store before missing-drop at exit. Preserve the separate printer-order gate (`cleanup.rs:456–470,693–705`, `control.rs:88–118`). |
| PF-007 | Major | 9 · 03-03 verifier, ST-08 | Derive recipe coverage independently, validate recursive edges then siblings. A root-only check misses one lost field; a box-only cut misses `Array<Node>` (`drop.rs:448–464,571–577`). |
| PF-008 | Major | 13 · 02 inventory, 03-02 initializers | Record named, indirect and closure modes, consumed subtree suppression, template source and retained copy independently. Function-only origins cannot cover these (`program.rs:3052–3135,4089–4134`). Preserve #110. |
| PF-009 | Major | 2 · 03-02 recipes, ST-05 | Preserve form-specific count resets, helper roots, expression legality and qualified deleters. A helper is not proof of expression legality (`drop.rs:149–160,214–287,611–624`). |
| PF-010 | Major | 13 · 03-01, ST-03/04 | Preserve recorded frame contributions for W10004 and distinguish synthetic array clears from owned transfers. Refined sizes or eliminating copy scratch zeros changes output (`function.rs:691–708,2333,2361,2977,2996,4122`). |
| PF-011 | Major | 7 · 03-03 comparison | Compare ordered manifests and committed work including empty bodies, guards, continuations and helper bodies. Totals and suppressed probes mask errors (`control.rs:88–105`). |
| PF-012 | Major | 11 · 99 phases 2–6 | Keep origins front-only until the facade change, establish red controls first, freeze the corrected reference and disable comparison at the first replacement. Otherwise sites can compare to themselves (`backend.rs:21–38`, `driver.rs:233–255`). |
| PF-013 | Major | 5 · 03-03 post-switch | Repeat all jobs against both baselines, including generated inputs. Inspect full bytes per delta; the first difference is insufficient (`tools/emission/emission_diff.py:194–195`). |
| PF-014 | Minor | 2 · 03-04, ST-01 | Reject missing or unknown provenance on either or both sides. Matching fallback strings do not identify a tool (`bench.py:112–117,555–559`). Use separate release measurements; `bench-base.sh:48–55` uses debug. |
| PF-015 | Minor | 12 · 01, 02, 07, 99 | Reconcile issue counts, task totals, links, initializer error identity and structured/flat loop controls (`own/loops.rs:441–460`). |
| PF-016 | Minor | 10 · 02 file boundaries | Include call, statement, loop and lifted origin sites (`own/lower.rs:290–350`). Keep unrelated structural work out. |
| PF-017 | Major | 6 · AR-02 vs 03-03 verifier | A `String` widened to `take str` has no owning recipient. Owner approved the #291 correction; fixed before phase 1. See below. |

Security (dimension 8): bounded processes and argument vectors, debug-only
fault injection and unchanged dependencies. No new external input surface.
The benchmark probe confirmed the SDK configuration, compiler, assembler,
linker and linked text reader. The 512-wrapper workload compiled on host.

## Independent checks

`make gate BASE=f6893613` passed the selected `make check` leg (196 Rust
test groups). `make site-check` and the four `docs_guide_spec_test` checks
passed after the limitations updates. These are baseline results.

The semantics reviewer initially withheld approval on PF-004 and PF-007.
After the changes to the verifier and permanent mutations, the reviewer
signed off against spec 17 §§4–6, including the origin and recipe dependencies.

The #110 control still emits a nested `eat(clone(stringOf(...)), 1)`
expression without an inner storage slot. This is a known lowering gap,
not evidence of an adopted inner value. The verifier checks the lifetime
of concrete IR places; it cannot prove the absence of an unmaterialized
temporary. Do not silently change the expression or suppress a failure
for an existing place.

The architecture reviewer and independent challenger agreed that #305
includes the flat loop's shared exit. The `step()` variant leaks on both
the false test and a taken break. With an empty step the taken break
already cleans up inline. ST-12 covers both renderings. Both reviewers
confirmed that the lent-pin deletion now runs after verifier construction
(ST-08). The challenger also confirmed pending-result guard and fill order,
statement versus expression range clearing, declared-only frame warnings
and proof of comparison activation on each replay route.

## PF-017 — owner decision

The architecture reviewer withheld sign-off on #291 alone. A `String`
widened to `str` creates a loan (`spec/16-borrow-rules.md:51–57`).
`own/call.rs:1508–1515` selects a move-out by argument type and `take`
mode. `calls.rs:392–398` passes `cl_string_view(o)` and
`function.rs:917–921` clears `o`. This loses the only owner before its
normal cleanup. It is an existing IR place, unlike the #110 example.

| Strict host C99, AddressSanitizer with leak detection at `f6893613` | Result |
|---|---|
| Inferred `pick(s, o)` or explicit `pick<str>(s, o)` with `s: str`, `o = stringOf("o")` | 10 bytes leaked per run |
| Concrete `func pick(take v: str): void {}` called as `pick(o)` | Same 10-byte leak |
| `pick<String>(stringOf("s"), o)` | Clean; callee receives the owner |

**Recommendation:** authorize the additional C change only for this
widening, generic and concrete. Omit the erroneous owner clear, retain
caller cleanup after the last view use, and preserve real `take String`
transfers and source diagnostics. Test named and temporary owners, both
generic spellings, and the owning control with both helper modes. Check
that reintroducing a clear without an owning transfer fails verification.
Do not introduce a blanket release immediately after the call: an escaping
view may still need the backing. Keep #119 separate.

**Confidence:** high. **Hardening:** the architecture reviewer and
independent challenger agree that retaining the C would require weakening
RD-02's verifier guarantee. A loan cannot count as a transfer.

**Resolution:** the owner approved the correction on 2026-12-12 and asked
for it first. See [AR-02](00-ambiguity-register.md#ar-02--291-correction).
The architecture reviewer then signed off on three conditions:
`f6893613` stays the original baseline; phase 4 records the #291
discrepancy as baseline evidence; and ST-08 derives the loan from formal
and actual types, so an injected false clear fails verification. A
follow-up review found a generic specialization gap (`relay<T>` calling
`pick<T>` at `T = str`). The fix now handles that path too, and a paired
specification test covers both instances. The probes also exposed an
existing double free of a lent `T` argument before a fresh call argument
at `T = String`. It also occurs in the original compiler and is not related
to widening, so it was filed as #306.
