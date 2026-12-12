# Requirements: Backend boundary (G1)

> **Source**: [RD-01](../../requirements/RD-01-backend-boundary.md)

Every RD-01 Must and acceptance criterion maps to a plan requirement; RD-01 is authoritative for wording.

| ID | Requirement (RD-01 reference) | Tasks |
|---|---|---|
| R1 | Emission-diff tool with unit tests and make targets (Must "Emission-diff tool"; AC-2) | 1.1.1, 1.2.1 |
| R2 | Facade views and accessors; `codegen`/`abi` reach only the facade (Musts "Facade", "Returned types") | 2.1.1–2.3.1 |
| R3 | Exact-name allowlist record and test (Must "Allowlist"; AC-5) | 2.1.1, 2.2.1, 4.1.1, 4.2.1 |
| R4 | Three members, module placement, dependencies (Musts "Members", "Dependencies"; AC-1) | 3.1.1, 3.2.1 |
| R5 | Shims and C name data embedded by `clc-cbackend`; `Profile` shim accessors moved; `#line` text unchanged (Must "Runtime shims"; AC-2) | 3.2.1 |
| R6 | Pipeline-driven backend tests in the top crate via a `test-support` feature (Must "Backend tests"; AC-11) | 3.1.1, 3.2.2 |
| R7 | Test edits limited to the allowed set; source scans walk all members (Must "Tests and imports"; AC-9) | 3.1.1, 3.2.2, 3.3.1 |
| R8 | Boundary test with bypass probes (Must "Boundary test"; AC-4) | 4.1.1, 4.2.1 |
| R9 | `forbid(unsafe_code)` in each member, asserted (AC-7) | 3.1.1, 3.2.1 |
| R10 | Gate rules for every moved path (Must "Gate rules"; AC-6) | 1.2.1 (tool rule), 3.1.1, 3.2.3 |
| R11 | Docs and paths sweep; known limitations re-evaluated (Must "Docs and paths sweep"; AC-10) | 4.2.2 |
| R12 | No observable change; std-only; Windows cross build; dist (AC-2, AC-3, AC-8) | every phase gate; 3.3.1 (`make dist`); 5.1.1 (`make verify`) |
