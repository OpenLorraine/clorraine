# Preflight report: Candidate cleanup

> **Iteration 1** (2026-12-12): FAIL — 5 major, 6 minor, 0 critical. Independent auditor (general agent, read-only).
> **Resolution**: all 11 findings resolved in the plan (below); no owner input needed: PF-03 follows the spec grammar, the rest are design or documentation corrections inside AR-01..AR-09.
> **Status**: ✅ PASS after resolution

| ID | Sev | Finding (short) | Resolution |
|---|---|---|---|
| PF-01 | major | #261 generic receivers undesigned: a bare `x: T` receiver reports `E10212` at declaration; `c.p.readVolatile8()` with `c: U` reports `E10212` at the instance (`instance_check.rs` `dot_call_report`); `lower_intrinsic_call` refuses type-parameter callees | AR-20: a type-parameter receiver is judged per instance as the free form (deferred conversion to `raw uN`); `dot_call_report` accepts the six names and judges the receiver's instance type; lowering routes the receiver as the free form's operand. ST-08b positive/negative generic rows. Fallback (AR-20): a shape that needs an emitter change beyond the existing intrinsic stays a documented residual on the #261 row |
| PF-02 | major | Sema has three dot-call entry points (`Member` callee, dotted value path with no receiver expression, module-path receiver `Hw.REG.readVolatile16()` → `E10219` today) | R3 names all three; the receiver is checked by its known type against `raw uN` at the receiver (no argument expression needed). ST-06 adds `R8.readVolatile8()`, imported `Hw.REG.readVolatile16()`, `(p).readVolatile8()` |
| PF-03 | major | The free forms have no arity check (`writeVolatile8(p)` stores 0) | AR-19: the dot form accepts only the grammar's operand count (spec grammar `volatile_intrinsic`), reporting `E10308`; the free-form gap is filed as #299 (out of scope, AR-01) |
| PF-04 | major | Index expressions above a prefix (`(unsafe *p).arr[*q] = 1`), `(unsafe *hp).ptr[0] = 5`, `(unsafe hp).ptr[0] = 5` and compound forms missing | R2 states each index expression is judged by its position; ST-03c parity rows (store vs read, same codes, counts and relative columns) |
| PF-05 | major | Appending `text-width` puts it after `chip-io`, which must stay last; no per-probe timeout exists (one 300 s window) | AR-14: inserted after `text-clip`; 4.1.1 measures the probe's run time against the 300 s window |
| PF-06 | minor | 02 §Gate selection wrong for `own/` and `build.rs` | Corrected; ST-11 is the only corpus evidence for phases 2–3 |
| PF-07 | minor | Already-rejected unprefixed spellings gain reports (`(*pw).p.f = 4`: 1 → 2) | Named as an R6/ST-11 exception class |
| PF-08 | minor | Probe text, output fields and C saturation idiom unspecified | AR-14 and R4 specify them |
| PF-09 | minor | Nullable raw receiver, `(unsafe p).readVolatile8()`, call-result receiver; "same diagnostics" undefined | ST-08 rows added; nullable receiver gets no non-null check (as the free form); "same" = same code and message, reported at the receiver's or call's site as the free form's operand/call |
| PF-10 | minor | `site/language/mmio.md` shows only the free form; ST-07 needs `#line` normalization | R7 adds the dot spelling to `mmio.md`; ST-07 emits both twins as `main.clo` in separate directories |
| PF-11 | minor | Execution began before preflight and the plan commit; readiness exhaustion behavior; ST-01 directories | Recorded in 99 (start note); exhaustion panics with a message; ST-01 uses one directory per round under a unique tag. Phase 2 red was taken before the `own/expr.rs` change; later red runs use a baseline build in a scratch worktree |
