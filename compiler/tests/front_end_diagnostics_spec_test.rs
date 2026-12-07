//! Specification tests for front-end diagnostics the checker owes a program
//! before any C is emitted.
//!
//! Each group pins one rule of the specification where the checker used to
//! accept a program it must reject, report a cascade of dependent errors for
//! one cause, or reject a valid program:
//!
//! - a struct, enum, or handle name used as a value is an undeclared name;
//! - a rejected integer-only operator reports once and its result poisons
//!   nothing around it;
//! - a negated hex or binary literal beside a float is judged by its value,
//!   exactly as its decimal twin;
//! - two `case` labels of one `switch` with the same folded value, or a
//!   second `default`, are rejected;
//! - constant extents measure what they name, fold on bounded stack, and
//!   never capture a type parameter as a struct of the same name;
//! - a type too large for the profile is rejected where a literal builds it,
//!   not only where it is written;
//! - each instance of a generic body is judged by the rule its concrete twin
//!   gets, for orderings, pointer arithmetic, and compound stores.
//!
//! "Exactly" in a case means the program's full list of error codes, in
//! report order; warnings are not counted. Every case runs the built `clc` as
//! a child process under a CPU-time limit, and the C compiler and the built
//! program run under a limit too: a crash or a hang is never an acceptable
//! answer. An accepted program is always compiled once with the strict flags
//! (`-std=c99 -O0 -Wall -Wextra -Werror -c`); a case that runs its program
//! then links it with the strict flags, or with the active sanitizers when
//! `RDC_ASAN` or `RDC_UBSAN` is set, and runs it.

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
            "clc-fed-{}-{tag}-{sequence}",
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

/// Asserts that every report of `sites` has `code`, that there are exactly
/// `expected.len()` of them, and that each one names its message fragment at
/// its expected site, in order.
fn assert_reports(tag: &str, sites: &[(String, String)], code: &str, expected: &[(&str, String)]) {
    let wanted: Vec<&str> = expected.iter().map(|_| code).collect();
    assert_eq!(codes(sites), wanted, "{tag}: {sites:?}");
    for ((line, location), (message, at)) in sites.iter().zip(expected) {
        assert!(line.contains(message), "{tag}: expected `{message}`: {sites:?}");
        assert!(location.ends_with(at.as_str()), "{tag}: expected a report at {at}: {sites:?}");
    }
}

/// A module `m` that imports `println`, holds the declarations `decls`, and
/// has a `main` holding `body`.
fn program(decls: &str, body: &str) -> String {
    format!(
        "module m;\nimport {{ println }} from std.io;\n{decls}\nfunc main(): i32 {{\n{body}\n    return 0;\n}}\n"
    )
}

/// Compiles the entry source `main` together with the extra module files
/// `others` (name and text), passing the entry file first, and returns every
/// reported error with its location; the case fails when the compiler
/// accepts the program.
fn reject_files(tag: &str, main: &str, others: &[(&str, &str)]) -> Vec<(String, String)> {
    let scratch = ScratchDir::new(tag);
    let mut command = args(&["--profile", "host", "-o"]);
    command.push(scratch.path().join("out.c").display().to_string());
    command.push(scratch.write("main.clo", main).display().to_string());
    for (name, text) in others {
        command.push(scratch.write(name, text).display().to_string());
    }
    let run = run_bounded(tag, Path::new(env!("CARGO_BIN_EXE_clc")), &command, &[], COMPILER_TIMEOUT);
    assert_ne!(run.status.code(), Some(0), "{tag}: the front end accepted a program it must reject");
    let sites = run.error_sites();
    assert!(!sites.is_empty(), "{tag}: rejected without an error line; stderr:\n{}", run.stderr);
    sites
}

// ---------------------------------------------------------------------------
// Type names used as values.
//
// A struct, enum, or handle name denotes a type, never a value. In a value
// position, bare or module-qualified, it is an undeclared name: `E10219`
// with the registry's `'{name}' is not declared`, reported once at the name,
// and the value has no type, so nothing around it reports again. A dot call
// on an enum name keeps its existing `len` report; enum member paths, type
// positions, and constant contexts are unchanged; a local of the same name
// hides the type.
// ---------------------------------------------------------------------------

/// The declarations the type-name cases share.
const TYPE_DECLS: &str = "struct W { v: i32; }\nenum Color: u8 { red, green }";

#[test]
fn should_reject_a_struct_name_used_as_a_value() {
    let source = program(TYPE_DECLS, "    let y = W;");
    reject_once("value-struct", &source, "E10219", "'W' is not declared", "W;");
}

#[test]
fn should_reject_an_enum_name_used_as_a_value() {
    let source = program(TYPE_DECLS, "    let z = Color;");
    reject_once("value-enum", &source, "E10219", "'Color' is not declared", "Color;");
}

#[test]
fn should_report_only_the_name_when_a_struct_name_heads_a_member_read() {
    let source = program(TYPE_DECLS, "    let t = W.v + 1;");
    reject_once("value-struct-member", &source, "E10219", "'W' is not declared", "W.v");
}

#[test]
fn should_reject_a_handle_name_used_as_a_value() {
    let source = program(
        "handle H freedBy FreeH;\nffi probe { func FreeH(take h: H): void; }",
        "    let h = H;",
    );
    let sites = reject("value-handle", &source);
    assert_reports("value-handle", &sites, "E10219", &[("'H' is not declared", site_in(&source, "let h = H", "H;"))]);
}

#[test]
fn should_reject_imported_and_qualified_type_names_used_as_values() {
    let library = "module lib;\nexport struct W { v: i32; }\nexport enum Color: u8 { red, green }\n";
    let main = "module m;\nimport { W, Color } from lib;\nfunc main(): i32 {\n    let y = W;\n    let q = lib.W;\n    let r = lib.Color;\n    let s = lib.W.v;\n    return 0;\n}\n";
    let sites = reject_files("value-imported", main, &[("lib.clo", library)]);
    assert_reports(
        "value-imported",
        &sites,
        "E10219",
        &[
            ("'W' is not declared", site_in(main, "let y = W", "W;")),
            ("is not declared", site_in(main, "let q = lib.W", "lib.W")),
            ("is not declared", site_in(main, "let r = lib.Color", "lib.Color")),
            ("is not declared", site_in(main, "let s = lib.W.v", "lib.W")),
        ],
    );
}

#[test]
fn should_report_a_qualified_type_path_written_as_a_place_once() {
    let library = "module lib;\nexport struct W { v: i32; }\n";
    let main = "module m;\nimport { W } from lib;\nstruct S { v: i32; }\nfunc a(): void { lib.W.v = 1; }\nfunc b(): void { lib.W.v++; }\nfunc c(): void { m.S.v += 1; }\nfunc main(): i32 { return 0; }\n";
    let sites = reject_files("value-qualified-place", main, &[("lib.clo", library)]);
    assert_reports(
        "value-qualified-place",
        &sites,
        "E10219",
        &[
            ("'lib.W' is not declared", site_in(main, "func a()", "lib.W")),
            ("'lib.W' is not declared", site_in(main, "func b()", "lib.W")),
            ("'m.S' is not declared", site_in(main, "func c()", "m.S")),
        ],
    );
}

#[test]
fn should_read_a_module_global_before_a_type_of_a_longer_module_path() {
    // `a.b` is a global of module `a`, and module `a.b` also exports a type
    // `c`: the path `a.b.c` reads the global's member, so a write keeps the
    // report a module-path write has, with no undeclared-name report.
    let outer = "module a;\nexport struct S { c: i32; }\nexport let b: S = S { c: 1 };\n";
    let inner = "module a.b;\nexport struct c { v: i32; }\n";
    let main = "module m;\nfunc main(): i32 {\n    a.b.c = 5;\n    return 0;\n}\n";
    let sites = reject_files("value-module-global-first", main, &[("a.clo", outer), ("ab.clo", inner)]);
    assert_eq!(codes(&sites), ["E10221"], "{sites:?}");
}

#[test]
fn should_keep_only_the_constant_report_for_a_qualified_type_name_in_a_constant() {
    let library = "module lib;\nexport struct W { v: i32; }\n";
    let main = "module m;\nimport { W } from lib;\nenum E: u8 { a, b }\nconst K: i32 = lib.W;\nfunc f(n: i32): i32 {\n    switch (n) {\n        case m.E: return 1;\n        default: return 0;\n    }\n    return 9;\n}\nfunc main(): i32 { return 0; }\n";
    let sites = reject_files("value-qualified-const", main, &[("lib.clo", library)]);
    assert_eq!(codes(&sites), ["E10224", "E10224"], "{sites:?}");
}

#[test]
fn should_reject_type_names_passed_to_len_or_used_as_a_dot_call_receiver() {
    let source = program(TYPE_DECLS, "    let n = len(W);\n    let k = len(Color);\n    let m = W.len();");
    let sites = reject("value-len", &source);
    assert_reports(
        "value-len",
        &sites,
        "E10219",
        &[
            ("'W' is not declared", site_in(&source, "len(W)", "W)")),
            ("'Color' is not declared", site_in(&source, "len(Color)", "Color)")),
            ("'W' is not declared", site_in(&source, "W.len()", "W.len()")),
        ],
    );
}

#[test]
fn should_keep_the_len_report_for_a_dot_call_on_an_enum_name() {
    let source = program(TYPE_DECLS, "    let c = Color.len();");
    reject_once("value-enum-len", &source, "E10200", "len is not defined for 'Color'", "Color.len()");
}

#[test]
fn should_keep_only_the_constant_report_for_a_type_name_in_a_constant() {
    let source = program(&format!("{TYPE_DECLS}\nconst K: i32 = W;"), "");
    reject_once("value-const", &source, "E10224", "expression is not constant", "W;");
}

#[test]
fn should_accept_type_names_in_type_positions_member_paths_and_behind_a_local() {
    let source = program(
        &format!(
            "{TYPE_DECLS}\n\
             func shadow(): i32 {{\n    let Color: i32 = 1;\n    let y = Color;\n    return y;\n}}\n\
             func area(w: W): i32 {{ return w.v; }}"
        ),
        "    let c = Color.green;\n    let w: W = W { v: 3 };\n    let k: Color = Color.red;\n    println($\"{shadow()} {u8(c)} {area(w)} {u8(k)}\");",
    );
    assert_eq!(accept_and_run("value-controls", &source), "1 1 3 0\n");
}

// ---------------------------------------------------------------------------
// Integer-only operators.
//
// `%`, `&`, `|`, `^`, `<<`, and `>>` need integer operands. A rejected one
// reports `E10222` once, at the operand that lacks the operator, and its
// result has no type, exactly as a rejected `+` has none: nothing that uses
// the result reports again. A module's own `Box` is an ordinary name, not
// the built-in `Box`.
// ---------------------------------------------------------------------------

#[test]
fn should_report_a_rejected_bitwise_and_once() {
    let source = program("", "    let x: bool = true;\n    let a = x & 1;");
    reject_once("int-and", &source, "E10222", "operator '&' is not defined for 'bool'", "x & 1");
}

#[test]
fn should_not_report_again_where_a_rejected_bitwise_and_is_used() {
    let source = program("", "    let x: bool = true;\n    let y: i32 = 1;\n    let b = y + (x & 1);");
    reject_once("int-and-nested", &source, "E10222", "operator '&' is not defined for 'bool'", "x & 1");
}

#[test]
fn should_report_each_rejected_integer_only_operator_once() {
    for (tag, decl, statement, op, ty) in [
        ("int-rem", "let x: bool = true;", "let a = x % 2;", "%", "bool"),
        ("int-or", "let x: bool = true;", "let a = x | 1;", "|", "bool"),
        ("int-xor", "let x: bool = true;", "let a = x ^ 1;", "^", "bool"),
        ("int-shl", "let x: bool = true;", "let a = x << 1;", "<<", "bool"),
        ("int-shr", "let x: bool = true;", "let a = x >> 1;", ">>", "bool"),
        ("int-rem-assign", "let z: f64 = 1.0;", "z %= 2;", "%", "f64"),
    ] {
        let source = program("", &format!("    {decl}\n    {statement}"));
        let sites = reject(tag, &source);
        assert_eq!(codes(&sites), ["E10222"], "{tag}: {sites:?}");
        assert!(
            sites[0].0.contains(&format!("operator '{op}' is not defined for '{ty}'")),
            "{tag}: {sites:?}"
        );
    }
}

#[test]
fn should_treat_a_module_enum_named_box_as_an_ordinary_enum() {
    let source = program("enum Box: u8 { a }", "    let n = Box.len();");
    reject_once("int-box-enum", &source, "E10200", "len is not defined for 'Box'", "Box.len()");
}

#[test]
fn should_report_a_rejected_bitwise_and_once_in_a_generic_body_and_its_twin() {
    let generic = program(
        "func f<T>(x: T, n: i32): bool { return (x & 1) != n; }",
        "    println($\"{f(true, 1)}\");",
    );
    reject_once("int-and-generic", &generic, "E10222", "operator '&' is not defined for 'bool'", "x & 1");
    let twin = program(
        "",
        "    let b: bool = true;\n    let n: i32 = 1;\n    println($\"{(b & 1) != n}\");",
    );
    reject_once("int-and-twin", &twin, "E10222", "operator '&' is not defined for 'bool'", "b & 1");
}

// ---------------------------------------------------------------------------
// Negated literals beside a float.
//
// Beside a float, a literal is judged against `i32`. A negated hex or binary
// literal is judged by its value with the sign applied, exactly as its
// decimal twin: one outside the `i32` range reports `E10202 literal does not
// fit 'i32'` at the negated literal, and the operator around it reports what
// the twin's operator reports.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_negated_hex_or_binary_literal_outside_i32_beside_a_float() {
    for (tag, expression, literal) in [
        ("neg-hex-eq", "f == -0xFFFFFFFF", "-0xFFFFFFFF"),
        ("neg-hex-eq-left", "-0xFFFFFFFF == f", "-0xFFFFFFFF"),
        ("neg-hex-ne", "f != -0x80000001", "-0x80000001"),
        ("neg-bin-eq", "f == -0b100000000000000000000000000000001", "-0b100000000000000000000000000000001"),
    ] {
        let source = program("", &format!("    let f: f64 = 1.0;\n    let b = {expression};\n    println($\"{{b}}\");"));
        reject_once(tag, &source, "E10202", "literal does not fit 'i32'", literal);
    }
}

#[test]
fn should_report_what_the_decimal_twin_reports_for_every_negated_form_beside_a_float() {
    for (tag, hex, decimal) in [
        ("neg-twin-lt", "let b = f < -0xFFFFFFFF;", "let b = f < -4294967295;"),
        ("neg-twin-add", "let b = f + -0xFFFFFFFF;", "let b = f + -4294967295;"),
        ("neg-twin-paren", "let b = f == -(0xFFFFFFFF);", "let b = f == -(4294967295);"),
        ("neg-twin-double", "let b = f == - -0xFFFFFFFF;", "let b = f == - -4294967295;"),
        ("neg-twin-compound", "f += -0xFFFFFFFF;", "f += -4294967295;"),
    ] {
        let twin = program("", &format!("    let f: f64 = 1.0;\n    {decimal}"));
        let expected = codes(&reject(&format!("{tag}-decimal"), &twin));
        assert!(!expected.is_empty(), "{tag}: the decimal twin must report");
        let source = program("", &format!("    let f: f64 = 1.0;\n    {hex}"));
        let sites = reject(tag, &source);
        assert_eq!(codes(&sites), expected, "{tag}: {sites:?}");
    }
}

#[test]
fn should_report_a_stacked_negation_at_the_inner_negated_literal_as_the_decimal_twin() {
    let twin = program("", "    let f: f64 = 1.0;\n    let b = f == - -4294967295;");
    reject_once("neg-site-decimal", &twin, "E10202", "literal does not fit 'i32'", "-4294967295");
    let source = program("", "    let f: f64 = 1.0;\n    let b = f == - -0xFFFFFFFF;");
    reject_once("neg-site-hex", &source, "E10202", "literal does not fit 'i32'", "-0xFFFFFFFF");
}

#[test]
fn should_accept_negated_hex_literals_inside_i32_and_full_width_unsigned_hex() {
    let source = program(
        "",
        "    let f: f64 = 1.0;\n    let u: u32 = 0xFFFFFFFF;\n    println($\"{f == -0x7FFFFFFF} {u}\");",
    );
    assert_eq!(accept_and_run("neg-hex-controls", &source), "false 4294967295\n");
}

// ---------------------------------------------------------------------------
// Duplicate `case` and `default` labels.
//
// A `switch` is C-exact, and C forbids two labels with the same value and a
// second `default`. Every `case` label is folded with the constant folder,
// enum members to their values; a label whose folded value an earlier label
// of the same `switch` already has reports `E10229 duplicate case value
// {value}` at the later label, in decimal, and each `default` after the
// first reports `E10230 duplicate default label`. A label that already
// reported (it does not fold, or does not fit the scrutinee's type) is not
// compared, and a nested `switch` has labels of its own.
// ---------------------------------------------------------------------------

/// The `file:line:column` site of the `n`th (1-based) `needle` in `source`.
fn site_nth(source: &str, needle: &str, n: usize) -> String {
    let mut offset = 0;
    for _ in 0..n {
        let found = source[offset..]
            .find(needle)
            .unwrap_or_else(|| panic!("`{needle}` does not occur {n} times in the source"));
        offset += found + 1;
    }
    let offset = offset - 1;
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1) + 1;
    format!("main.clo:{line}:{column}")
}

/// A module with the declarations `decls`, a function `f` whose `switch`
/// on `n` of type `scrutinee` holds `labels`, and a `main` that calls it
/// with `argument`.
fn switch_program(decls: &str, scrutinee: &str, labels: &str, argument: &str) -> String {
    program(
        &format!(
            "{decls}\nfunc f(n: {scrutinee}): i32 {{\n    switch (n) {{\n{labels}\n    }}\n    return 9;\n}}"
        ),
        &format!("    println($\"{{f({argument})}}\");"),
    )
}

#[test]
fn should_reject_a_case_label_whose_folded_value_repeats_an_earlier_one() {
    let source = switch_program(
        "const A: i32 = 4;",
        "i32",
        "        case 8: return 1;\n        case A * 2: return 2;\n        default: return 0;",
        "1",
    );
    reject_once("dup-case-folded", &source, "E10229", "duplicate case value 8", "A * 2:");
}

#[test]
fn should_compare_hex_and_decimal_labels_by_value() {
    let source = switch_program("", "i32", "        case 0x10: return 1;\n        case 16: return 2;", "1");
    reject_once("dup-case-radix", &source, "E10229", "duplicate case value 16", "16:");
}

#[test]
fn should_reject_a_repeated_enum_member_label() {
    let source = switch_program(
        "enum Color: u8 { red, green }",
        "Color",
        "        case Color.red: return 1;\n        case Color.red: return 2;",
        "Color.red",
    );
    let sites = reject("dup-case-enum", &source);
    assert_reports(
        "dup-case-enum",
        &sites,
        "E10229",
        &[("duplicate case value 0", site_nth(&source, "Color.red:", 2))],
    );
}

#[test]
fn should_reject_every_later_repeat_of_a_label() {
    let source = switch_program(
        "",
        "i32",
        "        case 1: return 1;\n        case 1: return 2;\n        case 1: return 3;",
        "1",
    );
    let sites = reject("dup-case-three", &source);
    assert_reports(
        "dup-case-three",
        &sites,
        "E10229",
        &[
            ("duplicate case value 1", site_nth(&source, "1:", 2)),
            ("duplicate case value 1", site_nth(&source, "1:", 3)),
        ],
    );
}

#[test]
fn should_print_a_negative_repeated_label_in_decimal() {
    let source = switch_program("", "i8", "        case -1: return 1;\n        case -1: return 2;", "1");
    let sites = reject("dup-case-negative", &source);
    assert_reports(
        "dup-case-negative",
        &sites,
        "E10229",
        &[("duplicate case value -1", site_nth(&source, "-1:", 2))],
    );
}

#[test]
fn should_reject_a_repeated_label_in_a_generic_body_once() {
    let source = program(
        "func sw<T>(x: T): i32 {\n    switch (x) {\n        case 1: return 1;\n        case 1: return 2;\n    }\n    return 0;\n}",
        "    println($\"{sw<i32>(1)} {sw<u8>(1)}\");",
    );
    let sites = reject("dup-case-generic", &source);
    assert_reports(
        "dup-case-generic",
        &sites,
        "E10229",
        &[("duplicate case value 1", site_nth(&source, "1:", 2))],
    );
}

#[test]
fn should_not_compare_a_label_that_is_not_constant() {
    let source = switch_program(
        "",
        "i32",
        "        case n: return 1;\n        case 1: return 2;\n        case n: return 3;",
        "1",
    );
    let sites = reject("dup-case-unfolded", &source);
    assert_eq!(codes(&sites), ["E10224", "E10224"], "{sites:?}");
}

#[test]
fn should_reject_every_default_after_the_first() {
    let two = switch_program("", "i32", "        default: return 1;\n        default: return 2;", "1");
    let sites = reject("dup-default-two", &two);
    assert_reports(
        "dup-default-two",
        &sites,
        "E10230",
        &[("duplicate default label", site_nth(&two, "default:", 2))],
    );
    let three = switch_program(
        "",
        "i32",
        "        default: return 1;\n        case 1: return 2;\n        default: return 3;\n        default: return 4;",
        "1",
    );
    let sites = reject("dup-default-three", &three);
    assert_reports(
        "dup-default-three",
        &sites,
        "E10230",
        &[
            ("duplicate default label", site_nth(&three, "default:", 2)),
            ("duplicate default label", site_nth(&three, "default:", 3)),
        ],
    );
}

#[test]
fn should_mark_only_the_default_keyword_of_a_repeated_default() {
    let source = switch_program("", "i32", "        default: return 1;\n        default: return 2;", "1");
    let scratch = ScratchDir::new("dup-default-span");
    let source_path = scratch.write("main.clo", &source);
    let command = args(&[
        "--profile",
        "host",
        "--diagnostics=json",
        "-o",
        &scratch.path().join("out.c").display().to_string(),
        &source_path.display().to_string(),
    ]);
    let run = run_bounded("dup-default-span", Path::new(env!("CARGO_BIN_EXE_clc")), &command, &[], COMPILER_TIMEOUT);
    assert_ne!(run.status.code(), Some(0), "the repeated default is rejected");
    let report = run
        .stdout
        .lines()
        .chain(run.stderr.lines())
        .find(|line| line.contains("\"E10230\""))
        .unwrap_or_else(|| panic!("no E10230 report: {}{}", run.stdout, run.stderr));
    let at = site_nth(&source, "default:", 2);
    let (line, column) = at.trim_start_matches("main.clo:").split_once(':').expect("a line and a column");
    let end_column: usize = column.parse::<usize>().expect("a column") + "default".len();
    assert!(report.contains(&format!("\"line\":{line},\"column\":{column},")), "{report}");
    assert!(report.contains(&format!("\"endLine\":{line},\"endColumn\":{end_column}}}")), "{report}");
}

#[test]
fn should_not_compare_a_label_that_does_not_fit_the_scrutinee() {
    let source = switch_program(
        "",
        "u8",
        "        case 0: return 1;\n        case 256: return 2;\n        case 255: return 3;\n        case -1: return 4;",
        "1",
    );
    let sites = reject("dup-case-unfit", &source);
    assert_reports(
        "dup-case-unfit",
        &sites,
        "E10202",
        &[
            ("literal does not fit 'u8'", site(&source, "256:")),
            ("literal does not fit 'u8'", site(&source, "-1:")),
        ],
    );
}

#[test]
fn should_accept_distinct_labels_with_one_default_anywhere_and_nested_switches() {
    let source = program(
        "func first(n: i32): i32 {\n    switch (n) {\n        default: return 0;\n        case 1: return 1;\n        case 2: return 2;\n    }\n    return 9;\n}\n\
         func middle(n: i32): i32 {\n    switch (n) {\n        case 1: return 1;\n        default: return 0;\n        case 2: return 2;\n    }\n    return 9;\n}\n\
         func last(n: i32): i32 {\n    switch (n) {\n        case 1: return 1;\n        case 2: return 2;\n        default: return 0;\n    }\n    return 9;\n}\n\
         func nested(n: i32, m: i32): i32 {\n    switch (n) {\n        case 1:\n            switch (m) {\n                case 1: return 11;\n                case 2: return 12;\n                default: return 10;\n            }\n            return 19;\n        case 2: return 2;\n        default: return 0;\n    }\n    return 9;\n}",
        "    println($\"{first(2)} {first(5)} {middle(2)} {middle(5)} {last(1)} {last(7)} {nested(1, 2)} {nested(1, 1)} {nested(2, 1)}\");",
    );
    assert_eq!(accept_and_run("labels-controls", &source), "2 0 2 0 1 0 12 11 2\n");
}

#[test]
fn should_compare_sizeof_labels_by_the_size_the_target_gives() {
    // On the host, `S` is padded to 8 bytes and a pointer has 8 bytes, as the
    // emitted C measures them, so `sizeof(S)` beside `5` and `sizeof(raw u8)`
    // beside `4` are distinct labels, and `sizeof(S)` beside `8` repeats.
    let decls = "struct S { a: u8; b: u32; }\n\
         func f(n: usize): i32 {\n    switch (n) {\n        case sizeof(S): return 1;\n        case 5: return 2;\n        default: return 0;\n    }\n    return 9;\n}\n\
         func g(n: usize): i32 {\n    switch (n) {\n        case sizeof(raw u8): return 1;\n        case 4: return 2;\n        default: return 0;\n    }\n    return 9;\n}";
    let source = program(decls, "    println($\"{f(8)} {f(5)} {g(8)} {g(4)}\");");
    assert_eq!(accept_and_run("dup-case-sizeof-distinct", &source), "1 2 1 2\n");
    let repeat = switch_program(
        "struct S { a: u8; b: u32; }",
        "usize",
        "        case sizeof(S): return 1;\n        case 8: return 2;",
        "8",
    );
    reject_once("dup-case-sizeof-repeat", &repeat, "E10229", "duplicate case value 8", "8:");
}

#[test]
fn should_reject_a_repeated_bool_label() {
    let source = switch_program("", "bool", "        case true: return 1;\n        case true: return 2;", "true");
    let sites = reject("dup-case-bool", &source);
    assert_reports(
        "dup-case-bool",
        &sites,
        "E10229",
        &[("duplicate case value true", site_nth(&source, "true:", 2))],
    );
}

#[test]
fn should_explain_both_duplicate_label_codes() {
    for (code, message, help) in [
        ("E10229", "duplicate case value {value}", "give every label a distinct value"),
        ("E10230", "duplicate default label", "keep one default per switch"),
    ] {
        let run = run_bounded(
            &format!("explain-{code}"),
            Path::new(env!("CARGO_BIN_EXE_clorraine")),
            &args(&["--explain", code]),
            &[],
            COMPILER_TIMEOUT,
        );
        assert_eq!(run.status.code(), Some(0), "{code}: {}", run.stderr);
        let text = format!("{}{}", run.stdout, run.stderr);
        assert!(text.contains(&format!("{code}: {message}")), "{code}: {text}");
        assert!(text.contains(&format!("help: {help}")), "{code}: {text}");
    }
}

// ---------------------------------------------------------------------------
// Constant extents.
//
// An extent measures exactly what it names. An inner extent of a `sizeof`
// operand that does not fold reports `E10224` at itself instead of turning
// the operand into a slice; a `sizeof`, `offsetof`, or `len` whose measured
// value depends on a type parameter reports `E10224` at the intrinsic, and a
// struct named like the type parameter never stands in for it. A measure
// that mentions a type parameter without depending on it (`raw T`, `T[]`,
// `func(T): T`) folds as before. A generic field whose extent is a `const`
// is a fixed array at every instance, not a view.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_a_sizeof_operand_whose_inner_extent_is_not_constant() {
    let source = program(
        "let G: usize = 4;\nstruct X { v: u8[sizeof(u8[G])]; }",
        "    let x = X {};\n    println($\"{len(x.v)}\");",
    );
    reject_once("extent-inner-let", &source, "E10224", "expression is not constant", "G])");
}

#[test]
fn should_reject_a_type_parameter_measured_in_a_struct_extent() {
    for (tag, extra) in [("extent-param", ""), ("extent-param-struct", "struct T { a: u32; }\n")] {
        let source = program(
            &format!("{extra}struct Gn<T> {{ buf: u8[sizeof(T)]; v: T; }}"),
            "    let g = Gn<u8> {};\n    println($\"{len(g.buf)}\");",
        );
        reject_once(tag, &source, "E10224", "expression is not constant", "sizeof(T)");
    }
}

#[test]
fn should_reject_every_measure_that_depends_on_a_type_parameter() {
    for (tag, extra) in [("extent-measures", ""), ("extent-measures-struct", "struct T { a: u32; }\n")] {
        let source = program(
            &format!("{extra}struct A<T> {{ buf: u8[sizeof(T[4])]; v: T; }}\nstruct B<T> {{ buf: u8[len(T[2])]; v: T; }}"),
            "    let a = A<u8> {};\n    let b = B<u8> {};\n    println($\"{len(a.buf)} {len(b.buf)}\");",
        );
        let sites = reject(tag, &source);
        assert_reports(
            tag,
            &sites,
            "E10224",
            &[
                ("expression is not constant", site(&source, "sizeof(T[4])")),
                ("expression is not constant", site(&source, "len(T[2])")),
            ],
        );
    }
}

#[test]
fn should_fold_measures_that_do_not_depend_on_a_type_parameter() {
    let source = program(
        "let G2: u8[4] = [; 0];\n\
         struct P<T> { a: u8[sizeof(raw T)]; b: u8[sizeof(T[])]; c: u8[sizeof(func(T): T)]; v: T; }\n\
         struct Twin { a: u8[sizeof(raw u8)]; b: u8[sizeof(u8[])]; c: u8[sizeof(func(u8): u8)]; }\n\
         struct Q { a: u8[sizeof(u8[len(G2)])]; }",
        "    let p = P<u8> {};\n    let t = Twin {};\n    let q = Q {};\n    println($\"{len(p.a)} {len(p.b)} {len(p.c)}\");\n    println($\"{len(t.a)} {len(t.b)} {len(t.c)}\");\n    println($\"{len(q.a)}\");",
    );
    let output = accept_and_run("extent-fixed-measures", &source);
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 3, "{output}");
    assert_eq!(lines[0], lines[1], "the generic lengths equal the concrete twin's: {output}");
    assert_eq!(lines[2], "4", "{output}");
}

#[test]
fn should_fold_a_constant_whose_measure_only_points_at_a_struct_that_reads_it() {
    // A pointer, a view, or a function type has a fixed size, and a field
    // after the one `offsetof` names does not move it, so a struct that
    // reads the constant in its extent through such a measure is no cycle.
    for (tag, decls, field, expected) in [
        ("measure-raw-field", "const X: usize = sizeof(S);\nstruct S { p: raw T; }\nstruct T { a: u8[X]; }", "T {}.a", "8"),
        ("measure-raw-self", "const HDR: usize = sizeof(raw Packet);\nconst BODY: usize = HDR * 4;\nstruct Packet { next: raw Packet; body: u8[BODY]; }", "Packet {}.body", "32"),
        ("measure-raw-sum", "const X: usize = sizeof(raw T) + 1;\nstruct T { a: u8[X]; }", "T {}.a", "9"),
        ("measure-view", "const X: usize = sizeof(T[]);\nstruct T { a: u8[X]; }", "T {}.a", "16"),
        ("measure-function", "const X: usize = sizeof(func(T): i32);\nstruct T { a: u8[X]; }", "T {}.a", "8"),
        ("measure-offsetof-later", "const X: usize = offsetof(S, b) + 3;\nstruct S { a: u8; b: u8; c: u8[X]; }", "S {}.c", "4"),
        ("measure-function-field", "const X: usize = sizeof(S) + 1;\nstruct S { f: func(u8[X]): i32; q: u8; }\nstruct T { a: u8[X]; }", "T {}.a", "17"),
    ] {
        let (receiver, member) = field.rsplit_once('.').expect("a field path");
        let body = format!("    let v = {receiver};\n    println($\"{{len(v.{member})}}\");");
        let source = program(decls, &body);
        assert_eq!(accept_and_run(tag, &source), format!("{expected}\n"), "{tag}");
    }
}

#[test]
fn should_not_let_a_struct_named_like_a_type_parameter_stand_in_for_it_in_a_chain() {
    let source = program(
        "struct T { a: u8[K]; }\nstruct S<T> { v: T; }\nstruct Q { q: u8[sizeof(S<u16>)]; }\nconst K: usize = sizeof(Q);",
        "    let t = T {};\n    println($\"{len(t.a)} {K}\");",
    );
    assert_eq!(accept_and_run("measure-param-struct", &source), "2 2\n");
}

#[test]
fn should_report_a_non_constant_inner_extent_of_a_constant_once() {
    let source = program("let G: usize = 4;\nconst X: usize = sizeof(u8[G]);", "    println($\"{X}\");");
    reject_once("extent-inner-const", &source, "E10224", "expression is not constant", "G]);");
}

#[test]
fn should_accept_a_generic_field_whose_extent_is_a_constant() {
    let source = program(
        "const K: usize = 4;\nstruct V<T> { a: T[K]; }",
        "    let v = V<u8> {};\n    let w = V<i32> {};\n    println($\"{len(v.a)} {len(w.a)}\");",
    );
    assert_eq!(accept_and_run("extent-const-field", &source), "4 4\n");
}

#[test]
fn should_keep_rejecting_a_view_typed_generic_field() {
    let source = program("struct R<T> { a: T[]; }", "    let r = R<u8> {};");
    reject_once("extent-view-field", &source, "E10205", "view-typed field 'a' is not allowed", "a: T[]");
}

// ---------------------------------------------------------------------------
// Constant chains through intrinsics and enum members.
//
// A constant may name another through a `sizeof` or `offsetof` operand's
// extents, through an enum member's value, or beside a `len`; a long chain
// of them folds and prints its value. An enum member folds from the members
// declared before it only, so a constant that names an earlier member may
// be named by a later member's value.
// ---------------------------------------------------------------------------

/// The declarations of a chain of `length` constants of one shape after
/// `C0 = 7`, and the value the last one has.
fn constant_chain(shape: char, length: usize) -> (String, i64) {
    let mut decls = String::new();
    match shape {
        'c' => decls.push_str("const C0: i32 = 7;\n"),
        'd' => decls.push_str("let G: u8[4] = [; 0];\nconst C0: usize = 7;\n"),
        _ => decls.push_str("const C0: usize = 7;\n"),
    }
    for k in 1..=length {
        let previous = k - 1;
        let line = match shape {
            'a' => format!("const C{k}: usize = sizeof(u8[C{previous}]);\n"),
            'b' => format!("struct S{k} {{ a: u8[C{previous}]; b: u8; }}\nconst C{k}: usize = offsetof(S{k}, b);\n"),
            'c' => format!("enum E{k}: i32 {{ a = C{previous} }}\nconst C{k}: i32 = i32(E{k}.a) + 1;\n"),
            _ => format!("const C{k}: usize = C{previous} + len(G);\n"),
        };
        decls.push_str(&line);
    }
    let length = length as i64;
    let value = match shape {
        'c' => 7 + length,
        'd' => 7 + 4 * length,
        _ => 7,
    };
    (decls, value)
}

#[test]
fn should_fold_constant_chains_through_intrinsics_and_enum_members() {
    for shape in ['a', 'b', 'c', 'd'] {
        let (decls, value) = constant_chain(shape, 40);
        let source = program(&decls, "    println($\"{C40}\");");
        assert_eq!(accept_and_run(&format!("chain-{shape}"), &source), format!("{value}\n"), "shape {shape}");
    }
}

#[test]
fn should_fold_an_enum_member_from_the_members_before_it_only() {
    let source = program(
        "enum E: u8 { a = 1, b, c = K }\nconst K: u8 = u8(E.b) + 10;",
        "    println($\"{K} {u8(E.c)}\");",
    );
    assert_eq!(accept_and_run("enum-prefix", &source), "12 12\n");
}

// ---------------------------------------------------------------------------
// Too-large types that are never written.
//
// A type larger than the profile allows is rejected where it is written, and
// also where a literal builds it: an array or struct literal whose own type
// is too large reports `E11202 type '{type}' is too large for profile
// '{profile}' ({size} bytes)` at the literal, wherever it appears, once per
// cause (at the innermost too-large literal). In a generic body, a literal or
// a written local type that is too large at an instance reports once, at
// the site in the body, naming the instance type; a type argument that is
// itself too large was reported where it was built, so the body adds nothing.
// ---------------------------------------------------------------------------

/// The declarations the too-large cases share: a 1 GiB struct, a generic
/// pair, and generic functions that build, hold, or take a pair or value.
const SIZE_DECLS: &str = "struct Mid { b: u8[1073741824]; }\n\
     struct W2<T> { x: T; y: T; }\n\
     func make<T>(): i32 { let w = W2<T> {}; return 0; }\n\
     func hold<T>(): i32 { let w: W2<T>; return 0; }\n\
     func sz<T>(x: T): i32 { return 0; }";

/// A program over the shared declarations whose `main` first declares the
/// 1 GiB local `a` and then holds `body`.
fn size_program(body: &str) -> String {
    program(SIZE_DECLS, &format!("    let a: u8[1073741824] = [; 0];\n{body}"))
}

/// The message of a too-large report for `ty` of `size` bytes on the host.
fn too_large(ty: &str, size: &str) -> String {
    format!("type '{ty}' is too large for profile 'host' ({size} bytes)")
}

#[test]
fn should_reject_an_array_literal_whose_type_is_too_large() {
    let source = size_program("    let b = [a, a];");
    reject_once("size-array", &source, "E11202", &too_large("u8[2][1073741824]", "2147483648"), "[a, a]");
}

#[test]
fn should_reject_a_struct_literal_whose_type_is_too_large() {
    let source = size_program("    let w = W2<Mid> {};");
    reject_once("size-struct", &source, "E11202", &too_large("W2<Mid>", "2147483648"), "W2<Mid> {}");
}

#[test]
fn should_reject_a_too_large_literal_in_any_position() {
    let source = size_program("    let r = sz([a, a]);\n    let e = [a, a][1][0];\n    let n = len([a, a]);");
    let sites = reject("size-positions", &source);
    let message = too_large("u8[2][1073741824]", "2147483648");
    assert_reports(
        "size-positions",
        &sites,
        "E11202",
        &[
            (message.as_str(), site_in(&source, "let r", "[a, a]")),
            (message.as_str(), site_in(&source, "let e", "[a, a]")),
            (message.as_str(), site_in(&source, "let n", "[a, a]")),
        ],
    );
}

#[test]
fn should_reject_each_arm_of_a_conditional_that_builds_a_too_large_literal() {
    let source = size_program("    let c = true;\n    let b = c ? [a, a] : [a, a];");
    let sites = reject("size-arms", &source);
    let message = too_large("u8[2][1073741824]", "2147483648");
    assert_reports(
        "size-arms",
        &sites,
        "E11202",
        &[
            (message.as_str(), site_in(&source, "c ? ", "[a, a]")),
            (message.as_str(), site_in(&source, ": [a", "[a, a]")),
        ],
    );
}

#[test]
fn should_reject_only_the_innermost_too_large_literal() {
    let source = size_program("    let b = [[a, a]];");
    reject_once("size-nested", &source, "E11202", &too_large("u8[2][1073741824]", "2147483648"), "[a, a]");
}

#[test]
fn should_reject_a_literal_in_a_generic_body_once_naming_the_instance() {
    let source = size_program("    let r = make<u8[1073741824]>();\n    let s = make<u8[1073741824]>();");
    reject_once(
        "size-generic-literal",
        &source,
        "E11202",
        &too_large("W2<u8[1073741824]>", "2147483648"),
        "W2<T> {}",
    );
}

#[test]
fn should_reject_a_too_large_argument_once_at_the_argument() {
    let source = size_program("    let r = sz([a, a]);");
    reject_once("size-argument", &source, "E11202", &too_large("u8[2][1073741824]", "2147483648"), "[a, a]");
}

#[test]
fn should_accept_literals_within_the_limit_and_keep_the_written_report() {
    // A literal of exactly the limit is accepted. Its C holds a 1 GiB local,
    // which the assembler cannot write under the suite's file-size bound, so
    // only the front end judges it; the smaller controls build.
    let at_limit = size_program("    let b = [a];");
    accept("size-at-limit", &at_limit);
    let source = program(SIZE_DECLS, "    let w = W2<u8[1024]> {};\n    let r = make<u8[1024]>();");
    accept_and_build("size-controls", &source);
    let written = size_program("    let b: u8[2][1073741824];");
    reject_once("size-written", &written, "E11202", &too_large("u8[2][1073741824]", "2147483648"), "u8[2][1073741824];");
}

#[test]
fn should_reject_a_too_large_type_written_anywhere_in_a_generic_body_once() {
    // A signature's return type, a call or literal type argument, and a
    // `sizeof` operand are written types of the body too; each reports once
    // at its instance, naming the instance type, as its concrete twin does.
    let pair = too_large("W2<u8[1073741824]>", "2147483648");
    for (tag, decl, call, context, message) in [
        ("size-return-array", "func dup<T>(x: T): T[2] { return [x, x]; }", "let b = dup(a);", "func dup", too_large("u8[2][1073741824]", "2147483648")),
        ("size-return-struct", "func wrap<T>(x: T): W2<T> { return W2<T> { x: x, y: x }; }", "let b = wrap(a);", "func wrap", pair.clone()),
        ("size-call-argument", "func outer<T>(): i32 { return make<W2<T>>(); }", "let b = outer<u8[1073741824]>();", "func outer", pair.clone()),
        ("size-literal-argument", "struct G<T> { f: T; }\nfunc outer2<T>(): i32 { let g = G<W2<T>> {}; return 0; }", "let b = outer2<u8[1073741824]>();", "func outer2", pair.clone()),
        ("size-sizeof", "func sizo<T>(): usize { return sizeof(W2<T>); }", "let b = sizo<u8[1073741824]>();", "func sizo", pair.clone()),
    ] {
        let source = program(
            &format!("{SIZE_DECLS}\n{decl}"),
            &format!("    let a: u8[1073741824] = [; 0];\n    {call}"),
        );
        let needle = if tag == "size-return-array" { "T[2]" } else { "W2<T>" };
        let sites = reject(tag, &source);
        assert_reports(tag, &sites, "E11202", &[(message.as_str(), site_in(&source, context, needle))]);
    }
}

#[test]
fn should_reject_a_written_local_type_in_a_generic_body_once_naming_the_instance() {
    let source = size_program("    let r = hold<u8[1073741824]>();\n    let s = hold<u8[1073741824]>();");
    reject_once(
        "size-generic-written",
        &source,
        "E11202",
        &too_large("W2<u8[1073741824]>", "2147483648"),
        "W2<T>;",
    );
}

// ---------------------------------------------------------------------------
// Per-instance parity for orderings, pointer arithmetic, and compound stores.
//
// Each instance of a generic body is judged by the rule its concrete twin
// gets, reporting the twin's code at the twin's site, once per site:
//
// - an ordering between a member read of a type-parameter value and an
//   integer literal at a float member reports `E10200`, as `w.v < 1` does
//   with `w.v: f64`; a literal beside a bare `T` value, or beside a member
//   typed `T`, takes the instance type and stays accepted;
// - `raw ± integer` and `integer + raw` outside `unsafe` report `E10602`;
// - a compound assignment stores its result back into the target, and a
//   result that does not convert to the target's instance type reports
//   `E10200` at the value, as the plain form `z = z + n` does.
// ---------------------------------------------------------------------------

/// The generic record the parity cases read members of.
const PARITY_DECLS: &str = "struct W<T> { v: T; }\nstruct C<T> { v: T; }";

#[test]
fn should_reject_an_ordering_of_a_float_member_read_with_an_integer_literal() {
    for (tag, op) in [("ord-lt", "<"), ("ord-le", "<="), ("ord-gt", ">"), ("ord-ge", ">=")] {
        let source = program(
            &format!("{PARITY_DECLS}\nfunc f<U>(c: U): bool {{ return c.v {op} 1; }}"),
            "    let w = W<f64> { v: 2.5 };\n    println($\"{f(w)}\");",
        );
        reject_once(tag, &source, "E10200", "cannot convert 'f64' to 'i32' implicitly", "c.v");
    }
    // The literal on the left reports where its concrete twin `1 > w.v`
    // reports: at the literal, converting it to the member's type.
    let left = program(
        &format!("{PARITY_DECLS}\nfunc f<U>(c: U): bool {{ return 1 > c.v; }}"),
        "    let w = W<f64> { v: 2.5 };\n    println($\"{f(w)}\");",
    );
    reject_once("ord-left", &left, "E10200", "cannot convert 'i32' to 'f64' implicitly", "1 > c.v");
    let twin = program(PARITY_DECLS, "    let w = W<f64> { v: 2.5 };\n    println($\"{w.v < 1} {1 > w.v}\");");
    let sites = reject("ord-twin", &twin);
    assert_eq!(codes(&sites), ["E10200", "E10200"], "{sites:?}");
}

#[test]
fn should_keep_the_fit_report_for_a_wide_literal_beside_a_float_member() {
    let source = program(
        &format!("{PARITY_DECLS}\nfunc f<U>(c: U): bool {{ return c.v < 3000000000; }}"),
        "    let w = W<f64> { v: 2.5 };\n    println($\"{f(w)}\");",
    );
    reject_once("ord-wide", &source, "E10202", "literal does not fit 'i32'", "3000000000");
}

#[test]
fn should_accept_a_literal_beside_a_parameter_value_or_a_parameter_typed_member() {
    let source = program(
        &format!(
            "{PARITY_DECLS}\n\
             func lt<T>(x: T): bool {{ return x < 1; }}\n\
             func up<T>(x: T): T {{ return x + 1; }}\n\
             func ge<T>(x: T): bool {{ return 1 >= x; }}\n\
             func cm<T>(c: C<T>): bool {{ return c.v < 1; }}"
        ),
        "    println($\"{lt(2.5)} {up(2.5)} {ge(2.5)} {cm(C<f64> { v: 2.5 })}\");",
    );
    assert_eq!(accept_and_run("ord-controls", &source), "false 3.5 false false\n");
}

/// A program whose `main` makes the `raw i32` value `p` and then holds
/// `body`, after the declarations `decls`.
fn pointer_program(decls: &str, body: &str) -> String {
    program(decls, &format!("    let v: i32 = 5;\n    let p: raw i32 = unsafe raw i32(&v);\n{body}"))
}

#[test]
fn should_reject_generic_pointer_arithmetic_outside_unsafe() {
    let source = pointer_program("func inc<T>(x: T): T { return x + 1; }", "    let a = inc(p);");
    reject_once("ptr-inc", &source, "E10602", "pointer arithmetic requires 'unsafe'", "x + 1");
}

#[test]
fn should_reject_every_pointer_arithmetic_form_outside_unsafe() {
    for (tag, body, needle) in [("ptr-pre", "return 1 + x;", "1 + x"), ("ptr-dec", "return x - 1;", "x - 1")] {
        let source = pointer_program(&format!("func f<T>(x: T): T {{ {body} }}"), "    let a = f(p);");
        reject_once(tag, &source, "E10602", "pointer arithmetic requires 'unsafe'", needle);
    }
}

#[test]
fn should_report_pointer_arithmetic_once_when_the_pointer_is_declared_raw() {
    // The declaration already reports `k + x` with `k: raw i32`; an instance
    // adds nothing, as the concrete `k + n` reports once.
    let source = pointer_program("func g<T>(k: raw i32, x: T): raw i32 { return k + x; }", "    let a = g(p, 1);");
    reject_once("ptr-declared", &source, "E10602", "pointer arithmetic requires 'unsafe'", "k + x");
}

#[test]
fn should_report_the_store_when_a_pointer_is_added_into_an_integer_target() {
    // `z += y` with an integer `z` and a `raw` `y` stores a pointer into an
    // integer, as the concrete `k += p` reports.
    let source = pointer_program("func f<T>(x: T, y: raw i32): T { let z = x; z += y; return z; }", "    let a = f(1, p);");
    reject_once("ptr-into-integer", &source, "E10200", "cannot convert 'raw i32' to 'i32' implicitly", "y; return");
    let twin = pointer_program("", "    let k: i32 = 1;\n    k += p;");
    reject_once("ptr-into-integer-twin", &twin, "E10200", "cannot convert 'raw i32' to 'i32' implicitly", "p;\n    return");
}

#[test]
fn should_accept_generic_pointer_arithmetic_inside_unsafe_and_at_integers() {
    let source = pointer_program(
        "func safe<T>(x: T): T { unsafe { return x + 1; } }\n\
         func lam<T>(x: T): T { unsafe { let g = [] (y: T) => y + 1; return g(x); } }\n\
         func inc<T>(x: T): T { return x + 1; }",
        "    let a = safe(p);\n    let b = lam(p);\n    println($\"{inc(3)}\");",
    );
    accept_and_build("ptr-controls", &source);
    let difference = pointer_program("func diff<T>(x: T, y: T): T { return x - y; }", "    let d = diff(p, p);");
    reject_once("ptr-diff", &difference, "E10222", "operator '-' is not defined for 'raw i32'", "x - y");
}

#[test]
fn should_reject_a_compound_store_that_does_not_convert_to_the_instance_type() {
    let source = program(
        "func g<T>(x: T, n: i32): T { let z = x; z += n; return z; }",
        "    let a: i8 = 1;\n    println($\"{g(a, 2)}\");",
    );
    reject_once("store-name", &source, "E10200", "cannot convert 'i32' to 'i8' implicitly", "n; return");
}

#[test]
fn should_reject_a_compound_store_of_a_wider_operand() {
    for (tag, op, call, message) in [
        ("store-float", "+=", "h(f, d)", "cannot convert 'f64' to 'f32' implicitly"),
        ("store-bits", "|=", "h(u, w)", "cannot convert 'u16' to 'u8' implicitly"),
    ] {
        let source = program(
            &format!("func h<T, U>(x: T, y: U): T {{ let z = x; z {op} y; return z; }}"),
            &format!(
                "    let f: f32 = 1.0;\n    let d: f64 = 2.0;\n    let u: u8 = 1;\n    let w: u16 = 2;\n    println($\"{{{call}}}\");"
            ),
        );
        reject_once(tag, &source, "E10200", message, "y; return");
    }
}

#[test]
fn should_reject_a_compound_store_into_a_member_or_an_element() {
    for (tag, decls, call, needle) in [
        (
            "store-member",
            "struct C<T> { v: T; }\nfunc m<T>(d: C<T>, n: i32): T { let e = d; e.v += n; return e.v; }",
            "m(C<i8> { v: 1 }, 2)",
            "n; return",
        ),
        (
            "store-element",
            "func el<T>(x: T, n: i32): T { let z: T[2] = [x, x]; z[0] += n; return z[0]; }",
            "el(a, 2)",
            "n; return",
        ),
    ] {
        let source = program(decls, &format!("    let a: i8 = 1;\n    println($\"{{{call}}}\");"));
        reject_once(tag, &source, "E10200", "cannot convert 'i32' to 'i8' implicitly", needle);
    }
}

#[test]
fn should_accept_compound_stores_that_convert_at_the_instance() {
    let source = program(
        "func one<T>(x: T): T { let z = x; z += 1; return z; }\n\
         func g<T>(x: T, n: i32): T { let z = x; z += n; return z; }",
        "    let a: i8 = 1;\n    println($\"{one(a)} {one(1.5)} {g(5, 2)}\");",
    );
    assert_eq!(accept_and_run("store-controls", &source), "2 2.5 7\n");
}

#[test]
fn should_report_a_compound_store_once_and_not_after_a_rejected_operation() {
    let rejected = program(
        "func g<T>(x: T, n: i32): T { let z = x; z += n; return z; }",
        "    println($\"{g(true, 1)}\");",
    );
    reject_once("store-bool", &rejected, "E10222", "operator '+' is not defined for 'bool'", "z += n");
    let twice = program(
        "func g<T>(x: T, n: i32): T { let z = x; z += n; return z; }",
        "    let a: i8 = 1;\n    let b: i16 = 1;\n    println($\"{g(a, 1)} {g(b, 1)}\");",
    );
    reject_once("store-twice", &twice, "E10200", "cannot convert 'i32' to 'i8' implicitly", "n; return");
}
