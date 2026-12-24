# Release Roadmap: v1.5.0 — B1 + G0

> **Feature**: v1.5.0 platform, correctness, and the first IR-gate batch
> **Status**: Released — v1.5.0 developer preview published 2026-12-11 from `85b2a246` (prerelease; v1.1.2 stays Latest). Linux acceptance passed every automated check; the in-person editor check and Windows acceptance were waived by the owner.
> **Created**: 2026-12-04
> **Implements**: —
> **CodeOps Artifact Schema**: 1
> **Baseline**: v1.4.1 (`a394a02d`), integration branch `develop`

## Overview

This is a release roadmap, not an execution plan. It fixes the scope, order, and
records for the next minor release; each workstream below gets its own plan and
preflight.

**v1.5.0 ships B1 + G0.**

- **B1** is work that is safe before the IR boundary (#147) lands.
- **G0** is the first gate batch: the deferred per-instance correctness checks.

The gate itself (G1–G4) and the post-gate speed/conformance batch (B2) are
recorded here so future releases keep the order, but they are **not** in 1.5.0.
The release number is a cut point, not a scope cap: if G1 is green before the
cut, it may join 1.5.0.

Delivery status lives on GitHub: the
[v1.5.0 milestone](https://github.com/OpenLorraine/clorraine/milestone/1) holds
the committed issues only, and the
[Clorraine Delivery project](https://github.com/orgs/OpenLorraine/projects/1)
tracks every open issue by Release (Committed, Candidate, Later) and Batch.

## Gate rule

#147 changes the contract for drops, lowering, and C emission. Work that touches
those surfaces before the gate is likely to be rewritten in G2–G4. For 1.5.0:

| Surface | 1.5.0 | Later |
|---|---|---|
| `compiler/cbackend/src/codegen/` — C shapes, names, declaration order, comparison and template emission | no | G4 |
| `compiler/front/src/own/` — move, drop, or lowering decisions | no | G2/G3 |
| `compiler/front/src/ir/` — expression shapes | no | G3/G4 |
| `compiler/front/src/sema/`, `parse/`, `types/`, `consts/` — diagnostics and front-end rules | yes | preserved |
| `compiler/runtime/` shims, `stdlib/`, driver, installer, VS Code, docs, tests | yes | yes |

G0 adds diagnostics and fixes path checking in the existing instance audit.
It may remove a false rejection so the path reaches the existing emitter.
It does not change move, drop, lowering, or IR-contract decisions.

Owner-approved exceptions (b1-g0-completion, 2026-12-09/10): the `own/` route
that lowers a recorded `assert`/`panic` dot call through the free forms'
helpers, and one `codegen/function.rs` guard so a callable field named
`assert` or `panic` is called (AR-18, widened by PF-008); the `own/` read walk
over every store index before the right-hand side (AR-44, extended). Each
keeps the C of every program that stays accepted unchanged, except the guard's
field calls, which emitted the intrinsic before.

For the Candidate close-out (owner, 2026-12-11), the approved ownership
exceptions are the concrete `cstring` panic receiver read and one ordinary RHS
read walk for explicit raw-dereference stores. See
[AR-04 and AR-05](../v1.5.0-candidate-closeout/00-ambiguity-register.md) for the
accepted-program emission boundary and the stop conditions.

## Accepted 1.5.0 scope

### B1 — before the gate

| Area | Work |
|---|---|
| Test integrity | R8 (#47): fuzzer generators for calls, owned values, generics, module data, and identifiers; behavioural gates |
| Platform and course | #99 Workbench repaint/resize; #100 A500 launch workflow; #101 ADF packaging (conditional); #145 raw DMA; #95 interrupt-fault path; #146 clipboard text; #142 menu pen; #153 colorwheel; #152 Windows Ctrl-C; #154 linker probe; #144 nix13 headers |
| Runtime speed | #85 fault writer without `printf`; #86 unused libamiga stubs; #87 16-bit integer formatting |
| Stdlib and runtime | #66 `readFile` error vs EOF (ruled: `-1` on a read error; done); #138 freestanding text |
| Front-end diagnostics | #215, #219, #222, #167, #228, #172, #176, #177, #193 (stack), #225 (narrowed), #226, #227 |
| Tooling and docs | NDK setup and diagnostics; docs/site; `amiga-course` rebase; #214 |

### G0 — first gate batch

| Issue | Check |
|---|---|
| #212 | Comparisons and unary operators on a type-parameter value |
| #213 | Mixed-sign arithmetic at an instance |
| #216 | Condition on a type-parameter value or its member read |
| #217 | Reject the float/integer mismatch; retain literal-fit checks |
| #199 | Diagnose a missing member through an inferred local |
| #203 | Check `unsafe` and index paths and unambiguously invalid dot calls |
| #220 | A literal compared with a rejected generic operation |

The owner confirmed the split on 2026-12-05. #199, #203, and #217 stay open
for their [post-G4 follow-ups](#after-g4--g0-follow-ups). The plan is
[per-instance-check-completion](../per-instance-check-completion/00-index.md)
(complete; [findings and close-out](../per-instance-check-completion/05-findings.md)).

### Conditional items

| Item | Condition | If not ready |
|---|---|---|
| #66 `readFile` | Ruled 2026-12-08 (`-1` on a read error, appendix §4.1); done 2026-12-09 | — |
| #97 Open VSX | Dropped by the owner 2026-12-08 | The Marketplace extension only |
| #101 ADF packaging | Bootblock provenance cleared | Drops to a later batch |
| Course integration | `amiga-course` rebased on `develop` | #99/#100 still ship; course follows |
| Windows acceptance | Owner ruling; recommend mandatory | Record the waiver in the release evidence |

### Out of scope for 1.5.0

G1–G4, R12, R13, R14, R11, #198, #202, #148, #149, #75, #158, #15, macOS.
These are gate or B2 work. #198 is deferred to G4 by the v1.4.1 ruling; #202 is
G2 ownership work.

## Batch ladder and release cuts

| Batch | Content | Exit rule | Cut | Status (2026-12-12) | Size |
|---|---|---|---|---|---|
| B1 | Safe pre-gate work above | No `own/`, `codegen/`, `ir/`, or emitted-C change | 1.5.0 | ✅ Shipped in 1.5.0. After [candidate cleanup](../candidate-cleanup/00-index.md): #264 Candidate, 8 Later | **L** remaining (#264 **M**) |
| G0 | Per-instance correctness above | Diagnostics and path checking; no direct emission or lowering changes | 1.5.0 | ✅ Shipped in 1.5.0; [leftovers](../g0-leftovers/00-index.md) and #294 done on `develop`. Breaking changes await a future minor. | #269 residual moves with G4; #297–#301 follow-ups |
| G1 | #147 phase 1: `clc`, `clc-front` (including ownership and IR), `clc-cbackend`; `clc-ir` waits for G4 | Opaque views and checked allowlist; emitted C byte-identical | 1.6.0 or later | ✅ [Backend boundary](../backend-boundary/00-index.md) done on `develop`; 2,133 identical comparisons; full verify passed | — (was L) |
| G2 | #147 phase 2: single-drop authority (R7) | Specialize in the IR; compare releases against the old emitter, verify concrete instances and remove backend drop decisions | 1.6.0 or later | ✅ [Single drop authority](../single-drop-authority/00-index.md) done on `develop` (`make verify` passed at `de9e09c0`): the plan decides every drop, release and emptying; ST-11 green; target guard +0.0%; 10 issues closed, #119 regression fixed, #336-#340 filed; remaining move decisions in #337 | — (was XL) |
| G3 | #147 phase 3: A-normal-form lowering | effects in source order; `spec/17-codegen.md` §2 ruling | 1.7.0 or later | ✅ Done on `develop` (2026-12-22): plan 38/38; #345 Slice 2 retired the remaining `Closure`/`ClosureCall`/`Text`/`TemplateBuild` carriers and backend helpers into synthetic calls plus concrete plan facts; final emission diff 2,133 identical / 0 differing; covering legs `check`/`ubsan`/`asan`/`corpus-amiga`/`differential` and `make verify` passed; closed #337/#46, the fixed G3 issues and #345. [plan](../anf-lowering/00-index.md) preflighted 2026-12-17 ([report](../anf-lowering/00-preflight-report.md)) | **X** |
| G4 | #147 phase 4: typed C printer (R6) | byte-identical until the switch; allowlist empty; #50 unblocks | 1.7.0 or later | ✅ [Typed C emission](../typed-c-emission/00-index.md) done on `develop` (2026-12-24, `make verify` and `make asan` passed at `5a1b20af`): one tree and one printer, `clc-cbackend` depends only on `clc-ir`; benchmark sizes and instruction counts unchanged; 26 issues closed, the rest re-batched with reasons | — (was XL) |
| Correctness | Batch issues G4 re-batches: per-instance typing, enum identity (#148), array lends (#123), check formula (#111, #342), function-name receivers (#218), runtime helper names (#348) | owner, 2026-12-22: before B2; the silent wrong results first (#123, #148, #199, #217, #245, #348) | after G4 | ⬜ Next (T-15) | **XL** until planned |
| B2 | R12, R13, R14, R11; emission fixes; #75, #158, #15 | benchmark floors; full gate | next minor after G4 | ⬜ After the correctness batch; 25 open | **XL** |

Size is the remaining work, measured in CodeOps plans: **S** a trivial task or mini-plan (up to about 5 tasks); **M** one small plan (about 10–15 tasks); **L** one full plan (about 20–40 tasks, like [g0-leftovers](../g0-leftovers/00-index.md)); **X** two or three plans or a multi-phase plan; **XL** a program of several plans with its own release (like 1.5.0, nine plans).

The cut points are communication and acceptance boundaries, not caps. Adjacent
batches may be combined when green. The order is fixed: no B2 work before G4,
and no G1–G4 work before B1+G0 is green.

## Plans

| Plan | Scope | Status / prerequisite |
|---|---|---|
| [test-and-gate-integrity](../test-and-gate-integrity/99-execution-plan.md) | #47 (R8: fuzzer and gate reach) | Done 2026-12-08: 6/6; #47 closed; #238, #239 filed |
| [per-instance-check-completion](../per-instance-check-completion/00-index.md) | G0: #212, #213, #216, #220 and the diagnostic/path parts of #199, #203, #217 | Done 2026-12-07: 31/31, `make verify` + `make asan` passed ([findings](../per-instance-check-completion/05-findings.md)) |
| [a500-course-workflow](../a500-course-workflow/99-execution-plan.md) | #99 and #100 | Done 2026-12-08: 6/6; both closed; the course-side rerun waits for a released installer; gate stall tracked in #242 |
| `amiga-runtime-fixes` | #145, #95, #146, #142, #153 | Merged into runtime-size-and-format; all closed 2026-12-08 |
| [runtime-size-and-format](../runtime-size-and-format/99-execution-plan.md) | #85, #86, #87, #142, #145, #95, #146, #153 | Done 2026-12-08: 12/12; all closed; `make verify` passed |
| [b1-small-fixes](../b1-small-fixes/99-execution-plan.md) | #138, #154, #144, #214, #152 | Done 2026-12-08: 11/11; all closed |
| [front-end-diagnostics](../front-end-diagnostics/00-index.md) | #215, #219, #222, #167, #228, #172, #176, #177, #193 (stack), #225 (narrowed), #226, #227 | Done 2026-12-07: 44/44; close-out gate + `make asan` passed; #193 stays open for B2 |
| [v1.5.0-candidate-fixes](../v1.5.0-candidate-fixes/00-index.md) | #240, #234, #66, #241, #103, #194, #224, #229, #230, #231, #232, #233, #235, #236, #237 | Done 2026-12-09: 37/37; fourteen fixed; #236 deferred to G4 by the owner (AR-21); close-out `make gate` (asan + verify) passed; follow-ups filed #244–#258 ([findings](../v1.5.0-candidate-fixes/05-findings.md)); deferred #242, #101, #238, #239, #243 (G4) |
| [b1-g0-completion](../b1-g0-completion/00-index.md) | G0: #258 (narrowed), #244, #246–#250, #252; B1: #126, #127, #105, #107, #256, #39, #257, #251; #92 (WS5-015, -019, -020, -021), #93 (WS6-003, -005), #88 (WS0-001) | Done 2026-12-10: 40/40; close-out review and close-out `make gate` (asan, verify, site-check) passed; 14 issues closed, #92 and #88 closed, #93 ticked. Owner: fix the Candidate set (#269, #270, #271, #280, #281 after its spec ruling, #282) before `release-1.5.0`. Follow-ups #259–#280 filed ([findings](../b1-g0-completion/05-findings.md)) |
| [v1.5.0-candidate-closeout](../v1.5.0-candidate-closeout/00-index.md) | #269 concrete `cstring`, #270/#262, #271, #280, #281, #282/#265, #264 documentation and #275 registry | Done 2026-12-11: 28/28 verified; the close-out gate (asan, full verify, site-check) passed on `50a5a4c6`. #281 is verified on the emulated A500/KS1.3 `dma-control` readback (FS-UAE). #262, #265, #270, #271, #275, #280, #281 and #282 are closed; concrete #269 is fixed; #264 is documented and stays open for runtime clipping. Follow-ups #283–#288 are filed. Handed off: installer acceptance and publication follow here. Generic #269 stays open with #203. |
| [v1.5.0-candidate-followups](../v1.5.0-candidate-followups/00-index.md) | #283 (diagnostic stopgap), #284, #287, #288 | Done 2026-12-11, 13/13: #284, #287, #288 closed; #283 stopgap landed, open for G2; close-out gate passed on `a8c863a2`. The owner chose this batch after the close-out. #289 and #290 are recorded residuals. |
| `open-vsx` | #97 | Dropped by the owner 2026-12-08 (closed as not planned) |
| `release-1.5.0` | version, docs, site, acceptance | all of the above |

The names are working names; `make-plan` may split or merge them.

## Definition of done

- Every B1 and G0 plan complete, with phase reviews clean of critical and major
  findings.
- `make check`, `make asan`, `make ubsan`, and `make verify` green.
- Runtime-speed measurements recorded; no scored benchmark regression beyond the
  1% guard.
- Linux acceptance recorded; Windows acceptance recorded or explicitly waived
  by the owner.
- `CHANGELOG.md`, `RELEASE-NOTES.md`, `docs/`, and `site/` updated; minor release
  blog post written; known limitations re-evaluated.
- Version bumped in `compiler/Cargo.toml`, `Cargo.lock`,
  `tools/vscode/package.json`, and `package-lock.json`.
- Tag on `develop`; `main` fast-forwards to the release commit.
- `RELEASE.md` updated to freeze and tag `develop`, not `main`.

## Risks

| Risk | Guard |
|---|---|
| B1 grows into codegen work | The gate rule above; review each plan's file list before execution |
| G0 drifts into lowering | Diagnostic-only scope; no `needs_drop`/`maybe_owns` changes |
| Course blocks the release | #99/#100 are must-haves; #101 and the course lessons can follow |
| Open VSX/token delay | Ship the Marketplace extension; Open VSX joins a later cut |
| Windows acceptance waived again | Decide before the candidate; record the evidence |
| Public speed promise slips | State in the release notes that B2 follows the IR gate; runtime wins ship in 1.5.0 |

## Record for future versions

Keep this section current. It is the cross-version memory of what was deferred
and why.

### Deferred to G2 — ownership and drop

#149, #157, #183, #202, #119, #121, #122, #134, #135, #136, #139, #140, #131,
#123, #124, #129, #130. These are the shapes that depend on the single-drop
authority; fixing them earlier would be rewritten.

G2 outcome (2026-12-16): #183 fixed and closed with #291, #303, #304, #305,
#322, #324, #330, #333 and #335. The rest were reproduced and re-batched with
a reason in `../single-drop-authority/05-findings.md` ("Re-batch reasons"):
missing temporary owners, evaluation order and the remaining backend move
decisions (#337) go to G3; view escapes and loan judgments (#119, #121, #122,
#135, #149, #120, #124, #131) are Later; #123 goes to G4.

### Deferred to G3 — evaluation order and lowering

#128, #132, #133, and the remaining order/temporary cases the A-normal-form
batch covers. `spec/17-codegen.md` §2 needs a ruling before this batch.

### Deferred to G4 — C emission and names

#198, #148, #221, #223, #218, #125, #151, #179, #181, #190, #178, #236, #245. These change
emitted C or declaration order and are replaced by the typed printer. #236 (generic
pointer arithmetic at a `raw` instance) and #245 (a generic sum emitted in one operand's
type) need the per-instance result typing; the owner deferred #236 on 2026-12-09.

### Deferred to B2 — speed and conformance

R12 module fills and footprint (#68, #180), R13 templates and `Array` (#84,
#83), R14 compile-time scaling (#82, #156, #200, #159, and the #193 time cost and enum→enum chains), R11 vbcc limits (#80, #81),
`str` slice (#75), `embed` (#158), and the 68020/FPU profile question (#15).

### After G4 — G0 follow-ups

| Issue | Remaining work |
|---|---|
| #199 | Carry the inferred local type to C emission so a valid read through the local builds and runs; today the local is emitted as `i32`, so a struct member fails the C build and a float member is silently truncated. |
| #203 | Resolve valid opaque-receiver dot calls before emission; discover the generic instance and use its signature and symbol. |
| #217 | Propagate the valid arithmetic result type to its destination and the emitter so the unsigned cases type-check and build. |
| #269 (generic residual) | Revisit bare `T.panic()`, opaque-member `assert`, and instance callable-field precedence with #203 when per-instance callee identity can reach lowering. The concrete `cstring` fix is a v1.5.0 prerequisite. |

### Filed by b1-g0-completion

Follow-ups and pre-existing defects the plan's reviews found, each in the
project Inbox with a proposed release and batch: #259–#266 (checker and
runtime residue found in phase 1; #267 was fixed in the plan), #268 (`panic` does not end a path), #269 (dot `assert`/`panic`
residue), #270 (intrinsic arity), #271 (raw-dereference store right-hand
side), #272 (2 GiB transfers), #273 (freestanding m68k float link), #274
(ASL leading `/`), #275 (registry 2.04), #276 (exit frees a playing sample),
#277 (libnix hides a failed seek), #278 (vbcc folds `x / x`), #279 (vbcc
end-of-file read), #280 (generic condition over member arithmetic), #281
(`setDma` register layout; spec ruling), #282 (a path continued past
`std.mem.Box`). #258,
#247, and #217 stay open, narrowed.

### Closed by g0-leftovers (2026-12-12)

The [G0 leftovers](../g0-leftovers/00-index.md) plan closed #247, #258, #260, #266, #286, #290 and #292 with check-only changes and narrowed #269 to its post-G4 residuals (shape 3, `c.m.panic()`, indexed receivers). It filed #293 (generic-body twin of #290, G4), #294 (prefix on an inner store base), #295 (`q.id()` on a judged local, G4) and #296 (a flaky driver test), and recorded more #203 and #199 shapes. Accepted programs keep byte-identical C.

### Closed by candidate-cleanup (2026-12-12)

The [candidate cleanup](../candidate-cleanup/00-index.md) plan closed #296 (flaky driver test), #294 (store `unsafe` prefix judged as the read; Breaking, also raw element stores), #261 (volatile intrinsics as dot calls) and #263 (exact `textWidth`, proven on A500/KS1.3). It filed #297, #298, #299, #300 and #301, and commented #150 and #199-family limits. #264 stays a B1 Candidate.

### Standing rules

- Do not start G1–G4 until B1+G0 is green.
- Do not start B2 until G4 is green and the correctness batch after it is done (owner, 2026-12-22).
- Do not add new emitted-C text pins before G4; use behavioural tests.
- Do not change drop or lowering decisions before G2/G3.
- The public speed promise is B2, not 1.5.0. Say so in release notes and on the
  site roadmap.
