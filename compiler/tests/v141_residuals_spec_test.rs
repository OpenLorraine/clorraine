//! Specification tests for the residual defects fixed in the 1.4.1 patch
//! release, after the first batch.
//!
//! Each group below holds the cases of one reported defect. Its oracle is the
//! defect's expected behavior together with the frozen specification: an
//! accepted program must build under the strict C flags and, where it runs,
//! print what the source says; a rejected program must report the named
//! diagnostic at the named site.
//!
//! Every case runs the built `clc` as a child process under a CPU-time limit,
//! and the C compiler and the built program run under a limit too: a crash or
//! a hang is never an acceptable answer.
//!
//! An accepted program is always compiled once with the strict flags
//! (`-std=c99 -O0 -Wall -Wextra -Werror -c`), so a defect that shows only as a
//! C warning stays visible in every mode. A case that runs its program then
//! links it with the strict flags and runs it. When `RDC_ASAN` or `RDC_UBSAN`
//! is set, as `make asan` and `make ubsan` set them, the program is linked with
//! the active sanitizers instead, and that build is the one that runs.

// The fixtures below serve every group of cases; while a group is still being
// written, some of them have no caller yet.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How much CPU time one compiler run may use before the case fails as a
/// hang.
const COMPILER_TIMEOUT: Duration = Duration::from_secs(10);

/// How much CPU time one C compiler run may use before the case fails as a
/// hang.
const CC_TIMEOUT: Duration = Duration::from_secs(60);

/// How much CPU time one built program may use before the case fails as a
/// hang.
const RUN_TIMEOUT: Duration = Duration::from_secs(30);

/// The strict host flags every accepted program is compiled with.
const STRICT_FLAGS: &[&str] = &["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror"];

// ---------------------------------------------------------------------------
// Scratch space and bounded processes.
// ---------------------------------------------------------------------------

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
            "clc-v141r-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }

    /// Path of the scratch directory.
    fn path(&self) -> &Path {
        &self.path
    }

    /// Writes `text` to `name` inside the directory and returns its path.
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path.join(name);
        std::fs::write(&path, text)
            .unwrap_or_else(|err| panic!("cannot write {}: {err}", path.display()));
        path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The result of one bounded child process.
struct Run {
    /// How the process ended.
    status: ExitStatus,
    /// Everything the process wrote to standard output.
    stdout: String,
    /// Everything the process wrote to standard error.
    stderr: String,
}

impl Run {
    /// Each error line paired with the location line that follows it.
    ///
    /// The location is the `--> file:line:column` text with the arrow
    /// removed; an error without one pairs with an empty string.
    fn error_sites(&self) -> Vec<(String, String)> {
        let lines: Vec<&str> = self.stderr.lines().collect();
        let mut sites = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if !line.starts_with("error ") {
                continue;
            }
            let location = lines
                .get(index + 1)
                .and_then(|next| next.trim_start().strip_prefix("--> "))
                .unwrap_or_default();
            sites.push(((*line).to_owned(), location.to_owned()));
        }
        sites
    }
}

/// How many times its CPU-time limit a process may take on the wall clock
/// before the case fails as a process that blocks without computing.
const WALL_FACTOR: u32 = 12;

/// The signal the kernel sends a process that passes its CPU-time limit.
const SIGXCPU: i32 = 24;

/// Runs `program` with `args` under `limit` in a fresh capture directory, so
/// a large output stream cannot block the child.
///
/// The limit is CPU time, enforced by the kernel through the shell's
/// `ulimit -S -t`, so the work a run does is bounded the same way on a quiet
/// host and on one loaded by other jobs; the wall clock only catches a
/// process that blocks, at `WALL_FACTOR` times the limit. The case fails when
/// the process passes either bound or ends by a signal.
fn run_bounded(tag: &str, program: &Path, args: &[String], env: &[(&str, &str)], limit: Duration) -> Run {
    let scratch = ScratchDir::new(&format!("{tag}-io"));
    let stdout_path = scratch.path().join("stdout");
    let stderr_path = scratch.path().join("stderr");
    let stdout = std::fs::File::create(&stdout_path).expect("create the stdout capture");
    let stderr = std::fs::File::create(&stderr_path).expect("create the stderr capture");
    let started = Instant::now();
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg("ulimit -S -t \"$1\" && shift && exec \"$@\"")
        .arg("sh")
        .arg(limit.as_secs().max(1).to_string())
        .arg(program);
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .unwrap_or_else(|err| panic!("{tag}: cannot spawn {}: {err}", program.display()));
    let wall = limit * WALL_FACTOR;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < wall => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{tag}: {} did not finish within {wall:?} of wall time", program.display());
            }
            Err(err) => panic!("{tag}: cannot wait for {}: {err}", program.display()),
        }
    };
    {
        use std::os::unix::process::ExitStatusExt;
        assert!(
            status.signal() != Some(SIGXCPU),
            "{tag}: {} did not finish within {limit:?} of CPU time",
            program.display()
        );
    }
    let run = Run {
        status,
        stdout: String::from_utf8_lossy(&std::fs::read(&stdout_path).unwrap_or_default()).into_owned(),
        stderr: String::from_utf8_lossy(&std::fs::read(&stderr_path).unwrap_or_default()).into_owned(),
    };
    assert!(
        run.status.code().is_some(),
        "{tag}: {} ended by a signal ({:?}); stderr tail:\n{}",
        program.display(),
        run.status,
        tail(&run.stderr)
    );
    run
}

/// The last lines of a long output, for failure messages.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(20);
    lines[start..].join("\n")
}

/// Converts string slices to the owned argument vector the runners take.
fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

// ---------------------------------------------------------------------------
// Compiling, building, and running.
// ---------------------------------------------------------------------------

/// Compiles `source` for the host profile under `limit`; returns the scratch
/// directory, the compiler run, and the path the emitted C would have.
fn compile_within(tag: &str, source: &str, limit: Duration) -> (ScratchDir, Run, PathBuf) {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.write("main.clo", source);
    let c_path = scratch.path().join("out.c");
    let command = args(&[
        "--profile",
        "host",
        "-o",
        &c_path.display().to_string(),
        &source_path.display().to_string(),
    ]);
    let run = run_bounded(tag, Path::new(env!("CARGO_BIN_EXE_clc")), &command, &[], limit);
    (scratch, run, c_path)
}

/// Compiles `source` under the ordinary compiler bound and asserts the front
/// end accepted it; returns the scratch directory and the emitted C path.
fn accept(tag: &str, source: &str) -> (ScratchDir, PathBuf) {
    let (scratch, run, c_path) = compile_within(tag, source, COMPILER_TIMEOUT);
    assert_accepted(tag, &run);
    (scratch, c_path)
}

/// Asserts the front end accepted a run, with the stderr tail on failure.
fn assert_accepted(tag: &str, run: &Run) {
    assert_eq!(
        run.status.code(),
        Some(0),
        "{tag}: the front end rejected the program; stderr tail:\n{}",
        tail(&run.stderr)
    );
}

/// Compiles `source` and returns every reported error with its location; the
/// case fails when the compiler accepts the program.
fn reject(tag: &str, source: &str) -> Vec<(String, String)> {
    let (_scratch, run, _c_path) = compile_within(tag, source, COMPILER_TIMEOUT);
    assert_ne!(
        run.status.code(),
        Some(0),
        "{tag}: the front end accepted a program it must reject"
    );
    let sites = run.error_sites();
    assert!(!sites.is_empty(), "{tag}: rejected without an error line; stderr:\n{}", run.stderr);
    sites
}

/// The sanitizer flags `make asan` and `make ubsan` ask for, empty when
/// neither is active.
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

/// Runs the host C compiler with `flags` on the emitted C under `limit`,
/// failing the case when it rejects the unit.
fn run_cc(tag: &str, flags: &[&str], c_path: &Path, output: &Path, limit: Duration) {
    let mut command: Vec<String> = flags.iter().map(|flag| (*flag).to_owned()).collect();
    command.push("-o".to_owned());
    command.push(output.display().to_string());
    command.push(c_path.display().to_string());
    let run = run_bounded(&format!("{tag}-cc"), Path::new("cc"), &command, &[], limit);
    assert_eq!(
        run.status.code(),
        Some(0),
        "{tag}: cc rejected the emitted C; stderr tail:\n{}",
        tail(&run.stderr)
    );
}

/// Compiles the emitted C to an object with the strict flags under `limit`.
///
/// This build runs in every mode, sanitized or not, so a defect that shows
/// only as a C warning fails the case everywhere.
fn strict_object_within(tag: &str, scratch: &ScratchDir, c_path: &Path, limit: Duration) {
    let mut flags = STRICT_FLAGS.to_vec();
    flags.push("-c");
    run_cc(tag, &flags, c_path, &scratch.path().join("out.o"), limit);
}

/// Compiles the emitted C to an object with the strict flags under the
/// ordinary C compiler bound.
fn strict_object(tag: &str, scratch: &ScratchDir, c_path: &Path) {
    strict_object_within(tag, scratch, c_path, CC_TIMEOUT);
}

/// Builds the emitted C, runs it, and returns its standard output.
///
/// The strict object build always runs first. Without a sanitizer the program
/// is linked with the strict flags; under `RDC_ASAN` or `RDC_UBSAN` it is
/// linked with the active sanitizers instead, and the run must exit 0 with no
/// sanitizer report.
fn build_and_run(tag: &str, scratch: &ScratchDir, c_path: &Path) -> String {
    strict_object(tag, scratch, c_path);
    let program = scratch.path().join("prog");
    let sanitizers = sanitizer_flags();
    let env: Vec<(&str, &str)>;
    if sanitizers.is_empty() {
        run_cc(tag, STRICT_FLAGS, c_path, &program, CC_TIMEOUT);
        env = Vec::new();
    } else {
        let mut flags = vec!["-std=c99", "-O0", "-g"];
        flags.extend(sanitizers);
        flags.push("-no-pie");
        run_cc(tag, &flags, c_path, &program, CC_TIMEOUT);
        env = vec![("ASAN_OPTIONS", "detect_leaks=1:symbolize=0")];
    }
    let run = run_bounded(&format!("{tag}-run"), &program, &[], &env, RUN_TIMEOUT);
    assert!(
        !run.stderr.contains("Sanitizer") && !run.stderr.contains("runtime error"),
        "{tag}: the run reported a sanitizer error; stderr:\n{}",
        tail(&run.stderr)
    );
    assert_eq!(
        run.status.code(),
        Some(0),
        "{tag}: the program did not exit 0; stderr:\n{}",
        tail(&run.stderr)
    );
    run.stdout
}

/// Compiles `source`, builds the emitted C, runs it, and returns its output.
fn accept_and_run(tag: &str, source: &str) -> String {
    let (scratch, c_path) = accept(tag, source);
    build_and_run(tag, &scratch, &c_path)
}

/// Compiles `source` and builds the emitted C with the strict flags only.
fn accept_and_build(tag: &str, source: &str) {
    let (scratch, c_path) = accept(tag, source);
    strict_object(tag, &scratch, &c_path);
}

/// The diagnostic codes of `sites`, in report order.
fn codes(sites: &[(String, String)]) -> Vec<String> {
    sites
        .iter()
        .map(|(line, _)| {
            line.trim_start_matches("error ")
                .split(':')
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

// ---------------------------------------------------------------------------
// A `,` after a split `>>` belongs to the enclosing list.
//
// `>>` arrives as one token. When it closes two type-argument lists, the `,`
// behind it separates the items of the list around both, exactly as when the
// brackets are written with a space between them.
// ---------------------------------------------------------------------------

#[test]
fn should_accept_a_parameter_after_one_whose_type_ends_in_a_split_close() {
    let source = "\
module m;
import { println } from std.io;
struct W<T> { v: T; }
func f(a: W<W<i32>>, b: i32): i32 { return a.v.v + b; }
func main(): i32 {
    println($\"{f(W<W<i32> > { v: W<i32> { v: 5 } }, 2)}\");
    return 0;
}
";
    assert_eq!(accept_and_run("comma-param", source), "7\n");
}

#[test]
fn should_read_an_offsetof_field_after_a_split_close() {
    let source = "\
module m;
import { println } from std.io;
struct W<T> { v: T; }
struct P<T> { n: u8; v: T; }
func main(): i32 {
    let split: usize = offsetof(P<W<u8>>, v);
    let spaced: usize = offsetof(P<W<u8> >, v);
    println($\"{split == spaced}\");
    return 0;
}
";
    assert_eq!(accept_and_run("comma-offsetof", source), "true\n");
}

#[test]
fn should_accept_a_type_argument_after_one_ending_in_a_split_close() {
    let source = "\
module m;
import { println } from std.io;
struct W<T> { v: T; }
func pair<A, B>(a: A, b: B): B { return b; }
func main(): i32 {
    let w: W<W<i32> > = W<W<i32> > { v: W<i32> { v: 5 } };
    println($\"{pair<W<W<i32>>, i32>(w, 2)}\");
    return 0;
}
";
    assert_eq!(accept_and_run("comma-type-args", source), "2\n");
}

#[test]
fn should_keep_a_comma_after_a_single_close_or_inside_the_inner_list() {
    // Controls: a `,` after a single `>`, and a `,` inside the inner list of a
    // `>>`, already separate the items they always did.
    let source = "\
module m;
import { println } from std.io;
struct W<T> { v: T; }
struct P<A, B> { a: A; b: B; }
func f(a: P<W<i32>, i32>, b: W<P<i32, i32>>): i32 { return a.a.v + a.b + b.v.a + b.v.b; }
func main(): i32 {
    let x: P<W<i32>, i32> = P<W<i32>, i32> { a: W<i32> { v: 1 }, b: 2 };
    let y: W<P<i32, i32> > = W<P<i32, i32> > { v: P<i32, i32> { a: 3, b: 4 } };
    println($\"{f(x, y)}\");
    return 0;
}
";
    assert_eq!(accept_and_run("comma-controls", source), "10\n");
}

// ---------------------------------------------------------------------------
// A type argument read speculatively after `name <` is not held to the
// written-type limit unless that reading is kept.
//
// `a < f<…>(2)` is first tried as `a<…>` with type arguments, which reads `f`
// as a type one level deeper than the comparison reading the parser keeps.
// Crossing the 64-level written-type limit inside such an attempt reports
// `E20009` only when the attempt's reading would be the one kept.
// ---------------------------------------------------------------------------

/// `W<` nested `levels - 1` times around `i32`: a written type of `levels`
/// levels.
fn nested_w(levels: usize) -> String {
    format!("{}i32{}", "W<".repeat(levels - 1), ">".repeat(levels - 1))
}

/// A program with `struct W<T>` and `func f<T>(x: i32): i32` whose `main`
/// holds `body`.
fn limit_program(body: &str) -> String {
    format!(
        "module m;\nimport {{ println }} from std.io;\nstruct W<T> {{ v: T; }}\nfunc f<T>(x: i32): i32 {{ return x; }}\nfunc main(): i32 {{\n    let a: i32 = 1;\n    let b: i32 = 2;\n{body}\n    return 0;\n}}\n"
    )
}

#[test]
fn should_accept_a_64_level_type_argument_after_a_comparison() {
    let source = limit_program(&format!(
        "    let r: bool = a < f<{}>(2);\n    println($\"{{r}}\");",
        nested_w(64)
    ));
    assert_eq!(accept_and_run("limit-after-lt", &source), "true\n");
}

#[test]
fn should_report_the_type_error_of_a_long_comparison_chain() {
    let chain = vec!["a"; 66].join(" < ");
    let source = limit_program(&format!("    let r: bool = {chain};\n    println($\"{{r}}\");"));
    let sites = reject("limit-chain", &source);
    let found = codes(&sites);
    assert!(!found.iter().any(|code| code == "E20009"), "no nesting error: {:?}", &sites[..sites.len().min(3)]);
    assert_eq!(found.len(), 64, "one E10222 per `bool < i32` step: {:?}", &sites[..sites.len().min(3)]);
    assert!(found.iter().all(|code| code == "E10222"), "{:?}", &sites[..sites.len().min(3)]);
}

#[test]
fn should_accept_a_long_list_of_comparisons() {
    let elements = vec!["a < b"; 70].join(", ");
    let source = limit_program(&format!(
        "    let xs: bool[70] = [{elements}];\n    println($\"{{xs[69]}}\");"
    ));
    assert_eq!(accept_and_run("limit-list", &source), "true\n");
}

#[test]
fn should_still_report_a_65_level_type_argument_once() {
    // Controls: a real crossing is still reported, after a comparison and on
    // its own.
    for (tag, body) in [
        ("limit-65-after-lt", format!("    let r: bool = a < f<{}>(2);", nested_w(65))),
        ("limit-65-alone", format!("    let r: i32 = f<{}>(2);", nested_w(65))),
    ] {
        let sites = reject(tag, &limit_program(&body));
        assert_eq!(codes(&sites), ["E20009"], "{tag}: {sites:?}");
    }
}

// ---------------------------------------------------------------------------
// A hex or binary literal wider than 32 bits does not fit its default type.
//
// A hex or binary literal may use the full unsigned width of the target, 32
// bits (spec 01 §7). One wider than that, with no context type, does not fit
// the default `i32` and reports `E10202` (LEX-15), as a decimal one does.
// ---------------------------------------------------------------------------

/// A program whose `main` holds `body`.
fn main_program(body: &str) -> String {
    format!("module m;\nimport {{ println }} from std.io;\nfunc main(): i32 {{\n{body}\n    return 0;\n}}\n")
}

#[test]
fn should_reject_an_unannotated_hex_literal_wider_than_32_bits() {
    let sites = reject("hex-wide", &main_program("    let a = 0x100000000;\n    println($\"{a}\");"));
    assert_eq!(codes(&sites), ["E10202"], "{sites:?}");
    assert!(sites[0].0.contains("literal does not fit 'i32'"), "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:13"), "the report is at the literal: {sites:?}");
}

#[test]
fn should_reject_an_unannotated_binary_literal_wider_than_32_bits() {
    let literal = format!("0b1{}", "0".repeat(32));
    let sites = reject("bin-wide", &main_program(&format!("    let a = {literal};\n    println($\"{{a}}\");")));
    assert_eq!(codes(&sites), ["E10202"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:13"), "the report is at the literal: {sites:?}");
}

#[test]
fn should_keep_hex_literals_that_use_the_full_32_bits() {
    // Controls: the full unsigned width without a context, and with a `u32`
    // context, are accepted as before.
    let source = main_program("    let b = 0xFFFFFFFF;\n    let c: u32 = 0xFFFF_FFFF;\n    println($\"{u32(b)} {c}\");");
    assert_eq!(accept_and_run("hex-full", &source), "4294967295 4294967295\n");
}

#[test]
fn should_keep_reporting_a_full_width_hex_literal_in_an_i32_context() {
    let sites = reject("hex-i32", &main_program("    let d: i32 = 0xFFFFFFFF;\n    println($\"{d}\");"));
    assert_eq!(codes(&sites), ["E10202"], "{sites:?}");
}

// ---------------------------------------------------------------------------
// `==` and `!=` do not pair a `bool` with an integer.
//
// TY-1: `bool` is not an integer and converts to or from one only through an
// explicit cast. A `bool` compared with an integer, a literal or not, reports
// `E10200` at the integer operand, as the other operators already do.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_each_bool_integer_comparison() {
    let source = main_program(
        "    let b: bool = true;
    let n: i32 = 1;
    let c1: bool = b == 2;
    let c2: bool = b == 1;
    let c3: bool = b != 0;
    let c4: bool = b == n;
    let c5: bool = b == 3000000000;
    let c6: bool = n == b;",
    );
    let sites = reject("bool-int", &source);
    assert_eq!(codes(&sites), ["E10200"; 6], "{sites:?}");
    for (index, (line, column)) in [(6, 25), (7, 25), (8, 25), (9, 25), (10, 25), (11, 20)].iter().enumerate() {
        assert!(
            sites[index].0.contains("cannot convert 'i32' to 'bool' implicitly"),
            "{sites:?}"
        );
        let at = format!("main.clo:{line}:{column}");
        assert!(sites[index].1.ends_with(&at), "expected the report at {at}: {sites:?}");
    }
}

#[test]
fn should_keep_bool_bool_and_integer_integer_comparisons() {
    // Controls: same-kind comparisons, a float against an integer literal
    // (unchanged), and `+` between a `bool` and a wide literal, which keeps
    // its one operator report.
    let source = main_program(
        "    let b: bool = true;
    let n: i32 = 1;
    let f: f64 = 1.0;
    let c1: bool = b == true;
    let c2: bool = n == 1;
    let c3: bool = f == 1;
    println($\"{c1} {c2} {c3}\");",
    );
    assert_eq!(accept_and_run("bool-controls", &source), "true true true\n");
    let sites = reject("bool-plus", &main_program("    let b: bool = true;\n    let x = b + 3000000000;"));
    assert_eq!(codes(&sites), ["E10222"], "{sites:?}");
}

// ---------------------------------------------------------------------------
// A literal next to a type-parameter operand takes the parameter's type, and
// its fit is checked for each instance.
//
// Spec 04 §5: a literal operand takes the other operand's type when its value
// fits, otherwise `E10202`. In a generic body that type is the instance's, so
// each instance judges the literal as its concrete twin would: an integer
// instance checks the fit, a `bool` instance rejects `==`/`!=` with an
// integer (TY-1), and a float, enum, or pointer instance is unchanged.
// ---------------------------------------------------------------------------

/// A module with `struct W<T>`, an `enum Color`, the generic declarations
/// `decls`, and a `main` holding `body`.
fn generic_program(decls: &str, body: &str) -> String {
    format!(
        "module m;\nimport {{ println }} from std.io;\nenum Color: u8 {{ red, green }}\n{decls}\nfunc main(): i32 {{\n{body}\n    return 0;\n}}\n"
    )
}

#[test]
fn should_reject_a_literal_that_does_not_fit_an_i32_instance() {
    let source = generic_program(
        "func g<T>(x: T): T { return x + 3000000000; }\nfunc e<T>(x: T): bool { return x == 3000000000; }",
        "    let a: i32 = 1;\n    println($\"{g(a)} {e(a)}\");",
    );
    let sites = reject("generic-i32", &source);
    assert_eq!(codes(&sites), ["E10202", "E10202"], "{sites:?}");
    assert!(sites[0].0.contains("literal does not fit 'i32'"), "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:33"), "at the literal: {sites:?}");
    assert!(sites[1].1.ends_with("main.clo:5:37"), "at the literal: {sites:?}");
}

#[test]
fn should_report_a_u8_instance_literal_as_not_fitting() {
    let source = generic_program(
        "func g<T>(x: T): T { return x + 300; }",
        "    let u: u8 = 1;\n    println($\"{g(u)}\");",
    );
    let sites = reject("generic-u8", &source);
    assert_eq!(codes(&sites), ["E10202"], "one report, at the literal: {sites:?}");
    assert!(sites[0].0.contains("literal does not fit 'u8'"), "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:33"), "{sites:?}");
}

#[test]
fn should_reject_a_bool_instance_compared_with_an_integer_literal() {
    let source = generic_program(
        "func e<T>(x: T): bool { return x == 1; }",
        "    println($\"{e(true)}\");",
    );
    let sites = reject("generic-bool", &source);
    assert_eq!(codes(&sites), ["E10200"], "{sites:?}");
    assert!(sites[0].0.contains("cannot convert 'i32' to 'bool' implicitly"), "{sites:?}");
}

#[test]
fn should_accept_literals_that_fit_each_instance() {
    // Controls: fitting literals at narrow, wide, and unsigned instances
    // (`x + 3` at `u8` and `u32` was rejected before), a float comparison, an
    // enum comparison, and pointer arithmetic on `raw T`.
    let source = generic_program(
        "func g<T>(x: T): T { return x + 3; }
func big<T>(x: T): T { return x + 3000000000; }
func e<T>(x: T): bool { return x == 3; }
func same<T>(x: T, y: T): bool { return x == y; }
func next<T>(p: raw T): raw T { let q: raw T = p; unsafe { q = p + 1; } return q; }",
        "    let u: u8 = 1;
    let w: u32 = 1;
    let f: f64 = 3.0;
    let i: i32 = 4;
    let c: Color = Color.green;
    let p: raw i32 = unsafe raw i32(&i);
    let q: raw i32 = next(p);
    println($\"{g(u)} {g(w)} {big(w)} {e(f)} {same(c, Color.green)} {q != p}\");",
    );
    assert_eq!(accept_and_run("generic-controls", &source), "4 4 3000000001 true true true\n");
}

#[test]
fn should_compute_a_generic_literal_sum_at_the_instance_type() {
    // A literal next to `x: T` takes `T`, so a float instance keeps its
    // fraction (it was truncated through `i32`) and a `u8` instance wraps at
    // `u8`, as the same sum on a concrete `u8` does.
    let source = generic_program(
        "func g<T>(x: T): f64 { let y = x + 3; return f64(y); }
func h<T>(x: T): i32 { let y = x + 3; return i32(y); }",
        "    let a: f64 = 1.5;\n    let b: u8 = 255;\n    println($\"{g(a)} {h(b)}\");",
    );
    assert_eq!(accept_and_run("generic-values", &source), "4.5 2\n");
}

// ---------------------------------------------------------------------------
// A generic `==` or `!=` between a type-parameter value and another operand is
// checked for each instance's `bool`/integer pairing.
//
// TY-1 holds per instance: when the substituted operands pair a `bool` with an
// integer, the comparison reports `E10200` at the integer operand, as the
// concrete comparison does.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_generic_comparison_that_pairs_bool_with_an_integer() {
    let source = generic_program(
        "struct W<T> { v: T; }
func eq<T>(x: T, b: bool): bool { return x == b; }
func ne<T>(x: T, b: bool): bool { return x != b; }
func eq2<T, U>(x: T, y: U): bool { return x == y; }
func field<T>(w: W<T>, b: bool): bool { return w.v == b; }",
        "    let n: i32 = 1;
    println($\"{eq(n, true)} {ne(n, true)} {eq2(n, true)} {field(W<i32> { v: 1 }, true)}\");",
    );
    let sites = reject("generic-pair", &source);
    assert_eq!(codes(&sites), ["E10200"; 4], "{sites:?}");
    for (index, at) in ["main.clo:5:42", "main.clo:6:42", "main.clo:7:43", "main.clo:8:48"].iter().enumerate() {
        assert!(sites[index].0.contains("cannot convert 'i32' to 'bool' implicitly"), "{sites:?}");
        assert!(sites[index].1.ends_with(at), "expected the report at {at}: {sites:?}");
    }
}

#[test]
fn should_accept_generic_comparisons_whose_instances_pair_like_kinds() {
    // Controls: `bool` with `bool`, two integers, a float with a `bool` (not
    // an integer pairing, unchanged), and a literal next to a `bool`
    // instance, which keeps its single report from the literal check.
    let source = generic_program(
        "func eq<T>(x: T, b: bool): bool { return x == b; }
func eq2<T, U>(x: T, y: U): bool { return x == y; }",
        "    let n: i32 = 1;
    let m: i32 = 1;
    let f: f64 = 1.5;
    println($\"{eq(true, true)} {eq2(n, m)} {eq(f, true)}\");",
    );
    assert_eq!(accept_and_run("generic-pair-controls", &source), "true true false\n");
    let sites = reject(
        "generic-pair-literal",
        &generic_program("func e<T>(x: T): bool { return x == 1; }", "    println($\"{e(true)}\");"),
    );
    assert_eq!(codes(&sites), ["E10200"], "one report: {sites:?}");
}

// ---------------------------------------------------------------------------
// A cast to a type parameter is rejected.
//
// `T(7)` names a cast whose target is a bare type parameter. The language has
// no bound that makes such a cast meaningful for every instance, so it reports
// `E10201`, the code for a cast that is not allowed.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_cast_to_a_type_parameter() {
    let source = generic_program(
        "func make<T>(x: T): T { return T(7); }
func same<T>(x: T): T { return T(x); }
func ap<T, F: func(T): T>(x: T, f: F): T { return F(x); }
func inc(x: i32): i32 { return x + 1; }",
        "    println($\"{make(1)} {same(2)} {ap(3, inc)}\");",
    );
    let sites = reject("cast-param", &source);
    assert_eq!(codes(&sites), ["E10201"; 3], "{sites:?}");
    assert!(sites[0].0.contains("cannot cast 'i32' to 'T'"), "{sites:?}");
    assert!(sites[1].0.contains("cannot cast 'T' to 'T'"), "{sites:?}");
    assert!(sites[2].0.contains("cannot cast 'T' to 'F'"), "{sites:?}");
    for (index, at) in ["main.clo:4:32", "main.clo:5:32", "main.clo:6:51"].iter().enumerate() {
        assert!(sites[index].1.ends_with(at), "expected the report at {at}: {sites:?}");
    }
}

#[test]
fn should_keep_casts_and_calls_that_only_share_a_parameter_name() {
    // Controls: a concrete cast in a generic body, a module function named
    // `T`, and a value parameter named `T` called as a function value.
    let source = generic_program(
        "func T(x: i32): i32 { return x + 1; }
func conv<U>(x: U): i32 { return i32(7); }
func useFn<U>(x: U): i32 { return T(1); }
func viaValue<U>(T: func(i32): i32, x: U): i32 { return T(2); }",
        "    println($\"{conv(1)} {useFn(1)} {viaValue(T, 1)}\");",
    );
    assert_eq!(accept_and_run("cast-param-controls", &source), "7 2 3\n");
}

// ---------------------------------------------------------------------------
// A type parameter's name is not a value.
//
// In value position a name that is only a type parameter of the enclosing
// function reports `E10219`, as any name with no value reports, instead of
// emitting a C name nothing declares.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_type_parameter_used_as_a_value() {
    let source = generic_program(
        "struct W<T> { v: T; }
func a<T>(x: T): T { let y = T; return x; }
func b<T>(x: T): T { return T[0]; }
func c<T>(x: T): T { return T[2](x); }
func d<T>(x: T): T { let y = T.v; return x; }
func e<T, F: func(T): T>(x: T, f: F): T { let g = F; return x; }
func inc(x: i32): i32 { return x + 1; }",
        "    println($\"{a(1)} {b(1)} {c(1)} {d(1)} {e(1, inc)}\");",
    );
    let sites = reject("param-value", &source);
    assert_eq!(codes(&sites), ["E10219"; 5], "{sites:?}");
    for (index, (name, at)) in [
        ("T", "main.clo:5:30"),
        ("T", "main.clo:6:29"),
        ("T", "main.clo:7:29"),
        ("T", "main.clo:8:30"),
        ("F", "main.clo:9:51"),
    ]
    .iter()
    .enumerate()
    {
        assert!(sites[index].0.contains(&format!("'{name}' is not declared")), "{sites:?}");
        assert!(sites[index].1.ends_with(at), "expected the report at {at}: {sites:?}");
    }
}

// ---------------------------------------------------------------------------
// An annotated local initialized with an overlay's own literal reports once.
//
// The literal already reports `E10207` for an overlay struct built as a value,
// so the declared type does not report the same statement a second time.
// ---------------------------------------------------------------------------

#[test]
fn should_report_an_annotated_overlay_literal_once() {
    let source = "\
module m;
struct S0 { ctrl: volatile u16; }
struct S1 { a: S0; }
func main(): i32 {
    let w: S0 = S0 {};
    return 0;
}
";
    let sites = reject("overlay-annotated", source);
    assert_eq!(codes(&sites), ["E10207"], "{sites:?}");
    // Control: an outer struct's literal does not report by itself, so the
    // declared type keeps its one report.
    let source = source.replace("let w: S0 = S0 {};", "let w: S1 = S1 {};");
    let sites = reject("overlay-annotated-outer", &source);
    assert_eq!(codes(&sites), ["E10207"], "{sites:?}");
}

// ---------------------------------------------------------------------------
// A local `const`, and an argument to a generic parameter, cannot hold an
// overlay by value.
//
// Spec 07 STR-16: an overlay value cannot be a local or travel by value. A
// local `const` reports `E10207` at its name, as a `let` does; an argument
// whose parameter is a bare type parameter reports at the argument, the
// instantiation site (spec 06 §8).
// ---------------------------------------------------------------------------

/// Declarations shared by the overlay cases: an overlay `S0`, a struct `S1`
/// that holds it, and a generic wrapper `G<T>`.
const OVERLAY_DECLS: &str = "struct S0 { ctrl: volatile u16; }
struct S1 { a: S0; }
struct G<T> { v: T; }";

#[test]
fn should_reject_a_local_const_that_holds_an_overlay() {
    let source = generic_program(OVERLAY_DECLS, "    const k = S1 {};\n    const j: S1 = S1 {};");
    let sites = reject("overlay-const", &source);
    assert_eq!(codes(&sites), ["E10207", "E10207"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:8:11"), "at the name: {sites:?}");
    assert!(sites[1].1.ends_with("main.clo:9:11"), "at the name: {sites:?}");
}

#[test]
fn should_reject_an_overlay_passed_to_a_generic_parameter() {
    let decls = format!("{OVERLAY_DECLS}\nfunc take1<T>(take g: T): void {{ }}");
    let sites = reject("overlay-generic-arg", &generic_program(&decls, "    take1(G<S0> {});"));
    assert_eq!(codes(&sites), ["E10207"], "{sites:?}");
    assert!(sites[0].0.contains("overlay type 'S0' cannot be used by value"), "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:9:11"), "at the argument: {sites:?}");
}

#[test]
fn should_keep_generic_calls_that_hold_no_overlay_by_value() {
    // Controls: a pointer to an overlay at a `raw T` parameter, and a plain
    // value at a bare `T` parameter.
    let decls = format!(
        "{OVERLAY_DECLS}\nfunc at<T>(p: raw T): bool {{ return p != null; }}\nfunc id<T>(take x: T): T {{ return x; }}"
    );
    let source = generic_program(&decls, "    let p: raw S0 = raw S0(0xDFF000);\n    println($\"{at(p)} {id(5)}\");");
    assert_eq!(accept_and_run("overlay-generic-controls", &source), "true 5\n");
}

// ---------------------------------------------------------------------------
// A cast does not hide a literal wider than 32 bits.
//
// A cast converts a value of its operand's type, so a literal operand may use
// the cast's own range, but a literal outside every 32-bit type has no value
// to convert: it reports `E10202` at the literal, in any radix.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_literal_wider_than_32_bits_in_a_cast() {
    let sites = reject(
        "cast-wide",
        &main_program("    let e = u32(5000000000);\n    let h = u32(0x100000000);\n    println($\"{e} {h}\");"),
    );
    assert_eq!(codes(&sites), ["E10202", "E10202"], "{sites:?}");
    assert!(sites[0].0.contains("literal does not fit 'i32'"), "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:17"), "at the literal: {sites:?}");
    assert!(sites[1].1.ends_with("main.clo:5:17"), "at the literal: {sites:?}");
}

#[test]
fn should_keep_casts_of_literals_within_32_bits() {
    // Controls: a literal within `u32` converts exactly, and a narrowing cast
    // still truncates by design.
    let source = main_program("    let a = u32(3000000000);\n    let b = u8(300);\n    println($\"{a} {b}\");");
    assert_eq!(accept_and_run("cast-within", &source), "3000000000 44\n");
}

// ---------------------------------------------------------------------------
// `>=` and `>>=` right after a declared type close its argument lists.
//
// `let a: G<i32>= …` arrives as `>=`. In a declaration that reads a type and
// then `=`, the `>` closes the list and the `=` starts the initializer,
// exactly as when the two are written apart.
// ---------------------------------------------------------------------------

#[test]
fn should_read_an_initializer_right_after_a_declared_type_close() {
    let source = "\
module m;
import { println } from std.io;
struct G<T> { v: T; }
let g: G<i32>= G<i32> { v: 3 };
func main(): i32 {
    let a: G<i32>= G<i32> { v: 1 };
    let b: G<G<i32>>= G<G<i32> > { v: G<i32> { v: 2 } };
    const c: G<i32>= G<i32> { v: 4 };
    println($\"{a.v + b.v.v + c.v + g.v}\");
    return 0;
}
";
    assert_eq!(accept_and_run("decl-eq", source), "10\n");
}

#[test]
fn should_keep_comparisons_and_shift_assignments_unchanged() {
    // Controls: `>=` and `>>=` in expressions keep their operator meaning, and
    // a declared type with one `>` too many is still a syntax error.
    let source = main_program(
        "    let x: i32 = 8;\n    let y: i32 = 3;\n    let z: i32 = 16;\n    z >>= 1;\n    println($\"{x >= y} {z}\");",
    );
    assert_eq!(accept_and_run("decl-eq-controls", &source), "true 8\n");
    let sites = reject(
        "decl-eq-extra",
        "module m;\nstruct G<T> { v: T; }\nfunc main(): i32 {\n    let a: G<i32>>= G<i32> { v: 1 };\n    return 0;\n}\n",
    );
    assert!(codes(&sites).iter().all(|code| code == "E20000"), "{sites:?}");
}

// ---------------------------------------------------------------------------
// An arithmetic operand whose type comes from a type parameter is checked for
// each instance.
//
// A value of a type parameter, or a member read on one, has no operator
// surface the declaration can judge. Each instance judges it as its concrete
// twin: an operand the operator does not take reports `E10222` at the operand.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_arithmetic_on_an_instance_that_has_no_such_operator() {
    let source = generic_program(
        "struct W<T> { v: T; }
func one<U>(a: U): i32 { return a.v + 1; }
func two<U>(a: U): i32 { let y = a + 1; return 0; }
func rem<U>(a: U): U { return a % 2; }",
        "    let w: W<W<i32> > = W<W<i32> > { v: W<i32> { v: 2 } };
    let f: f64 = 1.5;
    println($\"{one(w)} {two(W<i32> { v: 1 })} {rem(f)}\");",
    );
    let sites = reject("operand-instance", &source);
    assert_eq!(codes(&sites), ["E10222"; 3], "{sites:?}");
    for (index, (text, at)) in [
        ("operator '+' is not defined for 'W<i32>'", "main.clo:5:33"),
        ("operator '+' is not defined for 'W<i32>'", "main.clo:6:34"),
        ("operator '%' is not defined for 'f64'", "main.clo:7:31"),
    ]
    .iter()
    .enumerate()
    {
        assert!(sites[index].0.contains(text), "{sites:?}");
        assert!(sites[index].1.ends_with(at), "expected the report at {at}: {sites:?}");
    }
}

#[test]
fn should_keep_arithmetic_on_instances_that_have_the_operator() {
    // Controls: integer and float instances of the same bodies, and pointer
    // arithmetic on a `raw T` instance.
    let source = generic_program(
        "struct W<T> { v: T; }
func one<U>(a: U): i32 { return a.v + 1; }
func two<U>(a: U): U { let y = a + 1; return y; }
func rem<U>(a: U): U { return a % 2; }
func next<U>(p: U): U { let q: U = p; unsafe { q = p + 1; } return q; }",
        "    let i: i32 = 4;
    let p: raw i32 = unsafe raw i32(&i);
    println($\"{one(W<i32> { v: 2 })} {two(1.5)} {rem(7)} {next(p) != p}\");",
    );
    assert_eq!(accept_and_run("operand-instance-controls", &source), "3 2.5 1 true\n");
}

// ---------------------------------------------------------------------------
// A member read on a type-parameter value is checked for each instance's
// `bool`/integer pairing in `==` and `!=`.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_member_read_that_pairs_bool_with_an_integer() {
    let source = generic_program(
        "struct S { v: i32; }
func g<U>(c: U, b: bool): bool { return c.v == b; }",
        "    println($\"{g(S { v: 1 }, true)}\");",
    );
    let sites = reject("member-pair", &source);
    assert_eq!(codes(&sites), ["E10200"], "{sites:?}");
    assert!(sites[0].0.contains("cannot convert 'i32' to 'bool' implicitly"), "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:5:41"), "at `c.v`: {sites:?}");
}

#[test]
fn should_keep_a_member_read_compared_with_its_own_kind() {
    let source = generic_program(
        "struct B { v: bool; }
func g<U>(c: U, b: bool): bool { return c.v == b; }",
        "    println($\"{g(B { v: true }, true)}\");",
    );
    assert_eq!(accept_and_run("member-pair-control", &source), "true\n");
}

// ---------------------------------------------------------------------------
// Review follow-ups: each rule above holds on its parallel paths and reports
// exactly what the concrete twin reports.
// ---------------------------------------------------------------------------

#[test]
fn should_keep_the_condition_rule_for_a_literal_operand_of_and_or() {
    // `b && 1` reports E10218 at the literal; a type-parameter operand beside
    // it does not change the literal's own type.
    let source = generic_program(
        "func g<T>(x: T): bool { return x && 1; }\nfunc h<T>(x: T): bool { return x || 0; }",
        "    println($\"{g(true)} {h(true)}\");",
    );
    let sites = reject("logical-literal", &source);
    assert_eq!(codes(&sites), ["E10218", "E10218"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:37"), "{sites:?}");
    assert!(sites[1].1.ends_with("main.clo:5:37"), "{sites:?}");
}

#[test]
fn should_report_an_instance_operator_error_once_per_operand() {
    // As in the concrete twin, an operation whose operand already reported
    // adds no report of its own, and neither does the conversion of its
    // result.
    let source = generic_program(
        "struct W<T> { v: T; }
func c1<T>(x: T): T { return x + 1 + 2; }
func c2<T>(x: T): T { return (x + 1) * (x - 1); }
func a<T>(x: T): i32 { return x + 1; }",
        "    let p = c1(true);\n    let q = c2(W<i32> { v: 1 });\n    let r = a(W<i32> { v: 1 });",
    );
    let sites = reject("instance-operator-once", &source);
    assert_eq!(codes(&sites), ["E10222"; 4], "{sites:?}");
    let mut at: Vec<&str> = sites.iter().map(|site| site.1.rsplit('/').next().unwrap_or("")).collect();
    at.sort_unstable();
    assert_eq!(at, ["main.clo:5:30", "main.clo:6:31", "main.clo:6:41", "main.clo:7:31"], "{sites:?}");
}

#[test]
fn should_report_a_type_parameter_path_head_once() {
    let source = generic_program(
        "func l<T>(x: T): i32 { return T.len(); }\nfunc pl<T>(x: T): i32 { T.v = x; return 0; }",
        "    let a = l(1);\n    let b = pl(1);",
    );
    let sites = reject("type-param-path", &source);
    assert_eq!(codes(&sites), ["E10219", "E10219"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:31"), "{sites:?}");
    assert!(sites[1].1.ends_with("main.clo:5:25"), "{sites:?}");
}

#[test]
fn should_keep_a_module_name_that_a_type_parameter_shares() {
    // A type parameter named like a module declaration leaves the module's
    // meaning in value position.
    let source = generic_program(
        "func f<Color>(x: Color): bool { let c = Color.green; return c == Color.green; }",
        "    println($\"{f(1)}\");",
    );
    assert_eq!(accept_and_run("type-param-module-name", &source), "true\n");
}

#[test]
fn should_keep_a_wide_literal_cast_to_a_float() {
    // A float takes an integer literal by its value: nothing is truncated.
    let source = main_program("    let x: f64 = f64(5000000000);\n    let y: f32 = f32(5000000000);\n    println($\"{x} {y}\");");
    assert_eq!(accept_and_run("cast-wide-float", &source), "5e+09 5e+09\n");
}

#[test]
fn should_reject_an_overlay_passed_by_value_on_every_generic_call_path() {
    let decls = format!(
        "{OVERLAY_DECLS}
func take1<T>(take g: T): void {{ }}
func take2<T>(x: i32, take g: T): void {{ }}
func take3<T>(take w: G<T>): void {{ }}"
    );
    let body = "    let n: i32 = 1;
    G<S0> {}.take1();
    n.take2(G<S0> {});
    n.take2<G<S0>>(G<S0> {});
    take3(G<S0> {});";
    let sites = reject("overlay-generic-paths", &generic_program(&decls, body));
    assert_eq!(codes(&sites), ["E10207"; 4], "{sites:?}");
    assert!(sites.iter().all(|site| site.0.contains("overlay type 'S0' cannot be used by value")), "{sites:?}");
}

#[test]
fn should_keep_generic_dot_calls_that_hold_no_overlay_by_value() {
    let decls = format!("{OVERLAY_DECLS}\nfunc id2<T>(x: i32, take g: T): T {{ return g; }}\nfunc at<T>(p: raw T): bool {{ return p != null; }}");
    let source = generic_program(
        &decls,
        "    let n: i32 = 1;\n    let p: raw S0 = raw S0(0xDFF000);\n    println($\"{n.id2(5)} {p.at()}\");",
    );
    assert_eq!(accept_and_run("overlay-dot-controls", &source), "5 true\n");
}

#[test]
fn should_judge_a_literal_beside_a_member_read_per_instance() {
    let source = generic_program(
        "struct B { v: bool; }
struct U8 { v: u8; }
func e<U>(c: U): bool { return c.v == 1; }
func f<U>(c: U): i32 { return i32(c.v + 300); }
func k<U>(take c: U): U { c.v += 300; return c; }",
        "    let u = k(U8 { v: 1 });\n    println($\"{e(B { v: true })} {f(U8 { v: 1 })}\");",
    );
    let sites = reject("member-literal", &source);
    assert_eq!(codes(&sites), ["E10200", "E10202", "E10202"], "{sites:?}");
    assert!(sites[0].0.contains("cannot convert 'i32' to 'bool' implicitly"), "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:6:39"), "{sites:?}");
    assert!(sites[1].0.contains("literal does not fit 'u8'"), "{sites:?}");
    assert!(sites[1].1.ends_with("main.clo:7:41"), "{sites:?}");
    assert!(sites[2].1.ends_with("main.clo:8:34"), "{sites:?}");
}

#[test]
fn should_keep_a_literal_beside_a_member_read_that_fits() {
    let source = generic_program(
        "struct U8 { v: u8; }\nstruct F { v: f64; }\nfunc f<U>(c: U): i32 { return i32(c.v + 3); }\nfunc g<U>(c: U): bool { return c.v == 5000000000; }",
        "    println($\"{f(U8 { v: 1 })} {g(F { v: 5000000000.0 })}\");",
    );
    assert_eq!(accept_and_run("member-literal-controls", &source), "4 true\n");
}

#[test]
fn should_read_a_call_after_a_nested_close_as_a_comparison_operand() {
    // `a < f<W⁶⁴>(2), b > (a)`: a type list never calls, so `a <` is a
    // comparison and the 64-level argument is within the limit.
    let source = limit_program(&format!(
        "    let xs: bool[2] = [a < f<{}>(2), b > (a)];\n    println($\"{{xs[0]}} {{xs[1]}}\");",
        nested_w(64)
    ));
    assert_eq!(accept_and_run("limit-nested-call", &source), "true true\n");
}

#[test]
fn should_judge_a_value_that_only_holds_a_rejected_operation() {
    // `xs[i + 1]` is not the rejected `i + 1`: the concrete twin reports the
    // operator at `i` and the conversion of the element at `xs[i + 1]`.
    let source = generic_program(
        "struct S { v: i32; }\nfunc g<T, U>(xs: T[2], i: U): i32 { let r: i32 = xs[i + 1]; return r; }",
        "    let ws: S[2] = [S { v: 1 }, S { v: 2 }];\n    let r = g(ws, true);",
    );
    let sites = reject("instance-operator-holder", &source);
    let mut found: Vec<(String, String)> = sites
        .iter()
        .map(|site| (codes(std::slice::from_ref(site))[0].clone(), site.1.rsplit('/').next().unwrap_or("").to_owned()))
        .collect();
    found.sort();
    assert_eq!(
        found,
        [("E10200".to_owned(), "main.clo:5:50".to_owned()), ("E10222".to_owned(), "main.clo:5:53".to_owned())],
        "{sites:?}"
    );
}

#[test]
fn should_reject_a_type_parameter_named_like_a_module_type_as_a_value() {
    // Only an enum member path (`Color.green`) keeps the module meaning; the
    // bare name of a struct or an enum is no value.
    let source = generic_program(
        "struct W { v: i32; }\nfunc e<W>(x: W): i32 { let q = W; return 0; }\nfunc f<Color>(x: Color): i32 { let q = Color; return 0; }",
        "    let a = e(1);\n    let b = f(1);",
    );
    let sites = reject("type-param-module-type", &source);
    assert_eq!(codes(&sites), ["E10219", "E10219"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:5:32"), "{sites:?}");
    assert!(sites[1].1.ends_with("main.clo:6:40"), "{sites:?}");
}

#[test]
fn should_report_an_incremented_type_parameter_path_once() {
    let source = generic_program("func a<T>(x: T): i32 { T.v++; return 0; }", "    let a = a(1);");
    let sites = reject("type-param-increment", &source);
    assert_eq!(codes(&sites), ["E10219"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:24"), "{sites:?}");
}

#[test]
fn should_reject_a_negative_literal_that_a_cast_would_wrap() {
    // A literal whose magnitude needs more than 32 bits has no value a cast
    // converts; a float target takes a negative literal only down to the
    // `i32` minimum it is emitted through.
    let sites = reject(
        "cast-wide-negative",
        &main_program(
            "    let a = f64(-5000000000);\n    let b = i32(-5000000000);\n    let c = f64(-2147483649);\n    println($\"{a} {b} {c}\");",
        ),
    );
    assert_eq!(codes(&sites), ["E10202"; 3], "{sites:?}");
    let source = main_program("    let a = f64(-2147483648);\n    let b = u32(-2147483649);\n    println($\"{a} {b}\");");
    assert_eq!(accept_and_run("cast-wide-negative-controls", &source), "-2.14748e+09 2147483647\n");
}

#[test]
fn should_reject_a_type_parameter_path_named_like_a_module_struct() {
    let source = generic_program("struct W { v: i32; }\nfunc h<W>(x: W): i32 { return W.v; }", "    let a = h(1);");
    let sites = reject("type-param-module-struct-path", &source);
    assert_eq!(codes(&sites), ["E10219"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:5:31"), "{sites:?}");
}

#[test]
fn should_judge_a_call_result_built_from_a_rejected_operation() {
    // The call's result has its own type, so its conversion is judged as in
    // the concrete twin.
    let source = generic_program(
        "struct W { v: i32; }\nfunc g(n: i32): i32 { return n; }\nfunc b<T>(x: T): T { let r: T = g(x + 1); return r; }",
        "    let r = b(W { v: 1 });",
    );
    let sites = reject("instance-operator-call", &source);
    let mut found: Vec<(String, String)> = sites
        .iter()
        .map(|site| (codes(std::slice::from_ref(site))[0].clone(), site.1.rsplit('/').next().unwrap_or("").to_owned()))
        .collect();
    found.sort();
    assert_eq!(
        found,
        [("E10200".to_owned(), "main.clo:6:33".to_owned()), ("E10222".to_owned(), "main.clo:6:35".to_owned())],
        "{sites:?}"
    );
}

#[test]
fn should_keep_the_default_check_beside_a_missing_member() {
    // In concrete code a missing member is no type-parameter read: the wide
    // literal beside it still reports.
    let source = generic_program("struct S { v: i32; }", "    let s = S { v: 1 };\n    let t = s.nope + 5000000000;");
    let sites = reject("member-missing-literal", &source);
    let mut found = codes(&sites);
    found.sort();
    assert_eq!(found, ["E10202", "E10212"], "{sites:?}");
}

#[test]
fn should_judge_a_literal_beside_a_parenthesized_member_read() {
    let source = generic_program(
        "struct U8 { v: u8; }\nfunc p<U>(c: U): i32 { return i32((c.v) + 300); }",
        "    println($\"{p(U8 { v: 1 })}\");",
    );
    let sites = reject("member-literal-paren", &source);
    assert_eq!(codes(&sites), ["E10202"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:5:43"), "{sites:?}");
}

#[test]
fn should_reject_a_wide_literal_beside_a_float_member_read() {
    // The literal keeps its own `i32` type beside a member read, so at a
    // float member a literal that does not fit it is reported, as before.
    let source = generic_program(
        "struct F { v: f64; }\nfunc gt<U>(c: U): bool { return c.v + 4000000000 > c.v; }",
        "    println($\"{gt(F { v: 0.5 })}\");",
    );
    let sites = reject("member-literal-float", &source);
    assert_eq!(codes(&sites), ["E10202"], "{sites:?}");
    assert!(sites[0].0.contains("literal does not fit 'i32'"), "{sites:?}");
}

#[test]
fn should_keep_a_member_read_whose_base_is_not_a_type_parameter_value() {
    // `g(c.v).v` and `c.a[c.v].v` read a member of a call result and of an
    // element; the `c.v` inside them is a different read, judged on its own.
    let source = generic_program(
        "struct S { v: i32; }
struct N2 { v: S; }
struct B { v: i32; }
struct BB { v: bool; }
struct N { v: u8; a: B[2]; }
struct M { v: u8; a: BB[2]; }
func g<X>(x: X): X { return x; }
func p<U>(c: U): i32 { return g(c.v).v + 1; }
func q<U>(c: U): i32 { return c.a[c.v].v + 300; }
func r<U>(c: U, b: bool): bool { return c.a[c.v].v == b; }",
        "    let n = N { v: 1, a: [B { v: 1 }, B { v: 2 }] };
    let m = M { v: 0, a: [BB { v: true }, BB { v: false }] };
    println($\"{p(N2 { v: S { v: 4 } })} {q(n)} {r(m, true)}\");",
    );
    assert_eq!(accept_and_run("member-read-nested", &source), "5 302 true\n");
}

#[test]
fn should_report_an_enum_headed_dot_call_as_its_concrete_twin() {
    // Inside `func f<Color>`, `Color.len()` is the module enum's dot call and
    // reports what `Color.len()` reports anywhere else.
    let twin = reject(
        "enum-head-dot-call-twin",
        &generic_program("func f(x: i32): i32 { let q = Color.len(); return 0; }", "    let a = f(1);"),
    );
    let sites = reject(
        "enum-head-dot-call",
        &generic_program("func f<Color>(x: Color): i32 { let q = Color.len(); return 0; }", "    let a = f(1);"),
    );
    assert_eq!(codes(&sites), codes(&twin), "{sites:?} vs {twin:?}");
    assert!(!codes(&sites).iter().any(|code| code == "E10219"), "{sites:?}");
}

#[test]
fn should_report_an_operation_on_a_rejected_operand_once() {
    let source = generic_program(
        "func a<T>(x: T): T { return x + (x + 1); }\nfunc b<T>(x: T): T { let y: T = x; y += (x + 1); return y; }",
        "    let p = a(true);\n    let q = b(true);",
    );
    let sites = reject("instance-operator-either-side", &source);
    assert_eq!(codes(&sites), ["E10222", "E10222"], "{sites:?}");
}

#[test]
fn should_judge_the_outer_member_read_of_a_call_result() {
    // In `id(c, i32(d.v)).v` the judged read is the outer `.v` of the call
    // result, not the `d.v` inside the argument.
    let source = generic_program(
        "struct A { v: u8; }\nstruct B { v: i32; }\nfunc id<T>(a: T, n: i32): T { return a; }
func f<U, V>(c: U, d: V): i32 { return i32(id(c, i32(d.v)).v + 300); }",
        "    println($\"{f(A { v: 1 }, B { v: 2 })}\");",
    );
    let sites = reject("member-read-outer", &source);
    assert_eq!(codes(&sites), ["E10202"], "{sites:?}");
    assert!(sites[0].0.contains("literal does not fit 'u8'"), "{sites:?}");
    let control = generic_program(
        "struct A { v: u8; }\nstruct B { v: i32; }\nfunc id<T>(a: T, n: i32): T { return a; }
func f<U, V>(c: U, d: V): i32 { return id(d, i32(c.v)).v + 300; }",
        "    println($\"{f(A { v: 1 }, B { v: 2 })}\");",
    );
    assert_eq!(accept_and_run("member-read-outer-control", &control), "302\n");
}

#[test]
fn should_treat_a_negated_rejected_operation_as_its_dependent() {
    let source = generic_program(
        "func a<T>(x: T): T { let y = -(x + 1) + 2; return y; }
func b<T>(x: T): T { let y = ~(x + 1) + 2; return y; }
func c<T>(x: T): i32 { let r: i32 = -(x + 1); return r; }",
        "    let p = a(true);\n    let q = b(true);\n    let r = c(true);",
    );
    let sites = reject("instance-operator-negated", &source);
    assert_eq!(codes(&sites), ["E10222"; 3], "{sites:?}");
}

#[test]
fn should_reject_a_float_literal_context_that_would_wrap_a_negative_literal() {
    // A negated literal below the `i32` minimum is emitted through `i32`, so
    // a float context reports it as the concrete twin does, in any radix.
    let sites = reject(
        "float-negative-wide",
        &main_program("    let a = f64(-0xFFFFFFFF);\n    let b = f64(-0x80000001);\n    println($\"{a} {b}\");"),
    );
    assert_eq!(codes(&sites), ["E10202", "E10202"], "{sites:?}");
    let source = generic_program(
        "struct F { v: f64; }
func k<U>(c: U): bool { return c.v == -2147483649; }
func j<T>(x: T): bool { return x == -4000000000; }",
        "    println($\"{k(F { v: 0.5 })} {j(0.5)}\");",
    );
    let sites = reject("float-negative-wide-generic", &source);
    assert_eq!(codes(&sites), ["E10202", "E10202"], "{sites:?}");
    let control = main_program("    let a = f64(0xFFFFFFFF);\n    let b = f64(-0x7FFFFFFF);\n    println($\"{a} {b}\");");
    assert_eq!(accept_and_run("float-negative-wide-control", &control), "4.29497e+09 -2.14748e+09\n");
}

#[test]
fn should_judge_the_member_read_of_a_generic_call_result_at_its_own_type() {
    let source = generic_program(
        "struct S { a: i32; }\nstruct Hold { v: S; }\nstruct C { v: i32; }
func pick<A, B>(a: A, b: B): B { return b; }
func add<U, V>(c: U, d: V): i32 { return pick(c.v, d).v + 1; }",
        "    println($\"{add(C { v: 1 }, Hold { v: S { a: 2 } })}\");",
    );
    let sites = reject("member-read-call-result", &source);
    assert_eq!(codes(&sites), ["E10222"], "{sites:?}");
    let control = generic_program(
        "struct C { v: i32; }\nstruct K { v: C; }\nfunc id<X>(x: X): X { return x; }
func f<U>(c: U): i32 { return id(c.v).v + 1; }",
        "    println($\"{f(K { v: C { v: 41 } })}\");",
    );
    assert_eq!(accept_and_run("member-read-call-result-control", &control), "42\n");
}

#[test]
fn should_keep_the_capture_rule_for_a_local_named_like_a_module_enum() {
    // A local named `Color` hides the module enum, so a lambda that reads it
    // without listing it reports `E10405`, in a generic `func f<Color>` too.
    let concrete = generic_program(
        "",
        "    let Color: str = \"abc\";\n    let n = ([] () => Color.len())();\n    println($\"{n}\");",
    );
    let sites = reject("enum-name-local-capture", &concrete);
    assert_eq!(codes(&sites), ["E10405"], "{sites:?}");
    let generic = generic_program(
        "func f<Color>(x: Color): usize { let Color: str = \"abc\"; return ([] () => Color.len())(); }",
        "    let n = f(1);",
    );
    let sites = reject("enum-name-local-capture-generic", &generic);
    assert_eq!(codes(&sites), ["E10405"], "{sites:?}");
}

#[test]
fn should_report_a_wide_negated_hex_literal_in_a_float_cast_once() {
    let sites = reject("float-negative-wide-hex", &main_program("    let a = f64(-0x100000000);\n    println($\"{a}\");"));
    assert_eq!(codes(&sites), ["E10202"], "{sites:?}");
}

#[test]
fn should_judge_the_other_operand_of_an_integer_operator_beside_a_rejected_operation() {
    // `y & (x + 1)`: the concrete twin reports `+` at `x`, and `&` still
    // requires an integer at `y`; `+ - * /` stop at the rejected operand.
    let source = generic_program(
        "struct S { v: i32; }
func f<T, U>(x: T, y: U): U { return y & (x + 1); }
func g<T, U>(x: T, y: U): U { return y << (x + 1); }
func h<T, U>(x: T, y: U): U { return y + (x + 1); }",
        "    let a = f(true, S { v: 1 });\n    let b = g(true, S { v: 1 });\n    let c = h(true, S { v: 1 });",
    );
    let sites = reject("integer-operator-dependent", &source);
    let mut at: Vec<&str> = sites.iter().map(|site| site.1.rsplit('/').next().unwrap_or("")).collect();
    at.sort_unstable();
    assert_eq!(codes(&sites), ["E10222"; 5], "{sites:?}");
    assert_eq!(
        at,
        ["main.clo:5:38", "main.clo:5:43", "main.clo:6:38", "main.clo:6:44", "main.clo:7:43"],
        "{sites:?}"
    );
}
