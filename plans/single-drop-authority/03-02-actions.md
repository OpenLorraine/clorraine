# Concrete action contract

## Operations (AR-04)

For each [inventory row](02-current-state.md#decision-inventory), the front
end selects the operations to execute at the concrete occurrence. A site has
an ordered sequence of steps: evaluate/save, release old place by recipe ID,
store/transfer, empty source, release temporary, or no work. Include the
guard/arm, occurrence and any source/destination address-equality condition.
Give compiler-created save slots stable IDs within the site, independent of
local C spelling. A recipe describes **how** to release, never **whether**
to insert a release. The backend may not query a table by arbitrary type for
that answer. Retain the current statement/expression and byte-fill forms,
layout-only no-op markers, source lines, label order, result locals and
name allocation. Do not introduce ANF or change which operands execute.

* Ordinary `Assign` (`function.rs:2021–2072`): release first for a stable independent
  RHS, stage a possible indirect read before release, or save the old target
  through the store for a direct read and release that save. Keep volatile
  handling and guarded refill placement.
* For dependent `StorePointer` save the old target even for indirect
  reads, store, clear the source and release the save. Respect the
  separate literal, conditional and independent paths and guard index
  reads before address comparison (`function.rs:1026–1116`).
* `Statement::Call` writes a fresh result directly or through an array
  out-slot. A discarded array result uses a separate destination with
  an immediate release when required (`function.rs:1378–1417`).
  For materializations distinguish an adopted value from
  a destination whose old contents must be freed. A prefilled loop value is
  not filled twice. A discard may need a temporary but must not consume
  borrowed storage. Guarded expression text that is probed and discarded
  is not an executed action.
* `Move`, `MoveOut`, `MoveOutValue`, return and aggregate stores: record
  projected source clears, saved alias, and runtime identity alternatives.
  Equal owner addresses preserve the source. For a conditional save, restore
  the target when necessary and clear the duplicate save, not the target.
  For partial overlap, carry the consumed byte range and apply it to every
  active containing save, including nested and repeated takes. Preserve
  both statement and comma-expression paths. Statements record ranges for
  later clearing (`function.rs:3514–3541,3947–3978`); expressions also
  clear each intersection immediately (`guards.rs:1692–1739,1772–1815`).
  A null arm has no source.
  Distinct addresses take the planned release and clear. Copy/view
  instances retain the source. Keep move
  selection beyond emptying under requirements AR-15.
  Record exact storage form and normalized object keys using the resolved
  base, projection operands, aliases and address/dereference wrappers,
  before printing. Preserve the distinctions in `function.rs:898,983,
  1080,2366,2858–2896,3577`: an exact conditional array arm restores
  without new guards, an address-normalized match runs its guards first,
  a plain exact array assignment still runs its guards. For other storage
  arms preserve the runtime address comparison. Do not equate expressions
  by algebraic simplification. Keep unconditional fixed-array call scratch
  zeroing as representation work, distinct from an owning source clear.
* Parameters: attach pointer/value form to every concrete formal including
  nullable out-slots, function pointers and lifted signatures. Use the same
  form for declaration, callee storage and call adaptation. Preserve array
  decay and hidden result conventions. Preserve the FFI and hook by-value
  exceptions in `calls.rs:239–254` and `expr.rs:1213–1247`.

## Recipes (AR-04)

Move the bounded iterative graph and cost calculation in `drop.rs:403–665`
into front-end preparation. Keep the candidate root set (including the
pre-substitution fixed-array test), suffix rows, cycle cuts, sorting,
thresholds and `CLORRAINE_FORCE_DROP_HELPERS=1`. Separate expression
availability from helper eligibility. The IR identifies the helper family
and key; include its spelling in the existing symbol collision check.

Describe handle targets as builtin, native module/name or FFI name. Emit
`FreeString` and FFI names directly; mangle a native target once. Box recipes
call the recursive helper and release the block once. Struct recipes carry
only fields with work in declaration order. Fixed arrays use ordered extent
loops, growable arrays visit owned elements before the buffer. A zeroed field
is harmless. Record form-specific effects as well as common release order:
for an element with no work, the inline statement walks buffer fields
without a count reset; the inline expression resets count inside the
non-null data guard. For owned elements, the statement loops and resets
count under that guard and there is no expression form. A legal helper
call uses its statement body even from an expression (`drop.rs:149–160,
214–246,277–287`). Never infer expression legality from helper availability.
For #183, a reachable owned leaf through a fixed array requires an old-target
release on replacement; preserve the copy path for arrays with no work.

## Initializers (AR-04)

There is no IR function for a module initializer. Use existing module and
global dependency order, preserving AST expression identity for semantic
lookups. Move the ownership-relevant parts of `program.rs:1221–5167` into a
front-end initializer plan. Give each binding, projection residual and
synthetic pin a stable `(module, global, occurrence, slot)` identity.
Include field/index/fill selection and the stored-read reuse and pinning
dependencies listed in 02. Use the same ordered operand positions as the
renderer, never a generated C name to infer that a pin owns storage.
Capture the destination, guards, field transfers and clearing of each pin.
Before preparing arguments record independent formal modes for named,
indirect and closure calls, including the receiver offset. Preserve the
existing registration suppression throughout a consumed argument subtree
and restore it before the next sibling (`program.rs:3052–3135`). A nested
borrow without an owner binding (#110) remains a lowering limitation;
do not invent a transfer of the borrowed value or change its lifetime.
Keep an impure template source's release separate from adoption of its
retained text copy (`program.rs:4089–4134`).
Distinguish a retained backing store, a moved/adopted slot and an owned
temporary. Release immediate owners in reverse creation order after their
store; release surviving module owners in reverse order at module end.
Keep existing retention for view/pointer escape and for laundering. Consume
these lists in the emitter instead of registering owners during C rendering.
Do not treat every lifetime defect on the board as permission to shorten
retention.

**Initializer interface (task 4.2.10; AI — delegated by --auto-design,
adopting the ST-05 author's proposal).** `SlotId { module, global,
occurrence, slot }` (occurrence in source pre-order, slots numbered from zero
per occurrence); `SlotKind::{Retained, Adopted, Owned}`;
`SlotOrigin::{Binding, Residual, Pin}`; `InitSlot { id, origin, kind, span,
ty, recipe }`; `InitCall { span, kind: CallKind::{Named, Indirect, Closure},
receiver_offset, modes }`; `InitializerPlan::{slots(), releases(), calls()}`
and `ActionPlan::module_releases(module)`. Invariants: slot ids unique, every
`Owned` slot released exactly once by a recipe of its own type, `Retained`
and `Adopted` never released. Positions taken: a taken argument with no C
binding still has an `Adopted` slot; a projection of a fresh call result
(`mkPair(5, 6).n`) is a `Residual`; the #110 inner temporary is neither
`Owned` nor `Adopted`; a closure call is a lambda called in place (a stored
lambda is `Indirect`); a template source has an `Owned` source slot and an
`Adopted` text slot on one occurrence, the text `Retained` at a view
destination and `Owned` (released before its source) otherwise. Pin
destinations, guards, field transfers and clearing are compared through the
shadow events, not this interface. Added at implementation:
`ActionPlan::initializers()` is in initialization order (modules by
dependency, bindings in the order the init function runs them);
`InitializerPlan::registered()` lists the `Owned` slots in the order the
initializer takes them over (the module-wide numbering of the shadow
events), and `clears()` the positions of owned slots it empties (a source
moved into another owned slot, a read position a view binding keeps). The
walk lowers each initializer to a value tree and evaluates it as the init
function does (`initializers/walk.rs` and its submodules).

## Cleanup edges

AR-02 limits output changes; AR-06 governs the checks.

Record effective exits independently of drops. Include normal exits without
a marker at parameter fallthrough, switch clause completion and C-style
loop termination (`own.rs:1326`, `own/statements.rs:1905`, `own/loops.rs:460`).
Capture the actual builder location before popping the scope; do not duplicate
an existing exit or create one after a terminator. On every exit, including
`ScopeEnd` and `ScopeExit`,
bind the reached registrations in descending shared order and the actual
outer continuation. Preserve loop-inline cleanup, `break`/`continue` floors
and the active deferred copy's remaining prefix. Evaluate and save a return
before its temp and scope cleanup. Replacing a pending owned result must
release it; a deferred non-return edge can supersede a return. Resume only
the older registrations. Route #303 exits around unreached defers using
the reached registration entry or the existing inline path. Never link to
a sibling's defer just because its label sorts next. Only modify affected
paths; keep empty null-safe drops and unaffected cleanup shapes.

Phase 4 reading (auto-design, AR-02 "only necessary changes"): an exit's
planned cleanup runs the reached `defer` blocks only, and releases every
drop its scope registers, in reverse registration order. A drop registered
past the exit holds an empty slot on that path, so its null-safe release
frees nothing; planning only the reached drops would change the shared
ladder C of nearly every early exit (2,034 shadow differences across the
corpus) without changing behavior.

Plan pending-result release **sites** in the existing region and copy
traversal order (`control.rs:88–118`, `cleanup.rs:693–705`). For an owning
result with a result variable, a deferred store releases first and arms
subsequent ordinary stores. Any defer with an out-edge arms all ordinary
stores from the start. Reset the prior-store flag per body and per walk.
This determines emitted null-safe calls, not whether a value is live on a
specific path. Check liveness separately at execution time in the verifier.
For ordinary returns emit the operand guards before the superseded-result
release and then store (`cleanup.rs:452–459`). For fixed arrays, literals
and per-arm conditionals release before the destination fill
(`cleanup.rs:385–390,583–585,624–626,661–663`).
For #304 use the normal clause edge, never direct dispatch to the next
label. For #305 distinguish the condition-false edge from a break reaching
the same block. A flat loop's break is a plain jump to the same exit as
the false condition (`control.rs:296–339`). Both paths need the shared
initializer release if neither has run it inline. A structured break
already runs it inline; never repeat that cleanup. Preserve the initializer
on continue and keep #134 separate.

## Switch (AR-04, AR-05)

After the comparison gate, render the checked steps in both printer walks.
Remove `needs_drop`, `emits_drop`, `duplicable`, `deleter_identities`,
`DeleterRef` and its members from backend reach. Remove redundant graph,
specialization and lifetime access where unused. Update `backend/ALLOWLIST`
by exact name and kind, with additions tagged `ir` only. Test support
receives prepared recipes including the forced variant, not a back door to
classification. ST-06/07 are pre-switch evidence. Verify ST-04/05, ST-11/12
and the post-switch comparisons in 03-03.

## Phase 3 interface (runtime, AR-04)

Recorded at phase 3 start so the specification tests and the implementation
share one contract. Module `clc_front::ir::actions` (`clc::ir::actions`).

- `plan(loaded, sema, ownership, program, forced) -> Result<ActionPlan,
  PlanningError>` runs after `concrete::prepare`, in every build mode, with
  `forced` the `CLORRAINE_FORCE_DROP_HELPERS=1` choice. The driver calls it
  before emission; an `Err` is an internal compiler error (panic, exit 101, no
  `-o` file). The printer does not read the plan until phase 6; phase 4
  compares it with the printer's own decisions.
- `ActionPlan::bodies()` is parallel to `ConcreteProgram::bodies()`.
  `BodyPlan::operations(site)` returns the ordered operations at one
  `OperandSite`: a statement or terminator (empty path) or a nested
  materialization (its operand path). `BodyPlan::sites()` lists every planned
  site in site order. A site with an ownership decision always has an entry;
  an explicit `NoWork` is distinct from a missing entry.
- `Operation` (ordered): `Release { target, recipe }` (null-safe release that
  empties), `Clear { target }` (empty a transferred source), `SaveOld { slot,
  target }` / `ReleaseSaved { slot, recipe }`, `Stage { slot }` (evaluate the
  new value before the release), `Store { target, transfer }`,
  `CompareAddresses { target, source }` (a runtime self-store guard),
  `NoWork`. A `target` is a place, a temporary, a saved slot, or the pointee
  a value addresses. Save slots are numbered from zero within the site.
- `Recipe` (by `RecipeId` in `ActionPlan::recipes()`): `Handle { deleter }`
  (`Builtin`, `Native { module, name }`, `Ffi { name }`), `Box { element }`,
  `Struct { ty, fields }` (only fields with work, declaration order),
  `FixedArray { ty, extents, element }`, `Growable { ty, element }` (`None`
  when the elements need no release). Each recipe also records `helper`
  (the helper key when the type is released through a generated helper) and
  `expression` (whether an inline expression form exists). The helper
  inventory (`ActionPlan::helpers()`) lists struct and array helpers by key,
  identical to the printer's plan in both helper modes.
- `BodyPlan::parameter_forms()` gives `ByValue` or `ByPointer` for every
  concrete formal and `BodyPlan::hidden_result()` the hidden fixed-array
  result, matching the printer's prototype, body and call spelling; the free
  `parameter_form(types, ty, mode)` answers the same for an indirect
  signature or a call site.
- A decision that cannot be made (a release or emptying whose concrete type
  is unresolved, a recipe for an unknown type, a handle with no nameable
  deleter) is a `PlanningError` naming the function or initializer and the
  site, in debug and release.
- Amended at the phase 3 checkpoint (review RV-001): a store, move,
  emptying, discard, materialization or result-continuation decision on a
  slot whose **recorded** type is already unknown, with no type parameter in
  either type and no type-parameter origin (the slot is not reached through
  a binding, temporary or value the declaration typed with a type
  parameter), is a typing gap and plans `NoWork`, as the printer's
  `needs_drop(unknown) == false` does (an imported enum member is typed
  unknown by sema). Explicit releases (`Drop`, `ReleaseTemp`, return
  releases) of an unknown type stay errors.
- Amended at the phase 3 checkpoint (review RV-002): an owned conditional's
  per-arm work is `BodyPlan::conditional(site) -> Option<&ConditionalPlan>`,
  keyed by the conditional's own operand site. `ConditionalPlan { arms,
  consumed_range }` lists every leaf arm (nested conditionals flattened, arm
  paths extended by 1 then / 2 else) as `ArmPlan { arm, entry, operations }`
  with `ArmEntry::{Transfer, Restore, RestoreWhenSameAddress}`; an arm's
  operations (its store and the emptying of its own sources) run only on the
  path that chose it, and may name the enclosing site's save slot.
  `consumed_range` says a `take` inside the conditional may consume part of
  the saved destination, whose consumed range is emptied before the save is
  released. The enclosing site lists the store as a whole: `SaveOld{0}`,
  `Store`, `ReleaseSaved{0}` for an owned conditional store.
- `CompareAddresses` on an equal pair runs nothing that follows, except that
  a save slot the following operations would release is emptied instead.
- Fixed-array replacement that may read the destination: an array
  literal is staged first (`Stage{0}`, `SaveOld{1}`, `Store`,
  `Clear{Saved(0)}`, `ReleaseSaved{1}`), with no address comparison, because
  its elements are evaluated before the old bytes are saved. Any other
  self-reading value (a raw read, an alias) saves, stores, compares the
  source and destination addresses, then empties its sources and releases
  the save: equal addresses skip the emptying and empty the duplicate save
  instead (memory audit: emptying first would destroy a self-move). With a save,
  every arm of an owned conditional that may be the destination through
  another spelling (a projected arm into an element, any storage arm into a
  fixed array, a raw-pointer read) is `RestoreWhenSameAddress`.

## Inventory coverage (phase 3 checkpoint)

Every ownership row of the [02 decision inventory](02-current-state.md#decision-inventory)
maps to a planned decision. Rendering-only rows stay in the printer; the
shadow comparison in phase 4 checks each planned decision against the event
the printer actually commits.

| 02 rows | Planned decision | Module |
|---|---|---|
| function.rs 612 | none: unread-local marker is rendering | — |
| function.rs 888–930 | `CompareAddresses`, identical-place `NoWork`, `Clear` | `stores.rs` `plan_move` |
| function.rs 1029–1037 | pointee `SaveOld`/`ReleaseSaved` or `Release`, `CompareAddresses` | `stores.rs` `plan_store_pointer` |
| function.rs 1162–1276, 2640, 2657 | discard destination `Release` (literal with a store-only field, fixed-array call or closure call, fresh fixed-array arm, fresh struct conditional); a struct conditional whose arms can both be stored plans each arm's store into the destination (a literal arm that needs stores field by field, its owned conditional fields saved per field) before the release; owning place arm stays a read | `discards.rs`, `conditionals.rs` |
| function.rs 1405 | none: the lowering binds every owning statement-call result to a temporary, so a result-less call owns nothing | `stores.rs` `plan_call` |
| function.rs 1669, 1919, 2226–2523, 3236–3358 | old-value `Release`, `Stage`, `SaveOld`/`ReleaseSaved`, fixed-array and conditional replacement, literal-field pointee `Clear` | `stores.rs` `plan_assign` |
| function.rs 2014–2146, 3021–3025, 3378–4063, 4378–4632 | place, field, pointee and arm `Clear` lists; consumed `take` sources | `stores.rs` `source_clears`, `plan_move_out`, `plan_move_out_value` |
| guards.rs 189–498, 1058–1633, 1962–2106 | refill `Release` of the previous occupant, adopting `Store` without release, guarded move-out `Clear` | `temps.rs` `plan_materialize` |
| program.rs 1621–4309 (initializers) | retention, occurrence types and recipes, named-call modes | `initializers.rs` |
| cleanup.rs 407–563 | returned-source `Clear`, return temporaries `Release` | `exits.rs` `plan_return` |
| cleanup.rs 694 | `ResultContinuation` (`Always` / `AfterDeferredStore`) | `exits.rs` `plan_result_continuation` |
| cleanup.rs 42–112 (parallel) | reached-prefix `ExitCleanup` per exit (#303 shapes) | `exits.rs` `plan_cleanups` |
| drop.rs 143–328, 551–573, 611–624 | recipes, deleter identity, helper inventory, expression flag | `recipes.rs` |
| drop.rs 344–355 | predicate retirement — phase 6 | — |
| types.rs/calls.rs `duplicable` (parallel) | `ParameterForm`, `hidden_result` | `actions.rs` |

Open items carried to later phases, not gaps in the plan's vocabulary:
the full initializer plan (pins, residuals, field transfers and release
order, `program.rs:1221–5167`) and its ST-05 rows move to task 4.2.10, which
builds it against the printer's instrumented initializer events;
indirect and closure argument modes in initializers (phase 4 comparison);
capture registrations, borrow-element aliases and defer ranges as origin
records (phase 5, from the phase 2 review); the `AfterDeferredStore` gate
depends on the printer's emission order, which the phase 4 comparison pins.

### Initializer value-shape questions (ruling at 6.2.4)

The emitter's initializer pins, call modes, emptyings and conditional saves
read the plan's per-occurrence records (`pins`, `unpinned`, `InitCall`
modes, `emptyings`, released saves). About nineteen value-shape questions
(whether a literal stays one C literal or is stored field by field, whether an
early field store or view element binds a copy, whether a template binds,
whether a literal field or arm moves on, the owned fixed-array store path,
take captures, and the fixed-array conditional store's arms) read
`InitializerPlan::release_at(occurrence)`: the release recipe the plan binds to
that expression. This is accepted because it is bound to an occurrence the
plan walked, not indexed by type, and the verifier checks it independently
(a recipe exists exactly when the expression's type owns storage, and is of
that type); the backend cannot ask about an expression the plan did not see.
A per-type ownership table (`owns`) was removed at the same step.

### Type-indexed recipe lookup and RD-02 AC3 (ruling at the phase 6 review)

AC3 forbids a facade accessor that computes the same answer as a drop
predicate. `ActionPlan::recipe_of(type)` did (`recipe_of(ty).is_some()` is
`needs_drop(ty)`), so it is removed from the facade: box helper bodies use the
box recipe's element id, the initializer store core uses the occurrence's
planned record, a fresh array-literal field reads what its part's plan names,
and test support computes from the plan's own recipe list. Every release
spells the recipe its operation or record names.

`InitializerPlan::release_at(occurrence)` stays (see the value-shape ruling
above): it answers for one expression the plan walked, so the backend cannot
ask it about a type, a generic parameter or an expression the plan did not
see, and the verifier checks each record against that expression's type.
It does not let the backend reclassify drops or source emptying, which is
the purpose of AC3.
