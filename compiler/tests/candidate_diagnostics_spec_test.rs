//! Specification tests for intrinsic call judgments and their ordinary-call controls.
//!
//! Each rejected program must report its primary error at the relevant source
//! expression and write no C. Buildable controls use strict C99 and run on host.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// One compiler run owns its scratch files, even if an assertion fails.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::var_os("CODEOPS_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let path = root.join(format!(
            "clc-candidate-diagnostics-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create a fresh scratch directory");
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a tool in its fixture directory with a wall-time bound.
fn tool(dir: &Path, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new("timeout");
    command
        .args(["--verbose", "--kill-after=5s", "30s"])
        .arg(program)
        .current_dir(dir);
    command
}

/// Emits `out.c` from `main.clo` and optional companion modules.
fn compile(source: &str, modules: &[(&str, &str)]) -> (ScratchDir, Output) {
    let scratch = ScratchDir::new();
    fs::write(scratch.0.join("main.clo"), source).expect("write main.clo");
    let mut command = tool(&scratch.0, env!("CARGO_BIN_EXE_clc"));
    command.args(["--profile", "host", "-o", "out.c", "main.clo"]);
    for (name, text) in modules {
        fs::write(scratch.0.join(name), text).expect("write companion module");
        command.arg(name);
    }
    let result = command.output().expect("run clc");
    (scratch, result)
}

/// Finds the possible diagnostic starts within `target` on the one source line
/// that contains it. `context` distinguishes it from identical nearby text.
fn source_site(source: &str, context: &str, target: &str) -> (usize, std::ops::Range<usize>) {
    let start = source
        .find(context)
        .expect("diagnostic context is in the source");
    let offset = start
        + context
            .find(target)
            .expect("diagnostic target is in its context");
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().expect("last line").len() + 1;
    (line, column..column + target.len())
}

/// Returns a mismatch so a case table can report every independent compiler
/// result, even if the first witness is accepted or reports the wrong error.
fn rejection_mismatch(
    tag: &str,
    source: &str,
    modules: &[(&str, &str)],
    diagnostic: &str,
    context: &str,
    target: &str,
) -> Option<String> {
    rejection_reports_mismatch(tag, source, modules, (&[diagnostic], true), context, target)
}

/// Checks the expected reports in order at one expression. Some name errors
/// specify only the primary report; other cases pin the exact report count.
fn rejection_reports_mismatch(
    tag: &str,
    source: &str,
    modules: &[(&str, &str)],
    (expected, exact_count): (&[&str], bool),
    context: &str,
    target: &str,
) -> Option<String> {
    let (scratch, result) = compile(source, modules);
    let stderr = String::from_utf8_lossy(&result.stderr);
    let lines: Vec<_> = stderr.lines().collect();
    let errors: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_with("error E"))
        .collect();
    let (line, columns) = source_site(source, context, target);
    let site_prefix = format!("--> main.clo:{line}:");
    let has_expected_count = errors.len() >= expected.len()
        && (!exact_count || errors.len() == expected.len());
    let has_expected_errors = has_expected_count
        && errors.iter().zip(expected).all(|((index, report), diagnostic)| {
            let column = lines
                .get(index + 1)
                .and_then(|line| line.trim_start().strip_prefix(&site_prefix))
                .and_then(|column| column.parse::<usize>().ok());
            report.starts_with(&format!("error {diagnostic}"))
                && column.is_some_and(|column| columns.contains(&column))
        });
    let wrote_c = scratch
        .0
        .join("out.c")
        .try_exists()
        .expect("check output C");
    if result.status.code() == Some(1) && has_expected_errors && !wrote_c {
        return None;
    }
    let report_scope = if exact_count { "exactly" } else { "starting with" };
    Some(format!(
        "{tag}: expected exit 1, reports {report_scope} {expected:?} at main.clo:{line} in `{target}`, and no C; \
         got status {}, C exists: {wrote_c}\n{stderr}",
        result.status
    ))
}

/// Fails after all cases have run, with each mismatch labelled by witness.
fn assert_no_mismatches(mismatches: impl IntoIterator<Item = Option<String>>) {
    let mismatches: Vec<_> = mismatches.into_iter().flatten().collect();
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// Checks source acceptance and actual emission; strict-buildable callers then
/// pass this same translation unit to the C compiler.
fn emit(tag: &str, source: &str, modules: &[(&str, &str)]) -> ScratchDir {
    let (scratch, result) = compile(source, modules);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{tag}: clc rejected the program:\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let size = fs::metadata(scratch.0.join("out.c"))
        .expect("emitted C")
        .len();
    assert!(size > 0, "{tag}: clc emitted empty C");
    scratch
}

/// Strict-builds accepted host C, runs it, and checks both output streams.
/// A fault must terminate without reaching the rest of the source program.
fn assert_run(tag: &str, source: &str, stdout: &str, fault: Option<&str>) {
    let scratch = emit(tag, source, &[]);
    assert_run_emitted(tag, &scratch, stdout, fault);
}

/// Builds the C from an accepted fixture, including multi-module fixtures.
fn assert_run_emitted(tag: &str, scratch: &ScratchDir, stdout: &str, fault: Option<&str>) {
    let built = tool(&scratch.0, "cc")
        .args([
            "-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-fwrapv",
        ])
        .args(["out.c", "-o", "prog"])
        .output()
        .expect("run cc");
    assert!(
        built.status.success(),
        "{tag}: strict C build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    // Keep completed trace lines visible on abort, and separate the
    // program's stderr from the timeout monitor's own signal report.
    let run = tool(&scratch.0, "sh")
        .args(["-c", "exec stdbuf -oL ./prog 2>runtime.stderr"])
        .output()
        .expect("run the program");
    if fault.is_some() {
        assert!(
            !run.status.success() && run.status.code() != Some(124),
            "{tag}: expected a fault to terminate the program, got {}",
            run.status
        );
    } else {
        assert_eq!(
            run.status.code(),
            Some(0),
            "{tag}: unexpected runtime exit:\n{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        stdout,
        "{tag}: stdout"
    );
    assert_eq!(
        fs::read_to_string(scratch.0.join("runtime.stderr")).expect("read program stderr"),
        fault.unwrap_or(""),
        "{tag}: stderr"
    );
}

fn program(declarations: &str, body: &str) -> String {
    format!(
        "module probe.main;\n{declarations}\nfunc main(): i32 {{\n    {body}\n    return 0;\n}}\n"
    )
}

/// These call forms all take a written message. The receiver of dot `assert`
/// is a Boolean literal so the test exercises the already-resolved intrinsic.
const MESSAGE_CALLS: [(&str, &str); 3] = [
    ("free-panic", "panic("),
    ("free-assert", "assert(true, "),
    ("dot-assert", "true.assert("),
];

#[test]
fn should_reject_each_wrong_written_arity() {
    let cases = [
        ("free-assert-no-condition", "assert()"),
        ("free-assert-extra", r#"assert(true, "a", "b")"#),
        ("free-panic-missing", "panic()"),
        ("free-panic-extra", r#"panic("a", "b")"#),
        ("dot-assert-extra", r#"true.assert("a", "b")"#),
        ("dot-panic-extra", r#""a".panic("b")"#),
    ];
    assert_no_mismatches(cases.into_iter().map(|(tag, call)| {
        let source = program("", &format!("{call};"));
        rejection_mismatch(tag, &source, &[], "E10308:", call, call)
    }));
}

#[test]
fn should_keep_accepting_free_assertions_without_a_message() {
    assert_run("free-assert-one", &program("", "assert(true);"), "", None);
}

#[test]
fn should_keep_accepting_dot_assertions_without_a_message() {
    assert_run("dot-assert-zero", &program("", "true.assert();"), "", None);
}

#[test]
fn should_reject_concrete_non_text_messages_at_the_message() {
    let cases = [
        ("free-panic-integer", "panic(3)", "3"),
        ("free-panic-bool", "panic(true)", "true"),
        ("free-panic-float", "panic(1.5)", "1.5"),
        ("free-assert-integer", "assert(true, 1)", "1"),
        ("dot-assert-integer", "true.assert(1)", "1"),
    ];
    assert_no_mismatches(cases.into_iter().map(|(tag, call, message)| {
        let source = program("", &format!("{call};"));
        rejection_mismatch(tag, &source, &[], "E10200:", call, message)
    }));
}

#[test]
fn should_reject_enum_messages_in_all_name_spellings() {
    const ENUM: &str = "module probe.enums;\nexport enum Mode: u8 { low }\n";
    let companion: &[(&str, &str)] = &[("modes.clo", ENUM)];
    let spellings = [
        ("local", "enum Mode: u8 { low }", "Mode.low", &[][..]),
        (
            "imported",
            "import { Mode } from probe.enums;",
            "Mode.low",
            companion,
        ),
        ("qualified", "", "probe.enums.Mode.low", companion),
    ];
    let mut mismatches = Vec::new();
    for (spelling, declarations, message, modules) in spellings {
        for (form, prefix) in MESSAGE_CALLS {
            let call = format!("{prefix}{message})");
            let source = program(declarations, &format!("{call};"));
            mismatches.push(rejection_mismatch(
                &format!("{spelling}-{form}"),
                &source,
                modules,
                "E10200:",
                &call,
                message,
            ));
        }
    }
    assert_no_mismatches(mismatches);
}

#[test]
fn should_keep_the_missing_panic_member_error_for_a_scalar_receiver() {
    let source = program("", "let n: i32 = 3;\n    n.panic();");
    assert_no_mismatches([rejection_mismatch(
        "scalar-panic-receiver",
        &source,
        &[],
        "E10212: 'panic' is not a member of 'i32'",
        "n.panic()",
        "n",
    )]);
}

#[test]
fn should_distinguish_untyped_null_unsupported_nullable_and_unnarrowed_text() {
    let messages = [
        ("untyped-null", "", "", "null", "E10012:"),
        (
            "nullable-file",
            "import { File } from std.io;",
            "let msg: File? = null;\n    ",
            "msg",
            "E10200:",
        ),
        (
            "nullable-string",
            "import { String, stringOf } from std.text;",
            "let msg: String? = stringOf(\"present\");\n    ",
            "msg",
            "E10010:",
        ),
    ];
    let mut mismatches = Vec::new();
    for (kind, declarations, setup, message, code) in messages {
        for (form, prefix) in MESSAGE_CALLS {
            let call = format!("{prefix}{message})");
            let source = program(declarations, &format!("{setup}{call};"));
            mismatches.push(rejection_mismatch(
                &format!("{kind}-{form}"),
                &source,
                &[],
                code,
                &call,
                message,
            ));
        }
    }
    assert_no_mismatches(mismatches);
}

#[test]
fn should_report_invalid_concrete_conditions_without_ownership_errors() {
    let cases = [
        ("free-integer-condition", "assert(n, msg)", "n"),
        ("dot-integer-condition", "n.assert(msg)", "n"),
        ("free-null-condition", r#"assert(null, "m")"#, "null"),
        ("dot-null-condition", r#"null.assert("m")"#, "null"),
    ];
    assert_no_mismatches(cases.into_iter().map(|(tag, call, target)| {
        let source = program(
            "import { String } from std.text;",
            &format!("let n: i32 = 1;\n    let msg: String? = null;\n    {call};"),
        );
        rejection_mismatch(
            tag,
            &source,
            &[],
            "E10218: condition must be 'bool'",
            call,
            target,
        )
    }));
}

#[test]
fn should_accept_narrowed_concrete_assertion_messages() {
    let source = program(
        "import { String, stringOf } from std.text;",
        r#"let msg: String? = stringOf("present");
    if (msg == null) { return 7; }
    assert(true, msg);
    true.assert(msg);"#,
    );
    assert_run("guarded-concrete-assert", &source, "", None);
}

#[test]
fn should_print_narrowed_concrete_panic_text() {
    let source = program(
        "import { String, stringOf } from std.text;",
        r#"let msg: String? = stringOf("guarded");
    if (msg != null) { panic(msg); }"#,
    );
    assert_run(
        "guarded-concrete-panic",
        &source,
        "",
        Some("panic: guarded\n"),
    );
}

#[test]
fn should_print_an_empty_message_for_bare_str() {
    let source = program("", "let msg: str = null;\n    panic(msg);");
    assert_run("bare-empty-str", &source, "", Some("panic: \n"));
}

#[test]
fn should_print_an_empty_message_for_bare_cstring() {
    let source = program("", "let msg: cstring = null;\n    panic(msg);");
    assert_run("bare-empty-cstring", &source, "", Some("panic: \n"));
}

/// Varies the message type without changing the intrinsic call site.
fn generic_message_program(declarations: &str, body: &str, main: &str) -> String {
    program(
        &format!("{declarations}\nfunc probe<T>(m: T): void {{ {body} }}"),
        main,
    )
}

#[test]
fn should_judge_generic_parameter_messages_at_the_instance() {
    const TEXT: &str = "import { String, stringOf } from std.text;";
    let mut mismatches = Vec::new();
    for (form, prefix) in MESSAGE_CALLS {
        let call = format!("{prefix}m)");
        let body = format!("{call};");
        for (kind, declarations, main, code) in [
            ("integer", "", "probe<i32>(3);", "E10200:"),
            (
                "nullable-string",
                TEXT,
                r#"let msg: String? = stringOf("present"); probe<String?>(msg);"#,
                "E10010:",
            ),
        ] {
            let source = generic_message_program(declarations, &body, main);
            mismatches.push(rejection_mismatch(
                &format!("{kind}-{form}"),
                &source,
                &[],
                code,
                &call,
                "m",
            ));
        }
    }
    assert_no_mismatches(mismatches);
}

#[test]
fn should_run_generic_free_and_dot_assertions_with_text_instances() {
    let source = generic_message_program(
        "import { String, stringOf } from std.text;",
        "assert(true, m); true.assert(m);",
        r#"probe<static str>("literal"); probe<String>(stringOf("owned"));"#,
    );
    assert_run("generic-text-assert", &source, "", None);
}

#[test]
fn should_print_the_text_of_a_generic_panic_message() {
    let source = generic_message_program("", "panic(m);", r#"probe<static str>("generic");"#);
    assert_run("generic-text-panic", &source, "", Some("panic: generic\n"));
}

#[test]
fn should_run_guarded_generic_free_and_dot_assertions() {
    let source = generic_message_program(
        "import { String, stringOf } from std.text;\nimport { println } from std.io;",
        r#"if (m != null) { assert(true, m); true.assert(m); println("guarded"); }"#,
        r#"let msg: String? = stringOf("present"); probe<String?>(msg);"#,
    );
    assert_run("guarded-generic-assert", &source, "guarded\n", None);
}

#[test]
fn should_print_the_text_of_a_guarded_generic_panic_message() {
    let source = generic_message_program(
        "import { String, stringOf } from std.text;",
        "if (m != null) { panic(m); }",
        r#"let msg: String? = stringOf("guarded"); probe<String?>(msg);"#,
    );
    assert_run(
        "guarded-generic-panic",
        &source,
        "",
        Some("panic: guarded\n"),
    );
}

#[test]
fn should_print_a_text_message_from_a_declared_generic_field() {
    let source = program(
        r#"struct Holder<T> { m: T; }
func probe<T>(c: Holder<T>): void { panic(c.m); }"#,
        r#"probe<static str>(Holder<static str> { m: "field" });"#,
    );
    assert_run("declared-holder-text", &source, "", Some("panic: field\n"));
}

#[test]
fn should_judge_opaque_message_projections_without_masking_member_errors() {
    let cases = [
        (
            "opaque-integer",
            "struct Holder { m: i32; }",
            "Holder { m: 3 }",
            "E10200:",
        ),
        (
            "opaque-missing",
            "struct Holder { other: i32; }",
            "Holder { other: 3 }",
            "E10212: 'm' is not a member of 'Holder'",
        ),
    ];
    assert_no_mismatches(cases.into_iter().map(|(tag, declaration, argument, code)| {
        let source = program(
            &format!("{declaration}\nfunc probe<T>(c: T): void {{ panic(c.m); }}"),
            &format!("probe<Holder>({argument});"),
        );
        rejection_mismatch(tag, &source, &[], code, "panic(c.m)", "c.m")
    }));
}

#[test]
fn should_keep_source_acceptance_for_an_opaque_text_panic_message() {
    let source = program(
        r#"import { toCString } from std.text;
struct Holder { m: cstring; }
func probe<T>(c: T): void { panic(c.m); }"#,
        r#"let msg: cstring = toCString("opaque");
    probe<Holder>(Holder { m: msg });"#,
    );
    // This accepted projection has a known C typing limitation. Its C is
    // compared against the baseline separately without building or running it.
    let _scratch = emit("opaque-text", &source, &[]);
}

#[test]
fn should_reject_numeric_sum_messages_but_keep_the_original_failed_operator_report() {
    let mut mismatches = Vec::new();
    for (form, prefix) in MESSAGE_CALLS {
        let call = format!("{prefix}c.v + c.w)");
        let source = program(
            &format!("struct Pair {{ v: i32; w: i32; }}\nfunc probe<T>(c: T): void {{ {call}; }}"),
            "probe<Pair>(Pair { v: 1, w: 2 });",
        );
        mismatches.push(rejection_mismatch(
            form,
            &source,
            &[],
            "E10200:",
            &call,
            "c.v + c.w",
        ));
    }
    let invalid = program(
        "struct Flag { v: bool; }\nfunc probe<T>(c: T): void { panic(c.v + 1); }",
        "probe<Flag>(Flag { v: true });",
    );
    mismatches.push(rejection_mismatch(
        "provisional-sum-with-bool",
        &invalid,
        &[],
        "E10222: operator '+' is not defined for 'bool'",
        "panic(c.v + 1)",
        "c.v + 1",
    ));
    assert_no_mismatches(mismatches);
}

/// The generic raw pointer always points into live, NUL-terminated storage.
const RAW_MESSAGE: &str = "let bytes: u8[4] = ['x', 'o', 'k', 0];\n    \
                           let ptr: raw u8 = unsafe &bytes[0];\n    probe<raw u8>(ptr);";

#[test]
fn should_print_free_generic_raw_panic_text_after_pointer_arithmetic() {
    let source = generic_message_program("", "unsafe { panic(m + 1); }", RAW_MESSAGE);
    assert_run(
        "generic-raw-plus-one-panic",
        &source,
        "",
        Some("panic: ok\n"),
    );
}

#[test]
fn should_reject_the_same_generic_raw_result_as_a_dot_assertion_message() {
    let source = generic_message_program("", "unsafe { true.assert(m + 1); }", RAW_MESSAGE);
    assert_no_mismatches([rejection_mismatch(
        "generic-raw-plus-one-dot-assert",
        &source,
        &[],
        "E10200:",
        "true.assert(m + 1)",
        "m + 1",
    )]);
}

#[test]
fn should_judge_a_generic_dot_assertion_condition_before_its_message() {
    let field = "struct Holder { assert: func(i32): i32; }\nfunc same(n: i32): i32 { return n; }";
    let receivers = [
        ("bool", "", "probe<bool>(true);"),
        ("field", field, "probe<Holder>(Holder { assert: same });"),
    ];
    let mut mismatches = Vec::new();
    for (receiver, declarations, main) in receivers {
        for (message, message_error) in [("1", "E10200:"), ("null", "E10012:")] {
            let call = format!("c.assert({message})");
            let source = program(
                &format!("{declarations}\nfunc probe<T>(c: T): void {{ {call}; }}"),
                main,
            );
            let (code, target) = if receiver == "bool" {
                (message_error, message)
            } else {
                ("E10218: condition must be 'bool'", "c")
            };
            mismatches.push(rejection_mismatch(
                &format!("{receiver}-receiver-{message}"),
                &source,
                &[],
                code,
                &call,
                target,
            ));
        }
    }
    assert_no_mismatches(mismatches);
}

/// A trailing print distinguishes a completed assertion from a fault.
fn ordered_assertion(condition: bool, call: &str) -> String {
    program(
        &format!(
            "import {{ println }} from std.io;\n\
             func check(): bool {{ println(\"check\"); return {condition}; }}\n\
             func message(): static str {{ println(\"message\"); return \"text\"; }}"
        ),
        &format!("{call};\n    println(\"done\");"),
    )
}

#[test]
fn should_evaluate_free_assertion_operands_in_order_even_on_success() {
    let source = ordered_assertion(true, "assert(check(), message())");
    assert_run("free-assert-order", &source, "check\nmessage\ndone\n", None);
}

#[test]
fn should_evaluate_dot_assertion_operands_in_order_even_on_success() {
    let source = ordered_assertion(true, "check().assert(message())");
    assert_run("dot-assert-order", &source, "check\nmessage\ndone\n", None);
}

#[test]
fn should_evaluate_free_assertion_operands_before_its_fault() {
    let source = ordered_assertion(false, "assert(check(), message())");
    assert_run(
        "free-assert-fault-order",
        &source,
        "check\nmessage\n",
        Some("error E11213: assertion failed\n"),
    );
}

#[test]
fn should_evaluate_dot_assertion_operands_before_its_fault() {
    let source = ordered_assertion(false, "check().assert(message())");
    assert_run(
        "dot-assert-fault-order",
        &source,
        "check\nmessage\n",
        Some("error E11213: assertion failed\n"),
    );
}

#[test]
fn should_use_the_signatures_of_callable_assert_and_panic_fields() {
    let source = program(
        r#"import { println } from std.io;
struct Actions { assert: func(i32): i32; panic: func(i32, i32): i32; }
func one(n: i32): i32 { return n + 1; }
func two(a: i32, b: i32): i32 { return a + b; }"#,
        r#"let actions = Actions { assert: one, panic: two };
    let x = actions.assert(4);
    let y = actions.panic(3, 5);
    println($"{x} {y}");"#,
    );
    assert_run("callable-field-signatures", &source, "5 8\n", None);
}

#[test]
fn should_print_free_panic_text_from_a_raw_byte_buffer() {
    let source = program(
        "",
        r#"let bytes: u8[3] = ['o', 'k', 0];
    let ptr: raw u8 = unsafe &bytes[0];
    panic(ptr);"#,
    );
    assert_run("raw-free-panic", &source, "", Some("panic: ok\n"));
}

/// Both names are real members; neither can follow another member.
const LOCAL_MODES: &str = "enum Mode: u8 { low = 2, high = 5 }";
const MODE_LIBRARY: &[(&str, &str)] = &[(
    "modes.clo",
    "module probe.enums;\nexport enum Mode: u8 { low = 2, high = 5 }\n",
)];

/// Gives the same enum either a local name, an imported name, an alias, or
/// a fully qualified module path.
const MODE_SPELLINGS: [(&str, &str, &str, &[(&str, &str)]); 4] = [
    ("local", LOCAL_MODES, "Mode", &[]),
    (
        "imported",
        "import { Mode } from probe.enums;",
        "Mode",
        MODE_LIBRARY,
    ),
    (
        "aliased",
        "import { Mode as M } from probe.enums;",
        "M",
        MODE_LIBRARY,
    ),
    ("qualified", "", "probe.enums.Mode", MODE_LIBRARY),
];

#[test]
fn should_report_the_first_bad_segment_of_a_continued_enum_path() {
    let mut mismatches = Vec::new();
    for (spelling, declarations, base, modules) in MODE_SPELLINGS {
        for (segments, bad_member) in [("low.high", "high"), ("absent.high", "absent")] {
            let path = format!("{base}.{segments}");
            let diagnostic = format!("E10212: '{bad_member}' is not a member of ");
            for (use_kind, expression) in [
                ("value", path.clone()),
                ("call-receiver", format!("{path}.len()")),
            ] {
                let source = program(declarations, &format!("let selected = {expression};"));
                mismatches.push(rejection_reports_mismatch(
                    &format!("enum-{spelling}-{use_kind}-{bad_member}"),
                    &source,
                    modules,
                    (&[&diagnostic], false),
                    &expression,
                    &path,
                ));
            }
        }
    }
    assert_no_mismatches(mismatches);
}

#[test]
fn should_accept_valid_enum_reads_in_all_spellings() {
    for (spelling, declarations, base, modules) in MODE_SPELLINGS {
        let tag = format!("enum-{spelling}-read");
        let source = program(
            &format!("import {{ println }} from std.io;\n{declarations}"),
            &format!("let selected = {base}.low;\n    println($\"{{u8(selected)}}\");"),
        );
        let scratch = emit(&tag, &source, modules);
        // Alias and module qualification have a known C limitation. Compare
        // their emitted units with the baseline separately without building.
        if matches!(spelling, "local" | "imported") {
            assert_run_emitted(&tag, &scratch, "2\n", None);
        }
    }
}

/// The same path is used in each bad expression and replaced by its valid
/// prefix in the corresponding runnable control.
const ENUM_CONSTANT_SITES: [(&str, &str, &str); 2] = [
    (
        "array-extent",
        "struct Frame { bytes: u8[usize(Mode.low.high)]; }",
        "println($\"{sizeof(Frame)}\");",
    ),
    (
        "enum-initializer",
        "enum Choice: u8 { value = Mode.low.high }",
        "println($\"{u8(Choice.value)}\");",
    ),
];

#[test]
fn should_reject_continued_enum_paths_before_folding_constants() {
    assert_no_mismatches(ENUM_CONSTANT_SITES.into_iter().map(|(tag, declaration, body)| {
        let source = program(
            &format!("import {{ println }} from std.io;\n{LOCAL_MODES}\n{declaration}"),
            body,
        );
        rejection_reports_mismatch(
            tag,
            &source,
            &[],
            (&["E10212: 'high' is not a member of "], false),
            declaration,
            "Mode.low.high",
        )
    }));
}

#[test]
fn should_fold_valid_enum_members_in_extents_and_initializers() {
    for (tag, declaration, body) in ENUM_CONSTANT_SITES {
        let valid = declaration.replace("Mode.low.high", "Mode.low");
        let source = program(
            &format!("import {{ println }} from std.io;\n{LOCAL_MODES}\n{valid}"),
            body,
        );
        assert_run(tag, &source, "2\n", None);
    }
}

#[test]
fn should_keep_the_existing_enum_member_dot_call_reports() {
    // A single enum member followed by the call name keeps the existing
    // dot-call judgment; it is not an invalid continuation of the receiver.
    const LOCAL_CALL: &str = "\
module m;
enum Color: u8 { red, green, blue }
func name(c: Color): i32 { return 1; }
func main(): i32 { let n = Color.green.name(); return 0; }
";
    let library = &[(
        "lib.clo",
        "module lib;\nexport enum Color: u8 { red, green, blue }\n",
    )];
    let imported = LOCAL_CALL.replace(
        "enum Color: u8 { red, green, blue }",
        "import { Color } from lib;",
    );
    let qualified = imported.replace("Color.green.name()", "lib.Color.red.name()");
    let local_reports = ["E10212:", "E10212:", "E10309:"];
    let imported_reports = [
        "E10212: 'green' is not a member of 'Color'",
        "E10212: 'name' is not a member of 'Color'",
        "E10309: value of type 'Color' is not callable",
    ];
    let cases = [
        (
            "enum-local-dot-call",
            LOCAL_CALL,
            &[][..],
            &local_reports,
            "Color.green.name()",
        ),
        (
            "enum-imported-dot-call",
            &imported,
            &library[..],
            &imported_reports,
            "Color.green",
        ),
        (
            "enum-qualified-dot-call",
            &qualified,
            &library[..],
            &local_reports,
            "lib.Color.red.name()",
        ),
    ];
    assert_no_mismatches(cases.into_iter().map(|(tag, source, modules, reports, target)| {
        rejection_reports_mismatch(tag, source, modules, (reports, true), target, target)
    }));
}

#[test]
fn should_keep_rejecting_module_qualified_enum_case_labels() {
    let source = program(
        r#"import { Mode } from probe.enums;
func pick(m: Mode): i32 {
    switch (m) {
        case probe.enums.Mode.low: return 1;
        default: return 0;
    }
    return 9;
}"#,
        "if (pick(Mode.high) != 0) { return 1; }",
    );
    assert_no_mismatches([rejection_mismatch(
        "qualified-enum-case-label",
        &source,
        MODE_LIBRARY,
        "E10224: expression is not constant",
        "case probe.enums.Mode.low",
        "probe.enums.Mode.low",
    )]);
}

#[test]
fn should_reject_continued_builtin_box_paths_used_as_values_or_receivers() {
    let cases = [
        ("imported-box-value", "import { Box } from std.mem;", "Box.new"),
        ("qualified-box-value", "", "std.mem.Box.new"),
        ("qualified-box-receiver", "", "std.mem.Box.v.len()"),
        ("long-qualified-box-receiver", "", "std.mem.Box.v.w.len()"),
    ];
    assert_no_mismatches(cases.into_iter().map(|(tag, declarations, expression)| {
        let source = program(declarations, &format!("let value = {expression};"));
        rejection_mismatch(
            tag,
            &source,
            &[],
            "E10219: 'Box' is a type, not a value",
            expression,
            expression,
        )
    }));
}

#[test]
fn should_resolve_a_local_std_value_before_the_builtin_module_path() {
    let source = program(
        r#"import { println } from std.io;
struct Mem { Box: u8[2]; }
struct Local { mem: Mem; }"#,
        r#"let mem = Mem { Box: [4, 9] };
    let std = Local { mem: mem };
    let size = std.mem.Box.len();
    println($"{size}");"#,
    );
    assert_run("local-std-array", &source, "2\n", None);
}

#[test]
fn should_preserve_box_type_and_constructor_uses() {
    let source = program(
        "import { Box, boxNew, boxWith } from std.mem;\nimport { println } from std.io;",
        r#"let b: Box<i32> = boxNew<i32>(8);
    let n: i32 = 0;
    boxWith(b, [borrow n] (v: i32) => { n = v; });
    println($"{n}");"#,
    );
    assert_run("box-type-and-constructor", &source, "8\n", None);
}

const CONDITION_ERROR: &str = "E10218: condition must be 'bool'";
const MEMBER_SUM: &str = "c.v + c.w";
const INTEGER_PAIR: &str = "struct Integers { v: i32; w: i32; }";
const FLOAT_PAIR: &str = "struct Floats { v: f64; w: f64; }";

/// Each function body uses exactly one condition site, so a report in one
/// construct cannot hide a missing report in another.
fn condition_bodies() -> [(&'static str, String, String); 12] {
    let sum = MEMBER_SUM;
    let grouped = format!("({sum})");
    [
        ("if", format!("if ({sum}) {{ return; }}"), sum.into()),
        ("while", format!("while ({sum}) {{ break; }}"), sum.into()),
        ("do-while", format!("do {{ }} while ({sum});"), sum.into()),
        ("for", format!("for (; {sum};) {{ break; }}"), sum.into()),
        ("not", format!("let b = !{grouped};"), grouped.clone()),
        ("conditional", format!("let n = {sum} ? 1 : 0;"), sum.into()),
        ("free-assert", format!("assert({sum});"), sum.into()),
        ("dot-assert", format!("{grouped}.assert();"), grouped.clone()),
        ("and-left", format!("let b = {grouped} && true;"), grouped.clone()),
        ("and-right", format!("let b = true && {grouped};"), grouped.clone()),
        ("or-left", format!("let b = {grouped} || false;"), grouped.clone()),
        ("or-right", format!("let b = false || {grouped};"), grouped),
    ]
}

#[test]
fn should_reject_each_generic_numeric_condition_once_per_site() {
    let instances = [
        ("integer", "probe<Integers>(Integers { v: 1, w: 2 });"),
        ("float", "probe<Floats>(Floats { v: 1.0, w: 2.0 });"),
        (
            "both",
            "probe<Integers>(Integers { v: 1, w: 2 });\n    \
             probe<Floats>(Floats { v: 1.0, w: 2.0 });",
        ),
    ];
    let mut mismatches = Vec::new();
    for (site, body, operand) in condition_bodies() {
        for (instance, main) in instances {
            let source = program(
                &format!("{INTEGER_PAIR}\n{FLOAT_PAIR}\nfunc probe<T>(c: T): void {{ {body} }}"),
                main,
            );
            mismatches.push(rejection_mismatch(
                &format!("generic-{site}-{instance}"),
                &source,
                &[],
                CONDITION_ERROR,
                &body,
                &operand,
            ));
        }
    }
    assert_no_mismatches(mismatches);
}

#[test]
fn should_keep_rejecting_concrete_numeric_conditions_at_the_operand() {
    let mut mismatches = Vec::new();
    for (site, body, operand) in condition_bodies() {
        for (kind, pair, ty) in [
            ("integer", INTEGER_PAIR, "Integers"),
            ("float", FLOAT_PAIR, "Floats"),
        ] {
            let source = program(&format!("{pair}\nfunc probe(c: {ty}): void {{ {body} }}"), "");
            mismatches.push(rejection_mismatch(
                &format!("concrete-{site}-{kind}"),
                &source,
                &[],
                CONDITION_ERROR,
                &body,
                &operand,
            ));
        }
    }
    assert_no_mismatches(mismatches);
}

#[test]
fn should_keep_the_operator_report_and_reject_a_typed_numeric_condition() {
    let body = "if (c.v + c.w) { return; }";
    let source = program(
        &format!("struct Mixed {{ v: u32; w: i32; }}\nfunc probe<T>(c: T): void {{ {body} }}"),
        "probe<Mixed>(Mixed { v: 1, w: 2 });",
    );
    let reports = [
        "E10200: cannot convert 'u32' to 'i32' implicitly",
        CONDITION_ERROR,
    ];
    assert_no_mismatches([rejection_reports_mismatch(
        "mixed-sign-condition",
        &source,
        &[],
        (&reports, true),
        body,
        MEMBER_SUM,
    )]);
}

#[test]
fn should_keep_untyped_arithmetic_failures_without_a_dependent_condition_error() {
    let cases = [
        (
            "bool-member",
            "struct Flag { v: bool; }",
            "probe<Flag>(Flag { v: true });",
            "E10222: operator '+' is not defined for 'bool'",
        ),
        (
            "missing-member",
            "struct Other { w: i32; }",
            "probe<Other>(Other { w: 1 });",
            "E10212: 'v' is not a member of 'Other'",
        ),
    ];
    assert_no_mismatches(cases.into_iter().map(|(tag, declarations, main, error)| {
        let source = program(
            &format!("{declarations}\nfunc probe<T>(c: T): void {{ if (c.v + 1) {{ return; }} }}"),
            main,
        );
        rejection_mismatch(tag, &source, &[], error, "if (c.v + 1)", "c.v + 1")
    }));
}

#[test]
fn should_judge_a_generic_arithmetic_condition_inside_an_unsafe_expression() {
    let body = "if (unsafe (c.v + c.w)) { return; }";
    let source = program(
        &format!("{INTEGER_PAIR}\nfunc probe<T>(c: T): void {{ {body} }}"),
        "probe<Integers>(Integers { v: 1, w: 2 });",
    );
    assert_no_mismatches([rejection_mismatch(
        "unsafe-wrapped-condition",
        &source,
        &[],
        CONDITION_ERROR,
        body,
        "unsafe (c.v + c.w)",
    )]);
}

#[test]
fn should_accept_a_generic_comparison_as_a_condition() {
    let source = program(
        r#"import { println } from std.io;
struct Integers { v: i32; w: i32; }
func probe<T>(c: T): bool {
    if (c.v < c.w) { return true; }
    return false;
}"#,
        r#"let less = probe<Integers>(Integers { v: 1, w: 2 });
    let greater = probe<Integers>(Integers { v: 3, w: 2 });
    println($"{less} {greater}");"#,
    );
    assert_run("generic-comparison-condition", &source, "true false\n", None);
}

/// The pointer always points at the first of two live elements. Distinct
/// callbacks distinguish a call on the offset element from one on the base.
const RAW_ACTIONS: &str = r#"import { println } from std.io;
struct Action { assert: func(): i32; }
struct Holder { v: raw Action; }
func first(): i32 { return 3; }
func second(): i32 { return 7; }"#;
const RAW_ACTION_SETUP: &str = r#"let actions: Action[2] = [
        Action { assert: first }, Action { assert: second }
    ];
    let base: raw Action = unsafe &actions[0];"#;

#[test]
fn should_call_a_resolved_field_on_a_raw_sum_with_a_generic_offset() {
    let source = program(
        &format!("{RAW_ACTIONS}\nfunc probe<T>(p: raw Action, offset: T): i32 {{\n\
                  unsafe {{ return (p + offset).assert(); }}\n}}"),
        &format!("{RAW_ACTION_SETUP}\n    let n = probe<i32>(base, 1);\n    println($\"{{n}}\");"),
    );
    assert_run("resolved-raw-sum-field", &source, "7\n", None);
}

#[test]
fn should_keep_rejecting_an_assert_field_found_only_at_a_raw_member_instance() {
    let call = "(c.v + 1).assert()";
    let source = program(
        &format!("{RAW_ACTIONS}\nfunc probe<T>(c: T): void {{ unsafe {{ {call}; }} }}"),
        &format!("{RAW_ACTION_SETUP}\n    probe<Holder>(Holder {{ v: base }});"),
    );
    assert_no_mismatches([rejection_mismatch(
        "deferred-raw-member-assert",
        &source,
        &[],
        CONDITION_ERROR,
        call,
        "(c.v + 1)",
    )]);
}

#[test]
fn should_call_the_assert_field_on_the_concrete_raw_member_twin() {
    let source = program(
        &format!("{RAW_ACTIONS}\nfunc probe(c: Holder): i32 {{\n\
                  unsafe {{ return (c.v + 1).assert(); }}\n}}"),
        &format!("{RAW_ACTION_SETUP}\n    let n = probe(Holder {{ v: base }});\n    println($\"{{n}}\");"),
    );
    assert_run("concrete-raw-member-assert", &source, "7\n", None);
}

/// An arithmetic switch scrutinee is checked as a switch operand, which
/// accepts integers and rejects floats at the expression, before its labels.
fn member_sum_switch(pair: &str, main: &str) -> String {
    program(
        &format!(
            r#"import {{ println }} from std.io;
{pair}
func probe<T>(c: T): i32 {{
    switch (c.v + c.w) {{
        case 3: return 7;
        default: return 0;
    }}
    return 9;
}}"#
        ),
        main,
    )
}

#[test]
fn should_keep_the_switch_rejection_at_a_generic_float_sum() {
    let source = member_sum_switch(FLOAT_PAIR, "probe<Floats>(Floats { v: 1.0, w: 2.0 });");
    assert_no_mismatches([rejection_mismatch(
        "switch-float-sum",
        &source,
        &[],
        "E10222: operator 'switch' is not defined for 'f64'",
        "switch (c.v + c.w)",
        MEMBER_SUM,
    )]);
}

#[test]
fn should_keep_switching_on_a_generic_integer_sum() {
    let source = member_sum_switch(
        INTEGER_PAIR,
        r#"let result = probe<Integers>(Integers { v: 1, w: 2 });
    println($"{result}");"#,
    );
    assert_run("switch-integer-sum", &source, "7\n", None);
}
