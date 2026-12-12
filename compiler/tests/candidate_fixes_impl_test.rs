//! Implementation tests for the defects fixed for the 1.5.0 release
//! candidate.
//!
//! These pin the edges of the fixes: the range ends a `case` label converts
//! at, the nested negations the per-instance audit folds, and the audit's
//! convention that one generic site reports once, at its first offending
//! instance, however many instances offend.
//!
//! Every compiler run is bounded by a CPU-time limit, and an accepted
//! program is compiled once with the strict host C flags.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The CPU-time limit, in seconds, of one compiler or C compiler run.
const CPU_SECONDS: &str = "60";

/// The strict host flags every accepted program is compiled with.
const STRICT_FLAGS: &[&str] = &["-std=c99", "-O0", "-Wall", "-Wextra", "-Werror", "-c"];

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "clc-candidate-impl-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Runs `program` with `args` under the CPU-time limit and returns its exit
/// code and standard error.
fn run_limited(program: &Path, args: &[&str]) -> (Option<i32>, String) {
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
    (output.status.code(), String::from_utf8_lossy(&output.stderr).into_owned())
}

/// Compiles the host module `source`; returns the scratch directory, the
/// compiler's exit code and standard error, and the C output path.
fn compile(tag: &str, source: &str) -> (ScratchDir, Option<i32>, String, PathBuf) {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path.join("main.clo");
    std::fs::write(&source_path, source).expect("write the source");
    let c_path = scratch.path.join("out.c");
    let (code, stderr) = run_limited(
        Path::new(env!("CARGO_BIN_EXE_clc")),
        &["--profile", "host", "-o", &c_path.display().to_string(), &source_path.display().to_string()],
    );
    (scratch, code, stderr, c_path)
}

/// Asserts the compiler accepts `source` and the strict C build passes.
fn accept_and_build(tag: &str, source: &str) {
    let (scratch, code, stderr, c_path) = compile(tag, source);
    assert_eq!(code, Some(0), "{tag}: rejected:\n{stderr}");
    let object = scratch.path.join("out.o");
    let mut args: Vec<String> = STRICT_FLAGS.iter().map(|flag| (*flag).to_owned()).collect();
    args.extend(["-o".to_owned(), object.display().to_string(), c_path.display().to_string()]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (cc, cc_stderr) = run_limited(Path::new("cc"), &args);
    assert_eq!(cc, Some(0), "{tag}: the strict C build failed:\n{cc_stderr}");
}

/// The `error` lines the compiler reports for `source`, each with the
/// `line:column` of its location; the case fails when it accepts.
fn errors(tag: &str, source: &str) -> Vec<(String, String)> {
    let (_scratch, code, stderr, _c_path) = compile(tag, source);
    assert_eq!(code, Some(1), "{tag}: expected a rejection:\n{stderr}");
    let lines: Vec<&str> = stderr.lines().collect();
    let mut reports = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if let Some(error) = line.strip_prefix("error ") {
            let location = lines
                .get(index + 1)
                .and_then(|next| next.trim_start().strip_prefix("--> "))
                .and_then(|path| path.rsplit_once("main.clo:"))
                .map(|(_, at)| at.to_owned())
                .unwrap_or_default();
            reports.push((error.to_owned(), location));
        }
    }
    reports
}

/// The `line:column` of the first `needle` after the first `context`.
fn at(source: &str, context: &str, needle: &str) -> String {
    let start = source.find(context).expect("the context occurs");
    let offset = start + source[start..].find(needle).expect("the needle occurs");
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1) + 1;
    format!("{line}:{column}")
}

/// A function switching on a scrutinee of `scrutinee` with the labels
/// `labels`, each returning its position, and a `main` calling it.
fn switch_program(scrutinee: &str, labels: &[&str]) -> String {
    let mut cases = String::new();
    for (index, label) in labels.iter().enumerate() {
        cases.push_str(&format!("        case {label}: return {index};\n"));
    }
    format!(
        "module m;\nfunc f(n: {scrutinee}): i32 {{\n    switch (n) {{\n{cases}        default: return 9;\n    }}\n    return 9;\n}}\nfunc main(): i32 {{ return f(0); }}\n"
    )
}

#[test]
fn a_label_at_either_end_of_its_scrutinee_range_is_accepted() {
    accept_and_build("label-i8-ends", &switch_program("i8", &["-128", "127"]));
    accept_and_build("label-u32-max", &switch_program("u32", &["4294967295", "0"]));
    accept_and_build("label-u32-hex", &switch_program("u32", &["0xFFFFFFFF", "1"]));
}

#[test]
fn a_label_one_past_either_end_of_its_scrutinee_range_does_not_fit() {
    for (scrutinee, label) in [("i8", "128"), ("i8", "-129"), ("u32", "-1"), ("u8", "256")] {
        let source = switch_program(scrutinee, &[label]);
        let reports = errors("label-past-end", &source);
        assert_eq!(reports.len(), 1, "{scrutinee} {label}: {reports:?}");
        assert!(
            reports[0].0.starts_with(&format!("E10202: literal does not fit '{scrutinee}'")),
            "{scrutinee} {label}: {reports:?}"
        );
        assert_eq!(reports[0].1, at(&source, "case", label), "{scrutinee} {label}");
    }
}

#[test]
fn a_constant_label_that_narrows_reports_and_is_not_compared() {
    // `K` does not convert to `i8`, so it reports and stays out of the
    // duplicate set: the later `case 1:` is no duplicate of anything.
    let source = "\
module m;
const K: i16 = 1;
func f(n: i8): i32 {
    switch (n) {
        case K: return 1;
        case 1: return 2;
        default: return 0;
    }
    return 9;
}
func main(): i32 { return f(1); }
";
    let reports = errors("label-narrow", source);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].0.starts_with("E10200: cannot convert 'i16' to 'i8' implicitly"), "{reports:?}");
}

#[test]
fn a_widened_constant_label_is_compared_by_its_converted_value() {
    let source = "\
module m;
const K: u8 = 1;
func f(n: u16): i32 {
    switch (n) {
        case 1: return 1;
        case K: return 2;
        default: return 0;
    }
    return 9;
}
func main(): i32 { return f(1); }
";
    let reports = errors("label-widened-duplicate", source);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].0.starts_with("E10229: duplicate case value 1"), "{reports:?}");
    assert_eq!(reports[0].1, at(source, "case K", "K"));
}

#[test]
fn nested_negations_report_where_the_concrete_float_operand_does() {
    for minus in ["- -", "- - -"] {
        let generic = format!(
            "module m;\nfunc t<T>(x: T): bool {{ return x == {minus}0xFFFFFFFF; }}\nfunc main(): i32 {{\n    if (t(-1.0)) {{ return 1; }}\n    return 0;\n}}\n"
        );
        let concrete = format!(
            "module m;\nfunc t(x: f64): bool {{ return x == {minus}0xFFFFFFFF; }}\nfunc main(): i32 {{\n    if (t(-1.0)) {{ return 1; }}\n    return 0;\n}}\n"
        );
        let generic_reports = errors("nested-generic", &generic);
        let concrete_reports = errors("nested-concrete", &concrete);
        assert_eq!(generic_reports.len(), 1, "{minus}: {generic_reports:?}");
        assert!(generic_reports[0].0.starts_with("E10202: literal does not fit 'i32'"), "{minus}: {generic_reports:?}");
        // The concrete line has as many characters before the literal as the
        // generic one, less the `<T>` and the `T` that `f64` replaces.
        let generic_column: usize = generic_reports[0].1.rsplit(':').next().unwrap().parse().unwrap();
        let concrete_column: usize = concrete_reports[0].1.rsplit(':').next().unwrap().parse().unwrap();
        assert_eq!(generic_reports[0].0, concrete_reports[0].0, "{minus}");
        assert_eq!(generic_column, concrete_column + "<T>".len() + "T".len() - "f64".len(), "{minus}");
    }
}

#[test]
fn a_doubly_negated_literal_at_an_integer_instance_is_accepted_as_its_concrete_twin() {
    let generic = "\
module m;
func t<T>(x: T): bool { return x == - -0xFFFFFFFF; }
func main(): i32 {
    let v: u32 = 1;
    if (t(v)) { return 1; }
    return 0;
}
";
    let concrete = "\
module m;
func t(x: u32): bool { return x == - -0xFFFFFFFF; }
func main(): i32 {
    let v: u32 = 1;
    if (t(v)) { return 1; }
    return 0;
}
";
    let (_a, generic_code, generic_stderr, _) = compile("nested-integer-generic", generic);
    let (_b, concrete_code, concrete_stderr, _) = compile("nested-integer-concrete", concrete);
    assert_eq!(generic_code, concrete_code, "generic:\n{generic_stderr}\nconcrete:\n{concrete_stderr}");
}

#[test]
fn a_generic_label_reports_once_at_its_first_offending_instance() {
    let source = "\
module m;
func sw<T>(x: T): i32 {
    switch (x) {
        case 1: return 1;
        case 257: return 2;
        default: return 0;
    }
    return 9;
}
func main(): i32 {
    let a: u8 = 1;
    let b: i8 = 1;
    return sw(a) + sw(b);
}
";
    let reports = errors("label-once", source);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].0.starts_with("E10202: literal does not fit 'u8'"), "{reports:?}");
    assert_eq!(reports[0].1, at(source, "case 257", "257"));
}

#[test]
fn a_generic_ordering_reports_once_across_two_offending_instances() {
    let source = "\
module m;
func lt<T, U, V>(x: T, y: U, z: V): bool { return (x + y) < z; }
func main(): i32 {
    let a: u32 = 1;
    let c: i32 = 4;
    let d: u16 = 2;
    let e: i8 = 3;
    if (lt(a, a, c) || lt(d, d, e)) { return 1; }
    return 0;
}
";
    let reports = errors("ordering-once", source);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].0.starts_with("E10200: cannot convert 'u32' to 'i32' implicitly"), "{reports:?}");
    assert_eq!(reports[0].1, at(source, "return (x", "(x + y)"));
}

#[test]
fn a_generic_ordering_of_a_nested_sum_is_judged_by_the_computed_type() {
    // `(x + y) + w` computes `u32` at this instance, which does not unify
    // with `i32`, exactly as the concrete `((a + b) + a) < c`.
    let source = "\
module m;
func lt<T, U, W, V>(x: T, y: U, w: W, z: V): bool { return ((x + y) + w) < z; }
func main(): i32 {
    let a: u32 = 1;
    let c: i32 = 4;
    if (lt(a, a, a, c)) { return 1; }
    return 0;
}
";
    let reports = errors("ordering-nested", source);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].0.starts_with("E10200: cannot convert 'u32' to 'i32' implicitly"), "{reports:?}");
}

#[test]
fn a_generic_ordering_whose_sum_does_not_unify_reports_only_the_sum() {
    // The sum itself reports at the instance; the ordering adds nothing.
    let source = "\
module m;
func lt<T, U, V>(x: T, y: U, z: V): bool { return (x + y) < z; }
func main(): i32 {
    let a: u32 = 1;
    let b: i32 = 2;
    let c: u32 = 4;
    if (lt(a, b, c)) { return 1; }
    return 0;
}
";
    let reports = errors("ordering-sum-rejected", source);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].0.starts_with("E10200: cannot convert 'u32' to 'i32' implicitly"), "{reports:?}");
    assert_eq!(reports[0].1, at(source, "return (x", "x + y"));
}

/// Asserts that the generic `source` reports exactly one `expected` error at
/// the first `needle` after `context`.
fn reject_once(tag: &str, source: &str, expected: &str, context: &str, needle: &str) {
    let reports = errors(tag, source);
    assert_eq!(reports.len(), 1, "{tag}: {reports:?}");
    assert!(reports[0].0.starts_with(expected), "{tag}: {reports:?}");
    assert_eq!(reports[0].1, at(source, context, needle), "{tag}");
}

#[test]
fn generic_arithmetic_over_a_mixed_sum_is_judged_by_the_computed_type() {
    let source = "\
module m;
func f<T, U, V>(x: T, y: U, z: V): V { return (x + y) / z; }
func main(): i32 {
    let a: u32 = 3;
    let b: u32 = 0;
    let c: i32 = -1;
    let r = f(a, b, c);
    return r;
}
";
    reject_once("arithmetic-mixed-sum", source, "E10200: cannot convert 'u32' to 'i32' implicitly", "return (x", "(x + y)");
}

#[test]
fn a_float_sum_times_an_integer_reports_before_its_ordering() {
    let source = "\
module m;
func f<T, U, V>(x: T, y: U, z: V): bool { return (x + y) * z > 0; }
func main(): i32 {
    if (f(1.5, 2.5, 3)) { return 1; }
    return 0;
}
";
    reject_once("float-sum-product", source, "E10200: cannot convert 'f64' to 'i32' implicitly", "return (x", "(x + y)");
}

#[test]
fn a_complement_of_a_float_sum_reports_the_operator() {
    let source = "\
module m;
func f<T>(x: T, y: T): T { return ~(x + y); }
func main(): i32 {
    let r = f(1.5, 2.5);
    if (r > 0.0) { return 1; }
    return 0;
}
";
    reject_once("complement-float-sum", source, "E10222: operator '~' is not defined for 'f64'", "~(", "(x + y)");
}

#[test]
fn a_literal_beside_a_mixed_sum_is_judged_against_the_type_the_instance_emits() {
    // The instance emits `x + y` in the right operand's type, so a literal
    // that does not fit that type stays rejected even where the concrete sum
    // is wider: accepting it would compare a narrowed value.
    let source = "\
module m;
func f<T, U>(x: T, y: U): bool { return (x + y) == 300; }
func main(): i32 {
    let a: u16 = 1;
    let b: u8 = 2;
    if (f(a, b)) { return 1; }
    return 0;
}
";
    reject_once("literal-mixed-sum", source, "E10202: literal does not fit 'u8'", "==", "300");
}

#[test]
fn a_generic_ordering_of_pointer_arithmetic_reports_the_pointer_as_its_twin() {
    // `x + y` is a `raw u8` at this instance, which `<` does not take, so the
    // report is the concrete `E10222` at the sum, not a pass or a report at
    // the other operand.
    let source = "\
module m;
func f<T, U, V>(x: T, y: U, z: V): i32 { unsafe { let r = (x + y) < z; } return 0; }
func main(): i32 {
    let a: raw u8 = raw u8(4096);
    let b: usize = 2;
    let c: raw u16 = raw u16(4096);
    return f(a, b, c);
}
";
    reject_once("ordering-pointer-sum", source, "E10222: operator '<' is not defined for 'raw u8'", "let r", "(x + y)");
}

#[test]
fn a_module_global_named_like_a_module_keeps_its_field_path() {
    // `lib` is a global of this module, so `lib.Color.blue` reads its fields
    // even while a module `lib` exports an enum `Color`.
    let scratch = ScratchDir::new("global-named-module");
    let main = "\
module m;
import { println } from std.io;
struct In { blue: i32; }
struct S { Color: In; }
let lib: S = S { Color: In { blue: 9 } };
func main(): i32 {
    println($\"{lib.Color.blue}\");
    return 0;
}
";
    let main_path = scratch.path.join("main.clo");
    let lib_path = scratch.path.join("lib.clo");
    std::fs::write(&main_path, main).expect("write main");
    std::fs::write(&lib_path, "module lib;\nexport enum Color: u8 { red, green }\n").expect("write lib");
    let c_path = scratch.path.join("out.c");
    let (code, stderr) = run_limited(
        Path::new(env!("CARGO_BIN_EXE_clc")),
        &[
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &main_path.display().to_string(),
            &lib_path.display().to_string(),
        ],
    );
    assert_eq!(code, Some(0), "the field path was rejected:\n{stderr}");
}

#[test]
fn a_negated_hex_literal_before_a_float_member_keeps_its_bit_pattern_fit() {
    // Written before the member read, the literal is judged as the concrete
    // `-0xFFFFFFFF > w.v` judges it: the pair reports `E10200`.
    let source = "\
module m;
struct C { v: f64; }
func f<U>(c: U): bool { return -0xFFFFFFFF > c.v; }
func main(): i32 {
    if (f(C { v: 2.5 })) { return 1; }
    return 0;
}
";
    reject_once("literal-before-member", source, "E10200: cannot convert 'i32' to 'f64' implicitly", "return -", "-0x");
}

/// A program whose `main` steps the pointer `p` into `[10, 20, 30]` with
/// `body` and returns the element `p` then points at.
fn pointer_step_program(body: &str) -> String {
    format!(
        "module m;\nfunc main(): i32 {{\n    let a: i32[3] = [10, 20, 30];\n    let p: raw i32 = unsafe raw i32(&a[0]);\n    let n: i32 = 1;\n{body}\n    return unsafe p[0];\n}}\n"
    )
}

/// The exit code and standard error of compiling `source`.
fn compile_code(tag: &str, source: &str) -> (Option<i32>, String) {
    let (_scratch, code, stderr, _c_path) = compile(tag, source);
    (code, stderr)
}

#[test]
fn a_compound_pointer_step_is_gated_exactly_as_its_plain_twin() {
    // Each pair spells one step as a compound and as the plain assignment;
    // both must be accepted or both rejected, wherever `unsafe` sits.
    let pairs = [
        ("    unsafe { p -= n; p += 2; }", "    unsafe { p = p - n; p = p + 2; }"),
        ("    unsafe { unsafe { p += n; } }", "    unsafe { unsafe { p = p + n; } }"),
        ("    unsafe { if (n > 0) { p += n; } }", "    unsafe { if (n > 0) { p = p + n; } }"),
        ("    p += n;", "    p = p + n;"),
        (
            "    unsafe { ([borrow p, n] () => { p += n; })(); }",
            "    unsafe { ([borrow p, n] () => { p = p + n; })(); }",
        ),
    ];
    for (compound, plain) in pairs {
        let (compound_code, compound_stderr) = compile_code("compound", &pointer_step_program(compound));
        let (plain_code, plain_stderr) = compile_code("plain", &pointer_step_program(plain));
        assert_eq!(
            compound_code, plain_code,
            "`{compound}` and `{plain}` disagree:\ncompound:\n{compound_stderr}\nplain:\n{plain_stderr}"
        );
    }
}

#[test]
fn a_pointer_step_down_and_an_integer_plus_pointer_are_accepted_inside_unsafe() {
    accept_and_build("step-down", &pointer_step_program("    unsafe { p += 2; p -= n; }"));
    accept_and_build("integer-plus-pointer", &pointer_step_program("    unsafe { p = n + p; }"));
    accept_and_build("lambda-step", &pointer_step_program("    unsafe { ([borrow p, n] () => { p += n; })(); }"));
}

#[test]
fn a_compound_step_outside_unsafe_still_reports_at_the_target() {
    let source = pointer_step_program("    p -= n;");
    let reports = errors("step-outside", &source);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].0.starts_with("E10602: pointer arithmetic requires 'unsafe'"), "{reports:?}");
    assert_eq!(reports[0].1, at(&source, "p -= n", "p"));
}

#[test]
fn a_compound_pointer_step_by_null_reports_as_its_plain_twin() {
    // `p += null` is `p = p + null`: the null shape takes no arithmetic, so
    // both spellings report `E10012` at the value, inside `unsafe` too.
    for (compound, plain) in [
        ("    unsafe { p += null; }", "    unsafe { p = p + null; }"),
        ("    unsafe { p -= null; }", "    unsafe { p = p - null; }"),
        ("    let z = null;\n    unsafe { p += z; }", "    let z = null;\n    unsafe { p = p + z; }"),
    ] {
        for source in [pointer_step_program(compound), pointer_step_program(plain)] {
            let reports = errors("step-by-null", &source);
            assert_eq!(reports.len(), 1, "{source}: {reports:?}");
            assert!(reports[0].0.starts_with("E10012: 'null' is not allowed here"), "{source}: {reports:?}");
        }
    }
}

/// The committed list of header macros of both kinds.
const C_MACROS: &str = include_str!("../cbackend/src/codegen/c_macros.txt");

/// The profiles a macro list line may name, in their canonical order.
const PROFILES: [&str; 4] = ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"];

#[test]
fn every_macro_list_line_names_known_profiles_in_canonical_order() {
    for line in C_MACROS.lines() {
        let (name, profiles) = line.split_once('\t').unwrap_or_else(|| panic!("`{line}` has no tab"));
        assert!(
            !name.is_empty() && name.bytes().all(|byte| byte == b'_' || byte.is_ascii_alphanumeric()),
            "`{name}` is not an identifier"
        );
        // A profile only the rc24 toolchain's legs define carries `:rc24`;
        // only the two Amiga profiles have such legs.
        let listed: Vec<&str> = profiles
            .split(' ')
            .map(|token| match token.strip_suffix(":rc24") {
                Some(profile) => {
                    assert!(profile.starts_with("hosted-amiga"), "`{line}`: {profile} has no rc24 legs");
                    profile
                }
                None => token,
            })
            .collect();
        assert!(!listed.is_empty() && listed.iter().all(|profile| PROFILES.contains(profile)), "{line}");
        let canonical: Vec<&str> = PROFILES.iter().copied().filter(|profile| listed.contains(profile)).collect();
        assert_eq!(listed, canonical, "`{line}`: profiles must appear once each, in canonical order");
    }
}

#[test]
fn no_standard_library_ffi_binding_is_a_listed_header_macro() {
    // The checker leaves the embedded modules' own `ffi` blocks alone, so
    // none of them may bind a name a profile's headers define as a macro.
    let listed: std::collections::BTreeSet<&str> =
        C_MACROS.lines().filter_map(|line| line.split_once('\t')).map(|(name, _)| name).collect();
    let stdlib = Path::new(env!("CARGO_MANIFEST_DIR")).join("../stdlib");
    let mut checked = 0;
    for entry in std::fs::read_dir(&stdlib).expect("read the standard library") {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_none_or(|extension| extension != "clo") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read a module");
        let mut in_ffi = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("ffi ") && trimmed.ends_with('{') {
                in_ffi = true;
            } else if in_ffi && trimmed == "}" {
                in_ffi = false;
            } else if in_ffi {
                if let Some(rest) = trimmed.strip_prefix("func ") {
                    let name = rest.split('(').next().unwrap_or_default().trim();
                    checked += 1;
                    assert!(!listed.contains(name), "{}: ffi `{name}` is a listed header macro", path.display());
                }
            }
        }
    }
    assert!(checked > 20, "only {checked} standard-library ffi functions were found; the scan is broken");
}

/// The body of the C function whose definition line starts with `signature`
/// in the runtime shim `file`, up to its closing brace at column zero.
fn shim_function(file: &str, signature: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime").join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
    let start = text
        .lines()
        .position(|line| line.starts_with(signature))
        .unwrap_or_else(|| panic!("{file}: no definition starts with `{signature}`"));
    let lines: Vec<&str> = text.lines().skip(start).collect();
    let end = lines.iter().position(|line| *line == "}").expect("a closing brace");
    lines[..=end].join("\n")
}

#[test]
fn both_hosted_shims_read_with_the_error_contract() {
    // No gate can produce a read error on a hosted-Amiga program (`vamos`
    // models no media errors, and opening a directory fails first), so the
    // shim's `Read` is pinned in source: an
    // empty request reads nothing, a stream that already failed returns `-1`
    // before reading again, and a read that moved no bytes with the stream's
    // error indicator set returns `-1`.
    for (file, signature, stream) in [
        ("shim_host.c", "int Read(void *file, void *buf, int len)", "(ClFile)file"),
        ("shim_hosted_amiga.c", "LONG Read(BPTR file, APTR buffer, LONG length)", "(FILE *)(intptr_t)file"),
    ] {
        let body = shim_function(file, signature);
        let compact: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(compact.contains("<= 0) { return 0; }"), "{file}: an empty request must return 0:\n{body}");
        let failed_before = format!("if (ferror({stream})) {{ return -1; }} got = fread(");
        assert!(
            compact.contains(&failed_before),
            "{file}: a stream that already failed must return -1 before reading again:\n{body}"
        );
        assert!(
            compact.contains(&format!("if (got == 0 && ferror({stream})) {{ return -1; }}")),
            "{file}: a failed read that moved no bytes must return -1:\n{body}"
        );
    }
    let freestanding = shim_function("shim_freestanding.c", "int Read(void *file, void *buffer, int count)");
    assert!(!freestanding.contains("fread"), "freestanding has no files:\n{freestanding}");
}

/// A repository file's text, by its path from the repository root.
fn repository_file(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

/// The harnesses and scripts that run vbcc's `vc`.
const VBCC_INVOKERS: [&str; 6] = [
    "compiler/tests/c_name_integrity_spec_test.rs",
    "compiler/tests/evaluation_order_and_temporaries_spec_test.rs",
    "docker/scripts/corpus-amiga.sh",
    "docker/scripts/bench-shape.sh",
    "docker/scripts/smoke-test.sh",
    "tools/assessment/emit-all.sh",
];

#[test]
fn every_vbcc_invoker_names_the_configuration_and_keeps_no_retry() {
    for invoker in VBCC_INVOKERS {
        let text = repository_file(invoker);
        assert!(text.contains("/opt/amiga/bin/aos68k"), "{invoker} must pass the explicit vbcc configuration");
        for line in text.lines().filter(|line| line.contains("No config file!")) {
            let comment = line.trim_start().starts_with("//") || line.trim_start().starts_with('#');
            assert!(comment, "{invoker} still acts on `No config file!`: {line}");
        }
    }
    let template = repository_file("tools/assessment/template/03-01-method-and-evidence.md");
    assert!(!template.contains("retried once"), "the assessment template still documents the vbcc retry");
}

#[test]
fn the_documented_vbcc_line_stays_as_the_frozen_specification_has_it() {
    // The user-facing compile matrix keeps `vc +aos68k`; only the harnesses
    // name the configuration file.
    let row = "`vc +aos68k -c99 -O2 -cpu=68000 -I/opt/amiga/m68k-amigaos/ndk-include -o demo demo.c -lamiga -lmieee`";
    assert!(repository_file("spec/17-codegen.md").contains(row));
    assert!(repository_file("compiler/tests/clorraine_driver_spec_test.rs").contains(row));
}

#[test]
fn the_gui_example_passes_string_literals_directly() {
    let gui = repository_file("examples/amiga/gui.clo");
    assert!(
        !gui.contains("toCString(stringOf(\""),
        "examples/amiga/gui.clo still builds a String only to pass a literal"
    );
    assert!(gui.contains("stringOf("), "the intentional String uses stay");
}
