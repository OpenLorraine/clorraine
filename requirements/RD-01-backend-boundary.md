# RD-01: Backend boundary (G1)

> **Document**: RD-01-backend-boundary.md
> **Status**: Draft
> **Created**: 2026-12-12
> **Project**: Clorraine — IR as the backend contract (#147)
> **Depends On**: —
> **CodeOps Artifact Schema**: 1

---

## Feature Overview

Today the C emitter is a module of the one `clc` crate and reaches into 15 other modules (`ast` 72 references, `types` 55, `ir` 28, and `sema`, `own`, `load`, `init_graph`, `borrow`, `analysis`, `consts` among them), mostly through fields and methods of the front-end outputs it is handed. G1 makes that reach visible and enforced: the backend moves into its own crate that can see the front end only through one facade module, so every later phase shrinks a list the compiler checks instead of a convention. G1 changes no behavior (AR-08).

---

## Functional Requirements

### Must Have
- [ ] The workspace has three members (AR-07): `clc` (`compiler/`, library name `clc`, binaries `clc`, `clorraine`, `clorraine-lsp`, and the driver, `clorraine` commands, LSP and docgen), `clc-front` (`compiler/front/`: lexing through ownership, `ir`, `types`, profiles and diagnostics), and `clc-cbackend` (`compiler/cbackend/`: the C emitter, its C name data `c_names.txt`/`c_macros.txt`/`c_decls.txt`/`c_builtins.txt`, and the C runtime shims). (M)
- [ ] `clc-cbackend` depends on `clc-front` only (and std); `clc-front` depends on no workspace member; `clc` depends on both. (S)
- [ ] `clc-cbackend` reaches the front end only through one facade module of `clc-front` (AR-02): every `clc_front::` path in `clc-cbackend` starts with the facade's path, and the facade re-exports exactly the items, fields and methods the backend uses; front-end items outside the facade are not visible to the backend where rustc privacy can express it, and a boundary test rejects any other `clc_front::` path. (L)
- [ ] The facade is the allowlist: a checked-in record lists its items, split into `ir` items and front-end items, with their counts; a test fails when the front-end part grows (AR-09). (S)
- [ ] No observable change (AR-08): emitted C byte-identical on `host`, `hosted-amiga`, `hosted-amiga-13` and `freestanding`; identical `clc` and `clorraine` output, exit codes and diagnostics; identical LSP responses and docgen output; the release assets keep their names and layout. (M)
- [ ] The workspace stays std-only with no build scripts; the Windows cross build and `make dist` keep working (AR-11). (S)
- [ ] Existing tests keep their `clc::…` imports working through the top crate's re-exports; spec suites are unchanged. (S)

### Should Have
- [ ] The facade groups its re-exports by front-end source (`ast`, `types`, `ir`, `sema`, `own`, …) so each later phase can remove a group at a time. (S)
- [ ] The record of the facade states, per front-end item, which later phase is expected to remove it (RD-02, RD-03 or RD-04). (S)

### Won't Have (Out of Scope)
- Shrinking the facade beyond moving code (RD-02–RD-04 do that).
- A separate `ir` or `types` crate (RD-04, AR-02).
- Any change to emitted C, diagnostics or IR shape.
- The IR interpreter (AR-03).

---

## Technical Requirements

### Crate layout and visibility
- The runtime shim texts and the C name data move with the backend; the front end keeps the `Profile` enum and everything the checker needs about a profile.
- Front-end items the top crate needs (`load`, `sema`, `own` entry points and outputs) may be `pub`; the boundary test, not privacy alone, then keeps the backend on the facade.
- The `ffi` collision check (`E11101`) stays in the backend, which already reports it.

### Boundary test
- Runs in `cargo test --workspace` (so `make check`), host-only, std-only: it reads `compiler/cbackend/src/**/*.rs` and fails on any `clc_front::` path that does not start with the facade path, including `use` trees, aliases (`use clc_front as f`) and glob imports.
- It also compares the facade's front-end item count with the checked-in record.

### Measurement
- The plan records the facade's initial item counts (front-end and `ir`) as the baseline later phases shrink.

---

## Integration Points

### With RD-02 (Single drop authority)
- RD-02 removes the drop-related facade items (the `own`/`types` facts codegen uses to decide drops) and may add `ir` items.

### With RD-04 (Typed C printer)
- RD-04 ends the facade's front-end part and splits `ir` into its own crate.

---

## Scope Decisions

| Decision | Options Considered | Chosen | Rationale | AR Ref |
|---|---|---|---|---|
| Enforcement | Full split now; leaf crate + facade; semantic ratchet in one crate | Leaf crate + facade | rustc sees field/method reach; no premature `types` crate | AR-02 |
| Names | `clc-front`/`clc-cbackend`; `clc-core`/`clc-c` | `clc`, `clc-front`, `clc-cbackend` | Top crate keeps `clc` | AR-07 |
| Behavior | Allow small changes; none | None | Byte-identical is the proof the move is safe | AR-08 |
| Facade growth | Free; frozen; non-IR shrinks only | Non-IR part shrinks only | The IR grows legitimately | AR-09 |

---

## Security Considerations

- **Data sensitivity**: N/A — no data handled.
- **Input validation**: N/A — the same source input as today; no new input path.
- **Authentication & authorization**: N/A.
- **Injection risks**: N/A — no change to emitted C (byte-identical).
- **Encryption needs**: N/A.
- **Rate limiting**: N/A.
- **Infrastructure**: the workspace stays std-only with no build scripts, so no new supply-chain surface (AR-11).

---

## Acceptance Criteria

1. [ ] `Cargo.toml` lists exactly the members `compiler`, `compiler/front`, `compiler/cbackend`; `compiler/cbackend/Cargo.toml` has exactly one dependency, a path dependency on `clc-front`; `compiler/front/Cargo.toml` has none; no member has a `build.rs` or an external dependency.
2. [ ] A base/head emission diff over `spec/tests/{corpus,run,staged,compile-fail}`, `examples/**`, `benchmarks/**` and the committed fuzzer seeds on all four profiles shows no difference in emitted C, exit status or diagnostics (base = the plan baseline commit).
3. [ ] The boundary test fails when a probe file in `clc-cbackend` adds `use clc_front::sema::SemaOutput;`, `use clc_front as f;` or `use clc_front::*;`, and passes on the delivered tree.
4. [ ] The facade record lists N front-end items and M `ir` items (N and M measured by the plan); the test fails when the facade's front-end items exceed N, and passes when an item is removed and the record lowered to the new count.
5. [ ] `make check` (including `cargo check --workspace --target x86_64-pc-windows-gnu`), `make dist-check` and the plan's final `make verify` pass; `make dist` produces the same four asset names as before.
6. [ ] Every existing test file compiles unchanged except for path updates inside `compiler/` tests that name moved files; no spec test expectation changes.
7. [ ] `codegen` source references `crate::ast`, `crate::types`, etc. only through the facade (a grep for `crate::` in `compiler/cbackend/src` finds only `crate::` paths into the backend's own modules).
8. [ ] Security requirements verified: no new dependency, no build script, no change to emitted C.
