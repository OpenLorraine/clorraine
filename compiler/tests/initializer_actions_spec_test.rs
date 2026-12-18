//! Specification tests for the ownership plan of module initializers.
//!
//! A module's globals are initialized by one generated function per module,
//! in dependency order, before `main`. Each global's initializer is a
//! statement: the temporaries it creates are released when its store
//! completes, newest first, unless the stored value keeps pointing into them
//! (a view or a `raw` pointer). A view keeps the storage it points into for
//! the program; a global whose type can hold a `raw` pointer keeps its
//! initializer's owners until the module's initialization ends, and those
//! survivors are released there, newest first. A value passed to a `take`
//! formal belongs to the callee and is never released by the initializer; a
//! value lent to a formal is released by the initializer once, after the
//! call. A struct temporary read through one field releases its remaining
//! owned fields in declaration order. A handle is released through the
//! deleter its declaration names, whether that is a Clorraine function or a
//! foreign one with a similar spelling.
//!
//! The runtime group compiles each program with the built `clc`, builds the
//! emitted C as strict C99 with AddressSanitizer and leak detection (and
//! UndefinedBehaviorSanitizer when `RDC_UBSAN` is set), and runs it once with
//! `CLORRAINE_FORCE_DROP_HELPERS` absent and once with it set to `1`. The
//! handle `Tok` is released by a Clorraine deleter that prints `free <id>`,
//! so the output shows which value was released, when, and how often. Both
//! helper modes must print the same lines with no sanitizer report.
//!
//! The plan group analyzes, prepares and plans the same programs in process
//! and reads the initializer plan. It is written against the interface below,
//! which extends `clc::ir::actions`; names in this block are the contract the
//! implementation adopts.
//!
//! # Initializer plan interface
//!
//! ```ignore
//! /// Stable identity of one owner-bearing slot of a module initializer.
//! #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
//! pub struct SlotId {
//!     pub module: String,   // the declaring module
//!     pub global: String,   // the binding whose initializer holds the slot
//!     pub occurrence: u32,  // the expression that creates it, numbered from
//!                           // zero in source pre-order within the initializer
//!     pub slot: u32,        // numbered from zero within that occurrence,
//!                           // in creation order
//! }
//!
//! /// What the initializer does with the value a slot holds.
//! #[derive(Clone, Copy, Debug, PartialEq, Eq)]
//! pub enum SlotKind {
//!     Retained, // backing storage the stored value points into; kept for
//!               // the program, never released
//!     Adopted,  // passed to a `take` formal or moved into its consumer;
//!               // never released by the initializer
//!     Owned,    // an owned temporary the initializer releases exactly once
//! }
//!
//! /// Why the slot exists.
//! #[derive(Clone, Copy, Debug, PartialEq, Eq)]
//! pub enum SlotOrigin {
//!     Binding,  // the value of an owning expression
//!     Residual, // a temporary read through a projection: its remaining
//!               // fields
//!     Pin,      // a call argument evaluated into its own slot before the
//!               // call, in argument order
//! }
//!
//! #[derive(Clone, Debug, PartialEq)]
//! pub struct InitSlot {
//!     pub id: SlotId,
//!     pub origin: SlotOrigin,
//!     pub kind: SlotKind,
//!     pub span: clc::span::Span,  // the expression whose value it holds
//!     pub ty: clc::types::Ty,     // its concrete type
//!     pub recipe: Option<RecipeId>, // `Some` exactly for an `Owned` slot
//! }
//!
//! /// How a call of the initializer reaches its callee.
//! #[derive(Clone, Copy, Debug, PartialEq, Eq)]
//! pub enum CallKind {
//!     Named,    // a declared function, including a dot call of one
//!     Indirect, // a func-typed value: a global, a field, a call result
//!     Closure,  // a lambda expression called in place
//! }
//!
//! #[derive(Clone, Debug, PartialEq)]
//! pub struct InitCall {
//!     pub span: clc::span::Span,  // the call expression
//!     pub kind: CallKind,
//!     pub receiver_offset: u32,   // leading formals filled by a dot
//!                                 // receiver: 0 or 1
//!     pub modes: Vec<clc::ast::Mode>, // every formal's declared mode, in
//!                                     // formal order, receiver first
//! }
//!
//! impl InitializerPlan {
//!     /// Every owner-bearing slot, in creation order.
//!     pub fn slots(&self) -> &[InitSlot];
//!     /// The `Owned` slots released right after the binding's store, in
//!     /// release order (newest first); empty when `keeps_owners` is set.
//!     pub fn releases(&self) -> &[SlotId];
//!     /// Every call whose callee has formals, in evaluation order.
//!     pub fn calls(&self) -> &[InitCall];
//! }
//!
//! impl ActionPlan {
//!     /// The `Owned` slots of the module's initializers that survive their
//!     /// own store, released when the module's initialization ends, in
//!     /// release order (newest first across the whole module).
//!     pub fn module_releases(&self, module: &str) -> &[SlotId];
//! }
//! ```
//!
//! Every plan read in this file is also checked for the plan-wide rules:
//! slot identities name their own module and binding, are unique, and number
//! slots from zero within an occurrence; every `Owned` slot is released
//! exactly once, after its own store or at the module's end, by a recipe of
//! its own type; a `Retained` or `Adopted` slot is never released.
//!
//! A borrowed temporary nested inside a consumed argument is owned and
//! released by the initializer after the call, while the consumed value
//! itself belongs to the callee.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ast::Mode as ParamMode;
use clc::diag::Severity;
use clc::ir::actions::{self, ActionPlan, CallKind, Deleter, RecipeId, RecipeKind, SlotId, SlotKind, SlotOrigin};
use clc::ir::concrete;
use clc::profile::Profile;
use clc::types::{Ty, TyKind};

// ---------------------------------------------------------------------------
// Programs.
// ---------------------------------------------------------------------------

/// The C side of the counted handles. `Tok` cells hold their id; the foreign
/// deleter `release_tok` prints its own line through the same standard
/// output stream the program writes to, so the lines interleave in order.
const FIXTURE: &str = r#"#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
void *probe_tok_new(int32_t id) {
    int32_t *cell = malloc(sizeof *cell);
    if (cell == NULL) { abort(); }
    *cell = id;
    return cell;
}
int32_t probe_tok_id(void *t) { return t == NULL ? -1 : *(int32_t *)t; }
void probe_tok_free(void *t) { free(t); }
void *probe_raw_new(int32_t id) { return probe_tok_new(id); }
int32_t probe_raw_id(void *r) { return r == NULL ? -1 : *(int32_t *)r; }
void release_tok(void *r) {
    if (r != NULL) {
        printf("ffi free %d\n", (int)*(int32_t *)r);
        free(r);
    }
}
"#;

/// The Clorraine side of the counted handle shared by most programs: `Tok`
/// is released by `freeTok`, which prints the id it releases.
const PRELUDE: &str = r#"
handle Tok freedBy freeTok;

ffi probecount {
    func probe_tok_new(id: i32): Tok;
    func probe_tok_id(const t: Tok): i32;
    func probe_tok_free(take t: Tok): void;
}

func tok(id: i32): Tok {
    return probe_tok_new(id);
}

func freeTok(take t: Tok): void {
    println($"free {probe_tok_id(t)}");
    probe_tok_free(take t);
}

func mark(name: str): i32 {
    println(name);
    return 1;
}

func idOf(t: Tok): i32 {
    return probe_tok_id(t);
}

func consume(take t: Tok): i32 {
    return probe_tok_id(t);
}
"#;

/// Assembles a program from its module line, its imports, the shared
/// prelude and its own declarations.
fn program(module: &str, imports: &str, body: &str) -> String {
    ["module ", module, ";\nimport { println } from std.io;\n", imports, PRELUDE, body].concat()
}

/// A module whose initializer mixes every kind of owner: a retained view
/// backing, a lent temporary, a temporary passed to `take`, a struct
/// temporary read through one field, two lent temporaries in one
/// initializer, and two `raw` globals whose owners survive to the module's
/// end.
fn mixed_program() -> String {
    program(
        "spec.initactions.mixed",
        "import { stringOf } from std.text;\n",
        r#"
func view(s: str): str {
    return s;
}

struct Pair { a: Tok; b: Tok; n: i32; }

func mkPair(x: i32, y: i32): Pair {
    return Pair { a: tok(x), b: tok(y), n: x + y };
}

let cell: i32[1] = [0];

func spot(t: Tok, u: Tok): raw i32 {
    return unsafe raw i32(&cell[0]);
}

let m0: i32 = mark("start");
let shown: str = view(stringOf("kept"));
let lent: i32 = idOf(tok(1));
let m1: i32 = mark("after lent");
let p: raw i32 = spot(tok(2), tok(3));
let m2: i32 = mark("after p");
let taken: i32 = consume(tok(4));
let m3: i32 = mark("after taken");
let rest: i32 = mkPair(5, 6).n;
let m4: i32 = mark("after rest");
let q: raw i32 = spot(tok(7), tok(8));
let both: i32 = idOf(tok(9)) + idOf(tok(10));
let m5: i32 = mark("end");

func main(): i32 {
    println($"main {shown} {lent} {taken} {rest} {both}");
    return 0;
}
"#,
    )
}

/// A module whose initializers call through a declared function, a
/// func-typed global, a func-typed field, a lambda-valued global, a lambda
/// called in place, and dot calls of declared functions, each with taken and
/// lent operands, nested consumed subtrees and lent siblings.
fn calls_program() -> String {
    program(
        "spec.initactions.calls",
        "",
        r#"
func adopt(take t: Tok): Tok {
    return t;
}

func pair(take a: Tok, b: Tok): i32 {
    let n: i32 = probe_tok_id(a) * 100 + probe_tok_id(b);
    println($"pair {n}");
    return n;
}

struct Ops { run: func(take Tok, Tok): i32; }

let viaGlobal: func(take Tok, Tok): i32 = pair;
let ops: Ops = Ops { run: pair };
let peek: func(Tok): i32 = (t: Tok) => probe_tok_id(t);

let m0: i32 = mark("start");
let named: i32 = pair(adopt(tok(1)), tok(2));
let m1: i32 = mark("after named");
let indirect: i32 = viaGlobal(adopt(tok(3)), tok(4));
let m2: i32 = mark("after indirect");
let field: i32 = ops.run(adopt(tok(5)), tok(6));
let m3: i32 = mark("after field");
let lambda: i32 = peek(adopt(tok(7))) + peek(tok(8));
let m4: i32 = mark("after lambda");
let invoked: i32 = ((t: Tok) => probe_tok_id(t))(tok(9));
let m5: i32 = mark("after invoked");
let dotted: i32 = tok(11).pair(tok(12));
let m6: i32 = mark("after dotted");
let lentDot: i32 = tok(13).idOf();
let m7: i32 = mark("after lent dot");

func main(): i32 {
    println($"main {named} {indirect} {field} {lambda} {invoked} {dotted} {lentDot}");
    return 0;
}
"#,
    )
}

/// A module whose initializers build text from an owned template source: at
/// a view destination the text is kept and the source released; at an
/// integer destination both are released.
fn template_program() -> String {
    program(
        "spec.initactions.template",
        "import { String, stringOf } from std.text;\n",
        r#"
func nameOf(n: i32): String {
    return stringOf($"tok{n}");
}

let m0: i32 = mark("start");
let label: str = $"v {nameOf(1)}";
let m1: i32 = mark("after label");
let width: i32 = i32(len($"w {nameOf(22)}"));
let m2: i32 = mark("after width");
let direct: str = nameOf(3);
let m3: i32 = mark("after direct");

func main(): i32 {
    println($"main {label} {width} {direct}");
    return 0;
}
"#,
    )
}

/// Two handles whose deleters are spelled alike: `Tok` is released by the
/// Clorraine function `releaseTok`, `Raw` by the foreign `release_tok`.
const DELETERS: &str = r#"module spec.initactions.deleters;
import { println } from std.io;

handle Tok freedBy releaseTok;
handle Raw freedBy release_tok;

ffi probecount {
    func probe_tok_new(id: i32): Tok;
    func probe_tok_id(const t: Tok): i32;
    func probe_tok_free(take t: Tok): void;
    func probe_raw_new(id: i32): Raw;
    func probe_raw_id(const r: Raw): i32;
    func release_tok(take r: Raw): void;
}

func releaseTok(take t: Tok): void {
    println($"native free {probe_tok_id(t)}");
    probe_tok_free(take t);
}

func tokId(t: Tok): i32 {
    return probe_tok_id(t);
}

func rawId(r: Raw): i32 {
    return probe_raw_id(r);
}

func mark(name: str): i32 {
    println(name);
    return 1;
}

let m0: i32 = mark("start");
let both: i32 = tokId(probe_tok_new(1)) + rawId(probe_raw_new(2));
let m1: i32 = mark("after both");
let swapped: i32 = rawId(probe_raw_new(3)) + tokId(probe_tok_new(4));
let m2: i32 = mark("after swapped");

func main(): i32 {
    println($"main {both} {swapped}");
    return 0;
}
"#;

/// A module whose initializers lend nested aggregates of handles: a struct,
/// a fixed array, a box, a growable array, and a struct nesting all of them,
/// two of them in one initializer.
fn nested_program() -> String {
    program(
        "spec.initactions.nested",
        "import { Array, arrayNew, push, Box, boxNew } from std.mem;\n",
        r#"
struct Inner { x: Tok; y: Tok; }

struct Nest { row: Tok[2]; grid: Tok[2][2]; boxed: Box<Inner>; list: Array<Tok>; inners: Inner[2]; last: Tok; }

func mkInner(k: i32): Inner {
    return Inner { x: tok(k), y: tok(k + 1) };
}

func mkRow(k: i32): Tok[2] {
    return [tok(k), tok(k + 1)];
}

func mkBox(k: i32): Box<Inner> {
    return boxNew<Inner>(mkInner(k));
}

func mkList(k: i32): Array<Tok> {
    let list: Array<Tok> = arrayNew<Tok>();
    push<Tok>(list, tok(k));
    push<Tok>(list, tok(k + 1));
    return list;
}

func mkNest(k: i32): Nest {
    return Nest {
        row: mkRow(k),
        grid: [mkRow(k + 10), mkRow(k + 12)],
        boxed: mkBox(k + 20),
        list: mkList(k + 30),
        inners: [mkInner(k + 40), mkInner(k + 42)],
        last: tok(k + 50),
    };
}

func lookInner(v: Inner): i32 {
    return 1;
}

func lookRow(v: Tok[2]): i32 {
    return 1;
}

func lookBox(v: Box<Inner>): i32 {
    return 1;
}

func lookList(v: Array<Tok>): i32 {
    return 1;
}

func lookNest(v: Nest): i32 {
    return 1;
}

let a: i32 = lookInner(mkInner(10));
let m0: i32 = mark("after inner");
let b: i32 = lookRow(mkRow(20));
let m1: i32 = mark("after row");
let c: i32 = lookBox(mkBox(30));
let m2: i32 = mark("after box");
let d: i32 = lookList(mkList(40));
let m3: i32 = mark("after list");
let e: i32 = lookInner(mkInner(50)) + lookRow(mkRow(60));
let m4: i32 = mark("after pair");
let f: i32 = lookNest(mkNest(100));
let m5: i32 = mark("after nest");

func main(): i32 {
    println("main");
    return 0;
}
"#,
    )
}

/// The nested borrow without an owner binding: a temporary lent to a call
/// whose result is passed to `take`, in an initializer and in a function
/// body.
fn unbound_borrow_program() -> String {
    program(
        "spec.initactions.unbound",
        "",
        r#"
func copyTok(t: Tok): Tok {
    return tok(probe_tok_id(t) + 100);
}

let m0: i32 = mark("start");
let n0: i32 = consume(copyTok(tok(1)));
let m1: i32 = mark("after n0");

func twin(): i32 {
    let n1: i32 = consume(copyTok(tok(2)));
    return n1;
}

func main(): i32 {
    let n1: i32 = twin();
    println($"main {n0} {n1}");
    return 0;
}
"#,
    )
}

// ---------------------------------------------------------------------------
// Runtime harness.
// ---------------------------------------------------------------------------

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
        let path = root().join("build").join("tmp").join(format!("clc-initactions-{}-{tag}-{sequence}", std::process::id()));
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

/// The sanitizer flags beyond the strict set.
fn extra_sanitizers() -> Vec<&'static str> {
    if std::env::var_os("RDC_UBSAN").is_some() {
        vec!["-fsanitize=undefined", "-fno-sanitize-recover=all"]
    } else {
        Vec::new()
    }
}

/// What one compiled and executed case produced.
struct Run {
    /// The emitted C.
    c: String,
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Compiles `source` for the host profile in the given helper mode, builds it
/// with the strict flags, the sanitizers and the C fixture, and runs it, with
/// leak detection when `leaks` is set.
fn run_case(tag: &str, source: &str, forced: bool, leaks: bool) -> Run {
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
    assert_eq!(compiled.status.code(), Some(0), "{tag}: the program must compile:\n{}", String::from_utf8_lossy(&compiled.stderr));
    let c = std::fs::read_to_string(&c_path).expect("the emitted C");
    let fixture = scratch.path().join("fixture.c");
    std::fs::write(&fixture, FIXTURE).expect("write the fixture");
    let binary = scratch.path().join("prog");
    let mut cc = Command::new("cc");
    cc.args(STRICT).args(extra_sanitizers()).arg("-o").arg(&binary).arg(&c_path).arg(&fixture);
    let built = bounded(tag, cc);
    assert!(built.status.success(), "{tag}: the strict C build failed:\n{}", String::from_utf8_lossy(&built.stderr));
    let mut run = Command::new(&binary);
    let asan = if leaks { "detect_leaks=1:abort_on_error=0" } else { "detect_leaks=0:abort_on_error=0" };
    run.env("ASAN_OPTIONS", asan).env("UBSAN_OPTIONS", "print_stacktrace=1");
    let ran = bounded(tag, run);
    Run {
        c,
        status: ran.status.code(),
        stdout: String::from_utf8_lossy(&ran.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&ran.stderr).into_owned(),
    }
}

/// Runs `source` in both helper modes and requires, in each, exit status 0,
/// exactly `stdout`, and no sanitizer report. Returns the ordinary run, then
/// the forced one.
fn assert_case(tag: &str, source: &str, stdout: &str) -> Vec<Run> {
    let mut runs = Vec::new();
    for forced in [false, true] {
        let mode = if forced { "forced helpers" } else { "ordinary" };
        let run = run_case(&format!("{tag}-{}", if forced { "forced" } else { "plain" }), source, forced, true);
        let report = run.stderr.contains("Sanitizer") || run.stderr.contains("runtime error");
        assert!(!report, "{tag} ({mode}): a sanitizer reported an error:\n{}", run.stderr);
        assert_eq!(run.stdout, stdout, "{tag} ({mode}): standard output\nstderr:\n{}", run.stderr);
        assert_eq!(run.status, Some(0), "{tag} ({mode}): exit status\nstderr:\n{}", run.stderr);
        runs.push(run);
    }
    runs
}

// ---------------------------------------------------------------------------
// Runtime: the harness is live.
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
    let binary = scratch.path().join("leak");
    let mut cc = Command::new("cc");
    cc.args(STRICT).args(extra_sanitizers()).arg("-o").arg(&binary).arg(&c_path);
    let built = bounded("leak-probe", cc);
    assert!(built.status.success(), "the probe builds: {}", String::from_utf8_lossy(&built.stderr));
    let mut run = Command::new(&binary);
    run.env("ASAN_OPTIONS", "detect_leaks=1");
    let ran = bounded("leak-probe", run);
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(stderr.contains("LeakSanitizer") && stderr.contains("17 byte"), "the leak is reported:\n{stderr}");
    assert_ne!(ran.status.code(), Some(0), "a leak fails the run");
}

// ---------------------------------------------------------------------------
// Runtime: release points and counts.
// ---------------------------------------------------------------------------

/// In one module's initialization, a lent temporary is released right after
/// its global is stored, before the next global's initializer runs; a value
/// passed to `take` is released once, by the callee; a struct read through
/// one field releases its remaining owned fields in declaration order at its
/// own boundary; two lent temporaries of one initializer are released newest
/// first; the storage a view global points into is kept and readable in
/// `main`; and the owners of the two `raw` globals survive until the module's
/// last initializer has run, then are released once each, newest first.
#[test]
fn a_mixed_module_initializer_releases_each_owner_once_at_its_boundary() {
    let expected = "start\n\
free 1\n\
after lent\n\
after p\n\
free 4\n\
after taken\n\
free 5\nfree 6\n\
after rest\n\
free 10\nfree 9\n\
end\n\
free 8\nfree 7\nfree 3\nfree 2\n\
main kept 1 4 11 19\n";
    assert_case("mixed", &mixed_program(), expected);
}

/// Calls through a declared function, a func-typed global, a func-typed
/// field, a lambda-valued global, a lambda called in place, and dot calls of
/// declared functions all honor the callee's formal modes: the taken operand
/// (including a whole consumed subtree such as `adopt(tok(1))`) is released
/// once by the callee and never by the initializer, the lent sibling after
/// it is released once by the initializer right after the call, and a
/// consumed subtree lent to an outer call is released once after that call,
/// newest first with its siblings.
#[test]
fn initializer_calls_release_lent_operands_and_leave_taken_ones_to_the_callee() {
    let expected = "start\n\
pair 102\nfree 1\nfree 2\n\
after named\n\
pair 304\nfree 3\nfree 4\n\
after indirect\n\
pair 506\nfree 5\nfree 6\n\
after field\n\
free 8\nfree 7\n\
after lambda\n\
free 9\n\
after invoked\n\
pair 1112\nfree 11\nfree 12\n\
after dotted\n\
free 13\n\
after lent dot\n\
main 102 304 506 15 9 1112 13\n";
    assert_case("calls", &calls_program(), expected);
}

/// A template whose placeholder calls a function returning an owned `String`
/// releases that source without touching the text it was copied into: at a
/// view destination the text stays readable in `main`, at an integer
/// destination the text and the source are both released, and a `String`
/// stored straight into a view stays readable; nothing leaks and nothing is
/// read after release.
#[test]
fn a_template_source_is_released_apart_from_its_retained_copy() {
    let expected = "start\nafter label\nafter width\nafter direct\nmain v tok1 7 tok3\n";
    assert_case("template", &template_program(), expected);
}

/// Handles whose deleters are a Clorraine function and a foreign function
/// with a similar spelling are each released through their own deleter, once,
/// newest first within one initializer, whichever comes first in the source.
#[test]
fn native_and_ffi_deleters_with_similar_spellings_release_their_own_handles() {
    let expected = "start\n\
ffi free 2\nnative free 1\n\
after both\n\
native free 4\nffi free 3\n\
after swapped\n\
main 3 7\n";
    assert_case("deleters", DELETERS, expected);
}

/// Lent struct, fixed-array, box, growable and deeply nested temporaries of
/// handles release every handle once, in the same order with and without
/// forced helpers: struct fields in declaration order, array elements first
/// to last and outer extents first, a box's pointee fields, a growable
/// array's elements first to last, and two temporaries of one initializer
/// newest first. The two modes really release the temporaries differently.
#[test]
fn forced_and_ordinary_nested_initializer_drops_release_in_the_same_order() {
    let nest: String = [100, 101, 110, 111, 112, 113, 120, 121, 130, 131, 140, 141, 142, 143, 150]
        .iter()
        .map(|id| format!("free {id}\n"))
        .collect();
    let expected = [
        "free 10\nfree 11\nafter inner\n",
        "free 20\nfree 21\nafter row\n",
        "free 30\nfree 31\nafter box\n",
        "free 40\nfree 41\nafter list\n",
        "free 60\nfree 61\nfree 50\nfree 51\nafter pair\n",
        &nest,
        "after nest\nmain\n",
    ]
    .concat();
    let runs = assert_case("nested", &nested_program(), &expected);
    assert_ne!(runs[0].c, runs[1].c, "the forced mode releases the initializer's aggregates through helpers");
}

/// A temporary lent to `copyTok` inside a consumed argument is released by
/// the initializer right after the store, while the copy passed to `take` is
/// released once by the callee; the same statement in a function body
/// releases both. Neither helper mode changes this.
#[test]
fn a_borrowed_temporary_inside_a_consumed_initializer_argument_is_released() {
    let source = unbound_borrow_program();
    for forced in [false, true] {
        let mode = if forced { "forced helpers" } else { "ordinary" };
        let quiet = run_case(&format!("unbound-quiet-{forced}"), &source, forced, false);
        assert_eq!(
            quiet.stdout, "start\nfree 101\nfree 1\nafter n0\nfree 102\nfree 2\nmain 101 102\n",
            "unbound ({mode}): the inner temporary and the copy are each released once\nstderr:\n{}",
            quiet.stderr
        );
        assert_eq!(quiet.status, Some(0), "unbound ({mode}): exit status\nstderr:\n{}", quiet.stderr);
        let checked = run_case(&format!("unbound-leaks-{forced}"), &source, forced, true);
        assert_eq!(
            checked.stdout, quiet.stdout,
            "unbound ({mode}): leak detection must not change the output\nstderr:\n{}",
            checked.stderr
        );
        assert_eq!(checked.status, Some(0), "unbound ({mode}): exit status\nstderr:\n{}", checked.stderr);
        assert!(
            !checked.stderr.contains("Sanitizer") && !checked.stderr.contains("runtime error"),
            "unbound ({mode}): the initializer must not leak or report a sanitizer error:\n{}",
            checked.stderr
        );
    }
}

/// A temporary a consumed argument only borrows is released in every shape:
/// nested call arguments, a field or field chain of a fresh struct, a
/// conditional's arm or condition, a field of a conditional of fresh calls,
/// a lent field or condition inside a taken literal or conditional, and a
/// fresh struct's field moved into a taken literal or array element.
#[test]
fn a_consumed_argument_releases_the_temporaries_it_borrows() {
    let source = program(
        "spec.initactions.consumed",
        "import { String, stringOf } from std.text;\n",
        r#"
struct P { a: String; }
struct Q { p: P; s: String; }
struct Q2 { q: Q; t: String; }
struct K { p: P; n: i32; }
struct A { xs: String[2]; s: String; }

func copyS(s: String): String { return stringOf("copy"); }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkQ(): Q { return Q { p: P { a: stringOf("qa") }, s: stringOf("qs") }; }
func mkQ2(): Q2 { return Q2 { q: mkQ(), t: stringOf("qt") }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func pickP(take p: P, n: i32): P { return p; }
func eatP(take p: P): i32 { return i32(len(p.a)); }
func eatS(take s: String, n: i32): i32 { return i32(len(s)) + n; }
func eatK(take k: K): i32 { return i32(len(k.p.a)) + k.n; }
func eatA(take a: A): i32 { return i32(len(a.xs[0])) + i32(len(a.s)); }

let okG: bool = true;
let n0: i32 = eatS(copyS(stringOf("init")), 1);
let n1: i32 = eatS(mkQ2().q.s, 1);
let n2: i32 = eatP(mkQ2().q.p);
let n3: i32 = eatP(okG ? mkQ().p : P { a: note("E") });
let n4: i32 = eatP(okG ? mkQ().p : mkQ2().q.p);
let n5: i32 = eatP((okG ? mkQ() : mkQ()).p);
let n6: i32 = eatK(K { p: mkP("a"), n: cntP(mkP("b")) });
let n7: i32 = eatK(K { p: mkQ().p, n: 1 });
let n8: i32 = eatP(cntP(mkP("b")) > 0 ? mkP("a") : mkP("c"));
let n9: i32 = eatP(pickP(mkP("a"), cntP(mkP("b"))));
let n10: i32 = eatA(A { xs: [mkQ().s, note("x")], s: note("s") });
let n11: i32 = eatA(A { xs: [cntP(mkP("b")) > 0 ? note("x") : note("z"), note("y")], s: note("s") });

func main(): i32 {
    return 0;
}
"#,
    );
    assert_case("consumed", &source, "");
}

// ---------------------------------------------------------------------------
// Plan harness: the initializer plan, copied out of the compiler thread.
// ---------------------------------------------------------------------------

/// A slot identity without the module and binding names it is checked to
/// carry: `(occurrence, slot)`.
type Key = (u32, u32);

/// The deleter of a handle recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Del {
    Builtin,
    Native { module: String, name: String },
    Ffi { name: String },
}

/// How a slot's value is released, resolved one level.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Rec {
    Handle(Del),
    Box { element: bool },
    Struct { fields: Vec<String> },
    Fixed { extents: Vec<usize> },
    Growable { element: bool, expression: bool },
}

/// One recipe with its helper choice.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RecView {
    rec: Rec,
    /// The concrete type the recipe releases.
    ty: Ty,
    helper: bool,
}

/// One slot as the plan lists it.
#[derive(Clone, Debug)]
struct SlotView {
    id: SlotId,
    origin: SlotOrigin,
    kind: SlotKind,
    /// The source text of the expression whose value the slot holds.
    text: String,
    ty: Ty,
    recipe: Option<RecView>,
}

/// One call as the plan lists it.
#[derive(Clone, Debug)]
struct CallView {
    text: String,
    kind: CallKind,
    receiver_offset: u32,
    modes: Vec<ParamMode>,
}

/// One initializer's plan.
#[derive(Clone, Debug)]
struct InitView {
    global: String,
    retains: bool,
    keeps_owners: bool,
    slots: Vec<SlotView>,
    releases: Vec<SlotId>,
    calls: Vec<CallView>,
    /// The handle occurrences the current plan records, with the deleter of
    /// their release.
    handle_occurrences: Vec<(Ty, Option<Del>)>,
}

/// The plan of one module.
#[derive(Clone, Debug)]
struct ModuleView {
    module: String,
    inits: Vec<InitView>,
    module_releases: Vec<SlotId>,
}

impl ModuleView {
    /// The plan of the initializer of `global`.
    fn init(&self, global: &str) -> &InitView {
        self.inits
            .iter()
            .find(|init| init.global == global)
            .unwrap_or_else(|| panic!("{}: no initializer plan for '{global}'", self.module))
    }
}

impl InitView {
    /// Every slot holding the value of the expression spelled `text`.
    fn slots_of(&self, text: &str) -> Vec<&SlotView> {
        self.slots.iter().filter(|slot| slot.text == text).collect()
    }

    /// The one slot holding the value of `text`.
    fn slot(&self, text: &str) -> &SlotView {
        let found = self.slots_of(text);
        assert_eq!(found.len(), 1, "'{}': expected one slot for `{text}`, found {found:?}\nall slots: {:#?}", self.global, self.slots);
        found[0]
    }

    /// The one call spelled `text`.
    fn call(&self, text: &str) -> &CallView {
        let found: Vec<&CallView> = self.calls.iter().filter(|call| call.text == text).collect();
        assert_eq!(found.len(), 1, "'{}': expected one call `{text}`, found {found:?}\nall calls: {:#?}", self.global, self.calls);
        found[0]
    }
}

/// Resolves a recipe one level.
fn rec_view(plan: &ActionPlan, id: RecipeId) -> RecView {
    let recipe = &plan.recipes()[id.index() as usize];
    let rec = match &recipe.kind {
        RecipeKind::Handle { deleter } => Rec::Handle(match deleter {
            Deleter::Builtin(_) => Del::Builtin,
            Deleter::Native { module, name } => Del::Native { module: module.clone(), name: name.clone() },
            Deleter::Ffi { name } => Del::Ffi { name: name.clone() },
        }),
        RecipeKind::Box { element } => Rec::Box { element: element.is_some() },
        RecipeKind::Struct { fields, .. } => Rec::Struct { fields: fields.iter().map(|(name, _)| name.clone()).collect() },
        RecipeKind::FixedArray { extents, .. } => Rec::Fixed { extents: extents.clone() },
        RecipeKind::Growable { element, .. } => Rec::Growable { element: element.is_some(), expression: recipe.expression },
    };
    RecView { rec, ty: recipe.ty.clone(), helper: recipe.helper.is_some() }
}

/// The deleter of a handle recipe, if `id` names one.
fn deleter_of(plan: &ActionPlan, id: RecipeId) -> Option<Del> {
    match rec_view(plan, id).rec {
        Rec::Handle(del) => Some(del),
        _ => None,
    }
}

/// The source text a span covers, or a marker when it is not in `text`.
fn spelled(text: &str, span: clc::span::Span) -> String {
    text.get(span.start as usize..span.end as usize).map(str::to_owned).unwrap_or_else(|| format!("<span {span:?}>"))
}

/// Analyzes and plans one host program in the given helper mode and copies
/// out the initializer plans of `module`.
fn plan_module(tag: &str, module: &str, text: &str, forced: bool) -> ModuleView {
    let tag = tag.to_owned();
    let module = module.to_owned();
    let text = text.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let files = vec![SourceFile { path: format!("{tag}.clo"), text: text.clone() }];
        let analysis = analyze(Profile::Host, files, Mode::Full, true);
        let errors: Vec<String> = analysis
            .diagnostics
            .items()
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message))
            .collect();
        assert!(errors.is_empty(), "{tag}: the program must analyze cleanly; errors: {errors:?}");
        let (sema, ownership) = analysis.typed.as_ref().unwrap_or_else(|| panic!("{tag}: must type-check"));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).unwrap_or_else(|error| panic!("{tag}: preparation failed: {error}"));
        let plan = actions::plan(loaded, sema, ownership, &program, forced).unwrap_or_else(|error| panic!("{tag}: planning failed: {error}"));
        let inits = plan
            .initializers()
            .iter()
            .filter(|init| init.module == module)
            .map(|init| InitView {
                global: init.global.clone(),
                retains: init.retains,
                keeps_owners: init.keeps_owners,
                slots: init
                    .slots()
                    .iter()
                    .map(|slot| SlotView {
                        id: slot.id.clone(),
                        origin: slot.origin,
                        kind: slot.kind,
                        text: spelled(&text, slot.span),
                        ty: slot.ty.clone(),
                        recipe: slot.recipe.map(|id| rec_view(&plan, id)),
                    })
                    .collect(),
                releases: init.releases().to_vec(),
                calls: init
                    .calls()
                    .iter()
                    .map(|call| CallView {
                        text: spelled(&text, call.span),
                        kind: call.kind,
                        receiver_offset: call.receiver_offset,
                        modes: call.modes.clone(),
                    })
                    .collect(),
                handle_occurrences: init
                    .occurrences()
                    .filter(|occurrence| matches!(occurrence.ty.kind, TyKind::Handle(_)))
                    .map(|occurrence| (occurrence.ty.clone(), occurrence.release.and_then(|id| deleter_of(&plan, id))))
                    .collect(),
            })
            .collect();
        let module_releases = plan.module_releases(&module).to_vec();
        let view = ModuleView { module: module.clone(), inits, module_releases };
        check_rules(&tag, &view);
        view
    })
}

/// The handle name of a type, if it is a handle.
fn handle_name(ty: &Ty) -> Option<&str> {
    match &ty.kind {
        TyKind::Handle(name) => Some(name.rsplit('.').next().unwrap_or(name)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Plan-wide rules.
// ---------------------------------------------------------------------------

/// The rules every initializer plan keeps: identities name their own module
/// and binding, are unique, and number slots from zero within an occurrence;
/// every `Owned` slot carries a recipe of its own type and is released
/// exactly once, either right after its store or at the module's end (the
/// latter exactly when the binding keeps its owners); no `Retained` or
/// `Adopted` slot is released; and every release names a slot of the plan.
fn check_rules(tag: &str, view: &ModuleView) {
    let mut all: BTreeMap<SlotId, (String, SlotKind)> = BTreeMap::new();
    for init in &view.inits {
        let who = format!("{tag}: '{}'", init.global);
        let mut per_occurrence: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for slot in &init.slots {
            assert_eq!(slot.id.module, view.module, "{who}: slot {:?} names its module", slot.id);
            assert_eq!(slot.id.global, init.global, "{who}: slot {:?} names its binding", slot.id);
            assert!(all.insert(slot.id.clone(), (init.global.clone(), slot.kind)).is_none(), "{who}: slot {:?} is listed twice", slot.id);
            per_occurrence.entry(slot.id.occurrence).or_default().push(slot.id.slot);
            match (slot.kind, &slot.recipe) {
                (SlotKind::Owned, Some(recipe)) => {
                    assert_eq!(recipe.ty, slot.ty, "{who}: the recipe of `{}` releases its own type", slot.text)
                }
                (SlotKind::Owned, None) => panic!("{who}: owned slot `{}` has no recipe", slot.text),
                (_, Some(_)) => panic!("{who}: {:?} slot `{}` carries a release recipe", slot.kind, slot.text),
                (_, None) => {}
            }
        }
        for (occurrence, mut slots) in per_occurrence {
            slots.sort_unstable();
            let expected: Vec<u32> = (0..slots.len() as u32).collect();
            assert_eq!(slots, expected, "{who}: slots of occurrence {occurrence} are numbered from zero");
        }
        if init.keeps_owners {
            assert!(init.releases.is_empty(), "{who}: a binding that keeps its owners releases nothing at its store: {:?}", init.releases);
        }
        if init.retains {
            assert!(init.keeps_owners, "{who}: a binding that retains view storage also keeps its owners");
        }
    }
    let mut released: BTreeMap<SlotId, usize> = BTreeMap::new();
    for init in &view.inits {
        for id in &init.releases {
            assert_eq!(id.global, init.global, "{tag}: '{}' releases only its own slots: {id:?}", init.global);
            *released.entry(id.clone()).or_default() += 1;
        }
    }
    for id in &view.module_releases {
        let keeps = view.inits.iter().find(|init| init.global == id.global).map(|init| init.keeps_owners);
        assert_eq!(keeps, Some(true), "{tag}: only a binding that keeps its owners releases at the module's end: {id:?}");
        *released.entry(id.clone()).or_default() += 1;
    }
    for (id, count) in &released {
        let (global, kind) = all.get(id).unwrap_or_else(|| panic!("{tag}: release of unknown slot {id:?}"));
        assert_eq!(*kind, SlotKind::Owned, "{tag}: '{global}' releases a {kind:?} slot {id:?}");
        assert_eq!(*count, 1, "{tag}: '{global}' releases slot {id:?} {count} times");
    }
    for (id, (global, kind)) in &all {
        if *kind == SlotKind::Owned {
            assert!(released.contains_key(id), "{tag}: '{global}' never releases owned slot {id:?}");
        }
    }
}

/// The `(occurrence, slot)` keys of a list of identities.
fn keys(ids: &[SlotId]) -> Vec<Key> {
    ids.iter().map(|id| (id.occurrence, id.slot)).collect()
}

/// The `(global, occurrence, slot)` keys of a list of identities.
fn global_keys(ids: &[SlotId]) -> Vec<(String, u32, u32)> {
    ids.iter().map(|id| (id.global.clone(), id.occurrence, id.slot)).collect()
}

/// The key of one slot.
fn key(slot: &SlotView) -> Key {
    (slot.id.occurrence, slot.id.slot)
}

/// The identity of the one slot holding `text` in `global`'s initializer.
fn id_of(view: &ModuleView, global: &str, text: &str) -> SlotId {
    view.init(global).slot(text).id.clone()
}

/// True when no release list of the module names a slot of `global`'s
/// initializer whose text is `text`.
fn never_released(view: &ModuleView, global: &str, text: &str) -> bool {
    let init = view.init(global);
    let ids: BTreeSet<SlotId> = init.slots_of(text).iter().map(|slot| slot.id.clone()).collect();
    !init.releases.iter().chain(view.module_releases.iter()).any(|id| ids.contains(id))
}

// ---------------------------------------------------------------------------
// Plan: slot kinds and release order.
// ---------------------------------------------------------------------------

/// The mixed module's plan: the string a view global points into is a
/// retained slot nobody releases; a lent call argument is an owned pin
/// released right after its store; a value passed to `take` is an adopted
/// slot nobody releases; a struct read through one field is an owned residual
/// released by its struct recipe of the remaining owned fields; two lent
/// arguments are released newest first; and the `raw` globals keep their
/// owners, which are released at the module's end, newest first across both
/// globals.
#[test]
fn should_classify_and_order_every_owner_of_a_mixed_module_initializer() {
    let tag = "plan-mixed";
    let view = plan_module(tag, "spec.initactions.mixed", &mixed_program(), false);

    let shown = view.init("shown");
    assert!(shown.retains && shown.keeps_owners, "{tag}: a view global keeps what it points into: {shown:?}");
    let kept = shown.slot("stringOf(\"kept\")");
    assert_eq!(kept.kind, SlotKind::Retained, "{tag}: the view's backing is retained: {kept:?}");
    assert!(never_released(&view, "shown", "stringOf(\"kept\")"), "{tag}: the retained backing is never released");

    let lent = view.init("lent");
    assert!(!lent.retains && !lent.keeps_owners, "{tag}: an integer global keeps nothing: {lent:?}");
    let one = lent.slot("tok(1)");
    assert_eq!((one.origin, one.kind), (SlotOrigin::Pin, SlotKind::Owned), "{tag}: a lent argument is an owned pin: {one:?}");
    assert_eq!(lent.releases, vec![one.id.clone()], "{tag}: the lent pin is released after the store");

    let taken = view.init("taken");
    let four = taken.slot("tok(4)");
    assert_eq!(four.kind, SlotKind::Adopted, "{tag}: a taken argument is adopted by the callee: {four:?}");
    assert!(taken.releases.is_empty(), "{tag}: nothing of `consume(tok(4))` is released by the initializer: {taken:?}");

    let rest = view.init("rest");
    let pair = rest.slot("mkPair(5, 6)");
    assert_eq!((pair.origin, pair.kind), (SlotOrigin::Residual, SlotKind::Owned), "{tag}: the projected temporary is an owned residual: {pair:?}");
    let recipe = pair.recipe.as_ref().expect("an owned slot has a recipe");
    assert_eq!(recipe.rec, Rec::Struct { fields: vec!["a".into(), "b".into()] }, "{tag}: the residual releases the owned fields in declaration order");
    assert_eq!(rest.releases, vec![pair.id.clone()], "{tag}: the residual is released after the store");

    let both = view.init("both");
    let nine = both.slot("tok(9)");
    let ten = both.slot("tok(10)");
    for slot in [nine, ten] {
        assert_eq!((slot.origin, slot.kind), (SlotOrigin::Pin, SlotKind::Owned), "{tag}: {slot:?}");
    }
    assert_eq!(both.releases, vec![ten.id.clone(), nine.id.clone()], "{tag}: two lent pins are released newest first");

    for global in ["p", "q"] {
        let init = view.init(global);
        assert!(init.keeps_owners && !init.retains, "{tag}: a raw global keeps its owners without retaining them: {init:?}");
    }
    let expected = vec![
        id_of(&view, "q", "tok(8)"),
        id_of(&view, "q", "tok(7)"),
        id_of(&view, "p", "tok(3)"),
        id_of(&view, "p", "tok(2)"),
    ];
    assert_eq!(
        global_keys(&view.module_releases),
        global_keys(&expected),
        "{tag}: the surviving owners are released at the module's end, newest first"
    );
}

/// Slot identities, kinds, release lists and the module's end releases are
/// the same when the module is planned again and when it is planned with
/// forced helpers; only the helper choice of the recipes may differ.
#[test]
fn should_keep_initializer_slot_identities_stable_across_runs_and_helper_modes() {
    let tag = "plan-stable";
    let source = mixed_program();
    let first = plan_module(tag, "spec.initactions.mixed", &source, false);
    let again = plan_module(tag, "spec.initactions.mixed", &source, false);
    let forced = plan_module(tag, "spec.initactions.mixed", &source, true);
    for global in ["shown", "lent", "p", "taken", "rest", "q", "both"] {
        assert!(!first.init(global).slots.is_empty(), "{tag}: '{global}' lists its owner-bearing slots");
    }
    assert_eq!(first.module_releases.len(), 4, "{tag}: the two raw globals leave four owners for the module's end");
    let shape = |view: &ModuleView| -> Vec<(String, Vec<(SlotId, SlotOrigin, SlotKind, String)>, Vec<SlotId>)> {
        view.inits
            .iter()
            .map(|init| {
                (
                    init.global.clone(),
                    init.slots.iter().map(|slot| (slot.id.clone(), slot.origin, slot.kind, slot.text.clone())).collect(),
                    init.releases.clone(),
                )
            })
            .collect()
    };
    assert_eq!(shape(&first), shape(&again), "{tag}: planning twice gives the same slots");
    assert_eq!(shape(&first), shape(&forced), "{tag}: forced helpers give the same slots");
    assert_eq!(first.module_releases, again.module_releases, "{tag}: the same module-end releases");
    assert_eq!(first.module_releases, forced.module_releases, "{tag}: the same module-end releases when forced");
}

// ---------------------------------------------------------------------------
// Plan: call modes, pins and consumed subtrees.
// ---------------------------------------------------------------------------

/// Each call of an initializer records its callee's formal modes before its
/// arguments are prepared: a declared function and a dot call of one are
/// named calls, a dot call's receiver fills the first formal, func-typed
/// globals, fields and lambda-valued globals are indirect calls with their
/// own signature's modes, and a lambda called in place is a closure call.
#[test]
fn should_record_formal_modes_for_named_indirect_and_closure_calls() {
    let tag = "plan-modes";
    let view = plan_module(tag, "spec.initactions.calls", &calls_program(), false);
    let cases: [(&str, &str, CallKind, u32, Vec<ParamMode>); 10] = [
        ("named", "pair(adopt(tok(1)), tok(2))", CallKind::Named, 0, vec![ParamMode::Take, ParamMode::None]),
        ("named", "adopt(tok(1))", CallKind::Named, 0, vec![ParamMode::Take]),
        ("named", "tok(2)", CallKind::Named, 0, vec![ParamMode::None]),
        ("indirect", "viaGlobal(adopt(tok(3)), tok(4))", CallKind::Indirect, 0, vec![ParamMode::Take, ParamMode::None]),
        ("field", "ops.run(adopt(tok(5)), tok(6))", CallKind::Indirect, 0, vec![ParamMode::Take, ParamMode::None]),
        ("lambda", "peek(adopt(tok(7)))", CallKind::Indirect, 0, vec![ParamMode::None]),
        ("lambda", "peek(tok(8))", CallKind::Indirect, 0, vec![ParamMode::None]),
        ("invoked", "((t: Tok) => probe_tok_id(t))(tok(9))", CallKind::Closure, 0, vec![ParamMode::None]),
        ("dotted", "tok(11).pair(tok(12))", CallKind::Named, 1, vec![ParamMode::Take, ParamMode::None]),
        ("lentDot", "tok(13).idOf()", CallKind::Named, 1, vec![ParamMode::None]),
    ];
    for (global, text, kind, offset, modes) in cases {
        let call = view.init(global).call(text);
        assert_eq!(call.kind, kind, "{tag}: '{global}' `{text}` call kind");
        assert_eq!(call.receiver_offset, offset, "{tag}: '{global}' `{text}` receiver offset");
        assert_eq!(call.modes, modes, "{tag}: '{global}' `{text}` formal modes");
    }
}

/// A taken argument is adopted together with its whole consumed subtree,
/// and the lent sibling evaluated after it is an owned pin the initializer
/// releases once, for named, indirect, field and dot calls alike; a consumed
/// subtree lent to an outer call is owned and released after that call,
/// newest first with its lent sibling; a lambda called in place releases its
/// lent argument.
#[test]
fn should_adopt_the_taken_subtree_and_release_the_lent_sibling() {
    let tag = "plan-pins";
    let view = plan_module(tag, "spec.initactions.calls", &calls_program(), false);
    for (global, taken, inner, lent) in [
        ("named", "adopt(tok(1))", "tok(1)", "tok(2)"),
        ("indirect", "adopt(tok(3))", "tok(3)", "tok(4)"),
        ("field", "adopt(tok(5))", "tok(5)", "tok(6)"),
    ] {
        let init = view.init(global);
        let outer = init.slot(taken);
        assert_eq!((outer.origin, outer.kind), (SlotOrigin::Pin, SlotKind::Adopted), "{tag}: '{global}' `{taken}` is an adopted pin: {outer:?}");
        let nested = init.slot(inner);
        assert_eq!(nested.kind, SlotKind::Adopted, "{tag}: '{global}' `{inner}` inside the consumed subtree is adopted: {nested:?}");
        let sibling = init.slot(lent);
        assert_eq!((sibling.origin, sibling.kind), (SlotOrigin::Pin, SlotKind::Owned), "{tag}: '{global}' lent sibling `{lent}`: {sibling:?}");
        assert_eq!(init.releases, vec![sibling.id.clone()], "{tag}: '{global}' releases exactly the lent sibling");
        assert!(key(outer) < key(sibling), "{tag}: '{global}' pins are created in argument order");
    }

    let lambda = view.init("lambda");
    let adopted = lambda.slot("tok(7)");
    assert_eq!(adopted.kind, SlotKind::Adopted, "{tag}: `tok(7)` is taken by `adopt`: {adopted:?}");
    let subtree = lambda.slot("adopt(tok(7))");
    let eight = lambda.slot("tok(8)");
    for slot in [subtree, eight] {
        assert_eq!(slot.kind, SlotKind::Owned, "{tag}: a value lent to the lambda is owned: {slot:?}");
    }
    assert_eq!(keys(&lambda.releases), vec![key(eight), key(subtree)], "{tag}: newest first");

    let invoked = view.init("invoked");
    let nine = invoked.slot("tok(9)");
    assert_eq!(nine.kind, SlotKind::Owned, "{tag}: {nine:?}");
    assert_eq!(invoked.releases, vec![nine.id.clone()], "{tag}: the closure call's lent argument is released");

    let dotted = view.init("dotted");
    let receiver = dotted.slot("tok(11)");
    assert_eq!(receiver.kind, SlotKind::Adopted, "{tag}: a taken receiver is adopted: {receiver:?}");
    let twelve = dotted.slot("tok(12)");
    assert_eq!(twelve.kind, SlotKind::Owned, "{tag}: {twelve:?}");
    assert_eq!(dotted.releases, vec![twelve.id.clone()], "{tag}: only the lent argument after the receiver is released");

    let lent_dot = view.init("lentDot");
    let thirteen = lent_dot.slot("tok(13)");
    assert_eq!(thirteen.kind, SlotKind::Owned, "{tag}: a lent receiver is owned: {thirteen:?}");
    assert_eq!(lent_dot.releases, vec![thirteen.id.clone()], "{tag}: the lent receiver is released");
}

// ---------------------------------------------------------------------------
// Plan: templates.
// ---------------------------------------------------------------------------

/// An owned template source has two slots on its occurrence: the source,
/// owned and released once, and the text copy the template adopts. At a
/// view destination the template's text is retained and the source is
/// released at the module's end; at an integer destination the text is
/// owned and released right after the store, before the source. A `String`
/// stored straight into a view is retained.
#[test]
fn should_release_a_template_source_apart_from_its_adopted_copy() {
    let tag = "plan-template";
    let view = plan_module(tag, "spec.initactions.template", &template_program(), false);
    for (global, source) in [("label", "nameOf(1)"), ("width", "nameOf(22)")] {
        let init = view.init(global);
        let slots = init.slots_of(source);
        let kinds: BTreeSet<String> = slots.iter().map(|slot| format!("{:?}", slot.kind)).collect();
        assert_eq!(slots.len(), 2, "{tag}: '{global}' `{source}` has a source slot and a copy slot: {slots:?}");
        assert_eq!(kinds, ["Adopted".to_owned(), "Owned".to_owned()].into_iter().collect(), "{tag}: '{global}' `{source}`");
        let (owned, adopted): (Vec<&SlotView>, Vec<&SlotView>) = slots.iter().partition(|slot| slot.kind == SlotKind::Owned);
        assert_eq!(owned[0].id.occurrence, adopted[0].id.occurrence, "{tag}: '{global}' source and copy share the occurrence");
    }

    let label = view.init("label");
    assert!(label.retains && label.keeps_owners, "{tag}: {label:?}");
    let text = label.slot("$\"v {nameOf(1)}\"");
    assert_eq!(text.kind, SlotKind::Retained, "{tag}: the view's text is retained: {text:?}");
    let label_source = label.slots_of("nameOf(1)").into_iter().find(|slot| slot.kind == SlotKind::Owned).expect("owned source");
    assert!(view.module_releases.contains(&label_source.id), "{tag}: the source is released at the module's end");

    let width = view.init("width");
    assert!(!width.keeps_owners, "{tag}: {width:?}");
    let whole = width.slot("$\"w {nameOf(22)}\"");
    assert_eq!(whole.kind, SlotKind::Owned, "{tag}: an integer destination releases the text: {whole:?}");
    let width_source = width.slots_of("nameOf(22)").into_iter().find(|slot| slot.kind == SlotKind::Owned).expect("owned source");
    assert_eq!(width.releases, vec![whole.id.clone(), width_source.id.clone()], "{tag}: text first, then its source");

    let direct = view.init("direct");
    let stored = direct.slot("nameOf(3)");
    assert_eq!(stored.kind, SlotKind::Retained, "{tag}: a String stored into a view is retained: {stored:?}");
}

// ---------------------------------------------------------------------------
// Plan: deleters and recipes.
// ---------------------------------------------------------------------------

/// The occurrences an initializer records today release `Tok` through the
/// Clorraine `releaseTok` and `Raw` through the foreign `release_tok`, and
/// the owned slots of both initializers carry the same two distinct targets.
#[test]
fn should_resolve_similar_native_and_ffi_initializer_deleters_to_distinct_targets() {
    let tag = "plan-deleters";
    let view = plan_module(tag, "spec.initactions.deleters", DELETERS, false);
    let native = Del::Native { module: "spec.initactions.deleters".into(), name: "releaseTok".into() };
    let foreign = Del::Ffi { name: "release_tok".into() };
    for global in ["both", "swapped"] {
        let init = view.init(global);
        let mut seen: Vec<(String, Del)> = Vec::new();
        for (ty, deleter) in &init.handle_occurrences {
            if let Some(deleter) = deleter {
                seen.push((handle_name(ty).unwrap_or("?").to_owned(), deleter.clone()));
            }
        }
        assert!(seen.contains(&("Tok".into(), native.clone())), "{tag}: '{global}' releases Tok natively: {seen:?}");
        assert!(seen.contains(&("Raw".into(), foreign.clone())), "{tag}: '{global}' releases Raw through the ffi: {seen:?}");
        assert!(
            seen.iter().all(|(name, deleter)| (name == "Tok" && *deleter == native) || (name == "Raw" && *deleter == foreign)),
            "{tag}: '{global}' never crosses the two targets: {seen:?}"
        );
        let owned: Vec<(String, Rec)> = init
            .slots
            .iter()
            .filter(|slot| slot.kind == SlotKind::Owned)
            .map(|slot| (handle_name(&slot.ty).unwrap_or("?").to_owned(), slot.recipe.as_ref().expect("recipe").rec.clone()))
            .collect();
        let mut sorted = owned.clone();
        sorted.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            sorted,
            vec![("Raw".to_owned(), Rec::Handle(foreign.clone())), ("Tok".to_owned(), Rec::Handle(native.clone()))],
            "{tag}: '{global}' owned slots: {owned:?}"
        );
    }
}

/// Lent aggregate temporaries are owned slots whose recipes describe the
/// release: a struct's owned fields in declaration order, a fixed array's
/// extents, a box with an owned element, a growable array with owned
/// elements and no expression form. Forced helpers change only the helper
/// choice of struct and fixed-array recipes, never the slots, their kinds or
/// the release order.
#[test]
fn should_plan_nested_initializer_recipes_identically_in_both_helper_modes() {
    let tag = "plan-nested";
    let source = nested_program();
    let ordinary = plan_module(tag, "spec.initactions.nested", &source, false);
    let forced = plan_module(tag, "spec.initactions.nested", &source, true);
    let expected = [
        ("a", "mkInner(10)", Rec::Struct { fields: vec!["x".into(), "y".into()] }),
        ("b", "mkRow(20)", Rec::Fixed { extents: vec![2] }),
        ("c", "mkBox(30)", Rec::Box { element: true }),
        ("d", "mkList(40)", Rec::Growable { element: true, expression: false }),
    ];
    for (global, text, rec) in expected {
        let plain = ordinary.init(global).slot(text);
        let helped = forced.init(global).slot(text);
        for slot in [plain, helped] {
            assert_eq!(slot.kind, SlotKind::Owned, "{tag}: '{global}' `{text}`: {slot:?}");
            assert_eq!(slot.recipe.as_ref().expect("recipe").rec, rec, "{tag}: '{global}' `{text}` recipe");
        }
        if matches!(rec, Rec::Struct { .. } | Rec::Fixed { .. }) {
            assert!(helped.recipe.as_ref().expect("recipe").helper, "{tag}: '{global}' forced mode releases through a helper");
        }
        assert_eq!(ordinary.init(global).releases, vec![plain.id.clone()], "{tag}: '{global}' ordinary releases");
        assert_eq!(forced.init(global).releases, vec![helped.id.clone()], "{tag}: '{global}' forced releases");
    }
    for view in [&ordinary, &forced] {
        let e = view.init("e");
        let inner = e.slot("mkInner(50)");
        let row = e.slot("mkRow(60)");
        assert_eq!(keys(&e.releases), vec![key(row), key(inner)], "{tag}: two lent aggregates are released newest first");
        let f = view.init("f");
        let nest = f.slot("mkNest(100)");
        let fields = vec!["row", "grid", "boxed", "list", "inners", "last"].into_iter().map(str::to_owned).collect();
        assert_eq!(nest.recipe.as_ref().expect("recipe").rec, Rec::Struct { fields }, "{tag}: every owned field in declaration order");
    }
    let shape = |view: &ModuleView| -> Vec<(String, Vec<(SlotId, SlotKind)>, Vec<SlotId>)> {
        view.inits
            .iter()
            .map(|init| (init.global.clone(), init.slots.iter().map(|slot| (slot.id.clone(), slot.kind)).collect(), init.releases.clone()))
            .collect()
    };
    assert_eq!(shape(&ordinary), shape(&forced), "{tag}: the helper mode changes no slot and no release order");
}

// ---------------------------------------------------------------------------
// Plan: the unbound nested borrow.
// ---------------------------------------------------------------------------

/// The copy passed to `take` is adopted by the callee, and the temporary
/// lent to `copyTok` inside it is owned and released once by the initializer;
/// the borrowed value is not adopted and no transfer is invented.
#[test]
fn should_own_and_release_a_borrowed_temporary_inside_a_consumed_argument() {
    let tag = "plan-unbound";
    let view = plan_module(tag, "spec.initactions.unbound", &unbound_borrow_program(), false);
    let init = view.init("n0");
    let copy = init.slot("copyTok(tok(1))");
    assert_eq!(copy.kind, SlotKind::Adopted, "{tag}: the copy is adopted by `consume`: {copy:?}");
    let inner = init.slot("tok(1)");
    assert_eq!(inner.kind, SlotKind::Owned, "{tag}: the borrowed temporary is owned by the initializer: {inner:?}");
    assert!(!never_released(&view, "n0", "tok(1)"), "{tag}: the borrowed temporary is released");
    assert_eq!(init.releases, vec![inner.id.clone()], "{tag}: the initializer releases only the borrowed temporary");
}
