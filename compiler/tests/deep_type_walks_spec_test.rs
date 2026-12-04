//! Specification tests for questions the compiler answers about a type at any
//! depth: whether it copies or moves, how large it is, whether it reaches a
//! volatile overlay, whether it contains itself by value, and how its drops
//! are emitted.
//!
//! Each case generates a program from one of the named shapes below, runs the
//! built `clc` on it as a child process under a CPU-time limit, and asserts the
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

/// How much CPU time one compiler run may use before the case fails as a
/// hang.
const COMPILER_TIMEOUT: Duration = Duration::from_secs(10);

/// How much CPU time a compiler run on a 20,000-struct chain may use.
///
/// The base compiler emits that chain in about 5.5 s, so the ordinary
/// ten-second bound would leave little margin without proving anything more
/// about the stack it pins.
const LONG_CHAIN_TIMEOUT: Duration = Duration::from_secs(60);

/// How much CPU time one built program may use before the case fails as a
/// hang.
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

/// How many times its CPU-time limit a process may take on the wall clock
/// before the case fails as a process that blocks without computing.
const WALL_FACTOR: u32 = 12;

/// The signal the kernel sends a process that passes its CPU-time limit.
const SIGXCPU: i32 = 24;

/// Runs `program` with `args` under `limit` in `dir`, capturing its output in
/// files so a large diagnostic stream cannot block the child.
///
/// The limit is CPU time, enforced by the kernel through the shell's
/// `ulimit -S -t`, so the work a run does is bounded the same way on a quiet
/// host and on one loaded by other jobs; the wall clock only catches a
/// process that blocks, at `WALL_FACTOR` times the limit. The case fails when
/// the process passes either bound or ends by a signal: a crash or a hang is
/// never an acceptable answer.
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

/// Compiles a host program that imports the token module and asserts it was
/// rejected with no translation unit, returning the run.
fn reject_with_tokens(tag: &str, source: &str) -> Run {
    let (_scratch, run, c_path) = compile_within(tag, Profile::Host, source, &[("tok.clo", TOK_MODULE)], COMPILER_TIMEOUT);
    assert_ne!(run.status.code(), Some(0), "{tag}: the program must be rejected; stderr:\n{}", tail(&run.stderr));
    assert!(!c_path.exists(), "{tag}: a rejected program must not produce a translation unit");
    run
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

// ---------------------------------------------------------------------------
// Duplicability, moves, and drops at depth.
// ---------------------------------------------------------------------------

/// The `main.clo` location `shift` columns after the `occurrence`-th
/// (0-based) appearance of `needle` in `source`.
fn site_after(source: &str, needle: &str, occurrence: usize, shift: usize) -> String {
    let base = site_of(source, needle, occurrence);
    let (prefix, column) = base.rsplit_once(':').expect("a location");
    let column: usize = column.parse().expect("a column");
    format!("{prefix}:{}", column + shift)
}

/// Builders for `array-chain(n, <field>: Tok)`: `mk_i(id)` returns an `S_i`
/// whose leaf token carries `id`.
fn array_chain_builders(n: usize, field: &str) -> String {
    let mut text = format!("func mk0(id: u32): S0 {{ return S0 {{ {field}: tok(id) }}; }}\n");
    for i in 1..=n {
        text.push_str(&format!("func mk{i}(id: u32): S{i} {{ return S{i} {{ a: [mk{}(id)] }}; }}\n", i - 1));
    }
    text
}

/// A program over `chain(n, s: Tok)` whose `main` runs `body` after the
/// shared helpers; the chain and its builders come last, so the lines of
/// `main` do not depend on `n`.
fn tok_chain_program(n: usize, helpers: &str, body: &str) -> String {
    program(
        &format!("{TOK_IMPORT}{helpers}"),
        &format!("{body}"),
    ) + &chain(n, "s: Tok")
        + &chain_builders(n, "s")
}

/// Guard: a token held 31 struct levels deep and moved into a `take`
/// parameter is released exactly once.
#[test]
fn should_release_a_moved_leaf_once_at_depth_31() {
    let source = tok_chain_program(
        31,
        "func peel(take x: S31): i32 { return 1; }\n",
        "    let v: S31 = mk31(1);\n    let r: i32 = peel(v);\n    println($\"{r}\");\n",
    );
    let lines = run_with_tokens("move-31", &source);
    assert!(lines.contains(&"1".to_owned()), "move-31: {lines:?}");
    assert_released_once("move-31", &lines, [1]);
}

/// A token held 32 struct levels deep is moved, not copied, and released
/// exactly once.
#[test]
fn should_release_a_moved_leaf_once_at_depth_32() {
    let source = tok_chain_program(
        32,
        "func peel(take x: S32): i32 { return 1; }\n",
        "    let v: S32 = mk32(1);\n    let r: i32 = peel(v);\n    println($\"{r}\");\n",
    );
    let lines = run_with_tokens("move-32", &source);
    assert!(lines.contains(&"1".to_owned()), "move-32: {lines:?}");
    assert_released_once("move-32", &lines, [1]);
}

/// A token held 40 and 64 struct levels deep is moved and released exactly
/// once.
#[test]
fn should_release_a_moved_leaf_once_at_depths_40_and_64() {
    for n in [40usize, 64] {
        let tag = format!("move-{n}");
        let source = tok_chain_program(
            n,
            &format!("func peel(take x: S{n}): i32 {{ return 1; }}\n"),
            &format!("    let v: S{n} = mk{n}(1);\n    let r: i32 = peel(v);\n    println($\"{{r}}\");\n"),
        );
        let lines = run_with_tokens(&tag, &source);
        assert!(lines.contains(&"1".to_owned()), "{tag}: {lines:?}");
        assert_released_once(&tag, &lines, [1]);
    }
}

/// A copy of a value that holds a token at any depth is a move, so a later
/// use of the source reports one E10020 at that use (n = 31 is a guard).
#[test]
fn should_report_a_use_after_a_copy_of_a_deep_owner() {
    for n in [31usize, 32, 40, 64] {
        let tag = format!("copy-use-{n}");
        let source = tok_chain_program(
            n,
            &format!("func peel(take x: S{n}): i32 {{ return 1; }}\n"),
            &format!(
                "    let w: S{n} = mk{n}(1);\n    let c: S{n} = w;\n    let a: i32 = peel(c);\n    let b: i32 = peel(w);\n    println($\"{{a + b}}\");\n"
            ),
        );
        let run = reject_with_tokens(&tag, &source);
        let errors = run.error_sites();
        assert_eq!(errors.len(), 1, "{tag}: expected one E10020; stderr tail:\n{}", tail(&run.stderr));
        assert!(errors[0].0.starts_with("error E10020:"), "{tag}: {errors:?}");
        assert!(
            errors[0].1.ends_with(&site_after(&source, "peel(w)", 0, 5)),
            "{tag}: E10020 must be at the `w` in `peel(w)`; saw {}",
            errors[0].1
        );
    }
}

/// A token held in one-element fixed arrays 15, 16, and 17 levels deep
/// moves: a copy then a use reports one E10020, and a move releases it once
/// (n = 15 is a guard).
#[test]
fn should_move_a_leaf_nested_in_fixed_arrays() {
    for n in [15usize, 16, 17] {
        let decls = |helpers: &str, body: &str| {
            program(&format!("{TOK_IMPORT}{helpers}"), body) + &array_chain(n, "s: Tok") + &array_chain_builders(n, "s")
        };
        let peel = format!("func peel(take x: S{n}): i32 {{ return 1; }}\n");
        let tag = format!("array-copy-{n}");
        let copy = decls(
            &peel,
            &format!("    let w: S{n} = mk{n}(1);\n    let c: S{n} = w;\n    let a: i32 = peel(c);\n    let b: i32 = peel(w);\n    println($\"{{a + b}}\");\n"),
        );
        let run = reject_with_tokens(&tag, &copy);
        assert_only_code(&tag, &run, "E10020", 1);
        let tag = format!("array-move-{n}");
        let moved = decls(&peel, &format!("    let v: S{n} = mk{n}(1);\n    let r: i32 = peel(v);\n    println($\"{{r}}\");\n"));
        let lines = run_with_tokens(&tag, &moved);
        assert_released_once(&tag, &lines, [1]);
    }
}

/// A token wrapped in `W` 31, 33, 64, and 95 times, built by inference,
/// moves: a copy then a use reports one E10020 (n = 31 is a guard).
#[test]
fn should_report_a_use_after_a_copy_of_a_deep_generic_owner() {
    for n in [31usize, 33, 64, 95] {
        let tag = format!("generic-copy-{n}");
        let source = program(
            &format!("{TOK_IMPORT}{WRAPPER}func peel<T>(take x: T): i32 {{ return 1; }}\n"),
            &format!(
                "    let w = {};\n    let c = w;\n    let a: i32 = peel(c);\n    let b: i32 = peel(w);\n    println($\"{{a + b}}\");\n",
                wrapped_value(n, "tok(1)")
            ),
        );
        let run = reject_with_tokens(&tag, &source);
        assert_only_code(&tag, &run, "E10020", 1);
    }
}

/// One cell of the move matrix: a container of an `S_n` and an operation on
/// it.
struct Cell {
    /// The container's name, for the tag.
    container: &'static str,
    /// The operation's name, for the tag.
    operation: &'static str,
}

/// The value type, its two constructors (ids 1-2 and 3-4), and any extra
/// declarations of one container of `S{N}` (`{N}` is replaced by the depth).
fn container_parts(container: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    match container {
        "local" => ("S{N}", "mk{N}(1)", "mk{N}(3)", ""),
        "array" => ("S{N}[2]", "[mk{N}(1), mk{N}(2)]", "[mk{N}(3), mk{N}(4)]", ""),
        "box" => ("Box<S{N}>", "boxNew(mk{N}(1))", "boxNew(mk{N}(3))", ""),
        "growable" => (
            "Array<S{N}>",
            "grow(1)",
            "grow(3)",
            "func grow(id: u32): Array<S{N}> { let xs: Array<S{N}> = arrayNew<S{N}>(); push(xs, mk{N}(id)); return xs; }\n",
        ),
        "pass" => ("S{N}", "pass(mk{N}(1))", "pass(mk{N}(3))", ""),
        "return" => ("S{N}", "make(1)", "make(3)", "func make(id: u32): S{N} { return mk{N}(id); }\n"),
        "field" => ("H", "H { s: mk{N}(1) }", "H { s: mk{N}(3) }", ""),
        "capture" => ("S{N}", "mk{N}(1)", "mk{N}(3)", ""),
        other => unreachable!("unknown container {other}"),
    }
}

/// The statements of one operation on the value `v`.
fn operation_body(operation: &str, container: &str, again: &str) -> String {
    let observe = if container == "capture" {
        "    ([borrow v] (k: i32) => { let q: i32 = observe(v) + k; })(1);\n"
    } else {
        ""
    };
    let op = match operation {
        "move" => "    consume(v);\n".to_owned(),
        "copy-use" => "    let c = v;\n    consume(c);\n    consume(v);\n".to_owned(),
        "scope-end" => String::new(),
        "reassign" => format!("    v = {again};\n"),
        "conditional" => "    if (cond()) {\n        consume(v);\n    }\n".to_owned(),
        other => unreachable!("unknown operation {other}"),
    };
    format!("{observe}{op}")
}

/// One matrix program at depth `n`: the cell's code first, the chain and its
/// builders last, so every reported site is on the same line at every depth.
fn matrix_program(cell: &Cell, n: usize) -> String {
    let (ty, make, again, extra) = container_parts(cell.container);
    let helpers = format!(
        "import {{ Array, arrayNew, push, boxNew }} from std.mem;\n\
         struct H {{ s: S{{N}}; }}\n\
         func pass<T>(take x: T): T {{ return x; }}\n\
         func cond(): bool {{ return true; }}\n\
         func observe(borrow x: S{{N}}): i32 {{ return 1; }}\n\
         func consume(take x: {ty}): void {{ }}\n\
         {extra}"
    );
    let body = format!("    let v: {ty} = {make};\n{}    println(\"end\");\n", operation_body(cell.operation, cell.container, again));
    let depth = n.to_string();
    tok_chain_program(n, &helpers.replace("{N}", &depth), &body.replace("{N}", &depth))
}

/// The observable result of one matrix program: its output lines when
/// accepted, or each error's code and location when rejected.
fn matrix_result(tag: &str, source: &str) -> Result<Vec<String>, Vec<(String, String)>> {
    let (scratch, run, c_path) = compile_within(tag, Profile::Host, source, &[("tok.clo", TOK_MODULE)], COMPILER_TIMEOUT);
    if run.status.code() != Some(0) {
        assert!(!c_path.exists(), "{tag}: no C for a rejected program");
        return Err(run
            .error_sites()
            .into_iter()
            .map(|(line, location)| {
                let code = line.split(':').next().unwrap_or_default().to_owned();
                let site = location.rsplit('/').next().unwrap_or_default().to_owned();
                (code, site)
            })
            .collect());
    }
    drop(scratch);
    Ok(run_with_tokens(tag, source))
}

/// Every container of a token held 31 levels deep gives the same result at
/// 32, 40, and 64 levels for every operation: an accepted program releases
/// every token exactly once, and a rejected one reports the same codes at
/// the same sites (the depth-31 cells are guards).
#[test]
fn should_move_copy_and_drop_every_container_the_same_way_at_any_depth() {
    let containers = ["local", "array", "box", "growable", "pass", "return", "field", "capture"];
    let operations = ["move", "copy-use", "scope-end", "reassign", "conditional"];
    for container in containers {
        for operation in operations {
            let cell = Cell { container, operation };
            let shallow_tag = format!("matrix-{container}-{operation}-31");
            let shallow = matrix_result(&shallow_tag, &matrix_program(&cell, 31));
            match (&shallow, operation) {
                (Err(errors), "copy-use") => assert!(
                    errors.iter().all(|(code, _)| code == "error E10020") && !errors.is_empty(),
                    "{shallow_tag}: a copy then a use reports E10020; saw {errors:?}"
                ),
                (Ok(lines), op) if op != "copy-use" => {
                    let ids: Vec<u32> = match (container, op) {
                        ("array", "reassign") => vec![1, 2, 3, 4],
                        ("array", _) => vec![1, 2],
                        (_, "reassign") => vec![1, 3],
                        _ => vec![1],
                    };
                    assert_released_once(&shallow_tag, lines, ids);
                }
                (other, op) => panic!("{shallow_tag}: unexpected result for {op}: {other:?}"),
            }
            for n in [32usize, 40, 64] {
                let tag = format!("matrix-{container}-{operation}-{n}");
                let deep = matrix_result(&tag, &matrix_program(&cell, n));
                assert_eq!(deep, shallow, "{tag}: the result must equal the depth-31 result");
            }
        }
    }
}

/// Builders and leaf readers for `chain(n, v: i32)`: `mk_i(x)` puts `x` in
/// the leaf and `get_i` reads it back.
fn int_chain_helpers(n: usize) -> String {
    let mut text = "func mk0(x: i32): S0 { return S0 { v: x }; }\nfunc get0(s: S0): i32 { return s.v; }\n".to_owned();
    for i in 1..=n {
        text.push_str(&format!(
            "func mk{i}(x: i32): S{i} {{ return S{i} {{ a: mk{p}(x) }}; }}\nfunc get{i}(s: S{i}): i32 {{ return get{p}(s.a); }}\n",
            p = i - 1
        ));
    }
    text
}

/// Guard: copyable values nested 40 and 64 levels deep, in fixed arrays 20
/// levels deep, and wrapped in `W` 64 times copy as values.
#[test]
fn should_copy_deep_copyable_values() {
    for n in [40usize, 64] {
        let tag = format!("copy-chain-{n}");
        let source = program(
            &format!("{}{}", chain(n, "v: i32"), int_chain_helpers(n)),
            &format!("    let a: S{n} = mk{n}(7);\n    let b: S{n} = a;\n    let c: S{n} = a;\n    println($\"{{get{n}(a) + get{n}(b) + get{n}(c)}}\");\n"),
        );
        assert_eq!(accept_and_run(&tag, &source).trim(), "21", "{tag}");
    }
    let unwrap = "func unwrap<T>(x: W<T>): T { return x.v; }\n";
    let source = program(
        &format!("{WRAPPER}{unwrap}"),
        &format!(
            "    let a = {};\n    let b = a;\n    let c = a;\n    println($\"{{{} + {} + {}}}\");\n",
            wrapped_value(64, "7"),
            format!("{}a{}", "unwrap(".repeat(64), ")".repeat(64)),
            format!("{}b{}", "unwrap(".repeat(64), ")".repeat(64)),
            format!("{}c{}", "unwrap(".repeat(64), ")".repeat(64)),
        ),
    );
    assert_eq!(accept_and_run("copy-generic-64", &source).trim(), "21");
    let mut helpers = "func mk0(x: i32): S0 { return S0 { v: x }; }\nfunc get0(s: S0): i32 { return s.v; }\n".to_owned();
    for i in 1..=20 {
        helpers.push_str(&format!(
            "func mk{i}(x: i32): S{i} {{ return S{i} {{ a: [mk{p}(x)] }}; }}\nfunc get{i}(s: S{i}): i32 {{ return get{p}(s.a[0]); }}\n",
            p = i - 1
        ));
    }
    let source = program(
        &format!("{}{helpers}", array_chain(20, "v: i32")),
        "    let a: S20 = mk20(7);\n    let b: S20 = a;\n    let c: S20 = a;\n    println($\"{get20(a) + get20(b) + get20(c)}\");\n",
    );
    assert_eq!(accept_and_run("copy-array-20", &source).trim(), "21");
}

/// A `borrow` parameter of a struct that holds a `String` 40 levels deep is
/// passed by pointer, as it is at 31 levels.
#[test]
fn should_pass_a_deep_owner_borrow_parameter_by_pointer() {
    for n in [31usize, 40] {
        let tag = format!("borrow-pointer-{n}");
        let mut builders = "func mk0(): S0 { return S0 { s: stringOf(\"x\") }; }\n".to_owned();
        for i in 1..=n {
            builders.push_str(&format!("func mk{i}(): S{i} {{ return S{i} {{ a: mk{}() }}; }}\n", i - 1));
        }
        let source = program(
            &format!("import {{ stringOf }} from std.text;\n{}{builders}func look(borrow x: S{n}): i32 {{ return 1; }}\n", chain(n, "s: String")),
            &format!("    let v: S{n} = mk{n}();\n    println($\"{{look(v)}}\");\n"),
        );
        let (_scratch, run, c_path) = compile(&tag, Profile::Host, &source);
        assert_accepted(&tag, &run);
        let emitted = std::fs::read_to_string(&c_path).expect("the emitted C");
        assert!(
            emitted.contains(&format!("look(ClS{n} *")),
            "{tag}: the prototype of `look` must take a pointer"
        );
        assert_eq!(accept_and_run(&tag, &source).trim(), "1", "{tag}");
    }
}

/// A module-level `let` of a struct that holds a `String` 3 and 40 levels
/// deep is not duplicable and reports one E11106 (n = 3 is a guard).
#[test]
fn should_report_a_deep_owner_module_let() {
    for n in [3usize, 40] {
        let tag = format!("module-let-{n}");
        let source = program(&format!("{}let g: S{n} = S{n} {{}};\n", chain(n, "s: String")), "");
        let run = reject(&tag, Profile::Host, &source);
        assert_only_code(&tag, &run, "E11106", 1);
    }
}

// ---------------------------------------------------------------------------
// By-value cycles and generic growth.
// ---------------------------------------------------------------------------

/// The first line of a by-value cycle report.
fn contains_itself(name: &str, path: &str) -> String {
    format!("error E10228: struct '{name}' contains itself by value through {path}")
}

/// A struct with a field of its own type reports one E10228 at its name.
#[test]
fn should_report_a_struct_that_holds_itself() {
    let source = program("struct A { a: A; }\n", "");
    let run = reject("self-cycle", Profile::Host, &source);
    let line = contains_itself("A", "'A.a'");
    assert_errors("self-cycle", &run, &[(&line, &site_of(&source, "A {", 0))]);
    assert_eq!(run.errors(), vec![line.as_str()]);
}

/// Two structs that hold each other report one E10228 at the one declared
/// first, with the path starting there.
#[test]
fn should_report_a_two_struct_cycle_at_the_first_declaration() {
    let ab = program("struct A { b: B; }\nstruct B { a: A; }\n", "");
    let run = reject("pair-ab", Profile::Host, &ab);
    let line = contains_itself("A", "'A.b', 'B.a'");
    assert_errors("pair-ab", &run, &[(&line, &site_of(&ab, "A {", 0))]);
    assert_eq!(run.errors(), vec![line.as_str()]);
    let ba = program("struct B { a: A; }\nstruct A { b: B; }\n", "");
    let run = reject("pair-ba", Profile::Host, &ba);
    let line = contains_itself("B", "'B.a', 'A.b'");
    assert_errors("pair-ba", &run, &[(&line, &site_of(&ba, "B {", 0))]);
    assert_eq!(run.errors(), vec![line.as_str()]);
}

/// A struct that holds a fixed array of itself reports one E10228.
#[test]
fn should_report_a_struct_that_holds_an_array_of_itself() {
    let source = program("struct A { xs: A[2]; }\n", "");
    let run = reject("array-cycle", Profile::Host, &source);
    let line = contains_itself("A", "'A.xs'");
    assert_errors("array-cycle", &run, &[(&line, &site_of(&source, "A {", 0))]);
    assert_eq!(run.errors(), vec![line.as_str()]);
}

/// By-value rings of 3, 33, and 40 structs that a function copies and takes
/// report one E10228 at `C0`, in time, without a crash.
#[test]
fn should_report_a_long_by_value_ring_once() {
    for k in [3usize, 33, 40] {
        let tag = format!("ring-{k}");
        let source = program(
            &format!("{}func f(v: C0): C0 {{ return v; }}\nfunc eat(take c: C0): void {{ }}\n", cycle(k)),
            "",
        );
        let run = reject(&tag, Profile::Host, &source);
        let errors = run.error_sites();
        assert_eq!(errors.len(), 1, "{tag}: expected one E10228; stderr tail:\n{}", tail(&run.stderr));
        assert!(
            errors[0].0.starts_with(&contains_itself("C0", "'C0.a', 'C1.a'")),
            "{tag}: {errors:?}"
        );
        assert!(errors[0].1.ends_with(&site_of(&source, "C0 {", 0)), "{tag}: {errors:?}");
    }
    let run = reject("ring-3-path", Profile::Host, &program(&cycle(3), ""));
    assert_eq!(run.errors(), vec![contains_itself("C0", "'C0.a', 'C1.a', 'C2.a'").as_str()]);
}

/// Guard: generic recursion whose argument grows reports one E10305, alone
/// and in the frozen golden, in time.
#[test]
fn should_keep_reporting_growing_generic_recursion_once() {
    let golden = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/tests/compile-fail/E10305_generic_struct_recursion.clo"),
    )
    .expect("the E10305 golden");
    let run = reject("golden-e10305", Profile::Host, &golden);
    assert_only_code("golden-e10305", &run, "E10305", 1);
    let run = reject("grow-alone", Profile::Host, &program("struct L<T> { v: T; next: L<L<T>>; }\n", ""));
    assert_only_code("grow-alone", &run, "E10305", 1);
}

/// `--explain E10228` prints the registry row.
#[test]
fn should_explain_a_struct_that_contains_itself() {
    let run = run_bounded(
        "explain-e10228",
        Path::new(env!("CARGO_BIN_EXE_clc")),
        &args(&["--explain", "E10228"]),
        &[],
        COMPILER_TIMEOUT,
    );
    assert_eq!(run.status.code(), Some(0), "explain-e10228: stderr:\n{}", run.stderr);
    let text = format!("{}{}", run.stdout, run.stderr);
    assert!(
        text.contains("error E10228: struct '{type}' contains itself by value through {path}"),
        "explain-e10228: the first line must be the registry template; saw:\n{text}"
    );
    assert!(
        text.contains("help: store the link behind a raw pointer or a Box<T>? field"),
        "explain-e10228: the help must be the registry's; saw:\n{text}"
    );
}

/// A struct held by value through the argument of a generic struct that
/// holds it reports one E10228 whose path names the generic hop.
#[test]
fn should_report_a_cycle_through_a_held_type_argument() {
    let source = program("struct W<T> { v: T; }\nstruct A { w: W<A>; }\n", "");
    let run = reject("argument-cycle", Profile::Host, &source);
    let line = contains_itself("A", "'A.w', 'W.v'");
    assert_errors("argument-cycle", &run, &[(&line, &site_of(&source, "A {", 0))]);
    assert_eq!(run.errors(), vec![line.as_str()]);
}

/// A cycle through a generic hop and another struct reports at the first
/// struct in source order, in both declaration orders.
#[test]
fn should_report_a_mixed_cycle_at_the_first_declaration() {
    let forward = program("struct W<T> { v: T; }\nstruct A { w: W<B>; }\nstruct B { a: A; }\n", "");
    let run = reject("mixed-forward", Profile::Host, &forward);
    let line = contains_itself("A", "'A.w', 'W.v', 'B.a'");
    assert_errors("mixed-forward", &run, &[(&line, &site_of(&forward, "A {", 0))]);
    assert_eq!(run.errors(), vec![line.as_str()]);
    let backward = program("struct B { a: A; }\nstruct W<T> { v: T; }\nstruct A { w: W<B>; }\n", "");
    let run = reject("mixed-backward", Profile::Host, &backward);
    let line = contains_itself("B", "'B.a', 'A.w', 'W.v'");
    assert_errors("mixed-backward", &run, &[(&line, &site_of(&backward, "B {", 0))]);
    assert_eq!(run.errors(), vec![line.as_str()]);
}

/// A user struct named `Box` that holds its argument by value is not the
/// built-in box, so holding `Box<S>` in `S` is a cycle.
#[test]
fn should_report_a_cycle_through_a_user_box() {
    let source = program("struct Box<T> { inner: T; }\nstruct S { b: Box<S>; }\n", "");
    let run = reject("user-box", Profile::Host, &source);
    let line = contains_itself("S", "'S.b', 'Box.inner'");
    assert_errors("user-box", &run, &[(&line, &site_of(&source, "S {", 0))]);
    assert_eq!(run.errors(), vec![line.as_str()]);
}

/// Cycles that come back to the same type through changing arguments
/// report one E10228 each.
#[test]
fn should_report_cycles_that_close_through_changing_arguments() {
    let mixed = program("struct W<V> { v: V; }\nstruct A<T> { b: B<W<T>>; }\nstruct B<U> { a: A<i32>; }\n", "");
    let run = reject("closing-generic", Profile::Host, &mixed);
    let errors = run.error_sites();
    assert_eq!(errors.len(), 1, "closing-generic: {errors:?}");
    assert!(errors[0].0.starts_with("error E10228: struct 'A' contains itself by value"), "closing-generic: {errors:?}");
    assert!(errors[0].1.ends_with(&site_of(&mixed, "A<T> {", 0)), "closing-generic: {errors:?}");
    let pq = program("struct P<T> { x: T; }\nstruct Q { p: P<Q>; }\n", "");
    let run = reject("closing-q", Profile::Host, &pq);
    let errors = run.error_sites();
    assert_eq!(errors.len(), 1, "closing-q: {errors:?}");
    assert!(errors[0].0.starts_with("error E10228: struct 'Q' contains itself by value"), "closing-q: {errors:?}");
    assert!(errors[0].1.ends_with(&site_of(&pq, "Q {", 0)), "closing-q: {errors:?}");
}

/// A generic chain that branches into two wrappers at every level is
/// accepted in time; measuring its deepest instance passes the instance
/// budget and reports one E10224; a 120-level wrapping chain that no one
/// uses is accepted in time.
#[test]
fn should_bound_branching_and_wrapping_generic_chains() {
    let run_ok = |tag: &str, source: &str| {
        let (_scratch, run, _) = compile(tag, Profile::Host, source);
        assert_accepted(tag, &run);
    };
    run_ok("xchain-24", &program(&xchain(24), ""));
    let source = program(&format!("{}const N: usize = sizeof(X24<i32>);\n", xchain(24)), "");
    let run = reject("xchain-24-sizeof", Profile::Host, &source);
    assert_errors(
        "xchain-24-sizeof",
        &run,
        &[("error E10224: expression is not constant", &site_of(&source, "sizeof(X24<i32>)", 0))],
    );
    let mut wrapping = "struct W<T> { v: T; }\nstruct S0<T> { v: T; }\n".to_owned();
    for k in 1..=120 {
        wrapping.push_str(&format!("struct S{k}<T> {{ f: S{}<W<T>>; }}\n", k - 1));
    }
    run_ok("wrapping-120", &program(&wrapping, ""));
}

/// A by-value cycle whose struct also has a constant extent reports the
/// cycle once and no extent error.
#[test]
fn should_report_a_cycle_without_an_extent_error() {
    let source = program("const N: usize = 4;\nstruct A { b: B; buf: u8[N]; }\nstruct B { a: A; }\n", "");
    let run = reject("cycle-extent", Profile::Host, &source);
    assert_only_code("cycle-extent", &run, "E10228", 1);
}

// ---------------------------------------------------------------------------
// Type-stage facts: overlays and the `Box` element rules.
// ---------------------------------------------------------------------------

/// The first line of `E10207` for the overlay `S0`.
const OVERLAY_S0: &str = "error E10207: overlay type 'S0' cannot be used by value";

/// The first line of `E10207` for the overlay `Ov2`.
const OVERLAY_OV2: &str = "error E10207: overlay type 'Ov2' cannot be used by value";

/// Two overlays and a generic struct that holds its argument before `Ov1`.
const Q_DECLS: &str = "struct Ov1 { r: volatile u16; }\nstruct Ov2 { r: volatile u16; }\nstruct Q<T> { x: T; y: Ov1; }\n";

/// A tree node with two `Box` children is accepted at once, and so is a
/// node whose function-pointer field takes and returns the node.
#[test]
fn should_accept_a_node_with_two_boxed_children() {
    let (_scratch, run, _c) = compile("tree2", Profile::Host, &program(&tree(2, "v: i32"), ""));
    assert_accepted("tree2", &run);
    let source = program("struct A { f: func(A): A; b: Box<A>?; v: i32; }\n", "");
    let (_scratch, run, _c) = compile("func-box", Profile::Host, &source);
    assert_accepted("func-box", &run);
}

/// A three-node tree of token owners, taken by a function, releases every
/// token exactly once, inside that function.
#[test]
fn should_release_every_token_of_a_boxed_tree_once() {
    let source = program(
        &format!(
            "import {{ boxNew }} from std.mem;\n{TOK_IMPORT}{}\
             func leaf(id: u32): T {{ return T {{ c0: null, c1: null, s: tok(id) }}; }}\n\
             func eat(take t: T): void {{ println(\"eat\"); }}\n",
            tree(2, "s: Tok")
        ),
        "    let root: T = T { c0: boxNew(leaf(1)), c1: boxNew(leaf(2)), s: tok(3) };\n    eat(root);\n    println(\"end\");\n",
    );
    let lines = run_with_tokens("tree2-tokens", &source);
    assert_released_once("tree2-tokens", &lines, 1..=3);
    let end = lines.iter().position(|line| line == "end").expect("tree2-tokens: `end` is printed");
    assert_eq!(
        lines[..end].iter().filter(|line| line.starts_with("drop ")).count(),
        3,
        "tree2-tokens: the tree is released before `end`; output tail: {:?}",
        last(&lines)
    );
}

/// A node with four `Box` children, taken by a function, is accepted.
#[test]
fn should_accept_a_node_with_four_boxed_children_taken_by_a_function() {
    let source = program(&format!("{}func f(take t: T): i32 {{ return 1; }}\n", tree(4, "v: i32")), "");
    let (_scratch, run, _c) = compile("tree4", Profile::Host, &source);
    assert_accepted("tree4", &run);
}

/// Polymorphic recursion through a `Box` is accepted at the declaration;
/// a use reports `E10305` once.
#[test]
fn should_accept_polymorphic_recursion_through_a_box_until_it_is_used() {
    let declaration = "struct L<T> { v: T; next: Box<L<L<T>>>?; }\n";
    let (_scratch, run, _c) = compile("poly-box", Profile::Host, &program(declaration, ""));
    assert_accepted("poly-box", &run);
    let used = program(&format!("{declaration}func f(take w: L<i32>): i32 {{ return 1; }}\n"), "");
    let run = reject("poly-box-use", Profile::Host, &used);
    assert_only_code("poly-box-use", &run, "E10305", 1);
}

/// Guard: polymorphic recursion through a `raw` pointer is accepted.
#[test]
fn should_accept_polymorphic_recursion_through_a_raw_pointer() {
    let source = program("struct L<T> { v: T; next: raw L<L<T>>; }\n", "");
    let (_scratch, run, _c) = compile("poly-raw", Profile::Host, &source);
    assert_accepted("poly-raw", &run);
}

/// Growing recursion by value reports `E10305` once, also when a function
/// takes an instance of it.
#[test]
fn should_report_growing_by_value_recursion_once_with_a_use() {
    let source = program("struct L<T> { v: T; next: L<L<T>>; }\nfunc f(take w: L<i32>): i32 { return 1; }\n", "");
    let run = reject("grow-use", Profile::Host, &source);
    assert_only_code("grow-use", &run, "E10305", 1);
}

/// An overlay nested at any depth is reported by value as a shallow one is:
/// once at a parameter, twice at a `Box` parameter (the type and the `Box`
/// rule), once at a local, each naming the overlay.
#[test]
fn should_report_a_deep_overlay_by_value_at_every_depth() {
    for n in [31, 40, 64] {
        let declarations = chain(n, "ctrl: volatile u16");
        let param = program(&format!("{declarations}func p(x: S{n}): i32 {{ return 1; }}\n"), "");
        let tag = format!("overlay-param-{n}");
        let run = reject(&tag, Profile::Host, &param);
        assert_errors(&tag, &run, &[(OVERLAY_S0, &site_of(&param, &format!("x: S{n}"), 0))]);
        let boxed = program(&format!("{declarations}func b(take x: Box<S{n}>): i32 {{ return 1; }}\n"), "");
        let tag = format!("overlay-box-{n}");
        let run = reject(&tag, Profile::Host, &boxed);
        assert_errors(
            &tag,
            &run,
            &[(OVERLAY_S0, &site_of(&boxed, "Box<S", 0)), (OVERLAY_S0, &site_of(&boxed, "x: Box", 0))],
        );
        let local = program(&declarations, &format!("    let w: S{n} = S{n} {{}};\n"));
        let tag = format!("overlay-local-{n}");
        let run = reject(&tag, Profile::Host, &local);
        assert_errors(&tag, &run, &[(OVERLAY_S0, &site_of(&local, &format!("w: S{n}"), 0))]);
    }
}

/// Guard: an overlay in a recursive boxed struct is reported at the field's
/// `Box`, the parameter's `Box`, and the parameter.
#[test]
fn should_report_an_overlay_in_a_recursive_boxed_struct_at_each_site() {
    let source = program(
        "struct S0 { ctrl: volatile u16; }\nstruct N { s: S0; next: Box<N>?; }\nfunc b(take x: Box<N>): i32 { return 1; }\n",
        "",
    );
    let run = reject("overlay-node", Profile::Host, &source);
    assert_errors(
        "overlay-node",
        &run,
        &[
            (OVERLAY_S0, &site_of(&source, "Box<N>?", 0)),
            (OVERLAY_S0, &site_of(&source, "Box<N>)", 0)),
            (OVERLAY_S0, &site_of(&source, "x: Box", 0)),
        ],
    );
}

/// Guard: a slice of overlays is an overlay by value.
#[test]
fn should_report_a_slice_of_overlays() {
    let source = program("struct Ov { r: volatile u16; }\nfunc f(x: Ov[]): i32 { return 0; }\n", "");
    let run = reject("overlay-slice", Profile::Host, &source);
    assert_errors(
        "overlay-slice",
        &run,
        &[("error E10207: overlay type 'Ov' cannot be used by value", &site_of(&source, "x: Ov[]", 0))],
    );
}

/// The overlay named is the first one reached in field order, through a
/// type argument before a declared field, at any depth.
#[test]
fn should_name_the_overlay_reached_first_through_a_type_argument() {
    let direct = program(&format!("{Q_DECLS}func p(q: Q<Ov2>): i32 {{ return 1; }}\n"), "");
    let run = reject("overlay-arg", Profile::Host, &direct);
    assert_errors("overlay-arg", &run, &[(OVERLAY_OV2, &site_of(&direct, "q: Q<Ov2>", 0))]);
    for n in [3, 40] {
        let mut declarations = format!("{Q_DECLS}struct S0<T> {{ q: Q<T>; }}\n");
        for i in 1..=n {
            declarations.push_str(&format!("struct S{i}<T> {{ a: S{}<T>; }}\n", i - 1));
        }
        let source = program(&format!("{declarations}func p(s: S{n}<Ov2>): i32 {{ return 1; }}\n"), "");
        let tag = format!("overlay-arg-{n}");
        let run = reject(&tag, Profile::Host, &source);
        assert_errors(&tag, &run, &[(OVERLAY_OV2, &site_of(&source, &format!("s: S{n}<Ov2>"), 0))]);
    }
}

/// A `Box` field that a type argument turns into a box of a view is
/// reported at the name of every instance that holds it, at any depth.
#[test]
fn should_report_a_view_box_born_from_a_type_argument_at_every_instance() {
    for n in [3, 40] {
        let mut declarations = "struct H0<T> { b: Box<T>?; }\n".to_owned();
        for i in 1..=n {
            declarations.push_str(&format!("struct H{i}<T> {{ a: H{}<T>; }}\n", i - 1));
        }
        let source = program(&format!("{declarations}func h(take x: H{n}<str>): i32 {{ return 1; }}\n"), "");
        let tag = format!("view-box-{n}");
        let run = reject(&tag, Profile::Host, &source);
        let mut seen: Vec<String> = run
            .error_sites()
            .into_iter()
            .map(|(line, location)| {
                assert!(
                    line.starts_with("error E10227: view-typed box element is not allowed"),
                    "{tag}: expected only E10227, saw `{line}`"
                );
                location[location.rfind("main.clo").expect("a main.clo location")..].to_owned()
            })
            .collect();
        let mut expected: Vec<String> = (0..=n).map(|i| site_after(&source, &format!("struct H{i}<T>"), 0, 7)).collect();
        seen.sort();
        expected.sort();
        assert_eq!(seen, expected, "{tag}: one E10227 at the name of each of H0..H{n}");
    }
}

// ---------------------------------------------------------------------------
// Ownership-stage facts: what a value can hold, and when its owner is released.
// ---------------------------------------------------------------------------

/// Guard: a three-node `Box` list of tokens, read through a `borrow`
/// parameter, prints the first id and then releases every token once.
#[test]
fn should_release_a_boxed_list_after_reading_it_through_a_borrow() {
    let source = program(
        &format!(
            "import {{ boxNew }} from std.mem;\n{TOK_IMPORT}struct Node {{ t: Tok; next: Box<Node>?; }}\n\
             func idOfFirst(borrow n: Node): u32 {{ return idOf(n.t); }}\n"
        ),
        "    let list: Node = Node { t: tok(1), next: boxNew(Node { t: tok(2), next: boxNew(Node { t: tok(3), next: null }) }) };\n    println($\"{idOfFirst(list)}\");\n",
    );
    let lines = run_with_tokens("boxed-list", &source);
    assert_released_once("boxed-list", &lines, 1..=3);
    let printed = lines.iter().position(|line| line == "1").expect("boxed-list: the id is printed");
    let first_drop = lines.iter().position(|line| line.starts_with("drop ")).expect("boxed-list: a drop");
    assert!(printed < first_drop, "boxed-list: the tokens are released after the print; output: {:?}", last(&lines));
}

/// The three temporaries of the owner tests over a chain whose leaf is
/// `leaf` (field text) built by `init` (the `S0` literal's fields): a
/// `borrow` call on a call result as a statement, a field read through a
/// call result, and a `take` call of a conditional's call result.
fn temporary_programs(n: usize, leaf: &str, init: &str) -> [(&'static str, String); 3] {
    let mut declarations = format!("{TOK_IMPORT}{}", chain(n, leaf));
    declarations.push_str(&format!("func mk0(id: u32): S0 {{ return S0 {{ {init} }}; }}\n"));
    for i in 1..=n {
        declarations.push_str(&format!("func mk{i}(id: u32): S{i} {{ return S{i} {{ a: mk{}(id) }}; }}\n", i - 1));
    }
    let path = ".a".repeat(n);
    [
        (
            "look",
            program(
                &format!("{declarations}func look(borrow x: S{n}): void {{ println(\"look\"); }}\n"),
                &format!("    look(mk{n}(1));\n    println(\"after\");\n"),
            ),
        ),
        (
            "field",
            program(&declarations, &format!("    let i: u32 = idOf(mk{n}(1){path}.t);\n    println($\"{{i}}\");\n    println(\"after\");\n")),
        ),
        (
            "take",
            program(
                &format!("{declarations}func eat(take x: S{n}): void {{ println(\"eat\"); }}\n"),
                &format!("    let c: bool = true;\n    eat(c ? mk{n}(1) : mk{n}(2));\n    println(\"after\");\n"),
            ),
        ),
    ]
}

/// Runs the temporary programs at a shallow and a deep `n` and asserts each
/// prints the same lines at both depths and releases its token once.
fn assert_temporaries_match(tag: &str, leaf: &str, init: &str, deep: usize) {
    let shallow = temporary_programs(3, leaf, init);
    let deeper = temporary_programs(deep, leaf, init);
    for ((name, at_three), (_, at_deep)) in shallow.iter().zip(&deeper) {
        let small = run_with_tokens(&format!("{tag}-{name}-3"), at_three);
        let large = run_with_tokens(&format!("{tag}-{name}-{deep}"), at_deep);
        assert_released_once(&format!("{tag}-{name}-{deep}"), &large, [1]);
        assert_eq!(small, large, "{tag}-{name}: the output at depth {deep} must equal the output at depth 3");
    }
}

/// An owner that can hold no view, pointer, or handle beyond its token is
/// released when its statement ends, at depth 40 as at depth 3.
#[test]
fn should_release_a_deep_temporary_owner_when_its_statement_ends() {
    assert_temporaries_match("owner-40", "t: Tok", "t: tok(id)", 40);
}

/// The same past the raw-pointer search's old depth of 8.
#[test]
fn should_release_a_temporary_owner_twelve_levels_deep_when_its_statement_ends() {
    assert_temporaries_match("owner-12", "t: Tok", "t: tok(id)", 12);
}

/// Guard: a leaf that holds a `raw` pointer beside its token keeps the
/// owner to the end of its scope at depth 40 as at depth 3.
#[test]
fn should_keep_a_temporary_owner_that_holds_a_raw_pointer() {
    assert_temporaries_match("raw-40", "p: raw u8; t: Tok", "p: raw u8(0), t: tok(id)", 40);
}

/// A `borrow` parameter of a branching generic chain reports `E10305` once.
#[test]
fn should_report_a_branching_chain_borrowed_by_a_function_once() {
    let source = program(&format!("{}func f(borrow x: X24<i32>): i32 {{ return 0; }}\n", xchain(24)), "");
    let run = reject("xchain-borrow", Profile::Host, &source);
    assert_only_code("xchain-borrow", &run, "E10305", 1);
}

/// A list node that holds itself through a `Box` holds no view or pointer,
/// so a temporary list lent to a `borrow` or a plain parameter is released
/// when its statement ends, each token once.
#[test]
fn should_release_a_boxed_list_temporary_when_its_statement_ends() {
    let source = program(
        &format!(
            "import {{ boxNew }} from std.mem;\n{TOK_IMPORT}struct Node {{ t: Tok; next: Box<Node>?; }}\n\
             func mkList(id: u32): Node {{ return Node {{ t: tok(id), next: boxNew(Node {{ t: tok(id + 1), next: null }}) }}; }}\n\
             func look(borrow n: Node): void {{ println(\"look\"); }}\n\
             func peek(n: Node): void {{ println(\"peek\"); }}\n"
        ),
        "    look(mkList(1));\n    println(\"after look\");\n    peek(mkList(3));\n    println(\"after peek\");\n",
    );
    let lines = run_with_tokens("list-temporary", &source);
    assert_released_once("list-temporary", &lines, 1..=4);
    let at = |text: &str| {
        lines
            .iter()
            .position(|line| line == text)
            .unwrap_or_else(|| panic!("list-temporary: `{text}` is missing; output: {lines:?}"))
    };
    assert!(at("drop 1") < at("after look") && at("drop 2") < at("after look"), "list-temporary: {lines:?}");
    assert!(at("drop 3") < at("after peek") && at("drop 4") < at("after peek"), "list-temporary: {lines:?}");
}

// ---------------------------------------------------------------------------
// Emitter facts: store order, aliasing, and drops of deep generic values.
// ---------------------------------------------------------------------------

/// `pass<T>` returns what it takes.
const PASS: &str = "func pass<T>(take x: T): T { return x; }\n";

/// A token wrapped `n` times, passed through `pass<T>` once, is released
/// exactly once, at any depth up to the deepest the instance bounds allow.
#[test]
fn should_pass_a_deeply_wrapped_token_through_a_generic_function() {
    for n in [20usize, 31, 33, 64, 95] {
        let tag = format!("pass-wrapped-{n}");
        let source = program(
            &format!("{TOK_IMPORT}{WRAPPER}{PASS}"),
            &format!("    let v = pass({});\n    println(\"end\");\n", wrapped_value(n, "tok(1)")),
        );
        let lines = run_with_tokens(&tag, &source);
        assert_released_once(&tag, &lines, [1]);
    }
}

/// A `String` wrapped 64 and 95 times through `pass<T>` is emitted within the
/// time limit.
#[test]
fn should_emit_a_deeply_wrapped_string_passed_to_a_generic_function() {
    for n in [64usize, 95] {
        let tag = format!("pass-string-{n}");
        let source = program(
            &format!("import {{ stringOf }} from std.text;\n{WRAPPER}{PASS}"),
            &format!("    let v = pass({});\n", wrapped_value(n, "stringOf(\"x\")")),
        );
        let (_scratch, run, _c) = compile(&tag, Profile::Host, &source);
        assert_accepted(&tag, &run);
    }
}

/// A new value that reads the old one through a lend is built before the old
/// value is released, at depth 40 as at depth 3.
#[test]
fn should_build_a_new_deep_value_before_releasing_the_old_one() {
    let run_at = |n: usize| {
        let ty = wrapped(n, "Tok");
        let source = program(
            &format!(
                "{TOK_IMPORT}{WRAPPER}func replace(x: {ty}): {ty} {{ println(\"new\"); return {}; }}\n",
                wrapped_value(n, "tok(2)")
            ),
            &format!("    let x: {ty} = {};\n    x = replace(x);\n    println(\"end\");\n", wrapped_value(n, "tok(1)")),
        );
        run_with_tokens(&format!("replace-{n}"), &source)
    };
    let shallow = run_at(3);
    let deep = run_at(40);
    assert_released_once("replace-40", &deep, [1, 2]);
    let new = deep.iter().position(|line| line == "new").expect("replace-40: `new` is printed");
    let old = deep.iter().position(|line| line == "drop 1").expect("replace-40: the old value is released");
    assert!(new < old, "replace-40: the new value is built first; output: {deep:?}");
    assert_eq!(shallow, deep, "the output at depth 40 must equal the output at depth 3");
}

/// Guard: a new value that reads the old one through a boxed cycle is built
/// before the old value is released.
#[test]
fn should_build_a_new_value_that_reads_the_old_one_through_a_boxed_cycle() {
    let source = program(
        &format!("{TOK_IMPORT}struct A {{ b: Box<B>?; t: Tok; }}\nstruct B {{ a: Box<A>?; }}\n"),
        "    let a: A = A { b: null, t: tok(1) };\n    a = A { b: null, t: tok(idOf(a.t) + 1) };\n    println($\"{idOf(a.t)}\");\n",
    );
    let lines = run_with_tokens("boxed-cycle-store", &source);
    assert_released_once("boxed-cycle-store", &lines, [1, 2]);
    assert!(lines.iter().any(|line| line == "2"), "boxed-cycle-store: the new value read the old one; {lines:?}");
}

/// One generic function instantiated with a deep token wrapper and a deep
/// integer wrapper releases the token once and nothing for the integers.
#[test]
fn should_keep_each_instance_of_a_generic_function_its_own_drops() {
    let source = program(
        &format!("{TOK_IMPORT}{WRAPPER}{PASS}"),
        &format!(
            "    let t: {} = pass({});\n    let i: {} = pass({});\n    println(\"end\");\n",
            wrapped(30, "Tok"),
            wrapped_value(30, "tok(1)"),
            wrapped(30, "i32"),
            wrapped_value(30, "7"),
        ),
    );
    let lines = run_with_tokens("two-instances", &source);
    assert_released_once("two-instances", &lines, [1]);
}

/// A copy of a 20-level diamond and its `sizeof` are emitted within the time
/// limit.
#[test]
fn should_emit_a_copy_of_a_twenty_level_diamond() {
    let path = ".a".repeat(20);
    let source = program(&diamond(20, "v: u8"), &format!("    let d: D20 = D20 {{}};\n    let e: D20 = d;\n    println($\"{{sizeof(D20)}} {{e{path}.v}}\");\n"));
    let (_scratch, run, _c) = compile("diamond-copy", Profile::Host, &source);
    assert_accepted("diamond-copy", &run);
}

/// A copy of a wide declaration (7 fields of the previous level, 8 levels) is
/// emitted within the time limit.
#[test]
fn should_emit_a_copy_of_a_wide_declaration() {
    let path = ".f0".repeat(8);
    let source = program(&wide(7, 8), &format!("    let v: V8 = V8 {{}};\n    let w: V8 = v;\n    println($\"{{w{path}.v}}\");\n"));
    let (_scratch, run, _c) = compile("wide-copy", Profile::Host, &source);
    assert_accepted("wide-copy", &run);
}

/// A ring of 5,000 structs linked by `Box` and `raw`, borrowed by a function
/// and held in a local, is emitted within the time limit.
#[test]
fn should_emit_a_long_boxed_ring() {
    let source = program(&format!("{}func f(borrow c: C0): i32 {{ return 1; }}\n", ring(5000)), "    let c: C0 = C0 {};\n    println($\"{f(c)}\");\n");
    let (_scratch, run, _c) = compile("ring-5000", Profile::Host, &source);
    assert_accepted("ring-5000", &run);
}

/// Module-level values of a 40-level chain and a 24-level diamond are
/// emitted within the time limit.
#[test]
fn should_emit_deep_module_level_values() {
    let source = program(
        &format!("{}{}let g: S40 = S40 {{}};\nlet d: D24 = D24 {{}};\n", chain(40, "v: u8"), diamond(24, "v: u8")),
        &format!("    println($\"{{g{}.v}} {{d{}.v}}\");\n", ".a".repeat(40), ".a".repeat(24)),
    );
    let (_scratch, run, _c) = compile("deep-globals", Profile::Host, &source);
    assert_accepted("deep-globals", &run);
}

/// A store through a `borrow` parameter whose new value reads another
/// parameter that may alias the target builds the new value before it
/// releases the old one, at depth 40 as at depth 4.
#[test]
fn should_build_a_new_value_before_releasing_an_old_one_it_may_alias_at_any_depth() {
    let run_at = |n: usize| {
        let ty = wrapped(n, "Tok");
        let path = ".v".repeat(n);
        let source = program(
            &format!(
                "{TOK_IMPORT}{WRAPPER}struct B<T> {{ s: T; n: i32; }}\n\
                 func fresh(c: {ty}): {ty} {{ println($\"read {{idOf(c{path})}}\"); return {}; }}\n\
                 func g(borrow b: B<{ty}>, c: {ty}): void {{ b.s = fresh(c); }}\n",
                wrapped_value(n, "tok(2)")
            ),
            &format!(
                "    let x: B<{ty}> = B<{ty}> {{ s: {}, n: 0 }};\n    g(x, x.s);\n    println(\"end\");\n",
                wrapped_value(n, "tok(1)")
            ),
        );
        run_with_tokens(&format!("alias-store-{n}"), &source)
    };
    let shallow = run_at(4);
    let deep = run_at(40);
    assert_released_once("alias-store-40", &deep, [1, 2]);
    let read = deep.iter().position(|line| line == "read 1").expect("alias-store-40: `read 1` is printed");
    let old = deep.iter().position(|line| line == "drop 1").expect("alias-store-40: the old value is released");
    assert!(read < old, "alias-store-40: the new value is built first; output: {deep:?}");
    assert_eq!(shallow, deep, "the output at depth 40 must equal the output at depth 4");
}

// ---------------------------------------------------------------------------
// Drop helpers and struct order: emitted drop code linear in the type graph,
// and struct definitions ordered in linear time.
// ---------------------------------------------------------------------------

/// A function that takes a value and releases it when it returns.
fn eater(ty: &str) -> String {
    format!("func eat(take x: {ty}): void {{ }}\n")
}

/// The emitted C of an accepted run, with its size checked against `limit`
/// bytes.
fn emitted_within(tag: &str, run: &Run, c_path: &Path, limit: usize) -> String {
    assert_accepted(tag, run);
    let emitted = std::fs::read_to_string(c_path).unwrap_or_else(|err| panic!("{tag}: cannot read the emitted C: {err}"));
    assert!(emitted.len() < limit, "{tag}: the emitted C is {} bytes, over the {limit}-byte bound", emitted.len());
    emitted
}

/// Compiles a host program that imports the token module and returns the
/// emitted C, under `limit` bytes.
fn emit_with_tokens(tag: &str, source: &str, limit: usize) -> String {
    let (_scratch, run, c_path) = compile_within(tag, Profile::Host, source, &[("tok.clo", TOK_MODULE)], COMPILER_TIMEOUT);
    emitted_within(tag, &run, &c_path, limit)
}

/// A 12-level diamond of tokens taken by a function releases each of its
/// 4,096 tokens once, and its drop code stays small.
#[test]
fn should_release_every_token_of_a_twelve_level_diamond_once() {
    let source = program(
        &format!("{TOK_IMPORT}{}{}{}", diamond(12, "t: Tok"), diamond_builders(12), eater("D12")),
        "    eat(mk12(1));\n    println(\"end\");\n",
    );
    emit_with_tokens("diamond-12", &source, 200 * 1024);
    let lines = run_with_tokens("diamond-12-run", &source);
    assert_released_once("diamond-12-run", &lines, 1..=4096);
    let end = lines.iter().position(|line| line == "end").expect("diamond-12: `end` is printed");
    assert!(
        lines[..end].iter().filter(|line| line.starts_with("drop ")).count() == 4096,
        "diamond-12: every token is released when `eat` returns, before `end`"
    );
}

/// A 20-level diamond of `String`s taken by a function is emitted within the
/// time limit, in under 1 MB of C.
#[test]
fn should_emit_the_drop_of_a_twenty_level_diamond_in_bounded_size() {
    let source = program(&format!("{}{}", diamond(20, "s: String"), eater("D20")), "");
    let (_scratch, run, c_path) = compile("diamond-20-drop", Profile::Host, &source);
    emitted_within("diamond-20-drop", &run, &c_path, 1024 * 1024);
}

/// A 22-level diamond of `String`s taken by a function is emitted within the
/// time limit.
#[test]
fn should_emit_the_drop_of_a_twenty_two_level_diamond() {
    let source = program(&format!("{}{}", diamond(22, "s: String"), eater("D22")), "");
    let (_scratch, run, _c) = compile("diamond-22-drop", Profile::Host, &source);
    assert_accepted("diamond-22-drop", &run);
}

/// The drop of a 4,000-level chain is emitted in under 2 MB of C with every
/// line under C99's 4,095 characters, and a 500-level chain of a token
/// releases it once.
#[test]
fn should_emit_the_drop_of_a_long_chain_in_short_lines() {
    let source = program(&format!("{}{}", chain(4000, "s: String"), eater("S4000")), "");
    let (_scratch, run, c_path) = compile("chain-4000-drop", Profile::Host, &source);
    let emitted = emitted_within("chain-4000-drop", &run, &c_path, 2 * 1024 * 1024);
    let longest = emitted.lines().map(str::len).max().unwrap_or(0);
    assert!(longest < 4095, "chain-4000-drop: the longest emitted line has {longest} characters");

    let source = program(
        &format!("{TOK_IMPORT}{}{}{}", chain(500, "t: Tok"), chain_builders(500, "t"), eater("S500")),
        "    eat(mk500(7));\n    println(\"end\");\n",
    );
    let lines = run_with_tokens("chain-500-run", &source);
    assert_released_once("chain-500-run", &lines, [7]);
}

/// Six levels of four-element arrays of tokens taken by a function release
/// each of the 4,096 tokens once, and their drop code stays small.
#[test]
fn should_release_every_token_of_nested_arrays_once() {
    let source = program(
        &format!("{TOK_IMPORT}{}{}{}", arrays(6), arrays_builders(6), eater("A6")),
        "    eat(mk6(1));\n    println(\"end\");\n",
    );
    emit_with_tokens("arrays-6", &source, 100 * 1024);
    let lines = run_with_tokens("arrays-6-run", &source);
    assert_released_once("arrays-6-run", &lines, 1..=4096);
}

/// A 5,000-level chain named against its dependency order is emitted within
/// the time limit with every struct defined after the one it holds; a
/// 500-level one builds with the strict host flags, which checks that order
/// in C. The strict build of a 5,000-level chain, under a CPU-time bound on
/// the C compiler, is pinned by `v141_bug_batch_spec_test.rs`.
#[test]
fn should_order_a_reverse_named_chain_in_linear_time() {
    let source = program(&format!("{}{}", rchain(5000, "s: String"), eater("N000000")), "");
    let (_scratch, run, c_path) = compile("rchain-5000", Profile::Host, &source);
    assert_accepted("rchain-5000", &run);
    let emitted = std::fs::read_to_string(&c_path).expect("rchain-5000: the emitted C");
    let defined = |i: usize| emitted.find(&format!("\nstruct ClN{i:06} {{")).unwrap_or_else(|| panic!("rchain-5000: N{i:06} is defined"));
    for i in [0usize, 1, 2499, 4999] {
        assert!(defined(i + 1) < defined(i), "rchain-5000: N{:06} is defined before N{i:06}, which holds it", i + 1);
    }

    let source = program(&format!("{}{}", rchain(500, "s: String"), eater("N000000")), "");
    let (scratch, run, c_path) = compile("rchain-500", Profile::Host, &source);
    assert_accepted("rchain-500", &run);
    let mut flags = STRICT_FLAGS.to_vec();
    flags.push("-c");
    build_c("rchain-500", &scratch, "cc", &flags, &[c_path], &[], "out.o");
}

/// A 5,000-level chain of a `String`, taken by a function and passed through
/// a generic function, is emitted within the time limit.
#[test]
fn should_emit_a_long_chain_through_a_generic_function() {
    let source = program(
        &format!("{}{}{PASS}func relay(take x: S5000): void {{ eat(pass(x)); }}\n", chain(5000, "s: String"), eater("S5000")),
        "",
    );
    let (_scratch, run, _c) = compile("chain-5000-pass", Profile::Host, &source);
    assert_accepted("chain-5000-pass", &run);
}

/// A 20,000-level scalar chain taken by a function is emitted.
#[test]
fn should_emit_a_twenty_thousand_level_scalar_chain() {
    let source = program(&format!("{}{}", chain(20000, "v: i32"), eater("S20000")), "");
    let (_scratch, run, _c) = compile_within("chain-20000", Profile::Host, &source, &[], LONG_CHAIN_TIMEOUT);
    assert_accepted("chain-20000", &run);
}

/// A struct that holds a growable array of itself is released through one
/// helper that calls itself for each element, and every token of a small
/// tree of it is released exactly once.
#[test]
fn should_release_a_tree_held_in_growable_arrays_once() {
    let source = program(
        &format!(
            "{TOK_IMPORT}import {{ Array, arrayNew, push }} from std.mem;\n\
             struct Node {{ kids: Array<Node>; t: Tok; }}\n\
             func node(id: u32): Node {{ return Node {{ kids: arrayNew<Node>(), t: tok(id) }}; }}\n"
        ),
        "    let root: Node = node(1);\n    let mid: Node = node(2);\n    push(mid.kids, node(3));\n    push(mid.kids, node(4));\n    push(root.kids, mid);\n    push(root.kids, node(5));\n    println(\"end\");\n",
    );
    let lines = run_with_tokens("array-tree", &source);
    assert_released_once("array-tree", &lines, 1..=5);
}

/// Builders of a 65-token array: `mkArr(base)` gives the tokens the ids
/// `base .. base + 64`.
fn token_array_builder() -> String {
    let items: Vec<String> = (0..65).map(|i| format!("tok(base + {i})")).collect();
    format!("func mkArr(base: u32): Tok[65] {{ return [{}]; }}\n", items.join(", "))
}

/// A fixed array of 65 tokens taken by a function, released when the
/// function returns or replaced by a reassignment, releases every token
/// exactly once: its drop runs through one helper, which a C array parameter
/// must reach as the pointer the parameter already is.
#[test]
fn should_release_a_large_fixed_array_parameter_once() {
    let source = program(
        &format!(
            "{TOK_IMPORT}{}func takeArr(take a: Tok[65]): void {{ println(\"take\"); }}\n\
             func reArr(take a: Tok[65]): void {{ a = mkArr(200); println(\"re\"); }}\n",
            token_array_builder()
        ),
        "    takeArr(mkArr(1));\n    reArr(mkArr(100));\n    println(\"end\");\n",
    );
    let lines = run_with_tokens("array-param", &source);
    assert_released_once("array-param", &lines, (1..=65).chain(100..=164).chain(200..=264));
}

/// A struct of 65 tokens built in one arm of a conditional is released
/// through its helper in the expression the arm is evaluated in, and only the
/// taken arm's tokens are created and released.
#[test]
fn should_release_a_large_struct_built_in_a_conditional_arm_once() {
    let fields: Vec<String> = (0..65).map(|i| format!("t{i}: Tok;")).collect();
    let values: Vec<String> = (0..65).map(|i| format!("t{i}: tok(base + {i})")).collect();
    let source = program(
        &format!(
            "{TOK_IMPORT}struct Big {{ {} }}\nfunc mkBig(base: u32): Big {{ return Big {{ {} }}; }}\n\
             func look(b: Big): bool {{ return idOf(b.t0) > 0; }}\n",
            fields.join(" "),
            values.join(", ")
        ),
        "    let flag: bool = len(\"x\") == 1;\n    let r: bool = flag ? look(mkBig(1000)) : look(mkBig(2000));\n    println($\"{r}\");\n",
    );
    let lines = run_with_tokens("big-arm", &source);
    assert!(lines.contains(&"true".to_owned()), "big-arm: {lines:?}");
    assert_released_once("big-arm", &lines, 1000..=1064);
}

/// A 65-token array returned from a local, passed through a generic
/// function, and held in a box releases every token exactly once: each drop
/// reaches the array helper as the pointer a C array parameter or result
/// already is.
#[test]
fn should_release_a_large_fixed_array_returned_or_passed_generically_once() {
    let source = program(
        &format!(
            "{TOK_IMPORT}import {{ boxNew }} from std.mem;\n{}{PASS}\
             func local(base: u32): Tok[65] {{ let a: Tok[65] = mkArr(base); return a; }}\n",
            token_array_builder()
        ),
        "    let a: Tok[65] = local(1);\n    let b: Tok[65] = pass(mkArr(100));\n    let c = boxNew<Tok[65]>(mkArr(200));\n    println(\"end\");\n",
    );
    let lines = run_with_tokens("array-return", &source);
    assert_released_once("array-return", &lines, (1..=65).chain(100..=164).chain(200..=264));
}
