# Arrays are copied: Wrong values and memory errors

> **Document**: 03-04-array-copies.md
> **Parent**: [Index](00-index.md)

## Rule (R8, AR-07 to AR-09)

For each function instance and each parameter that is a fixed array of duplicable elements, in every mode:

1. **Shared:** the body only reads elements of the parameter, or passes it on as an argument, and writes no memory but its own locals. The callee uses the caller's storage.
2. **Shared, view returned:** the body does not change the parameter and returns a view of it.
3. **`E10030`:** the body changes the parameter and returns a view of it.
4. **Copied:** everything else. The callee copies the array when it is entered.

*Changes the parameter:* a store to an element or to the whole, an update, a writable lend of an element, `&` of it or of a part, a `slice` of it that is not the returned view, `for (borrow e in x)`.

*Writes other memory:* a store through a pointer, a view or a writable lend; a store to a module variable; a call of a function that does so itself, of an `ffi` function, of a function value, or of a lambda. A function's own answer is computed once, callees first; a cycle of calls counts as writing. `cl_write`, `cl_write_line` and the text conversions of the runtime write no memory of the program.

A parameter that is passed on needs no copy for that: the next function decides for itself.

## Where

- `compiler/front/src/ir/actions/array_copies.rs` (new): the answer per function instance.
- `clc-ir` `BodyPlan`: `copied_parameters()` for the backend; the setter lives in `clc_ir::build` (AR-13).
- Backend: at the entry of the body, a local array and one `memcpy`; the body names the local. Prototypes and calls do not change, and `ffi` calls keep passing a pointer.
- `W10004` already counts array parameters at full size.

## Checks

- **Verifier:** it derives rule 4 on its own from the statements of the body and reports a parameter that is changed, or read after a write to other memory, without a copy. A seeded defect for each.
- **Sanitizers:** AR-25.

## Costs

AR-27. From discovery: about 275 instructions for each 1 KB call, 44 bytes of code with GCC and 96 with vbcc per copied parameter.
