//! Specification tests for the per-instance checks a generic body owes each of
//! its instances.
//!
//! The type stage accepts an operator, a condition, or a member read whose
//! operand is a type parameter or a member read on one: only the substituted
//! type can tell whether the operation is defined. Each instance must then be
//! judged by the same rule the concrete checker applies to the equivalent
//! concrete expression. The oracle of every case is that concrete twin: the
//! generic instance reports the code and message the twin reports, at the
//! operand the twin names, once per written site; an accepted instance builds
//! under the strict C flags and prints what the source says.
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
            "clc-pic-{}-{tag}-{sequence}",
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

/// The `file:line:column` site of the first `needle` in `source`, as the
/// compiler prints it for the scratch file `main.clo`.
fn site(source: &str, needle: &str) -> String {
    let offset = source
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` does not occur in the source"));
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1) + 1;
    format!("main.clo:{line}:{column}")
}

/// Asserts that `source` is rejected with exactly one `code` whose message
/// contains `message`, reported at the first `needle` in the source.
fn reject_once(tag: &str, source: &str, code: &str, message: &str, needle: &str) {
    let sites = reject(tag, source);
    assert_eq!(codes(&sites), [code], "{tag}: {sites:?}");
    assert!(sites[0].0.contains(message), "{tag}: expected `{message}`: {sites:?}");
    let at = site(source, needle);
    assert!(sites[0].1.ends_with(&at), "{tag}: expected the report at {at}: {sites:?}");
}

/// A module with `struct S`, the declarations `decls`, and a `main` holding
/// `body`.
fn program(decls: &str, body: &str) -> String {
    format!(
        "module m;\nimport {{ println }} from std.io;\nstruct S {{ v: i32; }}\n{decls}\nfunc main(): i32 {{\n{body}\n    return 0;\n}}\n"
    )
}

// ---------------------------------------------------------------------------
// Comparisons and the unary `-` and `~` on a type-parameter operand.
//
// `==` and `!=` need operands that support equality, the ordering operators
// need numeric operands, `-` needs a number and `~` an integer. The concrete
// checker reports `E10222` at the operand that lacks the operator; each
// instance reports the same, once per written site.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_equality_when_the_instance_is_a_struct() {
    let source = program(
        "func eq<T>(x: T): bool { return x == 1; }",
        "    println($\"{eq(S { v: 1 })}\");",
    );
    reject_once("cmp-eq-struct", &source, "E10222", "operator '==' is not defined for 'S'", "x == 1");
}

#[test]
fn should_reject_ordering_when_the_instance_is_a_struct() {
    let source = program(
        "func lt<T>(x: T): bool { return x < 1; }",
        "    println($\"{lt(S { v: 1 })}\");",
    );
    reject_once("cmp-lt-struct", &source, "E10222", "operator '<' is not defined for 'S'", "x < 1");
}

#[test]
fn should_reject_equality_of_two_parameters_when_the_instance_is_a_static_str() {
    let source = program(
        "func same<T>(x: T, y: T): bool { return x == y; }",
        "    let r = same(\"a\", \"b\");\n    println($\"{r}\");",
    );
    reject_once(
        "cmp-eq-str",
        &source,
        "E10222",
        "operator '==' is not defined for 'static str'",
        "x == y",
    );
}

#[test]
fn should_reject_negation_when_the_instance_is_a_struct() {
    let source = program(
        "func neg<T>(x: T): T { return -x; }",
        "    let r = neg(S { v: 1 });\n    println($\"{r.v}\");",
    );
    reject_once("unary-neg-struct", &source, "E10222", "operator '-' is not defined for 'S'", "x; }");
}

#[test]
fn should_reject_bitwise_not_when_the_instance_is_a_float() {
    let source = program(
        "func bitNot<T>(x: T): T { return ~x; }",
        "    println($\"{bitNot(1.5)}\");",
    );
    reject_once("unary-not-float", &source, "E10222", "operator '~' is not defined for 'f64'", "x; }");
}

#[test]
fn should_reject_ordering_when_the_instance_is_bool() {
    let source = program(
        "func lt<T>(x: T): bool { return x < 1; }",
        "    println($\"{lt(true)}\");",
    );
    reject_once("cmp-lt-bool", &source, "E10222", "operator '<' is not defined for 'bool'", "x < 1");
}

#[test]
fn should_report_one_comparison_site_once_when_two_instances_reject_it() {
    let source = program(
        "func eq<T>(x: T): bool { return x == 1; }",
        "    println($\"{eq(S { v: 1 })}\");\n    println($\"{eq(S { v: 2 })}\");",
    );
    reject_once("cmp-eq-twice", &source, "E10222", "operator '==' is not defined for 'S'", "x == 1");
}

#[test]
fn should_accept_comparisons_and_unary_operators_when_the_instance_supports_them() {
    let source = program(
        "func eq<T>(x: T): bool { return x == 1; }\n\
         func lt<T>(x: T): bool { return x < 1; }\n\
         func neg<T>(x: T): T { return -x; }\n\
         func bitNot<T>(x: T): T { return ~x; }",
        "    println($\"{eq<i32>(1)} {lt<i32>(1)} {neg<i32>(1)} {bitNot<u32>(1)}\");",
    );
    assert_eq!(accept_and_run("cmp-unary-accepted", &source), "true false -1 4294967294\n");
}

#[test]
fn should_keep_the_concrete_operator_reports() {
    // The concrete twins of the cases above: the oracle the instances follow.
    for (tag, body, message, needle) in [
        ("twin-eq", "    println($\"{S { v: 1 } == 1}\");", "operator '==' is not defined for 'S'", "S { v: 1 } =="),
        ("twin-lt", "    println($\"{S { v: 1 } < 1}\");", "operator '<' is not defined for 'S'", "S { v: 1 } <"),
        ("twin-neg", "    let r = -S { v: 1 };\n    println($\"{r.v}\");", "operator '-' is not defined for 'S'", "S { v: 1 };"),
        ("twin-bitnot", "    println($\"{~1.5}\");", "operator '~' is not defined for 'f64'", "1.5"),
    ] {
        let source = program("", body);
        reject_once(tag, &source, "E10222", message, needle);
    }
}

#[test]
fn should_reject_an_ordering_of_a_negated_member_read_that_does_not_unify() {
    // `-c.v` has the member's type, as the concrete `-w.v` does, so the
    // ordering judges it against the other operand at each instance.
    let source = program(
        "struct W<T> { v: T; }\nfunc f<U>(c: U, n: i32): bool { return -c.v < n; }",
        "    let a: W<u32> = W<u32> { v: 1 };\n    println($\"{f(a, 1)}\");",
    );
    reject_once("cmp-neg-member", &source, "E10200", "cannot convert 'u32' to 'i32' implicitly", "-c.v < n");
}

#[test]
fn should_reject_an_ordering_of_a_shifted_member_read_that_does_not_unify() {
    let source = program(
        "struct W<T> { v: T; }\nfunc f<U>(c: U, n: i32): bool { return (c.v << 1) < n; }",
        "    let a: W<u32> = W<u32> { v: 1 };\n    println($\"{f(a, 1)}\");",
    );
    reject_once("cmp-shift-member", &source, "E10200", "cannot convert 'u32' to 'i32' implicitly", "(c.v << 1) < n");
}

#[test]
fn should_keep_the_comparison_report_beside_a_rejected_shift() {
    // A rejected shift keeps its left operand's type, so the comparison
    // around it is still judged, as in the concrete `(b >> 1) != n`.
    let source = program(
        "func f<T, U>(x: T, y: U): bool { return (x >> 1) != y; }",
        "    println($\"{f(true, 1)}\");",
    );
    let sites = reject("cmp-after-shift", &source);
    assert_eq!(codes(&sites), ["E10222", "E10200"], "{sites:?}");
    assert!(sites[0].0.contains("operator '>>' is not defined for 'bool'"), "{sites:?}");
    assert!(sites[0].1.ends_with(&site(&source, "x >> 1")), "{sites:?}");
    assert!(sites[1].0.contains("cannot convert 'i32' to 'bool' implicitly"), "{sites:?}");
    assert!(sites[1].1.ends_with(&site(&source, "y; }")), "{sites:?}");
}

#[test]
fn should_judge_the_other_operand_of_a_comparison_beside_a_rejected_sum() {
    // A rejected `+` has no type, which every operator takes; the other
    // operand is still judged, as in the concrete `-(s + 1) == s`.
    let source = program(
        "func f<T>(x: T): bool { return -(x + 1) == x; }",
        "    println($\"{f(S { v: 1 })}\");",
    );
    let sites = reject("cmp-beside-sum", &source);
    assert_eq!(codes(&sites), ["E10222", "E10222"], "{sites:?}");
    assert!(sites[0].0.contains("operator '+' is not defined for 'S'"), "{sites:?}");
    assert!(sites[1].0.contains("operator '==' is not defined for 'S'"), "{sites:?}");
    assert!(sites[1].1.ends_with(&site(&source, "x; }")), "{sites:?}");
}

#[test]
fn should_keep_the_concrete_reports_around_member_and_shift_operands() {
    let member = program(
        "struct W<T> { v: T; }",
        "    let w: W<u32> = W<u32> { v: 1 };\n    let n: i32 = 1;\n    println($\"{-w.v < n}\");",
    );
    reject_once("twin-neg-member", &member, "E10200", "cannot convert 'u32' to 'i32' implicitly", "-w.v < n");
    let shift = program("", "    let b: bool = true;\n    let n: i32 = 1;\n    println($\"{(b >> 1) != n}\");");
    let sites = reject("twin-after-shift", &shift);
    assert_eq!(codes(&sites), ["E10222", "E10200"], "{sites:?}");
    let sum = program("", "    let s = S { v: 1 };\n    println($\"{-(s + 1) == s}\");");
    let sites = reject("twin-beside-sum", &sum);
    assert_eq!(codes(&sites), ["E10222", "E10222"], "{sites:?}");
    assert!(sites[1].0.contains("operator '==' is not defined for 'S'"), "{sites:?}");
}

#[test]
fn should_reject_a_bool_instance_compared_with_a_literal_through_a_negated_member_read() {
    // `-c.v` has the member's type, so the literal beside it is judged
    // against that type, as in the concrete `-w.v == 1`.
    let source = program(
        "struct W<T> { v: T; }\nfunc g<U>(c: U): bool { return -c.v == 1; }",
        "    let a: W<bool> = W<bool> { v: true };\n    println($\"{g(a)}\");",
    );
    let sites = reject("cmp-neg-member-literal", &source);
    assert_eq!(codes(&sites), ["E10222", "E10200"], "{sites:?}");
    assert!(sites[0].0.contains("operator '-' is not defined for 'bool'"), "{sites:?}");
    assert!(sites[1].0.contains("cannot convert 'i32' to 'bool' implicitly"), "{sites:?}");
    assert!(sites[1].1.ends_with(&site(&source, "1; }")), "{sites:?}");
}

// ---------------------------------------------------------------------------
// Arithmetic whose operands resolve to numbers of different kinds.
//
// `+ - * /` unify their numeric operands and `% & | ^` unify their integer
// operands; a pair that does not unify reports `E10200` at the left operand,
// naming the left and the right type. Shifts keep their integer-only rule. A
// same-kind instance stays accepted, and a literal takes the instance's type.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_mixed_sign_arithmetic_when_a_parameter_meets_a_signed_operand() {
    let source = program(
        "func g<T>(x: T, n: i32): bool { return x + n > 0; }",
        "    let u: u32 = 3;\n    println($\"{g(u, -5)}\");",
    );
    reject_once("num-mixed-sign", &source, "E10200", "cannot convert 'u32' to 'i32' implicitly", "x + n");
}

#[test]
fn should_reject_float_and_integer_parameters_in_one_operation() {
    let source = program(
        "func add<T, U>(x: T, y: U): T { return x + y; }",
        "    let a: f64 = 1.5;\n    let b: i32 = 2;\n    println($\"{add(a, b)}\");",
    );
    reject_once("num-float-int", &source, "E10200", "cannot convert 'f64' to 'i32' implicitly", "x + y");
}

#[test]
fn should_reject_a_remainder_whose_integer_operands_differ_in_sign() {
    let source = program(
        "func rem<T>(x: T, n: i32): T { return x % n; }",
        "    let u: u32 = 7;\n    println($\"{rem(u, 2)}\");",
    );
    reject_once("num-rem-sign", &source, "E10200", "cannot convert 'u32' to 'i32' implicitly", "x % n");
}

#[test]
fn should_accept_same_kind_arithmetic_and_a_literal_at_the_instance_type() {
    let source = program(
        "func same<T>(x: T, y: T): T { return x + y; }\nfunc plus<T>(x: T): T { return x + 1; }",
        "    println($\"{same<u32>(1, 2)} {plus<u8>(1)}\");",
    );
    assert_eq!(accept_and_run("num-same-kind", &source), "3 2\n");
}

#[test]
fn should_keep_the_concrete_mixed_arithmetic_reports() {
    for (tag, body, message, needle) in [
        (
            "twin-mixed-sign",
            "    let u: u32 = 3;\n    let n: i32 = -5;\n    println($\"{u + n > 0}\");",
            "cannot convert 'u32' to 'i32' implicitly",
            "u + n",
        ),
        (
            "twin-rem-sign",
            "    let u: u32 = 7;\n    let n: i32 = 2;\n    let r: u32 = u % n;\n    println($\"{r}\");",
            "cannot convert 'u32' to 'i32' implicitly",
            "u % n",
        ),
    ] {
        let source = program("", body);
        reject_once(tag, &source, "E10200", message, needle);
    }
}

// ---------------------------------------------------------------------------
// One report after a rejected operation.
//
// An operation the instance rejects has no type, so a literal compared with
// it adds no `E10200` of its own, exactly as `(true + 1) == 2` reports only
// the operator. A rejected shift keeps its left operand's type, so a literal
// compared with it is still judged against that type.
// ---------------------------------------------------------------------------

#[test]
fn should_report_only_the_operator_when_a_literal_is_compared_with_a_rejected_operation() {
    let source = program(
        "func f<T>(x: T): bool { return (x + 1) == 2; }",
        "    println($\"{f(true)}\");",
    );
    reject_once("dup-direct", &source, "E10222", "operator '+' is not defined for 'bool'", "x + 1");
}

#[test]
fn should_report_only_the_operator_when_a_literal_is_compared_with_a_negated_rejected_operation() {
    let source = program(
        "func f<T>(x: T): bool { return -(x + 1) == 2; }",
        "    println($\"{f(true)}\");",
    );
    reject_once("dup-negated", &source, "E10222", "operator '+' is not defined for 'bool'", "x + 1");
}

#[test]
fn should_report_the_rejected_instance_only_when_another_instance_is_valid() {
    let source = program(
        "func f<T>(x: T): bool { return (x + 1) == 2; }",
        "    println($\"{f(true)}\");\n    println($\"{f(1)}\");",
    );
    reject_once("dup-two-instances", &source, "E10222", "operator '+' is not defined for 'bool'", "x + 1");
}

#[test]
fn should_keep_the_literal_fit_report_beside_a_rejected_shift() {
    let source = program(
        "func f<T, U>(x: T, y: U): bool { return (x << y) == 300; }",
        "    let a: u8 = 1;\n    println($\"{f(a, true)}\");",
    );
    let sites = reject("dup-shift-fit", &source);
    assert_eq!(codes(&sites), ["E10222", "E10202"], "{sites:?}");
    assert!(sites[0].0.contains("operator '<<' is not defined for 'bool'"), "{sites:?}");
    assert!(sites[0].1.ends_with(&site(&source, "y) == 300")), "{sites:?}");
    assert!(sites[1].0.contains("literal does not fit 'u8'"), "{sites:?}");
    assert!(sites[1].1.ends_with(&site(&source, "300")), "{sites:?}");
}

#[test]
fn should_keep_the_bool_pairing_report_beside_a_rejected_shift() {
    let source = program(
        "func f<T>(x: T, n: i32): bool { return (x << n) == 1; }",
        "    println($\"{f(true, 1)}\");",
    );
    let sites = reject("dup-shift-bool", &source);
    assert_eq!(codes(&sites), ["E10222", "E10200"], "{sites:?}");
    assert!(sites[0].0.contains("operator '<<' is not defined for 'bool'"), "{sites:?}");
    assert!(sites[0].1.ends_with(&site(&source, "x << n")), "{sites:?}");
    assert!(sites[1].0.contains("cannot convert 'i32' to 'bool' implicitly"), "{sites:?}");
    assert!(sites[1].1.ends_with(&site(&source, "1; }")), "{sites:?}");
}

#[test]
fn should_keep_the_concrete_reports_after_a_rejected_operation() {
    let accepted = program("", "    println($\"{(1 + 1) == 2}\");");
    assert_eq!(accept_and_run("twin-valid-sum", &accepted), "true\n");
    let rejected = program("", "    println($\"{(true + 1) == 2}\");");
    reject_once("twin-rejected-sum", &rejected, "E10222", "operator '+' is not defined for 'bool'", "true + 1");
}

#[test]
fn should_keep_the_literal_fit_report_beside_an_operation_rejected_without_a_type() {
    // A rejected `+` has no type, so the literal beside it keeps its own
    // `i32`, which `3000000000` does not fit, as in the concrete
    // `(b + 1) == 3000000000`.
    for (tag, call, ty) in [("fit-beside-sum-bool", "f(true)", "bool"), ("fit-beside-sum-struct", "f(S { v: 1 })", "S")] {
        let source = program(
            "func f<T>(x: T): bool { return (x + 1) == 3000000000; }",
            &format!("    println($\"{{{call}}}\");"),
        );
        let sites = reject(tag, &source);
        assert_eq!(codes(&sites), ["E10222", "E10202"], "{tag}: {sites:?}");
        assert!(sites[0].0.contains(&format!("operator '+' is not defined for '{ty}'")), "{tag}: {sites:?}");
        assert!(sites[1].0.contains("literal does not fit 'i32'"), "{tag}: {sites:?}");
        assert!(sites[1].1.ends_with(&site(&source, "3000000000")), "{tag}: {sites:?}");
    }
    let twin = program("", "    let b: bool = true;\n    println($\"{(b + 1) == 3000000000}\");");
    let sites = reject("twin-fit-beside-sum", &twin);
    assert_eq!(codes(&sites), ["E10222", "E10202"], "{sites:?}");
}

#[test]
fn should_let_a_hex_literal_use_its_full_width_beside_an_operation_rejected_without_a_type() {
    // A hex literal's default type admits the full unsigned 32 bits, so
    // `0xFFFFFFFF` beside a rejected `+` fits, as in the concrete
    // `(b + 1) == 0xFFFFFFFF`; a wider one still does not.
    let fits = program(
        "func f<T>(x: T): bool { return (x + 1) == 0xFFFFFFFF; }",
        "    println($\"{f(true)}\");",
    );
    reject_once("hex-beside-sum", &fits, "E10222", "operator '+' is not defined for 'bool'", "x + 1");
    let wide = program(
        "func f<T>(x: T): bool { return (x + 1) == 0x100000000; }",
        "    println($\"{f(true)}\");",
    );
    assert_eq!(codes(&reject("hex-wide-beside-sum", &wide)), ["E10222", "E10202"]);
    let twin = program("", "    let b: bool = true;\n    println($\"{(b + 1) == 0xFFFFFFFF}\");");
    assert_eq!(codes(&reject("twin-hex-beside-sum", &twin)), ["E10222"]);
}

// ---------------------------------------------------------------------------
// Conditions on a type-parameter value or a member read on one.
//
// Every condition position (`if`, `while`, `do … while`, `for`, the operands
// of `&&` and `||`, the operand of `!`, the condition of `?:`, and the
// `assert` condition) needs a `bool`. The concrete checker reports `E10218`
// at the condition operand; each instance reports the same, once per site.
// ---------------------------------------------------------------------------

/// A module with `struct S { v: i32; }`, `struct B { v: bool; }`, the
/// declaration `decl`, and a `main` that prints `call`.
fn condition_program(decl: &str, call: &str) -> String {
    program(&format!("struct B {{ v: bool; }}\n{decl}"), &format!("    println($\"{{{call}}}\");"))
}

#[test]
fn should_reject_an_if_condition_when_the_instance_is_not_bool() {
    let source = condition_program("func g<U>(c: U): bool { if (c) { return true; } return false; }", "g(1)");
    reject_once("cond-if", &source, "E10218", "condition must be 'bool'", "c) {");
}

#[test]
fn should_reject_a_logical_operand_when_the_instance_is_not_bool() {
    let source = condition_program("func f<U>(c: U, b: bool): bool { return c && b; }", "f(1, true)");
    reject_once("cond-and", &source, "E10218", "condition must be 'bool'", "c && b");
}

#[test]
fn should_reject_a_member_read_condition_when_the_member_is_not_bool() {
    let source = condition_program(
        "func h<U>(c: U): bool { if (c.v) { return true; } return false; }",
        "h(S { v: 1 })",
    );
    reject_once("cond-member", &source, "E10218", "condition must be 'bool'", "c.v)");
}

#[test]
fn should_reject_a_negated_condition_when_the_instance_is_not_bool() {
    let source = condition_program("func not<U>(c: U): bool { return !c; }", "not(1)");
    reject_once("cond-not", &source, "E10218", "condition must be 'bool'", "c; }");
}

#[test]
fn should_reject_a_conditional_operator_condition_when_the_instance_is_not_bool() {
    let source = condition_program("func k<T>(c: T): i32 { return c ? 1 : 2; }", "k(1)");
    reject_once("cond-ternary", &source, "E10218", "condition must be 'bool'", "c ? 1");
}

#[test]
fn should_reject_loop_and_assert_conditions_when_the_instance_is_not_bool() {
    for (tag, decl, needle) in [
        ("cond-while", "func w<T>(c: T): i32 { while (c) { return 7; } return 0; }", "c) {"),
        (
            "cond-do",
            "func w<T>(c: T): i32 { let n = 0; do { n = n + 1; if (n == 2) { return n; } } while (c); return n; }",
            "c); return",
        ),
        ("cond-for", "func w<T>(c: T): i32 { for (; c;) { return 7; } return 0; }", "c;)"),
        ("cond-assert", "func w<T>(c: T): i32 { assert(c, \"m\"); return 7; }", "c, \"m\""),
    ] {
        let source = condition_program(decl, "w(1)");
        reject_once(tag, &source, "E10218", "condition must be 'bool'", needle);
    }
}

#[test]
fn should_accept_every_condition_position_when_the_instance_is_bool() {
    let source = condition_program(
        "func g<U>(c: U): bool { if (c) { return true; } return false; }\n\
         func h<U>(c: U): bool { if (c.v) { return true; } return false; }\n\
         func f<U>(c: U, b: bool): bool { return c && b; }\n\
         func not<U>(c: U): bool { return !c; }\n\
         func k<T>(c: T): i32 { return c ? 1 : 2; }\n\
         func w<T>(c: T): i32 { while (c) { return 7; } return 0; }\n\
         func d<T>(c: T): i32 { let n = 0; do { n = n + 1; if (n == 2) { return n; } } while (c); return n; }\n\
         func fo<T>(c: T): i32 { for (; c;) { return 7; } return 0; }\n\
         func a<T>(c: T): i32 { assert(c, \"m\"); return 7; }",
        "g(true)} {h(B { v: true })} {f(true, true)} {not(true)} {k(true)} {w(true)} {d(true)} {fo(true)} {a(true)",
    );
    assert_eq!(accept_and_run("cond-accepted", &source), "true true true false 1 7 2 7 7\n");
}

#[test]
fn should_report_one_condition_site_once_and_accept_its_bool_instance() {
    let source = condition_program(
        "func g<U>(c: U): bool { if (c) { return true; } return false; }",
        "g(1)} {g(2)} {g(true)",
    );
    reject_once("cond-twice", &source, "E10218", "condition must be 'bool'", "c) {");
}

#[test]
fn should_keep_the_concrete_condition_reports() {
    for (tag, body, needle) in [
        ("twin-if", "    let c: i32 = 1;\n    if (c) { return 1; }", "c) {"),
        ("twin-and", "    let c: i32 = 1;\n    let b: bool = true;\n    println($\"{c && b}\");", "c && b"),
        ("twin-not", "    let c: i32 = 1;\n    println($\"{!c}\");", "c}"),
        ("twin-while", "    let c: i32 = 1;\n    while (c) { return 2; }", "c) {"),
    ] {
        let source = program("", body);
        reject_once(tag, &source, "E10218", "condition must be 'bool'", needle);
    }
}

#[test]
fn should_reject_a_condition_on_a_generic_operation_result_that_the_instance_accepts() {
    // An arithmetic or bitwise result is a number, never a `bool`, so the
    // concrete `if (a + b)` reports at the condition however the operand
    // types unify.
    for (tag, decl, needle) in [
        ("cond-sum", "func g<T, U>(x: T, y: U): i32 { if (x + y) { return 1; } return 0; }", "x + y"),
        ("cond-and-bits", "func g<T, U>(x: T, y: U): i32 { while (x & y) { return 1; } return 0; }", "x & y"),
        ("cond-not-product", "func g<T, U>(x: T, y: U): i32 { if (!(x * y)) { return 1; } return 0; }", "(x * y)"),
    ] {
        let source = condition_program(decl, "g(3, 4)");
        reject_once(tag, &source, "E10218", "condition must be 'bool'", needle);
    }
}

#[test]
fn should_judge_a_condition_on_a_rejected_shift_by_its_left_type() {
    // A rejected shift keeps its left operand's type: a `bool` left side is
    // a valid condition after the operator report, a struct is not.
    let boolean = condition_program("func g<T>(x: T, n: i32): i32 { if (x << n) { return 1; } return 0; }", "g(true, 1)");
    reject_once("cond-shift-bool", &boolean, "E10222", "operator '<<' is not defined for 'bool'", "x << n");
    let structure = condition_program("func g<T>(x: T, n: i32): i32 { if (x << n) { return 1; } return 0; }", "g(S { v: 1 }, 1)");
    assert_eq!(codes(&reject("cond-shift-struct", &structure)), ["E10222", "E10218"]);
}

#[test]
fn should_keep_the_concrete_reports_for_conditions_on_operation_results() {
    let sum = program("", "    let x: i32 = 3;\n    let y: i32 = 4;\n    if (x + y) { return 1; }");
    reject_once("twin-cond-sum", &sum, "E10218", "condition must be 'bool'", "x + y");
    let shift = program("", "    let b: bool = true;\n    let n: i32 = 1;\n    if (b << n) { return 1; }");
    assert_eq!(codes(&reject("twin-cond-shift", &shift)), ["E10222"]);
}

// ---------------------------------------------------------------------------
// A member read through a local that holds a member of a type-parameter
// value.
//
// An inferred local takes its type from its initializer, so `let d = c.v;`
// gives `d` the type of `c.v` at each instance, and a later `d.v` or `(d).v`
// is judged on that type, exactly as the concrete `let d = w.v; d.v`. A later
// assignment does not change the binding's type.
// ---------------------------------------------------------------------------

/// A module with `struct W<T> { v: T; }`, the declaration `decl`, and a
/// `main` holding `body`.
fn local_program(decl: &str, body: &str) -> String {
    program(&format!("struct W<T> {{ v: T; }}\n{decl}"), body)
}

#[test]
fn should_reject_a_member_read_through_a_local_whose_type_has_no_such_member() {
    let source = local_program(
        "func g<U>(c: U): i32 { let d = c.v; return d.v; }",
        "    println($\"{g(W<i32> { v: 1 })}\");",
    );
    reject_once("local-missing", &source, "E10212", "'v' is not a member of 'i32'", "d.v;");
}

#[test]
fn should_report_a_member_read_through_a_local_once_for_two_instances() {
    let source = local_program(
        "func g<U>(c: U): i32 { let d = c.v; return d.v; }",
        "    println($\"{g(W<i32> { v: 1 })}\");\n    println($\"{g(W<i32> { v: 2 })}\");",
    );
    reject_once("local-twice", &source, "E10212", "'v' is not a member of 'i32'", "d.v;");
}

#[test]
fn should_reject_a_postfix_member_read_through_a_local() {
    let source = local_program(
        "func g<U>(c: U): i32 { let d = c.v; return (d).v; }",
        "    println($\"{g(W<i32> { v: 1 })}\");",
    );
    reject_once("local-postfix", &source, "E10212", "'v' is not a member of 'i32'", "(d).v");
}

#[test]
fn should_keep_the_initializer_type_after_a_same_type_assignment() {
    let source = local_program(
        "struct P { v: i32; w: i32; }\nfunc g<U>(c: U, b: bool): i32 { let d = c.v; if (b) { d = c.w; } return d.v; }",
        "    println($\"{g(P { v: 1, w: 2 }, true)}\");",
    );
    reject_once("local-assign-same", &source, "E10212", "'v' is not a member of 'i32'", "d.v;");
}

#[test]
fn should_not_report_a_member_the_initializer_type_has_after_a_different_assignment() {
    // The initializer defines the binding's type: an assignment of another
    // type in an untaken branch does not make `d.v` a missing member. This
    // case pins only that no such report is added.
    let source = local_program(
        "struct P { v: W<i32>; w: i32; }\nfunc g<U>(c: U, b: bool): i32 { let d = c.v; if (b) { d = c.w; } return d.v; }",
        "    println($\"{g(P { v: W<i32> { v: 1 }, w: 2 }, false)}\");",
    );
    let (_scratch, run, _c_path) = compile_within("local-assign-other", &source, COMPILER_TIMEOUT);
    let sites = run.error_sites();
    assert!(
        !sites.iter().any(|(line, location)| line.contains("E10212") && location.ends_with(&site(&source, "d.v;"))),
        "no missing-member report at `d.v`: {sites:?}"
    );
}

#[test]
fn should_keep_the_concrete_report_for_a_member_read_through_a_local() {
    let source = local_program(
        "",
        "    let w: W<i32> = W<i32> { v: 1 };\n    let d = w.v;\n    println($\"{d.v}\");",
    );
    reject_once("twin-local-missing", &source, "E10212", "'v' is not a member of 'i32'", "d.v}");
}

#[test]
fn should_accept_a_dot_call_through_a_local_that_holds_an_opaque_member() {
    // A dot call names a function, not a member, so a call on the local adds
    // no missing-member report, as in the concrete `let d = n.w; d.twice()`.
    let source = local_program(
        "struct N { v: W<i32>; w: u32; }\n\
         func twice(x: u32): u32 { return x * 2; }\n\
         func g<U>(c: U): u32 { let d = c.w; return d.twice(); }",
        "    let n = N { v: W<i32> { v: 4 }, w: 9 };\n    println($\"{g(n)}\");",
    );
    assert_eq!(accept_and_run("local-dot-call", &source), "18\n");
    // On a member read through the local the call is checked in the front
    // end only: a struct-typed local does not build yet.
    let member = local_program(
        "struct N { v: W<i32>; w: u32; }\n\
         func inc(x: i32): i32 { return x + 1; }\n\
         func h<U>(c: U): i32 { let d = c.v; return d.v.inc(); }",
        "    let n = N { v: W<i32> { v: 4 }, w: 9 };\n    println($\"{h(n)}\");",
    );
    let (_scratch, run, _c_path) = compile_within("local-member-dot-call", &member, COMPILER_TIMEOUT);
    assert_accepted("local-member-dot-call", &run);
}

// ---------------------------------------------------------------------------
// Member paths through `unsafe` and index steps, and dot calls on a member
// read of a type-parameter value.
//
// The instance walks the whole path from the substituted base. An `unsafe`
// wrapper covers only the access it wraps, an index step yields the element,
// and a missing member is reported before a raw step's `unsafe` gate. A dot
// call on such a path keeps the concrete lookup: a field wins, then a
// function candidate; a non-callable field reports `E10309` and a name with no
// candidate reports `E10212`.
// ---------------------------------------------------------------------------

/// A module with path fixtures, the declarations `decl`, and a `main` that
/// builds them and prints `call`.
fn path_program(decl: &str, call: &str) -> String {
    program(
        &format!(
            "struct W<T> {{ v: T; }}\nstruct R {{ v: raw W<i32>; }}\nstruct A {{ v: W<i32>[2]; }}\nstruct H {{ v: W<i32>; }}\n{decl}"
        ),
        &format!(
            "    let w = W<i32> {{ v: 7 }};\n    let r = R {{ v: unsafe raw W<i32>(&w) }};\n    let a = A {{ v: [W<i32> {{ v: 1 }}, W<i32> {{ v: 2 }}] }};\n    let h = H {{ v: W<i32> {{ v: 1 }} }};\n    println($\"{{{call}}}\");"
        ),
    )
}

/// Compiles several source files, the first being the entry module, and
/// returns the scratch directory, the compiler run, and the C path.
fn compile_files_within(tag: &str, files: &[(&str, &str)]) -> (ScratchDir, Run, PathBuf) {
    let scratch = ScratchDir::new(tag);
    let c_path = scratch.path().join("out.c");
    let mut command = args(&["--profile", "host", "-o", &c_path.display().to_string()]);
    for (name, text) in files {
        command.push(scratch.write(name, text).display().to_string());
    }
    let run = run_bounded(tag, Path::new(env!("CARGO_BIN_EXE_clc")), &command, &[], COMPILER_TIMEOUT);
    (scratch, run, c_path)
}

#[test]
fn should_reject_a_dereference_outside_the_unsafe_wrapper() {
    let source = path_program("func g<U>(c: U): i32 { return (unsafe c.v).v; }", "g(r)");
    reject_once("path-unsafe-outer", &source, "E10600", "requires 'unsafe'", "(unsafe c.v).v");
}

#[test]
fn should_reject_a_raw_step_without_unsafe() {
    let source = path_program("func g<U>(c: U): i32 { return c.v.v; }", "g(r)");
    reject_once("path-raw-bare", &source, "E10600", "requires 'unsafe'", "c.v.v");
}

#[test]
fn should_accept_a_raw_step_inside_unsafe() {
    let source = path_program("func g<U>(c: U): i32 { return unsafe c.v.v; }", "g(r)");
    assert_eq!(accept_and_run("path-raw-unsafe", &source), "7\n");
}

#[test]
fn should_report_a_missing_member_before_the_unsafe_gate() {
    let source = path_program("func g<U>(c: U): i32 { return (unsafe c.v).w; }", "g(r)");
    reject_once("path-unsafe-missing", &source, "E10212", "'w' is not a member of 'raw W<i32>'", "(unsafe c.v).w");
}

#[test]
fn should_reject_a_missing_member_after_an_index_step() {
    let source = path_program("func g<U>(c: U): i32 { return c.v[1].w; }", "g(a)");
    reject_once("path-index-missing", &source, "E10212", "'w' is not a member of 'W<i32>'", "c.v[1].w");
}

#[test]
fn should_accept_a_member_after_an_index_step_at_its_own_type() {
    let source = path_program("func g<U>(c: U): i32 { return c.v[1].v; }", "g(a)");
    assert_eq!(accept_and_run("path-index-member", &source), "2\n");
}

#[test]
fn should_reject_a_dot_call_with_no_candidate_on_a_member_read() {
    let qualified = path_program("func g<U>(c: U): i32 { return c.v.missing(); }", "g(h)");
    reject_once("call-missing", &qualified, "E10212", "'missing' is not a member of 'W<i32>'", "c.v.missing");
    let postfix = path_program("func g<U>(c: U): i32 { return (c.v).missing(); }", "g(h)");
    reject_once("call-missing-postfix", &postfix, "E10212", "'missing' is not a member of 'W<i32>'", "(c.v).missing");
}

#[test]
fn should_reject_a_dot_call_on_a_non_callable_field_even_beside_a_free_function() {
    let source = path_program(
        "func v(w: W<i32>): i32 { return w.v; }\nfunc g<U>(c: U): i32 { return c.v.v(); }",
        "g(h)",
    );
    reject_once("call-field-wins", &source, "E10309", "value of type 'i32' is not callable", "c.v.v()");
}

#[test]
fn should_not_reject_a_dot_call_to_a_function_exported_by_the_receiver_module() {
    let module = "module wmod;\nexport struct W { n: i32; }\nexport func get(w: W): i32 { return w.n; }\n";
    let generic = "module m;\nimport { println } from std.io;\nimport { W } from wmod;\nstruct H { v: W; }\nfunc g<U>(c: U): i32 { return c.v.get(); }\nfunc main(): i32 {\n    let h = H { v: W { n: 7 } };\n    println($\"{g(h)}\");\n    return 0;\n}\n";
    let (_scratch, run, _c_path) = compile_files_within("call-receiver-module", &[("main.clo", generic), ("wmod.clo", module)]);
    assert_accepted("call-receiver-module", &run);
    let twin = "module m;\nimport { println } from std.io;\nimport { W } from wmod;\nstruct H { v: W; }\nfunc main(): i32 {\n    let h = H { v: W { n: 7 } };\n    println($\"{h.v.get()}\");\n    return 0;\n}\n";
    let (scratch, run, c_path) = compile_files_within("twin-receiver-module", &[("main.clo", twin), ("wmod.clo", module)]);
    assert_accepted("twin-receiver-module", &run);
    assert_eq!(build_and_run("twin-receiver-module", &scratch, &c_path), "7\n");
}

#[test]
fn should_keep_the_concrete_path_and_dot_call_reports() {
    let cases = [
        ("twin-unsafe-outer", "(unsafe r.v).v", "E10600", "requires 'unsafe'"),
        ("twin-index-missing", "a.v[1].w", "E10212", "'w' is not a member of 'W'"),
        ("twin-call-missing", "h.v.missing()", "E10212", "'missing' is not a member of 'W<i32>'"),
        ("twin-field-wins", "h.v.v()", "E10309", "value of type 'i32' is not callable"),
    ];
    for (tag, expr, code, message) in cases {
        let source = path_program("func v(w: W<i32>): i32 { return w.v; }", expr);
        let sites = reject(tag, &source);
        assert_eq!(codes(&sites), [code], "{tag}: {sites:?}");
        assert!(sites[0].0.contains(message), "{tag}: {sites:?}");
    }
    let index = path_program("", "a.v[1].v");
    assert_eq!(accept_and_run("twin-index-member", &index), "2\n");
}

#[test]
fn should_reject_an_index_step_on_a_value_that_has_no_index() {
    let source = path_program("func g<U>(c: U): i32 { return c.v[1].v; }", "g(h)");
    reject_once("path-index-none", &source, "E10209", "type 'W<i32>' cannot be indexed", "c.v[1]");
}

#[test]
fn should_reject_a_constant_index_past_the_row_extent() {
    let source = path_program("func g<U>(c: U): i32 { return c.v[5].v; }", "g(a)");
    reject_once("path-index-range", &source, "E10216", "index 5 is out of range for 'W<i32>[2]'", "5].v");
}

#[test]
fn should_report_pointer_arithmetic_for_a_raw_index_outside_unsafe() {
    let source = program(
        "struct P { p: raw i32; }\nfunc g<U>(c: U): i32 { return c.p[1]; }",
        "    let xs: i32[2] = [5, 6];\n    let p = P { p: unsafe raw i32(&xs[0]) };\n    println($\"{g(p)}\");",
    );
    reject_once("path-raw-index", &source, "E10602", "pointer arithmetic requires 'unsafe'", "c.p[1]");
}

#[test]
fn should_report_a_later_missing_member_instead_of_an_earlier_unsafe_gate() {
    let source = path_program("func g<U>(c: U): i32 { return c.v.v.w; }", "g(r)");
    reject_once("path-gate-then-missing", &source, "E10212", "'w' is not a member of 'i32'", "c.v.v.w");
}

#[test]
fn should_judge_an_operand_wrapped_in_unsafe_at_the_member_type() {
    let source = program(
        "struct W<T> { v: T; }\nfunc g<U>(c: U, n: i32): i32 { return unsafe c.v.v + n; }",
        "    let w = W<u32> { v: 4 };\n    let c = W<raw W<u32>> { v: unsafe raw W<u32>(&w) };\n    println($\"{g(c, 1)}\");",
    );
    reject_once("path-unsafe-operand", &source, "E10200", "cannot convert 'u32' to 'i32' implicitly", "unsafe c.v.v + n");
}

#[test]
fn should_judge_a_destination_value_wrapped_in_unsafe_at_the_member_type() {
    let source = program(
        "struct W<T> { v: T; }\nfunc g<U>(c: U): i32 { let z: i32 = unsafe c.v.v; return z; }",
        "    let w = W<u32> { v: 4 };\n    let c = W<raw W<u32>> { v: unsafe raw W<u32>(&w) };\n    println($\"{g(c)}\");",
    );
    reject_once("path-unsafe-destination", &source, "E10200", "cannot convert 'u32' to 'i32' implicitly", "unsafe c.v.v; return");
}

#[test]
fn should_report_a_missing_member_after_an_out_of_range_index() {
    let source = program(
        "struct W<T> { v: T; }\nfunc g<U>(c: U): i32 { return c.v[5].v; }",
        "    let c = W<i32[2]> { v: [1, 2] };\n    println($\"{g(c)}\");",
    );
    let sites = reject("path-range-then-missing", &source);
    assert_eq!(codes(&sites), ["E10216", "E10212"], "{sites:?}");
    assert!(sites[1].0.contains("'v' is not a member of 'i32'"), "{sites:?}");
}

// ---------------------------------------------------------------------------
// Arithmetic between a member read on a type-parameter value and an integer
// literal.
//
// Beside a float member the literal keeps its own `i32`, and `f64` with `i32`
// does not unify, so the instance reports the concrete `E10200` at the left
// operand. A literal that does not fit `i32` keeps its sole fit report. An
// integer member takes the literal as before.
// ---------------------------------------------------------------------------

/// A module with float, integer, and byte holders, the declaration `decl`,
/// and a `main` that prints `call`.
fn member_literal_program(decl: &str, call: &str) -> String {
    program(
        &format!("struct F {{ v: f64; }}\nstruct I {{ v: i32; }}\nstruct U8 {{ v: u8; }}\n{decl}"),
        &format!("    println($\"{{{call}}}\");"),
    )
}

#[test]
fn should_reject_a_float_member_plus_an_integer_literal() {
    let source = member_literal_program(
        "func gt<U>(c: U): bool { return c.v + 4 > c.v; }",
        "gt(F { v: 2147483646.0 })",
    );
    reject_once("member-literal-float", &source, "E10200", "cannot convert 'f64' to 'i32' implicitly", "c.v + 4");
}

#[test]
fn should_accept_an_integer_member_minus_a_literal() {
    let source = member_literal_program("func lt<U>(c: U): bool { return c.v - 4 < c.v; }", "lt(I { v: 9 })");
    assert_eq!(accept_and_run("member-literal-int", &source), "true\n");
}

#[test]
fn should_keep_the_fit_report_of_a_literal_beside_a_narrow_member() {
    let source = member_literal_program("func p<U>(c: U): i32 { return i32(c.v + 300); }", "p(U8 { v: 1 })");
    reject_once("member-literal-u8", &source, "E10202", "literal does not fit 'u8'", "300");
}

#[test]
fn should_keep_only_the_fit_report_of_a_wide_literal_beside_a_float_member() {
    let source = member_literal_program(
        "func gt<U>(c: U): bool { return c.v + 4000000000 > c.v; }",
        "gt(F { v: 0.5 })",
    );
    reject_once("member-literal-wide", &source, "E10202", "literal does not fit 'i32'", "4000000000");
}

#[test]
fn should_keep_the_concrete_report_for_a_float_member_plus_a_literal() {
    let source = member_literal_program("", "F { v: 2.5 }.v + 4 > 1.0");
    let sites = reject("twin-member-literal-float", &source);
    assert_eq!(codes(&sites), ["E10200"], "{sites:?}");
    assert!(sites[0].0.contains("cannot convert 'f64' to 'i32' implicitly"), "{sites:?}");
}

#[test]
fn should_reject_arithmetic_on_a_negated_float_member_read() {
    // `-c.v` has the member's type, so `-c.v + 4` pairs a float with an
    // `i32`, as in the concrete `-w.v + 4`.
    let source = member_literal_program("func h<U>(c: U): i32 { return -c.v + 4; }", "h(F { v: 2.5 })");
    reject_once("member-literal-negated", &source, "E10200", "cannot convert 'f64' to 'i32' implicitly", "-c.v + 4");
}

#[test]
fn should_let_a_hex_literal_use_its_full_width_beside_a_float_member() {
    let source = member_literal_program(
        "func gt<U>(c: U): bool { return c.v - 0x80000000 > c.v; }",
        "gt(F { v: 2.5 })",
    );
    reject_once("member-literal-hex", &source, "E10200", "cannot convert 'f64' to 'i32' implicitly", "c.v - 0x80000000");
}
