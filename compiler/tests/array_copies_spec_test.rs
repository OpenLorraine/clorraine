//! Specification tests for fixed arrays passed to functions.
//!
//! A lend of a duplicable value binds a copy (chapter 3 section 2), and a fixed
//! array of duplicable elements is duplicable: whatever the callee does to its
//! parameter, in every mode, the caller's array keeps its values, and whatever
//! else changes the caller's array, the parameter keeps the values of the call.
//! A writable view (`T[]`) and a lend of an array that owns its elements still
//! reach the caller's storage. A view of a parameter that the function changes
//! is a view of a local copy and cannot be returned.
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
        let path = std::env::temp_dir().join(format!("clc-array-copies-{}-{sequence}", std::process::id()));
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
struct D { x: i32; y: i32; }
func zero(borrow v: i32[]): void { v[0] = 9; }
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
    run_with(&ScratchDir::new(), body, &[])
}

/// [`run`] in `scratch`, together with C files that lie there.
fn run_with(scratch: &ScratchDir, body: &str, c_files: &[&str]) -> Output {
    let compiled = compile(scratch, body);
    assert_eq!(compiled.status.code(), Some(0), "{body}\n{}", String::from_utf8_lossy(&compiled.stderr));
    let built = Command::new("cc")
        .args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-fsanitize=address,undefined"])
        .args(["-fno-sanitize-recover=all", "-no-pie", "-o", "program", "out.c"])
        .args(c_files)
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

/// The lines of the output.
fn shown_lines(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout).lines().map(str::to_owned).collect()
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

/// The callee's writes stay in the callee, for every way to write and every
/// mode that may.
#[test]
fn should_not_write_the_callers_array() {
    for mode in ["borrow", "take"] {
        for write in [
            "b[0] = 90;",
            "b[i] = 90;",
            "b[0] += 80;",
            "b[i]++; b[0] = 90;",
            "b = [90, 91];",
            "for (borrow e in b) { e = 90; }",
            "zero(borrow slice(b, 0, 2)); b[0] += 81;",
            "let v: i32[] = slice(b, 0, 2); v[0] = 90;",
            "unsafe { let p: raw i32 = &b[0]; *p = 90; }",
            "set(borrow b[0]);",
        ] {
            prints(
                &format!("func set(borrow e: i32): void {{ e = e + 80; }}\nfunc f({mode} b: i32[2], i: i32): i32 {{ {write} return b[0]; }}\nfunc main(): i32 {{ let a: i32[2] = [10, 20]; let r: i32 = f({mode} a, 0); println($\"{{r}} {{a[0]}} {{a[1]}}\"); return 0; }}\n"),
                if write.starts_with("set(") { "10 10 20" } else { "90 10 20" },
            );
        }
    }
}

/// The same for every type of element that a copy duplicates.
#[test]
fn should_copy_arrays_of_every_duplicable_element() {
    for (ty, old, new, shown) in [
        ("u8", "[10, 20]", "90", "{b[0]}"),
        ("bool", "[true, false]", "false", "{b[0]}"),
        ("f32", "[1.5, 2.5]", "9.5", "{b[0]}"),
        ("str", "[\"a\", \"b\"]", "\"z\"", "{b[0]}"),
        ("D", "[D { x: 1, y: 2 }, D { x: 3, y: 4 }]", "D { x: 9, y: 9 }", "{b[0].x} {b[1].y}"),
    ] {
        let line = |name: &str| shown.replace("b[", &format!("{name}["));
        let body = format!(
            "func f(borrow b: {ty}[2]): void {{ b[0] = {new}; println($\"{}\"); }}\nfunc main(): i32 {{ let a: {ty}[2] = {old}; println($\"{}\"); f(borrow a); println($\"{}\"); return 0; }}\n",
            line("b"),
            line("a"),
            line("a"),
        );
        let output = run(&body);
        let lines = shown_lines(&output);
        assert_eq!(output.status.code(), Some(0), "{body}\n{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(lines.len(), 3, "{body}");
        assert_eq!(lines[0], lines[2], "the caller's array keeps its values:\n{body}");
        assert_ne!(lines[0], lines[1], "the callee sees its own write:\n{body}");
    }
}

/// A lend of a duplicable value that the callee may write is a warning: the
/// writes affect only the copy.
#[test]
fn should_warn_about_a_writable_lend_of_an_array_of_numbers() {
    let scratch = ScratchDir::new();
    let output = compile(&scratch, "func f(borrow b: u8[2]): void { b[0] = 90; }\nfunc main(): i32 { let a: u8[2] = [10, 20]; f(borrow a); return i32(a[0]); }\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("W10001"), "{stderr}");
}

/// The parameter keeps the values of the call when something else changes the
/// caller's array while the callee runs.
#[test]
fn should_keep_the_values_of_the_call() {
    for (declarations, call) in [
        ("let gp: raw i32 = null;\nfunc hold(p: raw i32): void { gp = p; }\nfunc poke(): void { let p: raw i32 = gp; unsafe { p[0] = 9; } }\nfunc f(x: i32[2]): i32 { poke(); return x[0]; }\n", "unsafe { hold(&a[0]); } let r: i32 = f(a);"),
        ("func f(x: i32[2], p: raw i32): i32 { unsafe { p[0] = 9; } return x[0]; }\n", "let r: i32 = 0; unsafe { r = f(a, &a[0]); }"),
        ("func f(const x: i32[2], p: raw i32): i32 { unsafe { *p = 9; } return x[0]; }\n", "let r: i32 = 0; unsafe { r = f(a, &a[0]); }"),
        ("func put(p: raw i32): void { unsafe { *p = 9; } }\nfunc f(x: i32[2], p: raw i32): i32 { put(p); return x[0]; }\n", "let r: i32 = 0; unsafe { r = f(a, &a[0]); }"),
        ("func put(p: raw i32): void { unsafe { *p = 9; } }\nfunc f(x: i32[2], g: func(raw i32): void, p: raw i32): i32 { g(p); return x[0]; }\n", "let r: i32 = 0; unsafe { r = f(a, put, &a[0]); }"),
    ] {
        prints(&format!("{declarations}func main(): i32 {{ let a: i32[2] = [1, 2]; {call} println($\"{{r}} {{a[0]}}\"); return 0; }}\n"), "1 9");
    }
    // A lambda's parameter too.
    prints(
        "func main(): i32 { let a: i32[2] = [1, 2]; let r: i32 = 0; unsafe { r = ((x: i32[2], p: raw i32) => { unsafe { p[0] = 9; } return x[0]; })(a, &a[0]); } println($\"{r} {a[0]}\"); return 0; }\n",
        "1 9",
    );
}

/// The result may be a text that has nothing to do with the parameter.
#[test]
fn should_copy_for_a_function_that_returns_a_static_text() {
    prints(
        "func st(borrow t: i32[2]): static str { t[0] = 7; return \"ok\"; }\nfunc main(): i32 { let a: i32[2] = [1, 2]; println($\"{st(borrow a)} {a[0]}\"); return 0; }\n",
        "ok 1",
    );
}

/// A view of a parameter that the function changes is a view of its copy. A
/// function that only reads the parameter returns a view of the caller's array.
#[test]
fn should_return_a_view_only_of_an_unchanged_parameter() {
    for change in ["b[0] = 9;", "zero(borrow slice(b, 0, 2));", "for (borrow e in b) { e = 1; }", "b = [1, 2, 3, 4];"] {
        refused(&format!("func h(borrow b: i32[4]): i32[] {{ {change} return slice(b, 0, 1); }}\nfunc main(): i32 {{ let a: i32[4] = [1, 2, 3, 4]; return h(borrow a)[0]; }}\n"), "E10030");
    }
    prints(
        "func h(b: i32[4]): i32[] { return slice(b, 1, 3); }\nfunc main(): i32 { let a: i32[4] = [1, 2, 3, 4]; let v: i32[] = h(a); println($\"{v[0]} {len(v)}\"); return 0; }\n",
        "2 2",
    );
    // A text that the array names lies outside the array.
    prints(
        "func h(borrow b: str[2]): str { b[0] = \"new\"; return b[0]; }\nfunc main(): i32 { let a: str[2] = [\"x\", \"y\"]; println($\"{h(borrow a)} {a[0]}\"); return 0; }\n",
        "new x",
    );
}

/// Rows, an array handed on, function values, lambdas and generic functions.
#[test]
fn should_copy_however_the_function_is_reached() {
    let f = "func f(borrow b: i32[2]): i32 { b[0] = 9; return b[0]; }\n";
    for (declarations, body, expected) in [
        ("func r(borrow m: i32[2][2]): i32 { m[1][0] = 9; return m[1][0]; }\n", "let a: i32[2][2] = [[1, 2], [3, 4]]; println($\"{r(borrow a)} {a[1][0]}\");", "9 3"),
        ("", "let a: i32[2][2] = [[1, 2], [3, 4]]; println($\"{f(borrow a[1])} {a[1][0]}\");", "9 3"),
        ("struct S { v: i32[2]; }\n", "let s: S = S { v: [1, 2] }; println($\"{f(borrow s.v)} {s.v[0]}\");", "9 1"),
        ("func on(borrow x: i32[2]): i32 { let n: i32 = f(borrow x); return n * 10 + x[0]; }\n", "let a: i32[2] = [1, 2]; println($\"{on(borrow a)} {a[0]}\");", "91 1"),
        ("func on(borrow x: i32[2]): i32 { x[0] = 5; let n: i32 = f(borrow x); return n * 10 + x[0]; }\n", "let a: i32[2] = [1, 2]; println($\"{on(borrow a)} {a[0]}\");", "95 1"),
        ("", "let g: func(borrow i32[2]): i32 = f; let a: i32[2] = [1, 2]; println($\"{g(borrow a)} {a[0]}\");", "9 1"),
        ("func put<T>(borrow x: T, v: T): void { x = v; }\n", "let a: i32[2] = [1, 2]; put<i32[2]>(borrow a, [8, 9]); println($\"{a[0]} {a[1]}\");", "1 2"),
        ("func first<T>(borrow x: T[2], v: T): T { x[0] = v; return x[0]; }\n", "let a: i32[2] = [1, 2]; println($\"{first<i32>(borrow a, 9)} {a[0]}\");", "9 1"),
        ("func again(borrow x: i32[2], n: i32): i32 { x[0] += 1; return n == 0 ? x[0] : again(borrow x, n - 1); }\n", "let a: i32[2] = [1, 2]; println($\"{again(borrow a, 3)} {a[0]}\");", "5 1"),
    ] {
        prints(&format!("{f}{declarations}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// An array that owns its elements is lent, not copied, and a writable view
/// still reaches the caller's array.
#[test]
fn should_lend_an_array_of_owners_and_a_view() {
    prints(
        "func f(borrow x: String[2]): void { x[0] = stringOf(\"new\"); }\nfunc main(): i32 { let a: String[2] = [stringOf(\"a\"), stringOf(\"b\")]; f(borrow a); println($\"{a[0]} {a[1]}\"); return 0; }\n",
        "new b",
    );
    prints("func main(): i32 { let a: i32[2] = [1, 2]; zero(borrow slice(a, 0, 2)); println($\"{a[0]} {a[1]}\"); return 0; }\n", "9 2");
}

/// A foreign function gets the address of the array, as C passes it.
#[test]
fn should_pass_an_array_to_a_foreign_function_by_address() {
    let scratch = ScratchDir::new();
    let body = "ffi lib { func fill2(borrow b: i32[2]): void; }\nfunc main(): i32 { let a: i32[2] = [1, 2]; unsafe { fill2(borrow a); } println($\"{a[0]} {a[1]}\"); return 0; }\n";
    std::fs::write(scratch.0.join("lib.c"), "void fill2(int b[2]);\nvoid fill2(int b[2]) { b[0] = 7; b[1] = 8; }\n").expect("write the library");
    let output = run_with(&scratch, body, &["lib.c"]);
    assert_eq!(shown(&output), "7 8", "{}", String::from_utf8_lossy(&output.stderr));
}
