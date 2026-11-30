## Preflight Report: Amiga Shim Protocol Fixes (implementation plan)

> **Status**: ✅ PREFLIGHT PASSED — all 37 findings resolved (0 critical, 8 major, 29 minor, 0 observation)
> **Iteration**: 2 (first scan with fixes applied, then a verification re-scan; its five partials and five new minors were fixed and checked directly; no third iteration was needed because no critical or major remained)
> **Artifact**: implementation plan at `plans/amiga-shim-protocol-fixes/` (twelve documents)
> **Audited revision**: commit `a10f0d97`; blobs `00-ambiguity-register.md` 9901a860, `00-index.md` 1e0cf4bd, `01-requirements.md` 57a3a077, `02-current-state.md` 8193a70f, `03-01-exec-and-services.md` be9196b2, `03-02-graphics.md` e58660bd, `03-03-intuition.md` 24a7b3b6, `03-04-dos-and-devices.md` 672200ce, `03-05-clipboard.md` ccf59b77, `03-06-gates-and-docs.md` 80c6c49f, `07-testing-strategy.md` 643c5647, `99-execution-plan.md` 03c97f3c
> **Codebase Grounded**: runtime, stdlib, spec, gate scripts, Makefile and tests at `c9136c3a` (unchanged at `a10f0d97`); about 190 file:line references checked (about 160 held, 22 wrong or stale, 8 unverifiable, corrected below); compile probes of the interrupt stub, the casts, `GetRGB32` and the `FORM` check with m68k GCC (nix13, nix20; debug, release, `-pedantic`) and vbcc in `clorraine-sdk:windows-cli`; a `vamos` sweep of the `FORM` length check
> **Independence**: uniform-effort (eight clustered general agents with the preflight-auditor brief: five dimension clusters, grounding split in two, plus two domain lenses; one blind design challenger; same model family as the planner, separate session)
> **Mode**: `--auto-design` (policy version 1, root invocation `ad-pf-asp-30b7e1c4`), strict scope; one reserved decision (PF-008) ruled by the owner; fixes applied under the user's `--auto-commit` instruction
> **Passed revision**: the commit that adds this report. A later change to any plan document makes the pass stale for the changed sections; re-check them before execution.
> **Last Updated**: 2026-11-30

⚠️ The plan was written earlier the same day, in a separate session, by the same model family.
Running the audit in a fresh session, with independent clustered auditors and a blind
challenger, reduces the risk of same-agent bias but does not remove it. Two kinds of evidence
rest on target behaviour that no auditor could run:
- the interrupt-server convention, which the AR-12 fixture proves;
- the FS-UAE input path behind the GUI crops, which is now a mandatory feasibility step.

Audit target: the twelve plan documents. Context documents (evidence only):
- `AGENTS.md`
- `compiler/runtime/shim_hosted_amiga*.c`
- `compiler/src/profile.rs`, `compiler/src/toolchain.rs`
- `stdlib/std.amiga.*.clo`
- `spec/appendix-stdlib.md`
- `docker/scripts/*`, `Makefile`
- `compiler/tests/amiga_*_test.rs`
- `examples/amiga/*.clo`, `examples/robustness/**`
- `docs/known-limitations.md`, `docs/amiga-sdk/registry.tsv`
- `site/examples/gui.md`, `site/amiga/screenshots.md`, `site/public/screenshots/gui31-showcase.png`
- `plans/independent-assessment/issues/ASM-WS5-017.md`, issue #92, `plans/00-roadmap.md`
- the NDK 1.3 and 3.x headers in the SDK image

Modification set: the plan folder, `plans/00-roadmap.md`, and issue #141, which was filed under
the standing permission in AGENTS.md.

Domain lenses:
- **Compiler and language** covers the m68k ABI of the server stub, C99 validity on every leg,
  and the IFF `FORM` decoding check.
- **Distributed and concurrent** covers interrupt context, blitter and CPU ordering, DMA into
  freed memory, Ctrl-C cancellation during I/O, and exit-hook ordering.
- **Data and migration** does not apply: the CSCR format and the stdlib signatures are
  unchanged, and regenerated goldens are checked independently (AR-7).

### Codebase Context Summary

**Tech Stack:** a std-only Rust compiler workspace (`compiler/`). The C99 runtime shims are
compiled into every hosted-amiga program. The shared shim builds for `hosted-amiga` (m68k GCC
`-mcrt=nix20`, plus vbcc on the corpus leg) and for `hosted-amiga-13` (m68k GCC `-mcrt=nix13`,
NDK 1.3 headers first). Evidence runs on FS-UAE gates under `make verify`.

**Architecture:**
- **Optional suffixes.** The core shim is `shim_hosted_amiga.c` (7335 lines), with the 2.0+
  suffix `_20.c` and the optional suffixes `_optional.c`, `_optional_ui.c` and
  `_optional_services.c`.
- **Library opening.** Library bases are program-defined globals, opened lazily by
  `cl_lib_open` (`:355-373`). `GfxBase` starts as NULL (`:1620`).
- **Exit registry.** `cl_res_track`, `cl_res_add` and the exit hook release records in reverse
  order on normal exit, fault, panic and Ctrl-C. Library bases close after the records
  (`:7307-7334`).
- **Fault-cleanup gate.** It runs walker → probe → walker for every case from a generated
  startup-sequence (`a500-fault-cleanup-smoke.sh:160-180`), and compares outputs literally and
  walker lines field by field (`:320-345`).
- **GUI gate.** It drives the demo with keys only, on a private Xvfb (`a500-gui-smoke.sh:132-260`).

**Key Files Examined:**
- `shim_hosted_amiga.c`: interrupts `:915-1017`; DOS `:535-830`; devices `:4100-4340`; capture
  `:3034-3149`; menus and pointer `:1735-1760`, `:2700-2880`, `:2990-3032`; sprites
  `:5540-5775`; layers `:7050-7220`
- `_20.c` `:425-560`
- `_optional_ui.c` `:220-295`, `:570-590`
- `_optional_services.c` `:780-880`, `:1215-1250`
- `examples/amiga/gui.clo`, `gui-showcase.clo`, `optional-services.clo`
- `examples/robustness/crash-safety/{clip-raw,clip-iff,pubscreen-wb,region-free}.clo`
- `fault-cleanup-walker.c`
- the impl pins in `amiga_{workbench,exec,intuition,crash_safety,fault_cleanup}_impl_test.rs`

**Confirmed claims** (beyond the defects themselves):
- **Interrupt stub and casts:** the stub bytes `4E91 7000 4E75` and the `ULONG`-mediated casts
  compile with no warnings on every leg.
- **Data model:** no A4 small-data base is used (`toolchain.rs:60-63`, vbcc large data model).
- **Screen and capture values:**
  - `gui.clo`'s screen is lowres (ViewModes 0), so ST-13's `LOWCOMMWIDTH` applies.
  - ST-15's 8 menus and the refusal of the 60-character item hold.
  - The red value `aaaa00` follows from the byte branch.
  - CSCR stores 8-bit triples.
- **Fault-cleanup capture disk:** DF1 is formatted by `xdftool`, and its bootblock starts with
  `DOS`.
- **Library availability:** `TypeOfMem` exists on V33.
- **Code ranges:** every DOS, clipboard, GadTools, sprite and pointer range holds to within a
  line.
- **GadTools kinds:** the four kinds each create exactly one gadget, so AR-8's `count + 1`
  holds.
- **Unpublished screenshot defect:** the site screenshot `gui31-showcase.png` shows the #70
  defect (the Quit button is missing).

### Summary by Dimension

| # | Dimension | Findings | Highest Severity |
|---|-----------|----------|-----------------|
| 1 | Ambiguities | 2 | 🟠 |
| 2 | Implicit Assumptions | 2 | 🟠 |
| 3 | Logical Contradictions | 4 | 🟠 |
| 4 | Completeness Gaps | 6 | 🟠 |
| 5 | Dependency Issues | 1 | 🟡 |
| 6 | Feasibility Concerns | 3 | 🟠 |
| 7 | Testability | 6 | 🟠 |
| 8 | Security Blind Spots | 1 | 🟡 |
| 9 | Edge Cases | 5 | 🟡 |
| 10 | Scope Creep Indicators | 0 | — |
| 11 | Ordering & Sequencing | 1 | 🟡 |
| 12 | Consistency | 4 | 🟠 |
| 13 | Codebase Alignment | 2 | 🟠 |

Each finding is counted once, under its primary dimension. Dimension 10 is clean: every probe,
fixture, converter flag and crop traces to a ruling, and none is a complexity escalation (the
new fixture follows the `workbench-start.c` and walker pattern).

### Summary by Severity

| Severity | Count | Status |
|----------|-------|--------|
| CRITICAL | 0 | — |
| MAJOR | 8 | all resolved (7 delegated, 1 owner ruling) |
| MINOR | 29 | all resolved (delegated; 24 in iteration 1, 5 in iteration 2) |
| OBSERVATION | 0 | — |

**Hardening:** one blind challenger handled the whole major batch.
- **Converged:** PF-002, PF-003, PF-006, PF-007.
- **Diverged:** PF-001, PF-004 and PF-005. In each case it found a stronger option, which was
  adopted.
- **Owner's call:** PF-008. The challenger's view matched the recommendation, and the owner
  chose it.

Delegated resolutions use this record:

```text
Authority: AI — delegated by --auto-design
Policy version: 1 · Root invocation ID: ad-pf-asp-30b7e1c4
```

The two lines above apply to every finding marked "Resolved — delegated". Each finding records
its own eligibility, evidence, rejected alternatives, counterargument, confidence and reopen
triggers.

---

## 🟠 MAJOR

### PF-001: `clip-raw` exits early on a refused write, so ST-23 can never print its line 🟠 MAJOR

**Dimension:** 3 Logical Contradictions (also 7, 13)
**Location:**
- `03-05-clipboard.md` §Programs that change
- `03-06` §Probes ("change only as …")
- `07` ST-23
- `99` 5.1.1 and 5.2.2
- AR-4 resolution note

**Codebase Evidence:**
- `examples/robustness/crash-safety/clip-raw.clo:26-29` prints `clipraw: err w1` and returns 1
  when the first raw write returns false.
- The second write, after the fix, is refused without opening the unit (03-05 §Write).
- `clip-iff.clo:41-59` reads only after its own writes, so it never reads an empty unit.
- `a1200-addons-smoke.sh:42-44` runs `clip-raw` first, while unit 0 is still empty.

**The Problem:**
- **Unreachable line.** After FR-14 the probe prints `clipraw: err w1`, so the expected
  `clipraw: ok w2 false` is unreachable. The immutable-oracle rule would then block the green
  phase.
- **False premise in AR-4.** The AR-4 note says "the hold-off role is kept by the IFF probe".
  That is false: `clip-raw` is the only probe that reads an empty unit and then writes. With raw
  writes refused before the device, a probe that only adds `w2 false` tests nothing on the
  device.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Ignore a refused first write and print `clipraw: ok w2 {w2}` (`w2 false`) | smallest edit | the second write never reaches the device, so the guard tests nothing |
| B | Print `clipraw: ok w1 false w2 false` | more red evidence | the same loss, plus edits to ST-23, the gate, the registry and AR-4's note |
| D | Ignore the refused first write; make the second write the 24-byte FTXT clip (`clip-iff`'s bytes); keep the line `clipraw: ok w2 true` | keeps the probe's job (read on an empty unit, then a write that must return); no gate, registry or AGENTS text change | ST-23 becomes a guard (#67's red evidence stays with ST-21's `w1`) |

**Recommendation:** Option D. It is the only option that keeps the crash-safety guard testing
the device.

**Resolution:**
- **Decision:** Resolved — delegated: Option D.
- **Eligibility:** testing strategy, inside AR-4's ruling. The `clip-raw` line in the AR-4 note
  is planner text, not the owner's decision.
- **Evidence:**
  - `clip-raw.clo:26-34`
  - `clip-iff.clo:34-59`
  - `plans/amiga-shim-crash-safety/00-ambiguity-register.md:333-372` (why `clip-raw` exists)
- **Rejected:** A and B test nothing on the device. C (retiring the probe) loses the only
  empty-unit guard.
- **Counterargument:** the name `clip-raw` becomes half-accurate. The header comment says why.
- **Confidence:** High. This would change only if the target showed the IFF write hanging after
  an empty read even with per-operation opens.
- **Hardening:** pick changed from A to D. Challenger: diverged, proposing D, which was adopted.
- **Reopen trigger:** ST-23 or the A1200 gate hangs after Phase 5.

### PF-002: `GetRGB32` is undeclared under the 1.3 headers, so the shared shim stops compiling 🟠 MAJOR

**Dimension:** 13 Codebase Alignment (dependency reality; also 6)
**Location:**
- `03-02` §Capture palette
- AR-6 and AR-23
- `07`, the impl-pin row
- `99` 2.2.2 and 2.3.2

**Codebase Evidence:**
- `m68k-amigaos-gcc -mcrt=nix13` searches `ndk13-include` first. That NDK declares `GetRGB4`
  but has no `GetRGB32`.
- A probe of 03-02's snippet fails with `implicit declaration of function 'GetRGB32'` under
  nix13 (debug and release), and builds cleanly under nix20.
- The shared shim is compiled into every `hosted-amiga-13` program (`compiler/src/profile.rs:172`).
- The precedent is `LockPubScreen`/`UnlockPubScreen`, declared under `#ifndef` at
  `shim_hosted_amiga.c:1930-1937`.
- The doc comment at `amiga_intuition_impl_test.rs:619` says "no 2.0+ … palette call".

**The Problem:** AR-23 treats V39 availability as a runtime question only. The 1.3 build breaks
at compile time, so every A500 gate would fail at task 2.2.2.

**Recommendation (only viable option):**
- **Prototype:** add an `#ifndef GetRGB32` prototype copied exactly from the 3.x NDK:
  `extern VOID __stdargs GetRGB32(CONST struct ColorMap *cm, ULONG firstcolor, ULONG ncolors, ULONG *table);`.
  It must include `CONST`, because vbcc warns on a mismatched redeclaration.
- **Verified:** it compiles and links under nix13 and nix20 in debug and release, and builds
  cleanly under vbcc.
- **Pin:** the declaration sits under `#ifndef`, and the call only under `lib_Version >= 39`.
- **Test comment:** reword the doc comment at `amiga_intuition_impl_test.rs:619` to "no unguarded
  2.0+ call".
- **Gate:** add `make corpus-amiga` to the Phase 2 gate, since it fails on any vbcc warning
  attributed to the runtime.

**Rejected:**
- Skipping the call at compile time on the 1.3 profile would give 4-bit colours when a 1.3
  binary runs on an A1200, which breaks FR-6.
- Reading `ColorTable`/`LowColorBits` directly brings back the struct reading behind #69.

**Resolution:**
- **Decision:** Resolved — delegated (mechanism within AR-6/AR-23).
- **Confidence:** High; the probe compiled on every leg.
- **Hardening:** challenger converged and added the test-comment fix.
- **Reopen trigger:** any nix13 or vbcc diagnostic attributed to the runtime.

### PF-003: The capture reaches graphics.library through a NULL `GfxBase` on the `savePublicScreen` path 🟠 MAJOR

**Dimension:** 2 Implicit Assumptions (also 8, 9)
**Location:**
- `03-02` §Blitter wait ("graphics is open on every path that reaches these helpers")
- `03-02` §Capture palette ("`savePublicScreen` … inherits the fix")
- the `03-02` error table

**Codebase Evidence:**
- `cl_save_public_screen` (`shim_hosted_amiga_20.c:533-553`) opens only Intuition.
- `GfxBase` starts NULL (`shim_hosted_amiga.c:1620`). It is opened only at `:1643`, `:1950`,
  `:4498`, `optional.c:972` and `optional_rtg.c:40`.
- `examples/robustness/crash-safety/pubscreen-wb.clo:11-12` makes the capture the program's
  first library call. It runs in `sdk-a1200-addons` (`Makefile:435`,
  `a1200-addons-smoke.sh:48`, `:309-312`).

**The Problem:** after the fix, `cl_screen_save_native` calls `WaitBlit()`, reads
`GfxBase->LibNode.lib_Version`, and calls `GetRGB*`, all through a NULL base. That crashes the
machine from a safe call. Today the capture makes no graphics call at all.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | `cl_screen_save_native` opens graphics (`cl_lib_open(&GfxBase, "graphics.library", 33)`) after its argument and geometry checks, before `WaitBlit` and `fopen`; FALSE on failure, no file written | covers every caller; matches `cl_video_ensure_graphics` (`:4496`); leaves the pinned order in `amiga_crash_safety_impl_test.rs:72-88` untouched | opens a ROM library while a public-screen lock is held (no I/O) |
| B | Open graphics in `cl_save_public_screen` after its V36 check | the open sits next to the Intuition open | the next caller repeats the crash; touches a pinned order |

**Recommendation:** Option A, with the order pinned. The existing
`pub: ok unknown false wb true` line and the CSCR header check become a named guard (ST-25).

**Resolution:**
- **Decision:** Resolved — delegated: Option A.
- **Confidence:** High.
- **Hardening:** challenger converged and specified the placement before `fopen`.
- **Reopen trigger:** any capture caller that reaches the shim without a screen opened by the
  shim.

### PF-004: The interrupt-chain evidence has no synchronisation, compare mode, or exact accounting 🟠 MAJOR

**Dimension:** 7 Testability (also 1, 2, 6, 11)
**Location:**
- `03-06` §Probes (`irq-probe`)
- `03-06` §Interrupt-chain fixture and §Gate-script changes
- `07` ST-1 and ST-2
- AR-12 and AR-31
- `99` 1.1.2

**Codebase Evidence:**
- **Walker:** it counts every VERTB server (`fault-cleanup-walker.c:107`). The gate compares
  every non-memory field and the probe's whole output literally
  (`a500-fault-cleanup-smoke.sh:320-345`), with walker → probe → walker in strict sequence
  (`:160-180`).
- **Fixture:** it is started with `Run`, which returns at once. It "prints … then removes its
  servers" and samples presence once per frame from its task.
- **A1200 gate:** `sdk-a1200-addons` has no walker.
- **Handler lifetime:** the handler is set before `AddIntServer` and cleared after
  `RemIntServer` (`shim_hosted_amiga.c:966-973`, `:1006-1016`).

**The Problem:**
- **Walker race.** The fixture's own server is usually still installed when the "after" walker
  runs, so `vertb` differs and ST-1 fails even with the fix.
- **Unordered start.** The fixture's readiness relative to the probe is not ordered.
- **Boundary errors.** Per-frame task sampling misattributes PORTS calls at the boundaries.
- **Legitimate claims.** A PORTS server between the two, which may legitimately claim an
  interrupt, makes `P < N` with a correct fix.
- **Comparison mode.** The output varies between runs but is compared literally.
- **ST-2.** It asserts a walker equality that its gate cannot make.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A′ | Synchronous fixture, interrupt-level counting (described below) | deterministic, exact, no fixed delays, no reference server | the fixture cannot pass on the probe's return code (`Execute` on 1.3) |
| B | Keep `Run` and task sampling; remove before printing; fixed `Wait`s; count a frame when either end saw the server | small change to the text | depends on timing (floppy or HDF); boundary over-counting can hide a broken PORTS path |
| C | The walker ignores the fixture's nodes, plus B's accounting | no `Wait` before the walker | the walker learns about a fixture; B's start race remains |

Option A′ in detail:
- The fixture installs a −10 VERTB server and a −10 PORTS server through the stub pattern.
- Each server checks, inside the server, whether `clorraine.vblank`/`clorraine.ports` is on its
  list. List changes happen under `Disable`, so a chain walk sees a consistent list.
- The fixture runs the probe itself with `Execute()` (which needs `C:Run`), then removes its
  servers, then prints:
  - `V`: VERTB calls while the Clorraine server was present
  - `P`: PORTS calls while it was present
  - the nodes that sit between the Clorraine node and its own on each list
- Gate assertions: `T ≥ 90`, `V == T`, and `P == N` when no PORTS node lies between.
- The startup-sequence order is walker before → fixture → walker after.

**Recommendation:** Option A′.
- **Exactness.** Every pass that reaches −10 has passed priority 0 while the Clorraine node was
  present. With the fix, `V == T` and `P == N` exactly; before it, `V` is far below `T`.
- **No reference server.** A reference server above priority 0 would add a node and false
  alarms.
- **Ordering.** "Between" is defined by list position, not by priority range: equal priorities
  are ordered by insertion.

**Resolution:**
- **Decision:** Resolved — delegated: Option A′.
- **Eligibility:** testing mechanism within AR-12/AR-31. AR-31's `m ≥ n` becomes the exact
  `P == N` under the same "no claimant between" condition, with the same fallback to the VERTB
  proof.
- **Counterargument:** the gate checks two programs' lines, and the probe's return code is not
  seen. Its `ok` line and the walker carry that.
- **Confidence:** Medium-High. The exec server convention is proven only by this fixture
  (residual limit 1).
- **Hardening:** challenger diverged and dropped the reference server; adopted.
- **Reopen trigger:** `C:Run` is missing on a gate disk, or `V < T` on a fixed shim.

### PF-005: The `sdk-a500-gui` menu and pointer crops are not reproducible as specified 🟠 MAJOR

**Dimension:** 6 Feasibility (also 1, 7)
**Location:**
- `03-06` §Gate-script changes (`sdk-a500-gui`) and §Menu and pointer goldens
- `07` ST-13 and ST-14
- `02` risk table
- AR-15
- `99` 3.1.2 and 3.2.4

**Codebase Evidence:**
- **Keys only.** The gate drives the demo with keys only (`a500-gui-smoke.sh:200-259`).
- **Focus warps.** `focus()` warps the host pointer to (10,10) before every key press
  (`:163-170`). No gate moves the Amiga pointer or clicks, and FS-UAE runs with no input-grab
  option (`:132-148`).
- **Relative input.** Amiga mouse input is relative.
- **Active gadget.** The string gadget activated at `gui.clo:213` is active until the typing leg
  ends.
- **No golden capture.** The gate has no `CAPTURE_GOLDEN` path.
- **Unworkable mitigation.** The 02 mitigation ("handshake file before each capture") cannot
  work while Intuition holds an open menu.
- **Pixel mapping.** The screen is lowres 640×256 at host scale 1, so one screen pixel is two
  host pixels.

**The Problem:**
- **Pointer position.** It depends on every earlier warp, so AE 0 crops would not repeat.
- **Undefined state.** Opening the menu while a string gadget is active may end the edit and
  break the typing leg.
- **Rule check.** It has no stated pixel mapping, and the red run has no goldens to write.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A″ | Drive the pointer with Intuition's keyboard controls (described below) | key delivery is already proven in this gate; no dependence on mouse forwarding | relies on an Intuition feature no gate uses yet, and on the host Right-Alt mapping |
| A | The same, but with host mouse motion and an explicit FS-UAE input grab | literal "right button held" | relative motion and acceleration; untested grab path |
| B | Locate the pointer by template search; mask it out of the menu crops | tolerant of position | masking hides the rows #79 corrupts |
| C | Drop the host crops | — | reopens AR-15 (owner) |

Option A″ in detail:
- **Moving the pointer.** Amiga+cursor keys, with Shift for large steps. Home it with repeated
  Amiga+Shift+Up/Left until it clamps at screen (0,0), which is inside the `File` header.
- **Menu button.** Hold Right Amiga + Right Alt (iteration 2 corrected this from Left Amiga; see PF-034).
- **When.** Capture after the `gui-about` leg and before Quit, with no host warp between homing
  and the last capture.
- **Stability.** Re-capture each crop until two consecutive captures match (bounded).
- **Rule check.** It uses the stated screen-to-host mapping (x → 2x + offset), measured
  relative to the bar's first header.
- **Goldens.** Add `CAPTURE_GOLDEN=1`, and prove two identical runs before committing them.

**Recommendation:** Option A″, falling back to A, then to an owner ruling (C) if neither is
deterministic. That fallback is bounded escalation, not a delegated waiver.

**Resolution:**
- **Decision:** Resolved — delegated: Option A″ with the fallback chain.
- **Eligibility:** capture mechanism within AR-15's intent (host crops of the open menu and the
  pointer). The menu button is pressed through Intuition's keyboard equivalent rather than the
  physical button.
- **Confidence:** Medium. It depends on the feasibility run.
- **Hardening:** challenger diverged, proposing keyboard control over host motion; adopted.
- **Reopen trigger:** the feasibility run cannot produce two identical crop sets.

### PF-006: Known limitations, registry rows and AGENTS.md rows wait until Phase 6, but behaviour ships in Phases 1–5 🟠 MAJOR

**Dimension:** 4 Completeness Gaps (also 11)
**Location:** `99` (only 6.1.1 and 6.1.2 touch docs), `03-06` §Docs, FR-17
**Codebase Evidence:**
- **Prime directive.** `AGENTS.md` says: update the known limitations "in the same change".
- **Commit cadence.** Commits are made once per phase (`99` rules).
- **Rows that go stale:**
  - `docs/known-limitations.md:52` and `:63-70` go stale in Phase 5, and `:93-95` in Phase 1.
  - The `sdk-*` rows in `AGENTS.md` go stale in Phases 1–5.
  - `registry.tsv:74` (`clipraw`) goes stale in Phase 5, and `:78` (`svc: … status 0`) in
    Phase 1.
- **Registry check.** `registry_test.sh:30-34` (in `make check`) fails if the registry changes
  without `make sdk-registry`.
- **Precedent.** `plans/evaluation-order-and-temporaries/99-execution-plan.md` gave every phase
  a known-limitations task.

**The Problem:** every phase commit would leave stale limitations and registry rows on `main`,
which breaks a non-negotiable rule.

**Recommendation:**
- **Per-phase task.** Each feature phase gets a docs task before its gate. It updates the known
  limitations (docs and site), the registry rows that quote changed lines (followed by
  `make sdk-registry`), the AGENTS.md rows, the stdlib docs and the gate comments that the phase
  makes stale.
- **Phase 6.** It becomes a final pass.

**Rejected:** a single commit for the whole plan contradicts the chosen per-phase commits and
cannot be bisected.

**Resolution:**
- **Decision:** Resolved — delegated (implementation sequencing).
- **Confidence:** High.
- **Hardening:** challenger converged and added the `make sdk-registry` step.

### PF-007: FR-7 and the 01 scope row still describe the superseded AR-19 behaviour 🟠 MAJOR

**Dimension:** 3 Logical Contradictions (also 12)
**Location:**
- `01-requirements.md`: FR-7, Scope Decisions "Sprite at screen close", and FR-16's AR list
- AR-19's status
- `00-index` and AR residual limit (6)

**Evidence:**
- FR-7 says screen close "blanks and **releases** any sprite channel … later calls on that
  sprite do nothing".
- AR-30 supersedes that: blank on close and on `spriteDetach`, the channel stays reserved, and
  re-attach is allowed.
- `03-02` and ST-12 follow AR-30.
- The scope row's "channel never outlives its screen" contradicts
  `std.amiga.sprite.clo:9, :110-111`.

**The Problem:** the owning requirement contradicts the design that ST-12 and the reviewers
check against.

**Recommendation (only viable option):**
- Rewrite FR-7 and the scope row in AR-30 terms.
- Change FR-16's AR-19 reference to AR-30.
- Mark AR-19 superseded.
- Point residual limit (6) at AR-30.

**Resolution:**
- **Decision:** Resolved — delegated (it applies an owner ruling; it decides nothing new).
- **Confidence:** High.
- **Hardening:** challenger converged.

### PF-008: AR-5's "no spec text change" contradicts the §14.18 table row "zero-length clip" 🟠 MAJOR

**Dimension:** 3 Logical Contradictions (also 13)
**Location:** AR-5, AR-27, `01` Won't Have, `03-05` §Clear, `03-06` §Docs
**Codebase Evidence:**
- `spec/appendix-stdlib.md:984` says "`clipboardClear` writes an empty clip".
- The table row `:992` says `clipboardClear(borrow)` → `bool` → "zero-length clip".
- AR-5 cited only the prose.

**The Problem:**
- **Literal reading.** The table's Rules column states mechanisms ("write + update",
  "bounded; -1 error"). The 12-byte empty FTXT clip (`FORM`, size 4, `FTXT`) is not
  zero-length.
- **Consequence.** Without a ruling, the shim would permanently contradict the frozen spec.

**Options:**

| Option | Description | Pros | Cons |
|---|---|---|---|
| A | Record that "zero-length clip" means a clip with zero-length content; no spec change | no spec edit | the spec and the code keep reading differently; the next review would flag it again |
| B | Amend the one table cell to the empty FTXT form; the prose stays | spec and code agree | reopens AR-27 for one cell |
| C | Reopen AR-5: keep the zero-length write and document it | no shim change | clear returns true for a clip the 2.0+ device drops, which contradicts AR-4 |

**Recommendation:** Option B (spec change; reserved for the owner).

**User Decision:** **Amend the table cell** (owner, 2026-11-30, in chat during this preflight).
- **Change:** the `spec/appendix-stdlib.md:992` Rules cell becomes "empty FTXT form (`FORM`,
  size 4, `FTXT`)", in Phase 5's spec step.
- **Unchanged:** the `:984` prose and every other spec text.
- **Records:** AR-5 and AR-27 record the amendment.
- **Hardening:** challenger's view was B, matching the recommendation; the pick was revised from
  A to B before the question was asked.

---

## 🟡 MINOR

All minor findings are Resolved — delegated. Each is a mechanism, wording, testing or sequencing
correction within the existing rulings, and each is applied as stated.

### PF-009: FR-8 leaves out the AR-32 item refusals 🟡 MINOR
**Dimension:** 12 Consistency
**Location:** `01` FR-8
**Evidence:** AR-32, 03-03 and ST-15 (sourced to "FR-8, AR-32") require `addMenuItem` and
`addMenuItemKey` to return false when the item box would pass the screen edge. FR-8 covers only
`addMenu`.
**Resolution:** add the AR-32 clause to FR-8.

### PF-010: FR-16 and the index promise more red evidence than 07 plans, and ST-24 cannot be red 🟡 MINOR
**Dimension:** 3 Logical Contradictions (also 11)
**Location:** `01` FR-16; `00-index` Overview; `07` §Red-phase expectations; `99` red and green steps of Phases 2–5
**Evidence:**
- 07 lets ST-7 and ST-19 pass before the fix, and treats ST-12 as a guard.
- Every spec task writes its probe and its ST-24 entry before the red run, so "ST-24 fails
  because the probes do not exist" cannot happen.
- Phases 2–5 never run `cargo test --test amiga_protocol_spec_test`.

**Resolution:**
- FR-16 and the index defer to acceptance criterion 1 (red evidence, or the justification 07
  records).
- ST-24 becomes a build guard.
- Every red and green step runs the spec suite.
- FR-16's AR list is corrected.

### PF-011: AR-18's evidence gate differs from the plan, and 02's slow-RAM premise is wrong 🟡 MINOR
**Dimension:** 12 Consistency (also 13)
**Location:** AR-18 ("A500 exec gate with slow RAM and a bootblock content check"); `03-06` and `07` (`sdk-a500-fault-cleanup`, `chip-io`); `02` risk row ("The FS-UAE A500 has no slow RAM")
**Evidence:**
- `fault-cleanup-walker.c:19-21` notes that the emulated A500 already has slow RAM.
- The fault-cleanup gate formats DF1 with `xdftool`, so its bootblock starts with `DOS`
  (`a500-fault-cleanup-smoke.sh:193-194`).
- `--slow-memory=512` is valid (`a1200-addons-smoke.sh:223`).

**Resolution:**
- AR-18 gains a delegated note: the evidence runs on `sdk-a500-fault-cleanup`, where DF1 holds
  a formatted disk; `sdk-a500-exec` stays a guard (ST-20).
- The 02 risk row says the option pins the existing default.

### PF-012: The candidate count reads 46, but the clusters sum to 48 🟡 MINOR
**Dimension:** 12 Consistency
**Location:** `00-index` and AR coverage lines
**Evidence:** 12 + 11 + 14 + 11 = 48, and the source note lists 48 CV IDs.
**Resolution:** correct the count to 48.

### PF-013: 02's stdlib file list does not match the modules the plan changes 🟡 MINOR
**Dimension:** 12 Consistency
**Location:** the `02` stdlib row
**Evidence:**
- Tasks 1.2.4 and 3.2.3 change `semaphore` and `gadtools`, which the row omits.
- No design changes `layers` or `expansion`, which the row lists.

**Resolution:**
- Align the row with the index and the tasks.
- `expansion` is changed only if ST-4's observed status is non-zero (PF-016).

### PF-014: The `cd` evidence can stay silent: field placement, a shared Shell directory, lock 0, vague outputs 🟡 MINOR
**Dimension:** 7 Testability (also 1)
**Location:** `03-06` §Gate-script changes; `07` ST-18; `99` 4.1.1
**Evidence:**
- **Strip logic.** For non-`chip` cases the gate strips the walker line from ` chip ` onward
  (`a500-fault-cleanup-smoke.sh:328-332`). A `cd` field appended last would never be compared.
- **Shared directory.** Probes run in the Shell's process. In the red run, `cd-twice` leaves the
  Shell in `SYS:L`, so `cd-fault` and `cd-break` pass.
- **Lock 0.** `Examine` of a zero lock is invalid.
- **Vague outputs.** The expected outputs are "as its case declares".

**Resolution:**
- **Field placement.** The walker prints `cd <name>` before `chip`, from `Examine` of
  `Lock("", SHARED_LOCK)` (or `cd ?` when that fails).
- **Directory reset.** The startup-sequence runs `CD SYS:` before every case's "before" walker.
- **Concrete outputs:**

  | Probe | Output | rc |
  |---|---|---|
  | `cd-twice` | `cdtwice: ok a true b true` | ok |
  | `cd-fault` | `error E11210: integer division by zero` | fail |
  | `cd-break` | `waiting` then `***Break` | fail |

### PF-015: Existing impl pins that the changes break are not named, and some new pins are too weak 🟡 MINOR
**Dimension:** 13 Codebase Alignment (test impact)
**Location:** `07` §Implementation Tests; `99` 1.2.5, 1.3.1, 2.3.1, 4.2.3, 4.3.1
**Evidence:**
- **Pins that change text:**
  - `amiga_workbench_impl_test.rs:669` and `:689` (the literal `svc: … status 0 key 1` in both
    gate scripts)
  - `amiga_exec_impl_test.rs:427` (`device->buffer = AllocMem(length, MEMF_PUBLIC | MEMF_CLEAR);`)
    and `:431` (`device->request.io_Data = data;`)
- **Pins near edited functions:** the sprite order pins in
  `amiga_fault_cleanup_impl_test.rs:827-840` still hold, as subsequences, after the AR-30 edit.
- **Weak presence checks:** `MEMF_PUBLIC` and `WaitBlit` already occur many times in their
  files, so a file-level presence check passes before the fix.

**Resolution:**
- Name these pins.
- Update each one in the task that changes the pinned text, so the task verify stays green.
- Pins for FR-4, FR-5, the sprite destroy wait, the pointer wait and the capture's graphics open
  are function-scoped with the existing `body()` helper (`amiga_crash_safety_impl_test.rs:21`),
  with absence checks where a defect is removed.

### PF-016: The docs inventory misses rows, comments and a site screenshot that the plan makes stale 🟡 MINOR
**Dimension:** 4 Completeness Gaps
**Location:** AR-27; `03-06` §Docs; FR-17; `99` 6.1.1
**Evidence:**
- **`AGENTS.md` rows:** `sdk-a500-fault-cleanup` ("two break probes", "the last case"),
  `sdk-a500-gui`, `sdk-a600-ks31-addons`, `sdk-a1200-addons` ("six crash-safety probes"),
  `sdk-a1200-workbench`, `sdk-a1200-ks30-addons`, and the Testing bullet ("not a host-window
  screenshot").
- **Gate and Makefile comments:** `a500-fault-cleanup-smoke.sh:9-13, :23-25`,
  `a500-gui-smoke.sh:10`, `a1200-addons-smoke.sh:41-46`, `Makefile:386-389, :422, :433-434`.
- **The #70 defect in published docs:**
  - `site/public/screenshots/gui31-showcase.png`, used by `site/examples/gui.md:15`,
    `site/amiga/screenshots.md:41` and `README.md:70`, shows the #70 defect: Build without
    Quit (`gui-showcase.clo:58-59`).
  - The page text names only a Build button.
- **Stdlib doc:** `std.amiga.expansion.clo:64-66` says a bare machine "returns 0" from
  `cardStatus`, which ST-4 may disprove.

**Resolution:**
- The per-phase docs tasks (PF-006) list these items.
- Phase 3 recaptures `gui31-showcase.png` at the same 1280×512, four-colour framing, from an
  A1200/KS3.1 Workbench run of `gui-showcase`, and updates the alt and caption text on both
  pages and in the README.
- Phase 1 corrects the `cardStatus` doc if the observed status is non-zero.

### PF-017: The size-delta task has no base commit or method, and its demo list is short 🟡 MINOR
**Dimension:** 5 Dependency Issues (also 4)
**Location:** `99` 6.1.3, AR-24
**Evidence:**
- "The plan base" is undefined.
- `make bench-compare` needs `base.json` (`Makefile:190-202`).
- The precedent is `plans/amiga-shim-crash-safety/99-execution-plan.md:244-251`.
- The list omits demos that use changed APIs: `optional-nonvolatile`, `optional-exec20`,
  `optional-boopsi` and `gui-showcase`.

**Resolution:**
- The base is the commit before task 1.1.1, recorded as Phase 1's baseline tree.
- Steps: `make bench-base COMMIT=<base>`, `make bench`, `make bench-compare` (empty
  `REQUIRE`), and the release `.text` of each listed demo on its profile at base and head
  (`-O2`, section GC, unstripped).
- The demo list is completed.

### PF-018: Phase gates miss an affected gate, and the green-`main` rule covers only `--auto-commit` 🟡 MINOR
**Dimension:** 11 Ordering & Sequencing
**Location:** `99` 1.3.2 and the rules
**Evidence:**
- Task 1.2.4 changes the semaphore, commodity and ARexx allocations, which `sdk-a600-addons`
  runs (`a600-addons-smoke.sh:19-25`).
- The rule "one commit per phase" is stated only for `--auto-commit`.

**Resolution:**
- Add `sdk-a600-addons` to the Phase 1 gate. `corpus-amiga` joins Phase 2 per PF-002.
- Commit once per phase in every commit mode.

### PF-019: Issue close-out leaves out theme #48 and the promised clipboard text-helper issue 🟡 MINOR
**Dimension:** 4 Completeness Gaps
**Location:** `99` 6.1.5; AR-4 ("text helpers are a later issue")
**Evidence:**
- Theme #48 lists all 14 findings.
- Earlier plans closed their theme issues (roadmap PLAN-49 closed #44; PLAN-51 closed #41).

**Resolution:**
- 6.1.5 comments on #48 and closes it, with the owner's approval, once its items are done.
- 6.1.5 files the FTXT text-helper follow-up after searching for an existing issue.
- 6.1.5 references #141.

### PF-020: Reference drift 🟡 MINOR
**Dimension:** 13 Codebase Alignment
**Location:** `03-06`, `02`, `03-04`, `07`, `99`
**Evidence and corrections:**
- **Phantom rule.** "The Makefile's test-fixture rule" does not exist. The A1200 fixtures are
  built in the `sdk-advanced-build` recipe (`Makefile:400-405`).
- **IMAGE note.** It does not reach the gate scripts, which load `docker/.env` after the
  caller's environment (`a500-fault-cleanup-smoke.sh:96-100`). Only the `make -C docker exec`
  steps use it.
- **Line numbers.**
  - `cl_device_do_io` is at `:4310-4333`.
  - `cl_wait_io_or_break` is at `:322-340`.
  - The `cl_text_draw_clipped` wait is at `:6951`.
- **ST-8's command.** It needs the converter's `png` positional argument (`cscr2png.py:107-108`).
- **Window-size check.** `sdk-a500-text`'s check fails at once on a mismatch (`:171-177`); it
  does not wait.
- **Probe sources.** `probe_source()` needs a `protocol/` branch (`a500-fault-cleanup-smoke.sh:69-74`).

**Resolution:** correct each reference.

### PF-021: The bounce buffer's release on the break path is not designed 🟡 MINOR
**Dimension:** 13 Codebase Alignment (also 9)
**Location:** `03-04` §Chip memory below V36 and its error table
**Evidence:**
- The device's exit release is `cl_release_device` → `cl_device_close`
  (`shim_hosted_amiga.c:4142-4171`), which frees only `device->buffer` (`:4109-4116`).
- The ordering is right: `cl_wait_io_or_break` aborts and reaps before exit (`:329-333`).

**Resolution:**
- `cl_device_close` frees `device->bounce` after the request is reaped.
- The normal path frees it after `DoIO` returns and the copy-back is done.
- Both are pinned, function-scoped. Ctrl-C during a bounced request is pin-only evidence,
  recorded in 07.
- **Known limitation:** a command whose device keeps `io_Data` after the request completes was
  already outside the safe surface. Below V36 the bounce makes that pointer dangle at once.

### PF-022: The FileInfoBlock allocation-failure values are stated wrongly 🟡 MINOR
**Dimension:** 9 Edge Cases (also 13)
**Location:** `03-04` §FileInfoBlock alignment and its error table
**Evidence:**
- `cl_dos_current_dir_name` and `cl_dos_parent_dir_name` return 0 on failure (`:782-797`,
  `:808-827`). Their docs say "returns the number copied".
- `cl_dos_volumeinfo_new` needs the block only for its `Examine` fallback name (`:656`).

**Resolution:**
- The two name helpers return 0.
- The volume helper allocates the block only on the fallback path. If that allocation fails, it
  keeps its result with an empty name, the same as a failed `Examine` today.

### PF-023: The PORTS doc wording contradicts AR-31 🟡 MINOR
**Dimension:** 12 Consistency
**Location:** `03-01` §Interrupt servers
**Evidence:** the doc says "runs on every level-2 interrupt (CIA-A, …)", but AR-31 notes that the
CIA-A server above claims CIA-A interrupts.
**Resolution:** reword to "every level-2 interrupt that no higher-priority server claims".

### PF-024: Screen close waits one frame per sprite, and the DMA mechanism is unstated 🟡 MINOR
**Dimension:** 9 Edge Cases
**Location:** `03-02` §Sprite channel when its screen goes
**Evidence:**
- `cl_sprite_blank_on` does `ChangeSprite` + `WaitTOF` per sprite, so closing a screen with
  eight sprites waits eight frames.
- The finding text in #92 for item 019h says DMA reads the freed image "until the next
  `MrgCop`". `RethinkDisplay` runs `MrgCop`.

**Resolution:**
- Screen close blanks every sprite on the screen first, then waits one frame.
- 03-02 states the mechanism: the copper sprite pointers are rebuilt by the `RethinkDisplay`
  after `FreeSprite`, and the frame wait lets the rebuilt list take effect before the free.
  Residual limit 6 still applies.

### PF-025: The capture's single blitter wait does not cover other tasks' drawing 🟡 MINOR
**Dimension:** 9 Edge Cases
**Location:** `03-02` §Blitter wait; FR-5
**Evidence:** `savePublicScreen` writes Workbench's planes with `fwrite` (`:3137-3144`), which
takes seconds while other tasks can still draw.
**Resolution:**
- The `saveScreen` and `savePublicScreen` docs say the capture holds the drawing finished before
  the call, and that other tasks' drawing during the capture may appear partly.
- No `LockLayerInfo` across DOS I/O, which would risk a deadlock.

### PF-026: FR-4's "objects other tasks read" is broader than its site list 🟡 MINOR
**Dimension:** 12 Consistency (also 13)
**Location:** `01` FR-4; `03-01` §Public memory
**Evidence:**
- Intuition reads gadgets, menus and IntuiTexts allocated `MEMF_CLEAR` (`shim:1843`,
  `:2315-2464`, `:2727-2803`).
- `optional_services.c:601-602` allocates `MEMF_ANY`.
- The handle at `:467` never reaches another task, while `:34` (`cl_service_strdup`) also holds
  the ARexx host and extension strings.

**Resolution:**
- FR-4 names AR-21's sites.
- 03-01 states that `:34` covers the ARexx strings.
- The list is not widened (strict scope).

### PF-027: ST-16's crop misses the integer gadget 🟡 MINOR
**Dimension:** 7 Testability
**Location:** `07` ST-16; `99` 3.1.3
**Evidence:**
- GadTools places the gadget at +4,+11 from the window border.
- The current `a600-intuition.cscr` draws it at screen 12..91 × 99..118.
- `160x40+16+176` (scale 2) overlaps only its top-left corner.

**Resolution:** crop `160x40+24+198`, and correct the stated position.

### PF-028: ST-7 will almost certainly pass before the fix 🟡 MINOR
**Dimension:** 7 Testability
**Location:** `03-06` `blit-race`; `07` ST-7
**Evidence:**
- `bitmapChecksum` is a byte-wise FNV loop reading from byte 0, behind a roughly 3 ms blit
  (`shim:5013-5036`).
- The `region-free` workaround came from review, not from an observed race.

**Resolution:**
- `blit-race` reads `bitmapPlaneBit(bm, 0, 319, 255)` (the last pixel the fill writes) at once
  after `layerFill`, before the checksum.
- The line becomes `blitrace: ok last true same true`.
- The expected red is `last false`, and it stays a justified "may pass" item.

### PF-029: ST-19's red run may crash and lose the later cases' evidence 🟡 MINOR
**Dimension:** 9 Edge Cases (also 7)
**Location:** `03-06` `chip-io`; `07` ST-19; `99` 4.1.2 and 4.1.3
**Evidence:** on 1.3, disk DMA into a slow-RAM buffer wraps into low chip memory. The red run of
4.1.3 shares one boot with ST-18.
**Resolution:**
- `chip-io` runs last among the A500 cases, after `text-clip`.
- A crash (no `chipio` line) is an accepted red result, recorded with evidence.

### PF-030: Menu layout leaves out the command character, the menu box borders, and the bar offset 🟡 MINOR
**Dimension:** 9 Edge Cases
**Location:** `03-03` §Menu layout; AR-32; `07` ST-13
**Evidence:**
- The RKRM sizes command-key items for the Amiga-key image plus the command character.
- The 1.3 `struct Screen` has `BarHBorder`, `MenuHBorder` and `MenuVBorder`.
- `cl_window_menu_link` skips headers that have no items.

**Resolution:**
- **Command column.** `cw` = `COMMWIDTH`/`LOWCOMMWIDTH` + the widest `TextLength` of the menu's
  command characters. ST-13's item width becomes 80.
- **AR-32 refusals.** They test the drawn menu box: the item box widened by `MenuHBorder` and
  `MenuVBorder` on each side, at the header's on-screen position (`BarHBorder` + `LeftEdge`).
  `addMenu`'s bar rule is unchanged, so ST-15 stays at 8.
- **ST-13 positions.** They are relative to the bar's first header.
- **Empty headers.** A header without items keeps its place in the bar (documented).

### PF-031: The arrow-pointer image is freed with no frame wait 🟡 MINOR
**Dimension:** 8 Security Blind Spots
**Location:** `03-03` §Arrow pointer; `01` Security; `99` success criterion 5
**Evidence:**
- `cl_window_destroy` runs `ClearPointer`, then `CloseWindow`, then `FreeMem` on the image, with
  no wait (`shim:2020-2037`).
- AR-30 waits a frame before freeing a sprite image, for the same DMA reason.

**Resolution:**
- When the pointer was shown, `WaitTOF()` runs between `ClearPointer` and `FreeMem`. Graphics is
  open on every window path (`:1950`).
- Pinned, function-scoped. The existing order pin (`amiga_intuition_impl_test.rs:612-616`)
  still holds.

### PF-032: Other layer operations start blits without waiting 🟡 MINOR
**Dimension:** 4 Completeness Gaps
**Location:** `03-02` §Blitter wait; FR-5; `03-06` §Docs
**Evidence:**
- `MoveLayer` (`:7146`), `SizeLayer` (`:7167`), `CreateUpfrontLayer` (`:7062`) and
  `DeleteLayer` (`:7109`) return without `WaitBlit`. On 2.0+, the last two backfill.
- `freeLayer` followed by `freeBitmap` can free chip memory under a running blit. Whether
  layers.library waits itself is unverified.

**The Problem:**
- These operations are outside #77's three helpers and AR-1's baseline, so adding them would be
  an optional addition under strict scope.
- The plan's docs, however, would close #77 without recording the remaining race.

**Resolution:**
- The known limitations record the residual.
- 03-02 limits its claim to the three helpers and the capture.
- Issue **#141** was filed for the four operations, under AGENTS.md's standing permission.

---

## Iteration 2 — verification re-scan

> **Previous iteration**: 32 findings, all resolved and applied
> **This iteration**: 5 partial fixes reopened (same identifiers), 5 new 🟡 findings (PF-033..PF-037), 0 🔴/🟠
> **Carried forward**: none; every reopened and new finding was fixed and checked directly

One independent verifier checked every resolution against the plan text and the code, counted the
task lines (57: 12, 10, 11, 10, 9, 5), and re-checked every new code reference. It confirmed:
- every ST, FR and AR reference;
- the spec-first order and the docs-before-gate order in each phase;
- `V == T` for the synchronous fixture;
- that the `clip-raw` guard keeps its hold-off path.

**Reopened partials (iteration 2 evidence; fixed):**
- **PF-006:** the hold-off row is §4's Clipboard row (`docs/known-limitations.md:52`), not §5.
  03-06's Phase 5 row and task 5.3.2 now name it.
- **PF-013:** `layers` was missing from 02's stdlib row and the index's Related Files; it is
  added.
- **PF-016:** the comments are now assigned to the phase that makes each one stale:
  - `a500-gui-smoke.sh:8-10` goes to Phase 3;
  - `Makefile:386-389` and `a500-fault-cleanup-smoke.sh:9-13, :23-25` (`chip-io` is the last
    case, a third break probe) go to Phase 4;
  - `Makefile:422` (the A600 clipboard comment) moves from Phase 1 to Phase 5.
- **PF-021:** 07 now records that a Ctrl-C during a bounced request is pin-only evidence.
- **PF-030:** the AR-32 register row still stated the old rule; a delegated AR-32 note now gives
  the drawn-box formula.

### PF-033: The `irq` case puts the output redirection after the argument 🟡 MINOR
**Dimension:** 13 Codebase Alignment
**Location:** `03-06` §Gate-script changes, the `irq` case
**Evidence:** AmigaDOS 1.x recognises a redirection only right after the command name. The gate's
own lines follow that rule (`SYS:fc/walker >DF1:${id}.wb before`,
`a500-fault-cleanup-smoke.sh:166`).
**Resolution:** the line is now `SYS:fc/irq-chain >DF1:<id>.irq "SYS:fc/irq-probe >DF1:<id>.out"`,
and the fixture's usage line matches. Resolved — delegated.

### PF-034: The menu-button key combination is not the one the 1.x manual names 🟡 MINOR
**Dimension:** 6 Feasibility (also 2)
**Location:** `03-06` §Menu and pointer captures; ST-13; the AR-15 note
**Evidence:** the 1.x Intuition manual emulates the menu button with the right-hand Alt and Amiga
keys; the 2.x manual accepts either Amiga key. The gate maps Right Amiga to `Menu`
(`a500-gui-smoke.sh:207`).
**Resolution:**
- Right Amiga (`Menu`) + Right Alt (`Alt_R`), with the host keysyms named.
- The feasibility run records which Amiga key 1.3 accepts for each control.

Resolved — delegated.

### PF-035: The feasibility identity check runs before the pointer fix 🟡 MINOR
**Dimension:** 7 Testability
**Location:** task 3.1.2; `03-06` §Menu and pointer captures, step 7
**Evidence:** before the fix, sprite DMA reads past the 64-byte image (`shim:1747`,
`:3022-3028`), so the crop's rows below 15 can differ between runs.
**Resolution:**
- Before the fix, the check compares the menu crops and pointer rows 0–15 only.
- Task 3.2.4's rerun against the new goldens is the full identity check after the fix.

Resolved — delegated.

### PF-036: The A600 gates have no build path for their new probes 🟡 MINOR
**Dimension:** 4 Completeness Gaps (also 11)
**Location:** task 1.1.3; task 5.1.1; `03-06` §Gate-script changes
**Evidence:**
- `sdk-a600-ks31-addons` depends only on `sdk-bundle9-build` (`Makefile:427-428`).
- The crash-safety `foreach` hard-codes `crash-safety/` (`:438`).
- `make verify` runs the A600 gates before `sdk-a1200-addons`.

**Resolution:**
- `nv-pad` is built in the `sdk-a600-ks31-addons` recipe.
- `clip-reject` is built beside `clip-iff` in the `sdk-a600-addons` recipe (`:424`).
- `PROTOCOL_A1200` is built by a second `foreach` over `protocol/`.

Resolved — delegated.

### PF-037: `addMenu`'s rule does not match the drawn-bar model used for items 🟡 MINOR
**Dimension:** 3 Logical Contradictions (also 9)
**Location:** FR-8; `03-03` §Menu layout
**Evidence:** headers are drawn at `BarHBorder + LeftEdge`, and the AR-32 item rule counts
`BarHBorder`, but `addMenu` keeps `LeftEdge + Width > screen->Width`.
**Resolution:**
- FR-8, 03-03 and the AR-32 note state `addMenu`'s rule as the header select box measured from
  the bar origin.
- A header that ends within `BarHBorder` of the edge is drawn slightly clipped, which is
  cosmetic.
- ST-15 keeps `menus 8`, independent of the 1.3 `BarHBorder` value.

Rejected: including `BarHBorder` would make ST-15's count depend on an unverified value.

Resolved — delegated.

**Iteration-2 notes (not findings):**
- `Execute` on Kickstart 1.3 is synchronous per the 1.3 DOS documentation; it has not been run on
  target, and the reopen trigger "`V < T` on a fixed shim" covers it.
- If Intuition draws the menu border around the items, the AR-32 formula is one border
  conservative on each axis. That has no gate consequence.
- The report's `gui-showcase.clo` reference was corrected to `:58-59`.

## Out-of-scope notes (not findings)

- **Respected ruling, AR-25.** The memory-safety auditor stays out of Phases 1 and 3. Host
  AddressSanitizer cannot instrument the m68k-only shim, and no new evidence contradicts the
  ruling.
- **Generic device commands.** The generic device API accepts any command
  (`std.amiga.exec.clo:310-351`). A command whose device keeps `io_Data` (for example
  `IND_ADDHANDLER`) is a pre-existing hole in the safe surface. PF-021 records how the bounce
  interacts with it. The owner may want an issue.
- **Unverified capture over-read.** A capture of an interleaved or RTG public-screen bitmap may
  read past it (`cl_screen_save_native` reads `BytesPerRow * Height` per plane). This is
  pre-existing and unverified.

## Adversarial checklist

- **Assumption I might be confirming:** that FS-UAE delivers the input the gates need. PF-005
  makes that a feasibility step, with an owner stop.
- **External standard unverified:** the exec server convention (registers, Z) and Intuition's
  menu box geometry come from the RKRM, not from text in the repository or the image. AR-12's
  fixture and the Phase 3 rule check are the proofs, and residual limits 1 and 4 still apply.
- **Expert objection:** an Amiga systems programmer might prefer `-1` counts for GadTools
  (`AddGList`/`RemoveGList`) over `count + 1`. With the four supported kinds each creating one
  gadget, AR-8's choice is correct. It must be revisited if a multi-gadget kind (for example
  `LISTVIEW_KIND`) is added.
