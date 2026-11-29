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
//! from the front end are allowed; an error diagnostic fails the case.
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

/// Emits the program at `source` for `profile` into `c_path`.
///
/// The front end must accept the program (exit status 0). Warnings are
/// allowed, so only a non-zero exit fails here, before any C compiler runs.
fn emit(leg: &str, profile: Profile, source: &Path, c_path: &Path) -> Result<(), String> {
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile.name(), "-o"])
        .arg(c_path)
        .arg(source)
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
/// and compare stdout and the exit status. A sanitizer leg also fails on any
/// sanitizer report, even when the output and exit status look right.
fn host_leg(scratch: &ScratchDir, leg: Leg, source: &Path, expected: &str) -> Result<(), String> {
    let name = leg.name();
    let c_path = scratch.path().join(format!("{name}.c"));
    emit(name, Profile::Host, source, &c_path)?;
    let program = scratch.path().join(format!("{name}-program"));
    let built = Command::new("cc")
        .arg("-std=c99")
        .args(host_flags(leg))
        .arg("-o")
        .arg(&program)
        .arg(&c_path)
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
    check_run(name, run.status.code(), &text(&run.stdout), &stderr, expected)
}

/// An m68k leg: emit for `profile`, build with m68k GCC on the debug line and
/// the given libnix runtime, run under a bounded `vamos` in the scratch
/// folder, and compare stdout and the exit status.
fn m68k_leg(scratch: &ScratchDir, leg: Leg, profile: Profile, crt: &str, source: &Path, expected: &str) -> Result<(), String> {
    let name = leg.name();
    let c_path = scratch.path().join(format!("{name}.c"));
    emit(name, profile, source, &c_path)?;
    let binary = scratch.path().join(format!("{name}-program"));
    let built = Command::new("m68k-amigaos-gcc")
        .arg("-std=c99")
        .arg(format!("-mcrt={crt}"))
        .args(["-m68000", "-fwrapv", "-O0", "-g", "-Wall", "-Wextra", "-Werror"])
        .arg("-o")
        .arg(&binary)
        .arg(&c_path)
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
    check_run(name, run.status.code(), &text(&run.stdout), &text(&run.stderr), expected)
}

/// The vbcc leg: emit for `hosted-amiga` and build it with vbcc. Only the
/// exit status counts, because the NDK headers carry vbcc warnings of their
/// own. vbcc sometimes reports `No config file!` on its first run in a fresh
/// container; that failure is retried once.
fn vbcc_leg(scratch: &ScratchDir, source: &Path) -> Result<(), String> {
    let c_path = scratch.path().join("vbcc.c");
    emit("vbcc", Profile::HostedAmiga, source, &c_path)?;
    let binary = scratch.path().join("vbcc-program");
    let attempt = || {
        Command::new("vc")
            .args([
                "+aos68k",
                "-c99",
                "-O2",
                "-cpu=68000",
                "-I/opt/amiga/m68k-amigaos/ndk-include",
                "-o",
            ])
            .arg(&binary)
            .arg(&c_path)
            .args(["-lamiga", "-lmieee"])
            .current_dir(scratch.path())
            .stdin(Stdio::null())
            .output()
            .expect("failed to spawn vc")
    };
    let combined = |output: &Output| format!("{}{}", text(&output.stdout), text(&output.stderr));
    let mut built = attempt();
    if !built.status.success() && combined(&built).contains("No config file!") {
        built = attempt();
    }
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

/// Runs `program` on every active leg and fails with every failing leg.
///
/// `expected` is the program's whole standard output. Every leg runs even
/// after an earlier one fails, so the message names every leg the case
/// breaks on.
fn assert_program(tag: &str, program: &str, expected: &str) {
    let scratch = ScratchDir::new(tag);
    let source = scratch.path().join("main.clo");
    std::fs::write(&source, program)
        .unwrap_or_else(|err| panic!("{tag}: cannot write the program: {err}"));
    let legs = active_legs(tag);
    let failures: Vec<String> = legs
        .iter()
        .filter_map(|&leg| {
            let outcome = match leg {
                Leg::HostDebug | Leg::HostRelease | Leg::Asan | Leg::Ubsan => {
                    host_leg(&scratch, leg, &source, expected)
                }
                Leg::HostedAmiga => {
                    m68k_leg(&scratch, leg, Profile::HostedAmiga, "nix20", &source, expected)
                }
                Leg::HostedAmiga13 => {
                    m68k_leg(&scratch, leg, Profile::HostedAmiga13, "nix13", &source, expected)
                }
                Leg::Vbcc => vbcc_leg(&scratch, &source),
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
