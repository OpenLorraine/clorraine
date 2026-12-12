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

/// The link flags of the active sanitizers: AddressSanitizer under
/// `RDC_ASAN` and UndefinedBehaviorSanitizer under `RDC_UBSAN`, as
/// `make asan` and `make ubsan` set them.
fn sanitizer_flags() -> Vec<&'static str> {
    let mut flags = Vec::new();
    if std::env::var_os("RDC_ASAN").is_some() {
        flags.extend(["-fsanitize=address", "-fno-omit-frame-pointer"]);
    }
    if std::env::var_os("RDC_UBSAN").is_some() {
        flags.extend(["-fsanitize=undefined", "-fno-sanitize-recover=all"]);
    }
    flags
}

/// Builds an accepted host program with the strict flags and the active
/// sanitizers, runs it, and returns its exit code, output, and standard
/// error.
fn build_and_run_status(tag: &str, compiled: &Compiled) -> (Option<i32>, String, String) {
    assert_eq!(compiled.code, Some(0), "{tag}: the program was rejected:\n{}", compiled.stderr);
    let program = compiled.scratch.path.join("prog");
    let mut args: Vec<String> = STRICT_FLAGS.iter().map(|flag| (*flag).to_owned()).collect();
    args.extend(sanitizer_flags().into_iter().map(str::to_owned));
    args.extend(["-o".to_owned(), program.display().to_string(), compiled.c_path.display().to_string()]);
    let (code, _, stderr) = run_limited(Path::new("cc"), &args);
    assert_eq!(code, Some(0), "{tag}: cc rejected the C:\n{stderr}");
    run_limited(&program, &[])
}

/// Builds an accepted host program with one extra C source `extra`, as
/// [`build_and_run_status`] does, runs it, and returns its output; the
/// program must succeed.
fn build_and_run_with_c(tag: &str, compiled: &Compiled, extra: &str) -> String {
    assert_eq!(compiled.code, Some(0), "{tag}: the program was rejected:\n{}", compiled.stderr);
    let program = compiled.scratch.path.join("prog");
    let extra_path = compiled.scratch.write("extra.c", extra);
    let mut args: Vec<String> = STRICT_FLAGS.iter().map(|flag| (*flag).to_owned()).collect();
    args.extend(sanitizer_flags().into_iter().map(str::to_owned));
    args.extend([
        "-o".to_owned(),
        program.display().to_string(),
        compiled.c_path.display().to_string(),
        extra_path.display().to_string(),
    ]);
    let (code, _, stderr) = run_limited(Path::new("cc"), &args);
    assert_eq!(code, Some(0), "{tag}: cc rejected the C:\n{stderr}");
    let (code, stdout, stderr) = run_limited(&program, &[]);
    assert_eq!(code, Some(0), "{tag}: the program failed:\n{stderr}");
    stdout
}

/// Builds and runs an accepted host program that must succeed, and returns
/// its output.
fn build_and_run(tag: &str, compiled: &Compiled) -> String {
    let (code, stdout, stderr) = build_and_run_status(tag, compiled);
    assert_eq!(code, Some(0), "{tag}: the program failed:\n{stderr}");
    stdout
}

/// The C an accepted program emitted, with its scratch directory removed
/// from the line directives so two spellings of one program compare equal.
fn emitted_c(tag: &str, compiled: &Compiled) -> String {
    assert_eq!(compiled.code, Some(0), "{tag}: the program was rejected:\n{}", compiled.stderr);
    let text = std::fs::read_to_string(&compiled.c_path)
        .unwrap_or_else(|err| panic!("{tag}: cannot read {}: {err}", compiled.c_path.display()));
    text.replace(&compiled.scratch.path.display().to_string(), "")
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

// ---------------------------------------------------------------------------
// `assert` and `panic` dot calls.
//
// `x.assert(m)` is `assert(x, m)` and `m.panic()` is `panic(m)`, so each dot
// form emits exactly the free form's C wherever an expression statement
// stands, whatever its receiver.
// ---------------------------------------------------------------------------

/// A program with one `assert` or `panic` call in each statement position
/// and on each receiver shape: an expression statement, a `for` step, a void
/// lambda body, a nested field, an indexed element, and a string field.
fn intrinsic_positions(calls: [&str; 6]) -> String {
    let [statement, step, lambda, nested, indexed, panic] = calls;
    format!(
        "module m;
import {{ println }} from std.io;
struct Flag {{ ok: bool; }}
struct Row {{ flag: Flag; label: static str; }}
func main(): i32 {{
    let ok = true;
    {statement}
    for (let i: i32 = 0; i < 2; {step}) {{
        i = i + 1;
    }}
    ([ok] () => {lambda})();
    let row = Row {{ flag: Flag {{ ok: true }}, label: \"row\" }};
    {nested}
    let rows: Flag[2] = [Flag {{ ok: true }}, Flag {{ ok: true }}];
    {indexed}
    if (!ok) {{
        {panic}
    }}
    println(\"done\");
    return 0;
}}
"
    )
}

#[test]
fn should_emit_the_free_form_c_for_an_assert_or_panic_dot_call_in_every_position() {
    let dot = compile(
        "dot-positions",
        "host",
        &intrinsic_positions([
            "ok.assert(\"statement\");",
            "ok.assert(\"step\")",
            "ok.assert(\"lambda\")",
            "row.flag.ok.assert(\"nested\");",
            "rows[1].ok.assert(\"indexed\");",
            "row.label.panic();",
        ]),
        &[],
    );
    let free = compile(
        "free-positions",
        "host",
        &intrinsic_positions([
            "assert(ok, \"statement\");",
            "assert(ok, \"step\")",
            "assert(ok, \"lambda\")",
            "assert(row.flag.ok, \"nested\");",
            "assert(rows[1].ok, \"indexed\");",
            "panic(row.label);",
        ]),
        &[],
    );
    assert_eq!(emitted_c("dot-positions", &dot), emitted_c("free-positions", &free));
    assert_eq!(build_and_run("dot-positions", &dot), "done\n");
}

/// A generic function that asserts its argument, at a `bool` instance.
fn generic_assert(call: &str) -> String {
    format!(
        "module m;
import {{ println }} from std.io;
func check<T>(x: T): void {{
    {call}
}}
func main(): i32 {{
    check(true);
    println(\"checked\");
    return 0;
}}
"
    )
}

#[test]
fn should_emit_the_free_form_c_for_an_assert_dot_call_on_a_type_parameter_receiver() {
    let dot = compile("generic-dot", "host", &generic_assert("x.assert(\"g\");"), &[]);
    let free = compile("generic-free", "host", &generic_assert("assert(x, \"g\");"), &[]);
    assert_eq!(emitted_c("generic-dot", &dot), emitted_c("generic-free", &free));
    assert_eq!(build_and_run("generic-dot", &dot), "checked\n");
}

/// The `panic` dot call on a type-parameter receiver is the free form
/// `panic(x)`: a text instance compiles, and a non-text one reports the
/// free form's message conversion at the instance.
#[test]
fn should_judge_a_panic_dot_call_on_a_type_parameter_receiver_as_the_free_form() {
    let source = "module m;\nfunc h<T>(x: T): void { x.panic(); }\nfunc main(): i32 { h(\"s\"); return 0; }\n";
    let compiled = compile("generic-panic", "host", source, &[]);
    assert!(compiled.errors().is_empty(), "{}", compiled.stderr);
    let source = "module m;\nfunc h<T>(x: T): void { x.panic(); }\nfunc main(): i32 { h(1); return 0; }\n";
    let compiled = compile("generic-panic-i32", "host", source, &[]);
    assert_eq!(compiled.errors(), ["E10200: cannot convert 'i32' to 'str' implicitly"], "{}", compiled.stderr);
}

/// A function that builds an owned message and panics with it when `n` is
/// greater than five, then prints it.
fn owned_panic(call: &str, n: i32) -> String {
    format!(
        "module m;
import {{ println }} from std.io;
func check(n: i32): void {{
    let msg = $\"boom {{n}}\";
    if (n > 5) {{
        {call}
    }}
    println(msg);
}}
func main(): i32 {{
    check({n});
    return 0;
}}
"
    )
}

/// The message stays owned by its binding: a panic that is not taken leaves
/// it to its ordinary drop, and one that is taken reports it and aborts, as
/// the free form does. Under `RDC_ASAN` the run also proves the message is
/// released exactly once.
#[test]
fn should_panic_with_an_owned_string_message_as_the_free_form() {
    for n in [1, 7] {
        let dot = compile("owned-panic-dot", "host", &owned_panic("msg.panic();", n), &[]);
        let free = compile("owned-panic-free", "host", &owned_panic("panic(msg);", n), &[]);
        assert_eq!(emitted_c("owned-panic-dot", &dot), emitted_c("owned-panic-free", &free), "n = {n}");
        let (code, stdout, stderr) = build_and_run_status("owned-panic-dot", &dot);
        if n > 5 {
            assert_ne!(code, Some(0), "n = {n}: the panic did not stop the program");
            assert!(stdout.is_empty(), "n = {n}: {stdout}");
            assert!(stderr.contains("panic: boom 7"), "n = {n}: {stderr}");
        } else {
            assert_eq!(code, Some(0), "n = {n}: {stderr}");
            assert_eq!(stdout, "boom 1\n");
        }
    }
}

#[test]
fn should_report_a_dot_call_in_a_value_position_as_the_free_form() {
    for call in ["ok.assert(\"m\")", "assert(ok, \"m\")"] {
        let source = format!("module m;\nfunc main(): i32 {{\n    let ok = true;\n    let v = {call};\n    return 0;\n}}\n");
        let compiled = compile("value-position", "host", &source, &[]);
        assert_eq!(
            compiled.errors(),
            ["E10217: assignment result is 'void' and cannot be used as a value"],
            "{call}: {}",
            compiled.stderr
        );
    }
}

// ---------------------------------------------------------------------------
// A local in both indexes of a store target.
// ---------------------------------------------------------------------------

/// A local in both indexes is read once per index and stores into the
/// element it names. The inner index was always read, so this case guards
/// the outer read against counting the local twice or moving the store.
#[test]
fn should_read_a_local_used_in_both_indexes_of_a_store() {
    let source = "module m;
import { println } from std.io;
func main(): i32 {
    let grid: i32[2][2] = [[0, 0], [0, 0]];
    let d: i32 = 1;
    grid[d][d] = 3;
    println($\"{grid[1][1]}\");
    return 0;
}
";
    let compiled = compile("both-indexes", "host", source, &[]);
    assert!(!compiled.stderr.contains("W10000"), "{}", compiled.stderr);
    assert_eq!(build_and_run("both-indexes", &compiled), "3\n");
}

/// An uninitialized local in both indexes reports at each read, as the same
/// two reads in a value (`let y = grid[d][d];`) do.
#[test]
fn should_report_an_uninitialized_local_in_both_indexes_at_each_read() {
    for statement in ["grid[d][d] = 3;", "let y = grid[d][d];"] {
        let source = format!(
            "module m;\nfunc main(): i32 {{\n    let grid: i32[2][2] = [[0, 0], [0, 0]];\n    let d: i32;\n    {statement}\n    return grid[1][1];\n}}\n"
        );
        let compiled = compile("both-indexes-uninit", "host", &source, &[]);
        let expected = "E10021: 'd' may be used before it is initialized";
        assert_eq!(compiled.errors(), [expected, expected], "{statement}: {}", compiled.stderr);
    }
}


/// A dot form whose message has an effect pins its receiver exactly as the
/// free form pins its condition, so the C is the same.
#[test]
fn should_emit_the_free_form_c_for_an_assert_dot_call_with_an_effectful_message() {
    let program = |call: &str| {
        format!(
            "module m;
import {{ println }} from std.io;
import {{ stringOf }} from std.text;
func log(): str {{ println(\"logged\"); return \"m\"; }}
func main(): i32 {{
    let ok = true;
    let i = 3;
    {call}
    return 0;
}}
"
        )
    };
    for (dot, free) in [
        ("ok.assert(log());", "assert(ok, log());"),
        ("ok.assert($\"bad {i}\");", "assert(ok, $\"bad {i}\");"),
        ("ok.assert(stringOf(\"own\"));", "assert(ok, stringOf(\"own\"));"),
    ] {
        let dot_run = compile("effect-dot", "host", &program(dot), &[]);
        let free_run = compile("effect-free", "host", &program(free), &[]);
        assert_eq!(emitted_c("effect-dot", &dot_run), emitted_c("effect-free", &free_run), "{dot}");
    }
}

/// A module binding as the receiver is the free form's first operand.
#[test]
fn should_lower_an_assert_or_panic_dot_call_on_a_module_binding_as_the_free_form() {
    let library = "module lib;\nexport let flag: bool = true;\nexport let msg: static str = \"lib\";\n";
    let program = |assert_lib: &str, assert_own: &str, panic_lib: &str| {
        format!(
            "module m;
import {{ println }} from std.io;
let G: bool = true;
func main(): i32 {{
    {assert_lib}
    {assert_own}
    if (!G) {{
        {panic_lib}
    }}
    println(\"ok\");
    return 0;
}}
"
        )
    };
    let dot = compile(
        "module-dot",
        "host",
        &program("lib.flag.assert(\"q\");", "m.G.assert(\"g\");", "lib.msg.panic();"),
        &[("lib.clo", library)],
    );
    let free = compile(
        "module-free",
        "host",
        &program("assert(lib.flag, \"q\");", "assert(m.G, \"g\");", "panic(lib.msg);"),
        &[("lib.clo", library)],
    );
    assert_eq!(emitted_c("module-dot", &dot), emitted_c("module-free", &free));
    assert_eq!(build_and_run("module-dot", &dot), "ok\n");
}

/// The intrinsic writes nothing, so a global's null narrowing survives it, as
/// it survives the free form.
#[test]
fn should_keep_a_global_narrowed_across_an_assert_dot_call() {
    let source = "module m;
import { println } from std.io;
let GS: static str? = \"x\";
func main(): i32 {
    let ok = true;
    if (GS != null) {
        ok.assert(\"m\");
        let t: static str = GS;
        println(t);
    }
    return 0;
}
";
    let compiled = compile("narrowed-global", "host", source, &[]);
    assert_eq!(build_and_run("narrowed-global", &compiled), "x\n");
}

// ---------------------------------------------------------------------------
// Store indexes read before the right-hand side.
//
// The target's location evaluates before the right-hand side, so every index
// of a store path reads its locals first, at any depth, through member steps,
// and through a raw dereference.
// ---------------------------------------------------------------------------

/// The declarations the store-order programs share.
const STORE_PRELUDE: &str = "module m;
import { println } from std.io;
import { String, stringOf } from std.text;
func eat(take s: String): i32 { return i32(s.len()); }
func touch(borrow s: String): i32 { return 1; }
struct R { v: i32; w: i32[2]; }
";

/// A program whose `main` runs `body`.
fn store_program(body: &str) -> String {
    format!("{STORE_PRELUDE}func main(): i32 {{\n{body}\n    return 0;\n}}\n")
}

#[test]
fn should_accept_a_right_hand_side_that_moves_or_lends_a_local_an_index_read() {
    let cases = [
        (
            "    let t: String[2][2] = [[stringOf(\"a\"), stringOf(\"b\")], [stringOf(\"c\"), stringOf(\"d\")]];
    let s = stringOf(\"z\");
    t[i32(s.len()) - 1][0] = s;
    println(t[0][0]);",
            "z\n",
        ),
        (
            "    let t: String[2] = [stringOf(\"a\"), stringOf(\"b\")];
    let s = stringOf(\"z\");
    t[i32(s.len()) - 1] = s;
    println(t[0]);",
            "z\n",
        ),
        (
            "    let rows: R[2] = [R { v: 0, w: [0, 0] }, R { v: 0, w: [0, 0] }];
    let s = stringOf(\"ab\");
    rows[i32(s.len()) - 1].v = eat(take s);
    println($\"{rows[1].v}\");",
            "2\n",
        ),
        (
            "    let grid: i32[2][2] = [[0, 0], [0, 0]];
    let s = stringOf(\"a\");
    grid[i32(s.len()) - 1][0] += eat(take s);
    println($\"{grid[0][0]}\");",
            "1\n",
        ),
        (
            "    let grid: i32[2][2] = [[0, 0], [0, 0]];
    let s = stringOf(\"ab\");
    let v: str = s;
    grid[i32(v.len()) - 1][0] = touch(borrow s);
    println($\"{grid[1][0]}\");",
            "1\n",
        ),
    ];
    for (body, expected) in cases {
        let compiled = compile("index-before-value", "host", &store_program(body), &[]);
        assert_eq!(build_and_run("index-before-value", &compiled), expected, "{body}");
    }
}

/// A global target's indexes read their locals before the right-hand side
/// too.
#[test]
fn should_accept_a_right_hand_side_that_moves_a_local_a_global_target_index_read() {
    let source = "module m;
import { println } from std.io;
import { String, stringOf } from std.text;
func eat(take s: String): i32 { return i32(s.len()); }
let G: i32[2][2] = [[0, 0], [0, 0]];
func main(): i32 {
    let s = stringOf(\"ab\");
    G[i32(s.len()) - 1][0] = eat(take s);
    println($\"{G[1][0]}\");
    return 0;
}
";
    let compiled = compile("global-target", "host", source, &[]);
    assert_eq!(build_and_run("global-target", &compiled), "2\n");
}

/// An index that moves a local the right-hand side reads, at the innermost
/// or an outer position, is a use after the move.
#[test]
fn should_reject_a_right_hand_side_that_reads_a_local_an_index_moved() {
    for target in ["row[eat(take s)]", "grid[eat(take s)][0]"] {
        let body = format!(
            "    let row: i32[4] = [0, 0, 0, 0];\n    let grid: i32[4][2] = [[0, 0], [0, 0], [0, 0], [0, 0]];\n    let s = stringOf(\"abc\");\n    {target} = i32(s.len());\n    println($\"{{row[0]}} {{grid[0][0]}}\");"
        );
        let compiled = compile("index-moved", "host", &store_program(&body), &[]);
        assert_eq!(compiled.errors(), ["E10020: 's' was moved and cannot be used"], "{target}: {}", compiled.stderr);
    }
}

/// An increment walks its whole operand once, so an index that moves a local
/// moves it once.
#[test]
fn should_move_a_local_once_in_an_incremented_element_index() {
    let body = "    let grid: i32[2][4] = [[0, 0, 0, 0], [0, 0, 0, 0]];
    let s = stringOf(\"abc\");
    grid[0][eat(take s)]++;
    println($\"{grid[0][3]}\");";
    let compiled = compile("increment-move", "host", &store_program(body), &[]);
    assert_eq!(build_and_run("increment-move", &compiled), "1\n");
}

/// A store target that ends in a member reads the locals of its indexes.
#[test]
fn should_read_the_indexes_of_a_member_ending_store_target() {
    let used = "    let rows: R[2] = [R { v: 0, w: [0, 0] }, R { v: 0, w: [0, 0] }];
    let d: i32 = 1;
    rows[d].v = 9;
    rows[d].v += 2;
    println($\"{rows[1].v}\");";
    let compiled = compile("member-target", "host", &store_program(used), &[]);
    assert!(!compiled.stderr.contains("W10000"), "{}", compiled.stderr);
    assert_eq!(build_and_run("member-target", &compiled), "11\n");
    let uninitialized = "    let rows: R[2] = [R { v: 0, w: [0, 0] }, R { v: 0, w: [0, 0] }];
    let d: i32;
    rows[d].v = 9;
    println($\"{rows[1].v}\");";
    let compiled = compile("member-target-uninit", "host", &store_program(uninitialized), &[]);
    assert_eq!(compiled.errors(), ["E10021: 'd' may be used before it is initialized"], "{}", compiled.stderr);
}

/// A store through a raw dereference reads the locals of its indexes; the
/// accepted program runs the store.
#[test]
fn should_read_the_indexes_of_a_raw_dereference_store_target() {
    let program = |init: &str| {
        format!(
            "module m;
import {{ println }} from std.io;
struct In {{ w: i32[2]; }}
struct H {{ rows: In[2]; }}
func put(p: raw H): void {{
    let d: i32{init};
    unsafe {{ (*p).rows[d].w[0] = 5; }}
}}
func main(): i32 {{
    let h = H {{ rows: [In {{ w: [0, 0] }}, In {{ w: [0, 0] }}] }};
    unsafe {{ put(&h); }}
    println($\"{{h.rows[1].w[0]}}\");
    return 0;
}}
"
        )
    };
    let used = compile("raw-target", "host", &program(" = 1"), &[]);
    assert!(!used.stderr.contains("W10000"), "{}", used.stderr);
    assert_eq!(build_and_run("raw-target", &used), "5\n");
    let uninitialized = compile("raw-target-uninit", "host", &program(""), &[]);
    assert_eq!(
        uninitialized.errors(),
        ["E10021: 'd' may be used before it is initialized"],
        "{}",
        uninitialized.stderr
    );
}

/// A module-level constant receiver folds to its value, as the free form's
/// operand does, so the assertion holds even before the module initializer
/// stores the constant.
#[test]
fn should_fold_a_constant_receiver_of_an_assert_dot_call_as_the_free_form() {
    let library = "module lib;\nexport const K: bool = true;\n";
    let program = |calls: [&str; 4]| {
        let [own, qualified, imported, module] = calls;
        format!(
            "module m;
import {{ println }} from std.io;
import {{ K }} from lib;
func f(): i32 {{
    {own}
    {qualified}
    {imported}
    {module}
    return 1;
}}
let G2: i32 = f();
const C: bool = true;
func main(): i32 {{
    println($\"done {{G2}}\");
    return 0;
}}
"
        )
    };
    let dot = compile(
        "const-dot",
        "host",
        &program(["C.assert(\"c\");", "m.C.assert(\"m\");", "K.assert(\"k\");", "lib.K.assert(\"l\");"]),
        &[("lib.clo", library)],
    );
    let free = compile(
        "const-free",
        "host",
        &program(["assert(C, \"c\");", "assert(m.C, \"m\");", "assert(K, \"k\");", "assert(lib.K, \"l\");"]),
        &[("lib.clo", library)],
    );
    assert_eq!(emitted_c("const-dot", &dot), emitted_c("const-free", &free));
    assert_eq!(build_and_run("const-dot", &dot), "done 1\n");
}

/// A prefix `unsafe` covers the whole store target, so a dereference in any
/// of its indexes is legal on a local, a global, and a raw-dereference
/// target.
#[test]
fn should_accept_a_dereference_in_an_index_of_a_prefix_unsafe_store_target() {
    let source = "module m;
import { println } from std.io;
let GG: i32[2][2] = [[0, 0], [0, 0]];
struct In { w: i32[2]; }
struct H { rows: In[2]; }
func put(p: raw H, q: raw i32): void { unsafe (*p).rows[*q].w[0] = 5; }
func main(): i32 {
    let grid: i32[2][2] = [[0, 0], [0, 0]];
    let row: i32[2] = [0, 0];
    let k: i32 = 1;
    let q: raw i32 = unsafe &k;
    unsafe grid[*q][0] = 3;
    unsafe GG[*q][0] = 4;
    unsafe row[*q] = 6;
    let h = H { rows: [In { w: [0, 0] }, In { w: [0, 0] }] };
    unsafe { put(&h, q); }
    println($\"{grid[1][0]} {GG[1][0]} {row[1]} {h.rows[1].w[0]}\");
    return 0;
}
";
    let compiled = compile("unsafe-prefix-target", "host", source, &[]);
    assert_eq!(build_and_run("unsafe-prefix-target", &compiled), "3 4 6 5\n");
}

// ---------------------------------------------------------------------------
// Runtime shim edges, read from the one function body each guard lives in.
// ---------------------------------------------------------------------------

/// A repository file's text, by its path from the repository root.
fn repository_file(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

/// The body of the C function whose definition line starts with `signature`
/// in the runtime shim `file`, up to its closing brace at column zero, with
/// its whitespace collapsed to single spaces. A prototype of the same name is
/// skipped.
fn shim_function(file: &str, signature: &str) -> String {
    let text = repository_file(&format!("compiler/runtime/{file}"));
    let start = text
        .lines()
        .position(|line| line.starts_with(signature) && !line.trim_end().ends_with(';'))
        .unwrap_or_else(|| panic!("{file}: no definition starts with `{signature}`"));
    let lines: Vec<&str> = text.lines().skip(start).collect();
    let end = lines.iter().position(|line| *line == "}").expect("a closing brace");
    lines[..=end].join("\n").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Asserts that `first` occurs in `body` and before `then`.
fn assert_before(tag: &str, body: &str, first: &str, then: &str) {
    let at = body.find(first).unwrap_or_else(|| panic!("{tag}: no `{first}` in:\n{body}"));
    let later = body.find(then).unwrap_or_else(|| panic!("{tag}: no `{then}` in:\n{body}"));
    assert!(at < later, "{tag}: `{first}` must come before `{then}`:\n{body}");
}

/// An empty copy touches no memory, so a null source is legal; a negative
/// write length (a view whose length wrapped) is an error, and an empty write
/// moves nothing without touching its buffer.
#[test]
fn should_skip_the_copy_of_an_empty_range_and_refuse_a_negative_write_on_host() {
    let copy = shim_function("shim_host.c", "void *cl_memcpy(void *dst, const void *src, unsigned int n)");
    assert_before("cl_memcpy", &copy, "if (n == 0) { return dst; }", "memcpy(dst, src, n)");
    let append = shim_function("shim_host.c", "void cl_buffer_append(void *handle, void *src, unsigned int n)");
    assert_before("cl_buffer_append", &append, "if (n == 0) { return; }", "memcpy(");
    let write = shim_function(
        "shim_host.c",
        "void cl_buffer_write(void *handle, unsigned int off, void *src, unsigned int n)",
    );
    assert!(
        write.contains("if (n > 0) { memcpy(buffer->data + off, src, n); }"),
        "cl_buffer_write: the copy must be skipped for an empty write:\n{write}"
    );
    assert_before("cl_buffer_write", &write, "if (n > 0) { memcpy(", "buffer->len = needed;");
    let file_write = shim_function("shim_host.c", "int Write(void *file, void *buf, int len)");
    assert_before("Write", &file_write, "if (len < 0) { return -1; }", "fwrite(");
    assert_before("Write", &file_write, "if (len == 0) { return 0; }", "fwrite(");
}

/// The freestanding unit defines `memmove`, which GCC may call for an
/// overlapping copy, and defines `_start` only where no platform C runtime
/// supplies the entry.
#[test]
fn should_define_memmove_and_a_raw_entry_only_for_the_raw_platforms_in_freestanding() {
    let shim = repository_file("compiler/runtime/shim_freestanding.c");
    let memmove = shim_function(
        "shim_freestanding.c",
        "void *memmove(void *destination, const void *source, unsigned long count)",
    );
    assert!(memmove.contains("to[index - 1] = from[index - 1];"), "memmove must copy backwards on overlap:\n{memmove}");
    assert_eq!(shim.matches("void _start(void)").count(), 1, "one `_start` definition");
    let entry = shim.find("void _start(void)").expect("a `_start` definition");
    let guard = shim[..entry].rfind("#if defined(__m68k__) ||").expect("a guard before `_start`");
    let guarded = shim[guard..entry].split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        guarded.starts_with(
            "#if defined(__m68k__) || (defined(__x86_64__) && defined(__linux__)) || \\ (defined(__aarch64__) && defined(__linux__))"
        ),
        "`_start` must be guarded by the raw platforms:\n{guarded}"
    );
    let close = shim[entry..].find("#endif").map(|at| entry + at).expect("the guard's #endif");
    assert!(
        !shim[guard..close].contains("#else"),
        "`_start` must not be defined for the other hosts:\n{}",
        &shim[guard..close]
    );
}

// ---------------------------------------------------------------------------
// Spec text rows.
// ---------------------------------------------------------------------------

/// The owner-ruled spec rows: the non-finite float spelling, the 2.04 (V37)
/// minimums of the modules that open V37, the 2.04 ASL save mode, and the
/// `Box` rows of both chapters with the parameter mode first.
#[test]
fn should_state_the_ruled_spec_rows() {
    let expressions = repository_file("spec/04-expressions.md");
    assert!(expressions.contains("A non-finite value prints `nan`\n(of either sign), `inf`, or `-inf` on every profile that formats."));
    let stdlib = repository_file("spec/appendix-stdlib.md");
    for row in [
        "floats use six significant digits (S2a), and a non-finite float is `nan`, `inf`, or `-inf` |",
        "| `boxNew<T>(take value: T)` |",
        "| `boxSet<T>(borrow box: Box<T>, take value: T)` |",
        "| `boxWith<T, F: func(T): void>(borrow box: Box<T>, f: F)` |",
        "| `boxPtr<T>(borrow box: Box<T>)` |",
        "Save mode works on 2.04+, the module's\nminimum.",
    ] {
        assert!(stdlib.contains(row), "spec/appendix-stdlib.md lacks {row:?}");
    }
    assert!(!stdlib.contains("V38/2.04+"), "the ASL save mode needs no V38");
    let memory = repository_file("spec/11-memory.md");
    for row in [
        "| `boxNew<T>(take value: T): Box<T>` |",
        "| `boxSet<T>(borrow box: Box<T>, take value: T): void` |",
        "| `boxWith<T, F: func(T): void>(borrow box: Box<T>, f: F): void` |",
        "| `boxPtr<T>(borrow box: Box<T>): raw T` |",
    ] {
        assert!(memory.contains(row), "spec/11-memory.md lacks {row:?}");
    }
    let amiga = repository_file("spec/appendix-amiga.md");
    assert!(amiga.contains("the Kickstart 2.04+ (V37) Workbench surface"));
    assert!(repository_file("spec/15-profiles.md").contains("The 2.04+ (V37) modules (`std.amiga.workbench`,"));
    assert!(stdlib.contains("This section covers the Kickstart 2.04+ (V37) services."));
    for row in [
        "| `Window?` | Kickstart 2.04+ (V37): opens a window on the default public screen",
        "`openSerial` owns `IOExtSer`, opens the device, sets `io_Baud`, and sends\n`SDCMD_SETPARAMS`;",
        "call `layerEndUpdate` after every `layerBeginUpdate`: after a successful begin it calls `EndUpdate(... TRUE)`, completing the redraw, after a failed one `EndUpdate(... FALSE)`, keeping the damage; with no update open it does nothing |",
        "`AppWindow` borrows the `Window`: remove it\nbefore the window closes.",
    ] {
        assert!(stdlib.contains(row), "spec/appendix-stdlib.md lacks {row:?}");
    }
    for module in ["utility", "gadtools", "regions", "commodities"] {
        let row = amiga
            .lines()
            .find(|line| line.starts_with(&format!("| `std.amiga.{module}` |")))
            .unwrap_or_else(|| panic!("no {module} row"));
        assert!(row.ends_with("| 2.04 (V37) |"), "{row}");
    }
    assert!(amiga.contains("| `std.amiga.asl` | File requester | 2.04 (V37), save mode included |"));
}

// ---------------------------------------------------------------------------
// Non-finite float text.
// ---------------------------------------------------------------------------

/// An `f32` is formatted through its `f64` value, so its non-finite values
/// print as an `f64`'s do.
#[test]
fn should_print_non_finite_f32_values_as_nan_inf_and_minus_inf() {
    let source = "module m;
import { println } from std.io;
import { text } from std.fmt;
func main(): i32 {
    let zero: f32 = f32(0.0);
    let values: f32[4] = [zero / zero, -(zero / zero), f32(1.0) / zero, f32(-1.0) / zero];
    for (v in values) {
        println($\"{v}\");
        println(text(v));
    }
    return 0;
}
";
    let compiled = compile("non-finite-f32", "host", source, &[]);
    assert_eq!(build_and_run("non-finite-f32", &compiled), "nan\nnan\nnan\nnan\ninf\ninf\n-inf\n-inf\n");
}

/// A NaN prints `nan` whatever its payload and sign, quiet or signaling.
#[test]
fn should_print_a_nan_with_a_payload_as_nan() {
    let source = "module m;
import { println } from std.io;
ffi probe {
    func probeNan(which: i32): f64;
}
func main(): i32 {
    for (let which: i32 = 0; which < 3; which += 1) {
        let v = probeNan(which);
        println($\"{v}\");
    }
    return 0;
}
";
    let extra = "#include <string.h>
double probeNan(int which)
{
    static const unsigned long long patterns[3] = {
        0x7ff80000deadbeefULL, 0xfff0000000000001ULL, 0x7ff0000000c0ffeeULL,
    };
    double value;
    memcpy(&value, &patterns[which], sizeof value);
    return value;
}
";
    let compiled = compile("nan-payload", "host", source, &[]);
    assert_eq!(build_and_run_with_c("nan-payload", &compiled, extra), "nan\nnan\nnan\n");
}

/// Negative zero is finite: it keeps the `%g` spelling `-0`, beside the
/// ordinary values the change leaves alone.
#[test]
fn should_keep_the_g_text_of_negative_zero_and_finite_values() {
    let source = "module m;
import { println } from std.io;
func main(): i32 {
    let zero: f64 = 0.0;
    let values: f64[4] = [-zero, 1.5, 1.0e20, -0.000123];
    for (v in values) {
        println($\"{v}\");
    }
    return 0;
}
";
    let compiled = compile("finite-text", "host", source, &[]);
    assert_eq!(build_and_run("finite-text", &compiled), "-0\n1.5\n1e+20\n-0.000123\n");
}

// ---------------------------------------------------------------------------
// The Amiga shims.
//
// `vamos` observes the buffer and float-text fixes on both Amiga profiles;
// the cases skip themselves when the m68k cross compiler or `vamos` is
// absent. The other fixes are pinned in the one function body each lives in,
// since no gate can provoke them.
// ---------------------------------------------------------------------------

/// The Amiga profiles and the libnix runtime each links.
const AMIGA_PROFILES: [(&str, &str); 2] = [("hosted-amiga", "nix20"), ("hosted-amiga-13", "nix13")];

/// True when the m68k cross compiler and `vamos` are both on PATH.
fn amiga_sdk_present() -> bool {
    let present = Command::new("sh")
        .args(["-c", "command -v m68k-amigaos-gcc && command -v vamos"])
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !present {
        eprintln!("skip: the m68k cross compiler or vamos is absent");
    }
    present
}

/// Builds `source` for `profile` with the debug line of the compile matrix
/// and runs it under `vamos`, returning its exit code and output.
fn vamos_run(tag: &str, profile: &str, crt: &str, source: &str) -> (Option<i32>, String) {
    let compiled = compile(tag, profile, source, &[]);
    assert_eq!(compiled.code, Some(0), "{tag}: the program was rejected:\n{}", compiled.stderr);
    let program = compiled.scratch.path.join("prog");
    let gcc: Vec<String> = [
        "-std=c99",
        &format!("-mcrt={crt}"),
        "-m68000",
        "-fwrapv",
        "-O0",
        "-g",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-o",
        &program.display().to_string(),
        &compiled.c_path.display().to_string(),
        "-lamiga",
        "-lm",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();
    let (code, _, stderr) = run_limited(Path::new("m68k-amigaos-gcc"), &gcc);
    assert_eq!(code, Some(0), "{tag}: m68k-amigaos-gcc rejected the C:\n{stderr}");
    run_under_vamos(tag, &compiled.scratch.path, &program)
}

/// Builds `source` for `hosted-amiga` with vbcc, as the compile matrix's
/// vbcc leg does, and runs it under `vamos`, returning its exit code and
/// output. vbcc links its own C library, whose stdio differs from libnix's.
fn vamos_run_vbcc(tag: &str, source: &str) -> (Option<i32>, String) {
    let compiled = compile(tag, "hosted-amiga", source, &[]);
    assert_eq!(compiled.code, Some(0), "{tag}: the program was rejected:\n{}", compiled.stderr);
    let program = compiled.scratch.path.join("prog");
    // The configuration is named by its path: vc's lookup of the bare name
    // misses it at random.
    let target = if Path::new("/opt/amiga/bin/aos68k").is_file() { "+/opt/amiga/bin/aos68k" } else { "+aos68k" };
    let vc: Vec<String> = [
        target,
        "-c99",
        "-O2",
        "-cpu=68000",
        "-I/opt/amiga/m68k-amigaos/ndk-include",
        "-o",
        &program.display().to_string(),
        &compiled.c_path.display().to_string(),
        "-lmieee",
        "-lamiga",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();
    let (code, stdout, stderr) = run_limited(Path::new("vc"), &vc);
    assert_eq!(code, Some(0), "{tag}: vbcc rejected the C:\n{stdout}{stderr}");
    run_under_vamos(tag, &compiled.scratch.path, &program)
}

/// Runs `program` under `vamos` in `dir`, so a file it creates lands there
/// and not in the test's working directory, and returns its exit code and
/// output.
fn run_under_vamos(tag: &str, dir: &Path, program: &Path) -> (Option<i32>, String) {
    let output = Command::new("sh")
        .args(["-c", "ulimit -S -t \"$1\" && shift && exec \"$@\"", "sh", CPU_SECONDS, "vamos"])
        .arg(program)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|err| panic!("{tag}: cannot run vamos: {err}"));
    (
        output.status.code(),
        format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)),
    )
}

/// A buffer larger than `vamos` memory is `null`, and an empty one is not.
#[test]
fn should_return_null_for_a_buffer_larger_than_amiga_memory() {
    if !amiga_sdk_present() {
        return;
    }
    let source = "module m;
import { println } from std.io;
import { bufferNew, bufferLen } from std.mem;
func main(): i32 {
    let empty = bufferNew(0);
    if (empty == null) {
        println(\"null empty\");
    } else {
        println($\"empty {bufferLen(empty)}\");
    }
    let big = bufferNew(67108864);
    if (big == null) {
        println(\"null buffer\");
        return 0;
    }
    println($\"buffer {bufferLen(big)}\");
    return 0;
}
";
    for (profile, crt) in AMIGA_PROFILES {
        let (code, output) = vamos_run("amiga-buffer-null", profile, crt, source);
        assert_eq!(code, Some(0), "{profile}: {output}");
        assert_eq!(output, "empty 0\nnull buffer\n", "{profile}");
    }
}

/// Non-finite floats print `nan`, `inf`, and `-inf` on the Amiga profiles,
/// as on host.
#[test]
fn should_print_non_finite_floats_as_nan_inf_and_minus_inf_on_amiga() {
    if !amiga_sdk_present() {
        return;
    }
    let source = "module m;
import { println } from std.io;
import { text } from std.fmt;
func main(): i32 {
    let zero: f64 = 0.0;
    let values: f64[4] = [zero / zero, -(zero / zero), 1.0 / zero, -1.0 / zero];
    for (v in values) {
        println($\"{v}\");
        println(text(v));
    }
    return 0;
}
";
    for (profile, crt) in AMIGA_PROFILES {
        let (code, output) = vamos_run("amiga-non-finite", profile, crt, source);
        assert_eq!(code, Some(0), "{profile}: {output}");
        assert_eq!(output, "nan\nnan\nnan\nnan\ninf\ninf\n-inf\n-inf\n", "{profile}");
    }
}

/// The Amiga copy helpers and `Write` follow the host's empty-range rules.
#[test]
fn should_skip_the_copy_of_an_empty_range_and_refuse_a_negative_write_on_amiga() {
    let file = "shim_hosted_amiga.c";
    let copy = shim_function(file, "void *cl_memcpy(void *dst, const void *src, ULONG n)");
    assert_before("cl_memcpy", &copy, "if (n == 0) { return dst; }", "memcpy(dst, src, (size_t)n)");
    let append = shim_function(file, "void cl_buffer_append(void *handle, APTR src, ULONG n)");
    assert_before("cl_buffer_append", &append, "if (n == 0) { return; }", "memcpy(");
    let write = shim_function(file, "void cl_buffer_write(void *handle, ULONG off, APTR src, ULONG n)");
    assert!(
        write.contains("if (n > 0) { memcpy(buffer->data + off, src, (size_t)n); }"),
        "cl_buffer_write: the copy must be skipped for an empty write:\n{write}"
    );
    let file_write = shim_function(file, "LONG Write(BPTR file, APTR buffer, LONG length)");
    assert_before("Write", &file_write, "if (length < 0) { return -1; }", "fwrite(");
    assert_before("Write", &file_write, "if (length == 0) { return 0; }", "fwrite(");
}

/// A buffer that cannot be allocated is null on every hosted profile: the
/// shim entry allocates without trapping and frees the descriptor when the
/// data fails, and `bufferFrom` returns before it writes.
#[test]
fn should_allocate_a_buffer_without_trapping_and_return_null_before_writing() {
    for (file, signature) in [
        ("shim_host.c", "void *cl_buffer_try_new(unsigned int size)"),
        ("shim_hosted_amiga.c", "void *cl_buffer_try_new(ULONG size)"),
    ] {
        let body = shim_function(file, signature);
        assert!(!body.contains("cl_trap"), "{file}: the entry must not trap:\n{body}");
        assert!(body.contains("malloc(size == 0 ? 1 : size)"), "{file}: an empty buffer takes one byte:\n{body}");
        assert_before(file, &body, "if (buffer->data == NULL) { free(buffer); return NULL; }", "buffer->len = size;");
    }
    // No Amiga object reaches 2 GiB, and GCC rejects an inlined `malloc` of a
    // constant above the largest object, so the Amiga entry refuses such a
    // size first.
    let amiga = shim_function("shim_hosted_amiga.c", "void *cl_buffer_try_new(ULONG size)");
    assert_before("cl_buffer_try_new", &amiga, "if (size > 0x7fffffffUL) { return NULL; }", "malloc(sizeof *buffer)");
    let mem = repository_file("stdlib/std.mem.clo").split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(mem.contains("func cl_buffer_try_new(size: usize): Buffer?;"), "std.mem binds the entry");
    assert!(mem.contains("export func bufferNew(size: usize): Buffer? { return cl_buffer_try_new(size); }"));
    let from = &mem[mem.find("export func bufferFrom").expect("bufferFrom")..];
    assert_before("bufferFrom", from, "if (b == null) { return null; }", "cl_buffer_write(");
}

/// A failed seek, tell, or length leaves the stream as it was: the stream is
/// settled first with a seek to its own position, which writes a write
/// stream's pending bytes and keeps a write error, an error the call itself
/// set is cleared and the position restored, and an earlier error stays.
#[test]
fn should_restore_the_stream_after_a_failed_seek_tell_or_length() {
    let file = "shim_hosted_amiga.c";
    let seek = shim_function(file, "BOOL cl_dos_seek(BPTR file, LONG offset, LONG whence)");
    let order = [
        "had_error = ferror(stream) != 0;",
        "if (fseek(stream, 0L, SEEK_CUR) != 0 && !had_error && ferror(stream)) { return FALSE; }",
        "position = ftell(stream);",
        "if (fseek(stream, (long)offset, origin) == 0) { return TRUE; }",
        "if (!had_error) { clearerr(stream); (void)fseek(stream, position, SEEK_SET); }",
    ];
    for pair in order.windows(2) {
        assert_before("cl_dos_seek", &seek, pair[0], pair[1]);
    }
    assert_before("cl_dos_seek", &seek, "if (position < 0) {", "if (fseek(stream, (long)offset, origin)");
    // C leaves `fflush` undefined on an input stream, and vbcc's drops the
    // read buffer, so neither call settles the stream with it.
    assert!(!seek.contains("fflush(stream)"), "cl_dos_seek: {seek}");
    let tell = shim_function(file, "LONG cl_dos_tell(BPTR file)");
    assert_before("cl_dos_tell", &tell, "had_error = ferror(stream) != 0;", "position = ftell(stream);");
    assert!(tell.contains("if (!had_error) { clearerr(stream); }"), "cl_dos_tell: {tell}");
    assert!(!tell.contains("fseek("), "cl_dos_tell has no position to restore: {tell}");
    let length = shim_function(file, "LONG cl_dos_file_length(BPTR file)");
    for pair in [
        "had_error = ferror(stream) != 0;",
        "if (fseek(stream, 0L, SEEK_CUR) != 0 && !had_error && ferror(stream)) { return -1; }",
        "if (fseek(stream, 0L, SEEK_END) == 0) { end = ftell(stream); }",
        "if (end < 0 && !had_error) { clearerr(stream); }",
        "if (fseek(stream, position, SEEK_SET) != 0) { return -1; }",
    ]
    .windows(2)
    {
        assert_before("cl_dos_file_length", &length, pair[0], pair[1]);
    }
}

/// `audioStop`, the serial, parallel, and printer transfers, and
/// `delayTicks` end on a break; the audio drop keeps a plain wait, so a break
/// can never leave channels allocated.
#[test]
fn should_end_the_user_visible_device_waits_on_a_break() {
    let file = "shim_hosted_amiga.c";
    let delay = shim_function(file, "void cl_delay_ticks(ULONG ticks)");
    assert!(
        delay.contains("if (ticks == 0) { cl_irq_check_fault(); return; }"),
        "a zero delay reports a handler's fault without Delay(0): {delay}"
    );
    assert!(
        delay.contains(
            "while (ticks > 0) { ULONG slice = ticks > 10 ? 10 : ticks; Delay((LONG)slice); ticks -= slice; cl_check_break(); cl_irq_check_fault(); }"
        ),
        "delayTicks waits in slices and checks after each: {delay}"
    );
    assert!(!delay.contains("Delay((LONG)ticks)") && !delay.contains("Delay(0)"), "delayTicks waits in slices: {delay}");
    let finish = shim_function(file, "static void cl_audio_finish_channel(cl_audio *audio, int channel, int breakable)");
    assert!(
        finish.contains(
            "if (breakable) { cl_wait_io_or_break(&write->ioa_Request, &audio->write_pending[channel]); } (void)WaitIO(&write->ioa_Request);"
        ),
        "the finish waits breakably only when asked: {finish}"
    );
    let stop = shim_function(file, "void cl_audio_stop(void *handle, UBYTE channel)");
    assert!(stop.contains("cl_audio_finish_channel(audio, (int)channel, 1);"), "audioStop: {stop}");
    let free = shim_function(file, "void cl_audio_free(void *handle)");
    assert!(free.contains("cl_audio_finish_channel(audio, index, 0);"), "the drop: {free}");
    let services = "shim_hosted_amiga_optional_services.c";
    let helper = shim_function(services, "static BYTE cl_device_wait_or_break(struct IORequest *request)");
    for pair in ["SendIO(request);", "cl_wait_io_or_break(request, &pending);", "return (BYTE)WaitIO(request);"].windows(2) {
        assert_before("cl_device_wait_or_break", &helper, pair[0], pair[1]);
    }
    for signature in [
        "LONG cl_serial_write(void *handle, APTR data, ULONG length)",
        "LONG cl_serial_read(void *handle, APTR data, ULONG length)",
        "LONG cl_parallel_write(void *handle, APTR data, ULONG length)",
        "LONG cl_printer_write(void *handle, APTR data, ULONG length)",
    ] {
        let body = shim_function(services, signature);
        assert!(body.contains("cl_device_wait_or_break(") && !body.contains("DoIO("), "{signature}: {body}");
    }
}

/// A commodity broker is activated once it is built.
#[test]
fn should_activate_a_commodity_broker_after_building_it() {
    let body = shim_function("shim_hosted_amiga_optional_services.c", "void *cl_commodity_open(char *name");
    assert_before(
        "cl_commodity_open",
        &body,
        "commodity->broker = CxBroker(&broker, &error);",
        "ActivateCxObj(commodity->broker, TRUE);",
    );
}

/// The Amiga shim's minor protocol fixes, each pinned in its function body.
#[test]
fn should_pin_the_amiga_shim_minor_fixes() {
    let main = "shim_hosted_amiga.c";
    let begin = shim_function(main, "BOOL cl_layer_begin_update(void *handle)");
    assert!(begin.contains("layer->updating = began ? 1 : 2;"), "a: {begin}");
    let end = shim_function(main, "void cl_layer_end_update(void *handle)");
    assert!(end.contains("EndUpdate(layer->layer, layer->updating == 1 ? TRUE : FALSE);"), "a: {end}");
    let open = shim_function(main, "void *cl_video_display_open(void *front_handle, void *back_handle)");
    assert!(open.contains("cl_video_display_open_at(front_handle, back_handle, 0, 0)"), "b: {open}");
    let flip = shim_function(main, "void cl_video_display_flip(void *handle)");
    assert_before(
        "c",
        &flip,
        "display->raster_set = (custom->dmaconr & DMAF_RASTER) == 0;",
        "custom->dmacon = (UWORD)(DMAF_SETCLR | DMAF_RASTER);",
    );
    let free = shim_function(main, "void cl_video_display_free(void *handle)");
    assert_before("c", &free, "LoadView(display->old_view);", "if (display->raster_set) {");
    assert!(free.contains("->dmacon = (UWORD)DMAF_RASTER;"), "c: only the raster bit is cleared: {free}");
    for signature in [
        "void cl_fill(void *screen_handle",
        "void cl_window_fill(void *window_handle",
        "void cl_layer_fill(void *handle",
    ] {
        let body = shim_function(main, signature);
        assert_before(signature, &body, "cl_order_rect(&x1, &y1, &x2, &y2);", "RectFill(");
    }
    // Text measurement is chunked instead of clamped: each TextLength call
    // measures at most the font's chunk, and the sum saturates.
    let width = shim_function(main, "LONG cl_text_width(void *handle");
    assert!(!width.contains("count = 32767;"), "the measured count is not clamped: {width}");
    assert_before("width", &width, "ULONG n = count < font->chunk ? count : font->chunk;", "TextLength(");
    assert!(width.contains("if (part > 0 && sum > 0x7FFFFFFFL - part) {"), "the sum saturates: {width}");
    let wrap = shim_function(main, "static void *cl_font_wrap(struct TextFont *font, int owns)");
    assert!(wrap.contains("handle->chunk = cl_font_chunk(font);"), "every font handle has a chunk: {wrap}");
    for (signature, call) in [
        ("void cl_window_text_draw(void *window_handle", "Text("),
        ("void cl_layer_text(void *handle", "Text("),
    ] {
        let body = shim_function(main, signature);
        assert_before(signature, &body, "if (count > 32767) { count = 32767; }", call);
    }
    let icon = shim_function("shim_hosted_amiga_20.c", "void *cl_add_app_icon(void *port_handle");
    assert!(
        icon.contains("object, WorkbenchBase->lib_Version >= 44 ? tags : NULL);"),
        "f: the V44 tag list is passed only on V44+, NULL before: {icon}"
    );
    let ui = "shim_hosted_amiga_optional_ui.c";
    let asl = shim_function(ui, "void *cl_asl_new(char *title, char *initial, BOOL save)");
    assert!(
        asl.contains("tags[tag_count].ti_Tag = ASLFR_Flags1; tags[tag_count].ti_Data = FRF_DOSAVEMODE;")
            && !asl.contains("ti_Tag = ASLFR_DoSaveMode"),
        "f: save mode is the V36 flag: {asl}"
    );
    let window = shim_function("shim_hosted_amiga_20.c", "void *cl_add_app_window(void *window_handle");
    assert_before("g", &window, "cl_window_retain_ui(", "AddAppWindowA(");
    let release = shim_function("shim_hosted_amiga_20.c", "static void cl_release_app_window(void *handle)");
    assert_before("g", &release, "RemoveAppWindow(record->app);", "cl_window_release_ui(record->window);");
    let split = shim_function(ui, "static void cl_asl_split(char *initial, char **drawer, char **file)");
    assert_before("i", &split, "memmove(last + 2, last + 1, strlen(last + 1) + 1);", "last[1] = '\\0';");
    let path = shim_function(ui, "LONG cl_asl_path(void *handle_void, APTR buffer, ULONG length)");
    assert!(path.contains("drawer[count - 1] != ':' && drawer[count - 1] != '/'"), "i: {path}");
    let smoke = repository_file("docker/scripts/a600-addons-smoke.sh");
    assert!(!smoke.contains("grep -aq 'asl.txt'"), "i: the ASL path is compared exactly");
    assert!(smoke.contains("CNEXT:asl.txt"), "i: the expected ASL path");
    let services = "shim_hosted_amiga_optional_services.c";
    let succeed = shim_function(services, "static void cl_rexx_succeed(struct RexxMsg *message)");
    assert_before("j: a held command replied at exit stays failed", &succeed, "if (cl_exiting) { return; }", "message->rm_Result1 = 0;");
    for needle in [
        "message->rm_Node.mn_Length >= sizeof(struct RexxMsg)",
        "IsRexxMsg(message)",
        "!cl_rexx_has_lifetime(message)",
        "(message->rm_Action & RXCODEMASK) == RXCOMM",
        "message->rm_Result1 = 0; message->rm_Result2 = 0;",
    ] {
        assert!(succeed.contains(needle), "j: {needle}: {succeed}");
    }
    let reply = shim_function(services, "void cl_rexx_reply(void *handle_void)");
    assert_before("j", &reply, "cl_rexx_succeed(handle->message);", "cl_rexx_return(handle->message);");
    let returned = shim_function(services, "static void cl_rexx_return(struct RexxMsg *message)");
    assert!(!returned.contains("rm_Result"), "j: the plain return sets no result: {returned}");
    let serial = shim_function(services, "void *cl_serial_open(LONG unit, ULONG baud)");
    assert_before("m", &serial, "OpenDevice(", "serial->request->io_Baud = baud;");
    assert!(
        serial.contains("serial->request->io_Baud = baud; serial->request->IOSer.io_Command = SDCMD_SETPARAMS;"),
        "m: the baud rate is set right before SDCMD_SETPARAMS: {serial}"
    );
    let extended = shim_function(main, "static int cl_device_is_extended(const char *name)");
    assert!(extended.contains("\"narrator.device\","), "o: {extended}");
}

/// Ordinary seeks on a written and on a read file behave as before the
/// failed-seek recovery: the flush a seek now starts with is harmless on a
/// stream that was only read.
#[test]
fn should_seek_and_read_on_written_and_read_files_on_amiga() {
    if !amiga_sdk_present() {
        return;
    }
    let source = "module m;
import { println, File, openFile, createFile, readFile, writeBytes, MODE_OLDFILE } from std.io;
import { toCString } from std.text;
import { seekFile, filePosition, fileLength } from std.amiga.dos;
import { slice } from std.mem;
func main(): i32 {
    let w: File? = createFile(toCString(\"seek.bin\"));
    if (w == null) { return 1; }
    let data: u8[6] = [1, 2, 3, 4, 5, 6];
    println($\"wrote {writeBytes(w, slice(data, 0, 6))} seek {seekFile(w, 2, 0)} pos {filePosition(w)} len {fileLength(w)}\");
    let r: File? = openFile(toCString(\"seek.bin\"), MODE_OLDFILE);
    if (r == null) { return 2; }
    let buf: u8[4] = [0, 0, 0, 0];
    println($\"seek {seekFile(r, 3, 0)} read {readFile(r, slice(buf, 0, 4))} first {buf[0]} pos {filePosition(r)}\");
    println($\"rewind {seekFile(r, 0, 0)} read {readFile(r, slice(buf, 0, 4))} first {buf[0]} len {fileLength(r)} pos {filePosition(r)}\");
    return 0;
}
";
    for (profile, crt) in AMIGA_PROFILES {
        let (code, output) = vamos_run("amiga-seek", profile, crt, source);
        assert_eq!(code, Some(0), "{profile}: {output}");
        assert_eq!(
            output,
            "wrote 6 seek true pos 2 len 6\nseek true read 3 first 4 pos 6\nrewind true read 4 first 1 len 6 pos 4\n",
            "{profile}"
        );
    }
}

/// An error the file already had survives a failed seek, so a read error
/// keeps reporting -1: the seek clears and restores only under `!had_error`.
#[test]
fn should_keep_an_earlier_read_error_after_a_failed_seek() {
    let seek = shim_function("shim_hosted_amiga.c", "BOOL cl_dos_seek(BPTR file, LONG offset, LONG whence)");
    let clears = seek.matches("clearerr(stream);").count();
    let guarded = seek.matches("if (!had_error) { clearerr(stream);").count();
    assert!(clears > 0 && clears == guarded, "every clear is guarded: {seek}");
    let read = shim_function("shim_hosted_amiga.c", "LONG Read(BPTR file, APTR buffer, LONG length)");
    assert_before("Read", &read, "if (ferror((FILE *)(intptr_t)file)) { return -1; }", "fread(");
}

/// `bufferFrom` of an empty slice is an empty buffer, not null, and a copy
/// of a non-empty one holds its bytes.
#[test]
fn should_copy_an_empty_or_non_empty_slice_into_a_buffer() {
    let source = "module m;
import { println } from std.io;
import { bufferFrom, bufferBytes, bufferLen, slice } from std.mem;
func main(): i32 {
    let data: u8[3] = [7, 8, 9];
    let empty = bufferFrom(slice(data, 0, 0));
    if (empty == null) {
        println(\"null\");
        return 1;
    }
    println($\"empty {bufferLen(empty)}\");
    let full = bufferFrom(slice(data, 0, 3));
    if (full == null) {
        println(\"null\");
        return 1;
    }
    let bytes = bufferBytes(full);
    println($\"full {len(bytes)} {bytes[0]} {bytes[2]}\");
    return 0;
}
";
    let compiled = compile("buffer-from", "host", source, &[]);
    assert_eq!(build_and_run("buffer-from", &compiled), "empty 0\nfull 3 7 9\n");
}

/// `audioPlay` starts its write through the device's BEGINIO vector, which
/// passes the request's flags; SendIO would zero them.
#[test]
fn should_start_an_audio_write_through_beginio() {
    let play = shim_function("shim_hosted_amiga.c", "BOOL cl_audio_play(void *handle, UBYTE channel, void *sample_handle)");
    assert_before("audioPlay", &play, "block->ioa_Request.io_Flags = ADIOF_PERVOL;", "cl_begin_io(&block->ioa_Request);");
    assert!(!play.contains("SendIO("), "audioPlay: {play}");
    let begin = shim_function("shim_hosted_amiga.c", "static inline void cl_begin_io(struct IORequest *request)");
    for needle in [
        "register struct IORequest *cl_a1 __asm(\"a1\") = request;",
        "register void *cl_base __asm(\"a6\") = request->io_Device;",
        "jsr %/a6@(-30:W)",
    ] {
        assert!(begin.contains(needle), "cl_begin_io: {needle}: {begin}");
    }
}

/// vbcc's C library: a relative seek and a length after a buffered read
/// keep the position, and a seek it rejects leaves the file readable, so the
/// read that follows reads from the restored position instead of reporting
/// -1. libnix hides the same failed seek on a read file, so only the vbcc
/// build reaches the failure path there under `vamos`.
#[test]
fn should_seek_after_a_read_and_read_on_after_a_failed_seek_in_a_vbcc_build() {
    if !amiga_sdk_present() {
        return;
    }
    let vbcc = Command::new("sh")
        .args(["-c", "command -v vc"])
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !vbcc {
        eprintln!("skip: vbcc is absent");
        return;
    }
    let source = "module m;
import { println, File, openFile, createFile, readFile, writeBytes, MODE_OLDFILE } from std.io;
import { toCString } from std.text;
import { seekFile, filePosition, fileLength } from std.amiga.dos;
import { slice } from std.mem;
func write(): i32 {
    let w: File? = createFile(toCString(\"seek.bin\"));
    if (w == null) { return -1; }
    let data: u8[8] = [1, 2, 3, 4, 5, 6, 7, 8];
    return writeBytes(w, slice(data, 0, 8));
}
func main(): i32 {
    println($\"wrote {write()}\");
    let r: File? = openFile(toCString(\"seek.bin\"), MODE_OLDFILE);
    if (r == null) { return 2; }
    let buf: u8[2] = [0, 0];
    println($\"read {readFile(r, slice(buf, 0, 2))} first {buf[0]} pos {filePosition(r)}\");
    println($\"cur {seekFile(r, 1, 1)} pos {filePosition(r)}\");
    println($\"read {readFile(r, slice(buf, 0, 2))} first {buf[0]}\");
    println($\"len {fileLength(r)} pos {filePosition(r)}\");
    println($\"read {readFile(r, slice(buf, 0, 2))} first {buf[0]}\");
    println($\"bad {seekFile(r, -5, 0)} pos {filePosition(r)}\");
    println($\"read {readFile(r, slice(buf, 0, 2))} first {buf[0]}\");
    return 0;
}
";
    let (code, output) = vamos_run_vbcc("vbcc-seek", source);
    assert_eq!(code, Some(0), "{output}");
    assert_eq!(
        output,
        "wrote 8\nread 2 first 1 pos 2\ncur true pos 3\nread 2 first 4\nlen 8 pos 5\nread 2 first 6\nbad false pos 7\nread 1 first 8\n"
    );
}
