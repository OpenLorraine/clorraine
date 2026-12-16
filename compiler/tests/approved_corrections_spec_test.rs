//! Runnable specification tests for the approved cleanup corrections.
//!
//! Each case compiles a small host program with the built `clc`, builds the
//! emitted C as strict C99 with AddressSanitizer and leak detection (and
//! UndefinedBehaviorSanitizer when `RDC_UBSAN` is set), runs it, and checks
//! its standard output and exit status. Every case runs twice, once with
//! `CLORRAINE_FORCE_DROP_HELPERS` absent and once with it set to `1`, and
//! both runs must give the same result with no sanitizer report.
//!
//! Reached cleanup (#303): an exit runs only the `defer` blocks its path
//! registered, newest first, then the enclosing scopes' reached cleanup once;
//! a sibling branch's registration never runs. An exit taken inside a running
//! `defer` body is such an exit too: registrations after the point it leaves
//! from, in the function, the loop iteration or the defer body itself, were
//! not reached and do not run. A `return` in a running defer body that the
//! body does not take changes nothing: the exit in progress keeps its value
//! and skips the registrations it never reached. A `return` taken in a
//! nested defer body still runs every enclosing defer body's older reached
//! registrations once, newest first.
//!
//! Switch clauses (#304): a `defer` registered directly in a `case` or
//! `default` clause runs once when the clause completes normally, whether it
//! falls through to the next label or leaves the switch, and the
//! fall-through warning is kept. Braced clauses and explicit `break` keep
//! their behavior.
//!
//! Loop initializers (#305): an owned value declared in a three-clause `for`
//! initializer is released exactly once when the loop ends, on the false
//! condition (including zero trips), on a taken `break`, and on the shared
//! exit of a loop whose step clause calls a function.
//!
//! Aggregate replacement (#183): storing a new struct over one whose owned
//! contents sit in a fixed-array field releases the old contents once,
//! before the store completes; nested aggregates, aggregates that own
//! nothing, and right sides that read the old value keep their meaning.
//!
//! Raw-alias stores (#129, the projection shapes): storing a projection read
//! through a raw pointer to the destination's own aggregate keeps the value,
//! for fields and fixed-array fields and for the explicit `(*p).f` spelling;
//! an unrelated destination copied from such a projection is unchanged.
//!
//! Pinned lent conditionals (#306, the conditional shapes): in a generic
//! body, a lent argument whose value is a conditional of lent reads of type
//! `T`, followed by an argument that must be evaluated first, is passed
//! without moving or releasing either arm at every instance, fixed arrays
//! included, whether the conditional is an ordinary argument, a dot-call
//! receiver or an argument inside a loop condition; a fresh-call arm is
//! released exactly once. An indexed arm reads its index, and the
//! conditional reads its condition, where they are written, before a later
//! argument changes them. A conditional that an owned binding, a struct
//! field or a `take` parameter receives still moves its chosen arm.
//!
//! Discarded generic struct conditionals (#322): in a generic body, a struct
//! conditional written as an expression statement, whose arm reads a
//! parameter of type `T`, evaluates the chosen arm and only reads the
//! parameter: at every instance, owning or not, the parameter keeps its
//! value afterwards and every value is released exactly once, as in the same
//! function written with the concrete type.
//!
//! Assigned conditionals reading the destination (#324): an owned struct
//! conditional assigned to a binding, whose chosen literal arm reads a field
//! of that same binding directly or through a conditional field, evaluates
//! the right side first: the new value holds the old field's value, the old
//! value's other contents are released once, and nothing is released twice
//! or read after its release, for string, fixed-array and handle fields and
//! for a binding reassigned on every pass of a loop. The same holds when
//! the field is moved out through a conditional of the destination itself
//! (`(c ? p : mkP()).a`).
//!
//! Writable lends of the destination (#325): when the chosen arm of an
//! owned struct conditional assigned to a binding lends that binding to a
//! `borrow` callee that rewrites one of its fields, the callee's write
//! happens before the old value is dropped: the result holds what the arm
//! built, and the old value, including the field the callee stored, is
//! released exactly once. The same holds when such a call is the whole
//! right side of an assignment without a conditional, when the destination
//! is a fixed array (whole or a field) or one of its elements is lent, and
//! when the callee is reached through a func-typed local. A destination
//! field moved into a literal that is itself a call argument is likewise
//! taken before the old value is dropped.
//!
//! Conditional fields in module initializers (#329): a module-level `let`
//! whose initializer lends a struct conditional to a call, where an arm is a
//! literal whose field is itself a conditional, computes the same value as
//! the same expression in a function body. The globals hold only duplicable
//! values, so every owned value the initializer makes is a temporary
//! released exactly once before `main` runs. The same holds for a field
//! read through a conditional of fresh calls (`(c ? mkQ(..) : mkQ(..)).p`)
//! and stored into a struct literal the initializer lends to a call: the
//! chosen call's field is used, and the rest of that call's value is
//! released once, also when that struct literal is itself a field of the
//! lent literal, written before or after its other field, in a plain or a
//! generic struct.
//!
//! Indexed fresh arrays in module initializers (#333): an initializer
//! argument that indexes a fresh array of owning elements, directly or as a
//! field of a fresh struct, or reads a field of a fresh struct, reads it
//! before a later argument's call changes what it read, as in a function
//! body.
//! The same holds when the read is inside the chosen arm of a conditional
//! argument, in an initializer or a function body: as the then or the else
//! arm, in a nested conditional, through the element's field, and when both
//! arms index. A conditional runs its condition before its chosen arm, so
//! a condition that sets the index is seen by the arm's read, also through
//! a nested conditional, and the later argument's reset comes after both.
//! The chosen arm's array is made before its index is read, so a write the
//! array's call makes to the index is seen too. The same order holds when the arm's
//! array comes from a generic call, when its index can trap, when the index
//! is itself an element read, and in a loop condition, on every evaluation.
//!
//! Nested fixed-array returns: a function returning a fixed array of fixed
//! arrays of owning elements (rows from calls, a literal row, a row chosen
//! by a conditional, three levels, or a generic `T[2][2]`) holds the
//! elements its literal names and releases each value once. These cases
//! guard the debug verifier's acceptance of such returns; release builds
//! already ran them clean.
//!
//! Loop steps (#335): a three-clause `for` runs its step whole after every
//! iteration, `continue` included and `break` excepted, also when the step
//! holds a conditional whose chosen arm reads an element of a fresh array,
//! at a constant or a run-time index, in a nested loop, and at counted
//! handles, where each step's temporaries are made and released once.
//!
//! Views of temporaries (#119): a view of a temporary string pushed or set
//! into a growable array of views, directly or through a generic function,
//! stays readable wherever the array can still be read: after a return,
//! through a lent array or a raw pointer, and after a loop. The string may
//! leak there (the documented outcome), so those cases run without leak
//! detection, but reading freed memory fails them. Pushed and read in one
//! function, the string is released once.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long a compiler, C compiler or program run may take.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The strict build flags every case is compiled with.
const STRICT: [&str; 9] = ["-std=c99", "-Wall", "-Wextra", "-Werror", "-O0", "-g", "-fsanitize=address", "-fno-omit-frame-pointer", "-no-pie"];

/// The repository root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the compiler crate sits under the repository root").to_path_buf()
}

/// A scratch directory under the repository's build tree that removes
/// itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = root().join("build").join("tmp").join(format!("clc-corrections-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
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

/// Runs `command` to completion within the time limit.
fn bounded(tag: &str, mut command: Command) -> Output {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap_or_else(|err| panic!("{tag}: cannot start {command:?}: {err}"));
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{tag}: {command:?} did not finish within {TIMEOUT:?}");
            }
            Err(err) => panic!("{tag}: cannot wait for {command:?}: {err}"),
        }
    }
    child.wait_with_output().unwrap_or_else(|err| panic!("{tag}: cannot collect output: {err}"))
}

/// The C fixture behind the counted handle: every non-null release is
/// counted, so a test can require exactly one release per value.
const FIXTURE: &str = r#"#include <stdint.h>
#include <stdlib.h>
static int32_t probe_released;
void *probe_tok_new(int32_t id) {
    int32_t *cell = malloc(sizeof *cell);
    if (cell == NULL) { abort(); }
    *cell = id;
    return cell;
}
void probe_tok_free(void *t) {
    if (t != NULL) {
        probe_released++;
        free(t);
    }
}
int32_t probe_freed(void) { return probe_released; }
"#;

/// The Clorraine side of the counted handle, shared by the programs that
/// count releases.
const COUNTED: &str = r#"handle Tok freedBy freeTok;

ffi probecount {
    func probe_tok_new(id: i32): Tok;
    func probe_tok_free(take t: Tok): void;
    func probe_freed(): i32;
}

func freeTok(take t: Tok): void {
    probe_tok_free(take t);
}
"#;

/// What one compiled and executed case produced.
struct Run {
    /// The compiler's diagnostics.
    compile_stderr: String,
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

/// The sanitizer flags beyond the strict set.
fn extra_sanitizers() -> Vec<&'static str> {
    if std::env::var_os("RDC_UBSAN").is_some() {
        vec!["-fsanitize=undefined", "-fno-sanitize-recover=all"]
    } else {
        Vec::new()
    }
}

/// Compiles `source` for the host profile in the given helper mode, builds it
/// with the strict flags and the sanitizers (linking the counted fixture
/// when `counted` is set), and runs it with leak detection.
fn run_case(tag: &str, source: &str, forced: bool, counted: bool) -> Run {
    run_case_with(tag, source, forced, counted, true)
}

/// `run_case`, with leak detection on or off.
fn run_case_with(tag: &str, source: &str, forced: bool, counted: bool, leaks: bool) -> Run {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let mut clc = Command::new(env!("CARGO_BIN_EXE_clc"));
    clc.args(["--profile", "host", "-o"]).arg(&c_path).arg(&source_path);
    if forced {
        clc.env("CLORRAINE_FORCE_DROP_HELPERS", "1");
    } else {
        clc.env_remove("CLORRAINE_FORCE_DROP_HELPERS");
    }
    clc.env_remove("CLORRAINE_SHADOW_CLEANUP").env_remove("CLORRAINE_SHADOW_OMIT");
    let compiled = bounded(tag, clc);
    let compile_stderr = String::from_utf8_lossy(&compiled.stderr).into_owned();
    assert_eq!(compiled.status.code(), Some(0), "{tag}: the program must compile:\n{compile_stderr}");
    let program = scratch.path().join("prog");
    let mut cc = Command::new("cc");
    cc.args(STRICT).args(extra_sanitizers()).arg("-o").arg(&program).arg(&c_path);
    if counted {
        let fixture = scratch.path().join("fixture.c");
        std::fs::write(&fixture, FIXTURE).expect("write the fixture");
        cc.arg(&fixture);
    }
    let built = bounded(tag, cc);
    assert!(built.status.success(), "{tag}: the strict C build failed:\n{}", String::from_utf8_lossy(&built.stderr));
    let mut run = Command::new(&program);
    run.env("ASAN_OPTIONS", if leaks { "detect_leaks=1:abort_on_error=0" } else { "detect_leaks=0:abort_on_error=0" }).env("UBSAN_OPTIONS", "print_stacktrace=1");
    let ran = bounded(tag, run);
    Run {
        compile_stderr,
        status: ran.status.code(),
        stdout: String::from_utf8_lossy(&ran.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&ran.stderr).into_owned(),
    }
}

/// Runs `source` in both helper modes and requires, in each, exit status
/// `exit`, exactly `stdout`, and no sanitizer report.
fn assert_case(tag: &str, source: &str, counted: bool, stdout: &str, exit: i32) -> Vec<Run> {
    let mut runs = Vec::new();
    for forced in [false, true] {
        let mode = if forced { "forced helpers" } else { "ordinary" };
        let run = run_case(&format!("{tag}-{}", if forced { "forced" } else { "plain" }), source, forced, counted);
        let report = run.stderr.contains("Sanitizer") || run.stderr.contains("runtime error");
        assert!(!report, "{tag} ({mode}): a sanitizer reported an error:\n{}", run.stderr);
        assert_eq!(run.stdout, stdout, "{tag} ({mode}): standard output\nstderr:\n{}", run.stderr);
        assert_eq!(run.status, Some(exit), "{tag} ({mode}): exit status\nstderr:\n{}", run.stderr);
        runs.push(run);
    }
    runs
}

/// `assert_case` with leak detection off: every other sanitizer report still
/// fails the case. For a case whose only accepted defect is a documented
/// leak.
fn assert_case_allowing_leaks(tag: &str, source: &str, stdout: &str, exit: i32) {
    for forced in [false, true] {
        let mode = if forced { "forced helpers" } else { "ordinary" };
        let run = run_case_with(&format!("{tag}-{}", if forced { "forced" } else { "plain" }), source, forced, false, false);
        let report = run.stderr.contains("Sanitizer") || run.stderr.contains("runtime error");
        assert!(!report, "{tag} ({mode}): a sanitizer reported an error:\n{}", run.stderr);
        assert_eq!(run.stdout, stdout, "{tag} ({mode}): standard output\nstderr:\n{}", run.stderr);
        assert_eq!(run.status, Some(exit), "{tag} ({mode}): exit status\nstderr:\n{}", run.stderr);
    }
}

// ---------------------------------------------------------------------------
// The harness is live.
// ---------------------------------------------------------------------------

/// The sanitizer build reports a deliberate leak, so a clean run of a case
/// means no leak, not an inactive detector.
#[test]
fn the_sanitizer_build_reports_a_leak() {
    let scratch = ScratchDir::new("leak-probe");
    let c_path = scratch.path().join("leak.c");
    std::fs::write(
        &c_path,
        "#include <stdlib.h>\nvoid *volatile kept;\nint main(void) {\n    kept = malloc(17);\n    kept = NULL;\n    return 0;\n}\n",
    )
    .expect("write the probe");
    let program = scratch.path().join("leak");
    let mut cc = Command::new("cc");
    cc.args(STRICT).args(extra_sanitizers()).arg("-o").arg(&program).arg(&c_path);
    let built = bounded("leak-probe", cc);
    assert!(built.status.success(), "the probe builds: {}", String::from_utf8_lossy(&built.stderr));
    let mut run = Command::new(&program);
    run.env("ASAN_OPTIONS", "detect_leaks=1");
    let ran = bounded("leak-probe", run);
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(stderr.contains("LeakSanitizer") && stderr.contains("17 byte"), "the leak is reported:\n{stderr}");
    assert_ne!(ran.status.code(), Some(0), "a leak fails the run");
}

/// Forcing the drop helpers changes how a small owning aggregate is
/// released, so the two modes each case runs in are really different.
#[test]
fn forcing_the_drop_helpers_changes_the_emitted_release() {
    let source = "module probe.mode;\nimport { println } from std.io;\nimport { String, stringOf } from std.text;\nstruct H { s: String; n: i32; }\nfunc main(): i32 {\n    let h: H = H { s: stringOf(\"x\"), n: 1 };\n    println(h.s);\n    return h.n - 1;\n}\n";
    let scratch = ScratchDir::new("mode");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let mut emitted = Vec::new();
    for forced in [false, true] {
        let c_path = scratch.path().join(format!("out-{forced}.c"));
        let mut clc = Command::new(env!("CARGO_BIN_EXE_clc"));
        clc.args(["--profile", "host", "-o"]).arg(&c_path).arg(&source_path);
        if forced {
            clc.env("CLORRAINE_FORCE_DROP_HELPERS", "1");
        } else {
            clc.env_remove("CLORRAINE_FORCE_DROP_HELPERS");
        }
        let compiled = bounded("mode", clc);
        assert_eq!(compiled.status.code(), Some(0), "{}", String::from_utf8_lossy(&compiled.stderr));
        emitted.push(std::fs::read_to_string(&c_path).expect("the emitted C"));
    }
    assert_ne!(emitted[0], emitted[1], "the forced mode releases the aggregate differently");
    assert_case("mode", source, false, "x\n", 0);
}

// ---------------------------------------------------------------------------
// Reached cleanup.
// ---------------------------------------------------------------------------

/// An early return before a `defer` registration does not run it; the later
/// call that reaches the registration runs it once.
#[test]
fn an_early_return_skips_an_unreached_defer() {
    let source = r#"module reached;
import { println } from std.io;
func run(early: bool): i32 {
    if (early) { return 1; }
    defer { println("registered"); }
    return 3;
}
func main(): i32 {
    println("early"); run(true);
    println("late"); run(false);
    return 0;
}
"#;
    assert_case("reached", source, false, "early\nlate\nregistered\n", 0);
}

/// Two returning sibling branches each run only their own registration.
#[test]
fn sibling_branches_run_only_their_own_defer() {
    let source = r#"module siblings;
import { println } from std.io;
func run(early: bool): i32 {
    if (early) { defer { println("first"); } return 1; } else { defer { println("second"); } return 2; }
}
func main(): i32 {
    run(true); run(false);
    return 0;
}
"#;
    assert_case("siblings", source, false, "first\nsecond\n", 0);
}

/// A return from an inner scope runs the inner scope's reached cleanup, then
/// the outer scope's reached cleanup exactly once; an inner registration
/// after the return is not run on that path. The deferred reads of owned
/// strings also prove each string is still alive when its `defer` runs and
/// released exactly once afterwards.
#[test]
fn a_reached_outer_cleanup_runs_once_after_the_inner_cleanup() {
    let source = r#"module nested;
import { println } from std.io;
import { String, stringOf } from std.text;
func run(early: bool): i32 {
    let s: String = stringOf("outer");
    defer { println(s); }
    {
        let t: String = stringOf("inner");
        defer { println(t); }
        if (early) { return 1; }
        defer { println("late inner"); }
        println("body");
    }
    println("tail");
    return 2;
}
func main(): i32 {
    run(true);
    println("--");
    run(false);
    return 0;
}
"#;
    assert_case("nested", source, false, "inner\nouter\n--\nbody\nlate inner\ninner\ntail\nouter\n", 0);
}

/// A loop `break` and `continue` run only the registrations their iteration
/// reached, and the function's own reached cleanup runs once at its return.
#[test]
fn loop_exits_run_only_the_reached_defers() {
    let source = r#"module loops;
import { println } from std.io;
func run(): i32 {
    defer { println("function"); }
    for (let i: i32 = 0; i < 3; i++) {
        defer { println($"first {i}"); }
        if (i == 0) { continue; }
        defer { println($"second {i}"); }
        if (i == 1) { break; }
    }
    return 0;
}
func main(): i32 {
    return run();
}
"#;
    assert_case("loop-defers", source, false, "first 0\nsecond 1\nfirst 1\nfunction\n", 0);
}

/// A `return` taken inside the `defer` of an inner block leaves the function
/// before anything after the block is reached: the string declared later is
/// never made or released and the later `defer` never runs.
#[test]
fn a_return_inside_a_running_defer_skips_the_later_registrations() {
    let source = r#"module deferreturn;
import { println } from std.io;
import { String, stringOf } from std.text;
func early(): i32 {
    { defer { return 9; } }
    let s: String = stringOf("never");
    defer { println($"late {len(s)}"); }
    return 2;
}
func main(): i32 {
    let n: i32 = early();
    println($"early {n}");
    return n;
}
"#;
    assert_case("defer-return", source, false, "early 9\n", 9);
}

/// A `continue` taken inside the `defer` of an inner block in a `while` body
/// starts the next iteration: that iteration's later `defer` and the string
/// declared after the block are not reached, so neither runs nor is released,
/// while the other iterations run them once.
#[test]
fn a_continue_inside_a_running_defer_skips_the_iterations_later_registrations() {
    let source = r#"module defercontinue;
import { println } from std.io;
import { String } from std.text;
func spin(): i32 {
    let i: i32 = 0;
    let n: i32 = 0;
    while (i < 4) {
        i = i + 1;
        { defer { if (i == 2) { continue; } } }
        defer { println($"late {i}"); }
        n = n + 1;
    }
    return n;
}
func spun(): i32 {
    let i: i32 = 0;
    let n: i32 = 0;
    while (i < 3) {
        i = i + 1;
        { defer { if (i == 1) { continue; } } }
        let s: String = $"owned {i}";
        defer { println(s); }
        n = n + 1;
    }
    return n;
}
func main(): i32 {
    println($"spin {spin()}");
    println($"spun {spun()}");
    return 0;
}
"#;
    assert_case("defer-continue", source, false, "late 1\nlate 3\nlate 4\nspin 3\nowned 2\nowned 3\nspun 2\n", 0);
}

/// A clause `defer` runs before its clause falls through to the next label;
/// when it returns, the function leaves at once: the next clause and the
/// `defer` after the switch are not reached. The value that selects the
/// second clause runs it and the later `defer` normally.
#[test]
fn a_return_inside_a_falling_clause_defer_skips_the_later_registrations() {
    let source = r#"module deferclause;
import { println } from std.io;
func h(k: i32): i32 {
    switch (k) {
        case 1:
            defer { return 7; }
        case 2:
            println("two");
            break;
    }
    defer { println("after switch"); }
    return 0;
}
func main(): i32 {
    let n: i32 = h(1);
    println($"h {n}");
    n = h(2);
    println($"h {n}");
    return 0;
}
"#;
    let runs = assert_case("defer-clause", source, false, "h 7\ntwo\nafter switch\nh 0\n", 0);
    for run in &runs {
        assert!(run.compile_stderr.contains("W10002"), "the fall-through warning is kept:\n{}", run.compile_stderr);
    }
}

/// A `defer` registered inside a running `defer` body after a `return` in
/// that body runs only when the body reaches it: the returning path decides
/// the result without running it, the other path runs it once.
#[test]
fn a_defer_nested_after_a_return_in_a_defer_body_runs_only_when_reached() {
    let source = r#"module defernested;
import { println } from std.io;
func nd(e: bool): i32 {
    defer {
        if (e) { return 3; }
        defer { println("inner"); }
    }
    return 1;
}
func main(): i32 {
    let n: i32 = nd(true);
    println($"nd {n}");
    n = nd(false);
    println($"nd {n}");
    return 0;
}
"#;
    assert_case("defer-nested", source, false, "nd 3\ninner\nnd 1\n", 0);
}

/// A value `return` whose cleanup runs a `defer` body holding a `return` the
/// body does not take keeps the returned value and skips the later `defer`
/// it never reached; the body's taken `return` on the block's normal exit
/// decides the result, and the path that reaches the later `defer` runs it.
/// The same holds when the function returns a `String` or a `String[2]`,
/// whose returned and unreturned values are each released once, and when
/// the defer body registers a nested `defer` ahead of its `return`.
#[test]
fn an_untaken_return_in_a_running_defer_body_keeps_the_exit_in_progress() {
    let source = r#"module deferuntaken;
import { println } from std.io;
import { String, stringOf } from std.text;
func two(k: i32): i32 {
    {
        defer { if (k == 1) { return 11; } println("body"); }
        if (k == 0) { return 0; }
    }
    defer { println("late"); }
    return 5;
}
func twos(k: i32): String {
    {
        defer { if (k == 1) { return stringOf("eleven"); } println("body"); }
        if (k == 0) { return stringOf("zero"); }
    }
    defer { println("late"); }
    return stringOf("five");
}
func twoa(k: i32): String[2] {
    {
        defer { if (k == 1) { return [stringOf("ele"), stringOf("ven")]; } println("body"); }
        if (k == 0) { return [stringOf("ze"), stringOf("ro")]; }
    }
    defer { println("late"); }
    return [stringOf("fi"), stringOf("ve")];
}
func four(k: i32): i32 {
    {
        defer { defer { println("in"); } if (k == 1) { return 11; } }
        if (k == 0) { return 0; }
    }
    defer { println("late4"); }
    return 5;
}
func fours(k: i32): String {
    {
        defer { defer { println("in"); } if (k == 1) { return stringOf("eleven"); } }
        if (k == 0) { return stringOf("zero"); }
    }
    defer { println("late4"); }
    return stringOf("five");
}
func main(): i32 {
    for (let k: i32 = 0; k < 3; k++) {
        let n: i32 = two(k);
        println($"two {n}");
        let s: String = twos(k);
        println($"twos {s}");
        let a: String[2] = twoa(k);
        println($"twoa {a[0]}{a[1]}");
        n = four(k);
        println($"four {n}");
        let t: String = fours(k);
        println($"fours {t}");
    }
    return 0;
}
"#;
    let expected = "body\ntwo 0\nbody\ntwos zero\nbody\ntwoa zero\nin\nfour 0\nin\nfours zero\n\
two 11\ntwos eleven\ntwoa eleven\nin\nfour 11\nin\nfours eleven\n\
body\nlate\ntwo 5\nbody\nlate\ntwos five\nbody\nlate\ntwoa five\nin\nlate4\nfour 5\nin\nlate4\nfours five\n";
    assert_case("defer-untaken", source, false, expected, 0);
}

/// A `return` taken in a nested `defer` body still runs the older
/// registrations its enclosing defer bodies reached, once each and newest
/// first, before the function leaves with the returned value: one level
/// deep, and two levels deep where both enclosing bodies hold an older
/// registration.
#[test]
fn a_return_in_a_nested_defer_body_runs_the_older_reached_registrations() {
    let source = r#"module defernestedreturn;
import { println } from std.io;
func f(): i32 {
    defer {
        defer { println("older"); }
        defer { return 5; }
        println("body");
    }
    return 0;
}
func g(): i32 {
    defer {
        defer { println("outer older"); }
        defer {
            defer { println("older"); }
            defer { return 6; }
            println("body");
        }
        println("outer body");
    }
    return 0;
}
func main(): i32 {
    let n: i32 = f();
    println($"f {n}");
    n = g();
    println($"g {n}");
    return 0;
}
"#;
    assert_case("defer-nested-return", source, false, "body\nolder\nf 5\nouter body\nbody\nolder\nouter older\ng 6\n", 0);
}

/// A defer body that returns inline from a block's cleanup leaves through
/// the reached cleanup only: the block's owned string is released once, the
/// function's later `defer` that was never registered is skipped, and the
/// earlier one runs. On the other paths the same body reads the string
/// while it is alive and the reached registrations run newest first.
#[test]
fn a_defer_body_that_returns_from_a_block_cleanup_runs_only_reached_cleanup() {
    let source = r#"module deferladder;
import { println } from std.io;
import { String, stringOf } from std.text;
func lad(k: i32): i32 {
    defer { println("f1"); }
    {
        let s: String = stringOf("s");
        defer { if (k == 1) { return 9; } println(s); }
        if (k == 2) { return 2; }
        defer { println("late"); }
    }
    defer { println("f2"); }
    return 0;
}
func main(): i32 {
    for (let k: i32 = 0; k < 3; k++) {
        let n: i32 = lad(k);
        println($"lad {n}");
    }
    return 0;
}
"#;
    assert_case("defer-ladder", source, false, "late\ns\nf2\nf1\nlad 0\nlate\nf1\nlad 9\ns\nf1\nlad 2\n", 0);
}

// ---------------------------------------------------------------------------
// Switch clauses.
// ---------------------------------------------------------------------------

/// A `defer` directly in a selected clause runs when the clause completes
/// normally: its deferred `return` decides the result.
#[test]
fn a_clause_defer_runs_on_normal_completion() {
    let source = r#"module sw;
func main(): i32 {
    switch (1) { case 1: defer { return 7; } }
    return 0;
}
"#;
    assert_case("clause-return", source, false, "", 7);
}

/// A print-only clause defer runs once at the end of the last case, at the
/// end of `default`, and before falling through to the next label; an
/// unselected clause and a value that matches no label run nothing. The
/// fall-through warning is still reported.
#[test]
fn a_print_only_clause_defer_runs_once_on_every_normal_exit() {
    let source = r#"module clauses;
import { println } from std.io;
func last(k: i32): void {
    switch (k) {
        case 1:
            println("one");
            break;
        case 2:
            defer { println("two deferred"); }
            println("two");
    }
    println("after last");
}
func dflt(k: i32): void {
    switch (k) {
        case 1:
            println("one");
            break;
        default:
            defer { println("default deferred"); }
            println("default");
    }
    println("after default");
}
func fall(k: i32): void {
    switch (k) {
        case 1:
            defer { println("one deferred"); }
            println("one");
        case 2:
            println("two");
            break;
    }
    println("after fall");
}
func main(): i32 {
    last(2);
    last(1);
    dflt(5);
    fall(1);
    fall(2);
    fall(9);
    return 0;
}
"#;
    let expected = "two\ntwo deferred\nafter last\n\
one\nafter last\n\
default\ndefault deferred\nafter default\n\
one\none deferred\ntwo\nafter fall\n\
two\nafter fall\n\
after fall\n";
    let runs = assert_case("clause-print", source, false, expected, 0);
    for run in &runs {
        assert!(run.compile_stderr.contains("W10002"), "the fall-through warning is kept:\n{}", run.compile_stderr);
    }
}

/// A braced clause body and a clause that ends in `break` already run their
/// registration once; they keep doing so.
#[test]
fn braced_and_breaking_clauses_keep_running_their_defer() {
    let source = r#"module clausecontrols;
import { println } from std.io;
func braced(k: i32): void {
    switch (k) {
        case 1: {
            defer { println("braced deferred"); }
            println("braced");
        }
        break;
    }
    println("after braced");
}
func broken(k: i32): void {
    switch (k) {
        case 1:
            defer { println("break deferred"); }
            println("break");
            break;
    }
    println("after break");
}
func main(): i32 {
    braced(1);
    broken(1);
    broken(2);
    switch (1) { case 1: { defer { return 7; } } }
    return 0;
}
"#;
    assert_case(
        "clause-controls",
        source,
        false,
        "braced\nbraced deferred\nafter braced\nbreak\nbreak deferred\nafter break\nafter break\n",
        7,
    );
}

// ---------------------------------------------------------------------------
// Loop initializers.
// ---------------------------------------------------------------------------

/// The reported program: a string initializer, a false condition, a `break`
/// in the body and a branch after the loop prints `after` with no leak.
#[test]
fn a_loop_initializer_is_released_on_the_false_condition() {
    let source = r#"module lp;
import { println } from std.io;
func main(): i32 {
    for (let s: String = $"text {1}"; false; ) {
        println(s);
        break;
    }
    if (true) { println("after"); }
    return 0;
}
"#;
    assert_case("loop-false", source, false, "after\n", 0);
}

/// Every way out of a three-clause loop releases its owned initializer
/// exactly once: zero trips, a later false test with a possible `break` and
/// a following branch, a taken `break`, `continue`, no `break`, no
/// following branch, and the same false and `break` exits of a loop whose
/// step clause calls a function.
#[test]
fn a_loop_initializer_is_released_once_on_every_exit() {
    let source = format!(
        r#"module loopcount;
import {{ println }} from std.io;
{COUNTED}
func step(n: i32): i32 {{
    return n + 1;
}}
func zeroTrips(): void {{
    for (let t: Tok = probe_tok_new(1); false; ) {{
        println("body");
        break;
    }}
    if (true) {{ println("after zero"); }}
}}
func laterFalse(): void {{
    let n: i32 = 0;
    for (let t: Tok = probe_tok_new(2); n < 2; n++) {{
        if (n == 5) {{ break; }}
    }}
    if (n == 2) {{ println("after later"); }}
}}
func takenBreak(): void {{
    for (let t: Tok = probe_tok_new(3); true; ) {{
        break;
    }}
    if (true) {{ println("after taken"); }}
}}
func withContinue(): void {{
    let n: i32 = 0;
    for (let t: Tok = probe_tok_new(4); n < 3; n++) {{
        if (n == 1) {{ continue; }}
        if (n == 7) {{ break; }}
    }}
    if (true) {{ println("after continue"); }}
}}
func noBreak(): void {{
    let n: i32 = 0;
    for (let t: Tok = probe_tok_new(5); n < 2; n++) {{
        println("spin");
    }}
    if (true) {{ println("after no break"); }}
}}
func noFollowing(): void {{
    let n: i32 = 0;
    for (let t: Tok = probe_tok_new(6); n < 2; n++) {{
        if (n == 5) {{ break; }}
    }}
}}
func flatBreak(): void {{
    let n: i32 = 0;
    for (let t: Tok = probe_tok_new(7); n < 3; n = step(n)) {{
        if (n == 1) {{ break; }}
    }}
    if (true) {{ println("after flat break"); }}
}}
func flatFalse(): void {{
    let n: i32 = 0;
    for (let t: Tok = probe_tok_new(8); n < 0; n = step(n)) {{
        break;
    }}
    if (true) {{ println("after flat false"); }}
}}
func flatExhausted(): void {{
    let n: i32 = 0;
    for (let t: Tok = probe_tok_new(9); n < 3; n = step(n)) {{
        if (n == 7) {{ break; }}
    }}
    if (true) {{ println("after flat exhausted"); }}
}}
func report(name: str, before: i32): void {{
    println($"{{name}} {{probe_freed() - before}}");
}}
func main(): i32 {{
    let before: i32 = probe_freed();
    zeroTrips(); report("zero", before);
    before = probe_freed();
    laterFalse(); report("later", before);
    before = probe_freed();
    takenBreak(); report("taken", before);
    before = probe_freed();
    withContinue(); report("continue", before);
    before = probe_freed();
    noBreak(); report("no break", before);
    before = probe_freed();
    noFollowing(); report("no following", before);
    before = probe_freed();
    flatBreak(); report("flat break", before);
    before = probe_freed();
    flatFalse(); report("flat false", before);
    before = probe_freed();
    flatExhausted(); report("flat exhausted", before);
    return 0;
}}
"#
    );
    let expected = "after zero\nzero 1\n\
after later\nlater 1\n\
after taken\ntaken 1\n\
after continue\ncontinue 1\n\
spin\nspin\nafter no break\nno break 1\n\
no following 1\n\
after flat break\nflat break 1\n\
after flat false\nflat false 1\n\
after flat exhausted\nflat exhausted 1\n";
    assert_case("loop-count", &source, true, expected, 0);
}

/// A string initializer of a loop whose step clause calls a function is
/// released once on a taken `break`, and once on the false test of a loop
/// that could break and is followed by a branch.
#[test]
fn a_flat_loop_string_initializer_is_released_once() {
    let source = r#"module flat;
import { println } from std.io;
func step(n: i32): i32 {
    return n + 1;
}
func main(): i32 {
    let n: i32 = 0;
    for (let s: String = $"flat {1}"; n < 3; n = step(n)) {
        println(s);
        if (n == 1) { break; }
    }
    if (true) { println("after break"); }
    let m: i32 = 0;
    for (let s: String = $"spent {2}"; m < 2; m = step(m)) {
        println(s);
        if (m == 9) { break; }
    }
    if (true) { println("after false"); }
    return 0;
}
"#;
    assert_case("flat-string", source, false, "flat 1\nflat 1\nafter break\nspent 2\nspent 2\nafter false\n", 0);
}

// ---------------------------------------------------------------------------
// Aggregate replacement.
// ---------------------------------------------------------------------------

/// The reported program: replacing a struct whose only owned field is a
/// fixed array of strings prints `end` with no leak.
#[test]
fn replacing_a_struct_with_an_owned_array_field_releases_the_old_value() {
    let source = r#"module m;
import { println } from std.io;
import { stringOf } from std.text;
struct H { xs: String[1]; }
func mk(): H { return H { xs: [stringOf("a")] }; }
func main(): i32 { let v: H = mk(); v = mk(); println("end"); return 0; }
"#;
    assert_case("replace", source, false, "end\n", 0);
}

/// The old element is released exactly once before the replacing store
/// completes, and the new element is released once at the end of its scope.
#[test]
fn the_old_element_is_released_before_the_replacement_is_stored() {
    let source = format!(
        r#"module order;
import {{ println }} from std.io;
{COUNTED}
struct H {{ xs: Tok[1]; id: i32; }}
func mk(id: i32): H {{
    return H {{ xs: [probe_tok_new(id)], id: id }};
}}
func run(): void {{
    let v: H = mk(1);
    v = mk(2);
    println($"stored {{probe_freed()}}");
    println($"holds {{v.id}}");
}}
func main(): i32 {{
    run();
    println($"end {{probe_freed()}}");
    return 0;
}}
"#
    );
    assert_case("replace-order", &source, true, "stored 1\nholds 2\nend 2\n", 0);
}

/// Replacing aggregates nested through struct and fixed-array fields
/// releases every old owned value once and keeps the new ones.
#[test]
fn replacing_a_nested_aggregate_releases_every_old_value_once() {
    let source = r#"module nestedagg;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Inner { xs: String[2]; }
struct Outer { inner: Inner; tag: String; }
struct H { xs: String[1]; }
struct Grid { cells: H[2]; }
func mkOuter(a: str): Outer {
    return Outer { inner: Inner { xs: [stringOf(a), stringOf("y")] }, tag: stringOf("t") };
}
func mkGrid(a: str): Grid {
    return Grid { cells: [H { xs: [stringOf(a)] }, H { xs: [stringOf("z")] }] };
}
func main(): i32 {
    let o: Outer = mkOuter("a");
    o = mkOuter("b");
    println(o.inner.xs[0]);
    let g: Grid = mkGrid("c");
    g = mkGrid("d");
    println(g.cells[0].xs[0]);
    return 0;
}
"#;
    assert_case("replace-nested", source, false, "b\nd\n", 0);
}

/// Replacing an aggregate that owns nothing stores the new values.
#[test]
fn replacing_an_aggregate_that_owns_nothing_stores_the_new_value() {
    let source = r#"module noowner;
import { println } from std.io;
struct P { xs: i32[2]; }
func mkP(k: i32): P {
    return P { xs: [k, k + 1] };
}
func main(): i32 {
    let p: P = mkP(1);
    p = mkP(5);
    println($"{p.xs[0]} {p.xs[1]}");
    return 0;
}
"#;
    assert_case("replace-copy", source, false, "5 6\n", 0);
}

/// A replacement whose right side reads the old value, through a lent
/// parameter or directly, sees the old value before it is released.
#[test]
fn a_replacement_that_reads_the_old_value_sees_it() {
    let source = r#"module rhs;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct H { xs: String[1]; }
func mk(): H { return H { xs: [stringOf("a")] }; }
func doubled(h: H): H {
    return H { xs: [$"{h.xs[0]}{h.xs[0]}"] };
}
func main(): i32 {
    let v: H = mk();
    v = doubled(v);
    println(v.xs[0]);
    v = H { xs: [clone(v.xs[0])] };
    println(v.xs[0]);
    return 0;
}
"#;
    assert_case("replace-rhs", source, false, "aa\naa\n", 0);
}

// ---------------------------------------------------------------------------
// Raw-alias stores.
// ---------------------------------------------------------------------------

/// The aggregate the raw-alias cases store into: a fixed array of strings
/// and a string.
const WRAP: &str = r#"import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Wrap { xs: String[2]; s: String; }
func mk(): String[2] { return [stringOf("a"), stringOf("bb")]; }
func wrap(): Wrap { return Wrap { xs: mk(), s: stringOf("ccc") }; }
"#;

/// Builds a raw-alias program whose `main` prints the result of `body`.
fn alias_program(module: &str, body: &str) -> String {
    format!("module {module};\n{WRAP}func probe(): void {{\n{body}\n}}\nfunc main(): i32 {{\n    probe();\n    return 0;\n}}\n")
}

/// A fixed-array field stored from the same field read through a raw
/// pointer to its own struct keeps its value.
#[test]
fn an_array_field_stored_from_its_raw_alias_keeps_the_value() {
    let source = alias_program(
        "aliasxs",
        "    let w: Wrap = wrap();\n    unsafe {\n        let p: raw Wrap = &w;\n        w.xs = p.xs;\n    }\n    println($\"{w.xs[0]} {w.xs[1]}\");",
    );
    assert_case("alias-array", &source, false, "a bb\n", 0);
}

/// A string field stored from the same field read through a raw pointer to
/// its own struct keeps its value.
#[test]
fn a_string_field_stored_from_its_raw_alias_keeps_the_value() {
    let source = alias_program(
        "aliass",
        "    let w: Wrap = wrap();\n    unsafe {\n        let p: raw Wrap = &w;\n        w.s = p.s;\n    }\n    println(w.s);",
    );
    assert_case("alias-string", &source, false, "ccc\n", 0);
}

/// The explicit `(*p).f` spelling is the same projection: a string field and
/// a fixed-array field stored from it keep their values.
#[test]
fn the_explicit_dereference_spelling_keeps_the_value() {
    let source = alias_program(
        "aliasderef",
        "    let w: Wrap = wrap();\n    unsafe {\n        let p: raw Wrap = &w;\n        w.s = (*p).s;\n    }\n    println(w.s);\n    let v: Wrap = wrap();\n    unsafe {\n        let q: raw Wrap = &v;\n        v.xs = (*q).xs;\n    }\n    println($\"{v.xs[0]} {v.xs[1]}\");",
    );
    assert_case("alias-deref", &source, false, "ccc\na bb\n", 0);
}

/// A store through one raw pointer whose right side copies the same field
/// through a second raw pointer to the same struct reads the old value.
#[test]
fn a_store_through_one_alias_from_another_reads_the_old_value() {
    let source = alias_program(
        "aliastwo",
        "    let w: Wrap = wrap();\n    unsafe {\n        let p: raw Wrap = &w;\n        let r: raw Wrap = &w;\n        p.s = clone(r.s);\n    }\n    println(w.s);",
    );
    assert_case("alias-two", &source, false, "ccc\n", 0);
}

/// An unrelated destination copied from a projection read through a raw
/// pointer keeps working: the copy holds the value and the source is kept.
#[test]
fn an_unrelated_copy_from_a_raw_projection_still_works() {
    let source = alias_program(
        "aliasunrelated",
        "    let w: Wrap = wrap();\n    let s: String = stringOf(\"x\");\n    unsafe {\n        let p: raw Wrap = &w;\n        s = clone(p.s);\n    }\n    println($\"{s} {w.s}\");",
    );
    assert_case("alias-unrelated", &source, false, "ccc ccc\n", 0);
}

// ---------------------------------------------------------------------------
// Pinned lent conditionals.
// ---------------------------------------------------------------------------

/// The generic lent callees the conditional cases pass their arms to: an
/// unmarked parameter and a `const` parameter, each printing what it saw.
const VIEWS: &str = r#"func view<T>(a: T, b: i32): i32 {
    println($"view {a} {b}");
    return b;
}
func viewc<T>(const a: T, b: i32): i32 {
    println($"const {a} {b}");
    return b;
}
"#;

/// A conditional of two lent parameters, passed to an unmarked and to a
/// `const` lent parameter ahead of a `k++` argument, reads the chosen arm
/// after the earlier argument's value is fixed and leaves both arms with the
/// caller: at `T = String` the caller prints both strings afterwards and they
/// are released once, at `T = i32` the results are the plain values.
#[test]
fn a_pinned_lent_conditional_leaves_both_arms_with_the_caller() {
    let source = format!(
        r#"module lendcond;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{VIEWS}func plain<T>(run: bool, a: T, b: T, i: i32): i32 {{
    let k: i32 = i;
    let r: i32 = view<T>(run ? a : b, k++);
    return r + viewc<T>(run ? a : b, k++) + k;
}}
func main(): i32 {{
    let a: String = stringOf("left");
    let b: String = stringOf("right");
    let n: i32 = plain<String>(true, a, b, 5);
    println($"sum {{n}}");
    n = plain<String>(false, a, b, 1);
    println($"sum {{n}}");
    n = plain<i32>(true, 3, 4, 5);
    println($"sum {{n}}");
    n = plain<i32>(false, 3, 4, 1);
    println($"sum {{n}}");
    println($"{{a}} {{b}}");
    return 0;
}}
"#
    );
    let expected = "view left 5\nconst left 6\nsum 18\n\
view right 1\nconst right 2\nsum 6\n\
view 3 5\nconst 3 6\nsum 18\n\
view 4 1\nconst 4 2\nsum 6\n\
left right\n";
    assert_case("lend-cond", &source, false, expected, 0);
}

/// The same pinned conditional passed to a non-generic `str` parameter: at
/// `T = String` each arm widens to a view of the caller's string, and at
/// `T = str` the view passes unchanged; both strings stay alive.
#[test]
fn a_pinned_lent_conditional_widened_to_a_view_leaves_both_arms_with_the_caller() {
    let source = r#"module lendwide;
import { println } from std.io;
import { String, stringOf } from std.text;
func measure(a: str, b: i32): i32 {
    return i32(len(a)) * 10 + b;
}
func widened<T>(run: bool, a: T, b: T, i: i32): i32 {
    let k: i32 = i;
    return measure(run ? a : b, k++) + k;
}
func main(): i32 {
    let a: String = stringOf("left");
    let b: String = stringOf("right");
    let n: i32 = widened<String>(true, a, b, 5);
    println($"wide {n}");
    n = widened<String>(false, a, b, 5);
    println($"wide {n}");
    n = widened<str>(true, "ab", "cde", 1);
    println($"wide {n}");
    n = widened<str>(false, "ab", "cde", 1);
    println($"wide {n}");
    println($"{a} {b}");
    return 0;
}
"#;
    assert_case("lend-wide", source, false, "wide 51\nwide 61\nwide 23\nwide 33\nleft right\n", 0);
}

/// Owned `take` parameters read through a pinned lent conditional are only
/// lent: both stay readable after the call and are released once when the
/// function ends.
#[test]
fn owned_arms_read_through_a_pinned_lent_conditional_stay_owned() {
    let source = format!(
        r#"module lendowned;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{VIEWS}func owned<T>(run: bool, take a: T, take b: T, i: i32): i32 {{
    let k: i32 = i;
    let r: i32 = view<T>(run ? a : b, k++);
    r = r + viewc<T>(a, k++);
    return r + view<T>(b, k++);
}}
func main(): i32 {{
    let n: i32 = owned<String>(true, stringOf("left"), stringOf("right"), 5);
    println($"sum {{n}}");
    n = owned<String>(false, stringOf("left"), stringOf("right"), 5);
    println($"sum {{n}}");
    n = owned<i32>(false, 3, 4, 5);
    println($"sum {{n}}");
    return 0;
}}
"#
    );
    let expected = "view left 5\nconst left 6\nview right 7\nsum 18\n\
view right 5\nconst left 6\nview right 7\nsum 18\n\
view 4 5\nconst 3 6\nview 4 7\nsum 18\n";
    assert_case("lend-owned", &source, false, expected, 0);
}

/// A pinned lent conditional whose second arm is a fresh call: the chosen
/// fresh value is lent to the callee and released once after the call, an
/// unevaluated arm's `take` source is released once when the function ends,
/// and the lent arm stays with the caller.
#[test]
fn a_pinned_lent_conditional_with_a_fresh_arm_releases_the_fresh_value_once() {
    let source = format!(
        r#"module lendfresh;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{VIEWS}func pick<T>(take x: T): T {{
    return x;
}}
func fresh<T>(run: bool, a: T, take c: T, i: i32): i32 {{
    let k: i32 = i;
    let r: i32 = view<T>(run ? a : pick<T>(take c), k++);
    return r + k;
}}
func freshc<T>(run: bool, a: T, take c: T, i: i32): i32 {{
    let k: i32 = i;
    let r: i32 = viewc<T>(run ? a : pick<T>(take c), k++);
    return r + k;
}}
func main(): i32 {{
    let a: String = stringOf("left");
    let n: i32 = fresh<String>(true, a, stringOf("spare"), 5);
    println($"sum {{n}}");
    n = fresh<String>(false, a, stringOf("made"), 5);
    println($"sum {{n}}");
    n = freshc<String>(false, a, stringOf("made"), 1);
    println($"sum {{n}}");
    n = fresh<i32>(true, 3, 9, 5);
    println($"sum {{n}}");
    n = freshc<i32>(false, 3, 9, 1);
    println($"sum {{n}}");
    println(a);
    return 0;
}}
"#
    );
    let expected = "view left 5\nsum 11\n\
view made 5\nsum 11\n\
const made 1\nsum 3\n\
view 3 5\nsum 11\n\
const 9 1\nsum 3\n\
left\n";
    assert_case("lend-fresh", &source, false, expected, 0);
}

/// The fresh-arm shape at a counted handle instance: a chosen fresh handle
/// is released exactly once by the call, an unevaluated arm's source exactly
/// once by the function, and the caller's lent handle not at all until its
/// own scope ends.
#[test]
fn a_counted_fresh_arm_is_released_exactly_once() {
    let source = format!(
        r#"module lendfreshcount;
import {{ println }} from std.io;
{COUNTED}
func pair<T>(a: T, b: i32): i32 {{
    return b;
}}
func pick<T>(take x: T): T {{
    return x;
}}
func fresh<T>(run: bool, a: T, take c: T, i: i32): i32 {{
    let k: i32 = i;
    let r: i32 = pair<T>(run ? a : pick<T>(take c), k++);
    return r + k;
}}
func probe(): void {{
    let t: Tok = probe_tok_new(1);
    let before: i32 = probe_freed();
    let r: i32 = fresh<Tok>(false, t, probe_tok_new(2), 5);
    println($"fresh {{probe_freed() - before}} {{r}}");
    before = probe_freed();
    r = fresh<Tok>(true, t, probe_tok_new(3), 5);
    println($"spare {{probe_freed() - before}} {{r}}");
    before = probe_freed();
    r = pair<Tok>(t, 7);
    println($"kept {{probe_freed() - before}} {{r}}");
}}
func main(): i32 {{
    let before: i32 = probe_freed();
    probe();
    println($"end {{probe_freed() - before}}");
    return 0;
}}
"#
    );
    assert_case("lend-fresh-count", &source, true, "fresh 1 11\nspare 1 11\nkept 0 7\nend 3\n", 0);
}

/// A pinned lent conditional in the right operand of a `&&` loop condition
/// is re-evaluated on every test without moving or releasing either arm: the
/// loop sees the chosen arm on each pass and the caller's strings stay alive.
#[test]
fn a_pinned_lent_conditional_in_a_loop_condition_leaves_both_arms_with_the_caller() {
    let source = format!(
        r#"module lendloop;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{VIEWS}func looped<T>(run: bool, a: T, b: T): i32 {{
    let k: i32 = 0;
    while (k < 3 && view<T>(run ? a : b, k++) >= 0) {{ }}
    return k;
}}
func loopedc<T>(run: bool, a: T, b: T): i32 {{
    let k: i32 = 0;
    while (k < 2 && viewc<T>(run ? a : b, k++) >= 0) {{ }}
    return k;
}}
func main(): i32 {{
    let a: String = stringOf("left");
    let b: String = stringOf("right");
    let n: i32 = looped<String>(true, a, b);
    println($"passes {{n}}");
    n = looped<String>(false, a, b);
    println($"passes {{n}}");
    n = loopedc<String>(true, a, b);
    println($"passes {{n}}");
    n = looped<i32>(false, 3, 4);
    println($"passes {{n}}");
    println($"{{a}} {{b}}");
    return 0;
}}
"#
    );
    let expected = "view left 0\nview left 1\nview left 2\npasses 3\n\
view right 0\nview right 1\nview right 2\npasses 3\n\
const left 0\nconst left 1\npasses 2\n\
view 4 0\nview 4 1\nview 4 2\npasses 3\n\
left right\n";
    assert_case("lend-loop", &source, false, expected, 0);
}

/// A pinned lent conditional that is a whole `while` condition's call
/// argument, not behind `&&`, is re-evaluated on every test, including the
/// final false one, without moving or releasing either arm.
#[test]
fn a_pinned_lent_conditional_as_the_whole_loop_condition_leaves_both_arms_with_the_caller() {
    let source = format!(
        r#"module lendwhile;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{VIEWS}func looped<T>(run: bool, a: T, b: T): i32 {{
    let k: i32 = 0;
    while (view<T>(run ? a : b, k++) < 3) {{ }}
    return k;
}}
func loopedc<T>(run: bool, a: T, b: T): i32 {{
    let k: i32 = 1;
    while (viewc<T>(run ? a : b, k++) < 2) {{ }}
    return k;
}}
func main(): i32 {{
    let a: String = stringOf("left");
    let b: String = stringOf("right");
    let n: i32 = looped<String>(true, a, b);
    println($"passes {{n}}");
    n = looped<String>(false, a, b);
    println($"passes {{n}}");
    n = loopedc<String>(false, a, b);
    println($"passes {{n}}");
    n = looped<i32>(false, 3, 4);
    println($"passes {{n}}");
    n = loopedc<i32>(true, 3, 4);
    println($"passes {{n}}");
    println($"{{a}} {{b}}");
    return 0;
}}
"#
    );
    let expected = "view left 0\nview left 1\nview left 2\nview left 3\npasses 4\n\
view right 0\nview right 1\nview right 2\nview right 3\npasses 4\n\
const right 1\nconst right 2\npasses 3\n\
view 4 0\nview 4 1\nview 4 2\nview 4 3\npasses 4\n\
const 3 1\nconst 3 2\npasses 3\n\
left right\n";
    assert_case("lend-while", &source, false, expected, 0);
}

/// An indexed arm of a pinned lent conditional in a loop condition reads its
/// base and then its index where the index is written, before the later
/// `k++` argument changes it: at `T = i32` each test sees `xs[k]` for the
/// `k` the test started with, behind `&&` and as the whole condition.
#[test]
fn an_indexed_arm_of_a_pinned_lent_conditional_reads_its_index_first() {
    let source = format!(
        r#"module lendindex;
import {{ println }} from std.io;
{VIEWS}func idx<T>(run: bool, xs: T[3], b: T): i32 {{
    let k: i32 = 0;
    while (k < 2 && view<T>(run ? xs[k] : b, k++) >= 0) {{ }}
    return k;
}}
func idxw<T>(run: bool, xs: T[3], b: T): i32 {{
    let k: i32 = 0;
    while (view<T>(run ? xs[k] : b, k++) < 1) {{ }}
    return k;
}}
func main(): i32 {{
    let xs: i32[3] = [10, 20, 30];
    println($"idx {{idx<i32>(true, xs, 99)}}");
    println($"idx {{idx<i32>(false, xs, 99)}}");
    println($"idxw {{idxw<i32>(true, xs, 99)}}");
    println($"idxw {{idxw<i32>(false, xs, 99)}}");
    return 0;
}}
"#
    );
    let expected = "view 10 0\nview 20 1\nidx 2\n\
view 99 0\nview 99 1\nidx 2\n\
view 10 0\nview 20 1\nidxw 2\n\
view 99 0\nview 99 1\nidxw 2\n";
    assert_case("lend-index", &source, false, expected, 0);
}

/// A pinned lent conditional in a loop condition whose own condition reads
/// the loop counter reads it before the later `k++` argument changes it, as
/// the whole condition and behind `&&`: the first test chooses the first arm
/// and the second test the second, at `T = i32` and at `T = String`, where
/// the caller's strings stay intact and are released once.
#[test]
fn a_pinned_lent_conditional_reads_its_condition_first() {
    let source = format!(
        r#"module lendcondorder;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{VIEWS}func looped<T>(a: T, b: T): i32 {{
    let k: i32 = 0;
    while (view<T>(k == 0 ? a : b, k++) < 1) {{ }}
    return k;
}}
func anded<T>(a: T, b: T): i32 {{
    let k: i32 = 0;
    while (k < 2 && view<T>(k == 0 ? a : b, k++) >= 0) {{ }}
    return k;
}}
func main(): i32 {{
    println($"looped {{looped<i32>(1, 2)}}");
    println($"anded {{anded<i32>(1, 2)}}");
    let a: String = stringOf("A");
    let b: String = stringOf("B");
    println($"looped {{looped<String>(a, b)}}");
    println($"anded {{anded<String>(a, b)}}");
    println($"{{a}} {{b}}");
    return 0;
}}
"#
    );
    let expected = "view 1 0\nview 2 1\nlooped 2\n\
view 1 0\nview 2 1\nanded 2\n\
view A 0\nview B 1\nlooped 2\n\
view A 0\nview B 1\nanded 2\n\
A B\n";
    assert_case("lend-cond-order", &source, false, expected, 0);
}

/// A pinned lent conditional used as a dot-call receiver is the first
/// argument of the call it spells, so it is lent the same way: an unmarked
/// and a `const` receiver ahead of a `k++` argument read the chosen arm and
/// leave both arms with the caller.
#[test]
fn a_pinned_lent_conditional_as_a_dot_call_receiver_leaves_both_arms_with_the_caller() {
    let source = format!(
        r#"module lenddot;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{VIEWS}func dotted<T>(run: bool, a: T, b: T, i: i32): i32 {{
    let k: i32 = i;
    let r: i32 = (run ? a : b).view(k++);
    return r + (run ? a : b).viewc(k++) + k;
}}
func main(): i32 {{
    let a: String = stringOf("left");
    let b: String = stringOf("right");
    let n: i32 = dotted<String>(true, a, b, 5);
    println($"sum {{n}}");
    n = dotted<String>(false, a, b, 1);
    println($"sum {{n}}");
    n = dotted<i32>(true, 3, 4, 5);
    println($"sum {{n}}");
    n = dotted<i32>(false, 3, 4, 1);
    println($"sum {{n}}");
    println($"{{a}} {{b}}");
    return 0;
}}
"#
    );
    let expected = "view left 5\nconst left 6\nsum 18\n\
view right 1\nconst right 2\nsum 6\n\
view 3 5\nconst 3 6\nsum 18\n\
view 4 1\nconst 4 2\nsum 6\n\
left right\n";
    assert_case("lend-dot", &source, false, expected, 0);
}

/// The generic callee and the fresh-value maker the fixed-array cases use.
const PAIR: &str = r#"func pair<T>(a: T, b: i32): i32 {
    return b;
}
func pick<T>(take x: T): T {
    return x;
}
func arm<T>(run: bool, a: T, b: T, i: i32): i32 {
    let k: i32 = i;
    let r: i32 = pair<T>(run ? a : b, k++);
    return r + k;
}
func fresh<T>(run: bool, a: T, take c: T, i: i32): i32 {
    let k: i32 = i;
    let r: i32 = pair<T>(run ? a : pick<T>(take c), k++);
    return r + k;
}
"#;

/// A pinned lent conditional at fixed-array instances, `i32[2]` and
/// `String[1]`, builds as valid C, passes the chosen arm after the `k++`
/// argument's value is fixed, and leaves both of the caller's arrays intact;
/// the fresh-arm form releases the fresh array once.
#[test]
fn a_pinned_lent_conditional_at_a_fixed_array_instance_leaves_both_arms_with_the_caller() {
    let source = format!(
        r#"module lendarray;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{PAIR}func main(): i32 {{
    let xs: i32[2] = [1, 2];
    let ys: i32[2] = [3, 4];
    let ss: String[1] = [stringOf("left")];
    let ts: String[1] = [stringOf("right")];
    println($"ints {{arm<i32[2]>(true, xs, ys, 5)}} {{arm<i32[2]>(false, xs, ys, 1)}}");
    println($"strings {{arm<String[1]>(true, ss, ts, 5)}} {{arm<String[1]>(false, ss, ts, 1)}}");
    println($"fresh {{fresh<String[1]>(false, ss, [stringOf("made")], 5)}} {{fresh<String[1]>(true, ss, [stringOf("spare")], 1)}}");
    println($"fresh ints {{fresh<i32[2]>(false, xs, [7, 8], 5)}} {{fresh<i32[2]>(true, xs, [7, 8], 1)}}");
    println($"{{xs[0]}} {{xs[1]}} {{ys[0]}} {{ys[1]}}");
    println($"{{ss[0]}} {{ts[0]}}");
    return 0;
}}
"#
    );
    let expected = "ints 11 3\nstrings 11 3\nfresh 11 3\nfresh ints 11 3\n1 2 3 4\nleft right\n";
    assert_case("lend-array", &source, false, expected, 0);
}

/// The fixed-array shapes at a counted `Tok[1]` instance: a conditional of
/// lent arrays releases nothing, a chosen fresh array is released exactly
/// once by the call, an unevaluated arm's source exactly once by the
/// function, and the caller's arrays once each at the end of their scope.
#[test]
fn a_counted_fixed_array_conditional_releases_only_the_fresh_value() {
    let source = format!(
        r#"module lendarraycount;
import {{ println }} from std.io;
{COUNTED}
{PAIR}func probe(): void {{
    let t: Tok[1] = [probe_tok_new(1)];
    let u: Tok[1] = [probe_tok_new(2)];
    let before: i32 = probe_freed();
    let r: i32 = arm<Tok[1]>(true, t, u, 5);
    r = r + arm<Tok[1]>(false, t, u, 5);
    println($"lent {{probe_freed() - before}} {{r}}");
    before = probe_freed();
    r = fresh<Tok[1]>(false, t, [probe_tok_new(3)], 5);
    println($"fresh {{probe_freed() - before}} {{r}}");
    before = probe_freed();
    r = fresh<Tok[1]>(true, t, [probe_tok_new(4)], 5);
    println($"spare {{probe_freed() - before}} {{r}}");
}}
func main(): i32 {{
    let before: i32 = probe_freed();
    probe();
    println($"end {{probe_freed() - before}}");
    return 0;
}}
"#
    );
    assert_case("lend-array-count", &source, true, "lent 0 22\nfresh 1 11\nspare 1 11\nend 4\n", 0);
}

/// Controls that keep moving: a conditional of owned locals stored into an
/// owned binding, into a struct-literal field ahead of a `k++` field, and
/// passed to a `take` parameter ahead of a `k++` argument moves the chosen
/// arm; the other arm is released once when the function ends.
#[test]
fn an_owning_consumer_of_a_conditional_still_moves_the_chosen_arm() {
    let source = r#"module movecond;
import { println } from std.io;
import { String, stringOf } from std.text;
struct S<T> { f: T; g: i32; }
func sink<T>(take x: T, b: i32): i32 {
    println($"sink {x} {b}");
    return b;
}
func bind<T>(run: bool, take first: T, take second: T): T {
    let a2: T = first;
    let b2: T = second;
    let x: T = run ? a2 : b2;
    return x;
}
func build<T>(run: bool, take first: T, take second: T, i: i32): S<T> {
    let k: i32 = i;
    let a2: T = first;
    let b2: T = second;
    let s: S<T> = S<T> { f: run ? a2 : b2, g: k++ };
    return s;
}
func give<T>(run: bool, take first: T, take second: T, i: i32): i32 {
    let k: i32 = i;
    let a2: T = first;
    let b2: T = second;
    let r: i32 = sink<T>(run ? a2 : b2, k++);
    return r + k;
}
func main(): i32 {
    let x: String = bind<String>(true, stringOf("p"), stringOf("q"));
    let y: String = bind<String>(false, stringOf("p"), stringOf("q"));
    println($"{x} {y}");
    let s: S<String> = build<String>(false, stringOf("m"), stringOf("n"), 4);
    let t: S<String> = build<String>(true, stringOf("m"), stringOf("n"), 4);
    println($"{s.f} {s.g} {t.f} {t.g}");
    let n: i32 = give<String>(true, stringOf("u"), stringOf("v"), 7);
    println($"sum {n}");
    n = give<String>(false, stringOf("u"), stringOf("v"), 7);
    println($"sum {n}");
    let c: S<i32> = build<i32>(true, 1, 2, 4);
    let d: i32 = bind<i32>(false, 1, 2);
    println($"{d} {c.f} {c.g}");
    n = give<i32>(false, 1, 2, 7);
    println($"sum {n}");
    return 0;
}
"#;
    let expected = "p q\nn 4 m 4\n\
sink u 7\nsum 15\n\
sink v 7\nsum 15\n\
2 1 4\n\
sink 2 7\nsum 15\n";
    assert_case("move-cond", source, false, expected, 0);
}

/// The owning controls at a counted handle instance: the binding and the
/// struct field each hold the chosen handle until their own scope ends while
/// the other arm is released when the function returns, and the `take`
/// callee releases the chosen handle itself before the call returns.
#[test]
fn a_counted_owning_consumer_of_a_conditional_takes_the_chosen_arm() {
    let source = format!(
        r#"module movecondcount;
import {{ println }} from std.io;
{COUNTED}
struct S<T> {{ f: T; g: i32; }}
func sink<T>(take x: T, b: i32): i32 {{
    return b;
}}
func bind<T>(run: bool, take first: T, take second: T): T {{
    let a2: T = first;
    let b2: T = second;
    let x: T = run ? a2 : b2;
    return x;
}}
func build<T>(run: bool, take first: T, take second: T, i: i32): S<T> {{
    let k: i32 = i;
    let a2: T = first;
    let b2: T = second;
    let s: S<T> = S<T> {{ f: run ? a2 : b2, g: k++ }};
    return s;
}}
func give<T>(run: bool, take first: T, take second: T, i: i32): i32 {{
    let k: i32 = i;
    let a2: T = first;
    let b2: T = second;
    let before: i32 = probe_freed();
    let r: i32 = sink<T>(run ? a2 : b2, k++);
    println($"transfer {{probe_freed() - before}}");
    return r + k;
}}
func bound(run: bool): void {{
    let before: i32 = probe_freed();
    let x: Tok = bind<Tok>(run, probe_tok_new(1), probe_tok_new(2));
    println($"bind {{probe_freed() - before}}");
}}
func built(run: bool): void {{
    let before: i32 = probe_freed();
    let s: S<Tok> = build<Tok>(run, probe_tok_new(3), probe_tok_new(4), 6);
    println($"build {{probe_freed() - before}} {{s.g}}");
}}
func main(): i32 {{
    let before: i32 = probe_freed();
    bound(true);
    println($"bound {{probe_freed() - before}}");
    before = probe_freed();
    built(false);
    println($"built {{probe_freed() - before}}");
    before = probe_freed();
    let n: i32 = give<Tok>(true, probe_tok_new(5), probe_tok_new(6), 7);
    println($"given {{probe_freed() - before}} {{n}}");
    return 0;
}}
"#
    );
    let expected = "bind 1\nbound 2\nbuild 1 6\nbuilt 2\ntransfer 1\ngiven 2 15\n";
    assert_case("move-cond-count", &source, true, expected, 0);
}


// ---------------------------------------------------------------------------
// Discarded generic struct conditionals.
// ---------------------------------------------------------------------------

/// The generic functions the discarded-conditional cases call. Each
/// evaluates a struct conditional for its effect only, then returns the
/// parameters the chosen arm read: `dis` returns `x`, `both` returns `x` and
/// `y`, and `shown`, whose arms make a field with a direct `note` call, shows
/// which arm was evaluated.
const DISCARDS: &str = r#"struct W<T> { v: T; s: String; }
struct P<T> { a: T; b: T; }
func dis<T>(ok: bool, c: bool, take x: T, take y: T): T {
    ok ? W<T> { v: x, s: c ? stringOf("p") : stringOf("q") } : W<T> { v: y, s: stringOf("z") };
    return x;
}
func both<T>(ok: bool, c: bool, take x: T, take y: T): P<T> {
    ok ? W<T> { v: x, s: c ? stringOf("p") : stringOf("q") } : W<T> { v: y, s: stringOf("z") };
    return P<T> { a: x, b: y };
}
func shown<T>(ok: bool, take x: T, take y: T): P<T> {
    ok ? W<T> { v: x, s: note("p") } : W<T> { v: y, s: note("z") };
    return P<T> { a: x, b: y };
}
"#;

/// A discarded struct conditional in a generic body whose arm reads a `take`
/// parameter of type `T` evaluates the chosen arm and reads the parameter
/// without moving it: at `T = String`, `i32` and a struct with an owned
/// field, for both conditions and both inner choices, the returned `x`, and
/// `x` and `y` returned together, hold the caller's values, the chosen arm's
/// call runs once, and every fresh value and argument is released once.
#[test]
fn a_discarded_generic_struct_conditional_reads_its_parameters_without_moving_them() {
    let source = format!(
        r#"module discardgeneric;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
func note(t: str): String {{
    println($"arm {{t}}");
    return stringOf(t);
}}
{DISCARDS}struct Box {{ name: String; n: i32; }}
func box(name: str, n: i32): Box {{
    return Box {{ name: stringOf(name), n: n }};
}}
func strings(ok: bool, c: bool): void {{
    let r: String = dis<String>(ok, c, stringOf("xx"), stringOf("yy"));
    let p: P<String> = both<String>(ok, c, stringOf("xx"), stringOf("yy"));
    let s: P<String> = shown<String>(ok, stringOf("xx"), stringOf("yy"));
    println($"string [{{r}}] [{{p.a}}] [{{p.b}}] [{{s.a}}] [{{s.b}}]");
}}
func ints(ok: bool, c: bool): void {{
    let r: i32 = dis<i32>(ok, c, 11, 22);
    let p: P<i32> = both<i32>(ok, c, 11, 22);
    let s: P<i32> = shown<i32>(ok, 11, 22);
    println($"int {{r}} {{p.a}} {{p.b}} {{s.a}} {{s.b}}");
}}
func boxes(ok: bool, c: bool): void {{
    let r: Box = dis<Box>(ok, c, box("bx", 1), box("by", 2));
    let p: P<Box> = both<Box>(ok, c, box("bx", 1), box("by", 2));
    let s: P<Box> = shown<Box>(ok, box("bx", 1), box("by", 2));
    println($"box [{{r.name}}] {{r.n}} [{{p.a.name}}] {{p.a.n}} [{{p.b.name}}] {{p.b.n}} [{{s.a.name}}] [{{s.b.name}}]");
}}
func all(ok: bool, c: bool): void {{
    strings(ok, c);
    ints(ok, c);
    boxes(ok, c);
}}
func main(): i32 {{
    all(true, true);
    all(true, false);
    all(false, true);
    all(false, false);
    return 0;
}}
"#
    );
    let mut expected = String::new();
    for label in ["p", "p", "z", "z"] {
        expected.push_str(&format!(
            "arm {label}\nstring [xx] [xx] [yy] [xx] [yy]\narm {label}\nint 11 11 22 11 22\narm {label}\nbox [bx] 1 [bx] 1 [by] 2 [bx] [by]\n"
        ));
    }
    assert_case("discard-generic", &source, false, &expected, 0);
}

/// The discarded conditional at a counted handle instance: the call that
/// returns `x` releases only `y`, the calls that return both release
/// nothing, and the returned handles are released once each when the
/// caller's bindings end, for every condition and inner choice.
#[test]
fn a_counted_discarded_generic_struct_conditional_releases_each_value_once() {
    let source = format!(
        r#"module discardcount;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{COUNTED}
func note(t: str): String {{
    return stringOf(t);
}}
{DISCARDS}func probe(ok: bool, c: bool): void {{
    let before: i32 = probe_freed();
    let r: Tok = dis<Tok>(ok, c, probe_tok_new(1), probe_tok_new(2));
    println($"dis {{probe_freed() - before}}");
    before = probe_freed();
    let p: P<Tok> = both<Tok>(ok, c, probe_tok_new(3), probe_tok_new(4));
    println($"both {{probe_freed() - before}}");
    before = probe_freed();
    let s: P<Tok> = shown<Tok>(ok, probe_tok_new(5), probe_tok_new(6));
    println($"shown {{probe_freed() - before}}");
}}
func run(ok: bool, c: bool): void {{
    let before: i32 = probe_freed();
    probe(ok, c);
    println($"end {{probe_freed() - before}}");
}}
func main(): i32 {{
    run(true, true);
    run(true, false);
    run(false, true);
    run(false, false);
    return 0;
}}
"#
    );
    let expected = "dis 1\nboth 0\nshown 0\nend 6\n".repeat(4);
    assert_case("discard-count", &source, true, &expected, 0);
}

/// The control: the same discarded struct conditionals written with the
/// concrete types, at `String` and at the counted handle, read their
/// parameters without moving them, run the chosen arm's call once, and
/// release every value once.
#[test]
fn a_discarded_concrete_struct_conditional_reads_its_parameters_without_moving_them() {
    let source = format!(
        r#"module discardconcrete;
import {{ println }} from std.io;
import {{ String, stringOf }} from std.text;
{COUNTED}
func note(t: str): String {{
    println($"arm {{t}}");
    return stringOf(t);
}}
struct WS {{ v: String; s: String; }}
struct PS {{ a: String; b: String; }}
struct WT {{ v: Tok; s: String; }}
struct PT {{ a: Tok; b: Tok; }}
func disS(ok: bool, c: bool, take x: String, take y: String): String {{
    ok ? WS {{ v: x, s: c ? stringOf("p") : stringOf("q") }} : WS {{ v: y, s: stringOf("z") }};
    return x;
}}
func bothS(ok: bool, c: bool, take x: String, take y: String): PS {{
    ok ? WS {{ v: x, s: c ? stringOf("p") : stringOf("q") }} : WS {{ v: y, s: stringOf("z") }};
    return PS {{ a: x, b: y }};
}}
func shownS(ok: bool, take x: String, take y: String): PS {{
    ok ? WS {{ v: x, s: note("p") }} : WS {{ v: y, s: note("z") }};
    return PS {{ a: x, b: y }};
}}
func disT(ok: bool, c: bool, take x: Tok, take y: Tok): Tok {{
    ok ? WT {{ v: x, s: c ? stringOf("p") : stringOf("q") }} : WT {{ v: y, s: stringOf("z") }};
    return x;
}}
func bothT(ok: bool, c: bool, take x: Tok, take y: Tok): PT {{
    ok ? WT {{ v: x, s: c ? stringOf("p") : stringOf("q") }} : WT {{ v: y, s: stringOf("z") }};
    return PT {{ a: x, b: y }};
}}
func shownT(ok: bool, take x: Tok, take y: Tok): PT {{
    ok ? WT {{ v: x, s: note("p") }} : WT {{ v: y, s: note("z") }};
    return PT {{ a: x, b: y }};
}}
func probe(ok: bool, c: bool): void {{
    let r: String = disS(ok, c, stringOf("xx"), stringOf("yy"));
    let p: PS = bothS(ok, c, stringOf("xx"), stringOf("yy"));
    let s: PS = shownS(ok, stringOf("xx"), stringOf("yy"));
    println($"string [{{r}}] [{{p.a}}] [{{p.b}}] [{{s.a}}] [{{s.b}}]");
    let before: i32 = probe_freed();
    let t: Tok = disT(ok, c, probe_tok_new(1), probe_tok_new(2));
    println($"dis {{probe_freed() - before}}");
    before = probe_freed();
    let q: PT = bothT(ok, c, probe_tok_new(3), probe_tok_new(4));
    println($"both {{probe_freed() - before}}");
    before = probe_freed();
    let u: PT = shownT(ok, probe_tok_new(5), probe_tok_new(6));
    println($"shown {{probe_freed() - before}}");
}}
func run(ok: bool, c: bool): void {{
    let before: i32 = probe_freed();
    probe(ok, c);
    println($"end {{probe_freed() - before}}");
}}
func main(): i32 {{
    run(true, true);
    run(true, false);
    run(false, true);
    run(false, false);
    return 0;
}}
"#
    );
    let mut expected = String::new();
    for label in ["p", "p", "z", "z"] {
        expected.push_str(&format!("arm {label}\nstring [xx] [xx] [yy] [xx] [yy]\ndis 1\nboth 0\narm {label}\nshown 0\nend 6\n"));
    }
    assert_case("discard-concrete", &source, true, &expected, 0);
}

// ---------------------------------------------------------------------------
// Assigned conditionals reading the destination.
// ---------------------------------------------------------------------------

/// The string pair and the arm marker the assigned-conditional cases share.
const PAIRS: &str = r#"import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
func note(t: str): String {
    println($"arm {t}");
    return stringOf(t);
}
"#;

/// A literal arm field that reads another field of the assigned binding
/// takes the old field's value: the chosen arm runs, the new value holds the
/// old `b` and the fresh string, and the old `a` is released once; the other
/// arm replaces both fields.
#[test]
fn an_assigned_conditional_arm_reading_a_field_of_the_destination_sees_the_old_value() {
    let source = format!(
        r#"module assignplain;
{PAIRS}func plain(ok: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = ok ? Pair {{ a: p.b, b: note("n") }} : Pair {{ a: note("s"), b: note("t") }};
    println($"plain {{p.a}} {{p.b}}");
}}
func main(): i32 {{
    plain(true);
    plain(false);
    return 0;
}}
"#
    );
    assert_case("assign-plain", &source, false, "arm n\nplain b0 n\narm s\narm t\nplain s t\n", 0);
}

/// The same read through a conditional field of the chosen arm, for every
/// pair of conditions: the inner choice of the binding's own field keeps
/// the old value, the inner fresh choice runs its call, and the other outer
/// arm replaces both fields.
#[test]
fn an_assigned_conditional_with_a_conditional_field_reading_the_destination_sees_the_old_value() {
    let source = format!(
        r#"module assigncond;
{PAIRS}func cond(ok: bool, c: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = ok ? Pair {{ a: c ? p.a : note("x"), b: note("y") }} : Pair {{ a: note("s"), b: note("t") }};
    println($"cond {{p.a}} {{p.b}}");
}}
func main(): i32 {{
    cond(true, true);
    cond(true, false);
    cond(false, true);
    cond(false, false);
    return 0;
}}
"#
    );
    let expected = "arm y\ncond a0 y\n\
arm x\narm y\ncond x y\n\
arm s\narm t\ncond s t\n\
arm s\narm t\ncond s t\n";
    assert_case("assign-cond", &source, false, expected, 0);
}

/// A literal arm that reads the assigned binding's owned fixed-array field
/// keeps the old array: both elements keep their values and the old string
/// field is released once; the other arm stores a fresh array.
#[test]
fn an_assigned_conditional_arm_reading_a_fixed_array_field_of_the_destination_sees_the_old_value() {
    let source = format!(
        r#"module assignarray;
{PAIRS}struct FA {{ xs: String[2]; s: String; }}
func arr(t: str): String[2] {{
    return [stringOf(t), $"{{t}}2"];
}}
func fixed(ok: bool): void {{
    let f: FA = FA {{ xs: arr("a"), s: stringOf("s0") }};
    f = ok ? FA {{ xs: f.xs, s: note("y") }} : FA {{ xs: arr("b"), s: note("t") }};
    println($"fixed {{f.xs[0]}} {{f.xs[1]}} {{f.s}}");
}}
func main(): i32 {{
    fixed(true);
    fixed(false);
    return 0;
}}
"#
    );
    assert_case("assign-array", &source, false, "arm y\nfixed a a2 y\narm t\nfixed b b2 t\n", 0);
}

/// The three forms at counted handle fields: the assignment releases only
/// the old contents the new value does not take (one handle when the arm
/// keeps a field, all of them otherwise), and the binding's scope end
/// releases the new value's handles once each.
#[test]
fn a_counted_assigned_conditional_reading_the_destination_releases_each_value_once() {
    let source = format!(
        r#"module assigncount;
import {{ println }} from std.io;
{COUNTED}
struct TP {{ a: Tok; b: Tok; }}
struct TA {{ xs: Tok[2]; s: Tok; }}
func plainT(ok: bool): void {{
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    let before: i32 = probe_freed();
    t = ok ? TP {{ a: t.b, b: probe_tok_new(3) }} : TP {{ a: probe_tok_new(4), b: probe_tok_new(5) }};
    println($"plain {{probe_freed() - before}}");
}}
func condT(ok: bool, c: bool): void {{
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    let before: i32 = probe_freed();
    t = ok ? TP {{ a: c ? t.a : probe_tok_new(3), b: probe_tok_new(4) }} : TP {{ a: probe_tok_new(5), b: probe_tok_new(6) }};
    println($"cond {{probe_freed() - before}}");
}}
func fixedT(ok: bool): void {{
    let f: TA = TA {{ xs: [probe_tok_new(1), probe_tok_new(2)], s: probe_tok_new(3) }};
    let before: i32 = probe_freed();
    f = ok ? TA {{ xs: f.xs, s: probe_tok_new(4) }} : TA {{ xs: [probe_tok_new(5), probe_tok_new(6)], s: probe_tok_new(7) }};
    println($"fixed {{probe_freed() - before}}");
}}
func main(): i32 {{
    let before: i32 = probe_freed();
    plainT(true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    plainT(false);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    condT(true, true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    condT(true, false);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    condT(false, true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    fixedT(true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    fixedT(false);
    println($"end {{probe_freed() - before}}");
    return 0;
}}
"#
    );
    let expected = "plain 1\nend 3\nplain 2\nend 4\n\
cond 1\nend 3\ncond 2\nend 4\ncond 2\nend 4\n\
fixed 1\nend 4\nfixed 3\nend 6\n";
    assert_case("assign-count", &source, true, expected, 0);
}

/// The same binding reassigned on two passes of a loop, through a plain
/// field read and through a conditional field read: each pass sees the
/// value the previous pass stored, and every string is released once.
#[test]
fn a_binding_reassigned_in_a_loop_from_its_own_field_sees_each_previous_value() {
    let source = format!(
        r#"module assignloop;
{PAIRS}func lab(i: i32): String {{
    return $"n{{i}}";
}}
func looped(ok: bool, c: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    let q: Pair = Pair {{ a: stringOf("c0"), b: stringOf("d0") }};
    for (let i: i32 = 0; i < 2; i++) {{
        p = ok ? Pair {{ a: p.b, b: lab(i) }} : Pair {{ a: note("s"), b: note("t") }};
        q = ok ? Pair {{ a: c ? q.b : note("x"), b: lab(i + 5) }} : Pair {{ a: note("s"), b: note("t") }};
        println($"pass {{i}} {{p.a}} {{p.b}} {{q.a}} {{q.b}}");
    }}
}}
func main(): i32 {{
    looped(true, true);
    return 0;
}}
"#
    );
    assert_case("assign-loop", &source, false, "pass 0 b0 n0 d0 n5\npass 1 n0 n1 n5 n6\n", 0);
}

/// The control: the same assignments with the destination's field cloned
/// instead of read keep the same values and release every string once.
#[test]
fn an_assigned_conditional_arm_cloning_a_field_of_the_destination_keeps_its_value() {
    let source = format!(
        r#"module assignclone;
{PAIRS}func plain(ok: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = ok ? Pair {{ a: clone(p.b), b: note("n") }} : Pair {{ a: note("s"), b: note("t") }};
    println($"plain {{p.a}} {{p.b}}");
}}
func cond(ok: bool, c: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = ok ? Pair {{ a: c ? clone(p.a) : note("x"), b: note("y") }} : Pair {{ a: note("s"), b: note("t") }};
    println($"cond {{p.a}} {{p.b}}");
}}
func main(): i32 {{
    plain(true);
    plain(false);
    cond(true, true);
    cond(true, false);
    cond(false, true);
    return 0;
}}
"#
    );
    let expected = "arm n\nplain b0 n\narm s\narm t\nplain s t\n\
arm y\ncond a0 y\n\
arm x\narm y\ncond x y\n\
arm s\narm t\ncond s t\n";
    assert_case("assign-clone", &source, false, expected, 0);
}

/// A literal arm field moved out through a conditional of the destination
/// itself takes the old field when the inner condition chooses the
/// destination, and the fresh value's field (releasing the rest of it) when
/// it chooses the call; in every case the old value's other contents are
/// released once and the arm's calls run in field order.
#[test]
fn a_field_moved_through_a_conditional_of_the_destination_sees_the_old_value() {
    let source = format!(
        r#"module assignproject;
{PAIRS}func mkP(): Pair {{
    println("mk");
    return Pair {{ a: stringOf("m1"), b: stringOf("m2") }};
}}
func proj(ok: bool, c: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = ok ? Pair {{ a: (c ? p : mkP()).a, b: note("y") }} : Pair {{ a: note("x"), b: note("z") }};
    println($"proj {{p.a}} {{p.b}}");
}}
func main(): i32 {{
    proj(true, true);
    proj(true, false);
    proj(false, true);
    proj(false, false);
    return 0;
}}
"#
    );
    let expected = "arm y\nproj a0 y\n\
mk\narm y\nproj m1 y\n\
arm x\narm z\nproj x z\n\
arm x\narm z\nproj x z\n";
    assert_case("assign-proj", &source, false, expected, 0);
}

/// The same move through a conditional of the destination and another
/// binding: the chosen binding's field moves into the new value, the other
/// binding keeps its value, and every string is released once.
#[test]
fn a_field_moved_through_a_conditional_of_the_destination_and_another_binding_sees_the_old_value() {
    let source = format!(
        r#"module assignprojother;
{PAIRS}func proj(ok: bool, c: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    let q: Pair = Pair {{ a: stringOf("q1"), b: stringOf("q2") }};
    p = ok ? Pair {{ a: (c ? p : q).a, b: note("y") }} : Pair {{ a: note("x"), b: note("z") }};
    println($"proj {{p.a}} {{p.b}} {{q.b}}");
}}
func main(): i32 {{
    proj(true, true);
    proj(true, false);
    proj(false, true);
    proj(false, false);
    return 0;
}}
"#
    );
    let expected = "arm y\nproj a0 y q2\n\
arm y\nproj q1 y q2\n\
arm x\narm z\nproj x z q2\n\
arm x\narm z\nproj x z q2\n";
    assert_case("assign-proj-other", &source, false, expected, 0);
}

/// Both moves through a conditional at counted handle fields: the
/// assignment releases exactly the old contents and the fresh value's
/// remainder that the new value does not take, and the scope end releases
/// the rest once.
#[test]
fn a_counted_field_moved_through_a_conditional_of_the_destination_releases_each_value_once() {
    let source = format!(
        r#"module assignprojcount;
import {{ println }} from std.io;
{COUNTED}
struct TP {{ a: Tok; b: Tok; }}
func mkT(): TP {{
    return TP {{ a: probe_tok_new(10), b: probe_tok_new(11) }};
}}
func fresh(ok: bool, c: bool): void {{
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    let before: i32 = probe_freed();
    t = ok ? TP {{ a: (c ? t : mkT()).a, b: probe_tok_new(3) }} : TP {{ a: probe_tok_new(4), b: probe_tok_new(5) }};
    println($"fresh {{probe_freed() - before}}");
}}
func other(ok: bool, c: bool): void {{
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    let u: TP = TP {{ a: probe_tok_new(6), b: probe_tok_new(7) }};
    let before: i32 = probe_freed();
    t = ok ? TP {{ a: (c ? t : u).a, b: probe_tok_new(3) }} : TP {{ a: probe_tok_new(4), b: probe_tok_new(5) }};
    println($"other {{probe_freed() - before}}");
}}
func main(): i32 {{
    let before: i32 = probe_freed();
    fresh(true, true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    fresh(true, false);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    fresh(false, true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    other(true, true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    other(true, false);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    other(false, false);
    println($"end {{probe_freed() - before}}");
    return 0;
}}
"#
    );
    let expected = "fresh 1\nend 3\nfresh 3\nend 5\nfresh 2\nend 4\n\
other 1\nend 5\nother 2\nend 5\nother 2\nend 6\n";
    assert_case("assign-proj-count", &source, true, expected, 0);
}

// ---------------------------------------------------------------------------
// Writable lends of the destination.
// ---------------------------------------------------------------------------

/// The `borrow` callees the writable-lend cases call: each rewrites the
/// lent pair's `b` and prints what it saw first.
const BUMPS: &str = r#"func bump(borrow p: Pair): String {
    println($"bump {p.a} {p.b}");
    p.b = stringOf("new");
    return stringOf("r");
}
func rebuild(borrow p: Pair): Pair {
    println($"rebuild {p.a} {p.b}");
    p.b = stringOf("new");
    return Pair { a: stringOf("ra"), b: clone(p.b) };
}
"#;

/// A chosen arm that lends the destination to a `borrow` callee rewriting
/// its field, inside a literal arm and as the whole arm: the callee sees the
/// old value, the new value holds what the arm built (the whole-arm callee
/// returns the field it wrote), and the old value with the callee's field
/// is released once; the other arm replaces both fields.
#[test]
fn a_writable_lend_of_the_destination_in_a_chosen_arm_runs_before_the_old_value_is_dropped() {
    let source = format!(
        r#"module lendwrite;
{PAIRS}{BUMPS}func lit(ok: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = ok ? Pair {{ a: bump(p), b: note("n") }} : Pair {{ a: note("s"), b: note("t") }};
    println($"lit {{p.a}} {{p.b}}");
}}
func call(ok: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = ok ? rebuild(p) : Pair {{ a: note("s"), b: note("t") }};
    println($"call {{p.a}} {{p.b}}");
}}
func main(): i32 {{
    lit(true);
    lit(false);
    call(true);
    call(false);
    return 0;
}}
"#
    );
    let expected = "bump a0 b0\narm n\nlit r n\n\
arm s\narm t\nlit s t\n\
rebuild a0 b0\ncall ra new\n\
arm s\narm t\ncall s t\n";
    assert_case("lend-write", &source, false, expected, 0);
}

/// The writable lend at counted handle fields: the callee releases the old
/// field it replaces, the assignment releases the old value holding the
/// callee's new field, and the scope end releases the new value, each once.
#[test]
fn a_counted_writable_lend_of_the_destination_in_a_chosen_arm_releases_each_value_once() {
    let source = format!(
        r#"module lendwritecount;
import {{ println }} from std.io;
{COUNTED}
struct TP {{ a: Tok; b: Tok; }}
func bumpT(borrow t: TP): Tok {{
    t.b = probe_tok_new(9);
    return probe_tok_new(8);
}}
func rebuildT(borrow t: TP): TP {{
    t.b = probe_tok_new(9);
    return TP {{ a: probe_tok_new(7), b: probe_tok_new(8) }};
}}
func lit(ok: bool): void {{
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    let before: i32 = probe_freed();
    t = ok ? TP {{ a: bumpT(t), b: probe_tok_new(3) }} : TP {{ a: probe_tok_new(4), b: probe_tok_new(5) }};
    println($"lit {{probe_freed() - before}}");
}}
func call(ok: bool): void {{
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    let before: i32 = probe_freed();
    t = ok ? rebuildT(t) : TP {{ a: probe_tok_new(4), b: probe_tok_new(5) }};
    println($"call {{probe_freed() - before}}");
}}
func main(): i32 {{
    let before: i32 = probe_freed();
    lit(true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    lit(false);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    call(true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    call(false);
    println($"end {{probe_freed() - before}}");
    return 0;
}}
"#
    );
    let expected = "lit 3\nend 5\nlit 2\nend 4\ncall 3\nend 5\ncall 2\nend 4\n";
    assert_case("lend-write-count", &source, true, expected, 0);
}

/// A whole assignment whose right side is a call lending the destination to
/// a `borrow` callee that rewrites its field, without a conditional: the
/// callee sees the old value, the binding holds the returned value, and the
/// old value with the callee's field is released once, at strings and at
/// counted handles.
#[test]
fn a_writable_lend_of_the_destination_as_the_whole_right_side_runs_before_the_old_value_is_dropped() {
    let source = format!(
        r#"module lendwholecall;
{PAIRS}{BUMPS}{COUNTED}
struct TP {{ a: Tok; b: Tok; }}
func rebuildT(borrow t: TP): TP {{
    t.b = probe_tok_new(9);
    return TP {{ a: probe_tok_new(7), b: probe_tok_new(8) }};
}}
func whole(): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = rebuild(p);
    println($"whole {{p.a}} {{p.b}}");
}}
func wholeT(): void {{
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    let before: i32 = probe_freed();
    t = rebuildT(t);
    println($"wholeT {{probe_freed() - before}}");
}}
func main(): i32 {{
    whole();
    let before: i32 = probe_freed();
    wholeT();
    println($"end {{probe_freed() - before}}");
    return 0;
}}
"#
    );
    assert_case("lend-whole-call", &source, true, "rebuild a0 b0\nwhole ra new\nwholeT 3\nend 5\n", 0);
}

/// The controls: the same writable lend inside a literal assigned without a
/// conditional, at strings and counted handles, and a `const` lend of the
/// destination in a chosen arm, keep the same values and release every
/// value once.
#[test]
fn a_writable_lend_without_a_conditional_and_a_const_lend_in_an_arm_keep_their_values() {
    let source = format!(
        r#"module lendwritecontrol;
{PAIRS}{BUMPS}{COUNTED}
struct TP {{ a: Tok; b: Tok; }}
func bumpT(borrow t: TP): Tok {{
    t.b = probe_tok_new(9);
    return probe_tok_new(8);
}}
func look(const p: Pair): String {{
    return clone(p.b);
}}
func again(const p: Pair): Pair {{
    return Pair {{ a: clone(p.b), b: clone(p.a) }};
}}
func plain(): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = Pair {{ a: bump(p), b: note("n") }};
    println($"plain {{p.a}} {{p.b}}");
}}
func plainT(): void {{
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    let before: i32 = probe_freed();
    t = TP {{ a: bumpT(t), b: probe_tok_new(3) }};
    println($"plainT {{probe_freed() - before}}");
}}
func viewed(ok: bool): void {{
    let p: Pair = Pair {{ a: stringOf("a0"), b: stringOf("b0") }};
    p = ok ? Pair {{ a: look(p), b: note("n") }} : Pair {{ a: note("s"), b: note("t") }};
    println($"const {{p.a}} {{p.b}}");
    p = ok ? again(p) : Pair {{ a: note("s"), b: note("t") }};
    println($"const {{p.a}} {{p.b}}");
}}
func main(): i32 {{
    plain();
    let before: i32 = probe_freed();
    plainT();
    println($"end {{probe_freed() - before}}");
    viewed(true);
    viewed(false);
    return 0;
}}
"#
    );
    let expected = "bump a0 b0\narm n\nplain r n\n\
plainT 3\nend 5\n\
arm n\nconst b0 n\nconst n b0\n\
arm s\narm t\nconst s t\narm s\narm t\nconst s t\n";
    assert_case("lend-write-control", &source, true, expected, 0);
}

// ---------------------------------------------------------------------------
// Right sides that move from or write to the destination in nested places.
// ---------------------------------------------------------------------------

/// The callees the nested-place cases share: `look`, `eatP` and `first`
/// take a pair or an array by lend, by `take` and by lend and print what
/// they received; `mkP` makes a fresh pair; `redo` rewrites the second
/// element of a lent string array and returns a copy of it.
const NESTED: &str = r#"func look(q: Pair): String {
    println($"look {q.a} {q.b}");
    return clone(q.a);
}
func eatP(take q: Pair): String {
    println($"eat {q.a} {q.b}");
    return clone(q.a);
}
func first(xs: String[2]): String {
    println($"first {xs[0]} {xs[1]}");
    return clone(xs[0]);
}
func mkP(): Pair {
    println("mk");
    return Pair { a: stringOf("m1"), b: stringOf("m2") };
}
func redo(borrow v: String[2]): String[2] {
    println($"redo {v[0]} {v[1]}");
    v[1] = stringOf("w");
    return [clone(v[0]), clone(v[1])];
}
struct H { v: String[2]; n: i32; }
"#;

/// A program over the shared pair callees whose `run(ok)` is `body`, called
/// with `true` and then `false`.
fn nested_program(module: &str, body: &str) -> String {
    format!("module {module};\n{PAIRS}{BUMPS}{NESTED}func run(ok: bool): void {{\n{body}\n}}\nfunc main(): i32 {{\n    run(true);\n    run(false);\n    return 0;\n}}\n")
}

/// A destination field moved into a pair literal lent to a call in the
/// chosen arm: the callee sees the old field, the new value holds what the
/// callee returned, and the literal and the old value are released once.
#[test]
fn a_destination_field_moved_into_a_lent_argument_literal_sees_the_old_value() {
    let source = nested_program(
        "argmovelook",
        "    let p: Pair = Pair { a: stringOf(\"a0\"), b: stringOf(\"b0\") };\n    p = ok ? Pair { a: look(Pair { a: p.b, b: note(\"x\") }), b: note(\"y\") } : Pair { a: note(\"s\"), b: note(\"t\") };\n    println($\"got {p.a} {p.b}\");",
    );
    assert_case("arg-move-look", &source, false, "arm x\nlook b0 x\narm y\ngot b0 y\narm s\narm t\ngot s t\n", 0);
}

/// The same with the literal passed to a `take` parameter: the callee owns
/// the literal holding the old field and releases it once.
#[test]
fn a_destination_field_moved_into_a_taken_argument_literal_sees_the_old_value() {
    let source = nested_program(
        "argmoveeat",
        "    let p: Pair = Pair { a: stringOf(\"a0\"), b: stringOf(\"b0\") };\n    p = ok ? Pair { a: eatP(Pair { a: p.b, b: note(\"x\") }), b: note(\"y\") } : Pair { a: note(\"s\"), b: note(\"t\") };\n    println($\"got {p.a} {p.b}\");",
    );
    assert_case("arg-move-eat", &source, false, "arm x\neat b0 x\narm y\ngot b0 y\narm s\narm t\ngot s t\n", 0);
}

/// The same with a fixed-array literal argument: the callee sees the old
/// field as the first element.
#[test]
fn a_destination_field_moved_into_an_array_argument_literal_sees_the_old_value() {
    let source = nested_program(
        "argmovefirst",
        "    let p: Pair = Pair { a: stringOf(\"a0\"), b: stringOf(\"b0\") };\n    p = ok ? Pair { a: first([p.b, note(\"e\")]), b: note(\"y\") } : Pair { a: note(\"s\"), b: note(\"t\") };\n    println($\"got {p.a} {p.b}\");",
    );
    assert_case("arg-move-first", &source, false, "arm e\nfirst b0 e\narm y\ngot b0 y\narm s\narm t\ngot s t\n", 0);
}

/// A fixed-array destination whose chosen arm lends one of its elements to
/// a `borrow` callee that rewrites it: the callee sees the old element, the
/// new array holds the fresh pair and the arm's literal, and the old array
/// with the callee's field is released once.
#[test]
fn a_fixed_array_destination_with_a_lent_element_rewritten_in_the_chosen_arm_releases_each_value_once() {
    let source = nested_program(
        "arraybump",
        "    let xs: Pair[2] = [Pair { a: stringOf(\"a0\"), b: stringOf(\"b0\") }, Pair { a: stringOf(\"c0\"), b: stringOf(\"d0\") }];\n    xs = ok ? [mkP(), Pair { a: bump(xs[0]), b: note(\"y\") }] : [mkP(), mkP()];\n    println($\"got {xs[0].a} {xs[0].b} {xs[1].a} {xs[1].b}\");",
    );
    assert_case("array-bump", &source, false, "mk\nbump a0 b0\narm y\ngot m1 m2 r y\nmk\nmk\ngot m1 m2 m1 m2\n", 0);
}

/// A fixed-array destination lent whole to a `borrow` callee that rewrites
/// an element, as the chosen arm: the binding holds the returned copy of the
/// rewritten array, and the old array with the callee's element is released
/// once.
#[test]
fn a_fixed_array_destination_rewritten_by_the_chosen_arm_releases_each_value_once() {
    let source = nested_program(
        "arrayredo",
        "    let v: String[2] = [stringOf(\"v0\"), stringOf(\"v1\")];\n    v = ok ? redo(v) : [stringOf(\"x\"), stringOf(\"y\")];\n    println($\"got {v[0]} {v[1]}\");",
    );
    assert_case("array-redo", &source, false, "redo v0 v1\ngot v0 w\ngot x y\n", 0);
}

/// The same with a fixed-array field of a struct as the destination: the
/// other field is untouched.
#[test]
fn a_fixed_array_field_destination_rewritten_by_the_chosen_arm_releases_each_value_once() {
    let source = nested_program(
        "fieldredo",
        "    let h: H = H { v: [stringOf(\"v0\"), stringOf(\"v1\")], n: 3 };\n    h.v = ok ? redo(h.v) : [stringOf(\"x\"), stringOf(\"y\")];\n    println($\"got {h.v[0]} {h.v[1]} {h.n}\");",
    );
    assert_case("field-redo", &source, false, "redo v0 v1\ngot v0 w 3\ngot x y 3\n", 0);
}

/// A writable lend of the destination to a callee reached through a
/// func-typed local, as the whole right side and as the chosen arm: the
/// callee sees the old value and the old value with the callee's field is
/// released once.
#[test]
fn a_writable_lend_of_the_destination_through_a_func_typed_local_releases_each_value_once() {
    let source = nested_program(
        "funclocal",
        "    let fv: func(borrow Pair): Pair = rebuild;\n    let p: Pair = Pair { a: stringOf(\"a0\"), b: stringOf(\"b0\") };\n    p = fv(p);\n    println($\"got {p.a} {p.b}\");\n    let q: Pair = Pair { a: stringOf(\"a0\"), b: stringOf(\"b0\") };\n    q = ok ? fv(q) : Pair { a: note(\"s\"), b: note(\"t\") };\n    println($\"got {q.a} {q.b}\");",
    );
    let expected = "rebuild a0 b0\ngot ra new\nrebuild a0 b0\ngot ra new\n\
rebuild a0 b0\ngot ra new\narm s\narm t\ngot s t\n";
    assert_case("func-local", &source, false, expected, 0);
}

/// One shape of each kind at counted handles: a destination field moved
/// into a lent argument literal, a fixed-array destination rewritten by the
/// chosen arm, and a writable lend through a func-typed local. The
/// assignment releases exactly the old contents the new value does not
/// take, the callee releases what it replaces, and the scope end releases
/// the new value, each once. The argument-literal shape is checked by its
/// total alone, because when its lent literal is released within the
/// function is a separate rule (#328).
#[test]
fn counted_nested_place_moves_and_writes_release_each_value_once() {
    let source = format!(
        r#"module nestedcount;
import {{ println }} from std.io;
{COUNTED}
struct TP {{ a: Tok; b: Tok; }}
func lookT(q: TP): Tok {{
    return probe_tok_new(7);
}}
func redoT(borrow v: Tok[2]): Tok[2] {{
    v[1] = probe_tok_new(9);
    return [probe_tok_new(7), probe_tok_new(8)];
}}
func rebuildT(borrow t: TP): TP {{
    t.b = probe_tok_new(9);
    return TP {{ a: probe_tok_new(7), b: probe_tok_new(8) }};
}}
func arg(ok: bool): void {{
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    t = ok ? TP {{ a: lookT(TP {{ a: t.b, b: probe_tok_new(3) }}), b: probe_tok_new(4) }} : TP {{ a: probe_tok_new(5), b: probe_tok_new(6) }};
}}
func array(ok: bool): void {{
    let v: Tok[2] = [probe_tok_new(1), probe_tok_new(2)];
    let before: i32 = probe_freed();
    v = ok ? redoT(v) : [probe_tok_new(5), probe_tok_new(6)];
    println($"array {{probe_freed() - before}}");
}}
func viaLocal(): void {{
    let fv: func(borrow TP): TP = rebuildT;
    let t: TP = TP {{ a: probe_tok_new(1), b: probe_tok_new(2) }};
    let before: i32 = probe_freed();
    t = fv(t);
    println($"func {{probe_freed() - before}}");
}}
func main(): i32 {{
    let before: i32 = probe_freed();
    arg(true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    arg(false);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    array(true);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    array(false);
    println($"end {{probe_freed() - before}}");
    before = probe_freed();
    viaLocal();
    println($"end {{probe_freed() - before}}");
    return 0;
}}
"#
    );
    let expected = "end 5\nend 4\narray 3\nend 5\narray 2\nend 4\nfunc 3\nend 5\n";
    assert_case("nested-count", &source, true, expected, 0);
}

/// The controls: a clone of the destination's field in the argument
/// literal, a fixed-array destination rewritten by a call without a
/// conditional, and a writable lend through a func-typed struct field keep
/// the same values and release every value once.
#[test]
fn a_cloned_argument_field_an_unconditional_array_rewrite_and_a_func_field_call_keep_their_values() {
    let source = nested_program(
        "nestedcontrol",
        "    let p: Pair = Pair { a: stringOf(\"a0\"), b: stringOf(\"b0\") };\n    p = ok ? Pair { a: look(Pair { a: clone(p.b), b: note(\"x\") }), b: note(\"y\") } : Pair { a: note(\"s\"), b: note(\"t\") };\n    println($\"got {p.a} {p.b}\");\n    let v: String[2] = [stringOf(\"v0\"), stringOf(\"v1\")];\n    v = redo(v);\n    println($\"got {v[0]} {v[1]}\");\n    let ops: Ops = Ops { f: rebuild };\n    let q: Pair = Pair { a: stringOf(\"a0\"), b: stringOf(\"b0\") };\n    q = ops.f(q);\n    println($\"got {q.a} {q.b}\");",
    )
    .replace("func run(ok: bool)", "struct Ops { f: func(borrow Pair): Pair; }\nfunc run(ok: bool)");
    let tail = "redo v0 v1\ngot v0 w\nrebuild a0 b0\ngot ra new\n";
    let expected = format!("arm x\nlook b0 x\narm y\ngot b0 y\n{tail}arm s\narm t\ngot s t\n{tail}");
    assert_case("nested-control", &source, false, &expected, 0);
}

// ---------------------------------------------------------------------------
// Conditional fields in module initializers.
// ---------------------------------------------------------------------------

/// The declarations the initializer cases share: the string struct and its
/// measuring callee, the counted-handle struct and its callee, and the four
/// condition globals every combination reads.
const INIT_DECLS: &str = r#"struct P { a: String; }
struct T { a: Tok; }
func note(t: str): String {
    return stringOf(t);
}
func cntP(p: P): i32 {
    return i32(len(p.a));
}
func cntT(t: T): i32 {
    return 1;
}
let okT: bool = true;
let okF: bool = false;
let cT: bool = true;
let cF: bool = false;
"#;

/// A program over the shared initializer declarations, with `globals` added
/// at module level and `main` printing `report`.
fn init_program(module: &str, globals: &str, report: &str) -> String {
    format!(
        "module {module};\nimport {{ println }} from std.io;\nimport {{ String, stringOf }} from std.text;\n{COUNTED}\n{INIT_DECLS}{globals}func main(): i32 {{\n    println({report});\n    return 0;\n}}\n"
    )
}

/// The issue's initializer over every pair of conditions: each global holds
/// the length of the string its chosen arm made (`dd`, `ooo` or `hhhh`), and
/// the chosen string is released once while the module initializes.
#[test]
fn an_initializer_lending_a_struct_conditional_with_a_conditional_field_computes_the_chosen_value() {
    let source = init_program(
        "initcond",
        r#"let g1: i32 = cntP(okT ? P { a: cT ? note("dd") : note("ooo") } : P { a: note("hhhh") });
let g2: i32 = cntP(okT ? P { a: cF ? note("dd") : note("ooo") } : P { a: note("hhhh") });
let g3: i32 = cntP(okF ? P { a: cT ? note("dd") : note("ooo") } : P { a: note("hhhh") });
let g4: i32 = cntP(okF ? P { a: cF ? note("dd") : note("ooo") } : P { a: note("hhhh") });
"#,
        r#"$"{g1} {g2} {g3} {g4}""#,
    );
    assert_case("init-cond", &source, true, "2 3 4 4\n", 0);
}

/// The same initializers at a counted handle field: each makes exactly one
/// handle, its chosen arm's, and releases it exactly once before `main`.
#[test]
fn a_counted_initializer_lending_a_struct_conditional_with_a_conditional_field_releases_each_value_once() {
    let source = init_program(
        "initcondcount",
        r#"let g1: i32 = cntT(okT ? T { a: cT ? probe_tok_new(1) : probe_tok_new(2) } : T { a: probe_tok_new(3) });
let g2: i32 = cntT(okT ? T { a: cF ? probe_tok_new(1) : probe_tok_new(2) } : T { a: probe_tok_new(3) });
let g3: i32 = cntT(okF ? T { a: cT ? probe_tok_new(1) : probe_tok_new(2) } : T { a: probe_tok_new(3) });
let g4: i32 = cntT(okF ? T { a: cF ? probe_tok_new(1) : probe_tok_new(2) } : T { a: probe_tok_new(3) });
"#,
        r#"$"freed {probe_freed()} sum {g1 + g2 + g3 + g4}""#,
    );
    assert_case("init-cond-count", &source, true, "freed 4 sum 4\n", 0);
}

/// The control: the same expression in a function body, called from each
/// initializer with the conditions as arguments (a global cannot be lent to
/// a parameter), computes the same values and releases each string and
/// handle once.
#[test]
fn an_initializer_calling_a_function_that_lends_the_conditional_computes_the_chosen_value() {
    let source = init_program(
        "initcondfn",
        r#"func viaFn(ok: bool, c: bool): i32 {
    return cntP(ok ? P { a: c ? note("dd") : note("ooo") } : P { a: note("hhhh") });
}
func viaFnT(ok: bool, c: bool): i32 {
    return cntT(ok ? T { a: c ? probe_tok_new(1) : probe_tok_new(2) } : T { a: probe_tok_new(3) });
}
let g1: i32 = viaFn(true, true);
let g2: i32 = viaFn(true, false);
let g3: i32 = viaFn(false, true);
let g4: i32 = viaFn(false, false);
let h1: i32 = viaFnT(true, true);
let h2: i32 = viaFnT(true, false);
let h3: i32 = viaFnT(false, true);
let h4: i32 = viaFnT(false, false);
"#,
        r#"$"{g1} {g2} {g3} {g4} freed {probe_freed()} sum {h1 + h2 + h3 + h4}""#,
    );
    assert_case("init-cond-fn", &source, true, "2 3 4 4 freed 4 sum 4\n", 0);
}

/// The control: the initializer without the inner conditional computes the
/// chosen arm's value and releases each string and handle once.
#[test]
fn an_initializer_lending_a_struct_conditional_without_a_conditional_field_computes_the_chosen_value() {
    let source = init_program(
        "initplain",
        r#"let g1: i32 = cntP(okT ? P { a: note("dd") } : P { a: note("hhhh") });
let g2: i32 = cntP(okF ? P { a: note("dd") } : P { a: note("hhhh") });
let h1: i32 = cntT(okT ? T { a: probe_tok_new(1) } : T { a: probe_tok_new(3) });
let h2: i32 = cntT(okF ? T { a: probe_tok_new(1) } : T { a: probe_tok_new(3) });
"#,
        r#"$"{g1} {g2} freed {probe_freed()} sum {h1 + h2}""#,
    );
    assert_case("init-plain", &source, true, "2 4 freed 2 sum 2\n", 0);
}

/// The structs and callees the projected-field initializer cases add: `mkQ`
/// and `mkQT` make a fresh value whose `p` field is projected, and `cntK`
/// and `cntKT` measure the literal the field is stored into.
const PROJECTED: &str = r#"struct Q { p: P; s: String; }
struct K { p: P; n: i32; }
struct PT { a: Tok; }
struct QT { p: PT; s: Tok; }
struct KT { p: PT; n: i32; }
func mkQ(t: str): Q {
    return Q { p: P { a: stringOf(t) }, s: stringOf("s") };
}
func mkQT(id: i32): QT {
    return QT { p: PT { a: probe_tok_new(id) }, s: probe_tok_new(id + 10) };
}
func cntK(k: K): i32 {
    return i32(len(k.p.a)) * 10 + k.n;
}
func cntKT(k: KT): i32 {
    return k.n;
}
"#;

/// A field read through a conditional of fresh calls and stored into a
/// struct literal an initializer lends to a call, written after and before
/// the literal's other field, for both conditions: each global measures the
/// chosen call's string (`dd` or `ooo`), and the chosen value is released
/// once while the module initializes.
#[test]
fn an_initializer_storing_a_field_of_a_conditional_of_fresh_calls_computes_the_chosen_value() {
    let source = init_program(
        "initproj",
        &format!(
            r#"{PROJECTED}let g1: i32 = cntK(K {{ n: 1 + 1, p: (cT ? mkQ("dd") : mkQ("ooo")).p }});
let g2: i32 = cntK(K {{ n: 1 + 1, p: (cF ? mkQ("dd") : mkQ("ooo")).p }});
let g3: i32 = cntK(K {{ p: (cT ? mkQ("dd") : mkQ("ooo")).p, n: 1 + 1 }});
let g4: i32 = cntK(K {{ p: (cF ? mkQ("dd") : mkQ("ooo")).p, n: 1 + 1 }});
"#
        ),
        r#"$"{g1} {g2} {g3} {g4}""#,
    );
    assert_case("init-proj", &source, true, "22 32 22 32\n", 0);
}

/// The same initializers at counted handle fields: each makes exactly the
/// chosen call's two handles and releases both exactly once before `main`.
#[test]
fn a_counted_initializer_storing_a_field_of_a_conditional_of_fresh_calls_releases_each_value_once() {
    let source = init_program(
        "initprojcount",
        &format!(
            r#"{PROJECTED}let g1: i32 = cntKT(KT {{ n: 1 + 1, p: (cT ? mkQT(1) : mkQT(2)).p }});
let g2: i32 = cntKT(KT {{ n: 1 + 1, p: (cF ? mkQT(1) : mkQT(2)).p }});
let g3: i32 = cntKT(KT {{ p: (cT ? mkQT(1) : mkQT(2)).p, n: 1 + 1 }});
let g4: i32 = cntKT(KT {{ p: (cF ? mkQT(1) : mkQT(2)).p, n: 1 + 1 }});
"#
        ),
        r#"$"freed {probe_freed()} sum {g1 + g2 + g3 + g4}""#,
    );
    assert_case("init-proj-count", &source, true, "freed 8 sum 8\n", 0);
}

/// The control: the same expressions in function bodies, called from each
/// initializer with the condition as an argument, compute the same values
/// and release each string and handle once before `main`.
#[test]
fn an_initializer_calling_a_function_that_stores_the_projected_field_computes_the_chosen_value() {
    let source = init_program(
        "initprojfn",
        &format!(
            r#"{PROJECTED}func first(c: bool): i32 {{
    return cntK(K {{ n: 1 + 1, p: (c ? mkQ("dd") : mkQ("ooo")).p }});
}}
func last(c: bool): i32 {{
    return cntK(K {{ p: (c ? mkQ("dd") : mkQ("ooo")).p, n: 1 + 1 }});
}}
func firstT(c: bool): i32 {{
    return cntKT(KT {{ n: 1 + 1, p: (c ? mkQT(1) : mkQT(2)).p }});
}}
func lastT(c: bool): i32 {{
    return cntKT(KT {{ p: (c ? mkQT(1) : mkQT(2)).p, n: 1 + 1 }});
}}
let g1: i32 = first(true);
let g2: i32 = first(false);
let g3: i32 = last(true);
let g4: i32 = last(false);
let h1: i32 = firstT(true);
let h2: i32 = firstT(false);
let h3: i32 = lastT(true);
let h4: i32 = lastT(false);
"#
        ),
        r#"$"{g1} {g2} {g3} {g4} freed {probe_freed()} sum {h1 + h2 + h3 + h4}""#,
    );
    assert_case("init-proj-fn", &source, true, "22 32 22 32 freed 8 sum 8\n", 0);
}

/// The structs and callees the nested projected-field cases add: `W` and
/// `GG<K>` hold the `K` literal after a string field, and `WT` and `GG<KT>`
/// do the same at counted handles.
const NESTED_PROJECTED: &str = r#"struct W { s: String; k: K; }
struct WT { s: Tok; k: KT; }
struct GG<V> { s: String; v: V; }
func cntW(w: W): i32 {
    return i32(len(w.s)) * 100 + cntK(w.k);
}
func cntGK(g: GG<K>): i32 {
    return i32(len(g.s)) * 100 + cntK(g.v);
}
func cntWT(w: WT): i32 {
    return w.k.n;
}
func cntGT(g: GG<KT>): i32 {
    return g.v.n;
}
"#;

/// A field read through a conditional of fresh calls, stored into a struct
/// literal that is a field of the literal an initializer lends to a call,
/// written after and before the outer literal's other field, for both
/// conditions, in a plain and a generic struct: each global measures the
/// outer string and the chosen call's string (`dd` or `ooo`), and every
/// value is released once before `main`.
#[test]
fn an_initializer_storing_a_projected_field_in_a_nested_literal_computes_the_chosen_value() {
    let source = init_program(
        "initnestedproj",
        &format!(
            r#"{PROJECTED}{NESTED_PROJECTED}let g1: i32 = cntW(W {{ s: note("s"), k: K {{ p: (cT ? mkQ("dd") : mkQ("ooo")).p, n: 1 }} }});
let g2: i32 = cntW(W {{ s: note("s"), k: K {{ p: (cF ? mkQ("dd") : mkQ("ooo")).p, n: 1 }} }});
let g3: i32 = cntW(W {{ k: K {{ p: (cT ? mkQ("dd") : mkQ("ooo")).p, n: 1 }}, s: note("s") }});
let g4: i32 = cntW(W {{ k: K {{ p: (cF ? mkQ("dd") : mkQ("ooo")).p, n: 1 }}, s: note("s") }});
let g5: i32 = cntGK(GG<K> {{ s: note("s"), v: K {{ p: (cT ? mkQ("dd") : mkQ("ooo")).p, n: 1 }} }});
let g6: i32 = cntGK(GG<K> {{ s: note("s"), v: K {{ p: (cF ? mkQ("dd") : mkQ("ooo")).p, n: 1 }} }});
let g7: i32 = cntGK(GG<K> {{ v: K {{ p: (cT ? mkQ("dd") : mkQ("ooo")).p, n: 1 }}, s: note("s") }});
let g8: i32 = cntGK(GG<K> {{ v: K {{ p: (cF ? mkQ("dd") : mkQ("ooo")).p, n: 1 }}, s: note("s") }});
"#
        ),
        r#"$"{g1} {g2} {g3} {g4} {g5} {g6} {g7} {g8}""#,
    );
    assert_case("init-nested-proj", &source, true, "121 131 121 131 121 131 121 131\n", 0);
}

/// The same initializers at counted handles: each makes exactly its own
/// handle (in `WT`) and the chosen call's two, and releases every one
/// exactly once before `main`.
#[test]
fn a_counted_initializer_storing_a_projected_field_in_a_nested_literal_releases_each_value_once() {
    let source = init_program(
        "initnestedprojcount",
        &format!(
            r#"{PROJECTED}{NESTED_PROJECTED}let g1: i32 = cntWT(WT {{ s: probe_tok_new(5), k: KT {{ p: (cT ? mkQT(1) : mkQT(2)).p, n: 1 }} }});
let g2: i32 = cntWT(WT {{ s: probe_tok_new(5), k: KT {{ p: (cF ? mkQT(1) : mkQT(2)).p, n: 1 }} }});
let g3: i32 = cntWT(WT {{ k: KT {{ p: (cT ? mkQT(1) : mkQT(2)).p, n: 1 }}, s: probe_tok_new(5) }});
let g4: i32 = cntWT(WT {{ k: KT {{ p: (cF ? mkQT(1) : mkQT(2)).p, n: 1 }}, s: probe_tok_new(5) }});
let g5: i32 = cntGT(GG<KT> {{ s: note("s"), v: KT {{ p: (cT ? mkQT(1) : mkQT(2)).p, n: 1 }} }});
let g6: i32 = cntGT(GG<KT> {{ s: note("s"), v: KT {{ p: (cF ? mkQT(1) : mkQT(2)).p, n: 1 }} }});
let g7: i32 = cntGT(GG<KT> {{ v: KT {{ p: (cT ? mkQT(1) : mkQT(2)).p, n: 1 }}, s: note("s") }});
let g8: i32 = cntGT(GG<KT> {{ v: KT {{ p: (cF ? mkQT(1) : mkQT(2)).p, n: 1 }}, s: note("s") }});
"#
        ),
        r#"$"freed {probe_freed()} sum {g1 + g2 + g3 + g4 + g5 + g6 + g7 + g8}""#,
    );
    assert_case("init-nested-proj-count", &source, true, "freed 20 sum 8\n", 0);
}

/// The control: the same nested expressions in function bodies, called from
/// each initializer with the condition as an argument, compute the same
/// values and release each string and handle once before `main`.
#[test]
fn an_initializer_calling_a_function_that_stores_a_nested_projected_field_computes_the_chosen_value() {
    let source = init_program(
        "initnestedprojfn",
        &format!(
            r#"{PROJECTED}{NESTED_PROJECTED}func nested(c: bool): i32 {{
    return cntW(W {{ s: note("s"), k: K {{ p: (c ? mkQ("dd") : mkQ("ooo")).p, n: 1 }} }});
}}
func nestedFirst(c: bool): i32 {{
    return cntW(W {{ k: K {{ p: (c ? mkQ("dd") : mkQ("ooo")).p, n: 1 }}, s: note("s") }});
}}
func generic(c: bool): i32 {{
    return cntGK(GG<K> {{ s: note("s"), v: K {{ p: (c ? mkQ("dd") : mkQ("ooo")).p, n: 1 }} }});
}}
func genericFirst(c: bool): i32 {{
    return cntGK(GG<K> {{ v: K {{ p: (c ? mkQ("dd") : mkQ("ooo")).p, n: 1 }}, s: note("s") }});
}}
func nestedT(c: bool): i32 {{
    return cntWT(WT {{ s: probe_tok_new(5), k: KT {{ p: (c ? mkQT(1) : mkQT(2)).p, n: 1 }} }});
}}
func nestedFirstT(c: bool): i32 {{
    return cntWT(WT {{ k: KT {{ p: (c ? mkQT(1) : mkQT(2)).p, n: 1 }}, s: probe_tok_new(5) }});
}}
func genericT(c: bool): i32 {{
    return cntGT(GG<KT> {{ s: note("s"), v: KT {{ p: (c ? mkQT(1) : mkQT(2)).p, n: 1 }} }});
}}
func genericFirstT(c: bool): i32 {{
    return cntGT(GG<KT> {{ v: KT {{ p: (c ? mkQT(1) : mkQT(2)).p, n: 1 }}, s: note("s") }});
}}
let g1: i32 = nested(true);
let g2: i32 = nested(false);
let g3: i32 = nestedFirst(true);
let g4: i32 = nestedFirst(false);
let g5: i32 = generic(true);
let g6: i32 = generic(false);
let g7: i32 = genericFirst(true);
let g8: i32 = genericFirst(false);
let h1: i32 = nestedT(true);
let h2: i32 = nestedT(false);
let h3: i32 = nestedFirstT(true);
let h4: i32 = nestedFirstT(false);
let h5: i32 = genericT(true);
let h6: i32 = genericT(false);
let h7: i32 = genericFirstT(true);
let h8: i32 = genericFirstT(false);
"#
        ),
        r#"$"{g1} {g2} {g3} {g4} {g5} {g6} {g7} {g8} freed {probe_freed()} sum {h1 + h2 + h3 + h4 + h5 + h6 + h7 + h8}""#,
    );
    assert_case("init-nested-proj-fn", &source, true, "121 131 121 131 121 131 121 131 freed 20 sum 8\n", 0);
}

// ---------------------------------------------------------------------------
// Indexed fresh arrays in module initializers.
// ---------------------------------------------------------------------------

/// The callees the indexed-fresh-array cases share: `pair` makes a fresh
/// array whose second element is longer, `box2` the same array as a struct
/// field, `mkS` a struct whose string's length follows its argument, and
/// `next`, `nextJ` and `flip` each change the global an earlier argument
/// read. The counted versions carry each element's number beside its
/// handle.
const INDEXED: &str = r#"struct B { ps: P[2]; }
struct S { p: P; }
struct PT2 { a: Tok; n: i32; }
struct BT { ps: PT2[2]; }
let idx: usize = 1;
let jdx: usize = 1;
let wlen: i32 = 2;
let kdx: usize = 1;
let ldx: usize = 1;
func next(): i32 {
    idx = 0;
    return 1;
}
func nextJ(): i32 {
    jdx = 0;
    return 1;
}
func flip(): i32 {
    wlen = 1;
    return 1;
}
func nextK(): i32 {
    kdx = 0;
    return 1;
}
func nextL(): i32 {
    ldx = 0;
    return 1;
}
func two(p: P, n: i32): i32 {
    return i32(len(p.a)) + n;
}
func pair(): P[2] {
    return [P { a: stringOf("p") }, P { a: stringOf("qq") }];
}
func box2(): B {
    return B { ps: pair() };
}
func mkS(w: i32): S {
    return S { p: P { a: w == 2 ? stringOf("qq") : stringOf("p") } };
}
func pairT(): PT2[2] {
    return [PT2 { a: probe_tok_new(1), n: 10 }, PT2 { a: probe_tok_new(2), n: 20 }];
}
func boxT(): BT {
    return BT { ps: pairT() };
}
func twoT(p: PT2, n: i32): i32 {
    return p.n + n;
}
"#;

/// An initializer argument that indexes a fresh array of owning elements,
/// directly or as a field of a fresh struct, or reads a field of a fresh
/// struct made from a global, is read before the next argument's call
/// changes that global: each sees the longer string, 2 + 1.
#[test]
fn an_initializer_argument_indexing_a_fresh_owning_array_reads_its_index_first() {
    let source = init_program(
        "initindexed",
        &format!(
            r#"{INDEXED}let h1: i32 = two(pair()[idx], next());
let h2: i32 = two(box2().ps[jdx], nextJ());
let h3: i32 = two(mkS(wlen + 0).p, flip());
"#
        ),
        r#"$"{h1} {h2} {h3}""#,
    );
    assert_case("init-indexed", &source, true, "3 3 3\n", 0);
}

/// The indexed reads at counted handles: each reads the second element
/// (number 20) before the next argument resets the index, and both fresh
/// arrays' handles are released exactly once before `main`.
#[test]
fn a_counted_initializer_argument_indexing_a_fresh_owning_array_reads_its_index_first() {
    let source = init_program(
        "initindexedcount",
        &format!(
            r#"{INDEXED}let k1: i32 = twoT(pairT()[kdx], nextK());
let k2: i32 = twoT(boxT().ps[ldx], nextL());
"#
        ),
        r#"$"{k1} {k2} freed {probe_freed()}""#,
    );
    assert_case("init-indexed-count", &source, true, "21 21 freed 4\n", 0);
}

/// The controls: the same arguments in function bodies (each setting its
/// global first), called from initializers, and an initializer indexing a
/// fresh array of integers, read before the later argument, and release
/// each value once.
#[test]
fn indexed_fresh_arrays_in_function_bodies_and_of_integers_read_their_index_first() {
    let source = init_program(
        "initindexedcontrol",
        &format!(
            r#"{INDEXED}func viaIdx(): i32 {{
    idx = 1;
    return two(pair()[idx], next());
}}
func viaField(): i32 {{
    jdx = 1;
    return two(box2().ps[jdx], nextJ());
}}
func viaRead(): i32 {{
    wlen = 2;
    return two(mkS(wlen + 0).p, flip());
}}
func viaT(): i32 {{
    kdx = 1;
    return twoT(pairT()[kdx], nextK());
}}
func ints(): i32[2] {{
    return [1, 2];
}}
func twoI(x: i32, n: i32): i32 {{
    return x + n;
}}
let mdx: usize = 1;
func nextM(): i32 {{
    mdx = 0;
    return 1;
}}
let f1: i32 = viaIdx();
let f2: i32 = viaField();
let f3: i32 = viaRead();
let fk: i32 = viaT();
let n1: i32 = twoI(ints()[mdx], nextM());
"#
        ),
        r#"$"{f1} {f2} {f3} {fk} {n1} freed {probe_freed()}""#,
    );
    assert_case("init-indexed-control", &source, true, "3 3 3 21 3 freed 2\n", 0);
}

// ---------------------------------------------------------------------------
// Indexed fresh arrays inside conditional arms.
// ---------------------------------------------------------------------------

/// `count` index globals `i1`, `i2`, … starting at 1, each with a callee
/// `next1`, `next2`, … that resets it to 0, so every case reads and changes
/// its own index.
fn arm_indexes(count: usize) -> String {
    (1..=count).map(|n| format!("let i{n}: usize = 1;\nfunc next{n}(): i32 {{\n    i{n} = 0;\n    return 1;\n}}\n")).collect()
}

/// The callees the conditional-arm cases add to the indexed-array ones:
/// `twoS` measures a lent string, `ints` is a fresh array that owns nothing
/// and `twoI` adds its element to the next argument.
const ARMED: &str = r#"func twoS(s: String, n: i32): i32 {
    return i32(len(s)) + n;
}
func ints(): i32[2] {
    return [1, 2];
}
func twoI(x: i32, n: i32): i32 {
    return x + n;
}
"#;

/// An initializer argument whose chosen conditional arm indexes a fresh
/// array of owning elements reads the index before the next argument's call
/// resets it: as the then arm, as the else arm, inside a nested conditional,
/// through the element's field, and when both arms index, each sees the
/// longer string, 2 + 1.
#[test]
fn an_initializer_conditional_arm_indexing_a_fresh_owning_array_reads_its_index_first() {
    let source = init_program(
        "initarmindexed",
        &format!(
            r#"{INDEXED}{ARMED}{}let g1: i32 = two(true ? pair()[i1] : P {{ a: stringOf("x") }}, next1());
let g2: i32 = two(false ? P {{ a: stringOf("x") }} : pair()[i2], next2());
let g3: i32 = two(true ? (cT ? pair()[i3] : P {{ a: stringOf("y") }}) : P {{ a: stringOf("x") }}, next3());
let g4: i32 = twoS(true ? pair()[i4].a : stringOf("x"), next4());
let g5: i32 = two(cT ? pair()[i5] : box2().ps[i5], next5());
let g6: i32 = two(cF ? pair()[i6] : box2().ps[i6], next6());
"#,
            arm_indexes(6)
        ),
        r#"$"{g1} {g2} {g3} {g4} {g5} {g6}""#,
    );
    assert_case("init-arm-indexed", &source, true, "3 3 3 3 3 3\n", 0);
}

/// The same six arguments in function bodies, each setting its index
/// first: every one reads the longer string before the next argument resets
/// the index.
#[test]
fn a_function_body_conditional_arm_indexing_a_fresh_owning_array_reads_its_index_first() {
    let source = init_program(
        "fnarmindexed",
        &format!(
            r#"{INDEXED}{ARMED}{}func f1(): i32 {{
    i1 = 1;
    return two(true ? pair()[i1] : P {{ a: stringOf("x") }}, next1());
}}
func f2(): i32 {{
    i2 = 1;
    return two(false ? P {{ a: stringOf("x") }} : pair()[i2], next2());
}}
func f3(): i32 {{
    i3 = 1;
    return two(true ? (cT ? pair()[i3] : P {{ a: stringOf("y") }}) : P {{ a: stringOf("x") }}, next3());
}}
func f4(): i32 {{
    i4 = 1;
    return twoS(true ? pair()[i4].a : stringOf("x"), next4());
}}
func f5(): i32 {{
    i5 = 1;
    return two(cT ? pair()[i5] : box2().ps[i5], next5());
}}
func f6(): i32 {{
    i6 = 1;
    return two(cF ? pair()[i6] : box2().ps[i6], next6());
}}
"#,
            arm_indexes(6)
        ),
        r#"$"{f1()} {f2()} {f3()} {f4()} {f5()} {f6()}""#,
    );
    assert_case("fn-arm-indexed", &source, true, "3 3 3 3 3 3\n", 0);
}

/// The conditional-arm reads at counted handles, in initializers and a
/// function body: each reads the second element (number 20) before the
/// index is reset, only the chosen arm's array is made (the literal arms'
/// handles never are), and each fresh array's two handles are released
/// once, the initializers' before `main`.
#[test]
fn a_counted_conditional_arm_indexing_a_fresh_owning_array_reads_its_index_first() {
    let source = init_program(
        "armindexedcount",
        &format!(
            r#"{INDEXED}{ARMED}{}let k1: i32 = twoT(true ? pairT()[i1] : PT2 {{ a: probe_tok_new(9), n: 90 }}, next1());
let k2: i32 = twoT(false ? PT2 {{ a: probe_tok_new(9), n: 90 }} : pairT()[i2], next2());
let k3: i32 = twoT(cT ? pairT()[i3] : boxT().ps[i3], next3());
let k4: i32 = twoT(true ? (cT ? pairT()[i4] : PT2 {{ a: probe_tok_new(8), n: 80 }}) : PT2 {{ a: probe_tok_new(9), n: 90 }}, next4());
func viaT(): i32 {{
    i5 = 1;
    return twoT(true ? pairT()[i5] : PT2 {{ a: probe_tok_new(9), n: 90 }}, next5());
}}
"#,
            arm_indexes(5)
        ),
        r#"$"{k1} {k2} {k3} {k4} freed {probe_freed()} {viaT()} freed {probe_freed()}""#,
    );
    assert_case("arm-indexed-count", &source, true, "21 21 21 21 freed 8 21 freed 10\n", 0);
}

/// The controls: a conditional arm indexing a fresh array of integers, and
/// arms indexing with a constant, in initializers and function bodies, read
/// the element the source names and release each value once.
#[test]
fn conditional_arms_indexing_integers_or_with_a_constant_read_the_element_written() {
    let source = init_program(
        "armindexedcontrol",
        &format!(
            r#"{INDEXED}{ARMED}{}let c1: i32 = twoI(true ? ints()[i1] : 7, next1());
let c2: i32 = two(true ? pair()[1] : P {{ a: stringOf("x") }}, next2());
let c3: i32 = twoT(true ? pairT()[1] : PT2 {{ a: probe_tok_new(9), n: 90 }}, next3());
func viaI(): i32 {{
    i4 = 1;
    return twoI(true ? ints()[i4] : 7, next4());
}}
func viaC(): i32 {{
    return two(true ? pair()[1] : P {{ a: stringOf("x") }}, next5());
}}
"#,
            arm_indexes(5)
        ),
        r#"$"{c1} {c2} {c3} {viaI()} {viaC()} freed {probe_freed()}""#,
    );
    assert_case("arm-indexed-control", &source, true, "3 3 21 3 3 freed 2\n", 0);
}

// ---------------------------------------------------------------------------
// Nested fixed arrays returned from functions.
// ---------------------------------------------------------------------------

/// Functions returning nested fixed arrays of owning elements: rows from
/// calls, a mixed row of a call and a literal, a row chosen by a
/// conditional, three levels, and a generic `T[2][2]` built from two taken
/// rows; `show` prints a grid row by row.
const GRIDS: &str = r#"struct P { a: String; }
struct PT { a: Tok; }
func pair(): P[2] {
    return [P { a: stringOf("p") }, P { a: stringOf("qq") }];
}
func row(x: str, y: str): P[2] {
    return [P { a: stringOf(x) }, P { a: stringOf(y) }];
}
func grid(): P[2][2] {
    return [pair(), pair()];
}
func mixed(): P[2][2] {
    return [row("a", "b"), [P { a: stringOf("m") }, P { a: stringOf("n") }]];
}
func chosen(ok: bool): P[2][2] {
    return [ok ? row("a", "b") : row("x", "y"), row("c", "d")];
}
func cube(): P[2][2][2] {
    return [grid(), [row("e", "f"), row("g", "h")]];
}
func rowsOf<T>(take r: T[2], take s: T[2]): T[2][2] {
    return [r, s];
}
func show(g: P[2][2]): void {
    println($"{g[0][0].a} {g[0][1].a} {g[1][0].a} {g[1][1].a}");
}
func rowT(x: i32, y: i32): PT[2] {
    return [PT { a: probe_tok_new(x) }, PT { a: probe_tok_new(y) }];
}
func gridT(): PT[2][2] {
    return [rowT(1, 2), rowT(3, 4)];
}
func mixedT(): PT[2][2] {
    return [rowT(1, 2), [PT { a: probe_tok_new(5) }, PT { a: probe_tok_new(6) }]];
}
func chosenT(ok: bool): PT[2][2] {
    return [ok ? rowT(1, 2) : rowT(7, 8), rowT(3, 4)];
}
func cubeT(): PT[2][2][2] {
    return [gridT(), gridT()];
}
func held(g: PT[2][2]): i32 {
    return 4;
}
"#;

/// A program over the grid declarations with `body` as `main`'s body.
fn grid_program(module: &str, body: &str) -> String {
    format!("module {module};\nimport {{ println }} from std.io;\nimport {{ String, stringOf }} from std.text;\n{COUNTED}\n{GRIDS}func main(): i32 {{\n{body}    return 0;\n}}\n")
}

/// Every returned nested fixed array holds the elements its literal names,
/// row by row, at every level and at every instance of the generic, and
/// each string is released once.
///
/// These programs already ran clean in release builds before the fix; the
/// debug compiler's verifier stopped them instead. So they guard the
/// verifier's acceptance of nested fixed-array returns, not a runtime
/// defect.
#[test]
fn a_returned_nested_fixed_array_holds_its_rows_and_releases_each_value_once() {
    let source = grid_program(
        "gridreturn",
        r#"    let g: P[2][2] = grid();
    show(g);
    let m: P[2][2] = mixed();
    show(m);
    let t: P[2][2] = chosen(true);
    show(t);
    let f: P[2][2] = chosen(false);
    show(f);
    let c: P[2][2][2] = cube();
    show(c[0]);
    show(c[1]);
    let r: P[2][2] = rowsOf<P>(row("r", "s"), row("t", "u"));
    show(r);
    let rs: String[2][2] = rowsOf<String>([stringOf("v"), stringOf("w")], [stringOf("x"), stringOf("y")]);
    println($"{rs[0][0]} {rs[0][1]} {rs[1][0]} {rs[1][1]}");
    let ri: i32[2][2] = rowsOf<i32>([1, 2], [3, 4]);
    println($"{ri[0][0]} {ri[0][1]} {ri[1][0]} {ri[1][1]}");
"#,
    );
    let expected = "p qq p qq\na b m n\na b c d\nx y c d\np qq p qq\ne f g h\nr s t u\nv w x y\n1 2 3 4\n";
    assert_case("grid-return", &source, true, expected, 0);
}

/// The nested returns at counted handles, each held in its own block: a
/// grid releases its four handles once at the block's end, only the chosen
/// row of the conditional is made, three levels release eight, and the
/// generic instance four.
///
/// Like the string version, these guard the verifier's acceptance of nested
/// fixed-array returns rather than a runtime defect.
#[test]
fn a_counted_returned_nested_fixed_array_releases_each_handle_once() {
    let source = grid_program(
        "gridreturncount",
        r#"    {
        let g: PT[2][2] = gridT();
        held(g);
    }
    println($"grid freed {probe_freed()}");
    {
        let m: PT[2][2] = mixedT();
        held(m);
    }
    println($"mixed freed {probe_freed()}");
    {
        let t: PT[2][2] = chosenT(true);
        held(t);
    }
    println($"then freed {probe_freed()}");
    {
        let f: PT[2][2] = chosenT(false);
        held(f);
    }
    println($"else freed {probe_freed()}");
    {
        let c: PT[2][2][2] = cubeT();
        held(c[1]);
    }
    println($"cube freed {probe_freed()}");
    {
        let r: PT[2][2] = rowsOf<PT>(rowT(1, 2), rowT(3, 4));
        held(r);
    }
    println($"generic freed {probe_freed()}");
"#,
    );
    let expected = "grid freed 4\nmixed freed 8\nthen freed 12\nelse freed 16\ncube freed 24\ngeneric freed 28\n";
    assert_case("grid-return-count", &source, true, expected, 0);
}

// ---------------------------------------------------------------------------
// A conditional's condition before its chosen arm's index.
// ---------------------------------------------------------------------------

/// The callees the condition-order cases share: `setk` sets the index to 2
/// and chooses the indexing arm, `next` resets it to 0 and adds 5, `three`
/// and `mkH` make fresh arrays whose third string is the longest, `two`
/// weighs a lent string's length by ten, and `tri` does the same after a
/// condition argument.
const ORDERED: &str = r#"struct H { xs: String[3]; }
let k: usize = 0;
let cOn: bool = true;
func setk(): bool {
    k = 2;
    return true;
}
func next(): i32 {
    k = 0;
    return 5;
}
func three(): String[3] {
    return [stringOf("a"), stringOf("bb"), stringOf("ccc")];
}
func mkH(): H {
    return H { xs: three() };
}
func two(s: String, n: i32): i32 {
    return i32(len(s)) * 10 + n;
}
func tri(b: bool, s: String, n: i32): i32 {
    return i32(len(s)) * 10 + n;
}
"#;

/// A program over the condition-order declarations with `items` at module
/// level and `main` printing `report`.
fn ordered_program(module: &str, items: &str, report: &str) -> String {
    format!(
        "module {module};\nimport {{ println }} from std.io;\nimport {{ String, stringOf }} from std.text;\n{ORDERED}{items}func main(): i32 {{\n    println({report});\n    return 0;\n}}\n"
    )
}

/// In a function body the condition runs before the chosen arm reads its
/// index: `setk` sets the index the arm then reads (the third string), and
/// the next argument resets it only afterwards, 3 * 10 + 5.
#[test]
fn a_function_body_conditional_runs_its_condition_before_the_arm_reads_its_index() {
    let source = ordered_program(
        "condorderfn",
        r#"func flat(): i32 {
    k = 0;
    return two(setk() ? three()[k] : stringOf("x"), next());
}
"#,
        r#"$"{flat()}""#,
    );
    assert_case("cond-order-fn", &source, false, "35\n", 0);
}

/// The same through a nested conditional: the outer condition sets the
/// index to 1 and the inner one to 2, and both run before the inner arm
/// reads it, so the arm reads the third string, 3 * 10 + 5. A read between
/// the two conditions would see the second string, and one before them or
/// after the next argument the first.
///
/// The arm indexes a fresh array, not an array field of a fresh struct: a
/// struct whose field a conditional arm projects leaks its other parts
/// (issue #117), which would hide the value this case checks.
#[test]
fn a_nested_function_body_conditional_runs_both_conditions_before_the_arm_reads_its_index() {
    let source = ordered_program(
        "condordernested",
        r#"func setOne(): bool {
    k = 1;
    return true;
}
func nested(): i32 {
    k = 0;
    return two(setOne() ? (setk() ? three()[k] : stringOf("y")) : stringOf("x"), next());
}
"#,
        r#"$"{nested()}""#,
    );
    assert_case("cond-order-nested", &source, false, "35\n", 0);
}

/// The same arguments in module initializers: each condition sets the index
/// before its arm reads it, and the next argument resets it afterwards, so
/// the following initializer starts again from 0.
#[test]
fn an_initializer_conditional_runs_its_condition_before_the_arm_reads_its_index() {
    let source = ordered_program(
        "condorderinit",
        r#"let g1: i32 = two(setk() ? three()[k] : stringOf("x"), next());
let g2: i32 = two(setk() ? (setk() ? mkH().xs[k] : stringOf("y")) : stringOf("x"), next());
"#,
        r#"$"{g1} {g2}""#,
    );
    assert_case("cond-order-init", &source, false, "35 35\n", 0);
}

/// The control: the call that sets the index is an earlier argument, so the
/// conditional's arm reads the index after it, in a function body and in an
/// initializer.
#[test]
fn an_earlier_argument_setting_the_index_is_read_by_a_later_conditional_arm() {
    let source = ordered_program(
        "condordercontrol",
        r#"let g1: i32 = tri(setk(), cOn ? three()[k] : stringOf("x"), next());
func viaTri(): i32 {
    k = 0;
    return tri(setk(), cOn ? three()[k] : stringOf("x"), next());
}
"#,
        r#"$"{g1} {viaTri()}""#,
    );
    assert_case("cond-order-control", &source, false, "35 35\n", 0);
}

/// The writers the base-before-index cases add to the indexed-array ones:
/// `fix` moves an out-of-range index into range and chooses the indexing
/// arm, and `bump` resets the index while it makes the array.
const REBASED: &str = r#"let big: usize = 5;
func fix(): bool {
    big = 1;
    return true;
}
func bump(): P[2] {
    idx = 0;
    return pair();
}
"#;

/// In a module initializer a conditional argument runs its condition, then
/// the chosen arm's array, then its index, then the later argument: `fix`
/// brings the index into range before the read (the longer string, 2 + 1),
/// and `bump` resets the index before it is read (the shorter string,
/// 1 + 1).
#[test]
fn an_initializer_conditional_arm_reads_its_index_after_the_condition_and_the_base() {
    let source = init_program(
        "rebasedinit",
        &format!(
            r#"{INDEXED}{REBASED}let g1: i32 = two(fix() ? pair()[big] : P {{ a: stringOf("x") }}, nextJ());
let g2: i32 = two(true ? bump()[idx] : P {{ a: stringOf("x") }}, next());
"#
        ),
        r#"$"{g1} {g2}""#,
    );
    assert_case("rebased-init", &source, true, "3 2\n", 0);
}

/// In a function body the condition's write to the index is read by the
/// chosen arm: `fix` brings the index into range first, so the arm reads
/// the longer string, 2 + 1, and does not fault.
#[test]
fn a_function_body_conditional_arm_reads_the_index_its_condition_wrote() {
    let source = init_program(
        "rebasedfix",
        &format!(
            r#"{INDEXED}{REBASED}func viaFix(): i32 {{
    big = 5;
    return two(fix() ? pair()[big] : P {{ a: stringOf("x") }}, nextJ());
}}
"#
        ),
        r#"$"{viaFix()}""#,
    );
    assert_case("rebased-fix", &source, true, "3\n", 0);
}

/// In a function body the chosen arm's array is made before its index is
/// read: `bump` resets the index while making the array, so the arm reads
/// the shorter string, 1 + 1.
#[test]
fn a_function_body_conditional_arm_reads_its_index_after_making_the_array() {
    let source = init_program(
        "rebasedbump",
        &format!(
            r#"{INDEXED}{REBASED}func viaBump(): i32 {{
    idx = 1;
    return two(true ? bump()[idx] : P {{ a: stringOf("x") }}, next());
}}
"#
        ),
        r#"$"{viaBump()}""#,
    );
    assert_case("rebased-bump", &source, true, "2\n", 0);
}

// ---------------------------------------------------------------------------
// The condition before the chosen arm's base and index, more shapes.
// ---------------------------------------------------------------------------

/// The declarations the further order cases add to the condition-order
/// ones: a struct holding a string, a generic call that makes a fresh
/// array of three taken values, and two index tables. A stale read of `ix`
/// (at index 0) gives 1 where the right one (at index 2) gives 2; a stale
/// read of `ixFar` gives 7, out of range of a three-element array.
const SHAPED: &str = r#"struct P { a: String; }
let ix: usize[3] = [1, 0, 2];
let ixFar: usize[3] = [7, 0, 2];
func gen<T>(take a: T, take b: T, take c: T): T[3] {
    return [a, b, c];
}
func twoP(p: P, n: i32): i32 {
    return i32(len(p.a)) * 10 + n;
}
"#;

/// Requires `expr`, returned from a function body that first sets the index
/// to 0, to give `expected` in both helper modes.
fn assert_body_order(tag: &str, module: &str, expr: &str, expected: &str) {
    let items = format!("{SHAPED}func probe(): i32 {{\n    k = 0;\n    return {expr};\n}}\n");
    let source = ordered_program(module, &items, r#"$"{probe()}""#);
    assert_case(tag, &source, false, &format!("{expected}\n"), 0);
}

/// Requires `expr` as a module initializer to give `expected` in both helper
/// modes.
fn assert_init_order(tag: &str, module: &str, expr: &str, expected: &str) {
    let items = format!("{SHAPED}let g: i32 = {expr};\n");
    let source = ordered_program(module, &items, r#"$"{g}""#);
    assert_case(tag, &source, false, &format!("{expected}\n"), 0);
}

/// A generic call that makes the chosen arm's array: the condition sets the
/// index before the call's array is indexed, so the arm reads the third
/// string, 3 * 10 + 5.
#[test]
fn a_function_body_conditional_arm_indexing_a_generic_call_reads_the_index_its_condition_wrote() {
    assert_body_order(
        "order-gen-string",
        "ordergenstring",
        r#"two(setk() ? gen<String>(stringOf("a"), stringOf("bb"), stringOf("ccc"))[k] : stringOf("x"), next())"#,
        "35",
    );
}

/// The same generic call at a struct holding a string: the arm reads the
/// third struct, 3 * 10 + 5, and the other two are released once.
#[test]
fn a_function_body_conditional_arm_indexing_a_generic_struct_array_reads_the_index_its_condition_wrote() {
    assert_body_order(
        "order-gen-struct",
        "ordergenstruct",
        r#"twoP(setk() ? gen<P>(P { a: stringOf("a") }, P { a: stringOf("bb") }, P { a: stringOf("ccc") })[k] : P { a: stringOf("x") }, next())"#,
        "35",
    );
}

/// An index expression that can trap (a remainder) is evaluated after the
/// condition: `k % 3` is 2, so the arm reads the third string, 3 * 10 + 5.
#[test]
fn a_function_body_conditional_arm_with_a_trapping_index_expression_reads_the_index_its_condition_wrote() {
    assert_body_order("order-rem", "orderrem", r#"two(setk() ? three()[k % 3] : stringOf("x"), next())"#, "35");
}

/// An index that is itself an element read is read after the condition:
/// `ix[2]` is 2, so the arm reads the third string, 3 * 10 + 5; a stale
/// `ix[0]` would give the second.
#[test]
fn a_function_body_conditional_arm_whose_index_is_an_element_read_reads_the_index_its_condition_wrote() {
    assert_body_order("order-elem", "orderelem", r#"two(setk() ? three()[ix[k]] : stringOf("x"), next())"#, "35");
}

/// The same with a table whose stale entry is out of range: read in order,
/// `ixFar[2]` is 2 and the arm reads the third string, 3 * 10 + 5, with no
/// fault.
#[test]
fn a_function_body_conditional_arm_whose_index_is_an_element_read_does_not_fault_on_a_stale_entry() {
    assert_body_order("order-elem-far", "orderelemfar", r#"two(setk() ? three()[ixFar[k]] : stringOf("x"), next())"#, "35");
}

/// In a loop condition every evaluation runs the condition, the arm's read
/// and the reset in order, so each gives 3 * 10 + 5: the loop body runs
/// while `n` is 0 and 1, the third evaluation stops it, and `n` ends at 2.
#[test]
fn a_loop_condition_conditional_arm_reads_the_index_its_condition_wrote_on_every_evaluation() {
    let items = format!(
        r#"{SHAPED}func probe(): i32 {{
    k = 0;
    let n: i32 = 0;
    while (two(setk() ? three()[k] : stringOf("x"), next()) == 35 && n < 2) {{
        n = n + 1;
    }}
    return n;
}}
"#
    );
    let source = ordered_program("orderloop", &items, r#"$"{probe()}""#);
    assert_case("order-loop", &source, false, "2\n", 0);
}

/// The control: the generic call at a string as a module initializer.
#[test]
fn an_initializer_conditional_arm_indexing_a_generic_call_reads_the_index_its_condition_wrote() {
    assert_init_order(
        "order-gen-string-init",
        "ordergenstringinit",
        r#"two(setk() ? gen<String>(stringOf("a"), stringOf("bb"), stringOf("ccc"))[k] : stringOf("x"), next())"#,
        "35",
    );
}

/// The control: the generic call at a struct as a module initializer.
#[test]
fn an_initializer_conditional_arm_indexing_a_generic_struct_array_reads_the_index_its_condition_wrote() {
    assert_init_order(
        "order-gen-struct-init",
        "ordergenstructinit",
        r#"twoP(setk() ? gen<P>(P { a: stringOf("a") }, P { a: stringOf("bb") }, P { a: stringOf("ccc") })[k] : P { a: stringOf("x") }, next())"#,
        "35",
    );
}

/// The control: the trapping index expression as a module initializer.
#[test]
fn an_initializer_conditional_arm_with_a_trapping_index_expression_reads_the_index_its_condition_wrote() {
    assert_init_order("order-rem-init", "orderreminit", r#"two(setk() ? three()[k % 3] : stringOf("x"), next())"#, "35");
}

/// In a module initializer an index that is itself an element read is also
/// read after the condition: `ix[2]` is 2, so the arm reads the third
/// string, 3 * 10 + 5.
#[test]
fn an_initializer_conditional_arm_whose_index_is_an_element_read_reads_the_index_its_condition_wrote() {
    assert_init_order("order-elem-init", "orderneleminit", r#"two(setk() ? three()[ix[k]] : stringOf("x"), next())"#, "35");
}

/// In a module initializer the out-of-range stale entry is never read:
/// `ixFar[2]` is 2, so the arm reads the third string, 3 * 10 + 5, with no
/// fault.
#[test]
fn an_initializer_conditional_arm_whose_index_is_an_element_read_does_not_fault_on_a_stale_entry() {
    assert_init_order("order-elem-far-init", "orderelemfarinit", r#"two(setk() ? three()[ixFar[k]] : stringOf("x"), next())"#, "35");
}

// ---------------------------------------------------------------------------
// A loop step that reads an element of a fresh array in a conditional arm.
// ---------------------------------------------------------------------------

/// The declarations the loop-step cases share: `pairT` makes a fresh array
/// whose second element carries 20, `lone` a single value carrying 90, and
/// `useT` adds a lent value's number to its second argument. The counted
/// versions carry a handle and count the handles they make.
const STEPPED: &str = r#"struct T { a: String; n: i32; }
struct TT { a: Tok; n: i32; }
let cOn: bool = true;
let idx: usize = 1;
let made: i32 = 0;
func pairT(): T[2] {
    return [T { a: stringOf("p"), n: 10 }, T { a: stringOf("q"), n: 20 }];
}
func lone(): T {
    return T { a: stringOf("z"), n: 90 };
}
func useT(t: T, k: i32): i32 {
    return t.n + k;
}
func pairTT(): TT[2] {
    made = made + 2;
    return [TT { a: probe_tok_new(1), n: 10 }, TT { a: probe_tok_new(2), n: 20 }];
}
func loneTT(): TT {
    made = made + 1;
    return TT { a: probe_tok_new(9), n: 90 };
}
func useTT(t: TT, k: i32): i32 {
    return t.n + k;
}
"#;

/// A program over the loop-step declarations with `run` as its work.
fn stepped_program(module: &str, run: &str) -> String {
    format!(
        "module {module};\nimport {{ println }} from std.io;\nimport {{ String, stringOf }} from std.text;\n{COUNTED}\n{STEPPED}func run(): void {{\n{run}}}\nfunc main(): i32 {{\n    run();\n    return 0;\n}}\n"
    )
}

/// The loop step runs whole after every iteration: three iterations each
/// add the chosen element's 20, 60 in all.
#[test]
fn a_for_step_reading_an_element_of_a_fresh_array_in_a_conditional_arm_runs_whole() {
    let source = stepped_program(
        "stepconst",
        r#"    let s: i32 = 0;
    for (let i: i32 = 0; i < 3; s = s + useT(cOn ? pairT()[1] : lone(), 0)) {
        i = i + 1;
    }
    println($"{s}");
"#,
    );
    assert_case("step-const", &source, true, "60\n", 0);
}

/// The same with an index read at run time: 3 * 20.
#[test]
fn a_for_step_reading_an_element_at_a_run_time_index_in_a_conditional_arm_runs_whole() {
    let source = stepped_program(
        "stepindex",
        r#"    let s: i32 = 0;
    for (let i: i32 = 0; i < 3; s = s + useT(cOn ? pairT()[idx] : lone(), 0)) {
        i = i + 1;
    }
    println($"{s}");
"#,
    );
    assert_case("step-index", &source, true, "60\n", 0);
}

/// A `continue` ends the iteration, and the step still runs whole after
/// it: three steps add 60, while the body finishes only the two odd
/// iterations.
#[test]
fn a_for_step_runs_whole_after_a_continue() {
    let source = stepped_program(
        "stepcontinue",
        r#"    let s: i32 = 0;
    let seen: i32 = 0;
    for (let i: i32 = 0; i < 3; s = s + useT(cOn ? pairT()[1] : lone(), 0)) {
        i = i + 1;
        if (i % 2 == 0) {
            continue;
        }
        seen = seen + 1;
    }
    println($"{s} {seen}");
"#,
    );
    assert_case("step-continue", &source, true, "60 2\n", 0);
}

/// A `break` leaves the loop without the step, and a deferred block in the
/// body runs at every exit of the body: two steps add 40 before the third
/// iteration breaks, and the defer runs three times.
#[test]
fn a_for_step_runs_whole_until_a_break_and_a_body_defer_runs_on_every_exit() {
    let source = stepped_program(
        "stepbreak",
        r#"    let s: i32 = 0;
    let d: i32 = 0;
    for (let i: i32 = 0; i < 5; s = s + useT(cOn ? pairT()[1] : lone(), 0)) {
        defer {
            d = d + 1;
        }
        i = i + 1;
        if (i == 3) {
            break;
        }
    }
    println($"{s} {d}");
"#,
    );
    assert_case("step-break", &source, true, "40 3\n", 0);
}

/// At counted handles each step makes the chosen array's two handles and
/// releases both before the next body runs: the bodies see 0, 2 and 4
/// releases, and after three steps six handles were made and six released.
#[test]
fn a_counted_for_step_makes_and_releases_its_temporaries_once_per_step() {
    let source = stepped_program(
        "stepcount",
        r#"    let s: i32 = 0;
    for (let i: i32 = 0; i < 3; s = s + useTT(cOn ? pairTT()[1] : loneTT(), 0)) {
        println($"body {probe_freed()}");
        i = i + 1;
    }
    println($"{s} made {made} freed {probe_freed()}");
"#,
    );
    assert_case("step-count", &source, true, "body 0\nbody 2\nbody 4\n60 made 6 freed 6\n", 0);
}

/// An inner loop whose step has the shape runs it whole on every pass of
/// the outer loop: 3 * (20 + 0) + 3 * (20 + 1).
#[test]
fn a_nested_for_step_reading_an_element_of_a_fresh_array_in_a_conditional_arm_runs_whole() {
    let source = stepped_program(
        "stepnested",
        r#"    let s: i32 = 0;
    for (let j: i32 = 0; j < 2; j = j + 1) {
        for (let i: i32 = 0; i < 3; s = s + useT(cOn ? pairT()[1] : lone(), j)) {
            i = i + 1;
        }
    }
    println($"{s}");
"#,
    );
    assert_case("step-nested", &source, true, "123\n", 0);
}

/// The control: a step whose conditional chooses between two calls runs
/// whole, 3 * 90.
#[test]
fn a_for_step_choosing_between_calls_runs_whole() {
    let source = stepped_program(
        "steplone",
        r#"    let s: i32 = 0;
    for (let i: i32 = 0; i < 3; s = s + useT(cOn ? lone() : lone(), 0)) {
        i = i + 1;
    }
    println($"{s}");
"#,
    );
    assert_case("step-lone", &source, true, "270\n", 0);
}

/// The control: a step reading the element without a conditional runs
/// whole, 3 * 20.
#[test]
fn a_for_step_reading_an_element_without_a_conditional_runs_whole() {
    let source = stepped_program(
        "stepplain",
        r#"    let s: i32 = 0;
    for (let i: i32 = 0; i < 3; s = s + useT(pairT()[1], 0)) {
        i = i + 1;
    }
    println($"{s}");
"#,
    );
    assert_case("step-plain", &source, true, "60\n", 0);
}

/// The control: the same work in the loop body, 3 * 20.
#[test]
fn the_same_conditional_element_read_in_a_for_body_runs_every_iteration() {
    let source = stepped_program(
        "stepbody",
        r#"    let s: i32 = 0;
    for (let i: i32 = 0; i < 3; i = i + 1) {
        s = s + useT(cOn ? pairT()[1] : lone(), 0);
    }
    println($"{s}");
"#,
    );
    assert_case("step-body", &source, true, "60\n", 0);
}

// ---------------------------------------------------------------------------
// A view of a temporary string stored where it outlives the statement.
// ---------------------------------------------------------------------------

/// A program reading growable arrays of views, with `items` at module level
/// and `body` as `main`'s body.
fn views_program(module: &str, items: &str, body: &str) -> String {
    format!(
        "module {module};\nimport {{ println }} from std.io;\nimport {{ String, stringOf }} from std.text;\nimport {{ Array, arrayNew }} from std.mem;\n{items}func main(): i32 {{\n{body}    return 0;\n}}\n"
    )
}

/// A view of a temporary string pushed into an array the function returns
/// is still readable in the caller: the string lives as long as the view
/// can be read. Leaking it is the documented outcome; reading freed memory
/// is not.
#[test]
fn a_view_of_a_temporary_pushed_into_a_returned_array_stays_readable() {
    let source = views_program(
        "viewreturned",
        r#"func make(): Array<str> {
    let xs: Array<str> = arrayNew<str>();
    xs.push(stringOf("xy"));
    return xs;
}
"#,
        r#"    let xs: Array<str> = make();
    println(xs.get(0)[0]);
"#,
    );
    assert_case_allowing_leaks("view-returned", &source, "xy\n", 0);
}

/// A view of a temporary string pushed by a callee into the caller's array
/// is still readable in the caller.
#[test]
fn a_view_of_a_temporary_pushed_by_a_callee_into_a_lent_array_stays_readable() {
    let source = views_program(
        "viewlent",
        r#"func fill(borrow xs: Array<str>): void {
    xs.push(stringOf("xy"));
}
"#,
        r#"    let xs: Array<str> = arrayNew<str>();
    fill(borrow xs);
    println(xs.get(0)[0]);
"#,
    );
    assert_case_allowing_leaks("view-lent", &source, "xy\n", 0);
}

/// Views of temporary strings pushed on every pass of a loop are all still
/// readable after the loop.
#[test]
fn views_of_temporaries_pushed_on_every_loop_pass_stay_readable_after_the_loop() {
    let source = views_program(
        "viewloop",
        "",
        r#"    let xs: Array<str> = arrayNew<str>();
    for (let i: i32 = 0; i < 3; i = i + 1) {
        xs.push(stringOf($"s{i}"));
    }
    println($"{xs.get(0)[0]} {xs.get(1)[0]} {xs.get(2)[0]}");
"#,
    );
    assert_case_allowing_leaks("view-loop", &source, "s0 s1 s2\n", 0);
}

/// A view of a temporary string stored with `set` into an array the
/// function returns is still readable in the caller.
#[test]
fn a_view_of_a_temporary_set_into_a_returned_array_stays_readable() {
    let source = views_program(
        "viewset",
        r#"func make(): Array<str> {
    let xs: Array<str> = arrayNew<str>();
    xs.push("a");
    xs.set(0, stringOf("zz"));
    return xs;
}
"#,
        r#"    let xs: Array<str> = make();
    println(xs.get(0)[0]);
"#,
    );
    assert_case_allowing_leaks("view-set", &source, "zz\n", 0);
}

/// A view of a temporary string taken by a generic function at `T = str`
/// and pushed into an array the caller returns is still readable.
#[test]
fn a_view_of_a_temporary_taken_by_a_generic_push_stays_readable() {
    let source = views_program(
        "viewgeneric",
        r#"func put<T>(borrow xs: Array<T>, take v: T): void {
    xs.push(v);
}
func make(): Array<str> {
    let xs: Array<str> = arrayNew<str>();
    put<str>(xs, stringOf("hh"));
    return xs;
}
"#,
        r#"    let xs: Array<str> = make();
    println(xs.get(0)[0]);
"#,
    );
    assert_case_allowing_leaks("view-generic", &source, "hh\n", 0);
}

/// The control: a view pushed and read in the same function, with the array
/// gone before the string, reads the text and leaks nothing.
#[test]
fn a_view_of_a_temporary_pushed_and_read_in_one_function_is_released_once() {
    let source = views_program(
        "viewsame",
        "",
        r#"    let xs: Array<str> = arrayNew<str>();
    xs.push(stringOf("xy"));
    println(xs.get(0)[0]);
"#,
    );
    assert_case("view-same", &source, false, "xy\n", 0);
}

/// A view of a temporary string pushed, inside a callee with no parameters,
/// into the caller's array reached through a module-level raw pointer is
/// still readable in the caller after the callee returns.
#[test]
fn a_view_of_a_temporary_pushed_through_a_module_raw_pointer_stays_readable() {
    let source = views_program(
        "viewglobalraw",
        r#"let gp: raw Array<str> = raw Array<str>(0);
func fill(): i32 {
    unsafe {
        (*gp).push(stringOf("glob"));
    }
    return 0;
}
"#,
        r#"    let xs: Array<str> = arrayNew<str>();
    unsafe {
        gp = &xs;
    }
    fill();
    println($"v {xs.get(0)[0]}");
"#,
    );
    assert_case_allowing_leaks("view-global-raw", &source, "v glob\n", 0);
}

/// The same with the raw pointer taken from a call result: the pushed view
/// is still readable in the caller after the callee returns.
#[test]
fn a_view_of_a_temporary_pushed_through_a_raw_pointer_call_result_stays_readable() {
    let source = views_program(
        "viewcallraw",
        r#"let gp: raw Array<str> = raw Array<str>(0);
func target(): raw Array<str> {
    return gp;
}
func fill(): i32 {
    unsafe {
        (*target()).push(stringOf("call"));
    }
    return 0;
}
"#,
        r#"    let xs: Array<str> = arrayNew<str>();
    unsafe {
        gp = &xs;
    }
    fill();
    println($"v {xs.get(0)[0]}");
"#,
    );
    assert_case_allowing_leaks("view-call-raw", &source, "v call\n", 0);
}
