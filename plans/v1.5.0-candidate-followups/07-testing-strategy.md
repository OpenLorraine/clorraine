# Testing Strategy: v1.5.0 Candidate follow-ups

> **Parent**: [Index](00-index.md)

All specification tests live in `compiler/tests/candidate_followups_spec_test.rs` (AR-08). The suite references `RDC_ASAN` and `RDC_UBSAN`, so the sanitizer runners include it. Host runnable controls build with `cc -std=c99 -O0 -g -Wall -Wextra -Werror -fwrapv`. A rejection test pins exactly one error, its code and message, and its `line:column`, and requires that no C was written. Expectations come from the spec and the owner rulings, never from the implementation.

## Specification test cases

| ID | Input | Expected | Source |
|---|---|---|---|
| ST-01 | Inside `unsafe { }` in a helper, with `v: str` and `pv: raw str = &v`: `*pv = stringOf("t")`, `*pv = flag ? s : stringOf("b")`, `*pv = flag ? v : view(stringOf("c"))`, `*pv = view(flag ? s : stringOf("d"))`, `*pv = mkH().name`. Then, with `pa: raw str[2]`: `*pa = [stringOf("e0"), stringOf("e1")]` and `(*pa)[0] = stringOf("e0")`. | Each reports exactly `E10030` `borrow of a compiler-generated owner does not live long enough` (or `a statement temporary`) at the stored value; no C. | R1, AR-02, AR-03 |
| ST-02 | `*pv = view(stringOf("hello"))`; `*pv = s` (named `String`); `*pv = "literal"`; `*pv = w` (`w: str`); `*pa = [view(stringOf("e0")), "k"]`; `*ps = stringOf("x")` with `ps: raw String`; `*pv = $"t{n}"`; a generic `put<T>(p: raw T, v: T)` at `String` and `i32` | Accepted. Each strict-builds and runs with the expected stdout under ASan with leak detection, except the template, which only builds because of the #289 leak. Emitted C is byte-identical to the baseline. | R1 compatibility, AR-02, AR-12 |
| ST-03 | With a read-only `p: raw S`, inside `unsafe { }`: `p.f = 4`; `p.f += 3`; `p.f++`; `unsafe p.f = 4`; with `p: raw i32`, `p[1] = 4` | Accepted. Each strict-builds and runs, and the caller observes the stored values. | R2, AR-04 |
| ST-04 | `p = q` with a read-only `p: raw S`; `s.f = 1` with a read-only `s: S`; `p.f = 4` outside `unsafe`; `h.ptr.f = 4` with a read-only `h: H`; `q.f = 4` with `const q: raw S` | `E10024`, `E10024`, `E10600`, `E10024`, `E10023` respectively, each the only error; the last two are pinned until #290. | R2 boundaries, AR-04, AR-05 |
| ST-05 | `unsafe *p = 6;`, `unsafe *p += 1;`, `(unsafe *p) = 6;`, `unsafe *p++;` with `p: raw i32`; then the controls `unsafe *p = *q;`, `*p = 6;` without `unsafe`, `unsafe *n = 6;` with `n: raw i32?` | The first four are accepted and run; each function body's C is byte-identical to its `unsafe { … }` block twin. The controls report `E10600` at `*q`, `E10600` at `*p`, and `E10010`. | R3, AR-06; spec 04 §7 |
| ST-06 | On `host`, stdout piped: `println("before"); panic("b");`; `print("partial"); panic("c");` (no newline); `println("x"); let i: i32 = 5; xs[i]` (`E11211`); `println("y"); assert(false, "m");` (`E11213`) | stdout holds exactly the printed text. stderr's first line is unchanged (`panic: b` / `panic: c` / `error E11211: …` / `error E11213: …`). The run ends abnormally. | R4, AR-07 |
| ST-07 | Base (plan baseline) against head: emitted C for `spec/tests/{corpus,run,staged,compile-fail}`, examples, benchmarks and fuzz seeds on `host`, `hosted-amiga`, `hosted-amiga-13` and `freestanding` | Programs accepted by both are byte-identical, except that host units differ only by the shim's added `fflush(stdout);` lines. No status change outside R1/R2/R3. Newly rejected programs write no C. Newly accepted ones strict-build. | AR-12 |

## Red-phase evidence

Run the suite against the plan-baseline sources before each fix. Every R1–R4 case must fail for the stated reason and every compatibility control must pass. A crash, a harness error, or a skipped case does not count as red. Record the red tree, the test blob, and the pass/fail counts in the execution plan.

## Verification commands

| Scope | Command |
|---|---|
| Task verify (invariant oracles) | `make -C docker exec CMD="cargo test --test candidate_read_checks_spec_test --test candidate_diagnostics_spec_test -- --test-threads=1"` |
| New suite | `make -C docker exec CMD="cargo test --test candidate_followups_spec_test -- --test-threads=1"`; sanitizers via `RDC_ASAN=1` / `RDC_UBSAN=1` |
| Phase gate | `make gate BASE=<phase baseline tree>` (preview with `DRY=1`; the expected legs are `check`, `ubsan` and `asan`) |
| Close-out gate | `make gate BASE=<plan baseline tree>`; plus `make site-check` if a changed public page is not selected |
