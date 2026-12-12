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

## Whole-diff review

| Finding | Severity | Decision |
|---|---|---|
| RV-003: out-of-facade view impls can add unchecked accessors | Major | Reject impls of views in other front-end modules, including aliased targets. |
| RV-004: inline modules lose import aliases during indexing | Major | Collect imports in the same recursive walk that indexes impls. |
| RV-005: the fix review confirmed RV-003/004 but found that a facade module alias still lost its path | Major | Share qualified-path expansion with the front-end resolver and test a raw impl via a module alias. |

Resolved. Each new regression failed before its fix. The final 67-test suite
passed, including direct paths, item aliases, type aliases, module aliases
and raw re-exports. No runtime or emitter changes were needed.

## Verification

Baseline `d6a71f09`, split compiler at `80137da0`, enforcement at `8913fd25`
plus the test-only fixes above. The full `make verify` passed on the fixed tree.

| Check | Result |
|---|---|
| `make emission-diff BASE=d6a71f09` | 2,133 identical jobs (948 default, 948 forced drop helpers, 237 host JSON); no panics, signals or timeouts |
| Existing tests | ST-13 rechecked: moved tests, shim calls and source paths only; no changed expectations or frozen spec files |
| Distribution | Both builds verified, including a fresh baseline worktree. Four asset names and archive lists match (10 Linux, 8 Windows). |
| Release deep inputs | Both builds passed 55 compiler robustness, 76 deep type walk and 62 front-end limit tests. The ignored case generates manual Windows inputs. Both zoo fixtures matched on all four profiles, including the freestanding heap rejection. |
| `make bench-compile` | All 30 workload outcomes match. Corpus median 712.25 → 548.82 ms; 5,000-type chain 229.59 → 261.83 ms. These are observations, not a threshold. |

The initial [allowlist](../../compiler/front/src/backend/ALLOWLIST) has 838 entries:
396 `ir`, 7 `drops`, 34 `order`, 401 `printer`. By kind: 8 views, 3 constructors,
39 methods, 29 functions, 99 raw items, 230 variants and 430 members. The 442
non-IR entries may only shrink. Rust enforces the private view fields; the
source scanner checks ordinary reviewed Rust, not arbitrary obfuscation.

Known limitations: C name data paths updated in phase 3; no behavior changes.
