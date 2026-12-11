//! Specification tests for checker parity on raw writes, generic dot forms,
//! imported enum members, `ffi` names, and generic `switch` scrutinees.
//!
//! A generic instance reports what its concrete twin reports, an `unsafe`
//! prefix covers its whole store target, and a write whose path crosses a
//! raw pointer writes the pointee. Expectations come from the specification
//! and from the concrete, free-form, or module-local twin of each program.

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
        let path = root.join(format!("clc-g0-leftovers-{}-{sequence}", std::process::id()));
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

/// Compiles `main.clo` plus any extra modules for `profile`.
fn compile_files(profile: &str, files: &[(&str, &str)]) -> (ScratchDir, Output) {
    let scratch = ScratchDir::new();
    for (name, source) in files {
        fs::write(scratch.0.join(name), source).expect("write a fixture module");
    }
    let mut command = tool(&scratch.0, env!("CARGO_BIN_EXE_clc"));
    command.args(["--profile", profile, "-o", "out.c"]);
    command.args(files.iter().map(|(name, _)| *name));
    let result = command.output().expect("run clc");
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

/// Pins the exact error reports, each located by an anchor and a site in
/// `main.clo`, and requires that no C was written.
fn assert_rejected_with(profile: &str, files: &[(&str, &str)], expected: &[(&str, &str, &str)]) {
    let (scratch, result) = compile_files(profile, files);
    let source = files[0].1;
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

/// Pins the single source error on `host` and requires that no C was written.
fn assert_rejected_after(source: &str, anchor: &str, at: &str, diagnostic: &str) {
    assert_rejected_with("host", &[("main.clo", source)], &[(anchor, at, diagnostic)]);
}

/// Strict-builds accepted host C and runs it under the active sanitizers.
fn run_files(files: &[(&str, &str)]) -> Output {
    let (scratch, result) = compile_files("host", files);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}\n{}",
        files[0].1,
        String::from_utf8_lossy(&result.stderr)
    );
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
        "{}\nstrict C build failed:\n{}",
        files[0].1,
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
    let result = run_files(&[("main.clo", source)]);
    assert_eq!(result.status.code(), Some(0), "{source}\n{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout), stdout, "{source}\n{result:?}");
    assert!(result.stderr.is_empty(), "{source}\n{}", String::from_utf8_lossy(&result.stderr));
}

const E10218: &str = "error E10218: condition must be 'bool'";
const E10600: &str = "error E10600: dereference of a raw pointer requires 'unsafe'";
const E10602: &str = "error E10602: pointer arithmetic requires 'unsafe'";

// A raw-pointer sum used as a condition at a generic instance.

const RAW_MEMBER: &str = "module Probe.Main;
struct S { v: raw u8; }
";

fn raw_member_instance(body: &str) -> String {
    format!(
        "{RAW_MEMBER}func f<T>(c: T): void {{ {body} }}
func main(): i32 {{ let b: u8 = 0; f<S>(S {{ v: unsafe &b }}); return 0; }}
"
    )
}

#[test]
fn should_report_only_the_condition_for_a_generic_raw_sum_in_an_if() {
    let source = raw_member_instance("if (c.v + 1) { }");
    assert_rejected_after(&source, "if (", "c.v + 1", E10218);
}

#[test]
fn should_report_only_the_condition_for_a_generic_raw_sum_in_an_assert() {
    let source = raw_member_instance("assert(c.v + 1, \"m\");");
    assert_rejected_after(&source, "assert(", "c.v + 1", E10218);
}

#[test]
fn should_keep_the_unsafe_report_for_a_generic_raw_sum_that_is_not_a_condition() {
    let source = raw_member_instance("let q = c.v + 1;");
    assert_rejected_after(&source, "let q", "c.v + 1", E10602);
}

#[test]
fn should_keep_the_unsafe_report_for_a_generic_raw_sum_inside_an_accepted_condition() {
    // The concrete twin reports at the parenthesized operation.
    let source = raw_member_instance("if ((c.v + 1) == c.v) { }");
    assert_rejected_after(&source, "if (", "(c.v + 1)", E10602);
}

// An `unsafe` prefix covers the pointer expression of a raw store target.

const HP: &str = "module Probe.Main;
struct HP { ptr: raw i32; }
";

#[test]
fn should_accept_a_prefixed_store_through_a_dereference_in_the_pointer_expression() {
    let source = format!(
        "{HP}func main(): i32 {{
    let n: i32 = 1;
    let h = HP {{ ptr: unsafe &n }};
    let hp: raw HP = unsafe &h;
    unsafe *hp.ptr = 11;
    return n - 11;
}}
"
    );
    assert_runs(&source, "");
}

#[test]
fn should_accept_a_prefixed_projected_store_through_a_dereference_in_the_pointer_expression() {
    let source = "module Probe.Main;
struct A { a: i32; b: i32; }
struct HP { ptr: raw A; }
func main(): i32 {
    let n = A { a: 1, b: 2 };
    let h = HP { ptr: unsafe &n };
    let hp: raw HP = unsafe &h;
    unsafe (*hp.ptr).a = 11;
    return n.a - 11 + n.b - 2;
}
";
    assert_runs(source, "");
}

#[test]
fn should_keep_both_dereference_reports_without_a_prefix() {
    let source = format!(
        "{HP}func main(): i32 {{
    let n: i32 = 1;
    let h = HP {{ ptr: unsafe &n }};
    let hp: raw HP = unsafe &h;
    *hp.ptr = 11;
    return n - 11;
}}
"
    );
    assert_rejected_with(
        "host",
        &[("main.clo", &source)],
        &[("*hp.ptr = 11", "*hp", E10600), ("*hp.ptr = 11", "hp.ptr", E10600)],
    );
}

#[test]
fn should_keep_the_right_hand_side_outside_the_prefix() {
    let source = format!(
        "{HP}func main(): i32 {{
    let n: i32 = 1;
    let m: i32 = 5;
    let q: raw i32 = unsafe &m;
    let h = HP {{ ptr: unsafe &n }};
    let hp: raw HP = unsafe &h;
    unsafe *hp.ptr = *q;
    return n - 5;
}}
"
    );
    assert_rejected_after(&source, "unsafe *hp.ptr", "*q", E10600);
}

// A write whose path crosses a raw pointer writes the pointee.

const S_H: &str = "module Probe.Main;
struct S { f: i32; }
struct H { ptr: raw S; }
";

#[test]
fn should_accept_a_pointee_write_through_a_raw_field_of_a_read_only_parameter() {
    let source = format!(
        "{S_H}func put(h: H): void {{ unsafe {{ h.ptr.f = 4; }} }}
func main(): i32 {{ let s = S {{ f: 0 }}; put(H {{ ptr: unsafe &s }}); return s.f - 4; }}
"
    );
    assert_runs(&source, "");
}

#[test]
fn should_accept_an_element_write_through_a_raw_field_of_a_read_only_parameter() {
    let source = "module Probe.Main;
struct H { ptr: raw i32; }
func put(h: H): void { unsafe { h.ptr[0] = 4; } }
func main(): i32 { let n: i32 = 0; put(H { ptr: unsafe &n }); return n - 4; }
";
    assert_runs(source, "");
}

#[test]
fn should_accept_a_pointee_write_through_a_const_raw_local() {
    let source = format!(
        "{S_H}func main(): i32 {{ let s = S {{ f: 0 }}; const q: raw S = unsafe &s; unsafe {{ q.f = 5; }} return s.f - 5; }}
"
    );
    assert_runs(&source, "");
}

#[test]
fn should_accept_a_pointee_write_through_a_copy_captured_raw_pointer() {
    let source = format!(
        "{S_H}func main(): i32 {{ let s = S {{ f: 0 }}; let p: raw S = unsafe &s; ([p] () => {{ unsafe {{ p.f = 4; }} }})(); return s.f - 4; }}
"
    );
    assert_runs(&source, "");
}

#[test]
fn should_keep_the_report_for_a_write_to_the_raw_field_itself() {
    let source = format!(
        "{S_H}func put(h: H, r: raw S): void {{ h.ptr = r; }}
func main(): i32 {{ let s = S {{ f: 0 }}; put(H {{ ptr: unsafe &s }}, unsafe &s); return 0; }}
"
    );
    assert_rejected_after(
        &source,
        "{ h.ptr",
        "h.ptr",
        "error E10024: cannot write through read-only parameter 'h'",
    );
}

#[test]
fn should_keep_the_report_for_a_write_to_a_const_raw_local_itself() {
    let source = format!(
        "{S_H}func main(): i32 {{ let s = S {{ f: 0 }}; const q: raw S = unsafe &s; q = unsafe &s; return 0; }}
"
    );
    assert_rejected_after(&source, "q = unsafe", "q", "error E10023: cannot assign to immutable 'q'");
}

#[test]
fn should_keep_the_report_for_a_write_to_a_copy_captured_raw_pointer_itself() {
    let source = format!(
        "{S_H}func main(): i32 {{ let s = S {{ f: 0 }}; let p: raw S = unsafe &s; let r: raw S = unsafe &s; ([p, r] () => {{ p = r; }})(); return 0; }}
"
    );
    assert_rejected_after(
        &source,
        "{ p = r",
        "p = r",
        "error E10402: cannot write captured 'p' without '[borrow p]'",
    );
}

#[test]
fn should_keep_the_report_for_a_field_write_that_crosses_no_raw_pointer() {
    let source = "module Probe.Main;
struct S { f: i32; }
struct H { ptr: raw S; s: S; }
func put(h: H): void { h.s.f = 1; }
func main(): i32 { let s = S { f: 0 }; put(H { ptr: unsafe &s, s: S { f: 0 } }); return 0; }
";
    assert_rejected_after(
        source,
        "{ h.s",
        "h.s",
        "error E10024: cannot write through read-only parameter 'h'",
    );
}

#[test]
fn should_report_only_the_dereference_for_a_raw_field_write_outside_unsafe() {
    let source = format!(
        "{S_H}func put(h: H): void {{ h.ptr.f = 4; }}
func main(): i32 {{ let s = S {{ f: 0 }}; put(H {{ ptr: unsafe &s }}); return s.f - 4; }}
"
    );
    assert_rejected_after(&source, "{ h.ptr", "h.ptr", E10600);
}

#[test]
fn should_reject_a_generated_owner_stored_through_a_raw_field_of_a_parameter() {
    let source = "module Probe.Main;
import { stringOf } from std.text;
struct H { ptr: raw str; }
func put(h: H): void { unsafe { h.ptr[0] = stringOf(\"t\"); } }
func main(): i32 { let v: str = \"a\"; put(H { ptr: unsafe &v }); return 0; }
";
    assert_rejected_after(
        source,
        "h.ptr[0] =",
        "stringOf",
        "error E10030: borrow of a compiler-generated owner does not live long enough",
    );
}

#[test]
fn should_reject_a_generated_owner_stored_through_a_copy_captured_raw_pointer() {
    let source = "module Probe.Main;
import { String, stringOf } from std.text;
func view(s: String): str { return s; }
func main(): i32 {
    let v: str = \"a\";
    let p: raw str = unsafe &v;
    ([p] () => { unsafe { p[0] = view(stringOf(\"x\")); } })();
    return 0;
}
";
    assert_rejected_after(
        source,
        "p[0] =",
        "view(",
        "error E10030: borrow of a compiler-generated owner does not live long enough",
    );
}

#[test]
fn should_accept_a_kept_owner_stored_through_a_const_raw_local_as_its_let_twin() {
    let source = "module Probe.Main;
import { println } from std.io;
import { String, stringOf } from std.text;
func view(s: String): str { return s; }
func main(): i32 {
    let v: str = \"a\";
    let pv: raw str = unsafe &v;
    const q: raw str = pv;
    unsafe { q[0] = view(stringOf(\"x\")); }
    println(v);
    return 0;
}
";
    assert_runs(source, "x\n");
}

#[test]
fn should_accept_pointee_writes_through_nested_raw_steps_in_a_capture() {
    let source = format!(
        "{S_H}func main(): i32 {{
    let s = S {{ f: 0 }};
    let h = H {{ ptr: unsafe &s }};
    let hs: H[1] = [h];
    ([h] () => {{ unsafe {{ h.ptr.f = 4; }} }})();
    ([hs] () => {{ unsafe {{ hs[0].ptr.f += 3; }} }})();
    ([h] () => {{ unsafe {{ h.ptr.f++; }} }})();
    return s.f - 8;
}}
"
    );
    assert_runs(&source, "");
}

#[test]
fn should_accept_a_pointee_write_after_an_element_step_through_a_read_only_parameter() {
    let source = format!(
        "{S_H}func put(hs: H[2]): void {{ unsafe {{ hs[1].ptr.f = 7; }} }}
func main(): i32 {{ let s = S {{ f: 0 }}; let t = S {{ f: 0 }}; put([H {{ ptr: unsafe &s }}, H {{ ptr: unsafe &t }}]); return t.f - 7 + s.f; }}
"
    );
    assert_runs(&source, "");
}

#[test]
fn should_accept_prefixed_stores_whose_pointer_expression_needs_unsafe() {
    let source = "module Probe.Main;
func main(): i32 {
    let xs: i32[2] = [1, 2];
    let p: raw i32 = unsafe &xs[0];
    let x: i32 = 0;
    unsafe *(p + 1) = 9;
    unsafe *(&x) = 5;
    return xs[1] - 9 + x - 5;
}
";
    assert_runs(source, "");
}

// `null.panic()` is the free form `panic(null)`.

#[test]
fn should_report_an_unsafe_wrapped_null_panic_receiver_as_the_free_form_does() {
    let source = "module Probe.Main;
func main(): i32 { (unsafe null).panic(); return 0; }
";
    assert_rejected_after(source, "(unsafe null)", "(unsafe null)", "error E10012: 'null' is not allowed here");
}

#[test]
fn should_report_a_null_panic_receiver_as_the_free_form_does() {
    let source = "module Probe.Main;
func main(): i32 { null.panic(); return 0; }
";
    assert_rejected_after(source, "null.panic", "null", "error E10012: 'null' is not allowed here");
}
