# Header Macros: v1.5.0 Candidate Fixes

> **Document**: 03-02-header-macros.md
> **Parent**: [Index](00-index.md)

## Overview

#240: an `ffi` declaration whose name the translation unit's C headers define as a function-like
macro (on `hosted-amiga`, every NDK library call such as `AvailMem`, through `proto/*.h` inline
headers) emits a prototype the preprocessor expands, so the C build fails. The checker rejects
such a declaration (AR-3).

## Architecture

### Current Architecture
`codegen.rs` (:600–640) checks each user `ffi` signature against the runtime and embedded
modules and the symbols the compiler generates, and reports `E11101 duplicate declaration of
'{name}' in module '{module}'` with a cause-specific help. `codegen/c_names.txt` (included at
`codegen.rs:1666`) lists every name the headers or runtime define or declare; it is used to rename
source names, and the C-name integrity suite re-derives it per compile leg with `-dM` and a
declaration scan (`compiler/tests/c_name_integrity_impl_test.rs:714–842`).

### Proposed Changes (AR-6)
- New committed, sorted list `compiler/src/codegen/c_macros.txt`: every name any compile leg's
  headers define as a **function-like** macro (`#define NAME(`), one per line, sorted bytewise,
  like `c_names.txt`.
- The C-name integrity suite extracts the function-like macro names from the same `-dM` output it
  already reads and fails when a derived name is missing from `c_macros.txt`, listing each missing
  name with its legs (the `c_names.txt` check's shape). Extra names are allowed, as for
  `c_names.txt`.
- `codegen.rs` includes `c_macros.txt` and, in the existing `ffi` clash loop, treats a user `ffi`
  name found there as a clash with this help: `the target's C headers define '{name}' as a macro,
  so it cannot be bound with ffi; call it through a standard-library module or a runtime helper`.
  The message is the existing template, `duplicate declaration of '{name}' in module '{module}'`.
- Only user modules are checked (embedded modules are skipped, as today), and the check applies
  on every profile (a host header macro breaks the host build the same way).

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| User `ffi` name in `c_macros.txt` | `E11101` at the name, macro help | AR-3, AR-6 |
| User `ffi` name that is a header prototype | unchanged; a different C type fails the C build (#243, out of scope, in the known limitations) | AR-6 |
| `c_macros.txt` missing a macro a leg defines | the C-name integrity suite fails, naming the name and legs | AR-6 |

## Testing Requirements
- ST-15..ST-17 (07); the C-name integrity suite's new completeness case.
