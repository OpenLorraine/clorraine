# Review findings: v1.5.0 Candidate close-out

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001, SR-001 | 1 | MAJOR | literal-left-shift | accepted |
| RV-002, SR-002 | 1 | MAJOR | conditional-message | accepted |
| RV-003, SR-003 | 1 | MAJOR | wrapped-arithmetic | accepted |
| RV-004 | 1 | MAJOR | folded-enum-path | accepted |
| RV-005 | 1 | MAJOR | postfix-enum-path | accepted |
| RV-006, SR-004 | 1 | MAJOR | indexed-message | accepted |
| SR-005 | 1 | MINOR | typed-operator-result | accepted |
| SR-006 | 1 | MINOR | qualified-message | accepted |
| RV-007 | 1 | MAJOR | enum-module-precedence | accepted |
| RV-008 | 1 | MAJOR | nullable-literal-arm | accepted |
| RV-009 | 1 | MAJOR | nested-typed-rejection | accepted |
| RV-010 | 1 | MAJOR | fold-only-expression-path | accepted |
| RV-011 | 1 | MAJOR | nested-null-message | accepted |
| RV-012 | 1 | MAJOR | nested-switch-recovery | accepted |
| RV-013 | 1 | MAJOR | compound-operand-diagnostic | accepted |
| RV-014 | 1 | MAJOR | folded-path-visibility | accepted |
| RV-015 | 1 | MAJOR | folded-qualified-functions | accepted |
| RV-016 | 1 | MAJOR | folded-call-only-declarations | accepted |
| RV-017 | 2 | MINOR | doc-comment-placement | accepted |
| MS-001 | 2 | MAJOR (pre-existing) | raw-store-temporary-view | documented, #283 |
| SR2-001 | 2 | MINOR | changelog-rejection-reason | accepted |
| SR2-002 | 2 | MINOR (pre-existing) | implied-raw-parameter-store | documented, #284 |
| SR2-003 | 2 | MINOR (pre-existing) | null-dot-panic-code | documented, #269 comment |
| RV3-001 | 3 | MAJOR | appendix-setdma-import | accepted |
| RV3-002, AP-001 | 3 | MAJOR | dma-probe-copen-only | accepted |
| RV3-003 | 3 | MINOR | home-page-sdk-count | accepted |
| RV3-004, AP-002 | 3 | MINOR | ergonomics-dmacon-sketch | accepted |
| RV3-005 | 3 | MINOR | emulated-readback-wording | accepted |
| CR4-001, SE4-001 | 4 | MAJOR | changelog-breaking-notes | accepted |
| SE4-002, SE4-003 | 4 | MINOR | changelog-breaking-notes | accepted |
| SE4-004 | 4 | MINOR (already rejected) | generic-raw-sum-condition | documented, #286 |
| CR4-002 | 4 | MINOR | sema-field-docs | accepted |
| CR4-003 | 4 | MINOR | e10200-registry-template | accepted |
| CR4-004 | 4 | MINOR | ledger-accuracy | accepted |
| PE4-001 | 4 | pre-existing | opaque-member-dot-panic | documented, #269 comment |
| PE4-002 | 4 | pre-existing | bare-deref-unsafe-prefix | documented, #288 |
| PE4-003 | 4 | pre-existing | host-stdout-before-panic | documented, #287 |
| AP4-001 | 4 | MINOR | corpus-readme-emulated | accepted |
| AP4-002 | 4 | MINOR (pre-existing) | site-kickstart13-media | accepted |

## Phase 1 review ruling

**Authority:** AI — delegated by `--auto-design`, policy v1, invocation
`candidate-exec-2026-12-11-2b12430c`. Accepted for repair; verification and
re-review remain required.

**Eligibility and objective:** These are diagnostic corrections under
R1/R4/R5 and the existing owner rulings. Preserve source acceptance and C for
valid programs, including ordinary calls, and keep the generic callee and
lowering boundary.

**Decision and evidence:** Use the existing ownership flow with a message
result mode, checking each arm before its guard is restored. Preserve
intermediate raw and nullable checks. Resolve arithmetic by the value's
underlying operation and the concrete result, keeping the written report
span. Reuse the exact indexed projection. Extend the existing fold-only
walk and apply the existing enum judgment to a written postfix receiver.
The red overlay `b902d7d3520be12fe2b95be9f8aeaa392304b723` adds only test
blob `dae9436904bf7915b487a90c4a175d360a01041d` to the first green tree.
All ten new groups failed as expected while the original fifty passed.

**Rejected alternatives:** Replaying guards after the read can restore
facts invalidated by an arm. Re-running the expression walk can change
read or move accounting. Recomputing a rejected type from declaration
fallbacks loses the resolved left operand. A full constant-expression
typing pass could change existing fold and qualified-label judgments.
None is needed to preserve the approved behavior.

**Confidence and hardening:** High, subject to the focused green suite and
re-review. The blind challenger confirmed the same bounded remedies and
identified the key isolation check: message mode applies only to the
result and its arms, never a condition or intermediate read. Reopen if an
accepted control changes C, a failed operation gains a dependent report,
an ordinary callee is displaced, or a repair needs new lowering.

The emission audit independently confirmed the shift defect generated C
that failed strict builds on host, nix20 and freestanding. It found no
other candidate-only strict C failure. Opaque raw sums and opaque messages
read through an inferred local or conditional can already produce
ill-typed C on both compilers. They follow the documented projection and
lowering limits.

The postfix repair's first version incorrectly treated a resolved binding in
`Probe.Library.Choice` as an enum member because `Probe.Library` also
declared an enum named `Choice`. The base strict-built the control. Red
tree `b215eb963c53e6adac15664daa081cef0ab0da6b` reports `E10212` on its valid
field. Keep the resolved type before applying the existing diagnostic-only
enum judgment. This is the same lookup-priority ruling and needs no new
resolution path.

The bounded re-review confirmed the earlier fixes and identified three
remaining cases. These use the same delegated authority: judge a literal
null arm by its conditional's already-settled nullability, preserve the
arithmetic audit's typed recovery in enclosing operations, and extend the
scoped enum walk to the remaining ordinary expression children of a
folded array. This keeps both the existing conditional settlement and
the qualified-case-label policy. Replaying flow or retyping fold-only
expressions would introduce unrelated rules. Red tree
`a0db45cc2b9ea06dea8c7171bd18963f78e30a99` adds only the three test groups
to `2b6d0fe3`; those three failed and the existing 61 passed.

The independent memory check built four valid host controls with non-PIE
ASan and leak detection. Each exited 0 with the expected output and
byte-identical baseline C.

Repair tree `205d0c0717c1dc1d29bade94ffe466c7d5ce7b22` passed
64/64 diagnostic tests, 26/26 B1/G0 tests, 71/71 per-instance tests, and the
frozen-spec check. Test blob `50cc8fee992932ef496f6c47c880c572725f5f11`
matches the late red overlay. All 64 earlier C comparisons remained
byte-identical. An additional host bare-empty `str`/`cstring` conditional
matched the baseline C, strict-built, and exited 0.

The covering gate then found two extra dependent reports in the existing
`a_compound_store_beside_a_rejected_operand_adds_no_report` and
`a_float_member_beside_an_integer_literal_reports_the_pair` unit tests.
Keep the recovered type for enclosing value and operand-family judgments.
Leave compound stores and ordering-pair conversions on their established
error path when the operand already has a rejection. The narrowed repair
`d5a512cf0920574f414eb09514ace4da9c01e6ec` passed all 632 library tests,
64 diagnostic tests, 26 B1/G0 tests, 71 per-instance tests and the spec
check without changing any test. On that exact compiler all 65 C units
matched the baseline, 56 strict-built again, and the shift reported
`E10218` before emission on each profile. The remaining nine pairs
compare emission only. All three host corpus outputs matched their
goldens, and six valid host controls ran with combined ASan, UBSan and
leak checking, with the expected output and no sanitizer reports.
Both limitations pages were rechecked: the
existing parenthesized and conditional imported-enum dot cases remain
accepted in both compilers.

The scoped re-review of `d5a512cf` found four boundary cases. That tree's
gate was stopped. Test-only overlay
`2df445fb65a9ae1d8a22d978735ea6efc5709156` reproduced all four while the
original 64 passed. The same delegated rulings apply: judge a null-only
arm once while still walking its effects; use recorded arithmetic
recovery before the nested switch fallback; keep independent operator
family errors before suppressing compound pair/store errors; and respect
ordinary declaration visibility in a folded path.

Tree `0edd5cb3e294ec9eec484073f2878c60c158f25b` uses the exact red-tested
blob `60e5c5470f806a67ec1ccbfb95f1f27d05db6df6`. It passed 632 library
tests, 68 candidate diagnostics, 26 B1/G0 tests, 71 per-instance tests,
and the frozen-spec check. All 65 previous C pairs remained byte-identical.
Six new nested bare `str`/`cstring` pairs across host and both hosted
profiles also matched and strict-built; both host controls ran clean
with ASan, UBSan and leak checking. The shift still rejected before C on
all four profiles. Known limitations: unchanged by this follow-up.

The follow-up review confirmed RV-011 through RV-014 and found one
remaining regression: the binding visibility check also hid qualified
functions from the folder's enum-path validation. Ordinary reads and
calls reach those signatures directly. The first fixture used a runtime
qualified function value and exposed a separate baseline C emission
limit. The fold-only fixture in red overlay
`0fed1b7546c3b0f3258f1e7d65a5ff0e9c11d216` still reported `E10212`
on both extents; all existing 68 tests passed. It keeps both folded
controls and uses a qualified direct call for the runtime check.

The signature correction in `f4574ef0` leaves global and constant
bindings behind their existing visibility check. That review found
that a qualified FFI block name and an unrecognized intrinsic could
still hide a continued enum receiver. Test-only overlay
`be58310ff13b4c5f4c663b116e6247b0f77f1c3a` proved both wrongful emissions;
the real FFI signature control and the other 68 tests passed. The
correction consults the actual signature or recognized intrinsic
before skipping the receiver's enum judgment. The gate on `0edd5cb3`
was stopped. Independent re-review passed both lookup corrections on
`2b127e3dafb4f34e09cc9aa66982eaf269728ec9`.

The compiler passed all 70 diagnostic cases with exact red-tested blob
`08d19a312875078d6cb2c8df6b42f2feae2d9cd8`, plus 632 library tests, 26
B1/G0 tests, 71 per-instance tests and the spec check. All 77 C comparisons
were byte-identical: 66 strict-buildable pairs and 11 emission-only pairs.
Folded function and FFI lookup controls strict-built on all four profiles;
the host control ran successfully. The shift reports `E10218` before
emission on all four profiles. The selected covering gate passed on
`efda4abd930d096e3687a5020dd79fce607e5ca6`, which adds only the two
known-limitations edits to the reviewed compiler tree: `check` (5,523
Rust test passes), 20 UBSan suites and 48 ASan suites. The snapshot
matched before and after the gate.

The two new emission-only controls preserve a baseline limitation:
with `enum Mode: u8 { low = 2, high = 5 }` in the caller and `func high()`
in module `Mode.low`, `let callback = Mode.low.high;` emits
`__cl_undeclared_Mode_low` for private and exported declarations. The
same direct qualified call builds and runs on host. Both limitations
pages now record the overlap and the direct-call workaround. Check for
an existing tracker during issue close-out.

## Phase 2 reviews

The first wave reviewed `7093fbbf`, the landed form of candidate tree
`00a0877e…`. The correctness review and memory-safety audit found no
critical or major finding in the diff.

The correctness review compiled about 80 base/head probes. Raw-store
values had no false positives and no duplicate reports. Covered values
include conditional owners, borrowed-parameter arms, generic instances,
updates, lambdas and prefixed `unsafe` targets. New rejections
included two real base double moves: `*p = s; *p = s;` and the same
store in a loop. Twenty free/dot `cstring` panic pairs reported
identical diagnostics. RV-017 is MINOR: the new function separated
`eval_intrinsic_message` from its doc comment. The repair moves the
comment only.

The memory audit ran about 30 accepted probes under ASan/UBSan. They
covered owning replacement, self-copy arms, `take` inside values,
loops with `break`/`continue`/`return`, generic instances and dot
`cstring` panic from heap, global and conditional receivers. Each was
clean and byte-identical between base and head. A dot receiver that is
a heap temporary keeps that temporary until function exit, while the
free form releases it at the statement end. That code follows
`cl_panic`, which never returns, so it neither leaks nor frees twice.
The equal-C claim holds for the named, call, module, narrowed-raw and
conditional receivers in the matrix, not for heap-temporary receivers.

MS-001 is pre-existing and outside the diff. Storing a view of a
compiler-generated temporary through a raw dereference
(`unsafe { *pv = stringOf("temp"); }`) is accepted by base and head
with byte-identical C. The temporary is released when the statement
ends, so the view dangles. Fixing it changes temporary-release
lowering, which is outside the pre-IR scope. Filed as #283 (project
Inbox; proposed Later/G2) and documented on both limitations pages as an
exception to the temporary-lifetime row. Storing a view through a raw
pointer and then moving its owner is the existing `unsafe` aliasing
contract, so it was not filed.

The semantics review of `575d0e11` passed with no critical or major
finding. Base and head gave identical exit codes, diagnostics and C for
all 235 `.clo` files under `spec/tests`, `examples`, `benchmarks` and
`tools/fuzz`. The trace table confirmed dot `cstring` panic parity and
the target-before-value read order. It also confirmed the
prefix-only `unsafe` rule from spec 04 §7 and that the self-copy branch is
unchanged. SR2-001 corrects the changelog: an `E10021` value is
uninitialized rather than freed, and the `E10600` case after an
`unsafe`-prefixed target built correct C before, so it is now marked
**Breaking** with the `unsafe *q` and block workarounds.

Two pre-existing gaps reproduce identically on base and head. A store
through the implied dereference of a `raw` parameter (`p.f = 4` in
`unsafe`) reports `E10024`, while `(*p).f = 4` is accepted; filed as #284
(project Inbox; proposed Candidate/G0, a false rejection). `null.panic()`
reports `E10010` where `panic(null)` reports `E10012`; recorded on #269.
Both limitations pages list #283 and #284; `null.panic()`'s code difference is on the authoritative page only.

## Phase 3 reviews

The Amiga-platform review of `6aa3c7bb..8e1a8897` passed with two minor
findings. It confirmed the DMACON/DMACONR semantics: one 16-bit store per
branch to `$DFF096`, no read, and DMACONR masked to bits 0–10. It also
confirmed the gate mechanics (case order, `IF FAIL` class, `chip-io` last),
the `CustomRegs` pin, and every V37 minimum, checked against the shims'
library opens. The correctness review reproduced the 17-problem registry
red against the baseline assets and the registry green. Its two major
findings blocked the phase.

- RV3-001: the appendix-amiga application snippet still imported the
  nonexistent `enableCopper`, which AR-07 named. It now imports and calls
  `setDma`; the same import and call strict-built on nix20 and nix13 in
  ST-20. The 3.2.1 record overstated that snippet as corrected.
- RV3-002 / AP-001: the committed probe restored all eleven control bits
  from its snapshot. A DMA bit another task changed meanwhile could
  therefore be written back, which is contrary to AR-07's COPEN-only
  restore. Every probe write now names only COPEN (`$8080`/`$0080`), and
  the full eleven-bit comparison around the `setDma` calls stays. The new
  probe blob `a5028f41…` strict-builds (protocol suite 2/2). A500/KS1.3
  red on the old wrapper, tree `eb78f68d…`, printed `dmacontrol: err seed
  true true on false off true restored true` with the 20 other cases ok
  and the text-clip copies matching. The green comes from the phase gate.
- RV3-003: the home page's stat card still said 81 SDK capabilities; it
  now says 82.
- RV3-004 / AP-002: the `docs/ergonomics-corpus.md` E1 sketch keeps the
  study as written but is marked as not matching the hardware. It points
  to `setDma`/`setColor`.
- RV3-005: the limitations note and the changelog now say the readback
  is from an emulated A500 (FS-UAE), not physical hardware.

## Close-out reviews

Wave 1 reviewed the whole plan diff `2b12430c..7e8a4733`. The
correctness review confirmed that every landed test blob was red on the
plan baseline. `candidate_diagnostics` (`08d19a31`) had 31 failing fixes
and 39 passing controls, `candidate_read_checks` (`c94fa152`) 14/8, and
`registry_test.sh` (`e64b8089`) 17 problems. The landed probe and inventory
blobs match their red-tested versions. Neither review found a
cross-phase interaction. The dot `cstring` receiver never registers a
deferred message, and the raw-store right-hand side through the plain read
gave base-identical audits and C. The semantics review traced every
`spec/` edit to AR-02, AR-07 or AR-10. It compared 236 programs: 231 had
identical C, four differed only in `#line` numbers, and `volatile-mmio`
changed as intended. Neither review found a critical finding.

- CR4-001 / SE4-001–003: the changelog now gives **Breaking** notes for
  the message rejections (non-text, extra argument, `null`, unnarrowed
  nullable), the #280 generic sum condition, and every unsafe operation
  (`E10600`–`E10604`) to the right of an `unsafe`-prefixed raw target. The
  section intro now covers language-rule rejections of programs whose C
  built.
- SE4-004: a generic raw-pointer sum used as a condition reports `E10602`
  before `E10218` at the instance, while the concrete twin reports only
  `E10218`. Both programs are rejected. Filed as #286 (Inbox, proposed
  Later/G0) and documented.
- CR4-002: the `opaque_intrinsic_messages` and `opaque_operation_wrappers`
  checker fields are documented.
- CR4-003: the message-type `E10200` now uses the registry template
  (`cannot convert 'i32' to 'str' implicitly`), as spec 14 §1 requires; the
  help line keeps the accepted text types. The spec check, 632 library
  tests and the candidate, B1/G0, per-instance, compile-fail, stage,
  checker-conformance and LSP suites passed.
- CR4-004: the phase 2 ledger sentence about the limitations pages is
  corrected.
- Pre-existing, base and head identical: `c.m.panic()` on an opaque text
  member is rejected at the instance (recorded on #269 and added to its
  limitations row). `unsafe *p = v` reports `E10600` because the prefix
  does not cover a bare dereference target (#288, Inbox, proposed
  Candidate/G0). On `host`, output printed before a panic or fault is lost
  when stdout is piped (#287, Inbox, proposed Candidate/B1). All three are
  documented.

Wave 2 reviewed the whole diff through `11f060fc`. The memory audit
ran 27 cross-phase probes under ASan/UBSan with leak detection. They
covered dot `cstring` panic from heap temporaries and narrowed globals,
generic message arms, raw stores with owning, view and conditional values
at generic instances, and loops with `break`/`continue`/`return`. All were
clean, and every program both compilers accept emitted identical C. The
suite passed 22/22 under ASan. The emission audit compared 236 committed
programs, 256 generated fuzzer programs, 4,762 inline test programs and 279
captured candidate programs on four profiles. Programs accepted by both
compilers had identical C, except the intended `setDma` change (3 units
per Amiga profile) and `#line` renumbering (units using
`std.amiga.graphics`). Three programs lost a false `W10000`. No newly
rejected program wrote C. All seven newly accepted forms, dot `cstring`
panics, strict-built on host, nix20 and nix13 (and freestanding without
std); a further 27 dot variants each matched their free twin's
function body. Strict-build failures in accepted programs are identical
in the base and already documented. Neither audit had a finding.

Wave 3, the whole-change Amiga-platform review, found no critical or major
issue. The dot `cstring` panic emits the free form's C on all Amiga
profiles through `cl_panic`/`cl_cstring_len`. It builds with m68k GCC on
nix20/nix13, with vbcc on both Amiga profiles, and for freestanding, and
it runs under `vamos` (`panic: live`, exit 20; the empty message on
nix13). It confirmed that #285 is host infrastructure; its display
analysis is now on the issue. AP4-001: the volatile-mmio corpus README
said a FS-UAE leg drove real hardware. It now says the program runs only
under `vamos`, and that the `setDma` readback comes from the emulated
A500/KS1.3 `dma-control` case. AP4-002: `site/amiga/index.md` now names the
Kickstart 1.3 ROM that `hosted-amiga-13` runs need, alongside the A1200
3.1 ROM. #285 stays off the limitations pages because it changes no
proven behavior.
