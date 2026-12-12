# RD-04: Typed C printer and the `ir` crate (G4)

> **Document**: RD-04-typed-c-printer.md
> **Status**: Draft
> **Created**: 2026-12-12
> **Project**: Clorraine — IR as the backend contract (#147)
> **Depends On**: RD-03
> **CodeOps Artifact Schema**: 1

---

## Feature Overview

The backend builds C from strings (764 `format!` uses in `codegen` at 2026-12-12) and still reads front-end facts. G4 makes it read only the IR and print through a small typed C tree that escapes names, parenthesizes, maps `#line` from IR spans and bounds nesting by construction (#45). When the facade's front-end part is empty, `ir` (with the types it needs) becomes its own crate and the backend depends only on it, so rustc enforces the contract (#147 "done when").

---

## Functional Requirements

### Must Have
- [ ] A typed C tree (declarations, statements, expressions, types) with one printer; the backend builds C only through it; C text outside the printer is limited to the runtime shims and the C name data. (L)
- [ ] The printer escapes identifiers and string literals, inserts parentheses from operator precedence, emits `#line` from IR spans, and bounds nesting depth. (M)
- [ ] Emitted C stays byte-identical to the G4 baseline until a final switch step; the switch's C changes (including #198's declaration order) are listed and pinned. (L)
- [ ] The facade's front-end part is empty (AR-09); `ir` and the type representation it needs move to a crate `clc-ir`; `clc-cbackend` depends only on `clc-ir`. (L)
- [ ] #45 is closed; #198 is fixed by the printer's declaration order; #50 (vbcc leg limits) can build on the printer. (S)
- [ ] The 1% bench guard holds on m68k GCC and vbcc. (M)

### Should Have
- [ ] Each backend module is converted in its own step, each step byte-identical, so a regression is bisectable.

### Won't Have (Out of Scope)
- A second backend or the IR interpreter (AR-03).
- #50 itself.

---

## Technical Requirements

- The crate split of `ir` decides where `types` lives: either `clc-ir` carries the type representation the IR needs, or the IR gets its own type representation; the choice is an owner decision in this RD's plan if it changes the front end's structure beyond moving code.
- The runtime shims stay C and stay in the backend.

---

## Integration Points

### With RD-01
- Ends the facade; replaces the `clc-cbackend → clc-front` dependency with `clc-cbackend → clc-ir`.

### With RD-03
- Prints IR whose effects are statement-level.

---

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
|---|---|---|---|---|
| When the `ir` crate is split | G1; end of G4 | End of G4 | The facade must be empty first | AR-02, AR-09 |

---

## Security Considerations

- **Data sensitivity**: N/A.
- **Input validation**: N/A — no new input.
- **Authentication & authorization**: N/A.
- **Injection risks**: the printer escapes identifiers and string literals by construction, which removes the invalid-C class of string-built output.
- **Encryption needs**: N/A.
- **Rate limiting**: N/A.
- **Infrastructure**: std-only; no new dependency (AR-11).

---

## Acceptance Criteria

1. [ ] `compiler/cbackend/Cargo.toml` depends only on `clc-ir`; the facade module no longer exists; `clc-ir` depends on no other workspace member.
2. [ ] `format!`/`push_str` building C text appears only inside the printer module of `clc-cbackend` (grep listed in the plan), down from 764 `format!` uses in `codegen`.
3. [ ] Before the switch step, a base/head emission diff (base = the G4 baseline) is empty for every step; after it, every change is in the plan's list.
4. [ ] Printer unit tests: an identifier that is a C keyword is escaped; `a - (b - c)` keeps its parentheses; a string with `"`, `\\`, newline and a byte ≥ 0x80 is escaped; nesting beyond the bound is rejected; `#line` maps to the IR span.
5. [ ] #198's program builds; `make verify` and `make bench-compare` (1% guard, m68k GCC and vbcc) pass.
6. [ ] #45 is closed with evidence.
7. [ ] Security requirements verified: escaping tests pass; no new dependency.
