# Drop helpers: Deep type walks

> **Document**: 03-06-drop-helpers.md
> **Parent**: [Index](00-index.md)

## Overview

Emitted drop code becomes linear in the size of the type graph (FR-9, AR-7). A struct type, or a
large fixed array, whose inline drop would exceed a threshold is released through one generated
`static` helper. Every other drop stays inline, as today, so existing programs emit byte-identical C
(AR-21). A test-only switch forces helpers everywhere so the helper path is exercised by the full
suites (AR-22).

## Architecture

### Current Architecture
Drops are inline field paths at every site, and fixed arrays are unrolled per element (02 §Drop
emission, Gap 6).

### Proposed Changes
1. **Cost fact, bottom-up on the engine.** For each struct type that owns a droppable value (a
   declaration, or a concrete instance reached by the emitter):
   - `leaves(S)`: the sum over its droppable fields. A field whose type has its own helper counts 1;
     otherwise it counts `leaves(field)`. A fixed array counts `extent × leaves(element)`, or 1 when
     it is emitted as a loop.
   - `depth(S)`: 1 + the largest `depth` among its inline droppable fields.
   - `S` **gets a helper** when `leaves(S) > K` or `depth(S) > D`.
   - A fixed array is emitted as a **loop** when `extent × leaves(element) > K`.

   The decision is made per type before emission, so names can be reserved (step 3).
2. **K and D by measurement.** K and D are the smallest values for which the base/head emitted-C
   diff is empty for the spec corpus, `examples/`, `benchmarks/`, and the stdlib on all four
   profiles. They must also keep every emitted line under 4,095 characters for any type. The
   measurement and the chosen values are recorded in this document before the phase's
   implementation task closes (AR-7).
3. **Helpers.**
   - **Form:** `static inline void cl_drop__{type_key}({C type} *p)`. It releases every owned leaf
     through `p` in today's field order and leaves each released place empty, which is the
     invariant at `codegen/drop.rs:16-31`. A nested type with its own helper is released by
     calling that helper.
   - **Emission:** like the `Box` helpers (`codegen/program.rs:792-823`): prototypes first, then
     bodies, in struct-unit order.
   - **Names:** reserved in `generated_helper_symbols` (`:5499-5505`), so an `ffi` declaration that
     spells one is E11101, as for the `Box` helpers.
4. **Fixed-array loops.** Above the threshold, a fixed-array drop becomes a `for` loop over the
   elements that releases each one inline or through its helper. Multi-extent arrays nest one loop
   per extent.
5. **Expression form.** `drop_expr_text` calls the helper as a comma-expression operand where it
   inlines today. Every case that answers "no expression form" today (`None`, for example a growable
   array element that needs drops, `drop.rs:179-183`) keeps that answer, so the threshold changes
   layout only, never behavior (AR-7).
6. **Forced switch.** When the environment variable `CLORRAINE_FORCE_DROP_HELPERS=1` is set, the
   emitter uses K = 0 and D = 0, so every droppable struct and fixed array uses a helper or a loop.
   - The variable is undocumented and read only by the emitter.
   - A new `make drop-helpers` leg runs the run, corpus, and run-fault suites and `fuzz-smoke` with
     the variable set, under ASan.
   - `make corpus-amiga` and `run-fault-amiga` also run in forced mode on hosted-amiga and
     hosted-amiga-13 (AR-22).
   - `make verify` includes the leg.
7. **Profiles.** The helpers are plain C99 and use no runtime function that is not already called
   inline, so the 68000 cost is one call per drop site only where the threshold is crossed. Small
   types stay inline (AR-7).

## Implementation Details

### New Functions/Methods
- `codegen/drop.rs`: `drop_helper_plan(&self) -> DropHelperPlan` (types with helpers, arrays as
  loops), `emit_drop_helpers`, `helper_call`.
- `facts/defs.rs`: the cost fact (`leaves`, `depth`) as an engine fold (an integer fold, not a
  boolean fact; it uses the same components and order).

### Integration Points
- `codegen/drop.rs` (inline paths consult the plan), `codegen/program.rs` (emission and name
  reservation), `Makefile` (`drop-helpers` leg, `verify`), `docker/scripts` if the leg needs a
  runner script.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
|---|---|---|
| A corpus program crosses the chosen K or D | Raise K or D; the emission diff must stay empty | AR-7, AR-21 |
| An `ffi` declaration spells a helper name the program emits | E11101, as for the `Box` helpers; a known-limitations row | AR-7, AR-25 |
| Forced mode changes a program's output or sanitizer result | Defect in the helper path | AR-22 |

## Testing Requirements
- ST-55..ST-58 in [07](07-testing-strategy.md).
- Unit and impl pins:
  - the helper text for a small type in forced mode;
  - the loop form;
  - the name reservation;
  - the expression form's `None` cases unchanged;
  - an emitted-size bound on diamonds and long chains.
