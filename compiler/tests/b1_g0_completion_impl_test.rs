//! Implementation tests for the checker gaps, the small runtime fixes, and
//! the tooling fixes completed after the 1.5.0 release candidate.
//!
//! These pin the edges of the fixes that the specification cases do not
//! reach: alias imports and shadowing around imported enum members, the
//! header-macro list's alias filter, the C the dot forms of `assert` and
//! `panic` emit, and the runtime shims' guarded paths, read from the one
//! function body each guard lives in.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The CPU-time limit, in seconds, of one compiler, C compiler, or program
/// run.
const CPU_SECONDS: &str = "60";

/// The strict host flags every accepted program is built with.
const STRICT_FLAGS: &[&str] = &["-std=c99", "-O0", "-Wall", "-Wextra", "-Werror"];

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-b1g0-impl-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }

    /// Writes `text` to `name` inside the directory and returns its path.
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path.join(name);
        std::fs::write(&path, text).unwrap_or_else(|err| panic!("cannot write {}: {err}", path.display()));
        path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Runs `program` with `args` under the CPU-time limit and returns its exit
/// code, standard output, and standard error.
fn run_limited(program: &Path, args: &[String]) -> (Option<i32>, String, String) {
    let output = Command::new("sh")
        .arg("-c")
        .arg("ulimit -S -t \"$1\" && shift && exec \"$@\"")
        .arg("sh")
        .arg(CPU_SECONDS)
        .arg(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|err| panic!("cannot run {}: {err}", program.display()));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// One compiler run: its exit code, its standard error, and the C it wrote.
struct Compiled {
    /// The directory that holds the sources and the output.
    scratch: ScratchDir,
    /// The compiler's exit code.
    code: Option<i32>,
    /// The compiler's standard error.
    stderr: String,
    /// Where the emitted C goes when the program is accepted.
    c_path: PathBuf,
}

impl Compiled {
    /// Each error's `CODE: message` text, in report order.
    fn errors(&self) -> Vec<String> {
        self.stderr
            .lines()
            .filter_map(|line| line.strip_prefix("error "))
            .map(str::to_owned)
            .collect()
    }
}

/// Compiles `main` (as `main.clo`) with the module files `others` for
/// `profile`.
fn compile(tag: &str, profile: &str, main: &str, others: &[(&str, &str)]) -> Compiled {
    let scratch = ScratchDir::new(tag);
    let c_path = scratch.path.join("out.c");
    let mut args = vec!["--profile".to_owned(), profile.to_owned(), "-o".to_owned(), c_path.display().to_string()];
    args.push(scratch.write("main.clo", main).display().to_string());
    for (name, text) in others {
        args.push(scratch.write(name, text).display().to_string());
    }
    let (code, _, stderr) = run_limited(Path::new(env!("CARGO_BIN_EXE_clc")), &args);
    Compiled { scratch, code, stderr, c_path }
}

/// Builds an accepted host program with the strict flags, runs it, and
/// returns its output.
fn build_and_run(tag: &str, compiled: &Compiled) -> String {
    assert_eq!(compiled.code, Some(0), "{tag}: the program was rejected:\n{}", compiled.stderr);
    let program = compiled.scratch.path.join("prog");
    let mut args: Vec<String> = STRICT_FLAGS.iter().map(|flag| (*flag).to_owned()).collect();
    args.extend(["-o".to_owned(), program.display().to_string(), compiled.c_path.display().to_string()]);
    let (code, _, stderr) = run_limited(Path::new("cc"), &args);
    assert_eq!(code, Some(0), "{tag}: cc rejected the C:\n{stderr}");
    let (code, stdout, stderr) = run_limited(&program, &[]);
    assert_eq!(code, Some(0), "{tag}: the program failed:\n{stderr}");
    stdout
}

/// A library module exporting a three-member enum.
const COLOR_LIBRARY: &str = "module lib;\nexport enum Color: u8 { red, green, blue }\n";

#[test]
fn should_judge_an_alias_imported_enum_member_as_its_enum() {
    let source = "\
module m;
import { println } from std.io;
import { Color as C } from lib;
func main(): i32 {
    let f: f64 = C.blue;
    if (C.blue) { return 1; }
    println($\"{C.green}\");
    return 0;
}
";
    let compiled = compile("alias", "host", source, &[("lib.clo", COLOR_LIBRARY)]);
    assert_eq!(compiled.code, Some(1), "{}", compiled.stderr);
    assert!(!compiled.c_path.exists(), "a rejected program wrote C");
    assert_eq!(
        compiled.errors(),
        [
            "E10200: cannot convert 'Color' to 'f64' implicitly",
            "E10218: condition must be 'bool'",
            "E10500: type 'Color' is not formattable",
        ]
    );
}

#[test]
fn should_read_a_local_that_shadows_an_imported_enum_as_the_local() {
    let source = "\
module m;
import { println } from std.io;
import { Color } from lib;
struct P { blue: f64; }
func main(): i32 {
    let Color = P { blue: 2.5 };
    let f: f64 = Color.blue;
    println($\"{f}\");
    return 0;
}
";
    let compiled = compile("shadow", "host", source, &[("lib.clo", COLOR_LIBRARY)]);
    assert_eq!(build_and_run("shadow", &compiled), "2.5\n");
}

#[test]
fn should_report_an_imported_enum_member_in_a_generic_body_once_at_its_declaration() {
    let source = "\
module m;
import { Color } from lib;
func g<T>(x: T): f64 { return Color.blue; }
func main(): i32 {
    let a = g(1);
    let b = g(2.0);
    return 0;
}
";
    let compiled = compile("generic-member", "host", source, &[("lib.clo", COLOR_LIBRARY)]);
    assert_eq!(compiled.code, Some(1), "{}", compiled.stderr);
    assert_eq!(compiled.errors(), ["E10200: cannot convert 'Color' to 'f64' implicitly"]);
}

/// A program whose generic `g` switches on its parameter with a `case 2:`
/// label, called by `main` with `calls`.
fn generic_switch(calls: &str) -> String {
    format!(
        "module m;\nimport {{ println }} from std.io;\nfunc g<T>(x: T): i32 {{\n    switch (x) {{\n        case 2: return 7;\n        default: return 0;\n    }}\n    return 9;\n}}\nfunc main(): i32 {{\n{calls}\n    return 0;\n}}\n"
    )
}

#[test]
fn should_run_a_generic_switch_at_its_integer_instances() {
    let compiled = compile("switch-integer", "host", &generic_switch("    println($\"{g(2)} {g(u8(3))}\");"), &[]);
    assert_eq!(build_and_run("switch-integer", &compiled), "7 0\n");
}

#[test]
fn should_report_a_generic_switch_once_however_many_instances_reject_it() {
    let source = generic_switch("    let n = g(1.5) + g(f32(2.5)) + g(3);");
    let compiled = compile("switch-once", "host", &source, &[]);
    assert_eq!(compiled.code, Some(1), "{}", compiled.stderr);
    let errors = compiled.errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("E10222: operator 'switch' is not defined for 'f"), "{errors:?}");
}

/// A module that binds `name` through `ffi` with `signature` and never calls
/// it.
fn ffi_binding(name: &str, signature: &str) -> String {
    format!("module probe.names;\nffi names {{\n    func {name}{signature};\n}}\nfunc main(): i32 {{ return 0; }}\n")
}

#[test]
fn should_keep_an_alias_macro_bindable_and_reject_a_varargs_stub_macro() {
    // On Windows `popen` is `#define popen _popen`, a plain rename of a
    // declared function, so a host binding of it still reaches a function.
    let alias = compile("alias-macro", "host", &ffi_binding("popen", "(command: cstring, mode: cstring): raw u8"), &[]);
    assert_eq!(alias.code, Some(0), "{}", alias.stderr);
    assert!(alias.c_path.exists(), "no C was written");
    // The Amiga headers rename `ObtainBestPen` to its `__ObtainBestPen_va`
    // varargs stub, whose prototype a binding cannot match.
    let stub = compile("stub-macro", "hosted-amiga", &ffi_binding("ObtainBestPen", "(): u32"), &[]);
    assert_eq!(stub.code, Some(1), "{}", stub.stderr);
    assert_eq!(
        stub.errors(),
        ["E11101: duplicate declaration of 'ObtainBestPen' in module 'probe.names'"]
    );
    assert!(stub.stderr.contains("define this name as a macro"), "{}", stub.stderr);
}

#[test]
fn should_reject_the_alignas_keyword_as_an_ffi_name() {
    // `extern int _Alignas(void);` is only a warning to GCC, which reads a
    // type keyword declaring nothing, so the strict build and any call fail.
    let compiled = compile("alignas", "host", &ffi_binding("_Alignas", "(): u32"), &[]);
    assert_eq!(compiled.code, Some(1), "{}", compiled.stderr);
    assert_eq!(compiled.errors(), ["E11101: duplicate declaration of '_Alignas' in module 'probe.names'"]);
    assert!(compiled.stderr.contains("reserves this name for a keyword"), "{}", compiled.stderr);
}

#[test]
fn should_read_std_mem_box_as_fields_when_a_global_is_named_std() {
    let source = "\
module m;
import { println } from std.io;
struct Inner { Box: i32; }
struct Outer { mem: Inner; }
let std: Outer = Outer { mem: Inner { Box: 7 } };
func main(): i32 {
    let b = std.mem.Box;
    println($\"{b}\");
    return 0;
}
";
    let compiled = compile("std-global", "host", source, &[]);
    assert_eq!(build_and_run("std-global", &compiled), "7\n");
}

#[test]
fn should_judge_a_captured_local_inferred_from_an_imported_member() {
    let lib = &[("lib.clo", COLOR_LIBRARY)];
    let text = "\
module m;
import { println } from std.io;
import { text } from std.fmt;
import { Color } from lib;
func main(): i32 {
    let q = Color.green;
    ([q] () => println(text(q)))();
    return 0;
}
";
    let compiled = compile("capture-text", "host", text, lib);
    assert_eq!(compiled.errors(), ["E10500: type 'Color' is not formattable"], "{}", compiled.stderr);
    let operator = "\
module m;
import { Color } from lib;
func main(): i32 {
    let q = Color.green;
    let n = ([q] () => q + 1)();
    return 0;
}
";
    let compiled = compile("capture-operator", "host", operator, lib);
    assert_eq!(compiled.errors(), ["E10222: operator '+' is not defined for 'Color'"], "{}", compiled.stderr);
}

/// A program whose generic `g` switches on `scrutinee` over `c: T`, with
/// `struct C { v: F; w: F; }` and `struct A { v: F[2]; }` for the field type
/// `F`, called by `main` with `call`.
fn member_switch(field: &str, scrutinee: &str, call: &str) -> String {
    format!(
        "module m;\nimport {{ println }} from std.io;\nstruct C {{ v: {field}; w: {field}; }}\nstruct A {{ v: {field}[2]; }}\nfunc g<T>(c: T): i32 {{\n    switch ({scrutinee}) {{\n        case 1: return 1;\n        default: return 0;\n    }}\n    return 9;\n}}\nfunc main(): i32 {{\n    println($\"{{{call}}}\");\n    return 0;\n}}\n"
    )
}

#[test]
fn should_judge_a_generic_switch_on_an_operation_or_an_index_of_member_reads() {
    // Each shape with the `case 1:` it selects at an integer instance of 1s:
    // `1 * 1` and `v[0]` match, `1 + 1` does not.
    let shapes = [
        ("c.v * c.v", "g(C { v: X, w: X })", "1\n"),
        ("c.v + c.w", "g(C { v: X, w: X })", "0\n"),
        ("c.v[0]", "g(A { v: [X, X] })", "1\n"),
    ];
    for (scrutinee, call, expected) in shapes {
        let float = compile("switch-float-shape", "host", &member_switch("f64", scrutinee, &call.replace('X', "1.0")), &[]);
        assert_eq!(
            float.errors(),
            ["E10222: operator 'switch' is not defined for 'f64'"],
            "{scrutinee}: {}",
            float.stderr
        );
        let integer = compile("switch-integer-shape", "host", &member_switch("i32", scrutinee, &call.replace('X', "1")), &[]);
        assert_eq!(build_and_run("switch-integer-shape", &integer), expected, "{scrutinee}");
    }
}

#[test]
fn should_leave_the_labels_unjudged_when_an_instance_rejects_the_scrutinee_operation() {
    let source = "\
module m;
func g<T>(c: T): i32 {
    switch (c + c) {
        case 1: return 1;
        default: return 0;
    }
    return 9;
}
func main(): i32 { return g(true); }
";
    let compiled = compile("switch-rejected-operation", "host", source, &[]);
    assert_eq!(compiled.errors(), ["E10222: operator '+' is not defined for 'bool'"], "{}", compiled.stderr);
}

#[test]
fn should_judge_a_generic_switch_on_a_chained_operation_or_an_unsafe_indexed_read() {
    let shapes = [
        ("c.v + c.w + c.v", "g(C { v: X, w: X })", "0\n"),
        ("(c.v + c.w) * c.v", "g(C { v: X, w: X })", "0\n"),
        ("c.v * (c.v + c.w)", "g(C { v: X, w: X })", "0\n"),
        ("unsafe c.v[0]", "g(A { v: [X, X] })", "1\n"),
    ];
    for (scrutinee, call, expected) in shapes {
        let float = compile("switch-chain-float", "host", &member_switch("f64", scrutinee, &call.replace('X', "1.0")), &[]);
        assert_eq!(
            float.errors(),
            ["E10222: operator 'switch' is not defined for 'f64'"],
            "{scrutinee}: {}",
            float.stderr
        );
        let integer = compile("switch-chain-integer", "host", &member_switch("i32", scrutinee, &call.replace('X', "1")), &[]);
        assert_eq!(build_and_run("switch-chain-integer", &integer), expected, "{scrutinee}");
    }
}

#[test]
fn should_reject_std_mem_box_as_a_dot_call_receiver() {
    let source = "module m;\nfunc main(): i32 {\n    let n = std.mem.Box.len();\n    return 0;\n}\n";
    let compiled = compile("box-receiver", "host", source, &[]);
    assert_eq!(compiled.errors(), ["E10219: 'Box' is a type, not a value"], "{}", compiled.stderr);
}

#[test]
fn should_reject_the_variadic_macro_words_as_ffi_names() {
    for name in ["__VA_ARGS__", "__VA_OPT__"] {
        let compiled = compile("va-word", "host", &ffi_binding(name, "(): u32"), &[]);
        assert_eq!(
            compiled.errors(),
            [format!("E11101: duplicate declaration of '{name}' in module 'probe.names'")],
            "{}",
            compiled.stderr
        );
    }
}
