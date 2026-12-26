//! Specification tests for operand order and ownership at the edges.
//!
//! `operand_order_spec_test.rs` pins the plain forms. These programs combine
//! them: a check of a loop condition runs where its operand stands (chapter 4),
//! a part of a chosen value is read, lent and moved like the same part of a
//! variable (chapter 3), a kept view never outlives its owner, and a value that
//! reads its own target is computed before the target is released.
//!
//! Each program is built for the host with the strict flags, AddressSanitizer
//! and UndefinedBehaviorSanitizer, and run with leak detection.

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
        let path = std::env::temp_dir().join(format!("clc-order-edges-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The declarations every program starts with. `up` and `turn` change the
/// module's array and flag, so a read that runs too late shows another value.
const PRELUDE: &str = r#"module m;
import { println } from std.io;
import { slice } from std.mem;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
struct A { a: String[2]; m: i32; }
struct N { v: i32[2]; n: i32; }
struct V { v: str[2]; n: i32; }
struct T { a: String[1]; n: i32; }
let g: i32[2] = [1, 2];
let flag: bool = true;
volatile let vt: i32[2] = [5, 6];
func yes(): bool { return true; }
func no(): bool { return false; }
func reset(): void { g = [1, 2]; flag = true; }
func up(): i32 { g[0] = g[0] + 10; return g[0]; }
func turn(): i32 { flag = !flag; return 5; }
func ni(k: i32): i32 { println($"i{k}"); return k; }
func ns(k: i32): String { println($"s{k}"); return stringOf($"t{k}"); }
func mkP(k: i32): P { println($"P{k}"); return P { s: stringOf($"p{k}"), n: k }; }
func mkS(k: i32): String[2] { println($"S{k}"); return [stringOf($"a{k}"), stringOf($"b{k}")]; }
func mkA(k: i32): A { return A { a: mkS(k), m: k }; }
func mkN(k: i32): i32[2] { println($"N{k}"); return [k, k + 1]; }
func mkT(k: i32): T { return T { a: [ns(k)], n: k }; }
func rows(k: i32): String[2][2] { return [mkS(k), mkS(k + 1)]; }
func lend(s: String): i32 { println($"lend {s}"); return i32(len(s)); }
func lendP(p: P): i32 { println($"lendP {p.s} {p.n}"); return p.n; }
func view(s: String): str { return s; }
func eat(take s: String): void { println($"eat {s}"); }
func same(take s: String): String { println($"same {s}"); return s; }
func change(borrow p: P): void { p.s = stringOf("changed"); }
func two(borrow x: P, borrow y: P): void { }
func total(a: i32[]): i32 { let n: i32 = 0; for (borrow x in a) { n = n + x; } return n; }
func join(a: String[]): void { for (borrow x in a) { println($"- {x}"); } }
"#;

/// The body that calls `f` with both conditions.
const BOTH: &str = "func main(): i32 { f(yes()); println(\"--\"); f(no()); return 0; }\n";

/// Compiles `PRELUDE` with `body` in `scratch`.
fn compile(scratch: &ScratchDir, body: &str) -> Output {
    std::fs::write(scratch.0.join("main.clo"), format!("{PRELUDE}{body}")).expect("write the program");
    Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o", "out.c", "main.clo"])
        .current_dir(&scratch.0)
        .output()
        .expect("run the compiler")
}

/// Builds `PRELUDE` with `body` and runs it.
fn run(body: &str) -> Output {
    let scratch = ScratchDir::new();
    let compiled = compile(&scratch, body);
    assert_eq!(compiled.status.code(), Some(0), "{body}\n{}", String::from_utf8_lossy(&compiled.stderr));
    let built = Command::new("cc")
        .args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-fsanitize=address,undefined"])
        .args(["-fno-sanitize-recover=all", "-no-pie", "-o", "program", "out.c"])
        .current_dir(&scratch.0)
        .output()
        .expect("run the C compiler");
    assert_eq!(built.status.code(), Some(0), "{body}\n{}", String::from_utf8_lossy(&built.stderr));
    // A loop that never ends is a wrong value too, so the run is bounded.
    Command::new("timeout")
        .arg("20")
        .arg(scratch.0.join("program"))
        .env("ASAN_OPTIONS", "detect_leaks=1:symbolize=0:detect_stack_use_after_return=1")
        .output()
        .expect("run the program")
}

/// The first lines of the output, joined with `|`.
fn shown(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).lines().take(200).collect::<Vec<_>>().join("|")
}

/// Runs a program that ends normally and checks its lines.
fn prints(body: &str, expected: &str) {
    let output = run(body);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(shown(&output), expected, "standard output of\n{body}\n{stderr}");
    assert_eq!(output.status.code(), Some(0), "exit status of\n{body}\n{stderr}");
}

/// Runs `f` with both conditions and checks the lines of each call.
fn both(function: &str, when_true: &str, when_false: &str) {
    prints(&format!("{function}\n{BOTH}"), &format!("{when_true}|--|{when_false}"));
}

/// Runs a program that a runtime check stops, and checks what it printed
/// before that.
fn stops(body: &str, code: &str, expected: &str) {
    let output = run(body);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(&format!("error {code}")), "the check reports {code} in\n{body}\n{stderr}");
    assert_eq!(shown(&output), expected, "standard output of\n{body}\n{stderr}");
}

/// The compiler refuses a program with exactly this code and writes no C.
fn refused(body: &str, code: &str) {
    let scratch = ScratchDir::new();
    let output = compile(&scratch, body);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{body}\n{stderr}");
    let codes: Vec<&str> = stderr.lines().filter_map(|line| line.strip_prefix("error ")).map(|line| &line[..6]).collect();
    assert!(!codes.is_empty() && codes.iter().all(|found| *found == code), "only {code} is reported for\n{body}\n{stderr}");
    assert!(!scratch.0.join("out.c").exists(), "no C is written");
}

/// A check of an operand of a loop condition runs after the operands before
/// it and before the ones after it, in each kind of loop.
#[test]
fn should_check_an_operand_of_a_loop_condition_where_it_stands() {
    let array = "let a: i32[3] = [1, 2, 3];";
    stops(
        &format!("func main(): i32 {{ {array} let i: i32 = ni(50); while (ni(1) + a[i] + i32(len(ns(2))) > 100) {{ }} return 0; }}\n"),
        "E11211",
        "i50|i1",
    );
    stops(
        &format!("func main(): i32 {{ {array} let i: i32 = ni(50); while (a[i] + i32(len(ns(2))) > 100) {{ }} return 0; }}\n"),
        "E11211",
        "i50",
    );
    stops(
        "func main(): i32 { let d: i32 = ni(0); while (ni(1) + 10 / d + i32(len(ns(2))) > 100) { } return 0; }\n",
        "E11210",
        "i0|i1",
    );
    stops(
        "func f(d: f64): void { while (ni(1) + i32(d) + i32(len(ns(2))) > 100) { } }\nfunc main(): i32 { f(1.0e20); return 0; }\n",
        "E11212",
        "i1",
    );
    stops(
        "func f(s: str, i: i32): void { do { println(\"round\"); } while (ni(1) + i32(s[i]) + i32(len(ns(2))) > 1000); }\nfunc main(): i32 { f(\"ab\", 7); return 0; }\n",
        "E11211",
        "round|i1",
    );
    stops(
        &format!("func f(i: i32): void {{ {array} for (let k: i32 = 0; ni(1) + a[i] + i32(len(ns(2))) > 100; k++) {{ }} println(\"end\"); }}\nfunc main(): i32 {{ f(1); f(3); return 0; }}\n"),
        "E11211",
        "i1|s2|end|i1",
    );
    // A guard before the check keeps it from running.
    prints(
        &format!("func main(): i32 {{ {array} let k: i32 = 0; while (k < 3 && a[k] + i32(len(ns(k))) < 9) {{ k++; }} println($\"{{k}}\"); return 0; }}\n"),
        "s0|s1|s2|3",
    );
}

/// A later operand that a check can end is like one with an effect: what
/// stands before it is done by then.
#[test]
fn should_finish_an_operand_before_a_later_check_stops() {
    stops(
        "func say(k: i32): static str { println($\"say {k}\"); return \"x\"; }\nfunc main(): i32 { let z: i32[2] = [4, 5]; let i: i32 = ni(5); let m: V = V { v: [say(1), say(2)], n: z[i] }; return m.n; }\n",
        "E11211",
        "i5|say 1|say 2",
    );
    stops(
        "func f(c: bool, d: i32): i32 { let n: N = N { v: c ? mkN(1) : mkN(2), n: 10 / d }; return n.n; }\nfunc main(): i32 { return f(no(), ni(0)); }\n",
        "E11210",
        "i0|N2",
    );
}

/// A check in an element of a new array runs wherever the array stands: after
/// the element before it, and before the array is used.
#[test]
fn should_check_the_elements_of_a_new_array_in_every_position() {
    let positions = [
        "total(slice([ni(1), @], 0, 2));",
        "total(slice(c ? [ni(1), @] : [2, 3], 0, 2));",
        "total(slice((c ? N { v: [ni(1), @], n: 1 } : N { v: z, n: 2 }).v, 0, 2));",
        "total(slice((c ? [[ni(1), @], [1, 2]] : [z, z])[0], 0, 2));",
        "if (c && total(slice([ni(1), @], 0, 2)) > 0) { }",
        "if (c && total(slice(c ? [ni(1), @] : z, 0, 2)) > 0) { }",
        "while (total(slice([ni(1), @], 0, 2)) > 90) { }",
        "while (total(slice(c ? [ni(1), @] : z, 0, 2)) > 90) { }",
        "add(c ? [ni(1), @] : [2, 3]);",
        "while (add(c ? [ni(1), @] : z) > 90) { }",
        "let q: i32[2] = c ? [ni(1), @] : [2, 3]; add(q);",
        "z = c ? [ni(1), @] : [2, 3];",
        "let q: N = N { v: c ? [ni(1), @] : [2, 3], n: 1 }; add(q.v);",
        "let q: N = N { v: c ? [ni(1), @] : z, n: ni(2) }; add(q.v);",
        "let q: i32 = (c ? [ni(1), @] : [2, 3])[1]; add([q, q]);",
        "let q: i32 = i32(len(c ? [ni(1), @] : [2, 3])); add([q, q]);",
        "c ? [ni(1), @] : [2, 3];",
        "N { v: c ? [ni(1), @] : z, n: ni(2) };",
    ];
    std::thread::scope(|scope| {
        for (operand, code) in [("z[i]", "E11211"), ("one(10 / (i - 3))", "E11210"), ("total(slice(z, usize(i), 2))", "E11211")] {
            scope.spawn(move || {
                for position in positions {
                    let statement = position.replace('@', operand);
                    stops(
                        &format!("func one(k: i32): i32 {{ return k; }}\nfunc add(v: i32[2]): i32 {{ println(\"used\"); return v[0] + v[1]; }}\nfunc f(c: bool, i: i32): void {{ let z: i32[2] = [7, 8]; {statement} println(\"end\"); }}\nfunc main(): i32 {{ f(yes(), 3); return 0; }}\n"),
                        code,
                        "i1",
                    );
                }
            });
        }
    });
}

/// What a call in a loop condition makes is released in every round.
#[test]
fn should_release_what_a_loop_condition_makes_in_every_round() {
    for (condition, round) in [
        ("ni(k) + lend(mkA(k).a[0]) < 5", ["i0|S0|lend a0", "i1|S1|lend a1", "i2|S2|lend a2", "i3|S3|lend a3"]),
        ("lend(mkA(k).a[0]) + ni(k) < 5", ["S0|lend a0|i0", "S1|lend a1|i1", "S2|lend a2|i2", "S3|lend a3|i3"]),
        ("lend(mkA(k).a[1]) + lend(mkP(k).s) + k < 7", ["S0|lend b0|P0|lend p0", "S1|lend b1|P1|lend p1", "S2|lend b2|P2|lend p2", "S3|lend b3|P3|lend p3"]),
    ] {
        let expected = format!("{}|3", round.join("|"));
        prints(&format!("func main(): i32 {{ let k: i32 = 0; while ({condition}) {{ k++; }} println($\"{{k}}\"); return 0; }}\n"), &expected);
        prints(&format!("func main(): i32 {{ let k: i32 = 0; for (; {condition}; k++) {{ }} println($\"{{k}}\"); return 0; }}\n"), &expected);
    }
}

/// An element of an array field of a chosen variable is read where it is.
#[test]
fn should_lend_an_element_of_an_array_field_of_a_chosen_variable() {
    both(
        "func f(c: bool): void { let q: A = mkA(1); let n: i32 = lend((c ? mkA(2) : q).a[ni(1)]); println($\"{n} {q.a[0]} {q.a[1]}\"); }",
        "S1|S2|i1|lend b2|2 a1 b1",
        "S1|i1|lend b1|2 a1 b1",
    );
    // The caller of a lent parameter keeps its strings.
    prints(
        "func f(c: bool, q: A, s: String): i32 { if (lend((c ? q : mkA(2)).a[i32(len(s)) - 1]) > 100) { return 1; } return lend((c ? mkA(3) : q).a[ni(0)]); }\nfunc main(): i32 { let q: A = mkA(1); println($\"{f(yes(), q, ns(1)) + f(no(), q, ns(2))}\"); println($\"{q.a[0]} {q.a[1]}\"); return 0; }\n",
        "S1|s1|lend b1|S3|i0|lend a3|s2|S2|lend b2|i0|lend a1|4|a1 b1",
    );
    prints(
        "func h<T>(c: bool, take a: T[2], take b: T[2], z: i32): i32 { let n: i32 = one<T>((c ? a : b)[ni(z)]); return n + one<T>(a[0]) + one<T>(b[0]); }\nfunc one<T>(v: T): i32 { return 1; }\nfunc main(): i32 { println($\"{h<String>(yes(), mkS(1), mkS(2), 1)} {h<i32>(no(), [1, 2], [3, 4], 0)}\"); return 0; }\n",
        "S1|S2|i1|i0|3 3",
    );
    // Lending an element of a chosen array to a writer borrows every arm.
    for lent in [
        "let a: P[1] = [mkP(1)]; let b: P[1] = [mkP(2)]; let v: str = view(b[0].s); change(borrow (yes() ? a : b)[0]); println(v);",
        "let a: P[1] = [mkP(1)]; let b: P[1] = [mkP(2)]; let v: str = view(a[0].s); change(borrow (yes() ? a : b)[0]); println(v);",
        "let a: P = mkP(1); let b: P = mkP(2); let v: str = view(b.s); change(borrow (yes() ? a : b)); println(v);",
        "let a: P[1] = [mkP(1)]; let b: P[1] = [mkP(2)]; two(borrow a[0], borrow (yes() ? a : b)[0]);",
    ] {
        refused(&format!("func main(): i32 {{ {lent} return 0; }}\n"), "E10032");
    }
    prints(
        "func main(): i32 { let a: P[1] = [mkP(1)]; let b: P[1] = [mkP(2)]; let v: str = view(a[0].s); println(v); change(borrow (no() ? a : b)[0]); println($\"{a[0].s} {b[0].s}\"); return 0; }\n",
        "P1|P2|p1|p1 changed",
    );
}

/// A row that a condition chose moves into an array literal once, and what
/// held it counts as moved from.
#[test]
fn should_move_a_chosen_row_into_an_array() {
    both(
        "func f(c: bool): void { let m: String[2][2] = rows(1); let w: String[2][2] = rows(3); let l: String[1][2] = [(c ? m : w)[ni(1)]]; println(l[0][0]); }",
        "S1|S2|S3|S4|i1|a2",
        "S1|S2|S3|S4|i1|a4",
    );
    both(
        "func f(c: bool): void { let m: String[2][2] = rows(1); let l: String[2][2] = [(c ? m : rows(3))[1], mkS(ni(7))]; println($\"{l[0][0]} {l[1][0]}\"); }",
        "S1|S2|i7|S7|a2 a7",
        "S1|S2|S3|S4|i7|S7|a4 a7",
    );
    both(
        "func f(c: bool): void { let q: A = mkA(1); let l: String[1][2] = [(c ? q : mkA(3)).a]; println($\"{l[0][0]} {q.m}\"); q.a = mkS(7); println(q.a[0]); }",
        "S1|a1 1|S7|a7",
        "S1|S3|a3 1|S7|a7",
    );
    both(
        "func f(c: bool): void { let r: String[2][2] = rows(1); let l: String[1][2] = [c ? r[0] : r[1]]; r = rows(5); println($\"{l[0][0]} {r[0][0]} {r[1][0]}\"); }",
        "S1|S2|S5|S6|a1 a5 a6",
        "S1|S2|S5|S6|a2 a5 a6",
    );
    let after = |read: &str| format!("func f(c: bool): void {{ let r: String[2][2] = rows(1); let q: A = mkA(1); {read} }}\n{BOTH}");
    refused(&after("let l: String[1][2] = [c ? r[0] : r[1]]; println(r[1][0]);"), "E10025");
    refused(&after("let k: i32 = 0; while (k < 2) { let l: String[1][2] = [c ? r[0] : mkS(5)]; k++; }"), "E10025");
    refused(&after("let l: String[1][2] = [(c ? q : mkA(3)).a]; println(q.a[0]);"), "E10020");
    refused(&after("let l: String[1][2] = [c ? q.a : mkS(3)]; println(q.a[0]);"), "E10020");
    // A lent parameter keeps its rows.
    for row in ["c ? r[0] : r[1]", "(c ? r : rows(5))[0]"] {
        refused(
            &format!("func f(c: bool, r: String[2][2]): void {{ let l: String[1][2] = [{row}]; println(l[0][0]); }}\nfunc main(): i32 {{ f(yes(), rows(1)); return 0; }}\n"),
            "E10034",
        );
    }
}

/// A field that is left of a partly moved variable stays usable when a
/// condition chooses the variable.
#[test]
fn should_use_what_is_left_of_a_partly_moved_variable() {
    both(
        "func f(c: bool): void { let p: P = mkP(1); let q: P = mkP(2); eat(take p.s); println($\"{(c ? p : q).n}\"); println($\"{(c ? p : mkP(3)).n}\"); while ((c ? p : q).n > 9) { } }",
        "P1|P2|eat p1|1|1",
        "P1|P2|eat p1|2|P3|3",
    );
    both(
        "struct B { p: P; a: String[2]; }\nfunc mkB(k: i32): B { return B { p: mkP(k), a: mkS(k) }; }\nfunc drain(take a: String[2]): void { println($\"drain {a[0]}\"); }\nfunc f(c: bool): void { let q: B = mkB(2); let r: B = mkB(1); drain(take q.a); lendP((c ? q : r).p); lend((c ? q : r).p.s); }",
        "P2|S2|P1|S1|drain a2|lendP p2 2|lend p2",
        "P2|S2|P1|S1|drain a2|lendP p1 1|lend p1",
    );
    refused(
        &format!("func f(c: bool): void {{ let p: P = mkP(1); let q: P = mkP(2); eat(take p.s); lend((c ? p : q).s); }}\n{BOTH}"),
        "E10020",
    );
}

/// `slice` of a chosen array points into the array the condition chose; the
/// source runs before the bounds and keeps its elements.
#[test]
fn should_slice_the_array_a_condition_chose() {
    both(
        "func f(c: bool): void { let a: String[2] = mkS(1); join(slice(c ? a : mkS(2), usize(ni(1)), 2)); println($\"{a[0]} {a[1]}\"); }",
        "S1|i1|- b1|a1 b1",
        "S1|S2|i1|- b2|a1 b1",
    );
    both(
        "func f(c: bool): void { let q: A = mkA(1); join(slice((c ? q : mkA(2)).a, usize(ni(0)), 1)); println(q.a[0]); }",
        "S1|i0|- a1|a1",
        "S1|S2|i0|- a2|a1",
    );
    both(
        "func f(c: bool): void { println($\"{total(slice(c ? mkN(1) : mkN(5), usize(ni(1)), 2))}\"); println($\"{total(slice(c ? [1, 2] : [3, 4], 0, 2))}\"); }",
        "N1|i1|2|3",
        "N5|i1|6|7",
    );
    prints(
        "func main(): i32 { join(slice([ns(1), ns(2)], usize(ni(1)), 2)); println($\"{total(slice([ni(3), g[0]], 0, 2))}\"); let k: i32 = 0; while (k < 2 && len(slice([ns(k), ns(9)], 0, usize(ni(2)))) == 2) { k++; } if (yes() && total(slice([up(), up()], 0, 2)) == 32) { println(\"sum\"); } return 0; }\n",
        "s1|s2|i1|- t2|i3|4|s0|s9|i2|s1|s9|i2|sum",
    );
    // A write through the view reaches the array that was chosen.
    both(
        "func set(borrow v: i32[]): void { v[0] = 9; }\nfunc clear(borrow v: String[]): void { v[0] = stringOf(\"new\"); }\nfunc f(c: bool): void { let r: N[2] = [N { v: [1, 2], n: 0 }, N { v: [3, 4], n: 0 }]; let o: N = N { v: [5, 6], n: 0 }; set(borrow slice((c ? r[ni(1)] : o).v, usize(ni(0)), 2)); println($\"{r[1].v[0]} {o.v[0]}\"); let m: String[2][2] = rows(1); let w: String[2][2] = rows(3); clear(borrow slice((c ? m : w)[ni(1)], 0, 2)); println($\"{m[1][0]} {w[1][0]}\"); }",
        "i1|i0|9 5|S1|S2|S3|S4|i1|new a4",
        "i0|3 9|S1|S2|S3|S4|i1|a2 new",
    );
    // An operand that may be skipped makes and releases its array on its path.
    both(
        "func f(c: bool): void { let a: String[2] = mkS(1); let k: i32 = 0; if (yes() && len(slice(c ? a : mkS(2), usize(ni(0)), 2)) > 0) { println(\"taken\"); } while (k < 2 && len(slice(c ? a : mkS(3), 0, usize(ni(1)))) > 0) { k++; } println(a[0]); }",
        "S1|i0|taken|i1|i1|a1",
        "S1|S2|i0|taken|S3|i1|S3|i1|a1",
    );
    both(
        "func f(c: bool): void { let a: String[2] = mkS(1); let b: String[2] = mkS(2); let v: String[] = slice(c ? a : b, 0, 2); println(\"kept\"); println(v[1]); println($\"{a[0]} {b[0]}\"); }",
        "S1|S2|kept|b1|a1 a2",
        "S1|S2|kept|b2|a1 a2",
    );
    refused(&format!("func f(c: bool): void {{ let a: String[2] = mkS(1); let v: String[] = slice(c ? a : mkS(2), 0, 2); println(v[0]); }}\n{BOTH}"), "E10030");
}

/// A kept view that a call takes of a part of a new value has no owner that
/// lives long enough, whatever literal or choice it stands in.
#[test]
fn should_refuse_a_kept_view_of_a_part_of_a_new_value() {
    for kept in [
        "let v: str = view(mkP(1).s); println(v);",
        "let v: str = view((yes() ? p : mkP(2)).s); println(v);",
        "let v: str[1] = [view((yes() ? p : mkP(2)).s)]; println(v[0]);",
        "let v: str[2] = [view(mkP(1).s), view(p.s)]; println(v[0]);",
        "let v: str[2] = [view(mkP(1).s), view(ns(2))]; println(v[0]);",
        "let v: V = V { v: [view(mkP(1).s), \"x\"], n: ni(2) }; println(v.v[0]);",
        "let v: str = \"x\"; v = view((yes() ? p : mkP(2)).s); println(v);",
    ] {
        refused(&format!("func main(): i32 {{ let p: P = mkP(9); {kept} return 0; }}\n"), "E10030");
    }
}

/// An arm that makes the owner of a view keeps it for as long as the view.
#[test]
fn should_keep_what_a_chosen_arm_makes_for_a_view() {
    both(
        "func f(c: bool): void { let v: str[2] = [c ? view(mkP(1).s) : \"k\", c ? \"l\" : view(mkS(2)[0])]; println($\"{v[0]} {v[1]}\"); }",
        "P1|p1 l",
        "S2|k a2",
    );
    both(
        "func f(c: bool): void { let p: P = mkP(9); let v: str[2][2] = [c ? [\"lit\", view(mkS(2)[1])] : [\"a\", view(p.s)], [\"c\", \"d\"]]; println($\"{v[0][0]} {v[0][1]} {v[1][1]}\"); }",
        "P9|S2|lit b2 d",
        "P9|a p9 d",
    );
    both(
        "func f(c: bool): void { let v: V = V { v: c ? [\"lit\", view(mkP(2).s)] : [\"a\", \"b\"], n: ni(4) }; println($\"{v.v[1]} {v.n}\"); }",
        "P2|i4|p2 4",
        "i4|b 4",
    );
    both(
        "func f(c: bool): void { let p: P = mkP(1); let v: str = (c ? p : mkP(2)).s; println(\"kept\"); println($\"{v} {p.s}\"); }",
        "P1|kept|p1 p1",
        "P1|P2|kept|p2 p1",
    );
    // What the owner's call took is released once, by the call.
    both(
        "func f(c: bool): void { let s: String = ns(1); let v: str = c ? view(same(ns(5))) : view(same(take s)); println(v); }",
        "s1|s5|same t5|t5",
        "s1|same t1|t1",
    );
    both(
        "func f(c: bool): void { let v: V = V { v: c ? [view(ns(4)), view(same(ns(5)))] : [\"m\", \"n\"], n: ni(1) }; println($\"{v.v[0]} {v.v[1]}\"); V { v: c ? [view(ns(6)), view(same(ns(7)))] : [\"m\", \"n\"], n: 1 }; }",
        "s4|s5|same t5|i1|t4 t5|s6|s7|same t7",
        "i1|m n",
    );
    // The view is stored in a block and read after it.
    both(
        "func f(c: bool): void { let v: str = \"x\"; if (yes()) { v = c ? view(mkP(1).s) : \"k\"; } println(v); { v = c ? \"l\" : view(ns(2)); } println(v); }",
        "P1|p1|l",
        "k|s2|t2",
    );
    both(
        "func f(c: bool): void { let v: str = \"x\"; let a: V = V { v: [\"x\", \"y\"], n: 0 }; switch (c ? 1 : 2) { case 1: v = c ? view(ns(1)) : \"k\"; break; default: v = c ? \"l\" : view(mkS(2)[1]); } if (yes()) { a.v[1] = c ? view(mkP(7).s) : \"q\"; } println($\"{v} {a.v[1]}\"); }",
        "s1|P7|t1 p7",
        "S2|b2 q",
    );
    // A loop and a deferred block release their owners each time they run.
    for block in [
        "let k: i32 = 0; while (k < 2) { v = c ? \"l\" : view(mkP(2).s); k++; }",
        "if (yes()) { defer { v = c ? view(mkP(7).s) : \"q\"; } println(\"b\"); }",
        "if (yes()) { defer { v = view(ns(3)); } println(\"b\"); }",
    ] {
        refused(&format!("func f(c: bool): void {{ let v: str = \"x\"; {block} println(v); }}\n{BOTH}"), "E10030");
    }
}

/// A literal that reads the variable it is stored into reads the old value.
#[test]
fn should_compute_a_literal_before_its_target_is_released() {
    for (store, expected) in [
        ("p = T { a: [ns(22)], n: i32(len(p.a[0])) };", "s1|s22|t22 2"),
        ("p = T { a: [ns(22)], n: i32(len(p.a[i])) };", "s1|s22|t22 2"),
        ("p = T { a: [stringOf(p.a[0])], n: i32(len(p.a[0])) + 1 };", "s1|t1 3"),
        ("p = T { a: [ns(22)], n: i32(len((yes() ? p : mkT(4)).a[i])) };", "s1|s22|t22 2"),
        ("p = yes() ? T { a: [ns(22)], n: i32(len(p.a[i])) } : mkT(3);", "s1|s22|t22 2"),
        ("p = T { a: [ns(22)], n: len(p.a[i]) > 1 ? 7 : 8 };", "s1|s22|t22 7"),
    ] {
        prints(
            &format!("func f(i: i32): void {{ let p: T = mkT(1); {store} println($\"{{p.a[0]}} {{p.n}}\"); }}\nfunc main(): i32 {{ f(0); return 0; }}\n"),
            expected,
        );
    }
    prints(
        "struct W { a: String[1]; n: i32[2]; }\nfunc main(): i32 { let p: W = W { a: [ns(1)], n: [0, 0] }; p = W { a: [ns(333)], n: [i32(len(p.a[0])), i32(len(p.a[0])) + 1] }; println($\"{p.a[0]} {p.n[0]} {p.n[1]}\"); return 0; }\n",
        "s1|s333|t333 2 3",
    );
}

/// An array that a literal reads keeps its elements while a later operand
/// changes them, also in a literal that may be skipped, returned or tested by
/// a loop.
#[test]
fn should_read_an_array_of_a_literal_before_a_later_change() {
    prints(
        "func f(c: bool): i32 { return c ? [g, [up(), 5]][0][0] : 7; }\nfunc h(c: bool): i32[2][2] { return c ? [g, [up(), 5]] : [[0, 0], g]; }\nfunc k(c: bool): N { return c ? N { v: g, n: up() } : N { v: [0, 0], n: 0 }; }\nfunc main(): i32 { println($\"{f(yes())}\"); let a: i32[2][2] = h(yes()); println($\"{a[0][0]} {a[1][0]}\"); let n: N = k(yes()); println($\"{n.v[0]} {n.n}\"); if (yes() && [g, [up(), 5]][0][0] == 31) { println(\"old\"); } return 0; }\n",
        "1|11 21|21 31|old",
    );
    prints(
        "func main(): i32 { let k: i32 = 0; while ([g, [up(), 5]][0][0] < 20) { k++; } println($\"{k} {g[0]}\"); reset(); do { k++; } while (N { v: g, n: up() }.v[0] < 20); println($\"{k} {g[0]}\"); return 0; }\n",
        "2 31|5 31",
    );
    // A choice between arrays reads its condition and its arm there too.
    for literal in ["N { v: flag ? g : [3, 4], n: more() }.v[0]", "N { v: ni(1) > 0 ? g : [3, 4], n: more() }.v[0]", "[flag ? g : [3, 4], [more(), 0]][0][0]"] {
        let printed = if literal.contains("ni(1)") { "i1|1|i1|i1|1 1" } else { "1|1 1" };
        prints(
            &format!("func more(): i32 {{ flag = false; return up(); }}\nfunc f(c: bool): i32 {{ return c ? {literal} : 0; }}\nfunc main(): i32 {{ println($\"{{f(yes())}}\"); reset(); let k: i32 = 0; while (k < 3 && {literal} == 1) {{ k++; }} println($\"{{k}} {{k}}\"); return 0; }}\n"),
            printed,
        );
    }
    // An array that is a part of a new value runs where it stands.
    prints(
        "func mk(k: i32): N { println($\"N{k}\"); return N { v: [k, 1], n: k }; }\nfunc main(): i32 { let k: i32 = 0; let q: N = N { v: mk(k).v, n: ++k }; println($\"{q.v[0]} {q.n}\"); let z: i32[2][2] = [mk(k).v, [k++, 0]]; println($\"{z[0][0]} {z[1][0]} {k}\"); let w: V = V { v: [\"a\", \"b\"], n: 1 }; let y: V = V { v: (yes() ? w : w).v, n: ni(3) }; println(y.v[0]); return 0; }\n",
        "N0|0 1|N1|1 1 2|i3|a",
    );
}

/// The condition of a chosen operand is read once, before a later operand
/// changes it.
#[test]
fn should_read_the_condition_of_a_choice_before_a_later_change() {
    prints(
        "func both(s: String, n: i32): void { println($\"{s} {n}\"); }\nfunc nums(v: i32[2], n: i32): void { println($\"{v[0]} {n}\"); }\nfunc text(s: str, n: i32): void { println($\"{s} {n}\"); }\nfunc main(): i32 { let a: String = ns(1); let b: String = ns(2); both(flag ? a : b, turn()); both(flag ? a : b, turn()); let x: i32[2] = [1, 1]; let y: i32[2] = [2, 2]; nums(flag ? x : y, turn()); nums(flag ? x : y, turn()); text(flag ? a : b, turn()); let v: V = V { v: [flag ? a : b, \"x\"], n: turn() }; println(v.v[0]); let p: P = P { s: ns(3), n: 1 }; let q: P = P { s: ns(4), n: 2 }; both((flag ? p : q).s, turn()); both((flag ? p : q).s, turn()); return 0; }\n",
        "s1|s2|t1 5|t2 5|1 5|2 5|t1 5|t2|s3|s4|t3 5|t4 5",
    );
    // The index of an arm belongs to the choice, the index of the element
    // comes after it.
    prints(
        "func f(c: bool, i: i32): void { let k: i32 = i; let r: String[2][2] = rows(1); let b: String[2] = mkS(5); let n: i32 = lend((c ? r[k] : b)[k++]); println($\"{n} {k}\"); }\nfunc main(): i32 { f(yes(), 0); f(yes(), 1); f(no(), 1); return 0; }\n",
        "S1|S2|S5|lend a1|2 1|S1|S2|S5|lend b2|2 2|S1|S2|S5|lend b5|2 2",
    );
    // A condition that is itself a choice selects the arm in every round.
    prints(
        "func f(c: bool, x: i32): void { let a: String[2] = mkS(1); let k: i32 = 0; do { k++; a[ni(1)] = (x > 0 ? c : x > 1) ? mkP(4).s : $\"[{x}]\"; } while (k < 2); println(a[1]); }\nfunc main(): i32 { f(yes(), 1); f(no(), 1); f(yes(), 0); return 0; }\n",
        "S1|i1|P4|i1|P4|p4|S1|i1|i1|[1]|S1|i1|i1|[0]",
    );
    // A view of an element keeps the element that its index named.
    prints(
        "func main(): i32 { let a: String[2] = mkS(1); let k: i32 = 0; let v: str[2] = [a[k], a[++k]]; println($\"{v[0]} {v[1]}\"); let w: str[2] = [view(a[k]), view(a[--k])]; println($\"{w[0]} {w[1]}\"); return 0; }\n",
        "S1|a1 b1|b1 a1",
    );
}

/// An arm may be an array in `volatile` storage, wherever the choice is
/// stored.
#[test]
fn should_copy_a_chosen_volatile_array() {
    both(
        "func pick(c: bool): i32[2] { let z: i32[2] = [1, 2]; return c ? vt : z; }\nfunc f(c: bool): void { let z: i32[2] = [1, 2]; let r: i32[2] = c ? vt : z; println($\"{r[0]} {r[1]}\"); r = c ? z : vt; println($\"{r[0]} {r[1]}\"); let n: N = N { v: c ? z : vt, n: ni(1) }; n.v = c ? vt : z; let m: i32[2][2] = [c ? vt : mkN(8), z]; println($\"{n.v[1]} {m[0][1]} {pick(c)[0]} {(c ? vt : z)[ni(1)]}\"); }",
        "5 6|1 2|i1|i1|6 6 5 6",
        "1 2|5 6|i1|N8|i1|2 9 1 2",
    );
}
