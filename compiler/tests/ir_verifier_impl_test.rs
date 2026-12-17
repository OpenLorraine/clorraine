//! Implementation tests of the IR verifier's determinism and bounds.
//!
//! The specification suite pins which invariant each malformed body
//! violates. These tests pin two properties of the walk itself: the same
//! input always yields the same answer (the first violation is chosen
//! deterministically, not by hash or thread order), and the fixed point over
//! loops is reached in bounded work, so deeply nested and long sequences of
//! owning loops verify without exhausting time or the compiler stack.

use std::time::{Duration, Instant};

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ir::verify::Invariant;
use clc::ir::{actions, concrete, verify, PlaceBase, Statement, Value, ValueKind};
use clc::profile::Profile;

/// Analyzes, prepares and plans `text`, then runs `check` on the result.
fn with_plan<R: Send + 'static>(
    text: String,
    check: impl FnOnce(&clc::own::OwnershipOutput, &concrete::ConcreteProgram, &actions::ActionPlan, &clc::types::TypeTable) -> R
        + Send
        + 'static,
) -> R {
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "main.clo".to_owned(), text }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        check(ownership, &program, &plan, &sema.table)
    })
}

/// A program with owned locals, a generic instance, a loop with `break` and
/// `continue`, a `defer` and an early return.
const MIXED: &str = r#"
module impl.verifydet;
import { println } from std.io;
import { String, stringOf } from std.text;
func keep<T>(take v: T): T { return v; }
func walk(n: i32): i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    while (i < n) {
        let s: String = stringOf("w");
        i++;
        if (i == 2) { continue; }
        if (i == 4) { break; }
        total = total + i32(len(s));
    }
    return total;
}
func main(): i32 {
    let a = keep<String>(stringOf("a"));
    let b = keep<i32>(3);
    defer { println(a); }
    if (b > 5) { return 1; }
    return walk(6) - 2;
}
"#;

/// Verifying the same program twice gives the same answer, and the forced
/// fault reports the same violation, function and position every time.
#[test]
fn should_answer_identically_on_repeated_runs() {
    let outcomes = with_plan(MIXED.to_owned(), |ownership, program, plan, types| {
        let clean: Vec<Result<(), verify::Violation>> =
            (0..3).map(|_| verify::verify(ownership, program, plan, types)).collect();
        let forced: Vec<String> = (0..3)
            .map(|_| {
                verify::verify_with_fault(ownership, program, plan, types)
                    .expect_err("the injected fault is reported")
                    .to_string()
            })
            .collect();
        (clean, forced)
    });
    let (clean, forced) = outcomes;
    assert!(clean.iter().all(Result::is_ok), "the program verifies: {clean:?}");
    assert!(forced.windows(2).all(|pair| pair[0] == pair[1]), "the forced fault is deterministic: {forced:?}");
    assert!(forced[0].starts_with("IR verifier: "), "the fixed text: {}", forced[0]);
}

/// A program of `depth` loops nested inside each other, each owning a
/// `String`, with a `break` and a `continue` at the innermost level.
fn nested_loops(depth: usize) -> String {
    let mut body = String::from("if (n == 3) { break; }\nif (n == 4) { continue; }\nn++;\n");
    for level in (0..depth).rev() {
        body = format!(
            "let k{level}: i32 = 0;\nwhile (k{level} < 2) {{\nlet s{level}: String = stringOf(\"x\");\nk{level}++;\n{body}}}\n"
        );
    }
    format!(
        "module impl.verifydeep;\nimport {{ String, stringOf }} from std.text;\nfunc deep(): i32 {{\nlet n: i32 = 0;\n{body}return n;\n}}\nfunc main(): i32 {{ return deep() - deep(); }}\n"
    )
}

/// A program of `count` owning loops in sequence, each with a `break`. The
/// counters are `c0`, `c1`, … because `i8`, `i16` and the like are type
/// names.
fn sequential_loops(count: usize) -> String {
    let mut body = String::new();
    for index in 0..count {
        body.push_str(&format!(
            "let c{index}: i32 = 0;\nwhile (c{index} < 3) {{\nlet s{index}: String = stringOf(\"y\");\nc{index}++;\nif (c{index} == 2) {{ break; }}\n}}\n"
        ));
    }
    format!(
        "module impl.verifyseq;\nimport {{ String, stringOf }} from std.text;\nfunc many(): i32 {{\n{body}return 0;\n}}\nfunc main(): i32 {{ return many(); }}\n"
    )
}

/// Verifies `text` and returns the elapsed time; the program must verify.
fn timed_verify(text: String) -> Duration {
    with_plan(text, |ownership, program, plan, types| {
        let start = Instant::now();
        let result = verify::verify(ownership, program, plan, types);
        let elapsed = start.elapsed();
        assert!(result.is_ok(), "the program verifies: {result:?}");
        elapsed
    })
}

/// Deeply nested and long sequences of owning loops reach the fixed point in
/// bounded work: each verifies cleanly well within a generous time budget,
/// and doubling the sequence length does not blow up the work.
#[test]
fn should_reach_the_loop_fixed_point_in_bounded_work() {
    let budget = Duration::from_secs(60);
    let deep = timed_verify(nested_loops(12));
    assert!(deep < budget, "12 nested owning loops verify in {deep:?}");
    let short = timed_verify(sequential_loops(50));
    let long = timed_verify(sequential_loops(100));
    assert!(long < budget, "100 sequential owning loops verify in {long:?}");
    // Twice the loops may cost more, but not by a power: a walk that
    // re-explored earlier loops per later loop would grow far faster.
    let floor = Duration::from_millis(50);
    assert!(
        long <= (short.max(floor)) * 8,
        "100 loops ({long:?}) cost at most eight times 50 loops ({short:?})"
    );
}

/// A loop around a `switch` on a state variable whose every clause tests a
/// different `bool` parameter: each clause's branch learns a fact about its
/// own parameter, so a walk that kept every combination of facts apart would
/// visit exponentially many paths.
fn switch_machine(cases: usize) -> String {
    let params: Vec<String> = (0..cases).map(|index| format!("b{index}: bool")).collect();
    let mut clauses = String::new();
    for index in 0..cases {
        let next = if index + 1 == cases { -1 } else { index as i64 + 1 };
        clauses.push_str(&format!(
            "case {index}:\nif (b{index}) {{ total = total + i32(len(s)); }}\nstate = {next};\nbreak;\n"
        ));
    }
    let args: Vec<&str> = (0..cases).map(|index| if index % 2 == 0 { "true" } else { "false" }).collect();
    format!(
        "module impl.verifyswitch;\nimport {{ String, stringOf }} from std.text;\nfunc machine({}): i32 {{\nlet state: i32 = 0;\nlet total: i32 = 0;\nwhile (state >= 0) {{\nlet s: String = stringOf(\"m\");\nswitch (state) {{\n{clauses}default:\nstate = -1;\nbreak;\n}}\n}}\nreturn total;\n}}\nfunc main(): i32 {{ return machine({}) - {}; }}\n",
        params.join(", "),
        args.join(", "),
        cases.div_ceil(2)
    )
}

/// Branch facts never multiply the paths: a sixteen-clause state machine
/// verifies within the budget, and doubling the clauses costs at most eight
/// times the work, as the loop shapes above.
#[test]
fn should_keep_the_branch_facts_of_a_state_machine_bounded() {
    let budget = Duration::from_secs(60);
    let short = timed_verify(switch_machine(8));
    let long = timed_verify(switch_machine(16));
    assert!(long < budget, "a sixteen-clause machine verifies in {long:?}");
    let floor = Duration::from_millis(50);
    assert!(
        long <= (short.max(floor)) * 8,
        "sixteen clauses ({long:?}) cost at most eight times eight clauses ({short:?})"
    );
}

/// A program whose module initializers lend, consume and keep fresh owners.
const INITIALIZERS: &str = r#"
module impl.verifyinit;
import { String, stringOf } from std.text;
func size(s: String): i32 { return i32(len(s)); }
func consume(take s: String): i32 { return i32(len(s)); }
func view(s: str): str { return s; }
let n: i32 = size(stringOf("abc"));
let m: i32 = consume(stringOf("de"));
let shown: str = view(stringOf("kept"));
func main(): i32 { return n + m + i32(len(shown)) - 9; }
"#;

/// Plans `INITIALIZERS`, lets `edit` change the plan, and runs the checks
/// the debug driver runs.
fn verify_initializers(edit: impl FnOnce(&mut actions::ActionPlan) + Send + 'static) -> Result<(), verify::Violation> {
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "main.clo".to_owned(), text: INITIALIZERS.to_owned() }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let mut plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        edit(&mut plan);
        verify::verify_program(loaded, sema, ownership, &program, &plan)
    })
}

/// The checks the driver runs include the initializers' own expressions:
/// the program verifies clean, and a lent fresh owner whose slot and release
/// are gone from the plan is reported in its binding.
#[test]
fn should_check_initializer_expressions_in_the_driver_entry_point() {
    assert_eq!(verify_initializers(|_| {}), Ok(()), "the initializers verify clean");
    let dropped = verify_initializers(|plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "n").expect("n");
        let owned: Vec<actions::SlotId> = init
            .slots()
            .iter()
            .filter(|slot| slot.kind == actions::SlotKind::Owned)
            .map(|slot| slot.id.clone())
            .collect();
        assert!(!owned.is_empty(), "the lent string has an owned slot");
        init.slots_mut().retain(|slot| !owned.contains(&slot.id));
        init.releases_mut().retain(|id| !owned.contains(id));
    });
    let violation = dropped.expect_err("the missing slot is reported");
    assert_eq!(violation.function, "impl.verifyinit::n");
    assert!(violation.to_string().starts_with("IR verifier: missing drop"), "{violation}");
}

/// Correlated selections: loop.
const SELECT_LOOP: &str = r#"
module t;
import { String, stringOf } from std.text;
import { println } from std.io;
struct Box { v: String; }
func makeBox(): Box { return Box { v: stringOf("ab") }; }
func g(c0: bool, c1: bool): i32 {
    let b0: Box = Box { v: stringOf("b0") };
    let b1: Box = Box { v: stringOf("b1") };
    let n: i32 = 0;
    let k: i32 = 0;
    while (k < 2) {
        k = k + 1;
        let v0: str = (c0 ? b0 : (c1 ? b1 : makeBox())).v;
        n = n + i32(len(v0));
        let v1: str = (c1 ? b1 : (c0 ? b0 : makeBox())).v;
        n = n + i32(len(v1));
    }
    return n;
}
func main(): i32 {
    let total: i32 = g(true, true) + g(true, false) + g(false, true) + g(false, false);
    println($"total {total}");
    return 0;
}
"#;

/// Correlated selections: nested.
const SELECT_NESTED: &str = r#"
module t;
import { String, stringOf } from std.text;
import { println } from std.io;
struct Box { v: String; }
func makeBox(): Box { return Box { v: stringOf("ab") }; }
func g(c0: bool, c1: bool, c2: bool): i32 {
    let c3: bool = c0 && c2;
    let b3: Box = Box { v: stringOf("b3") };
    let b0: Box = Box { v: stringOf("b0") };
    let b1: Box = Box { v: stringOf("b1") };
    let b2: Box = Box { v: stringOf("b2") };
    let n: i32 = 0;
    let k: i32 = 0;
    while (k < 2) {
        k = k + 1;
        let v0: str = (c0 ? b0 : (c1 ? b1 : (c2 ? b2 : (c3 ? b3 : makeBox())))).v;
        n = n + i32(len(v0));
        let v1: str = (c3 ? b3 : (c2 ? b2 : (c0 ? b0 : (c1 ? b1 : makeBox())))).v;
        n = n + i32(len(v1));
    }
    return n;
}
func main(): i32 {
    let total: i32 = g(true, true, false) + g(false, false, true) + g(false, false, false);
    println($"total {total}");
    return 0;
}
"#;

/// Correlated selections: for.
const SELECT_FOR: &str = r#"
module t;
import { String, stringOf } from std.text;
import { println } from std.io;
struct Box { v: String; }
func makeBox(): Box { return Box { v: stringOf("ab") }; }
func g(c0: bool, c1: bool, c2: bool): i32 {
    let b0: Box = Box { v: stringOf("b0") };
    let b1: Box = Box { v: stringOf("b1") };
    let b2: Box = Box { v: stringOf("b2") };
    let n: i32 = 0;
    for (let k: i32 = 0; k < 2; k++) {
        let v0: str = (c0 ? b0 : (c1 ? b1 : (c2 ? b2 : makeBox()))).v;
        n = n + i32(len(v0));
        let v1: str = (c2 ? b2 : (c0 ? b0 : (c1 ? b1 : makeBox()))).v;
        n = n + i32(len(v1));
    }
    return n;
}
func main(): i32 {
    let total: i32 = g(true, true, false) + g(false, false, true) + g(false, false, false);
    println($"total {total}");
    return 0;
}
"#;

/// Correlated selections: do.
const SELECT_DO: &str = r#"
module t;
import { String, stringOf } from std.text;
import { println } from std.io;
struct Box { v: String; }
func makeBox(): Box { return Box { v: stringOf("ab") }; }
func g(c0: bool, c1: bool, c2: bool): i32 {
    let b0: Box = Box { v: stringOf("b0") };
    let b1: Box = Box { v: stringOf("b1") };
    let b2: Box = Box { v: stringOf("b2") };
    let n: i32 = 0;
    let k: i32 = 0;
    do {
        k = k + 1;
        let x: bool = (c0 && len((c1 ? b1 : makeBox()).v) > 0) || (c2 && len((c0 ? b0 : makeBox()).v) > 1);
        if (x) { n = n + 1; }
        let y: bool = c1 || len((c2 ? b2 : makeBox()).v) > 0;
        if (y) { n = n + 2; }
        let z: bool = c0 || (c1 ? len((c2 ? b2 : makeBox()).v) > 0 : false);
        if (z) { n = n + 4; }
    } while (k < 3);
    return n;
}
func main(): i32 {
    let total: i32 = g(true, true, false) + g(false, false, true) + g(false, false, false);
    println($"total {total}");
    return 0;
}
"#;

/// Owners filled on the paths a `?:` or `&&`/`||` selects and read inside
/// the same selection, in loops, nested three and four deep, verify clean:
/// joining the loop's paths keeps the facts each read is guarded by.
#[test]
fn should_verify_correlated_selections_in_loops_clean() {
    for (name, text) in [("loop", SELECT_LOOP), ("nested", SELECT_NESTED), ("for", SELECT_FOR), ("do", SELECT_DO)] {
        let result = with_plan(text.to_owned(), |ownership, program, plan, types| verify::verify(ownership, program, plan, types));
        assert_eq!(result, Ok(()), "{name} verifies clean");
    }
}

/// An `if`/`else if` chain over `arms` boolean parameters, each arm filling
/// its own string, with an owner before the chain and a read after it.
fn if_chain(arms: usize) -> String {
    let params: Vec<String> = (0..arms).map(|index| format!("f{index}: bool")).collect();
    let mut body = String::new();
    for index in 0..arms {
        let head = if index == 0 { "if" } else { " else if" };
        body.push_str(&format!("{head} (f{index}) {{\nlet t{index}: String = stringOf(\"t\");\nprint(t{index});\n}}"));
    }
    body.push_str(" else {\nprint(\"none\");\n}\n");
    let args: Vec<&str> = (0..arms).map(|index| if index == arms - 1 { "true" } else { "false" }).collect();
    format!(
        "module impl.verifychain;\nimport {{ String, stringOf }} from std.text;\nimport {{ print }} from std.io;\nfunc f({}): i32 {{\nlet s: String = stringOf(\"s\");\n{body}print(s);\nreturn 0;\n}}\nfunc main(): i32 {{ return f({}); }}\n",
        params.join(", "),
        args.join(", ")
    )
}

/// A long `if`/`else if` chain reaches a join with more distinct fact sets
/// than the walk keeps apart: it verifies clean within the budget, and
/// doubling its arms costs at most eight times the work.
#[test]
fn should_verify_a_long_if_chain_in_bounded_work() {
    let budget = Duration::from_secs(60);
    let short = timed_verify(if_chain(12));
    let long = timed_verify(if_chain(24));
    assert!(long < budget, "a twenty-four-arm chain verifies in {long:?}");
    let floor = Duration::from_millis(50);
    assert!(long <= (short.max(floor)) * 8, "twenty-four arms ({long:?}) cost at most eight times twelve ({short:?})");
}

/// A call nested in a binary operand is reported deterministically by the
/// direct A-normal-form verifier, at the assignment's IR position.
const ANF_IMPL: &str = r#"module impl.anf;

func helper(): i32 { return 7; }

func clean(a: i32, b: i32): i32 {
    let sum: i32 = a + b;
    return sum;
}

func main(): i32 {
    let r: i32 = clean(1, 2);
    return r;
}
"#;

#[test]
fn should_report_nested_effect_deterministically_under_the_direct_anf_verifier() {
    let outcomes = clc::stack::run_on_compiler_stack(|| {
        let mut analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "main.clo".to_owned(), text: ANF_IMPL.to_owned() }],
            Mode::Full,
            true,
        );
        let loaded = analysis.loaded.take().expect("a loaded program");
        let (sema, mut ownership) = analysis.typed.take().expect("the program type-checks");
        let graph = ownership
            .functions
            .iter_mut()
            .find(|function| function.name == "clean" && function.lambda_site.is_none())
            .expect("clean");
        let mut edited = false;
        for block in &mut graph.blocks {
            for instr in &mut block.statements {
                if let Statement::Assign { target, value } = &mut instr.statement {
                    if target.projections.is_empty()
                        && matches!(target.base, PlaceBase::Local(ref name) if name == "sum")
                    {
                        let ValueKind::Binary { left, .. } = &mut value.kind else {
                            panic!("sum is a binary");
                        };
                        let ty = left.ty.clone();
                        **left = Value::new(
                            ty,
                            ValueKind::Call {
                                callee: "helper".to_owned(),
                                type_args: Vec::new(),
                                args: Vec::new(),
                                receiver: None,
                            },
                        );
                        edited = true;
                    }
                }
            }
        }
        assert!(edited, "the sum fill is edited");
        let program = concrete::prepare(&loaded, &sema, &ownership).expect("prepared");
        let plan = actions::plan(&loaded, &sema, &ownership, &program, false).expect("planned");
        let first = verify::verify_anf(&ownership, &program, &plan, &sema.table);
        let second = verify::verify_anf(&ownership, &program, &plan, &sema.table);
        (first, second)
    });
    let (first, second) = outcomes;
    assert_eq!(first, second, "the verifier answers deterministically");
    let violation = first.expect_err("the nested call is reported by the direct verifier");
    assert_eq!(violation.invariant, Invariant::NestedEffect);
    assert_eq!(violation.function, "impl.anf::clean");
    assert!(violation.position.starts_with("block "), "the position is an IR position: {violation}");
}

#[test]
fn should_name_the_nested_effect_invariant() {
    assert_eq!(Invariant::NestedEffect.name(), "nested effect");
}
