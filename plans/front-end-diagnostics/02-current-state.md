# Current State: Front-End Diagnostics

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

All behavior below was reproduced on HEAD `23e8e6aa` (`target/debug/clc`, host profile unless
noted) during discovery and the coverage hunt; evidence lines are in the register notes.

## Existing Implementation

### What Exists

- **Name checks** — `sema/expr.rs` `check_name` (:138) and `check_qualified` (:814). A type
  parameter used as a value already reports `E10219` (`reject_type_param_value`, :176-187); a
  struct, enum, or `handle` name is typed through `name_type` (`sema/mod.rs:1803-1805`) and accepted.
- **Operators** — `sema/ops.rs`: `arithmetic` (:783-819) returns unknown after a report;
  `integer_result` and the shift arm (:744-763) keep the left type; `adapt_literal` (:590-602)
  releases a plain literal beside a float but lets a negated hex literal pass the default check as a
  32-bit pattern; `check_assign` (:1165-1194) routes compound forms through `binary_result` and
  judges the concrete store at `value.span`; `record_opaque_arithmetic` (:358-424) builds the one
  `OpaqueArithmetic` (`sema/mod.rs:690-702`: `function, op, span, left, right`).
- **Switch** — `sema/stmt.rs` `check_switch` (~:322) checks each label as a constant context; there
  is no duplicate check, and the emitter keeps one `default`.
- **Constants** — `consts/mod.rs`: `fold_value` (:208-239), `resolve_const_type` resolves an
  operand with `resolve_ty_with(ty, &[], …)` (:421-427), enum members fold from the members before
  them (:602-669, cached per folder at :91-94). `consts/deps.rs` `classified_references`
  (:198-234) orders literals, operators, casts, and names; other shapes fall back to recursion.
- **Sizes** — `sema/items.rs` `check_written_size` (:105-196) reports `E11202` once per cause at
  written types; `types/table.rs` `resolve_ty_folded` (:1001-1020); `types/table/sizes.rs` rewrites
  struct fields with folded extents (:494-507).
- **Instance audit** — `own/instance_check.rs`: `check_view_fields` (:1467-1497) resolves fields
  with literal-only folding; `check_fill_instances` (:1505-1527) walks each instance with its
  bindings; `check_opaque_arithmetic` judges operator availability; the typed/untyped verdict for a
  rejected operator is at :2187-2206 (unit test :2201-2205); the float-instance literal branch is in
  `check_deferred_conversions`.
- **Monomorphization** — `ir/mono.rs:23-28` (`Instance { function, args }`, no call site); the
  worklist re-walk (`own/generics.rs:823-868`) reports at body sites.

### Relevant Files

| File | Purpose |
|------|---------|
| `compiler/src/sema/{expr,ops,stmt,items,mod}.rs` | Concrete checks and the opaque records |
| `compiler/src/consts/{mod,deps}.rs` | Constant folder and dependency walker |
| `compiler/src/types/table.rs`, `types/table/sizes.rs` | Folded resolution and size graph |
| `compiler/src/own/instance_check.rs` | Per-instance diagnostic audit |
| `spec/05-statements.md` §10 and §17, `spec/14-diagnostics.md` | Switch rule; registry |
| `compiler/tests/per_instance_check_completion_spec_test.rs` | G0 suite (five shift pins change, AR-25) |
| `compiler/tests/v141_residuals_spec_test.rs` | Pins the v1.4.1 literal rule and `Color.len()` (unchanged) |
| `compiler/tests/v141_bug_batch_impl_test.rs` | Reduced-stack pattern (AR-38) |

## Gaps Identified

| Gap | Today | Issue |
|-----|-------|-------|
| Type name as a value | Accepted; C names an undeclared identifier; `len(W)` folds to `0` | #215 |
| Integer-only operator cascade | `x & 1` (bool) → `E10222` + `E10200`; `y + (x & 1)` adds a second `E10222`; `Box.len()` with a user enum → three reports | #222 |
| Negated hex beside a float | `f == -0xFFFFFFFF` accepted, compares the wrapped value | #219 |
| Duplicate labels | Accepted; C build fails (`duplicate case value`) | #167 |
| Duplicate `default` | Accepted; one body dropped silently | #228 |
| `sizeof` operand extents | `sizeof(u8[G])` measures a slice; `sizeof(T)` in `Gn<T>` measures a struct `T` | #176 |
| Const extent in a generic field | `struct V<T> { a: T[K]; }` → false `E10205` | #177 |
| Recursion through intrinsics/enums | Per-link compiler stack for const→`sizeof`/`offsetof` and const→enum→const chains | #193 |
| Unwritten too-large types | `let b = [a, a]`, `W2<Mid> {}`, generic-body types accepted with `W10004`; m68k C build fails | #172 |
| Member ordering at a float member | `c.v < 1` (`c: U`, `f64` member) accepted; `c.v + 1` already reports | #225 |
| Generic pointer arithmetic | `x + 1` at `raw i32` outside `unsafe` accepted | #226 |
| Generic compound store | `z += n` at `i8` accepted and truncates; member and element targets too | #227 |

## Dependencies

### Internal Dependencies

- Phase 2 needs the folder as it stands; Phase 3 changes the folder and must keep Phase 2's label
  folding green.
- Phase 4 adds a sema site record for generic-body sizes, judged in the instance audit; Phase 5
  adds two fields to `OpaqueArithmetic` and extends its audit. Both stay diagnostic-only.

### External Dependencies

None. Std-only Rust workspace; the pinned SDK image runs every command.

## Risks and Concerns

| Risk | Mitigation |
|------|------------|
| #177's accepted program emits C that does not build | Stop and escalate (AR-5 reopen trigger) |
| A folder change alters a folded value under the m68k layout | Emission check on four profiles (AR-39) |
| The enum-member walk creates a false cycle | Walk only the referenced member's prefix (AR-13); prefix control case in Phase 3 |
| A reduced-stack regression aborts the test binary | Accepted precedent (`v141_bug_batch_impl_test.rs`); the control case isolates the cause |
| The `sizeof` chain is slow (16.5 s at 1,000 links) | 600 links; raise the stack divisor, not the length (AR-38) |
