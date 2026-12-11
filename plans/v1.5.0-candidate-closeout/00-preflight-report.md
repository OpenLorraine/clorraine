# Preflight Report: v1.5.0 Candidate close-out

> **Status**: ✅ PREFLIGHT PASSED — all 18 findings resolved
> **Iteration**: 3 — full initial scan, full correction rescan, and bounded rescan of the reopened compiler finding
> **Audit target**: `plans/v1.5.0-candidate-closeout/`, the eight authored files below
> **Code baseline**: `fec22d5997ce7ee5b03d8f4d663c2d97e6b001e6` on `develop`
> **Independence**: uniform-effort; five initial reviewers, a blind challenger, two iteration-2 reviewers, and a targeted iteration-3 reviewer; inherited model and fresh contexts
> **Scope**: Strict; AR-01–AR-11 govern. The owner authorized corrections to the audited plan. Context files supplied evidence; roadmap and release-index links record the result.
> **Auto-design**: Policy v1, root invocation `preflight-v1.5.0-candidate-closeout-2026-12-11-fec22d59`
> **Last updated**: 2026-12-11

| Audited file | Scan-start Git blob | Passing Git blob |
|---|---|---|
| `00-ambiguity-register.md` | `4ca79cc09e7275afbacfdecd8880f4d419594cb5` | `1f83e99a7246daa43bf783043216d31dc480a5a4` |
| `00-index.md` | `3a65d8edc0ae1cb2c17ad535946a0152a8299dbf` | `2d7d03055c5a358350c09a8abd934fde37fb591c` |
| `01-requirements.md` | `33e163019a613af114096cb698b4eae2d18b0213` | `e3d0ff9b1df8705e74ad6b20f4ac4fc94a71f7bb` |
| `02-current-state.md` | `ecd5807ac2451e036915e67a26b0a84d8d409e50` | `293b0094de2307a9043d0662c2e667e69097af58` |
| `03-01-compiler-checks.md` | `88b32725fda510949beed028dc58f12b68982466` | `af1077ab5d5011b0eabfb7520114add348844589` |
| `03-02-amiga-corrections.md` | `ee768ac308e415d88cc0226d9905f1eefeec90dc` | `e11ccee8c31d012fa761ccd4a825313406d7efaa` |
| `07-testing-strategy.md` | `9a2a0a4a4cff18069ea1ac1ec6213738457f31be` | `d90a55e2c19dbeb10878e9da3e3f4b53bf8a638e` |
| `99-execution-plan.md` | `5058828c49aeb5b007e6c22f47e6420f607cefca` | `274c750efd064123bcf264d75da2d96a24f5dccb` |

## Codebase context

Clorraine is a std-only Rust workspace with a shared front end, C99 emission,
an embedded standard library, and m68k Amiga SDK verification. The plan opens
four phases for the owner-approved issues; #269 is partial. Publication, version
bumps, installer acceptance, generic callee identity, IR changes, and graphics
runtime clipping are outside the target.

- **Compiler:** `compiler/src/analysis.rs` sequences sema and ownership;
  `sema/{expr,call,ops,stmt,items}.rs` and `consts/mod.rs` judge source forms;
  `own/{expr,call_check,instance_check,statements}.rs` checks reads and
  instances; `codegen/{function,types}.rs` uses the recorded operand types.
  The frozen Chapters 04, 05, 14 and 17 and the existing B1/G0 suites are the
  diagnostic, evaluation-order and emission reference.
- **Amiga:** `stdlib/std.amiga.{custom,graphics}.clo`, the hosted-amiga
  shims, `docker/scripts/a500-fault-cleanup-smoke.sh`, the MMIO corpus,
  `tools/amiga-sdk/registry{,_test}.sh`, and `docs/amiga-sdk/{bundles,registry}.tsv`
  establish the hardware, drawing, and capability metadata boundaries.
- **Delivery:** `Makefile`, `docker/compose.yaml`, `tools/gate/gate.py`,
  the FS-UAE runners, the [release roadmap](../v1.5.0-release/00-index.md),
  [previous close-out](../b1-g0-completion/99-execution-plan.md#phase-5-close-out),
  and GitHub issue bodies are context. The roadmap and release index also
  had pending authoring edits at scan start.

The structural check resolved 32 local links and matched 10 owner-confirmed
AR rows, 22 test cases and 35 task checkboxes (10/8/12/5 by phase). All three
implementation phases place test authoring and baseline evidence before
implementation. The two new Rust suites and the new guest fixture are future
deliverables with existing entry points for their runners. The CodeOps
progress parser confirms 0/35 tasks complete.

## Domain checks and baseline verification

| Lens | Evidence |
|---|---|
| Compiler and language | Frozen condition/evaluation rules in `spec/05-statements.md:79–85` and `spec/04-expressions.md:51–66`; diagnostic precedence, generic instantiation, callable-field lookup, constant folding, read order, and strict C compatibility. See PF-001–PF-006 and PF-011. |
| Concurrent verification | Review-session limits, clean source/build snapshots, and attribution of display and network evidence from processes sharing the SDK host. See PF-008–PF-010 and PF-012. |
| Data and artifact compatibility | `2.04` extends the existing TSV vocabulary without changing its columns or invalidating old input. Both validators and renderer paths need proof. Preserve goldens, test-ROM evidence, and case identity. See PF-007, PF-009, and PF-012–PF-014. |
| Amiga platform | Hardware register contract from the Amiga Hardware Reference Manual, OCS/KS1.3 guest path, V37 library floors versus tested ROMs, and manual public claims. See PF-007 and PF-012–PF-015. |

| Check on the baseline | Result |
|---|---|
| `./spec/check.sh` | Passed: 27 files, 121 compile-fail fixtures |
| `tools/amiga-sdk/registry_test.sh` | Passed: 82 capabilities, 11 bundles |
| `make gate-test` | Passed: 22 selector tests |
| `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test -- --test-threads=1"` | Passed: 26 tests |
| `make -C docker exec CMD="cargo test --test amiga_protocol_spec_test -- --test-threads=1"` | Passed: both baseline inventory and cross-build tests |
| Gate selection over proposed paths | Phase 1: `check + ubsan` before any ownership-read edits; phase 2: `check + ubsan + asan`; phase 3: `verify`; close-out: `asan + verify`. Keep the explicit `site-check` fallback for site Markdown. |
| `make gate` against the scan-start worktree snapshot | The plan-only report selects no executable leg. |
| Bounded `clc`/strict C and registry probes | Confirmed the source and build behavior cited in the findings. Raw-store rejection cases were compile-only. Neither the new guest fixture nor a release candidate has been built or booted. |

## Scan by dimension

| # | Dimension | Findings |
|---|---|---|
| 1 | Ambiguities | PF-002 |
| 2 | Implicit assumptions | PF-003, PF-010 |
| 3 | Logical contradictions | PF-001, PF-002, PF-006, PF-008 |
| 4 | Completeness gaps | PF-002–PF-005, PF-007, PF-011–PF-013, PF-016 |
| 5 | Dependency issues | PF-005, PF-007, PF-009 |
| 6 | Feasibility concerns | PF-001, PF-006, PF-008–PF-010 |
| 7 | Testability | PF-001, PF-003–PF-006, PF-008–PF-009, PF-011–PF-012, PF-014–PF-018 |
| 8 | Security blind spots | PF-010, PF-016 |
| 9 | Edge cases | PF-002–PF-003, PF-010, PF-012, PF-016–PF-017 |
| 10 | Scope creep | None beyond the contradictory acceptance cases in PF-001 and PF-006. No approval is needed for additional machinery because the proposed resolutions reuse existing paths. |
| 11 | Ordering and sequencing | PF-007–PF-009, PF-014, PF-018 |
| 12 | Consistency | PF-013 |
| 13 | Codebase alignment | PF-001–PF-018 |

| Severity | Count | Status |
|---|---:|---|
| Critical | 0 | — |
| Major | 14 | Resolved |
| Minor | 4 | Resolved |

## Major findings

### PF-001: Opaque projected `panic` cannot meet the strict C acceptance claim 🟠

**Dimensions:** Contradictions, feasibility, testability, codebase alignment.\
**Location:** `07-testing-strategy.md:7–11,19`; `03-01-compiler-checks.md:11–17`.\
**Evidence:** The baseline accepts text messages projected from an opaque
`c: T`, but both `String` and `cstring` probes emitted an `i32` panic message
temporary and failed strict C. `compiler/src/codegen/function.rs:1449–1475`
renders the recorded operand type; `compiler/src/codegen/types.rs:176–180`
falls back to `i32` for unknown types. A direct `m: T` and a field declared
`m: T` in `Holder<T>` passed strict C for text instances.

**Resolution:** Keep opaque projections as incompatible-message rejection
tests; use the two buildable shapes as positive controls. Record the opaque
text projection's existing emission limitation. Requiring it to build would
need per-instance expression typing in the emitter, outside the approved
diagnostic-only design.

### PF-002: Intrinsic error precedence crosses a stage boundary 🟠

**Dimensions:** Ambiguities, contradictions, completeness, edge cases, codebase alignment.\
**Location:** `00-ambiguity-register.md:19–20`; `03-01-compiler-checks.md:11–23`;
`07-testing-strategy.md:18–19,26`.\
**Evidence:** An unsupported nullable handle fits both proposed message
errors. For an invalid condition and a nullable text message,
`compiler/src/analysis.rs:153–160` stops before ownership if sema reports an
error. `compiler/src/sema/call.rs:1452–1501` also records `c.assert(1)` for
bare `T` as an intrinsic before the condition is checked per instance. The
deferred callable-field case currently reports `E10218`; an eager `E10200`
would suppress it. The baseline reports `E10010` for `null.assert("m")`;
`sema/expr.rs:57–60` represents that literal with an unknown kind and the
ordinary dot-intrinsic path returns early.

**Recommendation:** Apply the existing stage cutoff. At a message use, report
`E10012` for untyped `null`, `E10200` for an unsupported message type, then
`E10010` for an eligible explicitly nullable type without narrowing. For a
bare-`T` assertion, judge the condition before its message at the instance:
pin `E10218` for the deferred field case and `E10200` for a Boolean instance
with the same scalar message. Use a diagnostic route limited to null-shaped
dot assertions to preserve the `E10218` free-form parity. The comparable
generic length check orders type before narrowing at
`compiler/src/own/instance_check.rs:3375–3403`. An alternative is to give
explicit nullability priority over base-type rejection, but that changes the
first diagnostic from the analogous existing rule. Reporting ownership errors
after a sema failure would require a wider change to the checker contract.

**User decision:** The owner replied “I confirm and approve the corrections,
proceed.” on 2026-12-11. The recommended precedence and the legacy generic
primary diagnostic are recorded in AR-11.

### PF-003: A recorded operation does not establish an intrinsic receiver 🟠

**Dimensions:** Implicit assumptions, completeness, testability, edge cases, codebase alignment.\
**Location:** `03-01-compiler-checks.md:29–38`; `07-testing-strategy.md:23–24`.\
**Evidence:** Arithmetic can produce `raw S`
(`compiler/src/sema/ops.rs:1617–1638`), and a field on `S` wins dot lookup
(`compiler/src/sema/call.rs:1843–1860`). A baseline raw-pointer plus generic
offset probe strict-built as an ordinary field call. Separately, a missing
projection can bypass the arithmetic rejection record
(`compiler/src/own/instance_check.rs:3906–3946`); the condition audit's
operation-with-no-rejection fallback assumes `i32` (`:4592–4607`). A
provisional result such as `c.v + 1` can already report `E10218` in sema,
which cannot prove that the error now occurs per instance.

**Resolution:** Require an actual operation result; keep the condition
judgment for a typed operator rejection and suppress it for an untyped
operator error or missing projection. Preserve ordinary call behavior when
the declaration already resolves and lowers it correctly. Finding a
callable field only at the instance cannot override the declaration's
lowering or turn a prior rejection into acceptance. Require separate
controls for both failure paths, both raw-field cases, and a provisional
sum with an invalid instance. Include `do`/`while` and three-clause `for`
as required by `spec/05-statements.md:79–85`. A broader generic resolution
change exceeds the recorded #269/#203 boundary.

### PF-004: Composed generic messages escape the proposed type check 🟠

**Dimensions:** Completeness, testability, codebase alignment.\
**Location:** `03-01-compiler-checks.md:11–17`; `07-testing-strategy.md:19`.\
**Evidence:** The plan defers direct parameters and projections, but sema may
give a recorded arithmetic expression an unknown or provisional type
(`compiler/src/sema/ops.rs:906–943`). With integer fields,
`panic(c.v + c.w)` reached the C compiler and failed there;
`true.assert(c.v + c.w)` built. With a Boolean field, the arithmetic already
reports `E10222`. The instance audit can resolve the recorded operation
(`compiler/src/own/instance_check.rs:4215–4300`).

**Resolution:** Reuse the existing operation-result judgment for resolved
intrinsic message uses. Require the numeric-instance `E10200` and a separate
untyped-operator control without a dependent message error. Preserve the
approved raw-pointer allowance for free `panic`. Include a raw-plus-literal
control: the current resolver's literal branches only return integer results
(`compiler/src/own/instance_check.rs:4276–4295`). Judging the declaration's
provisional type cannot cover both the accepted and failed-operation branches.

### PF-005: Continued enum paths also reach the constant folder 🟠

**Dimensions:** Completeness, dependency, testability, codebase alignment.\
**Location:** `01-requirements.md:12`; `03-01-compiler-checks.md:39–45`;
`99-execution-plan.md:54`.\
**Evidence:** `compiler/src/sema/items.rs:255–275,433–465` folds enum
initializers and array extents outside the planned ordinary value and call
walks. `compiler/src/consts/mod.rs:510–517` folds the last segment of a
local enum path. Baseline probes with an enum initializer and an array
extent both strict-built using a continued path.

**Resolution:** Add the existing constant validation paths to R5's
implementation and red/green tests. Reject before using the folded value,
with `E10212` from the same name judgment and valid constant controls. Keep
the prior qualified-label and #259 oracles. Merely returning `NotConstant`
would change the error class and leave the selected-member defect implicit.

### PF-006: Valid enum control spellings include known emission failures 🟠

**Dimensions:** Contradictions, feasibility, testability, codebase alignment.\
**Location:** `07-testing-strategy.md:7–11,21`; `03-01-compiler-checks.md:39–45`.\
**Evidence:** Aliased and module-qualified valid enum reads pass baseline
sema, but baseline strict C rejected the emitted alias and module names.
Module-local and plain imported controls built. The judgment-only type
contract is in `compiler/src/sema/expr.rs:325–356`; the prior
AR-39 ruling in the [prior ambiguity register](../b1-g0-completion/00-ambiguity-register.md)
and `docs/known-limitations.md:379` record the retained emission limitation.

**Resolution:** Keep all four spellings as rejection probes for continued
paths. Use module-local and plain imported reads for the positive strict-C
checks; for aliased and qualified valid reads, check preserved baseline
acceptance and emission and refer to the recorded limitation. Repairing
alias/qualified C rendering would reopen existing out-of-scope work.

### PF-007: The A500 fixture is missing from the mandatory protocol inventory 🟠

**Dimensions:** Completeness, dependencies, ordering, codebase alignment.\
**Location:** `99-execution-plan.md:97–101,112–118`; `07-testing-strategy.md:46–51`.\
**Evidence:** The plan adds `examples/robustness/protocol/dma-control.clo`
but `compiler/tests/amiga_protocol_spec_test.rs:19–37,175–188` asserts exact
equality between its profile inventory and the `.clo` files on disk.
`Makefile:68–74,327–340` runs that workspace suite before the guest gate.
The inventory also drives the strict debug and release builds
(`amiga_protocol_spec_test.rs:144–171`); the generated guest build on
`docker/scripts/a500-fault-cleanup-smoke.sh:181–188` omits `-Werror`.

**Resolution:** In 3.1.1, register `dma-control.clo` in the existing inventory
on its A500 `Amiga13` profile, keeping every existing row and assertion.
Run that build proof with the fixture. The red assertion remains the guest's
readback mismatch against the old wrapper. The only other approach would
relocate the fixture out of the protocol inventory and lose its established
strict-build path.

### PF-008: A red checkpoint cannot pass the plan's task gate 🟠

**Dimensions:** Contradictions, feasibility, testability, sequencing, codebase alignment.\
**Location:** `99-execution-plan.md:18–23,45–55,73–81,99–114`;
`07-testing-strategy.md:53–56`.\
**Evidence:** The plan declares no `Task verify` override or test map.
`.opencode/skills/exec-plan/execution-protocol.md:110–136` then runs the
phase gate at task time and leaves any failed task at `[~]`. `Makefile:68–74`
runs the newly added Rust and registry tests before a later fix task can
make them green. The intermediate registry renderer/coverage change also
fails `tools/amiga-sdk/registry_test.sh:30–34`; updating the DMA overlay
before its layout pin fails `compiler/src/types/table/sizes.rs:889–898`.

**Resolution:** Author and verify the expected red against baseline source
in scratch. Define validated task checks and land each focused regression
with its fix in a green checkpoint. Keep the renderer, TSVs and generated
coverage together. Run focused DMA green, refresh the intended layout change,
then run workspace checks. Include any now-stale limitations and user-facing
documentation in the green checkpoint that changes their behavior. The
phase and close-out gates stay intact. Committing a deliberately failing
workspace or weakening the suite would break the execution contract.

### PF-009: The red input and the gated candidate need distinct Git snapshots 🟠

**Dimensions:** Dependencies, feasibility, testability, sequencing, codebase alignment.\
**Location:** `99-execution-plan.md:47,75,101`; `07-testing-strategy.md:60–68`.\
**Evidence:** New tests and the guest fixture do not exist on the baseline
tree. `tools/gate/gate.py:367–408` also needs a resolvable `BASE` tree and
consults the executing checkout's index and untracked paths. A filesystem
export can lack Git entirely; a clone may omit the dirty-worktree baseline
object. An output-only copy cannot establish that the gate ran on the reviewed
candidate.

**Resolution:** Record the baseline sources plus only the new regression
assets for red. Separately materialize the exact candidate in a disposable
Git worktree with access to the recorded baseline tree and separate build
outputs. Match its source inventory and a dry-run leg selection before the
run; compare it to its immutable pre-run tree afterwards, allowing only the
two declared RTG output paths. An export that runs a manually chosen leg list
does not verify the plan's selector contract.

### PF-010: Filesystem isolation leaves the gate's display and peer shared 🟠

**Dimensions:** Implicit assumptions, feasibility, security, edge cases, codebase alignment.\
**Location:** `07-testing-strategy.md:58–74`; `99-execution-plan.md:101,110,116,127`.\
**Evidence:** `docker/scripts/a500-boing-smoke.sh:70–79,151–168` can select
the topmost FS-UAE window on the SDK desktop display. The A500 fault-cleanup
runner chooses a host X socket before opening Xvfb and removes it on cleanup
(`docker/scripts/a500-fault-cleanup-smoke.sh:147–159,253–265`). The A1200
add-ons gate starts a peer on host port 12345 (`a1200-addons-smoke.sh:41,196–235`)
and checks the guest output (`:303–323`); a competing peer can answer even
when the candidate's peer cannot bind.

**Resolution:** Use a private display and authorization file for the display
capture legs, reserve the host emulator lane across the focused and full
runs through cleanup, and confirm the candidate's fresh echo log recorded
the five-byte exchange. This uses the existing runner modes and makes the
evidence attributable; a copy of the source tree alone cannot isolate host
resources.

### PF-011: The selected gates cannot prove the changed cases on all affected profiles 🟠

**Dimensions:** Completeness, testability, codebase alignment.\
**Location:** `07-testing-strategy.md:7–11,40–51`; `00-ambiguity-register.md:24`.\
**Evidence:** Phase 1's listed paths select `check + ubsan` unless an
ownership-read path adds ASan; phase 2 selects `check + ubsan + asan`. The
close-out `verify` builds fixed shapes, corpus programs, and runtime-fault
inputs (`docker/scripts/bench-shape.sh:25–49`, `corpus-amiga.sh:42–62`,
`run-fault-amiga.sh:59–68`). These gates do not show that the new `cstring`
or raw-store cases themselves pass the relevant strict C builds.

**Resolution:** Name a small case/profile matrix and exact existing strict
build commands in ST-21. Include the `cstring` dot/free twins and accepted
raw-store controls wherever the fixture's dependencies are admitted. Use
heap-free controls on freestanding, and distinguish strict build-only from
runtime evidence. A full rebuild of unrelated examples cannot substitute
for this assertion; a new cross-profile runner is unnecessary.

### PF-012: The DMA red result must prove the register check actually ran 🟠

**Dimensions:** Completeness, testability, edge cases, codebase alignment.\
**Location:** `07-testing-strategy.md:32,41`; `99-execution-plan.md:99–101`.\
**Evidence:** The gate emits a failure marker via AmigaDOS `IF FAIL`;
it does not recover the precise exit code
(`docker/scripts/a500-fault-cleanup-smoke.sh:218–225,407–423`).
`docker/scripts/fault-cleanup-walker.c:7–28` does not observe COPEN.
The [Amiga Hardware Reference Manual register summary](http://amigadev.elowar.com/read/ADCD_2.1/Hardware_Manual_guide/node002F.html)
defines DMACON as write-only, DMACONR as the readback with blitter status,
SET/CLR at bit 15, and COPEN at bit 7. A correct-looking readback cannot
rule out an extra read of DMACON or a write that leaves an already-matching
unrelated bit unchanged.

**Resolution:** Require the baseline's named enable-check mismatch after
the fixture establishes COPEN off, with successful restoration and a final
gate marker; only that mismatch counts as red. Require a unique success
line after both fixed transitions and live restoration readback, with
explicit guest returns 0/20 and the existing threshold marker. Compare
control bits `0x07ff` (`0x077f` excluding COPEN), preserving the actual
initial state independently of the seeded state. Keep `chip-io` last.
Use ST-21 to verify the wrapper's one 16-bit store in each branch, at
`$DFF096` with `$8080` or `$0080`, and absence of a read there. A second
runner is unnecessary; the existing A500 run and emitted code establish
different parts of the same contract.

### PF-013: The public Bundle 8 table would still claim Kickstart 2.0 🟠

**Dimensions:** Completeness, consistency, codebase alignment.\
**Location:** `03-02-amiga-corrections.md:39–49`; `99-execution-plan.md:108–109`.\
**Evidence:** `site/amiga/sdk-coverage.md:17–35` has a manual Bundle 8 row
at 2.0 and 4/4; `docs/amiga-sdk/coverage.md:16` already reports 5/5.
`site/amiga/index.md:14–21` and `site/amiga/profiles.md:22–24,70–80` group
Workbench, icon and expansion with 2.0+ modules without distinguishing
their V37 API floor from the 2.0 build profile.
`compiler/runtime/shim_hosted_amiga_20.c:14–17,98–102,365–368,453–456`
opens these libraries at version 37.

**Resolution:** Add the public Bundle 8 row (2.04, 5/5) and its derived
totals (82/82) to the metadata checkpoint; clarify the V37 API floor in the
Amiga overview and profiles pages while preserving the 2.0 build-profile
minimum and the tested-ROM evidence.
Extend ST-19 to compare the published claim with the generated coverage.
Regeneration alone cannot update the manual table.

### PF-016: The raw-store tests do not check the RHS dereference itself 🟠

**Dimensions:** Completeness, testability, security, edge cases, codebase alignment.\
**Location:** `07-testing-strategy.md:27–31`; `03-01-compiler-checks.md:54–59`.\
**Evidence:** The old helper reads each pointer operand without checking the
dereference (`compiler/src/own/expr.rs:5428–5441`). The normal evaluator
checks the dereference's `unsafe` scope and nullability (`:772–796`). On the
baseline, compile-only RHS probes accepted an unnarrowed nullable pointer
and a dereference outside `unsafe` after a prefix-`unsafe` projected target.
The ordinary-store twins reported `E10010` and `E10600`, respectively.

**Resolution:** Add both compile-only red cases and a narrowed, fully
`unsafe` strict-C control to ST-12–ST-16. Assert the RHS diagnostic location
and no C on rejection. The existing moved/unused local controls do not
distinguish ordinary dereference checking from a partial read walk.

## Minor findings

### PF-014: The registry red can stop before it tests the renderer 🟡

**Dimensions:** Testability, sequencing, codebase alignment.\
**Location:** `07-testing-strategy.md:34`; `99-execution-plan.md:100–101`.\
**Evidence:** `tools/amiga-sdk/registry.sh:40,240–242` rejects `2.04` before
rendering. A scratch registry with `2.04` in both TSV shapes confirmed both
baseline rejections, but those rejections say nothing about the missing
per-capability column.

**Resolution:** Use baseline-valid rows to test renderer output separately;
exercise each TSV's `2.04` vocabulary check without the other failing first.
On green, verify all ten named capability minima and the bundle row, the
V36/V39 and mixed-bundle controls, and preserved ROM evidence.

### PF-015: The amended MMIO examples have no compile check 🟡

**Dimensions:** Testability, codebase alignment.\
**Location:** `99-execution-plan.md:105–110`; `07-testing-strategy.md:40`.\
**Evidence:** The corpus exercises the actual wrapper, not the updated
documentation snippets. `spec/check.sh:2–8` does not compile Markdown
examples; the declaration table at `spec/appendix-stdlib.md:141–145`
already uses a `const` form inconsistent with `spec/grammar.ebnf.md:144–145`.

**Resolution:** Compile the corrected positive snippets in scratch,
including the appendix import and wrapper call. Align the adjacent
register-base example in the table, and preserve the deliberate negative
examples and immutable corpus source/output.

### PF-017: The `cstring` fixtures can select unrelated failures 🟡

**Dimensions:** Testability, edge cases, codebase alignment.\
**Location:** `07-testing-strategy.md:25–26`.\
**Evidence:** Returning a local empty `cstring` can fail with `E10035`; an
explicitly nullable struct owner can fail with `E10011`. The existing
receiver walker also serves `len`, whose empty-pointer rule is intentionally
different (`compiler/src/own/call_check.rs:360–402`). A newly recognized
concrete `cstring` receiver must use R1's `E10308` for excess written
arguments, rather than fall back to `E10212`.

**Resolution:** For the empty postfix twin, forward a caller-provided
`cstring` through an identity function. For an intermediate null check,
use a nullable raw pointer and a narrowed twin pointing at live storage.
Add the malformed-arity case and a `len` control. Use profile-appropriate
fault output/status and a fixture without `std.text` on freestanding
(`compiler/src/profile.rs:164`).

### PF-018: The raw-store controls can miss a skipped store or a reordered guard 🟡

**Dimensions:** Testability, ordering, codebase alignment.\
**Location:** `07-testing-strategy.md:28,30–31`.\
**Evidence:** The move/lend conflict report uses the owner move's event span
(`compiler/src/own/liveness.rs:299–321`), not the later view read. An older
owning-store test checks length only for equal-length strings
(`compiler/tests/conditional_projection_residue_spec_test.rs:10083–10101`).
The success-only trace also does not verify that a failing target guard
prevents the RHS from running (`compiler/src/own/expr.rs:1956–1963`).

**Resolution:** Pin `E10022` to the conflict at the owner move. Compare
replacement bytes under the existing sanitizer runner, and give the
sequencing test an out-of-range target whose RHS would fault if evaluated.
Require the target's `E11211` to win. A separate bounded baseline probe
strict-built and produced that fault first.

## Decision record

The objective for every delegated choice is to make the named release fixes
executable and verifiable within AR-01–AR-10. The common authority is
**AI — delegated by --auto-design**, policy v1, root invocation
`preflight-v1.5.0-candidate-closeout-2026-12-11-fec22d59`. The selected
resolutions preserve the approved behavior, compatibility, boundaries and
evidence; they choose the technical mechanism or test design. Evidence and
the alternative considered are above each decision. No finding is waived.

**Confidence:** High on the blockers and their boundaries; medium on the
exact placement of the generic nullable-message check (PF-002) and which
raw arithmetic receiver forms already lower correctly (PF-003). Focused
tests at those boundaries would resolve the implementation uncertainty.\
**Hardening:** Compared the smaller direct corrections with broader
alternatives. Expanding instance lowering, adding a new gate runner, or
repairing unrelated existing C emission would exceed the approved scope.
The challenger strengthened the raw-plus-literal control (PF-004), the
same-run echo evidence (PF-010), and the list of affected public minimums
(PF-013).\
**Challenger:** Converged on all 14 major findings, including the late
RHS dereference controls.

| Finding | Eligibility and decision | Strongest counterargument | Reopen if |
|---|---|---|---|
| PF-001 | In-scope test design: separate opaque rejection from buildable text controls. | Demonstrating runtime parity for opaque text would strengthen coverage. | The owner includes instance operand typing/emission in the release. |
| PF-002 | **Owner confirmed (AR-11):** message precedence, stage cutoff and legacy generic primary diagnostic. | Consistent message-first reporting could simplify the check. | The owner sets a different mixed-error or legacy-primary policy. |
| PF-003 | Judgment-only reuse: require the actual operation result, preserve ordinary declaration-resolved calls, and keep the existing diagnostic on previously rejected instance-only forms. | A numeric-only shortcut would be simpler to implement. | The checker can pass a resolved per-instance call to lowering, or a proposed repair would alter today's declaration-based lowering. |
| PF-004 | Judgment-only reuse: resolve the operation result before checking the message. | A blanket rejection of arithmetic messages would be smaller. | The audit cannot distinguish a valid raw-pointer result from a failed operation. |
| PF-005 | Scope-aware validation before a constant is trusted. | A local folder result check could avoid duplicating the value-side walk. | A constant entry point bypasses the selected validation or an existing label oracle changes. |
| PF-006 | Test case correction: preserve aliased/qualified baseline semantics without demanding a C fix. | Strict-building every valid spelling would simplify the test contract. | The existing qualified-name C rendering limitation is lifted. |
| PF-007 | Extend the existing protocol inventory and keep its assertions. | Moving the fixture avoids modifying the current list. | An existing fixture path can provide both exact inventory coverage and the same strict build. |
| PF-008 | Expected red in scratch; green worktree checkpoints and unchanged phase gates. | Red commits can show the development sequence more directly. | A validated task policy can represent expected red without stopping execution or committing a failing workspace. |
| PF-009 | Two reproducible inputs using the existing Git snapshot path. | A plain checkout export is cheaper to prepare. | The alternate runner can independently prove identical source, baseline visibility, selection and protected output. |
| PF-010 | Use existing private displays, an exclusive host run, and the candidate peer's evidence. | A full container/network rewrite could remove more shared state. | The runner binds per-run host state by default or an observed collision survives these controls. |
| PF-011 | Focused strict-build matrix using existing compiler commands. | The current full gate already demonstrates broad C build coverage. | An existing gate covers each exact accepted shape on the required profiles. |
| PF-012 | Exact failure/success witness plus emitted MMIO access check. | The guest readback alone is easier to operate. | The existing verification can establish the register access width, absence of reads, state restoration and baseline failure independently. |
| PF-013 | Correct public claims affected by V37 metadata in the same checkpoint. | Linking out to the generated table would avoid maintaining duplicated minima. | The public table becomes generated or a V36/37 API baseline changes. |
| PF-014 | Separate the vocabulary and renderer assertions; verify every amended minimum. | One matrix fixture is shorter than distinct baseline and new-value controls. | A combined fixture can prove both baseline failures separately and pin all amended rows. |
| PF-015 | Compile the revised positive examples using the existing compiler. | A review against the corpus sample is cheaper. | The exact Markdown snippets are already compiled in an existing check. |
| PF-016 | Add RHS dereference coverage within the ordinary-read ruling. | Moved-source cases prove that some RHS evaluation is occurring. | Existing immutable tests independently prove both same-path diagnostics. |
| PF-017 | Use controlled `cstring` fixtures and preserve sibling receiver behavior. | Fewer forms would make a more compact suite. | A simpler fixture proves the same empty, non-null, arity and shared-walker boundaries. |
| PF-018 | Assert observable content, exact diagnostic site, and guard precedence. | Length and a successful trace are simpler signals. | Existing tests already distinguish skipped stores and failure-path evaluation order on this raw-store path. |

## Iteration 2 evidence

The owner approved all 18 corrections on 2026-12-11, including the reserved
diagnostic decision in PF-002. The original findings above describe the
scan-start artifact; their line references are historical. The corrected
artifact has 28 tasks; spec authoring, verification of the expected red,
and green implementation remain separate.

| Checked directly | Result |
|---|---|
| CodeOps progress parser | 0/28 tasks; phase counts 7/7/9/5 |
| Plan structure and traceability | 11 resolved owner decisions, 22 ST cases, 4 covering gates, and all local plan/report links resolve |
| Disposable Git snapshot procedure | A detached test worktree reproduced the exact candidate tree, could resolve the dirty baseline object, and excluded the unchanged pre-existing file from the diff |
| ST-21 C commands, representative baseline controls | Host strict build and run, nix20 and nix13 strict builds, freestanding strict compile, and a generic raw-plus-literal `panic` strict build all passed. The baseline raw-store sample still reports its expected `W10000`. |
| `make -C docker exec CMD="cargo build --bin clc && ./target/debug/clc --version"` | Passed; the explicit snapshot binary path reports `clc 1.4.1` |
| `make -C docker exec CMD="cargo test --test per_instance_check_completion_spec_test -- --test-threads=1"` | Passed: 71 baseline tests |
| `make gate BASE=797f48bb5f27cd4b4fc1d18f8dc0db0bef54ef5a` | Plan-only changes selected no executable leg |
| `./spec/check.sh` | Passed: 27 files, 121 compile-fail fixtures |

| Finding | Applied plan correction |
|---|---|
| PF-001 | ST-04 separates opaque projection diagnostics from strict-buildable text controls. |
| PF-002 | AR-11 records the owner's precedence, stage cutoff, legacy `E10218` and narrow literal-null routing. ST-03/ST-04 pin scalar and null messages at Boolean/field instances and guarded and unguarded nullable text. |
| PF-003 | ST-08/ST-09 exercise typed and untyped outcomes, missing projections, already resolved raw field calls and the retained rejection of the provisional instance-only raw field. See iteration 3 below. |
| PF-004 | ST-04 tests composed messages, raw-plus-literal acceptance in `panic` and rejection in `assert`, and suppression of a dependent error. |
| PF-005 | Compiler design and task 1.2.1 include scope-aware constant validation. ST-06 covers extent and initializer twins and asserts the primary report's first bad segment. |
| PF-006 | ST-06/ST-21 keep the alias and qualified emission limitation while strict-building the working spellings. |
| PF-007 | Task 3.1.1 adds only the new Amiga13 fixture inventory entry. |
| PF-008 | Task verification has a tested command and separate expected-red and green checkpoint checks; registry generation and the layout pin land with their dependencies. |
| PF-009 | ST-22 separates baseline plus regression assets from an exact, Git-backed candidate; the detached-worktree check proved the procedure. |
| PF-010 | Shared-host controls require exclusive emulator access, private capture displays, and the fresh five-byte echo record. |
| PF-011 | ST-21 names the affected case/profile matrix, exact compiler flags and snapshot-local binary with relative inputs. The rescan's path clarification was applied and the command checked. |
| PF-012 | ST-17 and ST-21 bind exact guest failure/success and restoration to the emitted single-store contract. |
| PF-013 | ST-19 and the registry checkpoint cover the public V37 floor and every matching published count. The rescan's adjacent count copies were checked and added to the same metadata task. |
| PF-014 | ST-19 separates the TSV vocabulary reds from the renderer red and checks every changed row on green. |
| PF-015 | ST-20 compiles the amended positive examples without changing the existing negative examples or corpus oracle. |
| PF-016 | ST-12 pins nullability and `unsafe` diagnostics on the RHS dereference, with ordinary-store twins and a valid control. |
| PF-017 | ST-10/ST-11 specify the empty postfix and narrowed intermediate fixtures and protect the sibling `len` and arity paths. |
| PF-018 | ST-13/ST-15/ST-16 pin the owner-move span, replacement bytes and target guard precedence. |

These are plan and baseline checks. The new implementation tests and the
FS-UAE DMA result are execution evidence.

## Iteration 3 evidence

The independent iteration-2 compiler review reopened PF-003. The initial
correction could suppress `E10218` when the instance finds a field that the
declaration's lowering cannot call. ST-09 now requires the existing
`E10218` and no C for the provisional raw-field case, and acceptance and
unchanged C for an already resolved raw-field twin. The design keeps
instance-only lowering under the existing #203 deferral. No new issue or
owner decision is needed for preserving that boundary.

Bounded baseline probes confirmed the provisional form reports `E10218`
without C; its declared `Holder` twin strict-builds. The generic guarded and
unguarded nullable-text fixtures both strict-build on the baseline, so the
guarded one is a compatibility control and the unguarded one supports a
genuine expected-red `E10010` assertion. The baseline continued receiver
reports `E10212` against `low` and cascades; ST-06 now verifies that the
primary report instead identifies the first bad segment.

The independent targeted rescan confirmed PF-003 and the related test
refinements are closed. No new finding remains. The plan is preflighted at
0/28 implementation tasks. Both known-limitations pages were rechecked:
known limitations are unchanged.
