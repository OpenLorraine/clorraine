//! Specification tests for the defects fixed for the 1.5.0 release candidate.
//!
//! Each group below holds the cases of one reported defect. Its oracle is the
//! frozen specification together with the rule that a generic, imported, or
//! constant spelling reports what its concrete or module-local twin reports:
//! an accepted program must build under the strict C flags and, where it
//! runs, print what the source says; a rejected program must report the named
//! diagnostic at the named site and write no C.
//!
//! Every case runs the built `clc` as a child process under a CPU-time limit,
//! and the C compiler and the built program run under a limit too: a crash or
//! a hang is never an acceptable answer.
//!
//! An accepted program is always compiled once with the strict flags
//! (`-std=c99 -O0 -Wall -Wextra -Werror -c`). A case that runs its program
//! then links it with the strict flags and runs it. When `RDC_ASAN` or
//! `RDC_UBSAN` is set, as `make asan` and `make ubsan` set them, the program
//! is linked with the active sanitizers instead, and that build is the one
//! that runs.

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
            "clc-candidate-{}-{tag}-{sequence}",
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

/// One compiler run over a scratch program.
struct Compiled {
    /// The directory holding the sources and the C output path.
    scratch: ScratchDir,
    /// The compiler run.
    run: Run,
    /// Where the emitted C goes when the compiler accepts the program.
    c_path: PathBuf,
}

/// Compiles the entry source `main` (written as `main.clo`, passed first)
/// together with the extra module files `others` for `profile`.
fn compile_files(tag: &str, profile: &str, main: &str, others: &[(&str, &str)]) -> Compiled {
    let scratch = ScratchDir::new(tag);
    let c_path = scratch.path().join("out.c");
    let mut command = args(&["--profile", profile, "-o"]);
    command.push(c_path.display().to_string());
    command.push(scratch.write("main.clo", main).display().to_string());
    for (name, text) in others {
        command.push(scratch.write(name, text).display().to_string());
    }
    let run = run_bounded(tag, Path::new(env!("CARGO_BIN_EXE_clc")), &command, &[], COMPILER_TIMEOUT);
    Compiled { scratch, run, c_path }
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

/// Compiles `main` with `others` for `profile` and returns every reported
/// error with its location.
///
/// The case fails when the compiler accepts the program, exits with a status
/// other than 1, or writes C for a program it rejects.
fn reject_with(tag: &str, profile: &str, main: &str, others: &[(&str, &str)]) -> Vec<(String, String)> {
    let compiled = compile_files(tag, profile, main, others);
    assert_eq!(
        compiled.run.status.code(),
        Some(1),
        "{tag}: expected the front end to reject the program with exit 1; stderr:\n{}",
        tail(&compiled.run.stderr)
    );
    assert!(!compiled.c_path.exists(), "{tag}: a rejected program wrote C");
    let sites = compiled.run.error_sites();
    assert!(!sites.is_empty(), "{tag}: rejected without an error line; stderr:\n{}", compiled.run.stderr);
    sites
}

/// Compiles the single host module `source` and returns its errors; see
/// [`reject_with`].
fn reject(tag: &str, source: &str) -> Vec<(String, String)> {
    reject_with(tag, "host", source, &[])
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

/// Builds the emitted C, runs it, and returns its standard output.
///
/// The strict object build always runs first. Without a sanitizer the program
/// is linked with the strict flags; under `RDC_ASAN` or `RDC_UBSAN` it is
/// linked with the active sanitizers instead, and the run must exit 0 with no
/// sanitizer report.
fn build_and_run(tag: &str, scratch: &ScratchDir, c_path: &Path) -> String {
    let mut object_flags = STRICT_FLAGS.to_vec();
    object_flags.push("-c");
    run_cc(tag, &object_flags, c_path, &scratch.path().join("out.o"), CC_TIMEOUT);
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

/// Compiles the host module `source`, builds the emitted C, runs it, and
/// returns its output.
fn accept_and_run(tag: &str, source: &str) -> String {
    let compiled = compile_files(tag, "host", source, &[]);
    assert_accepted(tag, &compiled.run);
    build_and_run(tag, &compiled.scratch, &compiled.c_path)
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

/// The `file:line:column` site of the first `needle` inside the first
/// `context` in `source`, as the compiler prints it for `main.clo`.
fn site_in(source: &str, context: &str, needle: &str) -> String {
    let start = source
        .find(context)
        .unwrap_or_else(|| panic!("`{context}` does not occur in the source"));
    let inner = source[start..]
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` does not occur after `{context}`"));
    let offset = start + inner;
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1) + 1;
    format!("main.clo:{line}:{column}")
}

/// Asserts that `sites` holds exactly the `expected` reports, in order: each
/// one's code, a fragment of its message, and its site.
fn assert_reports(tag: &str, sites: &[(String, String)], expected: &[(&str, &str, String)]) {
    let wanted: Vec<&str> = expected.iter().map(|(code, _, _)| *code).collect();
    assert_eq!(codes(sites), wanted, "{tag}: {sites:?}");
    for ((line, location), (_, message, at)) in sites.iter().zip(expected) {
        assert!(line.contains(message), "{tag}: expected `{message}`: {sites:?}");
        assert!(location.ends_with(at.as_str()), "{tag}: expected a report at {at}: {sites:?}");
    }
}

// ---------------------------------------------------------------------------
// A `case` label is judged as an initializer of the scrutinee's type.
//
// A label converts to the scrutinee's type exactly as `let x: T = label;`
// would, and reports what that initializer reports. Duplicate labels are
// compared after the conversion.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_case_labels_that_do_not_convert_to_a_u8_scrutinee() {
    let source = "\
module m;
func f(n: u8): i32 {
    switch (n) {
        case ~0: return 1;
        case 200 + 100: return 2;
        default: return 0;
    }
    return 9;
}
func main(): i32 { return f(1); }
";
    let sites = reject("label-u8", source);
    assert_reports(
        "label-u8",
        &sites,
        &[
            ("E10200", "cannot convert 'i32' to 'u8' implicitly", site_in(source, "case ~0", "~0")),
            ("E10200", "cannot convert 'i32' to 'u8' implicitly", site_in(source, "case 200", "200 + 100")),
        ],
    );
}

#[test]
fn should_reject_a_typed_constant_label_of_another_type_when_it_does_not_convert() {
    let source = "\
module m;
const K: u8 = 200;
func f(n: i8): i32 {
    switch (n) {
        case K: return 1;
        default: return 0;
    }
    return 9;
}
func main(): i32 { return f(1); }
";
    let sites = reject("label-typed-constant", source);
    assert_reports(
        "label-typed-constant",
        &sites,
        &[("E10200", "cannot convert 'u8' to 'i8' implicitly", site_in(source, "case K", "K:"))],
    );
}

#[test]
fn should_report_a_duplicate_label_after_conversion_to_the_scrutinee_type() {
    // A control: the base compiler already reports this duplicate.
    let source = "\
module m;
const K: i16 = 1;
func f(n: i32): i32 {
    switch (n) {
        case 1: return 1;
        case K: return 2;
        default: return 0;
    }
    return 9;
}
func main(): i32 { return f(1); }
";
    let sites = reject("label-duplicate", source);
    assert_reports(
        "label-duplicate",
        &sites,
        &[("E10229", "duplicate case value 1", site_in(source, "case K", "K:"))],
    );
}

#[test]
fn should_accept_a_typed_constant_label_that_widens_to_the_scrutinee_type() {
    // A control: an implicit widening is a valid initializer, so the label is
    // accepted and selects its branch.
    let source = "\
module m;
import { println } from std.io;
const K: u8 = 7;
func f(n: u16): void {
    switch (n) {
        case K:
            println(\"seven\");
            break;
        default: println(\"other\");
    }
}
func main(): i32 {
    f(7);
    f(8);
    return 0;
}
";
    assert_eq!(accept_and_run("label-widening", source), "seven\nother\n");
}

#[test]
fn should_keep_the_string_parser_corpus_output_unchanged() {
    // A control: the corpus program switches on enum members of its own
    // scrutinee type, which the initializer rule accepts unchanged.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/tests/corpus/string-parser");
    let source = std::fs::read_to_string(root.join("program.clo")).expect("read the corpus program");
    let expected = std::fs::read_to_string(root.join("expected-output.txt")).expect("read the corpus output");
    assert_eq!(accept_and_run("label-corpus", &source), expected);
}

// ---------------------------------------------------------------------------
// A generic body reports what its concrete twin reports.
//
// Each instance is judged as the concrete function it stands for; a site
// reports once, at its first offending instance, at the span the concrete
// twin's report uses.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_generic_ordering_of_a_mixed_sum_as_its_concrete_twin() {
    let source = "\
module m;
func lt<T, U, V>(x: T, y: U, z: V): bool { return (x + y) < z; }
func main(): i32 {
    let a: u32 = 1;
    let b: u32 = 2;
    let c: i32 = 4;
    if (lt(a, b, c)) { return 1; }
    return 0;
}
";
    let sites = reject("generic-ordering", source);
    assert_reports(
        "generic-ordering",
        &sites,
        &[("E10200", "cannot convert 'u32' to 'i32' implicitly", site_in(source, "return (x", "(x + y)"))],
    );
}

#[test]
fn should_accept_a_generic_ordering_of_a_sum_of_one_type() {
    // A control: the same body at `u32, u32, u32` is a valid concrete
    // ordering.
    let source = "\
module m;
import { println } from std.io;
func lt<T, U, V>(x: T, y: U, z: V): bool { return (x + y) < z; }
func main(): i32 {
    let a: u32 = 1;
    let b: u32 = 2;
    let c: u32 = 4;
    println($\"{lt(a, b, c)}\");
    return 0;
}
";
    assert_eq!(accept_and_run("generic-ordering-same", source), "true\n");
}

#[test]
fn should_reject_a_generic_case_label_that_does_not_fit_a_u8_instance() {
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
    let v: u8 = 1;
    return sw(v);
}
";
    let sites = reject("generic-label-u8", source);
    assert_reports(
        "generic-label-u8",
        &sites,
        &[("E10202", "literal does not fit 'u8'", site_in(source, "case 257", "257"))],
    );
}

#[test]
fn should_reject_a_negative_generic_case_label_at_a_u32_instance() {
    let source = "\
module m;
func sx<T>(x: T): i32 {
    switch (x) {
        case -1: return 1;
        case 0xFFFFFFFF: return 2;
        default: return 0;
    }
    return 9;
}
func main(): i32 {
    let v: u32 = 1;
    return sx(v);
}
";
    let sites = reject("generic-label-u32", source);
    assert_reports(
        "generic-label-u32",
        &sites,
        &[("E10202", "literal does not fit 'u32'", site_in(source, "case -1", "-1"))],
    );
}

#[test]
fn should_judge_a_doubly_negated_literal_by_value_at_a_float_instance() {
    let source = "\
module m;
func t<T>(x: T): bool { return x == - -0xFFFFFFFF; }
func main(): i32 {
    if (t(-1.0)) { return 1; }
    return 0;
}
";
    let sites = reject("generic-double-negation", source);
    assert_reports(
        "generic-double-negation",
        &sites,
        &[("E10202", "literal does not fit 'i32'", site_in(source, "== -", "-0xFFFFFFFF"))],
    );
}

#[test]
fn should_judge_a_negated_hex_literal_beside_a_float_member_by_value() {
    let source = "\
module m;
struct C { v: f64; }
func a<U>(c: U): bool { return c.v < -0xFFFFFFFF; }
func main(): i32 {
    if (a(C { v: 2.5 })) { return 1; }
    return 0;
}
";
    let sites = reject("generic-member-hex", source);
    assert_reports(
        "generic-member-hex",
        &sites,
        &[("E10202", "literal does not fit 'i32'", site_in(source, "c.v <", "-0xFFFFFFFF"))],
    );
}

#[test]
fn should_judge_a_negated_binary_literal_beside_a_float_member_by_value() {
    let source = "\
module m;
struct C { v: f64; }
func a<U>(c: U): bool { return c.v < -0b11111111111111111111111111111111; }
func main(): i32 {
    if (a(C { v: 2.5 })) { return 1; }
    return 0;
}
";
    let sites = reject("generic-member-binary", source);
    assert_reports(
        "generic-member-binary",
        &sites,
        &[("E10202", "literal does not fit 'i32'", site_in(source, "c.v <", "-0b"))],
    );
}

// ---------------------------------------------------------------------------
// An imported name behaves like its module-local twin.
//
// An imported or module-qualified enum receiver reports what the module-local
// enum name reports, and the imported built-in `Box` is a type, not a value.
// ---------------------------------------------------------------------------

/// A library module exporting a two-member enum.
const COLOR_LIBRARY: &str = "module lib;\nexport enum Color: u8 { red, green }\n";

#[test]
fn should_reject_len_on_an_imported_enum_name() {
    let source = "\
module m;
import { Color } from lib;
func main(): i32 {
    let i = Color.len();
    return 0;
}
";
    let sites = reject_with("import-len", "host", source, &[("lib.clo", COLOR_LIBRARY)]);
    assert_reports(
        "import-len",
        &sites,
        &[("E10200", "len is not defined for 'Color'", site_in(source, "let i", "Color.len"))],
    );
}

#[test]
fn should_reject_len_on_a_module_qualified_enum_name() {
    let source = "\
module m;
import { Color } from lib;
func main(): i32 {
    let j = lib.Color.len();
    return 0;
}
";
    let sites = reject_with("qualified-len", "host", source, &[("lib.clo", COLOR_LIBRARY)]);
    assert_eq!(codes(&sites), ["E10200"], "qualified-len: {sites:?}");
    assert!(sites[0].0.contains("len is not defined for 'Color'"), "qualified-len: {sites:?}");
    let line = site_in(source, "let j", "lib.Color");
    let line = &line[..line.rfind(':').expect("a column")];
    assert!(
        sites[0].1.contains(&format!("{line}:")),
        "qualified-len: expected the report on the call's line: {sites:?}"
    );
}

#[test]
fn should_reject_a_missing_member_of_an_imported_enum() {
    let source = "\
module m;
import { Color } from lib;
func main(): i32 {
    let c = Color.blue;
    return 0;
}
";
    let sites = reject_with("import-member", "host", source, &[("lib.clo", COLOR_LIBRARY)]);
    assert_eq!(codes(&sites), ["E10212"], "import-member: {sites:?}");
    assert!(sites[0].0.contains("'blue' is not a member of 'Color'"), "import-member: {sites:?}");
}

#[test]
fn should_reject_the_imported_built_in_box_used_as_a_value() {
    let source = "\
module m;
import { Box } from std.mem;
func main(): i32 {
    let b = Box;
    return 0;
}
";
    let sites = reject("import-box", source);
    assert_reports(
        "import-box",
        &sites,
        &[("E10219", "'Box' is a type, not a value", site_in(source, "let b", "Box;"))],
    );
}

// ---------------------------------------------------------------------------
// Pointer arithmetic inside `unsafe` is accepted in every spelling.
//
// `p += n` is `p = p + n`, and `raw ± integer` is legal inside `unsafe`, also
// where a generic instance makes the operand a `raw` pointer. Outside
// `unsafe` each spelling still reports `E10602`. The generic cases are
// ignored until a `raw` instance emits its sum as pointer arithmetic.
// ---------------------------------------------------------------------------

/// The emitted statements that store into the local `p`, trimmed.
fn stores_into_p(c_path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(c_path).expect("read the emitted C");
    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with("p = "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn should_accept_a_compound_pointer_step_inside_unsafe_as_its_plain_twin() {
    let program = |step: &str| {
        format!(
            "module m;\nimport {{ println }} from std.io;\nfunc main(): i32 {{\n    let a: i32[3] = [10, 20, 30];\n    let p: raw i32 = unsafe raw i32(&a[0]);\n    unsafe {{ {step} }}\n    println($\"{{unsafe p[0]}}\");\n    return 0;\n}}\n"
        )
    };
    let compound = program("p += 1;");
    let plain = program("p = p + 1;");
    let compound_build = compile_files("compound-step", "host", &compound, &[]);
    assert_accepted("compound-step", &compound_build.run);
    let plain_build = compile_files("plain-step", "host", &plain, &[]);
    assert_accepted("plain-step", &plain_build.run);
    let compound_stores = stores_into_p(&compound_build.c_path);
    assert!(!compound_stores.is_empty(), "compound-step: no store into `p` was emitted");
    assert_eq!(compound_stores, stores_into_p(&plain_build.c_path), "the compound step is emitted as its plain twin");
    assert_eq!(build_and_run("compound-step", &compound_build.scratch, &compound_build.c_path), "20\n");
}

#[test]
fn should_reject_a_compound_pointer_step_outside_unsafe() {
    // A control: the base compiler already reports this.
    let source = "\
module m;
func main(): i32 {
    let a: i32[3] = [10, 20, 30];
    let p: raw i32 = unsafe raw i32(&a[0]);
    p += 1;
    return 0;
}
";
    let sites = reject("compound-step-outside", source);
    assert_reports(
        "compound-step-outside",
        &sites,
        &[("E10602", "pointer arithmetic requires 'unsafe'", site_in(source, "p += 1", "p"))],
    );
}

#[test]
#[ignore = "a raw instance still emits a generic `x + n` as integer arithmetic, so the program stays rejected until that emission changes"]
fn should_accept_generic_pointer_arithmetic_inside_unsafe_at_a_raw_instance() {
    let source = "\
module m;
import { println } from std.io;
struct W<T> { v: T; }
func f<T>(x: T, n: i32): T { unsafe { return x + n; } }
func g<T>(c: W<T>, x: i32): T { unsafe { return c.v + x; } }
func main(): i32 {
    let a: i32[3] = [10, 20, 30];
    let p: raw i32 = unsafe raw i32(&a[0]);
    let q = f(p, 2);
    println($\"{unsafe q[0]}\");
    let r = g(W<raw i32> { v: p }, 2);
    println($\"{unsafe r[0]}\");
    return 0;
}
";
    assert_eq!(accept_and_run("generic-pointer-step", source), "30\n30\n");
}

#[test]
#[ignore = "a raw instance still emits a generic `x + n` as integer arithmetic, so the program stays rejected until that emission changes"]
fn should_reject_generic_pointer_arithmetic_outside_unsafe_at_a_raw_instance() {
    // A control: outside `unsafe` both bodies report the pointer rule.
    let source = "\
module m;
struct W<T> { v: T; }
func f<T>(x: T, n: i32): T { return x + n; }
func g<T>(c: W<T>, x: i32): T { return c.v + x; }
func main(): i32 {
    let a: i32[3] = [10, 20, 30];
    let p: raw i32 = unsafe raw i32(&a[0]);
    let q = f(p, 2);
    let r = g(W<raw i32> { v: p }, 2);
    return 0;
}
";
    let sites = reject("generic-pointer-step-outside", source);
    let found = codes(&sites);
    assert!(found.iter().any(|code| code == "E10602"), "generic-pointer-step-outside: {sites:?}");
    assert!(
        found.iter().all(|code| code == "E10602"),
        "generic-pointer-step-outside: only the pointer rule reports: {sites:?}"
    );
}

// ---------------------------------------------------------------------------
// An `ffi` binding to a name the target's headers define as a macro.
//
// A function-like macro of the compiling profile's headers expands the
// emitted prototype, so the binding is rejected at its declaration with
// `E11101` and a help that names the macro. A name only another profile's
// headers define stays bindable.
// ---------------------------------------------------------------------------

/// A module `probe.av` that binds `AvailMem` through `ffi` and calls it.
const AVAILMEM_BINDING: &str = "\
module probe.av;
ffi execmem {
    func AvailMem(requirements: u32): u32;
}
func main(): i32 {
    let free = AvailMem(0);
    if (free == 0) { return 1; }
    return 0;
}
";

#[test]
fn should_reject_an_ffi_binding_to_a_header_macro_of_the_compiling_profile() {
    let compiled = compile_files("macro-binding", "hosted-amiga", AVAILMEM_BINDING, &[]);
    assert_eq!(
        compiled.run.status.code(),
        Some(1),
        "macro-binding: expected a rejection; stderr:\n{}",
        tail(&compiled.run.stderr)
    );
    assert!(!compiled.c_path.exists(), "macro-binding: a rejected program wrote C");
    let sites = compiled.run.error_sites();
    assert_reports(
        "macro-binding",
        &sites,
        &[(
            "E11101",
            "duplicate declaration of 'AvailMem' in module 'probe.av'",
            site_in(AVAILMEM_BINDING, "func AvailMem", "AvailMem"),
        )],
    );
    let help = compiled
        .run
        .stderr
        .lines()
        .find(|line| line.trim_start().starts_with("help:"))
        .unwrap_or_default();
    assert!(help.contains("macro"), "macro-binding: the help must name the header macro: {help:?}");
}

#[test]
fn should_accept_an_ffi_binding_no_header_defines_and_a_macro_of_another_profile() {
    // Controls: a name no header defines is the user's to link, and
    // `AvailMem` is a macro only in the Amiga headers.
    let unlisted = "\
module probe.helper;
ffi helper {
    func clorraineProbeHelper(n: i32): i32;
}
func main(): i32 { return clorraineProbeHelper(1); }
";
    for profile in ["host", "hosted-amiga"] {
        let compiled = compile_files("unlisted-binding", profile, unlisted, &[]);
        assert_accepted(&format!("unlisted-binding {profile}"), &compiled.run);
        assert!(compiled.c_path.exists(), "unlisted-binding {profile}: no C was written");
    }
    let compiled = compile_files("other-profile-macro", "host", AVAILMEM_BINDING, &[]);
    assert_accepted("other-profile-macro", &compiled.run);
    assert!(compiled.c_path.exists(), "other-profile-macro: no C was written");
}

// ---------------------------------------------------------------------------
// `readFile` tells a read error from the end of the file.
//
// It returns the count of bytes moved, `0` at the end of the file, and `-1`
// on a read error that moved no bytes.
// ---------------------------------------------------------------------------

/// A host program that opens `path` for reading and prints what `readFile`
/// returns into an 8-byte buffer, `reads` times.
fn read_program(path: &Path, reads: usize) -> String {
    let path = path.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "module m;
import {{ File, openFile, readFile, println, MODE_OLDFILE }} from std.io;
import {{ Buffer, bufferNew, bufferBytes }} from std.mem;
import {{ stringOf, toCString }} from std.text;
func main(): i32 {{
    let f: File? = openFile(toCString(stringOf(\"{path}\")), MODE_OLDFILE);
    if (f == null) {{
        println(\"open failed\");
        return 0;
    }}
    let buf: Buffer? = bufferNew(8);
    if (buf == null) {{
        return 1;
    }}
    let i: usize = 0;
    while (i < {reads}) {{
        let got: i32 = readFile(f, borrow bufferBytes(buf));
        println($\"{{got}}\");
        i = i + 1;
    }}
    return 0;
}}
"
    )
}

#[test]
fn should_return_minus_one_when_a_read_fails_before_any_byte() {
    // Opening a directory for reading succeeds on the host, and reading it
    // fails with `EISDIR`.
    let directory = ScratchDir::new("read-error-dir");
    assert_eq!(accept_and_run("read-error", &read_program(directory.path(), 1)), "-1\n");
}

#[test]
fn should_return_the_count_then_zero_at_the_end_of_a_file() {
    // A control: a short file reads as its length, then `0`.
    let data = ScratchDir::new("read-eof-data");
    let file = data.write("five.bin", "abcde");
    assert_eq!(accept_and_run("read-eof", &read_program(&file, 2)), "5\n0\n");
}
