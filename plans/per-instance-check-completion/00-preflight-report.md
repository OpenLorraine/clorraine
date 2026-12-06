# Preflight Report: Per-Instance Check Completion

> **Status**: ✅ PREFLIGHT PASSED — all 6 findings resolved
> **Iteration**: 4 (user-approved continuation, fresh reviewer context)
> **Previous Iterations**: Iteration 1 raised PF-001–PF-004. Iteration 2 closed PF-001–PF-003 and raised PF-005 and PF-006. Iteration 3 closed PF-004.
> **This Iteration**: PF-005 and PF-006 closed; no findings carried forward
> **Artifact**: `plans/per-instance-check-completion/` (ten planning documents; excludes preflight output)
> **Content SHA-256**: `d06708e80e77748306a16748f17a1bb305902595345843e03883117fd74e818f`
> **Independence**: uniform-effort; independent read-only challenger in a separate context
> **Last Updated**: 2026-12-06

Same-session review: the lead revised the artifact. An independent challenger
reviewed both the original findings and the iteration 2 corrections against
the compiler, tests, and execution protocol.

## Codebase context

Clorraine is a Rust workspace that emits C99. `sema/{expr,ops,stmt,call}.rs`
records checks that need an instance; `own/instance_check.rs` judges them after
monomorphization. The review applied the compiler and language lens: source form
and lexical scope, type inference, diagnostic precedence, and unchanged lowering
and emission. Context: `spec/04-expressions.md`, `spec/05-statements.md`,
`compiler/tests/v141_residuals_spec_test.rs`, `AGENTS.md`, `Makefile`, both
roadmaps, and both known-limitations files.

Verified the ten documents, local file links, 31 unique tasks, 47 live cases,
and three deferred case IDs. The spec checker and SDK registry tests passed.
A host probe confirmed that the uncast indexed access is falsely rejected and
the explicit-cast control builds under strict C flags and prints `7` through the
existing emitter. The three post-G4 deferrals remain **Accepted Risk — deferred
per AR-25–AR-27**.

The CodeOps plan-status check passes with the four full G0 issue targets in
`Implements` (`gh:212`, `gh:213`, `gh:216`, `gh:220`). The three partially
addressed issues are listed in scope and in the deferred follow-up table.

The first two `make check` runs hit their outer time limits. The last unfinished
front-end test passed in isolation in 65.89 seconds. The timed full rerun
passed in 688.9 seconds: 175 Rust suite runs completed and all 28 fuzz smoke
cases passed. The slowest suites were `evaluation_order_and_temporaries_spec_test`
(175.8 seconds), `front_end_limits_impl_test` (64.6 seconds), and
`deep_type_walks_spec_test` (56.2 seconds). No test hang reproduced.

## Iteration 1 dimension summary

| # | Dimension | Findings |
|---|---|---|
| 1 | Ambiguities | PF-001 |
| 2 | Implicit assumptions | PF-001, PF-004 |
| 3 | Logical contradictions | PF-002, PF-003 |
| 4 | Completeness | PF-001, PF-004 |
| 5 | Dependencies | PF-002 |
| 6 | Feasibility | PF-002 |
| 7 | Testability | PF-002, PF-003 |
| 8 | Security | No separate finding; lexical `unsafe` rules pinned by concrete twins |
| 9 | Edge cases | PF-001, PF-003, PF-004 |
| 10 | Scope creep | No finding; accepted-path propagation and dispatch are deferred |
| 11 | Sequencing | PF-002, PF-003 |
| 12 | Consistency | PF-002 |
| 13 | Codebase alignment | PF-001–PF-004 |

Four unique findings, all major. No critical, minor, or observation findings.

## Final disposition

| Finding | Disposition |
|---|---|
| PF-001 | Closed: initializer type provenance and both read syntaxes are specified. |
| PF-002 | Closed: isolated red checkpoint verified in the pinned SDK; the main task gate remains green before test handoff. |
| PF-003 | Closed: literal-fit precedence preserves the existing `E10202`. |
| PF-004 | Closed: corrected substituted lookup and both dot-call recording routes. |
| PF-005 | Closed: the written literals and the exact `static str` diagnostic agree. |
| PF-006 | Closed: both recording routes are covered, and the dependent suppression preserves independent diagnostics. |

## PF-001 — The value-origin tracker is not a local's inferred type 🟠 MAJOR

**Location:** [Path Resolution § Local origins](03-02-path-resolution.md#local-origins-199).

**Evidence:** `compiler/src/sema/ops.rs:1002–1008` replaces the raw-cast origin
with the last checked whole-local assignment. `compiler/src/sema/mod.rs:1347–1359`
documents that this is flow-insensitive. An untaken branch can therefore change
the origin used at the next read. In addition, `d.v` takes the dotted-name path
in `compiler/src/sema/expr.rs:849–872`; a change to `check_member` alone misses
ST-22. `spec/05-statements.md:39–46` says an inferred local takes its type from
its initializer, and the raw-cast conditional resolver at
`compiler/src/own/instance_check.rs:2318–2334` intentionally does not implement a
general type join.

**Recommendation:** Use the initializer's type origin for the diagnostic, with
both `d.v` and `(d).v` handled. Preserve raw-cast tracking and add tests for
reassignment and control-flow joins. A reaching-value analysis would add
machinery to answer a different question.

**User decision:** Approved on 2026-12-06.

**Iteration 2 evidence:** The path design and ST-43–ST-45 require initializer
type provenance, qualified and postfix reads, and same- and different-type
branch-store controls. Baseline probes confirmed both missed diagnoses and
the diagnostic-only branch control without changing the existing C behavior.

## PF-002 — A full green gate blocks the first deliberate-red task 🟠 MAJOR

**Location:** [Execution Plan § Execution rules and Phase 1](99-execution-plan.md#execution-rules);
the pattern repeats in Phases 2–6.

**Evidence:** The plan activates the tests before implementation and has no
explicit early task gate. `make verify` invokes `make check`
(`Makefile:313–316`), which runs `cargo test --workspace` (`Makefile:65–71`).
`exec-plan` verifies each task before promotion and advancement
(`.opencode/skills/exec-plan/execution-protocol.md:89–90,110–136`). Expected-red
logging alone does not promote a task. Changing the commit mode cannot fix this.

**Recommendation:** Define and validate a separate baseline checkpoint for
test authoring and exact-red verification in an isolated tree. Bring the same
tests into the primary tree unchanged before the first implementation change,
then verify green and run the full phase gate. An executor-supported red
checkpoint is an alternative if one already exists; the current protocol does
not specify that behavior. Do not mask arbitrary test failures as expected red.

**User decision:** Approved on 2026-12-06.

**Iteration 2 evidence:** The SDK compiled the existing harness pattern as an
isolated `rustc --test` binary. The two-test inventory ran exactly one actual
baseline failure (`clc` accepted the unsupported struct comparison) and one
passing strict-C comparison control. The test file copied byte for byte, and
the active wide-literal Cargo test stayed green with no new active test file.
The plan keeps the normal task gates on the primary tree, sequences the
verified test handoff before compiler edits, and retains full phase gates.
The full existing `v141_residuals_spec_test` suite also passed (65 tests). The
condition smoke checks caught an unrelated `E10021` from the original C-style
`for` fixture; the revised `for (; c;)` isolates the condition and its `true`
control builds and runs under strict flags.
The dry run did not implement a compiler fix or claim the future green tests
passed.

## PF-003 — The #217 mismatch can override an existing fit error 🟠 MAJOR

**Location:** [Audit and Diagnostics § Numeric unification and #217](03-03-audit-and-emission.md#numeric-unification-and-217).

**Evidence:** `compiler/tests/v141_residuals_spec_test.rs:1289–1299` requires
exactly `E10202` for `c.v + 4000000000` at an `f64` member. That fit check
currently runs in deferred conversions (`compiler/src/own/instance_check.rs:3365–3383`).
Arithmetic-first mismatch handling could add `E10200` or suppress the fit error.

**Recommendation:** Specify precedence: fitting integer literals get the new
`E10200`; an out-of-range literal retains the existing sole `E10202`. Verify both
in Phase 6. Changing the immutable fixture is outside the approved scope.

**User decision:** Approved on 2026-12-06.

**Iteration 2 evidence:** Phase 6 and ST-46 pin the literal-fit precedence:
out-of-range literals keep the deferred conversion's sole `E10202`, while
fitting literals can receive the new `E10200`. The existing immutable
wide-literal test passed in the SDK.

## PF-004 — An opaque receiver hides valid dot-call candidates 🟠 MAJOR

**Location:** [Path Resolution § Dot-call diagnostics](03-02-path-resolution.md#dot-call-diagnostics-203).

**Evidence:** The design records a declaration-time candidate flag.
`compiler/src/sema/call.rs:1645–1698` also searches the `Array` route and the
substituted struct's declaring module. A caller can import just the receiver
type and still reach its exported function. The flag can therefore yield a
false `E10212`.

**Recommendation:** Check candidate absence using the substituted receiver and
the caller's module; abstain when absence cannot be proved. Pin an exported
receiver-module control and a non-callable field with a same-named free
function. Keep the check diagnostic-only; dispatch remains deferred by AR-26.

**User decision:** Approved on 2026-12-06.

**Iteration 2 evidence:** The design records caller-module identity and
requires proving absence on the substituted receiver before reporting
`E10212`. In the baseline host probe the concrete receiver-module control
built under strict C flags and ran, the opaque control got no front-end
error, and the same-named free function did not hide the concrete `E10309`.
The challenger found that the qualified call route still bypassed the proposed
recording point.

**Iteration 3 evidence:** The path design now records qualified calls at
`opaque_receiver` classification (`compiler/src/sema/call.rs:231–235`) and
postfix calls after the receiver check (`:94–96`). The qualified fallback
still strips the callee name from the ordinary member projection
(`:399–402`). ST-30 and ST-48 cover the two forms. A host probe confirmed that
the concrete postfix call reports `E10212` and that the baseline opaque call
misses it.

## PF-005 — ST-3 expects the wrong exact type name 🟠 MAJOR

**Dimension:** Testability and codebase alignment.

**Location:** [ST-3](07-testing-strategy.md#212--comparisons-and-unary-operators).

**Evidence:** The fixture uses `same("a", "b")` and expects `str`.
String literals are typed as `StaticStr` (`compiler/src/sema/expr.rs:49–55`),
generic inference keeps that argument type (`compiler/src/own/generics.rs:765–772`),
and diagnostics spell it `static str` (`compiler/src/types/mod.rs:410–417`).
The concrete literal comparison reports `E10222` for `static str`; a separate
probe with explicitly typed `str` locals reports `E10222` for `str`.

**Recommendation:** Keep the written literals and expect `static str`.
Alternatively, make the arguments explicitly typed `str` if that is the
intended case. Both isolate operator availability; changing only the expected
type name preserves the existing fixture.

**User decision:** Approved on 2026-12-06.

**Iteration 4 evidence:** ST-3 keeps `same("a", "b")` and expects
`operator '==' is not defined for 'static str'`. A host probe of its concrete
twin reported exactly that `E10222`.

## PF-006 — The #220 recording table misses the route that emits the duplicate 🟠 MAJOR

**Dimension:** Completeness, consistency, and codebase alignment.

**Location:** [Operation Recording § Recording Points](03-01-operation-recording.md#recording-points).

**Evidence:** The table specifies recording the sibling span in
`record_literal_beside_member`. ST-31 and ST-32 have no member read.
`adapt_operands` succeeds through `adapt_literal`, which calls
`record_literal_operand` (`compiler/src/sema/ops.rs:353–373,453–459,482–500`).
If the implementation follows only the recorded member route, the conversion
for `2` still cannot find the rejected arithmetic sibling.

**Recommendation:** Explicitly specify passing the sibling span from
`adapt_operands` to `adapt_literal` and `record_literal_operand`, as well as
keeping the existing member-literal route. Keep ST-31 and ST-32 to verify that
both direct and negated forms report once.

**User decision:** Approved on 2026-12-06.

**Iteration 4 evidence:** The recording table, audit design, and Phase 2 now
name both branches from `adapt_operands`. The two literal sides supply the
sibling span; callers without a sibling expression leave it absent. Baseline
probes for `(x + 1) == 2` and `-(x + 1) == 2` reproduced the two generic
reports and the sole `E10222` in each concrete twin. ST-31 and ST-32 keep
those exact single-report expectations.

The independent recheck found that an unconditional sibling-based skip would
also remove an existing `E10202` after an invalid shift with a `u8` left operand.
A second control showed the same risk for an independent `E10200` when the
invalid shift still has result type `bool`. Both generic and concrete versions
reported both diagnostics on the baseline. The plan now gates the new
suppression on both the equality `E10200` verdict and an untyped concrete
arithmetic result. It retains the existing conversion-span check and adds
ST-49 and ST-50 to preserve the two independent reports. The independent
reviewer verified that the corrected plan closes the finding.
