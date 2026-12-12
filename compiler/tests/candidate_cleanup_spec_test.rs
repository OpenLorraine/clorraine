//! Specification tests for store targets under an `unsafe` prefix and for the
//! volatile intrinsics called as dot calls.
//!
//! The `unsafe` prefix wraps exactly one unary expression (spec 04 §7), so a
//! store judges each raw step of its target as the read of the same spelling
//! does: a step inside the prefix's operand is covered, a step outside it is
//! not. A dot call `x.f(y)` is the free function `f(x, y)` (spec 04 §8, §11),
//! including the volatile intrinsics.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// One fixture owns its scratch files, even if an assertion fails.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::var_os("CODEOPS_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let path = root.join(format!("clc-candidate-cleanup-{}-{sequence}", std::process::id()));
        fs::create_dir(&path).expect("create a fresh scratch directory");
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a tool inside the fixture directory with a wall-time bound.
fn tool(dir: &Path, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new("timeout");
    command
        .args(["--verbose", "--kill-after=5s", "30s"])
        .arg(program)
        .current_dir(dir);
    command
}

/// Compiles `main.clo` for `profile`.
fn compile(profile: &str, source: &str) -> (ScratchDir, Output) {
    let scratch = ScratchDir::new();
    fs::write(scratch.0.join("main.clo"), source).expect("write the fixture");
    let result = tool(&scratch.0, env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile, "-o", "out.c", "main.clo"])
        .output()
        .expect("run clc");
    (scratch, result)
}

/// The error reports in `stderr`, each with the location line that follows.
fn error_reports(stderr: &str) -> Vec<(String, String)> {
    stderr
        .lines()
        .zip(stderr.lines().skip(1))
        .filter(|(header, _)| header.starts_with("error E"))
        .map(|(header, site)| (header.to_owned(), site.to_owned()))
        .collect()
}

/// The `line:column` of the first `at` after the first `anchor`.
fn site_of(source: &str, anchor: &str, at: &str) -> (usize, usize) {
    let anchored = source.find(anchor).expect("anchor in fixture");
    let offset = source[anchored..].find(at).expect("diagnostic site in fixture");
    let before = &source[..anchored + offset];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().expect("last line").len() + 1;
    (line, column)
}

/// Pins the exact error reports on `host`, each located by an anchor and a
/// site, and requires that no C was written.
fn assert_rejected_with(source: &str, expected: &[(&str, &str, &str)]) {
    let (scratch, result) = compile("host", source);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{source}\n{stderr}");
    let wrote_c = scratch.0.join("out.c").try_exists().expect("check output C");
    assert!(!wrote_c, "{source}\nemitted C");
    let expected: Vec<(String, String)> = expected
        .iter()
        .map(|(anchor, at, diagnostic)| {
            let (line, column) = site_of(source, anchor, at);
            ((*diagnostic).to_owned(), format!("  --> main.clo:{line}:{column}"))
        })
        .collect();
    assert_eq!(error_reports(&stderr), expected, "{source}\n{stderr}");
}

/// Strict-builds accepted host C and runs it under the active sanitizers.
fn run(source: &str) -> Output {
    let (scratch, result) = compile("host", source);
    assert_eq!(result.status.code(), Some(0), "{source}\n{}", String::from_utf8_lossy(&result.stderr));
    let mut cc = tool(&scratch.0, "cc");
    cc.args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-fwrapv"]);
    if std::env::var_os("RDC_ASAN").is_some() {
        cc.args(["-fsanitize=address", "-fno-omit-frame-pointer", "-no-pie"]);
    }
    if std::env::var_os("RDC_UBSAN").is_some() {
        cc.args(["-fsanitize=undefined", "-fno-sanitize-recover=all", "-no-pie"]);
    }
    let built = cc.args(["out.c", "-o", "prog", "-lm"]).output().expect("run cc");
    assert!(
        built.status.success(),
        "{source}\nstrict C build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    tool(&scratch.0, "sh")
        .args(["-c", "ulimit -c 0 && exec ./prog"])
        .env("ASAN_OPTIONS", "detect_leaks=1:handle_segv=0")
        .output()
        .expect("run the program")
}

/// Requires a clean run with exactly `stdout`, exit status 0, and nothing on
/// standard error.
fn assert_runs(source: &str, stdout: &str) {
    let result = run(source);
    assert_eq!(result.status.code(), Some(0), "{source}\n{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout), stdout, "{source}\n{result:?}");
    assert!(result.stderr.is_empty(), "{source}\n{}", String::from_utf8_lossy(&result.stderr));
}

const E10600: &str = "error E10600: dereference of a raw pointer requires 'unsafe'";
const E10602: &str = "error E10602: pointer arithmetic requires 'unsafe'";

// A store target under an `unsafe` prefix.

/// A program whose `main` runs `statement` over a struct `s` reached through
/// `p: raw S`, a holder `w` reached through `pw: raw W`, and an `i32` array
/// reached through `h.ptr`, then checks the stored values.
fn store_program(statement: &str, check: &str) -> String {
    format!(
        "module Probe.Main;
import {{ println }} from std.io;
struct Q {{ f: i32; }}
struct S {{ f: i32; q: Q; }}
struct W {{ p: raw S; }}
struct H {{ ptr: raw i32; }}
func main(): i32 {{
    let s = S {{ f: 0, q: Q {{ f: 0 }} }};
    let p: raw S = unsafe &s;
    let w = W {{ p: p }};
    let pw: raw W = unsafe &w;
    let x: i32[2] = [1, 2];
    let h = H {{ ptr: unsafe raw i32(&x[0]) }};
    {statement}
    {check}
    return 0;
}}
"
    )
}

#[test]
fn should_report_a_member_store_outside_the_prefix_as_its_read() {
    // Each raw step outside the prefix's operand is reported once, at the
    // start of the target, exactly as the read of the same spelling reports.
    for (statement, reports) in [
        ("(unsafe p).f = 4;", 1),
        ("(unsafe p).q.f = 4;", 1),
        ("(unsafe pw).p.f = 4;", 2),
        ("(unsafe *pw).p.f = 4;", 1),
        ("(unsafe *pw).p.q.f = 4;", 1),
        ("(unsafe (*pw).p).f = 4;", 1),
        ("(unsafe p).f += 1;", 1),
        ("(unsafe pw).p.f += 1;", 2),
        ("(unsafe *pw).p.f += 1;", 1),
        ("(*pw).p.f = 4;", 2),
    ] {
        let source = store_program(statement, "");
        let expected = vec![(statement, "(", E10600); reports];
        assert_rejected_with(&source, &expected);
    }
}

#[test]
fn should_report_an_element_store_outside_the_prefix_as_its_read() {
    for statement in ["(unsafe h.ptr)[0] = 5;", "(unsafe h.ptr)[0] += 1;"] {
        let source = store_program(statement, "");
        assert_rejected_with(&source, &[(statement, "(", E10602)]);
    }
}

#[test]
fn should_read_each_spelling_as_its_store_is_judged() {
    // The read twins the stores above follow; they are already the spec's
    // behavior and pin the sites the stores must match.
    for (target, reports) in [("(unsafe p).f", 1), ("(unsafe pw).p.f", 2), ("(unsafe *pw).p.f", 1), ("(*pw).p.f", 2)] {
        let statement = format!("let r = {target}; println($\"{{r}}\");");
        let source = store_program(&statement, "");
        let expected = vec![(statement.as_str(), "(", E10600); reports];
        assert_rejected_with(&source, &expected);
    }
}

#[test]
fn should_accept_stores_whose_raw_steps_sit_inside_the_prefix() {
    for (statement, check) in [
        ("unsafe p.f = 4;", "println($\"{s.f}\");"),
        ("unsafe *h.ptr = 5;", "println($\"{x[0]}\");"),
        ("(unsafe *p).f = 4;", "println($\"{s.f}\");"),
        ("(unsafe *p).q.f = 4;", "println($\"{s.q.f}\");"),
        ("unsafe (*pw).p.f = 4;", "println($\"{s.f}\");"),
        ("unsafe (*pw).p.f += 4;", "println($\"{s.f}\");"),
        ("unsafe { (unsafe p).f = 4; }", "println($\"{s.f}\");"),
        ("unsafe { (*pw).p.f = 4; }", "println($\"{s.f}\");"),
        ("unsafe { (unsafe h.ptr)[1] = 4; }", "println($\"{x[1]}\");"),
        ("(unsafe p.q).f = 4;", "println($\"{s.q.f}\");"),
        ("(unsafe p.q).f += 4;", "println($\"{s.q.f}\");"),
        ("(unsafe (*pw).p.q).f = 4;", "println($\"{s.q.f}\");"),
    ] {
        let source = store_program(statement, check);
        let expected = if statement.contains("*h.ptr") { "5\n" } else { "4\n" };
        assert_runs(&source, expected);
    }
}

#[test]
fn should_accept_an_update_whose_raw_steps_sit_inside_the_prefix() {
    // `x++` is `x = x + 1`: the read `(unsafe p.q).f` is accepted, so the
    // update is too.
    for (statement, check) in [
        ("(unsafe p.q).f++;", "println($\"{s.q.f}\");"),
        ("--(unsafe p.q).f;", "println($\"{s.q.f}\");"),
        ("(unsafe (*pw).p.q).f++;", "println($\"{s.q.f}\");"),
    ] {
        let source = store_program(statement, check);
        let expected = if statement.starts_with("--") { "-1\n" } else { "1\n" };
        assert_runs(&source, expected);
    }
}

#[test]
fn should_report_an_update_outside_the_prefix_as_its_unprefixed_twin() {
    // A prefix that covers only the root pointer covers no raw step, so the
    // update reports exactly what `p.f++` reports.
    for (statement, twin) in [("(unsafe p).f++;", "p.f++;"), ("(unsafe h.ptr)[0]++;", "h.ptr[0]++;")] {
        let (_, prefixed) = compile("host", &store_program(statement, ""));
        let (_, plain) = compile("host", &store_program(twin, ""));
        let reports = |output: &Output| -> Vec<String> {
            error_reports(&String::from_utf8_lossy(&output.stderr)).into_iter().map(|(header, _)| header).collect()
        };
        assert_eq!(prefixed.status.code(), Some(1), "{statement}");
        assert!(!reports(&prefixed).is_empty(), "{statement}");
        assert_eq!(reports(&prefixed), reports(&plain), "{statement} against {twin}");
        let expected = if statement.contains('[') { E10602 } else { E10600 };
        assert!(reports(&prefixed).iter().all(|header| header == expected), "{statement}");
    }
    // With the dereference inside the prefix, only the member step through
    // the raw field `p` is outside, as in the read `(unsafe (*pw).p).f`.
    let statement = "(unsafe (*pw).p).f++;";
    assert_rejected_with(&store_program(statement, ""), &[(statement, "(", E10600)]);
}

/// The error codes of `source` with their columns on `line`, shifted so the
/// column is relative to `start`.
fn reports_relative_to(source: &str, line: usize, start: usize) -> Vec<(String, usize)> {
    let (_, result) = compile("host", source);
    assert_eq!(result.status.code(), Some(1), "{source}");
    let prefix = format!("  --> main.clo:{line}:");
    error_reports(&String::from_utf8_lossy(&result.stderr))
        .into_iter()
        .map(|(header, site)| {
            let column: usize = site
                .strip_prefix(&prefix)
                .unwrap_or_else(|| panic!("{source}\nreport off the statement line: {site}"))
                .parse()
                .expect("a column");
            (header, column - start)
        })
        .collect()
}

#[test]
fn should_judge_index_expressions_and_steps_above_the_prefix_as_the_read() {
    // Each index expression and each raw step is judged by whether it sits
    // inside the prefix; the store reports what the read of the same target
    // reports, at the same place within the target.
    let program = |statement: &str| {
        format!(
            "module Probe.Main;
struct A {{ arr: i32[2]; }}
struct HP {{ ptr: raw i32; }}
func main(): i32 {{
    let a = A {{ arr: [1, 2] }};
    let p: raw A = unsafe &a;
    let k: i32 = 0;
    let q: raw i32 = unsafe &k;
    let x: i32[2] = [1, 2];
    let h = HP {{ ptr: unsafe raw i32(&x[0]) }};
    let hp: raw HP = unsafe &h;
    {statement}
    return 0;
}}
"
        )
    };
    for (target, value) in [
        ("(unsafe *p).arr[*q]", " = 1;"),
        ("(unsafe *p).arr[*q]", " += 1;"),
        ("(unsafe *hp).ptr[0]", " = 5;"),
        ("(unsafe *hp).ptr[0]", " += 5;"),
        ("(unsafe hp).ptr[0]", " = 5;"),
        ("(unsafe hp).ptr[0]", " += 5;"),
    ] {
        let store = reports_relative_to(&program(&format!("{target}{value}")), 12, 5);
        let read = reports_relative_to(&program(&format!("let r = {target};")), 12, 13);
        assert!(!store.is_empty(), "{target}{value}");
        assert_eq!(store, read, "{target}{value}");
    }
}

// The volatile intrinsics called as dot calls.

/// Compiles `files` (the first is `main.clo`) for `profile` in a fresh
/// directory and returns the emitted C, or the error reports.
fn emit_files(profile: &str, files: &[(&str, &str)]) -> Result<String, Vec<String>> {
    let scratch = ScratchDir::new();
    for (name, source) in files {
        fs::write(scratch.0.join(name), source).expect("write a fixture module");
    }
    let result = tool(&scratch.0, env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile, "-o", "out.c"])
        .args(files.iter().map(|(name, _)| *name))
        .output()
        .expect("run clc");
    if result.status.code() == Some(0) {
        Ok(fs::read_to_string(scratch.0.join("out.c")).expect("read the emitted C"))
    } else {
        Err(error_reports(&String::from_utf8_lossy(&result.stderr)).into_iter().map(|(header, _)| header).collect())
    }
}

/// Requires the dot-call program and its free-form twin to emit the same C on
/// `host` and `hosted-amiga`.
fn assert_same_c(dot: &[(&str, &str)], free: &[(&str, &str)]) {
    for profile in ["host", "hosted-amiga"] {
        let dot_c = emit_files(profile, dot).unwrap_or_else(|reports| panic!("{profile}: {}\n{reports:?}", dot[0].1));
        let free_c = emit_files(profile, free).unwrap_or_else(|reports| panic!("{profile}: {}\n{reports:?}", free[0].1));
        assert!(dot_c == free_c, "{profile}: the dot form emits other C than its free form\n{}", dot[0].1);
    }
}

/// Requires the dot-call program and its free-form twin to be rejected with
/// the same reports (code and message).
fn assert_same_reports(dot: &str, free: &str) {
    let dot_reports = emit_files("host", &[("main.clo", dot)]).expect_err(dot);
    let free_reports = emit_files("host", &[("main.clo", free)]).expect_err(free);
    assert!(!free_reports.is_empty(), "{free}");
    assert_eq!(dot_reports, free_reports, "{dot}\nagainst\n{free}");
}

const VOLATILE_DOT: &str = "module Probe.Main;
import { println } from std.io;
struct H { p: raw u8; }
func id(x: raw u8): raw u8 { return x; }
func main(): i32 {
    let b: u8[4] = [1, 2, 3, 4];
    let w: u16[2] = [500, 600];
    let d: u32[2] = [70000, 80000];
    let p: raw u8 = unsafe raw u8(&b[0]);
    let p16: raw u16 = unsafe raw u16(&w[0]);
    let p32: raw u32 = unsafe raw u32(&d[0]);
    let h = H { p: unsafe raw u8(&b[1]) };
    unsafe {
        p.writeVolatile8(9);
        h.p.writeVolatile8(8);
        p16.writeVolatile16(501);
        p32.writeVolatile32(70001);
    }
    let a = unsafe p.readVolatile8();
    let c = unsafe (p).readVolatile8();
    let e = unsafe h.p.readVolatile8();
    let f = unsafe id(p).readVolatile8();
    let g = unsafe p16.readVolatile16();
    let k = unsafe p32.readVolatile32();
    println($\"{a} {c} {e} {f} {g} {k}\");
    return 0;
}
";

const VOLATILE_FREE: &str = "module Probe.Main;
import { println } from std.io;
struct H { p: raw u8; }
func id(x: raw u8): raw u8 { return x; }
func main(): i32 {
    let b: u8[4] = [1, 2, 3, 4];
    let w: u16[2] = [500, 600];
    let d: u32[2] = [70000, 80000];
    let p: raw u8 = unsafe raw u8(&b[0]);
    let p16: raw u16 = unsafe raw u16(&w[0]);
    let p32: raw u32 = unsafe raw u32(&d[0]);
    let h = H { p: unsafe raw u8(&b[1]) };
    unsafe {
        writeVolatile8(p, 9);
        writeVolatile8(h.p, 8);
        writeVolatile16(p16, 501);
        writeVolatile32(p32, 70001);
    }
    let a = unsafe readVolatile8(p);
    let c = unsafe readVolatile8((p));
    let e = unsafe readVolatile8(h.p);
    let f = unsafe readVolatile8(id(p));
    let g = unsafe readVolatile16(p16);
    let k = unsafe readVolatile32(p32);
    println($\"{a} {c} {e} {f} {g} {k}\");
    return 0;
}
";

#[test]
fn should_run_the_volatile_intrinsics_as_dot_calls() {
    assert_runs(VOLATILE_FREE, "9 9 8 9 501 70001\n");
    assert_runs(VOLATILE_DOT, "9 9 8 9 501 70001\n");
}

#[test]
fn should_emit_the_free_form_for_each_volatile_dot_call() {
    assert_same_c(&[("main.clo", VOLATILE_DOT)], &[("main.clo", VOLATILE_FREE)]);
}

#[test]
fn should_release_statement_temporaries_as_the_free_form_does() {
    // A statement that owns a temporary next to a dot read releases it right
    // after the statement, exactly as with the free form.
    let program = |read: &str, write: &str| {
        format!(
            "module Probe.Main;
import {{ println }} from std.io;
import {{ stringOf }} from std.text;
struct H {{ p: raw u8; }}
func width(s: String): u8 {{ return u8(len(s)); }}
func main(): i32 {{
    let b: u8[2] = [3, 4];
    let p: raw u8 = unsafe raw u8(&b[0]);
    let h = H {{ p: p }};
    println($\"{{{read}}}\");
    unsafe {{ {write}; }}
    return 0;
}}
"
        )
    };
    let dot = program("unsafe h.p.readVolatile8()", "p.writeVolatile8(width(stringOf(\"abc\")))");
    let free = program("unsafe readVolatile8(h.p)", "writeVolatile8(p, width(stringOf(\"abc\")))");
    assert_same_c(&[("main.clo", &dot)], &[("main.clo", &free)]);
    assert_runs(&dot, "3\n");
}

#[test]
fn should_emit_the_free_form_for_a_module_constant_receiver() {
    // A register base is a module-level raw constant; the program is only
    // emitted, never run, since the address is the hardware's.
    let program = |read: &str, qualified: &str, write: &str| {
        format!(
            "module Probe.Main;
const R8: raw u8 = raw u8(0xDFF006);
func rd(): u8 {{ return unsafe {read}; }}
func rq(): u8 {{ return unsafe {qualified}; }}
func wr(): void {{ unsafe {{ {write}; }} }}
func main(): i32 {{ if (false) {{ wr(); return i32(rd()) + i32(rq()); }} return 0; }}
"
        )
    };
    let dot = program("R8.readVolatile8()", "Probe.Main.R8.readVolatile8()", "R8.writeVolatile8(1)");
    let free = program("readVolatile8(R8)", "readVolatile8(Probe.Main.R8)", "writeVolatile8(R8, 1)");
    assert_same_c(&[("main.clo", &dot)], &[("main.clo", &free)]);
}

#[test]
fn should_emit_the_free_form_for_an_imported_module_constant_receiver() {
    let lib = "module hw;\nexport const REG: raw u16 = raw u16(0xDFF006);\n";
    let program = |plain: &str, qualified: &str| {
        format!(
            "module Probe.Main;
import {{ REG }} from hw;
func rd(): u16 {{ return unsafe {plain}; }}
func rq(): u16 {{ return unsafe {qualified}; }}
func main(): i32 {{ if (false) {{ return i32(rd()) + i32(rq()); }} return 0; }}
"
        )
    };
    let dot = program("REG.readVolatile16()", "hw.REG.readVolatile16()");
    let free = program("readVolatile16(REG)", "readVolatile16(hw.REG)");
    assert_same_c(&[("main.clo", &dot), ("hw.clo", lib)], &[("main.clo", &free), ("hw.clo", lib)]);
}

/// A `main` with `p: raw u8`, `q: raw u8?` and `n: i32` around `statement`.
fn volatile_case(statement: &str) -> String {
    format!(
        "module Probe.Main;
func main(): i32 {{
    let b: u8[4] = [1, 2, 3, 4];
    let p: raw u8 = unsafe raw u8(&b[0]);
    let q: raw u8? = unsafe raw u8(&b[1]);
    let n: i32 = 5;
    {statement}
    return 0;
}}
"
    )
}

#[test]
fn should_report_a_volatile_dot_call_as_its_free_form() {
    for (dot, free) in [
        ("let v = p.readVolatile8();", "let v = readVolatile8(p);"),
        ("let v = (unsafe p).readVolatile8();", "let v = readVolatile8(unsafe p);"),
        ("p.writeVolatile8(1);", "writeVolatile8(p, 1);"),
        ("let v = unsafe p.readVolatile16();", "let v = unsafe readVolatile16(p);"),
        ("let v = unsafe n.readVolatile8();", "let v = unsafe readVolatile8(n);"),
        ("unsafe { p.writeVolatile8(300); }", "unsafe { writeVolatile8(p, 300); }"),
        ("unsafe { p.writeVolatile16(1); }", "unsafe { writeVolatile16(p, 1); }"),
    ] {
        assert_same_reports(&volatile_case(dot), &volatile_case(free));
    }
}

#[test]
fn should_accept_a_nullable_receiver_as_the_free_form_does() {
    let dot = volatile_case("let v = unsafe q.readVolatile8(); unsafe { q.writeVolatile8(v); }");
    let free = volatile_case("let v = unsafe readVolatile8(q); unsafe { writeVolatile8(q, v); }");
    assert_same_c(&[("main.clo", &dot)], &[("main.clo", &free)]);
}

#[test]
fn should_report_the_written_argument_count_of_a_volatile_dot_call() {
    for statement in [
        "let v = unsafe p.readVolatile8(1);",
        "unsafe { p.writeVolatile8(); }",
        "unsafe { p.writeVolatile8(1, 2); }",
    ] {
        let source = volatile_case(statement);
        let reports = emit_files("host", &[("main.clo", &source)]).expect_err(&source);
        assert_eq!(reports.len(), 1, "{source}\n{reports:?}");
        assert!(reports[0].starts_with("error E10308: wrong number of arguments for '"), "{source}\n{reports:?}");
    }
}

#[test]
fn should_call_a_callable_field_named_like_a_volatile_intrinsic() {
    let source = "module Probe.Main;
import { println } from std.io;
struct F { readVolatile8: func(): u8; }
func seven(): u8 { return 7; }
func main(): i32 {
    let f = F { readVolatile8: seven };
    println($\"{f.readVolatile8()}\");
    return 0;
}
";
    assert_runs(source, "7\n");
}

#[test]
fn should_judge_a_generic_volatile_receiver_per_instance_as_the_free_form() {
    let program = |bare: &str, member: &str, call: &str| {
        format!(
            "module Probe.Main;
import {{ println }} from std.io;
struct C {{ p: raw u8; }}
func gd<T>(x: T): u8 {{ return unsafe {bare}; }}
func gm<U>(c: U): u8 {{ return unsafe {member}; }}
func main(): i32 {{
    let b: u8[2] = [5, 6];
    let p: raw u8 = unsafe raw u8(&b[0]);
    {call}
    return 0;
}}
"
        )
    };
    let call = "println($\"{gd(p)} {gm(C { p: p })}\");";
    let dot = program("x.readVolatile8()", "c.p.readVolatile8()", call);
    let free = program("readVolatile8(x)", "readVolatile8(c.p)", call);
    assert_runs(&free, "5 5\n");
    assert_runs(&dot, "5 5\n");
    assert_same_c(&[("main.clo", &dot)], &[("main.clo", &free)]);
    let at_i32 = "println($\"{gd(3)}\");";
    assert_same_reports(
        &program("x.readVolatile8()", "c.p.readVolatile8()", at_i32),
        &program("readVolatile8(x)", "readVolatile8(c.p)", at_i32),
    );
}

#[test]
fn should_keep_a_volatile_dot_call_in_a_module_initializer_unresolved() {
    // A module-level initializer is emitted from its written form, so only the
    // free spelling is accepted there; the dot form keeps its rejection
    // instead of emitting C that does not build.
    let dot = "module Probe.Main;
const R8: raw u8 = raw u8(0xDFF006);
let V: u8 = unsafe R8.readVolatile8();
func main(): i32 { return i32(V); }
";
    let reports = emit_files("host", &[("main.clo", dot)]).expect_err(dot);
    assert_eq!(reports, vec!["error E10212: 'readVolatile8' is not a member of 'raw u8'".to_owned()], "{dot}");
    let free = dot.replace("R8.readVolatile8()", "readVolatile8(R8)");
    emit_files("host", &[("main.clo", &free)]).unwrap_or_else(|reports| panic!("{free}\n{reports:?}"));
}

#[test]
fn should_judge_a_store_through_a_raw_element_as_its_read() {
    // An element step keeps the element's type, so a member step through a
    // raw element is a dereference on a store as on a read.
    let program = |statement: &str| {
        format!(
            "module Probe.Main;
struct S {{ f: i32; }}
func main(): i32 {{
    let s = S {{ f: 0 }};
    let p: raw S = unsafe &s;
    let ps: raw S[2] = [p, p];
    {statement}
    return 0;
}}
"
        )
    };
    for (target, value) in [("ps[0].f", " = 7;"), ("ps[1].f", " += 2;"), ("(unsafe ps)[0].f", " = 1;"), ("(unsafe ps[0]).f", " = 1;")] {
        let store = reports_relative_to(&program(&format!("{target}{value}")), 7, 5);
        let read = reports_relative_to(&program(&format!("let r = {target};")), 7, 13);
        assert!(!store.is_empty(), "{target}{value}");
        assert_eq!(store, read, "{target}{value}");
    }
    let accepted = program("unsafe ps[0].f = 7; unsafe { ps[1].f += 2; }");
    assert_runs(&accepted.replace("return 0;", "return s.f - 9;"), "");
}

#[test]
fn should_read_a_nullable_module_receiver_as_the_free_form_does() {
    let program = |read: &str| {
        format!(
            "module Probe.Main;
let B: u8 = 7;
func main(): i32 {{
    let q: raw u8? = unsafe &B;
    let v = unsafe {read};
    return i32(v) - 7;
}}
"
        )
    };
    assert_same_c(
        &[("main.clo", &program("q.readVolatile8()"))],
        &[("main.clo", &program("readVolatile8(q)"))],
    );
    let global = |read: &str| {
        format!(
            "module Probe.Main;
const R8: raw u8 = raw u8(0xDFF006);
let QN: raw u8? = R8;
func rd(): u8 {{ return unsafe {read}; }}
func main(): i32 {{ if (false) {{ return i32(rd()); }} return 0; }}
"
        )
    };
    assert_same_c(
        &[("main.clo", &global("QN.readVolatile8()"))],
        &[("main.clo", &global("readVolatile8(QN)"))],
    );
}
