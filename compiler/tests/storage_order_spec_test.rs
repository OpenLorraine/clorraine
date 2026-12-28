//! Specification tests for the order of reads, moves and stores that share
//! storage.
//!
//! Operands run from left to right, an element's base before its index, and a
//! store's target before its value; the value is complete before the store
//! changes anything (chapter 4 sections 3 and 4). A `take` argument has left its
//! place when the function runs (chapter 3). Array literals are stored element by
//! element and moves empty their source, so these programs check that no element
//! reads what an earlier one stored, that no value is released twice, and that no
//! access goes through a pointer that a later operand changed.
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
        let path = std::env::temp_dir().join(format!("clc-storage-order-{}-{sequence}", std::process::id()));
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
import { Array, arrayNew, slice } from std.mem;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
func yes(): bool { return true; }
func plus(s: String): String { return stringOf($"{s}+"); }
"#;

/// Arrays of numbers and the ways to read one.
const NUMBERS: &str = r#"struct N { v: i32[2]; k: i32; }
struct M { r: i32[2][2]; }
struct F { p: raw i32; }
let g: i32[2] = [1, 2];
let gp: raw i32 = null;
func hold(p: raw i32): void { gp = p; }
func rv(v: i32[]): i32[] { return v; }
func first(v: i32[]): i32 { return v[0]; }
func fp(p: raw i32): i32 { return unsafe p[0]; }
func ff(f: F): i32 { return unsafe f.p[0]; }
func fg(): i32 { return g[0]; }
func fh(): i32 { let p: raw i32 = gp; return unsafe p[0]; }
func vw(s: String): str { return s; }
func byte(t: str): i32 { return i32(t[0]); }
"#;

/// Pointers to structs, and functions that point them at something else.
const POINTERS: &str = r#"struct D { n: i32; a: i32[2]; s: String[2]; next: raw D; }
let gp: raw D = null;
let gi: raw i32 = null;
func mv(p: raw D): i32 { gp = p; return 0; }
func mvi(p: raw i32): i32 { gi = p; return 0; }
func lend(s: String): String { return stringOf($"<{s}>"); }
func mk(k: i32): D { return D { n: k, a: [k, k + 1], s: [stringOf($"s{k}"), stringOf($"t{k}")], next: null }; }
func cut(p: raw D): i32 { unsafe { (*p).next = null; } return 1; }
"#;

/// Volatile and large arrays, and functions that store into what they are lent or
/// captured.
const SHARED: &str = r#"struct R { ra: u16; rb: u16; rc: u16[4]; }
struct Cfg { fill: u8; k: i32; }
struct O { s: String; v: i32[2]; }
volatile let va: u16[4] = [1, 2, 3, 4];
let scr: u8[9000] = [; 0];
let big: i32[2] = [1, 2];
func mk(t: str): P { return P { s: stringOf(t), n: 0 }; }
func three(p: raw P): i32 { unsafe { (*p).s = stringOf("two"); } return 3; }
func fa(borrow a: i32[2], p: raw i32): i32 { unsafe { a = [5, p[0]]; } return a[1]; }
func fo(borrow o: O, p: raw i32): void { unsafe { o.v = [5, p[0]]; } }
func call<F: func(): void>(f: F): void { f(); }
func eatP(take p: P): i32 { println($"eat {p.s} {p.n}"); return p.n; }
"#;

/// Structs and arrays that own text, and functions that take, lend or change them.
const ARMS: &str = r#"struct T { p: P; k: i32; }
struct N { n: i32; m: i32; }
struct TN { p: N; k: i32; }
struct Hs { r: String[2]; n: i32; }
struct A { xs: String[2]; n: i32; }
func own(k: i32): String { return stringOf($"o{k}"); }
func bump(borrow v: P): i32 { v.n = v.n + 1; return v.n; }
func mt(): T { return T { p: P { s: own(9), n: 9 }, k: 9 }; }
func swap(borrow s: String[]): String { s[0] = stringOf("two"); return stringOf("three"); }
func grow(borrow s: Hs): String { s.r[0] = plus(s.r[0]); return stringOf("g"); }
func eatT(take t: T): i32 { println($"{t.p.n} {t.k}"); return t.k; }
func id(take s: String): String { return s; }
func tk(take s: String): bool { println($"tk {s}"); return true; }
"#;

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

/// An element of a literal reads the array that the literal replaces: by a slice,
/// a pointer, a function, or the module.
#[test]
fn should_compute_a_literal_before_its_first_element_is_stored() {
    for (body, expected) in [
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, rv(slice(a, 0, 2))[0]]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, w[0]]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, first(w)]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, first(slice(a, 0, 2))]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, p[0]]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, *p]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, fp(p)]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, ff(f)]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, fh()]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, (*pa)[0]]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, f.p[0]]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = yes() ? [5, w[0]] : [7, 8]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, rv(w)[i]]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, w[0] + 0]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; *pa = [5, a[0]]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; *pa = [5, w[0]]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; a = [5, yes() ? w[0] : 9]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); let i: i32 = 0; unsafe { hold(&a[0]); let p: raw i32 = &a[0]; let pa = &a; let f: F = F { p: &a[0] }; (*pa) = [5, (*pa)[0]]; } println($"{a[0]} {a[1]}");"#, "5 1"),
        (r#"let n: N = N { v: [1, 2], k: 3 }; let w: i32[] = slice(n.v, 0, 2); n = N { v: [5, w[0]], k: w[1] }; println($"{n.v[0]} {n.v[1]} {n.k}");"#, "5 1 2"),
        (r#"let n: N = N { v: [1, 2], k: 3 }; let w: i32[] = slice(n.v, 0, 2); n.v = [5, w[0]]; println($"{n.v[0]} {n.v[1]}");"#, "5 1"),
        (r#"let r: i32[2][2] = [[1, 2], [3, 4]]; let w: i32[] = slice(r[1], 0, 2); r[1] = [5, w[0]]; println($"{r[1][0]} {r[1][1]}");"#, "5 3"),
        (r#"let r: i32[2][2] = [[1, 2], [3, 4]]; let w: i32[] = slice(r[1], 0, 2); let i: i32 = 1; r[i] = [5, w[0]]; println($"{r[1][0]} {r[1][1]}");"#, "5 3"),
        (r#"let r: i32[2][2] = [[1, 2], [3, 4]]; let w: i32[] = slice(r[1], 0, 2); r = [[5, w[0]], [6, w[0]]]; println($"{r[0][1]} {r[1][0]} {r[1][1]}");"#, "3 6 3"),
        (r#"let n: N = N { v: [1, 2], k: 3 }; let w: i32[] = slice(n.v, 0, 2); n = yes() ? N { v: [5, w[0]], k: w[1] } : N { v: [1, 1], k: 1 }; println($"{n.v[0]} {n.v[1]} {n.k}");"#, "5 1 2"),
        (r#"g = [5, fg()]; println($"{g[0]} {g[1]}");"#, "5 1"),
        (r#"g = [5, g[0]]; println($"{g[0]} {g[1]}");"#, "5 1"),
        (r#"let m: M = M { r: [[1, 2], [3, 4]] }; for (borrow v in m.r) { v = [5, first(slice(v, 0, 2))]; } println($"{m.r[0][1]} {m.r[1][1]}");"#, "1 3"),
    ] {
        prints(&format!("{NUMBERS}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// The same for elements that own text, and the first value of a local, which
/// has nothing to read.
#[test]
fn should_keep_owned_elements_until_the_literal_is_complete() {
    for (body, expected) in [
        (r#"let a: P[2] = [P { s: stringOf("ab"), n: 1 }, P { s: stringOf("cd"), n: 2 }]; a = [P { s: stringOf("zz"), n: i32(vw(a[0].s)[0]) }, P { s: stringOf("y"), n: byte(vw(a[1].s)) }]; println($"{a[0].s} {a[0].n} {a[1].s} {a[1].n}");"#, "zz 97 y 99"),
        (r#"let a: P[2] = [P { s: stringOf("ab"), n: 1 }, P { s: stringOf("cd"), n: 2 }]; let v: str = a[0].s; a = [P { s: stringOf("zz"), n: i32(v[0]) }, P { s: stringOf("y"), n: byte(v) }]; println($"{a[0].s} {a[0].n} {a[1].s} {a[1].n}");"#, "zz 97 y 97"),
        (r#"let s: String = stringOf("own"); let a: P[1] = [P { s: stringOf("x"), n: i32(len(vw(s))) }]; let b: P[1] = [P { s: stringOf("x"), n: i32(vw(s)[0]) }]; println($"{a[0].n} {b[0].n}");"#, "3 111"),
        (r#"let k: i32 = 0; for (let i: i32 = 0; i < 3; i++) { let s: String = stringOf("own"); let b: P[1] = [P { s: stringOf("x"), n: i32(vw(s)[0]) }]; k = k + b[0].n; } println($"{k}");"#, "333"),
        (r#"let a: String[2] = [stringOf("ab"), stringOf("cd")]; let w: String[] = slice(a, 0, 2); a = [stringOf(w[1]), stringOf(w[0])]; println($"{a[0]} {a[1]}");"#, "cd ab"),
        (r#"let a: P[1] = [P { s: stringOf("ab"), n: 1 }]; a = [P { s: stringOf("zz"), n: i32(vw(a[0].s)[0]) }]; println($"{a[0].s} {a[0].n}");"#, "zz 97"),
    ] {
        prints(&format!("{NUMBERS}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// The index points the base at something else: the access, a read or a store,
/// still reaches what the base named.
#[test]
fn should_read_the_pointer_of_an_element_before_its_index() {
    for (access, expected) in [
        (r#"gp.a[mv(&w)] = 5;"#, "5 2 s1 3 4 s3"),
        (r#"(*gp).a[mv(&w)] = 5;"#, "5 2 s1 3 4 s3"),
        (r#"gp.a[mv(&w)] += 5;"#, "6 2 s1 3 4 s3"),
        (r#"gp.a[mv(&w)]++;"#, "2 2 s1 3 4 s3"),
        (r#"gp.s[mv(&w)] = stringOf("n");"#, "1 2 n 3 4 s3"),
        (r#"gi[mvi(&w.a[0])] = 5;"#, "5 2 s1 3 4 s3"),
        (r#"p.next.a[cut(p)] = 5;"#, "1 2 s1 3 5 s3"),
        (r#"p.next.a[cut(p)]++;"#, "1 2 s1 3 5 s3"),
        (r#"(*(*p).next).a[cut(p)] += 2;"#, "1 2 s1 3 6 s3"),
        (r#"w.n = gp.a[mv(&w)]; w.a[1] = w.n;"#, "1 2 s1 3 1 s3"),
        (r#"let k: i32 = (*gp).a[mv(&w)]; w.a[1] = k;"#, "1 2 s1 3 1 s3"),
        (r#"w.a[1] = gi[mvi(&w.a[0])];"#, "1 2 s1 3 1 s3"),
        (r#"w.a[1] = gp.a[mv(&w)] + gp.a[0];"#, "1 2 s1 3 4 s3"),
        (r#"w.a[1] = p.next.a[cut(p) - 1];"#, "1 2 s1 3 3 s3"),
        (r#"if (gp.a[mv(&w)] == 1) { w.a[1] = 9; }"#, "1 2 s1 3 9 s3"),
        (r#"w.a[1] = *(gi + mvi(&w.a[0]));"#, "1 2 s1 3 1 s3"),
        (r#"gp.a[mv(&w)] = gp.a[1];"#, "4 2 s1 3 4 s3"),
    ] {
        let body = format!("let v: D = mk(1); let w: D = mk(3); unsafe {{ gp = &v; gi = &v.a[0]; v.next = &w; let p: raw D = &v; {access} }} println($\"{{v.a[0]}} {{v.a[1]}} {{v.s[0]}} {{w.a[0]}} {{w.a[1]}} {{w.s[0]}}\");");
        prints(&format!("{POINTERS}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// Volatile arrays, arrays larger than a stack, lent and captured arrays, and
/// literals that a condition chooses.
#[test]
fn should_compute_a_literal_first_wherever_it_is_stored() {
    for (body, expected) in [
        (r#"let q: u16[2] = [7, 6]; unsafe { let p: raw u16 = &q[0]; va = [va[1], va[0], p[0], p[1]]; } println($"{va[0]} {va[1]} {va[2]} {va[3]}");"#, "2 1 7 6"),
        (r#"let q: u16[3] = [7, 6, 3]; unsafe { let p: raw u16 = &q[0]; va = [; p[2]]; } println($"{va[0]} {va[3]}");"#, "3 3"),
        (r#"let q: u16[3] = [1, 2, 3]; unsafe { let p: raw u16 = &q[0]; va = yes() ? [p[1], p[0], 9, 9] : [0, 0, 0, 0]; } println($"{va[0]} {va[1]}");"#, "2 1"),
        (r#"let c: Cfg = Cfg { fill: 7, k: 1 }; unsafe { let p: raw Cfg = &c; scr = [; p.fill]; scr = [1, p.fill; scr[2]]; } println($"{scr[0]} {scr[1]} {scr[8999]}");"#, "1 7 7"),
        (r#"let a: i32[40] = [8; 3]; let w: i32[] = slice(a, 0, 40); a = [w[1], w[0]; w[0]]; println($"{a[0]} {a[1]} {a[2]} {a[39]}");"#, "3 8 8 8"),
        (r#"let v: P = mk("a"); unsafe { let p: raw P = &v; let t: P = yes() ? P { s: (*p).s, n: three(p) } : mk("n"); println($"{t.s} {t.n} {(*p).s}"); }"#, "a 3 two"),
        (r#"let v: P = mk("a"); unsafe { let p: raw P = &v; let k: bool = yes() && eatP(P { s: (*p).s, n: three(p) }) == 3; println($"{k} {(*p).s}"); }"#, "eat a 3|true two"),
        (r#"let v: P = mk("a"); unsafe { let p: raw P = &v; let t: P[2] = yes() ? [P { s: (*p).s, n: three(p) }, mk("k")] : [mk("n"), mk("m")]; println($"{t[0].s} {(*p).s}"); }"#, "a two"),
        (r#"let a: i32[2] = [1, 2]; let r: i32 = 0; unsafe { r = fa(borrow a, &a[0]); } let o: O = O { s: stringOf("s"), v: [1, 2] }; unsafe { fo(borrow o, &o.v[0]); } println($"{r} {o.v[0]} {o.v[1]}");"#, "1 5 1"),
        (r#"let a: i32[2] = [1, 2]; let w: i32[] = slice(a, 0, 2); call([borrow a, w]() => { a = [5, w[0]]; }); println($"{a[0]} {a[1]}");"#, "5 1"),
    ] {
        prints(&format!("{SHARED}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// An arm runs its operands in order too, an element of a row is read, lent and
/// moved in place, and an element taken through a pointer leaves it.
#[test]
fn should_run_the_operands_of_a_chosen_literal_in_order() {
    for (body, expected) in [
        (r#"let v: P = P { s: own(0), n: 1 }; let t: T = yes() ? T { p: P { s: own(1), n: v.n }, k: bump(borrow v) } : mt(); println($"{t.p.n} {t.k}");"#, "1 2"),
        (r#"let v: P = P { s: own(0), n: 1 }; let t: P[2] = yes() ? [P { s: own(1), n: v.n }, P { s: own(2), n: bump(borrow v) }] : [P { s: own(3), n: 3 }, P { s: own(4), n: 4 }]; println($"{t[0].n} {t[1].n}");"#, "1 2"),
        (r#"let v: P = P { s: own(0), n: 1 }; let t: i32[2] = yes() ? [v.n, bump(borrow v)] : [0, 0]; println($"{t[0]} {t[1]}");"#, "1 2"),
        (r#"let v: P = P { s: own(0), n: 1 }; let t: TN = yes() ? TN { p: N { n: v.n, m: 3 }, k: bump(borrow v) } : TN { p: N { n: 0, m: 0 }, k: 0 }; println($"{t.p.n} {t.k}");"#, "1 2"),
        (r#"let v: P = P { s: own(0), n: 1 }; let b: bool = yes() && eatT(T { p: P { s: own(1), n: v.n }, k: bump(borrow v) }) == 2; println($"{b}");"#, "1 2|true"),
        (r#"let v: P = P { s: own(0), n: 1 }; let t: i32[2][2] = yes() ? [[v.n, 5], [bump(borrow v), v.n]] : [[0, 0], [0, 0]]; println($"{t[0][0]} {t[1][0]} {t[1][1]}");"#, "1 2 2"),
        (r#"let r: String[2][2] = [[own(1), own(2)], [own(3), own(4)]]; r[1][0] = yes() ? plus(r[1][0]) : stringOf("x"); let h: Hs[2] = [Hs { r: [own(5), own(6)], n: 1 }, Hs { r: [own(7), own(8)], n: 2 }]; let g: String = yes() ? grow(borrow h[1]) : stringOf("x"); h[1].r[1] = yes() ? plus(h[1].r[0]) : stringOf("n"); println($"{r[1][0]} {g} {h[1].r[0]} {h[1].r[1]}");"#, "o3+ g o7+ o7++"),
        (r#"let x: A = A { xs: [own(1), own(2)], n: 1 }; unsafe { let p: raw A = &x; let i: i32 = 1; let t: String = yes() ? id((*p).xs[0]) : stringOf("n"); if (yes() && tk((*p).xs[i])) { println("y"); } println($"{t} {len((*p).xs[0])} {len((*p).xs[1])}"); }"#, "tk o2|y|o1 0 0"),
        (r#"let x: A = A { xs: [own(1), own(2)], n: 1 }; unsafe { let p: raw A = &x; let t: P = yes() ? P { s: (*p).xs[0], n: 1 } : P { s: own(8), n: 8 }; let q: String[1] = yes() ? [(*p).xs[1]] : [own(9)]; println($"{t.s} {q[0]} {len((*p).xs[0])} {len((*p).xs[1])}"); }"#, "o1 o2 0 0"),
    ] {
        prints(&format!("{ARMS}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// The literal reads the array that the loop runs over by its own name.
#[test]
fn should_store_a_literal_into_the_element_that_a_loop_names() {
    for (program, expected) in [
        (r#"func main(): i32 { let r: i32[2][2] = [[1, 2], [3, 4]]; for (borrow e in r) { e = [9, r[1][0]]; } println($"{r[0][1]} {r[1][1]}"); return 0; }"#, "3 3"),
        (r#"func same(k: i32): i32 { return k; }
func main(): i32 { let r: i32[2][2] = [[1, 2], [3, 4]]; for (borrow e in r) { e = [same(9), r[1][0]]; } println($"{r[0][1]} {r[1][1]}"); return 0; }"#, "3 3"),
        (r#"struct N { v: i32[2]; k: i32; }
func main(): i32 { let a: N[1] = [N { v: [1, 2], k: 3 }]; for (borrow e in a) { e.v = [9, a[0].v[0]]; } println($"{a[0].v[1]}"); return 0; }"#, "1"),
        (r#"func call<F: func(i32): void>(f: F, k: i32): void { f(k); }
func main(): i32 { let r: i32[2][2] = [[1, 2], [3, 4]]; call([borrow r](k: i32) => { for (borrow e in r) { e = [9, r[k][0]]; } }, 1); println($"{r[0][1]} {r[1][1]}"); return 0; }"#, "3 3"),
        (r#"struct Q { x: i32; y: i32; }
func main(): i32 { let a: Q[1] = [Q { x: 1, y: 2 }]; for (borrow e in a) { e = Q { y: 9, x: a[0].y }; } println($"{a[0].x}"); return 0; }"#, "2"),
        (r#"struct N { v: i32[2]; k: i32; }
func main(): i32 { let a: N[1] = [N { v: [1, 2], k: 3 }]; for (borrow e in a) { e = N { v: [9, 8], k: a[0].v[0] }; } println($"{a[0].k}"); return 0; }"#, "1"),
    ] {
        prints(&format!("{program}\n"), expected);
    }
}

/// The callee reaches the place through the receiver of a dot call, a pointer to
/// a field, another argument that runs first, a writable lend, a slice or the
/// collection itself.
#[test]
fn should_empty_the_place_of_a_taken_value_before_the_call() {
    for (program, expected) in [
        (r#"struct A { xs: String[2]; n: i32; }
func mka(): A { return A { xs: [stringOf("x"), stringOf("y")], n: 1 }; }
func h(take a: String): String { return a; }
func main(): i32 { let x: A = mka(); unsafe { let p: raw A = &x; let t: String = h((*p).xs[1]); println(t); println($"{len((*p).xs[1])}"); } return 0; }"#, "y|0"),
        (r#"func sw(take a: String, p: raw String): String { unsafe { *p = stringOf("two"); } return a; }
func main(): i32 { let v: P = P { s: stringOf("a"), n: 1 }; unsafe { let p: raw String = &v.s; let t: String = sw(v.s, p); println($"{t} {*p}"); } return 0; }"#, "a two"),
        (r#"func ch(p: raw P): i32 { unsafe { (*p).s = stringOf("two"); } return 1; }
func f(take a: String, k: i32): String { return a; }
func main(): i32 { let v: P = P { s: stringOf("a"), n: 1 }; unsafe { let p: raw P = &v; let t: String = f((*p).s, ch(p)); println($"{t} {(*p).s}"); } return 0; }"#, "a two"),
        (r#"func sw(p: raw P, take a: String): String { unsafe { (*p).s = stringOf("two"); } return a; }
func main(): i32 { let v: P = P { s: stringOf("a"), n: 1 }; unsafe { let p: raw P = &v; let t: String = p.sw((*p).s); println($"{t} {(*p).s}"); } return 0; }"#, "a two"),
        (r#"func swap(p: raw P, take s: String): String { unsafe { (*p).s = stringOf("two"); } return s; }
func main(): i32 { let v: P = P { s: stringOf("one"), n: 1 }; unsafe { let p: raw P = &v; let t: String = p.swap((*p).s); println(t); } println(v.s); return 0; }"#, "one|two"),
        (r#"func swap(p: raw P, take s: String): String { unsafe { (*p).s = stringOf("two"); } return s; }
func main(): i32 { let v: P = P { s: stringOf("one"), n: 1 }; let p: raw P = null; unsafe { p = &v; } let t: String = p.swap(take v.s); v.s = stringOf("six"); println($"{t} {v.s}"); return 0; }"#, "one six"),
        (r#"func swap(p: raw P, take s: String): String { unsafe { (*p).s = stringOf("two"); } return s; }
func main(): i32 { let v: P = P { s: stringOf("one"), n: 1 }; unsafe { let p: raw P = &v; let t: String = swap(p, (*p).s); println(t); } println(v.s); return 0; }"#, "one|two"),
        (r#"func put(take s: String, borrow v: P): void { v.s = stringOf($"{s}+"); }
func main(): i32 { let v: P = P { s: stringOf("one"), n: 1 }; unsafe { let p: raw P = &v; put((*p).s, borrow *p); } println(v.s); return 0; }"#, "one+"),
        (r#"func put(take s: String, borrow v: P): void { v.s = stringOf($"{s}+"); }
func main(): i32 { let v: P = P { s: stringOf("one"), n: 1 }; unsafe { let p: raw P = &v; put((*p).s, borrow v); } println(v.s); return 0; }"#, "one+"),
        (r#"func put(take s: String, borrow w: String[]): void { w[0] = stringOf($"{s}+"); }
func main(): i32 { let a: String[2] = [stringOf("a"), stringOf("b")]; unsafe { let p: raw String = &a[0]; put(*p, borrow slice(a, 0, 2)); } println(a[0]); return 0; }"#, "a+"),
        (r#"func main(): i32 { let xs: Array<String> = arrayNew<String>(); xs.push(stringOf("one")); unsafe { let p: raw String = &xs.get(0)[0]; xs.push(*p); } println(xs.get(1)[0]); return 0; }"#, "one"),
        (r#"func main(): i32 { let xs: Array<String> = arrayNew<String>(); xs.push(stringOf("one")); unsafe { let p: raw String = &xs.get(0)[0]; xs.set(0, *p); } println(xs.get(0)[0]); return 0; }"#, "one"),
    ] {
        prints(&format!("{program}\n"), expected);
    }
}

/// A part that a literal takes through a pointer leaves its place there, before a
/// later field runs.
#[test]
fn should_move_a_part_into_a_literal_where_it_is_read() {
    for (program, expected) in [
        (r#"struct A { xs: String[2]; n: i32; }
func mka(): A { return A { xs: [stringOf("x"), stringOf("y")], n: 1 }; }
func main(): i32 { let x: A = mka(); unsafe { let p: raw A = &x; let t: P = P { s: (*p).xs[1], n: 1 }; println(t.s); } return 0; }"#, "y"),
        (r#"func ch(p: raw P): i32 { unsafe { (*p).s = stringOf("two"); } return 1; }
func main(): i32 { let v: P = P { s: stringOf("a"), n: 1 }; unsafe { let p: raw P = &v; let w: P = P { s: (*p).s, n: ch(p) }; println($"{w.s} {(*p).s}"); } return 0; }"#, "a two"),
    ] {
        prints(&format!("{program}\n"), expected);
    }
}

/// The destination is an element of a slice, whose array the function reaches by a
/// pointer.
#[test]
fn should_store_through_a_slice_what_a_function_computed() {
    for (program, expected) in [
        (r#"struct A { xs: String[2]; n: i32; }
func g(p: raw P): P { unsafe { (*p).s = stringOf("two"); } return P { s: stringOf("b"), n: 2 }; }
func main(): i32 { let a: P[1] = [P { s: stringOf("a"), n: 1 }]; let i: i32 = 0; let w: P[] = slice(a, 0, 1); unsafe { w[i] = g(&a[0]); } println(a[0].s); return 0; }"#, "b"),
        (r#"func change(p: raw String): String { unsafe { *p = stringOf("two"); } return stringOf("three"); }
func main(): i32 { let a: String[2] = [stringOf("a"), stringOf("b")]; unsafe { let p: raw String = &a[0]; let w: String[] = slice(a, 0, 2); w[0] = change(p); } println(a[0]); return 0; }"#, "three"),
        (r#"func change(p: raw String): String { unsafe { *p = stringOf("two"); } return stringOf("three"); }
func main(): i32 { let xs: Array<String> = arrayNew<String>(); xs.push(stringOf("a")); unsafe { let p: raw String = &xs.get(0)[0]; let w: String[] = xs.get(0); w[0] = yes() ? change(p) : stringOf("x"); } println(xs.get(0)[0]); return 0; }"#, "three"),
        (r#"func change(p: raw String): String { unsafe { *p = stringOf("two"); } return stringOf("three"); }
func set(take w: String[], p: raw String): void { unsafe { w[0] = change(p); } }
func main(): i32 { let a: String[2] = [stringOf("a"), stringOf("b")]; unsafe { let p: raw String = &a[0]; set(slice(a, 0, 2), p); } println(a[0]); return 0; }"#, "three"),
        (r#"let gs: raw String = null;
func text(): String { return unsafe stringOf($"{*gs}+"); }
func main(): i32 { let a: String[2] = [stringOf("a"), stringOf("b")]; let i: i32 = 0; unsafe { gs = &a[0]; } let w: String[] = slice(a, 0, 2); w[i] = text(); println(a[0]); return 0; }"#, "a+"),
        (r#"let gs: raw String = null;
func text(): String { unsafe { *gs = stringOf("two"); } return stringOf("three"); }
func main(): i32 { let a: String[2] = [stringOf("a"), stringOf("b")]; let i: i32 = 0; unsafe { gs = &a[0]; } let w: String[] = slice(a, 0, 2); w[i] = text(); println(a[0]); return 0; }"#, "three"),
        (r#"func change(p: raw String): String { unsafe { *p = stringOf("two"); } return stringOf("three"); }
func set(borrow w: String[], p: raw String): void { unsafe { w[0] = change(p); } }
func main(): i32 { let a: String[2] = [stringOf("a"), stringOf("b")]; unsafe { let p: raw String = &a[0]; set(borrow slice(a, 0, 2), p); } println(a[0]); return 0; }"#, "three"),
    ] {
        prints(&format!("{program}\n"), expected);
    }
}

/// The value comes from a lambda that captured a pointer to the destination, or
/// that changes the target's slice or a pointer in a struct.
#[test]
fn should_know_that_a_lambda_can_hold_a_pointer() {
    for (program, expected) in [
        (r#"func fill<F: func(): P>(p: raw P, f: F): void { unsafe { *p = f(); } }
func main(): i32 { let v: P = P { s: stringOf("a"), n: 1 }; unsafe { let p: raw P = &v; fill(p, [p]() => { unsafe { (*p).s = stringOf("two"); } return P { s: stringOf("b"), n: 2 }; }); } println(v.s); return 0; }"#, "b"),
        (r#"func fill<F: func(): String>(borrow v: P, f: F): void { v.s = f(); }
func main(): i32 { let v: P = P { s: stringOf("a"), n: 1 }; unsafe { let p: raw P = &v; fill(borrow v, [p]() => { unsafe { return plus((*p).s); } }); } println(v.s); return 0; }"#, "a+"),
        (r#"func run<F: func(): String>(f: F): String { return f(); }
func main(): i32 { let a: String[1] = [stringOf("a")]; let b: String[1] = [stringOf("b")]; let w: String[] = slice(a, 0, 1); w[0] = run([borrow w, borrow b]() => { w = slice(b, 0, 1); return stringOf("n"); }); println($"{a[0]} {b[0]}"); return 0; }"#, "n b"),
        (r#"struct D { p: raw i32; }
struct E { d: D; }
func ch(q: raw D, p: raw i32): i32 { unsafe { (*q).p = p; } return 5; }
func main(): i32 { let x: i32 = 1; let y: i32 = 2; unsafe { let e: E = E { d: D { p: &x } }; let q: raw D = &e.d; *e.d.p += ch(q, &y); } println($"{x} {y}"); return 0; }"#, "6 2"),
    ] {
        prints(&format!("{program}\n"), expected);
    }
}
