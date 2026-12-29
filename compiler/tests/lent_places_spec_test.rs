//! Specification tests for what an address and a view point into.
//!
//! `&place` is the address of that place, and a view of a fixed array lends
//! the array itself (chapter 8): a write through either changes what the
//! program named, and a view that is read later sees later writes. That holds
//! for an element chosen at run time, in a conditional or behind `&&`, and for
//! an array a conditional chose. Each program here writes through such an
//! address or view and prints the array, so a copy shows as the old value.
//!
//! Each case is built for the host with the strict flags and run; with
//! `RDC_ASAN=1` the program runs under AddressSanitizer with leak detection.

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
        let path = std::env::temp_dir().join(format!("clc-lent-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The declarations every program starts with. `at` and `yes` hide their
/// results from the compiler, so an index or a condition is a run-time one.
const PRELUDE: &str = r#"module m;
import { println } from std.io;
import { String, stringOf } from std.text;
import { Array, arrayNew, push, get, slice } from std.mem;
struct Row { xs: i32[3]; n: i32; }
struct Text { ss: String[2]; }
func at(n: i32): i32 { return n; }
func yes(): bool { return true; }
func row(n: i32): Row { return Row { xs: [n, n + 1, n + 2], n: n }; }
func text(n: i32): Text { return Text { ss: [stringOf($"a{n}"), stringOf($"b{n}")] }; }
func nine(borrow v: i32[]): bool { v[0] = 9; return true; }
func fresh(borrow v: String[]): bool { v[0] = stringOf("new"); return true; }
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
    let mut cc = Command::new("cc");
    cc.args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o", "program", "out.c"]);
    if std::env::var_os("RDC_ASAN").is_some_and(|value| value == "1") {
        cc.args(["-fsanitize=address", "-no-pie"]);
    }
    step(&mut cc);
    Command::new(dir.join("program")).env("ASAN_OPTIONS", "detect_leaks=1").output().expect("run the program")
}

/// Runs a program and checks what it prints.
fn prints(body: &str, expected: &str) {
    let output = run(body);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "standard output of\n{body}\n{stderr}");
    assert_eq!(output.status.code(), Some(0), "exit status of\n{body}\n{stderr}");
}

/// The address of an element in an arm of a conditional, or behind `&&`, is
/// the address in the array: of a number, an owned value, a field and an
/// element of a growable array.
#[test]
fn should_take_the_address_of_the_element_in_an_arm() {
    prints(
        r#"func put(p: raw i32, n: i32): bool { unsafe { *p = n; } return true; }
func store<T>(borrow a: Array<T>, take v: T, c: bool): void { unsafe { let z: raw T = c ? &a.get(0)[0] : &a.get(1)[0]; *z = v; } }
let global: i32[3] = [1, 2, 3];
let into: raw i32 = unsafe (at(1) == 1 ? &global[at(1)] : &global[at(2)]);
func main(): i32 {
    let xs: i32[4] = [1, 2, 3, 4];
    let rows: Row[2] = [row(1), row(5)];
    let list: Array<i32> = arrayNew<i32>();
    list.push(1);
    list.push(2);
    let texts: Array<String> = arrayNew<String>();
    texts.push(stringOf("one"));
    texts.push(stringOf("two"));
    let i: i32 = at(1);
    unsafe {
        let x: raw i32 = yes() ? &xs[i] : &xs[i + 1];
        *x = 9;
        let f: raw i32 = yes() ? (!yes() ? &rows[0].n : &rows[i].xs[i]) : &rows[i].n;
        *f = 9;
        let e: raw i32 = yes() ? &list.get(0)[0] : &list.get(1)[0];
        *e = 9;
        if (yes() && put(&list.get(1)[0], 8)) { *into = 9; }
    }
    store<String>(borrow texts, stringOf("new"), yes());
    println($"{xs[0]} {xs[1]} {xs[2]} | {rows[1].xs[1]} {rows[1].n} | {list.get(0)[0]} {list.get(1)[0]} | {texts.get(0)[0]} {texts.get(1)[0]} | {global[1]}");
    return 0;
}
"#,
        "1 9 3 | 9 5 | 9 8 | new two | 9\n",
    );
}

/// The address that a generic function returns, alone or in a struct, is the
/// address of the element.
#[test]
fn should_return_the_address_of_the_element_from_a_generic_function() {
    prints(
        r#"struct P<T> { p: raw T; }
func first<T>(x: T[]): raw T { unsafe { return &x[0]; } }
func item<T>(x: T[], i: i32): raw T { unsafe { return &x[i]; } }
func next<T>(p: raw T): raw T { unsafe { return &p[1]; } }
func boxed<T>(x: T[]): P<T> { unsafe { return P<T> { p: &x[0] }; } }
func either<T>(x: T[], c: bool): raw T { unsafe { return c ? &x[0] : &x[1]; } }
func main(): i32 {
    let xs: i32[2] = [1, 2];
    let texts: Array<String> = arrayNew<String>();
    texts.push(stringOf("one"));
    texts.push(stringOf("two"));
    unsafe {
        println($"{first<i32>(slice(xs, 0, 2)) == &xs[0]} {item<i32>(slice(xs, 0, 2), 1) == &xs[1]} {next<i32>(&xs[0]) == &xs[1]} {boxed<i32>(slice(xs, 0, 2)).p == &xs[0]} {either<i32>(slice(xs, 0, 2), false) == &xs[1]}");
        println($"{*item<String>(texts.get(0), 0)} {*next<String>(&texts.get(0)[0])}");
        *first<i32>(slice(xs, 0, 2)) = 9;
    }
    println($"{xs[0]} {texts.get(0)[0]} {texts.get(1)[0]}");
    return 0;
}
"#,
        "true true true true true\none two\n9 one two\n",
    );
}

/// A view of a row that is chosen at run time lends the row: as an argument,
/// in a condition, behind a pointer, for numbers and for owned values.
#[test]
fn should_view_the_row_that_an_index_names() {
    prints(
        r#"func main(): i32 {
    let m: i32[3][2] = [[1, 2], [3, 4], [5, 6]];
    let rows: Row[2] = [row(1), row(5)];
    let texts: Text[2] = [text(1), text(2)];
    let i: i32 = at(1);
    let first: bool = nine(borrow slice(m[i], 0, 2));
    let second: bool = yes() && nine(borrow slice(rows[i].xs, 1, 3));
    let third: bool = yes() ? nine(borrow slice(rows[i - 1].xs, 2, 3)) : false;
    let fourth: bool = fresh(borrow slice(texts[i].ss, 0, 2)) && fresh(borrow slice(texts[i - 1].ss, 1, 2));
    let k: i32 = 0;
    while (k < 3 && nine(borrow slice(m[k], 1, 2))) { k = k + 1; }
    println($"{m[0][0]} {m[0][1]} {m[1][0]} {m[1][1]} {m[2][1]} | {rows[1].xs[1]} {rows[0].xs[2]} | {texts[1].ss[0]} {texts[1].ss[1]} {texts[0].ss[0]} {texts[0].ss[1]}");
    let more: Row[2] = [row(1), row(5)];
    let later: raw Row = unsafe &more[i];
    let plain: i32[] = slice(more[i].xs, 0, 2);
    let chosen: i32[] = yes() ? slice(more[i].xs, 0, 2) : slice(more[0].xs, 1, 2);
    unsafe { later.xs[0] = 7; }
    println($"{plain[0]} {chosen[0]}");
    return 0;
}
"#,
        "1 9 9 9 9 | 9 9 | new b2 a1 new\n7 7\n",
    );
}

/// A view of an array that a conditional chose lends the chosen array, also
/// when it is a field of a chosen struct and in a generic body.
#[test]
fn should_view_the_array_that_a_conditional_chose() {
    prints(
        r#"func count<T>(borrow m: T[2][2], i: i32, c: bool): i32 { let s: T[] = slice(c ? m[i] : m[0], 0, 2); return i32(len(s)); }
func main(): i32 {
    let m: i32[3][2] = [[1, 2], [3, 4], [5, 6]];
    let t: i32[2] = [7, 8];
    let rows: Row[2] = [row(1), row(5)];
    let other: Row = row(7);
    let texts: Text[2] = [text(1), text(2)];
    let one: Text = text(3);
    let i: i32 = at(1);
    let c: bool = yes();
    let a: bool = nine(borrow slice(c ? m[i] : t, 0, 1));
    let b: bool = nine(borrow slice(!c ? m[i] : t, 1, 2));
    let d: bool = nine(borrow slice(!c ? m[0] : (c ? m[i + 1] : m[i]), 0, 1));
    let e: bool = nine(borrow slice((c ? rows[i] : other).xs, 0, 1)) && nine(borrow slice((!c ? rows[i] : other).xs, 1, 2));
    let f: bool = fresh(borrow slice(c ? texts[i].ss : one.ss, 0, 2)) && fresh(borrow slice((!c ? texts[i] : one).ss, 1, 2));
    println($"{m[1][0]} {t[0]} {t[1]} {m[2][0]} | {rows[1].xs[0]} {other.xs[0]} {other.xs[1]} | {texts[1].ss[0]} {texts[1].ss[1]} {one.ss[0]} {one.ss[1]}");
    let owned: String[2][2] = [[stringOf("a"), stringOf("b")], [stringOf("c"), stringOf("d")]];
    println($"{count<String>(borrow owned, i, c)} {owned[1][0]}");
    return 0;
}
"#,
        "9 7 9 9 | 9 7 9 | new b2 a3 new\n2 c\n",
    );
}

/// The index of a viewed row is read once, before the bounds of the view.
#[test]
fn should_read_the_index_of_a_viewed_row_once_and_first() {
    prints(
        r#"let calls: i32 = 0;
let which: i32 = 0;
func next(): i32 { calls = calls + 1; return calls; }
func move(): usize { which = 5; return 1; }
func main(): i32 {
    let m: i32[3][2] = [[1, 2], [3, 4], [5, 6]];
    let a: bool = nine(borrow slice(m[next()], 0, usize(next())));
    let b: bool = nine(borrow slice(m[which], 0, move()));
    println($"{m[0][0]} {m[1][0]} {m[2][0]} {calls}");
    return 0;
}
"#,
        "9 9 5 2\n",
    );
}

/// An index or a bound that is out of range still stops the program, on the
/// path that is taken only.
#[test]
fn should_stop_at_an_index_or_bound_out_of_range() {
    let head = "func main(): i32 {\n    let m: i32[2][2] = [[1, 2], [3, 4]];\n    let i: i32 = at(5);\n    let c: bool = yes();\n";
    for bad in [
        "unsafe { let z: raw i32 = c ? &m[i][0] : &m[0][0]; *z = 9; }",
        "unsafe { let z: raw i32 = c ? &m[0][i] : &m[0][0]; *z = 9; }",
        "unsafe { let z: raw i32 = c ? (c ? &m[i][at(1)] : &m[1][1]) : &m[0][0]; *z = 9; }",
        "let r: bool = nine(borrow slice(m[i], 0, 1));",
        "let r: bool = nine(borrow slice(m[1], 0, usize(at(3))));",
        "let r: bool = nine(borrow slice(!c ? m[0] : m[i], 0, 1));",
        "let r: bool = c && nine(borrow slice(m[at(1)], 1, usize(at(3))));",
    ] {
        let output = run(&format!("{head}    {bad}\n    println(\"passed\");\n    return 0;\n}}\n"));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "", "{bad} must not pass");
        assert!(String::from_utf8_lossy(&output.stderr).contains("E11211"), "{bad}: {}", String::from_utf8_lossy(&output.stderr));
    }
    prints(&format!("{head}    let r: bool = nine(borrow slice(c ? m[0] : m[i], 0, 1));\n    println($\"{{m[0][0]}}\");\n    return 0;\n}}\n"), "9\n");
}

/// The text of a `static str` never ends, so a function may take an owner and
/// return it in a struct beside one. The result views nothing of the call.
#[test]
fn should_take_an_owner_into_a_struct_with_a_static_text() {
    prints(
        r#"struct Named { tag: static str; name: String; }
func named(take name: String): Named { return Named { tag: "tag", name: name }; }
func made(): Named { return named(stringOf("three")); }
func main(): i32 {
    let first: Named = named(stringOf("one"));
    let two: String = stringOf("two");
    let second: Named = named(take two);
    first = named(stringOf("four"));
    println($"{first.tag} {first.name} {second.name} {made().name}");
    return 0;
}
"#,
        "tag four two three\n",
    );
}
