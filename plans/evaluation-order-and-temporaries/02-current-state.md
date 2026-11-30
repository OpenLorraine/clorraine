# Current State: Evaluation Order and Temporaries

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

Line numbers are at `a995cd87`. Behaviour was observed with the release `clc` in
`clorraine-sdk:windows-cli` (2026-11-28).

## Existing Implementation

### Operand order

- **Predicates.** `contains_update` (`compiler/src/own/lower.rs:7289-7331`) is true only for
  `++`/`--`. `expression_has_effects` (`compiler/src/own/call.rs:1477-1524`) is true for a call,
  an intrinsic call, an assignment, or an update, and false for names, members, and dereferences
  (so for volatile reads). `is_pure_value` (`own/lower.rs:7404-7437`) is the IR-level variant. No
  helper computes which locals a construct writes, lends, or captures, nor which locals are
  address-taken.
- **Calls** (`own/call.rs:336-751`). An argument is pinned only when an argument or the dot
  receiver contains an update (`:409-412`) or a later argument needs a statement fill and the
  earlier one has effects (`:418-428`, `:578`). Owned arguments are bound in a mode pass after all
  arguments are lowered (`:704-710`). Closure-call arguments (`own/lower.rs:195-212`) and
  intrinsic arguments (`:665-758`) are never pinned for order.
- **Binary operands** (`own/lower.rs:299-353`) pin only on an update; `/` and `%` operands go
  through `materialize_guard_operand`, a deferred `Materialize`. Codegen renders `left op right`
  in one C expression (`compiler/src/codegen/expr.rs:989-1100`).
- **Literals.** Struct literals pin only on an update or template placeholder
  (`own/lower.rs:428-431`) and are emitted as C compound literals `(ClP){ f(), g() }`, whose
  element order C99 6.7.8p23 leaves unspecified; array literals pin on an update
  (`:560-562`) and store elements one by one.
- **Already ordered:** template pieces (`own/lower.rs:3476-3542`), indexed store targets
  (`own/expr.rs:5063-5180`), dot receivers with updates.
- **Pins and fills.** `pin_update_value` (`own/lower.rs:2775-2818`) emits a `Statement::Assign`
  to a statement temporary at the operand's position in eager contexts and returns a deferred
  `Materialize` in guarded and loop-condition contexts. Deferred fills and index guards are
  emitted by `emit_guards` (`compiler/src/codegen/guards.rs:26-341`) just before the consuming
  statement, after every eager pin of that statement. Temporaries are declared at function top
  (`compiler/src/codegen/function.rs:609-655`).
- **Assignment** (`codegen/function.rs:1777-1931`): the old value is dropped before the store when
  the right side does not name the target, otherwise saved in `__cl_save` and released after the
  store; a right side that reads a *view* of the target is not detected.

### Temporaries

- **Generated owners** (`__cl_ownedN`) are generated locals moved to the function body scope by
  `move_binding_to_body_scope` (`own/lower.rs:7171-7186`) from `materialize_owned_argument`
  (`:6779-7095`), guard carriers (`:7049`), literal-read bases (`:4818`), and view backings
  (`adopt_view_backings`, `:5357-5361`, called from `own/call.rs:643` and `own/lower.rs:453`),
  with callers at `own/call.rs:547, 554, 673, 680, 708` and `own/lower.rs:205, 2997, 3495,
  5184-5216, 5723`. The
  comment "a fresh call result owns its storage only until the statement ends"
  (`own/lower.rs:5178-5180`) does not hold. They are released by the body scope's ladder
  (`compiler/src/own.rs:1411-1475`, `compiler/src/codegen/cleanup.rs`); in a loop each re-fill
  first releases the previous value (`codegen/function.rs:1896-1931`,
  `codegen/guards.rs:455-498`). Scoped owners (`materialize_scoped_owner`, `own/lower.rs:7122-7161`)
  stay in the declaring scope and back projection-root views (AR-B2).
- **Statement temporaries** (`__cl_tmpN`) register on `pending_releases` (`own.rs:865-874`,
  `:2222-2229`) and drain newest first after each statement (`own/statements.rs:135-160`) as
  `Statement::ReleaseTemp` (`codegen/function.rs:1301-1309`) with a recorded release event
  (`own.rs:2269-2295`); early edges carry copies (`own.rs:2253-2262`). The release types are
  keyed by temp id (`compiler/src/ir.rs:76-81, 492, 579-585, 853-881`).
- **Conditions today.** `if` and `switch` drain after the join (after the taken branch); a `while`
  condition temporary is released when the condition is re-filled and after the loop; `do`/`while`
  copies condition releases onto body returns (`own/loops.rs:190-265`); `for` init and step
  drain per clause (`own/loops.rs:279-406`); the element-loop iterable's temporary releases after
  the loop on the normal path (`own/loops.rs:745-781`), but it is a pending release
  (`materialize_value_type`, `own/lower.rs:4906-4909`), so `check_continue`, `check_break`
  (`own/statements.rs:1855-1890`), and the return path also release it on every early edge
  (`own.rs:2253-2262`), even a `continue` that stays in the loop (Gap 10). A loop header that
  holds statements takes the flat label-and-`goto` form (`loop_shape`, `own/loops.rs:834-850`);
  only a header with no statements keeps the structured `while (1)` shape
  (`codegen/control.rs:146-180`).
- **Return and defer.** `return e` stores the value, releases statement temporaries, runs the
  deferred inline cleanup, then jumps to the ladder (`codegen/cleanup.rs:374-536`, `:734-743`).
  Owners inside a `defer` body stay in the defer block's scope (`own/lower.rs:7172-7177`).
- **Liveness.** `own/liveness.rs` rejects a use only when every path reaches it through a recorded
  release (`:364-395`); generated owners record a release only in `run_scope_cleanup`
  (`own.rs:1435-1442`). Owners behind call-carried views carry no loan on the binding that holds
  the view, so the body-scope placement is what keeps them safe today (AR-8 evidence).
- **Module initializers** are not lowered through `own/` ("A module initializer has no IR function
  body", `compiler/src/codegen/program.rs:1142-1143`); the walk lowers through codegen's
  `lower_global` (`:3794`), binds only fixed-array or owned results (`:2943-2991`), and names
  locals `__cl_itmpN`. When the global's type stores view storage
  (`init_retain_owners = stores_view_storage(declared)`, `:1236-1241`, `:2855-2873`) its owners
  are retained for the whole program and residual fields of a member projection are freed inline
  (`:1285-1291`); every other init owner is released at the end of the whole init function
  (`:1167-1172`). Impure index, divisor, and cast operands are already stored at their position
  (`:2902-2925`), and literal elements are stored one by one in source order.
- **The view test** `may_carry_view` (`own/lower.rs:4557-4569`) recurses only through struct
  fields, so `Array<str>` (`struct Array<T> { data: Buffer; count: usize; }`,
  `stdlib/std.mem.clo:23-26`) and handles are not view-carrying; the borrow checker's lifetime
  candidate set `is_lend_candidate` (`compiler/src/borrow.rs:108-125`) does include handles, `raw`,
  `cstring`, `Box`, and `Array`. A callee may store a lent view argument into a writable-lend
  parameter (`add(borrow xs: Array<str>, v: str) { xs.push(v); }` is accepted).

### Increments

- A value-position `++`/`--` lowers to `ValueKind::Unary` (`own/lower.rs:295-298`) and is rendered
  as `++(x)`, `--(x)`, `(x)++`, `(x)--` (`codegen/expr.rs:807-810`). A statement update becomes a
  compound store with the unsigned form (`own/statements.rs:174-182`, `own/expr.rs:4611-4676`,
  `codegen/expr.rs:1066-1100`), except through a dereference, where the place-less arm
  (`own/expr.rs:4666-4674`) only evaluates the operand.
- `++`/`--` accept i8..i32, u8..u32, isize, usize, f32, f64 (`compiler/src/sema/ops.rs:97-116`).
- `-fwrapv` is passed on the m68k GCC legs only (`compiler/src/clorraine/toolchain.rs:57-141`;
  vbcc in `docker/scripts/{bench-shape,corpus-amiga}.sh` has none).

### Relevant Files

| File | Purpose | Changes Needed |
| ---- | ------- | -------------- |
| `compiler/src/own/sequencing.rs` (new) | — | E/T/S/R classifier and pin decision (03-02) |
| `compiler/src/own/statement_owners.rs` (new) | — | view-carrying classification and owner drain (03-03) |
| `compiler/src/codegen/updates.rs` (new) | — | update fill rendering (03-01) |
| `compiler/src/borrow.rs` | lifetime-elision candidates | the shared lend-capable predicate (03-03, 03-04) |
| `compiler/src/own/flow.rs` | scopes and flow state | a scope's own releases (the element-loop iterable, 03-03) |
| `compiler/src/own/tests.rs` | own unit tests | the `Release.temp` matches (03-03) |
| `compiler/src/own/lower.rs` | value lowering, pins, owners | route pins through the classifier; owners to the drain; value updates |
| `compiler/src/own/call.rs` | call lowering | classifier pins; owned arguments bound at their position |
| `compiler/src/own/expr.rs` | stores, updates, compound assignment | old-value pin; place-less update arm |
| `compiler/src/own/statements.rs`, `own/loops.rs`, `own.rs` | statement drain, conditions, loops | owner releases; condition drain points |
| `compiler/src/own/liveness.rs` | NLL | AR-24 loan of a nested owner |
| `compiler/src/ir.rs` | IR | release entries naming a generated owner |
| `compiler/src/codegen/{expr,guards,function,cleanup}.rs` | rendering | update fills; settled fills; owner releases; assignment order |
| `compiler/src/codegen/program.rs` | initializer walk | order, per-initializer release, updates |

## Gaps Identified

### Gap 1: Operands left in one C expression
**Current Behavior:** `pair(next(), next())` → `2 1`; `three(next(), one(next()), next())` →
`321`; `pair(counter + 0, next())` → `1 1`; `counter + next()` → 4; `g += bumpG()` → 111;
`pair(say(1), xs[i])` traps before printing; `pair(xs[gi], bumpi())` checks one index and reads
another; `pairv(len(s), eat(take s))` reads the moved `s`; a `borrow` capture and an `&x` alias
read late; `t() && pairv(next(), next()) == 12` is false; `ps2(mkS(), dig(mkS()))` → 21.
**Required Behavior:** source order (FR-1).
**Fix Required:** 03-02.

### Gap 2: Old value released before the right side
**Current Behavior:** `s = stringOf(v)` with `v` a view of `s` emits
`if (s) { FreeString(s); } s = NULL; s = cl_std_text_stringOf(v);` (heap use-after-free).
**Required Behavior:** FR-2. **Fix Required:** 03-02 §Assignment.

### Gap 3: Owners released at function exit
**Current Behavior:** probes 226/227/228/229/246/247 print every `drop` after the later
statements; 260 reads 0 bytes back; `if`/`switch` condition owners live to function exit.
**Required Behavior:** FR-3..FR-5. **Fix Required:** 03-03.

### Gap 4: A loop-carried view of a nested owner
**Current Behavior:** `while (i < 2) { u = stringOf($"m{i}"); i = i + 1; } println(u);` is accepted
and reads `__cl_owned1` after its release on the `continue` path (ASan heap-use-after-free).
**Required Behavior:** FR-6 (`E10030`). **Fix Required:** 03-03 §Nested owners.

### Gap 5: Signed value-position updates
**Current Behavior:** `return ++y;` at `INT_MAX` is a UBSan signed overflow on the host; vbcc
sees the same C. **Required Behavior:** FR-7. **Fix Required:** 03-01.

### Gap 6: Statement update through a dereference emits nothing
**Current Behavior:** `unsafe { (*q)++; }` leaves the pointee unchanged. **Required Behavior:**
FR-8. **Fix Required:** 03-01.

### Gap 7: Module initializers
**Current Behavior:** `let g: i32 = pair(next(), next());` → 21; `let a: u8 = idOf(tok(1)); let
b: i32 = say(9);` prints `say 9` before `drop 1`; `let b: i32 = a++;` overflows under UBSan.
**Required Behavior:** FR-9. **Fix Required:** 03-04.

## Test pins

- Immutable spec tests that constrain the design (AR-21): `codegen_run_spec_test.rs:1141-1155,
  1355-1396`; `non_lexical_lifetimes_spec_test.rs` (its `held` programs: 33 `let held` bindings);
  `def_zero_critical_spec_test.rs:474-499` (pins `__cl_itmp1.a = NULL;` and
  `FreeString(__cl_itmp1.b)` for a module-level member read of a struct-literal result);
  `slice_temporary_integrity_spec_test.rs:1177`; `def_backlog_closeout_spec_test.rs:615, 622, 628`;
  `def_backlog_completion_spec_test.rs:702-767`; `def_raw_store_integrity_spec_test.rs:729`;
  `stage_spec_test.rs:1490-1494, 2621`; `conditional_projection_residue_spec_test.rs:3284-3314,
  10345, 10496, 10524, 19140, 19172`; `checker_conformance_spec_test.rs:1893`;
  `def_zero_emission_spec_test.rs:605`. No spec test pins `++`/`--` text or condition-temporary
  timing.
- Impl-test pins that may change for the intended emission: a raw update spelling (`)++`) in 33
  lines (30 of them `(i)++`) of `conditional_projection_integrity_impl_test.rs` (6),
  `module_initializer_integrity_impl_test.rs` (1), `conditional_projection_residue_impl_test.rs`
  (26); `__cl_owned` in 280 places across 18 `*_impl_test.rs` suites (largest:
  `conditional_projection_residue_impl_test.rs` 80, `callable_release_integrity_impl_test.rs` 42,
  `def_backlog_closeout_impl_test.rs` 16, `call_value_integrity_impl_test.rs` 14); the ladder pin
  `def_backlog_closeout_impl_test.rs:882-918`. Twelve more `__cl_owned` occurrences sit in four
  spec suites (`callable_release_integrity`, `codegen_run`, `conditional_projection_residue`,
  `slice_temporary_integrity`); those files are immutable and are never part of a pin sweep.
- Existing spec tests over updates that must keep their single report:
  `eval_emission_integrity_spec_test.rs:625-635, 1166-1213` and
  `store_emission_integrity_spec_test.rs:713-742` (rejections of update writes through `const`
  and `str` views).

## Dependencies

### Internal Dependencies
- The ownership pass (`own/`), its liveness checker, the IR, and the emitter.
- The single-drop-authority plan depends on this plan (AR-19).

### External Dependencies
- The SDK image `clorraine-sdk:windows-cli` (GCC, m68k GCC, vbcc, `vamos`, FS-UAE for `make verify`).

### Gap 8: `assert` evaluates its message first
**Current Behavior:** `assert(counter == 0, $"message {next()}");` traps with `E11213`: the message's
template pieces are pinned before the condition, and the emitter renders only the condition
(`codegen/function.rs:1336-1344`). **Required Behavior:** FR-11. **Fix Required:** 03-02 §assert.

### Gap 9: `E10035` names a generated owner
**Current Behavior:** `ys[0] = mk("xy").v; return ys[0];` reports "cannot return a view of local
'__cl_owned0'" (the local-owner judgment, `own/statements.rs:2390-2410`,
`own/instance_check.rs:1371`). **Required Behavior:** FR-12. **Fix Required:** 03-03 §E10035.

### Gap 10: An element-loop iterable is released on `continue` and before the body's `defer`
**Current Behavior:** `for (borrow t in two()) { … continue; … }` over a `Tok[2]` call result
frees the array at the `continue` and segfaults on the next iteration; a `return` inside the body
frees it before the body's `defer` reads `t` (probes, 2026-11-29, ST-48(a), (b), (f)).
**Required Behavior:** FR-5. **Fix Required:** 03-03 §Element-loop iterables.

## Out of scope, found while planning (AR-25)

- `xs.push(stringOf("xy"))` on an `Array<str>` leaks 11 bytes; the leak is what keeps a caller's
  later read of the pushed view valid, so it waits for the single-drop-authority plan. Filed as issue #119.

Found by the preflight (listed for filing; not changed by this plan):

- Two accepted use-after-frees that keep today's placement: a `defer` body storing a view of a
  temporary into a local a later `defer` reads, and a lambda with a `borrow` capture storing a
  view of a temporary into the captured local (a `docs/known-limitations.md` row in Phase 3). Filed as issues #121 (the `defer` store) and #122 (the `borrow` capture).
- A callee may store a lent parameter into a writable-lend parameter (`add` above), against
  BR-5; the view-carrying rule's clause (iv) keeps such statements safe. Filed as issue #120.
- A writable lend of a duplicable fixed array (`setFirst(borrow buf)` on a `u8[2]`, W10001)
  writes through to the caller's array, though spec/03 and spec/06 say a lend of a duplicable
  value affects a copy; read-only fixed-array parameters are passed by pointer as well. Filed as issue #123.
- A loop that reassigns `s` from a view of `s` is rejected with `E10031`, while the same two
  statements outside a loop are accepted. Filed as issue #124.
- `Array<u8[]>` emits C that names an undefined type `ClSlice_u8`. Filed as issue #125.

Found by the Phase 1 review (present at `6c9d8614`; listed for filing unless a later phase fixes
them, re-checked after Phases 2 and 3):

- A guarded update next to an owned projection is a double free:
  `if (go && blen(mkarr(i)[id(i++) % 2]) + i < 5)` (`mkarr: String[2]`) and
  `go ? blen(mk(i++).v) : 0` copy the element or member handle into a second released temporary. Fixed by the plan; both shapes, in an `if` and a `while` condition and as a `?:` value, print the right values and are ASan, UBSan, and LeakSanitizer clean at `cc923ac5`.
- A guarded projection of an owning call result leaks the call's value (`c && mk(i).n > 2`). Covered by issue #115 (comment).
- A `len()` argument over a fresh call root in a loop condition leaks once per iteration
  (`while (i32(len(mkh(n).arr[0])) + n < 5)`). Fixed by the plan; the loop prints `4` and is LeakSanitizer clean at `cc923ac5`.
- A structured outer loop around an inner loop that takes the flat `goto` form is emitted with an
  empty outer `while` and does not terminate. Fixed by the plan; a structured `while` around a draining inner `while`, and a C `for` around a `while` around an element loop over a call result, terminate with the right totals at `cc923ac5`.
- A direct read of a variable before its update inside a guarded or loop operand reads the updated
  value (`c && i + i++ == 2` is `false`); this is FR-1 ground and Phase 2 covers it (task 2.3.1). Fixed by the plan; `c && i + i++ == 2` is `true`, also in a `while` condition, at `cc923ac5`.

Found by the Phase 2 review (present at `911f87c1`; listed for filing):

- `ok.assert(msg)` is rejected with `E10212`, though spec/04 §11 says intrinsics are callable as
  free functions, so dot-call works. Filed as issue #126.
- A local used only inside a nested store target's index (`grid[d + 5][say(1)] = 3`) is reported
  unused (`W10000`). Filed as issue #127.
- vbcc rejects a postfix on a compound literal (`(ClInner){…}.row[0]`, in `readDirect`); filed as issue #113.
- A guarded struct literal with a fixed-array field is one C compound literal: a later field's
  check runs before the earlier fields' effects (`docs/known-limitations.md` §8). Filed as issue #128.
- A right side that reaches the destination's old value only through a `raw` pointer kept in a
  global still runs after the release and reads an empty value (`docs/known-limitations.md` §8). Filed as issue #129.
- A store through a view whose index reassigns the view stores through the new view
  (`docs/known-limitations.md` §8); the read form is ordered. Filed as issue #130.
- The checker accepts a shared lend of `x.f` together with a writable lend of `x` in one call
  (`g(x, x.s)`, `h(ys, ys[0])`), which spec/16 §3 rejects as E10032; the emitter evaluates such a
  right side before the release, but a loop over the writable lend can still read a freed value. Filed as issue #131.
- A read-lent owned dereference with an impure pointer (`useS(*(pickP(p)), next())`, unsafe) runs
  the later argument first. Filed as issue #132.
- A discarded pure expression statement (`names[j];`) drops its bounds check. Filed as issue #133.

Found by the Phase 3 review (pre-existing; the use-after-frees and the leak have
`docs/known-limitations.md` §8 rows):

- A C `for` loop whose `let` init views a statement temporary releases it on `continue`
  (use-after-free on the next iteration), the C-`for` twin of the element-loop iterable fix. Filed as issue #134.
- A callee that pushes a view of its own temporary into a writable-lent array leaves the caller a
  dangling element. Filed as issue #135.
- A `return c ? P { a: 1 } : P { a: mkK(7).n };` leaks the `mkK(7)` root when `K` holds a handle. Filed as issue #136.
- A false `E10021` for a `let` in a nested C `for` whose conditions make temporaries and whose
  inner body continues. Filed as issue #137.
- A generic callable-bound closure that stores a view the generic callee made outlives the
  callee's temporary. Filed as issue #122.

- vbcc's `vc +aos68k` misses the image's configuration at random with `No config file!` when
  `VBCC` is unset (16 of 400 runs; 0 of 400 with `+/opt/amiga/bin/vc.config`); the other suites and
  `docker/scripts/corpus-amiga.sh` still retry once instead of naming the file. Filed as issue #103.
- A freestanding unit (`template_placeholder_residuals_iii_spec_test.rs:1173`) fails to build on
  both compilers (`FreeString` / `cl_text_i32` undeclared). Filed as issue #138.

- A struct literal with a fixed-array field, or with two or more effectful owned fields, inside a
  short-circuit right side, a `?:` arm, or a loop condition, or read as a value, is one C compound
  literal: its field order is the C compiler's, and a later field's runtime check can run before
  an earlier field's effect (`c && show(Q { xs: [say(1), 1], c: 100 / d })`); documented in
  `docs/known-limitations.md` §8 and kept by the owner's ruling, to be filed at close-out. Filed as issue #128.

- The Phase 4 semantics re-review saw `vbccm68k` crash in its optimizer on a `slice` in a `while`
  condition and a `for` header, on every compiler (m68k GCC builds and runs it); a minimal
  `while (first(slice<u8>(xs, i, 4)) > 0)` builds clean at `-O0` and `-O2`, so it is not filed
  until close-out reproduces it. Not reproduced at close-out: the minimal form and `slice` reads in `while` and `for` conditions, a `for` init and step, and over a fresh `String`'s bytes build clean with vbcc at `-O2` and `-O3` at `cc923ac5`; not filed.

## Risks and Concerns

| Risk | Likelihood | Impact | Mitigation |
| ---- | ---------- | ------ | ---------- |
| An owner released early behind an unseen view (silent use-after-free) | Med | High | AR-8's coarse classification with four clauses and the shared lend-capable test; ASan spec cases for every view-carrying shape found (ST-37(a)–(l), ST-48); `make asan` per phase; the m68k-only handle shapes pinned by an emitted-C impl test |
| A wrong "stable" verdict reorders silently | Med | High | S only for scalar locals and parameters; aliasing spec cases ST-12..ST-16 and ST-49; R for anything not provably S |
| An immutable spec test changes | Med | Med | AR-21: stop and ask |
| Debug code size and stack growth | Low | Med | AR-9 pins rarely; AR-17/AR-18 measurements |
| Wide impl-pin churn | High | Low | pins update only for the intended emission change, per suite, in the phase that changes it |
| Demo frame goldens change with order | Low | Med | `make verify` in the final gate; C4 found no affected shape in the A500 demos |
