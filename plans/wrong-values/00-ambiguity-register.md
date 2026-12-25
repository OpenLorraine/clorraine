# Ambiguity Register: Wrong values and memory errors (T-15.1)

> **Status**: ✅ GATE PASSED (2026-12-25); AR-34 is a named deferral
> **Mode**: auto-design (technical decisions delegated by the owner on 2026-12-24), strict scope
> **CodeOps Artifact Schema**: 1

| # | Category | Question | Decision | Authority | Status |
|---|---|---|---|---|---|
| AR-01 | Scope | How is T-15 split, and in which order | Four plans: wrong values and memory errors; generic code per instance; valid programs that do not build; references that outlive their value. All before the speed batch. No release is due | Owner, 2026-12-24 | ✅ Resolved |
| AR-02 | Scope | What this plan starts with | The generator of random programs becomes a permanent gate; then the regressions since v1.5.0 (#371, #372, #421, #422); then evaluation order (#420); then the other issues | Owner, 2026-12-24 | ✅ Resolved |
| AR-03 | Behavior | Two enums, or an enum and a struct, of one name in two modules (#148) | Rejected with `E11101`, as two structs are. #148 stays open for real support of both, for enums and structs together, as a plan of its own | Owner, 2026-12-24 | ✅ Resolved |
| AR-04 | Behavior (language) | A lambda that is called where an initializer writes it and reads a later binding of its module (#377) | Such a lambda counts as reading what its body reads, so that binding is initialized first. A lambda that is only stored orders nothing within its module. `spec/10-modules.md` section 6 gets one sentence | Owner, 2026-12-24 | ✅ Resolved |
| AR-05 | Testing (spec tests) | The two entries of `KNOWN_DEVIATIONS` in `cleanup_shapes_runtime_spec_test.rs` (#312, #331) | Both are removed: the programs print what the specification says | Owner, 2026-12-24 | ✅ Resolved |
| AR-06 | Authority | Technical design choices while planning and executing | Delegated and recorded here; language rules, scope and changes to specification tests stay with the owner | Owner, 2026-12-24 | ✅ Resolved |
| AR-07 | Behavior | A fixed array of duplicable elements passed to a function (#123): a copy, as spec 03 §2, 06 §2 and 16 say, or the caller's storage, as today and as seven specification tests expect | A copy. The callee's writes never reach the caller, in every mode. The seven tests are corrected: they pass a slice where they mean the caller's array, or expect the unchanged values. Existing code that fills the caller's array this way passes a slice (a **Breaking** change) | Owner, 2026-12-25 | ✅ Resolved |
| AR-08 | Non-functional | When the copy of AR-07 may be left out | By a rule on the function alone: it only reads the parameter's elements and writes no memory but its own locals. No analysis of its callers | Owner, 2026-12-25 | ✅ Resolved |
| AR-09 | Behavior (language) | A function changes its array parameter and returns a view of it | `E10030`, as for a view of any local array. A function that does not change the parameter may return a view of it and gets the caller's storage | Owner, 2026-12-25 | ✅ Resolved |
| AR-10 | Behavior (language) | The meaning of `\xHH` above `\x7F` in a string literal (#347) | The single byte. `spec/01-lexical.md` gets one sentence beside LEX-3 | Owner, 2026-12-25 | ✅ Resolved |
| AR-11 | Behavior | A handle and a struct or enum of one name in two modules | `E11101` as in AR-03 | Owner, 2026-12-25 | ✅ Resolved |
| AR-12 | Scope | Three older defects found while planning: operands of a loop condition in the wrong order; a module array read too late in a literal; a double free when a callee reaches the destination of `*p = f()` through a global raw pointer | Part of this plan | Owner, 2026-12-25 | ✅ Resolved |
| AR-13 | Testing (spec tests) | Specification tests that keep a record of what these changes touch | `offered.txt`, `refused.rs` and `should_fail_the_c_build_when_an_enum_member_is_missing_from_the_emitted_enum` follow the change; no check gets weaker | Owner, 2026-12-25 | ✅ Resolved |
| AR-14 | UX | The text of `E11101` for two types of one name in two modules | The registered first line stays. The help names the other module and says to rename one of them. When one declaration is the library's, the report stands at the user's. The changelog marks it **Breaking** | AI | ✅ Resolved |
| AR-15 | UX | Whether the compiler tells a user to pass a slice | `W10001` and `E10024` keep the texts of `spec/14`. The changelog, the C guide and the ownership page say it, each with one example | AI | ✅ Resolved |
| AR-16 | Testing | What proves the phases the generator cannot reach | Every phase has specification tests. The generator proves phases 2 and 3; phases 4 to 6 add a family each for what a model can predict (raw stores and captures, arrays passed to functions, division). Names, initialization order and texts are proven by specification tests only | AI | ✅ Resolved |
| AR-17 | Behavior | A lambda in an initializer that is passed to a function, or created inside a called lambda | Orders nothing, as MOD-22 says of called function bodies. A limitation row names it. Counting it would reject `let h = apply((n) => n + h);` as a cycle | AI, inside AR-04 | ✅ Resolved |
| AR-18 | Testing | Which compiler the generator runs, and what may fail | Values, memory and the strict C build with a release `clc`; nothing may fail. A smaller run with the debug `clc` may stop only with `nested effect` (#374, #416, plan T-15.3); every other stop fails. A comparison of a value with itself (#221) and a template inside a template (`E90005`) are not generated | AI | ✅ Resolved |
| AR-19 | Testing | The program that specifies the late array read | `Z { z: g, n: bump() }` with a module array `g` that `bump` changes: under AR-07 a local array lent to the callee can no longer change | AI | ✅ Resolved |
| AR-20 | Edge case | A `volatile` value as the fill of an array | Read once, before the elements are stored (spec 04 §3). Specified in phase 3 | AI | ✅ Resolved |
| AR-21 | Integration | How the gate selects the generator | A target of its own, `make fuzz-model`. It is run by hand until phase 3 is green, then `make check` runs it, and the selector learns only the paths of the tool itself, since every compiler path selects `check` | AI | ✅ Resolved |
| AR-22 | Technical | The generator beside the present fuzzer | `tools/fuzz/model.py`, a subcommand of `fuzz.py`. Choices come from the same SHA-256 function, so a seed gives one program on every Python. It uses the runner's strict flags and sanitizers, runs a few packs on m68k when the toolchain is there, and reports the shortest failing function. The number of packs in `make check` is set from a measured run and stays under two minutes | AI | ✅ Resolved |
| AR-23 | Technical | The C of a string literal that holds `\0` | One helper with a pointer and a length, used only for such literals; every other literal keeps `cl_str("…")`, so no other program's C changes | AI | ✅ Resolved |
| AR-24 | Technical (verifier) | A store through a pointer that saves the old value again after the call | The first save is stale from then on: releasing it is a violation, and so is a plan that does not save again when the call may reach the storage. A seeded defect for each. Before the fixes of #392 | AI | ✅ Resolved |
| AR-25 | Testing | Views and pointers into an array copy that is gone | The sanitizer legs run with `detect_stack_use_after_return=1`, with a probe that shows it is active | AI | ✅ Resolved |
| AR-26 | Non-functional | Compile time | `make bench-compile` before phase 2, after phase 5 and at the end. More than 3% on the real programs stops the phase for a cause | AI | ✅ Resolved |
| AR-27 | Non-functional | The cost of array copies | Measured once with a small program: instructions, code size with GCC and vbcc, freestanding, and stack of a call chain on 4 KB. The numbers go into the findings and the limitation page | AI | ✅ Resolved |
| AR-28 | Technical | One rule for skipped operands, or targeted fixes | Targeted fixes. The one rule was built: it changed 43 comparison jobs, broke 50 pinned tests and left 21 of 1,271 generic cases wrong; the fixes change none | AI | ✅ Resolved |
| AR-29 | Technical | One rule for the order of literals, or targeted fixes | The one rule: in an eager position each operand with an effect settles before the next is lowered. It deletes four lists of shapes and brought 411 wrong results in 8,000 functions to 0; every miss came from a shape no list named | AI | ✅ Resolved |
| AR-30 | Technical | Use of the prototypes | A reference, on the local branch `wrong-values-prototype`. Each task writes its tests first and takes only what they need. The caller analysis in it is not used (AR-08) | AI | ✅ Resolved |
| AR-31 | Architecture | Files over the size signal that the plan touches | Kept whole here: each gets a few lines in a function it already has. New code goes into new files | AI | ✅ Resolved |
| AR-33 | Testing (spec tests) | An eighth specification test expects the callee to write the caller's array: `should_context_type_a_literal_at_a_generic_concrete_parameter` in `checker_conformance_spec_test.rs` | Corrected like the seven of AR-07; what it is about, the type of a literal, stays checked | Owner, 2026-12-25 | ✅ Resolved |
| AR-34 | Language | `for (borrow row in outer) { row = [mk().v]; }`: accepted today, and the value of each round leaks (#424); found by the option of AR-25 | Proposed: rejected with `E10030`, as the same store without the literal is; one specification test changes (`should_keep_a_view_array_element_alias_memory_clean`). The owner decides before task 3.1.1 | Owner | ⏸ Deferred |
| AR-32 | Testing | Verify commands | Per task the named suites and `make fuzz-model`; per phase `make gate BASE=<phase start>`; at the end `make bench-compare`, `make asan`, `make verify` | AI, from `AGENTS.md` | ✅ Resolved |

## Coverage Map

> **Coverage**: 4/4 clusters · 12/12 categories · 32 candidates · 4 residual limits · Effort: high/xhigh→unavailable · Independence: uniform-effort
> **Freshness**: Coverage as of 2026-12-25; artifacts: discovery brief, prototypes and their reports, spec 01, 03–06, 08, 10, 14, 16, 17, `compiler/{ir,front,cbackend}` at `91a4bda2`, `tools/{fuzz,gate}`

| Cluster | Area | Examined | Not examined / limit | Candidates | Notes / limit | Confidence |
|---|---|---|---|---|---|---|
| C1 Product and scope | scope, texts, guides | brief, limitation pages, changelog, spec, examples | issue texts; the course, which is another repository | 8 | AR-09 to AR-12, AR-14 to AR-16 | high |
| C2 Behavior and edges | loops, initializers, lambdas, arrays, volatile | prototypes, lowering, spec | hook trampolines | 8 | AR-08, AR-09, AR-11, AR-17 to AR-20 | high |
| C3 Technical and data | generator, gate, boundary lists, strings | tools, tests, `clc-ir` | running time of the gate | 8 | AR-12, AR-13, AR-16, AR-18, AR-21 to AR-24 | high |
| C4 Risk and stakeholders | memory safety, cost, users | patches, verifier, benchmarks | nothing was run | 8 | AR-08, AR-09, AR-16, AR-24 to AR-27 | high |

**Source note:** the 32 candidates were merged by root cause. The lead ran the disputed programs: a write through a slice of the parameter and a write in a function that returns a view both reached the caller in the prototype, which led to AR-08 and AR-09. LorraineOS has no Clorraine source yet.

## Resolution notes

- **AR-08.** Rejected by the owner: an analysis of all callers, which copies less often. It had two holes in the prototype and is the larger machine. Strongest counterargument: a drawing function with a table parameter pays about 275 instructions for each 1 KB call; passing a slice avoids it.
- **AR-28.** Strongest counterargument: one rule is easier to reason about. It can follow as a cleanup of its own when the consumer decides the form of an owned conditional in one place.
- **AR-29.** Cost: 41 of 2,331 comparison jobs change, all in five fixtures of `typed_c_emission/`; m68k code of 20 literal-heavy programs is 72 bytes smaller of 2.3 MB.
