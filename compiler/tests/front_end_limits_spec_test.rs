//! Specification tests for the front end's limits and checks.
//!
//! Each case writes a small Clorraine program, runs the built `clc` (or the
//! `clorraine` driver) on it as a child process, and asserts the result. The
//! front end must neither crash nor hang on any input, so every compiler run
//! has a ten-second limit, and a run that ends by a signal fails the case
//! instead of passing as a rejection.
//!
//! Cases that are accepted also build the emitted C with the strict host
//! flags and run the program. When `RDC_ASAN` is set, the program is built a
//! second time with AddressSanitizer and leak detection, and that build is
//! the one that runs.
//!
//! The nesting cases pin the source nesting limit: every level of source
//! nesting counts once, 1,024 levels are supported, and written types have a
//! separate limit of 64 levels. Deeper input reports one `E20009` per file,
//! on every route that parses source, and the compiler drops that file.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long one compiler run may take before the case fails as a hang.
const COMPILER_TIMEOUT: Duration = Duration::from_secs(10);

/// How long one built program may run before the case fails as a hang.
const RUN_TIMEOUT: Duration = Duration::from_secs(30);

/// The first line every nesting-limit report carries.
const NESTING_REPORT: &str = "error E20009: nesting is deeper than the compiler supports";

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
            "clc-fel-{}-{tag}-{sequence}",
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
    /// The largest resident set size seen while the process ran, in KiB,
    /// when the platform reports it.
    peak_kib: Option<u64>,
}

impl Run {
    /// Every error line on standard error.
    fn errors(&self) -> Vec<&str> {
        self.stderr
            .lines()
            .filter(|line| line.starts_with("error "))
            .collect()
    }

    /// Every diagnostic line (error or warning) on standard error.
    fn diagnostics(&self) -> Vec<&str> {
        self.stderr
            .lines()
            .filter(|line| line.starts_with("error ") || line.starts_with("warning "))
            .collect()
    }
}

/// The peak resident set size of a running process, in KiB, read from
/// `/proc/<pid>/status`; `None` where the file does not exist.
fn peak_rss_kib(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
}

/// Runs `program` with `args` under `limit`, capturing its output in files so
/// a large diagnostic stream cannot block the child.
///
/// The case fails when the process outlives the limit or ends by a signal: a
/// crash or a hang is never an acceptable answer from the compiler.
fn run_bounded(tag: &str, program: &Path, args: &[String], limit: Duration) -> Run {
    let scratch = ScratchDir::new(&format!("{tag}-io"));
    let stdout_path = scratch.path().join("stdout");
    let stderr_path = scratch.path().join("stderr");
    let stdout = std::fs::File::create(&stdout_path).expect("create the stdout capture");
    let stderr = std::fs::File::create(&stderr_path).expect("create the stderr capture");
    let started = Instant::now();
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .unwrap_or_else(|err| panic!("{tag}: cannot spawn {}: {err}", program.display()));
    let mut peak_kib = None;
    let status = loop {
        if let Some(kib) = peak_rss_kib(child.id()) {
            peak_kib = Some(peak_kib.map_or(kib, |seen: u64| seen.max(kib)));
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "{tag}: {} did not finish within {limit:?} (peak resident set {} KiB)",
                    program.display(),
                    peak_kib.map_or("unknown".to_owned(), |kib| kib.to_string())
                );
            }
            Err(err) => panic!("{tag}: cannot wait for {}: {err}", program.display()),
        }
    };
    let stdout = std::fs::read(&stdout_path).unwrap_or_default();
    let stderr = std::fs::read(&stderr_path).unwrap_or_default();
    let run = Run {
        status,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        peak_kib,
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

/// Runs the built `clc` with `args` under the compiler time limit.
fn run_clc(tag: &str, args: &[String]) -> Run {
    run_bounded(tag, Path::new(env!("CARGO_BIN_EXE_clc")), args, COMPILER_TIMEOUT)
}

/// Runs the built `clorraine` driver with `args` under the compiler time limit.
fn run_clorraine(tag: &str, args: &[String]) -> Run {
    run_bounded(
        tag,
        Path::new(env!("CARGO_BIN_EXE_clorraine")),
        args,
        COMPILER_TIMEOUT,
    )
}

/// Converts string slices to the owned argument vector the runners take.
fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// Compiles `source` for the host profile and returns the scratch directory,
/// the compiler run, and the path the emitted C would have.
fn compile(tag: &str, source: &str) -> (ScratchDir, Run, PathBuf) {
    compile_with(tag, source, &[])
}

/// Like [`compile`], with further modules as (file name, text) pairs after
/// the entry file.
fn compile_with(tag: &str, source: &str, modules: &[(&str, &str)]) -> (ScratchDir, Run, PathBuf) {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.write("main.clo", source);
    let c_path = scratch.path().join("out.c");
    let mut command = vec![
        "--profile".to_owned(),
        "host".to_owned(),
        "-o".to_owned(),
        c_path.display().to_string(),
        source_path.display().to_string(),
    ];
    for (name, text) in modules {
        command.push(scratch.write(name, text).display().to_string());
    }
    let run = run_clc(tag, &command);
    (scratch, run, c_path)
}

/// Builds emitted C, with any further C files, into one program with the
/// host compiler and the given flags, failing the case when the C compiler
/// rejects it.
fn build_c_with(tag: &str, scratch: &ScratchDir, c_files: &[PathBuf], name: &str, flags: &[&str]) -> PathBuf {
    let program = scratch.path().join(name);
    let built = Command::new("cc")
        .args(flags)
        .arg("-o")
        .arg(&program)
        .args(c_files)
        .output()
        .expect("failed to spawn the host C compiler");
    assert!(
        built.status.success(),
        "{tag}: the host C compiler rejected the emitted C ({name}); stderr:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    program
}

/// Asserts the front end accepts `source`, the emitted C builds under the
/// strict host flags, and the program exits 0; returns its standard output.
///
/// With `RDC_ASAN` set the program also builds with AddressSanitizer and leak
/// detection, and that build is the one that runs, so the case fails on any
/// memory error.
fn accept_and_run(tag: &str, source: &str) -> String {
    accept_and_run_with(tag, source, &[], &[])
}

/// Like [`accept_and_run`], with further Clorraine modules and C sources
/// (each a file name and its text) compiled and linked into the program.
fn accept_and_run_with(
    tag: &str,
    source: &str,
    modules: &[(&str, &str)],
    c_sources: &[(&str, &str)],
) -> String {
    let (scratch, run, c_path) = compile_with(tag, source, modules);
    assert_eq!(
        run.status.code(),
        Some(0),
        "{tag}: the front end rejected the program; stderr tail:\n{}",
        tail(&run.stderr)
    );
    let mut c_files = vec![c_path];
    for (name, text) in c_sources {
        c_files.push(scratch.write(name, text));
    }
    let strict = build_c_with(
        tag,
        &scratch,
        &c_files,
        "prog",
        &["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror"],
    );
    let (program, env): (PathBuf, &[(&str, &str)]) = if std::env::var_os("RDC_ASAN").is_some() {
        let sanitized = build_c_with(
            tag,
            &scratch,
            &c_files,
            "prog-asan",
            &["-std=c99", "-O0", "-g", "-fsanitize=address", "-no-pie"],
        );
        (sanitized, &[("ASAN_OPTIONS", "detect_leaks=1:symbolize=0")])
    } else {
        (strict, &[])
    };
    let mut command = Command::new(&program);
    for (key, value) in env {
        command.env(key, value);
    }
    let output_scratch = ScratchDir::new(&format!("{tag}-run"));
    let stdout_path = output_scratch.path().join("stdout");
    let stderr_path = output_scratch.path().join("stderr");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&stdout_path).expect("create the stdout capture"))
        .stderr(std::fs::File::create(&stderr_path).expect("create the stderr capture"))
        .spawn()
        .unwrap_or_else(|err| panic!("{tag}: cannot run the program: {err}"));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < RUN_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{tag}: the program did not finish within {RUN_TIMEOUT:?}");
            }
            Err(err) => panic!("{tag}: cannot wait for the program: {err}"),
        }
    };
    let stdout = String::from_utf8_lossy(&std::fs::read(&stdout_path).unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&std::fs::read(&stderr_path).unwrap_or_default()).into_owned();
    assert!(
        !stderr.contains("AddressSanitizer"),
        "{tag}: the run reported a memory error; stderr:\n{stderr}"
    );
    assert_eq!(
        status.code(),
        Some(0),
        "{tag}: the program did not exit 0; stderr:\n{stderr}"
    );
    stdout
}

/// Asserts a run reported exactly one nesting-limit error and nothing else,
/// and exited nonzero.
fn assert_one_nesting_report(tag: &str, run: &Run) {
    let diagnostics = run.diagnostics();
    assert_eq!(
        diagnostics,
        vec![NESTING_REPORT],
        "{tag}: expected exactly one nesting report and no other diagnostic; stderr tail:\n{}",
        tail(&run.stderr)
    );
    assert_ne!(
        run.status.code(),
        Some(0),
        "{tag}: a nesting report must fail the run"
    );
}

/// Compiles `source` and asserts exactly one nesting-limit report, a nonzero
/// exit, and no emitted translation unit.
fn rejects_as_too_deep(tag: &str, source: &str) {
    let (_scratch, run, c_path) = compile(tag, source);
    assert_one_nesting_report(tag, &run);
    assert!(
        !c_path.exists(),
        "{tag}: a rejected program must not produce a translation unit"
    );
}

/// Parses `source` with `clc --parse-only` and returns the run.
fn parse_only(tag: &str, source: &str) -> Run {
    let scratch = ScratchDir::new(tag);
    let path = scratch.write("main.clo", source);
    run_clc(
        tag,
        &args(&["--profile", "host", "--parse-only", path.to_str().expect("utf-8 path")]),
    )
}

// ---------------------------------------------------------------------------
// Source generators. Each builds one complete program, or the body text that
// a program wraps, at a chosen nesting depth.
// ---------------------------------------------------------------------------

/// Wraps statements in a host program whose `main` returns 0.
fn program(declarations: &str, statements: &str) -> String {
    format!(
        "module m;\n\nimport {{ println }} from std.io;\n\n{declarations}\nfunc main(): i32 {{\n{statements}    return 0;\n}}\n"
    )
}

/// `depth` nested calls of the identity function around `1`.
fn nested_calls(depth: usize) -> String {
    format!("{}1{}", "id(".repeat(depth), ")".repeat(depth))
}

/// A program that binds `depth` nested identity calls and prints the value.
fn nested_calls_program(depth: usize) -> String {
    program(
        "func id(x: i32): i32 { return x; }\n",
        &format!("    let x: i32 = {};\n    println($\"{{x}}\");\n", nested_calls(depth)),
    )
}

/// A program that binds a `+` chain of `terms` ones and prints the sum.
fn plus_chain_program(terms: usize) -> String {
    let chain = vec!["1"; terms].join(" + ");
    program("", &format!("    let x: i32 = {chain};\n    println($\"{{x}}\");\n"))
}

/// `depth` nested parentheses around `inner`.
fn parens(depth: usize, inner: &str) -> String {
    format!("{}{inner}{}", "(".repeat(depth), ")".repeat(depth))
}

/// A program that binds `depth` nested parentheses around `1` and prints it.
fn parens_program(depth: usize) -> String {
    program(
        "",
        &format!("    let x: i32 = {};\n    println($\"{{x}}\");\n", parens(depth, "1")),
    )
}

/// A program whose `main` holds `depth` nested blocks.
fn blocks_program(depth: usize) -> String {
    program("", &format!("    {}{}\n", "{ ".repeat(depth), "} ".repeat(depth)))
}

/// A program with an `if`/`else if` chain of `arms` arms, each printing its
/// index, selected by `v = arms - 1`.
fn else_if_program(arms: usize) -> String {
    let mut chain = String::new();
    for index in 0..arms {
        if index > 0 {
            chain.push_str(" else ");
        }
        chain.push_str(&format!("if (v == {index}) {{ println(\"{index}\"); }}"));
    }
    program(
        "",
        &format!("    let v: i32 = {};\n    {chain}\n", arms - 1),
    )
}

/// The five deep programs at one depth, named for reports and for the
/// Windows run: nested calls, a `+` chain, parentheses, blocks, and an
/// `else if` chain.
fn deep_programs(depth: usize) -> Vec<(&'static str, String)> {
    vec![
        ("calls", nested_calls_program(depth)),
        ("plus-chain", plus_chain_program(depth)),
        ("parens", parens_program(depth)),
        ("blocks", blocks_program(depth)),
        ("else-if", else_if_program(depth)),
    ]
}

/// A file whose `main` returns 500,000 opening parentheses and nothing else.
fn unclosed_parens_file() -> String {
    format!("module m;\nfunc main(): i32 {{\n    return {}", "(".repeat(500_000))
}

/// `struct W<T>` plus a function whose parameter has `wrappers` nested `W`
/// around `i32`, so the written type is `wrappers + 1` levels deep.
fn wrapped_type_program(wrappers: usize) -> String {
    let ty = format!("{}i32{}", "W<".repeat(wrappers), ">".repeat(wrappers));
    program(
        &format!("struct W<T> {{ v: T; }}\n\nfunc wrapped(w: {ty}): i32 {{ return 0; }}\n"),
        "",
    )
}

/// The left-nested mix: `levels` parenthesis levels, each followed by `terms`
/// `+ 1` terms, around a leading `1`.
fn parens_and_chains(levels: usize, terms: usize) -> String {
    let mut text = "1".to_owned();
    for _ in 0..levels {
        text = format!("({text}{})", " + 1".repeat(terms));
    }
    text
}

// ---------------------------------------------------------------------------
// Nesting at the supported depth is accepted.
// ---------------------------------------------------------------------------

/// A thousand nested calls are within the limit, so the program compiles,
/// builds, and prints the innermost value.
#[test]
fn should_accept_a_thousand_nested_calls() {
    let out = accept_and_run("calls1000", &nested_calls_program(1000));
    assert_eq!(out.trim(), "1");
}

/// A thousand-term `+` chain is within the limit and prints its sum.
#[test]
fn should_accept_a_thousand_term_plus_chain() {
    let out = accept_and_run("plus1000", &plus_chain_program(1000));
    assert_eq!(out.trim(), "1000");
}

/// A thousand nested parentheses are within the limit and print the value.
#[test]
fn should_accept_a_thousand_nested_parentheses() {
    let out = accept_and_run("parens1000", &parens_program(1000));
    assert_eq!(out.trim(), "1");
}

/// A thousand nested blocks are within the limit, counting one level for
/// each brace pair.
#[test]
fn should_accept_a_thousand_nested_blocks() {
    accept_and_run("blocks1000", &blocks_program(1000));
}

/// A thousand-arm `else if` chain is within the limit and selects its last
/// arm.
#[test]
fn should_accept_a_thousand_arm_else_if_chain() {
    let out = accept_and_run("elseif1000", &else_if_program(1000));
    assert_eq!(out.trim(), "999");
}

// ---------------------------------------------------------------------------
// Nesting past the limit reports one E20009.
// ---------------------------------------------------------------------------

/// Each deep construct at 1,100 levels reports exactly one nesting error,
/// exits nonzero, and leaves no translation unit behind.
#[test]
fn should_report_one_nesting_error_when_each_construct_is_too_deep() {
    for (name, source) in deep_programs(1100) {
        rejects_as_too_deep(&format!("{name}1100"), &source);
    }
}

/// Half a million unclosed parentheses report one nesting error and nothing
/// else, quickly and without a crash: the parser stops at the limit instead
/// of recursing through the input or reporting every unclosed parenthesis.
#[test]
fn should_report_one_nesting_error_when_parentheses_never_close() {
    let (_scratch, run, c_path) = compile("unclosed", &unclosed_parens_file());
    assert_one_nesting_report("unclosed", &run);
    assert!(!c_path.exists(), "unclosed: no translation unit expected");
}

/// Deep nesting inside a template placeholder counts with the enclosing
/// nesting and reports one nesting error.
#[test]
fn should_report_one_nesting_error_inside_a_template_placeholder() {
    let source = program(
        "",
        &format!("    println($\"{{{}}}\");\n", parens(1100, "1")),
    );
    rejects_as_too_deep("placeholder", &source);
}

/// A written type of 64 levels is the deepest supported type and compiles.
#[test]
fn should_accept_a_written_type_of_sixty_four_levels() {
    accept_and_run("type64", &wrapped_type_program(63));
}

/// A written type of 65 levels reports one nesting error.
#[test]
fn should_report_one_nesting_error_when_a_written_type_is_sixty_five_levels() {
    rejects_as_too_deep("type65", &wrapped_type_program(64));
}

/// Two deep functions in one file report only the first crossing: the
/// compiler drops the file after one nesting error.
#[test]
fn should_report_one_nesting_error_per_file() {
    let deep = parens(1100, "1");
    let source = program(
        &format!("func a(): i32 {{ return {deep}; }}\n\nfunc b(): i32 {{ return {deep}; }}\n"),
        "",
    );
    rejects_as_too_deep("twofunctions", &source);
}

/// `--parse-only` shares the bound: the unclosed-parentheses file reports one
/// nesting error and exits nonzero without a crash.
#[test]
fn should_report_one_nesting_error_when_only_parsing() {
    let run = parse_only("parseonly", &unclosed_parens_file());
    assert_one_nesting_report("parseonly", &run);
}

/// The documentation generator shares the bound: the unclosed-parentheses
/// file reports one nesting error without a crash.
#[test]
fn should_report_one_nesting_error_when_generating_documentation() {
    let scratch = ScratchDir::new("doc");
    let path = scratch.write("main.clo", &unclosed_parens_file());
    let out = scratch.path().join("docs");
    let run = run_clorraine(
        "doc",
        &args(&[
            "--doc",
            "-o",
            out.to_str().expect("utf-8 path"),
            path.to_str().expect("utf-8 path"),
        ]),
    );
    assert_eq!(
        run.diagnostics(),
        vec![NESTING_REPORT],
        "doc: expected exactly one nesting report; stderr tail:\n{}",
        tail(&run.stderr)
    );
}

/// `--explain E20009` prints the registry row: the first line and the help.
#[test]
fn should_explain_the_nesting_error() {
    let run = run_clc("explain", &args(&["--explain", "E20009"]));
    assert_eq!(run.status.code(), Some(0), "explain: stderr:\n{}", run.stderr);
    assert!(
        run.stdout.contains(NESTING_REPORT),
        "explain: the first line is missing:\n{}",
        run.stdout
    );
    assert!(
        run.stdout.contains(
            "help: split it into smaller expressions, blocks, or types (`let` bindings, helper functions, `switch`)"
        ),
        "explain: the help line is missing:\n{}",
        run.stdout
    );
}

/// Prefix operators count one level each: a thousand of them compile and
/// print, and 1,100 report one nesting error.
#[test]
fn should_bound_prefix_operator_chains() {
    let minus = |depth: usize| "- ".repeat(depth);
    let not = |depth: usize| "!".repeat(depth);
    let source = |depth: usize| {
        program(
            "",
            &format!(
                "    let x: i32 = {}1;\n    let b: bool = {}true;\n    println($\"{{x}} {{b}}\");\n",
                minus(depth),
                not(depth)
            ),
        )
    };
    let out = accept_and_run("prefix1000", &source(1000));
    assert_eq!(out.trim(), "1 true");
    rejects_as_too_deep("prefix1100", &source(1100));
}

/// Conditional arms count one level each: a thousand nested `?:` compile and
/// print, and 1,100 report one nesting error.
#[test]
fn should_bound_conditional_chains() {
    let source = |arms: usize| {
        program(
            "",
            &format!(
                "    let c: bool = true;\n    let x: i32 = {}0;\n    println($\"{{x}}\");\n",
                "c ? 1 : ".repeat(arms)
            ),
        )
    };
    let out = accept_and_run("conditional1000", &source(1000));
    assert_eq!(out.trim(), "1");
    rejects_as_too_deep("conditional1100", &source(1100));
}

/// Assignment chains and postfix call chains are bounded while parsing:
/// 1,100 of either report one nesting error without a crash.
#[test]
fn should_bound_assignment_and_postfix_chains_when_only_parsing() {
    let assignments = program(
        "",
        &format!("    let x: i32 = 0;\n    {}1;\n", "x = ".repeat(1100)),
    );
    let run = parse_only("assign1100", &assignments);
    assert_one_nesting_report("assign1100", &run);
    let calls = program("", &format!("    f{};\n", "()".repeat(1100)));
    let run = parse_only("postfix1100", &calls);
    assert_one_nesting_report("postfix1100", &run);
}

/// A left-nested mix of parentheses and chains whose tree stays within the
/// limit compiles and prints its sum.
#[test]
fn should_accept_a_shallow_mix_of_parentheses_and_chains() {
    let source = program(
        "",
        &format!(
            "    let x: i32 = {};\n    println($\"{{x}}\");\n",
            parens_and_chains(20, 20)
        ),
    );
    let out = accept_and_run("mix20", &source);
    assert_eq!(out.trim(), "401");
}

/// A left-nested mix whose tree is far deeper than the parser's own descent
/// reports one nesting error instead of crashing a later stage.
#[test]
fn should_report_one_nesting_error_when_chains_build_a_deep_tree() {
    let source = program(
        "",
        &format!(
            "    let x: i32 = {};\n    println($\"{{x}}\");\n",
            parens_and_chains(40, 40)
        ),
    );
    rejects_as_too_deep("mix40", &source);
}

/// Nested array literals parse in time: each `[` is attempted as a lambda at
/// most once, so a thousand levels parse and 1,100 report one nesting error.
#[test]
fn should_parse_nested_array_literals_in_time() {
    let source = |depth: usize| {
        program(
            "",
            &format!(
                "    let a = {}1{};\n",
                "[".repeat(depth),
                "]".repeat(depth)
            ),
        )
    };
    let run = parse_only("arrays1000", &source(1000));
    assert_eq!(
        run.status.code(),
        Some(0),
        "arrays1000: stderr tail:\n{}",
        tail(&run.stderr)
    );
    let run = parse_only("arrays1100", &source(1100));
    assert_one_nesting_report("arrays1100", &run);
}

/// Nested comparisons with index brackets parse in time: a `<` that turns
/// out to be a comparison is tried as type arguments at most once.
#[test]
fn should_parse_nested_comparisons_in_time() {
    let mut value = "0".to_owned();
    for _ in 0..400 {
        value = format!("x < y[{value}]");
    }
    let source = program("", &format!("    let v = {value};\n"));
    let run = parse_only("comparisons400", &source);
    assert_eq!(
        run.status.code(),
        Some(0),
        "comparisons400: stderr tail:\n{}",
        tail(&run.stderr)
    );
}

/// A type argument that is too deep reports the nesting error even though
/// the parser reads it speculatively, and no syntax error follows.
#[test]
fn should_report_one_nesting_error_for_a_deep_explicit_type_argument() {
    let ty = format!("{}i32{}", "W<".repeat(64), ">".repeat(64));
    let source = program(
        "struct W<T> { v: T; }\n\nfunc id<T>(x: T): T { return x; }\n",
        &format!("    id<{ty}>(0);\n"),
    );
    rejects_as_too_deep("typearg65", &source);
}

/// Two deep placeholders in one template report one nesting error.
#[test]
fn should_report_one_nesting_error_for_two_deep_placeholders() {
    let deep = parens(1100, "1");
    let source = program("", &format!("    println($\"{{{deep}}} {{{deep}}}\");\n"));
    rejects_as_too_deep("placeholders", &source);
}

/// Templates nested far past the limit are bounded while lexing: the first
/// nested template reports that nesting is not supported, the depth reports
/// one nesting error, and nothing else follows.
#[test]
fn should_report_one_nesting_error_for_deeply_nested_templates() {
    let depth = 100_000;
    let source = program(
        "",
        &format!(
            "    let s = {}1{};\n",
            "$\"{".repeat(depth),
            "}\"".repeat(depth)
        ),
    );
    let run = parse_only("templates", &source);
    let diagnostics = run.diagnostics();
    assert_eq!(
        diagnostics,
        vec![
            "error E90005: nested templates are not yet supported",
            NESTING_REPORT
        ],
        "templates: expected the nested-template report and one nesting report; stderr tail:\n{}",
        tail(&run.stderr)
    );
    assert_ne!(run.status.code(), Some(0), "templates: the run must fail");
}

/// Speculative parses inside template placeholders are tried once per
/// position too: comparisons with index brackets that nest through
/// placeholders parse in time, and each placeholder reports its problems
/// once, for the reading the parser keeps.
#[test]
fn should_parse_comparisons_nested_through_placeholders_in_time() {
    let mut through_templates = "0".to_owned();
    for _ in 0..30 {
        through_templates = format!("$\"{{a < b[{through_templates}]}}\"");
    }
    let source = program("", &format!("    let v = {through_templates};\n"));
    let run = parse_only("placeholder-templates", &source);
    let unexpected: Vec<&str> = run
        .diagnostics()
        .into_iter()
        .filter(|line| !line.starts_with("error E90005:"))
        .collect();
    assert!(
        unexpected.is_empty(),
        "placeholder-templates: only the nested-template report is expected; saw {unexpected:?}"
    );
    assert_eq!(
        run.diagnostics().len(),
        29,
        "placeholder-templates: one nested-template report per nested template"
    );

    let mut inner = "0".to_owned();
    for _ in 0..150 {
        inner = format!("x < y[{inner}]");
    }
    let mut outer = format!("$\"{{{inner}}}\"");
    for _ in 0..150 {
        outer = format!("a < b[{outer}]");
    }
    let source = program("", &format!("    let v = {outer};\n"));
    let run = parse_only("placeholder-comparisons", &source);
    assert_eq!(
        run.status.code(),
        Some(0),
        "placeholder-comparisons: stderr tail:\n{}",
        tail(&run.stderr)
    );
}

// ---------------------------------------------------------------------------
// Generic recursion and instantiation size: E10305, never a hang.
// ---------------------------------------------------------------------------

/// Compiles `source` and asserts exactly one error, the recursive
/// instantiation report naming `function`, a nonzero exit, and no emitted
/// translation unit, all within the compiler time limit.
fn rejects_recursive_instantiation(tag: &str, source: &str, function: &str) -> Run {
    let (_scratch, run, c_path) = compile(tag, source);
    let expected = format!("error E10305: instantiation of '{function}' is recursive beyond the limit");
    assert_eq!(
        run.errors(),
        vec![expected.as_str()],
        "{tag}: expected exactly one recursive-instantiation report; stderr tail:\n{}",
        tail(&run.stderr)
    );
    assert_ne!(run.status.code(), Some(0), "{tag}: the report must fail the run");
    assert!(!c_path.exists(), "{tag}: a rejected program must not produce a translation unit");
    run
}

/// `struct W<T>` and `struct P<A, B>`, the wrappers the recursion cases use.
const WRAPPERS: &str = "struct W<T> { v: T; }\nstruct P<A, B> { a: A; b: B; }\n";

/// A function that calls itself with an explicit type argument that wraps
/// its own type parameter in a struct grows without bound and reports one
/// recursive instantiation.
#[test]
fn should_report_explicit_recursion_through_a_struct() {
    let source = program(
        &format!("{WRAPPERS}func g<T>(x: T, n: i32): i32 {{ if (n == 0) {{ return 0; }} let w: W<T> = W<T> {{ v: x }}; return g<W<T>>(w, n - 1); }}\n"),
        "    let r: i32 = g<i32>(1, 3);\n    println($\"{r}\");\n",
    );
    rejects_recursive_instantiation("explicit-struct", &source, "g");
}

/// The same growth through an array or a `raw` pointer reports one recursive
/// instantiation each and no other error.
#[test]
fn should_report_explicit_recursion_through_an_array_and_a_raw_pointer() {
    let array = program(
        "func g<T>(x: T, n: i32): i32 { if (n == 0) { return 0; } let w: T[1] = [x]; return g<T[1]>(w, n - 1); }\n",
        "    let r: i32 = g<i32>(1, 3);\n    println($\"{r}\");\n",
    );
    rejects_recursive_instantiation("explicit-array", &array, "g");
    let raw = program(
        "func g<T>(x: T, n: i32): i32 { if (n == 0) { return 0; } let w: raw T = unsafe &x; return g<raw T>(w, n - 1); }\n",
        "    let r: i32 = g<i32>(1, 3);\n    println($\"{r}\");\n",
    );
    rejects_recursive_instantiation("explicit-raw", &raw, "g");
}

/// A self-call with a concrete explicit type argument is not growing
/// recursion and stays accepted.
#[test]
fn should_accept_a_self_call_with_a_concrete_type_argument() {
    let source = program(
        "func g<T>(x: T, n: i32): i32 { if (n > 0) { return g<i32>(1, n - 1); } return 0; }\n",
        "    println($\"{g<i32>(5, 2)}\");\n",
    );
    assert_eq!(accept_and_run("concrete-self-call", &source).trim(), "0");
}

/// A self-call that permutes the type parameters is not growing recursion
/// and stays accepted.
#[test]
fn should_accept_a_self_call_that_permutes_its_type_parameters() {
    let source = program(
        "func g<T, U>(x: T, y: U, n: i32): i32 { if (n > 0) { return g<U, T>(y, x, n - 1); } return 0; }\n",
        "    println($\"{g<i32, bool>(1, true, 2)}\");\n",
    );
    assert_eq!(accept_and_run("permuted-self-call", &source).trim(), "0");
}

/// Mutual recursion that wraps the type parameter on each round reports one
/// recursive instantiation, with explicit type arguments and with inferred
/// ones.
#[test]
fn should_report_mutual_recursion_that_grows() {
    let explicit = program(
        &format!("{WRAPPERS}func f<T>(x: T, n: i32): i32 {{ if (n == 0) {{ return 0; }} return h<W<T>>(W<T> {{ v: x }}, n - 1); }}\nfunc h<U>(x: U, n: i32): i32 {{ return f<U>(x, n); }}\n"),
        "    let r: i32 = f<i32>(1, 3);\n    println($\"{r}\");\n",
    );
    rejects_recursive_instantiation_any("mutual-explicit", &explicit);
    let inferred = program(
        &format!("{WRAPPERS}func f<T>(x: T, n: i32): i32 {{ if (n == 0) {{ return 0; }} return h(W<T> {{ v: x }}, n - 1); }}\nfunc h<U>(x: U, n: i32): i32 {{ return f(x, n); }}\n"),
        "    let r: i32 = f(1, 3);\n    println($\"{r}\");\n",
    );
    rejects_recursive_instantiation_any("mutual-inferred", &inferred);
}

/// Like [`rejects_recursive_instantiation`], for cycles through two
/// functions, where the report may name either one.
fn rejects_recursive_instantiation_any(tag: &str, source: &str) -> Run {
    let (_scratch, run, c_path) = compile(tag, source);
    let errors = run.errors();
    assert_eq!(errors.len(), 1, "{tag}: expected exactly one error; stderr tail:\n{}", tail(&run.stderr));
    assert!(
        errors[0].starts_with("error E10305: instantiation of '")
            && errors[0].ends_with("' is recursive beyond the limit"),
        "{tag}: expected the recursive-instantiation report; saw `{}`",
        errors[0]
    );
    assert_ne!(run.status.code(), Some(0), "{tag}: the report must fail the run");
    assert!(!c_path.exists(), "{tag}: a rejected program must not produce a translation unit");
    run
}

/// A generic struct whose `raw` field names the struct at a wrapped type
/// argument grows without bound once used, and reports one recursive
/// instantiation.
#[test]
fn should_report_a_struct_that_grows_through_a_raw_field() {
    let source = program(
        &format!("{WRAPPERS}struct L<T> {{ v: T; next: raw L<W<T>>; }}\nfunc first(l: L<i32>): i32 {{ return l.v; }}\n"),
        "",
    );
    rejects_recursive_instantiation_any("raw-field", &source);
}

/// Recursion that doubles its type through a second function reports one
/// recursive instantiation before memory grows: within the time limit and
/// under 1 GiB of resident memory.
#[test]
fn should_report_doubling_recursion_before_memory_grows() {
    let source = program(
        &format!("{WRAPPERS}func f<T>(x: T, n: i32): i32 {{ if (n == 0) {{ return 0; }} return g<T>(x, n); }}\nfunc g<T>(x: T, n: i32): i32 {{ return f<P<T, T>>(P<T, T> {{ a: x, b: x }}, n - 1); }}\n"),
        "    let r: i32 = f<i32>(1, 3);\n    println($\"{r}\");\n",
    );
    let run = rejects_recursive_instantiation_any("doubling", &source);
    if let Some(kib) = run.peak_kib {
        assert!(kib < 1024 * 1024, "doubling: peak resident set {kib} KiB is 1 GiB or more");
    }
}

/// `depth` nested `W` around `i32`.
fn wrapped(depth: usize) -> String {
    format!("{}i32{}", "W<".repeat(depth), ">".repeat(depth))
}

/// A struct literal of `depth` nested `W` around `1`, of type
/// `wrapped(depth)`.
fn wrapped_literal(depth: usize) -> String {
    let mut text = "1".to_owned();
    for level in 1..=depth {
        text = format!("W<{}> {{ v: {text} }}", wrapped(level - 1));
    }
    text
}

/// A finite value of a deeply wrapped type passed to a generic function is
/// accepted in time: the borrow checks over its type stay polynomial.
#[test]
fn should_accept_a_deep_value_passed_to_a_generic_function() {
    for depth in [29usize, 63] {
        let ty = wrapped(depth);
        let source = program(
            &format!("{WRAPPERS}func id<T>(x: T): T {{ return x; }}\n"),
            &format!("    let w: {ty} = {};\n    let r: {ty} = id(w);\n    println(\"ok\");\n", wrapped_literal(depth)),
        );
        assert_eq!(accept_and_run(&format!("deep-value-{depth}"), &source).trim(), "ok");
    }
}

/// Nested calls of a function that doubles its type report one recursive
/// instantiation from the type stage, in time.
#[test]
fn should_report_nested_calls_that_double_their_type() {
    let source = program(
        &format!("{WRAPPERS}func dup<T>(x: T): P<T, T> {{ return P<T, T> {{ a: x, b: x }}; }}\n"),
        &format!("    let x = {}1{};\n", "dup(".repeat(20), ")".repeat(20)),
    );
    rejects_recursive_instantiation("nested-dup", &source, "dup");
}

/// A chain of struct declarations that each double the type of the next
/// reports the recursive instantiation and nothing else, in time, even
/// though no value of them is ever made.
#[test]
fn should_report_a_declaration_chain_that_doubles() {
    let mut decls = String::from("struct P<A, B> { a: A; b: B; }\nstruct S0<T> { v: T; }\n");
    for k in 1..=20 {
        decls.push_str(&format!("struct S{k}<T> {{ f: S{}<P<T, T>>; }}\n", k - 1));
    }
    let (_scratch, run, _) = compile("declaration-chain", &program(&decls, ""));
    let errors = run.errors();
    assert!(!errors.is_empty(), "declaration-chain: expected a report");
    assert!(
        errors.iter().all(|line| line.starts_with("error E10305:")),
        "declaration-chain: only the recursive-instantiation report is expected; saw {errors:?}"
    );
}

// ---------------------------------------------------------------------------
// Decimal literals that keep their `i32` default must fit it.
// ---------------------------------------------------------------------------

/// The out-of-range report for a literal.
const LITERAL_RANGE: &str = "error E10202:";

/// Compiles `source` and asserts exactly `count` errors, all with the
/// literal out-of-range code, a nonzero exit, and no translation unit.
fn rejects_literal(tag: &str, source: &str, count: usize) {
    let (_scratch, run, c_path) = compile(tag, source);
    let errors = run.errors();
    assert_eq!(
        errors.len(),
        count,
        "{tag}: expected {count} literal report(s); stderr tail:\n{}",
        tail(&run.stderr)
    );
    assert!(
        errors.iter().all(|line| line.starts_with(LITERAL_RANGE)),
        "{tag}: expected only literal reports; saw {errors:?}"
    );
    assert_ne!(run.status.code(), Some(0), "{tag}: the report must fail the run");
    assert!(!c_path.exists(), "{tag}: a rejected program must not produce a translation unit");
}

/// Unannotated decimal literals past `i32` report the literal range error.
#[test]
fn should_report_an_unannotated_decimal_literal_past_i32() {
    rejects_literal("let-2147483648", &program("", "    let a = 2147483648;\n"), 1);
    rejects_literal("let-4294967296", &program("", "    let c = 4294967296;\n"), 1);
}

/// An untyped local constant and a template placeholder keep the default
/// too, so an oversized decimal literal there reports the same error.
#[test]
fn should_report_an_oversized_literal_in_a_local_constant_and_a_placeholder() {
    rejects_literal("const", &program("", "    const C = 3000000000;\n"), 1);
    rejects_literal("placeholder", &program("", "    println($\"{3000000000}\");\n"), 1);
}

/// A negated literal below the `i32` minimum reports the range error.
#[test]
fn should_report_a_negated_literal_below_the_i32_minimum() {
    rejects_literal("neg-2147483649", &program("", "    let a = -2147483649;\n"), 1);
    rejects_literal("neg-3000000000", &program("", "    let b = -3000000000;\n"), 1);
}

/// The `i32` extremes themselves still fit.
#[test]
fn should_accept_the_i32_extremes() {
    let out = accept_and_run("min", &program("", "    let a = -2147483648;\n    println($\"{a}\");\n"));
    assert_eq!(out.trim(), "-2147483648");
    let out = accept_and_run("max", &program("", "    let a = 2147483647;\n    println($\"{a}\");\n"));
    assert_eq!(out.trim(), "2147483647");
}

/// A literal operand adapts to an unsigned operand, including a compound
/// assignment, so a value past `i32` that fits `u32` is accepted.
#[test]
fn should_accept_a_literal_operand_that_adapts_to_u32() {
    let source = program(
        "",
        "    let u: u32 = 1;\n    println($\"{u + 4000000000} {u > 3000000000}\");\n    u += 3000000000;\n    println($\"{u}\");\n",
    );
    let out = accept_and_run("adapt", &source);
    assert_eq!(out.lines().collect::<Vec<_>>(), vec!["4000000001 false", "3000000001"]);
}

/// A cast operand is not held to the `i32` default.
#[test]
fn should_accept_a_cast_of_an_oversized_literal() {
    let source = program("", "    let h: u32 = u32(2166136261);\n    println($\"{h}\");\n");
    assert_eq!(accept_and_run("cast", &source).trim(), "2166136261");
}

/// Hex and binary literals keep their full-width meaning.
#[test]
fn should_keep_hex_and_binary_literals_unchanged() {
    let source = program(
        "",
        "    let b = 0xFFFFFFFF;\n    let c = 0b11111111111111111111111111111111;\n    println($\"{b} {c}\");\n",
    );
    assert_eq!(accept_and_run("radix", &source).trim(), "-1 -1");
}

/// An annotated binding and a non-generic `u32` parameter give the literal
/// its type.
#[test]
fn should_accept_an_oversized_literal_with_an_unsigned_context() {
    let annotated = program("", "    let x: u32 = 3000000000;\n    println($\"{x}\");\n");
    assert_eq!(accept_and_run("annotated", &annotated).trim(), "3000000000");
    let argument = program(
        "func f(x: u32): u32 { return x; }\n",
        "    println($\"{f(3000000000)}\");\n",
    );
    assert_eq!(accept_and_run("argument", &argument).trim(), "3000000000");
}

/// The standard library's FNV hash, which casts a literal past `i32`,
/// still emits and builds for the Kickstart 1.3 profile.
#[test]
fn should_build_the_iff_hash_for_kickstart_1_3() {
    let source = "module m;\n\nimport { ilbmPixelHash } from std.iff;\nimport { slice } from std.mem;\n\nfunc main(): i32 {\n    let pixels: u8[4] = [1, 2, 3, 4];\n    let h: u32 = ilbmPixelHash(slice(pixels, 0, 4));\n    return i32(h & u32(1));\n}\n";
    let scratch = ScratchDir::new("iff13");
    let path = scratch.write("main.clo", source);
    let c_path = scratch.path().join("out.c");
    let run = run_clc(
        "iff13",
        &args(&["--profile", "hosted-amiga-13", "-o", c_path.to_str().expect("utf-8"), path.to_str().expect("utf-8")]),
    );
    assert_eq!(run.status.code(), Some(0), "iff13: stderr:\n{}", run.stderr);
    let available = Command::new("m68k-amigaos-gcc")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    if !available {
        eprintln!("skip: m68k-amigaos-gcc is not on PATH");
        return;
    }
    let built = Command::new("m68k-amigaos-gcc")
        .args(["-std=c99", "-mcrt=nix13", "-m68000", "-fwrapv", "-O0", "-Wall", "-Wextra", "-Werror", "-o"])
        .arg(scratch.path().join("iff"))
        .arg(&c_path)
        .args(["-lamiga", "-lm"])
        .output()
        .expect("run m68k-amigaos-gcc");
    assert!(built.status.success(), "iff13: the m68k build failed:\n{}", String::from_utf8_lossy(&built.stderr));
}

/// A literal at a generic parameter takes the type the other argument fixes,
/// on the direct and the dot route.
#[test]
fn should_accept_a_literal_typed_by_generic_inference() {
    let source = program(
        "func pick<T>(a: T, b: T): T { return b; }\n",
        "    let u: u32 = 1;\n    println($\"{pick(u, 3000000000)} {u.pick(3000000000)}\");\n",
    );
    assert_eq!(accept_and_run("pick", &source).trim(), "3000000000 3000000000");
}

/// A literal outside a lambda waits for its operand's type while the
/// lambda's own statements are checked.
#[test]
fn should_accept_a_literal_operand_around_a_lambda_argument() {
    let source = program(
        "func ap(x: u32, f: func(u32): u32): u32 { return f(x); }\n",
        "    let u: u32 = 1;\n    let r: u32 = 3000000000 + ap(u, (n: u32) => { let z: u32 = n; return z; });\n    println($\"{r}\");\n",
    );
    assert_eq!(accept_and_run("lambda", &source).trim(), "3000000001");
}

/// A negated literal with an `i32` context and a cast of a negated literal
/// keep their meaning.
#[test]
fn should_accept_negated_literals_with_a_context_or_a_cast() {
    let source = program(
        "",
        "    let m: i32 = -2147483648;\n    let k: u32 = u32(-2147483649);\n    println($\"{m} {k}\");\n",
    );
    assert_eq!(accept_and_run("negated", &source).trim(), "-2147483648 2147483647");
}

/// An oversized operand reports once, and a non-integer context keeps its
/// own conversion error alone.
#[test]
fn should_report_each_literal_problem_once() {
    rejects_literal("minus-one", &program("", "    let a = 2147483648 - 1;\n"), 1);
    let (_scratch, run, _) = compile("float", &program("", "    let f: f64 = 3000000000;\n"));
    let errors = run.errors();
    assert_eq!(errors.len(), 1, "float: {errors:?}");
    assert!(errors[0].starts_with("error E10200:"), "float: {errors:?}");
}

/// In a generic body a literal next to a type parameter is judged per
/// instance, so a `u32` instance accepts a value past `i32`.
#[test]
fn should_accept_a_literal_judged_per_instance_in_a_generic_body() {
    let source = program(
        "func pick<T>(a: T, b: T): T { return b; }\nfunc h<T>(x: T): T { return pick(x, 3000000000); }\nfunc eq<T>(x: T): bool { return x == 3000000000; }\n",
        "    let u: u32 = 1;\n    println($\"{h(u)} {eq(u)}\");\n",
    );
    assert_eq!(accept_and_run("per-instance", &source).trim(), "3000000000 false");
}

// ---------------------------------------------------------------------------
// Field moves out of temporaries.
// ---------------------------------------------------------------------------

/// The C probe stub every field-move program links: a one-byte heap block per
/// token, so a missing or repeated release shows up under AddressSanitizer.
const PROBE_STUB: &str = r#"#include <stdio.h>
#include <stdlib.h>

void *probe_tok_alloc(unsigned char id)
{
    unsigned char *block = malloc(1);
    if (block == NULL) {
        abort();
    }
    *block = id;
    return block;
}

void probe_tok_free(void *block)
{
    free(block);
}

void probe_flush(void)
{
    fflush(stdout);
}
"#;

/// The `Probe.Tok` module: a move-only handle whose deleter prints
/// `drop <id>` before it releases the block, so every release is visible.
const TOK_MODULE: &str = r#"module Probe.Tok;

import { println } from std.io;

export handle Tok freedBy dropTok;

ffi probetok {
    func probe_tok_alloc(id: u8): Tok;
    func probe_tok_free(take t: Tok): void;
}

export func tok(id: u8): Tok {
    return probe_tok_alloc(id);
}

export func idOf(t: Tok): u8 {
    let v: u8 = 0;
    unsafe {
        let p: raw u8 = raw u8(t);
        v = *p;
    }
    return v;
}

export func dropTok(take t: Tok): void {
    println($"drop {idOf(t)}");
    probe_tok_free(take t);
}
"#;

/// The declarations every field-move program shares: `Pair`, `makePair`,
/// `show` (borrows and prints `use <n>`), `consume` (prints `use <n>` and
/// drops its token), `Outer`, and `makeOuter`.
const FIELD_MOVE_DECLS: &str = "import { Tok, tok, idOf } from Probe.Tok;

struct Pair {
    a: Tok;
    b: Tok;
}

struct Outer {
    p: Pair;
    c: Tok;
}

func makePair(x: u8, y: u8): Pair {
    return Pair { a: tok(x), b: tok(y) };
}

func makeOuter(x: u8, y: u8, z: u8): Outer {
    return Outer { p: makePair(x, y), c: tok(z) };
}

func show(t: Tok): void {
    println($\"use {idOf(t)}\");
}

func consume(take t: Tok): void {
    println($\"use {idOf(t)}\");
}
";

/// Runs a field-move program with the `Tok` fixture and returns its output
/// lines.
fn run_field_move(tag: &str, decls: &str, body: &str) -> Vec<String> {
    let source = program(&format!("{FIELD_MOVE_DECLS}{decls}"), body);
    accept_and_run_with(tag, &source, &[("tok.clo", TOK_MODULE)], &[("probe_stub.c", PROBE_STUB)])
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Asserts each of `ids` is dropped exactly once in `lines`.
fn assert_dropped_once(tag: &str, lines: &[String], ids: &[u8]) {
    for id in ids {
        let drops = lines.iter().filter(|line| *line == &format!("drop {id}")).count();
        assert_eq!(drops, 1, "{tag}: `drop {id}` must appear exactly once; output: {lines:?}");
    }
}

/// The position of `line` in the output, failing the case when it is absent.
fn position(tag: &str, lines: &[String], line: &str) -> usize {
    lines
        .iter()
        .position(|candidate| candidate == line)
        .unwrap_or_else(|| panic!("{tag}: `{line}` is missing; output: {lines:?}"))
}

/// A field moved out of a call result is accepted; the moved token is used,
/// and both tokens are released exactly once.
#[test]
fn should_move_a_field_out_of_a_call_result() {
    let lines = run_field_move("call-field", "", "    let t: Tok = makePair(1, 2).a;\n    show(t);\n    println(\"end\");\n");
    assert!(position("call-field", &lines, "use 1") < position("call-field", &lines, "end"));
    assert_dropped_once("call-field", &lines, &[1, 2]);
}

/// A nested field path out of a call result is accepted; the rest is released
/// exactly once, its remaining fields in declaration order.
#[test]
fn should_move_a_nested_field_path_out_of_a_call_result() {
    let lines = run_field_move("nested-path", "", "    let t: Tok = makeOuter(1, 2, 3).p.a;\n    show(t);\n    println(\"end\");\n");
    assert!(position("nested-path", &lines, "use 1") < position("nested-path", &lines, "end"));
    assert_dropped_once("nested-path", &lines, &[1, 2, 3]);
    assert!(position("nested-path", &lines, "drop 2") < position("nested-path", &lines, "drop 3"));
}

/// A field moved out of a conditional takes it from the chosen arm only.
#[test]
fn should_move_a_field_out_of_a_conditional() {
    let lines = run_field_move(
        "conditional",
        "",
        "    let c = true;\n    let t: Tok = (c ? makePair(1, 2) : makePair(3, 4)).a;\n    show(t);\n",
    );
    assert!(lines.contains(&"use 1".to_owned()), "conditional: {lines:?}");
    assert_dropped_once("conditional", &lines, &[1, 2]);
    assert!(
        !lines.iter().any(|line| line == "drop 3" || line == "drop 4"),
        "conditional: the arm not taken is never made; {lines:?}"
    );
}

/// A field moved out of a struct literal is accepted.
#[test]
fn should_move_a_field_out_of_a_struct_literal() {
    let lines = run_field_move("literal", "", "    let t: Tok = Pair { a: tok(1), b: tok(2) }.a;\n    show(t);\n");
    assert!(lines.contains(&"use 1".to_owned()), "literal: {lines:?}");
    assert_dropped_once("literal", &lines, &[1, 2]);
}

/// A field out of a temporary can be passed to a `take` parameter and
/// returned.
#[test]
fn should_move_a_field_out_of_a_temporary_into_an_argument_and_a_return() {
    let lines = run_field_move(
        "argument-return",
        "func ret(): Tok { return makePair(3, 4).a; }\n",
        "    consume(makePair(1, 2).a);\n    show(ret());\n",
    );
    assert!(position("argument-return", &lines, "use 1") < position("argument-return", &lines, "use 3"));
    assert_dropped_once("argument-return", &lines, &[1, 2, 3, 4]);
}

/// A generic call's result gives up a field per instance.
#[test]
fn should_move_a_field_out_of_a_generic_call_result() {
    let lines = run_field_move(
        "generic",
        "struct Two<T> { a: T; b: T; }\nfunc mk<T>(take x: T, take y: T): Two<T> { return Two<T> { a: x, b: y }; }\nfunc first<T>(take x: T, take y: T): T { return mk<T>(x, y).a; }\n",
        "    show(first<Tok>(tok(1), tok(2)));\n",
    );
    assert!(lines.contains(&"use 1".to_owned()), "generic: {lines:?}");
    assert_dropped_once("generic", &lines, &[1, 2]);
}

/// A nested path of an owned local, an element of a local array, and an
/// element of a call result stay partial-move errors.
#[test]
fn should_keep_nested_local_paths_and_element_moves_as_errors() {
    let nested = program(
        "import { String, stringOf } from std.text;\nstruct Inner { name: String; }\nstruct Job { inner: Inner; }\n",
        "    let job: Job = Job { inner: Inner { name: stringOf(\"x\") } };\n    let x: String = job.inner.name;\n",
    );
    let (_scratch, run, _) = compile("nested-local", &nested);
    assert_partial_move_error("nested-local", &run);
    let element = program(
        FIELD_MOVE_DECLS,
        "    let xs: Pair[1] = [makePair(1, 2)];\n    let t: Tok = xs[0].a;\n",
    );
    let (_scratch, run, _) = compile_with("element-local", &element, &[("tok.clo", TOK_MODULE)]);
    assert_partial_move_error("element-local", &run);
    let call_element = program(
        &format!("{FIELD_MOVE_DECLS}func mka(): Pair[1] {{ return [makePair(1, 2)]; }}\n"),
        "    let t: Tok = mka()[0].a;\n",
    );
    let (_scratch, run, _) = compile_with("element-call", &call_element, &[("tok.clo", TOK_MODULE)]);
    assert_partial_move_error("element-call", &run);
}

/// Asserts a run reported the partial-move error and failed.
fn assert_partial_move_error(tag: &str, run: &Run) {
    assert!(
        run.errors().iter().any(|line| line.starts_with("error E10026:")),
        "{tag}: expected the partial-move error; stderr tail:\n{}",
        tail(&run.stderr)
    );
    assert_ne!(run.status.code(), Some(0), "{tag}: the error must fail the run");
}

/// Writes the deep inputs the Windows release run uses: the five constructs
/// at 1,000 levels (accepted) and at 1,100 levels (one nesting error each),
/// plus a manifest of the expected results, under
/// `build/tmp/front-end-limits-windows/`.
#[test]
#[ignore = "writes the inputs for the manual Windows release run"]
fn should_write_the_deep_inputs_for_the_windows_run() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../build/tmp/front-end-limits-windows");
    std::fs::create_dir_all(&dir)
        .unwrap_or_else(|err| panic!("cannot create {}: {err}", dir.display()));
    let expected_output = ["1", "1000", "1", "", "999"];
    let mut manifest = String::new();
    for ((name, source), output) in deep_programs(1000).into_iter().zip(expected_output) {
        let file = format!("{name}-1000.clo");
        std::fs::write(dir.join(&file), source).expect("write an accepted input");
        manifest.push_str(&format!("{file}\taccept\t{output}\n"));
    }
    for (name, source) in deep_programs(1100) {
        let file = format!("{name}-1100.clo");
        std::fs::write(dir.join(&file), source).expect("write a rejected input");
        manifest.push_str(&format!("{file}\tE20009\t\n"));
    }
    std::fs::write(dir.join("manifest.tsv"), manifest).expect("write the manifest");
}

// ---------------------------------------------------------------------------
// `embed` is staged
// ---------------------------------------------------------------------------

/// The staged report for `embed` in a constant context.
const EMBED_STAGED: &str = "error E90006: 'embed' is not yet supported";

/// The report for `embed` outside a constant context.
const EMBED_CONTEXT: &str = "error E10213:";

/// Compiles `source` and asserts exactly one error, starting with `expected`,
/// a nonzero exit, and no translation unit.
fn rejects_embed_once(tag: &str, source: &str, expected: &str) {
    let (_scratch, run, c_path) = compile(tag, source);
    let errors = run.errors();
    assert_eq!(
        errors.len(),
        1,
        "{tag}: expected exactly one report; stderr tail:\n{}",
        tail(&run.stderr)
    );
    assert!(
        errors[0].starts_with(expected),
        "{tag}: expected {expected:?}; saw {errors:?}"
    );
    assert_ne!(run.status.code(), Some(0), "{tag}: the report must fail the run");
    assert!(!c_path.exists(), "{tag}: a rejected program must not produce a translation unit");
}

/// A module `const` is a constant context, so `embed` there is staged.
#[test]
fn should_report_embed_in_a_module_const_as_staged() {
    let source = "module m;\n\nconst LEVEL: u8[16] = embed(\"assets/logo.bin\");\n\nfunc main(): i32 {\n    return 0;\n}\n";
    rejects_embed_once("embed-module-const", source, EMBED_STAGED);
    let nested = "module m;\n\nconst N: usize = len(embed(\"assets/logo.bin\"));\n\nfunc main(): i32 {\n    return 0;\n}\n";
    rejects_embed_once("embed-module-const-len", nested, EMBED_STAGED);
}

/// A local `const`, a module-level `let`, and a local `let` are not constant
/// contexts, so `embed` there keeps its context error.
#[test]
fn should_keep_embed_outside_a_constant_context_at_e10213() {
    let local_const = "module m;\n\nfunc main(): i32 {\n    const DATA: u8[16] = embed(\"assets/logo.bin\");\n    return i32(len(DATA));\n}\n";
    rejects_embed_once("embed-local-const", local_const, EMBED_CONTEXT);
    let module_let = "module m;\n\nlet palette: u8[64] = embed(\"assets/logo.bin\");\n\nfunc main(): i32 {\n    return 0;\n}\n";
    rejects_embed_once("embed-module-let", module_let, EMBED_CONTEXT);
    let local_let = "module m;\n\nfunc main(): i32 {\n    let data: u8[16] = embed(\"assets/logo.bin\");\n    return i32(len(data));\n}\n";
    rejects_embed_once("embed-local-let", local_let, EMBED_CONTEXT);
}

/// `--explain E90006` prints the registry row.
#[test]
fn should_explain_the_staged_embed_error() {
    let run = run_clc("explain-embed", &args(&["--explain", "E90006"]));
    assert_eq!(run.status.code(), Some(0), "explain: stderr:\n{}", run.stderr);
    assert!(
        run.stdout.contains("error E90006: 'embed' is not yet supported"),
        "explain: the first line is missing:\n{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("help: load the asset at run time; `embed` is staged for a later release"),
        "explain: the help line is missing:\n{}",
        run.stdout
    );
}

/// An array extent is a constant context: a struct field's and a local's.
#[test]
fn should_report_embed_in_an_array_extent_as_staged() {
    let field = "module m;\n\nstruct S {\n    d: u8[len(embed(\"assets/logo.bin\"))];\n}\n\nfunc main(): i32 {\n    return 0;\n}\n";
    rejects_embed_once("embed-field-extent", field, EMBED_STAGED);
    let local = "module m;\n\nfunc main(): i32 {\n    let a: u8[len(embed(\"assets/logo.bin\"))] = [; 0];\n    return i32(a[0]);\n}\n";
    rejects_embed_once("embed-local-extent", local, EMBED_STAGED);
}

/// A `case` label is a constant context.
#[test]
fn should_report_embed_in_a_case_label_as_staged() {
    let source = "module m;\n\nfunc main(): i32 {\n    let n: usize = 3;\n    switch (n) {\n        case len(embed(\"assets/logo.bin\")):\n            return 1;\n        default:\n            return 0;\n    }\n}\n";
    rejects_embed_once("embed-case", source, EMBED_STAGED);
}

/// An enum member value is a constant context.
#[test]
fn should_report_embed_in_an_enum_member_as_staged() {
    let source = "module m;\n\nenum E : u32 {\n    A = len(embed(\"assets/logo.bin\")),\n    B\n}\n\nfunc main(): i32 {\n    return 0;\n}\n";
    rejects_embed_once("embed-enum", source, EMBED_STAGED);
}
