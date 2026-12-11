# Testing Strategy: v1.5.0 Candidate close-out

> **Parent**: [Index](00-index.md)

## 🚨 Specification Test Cases

Test through `clc` and the existing SDK entry points. Treat each rejected
snippet as an independent compilation: assert exit 1, the relevant source
diagnostic and location, and no C output. Strict-build the runnable controls
using the ST-21 matrix. For the known emission limitations in ST-04 and
ST-06, check source acceptance and unchanged C without claiming a passing C
build. A control that passes on the baseline does not establish a regression.
Only run executables for programs the specification accepts.

| Case | Input | Expected result | Basis |
|---|---|---|---|
| ST-01 | `assert()`, `assert(true, "a", "b")`, `panic()`, `panic("a", "b")`, `true.assert("a", "b")`, `"a".panic("b")` | `E10308` for each invalid written count. `assert(true)` and `true.assert()` compile and complete. | R1, AR-02 |
| ST-02 | `panic(3)`, `panic(true)`, `panic(1.5)`, `assert(true, 1)`, `true.assert(1)`; repeat with a declared enum member, including imported and qualified spellings | `E10200` at the message. A non-string receiver with no panic member, such as `n.panic()` for `i32`, keeps `E10212`. | R1, AR-03 |
| ST-03 | Free and dot assertion with an untyped null message; `panic(null)`; messages typed `File?` and `String?`; `String?` with and without a guard; a non-Boolean assertion condition with a supported nullable message; bare empty `str` and `cstring`; `null.assert("m")` and `assert(null, "m")`. | Untyped message gives `E10012`; unsupported nullable type gives `E10200`; supported unnarrowed nullable type gives `E10010`. Narrowed text compiles and typed empty messages print `panic: ` plus newline. Invalid concrete conditions, including literal `null`, give `E10218`, with no ownership message error after sema fails. | R1, AR-03, AR-11; spec 02 §5, 04 §14 |
| ST-04 | Parameter `m: T` in free `panic`/`assert` and resolved dot `assert`, with text and integer instances and guarded/unguarded nullable text. Include a declared `Holder<T>.m` text field and an incompatible opaque projection. Check numeric sums, a provisional sum with an invalid operation instance, and `m + 1` in `unsafe` for free `panic` and `true.assert`, with `m: T` instantiated as a raw pointer into live NUL-terminated storage. Independently test `c.assert(1)` and `c.assert(null)` at Boolean and callable-field instances. | Text controls strict-build where the baseline does, and supported unnarrowed nullable text gives `E10010`. Unsupported messages including a numeric sum and the raw sum in `assert` each give one `E10200`; an untyped failure or missing member keeps its own report. The free raw-plus-literal `panic` strict-builds. The Boolean instance gives `E10200` for `1` and `E10012` for `null`; both deferred field instances keep `E10218`. Opaque text `panic(c.m)` retains its baseline C limitation. | R1, AR-03, AR-04, AR-11 |
| ST-05 | `check().assert(message())` and free twin; helpers print `check` and `message`, then return `true` and text. Also try `false`, callable fields with scalar arguments, and free panic with a raw pointer to a live NUL-terminated byte buffer. | Ordered `check` then `message` once each; false adds `E11213`. Callable fields keep their own signatures. The compatible raw `panic` prints the expected buffer text. | R1, AR-03; spec 04 §3, 14 §11 |
| ST-06 | Continued enum paths in local, imported, aliased and module-qualified values and in call receivers. Include `Mode.low.high.len()` with valid `low`, an earlier missing-member twin, a local enum path in a folded extent and initializer, valid constant twins, and the #259/qualified-label oracles. | `E10212` names the first bad segment (`high` after `low`, or the earlier missing member); assert the primary report and the segment or whole-path span. Local and plain imported valid reads and constant twins strict-build with their baseline values. Valid aliased and qualified reads preserve baseline acceptance and C without claiming a passing build. #259 and the qualified-label `E10224` stay fixed. | R5, AR-06 |
| ST-07 | `Box.new`, `std.mem.Box.new`, `std.mem.Box.v.len()`, including a longer call receiver; compare a visible local value named `std` with a `mem.Box` array field of length two, and ordinary `boxNew`/`Box<T>` uses. | `E10219` on the built-in type paths with one primary report; the shadowed value's `.len()` returns `2` and legal Box usage still works. | R5, AR-06 |
| ST-08 | Feed `c.v + c.w` in separate generic functions to `if`, `while`, `do`/`while`, three-clause `for`, `!`, the condition of `?:`, free `assert`, dot `assert`, and each `&&`/`||` operand; instantiate with matching `i32` and `f64` members. Include concrete twins and a typed arithmetic rejection such as operands that do not unify. | Judge the actual result or typed rejection result at the instance. Numeric conditions give `E10218` on the operand, once per site even with multiple invalid instances; retain the prior operator report for a typed rejection. | R4, AR-06; spec 04 §§6, 11 and 05 §5 |
| ST-09 | Independently exercise a `bool` field in a provisionally numeric `c.v + 1`, a missing projected member, a valid comparison, and raw arithmetic dot calls: an already resolved callable field and `(c.v + 1).assert()` when `c: T` supplies a `raw S` field with a callable member. Exercise a recorded operation under a supported `unsafe` wrapper and rerun switch controls. | Keep the operator or member error when no result exists; no dependent `E10218`. The comparison and already resolved field call stay accepted, with unchanged C. The provisional raw-field case keeps `E10218` and emits no C even though its concrete twin strict-builds; instance-only field selection remains deferred. Switch judgments stay fixed. | R4, AR-04, AR-06 |
| ST-10 | `let c: cstring = toCString("boom"); c.panic();`, a postfix receiver and free twins. Pass an empty `cstring` through a `cstring` identity function for the empty postfix twin. | Strict-build and match the free form's bytes, fault stream and ending on each executed profile. No null or lifetime report. Use the heap-free controls in ST-21 for build-only targets. | R2, AR-04 |
| ST-11 | Concrete module binding or `cstring` member through a nullable raw pointer to live storage; test narrowing and a real unnarrowed hop. Check an explicitly nullable receiver, excess written arguments to concrete `cstring.panic`, and `len` on an empty `cstring`. Rerun ordinary and deferred #269 controls. | Valid receivers match free panic; unnarrowed hops still report `E10010`. Excess arguments report `E10308`; `len` still rejects the empty pointer. Preserve the existing generic rejections and the callable-field `E10218` in ST-04. | R1, R2, AR-04, AR-11 |
| ST-12 | Read a moved owning local or an uninitialized `i32` on a raw-store RHS. Separately test an unnarrowed nullable RHS dereference in `unsafe` and a RHS dereference outside `unsafe` after a prefix-`unsafe` projected target. Compare ordinary-store twins and a narrowed, fully `unsafe` positive. | `E10020`, `E10021`, `E10010` and `E10600`, respectively, at the RHS read/use. No C on rejection. The narrowed positive strict-builds. | R3, AR-05; spec 03 §3 and 14 |
| ST-13 | Read a view on the RHS after its owner's move, including a move in a target index; compare an ordinary store twin and a live borrowed RHS. | `E10022` at the owner move, whose loan remains live through the later read. The live borrow updates the destination as in the named-store twin. | R3, AR-05; spec 03 loan rules |
| ST-14 | Assign an initialized local used only on the RHS to a stack-backed raw `i32` target, then compound-assign another initialized value. Read the result after the call. | Correct value (for example 7 after setting 3 and adding 4), no false `W10000`, and normal strict build. | R3, AR-05 |
| ST-15 | Raw self-copy and valid copying, view and owning RHS controls through stack-backed storage. Observe actual replacement bytes, even if source and destination have equal length, while the backing storage is live. | Baseline values and ownership outcomes, with no leak, duplicate release or extra read under the existing sanitizer runner. | R3, AR-05 |
| ST-16 | Give the target pointer, outer index, inner index and RHS independent effects and traces. Add a failing target index whose RHS would panic if reached. | The four effects run in that order once each in the valid case and the intended element is updated. In the failing case `E11211` wins and the RHS is not evaluated. | R3, AR-05; spec 04 §3 |
| ST-17 | A500/KS1.3 guest proves COPEN off before the wrapper test, then observes the two transitions and restores the actual starting bit, including an independently verified initially-on restoration. Use the existing protocol inventory and guest runner. | Green requires a unique success line after off → on → off, unchanged other control bits, and restored state. Red requires the specific enable-readback mismatch, successful restoration, unchanged sibling checks and the done marker. The probe returns 0/20; the runner checks the `IF FAIL` class and output, not an exact captured exit code. | R6, AR-07 |
| ST-18 | Read the `fill`/`draw` screen and window contracts in the stdlib, the frozen §9 paragraph and limitations pages side by side. | All agree that screen coordinates stay within the bitmap and that window drawing has layer clipping. No runtime test for a documentation-only correction. | R7, AR-10 |
| ST-19 | Independently test `2.04` in each TSV with the other left valid, and test the renderer's `Min OS` column on baseline-valid rows. Check all ten named V37 rows, V36/V39 and mixed-bundle controls and the public Bundle 8 table and profile text. | Both TSVs accept the value; the renderer includes the exact minima. Bundle 8 shows 2.04 and 5/5, Bundle 9 1.3, the utility/pool row 3.0. Generated coverage, public totals and API floors agree; tested-ROM evidence and the build-profile floor stay unchanged. | R7, AR-01 |

## Implementation and integration controls

| Case | Evidence | Basis |
|---|---|---|
| ST-20 | The private layout snapshot differs only for `CustomRegs`. The MMIO corpus input, stdout and host-import rejection stay unchanged; `vamos` completes the corpus. Strict cross-build the corrected positive snippets, including the register-base declaration and the actual `setDma` import/call. Keep the deliberate negative examples. | R6, AR-07 |
| ST-21 | Compare base/head acceptance and emitted C in the existing corpus and affected accepted controls; use the matrix below. Prove the DMA access shape as well as ST-17's guest state. Record profile, case count, tree IDs and each difference. | R8, AR-04–AR-08 |
| ST-22 | Phase and whole-plan `make gate BASE=…` selections, result, baseline and candidate snapshots. Where `verify` is selected, compare against the original goldens and reject unintended changes to the candidate source or oracle. | R8, AR-08 |

## Verification commands

| Slice | Red/green test entry point | Phase / release gate |
|---|---|---|
| Compiler diagnostics, ST-01–ST-09 | `make -C docker exec CMD="cargo test --test candidate_diagnostics_spec_test -- --test-threads=1"` | `make gate BASE=<phase baseline>`; rerun the previous B1/G0 and null/one-arg oracles in `check` |
| Ownership reads, ST-10–ST-16 | `make -C docker exec CMD="cargo test --test candidate_read_checks_spec_test -- --test-threads=1"` | `make gate BASE=<phase baseline>`; sanitizer-enabled valid controls via the existing `RDC_ASAN`/`RDC_UBSAN` runner convention |
| Platform and metadata, ST-17–ST-20 | `make sdk-a500-fault-cleanup`, `make -C docker exec CMD="cargo test --test amiga_protocol_spec_test -- --test-threads=1"`, `tools/amiga-sdk/registry_test.sh`, `make corpus-amiga`, and the positive snippet builds | `make gate BASE=<phase baseline>` (selector chooses `verify` for Amiga-platform paths) |
| Cross-cutting, ST-21–ST-22 | Strict C and base/head reviews against the same emitted corpus and controls | `make gate BASE=<plan baseline>`; use `make site-check` to build changed public Markdown pages if the selector omits it |

The two new Rust files and the existing Amiga protocol inventory are the
declared Rust spec suites. For Rust spec-author tasks, build the selected
suite in scratch with the same `cargo test --test <suite>` command plus
`--no-run`; run the suite serially in the distinct red task. A red task
verifies only if the intended assertion fails and positive controls behave
as recorded. A compile/build error, a skipped case or an unrelated guest
failure cannot count as red. Run all relevant tests green before copying
their exact red-tested assets and the fix into the candidate. Keep the
phase and whole-plan gates from AR-08.

### ST-21 strict C and emission matrix

Use the SDK image for all builds. Build `clc` in each snapshot with
`make -C docker exec CMD="cargo build --bin clc"`, then emit each row's
fixtures with that snapshot's `./target/debug/clc --profile PROFILE -o case.c case.clo`.
Pass relative source paths and keep names and line layout stable across
compilers and call twins. Build with the row's command. Compare
base/head C for the corpus and accepted controls, including the ST-14
warning-only change and the baseline limitations of ST-04/ST-06. For
equivalently laid out `cstring` twins use baseline free, candidate free
and candidate dot as an additional whole-unit check of the existing
lowering. Exclude intended new rejections from C comparisons. Stop on any
unexpected difference pending a ruling.

| Profile | Required cases | Strict build and runtime evidence |
|---|---|---|
| `host` | Accepted ST-01–ST-11; valid ST-12–ST-16, including guard fault | `cc -std=c99 -O0 -g -Wall -Wextra -Werror -fwrapv case.c -o case`; execute with the Rust suites, and use the existing ASan/UBSan runners for valid ownership controls. |
| `hosted-amiga` | ST-01 one-argument assertions, ST-04 generic text and raw pointer, ST-05 field and order controls, ST-06 buildable enum and constant twins, ST-07 shadow and legal Box uses, ST-10–ST-11 accepted `cstring` twins, ST-12 narrowed RHS, ST-14–ST-16 raw-store controls, and ST-20 MMIO snippets | `m68k-amigaos-gcc -std=c99 -mcrt=nix20 -m68000 -fwrapv -O0 -g -Wall -Wextra -Werror -o case case.c -lamiga -lm`; build-only for targeted controls. `make corpus-amiga` runs the existing portable corpus. |
| `hosted-amiga-13` | Same portable controls and MMIO snippets as `hosted-amiga`, plus `dma-control.clo` | Same GCC command with `-mcrt=nix13`; compiler controls are build-only. Run the protocol suite and the A500 gate for DMA behavior. |
| `freestanding` | ST-01 heap-free Boolean/arity controls, ST-10 empty named/postfix `cstring` free/dot twins without `std.text`, ST-12 narrowed integer RHS, ST-14 integer copy and compound, ST-16 heap-free ordered store | `m68k-amigaos-gcc -std=c99 -ffreestanding -fno-builtin -nostdlib -m68000 -fwrapv -O2 -Wall -Wextra -Werror -c case.c -o case.o`; build-only. Heap `String`, `Box`, and Amiga MMIO are outside this profile. |

Use [the existing compile matrix](../../spec/17-codegen.md#13-compile-matrix---p14-p15)
for the regular vbcc build leg. Where a gate already exercises the exact
case, profile and flags, cite its output instead of compiling twice. For
DMA inspect the emitted wrapper for one `volatile u16` write to `$DFF096`
in each branch, `$8080` or `$0080`, and no read from that address. This
access check complements the A500 readback.

## Shared-host and oracle controls

- Record full non-ignored Git tree IDs for the plan and phase baselines,
  including unrelated pre-existing content so the selector does not charge
  it to this plan. Materialize the phase baseline in a new disposable
  detached Git worktree (so it shares the Git objects); use `git read-tree
  --reset -u <tree>` **only in that new worktree** to load the exact tree.
  Add only the regression assets for red. Record the baseline and red-overlay
  tree IDs and the exact tested bytes. Keep the scratch checkpoint for
  implementation; its build outputs are separate from the candidate's.
- Preview the candidate gate with `DRY=1`. For any selection containing
  `verify`, materialize the full non-ignored candidate tree in a separate
  disposable Git worktree in the same way, with the recorded `BASE` object
  available. Verify its tree ID and match the dry-run selection before
  running `make gate BASE=…`. Use separate build outputs. After the run
  snapshot it again and compare to its pre-run tree. Only
  `docs/amiga-sdk/a1200-rtg.png` and `docs/amiga-sdk/a4000-rtg-piv.png` may
  differ. Retain their capture evidence or checksums outside the candidate.
- Copy only the needed local SDK settings and use the usual read-only media
  mounts. Disable `CAPTURE_GOLDEN` in both the invoking environment and the
  disposable SDK settings. Keep source and oracles fixed during the run.
- Reserve the SDK host's emulator lane from startup through cleanup for
  focused A500 red/green and both `verify` runs. Supply a private `DISPLAY`
  and `XAUTHORITY` for capture legs that otherwise use the desktop. Keep
  other emulator gates off the shared host X sockets and TCP port 12345
  during the run. Require the candidate A1200 add-ons peer's fresh
  `echo.log` to show the five-byte exchange.
- Limit ad-hoc probes with `timeout` and `nice`, use a virtual-memory cap
  for ordinary probes, and cap files at 1 GiB. For direct ASan probes use
  the SDK's non-PIE link, leak detection, and an ASan RSS cap instead of a
  low virtual-memory limit that blocks shadow memory. Use the existing
  sanitizer runners for gate legs. Put scratch files under `$CODEOPS_TMPDIR`
  or `build/tmp`; remove only this task's scratch after recording evidence.
- Run no more than two reviewers concurrently. Send every reviewer the
  affected callers, sibling paths, changes outside the approved scope to
  look for, and red evidence showing the oracle can fail. The compiler
  trust boundary is validated source and valid generated C; no service,
  authentication, or data-storage infrastructure is involved.
