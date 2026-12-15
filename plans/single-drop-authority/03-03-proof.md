# Proof before switching

## Ordered comparison (AR-02, AR-05)

In a debug build with `CLORRAINE_SHADOW_CLEANUP=1`, prepare the candidate
without changing legacy output. Enumerate the expected concrete bodies,
initializer stores and helper definitions from front-end data. Collect the
actual manifest from the old emission loops, including zero-action bodies.
Capture defer activation and continuation even for a print-only or empty
body. Record the actual ladder links, inline invocations and continuations,
then expand those links per incoming edge, independently of the planned
scope chain. An absent link cannot silently stand for an empty trace.
Capture releases and clears where the old backend commits statements or
expression fragments, not when it probes a type, constructs unused text or
does the suppressed label walk. Never source legacy decisions or expected
events from the other trace. Preserve legacy predicate implementations
through this check.

Compare ordered manifests, then ordered sequences per effective edge or
operation. Map a shared rung to each incoming exit, a copied defer to its
activation, and a helper to its call and separate body. Keys include concrete
identity, operation, scope/exit, guard path and execution position, projected
place or synthetic slot, action and target. Preserve multiplicity; do not
sort events or compare only counts. Include explicit missing/extra records
on either side, with a reproducible position. Compare before the driver
writes. Successful runs are silent; a mismatch fails the job and reports
all differences. Negative controls: ST-06, ST-07.

Compare recipe contents as well as root invocations: field and element
paths, extent order, guards, buffer/count effects, helper dependencies
and qualified deleters. Keep array walks symbolic; a helper call does
not prove its body is complete. Compare form-specific effects even for
an inline expression with no helper.

Use `tools/emission/emission_diff.py` enumeration, modes and CLI flags with
the debug candidate and **explicitly enable** shadow in its child environment.
Add ephemeral sources from `tools/fuzz/fuzz.py` `generated_matrix` and
`generate_program` including every smoke family; replay all four profiles
and forced helpers, plus ST-02/04/05/12. Record attempts, rejections,
successful comparisons and all discrepancies. Distinguish expected source
diagnostics from zero comparison coverage. Resolve front-end mistakes there.
For AR-02 demonstrate the original discrepancy, then correct the legacy
path with a regression and repeat against the same candidate decisions.
Keep the original baseline for the final C diff. Any other defect blocks
the switch until separately ruled on. Retire only migration-only code
and instrumentation at the switch; retain permanent contract tests.
Prove activation by omitting a real event through each replay route
(registered, generated, embedded) and applicable mode including forced
helpers. Pass the debug switch into the child **after** environment
filtering (`emission_diff.py:140–165`). Count successful comparisons
independently of compiler exit status, then remove the mutation and replay.

### Phase 4 interface (runtime, AR-05)

Recorded at phase 4 start so the specification tests and the implementation
share one contract (AI, delegated by --auto-design: internal architecture and
testing strategy).

- **Front end** `clc_front::ir::shadow` (`clc::ir::shadow`): `manifest(program:
  &ConcreteProgram, plan: &ActionPlan) -> Manifest`. A `Manifest` lists one
  `BodyEvents { body: BodyKey, events: Vec<Event> }` per prepared body in
  emission order, zero-event bodies included. `BodyKey { module, name, key:
  Option<String>, lifted_site: Option<usize> }`; a lifted lambda has an empty
  `module` and `name`, its site in `lifted_site`, and the enclosing
  instance's key (or `None` for the shared emission) in `key`.
- `Event { site: EventSite, kind: EventKind, target: EventTarget, ty: String }`
  where `EventSite { block, position: Position, path: Vec<u32>, guard:
  Vec<u32>, exit: Option<OperandSite> }`: `path` is the operand path of the
  deciding site, `guard` the arm path inside a conditional plan (empty when
  unguarded), `exit` the marker site of the exit whose cleanup ran the event
  (`None` outside exit cleanup). `EventKind::{Release, Clear, ReleaseSave,
  ClearSave, DeferRun}`. `EventTarget::{Place(String), Temp(u32), Saved,
  Pointee}`; a place is spelled by its IR base and projections, never by C
  text. `ty` is the released recipe's concrete type key (`types::type_key`) for
  `Release` and `ReleaseSave`, and empty for the other kinds.
- Expected events: each planned operation maps to at most one event
  (`Release` → `Release`, `ReleaseSaved` → `ReleaseSave`, `Clear{Saved}` →
  `ClearSave`, other `Clear` → `Clear`; stores, stages, saves and comparisons
  have no event); arm operations carry their arm path as `guard`; each
  `ExitCleanup` contributes its steps in order with `exit` set (a drop step's
  release at its drop site, a defer run as `DeferRun`).
- **Backend** `codegen::shadow`: `compare(expected: &Manifest, actual:
  &Manifest) -> Vec<Difference>` is pure. It compares body lists in order
  (missing, extra, reordered bodies), then each body's events as ordered
  sequences: the events an exit's cleanup runs form one sequence keyed by
  that exit (so two swapped cleanup steps are reported), and every other
  event belongs to the sequence of its statement or terminator, in
  execution order: nested materializations first (a child before its parent,
  siblings left to right), then the statement's own operations, with a
  conditional's arm events where its owning site stores the chosen value
  (first, when that site stores nothing). Sequences are aligned by their
  longest common subsequence, so an omission is reported once: a missing, extra or
  out-of-order event, or the same event under another guard, is a
  `Difference { body, site, expected: Option<Event>, actual: Option<Event>,
  reason }` naming the body and position. Multiplicity counts; nothing is
  sorted or reduced to counts. `Difference` implements `Display`.
- The printer records actual events where it commits a release or an
  emptying into the output (statement or expression fragment), never during
  a suppressed walk (`suppress_output`), a type probe or unused text, and
  attributes each to its operand site through the address of the IR value or
  statement it is emitting (the graph is shared by every instance, so the
  body key comes from the instance being emitted).
- Recording details settled by the first replays: a scope drop's event
  carries the drop's first registration site (the lowering repeats a drop's
  statement at each exit); a cleanup a `Drop` statement triggers has no
  exit marker, like the plan's markerless exits; the emitter's own staging
  slots (`__cl_call*` hidden fixed-array destinations, the fresh
  `__cl_return*` local of a struct-literal return) are not events; a
  `defer` body's statements record at their own sites with no exit, once per
  run, and the manifest lists them after each `DeferRun`.
- Recording details settled by the embedded replays (task 4.2.4): the
  nested-materialization order above is refined to where the printer
  evaluates them: a store, adopt or statement fill evaluates its value at
  its first `Stage` or `Store` (after a release that precedes it); a fill
  inside an expression evaluates its nested work first unless it stores the
  value in parts; any other site evaluates its operands first; a nested
  value whose temporary the site empties runs just before that emptying;
  work nested inside a leaf arm runs on the arm's path, guarded by the arm
  path (prefixed by any enclosing arm). A `CompareAddresses` after a
  `SaveOld` (or in a `RestoreWhenSameAddress` arm) contributes the equal
  path's `ClearSave` at its position. A value return's superseded-result
  release is `Release` of `Place("result")` (the pointee of a return's own
  site spells the same result); `AfterDeferredStore` arms a return when an
  exit in an earlier block runs a `defer` body that stores a value. Blocks
  no path reaches are not written and contribute nothing; a deferred body's
  exits are listed with each run of the body. Emitter scratch `__cl_arm*`
  is not an event, and a release that writes no text is no event. A
  conditional nested in another conditional's arm (with no planned site
  between them) runs with that arm, at the arm's store, guarded by the arm
  path followed by its own; the condition of a flattened nested
  conditional runs on the arms leading to it. A fill inside an expression
  whose release has no expression form (`hoisted`) releases before the
  expression, outermost first.
- **Initializer entries (task 4.2.10; AI — delegated by --auto-design).**
  Each module's init function is one body with `BodyKey::initializer(module)`
  = `{ module, name: "<init>", key: None, lifted_site: None }`; `<init>` is
  no identifier, so it never names a function. `shadow::manifest` keeps
  listing only the prepared bodies (ST-06); `shadow::initializer_manifest(plan)`
  lists one entry per loaded module in initialization order (zero-event
  entries included), and the driver prepends it, because the emitter writes
  every init function before any body. A binding's events sit at block `i`
  (its position in the module's initialization order), statement 0, with an
  empty path and guard; the releases at the function's end sit at the
  terminator of block `n` (one past the last binding). An owned slot is
  spelled `Place("init:N")`, `N` its position in the order the module's
  initializers take owners over (`InitializerPlan::registered()`), and an
  emptied position `init:N.field[k]` (`[?]` for a run-time index); `ty` is
  the slot recipe's type key. Planned events per binding: its `clears()` in
  order, then its `releases()`; then `module_releases(module)` at the end.
  The printer records through the same `Recorder` (`begin_init`): each init
  local it registers for release gets the next number, its move-out
  statements carry their local and IR path, and the existing drop and
  source-move paths record releases and emptyings of `__cl_itmp` locals.
  Storage the initializer never releases (a retained or taken value) is not
  an event: neither its release nor its emptying can be observed by any
  release (written as `init:?`, never recorded). Pin destinations, guards and
  arm paths inside an initializer are not compared.
- Known blind spots of the comparison (phase 4 review), covered by the
  phase 5 verifier rather than by event identity: every save, staging and
  literal slot records as one `Saved` target and every dereference or call
  scratch as one `Pointee` target; the operand path is not part of an
  event's identity; when one rendered release text is written, other pending
  renderings of the same text are dropped, so the same text written twice on
  one path from a single rendering records once; initializer events compare
  order, not guard or arm paths; an element indexed by a source variable
  (`xs[k]`) records as the `Pointee` target, as the plan spells it. Shared
  exits are expanded per incoming exit (phase 5): an edge recorded while a
  ladder rung is written belongs to that rung and is repeated each time the
  rung is entered, and an ordinary jump whose edge leaves a scope to the
  target's scope end counts that scope end's events for its own exit too.
- **Activation**: debug builds only. `CLORRAINE_SHADOW_CLEANUP=1` runs the
  comparison after emission and before any output is written; differences
  are printed to stderr, one per line, and the driver exits 101 without
  writing `-o`. A clean comparison is silent. `CLORRAINE_SHADOW_OMIT=N`
  (debug, with the comparison on) drops the N-th actual event (zero-based,
  emission order) to prove the comparison is live. Release builds ignore both.
- The emission-diff tool passes `CLORRAINE_SHADOW_CLEANUP=1` to the head
  compiler's child environment after its environment filtering when run with
  `--shadow` (03-03 ordered comparison).

### Post-switch comparison

Freeze the last clean phase-5 commit, binary hashes, exact replay commands,
ordered input paths, source hashes and generator seeds in `05-findings.md`.
Disable shadow atomically with the first replaced decision. Keep ST-06/07
reproducible at the frozen commit; never compare a new site against itself.
Compare the shipping compiler to that corrected reference (zero changes)
and to the original baseline (AR-02 only). Repeat the complete matrix,
including generated and embedded fixtures omitted by `make emission-diff`.
Use identical relative paths on both sides. For every differing job replay
`plan_jobs`/`run_job` with the same binaries, working directory, arguments
and `clean_environment` in separate scratch outputs. Diff the full returned
C bytes, statuses and streams before cleanup: `emission_diff.py:194–195`
prints only a first difference. Record every delta, not just a count.

## Verifier

AR-06 governs the following checks.

Run after all-build completeness and before emission under
`cfg(debug_assertions)`. Iterate concrete bodies and initializer plans in
manifest order. Use a deterministic work list over block and continuation,
starting at the real entry. A continuation identifies the reached
registration prefix, active deferred ranges, pending return and loop exit
destination. Branch on feasible guarded alternatives, including zero-trip
loops and selected conditional arms. Track obligations independently of
the action list using the origin records, signature modes, fills and
transfer operands. Never use a `Drop` as evidence that its place was born.
Derive the required owned children from concrete field declarations,
element types and deleter bindings independently of the recipe builder.
Check exact coverage, order and targets through helper boundaries with
cycle cuts for all revisited concrete helper dependencies, including boxes
and recursion through growable arrays. Validate the back-edge target and
continue with the remaining siblings. A root release cannot discharge an
omitted sibling. Check each recorded drain and call against its independent
position, modes and source operands, not against the surviving clear list.

For each tracked place keep a finite set of possible states: zero, live,
transferred awaiting clear, moved-empty or released-empty. Track accessed
fields separately and use a residual parent for untouched siblings; do not
expand array extents into slots. Track identity through transfers, not just
type. Join compatible continuations by union and enqueue only changes;
distinguish correlated guards until the guarded obligations settle. No
unbounded allocation counter or path history in a loop. Before a fill can
replace a live occupant, require its release or explicit transfer, including
to a saved-old slot. Track that slot until discharge. Adoption transfers
the obligation; self-alias preserves the original and clears any duplicate.
A literal a temporary adopts whole still moves its fields' sources into it,
as an assigned literal does: emptying such a source is its hand-over, and
releasing it before it is emptied is reported. An adopted temporary is its
consumer's until the consumer stores it: releasing it before that store
leaves the consumer storing freed storage, a `double release` reported at
the store (a discarded literal never stores its adopted fields, and its
statement releases them).
Replacing a live occupant without discharge is `live overwrite`, including
a superseding store to a pending result. Check it at the store before any
later exit-boundary `missing drop` check.

A struct literal that has no place of its own is built in statement-local
storage and tracked there, field by field, for one statement: a discard
destination, an arm local, a return local, or an element of the caller's
result. The plan addresses that storage at the literal's operand site and
each field at the field's site. A raw dereference or projection site keeps
its meaning as the storage it reads, untracked. An arm that builds such a
literal moves it into the destination whole, and the destination's fields
take the built fields' states, so a field released or moved during
construction is still seen there. The emitter copies the arm local into the
destination without emptying it, so after the hand-over the built storage
is dead: any later operation on it is a violation (a release is a `double
release`), never a null-safe release. A release of built storage needs a
store into that storage in the same operation list, and a release at a
literal field that reads storage (a projection or dereference) is always a
violation: the literal's own work never releases it. Before the hand-over,
every field that only a store fills, derived from the graph (an owned
conditional field or an owned fixed-array field, at any depth of nested
literals), must have its planned store, or the value is lost (`missing
drop`). The literal's fields are written in turn. The plan records where
each field's operations start (`ArmPlan::fields`), and work nested in a
field runs within that field's operations. Work that fills a temporary the
field empties runs right before that emptying, as an array literal's
elements are each written and emptied in turn. Other work runs right before
the field's save or store into the arm's storage, or before its first
emptying. A field with neither,
such as one whose nested fill stores into a named owner (a literal passed to
a call), runs its work at the end of its own operations, before the next
field's. The manifest and the verifier place it from the same rule. Work
inside an arm of a conditional nested in the arm (a `take` call in
`c ? P { a: mk(y) } : …` under an outer literal arm) is not on the outer
arm's own path: the nested conditional's arm walk checks it on the path of
the arm that runs it. While a save holds a live old value, the
destination holds only a copy of it. An arm that moves part of that copy out
leaves the save stale: it still holds the moved part. The arm must take the
save anew from the destination before it stores (a `SaveOld` of its own
destination, which refreshes the enclosing site's save), so the save
releases only what was not moved (#324). The same holds when the arm's
evaluation may change the destination in any other way: a move out
through a materialized conditional or a projection of one, a move into a
literal, array or conditional passed as a call argument, a `borrow`
argument naming the destination or a part of it (also through a func-typed
local, parameter, field or module-level global), its address taken, or a `[borrow]` lambda
capture of it (#325). An array-literal or call arm of a fixed-array
destination takes the save anew the same way. The planner and the emitter
decide this with one shared predicate (`arm_may_modify`). The verifier
derives it on its own and never calls that predicate: moves from the
graph (owned places read where the evaluated value takes them over: literal
fields and elements, conditional arms in such a position, fills, non-place
`take` arguments), writable lends from the lowering's call records
(`origins.calls` modes of a declared function or a func-typed binding; an
`ffi` callee takes its arguments by value; any other callee is looked up as
a module-level func-typed global and its type gives the modes), addresses
taken, and the
checker's capture modes. An arm of an assigned or pointer-stored
conditional that may change the destination leaves the save stale at its
destination store unless it took the save anew first, and so does a whole
call stored with a save unless the save is taken again right before the
store. Releasing a stale save is a `double release`. A `take` of a plain
place that consumes part of the saved value is its fill's work and is not
counted.

* Check source reads before transfer, then require physical emptying before
  subsequent cleanup where the transferred storage survives. A moved-empty
  place may be dropped but not read. A null-safe drop of zero or already
  emptied storage is valid. Two consumers releasing the **same live value**
  are not. A field move must not invalidate an unrelated field.
* Propagate through the [effective cleanup](03-02-actions.md#cleanup-edges)
  rather than raw marker order. Independently reconstruct the reached
  prefix and continuation from registration origins, scope ancestry and
  source exit. Match every defer activation, reverse interleaving with
  drops and continuation, even with no ownership effects. A normal
  deferred-body `Unreachable` tail resumes the older prefix; it is not
  a terminating trap. Reject omissions, reordering, duplicates, sibling
  entries and wrong resumptions as `invalid cleanup continuation`.
  Check every normal scope exit, statement
  boundary and superseded result. A borrowed slot or deleter input is not a
  local owner; an adopted carrier transfers to its consumer. Only terminal
  abort edges are exempt, not the success side of a possible trap.
* At the first deterministic violation use RD-02's fixed panic with a
  stable invariant name, qualified function including specialization, and
  block/instruction or terminator position. For initializer work use
  `<module>::<global>` and `initializer <occurrence> slot <slot>` instead.
  `CLORRAINE_FORCE_IR_VERIFIER=1`
  injects a test fault only in debug-assertion builds. The existing compiler
  stack rethrows the payload. No source diagnostic, `-o` creation or overwrite.
  Test malformed obligations separately in release tests with direct
  construction, never a production environment switch.

Validate against ST-08–10 and review this section against spec 17 §§4–6
before execution. This verifies ownership of concrete IR places; it does not
establish validity of arbitrary raw aliases or repair front-end loan analysis.
A residual the lowering never records is invisible to it: the rest of a
fresh struct one field of which a `?:` arm reads (`ok ? K { p: …, n:
mkN().n } : mkK()`, issue #136) has no place, fill or release in the graph,
so there is no obligation to check, and the shadow comparison is silent too
because plan and printer both omit it.

### Phase 5 interface (runtime, AR-06)

Recorded at phase 5 start so the specification tests and the implementation
share one contract (AI, delegated by --auto-design: internal architecture and
testing strategy).

- Module `clc_front::ir::verify` (`clc::ir::verify`), compiled in every build
  so release tests can drive it with directly constructed input; the driver
  calls it only under `cfg(debug_assertions)`, so release `clc` pays nothing.
- `verify(ownership: &OwnershipOutput, program: &ConcreteProgram, plan:
  &ActionPlan, types: &TypeTable) -> Result<(), Violation>` checks every
  concrete body and initializer plan in manifest order and returns the first
  deterministic violation.
- `Violation { invariant: Invariant, function: String, position: String }`.
  `Invariant::{MissingDrop, ReadAfterMove, DoubleRelease,
  MissingSourceEmptying, LiveOverwrite, InvalidCleanupContinuation}` with
  `name()` returning `missing drop`, `read after move`, `double release`,
  `missing source emptying`, `live overwrite`, `invalid cleanup
  continuation`. `function` is `module::name`, plus `<key>` for an instance,
  or `lambda <site>` (plus `<key>`) for a lifted lambda, or
  `module::global` for an initializer. `position` is `block B statement I`,
  `block B terminator`, or `initializer <occurrence> slot <slot>`.
  `Display` writes `IR verifier: <invariant> in <function> at <position>`.
- The driver (debug builds) runs `verify` after `actions::plan` and before
  emission; a violation panics with `internal compiler error: {violation}`
  (exit 101, no `-o` file). `CLORRAINE_FORCE_IR_VERIFIER=1` (debug builds
  only) injects a deterministic fault so the panic path is testable; release
  builds ignore it.
- Test-only mutation (hidden from docs): `ActionPlan::bodies_mut()` and
  `BodyPlan::operations_mut(site) -> Option<&mut Vec<Operation>>`, so a test
  can remove one operation of one instance; graphs are mutated through the
  lowered `OwnershipOutput` before planning, as the phase 3 tests do.
- Missing or unresolved decisions stay `actions::PlanningError` (all
  builds), separate from the verifier.
- Positions taken by the ST-08–10 author (adopted): defer-continuation
  mutations are made in the graph (no plan-side `cleanups_mut`), so those
  three tests check function and invariant, not position, and the verifier
  derives run order from the registration sequence, not order numbers;
  `missing source emptying` may be reported at the transfer, at the source
  scope's exit marker or at the source's drop, and an exit-level
  `missing drop` anywhere in the exit's block; a release of a non-owning
  alias (a lent snapshot) is reported at that release as `double release`;
  only `panic` is a `never` call, and a failed `assert` or runtime trap has
  no separate abort edge in the IR, so those are tested on the side that
  continues; `operations_mut` takes `&OperandSite` and an instance is named
  `module::name<key>` with `ConcreteBody::key()`.
- Implementation choices adopted at phase 5 and revised after the phase 5
  reviews (AI, delegated by --auto-design; owner ruling: the statement
  above governs and none of the review findings is accepted as a limit):
  obligations come from the graph, so an owned fill (assignment, adoption,
  move, pointer store to `&place`, call result, fill destination) makes its
  place live whatever the plan stores, and a missing planned store, scope-drop
  release, statement release or source emptying is a violation; every owned
  place a stored value moves (the value, a literal's fields and elements)
  holds its bits until emptied; an emptying the statement's operands do not
  justify loses a live value (`missing drop`); exits are the graph's
  `ScopeExit`/`ScopeEnd` markers and recorded normal exits, matched one to
  one with `cleanups()`; an exit's steps are the scope's `Drop` registrations
  and the path's reached `defer` blocks in strictly descending registration
  order; where the function returns, every registration-derived obligation is
  empty and no reached `defer` is unrun; an `Unreachable` tail outside a
  running deferred body is `invalid cleanup continuation` and an exhausted
  step bound an internal error; `read after move` covers every non-nullable,
  non-temporary place on any path state that moved, was handed over or was
  released, read as a whole place; a branch on a boolean place records its
  value for the path (the four newest facts, dropped when the place is
  written), so a `?:` or `&&`/`||` on it reads only the side it selects;
  only a local, parameter or temporary whose address the body never takes
  keeps a fact, and a statement in which a call receives the place as an
  argument (any mode) or a loan of it forgets it before the statement
  reads anything; facts are not part of the work-list key: the paths that
  reach one point and continuation are kept in at most 16 partitions, each
  with the facts all its paths share and its own place states (a path
  joins the partition with its facts; below the bound it starts its own;
  past the bound it joins the most specific partition whose facts it
  carries, or is folded into the partition that agrees most with its
  newest facts, which keeps only the facts both share), and a read uses
  only its own partition's facts. Walk guarantee: every arriving path ends
  up in exactly one partition, and that partition is queued whenever its
  states or facts changed (a fold always queues the partition it formed),
  so no path goes unwalked; and the walk terminates: a key starts at most
  16 partitions and none after it first folds a path, a fold always removes
  a fact from the partition it chooses, a merge removes a partition, and a
  join only grows place states in a finite lattice, so each key changes
  finitely often and every queue entry follows a change,
  so the walk stays bounded by the program's points; every nested fill of
  an owned value, or that moves owned sources, is found in the graph's
  operand tree and needs a planned entry; one body plan per prepared body;
  the reached blocks (for the expected exits and the plan's unreached
  set) are computed from the graph; a
  non-null `borrow` parameter holds the caller's value (released only by a
  site that replaces it), a `borrow T?` slot is live with no obligation and
  is released only by a site whose later store replaces its value; a
  lent snapshot is the lowering's record (`Origins::lent_snapshots`), and an
  adopted temporary belongs to its consumer once the consumer stores it;
  handle recipes call the declared deleter and a saved value is released by
  a recipe of its own type; initializers get a bounded independent check
  (ruled; `verify::verify_program`, and `verify_program_with_fault` on the
  forcing path, which the driver calls with the loaded program and sema): each binding's expression is read with the checker's
  types, and every fresh owned call result, template or owned struct or
  array literal needs an `Owned` slot at its source pre-order position
  released exactly once (a second release is `double release`), except the
  binding's own value (through `?:` arms, conversions and `unsafe`), a part
  moved into an enclosing literal whose destination owns, an argument to a
  `take` formal whose type owns (the callee and its modes resolved from
  `TypeTable::function` through the module, its imports or a qualified
  name, a bare type-parameter formal instantiated from the call's explicit
  type argument or its argument's checked type), and a value the binding
  retains as a view (a view field or element of the binding's value, an
  argument lent to a call whose kept result may hold a view or pointer);
  a lent literal may be released whole or through its owned parts; the
  base a kept projection reads (a view binding's `mk().name`) needs its
  slot released once or a retained slot; a field moved out of a fresh
  struct whose other fields own nothing leaves nothing to release; and,
  as a documented exemption (owner ruling), a fresh value lent with no mode
  or `const` to a call whose result is itself passed to an owning `take`
  formal may have no slot at all while the plan pins that `take` argument
  in an adopted slot — the known leak of issue #110, which this phase does
  not fix; a slotted value there must still be released once, and without
  the pinned argument the shape is reported. The same holds for a field or
  field chain of a fresh struct (`eatP(mkQ2().q.p)`, owner ruling), also
  reached through the arms of a conditional the owning `take` formal
  consumes (`eatP(ok ? mkQ().p : mkQ2().q.p)`): the plan pins the taken
  value or the conditional, and without that pin the shape is reported.
  Inside a pinned `take` argument, through conditional arms and the owned
  fields and elements of literals, the same exemption covers (owner
  ruling) any temporary of the argument's subtree: what a non-owning field
  of a literal, the condition of a conditional, or a call the argument is
  or moves into lends (nested call arguments included), a fresh struct one
  field (or field chain) of which moves into a literal or array element,
  and the chosen struct of a conditional of fresh calls one field of which
  is taken or moved: each may stay unslotted while the argument is pinned,
  and lent to a call instead it must be released. The known leak of issue #108
  is exempted the same way (owner ruling, not fixed): a fresh struct one
  field of which a view binding keeps may keep a retained slot that is
  never released. The field is read in a call argument whose kept result
  may hold a view, in an array literal inside a conditional's arm or in a
  nested row, or through a struct conditional of fresh calls at the top of
  the binding, whose arms may be field chains or nested conditionals of
  fresh calls (`(ok ? mkQ() : mkQ()).p.a`, `(ok ? mkQ().p : mkQ().p).a`,
  `(ok ? mkQ() : (c ? mkQ() : mkQ())).p.a`). Without that slot the shape is
  reported, and the same read at the top of the binding with no
  conditional (`mkS(1).a`), or measured into a binding that stores no
  view, must still release the struct. The known leak of issue #109 is
  exempted too (owner ruling, not fixed): in a binding whose declared type
  stores a view, every temporary the initializer lends may keep a retained
  slot instead of a release; with no slot at all it is reported, and in a
  binding that stores no view a retained slot is reported. A lent literal
  released whole releases only what moved into it: a part that moved in
  (through a conditional field's chosen arm, a conversion or a projection
  too) and has a released slot of its own must have that slot emptied at
  the position it moved, or the moved value is released twice (`double
  release`; #329). Every other part (an argument of the call the part is,
  the struct a non-owning field such as `n: mkN().n` reads from) is owed on
  its own. A lent literal with no slot is released through its parts only
  while no part was emptied into it; otherwise its value is in the literal
  and nothing releases it (`missing drop`), unless the literal is an arm,
  through nested conditionals, of a conditional stored in a released slot
  of its own (a conditional pinned before a later argument), which
  releases what moved into it. The initializer plan records each emptying
  on the arm that runs it, and the save an owned conditional field or
  element store keeps (released, or emptied where an arm reading a
  position of storage or a whole fixed array may be the destination
  itself). Not
  covered by that check: arguments of a call the type table cannot name (a
  call through a function value, closure or function-typed field, a dot
  intrinsic such as `x.assert(m)`, or a dot call whose name is no function
  of the module or its imports; a dot call that does name one is resolved
  with its receiver as the first formal) or whose formal
  depends on a type parameter it cannot instantiate, template
  placeholders, lambda bodies, and whether a value is really retained
  rather than leaked (a retained slot is accepted, never required); the
  other initializer checks judge the planner's own records (slots,
  registrations, calls, kept positions) against each other; branch facts
  are also kept on temporaries, which only the body writes; within those
  records,
  initializer adoption follows each call's `take`
  modes and known formal types (`InitCall::arguments`, `formals`), and the
  owned positions a view binding keeps (`InitializerPlan::kept`, read from
  the binding's expression for every value it can select: both arms of a
  conditional, each element of an array literal) must be emptied before
  their slot is released; a fill inside an arm of a discarded struct
  conditional that cannot store its arms in the discard's destination (an
  arm is a filled temporary or reads an owning place), or inside a
  discarded struct or array literal with no destination of its own (whose
  guards only run, #312), is not written when the emitter's guard walk
  over that arm or literal does not reach it, whatever the plan says (`ir::guard_unwritten_fills`, the one rule the planner's
  skipped fills and the verifier share: the walk fills a materialization
  it reaches together with everything nested in it, evaluates a `?:`'s
  condition but neither arm, the left side of `&&`/`||` but not the right,
  a value's carried effects, and every operand of anything else; the
  verifier keeps its own copy of the destination test), and the
  work nested in it is still checked; every other fill is written, and
  must plan a store into the storage the graph fills (its destination or
  temporary), whether or not that storage owns: a written fill planned as
  no work is `missing drop` (#330); an emptying of a live place is justified only by a
  transfer (a source handed over, a graph transfer at the site, a place the
  stored, returned or arm value moves), never by a read, and only when no
  part under the emptied place is still live once those transfers are
  marked (an emptying wider than what moves is `missing drop`); a walked block the plan marks unreached is `invalid cleanup
  continuation`; a
  `transfer: false` store fills its target; the forced fault removes the
  first scope-drop release the verifier detects; `clc` prints its panic
  header without the thread id. Verifier limits (accepted): storage reached
  through pointers other than `&place` and the result, globals, closure
  environments and `for borrow` aliases is not tracked, and array elements
  are not tracked individually.
- Review-fix rulings (phase 5, AI — delegated by --auto-design): the
  verifier also checks the plan's shape — a drop of an owning place must
  plan a release and every graph transfer must plan an emptying (stricter,
  no false reports); a no-work fill is accepted only where the emitter
  writes none (a discarded struct conditional's skipped arm or a discarded
  literal's skipped fill, #312, derived from the graph alone, #330); each
  path carries at most four boolean branch facts so a `?:` or `&&`/`||` on a
  known place reads only the side it selects, keeping the walk bounded.
- Round 2 rulings (phase 5, owner, auto-design): an emptying needs a
  transfer, never a read; branch facts leave the work-list key and are
  intersected at joins (round 3: kept in at most 16 fact partitions per
  point instead, after per-place conjunctions proved order-dependent and
  slow; the verifier's own choice to keep the correlated-guard shapes clean
  in loops);
  initializer obligations come from the bounded independent check above
  (owner ruling on the estimate: the bounded proposal, not a full
  re-derivation); branch facts are kept on temporaries too (accepted).
