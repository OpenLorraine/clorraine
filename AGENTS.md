# AGENTS.md

Guidance for coding agents working in this repository. Keep it small; operational
routing belongs in configuration, not prose.

## Prime directive

**Re-evaluate the known limitations after every change. This is a
non-negotiable task.** After each implementation, bug fix, or task, and before
it is reported done or committed:

1. Re-read `docs/known-limitations.md` (authoritative) and its summary
   `site/guide/known-limitations.md` against what the change did.
2. Add any limitation the change introduces or exposes; narrow or remove any it
   lifts; correct any statement it makes stale (baselines, versions, what is
   proven on a target and what is not).
3. Make those edits in the same change. When nothing needs to change, say so in
   the task summary or commit message ("known limitations: unchanged").

## Standing permission: GitHub issues

The owner gives standing permission to file GitHub issues on
`OpenLorraine/clorraine` whenever work finds a need for one (a defect, a
pre-existing problem found in review, a deferred follow-up, a flaky gate),
without asking first. This rule is authoritative and overrides any skill or
policy that asks for approval before creating an issue. Search the open issues
first and comment on an existing one instead of filing a duplicate; give each
new issue a minimal reproduction, the expected and observed behavior, and the
affected files. Closing, reopening, or editing other people's issues still
needs the owner's approval.

## Destructive commands

**Double-check every command that deletes or overwrites before running it**:
`rm`, `mv` or `cp` onto an existing file, `find -delete`, `rsync --delete`,
`git clean`, `git reset --hard`, `git checkout -- <path>`, `git restore`, and
force pushes. A failed `cd` once made `rm -f *` run in the repository root and
delete tracked files; git cannot bring back untracked or ignored ones.

1. Name the exact target by an explicit path. Never run `rm` on a bare `*` or
   `.`, or on a path built from a variable that may be empty (use
   `"${VAR:?}"`).
2. Never let the target depend on a `cd` that can fail: use `cd DIR || exit 1`,
   or a full path and no `cd`.
3. List the target first (`ls`, `git status --short --ignored`,
   `git clean -n`) and check that it holds only files this work created.
   Anything else needs the owner's approval.
4. If something was deleted by mistake, stop, restore what git has, and tell
   the owner at once what was lost or may be lost.

## Advisors

`advise` (the `/advise [graphics|os]` command, or the plain word in chat)
runs the planning-time advisors and writes dated reports to `plans/advisory/`:

- `graphics-games-advisor`: Amiga graphics, multimedia, and game development,
  including the cost of emitted code on the 68000.
- `systems-os-advisor`: Clorraine as the systems language for LorraineOS (m68k
  now, ARM later), and the tools an OS needs; it reads `../../core`.

Run them when deciding what to build next: after a release or milestone,
before planning work in their domain, or when LorraineOS needs a capability.
Never run them during plan execution, and never act on a report without the
owner choosing the proposals. When the plain word `advise` arrives in chat,
follow `.opencode/commands/advise.md`.

## Engineering estimates

Always include an engineering effort estimate when proposing, planning,
triaging, or summarizing work. Use the roadmap scale:

- **S** — trivial task or mini-plan (up to about 5 tasks)
- **M** — one small plan (about 10–15 tasks)
- **L** — one full plan (about 20–40 tasks)
- **X** — two or three plans or a multi-phase plan
- **XL** — a program of several plans with its own release

If an item sits between sizes, state the larger size and why. Estimate scope,
not calendar time.

<!-- CODEOPS-PROJECT:START -->
## Project

The Clorraine compiler: a std-only Rust workspace with four members (`clc`,
`clc-ir`, `clc-front`, `clc-cbackend`), no external crates or build scripts, and
three binaries. `clc` compiles `.clo`
sources to one C99 translation unit; `clorraine` is the build/run driver;
`clorraine-lsp` is the stdio language server. The binaries are built for Linux
x86_64 and, from the same SDK image, for Windows 11 x64
(`x86_64-pc-windows-gnu`); `tools/setup/install.sh` and `tools/setup/install.ps1`
are the Linux and Windows installers.

Profiles:
- `host` — development and host test runs.
- `hosted-amiga` — m68k AmigaOS-compatible output (`m68k-amigaos-gcc`, `vamos`,
  FS-UAE).
- `hosted-amiga-13` — A500/Kickstart 1.3 baseline: 68000, OCS, 512 KB chip,
  `-mcrt=nix13`.
- `freestanding` — provisional m68k LorraineOS ABI: 32-bit, big-endian, no libc,
  console-only standard library.

The language is frozen under `spec/`. The compiler implements the corpus subset
plus the completed language surfaces (generics, lambdas, volatile/MMIO with
per-chip wrappers, and the v2 NLL borrow model). The embedded standard library
is `stdlib/`; the runtime shims are C in `compiler/runtime/`. Emitted C must stay
valid C99 and pass the strict host and Amiga toolchain legs. `tools/demo/`,
`tools/vscode/`, and `site/` are separate npm packages and are not part of the
Rust workspace.

## Commands

Run from the repository root. The Docker SDK image is the pinned toolchain. Use
`make -C docker exec CMD="..."` for one command inside it; do not nest quotes in
`CMD`. A host-only GitHub Actions workflow (`.github/workflows/check.yml`) runs
the spec check and workspace tests on pushes to `main` and on pull requests; it
is not the acceptance gate. `make check` and `make verify` remain
authoritative. Actions minutes are limited: verify locally, never push only to
see CI, and batch pushes.

Run the smallest gate that covers the change: `make gate` (with
`BASE=<commit or phase baseline tree>`; default `HEAD`) selects the legs from
the changed paths, prints why, and runs only those. Task and phase gates in
plans are `make gate BASE=…`, never `make verify`. `make verify` takes about 50
minutes (most of it FS-UAE boots): run it only before a release or once at a
plan's final close-out; `make gate` selects it by itself for a change that
reaches the Amiga platform. Extend the rules in `tools/gate/gate.py` when a new
path needs a different leg.

| Command | Purpose |
|---------|---------|
| `make gate [BASE=…] [DRY=1]` | Smallest covering gate: maps the paths changed since `BASE` (default `HEAD`) to legs (`check`, `ubsan`, `asan`, `corpus-amiga`, `differential`, tool suites, docs links, `site-check`, one FS-UAE gate's `sdk-*` target for its own script or fixture, or `verify` for Amiga-platform paths, the shared FS-UAE helpers, and the verify-only runner scripts), prints the reason for each, and runs them; `DRY=1` prints only |
| `make gate-test` | Unit tests of the gate selector; part of `make check` |
| `make emission-diff BASE=<commit> [ARGS=…]` | Build `clc` at the commit in a scratch worktree and compare its emitted C, exit status and stderr with the working tree's `clc` for every spec, example, benchmark and fuzzer-seed program and the fixtures in `compiler/tests/fixtures/typed_c_emission/` on all four profiles, also with `CLORRAINE_FORCE_DROP_HELPERS=1` and (host) `--diagnostics=json`; fails on any difference or compiler panic; `ARGS=--ignore-line-directives` leaves `#line` lines out. The proof for behavior-preserving compiler changes |
| `make emission-diff-test` | Unit tests of the emission diff (fake compilers); part of `make check` |
| `make check` | Fast gate: `./spec/check.sh`, `tools/amiga-sdk/registry_test.sh`, the short tool suites (`gate-test`, `emission-diff-test`, `bench-test`, `fuzz-test`, `setup-check`, `dist-check`), then `cargo test --workspace` and `cargo check --workspace --target x86_64-pc-windows-gnu` in the container, `fuzz-smoke`, and `fuzz-model-smoke` |
| `make asan` | Run every suite that references `RDC_ASAN` under AddressSanitizer, one suite per process; the runner links ASan children with `-no-pie` |
| `make ubsan` | Run every suite that references `RDC_UBSAN` under UndefinedBehaviorSanitizer; a known-overflow probe proves the leg is active, and the runner links children with `-no-pie`; part of `make verify` |
| `make drop-helpers` | Run `codegen_run_spec_test`, `corpus_spec_test`, `array_value_integrity_spec_test`, `deep_type_walks_spec_test`, and `run_fault_spec_test` under AddressSanitizer (a `cc` wrapper; an activation probe must fire), then `fuzz-smoke`, `corpus-amiga`, and `run-fault-amiga`, all with `CLORRAINE_FORCE_DROP_HELPERS=1` so every droppable struct and fixed array is released through a generated drop helper; part of `make verify` |
| `make fuzz-test` | Fuzzer unit tests; part of `make check` |
| `make fuzz-smoke` | Bounded deterministic differential fuzzer matrix (12 seeds, generated 0–15 on host, and the first seed of every generator family also under ASan/UBSan and on m68k); part of `make check` |
| `make fuzz-model [FUZZ_MODEL_ARGS=…]` | Random functions whose output a model of the language predicts (`tools/fuzz/model.py`): 200 packs of 40 of every family (`values`, `pointers`, `arrays`) under ASan/UBSan with leak detection, four of them also on m68k; reports the shortest failing function. Finds wrong values every C compiler agrees on. `--family`, `--seed-start`, `--packs`, `--size`, `--target-packs`, and `--stops` choose the run |
| `make fuzz-model-smoke` | The bounded run of the same generator: 50 packs of every family with the debug compiler, two of them also on m68k; a stop on a nested effect (#374, #416) is allowed; part of `make check` |
| `make fuzz-smoke-host` | Host-only fuzzer fallback; no m68k leg |
| `make fuzz` | Longer local fuzzer run (generated 0–255, full host/sanitizer matrix) |
| `make differential` | Compare host and hosted-amiga stdout for `buffer-container`, `file-copier`, and `string-parser`; `DIFF_ONLY=1` re-diffs an existing `OUTDIR` |
| `make verify` | Full acceptance: `check`, `bench-shape`, `ubsan`, `drop-helpers`, `sdk-a500-smoke`, `sdk-a500-boing`, `sdk-a500-sprites`, `sdk-a500-paddle`, `sdk-a500-text`, `sdk-a500-assets`, `sdk-a500-gui`, `sdk-a500-exec`, `sdk-a500-fault-cleanup`, `sdk-a600-services`, `sdk-a1200-workbench`, `sdk-a500-diskfont`, `sdk-a600-addons`, `sdk-a600-ks31-addons`, `sdk-a1200-ks30-addons`, `sdk-a1200-addons`, `sdk-a1200-rtg`, `sdk-a4000-rtg-piv`, `differential`, `corpus-fs-uae`, and `run-fault-amiga`; the FS-UAE legs need the SDK X display and the licensed media under `~/amiga` |
| `make corpus-amiga` | Build/run the portable corpus on hosted-amiga (`m68k-amigaos-gcc` + `vamos`); vbcc build-only; build FS-UAE-only programs |
| `make corpus-fs-uae` | Boot the FS-UAE-only programs and diff captured output |
| `make run-fault-amiga` | Run the runtime-fault programs under `vamos` on `hosted-amiga` and `hosted-amiga-13` (sixteen and fifteen); fail on any leaked memory or library open |
| `make run FILE=…` / `make build FILE=…` | Build (and run) one program in the container; set `PROFILE=hosted-amiga\|hosted-amiga-13\|freestanding`, `EMULATOR=1`, `CAPTURE=1` |
| `make toolchain-check TOOLCHAIN=…` | Build hello, the portable corpus, and freestanding with an extracted upstream rc24 toolchain; local product check, not part of `make check` |
| `make fs-uae-check KICKSTART=… [TOOLCHAIN=…]` | Run hello, the four hosted-amiga corpus programs, one hosted-amiga-13 corpus program, and an rc-1 negative in a real A1200/KS3.1 FS-UAE; compare output and reject a surviving emulator/Xvfb process |
| `make dist` | Build the Linux and Windows release binaries, then write the four candidate assets (Linux archive, Windows zip, `install.sh`, `install.ps1`) and one `SHA256SUMS` under `build/dist`; no publication. The VS Code extension is published to the Marketplace by `.github/workflows/publish-vscode.yml`, not shipped with the release |
| `make dist-verify` / `make dist-check` | Verify the candidate layout, pins, and hashes (`--verify` rebuilds `install.ps1` and checks every zip entry); run the hermetic installer/producer/acceptance/removal tests, including the Windows packaging and evidence suites |
| `make acceptance CANDIDATE=… TOOLCHAIN_ARCHIVE=… KICKSTART=… KICKSTART13=… PUBLISH_RUN=… PUBLISH_SHA256=… [EDITOR_CONFIRMED=1]` | Install the exact candidate (with the Marketplace extension) into an isolated HOME, run the rc24/FS-UAE matrix, and write local acceptance evidence naming the installed extension and its publish run |
| `make acceptance-check EVIDENCE=… CANDIDATE=…` | Validate a recorded Linux or Windows acceptance record against the candidate bytes and corpus goldens; Windows records come from `tools/setup/acceptance.ps1` |
| `make -C docker exec CMD="cargo build --workspace"` | Build `clc`, `clorraine`, and `clorraine-lsp` at `target/debug/` |
| `make -C docker exec CMD="target/debug/clorraine run FILE.clo"` | Driver directly: `run`, `build`, or `emit` (`-p host\|hosted-amiga\|hosted-amiga-13\|freestanding`, `--release`, `--size`, `--capture`, `--emulator`, `--emit-c`, `--explain CODE`, `--doc [-o DIR] FILE...`, `--diagnostics=json`) |
| `make sdk-registry` / `make sdk-issues` | Validate the Amiga SDK registry, regenerate `docs/amiga-sdk/coverage.md`, and write per-bundle issue bodies |
| `make sdk-a500-smoke` | Build hello for `hosted-amiga-13`, decrypt the licensed Kickstart 1.3 ROM locally, boot the ADF in FS-UAE as an A500, and compare the captured screen line |
| `make sdk-a500-boing` | Build the native-video Boing demo for `hosted-amiga-13`, see its live custom display on the A500/KS1.3 run, and compare the final frame-checksum line |
| `make sdk-a500-sprites` | Build the sprite demo for `hosted-amiga-13`, see the live sprite screen on the A500/KS1.3 run, and compare the hardware-collision line |
| `make sdk-a500-paddle` | Build the audio/input paddle game for `hosted-amiga-13`, see the live court on the A500/KS1.3 run, and compare the hit/audio/input line |
| `make sdk-a500-text` | Build the scrolling text/layers demo for `hosted-amiga-13`, see the held layer frame on the A500/KS1.3 run, and compare the measured text line |
| `make sdk-a500-assets` | Build the ILBM viewer for `hosted-amiga-13` in release mode, see the held image frame on the A500/KS1.3 run, and compare the DOS/asset report line |
| `make sdk-a500-gui` | Build the Intuition GUI demo for `hosted-amiga-13`, drive it headlessly on Xvfb with the Amiga-key shortcuts, compare its native screen capture and report line, then compare three host-window crops (the arrow pointer and the File and Help menus, driven with the host mouse under FS-UAE's input grab) with their goldens; `CAPTURE_GOLDEN=1` rewrites the crop goldens |
| `make sdk-a500-exec` | Build the Exec demo for `hosted-amiga-13`, boot it on the A500/KS1.3, and compare the report line and the 620x22 line golden |
| `make sdk-a500-fault-cleanup` | Build the fault-cleanup probes and the test-only walker for `hosted-amiga-13`, boot A500/KS1.3 with the Workbench 1.3.5 HDF and a per-run capture ADF in DF1, send Ctrl-C with `xdotool` to the three break probes, and assert that each probe leaves the walker's system state unchanged, including the Shell's current directory and its lock identity; every case starts in `SYS:S`; the interrupt case runs `irq-probe` under the test-only `irq-chain` fixture and asserts that the fixture's lower servers ran on every pass; `blit-race` and `sprite-close` check the layer blitter wait and the sprite blank at screen close; `menu-limits` checks the menu bar and item refusals; `cd-twice`, `cd-fault`, and `cd-break` check the directory restore; the `text-clip` crash-safety probe also checks free chip memory and compares its six edge-clipped text copies with a reference in the native capture; the `text-width` crash-safety probe measures 5,000- and 40,000-byte texts in topaz 8 and diamond 12 past graphics' 16-bit width; the last case, `chip-io`, reads the DF1 bootblock through trackdisk with 512 KB of slow RAM pinned |
| `make sdk-advanced-build` | Build the Workbench and services demos plus the two test-only Workbench fixtures, the test-only interrupt-chain fixture, the resize-probe driver, and a nix20 build of the test-only walker |
| `make sdk-a600-services` | Build the advanced demos/fixtures, boot A600/KS2.05, start the ROM Workbench, and assert the Workbench and services report lines |
| `make sdk-a1200-workbench` | Build the advanced demos/fixtures, boot A1200/KS3.1, assert the report lines, assert the capture's default palette, and compare the native Workbench capture and AppIcon crop goldens; then the test-only `wb-resize-driver` fixture starts the `wb-resize` probe, covers and uncovers its sizable window, resizes it with `SizeWindow`, and reads the repainted marker from the screen |
| `make sdk-bundle9-build` | Build the release Bundle 9 hosted-amiga demos |
| `make sdk-rtg-build` | Build the release Picasso96 RTG demo (`optional-rtg`) the two RTG gates boot |
| `make sdk-a500-diskfont` | Build the diskfont demo for `hosted-amiga-13`, boot A500/KS1.3 with the Workbench 1.3.5 HDF, and assert `diskfont: ok h 12` |
| `make sdk-a600-addons` | Boot A600/KS2.05, assert the Exec/args/services/intuition lines, drive the ASL requester on Xvfb, assert the intuition capture's default palette, that its integer gadget is drawn, and that its text and string gadgets draw no label to their left, then run the `clip-iff` crash-safety probe and the `clip-reject` and `clip-text` protocol probes on the 2.04 clipboard device and wait for the startup-sequence's `done.txt` |
| `make sdk-a600-ks31-addons` | Boot A600/KS3.1 and assert `ll: ok v 40`, `nv: ok n 23 size 30`, and the zero-padding line `nvpad: ok size 30 pad 0` |
| `make sdk-a1200-ks30-addons` | Boot A1200/KS3.0, assert `pool: ok 1`, `boopsi: ok val 42`, and the test-only colorwheel probe's line, assert the capture's default palette, and compare the BOOPSI capture |
| `make sdk-a1200-addons` | Boot A1200/KS3.1 with Workbench and the host echo peer, assert the datatypes, network, and AmigaGuide lines and the drawn datatypes picture (`docs/amiga-sdk/a1200-datatypes.png`), then run the six crash-safety probes from `examples/robustness/crash-safety/` (`clip-raw` before `clip-iff`, while the clipboard unit is still empty; `text-offscreen` last of them) and the `clip-reject`, `clip-text`, `dt-order` (bracketed by the test-only walker, whose screen and window counts must not change), and `card-twice` protocol probes, then `irq-probe` under the test-only `irq-chain` fixture, and wait for the startup-sequence's `done.txt` |
| `make sdk-a1200-rtg` | Boot A1200/KS3.1 with Picasso96 and FS-UAE UAEGFX, assert the 32-bit RTG report and PPM capture, and write `docs/amiga-sdk/a1200-rtg.png` |
| `make sdk-a4000-rtg-piv` | Boot A4000/KS3.1 with Picasso96, the emulated Picasso IV Zorro III card, and the 7.4 flash ROM, assert the 24-bit RTG report and PPM capture, and write `docs/amiga-sdk/a4000-rtg-piv.png` |
| `cargo test --workspace` | Rust tests; run inside the container via `make check` |
| `make bench` | Trace the benchmark suite in the pinned container and write `build/perf/head.json`, including each program's linked vbcc text size |
| `make bench-fast` | Same suite without the m68k trace; writes `build/perf/head-fast.json` |
| `make bench-base COMMIT=…` | Build the base `clc` from a commit and write `build/perf/base.json`; retains `build/perf/base-clc` |
| `make bench-compare` | Enforce the comparison invariants and any declared `REQUIRE` expectations between `base.json` and `head.json`; empty `REQUIRE` checks the 1% no-regression guard only (instructions, GCC `.text`, and linked vbcc `.text`); both documents must record the same known vbcc toolchain and flags, so regenerate an older base with `make bench-base` |
| `make bench-flags` | Run the same-compiler old-vs-GC-vs-shipped flag audit, assert the size/runtime floors, and write `build/perf/flags.json` |
| `make bench-compile` | Measure release `clc` wall time and peak RSS on the spec corpus, benchmarks, large examples, and generated inputs; write `build/perf/compile-head.json` |
| `make bench-test` | Harness unit tests; also part of `make check` |
| `make bench-shape` | Build the generated-C shape fixture with m68k GCC, vbcc, and the freestanding profile |
| `make demo-check` | Type-check and test `tools/demo/` (`tsc --noEmit`, `node --test`) |
| `make site-dev` / `make site-check` | Preview the VitePress site locally; `site-check` performs a clean install and production build and fails on dead internal links |
| `make setup` | Detect the SDK; `FETCH=1` builds missing public components, `DRY=1` prints the plan, `YES=1` skips confirmation; never downloads media |
| `make setup-check` | Docker SDK installer tests; also part of `make check` |
| `make vscode-check` | Build the server in the container, type-check and test `tools/vscode/`, package a `.vsix`, audit it, and run the packaged client |
| `make vscode-package` | Build and package `build/vscode/clorraine-<version>.vsix` |
| `make demo`, `make demo-youtube`, `make channel-assets` | Host-only media renders; `demo`/`demo-youtube` need Chrome, VHS, ffmpeg, and the SDK/emulator; `channel-assets` needs Chrome |

## Layout

| Path | Contents |
|------|----------|
| `spec/` | Frozen specification: chapters, grammar, diagnostics registry, and golden data (`spec/tests/{compile-fail,run,staged,corpus}`) |
| `stdlib/` | Embedded standard library (`std.*.clo`), including `std.iff`, `std.math`, `std.amiga.video`, `std.amiga.ilbm`, `std.amiga.sprite`, `std.amiga.audio`, `std.amiga.input`, `std.amiga.timer`, `std.amiga.text`, `std.amiga.layers`, `std.amiga.exec`, `std.amiga.icon`, `std.amiga.workbench`, `std.amiga.expansion`, `std.amiga.picasso96`, and the other Amiga modules (`std.amiga.*`) |
| `compiler/src/` | `clc`: three binaries, compiler driver, `clorraine` driver, docgen, LSP and re-exports for `clc::…` callers |
| `compiler/ir/src/` | `clc-ir`, the lowered program both sides use: `graph`, `concrete`, `plan`, `decls` (with `Program`, the backend's input), `types`, `ops`, `span`, `diag`, `profile`, and `build`, the constructors only the front end uses |
| `compiler/front/src/` | `clc-front`: `analysis`, `lex`, `token`, `parse`, `ast`, `load`, `resolve`, `sema`, `types` (the type table, `types/facts/`), `consts`, `own`, `ir` (instances, concrete preparation, the planner, the verifier), `stdlib`, `borrow`, `ffi`, `init_graph`, `stack`. It re-exports the `clc-ir` modules it uses |
| `compiler/cbackend/src/` | `clc-cbackend`: `codegen`, C name data, `abi` and runtime shim embedding. It depends on `clc-ir` only and may not name `clc_ir::build` or what lists recipes or changes a plan, in tests either. |
| `compiler/runtime/` | C runtime shims: `shim_host.c`, `shim_hosted_amiga.c` plus the 2.0+ `shim_hosted_amiga_20.c` and optional suffixes, `shim_freestanding.c`, and the vendored `picasso96.h` definitions |
| `compiler/tests/` | Rust integration test drivers |
| `benchmarks/` | Generated-C benchmark fixtures (not spec goldens) |
| `tools/perf/` | Benchmark harness and its unit tests |
| `tools/fuzz/` | Deterministic differential fuzzer, committed seeds and goldens, the generator of programs with a known output (`model.py`, `values.py`, `packs.py`), and their unit tests |
| `tools/gate/` | `make gate` selector (changed paths → gate legs) and its unit tests |
| `tools/emission/` | Base/head emission diff (`make emission-diff`) and its unit tests |
| `docker/` | Pinned Amiga SDK: toolchain config, scripts, and emulator wrappers |
| `.github/workflows/` | Host-only GitHub Actions checks (`check.yml`), the Pages site build/deploy (`docs.yml`), and the manually dispatched Marketplace publish of the VS Code extension (`publish-vscode.yml`, Trusted Publishing, `marketplace` environment, `v*` tags only) |
| `demo/` | Demo story (`story.ts`), per-file scaffold, Vim syntax file, recorder shim, and committed poster; rendered media is ignored |
| `tools/demo/` | `@clorraine/demo`, the zero-build TypeScript render toolkit (headless Chrome, Shiki, VHS, ffmpeg) |
| `tools/setup/` | Fetch/detect SDK installer and its Python unit tests; the Linux and Windows CLI installers (`install.sh`, `install.ps1`), the candidate producer (`package.sh`, `pe_check.py`), the acceptance producers and checker, and the Windows test-host helper (`windows-remote.sh`, `windows-desktop-run.ps1`) |
| `tools/vscode/` | VS Code extension package (`openlorraine.clorraine` on the Visual Studio Marketplace), LSP client, headless tests, and the release version guard (`scripts/release-version.mjs`); maintainer notes in `DEVELOPMENT.md` |
| `site/` | Public VitePress documentation site, custom theme, screenshots, and OG image; deployed by `.github/workflows/docs.yml` |
| `editors/` | Canonical editor assets: `clorraine.tmLanguage.json`, consumed by the demo toolkit and enforced against the EBNF by `make check` |
| `examples/` | Small example programs, including the hosted-amiga acceptance programs under `examples/amiga/`, the target-side fault probes under `examples/robustness/`, and a compile-fail ownership sample |
| `plans/` | CodeOps plans (one directory per feature) and `plans/00-roadmap.md`; flat layout |
| `docs/`, `spikes/` | Documentation index, the C-to-Clorraine guide, the Linux and Windows CLI guides (`docs/linux-cli.md`, `docs/windows-cli.md`), findings/ergonomics notes, `docs/known-limitations.md`, and toolchain spike records; `RELEASE.md` and `THIRD_PARTY_NOTICES.md` sit at the root |

## Testing

- `compiler/tests/*_spec_test.rs` are **specification tests**. The core suites
  (`stage`, `compile_fail`, `codegen_run`, `run_fault`, `determinism`, `corpus`,
  `graphics`) derive from `spec/`; feature suites derive from their approved
  requirements. They are an immutable oracle: a failing spec test means the
  implementation is wrong, never the test.
- `compiler/tests/*_impl_test.rs` are **implementation tests** for internals and
  emitted shapes. Feature suites follow the `<feature>_spec_test.rs` /
  `<feature>_impl_test.rs` naming; list `compiler/tests/` for the current set.
  Some pin emitted C text; update a pin only for the intended emission change.
- `#[cfg(test)] mod tests` in each member holds focused unit tests.
- `compiler/tests/backend_boundary_spec_test.rs` checks the manifests and what the
  backend's sources name; `drop_boundary_spec_test.rs` checks that `clc-ir` offers
  no way to decide a drop. Everything `clc-ir` offers is a line of
  `compiler/tests/fixtures/drop_boundary/offered.txt`, and a method that changes a
  record is in `compiler/tests/backend_boundary/refused.rs`; add to either only on
  purpose. Tests that need the full pipeline live in
  `compiler/tests/` and use `clc_cbackend::codegen::test_support` via a dev-dependency.
- `tools/demo/test/*.spec.test.ts` and `*.impl.test.ts` follow the same split;
  `render.smoke.test.ts` is opt-in (`DEMO_E2E=1`, Chrome + ffmpeg).
- The Windows installer suites `tools/setup/tests/install.{spec,impl}.test.ps1`
  run in Windows PowerShell 5.1 on a Windows 11 x64 host, not in `make check`.
  `tools/setup/windows-remote.sh push HOST DIR` copies a folder to that host
  (never ROMs) and `run HOST -- COMMAND` runs a command in its signed-in desktop
  session; the rc24 compiler does not start from an SSH logon. Windows
  acceptance runs `tools/setup/acceptance.ps1` as a standard account and is
  checked with `make acceptance-check`.
- `tools/setup/tests/test_{cli,detect,fetch}.py` (Docker SDK) runs with `make setup-check`; the installer/producer shell suites run with `make dist-check`; `tools/vscode/test/`
  runs with `make vscode-check` and includes a packaged-client smoke test.
- `site/` is checked with `make site-check`; the GitHub Pages workflow builds
  the same production output and deploys only from `main`.
- `compiler/tests/lsp_spec_test.rs`, `compiler/tests/docgen_spec_test.rs`, and
  `compiler/tests/docs_guide_spec_test.rs` cover the language server, the
  documentation generator, and the guide links.
- `tools/perf/bench.py` measures generated-C size, m68k section sizes, host time,
  and the streamed `vamos` instruction count; `make bench-test` runs its unit
  tests. Benchmark fixtures live under `benchmarks/` and are not spec goldens.
- Golden inputs live under `spec/tests/{compile-fail,run,staged,corpus}`; run the
  whole suite with `cargo test --workspace` via `make check`.
- `make asan` discovers the suites that reference `RDC_ASAN`, runs each in its
  own bounded process, and installs a temporary `cc` wrapper that appends
  `-no-pie` to ASan links and links in `detect_stack_use_after_return=1`,
  proved by a probe. The wrapper is required: the SDK image's GCC 12 ASan
  runtime is unstable for PIE executables.
- `make ubsan` discovers the suites that reference `RDC_UBSAN`, runs each in
  its own bounded process, proves the sanitizer is active with a known
  signed-overflow probe, and appends `-no-pie` to sanitizer links. The
  robustness suite also builds its own ASan/UBSan controls, so a silently
  unsanitized child build is a failure.
- Both sanitizer runners take the Amiga compilers and `vamos` off `PATH`
  (`docker/scripts/sanitizer-common.sh`), so the suites skip their m68k legs
  there; `make check` runs those. `SANITIZER_SUITE_THREADS` sets the tests that
  run at a time (default: the number of processors).
- Ad-hoc compiler and sanitizer probes run under `timeout` with
  `ulimit -f 1048576` (1 GiB per file) and write logs under `build/tmp`;
  `make asan` and `make ubsan` apply the same cap. The host `/tmp` is a small
  tmpfs with a per-user quota, so unbounded logs there fail with `EDQUOT`.
- `tools/fuzz/fuzz.py` is a SHA-256-seeded, typed template generator. The
  smoke target runs the committed seeds on host, ASan/UBSan, and m68k, a
  bounded generated range on host, and the first seed of every generator
  family on all three legs; `make fuzz` is the longer local run. Seed goldens
  catch shared host/m68k wrong values; the differential catches divergence.
- `make differential` is a convenience gate over the same host and hosted-amiga
  outputs the corpus pins; it is not an independent signal. The CI workflow is
  host-only, so m68k-only tests skip themselves without the SDK toolchain.
- `make sdk-a500-gui` runs FS-UAE on a private Xvfb display and drives the demo
  with Amiga-key shortcuts; it does not open a window on the desktop. The main
  artifact is the app's native `CSCR` capture, converted by
  `docker/scripts/cscr2png.py`. The pointer and menus are not in that bitmap,
  so the gate also compares three host-window crops: a 640x512 window with
  `--zoom=640x512` (screen pixel = 2x2 host pixels), the pointer moved by host
  mouse motion under `--initial-input-grab=1`, each crop retaken until two in
  a row match.
- Bundle 9's `sdk-a500-diskfont`, `sdk-a600-addons`, `sdk-a600-ks31-addons`,
  `sdk-a1200-ks30-addons`, and `sdk-a1200-addons` gates install the licensed
  Workbench media into clean directory HDs. The A1200/KS3.1 gate starts
  Workbench, runs the host TCP echo peer with `--network host`, and uses
  FS-UAE's `bsdsocket_library`. The optional C shim is m68k-only, so it is not
  covered by host AddressSanitizer; `make asan` does not instrument it.
- `make sdk-a600-services` and `make sdk-a1200-workbench` boot clean directory
  hard drives and start the ROM-resident Workbench with the test-only
  `docker/scripts/workbench-start.c` fixture (the private vector `C:LoadWB`
  uses). `workbench-post.c` posts the three AppMessages. No host input is
  injected. The A1200 gate compares the native Workbench capture and AppIcon
  crop; the A600 gate asserts the same report lines on the 2.0 minimum.

## Generated files and the frozen spec

- `build/` and `target/` are gitignored; the `.c` emitted by `clc` is generated,
  so do not hand-edit it.
- Demo media (`demo/*.mp4`, `demo/*.gif`, `build/demo/`) is generated by
  `make demo` and ignored; only `demo/poster.png` is committed. `tools/demo/` is
  npm-only and excluded from `make check`/`make verify`.
- `docker/.env` and `docker/compose.override.yaml` are local and gitignored.
- Scratch and probe output belongs in `build/tmp` (or `$CODEOPS_TMPDIR`), not
  `/tmp`; gate invocations point `TMPDIR` and `CODEOPS_TMPDIR` there.
- `spec/` is the immutable oracle. Do not change a golden or chapter to match the
  implementation; a specification change needs an explicit user ruling.
- Never reference `plans/`, `requirements/`, or a plan/requirement/ambiguity
  identifier in source code or doc comments; restate durable rationale in plain
  language.

## CodeOps

- Layout: **flat** — feature plans live at `plans/<feature>/99-execution-plan.md`;
  the roadmap is `plans/00-roadmap.md`. There is no nested `codeops/features/`
  tree; `codeops/` holds the specialist check state and the specialist briefs.
- Branch: `develop` is the integration branch (`origin`:
  `git@github.com:OpenLorraine/clorraine.git`); `main` carries released history.
- Release ladder: v1.5.0 shipped B1 + G0; the IR gate (#147, G1–G4) is complete
  on `develop`. The correctness batch (T-15) comes next, then B2. The scope and
  cross-version record are in `plans/v1.5.0-release/00-index.md`.
- Specialist coverage: **up to date (2026-12-03)** — 107 plan folders recorded in
  `codeops/specialist-check.json`.
- Do not run the CodeOps installer from inside this repository: it replaces the
  two customized reviewer briefs (`correctness-reviewer`, `semantics-reviewer`)
  with catalog defaults. Run installs/upgrades from outside the repo (for
  example, `cd ~`), and after any in-repo install restore those two briefs:
  `git checkout -- .opencode/agents/correctness-reviewer.md
  .opencode/agents/semantics-reviewer.md`. The catalog's other project-scope
  files stay untracked; the project agents under `.opencode/agents/` are
  committed.
- Docs follow the code. A feature or fix that changes what users see or do
  (commands, install steps, platforms, limitations, status) updates the
  affected docs in the same change: `README.md`, `docs/` (the CLI guides and
  known limitations), and `site/` (status, project brief, quick start,
  roadmap, known limitations, the home page and preview bar). A release moves
  every current-version mention on those pages to the new version.
- Keep `plans/*/99-...` and the roadmap in sync through the CodeOps skills, and
  follow the strict quality profile: independent review, stop on critical/major
  findings.
- Phase-review dispatch follows the change surface:
  - ownership, drop, or emission changes: correctness reviewer + read-only
    memory-safety auditor (host AddressSanitizer probes);
  - IR changes in `compiler/ir/src/` or `compiler/front/src/ir/`, codegen changes in
    `compiler/cbackend/src/`, or symbol-name changes: those two + read-only
    emission-integrity auditor (base/head corpus emission diff, strict C build
    hunt);
  - language-rule changes (lends, captures, evaluation order): those two +
    `semantics-reviewer`, with the `spec/17-codegen` ABI lens where signatures
    or lowering change;
  - Amiga platform changes (`std.amiga.*`, hosted-amiga shims, FS-UAE gates,
    SDK registry rows): add `amiga-platform-reviewer` to the base dispatch.
- Reviewer packets always include a blast-radius step (every call site,
  exhaustive match, and parallel path of the changed construct) and a
  test-integrity step (an assertion must fail without the fix).
<!-- CODEOPS-PROJECT:END -->

<!-- CODEOPS-SPECIALISTS:START -->
Specialist agents (routing: `codeops/codeops.json`; briefs: `codeops/specialists/`):
- `amiga-platform-reviewer` — "Reviews hosted-amiga and AGA diffs against the Kickstart 1.3-3.1 availability matrix, m68k C crossing rules, and FS-UAE gate mechanics. Read-only." (Required for: any diff that adds or changes std.amiga.*, a hosted-amiga shim, an FS-UAE gate, or an SDK registry row)
<!-- CODEOPS-SPECIALISTS:END -->
