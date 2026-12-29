//! Implementation tests for the copies of array parameters.
//!
//! A function copies an array parameter when it changes the parameter, or when
//! it writes memory that is not its own while it names the parameter. These
//! tests read the emitted C; `array_copies_spec_test.rs` runs the programs.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const PRELUDE: &str = r#"module m;
import { println } from std.io;
import { slice, Array, arrayNew } from std.mem;
struct D { v: i32[2]; n: i32; }
let total: i32 = 0;
let table: i32[2] = [1, 2];
let gp: raw i32 = null;
func plain(b: i32[2]): i32 { return b[0]; }
func count(): void { total += 1; }
func poke(): void { unsafe { gp[0] = 1; } }
func deep(n: i32): void { if (n > 0) { deep(n - 1); poke(); } }
func loops(n: i32): i32 { return n > 0 ? loops(n - 1) : 0; }
func each<F: func(i32): i32>(b: i32[2], g: F): i32 { return g(b[0]) + b[1]; }
"#;

/// The C of `PRELUDE` with `body`, without line directives.
fn emitted(body: &str) -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("clc-array-copies-impl-{}-{sequence}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the directory");
    std::fs::write(dir.join("main.clo"), format!("{PRELUDE}{body}func main(): i32 {{ return 0; }}\n")).expect("write");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o", "out.c", "main.clo"])
        .current_dir(&dir)
        .output()
        .expect("run the compiler");
    let c = std::fs::read_to_string(dir.join("out.c")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(output.status.code(), Some(0), "{body}\n{}", String::from_utf8_lossy(&output.stderr));
    c.lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>().join("\n")
}

/// The C of the function `name` in `c`.
fn function<'c>(c: &'c str, name: &str) -> &'c str {
    // A prototype and a call end with a semicolon.
    let defines = |at: &usize| !c[*at..].lines().next().unwrap_or_default().ends_with(';');
    let start = c.match_indices(&format!(" cl_m_{name}(")).map(|(at, _)| at).find(defines).expect("the function is emitted");
    &c[start..start + c[start..].find("\n}").expect("the function ends")]
}

/// A function that only reads its parameter uses the caller's array.
#[test]
fn should_not_copy_an_array_that_is_only_read() {
    for text in [
        "func f(x: i32[2]): i32 { let n: i32 = 0; for (e in x) { n += e; } return n + x[0]; }\n",
        "func f(borrow x: i32[2]): i32 { return plain(x) + x[1]; }\n",
        "func f(x: i32[2]): void { unsafe { gp = &x[0]; } }\n",
        "func f(take x: i32[2]): i32 { let own: i32[2] = x; own[0] = 3; own[1]++; return own[0] + x[0]; }\n",
        "func f(x: i32[2]): i32 { let v: i32[] = slice(x, 0, 2); return v[0] + x[1]; }\n",
        "func f(x: i32[2]): i32 { count(); total = 4; println($\"{x[0]}\"); return x[1]; }\n",
        "func f(x: i32[2]): i32 { let n: i32 = loops(x[0]); return n + x[1]; }\n",
        "func f(x: i32[2], take d: D): i32 { d.v[0] = 3; let l: D = d; l.v = [1, 2]; for (borrow e in l.v) { e = 1; } return x[1] + l.v[0]; }\n",
        "func f(x: i32[2]): i32 { let k: i32 = 4; return each(x, [k] (e: i32) => e + k) + x[0]; }\n",
        "func f(x: i32[2]): i32[] { return slice(x, 0, 1); }\n",
        "func f(borrow x: i32[2]): i32 { let n: i32 = 0; for (borrow e in x) { n += e; } return n; }\n",
        "func read(borrow v: i32[]): i32 { return v[0]; }\nfunc f(borrow x: i32[2]): i32 { return read(borrow slice(x, 0, 2)); }\n",
        "func f(x: str[2]): i32 { println(x[0]); return i32(len(x[1])); }\n",
        "func f(x: i32[2]): i32[2] { return [x[1], x[0]]; }\n",
        "func f(x: i32[2], borrow c: Array<i32>): i32 { return c.get(0)[0] + x[0]; }\n",
    ] {
        let c = emitted(text);
        let f = function(&c, "f");
        assert!(!f.contains("__cl_own_"), "no copy in\n{f}");
    }
}

/// A function that may write other memory while it names the parameter copies
/// it, however far away the write is.
#[test]
fn should_copy_an_array_that_other_writes_may_reach() {
    for text in [
        "func f(x: i32[2]): i32 { poke(); return x[0]; }\n",
        "func f(x: i32[2]): i32 { deep(3); return x[0]; }\n",
        "func f(x: i32[2]): i32 { table[0] = 3; return x[0]; }\n",
        "func f(x: i32[2]): i32 { table = [3, 4]; return x[0]; }\n",
        "func f(x: i32[2], borrow v: i32[]): i32 { for (borrow e in v) { e++; } return x[0]; }\n",
        "func f(x: i32[2], g: func(): void): i32 { g(); return x[0]; }\n",
        "func f(x: i32[2]): i32 { return each(x, (e: i32) => { poke(); return e; }) + x[0]; }\n",
    ] {
        let c = emitted(text);
        let f = function(&c, "f");
        assert_eq!(f.matches("i32 __cl_own_x[2];").count(), 1, "one copy in\n{f}");
        assert_eq!(f.matches("memcpy(__cl_own_x, x, sizeof(__cl_own_x));").count(), 1, "one copy in\n{f}");
    }
}

/// Only the parameter that needs it is copied, and the call stays as it was.
#[test]
fn should_copy_one_parameter_of_two() {
    let c = emitted("func f(borrow x: i32[2], y: i32[2]): i32 { x[0] = y[1]; return x[0] + y[0]; }\nfunc g(): i32 { let a: i32[2] = [1, 2]; return f(a, a); }\n");
    let f = function(&c, "f");
    assert!(f.contains("__cl_own_x[0] = y[1];"), "{f}");
    assert!(!f.contains("__cl_own_y"), "{f}");
    assert!(function(&c, "g").contains("cl_m_f(a, a)"), "{}", function(&c, "g"));
}

/// A caller copies an array before a later argument with an effect, unless the
/// function hands out a view of it. Then the caller keeps the array's address.
#[test]
fn should_copy_an_argument_only_for_a_function_that_keeps_nothing() {
    let next = "func next(): i32 { total += 1; return total; }\n";
    let c = emitted(&format!("{next}func first(x: i32[2], n: i32): i32 {{ return x[0]; }}\nfunc f(a: i32[2]): i32 {{ return first(a, next()); }}\n"));
    let f = function(&c, "f");
    assert_eq!(f.matches("[2] = {0};").count(), 1, "one copy in\n{f}");
    assert!(!f.contains("cl_m_first(a,"), "{f}");
    let c = emitted(&format!("{next}func head(x: i32[2], n: i32): i32[] {{ return slice(x, 0, 1); }}\nfunc f(a: i32[2]): i32[] {{ return head(a, next()); }}\n"));
    let f = function(&c, "f");
    assert!(!f.contains("[2] = {0};"), "no copy in\n{f}");
    assert!(f.contains("__cl_tmp0 = (i32 (*)[2])(a);") && f.contains("cl_m_head(*(__cl_tmp0),"), "{f}");
}

/// The frame of a function counts the address that it keeps, not the array.
#[test]
fn should_count_an_address_in_the_frame() {
    let text = "import { slice } from std.mem;\nlet cnt: i32 = 0;\nfunc bump(): i32 { cnt += 1; return cnt; }\nfunc head(borrow x: u8[600], n: i32): u8[] { return slice(x, 0, 2); }\nfunc first(borrow x: u8[600], n: i32): u8 { return x[0]; }\nfunc passes(borrow x: u8[600]): u8 { return head(borrow x, bump())[1]; }\nfunc copies(borrow x: u8[600]): u8 { return first(borrow x, bump()); }\nfunc main(): i32 { let a: u8[600] = [; 1]; return i32(passes(borrow a) + copies(borrow a)) - 2; }\n";
    let dir = std::env::temp_dir().join(format!("clc-array-frames-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the directory");
    std::fs::write(dir.join("main.clo"), format!("module m;\n{text}")).expect("write");
    let output = Command::new(env!("CARGO_BIN_EXE_clc")).args(["--profile", "hosted-amiga", "-o", "out.c", "main.clo"]).current_dir(&dir).output().expect("run the compiler");
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("W10004: stack frame of 'copies' is"), "{stderr}");
    assert!(!stderr.contains("stack frame of 'passes'"), "{stderr}");
}

/// An array of owners has no copy, only a second name for what it holds. The call
/// gets the place when a later argument replaces an element, whose old value is
/// gone then, and the second name when the container only grows and moves.
#[test]
fn should_name_the_owners_that_are_there_when_the_call_runs() {
    let start = "import { String, stringOf } from std.text;\nstruct Row<T> { v: T[2]; n: i32; }\nfunc swap<T>(borrow c: Array<Row<T>>, take u: Row<T>): i32 { c.set(0, u); return 1; }\nfunc more<T>(borrow c: Array<Row<T>>, take u: Row<T>): i32 { c.push(u); return 1; }\nfunc show<T>(x: T[2], n: i32): bool { return n == 1; }\n";
    let user = "func starts(): i32 { let a: String[2] = [stringOf(\"one\"), stringOf(\"two\")]; let c: Array<Row<String>> = arrayNew<Row<String>>(); c.push(Row<String> { v: [stringOf(\"three\"), stringOf(\"four\")], n: 0 }); f<String>(borrow a, borrow c, Row<String> { v: [stringOf(\"five\"), stringOf(\"six\")], n: 0 }, true); return 0; }\n";
    for (call, place) in [
        ("show<T>(c.get(0)[0].v, swap<T>(borrow c, take u))", true),
        ("on && show<T>(on ? c.get(0)[0].v : a, swap<T>(borrow c, take u))", true),
        ("show<T>(c.get(0)[0].v, more<T>(borrow c, take u))", false),
        ("on && show<T>(on ? c.get(0)[0].v : a, more<T>(borrow c, take u))", false),
    ] {
        let c = emitted(&format!("{start}func f<T>(borrow a: T[2], borrow c: Array<Row<T>>, take u: Row<T>, on: bool): bool {{ return {call}; }}\n{user}"));
        let body = c.split("\nstatic bool cl_f__").last().and_then(|text| text.split("\n}\n").next()).expect("the instance of f");
        assert_eq!(body.contains("(*)[2])"), place, "{call}\n{body}");
        assert_eq!(body.contains("memcpy(&(__cl_tmp"), !place, "{call}\n{body}");
    }
}
