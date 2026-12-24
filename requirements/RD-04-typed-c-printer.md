# RD-04: Typed C printer and the `ir` crate (G4)

> **Document**: RD-04-typed-c-printer.md
> **Status**: Complete — plan `plans/typed-c-emission` (99/99 tasks; `make verify` and `make asan` passed at `5a1b20af`, 2026-12-24; the evidence per criterion is in its `05-findings.md`)
> **Created**: 2026-12-12
> **Project**: Clorraine — IR as the backend contract (#147)
> **Depends On**: RD-03
> **CodeOps Artifact Schema**: 1

---

## Feature Overview

The backend builds C from strings (764 `format!` uses in `codegen` at 2026-12-12) and still reads front-end facts through the facade. G4 makes it read only the IR and print through a small typed C tree that escapes names, keeps grouping explicit, maps `#line` from IR spans, orders declarations by dependency and bounds nesting (#45). When the facade's front-end part is empty, the IR becomes the crate `clc-ir` and the backend depends only on it, so rustc enforces the contract (#147 "done when").

> **✅ Resolved owner decisions (AR-19, 2026-12-22):** (a) **shared vocabulary split** — `clc-ir` contains the IR data/views, the pure type vocabulary and pure helpers from `types`, `Profile`, spans/`SourceMap`, diagnostic values/collector, and the core enums (`Mode`, `ScalarType`, `BinaryOp`, `UnaryOp`, `AssignOp`, `Radix`) extracted from AST/token and re-exported there; `TypeTable`, resolution, layout/facts, AST, load, parse, consts and sema stay in `clc-front`, and G4 projects the declaration/type-table facts the printer needs into IR records; (b) **65,536-level typed-C tree bound, internal error** (revised by the owner 2026-12-22 during planning; first ruled 4,096) — count nested statements, expressions and explicit grouping nodes; a deeper tree is a fixed-text internal compiler error (panic, exit 101, no C written; AR-10). The bound protects the 512 MiB compiler stack. It does not promise that accepted source cannot reach it: accepted programs reach 5,109 levels, and returning `defer` bodies add their depths. Emitted-C target limits remain with #50.

---

## Functional Requirements

### Must Have
- [x] A typed C tree (declarations, statements, expressions, types) with one printer; the backend builds C only through it; identifiers and mangled names are built by one typed constructor module; C text outside the printer is limited to the runtime shims and the C name data. (L)
- [x] The printer escapes identifiers and string literals (including the trigraph rule and `#line` path escaping the emitter applies today), keeps grouping as explicit nodes it never removes, emits `#line` from IR spans, and enforces the 65,536-level nesting bound (AR-19b), failing as an internal compiler error beyond it. (M)
- [x] **Declaration order**: declarations, including slice and function-pointer typedefs, are emitted in dependency order, so a row slice used only inside a function-pointer field builds (#198). (M)
- [x] Emitted C stays byte-identical to the G4 baseline at every step until a final switch step; the switch's C changes are listed and pinned; spec-test C fragments are preserved, and any spec-test change needs the owner's ruling per case (AR-16). (L)
- [x] The facade's front-end part is empty (AR-09); the IR and what the backend needs move to `clc-ir` (AR-19a); `clc-cbackend` depends only on `clc-ir`. (L)
- [x] #45 is closed with its vbcc `else if` finding (ASM-WS3-008) moved to #50; #198 is fixed; #50 can build on the printer. (S)
- [x] The 1% bench guard holds on m68k GCC and vbcc (AR-17) and the vamos instruction count. (M)
- [x] **Batch triage** (like AR-06): the G4 plan snapshots the G4-batch issues at its baseline (including those the release index defers as "replaced by the typed printer": #148, #221, #223, #218, #125, #151, #179, #181, #190, #178, #236, #245, and the "after G4" follow-ups #199, #203, #217, the #269 residual, #293, #295) and closes each with a test or re-batches it with a reason. (M)

### Should Have
- [x] Each backend module is converted in its own step, each step byte-identical, so a regression is bisectable.

### Won't Have (Out of Scope)
- A second backend or the IR interpreter (AR-03, #302).
- #50 itself.

---

## Technical Requirements

- The runtime shims stay C and stay in the backend.
- `clc-ir`'s content follows the AR-19a ruling: the shared vocabulary split, with declaration/type-table facts projected into IR records by G4.

---

## Integration Points

### With RD-01
- Ends the facade; replaces `clc-cbackend → clc-front` with `clc-cbackend → clc-ir`.

### With RD-03
- Prints IR whose effects and checks are statements.

---

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
|---|---|---|---|---|
| When `clc-ir` is split | G1; end of G4 | End of G4 | The facade must be empty first | AR-02, AR-09 |
| `clc-ir` content; nesting bound | Decide now; defer | Shared vocabulary split; 65,536-level tree bound with an internal-error channel | Preserves the existing type model and every measured accepted program; #50 keeps target C nesting limits | AR-19 |
| Spec-test C | Rewrite; preserve with rulings | Preserve; per-case ruling | Spec tests are the oracle | AR-16 |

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

1. [x] `compiler/cbackend/Cargo.toml` depends only on `clc-ir`; the facade module no longer exists; `clc-ir` depends on no other workspace member; `forbid(unsafe_code)` in its root.
2. [x] In `clc-cbackend`, `format!`, `write!` and `push_str` produce C only inside the printer and the identifier-constructor module; every other use (diagnostic messages, file names) is listed in the plan; down from 764 `format!` uses in `codegen`.
3. [x] Before the switch step, the emission-diff tool (base = the G4 baseline) reports 0 differences at every step; after it, every difference is in the plan's list.
4. [x] Printer unit tests: an identifier that is a C keyword is escaped; `a - (b - c)` and an explicitly grouped `(a)` keep their parentheses; a string with `"`, `\`, a newline, `??=` and a byte ≥ 0x80 is escaped as today; a `#line` path with a backslash is escaped; a tree deeper than the 65,536-level bound fails as a fixed-text internal compiler error (exit 101, no C written); `#line` maps to the IR span.
5. [x] #198's program (a row slice used only in a function-pointer field) builds under `-Werror` on host and m68k GCC.
6. [x] `make bench-compare` passes the 1% guard (m68k GCC and vbcc text size, vamos instructions); the plan closes with `make verify`.
7. [x] #45 is closed with evidence and ASM-WS3-008 is recorded on #50; every snapshotted G4-batch issue is closed with a test or re-batched with a reason.
8. [x] Security requirements verified: escaping tests pass; no new dependency.
