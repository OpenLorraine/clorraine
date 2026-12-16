# Findings: single drop authority (G2)

> **Parent**: [Index](00-index.md)
> **CodeOps Artifact Schema**: 1

Review rulings, comparison evidence, baselines and issue dispositions recorded
during execution.

## Review findings

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | pre-1 (#306) | MAJOR | codegen/function.rs Adopt | fixed |
| RV-002 | pre-1 (#306) | MINOR | verification | fixed |
| SA-001 | pre-1 (#306) | MAJOR | own/lower.rs conditional lend | deferred |
| RV-003 | 2 | MINOR | ir/origins.rs operand capture comment | fixed |
| RV-004 | 2 | MINOR | ir/origins.rs field docs | fixed |
| RV-005 | 2 | MINOR | concrete_instances_impl_test.rs | fixed |
| RV-006 | 2 | MINOR | known-limitations #308 | fixed |
| RV-007 | 2 | MINOR | ir/origins.rs captures, borrow aliases, defer ranges | deferred |

SA-001 is the conditional part of #306 (emission audit P1 and recheck R1/R2),
deferred to task 4.2.9 under AR-02. The audit's P2 is pre-existing and outside
G2 (#307).

## Phase 1 — target and compiler baselines

### File-size check

`codeops_file_size.py changed --baseline 8ae2bc0c`: three source/test files
assessed. `tools/perf/tests/test_vbcc.py` (410) keep-whole, recorded.
`tools/perf/bench.py` (930) and `tools/perf/tests/test_bench.py` (665): the
judge proposed the splits already listed in 02 (bench.py → `harness_base.py`
+ `compare.py` with re-exports; test_bench.py → `perf_documents.py` +
`test_compare.py`); both stay **deferred** under AR-09, outside this migration.

### Review

Correctness review of the phase diff (`git diff e274d5bc..HEAD`): no
findings. Confirmed the integer bound, the invalid-value and identity paths,
unchanged GCC/instruction gates and `toolchain()`, the `compile_time.py` /
`flag_audit.py` / Makefile / `bench-base.sh` consumers, the vc flags against
`bench-shape.sh`, ST-01 red at `e274d5bc` and unchanged since `0d1abe87`, and
the evidence against `build/perf/g2/*.json`. Tools-only diff: no memory-safety
or emission auditor (no compiler change).

### Gate

`make gate BASE=8ae2bc0c…` (phase baseline tree): `check`, `ubsan` — all
selected legs passed. Known limitations: unchanged (tooling only).

### Target guard (ST-01, 03-04)

- Harness: `014ab8a1` (vbcc guard). Compiler: plan baseline `e274d5bc`
  (debug `clc` sha256 `1813171409661f9f…`, built by `make bench-base`).
- `toolchain.vbcc`: `vc=f44dd4fa…f074 vbccm68k=07b3ee8c…de37
  vasmm68k_mot=1d0ef0c2…c67a vlink=880f3301…da05 aos68k=c7232326…c5cf`.
- `flags.vbcc_release`: `+/opt/amiga/bin/aos68k -c99 -O2 -cpu=68000
  -I/opt/amiga/m68k-amigaos/ndk-include -lamiga -lmieee`.
- Commands: `make bench-base COMMIT=e274d5bc`, `make bench`,
  `make bench-compare` → `compare: passed` (same compiler both sides, all
  deltas +0.0%). Documents kept as `build/perf/g2/target-{base,head}.json`;
  the earlier `build/perf/{base,head}.json`, `base-clc` and
  `compile-head.json` are preserved under `build/perf/pre-g2/`.
- Failure paths: comparing the pre-guard documents
  (`build/perf/pre-g2/{base,head}.json`) exits 2 with
  `toolchain.vbcc is missing or unknown; regenerate both documents …`.
  A failing `vc` build raises through `run_command` (covered by the existing
  harness tests); every invalid or absent per-fixture value is covered by
  ST-01.

| Program | Net instructions | GCC release `.text` | vbcc linked `.text` |
|---|---:|---:|---:|
| container | 64,825 | 7,188 | 85,048 |
| local-table | 2,828 | 7,700 | 85,712 |
| lookup | 8,684 | 23,016 | 99,980 |
| matrix | 9,278 | 6,724 | 87,960 |
| moves | 44,543 | 6,812 | 84,192 |
| sieve | 1,040,000 | 6,944 | 92,044 |
| strings | 995,912 | 7,104 | 84,076 |
| text-scan | 375,406 | 7,284 | 84,776 |

### Compiler cost (03-04, ST-13)

- Release `clc` built in the SDK at `014ab8a1` (compiler sources identical to
  `e274d5bc`): sha256 `70aac29fc3e990cf1d8496fc1bd796c1396eae1c9f8adb09850b10f8f33f38fd`.
- `python3 tools/perf/compile_time.py run --clc target/release/clc --label
  g2-compile-base --out build/perf/g2/compile-base.json` (the same workloads
  as `make bench-compile`, saved separately so `compile-head.json` is not
  overwritten). Corpus: 19 compile, 118 compile-fail fixtures exit nonzero as
  expected. No threshold; compare at close-out with `compile_time.py compare`.

| Workload | Median ms | Peak RSS KB | ok/failed |
|---|---:|---:|---|
| benchmark/calibration | 5.2 | 17,360 |  |
| benchmark/container | 10.1 | 17,412 |  |
| benchmark/local-table | 5.7 | 17,360 |  |
| benchmark/lookup | 11.5 | 17,360 |  |
| benchmark/matrix | 7.7 | 17,360 |  |
| benchmark/moves | 7.3 | 17,360 |  |
| benchmark/sieve | 11.9 | 17,360 |  |
| benchmark/strings | 6.5 | 17,360 |  |
| benchmark/text-scan | 7.5 | 17,360 |  |
| corpus | 490.3 | 17,420 | 19/118 |
| generated/calls-4000 | 181.7 | 29,916 |  |
| generated/deep-chain-5000 | 217.3 | 37,020 |  |
| generated/deep-chain-reversed-5000 | 214.0 | 37,208 |  |
| generated/deep-diamond-20 | 7.2 | 18,156 |  |
| generated/deep-ring-5000 | 252.5 | 51,392 |  |
| generated/deep-tree-2 | 4.7 | 18,156 |  |
| generated/deep-wrapped-64 | 638.7 | 18,156 |  |
| generated/functions-1000 | 56.7 | 18,156 |  |
| generated/functions-2000 | 110.3 | 28,036 |  |
| generated/functions-4000 | 213.3 | 47,612 |  |
| generated/functions-8000 | 428.9 | 87,296 |  |
| generated/locals-4000 | 340.6 | 31,572 |  |
| generated/mixed-4000 | 654.9 | 68,692 |  |
| generated/statements-4000 | 69.7 | 20,388 |  |
| real/boing | 26.2 | 17,360 |  |
| real/exec-demo | 32.4 | 17,364 |  |
| real/gui | 30.3 | 17,368 |  |
| real/imageviewer | 67.1 | 17,368 |  |
| real/services | 13.1 | 17,368 |  |
| real/workbench | 30.0 | 17,368 |  |

- Wrapper workload (generator below; 512 wrappers alternating a `String` and an
  `i32` field, each passed 64 times through `pass<T>(take v: T)`): source
  sha256 `ef9a76667a1aba5d2e77afe205e641ce8abee7195bda793552790e59d5d55e9f`,
  host profile, output `build/perf/g2/wrappers.c` (sha256 `ce97621b…a6c`),
  program exit 0. Five runs with `compile_time.compile_record`: median
  2,695.9 ms (min 2,659.5, max 2,774.1), CPU median 2,693.5 ms, peak RSS
  258,052 KB, exit codes `[0]`. Document: `build/perf/g2/wrappers-base.json`.
  Command (SDK, repository root): `python3 g2cost.py target/release/clc
  build/perf/g2/wrappers-base.json`.

- Warm `cargo test --workspace` in the SDK (`cargo test --workspace --no-run`
  first, then timed with `date +%s.%N` around `cargo test --workspace
  --quiet`, no other intensive job running): 712.5 s wall, 196 test
  binaries, 5,758 passed, 0 failed, 4 ignored.

<details><summary>Wrapper workload generator (g2cost.py)</summary>

```python
"""Compiler-cost workload for the G2 baseline and close-out.

Generates 512 distinct wrapper structs, alternating one `String` field and one
`i32` field. Each wrapper passes through the same `take` generic 64 times in a
row and its runner returns an integer. The program compiles to C on the host
profile; five timed runs per compiler use `compile_time.compile_record`.

Usage (inside the SDK container, from the repository root):
    python3 g2cost.py <clc> <out.json>
"""
import hashlib
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path.cwd()
sys.path.insert(0, str(ROOT / "tools" / "perf"))
import compile_time  # noqa: E402

WRAPPERS = 512
TRANSFERS = 64
RUNS = 5


def generate() -> str:
    """Return the deterministic workload source."""
    lines = [
        "module bench.g2wrappers;",
        "import { String, stringOf } from std.text;",
        "func pass<T>(take v: T): T { return v; }",
    ]
    for index in range(WRAPPERS):
        if index % 2 == 0:
            lines.append(f"struct W{index} {{ s: String; }}")
        else:
            lines.append(f"struct W{index} {{ n: i32; }}")
    for index in range(WRAPPERS):
        lines.append(f"func run{index}(): i32 {{")
        if index % 2 == 0:
            lines.append(f'    let w = W{index} {{ s: stringOf("x") }};')
        else:
            lines.append(f"    let w = W{index} {{ n: 1 }};")
        for _ in range(TRANSFERS):
            lines.append(f"    w = pass<W{index}>(w);")
        lines.append("    return i32(len(w.s));" if index % 2 == 0 else "    return w.n;")
        lines.append("}")
    lines.append("func main(): i32 {")
    lines.append("    let total: i32 = 0;")
    for index in range(WRAPPERS):
        lines.append(f"    total = total + run{index}();")
    lines.append(f"    return total - {WRAPPERS};")
    lines.append("}")
    return "\n".join(lines) + "\n"


def main() -> int:
    clc = Path(sys.argv[1]).resolve()
    out = Path(sys.argv[2])
    work = ROOT / "build" / "perf" / "g2"
    work.mkdir(parents=True, exist_ok=True)
    source = work / "wrappers.clo"
    text = generate()
    source.write_text(text, encoding="utf-8")
    emitted = work / "wrappers.c"
    record = compile_time.compile_record(clc, "host", source, emitted, RUNS)
    compile_time.require_success("wrappers", record)
    binary = work / "wrappers"
    subprocess.run(["cc", "-std=c99", "-O0", "-o", str(binary), str(emitted)], check=True, timeout=600)
    run = subprocess.run([str(binary)], timeout=60)
    document = {
        "generator": "g2cost.py (wrappers 512, transfers 64, runs 5)",
        "source_sha256": hashlib.sha256(text.encode()).hexdigest(),
        "clc_sha256": hashlib.sha256(clc.read_bytes()).hexdigest(),
        "profile": "host",
        "emitted_c_sha256": hashlib.sha256(emitted.read_bytes()).hexdigest(),
        "program_exit": run.returncode,
        "record": record,
    }
    out.write_text(json.dumps(document, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps({k: v for k, v in document.items() if k != "record"}, sort_keys=True))
    print({k: record[k] for k in record if k not in ("path",)})
    return 0 if run.returncode == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
```

</details>

## Phase 2 — shared concrete instances

- Spec: `concrete_instances_spec_test.rs` (16), red with only E0432 in debug
  and release; green after `e5862de3`. Impl: `concrete_instances_impl_test.rs`
  (13). Front-end unit tests 483 OK; boundary audit 10 OK.
- `make emission-diff BASE=e274d5bc` with preparation in the driver: 2133
  jobs identical, 0 panics.
- File size: `ir/concrete.rs` restructured into the planned `ir/concrete/`
  modules (542 + 159 + 400 lines, `f3df08d4`); `own.rs`, `own/call.rs`,
  `own/lower.rs` keep their deferred rows (02, AR-09);
  `concrete_instances_spec_test.rs` is a spec suite (no task).
- Correctness review: no blocking findings. RV-003..006 fixed (call-origin
  comment, origin field docs, three strengthened impl assertions, known
  limitation for #308). RV-007 deferred to phase 5: capture bindings,
  `borrow` element aliases and defer ranges have no origin record yet.
- Memory-safety audit: no ownership behavior change; 712 base/head jobs
  byte-identical with helpers off and on; ASan clean except the tracked #115
  short-circuit leak (pre-existing).
- Emission-integrity audit: 22,120 base/head jobs (4,910 extracted test
  programs on all four profiles, 600 fuzz seeds on all four, probes)
  byte-identical, 0 preparation panics. Debug compile CPU unchanged
  (ratio 0.98–1.05); peak RSS +13% (512-wrapper workload, 264 → 297 MB)
  to +42% (2,047 instances with 1,024 lambda specializations), from the
  concrete slot types kept per instance. Recorded for the phase 7 cost
  comparison (no threshold).
- Pre-existing, filed: #309 (a by-value element loop in a generic body
  double-frees at an owning instance; E10040 not checked per instance) and
  #310 (a same-named function in an earlier module hides a generic
  instance; no E11101, undefined C symbol). Both reproduced on `e274d5bc`.
- `make gate BASE=10598ac8…` (phase 2 tree): `check`, `ubsan`, `asan`
  passed (after rebuilding `clc` inside the SDK container; a host build in
  the shared `target/` had linked `clorraine` against the host glibc). The
  later comment, test and limitation edits: `concrete_instances_{spec,impl}`
  and `docs_guide_spec_test` re-run in the container, green.
- Pre-existing #308 (filed): a nested element loop in a generic body at a
  non-iterable instance; base emitted invalid C, head stops with an internal
  error in the preparation step. Documented in both limitation pages.

## Phase 3 file-size check

| File | Lines | Verdict |
|---|---|---|
| `compiler/front/src/own.rs` | 2,645 | Deferred at planning (02 row, AR-09) |
| `compiler/front/src/own/sequencing.rs` | 923 | Judge: split the AST walker into `ast/walk.rs`. Outside phase 3's strict scope; deferred under AR-09 to #311 |
| `compiler/tests/concrete_actions_spec_test.rs` | 1,850 | Keep whole (recorded): one oracle, the only seam would export the copied plan model |
| `compiler/tests/concrete_actions_impl_test.rs` | 446 | Keep whole (recorded): one planner concern, small shared harness |

## Phase 3 gate: untyped declaration slots

The first phase 3 gate (`make check`) failed in
`b1_g0_completion_spec_test` (two tests): `let q = Color.green;` with an
imported enum is typed unknown by sema, and the planner rejected the store as
an unresolved obligation (driver ICE). The pre-gate sweep compiled single-module
programs only, so it missed the shape.

Rule (auto-design): a store, move, emptying, discard, materialization or
result-continuation decision on a slot whose **recorded** type is already
unknown, with no type parameter on either side, is a typing gap and plans
`NoWork`, as the printer's `needs_drop(unknown) == false` does. Explicit
releases (`Drop`, `ReleaseTemp`, return releases) of an unknown type, and any
unknown produced by substitution, stay planning errors (ST-10 unchanged).
Pinned by `should_plan_no_work_for_a_store_the_declaration_left_untyped`
(red without the rule). A `cargo test --workspace --no-fail-fast` run in the
container checks for any other valid-program planning error.

## Phase 3 correctness review (d571c906)

Verdict: blocked (1 critical, 4 major, 3 minor). Dispositions:

| ID | Finding | Disposition |
|---|---|---|
| RV-001 🔴 | Imported enum member (typed unknown by sema) made the planner ICE | Fixed: `Planner::decide` exempts recorded-unknown slots with no type-parameter origin; explicit releases stay strict. Contract amended in 03-02. Tests: untyped store plans; a member of `T` with an unknown type still fails |
| RV-002 🟠 | Owned conditionals planned release-first with both arms cleared | Fixed: `ConditionalPlan`/`ArmPlan`/`ArmEntry` per arm (restore, address-matched restore, transfer), `consumed_range`; save form at the site; carriers and returns clear per arm |
| RV-003 🟠 | Fixed-array conditional not saved; self-read store lacked the address comparison | Fixed: save form for owned conditionals; `CompareAddresses` before `ReleaseSaved` |
| RV-004 🟠 | #183 replacement planned without release; store-form literals not staged; pointer store of such a literal | Fixed: owned replacement always releases (03-02 #183 rule; the printer's `emits_drop` gap is corrected in 4.2.5); `literal_needs_stores` port with staging; pointer form Stage/Release/Store/Clear(save) |
| RV-005 🟠 | ST-04 rows and the ST-05 initializer row missing | ST-04 rows: independent spec author writes `concrete_actions_stores_spec_test.rs`. ST-05 initializer rows and the full initializer plan move to new task 4.2.10 (auto-design: built against the instrumented printer events); 3.2.7 narrowed |
| RV-006 🟡 | Helper inventory parity tested on one program | Added a corpus-wide parity test (35 programs × 2 modes, identical) |
| RV-007 🟡 | Missing deleter silently became a built-in | Fixed: planning error; test clears the deleter identities |
| RV-008 🟡 | Materialization treated an unresolved inner type as owning nothing | Fixed: routed through `decide` |

Test integrity: the four review tests that use only the pre-fix interface
fail on the d571c906 planner and pass after the fixes; the per-arm tests use
the new interface. A full `cargo test --workspace --no-fail-fast` in the
container had no planning error; its four failures were the host-built
`target/debug/clorraine` (GLIBC_2.39), not test failures.

### Re-review of 915e6069

RV-001, RV-004, RV-006, RV-007 and RV-008 closed; RV-002 and RV-003 had
remaining arm forms and RV-005 its ST-04 part. Dispositions:

| ID | Finding | Disposition |
|---|---|---|
| N-1 🟠 | Raw-deref arm had no self-alias alternative; `consumed_range` missed owned derefs and intrinsic/template/closure children | Fixed: raw-pointer arms are `RestoreWhenSameAddress`; `consumes_saved` counts owned derefs and walks those children |
| N-2 🟠 | Fixed-array destination: storage arms lacked the run-time comparison | Fixed: every storage arm into a fixed array compares addresses |
| N-3 🟠 | Struct-literal arm emptied only raw-pointee fields | Fixed: every owned field empties its source; conditional fields plan their own arms |
| N-4 🟠 | Address alternative required a nameable saved place | Fixed: gated on the store having a save; an unnameable destination counts any materialized place as a possible consumption |
| N-5 🟠 | Impl test planned a rejected program and pinned a comparison the printer lacks | Fixed: `plan_mutated` asserts no errors; array-literal self-read is `Stage{0}`, `SaveOld{1}`, `Store`, `Clear{Saved(0)}`, `ReleaseSaved{1}` (03-02 amended) |
| N-6 🟡 | Type-parameter origin ignored `EnvField`/`DerefTemp` and several value kinds | Fixed |
| N-7 🟡 | Initializers ignored a missing deleter | Fixed: planning error |
| RV-005 (ST-04) | Store rows missing | `compiler/tests/concrete_actions_stores_spec_test.rs`, 16 tests by an independent author; 3.1.1 reopened until it lands |
| 4.2.3/4.2.10 | Initializer comparison scope and independence | 4.2.3 defers initializer comparison to 4.2.10; 4.2.10 follows the 03-02 rules, events only compare |

The stores suite found one more planner gap and a printer defect: a move
from a projection through a raw local pointer to the destination's own
aggregate (`w.xs = p.xs`, `p: raw Wrap = &w`). The printer releases first and
the moved value is lost (exit 254 instead of 0). The plan now saves, stores,
empties the source, compares addresses and releases the save; the printer
shape is recorded on #129 (comment) and in `docs/known-limitations.md`.
The new impl tests for N-2, N-3 and N-4 fail on the 915e6069 planner.

### Round 2 re-review (7c60e5aa)

All N-findings and the ST-04 residue closed. R3-001: the raw-projection rule
corrected a #129 printer defect that AR-02 did not list. Owner ruling
2026-12-13: approve #129, narrowed. The rule now fires only when the
destination is reachable through a raw binding (address taken in the body,
reached through a raw binding, or a global); `s = clone(p.xs)` with an
unrelated `s` keeps the printer's form (test red on the broad rule). AR-02
row added; emitter correction is task 4.2.11. Phase 4 note: for a raw-deref
arm at equal addresses the plan records restore-and-empty-save while the
printer stores the arm (the same value) and empties the save; the shadow
comparison treats the two event sequences as equivalent.

### #129 narrowing confirmation (b0381543)

(a) and (b) confirmed; the reviewer found two more cases. (c) 🟠: the
pointer-store exception planned a save for a captured raw pointer writing
into lambda-local storage, which the printer correctly releases first, an
unapproved C change. Fixed: a pointer store applies the raw-read rule only
when the pointer names storage outside the frame or frame storage a raw
pointer can reach. (a) 🟡: an address taken through a run-time index
(`&ws[i]`) was not recorded. Fixed: roots are found by walking the base chain;
the direct pointer operand of an element or pointer store does not count as
an escaping address. Both pinned by
`should_follow_raw_reachability_through_indexes_and_lambda_locals` (the index
half fails on b0381543; the lambda half failed before the store-pointer
exclusion).

### Reachability confirmation (68e4d898)

The reviewer confirms both fixes with no remaining findings: a lambda-local
store keeps the printer's release-first form, the same store after
`&xs[k]` escapes into a raw local keeps its old value (approved scope), a
borrowed capture `h.xs[k] = clone(p.xs)` matches the printer, and the
store-pointer exclusion cannot hide an escaping address. Out of scope by
design: a borrowed or captured destination whose address was taken in
another function keeps release-first (AR-02 "every other store keeps its
form"; still covered by the #129 known-limitations row). Phase 3 may close
on the gate and the remaining audits.

Emission audit (interim): `b0381543` corpus diff 2,133 jobs byte-identical,
no panics. Wrapper workload at `7c60e5aa` vs base: CPU +5.9 %, peak RSS
+36.9 % (296.8 MB → 406.2 MB), identical C; no threshold applies (03-04),
the final cost comparison is in phase 7.

## Phase 3 memory-safety audit (68e4d898)

Part 1: 38 emitted probe files byte-identical to base, ASan behavior equal in
both helper modes; pre-existing #110 and #305 leaks reproduced on base, and a
fixed-array raw-deref self-store (`w.xs = (*p).xs`, `p = &w`) leaks today on
base and head. Part 2 (plan executed literally):

| ID | Finding | Disposition |
|---|---|---|
| MS-1 🟠 | Save-and-compare paths emptied the source before comparing, so a self-move emptied the destination and then the save (leak + lost value); the order came from my contract and AR-02 wording | Fixed: save, store, compare, empty sources, release the save; contract, AR-02 row and 4.2.11 reworded (auto-design: the ordering is the mechanism of the approved #129 correction); spec test re-pinned by its author |
| MS-2 🟠 | `xs[1] = *p` had no address comparison (the emitter has one) | Fixed: a raw-pointee or raw-projection source in the save form is compared before it is emptied |
| — | `w.s = (*p).s` lost the value like `p.s` | Within the approved scope (the explicit spelling of the same projection): now saves and compares when the destination is raw-reachable. Bare pointee moves (`s = *q`) stay with #129 after G2 |

Confirmation (739f7eec): MS-1 and MS-2 fixed. Plan diff against 68e4d898
changes only the affected save-and-compare sites (59 bodies otherwise
identical, forced-helper operation lists equal to ordinary). Literal C
renderings of the new sequences keep the value and are ASan-clean, for
equal and distinct addresses. Emitted programs unchanged; the remaining
wrong values and the `(*p).xs` leak are the current emitter (#129), which
the plan corrects when the emitter adopts it. No new findings.

## Phase 3 gate: recipe recursion

The gate on 739f7eec failed in `front_end_limits_impl_test`: compiling the
100,000-struct declaration chain on 1/64 of the compiler stack overflowed,
because `recipes::Builder::recipe` recursed once per nested struct (the
emission audit was probing the same shape). The builder now walks with an
explicit stack, assigning ids in the same depth-first order and completing
each recipe after its children, so ids, cycle handling and expression flags
are unchanged; a pure pre-check (`has_recipe`, bounded by written array
nesting) replaces the old retraction of half-built entries. The limits test
passes (9/9) and is the regression test.

## Phase 3 emission-integrity audit (final, a0e52d82)

No emission difference and no ICE: corpus diff 2,133 identical (7c60e5aa,
b0381543, a0e52d82); 7,138 unique programs captured from the test suites
(multi-file included) replayed on b0381543 on 4 profiles × 2 modes with
none flagged; compile-time workloads identical; 100,000- and 200,000-level
chains and the 20,000 ring identical (the recipe recursion found here is the
gate failure fixed in a0e52d82). Cost, debug, 512-wrapper workload:
CPU 1.060×, peak RSS 1.369× (296,756 → 406,380 KB), identical C; deep shapes
no longer pay extra RSS. Pre-existing on base: an imported enum's array
literal passed with an explicit type argument emits invalid C (commented on
#295; known-limitations row extended).

## Phase 4 shadow comparison: first replays (task 4.2.4 ledger)

Debug `clc` with `CLORRAINE_SHADOW_CLEANUP=1`.

- Instrumentation keys fixed while bringing the replay up (not candidate
  errors): drop event site = first registration; drop-triggered cleanup has
  no exit; `(*p).f` spelled as the pointee; emitter staging slots skipped.
- Candidate (plan) rule corrected: exits released only the reached drops,
  while the printer releases every registered drop of the scope (null-safe
  on empty slots). 2,034 differences on the four-profile matrix, all this
  class. Under AR-02 "only necessary changes" the plan now releases every
  registered drop and runs only the reached defers (03-02 Cleanup edges).
- After that: registered corpus on all four profiles × ordinary/forced
  (587 accepted) — **zero differences**; generated smoke programs and host
  corpus — zero. Activation controls (`CLORRAINE_SHADOW_OMIT=0`) fail as
  required on registered, generated and embedded routes.
- Remaining differences, all in the embedded cleanup shapes and all
  AR-02-approved corrections awaiting their legacy fix:

| Shape | Difference | Correction |
|---|---|---|
| `probe.clause` | clause defer runs planned, not written | #304 (4.2.7) |
| `probe.loopinit` | loop-initializer releases planned, not written | #305 (4.2.8) |
| `probe.replace` | replacement release of a struct with a fixed-array field planned, not written | #183 (4.2.5) |
| `probe.reached` | unreached defer written on an early exit | #303 (4.2.6) |
| `probe.alias` | save-and-compare form planned; emitter releases first | #129 narrowed (4.2.11) |

### Embedded test programs (task 4.2.4, continued)

Sweep: every `module … func main` raw string in `compiler/tests/*.rs` plus the
spec, example and benchmark sources, host profile, ordinary and forced
helpers (10,448 jobs). Jobs with differences: 882 at `3be025b9` → 102 after
thirteen rounds; emitted C byte-identical to `3be025b9` on every job (C,
exit status and stderr compared).

Recording gaps fixed (printer instrumentation only, no C change):
fixed-array call scratch `__cl_arm*` skipped like `__cl_call*`; the staged
literal's `memset` and the fixed-array alias store's `cl_zero(save)`
recorded; fixed-array conditional assign and expression-form owned
conditional (`?:` comma form) and conditional rows record their arm path;
expression-form move-outs of literal fields, elements and rows recorded;
the latest rendering of a pended expression text claims it (earlier probe
renders are dropped); a release that writes no text is no event; spelling
of `(*param)` for a lent parameter, `(base).ptr[i]` slice elements,
`(*__cl_tmpN)` element aliases (`deref:N`), `__env->m` captures (`env:m`)
and the result variable (`result`); a deferred body's statements and exits
in a ladder rung keep their own exit; a scope a drop statement leaves
through the ladder is an edge without marker.

Manifest rules settled (03-03 "Recording details"): nested work runs where
its site evaluates the value operand (at the first stage or store, after a
release that precedes it; first for other sites); a nested value whose
temporary the site empties runs just before that emptying; work inside a
leaf arm runs on the arm's path with the arm guard; an address comparison
after a save empties the save on the equal path (`ClearSave`); a value
return's superseded result is `Release result`; blocks no path reaches are
not written; a deferred body's exits run with each run of the body.

Candidate (plan) rules corrected to what the printer writes: array-literal
elements and rows (staged, in place, in a returned or filled array, and in
expression fills); staged literal fields before the old value's release;
fixed-array alias stores empty sources before the address comparison
(except the #129 raw shapes, which keep the corrected order); fixed-array
pointer stores of calls and literals; temporaries emptied by every store
except a value return without result variable or releases; arm self-alias
comparison for addressable projections; an arm spelled as the destination
restores; owned conditional returns save the result; fixed-array returns
release the result before the copy; projections through temporaries and
run-time index temporaries spelled as places; literal and array fills of
carriers (statement and expression forms, with the printer's choice of
form); adopted literals stored field by field; split loop conditions.

Remaining after round 13 (102 jobs, 47 programs):

| Programs | Difference | Class |
|---|---|---|
| approved_corrections 12, 14, 16; probe.replace; v1_production_readiness impl 2/3, spec 5/6, regression 9; slice_temporary_integrity impl 9 | replacement release of a struct with a fixed-array field planned, not written | #183 |
| approved_corrections 2, 4, 5; probe.reached; concrete_actions_impl 0; v11_language_surfaces_memory 0 | unreached defer (and its body's work) written on an early exit | #303 |
| approved_corrections 6, 7; probe.clause | clause defer runs planned, not written | #304 |
| approved_corrections 9, 11; probe.loopinit | loop-initializer releases planned, not written | #305 |
| concrete_actions_impl 11, 12; concrete_actions_stores 3, 4; probe.alias | save-and-compare form planned; emitter releases first | #129 narrowed |
| array_value_integrity 52, 53, 58, 59 | discarded or measured fixed-array conditional: the fresh arm's source emptying not planned per arm | plan gap |
| conditional_projection_residue impl 109, spec 272 | fixed-array conditional return: arms not recorded under their guard, per-arm result release not planned | recording + plan gap |
| conditional_projection_residue impl 233, spec 530, 531, 533, 676 | fixed-array literal field or owned arm sources inside expression fills | plan gap |
| conditional_projection_residue impl 8, spec 24, 25, 39, 137, 140, 286, 287, 613, impl 64; call_value_integrity impl 13, 14; concrete_actions_stores 1 | expression-form ordering, loop-condition prefill of conditionals, nested arm attribution | plan/recording gap |

No disagreement found so far is a printer defect outside AR-02: the
fixed-array alias store that empties its source before comparing addresses
is reachable only through raw pointers (#129); the checker rejects a move
out of a non-raw element alias (E10040, E10026).

### Embedded test programs: remaining gaps closed (task 4.2.4, continued)

Three more rounds against `ff459b9b` (same sweep): 102 jobs → 56 jobs
(28 programs), every one an AR-02 shape; emitted C byte-identical to
`ff459b9b` on all 10,448 jobs.

Recording gaps fixed: arm paths of the discarded fixed-array conditional
and of the fixed-array conditional return; a conditional nested in another
conditional's arm keeps that arm as its guard prefix; the structured loop
header and the `do`/`for` tests record at the branch block's terminator.

Manifest rules: a conditional nested in an arm runs with that arm, at the
arm's store; the condition of a flattened nested conditional runs on the
path of the arms leading to it; a hoisted release (below) runs before the
expression that holds its fill, outermost first.

Candidate (plan) rules corrected: per-arm work of a discarded fixed-array
conditional and of a fixed-array conditional return (each arm a copy with
the result's release, a literal, or a call); an array literal source moves
each element source; a literal arm of a saved conditional store is built
field by field (an owned conditional field saves); a discarded literal
stored field by field moves its field sources; an expression fill whose
release has no expression form releases by a statement before the whole
expression; a `while` test split at `&&` writes the right operand's fills
as statements.

**Finding (printer defect outside AR-02):** a discarded owned struct
conditional with an arm that reads an owning place runs only the arms'
guards, so a fill inside an arm's expression is never evaluated and its
call's side effects are lost. The plan mirrors the printer (those fills plan
no work). Reproduction (host, identical C at `3be025b9` and `ff459b9b`;
prints only `end`, expected `mkB ran` then `end`; no ASan report):

```clorraine
module probe.d3;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Box { v: String; w: String; }
struct Pair { a: String; b: String; }
func mkB(): Box { println("mkB ran"); return Box { v: stringOf("cc"), w: stringOf("dd") }; }
func main(): i32 {
    let ok: bool = true;
    let d: bool = false;
    let p: Box = Box { v: stringOf("pp"), w: stringOf("ww") };
    ok ? Pair { a: (d ? p : mkB()).v, b: stringOf("y") } : Pair { a: stringOf("x"), b: stringOf("z") };
    println("end");
    return 0;
}
```

Affected: `compiler/cbackend/src/codegen/function.rs` (`Statement::Discard`,
the struct-conditional branch that is not `struct_conditional_discard_safe`:
`emit_guards(arm)` plus `emit_place_use_marker`). A plain `String`
conditional (`ok ? (d ? p : mkB()).v : p.w;`) and a field that is a direct
call run the call.

Remaining (all AR-02): #183 — approved_corrections 12/14/16, probe.replace,
v1_production_readiness impl 2/3 and spec 5/6, regression 9,
slice_temporary_integrity impl 9, conditional_projection_residue spec 287;
#303 — approved_corrections 2/4/5, probe.reached, concrete_actions_impl 0,
v11_language_surfaces_memory 0; #304 — approved_corrections 6/7,
probe.clause; #305 — approved_corrections 9/11, probe.loopinit; #129
narrowed — concrete_actions_impl 11/12, concrete_actions_stores 3/4,
probe.alias.

Filed as [#312](https://github.com/OpenLorraine/clorraine/issues/312); known-limitations row added (docs and site). The plan mirrors the current behavior; a fix needs an AR-02 ruling or waits until after G2.

## Correction #183 (4.2.5)

`Emitter::emits_drop` now holds for every struct that needs a drop, so a
struct whose only owners sit in a fixed-array field releases its old value on
replacement. ST-12 #183 tests: 4/4. Emitted C versus c4ad5d6d over the
10,448-job host sweep (both helper modes): 22 jobs differ, exactly the 11
programs the shadow comparison listed as #183; each diff adds the release of
the old elements before the store (reviewed: `v1_production_readiness_spec_test-5`
adds `FreeString(__cl_owned0.xs[i])` for both elements).

## Correction #303 (4.2.6)

The emitter decides, per exit, which `defer` blocks the path registered (the
registration precedes the exit in its block, or its block dominates the
exit's), and an exit whose scope has an unreached `defer` runs its cleanup
inline with only the reached ones instead of entering the shared ladder
rung; a `Drop` statement of a scope this edge already cleaned up inline is
skipped. Each ladder rung continues at its nearest enclosing scope's rung,
never at a sibling's, and only the rungs reachable from a used label are
written. Recording fixes found on the way: a deferred body no longer clobbers
the pending ladder edge of the value return that runs it; a staged literal's
fields address the staging slot, and a release of a save or staging slot is
a `ReleaseSave` in the manifest. ST-12 #303 tests: 4/4. Emitted C versus
c4ad5d6d: 20 programs differ, the 11 #183 programs and 9 #303 programs
(approved_corrections 2–5, concrete_actions_impl 0–1, shadow_replay 2–3,
v11_language_surfaces_memory 0), each diff a skipped unreached or sibling
defer or a rung that now returns instead of falling into a sibling's rung.
Remaining shadow differences: #304, #305 and #129 shapes only.

## Correction #304 (4.2.7)

A switch clause that completes normally and registered cleanup (a `defer`,
an owner, or a scope release) now ends with a scope-end marker, as a block
does, so its cleanup runs before the fallthrough or the switch exit
(`own/statements.rs`). A clause with nothing to clean up keeps its unmarked
exit, so no other program gains even a line directive. ST-12 #304 tests: 2/2;
braced and breaking clauses unchanged. Emitted C beyond #183/#303: exactly the
three #304 programs (approved_corrections 6–7, shadow_replay 4); the diff runs
the clause defer (`__cl_ret = 7; return __cl_ret;`).

## Correction #305 (4.2.8)

A three-clause `for` loop's initializer scope now ends with a scope-end
marker at the loop exit when it registered cleanup (`own/loops.rs`), so the
initializer is released once on the false condition, after a `break` and in a
flat loop. The clause check from #304 and this one share
`scope_registers_cleanup`. ST-12 #305 tests: 3/3 (including the counted
deleter). Emitted C beyond #183/#303/#304: exactly the three #305 programs
(approved_corrections 9 and 11, shadow_replay 5); the diff adds the
initializer's release at the exit.

## Correction #129, narrowed (4.2.11)

The emitter now uses the plan's reachability rule (`raw_alias_store`): a
store or move whose right side reads a projection through a raw binding
(`p.f`, or `(*p).f`) into a destination reachable through one (address taken
in the body via the shared `address_taken_roots`, reached through a raw
binding, or a global) saves the old value, stores, compares addresses, then
empties the source and releases the save. The place-move path
(`emit_raw_alias_move`) and the direct whole-array assignment
(`raw_alias_order`) use the compare-first order; the pointer-store path,
already inside an outer address guard, keeps its form (an earlier draft that
reordered it changed four `conditional_projection_residue` programs for no
behavioral reason; reverted). The planner's fixed-array branch now also
recognizes the explicit `(*p).xs` spelling, and the recorder spells
`p->xs` through a raw binding as the IR place `local:p.xs`.

ST-12: 22/22 (all approved corrections green). Shadow sweep: 0 differences
on all 10,448 host jobs; ST-07 8/8 including the embedded cleanup shapes and
the four-profile matrix. Emitted C beyond #183/#303/#304/#305: exactly five
#129 programs (concrete_actions_impl 11–12, concrete_actions_stores 3–4,
shadow_replay 7); `s = clone(p.name)` into an unrelated local keeps its C.
Probes: raw-local and `const` raw-local aliases now keep the value; the
raw-parameter and parameter-field probes were already correct on the base,
and the remaining #129 shapes stay in the known-limitations row.

## Correction #306, conditional shapes (4.2.9)

The call lowering tells the order pin when its consumer only lends the
argument (mode none or `const`): a conditional that selects lent reads of a
type that may own, or temporaries the statement releases, is then a
non-owning snapshot (`Adopt`, no arm move, no release), in the eager, guarded
and loop-condition forms. A fresh-call arm is filled on its own branch first
(`hoist_ownerless_conditional_arms`) or is already a guarded fill with a
registered release, so it is released once. Owning consumers (bindings,
struct-literal fields, `take`) never take this path, which is what the
pre-phase attempt got wrong (R1/R2). ST-12 now 30/30: six #306 tests (plain,
widened to `str`, owned `take` arms read again, fresh arm, counted fresh arm,
loop condition) are red at 895eb870 and green now; two owning-consumer
controls stay green. Emitted C is unchanged on all 10,448 sweep jobs (no
existing test has the shape) and the shadow comparison stays at zero.

## Initializer plan (4.2.10)

The initializer plan now names every owner-bearing temporary of a module
initializer by a stable slot and decides its fate, and the shadow comparison
covers the init functions. Decisions (AI, delegated by --auto-design; the
contract is in [03-02 Initializer interface](03-02-actions.md#initializers-ar-04)
and [03-03 Phase 4 interface](03-03-proof.md#phase-4-interface-runtime-ar-05)):

- **Derivation.** The plan lowers each initializer's AST (with sema types,
  sema's type-cast set, declared and `ffi` signatures, func-typed bindings and
  fields, and the lambda's own type) to a value tree and evaluates it as the
  init function does: owned call and template results bind, a struct literal
  whose fields need statements is built in its own slot and empties the
  owned sources it moved in, an operand a later operand could observe or
  change is pinned (an owned literal or conditional copy takes over its
  sources), a `take` argument and everything nested in it is the callee's
  (`skip`), a view binding retains its values except the fresh roots of a read
  projection (released, read position emptied) and the unselected positions
  of a literal (field/index/fill selection), a template's text source is
  released apart from the copy the template adopts, and a fixed-array binding
  is filled element by element (fill rows, fill roots). The C printer's
  output and events are not read.
- **Order.** `ActionPlan::initializers()` follows initialization order
  (modules by dependency, bindings by reads), duplicated from the emitter's
  order functions; `registered()` gives the take-over order, which numbers
  the shadow events.
- **Shadow body key.** `BodyKey::initializer(module)` (`name: "<init>"`, one
  new `member ir` facade line). `shadow::manifest` is unchanged (ST-06 pins it
  to the prepared bodies); the driver prepends `shadow::initializer_manifest`.
- **Not events.** Storage the initializer never releases (retained, taken)
  writes `init:?` and is not recorded; guard and arm paths of init events are
  not compared (the printer's init guards are C text), only their order.
- **#110.** The temporary lent inside a taken argument has no slot (neither
  `Owned` nor `Adopted`), and no transfer is invented.
- **File size.** The walk is split by concern: `initializers.rs` (606 lines:
  interface, order, call resolution), `initializers/walk.rs` (core walk),
  `walk/lower.rs`, `walk/order.rs`, `walk/literals.rs`, `walk/retention.rs`,
  `walk/value.rs`, each under 560 lines.

Disagreements found by the comparison and their resolution (debug `clc`,
`CLORRAINE_SHADOW_CLEANUP=1`, the 4.2.4 sweep of every embedded test program
plus spec, example and benchmark sources, host, both helper modes):

| Round | Jobs with differences | Class | Side | Resolution |
|---|---|---|---|---|
| 1 (first plan: calls, templates, top-level retention only) | 92 (46 programs) | view-binding field, index and fill selection, fill roots, literal field moves, nested literal roots (`def_zero_*`, `v1_production_readiness_*`, `conditional_projection_residue` 101/224/233, `c_name_integrity` 3) | plan incomplete | ported the selection, fill and literal-store rules into the walk |
| 1 | (same) | pinned owned conditional and literal copies emptying their sources (`evaluation_order_and_temporaries_impl` 14, 18) | plan incomplete | ported the pin take-over rule |
| 1 | 2 jobs | `count<str>("z", stringOf("m"))`: a `String` at a `take T` formal with `T = str` is a lend (#291) | plan error | the generic formal now takes the call's explicit type arguments before the widening check |
| 1 | (same) | `int` field read spelled `.int_0`, run-time index spelled by its C local or global symbol | recording | the printer notes each move-out's local and IR path when it builds it; a run-time index is `[?]` on both sides |
| 2 | 2 jobs | event numbering followed creation order, the printer numbers by registration | manifest error | numbered by `registered()` |
| review probe | none in the sweep | a dot call on a binding path (`const k: i32 = 2;` … `let a: i32 = k.eat(stringOf("xyz"));` with `take s`) aligned the arguments without the receiver's formal, so the taken `String` was planned `Owned` (2 differences on the probe) | plan error | the path receiver is argument 0, as the printer lowers it; the probe is clean |

Both plan errors have a regression in `concrete_actions_impl_test`
(`should_align_path_receivers_and_explicit_type_arguments_with_their_formals`;
it fails with either fix removed).

After the last fix: **0 differences on all 10,466 jobs** (the 4.2.4 sweep plus
the new initializer suite's programs); ST-07 8/8 including the four-profile
registered replay (`shadow_replay_spec_test -- --include-ignored`).
Activation: on an initializer-only probe, `CLORRAINE_SHADOW_OMIT=0..3` each
fails with the missing init event (a move-out `Clear init:0.v`, two
per-binding releases, the module-end release); mutating the plan to release
a binding's owners oldest first is caught (4 of the 92 round-1 jobs, the
ones with two or more per-binding releases, and the probe). About 214
programs of the sweep write initializer releases and 189 write initializer
emptyings, so the comparison has coverage.

Emitted C versus `ba2d7fbd` (scratch worktree build): byte-identical C, exit
status and stderr on all 10,468 host jobs (both helper modes) and on the
1,350 spec/example/benchmark jobs on `hosted-amiga`, `hosted-amiga-13` and
`freestanding` (both helper modes). No printer behavior changed; the
printer gained recording only.

No disagreement was a printer defect covered by AR-02, and none was a new
defect outside it. One shape the port exposed belongs to the known retained
view family (**#108**/#109), for the owner to add to #108: a view binding
whose template placeholder reads one field of a fresh struct never releases
the struct's other fields. The plan mirrors it (the struct is `Retained`, the
stored placeholder `Owned`). Reproduction (host, ASan, identical C at
`ba2d7fbd`; `SUMMARY: AddressSanitizer: 11 byte(s) leaked in 1
allocation(s)`, from `cl_init_probe_tv`; expected no leak, like the same
statement in a function body):

```clorraine
module probe.tv;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Box { v: String; w: String; }
func mk(): Box { return Box { v: stringOf("xy"), w: stringOf("zz") }; }
let a: str = $"t {mk().v}";
func main(): i32 { let n: i32 = i32(len(a)); println($"{n}"); return 0; }
```

Affected: `compiler/cbackend/src/codegen/program.rs` (`materialize_init_value`
template branch: `store_init_template_source` stores the read member, the
unbound root is never registered). Known limitations: unchanged (#108, #109
and #110 rows already describe the retained and unbound leaks; no
user-visible behavior changed).

## Phase 4 checkpoint evidence (4.3.1)

Clean container build (`cargo clean -p clc`, workspace build), then:

- `make emission-diff BASE=6e4373bc` (phase 4 start) at f8701fd4: 2,133 jobs,
  2,129 identical, 4 differing, 0 panics. All four are
  `examples/amiga/message-drop.clo` (hosted-amiga and hosted-amiga-13, both
  helper modes), one line: the rung of the `pending` scope now continues at
  the function scope's rung (`goto __cl_c3`) instead of falling into the
  sibling `freed` scope's rung (`goto __cl_c2`). `pending` and `freed` are
  bindings of two sibling `if` blocks, so this is the #303 rung rule (never
  chain to a sibling's rung); behavior is unchanged there because the sibling
  slot is still null on that path. Reviewed: approved.
- The embedded test programs' C changes were reviewed per correction (lists
  under each correction above): only the approved #183, #303, #304, #305 and
  #129 programs differ; #306 and the initializer plan change no C.
- ST-07 with `--include-ignored` in the container (real negative controls,
  four profiles, ordinary and forced helpers): 8/8.
- Host shadow sweep: 0 differences on 10,466 jobs.

## Phase 4 reviews (correctness, semantics) and fixes

| ID | Finding | Disposition |
|---|---|---|
| SR-001 / RV-001 🟠 | #306 snapshot at a fixed-array instance emitted `memcpy(&tmp, &((run ? a : b)), …)` (invalid C; regression from 344c74b0) | Fixed: a conditional source copies from the decayed selection itself |
| SR-002 🟠 | #306 dot-call receiver `(run ? a : b).viewc(k++)` still released the caller's value | Fixed: a read-only lend receiver takes the same lent pin as an argument |
| RV-002 🟠 | #306 directly in a `while` condition moved the arms (the per-iteration carrier is `adopting`, which the emitter moves) | Fixed for plain place/member arms: the selection is read inline in the condition. A run-time-index or dereference arm in a loop condition remains (base also wrong): narrowed #306 row (docs and site), #306 stays open |
| SR-003 🟠 | An exit inside a running defer body treated every registration as reached (`late 0`, `late 2`, `after switch`) | Fixed: such a point uses the reached set of the reachable exit point running the body (`defer_context`, scope-end points included) |
| RV-003 🟠 | A nested defer registered inside a defer body after a `return` in that body still ran | Fixed: dominance inside deferred bodies from a second tree rooted at the entry and every body root (`body_idoms`); the shadow comparison now agrees with the plan |
| RV-004 🟡 | Comparison blind spots undocumented | Documented in 03-03 |
| PE-1 | `w.s = c ? p.s : t;`, `w = Wrap { xs: mk(), s: p.s };` (raw read in an arm or literal field) | Pre-existing; not part of the narrowed #129 correction as implemented; added to the #129 known-limitations row |
| PE-2 | `let v: str = $"…";` leaks the template text | Pre-existing; filed #313; rows added (docs and site) |
| PE-3 | W10001 names an internal binding on a generic borrow of a pinned conditional | Pre-existing; filed #314; row added (docs) |

Evidence after the fixes: all guard suites green (approved corrections 30,
initializer 15, concrete actions 24/18/21, shadow comparison 16, boundary
67, defer 16/17, callable release 72/37, conditional projection 230/224,
eval emission 68, codegen run 54); host shadow sweep 0 differences; C across
the sweep unchanged versus the previous build (the fixed shapes are new
ST-12 cases, written by the spec author).

### Re-reviews of 6bf6eb48

| ID | Finding | Disposition |
|---|---|---|
| SR2-001 / RV-007 🟠 | An inline value-return cleanup inside a defer body overwrote the scope's `deferred_at` entry (and the recorder's `deferred_markers`), so the outer value return ran unreached defers (`two(0)` printed `late`) | Fixed: both maps are saved and restored around a deferred body |
| SR2-002 🟠 | The guarded lent-selection inline read skipped settling an arm's run-time index (`xs[k]` read after `k++`, wrong value at every instance) | Fixed: the inline read applies only to a single conditional of plain place/member arms; other arms keep the base path (narrowed #306 row, values and order correct) |
| RV-005 🟠 | A `return` inside a nested defer body skipped older registrations of the enclosing body | Fixed: `defer_contexts` stack of the points running each body; `defer_reached` walks outward until point and registration share a body, then decides by dominance (`body_idoms` for a body, `idoms` for the function) |
| RV-006 🟠 | The inline read evaluated the selection's condition after a later update (`k == 0 ? a : b, k++`) | Fixed: the condition gets its own order pin at its position; the arms stay place reads |
| RV-008 🟡 | The same condition-order defect at a concrete type (`vs(k == 0 ? a : b, k++)` with `vs(a: String, …)`), pre-existing | Filed #315; rows added (docs and site) |

Recording: an element indexed by a source variable (`xs[k]`) is the pointee,
as the plan spells it. Probes `f`, `lad`, `looped`, `guarded`, `two`, `e3`,
`idx`, `nd`, `d3` behave per spec and compare clean; guard suites green
(approved corrections 40/40); shadow sweep 0; sweep C unchanged.

Round 3 semantics re-review (7b84b89b, 0c7eec1c): corrections clean; SR2-001
and SR2-002 closed; three-level nested bodies, clause-defer `continue`,
`String[2]` returns through returning and non-returning bodies, call and
element conditions and ladder-run bodies all correct. SR3-001 🟡: the #306
row understated the remaining shape (a nested conditional of parameters
frees the caller's value; same on c4ad5d6d). Row corrected (docs and site).

Round 3 correctness re-review (0c7eec1c): **phase 4 may close.** RV-005,
RV-006, RV-007 closed; RV-003 still closed; RV-008 filed #315. Ladder-run
bodies, bodies nested in loop bodies with `break`/`continue`, and a guarded
condition pin (fill only on the evaluated path) are correct. RV-009 🟡
(already on 6bf6eb48): a deferred body run from a ladder rung that two exits
enter, returning through another rung (`rung(k)`), reports a false
`planned DeferRun … not written`: the body's own edge inside the rung is
recorded once. The C and output are correct; recorded as a comparison
blind spot in 03-03 and carried to phase 5 (expand an edge recorded inside a
rung once per incoming exit before the authority switch relies on the
comparison).

## Phase 4 memory-safety audit (88650303)

No new leak, double free, use-after-free or lost value at head in any
corrected shape or its neighbors (base vs head, both helper modes, ASan,
LSan, UBSan; approved corrections 43/43). MAJOR (documentation): the
remaining #306 row understated the shape: it also covers guarded calls
outside loop conditions (`&&`, `||`, `?:`) with an index arm, constant
indexes, and a chosen parameter arm in a loop condition (use after free or
double free); all identical to the base C. Row rewritten (docs and site) to
state the exact trigger and consequences; #306 stays open. Pre-existing,
outside this diff: P1 E10021 false rejection after a returning defer, P2
`p.xs = p.xs` emits no store (unused-variable -Werror), P3 `raw T` of a
fixed-array parameter (invalid C), P4 `raw T[2]` conversion rejection — filed #316–#319 with rows
in docs/known-limitations.md.

## Phase 4 emission-integrity audit (88650303)

No C change outside AR-02: the corpus emission diff (2,133 jobs) differs
only in the approved #303 line of `examples/amiga/message-drop.clo`; 5,079
embedded test programs (10,158 jobs) differ in 51 programs, every one
classified to #183, #303, #304, #305, #306 or #129; 0 panics; strict builds
on host, hosted-amiga, hosted-amiga-13 and freestanding clean apart from
pre-existing cases; release builds ignore the shadow switches. Variant
probes for every correction correct and ASan-clean on head. Cost
(`wrappers.clo`, debug): +5.1 % time, +1.7 % RSS; shadow on +15 % / +10 %;
identical C.

MAJOR (comparison only, C correct): `flat(n)` — a flat `for` loop with an
owned initializer and a taken `break` directly followed by `return` — makes
shadow mode report the planned break-edge release as not written and exit
101: the printer releases `s` once at the loop exit's for-init scope end for
both the break and the false-condition path. Same shared-exit attribution
class as RV-009; both tracked as new task 5.2.5 (expand shared releases per
incoming exit before the switch relies on the comparison) and listed as
blind spots in 03-03. Pre-existing, filed with rows (#320, #321): a non-generic lent
nested conditional with a fresh arm on a guarded path or loop condition
empties the caller's value; `let n = null;` used as an element or field
initializer emits invalid C; the vbcc `-O1/-O2` segfault on one probe is a
toolchain crash (not filed).

## Phase 4 gate and file-size check

`make gate BASE=e47de26a` at 2537b0e8 (after a container rebuild): check,
ubsan, asan, corpus-amiga and differential all passed. File size: keep-whole
recorded for both shadow modules (retired at the switch), `ir/actions.rs`
and the four phase 4 spec suites; the legacy printer and lowering files
phase 4 touched are deferred under AR-09 until after the switch (02 row).

## Verifier (5.2.1–5.2.4)

`clc_front::ir::verify` (`ir/verify.rs`, `ir/verify/{flow,sites,cleanup,recipes,state}.rs`,
unit tests in `ir/verify/tests.rs` and `ir/verify/state.rs`) implements the phase 5 interface;
`driver.rs` runs it in debug builds after `actions::plan` and before emission
and panics `internal compiler error: {violation}`; `CLORRAINE_FORCE_IR_VERIFIER=1`
(debug only) injects a fault. Test hooks: `ActionPlan::bodies_mut`,
`BodyPlan::operations_mut` (`#[doc(hidden)]`); crate-private test mutators for
recipes, initializer releases and result continuations.

### Design decisions

- **Independent obligations.** Owners come from the lowering's registrations
  (`owns`), their scope from the last `Scope` lifetime change (else the
  registration scope), parameter entry states from registration and mode
  (owning or `borrow`: live; read-only lend: another owner's value), all at
  the body's concrete types. Transfers come from the graph: `Move` into an
  owning destination, `MoveOut`, a returned place, a fill's `move_outs`, and an
  `Assign`/`StorePointer`/non-adopting fill of a plain local or parameter the
  site does not empty (the source holds its bits until a move-out empties
  it); an `Adopt` or adopting fill of such a place is a lent snapshot. A
  `Drop` is never evidence that an owner exists. Statement owners are also
  checked where their statement ends: every owner a `StatementEnd` drain
  lists must be empty right after the drain's releases. Recipe coverage is
  derived from struct declarations (substituted), element and box types, with
  an iterative walk (a 100,000-struct chain needs no stack) that checks a
  recipe reached again once; a recipe must also be of the released place's
  own type.
- **Lattice.** Per tracked place a set of {zero, live, transferred, moved,
  released, lent} (lent: another owner's live value; reported as `double
  release` when released). Fields are split on first use with a residual
  parent; array elements are never expanded (an element store fills, an
  element release or emptying changes nothing). Tracked roots: locals,
  parameters, temporaries, save slots (per site path) and the pending result;
  pointees other than `&place` and the result, globals, closure environments
  and `for borrow` element aliases are not tracked.
- **Flow.** A FIFO work list keyed by (block, statement index, completed exits
  at that point, returned) and continuation (reached `defer` registrations in
  path order, running `defer` frames); states join by union and re-run only
  when they grow; a 4,000,000-step bound per body guards a malformed graph.
  Guarded fills (`?:` arms, right of `&&`/`||`) join with the skipped path;
  owned conditional arms run each on its own path at the store they replace;
  an address comparison continues on both outcomes unless both sides are
  distinct tracked places. Only a `panic` call statement ends a path.
- **Cleanup.** At each exit point (`ExitCleanup.at`) the planned steps run:
  drops apply the registration's operations, a `defer` step pushes a frame
  and enters the body; the body's `Unreachable` tail resumes the remaining
  (older) steps, a jump out abandons them, a jump into a deferred body from
  outside it is `invalid cleanup continuation`. The exit's `defer` steps must
  equal the path's reached registrations of the scope, newest first (by path
  order, not order numbers), and every recorded `DeferRun` in the exit's range
  must name a reached registration. Running a body retires it and every newer
  registration of its scope. After the steps, every obligation of the scope
  must be empty (`missing drop` at the exit point).
- **Returns.** A value return evaluates, releases the pending result when its
  continuation is armed (the shadow manifest's emission-order rule for
  `AfterDeferredStore`), runs its planned work (its own or its arms' store,
  or an implicit store checked for `live overwrite`), then the return's
  trailing scope exits run.
- **Initializers.** Static per binding: every `Owned` slot released exactly
  once (binding or module releases) by a covering recipe of its own type, no
  release of a retained, adopted or unknown slot, immediate releases in
  reverse registration order; positions `initializer O slot S`.
- **Driver.** A deterministic panic report: `clc` installs a hook
  (`stack::report_panics_without_thread_ids`) that prints the standard header
  without the run-time thread id, because the Rust 1.100 default header
  (`thread 'main' (<tid>) panicked`) made two identical runs' stderr differ
  (ST-10 determinism). The fault injection removes the first scope-drop
  release, in emission order, whose removal the verifier reports.

### Verifier reports and classification

Every report was a verifier false positive (no plan defect, no documented
limitation needed suppression); each class was fixed in the verifier, and the
plan and emitted C are unchanged.

| Sweep | Reports | Class | Fix |
|---|---:|---|---|
| 1 | 230 | `live overwrite`: an array literal stored element by element into storage with no place (fixed-array result, staged array): repeated stores to one target | a repeated store of a fixed array within one path of a site fills part of it |
| 1 | 18 | `missing source emptying`/`read after move`: `Move` into a view slot at a view instance (opaque-view generics) widens, not moves | a `Move` transfers only into an owning destination |
| 1 | 4 | `double release`: arms of an owned fixed-array conditional are alternatives; the part-store rule leaked across arms | stores tracked per path (per arm) |
| 1 | 12 | `double release`: a literal built field by field after its whole store (adopted aggregate) releases/saves empty fields | a field of storage the site already stored is under construction (empty) |
| 1 | 6 | `double release`: an adopting fill released by its own statement (`[mk().v];`) | adoption is not a lend; a lend is a snapshot of a full place |
| 1 | 4 | `live overwrite`: a conditional nested in a literal arm runs at that arm's field store | nested arms placed at their store; a saved field under construction is empty |
| 1 | 8 | `double release`/`live overwrite`: a `transfer: false` store of an untyped `null`; a fixed-array conditional return stored by its arms | a store fills its storage; arm stores into the result count as the return's store |
| 2 | 4 | `missing drop`: capturing-closure temporaries | a closure owns nothing (stack environment) |
| 2 | 2 | `double release`: `s = owner.tag;` then `MoveOut owner.tag` | a copy of a live place transfers out of it until the move-out empties it |

### Evidence

All on the host, debug build in `build/tmp/host-target`, base = scratch
export of 37e03bc7 built in `build/tmp/vbase-target`.

- `ir_verifier_spec_test` 26/26 in debug and in `--release`; front-end unit
  tests 491/491 (`cargo test -p clc-front --lib`, 8 new verifier tests).
- `cargo test --workspace --no-fail-fast` (verifier on in every debug
  compile): 5,963 passed, 3 failed, 9 ignored, 475 s wall; the 3 failures are
  `editor_sources_spec_test` host-environment failures (`vamos` not on PATH,
  exit 1 instead of 7), unrelated; no `IR verifier` text anywhere in the log.
  Green among them: concrete_actions_*, concrete_instances_*, shadow_*,
  approved_corrections, initializer_actions, backend_boundary (no facade
  change, ALLOWLIST unchanged). An earlier run found a stack overflow in
  `front_end_limits_impl_test` (recipe coverage recursed along the
  100,000-struct chain on 8 MiB); made iterative, 9/9.
- Embedded-program sweep (`shadow_sweep.py` adapted, shadow switch on,
  host, both helper modes), final binary: 10,514 jobs, exit 0: 6,322, exit 1:
  4,192 (expected diagnostics), 0 verifier reports, 0 shadow differences.
- Corpus matrix (emission-diff enumeration and flags, 237 inputs, 4 profiles
  x both modes + JSON): 2,133 jobs, 0 internal errors.
- Generated fuzzer programs 0–255 x 4 profiles x both modes: 2,048 jobs, 0
  internal errors.
- Emitted C: `cdiff.py` base 37e03bc7 vs head over the 10,514 sweep jobs: 0
  differ (C bytes, status and stderr).
- Cost, debug `clc`, median of 3 (wall s / peak RSS KB), base -> head:
  `build/perf/g2/wrappers.clo` 17.87 / 413,224 -> 20.93 / 413,568 (+17 %
  time); 95-level `wrap` value 6.60 -> 7.15 (+8 %); 14 nested owning loops
  17.61 -> 17.81 (+1 %). Release `clc` has no verifier (the driver call is
  under `cfg!(debug_assertions)`; the module compiles in every build so
  release tests drive it).

### Not checked (model limits, recorded for the phase review)

Storage reached through a pointer (other than `&place` and the result), a
global, a closure environment or a `for borrow` alias is not tracked; array
elements are not split into places; reads of temporaries and of nullable
places are not checked for `read after move`, and a whole read of a partly
moved struct is accepted; a copy is tracked as a second owner only when the
stored value is a plain local or parameter (or a field of one); the relative
order of drops and `defer` runs within one exit is not checked beyond the
`defer` sequence (drops are checked by the states they leave); handle
deleter identity is not compared with the declaration (only that a handle
type has a handle recipe); initializers are checked statically (no IR body);
only a `panic` call statement ends a path.

Known limitations: unchanged (the verifier runs only in debug builds of the
compiler and changed no emitted C; the debug compile times the limitation
rows quote move by at most the measured overhead above).

## Shared-exit attribution (5.2.5)

Recorder only, no C change. An edge recorded while a ladder rung is written
is kept with that rung and expanded once per entry to the rung (RV-009,
`rung(k)`); an ordinary jump whose pending edge leaves a scope to a scope end
in the jump's target shares that scope end's events with the edge's own exit
(`flat(n)`). Both shapes added to ST-07 by the spec author (red at ed710db3,
green now; activation control live on each). Shadow sweep 0 on all embedded
jobs; ST-07 with `--include-ignored` 8/8 before the additions; C list
unchanged apart from test-file index shifts.

## Verifier review fixes

The phase 5 semantics review (spec 17 §§4–6) and correctness review found
that seeded plan defects passed the verifier. Owner ruling (auto-design):
the 03-03 statement governs and no finding is accepted as a limit. Each
finding is fixed in `ir/verify*`, and each review seed is a unit test in
`ir/verify/seeds.rs` and `ir/verify/seeds_values.rs`: all red against the
committed verifier (16 of 16 seed tests failed before the fixes), all green
after.

| Finding | Fix | Seed tests |
|---|---|---|
| RV-001 | Obligations from the graph: an owned fill (assignment, adoption, move, pointer store to `&place`, call result, fill temporary or destination) must have a planned store into that place (else `missing drop`); every owning `Drop` and `ReleaseTemp` must plan the release of its own place (else `missing drop`); every owned source the graph transfers (move source, move-out place, returned place, a fill's `move_outs`) must be emptied by the site or its arms (else `missing source emptying`); every owned place a stored value moves (the value, literal fields and elements whose destination owns) is handed over until emptied | store and drop of one owner removed; `hold<String>` planned exactly like `hold<i32>` (three body shapes) |
| SR-003 / RV-002 | Exits from the graph: every `ScopeExit`/`ScopeEnd` marker and recorded normal exit in a reached block must match exactly one planned cleanup (a missing one is `missing drop` when the scope has owners, else `invalid cleanup continuation`; an extra one is `invalid cleanup continuation`); at every function end every registration-derived owner is empty and no reached `defer` is unrun | `break` exit cleanup removed; for-initializer exits lost (#305 shape); clause exit running the clause `defer` removed (#304 shape) |
| SR-002 / RV-003 | CL-3: an exit's steps are exactly the scope's `Drop` registrations (from the graph) and the path's reached `defer` blocks, in strictly descending registration order; each `defer` step matches a reached registration and its order | drop before the `defer` that reads it, on the normal exit and the early return's rung; two drops swapped |
| SR-001 | `read after move` on any path state that moved, was handed over or was released, over the whole place (a whole read of a partly moved struct fails); a null-safe release keeps the moved state; reads of temporaries and nullable places are excluded by rule. Correlated guards: a branch on a boolean place records its value for the path (four newest facts, dropped when the place is written), and a `?:` or `&&`/`||` on a known place reads only the side it selects | whole read of a partly moved struct; release of an emptied field followed by its read; read of a moved place in a `?:` arm |
| SR-004 | An emptying of a live place that the statement's operands do not read or consume is `missing drop` at the emptying | `Clear` of a live owner nothing transferred |
| SR-005 | A non-null `borrow` parameter starts lent: releasing it is `double release`, except a release or save that the same site's later store replaces; a `borrow T?` slot starts live with no obligation | release of a `borrow s: String` at the return (replacement and out-slot shapes stay clean) |
| SR-006 | The lowering's lent-snapshot record is kept in `origins::Origins::lent_snapshots` (recorded where the checker marks the snapshot temporary; rolled back with speculative builders); a fill into such a temporary is lent. An adopting fill (`Adopt`, adopting materialization) holds a value its consumer will own; the consumer's store hands it over (lent), so a later release is `double release` | release of a lent element snapshot (`w.xs[0]` at `T = String`); release of an adopted temporary after its consumer stored it |
| SR-007 / RV-004 | An `Unreachable` tail with no running deferred body is `invalid cleanup continuation`; exhausting the step bound panics with an internal error | normal jump replaced by `Unreachable`; a step bound of 2 |
| SR-008 | Initializers: `InitCall` records `arguments` (argument spans in formal order) and `formals`; a slot a `take` formal of known owning type receives is consumed (a release is `double release`); an `Adopted` slot only lent to its call is `missing drop`; `InitializerPlan::kept` records, from the binding's own expression, the owned position a view binding keeps of a fresh value, which must be emptied (`missing source emptying`); every emptied position belongs to an owned slot that is released | taken slot flipped to `Owned` and released; lent slot flipped to `Adopted`; a view binding's emptying removed |
| SR-009 | A handle recipe must call the handle's declared deleter (`FreeString` for `String`, else the resolved `freedBy` from `OwnershipOutput::deleter_identities`) | wrong deleter |
| SR-010 | A `ReleaseSaved` recipe must be the recipe of the saved value's type | saved `String` released by the `Pair` recipe |

### Verifier reports and classification

Every report was a verifier false positive, fixed in the verifier; no plan
defect, no change to emitted C.

| Sweep | Jobs | Class | Fix |
|---|---:|---|---|
| r1 | 14 | `read after move` in `(c ? b : makeBox()).v` and similar: the arm reads an owner filled only on the branch that chose that arm | correlated guards (branch facts) |
| r1 | 2 | `missing drop` in `condread`: a literal arm's own field save reused save slot 0 of the enclosing site | an arm's own saves are keyed by the arm path |
| r1 | 2 | `missing drop` in `discardprojmixed`: a fill inside an arm of a discarded struct conditional is never written (emitter rule; planned with no work) | that exact graph shape with a no-work entry is not a fill |
| r1 | 4 | `double release` in initializers `explicitInit`, `inits::c`: a `take` formal of `T = str` widens the owned argument | consumption needs a known owning formal type |
| r1 | 18 | `missing source emptying` in view initializers (`mkH().names`, `Box { … }.names[0]`): the first rule required a clear for every residual slot | kept positions read from the binding's expression, only where the kept position owns |
| r4 | 4 | `missing source emptying` in `keptviewtag`, `guardnest`: literal fields of view type widen a `String` read | a literal field or element moves only where its destination owns |

### Evidence

Host, debug build in `build/tmp/host-target`; base = scratch export of
d98c481d built separately.

- Seeds: 18 seed tests plus the earlier 8 verifier unit tests, 26/26
  (`cargo test -p clc-front --lib verify`); the 16 seed tests written first
  were all red against d98c481d's verifier.
- `ir_verifier_spec_test` 26/26 in debug and in `--release`;
  `ir_verifier_impl_test` (determinism, bounded work) green.
- `cargo test --workspace --no-fail-fast` with the verifier on: 5,984
  passed, 3 failed, 9 ignored, 499 s; the 3 failures are the
  `editor_sources_spec_test` host-environment failures (`vamos` not on
  PATH), unchanged from before; no `IR verifier` text in the log.
- Embedded-program sweep (shadow switch on, host, both helper modes): 10,520
  jobs, 0 reports, 0 shadow differences. Corpus matrix (237 inputs, 4
  profiles x both modes + JSON): 2,133 jobs, 0 internal errors. Generated
  fuzzer programs 0–255 x 4 profiles x both modes: 2,048 jobs, 0 internal
  errors.
- Emitted C: `cdiff.py` d98c481d vs head over the 10,520 sweep jobs: 0 differ
  (C bytes, status, stderr). The lowering change only records
  `Origins::lent_snapshots`; the initializer plan only adds `InitCall`
  `arguments`/`formals` and `InitializerPlan::kept`.
- Cost, debug `clc`, median of 3 (wall s / peak RSS KB), d98c481d -> head:
  `build/perf/g2/wrappers.clo` 20.73 / 413,692 -> 22.59 / 413,416 (+9 %;
  the no-verifier baseline at 37e03bc7 was 17.87 s); nested `defer` D=6
  (six `defer` bodies nested in each other, each with an owner and an early
  `return`, called 20 times) 2.51 / 24,700 -> 2.62 / 24,308 (+4 %).

Verifier limits now (03-03): storage reached through pointers other than
`&place` and the result, globals, closure environments and `for borrow`
aliases, and individual array elements. Known limitations: unchanged (the
verifier runs only in debug builds and changed no emitted C).

## Verifier review fixes, round 2

The semantics re-review of `d899d3f9` found all twelve original seeds caught
but four new seeds in the same families still passing, and two minor gaps.
Owner ruling (auto-design): every finding is fixed; none is accepted as a
limit. Each seed is a unit test in `ir/verify/seeds_more.rs`; all eight were
red against `d899d3f9` (the unchanged program verified clean and the seeded
plan verified clean too) and are green after the fixes.

| Finding | Fix | Seed tests |
|---|---|---|
| SR-011 | Only a transfer justifies an emptying of a live place: the place was handed over (transferred state), the graph transfers it at the site (move source, move-out place, a fill's `move_outs`), or the stored value, the returned value or the arm's own value moves it (`fill.moved`, literal fields and elements at any depth, a filled temporary included). A read never does; the read-based `consumed` set is removed | P08b: `Clear s` pushed onto `let n: i32 = i32(len(s));` (`missing drop`) |
| SR-012 | Branch facts are learned only for a local, parameter or temporary whose address the body never takes (computed once per body); every call forgets the facts of each place it receives as an argument, whatever the formal's mode (named, closure and receiver calls, at any depth), and a loan statement forgets the facts of its place. Global, environment and pointee facts are never learned, so no call can leave one stale | N6a: global flag written by `toggle()`; N6b: flag passed to a `borrow Flags` callee (`read after move`) |
| SR-013 | The no-work carve-out applies only to the emitter's own fallback shape: a fill inside an arm of a discarded struct conditional whose arms cannot be stored in the discard destination (an arm is a filled temporary or reads an owning place: `struct_arm_discard_safe` / `arm_roots_at_place`, recomputed from the graph). Only that site's own work is skipped; the sites nested in it are still walked and checked | N7: the three arm fills of `ok ? Pair { a: mkP().a, b: stringOf("y") } : Pair { … };` set to no work (`missing drop`) |
| SR-014 | `InitializerPlan::kept` is derived for every value the binding's expression can select: both arms of a conditional (recursively) and each element (and the fill) of an array literal, each as its member/constant-element chain down to its fresh root, where the selected position owns. Moved into `ir/actions/initializers/kept.rs` | N5: `let v1: str = flag ? mk().name : mk().tag;` and `let vs: str[2] = [mk().name, mk().tag];` with their clears removed (`missing source emptying`) |
| SR-015 | A `borrow T?` out-slot's value is the caller's: a release of it that the same site does not follow with a store into it is `double release`; `slot = null` (release plus store) stays legal | N3a: out-slot released at the return |
| SR-016 | A block the walk reaches that the plan marks unreached is `invalid cleanup continuation` (the emitter would not write it) | the entry block of `t::one` marked unreached |

Design note (SR-012): the ruling names local and parameter roots; compiler
temporaries keep facts too, under the same address-taken and passed-to-call
exclusions, because a temporary is frame storage only the body's own
statements write (the `(c ? b : makeBox()).v` loop shapes branch on a
temporary holding `c`).

### Correctness re-review of d899d3f9 (folded into this round)

| Finding | Fix | Seed tests |
|---|---|---|
| RV2-001 | Branch facts left the work-list key: the paths that reach one cursor and continuation are joined and keep only the facts they all agree on (intersection), so the walk is bounded by program points. Where joining paths disagree on a fact, each place may keep its whole states under up to eight conjunctions of facts (each disagreeing fact alone and with the facts both paths share; a path contributes its states when its facts include the conjunction, none when they contradict it, or its own recorded state) (`Places::join_paths`); a write to the place, or to a fact's place (the SR-012 rules), drops them, and a read guarded by facts (a `?:` side, a `&&`/`||` right side, plus the path's own facts) intersects the states of every conjunction it implies. Without the split the 14 correlated-guard shapes of the first round (`(c ? b : makeBox()).v`) would report again | `ir_verifier_impl_test::should_keep_the_branch_facts_of_a_state_machine_bounded`: a `while` loop around a 16-clause `switch` with a different `bool` parameter tested per clause verifies within 60 s and at most 8x the 8-clause cost; the 16-clause program compiles in 0.03 s / 18,672 KB with the debug `clc`. The reviewer measured the old code at `d899d3f9`: the 12-case switch machine took 3.6M steps, 350 s and 5.9 GB; the current walk (fact partitions, round 4) takes 1,059 steps and 0.11 s at 16 cases and 3,107 steps and 0.31 s at 48 (reviewer's measurement) |
| RV2-002 | Every nested fill is found in the graph's operand tree (`for_each_operand`): a `Materialize` of an owned value, or one whose `move_outs` include an owned place, needs a planned entry (`missing source emptying` when it moves sources, else `missing drop`) | `eat(Pair { a: s, b: t })` with both field fills' entries removed |
| RV2-003 | **Not implemented in this round; owner ruling requested** (superseded: the bounded check landed later, see "Verifier: bounded independent initializer check") | none |
| RV2-004 | One body plan per prepared body; a mismatch is `invalid cleanup continuation` naming the first unmatched body | the last plan body popped |
| RV2-005 | Covered by the SR-012 rules: a `bool` passed to a `borrow` formal is an argument (its facts are forgotten at the call; the lowering passes it by address, so it never keeps a fact), and a place whose address is taken (`unsafe &flag`) never keeps a fact | the flag lent to `clear(borrow b: bool)`; the flag written through `*p` |
| RV2-006 | Reachability for the expected exits and the planned cleanups is computed from the graph (entry, and each deferred body from its own entry); a graph-reachable block the plan marks unreached is `invalid cleanup continuation` | the SR-016 seed |
| RV2-007 | Coverage seeds: C2 (the lowering lost the loop initializer scope's markers and exit records, so nothing is planned or expected and the owner is still live at the path end: `missing drop`), and A1 (`hold<String>` keeps the emptying of `x` but loses the store into `y` and `y`'s drop) | both were already caught by d899d3f9; added as regression coverage, not as red seeds |

RV2-003 estimate: the planner's initializer walk is about 2,050 lines
(`walk.rs` plus `walk/`). An independent derivation needs its own
classification of every fresh owned value by context (argument mode,
literal component, projection base, conditional arm, the binding's own
value, view retention), its own callee and mode resolution from sema
(`TypeTable::function`, qualified and imported names, methods, function
pointers, generic formals), and occurrence matching against the slots.
That is at least 450–600 lines plus tests, and it would largely
re-implement the walk's classification. Proposal: a bounded independent
check of about 150–200 lines. Every fresh owned call result, template or
owned literal in the initializer (numbered in source pre-order) that is
not the binding's own value, not a component moved into an enclosing
literal, and not an argument to a `take` formal known to own (from
`TypeTable::function`, not from `InitCall`) must have an `Owned` slot at
that occurrence that is released exactly once, unless the binding retains
views. This catches the review's seed
(`let n: i32 = size(stringOf("abc"));` with the slot and its release
removed). Its limits would be recorded in 03-03.

Seeds red against d899d3f9 (checked on a scratch export of d899d3f9 with only
the test hooks and the seed module added): the nested-fill, body-count,
borrow-formal and pointer-store seeds; C2 and A1 pass there (see above).

### Verifier reports and classification

Every report was a verifier false positive from the narrowed SR-011 rule
(the old rule accepted any read, so these transfers were never modelled),
fixed in the verifier; no plan defect, no change to emitted C.

| Sweep | Jobs | Class | Fix |
|---|---:|---|---|
| q1 | 484 (all `missing drop`) | an owned conditional's arm empties its own source (`let x: T = run ? a2 : b2;`, `keep<String>`): arm operations ran with no fill, so the arm's source was not a transfer | each arm runs with the fill of its own value (`SiteRun::arm_fill`) |
| q1 | (same jobs) | `return H { xs: [$"…"] }` empties the temporary the returned literal moves | a return hands over every place its owned value moves (`returned_moves`) |
| q1 | (same jobs) | an arm or literal field that is a filled temporary (`ok ? sink(s) : t`, `Box { name: sink(s), … }`, `guardnest`) | a filled temporary moves like the place it fills (`moving_places` covers `Materialize`) |
| q1 | (same jobs) | a discarded struct literal stored into the statement's destination empties its field temporaries (`mixedliteral`, `fixedfield`) | a `Discard` of a non-place value is a store of that value; a discarded place stays a read |

The 484 jobs re-run after each step: 484 → 60 → 4 → 0.

| Sweep | Jobs | Class | Fix |
|---|---:|---|---|
| qg (final chain 1) | 2 (+1 workspace test) | `read after move` in `spec.cpr.condcarrierloop::run`: an owner filled only under `g && c` and read under both; the first form of the RV2-001 split kept one fact per place, and the outer join with the `!g` path lost `c` | splits became fact conjunctions (above) |

### Evidence

Host, debug build in `build/tmp/host-target`; base = scratch export of
d899d3f9 built separately.

- Unit tests: `cargo test -p clc-front --lib` 523/523; the verifier modules
  40/40 (26 earlier, 8 round-2 seeds in `seeds_more.rs`, 6 re-review seeds
  in `seeds_review.rs`).
- `ir_verifier_spec_test` 26/26 in debug and in `--release`;
  `ir_verifier_impl_test` 3/3 (with the 16-clause state machine);
  `approved_corrections_spec_test` 43, `initializer_actions_spec_test` 15,
  `backend_boundary_spec_test` 67, `shadow_replay_spec_test` 8 (1 ignored),
  `conditional_projection_residue_spec_test` 230.
- `cargo test --workspace --no-fail-fast` with the verifier on: 5,998
  passed, 3 failed, 9 ignored, 489 s; the 3 failures are the
  `editor_sources_spec_test` host-environment failures (`vamos` not on
  PATH), unchanged; no `IR verifier` text in the log.
- Embedded-program sweep (shadow switch on, host, both helper modes): 10,520
  jobs, 0 reports. Corpus matrix (237 inputs, 4 profiles x both modes +
  JSON): 2,133 jobs, 0 internal errors. Generated fuzzer programs 0–255 x 4
  profiles x both modes: 2,048 jobs, 0 internal errors.
- Emitted C: `cdiff.py` d899d3f9 vs head over the 10,520 sweep jobs: 0
  differ (C bytes, status, stderr). Base = scratch export of d899d3f9 whose
  only edits are test-only hooks and the seed module (`cfg(test)`), built
  separately. The planner change only widens `InitializerPlan::kept`, which
  the backend does not read.
- Cost, debug `clc`, median of 3 (wall s / peak RSS KB), d899d3f9 -> head:
  `build/perf/g2/wrappers.clo` 22.28 / 413,764 -> 22.61 / 413,888 (+1.5 %);
  nested `defer` D=6 2.59 / 24,500 -> 2.61 / 25,256 (+0.8 %). The 16-clause
  state machine: 0.03 s / 18,884 KB at head.

Verifier limits now (03-03): storage reached through pointers other than
`&place` and the result, globals, closure environments and `for borrow`
aliases, and individual array elements; initializer obligations are checked
for consistency over the planner's records, not derived independently
(RV2-003, owner ruling pending at the time; superseded: the owner chose the
bounded check, see "Verifier: bounded independent initializer check"
below). Known limitations: unchanged (the verifier
runs only in debug builds and changed no emitted C).

## Verifier: bounded independent initializer check

Owner ruling on RV2-003: the bounded proposal, not a full re-derivation.
`ir/verify/init_exprs.rs` reads each module binding's expression with the
checker's types (`SemaOutput::expr_types`, `type_casts`) and the type table,
never the planner's walk or `InitCall`. A new entry point,
`verify::verify_program(loaded, sema, ownership, program, plan)`, runs it
before the existing checks; the debug driver and the unit-test helpers call
it. `verify::verify` keeps its signature (the specification suite calls it),
and the backend ALLOWLIST is unchanged (the driver reaches the verifier
directly, not through the backend facade).

Each fresh owned value (a call result, a template, an owned struct or array
literal) gets a fate from its context:
- **Bound**: the binding's own value, through `?:` arms, conversions and `unsafe`.
- **Moved**: a part of a literal whose destination owns.
- **Taken**: an argument to a `take` formal whose type owns. The callee comes
  from `TypeTable::function` through the module, its imports or a qualified
  name; a bare type-parameter formal is instantiated from the explicit type
  argument or the argument's checked type.
- **Retained**: a view field or element of the binding's value, or an argument
  lent to a call whose kept result may hold a view or pointer
  (`TypeTable::reaches_storage`).
- **Kept**: the base a kept projection reads (a view binding's `mk().name`):
  its slot is released once, or a retained slot holds it.
- **Lent**: everything else, which needs an `Owned` slot at its source
  pre-order position released exactly once. A lent literal may instead be
  released through its owned parts.

A field moved out of a fresh struct whose other fields own nothing leaves
nothing to release. Arguments of calls the table cannot name, formals that
depend on an uninstantiable type parameter, template placeholders and
lambda bodies decide nothing (03-03 lists these).

Seeds (`ir/verify/seeds_init.rs`), all red against b6015281 (a scratch
export with only the test hook and the seed module added) and green now:
`let n: i32 = size(stringOf("abc"));` with its owned slot and release
removed; `let n: usize = len($"ab{k}");` with its slot removed; `let n: i32
= width(P { a: stringOf("q") });` with the literal part's slot removed.

### Reports and classification

| Run | Jobs | Class | Ruling |
|---|---:|---|---|
| sweep r1 | 28 (14 programs) | lent arguments of a view-returning call the binding keeps (`view(stringOf(…))`, `toCString(…)`, `address(…)`, `pick(c ? stringOf(…) : maybe(…))`); kept projections of a fresh literal (`Grid { … }.rows[0][0]` into a `str`), whose kept element is `Retained`; a field taken from a struct whose other fields own nothing (`consume(mkBox().name)`) | verifier false positives, fixed (Retained/Kept fates, residual rule); 28/28 clean on re-run |
| workspace | 1 test | `initializer_actions_spec_test::an_unbound_borrow_inside_a_consumed_initializer_argument_keeps_its_known_leak`: `let n0: i32 = consume(copyTok(tok(1)));` reports `missing drop in spec.initactions.unbound::n0 at initializer 4 slot 0`. `tok(1)` is lent to `copyTok` and the plan has no slot for it | **real plan defect, documented: issue #110** (known-limitations row "A module-level initializer that passes a `take` argument computed from a temporary it only reads …"). The spec test pins the leak. Owner ruling: exempt exactly this shape, do not fix #110 in this phase (see below) |

### The #110 exemption (owner ruling)

Fixing #110 would change emitted C outside the approved corrections and a
spec test's pinned output, so the check exempts exactly the documented
shape: inside a module initializer, a fresh owned value lent with no mode or
`const` to a call whose result is itself passed to an owning `take` formal.
The exemption holds only while the plan has the shape the planner produces
for it today: the lent value has no slot at all, and the outer `take`
argument is pinned in an `Adopted` slot. A value the plan does slot there
must still be released exactly once, and a literal lent there with no slot
is still checked through its parts when the pin is missing. Controls
(`ir/verify/seeds_init.rs`, `String` stand-ins for the spec's `Tok`):
`let n1: i32 = size(copy(stringOf("b")));` plans both values as `Owned`
and released (not like #110), and dropping the inner value's slot is
reported as `missing drop`; in `let n0: i32 = consume(copy(stringOf("a")));`
(the #110 shape), dropping the pinned `take` argument's slot makes the shape
no longer hold, and the unslotted inner value is reported as `missing
drop`. Neither control is planned like #110 today, so the exemption was not
widened.

### Evidence

Host, debug build in `build/tmp/host-target`; base = b6015281 export built
separately (its only edits are `cfg(test)`).

- Verifier unit tests 45/45 (`cargo test -p clc-front --lib verify`),
  including the three seeds and the two #110 controls;
  `initializer_actions_spec_test` 15/15.
- With the #110 exemption: embedded sweep (shadow on, both modes): 10,520
  jobs, 0 reports. Corpus (4 profiles x both modes + JSON): 2,133 jobs, 0
  internal errors. Fuzz 0–255 x 4 profiles x both modes: 2,048 jobs, 0
  internal errors.
- `cargo test --workspace --no-fail-fast`: 6,003 passed, 3 failed, 10
  ignored, 491 s; the 3 failures are the host-environment
  `editor_sources_spec_test` failures (`vamos` not on PATH); no `IR
  verifier` text in the log. (Before the exemption the #110 test was a
  fourth failure.)
- Emitted C: `cdiff.py` b6015281 vs head, 10,520 jobs, 0 differ (before
  and after the exemption).
- Cost, debug `clc`, median of 3, b6015281 -> head: `wrappers.clo` 22.81 /
  414,116 KB -> 22.63 / 413,852 KB (within noise); nested `defer` D=6 2.58 ->
  2.70 s.

Known limitations: unchanged (#110 stays as documented; the verifier
exempts exactly its shape, per the owner ruling).

## Verifier review fixes, round 3

The semantics re-review of `d899d3f9..34d0a3a1` closed SR-011 (reads),
SR-012 (across statements), SR-014, SR-015 and SR-016, and confirmed that
the #110 exemption is no wider than its shape. The correctness re-review
closed RV2-001 to RV2-007 and confirmed test integrity (17 of the 19 round-2
seeds red at `d899d3f9`; C2 and A1 are coverage seeds). Owner ruling: fix
every open finding.

| Finding | Fix | Seed or test |
|---|---|---|
| SR-013 | The no-work carve-out now also requires the fill to lie in a `?:` arm or the right side of a `&&`/`||` at or below the discarded arm (`SiteRun::guarded_within_arm`), mirroring the emitter's fallback (`emit_guards` writes an arm's own fills and only hoists the drops of nested selections) and the planner's expression fills | `WRITTEN_ARMS` now has the reviewer's N7 shape (`ok ? Pair { a: mkP().a, b: stringOf("y") } : Pair { a: stringOf("x"), b: stringOf("z") }`, else arm a filled temporary) with the then arm's nested fills set to no work; `dis` (#312 shape) with the then arm's own fill (`[0,1,1]`) set to no work |
| SR-017 | An emptying is accepted only when, after every source the site hands over is marked (the stored value's moves, the graph's transfers at the site, the places a returned value moves), no part under the emptied place is still live | `Clear p.a` widened to `Clear p` in `let t = p.a;`, `let t = c ? p.a : stringOf("y");`, `return p.a;` and `let q = Pair { a: p.a, … };` |
| SR-018 | A statement's written and passed places forget their facts before the statement reads anything (statements, branch and switch terminators, the return) | F7 inside the branch, its `?:` form, and the joined form after the branch |
| SR-019 | Dot calls: `init_exprs` resolves a dot call by name to a module or imported function with the receiver first, except a call through a function-typed field of the receiver or a dot intrinsic (now excluded); 03-03 and the module comment say exactly that. The round-2 ledger's "owner ruling pending" is marked superseded | docs |
| RV3-001 | False positive from the round-2 guarded states (a loop around correlated `?:` selections). The per-place conjunctions depended on the order paths arrived in and pruned entries that later arrivals needed; a group form fixed the order but was slow (71 s for 32 owners) and still lossy. Replaced by bounded fact partitions: under each work-list key (cursor and continuation, still without facts) at most 16 partitions, each with the facts all its paths share and its own place states; a path joins the partition with its facts, past the bound the most specific partition whose facts it carries, or the two partitions that agree most on their newest facts merge and keep the facts they share. Reads use only their partition's facts; the SR-012/SR-018 rules apply to each path's facts unchanged | `ir_verifier_impl_test::should_verify_correlated_selections_in_loops_clean` (the reviewer's program, 4-deep nesting, `for`, and `do` with `&&`/`||`); probes also clean: 3-deep `while`/`for`/`do`, `&&`/`||` guards in `while`/`for`/`do`, 2, 8 and 32 owners, the 16-clause state machine |
| RV3-002 | `verify_program_with_fault` runs the initializer check before the forced fault; the driver's forcing path calls it | driver |
| RV3-003 | `ir_verifier_impl_test::should_check_initializer_expressions_in_the_driver_entry_point`: an initializer program (lent, taken and view-kept owners) verifies clean through `verify_program`, and the lent owner's slot and release removed is `missing drop` in `impl.verifyinit::n`. `ActionPlan::initializers_mut`, `InitializerPlan::slots_mut` and `releases_mut` became `#[doc(hidden)] pub` for it (the backend facade is unchanged) | impl test |

All nine new seeds (`seeds_third.rs` and the updated `WRITTEN_ARMS`) are red
at `34d0a3a1`, checked on a scratch export with only the test hook and seed
modules added, because the seeded plan verifies clean. Three SR-017 seeds
first read `p.b` afterwards, which `34d0a3a1` already caught as a later read;
those reads were removed so each seed tests the emptying alone. The base
debug compiler reports the RV3-001 program (`read after move in t::g at
block 12 statement 0`); head verifies it clean.

### Reports and classification

| Run | Jobs | Class | Ruling |
|---|---:|---|---|
| probes (per-place conjunctions) | 3-deep selections in `while`/`for`/`do` | arrival-order-dependent conjunctions: entries pruned as uninformative at an early join were missing when a later arrival differed | verifier false positive; the conjunction design was replaced |
| probes (per-place groups) | `rv3`, 3-deep, 2–32 owners | groups merged lossily past their bound once older facts were evicted; 32 owners took 71 s | verifier false positive and cost; replaced by fact partitions |
| final chain | 0 | none | — |

No report was a plan defect; no emitted C changed.

### Evidence

Host, debug build in `build/tmp/host-target`; base = `34d0a3a1` export
(only `cfg(test)` edits) built separately in debug and release.

- Unit tests: `cargo test -p clc-front --lib` 536/536; the verifier
  modules 53/53 (including the 9 new seeds).
- `ir_verifier_spec_test` 26/26 debug and `--release`;
  `ir_verifier_impl_test` 5/5; `approved_corrections_spec_test` 43,
  `initializer_actions_spec_test` 15, `backend_boundary_spec_test` 67,
  `shadow_replay_spec_test` 8 (1 ignored).
- `cargo test --workspace --no-fail-fast`: 6,013 passed, 3 failed, 10
  ignored, 492 s; the 3 failures are the host-environment
  `editor_sources_spec_test` failures (`vamos` not on PATH); no `IR
  verifier` text.
- Embedded sweep (shadow on, both modes): 10,530 jobs, 0 reports (final
  binary, after the `work.rs` split). Corpus (4 profiles x both modes +
  JSON): 2,133 jobs, 0 internal errors. Fuzz 0–255 x 4 profiles x both
  modes: 2,048 jobs, 0 internal errors.
- Emitted C: `cdiff.py` 34d0a3a1 vs head over the 10,530 sweep jobs: 6
  differ, all from the three new correlated-selection programs of
  `ir_verifier_impl_test` in both helper modes, where the base debug
  compiler exits 101 on the RV3-001 false positive and writes no C; for all
  six, head's C is byte-identical to the base release build's (which skips
  the verifier). Every other job is identical in C bytes, status and
  stderr.
- Cost, debug `clc`, median of 3, 34d0a3a1 -> head: `wrappers.clo` 22.66 /
  413,560 KB -> 22.68 / 414,192 KB; nested `defer` D=6 2.62 -> 2.58 s;
  probes at head: 32 owners 1.99 s / 33,468 KB, the 16-clause state machine
  0.09 s.

Known limitations: unchanged.

## Verifier review fixes, round 4

The semantics re-review of `eacbf0cb` closed SR-017, SR-018, SR-019, and
SR-013 for the N7 shape; the correctness re-review of `eacbf0cb` came back
clean. Owner rulings: fix the critical and both major findings; the planner
mirrors the emitter where they disagree (#312 class; fixing #312 itself is
not approved in G2).

| Finding | Fix | Seed or test |
|---|---|---|
| SR-020 (critical) | Past the partition bound, `merge_closest` merged the best-scoring pair, which need not include the arriving path; the new partition stayed in the work list's states and was never queued, so its path went unwalked. `work.rs` now folds the arriving path into the partition that agrees most with its newest facts (that partition keeps only the shared facts and is always queued). Every branch of `Work::add` was audited: a path joins exactly one partition, and that partition is queued whenever its states or facts change; the guarantee is stated in the code comment and in 03-03 | `work::tests::every_added_path_is_walked` (1, 16, 17 and 40 single-fact paths at one cursor; every path's states reachable through `next()`); `seeds_fourth`: a spurious release of `s` in arms 0, 15, 16, 17, 18, 19 of a 20-arm `if`/`else if` chain and in arms 0, 15, 16, 19, 20, 23 of a 24-arm chain is reported; `ir_verifier_impl_test::should_verify_a_long_if_chain_in_bounded_work` (12 vs 24 arms, within 60 s and at most 8x) |
| Termination | The reviewer noted no termination argument; with SR-020's fix, a fold that merges two partitions freed a slot a later path could refill, so "facts only shrink" did not hold. A key now starts no new partition once it has folded a path. Then each key changes finitely often: at most 16 creations, every fold removes at least one fact (the path does not carry all of the chosen partition's facts, or it would have joined it), every merge removes a partition, every join grows place states in a finite lattice; every queue entry follows a change. Stated in `work.rs` and 03-03 | all probes and suites below |
| SR-021 | The carve-out walked past a `Materialize` whose value is the guarding `?:`; the emitter's fill writes that `?:` through its branch store | `seeds_fourth`: S5 (`a: eat(c ? stringOf("p") : stringOf("q"))`) with either inner arm's fill set to no work is reported |
| SR-022 | Planner and emitter disagreed for a `?:` that is a literal field of a discarded unsafe arm (S1) and for one under a call there (S6): the planner planned stores the emitter's fallback never writes. One rule now defines "unwritten": `ir::guard_unwritten_fills` models the emitter's guard walk (a reached materialization is written with everything nested in it; a `?:` evaluates only its condition; `&&`/`||` only the left side; carried effects are written; every other operand is evaluated). The planner's skipped fills (`plan_discard`) and the verifier's carve-out (`SiteRun::unwritten`, on the graph) both use it; the emitter is unchanged | S1 and S6 added to `shadow_replay_spec_test` `EMBEDDED`: at `eacbf0cb` both report shadow differences (S1: planned releases at `[0,1,0,1]`, `[0,1,0,2]` not written; S6: three), in both helper modes; at head they agree |

Further probes of the unwritten rule, with the shadow comparison on in
both helper modes: 24 discarded unsafe conditionals combining a projected
`?:`, a `?:` under a call, nested `?:`, a `?:` in a literal field's own
literal, a template placeholder, `&&` and `||` conditions with calls on
either side, an array literal element, a plain call arm, and an unsafe
else arm. All 48 runs agree and verify clean; no further disagreement was
found.

The emitter (`clc-cbackend`) is untouched: the shared rule lives in the
front end and is used by the planner and the verifier only, so no facade or
ALLOWLIST change was needed.

All new seeds (`seeds_fourth.rs`, the `Work` test) are red at `eacbf0cb`,
checked on a scratch export with only the test modules added.

### Reports and classification

No verifier report and no shadow difference arose in this round's runs; the
only disagreements found were S1 and S6, classified above as planner
defects mirroring the emitter (#312 class) and fixed in the planner with
emitted C unchanged.

### Evidence

Host, debug build in `build/tmp/host-target`; base = `eacbf0cb` export built
separately (its only edits are `cfg(test)`).

- Unit tests: verifier modules 57/57 (`cargo test -p clc-front --lib
  verify`), including `seeds_fourth` and the `Work` test.
- `ir_verifier_impl_test` 6/6; `shadow_replay_spec_test` 8/8 (1 ignored)
  with S1 and S6.
- `cargo test --workspace --no-fail-fast`: 6,018 passed, 3 failed, 10
  ignored, 519 s; the 3 failures are the host-environment
  `editor_sources_spec_test` failures (`vamos` not on PATH); no `IR
  verifier` text and no shadow difference in the log.
- Embedded sweep (shadow comparison on, both helper modes): 10,534 jobs, 0
  reports, 0 shadow differences. Corpus (4 profiles x both modes + JSON):
  2,133 jobs, 0 internal errors. Fuzz 0–255 x 4 profiles x both modes:
  2,048 jobs, 0 internal errors.
- Emitted C: `cdiff.py` eacbf0cb vs head over the 10,534 sweep jobs: 0
  differ (C bytes, status, stderr).
- Cost, debug `clc`, median of 3, eacbf0cb -> head (the host was shared with
  a running review): `wrappers.clo` 23.19 / 413,736 KB -> 24.15 / 413,896 KB
  (+4 %); nested `defer` D=6 3.02 -> 3.00 s. Probes at head: 32 owners
  1.68 s / 31,492 KB, the 16-clause state machine 0.08 s, the 24-arm chain
  within the impl test's bound.

Known limitations: unchanged.

## Approved correction #322

Owner ruling: #322 is approved for correction in this change. In a generic
body, a discarded struct conditional whose arm reads a `T` place chose the
safe discard path at `T = String`, because the emitter's
`arm_roots_at_place` tested `needs_drop` on the unsubstituted `T`, which is
never droppable. So the arm moved the caller's `x` into the discard
destination and released it, and `return x` returned an emptied value. The
fix substitutes the type first (`needs_drop(&self.substitute(&value.ty))`).

| Change | Why | Proof |
|---|---|---|
| `function.rs` `arm_roots_at_place` substitutes | the approved correction: an owning instance's `T` place is an owning place, so the statement takes the read-only fallback, as the same function written with the concrete type does | the two generic cases in `approved_corrections_spec_test` (red at `6813446f`) and the concrete control |
| `discards.rs`, `conditionals.rs` (`ArmDestination.literal_local`) | a generic instance at a duplicable `T` takes the safe path, which stores the chosen arm into the destination (`emit_struct_conditional_assign`): a literal arm that needs stores is built field by field in an arm local, and an owned conditional field saves the field, moves its chosen arm in, and releases the save. The plan had only the destination's release | `g.clo` shadow differences at `6813446f`: 9 in `dis<String>`, 6 in `dis<i32>`; with these changes, 2 in `dis<i32>`; with the manifest fix below, 0 |
| `function.rs` `emit_struct_conditional_assign` | shadow recording of each arm under its arm path at the conditional's own site; writes no C | as above |
| `ir/shadow.rs` `push_arms` | manifest double attribution, not a planner defect: for arm `[0,1]` of the discarded conditional, the walk listed every planned site in the arm whose owner lies outside it, which included the fills inside the nested field conditional `[0,1,1]`'s arms. The nested conditional's own `push_arms` then listed them again under `[1,1]`/`[1,2]`. Sites inside a nested conditional's arm now run only with that arm, as `push`'s `in_arm` already did for a site's own conditionals | the last 2 differences (`Release Temp(0)`/`Temp(1)` planned twice, written once) are gone; the g.clo shapes in `shadow_replay_spec_test` `EMBEDDED` (25 shadow lines at `6813446f` per helper mode, 0 at head) |

### Audit of the discard decision path

`struct_conditional_discard_safe`, `struct_arm_discard_safe` and
`discard_arm_needs_dest` reach a type test only through
`arm_roots_at_place`, whose single `needs_drop` (the `Place` case) is the
fixed call; every other case recurses on structure. The struct-conditional
callees (`emit_struct_conditional_assign`, `emit_struct_value_store_arm`,
`struct_literal_needs_stores`, `emit_struct_literal_fields`,
`emit_fixed_array_conditional_discard`, `emit_fixed_array_arm_source_move`)
and the discard helpers in `guards.rs` (`emit_discard_effects`,
`emit_statement_discard_fill`) substitute before `needs_drop`, or receive a
substituted type. No other unsubstituted `needs_drop` or `duplicable` call
is on this path.

One other unsubstituted test sits on the discard path:
`Statement::Discard` checks `value.ty.is_fixed_array()` before substituting.
A discarded `ok ? mk<T>(y) : x;` at `T = String[2]` therefore takes the plain
`(void)(…)` form while the planner plans the fixed-array discard (4 shadow
differences, already present at `6813446f`). The C is valid and the run
is correct under ASan. Substituting would change the C of generic
fixed-array instances, which no ruling approves, so it is filed as #323
together with a non-generic disagreement found by the same probes: a
returned literal with an owned fixed-array field (`return W { v: v, … }`,
`v: String[2]`), where the emitter releases the empty `__cl_ret.v` and the
plan does not list it.

### Probes

Shadow comparison on, both helper modes, each program built with
`-fsanitize=address,undefined` and run (LeakSanitizer on) over all eight
`ok`/`c`/`d` combinations. Nine shapes, each at `T = String`, `i32` and a
struct with an owned field, plus a concrete twin of each:

- the #322 shape;
- a nested conditional arm;
- a nested field conditional;
- a call arm;
- a call inside a field conditional's arm;
- a nested conditional with a call arm and a literal arm;
- a place arm of `W<T>`;
- a literal written out of declaration order;
- nested conditionals on both sides.

All 108 compile runs agree and verify clean, every run returns the
caller's `x` intact, and there are no sanitizer reports. The same nine
shapes at `T = String[2]` and `i32[2]` agree too, except the two
pre-existing #323 shapes. The generic `String` and struct instances print
exactly what their concrete twins print. That includes the #312 skips,
because both now take the fallback. The generic `i32` instance evaluates
every arm, while its concrete twin skips calls inside a nested arm or a
conditional field (the #312 fallback through a materialized arm, C
unchanged from base; noted on #312, and the known-limitations row is
corrected).

### Evidence

Host, debug build in `build/tmp/host-target`. The base is a `git archive`
of `6813446f`, built separately in `build/tmp/base322-target`.

- `cargo test --workspace --no-fail-fast`: 6,021 passed, 3 failed, 10
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). The log has no `IR verifier` text and no
  shadow difference.
- `approved_corrections_spec_test` 46/46, `ir_verifier_spec_test` 26/26 (also
  26/26 with `--release`), `ir_verifier_impl_test` 6/6,
  `backend_boundary_spec_test` 67/67, `clc-front` lib 540/540, and
  `shadow_replay_spec_test` 8/8 (1 ignored), 9/9 with `--include-ignored`.
- Embedded sweep (shadow comparison on, both helper modes): 10,542 jobs, 0
  reports, 0 shadow differences. Corpus (4 profiles x both modes + JSON),
  shadow on: 2,133 jobs, 0 internal errors. Fuzz 0–255 x 4 profiles x both
  modes, shadow on: 2,048 jobs, 0 internal errors.
- `make emission-diff BASE=6813446f`: 2,133 jobs identical, 0 panics.
- Emitted C, `cdiff.py` `6813446f` vs head over the 10,542 sweep jobs: 2
  differ, both the new `EMBEDDED` g.clo program, one per helper mode. Only
  `dis<String>` and `dis<Box>` change: the safe store into the discard
  destination, which moved and freed `x` and `y`, becomes the read-only
  fallback their concrete twins take. `dis<i32>` is byte-identical. This is
  the approved correction.

Known limitations: the #312 row in `docs/known-limitations.md` and its site
summary are corrected. A call inside an arm that is itself a conditional is
skipped too, and at a generic instance the rule follows `T`. #322 itself
needs no row.

## Review fixes after #322

The final semantics review of `1b95bf1e` confirmed #322 and the `push_arms`
skip, and left SR-025 (fix), SR-026 (mirror) and #323 (mirror). Owner
rulings: emitted C must build under the strict flags, so SR-025 changes the
marker only where GCC warns. SR-026 and #323 are mirrored in the plan with
no C change, #323 stays open as a cleanup, and a shape that cannot be
mirrored without encoding something unsound stops and is reported.

| Finding | Fix | Proof |
|---|---|---|
| SR-025 | `emit_place_use_marker` wrote `if (sizeof(x)) { }` for a place arm of the guards-only discard fallback. On a fixed-array parameter, which is a pointer in C, that fails `-Werror=sizeof-array-argument`, at generic `String[2]` instances (after #322's fallback) and in concrete `String[2]`/`i32[2]` code (already at base). An unprojected, non-pointer `Param` place of fixed-array type is now marked through its address (`sizeof(&x)`), as the parameter markers are. Every other marker is unchanged | generic and concrete reproductions build under `-std=c99 -Wall -Wextra -Werror` with ASan/UBSan (base: fail); the C diff below |
| SR-026 | A returned owned struct conditional (`exits.rs`) planned its literal arms as plain source clears. The emitter's `emit_conditional_move_arm` builds each literal arm in an arm local with `emit_struct_literal_fields`, and an owned `?:` field saves the field, moves its arm in and releases the save. The return path now sets `literal_local`, and the `literal_local` branch of `leaf_arms` addresses the field work to the arm local, `Pointee(arm site)`, which the verifier does not track. Addressing the destination instead, which the discard path did, is unsound on a return: the field ops then release and re-store the tracked result, and the verifier reports a missing drop (`W<String[2]>`) | `EMBEDDED` `return_conditional_field` (1 difference per mode at `1b95bf1e`, 0 at head) |
| #323, returned literal | A returned literal that needs stores (`emit_struct_literal_return`) is built in the result variable or a `__cl_return` local, field by field. The plan listed only source clears, so an owned `?:` field's save release and a fixed-array field's release of its empty storage were unplanned (with or without a result variable, and not only for fixed-array fields). The plan now uses `plan_literal_fields_at` into the literal's own storage, `Pointee(value site)`. The recorder spells that storage as that `Pointee` (the `__cl_return` local and the result variable's field projections) instead of skipping the local's releases or printing raw text; no C changes. Nested literal elements of such storage are stored field by field too (`plan_array_elements` with no element place, only when the whole is untracked statement-local storage) | `EMBEDDED` `return_fixed_array_field` (1 difference per mode at base, 0 at head); the `mkGrid` program in `approved_corrections_spec_test`, which the skip had hidden |
| #323, generic discard at a fixed-array `T` | `discard_has_destination` now applies the emitter's test: a call or conditional takes a fixed-array destination by its unsubstituted `value.ty`, named #323 in the comment. So `ok ? mk<T>(y) : x;` at `String[2]` is planned as the plain discard the emitter writes | `EMBEDDED` `discard_generic_fixed_array` (4 differences per mode at base, 0 at head) |

### Shapes that cannot be mirrored soundly (stopped, reported)

- **Assigned conditional with a literal arm that has a fixed-array field**
  (`f = ok ? FA { xs: arr("a"), … } : …`, a conditional argument, `let pick =
  ok ? Grid { cells: [...] } : …`), already at base. The emitter builds the
  arm in `__cl_arm` and releases the local's empty field. The plan stores the
  fields into the destination place (`f.xs`), and the verifier relies on
  that release.
  - Re-addressing only those releases to the arm local makes the verifier
    report a live overwrite.
  - Addressing all of the arm's field work to the arm local, as on the
    return path, mirrors the emitter. But it also mirrors a real
    use-after-free, filed as #324:
    `p = ok ? Pair { a: c ? p.a : note("x"), … } : …` saves `p` whole, moves
    `p.a` into the arm, then releases the save, which still holds the old
    `p.a`. The verifier then reports a read after move.
  - Both attempts are reverted. The differences remain, and they are
    recorded under #323.
- **A fixed-array return of literal elements that need stores**
  (`return [H { xs: [...] }, …]` with a result variable), already at base.
  The emitter releases each element's empty field in `__cl_ret[i]`. Planning
  field work against the caller's result claims the tracked result is
  released, and the verifier reports a missing drop, so it is not planned.

These are new disagreements in the sense of the G2 entry condition in
`99-execution-plan.md`, so that condition is open again until they are
mirrored or ruled on.

### Probes

Shadow comparison on, both helper modes, each program built with `-std=c99
-Wall -Wextra -Werror -fsanitize=address,undefined` and run with leak
checks:

- **Review shapes:** the five review shapes (`dis`, `both`, `shown`, the
  SR-025 discard, and the SR-026 return made generic) at `String`, `i32`,
  `Box`, `String[2]` and `i32[2]`, plus concrete twins. All 50 programs
  agree, build and run clean, and every generic program prints what its
  concrete twin prints.
- **Returned and assigned struct conditionals:**
  - returns: with cleanup, nested arms, fixed-array fields, nested
    literals, generic at four instances;
  - stores: element and field stores, a conditional argument;
  - returned literals with and without a result variable;
  - nested literal arrays.

  All agree except the shapes listed above. The #324 workaround
  (`clone(p.a)`) agrees and runs clean.

### Evidence

Host, debug build in `build/tmp/host-target`. The base is a `git archive`
of `1b95bf1e`, built separately.

- `cargo test --workspace --no-fail-fast`: 6,021 passed, 3 failed, 10
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). The log has no `IR verifier` text and no
  shadow difference.
- `approved_corrections_spec_test` 46/46, `ir_verifier_spec_test` 26/26
  (also 26/26 with `--release`), `ir_verifier_impl_test` 6/6,
  `backend_boundary_spec_test` 67/67, `clc-front` lib 540/540, and
  `shadow_replay_spec_test` 8/8 (1 ignored), 9/9 with `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,548 jobs, 0 reports, 0
  shadow differences. Corpus (4 profiles x both modes + JSON), shadow on:
  2,133 jobs, 0 internal errors. Fuzz 0–255 x 4 profiles x both modes,
  shadow on: 2,048 jobs, 0 internal errors.
- `make emission-diff BASE=1b95bf1e`: 2,133 jobs identical, 0 panics.
- Emitted C, `cdiff.py` `1b95bf1e` vs head over the 10,548 sweep jobs: 0
  differ.
- In the probe programs, the C changes only where the base failed the
  strict build. Each change is the `sizeof(&x)` marker:
  - the generic and concrete SR-025 reproductions;
  - `dis`, `both`, `shown` and `sr25` at generic `String[2]`, and at
    concrete `String[2]`;
  - `dis` and `both` at concrete `i32[2]`.

Known limitations: a row and a site entry for #324, a use-after-free this
work exposed. SR-025 had no row and needs none now that it is fixed. The
remaining plan/emitter disagreements are internal to the debug-build
comparison and do not change what a program does.

## Remaining disagreements

The two plan/printer disagreements left at `b51571a4` are resolved without a
C change. They are (A), an assigned or argument conditional whose literal
arm has an owned fixed-array field, and (B), a fixed-array return of
literal elements that need stores. The plan now states what the emitter
does, and the verifier checks it soundly. The #324 family keeps today's plan,
and the verifier is strict on it.

### Model

The emitter builds a literal with no place of its own in statement-local
storage: an arm local (`__cl_arm`), a return local (`__cl_return`), the
result variable, a discard destination, or the element of a fixed-array
result it writes in place. That storage is now its own tracked owner.

| Part | Change |
|---|---|
| Plan, fields | `plan_literal_fields_at` addresses a place-less literal field by field at each field's operand site (`Pointee(field site)`); a staging slot is still addressed whole. `plan_array_elements` addresses each element of such storage at its own site, and a literal element of it, the caller's result included, is stored and then built field by field |
| Plan, arms | A literal arm of a saved store whose fields do not read the destination, and a literal arm the per-arm struct store or a returned conditional builds, is built field by field in its arm local and then moved into the destination whole: the destination store comes last. `ArmPlan::destination_store` names that store for the planner's manifest and the verifier |
| Plan, returns | A returned literal stored field by field stores its own storage first, so its operand's fills run where the literal starts. This also fixes a generic returned literal with a pinned `T` field (`return W<T> { v: x, xs: one("g"), … }`), which disagreed in order at `b51571a4` |
| Recorder | A field of an element of the result variable (`__cl_ret[0].xs`) is that element's storage (instrumentation only) |
| Verifier, storage | New root `Built(path)` for a `Pointee` at a struct literal or one of its fields (not at a raw dereference or projection, which keeps its untracked pointee meaning). It has the literal's or field's type, so recipes are checked, and it is forgotten at statement end like a save |
| Verifier, hand-over | When a built arm is stored into its destination, the destination's fields take the built fields' states and the built storage is left moved |
| Verifier, saves | An arm's emptying of a lent copy whose old value a live save of the statement holds is a `double release`. A `take` that consumes part of the saved value is a fill's work and is not affected |

### The #324 family (stopped)

A faithful mirror of (A)'s arm-local model includes #324 wherever a field
of a literal arm reads the destination. The plan therefore keeps today's
destination-place model for those arms (`value_reads_base`), and adds no
exemption. These programs are already wrong at run time; release-build C
under ASan shows a heap use-after-free for each:

| Program | Shape | At `b51571a4` and at head | A plan mirroring the emitter |
|---|---|---|---|
| `u1` | `p = ok ? Pair { a: p.b, b: note("y") } : …` | debug compile: `IR verifier: read after move` | `double release` |
| `u3` | `f = ok ? FA { xs: f.xs, s: note("y") } : …` | debug compile: `read after move` | `double release` |
| `u2`, `wr1` | `p = ok ? Pair { a: c ? p.a : note("x"), b: … } : …` | 2 shadow differences (plan restores the save, emitter moves `p.a`) | `double release` |
| `wrestore` | the same, with `o.p` and `q = !ok ? q : Pair { b: c ? clone(q.a) : … }` | 2 shadow differences | `double release` |

The mirrored column was measured with the carve-out switched off in a
scratch build. Before the new save check, that verifier accepted all five,
which is why the check was added. With the carve-out on (the shipped plan)
the five keep their `b51571a4` behavior.

The emitter's C is unchanged everywhere: `make emission-diff BASE=b51571a4`
reports 2,133 identical jobs, the embedded C diff 0 of 10,556, and every
probe's C is byte-identical to `b51571a4`'s.

### Seeds (`seeds_built.rs`)

Five seeded defects, all red at `b51571a4`; the four tracking seeds also go
red with only the built-storage tracking switched off, and the save seed
with only the save check switched off:

- a built field released after its store reaches the destination as
  released: `read after move`;
- a second store into a live built field: `live overwrite`;
- a built fixed-array field released with the `String` recipe: `missing
  drop`;
- a literal element of a fixed-array result whose field is released with
  the `String` recipe: `missing drop`;
- a built arm that moves a field out of the saved destination: `double
  release`.

### Replay inputs

Added to `shadow_replay_spec_test` `EMBEDDED`, inputs only. Each differs at
`b51571a4` (shadow differences per helper mode) and agrees at head:

- `stored_literal_arm_fixed_array_field`: 18;
- `fixed_array_return_literal_elements`: 3;
- `generic_return_literal_pinned_field`: 2;
- `built_literal_nested_arrays`: 12.

The #324 family does not agree and is not added.

### Probes

Shadow comparison on, both helper modes, strict ASan/UBSan builds:

- (A): `let`, assignment, nested literals, nested arms, field and element
  stores, conditional arguments, a loop, and a generic `W<T>` at `String`,
  `i32`, `String[2]` and `i32[2]`;
- (B): `H[2]`, `FA[2]` with cleanup, `Nest[1]`, and a generic `W<T>[1]`;
- returned literals with pinned generic fields;
- built literals with multi-extent arrays of call, conditional and literal
  rows (discard, arm local, return local and result variable);
- every probe from the two previous rounds.

All agree, build, run clean and match `b51571a4`'s C, except the five #324
programs above.

One regression found during this work was fixed before the checks: the
multi-extent `grid` field of `initializer_actions_spec_test`'s `mkNest`. Its
row releases named the whole field, which the typed built storage rejected,
so rows are now addressed at their own sites. The embedded sweep does not
extract that `format!`-built program; the workspace run caught it.

### Evidence

Host, debug build in `build/tmp/host-target`. The base is a `git archive`
of `b51571a4`, built separately.

- `cargo test --workspace --no-fail-fast`: 6,026 passed, 3 failed, 10
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). The log has no `IR verifier` text and no
  shadow difference.
- `approved_corrections_spec_test` 46/46, `ir_verifier_spec_test` 26/26
  (also 26/26 with `--release`), `ir_verifier_impl_test` 6/6,
  `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `clc-front` lib 545/545 (verifier modules 62/62), and
  `shadow_replay_spec_test` 8/8 (1 ignored), 9/9 with `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,556 jobs, 0 reports, 0
  shadow differences. Corpus (4 profiles x both modes + JSON), shadow on:
  2,133 jobs, 0 internal errors. Fuzz 0–255 x 4 profiles x both modes,
  shadow on: 2,048 jobs, 0 internal errors.
- `make emission-diff BASE=b51571a4`: 2,133 identical, 0 panics. Embedded C
  diff vs `b51571a4`: 0 of 10,556 differ.

Known limitations: the #324 row widens to a plain field that moves out of
the destination (`a: p.b`, `xs: f.xs`), which is the same use-after-free.
Nothing else changes.

## Approved correction #324

Ruling (auto-design, owner may veto): #324 is an approved correction in G2.
The plan cannot soundly mirror a use-after-free, and after the switch these
programs would either stop the debug verifier or need correct C.

Target behavior (spec 04 §3): in an owned struct conditional assigned to a
binding, the chosen literal arm reads the destination's old fields before
the old value is released, and every value is released exactly once.

### Change

| Part | Change |
|---|---|
| Emitter (`function.rs`) | The assignment records its destination (C text and place) while its arms are written. A literal arm built in `__cl_arm` takes the save again from the destination after its fields are stored and before the destination store (`__cl_save = p;`), when the literal moves storage overlapping the destination out (`literal_moves_from`): an owned field, nested literal field, array literal element or conditional-field arm naming the destination or one of its fields. The save then holds the destination's current value, the moved parts emptied by their own moves, and releases only what was not moved. No other C changes |
| Planner (`conditionals.rs`) | Every literal arm of a saved store is built in its arm local; the destination-place model kept for #324 arms last round is gone. An arm whose literal moves part of a non-element destination plans `SaveOld { slot: 0, target: destination }` before its destination store, with the same predicate as the emitter |
| Verifier | An arm's emptying of a lent copy whose old value a live save holds marks that save `STALE`. An arm's `SaveOld` of its own destination refreshes the enclosing site's save from the destination's current states (a lent copy becomes the save's own value, moved parts stay moved) and clears `STALE`. Releasing a `STALE` save is a `double release`. The check stays strict: a plan that moves out without the refresh is reported |

Shapes the language rejects need nothing: a pointer store whose arm moves
the pointee's field (`E10020`), a nested partial move (`E10026`), and an
owned module-level binding (`E11106`). An element destination cannot move
its own fields for the same reasons, so it takes no refresh.

### Emitted C

- `make emission-diff BASE=a1a74229`: 2,133 jobs identical, 0 panics.
- Embedded C diff vs `a1a74229`: 10 of 10,578 jobs differ, all of #324
  shape, the five new `EMBEDDED` programs in both helper modes:
  `assigned_arm_moves_destination_field` (u1) and
  `assigned_arm_moves_destination_fixed_array` (u3) stopped with the
  verifier's `read after move` at base (exit 101) and now compile;
  `assigned_arm_conditional_field_moves_destination` (u2),
  `assigned_arm_conditional_field_reads_destination` (wr1) and
  `assigned_arms_move_or_clone_destination_fields` (wrestore) gain one line,
  the save refresh, in the moving assignment.
- In the probes, the C changes by exactly one `__cl_save_N = <destination>;`
  line per moving arm and nothing else: u1, u2, u3, wr1, `wrestore` (only
  its moving assignment; its two `clone` assignments are byte-identical),
  nested arms, a whole struct field, a nested literal, array literal
  elements, a generic `W<T>` at `String`, `i32` and `String[2]`, a loop.
  A `clone` read and a consumed `take` of the destination, both already
  correct, are byte-identical.

### Tests

- `approved_corrections_spec_test`: the spec author's six #324 cases (five
  red at `a1a74229`, one `clone` control) pass; 52/52 in debug and
  `--release`.
- `shadow_replay_spec_test` `EMBEDDED`: u1, u2, u3, wr1 and `wrestore` added
  as inputs. Each differs at `a1a74229`: u1 and u3 by the verifier stop, the
  other three by 2 shadow differences per helper mode. All agree at head.
- `seeds_built.rs`: a #324 arm whose refresh is removed is reported as a
  `double release`. The earlier seed, a built arm that moves out of the
  saved destination without a refresh, is still reported, now at the
  save's release.
- Probes: all #324 shapes above, plus a `take` parameter destination, build
  under `-std=c99 -Wall -Wextra -Werror` with ASan and UBSan, run with leak
  checks clean, print the same in both helper modes, and agree with shadow
  on and no verifier report.

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,033 passed, 3 failed, 10
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). The log has no `IR verifier` text and no
  shadow difference.
- `approved_corrections_spec_test` 52/52 (debug and release),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `clc-front` lib 546/546 (verifier modules 63/63), and
  `shadow_replay_spec_test` 8/8 (1 ignored), 9/9 with `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,578 jobs, 0 reports, 0
  shadow differences. Corpus (4 profiles x both modes + JSON), shadow on:
  2,133 jobs, 0 internal errors. Fuzz 0–255 x 4 profiles x both modes,
  shadow on: 2,048 jobs, 0 internal errors.

Known limitations: the #324 row and site entry are removed. The defect is
fixed for every shape the language accepts.

## Review fixes after #324

The semantics review of `1b37e89d` found three defects (a #324 shape still
wrong at run time, built storage that can hide defects, a plan/emitter
ordering disagreement), and the memory-safety audit of `d67c0f4e..1b37e89d`
found two more. The owner ruled #325 an approved correction in the same
family and narrowed the #110 verifier exemption to its documented shape.

### #324 through a materialized conditional

`p = ok ? Pair { a: (c ? p : mkP()).a, b: note("y") } : …;` moved `p.a`
through a filled temporary (`__cl_tmp2 = p.a; p.a = NULL;`) and never took
the save anew, so the save's release freed the new `p.a` (release: heap
use-after-free; debug: `IR verifier: double release` at base and at
`1b37e89d`). The trigger recognized only a plain place or a field chain over
one.

### #325: an arm or a right side that lends the destination writably

`p = ok ? Pair { a: bump(p), … } : …;`, `p = ok ? rebuild(p) : …;` and the
unconditional `p = rebuild(p);` (with `borrow` callees rewriting `p.b`) were
double frees at base: the save is taken before the right side runs. The same
held for field and element destinations (`bx.p = rebuild(bx.p);`,
`xs[0] = …`, the run-time indexed `xs[i] = …` store through an address), a
method call (`p.bump()`), the destination's address in the right side
(`rawBump(&p)`), and a lambda with a `[borrow p]` capture called in an arm.

### One shared trigger

| Part | Change |
|---|---|
| Shared predicate (`front/src/ir/modifies.rs`, facade `backend::ir::arm_may_modify`, `ModifyFacts`, `stored_place`) | True when evaluating a value may change storage overlapping a destination: a move in a moving position (literal field or element, conditional arm, the value a materialization fills, a field or element of a materialized value), a `borrow` argument naming it, its address taken, or a `[borrow]` lambda capture of it. A `take` argument is not counted (its move-out already empties the saved range), and neither is a copy, a `const` or plain lend, or a read-only capture. Places compare by base, fields and constant indexes; a run-time index may name any element. The caller supplies ownership, callee modes (planner and verifier resolve the name as the emitter does: qualified, own module, import, unique) and capture modes |
| Emitter (`cbackend/src/codegen/arms.rs`) | The conditional store's destination is recorded for element and pointer-addressed destinations too. A literal arm takes the save anew before its store as before; a call arm that may change the destination is stored through a local (`T __cl_arm = call; save = p; p = __cl_arm;`); a filled-temporary arm takes the save after its fill. A saved whole-call store (`emit_saved_store`, named and pointer destinations) runs the call into `__cl_new`, takes the save anew, then stores. Nothing else changes |
| Planner | `ArmDestination::refresh` names the place an arm is checked against (the assignment's target, or the place a pointer store addresses); built, call, closure-call and filled-temporary arms plan `SaveOld { slot: 0, destination }` right before the destination store when the predicate holds. A saved whole-call store plans a second `SaveOld` right before its `Store` |
| Verifier | Asks the predicate independently of the plan: an arm of an assigned or pointer-stored conditional that may change the destination leaves the save `STALE` at its destination store unless it took the save anew first; a whole call stored with a save does the same unless the save is taken again right before the store. Releasing a stale save is a `double release` |

### Built storage

| Seed (`seeds_handover.rs`) | Rule | Report |
|---|---|---|
| B1: a release of the built field `s` after `Store q` | after the hand-over the arm local is dead: any later operation on it is a violation, never a null-safe release | `double release` |
| B2: the fixed-array field's store removed | a release of built storage needs a store into it in the same operation list | `double release` |
| B2 with the field's release removed too | every field only a store fills (owned conditional or fixed-array field, at any depth), derived from the graph, needs its store before the hand-over | `missing drop` |
| by-value arm (`Pair { a: p.b, … }`), a release of an arm field before the store | a release at a literal field that reads storage is always a violation | `double release` |
| the same after the store | the field is never filled | `double release` |

### Field order inside a literal arm (the ordering disagreement)

`w = ok ? W { v: mk(y), s: note("s") } : …;` (`mk(take a: String[2])`)
differed under shadow at base in both helper modes: the emitter releases the
arm local's `v`, then evaluates the field (the take-call fill), then copies
it in; the plan ran the fill at the arm's start. The emitter writes every
literal arm's fields in turn, so `ArmPlan::nested_work_position` (with the
new `ArmPlan::literal`) places work nested in field *i* right before that
field's save or store into the arm local, or before the emptying of the
temporary it fills. The manifest and the verifier both use it. The same rule
fixed field-order disagreements of plain fields after a fixed-array field
(`PV { v: arr("x"), a: (c ? r : mkP()).a }`, `W { v: arr("x"), s: mkS(s) }`)
and of two materialized fields in one arm. No C change.

The recorder also double-counted a helper-mode release: a probe render
queued the helper call text, and the statement-form release line both
recorded itself and claimed that queued text. `shadow_commit` now skips
lines written inside a statement-form release (instrumentation only).

### #110 exemption

`let n1: i32 = eatS(mkQ2().b, 1);` stopped the debug compiler with `missing
drop in k110::n1 at initializer 3 slot 0`. The plan pins the taken field
(occurrence 2) in an adopted slot and gives the fresh struct (occurrence 3)
no slot: the documented leak. The exemption now also covers exactly that
shape: a field of a fresh call result consumed by an owning `take` formal
while the struct's other owned fields remain. With the pin dropped it is
reported, and the same projection only lent (`useS(mkQ2().b, 1)`) still
needs its release.

### Residual

A raw pointer taken before the statement and written through by a callee in
the right side (`let r: raw Pair = &p; p = ok ? Pair { a: rawBump(r), … } :
…;`) is still a double free: nothing in the statement names the destination.
It is recorded as a narrowed #325 row in the known limitations.

### Emitted C

- `make emission-diff BASE=1b37e89d`: 2,133 jobs identical, 0 panics.
- Embedded C diff vs `1b37e89d`: 10 of 10,610 jobs differ, the five new
  `EMBEDDED` programs of the changed shapes in both helper modes:
  `assigned_arm_moves_through_conditional_of_destination` and
  `generic_arm_moves_through_conditional_of_destination` (stopped by the
  base verifier, exit 101), `assigned_arm_lends_destination_writably`,
  `assigned_call_lends_destination_writably` and
  `element_store_lends_destination_writably` (a save taken anew per
  modifying arm or whole call).
- Probes whose C changes, all moving or writably lending the destination:
  the materialized moves (`(c ? p : mkP()).a`, `(c ? p : q).a`, nested, `.b`,
  two in one arm, a loop, generic `G<T>`), the `borrow` lends (literal arm,
  call arm, whole call, method call, field destination, constant and
  run-time element destinations), `rawBump(&p)` and a `[borrow p]` lambda.
  Byte-identical controls: a copied field (`N { n: x.n, … }`), `eat(take
  p.a)`, `const` and plain lends (`look(p)`, `plainLook(p)`, `again(p)`),
  `clone` fields, a lend of another binding, a lend of a different constant
  element, a `[p]` read capture, an unconditional literal with a `borrow`
  field (lowering already evaluates it first), the fixed-array field moved
  through a conditional, and every ordering probe.

### Tests

- `approved_corrections_spec_test`: the spec author's seven new cases (six
  red at `1b37e89d`, one control) pass; 59/59 in debug and `--release`.
- `shadow_replay_spec_test` `EMBEDDED`, inputs only: six differ at
  `1b37e89d` and agree at head (`assigned_arm_moves_through_conditional_of_destination`
  and `generic_arm_moves_through_conditional_of_destination` by the verifier
  stop; `assigned_arm_moves_fixed_array_through_conditional_of_destination`
  1 difference in helper mode 1; `assigned_arm_field_work_runs_in_field_order`
  2/5; `arm_fixed_array_field_filled_by_a_take_call` 6/6;
  `generic_arm_field_filled_by_a_take_call` 2/2). The three #325 inputs
  agree at both: the comparison records no event for a save taken anew,
  so their red signal is the runtime cases and the verifier seeds.
- Verifier seeds, all red at `1b37e89d` (run in a base copy):
  `seeds_handover.rs` (5), `seeds_refresh.rs` (5 plus a control: a moving
  or lending arm or whole call with its refresh removed is a `double
  release`), `seeds_init.rs` (3: the #110 field shape verifies clean, is
  reported without its pin, and the lent neighbor still needs its release).
- Probes: 64 programs (every shape above, the ordering family at `String[2]`
  incl. generic, returned, let, nested, loop, and the controls) build under
  `-std=c99 -Wall -Wextra -Werror` with ASan and UBSan, run leak-clean, print
  the same in both helper modes, and agree with shadow on and no verifier
  report.

### Evidence

Host, debug build in `build/tmp/host-target`; base is a `git archive` of
`1b37e89d`.

- `cargo test --workspace --no-fail-fast`: 6,054 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). No `IR verifier` text, no shadow difference.
- `approved_corrections_spec_test` 59/59 (debug and release),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `clc-front` lib 560/560, `shadow_replay_spec_test` 9/9 with
  `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,610 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.

File size: `plan_store_pointer` moved to `actions/pointer_stores.rs`
(`stores.rs` 705 → 562), `ArmPlan::destination_store` to `conditionals.rs`,
the initializer manifest to `ir/shadow/initializers.rs`, the conditional-arm
emission to `codegen/arms.rs` (`function.rs` 6,169 → 6,027), and the
comparison to `codegen/shadow/compare.rs`. All are moves; the C diffs above
are unchanged by them.

Known limitations: the #324 rows stay removed (the materialized shapes are
fixed). A narrowed #325 row records the raw pointer taken before the
statement. The #110 row is unchanged (the leak stays; only the verifier's
exemption now matches it).

## Review fixes, writable lends round 2

The semantics re-check of `3558d63f` closed SR-028 to SR-030 and found two
more defects in the shared trigger, one in its verifier check, and two
existing issues. The emission-integrity audit of `d67c0f4e..3558d63f` was
clean for its range and found two more #325 shapes already present at
`d67c0f4e`; the owner folded them into the approved correction.

### SR-031: moves into a call argument's literal

`p = ok ? Pair { a: look(Pair { a: p.b, b: note("x") }), … } : …;` (`look`
takes a `const`), the same with `eatP(take q: Pair)`, and `a: first([p.b,
note("e")])` were double frees in release while debug and shadow stayed
silent: `moves_from` did not look inside call arguments. It now searches
every evaluated position with a "moving" flag. Literal fields and elements
are moving positions. A conditional's arms inherit the flag and its
condition does not. A fill inherits it, and so does a field or element of a
fill. A call argument moves only where a `take` formal consumes it, except a
`take` of a plain place, which is the fill's own move-out. Every other
argument is searched as a read, so a literal inside it still moves its
fields.

### Verifier independence

The verifier's stale-save rule no longer calls the shared predicate.
`verify/changes.rs` derives the change on its own:
- moves, from the graph: owned places read where the evaluated value takes
  them over (literal fields and elements, conditional arms in such a
  position, fills and their selections, non-place `take` arguments);
- writable lends, from the lowering's call records: the `origins.calls`
  modes of a call of the same callee and arity, for a declared function or
  a func-typed binding (an `ffi` callee takes its arguments by value),
  and from the function type of a func value;
- an address taken of the destination;
- a `[borrow]` capture, from the checker's capture modes.

Places compare by base, fields and constant indexes, with their own
spelling, not the shared predicate's. Before this round, the verifier with
its own derivation already stopped the debug compiler on the P2 programs
below, which the shared predicate missed.

Sweeping for false positives found one: `f = Dup(borrow f)` with an `ffi`
`Dup` (`codegen_run_spec_test`, `rv431`). The `ffi` ABI passes `f` by value,
so nothing changes. Recorded modes now count only for a declared function or
a func-typed binding, which is what the emitter treats as passing by
address.

### SR-032 and P1: fixed-array destinations

`xs = ok ? [mkP(), Pair { a: bump(xs[0]), … }] : [mkP(), mkP()];` (head:
debug `double release`, release double free) and `v = ok ? redo(v) : […];`
with `redo(borrow v: String[2])` (a double free since `d67c0f4e`; the
planner already planned the refresh, but the fixed-array emitter never
wrote it, so the verifier was satisfied with a plan the C did not follow)
had no refresh. The fixed-array store now records its destination: a named
place, and also the place a pointer store addresses (`m[i] = …`). Each of
these arms takes the save anew right before its bytes are copied in
(`memcpy(&(__cl_save), &(xs), sizeof(xs));`):
- an array literal staged for the destination;
- a call or closure call;
- a filled arm.

The planner plans the same refresh for an array-literal arm of a
fixed-array destination. A fixed-array field (`h.v = …`) and a run-time
element of a nested array (`m[i] = …`) are covered. The plain `v = redo(v);`
was already correct and is unchanged.

### P2: calls through a func-typed local or parameter

`let fv: func(borrow Pair): Pair = rebuild; p = fv(p);` (also `p = ok ?
fv(p) : …`, a func-typed parameter `g(p)`, and `Pair { a: fb(p), … }`) was a
double free. The call is lowered as `Call { callee: "fv", receiver: None }`,
which the mode lookup resolved as a function name. Both `call_modes` now take
the modes from the function type of a local or parameter of that IR name
first. A func-typed struct field (`ops.f(p)`) already worked.

### SR-033: raw pointer taken before the statement, both directions

`let r: raw Pair = unsafe &p; unsafe { *r = ok ? Pair { a: bump(p), … } : …;
}` is a double free like the right-side direction (`rawBump(r)`). Resolving
`r` to `p` needs a whole-function scan for writes to `r` in the planner, the
emitter and the verifier. That is not a narrow change, so both directions
are documented in one #325 known-limitations row, with checked workarounds:
assign to `p` itself, pass `&p` in the statement, or evaluate the call into
a local first.

### #326 and #327 (existing at base)

- #326 (`W { v: (c ? u : mkW(2)).v, … }`): shadow agrees in both helper
  modes, so the plan mirrors the emitter's leak. The verifier does not
  report it. Release C is identical at `3558d63f` and head.
- #327 (the same with a fixed-array field): the debug compiler stops with
  `IR verifier: double release` at `3558d63f` and at head. Release C is
  identical at both and does not build. The plan cannot be compared under
  shadow because the verifier stops first.

Neither fix falls out of SR-031/032. Both have known-limitations rows with
checked workarounds: bind the conditional (`let t: W = c ? u : mkW(2);`) or
the member read (`let k: i32 = (c ? u : mkW(2)).v;`) to a local first; for
#327 bind the conditional and use `v: t.v`. All build, run leak-clean, and
agree under shadow.

### Emitted C

- `make emission-diff BASE=3558d63f`: 2,133 identical, 0 panics.
- Embedded C diff vs `3558d63f`: 6 of 10,616 jobs differ, the three new
  `EMBEDDED` programs in both helper modes:
  `assigned_arm_moves_into_a_call_argument_literal` and
  `fixed_array_arm_lends_destination_writably` (both stopped by the base
  verifier) and `call_through_func_value_lends_destination_writably`.
- Probes whose C changes: the SR-031 shapes, the SR-032 and P1 shapes, and
  the P2 shapes. Each gains one re-save line per modifying arm or whole
  call. The changed probes are the call-argument moves through `look`,
  `eatP`, `first`, `firstT`, `wrap` and a conditional argument; the array
  literal, call and nested-conditional arms of `xs: Pair[2]`; and `v`,
  `h.v`, `m[i]` and `m[1]`.
- Byte-identical controls:
  - a `clone` inside the passed literal;
  - `eat(take p.a)`;
  - `const` lends and `clone` fields;
  - a literal moving another binding's field;
  - the unconditional literal with a call-argument move (already staged);
  - a fixed-array literal arm with a `const` lend or a `clone`;
  - the whole-call `xs = rebuildAll(xs)` and `v = redo(v)`;
  - the func-typed field call;
  - #326 and #327 release C.

### Tests

- `shadow_replay_spec_test` `EMBEDDED`: the three programs above, inputs
  only. Two differ at `3558d63f` (verifier stop). The func-value one agrees
  at both: the comparison records no event for a re-save, so its red signal
  is the runtime probe (an ASan double free at base) and the seed.
- `seeds_refresh.rs`: three seeds with the refresh removed, all red at
  `3558d63f` and caught by the independent derivation as a `double release`:
  - a move into a call argument's literal;
  - a call through a func-typed local;
  - an array-literal arm of a fixed-array destination.
- Probes: 107 programs in `build/tmp/r10p` and `build/tmp/r11p` (this
  round: SR-031, SR-032, P1, P2, the SR-033 forms and their workarounds,
  #326 and #327 with their workarounds). All except the #326 and #327
  reproductions and the documented #325 residuals build under `-std=c99
  -Wall -Wextra -Werror` with ASan and UBSan, run leak-clean, print the same
  in both helper modes, and agree under shadow.

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,057 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). No `IR verifier` text, no shadow difference.
- `approved_corrections_spec_test` 59/59 (debug and release),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `clc-front` lib 563/563, `shadow_replay_spec_test` 9/9 with
  `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,616 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.

File size: the fixed-array arm emission moved from `function.rs` to
`codegen/array_arms.rs` (`function.rs` 6,040 → 5,812). This is a pure move:
the C of all 10,616 embedded and corpus jobs is identical before and after
it.

Known limitations: the #325 row now covers exactly what is left, a raw
pointer taken before the statement in either direction. New #326 and #327
rows are added on both pages.

## Review fixes, writable lends round 3

The semantics re-check of `968c3adb` closed SR-031 to SR-033, found no false
triggers, and confirmed the #326 and #327 rows. It found two existing items.

### SR-036: a call through a module-level func-typed global

With `let gf: func(borrow Pair): Pair = rebuild;` and `let gs: func(borrow
Pair): String = bump;` at module level, the following were release double
frees while debug, the verifier and shadow stayed silent:
- `p = gf(p);`
- `p = ok ? gf(p) : …;`
- `p = ok ? Pair { a: gs(p), … } : …;`

The call is lowered as `Call { callee: "gf" }`. Neither rule resolved a
global:
- the shared `call_modes` resolved locals, parameters, declared functions
  and imports;
- the verifier's `recorded_modes` found no call record it would trust.

| Part | Change |
|---|---|
| Front `call_modes` | After a func-typed local or parameter, and unless the caller's module declares or imports a function of that name, a module-level func-typed global gives the modes: spelled with its module, declared by the caller's module, or the only global of that name (`TypeTable::globals_named`). This is the order the emitter's `func_global_binding` uses |
| Emitter `call_modes` (`arms.rs`) | The same, through `func_global_binding` |
| Verifier (`verify/changes.rs`) | A callee that is neither a declared function nor a func-typed binding is looked up as a module-level global by the verifier's own code. Its function type gives the modes |

An imported module's global (`import { gf } from glib;`, two files) is a
double free at `968c3adb` and clean at head. Its C gains the same re-save
lines. A seed with the refresh removed (call arm and literal arm through the
globals) is reported as a `double release`, and is red at `968c3adb`.

### SR-037: field order with a call argument's literal

`w = ok ? W { v: mk(y), s: lookW(W { v: w.v, s: note("i") }) } : …;` made
shadow exit 101 with 2 out-of-order events (3 at `String[2]`). The fill of
the literal passed to `lookW` stores into a named owner (`__cl_owned0`), so
field `s` has no operation of its own in the arm. `nested_work_position`
therefore placed that fill at the arm's start. The emitter writes it at
`s`'s turn, after `v`'s work.

The plan now records where each field's operations start: `ArmPlan::fields`
replaces `ArmPlan::literal`, and `plan_literal_fields_at` is split into a
per-field `plan_literal_field` so the arm planner can count operations.
Nested work runs within its field's range:
- before the field's save or store into the arm's storage;
- or before the field's first emptying;
- or at the end of the range, before the next field's work.

The manifest and the verifier both use this rule, including work placed after
the arm's last operation. The C does not change.

Neighbours probed, all agreeing at head, both helper modes:

| Shape | At `968c3adb` |
|---|---|
| the `String[2]` form | 3 differences |
| a nested argument (`lookW(wrapW(W { … }))`) | 3 |
| a second argument (`lookPair(note("a"), W { … })`) | 3 |
| a `take`-filled field before and after the moving field (`W3 { a: mk(y), v: lookW(…), s: mk(z) }`) | 2 |
| the moving field first (`W3 { a: lookW(…), v: mk(y), … }`) | agreed |
| a `let` initializer | 2 |
| a generic `G<T>` at `String`, `String[2]` and `i32` | 5 |
| `v: note("n")` (control) | agreed |

### Emitted C

- `make emission-diff BASE=968c3adb`: 2,133 identical, 0 panics.
- Embedded C diff vs `968c3adb`: 2 of 10,624 jobs differ, the new
  `call_through_func_typed_global_lends_destination_writably` input in both
  helper modes.
- Probes: only the SR-036 programs change, the single-file one and the
  two-module one. The SR-037 neighbours are byte-identical, and so is every
  earlier probe.

### Tests

- `shadow_replay_spec_test` `EMBEDDED`, inputs only:
  - `call_through_func_typed_global_lends_destination_writably`: agrees at
    `968c3adb` too, because the comparison records no event for a re-save;
    its red signal is the runtime probe (an ASan double free at base) and
    the seed;
  - `arm_field_after_a_take_field_moves_into_a_call_argument_literal`:
    differs at `968c3adb` (12 differences per helper mode) and agrees at head;
  - `fixed_array_arm_field_after_a_take_field_moves_into_a_call_argument_literal`:
    differs at `968c3adb` (8 per helper mode) and agrees at head.
- `seeds_refresh.rs`: the func-typed global seed, red at `968c3adb`.
- Probes: 121 programs in `build/tmp/r10p`, `build/tmp/r11p` and
  `build/tmp/r12p`, plus the two-module program. All build under
  `-std=c99 -Wall -Wextra -Werror` with ASan and UBSan, run leak-clean,
  print the same in both helper modes, and agree under shadow. The
  exceptions are the documented #326 and #327 reproductions and the #325
  raw-pointer residual forms.

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,067 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). No `IR verifier` text, no shadow difference.
- `approved_corrections_spec_test` 68/68 (debug and release; the spec
  author's new cases included), `ir_verifier_spec_test` 26/26 (debug and
  release), `ir_verifier_impl_test` 6/6, `backend_boundary_spec_test` 67/67,
  `initializer_actions_spec_test` 15/15, `clc-front` lib 564/564,
  `shadow_replay_spec_test` 9/9 with `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,624 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.

File size: `SiteIndex` moved to `ir/shadow/site_index.rs` (`shadow.rs` 791
→ 772), and the by-name lookups `functions_named` and `globals_named` to
`types/table/names.rs` (`table.rs` 1,460 → 1,456). `actions.rs` stays at
987.

Known limitations: unchanged. SR-036 was not listed, and SR-037 is a
plan/printer disagreement whose release C was already correct.

## Review fixes, writable lends round 4

The semantics re-check of `b15ed6b2` closed SR-036 and SR-037. Global
resolution held for imported, aliased and qualified globals, same-named
globals in two modules, a shadowing local, and a function next to a global.
Two items remained.

### SR-038: an array-literal field of `take`-call elements

`let t: F = ok ? F { s: note("s"), xs: [mk(y), mk(z)] } : …;` (`F { s:
String; xs: String[2] }`, `mk(take a: String): String`) made shadow exit
101 with 1 out-of-order `Clear Temp(1)` at base, in both helper modes. The
assignment form did the same. The emitter writes an array literal's
elements in turn:
1. element 0's fill (`__cl_tmp0 = mk(y)`, emptying `y`);
2. element 0's store and the clearing of `__cl_tmp0`;
3. then element 1.

The plan's field operations are the field's release and store, then one
`Clear` per element temporary. Every element fill sat before the field's
store, so element 1's fill ran before element 0's clear.

`ArmPlan::nested_work_position` now places work that fills a temporary its
field empties right before that `Clear`. Any other work keeps its place
(before the field's save or store, or before its first emptying, or at the
end of the field's range). The manifest and the verifier both use the rule.
The C does not change.

Neighbours, all agreeing at head in both helper modes:

| Shape | At `b15ed6b2` |
|---|---|
| the assignment form | 1 difference |
| the shape in a loop | 1 |
| three `take` elements | 2 |
| nested arrays (`g: [[mk(u), mk(v)], [mk(g1), mk(g2)]]`) | 3 |
| `take` elements mixed with literal elements (`[mk(y), note("m"), mk(z)]`) | 1 |
| struct literal elements (`ps: [P { a: mk(y) }, P { a: mk(z) }]`) | 1 |
| a generic `G<T>` at `String` and `i32` | 1 |
| a returned form | 1 |
| the discarded form | agreed already |
| a single `take` element (`[mk(t.s), note("x")]`) | agreed already |

### The verifier's alias lookup

The concern: `global_modes` resolves a callee by the body's module or a
unique name without consulting imports, so `import { gf as hf } from glib;`
might hide a removed refresh. A new two-file seed (`seeded_files`, a
multi-file variant of the seed harness) checks it with the refresh removed
from `p = hf(p)` and from `p = ok ? hf(p) : …`. Both are reported as a
`double release` at `b15ed6b2` and at head. The lowering spells an imported
global's callee with its declaring module (`glib.gf`, which the seed now
asserts), and the verifier's qualified branch resolves that. The gap is not
real, so the lookup is unchanged and the seed stays as a guard.

### Emitted C

- `make emission-diff BASE=b15ed6b2`: 2,133 identical, 0 panics.
- Embedded C diff vs `b15ed6b2`: 0 of 10,628 jobs differ, including the two
  new inputs.
- Every probe of rounds 10–13 is byte-identical to `b15ed6b2`: 134 programs
  in both helper modes.

### Tests

- `shadow_replay_spec_test` `EMBEDDED`, inputs only, each differing at
  `b15ed6b2` and agreeing at head:
  - `arm_array_field_of_take_call_elements`: the let and assignment forms,
    three elements mixed with a literal element, nested arrays and struct
    elements; 7 differences per helper mode at base;
  - `generic_and_returned_arm_array_field_of_take_call_elements`: 2
    differences per helper mode at base.
- `seeds_refresh.rs`: the aliased-import seed (green at base and head, a
  guard).
- Probes: 134 programs in `build/tmp/r10p` to `build/tmp/r13p`. All build
  under `-std=c99 -Wall -Wextra -Werror` with ASan and UBSan, run
  leak-clean, print the same in both helper modes, and agree under shadow.
  The exceptions are the documented #326 and #327 reproductions and the
  #325 raw-pointer residual forms.

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,068 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). No `IR verifier` text, no shadow difference.
- `approved_corrections_spec_test` 68/68 (debug and release),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `clc-front` lib 565/565, `shadow_replay_spec_test` 9/9 with
  `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,628 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.

Known limitations: unchanged. SR-038 is a plan/printer order disagreement
whose release C was already correct, and the alias gap is not real.

## Final review fixes

The last semantics review of `7da331ee` raised SR-039 to SR-042. The base
for every comparison below is `6d684bf2`, the last code commit. All four
items are fixed at head; #108 itself stays open.

### SR-039: a `take` call inside a nested conditional's arm

`let t: Q1 = ok ? Q1 { p: c ? P { a: mk(y) } : P { a: note("r") } } : …;`
(`mk(take a: String): String`) stopped the debug verifier with `missing
source emptying`. The emitter and the plan both empty `y` on the nested
arm that calls `mk`. The verifier also walked the work inside the nested
conditional's arms as the outer arm's own work, outside the nested arm's
path, and found the move of `y` without its emptying there.
`verify/sites.rs` now leaves work inside a nested conditional's arm to that
conditional's own arm walk.

A planner gap showed up alongside it. `plan_literal_field` skipped a nested
literal field that needs no stores (`Out { g: In { v: e } }` in an arm), so
the plan had no source emptying for it, and the verifier reported `missing
source emptying` at base. The field now moves its sources like any other
stored field. The C does not change.

The let, assignment, return and discarded forms, and a generic body at
`String`, `i32` and `P`, verify clean, agree under shadow and run clean under
ASan.

### SR-040: an initializer's owned conditional field

`let gN: i32 = cntP(P { a: cG ? note("d") : note("o") });` gave 3 shadow
differences under `<init>`: the two arm emptyings written under another arm,
and an unplanned `ReleaseSave`. The emitter stores the field through a save:
1. it keeps the old field;
2. it moves the chosen arm in on that arm's path, emptying its slot;
3. it releases the save.

The initializer plan now records each emptying with the arm that runs it
(`InitClear::guard`) and each save's end (`InitSave`): a release, or an
emptying where an arm that reads a position of storage may be the
destination itself and the emitter compares the addresses. It does this at
any depth:
- nested conditionals;
- literal arms, nested literal arms and fixed-array arms;
- an owned conditional fixed-array field;
- a conditional element of an array field, with its own save on the arm
  that stores it.

The `countR(okG ? R { … } : …)` globals agree too. The C does not change.

| Shape | At `6d684bf2` |
|---|---|
| the reported `cntP(P { a: cG ? … })` | 3 differences |
| the reported `countR` globals | 7 |
| a nested literal arm (`W { q: cG ? Q { p: P { … }, … } : … }`) | 5 |
| a call arm (`p: cG ? mkP("a") : mkP("b")`) | 3 |
| a field-read arm (`a: cG ? mkP("m").a : …`) | 4 |
| a conditional fixed-array field, unguarded or in a conditional's arm | 5 each |
| a conditional array element, unguarded or in an arm | 3 each |
| a field-read element in an arm (`[cG ? mkP("a").a : …, …]`) | 4 |
| a conditional element nested in an arm's array | 7 |

### #329: an initializer's moved conditional arm (approved correction)

`let gN: i32 = cntP(okG ? P { a: cG ? note("d") : note("o") } : P { a:
note("h") });` double-freed in `cl_init_*`. The initializer bound the inner
conditional with a C selection (`__cl_itmp5 = (__cl_itmp1 ? __cl_itmp2 :
__cl_itmp3);`), stored `__cl_itmp5` into the literal, and released both the
literal and the arm's own slot.

- Emitter (`codegen/program.rs`): an owned conditional field of a guarded
  literal whose chosen arm reads storage is bound by moving that arm in on
  its own path and emptying what it read. This covers a slot, a field of a
  fresh struct (`mkP("m").a`), and each owned field of a literal arm at any
  depth. The function-body form already did this. A conditional whose arms
  are plain calls keeps its C selection, since nothing is shared.
- Planner: the same emptyings, each on its arm.
- Verifier (`verify/init_exprs.rs`, independent of the plan): a lent literal
  released whole releases what moved into it. A part that moved in has a
  released slot of its own, and that slot must be emptied at the position it
  moved, or the result is a `double release`. The position is followed
  through conditional arms, conversions and projections. A part only lent
  while the literal is built, such as an argument of the call the part is
  or `mkN()` in `n: mkN().n`, was meant to stay owed as usual. At
  `cccf23fd` the check skipped it instead, and the literal's release
  discharged it; round 2 (SR-045) corrects this.
- Seeds (`seeds_init.rs`): `MOVED_ARM` and `MOVED_FIELD`. `MOVED_ARM` is red
  against the `6d684bf2` planner with the new check (`double release in t::gN
  at initializer 7 slot 0`). `MOVED_FIELD` covers a field read moved through
  an arm and the integer field read, and is red when the `.a` emptying is
  removed.

Neighbours that double-freed at base and run clean at head: nested
conditionals (`cG ? … : (dG ? … : mk(note("f")))`), call and nested-literal
arms (two levels deep), `mkP("m").a` arms, a `K { p: cG ? mkP("s") :
mkP("t"), n: mkN().n }` arm, a generic `G<String>` literal, and the
conditional field in the outer `else` arm. The `take` form (`eatP(okG ?
P { … } : …)`) was already correct and keeps its C.

The spec author's four #329 cases (`e4ff26c9`, cherry-picked) are red at
base for the two conditional-field cases, green for the two controls, and
all green at head.

### SR-042: the #108 leaks stop the debug verifier

The documented #108 shapes stopped the debug verifier with `missing drop`:
- `pick(mkS(5).a, next())`;
- `flag ? [mkS(11).a, …] : …`;
- nested rows;
- `(okG ? mkQ() : mkQ()).p.a`.

Per the owner's ruling, `init_exprs.rs` exempts exactly those shapes, the
same way it exempts #110. The helpers are in `init_exprs/leaks.rs`, and the
comments name #108. The struct may keep its retained slot unreleased while
the plan has that slot.

Seeds:
- `VIEW_LEAKS` verifies clean;
- removing the retained slot of the call-argument or the conditional shape
  is still reported as `missing drop`;
- the control, `let g: str = mkS(1).a;` (the same read at the top of the
  binding), is reported when its release is removed.

The template-placeholder shape was never checked (placeholders decide
nothing), and the leak itself is unchanged.

### Emitted C

- Corpus, 4 profiles, both helper modes and JSON (`tools/emission` job
  matrix with prebuilt release binaries; `make emission-diff` cannot run in
  the worktree): 2,133 identical, 0 panics.
- Embedded C diff vs `6d684bf2` (debug binaries): 4 of 10,636 jobs differ,
  all new `EMBEDDED` inputs:
  - `nested_arm_take_call_in_literal_arm` (base stops in the verifier, both
    modes);
  - `initializer_moved_conditional_arms` (the #329 C, both modes).
- Probes in `build/tmp/r14p`, `r14q` and `r14e` (81 programs that compile,
  both modes): the C changed only for #329-shaped initializers (`m1`–`m4`,
  `s41`, `x1`–`x4`, `x6`–`x10`, `x12`, `y6`, `y8`, `y9`, `z3`–`z5`, `z8`, and
  `initializer_moved_conditional_arms`). Every array-field, unguarded and
  `take` form is byte-identical.

### Tests

- `shadow_replay_spec_test` `EMBEDDED`, inputs only:
  - `nested_arm_take_call_in_literal_arm`: the verifier stops at base;
  - `initializer_conditional_fields`: 22 differences per mode at base;
  - `initializer_conditional_arrays`: 37 per mode at base;
  - `initializer_moved_conditional_arms`: silent at base, double free.
- `seeds_fourth.rs`: `NESTED_ARM` clean (red at base), and the control with
  `y`'s emptying removed is `missing source emptying`.
- `seeds_init.rs`: `MOVED_ARM`, `MOVED_FIELD` (2), `VIEW_LEAKS` (3).
- Probes: all build under `-std=c99 -Wall -Wextra -Werror` with ASan and
  UBSan, run leak-clean, print the same in both helper modes, and agree
  under shadow. The exceptions are the #108 reproductions, which leak as
  documented and now verify clean.

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,080 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). No `IR verifier` text, no shadow difference.
- `approved_corrections_spec_test` 72/72 (debug and release),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `clc-front` lib 573/573, `shadow_replay_spec_test` 9/9 with
  `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,636 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.

Known limitations: the #329 rows are removed from `docs/known-limitations.md`
and `site/guide/known-limitations.md`; the #108 row is unchanged (the leak
remains; only the debug verifier's stop is lifted).

## Final review fixes, round 2

The semantics re-check of `cccf23fd` raised SR-043 to SR-047. The base for
every comparison below is `cccf23fd`, unless a row names `6d684bf2`. #108
and #109 stay open.

### SR-043: a `take` initializer with a field-read arm (regression)

`let gN: i32 = eatP(okG ? P { a: dG ? mkP("b").a : note("w") } : P { a:
note("E") });` (`eatP(take p: P)`) emitted `cl_t_mkP(cl_str("b")).a =
NULL;`. That is no C lvalue, so the release C did not build, and shadow
reported the written emptying as unplanned. A `take` argument's fresh
struct is not bound to an init local, and the emitter's `is_init_read`
took every field read for a read of one. A field or element read now
counts as a read only when its chain is rooted in an init local.

Every `take`/lent × arm combination is probed in both arm positions. The arm
is a field read of a call, a plain call, a nested `take` call, a field chain
(`mkK().p.a`), or a nested conditional with a field-read arm. The struct
forms add a nested literal arm and a call arm (`eatQ`/`cntQ`). All 28 run
clean under ASan and UBSan and agree under shadow. Every `take` form's C is
byte-identical to `6d684bf2`. The `take` form was never broken, so the
CHANGELOG no longer claims a fix for it.

### SR-044: a whole fixed-array call arm in a saved store

`cntA1(A1 { xs: cG ? [note("a"), note("b")] : arr("u") })` gave 1 unplanned
`ClearSave`, and `cG ? arr("c") : arr("u")` gave 2. For a fixed-array
destination the emitter compares the address of every arm with a storage
root, a whole init local included, before copying. The plan modelled the
compare only for a projected read. It now also models it for a whole
fixed-array slot. The C does not change.

| Shape | At `cccf23fd` |
|---|---|
| a literal and a call arm | 1 difference |
| two call arms | 2 |
| the guarded forms (in a conditional's arm) | 1 and 2 |
| a nested conditional of call arms | 2 |
| the `take` forms | 1 and 2 |
| a row element of call arms (`[cG ? arr("a") : arr("b"), …]`) | 2 |
| a 2-D field with a call and a row arm | 1 |
| a guarded row element | 1 |

### SR-045: a literal's release discharged its unmoved parts

The check's own release of a lent literal discharged everything nested in
its parts. The parts' own obligations went unchecked, including values the
literal never holds:
- the `mkN()` whose `.n` the literal copies;
- the literal's own slot, when its parts' slots were emptied into it.

Now:
- A literal released whole discharges only what moved into it. Every other
  part is owed on its own.
- A literal with no slot is released through its parts only while no part
  was emptied into it. Otherwise it is `missing drop`.
- The exception is a literal that is an arm, through nested conditionals,
  of a conditional stored in a released slot of its own. A conditional
  pinned before a later argument releases what moved into it. The sweep
  found this case in two existing programs
  (`score(flag ? S { s: stringOf("x"), … } : …, next())`). A guard seed
  covers it.

The check's settling moved to `verify/init_exprs/settle.rs`, so
`init_exprs.rs` stays under the size signal.

The three seeds in `seeds_parts.rs` are red at `cccf23fd` (the mutated plan
verified clean):
- the `K` literal's slot removed;
- the `mkN()` residual's slot removed;
- the `P` literal's slot removed.

The "Final review fixes" ledger said a part such as `mkN()` in `n:
mkN().n` "is released as usual". At `cccf23fd` that was not checked, and
the entry is corrected.

### SR-046: #109

`let v: str = pick(view(stringOf("a")), size(stringOf("bb")));`, the #109
row's example, stopped the debug verifier with `missing drop`. Plan and
printer agree, and the release C leaks as documented. The row's `Lab {
name: "x", n: size(stringOf("ab")) }` form does the same. Per the owner's
ruling, a binding whose declared type stores a view may keep every
temporary it lends in a retained slot instead of releasing it
(`init_exprs/leaks.rs`, naming #109). With no slot at all the temporary is
reported. The control: a binding that stores no view (`let n: i32 =
size(stringOf("bb"));`) is reported when its temporary is retained instead
of released. The combined form `pick(mkS(5).a, size(stringOf("zz")))` is
the documented #108 call-argument shape plus #109, and is covered by both.

### SR-047: #108 through field-chain and nested-conditional arms

`let gV: str = (okG ? mkQ().p : mkQ().p).a;` and `let gV: str = (okG ?
mkQ() : (cG ? mkQ() : mkQ())).p.a;` stopped the debug verifier. Release
builds under LSan leak 11 bytes in one allocation each: the `b` field of the
chosen `mkQ()` result, allocated from `cl_init_*`. That is the #108 defect.
- The exemption's fresh root accepts nested-conditional arms.
- Its root is now visited through field chains and nested conditionals, so
  each fresh call it reaches may keep its retained slot.
- Without that slot, each is reported.
- The control: the same read measured into an integer binding (`i32(len((okG
  ? mkQ().p : mkQ().p).a))`) releases both structs, and keeping one instead
  is reported.

The #108 row in `docs/known-limitations.md` now names a member reached
through a struct conditional of fresh calls, including field-chain and
nested-conditional arms.

### Emitted C

- Corpus, 4 profiles, both helper modes and JSON (`tools/emission` job
  matrix, release binaries): 2,133 identical, 0 panics.
- Embedded C diff vs `cccf23fd`: 2 of 10,640 jobs differ, both
  `initializer_take_conditional_field_reads` (`cccf23fd` emits C that does
  not build).
- Probes `build/tmp/r14p`, `r14q`, `r14e` and `r15p` vs `cccf23fd`: only
  `r15p` `a11`, `a12`, `a17`–`a20` and `a26`–`a28` changed, in both modes.
  These are the SR-043 `take` forms, now identical to `6d684bf2`.

### Tests

- `shadow_replay_spec_test` `EMBEDDED`, inputs only:
  - `initializer_take_conditional_field_reads`: 6 differences at
    `cccf23fd`, and the release C does not build;
  - `initializer_conditional_array_call_arms`: 12 differences at
    `cccf23fd`.
- `seeds_parts.rs`: the three SR-045 seeds (red at `cccf23fd`) and the
  pinned-conditional guard.
- `seeds_leaks.rs`: the #108/#109 shapes clean, without their slots
  reported, and the two no-view controls. All five are red at `cccf23fd`,
  where the unchanged program stops the verifier.
- Probes: `r15p` a1–a28, b1–b13 and the two embedded inputs run clean under
  ASan and UBSan in both helper modes and agree under shadow. c1–c9 (#108
  and #109) leak as documented and verify clean.

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,089 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). No `IR verifier` text, no shadow difference.
- `approved_corrections_spec_test` 72/72 (debug and release),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `clc-front` lib 582/582, `shadow_replay_spec_test` 9/9 with
  `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,640 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.

Known limitations:
- The #108 row is widened.
- #329 stays removed, now that SR-043 is fixed.
- #109 is unchanged; only the debug verifier's stop is lifted.

## Final review fixes, round 3

The semantics re-check of `a73d93f1` closed SR-043 to SR-047: 157 slot
mutations, and the `held` exception is never too wide. It raised SR-048 to
SR-050, all already present at `cccf23fd`. The base for every comparison
below is `a73d93f1`. #110 and #136 stay open.

### SR-048: three function-body plan/printer disagreements

Each runs correctly and ASan clean. The C does not change for any of them.

**F1: a conditional field inside a literal arm of a conditional field.**
`let t: K = ok ? K { p: c ? P { a: c ? note("a") : note("b") } : P { a:
note("r") }, n: 1 } : mkK();` gave an unplanned `ReleaseSave` of `String`
on arm `[1, 1]`. The emitter builds every literal arm of a field store in
an arm local, field by field. The planner built such an arm only when its
destination had a place, or was a discard's or a return's local. The
literal arm of a conditional field inside a built literal has neither, so
the inner conditional field's save was missing. A conditional field's arms
are now planned as built in an arm local (`literal_local`).

**F2: a nested literal's fields in turn.** `ok ? W { k: K { p: P { a: c ?
… }, n: cntP(P { a: mk(y2) }) }, s: … } : …` wrote the `ReleaseSave` of
`k.p.a` before the work nested in `k.n` (with `note("z")`, the release of
`__cl_owned0`). The plan put it after. `ArmPlan::fields` records ranges
only for the arm literal's own fields, so all work nested in `k` ran before
`k`'s first save. The planner now also records the operations of each field
of a nested literal stored field by field (`ArmPlan::inner`, a
`FieldRange` per field at any depth). `nested_work_position` places work in
the deepest field that holds it, by the unchanged rule
(`field_work_position`). The manifest and the verifier share it.

**F3: a statement-level literal stored field by field.** `let t: K = K { p:
mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) };` wrote field `p`'s
emptyings (`Clear Temp(0)`, `Clear Temp(1)`) before the in-expression fills
of field `n`. The manifest ran every evaluated child at the store. A site
that stores a literal field by field now records each field's operations
(`BodyPlan::field_ranges`, from `plan_literal_fields_at`, for every site).
The manifest runs the work nested in a field at that field's turn, by the
same rule as an arm. The verifier runs a statement's nested work before the
statement's own work and is unaffected.

Neighbours probed in both helper modes. All agree at head, run clean under
ASan and UBSan, and keep their C:

| Family | Forms (differences per mode at `a73d93f1`) |
|---|---|
| F1 | let 1, assignment 1, call argument 1, return 1, `while` 1, generic `h<T>` at `String`/`i32`/`P` 2, deeper nesting 2, element store 1, three levels 2, assigned in a loop 1; discard agreed already |
| F2 | let 1 (both forms), assignment 1, call argument 1, return 1, `while` 1, generic 8, a save in a later field 1, two levels 1, with a conditional argument 1; discard, unconditional, and call-argument, return, discard and array-element literals agreed already |
| F3 | let 2, assignment 2, call argument 2, return 2, `while` 2, field store 2, element store 2, nested in a literal 2, a fixed-array field 3, a later conditional field 2; discard, generic, out-of-order fields, in an arm and two lent arguments agreed already |

### SR-049: #110 through a conditional's arm

`let gN: i32 = eatP(okG ? mkQ().p : P { a: note("E") });` (`Q { p: P; s:
String }`, `eatP(take p: P)`) stopped the debug verifier with `missing
drop`. Release under LSan leaks `Q.s`: 11 bytes in one allocation from
`mkQ`, the same as the plain `eatP(mkQ().p)`. With the verifier bypassed
(a local probe build only), plan and printer agree in both helper modes, so
the plan needs no change.

The plan pins the conditional, not the field, in the adopted slot. The
exemption follows: a single-field projection of a fresh call reached
through the arms of a conditional an owning `take` formal consumes, at any
depth of nested conditionals, may leave the struct unslotted while the
conditional is pinned. These verify clean:
- either arm;
- both arms;
- a nested conditional;
- a `String` field (`eatS(okG ? mkQ().s : …, 1)`).

Seeds in `seeds_leaks.rs`, all red at `a73d93f1`:
- the shape verifies clean;
- without the pin it is reported;
- the control, the same conditional lent to `cntP`, is reported when its
  `mkQ()` slot is removed.

The #110 row is widened.

A field chain is outside the documented #110 shape and still stopped the
debug verifier, as at `a73d93f1`:
- `eatP(mkQ2().q.p)`, plain or in an arm, leaks 22 bytes;
- `eatP(okG ? mkQ().p : mkQ2().q.p)`.

Owner ruling: the same #110 defect. The exemption now covers field chains
of a fresh call: plain, in a conditional's arm, and mixed with a single
field in the other arm. It applies while some link leaves other owned
fields behind and the plan pins the taken value or the conditional. The
#110 row now names a field or field chain. Three more seeds in
`seeds_leaks.rs` (red at `a73d93f1`): the shapes verify clean, each without
its pin is reported, and the chain lent to `cntP` must still release
`mkQ2()`. The C does not change.

### SR-050: #136 outside `return`

`let t: K = ok ? K { p: mkP("a"), n: mkN().n } : mkK();` leaks `mkN()`'s
string (11 bytes, one allocation from `mkN`) under LSan in release. So do:
- the assignment;
- the call-argument form;
- the discarded statement;
- the `while` body (once per iteration);
- the documented `return`.

The verifier and shadow are silent: the lowering never records the root,
so there is nothing to check. Per the ruling, #136 is not fixed in G2. The
row in `docs/known-limitations.md` now covers every form; the site has no
#136 entry. 03-03 records, among the verifier's limits, that a residual the
lowering never records is invisible to it.

### Emitted C

- Corpus, 4 profiles, both helper modes and JSON (`tools/emission` job
  matrix, release binaries): 2,133 identical, 0 panics.
- Embedded C diff vs `a73d93f1`: 0 of 10,646 jobs differ, including the
  three new inputs.
- Probes `build/tmp/r14p`, `r14q`, `r14e`, `r15p` and `r16p` vs `a73d93f1`:
  0 of 396 jobs differ.

### Tests

- `shadow_replay_spec_test` `EMBEDDED`, inputs only, one program per
  family, each with its let, assignment, call-argument, return, `while`,
  generic and destination neighbours:
  - `nested_literal_arm_conditional_field_saves`: 13 differences at
    `a73d93f1`;
  - `nested_literal_field_work_in_turn`: 17;
  - `statement_literal_field_work_in_turn`: 21.
- `seeds_leaks.rs`: the three #110 seeds.
- Probes: `r16p` f1–f3, g1a–g3i and h1–h20 run clean under ASan and UBSan in
  both helper modes and agree under shadow. j1–j9 and m1–m6 (#110 and #136)
  leak as documented. The j5, j8 and k1 field chains above still stop the
  verifier.

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,092 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). No `IR verifier` text, no shadow difference.
- `approved_corrections_spec_test` 72/72 (debug and release),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `concrete_actions_impl_test` 21/21, `clc-front` lib 585/585,
  `shadow_replay_spec_test` 9/9 with `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,646 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.

Known limitations: the #110 and #136 rows are widened.

## Final review fixes, round 4

The semantics re-check of `d477c29d` closed SR-048 to SR-050 and found no
unrecorded plan/printer disagreement: 41 of 42 function-body programs and
34 of 36 initializer programs are clean. Two items remained, both already
present at `a73d93f1`. The base for every comparison below is `d477c29d`.

### SR-051: an adopted literal's field sources (verifier false report)

`let t: V = V { w: W { k: K { p: c ? mkP("c") : mkP("q"), n: 1 }, s: c ?
mkP("b").a : note("o") }, m: note("o") };` stopped the debug verifier with
`missing drop`. Plan and printer agree, and release is clean.

The lowering fills `W` into a temporary the enclosing literal adopts
(`Adopt { tmp1 = W { k: tmp0, s: … } }`). It stores `W` field by field, and
`k` moves the filled `tmp0` in, so the plan empties `tmp0`. The verifier
took an adopting fill to move nothing, so emptying the still-live `tmp0`
looked like a lost value. Two changes in `verify/ops.rs`:
- an adopted struct literal still moves its fields' sources;
- the adopting store marks them transferred, as an assignment's store
  does.

Without the second, releasing the moved temporary instead of emptying it
would also verify clean. The per-field ranges played no part.

Seeds in `seeds_fourth.rs` (`ADOPTED`: three levels, four levels, and a
generic `h<T>` at `String`/`i32`/`P`):
- the shape verifies clean (red at `d477c29d`);
- at the same site, emptying a live owner the literal does not move is a
  `missing drop` (the check the false report came from);
- releasing the moved temporary is a `missing source emptying` (red at
  `d477c29d` and without the second change).

Neighbours, all clean at head with unchanged C:
- a nested conditional in `p`;
- conditional fields at three levels;
- four-level nesting with conditional fields at two and three levels;
- the call-argument, assignment, discard, return and `while` forms;
- a generic body;
- an inner literal with no conditional field;
- the arm of an outer `?:`.

13 of these stop the verifier at `d477c29d`.

### SR-052: temporaries in a `take` argument's subtree (#110)

Each shape leaks in release under LSan, plan and printer agree with the
verifier bypassed (a local probe build only), and the lent and
function-body forms are clean:
- (a) a temporary lent in a field of a taken literal, `eatK(K { p:
  mkP("a"), n: cntP(mkP("b")) })`, also in a `?:` arm: 10 bytes from `mkP`;
- (b) a temporary in the condition of a taken conditional,
  `eatP(cntP(mkP("b")) > 0 ? mkP("a") : mkP("c"))`: 10 bytes;
- (c) a projection of a conditional of fresh calls, `eatP((okG ? mkQ() :
  mkQ()).p)`: `Q.s`, 11 bytes;
- (d) a fresh struct's field moved into a taken literal, `eatK(K { p:
  mkQ().p, n: 1 })` and `eatQ(okG ? Q { p: mkQ().p, s: … } : mkQ())`: 11
  bytes.

In every shape the plan pins the `take` argument in an adopted slot and
gives the leaked temporary no slot. That is the #110 defect: a `take`
argument's subtree leaves a temporary unreleased. Combinations covered too,
since they are the same defect:
- (b) inside an owned field of a taken literal (`eatK(K { p: cntP(mkP("b"))
  > 0 ? … : …, n: 1 })`);
- (d) through a `?:` in such a field (`eatK(K { p: okG ? mkQ().p : …, n: 1
  })`);
- (c) in a moved field (`K { p: (cG ? mkQ() : mkQ()).p, … }`);
- nested literals (`eatW(W { k: K { …, n: cntP(mkP("b")) }, … })`).

The exemption: inside a pinned `take` argument, tracked through
conditional arms and the owned fields of literals, these may stay
unslotted while the argument is pinned:
- what a non-owning field or a condition lends;
- the fresh root of a field (or field chain) moved into a literal;
- the chosen struct of a conditional of fresh calls one field of which is
  taken or moved.

The #110 seeds moved to `seeds_taken.rs` (`seeds_leaks.rs` passed the test
size signal). `SUBTREE` covers the six shapes and the two combinations, all
red at `d477c29d`:
- they verify clean;
- without the pinned argument each is reported;
- the lent controls (`cntK`, `cntP`) are reported when the temporary's slot
  is removed.

The #110 row is widened, and #110 is commented.

### Emitted C

- Corpus, 4 profiles, both helper modes and JSON (`tools/emission` job
  matrix, release binaries): 2,133 identical, 0 panics.
- Embedded C diff vs `d477c29d`: 0 of 10,646 jobs differ.
- Probes `build/tmp/r14p`, `r14q`, `r14e`, `r15p`, `r16p` and `r17p` vs
  `d477c29d`: 0 of 486 jobs differ.

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,101 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). No `IR verifier` text, no shadow difference.
- `approved_corrections_spec_test` 72/72 (debug and release),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `clc-front` lib 594/594, `shadow_replay_spec_test` 9/9 with
  `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,646 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.
  Every probe of rounds 14–17 verifies clean; only the documented leaks
  leak.

Known limitations: the #110 row is widened.

## Final review fixes, round 5

The semantics re-check of `e6308b1d` closed SR-051 and SR-052. It seeded
the SR-051 fix in 7 functions; every seed was caught except SR-056. Five
items remained, all present at `d477c29d`. The base for every comparison
below is `e6308b1d`.

### SR-053: an initializer literal's field of a conditional of fresh calls (#329)

`let gN: i32 = cntK(K { n: 1 + 1, p: (cG ? mkQ() : mkQ()).p });` wrote
`__cl_itmp5.p = (__cl_itmp2 ? __cl_itmp3 : __cl_itmp4).p;`. The chosen arm
kept its `.p`, and both the literal and the arm released it: a double free
under ASan, and a `double release` from the verifier. The plan encoded the
defect, so shadow agreed with it. With `p` first, the literal is a lent
compound released only through its arms, and a plain `mkQ().p` empties its
field.

Now, when an owned field of an init literal stored field by field reads a
field chain over a conditional whose every arm reads an init slot, the
emitter (`projected_init_conditional`) and the planner
(`projected_conditional`) push the projection into the arms:
`(c ? a : b).p` becomes `c ? a.p : b.p`. The field is then stored as an
owned conditional field: under a save, the chosen arm's `.p` moves in on
its own path and is emptied there (with the address compare a projected arm
gets), and the save is released. The function-body form reaches the same
result through its own fill. The verifier stays strict and now verifies the
plan clean.

The spec author's three cases (`7746b980`, cherry-picked) pass in debug and
release in both helper modes: `22 32 22 32` and `freed 8 sum 8`.

The C changed only for initializers of this shape, all of which double-free
at base:
- nested conditionals;
- field chains (`(c ? mkQ2() : mkQ2()).q.p`);
- a nested literal;
- a later field;
- a literal in an outer conditional's arm;
- two literals in one initializer.

These keep their C:
- `p` first and other in-order literals;
- arms already projected (`c ? mkQ().p : mkQ().p`);
- the `take` forms (`eatK(K { n: …, p: (c ? mkQ() : mkQ()).p })`), which
  leak as the documented #110 shape (a field of a conditional of fresh
  calls moved into a taken literal).

### SR-054: an adopted literal's conditional field arms

`let t: W = W { k: K { p: c ? mkP("r") : mkPP(note("q")), n: 1 }, s:
note("s") };` put the release of `Temp(1)` (the `mkPP` fill in arm 2) after
the nested `note` fill's. The literal `K` is filled into a temporary by an
`Adopt` statement, and `expression_fills` took an `Adopt` value as no
statement root. So the conditional field's arms counted as expression fills
(nested work first), while the emitter writes them as statements, exactly
as for an `Assign`. An `Adopt` value is now a statement root. The C does
not change.

At `e6308b1d`, 11 neighbours differed by 1–2:
- return, `take` argument, call argument, assignment, discard and `while`
  forms;
- deeper nesting (`V { w: W { … } }`);
- a struct field (`K2 { s: c ? S2 { … } : S2 { a: mk(note("b")) } }`);
- `mkPP(mk(y))` arms;
- nested conditional arms.

The bare `K`, the generic `h<T>` and an outer `?:` arm agreed already.

### SR-055: a struct-conditional field of a discarded literal

A discarded `W { k: c ? K { p: c ? P { … } : P { … }, n: 1 } : K { … }, s:
… };`, or the same as `V`'s field, wrote a `ReleaseSave` of `P` that the
plan lacked. The conditional field is filled into a temporary with a save,
and its literal arm `K`, which has an owned conditional field, is built in
an arm local. The plan built such an arm only with a place or a discard or
return local. A saved fill's arms are now planned as built in an arm local
(`literal_local`), as round 3 did for field stores. The C does not change.
Five shapes differed by 1 at base:
- the two above;
- a nested arm conditional;
- a `while` loop;
- a nested discarded literal.

The element-store, call-argument, `take`, return, generic and bound forms
agreed already.

**Not mirrored: the reduction itself.** In `V { m: note("a"), w: c ? W {
k: K { p: c ? P { … } : P { … }, n: cntP(mkP("c")) }, s: y } : W { … } };`
discarded, the emitter evaluates neither arm of `w`. Printing calls show
that neither `say("c")` and `sayP("c")` in the chosen arm, nor the direct
calls of the other arm, ever run, at `e6308b1d` and at `d477c29d`. The spec
evaluates a conditional's condition "then exactly one branch". This is the
#312 defect (a discarded struct conditional skips calls in its arms) one
level down, and wider: the #312 row said a direct-call field still runs.
The plan's one remaining difference, the planned `Release __cl_owned0`
for `mkP("c")` inside the skipped arm, marks code the emitter never writes.
Mirroring would encode the skipped calls, so it is left for the owner's
ruling. The #312 rows on both pages now name this shape, and #312 is
commented. The hunt's `dis3`, `dis12`, `dis21` and `dis30` were not
available here. The reductions above cover the correct-C shapes, and the
dropped-call shape is the one documented.

**Owner ruling: a documented #312 shape, mirrored.** #312 is not approved
for correction in G2, and the plan mirrors the emitter's skipped calls for
its other shapes.
- A discarded struct literal with no statement-local destination, or a
  discarded array literal, is written as its guards only. The guard walk
  evaluates a field conditional's condition and neither arm.
- The planner (`discards.rs`) now plans every fill the shared
  `guard_unwritten_fills` lists for such a literal as no work, and the
  verifier (`sites.rs` `unwritten`) takes the same fills as unwritten,
  with its own copy of the destination test (`literal_has_destination`).
  So the planner, verifier and emitter keep one definition.

Probes with printing calls show the trigger is an arm of the field's
conditional that reads an owning place (`s: y`): with it, neither arm runs,
with or without a conditional field in the arm. Without it, the field is
filled whole and the chosen arm runs (`n1`, `n3`). The literal's other
fields run either way. The #312 rows on both pages now name exactly that.

Only the reduction differed at base (1 difference, `e1`/`e2`); the
owning-place forms without a fill in the arm agreed already. Neighbours
agree in both helper modes, with unchanged C:
- the inner field in `p` and in `s`;
- three-level nesting;
- an array of discarded literals;
- nested arm conditionals;
- a field order with the conditional field first;
- direct-call fields beside the conditional, which run.

`EMBEDDED` adds `discarded_literal_owning_conditional_field`, 1 difference
per mode at `e6308b1d`. The `seeds_more.rs` test
`a_discarded_literal_plans_no_work_exactly_for_the_fills_its_guards_skip`
checks that the plan marks exactly the skipped fills as no work, and that
the verifier accepts it. With the planner side alone the program is a
`missing drop`.

A seeded change found a pre-existing verifier gap, filed as #330, the same
at `e6308b1d`: a written fill in a discarded literal (the owned argument of
`cntP(mkP("t"))`) planned as no work verifies clean. Shadow catches it.

### SR-056: releasing an adopted temporary before its consumer stores it

A seeded `Release Temp(0)` after `K`'s adopting fill verified clean. A
blanket rule ("releasing `ADOPTED` storage is a `double release`") reported
two programs falsely: a discarded literal's adopted field temporaries are
never stored by a consumer, so the statement releases them. The check is now
precise:
- a release of an adopted temporary keeps its `ADOPTED` mark;
- the consumer's store reports a `double release` when a temporary it
  consumes is adopted and already released.

The seed is in the new `seeds_adopt.rs` (red at `e6308b1d`), with round 4's
adopted-literal seeds moved there from `seeds_fourth.rs`. The sweeps raise
no false report.

### SR-057: more #110 temporaries in a `take` argument's subtree

Each shape leaks in release under LSan (10 bytes from `mkP`, or `Q.s`).
Plan and printer agree with the verifier bypassed (a local probe build
only), the lent and function-body forms are clean, and the plan pins the
`take` argument and gives the leaked temporary no slot. That is the #110
defect:
- `eatK(K { p: pickP(mkP("a"), cntP(mkP("b"))), n: 1 })`;
- `eatP(pickP(mkP("a"), cntP(mkP("b"))))`;
- `eatA(A { xs: [mkQ().s, note("x")], s: … })`;
- `eatA(A { xs: [cntP(mkP("b")) > 0 ? note("x") : note("z"), …], … })`.

The exemption now also covers:
- the lent arguments of a call that is the taken value, moves into it, or
  is lent to the call whose result is taken (nested calls included);
- an array literal inside the taken value, whose elements carry the taken
  context as a struct literal's fields do.

Neighbours verify clean and leak as documented: a doubly nested
`pickP`, an array of literals, an array in a `?:` arm, and a call in a
field's `?:` arm. A lent expression that itself contains a `take`
argument (`cntP(pickP(pickP(mkP("a"), cntP(mkP("b"))), …))`) is also
#110: the inner `pickP(…)` is a `take` argument and leaks the same way.

Seeds in `seeds_taken.rs` (`NESTED`, red at `e6308b1d`):
- the four shapes verify clean;
- without the pin each is reported;
- the lent controls (`cntK`, `cntP`, `cntA`) are reported without their
  temporary's slot. The `cntA` control's emptying of `mkQ().s` is also
  recorded at that slot, so it reports as `invalid cleanup continuation`.

The #110 row now names any temporary in a `take` argument's subtree,
including nested call arguments and array elements. #110 is commented.

### Emitted C

- Corpus, 4 profiles, both helper modes and JSON (`tools/emission` job
  matrix, release binaries): 2,133 identical, 0 panics.
- Embedded C diff vs `e6308b1d`: 2 of 10,652 jobs differ, both
  `initializer_projected_conditional_fields` (the #329 C; base stops in the
  verifier).
- Probes `build/tmp/r14p` to `r18p` vs `e6308b1d`: 22 of 626 jobs differ,
  all SR-053 initializers (`a1`, `b2`–`b5`, `b7`–`b9`, `b11`, `b13` and the
  embedded reduction, both modes).

### Tests

- `shadow_replay_spec_test` `EMBEDDED`, inputs only:
  - `initializer_projected_conditional_fields`: the verifier stops at
    `e6308b1d`;
  - `adopted_literal_conditional_arm_fills`: 13 differences;
  - `discarded_struct_conditional_field_arms`: 5 differences.
- `approved_corrections_spec_test`: the three #329 cases.
- `seeds_adopt.rs`: the SR-056 seed. `seeds_taken.rs`: the `NESTED` seeds.
- Probes: `r18p` run clean under ASan and UBSan in both helper modes and
  agree under shadow, apart from the #110 forms, which leak as documented,
  and `e1`/`e2` (the dropped-call #312 shape above).

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,108 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH). No `IR verifier` text, no shadow difference.
- `approved_corrections_spec_test` 75/75 (debug and release),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `backend_boundary_spec_test` 67/67, `initializer_actions_spec_test`
  15/15, `clc-front` lib 598/598, `shadow_replay_spec_test` 9/9 with
  `--include-ignored`.
- Embedded sweep (shadow on, both helper modes): 10,652 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.

Known limitations:
- #329 stays fixed, with no new row;
- the #110 row is widened;
- the #312 rows (docs and site) name the discarded-literal field shape
  with an owning-place arm.

## Final review fixes, round 6

The base for every comparison below is `84ef2c9d`.

### #330: a written fill of a discarded literal planned as no work

The store obligation came only from `graph_fill`, which keys owned storage.
A fill whose temporary owns nothing (the `i32` result of `cntP(mkP("t"))`,
filled where it stands because `n` follows a field that moves `y`) had no
obligation, so planning it as no work verified clean. The issue named the
owned argument `mkP("t")`; the fill the seed changes is the call's own
result, at path `[0, 2]`. A probe of shapes A–O (`NoWork` at each written
fill, one at a time) found the same gap at every such fill: A `[0,2]`, B and
H `[0,1]` (a conditional of `i32` arms), H `[0,1,0,2,0]` (an arm of that
filled conditional), E `[0,2]`, F `[0,0,1]` (an array element's field), J
`[0,1,1]` (a nested literal's field), and the owned-argument calls I, M, N
and O. Every owned fill was already caught.

The fix, in the verifier only:
- `ops.rs` `fill_storage`: the storage the graph fills at a
  materialization, its destination or its temporary, owned or not.
- `sites.rs`: every fill the verifier derives as written must plan a store
  into that storage, or it is `missing drop`.
- `sites.rs` `unwritten` is derived from the graph alone: it no longer
  requires the plan's `NoWork` to call a fill skipped. A fill the guard walk
  skips is not written whatever the plan says, and its nested work is still
  checked. The planner and verifier still share `guard_unwritten_fills` and
  each keep their own destination test.

Seeds in the new `seeds_discards.rs`, each red at `84ef2c9d` (checked with
the fix stashed) and reported as `missing drop`:
- the issue's program, `[0, 2]`;
- a call with an owned literal argument, `K { p: P { a: y }, n: cntP(P {
  a: stringOf("b") }) }`, `[0, 1]`;
- a nested literal's field, `W { s: y, k: K { p: mkP("e"), n:
  cntP(mkP("q")) } }`, `[0, 1, 1]`;
- a fill under a written arm, `K { p: mkP("a"), n: c ? cntP(mkP("b")) :
  cntP(mkP("x")) + cntP(mkP("z")) }`, `[0, 1, 0, 2, 0]`;
- an array element, `[K { p: mkP("a"), n: cntP(mkP("b")) }, K { … }]`,
  `[0, 0, 1]`.

The control (the #312 shape, a discarded `V` whose field `w` is a struct
conditional with an owning-place arm) verifies clean: the arm's skipped
fill is planned as no work and the field `n`'s fill beside it plans its
store. The `seeds_more.rs` #312 test still passes.

### Evidence

- `cargo test --workspace --no-fail-fast`: 6,115 passed, 3 failed, 11
  ignored. The 3 failures are the host-environment `editor_sources_spec_test`
  failures (`vamos` not on PATH).
- `clc-front` lib 605/605 (the six new tests included),
  `ir_verifier_spec_test` 26/26 (debug and release), `ir_verifier_impl_test`
  6/6, `approved_corrections_spec_test` 75/75, `initializer_actions_spec_test`
  15/15, `shadow_replay_spec_test` 8/8 and 9/9 with `--include-ignored`,
  `backend_boundary_spec_test` 67/67.
- Embedded sweep (shadow on, both helper modes): 10,654 jobs, 0 reports.
  Corpus (4 profiles x both modes + JSON), shadow on: 2,133 jobs, 0 internal
  errors. Fuzz 0–255 x 4 profiles x both modes, shadow on: 2,048 jobs, 0.
- Emitted C vs `84ef2c9d` (embedded and corpus job list): 10,654 jobs, 0
  differ. The change is in the verifier only.

Known limitations: unchanged. The verifier runs in debug builds only, and
#330 stays open until the owner closes it.

## Phase 5 checkpoint (5.3.1)

- **Controls:** `ir_verifier_impl_test` holds the determinism control (three
  identical verdicts and forced-fault texts), the bounded-work controls (12
  nested owning loops, 50 versus 100 sequential loops, a 16-clause state
  machine, 12 versus 24 `if` arms) and the `verify_program` entry-point case;
  6/6.
- **Shadow with verification active:** every debug compile in the workspace
  run, the embedded sweep (10,654 jobs, both helper modes), the four-profile
  corpus (2,133 jobs) and fuzz 0-255 (2,048 jobs) ran the verifier with the
  comparison on: 0 verifier reports, 0 differences.
- **Review:** the semantics reviewer's last round of `e6308b1d..4c843555` plus
  the #312 wording (`0049593d`, `31f566bb`) answered the switch-gate question
  "no" and closed with "review clean"; the correctness reviewer had cleared
  `eacbf0cb` with no findings, and every later round was re-checked by the
  semantics reviewer with fresh hunts. The memory-safety audit
  (`d67c0f4e..1b37e89d`) and the emission-integrity audit
  (`d67c0f4e..3558d63f`) found no defect in the range; their pre-existing
  findings became #325 and the writable-lend rounds.
- **Owner-approved C changes in the phase:** #322, #324, #325 and #329 (each
  changes C only in its own shapes; the corpus emission diff stayed identical
  throughout), plus the fixed-array parameter marker (C that failed the strict
  build). Mirrored documented defects: #110, #108, #109, #312, #323, #326;
  #327 is verifier-blocked and does not hold the switch. Issues filed in the
  phase: #322-#330.
- **Gate:** `make gate BASE=cccac92e` passed at `7a0e8ae5` (check, ubsan, asan,
  corpus-amiga, differential); the later #312 wording passed its
  `docs_guide_spec_test` leg.
- **File size:** keep-whole verdicts recorded for `ir/actions.rs`, `ir.rs`, both
  shadow modules, the ALLOWLIST, `verify/init_exprs.rs` and the four verifier
  and correction test files; the legacy printer and lowering files
  (`program.rs`, `function.rs`, `codegen.rs`, `own.rs`, `types/table.rs`) stay
  deferred until after the authority switch, as at phase 4.

## Frozen comparison evidence before the switch (6.1.1)

Debug `clc` built at `c84cfc85` (tree `505b53fb`; compiler sources identical to `1f24f7f6`, tree `d0b1e8f1`), every compile with
`CLORRAINE_SHADOW_CLEANUP=1` and the IR verifier active:

| Run | Jobs | Result |
|---|---|---|
| Embedded programs of `compiler/tests/*.rs`, both helper modes | 10,654 (exit 0: 6,428, exit 1: 4,226 expected rejections) | 0 failing jobs, 0 verifier reports, 0 differences |
| Corpus matrix (`tools/emission` inputs: spec, examples, benchmarks, fuzz seeds), 4 profiles x 2 helper modes + JSON | 2,133 (exit 0: 587, 1: 1,537, 2: 9) | 0 internal errors |
| Fuzz generator 0-255, 4 profiles x 2 helper modes | 2,048 (exit 0: 1,536, 1: 512) | 0 internal errors |
| `shadow_replay_spec_test --include-ignored` (registered inputs on every profile, embedded shapes, generated programs, dropped-event controls) | 9 tests | 9/9 pass |

This is the evidence the switch is measured against; the comparison is retired
with its legacy sites in 6.2.6.

Reference for the post-switch comparison (kept under `build/frozen-g2/`,
which is ignored):

- Commit `c84cfc85` (tree `505b53fb`; its parent `1f24f7f6` has tree `d0b1e8f1fdfc18a1362ed1a2933b65b2392fd439` and the same compiler sources); debug
  `clc` sha256 `3fa6395dccab89edec6756a1f83fd0439d89d67a64e250166611c0f9c6909d79` (`build/frozen-g2/clc-debug-c84cfc85`).
- Replay from the repository root at that commit, with
  `CLORRAINE_SHADOW_CLEANUP=1` set by the scripts:
  - `python3 build/frozen-g2/verify_sweep.py CLC OUT` (embedded programs of
    `compiler/tests/*.rs` in sorted file order, raw-string order within a file);
  - `python3 build/frozen-g2/vcorpus_sh.py CLC OUT` (`tools/emission`
    `enumerate_inputs` and `plan_jobs` over the four profiles);
  - `python3 build/frozen-g2/vfuzz_sh.py CLC OUT 256` (fuzzer generator seeds
    0-255);
  - `cargo test -p clc --test shadow_replay_spec_test -- --include-ignored`.
- Script hashes:
  - `ffe6964fefe3afbbeff24af4a49de5eecc5833447eace934d806b5f72731dede` build/frozen-g2/vcorpus_sh.py
  - `6354e5f614d35bb000a68807bd9c23f300b11cd6ef3acffd597b5c77d87add8f` build/frozen-g2/verify_sweep.py
  - `11eda03049d51797f1831f0f18015a4bf33b52ca076c30ef0021cde1754f854f` build/frozen-g2/vfuzz_sh.py

## Task 6.2.1: concrete bodies in the emitter

The emitter now writes the bodies the front end prepared, instead of
enumerating and specializing them itself.

**Owner ruling (2026-12-15): the comparison stays live through 6.2.2 and is
disabled at 6.2.3.** The plan disables it "with the first replaced
decision", meaning an ownership decision (a release, store or emptying).
6.2.1 changes only where the emitter gets its bodies and types; the
release, store and emptying decisions are still the emitter's own, so the
comparison remains independent. It is disabled with the first replaced
ownership decision (6.2.3), where the replay suite's live tests are ruled
on. A first draft of this task turned the comparison off; it was re-enabled
under this ruling.

### What changed

- **Facade.** `backend::ir` re-exports `ConcreteProgram`, `ConcreteBody` and
  `Origin` as raw `ir` items (ALLOWLIST: raw ir +3, variant ir +3, member ir
  +20); the non-IR part is unchanged. The boundary scanner reads `Item` in
  `impl Iterator<Item = &Ty>` as `backend::ast::Item` (a `printer` item), so
  `ConcreteBody::frame_types` now returns `Vec<&Ty>`.
- **Entry point.** `codegen::emit(program, concrete, profile, reports)` takes
  the prepared program; the driver passes it. It is a parameter, not a
  `Lowered` method: a `Lowered::with_*` attach row would have no backend
  consumer under ST-11, like `with_shadow` today.
- **Bodies and symbols from the prepared program** (`codegen.rs`,
  `program.rs`, `function.rs`): the body list and order (declared, instances,
  lifted), each body's graph, symbol key and substitution, instance symbol
  assignment, the generic collision report, instance and lifted prototypes,
  the private-function references, the generated helper symbol set, closure
  environment declarations, and the identities the slice discovery pass
  walks. Each body's return, parameter, local and temporary types (opaque
  temporaries resolved from their fill) and its W10004 frame types come from
  the `ConcreteBody`; the emitter's own temporary resolution
  (`resolve_temp_types` and its walk) is gone. `lifted_signature` and the
  environment name take the prepared body, so the lifted prototype no longer
  swaps the emitter's substitution.
- **Comparison.** Unchanged and live: the driver builds and attaches the
  manifest and calls `emit_shadowed`, which now also takes the prepared
  program; `CLORRAINE_SHADOW_CLEANUP` and `CLORRAINE_SHADOW_OMIT` work as
  before.

### Boundary decisions (03-02 Switch)

- The drop plan's root enumeration (`drop.rs` `drop_plan_roots`) keeps its
  own instance and lifted walk (moved into `drop.rs` as
  `lifted_root_bodies`) until recipes and helper bodies move (6.2.5): the test
  support that ST-05/ST-06 read builds an emitter from `Lowered` alone, with
  no prepared program, and must keep the printer's inventory.
- Test-support emitters (drop texts, helper inventory, struct units) get an
  empty body list; they write no body.
- Call target inference and per-call type arguments (`expr.rs`
  `resolved_call_type_args`) stay with the ABI and call task (6.2.2).
- Operand-level types inside expressions still go through the emitter's
  `substitute` (with the body's substitution and key) and closure tagging:
  they feed the store, release and initializer decisions that 6.2.3-6.2.5
  replace. Declared signatures keep their printer spelling of the written
  types (03-01).

### Evidence

Reference: `build/frozen-g2/clc-release-c84cfc85` (release) and the frozen
sweep scripts. Final head binaries, with the comparison live: debug
`9bbcc9ff…`, release `d40326ce…`.

- `make emission-diff BASE=c84cfc85` (run before the comparison was
  re-enabled; the re-enable touches only the driver's debug wiring): 2,133
  jobs (default 948, drop-helpers 948, json 237), 2,133 identical, 0
  differing, 0 panics.
- Embedded programs of `compiler/tests/*.rs` plus the host spec, example and
  benchmark inputs, both helper modes (`cdiff.py`, C bytes, exit status,
  stderr), final release head: 10,654 jobs, 0 differ.
- Emitted function symbols (every column-0 `cl_*` prototype and definition,
  in order, with exit status), the release reference against the release
  head before the re-enable, over the embedded programs (host, both helper
  modes) and the spec, example, benchmark and fuzz-seed inputs on all four
  profiles and both helper modes: 12,100 jobs, 6,934 with output, 603,505
  definitions and 140,471 prototypes compared, 0 differ.
- Frozen sweeps with the final debug head, comparison live: embedded 10,654
  jobs (exit 0: 6,428, 1: 4,226), 0 failing, 0 differences, 0 verifier
  reports; corpus 2,133 (0: 587, 1: 1,537, 2: 9), 0 internal errors; fuzz
  0-255 2,048 (0: 1,536, 1: 512), 0 internal errors. Each row matches the
  frozen one.
- `shadow_replay_spec_test --include-ignored`: 9/9, including the four
  dropped-event controls (each fails the compile with exit 101 and writes no
  output) and the four-profile registered replay.
- `cargo test --workspace --no-fail-fast` (debug): 6,122 passed, 7 failed, 11
  ignored. Failures: `editor_sources_spec_test` 3 (`vamos` not on the host
  PATH) and ST-11 4, the same set as at `c84cfc85`.
  `shadow_comparison_spec_test` 16/16, `approved_corrections_spec_test` 75/75
  and `ir_verifier_spec_test` 26/26 (both also in `--release`, run before the
  re-enable, which a release build ignores), `backend_boundary_spec_test`
  67/67.
- ST-11 red assertions: `no_record_entry_is_tagged_with_the_drop_decisions`
  (the 7 `drops` rows and their 3 count lines),
  `no_facade_item_is_a_drop_deciding_predicate` (`Types::duplicable`,
  `Types::emits_drop`), `no_facade_item_forwards_a_drop_deciding_predicate`
  (the two facade functions), `every_record_row_has_a_backend_consumer`
  (`Lowered::with_shadow`, `ir::place_spelling`). The new rows all have a
  consumer.

Known limitations: unchanged (no user-visible behavior changed).

## Task 6.2.2: planned ABI in the emitter

The emitter now takes every passing fact from the front end: the
by-value or by-address form of each formal, and each call's concrete type
arguments. The cleanup comparison stays live (owner ruling at 6.2.1: it is
disabled at 6.2.3; ABI is not a release decision).

### What changed

- **Planned parameter forms.** `BodyPlan::parameter_forms` spells each
  prepared body's formals: its definition, its prototype (declared and
  instance), the pointer-parameter set of the open body, and every direct
  call to it (`calls.rs` finds the callee's prepared body by module and name,
  or by name and the call's instance key). `BodyPlan::hidden_result` decides
  the hidden fixed-array result variable.
- **Program form table.** `ActionPlan::forms()` (`ParameterForms`) answers
  the formals no body plan lists: a function-pointer or closure type's
  parameters (`types.rs`) and a call through a `func` value. It holds the
  type keys of the struct types a `borrow` lends in place, collected from
  every declared struct, struct instance and prepared slot type. `plan()`
  fails (in every build mode) if a body formal's planned form disagrees with
  the table, so the table cannot drift from the body plans.
- **Call type arguments.** `ConcreteBody::call_type_args` now applies the
  printer's inference fallback: a recorded argument that stays opaque or
  names a type parameter is inferred from the call's concrete argument types
  against the callee's declared parameters, the callee resolved as the
  printer resolves it. The emitter reads them at each IR call site (values
  through `SiteIndex::site`, call statements through the new
  `SiteIndex::statement`), so the symbol, the argument conversions and the
  callee's forms all use the same arguments.
- **Removed from the emitter:** `is_pointer_param` (its `duplicable` use),
  `resolved_call_type_args` and its inference, and the args parameter of
  `instance_param_types`. The type spelling functions take a `Spelling`
  (type table plus form table) instead of `Types`.
- **Facade.** `ActionPlan` and the types it exposes are re-exported as raw
  `ir` items (ALLOWLIST: raw ir 55 -> 86, variant ir 144 -> 184, member ir
  252 -> 369; 188 rows, all `ir`); the non-IR part is unchanged. `SiteIndex`
  moved from `ir::shadow` to `ir::concrete` (same facade path), since it
  outlives the comparison. Two front-end signatures changed for the boundary
  scanner: `InitializerPlan::occurrence(&Expr)` is `pub(crate)` (it exposed
  the printer-tagged `ast::Expr` and had no caller), and
  `InitializerPlan::occurrences()` returns `btree_map::Values` (the scanner
  reads `Item` in `impl Iterator<Item = …>` as `ast::Item`).

### Boundary decisions (03-02 Switch)

- Module-initializer calls keep the type arguments their own lowering
  resolves (`program.rs` `init_call_type_args`, the backend's remaining
  `sema::infer_type_args` use); they move with the initializer plan (6.2.4).
  A call outside a prepared body therefore keeps its recorded arguments.
- `Types::duplicable` stays in the facade: its remaining backend uses are
  store decisions in `function.rs` (6.2.3). ST-11 is unchanged.
- A direct call to a callee with no prepared body (none in a clean compile)
  falls back to the program table on the callee's declared parameter types.

### Evidence

Reference: `build/frozen-g2/clc-release-c84cfc85` and the frozen sweep
scripts; head binaries debug `083067cc…`, release `2d10f83b…`. The cleanup
comparison is live throughout.

- `make emission-diff BASE=c84cfc85`: 2,133 jobs (default 948, drop-helpers
  948, json 237), 2,133 identical, 0 differing, 0 panics.
- Embedded programs of `compiler/tests/*.rs` plus the host spec, example and
  benchmark inputs, both helper modes (`cdiff.py`): 10,654 jobs, 0 differ.
- Prototype/call agreement (`build/tmp/p622/agree.py`), reference and head,
  over the embedded programs (host, both helper modes) and the spec,
  example, benchmark and fuzz-seed inputs on all four profiles and both
  helper modes: 12,100 jobs, 6,934 units, 581,601 declared `cl_*` symbols and
  778,851 calls checked. Every program function's definition matches its
  prototype (count, pointer-ness, types), and every call to a declared
  symbol has the declared argument count. On host, 6,452 units ran through
  `gcc -std=c99 -fsyntax-only` with `incompatible-pointer-types`,
  `int-conversion` and `implicit-function-declaration` as errors. The
  verdicts of the two binaries are identical on every job (0 differ).
  Findings present identically in both: 254 units declare a runtime deleter
  twice (the shim's `void *` prototype beside the standard library's `ffi`
  handle-typed one; no call or definition disagrees), and 5 test programs
  (both helper modes) fail gcc for reasons outside the ABI. Those are the
  `checker_conformance_spec_test` null-shape element programs (the
  documented null-shape hole: `int` from `void *`) and the
  `compiler_robustness_impl_test` inexact enum type-name call
  (`E<i32>(2)`).
- Frozen sweeps with the debug head, comparison live: embedded 10,654 jobs
  (exit 0: 6,428, 1: 4,226), 0 failing, 0 differences, 0 verifier reports;
  corpus 2,133 (0: 587, 1: 1,537, 2: 9), 0 internal errors; fuzz 0-255 2,048
  (0: 1,536, 1: 512), 0 internal errors. Each row matches the frozen one.
- `cargo test --workspace --no-fail-fast` (debug): 6,122 passed, 7 failed, 11
  ignored. Failures: `editor_sources_spec_test` 3 (`vamos` not on the host
  PATH) and ST-11 4. `shadow_replay_spec_test` 8/8 (1 ignored),
  `shadow_comparison_spec_test` 16/16, `backend_boundary_spec_test` 67/67.
- `approved_corrections_spec_test` 75/75 and `ir_verifier_spec_test` 26/26,
  debug and `--release`.
- ST-11 is unchanged: `no_record_entry_is_tagged_with_the_drop_decisions`
  (the 7 `drops` rows and 3 count lines),
  `no_facade_item_is_a_drop_deciding_predicate` (`Types::duplicable`,
  `Types::emits_drop`), `no_facade_item_forwards_a_drop_deciding_predicate`
  (the two facade functions), `every_record_row_has_a_backend_consumer`
  (`Lowered::with_shadow`, `ir::place_spelling`). The 188 new rows all have a
  consumer.

Known limitations: unchanged (no user-visible behavior changed).

## Task 6.2.3: stores, temporaries and clears from the plan

The cleanup comparison is off from this change on (owner ruling at 6.2.1:
it is disabled with the first replaced ownership decision). The driver no
longer builds the manifest or calls `emit_shadowed`;
`CLORRAINE_SHADOW_CLEANUP` and `CLORRAINE_SHADOW_OMIT` are ignored, and the
recorder code stays inert until 6.2.6. The debug IR verifier is now the net.

### Converted

The emitter reads the planned operations of the store it writes
(`codegen/plan.rs`: the statement's site, a fill's site, and the store being
written as `store_ops`):

- statements: `Move` (owned source, self-copy, runtime element comparison,
  raw-alias save, source clear), `MoveOut`, `MoveOutValue`, `StorePointer`
  (owned element, staged literal release and clear), `Discard` (release of
  the statement-local destination: literal, fixed-array call, closure call,
  struct conditional), a discarded fixed-array call result, and `Assign`
  (owned or plain store, owned conditional, save / stage / release-first
  order from `SaveOld` / `Stage`, raw-pointee field clears), with the
  reassigned-target release;
- fixed-array statement stores: the raw-alias compare-first order and the
  save decision from the operations, and the top-level owned decisions of
  the shared store core (literal, call, closure call, copy, conditional);
- materializations, statement and expression form: the refill release, the
  hoisted release (`BodyPlan::hoisted_release`, now public), the owned
  conditional fill, and the place and value move-outs.

Removed: the backend's `emits_drop` and the facade's `Types::emits_drop`
(a `drops` row), `raw_alias_store`, `value_reads_raw_root`, and the
`address_taken` field with the facade's `ir::address_taken_roots`. Every
converted point was first cross-checked against the legacy answer over the
embedded and registered programs; the only disagreement was a closure store
(legacy `needs_drop` true, planned plain store), where the legacy path also
wrote a plain store.

### Evidence (first part, `0ea95429`)

- Embedded C vs `clc-release-c84cfc85`: 10,764 jobs, 0 differ (the count
  includes the new runtime suite's programs).
- `make emission-diff BASE=c84cfc85`: 2,133 identical, 0 differing, 0 panics.
- Frozen sweeps with the debug head (comparison off): embedded 10,654
  (0: 6,428, 1: 4,226), 0 failing, 0 verifier reports; corpus 2,133
  (0: 587, 1: 1,537, 2: 9); fuzz 2,048 (0: 1,536, 1: 512); 0 internal errors.
- ST-04 `concrete_actions_stores_spec_test` 18/18, ST-12
  `approved_corrections_spec_test` 75/75, `ir_verifier_spec_test` 26/26,
  `codegen_run_spec_test` 54/54, `conditional_projection_residue_spec_test`
  230/230, debug and `--release`; `shadow_comparison_spec_test` 16/16;
  `cleanup_shapes_runtime_spec_test` 6/6 (its ignored four-profile test needs
  the m68k toolchain and `vamos`, not on the host PATH).
- Workspace: failures are `editor_sources_spec_test` 3 (`vamos`) and ST-11 4.
  ST-11 shrank: `Types::emits_drop` is gone from the `drops` entries and the
  predicate and forwarder lists.

### Converted in the second part

The rest of the store decisions now read the plan:

- **Nested parts.** A literal field, an array element or row, and a source a
  literal, array or arm moves are found by their own operand site
  (`BodyPlan::part`); the emitter reads the part's operations wherever it
  writes the nested store. Converted: the element and row stores of
  `emit_array_assign_to_at` (the owned conditional element, the source
  move, the row store core and `emit_prefix_row_assign_to`), the field
  stores of `emit_struct_literal_fields_at` (fixed-array field core, owned
  or per-arm-copy conditional field, source move), the field moves of
  `emit_arm_source_moves_with_target`, and the owned-field shape terms of
  `struct_literal_needs_stores` (an owned conditional field has an arm
  plan, an owned raw-pointee field empties its pointee).
- **Arms.** `refreshed_save` reads the arm's planned re-save of its
  destination and `emit_saved_store` the statement's second save
  (`arm_may_modify`, `may_modify` and `call_modes` are gone from the
  emitter); `emit_fixed_array_arm_source_move` reads the arm's clears; the
  take-alias capture of `emit_conditional_move_store` and
  `emit_fixed_array_conditional_assign` reads `ConditionalPlan::consumed_range`;
  `emit_take_alias` no longer asks whether the type owns (every caller
  already decides from the plan).
- **Statements.** `emit_struct_literal_store` stages the literal when the
  plan's first operation is `Stage`; the pointer store saves the old value
  when the plan saves it; the fixed-array conditional discard reads its arm
  plans (destination, read-only arm) and its release; the struct
  conditional discard stores through its destination when the plan does.
- **Expression forms** (`guards.rs`): the owned conditional arm, row,
  element and field moves of `conditional_move_arm_expr`, `row_memcpy_expr`,
  `array_element_store`, `struct_assign_expr` and
  `value_hands_over_storage_with` read the arm plan, the part's clears or
  the conditional plan.
- **Unread-local marker.** A drop, statement release or return release
  reads its place when the plan releases it there.
- **Fill duplicability.** The two `duplicable` tests in the fill forms are
  removed: the literal check rejects a fill of a non-duplicable element, and
  no corpus or embedded program reached either with a non-duplicable one.
- **`planned_or`.** Inside a planned statement it is now plan-only: a store
  the plan lists with no such operation does no such work. It keeps the
  emitter's own answer only outside a planned statement, in a module
  initializer (no body plan) or a return's store into the result (no
  statement site).

Removed: `store_value_is_stable`, `type_holds_handle`, `type_reaches_storage`,
`type_viewable`, `value_reads_reaching_storage`,
`element_store_reads_old_value`, `store_value_is_constant`,
`pointer_targets_local_storage`, `arm_roots_at_place` with
`struct_conditional_discard_safe`, `struct_arm_discard_safe` and
`discard_arm_needs_dest`, and the place half of `move_destination`. The
facade loses `Types::holds_handle` and `Types::reaches_storage` (`order`),
`Types::viewable` (`printer`), `ir::arm_may_modify` and `ir::stored_place`
(`ir`), and gains `BodyPlan::part` and `BodyPlan::arm` (`ir`).
`ir::ModifyFacts` stays although the backend no longer reads it: the ST-11
raw-member mutation control (`drop_boundary_spec_test`) injects a method
over it, and the control fails without it. Its rows join the ST-11 consumer
list until 6.2.6.

### Planner additions

- **Part ranges** (`BodyPlan::part`, `BodyPlan::arm`). Each literal field,
  array element or row, expression-filled element and moved source records
  the range of operations that stores or empties it, against the site or
  conditional arm whose operations hold them (an enclosing part replaces an
  inner one at the same site). The ranges index operations the verifier
  already walks; they add no operation.
- **Discards that own nothing.** A discarded fixed-array conditional plans
  its arms whether or not its elements own (`Store { transfer: false }`
  into the destination for an arm that does not read an owning place, no
  work for one that does), and a discarded struct conditional whose arms
  can both be stored, of a type that owns nothing, stores into its
  destination with `Store { transfer: false }`. Before, both were `NoWork`
  and the emitter decided by `arm_roots_at_place`. The verifier walks the
  new arm plans and stores (0 reports over the sweeps).
- New implementation tests in `concrete_actions_impl_test`: the part
  ranges of a field-stored literal with an owned array field, and the
  copy plans of the two discards (the discard test fails when the arms are
  planned only for an owning type).

### Remaining fallbacks (6.2.4 and later)

`planned_or` falls back to `needs_drop` only outside a planned statement.
Reached in the corpus and embedded programs:

- module initializers (6.2.4): the fixed-array store core (literal, copy,
  conditional), the conditional take captures, `emit_array_assign_to_at`
  elements, the field and arm-source moves,
  `emit_fixed_array_arm_source_move`, and the owned-field shape terms of
  `struct_literal_needs_stores`;
- a return's store into the result (6.2.4): the fixed-array store core's
  copy path (`return a;` with an owned array).

The expression-form and fill fallbacks in `guards.rs` were never reached
outside a planned statement. Out of scope as before: `program.rs` and
`cleanup.rs` (6.2.4), `drop.rs` with `needs_drop`, `duplicable`
(`drop.rs`) and `deleter_identities` (6.2.5).

### Evidence (task close)

Method: every decision was first cross-checked against the legacy answer
over the embedded and registered programs (10,678 jobs). The only
disagreements left were fresh nested values (a call element or field,
whose part has no source to empty, so the legacy source move wrote
nothing) and the fallbacks above; the cross-check is removed. Head
binaries: release `94d819fa…` (identical before and after the
`ModifyFacts` restore), debug `9edd6dc2…` (the sweeps; the restore adds one
facade re-export and no code).

- Embedded C vs `clc-release-c84cfc85` (`cdiff.py`): 10,654 jobs, 0 differ.
- `make emission-diff BASE=c84cfc85`: 2,133 jobs (default 948, drop-helpers
  948, json 237), 2,133 identical, 0 differing, 0 panics.
- Frozen sweeps with the debug head: embedded 10,654 (0: 6,428, 1: 4,226),
  0 failing, 0 verifier reports; corpus 2,133 (0: 587, 1: 1,537, 2: 9), 0
  internal errors; fuzz 0-255 2,048 (0: 1,536, 1: 512), 0 internal errors.
  Each row matches the frozen one.
- Debug and `--release`: `concrete_actions_stores_spec_test` 18/18,
  `approved_corrections_spec_test` 75/75, `ir_verifier_spec_test` 26/26,
  `codegen_run_spec_test` 54/54, `conditional_projection_residue_spec_test`
  230/230, `cleanup_shapes_runtime_spec_test` 6/6 (1 ignored: needs the m68k
  toolchain and `vamos`), `backend_boundary_spec_test` 67/67;
  `concrete_actions_impl_test` 23/23 (debug).
- `cargo test --workspace --no-fail-fast` (debug): 6,122 passed, 7 failed,
  11 ignored. Failures: `editor_sources_spec_test` 3 (`vamos` not on the
  host) and ST-11 4: `no_record_entry_is_tagged_with_the_drop_decisions`
  (`DeleterRef` and its 3 members, `Ownership::deleter_identities`,
  `Types::duplicable`, and the 3 count lines),
  `no_facade_item_is_a_drop_deciding_predicate` (`Types::duplicable`),
  `no_facade_item_forwards_a_drop_deciding_predicate` (the `duplicable`
  forwarder), `every_record_row_has_a_backend_consumer`
  (`ir::place_spelling`, `Lowered::with_shadow`, and now `ir::ModifyFacts`
  with `ModifyFacts::writable_captures`).

Known limitations: unchanged (no user-visible behavior changed).

## Task 6.2.4: initializer and exit plans in the emitter

The emitter now takes the exit cleanup, return and module-initializer
decisions from the plan. `needs_drop` is left only in `drop.rs` (6.2.5).

### Exits and returns (`cleanup.rs`, `control.rs`)

- **Defer runs.** Which `defer` blocks an exit runs, and whether a shared
  ladder rung can serve an exit (every `defer` of the scope reached), come
  from the exit's planned `ExitCleanup` steps, found by scope and the exit's
  marker or first statement. The emitter's own reachability (dominator trees
  of the body and of each deferred body, registration sites, the running
  contexts of nested deferred bodies) is removed. The order is the scope's
  registration order, which the plan's steps share.
- **Drops.** An exit's scope drop, a statement release (`ReleaseTemp`) and a
  return's temporary release are written only where the planned operations
  at that site release; the spelling stays with the type (6.2.5).
- **Pending results.** The superseded-result release reads
  `BodyPlan::result_continuation` at the return's site (`Always`, or
  `AfterDeferredStore` once a deferred return was written); the emitter's
  out-edge gate (`out_edge_defer`) is removed.
- **Return stores.** The owned conditional return reads the return's
  `SaveOld`, the source move after a returned value and the direct-return
  emptying (`return_source_needs_emptying`) read the value's planned
  clears, and the fixed-array return's copy core runs with the value's or
  the arm's planned operations as its store.
- **`planned_or`.** Its return-path fallback is gone: in a body a missing
  plan entry is no work everywhere (every such fallback the cross-check
  reached answered "no work").

### Module initializers (`program.rs`)

- **Ownership answers.** Every ownership question of the initializer walk
  (the 20 predicate uses, the take captures and the hoisted release) and the
  initializer fallback of every `planned_or` helper read
  `InitializerPlan::owns`; a type the initializer makes no value of owns
  nothing there. *Superseded below ("Initializer decisions by
  occurrence"): `owns` is removed.*
- **Retention and release schedule.** `retains` and `keeps_owners` come from
  the plan. The owners an initializer took over are matched, in
  registration order, with the plan's `registered` slots (a debug assertion
  checks the counts), and both the per-binding releases (`releases`) and the
  module-end releases (`module_releases`) are written from the plan's slot
  lists, each with its slot's type.
- **Move-outs.** A move-out statement after a binding's store is written
  where the plan's `clears` or `kept` name that slot and position.
- **Call type arguments.** A call that writes none takes the plan's
  inferred arguments (`InitializerPlan::call_type_args`); the emitter's
  `init_call_type_args` and its `sema::infer_type_args` use are gone.

Facade: `Types::stores_view_storage`, `Types::is_lend_capable` and
`Ownership::launders_view_pointers` (`printer`), `sema::infer_type_args`
(`order`) and `ir::ModifyFacts` with its three members (`ir`; the ST-11
raw-member control no longer names it after `f08db7fb`) are removed;
`InitializerPlan::owns`, `InitializerPlan::call_type_args`,
`BodyPlan::part` and `BodyPlan::arm` stay as `ir` rows. The non-IR part
shrank.

### Planner additions

- **Return value parts.** `plan_return` records the returned value's work
  (store into the result and the emptying of its sources) as the value's
  part, so the return-copy store reads it like any nested store. It indexes
  operations the verifier already walks.
- **Initializer ownership** (`InitializerPlan::owns`). The initializer walk
  records every concrete type it asked whether it owns, with the answer;
  the plan answers from that record, then from its own expressions'
  releases. It is the predicate the walk's verified slots were decided
  with; it adds no operation and the verifier does not check it
  separately. *Removed below by the owner's ruling.*
- **Initializer call type arguments** (`InitializerPlan::call_type_args`,
  new `initializers/type_args.rs`). Inferred for every call that writes
  none, with the emitter's callee, receiver and parameter rules
  (`concrete::resolve_callee` made crate-visible). Not an ownership
  decision; the verifier does not check it.
- New implementation test in `concrete_actions_impl_test`: inferred
  arguments and ownership answers of two initializers.

### Not translated, with the owner

*Resolved below ("Initializer decisions by occurrence").* Initializer
decisions that stay structural in the emitter, now answered
from the plan's ownership record: operand pins, call modes (read from the
declaration or func type, as the plan's `InitCall` records them),
emptyings other than move-out statements (moved literal fields, arm and pin
moves), and the save of an owned conditional field store, which the shared
conditional store core releases or empties by address. The plan's `saves`
are not read. These follow the plan only through `owns` and the debug
registration check. Translating them needs the lowered initializer values
to carry their expressions. No task in the plan covers this yet; it needs
an owner decision.

For 6.2.5: `drop.rs` (`needs_drop` and its 12 uses, the drop spelling by
type rather than recipe, helper bodies, `deleter_symbol` with
`deleter_identities`) and the facade's `Types::duplicable` and `DeleterRef`
rows. The shadow recorder's `needs_drop` use in `emit_drop_expr` goes with
the recorder (6.2.6).

### Evidence

Method: each decision was cross-checked against the legacy answer over the
embedded and registered programs (10,682 jobs) before the switch. The only
disagreements were a returned fresh call (the legacy source move wrote
nothing), a rung test of an exit whose cleanup is inlined either way, and
closure temporaries in the emitter's output-free planning pass; every
initializer answer, registration, release order and move-out matched. The
cross-check is removed. Head: release `94b77ef6…` (identical before and
after the `ModifyFacts` removal), debug `7729524f…`.

- `make emission-diff BASE=c84cfc85`: 2,133 jobs (default 948, drop-helpers
  948, json 237), 2,133 identical, 0 differing, 0 panics.
- Embedded C vs `clc-release-c84cfc85` (`cdiff.py`): 10,660 jobs, 0 differ.
- Frozen sweeps with the debug head: embedded 10,660 (0: 6,434, 1: 4,226),
  0 failing, 0 verifier reports; the frozen row is 10,654 (0: 6,428), and
  the 6 new jobs are the three new implementation-test programs, which all
  compile. Corpus 2,133 (0: 587, 1: 1,537, 2: 9) and fuzz 0-255 2,048
  (0: 1,536, 1: 512), 0 internal errors; both match the frozen rows.
- Debug and `--release`: ST-05 `initializer_actions_spec_test` 15/15, ST-12
  `approved_corrections_spec_test` 75/75,
  `module_initializer_integrity_spec_test` 66/66,
  `defer_integrity_spec_test` 16/16, `ir_verifier_spec_test` 26/26,
  `cleanup_shapes_runtime_spec_test` 6/6 (1 ignored: needs the m68k
  toolchain and `vamos`), `backend_boundary_spec_test` 67/67;
  `concrete_actions_impl_test` 24/24 (debug).
- `cargo test --workspace --no-fail-fast` (debug): 6,123 passed, 7 failed,
  11 ignored. Failures: `editor_sources_spec_test` 3 (`vamos`) and ST-11 4:
  `no_record_entry_is_tagged_with_the_drop_decisions` (`DeleterRef` and its
  3 members, `Ownership::deleter_identities`, `Types::duplicable`, and the
  3 count lines), `no_facade_item_is_a_drop_deciding_predicate` and
  `no_facade_item_forwards_a_drop_deciding_predicate` (`Types::duplicable`),
  `every_record_row_has_a_backend_consumer` (`ir::place_spelling`,
  `Lowered::with_shadow`; the `ModifyFacts` rows are gone).

Known limitations: unchanged (no user-visible behavior changed).

### Initializer decisions by occurrence (owner ruling)

The owner ruled that `InitializerPlan::owns` goes: a per-type "does this
own" table is the alternative AR-04 rejected. The four remaining kinds of
initializer decision are translated from the plan's per-occurrence records,
and `owns` is gone from the plan, the walk and the facade.

**Partial work kept.** An earlier, unreported attempt had left about 240
uncommitted lines: `ir::Value::occurrence` (the initializer expression a
value was lowered from, numbered in source pre-order, set by
`lower_global` through `InitializerPlan::occurrence_number`, kept by every
rebuilt value), registrations from the plan's registered slots at the
value's occurrence (`init_takes_over`), call modes from
`InitCall::occurrence`, and conditional field saves from
`InitSave::occurrence`. Its release build gave 0 differences over the
10,660 embedded jobs; it was kept and finished.

Emitter (`codegen/plan.rs`, `program.rs`, `function.rs`, `guards.rs`,
`array_arms.rs`):

- **Pins.** An operand is pinned exactly where the plan's `pins` list one
  at its occurrence; the copy's source emptyings run when the pin holds an
  owned slot (`InitPin::slot`). The lazily evaluated "would a pin run here"
  question reads `unpinned` (owned operands the order rule leaves in
  place); `init_pin_takes_over`, `init_pin_field_moves` and the per-type
  pin answer are removed.
- **Call modes.** From the `InitCall` at the call's occurrence;
  `call_param_modes` is removed.
- **Emptyings.** Every zeroing of an init local's position in a store (a
  moved arm, a moved literal field, a pin's sources, an arm or field source
  in the shared store core) is written only where the plan's `emptyings`
  name that local's occurrence and position. The store core's source-move
  decisions for an element, a row, an arm and a field (`guards.rs` and the
  element loop) read `init_moves_sources` (a planned emptying below the
  value) instead of a type.
- **Conditional saves.** A conditional field, a conditional element and a
  projected conditional field (`(c ? a : b).p`) move through a save
  exactly where the plan releases a save at that occurrence (`init_saves`).
- **Value shape.** The remaining questions are about the value an
  expression makes, before or without any operation the walk records at
  that expression: whether a literal stays one compound literal or needs
  field stores (an owned conditional or pointee field), whether an early
  field store or a view element binds a non-owned copy, whether a template
  binds, whether a literal field or arm moves on, whether a fixed-array
  store (literal, call, conditional, prefix row) takes the owned path, and
  the take captures. They read `InitializerPlan::release_at(occurrence)`,
  the plan's release recipe of that expression (`Occurrence::release`, part
  of the ST-05 interface), now checked against the expression by the
  verifier. This is the part the operations do not express: recording each
  of these shapes as an operation would need the walk to record an outcome
  per expression for questions it asks hypothetically (needs-stores,
  needs-materialization) or for values that move without any emptying (a
  fresh call result, a compound literal's field).
- `guards.rs`: the fallbacks of the `Materialize` fills (the hoisted
  release, the re-filled drop, the fill stores and their move-outs) are
  `planned_only`; an initializer value is never a `Materialize`, `Temp` or
  fill (`lower_global` makes none, and the scan reached none).

Planner (`ir/actions/initializers*`):

- `InitializerPlan::release_at(occurrence)`, `pins()` (`InitPin {
  occurrence, slot }`, the operands evaluated into slots of their own, in
  evaluation order), `unpinned()`, `emptyings()` (`InitEmptying {
  occurrence, path, guard }`: every position a store empties because it
  moved the value on, of owned slots and of slots nothing releases, such as
  inside a `take` argument; the move-outs of kept positions are not among
  them). `owns()` and the walk's ownership record are removed.
- Walk fidelity, found by the C comparison: a callable read from a
  func-typed field path (`b.get(...)`) had no type in the walk, so it was
  never pinned (the emitter pinned it), and `lower_callable` now takes the
  binding's or field's declared type; an owned fixed array copied from a
  slot into a new slot empties its source (the store core always did), so
  `bind` records that emptying.

Verifier (`verify/init_exprs/records.rs`, new; run after the lent-owner
check of each binding), against the binding's expression and the checker's
types:

- every expression has a release recipe exactly when its type owns
  storage, of its own type (`MissingDrop`, `DoubleRelease`);
- every call record names a call expression of its span
  (`InvalidCleanupContinuation`);
- a pin's slot is a registered owned slot made for the pin at the pinned
  expression, and a pinned owner holds one wherever the initializer
  registers owners (`MissingDrop`, `InvalidCleanupContinuation`);
- an unpinned operand owns storage where the initializer registers owners
  (`DoubleRelease`, `InvalidCleanupContinuation`);
- an emptying belongs to an expression whose value owns storage
  (`LiveOverwrite`);
- a released save is that of a conditional whose value owns storage
  (`DoubleRelease`).

Six seeded tests (`verify/seeds_records.rs`) remove or corrupt one record
each and get the named report. `concrete_actions_impl_test`: the ownership
test reads release recipes by call occurrence, and a new test checks a
pinned literal's slot, the String it moved emptied, and an element read
left unpinned.

Facade: `InitializerPlan::owns` removed; added `ir` rows `InitPin`,
`InitEmptying` (raw, with their members), `InitializerPlan::{release_at,
pins, unpinned, emptyings, occurrence_number}`, `InitCall::occurrence`,
`InitSave::occurrence`, `Value::occurrence`. The non-IR part is unchanged.

Evidence (head: release `cb65dfc0…`, debug `7f9b0870…`):

- `make emission-diff BASE=c84cfc85`: 2,133 jobs (default 948,
  drop-helpers 948, json 237), 2,133 identical, 0 differing, 0 panics.
- Embedded C vs `clc-release-c84cfc85` (`cdiff.py`): 10,662 jobs, 0
  differ.
- Frozen sweeps with the debug head: embedded 10,662 (0: 6,436, 1: 4,226),
  0 failing jobs, 0 verifier reports; the 8 jobs over the frozen 10,654
  are the new implementation-test programs (6 from `25c48ad9`, 2 here),
  which all compile. Corpus 2,133 (0: 587, 1: 1,537, 2: 9) and fuzz 0-255
  2,048 (0: 1,536, 1: 512), 0 internal errors; both match the frozen
  rows.
- Debug and `--release`: ST-05 `initializer_actions_spec_test` 15/15, ST-12
  `approved_corrections_spec_test` 75/75,
  `module_initializer_integrity_spec_test` 66/66, `ir_verifier_spec_test`
  26/26, `cleanup_shapes_runtime_spec_test` 6/6 (1 ignored),
  `backend_boundary_spec_test` 67/67, `concrete_actions_impl_test` 25/25.
- `cargo test --workspace --no-fail-fast` (debug): 6,130 passed, 7 failed,
  11 ignored. Failures: `editor_sources_spec_test` 3 (`vamos`) and ST-11 4,
  unchanged: `no_record_entry_is_tagged_with_the_drop_decisions`
  (`DeleterRef` and its 3 members, `Ownership::deleter_identities`,
  `Types::duplicable`, the 3 count lines),
  `no_facade_item_is_a_drop_deciding_predicate` and
  `no_facade_item_forwards_a_drop_deciding_predicate`
  (`Types::duplicable`), `every_record_row_has_a_backend_consumer`
  (`ir::place_spelling`, `Lowered::with_shadow`).

Known limitations: unchanged (no user-visible behavior changed).

## Task 6.2.5: releases spelled from planned recipes

Every release the emitter writes, inline or in a generated helper body, now
spells the recipe the plan built for the released value's type: the helper
call when the recipe names a helper, the handle's planned deleter, the box
helper, the struct's planned owned fields in declaration order, the fixed
array's extents and element recipe, and a growable array's element recipe
then its buffer. `needs_drop` and every `duplicable` call are gone from the
backend.

### Emitter (`drop.rs`, `program.rs`, `codegen.rs`, `test_support.rs`)

- **Recipe spelling.** `emit_drop_expr(c, ty)` takes the plan's recipe for
  the concrete type (`ActionPlan::recipe_of`) and spells it; parts (fields,
  elements, the buffer) are spelled from the parent recipe's own ids. Every
  call site was already gated by planned operations (6.2.3/6.2.4), so the
  lookup only chooses the spelling; a type the plan built no recipe for
  writes nothing. The expression form follows `Recipe::expression`.
- **Helper bodies.** The struct and fixed-array helper inventory, its
  prototypes, the collision set (`generated_helper_symbols`) and the bodies
  come from `ActionPlan::helpers()` and the recipe each helper names; the
  forced variant is the plan's (`CLORRAINE_FORCE_DROP_HELPERS=1` is read
  once, by the driver). Box helper bodies spell the boxed element's recipe.
- **Removed:** `needs_drop`, the emitter's helper plan (`DropPlan`,
  `compute_drop_plan`, the drop-root walk, `lifted_root_bodies`,
  `plan_node`, `node_cost`, the force switch), `deleter_symbol` over
  `deleter_identities` (now the recipe's `Deleter`), `first_function_by_name`,
  `instance_subst`, and the body index (`body_index`, `Emitter::bodies`). The
  parameter-name lookup it served (`param_c_names`) reads the prepared
  bodies' graphs instead.
- **Plan before collection.** `Emitter::new` takes the plan, so the helper
  symbols are reserved when the program tables are collected; with the plan
  attached after collection an `ffi` declaration spelling a drop helper was
  no longer rejected (`deep_type_walks_impl_test` caught it).
- **Shadow recorder.** Its `needs_drop` test is gone without changing the
  recorder: an event is a release that wrote text, and every written release
  now has a recipe. The recorder itself goes in 6.2.6.
- **Test support.** `drop_expr_texts` and `planned_drop_helpers` plan the
  program themselves (`Lowered::action_plan(forced)`) and spell from that
  plan; the spec tests' call shapes are unchanged. `test_support::body_index`
  and its two implementation tests in `codegen_internals_impl_test` are
  removed with the index. Consequence: ST-06's "the plan's helper inventory
  is the printer's" (`concrete_actions_spec_test`) now compares the plan with
  the plan's own inventory through the emitter; it passes trivially and is
  pre-switch evidence (03-02 Switch).

### Planner

- `RecipeKind::Growable` gains `buffer`, the recipe of the `data` field
  (the old emitter hard-coded `Buffer`). The verifier's recipe coverage
  checks it against the declared field.
- After bodies and initializers the plan builds the recipes the helpers
  spell: every helper type and every boxed element (an unnameable deleter
  there is a planning error, where the emitter used to panic), then every
  other type the helper plan sized (needed by test support's queries; a
  deleter they cannot name decides nothing). They are appended, so the ids
  operations name are unchanged.
- `ActionPlan::recipe_of(ty)` (a nullable type shares its non-null form's
  recipe) and the facade method `Lowered::action_plan(forced)`.

Facade: removed `Types::duplicable`, `Ownership::deleter_identities`,
`own::DeleterRef` with its three members and the three `drops` count lines,
and the rows no backend code uses any more: `Ownership::instances`,
`Types::struct_type_params`, `own::lifted_needs_specialization`,
`types::instance_bindings`, `borrow::is_view`. Added `ir` rows
`Lowered::action_plan`, `ActionPlan::recipe_of`,
`RecipeKind::Growable::buffer`. The non-IR part shrank.

### Evidence

Head: release `76d9190c…`, debug `c1ae96a9…`.

- `make emission-diff BASE=c84cfc85`: 2,133 jobs (default 948,
  drop-helpers 948, json 237), 2,133 identical, 0 differing, 0 panics.
- Embedded C vs `clc-release-c84cfc85` (`cdiff.py`, both helper modes):
  10,662 jobs (5,331 programs x ordinary and forced), 0 differ.
- Frozen sweeps with the debug head, both helper modes, comparison on:
  embedded 10,662 (0: 6,436, 1: 4,226), 0 failing, 0 verifier reports;
  corpus 2,133 (0: 587, 1: 1,537, 2: 9) and fuzz 0-255 2,048 (0: 1,536,
  1: 512), 0 internal errors; all match the frozen rows (the 8 embedded jobs
  over 10,654 are the implementation-test programs added in 6.2.4).
- `make drop-helpers` (SDK container, forced helpers): ASan
  `codegen_run_spec_test` 54/54, `corpus_spec_test` 6/6,
  `array_value_integrity_spec_test` 42/42, `deep_type_walks_spec_test`
  76/76, `run_fault_spec_test` 6/6, `fuzz-smoke` 30 cases 0 failures,
  `corpus-amiga` all match, `run-fault-amiga` 16 + 15 faults match: all legs
  passed.
- Debug and `--release`: ST-05 15/15, ST-12 75/75, `ir_verifier_spec_test`
  26/26, `cleanup_shapes_runtime_spec_test` 6/6 (1 ignored),
  `backend_boundary_spec_test` 67/67, `codegen_run_spec_test` 54/54,
  `corpus_spec_test` 6/6, `deep_type_walks_spec_test` 76/76,
  `array_value_integrity_spec_test` 42/42; `drop_boundary_spec_test` 10/11.
- `drop_boundary_spec_test` (ST-11): only
  `every_record_row_has_a_backend_consumer` is red, on
  `ir::place_spelling` and `Lowered::with_shadow` (6.2.6). The three
  `drops` tests are green.
- `cargo test --workspace --no-fail-fast` (debug): 6,131 passed, 4 failed,
  11 ignored: `editor_sources_spec_test` 3 (`vamos`) and the ST-11 row above.

Known limitations: unchanged (no user-visible behavior changed).

## Task 6.2.6: comparison instrumentation retired

The debug cleanup comparison is gone with its legacy sites, releases name the
recipe of the operation that plans them, and ST-11 is green.

### Removed

- **Recorder:** `cbackend/src/codegen/shadow.rs` and `shadow/compare.rs`,
  `emit_shadowed`, `run_recorded`, the emitter's `shadow*` fields and every
  hook (arm, site, exit, defer-marker, drop-site, initializer-owner and
  move-out notes, pending expression events, line commits). The hooks only
  touched the recorder; the wrappers they leave behind
  (`emit_guards_at`, `guard_expressions_at`, `storage_move_zero_expr_at`,
  `place_move_zero_expr_at`) are folded into their callers.
- **Manifest:** `front/src/ir/shadow.rs` and `shadow/initializers.rs` (no
  other module used them), the planner's `values` record and
  `value_operand` that only the manifest read, with `return_stores_first`
  and `expression_fill_releases_first`, and `ActionPlan::modules`.
- **Facade:** `Lowered::with_shadow` and `Lowered::shadow`,
  `ir::place_spelling`, and `ir::{BodyEvents, BodyKey, Event, EventKind,
  EventSite, EventTarget, Manifest}` with their variants and members: 36
  `ir` rows. The driver no longer reads `CLORRAINE_SHADOW_CLEANUP` or
  `CLORRAINE_SHADOW_OMIT` (it stopped attaching the manifest at 6.2.3); the
  two spec tests that `env_remove` them are unchanged and the removal is
  harmless.
- **Test:** `shadow_comparison_spec_test.rs` (16 tests). Every test was
  comparison-specific: hand-built manifests compared after one mutation, and
  the derived manifest's body list, events and determinism. Its evidence is
  frozen above (6.1.1).

### Releases name their operation's recipe (ruling on `recipe_of`)

A top-level release spells the recipe id its operation names:

- scope drops (`Release` at the drop site), statement and return temporary
  releases (`Release` of that place), reassigned targets (`Release` of the
  target place), discard destinations (`Release` of the pointee), pointer
  stores, superseded results (`ResultContinuation::recipe`), materialization
  re-fills and guarded fill releases (the fill's `Release`), saves
  (`ReleaseSaved`; an owned conditional store's from the conditional's own
  site), and the array stores of the shared store core (`Release` of the
  place or pointee);
- initializer releases after a binding's store and at the module's end
  (the slot's `recipe`);
- fields, elements and buffers from the parent recipe's ids, helper bodies
  from the recipe each helper names.

Where a site holds several releases, the one whose recipe releases a value of
the released type is taken. A debug assertion checks every planned recipe
against the type's recipe, and that a body never lacks one where it releases;
the debug sweeps ran with both active.

`recipe_of(type)` remains only where no operation carries a recipe:

1. stores a module initializer writes through the shared store core
   (`emit_planned_release` with no operation, debug-asserted to happen
   outside any body): the initializer plan has no per-store operations;
2. an owned fixed-array literal stored element by element into a field of
   a literal being built field by field: the field's storage is fresh, the
   plan releases nothing there, and the release of its empty elements is
   kept so the C is unchanged (4 embedded jobs reach it);
3. the box helper bodies, written for every boxed type the program names;
4. test support (`drop_expr_texts`), which queries types with no operation.

### Other dead code

- `planned_or` fallbacks in `guards.rs` (7): the expression-form store
  renderers (`conditional_move_expr`, `struct_assign_expr`,
  `array_assign_expr`, `array_element_store`, `row_memcpy_expr`,
  `value_hands_over_storage`) are reached only from a `Materialize` fill,
  which an initializer never holds, so their initializer fallback never ran
  (a scan of 10,688 jobs confirmed none was evaluated) and they read the
  plan alone. The remaining fallbacks answer from the initializer plan and
  were reached by initializers.
- `planned_drop_helpers`-era test support: the release text for test
  queries lives in `test_support.rs`.

### Facade counts

Non-IR rows before and after this task: 424 (order 30, printer 394); the
task removed only `ir` rows (677 to 641). Every remaining row has a backend
consumer (ST-11 `every_record_row_has_a_backend_consumer`).

### Evidence

Head (on `7ea38dcb`): release `86e4a019…`, debug `d6b74475…`.

- `make emission-diff BASE=c84cfc85`: 2,133 jobs (default 948,
  drop-helpers 948, json 237), 2,133 identical, 0 differing, 0 panics.
- Embedded C vs `clc-release-c84cfc85` (`cdiff.py`, both helper modes):
  10,664 jobs, 0 differ. The job list lost the removed test's program and
  gained the two new `concrete_actions_spec_test` programs of `7ea38dcb`.
- Frozen sweeps with the debug head, verifier only (copies of the frozen
  scripts without the shadow switch, `build/tmp/p626`): embedded 10,664
  (0: 6,438, 1: 4,226), 0 failing, 0 verifier reports, 0 assertion stops;
  corpus 2,133 (0: 587, 1: 1,537, 2: 9) and fuzz 0-255 2,048 (0: 1,536,
  1: 512), 0 internal errors.
- `make drop-helpers`: ASan `codegen_run_spec_test` 54/54,
  `corpus_spec_test` 6/6, `array_value_integrity_spec_test` 42/42,
  `deep_type_walks_spec_test` 76/76, `run_fault_spec_test` 6/6,
  `fuzz-smoke` 30 cases 0 failures, `corpus-amiga` all match,
  `run-fault-amiga` 16 + 15 match: all legs passed.
- Debug and `--release`: ST-05 15/15, ST-12 75/75, `ir_verifier_spec_test`
  26/26, `cleanup_shapes_runtime_spec_test` 6/6 (1 ignored),
  `backend_boundary_spec_test` 67/67, `drop_boundary_spec_test` (ST-11)
  11/11, `codegen_run_spec_test` 54/54, `corpus_spec_test` 6/6,
  `deep_type_walks_spec_test` 76/76, `array_value_integrity_spec_test`
  42/42.
- `cargo test --workspace --no-fail-fast` (debug): 6,118 passed, 3 failed
  (`editor_sources_spec_test`, `vamos`), 11 ignored.

Known limitations: unchanged (no user-visible behavior changed).

### Ruling: the helper-inventory spec test replacement (6.2.5/6.2.6)

Once the emitter spelled the plan's helpers, the `concrete_actions_spec_test`
assertion that compared the plan's helper inventory with the printer's became a
self-comparison. It was a migration check. The independent spec author
replaced it (`7ea38dcb`) with three tests that read the helpers out of the
emitted C and check them against inventories derived from the program text in
both helper modes, with C mutations a missing, extra or uncalled helper fails.
For deep chains only the documented 32-field inline bound is asserted, not the
helpers' exact placement.

## Phase 6 review fixes

Start: HEAD `baef73ea` (6.2.6 = `d409b90b`); the AC3 ruling (`16bce3a5`)
landed during the work. The correctness review's seven minor findings and
the ruling that removes `ActionPlan::recipe_of` from the facade.

### `recipe_of` removed (RD-02 AC3)

`ActionPlan::recipe_of` and the plan's type index are gone. Its four uses:

1. **Box helper bodies.** The plan builds the `Box<T>` recipe of every boxed
   element and lists them (`ActionPlan::box_helpers`). Each helper pair is
   written from that list, and the body releases the element by the box
   recipe's element recipe.
2. **Initializer store core.** Initializer code that hands a value to the
   shared store core binds the recipes its plan records for that value and
   for the elements, fields and arms stored inside it (`release_at` of each
   occurrence): the three field stores of `emit_init_literal_fields` and
   the fixed-array fill of `materialize_init_local`. A store-core release
   with no operation takes the bound recipe of the released storage's type.
   A debug assertion requires a binding for every such release inside an
   initializer, and another that none happens inside a body.
3. **Owned array literal stored into a field still being built (RV6-004).**
   The plan already names this release. A fixed-array field's store
   releases its destination, and for a literal staged before the store that
   destination is `Target::Saved(0)`, which the emitter's target filter left
   out. The emitter now accepts it and writes nothing the plan did not
   release. The earlier ledger was inaccurate about the four jobs that
   reached the fallback: only `approved_corrections_spec_test-23` is a body
   (the staged literal). The other three (`cleanup_shapes_runtime_spec_test`
   44 and 47, `evaluation_order_and_temporaries_impl_test-18`) are
   initializers and now go through item 2.
4. **Test support.** `drop_expr_texts` matches each queried type against
   the plan's own recipe list inside test support, so the facade is not
   widened. Only `codegen_internals_impl_test` calls it; no spec test's
   call shape forces a type query.

Facade: `-ActionPlan::recipe_of`, `+ActionPlan::box_helpers` (both `ir`).
The counts are unchanged (ir 641, order 30, printer 394; non-IR 424).

**Recipe-type assertion.** The earlier ledger claimed the assertion
covered "every chosen recipe". In fact it ran only in
`emit_planned_release`, and it compared against `recipe_of`. Now one entry
(`emit_typed_release`) checks that the recipe's own type is the released
value's type, with no facade accessor. Every top-level release goes through
it:

- planned releases;
- place releases: scope drops, reassigned targets, statement and return
  temporaries;
- discards and superseded results;
- materialization refills, in both statement and expression form;
- initializer slot releases (the owner's type now travels with it).

Field, element and buffer releases spelled from the parent recipe's ids are
not checked separately.

### Findings

- **RV6-001.** An owned conditional's arm source is zeroed only where the
  arm's plan, or else the nested value's part, empties it. In a module
  initializer, the plan's emptyings decide.
- **RV6-002.** An exit, and the normal end of a scope, now run their
  planned `ExitCleanup.steps` in order, mapped to the scope's actions.
  Before switching, a scan of 10,688 jobs showed that steps and the written
  actions agree exactly at every exit (1,170) and scope end (14,268). A
  ladder rung is shared by every exit that jumps to it, so it still runs
  the scope's whole action list. A debug assertion at each jump requires
  the exit's planned steps to equal that list, newest first, and a debug
  assertion requires every exit to have its planned cleanup (made an
  internal error in every build by RV7-002 below).
- **RV6-003.** Each registered initializer owner carries the expression
  occurrence whose value it holds, and the pairing with the plan's slots
  asserts that each owner's occurrence is its slot's.
- **RV6-005.** New verifier check (`verify/indexes.rs`, run after the flow
  check):
  - every part range lies inside its owner's operation list;
  - a part starts where its previous sibling in the same list ends;
  - nested parts lie inside their enclosing part, which ends with its last
    nested part;
  - every field range lies inside its site's list and equals that field's
    part range.

  The seed `seeds_indexes::an_emptied_part_range_is_reported` empties each
  of the 10 parts of a field-by-field literal store (literal fields,
  elements, a conditional field) one at a time; each is reported. Without
  the check the first one, `[0, 0]`, verifies clean. The check runs after
  the flow check because two existing seeds remove arm operations, which
  also shifts the index. Their flow defect is reported first, as before.
- **RV6-006.** A `Move` whose plan is `[NoWork]` is the planner's answer
  for an owned value moved into the place that already holds it. The
  emitter now writes nothing for it, explicitly, instead of counting it as
  owned for the self-copy skip and the address comparison.

### Evidence

Release `7dd889ed…`, debug `c5494c57…` (`build/tmp/p6r`):

- `make emission-diff BASE=c84cfc85`: 2,133 jobs (default 948, forced
  helpers 948, json 237), 2,133 identical, 0 differing, 0 panics.
- `cdiff.py` against the frozen release, both helper modes: 10,664 jobs,
  0 differ.
- Frozen sweeps, verifier only (debug, every new assertion active):
  embedded 10,664 (0: 6,438, 1: 4,226), 0 failing; corpus 2,133
  (0: 587, 1: 1,537, 2: 9), 0 internal errors; fuzz 0-255 2,048
  (0: 1,536, 1: 512), 0 internal errors.
- `make drop-helpers`: all legs passed. ASan `codegen_run_spec_test` 54/54,
  `corpus_spec_test` 6/6, `array_value_integrity_spec_test` 42/42,
  `deep_type_walks_spec_test` 76/76, `run_fault_spec_test` 6/6;
  `fuzz-smoke` 30 cases, 0 failures; `corpus-amiga` all match;
  `run-fault-amiga` 16 + 15 match.
- Debug and `--release`:
  - ST-05 15/15, ST-12 75/75;
  - `ir_verifier_spec_test` 26/26;
  - `cleanup_shapes_runtime_spec_test` 6/6 (1 ignored);
  - `backend_boundary_spec_test` 67/67;
  - `drop_boundary_spec_test` 11/11;
  - `codegen_run_spec_test` 54/54, `corpus_spec_test` 6/6;
  - `deep_type_walks_spec_test` 76/76, `array_value_integrity_spec_test`
    42/42;
  - `module_initializer_integrity_spec_test` 66/66;
  - `concrete_actions_spec_test` 26/26, `concrete_actions_impl_test` 25/25.
- `clc-front` unit tests 612/612.
- `cargo test --workspace --no-fail-fast` (debug): 6,119 passed, 3 failed
  (`editor_sources_spec_test`, `vamos`), 11 ignored.

Known limitations: unchanged (no user-visible behavior changed).

### Re-check follow-ups (RV7)

The correctness re-check closed RV6-001 to RV6-007 and raised two minor
items. Start: HEAD `5f69dc8e` (`6ad50f16`, a docs commit, landed during
the work).

- **RV7-001 (`verify/indexes.rs`).** The structural check never bounded a
  part with no following sibling and no enclosing part: the last element
  of an array-literal store, or a lone top-level part such as a return
  value or a moved-out value. An emptied range there verified clean, and
  the C lost the source emptying.
  - **Fix: the planner records the extent.** When the planner keeps a
    list's parts, it also records, for each sibling group (the parts of
    one owner list whose operands share the enclosing operand, or a part
    alone at its site), the extent the group covered as it was planned.
    The verifier requires each group's indexed parts to tile that extent
    exactly, from its start to its end, with no gap. It also requires
    every indexed part to belong to a recorded group.
  - **Why not check operation targets.** The other option was to check
    that each part's operations target storage under its operand. It
    would pass an emptied part vacuously, since an empty part has no
    operations to check.
  - **The extent's limit.** It is built from the same record calls, so it
    guards the index the emitter reads against later corruption. It would
    not catch a range the planner recorded wrong in the first place; the
    flow check of the operations themselves covers that.
  - **Seed:** `seeds_indexes::an_emptied_last_element_of_an_array_store_is_reported`
    (`xs = [y, z];` with the part `[0, 1]` of the assignment emptied).
    It is reported with the fix and verifies clean without the extent
    check.
- **RV7-002 (`cleanup.rs` `emit_actions`).**
  - **(a) Missing exit cleanup.** An exit without a planned
    `ExitCleanup` is now an internal compiler error in every build, as
    planning errors are. A release build no longer silently writes no
    cleanup for that exit.
  - **(b) Unresolved steps.** Every planned step must resolve in the
    scope's action list, also an internal error in every build. A step
    may fall outside the list being run only when the scope is re-entered
    from inside its own running cleanup, and then only past the running
    action, which has already run.
  - **Neither fires:** the sweeps below report no internal errors, and the
    release C comparison would show an aborted compile as a difference.

Evidence (release `66516e04…`, debug `d0491bd0…`, `build/tmp/p7`):

- `make emission-diff BASE=c84cfc85`: 2,133 jobs (default 948, forced
  helpers 948, json 237), 2,133 identical, 0 differing, 0 panics.
- `cdiff.py` against the frozen release, both helper modes: 10,664 jobs,
  0 differ.
- Frozen sweeps, verifier only (debug): embedded 10,664 (0: 6,438,
  1: 4,226), 0 failing; corpus 2,133 (0: 587, 1: 1,537, 2: 9), 0
  internal errors; fuzz 0-255 2,048 (0: 1,536, 1: 512), 0 internal
  errors.
- `make drop-helpers`: all legs passed. ASan `codegen_run_spec_test` 54/54,
  `corpus_spec_test` 6/6, `array_value_integrity_spec_test` 42/42,
  `deep_type_walks_spec_test` 76/76, `run_fault_spec_test` 6/6;
  `fuzz-smoke` 30 cases, 0 failures; `corpus-amiga` all match;
  `run-fault-amiga` 16 + 15 match.
- Debug and `--release`:
  - ST-05 15/15, ST-12 75/75;
  - `ir_verifier_spec_test` 26/26;
  - `cleanup_shapes_runtime_spec_test` 6/6 (1 ignored);
  - `backend_boundary_spec_test` 67/67;
  - `drop_boundary_spec_test` 11/11;
  - `codegen_run_spec_test` 54/54, `corpus_spec_test` 6/6;
  - `deep_type_walks_spec_test` 76/76, `array_value_integrity_spec_test`
    42/42;
  - `module_initializer_integrity_spec_test` 66/66;
  - `concrete_actions_spec_test` 26/26, `concrete_actions_impl_test` 25/25.
- `clc-front` unit tests 613/613.
- `cargo test --workspace --no-fail-fast` (debug): 6,120 passed, 3 failed
  (`editor_sources_spec_test`, `vamos`), 11 ignored.

Facade unchanged. Known limitations: unchanged (no user-visible behavior
changed).

## Phase 6 semantics review fixes

Start: HEAD `77720c6c` (`a8ea929a`, a docs commit, landed during the work).
The spec author's cases are cherry-picked as `094425d8`
(`approved_corrections_spec_test`, six tests). Items: SR-059, SR-060 (#333,
an approved correction), SR-061, and the memory-safety audit's F1 and F2.

### SR-059: projected conditional field in a nested literal (#329)

- **Failing shape.** A field read through a conditional of fresh calls
  (`(cG ? mkQ() : mkQ()).p`), inside a struct literal nested in a literal
  the initializer stores in a slot of its own. The slot is used when the
  outer fields are written out of declaration order, or the literal has a
  fixed-array field: `cntW(W { k: K { p: …, n: 1 }, s: note("s") })` with
  `W { s: String; k: K }`.
- **Cause.** The nested `K` literal was stored whole, so its field copied
  the chosen arm's `p` without emptying it there. Both the stored literal
  and the arm released it.
- **Fix, walk and emitter alike.** A nested literal that holds an owned
  field chain over a conditional, at any depth of its nested literals, is
  stored field by field. The existing projected-field move then applies to
  it, as it does to a direct field.
- **Probes.** Compiled with ASan/UBSan and compared with the function-body
  form:
  - outer and inner field orders, both condition values;
  - a two-level field chain `(c ? mkQ2() : mkQ2()).q.p`;
  - a nested conditional;
  - deeper nesting (`V { w: W { k: K { … } }, m }`, in and out of order);
  - generic `GW<K>` and `GV<K>`;
  - an owned conditional arm;
  - two uses in one expression.

  All run clean and print the body form's result.
- **Not fixed: the same field inside a struct literal that is an element of
  a fixed-array field** (`KS { ks: [K { p: (c ? mkQ() : mkQ()).p, n: 1 }],
  s }`). It double-frees at `c84cfc85` too; the debug compiler stops with a
  verifier report. It is commented on #329 and added to the known
  limitations.
- **The `take` form leaks.** `eatW(W { k: K { p: … }, s })` leaks the chosen
  `Q`'s other field. That is the documented #110 class: it leaks at base,
  and even `eatP((c ? mkQ() : mkQ()).p)` leaks in an initializer.

### SR-060 (#333): an owned element read at an index a later argument changes

- **Cause.** The walk pins an owned operand only by a copy that takes over
  everything it holds. An element read at a run-time index can't be taken
  over, so `two(pair()[idx], next())` left the whole operand inline, and C
  read `idx` after `next()` changed it.
- **Fix.** Such an operand now stays in place, and each run-time index in
  its field and element chain that a later operand could change is pinned
  instead, as the function body pins it (`__cl_itmp3 = idx`). The emitter
  pins exactly the index expressions the plan names. An operand is
  recorded as unpinned only when it has no such index.
- **Probes** (ASan/UBSan, against the function-body form):
  - `pair()[idx + 0]`;
  - `mkR().ps[idx]`;
  - three operands;
  - nested calls on either side;
  - generic `twoG<P>`.

  All print the body's result. `mkS(wlen + 0).p` with a later `flip()`
  and `i32[2]` element reads are unchanged.
- **Independent verifier check (`verify/init_exprs/order.rs`).** It works
  from the binding's expression and the module declarations (spec 04 §3).
  In a call, an argument that reads a mutable module binding inline,
  followed by an argument that calls, assigns or updates, must have that
  read stored. Stored means one of:
  - a pin at the read, or at an expression around it inside the argument;
  - a slot made at such an expression for a reason other than a pin (a
    pin's slot without its pin stores nothing);
  - the read sits inside a nested call, which runs at the argument's
    position.
- **Seeds** (`seeds_records.rs`), each reported with the check and
  verifying clean without it:
  - the pinned `Q { a: stringOf("x"), n: count }` of
    `three(…, next())` recorded as unpinned;
  - the same with its pin removed;
  - the index pin of `two(pair()[idx], next())` removed.

  The existing unpinned-operand seed now adds its own entry, since
  `pair()[idx]` is no longer left unpinned. `concrete_actions_impl_test`'s
  pin test now expects the index pin.

### F1: the staging slot's fixed-array field release

- **The plan was complete.** A literal staged because it reads its
  destination plans `Release { Saved(0), recipe }` for its fixed-array
  field.
- **The emitter skipped it.** The store core's three release sites in
  `emit_fixed_array_assign_to` accepted only `Place` and `Pointee`
  targets. They now share one filter that also accepts `Saved`, as the
  array-literal site already did.
- **No verifier check for this one.** That release frees an empty slot,
  so a plan without it is not unsound and the verifier does not require
  it. The emitter's debug assertion caught the gap.

### F2: element store at a run-time index

- **The plan lacked the work.** `plan_store_pointer` staged a literal that
  needs stores without planning its fields, so the moved temporary's clear
  and the slot field's release were missing.
- **Fix.** It now plans the fields into the staging slot, as
  `plan_literal_store` does.
- **The same gap in staged arrays.** The broader probe found it at
  `T = String[2]` in a generic body: `plan_array_element` planned a literal
  element's fields only for a place or pointee whole, not a staging slot.
  It now covers `Saved` too.
- **New verifier check (`verify/staged.rs`).** The flow check treats
  `Stage` as no work, so it couldn't see a staged literal's field work go
  missing; the uncleared temporary is latent, which ASan confirms even in
  a loop. A struct literal staged and built field by field (a fixed-array
  field, at any depth, or fields written out of declaration order) must
  empty, among its site's operations, every temporary or place an owned
  field reads.
- **Seeds** (`seeds_staged.rs`): an element store (F2) and a place store
  (F1's program), each with the staged literal's field work removed. Both
  are reported `missing source emptying` and verify clean without the
  check.
- **Probe set.** 98 function-body programs:
  - targets: a local, run-time and constant elements, a struct field, an
    element's field, a nested element;
  - literals: self-reading, reordered, conditional fields, array fields,
    calls, another local's fields;
  - generic `G<T>` at `String[2]`, `String` and `W`.

  The 74 the language accepts have C identical to `c84cfc85` in both
  helper modes, with no debug stops; the 24 others are rejected at base
  too.

### SR-061: the facade no longer lists recipes

- **`ActionPlan` is no longer re-exported.** The backend reads the plan
  through `ir::PlanView`: bodies, forms, initializers, module releases,
  `recipe(id)`, `helpers`, `helper_recipe(key)` and `box_helpers`. The
  driver passes `plan.for_backend()`; `Lowered::action_plan` returns an
  `ir::OwnedPlan` whose `view()` test support reads.
- **Why `ActionPlan` itself couldn't just drop `recipes()`.** Three spec
  tests call `ActionPlan::recipes()`, and the audit lists every public
  method of a re-exported type. A facade-side view with a constructor
  taking `&ActionPlan` would expose it, because `ActionPlan` is not in the
  audit's view-only list.
- **Test support.** `drop_expr_texts` now takes recipe ids; its one
  caller, `codegen_internals_impl_test`, finds them on its own
  `ActionPlan` outside the facade. No spec test's call shape needed a type
  query.
- **Facade rows.**
  - Removed: `raw ActionPlan` and its 9 members (`recipes`, `bodies_mut`
    and `initializers_mut` among them).
  - Added: `raw PlanView` with 8 members, and `raw OwnedPlan` with
    `view`.
  - ir 641 → 642; non-IR 424 → 424.
- **Why `Recipe::ty` stays public.** The helper prototypes, element
  declarators and box-helper names spell it, and the recipe-type
  assertion compares it. A map the backend could build from it covers
  only the types the plan already chose to release.
- **`RecipeId`'s field stays public.** A spec test reads `id.0`.
  `PlanView::recipe` panics on an id the plan never named, and the view
  offers no count or listing.

### Programs whose C changed (against `c84cfc85`)

- **Embedded programs (both helper modes):** only
  `concrete_actions_impl_test`'s `two(pair()[idx], next())` initializer
  (#333; `usize __cl_itmp3 = cl_impl_inits_idx;` added). All other jobs
  are identical.
- **Emission-diff corpus:** identical.
- **SR-059 and #333 probe programs** (`build/tmp/p8/m2`, `build/tmp/p8/p60`):
  changed only in initializers of the corrected shapes; each double-frees
  or prints the wrong value at base. `flip` and the `i32` reads are
  unchanged.

### Evidence

Release `build/tmp/p8/ev/clc-release`, debug `build/tmp/p8/ev/clc-debug`:

- `make emission-diff BASE=c84cfc85`: 2,133 jobs (default 948, forced
  helpers 948, json 237), 2,133 identical, 0 differing, 0 panics.
- `cdiff.py` against the frozen release, both helper modes: 10,664 jobs,
  2 differ (the #333 program above).
- Frozen sweeps, verifier only (debug): embedded 10,664 (0: 6,438,
  1: 4,226), 0 failing; corpus 2,133 (0: 587, 1: 1,537, 2: 9), 0 internal
  errors; fuzz 0-255 2,048 (0: 1,536, 1: 512), 0 internal errors.
- `make drop-helpers`: all legs passed.
- `approved_corrections_spec_test` 81/81 in debug and `--release`, each
  with ordinary and forced helpers.
- `--release`: ST-05 15/15, `ir_verifier_spec_test` 26/26,
  `cleanup_shapes_runtime_spec_test` 6/6, `backend_boundary_spec_test`
  67/67, `drop_boundary_spec_test` 11/11, `codegen_run_spec_test` 54/54,
  `corpus_spec_test` 6/6, `deep_type_walks_spec_test` 76/76,
  `array_value_integrity_spec_test` 42/42,
  `module_initializer_integrity_spec_test` 66/66,
  `concrete_actions_spec_test` 26/26, `concrete_actions_impl_test` 25/25,
  `codegen_internals_impl_test` 8/8.
- `cargo test --workspace --no-fail-fast` (debug): 6,131 passed, 3 failed
  (`editor_sources_spec_test`, `vamos`), 11 ignored.

Known limitations: one row added (docs §8 and the site summary) for the
#329 array-element residual. No other row changes: #329 and #333 had none.
Issue comments: #333 (fixed, left open), #329 (the residual, with a
reproduction), #106 (the indexed array literal form).

### Final AC3 items and the audit's follow-ups

Start: HEAD `475769d3`. `drop_boundary_spec_test` has the spec author's full
ST-11 diff (17 tests).

- **`HelperKey` is opaque to the backend.** A spec test reads
  `recipe.helper` and `helper.family` / `helper.key` as public fields, so
  `HelperKey` and `Recipe` keep them on the front-end types. They leave
  the facade instead:
  - `PlanView::recipe(id)` returns a `RecipeView` (`ty`, `kind`,
    `expression`, `helper`).
  - `PlanView::helpers()` and `RecipeView::helper()` return a `HelperRef`
    (`family()`, `key()` text, `recipe()`).
  - `PlanView::helper_recipe(&HelperKey)` is gone.

  No backend site built a key. The backend reaches a helper only through
  the inventory or the recipe that names it. Facade: raw `Recipe` (4
  members) and `HelperKey` (2) out; `RecipeView` (4) and `HelperRef` (3)
  in; `PlanView::helper_recipe` out. ir 642 → 642, non-IR 424 → 424.
- **`RecipeId` is opaque.** Its field is private, with
  `pub fn index() -> u32` and a crate-private constructor. The impl test
  gets ids from the new `ActionPlan::recipe_ids()`; `ActionPlan` is not on
  the facade. ALLOWLIST: `RecipeId::0` replaced by `RecipeId::index`
  (ir; counts unchanged). Three spec tests read `id.0` and won't compile
  until the spec author changes them to `id.index()`:
  - `concrete_actions_spec_test.rs:332`;
  - `concrete_actions_stores_spec_test.rs:336`;
  - `initializer_actions_spec_test.rs:902`.

  `drop_boundary_spec_test`'s `no_lookup_key_can_be_built_by_the_backend`
  now fails on the stale `OPEN_KEY_FIELDS` exception (`RecipeId::0`).
- **Order check false reports (audit item 1).**
  - **Cause:** the walk stores a condition ahead of its arms, and a
    `len(...)` result, by a plain `bind` the plan did not record.
  - **Fix:** the plan now records every expression the walk binds at its
    own position for another reason than a pin
    (`InitializerPlan::bound`, crate-private), and the check counts those
    as stored.
  - **Seed:** `reads_the_walk_stores_ahead_of_a_later_argument_verify_clean`
    covers the four reported forms; it fails without the record. The three
    real seeds and the new arm-pin seed stay red.
- **#333, the index inside a conditional arm (audit item 2).** Covered in
  initializers and function bodies:
  - **Walk:** `pin_reads` descends into a conditional operand's arms,
    including nested conditionals, and pins each run-time index there that
    only reads (`OperandClass::Read`).
  - **Emitter:** `pin_init_reads` mirrors it.
  - **Function body:** `pin_operand_location` pins each plain scalar index
    read in an arm (`reads_without_trap`) as a statement ahead of the
    call. Arm bases are left alone, so arm calls still run only on their
    path.

  Both forms print `3`, as do the probes (`build/tmp/p9/p2`):
  - the else arm;
  - `idx + 0`;
  - a nested conditional;
  - `pair()[idx].a`;
  - `String[2]` elements;
  - `c ? pair()[idx] : pair()[1 - idx]`.

  `mkR().ps[idx]` in an arm now prints `4` (it was `2`) but leaks a
  `String` exactly as at base (the #117 class). A loop-condition form was
  already correct at base; its C now pins too. The seed
  `a_removed_pin_of_an_index_in_a_conditional_arm_is_reported` stays a
  true detection.
- **#306.** Its documented loop-condition example (`view<T>(run ? xs[k] : b,
  k++)` at `T = String`) leaked under ASan at base and at `475769d3`, and
  runs ASan-clean now; I probed element, parameter and nested arms and the
  `||` and `?:` paths. The debug verifier still reports
  `read after move in runA<String>` before and after, so the plan defect
  the row describes remains. The row is left as is.
- **The `P[2][2]` return (audit item 3).** The plan was wrong, not the
  verifier.
  - **Cause:** for a returned array, each row released and saved the
    whole result with the row's recipe, a recipe for the wrong type
    (`missing drop`). A conditional row's arms also stored into the whole
    result (`live overwrite`).
  - **Fix:** a returned row's release, save and arm stores now name the
    row's own operand; the row's store still fills the result. The C is
    unchanged, since the emitter picks releases by type.
  - **Probes, all clean in debug with identical C:** call rows, a local
    row, a mixed row, conditional rows, three levels deep, generic
    `T[2][2]`, `let` and assignment.
  - **Seeds:** `a_returned_array_of_rows_verifies_clean` fails before the
    fix; `a_row_release_naming_the_whole_result_is_reported` keeps the
    recipe check live.
- **A regression found while probing, fixed.** A call row stored into an
  array staged before its store (`let r: P[2][2] = [c ? pair() : pair(),
  pair()]`) has been planned since the start as a `ReleaseSaved` of the
  staging slot.
  - **Effect:** removing `recipe_of` at the phase 6 review fixes lost the
    type fallback, so release C dropped the slot row's no-op release and
    debug stopped on the body assertion.
  - **Fix:** the fixed-array store core reads that release
    (`planned_array_release_recipe`).
  - **Probe:** 64 accepted row shapes, in `let`, assignment and return
    forms with call, conditional, local, literal and nested-conditional
    rows, are now identical to `c84cfc85` in both helper modes with no
    debug stop (`build/tmp/p9/rows`).

Programs for runtime cases:
- **Item 2:** `build/tmp/p9/i2/a.clo` and the probe programs in
  `build/tmp/p9/p2`.
- **Item 3:** `build/tmp/p9/i3/{g,ret,deep,deeplit,generic,retlocal,retmixed,retcond}.clo`.

Evidence. Release `build/tmp/p9/ev/clc-release` (the final release after
the `RecipeId` change gives the same C); debug `build/tmp/p9/ev/clc-debug`.
- `cdiff.py` against the frozen release, both helper modes: 10,664 jobs,
  2 differ (the known #333 program), before and after the `RecipeId`
  change.
- `make emission-diff BASE=c84cfc85`: 2,133 identical, before and after.
- Sweeps (debug): embedded 10,664 (0: 6,438, 1: 4,226), 0 failing; corpus
  2,133 (0: 587, 1: 1,537, 2: 9), 0 internal errors; fuzz 2,048
  (0: 1,536, 1: 512), 0 internal errors.
- `make drop-helpers`: all legs passed (before the `RecipeId` change,
  which leaves the C unchanged).
- `--release` suites: all green, including ST-11 17/17 and
  `approved_corrections_spec_test` 81/81, also with forced helpers in
  debug and `--release`.
- Workspace (debug, before the `RecipeId` change): 6,141 passed, 3 failed
  (`vamos`), 11 ignored.
- After the `RecipeId` change: front unit tests 622/622,
  `backend_boundary_spec_test` 67/67, the impl tests green; the three spec
  tests listed above fail to compile, and ST-11 fails on the stale
  exception, until the spec author's edit lands.

Known limitations: unchanged. The #306 row stays, since the debug verifier
still reports its plan defect; #333 had no row.

### RV8-001: the function-body arm pin ran ahead of the condition

Start: HEAD `2c25f756`; the spec author's cases `cfcb97e4`, and `27c8f445`
cherry-picked as `a6a6cb36`. The correctness reviewer and the memory-safety
auditor found the same regression.

- **The defect.** `pin_arm_locations` stored an arm's index as a statement
  ahead of the call, before the conditional's condition and before the
  arm's own base had run. Spec 04 §3 runs the condition, then the chosen
  arm, its base before its index.
  - `two(setk() ? three()[k] : …, next())` read `k` before `setk()`.
  - `fix() ? pair()[big]` trapped on the stale index.
  - `true ? bump()[idx]` read `idx` before `bump()`.
  - The loop form also changed.
- **Fix: the first option, the arm's own path, as the initializer does.**
  - For an operand evaluated as statements, a conditional whose arm reads
    an element at a plain scalar index (`arm_reads_pinnable_index`) is
    lowered by `pin_conditional_arm_locations`.
  - The condition is stored first. Then, in an `if`/`else` on it, each
    such arm is settled by `settle_arm_chain`: the chain's root runs first
    (a deferred fill is filled, and a plain call is bound by
    `hoist_ownerless_arm` to a temporary the statement releases). Only
    then is each plain index stored, and only once its base has nothing
    left to evaluate. Nested conditionals recurse under the parent
    condition.
  - Arms without such an index keep their form.
  - A loop condition and a guarded operand (`&&`, `||`, `?:`) keep the arm
    inline, as base did. Their C is identical to `c84cfc85`, and their
    values are right in the probes.
  - `pin_arm_locations` is gone.
- **Probes** (`build/tmp/p10/probe3`), each in an initializer and a
  function body, under ASan/UBSan, with the spec value:

  | Case | Spec | Head (init, body) | Base `c84cfc85` | `5f69dc8e` |
  |---|---|---|---|---|
  | condition writes the index | 31 | 31 31 | 11 11 | 11 11 |
  | nested condition writes it | 31 | 31 31 | 11 31 | 11 31 |
  | both arms index | 21 | 21 21 | 11 21 | 11 21 |
  | earlier-argument control (`tri`) | 31 | 31 31 | 11 11 | 11 11 |
  | `fix()` shrinks the index | 21 | 21 21 | trap | trap |
  | arm base call `bump()` changes the index | 11 | 11 11 | 21 11 | 21 11 |
  | `flip() ? pairS()[idx]` | 11 | 11 11 | 21 21 | 21 21 |
  | `c ? (flip() ? pairS()[idx] : …)` | 11 | 11 11 | 21 21 | 21 21 |
  | loop condition (body only) | 2 | 2 | 2 | 2 |
  | `&&`, `?:`, `\|\|` guarded calls (body only) | 1 31 1 | 1 31 1 | same C as base | |

  The earlier #333 arm probes (`build/tmp/p10/p2b`) still print the body
  form's value in both forms. Binding a call root on the arm's path also
  ends the base leak of `mkR().ps[idx]` and `mkH().xs[k]` in a conditional
  arm, but only where the arm's root is bound: when a later argument calls
  or updates. With a constant later argument, or a constant index
  (`xs[1]`), the arm keeps its form and leaks exactly as base does (the #117
  class). Corrected at RV9 after the memory audit.
- **C changes.**
  - Embedded programs (both helper modes): against `c84cfc85` and against
    `5f69dc8e`, only `concrete_actions_impl_test`'s
    `two(pair()[idx], next())` initializer (#333).
  - Emission-diff corpus: identical.
  - The probe programs above: changed against both baselines, except the
    loop-condition and guarded programs, which are identical.
- **Body-side order check: feasible, added (`verify/body_order.rs`).**
  - **The rule:** in every call of a body, an argument followed by an
    argument that calls or updates must not read a module-level binding
    inline. A read inside a nested call, or inside a value a temporary is
    filled with ahead of the statement, doesn't count.
  - **Evidence:** it reports nothing over the sweeps and the guarded
    forms. The claim made here at first, that it reported nothing over
    loop-condition forms either, was wrong: it stopped on the loop-condition
    form and three other #333-class programs (RV9-001, below). It found one
    real defect while this
    fix was in progress: the else arm of
    `two(cT ? pair()[i5] : box2().ps[i5], next5())` kept `i5` inline after
    `box2()` was bound later. That led to binding call roots on the arm's
    path.
  - **Seed:** `a_body_argument_reading_a_module_binding_before_a_writing_argument_is_reported`
    restores an inline read of `k` in place of the stored index. It is
    reported with the check and verifies clean without it.
  - **Limit:** the check sees reads left inline. It does not see a pin
    stored too early, ahead of a condition or a base, which was RV8-001
    itself. That ordering is covered by the spec author's runtime cases.

Evidence (release and debug `build/tmp/p10/ev`):
- `cdiff.py` against the frozen release and against `5f69dc8e`, both helper
  modes: 10,664 jobs, 2 differ (the #333 program).
- `make emission-diff BASE=c84cfc85`: 2,133 identical.
- Sweeps (debug): embedded 10,664 (0: 6,438, 1: 4,226), 0 failing; corpus
  2,133 (0: 587, 1: 1,537, 2: 9), 0 internal errors; fuzz 2,048
  (0: 1,536, 1: 512), 0 internal errors.
- `make drop-helpers`: all legs passed.
- `--release` suites, all green:
  - `approved_corrections_spec_test` 94/94;
  - `drop_boundary_spec_test` 21/21;
  - `concrete_actions_spec_test` 26/26, `concrete_actions_stores_spec_test`
    18/18;
  - the rest as before.
- Forced helpers in debug and `--release`: `approved_corrections_spec_test`
  94/94, `drop_boundary_spec_test` 21/21.
- Workspace (debug): 6,159 passed, 3 failed (`vamos`), 11 ignored.
- The ST-11 guard tests pass. This fix touches no `drop.rs` reader and
  adds no caller of `recipe_type` or `releases_type`.

Known limitations: unchanged.

### RV9: the remaining #333 arm shapes, and the order checks' name

Start: HEAD `ac6861db`. The spec author's cases are cherry-picked as
`1e1fc610` (`fd223e33`); `0e617e2b` (a docs commit) landed during the work.
The correctness re-check (RV9-001..003) and the memory audit found the
shapes `body_order` stops a debug build on.

- **RV9-001: every index along an arm chain is stored on the arm's path, in
  both forms.**
  - **Function body:** `settle_arm_chain` now settles the arm's whole field
    and element chain in source order. The chain's root runs first: a
    deferred fill is filled; a deferred call with `take` arguments fills
    its temporary and then empties what it consumed (as the eager call
    path does), which covers the generic `gen<String>(…)` base; and a
    plain call is bound. Then every non-constant index is stored, whatever
    its expression is: a remainder, an element read, a conditional, or an
    inner index of a multi-level chain. Each is stored once its base has
    nothing left to evaluate, so a trapping index traps exactly where the
    source evaluates it.
  - **Loop conditions: feasible, done.** A loop condition that already
    carries head statements (`loop_condition_statements`) takes the same
    branch form. The condition then spans several blocks, so `while`,
    `for` and `do`-`while` now record the block that ends with the test,
    give the loop the flat form when that is not the head
    (`loop_test_shape`), and settle the shape on that block. A loop
    condition without head statements, and a guarded operand, keep the arm
    inline, as base does. `body_order` reports nothing on them, and they
    are exempt from nothing.
  - **Initializers:** the walk now stores any arm index that isn't stable
    (it was only plain reads), and the emitter stores it under the arm's
    own guard (the enclosing guard ∧ the condition, or ∧ its negation). An
    element-read or trapping index (`ix[k]`, `ixFar[k]`) is therefore
    evaluated only on the arm's path, after the arm's base.
- **Probes** (spec values, ASan/UBSan, against `c84cfc85`):
  - your c2, c4, c5 and c6 forms (`build/tmp/p11/c*.clo`), and the
    initializer `ix[k]` / `ixFar[k]` forms (`i5`, `i6`);
  - all 43 of the memory auditor's programs (`build/tmp/ms3/p`, run with
    my binaries through `build/tmp/p11/runp.sh`); `p04_guard` doesn't build
    at base or head, and `r_globelem` is rejected at both;
  - the initializer forms of the multi-level and field chains
    (`build/tmp/p11/init`: grid two-level in both index orders, box-field
    chain, conditional index, `%` index, generic `genA<P>`);
  - a sibling sweep, body and initializer (`build/tmp/p11/sib`):
    - field chains one and two levels deep, and a two-level grid;
    - a struct-literal field as the argument;
    - a method-style call, a lambda, a stored function value;
    - a nested call as the later argument;
    - a `take` form (an element `take` is rejected by the language, so
      only the arm's conditional is taken);
    - a template, a generic call base;
    - conditional, element-read and `%` indexes;
    - both arms indexed;
  - loops (`build/tmp/p11/loops`): `while`, `for`, `do`-`while`, a nested
    pair with a structured outer loop, `continue`/`break`.

  Every one verifies clean in debug and prints its spec value at head,
  with no new sanitizer report. The remaining leaks are the documented
  #117 class, equally at base.
- **RV9-002: the name.** The verifier's six invariants are fixed by design
  (03-03, and `ir_verifier_spec_test` rejects any other). Both order
  checks, the body's (`body_order`) and the initializer's
  (`init_exprs/order`, which had used `invalid cleanup continuation`), now
  report `read after move`: the only one of the six that names a read of a
  value that is no longer the one the source reads. Mapping: argument-order
  violation → `read after move`. Both modules say so. The four seeds of the
  initializer check were updated to the name.
- **RV9-003:** `is_pure_value`'s doc comment is restored, and the new
  predicate (`arm_reads_run_time_index`, replacing
  `arm_reads_pinnable_index`) has its own. `reads_without_trap` is gone,
  since every index is now stored.

Changed programs (C against `c84cfc85`):
- Embedded programs, both helper modes: only `concrete_actions_impl_test`'s
  `two(pair()[idx], next())` initializer (#333).
- Emission-diff corpus: identical.
- Every probe program above that holds a #333 arm shape, in the forms where
  the value changes to the spec value. The probes whose values are equal at
  base and head are identical too (`q_andg`, `q_org`, `q_tailarg`, and the
  guarded forms).

Evidence (release and debug `build/tmp/p11/ev`):
- `cdiff.py` against the frozen release, both modes: 10,664 jobs, 2 differ
  (the #333 program).
- `make emission-diff BASE=c84cfc85`: 2,133 identical.
- Sweeps (debug): embedded 10,664 (0: 6,438, 1: 4,226), 0 failing; corpus
  2,133 (0: 587, 1: 1,537, 2: 9), 0 internal errors; fuzz 2,048
  (0: 1,536, 1: 512), 0 internal errors.
- `make drop-helpers`: all legs passed.
- `--release`: `approved_corrections_spec_test` 105/105 (the loop-condition
  case included), `drop_boundary_spec_test` 21/21, `ir_verifier_spec_test`
  26/26, `ir_verifier_impl_test` 6/6, and the other named suites green.
- Forced helpers, debug and `--release`: `approved_corrections_spec_test`
  105/105, `drop_boundary_spec_test` 21/21, `ir_verifier_spec_test` 26/26.
- `clc-front` unit tests 623/623.
- Workspace (debug): 6,170 passed, 3 failed (`vamos`), 11 ignored.
- The ST-11 guard tests pass: no `drop.rs` reader is touched and no caller
  of `recipe_type` or `releases_type` is added.

Known limitations: unchanged. Nothing is exempted from `body_order`.

### RV10-001 and #335: loop shapes

Start: HEAD `b9fc1471`. The spec author's #335 cases are cherry-picked as
`1154d5a5` (`e90f5e21`).

- **RV10-001: the new loop-test shape leaked to loops without a settled arm
  index.**
  - **Cause:** RV9 made `while`, `for` and `do`-`while` take their shape
    from the block that ends with the test whenever that differed from the
    head. A condition that branches on its own (a conditional with a
    fresh-call arm, `c ? stringOf("q") : three()[1]`) also does that, and
    there base gave the head the shape: `for` overwrote the inner branch
    with the flat form, and `settle_loop_shape` flattened the head when a
    nested loop was flat.
  - **Fix:** the lowering counts the conditionals whose run-time arm index
    it settled on the arm's path (`arm_settles`). A loop uses the test
    block (`loop_test`) only when its condition raised that count, and
    otherwise the head, exactly as base did.
  - **Sibling hunt** (`build/tmp/p12/sib`, 225 programs, both helper
    modes):
    - 9 condition cores: constant-index arm, fresh-call arms, nested
      conditional, both arms constant-indexed, each of those with head
      statements, a run-time arm index with and without head statements,
      and a plain read;
    - × 4 forms: bare, `&&`, `||`, inside `?:`;
    - × `while`, `for`, `do`-`while`, `while` with a nested flat loop, an
      element loop's body `if`, a plain `if`; plus `switch` scrutinees.

    211 are byte-identical to `c84cfc85`, none stops a debug build. The
    14 that changed are exactly the unguarded run-time arm index shapes
    (#333); their values equal base's or are corrected (`switch` on
    `two(c ? three()[k] : …, next())` gives `1 1 3 3`, base `3 3 3 3`).
    The guarded forms keep the arm inline and are identical. The RV10
    reproduction itself is identical to base.
- **#335: a `for` step that lowers into several blocks was truncated.**
  - **Cause:** `for_step_is_structured` checked only the step's first
    block. A step that branched (a conditional with a run-time or constant
    arm index read as statements) ended in another block, the structured
    header printed only the first block's statement, and the rest was
    emitted after the function's `return`.
  - **Fix:** the `for` keeps the structured form only when the step ends
    in the block it began in; otherwise it takes the flat
    label-and-`goto` loop, where the jump back and every `continue` run
    the whole step. This is the same rule as a multi-block test.
  - **Probes** (`build/tmp/p12/step`, with the auditor's counting fixture,
    ASan/UBSan, both helper modes; every value is the spec value with
    `made == freed`):
    - `continue` (380), `break` (40), `defer` in the body (3060), `defer`
      plus `continue` (3062);
    - a nested `for` with a multi-block step in both loops (400), and an
      inner `continue` (44);
    - a step with a later writing argument (63), a two-clause step (40);
    - the auditor's `s3a`–`s3e`.

    Base gives 0 or a short total for every multi-block step. A step of
    two fresh-call arms and a conditional in the body are byte-identical
    to base.
  - **Verifier:** no seed. The lowered blocks were correct and the
    ownership flow over them was sound; the defect was in how the loop
    shape told the emitter to print them, which the verifier does not
    read.

Changed programs (C against `c84cfc85`):
- Embedded programs, both modes: only the #333 initializer in
  `concrete_actions_impl_test`; against the `b9fc1471` build, none.
- Emission-diff corpus: identical.
- Probes: the 14 #333 shapes above, the 8 multi-block `for` step programs
  in `build/tmp/p12/step` (`brk`, `cont`, `dfr`, `dfrcont`, `later`,
  `nest`, `nestcont`, `twostep`), and the earlier #333 loop probes
  (`build/tmp/p11/loops`, `c6`, the auditor's `m2`), which still print
  their spec values.

Evidence (`build/tmp/p12/ev`):
- `cdiff.py`: 10,664 jobs, 2 differ against `c84cfc85` (the #333
  program), 0 against `b9fc1471`.
- `make emission-diff BASE=c84cfc85`: 2,133 identical.
- Sweeps (debug): embedded 10,664 (0: 6,438, 1: 4,226), 0 failing; corpus
  2,133 (0: 587, 1: 1,537, 2: 9), 0 internal errors; fuzz 2,048
  (0: 1,536, 1: 512), 0 internal errors.
- `make drop-helpers`: all legs passed.
- `--release`: `approved_corrections_spec_test` 114/114 (the nine #335
  cases included), `drop_boundary_spec_test` 21/21, `ir_verifier_spec_test`
  26/26, `ir_verifier_impl_test` 6/6, the other named suites green.
- Forced helpers, debug and `--release`: `approved_corrections_spec_test`
  114/114, `drop_boundary_spec_test` 21/21, `ir_verifier_spec_test` 26/26.
- Workspace (debug): 6,179 passed, 3 failed (`vamos`), 11 ignored.

Known limitations: unchanged (#335 had no row).

## Phase 6 checkpoint (6.3.1)

- **Switch:** 6.2.1-6.2.6 moved every body, ABI, store, release, clear,
  exit, initializer and helper decision to the plan; `needs_drop`,
  `duplicable`, `emits_drop`, `recipe_of` and the cleanup comparison are gone
  from the backend. ST-11 is 21/21: no drop predicate, forwarder, recipe
  listing, type-indexed lookup or buildable key on the facade, and only the
  pinned helper- and recipe-spelling functions read a helper key or recipe
  type (accepted under the AC3 ruling with that guard).
- **Comparisons (03-03):** against `c84cfc85`, 48,564 jobs (embedded,
  de-templated, fuzz 0-255, four profiles, both helper modes) identical at
  `baef73ea`, plus fuzz 256-767; against `e274d5bc` and `f6893613`, every
  delta bisected to an approved correction. After the review fixes the
  embedded set and the corpus stay identical to `c84cfc85` except the #333
  initializer; probe-only C changes are the #329 nested, #333 and #335 shapes.
- **Reviews:** correctness RV6-RV10, semantics SR-059-SR-061, memory-safety
  F1-F3 and MAJOR-1, all fixed; the last correctness round
  (`b9fc1471..8d6ece78`) is "review clean" and the last memory audit of
  `b9fc1471` found no defect. Switch regressions fixed in the phase: F1/F2
  (staged literals), RV8-001 (arm index read before its condition), the
  staged-array call-row release and RV10-001 (loop shape).
- **Corrections approved in the phase:** the #329 nested-literal residual,
  the #333 family (indexed fresh arrays in initializers and bodies, arm
  indexes and chains, loop conditions) and #335 (multi-block `for` step).
  Issues filed: #331-#335; rows added for #331, #332, #334 and the #329
  array-element residual.
- **Gate:** `make gate BASE=d0b1e8f1` passed at `8d6ece78` (check, ubsan,
  asan, corpus-amiga, differential).
- **File size:** keep-whole verdicts recorded for the ALLOWLIST, the
  conditional and initializer planners and six test suites. The legacy
  printer and lowering files (`codegen.rs`, `cleanup.rs`, `expr.rs`,
  `function.rs`, `guards.rs`, `program.rs`, `own.rs`, `own/loops.rs`,
  `own/lower.rs`) are deferred by owner decision to a separate
  behavior-preserving split after G2 closes (#336), proven by the emission
  diff.

## Phase 7 prerequisites (7.1.1)

- Target guard baseline: `build/perf/g2/target-base.json` (harness `014ab8a1`,
  compiler `e274d5bc`, debug `clc` sha256 `1813171409661f9f…`, matching
  `build/perf/g2/base-clc`); `toolchain.vbcc` and `flags.vbcc_release` are
  recorded, so `make bench-compare` against a fresh `make bench` is valid
  while the SDK's vbcc fingerprint is unchanged.
- Compiler cost baseline: `build/perf/g2/compile-base.json` and
  `wrappers-base.json`; the wrapper source still hashes to `ef9a7666…`, and
  `g2cost.py` is kept beside it. The warm workspace baseline is 712.5 s,
  5,758 passed.
- Proof baselines: plan baseline `e274d5bc` and original `f6893613` exist;
  the frozen corrected reference `c84cfc85` keeps its release
  (`2cda5c99…`) and debug (`3fa6395d…`) binaries under `build/frozen-g2/`.
- No behavior changes in this phase; any fix found during triage goes back
  through the phase 6 review rules.

## #119 regression from #291: lend a widened String only where its view stays in the body

Start: HEAD `72be8020`. The spec author's cases are cherry-picked as
`70778797` (`96a9df07`); `d96cd49e`, a docs commit, landed during the work.

### The defect

`46ea9064` (#291) lowers a `String` passed to a `take` formal whose type is
`str` (or a type parameter that is `str` at the instance) on the lend path:
the caller keeps the `String` and releases it, instead of clearing it after
the call (the leak). The checker still sees a `take`, so it ties no lifetime
to the view the callee receives.

- **What goes wrong:** a callee that keeps the view in storage outliving
  the caller's release point now leaves it dangling. A generated owner holds
  the lent `String`; it is released when the function returns, or on the next
  pass of a loop.
- **Where:** `push`, `set` and a generic `put<T>` into a returned
  `Array<str>`, into a `borrow` parameter's array, or from inside a loop.
- **Commits:** heap use-after-free at `e274d5bc` and HEAD. `f6893613` only
  leaks.

### The rule

`keep_widened_argument_owners` (`own/call.rs`) still finds the widened
arguments, but lends them only when the view cannot outlive the `String`.
Otherwise every argument keeps its declared `take`: the pre-#291 behaviour,
the documented #119 leak. The view cannot outlive it when either half holds:

1. **The call gives the callee nowhere to keep it**
   (`widened_view_can_escape`). The checker already rejects a view stored
   in a global (E10033), a module-level container (E11106), a declared `str`
   field or `G<str>` (E10205), a boxed view (E10227), a `borrow str` out
   parameter (E10030), and a bare view return (E10036). A slice parameter is
   read-only (E10024). So the callee can keep it only:
   - in storage a `borrow` operand reaches whose formal can hold a view or a
     pointer (`can_hold_view` / `can_hold_pointer`; a type parameter may);
   - through a raw pointer an operand's concrete formal can hold;
   - in a result type that can hold a view or a pointer, or is not known.

   A capturing closure has no `func` signature and a callable bound has no
   modes, so neither ever takes the widening path; the callee is not a
   channel.
2. **The channel is this body's own storage, which dies with the `String`**
   (`lent_text_stays_in_body`). The generated owner holding the `String` is
   released after every scope's drops and `defer` blocks. So everything the
   view can reach in this body dies first when the body:
   - is not a lambda body (its `[borrow]` captures outlive it; tracked by a
     new `lambda_depth`);
   - is not in a loop or a loop condition;
   - returns a type that can hold neither a view nor a pointer;
   - has no `borrow` parameter that can, and no parameter whose concrete
     type can hold a pointer;
   - evaluates no expression whose type can hold a pointer (added by
     RV12-001, below).

   This keeps #291's fix for the issue's own reproduction (push and read in
   `main`). `defer` needs no exclusion: it runs before the owner's release.

#291's own cases (`pick`, `observe`, `count`, `two`, the dot and `func`
value forms, the generic `T = str` instance moves, module initializers) pass
the first half, so they still lend.

**Initializers are unchanged.** An initializer's writable storage is module
globals, which must be duplicable, and the checker rejects storing a view
in them. Its temporaries die with the initializer, together with the lent
`String`. A probe lending to a callee that pushes into an initializer
temporary `Array<str>` is clean, with identical C.

### Probes

`build/tmp/p13/{r119,sib,sib2}`, ASan/UBSan with leak detection, both
helper modes, at `f6893613` / `e274d5bc` / HEAD / fix.

- **Escaping (use-after-free at `e274d5bc` and HEAD, now the `f6893613`
  leak):**
  - `119b` / `esc_ret` (returned array), `119c` / `esc_fill` (`borrow`
    parameter), `119d` / `esc_loop`, `esc_while`;
  - `esc_set`, `esc_put` and `esc_putinf` (generic `put<T>` at `T = str`);
  - `esc_named` (a named `String` pushed directly), `esc_bag` (an
    `Array<str>` field of a returned struct);
  - `fv_ret` (a `func`-value callee).
- **Contained (clean, no leak, C identical to HEAD and `c84cfc85`):**
  - `119` / `ok_same`, `ok_set`, `ok_put`, `ok_two`, `ok_view`, `ok_helper`;
  - guarded forms: `ok_if`, `ok_block`, `ok_and`, `ok_cond`, `ok_switch`;
  - inner-call and template arguments: `ok_inner`, `ok_tmpl`;
  - `defer` before, after, in a block, with an early return: `def_*`;
  - `fv_same`, `clo_same`, and the generic body forms `gen_same`,
    `gen_borrow`, `esc_genbody`;
  - the initializer temporary `init_tmp`.
- **Rejected by the checker:** `Box<str>` (E10227), a returned capturing
  closure (E10404). A `str` field and `G<str>` (E10205), per the spec
  author.
- **Not from #291, filed as #338:** an explicit view of a named local
  `String` pushed into a returned `Array<str>` is a use-after-free at every
  commit (`f6893613` included). It also invalidates the #119 row's
  workaround when the array leaves the function.

### Changed programs (C)

- Against HEAD and `c84cfc85`, both modes: exactly the escaping probes
  above (`119b`, `119c`, `119d`, `esc_ret`, `esc_fill`, `esc_loop`,
  `esc_while`, `esc_set`, `esc_put`, `esc_putinf`, `esc_named`, `esc_bag`,
  `fv_ret`), and the spec author's five escaping cases, which are the same
  shapes. Every contained probe is identical.
- Embedded programs the comparison extracts: against HEAD 0 differ; against
  `c84cfc85` only the known #333 initializer.
- Emission-diff corpus: identical.

### Evidence (`build/tmp/p13/ev`)

- `cdiff.py`: 10,664 jobs; vs HEAD 0 differ, vs `c84cfc85` 2 (the #333
  program).
- `make emission-diff BASE=c84cfc85`: 2,133 identical.
- Sweeps (debug): embedded 10,664 (0: 6,438, 1: 4,226), 0 failing; corpus
  2,133 (0: 587, 1: 1,537, 2: 9), 0 internal errors; fuzz 2,048
  (0: 1,536, 1: 512), 0 internal errors. The debug verifier reports
  nothing on any probe.
- `make drop-helpers`: all legs passed.
- `--release`:
  - `approved_corrections_spec_test` 120/120 (the six #119 cases
    included), `callable_release_integrity_spec_test` 72/72 (#291's cases),
    `drop_boundary_spec_test` 21/21;
  - `ir_verifier_spec_test` 26/26, `ir_verifier_impl_test` 6/6;
  - the other named suites green.
- Forced helpers, debug and `--release`: `approved_corrections` 120/120,
  `callable_release_integrity` 72/72, `drop_boundary` 21/21.
- Workspace (debug): 6,185 passed, 3 failed (`vamos`), 11 ignored.

Known limitations: not edited (owner's instruction). The #119 row needs
the wording given in the report, and #338 needs a row.

### RV12-001: pointers the body obtains other than through its parameters

Start: HEAD `d2bb8322` (`6e5114d6` plus docs). The spec author's cases are
cherry-picked as `3d6f9dcf` (`a39449d8`).

- **The gap.** The body half looked at parameters and the return type only.
  A body that reaches outliving storage through a pointer it obtains
  otherwise still lent, and the caller read freed memory. The forms (all a
  use-after-free at `72be8020` and `6e5114d6`):
  - a module-level `raw` binding, `(*gp).push(stringOf(…))`;
  - a raw field of a module-level struct, `(*gs.p).push(…)`;
  - a raw local copied from one, `(*p).push(…)`;
  - a call result, `(*target()).push(…)`.
- **Fix: any expression in the body whose type can hold a pointer** (other
  than a bare type parameter, as for parameters) keeps the `take`.
  `lent_text_stays_in_body` walks the body's expressions with
  `visit_block_exprs`, lambda bodies included, and reads each checked type.
- **Why this test, not "any `unsafe` block" alone.** Whatever reaches
  outliving storage through a pointer first evaluates that pointer as an
  expression: a global read, a field, a local, a call result, an address, a
  cast. So the test covers every source by construction. An `unsafe` test
  alone is not sound: in `build/tmp/p14/r/via.clo`, `fill` copies `gp` into a
  local and hands it to a callee that dereferences it. `fill` has no
  `unsafe` block, and that form is a use-after-free at `6e5114d6`; it leaks
  now. An added `unsafe` clause would catch nothing more, since a
  dereference reads a pointer-typed operand.
- **Cost.** It applies only after the call-level half has found a channel,
  so a body with no pointer expressions is unaffected. One unsafe
  contained form changed: `localaddr`, an `unsafe` push through a pointer
  to the function's own local, was clean and now leaks.

Probes (ASan/UBSan with leak detection, both helper modes):
- `build/tmp/p14/r`: `rv12` (the reproduction), `callptr` (a call result
  copied to a local), `via`, `localaddr`. All leak, none is a
  use-after-free; C changed for these four only.
- The memory auditor's `build/tmp/ms5/p` set, run with my binaries:
  - `a21_rawglobal`, `b06_rawlocal`, `c03_rawglobal_struct` were a
    use-after-free and now leak; C changed for these three only.
  - The contained `a09`, `a09b`, `a10`–`a12`, `a18`, `a20`, `a07` and
    `view-same` are clean and byte-identical to `6e5114d6`.
  - Every other program is byte-identical and leaks as before.
- The #119 probes of the previous round (`build/tmp/p13/{r119,sib,sib2}`):
  byte-identical to `6e5114d6`.
- No debug stop on any probe.

Changed programs (C against `6e5114d6`): the seven above, and the spec
author's two new cases, which are the same shapes. Embedded programs the
comparison extracts: 0 differ against `6e5114d6`, and against `c84cfc85`
only the #333 initializer. Emission-diff corpus: identical.

Evidence (`build/tmp/p14/ev`):
- sweeps (debug) clean: embedded 10,664, 0 failing; corpus 2,133 and fuzz
  2,048, 0 internal errors;
- `make emission-diff BASE=c84cfc85`: 2,133 identical;
- `make drop-helpers`: all legs passed;
- `--release`: `approved_corrections_spec_test` 122/122 (the eight #119
  cases included), `callable_release_integrity_spec_test` 72/72,
  `drop_boundary_spec_test` 21/21, the verifier suites green;
- forced helpers, debug and `--release`: the same three suites green;
- workspace (debug): 6,187 passed, 3 failed (`vamos`), 11 ignored.

Known limitations: the #119 row's "leaks when the array can outlive the
function" now also covers an array reached through a pointer the function
obtains; a sentence for the owner to add, not edited here.

### #119 callee-side route (owner decision)

The confirmation of `7460ce55` found one route left: a callee that stores its
`str` argument through a raw pointer it reaches by itself (a raw module
binding or an `ffi` pointer) inside `unsafe`, with no pointer in the caller,
reads freed memory at `e274d5bc` and HEAD (a leak at `f6893613`). A rule
limited to generic `T` formals is not sound, because generic bodies are
checked per instance (`viaGen<T>` at `str` can call a non-generic `stashG`).
Closing it needs a call-graph summary pass. The owner chose to keep the
current fix, which covers every safe route, and to document the unsafe
callee route as #339 (known-limitations row) for the view-lifetime work.

## Issue triage (7.2.1)

Snapshot of 28 issues plus #303-#306 and #322-#335, reproduced at `72be8020`
against `e274d5bc` and `f6893613` (strict C99, ASan/UBSan with leak detection,
both helper modes); notes in `build/tmp/p7t/p7-triage.md`.

- **Fixed and closed (owner-approved), each with its pinning test:** #183,
  #291, #303, #304, #305, #322, #324, #330, #333, #335.
- **Partly fixed, open with narrowed rows:** #129, #306, #323 (no user-visible row), #325, #329
  (its residual moves with the initializer-move work in #337), #119 (the
  #291 correction had turned its escaping shapes into a use-after-free; fixed
  in `6e5114d6` and `7460ce55`, the leak remains; the unsafe callee route is
  #339).
- **Unchanged, re-batched with a reason:** #108, #109, #110, #115, #117,
  #120, #121, #122, #123, #124, #130, #131, #134, #135, #136, #137, #139,
  #140, #149, #157, #202, #283, #289, #326, #327, #328, #331, #332, #334.
- **#46:** stays open; G2's evidence is commented and the remaining backend
  move decisions are #337 (AR-15).
- **Filed in phase 7:** #336 (file split), #337 (move authority), #338
  (named local's view in a returned array), #339 (unsafe callee route); all
  on the delivery project as Inbox / Later.

## Acceptance measurements (7.2.2)

Measured at HEAD `ee3d8207` (clean tree) on 2026-12-16 in the pinned SDK, one
heavy job at a time. Scratch logs and scripts are in `build/tmp/p722/`. The
earlier `build/perf/{base,head}.json` and the baseline `wrappers.c` are kept
under `build/perf/pre-7.2.2/`.

### Target guard (ST-01, 03-04)

- Base: `build/perf/g2/target-base.json` copied to `build/perf/base.json`
  (harness `014ab8a1`, compiler `e274d5bc`, debug `clc` sha256
  `1813171409661f9f…`).
- Head: `make bench` at `ee3d8207`, debug `clc` sha256
  `c651107c3e37ba3bc192f8cb7fd3e28e1a543198a149121543e460aef51a30d1`. Kept
  as `build/perf/g2/target-head-final.json` (sha256 `8bff74e3…cff9`).
- Toolchain: `toolchain.vbcc` and `flags.vbcc_release` are byte-identical on
  both sides (`vc=f44dd4fa…f074 vbccm68k=07b3ee8c…de37
  vasmm68k_mot=1d0ef0c2…c67a vlink=880f3301…da05 aos68k=c7232326…c5cf`). The
  host `cc`, m68k GCC (16.2.0b), `vamos` and the other flags are identical
  too. No base regeneration was needed.
- `make bench-compare` → **`compare: passed`**. Every instruction, GCC
  `.text` and vbcc linked `.text` delta is +0.0%. Generated C bytes are
  identical, every `output_sha256` is equal, and calibration is 2,928 on both
  sides.

| Program | Instructions base | head | GCC `.text` base | head | vbcc linked `.text` base | head |
|---|---:|---:|---:|---:|---:|---:|
| container | 64,825 | 64,825 | 7,188 | 7,188 | 85,048 | 85,048 |
| local-table | 2,828 | 2,828 | 7,700 | 7,700 | 85,712 | 85,712 |
| lookup | 8,684 | 8,684 | 23,016 | 23,016 | 99,980 | 99,980 |
| matrix | 9,278 | 9,278 | 6,724 | 6,724 | 87,960 | 87,960 |
| moves | 44,543 | 44,543 | 6,812 | 6,812 | 84,192 | 84,192 |
| sieve | 1,040,000 | 1,040,000 | 6,944 | 6,944 | 92,044 | 92,044 |
| strings | 995,912 | 995,912 | 7,104 | 7,104 | 84,076 | 84,076 |
| text-scan | 375,406 | 375,406 | 7,284 | 7,284 | 84,776 | 84,776 |

### Compiler cost (03-04, ST-13; no threshold)

- Release `clc` built in the SDK at `ee3d8207`
  (`cargo build --release --bin clc`): sha256
  `6a0a2ec4bb0389e685804a3781adf0501a944e7625e4a90307c3339b1832485e`. It
  is the same binary `make dist` stages.
- Commands (SDK, repository root, script `build/tmp/p722/cost.sh`):
  `python3 tools/perf/compile_time.py run --clc target/release/clc --label
  g2-compile-head --out build/perf/g2/compile-head-final.json`, then
  `compile_time.py compare build/perf/g2/compile-base.json
  build/perf/g2/compile-head-final.json`, and the same with `--metric
  median_cpu_ns`. Corpus: 19 compile and 118 compile-fail fixtures exit
  nonzero as expected, the same as base.
- **Same-day control.** The baseline was measured on 2026-12-13. Release
  `clc` was rebuilt at `e274d5bc` in a scratch worktree (since removed) and
  reproduced the baseline binary exactly (sha256 `70aac29f…38fd`). It was then
  measured in the same session: `build/perf/g2/compile-base-control.json`
  (script `build/tmp/p722/basectl.sh`). Against the Dec 13 document, the same
  binary is about 7-12% slower in CPU on the large workloads today: host
  drift. Peak RSS matches within 2%. The column "Δ CPU vs control" is the
  like-for-like figure.
- **Discarded run.** A first head run at 16:37 overlapped another project's
  test suite (load ~10 on 4 CPUs). Its documents are in
  `build/tmp/p722/loaded/` and are not used. The recorded head and control
  runs started with no other-project test process and a 1-minute load ≤ 1.5.
- Workloads under ~15 ms swing ±30% between runs of the same binary (for
  example, matrix or local-table between base and control). Read the
  benchmark rows as noise-level.

| Workload | Base ms | Head ms | Δ wall | Δ CPU vs control | Base peak RSS KB | Head peak RSS KB | Δ RSS |
|---|---:|---:|---:|---:|---:|---:|---:|
| benchmark/calibration | 5.2 | 6.0 | +14.6% | +21.8% | 17,360 | 17,396 | +0.2% |
| benchmark/container | 10.1 | 12.0 | +18.8% | +7.4% | 17,412 | 17,396 | -0.1% |
| benchmark/local-table | 5.7 | 7.3 | +28.0% | -20.7% | 17,360 | 17,396 | +0.2% |
| benchmark/lookup | 11.5 | 22.2 | +93.7% | +50.3% | 17,360 | 17,396 | +0.2% |
| benchmark/matrix | 7.7 | 7.7 | -0.4% | -30.9% | 17,360 | 17,396 | +0.2% |
| benchmark/moves | 7.3 | 10.1 | +39.1% | +23.8% | 17,360 | 17,396 | +0.2% |
| benchmark/sieve | 11.9 | 17.8 | +48.9% | +33.3% | 17,360 | 17,396 | +0.2% |
| benchmark/strings | 6.5 | 11.0 | +69.7% | +34.1% | 17,360 | 17,396 | +0.2% |
| benchmark/text-scan | 7.5 | 11.3 | +49.8% | +31.2% | 17,360 | 17,396 | +0.2% |
| corpus | 490.3 | 560.2 | +14.3% | +6.2% | 17,420 | 17,448 | +0.2% |
| generated/calls-4000 | 181.7 | 203.8 | +12.2% | +21.6% | 29,916 | 37,092 | +24.0% |
| generated/deep-chain-5000 | 217.3 | 257.8 | +18.6% | +7.5% | 37,020 | 36,860 | -0.4% |
| generated/deep-chain-reversed-5000 | 214.0 | 298.8 | +39.6% | +14.0% | 37,208 | 36,988 | -0.6% |
| generated/deep-diamond-20 | 7.2 | 6.6 | -7.6% | +1.1% | 18,156 | 18,268 | +0.6% |
| generated/deep-ring-5000 | 252.5 | 348.8 | +38.1% | +33.1% | 51,392 | 57,268 | +11.4% |
| generated/deep-tree-2 | 4.7 | 5.4 | +14.9% | +26.0% | 18,156 | 18,216 | +0.3% |
| generated/deep-wrapped-64 | 638.7 | 514.6 | -19.4% | -25.6% | 18,156 | 20,844 | +14.8% |
| generated/functions-1000 | 56.7 | 78.6 | +38.7% | +30.6% | 18,156 | 25,060 | +38.0% |
| generated/functions-2000 | 110.3 | 153.4 | +39.1% | +27.4% | 28,036 | 42,028 | +49.9% |
| generated/functions-4000 | 213.3 | 307.9 | +44.4% | +30.6% | 47,612 | 76,380 | +60.4% |
| generated/functions-8000 | 428.9 | 620.8 | +44.8% | +33.3% | 87,296 | 144,992 | +66.1% |
| generated/locals-4000 | 340.6 | 432.2 | +26.9% | +16.2% | 31,572 | 37,264 | +18.0% |
| generated/mixed-4000 | 654.9 | 833.3 | +27.2% | +14.3% | 68,692 | 105,940 | +54.2% |
| generated/statements-4000 | 69.7 | 90.1 | +29.3% | +27.6% | 20,388 | 25,112 | +23.2% |
| real/boing | 26.2 | 32.3 | +23.2% | +9.5% | 17,360 | 17,396 | +0.2% |
| real/exec-demo | 32.4 | 39.5 | +21.8% | +10.4% | 17,364 | 17,400 | +0.2% |
| real/gui | 30.3 | 36.7 | +21.2% | +18.1% | 17,368 | 17,404 | +0.2% |
| real/imageviewer | 67.1 | 76.9 | +14.6% | +7.0% | 17,368 | 17,404 | +0.2% |
| real/services | 13.1 | 15.1 | +14.9% | +31.7% | 17,368 | 17,404 | +0.2% |
| real/workbench | 30.0 | 33.8 | +12.6% | +22.6% | 17,368 | 17,404 | +0.2% |

- **Wrapper workload.** `python3 build/perf/g2/g2cost.py target/release/clc
  build/perf/g2/wrappers-head.json` was run in the SDK with five runs per
  compiler. The source is unchanged (sha256 `ef9a7666…5e9f`), and so is the
  emitted C: `ce97621b…a6c` from base, control and head alike. Every exit
  code is `[0]`, and the program exits 0. This is the "equal output first"
  check.

| Wrappers | `clc` sha256 | Median ms (min-max) | CPU median ms | Peak RSS KB |
|---|---|---:|---:|---:|
| base, 2026-12-13 (`wrappers-base.json`) | `70aac29f…` | 2,695.9 (2,659.5-2,774.1) | 2,693.5 | 258,052 |
| control, same day (`wrappers-base-control.json`) | `70aac29f…` | 2,847.8 (2,819.1-2,931.0) | 2,824.5 | 258,416 |
| head (`wrappers-head.json`) | `6a0a2ec4…` | 3,304.1 (3,264.7-3,381.8) | 3,281.4 | 401,964 |

  Head against base: wall +22.6%, CPU +21.8%, peak RSS +55.8%. Head against
  the same-day control: CPU +16.2%, peak RSS +55.6%.
- **Reading.** No threshold applies (AR-08). Excluding the noise-level
  benchmark rows, the like-for-like CPU cost ranges from +1% to +33%; the
  exception is `deep-wrapped-64`, which is 26% faster. Peak RSS grows
  with function count: +38% at 1,000 generated functions, +66% at 8,000, and
  +56% on the wrapper workload. The small workloads (the benchmarks, the
  `real/*` programs and the corpus files, all near the ~17 MB process floor)
  are unchanged in RSS.

Document hashes (sha256): `compile-head-final.json` `ca6b17c2…7f22`,
`compile-base-control.json` `aaac0892…67ca`, `wrappers-head.json`
`476eb944…30c6`, `wrappers-base-control.json` `359ae79f…e2be`.

### Warm workspace

- In the SDK (script `build/tmp/p722/ws.sh`), `cargo test --workspace
  --no-run` ran first. `cargo test --workspace --quiet` was then timed with
  `date +%s.%N`, the same method as the baseline. The run started with a
  1-minute load of 1.68 and no other-project test process. The load sampler
  (`build/tmp/p722/ws-load.log`) saw no such process during the run. Load
  was 4-10 throughout, consistent with the suite's own parallelism.
- **993.3 s wall** (baseline 712.5 s, +39.4%), **6,190 passed, 0 failed, 11
  ignored** (baseline 5,758 / 0 / 4). That is 432 more tests than the
  baseline, from the spec suites added during G2.
- Test binaries: 205 executables (`--no-run`), 207 result blocks including
  doc-tests. The baseline recorded 196. The 3 `vamos` failures in
  `editor_sources_spec_test` that this host sometimes shows did not occur
  in this run.
- Log: `build/tmp/p722/ws-test.log`.

### Final emission evidence (03-03, 03-04)

- `make emission-diff BASE=c84cfc85`: base `clc` sha256 `82acb59f…8930`, head
  `c651107c…30d1`. **2,133 jobs (default 948, drop-helpers 948, json 237):
  2,133 identical, 0 differing, 0 panics, 0 signal or timeout failures.** No
  corpus program differs against the frozen corrected reference, so no
  correction attribution is needed. The extracted embedded-program
  comparison (`cdiff.py`) was not re-run here. At `7460ce55` it showed only
  the #333 initializer.
- `make emission-diff BASE=e274d5bc`: base `clc` sha256 `ace79a6d…c554`.
  **2,133 jobs: 2,129 identical, 4 differing, 0 panics, 0 signal or
  timeout failures.** The target exits 2, as it does for any difference.

| File | Profile | Helper mode | Difference |
|---|---|---|---|
| `examples/amiga/message-drop.clo` | hosted-amiga | default | line 8919 `goto __cl_c2` → `goto __cl_c3` |
| `examples/amiga/message-drop.clo` | hosted-amiga | drop-helpers | same line |
| `examples/amiga/message-drop.clo` | hosted-amiga-13 | default | same line |
| `examples/amiga/message-drop.clo` | hosted-amiga-13 | drop-helpers | same line |

  A full `diff` of each job (`build/perf/g2/base-clc` against the head
  debug `clc`; script `build/tmp/p722/md.sh`) shows this one line is the
  whole difference. These are the same 4 jobs the phase 4 checkpoint and the
  phase 6 audit classified as #303: the rung of the `pending` scope continues
  at the function scope's rung instead of the sibling `freed` scope's.
  Nothing else differs.

### Package layout

- `make dist` (`VERSION` 1.5.0, `cargo build --release --workspace` in the
  SDK), then `make dist-verify` → `package: verified build/dist`. Nothing is
  published. The previous local candidate (2026-12-12) is kept in
  `build/tmp/p722/pre-dist/`.

| Asset | Bytes | sha256 (`SHA256SUMS`) |
|---|---:|---|
| `clorraine-1.5.0-x86_64-linux.tar.gz` | 9,300,445 | `0034b350db0830833a4f17afa3e5dbcaa177eadb6ab6c77b081adfd817cef790` |
| `clorraine-1.5.0-x86_64-windows.zip` | 12,791,916 | `487b54b2e62b707816925c46ec2566386fa7820143a6109e45705d0ac344a0a9` |
| `install.sh` | 83,842 | `b7979793c403f28516f6198b4c67099e0e3570a9933c07ed1aee50909b5b7e9e` |
| `install.ps1` | 123,693 | `9ea3b045bc20bcba3f3d0f679c947409f24e298a22a9ba495cd9ab5006b052fd` |

- Layout: Linux `clorraine-1.5.0-x86_64-linux/{LICENSE, LICENSE-EXCEPTION.md,
  NOTICE, THIRD_PARTY_NOTICES.md, README.md, bin/{clc, clorraine,
  clorraine-lsp}}`. Windows: the same files with `bin/*.exe`.
- Staged binaries (sha256, bytes):

| Binary | Bytes | sha256 |
|---|---:|---|
| `clc` | 9,982,064 | `6a0a2ec4…485e` |
| `clorraine` | 10,423,544 | `aba883b5…6c8f` |
| `clorraine-lsp` | 6,782,768 | `f0ad7ccd…d64b` |
| `clc.exe` | 13,431,878 | `7194485b…1dce` |
| `clorraine.exe` | 13,433,599 | `81f02891…7ead` |
| `clorraine-lsp.exe` | 13,431,383 | `dea55506…2e69` |

- For reference, the 2026-12-12 local candidate (commit not recorded) had
  `clc` 8,833,808 bytes and `clc.exe` 11,365,463 bytes. The archives are
  10.7% (Linux) and 18.8% (Windows) larger now.

Known limitations: unchanged (measurement only; no code or behaviour change).
- Compiler cost has no threshold (AR-07/AR-08); the growth is filed as #340
  with a known-limitations row. The phase 6 audit measured the wrapper
  workload at about 405 MB at `c84cfc85` too, so it predates the switch.

### Re-batch reasons (7.2.1, AC8)

Every open issue the triage kept, with its batch on the delivery project
(`Release` Later; `Batch` as listed, `Unscheduled` for Later) and the reason
G2's drop authority does not remove its cause.

| Issue | Batch | Reason |
|---|---|---|
| #108 | G3 | an initializer's view binding keeps a temporary's other fields; they need owners in the lowered initializer, not a different drop |
| #109 | Later | which owners a retained initializer view points into is a view-backing question |
| #110 | G3 | an initializer temporary inside a `take` argument has no owner; the A-normal-form lowering gives it one |
| #140 | Later | a module raw pointer into an initializer temporary is a pointer/view escape |
| #115 | G3 | a fresh struct read on a short-circuit right side has no statement owner |
| #117 | G3 | a fresh struct projected in a conditional argument has no owner for its other fields |
| #136 | G3 | a `?:` literal arm's call result has no owner |
| #139 | G3 | a call result compared with null has no owner |
| #157 | G3 | the rest of a field-moved temporary is released at function end, a release placement the lowering decides |
| #202 | G3 | a dot call on a generic call result has no owner |
| #119 | Later | the remaining leak keeps escaping views valid; releasing it needs a view-lifetime model (with #135, #149, #338, #339) |
| #121 | Later | a `defer` storing a temporary's view is a view escape |
| #122 | Later | a borrow-capture lambda storing a temporary's view is a view escape |
| #135 | Later | a callee pushing its own temporary's view is a view escape |
| #149 | Later | a kept view or pointer to a temporary is a view escape |
| #283 | Later | the residual named-local raw store is a view escape; the stopgap E10030 holds |
| #289 | G3 | a template stored through a raw dereference leaks until templates are lowered to IR |
| #120 | Later | a missing E10034 is a loan judgment, not an emission decision |
| #124 | Later | a false E10031 is loan liveness |
| #131 | Later | a missing E10032 is a loan judgment |
| #137 | Later | a false E10021 is the initialization-state analysis |
| #123 | G4 | a duplicable fixed-array lend reaching the caller is the parameter ABI |
| #129 | G3 | the remaining global and bare-pointee forms need the right side evaluated before the release |
| #130 | G3 | a store through a view whose index reassigns it is evaluation order |
| #134 | G3 | the loop-initializer backing released on `continue` is an IR placement decision |
| #306 | G3 | the remaining loop-condition shape is lowered with an adopting carrier, so the plan moves the arms; G3's sequencing of conditionals fixes it (with #337) |
| #323 | G3 | the discard form chosen from the unsubstituted type is a move decision (#337); no user-visible defect |
| #325 | G3 | a raw pointer taken before the statement is an unseen alias, with #129 |
| #326 | G3 | a fresh arm read inline in a literal arm is an emitter-chosen move form (#337) |
| #327 | G3 | the invalid fixed-array field copy is an emitter-chosen move form (#337) |
| #328 | G3 | a lent struct temporary released at function end is a release placement the lowering decides |
| #329 | G3 | the fixed-array element residual is an initializer move (#337); owner decision |
| #331 | G3 | struct-literal field order is evaluation order, like #128 |
| #332 | G4 | the both-null conditional needs the typed C printer |
| #334 | G3 | the guarded conditional element move is an emitter-chosen move form (#337) |

## Close-out (7.3.1)

- **Whole-change review** (`e274d5bc..de9e09c0`): RD-02's eleven acceptance
  criteria traced to evidence; AC3 met under the recorded ruling, AC2 by the
  frozen comparison the Should-Have retired. Findings RV13-001 (re-batch
  reasons, AC8), RV13-002 (#306 debug stop), RV13-003 (dead accessor),
  RV13-004 and RV14-001 (ledger wording) fixed; the confirmation round read
  every re-batched issue's board fields back. Review clean.
- **`make asan`** passed at `e52a4891` (52 suites, no sanitizer report). The
  only compiler change after it is `b4cf3f10`, the removal of an unused
  accessor.
- **`make verify`** passed at `de9e09c0` (18:47-19:53): check, bench-shape,
  ubsan, drop-helpers, every FS-UAE gate (A500/KS1.3, A600, A1200, both RTG
  boards), differential, corpus-fs-uae and run-fault-amiga. It covers the
  phase 7 gate's selected legs (check, ubsan) and the asan leg above.
- **Dist:** `make dist` and `make dist-verify` passed in 7.2.2.
- **Known limitations:** reconciled through phases 6-7 (#115, #119, #120,
  #306, #331, #332, #334, #338, #339, #340 and the #329 residual); no
  further change at close-out.
- **Open by design:** #46 (until #337), #147, the partly fixed and
  re-batched issues listed above; follow-ups #336-#340.
