//! Specification tests for the order of operands and what they leave behind.
//!
//! Operands, arguments, fields, elements and the parts of `slice` are evaluated
//! in source order (chapter 4), wherever the expression stands: a literal that
//! is stored into an existing variable, a loop condition, an arm of a
//! conditional. A later operand that changes a variable does not change what an
//! earlier one read. A returned view lends the element it names and moves
//! nothing (chapter 3), and every value a skipped or chosen part made is
//! released once.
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
        let path = std::env::temp_dir().join(format!("clc-order-{}-{sequence}", std::process::id()));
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
import { slice } from std.mem;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
struct Q { p: P; a: String[2]; }
struct I { x: String; y: String; }
struct S { a: i32[4]; n: i32; }
func yes(): bool { return true; }
func no(): bool { return false; }
func ni(k: i32): i32 { println($"i{k}"); return k; }
func ns(k: i32): String { println($"s{k}"); return stringOf($"t{k}"); }
func same(take s: String): String { return s; }
func mkP(k: i32): P { println($"P{k}"); return P { s: stringOf($"p{k}"), n: k }; }
func mkQ(k: i32): Q { println($"Q{k}"); return Q { p: P { s: stringOf($"q{k}"), n: k }, a: [stringOf("a"), stringOf("b")] }; }
func eatP(take p: P): i32 { println($"eatP {p.s} {p.n}"); return p.n; }
func lendP(p: P): i32 { println($"lendP {p.s} {p.n}"); return p.n; }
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

/// The compiler refuses a program with the given code and writes no C.
fn is_refused(body: &str, code: &str) {
    let scratch = ScratchDir::new();
    let dir = scratch.0.as_path();
    std::fs::write(dir.join("main.clo"), format!("{PRELUDE}{body}")).expect("write the program");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o", "out.c", "main.clo"])
        .current_dir(dir)
        .output()
        .expect("run the compiler");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "exit status of the compiler for\n{body}\n{stderr}");
    assert!(stderr.contains(&format!("error {code}: ")), "{code} is reported for\n{body}\n{stderr}");
    assert!(!dir.join("out.c").exists(), "no C is written for\n{body}");
}

/// An element or field that takes a part of a call's result runs before the
/// next one, in a literal that is stored into an existing variable and in one
/// that is an argument.
#[test]
fn should_run_a_part_of_a_call_before_the_next_operand() {
    prints(
        r#"func main(): i32 {
    let a: String[2] = [stringOf("x"), stringOf("y")];
    a = [mkP(1).s, same(ns(2))];
    println($"{a[0]} {a[1]}");
    let n: i32 = eatP(P { s: mkQ(3).p.s, n: i32(len(ns(4))) });
    let p: P = P { s: stringOf("old"), n: 0 };
    p = P { s: mkQ(5).p.s, n: i32(len(p.s)) + ni(6) };
    println($"{n} {p.s} {p.n}");
    let ps: P[2] = [P { s: mkP(7).s, n: ni(8) }, P { s: same(ns(9)), n: 1 }];
    println($"{ps[0].s} {ps[1].s}");
    return 0;
}
"#,
        "P1\ns2\np1 t2\nQ3\ns4\neatP q3 2\nQ5\ni6\n2 q5 9\nP7\ni8\ns9\np7 t9\n",
    );
}

/// A field that chooses between calls runs before the next field, in every
/// place a literal can stand in.
#[test]
fn should_run_a_choice_between_calls_before_the_next_field() {
    prints(
        r#"func make(c: bool): P { return P { s: c ? ns(1) : ns(2), n: mkP(3).n }; }
func main(): i32 {
    let c: bool = yes();
    let p: P = P { s: c ? ns(1) : ns(2), n: mkP(3).n };
    println(p.s);
    p = P { s: !c ? ns(1) : ns(2), n: mkP(3).n };
    println(p.s);
    let n: i32 = eatP(P { s: c ? ns(1) : ns(2), n: mkP(3).n });
    let ps: P[1] = [P { s: c ? ns(1) : ns(2), n: mkP(3).n }];
    println(ps[0].s);
    println(make(!c).s);
    return 0;
}
"#,
        "s1\nP3\nt1\ns2\nP3\nt2\ns1\nP3\neatP t1 3\ns1\nP3\nt1\ns2\nP3\nt2\n",
    );
}

/// A field that is a chosen array runs before the next field too, whether the
/// literal is stored, passed or thrown away, and the views in it keep what they
/// show.
#[test]
fn should_run_a_chosen_array_before_the_next_field() {
    prints(
        r#"struct M { names: str[2]; tag: String; }
struct N { v: i32[2]; n: i32; }
struct R { rows: String[2][2]; p: P; }
func view(s: String): str { return s; }
func words(k: i32): str[2] { println($"w{k}"); return ["AA", "BB"]; }
func numbers(k: i32): i32[2] { println($"v{k}"); return [k, k + 1]; }
func row(k: i32): String[2] { println($"r{k}"); return [stringOf("x"), stringOf($"y{k}")]; }
func see(m: M): void { println($"see {m.names[0]} {m.tag}"); }
func f(c: bool): void {
    M { names: c ? words(1) : words(2), tag: ns(3) };
    let m: M = M { names: c ? [view(ns(4)), "q"] : words(5), tag: ns(6) };
    println($"{m.names[0]} {m.tag}");
    m = M { names: c ? words(1) : words(2), tag: ns(7) };
    see(M { names: c ? words(1) : [view(ns(13)), "q"], tag: ns(8) });
    let n: N = N { v: c ? numbers(1) : [ni(2), 9], n: ni(3) };
    println($"{n.v[0]} {n.v[1]} {n.n}");
    let r: R = R { rows: [row(1), c ? row(2) : [ns(9), ns(10)]], p: P { s: ns(11), n: ni(12) } };
    println($"{r.rows[1][1]} {r.p.s}");
}
func main(): i32 { f(yes()); println("--"); f(no()); return 0; }
"#,
        "w1\ns3\ns4\ns6\nt4 t6\nw1\ns7\nw1\ns8\nsee AA t8\nv1\ni3\n1 2 3\nr1\nr2\ns11\ni12\ny2 t11\n--\n\
         w2\ns3\nw5\ns6\nAA t6\nw2\ns7\ns13\ns8\nsee t13 t8\ni2\ni3\n2 9 3\nr1\ns9\ns10\ns11\ni12\nt10 t11\n",
    );
}

/// Fields that are literals themselves run in source order with the fields
/// around them.
#[test]
fn should_run_nested_literals_in_source_order() {
    prints(
        r#"struct G { i: I[1]; s: String; }
struct H { g: String[2]; i: I[1]; s: String; }
func made(c: bool): H {
    return H { g: [ns(1), ns(2)], i: [I { x: ns(3), y: c ? ns(4) : ns(0) }], s: ns(5) };
}
func main(): i32 {
    let c: bool = yes();
    G { i: [I { x: c ? ns(1) : ns(0), y: ns(2) }], s: ns(3) };
    println("let");
    let h: H = H { g: [ns(1), ns(2)], i: [I { x: ns(3), y: c ? ns(4) : ns(0) }], s: ns(5) };
    println("return");
    println(made(c).s);
    println(h.i[0].y);
    let p: P = P { s: stringOf("p"), n: 1 };
    c ? I { x: (!c ? p : mkP(6)).s, y: ns(7) } : I { x: ns(0), y: ns(0) };
    return 0;
}
"#,
        "s1\ns2\ns3\nlet\ns1\ns2\ns3\ns4\ns5\nreturn\ns1\ns2\ns3\ns4\ns5\nt5\nt4\nP6\ns7\n",
    );
}

/// The operands of a loop condition run in source order in every round.
#[test]
fn should_run_the_operands_of_a_loop_condition_in_order() {
    prints(
        r#"func main(): i32 {
    let k: i32 = 0;
    for (; ni(1) + k != i32(len(ns(2))); k++) { println("for"); }
    while (ni(3) - k != i32(len(ns(4)))) { println("while"); k--; }
    do { println("do"); k++; } while (ni(5) - k > i32(len(ns(6))) + ni(1));
    println($"{k}");
    for (; ni(7) == i32(len(yes() ? ns(8) : ns(9))) + 5 && k < 4; k++) { println("chosen"); }
    return 0;
}
"#,
        "i1\ns2\nfor\ni1\ns2\ni3\ns4\ndo\ni5\ns6\ni1\n2\ni7\ns8\nchosen\ni7\ns8\nchosen\ni7\ns8\n",
    );
}

/// An array that is read before a later operand changes it keeps the elements
/// it had.
#[test]
fn should_read_an_array_before_a_later_operand_changes_it() {
    prints(
        r#"let g: i32[2] = [1, 2];
let rows: i32[2][2] = [[1, 2], [3, 4]];
struct Z { z: i32[2]; n: i32; }
func bump(): i32 { g[0] = g[0] + 10; rows[1][0] = rows[1][0] + 10; return g[0]; }
func sum(a: i32[2], n: i32): i32 { return a[0] * 100 + n; }
func main(): i32 {
    let v: Z = Z { z: g, n: bump() };
    println($"{v.z[0]} {v.z[1]} {v.n}");
    v = Z { z: rows[1], n: bump() };
    println($"{v.z[0]} {v.z[1]} {v.n}");
    let both: i32[2][2] = [g, [bump(), 0]];
    println($"{both[0][0]} {both[1][0]}");
    println($"{sum(Z { z: g, n: bump() }.z, 1)}");
    return 0;
}
"#,
        "1 2 11\n13 4 21\n21 31\n3101\n",
    );
}

/// The source of `slice` runs before its bounds.
#[test]
fn should_run_the_source_of_a_slice_before_its_bounds() {
    prints(
        r#"func lo(): usize { println("lo"); return 1; }
func hi(): usize { println("hi"); return 3; }
func view(v: i32[]): i32[] { println("view"); return v; }
func mkS(): S { println("mkS"); return S { a: [5, 6, 7, 8], n: 1 }; }
func total(v: i32[]): i32 { let t: i32 = 0; for (e in v) { t += e; } return t; }
func main(): i32 {
    let held: i32[4] = [1, 2, 3, 4];
    let v: i32[] = slice(view(slice(held, 0, 4)), lo(), hi());
    println($"{len(v)} {v[0]}");
    println($"{total(slice(mkS().a, lo(), hi()))}");
    return 0;
}
"#,
        "view\nlo\nhi\n2 2\nmkS\nlo\nhi\n13\n",
    );
}

/// A function that returns a view of an element of an array it borrows leaves
/// the element to its owner.
#[test]
fn should_lend_the_element_a_returned_view_names() {
    prints(
        r#"func first(a: String[2]): str { return a[0]; }
func at(a: String[2], i: i32): str { return a[i]; }
func row(a: String[2][2]): str { return a[1][0]; }
func either(a: String[2], c: bool): str { return c ? a[0] : a[1]; }
func late(a: String[2]): str { for (let i: i32 = 0; i < 2; i++) { if (len(a[i]) > 2) { return a[i]; } } return a[0]; }
func change(borrow a: String[2]): str { a[1] = stringOf("new"); return a[1]; }
func mk(): String[2] { return [stringOf("m0"), stringOf("m1")]; }
func main(): i32 {
    let a: String[2] = [stringOf("a0"), stringOf("a11")];
    let b: String[2][2] = [[stringOf("b0"), stringOf("b1")], [stringOf("b2"), stringOf("b3")]];
    println($"{first(a)} {at(a, 1)} {row(b)} {either(a, no())} {either(a, yes())} {late(a)}");
    println($"{a[0]} {a[1]} {b[1][0]}");
    println(change(borrow a));
    let v = first(mk());
    println($"{v} {a[1]}");
    return 0;
}
"#,
        "a0 a11 b2 a11 a0 a11\na0 a11 b2\nnew\nm0 new\n",
    );
}

/// What a chosen arm made is released, also when only a part or the length of
/// it is used.
#[test]
fn should_release_what_a_chosen_arm_made() {
    prints(
        r#"func re(borrow p: P): P { return P { s: stringOf("new"), n: 5 }; }
func length(f: bool, g: bool): i32 { return i32(len((f || g) ? same(ns(1)) : same(ns(2)))); }
func main(): i32 {
    let p: P = P { s: stringOf("p"), n: 1 };
    let c: bool = yes();
    let z: i32 = c ? P { s: ns(3), n: 3 }.n : re(borrow p).n;
    println($"{z}");
    z = !c ? P { s: ns(3), n: 3 }.n : re(borrow p).n;
    println($"{z}");
    println($"{length(true, false)}");
    println($"{length(false, false)}");
    return 0;
}
"#,
        "s3\n3\n5\ns1\n2\ns2\n2\n",
    );
}

/// A part of a chosen value is released once, wherever it goes: a template, a
/// variable, an argument, a field, an element, a loop condition, nowhere.
#[test]
fn should_release_a_part_of_a_chosen_value_once() {
    prints(
        r#"struct H { p: P; a: i32[2]; }
func made(k: i32): P { return P { s: stringOf($"m{k}"), n: k }; }
func mkH(): H { return H { p: made(6), a: [1, 2] }; }
func view(s: String): str { return s; }
func f(c: bool): void {
    println($"{(c ? made(1) : made(2)).s}");
    let v: String = (c ? mkH().p : P { s: ns(4), n: ni(5) }).s;
    println(v);
    let n: i32 = eatP(P { s: (c ? made(3) : mkH().p).s, n: 7 });
    let l: String[2] = [(c ? made(8) : made(9)).s, stringOf("x")];
    println($"{n} {l[0]} {len(view((c ? made(10) : made(1)).s))}");
    let i: i32 = 0;
    while (len(view((c ? made(1) : made(2)).s)) > 1 && i < 2) { i++; }
    for (; len(view((c ? made(1) : made(2)).s)) > 1; ) { i++; if (i > 3) { break; } }
    do { i++; } while (lendP(c ? made(i) : mkH().p) < 6);
    println($"{i}");
    P { s: c ? made(1).s : ns(2), n: 3 };
    P { s: c ? ns(1) : mkH().p.s, n: 3 };
}
func main(): i32 { f(yes()); println("--"); f(no()); return 0; }
"#,
        "m1\nm6\neatP m3 7\n7 m8 3\nlendP m5 5\nlendP m6 6\n6\ns1\n--\n\
         m2\ns4\ni5\nt4\neatP m6 7\n7 m9 2\nlendP m6 6\n5\ns2\n",
    );
}

/// An element of an array literal takes a part of a chosen variable as a
/// `let` does: it moves the part of a local, once, and refuses one that is
/// lent or used later.
#[test]
fn should_move_a_part_of_a_chosen_variable_into_an_array() {
    prints(
        r#"func made(k: i32): P { return P { s: stringOf($"m{k}"), n: k }; }
func f(c: bool): void {
    let p: P = made(1);
    let l: String[1] = [(c ? p : made(3)).s];
    println($"{p.n} {l[0]}");
    p.s = stringOf("again");
    l = [(c ? p : made(4)).s];
    println(l[0]);
    let q: P = made(5);
    q.s = (c ? q : made(6)).s;
    println(q.s);
}
func main(): i32 { f(yes()); f(no()); return 0; }
"#,
        "1 m1\nagain\nm5\n1 m3\nm4\nm6\n",
    );
    is_refused(
        "func f(c: bool, p: P): i32 { let l: String[1] = [(c ? p : mkP(3)).s]; return i32(len(l[0])); }\nfunc main(): i32 { return f(true, mkP(1)); }\n",
        "E10034",
    );
    for store in [
        "let l: String[1] = [(c ? p : mkP(3)).s];",
        "let l: String[1] = [c ? p.s : ns(3)];",
        "let q: P = P { s: (c ? p : mkP(3)).s, n: 1 };",
        "let v: String = (c ? p : mkP(3)).s;",
        "let l: String[1] = [ns(1)]; l = [(c ? p : mkP(3)).s];",
        "let l: String[1] = [ns(1)]; l[0] = (c ? p : mkP(3)).s;",
        "let q: P = mkP(2); q.s = (c ? p : mkP(3)).s;",
        "same((c ? p : mkP(3)).s);",
    ] {
        let program = |uses: &str| {
            format!("func f(c: bool): i32 {{ let p: P = mkP(1); {store} println({uses}); return 0; }}\nfunc main(): i32 {{ return f(yes()) + f(no()); }}\n")
        };
        is_refused(&program("p.s"), "E10020");
        let output = run(&program("$\"{p.n}\""));
        assert_eq!(output.status.code(), Some(0), "{store}\n{}", String::from_utf8_lossy(&output.stderr));
    }
}

/// The array of an element is evaluated before its index.
#[test]
fn should_run_an_array_before_its_index() {
    prints(
        r#"func lend(s: String): i32 { return i32(len(s)); }
func mk(k: i32): String[2] { println($"mk{k}"); return [stringOf("a"), stringOf("bc")]; }
func ps(k: i32): P[2] { println($"ps{k}"); return [P { s: stringOf("x"), n: 1 }, P { s: stringOf("y"), n: 2 }]; }
func at<T>(take a: T[2], i: i32): i32 { return i; }
func f(): i32 { return lend(mk(1)[ni(1)]); }
func main(): i32 {
    let n: i32 = lend(mk(2)[ni(0)]) + i32(len(mk(3)[ni(1)])) + ps(4)[ni(1)].n;
    println($"{n} {f()} {mkQ(5).a[ni(1)]}");
    if (lend(mk(6)[ni(1)]) > 1) { println("two"); }
    return 0;
}
"#,
        "mk2\ni0\nmk3\ni1\nps4\ni1\nmk1\ni1\nQ5\ni1\n5 2 b\nmk6\ni1\ntwo\n",
    );
}

/// A chosen array is evaluated before the index of its element too, and the
/// read lends it: the element is read where it is, on every path, and each
/// array keeps what it owns.
#[test]
fn should_read_an_element_of_a_chosen_array_where_it_is() {
    prints(
        r#"func lend(s: String): i32 { println($"lend {s}"); return i32(len(s)); }
func mkA(k: i32): String[2] { println($"A{k}"); return [stringOf($"a{k}"), stringOf($"b{k}")]; }
func of(c: bool, a: String[2], b: String[2]): i32 { return lend((c ? a : b)[ni(1)]); }
func f(c: bool, z: i32): void {
    let a: String[2] = [stringOf("x0"), stringOf("x1")];
    let b: String[2] = [stringOf("y0"), stringOf("y1")];
    println($"{lend((c ? a : b)[ni(z)])} {a[1]} {b[1]}");
    let n: i32 = lend((c ? a : mkA(3))[ni(z)]) + of(c, a, b);
    n = c ? lend((c ? a : b)[ni(0)]) : 5;
    while (n < 4 && lend((c ? a : b)[z]) == 2) { n++; }
    if (lend((c ? b : a)[0]) > lend(a[0]) - 1) { println("kept"); }
    println($"{n} {a[0]} {b[0]}");
    let ps: P[2] = [P { s: stringOf("p0"), n: 1 }, P { s: stringOf("p1"), n: 2 }];
    let q: Q = Q { p: P { s: stringOf("q"), n: 1 }, a: [stringOf("z0"), stringOf("z1")] };
    n = (c ? ps : [mkP(8), mkP(9)])[z].n + lend((c ? q.a : mkQ(4).a)[z]);
    println($"{n} {ps[1].s} {q.a[1]} {(c ? q.a : a)[z]}");
}
func main(): i32 { f(yes(), 1); println("--"); f(no(), 1); return 0; }
"#,
        "i1\nlend x1\n2 x1 y1\ni1\nlend x1\ni1\nlend x1\ni0\nlend x0\nlend x1\nlend x1\nlend y0\nlend x0\nkept\n\
         4 x0 y0\nlend z1\n4 p1 z1 z1\n--\n\
         i1\nlend y1\n2 x1 y1\nA3\ni1\nlend b3\ni1\nlend y1\nlend x0\nlend x0\nkept\n\
         5 x0 y0\nP8\nP9\nQ4\nlend b\n10 p1 z1 x1\n",
    );
}

/// The length of a fixed array is known, and what makes the array still runs
/// and is released: in a loop condition every round, and only the arm that is
/// chosen. A variable that is measured keeps its value.
#[test]
fn should_run_what_a_constant_length_measures() {
    prints(
        r#"func view(s: String): str { return s; }
func made(k: i32): Q { return Q { p: mkP(k), a: [ns(k), ns(k + 1)] }; }
func f(c: bool, q: Q): i32 {
    let n: i32 = 0;
    while (len(Q { p: mkP(1), a: [ns(2), ns(3)] }.a) == 2) { n++; if (n > 1) { break; } }
    while (len(c ? made(4).a : q.a) == 2) { n++; if (n > 2) { break; } }
    while (len([view(ns(6)), c ? view(ns(7)) : view(q.p.s)]) == 2) { n++; if (n > 3) { break; } }
    while (n < 5 && len((c ? q : mkQ(8)).a) == 2) { n++; }
    n = c ? i32(len((c ? mkQ(9) : q).a)) : n;
    return n + i32(len((c ? q : mkQ(5)).a));
}
func main(): i32 {
    let q: Q = Q { p: P { s: stringOf("p"), n: 1 }, a: [stringOf("h0"), stringOf("h1")] };
    println($"{f(yes(), q)} {q.a[0]} {q.p.s}");
    println($"{f(no(), q)} {q.a[1]} {q.p.s}");
    return 0;
}
"#,
        "P1\ns2\ns3\nP1\ns2\ns3\nP4\ns4\ns5\ns6\ns7\nQ9\n4 h0 p\n\
         P1\ns2\ns3\nP1\ns2\ns3\ns6\nQ8\nQ5\n7 h1 p\n",
    );
}

/// An array literal that is an arm runs on its own path, also where the whole
/// operand may be skipped, and a loop condition skips what its operators skip.
#[test]
fn should_run_an_array_literal_arm_on_its_path() {
    prints(
        r#"func lend(s: String): i32 { println($"lend {s}"); return i32(len(s)); }
func lendA(a: String[2]): i32 { println($"lendA {a[0]} {a[1]}"); return 3; }
func eatA(take a: String[2]): i32 { println($"eatA {a[0]} {a[1]}"); return 2; }
func sum(z: i32[2]): i32 { return z[0] + z[1]; }
func two(k: i32): String[2] { return [ns(k), ns(k + 1)]; }
func f(c: bool, d: bool): void {
    let a: String[2] = [stringOf("a"), stringOf("b")];
    let n: i32 = lendA(d ? a : [ns(1), ns(2)]);
    if (c && lendA(d ? [ns(3), ns(4)] : a) == 3) { n++; }
    n = c ? sum(d ? [n, ni(5)] : [6, 7]) : n;
    println($"{n} {a[0]}");
    for (let i: i32 = 0; i < 1 && (c || lend((d ? two(6) : mkQ(8).a)[1]) > 2); i++) { println("round"); }
    println($"{c || eatA(d ? [ns(9), ns(10)] : a) == 2}");
}
func main(): i32 { f(yes(), yes()); println("--"); f(yes(), no()); println("--"); f(no(), yes()); println("--"); f(no(), no()); return 0; }
"#,
        "lendA a b\ns3\ns4\nlendA t3 t4\ni5\n9 a\nround\ntrue\n--\n\
         s1\ns2\nlendA t1 t2\nlendA a b\n13 a\nround\ntrue\n--\n\
         lendA a b\n3 a\ns6\ns7\nlend t7\ns9\ns10\neatA t9 t10\ntrue\n--\n\
         s1\ns2\nlendA t1 t2\n3 a\nQ8\nlend b\neatA a b\ntrue\n",
    );
    prints(
        r#"func lend(s: String): i32 { println($"lend {s}"); return i32(len(s)); }
func lendA(a: String[2]): i32 { println($"lendA {a[0]} {a[1]}"); return 3; }
func f(c: bool, d: bool): i32 {
    let z: i32[2] = [4, 5];
    let a: String[2] = [stringOf("a"), stringOf("b")];
    let n: i32[2] = c ? [lendA(d ? mkQ(2).a : [ns(3), ns(4)]), 7] : z;
    let m: i32 = c ? lend((d ? [ns(5), ns(6)] : a)[1]) : z[0];
    return (c ? [lend((d ? a : [ns(7), ns(8)])[0]), n[0]] : z)[1] + m;
}
func main(): i32 { println($"{f(yes(), yes())}"); println($"{f(yes(), no())}"); println($"{f(no(), no())}"); return 0; }
"#,
        "Q2\nlendA a b\ns5\ns6\nlend t6\nlend a\n5\n\
         s3\ns4\nlendA t3 t4\nlend b\ns7\ns8\nlend t7\n4\n9\n",
    );
}

/// A `return` reads a part of a chosen value as every other statement does:
/// the arm that is a variable keeps its value, and a new one is released.
#[test]
fn should_return_what_a_part_of_a_chosen_value_gives() {
    prints(
        r#"func lend(s: String): i32 { return i32(len(s)); }
func view(s: String): str { return s; }
func f1(c: bool, p: P): i32 { return lend((c ? p : mkP(5)).s); }
func f2(c: bool, p: P): i32 { return i32(len((c ? p : mkP(5)).s)); }
func f3(c: bool, p: P): i32 { return i32(len(view((c ? p : P { s: ns(6), n: ni(7) }).s))); }
func f4(c: bool, p: P): i32 { return (c ? p : mkP(5)).n; }
func f5(c: bool, q: Q): i32 { return lend((c ? q.p : mkQ(8).p).s) + (c ? q.p : mkQ(9).p).n; }
func f(c: bool): void {
    let p: P = P { s: stringOf("abc"), n: 3 };
    let q: Q = Q { p: P { s: stringOf("de"), n: 4 }, a: [stringOf("h0"), stringOf("h1")] };
    println($"{f1(c, p)} {f2(c, p)} {f3(c, p)} {f4(c, p)} {f5(c, q)} {p.s} {q.p.s}");
}
func main(): i32 { f(yes()); f(no()); return 0; }
"#,
        "3 3 3 3 6 abc de\nP5\nP5\ns6\ni7\nP5\nQ8\nQ9\n2 2 2 5 11 abc de\n",
    );
}

/// A loop evaluates what it iterates once.
#[test]
fn should_make_a_chosen_iterable_once() {
    prints(
        r#"func mk(): String[2] { println("mk"); return [stringOf("s0"), stringOf("s1")]; }
func f(c: bool): void {
    let q: Q = Q { p: P { s: stringOf("p"), n: 1 }, a: [stringOf("h0"), stringOf("h1")] };
    for (borrow x in c ? Q { p: mkP(1), a: mk() }.a : q.a) { println(x); }
    for (borrow x in c ? q.a : mkQ(2).a) { println(x); }
    println(q.a[0]);
}
func main(): i32 { f(yes()); f(no()); return 0; }
"#,
        "P1\nmk\ns0\ns1\nh0\nh1\nh0\nh0\nh1\nQ2\na\nb\nh0\n",
    );
}

/// A loop that writes the elements of an array cannot keep a view of a value
/// it makes in the round: the value ends with the statement, whether the view
/// is stored alone or inside a literal.
#[test]
fn should_refuse_a_view_of_a_new_value_that_outlives_its_round() {
    for (extent, start, store) in [
        ("[1]", r#"["w"]"#, "row = mkP(1).s;"),
        ("[1][1]", r#"[["w"]]"#, "row = [mkP(1).s];"),
        ("[2][1]", r#"[["w"], ["x"]]"#, "row = [mkP(1).s];"),
        ("[1][2]", r#"[["w", "x"]]"#, r#"row = ["y", mkP(1).s];"#),
        ("[1][1]", r#"[["w"]]"#, "row = yes() ? [mkP(1).s] : [\"z\"];"),
    ] {
        is_refused(
            &format!(
                "func main(): i32 {{ let outer: str{extent} = {start}; for (borrow row in outer) {{ {store} }} println(\"end\"); return i32(len(outer)) - 1; }}\n"
            ),
            "E10030",
        );
    }
    // The array of the caller or of the module outlives the function.
    for program in [
        "func f(borrow outer: str[1][1]): void { for (borrow row in outer) { row = [mkP(1).s]; } }\nfunc main(): i32 { let o: str[1][1] = [[\"w\"]]; f(borrow o); return i32(len(o[0][0])); }\n",
        "let outer: str[1][1] = [[\"w\"]];\nfunc main(): i32 { for (borrow row in outer) { row = [mkP(1).s]; } return i32(len(outer[0][0])); }\n",
    ] {
        let scratch = ScratchDir::new();
        std::fs::write(scratch.0.join("main.clo"), format!("{PRELUDE}{program}")).expect("write the program");
        let output = Command::new(env!("CARGO_BIN_EXE_clc")).args(["--profile", "host", "-o", "out.c", "main.clo"]).current_dir(&scratch.0).output().expect("run");
        assert_eq!(output.status.code(), Some(1), "{program}\n{}", String::from_utf8_lossy(&output.stderr));
    }
    prints(
        r#"func fixed(): static str { return "static"; }
func main(): i32 {
    let keep: String = ns(1);
    let outer: str[2][1] = [["w"], ["x"]];
    for (borrow row in outer) { row = [keep]; }
    println($"{outer[0][0]} {outer[1][0]}");
    for (borrow row in outer) { row = [fixed()]; }
    println($"{outer[0][0]} {outer[1][0]}");
    for (borrow row in outer) { row = [mkP(2).s]; println(row[0]); }
    return 0;
}
"#,
        "s1\nt1 t1\nstatic static\nP2\np2\nP2\np2\n",
    );
}

/// A `volatile` value that fills an array is read once, before the elements
/// are stored.
#[test]
fn should_read_a_volatile_fill_once() {
    let scratch = ScratchDir::new();
    let dir = scratch.0.as_path();
    let source = "module m;\nvolatile let ticks: i32 = 7;\nfunc fill(): i32 { let a: i32[3] = [; ticks]; return a[0] + a[1] + a[2]; }\nfunc main(): i32 { return fill() - 21; }\n";
    std::fs::write(dir.join("main.clo"), source).expect("write the program");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o", "out.c", "main.clo"])
        .current_dir(dir)
        .output()
        .expect("run the compiler");
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
    let emitted = std::fs::read_to_string(dir.join("out.c")).expect("read the C");
    let start = emitted.rfind("cl_m_fill(void)\n{").expect("the function is emitted");
    let body = &emitted[start..start + emitted[start..].find("\n}").expect("the function ends")];
    let statements: Vec<_> = body.lines().filter(|line| line.contains("ticks") && !line.starts_with('#')).collect();
    assert_eq!(statements.len(), 1, "one statement reads the value:\n{body}");
    assert_eq!(statements[0].matches("ticks").count(), 1, "it reads the value once:\n{body}");
    let position = body.find("ticks").expect("the read");
    assert!(!body[..position].contains("a[0] ="), "the read comes before the first store:\n{body}");
    assert!(!statements[0].contains("for ("), "the read does not stand in a loop:\n{body}");
}
