# Testing Strategy: Evaluation Order and Temporaries

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

The repository has no coverage tool, so the goals are stated as required tests:

| Code type | Target |
| --------- | ------ |
| Operand classifier and pin rule (`own/sequencing.rs`) | a unit test for every class row and every construct row of 03-02, and for each pin-rule clause |
| View-carrying classification and owner drain (`own/statement_owners.rs`, the shared lend-capable predicate) | a test for every clause (i)–(iv), every type-test leaf and look-through, and every drain point of 03-03 |
| Lowering and emitter changes | an impl test per fill site (03-01), per construct pin form (03-02), and per initializer category (03-04) |
| Docs | reviewed, links checked by `make site-check` when `site/` changes |

- Test names state behaviour: `should_<expected>_when_<condition>`.
- Every spec case runs as a real program; the observable is stdout, the exit status, the runtime
  fault, a sanitizer report, or a diagnostic. Emitted-C text is asserted only in impl tests.
- E2E: the final gate's `make verify` runs the changed emission on FS-UAE (AR-16); no new harness.

## Test Slices & Groups (optional)

N/A — full verify only. Red and green phases run the declared spec file three times, plain and
under each sanitizer, because several cases are red only under a sanitizer (§Red-phase notes):

```
make -C docker exec IMAGE=clorraine-sdk:windows-cli CMD="cargo test --test evaluation_order_and_temporaries_spec_test"
make -C docker exec IMAGE=clorraine-sdk:windows-cli CMD="RDC_ASAN=1 cargo test --test evaluation_order_and_temporaries_spec_test -- --test-threads=1"
make -C docker exec IMAGE=clorraine-sdk:windows-cli CMD="RDC_UBSAN=1 cargo test --test evaluation_order_and_temporaries_spec_test -- --test-threads=1"
```

The variable is spelled inside `CMD`: `docker/Makefile:74` runs `bash -lc '$(CMD)'` and forwards
only the variables named in `PASSTHROUGH`, so a host-side `RDC_UBSAN=1 make …` is silently
dropped. The suite links its sanitizer children with `-no-pie` itself, as
`borrow_store_integrity_spec_test.rs:294-327` does, so the single-file runs need no `cc` wrapper,
and it carries its own sanitizer controls: under `RDC_UBSAN` a known signed overflow must report
`runtime error:`, and under `RDC_ASAN` a known use-after-free must report, so a silently
unsanitized build cannot pass as green (the robustness-suite practice, AGENTS.md §Testing).

## Legs (AR-26)

Every spec case runs on every leg below unless its section names an exception.

| Leg | How | Skips when |
|---|---|---|
| host debug | `clc` with the host profile, `cc -std=c99 -Wall -Wextra -Werror` | never |
| host release | same with `-O2` | never |
| ASan | `-fsanitize=address -no-pie`, `ASAN_OPTIONS=detect_leaks=1`; any report fails the case | `RDC_ASAN` is unset |
| UBSan | `-fsanitize=undefined -fno-sanitize-recover=all -no-pie`; any report fails the case | `RDC_UBSAN` is unset |
| hosted-amiga, hosted-amiga-13 | m68k GCC with the profile flags (incl. `-fwrapv`), run under `vamos` | the SDK toolchain is absent |
| vbcc build-only | `vbcc +aos68k -c99 -O2 -cpu=68000`; only the exit status counts, because the NDK headers carry vbcc warnings of their own (`c_name_integrity_spec_test.rs:390-394`, AR-22) | vbcc is absent |

**Runtime faults per leg.** The host `cl_trap` writes the fault to stderr and calls `abort()`
without flushing stdout (`compiler/runtime/shim_host.c:39-45`); hosted-amiga writes it to stdout,
flushes, and exits 20 (`shim_hosted_amiga.c:864-872`). A fault case asserts, per leg: the expected
stdout lines (the fixture's `say` flushes stdout after each line, §Fixtures), then the fault —
on the host the first stderr line `error <CODE>: …` and an abnormal exit, on hosted-amiga the
line `error <CODE>: …` on stdout and exit status 20.

**Program contract.** Each ST case (and each lettered part) is one program with its own `main`
returning 0, unless the case says otherwise. Warnings are allowed and not asserted; the suite's
helper fails only on an error diagnostic, unless the case names a diagnostic, in which case the
exact code and count are asserted.

## Fixtures

Programs are written inline into the scratch folder at test time (AR-26). Common pieces:

- **Probe stub** — a C file linked into every program that uses it, on every leg (the host link
  follows `codegen_run_spec_test.rs:136`, which links its stub `:196-197` on the host only; the
  m68k and vbcc legs add the stub to their compile command the same way). Its functions have non-libc names, so no
  toolchain header declares them: `probe_tok_alloc(id)` returns a one-byte heap block holding
  `id`, `probe_tok_free(p)` frees it, and `probe_flush()` calls `fflush(stdout)`. The probe
  module's WS2 form (`ffi strdup`) is not used: m68k GCC rejects it against libnix's
  `char *strdup(const char *)`. The stub is built and smoke-tested on host, both `vamos`
  profiles, and vbcc before the first spec test that uses it (task 2.1.1).
- **Tok** — module `Probe.Tok` with the interface of
  `plans/independent-assessment/probes/WS2/tok.clo`, over the stub: an exported
  `handle Tok freedBy dropTok` whose deleter prints `drop <id>` and calls `probe_tok_free`;
  `tok(id: u8): Tok`; `idOf(t: Tok): u8`. Where 07 names a WS2 probe program, that program runs
  with this Tok module.
- **Sequence helpers** — a module-level `let counter: i32 = 0;`;
  `next(): i32 { counter = counter + 1; return counter; }`;
  `pair(a: i32, b: i32): void` prints `$"{a} {b}"`;
  `three(a: i32, b: i32, c: i32): i32 { return a * 100 + b * 10 + c; }`; `one(a: i32): i32`
  returns `a`; `say(n: i32): i32` prints `$"say {n}"`, calls `probe_flush()`, and returns `n`;
  `view(s: String): str { return s; }`.

## 🚨 Specification Test Cases (MANDATORY — NON-NEGOTIABLE)

> These test cases are derived EXCLUSIVELY from the spec (`spec/04` §3–§5, `spec/05` §5–§15,
> `spec/17` §14, :80), `01-requirements.md`, the 03 documents, and the register. They define
> expected behaviour BEFORE any implementation exists.
>
> **IMMUTABLE ORACLE RULE:** do NOT modify these expectations to match the implementation. If the
> implementation does not match a case, the implementation is wrong — not the test.
>
> In-code comments quote the behaviour in plain language, never an `ST-`/`AR-` id or a `plans/`
> path (AGENTS.md).

### Value-position updates (03-01)

Legs: every leg. ST-51 is listed after ST-50 by number but belongs to this section.

| #    | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-1 | The program of `probes/WS3/310-increment-wrap.clo` (incr, decr, pre, addAssign, mulAssign, negate at the `i32` limits) | prints `-2147483648 2147483647 -2147483648 -2147483648 -2147483648 -2147483648`; exit 0; no UBSan report | spec/04 §5 B7, spec/17 §14; FR-7; AR-1 |
| ST-2 | `let y: i32 = 2147483647; let a: i32 = y++;` print `a y`; `let z: i32 = -2147483647 - 1; let b: i32 = z--;` print `b z`; `let w: i32 = 2147483647; println($"{++w}");`; `let v: i32 = -2147483647 - 1; println($"{--v}");` | `2147483647 -2147483648`, `-2147483648 2147483647`, `-2147483648`, `2147483647`; no UBSan report | spec/04 §5 (`x++` old value, `++x` new value, wrapping); FR-7 |
| ST-3 | Narrow widths: `let b: i8 = 127; let c: i8 = ++b;` print `b c`; `let s: i16 = -32768; let t: i16 = s--;` print `s t`; `let u: u8 = 255; let x: u8 = u++;` print `u x`; `let h: u16 = 0; let k: u16 = --h;` print `h k` | `-128 -128`, `32767 -32768`, `0 255`, `65535 65535`; no UBSan report | spec/02 §10 wrapping; spec/04 §5; FR-7 |
| ST-4 | `let i: i32 = 0; let xs: i32[4] = [10, 20, 30, 40]; let v: i32 = xs[i++];` print `v i`; `let w: i32 = ++i;` print `w i`; `pair(i++, i);` | `10 1`, `2 2`, `2 3` | spec/04 §3 (left to right), §5; FR-7 |
| ST-5 | `let cell: i32 = 2147483647; let q: raw i32 = unsafe &cell;` and `pick(r: raw i32): raw i32` that increments a call counter and returns `r`; `let z: i32 = unsafe (*pick(q))++;` print `z calls cell` | `2147483647 1 -2147483648`; no UBSan report | spec/04 §5 (the place is updated once); FR-7; AR-10 |
| ST-6 | Statement updates through a dereference: `cell = 0;` then `unsafe { (*q)++; } unsafe { (*q)++; } unsafe { (*q)--; }` print `cell`; `unsafe { (*pick(q))++; }` print `calls cell` (calls reset to 0 first); `cell = -2147483647 - 1; unsafe { (*q)--; }` print `cell` | `1`, `1 2`, `2147483647`; no UBSan report | spec/04 §4, §5; FR-8; AR-7a |
| ST-7 | `let i: i32 = 2147483647; let c: bool = false; let r: bool = c && i++ > 0;` print `r i`; `c = true; r = c && i++ > 0;` print `r i` | `false 2147483647`, `true -2147483648`; no UBSan report | spec/04 §3 (`&&` evaluates the right operand only when needed), §5; FR-7 |
| ST-51 | A module-level `let gi: i32 = 0;` and `readG(): i32 { return gi * 10; }`; in `main`: `gi = 1; println($"{three(gi++, readG(), 0)}");` then `gi = 1; println($"{three(readG(), gi++, 0)}");` | `300`, `1010` | spec/04 §3 call row, §5 (`x++` yields the old value, the store happens at its position); FR-1, FR-7 |

### Evaluation order (03-02)

Legs: every leg; the fault cases (ST-11, ST-46(b), ST-46(d)) assert the per-leg fault observable
of §Legs. ST-46, ST-49, and ST-50 are numbered after the release cases because they were added
later (the follow-up round and the preflight).

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-8  | `pair(next(), next());` then `counter = 0; println($"{three(next(), one(next()), next())}");` | `1 2`, `123` | spec/04 §3 call row; FR-1; AR-1 |
| ST-9  | `counter = 1; let a: i32 = counter + next();` print `a`; `counter = 0; let d: i32 = next() - next();`; `counter = 0; let m: i32 = next() * 10 + next();`; `counter = 0; let lt: bool = next() < next();` | `3`, `-1`, `12`, `true` | spec/04 §3 binary row; FR-1; AR-6 |
| ST-10 | `counter = 0; pair(counter + 0, next());` `counter = 0; pair(next(), counter + 0);` and a global `g: i32` with `bumpG(): i32 { g = g + 100; return 1; }`: `g = 10; pair(g * 1, bumpG());` | `0 1`, `1 1`, `10 1` | spec/04 §3; FR-1; AR-6, AR-9 |
| ST-11 | (a) `let xs: i32[2] = [1, 2]; let i: i32 = 5; pair(say(1), xs[i]);` (b) `let z: i32 = 0; pair(say(1), 10 / z);` (c) `three(xs[i], say(1), say(2));` — one program each | (a) stdout `say 1`, then the run ends with runtime fault `E11211`; (b) stdout `say 1`, then `E11210`; (c) empty stdout, then `E11211` | spec/04 §3; spec/05 §15 (faults abort); spec/14 E11210, E11211; FR-1; AR-6 |
| ST-12 | A global `gi: i32 = 0` and `bumpi(): i32 { gi = gi + 1; return 0; }`; `let xs: i32[4] = [10, 20, 30, 40]; pair(xs[gi], bumpi());` | `10 0` | spec/04 §3 (index: base, then index, before the next argument); FR-1; AR-6 |
| ST-13 | `eat(take s: String): i32 { return 7; }`, `pairv(a: usize, b: i32)` printing `$"{a} {b}"`; `let s: String = stringOf("hello"); pairv(len(s), eat(take s));` | `5 7`; ASan clean | spec/04 §3; spec/03 moves; FR-1; AR-9 |
| ST-14 | `import { slice } from std.mem;` `struct B { xs: u8[2]; s: String; }`, `setFirst(borrow b: B): i32 { b.xs[0] = 90; return 1; }`; `let b: B = B { xs: [10, 20], s: stringOf("k") }; let v: u8[] = slice(b.xs, 0, 2); pair(i32(v[0]), setFirst(borrow b));` (a fixed array does not convert to a slice implicitly, E10200, so the view is made with `slice`; `B` holds a `String`, so it is not duplicable and the writable lend reaches the caller's storage, spec/03, spec/06) | `10 1` | spec/04 §3; FR-1; AR-9 |
| ST-15 | `poke(p: raw i32): i32 { unsafe { *p = 10; } return 0; }`; `let x: i32 = 1; let p: raw i32 = unsafe &x; pair(x, poke(p));` then `x = 1; let s: i32 = x + poke(p);` print `s x` | `1 0`, `1 10` | spec/04 §3; FR-1; AR-9 |
| ST-16 | `let x: i32 = 0; pair(x, ([borrow x] () => { x = 1; return 1; })());` (an immediately invoked lambda with a `borrow` capture of `x`; a capturing lambda cannot be bound or passed, E10400) | `0 1` | spec/04 §3; spec/06 captures; FR-1; AR-9 |
| ST-17 | Global `g: i32 = 10`, `bumpG()` as in ST-10: `g += bumpG();` print `g`; `let ys: i32[2] = [0, 0];` with `idx(): i32` printing `idx` and returning `1`, `val(): i32` printing `val` and returning `5`: `ys[idx()] += val();` print `ys[1]` | `11`; then `idx`, `val`, `5` | spec/04 §4 (`x op= y` is `x = x op y`, target evaluated once), §3; FR-1; AR-6 |
| ST-18 | `struct P { a: i32; b: i32; }`; `counter = 0; let p: P = P { a: next(), b: next() };` print `p.a p.b`; `counter = 0; let r: P = P { b: next(), a: next() };` print `r.a r.b`; `counter = 0; let xs: i32[3] = [next(), next(), next()];` print all three | `1 2`, `2 1`, `1 2 3` | spec/04 §3 struct and array literal rows; FR-1 |
| ST-19 | `t(): bool { return true; }`; `counter = 0; let r: bool = t() && three(next(), next(), 0) == 120;`; `counter = 0; let q: i32 = t() ? three(next(), next(), 0) : 0;`; `counter = 0; let n: i32 = 0; while (n < 1 && three(next(), next(), 0) == 120) { n = n + 1; }` print `r q n` | `true 120 1` | spec/04 §3; FR-1; AR-15 |
| ST-20 | `mkS(): String { counter = counter + 1; return stringOf($"{counter}"); }`, `dig(s: String): i32 { return counter; }` (it reads `counter` at call time), `ps2(a: String, b: i32)` printing `$"{a} {b}"`; `counter = 0; ps2(mkS(), dig(mkS()));` | `1 2`; ASan clean | spec/04 §3; FR-1; AR-15 |
| ST-21 | `getF(n: i32): func(i32): i32 { say(n); return one; }`; `getF(1)(say(2));` | `say 1`, `say 2` | spec/04 §3 (callee, then arguments); FR-1 |
| ST-22 | `apply(f: func(i32, i32, i32): i32): i32 { return f(next(), next(), 0); }` with `f = three`; `counter = 0; println($"{apply(three)}");` | `120` | spec/04 §3; FR-1; AR-9 |
| ST-23 | `first<T>(a: T, b: T): T { return a; }`: `counter = 0; println($"{first<i32>(next(), next())}");`; `run<T>(x: T): i32 { return three(next(), next(), 0); }`: `counter = 0; println($"{run<i32>(0)}");` | `1`, `120` | spec/04 §3; spec/09 generics; FR-1 |
| ST-24 | `let s: String = stringOf("abc"); let v: str = s; s = stringOf(v); println(s);` then the two statements again in sequence: `v = s; s = stringOf(v); println(s);` (a loop form is rejected today with E10031, so it is not used) | `abc`, `abc`; ASan clean: no use-after-free, no leak | spec/04 §3 assignment row (right side before the old value drops); FR-2; AR-4 |
| ST-25 | `let ys: i32[4] = [0, 0, 0, 0]; counter = 0; ys[next()] = next() * 10;` print all four | `0 20 0 0` | spec/04 §3 assignment row (target location, then right side); FR-1 |
| ST-46 | (a) `counter = 0; assert(counter == 0, $"message {next()}"); println($"after {counter}");` (b) `assert(say(1) == 0, $"m {say(2)}");` (c) `msgOf(): str { println("msg"); return "m"; }`; `assert(true, msgOf()); println("after");` (d) `let z: i32 = 0; assert(z == 0, $"bad {10 / z}"); println("after");` | (a) `after 1`, exit 0; (b) `say 1`, `say 2`, then runtime fault `E11213`; (c) `msg`, `after`, exit 0; (d) runtime fault `E11210` with no `after` line (the message is evaluated although the condition holds) | spec/04 §11 (`assert` is callable as a free function), §3 call row; spec/14 E11210, E11213; FR-11; AR-27 |
| ST-49 | `struct S { a: i32; b: i32; }`, `poke` as in ST-15: (a) `let s: S = S { a: 1, b: 2 }; let p: raw i32 = unsafe &s.a; pair(s.a, poke(p));` (b) `let xs: i32[2] = [1, 2]; let q: raw i32 = unsafe &xs[0]; pair(xs[0], poke(q));` (c) `let ys: i32[2] = [1, 2]; let r: raw i32 = unsafe raw i32(ys); pair(ys[0], poke(r));` (d) `g(zs: i32[2], p: raw i32): void { pair(zs[0], poke(p)); }` called as `let ws: i32[2] = [1, 2]; let w: raw i32 = unsafe raw i32(ws); g(ws, w);` | `1 0` for each | spec/04 §3; FR-1; AR-9 (a member or element read is never stable) |
| ST-50 | `plus(a: i32, b: i32): i32 { return a * 10 + b; }`; `counter = 0; println($"{next().plus(next())}");` then `counter = 0; println($"{one(next()).plus(next())}");` | `12`, `12` | spec/04 §3 call row; §8 (`x.f(y)` is `f(x, y)`); FR-1 |


Added during execution (runtime AR-31), same legs as the rows above; `say`, `two`, and `sayArr` are
sequence helpers: `two(a: i32, b: i32): i32` prints `$"two {a} {b}"` and returns `a + b`;
`sayArr(n: i32): i32[2]` prints `$"arr {n}"`, calls `probe_flush()`, and returns `[n, n]`;
`pick2(a: i32, b: i32[2]): i32` returns `a + b[0]`.

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-52 | Loop-condition operands before a later loop-head statement, one program each: (a) `let k: i32 = 0; while (pick2(say(k), sayArr(k + 10)) < 11) { k = k + 1; } println("end");` (b) `let i: i32 = 0; while (pick2(i++, sayArr(i)) < 3) { } println($"end {i}");` (c) `let j: i32 = 0; while (two(j, sayArr(j++)[0]) < 3) { } println($"end {j}");` | (a) `say 0`, `arr 10`, `say 1`, `arr 11`, `end`; (b) `arr 1`, `arr 2`, `end 2`; (c) `arr 0`, `two 0 0`, `arr 1`, `two 1 1`, `arr 2`, `two 2 2`, `end 3` | spec/04 §3 (arguments left to right, an index base before its index, re-evaluated on every test); FR-1; AR-15 |
| ST-53 | A direct read before an update inside a guarded or loop operand: `let i: i32 = 1; let c: bool = true; let r: bool = c && i + i++ == 2;` print `r i`; `let j: i32 = 1; let q: bool = !c || two(j, j++) == 2;` print `q j`; `let xs: i32[3] = [5, 6, 7]; let m: i32 = 0; let v: i32 = c ? xs[m] + xs[m++] + xs[m] : 0;` print `v m`; `let n: i32 = 0; let w: i32 = 1; while (n < 1 && w + w++ == 2) { n = n + 1; }` print `n w` | `true 2`, `two 1 1`, `true 2`, `16 1`, `1 2` | spec/04 §3 (left to right; `&&`, `||`, `?:` evaluate an operand only when needed, and then in order); FR-1; AR-15 |

Added after the Phase 2 review and its re-review (runtime AR-35), same legs; each reproduction failed on the
reviewed state (ASan double free, wrong value, wrong release order, or no fault):

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-54 | An owned element or member as a read-only argument followed by an effectful argument in a `?:` arm, a `&&` right side, a dot receiver, a generic instance, and a guarded loop condition (`c ? useS(ss[i], next()) : 0`, `c && useS(ss[idx()], next()) > 0`, `useS(mkP().a, next())`, `useS(mkArrS()[idx()], next())`, `ss[i].useS(next())`, `use<String>(ss[i], next())`, `while (k < 1 && useS(ss[i], next()) > 0)`) | `useS b 1`, `useS b 2`, `useS p 3`, `useS y 4`, `useS b 5`, `useS b 7`, `1 true 3 4 5 6 1`; ASan clean | spec/04 §3; spec/03 (a read-only lend does not move); FR-1 |
| ST-55 | A lend or `take` of a duplicable value before an effectful argument: `showI(borrow x, …)`, `showT(take x, …)` with a `borrow`-capture lambda that sets `x = 1`, `showT(x, x++)`, `showB(borrow p, …)` with a duplicable struct | `0 1`, `0 1`, `0 0`, `0 1` | spec/03 and spec/06 (a lend of a duplicable value binds a copy); spec/04 §3; FR-1 |
| ST-56 | `[g + 0, pick2(1, sayArr(bumpG()))]`, `[g + 0, sum2([1, bumpG()])]`, and `v[([borrow v] () => { v = "xyz"; return 1; })()]` with `v = "abc"` | `10 2`, `10 2`, `98` | spec/04 §3 (elements in order; index: base, then index); FR-1 |
| ST-57 | `assert(true, ms[j])` and `assert(false, ms[j])` with `ms: str[2]`, `j = 5` | each faults with `E11211` before any output | spec/04 §11; FR-11; AR-27 |
| ST-58 | `b = B { s: stringOf(v), xs: [3, 4] }` where `v` is a view of `b.s` and `B` has a fixed-array field | `abc`; ASan clean | spec/04 §3; FR-2; AR-4 |
| ST-59 | `xs[i] = two(say(1), say(2))` with `xs: i32[2]`, `i = 5` | faults with `E11211` before any output | spec/04 §3 (target location, then right side); FR-1 |
| ST-60 | `grid[say(0)][say(1)] += 5`, `grid[say(0)][say(1)]++`, `[g + 0, sayArr(bumpG()).first()]`, `while (k < 1 && three(say(k), zs[say(k + 10) % 2], say(k + 20)) > 0)`, and the unguarded `while (three(say(k), …) < 0)` | `say 0`, `say 1`, `say 0`, `say 1`, `6`, `arr 1`, `0 1`, `say 0`, `say 10`, `say 20`, `say 1`, `say 11`, `say 21` | spec/04 §3 (index: base, then index; elements in order); FR-1; AR-32 |
| ST-61 | `a = mk(4, b)` with an unrelated `Tok b`, and `t = mkOne(20)` through a `borrow Tok?` parameter | `drop 3`, `mk 4 5`, `drop 19`, `mk 20`, `end`, `drop 20`, `drop 5`, `drop 4` | spec/03 O3; spec/06 §4 (out-parameter drops first); AR-33 |
| ST-62 | `g(x, x.s)` and `x.rename(x.s)` where the callee stores `cloneS(c)` into `b.s`; a `borrow`-capture lambda storing `cloneS(c)` into `w.v`, called with `w.v` | `old`, `old`, `cap`; ASan clean | spec/04 §3; FR-2; AR-4, AR-33 |
| ST-63 | `[g + 0, getF(1)(g + 0)]` (`getF` adds 100) and `[g + 0, bumpG().plus(g + 0)]` (`bumpG` adds 1000) | `getF 1`, `10 111`, `bump`, `10 1010` | spec/04 §3 (callable, receiver, then arguments; elements in order); FR-1 |
| ST-64 | `xs[i] = getF(2)(g + 0)` and `xs[i] = bumpG().plus(g + 0)` with `i = 5` | each faults with `E11211` before any output | spec/04 §3; FR-1 |
| ST-65 | `[say(1), say(2)][say(3) - say(3)]`; `assert(10 / z == 1, names[j])` with `z = 0`, `j = 5` | `say 1`, `say 2`, `say 3`, `say 3`, `1`; the assert faults with `E11210` | spec/04 §3, §11; FR-1, FR-11 |
| ST-66 | `reopen(t, "p")` storing `mk(20, path)` into a `borrow Tok?`; `u = mk(4, v)` with a `str v` | `drop 19`, `mk 20 p`, `drop 3`, `mk 4 q`, `end`, `drop 4`, `drop 20` | spec/06 §4; spec/03 O3; AR-33 |
| ST-67 | `(*q).xs[i] = two(say(1), say(2))` with `i = 5` through a `raw` pointer | faults with `E11211` before any output | spec/04 §3; FR-1 |

### Statement-end release (03-03)

Legs: every leg (ST-38 and ST-47 are compile-only rejections; ST-31 runs on host and
hosted-amiga, with its file under the scratch folder). ST-48 is numbered after ST-47 because the
preflight added it.

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-26 | `println($"{idOf(tok(7))}"); println("next"); println("end");` | `7`, `drop 7`, `next`, `end` | spec/04 §3; FR-3; AR-1 |
| ST-27 | `sum2(a: Tok, b: Tok): u8 { return idOf(a) + idOf(b); }`; `let n: u8 = sum2(tok(1), tok(2)); println($"{n}"); println("end");` | `drop 2`, `drop 1`, `3`, `end` | spec/04 §3 (reverse creation order); FR-3 |
| ST-28 | The program of `probes/WS2/228-temp-short-circuit.clo` | `no`, `drop 3`, `yes`, `end` | spec/04 §3; FR-3 |
| ST-29 | The program of `probes/WS2/229-temp-conditional.clo` | `drop 1`, `1`, `drop 2`, `2`, `end` | spec/04 §3; FR-3 |
| ST-30 | The program of `probes/WS2/246-projection-call-result.clo` | `drop 1`, `drop 2`, `2`, `end` | spec/04 §3; spec/03 §5 (fields in declaration order); FR-3 |
| ST-31 | The program of `probes/WS2/260-file-temp-close.clo`, with the file under the scratch folder | `wrote 5`, `read 5` | spec/04 §3; FR-3 |
| ST-32 | The program of `probes/WS2/219-break-with-temporary.clo` | `drop 50`, `drop 0`, `drop 51`, `drop 1`, `end` | spec/04 §3; spec/05 §15; FR-3, FR-4 |
| ST-33 | `if (idOf(tok(3)) == 3) { println("body"); } println("after");`; `switch (idOf(tok(4))) { case 4: println("four"); break; default: println("other"); }`; `if (idOf(tok(5)) == 0) { println("a"); } else if (idOf(tok(6)) == 6) { println("b"); }` | `drop 3`, `body`, `after`, `drop 4`, `four`, `drop 5`, `drop 6`, `b` | FR-4; AR-3 (user ruling) |
| ST-34 | `let i: u8 = 0; while (idOf(tok(i)) < 2) { println($"body {i}"); i = i + 1; } println("after");`; `let j: u8 = 0; do { println($"do {j}"); j = j + 1; } while (idOf(tok(j)) < 2);`; `for (let k: u8 = idOf(tok(10)); idOf(tok(k)) < 12; k = k + idOf(tok(1))) { println($"for {k}"); }` | `drop 0`, `body 0`, `drop 1`, `body 1`, `drop 2`, `after`; `do 0`, `drop 1`, `do 1`, `drop 2`; `drop 10`, `drop 10`, `for 10`, `drop 1`, `drop 11`, `for 11`, `drop 1`, `drop 12` | FR-4, FR-5; AR-3, AR-11 |
| ST-35 | `f(): u8 { let t: Tok = tok(1); defer { println("defer"); } return idOf(tok(2)); }` then `println($"{f()}")`; `g(): void { defer { let z: u8 = idOf(tok(9)); println("in defer"); } println("body"); }` | `drop 2`, `defer`, `drop 1`, `2`; `body`, `drop 9`, `in defer` | spec/04 §3; spec/05 §15 (reverse registration order); FR-5; AR-12 |
| ST-36 | `for (b in bytes(stringOf("hi"))) { println($"{b}"); } println("after");` | `104`, `105`, `after`; ASan clean | spec/05 §9; FR-5; AR-11 |
| ST-37 | View-carrying shapes accepted today (`view`, `Array`, `arrayNew`, `get` from §Fixtures and `std.mem`): (a) `let d: u8[] = bytes(stringOf("hello"));` print `d[0]`; (b) `let w: u8[] = bytes(stringOf("hi")); { w = bytes(stringOf("bye")); }` print `w[0]`; (c) a `func(u8[]): u8[]`-typed local `f` bound to a named function returning its argument, `let v: u8[] = f(bytes(stringOf("xq")));` print `v[0]`; (d) `let outer: u8[] = bytes(stringOf("a")); { let d2: u8[] = bytes(stringOf("xy")); outer = d2; }` print `outer[0]`; (e) `printBytes(c: cstring): void` walks the text in `unsafe` (`*(raw u8(c) + i)` until the zero byte) and prints the byte values on one line, space-separated (no stdlib helper turns a `cstring` into a `str`); `let a: cstring = toCString(stringOf("alpha"));`, `let h: H = H { c: toCString(stringOf("alpha")) };` (`struct H { c: cstring; }`), and `let cs: cstring[2] = [toCString(stringOf("alpha")), toCString(stringOf("beta"))];`, then `printBytes(a); printBytes(h.c); printBytes(cs[0]); printBytes(cs[1]);` (f) `xs.push(take toCString(stringOf("r")))` on an `Array<cstring>`, then `printBytes(get(xs, 0)[0]);` (g) `add(borrow xs: Array<str>, v: str): void { xs.push(v); }`; `add(borrow xs, view(stringOf("hello"))); println("after"); println(xs.get(0)[0]);` (h) `pushed(borrow xs: Array<str>, take v: str): bool { xs.push(v); return true; }`; `if (pushed(borrow ys, view(stringOf("hello")))) { println("body"); } println(ys.get(0)[0]);` (i) `one(v: str): Array<str>` pushes `v` into a new array and returns it; `let ys: Array<str> = one(view(stringOf("hello"))); println("after"); println(ys.get(0)[0]);` (j) `let v: str = "init"; let p: raw str = unsafe &v; unsafe { *p = view(stringOf("hello")); } println(v);` (k) `st(p: raw str, v: str): void { unsafe { *p = v; } }`; `let w: str = "init"; let q: raw str = unsafe &w; st(q, view(stringOf("hello"))); println(w);` (l) `let u: str = "init"; for (let i: i32 = 0; i < 3; u = view(stringOf($"s{i}"))) { println(u); i = i + 1; } println(u);` (m) `pushGet(borrow xs: Array<str>, v: str): i32[2] { xs.push(v); return [1, 2]; }`; `let outer: Array<str> = arrayNew<str>(); for (x in pushGet(borrow outer, view(stringOf("a")))) { println($"{x}"); } println(outer.get(0)[0]);` | (a) `104`, (b) `98`, (c) `120`, (d) `120`, (e) `97 108 112 104 97` three times, then `98 101 116 97`, (f) `114`, (g) `after`, `hello`, (h) `body`, `hello`, (i) `after`, `hello`, (j) `hello`, (k) `hello`, (l) `init`, `s1`, `s2`, `s3`, (m) `1`, `2`, `a`; every leg ASan clean; no error diagnostic | FR-3 (view-carrying statements keep their owners); AR-8 as amended (clauses (i)–(iv), the type test); spec/03 views |
| ST-38 | (a) `let u: str = "init"; let i: i32 = 0; while (i < 2) { u = stringOf($"m{i}"); i = i + 1; } println(u);` (b) the same with `ys[i] = stringOf($"n{i}")` on a `str[2]` read after the loop (c) inside a loop, `let v: str = stringOf($"n{i}"); if (i == 0) { w = v; }`, `w` read after the loop | each program is rejected with exactly one error, `E10030` "borrow of a compiler-generated owner does not live long enough"; no C is written | FR-6; AR-24 (the single-level forms already report `E10030`) |
| ST-39 | `let i: u8 = 0; while (i < 2) { println($"{idOf(tok(i))}"); i = i + 1; } println("end");` | `0`, `drop 0`, `1`, `drop 1`, `end` | spec/04 §3; FR-3 |
| ST-40 | `let r: bool = false && idOf(tok(1)) == 1; println($"{r}"); let q: u8 = true ? 7 : idOf(tok(2)); println($"{q}");` | `false`, `7` (no `drop` line); ASan clean | spec/04 §3 (`&&`, `?:` evaluate one side); FR-3; AR-8 |
| ST-47 | `struct Box { v: String; }`, `mk(s: str): Box { return Box { v: stringOf(s) }; }`; `f(x: str): str { let ys: str[1] = [x]; ys[0] = mk("xy").v; return ys[0]; }`; `main` calls `println(f("q"))` and returns 0 | rejected with exactly one `E10035` "cannot return a view of local 'ys'"; no diagnostic text contains `__cl_`; no C is written | spec/14 E10035 (`cannot return a view of local '{name}'`); FR-12; AR-28 |
| ST-48 | Element-loop iterables on every exit (`two(): Tok[2] { return [tok(1), tok(2)]; }`, `wrap2(v: str): str[2] { return [v, v]; }`): (a) `let n: i32 = 0; for (borrow t in two()) { n = n + 1; if (n == 1) { continue; } println($"use {idOf(t)}"); } println("end");` (b) `f(): u8 { for (borrow t in two()) { defer { println($"defer {idOf(t)}"); } return idOf(t); } return 0; }`, `println($"{f()}");` (c) `for (borrow t in two()) { if (idOf(t) == 1) { break; } } println("end");` (d) `let n: i32 = 0; for (e in wrap2(view(stringOf("hello")))) { n = n + 1; if (n == 1) { continue; } println(e); } println("end");` (e) `g(): i32 { for (e in wrap2(view(stringOf("hello")))) { defer { println(e); } return 1; } return 0; }`, `println($"{g()}");` (f) `for (e in wrap2(view(stringOf("ab")))) { for (borrow t in two()) { if (idOf(t) == 1) { continue; } break; } println(e); }` | (a) `use 2`, `drop 1`, `drop 2`, `end`; (b) `defer 1`, `drop 1`, `drop 2`, `1`; (c) `drop 1`, `drop 2`, `end`; (d) `hello`, `end`; (e) `hello`, `1`; (f) `drop 1`, `drop 2`, `ab`, `drop 1`, `drop 2`, `ab`; every leg ASan clean | spec/04 §3 (a temporary lives to the end of its statement; the loop body is inside the loop statement); spec/05 §15 (`continue` does not leave the loop; `break` and `return` run the ladder); spec/08 §6 (elements drop first to last); FR-5; AR-11 as amended |

Added after the Phase 3 review (runtime AR-37), same legs; each reproduction was a heap
use-after-free on the reviewed head and runs clean on the Phase 2 compiler:

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-68 | `applyTwice<F: func(str): void>(f: F)` calls `f(view(stringOf("first")))` then `f(view(stringOf("second")))`; `main` passes `[borrow outer] (s: str) => { println(outer); outer = s; }` | `init`, `first` | spec/04 §3; AR-8 (no new use-after-free); AR-37 (1) |
| ST-69 | `st(w: W, v: str)` with `struct W { p: raw str; }` writes `*w.p = v`; `sa(ps: raw str[1], v: str)` writes `*ps[0] = v`; each is called with `view(stringOf(...))` and the target read after | `after`, `hello`, `arr` | AR-8 (iv); AR-36 (1); AR-37 (2) |
| ST-70 | `main` sets a module `let gp: raw str` to `&w`; `st(v: str)` writes `*gp = v`; `st(view(stringOf("hello")))`, then `println(w)` | `hello` | AR-8; AR-37 (3) |
| ST-71 | `for (borrow b in bytes(stringOf("hi"))) { p = unsafe &b; }`, then `*p` read after the loop | `105` | AR-11; AR-37 (4) |
| ST-72 | An inner `while` whose condition releases a temporary (`lenOf(stringOf("ab"))`), nested in a `while`, a C `for`, an element loop with `continue`, and a `do-while` | `while 6`, `for 4`, `in 103`, `do 4` | spec/04 §3; AR-37 (8) |
| ST-73 | `st(v)` stores `raw u8(toCString(v))` through a module `raw PB` that `main` points at its local `pb` (`struct PB { p: raw u8; }`); `*pb.p` read after the call | `after`, `104` | AR-8; AR-37 (3), (7) |
| ST-74 | A pointer to view storage made in another function: `aim(borrow xs)` sets a module `raw Array<str>`; `main` sets `gp = &target` and `work()` calls `st(view(...))` then reads `*gp`; `gp = addrOf(borrow arr)` returns `&a[1]` | `after`, `hello`; `hello`; `hello` | AR-8; AR-37 (7) |
| ST-75 | `while (k < 2) { let j: u8 = 0; while (idOf(tok(j)) < 2) { j = j + 1; } k = k + 1; }` | `drop 0`, `drop 1`, `drop 2` twice, then `end` | spec/04 §3; AR-3; AR-37 (8) |

### Module initializers (03-04)

Legs: every leg.

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-41 | Module-level `let counter: i32 = 0;` and `let g: i32 = three(next(), next(), 0);`; `main` prints `g` | `120` | spec/04 §3; spec/10 module initialization; FR-9; AR-5 |
| ST-42 | Module-level `let h: i32 = three(counter + 0, next(), 0);` (counter declared first, 0); `main` prints `h` | `10` | spec/04 §3; FR-9; AR-5, AR-6 |
| ST-43 | Module-level `let a: u8 = idOf(tok(1)); let b: i32 = say(9);`; `main` prints `$"main {a} {b}"` | `drop 1`, `say 9`, `main 1 9` | spec/04 §3; FR-9; AR-5 |
| ST-44 | Module-level `let a: i32 = 2147483647; let b: i32 = a++;`; `main` prints `b a` | `2147483647 -2147483648`; no UBSan report | spec/04 §5; FR-7, FR-9; AR-5 |
| ST-45 | Module-level `let flag: bool = true; let q: i32 = flag ? three(next(), next(), 0) : 0;`; `main` prints `q` | `120` | spec/04 §3; FR-9; AR-5, AR-15 |
| ST-76 | Module-level `let g: i32[3] = [next(), counter, next()];` (added by runtime AR-38, issue #104) | `1 1 2` | spec/04 §3 (array elements in order); FR-9 |
| ST-77 | Module-level `let g: i32[2][2] = [[next(), counter], [next(), counter]];` | `1 1 2 2` | spec/04 §3; FR-9 |
| ST-78 | Module-level array of struct literals `[P { a: next(), b: counter }, P { a: next(), b: counter }]` | `1 1 2 2` | spec/04 §3; FR-9 |
| ST-79 | Module-level `[P { a: counter, b: next() }, P { a: counter, b: next() }]` (added by the Phase 4 review, runtime AR-38 (18)) | `0 1 1 2` | spec/04 §3; FR-9 |
| ST-80 | A program whose `stash(v: str)` keeps `raw u8(toCString(v))` in a module `raw` global; `let n = stash(view(stringOf("held")));` then `let c = peek();` reads through it | `1 104`; ASan clean | AR-8; AR-37 (7); AR-38 (9) |
| ST-81 | `keep(s: String)` keeps `raw u8(s)`; the module read equals the function-body read of a second `"hello"` | `1 1 true` | AR-37 (7); AR-38 (14) |
| ST-82 | `let r: i32[2] = [unsafe getp().a, bump()];` where `bump` changes `gp.a` | the body's value (`1`) | spec/04 §3; AR-38 (10) |
| ST-83 | Six literals whose later element or field traps (bounds, division) after an earlier `say(…)`, including fields out of declaration order (`P { b: say(5), a: xs[bad] }`) | `say …` first, then the fault | spec/04 §3; spec/05 §15; AR-38 (11) |
| ST-84 | `use(S { s: stringOf("x"), n: counter }, next())` and its conditional and dot-receiver forms | the function body's values | spec/04 §3; AR-38 (12) |
| ST-85 | `let a: i32 = unsafe (*pp())++;` at `INT_MAX`; guarded `++(*pp())` and `(*ps()).v++` | `pp` called once; wraps; no UBSan report | spec/04 §5; AR-10; AR-38 (13) |
| ST-86 | `slice(xs, lo + 0, bump())` in a function body and `rawStr` arguments in an initializer | length 1; writes reach `xs` | spec/04 §3; FR-1; AR-38 (17) |
| ST-87 | `(off \|\| idOf(tok(17)) == 17) ? say(18) : 0` in an initializer | `say 18`, then `drop 17` | spec/04 §3; AR-38 (16) |
| ST-88 | Owning struct literals (`Tok` and `String` fields) with an inline effect, moved into a struct's fixed-array field, a nested compound field, a conditional element, reordered outer fields, and under a guard (runtime AR-38 (19)) | each `drop N` once, in the function body's order; ASan clean | AR-8; AR-38 (19) |
| ST-89 | A `?:`-arm struct literal stored field by field with an out-of-range index, a division by zero, or a float-to-integer field; a nested literal; conditional struct and fixed-array fields (issue #116) | the stdout before the fault, then `E11211`/`E11210`/`E11212`, as in a function body | spec/05 §15; AR-38 (20) |

> **Authoring rule:** where a program above needs a spelling the spec writes differently (a
> capture list, a `raw` cast, a stdlib helper to print a `cstring`), the spec-test author uses the
> spec's form; the expected output does not change. A case whose exact form the front end rejects
> for an unrelated reason is reported as a blocker, never rewritten to pass.

## Test Categories

### Specification Tests (from ST-cases above)

| Test File | ST Cases Covered | Component |
| --------- | ---------------- | --------- |
| `compiler/tests/evaluation_order_and_temporaries_spec_test.rs` | ST-1..ST-7, ST-51 | 03-01 |
| same file | ST-8..ST-25, ST-46, ST-49, ST-50, ST-52..ST-67 | 03-02 |
| same file | ST-26..ST-40, ST-47, ST-48, ST-68..ST-75 | 03-03 |
| same file | ST-41..ST-45, ST-76..ST-89 | 03-04 |

**Red-phase notes** (host, release `clc`, at `a995cd87`; the author records the observed result of
each case):

- Red only under a sanitizer: ST-1, ST-2, ST-5, ST-7, ST-44 (UBSan; the values print correctly on
  plain host builds and on m68k with `-fwrapv`); ST-24 (ASan; a plain build reads freed memory
  with no fixed result).
- Already green today, kept as regression guards: ST-3 (narrow types promote to `int`, so the raw
  `++` has no signed overflow); all of ST-4 (lines 1–2 by GCC's order, line 3 by the existing
  update pin); ST-9 except its first line; ST-11(c); the second half of ST-17; ST-18, ST-21, and
  ST-25 (GCC happens to pick source order); ST-36; all of ST-37; ST-40; ST-48(c), (d), and (e);
  ST-51 (held today by the existing update pin; it guards Phase 1). The GCC-order cases have their
  emitted order pinned by impl tests instead.
- Red today by value or fault: every other case, including ST-46(c) (the message is never
  evaluated), ST-46(d) (exits 0 today), ST-48(a), (b), and (f) (the owned iterable is freed on
  `continue` or before the body's `defer`; a segfault today), ST-49 (`10 0`), ST-50 (`21`), and ST-52 and ST-53 (added at execution; red on `911f87c1` per the Phase 1 review probes).

### Implementation Tests (edge cases, internals)

| Test File | Description | Priority |
| --------- | ----------- | -------- |
| `compiler/tests/evaluation_order_and_temporaries_impl_test.rs` | Update fills: the eager pinned store, the guarded comma form, and the loop-condition prefill, for every width; a volatile overlay field read once and written once; no raw integer `++(`/`)++` in the emitted corpus and examples | High |
| same file | Classifier: one case per class and per construct row; S only for scalar locals and parameters never address-taken; a member or element read is R; a type-name call is a cast; the hot-loop bodies of `benchmarks/sieve` and `benchmarks/local-table` contain no pin or temporary that the `a995cd87` compiler's emission of the same loop lacks; struct compound literals, binary operands, volatile reads, intrinsic arguments, the callee before its arguments (ST-21's shape), and the dot receiver before the arguments emitted in source order; deferred-fill settling (`three(c ? len(m[next()]) : 0, next(), 0)`); a direct read before an update inside a guarded or loop operand is filled first (`c && i + i++ == 2` is `true`, `!c || two(i, i++) == 11`); `b = Box<String> { value: b.value };` emits no `__cl_save` | High |
| same file | Owner drain: one release per owner per path (`break`, `continue`, `return`, loop iterations); no ladder rung for a drained owner; the element-loop iterable's temporary and owners are rungs of the loop's scope (never released on `continue`); the speculative-pass owner identity; each AR-8 clause (i)–(iv) and each type-test leaf keeps today's placement, including a statement that stores a handle (a hosted-amiga emit of `let s: Screen? = openScreen(320, 200, 2, toCString(stringOf("T")));` keeps the title owner on the ladder); a mixed statement keeps every owner (the documented coarse case) | High |
| same file | Initializer walk: emitted order; the three release categories of 03-04 (retained, view-carrying, released after the initializer's store); a literal the walk already stores element-wise in source order gets no pin | Med |
| same file | Determinism: each new shape emits byte-identical C twice | Med |
| existing impl suites | pins that show a raw update (33 lines, 3 suites) and `__cl_owned` placement (280 places, 18 `*_impl_test.rs` suites) updated for the intended change only (AR-21); the four spec suites with `__cl_owned` text are never edited | High |

### Integration Tests

| Test | Components | Description |
| ---- | ---------- | ----------- |
| existing spec suites (AR-21 list) | whole compiler | unchanged and passing after every phase |
| `make differential` | host vs hosted-amiga | stdout identical for the corpus programs |

### End-to-End Tests

| Scenario | Steps | Expected Result |
| -------- | ----- | --------------- |
| On-target matrix | `make verify` (final gate) | every FS-UAE leg and `run-fault-amiga` pass |

## Test Data

### Fixtures Needed
The probe stub, the Tok module, and the sequence helpers (§Fixtures); a scratch file path for
ST-31.

### Mock Requirements
None; programs run for real.

## Verification Checklist
- [ ] All specification test cases (ST-*) defined with concrete input/output pairs
- [ ] Every ST case traces to a requirement, spec doc, or AR entry
- [ ] Specification tests written BEFORE implementation
- [ ] Specification tests verified to FAIL before implementation (red phase, plain and under
      each sanitizer), with the already-green cases above recorded
- [ ] All specification tests pass after implementation (green phase)
- [ ] Implementation tests written for edge cases and internals
- [ ] All unit / integration / E2E tests pass
- [ ] No regressions in existing tests
- [ ] Every required test of §Coverage Goals exists
