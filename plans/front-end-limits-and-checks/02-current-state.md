# Current State: Front-end limits and checks

> **Document**: 02-current-state.md
> **Parent**: [Index](00-index.md)

All observations at HEAD dd51e13e (debug and release `clc`, 8 MB main stack, SDK container),
from the plan's own probes and the coverage hunt ([register](00-ambiguity-register.md) §Coverage
Map).

## Existing Implementation

### Pipeline and routes

| Route | Entry | Parse | Later stages |
|---|---|---|---|
| `clc` | `compiler/src/main.rs` → `driver::run` (`driver.rs:147-260`) | `analysis::parse_inner` | sema, own, ir, codegen; `--parse-only` returns after parsing (`driver.rs:216-219`) |
| `clorraine build/run/emit` | `clorraine_main.rs` → `clorraine/build.rs:81` (`crate::driver::run` in process) | same | same |
| `clorraine --doc` | `clorraine/docgen.rs:56` → `analysis::parse` | same | none |
| `clorraine-lsp` | `lsp_main.rs` → `lsp/server.rs:53-75` (handler on the main thread; reader on a spawned thread, `:59`) | `parse_partial` (`server.rs:377`, keeps trees with errors, `analysis.rs:186,208-215`); workspace index (`lsp/workspace.rs:280`) | `analyze` on publish (`server.rs:414`); recursive AST walks in `lsp/symbols.rs:245,349`, `lsp/source_references.rs:138-209` |

No code sets a thread stack size, handles panics (`catch_unwind`, `set_hook`), or limits nesting;
the only depth counter in the parser is `angle_depth` (`>>` splitting). The LSP JSON reader caps
JSON nesting at 128 (`lsp/json.rs:209`).

### Relevant files

| File | Purpose | Changes needed |
|---|---|---|
| `compiler/src/parse/{mod,expr,stmt,types}.rs` | recursive-descent parser; template-placeholder sub-parser (`parse/expr.rs:562-573`) | depth counter, E20009, truncation (03-01) |
| `compiler/src/analysis.rs` | `parse`, `parse_partial`, `parse_inner`, `analyze_with` | depth report on every parse entry (03-01) |
| `compiler/src/driver.rs`, `compiler/src/clorraine/`, `compiler/src/lsp/server.rs` | entry points | large-stack thread (03-01) |
| `compiler/src/token.rs:212`, `compiler/src/lex/`, `compiler/src/ast/expr.rs:19` | `Token::Int(u64)`, `ExprKind::Int(u64)` — no radix | radix on the literal (03-03) |
| `compiler/src/sema/expr.rs:684-708` (`check_int`), `sema/ops.rs:30-75,120-280`, `sema/expr.rs:1157-1160` (`check_cast`) | literal typing; operand adaptation; casts | default-`i32` fit check (03-03) |
| `compiler/src/sema/call.rs:775-800,957-970,1290-1335` | `is_recursive_instantiation`, inferred path only | explicit containment check (03-02) |
| `compiler/src/own/generics.rs:33,74,136-157,187-222,764-870`; `compiler/src/own.rs:532-577`; `compiler/src/ir/mono.rs:690-711` | instantiation collectors and records | caps and E10305 (03-02) |
| `compiler/src/sema/expr.rs:1734-1750`; `compiler/src/consts/mod.rs:684-686,715` | `embed` → E10213 / E10224 | E90006 in constant contexts (03-05) |
| `compiler/src/own/expr.rs:60-100,636-700`; `own/place.rs:520-570`; `own/lower.rs:6050-6100`; `own/call_check.rs:2225-2260` | partial-move rules; temporary field moves | no change expected; pin (03-04) |
| `spec/14-diagnostics.md`, `spec/README.md`, `spec/01-lexical.md`, `spec/03-ownership.md`, `spec/07-structs.md`, `spec/13-data-inclusion.md`, `spec/16-borrow-rules.md`, `spec/04-expressions.md`, `spec/decisions.md` | frozen spec | rulings AR-2, AR-5/18, AR-20 |
| `compiler/tests/compile_fail_spec_test.rs:22-52`; `spec/check.sh:164-180` | asserted codes; every live code needs a golden | E20009, E90006 entries and goldens |
| `compiler/tests/def_strict_build_integrity_{spec,impl}_test.rs:259-400` | `embed` assertions | amended per AR-21 |

## Gaps Identified

### Gap 1: nesting depth (ASM-WS1-004, #62)
**Current:** stack overflow (rc 134) — full pipeline, release: 800 nested calls, a 1,300-term
`+` chain, 4,000 parentheses, 1,500 blocks, a 4,500-arm `else if`; debug: about 300 nested calls.
`--parse-only` overflows in the parser itself: release at 4,000 parentheses, 10,000 `raw` type
tokens, 50,000 `else if` arms, 20,000-deep `W<…>`; debug at 1,500 parentheses. `clorraine --doc`
(debug) at 1,500 parentheses, all parser frames. Parentheses leave no AST node, so the tree depth
of a 4,000-paren expression is 1. Dropping a deep `Box<Expr>` / `ElseBranch::If(Box<IfStmt>)` tree
recurses too. A written `W<W<…>>` type is super-linear: depth 100 0.16 s, 200 1.6 s, 300 8 s, 500
over 60 s (in `collect_struct_instances`/`record_struct_type`). vbcc rejects emitted C nested deeper
than 128 blocks (a 3,000-arm `else if`); host GCC and m68k GCC accept it.
**Required:** FR-1..FR-4. **Fix:** 03-01.

### Gap 2: polymorphic recursion (ASM-WS1-005, #63)
**Current:** hangs (rc 124): `g<W<T>>` and `g<T[1]>` inside `g<T>` (explicit path skips
`is_recursive_instantiation` by design, DEF-397); `struct L<T> { v: T; next: raw L<W<T>>; }` used
as `L<i32>` (sema exempts `raw` at `sema/items.rs:52-56`; `collect_struct_instances` follows it,
`own/generics.rs:145,204`); mutual recursion, explicit and inferred (`collect_ir_instances`,
`own/generics.rs:806,849`). `Ty` is an unshared tree, so a doubling `P<T,T>` reaches 2^32 leaves
at depth 32; instance dedup is a linear scan (`ir/mono.rs:690-711`). The collectors take no
`Diagnostics` (`own/generics.rs:74,764`).
**Required:** FR-5. **Fix:** 03-02.

### Gap 3: unannotated decimal literals (ASM-WS1-001, #73)
**Current:** `let a = 2147483648;` prints `-2147483648`; `let c = 4294967296;` emits C that fails
to compile; `const C = 3000000000;` (local, untyped) and `$"{3000000000}"` print `-1294967296`;
`let a = -2147483649;` prints `2147483647`. Already E10202: annotated contexts,
`2147483648 - 1`, array elements, `id(3000000000)`. Must stay accepted: `-2147483648`,
`u + 4000000000` (spec/02-types.md:300, adaptation in `sema/ops.rs:217-245`), `u32(2166136261)`
(`stdlib/std.iff.clo:324`; `check_cast` types its operand without context, `sema/expr.rs:1159`),
`0xFFFFFFFF` (prints `-1`, spec allows the full unsigned width).
**Required:** FR-6. **Fix:** 03-03.

### Gap 4: field moves out of temporaries (ASM-WS2-002, #90 item)
**Current:** accepted and ASan-clean: `mk().a`, `mk().p.a`, `(c ? p1 : p2).a`, `Pair{…}.a`,
`pp.dot().a`, the generic `mk<T>(…).a`; about 430 uses in 33 test files pin them. The spec text
(spec/03 §4, STR-11, O4) says E10026.
**Required:** FR-7 — the spec is amended to admit them (AR-20). **Fix:** 03-04.

### Gap 5: `embed` (ASM-WS1-003, #89 item)
**Current:** module `const` → E10224 (constant folder); local `let`, local `const`, module `let`
→ E10213 (sema); chapter 13 reads "stable (v1.0)"; E10214 is excluded; known limitations silent.
**Required:** FR-8. **Fix:** 03-05.

## Dependencies

- Internal: the five fixes are independent; phase order is by severity (99).
- External: the Windows test host (`ssh winbox`, desktop session) for the AR-7 Windows run.

## Risks and Concerns

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| A later stage needs more stack per level than measured | Med | High | measure per stage on debug, 4x margin, ST cases at 1,000 of every construct (AR-12) |
| The radix change alters emitted C | Low | Med | emission-integrity base/head corpus diff must be empty (03-03) |
| A cap rejects a legitimate finite instantiation | Low | Med | cap set from measurement; ST case for a 30-level finite chain (03-02) |
| The admitted temporary field move releases the remainder late | Med | Med | ST cases pin the release at statement end; red phase decides whether code changes (03-04) |
| Hidden callers of `ExprKind::Int` outside the compiler crate | Low | Low | the workspace is one crate; `cargo check` finds every site |
