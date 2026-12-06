# Path Resolution: Per-Instance Check Completion

> **Parent**: [Index](00-index.md)

## Local origins (#199)

An inferred binding takes its type from its initializer (`spec/05-statements.md`
§3). When an unknown inferred local is initialized from a recorded opaque member
projection, keep that projection's identity as diagnostic-only type provenance
on the binding. Resolve it through the bounded projection mechanism. Record later
member reads through this local in both the qualified-name chain (`d.v`) and the
postfix member checker (`(d).v`). Use the lexical binding identity rather than
the written name alone. An unresolved initializer adds no report.

Leave the raw-cast value origin alone: `set_binding_origin` can update it on
assignment. Assignment, even inside a branch or loop, does not overwrite the
initializer's type provenance. The diagnostic resolver does not use the raw-cast
conditional resolver's Box-first verdict as a type join. This work does not
change the local's type in lowering or C emission (AR-8, AR-13, AR-25; PF-001).

## Member and index steps (#203)

The existing flat member list and one unsafe flag cannot represent an intervening
index or a wrapper on only part of the expression (`compiler/src/own/instance_check.rs:2168`).
Record a member or index step with its source span and lexical unsafe context.
An `unsafe` wrapper changes the context of its inner expression only; it confers
no permission on an outer access. Reuse existing member and index type rules
(AR-3, AR-9).

Walk from the substituted base to the final read. An index resolves the element
type; the next member check uses that element as its owner. Preserve existing
raw-index diagnostics where they apply. For a member access, preserve concrete
ordering: `(unsafe c.v).w` reports `E10212` when `w` is missing, and
`(unsafe c.v).v` reports `E10600` when `v` exists on a raw pointee. Suppress
dependent member-use and conversion reports on failed paths. Match the complete
read identity, including its end span, instead of matching the start and final
name; `c.v` and `c.v[1].v` can share both (AR-9).

Keep all consumers of projection types consistent: direct path checks, destination
checks, conditionals, arithmetic, comparisons, and deferred literal conversions.
An unresolved step must not fall through to a shorter prefix's type. Use the
existing emitter for the accepted indexed-member case (AR-14).

## Dot-call diagnostics (#203)

Record one duty for an opaque member receiver on each of the two call routes in
`compiler/src/sema/call.rs`:

- **Qualified name (`c.v.get()`):** capture the receiver-only projection just
  after `qualified_receiver_type` when `opaque_receiver` is set (`:231–235`).
  The unknown receiver bypasses `check_dot_call` (`:290–302`). Keep the fallback
  that strips the final callee name from the ordinary member projection
  (`drop_dot_call_member`, `:399–402`); only the call duty judges the final name.
- **Postfix member (`(c.v).get()`):** capture the base projection after
  `check_value(base, None)` on the `ExprKind::Member` route (`:94–96`).

Use the same duty and instance lookup for both routes. Capture the owning
function and caller module, receiver projection, written name, and source span.
Apply the concrete lookup order (`sema/call.rs:1645–1698`) once the receiver is
substituted: check fields first, then the `Array` route, caller-visible free
functions, exports from the resolved struct's module (or same-module functions),
and intrinsic routes. Reuse existing table, export and visibility queries.

Report `E10309` for a non-callable field, even when a free function has the
same name. Report `E10212` only when the field is absent and every concrete route
is known to have no receiver-taking candidate. A callable field, a candidate, or
an unresolved identity or visibility result adds no new report. Do not infer
missing generic arguments, change call lowering, or create instances
(AR-10, AR-26; PF-004).

## Tests

[Testing strategy](07-testing-strategy.md): ST-22, ST-24–ST-28, ST-30, ST-36–ST-38,
ST-43–ST-45, ST-47, and ST-48.
Private resolver tests live in the source module that owns the resolver.
