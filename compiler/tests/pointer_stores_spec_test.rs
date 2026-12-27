//! Specification tests for stores through raw pointers and for captures.
//!
//! An assignment releases the old value once and stores the new one, whatever
//! spelling names the destination (chapter 3): `*p = f(borrow *p)` where the
//! callee replaces a field of the destination, a literal that moves parts out of
//! the destination through a pointer, and `a = *p` where `p` points at `a`. A
//! dereference is a value like any other: it can be returned, also when it is a
//! fixed array. The address of an array parameter is the address of the array.
//! A capture list is read when the lambda is made, so a moved local cannot be
//! captured.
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
        let path = std::env::temp_dir().join(format!("clc-pointers-{}-{sequence}", std::process::id()));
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
struct H { x: P; y: P; }
struct R { a: i32[2]; r: i32[2][2]; }
func yes(): bool { return true; }
func no(): bool { return false; }
func ns(k: i32): String { println($"s{k}"); return stringOf($"t{k}"); }
func mk(k: i32): P { println($"P{k}"); return P { s: stringOf($"p{k}"), n: k }; }
func pair(k: i32): String[2] { return [stringOf($"a{k}"), stringOf($"b{k}")]; }
func eat(take s: String): i32 { println($"eat {s}"); return i32(len(s)); }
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

/// The callee replaces a field of the storage that the store writes: the store
/// releases what the callee left there, not what was there before.
#[test]
fn should_release_what_the_callee_left_in_the_destination() {
    let renew = "func renew(borrow p: P): P { p.s = stringOf(\"two\"); return P { s: stringOf(\"three\"), n: p.n + 1 }; }\n";
    for store in [
        "let p: raw P = &v; *p = renew(borrow *p);",
        "let p: raw P = &v; *p = renew(borrow v);",
        "let p: raw P = &v; v = renew(borrow *p);",
        "let p: raw P = &v; p[0] = renew(borrow *p);",
        "let p: raw P = &v; if (yes()) { *p = renew(borrow *p); }",
    ] {
        prints(&format!("{renew}func main(): i32 {{ let v: P = mk(1); unsafe {{ {store} }} println($\"{{v.s}} {{v.n}}\"); return 0; }}\n"), "P1|three 2");
    }
    prints(
        &format!("{renew}func main(): i32 {{ let v: P = mk(1); let k: i32 = 0; unsafe {{ let p: raw P = &v; while (k < 3) {{ *p = renew(borrow *p); k++; }} }} println($\"{{v.s}} {{v.n}}\"); return 0; }}\n"),
        "P1|three 4",
    );
    prints(
        "func renew(borrow a: String[2]): String[2] { a[1] = stringOf(\"two\"); return pair(3); }\nfunc main(): i32 { let v: String[2] = pair(1); unsafe { let p = &v; *p = renew(borrow *p); } println($\"{v[0]} {v[1]}\"); return 0; }\n",
        "a3 b3",
    );
}

/// The callee gets no pointer and reaches the destination through one the
/// module holds.
#[test]
fn should_release_what_a_module_pointer_left_in_the_destination() {
    let module = "let gp: raw P = null;\nfunc renew(): P { unsafe { (*gp).s = stringOf(\"two\"); } return P { s: stringOf(\"three\"), n: 3 }; }\n";
    for store in ["let p: raw P = &v; *p = renew();", "let p: raw P = &v; *p = yes() ? renew() : mk(9);", "v = renew();", "let p: raw P = &v; if (yes()) { p[0] = renew(); }"] {
        prints(&format!("{module}func main(): i32 {{ let v: P = mk(1); unsafe {{ gp = &v; {store} }} println($\"{{v.s}} {{v.n}}\"); return 0; }}\n"), "P1|three 3");
    }
}

/// The same when the store names the destination, whose address the module
/// holds: a variable, an element, a field of a new value and an arm.
#[test]
fn should_release_what_a_module_pointer_left_in_a_named_destination() {
    let renew = "let gp: raw P = null;\nfunc renew(): P { unsafe { (*gp).s = stringOf(\"two\"); } return P { s: stringOf(\"three\"), n: 3 }; }\n";
    for (body, expected) in [
        ("let v: P = mk(1); unsafe { gp = &v; } v = renew(); println(v.s);", "P1|three"),
        ("let v: P = mk(1); unsafe { gp = &v; } v = P { s: renew().s, n: 1 }; println(v.s);", "P1|three"),
        ("let v: P[2] = [mk(1), mk(2)]; unsafe { gp = &v[1]; } v[1] = renew(); println($\"{v[0].s} {v[1].s}\");", "P1|P2|p1 three"),
        ("let v: P = mk(1); unsafe { gp = &v; } v = yes() ? renew() : mk(4); println(v.s);", "P1|three"),
        ("let v: P[2] = [mk(1), mk(2)]; let i: i32 = 1; unsafe { gp = &v[1]; } v[i] = renew(); println($\"{v[0].s} {v[1].s}\");", "P1|P2|p1 three"),
        ("let v: P = mk(1); unsafe { gp = &v; let p: raw P = &v; *p = no() ? mk(4) : renew(); } println(v.s);", "P1|three"),
    ] {
        prints(&format!("{renew}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// What a literal takes out of the destination through a pointer lives on in
/// the new value; the rest of the old value is released.
#[test]
fn should_keep_what_moves_out_of_the_destination_through_a_pointer() {
    for literal in ["H { x: p.x, y: mk(4) }", "H { x: (*p).x, y: mk(4) }", "yes() ? H { x: p.x, y: mk(4) } : H { x: mk(5), y: mk(6) }", "no() ? H { x: mk(5), y: mk(6) } : H { x: p.x, y: mk(4) }"] {
        prints(
            &format!("func main(): i32 {{ let h: H = H {{ x: mk(1), y: mk(2) }}; unsafe {{ let p: raw H = &h; h = {literal}; }} println($\"{{h.x.s}} {{h.y.s}}\"); return 0; }}\n"),
            "P1|P2|P4|p1 p4",
        );
    }
    for literal in ["[*q, *p]", "yes() ? [*q, *p] : pair(9)"] {
        prints(
            &format!("func main(): i32 {{ let a: String[2] = pair(1); unsafe {{ let p: raw String = &a[0]; let q: raw String = &a[1]; a = {literal}; }} println($\"{{a[0]}} {{a[1]}}\"); return 0; }}\n"),
            "b1 a1",
        );
    }
}

/// A value stored into itself through a pointer stays, and nothing leaks.
#[test]
fn should_keep_a_value_that_is_stored_into_itself() {
    prints(
        "func main(): i32 { let a: String[2] = pair(1); let b: String[2] = pair(2); let c: i32[2] = [1, 2]; let d: P = mk(3); let e: String = ns(4); unsafe { let pa = &a; a = *pa; let pb = &b; a = *pb; let pc = &c; c = *pc; let pd: raw P = &d; d = *pd; let pe: raw String = &e; e = *pe; } println($\"{a[0]} {a[1]} {c[1]} {d.s} {d.n} {e}\"); return 0; }\n",
        "P3|s4|a2 b2 2 p3 3 t4",
    );
}

/// The right side is computed before the old value is released, also when only
/// one of the two sides names the storage through a pointer.
#[test]
fn should_compute_the_value_before_the_storage_behind_a_pointer_is_released() {
    let plus = "func plus(s: String): String { return stringOf($\"{s}+\"); }\n";
    for store in [
        "let p: raw P = &v; p.s = plus(v.s);",
        "let p: raw P = &v; (*p).s = plus(v.s);",
        "let p: raw String = &v.s; *p = plus(v.s);",
        "let p: raw P = &v; let r: raw P = &v; p.s = plus(r.s);",
        "let p: raw P = &v; v.s = plus(p.s);",
        "let p: raw P = &v; *p = P { s: plus(v.s), n: 1 };",
        "let p: raw P = &v; p.s = yes() ? plus(v.s) : ns(9);",
    ] {
        prints(&format!("{plus}func main(): i32 {{ let v: P = mk(1); unsafe {{ {store} }} println($\"{{v.s}} {{v.n}}\"); return 0; }}\n"), "P1|p1+ 1");
    }
    prints(
        &format!("{plus}func main(): i32 {{ let a: String[2] = pair(1); unsafe {{ let p = &a; (*p)[0] = plus(a[0]); let q: raw String = &a[0]; q[1] = plus(a[1]); }} println($\"{{a[0]}} {{a[1]}}\"); return 0; }}\n"),
        "a1+ b1+",
    );
    // A literal that is built by stores reads the variable it replaces.
    prints(
        "struct Q { p: P; a: String[2]; m: i32; }\nfunc main(): i32 { let q: Q = Q { p: mk(1), a: pair(2), m: 3 }; unsafe { let r: raw Q = &q; q = Q { p: P { s: yes() ? stringOf(\"new\") : ns(9), n: 1 }, a: pair(5), m: i32(len(r.p.s)) + 10 }; } println($\"{q.p.s} {q.a[0]} {q.m}\"); return 0; }\n",
        "P1|new a5 12",
    );
}

/// The same when a function reads the storage through a pointer that the
/// module holds, or that it is handed.
#[test]
fn should_compute_a_value_that_reads_through_a_module_pointer_first() {
    let module = "let gp: raw P = null;\nfunc hold(p: raw P): void { gp = p; }\nfunc text(): String { let p: raw P = gp; return unsafe stringOf($\"{p.s}+\"); }\nfunc copy(): P { let p: raw P = gp; return unsafe P { s: stringOf($\"{p.s}+\"), n: p.n }; }\nfunc of(p: raw P): String { return unsafe stringOf($\"{p.s}+\"); }\nfunc run<F: func(): String>(f: F): String { return f(); }\n";
    for store in [
        "v.s = text();",
        "v = copy();",
        "v = P { s: text(), n: 1 };",
        "v.s = yes() ? text() : ns(9);",
        "v.s = of(&v);",
        "v.s = run(() => text());",
        "let f: func(): String = text; v.s = f();",
        "let p: raw P = &v; p.s = text();",
        "let p: raw P = &v; *p = copy();",
    ] {
        prints(&format!("{module}func main(): i32 {{ let v: P = mk(1); unsafe {{ hold(&v); {store} }} println($\"{{v.s}} {{v.n}}\"); return 0; }}\n"), "P1|p1+ 1");
    }
    for store in ["a[1] = copy();", "a[1].s = text();", "a[i] = copy();", "a[i].s = text();", "a[i] = P { s: text(), n: 2 };", "a[i].s = no() ? ns(9) : text();"] {
        prints(
            &format!("{module}func main(): i32 {{ let a: P[2] = [mk(1), mk(2)]; let i: i32 = 1; unsafe {{ hold(&a[1]); {store} }} println($\"{{a[0].s}} {{a[1].s}} {{a[i].n}}\"); return 0; }}\n"),
            "P1|P2|p1 p2+ 2",
        );
    }
}

/// A pointer that a loop declares is a new one in every round: what a round
/// moved out through it says nothing about the next.
#[test]
fn should_move_through_a_pointer_of_every_loop_round() {
    for store in ["v = P { s: p.s, n: i };", "v.s = p.s; v.n = i;", "v = *p; v.n = i;"] {
        prints(
            &format!("func main(): i32 {{ let v: P = mk(1); for (let i: i32 = 0; i < 3; i++) {{ unsafe {{ let p: raw P = &v; {store} }} }} println($\"{{v.s}} {{v.n}}\"); return 0; }}\n"),
            "P1|p1 2",
        );
    }
}

/// A chosen literal with an array field is built in the storage a pointer names.
#[test]
fn should_store_a_chosen_literal_through_a_pointer() {
    prints(
        "struct Q { p: P; a: String[2]; m: i32; }\nfunc mkQ(k: i32): Q { return Q { p: mk(k), a: pair(k), m: k }; }\nfunc f(c: bool): void { let q: Q = mkQ(1); unsafe { let r: raw Q = &q; *r = c ? Q { p: mk(2), a: pair(3), m: 4 } : mkQ(5); *r = c ? Q { p: r.p, a: pair(6), m: 7 } : mkQ(8); } println($\"{q.p.s} {q.a[0]} {q.m}\"); }\nfunc main(): i32 { f(true); f(false); return 0; }\n",
        "P1|P2|p2 a6 7|P1|P5|P8|p8 a8 8",
    );
}

/// A pointer that only a store into itself or a discarded literal uses still
/// builds as strict C.
#[test]
fn should_build_when_a_pointer_is_not_read() {
    for body in [
        "let p: raw P = &v; p.s = p.s;",
        "let p: raw P = &v; (*p).s = (*p).s;",
        "let w: R = R { a: [1, 2], r: [[1, 2], [3, 4]] }; let p: raw R = &w; p.a = p.a;",
        "let p: raw P = &v; W { v: views(), n: i32(len(p.s)) };",
        "let p: raw String = &v.s; W { v: views(), n: i32(len(*p)) };",
        "let p: raw P = &v; W { v: views(), n: p.n + 1 };",
        "let t: str = \"abc\"; W { v: views(), n: -i32(len(t)) };",
    ] {
        prints(
            &format!("struct W {{ v: str[2]; n: i32; }}\nfunc views(): str[2] {{ return [\"a\", \"b\"]; }}\nfunc main(): i32 {{ let v: P = mk(1); unsafe {{ {body} }} println(v.s); return 0; }}\n"),
            "P1|p1",
        );
    }
}

/// A returned dereference of a fixed array gives the elements, in every
/// position of a `return`.
#[test]
fn should_return_the_array_a_pointer_names() {
    prints(
        "func f(): i32[2] { let a: i32[2] = [7, 8]; unsafe { let p = &a; return *p; } }\nfunc g(p: raw R): i32[2] { return unsafe p.a; }\nfunc h(p: raw R, c: bool): i32[2] { return c ? unsafe p.a : [1, 2]; }\nfunc i(c: bool): i32[2] { let a: i32[2] = [7, 8]; unsafe { let p = &a; return c ? *p : [1, 2]; } }\nfunc k<T>(p: raw T): T { return unsafe *p; }\nfunc r(p: raw R): i32[2] { return unsafe p.r[1]; }\nfunc main(): i32 { let x: R = R { a: [5, 6], r: [[1, 2], [3, 4]] }; let a: i32[2] = [9, 10]; unsafe { let v = f(); let w = g(&x); let y = h(&x, true); let q = i(true); let z = k(&a); let u = r(&x); println($\"{v[0]} {v[1]} {w[0]} {w[1]} {y[1]} {q[0]} {z[1]} {u[0]}\"); } return 0; }\n",
        "7 8 5 6 6 7 10 3",
    );
    // An array of strings moves out of what the pointer names.
    prints(
        "func k<T>(p: raw T): T { return unsafe *p; }\nfunc main(): i32 { let a: String[2] = pair(1); let b: String[2] = pair(2); unsafe { let v = k(&a); let w = k(&b); println($\"{v[0]} {w[1]}\"); } a = pair(3); println(a[1]); return 0; }\n",
        "a1 b2|b3",
    );
}

/// The address of an array parameter is the address of the array.
#[test]
fn should_take_the_address_of_an_array_parameter() {
    prints(
        "func f(x: i32[4]): i32 { unsafe { let v: i32[4] = *(&x); return v[0] * 10 + v[3]; } }\nfunc g(x: i32[4]): i32 { unsafe { let p = &x; return (*p)[2]; } }\nfunc k(x: i32[4]): i32 { unsafe { let p: raw i32 = &x[1]; return *p; } }\nfunc r(x: i32[2][3]): i32 { unsafe { let p = &x; return (*p)[1][2]; } }\nfunc t(x: String[2]): i32 { unsafe { let p = &x; println((*p)[1]); } return 0; }\nfunc main(): i32 { let a: i32[4] = [7, 8, 9, 10]; println($\"{f(a)} {g(a)} {k(a)} {r([[1, 2, 3], [4, 5, 6]])}\"); let s: String[2] = pair(1); return t(s); }\n",
        "80 9 8 6|b1",
    );
}

/// A capture list uses its names when the lambda is made.
#[test]
fn should_refuse_to_capture_a_moved_local() {
    for lambda in ["([borrow s] (k: i32) => i32(len(s)) + k)(0)", "([s] (k: i32) => i32(len(s)) + k)(0)", "call([borrow s] (k: i32) => i32(len(s)) + k)"] {
        refused(
            &format!("func call<F: func(i32): i32>(f: F): i32 {{ return f(1); }}\nfunc main(): i32 {{ let s: String = ns(1); let n: i32 = eat(take s); return n + {lambda}; }}\n"),
            "E10020",
        );
    }
    prints(
        "func main(): i32 { let s: String = ns(1); let n: i32 = eat(take s); s = ns(23); println($\"{n + ([borrow s] (k: i32) => i32(len(s)) + k)(0)}\"); return 0; }\n",
        "s1|eat t1|s23|5",
    );
}
