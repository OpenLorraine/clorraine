# Concrete bodies

## Preparation (AR-03, AR-06)

Use the successful full-analysis branch of `compiler/src/driver.rs:242`.
Construct a front-owned `ConcreteProgram` from loaded modules, semantic facts
and ownership output **before** `codegen::emit`. `Lowered` borrows the result
alongside the current views only from phase 4, when the facade and allowlist
change together. Until then keep preparation front-only in the driver and
`compiler/tests/codegen_internals_impl_test.rs`. Retain independent legacy
instance resolution until the switch.
Do not specialize during parse, incomplete editor analysis, rejected audits
or an instantiation trip. No second ownership walk over source and no changes
to the collector's limits or diagnostics.

In `compiler/front/src/ir/concrete.rs`, keep an ordered vector of bodies.
Index the existing functions by module and name (first declared record, never
a lifted function). Preserve the distinct lookups for declarations,
generic records and closure sites. Follow `program.rs:5168–5215,5597–5650`:
ordinary functions in module/item order, generic bodies in recorded order,
then lifted emissions. A concrete ID records the declaration index and
collector instance ordinal, or the lambda site and optional enclosing
instance. Use existing key spellings for symbols; never use the printed name
as semantic identity. Include empty bodies in both manifests. No function
is produced for an unused generic. A type-independent lambda uses one entry.

## Shared graph (AR-03)

Each entry references a source function index. Keep block order, edges,
spans, statement/value structure and source identifiers shared. Number slots
and nested operands once in declaration order. Use `(block, instruction or
terminator, operand path)` for operations, including projections, argument
ordinal and conditional arm. An instance stores concrete slot types, changed
operand types and actions; a missing override means the original *concrete*
type only. Never infer copyability from a missing action. An explicit no-op
is distinct from a missing decision. Reuse shared type and recipe IDs rather
than cloning deep graphs, multiplying large extents or copying each nested path.

In the front-end preparation code apply the existing instance bindings and
lifted-site stamps to parameters, result, locals, temps, projections,
captures, nested field and call types, closure signatures and generic call
arguments. Preserve recorded shapes needed by the printer separately, for
example `function.rs:860–877` (an opaque target becomes a view store).
For `W10004` preserve the frame contribution of each recorded parameter,
local and temp after substitution **before** producer-dependent refinement.
Use the existing profile sizes, unknown-size omission, sum, threshold and
diagnostic site in `function.rs:691–708`. Only declared bodies run this
check (`function.rs:203`); do not introduce a lifted-body warning or size
the refined slots.
Move function substitution and closure tagging out of `codegen.rs:947–1005`;
printer-only spelling of already concrete declaration types can remain.

Feed the same identities to the additional slice discovery pass
(`program.rs:371–457`), environment and closure declarations (`732–779`),
prototypes (`1064–1096`) and call target inference (`expr.rs:1292–1348`).
Keep the initial declaration-only slice scan, including unused declarations.
Compute each recorded call's resolved arguments once, retaining the current
inference fallback for an omitted argument and the same symbol key.

Resolve fills from assign, adopt, move, call results, materializations in
guards and nested values, pointer stores and terminators. Index producers
before following dependencies. Resolve the real base then each substituted
field, array row or iterable placeholder. A null arm takes its contextual
type. Use bounded work lists and detect dependency cycles. For every release,
emptying, helper, ownership-sensitive store or passing obligation, require
a concrete answer. Reject an unresolved or contradictory answer internally
before exposing the program, in both build modes. Do not blanket-reject
`Unknown`, invent types for unrelated expressions or change the documented
non-ownership behavior of #199, #203 and #295.

## Independent origins (AR-06)

Copy declaration identity, registration, actual scope ID (not depth), role
and promotion into front-only records while scopes exist. `own.rs:1339` and
`own/lower.rs:1976` currently omit them. Cover both ordinary and lifted
functions, generated locals, overridden capture/element bases, borrowed slots,
ordinary deleters, statement owners promoted to loop or function scope and
adopted temps. Record each registration at its program point, including
defer ranges. Move a promoted obligation with its owner; do not leave a
second statement obligation. These are inputs to verification, independent
of any `Drop`, release or clear being verified. Check ST-02/03/08–10.

Record each drain's position, floor and outstanding obligations before
`own.rs:2364–2426` pops or copies them, including conditions, early edges
and return-carried releases. Track the changes of lifetime and creation
order in `own/statement_owners.rs:111–149,228–237`. Capture argument modes
and operand identities on the lowered call before generating move-outs
(`own/call.rs:1462–1542`, `own/statements.rs:283–318`, `own/lower.rs:290–352`),
including guarded, indirect, hook, dot and pointee arguments. Associate each
with its final occurrence, even if it is materialized. Deleting a move-out
or delaying a drain must not remove or move the independent obligation.

The condition of a `do ... while` is lowered after its body. At
`own/loops.rs:221–296` capture the outstanding condition owners and
body region before `ir.rs:896–923` prepends releases to earlier returns.
Include returns inside deferred bodies. Check the obligations against
reachable continuations independently of the patched lists: the first
trip can see zero, a later trip can see a live owner. Preserve newest-first
order and deduplication by target.

Keep records on the builder so the discarded defer and loop probes in
`own.rs:1643–1693,1727–1785` restore origins together with blocks and slots.
Save and restore the outer builder across `own/lower.rs:1964–2025`; the
lifted builder owns its own records. Keep real defer lowering, including
its region, distinct from checking that body at each exit. Reused numeric
IDs must never inherit an obligation from an abandoned graph.

## Phase 2 interface (runtime, AR-03)

Recorded at phase 2 start so the specification tests and the implementation
share one contract. Module `clc_front::ir::concrete` (`clc::ir::concrete`).

- `prepare(loaded, sema, ownership) -> Result<ConcreteProgram, PreparationError>`
  runs only on a diagnostics-clean full analysis. The driver calls it after
  analysis and before `codegen::emit` in every build mode; an `Err` is an
  internal compiler error (panic, exit 101, no `-o` file). Legacy emission is
  unchanged and does not read the result until phase 4.
- `ConcreteProgram::bodies()` lists every emitted body once, in emission
  order: non-generic declared functions in module and item order, then generic
  instances in recorded order, then lifted lambdas in ownership order (one
  shared body, or one per recorded enclosing specialization). An unused
  generic has no body.
- `ConcreteBody`: `origin()` (`Declared { module, name }`,
  `Instance { module, name, ordinal }`, `Lifted { site, enclosing }` where
  `enclosing` is the enclosing instance's symbol key when specialized);
  `function()` is the index of the shared graph in `ownership.functions`
  (instances of one declaration share it); `key()` is the existing symbol key
  (`None` for declared and shared lifted bodies); `bindings()`; the concrete
  `param_types()`, `return_type()`, `local_types()` and `temp_types()`
  (substituted, closure types tagged with the instance, opaque temps resolved
  from their producers where the existing printer resolves them); and
  `operand_type(OperandSite)` for an operand whose concrete type differs
  from its recorded one.
- `prepare_body(types, function, bindings, key)` prepares one hand-built
  graph. A parameter, return, local or temp whose substituted type still
  names a type parameter is a `PreparationError` naming the function and the
  slot, in debug and release. An `Unknown` temp with no resolving producer
  stays `Unknown` here; phase 3 requires an answer only where an operation
  needs one.
