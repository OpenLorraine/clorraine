# Execution Plan: v1.5.0 Candidate close-out

> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-11 13:29
> **Progress**: 28/28 tasks (100%)
> **CodeOps Artifact Schema**: 1
> **Discovery baseline**: `fec22d59` (`develop`)
> **Execution baseline tree**: `835819557855251e69c89e9fa12c2adf0d300cdf` (`2b12430c` plus unchanged pre-existing local files)
> **Execution mode**: strict scope; `--auto-commit --auto-design` (`candidate-exec-2026-12-11-2b12430c`, policy v1)

## Implementation Phases

| Phase | Scope | Tasks |
|---|---|---:|
| 1 | Compiler diagnostic parity | 7 |
| 2 | Ownership read repairs | 7 |
| 3 | Amiga behavior and metadata | 9 |
| 4 | Close-out and release handoff | 5 |

> **Execution rule:** This checklist is the only task-progress record. On
> implementation mark `[~]` with an `implemented:` timestamp; after verification
> promote to `[x]` with a `completed:` timestamp. Update the header immediately
> after each task. Resume the first `[~]`, otherwise the first `[ ]`. Mark `[!]`
> with `Blocked:` and a reason when progress needs an owner decision. Record
> all baselines and verification evidence here or in the findings ledger.

**Task verify**: `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test -- --test-threads=1"`

**Task verify evidence**: Preflight ran this invariant check on `fec22d59`:
26 passed. Run it on the candidate along with the required check on each
task line, using the [testing strategy](07-testing-strategy.md#verification-commands).
A verified spec-author or red task records scratch evidence only; the
live candidate does not contain deliberately red tests. Keep authoring,
red and implementation tasks separate. For a green checkpoint, copy the
exact red-tested assets with the fix only after its focused checks pass.
Use normal full-gate fallback on shared infrastructure or scope changes,
the phase gate at phase exit, and the whole-plan gate at close-out.

### Start conditions

Complete the independent plan preflight required by the
[release roadmap](../v1.5.0-release/00-index.md), record the plan baseline,
and apply the [testing controls](07-testing-strategy.md#shared-host-and-oracle-controls)
through all phases. Re-evaluate the limitations pages after every change;
update them in the same change where the evidence alters a limitation.
The [owner's rulings](00-ambiguity-register.md) define the authorized
specification and pre-IR exceptions. Use the project quality profile, keep
CI usage low and request owner rulings on critical or major findings.

## Phase 1: Compiler diagnostic parity

> **Phase baseline tree**: `835819557855251e69c89e9fa12c2adf0d300cdf`
> **Reasoning**: high — resolution precedence, nullable operands and deferred instance diagnostics
> **Expected changes:** phase-1 plan evidence, `compiler/tests/candidate_diagnostics_spec_test.rs`, compiler semantic and ownership checks, the two approved expression-spec sections, the known-limitations pages and `CHANGELOG.md`.

Reference: [Compiler checks](03-01-compiler-checks.md) · R1, R4, R5 · AR-02, AR-03, AR-06, AR-11

The exact phase baseline built `clc` and passed all 26 B1/G0 invariant tests
in the SDK. Strict C builds passed for 14 corpus/profile pairs: 3 host,
6 `hosted-amiga` (nix20), 4 `hosted-amiga-13` (nix13), and 1 freestanding.
These baseline C units and the baseline compiler are retained in the phase
scratch worktree for the candidate comparison.

### Session 1.1: Specification tests

- [x] 1.1.1 [spec-author] Write arity, message, evaluation and compatibility tests in scratch — `compiler/tests/candidate_diagnostics_spec_test.rs` (ST-01–ST-05). Verify with the suite's `--no-run` build. ✅ (completed: 2026-12-11 03:22)
  - SDK `--no-run` built the scratch test; the B1/G0 invariant suite passed 26/26. Draft blob: `4641de1e960d3bd5508a63f59ab362ef10970614`. Known limitations: unchanged.
- [x] 1.1.2 [spec-author] Add path, constant-context and condition cases to the scratch suite (ST-06–ST-09). Verify with `--no-run`. ✅ (completed: 2026-12-11 03:27)
  - SDK `--no-run` built the full draft; the B1/G0 invariant suite passed 26/26. Draft blob: `00651c90f2b761bf19cfc197aaf0953b5858a542`. Known limitations: unchanged.
- [x] 1.1.3 Run the scratch suite against baseline sources. Verify the exact expected red and the compatibility controls; record the red-overlay tree. ✅ (completed: 2026-12-11 03:29)
  - Red overlay `1496b680d789b67291e049406bec4e8b921129ab` adds only test blob `c21a31a7c5b3353014a2b94bad16f98526ee0610` to the phase baseline. The first run exposed monitor stderr mixed with program stderr and an unrelated loop-local error. Separating the streams and omitting the unrelated loop counter retained the approved test judgments.
  - The serial SDK suite had 33 passing compatibility tests and 17 expected failures. Independent cases recorded 91 erroneous emissions and 9 missing or incorrect reports (typed and untyped arithmetic, dot `panic` arity, null dot `assert`, and the four enum receiver spellings). B1/G0 stayed 26/26. Known limitations: unchanged.

### Session 1.2: Implementation

- [x] 1.2.1 In scratch, implement the intrinsic and arithmetic checks via `compiler/src/sema/{expr,call,ops}.rs` and the existing ownership narrowing and instance audit. Reject continued paths after lookup, including existing constant validation in `compiler/src/sema/items.rs`. Apply the approved `spec/grammar.ebnf.md` and `spec/04-expressions.md` edits. Verify ST-01–ST-09 and `./spec/check.sh` before landing the tests, fix, affected limitations and changelog together. ✅ (completed: 2026-12-11 04:28)
  - Scratch tree `2019dbde11d5c8b00236c162594ed0d5a3a83eb4` passed the 50-case suite with the exact red-tested file, the spec check, B1/G0 (26/26), per-instance checks (71/71), and the selected `check` leg (5,503 Rust tests passed). The overall 20-minute limit interrupted the first UBSan run. Rerunning the selected sanitizer legs on that same tree passed all 20 UBSan and 48 ASan suites. Transferred the exact checked files and updated both known-limitations pages and the changelog.
- [x] 1.2.2 Verify the phase checkpoint against the B1/G0, null and one-argument baseline oracles and ST-21's affected case/profile matrix. Record green and the unchanged opaque projected and aliased/qualified enum C limitations. ✅ (completed: 2026-12-11 04:30)
  - All verified source blobs match `bbc2fddd`. The SDK `cargo build --bin clc` matched the candidate comparison binary. The B1/G0 rerun passed 26/26, and the workspace check passed the frozen one-argument and null-arm tests.
  - ST-21 baseline `835819557855251e69c89e9fa12c2adf0d300cdf` and candidate `2019dbde11d5c8b00236c162594ed0d5a3a83eb4`: 51 byte-identical C pairs (14 corpus/profile pairs, 31 focused controls and 6 host fault cases). 42 pairs strict-built across host, nix20, nix13 and freestanding; the three portable host corpus outputs matched the goldens on both compilers. Nine pairs compared emission only: opaque text, aliased enum and module-qualified enum, each on host, nix20 and nix13. Both compilers' host C still failed to build for those three existing limitations. No new C difference or limitation.

### Session 1.3: Hardening and gate

- [x] 1.3.1 Run correctness, semantics and emission review (ST-21), plus memory-safety review where ownership reads changed. Verify fixes with the focused green suite and repeat affected C evidence. ✅ (completed: 2026-12-11 05:52)
  - The [findings ledger](05-findings.md) records reviewed trees, delegated repairs, red probes, and memory evidence. Independent review passed `2b127e3dafb4f34e09cc9aa66982eaf269728ec9`. It passed 632 library tests, 70 candidate diagnostics, 26 B1/G0 tests, 71 per-instance tests and the spec check. All 77 C pairs matched the baseline byte-for-byte: 66 strict-buildable and 11 emission-only pairs. Both limitations pages now record the pre-existing enum/module function-value overlap. The covering gate passed on `efda4abd930d096e3687a5020dd79fce607e5ca6`; the ten transferred files match that tree byte-for-byte.
- [x] 1.3.2 Preview and run the phase selector; record ST-22. ✅ (completed: 2026-12-11 05:53)
  - The phase gate ran from `835819557855251e69c89e9fa12c2adf0d300cdf` on scratch tree `efda4abd930d096e3687a5020dd79fce607e5ca6`; dry-run and execution selected `check`, UBSan and ASan. The spec check, 5,523 Rust tests, 20 UBSan suites and 48 ASan suites passed. The scratch snapshot matched afterward. The same live preview selected all three legs. Snapshot `1dc37b6cb57e8fdd20c9d593ed75ba01a8ff3951` differs from the verified tree only in plan Markdown.

**Verify (gate)**: `make gate BASE=<phase 1 baseline tree>`

## Phase 2: Ownership read repairs

> **Phase baseline tree**: `711e4d0a9a7609c5fc4913a38e0a1cf2e67d7375` (`7236148d` plus unchanged pre-existing local files)
> **Reasoning**: xhigh — moves, views, call reads and evaluation order
> **Expected changes:** phase-2 plan evidence, `compiler/tests/candidate_read_checks_spec_test.rs`, `compiler/src/{sema/call,own/expr,own/call_check}.rs`, the known-limitations pages and `CHANGELOG.md`. Strict scope.

Reference: [Ownership read repairs](03-01-compiler-checks.md#ownership-read-repairs-r2-r3-ar-04-ar-05) · R2, R3 · AR-04, AR-05

The exact baseline passed the spec check and all 26 B1/G0 tests. The
baseline compiler strict-built 14 free `cstring` panic controls: named
and postfix forms with empty and nonempty text on host, nix20 and
nix13, and both empty forms on freestanding. The emitted units are
retained for the free and dot comparison.

### Session 2.1: Specification tests

- [x] 2.1.1 [spec-author] Write concrete `cstring` read controls in scratch — `compiler/tests/candidate_read_checks_spec_test.rs` (ST-10–ST-11). Verify with `--no-run`. ✅ (completed: 2026-12-11 05:59)
  - Scratch tree `598bda0231a3abc163af7b82896478d25bb817ef` adds only draft blob `254d8080130449eae282a45b1a031742efea032a`. SDK `--no-run` built the draft, and B1/G0 stayed 26/26. The draft includes free/dot panic twins, ordinary call priority, and compile-only diagnostics for nullable and raw hops, arity, `len`, and the three generic deferrals. Known limitations: unchanged.
- [x] 2.1.2 [spec-author] Add raw-store rejection, content and evaluation controls to the scratch suite (ST-12–ST-16). Verify with `--no-run`. ✅ (completed: 2026-12-11 08:21)
  - Added nine raw-store tests. ST-12 covers moved, uninitialized, unnarrowed-null and outside-`unsafe` values, plus a narrowed positive. ST-13 covers a view whose owner moves before the store or in the target index, plus a live-borrow positive. ST-14 covers locals read only by raw stores with no `W10000`. ST-15 covers copy, self-copy, owning and view replacement. ST-16 covers target-before-value order and an `E11211` target fault before an asserting value. Ordinary-store twins run before each raw form; their diagnostics and sites were first probed on the baseline compiler. The draft also fixes two harness defects: it drops `timeout`'s core note, because a piped core pattern overrides `ulimit -c 0`, and it pins the baseline `len(c)` site at the call. The SDK build succeeded. Known limitations: unchanged.
- [x] 2.1.3 Run the scratch suite against baseline sources. Verify the exact expected red and the compatibility controls; record the red-overlay tree. ✅ (completed: 2026-12-11 08:21)
  - Red overlay `ca1c1cc9004914509cebac8f6db38f4ed8c26909` adds only test blob `c94fa1526f7dc473c0f16d3ad344e17833aa18f0` (22 tests) to the phase baseline: 8 passed, 14 failed. The 11 `cstring` failures reach the dot form after their free twins pass, and fail on `E10212` (`E10219` when qualified). Three raw-store tests fail because the raw form is accepted after its ordinary twin is rejected. One test fails on the false `W10000` for `a` and `b`. Compatibility controls pass: `len`, dot-call priority, generic rejections, the narrowed and live-borrow positives, stack replacement, evaluation order and target fault. B1/G0 passed 26/26 on the overlay.

### Session 2.2: Implementation

- [x] 2.2.1 In scratch, fix concrete `cstring` panic via `compiler/src/sema/call.rs` and `compiler/src/own/{expr,call_check}.rs` and the raw-store RHS read via `compiler/src/own/expr.rs`. Verify ST-10–ST-16, then land the tests, fix, limitations and changelog together. ✅ (completed: 2026-12-11 08:30)
  - Candidate tree `00a0877eead51fb154aecdcccaa885e3a43a3d6b` keeps red-tested blob `c94fa152…` unchanged. Sema now accepts a `cstring` receiver for dot `panic`. Ownership reads that receiver as free `panic` reads its message: the bare empty state stays valid, explicit `cstring?` needs narrowing, and intermediate hops keep null and raw checks. `str` and `String` receivers keep their route, so no `call_check.rs` change was needed. The non-self-copy raw-store branch now runs one ordinary `eval(value)` after the pointer and index reads. That replaces the partial pointer-only walk; its helper is removed and the self-copy branch is unchanged. All 22 new tests pass. The spec check and 15 more suites pass: 632 library tests, B1/G0 spec 26 and impl 51, candidate diagnostics 70, per-instance 71, conditional-projection spec 230 and impl 224, evaluation order 103, loans 14, checker conformance 212, stage 56, compile-fail 3, NLL 60, codegen-run 54 and run-fault 6.
  - ST-21: all 119 base/candidate C pairs are byte-identical across host, nix20, nix13 and freestanding. These cover the 14 free `cstring` controls, the corpus, the phase-1 matrix cases, faults and the raw-store controls. The 27 rejections are unchanged and profile-expected, and no program was newly accepted. All 14 dot twins emit exactly the free form's C. Strict builds passed for the 14 dot units and 12 raw-store controls. Host runs printed `7`, `6 cd ef`, `ptr|outer|inner|value|9 0` and `5`. Known limitations: removed the concrete `cstring` case from #269 and the #271 entry on both pages; `CHANGELOG.md` records the newly rejected raw stores.
- [x] 2.2.2 Verify the phase checkpoint with the existing ownership/intrinsic oracles, ST-21's affected profile matrix, and the valid ownership controls under the sanitizer runners. Record green. ✅ (completed: 2026-12-11 08:31)
  - Landed `7093fbbf` (candidate tree `00a0877e…`). The existing ownership and intrinsic oracles and the ST-21 matrix are recorded under 2.2.1. The new suite passed 22/22 under the sanitizer runner convention: `RDC_ASAN=1` (non-PIE ASan with leak detection), then `RDC_UBSAN=1` (non-PIE, `-fno-sanitize-recover=all`). Every runnable valid control was sanitized and clean. Known limitations: unchanged beyond 2.2.1.

### Session 2.3: Hardening and gate

- [x] 2.3.1 Run correctness, memory-safety, emission-integrity and semantics reviews in waves of two. Verify findings with the focused green suite, sanitizer controls and base/head comparisons (ST-21). ✅ (completed: 2026-12-11 08:46)
  - Wave 1 (correctness, memory safety) on `7093fbbf` and wave 2 (emission integrity, semantics) on `575d0e11` found no critical or major finding in the change; the [findings ledger](05-findings.md#phase-2-reviews) has the details. Correctness probed about 80 programs, and the memory audit about 30 under ASan/UBSan, all clean. The semantics review swept all 235 `.clo` sources with identical diagnostics and C on base and head. The emission audit diffed those 235 sources on four profiles (940 pairs): zero C or status changes, and every accepted unit strict-built. Dot `cstring` twins matched the free form on all four profiles; newly rejected raw stores wrote no C. Two minor findings were repaired: a doc comment moved in `575d0e11`, and the changelog reason plus **Breaking** note in `65df43bb`. Pre-existing gaps were documented and tracked: #283 (a view of a temporary stored through a raw dereference), #284 (implied raw parameter store `E10024`), and `null.panic()`'s code, recorded on #269. Heap-temporary dot receivers release after the never-returning `cl_panic`, matching base `str` receivers. Known limitations: #283, #284 and `null.panic()` added.
- [x] 2.3.2 Preview and run the phase selector; record ST-22. ✅ (completed: 2026-12-11 09:54)
  - The live tree snapshot `738b1890dd3b49d1b2f075870d067c71e77c5852` (`b31dc5ab` plus the unchanged pre-existing local files) is unchanged before and after the run. The selector chose three legs for `compiler/src/{own/expr,sema/call}.rs` and the new test: `check`, `ubsan` and `asan`. All passed: the spec check (27 files, 121 compile-fail), 5,545 Rust test passes in 187 harness results, 21 UBSan suites and 49 ASan suites. The new read-check suite is in both sanitizer runs. A host restart cancelled the first run; it was rerun on the same snapshot after restoring the two reviewer briefs that a CodeOps install had overwritten. Known limitations: unchanged.

**Verify (gate)**: `make gate BASE=<phase 2 baseline tree>`

## Phase 3: Amiga behavior and metadata

> **Phase baseline tree**: `a626322153c13e1b9a81ea8a271882aa47fc6ba1` (`6aa3c7bb` plus unchanged pre-existing local files)
> **Reasoning**: high — chipset state, documentation contract and profile evidence

Reference: [Amiga corrections](03-02-amiga-corrections.md) · R6, R7 · AR-01, AR-07, AR-10

### Session 3.1: Specification tests

- [x] 3.1.1 [spec-author] Author the DMA case in scratch — `examples/robustness/protocol/dma-control.clo`, `docker/scripts/a500-fault-cleanup-smoke.sh` and one `Amiga13` inventory row in `compiler/tests/amiga_protocol_spec_test.rs` (ST-17). Verify with `bash -n` and the protocol suite. ✅ (completed: 2026-12-11 09:58)
  - Probe blob `b7b95f94…` reads `DMACONR & 0x07ff` and saves the actual bits. It then uses bit-only DMACON writes, clearing and then setting only the differing bits, to seed COPEN on and then off. It reads back off → on → off around `setDma(true)` and `setDma(false)` with the other control bits fixed, and restores the actual bits before any output. It prints `dmacontrol: ok` and returns 0, or one `dmacontrol: err seed … on … off … restored …` line and returns 20. The case `dma-control|dmacontrol: ok|ok|-` sits immediately before `chip-io`, which stays last (script blob `98f479a1…`, `bash -n` clean). One `Amiga13` inventory row was added (test blob `834c9507…`). The SDK protocol suite passed 2/2 in scratch, so the probe strict-builds on the debug and release lines. Known limitations: unchanged.
- [x] 3.1.2 [spec-author] Write the separate vocabulary and renderer checks in scratch — `tools/amiga-sdk/registry_test.sh` (ST-19). Verify `bash -n`; record the ST-18 clipping comparison. ✅ (completed: 2026-12-11 09:58)
  - Test blob `e64b8089…` (`bash -n` clean) collects each problem before failing. It checks `2.04` in each TSV with the other file as committed, the new `Min OS` header, and every capability row rendered with its own `min_os`. It checks the ten V37 rows at `2.04`, the V36 controls `SDK-DOS-004`/`SDK-EXE-011` at `2.0`, `SDK-EXE-007` at `3.0`, Bundle 8 at `2.04` and Bundle 9 at `1.3`. It also checks the public Bundle 8 row and total against registry-derived counts. Changing the same rows to `2.0` is accepted, so a `2.04` rejection is the vocabulary itself.
  - ST-18 side by side: `stdlib/std.amiga.graphics.clo:40,47` and the closing sentence of spec appendix-stdlib §9 promise that `graphics.library` clips screen `fill`/`draw`. Both limitations pages already say the screen calls are not clipped (#264). The window calls' layer-clipping statements agree everywhere. Known limitations: unchanged.
- [x] 3.1.3 Run the A500 and registry checks in the red overlay against baseline implementations. Verify the named DMA mismatch, restoration and guest completion; verify each TSV and renderer failure separately. Record the red-overlay tree. ✅ (completed: 2026-12-11 10:02)
  - Red overlay `64431c35d5b189abfe356111b5c3735eddbfa6ee` = the phase baseline plus the four test assets (`dma-control.clo`, the smoke case, the inventory row and `registry_test.sh`); the pre-existing untracked local files are absent. `make sdk-a500-fault-cleanup` booted A500/KS1.3 and printed `dmacontrol: err seed true true on false off true restored true` with the failing rc: the specific enable-readback mismatch. Both seeds and the disable readback held, and the actual control bits were restored. The other 20 cases passed with unchanged walker state, `chip-io` ran last, the done marker was reached, and the six text-clip copies matched. The baseline `setDma(true)` never sets COPEN, because the overlay's `dmacon` field sits at `$DFF000` (`BLTDDAT`), not `DMACON` at `$DFF096`.
  - `registry_test.sh` reported 17 problems, each on its own line: 2.04 rejected in the registry, 2.04 rejected in the bundles, no `Min OS` column, 82 rows without their minimum, the ten V37 rows at `2.0`, Bundle 8 at `2.0`, and the public Bundle 8 row and total. The V36/V39 controls and Bundle 9 passed. Known limitations: unchanged.

### Session 3.2: Implementation

- [x] 3.2.1 In scratch, fix `stdlib/std.amiga.custom.clo` and verify ST-17's focused A500 green. Then refresh only the `CustomRegs` row of `compiler/tests/fixtures/deep_type_walks/base-sizes.txt` before any workspace gate. Correct the authorized examples in `spec/07-structs.md`, `spec/appendix-amiga.md`, `spec/appendix-stdlib.md`, the volatile-MMIO corpus README, and `site/language/mmio.md`; verify ST-20 and ST-21's DMA access check. Land the tests, inventory, wrapper, pin and affected docs in one checkpoint, excluding unfinished registry assets. ✅ (completed: 2026-12-11 10:07)
  - Green tree `0adb526013545d5f4b98f1bfbeec7bb5a6abc132` keeps the red-tested probe, case and inventory row unchanged. The overlay is now one `volatile u16` field at `DMACON` (`$DFF096`). `setDma(true)` writes `$8080` and `setDma(false)` writes `$0080`, with no read of the write-only register. The emitted C on both Amiga profiles has `ClCustomRegs { volatile u16 dmacon; }` based at 14676118 (`0xDFF096`) and one store per branch (`32768u | 128u`, `128u`). `make sdk-a500-fault-cleanup` (A500/KS1.3) passed: `dma-control: ok` with unchanged walker state, every other case ok, `chip-io` last, and the six text-clip copies matched.
  - ST-20: the layout pin drifted only on `m68k CustomRegs` (`packed=6 … cop1lc@2/2` → `packed=2 abi=2/2 fields=dmacon@0/0`); only that row changed, then the pin passed. All six corrected snippets, the real `setDma` import, and the stdlib-appendix module with a caller strict-built (`-Werror`, zero warnings) on nix20 and nix13. The snippets are the spec 07 overlay and `enableCopper`, the appendix-amiga wrapper, the register-base row and the MMIO-page struct. The old MMIO-page struct (`volatile color: u16`) did not parse (`E20005`). The spec check, protocol suite 2/2 and corpus suite 6/6 passed. The corpus program and its expected output are unchanged. Docs: AR-07 authorized edits to spec 07 §7, appendix-amiga §4, both appendix-stdlib rows, the corpus README and `site/language/mmio.md`. The #281 limitation row is removed. The no-auto-restore chip-state note keeps the application-write boundary and adds the observed A500 readback. `CHANGELOG.md` records the fix. Registry test assets remain in scratch for 3.2.3.
- [x] 3.2.2 Correct the screen-drawing contract — `stdlib/std.amiga.graphics.clo`, the authorized §9 paragraph in `spec/appendix-stdlib.md`, and the affected limitations and changelog. Verify ST-18 and `./spec/check.sh`. ✅ (completed: 2026-12-11 10:08)
  - The `fill`/`draw` comments in `std.amiga.graphics` and the authorized §9 paragraph (AR-10) now say: the screen RastPort has no layer, nothing clips the call, and the caller keeps coordinates inside the screen bitmap. The window calls keep their layer-clipping statement. The docs section 20 limitation cites the contract and the window distinction. The site summary's "not clipped (#264)" statement was already accurate. `CHANGELOG.md` records the documentation correction; the calls are unchanged. ST-18 now agrees across all four sources, and no stale "`graphics.library` clips" promise remains in `stdlib`, `spec`, `site`, `docs` or the README. The spec check, 20 stdlib unit tests, docgen 9/9 and the guide links 4/4 passed. Known limitations: updated the #264 entry's wording; the limitation stands.
- [x] 3.2.3 In scratch, update `tools/amiga-sdk/registry.sh`, the two SDK TSVs, `docs/amiga-sdk/README.md`, and the public minimums and derived counts listed in the [registry design](03-02-amiga-corrections.md#registry-minimums-r7-ar-01). Regenerate `docs/amiga-sdk/coverage.md` using `make sdk-registry`. Verify ST-19 before landing the test, renderer, TSVs, generated table and docs together. ✅ (completed: 2026-12-11 10:09)
  - `registry.sh` accepts `2.04` and renders a `Min OS` column in each per-capability table. The registry README documents `2.04` (V37) and keeps tested-ROM labels and hardware out of `min_os`. Bundle 8 and the ten named rows changed from `2.0` to `2.04`, and their "(2.0+)" capability labels now read "(2.04+)". The KS2.05/KS3.1 evidence text, Bundle 9 (`1.3`), `SDK-EXE-007` (`3.0`) and the V36 rows (`2.0`) are unchanged. `make sdk-registry` regenerated `coverage.md`, and `registry.sh check` reports 82 capabilities in 11 bundles. Public pages: `site/amiga/sdk-coverage.md` shows Bundle 8 as 2.04 with 5/5 and the total as 82/82 (was 2.0, 4/4 and 81). The 82 count is synchronized in `site/amiga/index.md`, `site/status.md`, `site/guide/roadmap.md`, `site/language/index.md` and `site/project/brief.md`; no stale 81 count remains. `site/amiga/index.md` and `site/amiga/profiles.md` state the Workbench/icon/expansion V37 minimum while the `hosted-amiga` profile stays 2.0+. `CHANGELOG.md` records the change (#275).
  - ST-19 green: the red-tested `registry_test.sh` blob `e64b8089…` landed unchanged and reports `OK (11 bundles)`. All 17 red problems are resolved, and the V36/V39 and Bundle 9 controls still hold. Known limitations: unchanged. The Kickstart 2.04 minimum for sizable Workbench windows was already documented, and no limitation described the registry gap.
- [x] 3.2.4 Verify all three checkpoints together. Run `./spec/check.sh`, the SDK registry and protocol tests, and `make corpus-amiga`; record ST-17–ST-20 evidence with the observed ROM and profile. ✅ (completed: 2026-12-11 10:11)
  - Live snapshot `68508756d0556ba7b5e1d3840d9438ad4be144f6` (`ea7f27e3`; unchanged before and after): spec check OK (27 files, 121 compile-fail), protocol suite 2/2, corpus suite 6/6, `registry_test: OK (11 bundles)`. `make corpus-amiga` emitted and built `volatile-mmio` on `hosted-amiga` with output matching the golden, and all portable programs matched. vbcc builds stayed warning-free, and the build-only programs built.
  - ST-17: A500, Kickstart 1.3 ROM, `hosted-amiga-13` (nix13 release line), FS-UAE through `make sdk-a500-fault-cleanup`. Red failed only `dma-control`, on the enable readback, with the machine restored and the done marker reached. Green printed `dmacontrol: ok` with unchanged walker state. ST-18 and ST-19 are recorded under 3.1.2, 3.2.2 and 3.2.3. ST-20: the layout pin changed only `CustomRegs`, the MMIO corpus input and stdout are unchanged, its host-import rejection is still covered by the corpus suite, and `vamos` completes it. The positive snippets strict-built on nix20 and nix13.
  - ST-21: 364 unit/profile pairs from the corpus, `spec/tests/run`, examples and benchmarks were compared on four profiles, base compiler (phase 3 baseline) against head. 156 were byte-identical and 188 rejected by both, with no status change. 16 differ only in `#line` numbers, because the `std.amiga.graphics` contract comment grew by three lines. 4 changed code: `volatile-mmio` and `dma-control` on `hosted-amiga`/`hosted-amiga-13`. Their diff is exactly the overlay change: the `cop1lc` member is removed, the base moves from 14675968 (`$DFF000`) to 14676118 (`$DFF096`), and the two `dmacon` read-modify-writes become `32768u | 128u` and `128u` stores. Known limitations: unchanged beyond 3.2.1–3.2.2.

### Session 3.3: Hardening and gate

- [x] 3.3.1 Run correctness and `amiga-platform-reviewer` reviews, including case isolation/restoration, the layout pin, registry evidence and C blast radius. Verify findings with the focused Amiga and metadata controls. ✅ (completed: 2026-12-11 11:23)
  - Both reviews returned and their findings are repaired: see the [findings ledger](05-findings.md#phase-3-reviews). RV3-001 (`enableCopper` import → `setDma`) and RV3-002 (COPEN-only probe writes; new red `eb78f68d…`) were major; RV3-003–005 were minor. The phase gate's A500 run printed `dma-control: ok` for probe blob `a5028f41…` with unchanged walker state, which is the green for the revised probe. Known limitations: the readback note now says the A500 is emulated (FS-UAE).
- [x] 3.3.2 Preview and run the phase selector with the comparison-mode snapshot controls; record ST-22. ✅ (completed: 2026-12-11 11:23)
  - The selector previewed on snapshot `9834c80b8f7220bdb46cf7640bc14d9213d655af` (`732f56da`) chose `verify` (Amiga-platform paths) and `site-check` (`HomePage.vue`). In `make verify`, `check` passed: the spec check plus 5,545 Rust test passes in 187 harness results. Then `bench-shape`, UBSan (21 suites), `drop-helpers` and every FS-UAE gate passed. The A500 gates: smoke, boing, sprites, paddle, text, assets, gui, exec, fault-cleanup with `dma-control: ok`, and diskfont. Then A600 services and add-ons, A600/KS3.1 add-ons, A1200 workbench, A1200/KS3.0 add-ons, A1200 add-ons, and the A1200 and A4000 RTG gates. The `differential` also passed. `corpus-fs-uae` then failed before any guest output: FS-UAE exited with an X `MIT-SHM` `BadValue` (`X_ShmPutImage`) on the private Xvfb display. That host-display failure is filed as #285. On the same unchanged snapshot, a rerun of `corpus-fs-uae` matched both programs, and the unreached `run-fault-amiga` matched all faults (16 on `hosted-amiga`, 15 on `hosted-amiga-13`) with no leaks. `site-check` built the site cleanly. The snapshot matched before and after. Known limitations: unchanged.

**Verify (gate)**: `make gate BASE=<phase 3 baseline tree>`

## Phase 4: Close-out and release handoff

> **Phase baseline tree**: Record after phase 3 is verified; close-out uses the plan baseline.
> **Reasoning**: high — whole-change verification and disposition of open issues

- [x] 4.1.1 Run the whole-diff correctness, semantics, memory-safety, emission-integrity and Amiga-platform reviews in waves of two. Verify review fixes and account for all emission differences through ST-21. ✅ (completed: 2026-12-11 12:06)
  - Phase 4 baseline: the plan baseline `835819557855251e69c89e9fa12c2adf0d300cdf` for close-out; phase 3 ended at snapshot `e7cdb474aef9d7ca506a5f521ab7dd8be5890111` (`7e8a4733`). Wave 1 (correctness, semantics) is recorded in the [findings ledger](05-findings.md#close-out-reviews) with every finding repaired or tracked. Waves 2 (memory safety, emission integrity) and 3 (Amiga platform) found no critical or major finding. They accounted for every emission difference across 236 committed, 256 fuzzer-generated, 4,762 inline-test and 279 captured candidate programs: the intended `setDma` overlay and `#line` renumbering. Wave 3's two documentation findings are repaired. Known limitations: wave 1 added #286–#288 and the opaque-member shape under #269; waves 2–3 changed none.
- [x] 4.1.2 Reconcile `CHANGELOG.md`, `docs/known-limitations.md`, `site/guide/known-limitations.md`, the release index and the roadmap. Verify the documentation against the tested profiles, ROMs and approved #269 deferral; check modified links. ✅ (completed: 2026-12-11 12:07)
  - The fixed issues (#262, #265, #270, #271, #275, #280, #281, #282 and concrete #269) appear in `CHANGELOG.md` and on neither limitations page. #264 is in the changelog as a documentation correction, and its limitation stays on both pages. Generic #269 keeps its row, now listing the opaque-member `c.m.panic()` shape. The new trackers are listed as limitations and not as changes: #283, #284, #287 and #288 on both pages, #286 on the authoritative page only. The changelog's **Breaking** notes cover every program class the plan newly rejects. Tested profiles and ROMs are stated as run: A500/KS1.3 (FS-UAE, emulated) for `dma-control`, and the KS2.05/KS3.0/KS3.1 add-on gates unchanged; no physical-hardware claim is made. The release index row and the roadmap row record the state. All 906 relative links in the 25 changed Markdown files resolve; one checker hit was the code text `fs[0](1)` in an older roadmap row, not a link. `site-check` built the site at the phase 3 gate. Known limitations: unchanged by this task.
- [x] 4.1.3 Preview and run the close-out selector from the plan baseline with comparison-mode snapshot controls; run the site Markdown build if not selected (ST-22). ✅ (completed: 2026-12-11 13:19)
  - Close-out snapshot `50a5a4c614cf1fb9c2b324655dc74ae823ac9a21` (`8fc9759c`) was unchanged before and after the run. From the plan baseline `835819557855251e69c89e9fa12c2adf0d300cdf`, the selector chose `asan` (ownership paths), `verify` (Amiga-platform paths) and `site-check` (`HomePage.vue`). All passed in one uninterrupted run. ASan ran 49 suites. In `make verify`, `check` passed the spec check (27 files, 121 compile-fail) and 5,545 Rust test passes in 187 harness results; then `bench-shape` (GCC, nix13 and vbcc warning-free), UBSan (21 suites) and `drop-helpers` passed. Every FS-UAE gate passed: the A500/KS1.3 smoke, boing, sprites, paddle, text, assets, gui, exec, fault-cleanup with `dma-control: ok` and diskfont; A600/KS2.05 services and add-ons; A600/KS3.1 add-ons; A1200/KS3.1 workbench and add-ons; A1200/KS3.0 add-ons; and the A1200 UAEGFX and A4000 Picasso IV RTG gates. The `differential` and `corpus-fs-uae` matched, and `run-fault-amiga` matched all faults (16/15). `site-check` built the site. Known limitations: unchanged.
- [x] 4.1.4 Record issue evidence. Request the owner's closure and project-card rulings; #269 remains open for its three generic cases. Apply authorized tracker changes and search for duplicates before filing any new finding (AR-09). ✅ (completed: 2026-12-11 13:29)
  - Owner rulings (2026-12-11): close all eight fixed issues, keep #264 open for runtime clipping, and move closed cards to Done, leaving the rest. Closed as completed, each with a comment naming its fixing commits, tests and close-out gate evidence: #262 and #270 (`bbc2fddd`, `0b194643`, `11f060fc`), #265, #282 and #280 (`bbc2fddd`, `0b194643`), #271 (`7093fbbf`), #275 (`ea7f27e3`) and #281 (`92a992d3`, `732f56da`; emulated A500/KS1.3 evidence). #264 has the documentation-remedy comment and is retitled as the runtime-clipping follow-up. #269 stays open for its generic cases, with the concrete status and the opaque-member shape commented. The eight closed issues' project cards are Done. #264, #269 and the new trackers #283–#288 stay in Inbox with proposed Release/Batch values and none are on the milestone. Each new tracker was filed after a duplicate search, under the standing permission. Known limitations: unchanged.
- [x] 4.1.5 Record the release handoff after verified #281 and the other acceptance criteria. Leave installer acceptance and publication with `release-1.5.0`. ✅ (completed: 2026-12-11 13:29)
  - Handoff to [`release-1.5.0`](../v1.5.0-release/00-index.md): every acceptance criterion holds. (1) R1–R7 pass their behavior and compatibility cases. (2) Newly rejected code writes no C. Newly accepted concrete calls strict-build and run, and accepted controls keep their C apart from the intended `setDma` overlay and `#line` renumbering. (3) The phase and close-out reviews have no unresolved critical or major finding; the limitations pages and changelog match verified behavior; tracker changes followed the owner's AR-09 rulings. (4) The #281 readback passed on an emulated A500 with Kickstart 1.3 (FS-UAE, `hosted-amiga-13`), with no physical-hardware claim. `develop` is at the close-out record with the plan complete. Installer acceptance, version moves, the release notes and publication stay with `release-1.5.0`. Known limitations: unchanged.

**Verify (gate)**: `make gate BASE=<plan baseline tree>`

## Dependencies and success

Phase 1 sets the shared intrinsic rules before phase 2 uses them. Phase 3
consolidates Amiga changes in one platform phase. Phase 4 requires all three
verified phase outputs. Completion is the [requirements acceptance criteria](01-requirements.md#acceptance-criteria)
with every checklist item verified and no unresolved critical or major finding.
