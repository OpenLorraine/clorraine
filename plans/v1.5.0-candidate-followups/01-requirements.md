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

- **R1 (gh:283, stopgap):** reject, with `E10030` at the value, every store whose target crosses a raw pointer into a view-like element when a compiler-generated owner that will not outlive the target backs the stored view (AR-02, AR-03, AR-14). That means any non-kept owner, and any generated owner when the target's root is not a frame-local binding (a global, parameter, capture, call result or other pointer expression). Stores the existing escape check already rejects keep their single report. The ST-02 controls stay accepted. A kept owner stored through a frame-local raw pointer that names outside storage stays with #283 (AR-13).
- **R2 (gh:284):** accept a write through the own first hop of a read-only `raw` parameter (plain or `const` mode): `p.f = v` and its compound, update, index and prefix spellings. Emit the existing raw-store C. A whole-binding write keeps `E10024`; copy captures keep `E10402` (AR-04). View-element stores the lift reaches are judged by R1.
- **R3 (gh:288):** an `unsafe` prefix covers a bare dereference store target: `unsafe *p = v`, `unsafe *p += v`, `(unsafe *p) = v`. The right-hand side stays outside the prefix (AR-06).
- **R4 (gh:287):** on `host`, text a program wrote to stdout before a `panic` or runtime fault is written before the process aborts, whether stdout is a terminal, a pipe or a file (AR-07).

### Won't have (out of scope)

- The lowering fix that keeps #283's backing alive (G2, #46); the template leak #289.
- `E10023` for `const` raw locals and `h.ptr.f` through a read-only struct parameter (#290, AR-05).
- #286, #285, #236's milestone, and generic #269 (AR-01).

## Technical requirements

- **Compatibility:** accepted programs keep byte-identical C; host units differ only in the `cl_trap`/`cl_panic` shim text. Newly accepted programs are only the R2/R3 spellings. Newly rejected programs are only the R1 shapes, which write no C; the changelog marks the ones that built and ran as **Breaking** (AR-12, AR-14).
- **Security and safety:** R1 closes the in-function use-after-free shapes and every generated-owner store through a non-frame-local root whose backing the lowered value shows (direct views, struct and array literals, conditionals), including the spellings R2 and R3 newly accept; a named local or call result that holds such a view is not traced (AR-18). The kept owner stored through a frame-local raw pointer that names outside storage stays documented under #283 (AR-13).
- **Documentation:** `CHANGELOG.md` [Unreleased] and both limitations pages follow the code (AR-10; AGENTS.md prime directive).

## Acceptance criteria

1. ST-01–ST-07 in the [testing strategy](07-testing-strategy.md) pass; each new specification test failed on the plan baseline.
2. Independent phase and close-out reviews leave no unresolved critical or major finding.
3. The phase gates and the close-out gate from the plan baseline pass.
4. The changelog and both limitations pages match verified behavior. #283 stays documented, with its stopgap, its caller-storage residual and the deferred lowering fix. The #284 row is replaced by #290, and #289 is added. Issue closes and card changes follow the owner's ruling (AR-10).
