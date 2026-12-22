# Ambiguity Register: Typed C emission and `clc-ir` (G4, RD-04)

> **Status**: ✅ GATE PASSED — all 34 items resolved (4 owner rulings, 26 delegated technical decisions, 4 project rules)
> **Mode**: auto-design (`ad-20261222-rd04`) · **Policy version**: 1 · **Scope**: strict
> **Last Updated**: 2026-12-22 11:15
> **CodeOps Artifact Schema**: 1

"AI" means `Authority: AI — delegated by --auto-design`; the shared provenance is in the resolution notes.

| # | Category | Ambiguity / Gap | Resolution | Authority | Status |
|---|---|---|---|---|---|
| AR-01 | Scope | What the plan implements | RD-04 in full, in one plan; it closes phase 4 of #147 and #45 | Owner (RD-04, invocation) | ✅ Resolved |
| AR-02 | Edge cases | Nesting bound: 4,096 was ruled because accepted source could not reach it, but it can (5,109 measured) | **65,536 levels**, a guard for the 512 MiB compiler stack; fixed-text internal error, exit 101, no C. The plan records in the known limitations that accepted source is not proven unable to reach it | Owner, 2026-12-22 | ✅ Resolved |
| AR-03 | Constraint | Spec tests that contradict RD-04 (requirements AR-16) | Approved changes: `backend_boundary_spec_test.rs` and `drop_boundary_spec_test.rs` with their helpers and fixtures are rewritten to RD-04's contract and keep every check that the backend cannot re-decide drops; `concrete_actions_spec_test.rs`, `concrete_actions_stores_spec_test.rs` and `concrete_instances_spec_test.rs` get a path-only edit. Any other spec-test change stops for a new ruling | Owner, 2026-12-22 | ✅ Resolved |
| AR-04 | Stakeholder | Order of re-batched silent wrong results against B2 | A **correctness batch directly after G4, before B2**, with the related per-instance typing issues | Owner, 2026-12-22 | ✅ Resolved |
| AR-05 | Technical | How the emitter learns what a written name means without modules and imports | Per-module **resolutions**: separate callee and value tables, copied from today's lookup orders, holding only names that occur. A callee entry keeps its function, `ffi` and global answers apart. Local shadowing stays in the emitter. A missing entry is an internal error, distinct from a recorded "unresolved" | AI | ✅ Resolved |
| AR-06 | Data | Declaration facts the emitter reads from the AST and type table | One `Declarations` record, listed in [03-01](03-01-ir-records.md) §2. Each fact copies the resolver its caller uses today, including alias-blind `ffi` types and the two backings of same-named enums | AI | ✅ Resolved |
| AR-07 | Data | Slice typedefs from global initializers (needs checked AST types) | The collector runs today's walk in the front end and records each module's initializer slice elements, using today's resolver | AI | ✅ Resolved |
| AR-08 | Data | Which function the entry stub calls | An explicit `entry` record. It copies today's lookup first; the switch takes the checked `main` (#349) | AI | ✅ Resolved |
| AR-09 | Naming | C names built in the front end (`cl_lambda_…`, `ClEnv_…`, `cl_hookwrap_…`, `cl_box_alloc__…`) | IR records carry identities (site, instance key, element type, hook id); only the backend's identifier module spells C names | AI | ✅ Resolved |
| AR-10 | Naming | Module names and paths | Crate `clc-ir` in `compiler/ir`; root modules `graph`, `concrete`, `plan`, `decls`, `types`, `ops`, `span`, `diag`, `profile`, `build`. `clc-front` keeps `ir`, `ir::actions`, `ir::concrete` and `types` as modules that re-export the moved items beside their own code, so `clc::ir::…` paths hold. The front-end step is `ir::declarations::collect`; the emitter's input is `decls::Program` | AI | ✅ Resolved |
| AR-11 | Architecture | Where `Graph` and `is_view_like` live | In `clc-ir` as pure helpers: neither reads the type table (reading of requirements AR-19a) | AI | ✅ Resolved |
| AR-12 | Architecture | How the backend is kept from plan construction, listing and mutation | All of it, including `Builder`, `origins`, recipe listing and the verifier's test mutators, is reached through `clc_ir::build` (extension traits and constructors) behind a `clc-ir` feature only `clc-front` enables. `make check` also checks `clc-cbackend` alone, so rustc rejects a use. A source test bans the path as well | AI | ✅ Resolved |
| AR-13 | Technical | Tree shape against today's exact text | Statements carry their literal indent and inline or multi-line form; declarators carry a pointer-spacing form; both are data the constructors set | AI | ✅ Resolved |
| AR-14 | Technical | Converting mutually recursive string modules in byte-identical steps | Bottom-up with two temporary bridges: a `Verbatim` node (text → tree) and `render` (tree → text). A test counts bridge uses and only lets the count fall; both are gone before phase 7 | AI | ✅ Resolved |
| AR-15 | Behavioral | What tree equality means where text equality decides ownership work | Two named operations: `same_c` (equal printed text) and `same_object` (equal after peeling what `target_object_text` peels). Each site keeps the operation and the sides it uses today. No derived `PartialEq`. They compare text until the bridges are gone, then structure, proven equal by a property test | AI | ✅ Resolved |
| AR-16 | Behavioral | The suppressed first walk and the names it consumes | Both walks stay, after the switch too; the first builds into a discarded sink, so numbering and pins do not move | AI | ✅ Resolved |
| AR-17 | Behavioral | `#line` forms | Four node kinds: item, statement, scope close, fixed file. The printer owns the per-body memory. At the switch a close line also updates that memory, and still always prints (#344) | AI | ✅ Resolved |
| AR-18 | Scope | #344 is outside the G4 batch | In scope: RD-04 AC4 requires `#line` to map to the IR span, and #344 is a known failure of that. The remaining drift inside one source line is #351, outside this plan | AI | ✅ Resolved |
| AR-19 | Behavioral | Emission after a backend `E11101` | Continues as today; constructors and ordering accept every name such a program can hold. Diagnostics (code, text, order, count, `W10004`) do not change in G4 | AI | ✅ Resolved |
| AR-20 | Behavioral | A child that needs a `Group` and has none | Printed as is. A debug-only precedence check is enabled in the switch phase, after the sites it finds are fixed as listed changes | AI | ✅ Resolved |
| AR-21 | Behavioral | Two string escapers; program literals have no trigraph rule | Both are ported unchanged; the switch adds the `??` rule to program literals (#346). This reading of RD-04 AC4 keeps "as today" for the byte-identical phases | AI | ✅ Resolved |
| AR-22 | Edge cases | Type-declaration edges and cycles | Two edge kinds, "complete" and "named", over slice, struct and closure units. The order is stable: a unit whose edges already hold keeps its place. A slice typedef on a true cycle becomes a tagged forward typedef | AI | ✅ Resolved |
| AR-23 | Technical | Zero values that fail `-Wmissing-braces` (#179) | Spelled from the type: every struct field, one element per array (`{{0, 0}, 0}`). Checked on host GCC, m68k GCC and vbcc. No helper call and no extra stack. Hoisted locals keep `{0}` | AI | ✅ Resolved |
| AR-24 | Scope | Which batch issues are fixed | An issue is fixed when its cause leaves with this work, or when its fix is confined to `clc-cbackend` and the collector, needs no language decision, and is a listed switch change with a test. Every other issue is re-batched with a reason. Dispositions: [01](01-requirements.md) §Issue dispositions | AI | ✅ Resolved |
| AR-25 | Testing | Byte-identity proof beyond the corpus | `emission_diff.py` gains `--inputs DIR` and `--ignore-line-directives`; a fixture set covers shapes the corpus lacks | AI | ✅ Resolved |
| AR-26 | Non-functional | Compiler time and memory | Measured at the baseline and after phases 4, 6 and 9; recorded without a threshold, as in RD-02, and reported on #340 | AI | ✅ Resolved |
| AR-27 | Non-functional | The 1% guard does not exercise the switch's shapes | Each switch change also records GCC and vbcc `.text` for one affected program | AI | ✅ Resolved |
| AR-28 | Stakeholder | A switch fix that breaks the 1% guard | The guard is hard: rework or re-batch the fix. Only the owner may waive it, per case | Project rule (RD-04 AC6) | ✅ Resolved |
| AR-29 | Stakeholder | A serious existing defect found during the byte-identical phases | Filed and held for phase 8. A memory-safety or silent-miscompile defect stops for the owner, who may approve it as its own commit; the baseline then moves to that commit | AI | ✅ Resolved |
| AR-30 | Stakeholder | An urgent release during G4 | No release is planned (requirements AR-12). The verified pre-G4 commit is recorded as the fallback cut | AI | ✅ Resolved |
| AR-31 | Stakeholder | Is layout data permanent? | It stays. RD-04 lists no reformatting, and removing it would change almost every output | AI | ✅ Resolved |
| AR-32 | Process | Documentation timing | Each phase updates the documents its change makes stale; phase 9 only re-checks | Project rule (AGENTS.md) | ✅ Resolved |
| AR-33 | Process | Gates and reviews | `make gate BASE=…` per phase, `make verify` once at close-out; review dispatch per AGENTS.md | Project rule (AGENTS.md) | ✅ Resolved |
| AR-34 | Technical | Complexity escalation | None: the crate, tree and printer are RD-04 requirements; tool changes are two flags on an existing tool. Rejected as larger: a parallel second emitter, a builders crate, per-operand target records | Project rule | ✅ Resolved |

## Coverage Map

> **Coverage**: 12/12 clusters · 12/12 categories · 63 candidates · 4 residual limits · Effort: high/xhigh→unavailable · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-22; artifacts: RD-04, requirements register, `compiler/{front,cbackend}` at `5c795872`, the 30 G4 board rows, spec 04/14/17, G2/G3 plans

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| C1 Feature gaps | RD-04 Musts and ACs against the design | facade, `setup`, `program/*`, driver | tracker text | 6 | AR-07, AR-09, AR-12, AR-21 | high |
| C2 Scope | dispositions, switch list | release index, limitations, spec cast tables | issue bodies | 6 | AR-18, AR-24 | high |
| C3 UX & presentation | error text, `#line`, documents | driver, `diag`, docs, site | live output | 4 | AR-17, AR-19, AR-32; #351 filed | high |
| C4 Behavioral | walks, names, lines, comparisons | `control`, `cleanup`, `arms`, `function/*` | `updates`, `checks` read in part | 6 | AR-15, AR-16, AR-17, AR-19–AR-21 | high |
| C5 Edge cases | ordering, escaping, depth | `typedefs`, `types`, parser, `drop` | row-pointer declarators unproven | 5 | AR-02, AR-22; #347, #350 filed | medium |
| C6 Integration | crate line, tools, tests | manifests, tests, gate, scripts | no compile probe | 6 | AR-03, AR-10–AR-12 | high |
| C7 Technical | exact text, tables, equality | `expr*`, `calls`, `types` | no build | 6 | AR-05, AR-13–AR-15, AR-17 | high |
| C8 Data & state | records, identity, order | `table`, `actions`, `concrete` | verifier only searched | 6 | AR-05, AR-06, AR-08, AR-12 | high |
| C9 Naming | module and term collisions | crate roots, spec-test imports | no compile probe | 5 | AR-09, AR-10 | high |
| C10 Security | text reaching C unescaped | `names`, `render`, lexer, notices | derived-list licensing not reviewed | 5 | AR-21, AR-26; #346–#348, #350 filed | high |
| C11 Non-functional | time, memory, size | `bench`, `compile_time`, G2/G3 data | no measurement | 3 | AR-23, AR-26, AR-27 | high |
| C12 Stakeholders | releases, B2, reviewers | registers, roadmap, `RELEASE.md` | board not read | 5 | AR-04, AR-28–AR-31 | high |

**Source note:** candidates were merged by root cause into AR-02 to AR-32. Two were resolved from evidence alone (closing rows for ASM-WS3-008 and the #190 residual) and became tasks. No optional candidate was reported (strict scope).

## Resolution notes

**Provenance shared by every delegated row.** Eligibility: implementation mechanism, sequencing or test strategy inside RD-04. Objective: RD-04. Evidence: the planning measurements in [02](02-current-state.md) and the cluster results above. Policy version 1; root invocation `ad-20261222-rd04`.

**AR-05, AR-12, AR-14, AR-15 (high impact).** One blind `design-challenger` decided the same four questions.
Challenger: converged on all four, and on 65,536 for AR-02; whole direction `Justified`. Confidence: High for AR-05, AR-14 and AR-15, Medium for AR-12.
- AR-05 rejected: rewriting the graph with ids (touches every callee match and the verifier) and per-operand targets (planned check conditions have no site). Counterargument: it writes the "unique elsewhere" guess into the IR. Reopen if two callers need different answers for one key.
- AR-12 rejected: read-only copies (the verifier would check other objects than the backend reads) and a fourth crate (cannot reach private fields either). Counterargument: a feature adds a build configuration. Reopen if the isolated check does not reject the deliberate violation in ST-30; the source test then stands alone.
- AR-14 rejected: top-down with one bridge (fails on the expression cycle) and a parallel emitter (loses per-module bisection). Counterargument: `Verbatim` can hide a wrong tree behind right bytes, hence the falling count. Reopen if a module cannot be converted byte-identically.
- AR-15 rejected: structural equality from the start (it differs on groups and on `Verbatim`, which would change ownership code). Reopen if the property test finds a pair where text and structure disagree.

**AR-23.** The first draft used the by-value zero helper. C11 showed it could add a full struct copy to a small Amiga stack without `W10004` seeing it, so the spelled form replaced it.
