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

// An imported enum member is judged as its module-local twin is.

const LIB: &str = "module lib;\nexport enum Color: u8 { red, green, blue }\n";

/// The imported program and its module-local twin: the twin declares the
/// enum where the imported program imports it.
fn imported_and_twin(body: &str) -> (String, String) {
    let imported = format!("module m;\nimport {{ println }} from std.io;\nimport {{ Color }} from lib;\n{body}\n");
    let twin = format!("module m;\nimport {{ println }} from std.io;\nenum Color: u8 {{ red, green, blue }}\n{body}\n");
    (imported, twin)
}

/// Requires the imported program to report exactly `diagnostic` at `at`
/// after `anchor`, and its module-local twin the same report at the same
/// place, both writing no C.
fn assert_imported_like_twin(body: &str, anchor: &str, at: &str, diagnostic: &str) {
    let (imported, twin) = imported_and_twin(body);
    assert_rejected_with("host", &[("main.clo", &twin)], &[(anchor, at, diagnostic)]);
    assert_rejected_with("host", &[("main.clo", &imported), ("lib.clo", LIB)], &[(anchor, at, diagnostic)]);
}

#[test]
fn should_report_an_imported_member_array_element_as_not_formattable() {
    assert_imported_like_twin(
        "func main(): i32 { let arr = [Color.red, Color.blue]; println($\"{arr[0]}\"); return 0; }",
        "println(",
        "arr[0]",
        "error E10500: type 'Color' is not formattable",
    );
}

#[test]
fn should_reject_a_float_stored_into_a_local_inferred_from_an_imported_member() {
    assert_imported_like_twin(
        "func main(): i32 { let q = Color.green; q = 1.5; return 0; }",
        "q = 1.5",
        "1.5",
        "error E10200: cannot convert 'f64' to 'Color' implicitly",
    );
}

#[test]
fn should_reject_members_and_dot_calls_through_a_local_inferred_from_an_imported_member() {
    for (body, anchor, at, diagnostic) in [
        ("func main(): i32 { let q = Color.green; println(q.name()); return 0; }", "println(", "q.name", "error E10212: 'name' is not a member of 'Color'"),
        ("func main(): i32 { let q = Color.green; let r = q.red; return r; }", "let r", "q.red", "error E10212: 'red' is not a member of 'Color'"),
        ("func main(): i32 { let q = Color.green; let n = q.len(); return 0; }", "let n", "q.len", "error E10200: len is not defined for 'Color'"),
        ("func main(): i32 { let q = Color.green; q.assert(\"m\"); return 0; }", "q.assert", "q.assert", "error E10218: condition must be 'bool'"),
    ] {
        assert_imported_like_twin(body, anchor, at, diagnostic);
    }
}

#[test]
fn should_reject_intrinsic_dot_calls_on_imported_member_receivers() {
    for (body, anchor, at, diagnostic) in [
        ("func main(): i32 { (Color.red).assert(\"m\"); return 0; }", "(Color.red)", "(Color.red)", "error E10218: condition must be 'bool'"),
        ("func main(): i32 { let ok = true; (ok ? Color.red : Color.blue).assert(\"m\"); return 0; }", "(ok ?", "(ok ?", "error E10218: condition must be 'bool'"),
        ("func main(): i32 { (Color.red).panic(); return 0; }", "(Color.red)", "(Color.red)", "error E10212: 'panic' is not a member of 'Color'"),
    ] {
        assert_imported_like_twin(body, anchor, at, diagnostic);
    }
}

#[test]
fn should_reject_conditions_over_imported_members_with_null_or_opaque_arms() {
    assert_imported_like_twin(
        "func main(): i32 { let ok = true; if (ok ? Color.blue : null) { } return 0; }",
        "if (",
        "ok ? Color",
        "error E10218: condition must be 'bool'",
    );
    assert_imported_like_twin(
        "struct X { c: Color; }\nfunc h<T>(x: T, ok: bool): i32 { if (ok ? Color.green : x.c) { return 1; } return 0; }\nfunc main(): i32 { return h(X { c: Color.red }, true); }",
        "if (",
        "ok ? Color",
        "error E10218: condition must be 'bool'",
    );
}

#[test]
fn should_instantiate_a_generic_call_at_the_imported_enum() {
    let (imported, twin) = imported_and_twin(
        "func f<T>(x: T): T { return x; }\nfunc main(): i32 { let c = f(Color.red); let q = Color.green; let d = f(q); if (c == Color.red && d == Color.green) { println(\"ok\"); } return 0; }",
    );
    for files in [vec![("main.clo", imported.as_str()), ("lib.clo", LIB)], vec![("main.clo", twin.as_str())]] {
        let result = run_files(&files);
        assert_eq!(result.status.code(), Some(0), "{}\n{result:?}", files[0].1);
        assert_eq!(String::from_utf8_lossy(&result.stdout), "ok\n", "{}\n{result:?}", files[0].1);
    }
}

#[test]
fn should_reject_a_generic_call_that_mixes_an_imported_member_with_another_type() {
    assert_imported_like_twin(
        "func g<T>(a: T, b: T): T { return a; }\nfunc main(): i32 { let c = g(1, Color.red); return 0; }",
        "g(1,",
        "1,",
        "error E10200: cannot convert 'i32' to 'Color' implicitly",
    );
    assert_imported_like_twin(
        "func g<T>(a: T, b: T): T { return a; }\nfunc main(): i32 { let x: i32 = 2; let c = g(x, Color.blue); return 0; }",
        "g(x,",
        "Color.blue",
        "error E10200: cannot convert 'Color' to 'i32' implicitly",
    );
}

// Generic `assert` and `panic` dot forms are their free forms.

#[test]
fn should_panic_with_a_type_parameter_receiver_as_the_free_form_does() {
    let source = "module m;\nfunc h<T>(x: T): void { x.panic(); }\nfunc main(): i32 { h(\"s\"); return 0; }\n";
    let result = run_files(&[("main.clo", source)]);
    assert!(result.status.code() != Some(0), "{source}\n{result:?}");
    assert!(result.stdout.is_empty(), "{source}\n{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stderr).lines().next(), Some("panic: s"), "{source}\n{result:?}");
}

#[test]
fn should_report_a_non_text_type_parameter_panic_receiver_at_the_instance() {
    let source = "module m;\nfunc h<T>(x: T): void { x.panic(); }\nfunc main(): i32 { h(1); return 0; }\n";
    assert_rejected_after(source, "x.panic", "x.panic", "error E10200: cannot convert 'i32' to 'str' implicitly");
}

#[test]
fn should_assert_a_member_of_a_type_parameter_value_as_the_free_form_does() {
    let dot = "module m;\nstruct C { v: bool; }\nfunc g<T>(c: T): void { c.v.assert(\"m\"); }\nfunc main(): i32 { g(C { v: true }); g(C { v: false }); return 0; }\n";
    let free = dot.replace("c.v.assert(\"m\")", "assert(c.v, \"m\")");
    let dot_run = run_files(&[("main.clo", dot)]);
    let free_run = run_files(&[("main.clo", &free)]);
    assert!(dot_run.status.code() != Some(0), "{dot}\n{dot_run:?}");
    assert_eq!(dot_run.status.code(), free_run.status.code(), "{dot}\n{dot_run:?}\n{free_run:?}");
    assert_eq!(dot_run.stdout, free_run.stdout);
    assert_eq!(
        String::from_utf8_lossy(&dot_run.stderr).lines().next(),
        String::from_utf8_lossy(&free_run.stderr).lines().next()
    );
    let first = String::from_utf8_lossy(&dot_run.stderr).lines().next().unwrap_or_default().to_owned();
    assert!(first.starts_with("error E11213"), "{first}");
}

#[test]
fn should_report_a_non_bool_member_assert_receiver_at_the_instance() {
    let source = "module m;\nstruct C { v: i32; }\nfunc g<T>(c: T): void { c.v.assert(\"m\"); }\nfunc main(): i32 { g(C { v: 1 }); return 0; }\n";
    assert_rejected_after(source, "c.v.assert", "c.v", "error E10218: condition must be 'bool'");
}

#[test]
fn should_keep_rejecting_a_text_member_panic_receiver_and_a_callable_field() {
    // `panic(c.m)` itself emits C that does not build, so the dot form stays
    // rejected; a callable `assert` field cannot be called through the
    // intrinsic at an instance.
    let text = "module m;\nimport { String, stringOf } from std.text;\nstruct C { m: String; }\nfunc g<T>(c: T): void { c.m.panic(); }\nfunc main(): i32 { g(C { m: stringOf(\"boom\") }); return 0; }\n";
    assert_rejected_after(text, "c.m.panic", "c.m.panic", "error E10212: 'panic' is not a member of 'String'");
    let field = "module m;\nimport { println } from std.io;\nstruct S { assert: func(i32): void; }\nfunc say(n: i32): void { println($\"{n}\"); }\nfunc g<T>(c: T): void { c.assert(1); }\nfunc main(): i32 { g(S { assert: say }); return 0; }\n";
    assert_rejected_after(field, "c.assert", "c", "error E10218: condition must be 'bool'");
    let member_field = "module m;\nimport { println } from std.io;\nstruct F { assert: func(str): void; }\nstruct C { v: F; }\nfunc say(s: str): void { println(s); }\nfunc g<T>(c: T): void { c.v.assert(\"called\"); }\nfunc main(): i32 { g(C { v: F { assert: say } }); return 0; }\n";
    assert_rejected_after(member_field, "c.v.assert", "c.v", "error E10218: condition must be 'bool'");
}

#[test]
fn should_call_a_callable_assert_field_on_a_concrete_receiver() {
    let source = "module m;\nimport { println } from std.io;\nstruct S { assert: func(i32): void; }\nfunc say(n: i32): void { println($\"{n}\"); }\nfunc main(): i32 { let s = S { assert: say }; s.assert(7); return 0; }\n";
    assert_runs(source, "7\n");
}

// A generic `switch` scrutinee is typed at each instance.

/// A program whose generic `sw` switches on `scrutinee` over a `C` built
/// from `fields`, with the helpers the shapes call.
fn switch_program(members: &str, scrutinee: &str, value: &str) -> String {
    format!(
        "module m;
struct P {{ a: i32; }}
struct C {{ {members} }}
func id<U>(x: U): U {{ return x; }}
func val(x: f64): f64 {{ return x; }}
func sw<T>(c: T, ok: bool): i32 {{ switch ({scrutinee}) {{ default: return 0; }} return 9; }}
func main(): i32 {{ return sw(C {{ {value} }}, true); }}
"
    )
}

#[test]
fn should_reject_float_generic_scrutinee_shapes_at_the_instance() {
    let float = ("v: f64; w: f64;", "v: 1.5, w: 2.0");
    let floats = ("v: f64[2];", "v: [1.5, 2.0]");
    for ((members, value), scrutinee) in [
        (float, "id(c.v)"),
        (float, "c.v.val()"),
        (float, "ok ? c.v : c.w"),
        (floats, "c.v[0] + c.v[1]"),
        (floats, "c.v[0] * 2"),
        (float, "(c.v + c.w) * (c.v - c.w)"),
        (float, "-(c.v * c.v)"),
    ] {
        let source = switch_program(members, scrutinee, value);
        assert_rejected_after(&source, "switch (", scrutinee, "error E10222: operator 'switch' is not defined for 'f64'");
    }
}

#[test]
fn should_reject_struct_generic_scrutinee_shapes_at_the_instance() {
    for scrutinee in ["id(c.v)", "ok ? c.v : c.w"] {
        let source = switch_program("v: P; w: P;", scrutinee, "v: P { a: 1 }, w: P { a: 2 }");
        assert_rejected_after(&source, "switch (", scrutinee, "error E10222: operator 'switch' is not defined for 'P'");
    }
}

#[test]
fn should_run_integer_generic_scrutinee_shapes_as_their_concrete_twins() {
    let source = "module m;
struct C { v: i32; w: i32; xs: u8[2]; }
func id<U>(x: U): U { return x; }
func val(x: i32): i32 { return x; }
func sw<T>(c: T, ok: bool): i32 {
    switch (id(c.v)) { case 3: break; default: return 1; }
    switch (c.v.val()) { case 3: break; default: return 2; }
    switch (ok ? c.v : c.w) { case 3: break; default: return 3; }
    switch (-(c.v * c.w)) { case -12: break; default: return 4; }
    switch ((c.v + c.w) * (c.v - c.w)) { case -7: break; default: return 5; }
    switch (c.xs[0] + c.xs[1]) { case 9: break; default: return 6; }
    return 0;
}
func main(): i32 { return sw(C { v: 3, w: 4, xs: [4, 5] }, true); }
";
    assert_runs(source, "");
}

#[test]
fn should_run_bool_and_enum_generic_scrutinee_calls_and_conditionals() {
    let source = "module m;
enum E: u8 { a, b }
struct C { v: bool; w: bool; e: E; f: E; }
func id<U>(x: U): U { return x; }
func sw<T>(c: T, ok: bool): i32 {
    switch (id(c.v)) { case true: break; default: return 1; }
    switch (ok ? c.v : c.w) { case true: break; default: return 2; }
    switch (id(c.e)) { case E.b: break; default: return 3; }
    switch (ok ? c.e : c.f) { case E.b: break; default: return 4; }
    return 0;
}
func main(): i32 { return sw(C { v: true, w: false, e: E.b, f: E.a }, true); }
";
    assert_runs(source, "");
}

#[test]
fn should_report_only_the_operator_for_a_bool_arithmetic_scrutinee() {
    let source = switch_program("v: bool; w: bool;", "c.v * c.w", "v: true, w: false");
    assert_rejected_after(&source, "switch (", "c.v", "error E10222: operator '*' is not defined for 'bool'");
}

#[test]
fn should_keep_the_existing_switch_and_condition_reports() {
    let float = "module m;\nfunc sw(x: f64): i32 { switch (x) { default: return 0; } return 9; }\nfunc main(): i32 { return sw(1.0); }\n";
    assert_rejected_after(float, "switch (", "x", "error E10222: operator 'switch' is not defined for 'f64'");
    let generic = "module m;\nfunc sw<T>(x: T): i32 { switch (x) { default: return 0; } return 9; }\nfunc main(): i32 { return sw<f64>(1.0); }\n";
    assert_rejected_after(generic, "switch (", "x", "error E10222: operator 'switch' is not defined for 'f64'");
    let condition = switch_program("v: f64; w: f64;", "1", "v: 1.5, w: 2.0").replace("switch (1) { default: return 0; }", "if (ok ? c.v : c.w) { return 1; }");
    assert_rejected_after(&condition, "if (", "ok ? c.v", "error E10218: condition must be 'bool'");
}

#[test]
fn should_reject_a_float_scrutinee_held_in_a_local_inferred_from_a_member_read() {
    let source = "module m;\nstruct C { v: f64; }\nfunc sw<T>(c: T): i32 { let d = c.v; switch (d) { default: return 0; } return 9; }\nfunc main(): i32 { return sw(C { v: 1.5 }); }\n";
    assert_rejected_after(source, "switch (", "d)", "error E10222: operator 'switch' is not defined for 'f64'");
}

// `ffi` names the unit's headers declare, and GCC built-ins with another
// type.

const HEADER_DECLARATION_HELP: &str = "  help: the target's C headers declare this name as a type, an object, or a constant, so no C function can have it and it cannot be bound with ffi; bind a differently named C wrapper";
const BUILTIN_MISMATCH_HELP: &str = "  help: the target's C compiler has a built-in function of this name with another type, so this prototype does not build; declare the binding with the built-in's own parameter and return types, or bind a differently named C wrapper";

fn ffi_program(declaration: &str, body: &str) -> String {
    format!("module m;\nffi c {{\n    {declaration}\n}}\nfunc main(): i32 {{ {body} return 0; }}\n")
}

/// Pins one `E11101` at the binding's name with `help`, and no C.
fn assert_ffi_rejected(profile: &str, declaration: &str, name: &str, help: &str) {
    let source = ffi_program(declaration, "");
    let (scratch, result) = compile_files(profile, &[("main.clo", &source)]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{profile}: {source}\n{stderr}");
    assert!(!scratch.0.join("out.c").try_exists().expect("check output C"), "{source}\nemitted C");
    let (line, column) = site_of(&source, declaration, &format!("{name}("));
    assert_eq!(
        error_reports(&stderr),
        [(
            format!("error E11101: duplicate declaration of '{name}' in module 'm'"),
            format!("  --> main.clo:{line}:{column}")
        )],
        "{profile}: {source}\n{stderr}"
    );
    assert!(stderr.lines().any(|line| line == help), "{profile}: {source}\n{stderr}");
}

/// Requires the binding to compile without a diagnostic on `profile`.
fn assert_ffi_accepted(profile: &str, declaration: &str, body: &str) -> (ScratchDir, String) {
    let source = ffi_program(declaration, body);
    let (scratch, result) = compile_files(profile, &[("main.clo", &source)]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{profile}: {source}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    (scratch, source)
}

/// Builds accepted hosted-amiga C with the strict m68k line when the SDK
/// compiler is present.
fn assert_m68k_strict_compiles(scratch: &ScratchDir, source: &str) {
    let available = Command::new("m68k-amigaos-gcc").arg("--version").output().is_ok_and(|out| out.status.success());
    if !available {
        eprintln!("skip: m68k-amigaos-gcc is absent");
        return;
    }
    let built = tool(&scratch.0, "m68k-amigaos-gcc")
        .args(["-std=c99", "-mcrt=nix20", "-m68000", "-fwrapv", "-O0", "-Wall", "-Wextra", "-Werror", "-c", "out.c", "-o", "out.o"])
        .output()
        .expect("run m68k-amigaos-gcc");
    assert!(built.status.success(), "{source}\nm68k strict compile failed:\n{}", String::from_utf8_lossy(&built.stderr));
}

#[test]
fn should_reject_ffi_functions_named_like_host_header_typedefs() {
    for (declaration, name) in [
        ("func size_t(): u32;", "size_t"),
        ("func FILE(): u32;", "FILE"),
        ("func div_t(): u32;", "div_t"),
    ] {
        assert_ffi_rejected("host", declaration, name, HEADER_DECLARATION_HELP);
    }
}

#[test]
fn should_reject_an_ffi_function_named_like_an_amiga_header_typedef_only_on_amiga() {
    assert_ffi_rejected("hosted-amiga", "func CONST_STRPTR(): u32;", "CONST_STRPTR", HEADER_DECLARATION_HELP);
    assert_ffi_accepted("host", "func CONST_STRPTR(): u32;", "");
}

#[test]
fn should_accept_a_header_function_bound_with_its_own_type() {
    let source = ffi_program("func abs(x: i32): i32;", "if (abs(-3) != 3) { return 1; }");
    let result = run_files(&[("main.clo", &source)]);
    assert_eq!(result.status.code(), Some(0), "{source}\n{result:?}");
}

#[test]
fn should_reject_host_builtin_bindings_with_another_type() {
    assert_ffi_rejected("host", "func sqrt(x: i32): i32;", "sqrt", BUILTIN_MISMATCH_HELP);
    assert_ffi_rejected("host", "func __builtin_expect(x: i32, y: i32): i32;", "__builtin_expect", BUILTIN_MISMATCH_HELP);
    assert_ffi_rejected("hosted-amiga", "func sqrt(x: i32): i32;", "sqrt", BUILTIN_MISMATCH_HELP);
}

#[test]
fn should_accept_a_builtin_bound_with_gccs_own_type() {
    let source = ffi_program("func sqrt(x: f64): f64;", "if (sqrt(16.0) != 4.0) { return 1; }");
    let result = run_files(&[("main.clo", &source)]);
    assert_eq!(result.status.code(), Some(0), "{source}\n{result:?}");
    let (scratch, source) = assert_ffi_accepted(
        "hosted-amiga",
        "func __builtin_expect(x: i32, y: i32): i32;",
        "if (__builtin_expect(1, 1) != 1) { return 1; }",
    );
    assert_m68k_strict_compiles(&scratch, &source);
}

#[test]
fn should_instantiate_generic_calls_whose_imported_member_argument_is_wrapped_or_listed() {
    for body in [
        "func f<T>(x: T): T { return x; }\nfunc main(): i32 { let c = f(unsafe Color.blue); if (c == Color.blue) { println(\"ok\"); } return 0; }",
        "func id<T>(x: T): T { return x; }\nfunc main(): i32 { let c = (Color.red).id(); if (c == Color.red) { println(\"ok\"); } return 0; }",
        "func h<T>(xs: T[2]): T { return xs[1]; }\nfunc main(): i32 { let c = h([Color.red, Color.blue]); if (c == Color.blue) { println(\"ok\"); } return 0; }",
        "func id<T>(x: T): T { return x; }\nfunc main(): i32 { let arr = [Color.red, Color.blue]; let y = arr; let c = id(y[0]); if (c == Color.red) { println(\"ok\"); } return 0; }",
    ] {
        let (imported, _) = imported_and_twin(body);
        let result = run_files(&[("main.clo", &imported), ("lib.clo", LIB)]);
        assert_eq!(result.status.code(), Some(0), "{imported}\n{result:?}");
        assert_eq!(String::from_utf8_lossy(&result.stdout), "ok\n", "{imported}\n{result:?}");
    }
}

#[test]
fn should_keep_a_generic_call_whose_instance_another_argument_fixes() {
    let lib = "module lib;\nexport enum Color: u8 { red, green, blue }\nexport func pick(): Color { return Color.green; }\n";
    let main = "module m;\nimport { println } from std.io;\nimport { Color, pick } from lib;\nfunc s<T>(a: T, b: T): i32 { return 3; }\nfunc main(): i32 { let n = s(pick(), Color.red); println($\"{n}\"); return 0; }\n";
    let result = run_files(&[("main.clo", main), ("lib.clo", lib)]);
    assert_eq!(result.status.code(), Some(0), "{main}\n{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout), "3\n");
}

#[test]
fn should_type_a_generic_scrutinee_call_with_a_literal_at_a_concrete_parameter() {
    let source = "module m;\nstruct C { v: f64; }\nfunc pick<U>(x: U, n: i32): U { return x; }\nfunc sw<T>(c: T): i32 { switch (pick(c.v, 2)) { default: return 0; } return 9; }\nfunc main(): i32 { return sw(C { v: 1.5 }); }\n";
    assert_rejected_after(source, "switch (", "pick(", "error E10222: operator 'switch' is not defined for 'f64'");
}

#[test]
fn should_instantiate_a_generic_call_whose_imported_member_comes_before_the_fixing_argument() {
    let (imported, _) = imported_and_twin(
        "func g<T>(a: T, b: T): T { return b; }\nfunc main(): i32 { let x: Color = Color.green; let s = g(Color.blue, x); if (s == Color.green) { println(\"ok\"); } return 0; }",
    );
    let result = run_files(&[("main.clo", &imported), ("lib.clo", LIB)]);
    assert_eq!(result.status.code(), Some(0), "{imported}\n{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout), "ok\n", "{imported}\n{result:?}");
}

#[test]
fn should_reject_a_raw_pointer_panic_receiver_at_the_instance() {
    let source = "module m;\nfunc h<T>(x: T): void { unsafe { x.panic(); } }\nfunc main(): i32 { let b: u8 = 104; h(unsafe &b); return 0; }\n";
    // Only the free form takes a raw pointer message, so the dot form reports
    // the message conversion at the instance.
    assert_rejected_after(source, "x.panic", "x.panic", "error E10200: cannot convert 'raw u8' to 'str' implicitly");
}

#[test]
fn should_type_a_generic_scrutinee_call_with_a_literal_at_a_type_parameter() {
    for scrutinee in ["id2(c.v, 1.0)", "id2(1.0, c.v)"] {
        let source = format!("module m;\nstruct C {{ v: f64; }}\nfunc id2<U>(x: U, y: U): U {{ return x; }}\nfunc sw<T>(c: T): i32 {{ switch ({scrutinee}) {{ default: return 0; }} return 9; }}\nfunc main(): i32 {{ return sw(C {{ v: 1.5 }}); }}\n");
        assert_rejected_after(&source, "switch (", scrutinee, "error E10222: operator 'switch' is not defined for 'f64'");
    }
}


#[test]
fn should_report_an_unsafe_wrapped_null_assert_receiver_as_the_free_form_does() {
    let source = "module Probe.Main;\nfunc main(): i32 { (unsafe null).assert(\"m\"); return 0; }\n";
    assert_rejected_after(source, "(unsafe null)", "(unsafe null)", "error E10218: condition must be 'bool'");
}

#[test]
fn should_judge_loop_elements_over_imported_members_as_the_twin_does() {
    for (body, anchor, at, diagnostic) in [
        ("func main(): i32 { for (x in [Color.red, Color.blue]) { println($\"{x}\"); } return 0; }", "println(", "x}", "error E10500: type 'Color' is not formattable"),
        ("func main(): i32 { let arr = [Color.red, Color.blue]; for (x in arr) { let y: u8 = x; } return 0; }", "let y", "x;", "error E10200: cannot convert 'Color' to 'u8' implicitly"),
    ] {
        assert_imported_like_twin(body, anchor, at, diagnostic);
    }
    let (imported, _) = imported_and_twin(
        "func id<T>(x: T): T { return x; }\nfunc main(): i32 { let arr = [Color.red, Color.blue]; for (x in arr) { if (id(x) == Color.blue) { println(\"ok\"); } } return 0; }",
    );
    let result = run_files(&[("main.clo", &imported), ("lib.clo", LIB)]);
    assert_eq!(result.status.code(), Some(0), "{imported}\n{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout), "ok\n", "{imported}\n{result:?}");
}

#[test]
fn should_run_dot_call_and_indexed_scrutinees_at_bool_enum_and_integer_members() {
    let source = "module m;
enum E: u8 { a, b }
struct C { v: bool; e: E; xs: u8[2]; }
func vb(x: bool): bool { return x; }
func ve(x: E): E { return x; }
func sw<T>(c: T): i32 {
    switch (c.v.vb()) { case true: break; default: return 1; }
    switch (c.e.ve()) { case E.b: break; default: return 2; }
    switch (c.xs[0] * 2) { case 8: break; default: return 3; }
    return 0;
}
func main(): i32 { return sw(C { v: true, e: E.b, xs: [4, 5] }); }
";
    assert_runs(source, "");
}

#[test]
fn should_keep_the_float_and_text_switch_reports() {
    let float = "module m;\nfunc sw(x: f32): i32 { switch (x) { default: return 0; } return 9; }\nfunc main(): i32 { return sw(1.0); }\n";
    assert_rejected_after(float, "switch (", "x", "error E10222: operator 'switch' is not defined for 'f32'");
    let text = "module m;\nfunc main(): i32 { let s = \"a\"; switch (s) { default: return 0; } return 1; }\n";
    assert_rejected_after(text, "switch (", "s)", "error E10222: operator 'switch' is not defined for 'static str'");
}
