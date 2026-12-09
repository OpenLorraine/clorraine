# Findings Ledger: B1 + G0 Completion

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | 1 | MAJOR | codegen.rs reserved words | fixed (e3b353c9) |
| RV-002 / SR-001 | 1 | MAJOR | sema/stmt.rs, own/instance_check.rs switch | fixed in part (e3b353c9); residue documented, AR-47 |
| RV-003 / SR-002 | 1 | MAJOR | sema/expr.rs lambda captures | fixed (e3b353c9) |
| SR-003 | 1 | MAJOR | sema/expr.rs std.mem.Box path | fixed (e3b353c9) |
| RV-004 | 1 | MINOR | docs #258 residue | fixed (e3b353c9, documented) |
| RV-005 | 1 | MINOR | spec test site helper | accepted (expectation unchanged; owner acknowledgement requested) |
| RV-006 | 1 | MINOR | own/instance_check.rs labels | fixed (e3b353c9) |
| SR-004 | 1 | MINOR | sema/ops.rs conditional report count | accepted |
| SR-005 | 1 | MINOR | sema/expr.rs std.mem.Box callee code | accepted |
| SA-M (memory-safety) | 1 | — | ASan probes, compiler code | no findings |
| SR-E-001 | 1 | MINOR | sema/expr.rs conditional with a null or opaque arm | fixed (documented, #258 row) |
| SR-E-002 | 1 | MINOR | sema/expr.rs std.mem.Box receiver | fixed |
| SR-E-003 | 1 | MINOR | codegen.rs __VA_ARGS__, __VA_OPT__ | fixed |
| SR-E-004 | 1 | MINOR | sema member reads through a judged local | fixed (documented, #258 row) |
| SR-E-005 | 1 | MINOR | spec suite module doc vs ffi controls | fixed (module doc matches 07; expectations unchanged) |
| PE-1 | 1 | pre-existing | sema enum member path | filed #265 |
| PE-2 | 1 | pre-existing | codegen ffi built-in functions | filed #266 |
| PE-3 | 1 | pre-existing | generic bool == enum, -Werror | commented on #221 |
| RV-101 | 1 (re-review) | MAJOR | own/instance_check.rs, sema/stmt.rs switch chains | fixed (one correction under auto-design; AR-47 amended) |
| RV-102 | 1 (re-review) | MINOR | docs #247 row | fixed |
| RV-103 | 1 (re-review) | pre-existing | indexed member read truncation | commented on #217; #217 row amended |
