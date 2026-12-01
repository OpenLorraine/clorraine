# Current State: Front-end limits and checks

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

All observations are at HEAD dd51e13e (debug and release `clc`, 8 MB main stack, SDK container),
from the plan's own probes and the coverage hunt ([register](00-ambiguity-register.md) §Coverage
Map). Observations marked "(preflight)" were added by the preflight at e55cc689
([report](00-preflight-report.md)); the compiler is unchanged between the two commits.

## Existing Implementation

### Pipeline and routes

| Route | Entry | Parse | Later stages |
|---|---|---|---|
| `clc` | `compiler/src/main.rs` → `driver::run` (`driver.rs:147-260`) | `analysis::parse_inner` | sema, own, ir, codegen; `--parse-only` returns after parsing (`driver.rs:216-219`) |
| `clorraine build/run/emit` | `clorraine_main.rs` → `clorraine/build.rs:81` (`crate::driver::run` in process) | same | same |
| `clorraine --doc` | `clorraine/docgen.rs:56` → `analysis::parse` | same | none |
| `clorraine-lsp` | `lsp_main.rs` → `lsp/server.rs:53-75` (the handler runs on the main thread; the reader runs on a spawned thread, `:59`) | `parse_partial` (`server.rs:377`; keeps trees with errors, `analysis.rs:186,208-215`); workspace index (`lsp/workspace.rs:280`) | `analyze` on publish (`server.rs:414`); recursive AST walks in `lsp/symbols.rs:245,349` and `lsp/source_references.rs:138-209` |

- No code sets a thread stack size, handles panics (`catch_unwind`, `set_hook`), or limits
  nesting. The only depth counter in the parser is `angle_depth`, used for `>>` splitting.
- The LSP JSON reader caps JSON nesting at 128 (`lsp/json.rs:209`).
- In-process callers of `driver::run` also exist in tests (`c_name_integrity_impl_test.rs:270`).

### Relevant files

| File | Purpose | Changes needed |
|---|---|---|
| `compiler/src/parse/{mod,expr,stmt,types}.rs` | Recursive-descent parser; `speculate()` (`mod.rs:286-303`); lambda and type-argument attempts (`expr.rs:598-612`, `types.rs:239-247`, the rewind at `expr.rs:422`); template-placeholder sub-parser (`expr.rs:558-595`) | Height and descent bounds, E20009, truncation, speculation memo (03-01) |
| `compiler/src/analysis.rs` | `parse`, `parse_partial`, `parse_inner`, `analyze_with` | Every route uses the bounded parser (03-01) |
| `compiler/src/{main,clorraine_main,lsp_main}.rs`, new `compiler/src/stack.rs` | Binary entry points | Large-stack thread (03-01) |
| `compiler/src/token.rs:212`, `compiler/src/lex/`, `compiler/src/ast/expr.rs:19` | `TokenKind::Int(u64)`, `ExprKind::Int(u64)`, with no radix | Radix on the literal (03-03) |
| `compiler/src/sema/expr.rs:690-706` (`check_int`), `sema/ops.rs:27-75,120-280`, `sema/expr.rs:1157-1160` (`check_cast`), `sema/call.rs:693-777,1292-1302,1350-1391` (generic argument typing; deferred per-instance checks `:835-850`) | Literal typing; operand adaptation; casts | Pending default check (03-03) |
| `compiler/src/sema/call.rs:631-649,1219-1238` (explicit branches), `:957-972` (`is_recursive_instantiation`, inferred path only) | Explicit type arguments | Containment check and type-stage caps (03-02) |
| `compiler/src/sema/items.rs:52-68,408-428` (`embeds_by_value`) | Struct self-embedding check | Size cap and memo (03-02) |
| `compiler/src/borrow.rs:134,175-257` | Borrow predicates (`LEND_CAPABLE_DEPTH`) | Per-query memo (03-02) |
| `compiler/src/own/generics.rs:9-10,33,74,136-163,187-222,764-870,1175,1410`; `compiler/src/own.rs:532-577`; `compiler/src/ir/mono.rs:690-711` | Instantiation collectors and records | Caps, spans, `tripped` flag, E10305 (03-02) |
| `compiler/src/sema/expr.rs:1735-1750`; `compiler/src/sema/items.rs:150-158`; `compiler/src/sema/stmt.rs:164-186,278`; `compiler/src/consts/mod.rs:684-686,711-720` | `embed` → E10213 / E10224; constant-context flag; the folder runs before sema's `embed` arm | E90006 from the folder in constant contexts (03-05) |
| `compiler/src/own/expr.rs:60-100,636-700`; `own/place.rs:520-570`; `own/lower.rs:6050-6100`; `own/call_check.rs:2225-2260` | Partial-move rules; field moves out of temporaries | No change (03-04, AR-29) |
| `spec/14-diagnostics.md`, `spec/README.md`, `spec/01-lexical.md` (§12 code table only), `spec/03-ownership.md`, `spec/07-structs.md`, `spec/13-data-inclusion.md`, `spec/16-borrow-rules.md`, `spec/04-expressions.md` (mentions only; §16 unchanged), `spec/decisions.md` | Frozen spec | Rulings AR-2, AR-5/AR-18/AR-28, AR-20/AR-29 |
| `compiler/tests/compile_fail_spec_test.rs:22-52`; `compiler/tests/stage_spec_test.rs:30-49`; `compiler/tests/dx_tooling_impl_test.rs:53`; `spec/check.sh:164-180` | Asserted codes; codes an accepted stage case must not produce; the registry row count (117); every live code needs a golden | E20009 and E90006 entries, goldens, counts 118 and 119 |
| `compiler/tests/def_strict_build_integrity_{spec,impl}_test.rs` (spec `:327-406`, impl `:256-307`) | `embed` assertions | The module-`const` assertion amended per AR-28 |

## Gaps Identified

### Gap 1: nesting depth (ASM-WS1-004, #62)

**Current — stack overflows** (rc 134):
- **Full pipeline, release:** 800 nested calls, a 1,300-term `+` chain, 4,000 parentheses, 1,500
  blocks, a 4,500-arm `else if`.
- **Full pipeline, debug:** about 300 nested calls.
- **`--parse-only`, which overflows in the parser itself:** release at 4,000 parentheses, 10,000 `raw`
  type tokens, 50,000 `else if` arms, or a 20,000-deep `W<…>`; debug at 1,500 parentheses.
  `clorraine --doc` (debug) overflows at 1,500 parentheses, all in parser frames.
- **Parentheses leave no AST node**, so the tree depth of a 4,000-parenthesis expression is 1.
- **Dropping a deep tree recurses too:** a deep `Box<Expr>` or `ElseBranch::If(Box<IfStmt>)` tree.
- **(preflight) More shapes:**
  - Prefix `-`, `!`, and `unsafe` chains, `?:` chains, and assignment chains overflow
    `--parse-only` at 20,000.
  - `f()()()…` overflows at 200,000, in the drop of the AST.
  - A left-nested chain whose first operand is itself deep, `((…(1 + 1 …) + 1 …) + 1 …)` with
    k = c = 40, overflows the full pipeline. The parser recurses only about k + c deep, but the tree
    is about k × c deep.

**Current — time:**
- A written `W<W<…>>` type is super-linear: depth 100 takes 0.16 s, 200 takes 1.6 s, 300 takes 8 s,
  and 500 takes over 60 s (in `collect_struct_instances`/`record_struct_type`).
- (preflight) Speculative parsing is exponential:
  - nested `[` literals: 40 levels 2.7 s, ×3.4 per 4 levels, from the lambda attempt at every `[`;
  - `x < y[x < y[…]]`: debug 20 levels 4.9 s, from type-argument attempts, including closed lists
    that the caller rewinds.

**Current — stack at 1,000 levels** (preflight; debug, smallest `ulimit -s` that passes):

| Construct | Stack |
|---|---|
| Nested calls | ~87 MB |
| `+` chain | ~64 MB |
| A call result's field (`f(…).v`) | ~149 MB |
| Parentheses | ~8 MB |
| Blocks | ~10 MB |
| `else if` | ~4 MB |

**Current — emitted C:** vbcc rejects emitted C nested deeper than 128 blocks (a 3,000-arm
`else if`); host GCC and m68k GCC accept it. Clang's documented default bracket depth is 256
(preflight; not run).

**Required:** FR-1..FR-4. **Fix:** 03-01.

### Gap 2: polymorphic recursion and instantiation size (ASM-WS1-005, #63)

**Current — hangs** (rc 124):
- `g<W<T>>` and `g<T[1]>` inside `g<T>`. The explicit path skips `is_recursive_instantiation` by
  design (DEF-397).
- `struct L<T> { v: T; next: raw L<W<T>>; }` used as `L<i32>`. Sema exempts `raw`
  (`sema/items.rs:52-56`), but `collect_struct_instances` follows it (`own/generics.rs:145,204`).
- Mutual recursion, explicit and inferred (`collect_ir_instances`, `own/generics.rs:806,849`).

**Current — why they grow:**
- `Ty` is an unshared tree, so a doubling `P<T,T>` reaches 2^32 leaves at depth 32.
- Instance dedup is a linear scan (`ir/mono.rs:690-711`).
- The collectors take no `Diagnostics` (`own/generics.rs:74,764`), and `own.rs` calls
  `collect_struct_instances` twice (`:532` via `collect`, and `:577`).

**(preflight) Growth in the type stage, before any collector runs:**
- 14 nested `dup(…)` calls (`func dup<T>(x: T): P<T, T>`) take more than 40 s on the full pipeline.
- A declaration chain `Sk<T> { f: S(k-1)<P<T, T>>; }`, 18 deep, takes 11 s and 268 MB in
  `embeds_by_value`.

**(preflight) Exponential borrow predicates.** A finite `W<…<i32>…>` value passed to a generic
function costs about 2^depth (16 levels 0.86 s, 18 levels 3.5 s). The cause is
`lend_capable_within`, `can_hold_view_within`, and `can_hold_pointer_within` (`borrow.rs:175-257`),
which recurse into both the type arguments and the fields.

**(preflight) Out of scope** (AR-30, owner):
- Nested loops are exponential in the ownership loop fixpoint (14 nested `while` 3.2 s debug; release
  20 levels 36.8 s; #156).
- Long statement chains that wrap an inferred type grow super-linearly (1,500 statements 3.1 s and
  3.5 MB of C; #159).

**Required:** FR-5. **Fix:** 03-02.

### Gap 3: unannotated decimal literals (ASM-WS1-001, #73)

**Current — wrong value:**
- `let a = 2147483648;` prints `-2147483648`.
- `let c = 4294967296;` emits C that fails to compile.
- `const C = 3000000000;` (local, untyped) and `$"{3000000000}"` print `-1294967296`.
- `let a = -2147483649;` prints `2147483647`.

**Already E10202:** annotated contexts, `2147483648 - 1`, array elements, and `id(3000000000)` with a
non-generic `i32` parameter.

**Must stay accepted:**
- `-2147483648`;
- `u + 4000000000` (spec/02-types.md:300; adaptation in `sema/ops.rs:217-265`);
- `u32(2166136261)` (`stdlib/std.iff.clo:324`; `check_cast` types its operand without context,
  `sema/expr.rs:1159`);
- (preflight) `pick(u, 3000000000)`, where the literal is re-typed after generic inference
  (`sema/call.rs:693-777`), and `u.pick(3000000000)`, typed with context through the receiver
  (`:1292-1298`);
- (preflight) in a generic body, `pick(x, 3000000000)` and `x == 3000000000` with `x: T`, whose fit is
  decided per instance (`sema/call.rs:766`, `:835-850`; `sema/expr.rs:549-555`);
- (preflight) `let m: i32 = -2147483648;` (negation checks its operand without context,
  `ops.rs:49-61`);
- (preflight) `3000000000 + ap(u, (n: u32) => { let z: u32 = n; return z; })`, where a lambda body is
  checked inline;
- `0xFFFFFFFF` (prints `-1`; the spec allows the full unsigned width).

**Required:** FR-6. **Fix:** 03-03.

### Gap 4: field moves out of temporaries (ASM-WS2-002, #90 item)

**Current:**
- `mk().a`, `mk().p.a`, `(c ? p1 : p2).a`, `Pair{…}.a`, `pp.dot().a`, `(unsafe mk()).a`, and the
  generic `mk<T>(…).a` are accepted and ASan-clean. About 430 uses in 33 test files pin them.
- The spec text (spec/03 §4, STR-11, STR-12, O4) says E10026.
- (preflight) The rest of the temporary is released exactly once, but at scope or function exit, not
  at the end of its statement; in a loop, it is released when the next iteration refills its slot.
  Only `return mk().a` releases at its statement.
- (preflight) `[mk(1)][0].a` is accepted, while `mka()[0].a` is E10026.

**Required:** FR-7. The spec is amended to admit them (AR-20); the late release is a known limitation
(AR-29, #157). **Fix:** 03-04.

### Gap 5: `embed` (ASM-WS1-003, #89 item)

**Current:**
- **Module `const`:** E10224 (constant folder; it runs before sema's `embed` arm,
  `sema/items.rs:154-157`).
- **Local `let`, local `const`, module `let`:** E10213 (sema).
- **(preflight) An array extent:** E10224 only.
- **(preflight) A `case` label:** E10224 + E10213.
- **(preflight) An enum member value** (`enum E : u32 { A = len(embed("x.bin")), B }`): E10224 only.
- **Spec and docs:** chapter 13 reads "stable (v1.0)"; E10214 is excluded; the known limitations are
  silent.
- **(preflight) Conflicting definitions:** spec/04 §16 (`:376-379`) and spec/13 §1 disagree on
  whether a local `const` and a module-level `let` are constant contexts. Owner ruling R-6
  (2026-10-24) followed spec/04.

**Required:** FR-8. **Fix:** 03-05.

## Dependencies

- **Internal:** the parser's type limit (Phase 1) bounds Phase 2's containment walk. Phases 2–5 share
  no code dependency, and the phase order is by severity (99).
- **External:** the Windows test host (`ssh winbox`, desktop session) for the AR-7 Windows run, with
  its w64devkit GCC.

## Risks and Concerns

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| A later stage needs more stack per level than measured | Med | High | Measure per construct at the limit before wiring; the 4x margin is proven by a unit test at a quarter of the stack (03-01) |
| A missed counting point in the parser | Med | High | The height bound covers every built node; per-construct boundary pins (07) |
| The radix change alters emitted C | Low | Med | The emission-integrity base/head corpus diff must be empty (03-03) |
| A cap rejects a legitimate finite instantiation | Low | Med | Caps set from measurement; depth 96 covers every writable type; ST-23 and ST-62 (03-02) |
| The borrow-predicate memo changes an answer | Low | High | The memo is keyed by (type, depth); an implementation pin compares answers; the emission diff is empty |
| A pending-default flush fires before its literal is typed | Med | Med | Per-full-expression scope; guard cases ST-31, ST-32, ST-65..ST-67 (03-03) |
| A hidden caller of `ExprKind::Int` outside the compiler crate | Low | Low | The workspace is one crate; `make check` compiles the unit tests too |
