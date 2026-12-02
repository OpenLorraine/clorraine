//! Specification tests for questions the compiler answers about a type at any
//! depth: whether it copies or moves, how large it is, whether it reaches a
//! volatile overlay, whether it contains itself by value, and how its drops
//! are emitted.
//!
//! Each case generates a program from one of the named shapes below, runs the
//! built `clc` on it as a child process under a time limit, and asserts the
//! diagnostics or, for an accepted program, builds the emitted C and runs it.
//! A compiler run that ends by a signal or outlives its limit fails the case:
//! a crash or a hang is never an acceptable answer.
//!
//! The shapes are named by their structure and an index:
//!
//! - `chain(n, leaf)`: `struct S0 { leaf }` and `struct S_i { a: S_{i-1}; }`
//!   for i = 1..n;
//! - `rchain(n, leaf)`: the same chain named against its dependency order,
//!   `N{n}` holding the leaf and `N{i}` holding `N{i+1}`;
//! - `array-chain(n, leaf)`: `struct S_i { a: S_{i-1}[1]; }`;
//! - `W^n<T>`: `struct W<T> { v: T; }` nested n times around `T`, written up
//!   to 63 levels and built by inference beyond that;
//! - `diamond(n, leaf)`: `struct D_i { a: D_{i-1}; b: D_{i-1}; }`;
//! - `wide(w, n)`: `w` fields of the previous level per level;
//! - `tree2`, `tree4`: a struct with two or four `Box<T>?` children;
//! - `cycle(k)`: `k` structs that hold each other by value in a ring;
//! - `arrays(d)`: `struct A_i { a: A_{i-1}[4]; }` over a token leaf;
//! - `ring(k)`: `k` structs linked by `Box` forwards and `raw` backwards;
//! - `xchain(k)`: a generic chain whose every level branches into two
//!   wrappers.
//!
//! Owned leaves are tokens of the `Probe.Tok` module. Its C stub prints
//! `drop <id>` on every release and `allocs <n> frees <n>` when the program
//! exits, so "released exactly once" means every id appears once and the two
//! totals agree. When `RDC_ASAN` is set, as `make asan` sets it, an accepted
//! host program is built with AddressSanitizer and leak detection instead of
//! the strict flags, and that build is the one that runs.

// The fixtures below serve every group of cases; while a group is still being
// written, some of them have no caller yet.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long one compiler run may take before the case fails as a hang.
const COMPILER_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a compiler run on a 20,000-struct chain may take.
///
/// The base compiler emits that chain in about 5.5 s and the shared host
/// varies about two-fold, so the ordinary ten-second bound would make the
/// case flaky without proving anything more about the stack it pins.
const LONG_CHAIN_TIMEOUT: Duration = Duration::from_secs(60);

/// How long one built program may run before the case fails as a hang.
const RUN_TIMEOUT: Duration = Duration::from_secs(30);

/// How long one `vamos` run may take, in seconds, for the `timeout` wrapper.
const VAMOS_TIMEOUT_SECS: &str = "120";

/// The strict host flags every accepted host program is built with.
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
            "clc-dtw-{}-{tag}-{sequence}",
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
    /// Every error line on standard error.
    fn errors(&self) -> Vec<&str> {
        self.stderr
            .lines()
            .filter(|line| line.starts_with("error "))
            .collect()
    }

    /// Every warning line on standard error.
    fn warnings(&self) -> Vec<&str> {
        self.stderr
            .lines()
            .filter(|line| line.starts_with("warning "))
            .collect()
    }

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

/// Runs `program` with `args` under `limit` in `dir`, capturing its output in
/// files so a large diagnostic stream cannot block the child.
///
/// The case fails when the process outlives the limit or ends by a signal: a
/// crash or a hang is never an acceptable answer.
fn run_bounded(tag: &str, program: &Path, args: &[String], env: &[(&str, &str)], limit: Duration) -> Run {
    let scratch = ScratchDir::new(&format!("{tag}-io"));
    let stdout_path = scratch.path().join("stdout");
    let stderr_path = scratch.path().join("stderr");
    let stdout = std::fs::File::create(&stdout_path).expect("create the stdout capture");
    let stderr = std::fs::File::create(&stderr_path).expect("create the stderr capture");
    let started = Instant::now();
    let mut command = Command::new(program);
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
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{tag}: {} did not finish within {limit:?}", program.display());
            }
            Err(err) => panic!("{tag}: cannot wait for {}: {err}", program.display()),
        }
    };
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

/// True when `tool` starts and reports a version.
fn tool_available(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

// ---------------------------------------------------------------------------
// Profiles, compiling, building, and running.
// ---------------------------------------------------------------------------

/// The profile a case compiles for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile {
    /// The host C compiler and the host shim.
    Host,
    /// m68k AmigaOS 2.0+ through `m68k-amigaos-gcc` and `vamos`.
    HostedAmiga,
    /// The A500/Kickstart 1.3 baseline.
    HostedAmiga13,
    /// The provisional no-libc profile, run through the host no-libc build.
    Freestanding,
}

impl Profile {
    /// Every profile the compiler implements.
    const ALL: [Profile; 4] = [
        Profile::Host,
        Profile::HostedAmiga,
        Profile::HostedAmiga13,
        Profile::Freestanding,
    ];

    /// The `--profile` name.
    fn name(self) -> &'static str {
        match self {
            Profile::Host => "host",
            Profile::HostedAmiga => "hosted-amiga",
            Profile::HostedAmiga13 => "hosted-amiga-13",
            Profile::Freestanding => "freestanding",
        }
    }
}

/// Compiles `source`, with further modules as (file name, text) pairs, for
/// `profile` under `limit`; returns the scratch directory, the compiler run,
/// and the path the emitted C would have.
fn compile_within(
    tag: &str,
    profile: Profile,
    source: &str,
    modules: &[(&str, &str)],
    limit: Duration,
) -> (ScratchDir, Run, PathBuf) {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.write("main.clo", source);
    let c_path = scratch.path().join("out.c");
    let mut command = vec![
        "--profile".to_owned(),
        profile.name().to_owned(),
        "-o".to_owned(),
        c_path.display().to_string(),
        source_path.display().to_string(),
    ];
    for (name, text) in modules {
        command.push(scratch.write(name, text).display().to_string());
    }
    let run = run_bounded(tag, Path::new(env!("CARGO_BIN_EXE_clc")), &command, &[], limit);
    (scratch, run, c_path)
}

/// Compiles `source` for `profile` under the ordinary compiler bound.
fn compile(tag: &str, profile: Profile, source: &str) -> (ScratchDir, Run, PathBuf) {
    compile_within(tag, profile, source, &[], COMPILER_TIMEOUT)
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

/// Builds C files with `compiler` and `flags` into `name`, failing the case
/// when the compiler rejects them.
fn build_c(tag: &str, scratch: &ScratchDir, compiler: &str, flags: &[&str], c_files: &[PathBuf], libs: &[&str], name: &str) -> PathBuf {
    let program = scratch.path().join(name);
    let built = Command::new(compiler)
        .args(flags)
        .arg("-o")
        .arg(&program)
        .args(c_files)
        .args(libs)
        .output()
        .unwrap_or_else(|err| panic!("{tag}: cannot spawn {compiler}: {err}"));
    assert!(
        built.status.success(),
        "{tag}: {compiler} rejected the emitted C ({name}); stderr:\n{}",
        tail(&String::from_utf8_lossy(&built.stderr))
    );
    program
}

/// Runs a built host program under the run bound and asserts it exited 0
/// without a sanitizer report; returns its standard output.
fn run_program(tag: &str, program: &Path, env: &[(&str, &str)]) -> String {
    let run = run_bounded(&format!("{tag}-run"), program, &[], env, RUN_TIMEOUT);
    assert!(
        !run.stderr.contains("AddressSanitizer") && !run.stderr.contains("LeakSanitizer"),
        "{tag}: the run reported a memory error; stderr:\n{}",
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

/// Compiles `source` for `profile`, builds the emitted C with any further C
/// sources, runs it, and returns its standard output; `None` when the
/// profile's tools are missing, after a `skip:` note.
///
/// The host leg builds with the strict flags, or with AddressSanitizer and
/// leak detection when `RDC_ASAN` is set. The hosted-amiga legs build with
/// `m68k-amigaos-gcc` and run under `vamos`. The freestanding leg builds the
/// same unit with the host no-libc flags and runs it.
fn accept_and_run_on(
    tag: &str,
    profile: Profile,
    source: &str,
    modules: &[(&str, &str)],
    c_sources: &[(&str, &str)],
) -> Option<String> {
    let amiga = matches!(profile, Profile::HostedAmiga | Profile::HostedAmiga13);
    if amiga && !(tool_available("m68k-amigaos-gcc") && tool_available("vamos")) {
        eprintln!("skip: {tag}: m68k-amigaos-gcc or vamos is not on PATH");
        return None;
    }
    let (scratch, run, c_path) = compile_within(tag, profile, source, modules, COMPILER_TIMEOUT);
    assert_accepted(tag, &run);
    let mut c_files = vec![c_path];
    for (name, text) in c_sources {
        c_files.push(scratch.write(name, text));
    }
    match profile {
        Profile::Host => {
            if std::env::var_os("RDC_ASAN").is_some() {
                let program = build_c(
                    tag,
                    &scratch,
                    "cc",
                    &["-std=c99", "-O0", "-g", "-fsanitize=address", "-no-pie"],
                    &c_files,
                    &[],
                    "prog-asan",
                );
                Some(run_program(tag, &program, &[("ASAN_OPTIONS", "detect_leaks=1:symbolize=0")]))
            } else {
                let program = build_c(tag, &scratch, "cc", STRICT_FLAGS, &c_files, &[], "prog");
                Some(run_program(tag, &program, &[]))
            }
        }
        Profile::Freestanding => {
            let program = build_c(
                tag,
                &scratch,
                "cc",
                &["-std=c99", "-ffreestanding", "-fno-builtin", "-nostdlib", "-O0", "-g", "-Wall", "-Wextra", "-Werror"],
                &c_files,
                &[],
                "prog",
            );
            Some(run_program(tag, &program, &[]))
        }
        Profile::HostedAmiga | Profile::HostedAmiga13 => {
            let crt = if profile == Profile::HostedAmiga { "-mcrt=nix20" } else { "-mcrt=nix13" };
            let program = build_c(
                tag,
                &scratch,
                "m68k-amigaos-gcc",
                &["-std=c99", crt, "-m68000", "-fwrapv", "-O0", "-g", "-Wall", "-Wextra", "-Werror"],
                &c_files,
                &["-lamiga", "-lm"],
                "prog",
            );
            let output = Command::new("timeout")
                .arg(VAMOS_TIMEOUT_SECS)
                .arg("vamos")
                .arg(&program)
                .current_dir(scratch.path())
                .stdin(Stdio::null())
                .output()
                .unwrap_or_else(|err| panic!("{tag}: cannot spawn vamos: {err}"));
            assert_eq!(
                output.status.code(),
                Some(0),
                "{tag}: the program did not exit 0 under vamos; stderr:\n{}",
                tail(&String::from_utf8_lossy(&output.stderr))
            );
            Some(String::from_utf8_lossy(&output.stdout).into_owned())
        }
    }
}

/// [`accept_and_run_on`] for the host profile with no further sources; the
/// host leg never skips.
fn accept_and_run(tag: &str, source: &str) -> String {
    accept_and_run_on(tag, Profile::Host, source, &[], &[]).expect("the host leg never skips")
}

/// Compiles `source` and asserts it was rejected with no translation unit,
/// returning the run for the caller's diagnostic checks.
fn reject(tag: &str, profile: Profile, source: &str) -> Run {
    let (_scratch, run, c_path) = compile(tag, profile, source);
    assert_ne!(run.status.code(), Some(0), "{tag}: the program must be rejected; stderr:\n{}", tail(&run.stderr));
    assert!(!c_path.exists(), "{tag}: a rejected program must not produce a translation unit");
    run
}

/// The `main.clo:line:column` location of the `occurrence`-th (0-based)
/// appearance of `needle` in `source`, as the compiler reports it.
fn site_of(source: &str, needle: &str, occurrence: usize) -> String {
    let offset = source
        .match_indices(needle)
        .nth(occurrence)
        .unwrap_or_else(|| panic!("`{needle}` occurrence {occurrence} is not in the source"))
        .0;
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |at| at + 1) + 1;
    format!("main.clo:{line}:{column}")
}

/// Asserts the run reported exactly the expected errors, each with its first
/// line and the site its location ends with, in order.
fn assert_errors(tag: &str, run: &Run, expected: &[(&str, &str)]) {
    let sites = run.error_sites();
    assert_eq!(
        sites.len(),
        expected.len(),
        "{tag}: expected {} error(s); stderr tail:\n{}",
        expected.len(),
        tail(&run.stderr)
    );
    for ((line, location), (want_line, want_site)) in sites.iter().zip(expected) {
        assert!(
            line.starts_with(want_line),
            "{tag}: expected `{want_line}`, saw `{line}`; stderr tail:\n{}",
            tail(&run.stderr)
        );
        assert!(
            location.ends_with(want_site),
            "{tag}: `{line}` must be reported at {want_site}, saw `{location}`"
        );
    }
}

/// Asserts the run reported exactly `count` errors, all with `code`.
fn assert_only_code(tag: &str, run: &Run, code: &str, count: usize) {
    let errors = run.errors();
    assert_eq!(errors.len(), count, "{tag}: expected {count} {code}; stderr tail:\n{}", tail(&run.stderr));
    let prefix = format!("error {code}:");
    assert!(
        errors.iter().all(|line| line.starts_with(&prefix)),
        "{tag}: expected only {code}; saw {errors:?}"
    );
}

// ---------------------------------------------------------------------------
// Program text.
// ---------------------------------------------------------------------------

/// Wraps declarations and `main` statements in a program whose `main`
/// returns 0. `print` and `println` are imported for every case.
fn program(declarations: &str, statements: &str) -> String {
    format!(
        "module m;\n\nimport {{ print, println }} from std.io;\n\n{declarations}\nfunc main(): i32 {{\n{statements}    return 0;\n}}\n"
    )
}

/// A digit printer that needs no heap, so a case prints the same numbers on
/// the freestanding profile, which has no string formatting.
const PUT_NUM: &str = "func putDigit(d: usize): void {
    if (d == 0) { print(\"0\"); } else if (d == 1) { print(\"1\"); }
    else if (d == 2) { print(\"2\"); } else if (d == 3) { print(\"3\"); }
    else if (d == 4) { print(\"4\"); } else if (d == 5) { print(\"5\"); }
    else if (d == 6) { print(\"6\"); } else if (d == 7) { print(\"7\"); }
    else if (d == 8) { print(\"8\"); } else { print(\"9\"); }
}

func putNum(n: usize): void {
    if (n >= 10) {
        putNum(n / 10);
    }
    putDigit(n % 10);
}
";

/// The C probe stub the token module links.
///
/// Each token is a four-byte heap block holding its id, so a missing or
/// repeated release shows up under AddressSanitizer as well as in the
/// output. Every release prints `drop <id>`; the totals print at exit.
const PROBE_STUB: &str = r#"#include <stdio.h>
#include <stdlib.h>

static unsigned long probe_allocs;
static unsigned long probe_frees;

static void probe_report(void)
{
    printf("allocs %lu frees %lu\n", probe_allocs, probe_frees);
    fflush(stdout);
}

void *probe_tok_alloc(unsigned int id)
{
    unsigned int *block = malloc(sizeof *block);
    if (block == NULL) {
        abort();
    }
    if (probe_allocs == 0) {
        atexit(probe_report);
    }
    probe_allocs++;
    *block = id;
    return block;
}

void probe_tok_free(void *block)
{
    printf("drop %u\n", *(unsigned int *)block);
    probe_frees++;
    free(block);
}
"#;

/// The `Probe.Tok` module: a move-only handle whose deleter is the stub's
/// printing release.
const TOK_MODULE: &str = r#"module Probe.Tok;

export handle Tok freedBy dropTok;

ffi probetok {
    func probe_tok_alloc(id: u32): Tok;
    func probe_tok_free(take t: Tok): void;
}

export func tok(id: u32): Tok {
    return probe_tok_alloc(id);
}

export func idOf(t: Tok): u32 {
    let v: u32 = 0;
    unsafe {
        let p: raw u32 = raw u32(t);
        v = *p;
    }
    return v;
}

export func dropTok(take t: Tok): void {
    probe_tok_free(take t);
}
"#;

/// The import line a program that uses tokens starts its declarations with.
const TOK_IMPORT: &str = "import { Tok, tok, idOf } from Probe.Tok;\n";

/// Runs a host program that links the token module and returns its output
/// lines.
fn run_with_tokens(tag: &str, source: &str) -> Vec<String> {
    accept_and_run_on(tag, Profile::Host, source, &[("tok.clo", TOK_MODULE)], &[("probe_stub.c", PROBE_STUB)])
        .expect("the host leg never skips")
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Asserts every id in `ids` is released exactly once and the stub's totals
/// agree.
fn assert_released_once(tag: &str, lines: &[String], ids: impl IntoIterator<Item = u32>) {
    let mut expected = 0usize;
    for id in ids {
        expected += 1;
        let drops = lines.iter().filter(|line| **line == format!("drop {id}")).count();
        assert_eq!(drops, 1, "{tag}: `drop {id}` must appear exactly once; output tail: {:?}", last(lines));
    }
    let totals = format!("allocs {expected} frees {expected}");
    assert!(
        lines.iter().any(|line| *line == totals),
        "{tag}: expected `{totals}`; output tail: {:?}",
        last(lines)
    );
}

/// The last lines of an output, for failure messages.
fn last(lines: &[String]) -> &[String] {
    &lines[lines.len().saturating_sub(10)..]
}

// ---------------------------------------------------------------------------
// Shapes.
// ---------------------------------------------------------------------------

/// `chain(n, leaf)`: `S0` holds `leaf` (field text such as `s: Tok`) and each
/// `S_i` holds `S_{i-1}` in field `a`.
fn chain(n: usize, leaf: &str) -> String {
    let mut text = format!("struct S0 {{ {leaf}; }}\n");
    for i in 1..=n {
        text.push_str(&format!("struct S{i} {{ a: S{}; }}\n", i - 1));
    }
    text
}

/// `rchain(n, leaf)`: the chain named against its dependency order, so a
/// name-sorted walk meets every struct before the one it holds.
fn rchain(n: usize, leaf: &str) -> String {
    let mut text = format!("struct N{n:06} {{ {leaf}; }}\n");
    for i in (0..n).rev() {
        text.push_str(&format!("struct N{i:06} {{ a: N{:06}; }}\n", i + 1));
    }
    text
}

/// `array-chain(n, leaf)`: each level holds the previous one in a
/// one-element fixed array.
fn array_chain(n: usize, leaf: &str) -> String {
    let mut text = format!("struct S0 {{ {leaf}; }}\n");
    for i in 1..=n {
        text.push_str(&format!("struct S{i} {{ a: S{}[1]; }}\n", i - 1));
    }
    text
}

/// The `W` wrapper and the `wrap` function that builds `W^n` by inference.
const WRAPPER: &str = "struct W<T> { v: T; }\nfunc wrap<T>(take x: T): W<T> { return W<T> { v: x }; }\n";

/// The written type `W^n<inner>`; only valid for n ≤ 63.
fn wrapped(n: usize, inner: &str) -> String {
    format!("{}{inner}{}", "W<".repeat(n), ">".repeat(n))
}

/// The expression that builds `W^n` around `value` by inference.
fn wrapped_value(n: usize, value: &str) -> String {
    format!("{}{value}{}", "wrap(".repeat(n), ")".repeat(n))
}

/// `diamond(n, leaf)`: each level holds two copies of the previous one.
fn diamond(n: usize, leaf: &str) -> String {
    let mut text = format!("struct D0 {{ {leaf}; }}\n");
    for i in 1..=n {
        text.push_str(&format!("struct D{i} {{ a: D{p}; b: D{p}; }}\n", p = i - 1));
    }
    text
}

/// `wide(w, n)`: each level holds `w` copies of the previous one, over a
/// `u8` leaf.
fn wide(w: usize, n: usize) -> String {
    let mut text = "struct V0 { v: u8; }\n".to_owned();
    for i in 1..=n {
        let fields: Vec<String> = (0..w).map(|f| format!("f{f}: V{};", i - 1)).collect();
        text.push_str(&format!("struct V{i} {{ {} }}\n", fields.join(" ")));
    }
    text
}

/// `tree2` and `tree4`: a node with `arity` boxed children and `leaf`.
fn tree(arity: usize, leaf: &str) -> String {
    let children: Vec<String> = (0..arity).map(|c| format!("c{c}: Box<T>?;")).collect();
    format!("struct T {{ {} {leaf}; }}\n", children.join(" "))
}

/// `cycle(k)`: `C_i` holds `C_{(i+1) mod k}` by value and a `String`.
fn cycle(k: usize) -> String {
    (0..k)
        .map(|i| format!("struct C{i} {{ a: C{}; s: String; }}\n", (i + 1) % k))
        .collect()
}

/// `arrays(d)`: `A0` holds a token and each `A_i` holds four `A_{i-1}`.
fn arrays(d: usize) -> String {
    let mut text = "struct A0 { t: Tok; }\n".to_owned();
    for i in 1..=d {
        text.push_str(&format!("struct A{i} {{ a: A{}[4]; }}\n", i - 1));
    }
    text
}

/// `ring(k)`: `C_i` owns `C_{i+1}` through a `Box` and points back at
/// `C_{i-1}` through `raw`; the last also holds a `raw u8`.
fn ring(k: usize) -> String {
    let mut text = String::new();
    for i in 0..k {
        let next = (i + 1) % k;
        let prev = (i + k - 1) % k;
        let extra = if i == k - 1 { " p: raw u8;" } else { "" };
        text.push_str(&format!("struct C{i} {{ n: Box<C{next}>?; b: raw C{prev};{extra} }}\n"));
    }
    text
}

/// `xchain(k)`: a generic chain whose every level instantiates the previous
/// one with two different wrappers.
fn xchain(k: usize) -> String {
    let mut text = "struct A<T> { v: T; }\nstruct B<T> { v: T; }\nstruct X0<T> { v: T; }\n".to_owned();
    for i in 1..=k {
        text.push_str(&format!("struct X{i}<T> {{ a: X{p}<A<T>>; b: X{p}<B<T>>; }}\n", p = i - 1));
    }
    text
}

/// Builders for `chain(n, <field>: Tok)`: `mk_i(id)` returns an `S_i` whose
/// leaf token, in field `field`, carries `id`.
fn chain_builders(n: usize, field: &str) -> String {
    let mut text = format!("func mk0(id: u32): S0 {{ return S0 {{ {field}: tok(id) }}; }}\n");
    for i in 1..=n {
        text.push_str(&format!("func mk{i}(id: u32): S{i} {{ return S{i} {{ a: mk{}(id) }}; }}\n", i - 1));
    }
    text
}

/// Builders for `diamond(n, t: Tok)`: `mk_i(id)` gives the leaves of an
/// `D_i` the ids `id .. id + 2^i - 1`, left subtree first.
fn diamond_builders(n: usize) -> String {
    let mut text = "func mk0(id: u32): D0 { return D0 { t: tok(id) }; }\n".to_owned();
    for i in 1..=n {
        text.push_str(&format!(
            "func mk{i}(id: u32): D{i} {{ return D{i} {{ a: mk{p}(id), b: mk{p}(id + {half}) }}; }}\n",
            p = i - 1,
            half = 1u64 << (i - 1)
        ));
    }
    text
}

/// Builders for `arrays(d)`: `mk_i(id)` gives the leaves of an `A_i` the ids
/// `id .. id + 4^i - 1`, element by element.
fn arrays_builders(d: usize) -> String {
    let mut text = "func mk0(id: u32): A0 { return A0 { t: tok(id) }; }\n".to_owned();
    for i in 1..=d {
        let quarter = 1u64 << (2 * (i - 1));
        text.push_str(&format!(
            "func mk{i}(id: u32): A{i} {{ return A{i} {{ a: [mk{p}(id), mk{p}(id + {quarter}), mk{p}(id + {two}), mk{p}(id + {three})] }}; }}\n",
            p = i - 1,
            two = 2 * quarter,
            three = 3 * quarter
        ));
    }
    text
}

// ---------------------------------------------------------------------------
// Sizes and layout: extents in dependency order, exact sizes, the size limit,
// the enum backing, and the stack-frame warning.
// ---------------------------------------------------------------------------

/// An extent that measures a struct whose own extent measures a third
/// struct gets the final size, whatever the declaration order, on every
/// profile that runs.
#[test]
fn should_fold_sizeof_extents_in_dependency_order_when_declared_in_either_order() {
    let a = "struct A { buf: u8[sizeof(B)]; }\n";
    let b = "struct B { x: u32; c: u8[sizeof(C)]; }\n";
    let c = "struct C { a: u32; b: u32; }\n";
    let body = "    let a: A = A {};\n    putNum(len(a.buf));\n    print(\" \");\n    putNum(sizeof(B));\n    println(\"\");\n";
    for (order, decls) in [("abc", format!("{a}{b}{c}")), ("cba", format!("{c}{b}{a}"))] {
        let source = program(&format!("{decls}{PUT_NUM}"), body);
        for profile in [Profile::Host, Profile::HostedAmiga, Profile::Freestanding] {
            let tag = format!("dep-order-{order}-{}", profile.name());
            if let Some(out) = accept_and_run_on(&tag, profile, &source, &[], &[]) {
                assert_eq!(out.trim(), "12 12", "{tag}");
            }
        }
    }
}

/// A chain of extents named against its declaration order folds to
/// the innermost struct's size.
#[test]
fn should_fold_a_chain_of_sizeof_extents_when_declared_before_what_they_measure() {
    let source = program(
        "struct C { z: u8[sizeof(B)]; }\nstruct B { x: u8[sizeof(A)]; }\nstruct A { buf: u8[3]; }\n",
        "    let c: C = C {};\n    println($\"{len(c.z)}\");\n",
    );
    assert_eq!(accept_and_run("extent-chain", &source).trim(), "3");
}

/// An extent read through a module constant waits for the struct the
/// constant measures.
#[test]
fn should_fold_an_extent_through_a_constant_when_the_constant_measures_a_later_struct() {
    let source = program(
        "struct A { y: u8[sizeof(B)]; }\nstruct B { x: u32[M]; }\nconst M: usize = sizeof(C);\nstruct C { v: u32[2]; }\n",
        "    println($\"{sizeof(A)}\");\n",
    );
    assert_eq!(accept_and_run("extent-const", &source).trim(), "32");
}

/// A `sizeof` cycle among extents reports E10224 at each extent of the
/// cycle, in time.
#[test]
fn should_report_each_extent_of_a_sizeof_cycle_as_not_constant() {
    let single = program("struct A { x: u8[sizeof(A)]; }\n", "");
    let run = reject("sizeof-cycle-self", Profile::Host, &single);
    assert_errors(
        "sizeof-cycle-self",
        &run,
        &[("error E10224: expression is not constant", &site_of(&single, "sizeof(A)", 0))],
    );
    let pair = program("struct A { x: u8[sizeof(B)]; }\nstruct B { y: u8[sizeof(A)]; }\n", "");
    let run = reject("sizeof-cycle-pair", Profile::Host, &pair);
    assert_errors(
        "sizeof-cycle-pair",
        &run,
        &[
            ("error E10224: expression is not constant", &site_of(&pair, "sizeof(B)", 0)),
            ("error E10224: expression is not constant", &site_of(&pair, "sizeof(A)", 0)),
        ],
    );
}

/// `sizeof` and `offsetof` of structs nested 40 and 64 levels deep
/// fold exactly in a constant, an extent, and a value position.
#[test]
fn should_measure_structs_nested_forty_and_sixty_four_levels_deep() {
    let source = program(
        &format!("{}const N: usize = sizeof(S40);\n", chain(64, "v: u32")),
        "    let b: u8[sizeof(S64)] = [; 0];\n    println($\"{N} {len(b)} {offsetof(S40, a)}\");\n",
    );
    assert_eq!(accept_and_run("deep-sizeof", &source).trim(), "4 4 0");
}

/// Guard: a 20-level diamond measures its full size.
#[test]
fn should_measure_a_twenty_level_diamond() {
    let source = program(&diamond(20, "v: u8"), "    println($\"{sizeof(D20)}\");\n");
    assert_eq!(accept_and_run("diamond-size", &source).trim(), "1048576");
}

/// A struct one byte larger than the largest size `isize` holds is
/// reported once at its name on every profile, and no C is written.
#[test]
fn should_report_a_struct_larger_than_the_isize_limit_on_every_profile() {
    let source = program("struct Big { a: u8[2147483647]; b: u8; }\n", "");
    for profile in Profile::ALL {
        let tag = format!("too-large-{}", profile.name());
        let run = reject(&tag, profile, &source);
        let line = format!(
            "error E11202: type 'Big' is too large for profile '{}' (2147483648 bytes)",
            profile.name()
        );
        assert_errors(&tag, &run, &[(&line, &site_of(&source, "Big", 0))]);
        assert_eq!(run.errors(), vec![line.as_str()], "{tag}: the first line must be exact");
    }
}

/// Guard: a struct exactly at the limit is accepted on every profile,
/// and the Amiga C compiler accepts its emitted C.
#[test]
fn should_accept_a_struct_at_the_isize_limit_on_every_profile() {
    let source = program("struct Edge { a: u8[2147483646]; b: u8; }\n", "");
    for profile in Profile::ALL {
        let tag = format!("at-limit-{}", profile.name());
        let (scratch, run, c_path) = compile(&tag, profile, &source);
        assert_accepted(&tag, &run);
        if profile != Profile::HostedAmiga {
            continue;
        }
        if !tool_available("m68k-amigaos-gcc") {
            eprintln!("skip: {tag}: m68k-amigaos-gcc is not on PATH");
            continue;
        }
        build_c(
            &tag,
            &scratch,
            "m68k-amigaos-gcc",
            &["-std=c99", "-mcrt=nix20", "-m68000", "-fwrapv", "-O0", "-Wall", "-Wextra", "-Werror"],
            &[c_path],
            &["-lamiga", "-lm"],
            "prog",
        );
    }
}

/// A local array one byte past the limit is reported once at its
/// written type.
#[test]
fn should_report_an_oversized_local_array_at_its_type() {
    let source = program("", "    let x: u32[536870912] = [; 0];\n");
    let run = reject("large-local", Profile::Host, &source);
    assert_errors(
        "large-local",
        &run,
        &[(
            "error E11202: type 'u32[536870912]' is too large for profile 'host' (2147483648 bytes)",
            &site_of(&source, "u32[536870912]", 0),
        )],
    );
}

/// A generic instance that is too large only as a whole is reported
/// once at the parameter's written type.
#[test]
fn should_report_an_oversized_generic_instance_at_the_parameter_type() {
    let source = program(
        "struct W2<T> { a: T; b: T; }\nfunc f(borrow w: W2<u8[1073741824]>): i32 { return 0; }\n",
        "",
    );
    let run = reject("large-instance", Profile::Host, &source);
    assert_errors(
        "large-instance",
        &run,
        &[(
            "error E11202: type 'W2<u8[1073741824]>' is too large for profile 'host' (2147483648 bytes)",
            &site_of(&source, "W2<u8[1073741824]>", 0),
        )],
    );
}

/// Guard: two enums backed by each other report E10211 twice, and a
/// `sizeof` of one adds one E10224, in time.
#[test]
fn should_report_an_enum_backing_cycle_without_walking_it() {
    let enums = "enum A: B { x }\nenum B: A { y }\n";
    let run = reject("enum-cycle-enums", Profile::Host, &program(enums, ""));
    assert_only_code("enum-cycle-enums", &run, "E10211", 2);
    let source = program(&format!("{enums}const N: usize = sizeof(A);\n"), "");
    let run = reject("enum-cycle-sizeof", Profile::Host, &source);
    let errors = run.errors();
    assert_eq!(errors.len(), 3, "enum-cycle-sizeof: {errors:?}");
    assert_eq!(errors.iter().filter(|line| line.starts_with("error E10211:")).count(), 2, "enum-cycle-sizeof: {errors:?}");
    let sizeof = run
        .error_sites()
        .into_iter()
        .find(|(line, _)| line.starts_with("error E10224:"))
        .unwrap_or_else(|| panic!("enum-cycle-sizeof: expected one E10224; saw {errors:?}"));
    assert!(sizeof.1.ends_with(&site_of(&source, "sizeof(A)", 0)), "enum-cycle-sizeof: E10224 at {}", sizeof.1);
}

/// The 68000 stack-frame warning counts a parameter of a struct
/// nested 2, 31, and 40 levels over a 2,048-byte leaf.
#[test]
fn should_warn_about_a_deep_struct_parameter_on_the_amiga_frame_limit() {
    for n in [2usize, 31, 40] {
        let tag = format!("frame-{n}");
        let source = program(
            &format!("{}func f(x: S{n}): i32 {{ return 1; }}\n", chain(n, "buf: u8[2048]")),
            "",
        );
        let (_scratch, run, _) = compile(&tag, Profile::HostedAmiga, &source);
        assert_accepted(&tag, &run);
        let warnings: Vec<&str> = run
            .warnings()
            .into_iter()
            .filter(|line| line.starts_with("warning W10004:"))
            .collect();
        assert_eq!(warnings.len(), 1, "{tag}: expected one W10004; stderr tail:\n{}", tail(&run.stderr));
        assert!(
            warnings[0].starts_with("warning W10004: stack frame of 'f' is "),
            "{tag}: expected the frame warning for 'f'; saw {warnings:?}"
        );
    }
}

/// `--explain E11202` prints the registry row.
#[test]
fn should_explain_the_type_size_limit() {
    let run = run_bounded(
        "explain",
        Path::new(env!("CARGO_BIN_EXE_clc")),
        &args(&["--explain", "E11202"]),
        &[],
        COMPILER_TIMEOUT,
    );
    assert_eq!(run.status.code(), Some(0), "explain: stderr:\n{}", run.stderr);
    let text = format!("{}{}", run.stdout, run.stderr);
    assert!(
        text.contains("error E11202: type '{type}' is too large for profile '{profile}' ({size} bytes)"),
        "explain: the first line must be the registry template; saw:\n{text}"
    );
    assert!(
        text.contains("help: split the data or allocate it at run time"),
        "explain: the help must be the registry's; saw:\n{text}"
    );
}

/// Guard: a struct that names itself only behind a handle-backed
/// container, a raw pointer in a type argument, a `sizeof(raw A)`, or a
/// `sizeof(Box<N>)` is not a by-value cycle, and the two extents measure the
/// profile's pointer.
#[test]
fn should_accept_self_references_that_are_not_held_by_value() {
    let programs = [
        (
            "array",
            program(
                "import { Array } from std.mem;\nstruct Node { kids: Array<Node>; v: i32; }\n",
                "    println(\"ok\");\n",
            ),
            None,
        ),
        (
            "raw-arg",
            program(
                "struct P<T> { p: raw T; }\nstruct M { q: P<M>; }\n",
                "    let m: M = M {};\n    println(\"ok\");\n",
            ),
            None,
        ),
        (
            "sizeof-raw",
            program(
                "struct A { x: u8[sizeof(raw A)]; next: raw A; }\n",
                "    let a: A = A {};\n    println($\"{len(a.x)}\");\n",
            ),
            Some(()),
        ),
        (
            "sizeof-box",
            program(
                "struct N { kids: u8[sizeof(Box<N>)]; b: Box<N>?; }\n",
                "    let n: N = N {};\n    println($\"{len(n.kids)}\");\n",
            ),
            Some(()),
        ),
    ];
    for (name, source, measures) in &programs {
        for (profile, pointer) in [(Profile::Host, "8"), (Profile::HostedAmiga, "4")] {
            let tag = format!("not-by-value-{name}-{}", profile.name());
            let Some(out) = accept_and_run_on(&tag, profile, source, &[], &[]) else {
                continue;
            };
            let expected = if measures.is_some() { pointer } else { "ok" };
            assert_eq!(out.trim(), expected, "{tag}");
        }
    }
}

/// An extent in a function parameter, a module array, a struct field
/// that reads a module array's length, and an enum member value each fold
/// against the final size, in both declaration orders, on host and Amiga.
#[test]
fn should_fold_signature_global_and_enum_extents_in_either_order() {
    let b = "struct B { x: u32; y: u32; }\n";
    let cases: [(&str, Vec<&str>, &str); 4] = [
        (
            "signature",
            vec!["func f(x: u8[sizeof(B)]): usize { return len(x); }\n", b],
            "    let buf: u8[8] = [; 0];\n    println($\"{f(buf)}\");\n",
        ),
        (
            "global",
            vec!["let g: u8[sizeof(A)] = [; 0];\n", "struct A { buf: u8[sizeof(B)]; }\n", b],
            "    println($\"{len(g)}\");\n",
        ),
        (
            "global-len",
            vec!["struct C { z: u8[len(G)]; }\n", "let G: u8[sizeof(B)] = [; 0];\n", b],
            "    let c: C = C {};\n    println($\"{len(c.z)}\");\n",
        ),
        (
            "enum",
            vec![
                "struct C { z: u8[usize(E.a)]; }\n",
                "enum E: u32 { a = sizeof(A) }\n",
                "struct A { buf: u8[sizeof(B)]; }\n",
                b,
            ],
            "    let c: C = C {};\n    println($\"{len(c.z)}\");\n",
        ),
    ];
    for (name, decls, body) in &cases {
        let forward: String = decls.concat();
        let backward: String = decls.iter().rev().copied().collect();
        for (order, text) in [("forward", forward), ("backward", backward)] {
            let source = program(&text, body);
            for profile in [Profile::Host, Profile::HostedAmiga] {
                let tag = format!("folds-{name}-{order}-{}", profile.name());
                if let Some(out) = accept_and_run_on(&tag, profile, &source, &[], &[]) {
                    assert_eq!(out.trim(), "8", "{tag}");
                }
            }
        }
    }
}
