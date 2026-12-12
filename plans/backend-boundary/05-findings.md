# Backend boundary review findings

> **CodeOps Artifact Schema**: 1

Phase 4, against `80137da0`. Independent general reviewer using the correctness
brief. Both fixes are within the delegated scanner design (AR-07).

| Finding | Severity | Decision |
|---|---|---|
| RV-001: root inline dependency tables escape section checks | Major | Reject assignments before the first section for all members; add a root dependency mutation. |
| RV-002: ordinary `feature` identifiers fail | Minor | Restrict checks to configuration predicates; cover a parameter and nested `cfg!`. |

Both regressions failed before the fixes. All 63 tests passed afterwards, and
the independent fix review confirmed both resolutions across the three manifests
and both source scopes.
