//! Specification tests for strict source-order lowering, runtime checks and
//! module-initializer behavior.
//!
//! Each case compiles a small program with the built `clc` binary on the host
//! profile, builds the emitted C with the strict C99 warning set, and checks
//! the observed output or fault. Faults are reported by the host runtime as
//! the first line of standard error, `error CODE: message`.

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
    assert!(
        !emitted.trim().is_empty(),
        "{tag}: the emitted C is empty"
    );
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

/// A struct literal read as a value evaluates its fixed-array field before a
/// later field's runtime check.
#[test]
#[ignore = "field order fix lands in the lowering phase"]
fn should_run_a_struct_literal_field_before_a_later_division_check() {
    let source = r#"module spec.anf.literalorder;

import { println } from std.io;

struct Q {
    xs: i32[2];
    c: i32;
}

func say(n: i32): i32 {
    println($"say {n}");
    return n;
}

func main(): i32 {
    let d: i32 = 0;
    let c: i32 = Q { xs: [say(2), 1], c: 10 / d }.c;
    println($"{c}");
    return 0;
}
"#;
    let run = run_host("literal-order", source);
    assert_fault("literal-order", &run, "E11210", "say 2\n");
}

/// A statement struct literal evaluates an array-literal field's calls before
/// a later struct-literal field's calls.
#[test]
#[ignore = "array-field order fix lands in the lowering phase"]
fn should_run_an_array_field_before_a_later_struct_field_call() {
    let source = r#"module spec.anf.fieldorder;

import { println } from std.io;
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

func main(): i32 {
    let g: G = G {
        grid: [note("g0"), note("g1")],
        inners: [Inner { x: note("i"), y: stringOf("p") }],
        s: note("s")
    };
    println($"{g.grid[0]}{g.inners[0].x}{g.s}");
    return 0;
}
"#;
    let run = run_host("field-order", source);
    assert_output("field-order", &run, "note g0\nnote g1\nnote i\nnote s\ng0is\n");
}

/// An impure pointer dereference passed before an effectful later argument
/// runs before that later argument.
#[test]
#[ignore = "read-lent order fix lands in the lowering phase"]
fn should_run_a_read_lent_dereference_before_a_later_argument() {
    let source = r#"module spec.anf.derefarg;

import { println } from std.io;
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

func main(): i32 {
    let s: S = S { v: 7, s: stringOf("x") };
    let p: raw S = unsafe &s;
    let r: i32 = unsafe useS(*(pickP(p)), nextv());
    println($"{r}");
    return 0;
}
"#;
    let run = run_host("deref-arg", source);
    assert_output("deref-arg", &run, "pick\nnext\n12\n");
}

/// A discarded indexing expression still performs its bounds check.
#[test]
#[ignore = "discarded-index check lands in the lowering phase"]
fn should_fault_on_a_discarded_out_of_range_index() {
    let source = r#"module spec.anf.discardidx;

import { println } from std.io;

func main(): i32 {
    let names: i32[2] = [1, 2];
    let j: i32 = 2;
    names[j];
    println("after");
    return 0;
}
"#;
    let run = run_host("discard-index", source);
    assert_fault("discard-index", &run, "E11211", "");
}

/// An untaken slice in a short-circuit right side does not fault; the taken
/// slice faults with E11211.
#[test]
fn should_keep_an_untaken_slice_check_lazy() {
    let source = r#"module spec.anf.lazyslice;

import { println } from std.io;
import { slice } from std.mem;

func main(): i32 {
    let xs: i32[2] = [1, 2];
    let r: bool = false && len(slice(xs, 0, 3)) > 0;
    println($"{r}");
    return 0;
}
"#;
    let run = run_host("lazy-slice", source);
    assert_output("lazy-slice", &run, "false\n");
}

/// A taken slice outside its source bounds faults with E11211.
#[test]
fn should_fault_on_a_taken_slice_range() {
    let source = r#"module spec.anf.takenslice;

import { println } from std.io;
import { slice } from std.mem;

func main(): i32 {
    let xs: i32[2] = [1, 2];
    let v: i32[] = slice(xs, 0, 3);
    println("after");
    return 0;
}
"#;
    let run = run_host("taken-slice", source);
    assert_fault("taken-slice", &run, "E11211", "");
}

/// A module initializer runs its bounds check before `main`.
#[test]
fn should_fault_in_a_module_initializer_before_main() {
    let source = r#"module spec.anf.initfault;

import { println } from std.io;

let xs: i32[2] = [1, 2];
let i: i32 = 2;
let v: i32 = xs[i];

func main(): i32 {
    println("after");
    return 0;
}
"#;
    let run = run_host("init-fault", source);
    assert_fault("init-fault", &run, "E11211", "");
}

/// A constant-zero divisor faults with E11210; a generic division instantiated
/// at a float type does not fault.
#[test]
fn should_fault_on_a_constant_zero_divisor_and_keep_generic_float_division() {
    let integer = r#"module spec.anf.zerodiv;

import { println } from std.io;

func main(): i32 {
    let x: i32 = 10 / 0;
    println($"{x}");
    return 0;
}
"#;
    let run = run_host("zero-div", integer);
    assert_fault("zero-div", &run, "E11210", "");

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
}

/// A constant-zero divisor emits a standalone check, not an inline trap
/// expression in a value.
#[test]
#[ignore = "standalone check rendering lands in the lowering phase"]
fn should_emit_a_standalone_check_for_a_constant_zero_divisor() {
    let source = r#"module spec.anf.zeroc;

func main(): i32 {
    let x: i32 = 10 / 0;
    return x;
}
"#;
    let (_scratch, emitted) = emit_host("zero-shape", source);
    let has_standalone = emitted.lines().any(|line| {
        let text = line.trim();
        text.starts_with("if (") && text.contains("cl_trap(\"E11210\"")
    });
    assert!(
        has_standalone,
        "zero-shape: expected a standalone E11210 check statement:\n{emitted}"
    );
    assert!(
        !emitted.contains("cl_trap(\"E11210\", \"integer division by zero\"), 0)"),
        "zero-shape: the trap must not be embedded in an inline comma expression:\n{emitted}"
    );
}

/// Every generated statement of a multi-line source statement is attributed
/// to the statement's line.
#[test]
fn should_attribute_a_multiline_statement_to_one_source_line() {
    let source = r#"module spec.anf.line;

func main(): i32 {
    let z: i32 = 0;
    let x: i32 = 10 /
        z;
    return x;
}
"#;
    let (_scratch, emitted) = emit_host("line-map", source);
    let lines: Vec<&str> = emitted.lines().collect();
    let check = lines
        .iter()
        .position(|line| line.trim().starts_with("if (") && line.contains("cl_trap(\"E11210\""))
        .unwrap_or_else(|| panic!("line-map: no standalone division check:\n{emitted}"));
    let directive = lines[..check]
        .iter()
        .rev()
        .find(|line| line.contains("#line "))
        .copied()
        .unwrap_or_default();
    assert!(
        directive.contains("#line 5 "),
        "line-map: the check must be attributed to the statement line 5, got {directive:?}"
    );
    assert!(
        !emitted
            .lines()
            .any(|line| line.contains("#line 6 ") && line.contains("main.clo")),
        "line-map: no generated statement may be attributed to continuation line 6:\n{emitted}"
    );
}
