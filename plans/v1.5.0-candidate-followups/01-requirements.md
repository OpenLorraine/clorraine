# Requirements: v1.5.0 Candidate follow-ups

> **Parent**: [Index](00-index.md)

## Feature overview

Close four defects filed during the [candidate close-out](../v1.5.0-candidate-closeout/05-findings.md#close-out-reviews) with the smallest pre-gate changes (AR-01, AR-12).

## Issue sources

| Ref | External | Provenance |
|---|---|---|
| gh:283 | [#283](https://github.com/OpenLorraine/clorraine/issues/283) | Phase 2 memory audit: a view of a temporary stored through a raw dereference dangles |
| gh:284 | [#284](https://github.com/OpenLorraine/clorraine/issues/284) | Phase 2 semantics review: `p.f = v` through a raw parameter reports `E10024` |
| gh:287 | [#287](https://github.com/OpenLorraine/clorraine/issues/287) | Close-out correctness review: host stdout before a fault is lost when piped |
| gh:288 | [#288](https://github.com/OpenLorraine/clorraine/issues/288) | Close-out correctness review: `unsafe *p = v` reports `E10600` |

## Functional requirements

### Must have

- **R1 (gh:283, stopgap):** reject, with `E10030` at the value, every raw-dereference store into a view-like target whose stored view would point into a compiler-generated owner released before the function returns (AR-02, AR-03). The valid stores in ST-02 stay accepted with unchanged C.
- **R2 (gh:284):** accept a write through a read-only `raw` parameter's own first hop (`p.f = v`, compound, update, index, prefix spellings) and emit the existing raw-store C. A whole-parameter write keeps `E10024` (AR-04).
- **R3 (gh:288):** an `unsafe` prefix covers a bare dereference store target (`unsafe *p = v`, compound, update, parenthesized). The right-hand side stays outside the prefix (AR-06).
- **R4 (gh:287):** on `host`, text a program wrote to stdout before a `panic` or runtime fault is written before the process aborts, whether stdout is a terminal, a pipe or a file (AR-07).

### Won't have (out of scope)

- The lowering fix that keeps #283's backing alive (G2, #46); the template leak #289.
- `E10023` for `const` raw locals and `h.ptr.f` through a read-only struct parameter (#290, AR-05).
- #286, #285, #236's milestone, and generic #269 (AR-01).

## Technical requirements

- **Compatibility:** accepted programs keep byte-identical C. Host units differ only by the two shim lines. Newly accepted programs are only the R2/R3 spellings, and newly rejected programs only the R1 shapes, which write no C (AR-12).
- **Security and safety:** R1 closes an accepted use-after-free. No new input surface.
- **Documentation:** `CHANGELOG.md` [Unreleased] and both limitations pages follow the code (AR-10; AGENTS.md prime directive).

## Acceptance criteria

1. ST-01–ST-07 in the [testing strategy](07-testing-strategy.md) pass; each new specification test failed on the plan baseline.
2. Independent phase and close-out reviews leave no unresolved critical or major finding.
3. The phase gates and the close-out gate from the plan baseline pass.
4. The changelog and both limitations pages match verified behavior. #283 stays documented, with its stopgap and the deferred lowering fix. Issue closes and card changes follow the owner's ruling (AR-10).
