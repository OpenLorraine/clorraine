//! Specification tests for stores through raw pointers.
//!
//! A view stored through a raw pointer must not be backed by a
//! compiler-generated owner that is released before the target can be read,
//! a write through a raw parameter's own pointer is a write to the pointee,
//! and an `unsafe` prefix covers a bare dereference target as it covers a
//! field or index target. On `host`, text a program printed before a panic
//! or runtime fault reaches standard output even when it is a pipe.

use std::fs;
use std::os::unix::process::ExitStatusExt;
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
        let path = root.join(format!("clc-candidate-followups-{}-{sequence}", std::process::id()));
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

/// Runs the public compiler on one program for the host profile.
fn compile(source: &str) -> (ScratchDir, Output) {
    let scratch = ScratchDir::new();
    fs::write(scratch.0.join("main.clo"), source).expect("write main.clo");
    let result = tool(&scratch.0, env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o", "out.c", "main.clo"])
        .output()
        .expect("run clc");
    (scratch, result)
}

/// Pins the single source error and its start location, searched for after
/// the first `anchor`, and requires that no C was written.
fn assert_rejected_after(source: &str, anchor: &str, at: &str, diagnostic: &str) {
    let (scratch, result) = compile(source);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{source}\n{stderr}");
    assert!(result.stdout.is_empty(), "{source}\n{result:?}");
    let wrote_c = scratch.0.join("out.c").try_exists().expect("check output C");
    assert!(!wrote_c, "{source}\nemitted C");

    let anchored = source.find(anchor).expect("anchor in fixture");
    let offset = source[anchored..].find(at).expect("diagnostic site in fixture");
    let before = &source[..anchored + offset];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().expect("last line").len() + 1;
    let reports: Vec<_> = stderr
        .lines()
        .zip(stderr.lines().skip(1))
        .filter(|(header, _)| header.starts_with("error E"))
        .collect();
    let expected_site = format!("  --> main.clo:{line}:{column}");
    assert_eq!(
        reports,
        [(diagnostic, expected_site.as_str())],
        "{source}\n{stderr}"
    );
}

/// Strict-builds accepted host C and runs it. The sanitizer legs add their
/// flags; `leak_check` is off only for a program whose known leak is tracked
/// separately, so the address checks still run.
fn run(source: &str, leak_check: bool) -> Output {
    let (scratch, result) = compile(source);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{source}\n{}",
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
    let built = cc.args(["out.c", "-o", "prog"]).output().expect("run cc");
    assert!(
        built.status.success(),
        "{source}\nstrict C build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let leaks = if leak_check { "detect_leaks=1" } else { "detect_leaks=0" };
    tool(&scratch.0, "sh")
        .args(["-c", "ulimit -c 0 && exec ./prog"])
        .env("ASAN_OPTIONS", format!("{leaks}:handle_segv=0"))
        .output()
        .expect("run the program")
}

/// Requires a clean run with exactly `stdout` and nothing on standard error.
fn assert_runs(source: &str, leak_check: bool, stdout: &str) {
    let result = run(source, leak_check);
    assert_eq!(result.status.code(), Some(0), "{source}\n{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout), stdout, "{source}\n{result:?}");
    assert!(result.stderr.is_empty(), "{source}\n{}", String::from_utf8_lossy(&result.stderr));
}

const PRELUDE: &str = "module Probe.Main;
import { println } from std.io;
import { String, stringOf } from std.text;
func view(s: String): str {
    return s;
}
";

fn program(declarations: &str, body: &str) -> String {
    format!("{PRELUDE}{declarations}func main(): i32 {{\n{body}\n    return 0;\n}}\n")
}

/// A view local `v`, a raw pointer `pv` to it, a named owner `s`, and a
/// condition the compiler cannot fold.
const LOCALS: &str = "    let v: str = \"init\";
    let pv: raw str = unsafe &v;
    let s: String = stringOf(\"s\");
    let flag: bool = false;
";

/// An array of views `xs` and an inferred pointer `pa` to the whole array.
const ARRAY: &str = "    let xs: str[2] = [\"a\", \"b\"];
    let pa = unsafe &xs;
";

const GENERATED: &str = "error E10030: borrow of a compiler-generated owner does not live long enough";

/// Stores `store` inside an `unsafe` block in `main` and reads the target
/// after the block.
fn block_store(declarations: &str, setup: &str, store: &str, read: &str) -> String {
    program(declarations, &format!("{setup}    unsafe {{ {store}; }}\n    println({read});"))
}

fn assert_generated_owner_rejected(source: &str, store: &str, value: &str) {
    assert_rejected_after(source, store, value, GENERATED);
}

fn assert_block_store_rejected(declarations: &str, setup: &str, store: &str, read: &str, value: &str) {
    let source = block_store(declarations, setup, store, read);
    assert_generated_owner_rejected(&source, store, value);
}

#[test]
fn should_reject_a_call_result_owner_stored_through_a_raw_dereference() {
    assert_block_store_rejected("", LOCALS, "*pv = stringOf(\"t\")", "v", "stringOf(\"t\")");
}

#[test]
fn should_reject_a_conditional_with_an_owner_arm_stored_through_a_raw_dereference() {
    assert_block_store_rejected("", LOCALS, "*pv = flag ? s : stringOf(\"b\")", "v", "flag ? s");
}

#[test]
fn should_reject_a_conditional_with_a_view_of_an_owner_arm_stored_through_a_raw_dereference() {
    assert_block_store_rejected(
        "",
        LOCALS,
        "*pv = flag ? v : view(stringOf(\"c\"))",
        "v",
        "flag ? v",
    );
}

#[test]
fn should_reject_a_view_of_a_conditional_owner_stored_through_a_raw_dereference() {
    assert_block_store_rejected(
        "",
        LOCALS,
        "*pv = view(flag ? s : stringOf(\"d\"))",
        "v",
        "view(flag",
    );
}

#[test]
fn should_reject_a_field_of_a_call_result_stored_through_a_raw_dereference() {
    assert_block_store_rejected(
        "struct N { name: String; }\nfunc mkH(): N {\n    return N { name: stringOf(\"h\") };\n}\n",
        LOCALS,
        "*pv = mkH().name",
        "v",
        "mkH().name",
    );
}

#[test]
fn should_reject_an_array_literal_of_owners_stored_through_a_raw_array_pointer() {
    assert_block_store_rejected(
        "",
        ARRAY,
        "*pa = [stringOf(\"e0\"), stringOf(\"e1\")]",
        "xs[0]",
        "[stringOf",
    );
}

#[test]
fn should_reject_an_owner_stored_into_an_element_through_a_raw_array_pointer() {
    assert_block_store_rejected("", ARRAY, "(*pa)[0] = stringOf(\"e0\")", "xs[0]", "stringOf(\"e0\")");
}

#[test]
fn should_reject_an_owner_stored_through_a_constant_raw_index() {
    assert_block_store_rejected("", LOCALS, "pv[0] = stringOf(\"t\")", "v", "stringOf(\"t\")");
}

#[test]
fn should_reject_an_owner_stored_through_a_run_time_raw_index() {
    let setup = format!("{LOCALS}    let i: usize = 0;\n");
    assert_block_store_rejected("", &setup, "pv[i] = flag ? s : stringOf(\"b\")", "v", "flag ? s");
}

const HOLDER: &str = "struct Holder { names: str[2]; }\n";
const HOLDER_LOCALS: &str = "    let hold = Holder { names: [\"a\", \"b\"] };
    let q: raw Holder = unsafe &hold;
";

#[test]
fn should_reject_an_owner_stored_into_an_array_field_element_through_a_raw_pointer() {
    assert_block_store_rejected(
        HOLDER,
        HOLDER_LOCALS,
        "q.names[0] = stringOf(\"t\")",
        "hold.names[0]",
        "stringOf(\"t\")",
    );
}

#[test]
fn should_reject_an_array_literal_of_owners_stored_into_a_field_through_a_raw_pointer() {
    assert_block_store_rejected(
        HOLDER,
        HOLDER_LOCALS,
        "q.names = [stringOf(\"t\"), stringOf(\"u\")]",
        "hold.names[0]",
        "[stringOf",
    );
}

#[test]
fn should_reject_an_owner_stored_through_a_raw_field_of_a_local() {
    let setup = format!("{LOCALS}    let h = HP {{ ptr: pv }};\n");
    assert_block_store_rejected(
        "struct HP { ptr: raw str; }\n",
        &setup,
        "h.ptr[0] = stringOf(\"t\")",
        "v",
        "stringOf(\"t\")",
    );
}

#[test]
fn should_reject_a_kept_owner_stored_through_a_global_raw_pointer() {
    let source = program(
        "let gp: raw str = unsafe raw str(0);\nfunc put(): void {\n    unsafe { *gp = view(stringOf(\"x\")); }\n}\n",
        "    let w: str = \"init\";\n    unsafe { gp = &w; }\n    put();\n    println(w);",
    );
    assert_generated_owner_rejected(&source, "*gp = view", "view(stringOf(\"x\"))");
}

#[test]
fn should_reject_a_kept_owner_stored_through_a_call_result_pointer() {
    let source = program(
        "func pick(r: raw str): raw str {\n    return r;\n}\nfunc put(p: raw str): void {\n    unsafe { *pick(p) = view(stringOf(\"x\")); }\n}\n",
        "    let w: str = \"init\";\n    put(unsafe &w);\n    println(w);",
    );
    assert_generated_owner_rejected(&source, "*pick(p) = view", "view(stringOf(\"x\"))");
}

#[test]
fn should_reject_an_owner_stored_through_a_prefixed_bare_dereference() {
    let source = program("", &format!("{LOCALS}    unsafe *pv = stringOf(\"t\");\n    println(v);"));
    assert_generated_owner_rejected(&source, "unsafe *pv", "stringOf(\"t\")");
}

const CALLER_OF_PUT: &str = "    let w: str = \"init\";\n    put(unsafe &w);\n    println(w);";

#[test]
fn should_reject_an_owner_stored_through_a_raw_parameter_index() {
    let source = program(
        "func put(p: raw str): void {\n    unsafe { p[0] = stringOf(\"t\"); }\n}\n",
        CALLER_OF_PUT,
    );
    assert_generated_owner_rejected(&source, "p[0] = stringOf", "stringOf(\"t\")");
}

#[test]
fn should_reject_a_kept_owner_stored_at_body_level_through_a_raw_parameter() {
    let source = program(
        "func put(p: raw str): void {\n    unsafe p[0] = view(stringOf(\"x\"));\n}\n",
        CALLER_OF_PUT,
    );
    assert_generated_owner_rejected(&source, "unsafe p[0]", "view(stringOf(\"x\"))");
}

#[test]
fn should_reject_an_owner_made_in_a_loop_stored_through_a_raw_array_pointer() {
    // Each iteration replaces the previous iteration's owner, so the element
    // stored on the first pass dangles.
    let source = program(
        "",
        &format!("{ARRAY}    let i: usize = 0;\n    while (i < 2) {{\n        unsafe {{ (*pa)[i] = view(stringOf(\"x\")); }}\n        i = i + 1;\n    }}\n    println(xs[0]);"),
    );
    assert_generated_owner_rejected(&source, "(*pa)[i] = view", "view(stringOf(\"x\"))");
}

#[test]
fn should_reject_an_owner_made_in_a_loop_stored_through_a_raw_pointer() {
    let source = program(
        "",
        &format!("{LOCALS}    let i: i32 = 0;\n    while (i < 2) {{\n        unsafe {{ *pv = view(stringOf(\"x\")); }}\n        i = i + 1;\n    }}\n    println(v);"),
    );
    assert_generated_owner_rejected(&source, "*pv = view", "view(stringOf(\"x\"))");
}

#[test]
fn should_reject_an_owner_made_in_a_deferred_block_stored_through_a_raw_pointer() {
    // The deferred block releases its owner when the block ends.
    let source = program(
        "",
        &format!("{LOCALS}    {{\n        defer {{ unsafe {{ *pv = view(stringOf(\"x\")); }} }}\n        println(\"in\");\n    }}\n    println(v);"),
    );
    assert_generated_owner_rejected(&source, "*pv = view", "view(stringOf(\"x\"))");
}

const HOLDER_CALLER: &str = "    let hold = Holder { names: [\"a\", \"b\"] };\n    put(unsafe &hold);\n    println(hold.names[0]);";

fn holder_store(store: &str) -> String {
    program(&format!("{HOLDER}func put(p: raw Holder): void {{\n    {store}\n}}\n"), HOLDER_CALLER)
}

#[test]
fn should_reject_a_struct_literal_view_stored_through_a_raw_parameter() {
    // A struct that holds a view array stores the view too.
    for store in [
        "unsafe { *p = Holder { names: [view(stringOf(\"t\")), \"u\"] }; }",
        "unsafe { p[0] = Holder { names: [view(stringOf(\"t\")), \"u\"] }; }",
        "unsafe *p = Holder { names: [view(stringOf(\"t\")), \"u\"] };",
    ] {
        assert_generated_owner_rejected(&holder_store(store), "Holder { names: [view", "Holder { names: [view");
    }
}

#[test]
fn should_reject_an_owner_converted_in_a_struct_literal_stored_through_a_raw_parameter() {
    let source = holder_store("unsafe { p[0] = Holder { names: [stringOf(\"t\"), \"u\"] }; }");
    assert_generated_owner_rejected(&source, "Holder { names: [stringOf", "Holder { names: [stringOf");
}

#[test]
fn should_reject_a_conditional_of_struct_literals_stored_through_a_raw_parameter() {
    let source = holder_store(
        "unsafe { p[0] = flag() ? Holder { names: [view(stringOf(\"t\")), \"u\"] } : Holder { names: [\"a\", \"b\"] }; }",
    )
    .replace("func put(", "func flag(): bool {\n    return true;\n}\nfunc put(");
    assert_generated_owner_rejected(&source, "unsafe { p[0] = flag()", "flag() ?");
}

#[test]
fn should_reject_a_nested_conditional_view_stored_through_a_raw_parameter() {
    // The arm's call argument fills a generated owner the function releases
    // when it returns.
    let source = program(
        &format!("{HOLDER}func put(p: raw Holder, n: str, flag: bool): void {{\n    unsafe {{ p.names = [flag ? n : view(stringOf(\"x\")), \"u\"]; }}\n}}\n"),
        "    let hold = Holder { names: [\"a\", \"b\"] };\n    put(unsafe &hold, \"n\", false);\n    println(hold.names[0]);",
    );
    assert_generated_owner_rejected(&source, "p.names = [flag", "[flag ? n");
}

#[test]
fn should_reject_a_member_of_an_owning_call_stored_in_a_literal_through_a_raw_parameter() {
    let source = holder_store("unsafe { p[0] = Holder { names: [mkH().name, \"u\"] }; }").replace(
        "func put(",
        "struct N { name: String; }\nfunc mkH(): N {\n    return N { name: stringOf(\"h\") };\n}\nfunc put(",
    );
    assert_generated_owner_rejected(&source, "unsafe { p[0] = Holder { names: [mkH", "Holder { names: [mkH");
}

#[test]
fn should_keep_a_static_view_from_a_call_with_an_owning_scalar_argument() {
    // `count` releases its argument; the stored view is a static string.
    let source = program(
        &format!("{HOLDER}func count(s: String): usize {{\n    return len(s);\n}}\nfunc pickN(n: usize): str {{\n    return n > 2 ? \"big\" : \"small\";\n}}\nfunc flag(): bool {{\n    return true;\n}}\nfunc put(p: raw Holder): void {{\n    unsafe {{ p.names[0] = flag() ? pickN(count(stringOf(\"abc\"))) : \"x\"; }}\n}}\n"),
        HOLDER_CALLER,
    );
    assert_runs(&source, true, "big\n");
}

#[test]
fn should_keep_a_conditional_of_static_struct_literals_stored_through_a_raw_parameter() {
    let source = holder_store(
        "unsafe { p[0] = flag() ? Holder { names: [\"x\", \"u\"] } : Holder { names: [\"a\", \"b\"] }; }",
    )
    .replace("func put(", "func flag(): bool {\n    return true;\n}\nfunc put(");
    assert_runs(&source, true, "x\n");
}

#[test]
fn should_reject_a_struct_literal_view_stored_into_a_field_through_a_raw_parameter() {
    for (store, at) in [
        ("unsafe { p.h = Holder { names: [view(stringOf(\"t\")), \"u\"] }; }", "Holder { names: [view"),
        ("unsafe { (*p).h = Holder { names: [view(stringOf(\"t\")), \"u\"] }; }", "Holder { names: [view"),
        ("unsafe { p.h = Holder { names: [stringOf(\"t\"), \"u\"] }; }", "Holder { names: [stringOf"),
        ("unsafe { p.hs[0] = Holder { names: [view(stringOf(\"t\")), \"u\"] }; }", "Holder { names: [view"),
    ] {
        let source = program(
            &format!("{HOLDER}struct Outer {{ h: Holder; hs: Holder[1]; }}\nfunc put(p: raw Outer): void {{\n    {store}\n}}\n"),
            "    let o = Outer { h: Holder { names: [\"a\", \"b\"] }, hs: [Holder { names: [\"c\", \"d\"] }] };\n    put(unsafe &o);\n    println(o.h.names[0]);\n    println(o.hs[0].names[0]);",
        );
        assert_generated_owner_rejected(&source, "func put", at);
    }
}

#[test]
fn should_keep_a_struct_literal_with_a_kept_owner_stored_through_a_local_raw_pointer() {
    let source = program(
        HOLDER,
        "    let hold = Holder { names: [\"a\", \"b\"] };\n    let p: raw Holder = unsafe &hold;\n    unsafe { *p = Holder { names: [view(stringOf(\"t\")), \"u\"] }; }\n    println(hold.names[0]);",
    );
    assert_runs(&source, true, "t\n");
}

#[test]
fn should_keep_a_kept_owner_stored_through_a_local_raw_pointer() {
    let source = block_store("", LOCALS, "*pv = view(stringOf(\"hello\"))", "v");
    assert_runs(&source, true, "hello\n");
}

#[test]
fn should_keep_named_and_static_views_stored_through_a_raw_pointer() {
    assert_runs(&block_store("", LOCALS, "*pv = s", "v"), true, "s\n");
    assert_runs(&block_store("", LOCALS, "*pv = \"literal\"", "v"), true, "literal\n");
    let setup = format!("{LOCALS}    let w: str = \"w\";\n");
    assert_runs(&block_store("", &setup, "*pv = w", "v"), true, "w\n");
}

#[test]
fn should_keep_an_array_literal_with_a_kept_owner_stored_through_a_raw_array_pointer() {
    let source = program(
        "",
        &format!("{ARRAY}    unsafe {{ *pa = [view(stringOf(\"e0\")), \"k\"]; }}\n    println(xs[0]);\n    println(xs[1]);"),
    );
    assert_runs(&source, true, "e0\nk\n");
}

#[test]
fn should_keep_an_owner_stored_into_owning_raw_storage() {
    let source = program(
        "",
        "    let t: String = stringOf(\"old\");\n    let ps: raw String = unsafe &t;\n    unsafe { *ps = stringOf(\"x\"); }\n    println(t);",
    );
    assert_runs(&source, true, "x\n");
}

#[test]
fn should_keep_a_prefixed_update_of_a_parenthesized_dereference() {
    let source = program(
        "",
        "    let n: i32 = 1;\n    let p: raw i32 = unsafe &n;\n    unsafe (*p)++;\n    println($\"{n}\");",
    );
    assert_runs(&source, true, "2\n");
}

#[test]
fn should_keep_a_generic_raw_store_at_owning_and_scalar_instances() {
    let source = program(
        "func put<T>(p: raw T, take v: T): void {\n    unsafe { *p = v; }\n}\n",
        "    let t: String = stringOf(\"a\");\n    put(unsafe &t, stringOf(\"b\"));\n    println(t);\n    let n: i32 = 1;\n    put(unsafe &n, 5);\n    println($\"{n}\");",
    );
    assert_runs(&source, true, "b\n5\n");
}

#[test]
fn should_keep_a_template_stored_through_a_raw_pointer_in_a_helper() {
    // The template's backing is never released, a leak tracked separately;
    // the address checks still run.
    let source = program(
        "func put(p: raw str, n: i32): void {\n    unsafe { *p = $\"t{n}\"; }\n}\n",
        "    let v: str = \"init\";\n    put(unsafe &v, 3);\n    println(v);",
    );
    assert_runs(&source, false, "t3\n");
}

const S: &str = "struct S { f: i32; }\n";
const CALLER_OF_W: &str = "    let x = S { f: 1 };\n    w(unsafe &x);\n    println($\"{x.f}\");";

fn writer(function: &str) -> String {
    program(&format!("{S}{function}"), CALLER_OF_W)
}

#[test]
fn should_write_a_field_through_a_raw_parameter() {
    assert_runs(&writer("func w(p: raw S): void {\n    unsafe { p.f = 4; }\n}\n"), true, "4\n");
}

#[test]
fn should_update_a_field_through_a_raw_parameter() {
    assert_runs(&writer("func w(p: raw S): void {\n    unsafe { p.f += 3; }\n}\n"), true, "4\n");
    assert_runs(&writer("func w(p: raw S): void {\n    unsafe { p.f++; }\n}\n"), true, "2\n");
}

#[test]
fn should_write_a_field_through_a_prefixed_raw_parameter() {
    assert_runs(&writer("func w(p: raw S): void {\n    unsafe p.f = 4;\n}\n"), true, "4\n");
}

#[test]
fn should_write_an_element_through_a_raw_parameter() {
    let source = program(
        "func w(p: raw i32): void {\n    unsafe { p[1] = 4; }\n}\n",
        "    let xs: i32[2] = [0, 0];\n    w(unsafe &xs[0]);\n    println($\"{xs[1]}\");",
    );
    assert_runs(&source, true, "4\n");
}

#[test]
fn should_write_a_field_through_a_const_raw_parameter() {
    assert_runs(&writer("func w(const p: raw S): void {\n    unsafe { p.f = 4; }\n}\n"), true, "4\n");
}

#[test]
fn should_require_unsafe_for_a_field_write_through_a_raw_parameter() {
    let source = writer("func w(p: raw S): void {\n    p.f = 4;\n}\n");
    assert_rejected_after(
        &source,
        "func w",
        "p.f = 4",
        "error E10600: dereference of a raw pointer requires 'unsafe'",
    );
}

#[test]
fn should_keep_rejecting_a_write_to_a_raw_parameter_binding() {
    let source = program(
        &format!("{S}func w(p: raw S, q: raw S): void {{\n    p = q;\n}}\n"),
        "    let x = S { f: 1 };\n    w(unsafe &x, unsafe &x);",
    );
    assert_rejected_after(
        &source,
        "func w",
        "p = q",
        "error E10024: cannot write through read-only parameter 'p'",
    );
}

#[test]
fn should_keep_rejecting_a_field_write_through_a_read_only_struct_parameter() {
    let source = program(&format!("{S}func w(s: S): void {{\n    s.f = 1;\n}}\n"), "    w(S { f: 1 });");
    assert_rejected_after(
        &source,
        "func w",
        "s.f",
        "error E10024: cannot write through read-only parameter 's'",
    );
}

#[test]
fn should_keep_rejecting_a_write_through_a_raw_field_of_a_read_only_parameter() {
    let source = program(
        &format!("{S}struct HS {{ ptr: raw S; }}\nfunc w(h: HS): void {{\n    unsafe {{ h.ptr.f = 4; }}\n}}\n"),
        "    let x = S { f: 1 };\n    w(HS { ptr: unsafe &x });",
    );
    assert_rejected_after(
        &source,
        "func w",
        "h.ptr.f",
        "error E10024: cannot write through read-only parameter 'h'",
    );
}

#[test]
fn should_keep_rejecting_a_write_through_a_const_raw_local() {
    let source = program(
        S,
        "    let x = S { f: 1 };\n    const q: raw S = unsafe &x;\n    unsafe { q.f = 4; }",
    );
    assert_rejected_after(&source, "unsafe {", "q.f", "error E10023: cannot assign to immutable 'q'");
}

#[test]
fn should_keep_rejecting_a_write_through_a_copy_captured_raw_pointer() {
    let source = program(
        &format!("{S}func w(p: raw S): void {{\n    ([p] () => {{ unsafe {{ p.f = 4; }} }})();\n}}\n"),
        "    let x = S { f: 1 };\n    w(unsafe &x);",
    );
    assert_rejected_after(
        &source,
        "=> {",
        "p.f",
        "error E10402: cannot write captured 'p' without '[borrow p]'",
    );
}

#[test]
fn should_keep_one_report_for_a_temporary_stored_through_a_borrow_raw_parameter() {
    let source = program(
        "func h(borrow p: raw str): void {\n    unsafe { p[0] = stringOf(\"t\"); }\n}\n",
        "    let w: str = \"init\";\n    h(unsafe &w);",
    );
    assert_rejected_after(
        &source,
        "func h",
        "p[0]",
        "error E10030: borrow of a statement temporary does not live long enough",
    );
}

#[test]
fn should_keep_one_report_for_an_owner_stored_through_a_global_raw_index() {
    let source = program(
        "let gp: raw str = unsafe raw str(0);\nfunc put(): void {\n    unsafe { gp[0] = stringOf(\"t\"); }\n}\n",
        "    let w: str = \"init\";\n    unsafe { gp = &w; }\n    put();",
    );
    assert_rejected_after(&source, "func put", "gp[0]", "error E10033: borrow of 'gp' escapes its scope");
}

const INT_LOCALS: &str = "    let n: i32 = 1;\n    let p: raw i32 = unsafe &n;\n";

fn int_store(statement: &str) -> String {
    program("", &format!("{INT_LOCALS}    {statement}\n    println($\"{{n}}\");"))
}

#[test]
fn should_cover_a_bare_dereference_target_with_an_unsafe_prefix() {
    for (prefixed, block, stdout) in [
        ("unsafe *p = 6;", "unsafe { *p = 6; }", "6\n"),
        ("unsafe *p += 1;", "unsafe { *p += 1; }", "2\n"),
        ("(unsafe *p) = 6;", "unsafe { *p = 6; }", "6\n"),
    ] {
        assert_runs(&int_store(block), true, stdout);
        assert_runs(&int_store(prefixed), true, stdout);
    }
}

#[test]
fn should_keep_requiring_unsafe_for_a_dereference_in_the_value() {
    let source = program(
        "",
        &format!("{INT_LOCALS}    let m: i32 = 7;\n    let q: raw i32 = unsafe &m;\n    unsafe *p = *q;\n    println($\"{{n}}\");"),
    );
    assert_rejected_after(
        &source,
        "unsafe *p = *q",
        "*q",
        "error E10600: dereference of a raw pointer requires 'unsafe'",
    );
}

#[test]
fn should_keep_requiring_narrowing_for_a_prefixed_nullable_target() {
    let source = program(
        "",
        "    let k: i32 = 1;\n    let n: raw i32? = unsafe &k;\n    unsafe *n = 6;\n    println($\"{k}\");",
    );
    assert_rejected_after(&source, "unsafe *n", "unsafe *n", "error E10010: value 'n' may be null here");
}

#[test]
fn should_keep_requiring_unsafe_for_an_unprefixed_dereference_target() {
    assert_rejected_after(
        &int_store("*p = 6;"),
        "*p = 6",
        "*p",
        "error E10600: dereference of a raw pointer requires 'unsafe'",
    );
}

#[test]
fn should_keep_parsing_a_prefixed_postfix_update_as_a_pointer_update() {
    assert_rejected_after(
        &int_store("unsafe *p++;"),
        "unsafe *p++",
        "p++",
        "error E10222: operator '++' is not defined for 'raw i32'",
    );
}

/// Requires the run to end in the host's deliberate abort, with exactly
/// `stdout` before it and `first_line` starting standard error.
fn assert_faults(source: &str, stdout: &str, first_line: &str) {
    let mut result = run(source, true);
    // A piped core pattern ignores the zero core limit, so `timeout` reports
    // the deliberate abort's core; that line is not the program's output.
    let note = b"timeout: the monitored command dumped core\n";
    if result.stderr.ends_with(note) {
        result.stderr.truncate(result.stderr.len() - note.len());
    }
    assert_eq!(result.status.signal(), Some(6), "{source}\n{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout), stdout, "{source}\n{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    let first = stderr.lines().next().unwrap_or_default();
    assert!(first.starts_with(first_line), "{source}\nfirst stderr line: {first:?}\n{stderr}");
}

#[test]
fn should_keep_printed_lines_before_a_panic() {
    assert_faults(&program("", "    println(\"before\");\n    panic(\"b\");"), "before\n", "panic: b");
}

#[test]
fn should_keep_printed_text_without_a_newline_before_a_panic() {
    let source = program("", "    print(\"partial\");\n    panic(\"c\");")
        .replace("import { println } from std.io;", "import { print, println } from std.io;");
    assert_faults(&source, "partial", "panic: c");
}

#[test]
fn should_keep_printed_lines_before_a_runtime_fault() {
    let source = program(
        "func five(): usize {\n    return 5;\n}\n",
        "    println(\"x\");\n    let xs: i32[2] = [1, 2];\n    let k: i32 = xs[five()];\n    println($\"{k}\");",
    );
    assert_faults(&source, "x\n", "error E11211: ");
}

#[test]
fn should_keep_printed_lines_before_a_failed_assertion() {
    let source = program("", "    println(\"y\");\n    assert(false, \"m\");");
    assert_faults(&source, "y\n", "error E11213: ");
}
