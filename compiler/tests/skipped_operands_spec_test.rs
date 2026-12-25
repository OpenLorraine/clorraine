//! Specification tests for operands that are skipped.
//!
//! `&&` and `||` evaluate their right side only when the left side does not
//! decide the result, and `? :` evaluates its condition and then exactly one
//! arm (chapter 4). So nothing of a skipped operand runs: no call, no update,
//! no trap, wherever the expression stands. An operand that is not skipped
//! runs once. Every function here that makes a value prints a line, so a part
//! that ran without being asked for shows in the output.
//!
//! Each program is built for the host with the strict flags, AddressSanitizer
//! and UndefinedBehaviorSanitizer, and run with leak detection.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir(PathBuf);

impl ScratchDir {
    /// Creates a unique directory for one program.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-skipped-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The declarations every program starts with.
const PRELUDE: &str = r#"module m;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
struct Pair { a: String; b: String; }
struct Row { n: i32; a: i32[2]; }
func yes(): bool { return true; }
func no(): bool { return false; }
func own(k: i32): String { println($"own {k}"); return stringOf($"t{k}"); }
func same(take s: String): String { return s; }
func eat(take s: String): i32 { println($"eat {s}"); return i32(len(s)); }
func mkP(k: i32): P { println($"mkP {k}"); return P { s: stringOf($"p{k}"), n: k }; }
func eatP(take p: P): i32 { println($"eatP {p.n}"); return p.n; }
func twice(n: i32): i32 { return n * 2; }
func say(v: str): String { println(v); return stringOf(v); }
"#;

/// Builds `PRELUDE` with `body` and runs it.
fn run(body: &str) -> Output {
    let scratch = ScratchDir::new();
    let dir = scratch.0.as_path();
    std::fs::write(dir.join("main.clo"), format!("{PRELUDE}{body}")).expect("write the program");
    let step = |command: &mut Command| {
        let output = command.current_dir(dir).output().unwrap_or_else(|error| panic!("cannot run {command:?}: {error}"));
        assert_eq!(output.status.code(), Some(0), "{command:?}:\n{}\n{body}", String::from_utf8_lossy(&output.stderr));
    };
    step(Command::new(env!("CARGO_BIN_EXE_clc")).args(["--profile", "host", "-o", "out.c", "main.clo"]));
    step(Command::new("cc").args([
        "-std=c99",
        "-O0",
        "-g",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-fsanitize=address,undefined",
        "-fno-sanitize-recover=all",
        "-no-pie",
        "-o",
        "program",
        "out.c",
    ]));
    // A loop that never ends is a wrong value too, so the run is bounded.
    Command::new("timeout")
        .arg("20")
        .arg(dir.join("program"))
        .env("ASAN_OPTIONS", "detect_leaks=1:symbolize=0:detect_stack_use_after_return=1")
        .output()
        .expect("run the program")
}

/// Runs a program and checks what it prints.
fn prints(body: &str, expected: &str) {
    let output = run(body);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let shown: String = stdout.lines().take(200).fold(String::new(), |text, line| text + line + "\n");
    assert_eq!(shown, expected, "standard output of\n{body}\n{stderr}");
    assert_eq!(output.status.code(), Some(0), "exit status of\n{body}\n{stderr}");
}

/// The length of a part of a call's result is computed only on the path that
/// asks for it.
#[test]
fn should_skip_the_length_of_a_part_of_a_call() {
    prints(
        r#"func pick(c: bool): i32 { return c ? 1 : i32(len(mkP(1).s)); }
func main(): i32 {
    let c: bool = yes();
    let n: i32 = c ? 1 : i32(len(mkP(2).s));
    let b: bool = c || len(mkP(3).s) > 0;
    let d: bool = !c && len(mkP(4).s) > 0;
    println($"{n} {b} {d} {pick(true)}");
    println($"{pick(false)} {!c || len(mkP(5).s) > 1}");
    return 0;
}
"#,
        "1 true false 1\nmkP 1\nmkP 5\n2 true\n",
    );
}

/// A returned `&&` or `||` makes the value its right side needs only when it
/// evaluates that side, also when the left side is composite.
#[test]
fn should_skip_the_right_side_of_a_returned_condition() {
    prints(
        r#"func one(c: bool): bool { return c && eat(own(1)) > 0; }
func two(c: bool, e: bool): bool { return (c && e) && eat(own(2)) > 0; }
func three(c: bool, e: bool): bool { return (c || e) || eat(own(3)) > 0; }
func four(c: bool, e: bool): bool { return !(c && e) || eat(own(4)) > 5; }
func main(): i32 {
    println($"{one(false)} {two(false, true)} {two(true, false)} {three(false, true)} {four(true, false)}");
    println($"{one(true)}");
    println($"{two(true, true)}");
    println($"{three(false, false)}");
    println($"{four(true, true)}");
    return 0;
}
"#,
        "false false false true true\nown 1\neat t1\ntrue\nown 2\neat t2\ntrue\nown 3\neat t3\ntrue\nown 4\neat t4\nfalse\n",
    );
}

/// The condition of a `for` loop evaluates the right side of `&&` in every
/// round whose left side holds.
#[test]
fn should_evaluate_the_right_side_of_a_for_condition() {
    prints(
        r#"func main(): i32 {
    let k: i32 = 0;
    for (let i: i32 = 5; i > 0 && len(same(own(i))) > 9; i--) { k++; }
    println($"{k}");
    for (let i: i32 = 2; i > 0 && len(same(own(i))) > 1; i--) { k++; }
    println($"{k}");
    for (let i: i32 = 0; i > 0 && len(same(own(i))) > 1; i--) { k++; }
    println($"{k}");
    return 0;
}
"#,
        "own 5\n0\nown 2\nown 1\n2\n2\n",
    );
}

/// A `for` loop without a variable whose condition makes a value makes it
/// once per test and releases it.
#[test]
fn should_release_what_a_for_condition_makes() {
    prints(
        r#"func main(): i32 {
    let k: i32 = 0;
    for (; len(same(own(1))) > 9; ) { k++; }
    for (; k < 2 && len(same(own(2))) > 1; ) { k++; }
    println($"{k}");
    return 0;
}
"#,
        "own 1\nown 2\nown 2\n2\n",
    );
}

/// A loop inside a loop, whose condition makes a value, ends both.
#[test]
fn should_end_a_loop_around_a_loop_whose_condition_makes_a_value() {
    prints(
        r#"func main(): i32 {
    let i: i32 = 0;
    let n: i32 = 0;
    while (i < 2) {
        i++;
        let j: i32 = 0;
        do { j++; n++; } while (j < 2 && len(own(j)) > 0);
    }
    println($"{n}");
    for (let a: i32 = 0; a < 2; a++) {
        for (let b: i32 = 0; b < 2 && len(same(own(b))) > 0; b++) {
            if (b == 1) { continue; }
            n++;
        }
    }
    println($"{n}");
    return 0;
}
"#,
        "own 1\nown 1\n4\nown 0\nown 1\nown 0\nown 1\n6\n",
    );
}

/// The same loops in a deferred block, which is printed once for every way out
/// of its scope, end as well.
#[test]
fn should_end_the_loops_of_a_deferred_block() {
    prints(
        r#"func f(c: bool, early: bool): i32 {
    let n: i32 = 0;
    defer {
        let i: i32 = 0;
        while (i < 2) {
            i++;
            let j: i32 = 0;
            while (j < 2 && len(own(j)) > 0) { j++; }
            println($"after {j}");
        }
        println($"end {n}");
    }
    defer { if (c) { let j: i32 = 0; while (len(own(j + 5)) > 0 && j < 1) { j++; } } }
    for (let k: i32 = 0; k < 2; k++) {
        defer { let j: i32 = 0; do { j++; } while (j < 2 && len(own(j + 7)) > 0); println("round"); }
        if (early) { return n; }
        n++;
    }
    return n;
}
func main(): i32 {
    println($"{f(false, true)}");
    println($"{f(true, false)}");
    return 0;
}
"#,
        "own 8\nround\nown 0\nown 1\nafter 2\nown 0\nown 1\nafter 2\nend 0\n0\n\
         own 8\nround\nown 8\nround\nown 5\nown 6\nown 0\nown 1\nafter 2\nown 0\nown 1\nafter 2\nend 2\n2\n",
    );
}

/// An argument of a type parameter's type is made only when the call is
/// evaluated.
#[test]
fn should_skip_an_argument_of_a_type_parameters_type() {
    prints(
        r#"func eatT<T>(take v: T): i32 { let k = v; return 1; }
func thru<T>(take v: T): T { return v; }
func f<T>(mk: func(str): T, take a: T, c: bool): i32 {
    if (c && eatT<T>(!c ? mk("skipped") : a) > 0) { return 1; }
    return 0;
}
func g<T>(mk: func(str): T, take a: T, take b: T, c: bool): T {
    return c ? thru<T>(c ? mk("then") : a) : thru<T>(b);
}
func main(): i32 {
    println($"{f<String>(say, stringOf("one"), no())}");
    println($"{f<String>(say, stringOf("one"), yes())}");
    println(g<String>(say, stringOf("a"), stringOf("b"), no()));
    println(g<String>(say, stringOf("a"), stringOf("b"), yes()));
    return 0;
}
"#,
        "0\n1\nb\nthen\nthen\n",
    );
}

/// A statement that is a conditional of structs evaluates every field of the
/// chosen arm, in order, and no field of the other one.
#[test]
fn should_evaluate_the_fields_of_the_chosen_arm_only() {
    prints(
        r#"func main(): i32 {
    let c: bool = yes();
    no() ? Pair { a: c ? say("BAD") : say("bad"), b: say("x") } : Pair { a: say("good"), b: say("y") };
    yes() ? Pair { a: c ? say("one") : say("BAD"), b: say("two") } : Pair { a: say("BAD"), b: say("bad") };
    let p: P = P { s: stringOf("pp"), n: 1 };
    yes() ? Pair { a: (no() ? p : mkP(2)).s, b: stringOf("three") } : Pair { a: say("BAD"), b: say("bad") };
    println(p.s);
    return 0;
}
"#,
        "good\ny\none\ntwo\nmkP 2\npp\n",
    );
}

/// The length of a choice between places, or between a place and a new value,
/// moves nothing, wherever it stands; a new value is released.
#[test]
fn should_leave_what_a_length_chooses_where_it_is() {
    let choices = [
        ("c ? a[0] : a[1]", "c ? 3 : 2"),
        ("c ? a[i] : a[0]", "c ? 2 : 3"),
        ("c ? a[0] : s", "c ? 3 : 4"),
        ("c ? s : own(12345)", "c ? 4 : 6"),
        ("c ? q.a[0] : own(12345)", "c ? 1 : 6"),
        ("c ? q.a[i] : a[1]", "c ? 5 : 2"),
        ("c ? (d ? a[0] : s) : own(12345)", "c ? 3 : 6"),
        ("c ? mk()[i] : a[0]", "c ? 7 : 3"),
        ("c ? mkQ().a[1] : s", "c ? 8 : 4"),
    ];
    let bodies = [
        "let n: i32 = i32(len(E)); return n;",
        "return i32(len(E));",
        "let n: i32 = 0; n = i32(len(E)); n += i32(len(E)); return n / 2;",
        "if (i32(len(E)) == (V)) { return V; } return 0;",
        "let n: i32 = 0; while (n < 2 && i32(len(E)) == (V)) { n++; } return n == 2 ? (V) : 0;",
        "let n: i32 = 0; do { n++; } while (n < 2 && i32(len(E)) == (V)); return n == 2 ? (V) : 0;",
        "return id(i32(len(E)));",
        "return i > 0 ? i32(len(E)) : 0;",
        "return i > 0 && i32(len(E)) == (V) ? (V) : 0;",
        "let p: P = P { s: stringOf(\"\"), n: i32(len(E)) }; return p.n;",
        "defer { if (i32(len(E)) != (V)) { println(\"BAD\"); } } return V;",
    ];
    let mut functions = String::from(
        "struct Q { a: String[2]; n: i32; }\n\
         func id(i: i32): i32 { return i; }\n\
         func mk(): String[2] { return [stringOf(\"m\"), stringOf(\"m123456\")]; }\n\
         func mkQ(): Q { return Q { a: [stringOf(\"q\"), stringOf(\"q1234567\")], n: 1 }; }\n",
    );
    let (mut calls, mut expected) = (String::new(), String::new());
    for (choice, (expression, value)) in choices.iter().enumerate() {
        // `own` prints; make the value without it.
        let expression = expression.replace("own(12345)", "stringOf($\"o{i + 12344}\")");
        for (body, text) in bodies.iter().enumerate() {
            let text = text.replace('E', &expression).replace('V', value);
            let _ = writeln!(
                functions,
                "func f{choice}x{body}(c: bool, d: bool, a: String[2], q: Q, s: String, i: i32): i32 {{ {text} }}"
            );
            let _ = writeln!(
                calls,
                "    println($\"{choice} {body} {{f{choice}x{body}(true, true, a, q, s, 1)}} {{f{choice}x{body}(false, true, a, q, s, 1)}} \
                 {{a[0]}} {{a[1]}} {{q.a[0]}} {{q.a[1]}} {{s}}\");"
            );
            let (yes, no) = value.trim_start_matches("c ? ").split_once(" : ").expect("both values");
            let _ = writeln!(expected, "{choice} {body} {yes} {no} a00 a1 q q1234 s000");
        }
    }
    prints(
        &format!(
            "{functions}func main(): i32 {{\n    let a: String[2] = [stringOf(\"a00\"), stringOf(\"a1\")];\n\
             let q: Q = Q {{ a: [stringOf(\"q\"), stringOf(\"q1234\")], n: 1 }};\n\
             let s: String = stringOf(\"s000\");\n{calls}    return 0;\n}}\n"
        ),
        &expected,
    );
}

/// The arm beside an element at a constant index is evaluated only when the
/// condition chooses it.
#[test]
fn should_skip_the_arm_beside_an_element() {
    prints(
        r#"func main(): i32 {
    let z: i32[2] = [4, 5];
    let r: Row = Row { n: 1, a: [6, 7] };
    let c: bool = no();
    let x: i32 = 1 + (c ? eatP(mkP(1)) : z[1]);
    println($"{x}");
    x = 1 + (!c ? z[0] : eatP(mkP(2)));
    println($"{x}");
    x += eat(own(3)) + (c ? eatP(mkP(3)) : r.a[1]);
    println($"{x}");
    if ((c ? eatP(mkP(4)) : z[1]) > 2) { println("larger"); }
    x = 1 + (!c ? eatP(mkP(5)) : z[1]);
    println($"{x}");
    return 0;
}
"#,
        "6\n5\nown 3\neat t3\n14\nlarger\nmkP 5\neatP 5\n6\n",
    );
}

/// The length of a conditional in a loop condition evaluates the chosen arm
/// only, and an index of the other one cannot end the program.
#[test]
fn should_skip_an_arm_under_a_length_in_a_loop_condition() {
    prints(
        r#"func main(): i32 {
    let z: i32[2] = [4, 5];
    let far: i32 = 9;
    let k: i32 = 0;
    while (len(no() ? [eat(own(1)), 2] : z) == 2 && k < 2) { k++; }
    println($"{k}");
    for (let i: i32 = 0; len(yes() ? z : [eat(own(2)), 2]) == 2 && i < 1; i++) { k++; }
    println($"{k}");
    do { k++; } while (len(no() ? [3, eatP(mkP(3))] : z) == 2 && k < 5);
    println($"{k}");
    while (len(no() ? [eat(stringOf($"{z[far]}")), z[far]] : z) == 2 && k < 6) { k++; }
    while (len([no() ? own(4) : own(5), own(6)]) == 2 && k < 7) { k++; }
    println($"{k} {len(no() ? [eat(own(7)), 2] : z)}");
    return 0;
}
"#,
        "2\n3\n5\nown 5\nown 6\nown 5\nown 6\n7 2\n",
    );
}

/// Expressions with an effect, each a number above zero when it is allowed to
/// run: a call, a call that takes a new value, parts of a call's result, two
/// updates, and two reads that would end the program.
const EFFECTS: [(&str, &str); 8] = [
    ("call", "bad()"),
    ("take", "eat(own(1))"),
    ("length", "i32(len(mkP(1).s))"),
    ("part", "mkP(1).n"),
    ("before", "(++n)"),
    ("after", "(n++)"),
    ("divide", "9 / zero"),
    ("index", "z[far]"),
];

/// Conditions that skip the expression in the place of `E`, alone or inside a
/// literal, an argument, a template or an index, with their value.
const SKIPS: [(&str, bool); 17] = [
    ("no() && E > 0", false),
    ("yes() || E > 0", true),
    ("(no() || no()) && E > 0", false),
    ("(yes() && yes()) || E > 0", true),
    ("(yes() ? 1 : E) > 0", true),
    ("(no() ? E : 1) > 0", true),
    ("(no() ? E : z[1]) > 0", true),
    ("(yes() ? z[1] : E) > 7", false),
    ("yes() ? no() : E > 0", false),
    ("no() && [E, 2][0] > 0", false),
    ("yes() || (yes() ? [E, 1] : [3, 4])[0] > 0", true),
    ("no() && (no() ? z : [3, E])[1] > 0", false),
    ("yes() || Row { n: E, a: [1, 2] }.n > 0", true),
    ("yes() ? yes() : Row { n: 1, a: [E, 2] }.a[0] > 0", true),
    ("no() && twice(E) > 0", false),
    ("yes() || len($\"{E}\") > 0", true),
    ("no() && z[E % 2] > 0", false),
];

/// Places a condition can stand in: a body that has `r` say what the
/// condition `B` was. No loop runs more than twice.
const PLACES: [(&str, &str); 17] = [
    ("local", "let b: bool = B; r = b ? 1 : 0;"),
    ("store", "let b: bool = zero > 3; b = B; r = b ? 1 : 0;"),
    ("element", "let bs: bool[2] = [false, false]; bs[z[0] - 4] = B; r = bs[0] ? 1 : 0;"),
    ("choice", "r = (B) ? 1 : 0;"),
    ("sum", "r = 0; r += (B) ? 1 : 0;"),
    ("argument", "r = number(B);"),
    ("field", "let v: Flag = Flag { n: 3, b: B }; r = v.b ? v.n - 2 : 0;"),
    ("list", "let bs: bool[2] = [B, no()]; r = bs[0] ? 1 : 0;"),
    ("text", "println($\"{B}\"); r = R;"),
    ("if", "if (B) { r = 1; } else { r = 0; }"),
    ("while", "r = 0; while (B) { r++; if (r > 0) { break; } }"),
    ("while next", "r = 0; while (r < 1 && (B)) { r++; continue; }"),
    ("for", "r = 0; for (let i: i32 = 0; B; i++) { r++; if (i >= 0) { break; } }"),
    ("for next", "r = 0; for (let i: i32 = 0; i < 1 && (B); i++) { r++; continue; }"),
    ("do", "r = 0; let i: i32 = 0; do { i++; if (i > 1) { r = 1; break; } } while (B);"),
    ("switch", "switch ((B) ? 1 : 0) { case 1: r = 1; break; default: r = 0; break; }"),
    ("return", "r = back(z, zero, far);"),
];

/// No effect of a skipped operand happens, for every effect in every place.
#[test]
fn should_skip_every_effect_in_every_place() {
    let mut failures = Vec::new();
    for (effect, expression) in EFFECTS {
        let mut functions = String::from(
            "struct Flag { n: i32; b: bool; }\n\
             func bad(): i32 { println(\"BAD\"); return 1; }\n\
             func number(b: bool): i32 { return b ? 1 : 0; }\n",
        );
        let (mut calls, mut expected) = (String::new(), String::new());
        for (skip, (condition, value)) in SKIPS.iter().enumerate() {
            let condition = condition.replace('E', expression);
            let result = i32::from(*value);
            for (place, (name, body)) in PLACES.iter().enumerate() {
                // The language has no template inside a template.
                if *name == "text" && condition.contains("$\"") {
                    continue;
                }
                let body = body
                    .replace("back(", &format!("back{skip}("))
                    .replace('B', &condition)
                    .replace("= R;", &format!("= {result};"));
                if *name == "return" {
                    let _ = writeln!(
                        functions,
                        "func back{skip}(z: i32[2], zero: i32, far: i32): i32 {{ return check{skip}(z, zero, far) ? 1 : 0; }}\n\
                         func check{skip}(z: i32[2], zero: i32, far: i32): bool {{\n\
                         let n: i32 = 1; defer {{ if (n != 1) {{ println(\"BAD\"); }} }} return {condition}; }}"
                    );
                }
                let _ = writeln!(
                    functions,
                    "func t{skip}x{place}(zero: i32, far: i32): i32 {{ let z: i32[2] = [4, 5]; let n: i32 = 1; let r: i32 = 9; {body} return r * 10 + n; }}"
                );
                let _ = writeln!(calls, "    println($\"{effect} {name} {skip} {{t{skip}x{place}(0, 5)}}\");");
                if *name == "text" {
                    let _ = writeln!(expected, "{value}");
                }
                let _ = writeln!(expected, "{effect} {name} {skip} {}", result * 10 + 1);
            }
        }
        let output = run(&format!("{functions}func main(): i32 {{\n{calls}    return 0;\n}}\n"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let wrong: Vec<_> = stdout.lines().filter(|line| !expected.lines().any(|wanted| wanted == *line)).collect();
        if stdout != expected || output.status.code() != Some(0) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let shown: String = stderr.lines().take(4).collect::<Vec<_>>().join("\n");
            failures.push(format!("{effect}: {:?}, {} wrong lines:\n{}\n{shown}", output.status, wrong.len(), wrong.join("\n")));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Reads through a computed index, each a number above zero.
const READS: [&str; 15] = [
    "xs[idx()].n",
    "i32(len(xs[idx()].s))",
    "lend(xs[idx()].s)",
    "lendP(xs[idx()])",
    "i32(len(ss[idx()]))",
    "lend(ss[idx()])",
    "see(view(ss[idx()]))",
    "eat(stringOf(ss[idx()]))",
    "xs[k++].n",
    "i32(len(grid[idx()][k++]))",
    "rows[idx()].ps[idx()].n",
    "i32(len(rows[idx()].ps[idx()].s))",
    "(no() ? xs[0] : xs[idx()]).n",
    "lendP(yes() ? xs[idx()] : xs[0])",
    "i32(len(yes() ? ss[idx()] : ss[0]))",
];

/// Conditions that evaluate the read in the place of `E`, and one that does
/// not.
const LOOKS: [&str; 7] = [
    "yes() && E > 0",
    "no() || E > 0",
    "yes() ? E > 0 : no()",
    "(yes() ? E : 1) > 0",
    "(no() ? 1 : E) > 0",
    "E > 0 && yes()",
    "yes() || E > 9",
];

/// Reading a part of an element moves nothing: every element is the same
/// afterwards, for a local array and for one of the caller.
#[test]
fn should_leave_an_element_where_it_is_when_a_part_is_read() {
    let mut functions = String::from(
        "struct Rows { ps: P[2]; }\n\
         func idx(): i32 { return 1; }\n\
         func lend(s: String): i32 { return i32(len(s)); }\n\
         func lendP(p: P): i32 { return p.n; }\n\
         func view(s: String): str { return s; }\n\
         func see(v: str): i32 { return i32(len(v)); }\n\
         func p(k: i32): P { return P { s: stringOf($\"p{k}\"), n: k }; }\n\
         func show(xs: P[2], ss: String[2], grid: String[2][2], rows: Rows[2]): String {\n\
             return stringOf($\"{xs[0].s}{xs[0].n} {xs[1].s}{xs[1].n} {ss[0]} {ss[1]} {grid[1][0]} {grid[1][1]} {rows[1].ps[1].s}{rows[1].ps[1].n}\");\n}\n",
    );
    let (mut calls, mut expected) = (String::new(), String::new());
    for (read, expression) in READS.iter().enumerate() {
        // Reading `ss` by value into a new string prints; keep that apart.
        let prints_it = expression.starts_with("eat(");
        for (look, condition) in LOOKS.iter().enumerate() {
            let condition = condition.replace('E', expression);
            let _ = writeln!(
                functions,
                "func r{read}x{look}(xs: P[2], ss: String[2], grid: String[2][2], rows: Rows[2]): bool {{ let k: i32 = 1; return {condition}; }}\n\
                 func l{read}x{look}(): String {{\n\
                 let xs: P[2] = [p(1), p(2)]; let ss: String[2] = [stringOf(\"s0\"), stringOf(\"s1\")];\n\
                 let grid: String[2][2] = [[stringOf(\"g0\"), stringOf(\"g1\")], [stringOf(\"g2\"), stringOf(\"g3\")]];\n\
                 let rows: Rows[2] = [Rows {{ ps: [p(3), p(4)] }}, Rows {{ ps: [p(5), p(6)] }}];\n\
                 let k: i32 = 1; let hits: i32 = 0;\n\
                 if ({condition}) {{ hits++; }} k = 1;\n\
                 for (let i: i32 = 0; i < 2 && ({condition}); i++) {{ hits++; k = 1; }} k = 1;\n\
                 let b: bool = {condition}; if (b) {{ hits++; }}\n\
                 if (r{read}x{look}(xs, ss, grid, rows)) {{ hits++; }}\n\
                 return stringOf($\"{{hits}} {{show(xs, ss, grid, rows)}}\"); }}"
            );
            let _ = writeln!(calls, "    println($\"{read} {look} {{l{read}x{look}()}}\");");
            if prints_it && look != 6 {
                expected.push_str(&"eat s1\n".repeat(5));
            }
            let _ = writeln!(expected, "{read} {look} 5 p11 p22 s0 s1 g2 g3 p66");
        }
    }
    let output = run(&format!("{functions}func main(): i32 {{\n{calls}    return 0;\n}}\n"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wrong: Vec<_> = stdout.lines().filter(|line| !expected.lines().any(|wanted| wanted == *line)).collect();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(wrong.is_empty(), "{} lines are wrong:\n{}\n{stderr}", wrong.len(), wrong.join("\n"));
    assert_eq!(stdout, expected, "{stderr}");
    assert_eq!(output.status.code(), Some(0), "{stderr}");
}

/// A read through an index in a skipped position reads the element the index
/// names, of an array of the caller and of one a call returned, and leaves the
/// array as it was.
#[test]
fn should_read_the_element_the_index_names() {
    let reads = [
        ("i32(len(names[i]))", 3),
        ("i32(len(ps[i].s))", 4),
        ("ps[i].n", 7),
        ("i32(len(h.a[i]))", 2),
        ("i32(len(mk()[i]))", 5),
        ("i32(len(mkH().a[i]))", 2),
        ("mkP2()[i].n", 7),
        ("i32(len(mkP2()[i].s))", 4),
        ("i32(len(i > 0 ? names[i] : names[0]))", 3),
        ("i32(len(i > 0 ? mk()[i] : mk()[0]))", 5),
        ("i32(len(i > 0 ? mk()[i] : names[i]))", 5),
        ("i32(len(names[id(i)]))", 3),
        ("i32(len(mk()[id(i)]))", 5),
    ];
    let bodies = [
        "return i < 0 ? 0 : E;",
        "return !(i < 0) ? E : 0;",
        "let v: i32 = i < 0 ? 0 : E; return v;",
        "return (i < 0 ? 0 : E) + (i > 5 ? E : 0);",
        "if (i > 0 && E == V) { return V; } return 0;",
        "let b: bool = i < 0 || E != V; return b ? 0 : V;",
        "return id(i < 0 ? 0 : E);",
        "let k: i32 = 0; while (k < 2 && E == V) { k++; } return k == 2 ? V : 0;",
        "for (let k: i32 = 0; k < 2 && E == V; k++) { if (k == 1) { return V; } } return 0;",
        "switch (i < 0 ? 0 : E) { case 0: return 0; default: break; } return i < 0 ? 0 : E;",
    ];
    let mut functions = String::from(
        "struct Held { a: String[2]; n: i32; }\n\
         func id(i: i32): i32 { return i; }\n\
         func mk(): String[2] { return [stringOf(\"m\"), stringOf(\"m1234\")]; }\n\
         func mkH(): Held { return Held { a: [stringOf(\"\"), stringOf(\"h1\")], n: 1 }; }\n\
         func mkP2(): P[2] { return [P { s: stringOf(\"p\"), n: 6 }, P { s: stringOf(\"p123\"), n: 7 }]; }\n",
    );
    let (mut calls, mut expected) = (String::new(), String::new());
    for (read, (expression, value)) in reads.iter().enumerate() {
        for (body, text) in bodies.iter().enumerate() {
            let text = text.replace('E', expression).replace('V', &value.to_string());
            let _ = writeln!(functions, "func f{read}x{body}(names: String[2], ps: P[2], h: Held, i: i32): i32 {{ {text} }}");
            let _ = writeln!(
                calls,
                "    println($\"{read} {body} {{f{read}x{body}(names, ps, h, 1)}} {{names[0]}} {{names[1]}} {{ps[0].s}} {{ps[1].s}}{{ps[1].n}} {{h.a[0]}} {{h.a[1]}}\");"
            );
            let _ = writeln!(expected, "{read} {body} {value} n0 n12 q0 q1237 h0 h1");
        }
    }
    let program = format!(
        "{functions}func main(): i32 {{\n    let names: String[2] = [stringOf(\"n0\"), stringOf(\"n12\")];\n\
         let ps: P[2] = [P {{ s: stringOf(\"q0\"), n: 6 }}, P {{ s: stringOf(\"q123\"), n: 7 }}];\n\
         let h: Held = Held {{ a: [stringOf(\"h0\"), stringOf(\"h1\")], n: 1 }};\n{calls}    return 0;\n}}\n"
    );
    let output = run(&program);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wrong: Vec<_> = stdout.lines().filter(|line| !expected.lines().any(|wanted| wanted == *line)).collect();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(wrong.is_empty(), "{} lines are wrong:\n{}\n{stderr}", wrong.len(), wrong.join("\n"));
    assert_eq!(stdout, expected, "{stderr}");
    assert_eq!(output.status.code(), Some(0), "{stderr}");
}
