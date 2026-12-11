# Requirements: G0 leftovers

> **Parent**: [Index](00-index.md)

## Feature overview

Close the eight open G0 issues with check-only changes before G1 starts (AR-01, AR-14).

## Issue sources

| Ref | External | Provenance |
|---|---|---|
| gh:247 | [#247](https://github.com/OpenLorraine/clorraine/issues/247) | A float `switch` scrutinee emitted invalid C; the concrete and type-parameter forms are fixed, generic scrutinee shapes the instance cannot type remain |
| gh:258 | [#258](https://github.com/OpenLorraine/clorraine/issues/258) | An imported enum member has no recorded type; most checks judge it, the remaining positions do not |
| gh:260 | [#260](https://github.com/OpenLorraine/clorraine/issues/260) | An `ffi` function named like a header typedef or object is accepted and emits invalid C |
| gh:266 | [#266](https://github.com/OpenLorraine/clorraine/issues/266) | An `ffi` binding to an undeclared GCC built-in with another signature fails the strict build |
| gh:269 | [#269](https://github.com/OpenLorraine/clorraine/issues/269) | `assert`/`panic` dot forms that report differently from their free forms |
| gh:286 | [#286](https://github.com/OpenLorraine/clorraine/issues/286) | A generic raw-pointer sum used as a condition reports `E10602` before `E10218` |
| gh:290 | [#290](https://github.com/OpenLorraine/clorraine/issues/290) | Pointee writes through a `const` raw local or a raw field of a read-only parameter are falsely rejected |
| gh:292 | [#292](https://github.com/OpenLorraine/clorraine/issues/292) | An `unsafe` prefix does not cover a dereference inside the store's pointer expression |

## Functional requirements

### Must have

- **R1 (gh:286):** at a generic instance, a raw-pointer operation that is itself a rejected condition reports only `E10218` for that operation, as its concrete twin does (AR-05); other operations keep their `E10602`.
- **R2 (gh:292):** an `unsafe` prefix on a raw store covers the whole target, including the pointer expression's dereferences; the right-hand side stays outside (AR-06).
- **R3 (gh:290):** a write whose path crosses a `raw` value before its last step writes the pointee and skips `E10023`, `E10024` and `E10402` (AR-03, AR-07). Writes to the raw value itself keep their reports. Newly reached view-element stores are judged by the #283 stopgap.
- **R4 (gh:269):** `null.panic()` reports `E10012` as `panic(null)` does; `x.panic()` with `x: T` and `c.v.assert(m)` with `c: T` are judged and lowered as their free forms at each instance; an instance whose receiver type has an `assert`/`panic` field reports the free form's report instead of emitting invalid C (AR-11).
- **R5 (gh:260):** an `ffi` function named like a typedef, object, or enumerator the compiling profile's unit declares reports `E11101` (AR-08).
- **R6 (gh:266):** an `ffi` binding to a GCC built-in function the profile's unit does not declare reports `E11101` when its C prototype differs from GCC's built-in type; a matching binding keeps building (AR-02, AR-09).
- **R7 (gh:258):** an imported or module-qualified enum member, and a local inferred from one, reports what the module-local twin reports in every position on the limitations row except the qualified `case` label (AR-18); a generic call instantiates the enum instance and reports the twin's conversion errors (AR-10, AR-19).
- **R8 (gh:247):** a generic `switch` scrutinee that is a call, a dot call, a conditional, a negation, an operation over operations, or an indexed member read reports `E10222` at the first instance where its type is not an integer, an enum, or `bool` (AR-12).

### Won't have (out of scope)

- #269 shape 3 (a callable `assert` field at a generic instance) and `c.m.panic()` (its free form emits invalid C) stay with #203 (AR-01, AR-11).
- The module-qualified `case` label (#150, AR-18).
- Recording the imported member's type for emission (AR-10); any lowering, `ir/` or C-shape change (AR-14).
- The other post-G4 follow-ups (#199, #203, #217 emission) and every issue not listed above.

## Technical requirements

- **Compatibility:** programs both compilers accept keep byte-identical C on all four profiles. Newly accepted programs are only the R2, R3, R4 and R7 forms. Newly rejected programs are the R5, R6, R8 forms that emit invalid C today and the R7 twin-parity rejections (ST-07, ST-08), some of which build today and are listed as **Breaking** (AR-19); none writes C (AR-14, ST-17).
- **Data:** the R5 and R6 lists are committed data derived from the pinned SDK compilers and the rc24 toolchain, and checked for exactness in the SDK image and under `CLORRAINE_RC24_ROOT`; the host-only CI skips the check (AR-08, AR-09).
- **Documentation:** `CHANGELOG.md` [Unreleased], both limitations pages, and the release index follow the code (AGENTS.md prime directive).

## Acceptance criteria

1. ST-01–ST-17 in the [testing strategy](07-testing-strategy.md) pass; each new specification test failed on its phase baseline.
2. Independent phase and close-out reviews leave no unresolved critical or major finding.
3. Each phase gate and the close-out gate pass.
4. The changelog and both limitations pages match verified behavior: the eight rows are removed or narrowed to their stated residuals (#269 shape 3 and `c.m.panic()`, the qualified label on #150, and any shape D-12 leaves unresolved).
5. Fully fixed issues are closed with evidence; an issue with a residual stays open with a status comment (AR-04).
