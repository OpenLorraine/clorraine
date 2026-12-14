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
use clc::ir::{actions, concrete, verify};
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

