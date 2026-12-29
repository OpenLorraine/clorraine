# Requirements: Wrong values and memory errors

> **Document**: 01-requirements.md
> **Parent**: [Index](00-index.md)

## Feature Overview

An ordinary Clorraine program that compiles must print the right values, run exactly the parts the language says, and neither free memory twice nor leak it. 26 known defects break that. Six of them are regressions since v1.5.0, in no release.

## Functional Requirements

### Must Have

- [ ] R1 A generator of random programs with the output the language rules give them is a permanent gate (AR-02, AR-16, AR-18, AR-21, AR-22).
- [ ] R2 An operand that `&&`, `||` or `? :` skips does not run, and one that is not skipped runs once, in every position and every loop form (#371, #421, #391, #312).
- [ ] R3 Operands, fields, elements and arguments run in source order, also in loop conditions, literals and `slice` (#420, #331, #341, AR-12, AR-19, AR-20).
- [ ] R4 A lend changes nothing in the caller: returning a view of an element leaves the element there (#372).
- [ ] R5 Every owned value is released once: projected literal arms (#422), `len` of a conditional (#423) and stores through raw pointers (#392, #393, #395, AR-12).
- [ ] R6 `return *p` of a fixed array returns its elements (#394), and `&x` of an array parameter is the array's address (#396).
- [ ] R7 A lambda that captures a moved local reports `E10020` (#373).
- [ ] R8 A fixed array of duplicable elements is copied when it is passed (#123, AR-07 to AR-09).
- [ ] R9 Two types of one name in two modules are `E11101` (#148, AR-03, AR-11, AR-14).
- [ ] R10 The division check uses the type of the operation (#342) and gives no C warning (#111).
- [ ] R11 The compiler's own calls cannot reach a user's function (#348).
- [ ] R12 A string literal keeps its bytes, also above `\x7F` and after `\0` (#347, AR-10).
- [ ] R13 A lambda called where an initializer writes it orders the initialization (#377, AR-04, AR-17).

### Won't Have (Out of Scope)

- Generic code typed per instance (T-15.2), valid programs that do not build and the debug compiler's `nested effect` stops (T-15.3), references that outlive their value (T-15.4), speed (B2).
- Real support of two types of one name (#148 stays open, AR-03).

## Technical Requirements

- **Performance:** `make bench-compare` stays within 1% for GCC and vbcc size and vamos instructions; compile time as in AR-26; array copies as in AR-08 and AR-27.
- **Compatibility:** three **Breaking** changes, all in the changelog: arrays are copied (AR-07), two types of one name are rejected (AR-14), and an initializer that reads itself through a called lambda is a cycle (AR-04).
- **Security:** no new input, dependency or privilege. The memory-safety rules of R4, R5 and R8 are the security surface.

## Issue sources

| Ref | External | Provenance |
|---|---|---|
| gh:371, gh:372, gh:421, gh:422, gh:423 | no | Regressions; memory audit of G4 and random programs |
| gh:420, gh:331, gh:312, gh:341 | no | Evaluation order; random programs and earlier reviews |
| gh:391, gh:392, gh:393, gh:394, gh:395, gh:396 | no | Memory review of G4 phase 5 |
| gh:373, gh:377 | no | Memory audit and name fixes before G4 phase 4 |
| gh:123, gh:148, gh:342, gh:111, gh:347, gh:348 | no | Earlier plans, re-batched by the owner |

## Acceptance Criteria

1. [ ] Every specification case of [07](07-testing-strategy.md) passes on its profiles.
2. [ ] `make fuzz-model` finds nothing in 20,000 functions per family with a release `clc`, and the debug run stops only as AR-18 allows.
3. [ ] `make asan`, `make verify` and `make bench-compare` pass on the final commit.
4. [ ] Every changed comparison job is listed with its reason in `05-findings.md`.
5. [ ] Each issue is closed with its test, except #148, which names what is left.
6. [ ] Both limitation pages, the changelog, the C guide and the ownership page describe the new behavior.
