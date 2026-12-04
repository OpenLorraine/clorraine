# Task T-08 Phase B: Fix the v1.4.1 residuals (#205's eight plus #207 and #208)

> **Type**: Task (lightweight) · **CodeOps Artifact Schema**: 1
> **Progress**: 19/19 tasks (100%)
> **Reasoning**: high — parser, sema, and per-instance rule changes plus two Amiga shim fixes with FS-UAE gates
> **Register**: [00-ambiguity-register.md](00-ambiguity-register.md) (✅ GATE PASSED; AR-1–AR-34)
> **Preflight**: [00-preflight-report.md](00-preflight-report.md)
> **Hand-off**: #205 (Phase B of the combined v1.4.1 release)
> **Baseline**: Phase A head `e95fe03f` on `release-1.4.1`
> **Phase baseline**: `be371af3` (plan commit; review diffs start here); scope mode: strict

## Objective

Fix the eight residuals #205 lists (#155, #160, #163, #164, #166, #169,
#141, #143), plus #207 and #208, which the owner added over #205's cap
(AR-22, AR-23). Each fix comes with a regression that fails before it. Then hand
the branch to Phase C, which releases Phase A and Phase B together as v1.4.1.

**Smallest viable design:** one new regression suite with one case group per
issue, one local fix per root cause, and two FS-UAE gate extensions. No new
diagnostic code, no new compiler pass, no new test hook, no API change, and no
specification change (AR-1–AR-4 keep every rule the frozen spec states, and
AR-17 makes generic literal typing follow spec 04 §5).

**Out of scope** (#205): #167, #146, #158, #148, #149, #157, #183, #172, #176,
#177, and every other open issue. A new defect found during Phase B gets a new
issue and waits for after 1.4.1. Version bump, tag, changelog, release notes,
`make verify`, and publication belong to Phase C.

## Analysis

Reproduced on the baseline with `target/debug/clc --profile host` and
`cc -std=c99 -O0 -Wall -Wextra -Werror`:

| Issue | Today | Root cause | Fix (AR) |
|---|---|---|---|
| #169 | `func f(a: W<W<i32>>, b: i32)` reports `E20000`; `offsetof(P<W<u8>>, n)` reports `E10219`; `pair<W<W<i32>>, i32>(…)` reports `E10300` | `parse_type_args` (`compiler/src/parse/types.rs`) takes a `,` as the next type argument while a split `>>` still owes the enclosing list its `>` | Do not take `,` while `pending_gt > 0` (AR-9) |
| #160 | `a < f<…64 levels…>(2)` reports `E20009`; a 66-operand `<` chain reports `E20009` instead of `E10222` | The type-argument attempt at `a <` reads `f` as a type one level deeper, and `cross_limit` (`compiler/src/parse/mod.rs`) reports the written-type crossing as definitive inside the attempt | Scan ahead on a written-type crossing inside a type-argument attempt; report only if the reading would be kept (AR-7) |
| #155 | `let a = 0x100000000` is accepted and prints `0`; the decimal `3000000000` reports `E10202` | `check_int` (`compiler/src/sema/expr.rs:698`) records a pending default only for a decimal literal | Record the pending default for a hex or binary literal above `0xFFFF_FFFF` (AR-1); the annotated `i32 = 0xFFFFFFFF` keeps `E10202` (AR-2) |
| #166 | `b == 2` emits C that fails `-Werror=bool-compare`; `b == 1` and `b == n` (an `i32` variable) are accepted | The `Eq`/`Ne` arm of `binary_result` (`compiler/src/sema/ops.rs:321`) checks each operand's comparability but never the pairing; `adapt_literal` (`:257`) lets a literal next to `bool` compare by value | Report `E10200` for every `bool`/integer pairing (AR-3) |
| #163 | `x + 3000000000` in `g<T>` with `T = i32` prints `-1294967295`; `x == 3000000000` fails `-Werror=sign-compare`; `u8` with `300` reports `E10200` | `adapt_literal` defers the literal's fit to the instance but records nothing, so no instance judges it | Type the literal as `T` (AR-17) and record it as an `OpaqueConversion` with its concrete `i32` source; the audit (`compiler/src/own/instance_check.rs:3224`) judges integer instances (`E10202`) and `bool` instances of `==`/`!=` (`E10200`) only (AR-8, AR-18). Also: `x ⊕ literal` is typed `i32` today (`ops.rs:406–410`), so `return x + 3` is rejected for every non-`i32` instance, a float instance truncates (`let y = x + 3` with `T = f64` gives `4` for `1.5`, #209), and a narrow instance computes at `i32` (`u8` 255 + 3 gives `258`). AR-17 changes the last two observable values (AR-24) |
| #164 | `T(7)` and `T(x)` emit a call to an undeclared C function `T` | `callee_type` (`compiler/src/sema/mod.rs:1531`) returns `None` for a type-parameter name, so `T(7)` takes the value-call path (`compiler/src/sema/call.rs`), which accepts an unknown callee; `check_type_cast` never sees it | `E10201` "cannot cast '<from>' to '<T>'" (AR-4) |
| #208 | `func eq<T>(x: T, b: bool): bool { return x == b; }` with `T = i32` is accepted | The `Eq`/`Ne` arm accepts a `T` operand next to `bool`, and no instance judges the pairing | Record the operand pair; the audit applies AR-3 per instance (AR-23) |
| #207 | `let y = T;`, `T[0]`, `T[2](x)`, `T.v`, and `let y = F;` (a callable-bound parameter) are accepted and emit an undeclared C name | `check_name` (`compiler/src/sema/expr.rs:138`) and `check_qualified` (`:741–803`) do not reject a type parameter's name in value position | `E10219` in both places (AR-22) |
| #141 | (code reading) | `cl_layer_new`, `cl_layer_free`, `cl_layer_move`, and `cl_layer_size` (`compiler/runtime/shim_hosted_amiga.c:7324–7460`) return without `WaitBlit()` after `CreateUpfrontLayer`, `DeleteLayer` (twice: `cl_layer_free` and `cl_layer_new`'s out-of-memory path, `:7357`), `MoveLayer` (returned directly), and `SizeLayer` | `WaitBlit()` after each call (AR-10) |
| #143 | (code reading) | `cl_gt_add` sets `ng_GadgetText = item->text` for every kind (`compiler/runtime/shim_hosted_amiga_optional_ui.c:148`), so text and string gadgets draw their content again as a clipped label | `ng_GadgetText = NULL` for `TEXT_KIND` and `STRING_KIND` (AR-10) |

**Correction to #205.** The #143 gate #205 names (`sdk-a1200-workbench` and
the menu goldens) does not run a GadTools text or string gadget; the gated
GadTools program is `examples/amiga/optional-intuition.clo` in
`sdk-a600-addons` (AR-5), whose gadgets move right so the gate can fail
before the fix (AR-19). No golden is regenerated.

**Found in preflight and added by the owner** (AR-22, AR-23): #207 (a type
parameter used as a value, `let y = T;`, emits an undeclared C name) and #208
(a generic `x == b` pairing a type-parameter value with a `bool` is not checked
per instance).

**Overlap with Phase A** (AR-13): #169 and #160 touch the parser code #185
changed (`parse/types.rs`, the `pending_gt` guards); #163, #164, and #166 touch
sema and the instance audit #186 and #189 changed. The Phase A suite
(`compiler/tests/v141_bug_batch_spec_test.rs`, 28 cases) runs before every
commit through `cargo test --workspace`, and the groups below add explicit
controls.

## Tasks

Rules for every issue task:

- It starts with its failing cases; record the red run. A fix is done only
  when its group and the whole new suite are green.
- The same commit narrows or removes the issue's rows in
  `docs/known-limitations.md` and, where the row exists,
  `site/guide/known-limitations.md`, and the message says "known limitations:
  updated".
- Run `cargo test --workspace` in the container before the commit; commit
  through the git-commit skill (local only, AR-12).
- Update this plan's progress line after each task.

T-08B.1 comes first (it creates the suite). T-08B.2–T-08B.17 then run in the
listed order. T-08B.18 and T-08B.19 follow them.

- [x] T-08B.1 #169 (parser): ✅ (completed: 2026-12-04 00:40; red: 3 cases (E20000, E10300, E10219), controls green; the `offsetof` case reads field `v`, whose offset is not 0, so equality with the spaced form is a real check)
  - Add the `↳ T-08 Phase B` sub-row (🔄, linking this plan) under T-08 in
    `plans/00-roadmap.md` through the roadmap skill.
  - Create `compiler/tests/v141_residuals_spec_test.rs` with the bounded
    child-process, strict-build, sanitizer, and run helpers of
    `compiler/tests/v141_bug_batch_spec_test.rs` (AR-11).
  - Cases (red): `func f(a: W<W<i32>>, b: i32)` builds and runs;
    `offsetof(P<W<u8>>, n)` equals `offsetof(P<W<u8> >, n)` and runs; a generic
    call `pair<W<W<i32>>, i32>(…)` builds and runs.
  - Controls (green): a `,` after a single `>` (`P<W<i32>, i32>`) and a `,`
    inside the inner list (`W<P<i32, i32>>`) build and run.
  - Fix: no `,` while `pending_gt > 0` in `parse_type_args` (AR-9).
- [x] T-08B.2 #160 (parser): ✅ (completed: 2026-12-04 01:25; red: 3 cases (E20009), the 65-level controls green before and after; 5 scan unit tests)
  - Cases (red): `let r: bool = a < f<W^63<i32>>(2);` (63 nested `W` around
    `i32`, 64 levels) is accepted; a 66-operand `a < a < … < a` reports 64
    `E10222` and no `E20009`; a 70-element array literal of `a < b` elements
    reports no `E20009`.
  - Controls: a 65-level type argument reports exactly one `E20009` both as
    `a < f<…65 levels…>(2)` and as the standalone `f<…65 levels…>(2)`.
  - Fix (AR-7): on a written-type crossing inside a type-argument attempt,
    fail the attempt without `cross_limit` (which sets `too_deep` and moves
    the cursor) unless a scan from the attempt's `<` decides the reading would
    be kept. The parser records the running attempt's start position. The
    scan counts `<`, `>`, and `>>`, tracks `(`/`[` depth, ignores angle tokens
    inside `[…]`, decides "kept" only when the angle depth returns to exactly
    zero with `(` or `{` next, and decides "not kept" at `>>` past depth zero,
    an unmatched `)` or `]`, `;`, `{`, `}`, `=`, or the end.
  - Unit tests in `compiler/src/parse/` for the scan: closes before `(`;
    closes before `{`; stops at `;`, `=`, and `}`; `>>` counting and
    overshoot; an unmatched `)`; an extent with `<` inside `[…]`.
- [x] T-08B.3 #155 (sema): ✅ (completed: 2026-12-04 02:05; red: 2 cases accepted before; the cast case dropped per AR-25, #211 filed)
  - Cases (red): `let a = 0x100000000;` and a 33-bit binary literal report one
    `E10202` each at the literal.
  - Controls: `let b = 0xFFFFFFFF;` and `let c: u32 = 0xFFFF_FFFF;` build and
    run; `let d: i32 = 0xFFFFFFFF;` reports `E10202` (AR-2). A cast is a
    context that adapts the literal (AR-1), so `u32(0x100000000)` is not a
    #155 case: casts truncate a wide literal in every radix today, filed as
    #211 (AR-25).
  - Fix: pending default for a hex or binary literal above `0xFFFF_FFFF` in
    `check_int` (AR-1).
- [x] T-08B.4 #166 (sema): ✅ (completed: 2026-12-04 02:35; red: the six-comparison case was accepted before; controls green before and after)
  - Cases (red): `b == 2`, `b == 1`, `b != 0`, and `b == n` (`n: i32`) each
    report one `E10200` "cannot convert '<int>' to 'bool' implicitly" at the
    integer operand; `b == 3000000000` reports exactly one `E10200`.
  - Controls: `b == true` and `n == 1` build and run; `f == 1` with `f: f64`
    builds and runs (unchanged); `b + 3000000000` still reports one `E10222`.
  - Fix: the `bool`/integer pairing check in the `Eq`/`Ne` arm of
    `binary_result` (AR-3). Keep `adapt_literal`'s pending-default clear next
    to a `bool` operand, so a rejected literal reports once.
- [x] T-08B.5 #163 (sema and instance audit): ✅ (completed: 2026-12-04 03:20; red: 5 cases (accepted, E10200 instead of E10202, `4 258` instead of `4.5 2`); controls green; #209 fixed here)
  - Cases (red): with `T = i32`, `x + 3000000000` and `x == 3000000000` each
    report one `E10202` at the literal; with `T = u8`, `return x + 300`
    reports one `E10202` at the literal and no `E10200`; with `T = bool`,
    `x == 1` reports one `E10200`.
  - Controls: `return x + 3` with `T = u8` and with `T = u32` builds and runs
    (red today, `E10200`); `return x + 3000000000` with `T = u32` builds and
    runs; `x == 3` with `T = f64` builds and runs; `x == 1` with an enum `T`
    is unchanged; `p + 1` with `p: raw T` is unchanged; the Phase A #186 and
    #189 groups stay green.
  - Value changes (AR-24): `func g<T>(x: T): f64 { let y = x + 3; return f64(y); }`
    with `g(1.5)` prints `4.5` (prints `4` today, #209); `func h<T>(x: T): i32 { let y = x + 3; return i32(y); }`
    with `h(u8(255))` prints `2` (prints `258` today; the concrete `u8` twin
    already wraps).
  - Fix: `adapt_literal` types a literal next to a bare type-parameter operand
    as that parameter (AR-17) and records an `OpaqueConversion` with the
    literal's concrete `i32` source and its operator kind; the audit judges
    integer instances (`E10202`) and `bool` instances of `==`/`!=` (`E10200`)
    and skips every other instance (AR-18).
- [x] T-08B.6 #208 (sema and instance audit): ✅ (completed: 2026-12-04 04:00; red: four comparisons accepted before; controls green before and after)
  - Cases (red): `func eq<T>(x: T, b: bool): bool { return x == b; }` with
    `T = i32` reports one `E10200` "cannot convert 'i32' to 'bool' implicitly"
    at `x`; `x != b` likewise; `func eq2<T, U>(x: T, y: U): bool { return x == y; }`
    with `T = i32, U = bool` reports one `E10200`; a generic struct field
    `w.v == b` with `w: W<T>` and `T = i32` reports one `E10200`.
  - Controls: `eq` with `T = bool` and with `T = f64` builds and runs (the
    float pairing is unchanged, AR-3); `eq2` with two integer
    instances builds and runs; `x == 1` with `T = bool` still reports exactly
    one `E10200` (the T-08B.5 literal record, not a second report).
  - Fix (AR-23): for `==`/`!=` where either operand's type mentions a type
    parameter and neither operand is an integer literal, record the operand
    pair; the per-instance audit applies the AR-3 pairing rule to the
    substituted pair, once per site.
  - Out of scope: a member read on an opaque base (`c.v == b` with `c: U`) is
    typed `unknown`, so the rule does not see it; filed as #210, and the #208
    rows narrow to cite it.
- [x] T-08B.7 #164 (sema): ✅ (completed: 2026-12-04 04:35; red: three casts accepted before; controls green before and after; a rejected cast to a parameter yields `unknown`, so `F(x)` reports once)
  - Cases (red): `T(7)` reports `E10201` "cannot cast 'i32' to 'T'"; `T(x)`
    with `x: T` reports `E10201`; a callable-bound parameter's type name used
    as a cast (`F(x)`) reports `E10201`.
  - Controls: `i32(7)` in a generic body builds and runs; a module function
    named `T` called from `func g<T>` builds and runs; a value parameter named
    `T` called as a function value builds and runs.
  - Fix (AR-4): `callee_type` (`compiler/src/sema/mod.rs:1531`) returns the
    type-parameter type for a name in the function's type parameters that is
    not a value (`!self.name_is_value(name)`, as the `Box` rule at
    `compiler/src/sema/call.rs:55` does), and `check_type_cast` reports
    `E10201` for a bare type-parameter target. Check the `type_casts` record
    at `compiler/src/sema/expr.rs:75` is unaffected for an error.
- [x] T-08B.8 #207 (sema): ✅ (completed: 2026-12-04 05:10; red: five value uses accepted before; the T-08B.7 controls stay green)
  - Cases (red): `let y = T;`, `return T[0];`, `T[2](x)`, and `let y = T.v;`
    in `func g<T>`, and `let y = F;` in `func ap<T, F: func(T): T>`, each
    report one `E10219` "'<name>' is not declared" at the name.
  - Controls: the T-08B.7 controls (a module function and a value parameter
    named `T`) still build and run.
  - Fix (AR-22): in value position, a name that is one of the enclosing
    function's type parameters and not a value reports `E10219`, both in
    `check_name` (`compiler/src/sema/expr.rs:138`, beside the `Box` branch at
    `:153–161`) and for a dotted name's head in `check_qualified` (`:741–803`).
- [x] T-08B.9 #141 (Amiga shim): ✅ (completed: 2026-12-04 05:55; red: the source-shape case failed at `CreateUpfrontLayer`; the probe builds for hosted-amiga-13; the on-target run is in the T-08B.18 gate)
  - Case (red): extend `the_layer_helpers_wait_for_the_blitter_before_returning`
    in `compiler/tests/amiga_protocol_impl_test.rs` (AR-20): within each of
    `cl_layer_new`, `cl_layer_free`, `cl_layer_move`, and `cl_layer_size`, every
    `CreateUpfrontLayer`, `DeleteLayer`, `MoveLayer`, and `SizeLayer` statement
    is immediately followed by `WaitBlit();`, including the `DeleteLayer` on
    `cl_layer_new`'s failure path.
  - Fix: `WaitBlit()` after each call; restructure `cl_layer_move` and
    `cl_layer_size` to keep the result, wait, then return it.
  - Gate (AR-6): `examples/robustness/protocol/blit-race.clo` keeps its
    full-bitmap fill check, then frees that layer, clears the bitmap, and
    creates a 160×128 layer at (0,0) filled with pen 1 only inside the layer,
    so every later blit moves set bits onto clear ones. After each of
    `layerMove(+8,+8)`, `layerSize(+16,+16)`, a second `newLayer`, and
    `freeLayer` it takes two checksums two ticks apart and prints whether they
    match. The new expected line in
    `docker/scripts/a500-fault-cleanup-smoke.sh` is
    `blitrace: ok last true same true move true size true new true free true`.
    Update the probe's header comment.
  - Docs: `stdlib/std.amiga.layers.clo:66–67`, `docs/amiga-sdk/registry.tsv`
    row SDK-TXT-004 (text and evidence line), and the rows in both
    known-limitations files; state that the on-target proof runs on
    Kickstart 1.3 only, where the 2.0+ backfill does not occur.
- [x] T-08B.10 #143 (Amiga shim): ✅ (completed: 2026-12-04 06:55; red on target before the fix: `make sdk-a600-addons` failed with 2 colours in the crop `80x88+12+86` of the ×2 capture (screen 6..45 x 43..86); green after it)
  - Case (red): a GadTools test in `compiler/tests/amiga_protocol_impl_test.rs`
    (AR-20): `cl_gt_add` gives `TEXT_KIND` and `STRING_KIND` no
    `ng_GadgetText`; control: `BUTTON_KIND` keeps `item->text`.
  - Gate (AR-19): move the text and string gadgets in
    `examples/amiga/optional-intuition.clo` to x=48; add the crop strip check
    to `docker/scripts/a600-addons-smoke.sh`; run `make sdk-a600-addons`
    before the fix and record it red, with the exact crop rectangle, in this
    plan.
  - Fix: `ng_GadgetText = NULL` for those two kinds inside `cl_gt_add`
    (`compiler/tests/amiga_optional_impl_test.rs:517` pins the caller text);
    then `make sdk-a600-addons` green.
  - Docs: the `sdk-a600-addons` descriptions in `AGENTS.md` and the
    `Makefile`, and the rows in both known-limitations files.
**Phase B2** (AR-26, owner, 2026-12-04): the small follow-ups this release
filed, each with a failing regression first, in the same suite and under the
same task rules. #198 (row-slice ordering in the C emitter) is deferred to R6,
the typed C printer (#45, phase 4 of #147), so no Phase B2 item touches the
emitter (AR-32).

- [x] T-08B.11 #196 (sema): ✅ (completed: 2026-12-04 08:20; red: two reports before; the outer-struct control keeps one)
  - Case (red): `let w: S0 = S0 {};` reports exactly one `E10207`; control:
    `let w: S1 = S1 {};` (an outer struct holding the overlay) still reports
    one `E10207`.
  - Fix (AR-29): skip the declared-type check when the initializer is the
    overlay struct's own literal.
- [x] T-08B.12 #197 (sema): ✅ (completed: 2026-12-04 09:00; red: both shapes accepted before; controls green)
  - Cases (red): `const k = S1 {};` and `const k: S1 = S1 {};` report one
    `E10207` each at the name; `take1(G<S0> {})` with `func take1<T>(take g: T)`
    reports one `E10207` at the argument.
  - Controls: `func f<T>(p: raw T)` called with a pointer to an overlay
    builds; a non-overlay generic argument builds and runs; the Phase A #186
    group stays green.
  - Fix (AR-30).
- [x] T-08B.13 #211 (sema): ✅ (completed: 2026-12-04 10:05; red: both casts accepted before; the negative direction keeps the spec-pinned wrap, AR-28)
  - Cases (red): `u32(5000000000)` and `u32(0x100000000)` report one `E10202`
    "literal does not fit 'i32'" each at the literal.
  - Controls: `u32(3000000000)` prints `3000000000`; `u8(300)` prints `44`.
  - Fix (AR-28): `check_cast_operand` keeps the pending default of a literal
    outside `i32::MIN..=u32::MAX`.
- [x] T-08B.14 #195 (parser): ✅ (completed: 2026-12-04 11:40; red: the declarations were syntax errors; controls green; the parser unit test is covered by the spec cases at both declaration kinds, so none was added)
  - Cases (red): `let a: G<i32>= G<i32> { v: 1 };`,
    `let b: G<G<i32>>= …;`, and a module `const` with `G<i32>=` build and run.
  - Controls: `x >= y` and `x >>= 1` in expressions are unchanged; the #169
    and #185 groups stay green; `let a: G<i32>>= …` (one `>` too many) still
    reports a syntax error.
  - Fix (AR-31); parser unit tests for the pending `=`.
- [x] T-08B.15 #201 (spec test comment, AR-27): ✅ (completed: 2026-12-04 10:40; comment only, no assertion changed)
  - Reword the comment of `should_order_a_reverse_named_chain_in_linear_time`
    in `compiler/tests/deep_type_walks_spec_test.rs`: the 500-level strict
    build checks the definition order in C, and the 5,000-level strict build
    is pinned under a CPU bound by `v141_bug_batch_spec_test.rs`. No assertion
    changes. Close #201 as covered at release.
- [x] T-08B.16 #204 (sema + instance audit): ✅ (completed: 2026-12-04 11:55; red: the three operations accepted before; controls green; committed with #210, which shares its operand record)
  - Cases (red): `func one<U>(a: U): i32 { return a.v + 1; }` with
    `U = W<W<i32>>` reports one `E10222` "operator '+' is not defined for
    'W<i32>'" at `a.v`; `let y = a + 1;` with `U = W<i32>` reports one
    `E10222` at `a`.
  - Controls: the same functions with integer instances build and run;
    `p + 1` with `p: raw T` stays legal; the #163 cases stay green.
  - Fix (AR-33).
- [x] T-08B.17 #210 (sema + instance audit): ✅ (completed: 2026-12-04 11:55; red: accepted before; control green; committed with #204)
  - Case (red): `func g<U>(c: U, b: bool): bool { return c.v == b; }` with
    `S { v: i32 }` reports one `E10200` at `c.v`.
  - Controls: `S { v: bool }` builds and runs; the #208 cases stay green.
  - Fix (AR-34).

- [x] T-08B.18 Phase B gate and reviews: ✅ (completed: 2026-12-04; five reviews, then the re-review and three owner-approved narrow passes, the last clean; findings and rulings in `05-findings.md`; gate on `0b96ec4b`: `make check`, `make asan`, `make ubsan`, `make sdk-a500-fault-cleanup`, `make sdk-a600-addons` all green; filed #212–#223)
  - Run the new suite, `make check`, `make asan`, `make ubsan`,
    `make sdk-a500-fault-cleanup`, and `make sdk-a600-addons` (AR-14).
  - Dispatch the reviews (AR-21): correctness reviewer, memory-safety
    auditor, semantics reviewer, and emission-integrity auditor for the
    compiler issues of Phase B and B2; add `amiga-platform-reviewer` for #141 and #143. Each
    packet has the blast-radius and test-integrity steps.
  - Fix critical and major findings, re-review the fix diff once, re-evaluate
    both known-limitations files, and re-run the gate.
- [x] T-08B.19 Hand off to Phase C (AR-16): ✅ (completed: 2026-12-04; the owner gave the Phase C go-ahead on a clean final review)
  - In `plans/v1.4.1-bug-batch/99-execution-plan.md`, mark T-08.12–T-08.15
    deferred to the combined release and amend them: T-08.12's changelog and
    release notes list both groups (Phase B with B2), with #155, #164, #166,
    #195, #197, #204, #207, #208, #210, #211, and
    #163's typing change under "Changed" (a literal next to a `T` operand is
    typed `T`: a float instance no longer truncates, #209, and a narrow integer
    instance wraps at its own width, AR-24); T-08.15 also closes the ten Phase B
    issues, the seven Phase B2 issues, #209, and #205,
    leaving open any issue whose row stays narrowed.
  - Set the Phase B roadmap sub-row to ✅ and widen the T-08 row's title to
    both batches.
  - Comment on #205: the Phase B head, the gate evidence, the AR-5/AR-19
    correction (no golden regenerated, `sdk-a600-addons` instead of
    `sdk-a1200-workbench`), the owner's addition of #207 and #208, and any
    narrowed row with its open issue.
  - Stop: Phase C (`RELEASE.md` steps) needs the owner's go-ahead.

**Task verify:**

- Every task: `make -C docker exec CMD="cargo test --test v141_residuals_spec_test"`.
- T-08B.1–T-08B.17, before commit: `make -C docker exec CMD="cargo test --workspace"`.

**Verify (gate):** `make check && make asan && make ubsan`, then
`make sdk-a500-fault-cleanup` and `make sdk-a600-addons`, plus the reviews at
T-08B.18.

## Risks and guards

| Risk | Guard |
|---|---|
| #169/#160 change the parser code #185 changed | The #185 group in the Phase A suite; a `>>` control in each new group |
| #166 rejects sources that compare `bool` with `0` or `1` | It is the TY-1 rule (AR-3); `cargo test --workspace` and the corpus show any in-tree use; each one is a finding to fix at its source, never a spec edit |
| #163 adds per-instance reports and changes generic literal typing (AR-17) | Exactly one report per failing instance site; controls for fitting, float, enum, and `raw` instances; the emission-integrity audit (AR-21) |
| #160's scan is a heuristic over tokens | It runs only after a written-type crossing inside a type-argument attempt; the scan's stop rules and the 65-level controls keep the real crossing; each crossing scans at most to the end of the statement |
| The on-target #141 race may not fail before the fix | The source-shape case is the reliable red signal; the gate pins the post-fix behavior |
| Actions minutes are limited | Commits stay local; no push in Phase B |
