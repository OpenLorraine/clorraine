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
- New committed list `compiler/src/codegen/c_macros.txt`: every name a compile leg's headers
  define as a **function-like** macro (`#define NAME(`), one line per name, sorted bytewise by
  name, each followed by a tab and the space-separated profiles whose legs define it
  (`AvailMem\thosted-amiga hosted-amiga-13`). A leg counts for its profile (`host`,
  `host-fortify`, `host-windows` → `host`; `hosted-amiga`, `vbcc` → `hosted-amiga`;
  `hosted-amiga-13`; `freestanding`, `freestanding-host` → `freestanding`; the rc24 legs → their
  profiles).
- The source is each leg's `-dM` output of the preprocessed sample unit only, at every level the
  leg is read with (AR-6, "extracted with `-dM`"). The vbcc leg's whole-directory header scan
  (`define_names_under`, `c_name_integrity_impl_test.rs:336`, merged into `Extraction.macros` at
  :777) is **not** a source: it defines `abs(x)` in a header the unit does not include, and an
  immutable spec test binds `abs` through `ffi` on host (below). `defined_name` (:321) drops the
  parameter list, so the suite adds a function-like predicate (`#define NAME(` with no blank
  before `(`). The macros that can rewrite a user prototype are those the shim prefix defines
  before the program; the suffix pieces are appended after it (`compiler/src/profile.rs:24-27`),
  so the unit-wide `-dM` is a superset, and that over-approximation is the documented cost.
- The C-name integrity suite fails when a derived name, or a profile of a derived name, is
  missing from `c_macros.txt`, listing each with its legs (the `c_names.txt` check's shape).
  Extra names and profiles are allowed, as for `c_names.txt`.
- `codegen.rs` includes `c_macros.txt` and, in the existing `ffi` clash loop
  (`check_ffi_collisions`, :586), treats a user `ffi` name listed for the **compiling profile**
  as a clash with this help: `the target's C headers define '{name}' as a macro, so it cannot be
  bound with ffi; call it through a standard-library module or a runtime helper`. The message is
  the existing template, `duplicate declaration of '{name}' in module '{module}'`. A macro breaks
  only the build of a profile whose headers define it, so a name listed for `hosted-amiga` alone
  (`AvailMem`, `Wait`, `Text`) stays bindable on `host`, where such a program builds today
  (01 §Compatibility: R5 rejects only programs whose C fails).
- Only user modules are checked (embedded modules are skipped, as today).
- These existing spec tests bind header-declared names in user modules and must stay green
  unchanged: `c_name_integrity_spec_test.rs` `should_call_the_c_symbol_when_an_ffi_function_is_used_as_a_function_value`
  (`abs`, host), `stage_spec_test.rs` `ffi_prototypes_use_the_abi_mapping` (`Write`, host), and
  the `checker_conformance_spec_test.rs` cases binding `Open`, `Read`, and `Close` (host). A probe
  of the hosted-amiga, hosted-amiga-13, host, and mingw units at `-O0`/`-O2`/`-Os` found none of
  the 105 in-tree user `ffi` names among their function-like macros.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| User `ffi` name listed in `c_macros.txt` for the compiling profile | `E11101` at the name, macro help | AR-3, AR-6 |
| User `ffi` name listed only for other profiles | accepted, as today | 01 §Compatibility |
| User `ffi` name that is a header prototype | unchanged; a different C type fails the C build (#243, out of scope, in the known limitations) | AR-6 |
| `c_macros.txt` missing a macro a leg defines | the C-name integrity suite fails, naming the name and legs | AR-6 |

## Testing Requirements
- ST-15..ST-17 (07); the C-name integrity suite's new completeness case.
