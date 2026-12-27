# Generator of random programs: Wrong values and memory errors

> **Document**: 03-01-generator.md
> **Parent**: [Index](00-index.md)

## What it is

Four files make programs whose output they know (R1):

| File | Contents |
|---|---|
| `tools/fuzz/model.py` | the variables of a function and the nodes: each node is source text and a function that evaluates it on the variables |
| `tools/fuzz/values.py` | the `values` family: which nodes a seed picks |
| `tools/fuzz/pointers.py` | the `pointers` family: the choices of `values` plus stores, reads and changes through pointers |
| `tools/fuzz/packs.py` | packs, build, run, comparison per function, report |

The model follows the rules of the specification and never looks at the compiler. The scratch version that discovery used is `build/tmp/wv/gen2.py`, `gen3.py`, `run3.py`.

## Rules of the model

| Rule | Source |
|---|---|
| Operands, arguments, fields, elements and placeholders run left to right | spec 04 §3 |
| `&&`, `\|\|`, `? :` run the condition, then exactly one side | spec 04 §3 |
| `x op= e` reads `x` first; an index target runs before the value | spec 04 §3, §4 |
| A loop runs its condition before each round, `do` after it; `continue` runs the step | spec 05 |
| A lend changes nothing in the caller, except a writable lend of a value that is not duplicable | spec 03 §2, 06 §2 |

## Programs

- A pack holds 40 functions `f<n>(f: bool)`. Each has its own variables (a `String`, two structs, arrays), one statement or `return`, and prints every variable at the end. `main` calls each with `true` and `false`.
- Every helper prints when it runs, so order and skipped parts are visible.
- Choices come from the present SHA-256 function `decide(seed, index, label, modulus)` (AR-22).
- Not generated (AR-18): a comparison of a value with itself, a template inside a template, a store to a variable that a view of an earlier loop round names (#124), and anything that ends the program.

## Families

| Family | Phase | Shapes |
|---|---|---|
| `values` | 1 | expressions, literals with fields in any order, templates with one or two placeholders, assignments and `+=`, moves of a variable on one path or on all and a store after them, `if`, `switch` with fall-through, the three loops, `break`, `continue` and `return` in any block of them, `defer`, view returns, views kept in variables and arrays over loop rounds |
| `pointers` | 4 | everything of `values`, and: stores through a pointer to a variable, a field, an element and an array; a variable stored into itself through one; a literal that takes parts of the variable it replaces, also as an arm; callees that change the variable through a lend of the pointee or a module-level pointer; `return *p`; a `[borrow s]` lambda called at once |
| `arrays` | 5 | arrays of `i32` and `u8`, rows, slices of them, all modes, forwarding, function values |
| `division` | 6 | `/` and `%` over all widths and signs, constants, traps |

## Running

- `fuzz.py model --family F --seed-start N --packs K --clc PATH [--stops nested-effect]`.
- Per pack: compile, strict host build with AddressSanitizer, UndefinedBehaviorSanitizer and leaks, run, compare per function and as a whole. A pack that fails is halved until single functions remain; a failure that only the functions together show is a finding of the pack. The report shows the shortest failing functions with their seeds, expected and observed lines, and the number of functions an allowed stop kept from being judged.
- A few packs run on `hosted-amiga` under `vamos` when the toolchain is there.
- `make fuzz-model` runs all families; `make check` runs a bounded number of packs from the end of phase 3 (AR-21).
