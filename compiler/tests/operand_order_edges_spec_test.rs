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
import { slice, Box, boxNew } from std.mem;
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

/// An array that a condition chose moves into an array literal once, and what
/// held it counts as moved from.
#[test]
fn should_move_a_chosen_array_into_an_array() {
    both(
        "func f(c: bool): void { let m: String[2] = mkS(1); let w: String[2] = mkS(3); let l: String[2][2] = [c ? m : w, mkS(ni(7))]; println($\"{l[0][0]} {l[1][0]}\"); }",
        "S1|S3|i7|S7|a1 a7",
        "S1|S3|i7|S7|a3 a7",
    );
    both(
        "func f(c: bool): void { let q: A = mkA(1); let l: String[1][2] = [(c ? q : mkA(3)).a]; println($\"{l[0][0]} {q.m}\"); q.a = mkS(7); println(q.a[0]); }",
        "S1|a1 1|S7|a7",
        "S1|S3|a3 1|S7|a7",
    );
    let after = |read: &str| format!("func f(c: bool): void {{ let q: A = mkA(1); {read} }}\n{BOTH}");
    refused(&after("let l: String[1][2] = [(c ? q : mkA(3)).a]; println(q.a[0]);"), "E10020");
    refused(&after("let l: String[1][2] = [c ? q.a : mkS(3)]; println(q.a[0]);"), "E10020");
}

/// An element or a row never moves out of an array, also when a condition
/// chooses it or the array. Reading one stays possible.
#[test]
fn should_refuse_to_move_a_chosen_element_out_of_an_array() {
    for body in [
        "let r: String[2][2] = rows(1); let l: String[1][2] = [c ? r[0] : r[1]]; println(l[0][0]);",
        "let r: String[2][2] = rows(1); let l: String[1][2] = [c ? r[0] : mkS(5)]; println(l[0][0]);",
        "let m: String[2][2] = rows(1); let w: String[2][2] = rows(3); let l: String[1][2] = [(c ? m : w)[1]]; println(l[0][0]);",
        "let m: String[2][2] = rows(1); let l: String[1][2] = [(c ? m : rows(3))[1]]; println(l[0][0]);",
        "let s: String = (c ? mkS(1) : mkS(2))[1]; println(s);",
        "let s: String = (c ? [ns(1), ns(2)] : mkS(2))[1]; println(s);",
        "let s: String = (c ? mkA(1) : mkA(2)).a[0]; println(s);",
        "let s: String[1] = [c ? mkS(1)[0] : ns(2)]; println(s[0]);",
        "eat((c ? mkS(1) : mkS(2))[0]);",
        "let s: String = ns(1); s = (c ? mkS(1) : mkS(2))[0]; println(s);",
    ] {
        refused(&format!("func f(c: bool): void {{ {body} }}\n{BOTH}"), "E10026");
    }
    both(
        "func f(c: bool): void { let r: String[2][2] = rows(1); println((c ? r[0] : r[1])[0]); println((c ? mkS(5) : mkS(6))[ni(1)]); let k: String = stringOf((c ? r[0] : r[1])[1]); println(k); println(r[0][0]); }",
        "S1|S2|a1|S5|i1|b5|b1|a1",
        "S1|S2|a2|S6|i1|b6|b2|a1",
    );
}

/// A function may not lend its read-only parameter for writing when the callee
/// could change it: a struct, an array, or a slot that may become `null`.
#[test]
fn should_refuse_to_lend_a_read_only_parameter_for_writing() {
    for function in [
        "func f(p: P): void { change(borrow p); }",
        "func f(p: P): void { change(p); }",
        "func f(p: P): void { p.change(); }",
        "func f(const p: P): void { change(borrow p); }",
        "func f(a: P[2]): void { change(borrow a[0]); }",
        "func f(v: P[]): void { change(borrow v[0]); }",
        "func f(c: bool, p: P, q: P): void { change(borrow (c ? p : q)); }",
        "func set(borrow a: String[2]): void { a[0] = stringOf(\"new\"); }\nfunc f(a: String[2]): void { set(borrow a); }",
        "func set(borrow a: String[2]): void { a[0] = stringOf(\"new\"); }\nfunc f(a: A): void { set(borrow a.a); }",
        "func drop(borrow s: String?): void { s = null; }\nfunc f(s: String?): void { drop(borrow s); }",
        "import { Array } from std.mem;\nfunc f(l: Array<String>): void { l.push(stringOf(\"x\")); }",
        "import { Array } from std.mem;\nfunc f(l: Array<String>): void { l.set(0, stringOf(\"x\")); }",
    ] {
        refused(&format!("{function}\nfunc main(): i32 {{ return 0; }}\n"), "E10024");
    }
    // A growable array is read through `get`, which changes nothing.
    prints(
        "import { Array, arrayNew } from std.mem;\nstruct H { l: Array<String>; n: i32; }\nfunc show(l: Array<String>, h: H): void { println($\"{l.len()} {l.get(0)[0]} {h.l.get(1)[0]}\"); }\nfunc list(k: i32): Array<String> { let l: Array<String> = arrayNew<String>(); l.push(ns(k)); l.push(ns(k + 1)); return l; }\nfunc main(): i32 { let l: Array<String> = list(1); let h: H = H { l: list(5), n: 0 }; show(l, h); println(l.get(1)[0]); return 0; }\n",
        "s1|s2|s5|s6|2 t1 t6|t2",
    );
    // A writable or owned parameter, a copied value, and a handle, which the
    // callee cannot replace, stay accepted.
    prints(
        "func inc(borrow n: i32): void { n = n + 1; }\nfunc size(borrow s: String): i32 { return i32(len(s)); }\nfunc a(borrow p: P): void { change(borrow p); }\nfunc b(take p: P): void { change(borrow p); println(p.s); }\nfunc d(n: i32, s: String, p: P): i32 { inc(borrow n); return n + size(borrow s) + size(borrow p.s); }\nfunc main(): i32 { let p: P = mkP(1); a(borrow p); println(p.s); b(mkP(2)); println($\"{d(5, p.s, p)}\"); return 0; }\n",
        "P1|changed|P2|changed|19",
    );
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

/// A view of a part of a new value that a variable keeps, alone, in a literal
/// or inside a struct that a call returns, keeps the value for as long.
#[test]
fn should_keep_the_new_value_that_a_view_of_a_part_reads() {
    for (kept, expected) in [
        ("let v: str = view(mkP(1).s); println(v);", "P9|P1|p1"),
        ("let v: str = view((c ? p : mkP(2)).s); println(v);", "P9|p9"),
        ("let v: str = view((c ? mkP(2) : p).s); println(v);", "P9|P2|p2"),
        ("let v: str[1] = [view((c ? p : mkP(2)).s)]; println(v[0]);", "P9|p9"),
        ("let v: str[2] = [view(mkP(1).s), view(p.s)]; println($\"{v[0]} {v[1]}\");", "P9|P1|p1 p9"),
        ("let v: str[2] = [view(mkP(1).s), view(ns(2))]; println($\"{v[0]} {v[1]}\");", "P9|P1|s2|p1 t2"),
        ("let v: V = V { v: [view(mkP(1).s), \"x\"], n: ni(2) }; println(v.v[0]);", "P9|P1|i2|p1"),
        ("let v: V = V { v: [c ? view(mkA(1).a[1]) : \"x\", \"y\"], n: ni(2) }; println(v.v[0]);", "P9|S1|i2|b1"),
        ("let v: str = \"x\"; v = view((c ? p : mkP(2)).s); println(v); v = view(mkP(3).s); println(v);", "P9|p9|P3|p3"),
        ("let v: V = keep(view(mkP(1).s)); println(v.v[0]); v = keep(view(mkP(2).s)); println(v.v[0]);", "P9|P1|p1|P2|p2"),
        ("let v: W = W { x: V { v: [view(mkP(1).s), \"b\"], n: 1 }, y: keep(\"c\") }; println($\"{v.x.v[0]} {v.y.v[0]}\");", "P9|P1|p1 c"),
        ("let v: W = W { x: c ? V { v: [no() ? \"w\" : view(mkP(1).s), \"b\"], n: 1 } : keep(\"d\"), y: keep(\"c\") }; println($\"{v.x.v[0]} {v.y.v[0]}\");", "P9|P1|p1 c"),
        ("let v: str[2] = [\"a\", \"b\"]; v[0] = mkP(1).s; v[1] = join2(ns(4), mkP(5).s).v[1]; println($\"{v[0]} {v[1]}\");", "P9|P1|s4|P5|p1 p5"),
        // The result of a call that takes its argument is a new value too.
        ("let v: str = view(same(ns(1))); println(v);", "P9|s1|same t1|t1"),
        ("let v: V = keep(view(same(same(ns(1))))); println(v.v[0]);", "P9|s1|same t1|same t1|t1"),
        ("let v: str = join2(view(ns(1)), view(same(ns(2)))).v[1]; println(v);", "P9|s1|s2|same t2|t2"),
        ("let q: String = ns(3); let v: str[2] = [view(same(take q)), c ? view(same(ns(4))) : \"k\"]; println($\"{v[0]} {v[1]}\");", "P9|s3|same t3|s4|same t4|t3 t4"),
        ("let v: O = O { s: same(ns(1)), v: [view(same(ns(2)))] }; println($\"{v.s} {v.v[0]}\");", "P9|s1|same t1|s2|same t2|t1 t2"),
    ] {
        prints(
            &format!("struct W {{ x: V; y: V; }}\nstruct O {{ s: String; v: str[1]; }}\nfunc join2(s: str, t: str): V {{ return V {{ v: [s, t], n: 1 }}; }}\nfunc keep(s: str): V {{ return join2(s, \"k\"); }}\nfunc f(c: bool): void {{ let p: P = mkP(9); {kept} }}\nfunc main(): i32 {{ f(yes()); return 0; }}\n"),
            expected,
        );
    }
}

/// A view that a statement stores keeps the new value which an arm on the way
/// to it makes, whether the arm lends the value itself, a part of it or a choice.
#[test]
fn should_keep_the_new_value_of_an_arm_that_a_stored_view_reads() {
    for (body, when_true, when_false) in [
        ("let z: V = join2((c ? view(mkP(1).s) : ns(2)), \"x\"); println(z.v[0]);", "P1|p1", "s2|t2"),
        ("let z: V = join2((c ? view(mkP(1).s) : mkP(2).s), view(ns(3))); println($\"{z.v[0]} {z.v[1]}\");", "P1|s3|p1 t3", "P2|s3|p2 t3"),
        ("let v: str = view((c ? ns(1) : same(ns(6)))); println(v);", "s1|t1", "s6|same t6|t6"),
        ("let q: String = ns(7); let v: str = view((c ? q : mkP(4).s)); println($\"{v} {q}\");", "s7|t7 t7", "s7|P4|p4 t7"),
        ("let z: V = join2(\"a\", \"b\"); z.v[1] = c ? join2(\"k\", mkP(3).s).v[1] : \"m\"; println(z.v[1]);", "P3|p3", "m"),
        ("let v: str = \"v\"; v = c ? \"k\" : join2(ns(5), ns(7)).v[0]; println(v);", "k", "s5|s7|t5"),
        ("let v: str = \"v\"; if (yes()) { v = c ? ns(1) : join2(view(mkP(4).s), ns(2)).v[0]; } println(v);", "s1|t1", "P4|s2|p4"),
        ("let v: str = \"v\"; if (c) { let l: V = join2(v, mkP(5).s); v = join2(l.v[0], l.v[1]).v[1]; } println(v);", "P5|p5", "v"),
        ("let z: V = join2(\"a\", \"b\"); for (let i: i32 = 0; i < 2; i++) { let l: str = (c ? z.v[0] : ns(i)); println(l); }", "a|a", "s0|t0|s1|t1"),
    ] {
        both(
            &format!("func join2(s: str, t: str): V {{ return V {{ v: [s, t], n: 1 }}; }}\nfunc f(c: bool): void {{ {body} }}"),
            when_true,
            when_false,
        );
    }
}

/// A variable that an arm lends to a view parameter keeps its value, also when
/// the call may be skipped and a later argument waits for the choice.
#[test]
fn should_keep_a_variable_that_a_chosen_argument_lends() {
    for (body, when_true, when_false) in [
        ("let v: str = \"v\"; let q: String = ns(1); let n: i32 = yes() ? i32(len(join2((c ? q : view(q)), v).v[0])) : 1; println($\"{n} {q}\");", "s1|2 t1", "s1|2 t1"),
        ("let q: String = ns(1); let o: str = \"other\"; let l: V = yes() ? join2((c ? q : o), view(ns(2))) : join2(\"a\", \"b\"); println($\"{l.v[0]} {l.v[1]} {q}\");", "s1|s2|t1 t2 t1", "s1|s2|other t2 t1"),
        ("let q: P = mkP(1); let l: V = no() ? join2(\"a\", \"b\") : join2((c ? q.s : view(q.s)), view(ns(2))); println($\"{l.v[0]} {l.v[1]} {q.s}\");", "P1|s2|p1 t2 p1", "P1|s2|p1 t2 p1"),
    ] {
        both(
            &format!("func join2(s: str, t: str): V {{ return V {{ v: [s, t], n: 1 }}; }}\nfunc f(c: bool): void {{ {body} }}"),
            when_true,
            when_false,
        );
    }
}

/// So does the value that a condition chose for the call, in an inner block, in an
/// arm and in a loop: a variable outside it keeps the view.
#[test]
fn should_keep_the_chosen_value_that_a_struct_views() {
    for made in [
        "keeps(yes() ? stringOf(\"b\") : stringOf(\"c\"))",
        "keeps(yes() ? stringOf(\"b\") : l)",
        "keeps(no() ? l : (yes() ? stringOf(\"b\") : stringOf(\"c\")))",
        "yes() ? keeps(yes() ? stringOf(\"b\") : stringOf(\"c\")) : keeps(l)",
        "V { v: [view(yes() ? stringOf(\"b\") : l), \"x\"], n: 1 }",
    ] {
        for body in [
            "let o: V = keeps(l); if (yes()) { o = @; } noise(); println(o.v[0]);",
            "let o: V = keeps(l); { { o = @; } noise(); } println(o.v[0]);",
            "let o: V = keeps(l); let k: i32 = 0; while (k < 2) { o = @; k++; } noise(); println(o.v[0]);",
            "let o: V[2] = [keeps(l), keeps(l)]; if (yes()) { o[1] = @; } noise(); println(o[1].v[0]);",
            "let o: V = @; noise(); println(o.v[0]);",
            "let o: V = keeps(l); unsafe { let p: raw V = &o; if (yes()) { *p = @; } } noise(); println(o.v[0]);",
        ] {
            // A literal may not store a view through a pointer at all.
            if body.contains("*p") && made.starts_with("V {") {
                continue;
            }
            let body = body.replace('@', made);
            prints(
                &format!("func keeps(t: String): V {{ return V {{ v: [view(t), \"x\"], n: 1 }}; }}\nfunc noise(): i32 {{ let a: String = stringOf(\"zz\"); let b: String = stringOf(\"yy\"); return lend(a) + lend(b); }}\nfunc main(): i32 {{ let l: String = stringOf(\"y\"); {body} return 0; }}\n"),
                "lend zz|lend yy|b",
            );
        }
    }
}

/// A view does not outlive the value it reads, also inside a struct: one that
/// ends with its statement, with its round or with a deferred block.
#[test]
fn should_refuse_a_view_that_outlives_its_value() {
    for kept in [
        "let v: str = \"v\"; defer { println(v); } defer { v = view(ns(1)); }",
        // A new array ends with its statement.
        "let v: str = view(mkS(1)[1]); println(v);",
        "let v: str = no() ? \"m\" : join2(\"k\", mkS(3)[1]).v[1]; println(v);",
        "let z: V = keep(\"x\"); z.v[1] = no() ? \"m\" : join2(\"k\", mkS(3)[1]).v[1]; println(z.v[1]);",
        "let a: str[2] = [\"a\", \"b\"]; if (c) { defer { a[0] = no() ? \"k\" : join2(\"k\", ns(3)).v[1]; } } println(a[0]);",
        "let z: V = keep(\"x\"); if (c) { defer { z.v[0] = no() ? \"k\" : join2(\"k\", ns(3)).v[1]; } } println(z.v[0]);",
        "let v: V = keep(\"x\"); if (c) { defer { v = keep(view(ns(5))); } println(\"b\"); } println(v.v[0]);",
        "let v: str = \"v\"; for (let i: i32 = 0; i < 2; i++) { let l: str[2] = [c ? ns(8) : view(ns(9)), ns(10)]; println(l[0]); v = ns(5); } println(v);",
        "let v: str = \"v\"; if (c) { defer { v = no() ? \"k\" : join2(\"k\", ns(3)).v[1]; } } println(v);",
        "let v: V = keep(\"x\"); if (c) { defer { v = join2(\"k\", ns(3)); } } println(v.v[1]);",
        "let v: str = \"v\"; for (let i: i32 = 0; i < 2; i++) { v = join2((c ? view(mkP(i).s) : ns(2)), \"x\").v[0]; } println(v);",
        "let v: str = \"v\"; for (let i: i32 = 0; i < 2; i++) { let l: str[2] = [c ? ns(8) : view(ns(9)), ns(10)]; println(l[0]); let s: String = ns(i); v = s; } println(v);",
        "let a: str = \"a\"; let v: V = keep(\"x\"); for (let i: i32 = 0; i < 2; i++) { a = v.v[0]; v.v[0] = view(ns(4)); } println(a);",
        "let a: str[2] = [\"a\", \"b\"]; for (let i: i32 = 0; i < 2; i++) { a[1] = join2(view(ns(3)), a[1]).v[0]; } println(a[1]);",
    ] {
        refused(
            &format!("func join2(s: str, t: str): V {{ return V {{ v: [s, t], n: 1 }}; }}\nfunc keep(s: str): V {{ return join2(s, \"k\"); }}\nfunc f(c: bool): void {{ {kept} }}\nfunc main(): i32 {{ f(yes()); return 0; }}\n"),
            "E10030",
        );
    }
}

/// Lending a choice between a value and `null` reads the value where it is.
#[test]
fn should_lend_a_choice_between_a_value_and_null() {
    both(
        "struct O { s: Box<P>?; n: i32; }\nfunc mkO(k: i32): O { return O { s: boxNew(mkP(k)), n: k }; }\nfunc show(b: Box<P>?): void { if (b == null) { println(\"none\"); } else { println(\"box\"); } }\nfunc none(s: String?): bool { return s == null; }\nfunc inner(o: O, c: bool): void { show(c ? null : o.s); show(c ? o.s : (yes() ? null : o.s)); }\nfunc f(c: bool): void { let o: O = mkO(1); let s: String? = ns(1); inner(o, c); show(c ? o.s : null); if (yes() && none(c ? null : s)) { println(\"null\"); } while (none(c ? s : null)) { println(\"round\"); break; } show(o.s); if (s != null) { println(s); } }",
        "P1|s1|none|box|box|null|box|t1",
        "P1|s1|box|none|none|round|box|t1",
    );
}

/// The operand of a constant length runs the calls and updates inside its
/// operators. An operator that only reads is folded away with its check.
#[test]
fn should_run_the_effects_that_a_constant_length_measures() {
    both(
        "func f(c: bool): void { let k: i32 = 1; let n: i32 = i32(len([ni(1) + ni(2), ni(3)])) + i32(len([k++, ++k])) + i32(len([-ni(4)])); println($\"{n} {k}\"); if (yes() && len([ni(5) - ni(6), k++]) == 2) { println($\"{k}\"); } let m: i32 = c ? i32(len([ni(7) * 2])) : 0; println($\"{m}\"); }",
        "i1|i2|i3|i4|5 3|i5|i6|4|i7|1",
        "i1|i2|i3|i4|5 3|i5|i6|4|0",
    );
    stops("func main(): i32 { return i32(len([10 / ni(0), 1])); }\n", "E11210", "i0");
    let folded = "func f(i: i32): i32 { return i32(len([10 / i, 1])); }\nfunc main(): i32 { println($\"{f(ni(0))}\"); return 0; }\n";
    prints(folded, "i0|2");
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

/// The elements and fields of a literal that may be skipped run in order too:
/// a view keeps the element its index named, and a chosen string moves out of
/// the variable its condition named.
#[test]
fn should_run_a_literal_that_may_be_skipped_in_order() {
    both(
        "func f(c: bool): void { let a: String[2] = mkS(1); let b: str[3] = [\"x\", \"y\", \"z\"]; let k: i32 = 1; let v: str[2] = c ? [a[k], b[++k]] : [\"m\", \"n\"]; println($\"{v[0]} {v[1]}\"); k = 1; let w: str[2] = c ? [a[k], a[--k]] : [\"m\", \"n\"]; println($\"{w[0]} {w[1]}\"); let u: V = c ? V { v: [a[k], \"q\"], n: ++k } : V { v: [\"m\", \"n\"], n: 9 }; println($\"{u.v[0]} {u.n}\"); }",
        "S1|b1 z|b1 a1|a1 1",
        "S1|m n|m n|m 9",
    );
    both(
        "func see(v: str[2]): i32 { println($\"{v[0]} {v[1]}\"); return 1; }\nfunc check(p: P[2], c: bool): i32 { let k: i32 = 1; if (c && see([p[k].s, p[--k].s]) > 0) { println(\"seen\"); } let n: i32 = 0; k = 1; while (n < 1 && see([p[k].s, p[--k].s]) > 0) { n++; } return c ? see([k == 0 ? p[0].s : p[1].s, ++k == 1 ? \"z\" : \"y\"]) : 0; }\nfunc f(c: bool): void { println($\"{check([mkP(1), mkP(2)], c)}\"); }",
        "P1|P2|p2 p1|seen|p2 p1|p1 z|1",
        "P1|P2|p2 p1|0",
    );
    both(
        "func pick(c: bool): String[2] { let a: String = ns(1); let b: String = ns(2); return c ? [flag ? a : b, ns(turn())] : mkS(9); }\nfunc f(c: bool): void { reset(); let l: String[2] = pick(c); println(l[0]); reset(); let x: String[2] = mkS(1); let y: String[2] = mkS(2); let m: String[2][2] = c ? [flag ? x : y, [ns(turn()), ns(3)]] : rows(5); println(m[0][0]); }",
        "s1|s2|s5|t1|S1|S2|s5|s3|a1",
        "s1|s2|S9|a9|S1|S2|S5|S6|a5",
    );
}

/// A literal arm that makes the owner of one view still runs what stands
/// before that view first.
#[test]
fn should_run_what_stands_before_a_view_that_gets_an_owner() {
    both(
        "func mk(k: i32): V { println($\"V{k}\"); return V { v: [\"k\", \"l\"], n: k }; }\nfunc f(c: bool): void { let a: String[2] = mkS(1); let k: i32 = 1; let l: str[2] = c ? [a[k], view(ns(--k))] : [\"a\", \"b\"]; println($\"{l[0]} {l[1]}\"); let v: V = c ? V { n: ni(1), v: [view(ns(4)), \"x\"] } : V { v: [\"m\", \"n\"], n: 0 }; println($\"{v.v[0]} {v.n}\"); let w: V = c ? V { v: [mk(1).v[1], flag ? view(ns(5)) : \"q\"], n: ni(2) } : V { v: [\"m\", \"n\"], n: 0 }; println($\"{w.v[0]} {w.v[1]}\"); }",
        "S1|s0|b1 t0|i1|s4|t4 1|V1|s5|i2|l t5",
        "S1|a b|m 0|m n",
    );
}

/// An array argument of a call that may be skipped, or that a module
/// initializer makes, is chosen before a later argument runs, and keeps the
/// elements it had there.
#[test]
fn should_choose_an_array_argument_before_a_later_argument() {
    let show = "func show(v: i32[2], n: i32): i32 { println($\"{v[0]} {n}\"); return v[0]; }\n";
    both(
        &format!("{show}func f(c: bool): void {{ let x: i32[2] = [1, 1]; let y: i32[2] = [2, 2]; let p: N = N {{ v: x, n: 0 }}; let q: N = N {{ v: y, n: 0 }}; reset(); if (c && show(flag ? x : y, turn()) == 1) {{ println(\"one\"); }} reset(); if (c && show((flag ? p : q).v, turn()) == 1) {{ println(\"field\"); }} reset(); let n: i32 = c ? show(flag ? x : mkN(7), turn()) : 0; reset(); let k: i32 = 0; while (c && k < 1 && show(flag ? x : y, turn()) == 1) {{ k++; }} println($\"{{n}} {{k}}\"); }}"),
        "1 5|one|1 5|field|1 5|1 5|1 1",
        "0 0",
    );
    both(
        &format!("{show}func f(c: bool): void {{ let h: i32[2] = [7, 8]; reset(); show(c ? g : h, up()); if (yes() && show(c ? g : h, up()) > 0) {{ }} let n: i32 = yes() ? show(c ? g : h, up()) : 0; println($\"{{n}}\"); }}"),
        "1 11|11 21|21 31|21",
        "7 11|7 21|7 31|7",
    );
    prints(
        "let h: i32[2] = [7, 8];\nfunc add(v: i32[2], n: i32): i32 { return v[0] * 100 + n; }\nfunc part(v: N, n: i32): i32 { return v.v[0] * 100 + n; }\nlet a: i32 = add(yes() ? g : h, up());\nlet b: i32 = add(flag ? g : h, turn());\nlet c: i32 = add(flag ? g : h, up());\nlet d: i32 = part(N { v: g, n: 0 }, up());\nfunc main(): i32 { println($\"{a} {b} {c} {d}\"); return 0; }\n",
        "111 1105 721 2131",
    );
}

/// A writable view of a chosen array is judged like one of each array it may
/// name.
#[test]
fn should_judge_a_writable_view_of_a_chosen_array() {
    let clear = "func clear(borrow v: String[]): void { v[0] = stringOf(\"new\"); }\nfunc set(borrow v: i32[]): void { v[0] = 9; }\n";
    refused(
        &format!("{clear}func f(x: String[2], y: String[2], c: bool): void {{ clear(borrow slice(c ? x : y, 0, 2)); }}\nfunc main(): i32 {{ f(mkS(1), mkS(2), yes()); return 0; }}\n"),
        "E10041",
    );
    for arms in ["g : x", "x : g"] {
        refused(
            &format!("{clear}func main(): i32 {{ let x: i32[2] = [1, 2]; set(borrow slice(yes() ? {arms}, 0, 2)); return 0; }}\n"),
            "E10038",
        );
    }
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
