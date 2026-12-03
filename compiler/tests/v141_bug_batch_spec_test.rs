//! Specification tests for the defects fixed in the 1.4.1 patch release.
//!
//! Each group below holds the cases of one reported defect. Its oracle is the
//! defect's expected behavior together with the frozen specification: an
//! accepted program must build under the strict C flags and, where it runs,
//! print what the source says; a rejected program must report the named
//! diagnostic at the named site.
//!
//! Every case runs the built `clc` as a child process under a CPU-time limit,
//! and the C compiler and the built program run under a limit too: a crash or
//! a hang is never an acceptable answer.
//!
//! An accepted program is always compiled once with the strict flags
//! (`-std=c99 -O0 -Wall -Wextra -Werror -c`), so a defect that shows only as a
//! C warning stays visible in every mode. A case that runs its program then
//! links it with the strict flags and runs it. When `RDC_ASAN` or `RDC_UBSAN`
//! is set, as `make asan` and `make ubsan` set them, the program is linked with
//! the active sanitizers instead, and that build is the one that runs.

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
            "clc-v141-{}-{tag}-{sequence}",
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

// ---------------------------------------------------------------------------
// A suffix written after a split `>>` belongs to the enclosing type.
//
// `>>` arrives as one token. When it closes two type-argument lists, a `?` or
// an array extent behind it belongs to the outer type, exactly as when the
// brackets are written with a space between them.
// ---------------------------------------------------------------------------

#[test]
fn should_make_the_outer_type_nullable_after_a_split_close() {
    let source = "\
module m;
struct G<T> { v: T; }
struct N<T> { b: Box<G<T>>?; }
func main(): i32 {
    let n: N<i32> = N<i32> { b: null };
    if (n.b == null) { return 0; }
    return 1;
}
";
    accept_and_run("nullable-split", source);
}

#[test]
fn should_accept_null_for_a_nullable_box_of_a_box() {
    let source = "\
module m;
struct G { v: i32; }
func main(): i32 {
    let y: Box<Box<G>>? = null;
    if (y == null) { return 0; }
    return 1;
}
";
    accept_and_run("nullable-box-box", source);
}

#[test]
fn should_give_the_array_extent_to_the_outer_type_after_a_split_close() {
    let source = "\
module m;
import { println } from std.io;
struct G<T> { v: T; }
func main(): i32 {
    let a: G<G<i32>>[2] = [G<G<i32> > { v: G<i32> { v: 3 } }, G<G<i32> > { v: G<i32> { v: 4 } }];
    println($\"{a[0].v.v} {a[1].v.v}\");
    return 0;
}
";
    assert_eq!(accept_and_run("extent-split", source), "3 4\n");
}

#[test]
fn should_keep_a_suffix_inside_the_list_on_the_type_whose_close_comes_first() {
    // `Box<i32>?` closes with a single `>`, and `Box<G<i32>>?` reconciles the
    // split `>>` before its `?`, so both suffixes stay on the inner `Box`.
    let source = "\
module m;
struct G<T> { v: T; }
struct P { a: Box<Box<i32>?>; b: Box<Box<G<i32>>?>; }
func keep(take p: P): void { }
func main(): i32 { return 0; }
";
    accept_and_build("suffix-inside-list", source);
}

#[test]
fn should_bind_a_suffix_inside_the_list_to_the_type_it_follows() {
    // The `?` follows the reconciled close of `G<H<T>>`, so it makes `G<H<T>>`
    // nullable, which a struct cannot be; it never reaches `H<T>`.
    let source = "\
module m;
struct H<T> { v: T; }
struct G<T> { v: T; }
struct N<T> { b: Box<G<H<T>>?>; }
func main(): i32 { return 0; }
";
    let sites = reject("suffix-binds-outer", source);
    assert_eq!(codes(&sites), ["E10011"], "{sites:?}");
    assert!(sites[0].0.contains("'G<H<T>>'"), "{sites:?}");
}

// ---------------------------------------------------------------------------
// An inferred local cannot hold a volatile overlay by value.
//
// Spec 07 STR-16: an overlay value cannot be a local, whether the local's
// type is written or inferred. `E10207` is reported once per local, at its
// name, as for an annotated local.
// ---------------------------------------------------------------------------

#[test]
fn should_reject_each_inferred_local_that_holds_an_overlay() {
    let source = "\
module m;
struct S0 { ctrl: volatile u16; }
struct S1 { a: S0; }
struct G<T> { v: T; }
func main(): i32 {
    let w = S1 {};
    let g = G<S0> {};
    let arr = [S1 {}, S1 {}];
    return 0;
}
";
    let sites = reject("overlay-inferred", source);
    assert_eq!(codes(&sites), ["E10207", "E10207", "E10207"], "{sites:?}");
    for (index, at) in ["main.clo:6:9", "main.clo:7:9", "main.clo:8:9"].iter().enumerate() {
        assert!(
            sites[index].0.contains("overlay type 'S0' cannot be used by value"),
            "{sites:?}"
        );
        assert!(sites[index].1.ends_with(at), "expected the report at {at}: {sites:?}");
    }
}

#[test]
fn should_report_an_inferred_overlay_literal_once() {
    let source = "\
module m;
struct S0 { ctrl: volatile u16; }
func main(): i32 {
    let v = S0 {};
    return 0;
}
";
    let sites = reject("overlay-literal-once", source);
    assert_eq!(codes(&sites), ["E10207"], "{sites:?}");
}

#[test]
fn should_accept_inferred_locals_without_an_overlay() {
    let source = "\
module m;
import { println } from std.io;
struct S0 { ctrl: u16; }
struct S1 { a: S0; }
struct G<T> { v: T; }
func main(): i32 {
    let w = S1 { a: S0 { ctrl: 1 } };
    let g = G<S0> { v: S0 { ctrl: 2 } };
    let arr = [S1 {}, w];
    println($\"{w.a.ctrl} {g.v.ctrl} {arr[1].a.ctrl}\");
    return 0;
}
";
    assert_eq!(accept_and_run("overlay-clean", source), "1 2 1\n");
}

// ---------------------------------------------------------------------------
// The zero value of a struct with an enum field builds under the strict flags.
//
// An enum is a scalar in C, so its zero is `0`, never a braced aggregate.
// ---------------------------------------------------------------------------

#[test]
fn should_zero_an_enum_field_as_a_scalar() {
    let source = "\
module m;
import { println } from std.io;
enum Color: u8 { red, green }
struct EC { c: u8; e: Color; }
func main(): i32 {
    let x: EC = EC {};
    let green = x.e == Color.green;
    println($\"{x.c} {green}\");
    return i32(x.c);
}
";
    assert_eq!(accept_and_run("enum-zero", source), "0 false\n");
}

// ---------------------------------------------------------------------------
// A slice type used only inside a function-pointer type is declared.
//
// The slice typedef must come before the first struct or signature that
// spells it, wherever the function-pointer type is written.
// ---------------------------------------------------------------------------

/// Compiles `source`, asserts the emitted C declares `ClSlice_Ov` before
/// `anchor` names it, and builds the unit with the strict flags.
fn assert_slice_declared_before(tag: &str, source: &str, anchor: &str) {
    let (scratch, c_path) = accept(tag, source);
    let emitted = std::fs::read_to_string(&c_path).expect("read the emitted C");
    let typedef = emitted
        .find("} ClSlice_Ov;")
        .unwrap_or_else(|| panic!("{tag}: ClSlice_Ov is never declared"));
    let user = emitted
        .find(anchor)
        .unwrap_or_else(|| panic!("{tag}: the emitted C has no `{anchor}`"));
    assert!(typedef < user, "{tag}: ClSlice_Ov is declared after `{anchor}`");
    strict_object(tag, &scratch, &c_path);
}

#[test]
fn should_declare_a_slice_used_only_in_a_function_pointer_field() {
    let source = "\
module m;
struct Ov { r: u16; }
struct S { f: func(Ov[]): u8; }
func use(take x: S): u8 { return 1; }
func main(): i32 { return 0; }
";
    assert_slice_declared_before("slice-func-field", source, "struct ClS {");
}

#[test]
fn should_declare_a_slice_used_only_in_a_generic_function_pointer_argument() {
    let source = "\
module m;
struct Ov { r: u16; }
struct W<T> { v: T; }
struct H { w: W<func(Ov[]): u8>; }
func use(take x: H): u8 { return 1; }
func main(): i32 { return 0; }
";
    assert_slice_declared_before("slice-func-generic", source, "u8 (*v)(ClSlice_Ov);");
}

#[test]
fn should_declare_a_slice_used_only_in_a_function_pointer_parameter() {
    let source = "\
module m;
struct Ov { r: u16; }
func use(f: func(Ov[]): u8): u8 { return 1; }
func main(): i32 { return 0; }
";
    assert_slice_declared_before("slice-func-param", source, "(*f)(ClSlice_Ov)");
}

// ---------------------------------------------------------------------------
// A user function named `box` stays callable from a `Box` drop.
//
// Generated helpers name their own parameters with a reserved spelling, so a
// handle deleter or any other user or `ffi` name is never hidden.
// ---------------------------------------------------------------------------

#[test]
fn should_call_a_deleter_named_box_from_a_box_drop() {
    let source = "\
module m;
import { println } from std.io;
import { boxNew } from std.mem;
handle Res freedBy box;
ffi lib {
    func box(take r: Res): void;
    func make(): Res;
}
struct H { r: Res; }
func main(): i32 {
    let b = boxNew<H>(H { r: make() });
    println(\"built\");
    return 0;
}
";
    let (scratch, c_path) = accept("box-deleter", source);
    // The deleter and the constructor are the program's own C: `make` hands
    // out one counted resource, and `box` reports each release.
    let stub = "\
#include <stdio.h>
#include <stdlib.h>
void *make(void) { return malloc(1); }
void box(void *resource) { free(resource); puts(\"released\"); }
";
    let emitted = std::fs::read_to_string(&c_path).expect("read the emitted C");
    let unit = scratch.write("unit.c", &format!("{emitted}\n{stub}"));
    assert_eq!(build_and_run("box-deleter", &scratch, &unit), "built\nreleased\n");
}

// ---------------------------------------------------------------------------
// The emitted C of a deep struct chain builds in time close to linear.
//
// A struct's zero helper must not spell an initializer that the C compiler
// expands through the whole nest.
// ---------------------------------------------------------------------------

/// How deep the chain of the build-time case is.
const DEEP_CHAIN_LEVELS: usize = 5000;

#[test]
fn should_build_a_deep_struct_chain_within_the_c_compiler_bound() {
    // The bound is `CC_TIMEOUT` (60 s of CPU): with linear zero helpers the
    // strict build of this chain takes about 3 s, while helpers that spell a
    // nested `{0}` took GCC about 660 s and 1.4 GB.
    let mut source = String::from("module m;\nstruct S0 { s: String; }\n");
    for level in 1..=DEEP_CHAIN_LEVELS {
        source.push_str(&format!("struct S{level} {{ a: S{}; }}\n", level - 1));
    }
    source.push_str(&format!(
        "func eat(take x: S{DEEP_CHAIN_LEVELS}): void {{ }}\nfunc main(): i32 {{ return 0; }}\n"
    ));
    let (scratch, c_path) = accept("deep-chain-zero", &source);
    strict_object_within("deep-chain-zero", &scratch, &c_path, CC_TIMEOUT);
}

// ---------------------------------------------------------------------------
// A generic call inside a generic function names the instance the source
// writes, whatever the two functions call their type parameters.
//
// `arrayNew<Box<GB<T>>>()` inside `tree<T>` returns `Array<Box<GB<T>>>` for
// the enclosing `T`; the library's own parameter, also named `T`, must not
// capture it.
// ---------------------------------------------------------------------------

/// A self-holding generic tree built inside a generic function, with the
/// enclosing type parameter named `param`, the element of `kids` written as
/// `element`, and the child built by `child`.
fn tree_program(declaration: &str, param: &str, element: &str, child: &str) -> String {
    format!(
        "\
module m;
import {{ println }} from std.io;
import {{ Array, arrayNew, push, boxNew }} from std.mem;
{declaration}
func tree<{param}>(take v: {param}, take w: {param}): GB<{param}> {{
    let root: GB<{param}> = GB<{param}> {{ kids: arrayNew<{element}>(), v: v }};
    push(root.kids, {child});
    return root;
}}
func main(): i32 {{
    let t: GB<i32> = tree<i32>(1, 2);
    println($\"{{t.v}} {{t.kids.len()}}\");
    return 0;
}}
"
    )
}

#[test]
fn should_name_the_written_instance_for_a_boxed_self_holding_field() {
    let source = tree_program(
        "struct GB<T> { kids: Array<Box<GB<T> > >; v: T; }",
        "T",
        "Box<GB<T> >",
        "boxNew<GB<T> >(GB<T> { kids: arrayNew<Box<GB<T> > >(), v: w })",
    );
    assert_eq!(accept_and_run("instance-boxed", &source), "1 1\n");
}

#[test]
fn should_name_the_written_instance_for_a_self_holding_array_field() {
    let source = tree_program(
        "struct GB<T> { kids: Array<GB<T> >; v: T; }",
        "T",
        "GB<T>",
        "GB<T> { kids: arrayNew<GB<T> >(), v: w }",
    );
    assert_eq!(accept_and_run("instance-array", &source), "1 1\n");
}

#[test]
fn should_keep_accepting_a_tree_whose_type_parameter_names_differ() {
    let source = tree_program(
        "struct GB<E> { kids: Array<Box<GB<E> > >; v: E; }",
        "U",
        "Box<GB<U> >",
        "boxNew<GB<U> >(GB<U> { kids: arrayNew<Box<GB<U> > >(), v: w })",
    );
    assert_eq!(accept_and_run("instance-distinct", &source), "1 1\n");
}

// ---------------------------------------------------------------------------
// A member path read on a value of a type parameter is checked per instance.
//
// `c.v.v` on `c: U` names a path of members. Each instance resolves the
// whole path on its own type argument: an instance that has the path reads
// it, and one that lacks a member reports `E10212` at the read, as the same
// read on a concrete value does. A step through a `raw` pointer needs
// `unsafe`, as it does on a concrete value (`E10600`).
// ---------------------------------------------------------------------------

/// The generic helper `function`, then a `main` that builds a three-level
/// `W` value `x` and prints `call`.
fn member_path_program(function: &str, call: &str) -> String {
    format!(
        "\
module m;
import {{ println }} from std.io;
struct W<T> {{ v: T; }}
{function}
func main(): i32 {{
    let x: W<W<W<i32> > > = W<W<W<i32> > > {{ v: W<W<i32> > {{ v: W<i32> {{ v: 7 }} }} }};
    println($\"{{{call}}}\");
    return 0;
}}
"
    )
}

#[test]
fn should_reject_a_member_path_the_instance_does_not_have() {
    let source = member_path_program("func g<U>(c: U): i32 { return c.v.v; }", "g(x.v.v)");
    let sites = reject("path-missing", &source);
    assert_eq!(codes(&sites), ["E10212"], "{sites:?}");
    assert!(sites[0].0.contains("'v' is not a member of 'i32'"), "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:31"), "the report is at `c.v.v`: {sites:?}");
}

#[test]
fn should_read_a_member_path_the_instance_has() {
    let source = member_path_program("func g<U>(c: U): i32 { return c.v.v; }", "g(x.v)");
    assert_eq!(accept_and_run("path-present", &source), "7\n");
}

#[test]
fn should_keep_checking_a_single_member_read_per_instance() {
    let source = member_path_program("func h<U>(c: U): i32 { return c.v; }", "h(x.v.v)");
    assert_eq!(accept_and_run("path-single", &source), "7\n");

    let source = member_path_program("func h<U>(c: U): i32 { return c.v; }", "h(7)");
    let sites = reject("path-single-missing", &source);
    assert_eq!(codes(&sites), ["E10212"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:4:31"), "{sites:?}");
}

#[test]
fn should_accept_a_member_path_passed_to_a_concrete_parameter() {
    let function = "\
func idOf(v: i32): i32 { return v; }
func g<T, U>(b: T, c: U): i32 { return idOf(c.v.v); }";
    let source = member_path_program(function, "g(x, x.v)");
    assert_eq!(accept_and_run("path-argument", &source), "7\n");
}

#[test]
fn should_reject_a_store_through_a_member_path_the_instance_does_not_have() {
    let source = member_path_program(
        "func g<U>(borrow c: U): i32 { c.v.v = 1; return 0; }",
        "g(x.v.v)",
    );
    let sites = reject("path-store", &source);
    assert_eq!(codes(&sites), ["E10212"], "{sites:?}");
}

#[test]
fn should_reject_a_parenthesized_member_path_the_instance_does_not_have() {
    let source = member_path_program("func g<U>(c: U): i32 { return (c.v).v; }", "g(x.v.v)");
    let sites = reject("path-paren", &source);
    assert_eq!(codes(&sites), ["E10212"], "{sites:?}");
}

#[test]
fn should_keep_accepting_a_dot_call_on_a_member_path() {
    // The last segment of `c.v.len()` and `c.v.twice()` names the call, not a
    // field of `c.v`, so only the receiver's path is checked per instance.
    let source = "\
module m;
import { println } from std.io;
import { Array, arrayNew, push } from std.mem;
struct W<T> { v: T; }
struct P { n: i32; }
func twice(p: P): i32 { return p.n * 2; }
func count<U>(borrow c: U): usize { return c.v.len(); }
func doubled<U>(c: U): i32 { return c.v.twice(); }
func deeper<U>(c: U): i32 { return c.v.v.twice(); }
func main(): i32 {
    let ys: W<Array<i32> > = W<Array<i32> > { v: arrayNew<i32>() };
    push(ys.v, 1);
    let p: W<P> = W<P> { v: P { n: 4 } };
    let q: W<W<P> > = W<W<P> > { v: W<P> { v: P { n: 5 } } };
    println($\"{count(ys)} {doubled(p)} {deeper(q)}\");
    return 0;
}
";
    assert_eq!(accept_and_run("path-dot-call", source), "1 8 10\n");
}

#[test]
fn should_require_unsafe_at_a_raw_step_of_a_member_path() {
    let program = |read: &str| {
        format!(
            "\
module m;
import {{ println }} from std.io;
struct W<T> {{ v: T; }}
struct R {{ v: raw W<i32>; }}
func g<U>(c: U): i32 {{ let q = {read}; return q; }}
func main(): i32 {{
    let w = W<i32> {{ v: 7 }};
    let p = unsafe raw W<i32>(&w);
    let r = R {{ v: p }};
    println($\"{{g(r)}}\");
    return 0;
}}
"
        )
    };
    let sites = reject("path-raw", &program("c.v.v"));
    assert_eq!(codes(&sites), ["E10600"], "{sites:?}");
    assert!(sites[0].1.ends_with("main.clo:5:32"), "the report is at `c.v.v`: {sites:?}");

    assert_eq!(accept_and_run("path-raw-unsafe", &program("unsafe c.v.v")), "7\n");
}

// ---------------------------------------------------------------------------
// A long chain of module constants folds in dependency order.
//
// A constant that names the previous one is folded after it, with an explicit
// work list, so a chain of any length costs time close to linear in its
// length. A chain whose head is not constant, and a long cycle, keep their
// diagnostics: each constant whose initializer cannot fold reports `E10224`
// once, at its initializer.
// ---------------------------------------------------------------------------

/// How many constants the long chain has.
const CONST_CHAIN_LENGTH: usize = 5000;

/// How many constants the failing chain and the cycle have.
const FAILING_CHAIN_LENGTH: usize = 2000;

/// How much CPU time compiling the long chain may use.
///
/// The basis is about five times the measured time: a debug compiler that
/// folds the chain in dependency order compiles it in about 2.2 s of CPU in
/// the SDK container. The bound guards against a hang; the stack the chain
/// needs is pinned by the implementation suite.
const CONST_CHAIN_TIMEOUT: Duration = Duration::from_secs(12);

/// `const C0: i32 = <head>;` followed by `const C_i: i32 = C_{i-1} + 1;` for
/// i = 1..=`length`, in a module that declares `let G: i32 = 3;`.
fn const_chain(head: &str, length: usize) -> String {
    let mut source = format!("module m;\nimport {{ println }} from std.io;\nlet G: i32 = 3;\nconst C0: i32 = {head};\n");
    for index in 1..=length {
        source.push_str(&format!("const C{index}: i32 = C{} + 1;\n", index - 1));
    }
    source
}

/// Asserts that `sites` holds exactly one `E10224` for each constant of a
/// `const_chain` of `length` links, at the start of its initializer.
///
/// `C0` is declared on line 4 and `C_i` on line 4 + i; its initializer starts
/// right after `const C_i: i32 = `.
fn assert_one_report_per_constant(tag: &str, sites: &[(String, String)], length: usize) {
    assert!(
        codes(sites).iter().all(|code| code == "E10224"),
        "{tag}: only E10224 is reported: {:?}",
        &sites[..sites.len().min(5)]
    );
    let expected: Vec<(usize, usize)> = (0..=length)
        .map(|index| (4 + index, format!("const C{index}: i32 = ").len() + 1))
        .collect();
    let mut reported: Vec<(usize, usize)> = sites
        .iter()
        .map(|(_, location)| {
            let mut parts = location.rsplit(':');
            let column = parts.next().and_then(|column| column.parse().ok()).unwrap_or_default();
            let line = parts.next().and_then(|line| line.parse().ok()).unwrap_or_default();
            (line, column)
        })
        .collect();
    reported.sort_unstable();
    assert_eq!(reported, expected, "{tag}: one report per constant, at its initializer");
}

#[test]
fn should_fold_a_long_constant_chain_within_its_bound() {
    let mut source = const_chain("0", CONST_CHAIN_LENGTH);
    source.push_str(&format!(
        "func main(): i32 {{\n    println($\"{{C{CONST_CHAIN_LENGTH}}}\");\n    return 0;\n}}\n"
    ));
    let (scratch, run, c_path) = compile_within("const-chain", &source, CONST_CHAIN_TIMEOUT);
    assert_accepted("const-chain", &run);
    assert_eq!(build_and_run("const-chain", &scratch, &c_path), format!("{CONST_CHAIN_LENGTH}\n"));
}

#[test]
fn should_report_each_constant_after_a_non_constant_head() {
    let mut source = const_chain("G", FAILING_CHAIN_LENGTH);
    source.push_str(&format!("func main(): i32 {{ return C{FAILING_CHAIN_LENGTH}; }}\n"));
    let sites = reject("const-head", &source);
    assert_one_report_per_constant("const-head", &sites, FAILING_CHAIN_LENGTH);
}

#[test]
fn should_report_each_constant_of_a_long_cycle() {
    let mut source = const_chain(&format!("C{FAILING_CHAIN_LENGTH} + 1"), FAILING_CHAIN_LENGTH);
    source.push_str(&format!("func main(): i32 {{ return C{FAILING_CHAIN_LENGTH}; }}\n"));
    let sites = reject("const-cycle", &source);
    assert_one_report_per_constant("const-cycle", &sites, FAILING_CHAIN_LENGTH);
}
