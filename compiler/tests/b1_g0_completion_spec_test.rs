//! Specification tests for the checker gaps, the small runtime fixes, and the
//! tooling fixes completed after the 1.5.0 release candidate.
//!
//! Each group below holds the cases of one reported defect. Its oracle is the
//! frozen specification together with the rule that an imported, qualified,
//! generic, or dot-call spelling reports what its module-local, concrete, or
//! free-form twin reports: an accepted program must build under the strict C
//! flags and, where it runs, print what the source says; a rejected program
//! must report the named diagnostic at the named site, once, and write no C.
//!
//! Every case runs the built `clc` as a child process under a CPU-time limit,
//! and the C compiler and the built program run under a limit too: a crash or
//! a hang is never an acceptable answer.
//!
//! An accepted program that a case builds is compiled once with the strict
//! flags (`-std=c99 -O0 -Wall -Wextra -Werror -c`). The `ffi` binding
//! controls only check that the program is accepted and its C is written:
//! a binding with a signature other than the header's does not build, and a
//! function only an Amiga library defines does not link on the host. A case
//! that runs its program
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
            "clc-b1g0-{}-{tag}-{sequence}",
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

    /// The `help:` lines of the run, trimmed.
    fn helps(&self) -> Vec<String> {
        self.stderr
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("help:"))
            .map(|help| help.trim().to_owned())
            .collect()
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

/// Builds the emitted C and runs it, returning the run.
///
/// The strict object build always runs first. Without a sanitizer the program
/// is linked with the strict flags; under `RDC_ASAN` or `RDC_UBSAN` it is
/// linked with the active sanitizers instead, and the run must report no
/// sanitizer error.
fn build_and_run_status(tag: &str, scratch: &ScratchDir, c_path: &Path) -> Run {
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
    run
}

/// Builds the emitted C, runs it, and returns its standard output; the run
/// must exit 0.
fn build_and_run(tag: &str, scratch: &ScratchDir, c_path: &Path) -> String {
    let run = build_and_run_status(tag, scratch, c_path);
    assert_eq!(
        run.status.code(),
        Some(0),
        "{tag}: the program did not exit 0; stderr:\n{}",
        tail(&run.stderr)
    );
    run.stdout
}

/// Compiles `main` with `others` on host, builds the emitted C, runs it, and
/// returns its output.
fn accept_and_run_with(tag: &str, main: &str, others: &[(&str, &str)]) -> String {
    let compiled = compile_files(tag, "host", main, others);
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

/// The `file:line:column` site of the first `needle` after the end of the
/// first `context` in `source`, for a needle the context itself may contain.
fn site_after(source: &str, context: &str, needle: &str) -> String {
    let start = source
        .find(context)
        .unwrap_or_else(|| panic!("`{context}` does not occur in the source"))
        + context.len();
    let inner = source[start..]
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` does not occur after `{context}`"));
    let offset = start + inner;
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1) + 1;
    format!("main.clo:{line}:{column}")
}

/// One expected report: its code, a fragment of its message, and its site.
type Expected = (&'static str, String, String);

/// Why `compiled` does not reject its program with exactly the `expected`
/// reports, in order, or `None` when it does.
fn rejection_mismatch(tag: &str, compiled: &Compiled, expected: &[Expected]) -> Option<String> {
    if compiled.run.status.code() != Some(1) {
        return Some(format!(
            "{tag}: expected exit 1, got {:?}; stderr tail:\n{}",
            compiled.run.status.code(),
            tail(&compiled.run.stderr)
        ));
    }
    if compiled.c_path.exists() {
        return Some(format!("{tag}: a rejected program wrote C"));
    }
    let sites = compiled.run.error_sites();
    let wanted: Vec<&str> = expected.iter().map(|(code, _, _)| *code).collect();
    if codes(&sites) != wanted {
        return Some(format!("{tag}: expected the codes {wanted:?}: {sites:?}"));
    }
    for ((line, location), (_, message, at)) in sites.iter().zip(expected) {
        if !line.contains(message.as_str()) {
            return Some(format!("{tag}: expected `{message}`: {sites:?}"));
        }
        if !location.ends_with(at.as_str()) {
            return Some(format!("{tag}: expected a report at {at}: {sites:?}"));
        }
    }
    None
}

/// One rejected program and the reports it must give.
struct Rejection {
    /// A short name for failure messages and scratch directories.
    tag: &'static str,
    /// The entry module's source.
    source: String,
    /// The reports, in order.
    expected: Vec<Expected>,
}

/// Compiles every case on `profile` with `others` and fails with the list of
/// every case that does not report exactly as expected.
///
/// Every case runs before the test fails, so one run shows each case's state.
fn assert_rejections(profile: &str, others: &[(&str, &str)], cases: &[Rejection]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let compiled = compile_files(case.tag, profile, &case.source, others);
            rejection_mismatch(case.tag, &compiled, &case.expected)
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} cases do not report as their twins:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );
}

// ---------------------------------------------------------------------------
// An imported enum member is judged as its module-local twin.
//
// `Color.blue` read through `import { Color } from lib;` has the enum type
// wherever the checker judges a type: a conversion, a `case` label, an
// operator, a condition, and text formatting each report what the same
// expression reports when `Color` is declared in the importing module. A
// binding initialized from such a member is judged the same way.
// ---------------------------------------------------------------------------

/// A library module exporting a three-member enum.
const COLOR_LIBRARY: &str = "module lib;\nexport enum Color: u8 { red, green, blue }\n";

/// The library as the extra module file of a compile.
const LIB: &[(&str, &str)] = &[("lib.clo", COLOR_LIBRARY)];

/// An entry module that imports `Color` from the library, followed by `body`.
fn importing(body: &str) -> String {
    format!(
        "module m;\nimport {{ println }} from std.io;\nimport {{ text }} from std.fmt;\nimport {{ Color }} from lib;\n{body}\n"
    )
}

/// A case whose single report is `code` with `message` at the first `needle`
/// inside the first `context` of the imported program built from `body`.
fn one_report(
    tag: &'static str,
    body: &str,
    code: &'static str,
    message: &str,
    context: &str,
    needle: &str,
) -> Rejection {
    let source = importing(body);
    let site = site_in(&source, context, needle);
    Rejection {
        tag,
        source,
        expected: vec![(code, message.to_owned(), site)],
    }
}

#[test]
fn should_reject_an_imported_enum_member_that_does_not_convert_as_its_module_local_twin() {
    let cases = [
        one_report(
            "conv-let-f64",
            "func main(): i32 { let f: f64 = Color.blue; return 0; }",
            "E10200",
            "cannot convert 'Color' to 'f64' implicitly",
            "let f",
            "Color.blue",
        ),
        one_report(
            "conv-let-bool",
            "func main(): i32 { let s: bool = Color.red; return 0; }",
            "E10200",
            "cannot convert 'Color' to 'bool' implicitly",
            "let s",
            "Color.red",
        ),
        one_report(
            "conv-assign",
            "func main(): i32 { let x: f64 = 0.0; x = Color.blue; return 0; }",
            "E10200",
            "cannot convert 'Color' to 'f64' implicitly",
            "x = Color",
            "Color.blue",
        ),
        one_report(
            "conv-return",
            "func r(): i32 { return Color.blue; }\nfunc main(): i32 { return r(); }",
            "E10200",
            "cannot convert 'Color' to 'i32' implicitly",
            "return Color",
            "Color.blue",
        ),
        one_report(
            "conv-argument",
            "func t(x: u8): void { }\nfunc main(): i32 { t(Color.green); return 0; }",
            "E10200",
            "cannot convert 'Color' to 'u8' implicitly",
            "t(Color",
            "Color.green",
        ),
        one_report(
            "conv-field",
            "struct S { v: u8; }\nfunc main(): i32 { let s = S { v: Color.green }; return 0; }",
            "E10200",
            "cannot convert 'Color' to 'u8' implicitly",
            "v: Color",
            "Color.green",
        ),
        one_report(
            "conv-element",
            "func main(): i32 { let a: f64[2] = [1.0, Color.blue]; return 0; }",
            "E10200",
            "cannot convert 'Color' to 'f64' implicitly",
            "[1.0",
            "Color.blue",
        ),
        // The twin judges the other arm against the member's type.
        one_report(
            "conv-conditional",
            "func main(): i32 { let ok = true; let x = ok ? Color.blue : 1.0; return 0; }",
            "E10200",
            "cannot convert 'f64' to 'Color' implicitly",
            "? Color",
            "1.0",
        ),
    ];
    assert_rejections("host", LIB, &cases);
}

#[test]
fn should_reject_an_imported_enum_member_in_a_label_operator_condition_or_text_as_its_twin() {
    let cases = [
        one_report(
            "label-i32",
            "func f(n: i32): i32 {\n    switch (n) {\n        case Color.green: return 1;\n        default: return 0;\n    }\n    return 9;\n}\nfunc main(): i32 { return f(1); }",
            "E10200",
            "cannot convert 'Color' to 'i32' implicitly",
            "case Color",
            "Color.green",
        ),
        one_report(
            "op-add",
            "func main(): i32 { let n = Color.blue + 1; return 0; }",
            "E10222",
            "operator '+' is not defined for 'Color'",
            "let n",
            "Color.blue",
        ),
        one_report(
            "op-negate",
            "func main(): i32 { let n = -Color.blue; return 0; }",
            "E10222",
            "operator '-' is not defined for 'Color'",
            "let n",
            "Color.blue",
        ),
        one_report(
            "op-compound",
            "func main(): i32 { let x: i32 = 1; x += Color.blue; return x; }",
            "E10222",
            "operator '+' is not defined for 'Color'",
            "x +=",
            "Color.blue",
        ),
        one_report(
            "op-ordering",
            "func main(): i32 { let b = Color.red < Color.blue; return 0; }",
            "E10222",
            "operator '<' is not defined for 'Color'",
            "let b",
            "Color.red",
        ),
        one_report(
            "cond-if",
            "func main(): i32 { if (Color.blue) { return 1; } return 0; }",
            "E10218",
            "condition must be 'bool'",
            "if (",
            "Color.blue",
        ),
        one_report(
            "cond-while",
            "func main(): i32 { while (Color.blue) { return 1; } return 0; }",
            "E10218",
            "condition must be 'bool'",
            "while (",
            "Color.blue",
        ),
        one_report(
            "cond-not",
            "func main(): i32 { let b = !Color.blue; return 0; }",
            "E10218",
            "condition must be 'bool'",
            "!Color",
            "Color.blue",
        ),
        one_report(
            "cond-assert",
            "func main(): i32 { assert(Color.blue, \"m\"); return 0; }",
            "E10218",
            "condition must be 'bool'",
            "assert(",
            "Color.blue",
        ),
        one_report(
            "text-template",
            "func main(): i32 { println($\"{Color.blue}\"); return 0; }",
            "E10500",
            "type 'Color' is not formattable",
            "println(",
            "Color.blue",
        ),
        one_report(
            "text-call",
            "func main(): i32 { let s = text(Color.blue); return 0; }",
            "E10500",
            "type 'Color' is not formattable",
            "text(",
            "Color.blue",
        ),
    ];
    assert_rejections("host", LIB, &cases);
}

#[test]
fn should_judge_a_binding_initialized_from_an_imported_enum_member_as_its_twin() {
    let cases = [
        one_report(
            "binding-convert",
            "func main(): i32 { let q = Color.green; let f: f64 = q; return 0; }",
            "E10200",
            "cannot convert 'Color' to 'f64' implicitly",
            "let f: f64 = ",
            "q",
        ),
        one_report(
            "binding-operator",
            "func main(): i32 { let q = Color.green; let n = q + 1; return 0; }",
            "E10222",
            "operator '+' is not defined for 'Color'",
            "let n = ",
            "q",
        ),
        one_report(
            "binding-template",
            "func main(): i32 { let q = Color.green; println($\"{q}\"); return 0; }",
            "E10500",
            "type 'Color' is not formattable",
            "println($\"{",
            "q",
        ),
        one_report(
            "binding-text",
            "func main(): i32 { let q = Color.green; let s = text(q); return 0; }",
            "E10500",
            "type 'Color' is not formattable",
            "text(",
            "q",
        ),
        one_report(
            "binding-copy",
            "func main(): i32 { let q = Color.green; let r = q; let g: f64 = r; return 0; }",
            "E10200",
            "cannot convert 'Color' to 'f64' implicitly",
            "let g: f64 = ",
            "r",
        ),
        one_report(
            "binding-conditional",
            "func main(): i32 { let ok = true; let c = ok ? Color.green : Color.blue; println($\"{c}\"); return 0; }",
            "E10500",
            "type 'Color' is not formattable",
            "println($\"{",
            "c",
        ),
    ];
    assert_rejections("host", LIB, &cases);
}

#[test]
fn should_accept_and_run_the_imported_enum_controls() {
    // Comparison, an enum scrutinee with member labels, a parameter of the
    // enum type, and an explicit conversion stay accepted and select their
    // branches.
    let source = importing(
        "\
func pick(c: Color): i32 {
    switch (c) {
        case Color.blue: return 3;
        default: return 0;
    }
    return 9;
}
func main(): i32 {
    let q = Color.green;
    if (q == Color.green) { println(\"eq\"); }
    switch (q) {
        case Color.green: println(\"green\"); break;
        default: println(\"other\"); break;
    }
    println($\"{pick(Color.blue)}\");
    let n = u8(Color.blue);
    println($\"{n}\");
    return 0;
}",
    );
    assert_eq!(accept_and_run_with("enum-controls", &source, LIB), "eq\ngreen\n3\n2\n");
}

#[test]
fn should_keep_rejecting_a_module_qualified_case_label_as_not_constant() {
    // A qualified member used as a value is written into the C as its dotted
    // path, so the label stays rejected rather than accepted with invalid C.
    let source = "\
module m;
import { Color } from lib;
func f(c: Color): i32 {
    switch (c) {
        case lib.Color.blue: return 1;
        default: return 0;
    }
    return 9;
}
func main(): i32 { return f(Color.red); }
";
    let compiled = compile_files("qualified-label", "host", source, LIB);
    let expected = [("E10224", "expression is not constant".to_owned(), site_in(source, "case lib", "lib.Color.blue"))];
    if let Some(mismatch) = rejection_mismatch("qualified-label", &compiled, &expected) {
        panic!("{mismatch}");
    }
}

// ---------------------------------------------------------------------------
// A dot call on an imported enum member reports as its module-local twin.
// ---------------------------------------------------------------------------

/// The module-local twin of the dot-call cases: `Color` declared in place.
const LOCAL_DOT_CALL: &str = "\
module m;
enum Color: u8 { red, green, blue }
func name(c: Color): i32 { return 1; }
func main(): i32 { let n = Color.green.name(); return 0; }
";

#[test]
fn should_reject_a_dot_call_on_an_imported_enum_member_as_its_module_local_twin() {
    let local = compile_files("dot-local", "host", LOCAL_DOT_CALL, &[]);
    let twin = local.run.error_sites();
    assert_eq!(codes(&twin), ["E10212", "E10212", "E10309"], "dot-local: {twin:?}");

    let source = LOCAL_DOT_CALL.replace("enum Color: u8 { red, green, blue }", "import { Color } from lib;");
    let at = site_in(&source, "let n", "Color.green");
    let expected = [
        ("E10212", "'green' is not a member of 'Color'".to_owned(), at.clone()),
        ("E10212", "'name' is not a member of 'Color'".to_owned(), at.clone()),
        ("E10309", "value of type 'Color' is not callable".to_owned(), at),
    ];
    let compiled = compile_files("dot-imported", "host", &source, LIB);
    if let Some(mismatch) = rejection_mismatch("dot-imported", &compiled, &expected) {
        panic!("{mismatch}");
    }

    // The module-qualified spelling reports the same codes on the call's line.
    let qualified = source.replace("Color.green.name()", "lib.Color.red.name()");
    let compiled = compile_files("dot-qualified", "host", &qualified, LIB);
    assert_eq!(compiled.run.status.code(), Some(1), "dot-qualified: {}", tail(&compiled.run.stderr));
    assert!(!compiled.c_path.exists(), "dot-qualified: a rejected program wrote C");
    let sites = compiled.run.error_sites();
    assert_eq!(codes(&sites), ["E10212", "E10212", "E10309"], "dot-qualified: {sites:?}");
    let line = site_in(&qualified, "let n", "lib.Color");
    let line = &line[..line.rfind(':').expect("a column")];
    assert!(
        sites.iter().all(|(_, location)| location.contains(&format!("{line}:"))),
        "dot-qualified: expected every report on the call's line: {sites:?}"
    );
}

// ---------------------------------------------------------------------------
// A doubly negated literal beside a float member is judged by its value.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_doubly_negated_hex_literal_beside_a_float_member_at_a_generic_instance() {
    let source = "\
module m;
struct C { v: f64; }
func a<U>(c: U): bool { return c.v == - -0xFFFFFFFF; }
func main(): i32 {
    let b = a(C { v: -1.0 });
    return 0;
}
";
    let compiled = compile_files("double-negation", "host", source, &[]);
    let expected = [("E10202", "literal does not fit 'i32'".to_owned(), site_in(source, "== - ", "-0xFFFFFFFF"))];
    if let Some(mismatch) = rejection_mismatch("double-negation", &compiled, &expected) {
        panic!("{mismatch}");
    }
}

// ---------------------------------------------------------------------------
// A `switch` scrutinee is an integer, an enum, or `bool`.
//
// Any other scrutinee reports `E10222 operator 'switch' is not defined for
// '{type}'` at the scrutinee, once, and its labels are not judged further. A
// generic scrutinee reports at its first offending instance.
// ---------------------------------------------------------------------------

/// A program that switches on `scrutinee` of type `param` inside `f`, with a
/// `case 1:` label; `prelude` declares what the parameter type needs and
/// `call` is the argument `main` passes.
fn switch_program(prelude: &str, param: &str, scrutinee: &str, call: &str) -> String {
    format!(
        "module m;\n{prelude}func f(x: {param}): i32 {{\n    switch ({scrutinee}) {{\n        case 1: return 1;\n        default: return 0;\n    }}\n    return 9;\n}}\nfunc main(): i32 {{ return f({call}); }}\n"
    )
}

/// A case whose single report is the `switch` rejection for `ty` at the
/// scrutinee `scrutinee`.
fn switch_rejection(tag: &'static str, source: String, scrutinee: &str, ty: &str) -> Rejection {
    let site = site_after(&source, "switch (", scrutinee);
    Rejection {
        tag,
        source,
        expected: vec![("E10222", format!("operator 'switch' is not defined for '{ty}'"), site)],
    }
}

#[test]
fn should_reject_a_switch_on_a_scrutinee_that_is_not_an_integer_enum_or_bool() {
    let cases = [
        switch_rejection("switch-f64", switch_program("", "f64", "x", "1.5"), "x", "f64"),
        switch_rejection("switch-str", switch_program("", "str", "x", "\"a\""), "x", "str"),
        switch_rejection(
            "switch-struct",
            switch_program("struct S { v: i32; }\n", "S", "x", "S { v: 1 }"),
            "x",
            "S",
        ),
        switch_rejection(
            "switch-raw",
            switch_program("let cell: u8 = 1;\n", "raw u8", "x", "unsafe raw u8(&cell)"),
            "x",
            "raw u8",
        ),
    ];
    assert_rejections("host", &[], &cases);
}

/// A program whose generic `g` switches on `scrutinee`, called by `main` as
/// `call`; `prelude` declares what the instance needs.
fn generic_switch_program(prelude: &str, scrutinee: &str, call: &str) -> String {
    format!(
        "module m;\n{prelude}func g<T>(c: T): i32 {{\n    switch ({scrutinee}) {{\n        case 1: return 1;\n        default: return 0;\n    }}\n    return 9;\n}}\nfunc main(): i32 {{\n{call}\n}}\n"
    )
}

#[test]
fn should_reject_a_generic_switch_once_at_a_float_instance_without_judging_its_labels() {
    let cases = [
        switch_rejection(
            "generic-switch-value",
            generic_switch_program("", "c", "    return g(1.5);"),
            "c",
            "f64",
        ),
        switch_rejection(
            "generic-switch-member",
            generic_switch_program("struct C { v: f64; }\n", "c.v", "    return g(C { v: 1.0 });"),
            "c.v",
            "f64",
        ),
        switch_rejection(
            "generic-switch-index",
            generic_switch_program("", "c[0]", "    let a: f64[2] = [1.0, 2.0];\n    return g(a);"),
            "c[0]",
            "f64",
        ),
        switch_rejection(
            "generic-switch-sum",
            generic_switch_program("", "c + c", "    return g(1.5);"),
            "c + c",
            "f64",
        ),
        switch_rejection(
            "generic-switch-call",
            generic_switch_program("func id<U>(x: U): U { return x; }\n", "id(c)", "    return g(1.5);"),
            "id(c)",
            "f64",
        ),
    ];
    assert_rejections("host", &[], &cases);
}

#[test]
fn should_accept_and_run_a_switch_on_an_integer_enum_bool_or_imported_enum_binding() {
    let source = importing(
        "\
enum Mode: u8 { off, on }
func main(): i32 {
    let n: u8 = 2;
    switch (n) {
        case 2: println(\"u8\"); break;
        default: println(\"no\"); break;
    }
    let m = Mode.on;
    switch (m) {
        case Mode.on: println(\"enum\"); break;
        default: println(\"no\"); break;
    }
    let b = true;
    switch (b) {
        case true: println(\"bool\"); break;
        default: println(\"no\"); break;
    }
    let q = Color.blue;
    switch (q) {
        case Color.blue: println(\"imported\"); break;
        default: println(\"no\"); break;
    }
    return 0;
}",
    );
    assert_eq!(accept_and_run_with("switch-controls", &source, LIB), "u8\nenum\nbool\nimported\n");
}

// ---------------------------------------------------------------------------
// The built-in `Box` reached through its module path is a type, not a value.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_the_module_qualified_built_in_box_used_as_a_value() {
    let source = "\
module m;
func main(): i32 {
    let b = std.mem.Box;
    return 0;
}
";
    let compiled = compile_files("qualified-box", "host", source, &[]);
    let expected = [("E10219", "'Box' is a type, not a value".to_owned(), site_in(source, "let b", "std.mem.Box"))];
    if let Some(mismatch) = rejection_mismatch("qualified-box", &compiled, &expected) {
        panic!("{mismatch}");
    }
}

// ---------------------------------------------------------------------------
// A missing member of a value-headed dotted call reports once.
// ---------------------------------------------------------------------------

#[test]
fn should_report_a_missing_member_of_a_value_headed_dotted_call_once() {
    let function_head = "\
module m;
func lib(): i32 { return 1; }
func main(): i32 {
    let n = lib.Color.len();
    return 0;
}
";
    let global_head = "\
module m;
struct L { v: i32; }
let lib: L = L { v: 1 };
func main(): i32 {
    let n = lib.Color.len();
    return 0;
}
";
    let local_head = "\
module m;
struct L { v: i32; }
func main(): i32 {
    let lib = L { v: 1 };
    let n = lib.Color.len();
    return 0;
}
";
    let case = |tag: &'static str, source: &str, message: &str| Rejection {
        tag,
        source: source.to_owned(),
        expected: vec![("E10212", message.to_owned(), site_in(source, "let n", "lib.Color"))],
    };
    let cases = [
        case("member-function", function_head, "'Color' is not a member of 'func(): i32'"),
        case("member-global", global_head, "'Color' is not a member of 'L'"),
        case("member-local", local_head, "'Color' is not a member of 'L'"),
    ];
    assert_rejections("host", &[], &cases);
}

// ---------------------------------------------------------------------------
// A compound assignment to a null-shaped target reports at the target.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_compound_assignment_to_a_null_shaped_target_at_the_target() {
    let case = |tag: &'static str, value: &str| {
        let source = format!("module m;\nfunc main(): i32 {{\n    let z = null;\n    z += {value};\n    return 0;\n}}\n");
        let site = site_in(&source, "z +=", "z");
        Rejection {
            tag,
            source,
            expected: vec![("E10012", "'null' is not allowed here".to_owned(), site)],
        }
    };
    let cases = [case("null-plus-null", "null"), case("null-plus-one", "1")];
    assert_rejections("host", &[], &cases);
}

// ---------------------------------------------------------------------------
// An `ffi` name a profile's headers own is rejected at its declaration.
//
// An `ffi` name is a literal C symbol. When the compiling profile's headers
// define it as a macro of either kind, or C reserves it as a keyword, the
// emitted prototype cannot compile, so the declaration reports `E11101` with
// a help that names the cause.
// ---------------------------------------------------------------------------

/// A module `probe.names` that binds `name` through `ffi` and calls it.
fn ffi_binding(name: &str) -> String {
    format!(
        "module probe.names;\nffi names {{\n    func {name}(): u32;\n}}\nfunc main(): i32 {{\n    let v = {name}();\n    if (v == 7) {{ return 1; }}\n    return 0;\n}}\n"
    )
}

/// Why binding `name` on `profile` does not report `E11101` at the
/// declaration with a help containing `cause`, or `None` when it does.
fn ffi_rejection_mismatch(name: &str, profile: &str, cause: &str) -> Option<String> {
    let tag = format!("ffi-{name}-{profile}");
    let source = ffi_binding(name);
    let compiled = compile_files(&tag, profile, &source, &[]);
    let message = format!("duplicate declaration of '{name}' in module 'probe.names'");
    let expected = [("E11101", message, site_in(&source, "func ", name))];
    if let Some(mismatch) = rejection_mismatch(&tag, &compiled, &expected) {
        return Some(mismatch);
    }
    let helps = compiled.run.helps();
    (!helps.iter().any(|help| help.contains(cause)))
        .then(|| format!("{tag}: expected a help naming the {cause}: {helps:?}"))
}

/// The four profiles a program can be compiled for.
const PROFILES: [&str; 4] = ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"];

#[test]
fn should_reject_an_ffi_binding_to_an_object_like_header_macro_of_the_compiling_profile() {
    let failures: Vec<String> = [("EOF", "host"), ("MEMF_ANY", "hosted-amiga")]
        .iter()
        .filter_map(|(name, profile)| ffi_rejection_mismatch(name, profile, "macro"))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn should_reject_an_ffi_binding_to_a_c_keyword_on_every_profile() {
    let mut failures = Vec::new();
    for name in ["_Alignof", "inline", "__inline", "__func__"] {
        for profile in PROFILES {
            failures.extend(ffi_rejection_mismatch(name, profile, "keyword"));
        }
    }
    assert!(failures.is_empty(), "{} bindings accepted:\n{}", failures.len(), failures.join("\n\n"));
}

#[test]
fn should_accept_an_ffi_binding_no_header_of_the_profile_owns() {
    // Controls: `strlen` is a function, not a macro, on host; `AvailMem` is
    // a macro only in the Amiga headers; `__reg` is a vbcc keyword, not a
    // host one.
    let strlen = "\
module probe.names;
ffi names {
    func strlen(s: u32): u32;
}
func main(): i32 {
    let v = strlen(0);
    if (v == 7) { return 1; }
    return 0;
}
";
    let cases = [
        ("strlen", strlen.to_owned()),
        ("AvailMem", ffi_binding("AvailMem")),
        ("__reg", ffi_binding("__reg")),
    ];
    for (name, source) in &cases {
        let tag = format!("ffi-control-{name}");
        let compiled = compile_files(&tag, "host", source, &[]);
        assert_accepted(&tag, &compiled.run);
        assert!(compiled.c_path.exists(), "{tag}: no C was written");
    }
}

// ---------------------------------------------------------------------------
// `assert` and `panic` as dot calls are their free forms.
//
// `x.assert(m)` is `assert(x, m)` and `m.panic()` is `panic(m)`: the same
// judgment, the same evaluation order (the receiver before the message), and
// the same fault. A callable struct field of either name is called instead.
// ---------------------------------------------------------------------------

/// How a built program ended: its exit code, or the signal that ended it,
/// and the fault lines it wrote to standard error.
#[derive(Debug, PartialEq, Eq)]
struct Ending {
    /// The exit code, when the program exited.
    code: Option<i32>,
    /// The signal, when one ended the program (an `abort` is `SIGABRT`).
    signal: Option<i32>,
    /// The `error …` and `panic: …` lines of standard error.
    fault: Vec<String>,
    /// Everything the program wrote to standard output.
    stdout: String,
}

/// Compiles the host module `source`, builds it with the strict flags (and
/// the active sanitizers), runs it under the CPU-time limit, and returns how
/// it ended, a fault included.
fn build_and_end(tag: &str, source: &str) -> Ending {
    let compiled = compile_files(tag, "host", source, &[]);
    assert_accepted(tag, &compiled.run);
    let mut object_flags = STRICT_FLAGS.to_vec();
    object_flags.push("-c");
    run_cc(tag, &object_flags, &compiled.c_path, &compiled.scratch.path().join("out.o"), CC_TIMEOUT);
    let program = compiled.scratch.path().join("prog");
    let mut flags = STRICT_FLAGS.to_vec();
    flags.extend(sanitizer_flags());
    if flags.len() > STRICT_FLAGS.len() {
        flags.push("-no-pie");
    }
    run_cc(tag, &flags, &compiled.c_path, &program, CC_TIMEOUT);
    let output = Command::new("sh")
        .arg("-c")
        .arg("ulimit -S -t \"$1\" && shift && exec \"$@\"")
        .arg("sh")
        .arg(RUN_TIMEOUT.as_secs().to_string())
        .arg(&program)
        .env("ASAN_OPTIONS", "detect_leaks=0:symbolize=0")
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|err| panic!("{tag}: cannot run the program: {err}"));
    use std::os::unix::process::ExitStatusExt;
    let stderr = String::from_utf8_lossy(&output.stderr);
    Ending {
        code: output.status.code(),
        signal: output.status.signal(),
        fault: stderr
            .lines()
            .filter(|line| line.starts_with("error ") || line.starts_with("panic:"))
            .map(str::to_owned)
            .collect(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
    }
}

/// A host program whose `main` runs `statement` and then prints `done`.
fn statement_program(statement: &str) -> String {
    format!("module m;\nimport {{ println }} from std.io;\nfunc main(): i32 {{\n    {statement}\n    println(\"done\");\n    return 0;\n}}\n")
}

#[test]
fn should_run_a_true_assert_dot_call_as_its_free_form() {
    let source = "\
module m;
import { println } from std.io;
func main(): i32 {
    let ok = true;
    ok.assert(\"must hold\");
    println(\"done\");
    return 0;
}
";
    let compiled = compile_files("dot-assert-true", "host", source, &[]);
    assert_accepted("dot-assert-true", &compiled.run);
    assert_eq!(build_and_run("dot-assert-true", &compiled.scratch, &compiled.c_path), "done\n");
}

#[test]
fn should_fault_as_the_free_form_when_a_dot_assert_or_panic_fails() {
    let pairs = [
        ("assert", "false.assert(\"bad\");", "assert(false, \"bad\");"),
        ("panic", "\"boom\".panic();", "panic(\"boom\");"),
    ];
    for (tag, dot, free) in pairs {
        let dot_ending = build_and_end(&format!("dot-{tag}"), &statement_program(dot));
        let free_ending = build_and_end(&format!("free-{tag}"), &statement_program(free));
        assert!(!free_ending.fault.is_empty(), "{tag}: the free form did not fault: {free_ending:?}");
        assert_eq!(dot_ending, free_ending, "{tag}: the dot form must end as the free form");
    }
}

#[test]
fn should_evaluate_an_assert_dot_receiver_before_its_message() {
    // `G.assert(flip())` is `assert(G, flip())`: `G` is read before `flip`
    // sets it to false, so the assertion holds.
    let global = "\
module m;
import { println } from std.io;
let G: bool = true;
func flip(): str { G = false; return \"flipped\"; }
func main(): i32 {
    G.assert(flip());
    println(\"done\");
    return 0;
}
";
    let compiled = compile_files("dot-assert-global", "host", global, &[]);
    assert_accepted("dot-assert-global", &compiled.run);
    assert_eq!(build_and_run("dot-assert-global", &compiled.scratch, &compiled.c_path), "done\n");
    // The receiver's own effect comes before the message's.
    let effects = "\
module m;
import { println } from std.io;
func check(): bool { println(\"check\"); return true; }
func log(): str { println(\"log\"); return \"m\"; }
func main(): i32 {
    check().assert(log());
    println(\"done\");
    return 0;
}
";
    let compiled = compile_files("dot-assert-effects", "host", effects, &[]);
    assert_accepted("dot-assert-effects", &compiled.run);
    assert_eq!(
        build_and_run("dot-assert-effects", &compiled.scratch, &compiled.c_path),
        "check\nlog\ndone\n"
    );
}

#[test]
fn should_judge_an_assert_dot_receiver_as_the_free_form_condition() {
    let source = "\
module m;
func main(): i32 {
    let n: i32 = 3;
    n.assert(\"m\");
    return 0;
}
";
    let compiled = compile_files("dot-assert-i32", "host", source, &[]);
    let expected = [("E10218", "condition must be 'bool'".to_owned(), site_in(source, "n.assert", "n"))];
    if let Some(mismatch) = rejection_mismatch("dot-assert-i32", &compiled, &expected) {
        panic!("{mismatch}");
    }
}

#[test]
fn should_keep_rejecting_a_panic_dot_call_on_a_value_that_is_no_string() {
    let source = "\
module m;
func main(): i32 {
    let n: i32 = 3;
    n.panic();
    return 0;
}
";
    let compiled = compile_files("dot-panic-i32", "host", source, &[]);
    let expected = [("E10212", "'panic' is not a member of 'i32'".to_owned(), site_in(source, "n.panic", "n"))];
    if let Some(mismatch) = rejection_mismatch("dot-panic-i32", &compiled, &expected) {
        panic!("{mismatch}");
    }
}

#[test]
fn should_call_a_callable_field_named_assert_or_panic() {
    let source = "\
module m;
import { println } from std.io;
struct S { assert: func(i32): i32; panic: func(i32): i32; }
func one(x: i32): i32 { println($\"field {x}\"); return x; }
func main(): i32 {
    let s = S { assert: one, panic: one };
    s.assert(1);
    s.panic(2);
    let r = s.assert(41);
    println($\"{r}\");
    return 0;
}
";
    let compiled = compile_files("field-assert", "host", source, &[]);
    assert_accepted("field-assert", &compiled.run);
    assert_eq!(
        build_and_run("field-assert", &compiled.scratch, &compiled.c_path),
        "field 1\nfield 2\nfield 41\n41\n"
    );
}

// ---------------------------------------------------------------------------
// Every index of a store target is a read.
//
// An outer index (`grid[d][1] = 3`) reads its locals as an inner index does:
// it marks them used, and an uninitialized or moved local there reports what
// it reports in the innermost index.
// ---------------------------------------------------------------------------

#[test]
fn should_count_an_outer_store_index_as_a_use() {
    let source = "\
module Probe.Main;
import { println } from std.io;
func say(n: i32): i32 { println($\"say {n}\"); return n; }
func main(): i32 {
    let grid: i32[7][2] = [[0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0]];
    let d: i32 = 1;
    grid[d + 5][1] = 3;
    let e: i32 = 1;
    grid[e][say(1)] = 4;
    let row: i32[3] = [0, 0, 0];
    let f: i32 = 1;
    row[f + say(0)] = 5;
    println($\"{grid[6][1]} {grid[1][1]} {row[1]}\");
    return 0;
}
";
    let compiled = compile_files("outer-index", "host", source, &[]);
    assert_accepted("outer-index", &compiled.run);
    assert!(!compiled.run.stderr.contains("W10000"), "outer-index: {}", compiled.run.stderr);
    assert_eq!(
        build_and_run("outer-index", &compiled.scratch, &compiled.c_path),
        "say 1\nsay 0\n3 4 5\n"
    );
    // Deeper and member-stepped paths, plain and compound.
    let deep = "\
module m;
import { println } from std.io;
struct Row { v: i32[2]; }
func main(): i32 {
    let cube: i32[2][2][2] = [[[0, 0], [0, 0]], [[0, 0], [0, 0]]];
    let a: i32 = 1;
    let b: i32 = 0;
    let c: i32 = 1;
    cube[a][b][c] = 3;
    let p: i32 = 1;
    cube[p][0][0] += 2;
    let s: Row[2] = [Row { v: [0, 0] }, Row { v: [0, 0] }];
    let k: i32 = 1;
    s[k].v[0] = 3;
    println($\"{cube[1][0][1]} {cube[1][0][0]} {s[1].v[0]}\");
    return 0;
}
";
    let compiled = compile_files("outer-index-deep", "host", deep, &[]);
    assert_accepted("outer-index-deep", &compiled.run);
    assert!(!compiled.run.stderr.contains("W10000"), "outer-index-deep: {}", compiled.run.stderr);
    assert_eq!(build_and_run("outer-index-deep", &compiled.scratch, &compiled.c_path), "3 2 3\n");
}

#[test]
fn should_reject_an_uninitialized_or_moved_local_in_an_outer_store_index() {
    let uninitialized = "\
module m;
func main(): i32 {
    let grid: i32[3][2] = [[0, 0], [0, 0], [0, 0]];
    let d: i32;
    grid[d][1] = 3;
    return 0;
}
";
    let moved = "\
module m;
import { stringOf } from std.text;
func main(): i32 {
    let grid: i32[3][2] = [[0, 0], [0, 0], [0, 0]];
    let s = stringOf(\"a\");
    let t = s;
    grid[s.len()][1] = 3;
    return 0;
}
";
    let cases = [
        Rejection {
            tag: "outer-uninitialized",
            source: uninitialized.to_owned(),
            expected: vec![(
                "E10021",
                "'d' may be used before it is initialized".to_owned(),
                site_after(uninitialized, "grid[", "d"),
            )],
        },
        Rejection {
            tag: "outer-moved",
            source: moved.to_owned(),
            expected: vec![(
                "E10020",
                "'s' was moved and cannot be used".to_owned(),
                site_in(moved, "grid[s", "s"),
            )],
        },
    ];
    assert_rejections("host", &[], &cases);
}

// ---------------------------------------------------------------------------
// Non-finite floats.
//
// A template and `text()` print a float with six significant digits; a NaN
// of either sign prints `nan`, and the infinities `inf` and `-inf`, on every
// profile that formats.
// ---------------------------------------------------------------------------

#[test]
fn should_print_non_finite_floats_as_nan_inf_and_minus_inf() {
    let source = "\
module m;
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
    assert_eq!(
        accept_and_run_with("non-finite", source, &[]),
        "nan\nnan\nnan\nnan\ninf\ninf\n-inf\n-inf\n"
    );
}

// ---------------------------------------------------------------------------
// A buffer the heap cannot hold is null.
//
// `bufferNew` and `bufferFrom` return `Buffer?`: a size the heap cannot hold
// gives `null` instead of a trap, and a size of 0 gives an empty buffer that
// is not null. The memory limit runs on the plain leg only, since a sanitizer
// runtime reserves more address space than the limit allows.
// ---------------------------------------------------------------------------

#[test]
fn should_return_null_for_a_buffer_the_heap_cannot_hold() {
    if !sanitizer_flags().is_empty() {
        eprintln!("skip: the memory limit runs on the plain leg only");
        return;
    }
    let source = "\
module m;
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
    let compiled = compile_files("buffer-null", "host", source, &[]);
    assert_accepted("buffer-null", &compiled.run);
    let program = compiled.scratch.path().join("prog");
    run_cc("buffer-null", STRICT_FLAGS, &compiled.c_path, &program, CC_TIMEOUT);
    let limited = args(&["-c", "ulimit -v 32768 && exec \"$0\"", &program.display().to_string()]);
    let run = run_bounded("buffer-null-run", Path::new("sh"), &limited, &[], RUN_TIMEOUT);
    assert_eq!(
        run.status.code(),
        Some(0),
        "buffer-null: the program did not exit 0; stderr:\n{}",
        tail(&run.stderr)
    );
    assert_eq!(run.stdout, "empty 0\nnull buffer\n");
}
