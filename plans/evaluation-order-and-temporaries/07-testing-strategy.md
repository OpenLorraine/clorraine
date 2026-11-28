# Testing Strategy: Evaluation Order and Temporaries

> **Document**: 07-testing-strategy.md
> **Parent**: [Index](00-index.md)

## Testing Overview

### Coverage Goals

| Code type | Target |
| --------- | ------ |
| Operand classifier, pin rule, owner drain (`own/sequencing.rs`, `own/statement_owners.rs`) | 90% |
| Lowering and emitter changes | 80% |
| Docs | reviewed, links checked by `make site-check` when `site/` changes |

- Test names state behaviour: `should_<expected>_when_<condition>`.
- Every spec case runs as a real program; the observable is stdout, the exit status, the runtime
  fault, a sanitizer report, or a diagnostic. Emitted-C text is asserted only in impl tests.
- E2E: the final gate's `make verify` runs the changed emission on FS-UAE (AR-16); no new harness.

## Test Slices & Groups (optional)

N/A — full verify only. Red and green phases run the declared spec file with
`make -C docker exec IMAGE=clorraine-sdk:windows-cli CMD="cargo test --test evaluation_order_and_temporaries_spec_test"`.

## Legs (AR-26)

| Leg | How | Skips when |
|---|---|---|
| host debug | `clc --profile host`, `cc -std=c99 -Wall -Wextra -Werror` | never |
| host release | same with `-O2` | never |
| ASan | under `RDC_ASAN` (`make asan`) | the variable is unset |
| UBSan | under `RDC_UBSAN` (`make ubsan`), `-fsanitize=undefined -fno-sanitize-recover` | the variable is unset |
| hosted-amiga, hosted-amiga-13 | m68k GCC with the profile flags (incl. `-fwrapv`), run under `vamos` | the SDK toolchain is absent |
| vbcc build-only | `vbcc +aos68k -c99 -O2 -cpu=68000`, no warnings, following `c_name_integrity_spec_test.rs:395-442` (AR-22) | vbcc is absent |

## Fixtures

Programs are written inline into the scratch folder at test time (AR-26). Common pieces:

- **Tok** — module `Probe.Tok` exactly as `plans/independent-assessment/probes/WS2/tok.clo`: an
  exported `handle Tok freedBy dropTok` whose deleter prints `drop <id>`; `tok(id: u8): Tok`;
  `idOf(t: Tok): u8`.
- **Sequence helpers** — a module-level `let counter: i32 = 0;`;
  `next(): i32 { counter = counter + 1; return counter; }`;
  `pair(a: i32, b: i32): void` prints `$"{a} {b}"`;
  `three(a: i32, b: i32, c: i32): i32 { return a * 100 + b * 10 + c; }`; `one(a: i32): i32`
  returns `a`; `say(n: i32): i32` prints `$"say {n}"` and returns `n`.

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

Legs: host debug and release, UBSan, hosted-amiga, hosted-amiga-13, vbcc build-only.

| #    | Input / Scenario | Expected Output / Behavior | Source |
|------|------------------|----------------------------|--------|
| ST-1 | The program of `probes/WS3/310-increment-wrap.clo` (incr, decr, pre, addAssign, mulAssign, negate at the `i32` limits) | prints `-2147483648 2147483647 -2147483648 -2147483648 -2147483648 -2147483648`; exit 0; no UBSan report | spec/04 §5 B7, spec/17 §14; FR-7; AR-1 |
| ST-2 | `let y: i32 = 2147483647; let a: i32 = y++;` print `a y`; `let z: i32 = -2147483647 - 1; let b: i32 = z--;` print `b z`; `let w: i32 = 2147483647; println($"{++w}");`; `let v: i32 = -2147483647 - 1; println($"{--v}");` | `2147483647 -2147483648`, `-2147483648 2147483647`, `-2147483648`, `2147483647`; no UBSan report | spec/04 §5 (`x++` old value, `++x` new value, wrapping); FR-7 |
| ST-3 | Narrow widths: `let b: i8 = 127; let c: i8 = ++b;` print `b c`; `let s: i16 = -32768; let t: i16 = s--;` print `s t`; `let u: u8 = 255; let x: u8 = u++;` print `u x`; `let h: u16 = 0; let k: u16 = --h;` print `h k` | `-128 -128`, `32767 -32768`, `0 255`, `65535 65535`; no UBSan report | spec/02 §10 wrapping; spec/04 §5; FR-7 |
| ST-4 | `let i: i32 = 0; let xs: i32[4] = [10, 20, 30, 40]; let v: i32 = xs[i++];` print `v i`; `let w: i32 = ++i;` print `w i`; `pair(i++, i);` | `10 1`, `2 2`, `2 3` | spec/04 §3 (left to right), §5; FR-7 |
| ST-5 | `let cell: i32 = 2147483647; let q: raw i32 = unsafe &cell;` and `pick(r: raw i32): raw i32` that increments a call counter and returns `r`; `let z: i32 = unsafe (*pick(q))++;` print `z calls cell` | `2147483647 1 -2147483648`; no UBSan report | spec/04 §5 (the place is updated once); FR-7; AR-10 |
| ST-6 | Statement updates through a dereference: `cell = 0;` then `unsafe { (*q)++; } unsafe { (*q)++; } unsafe { (*q)--; }` print `cell`; `unsafe { (*pick(q))++; }` print `calls cell` (calls reset to 0 first); `cell = -2147483647 - 1; unsafe { (*q)--; }` print `cell` | `1`, `1 2`, `2147483647`; no UBSan report | spec/04 §4, §5; FR-8; AR-7a |
| ST-7 | `let i: i32 = 2147483647; let c: bool = false; let r: bool = c && i++ > 0;` print `r i`; `c = true; r = c && i++ > 0;` print `r i` | `false 2147483647`, `true -2147483648`; no UBSan report | spec/04 §3 (`&&` evaluates the right operand only when needed), §5; FR-7 |

### Evaluation order (03-02)

Legs: host debug and release, ASan, hosted-amiga, hosted-amiga-13, vbcc build-only (ST-11 and
ST-46(b) run on host and hosted-amiga only, since they fault). ST-46 is numbered after the release
cases because it was added in the follow-up round.

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-8  | `pair(next(), next());` then `counter = 0; println($"{three(next(), one(next()), next())}");` | `1 2`, `123` | spec/04 §3 call row; FR-1; AR-1 |
| ST-9  | `counter = 1; let a: i32 = counter + next();` print `a`; `counter = 0; let d: i32 = next() - next();`; `counter = 0; let m: i32 = next() * 10 + next();`; `counter = 0; let lt: bool = next() < next();` | `3`, `-1`, `12`, `true` | spec/04 §3 binary row; FR-1; AR-6 |
| ST-10 | `counter = 0; pair(counter + 0, next());` `counter = 0; pair(next(), counter + 0);` and a global `g: i32` with `bumpG(): i32 { g = g + 100; return 1; }`: `g = 10; pair(g * 1, bumpG());` | `0 1`, `1 1`, `10 1` | spec/04 §3; FR-1; AR-6, AR-9 |
| ST-11 | (a) `let xs: i32[2] = [1, 2]; let i: i32 = 5; pair(say(1), xs[i]);` (b) `let z: i32 = 0; pair(say(1), 10 / z);` (c) `three(xs[i], say(1), say(2));` — one program each | (a) stdout `say 1`, then the run ends with runtime fault `E11211`; (b) stdout `say 1`, then `E11210`; (c) empty stdout, then `E11211` | spec/04 §3; spec/05 §15 (faults abort); spec/14 E11210, E11211; FR-1; AR-6 |
| ST-12 | A global `gi: i32 = 0` and `bumpi(): i32 { gi = gi + 1; return 0; }`; `let xs: i32[4] = [10, 20, 30, 40]; pair(xs[gi], bumpi());` | `10 0` | spec/04 §3 (index: base, then index, before the next argument); FR-1; AR-6 |
| ST-13 | `eat(take s: String): i32 { return 7; }`, `pairv(a: usize, b: i32)` printing `$"{a} {b}"`; `let s: String = stringOf("hello"); pairv(len(s), eat(take s));` | `5 7`; ASan clean | spec/04 §3; spec/03 moves; FR-1; AR-9 |
| ST-14 | `setFirst(borrow b: u8[2]): i32 { b[0] = 90; return 1; }`; `let buf: u8[2] = [10, 20]; let v: u8[] = buf; pair(i32(v[0]), setFirst(borrow buf));` (if the borrow rules reject this exact form, the case uses the nearest accepted form in which a later argument writes the storage an earlier view reads) | `10 1` | spec/04 §3; FR-1; AR-9 |
| ST-15 | `poke(p: raw i32): i32 { unsafe { *p = 10; } return 0; }`; `let x: i32 = 1; let p: raw i32 = unsafe &x; pair(x, poke(p));` then `x = 1; let s: i32 = x + poke(p);` print `s x` | `1 0`, `1 10` | spec/04 §3; FR-1; AR-9 |
| ST-16 | `let x: i32 = 0;` and a call whose earlier argument is `x` and whose later argument invokes a lambda with a `borrow` capture of `x` that sets `x = 1` and returns `1` (spec/06 capture syntax) | `0 1` | spec/04 §3; spec/06 captures; FR-1; AR-9 |
| ST-17 | Global `g: i32 = 10`, `bumpG()` as in ST-10: `g += bumpG();` print `g`; `let ys: i32[2] = [0, 0];` with `idx(): i32` printing `idx` and returning `1`, `val(): i32` printing `val` and returning `5`: `ys[idx()] += val();` print `ys[1]` | `11`; then `idx`, `val`, `5` | spec/04 §4 (`x op= y` is `x = x op y`, target evaluated once), §3; FR-1; AR-6 |
| ST-18 | `struct P { a: i32; b: i32; }`; `counter = 0; let p: P = P { a: next(), b: next() };` print `p.a p.b`; `counter = 0; let r: P = P { b: next(), a: next() };` print `r.a r.b`; `counter = 0; let xs: i32[3] = [next(), next(), next()];` print all three | `1 2`, `2 1`, `1 2 3` | spec/04 §3 struct and array literal rows; FR-1 |
| ST-19 | `t(): bool { return true; }`; `counter = 0; let r: bool = t() && three(next(), next(), 0) == 120;`; `counter = 0; let q: i32 = t() ? three(next(), next(), 0) : 0;`; `counter = 0; let n: i32 = 0; while (n < 1 && three(next(), next(), 0) == 120) { n = n + 1; }` print `r q n` | `true 120 1` | spec/04 §3; FR-1; AR-15 |
| ST-20 | `mkS(): String { counter = counter + 1; return stringOf($"{counter}"); }`, `dig(s: String): i32` returning the number `s` spells (or `counter` at call time), `ps2(a: String, b: i32)` printing `$"{a} {b}"`; `counter = 0; ps2(mkS(), dig(mkS()));` | `1 2`; ASan clean | spec/04 §3; FR-1; AR-15 |
| ST-21 | A function `getF(n: i32): func(i32): i32` that calls `say(n)` and returns a named function; `getF(1)(say(2));` | `say 1`, `say 2` | spec/04 §3 (callee, then arguments); FR-1 |
| ST-22 | `apply(f: func(i32, i32, i32): i32): i32 { return f(next(), next(), 0); }` with `f = three`; `counter = 0; println($"{apply(three)}");` | `120` | spec/04 §3; FR-1; AR-9 |
| ST-23 | `first<T>(a: T, b: T): T { return a; }`: `counter = 0; println($"{first<i32>(next(), next())}");`; `run<T>(x: T): i32 { return three(next(), next(), 0); }`: `counter = 0; println($"{run<i32>(0)}");` | `1`, `120` | spec/04 §3; spec/09 generics; FR-1 |
| ST-24 | `let s: String = stringOf("abc"); let v: str = s; s = stringOf(v); println(s);` and the same reassignment twice in a loop | `abc` (and `abc` after the loop); ASan clean: no use-after-free, no leak | spec/04 §3 assignment row (right side before the old value drops); FR-2; AR-4 |
| ST-25 | `let ys: i32[4] = [0, 0, 0, 0]; counter = 0; ys[next()] = next() * 10;` print all four | `0 20 0 0` | spec/04 §3 assignment row (target location, then right side); FR-1 |
| ST-46 | (a) `counter = 0; assert(counter == 0, $"message {next()}"); println($"after {counter}");` (b) a separate program: `assert(say(1) == 0, $"m {say(2)}");` | (a) `after 1`, exit 0; (b) `say 1`, `say 2`, then the run ends with runtime fault `E11213` | spec/04 §11 (`assert` is callable as a free function), §3 call row; spec/14 E11213; FR-11; AR-27 |

### Statement-end release (03-03)

Legs: host debug and release, ASan, hosted-amiga, hosted-amiga-13, vbcc build-only (ST-38 and
ST-47 are compile-only rejections; ST-31 runs on host and hosted-amiga).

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
| ST-37 | View-carrying shapes accepted today: (a) `let d: u8[] = bytes(stringOf("hello"));` print `d[0]`; (b) `let w: u8[] = bytes(stringOf("hi")); { w = bytes(stringOf("bye")); }` print `w[0]`; (c) a `func(u8[]): u8[]`-typed local `f` bound to a named function returning its argument, `let v: u8[] = f(bytes(stringOf("xq")));` print `v[0]`; (d) `let outer: u8[] = bytes(stringOf("a")); { let d2: u8[] = bytes(stringOf("xy")); outer = d2; }` print `outer[0]`; (e) a `cstring` from `toCString(stringOf("alpha"))` stored by `let`, in a struct field, and in a `cstring[2]` literal, each read after its statement; (f) `xs.push(take toCString(stringOf("r")))` on an `Array<cstring>`, read after the statement | (a) `104`, (b) `98`, (c) `120`, (d) `120`, (e) each read returns the stored text, (f) the read returns `r`; every leg ASan clean; no diagnostic | FR-3 (view-carrying statements keep their owners); AR-8; spec/03 views |
| ST-38 | (a) `let u: str = "init"; let i: i32 = 0; while (i < 2) { u = stringOf($"m{i}"); i = i + 1; } println(u);` (b) the same with `ys[i] = stringOf($"n{i}")` on a `str[2]` read after the loop (c) inside a loop, `let v: str = stringOf($"n{i}"); if (i == 0) { w = v; }`, `w` read after the loop | each is rejected with `E10030` "borrow of a compiler-generated owner does not live long enough"; no C is written | FR-6; AR-24 (the single-level forms already report `E10030`) |
| ST-39 | `let i: u8 = 0; while (i < 2) { println($"{idOf(tok(i))}"); i = i + 1; } println("end");` | `0`, `drop 0`, `1`, `drop 1`, `end` | spec/04 §3; FR-3 |
| ST-40 | `let r: bool = false && idOf(tok(1)) == 1; println($"{r}"); let q: u8 = true ? 7 : idOf(tok(2)); println($"{q}");` | `false`, `7` (no `drop` line); ASan clean | spec/04 §3 (`&&`, `?:` evaluate one side); FR-3; AR-8 |
| ST-47 | `struct Box { v: String; }`, `mk(s: str): Box { return Box { v: stringOf(s) }; }`; `f(x: str): str { let ys: str[1] = [x]; ys[0] = mk("xy").v; return ys[0]; }` | rejected with exactly one `E10035` "cannot return a view of local 'ys'"; no diagnostic text contains `__cl_`; no C is written | spec/14 E10035 (`cannot return a view of local '{name}'`); FR-12; AR-28 |

### Module initializers (03-04)

Legs: host debug and release, ASan, UBSan, hosted-amiga, hosted-amiga-13, vbcc build-only.

| #     | Input / Scenario | Expected Output / Behavior | Source |
|-------|------------------|----------------------------|--------|
| ST-41 | Module-level `let counter: i32 = 0;` and `let g: i32 = three(next(), next(), 0);`; `main` prints `g` | `120` | spec/04 §3; spec/10 module initialization; FR-9; AR-5 |
| ST-42 | Module-level `let h: i32 = three(counter + 0, next(), 0);` (counter declared first, 0); `main` prints `h` | `10` | spec/04 §3; FR-9; AR-5, AR-6 |
| ST-43 | Module-level `let a: u8 = idOf(tok(1)); let b: i32 = say(9);`; `main` prints `$"main {a} {b}"` | `drop 1`, `say 9`, `main 1 9` | spec/04 §3; FR-9; AR-5 |
| ST-44 | Module-level `let a: i32 = 2147483647; let b: i32 = a++;`; `main` prints `b a` | `2147483647 -2147483648`; no UBSan report | spec/04 §5; FR-7, FR-9; AR-5 |
| ST-45 | Module-level `let flag: bool = true; let q: i32 = flag ? three(next(), next(), 0) : 0;`; `main` prints `q` | `120` | spec/04 §3; FR-9; AR-5, AR-15 |

> **Authoring rule:** where a program above needs a spelling the spec writes differently (a
> capture list, a `raw` cast, a stdlib helper to print a `cstring`), the spec-test author uses the
> spec's form; the expected output does not change. A case whose exact form the front end rejects
> for an unrelated reason is reported as a blocker, never rewritten to pass.

## Test Categories

### Specification Tests (from ST-cases above)

| Test File | ST Cases Covered | Component |
| --------- | ---------------- | --------- |
| `compiler/tests/evaluation_order_and_temporaries_spec_test.rs` | ST-1..ST-7 | 03-01 |
| same file | ST-8..ST-25, ST-46 | 03-02 |
| same file | ST-26..ST-40, ST-47 | 03-03 |
| same file | ST-41..ST-45 | 03-04 |

Red-phase notes the author records: ST-4 (first two lines), ST-9 (`next() - next()`), ST-18,
ST-25, and the comparison parts of ST-9 already pass on GCC because GCC happens to pick source
order; ST-37 already passes (it guards against regression). Their emitted order is pinned by impl
tests instead.

### Implementation Tests (edge cases, internals)

| Test File | Description | Priority |
| --------- | ----------- | -------- |
| `compiler/tests/evaluation_order_and_temporaries_impl_test.rs` | Update fills: the three fill sites and every width; a volatile overlay field read once and written once; no raw integer `++(`/`)++` in the emitted corpus and examples | High |
| same file | Classifier: one case per class and per construct; S excludes address-taken locals; the benchmark hot loops (`flags[i] == 1`, `total * 31 + u32(table[i])`) emit no pin; struct compound literals, binary operands, volatile reads, and intrinsic arguments emitted in source order; deferred-fill settling (`three(c ? len(m[next()]) : 0, next(), 0)`) | High |
| same file | Owner drain: one release per owner per path (`break`, `continue`, `return`, loop iterations); no ladder rung for a drained owner; the speculative-pass owner identity; each AR-8 clause (store, `take`, return) keeps today's placement; a mixed statement keeps every owner (the documented coarse case) | High |
| same file | Initializer walk: emitted order, per-initializer release, the view-carrying initializer keeps the function-end release | Med |
| same file | Determinism: each new shape emits byte-identical C twice | Med |
| existing impl suites | pins that show `(i)++` (33 lines, 3 suites) and `__cl_owned` placement (292 places, 22 suites) updated for the intended change only (AR-21) | High |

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
The Tok module and the sequence helpers (§Fixtures); a scratch file path for ST-31.

### Mock Requirements
None; programs run for real.

## Verification Checklist
- [ ] All specification test cases (ST-*) defined with concrete input/output pairs
- [ ] Every ST case traces to a requirement, spec doc, or AR entry
- [ ] Specification tests written BEFORE implementation
- [ ] Specification tests verified to FAIL before implementation (red phase), with the GCC-luck
      cases above recorded
- [ ] All specification tests pass after implementation (green phase)
- [ ] Implementation tests written for edge cases and internals
- [ ] All unit / integration / E2E tests pass
- [ ] No regressions in existing tests
- [ ] Test coverage meets goals
