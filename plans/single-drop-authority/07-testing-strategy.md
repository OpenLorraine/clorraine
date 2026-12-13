# Testing strategy: single drop authority

> **Parent**: [Index](00-index.md)

## 🚨 Specification Test Cases

Expectations come from [RD-02](../../requirements/RD-02-single-drop-authority.md#acceptance-criteria)
and [spec 17](../../spec/17-codegen.md). AC numbers refer to the former.
Each negative control changes one fact while retaining the other obligations.

| ID | Input → expected result | Basis |
|---|---|---|
| ST-01 | Matched documents, only linked vbcc text changes: 10,000 → 10,100 passes; 10,101 fails naming the fixture and both sizes. Absent on either or both sides, zero, negative, Boolean, fractional or string → fail. Changing vbcc identity or flags → refuse comparison. Distinct fake GCC and vbcc outputs → count only linked vbcc text for its column; assert path and flags. | AC7, AR-07 |
| ST-02 | Lower one generic taking `T` with assignment, guarded projection, a separately owned `String` return source and a lambda depending on `T`. Instantiate at `String`, `i32`, `str`, then repeat `String` → three identities in discovery order, three dependent lambda bodies and one emission for a separate independent lambda. Inspect before emission. After action planning only owners clear transferred sources and release each remaining live value once. | AC11, AR-03/04 |
| ST-03 | Unused generic → no body. Repeated nested call → one body per recorded key. Depth and node failures → same `E10305` site. Mixed function/struct instances at 4,096 → accepted; first excess → same diagnostic span and zero preparation entries. Contextual null and unrelated opaque expression → compile normally. | AC4/11, AR-03 |
| ST-04 | Stable replacement → release first. Indirect dependency → stage RHS; direct read → preserve old target through store, then release the save. Same-address transfer → preserve owner and empty duplicate save. Nested overlapping takes → clear consumed range in every affected save. Guarded discard → release chosen arm only. Refill → one release per live occupant. Cover pointer, array, parameter, hook, FFI, closure and field paths with copy controls. | AC1/3/11, §§2,5 |
| ST-05 | Mixed module initializer with retained view, temporary, transferred pin and remaining fields → temporary released at its boundary, no release of adopted storage, residuals released once in reverse order. Native and FFI deleters with similar spellings → correct distinct targets. Forced and ordinary nested array, box and growable container drops → identical runtime order and counts. | AC1/3, §6, AR-04 |
| ST-06 | Swap actions between concrete instances with equal total counts, swap order within one exit, move one event to another guard, duplicate one release, omit an empty lambda, redirect a print-only defer or add a body → identify every offending key. Suppressed discovery and unused expression probes → no events. | AC2, AR-05 |
| ST-07 | Compile the registered and generated matrix in [03-03](03-03-proof.md) including every AR-02 probe → before correction demonstrate the specific mismatches; afterwards every successful job compares both manifests and actions with zero differences. A deliberately omitted event in a real debug compilation must fail, even with no C difference. | AC2/4, AR-02/05 |
| ST-08 | Remove the only break-edge release → `missing drop`. Read a transferred field before refill → `read after move`. Release a second alias of the same live value → `double release`. Leave one owning specialization's transfer and drop but remove its required clear → `missing source emptying` for that specialization alone. | AC5/6, §§4–6 |
| ST-09 | Conditional move then scope drop, early exit over zero storage, repeated empty drop, unrelated field read after a partial move, refill then read, adopted temp, borrowed and deleter parameters → pass. Test fallthrough, break, continue, nested loops, pending return overridden by defer and statement temps. Remove an obligation on an abort-only edge → pass; remove it on the surviving side → fail. | AC5/6, AR-06 |
| ST-10 | Force the debug driver verifier twice → same invariant, function and position in the required panic, 101, no new output or change to a sentinel. Release driver ignores that switch. Independently construct a missing or unresolved required decision and run preparation in debug and release → internal failure before rendering, never silently a copy. | AC5/11, AR-06 |
| ST-11 | Real backend and exact facade inventory → zero drop entries, no replacement predicates or new non-IR names. Inject a renamed forwarder to an ownership predicate through a view or raw member, updating `ir` records and counts → structural inventory passes but authority check rejects. Compare every inventory row with its consumer. | AC1/3, AR-04 |
| ST-12 | Run both #303 examples → `early, late, registered` and `first, second`; reached outer cleanup runs once after inner cleanup. #183 replacement → `end`, no leak, old element released before replacement. Include nested aggregate, no-owner and RHS-dependency controls. Strict host C99, ASan and forced helpers. Compare all four profiles and modes with the baseline → only reviewed AR-02 deltas. | AC2/4/6, §§4–6 |
| ST-13 | Paired target measurements → all guards pass. Paired compiler runs → complete outcomes, time and memory recorded. Unchanged dependencies, Windows build, package layout, workspace, sanitizers, forced helpers, smoke and full acceptance → pass. Reconcile all 28 cards plus #303, #304, #305 and #306 and link the move remainder from #46. | AC7–10, AR-01/07/08 |

### Additional controls

- ST-01: missing, blank or `unknown` `toolchain.vbcc` or `flags.vbcc_release`
  on one or both sides → fail with a regeneration instruction even if the
  two documents otherwise match. Retain the GCC `--require ...:text` gate.
- ST-03: assert multiple instance IDs reference one original graph and share
  unchanged operands. Discard a loop pass and a defer replay, reuse local IDs
  and check only the real registrations in the parent and lifted graphs.
  Pin `W10004` across a frame threshold with an opaque recorded slot that
  becomes concrete only after producer resolution.
- ST-04: pin dependent pointer stores to save-old even on indirect reads,
  fresh call slots to direct stores and array returns to hidden destinations.
  Check guard counts and save restoration for exact and address-normalized
  projected array arms versus dynamic aliases. Keep `i32[4]` call scratch
  zeroing in both ordinary and closure paths without moving a copy source.
  Check statement range recording versus immediate expression intersection
  clears with nested takes (`def_zero_critical_spec_test.rs:105–145`).
- ST-05: named, indirect and closure initializer calls with taken and lent
  operands, including a nested consumed subtree and a lent sibling. Require
  an explicit release for the lent pin and adoption for the taken one. Check
  template source vs retained copy and compare #110 with the baseline.
- ST-05/06: check growable count resets separately for inline statement,
  expression and helper paths. Check owning elements have no expression
  form. Compare pending-result stores before and after a deferred store,
  with and without a defer out-edge, in both printer walks.
  Ordinary guards precede the release; fixed-array, literal and conditional
  fills follow it. Move the release across the guard or fill → mismatch.
- ST-08: remove the initializer's lent pin release → `missing drop` at its
  original boundary. Retain the independent origin; genuine adoption passes.
- ST-08: derive a `String` → `take str` loan from the formal and actual
  types, not from the lowered mode. Inject a clear of the widened owner
  after the call, directly and at a generic `T = str` instance →
  `missing drop`; the same clear at `T = String` passes as a transfer.
- ST-08: remove the old-value release from two consecutive owner fills,
  retaining the final drop → `live overwrite` on the second store.
  Delete just one owned sibling from a two-field recipe, keeping the root
  drop and helper call → `missing drop`. Remove a guarded take's entire
  move-out while retaining its argument → `missing source emptying`.
  For `Node { kids: Array<Node>; t: String; }` require termination; remove
  the recursive element-helper edge or `t` separately → `missing drop`.
- ST-09: swap or remove one of two reached, ownership-neutral defers,
  or misroute its normal tail → `invalid cleanup continuation`. The
  unchanged graph resumes older work, with effects in reverse order.
- ST-09: delete a superseded-result release → `live overwrite` at the
  replacing store. Independently delete a live `ReleaseTemp` or a
  return-carried release → `missing drop` at the corresponding boundary.
  Remove one retroactively prepended `do ... while` condition release
  on a later iteration, for direct and deferred returns separately.
  Include parameter fallthrough and C-style loop exit without
  explicit end markers. Removing their final release must also fail.
  Delaying a drain past the next statement must fail at the original boundary.
- ST-12: keep the two #291 cases in `callable_release_integrity_spec_test.rs`
  green: direct, dot, indirect, guarded, initializer and both generic
  instances, plus the owning-transfer controls.
- ST-12: keep the #306 case in `callable_release_integrity_spec_test.rs`
  green: a lent `T` before an update or a fresh owned argument, inferred,
  nested, dot, member, repeated, loop body, loop condition and guarded
  forms at `T = String`, with `i32`, `str` and fixed-array controls.
- ST-12 (#306, task 4.2.9): `pair<T>(run ? a : b, k++)` eagerly, in a loop
  condition and under `&&`, with a fresh-call arm, at `String`, `String[2]`
  and `i32` → no double free and the conditional read before the update;
  `Pair<T> { v: run ? a : b, n: k++ }` still moves the chosen arm once.
- ST-09: a lent snapshot temporary of a `T` read is not an owner; a
  verifier that requires its release must not report `missing drop`, and
  an injected release of it must fail as `double release`.
- ST-12: the #304 program must exit 7. Test a
  reached print-only registration in the last case and default, fallthrough
  to another label, and controls for explicit braces, break and no match.
  Preserve `W10002`. For #305 run zero iterations and a later false test
  with a possible break and a following branch. Include taken break,
  continue, no break and no following branch controls. Exercise structured
  and flat rendering. Require one counted deleter call per live initializer,
  no leak and no second release under both helper modes.
  Use `step()` in the step clause to force the flat loop. Test a taken
  break as well as a false condition with a following `if` on both shapes.

## Test slices

Use the repository gate per checkpoint and `make verify` at close-out
(AR-08). No test map or substitute task command. A phase's first session
records the expected red result before implementation. Existing green
controls stay green. Use a failing mutation for negative proofs. The last
session adds implementation checks and records the green result.

| Cases | First checks | Acceptance |
|---|---|---|
| ST-01 | `tools/perf/tests/test_vbcc.py`, `make bench-test` | SDK measurement and `make bench-compare` |
| ST-02–05 | `compiler/tests/{concrete_instances,concrete_actions}_spec_test.rs` and focused front-end units | Workspace, all-profile comparison |
| ST-06–07 | Migration-only comparison units and debug replay | Signed-off evidence before retirement; permanent runtime controls stay |
| ST-08–10 | Hand-built graphs in front-end unit tests, `compiler/tests/ir_verifier_spec_test.rs`; run malformed input tests also with `--release` | Workspace, ASan, UBSan and forced helpers |
| ST-11–12 | `compiler/tests/{drop_boundary,cleanup_edges,aggregate_replacement}_spec_test.rs` plus separate `*_impl_test.rs` for C shapes | Boundary, strict C, emission diff and sanitizers |
| ST-13 | Reuse existing named gates and issue reproductions | Close-out evidence in `05-findings.md` |

## Integrity and safety

Include `RDC_ASAN` and `RDC_UBSAN` activation in the new runtime suites.
Run each fixture with `CLORRAINE_FORCE_DROP_HELPERS` explicitly absent and
set to `1` on separate child processes. Check a small owning aggregate
switches from inline to helper. `docker/scripts/drop-helpers.sh:83–88`
has a fixed list that does not include these suites. Bound compiler probes and diagnostics
as in AGENTS.md. Keep fixture paths and flags as separate arguments. No
network service, credentials, authentication, rate limiting or infrastructure
change. Run the existing deep-input tests; a stack failure, missing output,
compiler timeout, unclassified C delta or changed diagnostic blocks acceptance.
Restore the last green compiler checkpoint if switching fails; never combine
measurements across incompatible harness versions (AR-05/07/08).
