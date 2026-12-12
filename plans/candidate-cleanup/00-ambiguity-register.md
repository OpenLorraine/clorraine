# Ambiguity Register: Candidate cleanup

> **Gate**: ✅ GATE PASSED (2026-12-12; re-passed after preflight iteration 1) — 20 rows: 12 user decisions, governing-artifact or strict-scope rulings, 8 delegated technical decisions; 0 open, 0 deferred
> **Mode**: auto-design (requested by the owner mid-planning, after AR-01..AR-09 were answered by the owner)
> **Root invocation ID**: ad-20261212-candidate-cleanup · **Policy version**: 1
> **CodeOps Artifact Schema**: 1

| # | Category | Item | Resolution | Authority | Status |
|---|---|---|---|---|---|
| AR-01 | Scope | Which issues | #296, #261, #294, #263 as one short plan; #264 (runtime clipping) excluded; #296 first so the later gates do not hit the flake | User (2026-12-12: "option 2 first, without #264, as a short plan, mainly to fix the flaky test before the long G1 gates") | ✅ Resolved |
| AR-02 | Technical | #296 fix | Test-only: the stand-in helper returns only once the written script executes; a stress regression test; no driver change | User | ✅ Resolved |
| AR-03 | Behavior | #261 meaning of `p.readVolatile8()` | The free form `readVolatile8(p)`: receiver first, the free form's checks and `E10604` outside `unsafe`, a callable field of that name wins (field first), per-instance in a generic body as the free form is | Governing artifact: spec 04 §11 ("callable as free functions, so dot-call works"), F8, 17-codegen dot-call row | ✅ Resolved |
| AR-04 | Constraint | #261 under the pre-gate rule | Allowed as G0's corrected false rejection reaching the existing emitter: sema plus an `own/call.rs` route to the existing `ValueKind::Intrinsic`, as `xs.len()`/`slice` take; byte-identical C for every program accepted today; the dot form emits the free form's C | User | ✅ Resolved |
| AR-05 | Behavior | #294 store rule | A store judges each raw step as the read does: covered only inside the prefix's operand (spec 04 §7). Rejects store spellings that build today (02 §#294); **Breaking** CHANGELOG entry | User (confirmed Breaking) | ✅ Resolved |
| AR-06 | Behavior | #263 width | Exact: measure in chunks that cannot wrap a `WORD`, sum as `LONG`, saturate at `0x7FFFFFFF`; the 32,767-character count clamp goes | User | ✅ Resolved |
| AR-07 | Testing | #263 proof | New test-only probe `text-width` in `sdk-a500-fault-cleanup` with topaz 8 and the proportional diamond 12 | User | ✅ Resolved |
| AR-08 | Architecture | File-size verdicts | Defer all four splits (02 §File-size verdicts) | User | ✅ Resolved |
| AR-09 | Delivery | Gates and commits | `make gate BASE=<phase base>` per phase (phase 4 selects `verify`); `--auto-commit`; one push at the end with the two roadmap commits; close fixed issues with evidence | User | ✅ Resolved |
| AR-10 | Scope | `unsafe f();` on a `void` call reports `E10217` (found in planning) | Out of scope under AR-01; filed as #297 (G0/Later, Inbox). Tests write `unsafe { p.writeVolatile8(v); }` | Strict scope (AR-01) | ✅ Resolved |
| AR-19 | Behavior | Dot-form argument count (PF-03) | The dot form accepts only the grammar's operand count (spec grammar `volatile_intrinsic`: one for a read, two for a write), else `E10308`; the free forms' missing arity check is filed as #299 and stays out of scope (AR-01) | Governing artifact: grammar.ebnf §7, spec 04 §11 | ✅ Resolved |
| AR-20 | Technical | #261 generic receivers (PF-01) | See resolution note AR-20 | AI — delegated by --auto-design | ✅ Resolved |
| AR-21 | Technical | A volatile dot call in a module-level initializer (SR-001/CR-01) | See resolution note AR-21 | AI — delegated by --auto-design | ✅ Resolved |
| AR-22 | Behavior | Raw-element store bypass (CR-P1) and a literal `null` receiver (CR-04) | CR-P1 folded into #294 under the owner's AR-05 ruling (a store judges each raw step as its read; Breaking): `check_place_raw` keeps the element type. CR-04: `null.readVolatile8()` stays rejected (`E10010`) while `readVolatile8(null)` is accepted; recorded on #299 (free-form operand checks) | User ruling AR-05 / AI — delegated by --auto-design | ✅ Resolved |
| AR-18 | Scope | `p.f++` outside `unsafe` reports `E10600` twice (found in phase 2) | Out of scope under AR-01; filed as #298 (G0/Later, Inbox). ST-05b pins update parity with the unprefixed twin, not a count | Strict scope (AR-01) | ✅ Resolved |
| AR-11 | Technical | #294 mechanism | See resolution note AR-11 | AI — delegated by --auto-design | ✅ Resolved |
| AR-12 | Technical | #261 mechanism | See resolution note AR-12 | AI — delegated by --auto-design | ✅ Resolved |
| AR-13 | Technical | #263 chunk bound | See resolution note AR-13 | AI — delegated by --auto-design | ✅ Resolved |
| AR-14 | Testing | #263 probe mechanics | See resolution note AR-14 | AI — delegated by --auto-design | ✅ Resolved |
| AR-15 | Testing | #296 test mechanics | See resolution note AR-15 | AI — delegated by --auto-design | ✅ Resolved |
| AR-16 | Testing | Task verify commands | See resolution note AR-16 | AI — delegated by --auto-design | ✅ Resolved |
| AR-17 | Process | Review dispatch | See resolution note AR-17 | AI — delegated by --auto-design | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters (inline fallback) · 12/12 categories · 9 candidates · 3 residual limits · Effort: high→unknown (host disclosure unavailable) · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-12; artifacts: issues #296 #261 #294 #263, `build.rs`, `sema/call.rs`, `own/call.rs`, `own/expr.rs`, `shim_hosted_amiga.c`, the fault-cleanup gate, and the probes in [02](02-current-state.md)

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| Product and scope | The four issues, nothing more | Issue bodies; limitation rows; #264 exclusion | — | CV-01 (#297 found) | AR-01, AR-10 | High |
| Behavior and edges | Store/read parity; dot vs free form; long text | 26 store/read/update probes (#294); dot, free, generic, const, field-shadow probes (#261); count > 32,767 and empty text (#263) | Kerning pairs (Amiga fonts have none: kern is per glyph) | CV-02 compound forms, CV-03 `(unsafe (*pw).p).f`, CV-04 field shadowing, CV-05 count clamp | AR-05, AR-03, AR-06 | High |
| Technical and data | TextLength formula, `cl_font`, test helpers | `cl_font_wrap` single creation point; `TextFont` tables; existing `len` dot route | The ROM's exact proportional branch (bound made conservative instead) | CV-06 bound, CV-07 dot route | AR-13, AR-12 | Med |
| Risk and stakeholders | Pre-gate rule, Breaking, gate cost, reviewers | Release ladder; `gate.py` rules; reviewer routing | Physical hardware | CV-08 Breaking, CV-09 `verify` cost | AR-04, AR-05, AR-09 | High |

**Source note:** CV-01 → AR-10; CV-02, CV-03 → AR-05/AR-11; CV-04 → AR-03; CV-05 → AR-06; CV-06 → AR-13; CV-07 → AR-12; CV-08 → AR-05; CV-09 → AR-09.

## Resolution notes (delegated)

Every note below: **Authority**: AI — delegated by --auto-design · **Policy version**: 1 · **Root invocation ID**: ad-20261212-candidate-cleanup.

### AR-11 — #294 mechanism

- **Eligibility**: compiler mechanism inside the owner's AR-05 rule; no behavior beyond it.
- **Objective**: a store target judges each raw step exactly as the read of the same spelling does.
- **Decision**: replace `has_unsafe_prefix` (which walks *down* the bases and covers the whole target if any base is prefixed) with a coverage count: the number of `Member`/`Index` steps above the outermost `unsafe` on the target's base chain, or none. `check_place_raw` judges projection *i* of *n* (root outward) as covered when `i < n - k`. On the dereference path the dereference is covered when a prefix sits on the chain above it, and each raw step after the dereference (a member through a raw value, an index on a raw value) is judged with the same count. A top-level prefix (`unsafe p.f = v`, `unsafe *hp.ptr = v`) keeps covering the whole target. The count lives in `check_place_raw`, so `check_update` (`x++`) gets the same rule: `(unsafe p.q).f++` is accepted as its read is (a false rejection at base, found while implementing).
- **Evidence**: probes in 02 §#294; `own/expr.rs` `check_assign`, `check_place_raw`, `raw_deref_store_target`; update forms already judge as reads.
- **Rejected alternatives**: prefix only at the top (would reject `(unsafe *p).f = v`, which its read accepts); judging the target as a value read (reads a partly moved field; `check_place_raw` walks projections for that reason).
- **Strongest counterargument**: place projections might not map one-to-one to the AST steps above the prefix. Answer: only `Member` and `Index` steps can sit above it, each is one projection; ST-05 pins every mixed shape.
- **Confidence**: High — would drop if a projection kind without an AST step appeared above a prefix.
- **Hardening**: in-context layers; no challenger (reversible, test-pinned, behavior already ruled).
- **Reopen triggers**: a mixed shape in ST-05 disagrees with its read twin.

### AR-12 — #261 mechanism

- **Eligibility**: compiler mechanism inside AR-03/AR-04.
- **Objective**: the dot form is the free form, reaching the existing emitter.
- **Decision**: mirror the `len` dot route. In sema, when a dot call names one of the six volatile intrinsics and no field or function resolves, check it as the free form with the receiver as the address (`check_volatile_address`, then the value for a write). In `own/call.rs`, lower it to `ValueKind::Intrinsic` with the receiver first, reporting `E10604` outside `unsafe` where the free form reports it. The call is not added to `dot_intrinsic_calls` (that set routes `assert`/`panic` statements to `emit_dot_intrinsic`).
- **Evidence**: `own/call.rs` builtin route for `len`/`slice`/`rawSlice`; `codegen/calls.rs` emits by intrinsic name; probe g4 (a callable field `readVolatile8` is legal and wins).
- **Rejected alternatives**: a parser rewrite (field-first resolution needs types); extending `emit_dot_intrinsic` (statement-only; a read is a value).
- **Strongest counterargument**: a second route for the same intrinsic can drift from the free form. Answer: ST-07 compares the emitted C of each dot form with its free form.
- **Confidence**: High.
- **Hardening**: emission-integrity auditor at the phase review.
- **Reopen triggers**: any corpus emission difference; dot and free forms emitting different C.

### AR-13 — #263 chunk bound

- **Eligibility**: runtime algorithm inside AR-06.
- **Objective**: an exact width with no `WORD` wrap at any font.
- **Decision**: in `cl_font_wrap`, compute a per-glyph bound `max(tf_XSize, |CharSpace[i]|) + |CharKern[i]|` (tables used when present) over `tf_LoChar..tf_HiChar` plus the default glyph; `chunk = clamp(32767 / max(bound, 1), 1, 32767)`, stored in `cl_font`. `cl_text_width` sums `TextLength` over chunks of at most `chunk` characters as `LONG`, saturating at `0x7FFFFFFF`. The temporary `RastPort` is fresh (`AlgoStyle` 0, `TxSpacing` 0), so no style term is needed.
- **Evidence**: `cl_font_wrap` is the only creation point; `TextLength` is additive per glyph (Amiga fonts have per-glyph kerning only).
- **Rejected alternatives**: a per-call table scan (up to 257 entries per measurement on a 68000); a fixed chunk (not exact for advances above 1,023 pixels).
- **Strongest counterargument**: the bound is conservative for proportional fonts, so it may take more calls than needed. Cost is one extra call per about 2,700 characters at a 12-pixel advance.
- **Confidence**: High.
- **Hardening**: amiga-platform-reviewer at the phase review; ST-10 on A500/KS1.3.
- **Reopen triggers**: the diamond row of ST-10 differs from its slice sum.

### AR-14 — #263 probe mechanics

- **Decision**: `examples/robustness/crash-safety/text-width.clo`, inserted in the fault-cleanup `CASES` after `text-clip` (`chip-io` stays last, PF-05), memory column `-` (diskfont.library stays resident). Texts are built on the heap by repeating a 50-byte pattern that holds printable ASCII glyphs of every width class plus byte 1 (below both fonts' `LoChar`, so the default glyph is measured). Topaz 8 (`defaultFont`, fixed 8 px): the 5,000- and 40,000-byte widths must be exactly 40,000 and 320,000. Diamond 12 (`openDiskFont`, `FONTS:` assigned by the gate): each of the two widths must equal the sum of `textWidth` over its 50-byte slices and be greater than 32,767. Output: `textwidth: ok topaz 40000 320000 diamond true true` (the two `true`s: 5,000 and 40,000 bytes, each equal to its slice sum and above 32,767; AP-03).
- **Rejected alternatives**: extending `text-clip` (its chip-memory check forbids loading diskfont.library); changing `examples/amiga/diskfont.clo` (a user-facing acceptance example).
- **Confidence**: Med — the probe's run time on a 68000 is not yet measured; 4.1.1 measures it against the gate's single 300 s done-marker window; reopen if the whole run no longer fits.

### AR-20 — #261 generic receivers

- **Eligibility**: compiler mechanism inside AR-03 (the dot form is the free form, per instance as the free form is) and AR-04 (reach the existing emitter only).
- **Decision**: a type-parameter receiver (bare `x: T`, or a member path `c.p` on `c: U`) defers the address conversion to the instance, as the free form's operand does; `own/instance_check.rs` `dot_call_report` treats the six names as the intrinsic and judges the instance receiver type against `raw uN` (`E10200`); `lower_intrinsic_call` routes the receiver as the free form's first operand. **Fallback**: a generic shape that would need an emitter change beyond `ValueKind::Intrinsic` stays rejected and is kept as a narrowed residual on the #261 limitation row, with an issue comment.
- **Rejected alternatives**: leaving all generic receivers as residuals (the free form works there, so parity is reachable without new emission).
- **Confidence**: Med — depends on how the generic body is lowered; ST-08b decides.
- **Reopen triggers**: an ST-08b row needs a codegen change.

### AR-21 — module-level initializer

- **Decision**: in a module-level initializer the dot form stays unresolved (`E10212`, the baseline behavior), documented with the free form as the workaround. Module initializers are emitted by codegen from the written form (`lower_global_intrinsic`), which does not see the checker's record; routing it there would add a `codegen/` path beyond AR-04's grant. The `E10604` hook in `check_initializer_reads` is dropped with it (SR-003/CR-03 moot).
- **Rejected alternatives**: routing in `lower_global_intrinsic` (a codegen change under the pre-gate rule; would need an owner ruling).
- **Reopen triggers**: the owner rules codegen routing allowed, or G4 makes the IR the only emitter input.

### AR-15 — #296 test mechanics

- **Decision**: `stand_in_compiler` writes and marks the script executable, then runs it once (with an `-o` inside the scratch directory) until the spawn no longer fails with `ExecutableFileBusy`, bounded at 50 tries × 20 ms, then removes the readiness output. `compile_stand_in`'s retry loop goes. Regression test: four threads spawn `true` in a loop while 40 GNU stand-ins are written and compiled; every recorded line is the GNU line. Red evidence: the same test with the old helper, run repeatedly; the observed failure count is recorded.
- **Confidence**: Med — red evidence for a race is probabilistic; if it never fails in 20 runs, the mechanism is shown instead by a deterministic probe that holds a write handle open (recorded, not committed).

### AR-16 — Task verify commands

- **Decision**: task verify runs the touched suites in the container (`cargo test --lib clorraine::build`, `cargo test --test candidate_cleanup_spec_test`). The phase gate is `make gate BASE=<phase base>`, the close-out gate `make gate BASE=<plan base>`. Evidence: `cargo test --lib clorraine::build` runs 5 tests (2026-12-12).

### AR-17 — Review dispatch

- **Decision**: phase 2 (#294): correctness-reviewer + semantics-reviewer + memory-safety-auditor. Phase 3 (#261): those three + emission-integrity-auditor. Phase 4 (#263): correctness-reviewer + amiga-platform-reviewer. Phase 1 is test-only: correctness-reviewer. At most two reviewers at once (shared host).
