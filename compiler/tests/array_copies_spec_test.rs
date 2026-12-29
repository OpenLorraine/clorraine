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
import { slice, Array, arrayNew } from std.mem;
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

/// Arguments are evaluated from left to right, so an argument that comes later
/// cannot change the array that an earlier one read.
#[test]
fn should_read_an_array_argument_before_a_later_one_changes_it() {
    let set = "func set(borrow v: i32[]): i32 { v[0] = 9; return 1; }\n";
    for (mode, mark) in [("", ""), ("const ", ""), ("borrow ", "borrow "), ("take ", "")] {
        for later in ["set(borrow slice(a, 0, 2))", "a[0]++", "poke()"] {
            prints(
                &format!("{set}let gp: raw i32 = null;\nfunc poke(): i32 {{ unsafe {{ gp[0] = 9; }} return 1; }}\nfunc f({mode}x: i32[2], n: i32): i32 {{ return x[0]; }}\nfunc main(): i32 {{ let a: i32[2] = [1, 2]; unsafe {{ gp = &a[0]; }} println($\"{{f({mark}a, {later})}} {{a[0]}}\"); return 0; }}\n"),
                if later == "a[0]++" { "1 2" } else { "1 9" },
            );
        }
    }
    prints(
        &format!("{set}struct S {{ v: i32[2]; }}\nfunc f(borrow x: i32[2], n: i32): i32 {{ return x[0]; }}\nfunc main(): i32 {{ let s: S = S {{ v: [1, 2] }}; let m: i32[2][2] = [[3, 4], [5, 6]]; let g: func(borrow i32[2], i32): i32 = f; println($\"{{f(borrow s.v, set(borrow slice(s.v, 0, 2)))}} {{g(borrow m[1], set(borrow slice(m[1], 0, 2)))}} {{s.v[0]}} {{m[1][0]}}\"); return 0; }}\n"),
        "1 5 9 9",
    );
}

/// The same where the call runs on one path only: in an arm of a choice, on the
/// right of `&&` and `||`, and in the condition of a loop.
#[test]
fn should_read_an_array_argument_first_on_a_path_of_its_own() {
    let declarations = "struct S { v: i32[2]; n: i32; }\nfunc f(x: i32[2], n: i32): i32 { return x[0]; }\nfunc lent(borrow x: i32[2], n: i32): i32 { return x[0]; }\nfunc taken(take x: i32[2], n: i32): i32 { return x[0]; }\nfunc any<T>(x: T[2], n: i32): T { return x[0]; }\nfunc one(x: i32[2], n: i32): bool { return x[0] == 1; }\nfunc text(x: str[2], n: i32): str { return x[0]; }\nfunc set(borrow x: str[]): i32 { x[0] = \"z\"; return 1; }\nfunc more(borrow c: Array<S>): i32 { let i: i32 = 0; while (i < 60) { c.push(S { v: [7, 8], n: 1 }); i++; } return 1; }\n";
    for (body, expected) in [
        ("let r: i32 = on ? f(a, a[0]++) : 0; println($\"{r} {a[0]}\");", "1 2"),
        ("let r: i32 = on ? lent(borrow a, a[0]++) : 0; println($\"{r} {a[0]}\");", "1 2"),
        ("let r: i32 = on ? taken(a, a[0]++) : 0; println($\"{r} {a[0]}\");", "1 2"),
        ("let r: i32 = on ? any<i32>(a, a[0]++) : 0; println($\"{r} {a[0]}\");", "1 2"),
        ("let r: i32 = on ? a.f(a[0]++) : 0; println($\"{r} {a[0]}\");", "1 2"),
        ("let g: func(i32[2], i32): i32 = f; let r: i32 = on ? g(a, a[0]++) : 0; println($\"{r} {a[0]}\");", "1 2"),
        ("println($\"{on && one(a, a[0]++)} {!on || one(a, a[0]++)} {a[0]}\");", "true false 3"),
        ("let n: i32 = 0; while (n < 3 && one(a, a[0]++)) { n++; } println($\"{n} {a[0]}\");", "1 3"),
        ("let s: S = S { v: [1, 2], n: 1 }; let r: i32 = on ? f(s.v, s.v[0]++) : 0; println($\"{r} {s.v[0]}\");", "1 2"),
        ("let s: str[2] = [\"a\", \"b\"]; println(on ? text(s, set(borrow slice(s, 0, 2))) : \"no\");", "a"),
        // The later argument moves the container's storage.
        ("let c: Array<S> = arrayNew<S>(); c.push(S { v: [1, 2], n: 1 }); println($\"{on ? f(c.get(0)[0].v, more(borrow c)) : 0}\");", "1"),
    ] {
        prints(&format!("{declarations}func main(): i32 {{ let a: i32[2] = [1, 2]; let on: bool = a[1] == 2; {body} return 0; }}\n"), expected);
    }
}

/// The same beside a result, a container or a lambda that cannot name the array.
#[test]
fn should_read_the_array_first_when_no_view_of_it_can_leave_the_call() {
    for (declarations, call) in [
        ("func f(x: i32[2], n: i32): str { return x[0] == 1 ? \"one\" : \"other\"; }\n", "f(a, a[0]++)"),
        ("func g(x: i32[2], n: i32): str[2] { return x[0] == 1 ? [\"one\", \"\"] : [\"other\", \"\"]; }\nfunc f(v: str[2]): str { return v[0]; }\n", "f(g(a, a[0]++))"),
        ("func f(x: i32[2], n: i32, borrow c: Array<str>): i32 { c.push(\"s\"); return x[0]; }\n", "f(a, a[0]++, borrow c) == 1 ? \"one\" : \"other\""),
        ("func f<F: func(i32): i32>(x: i32[2], n: i32, g: F): str { return g(x[0]) == 11 ? \"one\" : \"other\"; }\n", "f(a, a[0]++, [k] (e: i32) => e + k)"),
    ] {
        prints(&format!("{declarations}func main(): i32 {{ let a: i32[2] = [1, 2]; let k: i32 = 10; let c: Array<str> = arrayNew<str>(); println({call}); println($\"{{a[0]}} {{k}} {{c.count > 9}}\"); return 0; }}\n"), "one|2 10 false");
    }
}

/// An array inside a container can go away with a later argument, or in the
/// function itself.
#[test]
fn should_keep_an_array_whose_container_changes() {
    let declarations = "struct E { v: i32[2]; }\nstruct H { c: Array<E>; k: i32; }\nfunc made(): Array<E> { let c: Array<E> = arrayNew<E>(); c.push(E { v: [1, 2] }); return c; }\nfunc grow(borrow c: Array<E>): i32 { let i: i32 = 0; while (i < 60) { c.push(E { v: [7, 8] }); i++; } return 1; }\nfunc end(take c: Array<E>): i32 { return 1; }\nfunc name(x: i32[2], k: i32): str { return x[0] == 1 ? \"one\" : \"other\"; }\nfunc last(x: i32[2], take c: Array<E>): str { { let u: Array<E> = c; } return x[0] == 1 ? \"one\" : \"other\"; }\nfunc renew(x: i32[2], borrow q: H): str { q.c = arrayNew<E>(); return x[0] == 1 ? \"one\" : \"other\"; }\n";
    for body in [
        "let c: Array<E> = made(); println(name(c.get(0)[0].v, grow(borrow c)));",
        "let c: Array<E> = made(); let w: E[] = c.get(0); println(name(w[0].v, grow(borrow c)));",
        "let c: Array<E> = made(); println(name(c.get(0)[0].v, end(take c)));",
        "let c: Array<E> = made(); println(last(c.get(0)[0].v, take c));",
        "let q: H = H { c: made(), k: 1 }; println(renew(q.c.get(0)[0].v, borrow q));",
    ] {
        prints(&format!("{declarations}func main(): i32 {{ {body} return 0; }}\n"), "one");
    }
}

/// The address of a parameter that the function leaves alone is the address of
/// the caller's array, so a pointer that is kept stays valid. The address of a
/// changed one is the copy's.
#[test]
fn should_hand_out_the_address_of_the_callers_array() {
    prints(
        "let gp: raw i32 = null;\nlet at: usize = 0;\nfunc noise(n: i32): i32 { let x: i32[16] = [; n]; return x[3]; }\nfunc hold(x: i32[2]): void { unsafe { gp = &x[1]; } }\nfunc keep(p: raw i32): void { gp = p; }\nfunc pass(x: i32[2]): void { unsafe { keep(&x[0]); } }\nfunc number(x: i32[2]): void { unsafe { at = usize(&x[0]); } }\nfunc main(): i32 { let a: i32[2] = [1, 2]; hold(a); noise(7); unsafe { println($\"{gp[0]}\"); } pass(a); noise(7); unsafe { println($\"{gp[0]}\"); } number(a); unsafe { println($\"{at == usize(&a[0])}\"); } return 0; }\n",
        "2|1|true",
    );
    prints(
        "let gp: raw i32 = null;\nfunc hold(borrow x: i32[2]): bool { x[0] = 9; unsafe { gp = &x[0]; } return true; }\nfunc main(): i32 { let a: i32[2] = [1, 2]; hold(borrow a); unsafe { println($\"{gp == &a[0]} {a[0]}\"); } return 0; }\n",
        "false 1",
    );
}

/// The declarations of the programs that let a view of a parameter out.
const VIEWS: &str = "let n: i32 = 0;\nfunc bump(): i32 { n += 1; return n; }\nfunc noise(k: i32): i32 { let x: i32[16] = [; k]; return x[3]; }\n";

/// A view of an unchanged parameter that leaves the function names the caller's
/// array, whichever way it leaves, so it lives as long as that array.
#[test]
fn should_let_a_view_of_an_unchanged_parameter_out() {
    let shown = "println($\"{c.get(0)[0][1]}\");";
    for (declarations, body) in [
        ("func f(borrow c: Array<i32[]>, x: i32[2]): void { c.push(slice(x, 0, 2)); }\n", format!("let c: Array<i32[]> = arrayNew<i32[]>(); f(borrow c, a); noise(7); {shown}")),
        ("func f(borrow c: Array<i32[]>, x: i32[2]): void { let v: i32[] = slice(x, 0, 2); c.push(v); }\nfunc g(borrow c: Array<i32[]>, x: i32[2]): void { f(borrow c, x); }\n", format!("let c: Array<i32[]> = arrayNew<i32[]>(); g(borrow c, a); noise(7); {shown}")),
        ("func f(x: i32[2]): Array<i32[]> { let c: Array<i32[]> = arrayNew<i32[]>(); c.push(slice(x, 0, 2)); return c; }\n", format!("let c: Array<i32[]> = f(a); noise(7); {shown}")),
        ("func f(take c: Array<i32[]>, x: i32[2]): Array<i32[]> { ([borrow c] (v: i32[]) => { c.push(v); return 0; })(slice(x, 0, 2)); return c; }\n", format!("let e: Array<i32[]> = arrayNew<i32[]>(); let c: Array<i32[]> = f(take e, a); noise(7); {shown}")),
        ("func f(p: raw Array<i32[]>, x: i32[2]): void { unsafe { (*p).push(slice(x, 0, 2)); } }\n", format!("let c: Array<i32[]> = arrayNew<i32[]>(); unsafe {{ f(&c, a); }} noise(7); {shown}")),
        ("func put<T>(w: T[], take v: T): void { let u: T[] = w; u[0] = v; }\nfunc f(borrow c: Array<i32[]>, x: i32[2]): void { put<i32[]>(c.get(0), slice(x, 0, 2)); }\n", format!("let z: i32[2] = [3, 4]; let c: Array<i32[]> = arrayNew<i32[]>(); c.push(slice(z, 0, 2)); f(borrow c, a); noise(7); {shown}")),
        ("func f<F: func(i32[]): void>(x: i32[2], g: F): void { g(slice(x, 0, 2)); }\n", "let r: i32[] = slice(a, 0, 1); f(a, [borrow r] (v: i32[]) => { r = v; }); noise(7); println($\"{r[1]}\");".to_owned()),
        // A lambda returns the view, or the container is the receiver.
        ("func keep<F: func(): i32[]>(borrow c: Array<i32[]>, g: F): void { c.push(g()); }\nfunc f(borrow c: Array<i32[]>, x: i32[2]): void { let s: i32[] = slice(x, 0, 2); keep(borrow c, [s] () => s); }\n", format!("let c: Array<i32[]> = arrayNew<i32[]>(); f(borrow c, a); noise(7); {shown}")),
        ("func keep(borrow c: Array<i32[]>, borrow x: i32[2], k: i32): void { c.push(slice(x, 0, 2)); }\nfunc f(borrow c: Array<i32[]>, borrow x: i32[2]): void { c.keep(borrow x, noise(7)); }\n", format!("let c: Array<i32[]> = arrayNew<i32[]>(); f(borrow c, borrow a); noise(7); {shown}")),
        ("func keep(p: raw Array<i32[]>, x: i32[2], k: i32): void { unsafe { (*p).push(slice(x, 0, 2)); } }\nfunc f(borrow c: Array<i32[]>, x: i32[2]): void { unsafe { keep(&c, x, noise(7)); } }\n", format!("let c: Array<i32[]> = arrayNew<i32[]>(); f(borrow c, a); noise(7); {shown}")),
        // The caller keeps the array in place when a later argument has effects.
        ("func h(x: i32[2], k: i32): i32[] { return slice(x, 0, 2); }\nfunc f(x: i32[2]): i32[] { return h(x, bump()); }\n", "let r: i32[] = f(a); noise(7); println($\"{r[1]}\");".to_owned()),
        ("func h(borrow x: i32[2], k: i32): i32[] { return slice(x, 0, 2); }\nfunc f(borrow x: i32[2]): i32[] { return h(borrow x, bump()); }\n", "let r: i32[] = f(borrow a); noise(7); println($\"{r[1]}\");".to_owned()),
        ("func h(borrow c: Array<i32[]>, x: i32[2], k: i32): void { c.push(slice(x, 0, 2)); }\nfunc f(borrow c: Array<i32[]>, x: i32[2]): void { h(borrow c, x, bump()); }\n", format!("let c: Array<i32[]> = arrayNew<i32[]>(); f(borrow c, a); noise(7); {shown}")),
    ] {
        prints(&format!("{VIEWS}{declarations}func main(): i32 {{ let a: i32[2] = [1, 2]; {body} return 0; }}\n"), "2");
    }
}

/// A view of a parameter that the function changes is a view of the copy, so it
/// cannot leave the function in any of these ways.
#[test]
fn should_refuse_a_view_of_a_changed_parameter_wherever_it_goes() {
    for declarations in [
        "func f(borrow c: Array<i32[]>, borrow x: i32[2]): void { x[0] = 9; c.push(slice(x, 0, 2)); }\n",
        "func f(take c: Array<i32[]>, borrow x: i32[2]): Array<i32[]> { x[0] = 9; c.push(slice(x, 0, 2)); return c; }\n",
        "func f(borrow x: i32[2]): Array<i32[]> { let c: Array<i32[]> = arrayNew<i32[]>(); x[0] = 9; ([borrow c, borrow x] () => { c.push(slice(x, 0, 2)); return 0; })(); return c; }\n",
        "func f<F: func(i32[]): void>(borrow x: i32[2], g: F): void { x[0] = 9; g(slice(x, 0, 2)); }\nfunc h(): void { let a: i32[2] = [1, 2]; let r: i32[] = slice(a, 0, 1); f(borrow a, [borrow r] (v: i32[]) => { r = v; }); }\n",
        "func f(c: bool, borrow x: i32[2]): i32[] { let y: i32[2] = [3, 4]; let v: i32[] = slice(c ? x : y, 0, 2); v[0] = 9; return slice(x, 0, 1); }\n",
        // The change is made by a function that got a slice, whatever its mode.
        "func g(v: i32[]): void { for (borrow e in v) { e = 9; } }\nfunc f(x: i32[2]): i32[] { g(slice(x, 0, 2)); return slice(x, 0, 1); }\n",
        "func g(take v: i32[]): void { let w: i32[] = v; w[0] = 9; }\nfunc f(borrow x: i32[2]): i32[] { g(slice(x, 0, 2)); return slice(x, 0, 1); }\n",
        "func g<F: func(): i32[]>(h: F): void { let v: i32[] = h(); v[0] = 9; }\nfunc f(borrow x: i32[2]): i32[] { let v: i32[] = slice(x, 0, 2); g([v] () => v); return slice(x, 0, 1); }\n",
        "func f(borrow x: i32[2]): i32[] { unsafe { let p: raw u32 = raw u32(&x[0]); *p = 9; } return slice(x, 0, 1); }\n",
        "func keep<F: func(): i32[]>(borrow c: Array<i32[]>, g: F): void { c.push(g()); }\nfunc f(borrow c: Array<i32[]>, borrow x: i32[2]): void { x[0] = 9; let s: i32[] = slice(x, 0, 2); keep(borrow c, [s] () => s); }\n",
        "func f(borrow m: i32[2][2]): Array<i32[]> { let c: Array<i32[]> = arrayNew<i32[]>(); m[0][0] = 9; for (borrow r in m) { c.push(slice(r, 0, 2)); } return c; }\n",
        "func g(borrow v: i32[], k: i32): void { if (k > 0) { g(borrow v, k - 1); } v[0] = 9; }\nfunc f(borrow x: i32[2]): i32[] { g(borrow slice(x, 0, 2), 2); return slice(x, 0, 1); }\n",
    ] {
        refused(&format!("{declarations}func main(): i32 {{ return 0; }}\n"), "E10030");
    }
}

/// A result that names something else, and a slice that a function only reads,
/// are no reason to refuse a program.
#[test]
fn should_accept_a_result_that_does_not_name_the_changed_parameter() {
    for (declarations, body, expected) in [
        ("func swap(t: str[2]): str[2] { return [t[1], t[0]]; }\nfunc f(borrow t: str[2]): str[2] { t[0] = \"x\"; return swap(t); }\n", "let s: str[2] = [\"a\", \"b\"]; let r: str[2] = f(borrow s); println($\"{r[0]} {r[1]} {s[0]}\");", "b x a"),
        ("func f(borrow x: str[2]): str { x[0] = \"n\"; let v: str[] = slice(x, 0, 2); return v[0]; }\n", "let s: str[2] = [\"a\", \"b\"]; println($\"{f(borrow s)} {s[0]}\");", "n a"),
        ("func f(borrow c: Array<str>, borrow x: str[2]): void { x[0] = \"n\"; for (borrow e in x) { c.push(e); } }\n", "let s: str[2] = [\"a\", \"b\"]; let c: Array<str> = arrayNew<str>(); f(borrow c, borrow s); println($\"{c.get(0)[0]} {c.get(1)[0]} {s[0]}\");", "n b a"),
        ("func pick(take k: i32[2], v: i32[]): i32[] { return slice(v, 0, usize(k[1])); }\nfunc f(take k: i32[2], v: i32[]): i32[] { k[0] = 0; return pick(k, v); }\n", "let k: i32[2] = [1, 2]; let w: i32[3] = [5, 6, 7]; println($\"{len(f(k, slice(w, 0, 3)))} {k[0]}\");", "2 1"),
        ("func total(take v: i32[]): i32 { let t: i32 = 0; for (borrow e in v) { t += e; } return t; }\nfunc f(x: i32[2]): i32[] { let t: i32 = total(slice(x, 0, 2)); return slice(x, 0, usize(t - 1)); }\n", "let a: i32[2] = [1, 2]; println($\"{len(f(a))}\");", "2"),
        ("struct V { name: str[2]; k: i32; }\nfunc make(x: i32[2]): V { return V { name: [\"a\", \"b\"], k: x[0] }; }\nfunc f(borrow x: i32[2]): V { x[0] = 7; return make(x); }\n", "let a: i32[2] = [1, 2]; let r: V = f(borrow a); println($\"{r.name[1]} {r.k} {a[0]}\");", "b 7 1"),
        ("func f(borrow x: i32[2]): i32[] { let t: i32 = 0; for (borrow e in x) { t += e; } unsafe { let p: raw i32 = &x[1]; t += *p; } return slice(x, 0, usize(t - 4)); }\n", "let a: i32[2] = [1, 2]; println($\"{len(f(borrow a))}\");", "1"),
        ("func f(x: i32[2]): i32[] { let c: Array<i32[]> = arrayNew<i32[]>(); c.push(slice(x, 0, 2)); return slice(x, 0, 1); }\n", "let a: i32[2] = [1, 2]; println($\"{f(a)[0]}\");", "1"),
    ] {
        prints(&format!("{declarations}func main(): i32 {{ {body} return 0; }}\n"), expected);
    }
}

/// The parameter keeps the values of the call whatever writes: the function
/// that releases a handle, a slot that can become null, a store through any form
/// of pointer, and a function that calls itself. The result may hold a text.
#[test]
fn should_keep_the_values_whatever_writes() {
    let poke = "let gp: raw i32 = null;\nfunc poke(): void { unsafe { gp[0] = 9; } }\n";
    for (declarations, body, expected) in [
        ("func f(x: i32[2], p: raw i32): i32 { unsafe { *p = 9; } return x[0]; }\n", "let r: i32 = 0; unsafe { r = f(a, &a[0]); } println($\"{r} {a[0]}\");", "1 9"),
        ("struct H { v: i32[2]; }\nfunc f(x: i32[2], p: raw H): i32 { unsafe { (*p).v[0] = 9; } return x[0]; }\n", "let h: H = H { v: [1, 2] }; let r: i32 = 0; unsafe { r = f(h.v, &h); } println($\"{r} {h.v[0]}\");", "1 9"),
        ("struct V { name: str[2]; k: i32; }\nfunc make(x: i32[2]): V { return V { name: [\"a\", \"b\"], k: x[0] }; }\nfunc f(x: i32[2]): V { poke(); return make(x); }\n", "let r: V = f(a); println($\"{r.name[0]} {r.k}\");", "a 1"),
        ("func pick(v: i32[], take k: i32[2]): i32[] { return slice(v, 0, usize(k[1])); }\nfunc f(v: i32[], take b: i32[2]): i32[] { poke(); println($\"{b[0]}\"); return pick(v, b); }\n", "let w: i32[3] = [5, 6, 7]; println($\"{f(slice(w, 0, 3), a)[0]}\");", "1|5"),
        ("func f(borrow x: i32[2], k: i32): i32 { x[0] += k; return k == 0 ? x[0] : f(borrow x, k - 1) + x[0]; }\n", "println($\"{f(borrow a, 3)} {a[0]}\");", "24 1"),
        ("func f<T>(borrow s: str?, x: T[2]): bool { s = \"new\"; let t: T = x[0]; return t == null; }\n", "let q: str? = null; let e = [q, q]; unsafe { let p = &e[0]; println($\"{f<str?>(borrow *p, e)}\"); }", "true"),
        ("func f<T>(x: T[2]): T { poke(); let t: T = x[0]; return t; }\n", "println($\"{f<i32>(a)} {a[0]}\");", "1 9"),
        ("let gs: raw str = unsafe raw str(0);\nfunc same(x: str[2]): str[2] { return x; }\nfunc f(x: str[2]): str[2] { unsafe { gs[0] = \"NEW\"; } return same(x); }\n", "let s: str[2] = [\"a\", \"b\"]; unsafe { gs = &s[0]; } println(f(s)[0]);", "a"),
    ] {
        prints(&format!("{poke}{declarations}func main(): i32 {{ let a: i32[2] = [1, 2]; unsafe {{ gp = &a[0]; }} {body} return 0; }}\n"), expected);
    }
    let handle = "export handle Tok freedBy freeTok;\nffi lib { func tok_new(id: i32): Tok; func tok_free(take t: Tok): void; }\nfunc freeTok(take t: Tok): void { poke(); tok_free(take t); }\n";
    for (f, body) in [
        ("func f(borrow s: Tok?, x: i32[2]): i32 { s = null; return x[0]; }\n", "let t: Tok? = tok_new(1); let r: i32 = f(borrow t, a);"),
        ("func f(take t: Tok, x: i32[2]): i32 { { let own: Tok = t; } return x[0]; }\n", "let r: i32 = f(take tok_new(1), a);"),
    ] {
        let scratch = ScratchDir::new();
        std::fs::write(scratch.0.join("lib.c"), "#include <stdlib.h>\nvoid *tok_new(int id);\nvoid tok_free(void *t);\nvoid *tok_new(int id) { (void)id; return malloc(4); }\nvoid tok_free(void *t) { free(t); }\n").expect("write the library");
        let output = run_with(&scratch, &format!("{poke}{handle}{f}func main(): i32 {{ let a: i32[2] = [1, 2]; unsafe {{ gp = &a[0]; }} {body} println($\"{{r}} {{a[0]}}\"); return 0; }}\n"), &["lib.c"]);
        assert_eq!(shown(&output), "1 9", "{f}{}", String::from_utf8_lossy(&output.stderr));
    }
}

/// Only the called function says whether a view or an address of the array that it
/// gets outlives the call. Then it gets the array itself, wherever it lies;
/// otherwise the values that the array had at the argument's position, whatever
/// types the call has.
#[test]
fn should_give_the_array_itself_only_to_a_function_that_hands_it_out() {
    let start = "struct Cell { px: i32[2]; n: i32; }\nstruct Out { p: raw Array<i32[]>; n: i32; }\nlet gp: raw i32 = null;\nlet sink: raw Array<i32[]> = null;\nlet cnt: i32 = 0;\nfunc bump(): i32 { cnt += 1; return cnt; }\nfunc noise(n: i32): i32 { let x: i32[16] = [; n]; return x[3]; }\nfunc poke(): void { unsafe { gp[0] = 7; } }\nfunc all(borrow x: i32[2], k: i32): i32[] { return slice(x, 0, 2); }\n";
    for (declarations, body, expected) in [
        // An array in a container, behind a slice, and a chosen one.
        ("", "let c: Array<Cell> = arrayNew<Cell>(); let o: Array<i32[]> = arrayNew<i32[]>(); let j: usize = 0; while (j < 3) { c.push(Cell { px: [0, 10 + i32(j)], n: 1 }); j++; } j = 0; while (j < 3) { o.push(all(borrow c.get(j)[0].px, bump())); j++; } noise(5); println($\"{o.get(0)[0][1]} {o.get(1)[0][1]} {o.get(2)[0][1]}\");", "10 11 12"),
        ("func row(borrow m: i32[][2]): i32[] { return all(borrow m[0], bump()); }\nfunc some(borrow m: i32[][2], c: bool): i32[] { return c ? all(borrow m[1], bump()) : slice(m[0], 0, 1); }\n", "let m: i32[2][2] = [[1, 2], [3, 4]]; let v: i32[] = row(borrow slice(m, 0, 2)); let w: i32[] = some(borrow slice(m, 0, 2), true); noise(5); println($\"{v[1]} {w[1]}\");", "2 4"),
        ("func part(x: i32[2], k: i32): i32[] { return slice(x, 0, 2); }\nfunc f(borrow o: Array<i32[]>, b: i32[2], d: i32[2], c: bool): void { o.push(part(c ? b : d, bump())); }\n", "let o: Array<i32[]> = arrayNew<i32[]>(); let e: i32[2] = [3, 4]; f(borrow o, e, a, false); noise(5); println($\"{o.get(0)[0][1]}\");", "2"),
        // The address is returned, stored by a called function, or kept in a container.
        ("func at(borrow x: i32[2]): raw i32 { poke(); return unsafe &x[1]; }\n", "let z: i32 = 0; unsafe { gp = &z; let p: raw i32 = at(borrow a); noise(5); println($\"{*p}\"); }", "2"),
        ("func keep(borrow x: i32[2], n: i32): void { gp = unsafe &x[1]; }\nfunc g(borrow x: i32[2]): void { keep(borrow x, bump()); }\n", "g(borrow a); noise(5); unsafe { println($\"{*gp}\"); }", "2"),
        ("func keep(borrow o: Array<raw i32>, borrow x: i32[2], n: i32): void { o.push(unsafe &x[1]); }\nfunc g(borrow o: Array<raw i32>, borrow x: i32[2]): void { keep(borrow o, borrow x, bump()); }\n", "let o: Array<raw i32> = arrayNew<raw i32>(); g(borrow o, borrow a); noise(5); unsafe { println($\"{*(o.get(0)[0])}\"); }", "2"),
        // A pointer in a struct, in the module or in a lambda leads to the container.
        ("func keep(h: Out, borrow x: i32[2], n: i32): void { unsafe { (*h.p).push(slice(x, 0, 2)); } }\nfunc g(h: Out, borrow x: i32[2]): void { keep(h, borrow x, bump()); }\n", "let o: Array<i32[]> = arrayNew<i32[]>(); unsafe { g(Out { p: &o, n: 1 }, borrow a); } noise(5); println($\"{o.get(0)[0][1]}\");", "2"),
        ("func keep(borrow x: i32[2], n: i32): void { unsafe { (*sink).push(slice(x, 0, 2)); } }\nfunc g(borrow x: i32[2]): void { keep(borrow x, bump()); }\n", "let o: Array<i32[]> = arrayNew<i32[]>(); unsafe { sink = &o; } g(borrow a); noise(5); println($\"{o.get(0)[0][1]}\");", "2"),
        ("func keep<F: func(i32[]): i32>(borrow x: i32[2], n: i32, f: F): i32 { return f(slice(x, 0, 2)); }\nfunc g(p: raw Array<i32[]>, borrow x: i32[2]): i32 { return keep(borrow x, bump(), [p] (v: i32[]) => { unsafe { (*p).push(v); } return 1; }); }\n", "let o: Array<i32[]> = arrayNew<i32[]>(); unsafe { g(&o, borrow a); } noise(5); println($\"{o.get(0)[0][1]}\");", "2"),
        // Types that could name the array, and a function that lets nothing out.
        ("func fill<T>(borrow v: T[], w: T): i32 { v[0] = w; return 1; }\nfunc pick<T>(x: T[2], n: i32): T { return x[0]; }\nfunc g<T>(borrow x: T[2], w: T): T { return pick<T>(x, fill<T>(borrow slice(x, 0, 2), w)); }\nfunc h<T>(borrow x: T[2], w: T, c: bool): T { return c ? pick<T>(x, fill<T>(borrow slice(x, 0, 2), w)) : w; }\n", "println($\"{g<i32>(borrow a, 7)} {h<i32>(borrow a, 7, true)}\");", "1 1"),
        ("func f(x: i32[2], n: i32, borrow c: Array<i32[]>): i32 { return x[0]; }\n", "let c: Array<i32[]> = arrayNew<i32[]>(); println($\"{f(a, a[0]++, borrow c)} {a[0]}\");", "1 2"),
        ("func f(x: i32[2], n: i32): i32 { return x[0]; }\n", "unsafe { sink = null; } println($\"{f(a, a[0]++)} {a[0]}\");", "1 2"),
        ("func f(x: i32[2], n: i32): i32 { return x[0]; }\n", "let b: i32[2] = [5, 6]; let on: bool = a[0] == 1; println($\"{on ? f(on ? a : b, a[0]++) : 0} {f(on ? a : b, a[0]++)} {a[0]}\");", "1 2 3"),
    ] {
        prints(&format!("{start}{declarations}func main(): i32 {{ let a: i32[2] = [1, 2]; {body} return 0; }}\n"), expected);
    }
}

/// The array that a function hands out is the one the argument named at its
/// position. A later argument that moves the slice, grows the container or takes
/// the variable does not change what the call gets.
#[test]
fn should_hand_out_the_array_that_the_argument_named() {
    let start = "struct Cell { v: i32[2]; n: i32; }\nstruct Text { v: i32[2]; s: String; }\nlet gp: raw i32 = null;\nlet cnt: i32 = 0;\nfunc bump(): i32 { cnt += 1; return cnt; }\nfunc noise(n: i32): i32 { let x: i32[16] = [; n]; return x[3]; }\nfunc head(x: i32[2], n: i32): i32[] { return slice(x, 0, 2); }\nfunc all(borrow x: i32[2], n: i32): i32[] { return slice(x, 0, 2); }\nfunc run1<F: func(): i32>(g: F): i32 { return g(); }\nfunc grow(borrow c: Array<Cell>): i32 { let i: i32 = 0; while (i < 90) { c.push(Cell { v: [7, 8], n: 1 }); i++; } return 1; }\nfunc cells(): Array<Cell> { let c: Array<Cell> = arrayNew<Cell>(); let j: i32 = 0; while (j < 3) { c.push(Cell { v: [j, 10 + j], n: j }); j++; } return c; }\n";
    for (declarations, body, expected) in [
        // The later argument writes another container, even one of the same type.
        ("func next(borrow ids: Array<i32>): i32 { ids.push(4); return 1; }\n", "let c: Array<Cell> = cells(); let ids: Array<i32> = arrayNew<i32>(); let o: Array<i32[]> = arrayNew<i32[]>(); let j: usize = 0; while (j < 3) { o.push(all(borrow c.get(j)[0].v, next(borrow ids))); j++; } println($\"{o.get(0)[0][1]} {o.get(1)[0][1]} {o.get(2)[0][1]}\");", "10 11 12"),
        ("", "let c: Array<Cell> = cells(); let d: Array<Cell> = cells(); let o: Array<i32[]> = arrayNew<i32[]>(); let j: usize = 0; while (j < 3) { o.push(all(borrow c.get(j)[0].v, grow(borrow d))); j++; } println($\"{o.get(0)[0][1]} {o.get(1)[0][1]} {o.get(2)[0][1]}\");", "10 11 12"),
        // The later argument grows the container that the array lies in.
        ("", "let c: Array<Cell> = cells(); let on: bool = c.get(0)[0].n == 0; let m: i32[2] = [0, 1]; let i: i32 = 0; println($\"{head(c.get(0)[0].v, on ? (m[i] == 0 ? grow(borrow c) + m[i] : m[1]) : 1)[1]}\");", "10"),
        ("", "let c: Array<Cell> = cells(); println($\"{head(c.get(0)[0].v, run1([borrow c] () => grow(borrow c)))[1]}\");", "10"),
        ("func eat(take s: Text): i32 { return s.v[0]; }\n", "let s: Text = Text { v: [1, 2], s: stringOf(\"x\") }; println($\"{head(s.v, eat(take s))[1]}\");", "2"),
        // The later argument turns the slice or the pointer elsewhere.
        ("", "let m: i32[2][2] = [[1, 2], [3, 4]]; let cur: i32[][2] = slice(m, 0, 2); let on: bool = cnt == 0; println($\"{head(cur[0], run1([borrow cur, m] () => { cur = slice(m, 1, 2); return 1; }))[1]} {on ? all(borrow cur[0], bump())[1] : 0}\");", "2 4"),
        ("", "let x: Cell = Cell { v: [1, 2], n: 0 }; let y: Cell = Cell { v: [3, 4], n: 0 }; unsafe { let p: raw Cell = &x; let q: raw Cell = &y; println($\"{head((*p).v, run1([borrow p, q] () => { p = q; return 1; }))[1]} {(*p).v[1]}\"); }", "2 4"),
        // The view leaves the calling function too, so the copy would end first.
        ("func keep(borrow o: Array<i32[]>, borrow c: Array<Cell>): void { o.push(head(c.get(2)[0].v, bump())); }\n", "let c: Array<Cell> = cells(); let o: Array<i32[]> = arrayNew<i32[]>(); keep(borrow o, borrow c); noise(5); println($\"{o.get(0)[0][1]}\");", "12"),
        // Two instances of one function need different things.
        ("func put<T>(borrow v: T[], take w: T): i32 { v[0] = w; return 1; }\nfunc seen<T>(x: T[2], n: i32): bool { println($\"{x[0]}\"); return true; }\nfunc g<T>(borrow x: T[2], take w: T, c: bool): bool { return c && seen<T>(x, put<T>(borrow slice(x, 0, 2), take w)); }\n", "let s: String[2] = [stringOf(\"one\"), stringOf(\"b\")]; g<String>(borrow s, stringOf(\"seven\"), true); g<i32>(borrow a, 7, true);", "seven|1"),
        ("func g<F: func(i32[2], i32): i32>(f: F): i32 { let b: i32[2] = [1, 2]; return f(b, b[0]++); }\n", "println($\"{g((x: i32[2], n: i32) => x[0])}\"); g((x: i32[2], n: i32) => { unsafe { gp = &x[0]; } return 1; });", "1"),
        // A module initializer.
        ("let table: i32[2] = [1, 2];\nfunc at(take x: i32[2], n: i32): raw i32 { return unsafe &x[1]; }\nlet second: raw i32 = unsafe at(table, bump());\n", "noise(5); unsafe { println($\"{*second}\"); }", "2"),
        // A function that changes its parameter hands out the address of its copy.
        ("func f(borrow x: i32[2], n: i32): i32 { unsafe { gp = &x[1]; } x[1] = 5; return x[0]; }\n", "println($\"{f(borrow a, a[0]++)} {a[0]} {a[1]}\");", "1 2 2"),
    ] {
        prints(&format!("{start}{declarations}func main(): i32 {{ let a: i32[2] = [1, 2]; {body} return 0; }}\n"), expected);
    }
}

/// A call that runs on one path only hands out the array itself, whatever the mode
/// of the parameter: the chosen one, one in a container, and one whose elements a
/// later argument replaces.
#[test]
fn should_hand_out_the_array_on_a_path_of_its_own() {
    let start = "struct Cell { v: i32[2]; n: i32; }\nstruct W<T> { v: T[2]; n: i32; }\nlet cnt: i32 = 0;\nfunc bump(): i32 { cnt += 1; return cnt; }\nfunc noise(n: i32): i32 { let x: i32[16] = [; n]; return x[3]; }\nfunc next(borrow ids: Array<i32>): i32 { ids.push(4); return 1; }\nfunc head(x: i32[2], n: i32): i32[] { return slice(x, 0, 2); }\nfunc cells(): Array<Cell> { let c: Array<Cell> = arrayNew<Cell>(); c.push(Cell { v: [1, 2], n: 0 }); c.push(Cell { v: [3, 4], n: 0 }); return c; }\nfunc grow(borrow c: Array<Cell>): i32 { let i: i32 = 0; while (i < 90) { c.push(Cell { v: [7, 8], n: 1 }); i++; } return 1; }\n";
    for (declarations, body, expected) in [
        ("", "let b: i32[2] = [3, 4]; let o: Array<i32[]> = arrayNew<i32[]>(); let k: i32 = 0; while (k < 2) { o.push(on ? head(k == 0 ? a : b, bump()) : slice(a, 0, 1)); k++; } println($\"{o.get(0)[0][1]} {o.get(1)[0][1]}\");", "2 4"),
        ("func pick(borrow a: i32[2], borrow b: i32[2], c: bool, borrow o: Array<i32[]>): void { o.push(c ? head(c ? a : b, bump()) : slice(b, 0, 2)); }\n", "let b: i32[2] = [3, 4]; let o: Array<i32[]> = arrayNew<i32[]>(); pick(borrow a, borrow b, true, borrow o); noise(5); println($\"{o.get(0)[0][1]}\");", "2"),
        ("", "let c: Array<Cell> = cells(); let ids: Array<i32> = arrayNew<i32>(); let o: Array<i32[]> = arrayNew<i32[]>(); let k: usize = 0; while (k < 2) { o.push(on ? head(c.get(k)[0].v, next(borrow ids)) : slice(c.get(k)[0].v, 0, 1)); k++; } println($\"{o.get(0)[0][1]} {o.get(1)[0][1]}\");", "2 4"),
        ("func keep<F: func(i32[]): i32>(x: i32[2], n: i32, g: F): bool { return g(slice(x, 0, 2)) == 1; }\nfunc f(borrow w: i32[][2], borrow o: Array<i32[]>, on: bool): bool { return on && keep(w[0], bump(), [borrow o] (v: i32[]) => { o.push(v); return 1; }); }\n", "let m: i32[2][2] = [[1, 2], [3, 4]]; let o: Array<i32[]> = arrayNew<i32[]>(); f(borrow slice(m, 0, 2), borrow o, on); noise(5); println($\"{o.get(0)[0][1]}\");", "2"),
        ("func fill<T>(borrow v: T[], take w: T): i32 { v[0] = w; return 1; }\nfunc seen<T>(x: T[2], n: i32): bool { println($\"{x[0]}\"); return true; }\nfunc g<T>(borrow w: W<T>[], take t: T, c: bool): bool { return c && seen<T>(w[0].v, fill<T>(borrow slice(w[0].v, 0, 2), take t)); }\n", "let m: W<String>[1] = [W<String> { v: [stringOf(\"one\"), stringOf(\"b\")], n: 0 }]; g<String>(borrow slice(m, 0, 1), stringOf(\"seven\"), on); let q: W<i32>[1] = [W<i32> { v: [1, 2], n: 0 }]; g<i32>(borrow slice(q, 0, 1), 7, on);", "seven|1"),
        // A choice with an arm in a container that the later argument grows.
        ("func all(borrow x: i32[2], n: i32): i32[] { return slice(x, 0, 2); }\nfunc ok(v: i32[]): bool { println($\"{v[1]}\"); return true; }\n", "let c: Array<Cell> = cells(); let d: Array<Cell> = cells(); let r: i32[] = all(borrow (on ? c.get(0)[0].v : a), grow(borrow c)); println($\"{r[1]}\"); on && ok(head(on ? d.get(0)[0].v : a, grow(borrow d)));", "2|2"),
        // A later argument that grows another container leaves the array in place,
        // for a plain parameter and a choice too, in a loop and for longer.
        ("func keep(borrow o: Array<i32[]>, x: i32[2], n: i32): bool { o.push(slice(x, 0, 2)); return true; }\nfunc g(borrow c: Array<Cell>, borrow o: Array<i32[]>, borrow ids: Array<i32>, on: bool): bool { let l: i32[2] = [7, 8]; let k: usize = 0; while (k < 2) { o.push(head(c.get(k)[0].v, next(borrow ids))); k++; } return on && keep(borrow o, on ? c.get(0)[0].v : l, next(borrow ids)) && keep(borrow o, on ? c.get(1)[0].v : l, c.get(1)[0].n); }\n", "let c: Array<Cell> = cells(); let ids: Array<i32> = arrayNew<i32>(); let o: Array<i32[]> = arrayNew<i32[]>(); g(borrow c, borrow o, borrow ids, on); noise(5); println($\"{o.get(0)[0][1]} {o.get(1)[0][1]} {o.get(2)[0][1]} {o.get(3)[0][1]}\");", "2 4 2 4"),
        // For `borrow` it is read at the call, so a view of it names the array.
        ("func keep(borrow o: Array<i32[]>, borrow x: i32[2], n: i32): bool { o.push(slice(x, 0, 2)); return true; }\nfunc g(borrow c: Array<Cell>, borrow o: Array<i32[]>, borrow ids: Array<i32>, on: bool): void { let l: i32[2] = [7, 8]; let r: bool = on ? keep(borrow o, borrow (on ? c.get(1)[0].v : l), next(borrow ids)) : false; keep(borrow o, borrow (on ? c.get(0)[0].v : l), next(borrow ids)); }\n", "let c: Array<Cell> = cells(); let ids: Array<i32> = arrayNew<i32>(); let o: Array<i32[]> = arrayNew<i32[]>(); g(borrow c, borrow o, borrow ids, on); noise(5); println($\"{o.get(0)[0][1]} {o.get(1)[0][1]}\");", "4 2"),
        // A container that a called function moves out behind a pointer has ended.
        ("let gc: raw Array<Cell> = null;\nfunc eat(take c: Array<Cell>): i32 { return i32(c.len()); }\nfunc local(): i32 { unsafe { let u: Array<Cell> = *gc; return i32(u.len()); } }\nfunc handed(): i32 { unsafe { return eat(take *gc); } }\n", "let c: Array<Cell> = cells(); let d: Array<Cell> = cells(); unsafe { gc = &c; println($\"{head(c.get(0)[0].v, local())[1]}\"); gc = &d; println($\"{head(d.get(1)[0].v, handed())[1]}\"); }", "2|4"),
        // Elsewhere a plain parameter keeps the copy when the container grows, also
        // when the view is stored for longer.
        ("func f(borrow o: Array<i32[]>, borrow c: Array<Cell>): i32 { o.push(head(c.get(0)[0].v, grow(borrow c))); return o.get(0)[0][1]; }\n", "let c: Array<Cell> = cells(); let o: Array<i32[]> = arrayNew<i32[]>(); println($\"{f(borrow o, borrow c)}\");", "2"),
    ] {
        prints(&format!("{start}{declarations}func main(): i32 {{ let a: i32[2] = [1, 2]; let on: bool = a[0] == 1; {body} return 0; }}\n"), expected);
    }
}

/// Two containers count as two only when nothing can lead from one to the other.
/// Each later argument here ends the storage of the array, which the call reads
/// afterwards: the first value is the one of the call.
#[test]
fn should_keep_the_copy_when_the_container_may_end() {
    let start = "struct Cell { v: i32[2]; n: i32; }\nfunc full(k: i32): Array<Cell> { let c: Array<Cell> = arrayNew<Cell>(); c.push(Cell { v: [k, k + 1], n: 0 }); return c; }\nfunc grow(borrow c: Array<Cell>): i32 { c.reserve(100); return 1; }\nfunc all(x: i32[2], n: i32): i32[] { return slice(x, 0, 2); }\nfunc sum(v: i32[]): i32 { return v[0] * 10 + v[1]; }\nfunc run<F: func(): i32>(g: F): i32 { return g(); }\n";
    for (declarations, body) in [
        // The array is found through a view that was stored somewhere.
        ("", "let vs: Array<Cell[]> = arrayNew<Cell[]>(); vs.push(c.get(0)); println($\"{sum(all(vs.get(0)[0][0].v, grow(borrow c)))}\");"),
        ("", "let d: Array<Cell> = full(5); let w: Cell[] = d.get(0); run([borrow w, borrow c] () => { w = c.get(0); return 1; }); println($\"{sum(all(w[0].v, grow(borrow c)))}\");"),
        // The container has moved.
        ("", "let vs: Array<Cell[]> = arrayNew<Cell[]>(); vs.push(c.get(0)); let d: Array<Cell> = c; println($\"{sum(all(vs.get(0)[0][0].v, grow(borrow d)))}\");"),
        ("", "for (borrow e in c.get(0)) { let d: Array<Cell> = c; println($\"{sum(all(e.v, grow(borrow d)))}\"); break; }"),
        // A lambda reaches the container, or finds the array.
        ("func f<F: func(): i32>(borrow c: Array<Cell>, g: F): i32 { return sum(all(c.get(0)[0].v, g())); }\n", "println($\"{f(borrow c, [borrow c] () => grow(borrow c))}\");"),
        ("func f<F: func(): Cell[]>(g: F, borrow c: Array<Cell>): i32 { return sum(all(g()[0].v, grow(borrow c))); }\n", "println($\"{f([borrow c] () => c.get(0), borrow c)}\");"),
        // The caller lent one container twice, or the array and its container.
        ("func f(a: Array<Cell>, borrow b: Array<Cell>): i32 { return sum(all(a.get(0)[0].v, grow(borrow b))); }\n", "println($\"{f(c, borrow c)}\");"),
        ("func f(x: i32[2], borrow b: Array<Cell>): i32 { return sum(all(x, grow(borrow b))); }\n", "println($\"{f(c.get(0)[0].v, borrow c)}\");"),
        // A loop names an element whose container moved, or changed places with
        // another; or the element and its container are both lent.
        ("struct H { c: Array<Cell>; }\n", "let hs: Array<H> = arrayNew<H>(); hs.push(H { c: full(1) }); for (borrow e in hs.get(0)) { let d: Array<H> = hs; println($\"{sum(all(d.get(0)[0].c.get(0)[0].v, grow(borrow e.c)))}\"); break; }"),
        ("struct H { c: Array<Cell>; }\nfunc turn(borrow a: Array<H>, borrow b: Array<H>): void { unsafe { let p: raw Array<H> = &a; let q: raw Array<H> = &b; let t: Array<H> = *p; *p = *q; *q = t; } }\nfunc first(borrow hs: Array<H>): i32 { return grow(borrow hs.get(0)[0].c); }\n", "let hs: Array<H> = arrayNew<H>(); hs.push(H { c: full(1) }); let d: Array<H> = arrayNew<H>(); d.push(H { c: full(5) }); for (borrow e in hs.get(0)) { turn(borrow hs, borrow d); println($\"{sum(all(e.c.get(0)[0].v, first(borrow d)))}\"); }"),
        ("struct H { c: Array<Cell>; }\nfunc first(borrow hs: Array<H>): i32 { return grow(borrow hs.get(0)[0].c); }\nfunc f(borrow b: Array<Cell>, borrow hs: Array<H>): i32 { return sum(all(b.get(0)[0].v, first(borrow hs))); }\n", "let hs: Array<H> = arrayNew<H>(); hs.push(H { c: full(1) }); for (borrow e in hs.get(0)) { println($\"{f(borrow e.c, borrow hs)}\"); }"),
        // The array is the caller's, and a lambda or a pointer of the module leads
        // to its container.
        ("struct Named { v: i32[2]; s: String; }\nfunc more(borrow d: Array<Named>): i32 { d.reserve(100); return 1; }\nfunc f<F: func(): i32>(borrow s: Named, g: F): i32 { return sum(all(s.v, g())); }\n", "let d: Array<Named> = arrayNew<Named>(); d.push(Named { v: [1, 2], s: stringOf(\"s\") }); println($\"{f(borrow d.get(0)[0], [borrow d] () => more(borrow d))}\");"),
        ("let gc: raw Array<Cell> = null;\nfunc through(): i32 { unsafe { let l = gc; return grow(borrow *l); } }\nfunc f(x: i32[2]): i32 { return sum(all(x, through())); }\n", "unsafe { gc = &c; } println($\"{f(c.get(0)[0].v)}\");"),
        ("", "for (borrow e in c.get(0)) { println($\"{run([borrow e, borrow c] () => sum(all(e.v, grow(borrow c))))}\"); }"),
        ("func f<F: func(): i32>(x: i32[2], g: F): i32 { return sum(all(x, g())); }\n", "let on: bool = c.get(0)[0].n == 0; println($\"{on ? f(c.get(0)[0].v, [borrow c] () => grow(borrow c)) : 0}\");"),
        // A pointer leads to the container, or to the array.
        ("struct Ref { p: raw Array<Cell>; }\nfunc through(r: Ref): i32 { unsafe { return grow(borrow *r.p); } }\n", "unsafe { let d: Array<Cell> = full(5); let r: Ref[2] = [Ref { p: &d }, Ref { p: &d }]; for (borrow e in r) { e.p = &c; } println($\"{sum(all(c.get(0)[0].v, through(r[1])))}\"); }"),
        ("func through(borrow ps: Array<raw Array<Cell>>): i32 { unsafe { return grow(borrow *ps.get(0)[0]); } }\n", "unsafe { let ps: Array<raw Array<Cell>> = arrayNew<raw Array<Cell>>(); ps.push(&c); println($\"{sum(all(c.get(0)[0].v, through(borrow ps)))}\"); }"),
        ("func through(b: raw u8): i32 { unsafe { return grow(borrow *(raw Array<Cell>(b))); } }\n", "unsafe { let b: raw u8 = raw u8(&c); println($\"{sum(all(c.get(0)[0].v, through(b)))}\"); }"),
        ("let gc: raw Cell = null;\nfunc current(): raw Cell { return gc; }\n", "unsafe { gc = &c.get(0)[0]; println($\"{sum(all((*current()).v, grow(borrow c)))}\"); }"),
        ("let gc: raw Array<Cell> = null;\nfunc through(): i32 { unsafe { return grow(borrow *gc); } }\n", "unsafe { gc = &c; println($\"{sum(all(c.get(0)[0].v, through()))}\"); }"),
        // A choice, on a path of its own, also for `borrow` and in generic code.
        ("func first(borrow x: i32[2], n: i32): i32 { return x[0] * 10 + x[1]; }\n", "let l: i32[2] = [7, 8]; let on: bool = c.get(0)[0].n == 0; let k: i32 = 0; while (k < 1 && first(borrow (on ? c.get(0)[0].v : l), grow(borrow c)) == 12) { k++; } let d: Array<Cell> = full(k); println($\"{on ? first(borrow (on ? d.get(0)[0].v : l), grow(borrow d)) : 0}\");"),
        ("struct Row<T> { v: T[2]; n: i32; }\nfunc more<T>(borrow c: Array<Row<T>>): i32 { c.reserve(100); return 1; }\nfunc show<T>(x: T[2], n: i32): bool { println($\"{x[0]}{x[1]}\"); return true; }\nfunc both<T>(borrow x: T[2], n: i32): bool { return n == 1; }\nfunc g<T>(borrow a: T[2], borrow d: Array<Row<T>>, borrow e: Array<Row<T>>, on: bool): bool { return on && both<T>(borrow (on ? e.get(0)[0].v : a), more<T>(borrow e)) && show<T>(on ? d.get(0)[0].v : a, more<T>(borrow d)); }\n", "let l: i32[2] = [7, 8]; let d: Array<Row<i32>> = arrayNew<Row<i32>>(); d.push(Row<i32> { v: [1, 2], n: 0 }); let e: Array<Row<i32>> = arrayNew<Row<i32>>(); e.push(Row<i32> { v: [1, 2], n: 0 }); g<i32>(borrow l, borrow d, borrow e, c.get(0)[0].n == 0);"),
    ] {
        prints(&format!("{start}{declarations}func main(): i32 {{ let c: Array<Cell> = full(1); {body} return 0; }}\n"), "12");
    }
}

/// An array that a function was lent stays the caller's when nothing that runs
/// can hold it: the view that leaves the function names it.
#[test]
fn should_hand_out_a_lent_array_beside_what_cannot_hold_it() {
    let start = "struct Cell { v: i32[2]; s: String; }\nlet cnt: i32 = 0;\nlet seen: raw Array<i32> = null;\nfunc noise(n: i32): i32 { let x: i32[16] = [; n]; return x[3]; }\nfunc all(x: i32[2], n: i32): i32[] { return slice(x, 0, 2); }\nfunc note(): i32 { unsafe { (*seen).push(4); } cnt += 1; println(\"n\"); return cnt; }\nfunc next(borrow ids: Array<i32>): i32 { ids.push(4); return 1; }\n";
    for (declarations, call) in [
        ("func f(borrow o: Array<i32[]>, x: i32[2]): void { o.push(all(x, note())); }\n", "f(borrow o, a)"),
        ("func f(borrow o: Array<i32[]>, borrow s: Cell, borrow ids: Array<i32>): void { o.push(all(s.v, next(borrow ids))); }\n", "f(borrow o, borrow s, borrow ids)"),
        ("func f<F: func(): i32>(borrow o: Array<i32[]>, x: i32[2], g: F): void { o.push(all(x, g())); }\n", "f(borrow o, a, [borrow ids] () => next(borrow ids))"),
    ] {
        let output = shown(&run(&format!("{start}{declarations}func main(): i32 {{ let a: i32[2] = [1, 2]; let s: Cell = Cell {{ v: [1, 2], s: stringOf(\"s\") }}; let ids: Array<i32> = arrayNew<i32>(); let o: Array<i32[]> = arrayNew<i32[]>(); unsafe {{ seen = &ids; }} {call}; noise(5); println($\"{{o.get(0)[0][1]}}\"); return 0; }}\n")));
        assert_eq!(output.trim_start_matches("n|"), "2", "{declarations}");
    }
}

/// A choice between arrays of owners is lent, so the chosen one keeps its values.
#[test]
fn should_leave_a_chosen_array_of_owners_as_it_was() {
    prints(
        "func next(borrow ids: Array<i32>): i32 { ids.push(4); return 1; }\nfunc show<T>(x: T[2], n: i32): bool { println($\"{x[0]} {x[1]}\"); return true; }\nfunc g<T>(borrow a: T[2], borrow b: T[2], borrow ids: Array<i32>, on: bool): bool { return show<T>(on ? a : b, next(borrow ids)) && show<T>(on ? b : a, next(borrow ids)); }\nfunc main(): i32 { let a: String[2] = [stringOf(\"one\"), stringOf(\"two\")]; let b: String[2] = [stringOf(\"three\"), stringOf(\"four\")]; let ids: Array<i32> = arrayNew<i32>(); g<String>(borrow a, borrow b, borrow ids, true); println($\"{a[0]} {a[1]} {b[0]} {b[1]}\"); return 0; }\n",
        "one two|three four|one two three four",
    );
}

/// Functions that call each other with their slices swapped are followed to the
/// end, whatever types the elements have.
#[test]
fn should_follow_functions_that_call_each_other() {
    prints(
        "struct M { x: i32; y: u32; }\nfunc turn(borrow a: M[], borrow b: M[], n: i32): void { if (n > 0) { turn(borrow b, borrow a, n - 1); } a[0].x = n; b[0].y = 7; }\nfunc f(borrow x: M[2]): u32 { turn(borrow slice(x, 0, 1), borrow slice(x, 1, 2), 2); return x[0].y; }\nfunc main(): i32 { let a: M[2] = [M { x: 1, y: 2 }, M { x: 3, y: 4 }]; println($\"{f(borrow a)} {a[0].y}\"); return 0; }\n",
        "7 2",
    );
    prints(
        "func swap(borrow a: D[], borrow b: D[], n: i32): void { if (n > 0) { swap(borrow b, borrow a, n - 1); } a[0].x = n + 5; b[0].y = 7; }\nfunc f(borrow x: D[2]): i32 { swap(borrow slice(x, 0, 1), borrow slice(x, 1, 2), 2); return x[0].x * 10 + x[1].y; }\nfunc main(): i32 { let a: D[2] = [D { x: 1, y: 2 }, D { x: 3, y: 4 }]; println($\"{f(borrow a)} {a[0].x} {a[1].y}\"); return 0; }\n",
        "77 1 4",
    );
    prints(
        "func one(v: i32[], n: i32): void { if (n > 0) { two(v, n - 1); } }\nfunc two(v: i32[], n: i32): void { if (n > 0) { three(v, n - 1); } }\nfunc three(v: i32[], n: i32): void { let w: i32[] = v; w[0] = 9; if (n > 0) { one(v, n - 1); } }\nfunc f(x: i32[2]): i32 { one(slice(x, 0, 2), 5); return x[0]; }\nfunc main(): i32 { let a: i32[2] = [1, 2]; println($\"{f(a)} {a[0]}\"); return 0; }\n",
        "9 1",
    );
}

/// A view of a parameter that a lambda keeps in what it captured, read again
/// afterwards.
#[test]
fn should_read_a_parameter_after_a_view_of_it_left() {
    prints(
        "func main(): i32 { let a: i32[2] = [1, 2]; let c: Array<i32[]> = arrayNew<i32[]>(); let r: i32 = ([borrow c] (x: i32[2]) => { c.push(slice(x, 0, 2)); return x[1]; })(a); println($\"{r} {c.get(0)[0][1]}\"); return 0; }\n",
        "2 2",
    );
    prints(
        "func f(p: raw Array<i32[]>, x: i32[2]): void { unsafe { (*p).push(slice(x, 0, 1)); (*p).push(slice(x, 1, 2)); } }\nfunc main(): i32 { let a: i32[2] = [1, 2]; let c: Array<i32[]> = arrayNew<i32[]>(); unsafe { f(&c, a); } println($\"{c.get(0)[0][0]} {c.get(1)[0][0]}\"); return 0; }\n",
        "1 2",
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
    // A later argument with an effect does not put a copy in its place.
    let scratch = ScratchDir::new();
    let body = "ffi lib { func fill(borrow b: i32[2], n: i32): bool; }\nfunc main(): i32 { let a: i32[2] = [1, 2]; let i: i32 = 5; unsafe { fill(borrow a, i++); println($\"{a[0]}\"); fill(borrow a, a[1]++); println($\"{a[0]} {a[1]}\"); let done: bool = a[1] == 3 && fill(borrow a, i++); println($\"{a[0]} {done}\"); } return 0; }\n";
    std::fs::write(scratch.0.join("lib.c"), "#include <stdbool.h>\nbool fill(int b[2], int n);\nbool fill(int b[2], int n) { b[0] = n; return true; }\n").expect("write the library");
    let output = run_with(&scratch, body, &["lib.c"]);
    assert_eq!(shown(&output), "5|2 3|6 true", "{}", String::from_utf8_lossy(&output.stderr));
}
