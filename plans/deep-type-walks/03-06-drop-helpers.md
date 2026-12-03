# Drop helpers and struct order: Deep type walks

> **Document**: 03-06-drop-helpers.md
> **Parent**: [Index](00-index.md)

## Overview

Emitted drop code becomes linear in the size of the type graph (FR-9, AR-7). A struct type whose
inline drop would exceed a threshold is released through one generated `static` helper, and a fixed
array above the threshold through one generated array helper. Every other drop stays inline, as
today, so the emission set emits byte-identical C (AR-21). A test-only switch forces helpers
everywhere so the helper path is exercised by the full suites (AR-22). The emitter's struct
definition order becomes linear with today's order kept (FR-14, AR-29).

## Architecture

### Current Architecture
Drops are inline field paths at every site, and fixed arrays are unrolled per element (02 §Drop
emission, Gap 6). The `Box` helpers are emitted in one block after the struct definitions
(`codegen.rs:862-866`), sorted by element key, every prototype pair first and then the bodies
(`codegen/program.rs:792-823`). Struct definitions are ordered by `order_struct_units`
(`codegen/program.rs:5654`), which repeats passes until nothing changes (02 Gap 7).

### Proposed Changes
1. **Cost, in the emitter.** For each concrete droppable type the emitter reaches (struct units,
   `Box` elements, fixed arrays, and the types of drop sites), an explicit-stack post-order memoized
   per concrete type computes:
   - `leaves(S)`: the sum over its droppable fields (gated by `needs_drop`, as the drop family is).
     A field whose type has its own helper counts 1; otherwise it counts `leaves(field)`. A fixed
     array counts `extent × leaves(element)`, or 1 when it has an array helper;
   - `depth(S)`: 1 + the largest `depth` among its inline droppable fields;
   - `no_expression(S)`: whether some inline droppable path reaches a growable `Array<T>` whose
     element needs a drop (today's `None`, `drop.rs:179-183`).

   `S` **gets a helper** when `leaves(S) > K` or `depth(S) > D`; a fixed array gets an **array
   helper** when `extent × leaves(element) > K`. The decisions are made for all types before
   emission, so names can be reserved (step 4). The pass runs in the emitter because the concrete
   instances exist only after the ownership stage and K, D, and the forced switch are emitter
   state; it does not depend on the struct-unit order (AR-7, refined by PF-014).
2. **K and D by measurement.** K and D are the smallest values for which the base/head emitted-C
   diff over the emission set (01 §Compatibility) is empty, measured once helper emission, array
   helpers, and the forced switch exist (task 6.2.5). The measurement and the chosen values are
   recorded in this document. Every drop statement and drop expression then covers at most K leaves
   of at most D hops, so a drop's emitted line length no longer grows with the type graph; the
   measured values must also keep every emitted drop line of the ST shapes under C99's 4,095
   characters.
3. **Helpers.**
   - *Amended by the Phase 6 review (SR-801..SR-803):* every helper returns `int` 0 and its parameter
     is the reserved `__cl_p`; the array helper takes the decayed array (`E *__cl_p`, or
     `E (*__cl_p)[M]…` for more than one extent) and is called with the place unadorned, because a C
     array parameter is already a pointer; the expression form is the bare call.
   - **Struct helper:** `static inline void cl_drop__{type_key}({C type} *p)` releases every owned
     leaf through `p` in today's field order and leaves each released place empty, the invariant at
     `codegen/drop.rs:16-31`. A nested type with its own helper is released by calling that helper.
   - **Array helper:** `static inline void cl_drop_arr__{type_key}({element C type} (*p)[N]…)`
     releases the elements with one `while` loop per extent, each element inline or through its
     struct helper.
   - **Emission:** one helper block after the struct definitions, replacing today's `Box` block:
     first every prototype (the `Box` allocation and drop helpers, the struct helpers, the array
     helpers), then every body, each kind in key order, so helpers that call each other (`Box`
     helper → struct helper → `Box` helper for `struct T { l: Box<T>?; }`) are valid C99. Without
     drop or array helpers the block is byte-identical to today's `Box` block.
4. **Names.** Every emitted helper name is reserved in `generated_helper_symbols`
   (`codegen/program.rs:5499-5505`), so an `ffi` declaration that spells one is E11101, as for the
   `Box` helpers. The prefixes `cl_drop__` and `cl_drop_arr__` join `GENERATED_HELPER_FAMILIES`
   (`codegen.rs:1641-1645`), so a user symbol (for example a generic `drop<T>` instance,
   `cl_drop__S`) is renamed the same way whether or not a helper exists, and changing K, D, or the
   forced switch never renames a user symbol. No program in the emission set declares such a
   symbol.
5. **Expression form** *(amended by the Phase 6 review: the helper returns `int` 0, so the form is the bare call `cl_drop__K(&(place))`, and an array helper takes the place unadorned)*. `drop_expr_text` calls a helper as a comma-expression operand where it
   inlines today: `(cl_drop__K(&(place)), 0)`, and an array above the threshold uses its array
   helper the same way. Every case that answers "no expression form" today (`None`) keeps that
   answer, through `no_expression`, so the threshold changes layout only, never behavior (AR-7).
6. **Forced switch.** When the environment variable `CLORRAINE_FORCE_DROP_HELPERS=1` is set, the
   emitter uses K = 0 and D = 0, so every droppable struct and fixed array uses a helper.
   - The variable is undocumented and read only by the emitter.
   - `make drop-helpers` runs `docker/scripts/drop-helpers.sh`, modelled on
     `docker/scripts/asan-suite.sh:30-43`: it installs a temporary `cc` wrapper that adds
     `-fsanitize=address -fno-omit-frame-pointer -no-pie` to the C99 program builds only (not to the
     Rust link), sets the switch and `ASAN_OPTIONS=detect_leaks=1` (`detect_leaks=0` for
     `run_fault_spec_test`, whose faults skip cleanup by design), proves ASan is active with a probe
     that must fire, runs `codegen_run_spec_test`, `corpus_spec_test`, `array_value_integrity_spec_test`, `deep_type_walks_spec_test` (added by the Phase 6 review), and `run_fault_spec_test`
     unchanged, then `fuzz-smoke` with the switch. The spec suites stay untouched; a leak fails
     their exit-code asserts.
   - The switch is passed into the container through the Makefile's `PASSTHROUGH`.
   - `make corpus-amiga` and `run-fault-amiga` also run in forced mode on hosted-amiga and
     hosted-amiga-13 (AR-22).
   - `make verify` includes the leg.
7. **Profiles.** The helpers are plain C99 and use no runtime function that is not already called
   inline, so the 68000 cost is one call per drop site only where the threshold is crossed. Small
   types stay inline (AR-7).
8. **Struct emission order (AR-29, #171).** `order_struct_units` is replaced by a linear pass that keeps
   today's order exactly. Today a unit is emitted in the first pass in which all its dependencies
   are defined, counting those defined earlier in the same pass. So its pass number is
   `pass(u) = max(1, max over dependencies d of pass(d) + [d comes after u in the input])`, over
   the dependencies that are other units (today's code skips a self-dependency and a symbol that is
   not a unit, `codegen/program.rs:5664`). The
   pass computes each unit's number in one dependency-order traversal (the shared iterative SCC
   routine), then sorts by (pass, input index). Units that are never ready keep today's tail, in
   input order (a valid program has none). `struct_units()` is computed once per emission and reused
   by `generated_helper_symbols`, the forward typedefs, the definitions, and the cost pass.

### Measured K and D (task 6.2.5)
The cost pass was run over the emission set (196 programs, four profiles) with no bound, recording
the largest inline drop of any struct or fixed array that is not on a growable-array cycle:
- **largest leaf count: 12** (a fixed array in `examples/robustness/protocol/menu-limits.clo`, both
  Amiga profiles); **largest struct depth: 1** (no struct in the set releases a nested owning
  struct).
- Every K ≥ 12 and D ≥ 1 therefore keeps the emission diff empty. The smallest pair (12, 1) would
  release almost every two-level owning struct of a user program through a helper call, which is
  the "helpers for every struct" option AR-7 rejected and contradicts point 7 above ("small types
  stay inline"). The emitter uses **K = 64, D = 32** (AR-37): both clear the measured maxima, keep
  every inline drop to at most 64 leaves of at most 32 hops (a helper body is at most 64 leaves per
  field, still linear in the type graph), and keep every drop
  line of the ST shapes under 4,095 characters (ST-57's longest line passes).
- The emission diff over the set is empty with K = 64, D = 32 (`c-diffs=0 diag-diffs=0`).

## Implementation Details

### New Functions/Methods
- `codegen/drop.rs`: `drop_helper_plan(&self) -> DropHelperPlan` (the cost pass: types with
  helpers, arrays with helpers, `no_expression`), `emit_drop_helpers`, `helper_call`.
- `codegen/program.rs`: the helper block (prototypes, then bodies) replacing `emit_box_helpers`'s
  layout, and the linear `order_struct_units`.
- `codegen.rs`: the two helper prefixes.
- `docker/scripts/drop-helpers.sh`.

### Integration Points
- `codegen/drop.rs` (inline paths consult the plan), `codegen/program.rs` (emission, name
  reservation, struct order), `codegen.rs` (`GENERATED_HELPER_FAMILIES`), `Makefile`
  (`drop-helpers` leg, `PASSTHROUGH`, `verify`), `docker/scripts/drop-helpers.sh`, `AGENTS.md`.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| A program of the emission set crosses the chosen K or D | Raise K or D; the emission diff must stay empty | AR-7, AR-21 |
| An `ffi` declaration spells a helper name the program emits | E11101, as for the `Box` helpers; a known-limitations row | AR-7, AR-25 |
| A user symbol starts with a helper prefix | Renamed by the helper-family rule in every mode | AR-7 |
| Forced mode changes a program's output or sanitizer result | Defect in the helper path | AR-22 |

## Testing Requirements
- ST-55..ST-58 and ST-72 in [07](07-testing-strategy.md), plus ST-11, ST-13, and ST-14.
- Unit and impl pins:
  - the helper text for a small type in forced mode, and the joint prototype block for a
    `Box`-recursive type;
  - the array helper;
  - the name reservation (E11101) and a generic user `drop<T>` keeping one symbol in normal and
    forced mode;
  - the expression form's `None` cases unchanged in forced mode;
  - an emitted-size bound on diamonds and long chains;
  - the struct order equal to the old pass's order on every program of the emission set and on
    reverse-named chains: a unit test in `codegen`, with the old pass kept as a `#[cfg(test)]`
    reference until task 7.3.1 removes it.