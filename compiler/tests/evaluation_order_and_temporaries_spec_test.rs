//! Specification tests for evaluation order and temporaries.
//!
//! Clorraine evaluates every operand strictly left to right, and every
//! integer operator is defined: `+`, `-`, `*`, unary `-`, compound
//! assignment, and `++`/`--` wrap in two's complement at the limits of their
//! type. `x++` yields the old value and `++x` the new one, and the place is
//! updated exactly once. The emitted C must keep those promises on every
//! profile, including the host and vbcc builds, which compile without
//! `-fwrapv`, so the C itself must never overflow a signed type.
//!
//! Each case is one complete program with its own `main` that returns 0. The
//! program is written into a scratch folder at test time, compiled with `clc`,
//! and run; the observable is its standard output and exit status. Warnings
//! from the front end are allowed; an error diagnostic fails the case. A
//! compile-only case is the exception: it asserts that the front end rejects
//! the program with exactly one named error and writes no C.
//!
//! The evaluation-order cases link a small C probe stub on every leg. It lets
//! a program flush standard output, so the lines printed before a runtime
//! fault stay visible, and it backs a handle whose release prints a line. A
//! fault case checks the lines printed before the fault and then the fault
//! itself, the way each target reports one.
//!
//! Every case runs on every leg of the compile matrix:
//!
//! - the host debug line (`-O0 -g -Wall -Wextra -Werror`) and the host release
//!   line (the same flags with `-O2`);
//! - AddressSanitizer with leak detection when `RDC_ASAN` is set, and
//!   UndefinedBehaviorSanitizer with recovery disabled when `RDC_UBSAN` is
//!   set; any sanitizer report fails the case. Both sanitizer builds link with
//!   `-no-pie`, because the pinned container's sanitizer runtime is unstable
//!   for position-independent executables;
//! - `hosted-amiga` and `hosted-amiga-13` with m68k GCC (with `-fwrapv`, as
//!   the driver builds them), run under `vamos`;
//! - a build-only vbcc leg for the `hosted-amiga` unit, where only the exit
//!   status counts because the NDK headers carry vbcc warnings of their own.
//!
//! The m68k legs skip with a `skip:` note when `m68k-amigaos-gcc` or `vamos`
//! is absent, and the vbcc leg when `vc` is absent, so the host legs always
//! run. Under a sanitizer variable the suite also proves that the sanitizer
//! is active, so a silently unsanitized build cannot pass as clean.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long one host program may run before its leg fails as a hang.
const RUN_TIMEOUT: Duration = Duration::from_secs(30);

/// How many seconds `timeout` lets one `vamos` run take.
const VAMOS_TIMEOUT_SECS: &str = "120";

/// How many lines of a failing tool's output a failure message quotes.
const EXCERPT_LINES: usize = 40;

/// The variable that turns on the AddressSanitizer leg.
const ASAN_VARIABLE: &str = "RDC_ASAN";

/// The variable that turns on the UndefinedBehaviorSanitizer leg.
const UBSAN_VARIABLE: &str = "RDC_UBSAN";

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
            "clc-evalorder-{}-{tag}-{sequence}",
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
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Decodes tool output as text, dropping the carriage returns `vamos` writes.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\r', "")
}

/// The first lines of a tool's output, enough to explain a failure.
fn excerpt(output: &str) -> String {
    let lines: Vec<&str> = output.lines().collect();
    if lines.len() <= EXCERPT_LINES {
        return output.to_owned();
    }
    format!(
        "{}\n... ({} more lines)",
        lines[..EXCERPT_LINES].join("\n"),
        lines.len() - EXCERPT_LINES
    )
}

/// True when `tool` is an executable file on `PATH`.
fn tool_available(tool: &str) -> bool {
    match std::env::var_os("PATH") {
        Some(path) => std::env::split_paths(&path).any(|dir| dir.join(tool).is_file()),
        None => false,
    }
}

/// True when the named sanitizer variable is set for this test process.
fn sanitizer_enabled(variable: &str) -> bool {
    std::env::var_os(variable).is_some()
}

/// A target profile of the compile matrix.
#[derive(Clone, Copy, Debug)]
enum Profile {
    Host,
    HostedAmiga,
    HostedAmiga13,
}

impl Profile {
    /// The spelling `clc --profile` accepts.
    fn name(self) -> &'static str {
        match self {
            Profile::Host => "host",
            Profile::HostedAmiga => "hosted-amiga",
            Profile::HostedAmiga13 => "hosted-amiga-13",
        }
    }
}

/// One leg of the compile matrix a case is checked on.
#[derive(Clone, Copy, Debug)]
enum Leg {
    /// Host build, `-O0 -g` with the strict warnings as errors.
    HostDebug,
    /// Host build, the same strict flags with `-O2`.
    HostRelease,
    /// Host build with AddressSanitizer and leak detection.
    Asan,
    /// Host build with UndefinedBehaviorSanitizer, recovery disabled.
    Ubsan,
    /// `hosted-amiga` with m68k GCC and libnix 2.0, run under `vamos`.
    HostedAmiga,
    /// `hosted-amiga-13` with m68k GCC and libnix 1.3, run under `vamos`.
    HostedAmiga13,
    /// The `hosted-amiga` unit built with vbcc; build-only.
    Vbcc,
}

impl Leg {
    /// The name a failure message uses for this leg.
    fn name(self) -> &'static str {
        match self {
            Leg::HostDebug => "host",
            Leg::HostRelease => "host-release",
            Leg::Asan => "asan",
            Leg::Ubsan => "ubsan",
            Leg::HostedAmiga => "hosted-amiga",
            Leg::HostedAmiga13 => "hosted-amiga-13",
            Leg::Vbcc => "vbcc",
        }
    }
}

/// The C flags of a host leg, after `-std=c99`.
fn host_flags(leg: Leg) -> &'static [&'static str] {
    match leg {
        Leg::HostDebug => &["-O0", "-g", "-Wall", "-Wextra", "-Werror"],
        Leg::HostRelease => &["-O2", "-Wall", "-Wextra", "-Werror"],
        Leg::Asan => &["-O0", "-g", "-fsanitize=address", "-no-pie"],
        Leg::Ubsan => &[
            "-O0",
            "-g",
            "-fsanitize=undefined",
            "-fno-sanitize-recover=all",
            "-no-pie",
        ],
        _ => unreachable!("only host legs have host flags"),
    }
}

/// The files one case program is built from.
struct Build {
    /// The Clorraine sources, the entry file first. One `clc` call reads them
    /// all, so a case can split its program over several modules.
    sources: Vec<PathBuf>,
    /// Extra C files compiled and linked with the emitted C on every leg.
    c_files: Vec<PathBuf>,
}

/// What a case's run must show on every leg that runs the program.
#[derive(Clone, Copy, Debug)]
enum Expect<'a> {
    /// Exactly this standard output, then exit status 0.
    Output(&'a str),
    /// Exactly `stdout` first, then the runtime fault `code`, reported the way
    /// the target reports a fault: on the host the first standard-error line
    /// starts `error <code>: ` and the program ends abnormally; on the Amiga
    /// legs the line `error <code>: ...` follows on standard output and the
    /// exit status is 20.
    Fault { stdout: &'a str, code: &'a str },
}

/// Emits the program made of `sources` for `profile` into `c_path`.
///
/// The front end must accept the program (exit status 0). Warnings are
/// allowed, so only a non-zero exit fails here, before any C compiler runs.
fn emit(leg: &str, profile: Profile, sources: &[PathBuf], c_path: &Path) -> Result<(), String> {
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile.name(), "-o"])
        .arg(c_path)
        .args(sources)
        .output()
        .expect("failed to spawn the compiler binary");
    if output.status.code() == Some(0) {
        Ok(())
    } else {
        Err(format!(
            "{leg}: the front end rejected the program for {}; stderr:\n{}",
            profile.name(),
            excerpt(&text(&output.stderr))
        ))
    }
}

/// Checks one finished run: exactly the expected stdout and exit status 0.
fn check_run(leg: &str, code: Option<i32>, stdout: &str, stderr: &str, expected: &str) -> Result<(), String> {
    if stdout != expected {
        return Err(format!(
            "{leg}: wrong output: expected {expected:?}, got {stdout:?}; exit {code:?}; stderr:\n{}",
            excerpt(stderr)
        ));
    }
    if code != Some(0) {
        return Err(format!(
            "{leg}: expected exit status 0, got {code:?}; stderr:\n{}",
            excerpt(stderr)
        ));
    }
    Ok(())
}

/// Checks one host run that must end in a runtime fault.
///
/// The host runtime writes the fault to standard error and aborts without
/// flushing standard output, so the expected lines are the ones the program
/// flushed before the fault. The run must write exactly those lines, its
/// first standard-error line must start `error <code>: `, and it must end
/// abnormally (a non-zero status or a signal).
fn check_host_fault(leg: &str, run: &Output, expected_stdout: &str, code: &str) -> Result<(), String> {
    let stdout = text(&run.stdout);
    let stderr = text(&run.stderr);
    if stdout != expected_stdout {
        return Err(format!(
            "{leg}: wrong output before the fault: expected {expected_stdout:?}, got {stdout:?}; exit {:?}; stderr:\n{}",
            run.status.code(),
            excerpt(&stderr)
        ));
    }
    let prefix = format!("error {code}: ");
    let first = stderr.lines().next().unwrap_or_default();
    if !first.starts_with(&prefix) {
        return Err(format!(
            "{leg}: expected the first stderr line to start {prefix:?}, got {first:?}; exit {:?}; stderr:\n{}",
            run.status.code(),
            excerpt(&stderr)
        ));
    }
    if run.status.success() {
        return Err(format!("{leg}: the fault {code} must end the run abnormally, but it exited 0"));
    }
    Ok(())
}

/// Checks one Amiga run that must end in a runtime fault.
///
/// The hosted-amiga runtime writes the fault line to standard output, flushes
/// it, and exits with status 20. The run must write exactly the expected
/// lines, then exactly one more line that starts `error <code>: `.
fn check_amiga_fault(leg: &str, run: &Output, expected_stdout: &str, code: &str) -> Result<(), String> {
    let stdout = text(&run.stdout);
    let stderr = text(&run.stderr);
    let prefix = format!("error {code}: ");
    let fault_line_follows = stdout.strip_prefix(expected_stdout).is_some_and(|rest| {
        rest.starts_with(&prefix) && rest.ends_with('\n') && rest.lines().count() == 1
    });
    if !fault_line_follows {
        return Err(format!(
            "{leg}: expected {expected_stdout:?} and then one line starting {prefix:?}, got {stdout:?}; exit {:?}; stderr:\n{}",
            run.status.code(),
            excerpt(&stderr)
        ));
    }
    if run.status.code() != Some(20) {
        return Err(format!(
            "{leg}: expected exit status 20 after the fault {code}, got {:?}; stderr:\n{}",
            run.status.code(),
            excerpt(&stderr)
        ));
    }
    Ok(())
}

/// Runs a built host program in `dir` and stops it if it outlives the limit.
fn run_bounded(leg: &str, program: &Path, dir: &Path) -> Result<Output, String> {
    let mut child = Command::new(program)
        .current_dir(dir)
        .env("ASAN_OPTIONS", "detect_leaks=1")
        .env("UBSAN_OPTIONS", "print_stacktrace=1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("{leg}: cannot run the program: {err}"))?;
    let deadline = Instant::now() + RUN_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{leg}: the program did not finish within {RUN_TIMEOUT:?}"));
            }
            Err(err) => return Err(format!("{leg}: cannot wait for the program: {err}")),
        }
    }
    child
        .wait_with_output()
        .map_err(|err| format!("{leg}: cannot collect the program output: {err}"))
}

/// A host leg: emit for the host profile, build with the leg's flags, run,
/// and check the run against `expect`. A sanitizer leg also fails on any
/// sanitizer report, even when the output and exit status look right; a
/// fault case's abort is expected, but a sanitizer report is not.
fn host_leg(scratch: &ScratchDir, leg: Leg, build: &Build, expect: Expect<'_>) -> Result<(), String> {
    let name = leg.name();
    let c_path = scratch.path().join(format!("{name}.c"));
    emit(name, Profile::Host, &build.sources, &c_path)?;
    let program = scratch.path().join(format!("{name}-program"));
    let built = Command::new("cc")
        .arg("-std=c99")
        .args(host_flags(leg))
        .arg("-o")
        .arg(&program)
        .arg(&c_path)
        .args(&build.c_files)
        .output()
        .expect("failed to spawn the host C compiler");
    if !built.status.success() {
        return Err(format!(
            "{name}: the C compiler rejected the emitted C:\n{}",
            excerpt(&text(&built.stderr))
        ));
    }
    let run = run_bounded(name, &program, scratch.path())?;
    let stderr = text(&run.stderr);
    if matches!(leg, Leg::Asan | Leg::Ubsan)
        && (stderr.contains("runtime error:")
            || stderr.contains("AddressSanitizer")
            || stderr.contains("LeakSanitizer"))
    {
        return Err(format!("{name}: the sanitizer reported:\n{}", excerpt(&stderr)));
    }
    match expect {
        Expect::Output(expected) => check_run(name, run.status.code(), &text(&run.stdout), &stderr, expected),
        Expect::Fault { stdout, code } => check_host_fault(name, &run, stdout, code),
    }
}

/// An m68k leg: emit for `profile`, build with m68k GCC on the debug line and
/// the given libnix runtime, run under a bounded `vamos` in the scratch
/// folder, and check the run against `expect`.
fn m68k_leg(scratch: &ScratchDir, leg: Leg, profile: Profile, crt: &str, build: &Build, expect: Expect<'_>) -> Result<(), String> {
    let name = leg.name();
    let c_path = scratch.path().join(format!("{name}.c"));
    emit(name, profile, &build.sources, &c_path)?;
    let binary = scratch.path().join(format!("{name}-program"));
    let built = Command::new("m68k-amigaos-gcc")
        .arg("-std=c99")
        .arg(format!("-mcrt={crt}"))
        .args(["-m68000", "-fwrapv", "-O0", "-g", "-Wall", "-Wextra", "-Werror"])
        .arg("-o")
        .arg(&binary)
        .arg(&c_path)
        .args(&build.c_files)
        .args(["-lamiga", "-lm"])
        .output()
        .expect("failed to spawn m68k-amigaos-gcc");
    if !built.status.success() {
        return Err(format!(
            "{name}: m68k-amigaos-gcc rejected the emitted C:\n{}",
            excerpt(&text(&built.stderr))
        ));
    }
    let run = Command::new("timeout")
        .arg(VAMOS_TIMEOUT_SECS)
        .arg("vamos")
        .arg(&binary)
        .current_dir(scratch.path())
        .stdin(Stdio::null())
        .output()
        .expect("failed to spawn vamos");
    match expect {
        Expect::Output(expected) => check_run(name, run.status.code(), &text(&run.stdout), &text(&run.stderr), expected),
        Expect::Fault { stdout, code } => check_amiga_fault(name, &run, stdout, code),
    }
}

/// The SDK image's configuration for `+aos68k`, the compile matrix's vbcc
/// line, given by its path: named this way it is always read, while `vc`'s own
/// lookup for the bare name (with `VBCC` unset) misses it at random with
/// `No config file!`.
const VBCC_CONFIG: &str = "/opt/amiga/bin/aos68k";

/// The vbcc leg: emit for `hosted-amiga` and build it, with any extra C
/// files, with vbcc. Only the exit status counts, because the NDK headers
/// carry vbcc warnings of their own. The image's configuration is named when
/// it exists.
fn vbcc_leg(scratch: &ScratchDir, build: &Build) -> Result<(), String> {
    let c_path = scratch.path().join("vbcc.c");
    emit("vbcc", Profile::HostedAmiga, &build.sources, &c_path)?;
    let binary = scratch.path().join("vbcc-program");
    let config = if Path::new(VBCC_CONFIG).is_file() {
        format!("+{VBCC_CONFIG}")
    } else {
        "+aos68k".to_owned()
    };
    let attempt = || {
        Command::new("vc")
            .arg(&config)
            .args([
                "-c99",
                "-O2",
                "-cpu=68000",
                "-I/opt/amiga/m68k-amigaos/ndk-include",
                "-o",
            ])
            .arg(&binary)
            .arg(&c_path)
            .args(&build.c_files)
            .args(["-lamiga", "-lmieee"])
            .current_dir(scratch.path())
            .stdin(Stdio::null())
            .output()
            .expect("failed to spawn vc")
    };
    let combined = |output: &Output| format!("{}{}", text(&output.stdout), text(&output.stderr));
    let built = attempt();
    if built.status.success() {
        Ok(())
    } else {
        Err(format!(
            "vbcc: vc rejected the emitted hosted-amiga C:\n{}",
            excerpt(&combined(&built))
        ))
    }
}

/// The legs a case runs on in this test process.
///
/// The host lines always run. A sanitizer leg joins when its variable is set;
/// the m68k and vbcc legs join when their tools are on `PATH`, and print a
/// `skip:` note otherwise.
fn active_legs(tag: &str) -> Vec<Leg> {
    let mut legs = vec![Leg::HostDebug, Leg::HostRelease];
    if sanitizer_enabled(ASAN_VARIABLE) {
        legs.push(Leg::Asan);
    }
    if sanitizer_enabled(UBSAN_VARIABLE) {
        legs.push(Leg::Ubsan);
    }
    if tool_available("m68k-amigaos-gcc") && tool_available("vamos") {
        legs.extend([Leg::HostedAmiga, Leg::HostedAmiga13]);
    } else {
        eprintln!("skip: {tag}: m68k-amigaos-gcc or vamos is absent; the m68k legs did not run");
    }
    if tool_available("vc") {
        legs.push(Leg::Vbcc);
    } else {
        eprintln!("skip: {tag}: vc is absent; the vbcc leg did not run");
    }
    legs
}

/// Writes `contents` to `name` inside the scratch folder and returns its path.
fn write_scratch_file(tag: &str, scratch: &ScratchDir, name: &str, contents: &str) -> PathBuf {
    let path = scratch.path().join(name);
    std::fs::write(&path, contents)
        .unwrap_or_else(|err| panic!("{tag}: cannot write {name}: {err}"));
    path
}

/// Runs `program` on every active leg and fails with every failing leg.
///
/// `expected` is the program's whole standard output. Every leg runs even
/// after an earlier one fails, so the message names every leg the case
/// breaks on.
fn assert_program(tag: &str, program: &str, expected: &str) {
    let scratch = ScratchDir::new(tag);
    let source = write_scratch_file(tag, &scratch, "main.clo", program);
    let build = Build { sources: vec![source], c_files: Vec::new() };
    assert_build(tag, &scratch, &build, Expect::Output(expected));
}

/// Runs `build` on every active leg, checks each run against `expect`, and
/// fails with every failing leg. Every leg runs even after an earlier one
/// fails, so the message names every leg the case breaks on.
fn assert_build(tag: &str, scratch: &ScratchDir, build: &Build, expect: Expect<'_>) {
    assert_build_on_legs(tag, scratch, build, expect, &active_legs(tag));
}

/// Runs `build` on the given legs, checks each run against `expect`, and
/// fails with every failing leg. A case that runs on only part of the matrix
/// passes the active legs it keeps; every listed leg runs even after an
/// earlier one fails.
fn assert_build_on_legs(tag: &str, scratch: &ScratchDir, build: &Build, expect: Expect<'_>, legs: &[Leg]) {
    let failures: Vec<String> = legs
        .iter()
        .filter_map(|&leg| {
            let outcome = match leg {
                Leg::HostDebug | Leg::HostRelease | Leg::Asan | Leg::Ubsan => {
                    host_leg(scratch, leg, build, expect)
                }
                Leg::HostedAmiga => {
                    m68k_leg(scratch, leg, Profile::HostedAmiga, "nix20", build, expect)
                }
                Leg::HostedAmiga13 => {
                    m68k_leg(scratch, leg, Profile::HostedAmiga13, "nix13", build, expect)
                }
                Leg::Vbcc => vbcc_leg(scratch, build),
            };
            outcome.err()
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{tag}: {} of {} legs failed:\n\n{}",
        failures.len(),
        legs.len(),
        failures.join("\n\n")
    );
}

/// Builds and runs one C program with the given sanitizer flags and returns
/// its standard error.
fn sanitizer_probe(tag: &str, source: &str, flags: &[&str]) -> String {
    let scratch = ScratchDir::new(tag);
    let c_path = scratch.path().join("probe.c");
    std::fs::write(&c_path, source).expect("write the sanitizer probe");
    let program = scratch.path().join("probe");
    let built = Command::new("cc")
        .arg("-std=c99")
        .args(flags)
        .arg("-o")
        .arg(&program)
        .arg(&c_path)
        .output()
        .expect("failed to spawn the host C compiler");
    assert!(
        built.status.success(),
        "{tag}: the sanitizer probe did not build; stderr:\n{}",
        text(&built.stderr)
    );
    let run = run_bounded(tag, &program, scratch.path()).unwrap_or_else(|err| panic!("{err}"));
    text(&run.stderr)
}

// ---------------------------------------------------------------------------
// Sanitizer activation
// ---------------------------------------------------------------------------

/// Under `RDC_UBSAN`, a C signed overflow built with this suite's UBSan flags
/// must report; under `RDC_ASAN`, a heap use-after-free built with this
/// suite's ASan flags must report. Without either variable there is nothing
/// to prove, and the test passes.
#[test]
fn should_report_through_each_active_sanitizer_when_its_variable_is_set() {
    if sanitizer_enabled(UBSAN_VARIABLE) {
        let stderr = sanitizer_probe(
            "ubsan-activation",
            "#include <limits.h>\nint main(void) { volatile int value = INT_MAX; value = value + 1; return value == 0; }\n",
            host_flags(Leg::Ubsan),
        );
        assert!(
            stderr.contains("runtime error:"),
            "the UBSan leg is not active: a signed overflow did not report; stderr:\n{stderr}"
        );
    }
    if sanitizer_enabled(ASAN_VARIABLE) {
        let stderr = sanitizer_probe(
            "asan-activation",
            "#include <stdlib.h>\nint main(void) { int *p = malloc(sizeof *p); *p = 1; free(p); return *(volatile int *)p; }\n",
            host_flags(Leg::Asan),
        );
        assert!(
            stderr.contains("heap-use-after-free"),
            "the ASan leg is not active: a use-after-free did not report; stderr:\n{stderr}"
        );
    }
}

// ---------------------------------------------------------------------------
// Increments and decrements used as values
// ---------------------------------------------------------------------------

/// Every integer form that can pass the limit wraps instead of overflowing:
/// a statement `++` and `--`, a prefix `++` whose value is returned, `+= 1`,
/// `*= 2`, and unary minus, each at the `i32` limit.
#[test]
fn should_wrap_every_integer_update_form_at_the_i32_limit() {
    assert_program(
        "wrap-forms",
        r#"module Probe.Main;

import { println } from std.io;

func incr(x: i32): i32 {
    let y: i32 = x;
    y++;
    return y;
}

func decr(x: i32): i32 {
    let y: i32 = x;
    y--;
    return y;
}

func pre(x: i32): i32 {
    let y: i32 = x;
    return ++y;
}

func addAssign(x: i32): i32 {
    let y: i32 = x;
    y += 1;
    return y;
}

func mulAssign(x: i32): i32 {
    let y: i32 = x;
    y *= 2;
    return y;
}

func negate(x: i32): i32 {
    return -x;
}

func main(): i32 {
    let m: i32 = -2147483647 - 1;
    println($"{incr(2147483647)} {decr(m)} {pre(2147483647)} {addAssign(2147483647)} {mulAssign(1073741824)} {negate(m)}");
    return 0;
}
"#,
        "-2147483648 2147483647 -2147483648 -2147483648 -2147483648 -2147483648\n",
    );
}

/// A postfix update yields the old value and a prefix update the new one,
/// and both wrap at the `i32` limits.
#[test]
fn should_yield_the_old_or_new_value_and_wrap_when_an_i32_update_is_read() {
    assert_program(
        "value-update-i32",
        r#"module Probe.Main;

import { println } from std.io;

func main(): i32 {
    let y: i32 = 2147483647;
    let a: i32 = y++;
    println($"{a} {y}");
    let z: i32 = -2147483647 - 1;
    let b: i32 = z--;
    println($"{b} {z}");
    let w: i32 = 2147483647;
    println($"{++w}");
    let v: i32 = -2147483647 - 1;
    println($"{--v}");
    return 0;
}
"#,
        "2147483647 -2147483648\n-2147483648 2147483647\n-2147483648\n2147483647\n",
    );
}

/// The narrow signed and unsigned types wrap at their own width when an
/// update's value is read.
#[test]
fn should_wrap_at_the_declared_width_when_a_narrow_update_is_read() {
    assert_program(
        "value-update-narrow",
        r#"module Probe.Main;

import { println } from std.io;

func main(): i32 {
    let b: i8 = 127;
    let c: i8 = ++b;
    println($"{b} {c}");
    let s: i16 = -32768;
    let t: i16 = s--;
    println($"{s} {t}");
    let u: u8 = 255;
    let x: u8 = u++;
    println($"{u} {x}");
    let h: u16 = 0;
    let k: u16 = --h;
    println($"{h} {k}");
    return 0;
}
"#,
        "-128 -128\n32767 -32768\n0 255\n65535 65535\n",
    );
}

/// An update inside an index or a call argument happens at its own position:
/// the index reads the old value, and a later argument sees the new one.
#[test]
fn should_update_at_its_own_position_when_an_update_is_an_index_or_an_argument() {
    assert_program(
        "update-position",
        r#"module Probe.Main;

import { println } from std.io;

func pair(a: i32, b: i32): void {
    println($"{a} {b}");
}

func main(): i32 {
    let i: i32 = 0;
    let xs: i32[4] = [10, 20, 30, 40];
    let v: i32 = xs[i++];
    println($"{v} {i}");
    let w: i32 = ++i;
    println($"{w} {i}");
    pair(i++, i);
    return 0;
}
"#,
        "10 1\n2 2\n2 3\n",
    );
}

/// An update through a dereference of a call result calls the function once,
/// yields the old value, and wraps the pointee.
#[test]
fn should_evaluate_the_pointer_once_and_wrap_when_an_update_through_a_dereference_is_read() {
    assert_program(
        "value-update-deref",
        r#"module Probe.Main;

import { println } from std.io;

let calls: i32 = 0;

func pick(r: raw i32): raw i32 {
    calls = calls + 1;
    return r;
}

func main(): i32 {
    let cell: i32 = 2147483647;
    let q: raw i32 = unsafe &cell;
    let z: i32 = unsafe (*pick(q))++;
    println($"{z} {calls} {cell}");
    return 0;
}
"#,
        "2147483647 1 -2147483648\n",
    );
}

/// An update statement through a dereference updates the pointee, evaluates
/// the pointer expression exactly once, and wraps at the limit.
#[test]
fn should_update_the_pointee_once_when_an_update_statement_goes_through_a_dereference() {
    assert_program(
        "statement-update-deref",
        r#"module Probe.Main;

import { println } from std.io;

let calls: i32 = 0;

func pick(r: raw i32): raw i32 {
    calls = calls + 1;
    return r;
}

func main(): i32 {
    let cell: i32 = 2147483647;
    let q: raw i32 = unsafe &cell;
    cell = 0;
    unsafe { (*q)++; }
    unsafe { (*q)++; }
    unsafe { (*q)--; }
    println($"{cell}");
    calls = 0;
    unsafe { (*pick(q))++; }
    println($"{calls} {cell}");
    cell = -2147483647 - 1;
    unsafe { (*q)--; }
    println($"{cell}");
    return 0;
}
"#,
        "1\n1 2\n2147483647\n",
    );
}

/// The right operand of `&&` runs only when the left one holds, so its update
/// happens only then, and it wraps at the limit.
#[test]
fn should_update_only_when_evaluated_when_an_update_is_a_short_circuit_operand() {
    assert_program(
        "short-circuit-update",
        r#"module Probe.Main;

import { println } from std.io;

func main(): i32 {
    let i: i32 = 2147483647;
    let c: bool = false;
    let r: bool = c && i++ > 0;
    println($"{r} {i}");
    c = true;
    r = c && i++ > 0;
    println($"{r} {i}");
    return 0;
}
"#,
        "false 2147483647\ntrue -2147483648\n",
    );
}

/// Arguments run left to right, and a postfix update stores its new value at
/// its own position: a later argument that reads the global sees the update,
/// and an earlier one does not.
#[test]
fn should_store_the_update_at_its_position_when_a_later_argument_reads_the_global() {
    assert_program(
        "update-before-read",
        r#"module Probe.Main;

import { println } from std.io;

let gi: i32 = 0;

func readG(): i32 {
    return gi * 10;
}

func three(a: i32, b: i32, c: i32): i32 {
    return a * 100 + b * 10 + c;
}

func main(): i32 {
    gi = 1;
    println($"{three(gi++, readG(), 0)}");
    gi = 1;
    println($"{three(readG(), gi++, 0)}");
    return 0;
}
"#,
        "300\n1010\n",
    );
}

// ---------------------------------------------------------------------------
// Probe fixtures
// ---------------------------------------------------------------------------

/// The C probe stub linked into every evaluation-order program, on every leg.
///
/// Its names are not C library names, so no toolchain header declares them
/// and the program's `ffi` declarations are their only prototypes.
/// `probe_tok_alloc` returns a one-byte heap block holding `id`,
/// `probe_tok_free` releases it, and `probe_flush` flushes standard output.
/// The flush keeps the lines printed before a runtime fault visible on the
/// host, where the fault aborts without flushing standard output.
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

/// The `Probe.Tok` module: a move-only handle over the probe stub.
///
/// It has the interface of the assessment's Tok probe. `tok(id)` creates a
/// handle whose one-byte block holds `id`, `idOf` reads the id without
/// consuming the handle, and the deleter `dropTok` prints `drop <id>` before
/// it releases the block. Every release is therefore visible in the output,
/// and a missing or repeated release shows up under AddressSanitizer.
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

/// The `ffi` declaration of the stub's flush, written into every program that
/// calls `say` or `sayArr`.
const FLUSH_FFI: &str = "ffi probeio {\n    func probe_flush(): void;\n}\n";

/// The `poke` helper: writes 10 through the pointer and returns 0, so a
/// later argument can change a value an earlier argument reads.
const POKE_DECLARATION: &str = r#"
func poke(p: raw i32): i32 {
    unsafe { *p = 10; }
    return 0;
}
"#;

/// A sequence helper a case program can include.
///
/// A program includes only the helpers it calls, because every function is
/// emitted and the strict C builds reject an unused one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Helper {
    /// The module-level `counter` on its own, for a program that reads it
    /// without calling `next`.
    Counter,
    /// `next()`: increments `counter` and returns the new value, so each
    /// call shows when it ran. It brings `counter` with it.
    Next,
    /// `pair(a, b)`: prints `a b`.
    Pair,
    /// `three(a, b, c)`: returns `a * 100 + b * 10 + c`, so the digits of
    /// the result show the three argument values in order.
    Three,
    /// `one(a)`: returns `a`.
    One,
    /// `say(n)`: prints `say n`, flushes standard output, and returns `n`.
    Say,
    /// `view(s)`: returns a `str` view of the `String` it is lent.
    View,
    /// `two(a, b)`: prints `two a b` and returns `a + b`.
    Two,
    /// `sayArr(n)`: prints `arr n`, flushes standard output, and returns
    /// `[n, n]`.
    SayArr,
    /// `pick2(a, b)`: returns `a + b[0]`.
    Pick2,
}

impl Helper {
    /// The helper's declaration as Clorraine source.
    fn source(self) -> &'static str {
        match self {
            Helper::Counter => "let counter: i32 = 0;\n",
            Helper::Next => "func next(): i32 {\n    counter = counter + 1;\n    return counter;\n}\n",
            Helper::Pair => r#"func pair(a: i32, b: i32): void {
    println($"{a} {b}");
}
"#,
            Helper::Three => "func three(a: i32, b: i32, c: i32): i32 {\n    return a * 100 + b * 10 + c;\n}\n",
            Helper::One => "func one(a: i32): i32 {\n    return a;\n}\n",
            Helper::Say => r#"func say(n: i32): i32 {
    println($"say {n}");
    probe_flush();
    return n;
}
"#,
            Helper::View => "func view(s: String): str {\n    return s;\n}\n",
            Helper::Two => r#"func two(a: i32, b: i32): i32 {
    println($"two {a} {b}");
    return a + b;
}
"#,
            Helper::SayArr => r#"func sayArr(n: i32): i32[2] {
    println($"arr {n}");
    probe_flush();
    return [n, n];
}
"#,
            Helper::Pick2 => "func pick2(a: i32, b: i32[2]): i32 {\n    return a + b[0];\n}\n",
        }
    }

    /// True when the helper calls the stub's `probe_flush`.
    fn flushes(self) -> bool {
        matches!(self, Helper::Say | Helper::SayArr)
    }
}

/// Builds a `Probe.Main` program from sequence helpers, extra declarations,
/// and the body of `main`.
///
/// The program imports `println`, declares the stub's flush when a helper
/// needs it, and declares `counter` when `Counter` or `Next` is listed. The
/// declarations may hold further imports, because imports are ordinary
/// top-level items. `main` runs `body` and then returns 0. One leading
/// newline of `declarations` and `body` is ignored, so a case can start its
/// raw string on a new line.
fn sequence_program(helpers: &[Helper], declarations: &str, body: &str) -> String {
    let mut program = String::from("module Probe.Main;\n\nimport { println } from std.io;\n");
    if helpers.iter().any(|helper| helper.flushes()) {
        program.push('\n');
        program.push_str(FLUSH_FFI);
    }
    if helpers.contains(&Helper::Counter) || helpers.contains(&Helper::Next) {
        program.push('\n');
        program.push_str(Helper::Counter.source());
    }
    for helper in helpers.iter().filter(|&&helper| helper != Helper::Counter) {
        program.push('\n');
        program.push_str(helper.source());
    }
    let declarations = declarations.strip_prefix('\n').unwrap_or(declarations);
    if !declarations.is_empty() {
        program.push('\n');
        program.push_str(declarations);
    }
    program.push_str("\nfunc main(): i32 {\n");
    program.push_str(body.strip_prefix('\n').unwrap_or(body));
    program.push_str("    return 0;\n}\n");
    program
}

/// Runs a program that links the probe stub on every active leg.
///
/// `program` is the entry module. `modules` are further Clorraine sources as
/// (file name, text) pairs; they follow the entry file on the `clc` command
/// line.
fn assert_probe_program(tag: &str, program: &str, modules: &[(&str, &str)], expect: Expect<'_>) {
    let scratch = ScratchDir::new(tag);
    let mut sources = vec![write_scratch_file(tag, &scratch, "main.clo", program)];
    for (name, contents) in modules {
        sources.push(write_scratch_file(tag, &scratch, name, contents));
    }
    let stub = write_scratch_file(tag, &scratch, "probe_stub.c", PROBE_STUB);
    let build = Build { sources, c_files: vec![stub] };
    assert_build(tag, &scratch, &build, expect);
}

/// The probe fixtures work on every leg before any case relies on them: the
/// stub links, `say` prints and flushes, a `Tok` carries its id, a `Tok`
/// local is released at the end of its block before the next statement runs,
/// and `view` lends a `String` as a `str`.
#[test]
fn should_print_release_and_view_through_the_probe_fixtures_on_every_leg() {
    let program = sequence_program(
        &[Helper::Say, Helper::View],
        r#"
import { Tok, tok, idOf } from Probe.Tok;
import { stringOf } from std.text;
"#,
        r#"
    {
        let t: Tok = tok(5);
        say(1);
        println($"id {idOf(t)}");
    }
    let s: String = stringOf("end");
    println(view(s));
"#,
    );
    assert_probe_program(
        "probe-fixtures",
        &program,
        &[("tok.clo", TOK_MODULE)],
        Expect::Output("say 1\nid 5\ndrop 5\nend\n"),
    );
}

// ---------------------------------------------------------------------------
// Evaluation order
// ---------------------------------------------------------------------------

/// Call arguments run left to right, and so do the arguments of a call that
/// is itself an argument.
#[test]
fn should_evaluate_arguments_left_to_right_when_each_argument_has_an_effect() {
    let program = sequence_program(
        &[Helper::Next, Helper::Pair, Helper::Three, Helper::One],
        "",
        r#"
    pair(next(), next());
    counter = 0;
    println($"{three(next(), one(next()), next())}");
"#,
    );
    assert_probe_program("call-arguments", &program, &[], Expect::Output("1 2\n123\n"));
}

/// A binary operator evaluates its left operand before its right one, even
/// when the left operand is a plain variable that the right operand updates.
#[test]
fn should_evaluate_the_left_operand_first_when_a_binary_operand_has_an_effect() {
    let program = sequence_program(
        &[Helper::Next],
        "",
        r#"
    counter = 1;
    let a: i32 = counter + next();
    println($"{a}");
    counter = 0;
    let d: i32 = next() - next();
    println($"{d}");
    counter = 0;
    let m: i32 = next() * 10 + next();
    println($"{m}");
    counter = 0;
    let lt: bool = next() < next();
    println($"{lt}");
"#,
    );
    assert_probe_program("binary-operands", &program, &[], Expect::Output("3\n-1\n12\ntrue\n"));
}

/// A plain variable read as an argument takes its value at its own position:
/// a later argument that updates it does not change the earlier read, and an
/// earlier argument's update is seen by the later read.
#[test]
fn should_read_a_plain_argument_at_its_position_when_another_argument_updates_its_variable() {
    let program = sequence_program(
        &[Helper::Next, Helper::Pair],
        r#"
let g: i32 = 0;

func bumpG(): i32 {
    g = g + 100;
    return 1;
}
"#,
        r#"
    counter = 0;
    pair(counter + 0, next());
    counter = 0;
    pair(next(), counter + 0);
    g = 10;
    pair(g * 1, bumpG());
"#,
    );
    assert_probe_program("plain-reads", &program, &[], Expect::Output("0 1\n1 1\n10 1\n"));
}

/// An earlier argument runs, and prints, before a later argument's
/// out-of-range index faults.
#[test]
fn should_run_the_earlier_argument_first_when_a_later_argument_indexes_out_of_range() {
    let program = sequence_program(
        &[Helper::Pair, Helper::Say],
        "",
        r#"
    let xs: i32[2] = [1, 2];
    let i: i32 = 5;
    pair(say(1), xs[i]);
"#,
    );
    assert_probe_program(
        "fault-index-second",
        &program,
        &[],
        Expect::Fault { stdout: "say 1\n", code: "E11211" },
    );
}

/// An earlier argument runs, and prints, before a later argument's division
/// by zero faults.
#[test]
fn should_run_the_earlier_argument_first_when_a_later_argument_divides_by_zero() {
    let program = sequence_program(
        &[Helper::Pair, Helper::Say],
        "",
        r#"
    let z: i32 = 0;
    pair(say(1), 10 / z);
"#,
    );
    assert_probe_program(
        "fault-division-second",
        &program,
        &[],
        Expect::Fault { stdout: "say 1\n", code: "E11210" },
    );
}

/// When the first argument's index is out of range, the fault ends the run
/// before any later argument runs, so nothing is printed.
#[test]
fn should_fault_before_the_later_arguments_when_the_first_argument_indexes_out_of_range() {
    let program = sequence_program(
        &[Helper::Three, Helper::Say],
        "",
        r#"
    let xs: i32[2] = [1, 2];
    let i: i32 = 5;
    three(xs[i], say(1), say(2));
"#,
    );
    assert_probe_program(
        "fault-index-first",
        &program,
        &[],
        Expect::Fault { stdout: "", code: "E11211" },
    );
}

/// An indexed argument reads its element, base and then index, before a
/// later argument changes the index variable.
#[test]
fn should_read_the_element_first_when_a_later_argument_changes_the_index() {
    let program = sequence_program(
        &[Helper::Pair],
        r#"
let gi: i32 = 0;

func bumpi(): i32 {
    gi = gi + 1;
    return 0;
}
"#,
        r#"
    let xs: i32[4] = [10, 20, 30, 40];
    pair(xs[gi], bumpi());
"#,
    );
    assert_probe_program("index-before-update", &program, &[], Expect::Output("10 0\n"));
}

/// A length read as an argument is taken before a later argument moves the
/// string away, and the move leaves nothing to leak or free twice.
#[test]
fn should_read_the_length_first_when_a_later_argument_moves_the_string() {
    let program = sequence_program(
        &[],
        r#"
import { stringOf } from std.text;

func eat(take s: String): i32 {
    return 7;
}

func pairv(a: usize, b: i32): void {
    println($"{a} {b}");
}
"#,
        r#"
    let s: String = stringOf("hello");
    pairv(len(s), eat(take s));
"#,
    );
    assert_probe_program("length-before-move", &program, &[], Expect::Output("5 7\n"));
}

/// An element read through a view is taken before a later argument writes
/// the viewed storage through a writable lend.
#[test]
fn should_read_through_the_view_first_when_a_later_argument_writes_the_storage() {
    let program = sequence_program(
        &[Helper::Pair],
        r#"
import { slice } from std.mem;
import { stringOf } from std.text;

struct B {
    xs: u8[2];
    s: String;
}

func setFirst(borrow b: B): i32 {
    b.xs[0] = 90;
    return 1;
}
"#,
        r#"
    let b: B = B { xs: [10, 20], s: stringOf("k") };
    let v: u8[] = slice(b.xs, 0, 2);
    pair(i32(v[0]), setFirst(borrow b));
"#,
    );
    assert_probe_program("view-before-write", &program, &[], Expect::Output("10 1\n"));
}

/// A local read as an operand is taken before a later operand writes it
/// through a raw pointer, both as a call argument and as a binary operand.
#[test]
fn should_read_the_local_first_when_a_later_operand_writes_it_through_a_pointer() {
    let program = sequence_program(
        &[Helper::Pair],
        POKE_DECLARATION,
        r#"
    let x: i32 = 1;
    let p: raw i32 = unsafe &x;
    pair(x, poke(p));
    x = 1;
    let s: i32 = x + poke(p);
    println($"{s} {x}");
"#,
    );
    assert_probe_program("local-before-pointer-write", &program, &[], Expect::Output("1 0\n1 10\n"));
}

/// A local read as an argument is taken before a later argument, an
/// immediately invoked lambda with a writable capture, assigns it.
#[test]
fn should_read_the_local_first_when_a_later_lambda_argument_assigns_it() {
    let program = sequence_program(
        &[Helper::Pair],
        "",
        r#"
    let x: i32 = 0;
    pair(x, ([borrow x] () => { x = 1; return 1; })());
"#,
    );
    assert_probe_program("local-before-lambda-write", &program, &[], Expect::Output("0 1\n"));
}

/// A compound assignment evaluates its target once and before the right
/// side: the old value of a global is read before the right side updates it,
/// and an element target's index call runs before the right side's call.
#[test]
fn should_evaluate_the_target_first_and_once_when_a_compound_assignment_has_calls() {
    let program = sequence_program(
        &[],
        r#"
let g: i32 = 10;

func bumpG(): i32 {
    g = g + 100;
    return 1;
}

func idx(): i32 {
    println("idx");
    return 1;
}

func val(): i32 {
    println("val");
    return 5;
}
"#,
        r#"
    g += bumpG();
    println($"{g}");
    let ys: i32[2] = [0, 0];
    ys[idx()] += val();
    println($"{ys[1]}");
"#,
    );
    assert_probe_program("compound-target", &program, &[], Expect::Output("11\nidx\nval\n5\n"));
}

/// Struct literal fields evaluate in source order whatever their declared
/// order, and array literal elements evaluate in source order.
#[test]
fn should_evaluate_aggregate_literal_parts_in_source_order() {
    let program = sequence_program(
        &[Helper::Next],
        r#"
struct P {
    a: i32;
    b: i32;
}
"#,
        r#"
    counter = 0;
    let p: P = P { a: next(), b: next() };
    println($"{p.a} {p.b}");
    counter = 0;
    let r: P = P { b: next(), a: next() };
    println($"{r.a} {r.b}");
    counter = 0;
    let xs: i32[3] = [next(), next(), next()];
    println($"{xs[0]} {xs[1]} {xs[2]}");
"#,
    );
    assert_probe_program("aggregate-literals", &program, &[], Expect::Output("1 2\n2 1\n1 2 3\n"));
}

/// Arguments keep their left-to-right order inside the right operand of
/// `&&`, inside the chosen branch of `?:`, and inside a loop condition.
#[test]
fn should_evaluate_arguments_in_order_when_the_call_is_a_guarded_operand() {
    let program = sequence_program(
        &[Helper::Next, Helper::Three],
        r#"
func t(): bool {
    return true;
}
"#,
        r#"
    counter = 0;
    let r: bool = t() && three(next(), next(), 0) == 120;
    counter = 0;
    let q: i32 = t() ? three(next(), next(), 0) : 0;
    counter = 0;
    let n: i32 = 0;
    while (n < 1 && three(next(), next(), 0) == 120) {
        n = n + 1;
    }
    println($"{r} {q} {n}");
"#,
    );
    assert_probe_program("guarded-arguments", &program, &[], Expect::Output("true 120 1\n"));
}

/// Each argument finishes before the next one starts when the arguments
/// create strings: the second argument's nested call sees the first
/// argument's update, and every string is released exactly once.
#[test]
fn should_finish_each_argument_first_when_the_arguments_create_strings() {
    let program = sequence_program(
        &[Helper::Counter],
        r#"
import { stringOf } from std.text;

func mkS(): String {
    counter = counter + 1;
    return stringOf($"{counter}");
}

func dig(s: String): i32 {
    return counter;
}

func ps2(a: String, b: i32): void {
    println($"{a} {b}");
}
"#,
        r#"
    counter = 0;
    ps2(mkS(), dig(mkS()));
"#,
    );
    assert_probe_program("string-arguments", &program, &[], Expect::Output("1 2\n"));
}

/// The callee expression is evaluated before the arguments when the callee
/// is itself a call.
#[test]
fn should_evaluate_the_callee_first_when_the_callee_is_a_call() {
    let program = sequence_program(
        &[Helper::One, Helper::Say],
        r#"
func getF(n: i32): func(i32): i32 {
    say(n);
    return one;
}
"#,
        r#"
    getF(1)(say(2));
"#,
    );
    assert_probe_program("callee-first", &program, &[], Expect::Output("say 1\nsay 2\n"));
}

/// A call through a function value evaluates its arguments left to right.
#[test]
fn should_evaluate_arguments_left_to_right_when_calling_through_a_function_value() {
    let program = sequence_program(
        &[Helper::Next, Helper::Three],
        r#"
func apply(f: func(i32, i32, i32): i32): i32 {
    return f(next(), next(), 0);
}
"#,
        r#"
    counter = 0;
    println($"{apply(three)}");
"#,
    );
    assert_probe_program("function-value-arguments", &program, &[], Expect::Output("120\n"));
}

/// A generic function's arguments evaluate left to right, and so do the
/// arguments of a call inside a generic function's body.
#[test]
fn should_evaluate_arguments_left_to_right_when_a_generic_function_is_involved() {
    let program = sequence_program(
        &[Helper::Next, Helper::Three],
        r#"
func first<T>(a: T, b: T): T {
    return a;
}

func run<T>(x: T): i32 {
    return three(next(), next(), 0);
}
"#,
        r#"
    counter = 0;
    println($"{first<i32>(next(), next())}");
    counter = 0;
    println($"{run<i32>(0)}");
"#,
    );
    assert_probe_program("generic-arguments", &program, &[], Expect::Output("1\n120\n"));
}

/// Assigning a string evaluates the right side, which reads a view of the
/// old value, before the old value is released; nothing is used after it is
/// freed and nothing leaks.
#[test]
fn should_evaluate_the_right_side_first_when_a_string_assignment_reads_the_old_value() {
    let program = sequence_program(
        &[],
        r#"
import { stringOf } from std.text;
"#,
        r#"
    let s: String = stringOf("abc");
    let v: str = s;
    s = stringOf(v);
    println(s);
    v = s;
    s = stringOf(v);
    println(s);
"#,
    );
    assert_probe_program("assignment-right-first", &program, &[], Expect::Output("abc\nabc\n"));
}

/// An element assignment evaluates the target's index before the right side.
#[test]
fn should_evaluate_the_target_index_first_when_assigning_an_element() {
    let program = sequence_program(
        &[Helper::Next],
        "",
        r#"
    let ys: i32[4] = [0, 0, 0, 0];
    counter = 0;
    ys[next()] = next() * 10;
    println($"{ys[0]} {ys[1]} {ys[2]} {ys[3]}");
"#,
    );
    assert_probe_program("element-target-first", &program, &[], Expect::Output("0 20 0 0\n"));
}

/// `assert` is called like a free function: its message argument is
/// evaluated even when the condition holds.
#[test]
fn should_evaluate_the_assert_message_when_the_condition_holds() {
    let program = sequence_program(
        &[Helper::Next],
        "",
        r#"
    counter = 0;
    assert(counter == 0, $"message {next()}");
    println($"after {counter}");
"#,
    );
    assert_probe_program("assert-message-evaluated", &program, &[], Expect::Output("after 1\n"));
}

/// A failing `assert` evaluates its condition and then its message before
/// it faults.
#[test]
fn should_evaluate_the_condition_then_the_message_when_an_assert_fails() {
    let program = sequence_program(
        &[Helper::Say],
        "",
        r#"
    assert(say(1) == 0, $"m {say(2)}");
"#,
    );
    assert_probe_program(
        "assert-fails-after-message",
        &program,
        &[],
        Expect::Fault { stdout: "say 1\nsay 2\n", code: "E11213" },
    );
}

/// A message produced by a function call is evaluated when the `assert`
/// condition holds, and the program continues.
#[test]
fn should_call_the_message_function_when_the_assert_condition_holds() {
    let program = sequence_program(
        &[],
        r#"
func msgOf(): str {
    println("msg");
    return "m";
}
"#,
        r#"
    assert(true, msgOf());
    println("after");
"#,
    );
    assert_probe_program("assert-message-call", &program, &[], Expect::Output("msg\nafter\n"));
}

/// A fault inside the `assert` message ends the run even though the
/// condition holds, so the next statement never runs.
#[test]
fn should_fault_in_the_assert_message_when_the_condition_holds() {
    let program = sequence_program(
        &[],
        "",
        r#"
    let z: i32 = 0;
    assert(z == 0, $"bad {10 / z}");
    println("after");
"#,
    );
    assert_probe_program(
        "assert-message-fault",
        &program,
        &[],
        Expect::Fault { stdout: "", code: "E11210" },
    );
}

/// A struct field read as an argument is taken before a later argument
/// writes the field through a raw pointer.
#[test]
fn should_read_the_field_first_when_a_later_argument_writes_it_through_a_pointer() {
    let declarations = format!(
        "{}{POKE_DECLARATION}",
        r#"
struct S {
    a: i32;
    b: i32;
}
"#
    );
    let program = sequence_program(
        &[Helper::Pair],
        &declarations,
        r#"
    let s: S = S { a: 1, b: 2 };
    let p: raw i32 = unsafe &s.a;
    pair(s.a, poke(p));
"#,
    );
    assert_probe_program("field-before-pointer-write", &program, &[], Expect::Output("1 0\n"));
}

/// An array element read as an argument is taken before a later argument
/// writes the element through its address.
#[test]
fn should_read_the_element_first_when_a_later_argument_writes_it_through_its_address() {
    let program = sequence_program(
        &[Helper::Pair],
        POKE_DECLARATION,
        r#"
    let xs: i32[2] = [1, 2];
    let q: raw i32 = unsafe &xs[0];
    pair(xs[0], poke(q));
"#,
    );
    assert_probe_program("element-before-address-write", &program, &[], Expect::Output("1 0\n"));
}

/// An array element read as an argument is taken before a later argument
/// writes it through a pointer cast from the array.
#[test]
fn should_read_the_element_first_when_a_later_argument_writes_it_through_a_cast_pointer() {
    let program = sequence_program(
        &[Helper::Pair],
        POKE_DECLARATION,
        r#"
    let ys: i32[2] = [1, 2];
    let r: raw i32 = unsafe raw i32(ys);
    pair(ys[0], poke(r));
"#,
    );
    assert_probe_program("element-before-cast-write", &program, &[], Expect::Output("1 0\n"));
}

/// An element of an array parameter read as an argument is taken before a
/// later argument writes the caller's array through a pointer.
#[test]
fn should_read_the_parameter_element_first_when_a_later_argument_writes_the_caller_array() {
    let declarations = format!(
        "{POKE_DECLARATION}{}",
        r#"
func g(zs: i32[2], p: raw i32): void {
    pair(zs[0], poke(p));
}
"#
    );
    let program = sequence_program(
        &[Helper::Pair],
        &declarations,
        r#"
    let ws: i32[2] = [1, 2];
    let w: raw i32 = unsafe raw i32(ws);
    g(ws, w);
"#,
    );
    assert_probe_program("parameter-element-before-write", &program, &[], Expect::Output("1 0\n"));
}

/// A dot-call evaluates its receiver before its arguments, because `x.f(y)`
/// is the call `f(x, y)`.
#[test]
fn should_evaluate_the_receiver_first_when_using_a_dot_call() {
    let program = sequence_program(
        &[Helper::Next, Helper::One],
        r#"
func plus(a: i32, b: i32): i32 {
    return a * 10 + b;
}
"#,
        r#"
    counter = 0;
    println($"{next().plus(next())}");
    counter = 0;
    println($"{one(next()).plus(next())}");
"#,
    );
    assert_probe_program("dot-call-receiver", &program, &[], Expect::Output("12\n12\n"));
}

/// A loop condition evaluates its call arguments left to right on every
/// test, each argument before the next one.
#[test]
fn should_evaluate_the_condition_arguments_in_order_when_a_loop_tests_again() {
    let program = sequence_program(
        &[Helper::Say, Helper::SayArr, Helper::Pick2],
        "",
        r#"
    let k: i32 = 0;
    while (pick2(say(k), sayArr(k + 10)) < 11) { k = k + 1; }
    println("end");
"#,
    );
    assert_probe_program(
        "loop-condition-order",
        &program,
        &[],
        Expect::Output("say 0\narr 10\nsay 1\narr 11\nend\n"),
    );
}

/// In a loop condition, an update in an earlier argument is applied before a
/// later argument reads the variable, on every test.
#[test]
fn should_apply_the_update_first_when_a_later_loop_condition_argument_reads_it() {
    let program = sequence_program(
        &[Helper::SayArr, Helper::Pick2],
        "",
        r#"
    let i: i32 = 0;
    while (pick2(i++, sayArr(i)) < 3) { }
    println($"end {i}");
"#,
    );
    assert_probe_program(
        "loop-condition-update",
        &program,
        &[],
        Expect::Output("arr 1\narr 2\nend 2\n"),
    );
}

/// In a loop condition, an earlier argument reads the variable before a
/// later argument, an indexed call result, updates it, on every test.
#[test]
fn should_read_the_variable_first_when_a_later_indexed_call_in_a_loop_condition_updates_it() {
    let program = sequence_program(
        &[Helper::Two, Helper::SayArr],
        "",
        r#"
    let j: i32 = 0;
    while (two(j, sayArr(j++)[0]) < 3) { }
    println($"end {j}");
"#,
    );
    assert_probe_program(
        "loop-condition-index-base",
        &program,
        &[],
        Expect::Output("arr 0\ntwo 0 0\narr 1\ntwo 1 1\narr 2\ntwo 2 2\nend 3\n"),
    );
}

/// A direct read of a variable comes before a later update of the same
/// variable inside the right operand of `&&` and `||`, a chosen `?:` branch,
/// and a loop condition.
#[test]
fn should_read_the_variable_first_when_a_later_update_is_inside_a_guarded_operand() {
    let program = sequence_program(
        &[Helper::Two],
        "",
        r#"
    let i: i32 = 1;
    let c: bool = true;
    let r: bool = c && i + i++ == 2;
    println($"{r} {i}");
    let j: i32 = 1;
    let q: bool = !c || two(j, j++) == 2;
    println($"{q} {j}");
    let xs: i32[3] = [5, 6, 7];
    let m: i32 = 0;
    let v: i32 = c ? xs[m] + xs[m++] + xs[m] : 0;
    println($"{v} {m}");
    let n: i32 = 0;
    let w: i32 = 1;
    while (n < 1 && w + w++ == 2) { n = n + 1; }
    println($"{n} {w}");
"#,
    );
    assert_probe_program(
        "guarded-read-before-update",
        &program,
        &[],
        Expect::Output("true 2\ntwo 1 1\ntrue 2\n16 1\n1 2\n"),
    );
}

// ---------------------------------------------------------------------------
// Lent and copied operands under the order rule
// ---------------------------------------------------------------------------

/// An owned element or member read as a read-only argument inside a
/// short-circuit right side, a `?:` arm, or a guarded loop condition stays a
/// read of the container: a later effectful argument runs after it, and the
/// value is released once, by its owner.
#[test]
fn should_keep_an_owned_element_argument_lent_when_a_guarded_call_has_a_later_effect() {
    assert_program(
        "guarded-owned-reads",
        r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf } from std.text;

struct P {
    a: String;
    b: i32;
}

let counter: i32 = 0;

func next(): i32 {
    counter = counter + 1;
    return counter;
}

func idx(): i32 {
    return 1;
}

func useS(s: String, n: i32): i32 {
    println($"useS {s} {n}");
    return n;
}

func mkP(): P {
    return P { a: stringOf("p"), b: 1 };
}

func mkArrS(): String[2] {
    return [stringOf("x"), stringOf("y")];
}

func use<T>(x: T, n: i32): i32 {
    return n;
}

func main(): i32 {
    let ss: String[2] = [stringOf("a"), stringOf("b")];
    let i: i32 = 1;
    let c: bool = true;
    let r1: i32 = c ? useS(ss[i], next()) : 0;
    let r2: bool = c && useS(ss[idx()], next()) > 0;
    let r3: i32 = c ? useS(mkP().a, next()) : 0;
    let r4: i32 = c ? useS(mkArrS()[idx()], next()) : 0;
    let r5: i32 = c ? ss[i].useS(next()) : 0;
    let r6: i32 = c ? use<String>(ss[i], next()) : 0;
    let k: i32 = 0;
    while (k < 1 && useS(ss[i], next()) > 0) {
        k = k + 1;
    }
    println($"{r1} {r2} {r3} {r4} {r5} {r6} {k}");
    return 0;
}
"#,
        "useS b 1\nuseS b 2\nuseS p 3\nuseS y 4\nuseS b 5\nuseS b 7\n1 true 3 4 5 6 1\n",
    );
}

/// A lend or `take` of a duplicable value binds a copy, so the value passed
/// is the one read at the argument's position, before a later argument
/// changes the variable.
#[test]
fn should_pass_the_value_read_at_its_position_when_a_duplicable_value_is_lent_or_taken() {
    assert_program(
        "duplicable-lend-copy",
        r#"module Probe.Main;

import { println } from std.io;

struct V {
    a: i32;
}

func showI(borrow a: i32, b: i32): void {
    println($"{a} {b}");
}

func showT(take a: i32, b: i32): void {
    println($"{a} {b}");
}

func showB(borrow p: V, b: i32): void {
    println($"{p.a} {b}");
}

func main(): i32 {
    let x: i32 = 0;
    showI(x, ([borrow x] () => { x = 1; return 1; })());
    x = 0;
    showT(x, ([borrow x] () => { x = 1; return 1; })());
    x = 0;
    showT(x, x++);
    let p: V = V { a: 0 };
    showB(p, ([borrow p] () => { p.a = 1; return 1; })());
    return 0;
}
"#,
        "0 1\n0 1\n0 0\n0 1\n",
    );
}

/// A fixed-array literal evaluates its elements in order even when a later
/// element passes a by-value array or an array literal to a call, and an
/// index's view base is read before the index changes the view.
#[test]
fn should_evaluate_in_source_order_when_a_later_element_or_index_has_a_statement_filled_effect() {
    assert_program(
        "literal-statement-arguments",
        r#"module Probe.Main;

import { println } from std.io;

let g: i32 = 10;

func bumpG(): i32 {
    g = g + 100;
    return 1;
}

func sayArr(n: i32): i32[2] {
    return [n, n];
}

func pick2(a: i32, b: i32[2]): i32 {
    return a + b[0];
}

func sum2(xs: i32[2]): i32 {
    return xs[0] + xs[1];
}

func main(): i32 {
    let xs: i32[2] = [g + 0, pick2(1, sayArr(bumpG()))];
    println($"{xs[0]} {xs[1]}");
    g = 10;
    let ys: i32[2] = [g + 0, sum2([1, bumpG()])];
    println($"{ys[0]} {ys[1]}");
    let v: str = "abc";
    let ch: u8 = v[([borrow v] () => { v = "xyz"; return 1; })()];
    println($"{ch}");
    return 0;
}
"#,
        "10 2\n10 2\n98\n",
    );
}

/// An `assert` message is evaluated whether or not the condition holds, so a
/// message with no other effect still traps on its own index check.
#[test]
fn should_fault_on_the_message_index_when_an_assert_message_reads_out_of_range() {
    for (tag, condition) in [("assert-pure-message-true", "true"), ("assert-pure-message-false", "false")] {
        let program = format!(
            r#"module Probe.Main;

import {{ println }} from std.io;

func main(): i32 {{
    let ms: str[2] = ["a", "b"];
    let j: i32 = 5;
    assert({condition}, ms[j]);
    println("after");
    return 0;
}}
"#
        );
        assert_probe_program(tag, &program, &[], Expect::Fault { stdout: "", code: "E11211" });
    }
}

/// A reassignment of a struct with a fixed-array field whose new field reads
/// a view of the old value builds the new value before the old one is
/// released.
#[test]
fn should_read_the_old_field_first_when_a_struct_reassignment_reads_a_view_of_it() {
    assert_program(
        "struct-store-view",
        r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf } from std.text;

struct B {
    s: String;
    xs: i32[2];
}

func main(): i32 {
    let b: B = B { s: stringOf("abc"), xs: [1, 2] };
    let v: str = b.s;
    b = B { s: stringOf(v), xs: [3, 4] };
    println(b.s);
    return 0;
}
"#,
        "abc\n",
    );
}

/// An element store's bounds check belongs to the target, so it runs before
/// any effect of the right-hand side.
#[test]
fn should_fault_on_the_target_index_before_the_right_side_runs() {
    let program = sequence_program(
        &[Helper::Say, Helper::Two],
        "",
        r#"
    let xs: i32[2] = [0, 0];
    let i: i32 = 5;
    xs[i] = two(say(1), say(2));
    println("after");
"#,
    );
    assert_probe_program("store-target-fault", &program, &[], Expect::Fault { stdout: "", code: "E11211" });
}

/// A nested element target evaluates its outer index before its inner one,
/// once, for a compound assignment and for an update statement; a
/// fixed-array literal evaluates an earlier element before a later element's
/// fixed-array dot receiver; and a loop condition evaluates its operands in
/// order on every test, guarded or not.
#[test]
fn should_evaluate_nested_targets_receivers_and_loop_operands_in_source_order() {
    let program = sequence_program(
        &[Helper::Say, Helper::Three, Helper::SayArr],
        r#"
let g: i32 = 0;

func bumpG(): i32 {
    g = g + 1;
    return 1;
}

func first(xs: i32[2]): i32 {
    return xs[0];
}
"#,
        r#"
    let grid: i32[2][2] = [[0, 0], [0, 0]];
    grid[say(0)][say(1)] += 5;
    grid[say(0)][say(1)]++;
    println($"{grid[0][1]}");
    let ys: i32[2] = [g + 0, sayArr(bumpG()).first()];
    println($"{ys[0]} {ys[1]}");
    let k: i32 = 0;
    let zs: i32[2] = [1, 2];
    while (k < 1 && three(say(k), zs[say(k + 10) % 2], say(k + 20)) > 0) {
        k = k + 1;
    }
    while (three(say(k), zs[say(k + 10) % 2], say(k + 20)) < 0) {
    }
"#,
    );
    assert_probe_program(
        "targets-receivers-loops",
        &program,
        &[],
        Expect::Output(
            "say 0\nsay 1\nsay 0\nsay 1\n6\narr 1\n0 1\nsay 0\nsay 10\nsay 20\nsay 1\nsay 11\nsay 21\n",
        ),
    );
}

/// An owned reassignment whose right side cannot reach the old value
/// releases the old value first, then evaluates the right side, as a plain
/// local does; this holds for a right side that reads an unrelated handle and
/// for a store through a writable-lend parameter.
#[test]
fn should_release_the_old_value_first_when_the_right_side_cannot_reach_it() {
    let program = r#"module Probe.Main;

import { println } from std.io;
import { Tok, tok, idOf } from Probe.Tok;

func mk(n: u8, other: Tok): Tok {
    println($"mk {n} {idOf(other)}");
    return tok(n);
}

func mkOne(n: u8): Tok {
    println($"mk {n}");
    return tok(n);
}

func into(borrow t: Tok?): void {
    t = mkOne(20);
}

func main(): i32 {
    let a: Tok = tok(3);
    let b: Tok = tok(5);
    a = mk(4, b);
    let t: Tok? = tok(19);
    into(t);
    println("end");
    return 0;
}
"#;
    assert_probe_program(
        "release-first-unrelated",
        program,
        &[("tok.clo", TOK_MODULE)],
        Expect::Output("drop 3\nmk 4 5\ndrop 19\nmk 20\nend\ndrop 20\ndrop 5\ndrop 4\n"),
    );
}

/// An owned store into a lent parameter or a borrowed capture evaluates a
/// right side that reads another parameter first, because the caller may have
/// lent the old value itself as that parameter.
#[test]
fn should_evaluate_the_right_side_first_when_a_lent_destination_may_alias_a_parameter() {
    assert_program(
        "lent-destination-alias",
        r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf } from std.text;

struct B {
    s: String;
    n: i32;
}

struct H {
    v: String;
}

func cloneS(s: String): String {
    return stringOf(s);
}

func g(borrow b: B, c: String): void {
    b.s = cloneS(c);
}

func rename(borrow b: B, c: String): void {
    b.s = cloneS(c);
}

func main(): i32 {
    let x: B = B { s: stringOf("old"), n: 1 };
    g(x, x.s);
    println(x.s);
    x.rename(x.s);
    println(x.s);
    let w: H = H { v: stringOf("cap") };
    ([borrow w] (c: String) => { w.v = cloneS(c); })(w.v);
    println(w.v);
    return 0;
}
"#,
        "old\nold\ncap\n",
    );
}

/// The declarations shared by the callee-order cases: `getF` returns a
/// function and adds 100 to `g`; `bumpG` returns a dot receiver and adds 1000.
const CALLEE_ORDER_DECLARATIONS: &str = r#"
let g: i32 = 10;

func addOne(n: i32): i32 {
    return n + 1;
}

func getF(n: i32): func(i32): i32 {
    println($"getF {n}");
    probe_flush();
    g = g + 100;
    return addOne;
}

struct W {
    k: i32;
}

func bumpG(): W {
    println("bump");
    probe_flush();
    g = g + 1000;
    return W { k: 0 };
}

func plus(w: W, n: i32): i32 {
    return n;
}
"#;

/// A callable value or a dot receiver with an effect runs after an earlier
/// array-literal element and before its own arguments.
#[test]
fn should_evaluate_an_earlier_element_before_a_later_callee_or_receiver() {
    let program = sequence_program(
        &[Helper::Say],
        CALLEE_ORDER_DECLARATIONS,
        r#"
    let xs: i32[2] = [g + 0, getF(1)(g + 0)];
    println($"{xs[0]} {xs[1]}");
    g = 10;
    let ys: i32[2] = [g + 0, bumpG().plus(g + 0)];
    println($"{ys[0]} {ys[1]}");
"#,
    );
    assert_probe_program(
        "callee-receiver-leaves",
        &program,
        &[],
        Expect::Output("getF 1\n10 111\nbump\n10 1010\n"),
    );
}

/// An element store's bounds check runs before a right side whose callable
/// value or dot receiver has an effect.
#[test]
fn should_fault_on_the_target_index_before_a_callee_or_receiver_runs() {
    for (tag, store) in [
        ("store-target-callee", "xs[i] = getF(2)(g + 0);"),
        ("store-target-receiver", "xs[i] = bumpG().plus(g + 0);"),
    ] {
        let program = sequence_program(
            &[Helper::Say],
            CALLEE_ORDER_DECLARATIONS,
            &format!("    let xs: i32[2] = [0, 0];\n    let i: i32 = 5;\n    {store}\n"),
        );
        assert_probe_program(tag, &program, &[], Expect::Fault { stdout: "", code: "E11211" });
    }
}

/// An `assert` condition's runtime check runs before the message's, and a
/// fixed-array literal's elements run before its index.
#[test]
fn should_check_the_assert_condition_first_and_evaluate_a_literal_before_its_index() {
    let program = sequence_program(
        &[Helper::Say],
        "",
        r#"
    let v: i32 = [say(1), say(2)][say(3) - say(3)];
    println($"{v}");
"#,
    );
    assert_probe_program(
        "literal-before-index",
        &program,
        &[],
        Expect::Output("say 1\nsay 2\nsay 3\nsay 3\n1\n"),
    );
    let program = sequence_program(
        &[],
        "",
        r#"
    let z: i32 = 0;
    let names: str[2] = ["a", "b"];
    let j: i32 = 5;
    assert(10 / z == 1, names[j]);
    println("after");
"#,
    );
    assert_probe_program("assert-condition-check-first", &program, &[], Expect::Fault { stdout: "", code: "E11210" });
}

/// An owned store into an out-parameter whose right side reads only a view
/// parameter still releases the old value first: a view cannot lead to an
/// opaque handle, so reopening one closes it before the new one is made.
#[test]
fn should_release_an_opaque_handle_first_when_the_right_side_reads_only_a_view() {
    let program = r#"module Probe.Main;

import { println } from std.io;
import { Tok, tok } from Probe.Tok;

func mk(n: u8, s: str): Tok {
    println($"mk {n} {s}");
    return tok(n);
}

func reopen(borrow t: Tok?, path: str): void {
    t = mk(20, path);
}

func main(): i32 {
    let t: Tok? = tok(19);
    reopen(t, "p");
    let v: str = "q";
    let u: Tok = tok(3);
    u = mk(4, v);
    println("end");
    return 0;
}
"#;
    assert_probe_program(
        "release-first-view-reader",
        program,
        &[("tok.clo", TOK_MODULE)],
        Expect::Output("drop 19\nmk 20 p\ndrop 3\nmk 4 q\nend\ndrop 4\ndrop 20\n"),
    );
}

/// A store through a raw pointer's element checks the index before the
/// right side runs.
#[test]
fn should_fault_on_a_raw_element_target_before_the_right_side_runs() {
    let program = sequence_program(
        &[Helper::Say, Helper::Two],
        r#"
struct H {
    xs: i32[2];
    n: i32;
}
"#,
        r#"
    let h: H = H { xs: [0, 0], n: 0 };
    let q: raw H = unsafe &h;
    let i: i32 = 5;
    unsafe {
        (*q).xs[i] = two(say(1), say(2));
    }
    println($"after {h.n}");
"#,
    );
    assert_probe_program("raw-store-target-fault", &program, &[], Expect::Fault { stdout: "", code: "E11211" });
}

// ---------------------------------------------------------------------------
// Statement-end release
// ---------------------------------------------------------------------------

/// Runs a program that makes `Tok` handles: it links the probe stub and
/// passes the `Probe.Tok` module beside the entry file.
fn assert_tok_program(tag: &str, program: &str, expect: Expect<'_>) {
    assert_probe_program(tag, program, &[("tok.clo", TOK_MODULE)], expect);
}

/// Runs one part of a case made of several programs and returns its tag
/// when the part fails, so the case can run every part before it fails. The
/// part's own failure message is printed when it fails.
fn failed_part<'a>(tag: &'a str, check: impl FnOnce()) -> Option<&'a str> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(check))
        .err()
        .map(|_| tag)
}

/// Fails a case made of several programs with the tag of every failing part.
fn assert_no_failed_parts(case: &str, failed: &[&str]) {
    assert!(
        failed.is_empty(),
        "{case}: {} part(s) failed: {}",
        failed.len(),
        failed.join(", ")
    );
}

/// The profiles a compile-only case is checked on. The front end must judge
/// the program the same way for every target of the matrix.
const REJECTION_PROFILES: [Profile; 3] = [Profile::Host, Profile::HostedAmiga, Profile::HostedAmiga13];

/// Checks one compiler run against the rejection contract of
/// `assert_rejected` and describes the first promise it breaks.
fn check_rejection(profile: Profile, output: &Output, c_path: &Path, code: &str, message: &str) -> Result<(), String> {
    let name = profile.name();
    let stderr = text(&output.stderr);
    if output.status.code() == Some(0) {
        return Err(format!(
            "{name}: the front end accepted a program it must reject; stderr:\n{}",
            excerpt(&stderr)
        ));
    }
    let errors: Vec<&str> = stderr.lines().filter(|line| line.contains("error E")).collect();
    let marker = format!("error {code}: ");
    if errors.len() != 1 || !errors[0].contains(&marker) {
        return Err(format!(
            "{name}: expected exactly one error, {code}, got {}; stderr:\n{}",
            errors.len(),
            excerpt(&stderr)
        ));
    }
    if !errors[0].contains(message) {
        return Err(format!(
            "{name}: expected the {code} report to say {message:?}, got {:?}",
            errors[0]
        ));
    }
    if stderr.contains("__cl_") {
        return Err(format!(
            "{name}: a diagnostic names a compiler-generated `__cl_` spelling; stderr:\n{}",
            excerpt(&stderr)
        ));
    }
    if c_path.exists() {
        return Err(format!("{name}: a rejected program must not write a C file"));
    }
    Ok(())
}

/// Compiles `program` for every profile of the matrix and asserts that the
/// front end rejects it each time: a non-zero exit, exactly one error, the
/// `error <code>:` report, whose line contains `message`, no
/// compiler-generated `__cl_` spelling anywhere in the diagnostics, and no C
/// file written. Warnings are allowed.
fn assert_rejected(tag: &str, program: &str, code: &str, message: &str) {
    let scratch = ScratchDir::new(tag);
    let source = write_scratch_file(tag, &scratch, "main.clo", program);
    let failures: Vec<String> = REJECTION_PROFILES
        .iter()
        .filter_map(|&profile| {
            let c_path = scratch.path().join(format!("{}.c", profile.name()));
            let output = Command::new(env!("CARGO_BIN_EXE_clc"))
                .args(["--profile", profile.name(), "-o"])
                .arg(&c_path)
                .arg(&source)
                .output()
                .expect("failed to spawn the compiler binary");
            check_rejection(profile, &output, &c_path, code, message).err()
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{tag}: {} of {} profiles failed:\n\n{}",
        failures.len(),
        REJECTION_PROFILES.len(),
        failures.join("\n\n")
    );
}

/// A temporary handle made for an argument is released at the end of the
/// statement that made it: after the call that reads it has printed, and
/// before the next statement runs.
#[test]
fn should_release_a_temporary_before_the_next_statement_when_an_argument_makes_one() {
    let program = sequence_program(
        &[],
        "import { tok, idOf } from Probe.Tok;\n",
        r#"
    println($"{idOf(tok(7))}");
    println("next");
    println("end");
"#,
    );
    assert_tok_program("release-argument-temporary", &program, Expect::Output("7\ndrop 7\nnext\nend\n"));
}

/// The temporaries one statement makes are released together when the
/// statement ends, in reverse creation order, before the next statement runs.
#[test]
fn should_release_temporaries_in_reverse_creation_order_when_the_statement_ends() {
    let program = sequence_program(
        &[],
        r#"
import { Tok, tok, idOf } from Probe.Tok;

func sum2(a: Tok, b: Tok): u8 {
    return idOf(a) + idOf(b);
}
"#,
        r#"
    let n: u8 = sum2(tok(1), tok(2));
    println($"{n}");
    println("end");
"#,
    );
    assert_tok_program("release-reverse-order", &program, Expect::Output("drop 2\ndrop 1\n3\nend\n"));
}

/// The right operand of `&&` runs only when the left operand is true, so its
/// temporary handle exists only then, and it is released at the end of the
/// statement that holds the `&&`, before the result is used.
#[test]
fn should_make_and_release_the_right_operand_temporary_only_when_and_evaluates_it() {
    let program = r#"module Probe.Main;

import { println } from std.io;
import { Tok, tok, idOf } from Probe.Tok;

func check(c: bool): void {
    let ok: bool = c && idOf(tok(3)) == 3;
    if (ok) {
        println("yes");
    } else {
        println("no");
    }
}

func main(): i32 {
    check(false);
    check(true);
    println("end");
    return 0;
}
"#;
    assert_tok_program("release-short-circuit", program, Expect::Output("no\ndrop 3\nyes\nend\n"));
}

/// Only the chosen `?:` arm runs, so only its temporary handle is made, and
/// it is released at the end of the statement, before the next one prints.
#[test]
fn should_release_only_the_chosen_arm_temporary_when_a_conditional_picks_an_arm() {
    let program = r#"module Probe.Main;

import { println } from std.io;
import { Tok, tok, idOf } from Probe.Tok;

func pick(c: bool): void {
    let n: u8 = c ? idOf(tok(1)) : idOf(tok(2));
    println($"{n}");
}

func main(): i32 {
    pick(true);
    pick(false);
    println("end");
    return 0;
}
"#;
    assert_tok_program("release-conditional-arm", program, Expect::Output("drop 1\n1\ndrop 2\n2\nend\n"));
}

/// Reading one field of a struct call result releases the whole temporary
/// struct at the end of the statement, its fields in declaration order.
#[test]
fn should_release_the_whole_call_result_when_one_of_its_fields_is_read() {
    let program = r#"module Probe.Main;

import { println } from std.io;
import { Tok, tok, idOf } from Probe.Tok;

struct Pair {
    a: Tok;
    b: Tok;
}

func makePair(x: u8, y: u8): Pair {
    return Pair { a: tok(x), b: tok(y) };
}

func main(): i32 {
    let n: u8 = idOf(makePair(1, 2).b);
    println($"{n}");
    println("end");
    return 0;
}
"#;
    assert_tok_program("release-projected-result", program, Expect::Output("drop 1\ndrop 2\n2\nend\n"));
}

/// A file handle made as a temporary argument is closed when its statement
/// ends, so the bytes written through it are on disk before a later
/// statement reopens the file and reads them back. The program writes its
/// file into its working folder, the scratch folder. It runs on the host
/// legs and on `hosted-amiga`; the vbcc leg builds the same `hosted-amiga`
/// unit.
#[test]
fn should_close_a_temporary_file_when_its_statement_ends() {
    let tag = "release-temporary-file";
    let program = r#"module Probe.Main;

import { File, createFile, openFile, readFile, writeBytes, println, MODE_OLDFILE } from std.io;
import { String, stringOf, bytes } from std.text;
import { Buffer, bufferNew, bufferBytes } from std.mem;

func mk(path: cstring): File {
    let f: File? = createFile(path);
    if (f != null) {
        return f;
    }
    assert(false, "create");
    return mk(path);
}

func main(): i32 {
    let data: String = stringOf("hello");
    let w: i32 = writeBytes(mk("temp-file.txt"), bytes(data));
    println($"wrote {w}");
    let g: File? = openFile("temp-file.txt", MODE_OLDFILE);
    if (g == null) {
        println("open failed");
        return 1;
    }
    let buf: Buffer? = bufferNew(16);
    if (buf == null) {
        return 1;
    }
    let got: i32 = readFile(g, borrow bufferBytes(buf));
    println($"read {got}");
    return 0;
}
"#;
    let scratch = ScratchDir::new(tag);
    let source = write_scratch_file(tag, &scratch, "main.clo", program);
    let build = Build { sources: vec![source], c_files: Vec::new() };
    let legs: Vec<Leg> = active_legs(tag)
        .into_iter()
        .filter(|leg| !matches!(leg, Leg::HostedAmiga13))
        .collect();
    assert_build_on_legs(tag, &scratch, &build, Expect::Output("wrote 5\nread 5\n"), &legs);
}

/// A temporary made by an `if` condition inside a loop is released right
/// after the condition is tested, so it is gone before `break` leaves the
/// loop and releases the body's local.
#[test]
fn should_release_the_condition_temporary_before_break_when_a_loop_body_breaks() {
    let program = r#"module Probe.Main;

import { println } from std.io;
import { Tok, tok, idOf } from Probe.Tok;

func main(): i32 {
    let i: u8 = 0;
    while (true) {
        let t: Tok = tok(i);
        if (idOf(tok(i + 50)) == 51) {
            break;
        }
        i = i + 1;
    }
    println("end");
    return 0;
}
"#;
    assert_tok_program(
        "release-before-break",
        program,
        Expect::Output("drop 50\ndrop 0\ndrop 51\ndrop 1\nend\n"),
    );
}

/// Temporaries made by an `if` condition, a `switch` scrutinee, or an
/// `else if` condition are released right after it is evaluated, before the
/// chosen body runs.
#[test]
fn should_release_condition_temporaries_before_the_body_when_an_if_or_switch_tests() {
    let program = sequence_program(
        &[],
        "import { tok, idOf } from Probe.Tok;\n",
        r#"
    if (idOf(tok(3)) == 3) {
        println("body");
    }
    println("after");
    switch (idOf(tok(4))) {
        case 4:
            println("four");
            break;
        default:
            println("other");
    }
    if (idOf(tok(5)) == 0) {
        println("a");
    } else if (idOf(tok(6)) == 6) {
        println("b");
    }
"#,
    );
    assert_tok_program(
        "release-if-switch-condition",
        &program,
        Expect::Output("drop 3\nbody\nafter\ndrop 4\nfour\ndrop 5\ndrop 6\nb\n"),
    );
}

/// Temporaries made by a `while` or `do`/`while` condition, a `for` init
/// clause, a `for` condition, or a `for` step are released right after each
/// evaluation: before the body runs, before the next test, and before the
/// loop ends.
#[test]
fn should_release_loop_condition_and_step_temporaries_after_each_evaluation() {
    let program = sequence_program(
        &[],
        "import { tok, idOf } from Probe.Tok;\n",
        r#"
    let i: u8 = 0;
    while (idOf(tok(i)) < 2) {
        println($"body {i}");
        i = i + 1;
    }
    println("after");
    let j: u8 = 0;
    do {
        println($"do {j}");
        j = j + 1;
    } while (idOf(tok(j)) < 2);
    for (let k: u8 = idOf(tok(10)); idOf(tok(k)) < 12; k = k + idOf(tok(1))) {
        println($"for {k}");
    }
"#,
    );
    assert_tok_program(
        "release-loop-condition",
        &program,
        Expect::Output(concat!(
            "drop 0\nbody 0\ndrop 1\nbody 1\ndrop 2\nafter\n",
            "do 0\ndrop 1\ndo 1\ndrop 2\n",
            "drop 10\ndrop 10\nfor 10\ndrop 1\ndrop 11\nfor 11\ndrop 1\ndrop 12\n",
        )),
    );
}

/// A `return` releases its value's temporaries once the value is stored,
/// before the function's `defer` blocks and locals run in reverse
/// registration order; a statement inside a `defer` block releases its own
/// temporaries at its end.
#[test]
fn should_release_return_and_defer_temporaries_at_the_end_of_their_own_statement() {
    let program = sequence_program(
        &[],
        r#"
import { Tok, tok, idOf } from Probe.Tok;

func f(): u8 {
    let t: Tok = tok(1);
    defer {
        println("defer");
    }
    return idOf(tok(2));
}

func g(): void {
    defer {
        let z: u8 = idOf(tok(9));
        println("in defer");
    }
    println("body");
}
"#,
        r#"
    println($"{f()}");
    g();
"#,
    );
    assert_tok_program(
        "release-return-defer",
        &program,
        Expect::Output("drop 2\ndefer\ndrop 1\n2\nbody\ndrop 9\nin defer\n"),
    );
}

/// An element loop over the bytes of a temporary string keeps the string
/// alive for the whole loop and releases it once, after the loop.
#[test]
fn should_keep_the_temporary_iterable_alive_for_the_whole_element_loop() {
    let program = sequence_program(
        &[],
        "import { stringOf, bytes } from std.text;\n",
        r#"
    for (b in bytes(stringOf("hi"))) {
        println($"{b}");
    }
    println("after");
"#,
    );
    assert_program("release-element-loop-string", &program, "104\n105\nafter\n");
}

/// `printBytes(c)` prints the bytes of a zero-terminated text as decimal
/// values on one line, separated by single spaces. The standard library has
/// no helper that turns a `cstring` into a `str`, so it walks the text
/// through a raw pointer.
const PRINT_BYTES: &str = r#"
func printBytes(c: cstring): void {
    let i: usize = 0;
    let b: u8 = 0;
    unsafe {
        b = *(raw u8(c) + i);
    }
    while (b != 0) {
        if (i > 0) {
            print(" ");
        }
        print($"{b}");
        i = i + 1;
        unsafe {
            b = *(raw u8(c) + i);
        }
    }
    println("");
}
"#;

/// A statement that keeps a view of a temporary string past its own end —
/// by binding it, assigning it in an inner block, passing it through a
/// function value, storing it in a struct field, an array element, a
/// growable array, or through a raw pointer, passing it to a `take`
/// parameter, returning it inside a value, lending a growable array writably
/// to a call that keeps it, or assigning it in a `for` step — keeps the
/// string alive while the view is read. Each read sees the text, and the
/// program reads no released memory and leaks nothing.
#[test]
fn should_keep_the_owner_alive_when_a_statement_keeps_a_view_of_a_temporary() {
    let print_bytes_text = format!("import {{ print }} from std.io;\nimport {{ stringOf, toCString }} from std.text;\n\nstruct H {{\n    c: cstring;\n}}\n{PRINT_BYTES}");
    let print_bytes_array = format!("import {{ print }} from std.io;\nimport {{ stringOf, toCString }} from std.text;\nimport {{ Array, arrayNew, push, get }} from std.mem;\n{PRINT_BYTES}");
    let parts: [(&str, &[Helper], &str, &str, &str); 13] = [
        (
            "keep-owner-let",
            &[],
            "import { stringOf, bytes } from std.text;\n",
            r#"
    let d: u8[] = bytes(stringOf("hello"));
    println($"{d[0]}");
"#,
            "104\n",
        ),
        (
            "keep-owner-inner-assign",
            &[],
            "import { stringOf, bytes } from std.text;\n",
            r#"
    let w: u8[] = bytes(stringOf("hi"));
    {
        w = bytes(stringOf("bye"));
    }
    println($"{w[0]}");
"#,
            "98\n",
        ),
        (
            "keep-owner-function-value",
            &[],
            r#"
import { stringOf, bytes } from std.text;

func same(x: u8[]): u8[] {
    return x;
}
"#,
            r#"
    let f: func(u8[]): u8[] = same;
    let v: u8[] = f(bytes(stringOf("xq")));
    println($"{v[0]}");
"#,
            "120\n",
        ),
        (
            "keep-owner-inner-let",
            &[],
            "import { stringOf, bytes } from std.text;\n",
            r#"
    let outer: u8[] = bytes(stringOf("a"));
    {
        let d2: u8[] = bytes(stringOf("xy"));
        outer = d2;
    }
    println($"{outer[0]}");
"#,
            "120\n",
        ),
        (
            "keep-owner-cstring",
            &[],
            &print_bytes_text,
            r#"
    let a: cstring = toCString(stringOf("alpha"));
    let h: H = H { c: toCString(stringOf("alpha")) };
    let cs: cstring[2] = [toCString(stringOf("alpha")), toCString(stringOf("beta"))];
    printBytes(a);
    printBytes(h.c);
    printBytes(cs[0]);
    printBytes(cs[1]);
"#,
            "97 108 112 104 97\n97 108 112 104 97\n97 108 112 104 97\n98 101 116 97\n",
        ),
        (
            "keep-owner-cstring-push",
            &[],
            &print_bytes_array,
            r#"
    let xs: Array<cstring> = arrayNew<cstring>();
    xs.push(take toCString(stringOf("r")));
    printBytes(get(xs, 0)[0]);
"#,
            "114\n",
        ),
        (
            "keep-owner-writable-lend",
            &[Helper::View],
            r#"
import { stringOf } from std.text;
import { Array, arrayNew, push, get } from std.mem;

func add(borrow xs: Array<str>, v: str): void {
    xs.push(v);
}
"#,
            r#"
    let xs: Array<str> = arrayNew<str>();
    add(borrow xs, view(stringOf("hello")));
    println("after");
    println(xs.get(0)[0]);
"#,
            "after\nhello\n",
        ),
        (
            "keep-owner-take-condition",
            &[Helper::View],
            r#"
import { stringOf } from std.text;
import { Array, arrayNew, push, get } from std.mem;

func pushed(borrow xs: Array<str>, take v: str): bool {
    xs.push(v);
    return true;
}
"#,
            r#"
    let ys: Array<str> = arrayNew<str>();
    if (pushed(borrow ys, view(stringOf("hello")))) {
        println("body");
    }
    println(ys.get(0)[0]);
"#,
            "body\nhello\n",
        ),
        (
            "keep-owner-returned-array",
            &[Helper::View],
            r#"
import { stringOf } from std.text;
import { Array, arrayNew, push, get } from std.mem;

func one(v: str): Array<str> {
    let xs: Array<str> = arrayNew<str>();
    xs.push(v);
    return xs;
}
"#,
            r#"
    let ys: Array<str> = one(view(stringOf("hello")));
    println("after");
    println(ys.get(0)[0]);
"#,
            "after\nhello\n",
        ),
        (
            "keep-owner-raw-store",
            &[Helper::View],
            "import { stringOf } from std.text;\n",
            r#"
    let v: str = "init";
    let p: raw str = unsafe &v;
    unsafe {
        *p = view(stringOf("hello"));
    }
    println(v);
"#,
            "hello\n",
        ),
        (
            "keep-owner-raw-argument",
            &[Helper::View],
            r#"
import { stringOf } from std.text;

func st(p: raw str, v: str): void {
    unsafe {
        *p = v;
    }
}
"#,
            r#"
    let w: str = "init";
    let q: raw str = unsafe &w;
    st(q, view(stringOf("hello")));
    println(w);
"#,
            "hello\n",
        ),
        (
            "keep-owner-for-step",
            &[Helper::View],
            "import { stringOf } from std.text;\n",
            r#"
    let u: str = "init";
    for (let i: i32 = 0; i < 3; u = view(stringOf($"s{i}"))) {
        println(u);
        i = i + 1;
    }
    println(u);
"#,
            "init\ns1\ns2\ns3\n",
        ),
        (
            "keep-owner-iterable-lend",
            &[Helper::View],
            r#"
import { stringOf } from std.text;
import { Array, arrayNew, push, get } from std.mem;

func pushGet(borrow xs: Array<str>, v: str): i32[2] {
    xs.push(v);
    return [1, 2];
}
"#,
            r#"
    let outer: Array<str> = arrayNew<str>();
    for (x in pushGet(borrow outer, view(stringOf("a")))) {
        println($"{x}");
    }
    println(outer.get(0)[0]);
"#,
            "1\n2\na\n",
        ),
    ];
    let failed: Vec<&str> = parts
        .iter()
        .filter_map(|&(tag, helpers, declarations, body, expected)| {
            failed_part(tag, || assert_program(tag, &sequence_program(helpers, declarations, body), expected))
        })
        .collect();
    assert_no_failed_parts("keep-owner", &failed);
}

/// A view stored past its statement inside a loop, whose backing string is
/// converted from a call result that itself has temporary arguments, would
/// outlive that string. The program is rejected with one `E10030` and no C
/// is written, whether the view goes into a local declared before the loop,
/// an array element read after the loop, or a local bound inside the loop
/// and copied out.
#[test]
fn should_reject_a_loop_carried_view_when_its_string_is_made_from_a_call_with_temporaries() {
    let parts = [
        (
            "reject-loop-view-local",
            r#"
    let u: str = "init";
    let i: i32 = 0;
    while (i < 2) {
        u = stringOf($"m{i}");
        i = i + 1;
    }
    println(u);
"#,
        ),
        (
            "reject-loop-view-element",
            r#"
    let ys: str[2] = ["a", "b"];
    let i: i32 = 0;
    while (i < 2) {
        ys[i] = stringOf($"n{i}");
        i = i + 1;
    }
    println(ys[0]);
"#,
        ),
        (
            "reject-loop-view-copied",
            r#"
    let w: str = "init";
    let i: i32 = 0;
    while (i < 2) {
        let v: str = stringOf($"n{i}");
        if (i == 0) {
            w = v;
        }
        i = i + 1;
    }
    println(w);
"#,
        ),
    ];
    let failed: Vec<&str> = parts
        .iter()
        .filter_map(|&(tag, body)| {
            failed_part(tag, || {
                assert_rejected(
                    tag,
                    &sequence_program(&[], "import { stringOf } from std.text;\n", body),
                    "E10030",
                    "borrow of a compiler-generated owner does not live long enough",
                )
            })
        })
        .collect();
    assert_no_failed_parts("reject-loop-view", &failed);
}

/// A temporary made in a loop body statement is released at the end of that
/// statement on every iteration.
#[test]
fn should_release_the_temporary_on_every_iteration_when_a_loop_body_statement_makes_one() {
    let program = sequence_program(
        &[],
        "import { tok, idOf } from Probe.Tok;\n",
        r#"
    let i: u8 = 0;
    while (i < 2) {
        println($"{idOf(tok(i))}");
        i = i + 1;
    }
    println("end");
"#,
    );
    assert_tok_program("release-each-iteration", &program, Expect::Output("0\ndrop 0\n1\ndrop 1\nend\n"));
}

/// A skipped `&&` right operand or `?:` arm makes no temporary, so nothing is
/// released and no release line is printed.
#[test]
fn should_make_no_temporary_when_a_short_circuit_or_conditional_skips_the_operand() {
    let program = sequence_program(
        &[],
        "import { tok, idOf } from Probe.Tok;\n",
        r#"
    let r: bool = false && idOf(tok(1)) == 1;
    println($"{r}");
    let q: u8 = true ? 7 : idOf(tok(2));
    println($"{q}");
"#,
    );
    assert_tok_program("release-skipped-operand", &program, Expect::Output("false\n7\n"));
}

/// A returned view that derives through a named local array is rejected
/// with one `E10035` that names that local, no diagnostic shows a
/// compiler-generated spelling, and no C is written.
#[test]
fn should_name_the_user_local_when_a_returned_view_derives_through_it() {
    let program = sequence_program(
        &[],
        r#"
import { String, stringOf } from std.text;

struct Box {
    v: String;
}

func mk(s: str): Box {
    return Box { v: stringOf(s) };
}

func f(x: str): str {
    let ys: str[1] = [x];
    ys[0] = mk("xy").v;
    return ys[0];
}
"#,
        r#"
    println(f("q"));
"#,
    );
    assert_rejected("return-view-local-name", &program, "E10035", "cannot return a view of local 'ys'");
}

/// `two()` returns two fresh handles; an element loop over it owns them as a
/// temporary iterable.
const TWO_TOKS: &str = r#"
func two(): Tok[2] {
    return [tok(1), tok(2)];
}
"#;

/// `wrap2(v)` returns two copies of the view `v`; an element loop over a
/// call with a temporary string argument keeps that string alive.
const WRAP2: &str = r#"
func wrap2(v: str): str[2] {
    return [v, v];
}
"#;

/// An element loop's temporary iterable lives as long as the loop statement:
/// `continue` keeps it, and it is released once, its elements first to last,
/// when control leaves the loop — at the loop's end, on `break`, and on
/// `return` after the body's `defer` has run. An inner loop's exit releases
/// only its own iterable, never the enclosing loop's.
#[test]
fn should_keep_the_iterable_until_control_leaves_the_element_loop() {
    let tok_import = "import { Tok, tok, idOf } from Probe.Tok;\n";
    let continue_toks = format!("{tok_import}{TWO_TOKS}");
    let return_toks = format!(
        "{tok_import}{TWO_TOKS}{}",
        r#"
func f(): u8 {
    for (borrow t in two()) {
        defer {
            println($"defer {idOf(t)}");
        }
        return idOf(t);
    }
    return 0;
}
"#
    );
    let view_import = "import { stringOf } from std.text;\n";
    let continue_views = format!("{view_import}{WRAP2}");
    let return_views = format!(
        "{view_import}{WRAP2}{}",
        r#"
func g(): i32 {
    for (e in wrap2(view(stringOf("hello")))) {
        defer {
            println(e);
        }
        return 1;
    }
    return 0;
}
"#
    );
    let nested = format!("{tok_import}{view_import}{TWO_TOKS}{WRAP2}");
    let tok_module: &[(&str, &str)] = &[("tok.clo", TOK_MODULE)];
    let parts: [(&str, &[Helper], &str, &[(&str, &str)], &str, &str); 6] = [
        (
            "iterable-continue",
            &[],
            &continue_toks,
            tok_module,
            r#"
    let n: i32 = 0;
    for (borrow t in two()) {
        n = n + 1;
        if (n == 1) {
            continue;
        }
        println($"use {idOf(t)}");
    }
    println("end");
"#,
            "use 2\ndrop 1\ndrop 2\nend\n",
        ),
        (
            "iterable-return-defer",
            &[],
            &return_toks,
            tok_module,
            r#"
    println($"{f()}");
"#,
            "defer 1\ndrop 1\ndrop 2\n1\n",
        ),
        (
            "iterable-break",
            &[],
            &continue_toks,
            tok_module,
            r#"
    for (borrow t in two()) {
        if (idOf(t) == 1) {
            break;
        }
    }
    println("end");
"#,
            "drop 1\ndrop 2\nend\n",
        ),
        (
            "iterable-view-continue",
            &[Helper::View],
            &continue_views,
            &[],
            r#"
    let n: i32 = 0;
    for (e in wrap2(view(stringOf("hello")))) {
        n = n + 1;
        if (n == 1) {
            continue;
        }
        println(e);
    }
    println("end");
"#,
            "hello\nend\n",
        ),
        (
            "iterable-view-return-defer",
            &[Helper::View],
            &return_views,
            &[],
            r#"
    println($"{g()}");
"#,
            "hello\n1\n",
        ),
        (
            "iterable-nested-exit",
            &[Helper::View],
            &nested,
            tok_module,
            r#"
    for (e in wrap2(view(stringOf("ab")))) {
        for (borrow t in two()) {
            if (idOf(t) == 1) {
                continue;
            }
            break;
        }
        println(e);
    }
"#,
            "drop 1\ndrop 2\nab\ndrop 1\ndrop 2\nab\n",
        ),
    ];
    let failed: Vec<&str> = parts
        .iter()
        .filter_map(|&(tag, helpers, declarations, modules, body, expected)| {
            failed_part(tag, || {
                assert_probe_program(
                    tag,
                    &sequence_program(helpers, declarations, body),
                    modules,
                    Expect::Output(expected),
                )
            })
        })
        .collect();
    assert_no_failed_parts("element-loop-iterable", &failed);
}

// ---------------------------------------------------------------------------
// Owners a callee can still reach after the statement
// ---------------------------------------------------------------------------

/// A call through a callable type parameter may reach a closure that stores
/// the view it is handed in a `borrow` capture, so the view's owner lives on
/// past the call: the second call reads the first view.
#[test]
fn should_keep_the_owner_alive_when_a_generic_callable_may_store_the_view() {
    assert_program(
        "generic-callable-keeps-owner",
        r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf } from std.text;

func view(s: String): str {
    return s;
}

func applyTwice<F: func(str): void>(f: F): void {
    f(view(stringOf("first")));
    f(view(stringOf("second")));
}

func main(): i32 {
    let outer: str = "init";
    applyTwice([borrow outer] (s: str) => {
        println(outer);
        outer = s;
    });
    return 0;
}
"#,
        "init\nfirst\n",
    );
}

/// A `raw` pointer inside a struct or fixed-array argument lets the callee
/// store the view it is lent, so the view's owner lives on past the call.
#[test]
fn should_keep_the_owner_alive_when_a_struct_or_array_argument_holds_a_raw_pointer() {
    assert_program(
        "nested-raw-keeps-owner",
        r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf } from std.text;

struct W {
    p: raw str;
}

func view(s: String): str {
    return s;
}

func st(w: W, v: str): void {
    unsafe {
        *w.p = v;
    }
}

func sa(ps: raw str[1], v: str): void {
    unsafe {
        *ps[0] = v;
    }
}

func main(): i32 {
    let target: str = "init";
    let w: W = W { p: unsafe &target };
    st(w, view(stringOf("hello")));
    println("after");
    println(target);
    let t2: str = "init";
    let ps: raw str[1] = [unsafe &t2];
    sa(ps, view(stringOf("arr")));
    println(t2);
    return 0;
}
"#,
        "after\nhello\narr\n",
    );
}

/// When the function takes the address of a view, a callee may store a lent
/// view through a pointer the call does not pass, so the owner lives on.
#[test]
fn should_keep_the_owner_alive_when_the_function_takes_the_address_of_a_view() {
    assert_program(
        "address-taken-view-keeps-owner",
        r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf } from std.text;

let gp: raw str = unsafe raw str(0);

func view(s: String): str {
    return s;
}

func st(v: str): void {
    unsafe {
        *gp = v;
    }
}

func main(): i32 {
    let w: str = "init";
    unsafe {
        gp = &w;
    }
    st(view(stringOf("hello")));
    println(w);
    return 0;
}
"#,
        "hello\n",
    );
}

/// The address of a `borrow` element may outlive the loop, so the
/// iterable's owner lives on past it.
#[test]
fn should_keep_the_iterable_owner_alive_when_the_body_takes_an_element_address() {
    assert_program(
        "element-address-keeps-iterable",
        r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf, bytes } from std.text;

func main(): i32 {
    let p: raw u8 = unsafe raw u8(0);
    let v: u8 = 0;
    for (borrow b in bytes(stringOf("hi"))) {
        p = unsafe &b;
    }
    unsafe {
        v = *p;
    }
    println($"{v}");
    return 0;
}
"#,
        "105\n",
    );
}

/// An inner loop whose condition releases a temporary after each evaluation
/// keeps every enclosing loop intact: each outer form runs its body and ends.
#[test]
fn should_run_every_enclosing_loop_when_an_inner_loop_condition_releases_a_temporary() {
    assert_program(
        "nested-draining-loops",
        r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf } from std.text;

func lenOf(s: String): i32 {
    return i32(len(s));
}

func main(): i32 {
    let n: i32 = 0;
    let k: i32 = 0;
    while (k < 2) {
        let i: i32 = 0;
        while (i < 3 && lenOf(stringOf("ab")) == 2) {
            i = i + 1;
            n = n + 1;
        }
        k = k + 1;
    }
    println($"while {n}");
    n = 0;
    for (let m: i32 = 0; m < 2; m = m + 1) {
        let i: i32 = 0;
        while (lenOf(stringOf("ab")) > i) {
            i = i + 1;
            n = n + 1;
        }
    }
    println($"for {n}");
    n = 0;
    let xs: i32[2] = [1, 2];
    for (x in xs) {
        let i: i32 = 0;
        while (lenOf(stringOf("ab")) > i) {
            i = i + 1;
            if (i == 1) {
                continue;
            }
            n = n + x;
        }
        if (x == 1) {
            continue;
        }
        n = n + 100;
    }
    println($"in {n}");
    n = 0;
    let d: i32 = 0;
    do {
        let i: i32 = 0;
        while (lenOf(stringOf("ab")) > i) {
            i = i + 1;
            n = n + 1;
        }
        d = d + 1;
    } while (d < 2);
    println($"do {n}");
    return 0;
}
"#,
        "while 6\nfor 4\nin 103\ndo 4\n",
    );
}

/// A pointer into a view's bytes, stored through a pointer to storage that
/// holds a `raw` field, keeps the view's owner alive past the call.
#[test]
fn should_keep_the_owner_alive_when_a_callee_stores_a_pointer_into_the_view() {
    assert_program(
        "stored-byte-pointer-keeps-owner",
        r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf, toCString } from std.text;

struct PB {
    p: raw u8;
}

let gpp: raw PB = unsafe raw PB(0);

func view(s: String): str {
    return s;
}

func st(v: str): void {
    unsafe {
        (*gpp).p = raw u8(toCString(v));
    }
}

func main(): i32 {
    let pb: PB = PB { p: unsafe raw u8(0) };
    let b: u8 = 0;
    unsafe {
        gpp = &pb;
    }
    st(view(stringOf("hello")));
    println("after");
    unsafe {
        b = *pb.p;
    }
    println($"{b}");
    return 0;
}
"#,
        "after\n104\n",
    );
}

/// A pointer to view storage made in one function and written through in
/// another keeps the written view's owner alive: a pointer a helper stores
/// in a module global, an address `main` takes before another function's
/// call, and an address a helper returns.
#[test]
fn should_keep_the_owner_alive_when_another_function_made_the_pointer() {
    let parts: [(&str, &str, &str); 3] = [
        (
            "pointer-from-setter",
            r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf } from std.text;
import { Array, arrayNew } from std.mem;

let gpa: raw Array<str> = unsafe raw Array<str>(0);

func view(s: String): str {
    return s;
}

func aim(borrow xs: Array<str>): void {
    unsafe {
        gpa = &xs;
    }
}

func st(v: str): void {
    unsafe {
        (*gpa).push(v);
    }
}

func main(): i32 {
    let xs: Array<str> = arrayNew<str>();
    aim(borrow xs);
    st(view(stringOf("hello")));
    println("after");
    println(xs.get(0)[0]);
    return 0;
}
"#,
            "after\nhello\n",
        ),
        (
            "pointer-across-functions",
            r#"module Probe.Main;

import { println } from std.io;
import { String, stringOf } from std.text;

let gp: raw str = unsafe raw str(0);

func view(s: String): str {
    return s;
}

func st(v: str): void {
    unsafe {
        *gp = v;
    }
}

func work(): void {
    st(view(stringOf("hello")));
    unsafe {
        println(*gp);
    }
}

func main(): i32 {
    let target: str = "init";
    unsafe {
        gp = &target;
    }
    work();
    return 0;
}
"#,
            "hello\n",
        ),
        (
            "pointer-returned",
            r#"module Probe.Main;

import { println } from std.io;
import { slice } from std.mem;
import { String, stringOf } from std.text;

let gp: raw str = unsafe raw str(0);

func view(s: String): str {
    return s;
}

func addrOf(borrow a: str[]): raw str {
    return unsafe &a[1];
}

func st(v: str): void {
    unsafe {
        *gp = v;
    }
}

func main(): i32 {
    let arr: str[2] = ["a", "b"];
    gp = addrOf(borrow slice(arr, 0, 2));
    st(view(stringOf("hello")));
    println(arr[1]);
    return 0;
}
"#,
            "hello\n",
        ),
    ];
    let failed: Vec<&str> = parts
        .iter()
        .filter_map(|(tag, program, expected)| failed_part(tag, || assert_program(tag, program, expected)))
        .collect();
    assert_no_failed_parts("pointer-from-elsewhere", &failed);
}

/// An inner loop whose condition makes and releases a handle runs inside a
/// structured outer loop and releases each handle once per evaluation.
#[test]
fn should_release_each_condition_handle_once_when_an_inner_loop_tests_a_fresh_handle() {
    let program = format!(
        r#"module Probe.Main;

import {{ println }} from std.io;
import {{ Tok, tok, idOf }} from Probe.Tok;

func main(): i32 {{
    let k: i32 = 0;
    while (k < 2) {{
        let j: u8 = 0;
        while (idOf(tok(j)) < 2) {{
            j = j + 1;
        }}
        k = k + 1;
    }}
    println("end");
    return 0;
}}
"#
    );
    assert_tok_program(
        "nested-handle-condition",
        &program,
        Expect::Output("drop 0\ndrop 1\ndrop 2\ndrop 0\ndrop 1\ndrop 2\nend\n"),
    );
}

// ---------------------------------------------------------------------------
// Module initializers
// ---------------------------------------------------------------------------

/// A module-level initializer runs before `main` and follows the same
/// evaluation order as any other expression: its call arguments run left to
/// right, so the digits of `three` show the first `next` call before the
/// second.
#[test]
fn should_evaluate_arguments_left_to_right_when_a_module_initializer_calls_with_effects() {
    let program = sequence_program(
        &[Helper::Next, Helper::Three],
        "let g: i32 = three(next(), next(), 0);\n",
        r#"
    println($"{g}");
"#,
    );
    assert_probe_program("init-call-arguments", &program, &[], Expect::Output("120\n"));
}

/// A plain global read as an argument of a module initializer takes its
/// value at its own position: a later argument that updates the global does
/// not change the earlier read.
#[test]
fn should_read_a_plain_global_at_its_position_when_a_later_initializer_argument_updates_it() {
    let program = sequence_program(
        &[Helper::Next, Helper::Three],
        "let h: i32 = three(counter + 0, next(), 0);\n",
        r#"
    println($"{h}");
"#,
    );
    assert_probe_program("init-plain-read", &program, &[], Expect::Output("10\n"));
}

/// A temporary handle made inside a module initializer lives to the end of
/// that initializer, like a temporary of any statement: it is released after
/// its global is stored and before the next initializer runs.
#[test]
fn should_release_the_temporary_before_the_next_initializer_when_a_module_initializer_makes_one() {
    let program = sequence_program(
        &[Helper::Say],
        r#"
import { tok, idOf } from Probe.Tok;

let a: u8 = idOf(tok(1));
let b: i32 = say(9);
"#,
        r#"
    println($"main {a} {b}");
"#,
    );
    assert_tok_program("init-temporary-release", &program, Expect::Output("drop 1\nsay 9\nmain 1 9\n"));
}

/// A postfix update read by a module initializer yields the old value and
/// stores the new one, wrapping at the `i32` limit without a signed overflow
/// in the emitted C, so the sanitizer build reports nothing.
#[test]
fn should_yield_the_old_value_and_wrap_when_a_module_initializer_reads_an_update() {
    let program = sequence_program(
        &[],
        r#"
let a: i32 = 2147483647;
let b: i32 = a++;
"#,
        r#"
    println($"{b} {a}");
"#,
    );
    assert_program("init-update-wrap", &program, "2147483647 -2147483648\n");
}

/// The chosen arm of a conditional in a module initializer evaluates its
/// call arguments left to right, the same as in any other expression.
#[test]
fn should_evaluate_arguments_in_order_when_a_module_initializer_call_is_a_conditional_arm() {
    let program = sequence_program(
        &[Helper::Next, Helper::Three],
        r#"
let flag: bool = true;
let q: i32 = flag ? three(next(), next(), 0) : 0;
"#,
        r#"
    println($"{q}");
"#,
    );
    assert_probe_program("init-guarded-arguments", &program, &[], Expect::Output("120\n"));
}

/// A fixed-array literal in a module initializer evaluates its elements left
/// to right, as it does in a function body: a plain global read between two
/// calls takes its value at its own position.
#[test]
fn should_read_each_array_element_at_its_position_when_a_module_initializer_literal_has_effects() {
    let program = sequence_program(
        &[Helper::Next],
        "let g: i32[3] = [next(), counter, next()];\n",
        r#"
    println($"{g[0]} {g[1]} {g[2]}");
"#,
    );
    assert_probe_program("init-array-elements", &program, &[], Expect::Output("1 1 2\n"));
}

/// The rows of a nested array literal in a module initializer are one run of
/// elements in source order: a read in the first row happens before the
/// second row's call.
#[test]
fn should_read_each_nested_row_element_at_its_position_when_a_module_initializer_literal_has_effects() {
    let program = sequence_program(
        &[Helper::Next],
        "let m: i32[2][2] = [[next(), counter], [next(), counter]];\n",
        r#"
    println($"{m[0][0]} {m[0][1]} {m[1][0]} {m[1][1]}");
"#,
    );
    assert_probe_program("init-nested-rows", &program, &[], Expect::Output("1 1 2 2\n"));
}

/// The struct elements of an array literal in a module initializer evaluate
/// their fields in source order, element after element: the first element's
/// read happens before the second element's call.
#[test]
fn should_evaluate_struct_elements_in_order_when_a_module_initializer_array_holds_literals() {
    let program = sequence_program(
        &[Helper::Next],
        r#"
struct P {
    a: i32;
    b: i32;
}

let ps: P[2] = [P { a: next(), b: counter }, P { a: next(), b: counter }];
"#,
        r#"
    println($"{ps[0].a} {ps[0].b} {ps[1].a} {ps[1].b}");
"#,
    );
    assert_probe_program("init-struct-elements", &program, &[], Expect::Output("1 1 2 2\n"));
}

/// The struct elements of an array literal in a module initializer evaluate
/// their fields in source order, element after element: the second
/// element's read of the global happens after the first element's call.
#[test]
fn should_evaluate_each_struct_element_after_the_previous_one_when_a_module_initializer_array_reads_and_calls() {
    let program = sequence_program(
        &[Helper::Next],
        r#"
struct P {
    a: i32;
    b: i32;
}

let ps: P[2] = [P { a: counter, b: next() }, P { a: counter, b: next() }];
"#,
        r#"
    println($"{ps[0].a} {ps[0].b} {ps[1].a} {ps[1].b}");
"#,
    );
    assert_probe_program("init-struct-elements-read", &program, &[], Expect::Output("0 1 1 2\n"));
}

/// A program whose own code keeps a pointer into a view's bytes keeps every
/// module initializer's temporaries until module initialization ends, as a
/// function body keeps a call's temporaries until it returns: a later
/// initializer reads the string through the kept pointer.
#[test]
fn should_keep_initializer_temporaries_alive_when_the_program_keeps_a_pointer_into_a_view() {
    let program = sequence_program(
        &[Helper::View],
        r#"
import { stringOf, toCString } from std.text;

let gp: raw u8 = raw u8(0);

func stash(v: str): i32 {
    unsafe {
        gp = raw u8(toCString(v));
    }
    return 1;
}

func peek(): u8 {
    let v: u8 = 0;
    if (usize(gp) != 0) {
        unsafe {
            v = *gp;
        }
    }
    return v;
}

let n: i32 = stash(view(stringOf("held")));
let c: u8 = peek();
"#,
        r#"
    println($"{n} {c}");
"#,
    );
    assert_probe_program("init-kept-view-pointer", &program, &[], Expect::Output("1 104\n"));
}

/// A program whose own code keeps a pointer into a `String`'s storage keeps
/// the temporaries of every module initializer until module initialization
/// ends, and of every statement until its function returns: the pointer the
/// initializer kept and the one the function body kept both read live
/// storage of the same shape.
#[test]
fn should_keep_temporaries_alive_when_the_program_keeps_a_pointer_into_a_string() {
    let program = sequence_program(
        &[],
        r#"
import { String, stringOf } from std.text;

let gp: raw u8 = raw u8(0);

func keep(s: String): i32 {
    unsafe {
        gp = raw u8(s);
    }
    return 1;
}

func peek(): u8 {
    let v: u8 = 0;
    if (usize(gp) != 0) {
        unsafe {
            v = *gp;
        }
    }
    return v;
}

let n: i32 = keep(stringOf("hello"));
let m: u8 = peek();
"#,
        r#"
    let k: i32 = keep(stringOf("hello"));
    let same: bool = m == peek();
    println($"{n} {k} {same}");
"#,
    );
    assert_probe_program("init-kept-string-pointer", &program, &[], Expect::Output("1 1 true\n"));
}

/// A field read through a pointer in a module initializer's array literal
/// takes its value at its own position, before a later element's call
/// changes the storage the pointer reaches.
#[test]
fn should_read_through_a_pointer_at_its_position_when_a_later_initializer_element_writes_the_target() {
    let program = sequence_program(
        &[],
        r#"
struct G {
    a: i32;
}

let g: G = G { a: 1 };

func getp(): raw G {
    return unsafe &g;
}

func bump(): i32 {
    g.a = 10;
    return 0;
}

let r: i32[2] = [unsafe getp().a, bump()];
"#,
        r#"
    println($"{r[0]} {r[1]} {g.a}");
"#,
    );
    assert_probe_program("init-pointer-element", &program, &[], Expect::Output("1 0 10\n"));
}

/// An effect in an earlier field or element of a module initializer's
/// literal runs before a later field's or element's runtime check, so its
/// output appears before the fault, as in a function body; fields written in
/// an order that differs from the declaration run in the written order.
#[test]
fn should_run_an_earlier_effect_before_a_later_check_when_a_module_initializer_literal_faults() {
    let structs = r#"
struct Q {
    xs: i32[2];
    k: i32;
}

struct Q3 {
    a: i32;
    b: i32;
    xs: i32[2];
}

struct P {
    a: i32;
    b: i32;
}
"#;
    let cases = [
        ("init-check-element-index", "let arr: i32[2] = [1, 2];\nlet kk: i32 = 5;\nlet q: Q = Q { xs: [say(1), arr[kk]], k: 1 };\n", "q.k", "E11211"),
        ("init-check-field-index", "let arr: i32[2] = [1, 2];\nlet kk: i32 = 5;\nlet q: Q3 = Q3 { a: say(1), b: arr[kk], xs: [0, 0] };\n", "q.a", "E11211"),
        ("init-check-element-division", "let zz: i32 = 0;\nlet q: Q = Q { xs: [say(1), 100 / zz], k: 1 };\n", "q.k", "E11210"),
        ("init-check-field-division", "let zz: i32 = 0;\nlet q: Q3 = Q3 { a: say(1), b: 100 / zz, xs: [0, 0] };\n", "q.a", "E11210"),
        ("init-check-later-field", "let arr: i32[2] = [1, 2];\nlet kk: i32 = 5;\nlet q: Q = Q { xs: [say(1), 2], k: arr[kk] };\n", "q.k", "E11211"),
        ("init-check-reordered-fields", "let arr: i32[2] = [1, 2];\nlet kk: i32 = 5;\nlet q: P = P { b: say(1), a: arr[kk] };\n", "q.a", "E11211"),
    ];
    let mut failed = Vec::new();
    for (tag, declaration, read, code) in cases {
        let declarations = format!("{structs}\n{declaration}");
        let body = format!("    println($\"{{{read}}}\");\n");
        let program = sequence_program(&[Helper::Say], &declarations, &body);
        failed.extend(failed_part(tag, || {
            assert_probe_program(tag, &program, &[], Expect::Fault { stdout: "say 1\n", code })
        }));
    }
    assert_no_failed_parts("init-check-order", &failed);
}

/// A struct literal argument of a module initializer's call that owns a
/// `String` is read at its own position like any other argument, written
/// directly, chosen by a conditional, or written as the receiver of a dot
/// call.
#[test]
fn should_read_an_owning_struct_argument_at_its_position_when_a_module_initializer_call_has_effects() {
    let declarations = r#"
import { String, stringOf } from std.text;

struct S {
    s: String;
    n: i32;
}

func score(s: S, k: i32): i32 {
    return s.n * 10 + k;
}
"#;
    let cases = [
        ("init-owned-literal-read", "let u: i32 = score(S { s: stringOf(\"x\"), n: counter }, next());\n", "1"),
        ("init-owned-literal-effect", "let u: i32 = score(S { s: stringOf(\"x\"), n: next() }, counter + 0);\n", "11"),
        (
            "init-owned-literal-conditional",
            "let flag: bool = true;\nlet u: i32 = score(flag ? S { s: stringOf(\"x\"), n: counter } : S { s: stringOf(\"y\"), n: 7 }, next());\n",
            "1",
        ),
        ("init-owned-literal-receiver", "let u: i32 = S { s: stringOf(\"x\"), n: counter }.score(next());\n", "1"),
    ];
    let mut failed = Vec::new();
    for (tag, declaration, expected) in cases {
        let program = sequence_program(&[Helper::Next], &format!("{declarations}\n{declaration}"), "    println($\"{u}\");\n");
        let expected = format!("{expected}\n");
        failed.extend(failed_part(tag, || {
            assert_probe_program(tag, &program, &[], Expect::Output(&expected))
        }));
    }
    assert_no_failed_parts("init-owned-literal", &failed);
}

/// A postfix update through a dereferenced call in a module initializer
/// calls the function once and wraps at the `i32` limit.
#[test]
fn should_call_once_and_wrap_when_a_module_initializer_updates_through_a_dereferenced_call() {
    let program = sequence_program(
        &[],
        r#"
let x: i32 = 2147483647;
let calls: i32 = 0;

func pp(): raw i32 {
    calls = calls + 1;
    return unsafe &x;
}

let a: i32 = unsafe (*pp())++;
"#,
        r#"
    println($"{a} {x} {calls}");
"#,
    );
    assert_program("init-update-through-call", &program, "2147483647 -2147483648 1\n");
}

/// A prefix update through a dereferenced call in a conditional arm, and a
/// postfix update of a field reached through a dereferenced call, each call
/// their function once in a module initializer.
#[test]
fn should_call_once_when_a_module_initializer_updates_a_guarded_or_member_place_through_a_call() {
    let program = sequence_program(
        &[],
        r#"
struct V {
    v: i32;
}

let x: i32 = 2147483647;
let vv: V = V { v: 5 };
let calls: i32 = 0;
let flag: bool = true;

func pp(): raw i32 {
    calls = calls + 1;
    return unsafe &x;
}

func ps(): raw V {
    calls = calls + 1;
    return unsafe &vv;
}

let b: i32 = flag ? unsafe ++(*pp()) : 0;
let c: i32 = unsafe (*ps()).v++;
"#,
        r#"
    println($"{b} {x} {c} {vv.v} {calls}");
"#,
    );
    assert_program("init-update-guarded-member", &program, "-2147483648 -2147483648 5 6 2\n");
}

/// The view-builder intrinsics evaluate their arguments left to right: a
/// read before an argument whose call changes it takes its value at its own
/// position, in a function body and in a module initializer.
#[test]
fn should_read_a_view_builder_argument_at_its_position_when_a_later_argument_has_an_effect() {
    let program = sequence_program(
        &[],
        r#"
import { slice } from std.mem;
import { toCString } from std.text;

let lo: usize = 1;

func bump(): usize {
    lo = lo + 1;
    return 2;
}

let gp: raw u8 = unsafe raw u8(toCString("abcdef"));

func swap(): usize {
    unsafe {
        gp = raw u8(toCString("uvwxyz"));
    }
    return 3;
}

let w: str = unsafe std.mem.rawStr(raw u8(gp), swap());
"#,
        r#"
    let xs: i32[4] = [1, 2, 3, 4];
    let v: i32[] = slice(xs, lo + 0, bump());
    println($"{len(v)} {v[0]} {w}");
"#,
    );
    assert_program("view-builder-arguments", &program, "1 2 abc\n");
}

/// A temporary made in the condition of a module initializer's conditional
/// lives to the end of that initializer, like any temporary of the
/// initializer: it is released after the chosen arm runs and the global is
/// stored, as a function body releases it at the end of its statement.
#[test]
fn should_release_a_condition_temporary_after_the_store_when_a_module_initializer_short_circuits() {
    let program = sequence_program(
        &[Helper::Say],
        r#"
import { tok, idOf } from Probe.Tok;

let off: bool = false;
let q: i32 = (off || idOf(tok(17)) == 17) ? say(18) : 0;
let r: i32 = (!off && idOf(tok(19)) == 19) ? say(20) : 0;
"#,
        r#"
    println($"main {q} {r}");
"#,
    );
    assert_tok_program(
        "init-condition-temporary",
        &program,
        Expect::Output("say 18\ndrop 17\nsay 20\ndrop 19\nmain 18 20\n"),
    );
}

/// An owning struct literal that a module initializer reads at its own
/// position and then moves into an enclosing literal stored element by
/// element or field by field is released exactly once, in the order a
/// function body releases the same expression's temporaries: as an array
/// element, as a field of a nested literal, as a conditional element, with
/// the enclosing fields written out of declaration order, and under a
/// conditional.
#[test]
fn should_release_each_handle_once_when_a_module_initializer_moves_an_owning_literal_it_read_early() {
    let structs = r#"
import { Tok, tok, idOf } from Probe.Tok;

struct PN {
    t: Tok;
    n: i32;
}

struct T4 {
    ps: PN[2];
    k: i32;
}

struct W {
    q: PN;
    m: i32;
}

struct O2 {
    w: W;
    xs: i32[2];
}
"#;
    let t4_id = r#"
func t4Id(t: T4): i32 {
    return i32(idOf(t.ps[0].t)) * 1000 + i32(idOf(t.ps[1].t)) * 100 + t.ps[0].n * 10 + t.ps[1].n + t.k * 10000;
}
"#;
    let o2_id = r#"
func o2Id(o: O2): i32 {
    return i32(idOf(o.w.q.t)) * 100 + o.w.q.n * 10 + o.w.m;
}
"#;
    let flag = "let flag: bool = true;\n";
    let cases = [
        (
            "init-moved-owning-element",
            t4_id,
            "",
            "t4Id(T4 { ps: [PN { t: tok(1), n: next() }, PN { t: tok(2), n: next() }], k: 0 })",
            "drop 1\ndrop 2\ninit 1212\ndrop 1\ndrop 2\nbody 1212\n",
        ),
        (
            "init-moved-owning-nested-field",
            o2_id,
            "",
            "o2Id(O2 { w: W { q: PN { t: tok(1), n: next() }, m: next() }, xs: [1, 2] })",
            "drop 1\ninit 112\ndrop 1\nbody 112\n",
        ),
        (
            "init-moved-owning-conditional-element",
            t4_id,
            flag,
            "t4Id(T4 { ps: [flag ? PN { t: tok(2), n: next() } : PN { t: tok(3), n: 0 }, PN { t: tok(4), n: next() }], k: 0 })",
            "drop 2\ndrop 4\ninit 2412\ndrop 2\ndrop 4\nbody 2412\n",
        ),
        (
            "init-moved-owning-reordered-fields",
            t4_id,
            "",
            "t4Id(T4 { k: next(), ps: [PN { t: tok(1), n: next() }, PN { t: tok(2), n: next() }] })",
            "drop 1\ndrop 2\ninit 11223\ndrop 1\ndrop 2\nbody 11223\n",
        ),
        (
            "init-moved-owning-guarded",
            t4_id,
            flag,
            "flag ? t4Id(T4 { ps: [PN { t: tok(1), n: next() }, PN { t: tok(2), n: next() }], k: 0 }) : 0",
            "drop 1\ndrop 2\ninit 1212\ndrop 1\ndrop 2\nbody 1212\n",
        ),
    ];
    let mut failed = Vec::new();
    for (tag, helper, extra, expression, expected) in cases {
        let declarations = format!("{structs}{helper}\n{extra}let x: i32 = {expression};\n");
        let body = format!(
            "    println($\"init {{x}}\");\n    counter = 0;\n    let y: i32 = {expression};\n    println($\"body {{y}}\");\n"
        );
        let program = sequence_program(&[Helper::Next], &declarations, &body);
        failed.extend(failed_part(tag, || assert_tok_program(tag, &program, Expect::Output(expected))));
    }
    assert_no_failed_parts("init-moved-owning-literal", &failed);
}

/// An owning struct literal holding `String`s that a module initializer
/// reads early and then moves into an array element frees each string
/// once, as the same expression does in a function body.
#[test]
fn should_free_each_string_once_when_a_module_initializer_moves_an_owning_literal_it_read_early() {
    let program = sequence_program(
        &[Helper::Next],
        r#"
import { String, stringOf } from std.text;

struct PS {
    s: String;
    n: i32;
}

struct T5 {
    ps: PS[2];
    k: i32;
}

func t5Len(t: T5): i32 {
    return i32(len(t.ps[0].s)) + i32(len(t.ps[1].s)) + t.k + t.ps[1].n - t.ps[0].n;
}

let x: i32 = t5Len(T5 { ps: [PS { s: stringOf("a"), n: next() }, PS { s: stringOf("bb"), n: next() }], k: 0 });
"#,
        r#"
    counter = 0;
    let y: i32 = t5Len(T5 { ps: [PS { s: stringOf("a"), n: next() }, PS { s: stringOf("bb"), n: next() }], k: 0 });
    println($"{x} {y}");
"#,
    );
    assert_probe_program("init-moved-owning-string", &program, &[], Expect::Output("4 4\n"));
}

/// A struct or array literal in a branch of a module initializer's
/// conditional checks each field's index, divisor, and float conversion
/// where the field is stored, on the chosen branch, as a function body does:
/// a literal stored field by field in a `?:` arm, a nested literal in an arm,
/// a conditional struct field, and a conditional fixed-array field whose
/// earlier element prints first.
#[test]
fn should_check_each_field_when_a_module_initializer_stores_a_literal_in_a_conditional_branch() {
    let structs = r#"
struct P {
    a: i32;
    b: i32;
}

struct Q {
    xs: i32[2];
    k: i32;
}

struct R2 {
    p: P;
    xs: i32[2];
}

let flag: bool = true;
let arr: i32[2] = [1, 2];
let kk: i32 = 5;
let zz: i32 = 0;
let fz: f32 = 1.0e30;
"#;
    let cases: [(&str, &[Helper], &str, &str, &str, &str); 6] = [
        ("init-arm-field-index", &[], "let g: P = flag ? P { b: arr[kk], a: 1 } : P { a: 0, b: 0 };\n", "g.a", "", "E11211"),
        ("init-arm-field-division", &[], "let g: P = flag ? P { b: 100 / zz, a: 1 } : P { a: 0, b: 0 };\n", "g.a", "", "E11210"),
        ("init-arm-field-float", &[], "let g: P = flag ? P { b: i32(fz), a: 1 } : P { a: 0, b: 0 };\n", "g.a", "", "E11212"),
        (
            "init-arm-nested-literal",
            &[],
            "let g: R2 = flag ? R2 { p: P { b: arr[kk], a: 1 }, xs: [0, 0] } : R2 { p: P { a: 0, b: 0 }, xs: [0, 0] };\n",
            "g.p.a",
            "",
            "E11211",
        ),
        (
            "init-conditional-struct-field",
            &[],
            "let g: R2 = R2 { xs: [0, 0], p: flag ? P { b: arr[kk], a: 1 } : P { a: 0, b: 0 } };\n",
            "g.p.a",
            "",
            "E11211",
        ),
        (
            "init-conditional-array-field",
            &[Helper::Say],
            "let g: Q = Q { xs: flag ? [say(1), arr[kk]] : [0, 0], k: 1 };\n",
            "g.k",
            "say 1\n",
            "E11211",
        ),
    ];
    let mut failed = Vec::new();
    for (tag, helpers, declaration, read, stdout, code) in cases {
        let program = sequence_program(helpers, &format!("{structs}\n{declaration}"), &format!("    println($\"{{{read}}}\");\n"));
        failed.extend(failed_part(tag, || {
            assert_probe_program(tag, &program, &[], Expect::Fault { stdout, code })
        }));
    }
    assert_no_failed_parts("init-branch-field-checks", &failed);
}

/// A value-position struct literal runs its fixed-array field before a later
/// field's runtime check faults.
#[test]
fn should_run_a_fixed_array_literal_field_before_a_later_check() {
    let program = sequence_program(
        &[Helper::Say],
        r#"
struct Q {
    xs: i32[2];
    c: i32;
}
"#,
        r#"
    let d: i32 = 0;
    let c: i32 = Q { xs: [say(2), 1], c: 10 / d }.c;
    println($"{c}");
"#,
    );
    assert_probe_program(
        "literal-fixed-array-order",
        &program,
        &[],
        Expect::Fault { stdout: "say 2\n", code: "E11210" },
    );
}

/// A statement struct literal runs an array field's calls before a later
/// struct field's calls.
#[test]
fn should_run_an_array_field_call_before_a_later_struct_field_call() {
    let program = sequence_program(
        &[],
        r#"
import { String, stringOf } from std.text;

struct Inner {
    x: String;
    y: String;
}

struct G {
    grid: String[2];
    inners: Inner[1];
    s: String;
}

func note(t: str): String {
    println($"note {t}");
    return stringOf(t);
}
"#,
        r#"
    let g: G = G {
        grid: [note("g0"), note("g1")],
        inners: [Inner { x: note("i"), y: stringOf("p") }],
        s: note("s")
    };
    println($"{g.grid[0]}{g.inners[0].x}{g.s}");
"#,
    );
    assert_probe_program(
        "literal-field-call-order",
        &program,
        &[],
        Expect::Output("note g0\nnote g1\nnote i\nnote s\ng0is\n"),
    );
}

/// A read-lent owned dereference passed as an argument runs its impure
/// pointer before a later effectful argument.
#[test]
fn should_run_a_read_lent_dereference_before_a_later_argument() {
    let program = sequence_program(
        &[],
        r#"
import { String, stringOf } from std.text;

struct S {
    v: i32;
    s: String;
}

func pickP(q: raw S): raw S {
    println("pick");
    return q;
}

func nextv(): i32 {
    println("next");
    return 5;
}

func useS(s: S, n: i32): i32 {
    return s.v + n;
}
"#,
        r#"
    let s: S = S { v: 7, s: stringOf("x") };
    let p: raw S = unsafe &s;
    let r: i32 = unsafe useS(*(pickP(p)), nextv());
    println($"{r}");
"#,
    );
    assert_probe_program(
        "deref-argument-order",
        &program,
        &[],
        Expect::Output("pick\nnext\n12\n"),
    );
}

/// A discarded out-of-range index still faults with E11211 before later
/// output.
#[test]
fn should_fault_on_a_discarded_out_of_range_index() {
    let program = sequence_program(
        &[],
        "",
        r#"
    let names: i32[2] = [1, 2];
    let j: i32 = 2;
    names[j];
    println("after");
"#,
    );
    assert_probe_program(
        "discarded-index-fault",
        &program,
        &[],
        Expect::Fault { stdout: "", code: "E11211" },
    );
}

/// A slice bounds check is skipped on an untaken short-circuit path.
#[test]
fn should_keep_an_untaken_slice_check_lazy() {
    let program = sequence_program(
        &[],
        r#"
import { slice } from std.mem;
"#,
        r#"
    let xs: i32[2] = [1, 2];
    let r: bool = false && len(slice(xs, 0, 3)) > 0;
    println($"{r}");
"#,
    );
    assert_probe_program("untaken-slice-check", &program, &[], Expect::Output("false\n"));
}

/// A taken slice outside its source bounds faults with E11211.
#[test]
fn should_fault_on_a_taken_slice_range() {
    let program = sequence_program(
        &[],
        r#"
import { slice } from std.mem;
"#,
        r#"
    let xs: i32[2] = [1, 2];
    let v: i32[] = slice(xs, 0, 3);
    println("after");
"#,
    );
    assert_probe_program("taken-slice-check", &program, &[], Expect::Fault { stdout: "", code: "E11211" });
}

/// A module initializer bounds check runs before `main`.
#[test]
fn should_fault_in_a_module_initializer_bounds_check() {
    let program = sequence_program(
        &[],
        r#"
let xs: i32[2] = [1, 2];
let i: i32 = 2;
let v: i32 = xs[i];
"#,
        r#"
    println("after");
"#,
    );
    assert_probe_program("module-init-bounds-fault", &program, &[], Expect::Fault { stdout: "", code: "E11211" });
}

/// A constant-zero divisor faults with E11210 on every profile.
#[test]
fn should_fault_on_a_constant_zero_divisor() {
    let program = sequence_program(
        &[],
        "",
        r#"
    let x: i32 = 10 / 0;
    println($"{x}");
"#,
    );
    assert_probe_program("constant-zero-divisor", &program, &[], Expect::Fault { stdout: "", code: "E11210" });
}

/// An integer generic division instance faults with E11210.
#[test]
fn should_fault_on_a_generic_integer_division_by_zero() {
    let program = sequence_program(
        &[],
        r#"
func divAt<T>(a: T, b: T): T {
    return a / b;
}
"#,
        r#"
    let r: i32 = divAt<i32>(7, 0);
    println($"{r}");
"#,
    );
    assert_probe_program("generic-division-fault", &program, &[], Expect::Fault { stdout: "", code: "E11210" });
}

/// An owned reassignment reads its old value through a global raw pointer
/// before releasing the destination.
#[test]
fn should_read_the_old_string_through_a_global_pointer_before_releasing_it() {
    let program = r#"module Probe.Main;
import { println } from std.io;
import { String, stringOf } from std.text;
let gp: raw String = null;
func peek(): String {
    unsafe { return stringOf(*gp); }
}
func main(): i32 {
    let s: String = stringOf("abc");
    unsafe { gp = &s; }
    s = peek();
    println($"[{s}]");
    return 0;
}
"#;
    assert_program("global-pointer-reassign", program, "[abc]\n");
}

/// A store through a view whose index reassigns the view writes through the
/// view as it was before the index ran.
#[test]
fn should_store_through_the_view_before_an_index_reassignment() {
    let program = r#"module Probe.Main;
import { println } from std.io;
import { String, stringOf, bytes } from std.text;
func main(): i32 {
    let a: String = stringOf("aaa");
    let b: String = stringOf("bbb");
    let v: u8[] = bytes(a);
    let w: u8[] = bytes(b);
    v[([borrow v, w] () => { v = w; return 1; })()] = 50;
    println($"{a} {b}");
    return 0;
}
"#;
    assert_program("view-index-reassign-store", program, "a2a bbb\n");
}

/// A C-style `for` loop init whose view reads a statement temporary keeps
/// the temporary alive across `continue`.
#[test]
fn should_keep_a_for_initializer_temporary_alive_across_continue() {
    let program = r#"module Probe.Main;
import { println } from std.io;
import { String, stringOf, bytes } from std.text;
func two(): String[2] { return [stringOf("ab"), stringOf("cd")]; }
func main(): i32 {
    let i: i32 = 0;
    for (let d: u8[] = bytes(two()[1]); i < 2; i = i + 1) {
        if (i == 0) {
            continue;
        }
        println($"{d[0]}");
    }
    return 0;
}
"#;
    assert_program("for-init-temporary", program, "99\n");
}

/// The rest of a temporary whose field moved out is released at the end of
/// its statement, not at function exit.
#[test]
fn should_release_a_field_moved_temporary_at_the_end_of_its_statement() {
    let program = sequence_program(
        &[],
        r#"
import { Tok, tok, idOf } from Probe.Tok;
struct PairTok { a: Tok; b: Tok; }
func mkPairTok(): PairTok { return PairTok { a: tok(1), b: tok(2) }; }
"#,
        r#"
    let kept: Tok = mkPairTok().a;
    println($"kept {idOf(kept)}");
    println("end");
"#,
    );
    assert_tok_program(
        "field-moved-temporary",
        &program,
        Expect::Output("drop 2\nkept 1\nend\ndrop 1\n"),
    );
}

/// A struct temporary lent to a plain parameter is released at the end of
/// the statement that made it, not at function exit.
#[test]
fn should_release_a_struct_temporary_lent_to_a_plain_parameter_at_statement_end() {
    let program = r#"module Probe.Main;

import { println } from std.io;
import { Tok, tok, idOf } from Probe.Tok;

struct TP {
    a: Tok;
    b: Tok;
}

func lookT(q: TP): Tok {
    return tok(7);
}

func main(): i32 {
    let r: Tok = lookT(TP { a: tok(8), b: tok(3) });
    println($"{idOf(r)}");
    println("end");
    return 0;
}
"#;
    assert_tok_program(
        "lent-struct-temporary",
        program,
        Expect::Output("drop 8\ndrop 3\n7\nend\ndrop 7\n"),
    );
}
