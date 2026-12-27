//! Specification tests for storage that a store reaches under another name.
//!
//! An assignment evaluates the location of its target, then its value, then
//! releases the old value once and stores the new one (chapters 3 and 4). None of
//! that depends on how the value or the target is spelled. These programs reach
//! the storage of the destination through a raw pointer, by itself, in a struct
//! or in an array; through a pointer that a module-level binding holds; through a
//! writable slice; in a lambda; and in an element loop. A `take` argument is
//! empty when the function runs.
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
        let path = std::env::temp_dir().join(format!("clc-reach-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The declarations every program starts with. `f`, `g`, `of_struct` and
/// `of_array` replace a field of what the pointer they get names.
const PRELUDE: &str = r#"module m;
import { println } from std.io;
import { slice } from std.mem;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
struct C { p: raw P; }
struct X { x: P; xs: String[2]; }
func yes(): bool { return true; }
func mk(t: str): P { return P { s: stringOf(t), n: 1 }; }
func plus(s: String): String { return stringOf($"{s}+"); }
func at(p: raw P): raw P { return p; }
func f(p: raw P): String { unsafe { (*p).s = stringOf("two"); } return stringOf("three"); }
func g(p: raw P): P { unsafe { (*p).s = stringOf("two"); } return mk("three"); }
func of_struct(c: C): P { let p: raw P = c.p; unsafe { (*p).s = stringOf("two"); } return mk("three"); }
func of_array(c: raw P[1]): P { let p: raw P = c[0]; unsafe { (*p).s = stringOf("two"); } return mk("three"); }
func z(borrow s: String[]): String { s[0] = stringOf("two"); return stringOf("three"); }
func rz(s: String[]): String { return plus(s[0]); }
func call<F: func(i32): void>(h: F, i: i32): void { h(i); }
"#;

/// A pointer that the module holds, and functions that read and change what it
/// names.
const MODULE: &str = r#"let gp: raw P = null;
func hold(p: raw P): void { gp = p; }
func text(): String { let p: raw P = gp; return unsafe plus(p.s); }
func swap(): String { let p: raw P = gp; unsafe { (*p).s = stringOf("two"); } return stringOf("three"); }
"#;

/// Pointers that the functions point at something else.
const AIM: &str = r#"struct L { s: String; p: raw P; next: raw L; }
struct Hd { p: raw P; n: i32; }
struct Ar { xs: String[2]; n: i32; v: i32[2]; }
let gh: Hd = Hd { p: null, n: 0 };
let gx: raw Ar = null;
let gl: raw L = null;
func mv(p: raw P): P { gp = p; return mk("n"); }
func mvs(p: raw P): String { gp = p; return stringOf("n"); }
func mvn(p: raw P): i32 { gp = p; return 5; }
func mvh(p: raw P): P { gh.p = p; return mk("n"); }
func mvb(borrow h: Hd, p: raw P): String { h.p = p; return stringOf("n"); }
func mvq<T>(q: raw T, p: T): P { unsafe { *q = p; } return mk("n"); }
func runc<F: func(): String>(f: F): String { return f(); }
func adv(): String { let c: raw L = gl; unsafe { gl = (*c).next; } return stringOf("n"); }
"#;

/// Functions that take a value and change its old storage.
const TAKE: &str = r#"func swap2(take a: String, p: raw P): String { unsafe { (*p).s = stringOf("two"); } return a; }
func swapg(take a: String): String { let p: raw P = gp; unsafe { (*p).s = stringOf("two"); } return a; }
func take3(take a: P, p: raw P): P { unsafe { *p = mk("two"); } return a; }
func dropIt(take a: String): void { }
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

/// The function replaces a field of the destination through the pointer it gets:
/// by itself, in a struct or in an array, computed, or beside a writable lend.
/// The store releases what the function left there.
#[test]
fn should_release_what_a_function_left_through_its_pointer() {
    for (declarations, body, expected) in [
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  p.s = f(p); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  p[0] = g(p); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  q[i] = g(q); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a three b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  q[i].s = f(q); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a three b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  (*p).s = f(p); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  *p = of_struct(C { p: p }); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &v }; *c.p = of_struct(c); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let r: raw P[1] = [&v]; *p = of_array(r); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &a[0] }; a[i] = of_struct(c); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a three b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &v }; v = yes() ? of_struct(c) : mk("n"); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &v }; c.p.s = f(c.p); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let r: raw P = at(&v); v = yes() ? g(r) : mk("n"); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let r: raw P = q + 1; a[1] = yes() ? g(r) : mk("n"); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a three"),
        (r#"func u(borrow a: P[2], p: raw P, i: i32): void { unsafe { a[i] = g(p); } }"#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  u(borrow a, q, 0); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a three b"),
        (r#"func u(borrow v: P, p: raw P): void { unsafe { v.s = f(p); } }"#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  u(borrow v, p); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
    ] {
        prints(&format!("{declarations}\nfunc main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// A writable slice reaches the elements, in safe code.
#[test]
fn should_release_what_a_function_left_through_a_slice() {
    for (declarations, body, expected) in [
        (r#""#, r#"let b: String[2] = [stringOf("a"), stringOf("b")]; b[0] = z(borrow slice(b, 0, 2)); println($"{b[0]} {b[1]}");"#, "three b"),
        (r#""#, r#"let b: String[2] = [stringOf("a"), stringOf("b")]; let w: String[] = slice(b, 0, 2); b[0] = z(borrow w); println($"{b[0]} {b[1]}");"#, "three b"),
        (r#""#, r#"let b: String[2] = [stringOf("a"), stringOf("b")]; let w: String[] = slice(b, 0, 2); b[0] = rz(w); println($"{b[0]} {b[1]}");"#, "a+ b"),
        (r#""#, r#"let b: String[2] = [stringOf("a"), stringOf("b")]; let w: String[] = slice(b, 0, 2); b[0] = yes() ? z(borrow w) : stringOf("n"); println($"{b[0]} {b[1]}");"#, "three b"),
        (r#""#, r#"let b: String[2] = [stringOf("a"), stringOf("b")]; let w: String[] = slice(b, 0, 2); b = [z(borrow w), stringOf("n")]; println($"{b[0]} {b[1]}");"#, "three n"),
        (r#""#, r#"let b: String[2] = [stringOf("a"), stringOf("b")]; let w: String[] = slice(b, 0, 2); w[0] = plus(b[0]); println($"{b[0]} {b[1]}");"#, "a+ b"),
        (r#""#, r#"let b: String[2] = [stringOf("a"), stringOf("b")]; let w: String[] = slice(b, 0, 2); w[0] = z(borrow slice(b, 0, 2)); println($"{b[0]} {b[1]}");"#, "three b"),
    ] {
        prints(&format!("{declarations}\nfunc main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// The value reads the destination through a pointer in a struct or an array, or
/// the destination is behind one.
#[test]
fn should_compute_a_value_that_reads_through_a_pointer_in_a_struct() {
    for (declarations, body, expected) in [
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &v }; v.s = plus(c.p.s); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a+ a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &v }; c.p.s = plus(v.s); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a+ a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &a[0] }; a[i].s = plus(c.p.s); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a+ b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &v }; v = P { s: plus(c.p.s), n: 1 }; } println($"{v.s} {a[0].s} {a[1].s}");"#, "a+ a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: raw P[1] = [&v]; v.s = plus(c[0].s); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a+ a b"),
    ] {
        prints(&format!("{declarations}\nfunc main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// Source and destination are one storage: the value stays.
#[test]
fn should_keep_a_value_stored_into_itself_under_another_name() {
    for (declarations, body, expected) in [
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  p.s = v.s; println($"{(*p).s} {a[0].s} {a[1].s}"); }"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  p[0] = v; println($"{(*p).s} {a[0].s} {a[1].s}"); }"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  p.s = yes() ? v.s : stringOf("n"); println($"{(*p).s} {a[0].s} {a[1].s}"); }"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  *p = yes() ? v : mk("n"); println($"{(*p).s} {a[0].s} {a[1].s}"); }"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  q[i] = *q; } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  v.s = p.s; } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  v = yes() ? *p : mk("n"); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  v.s = yes() ? p.s : stringOf("n"); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  p[0] = yes() ? v : mk("n"); println($"{(*p).s} {a[0].s} {a[1].s}"); }"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &v }; c.p.s = v.s; println($"{(*p).s} {a[0].s} {a[1].s}"); }"#, "a a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  let c: C = C { p: &v }; v = *c.p; } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a b"),
        (r#""#, r#"let w: X = X { x: mk("a"), xs: [stringOf("b"), stringOf("c")] }; unsafe { let p: raw X = &w; p.x = w.x; println($"{(*p).x.s} {(*p).xs[0]} {(*p).xs[1]}"); }"#, "a b c"),
        (r#""#, r#"let w: X = X { x: mk("a"), xs: [stringOf("b"), stringOf("c")] }; unsafe { let p: raw X = &w; p.xs = w.xs; println($"{(*p).x.s} {(*p).xs[0]} {(*p).xs[1]}"); }"#, "a b c"),
        (r#""#, r#"let w: X = X { x: mk("a"), xs: [stringOf("b"), stringOf("c")] }; unsafe { let p: raw X = &w; p.xs = yes() ? w.xs : [stringOf("n"), stringOf("n")]; println($"{(*p).x.s} {(*p).xs[0]} {(*p).xs[1]}"); }"#, "a b c"),
        (r#""#, r#"let w: X = X { x: mk("a"), xs: [stringOf("b"), stringOf("c")] }; unsafe { let p: raw X = &w; p.x = X { x: w.x, xs: [stringOf("n"), stringOf("n")] }.x; println($"{(*p).x.s} {(*p).xs[0]} {(*p).xs[1]}"); }"#, "a b c"),
    ] {
        prints(&format!("{declarations}\nfunc main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// A lambda and an element loop name the array and its element at once.
#[test]
fn should_reach_a_captured_array_and_a_loop_element() {
    for (declarations, body, expected) in [
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  call([borrow a] (i: i32) => { a[i] = P { s: plus(a[1].s), n: 1 }; }, 1); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a b+"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  call([borrow a] (i: i32) => { for (borrow e in a) { e.s = plus(a[0].s); } }, 1); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a+ a++"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  call([borrow a] (i: i32) => { a[i].s = plus(a[1].s); }, 1); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a b+"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0];  for (borrow e in a) { e.s = plus(a[1].s); } } println($"{v.s} {a[0].s} {a[1].s}");"#, "a b+ b+"),
    ] {
        prints(&format!("{declarations}\nfunc main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// A function reads or changes the element or the captured variable through a
/// pointer of the module.
#[test]
fn should_reach_a_loop_element_and_a_captured_variable_through_the_module() {
    for (declarations, body, expected) in [
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0]; hold(&v); call([borrow v] (i: i32) => { v.s = text(); }, 1); } println($"{v.s} {a[0].s} {a[1].s}");"#, "a+ a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0]; hold(&v); call([borrow v] (i: i32) => { v.s = swap(); }, 1); } println($"{v.s} {a[0].s} {a[1].s}");"#, "three a b"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0]; hold(&v); hold(q); for (borrow e in a) { e.s = text(); } } println($"{v.s} {a[0].s} {a[1].s}");"#, "a a+ a++"),
        (r#""#, r#"let v: P = mk("a"); let a: P[2] = [mk("a"), mk("b")]; let i: i32 = 0; unsafe { let p: raw P = &v; let q: raw P = &a[0]; hold(&v); hold(q); for (borrow e in a) { e.s = swap(); } } println($"{v.s} {a[0].s} {a[1].s}");"#, "a two three"),
    ] {
        prints(&format!("{MODULE}{declarations}\nfunc main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// The value points the target's pointer at something else: the store still
/// reaches the storage the target named first.
#[test]
fn should_store_where_the_pointer_named_before_the_value() {
    for (store, expected) in [
        (r#"*gp = mv(&w);"#, "n 1 w 1"),
        (r#"(*gp).s = mvs(&w);"#, "n 1 w 1"),
        (r#"*gh.p = mvh(&w);"#, "n 1 w 1"),
        (r#"gp.s = mvs(&w);"#, "n 1 w 1"),
        (r#"gp.n = mvn(&w);"#, "v 5 w 1"),
        (r#"(*gp).n = mvn(&w);"#, "v 5 w 1"),
        (r#"*gp = yes() ? mv(&w) : mk("o");"#, "n 1 w 1"),
        (r#"gp[0] = mv(&w);"#, "n 1 w 1"),
        (r#"gp[i] = mv(&w);"#, "n 1 w 1"),
        (r#"*gp = P { s: mvs(&w), n: 7 };"#, "n 7 w 1"),
        (r#"*q = mvq(&q, &w);"#, "n 1 w 1"),
        (r#"q.s = runc([borrow q, borrow w]() => { q = &w; return stringOf("n"); });"#, "n 1 w 1"),
        (r#"*q = P { s: runc([borrow q, borrow w]() => { q = &w; return stringOf("n"); }), n: 3 };"#, "n 3 w 1"),
        (r#"*h.p = mvq(&h.p, &w);"#, "n 1 w 1"),
        (r#"h.p.s = mvb(borrow h, &w);"#, "n 1 w 1"),
        (r#"(*(*hp).p).s = mvb(borrow *hp, &w);"#, "n 1 w 1"),
        (r#"hp.p.s = mvb(borrow *hp, &w);"#, "n 1 w 1"),
        (r#"gh.p.s = mvh(&w).s;"#, "n 1 w 1"),
        (r#"gp.n += mvn(&w);"#, "v 6 w 1"),
        (r#"(*gp).n += mvn(&w);"#, "v 6 w 1"),
        (r#"gp[i].s = mvs(&w);"#, "n 1 w 1"),
        (r#"gp.s = $"{mvs(&w)}!";"#, "n! 1 w 1"),
        (r#"*(gp + 0) = mv(&w);"#, "n 1 w 1"),
        (r#"*at(q) = mv(&w);"#, "n 1 w 1"),
        (r#"let z: P = mk("z"); hold(&z); *gp = mv(&w); println(z.s);"#, "n|v 1 w 1"),
        (r#"gp.s = yes() ? mvs(&w) : mvs(&v);"#, "n 1 w 1"),
    ] {
        let body = format!("let v: P = mk(\"v\"); let w: P = mk(\"w\"); let i: i32 = 0; unsafe {{ hold(&v); gh.p = &v; let q: raw P = &v; let h: Hd = Hd {{ p: &v, n: 1 }}; let hp: raw Hd = &h; {store} }} println($\"{{v.s}} {{v.n}} {{w.s}} {{w.n}}\");");
        prints(&format!("{MODULE}{AIM}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
    prints(&format!("{MODULE}{AIM}{}", r#"
func main(): i32 {
    let c: L = L { s: stringOf("c"), p: null, next: null };
    unsafe { let b: L = L { s: stringOf("b"), p: null, next: &c }; let a: L = L { s: stringOf("a"), p: null, next: &b }; gl = &a;
      (*gl).s = adv(); gl.s = adv(); println($"{a.s} {b.s} {c.s}"); }
    let x: Ar = Ar { xs: [stringOf("x"), stringOf("y")], n: 1, v: [1, 2] }; let i: i32 = 1;
    unsafe { gx = &x; gx.xs[i] = nul(); gx = &x; gx.v[i] = nuli(); gx = &x; gx.xs = nula(); gx = &x; (*gx).xs[i] = nul(); gx = &x; (*gx).v[0] += nuli(); }
    println($"{x.xs[0]} {x.xs[1]} {x.v[0]} {x.v[1]}");
    return 0;
}
func nul(): String { gx = null; return stringOf("n"); }
func nuli(): i32 { gx = null; return 9; }
func nula(): String[2] { gx = null; return [stringOf("p"), stringOf("q")]; }
"#), "n n c|p n 10 9");
}

/// A `take` argument has left its place when the function runs, so what the
/// function stores there stays.
#[test]
fn should_empty_a_taken_value_before_the_call() {
    for (body, expected) in [
        (r#"let v: P = mk("a"); unsafe { let p: raw P = &v; let t: String = swap2((*p).s, p); println($"{t} {(*p).s}"); }"#, "a two"),
        (r#"let v: P = mk("a"); let p: raw P = null; unsafe { p = &v; } let t: String = swap2(take v.s, p); v.s = stringOf("six"); println($"{t} {v.s}");"#, "a six"),
        (r#"let v: P = mk("a"); unsafe { hold(&v); } let t: String = swapg(take v.s); v.s = stringOf("six"); println($"{t} {v.s}");"#, "a six"),
        (r#"let v: P = mk("a"); unsafe { let p: raw P = &v; let t: P = take3(*p, p); println($"{t.s} {(*p).s}"); }"#, "a two"),
        (r#"let v: P = mk("a"); unsafe { let p: raw P = &v; let t: P = take3(take v, p); println($"{t.s} {(*p).s}"); }"#, "a two"),
        (r#"let v: P = mk("a"); unsafe { let p: raw P = &v; let t: String = (*p).s.swap2(p); println($"{t} {(*p).s}"); }"#, "a two"),
        (r#"let v: P = mk("a"); for (let i: i32 = 0; i < 3; i++) { unsafe { let p: raw P = &v; let t: String = swap2((*p).s, p); println(t); } } println(v.s);"#, "a|two|two|two"),
        (r#"let v: P = mk("a"); unsafe { let p: raw P = &v; let t: String = yes() && i32(len(swap2((*p).s, p))) == 1 ? stringOf("y") : stringOf("n"); println($"{t} {(*p).s}"); }"#, "y two"),
        (r#"let v: P = mk("a"); unsafe { let p: raw P = &v; dropIt((*p).s); println($"{len((*p).s)}"); }"#, "0"),
    ] {
        prints(&format!("{MODULE}{TAKE}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// A store of an array into itself, a discarded literal with a choice, and new
/// values that hold a view or a pointer build and are accepted.
#[test]
fn should_build_and_accept_values_beside_the_destination() {
    for (declarations, body, expected) in [
        (r#""#, r#"let r: i32[2][2] = [[1, 2], [3, 4]]; r[1] = r[1]; println($"{r[1][0]}");"#, "3"),
        (r#"struct Rw { v: i32[2]; r: i32[2][2]; g: G<i32[2]>; }"#, r#"let g: Rw = Rw { v: [1, 2], r: [[1, 2], [3, 4]], g: G<i32[2]> { v: [5, 6], n: 1 } }; unsafe { let p: raw Rw = &g; p.v = p.v; p.r[1] = p.r[1]; p.g.v = p.g.v; } println($"{g.v[1]} {g.r[1][0]} {g.g.v[1]}");"#, "2 3 6"),
        (r#"struct Dd { n: i32; m: i32; }"#, r#"let k: i32 = 1; let c: bool = yes(); let zz: str = "q"; Dd { n: c ? k : i32(len(zz)), m: 2 }; println("k");"#, "k"),
        (r#"func self<T>(borrow g: G<T>): void { g.v = g.v; unsafe { let p: raw G<T> = &g; p.v = p.v; (*p).v = (*p).v; } }"#, r#"let g: G<i32[2]> = G<i32[2]> { v: [5, 6], n: 1 }; self<i32[2]>(borrow g); println($"{g.v[1]}");"#, "6"),
        (r#"struct Q { a: String[2]; m: i32; } func take2(r: raw Q): Q { return unsafe Q { a: (*r).a, m: 9 }; }"#, r#"let q: Q = Q { a: [stringOf("a"), stringOf("b")], m: 1 }; unsafe { q = take2(&q); let r: raw Q = &q; *r = yes() ? Q { a: (*r).a, m: 9 } : Q { a: [stringOf("x"), stringOf("y")], m: 2 }; } println($"{q.a[0]} {q.m}");"#, "a 9"),
        (r#"struct V { s: String; v: str[1]; } func mv(t: str): V { return V { s: stringOf(t), v: [t] }; }"#, r#"let a: V[2] = [mv("x"), mv("y")]; a = [mv("z"), mv("y")]; a[1] = mv("k"); println($"{a[0].s} {a[1].v[0]}");"#, "z k"),
        (r#"struct Q { s: String; p: raw i32; } func mq(t: str): Q { return Q { s: stringOf(t), p: null }; } struct W { a: Q[2]; }"#, r#"let a: Q[2] = [mq("x"), mq("y")]; let w: W = W { a: [mq("1"), mq("2")] }; w.a = [mq("3"), mq("4")]; let r: Q[2][2] = [[mq("5"), mq("6")], [mq("7"), mq("8")]]; r[1] = [mq("9"), mq("0")]; println($"{a[0].s} {w.a[1].s} {r[1][0].s}");"#, "x 4 9"),
    ] {
        prints(&format!("struct G<T> {{ v: T; n: i32; }}\n{declarations}\nfunc main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}
