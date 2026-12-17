//! Complementary host specification tests for strict source-order lowering,
//! runtime checks and module-initializer behavior.
//!
//! The multi-profile behavior oracle lives in
//! `evaluation_order_and_temporaries_spec_test.rs`; this suite holds host-only
//! cases that exercise fault ordering, generic instances and C-shape details
//! without duplicating that matrix.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long one compiled program may run before a case fails as a hang.
const RUN_TIMEOUT: Duration = Duration::from_secs(30);

/// A scratch directory that removes itself when the case ends.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique scratch directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "clc-anf-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self { path }
    }

    /// The scratch directory path.
    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Runs the compiler binary with the given arguments.
fn run_clc(args: &[String]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(args)
        .output()
        .expect("failed to spawn the compiler binary")
}

/// Emits one host-profile program and returns its C source.
fn emit_host(tag: &str, source: &str) -> (ScratchDir, String) {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source)
        .unwrap_or_else(|error| panic!("{tag}: cannot write the program: {error}"));
    let c_path = scratch.path().join("out.c");
    let output = run_clc(&[
        "--profile".to_owned(),
        "host".to_owned(),
        "-o".to_owned(),
        c_path.display().to_string(),
        source_path.display().to_string(),
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{tag}: the front end rejected the program; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let emitted = std::fs::read_to_string(&c_path)
        .unwrap_or_else(|error| panic!("{tag}: cannot read emitted C: {error}"));
    assert!(!emitted.trim().is_empty(), "{tag}: the emitted C is empty");
    (scratch, emitted)
}

/// Builds the emitted C with the strict host warning set and runs it.
fn build_and_run(tag: &str, scratch: &ScratchDir, emitted: &str) -> Output {
    let c_path = scratch.path().join("build.c");
    std::fs::write(&c_path, emitted).expect("write emitted C");
    let program = scratch.path().join("prog");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-g",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-o",
            program.to_str().expect("program path"),
            c_path.to_str().expect("emitted C path"),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("failed to spawn the host C compiler");
    assert!(
        built.status.success(),
        "{tag}: the strict C build failed; stderr:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut child = Command::new(&program)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{tag}: cannot run the program: {error}"));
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
                panic!("{tag}: the program did not finish within {RUN_TIMEOUT:?}");
            }
            Err(error) => panic!("{tag}: cannot wait for the program: {error}"),
        }
    }
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{tag}: cannot collect the output: {error}"))
}

/// Compiles and runs one host program, returning its process output.
fn run_host(tag: &str, source: &str) -> Output {
    let (scratch, emitted) = emit_host(tag, source);
    build_and_run(tag, &scratch, &emitted)
}

/// Asserts a program exits cleanly with exactly `expected` standard output.
fn assert_output(tag: &str, run: &Output, expected: &str) {
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).replace('\r', ""),
        expected,
        "{tag}: wrong standard output"
    );
    assert_eq!(run.status.code(), Some(0), "{tag}: expected exit 0");
}

/// Asserts a program aborts with the expected runtime fault code.
fn assert_fault(tag: &str, run: &Output, code: &str, expected_stdout: &str) {
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).replace('\r', ""),
        expected_stdout,
        "{tag}: wrong output before the fault"
    );
    assert_ne!(run.status.code(), Some(0), "{tag}: expected an abnormal exit");
    let stderr = String::from_utf8_lossy(&run.stderr);
    let first = stderr.lines().next().unwrap_or_default();
    assert!(
        first.starts_with(&format!("error {code}: ")),
        "{tag}: expected first stderr line to start `error {code}: `, got {first:?}\n{stderr}"
    );
}

/// Untaken conditional and short-circuit operands do not run their checks.
#[test]
fn should_keep_guarded_checks_lazy_for_conditional_and_logical() {
    let source = r#"module spec.anf.lazy;

import { println } from std.io;

func main(): i32 {
    let xs: i32[2] = [1, 2];
    let k: i32 = 9;
    let c: bool = false;
    let a: i32 = c ? xs[k] : 0;
    let b: bool = c && xs[k] > 0;
    let d: bool = true || xs[k] > 0;
    println($"{a} {b} {d}");
    return 0;
}
"#;
    let run = run_host("lazy-guarded", source);
    assert_output("lazy-guarded", &run, "0 false true\n");
}

/// A loop-condition bounds check faults before the body runs.
#[test]
fn should_fault_on_a_loop_condition_bounds_check() {
    let source = r#"module spec.anf.loopcheck;

import { println } from std.io;

func main(): i32 {
    let xs: i32[2] = [1, 2];
    let k: i32 = 9;
    let n: i32 = 0;
    while (n == 0 && xs[k] > 0) {
        n = n + 1;
    }
    println("after");
    return 0;
}
"#;
    let run = run_host("loop-check", source);
    assert_fault("loop-check", &run, "E11211", "");
}

/// Dividing the minimum signed value by -1 faults with E11210.
#[test]
fn should_fault_on_min_divided_by_minus_one() {
    let source = r#"module spec.anf.mindiv;

import { println } from std.io;

func main(): i32 {
    let a: i32 = -2147483647 - 1;
    let b: i32 = -1;
    let c: i32 = a / b;
    println($"{c}");
    return 0;
}
"#;
    let run = run_host("min-div", source);
    assert_fault("min-div", &run, "E11210", "");
}

/// A float-to-integer conversion out of range faults with E11212 and does not
/// run a defer registered before the guarded operation.
#[test]
fn should_fault_on_float_conversion_without_running_defer() {
    let source = r#"module spec.anf.floatfault;

import { println } from std.io;

func main(): i32 {
    println("start");
    defer { println("defer"); }
    let f: f32 = 1.0e30;
    let x: i8 = i8(f);
    println($"{x}");
    return 0;
}
"#;
    let run = run_host("float-fault", source);
    assert_fault("float-fault", &run, "E11212", "start\n");
}

/// A generic division instantiated at u32 faults on zero; a generic f64
/// division does not fault; a generic fixed-array index at bool faults on an
/// out-of-range runtime index.
#[test]
fn should_check_generic_instances_at_u32_f64_and_bool() {
    let unsigned = r#"module spec.anf.genu32;

import { println } from std.io;

func divAt<T>(a: T, b: T): T {
    return a / b;
}

func main(): i32 {
    let r: u32 = divAt<u32>(7, 0);
    println($"{r}");
    return 0;
}
"#;
    let run = run_host("generic-u32", unsigned);
    assert_fault("generic-u32", &run, "E11210", "");

    let float = r#"module spec.anf.genfloat;

import { println } from std.io;

func divAt<T>(a: T, b: T): T {
    return a / b;
}

func main(): i32 {
    let r: f64 = divAt<f64>(7.0, 0.0);
    println("ok");
    return 0;
}
"#;
    let run = run_host("generic-float", float);
    assert_output("generic-float", &run, "ok\n");

    let boolean = r#"module spec.anf.genbool;

import { println } from std.io;

func at<T>(xs: T[2], i: i32): T {
    return xs[i];
}

func main(): i32 {
    let bs: bool[2] = [true, false];
    let i: i32 = 2;
    let b: bool = at<bool>(bs, i);
    println($"{b}");
    return 0;
}
"#;
    let run = run_host("generic-bool", boolean);
    assert_fault("generic-bool", &run, "E11211", "");
}



/// An A-normal-form-heavy generic program instantiated at integer, float,
/// boolean, string and fixed-array types compiles, runs and prints the same
/// values on the host profile.
#[test]
fn should_run_an_anf_heavy_generic_program_on_every_type_instance() {
    let source = r#"module spec.anf.genericrun;

import { println } from std.io;
import { String, stringOf } from std.text;

struct Pair<T> {
    first: T;
    second: T;
}

func choose<T>(cond: bool, a: T, b: T): T {
    return cond ? a : b;
}

func divi<T>(a: T, b: T): T {
    return a / b;
}

func show<T>(x: T): T {
    return x;
}

func main(): i32 {
    let xs: i32[3] = [10, 12, 14];
    let i: i32 = 1;
    let a: i32 = xs[i] / 2;
    let b: u32 = divi<u32>(u32(9), u32(3));
    let c: i8 = divi<i8>(i8(12), i8(4));
    let d: f64 = choose<f64>(true, 2.5, 4.0);
    let e: bool = choose<bool>(false, true, false);
    let f: Pair<i32> = Pair<i32> { first: choose<i32>(e, a, 99), second: i32(b) + i32(c) };
    let s: String = stringOf("xy");
    let t: str = "z";
    let n: i32 = i32(len(s)) + i32(len(t));
    let r: Pair<i32> = Pair<i32> { first: show<i32>(f.first), second: f.second };
    println($"{r.first} {r.second} {n} {i32(d)}");
    return 0;
}
"#;
    let run = run_host("generic-run", source);
    assert_output("generic-run", &run, "99 6 3 2\n");
}

/// Compound assignment evaluates its target and index once before the right
/// side, and value/statement updates wrap at the concrete width.
#[test]
fn should_evaluate_a_compound_target_once_and_wrap_updates() {
    let source = r#"module spec.anf.updates;

import { println } from std.io;

func idx(): i32 {
    println("idx");
    return 1;
}

func next(): i32 {
    println("next");
    return 1;
}

func main(): i32 {
    let xs: i32[3] = [10, 20, 30];
    xs[idx()] += next();
    let i: i32 = 0;
    let old: i32 = i++;
    let cur: i32 = ++i;
    let a: i8 = 127;
    a += 1;
    let f: f64 = 1.5;
    let before: f64 = f++;
    println($"{xs[1]} {old} {cur} {i} {a} {i32(before)} {i32(f)}");
    return 0;
}
"#;
    let run = run_host("updates-wrap", source);
    assert_output("updates-wrap", &run, "idx\nnext\n21 0 2 2 -128 1 2\n");
}

/// A float-to-integer divisor check precedes the integer division trap.
#[test]
fn should_check_a_float_conversion_before_an_integer_division_trap() {
    let source = r#"module spec.anf.divprecedence;

import { println } from std.io;

func main(): i32 {
    let d: i32 = i32(1.0e30);
    let q: i32 = 10 / d;
    println($"{q}");
    return 0;
}
"#;
    let run = run_host("division-precedence", source);
    assert_fault("division-precedence", &run, "E11212", "");
}

/// `assert(false, message)` traps with E11213 after evaluating its operands.
#[test]
fn should_evaluate_assert_operands_and_trap_e11213() {
    let source = r#"module spec.anf.assertfault;

import { println } from std.io;

func check(n: i32): bool {
    println($"check {n}");
    return false;
}

func message(n: i32): str {
    println($"message {n}");
    return "bad";
}

func main(): i32 {
    assert(check(1), message(2));
    println("after");
    return 0;
}
"#;
    let run = run_host("assert-fault", source);
    assert_fault("assert-fault", &run, "E11213", "check 1\nmessage 2\n");
}
