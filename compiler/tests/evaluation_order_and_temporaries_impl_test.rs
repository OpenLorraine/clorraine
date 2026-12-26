//! Implementation tests for evaluation order and temporaries.
//!
//! These tests pin the emitted C shapes behind the specification suite. A
//! `++`/`--` whose result is read stores that result into a fresh compiler
//! temporary, and the consumer reads the temporary. The update itself is
//! spelled through the unsigned type of the same width (`unsigned int` below
//! 32 bits), so the host and vbcc builds, which pass no `-fwrapv`, never
//! overflow a signed C type. The place is read once and written once in every
//! form:
//!
//! - an eagerly evaluated update is two statements at its own position;
//! - a conditionally evaluated one (a short-circuit right side or a `?:` arm)
//!   lowers into explicit branch statements on the path that evaluates it;
//! - a loop condition's update fills before every test, in the condition's
//!   source order;
//! - a `for` step keeps the comma form inside the C header.
//!
//! An eagerly evaluated float update also uses explicit read/compute/store
//! statements; a deferred float update keeps the C operator on its evaluated
//! path. Each test compiles a program for one profile and inspects the C text
//! only.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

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
            "clc-evalorder-impl-{}-{tag}-{sequence}",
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

/// Compiles the file at `source` for `profile` and returns the emitted C, or
/// `None` when the front end rejects it.
fn try_emit_file(scratch: &ScratchDir, profile: &str, source: &Path) -> Option<String> {
    let c_path = scratch.path().join(format!("out-{profile}.c"));
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile, "-o"])
        .arg(&c_path)
        .arg(source)
        .output()
        .expect("failed to spawn the compiler binary");
    if output.status.code() != Some(0) {
        return None;
    }
    Some(std::fs::read_to_string(&c_path).expect("read the emitted C"))
}

/// Compiles `source` for `profile` and returns the emitted C; a rejected
/// program fails the test with the compiler's diagnostics.
fn emit(tag: &str, profile: &str, source: &str) -> String {
    let scratch = ScratchDir::new(tag);
    let path = scratch.path().join("main.clo");
    std::fs::write(&path, source).unwrap_or_else(|err| panic!("{tag}: cannot write the program: {err}"));
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile, "-o"])
        .arg(&c_path)
        .arg(&path)
        .output()
        .expect("failed to spawn the compiler binary");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{tag}: the front end rejected the program; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&c_path).expect("read the emitted C")
}

/// The body of the function whose definition ends with `signature`, up to
/// its closing brace.
fn function_body<'a>(tag: &str, emitted: &'a str, signature: &str) -> &'a str {
    let start = emitted
        .find(signature)
        .unwrap_or_else(|| panic!("{tag}: the emitted C does not contain {signature:?}:\n{emitted}"));
    let text = &emitted[start + signature.len()..];
    let end = text
        .find("\n}")
        .unwrap_or_else(|| panic!("{tag}: the body after {signature:?} has no closing brace"));
    &text[..end]
}

/// Asserts that `needle` occurs in `text`.
fn assert_contains(tag: &str, text: &str, needle: &str) {
    assert!(text.contains(needle), "{tag}: expected {needle:?} in:\n{text}");
}

/// Asserts that `needle` does not occur in `text`.
fn assert_absent(tag: &str, text: &str, needle: &str) {
    assert!(!text.contains(needle), "{tag}: unexpected {needle:?} in:\n{text}");
}

/// The emitted C text with every `#line` directive removed, so adjacent
/// statements can be matched as one block.
fn without_line_directives(emitted: &str) -> String {
    emitted
        .lines()
        .filter(|line| !line.trim_start().starts_with("#line"))
        .collect::<Vec<&str>>()
        .join("\n")
}

/// Every integer width with the unsigned C type its update is computed in.
const WIDTHS: [(&str, &str, &str); 8] = [
    ("i8", "I8", "unsigned int"),
    ("i16", "I16", "unsigned int"),
    ("i32", "I32", "u32"),
    ("isize", "Isize", "usize"),
    ("u8", "U8", "unsigned int"),
    ("u16", "U16", "unsigned int"),
    ("u32", "U32", "u32"),
    ("usize", "Usize", "usize"),
];

/// A program with one postfix-increment and one prefix-decrement function per
/// integer width, each called from `main` so every one is emitted.
fn widths_program() -> String {
    let mut program = String::from("module spec.eotimpl.widths;\n\n");
    let mut calls = String::new();
    for (ty, suffix, _) in WIDTHS {
        program.push_str(&format!(
            "func post{suffix}(x: {ty}): {ty} {{\n    let a: {ty} = x;\n    let b: {ty} = a++;\n    return b + a;\n}}\n\n"
        ));
        program.push_str(&format!(
            "func pre{suffix}(x: {ty}): {ty} {{\n    let a: {ty} = x;\n    let b: {ty} = --a;\n    return b + a;\n}}\n\n"
        ));
        calls.push_str(&format!("    t = t + i32(post{suffix}(1)) + i32(pre{suffix}(1));\n"));
    }
    program.push_str(&format!(
        "func main(): i32 {{\n    let t: i32 = 0;\n{calls}    return t - 8;\n}}\n"
    ));
    program
}

#[test]
fn should_store_through_the_unsigned_form_of_every_width_when_an_update_is_read_eagerly() {
    let tag = "widths";
    let emitted = without_line_directives(&emit(tag, "host", &widths_program()));
    for (ty, suffix, unsigned) in WIDTHS {
        let post = function_body(tag, &emitted, &format!("_post{suffix}({ty} x)\n{{"));
        // A 32-bit unsigned update is now an explicit read/modify/write
        // statement whose arithmetic carries its own casts; signed and narrow
        // unsigned widths still use the binary emitter's wrapping form.
        let postfix = if unsigned == ty {
            format!(
                "    __cl_tmp0 = a;\n    a = ({ty})((({unsigned})(__cl_tmp0) + ({unsigned})(1)));\n    b = __cl_tmp0;"
            )
        } else {
            format!("    __cl_tmp0 = a;\n    a = ({ty})(({unsigned})__cl_tmp0 + ({unsigned})1);\n    b = __cl_tmp0;")
        };
        assert_contains(tag, post, &postfix);
        let pre = function_body(tag, &emitted, &format!("_pre{suffix}({ty} x)\n{{"));
        let prefix = if unsigned == ty {
            format!(
                "    __cl_tmp0 = ({ty})((({unsigned})(a) - ({unsigned})(1)));\n    a = __cl_tmp0;\n    b = __cl_tmp0;"
            )
        } else {
            format!("    __cl_tmp0 = ({ty})(({unsigned})a - ({unsigned})1);\n    a = __cl_tmp0;\n    b = __cl_tmp0;")
        };
        assert_contains(tag, pre, &prefix);
        assert_absent(tag, post, "++");
        assert_absent(tag, pre, "--");
    }
}

/// Guarded and `?:` updates, a loop-condition update, a `do`/`while` test,
/// and a `for` step update.
const CONTEXTS_SOURCE: &str = r#"module spec.eotimpl.contexts;

func guarded(c: bool): i32 {
    let i: i32 = 0;
    let r: bool = c && i++ > 0;
    return r ? i : 0;
}

func arm(c: bool): i32 {
    let h: i32 = 1;
    let v: i32 = c ? h++ : 0;
    return v + h;
}

func loopTest(): i32 {
    let n: i32 = 0;
    let m: i32 = 0;
    while (n++ < 3) {
        m = m + 1;
    }
    return m;
}

func doTest(): i32 {
    let j: i32 = 3;
    let m: i32 = 0;
    do {
        m = m + 1;
    } while (j-- > 0);
    return m;
}

func stepTest(): i32 {
    let j: i32 = 0;
    for (let s: i32 = 0; s < 3; j = s++) {
    }
    return j;
}

func main(): i32 {
    return guarded(true) + arm(true) + loopTest() + doTest() + stepTest() - 12;
}
"#;

#[test]
fn should_lower_conditionally_evaluated_updates_into_branch_blocks() {
    let tag = "guarded";
    let emitted = without_line_directives(&emit(tag, "host", CONTEXTS_SOURCE));
    let guarded = function_body(tag, &emitted, "_guarded(bool c)\n{");
    assert_contains(
        tag,
        guarded,
        "    if (__cl_tmp1) {\n    __cl_tmp0 = i;\n    i = (i32)((u32)__cl_tmp0 + (u32)1);\n    __cl_tmp2 = (__cl_tmp0 > 0);\n    } else {\n    __cl_tmp2 = 0;\n    }",
    );
    let arm = function_body(tag, &emitted, "_arm(bool c)\n{");
    assert_contains(
        tag,
        arm,
        "    if (__cl_tmp1) {\n    __cl_tmp0 = h;\n    h = (i32)((u32)__cl_tmp0 + (u32)1);\n    __cl_tmp2 = __cl_tmp0;\n    } else {\n    __cl_tmp2 = 0;\n    }",
    );
}

#[test]
fn should_fill_a_loop_condition_update_before_every_test_when_the_condition_updates() {
    let tag = "loopfill";
    let emitted = without_line_directives(&emit(tag, "host", CONTEXTS_SOURCE));
    let looped = function_body(tag, &emitted, "_loopTest(void)\n{");
    assert_contains(
        tag,
        looped,
        "    while (1) {\n    __cl_tmp0 = n;\n    n = (i32)((u32)__cl_tmp0 + (u32)1);\n    __cl_tmp1 = (__cl_tmp0 < 3);\n    if (!(__cl_tmp1)) break;",
    );
    let done = function_body(tag, &emitted, "_doTest(void)\n{");
    assert_contains(tag, done, "__cl_tmp0 = j;\n");
    assert_contains(tag, done, "j = (i32)((u32)__cl_tmp0 - (u32)1);\n");
    assert_absent(tag, done, "--");
}

#[test]
fn should_keep_the_comma_form_in_the_header_when_a_for_step_reads_an_update() {
    let tag = "forstep";
    let emitted = emit(tag, "host", CONTEXTS_SOURCE);
    let step = function_body(tag, &emitted, "_stepTest(void)\n{");
    assert_contains(
        tag,
        step,
        "; __cl_tmp0 = s, s = (i32)((u32)__cl_tmp0 + (u32)1), j = __cl_tmp0) {",
    );
}

/// Updates through a dereferenced call result, as a value and as a statement,
/// and a float update.
const PLACES_SOURCE: &str = r#"module spec.eotimpl.places;

let calls: i32 = 0;

func pick(r: raw i32): raw i32 {
    calls = calls + 1;
    return r;
}

func valueDeref(q: raw i32): i32 {
    let z: i32 = unsafe (*pick(q))++;
    return z;
}

func statementDeref(q: raw i32): void {
    unsafe { (*pick(q))++; }
    unsafe { (*q)--; }
}

func floatUpdate(): f32 {
    let f: f32 = 1.5;
    let g: f32 = f++;
    return g + f;
}

func main(): i32 {
    let cell: i32 = 0;
    let q: raw i32 = unsafe &cell;
    statementDeref(q);
    return valueDeref(q) + i32(floatUpdate()) - 3;
}
"#;

#[test]
fn should_pin_the_pointer_once_when_an_update_goes_through_a_dereferenced_call() {
    let tag = "derefplaces";
    let emitted = without_line_directives(&emit(tag, "host", PLACES_SOURCE));
    let value = function_body(tag, &emitted, "_valueDeref(i32 *q)\n{");
    assert_eq!(value.matches("_pick(q)").count(), 1, "{tag}: one pointer call:\n{value}");
    assert_contains(
        tag,
        value,
        "    __cl_tmp0 = cl_spec_eotimpl_places_pick(q);\n    __cl_tmp1 = *(__cl_tmp0);\n    *(__cl_tmp0) = (i32)((u32)__cl_tmp1 + (u32)1);\n    z = __cl_tmp1;",
    );
    let statement = function_body(tag, &emitted, "_statementDeref(i32 *q)\n{");
    assert_eq!(statement.matches("_pick(q)").count(), 1, "{tag}: one pointer call:\n{statement}");
    assert_contains(
        tag,
        statement,
        "    __cl_tmp0 = cl_spec_eotimpl_places_pick(q);\n    *(&(*(__cl_tmp0))) = (i32)((u32)*(__cl_tmp0) + (u32)1);",
    );
    assert_contains(tag, statement, "*(&(*(q))) = (i32)((u32)*(q) - (u32)1);");
}

#[test]
fn should_lower_a_float_update_to_explicit_statements() {
    let tag = "floatupdate";
    let emitted = without_line_directives(&emit(tag, "host", PLACES_SOURCE));
    let body = function_body(tag, &emitted, "_floatUpdate(void)\n{");
    assert_contains(
        tag,
        body,
        "    __cl_tmp0 = f;\n    f = (__cl_tmp0 + 1);\n    g = __cl_tmp0;",
    );
    assert_absent(tag, body, "(f)++");
}

/// A value-position update of two volatile overlay fields.
const VOLATILE_SOURCE: &str = r#"module spec.eotimpl.overlay;

struct Regs {
    count: volatile u16;
    wide: volatile i32;
}

func bump(): u16 {
    let regs: raw Regs = raw Regs(0x00DFF000);
    let old: u16 = unsafe regs.count++;
    let fresh: i32 = unsafe --regs.wide;
    return old + u16(fresh);
}

func main(): i32 {
    return 0;
}
"#;

#[test]
fn should_read_and_write_a_volatile_field_once_when_its_update_is_read() {
    let tag = "volatileupdate";
    let emitted = without_line_directives(&emit(tag, "hosted-amiga", VOLATILE_SOURCE));
    let body = function_body(tag, &emitted, "_bump(void)\n{");
    assert_eq!(body.matches("regs->count").count(), 2, "{tag}: one read and one write:\n{body}");
    assert_eq!(body.matches("regs->wide").count(), 2, "{tag}: one read and one write:\n{body}");
    assert_contains(
        tag,
        body,
        "    __cl_tmp0 = regs->count;\n    regs->count = (u16)((unsigned int)__cl_tmp0 + (unsigned int)1);",
    );
    assert_contains(
        tag,
        body,
        "    __cl_tmp1 = (i32)((u32)regs->wide - (u32)1);\n    regs->wide = __cl_tmp1;",
    );
}

/// Each program is compiled twice from one source path, because the path
/// appears in the emitted `#line` directives.
#[test]
fn should_emit_the_update_programs_byte_identically_when_compiled_twice() {
    for (tag, source) in [
        ("widths-twice", widths_program()),
        ("contexts-twice", CONTEXTS_SOURCE.to_owned()),
        ("places-twice", PLACES_SOURCE.to_owned()),
    ] {
        let scratch = ScratchDir::new(tag);
        let path = scratch.path().join("main.clo");
        std::fs::write(&path, &source).unwrap_or_else(|err| panic!("{tag}: cannot write the program: {err}"));
        let first = try_emit_file(&scratch, "host", &path).unwrap_or_else(|| panic!("{tag}: rejected"));
        let second = try_emit_file(&scratch, "host", &path).unwrap_or_else(|| panic!("{tag}: rejected"));
        assert!(first == second, "{tag}: the two emissions differ");
    }
}

/// Every `.clo` file under `dir`, recursively, in a stable order.
fn clo_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("cannot list {}: {err}", dir.display()))
        .map(|entry| entry.expect("read a directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            clo_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "clo") {
            found.push(path);
        }
    }
}

/// A regression guard over the corpus and the example programs: their
/// emitted C contains no raw C increment or decrement, which the backend
/// spells `++(x)`, `(x)++`, `--(x)`, or `(x)--` and keeps only for a float
/// update. The programs hold no value-position integer update today, so this
/// guard passes before and after the change; the other tests here pin the
/// update forms themselves. Each program is compiled for the first profile
/// that accepts it; multi-file programs and the compile-fail sample are
/// skipped when no profile accepts them alone.
#[test]
fn should_emit_no_raw_integer_update_when_compiling_the_corpus_and_examples() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    clo_files(&root.join("spec/tests/corpus"), &mut files);
    clo_files(&root.join("examples"), &mut files);
    let scratch = ScratchDir::new("corpus-updates");
    let mut emitted_count = 0;
    let mut offenders = Vec::new();
    for file in &files {
        let emitted = ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"]
            .iter()
            .find_map(|profile| try_emit_file(&scratch, profile, file));
        let Some(emitted) = emitted else {
            continue;
        };
        emitted_count += 1;
        for line in emitted.lines() {
            if ["++(", ")++", "--(", ")--"].iter().any(|raw| line.contains(raw)) {
                offenders.push(format!("{}: {}", file.display(), line.trim()));
            }
        }
    }
    assert!(
        emitted_count >= 60,
        "only {emitted_count} of {} programs compiled; the sweep is too small to mean anything",
        files.len()
    );
    assert!(
        offenders.is_empty(),
        "raw C updates in the emitted corpus and examples:\n{}",
        offenders.join("\n")
    );
}

/// A statement update through a dereferenced element whose index calls a
/// function, a generic body returning an update, and a loop condition whose
/// arguments settle without any update.
const FIXES_SOURCE: &str = r#"module spec.eotimpl.fixes;

struct Box { xs: i32[4]; }

let calls: i32 = 0;
let g: i32 = 0;
let log: i32 = 0;

func next(): i32 {
    calls = calls + 1;
    return calls - 1;
}

func note(d: i32): void {
    log = log * 10 + d;
}

func arr(): i32[4] {
    note(1);
    return [g, g, g, g];
}

func bump(): i32 {
    note(2);
    return 1;
}

func arr3(): i32[3] {
    note(3);
    g = g + 100;
    return [1, 2, 3];
}

func f3(a: i32, b: i32[3], c: i32): i32 {
    return a + b[0] + c;
}

func post<T>(x: T): T {
    let y: T = x;
    return y++;
}

func dec<T>(x: T): T {
    let y: T = x;
    return --y;
}

func elementUpdate(p: raw Box): void {
    unsafe { (*p).xs[next()]++; }
}

func loopOrder(): i32 {
    let c: i32 = 0;
    while (f3(arr()[bump() % 4], arr3(), c) < 1000 && c < 1) {
        c = c + 1;
    }
    return log;
}

func main(): i32 {
    let b: Box = Box { xs: [0, 0, 0, 0] };
    elementUpdate(unsafe &b);
    let n: i32 = post<i32>(1) + dec<i32>(1) + i32(dec<u8>(1)) + i32(post<f64>(1.5));
    return n + loopOrder() - 123124;
}
"#;

#[test]
fn should_pin_the_index_once_when_an_update_statement_goes_through_a_dereferenced_element() {
    let tag = "derefindex";
    let emitted = emit(tag, "host", FIXES_SOURCE);
    let body = function_body(tag, &emitted, "_elementUpdate(ClBox *p)\n{");
    assert_eq!(body.matches("_next()").count(), 1, "{tag}: the index runs once:\n{body}");
    assert_contains(tag, body, "__cl_tmp0 = cl_spec_eotimpl_fixes_next();");
    assert_contains(
        tag,
        body,
        "*(&((*(p)).xs[__cl_tmp0])) = (i32)((u32)(*(p)).xs[__cl_tmp0] + (u32)1);",
    );
}

#[test]
fn should_wrap_at_the_instance_width_when_a_generic_body_reads_an_update() {
    let tag = "genericupdate";
    let emitted = without_line_directives(&emit(tag, "host", FIXES_SOURCE));
    let post = function_body(tag, &emitted, "cl_post__i32(i32 x)\n{");
    assert_contains(tag, post, "    __cl_tmp0 = y;\n    y = (i32)((u32)__cl_tmp0 + (u32)1);");
    let dec = function_body(tag, &emitted, "cl_dec__i32(i32 x)\n{");
    assert_contains(tag, dec, "    __cl_tmp0 = (i32)((u32)y - (u32)1);\n    y = __cl_tmp0;");
    let narrow = function_body(tag, &emitted, "cl_dec__u8(u8 x)\n{");
    assert_contains(
        tag,
        narrow,
        "    __cl_tmp0 = (u8)((unsigned int)y - (unsigned int)1);\n    y = __cl_tmp0;",
    );
    let float = function_body(tag, &emitted, "cl_post__f64(double x)\n{");
    assert_contains(tag, float, "    __cl_tmp0 = y;\n    y = (__cl_tmp0 + 1);");
}

/// A loop condition without any update keeps its argument order: the
/// fixed-array call base and its index settle before the later by-value
/// fixed-array argument, exactly as the same call does outside a loop.
#[test]
fn should_keep_argument_order_when_a_loop_condition_settles_without_an_update() {
    let tag = "loopsettle";
    let emitted = emit(tag, "host", FIXES_SOURCE);
    let body = function_body(tag, &emitted, "_loopOrder(void)\n{");
    let position = |needle: &str| {
        body.find(needle)
            .unwrap_or_else(|| panic!("{tag}: {needle:?} is missing:\n{body}"))
    };
    let base = position("cl_spec_eotimpl_fixes_arr(");
    let index = position("cl_spec_eotimpl_fixes_bump()");
    let later = position("cl_spec_eotimpl_fixes_arr3(");
    assert!(
        base < index && index < later,
        "{tag}: expected arr, then bump, then arr3:\n{body}"
    );
}

/// Operands of every ordered construct, one function each: calls (effects,
/// a stable local, a global read, a member read, a cast, a nested call, a
/// trapping index, reads only), a binary operator, a struct literal, a dot
/// receiver, a callee value, a volatile read, `assert`, a settled divisor, a
/// guarded read before an update, and two owned assignments.
const ORDER_SOURCE: &str = r#"module spec.eotimpl.order;

import { String, stringOf } from std.text;

struct S { a: i32; b: i32; }
struct Box<T> { value: T; }

let counter: i32 = 0;
volatile let vol: i32 = 0;

func next(): i32 {
    counter = counter + 1;
    return counter;
}

func pair(a: i32, b: i32): i32 {
    return a * 10 + b;
}

func one(a: i32): i32 {
    return a;
}

func plus(a: i32, b: i32): i32 {
    return a + b;
}

func pick(n: i32): func(i32): i32 {
    return one;
}

func effects(): i32 {
    return pair(next(), next());
}

func stableLocal(x: i32): i32 {
    return pair(x, next());
}

func globalRead(): i32 {
    return pair(counter + 0, next());
}

func memberRead(s: S): i32 {
    return pair(s.a, next());
}

func castIsNotCall(n: i32): i32 {
    return pair(i32(n), n);
}

func callIsEffect(n: i32): i32 {
    return pair(one(n), next());
}

func indexTrap(xs: i32[4], i: i32): i32 {
    return pair(xs[i], next());
}

func readsOnly(x: i32, y: i32): i32 {
    return pair(x + y, x * y);
}

func binaryRead(): i32 {
    return counter + next();
}

func literalFields(): S {
    return S { a: next(), b: next() };
}

func receiverFirst(): i32 {
    return next().plus(next());
}

func calleeFirst(): i32 {
    return pick(1)(next());
}

func volatileRead(): i32 {
    return unsafe pair(vol + 0, next());
}

func assertOrder(): void {
    assert(counter == 0, $"m {next()}");
}

func settleDivisor(d: i32): i32 {
    return pair(10 / one(d), next());
}

func guardedRead(c: bool): bool {
    let i: i32 = 1;
    return c && i + i++ == 2;
}

func boxMove(): i32 {
    let b: Box<String> = Box<String> { value: stringOf("x") };
    b = Box<String> { value: b.value };
    return 0;
}

func viewAssign(): i32 {
    let s: String = stringOf("abc");
    let v: str = s;
    s = stringOf(v);
    s = stringOf("plain");
    return 0;
}

func main(): i32 {
    return 0;
}
"#;

/// The body of `spec.eotimpl.order`'s function `name`, without `#line` lines.
fn order_body(emitted: &str, name: &str) -> String {
    let start = emitted
        .find(&format!("cl_spec_eotimpl_order_{name}("))
        .and_then(|first| emitted[first + 1..].find(&format!("cl_spec_eotimpl_order_{name}(")).map(|second| first + 1 + second))
        .unwrap_or_else(|| panic!("order: no definition of {name}:\n{emitted}"));
    let text = &emitted[start..];
    let open = text.find("\n{").expect("a function body") + 2;
    let end = text[open..].find("\n}").expect("a closing brace") + open;
    text[open..end].to_owned()
}

#[test]
fn should_pin_only_the_call_arguments_a_later_effect_could_reorder() {
    let tag = "orderargs";
    let emitted = without_line_directives(&emit(tag, "host", ORDER_SOURCE));
    let effects = order_body(&emitted, "effects");
    assert_contains(tag, &effects, "    __cl_tmp0 = cl_spec_eotimpl_order_next();\n    __cl_tmp1 = cl_spec_eotimpl_order_next();\n    __cl_tmp2 = cl_spec_eotimpl_order_pair(__cl_tmp0, __cl_tmp1);\n    return __cl_tmp2;");
    // A scalar parameter nothing else writes is stable: its own copy is skipped,
    // while the later call still settles into its own temporary.
    let stable = order_body(&emitted, "stableLocal");
    assert_contains(tag, &stable, "    __cl_tmp0 = cl_spec_eotimpl_order_next();\n    __cl_tmp1 = cl_spec_eotimpl_order_pair(x, __cl_tmp0);\n    return __cl_tmp1;");
    assert_absent(tag, &stable, "= x;");
    let global = order_body(&emitted, "globalRead");
    assert_contains(tag, &global, "    __cl_tmp0 = (i32)((u32)cl_spec_eotimpl_order_counter + (u32)0);\n    __cl_tmp1 = cl_spec_eotimpl_order_next();\n    __cl_tmp2 = cl_spec_eotimpl_order_pair(__cl_tmp0, __cl_tmp1);\n    return __cl_tmp2;");
    // A member read of an aggregate is never stable.
    let member = order_body(&emitted, "memberRead");
    assert_contains(tag, &member, "    __cl_tmp0 = s.a;\n    __cl_tmp1 = cl_spec_eotimpl_order_next();\n    __cl_tmp2 = cl_spec_eotimpl_order_pair(__cl_tmp0, __cl_tmp1);\n    return __cl_tmp2;");
    // A call that names a type is a conversion, not an effect.
    let cast = order_body(&emitted, "castIsNotCall");
    assert_contains(
        tag,
        &cast,
        "    __cl_tmp0 = cl_spec_eotimpl_order_pair((i32)(n), n);",
    );
    assert_absent(tag, &cast, "__cl_tmp1");
    let nested = order_body(&emitted, "callIsEffect");
    assert_contains(tag, &nested, "    __cl_tmp0 = cl_spec_eotimpl_order_one(n);\n    __cl_tmp1 = cl_spec_eotimpl_order_next();\n    __cl_tmp2 = cl_spec_eotimpl_order_pair(__cl_tmp0, __cl_tmp1);\n    return __cl_tmp2;");
    // A trapping index is checked and read before the later call.
    let index = order_body(&emitted, "indexTrap");
    let check = index.find("cl_trap(\"E11211\"").expect("the bounds check");
    let read = index.find("= xs[__cl_tmp0];").expect("the element read");
    let call = index.find("cl_spec_eotimpl_order_next()").expect("the later call");
    assert!(check < read && read < call, "{tag}: check, read, then call:\n{index}");
    let reads = order_body(&emitted, "readsOnly");
    assert_contains(
        tag,
        &reads,
        "    __cl_tmp0 = cl_spec_eotimpl_order_pair((i32)((u32)x + (u32)y), (i32)((u32)x * (u32)y));",
    );
    assert_absent(tag, &reads, "__cl_tmp1");
}

#[test]
fn should_evaluate_each_construct_left_to_right_when_a_later_operand_has_an_effect() {
    let tag = "orderconstructs";
    let emitted = without_line_directives(&emit(tag, "host", ORDER_SOURCE));
    let binary = order_body(&emitted, "binaryRead");
    assert_contains(tag, &binary, "    __cl_tmp0 = cl_spec_eotimpl_order_counter;\n    __cl_tmp1 = cl_spec_eotimpl_order_next();\n    return (i32)((u32)__cl_tmp0 + (u32)__cl_tmp1);");
    // A C compound literal leaves its initializers' order unspecified.
    let literal = order_body(&emitted, "literalFields");
    assert_contains(tag, &literal, "    __cl_tmp0 = cl_spec_eotimpl_order_next();\n    __cl_tmp1 = cl_spec_eotimpl_order_next();\n    return (ClS){ __cl_tmp0, __cl_tmp1 };");
    let receiver = order_body(&emitted, "receiverFirst");
    assert_contains(tag, &receiver, "    __cl_tmp0 = cl_spec_eotimpl_order_next();\n    __cl_tmp1 = cl_spec_eotimpl_order_next();\n    __cl_tmp2 = cl_spec_eotimpl_order_plus(__cl_tmp0, __cl_tmp1);\n    return __cl_tmp2;");
    // The callee value is evaluated before the arguments.
    let callee = order_body(&emitted, "calleeFirst");
    assert_contains(tag, &callee, "    __cl_tmp0 = cl_spec_eotimpl_order_pick(1);\n    __cl_tmp1 = cl_spec_eotimpl_order_next();\n    __cl_tmp2 = (__cl_tmp0)(__cl_tmp1);\n    return __cl_tmp2;");
    // A volatile global read is an access of its own, done in order.
    let volatile = order_body(&emitted, "volatileRead");
    assert_contains(tag, &volatile, "__cl_tmp0 = (i32)((u32)cl_spec_eotimpl_order_vol + (u32)0);");
    // A pinned divisor is filled and checked at its own position.
    let divisor = order_body(&emitted, "settleDivisor");
    let fill = divisor.find("__cl_tmp0 = cl_spec_eotimpl_order_one(d);").expect("the divisor fill");
    let guard = divisor.find("cl_trap(\"E11210\"").expect("the division check");
    let later = divisor.find("cl_spec_eotimpl_order_next()").expect("the later call");
    assert!(fill < guard && guard < later, "{tag}: fill, check, then the later call:\n{divisor}");
}

#[test]
fn should_test_the_condition_after_evaluating_the_message_when_lowering_assert() {
    let tag = "orderassert";
    let emitted = without_line_directives(&emit(tag, "host", ORDER_SOURCE));
    let body = order_body(&emitted, "assertOrder");
    let condition = body.find("__cl_tmp0 = (cl_spec_eotimpl_order_counter == 0);").expect("the pinned condition");
    let message = body.find("cl_spec_eotimpl_order_next();").expect("the message's call");
    let test = body
        .find("if (!(__cl_tmp0)) {\n    cl_assert_fail();\n    }")
        .expect("the assertion test");
    assert!(condition < message && message < test, "{tag}: condition, message, then test:\n{body}");
    // The message's owned text is released on the passing path too.
    assert!(body.matches("if (__cl_tmp2) { FreeString(__cl_tmp2); }").count() >= 2, "{tag}:\n{body}");
}

#[test]
fn should_fill_a_direct_read_first_when_a_guarded_operand_updates_it() {
    let tag = "orderguarded";
    let emitted = without_line_directives(&emit(tag, "host", ORDER_SOURCE));
    let body = order_body(&emitted, "guardedRead");
    assert_contains(
        tag,
        &body,
        "    if (__cl_tmp3) {\n    __cl_tmp0 = i;\n    __cl_tmp1 = i;\n    i = (i32)((u32)__cl_tmp1 + (u32)1);\n    __cl_tmp2 = (i32)((u32)__cl_tmp0 + (u32)__cl_tmp1);\n    __cl_tmp4 = (__cl_tmp2 == 2);\n    } else {\n    __cl_tmp4 = 0;\n    }",
    );
}

#[test]
fn should_release_the_old_value_after_a_right_side_that_reaches_it() {
    let tag = "orderassign";
    let emitted = without_line_directives(&emit(tag, "host", ORDER_SOURCE));
    let body = order_body(&emitted, "viewAssign");
    // The right side reads a view of the old value, so it runs first.
    assert_contains(
        tag,
        &body,
        "        ClString __cl_new_1 = cl_std_text_stringOf(v);\n    if (s) { FreeString(s); }\n    s = NULL;\n        s = __cl_new_1;",
    );
    // A right side that reads no storage keeps the release-first store.
    assert_contains(tag, &body, "    if (s) { FreeString(s); }\n    s = NULL;\n    s = cl_std_text_stringOf(cl_str(\"plain\"));");
    // Moving a field out of the target needs no save copy.
    let moved = order_body(&emitted, "boxMove");
    assert_absent(tag, &moved, "__cl_save");
}

/// The benchmark loops that the order rule must leave alone: the sieve keeps
/// its loop-body index pin plus the condition index read stored as a pure
/// temporary, and the local table gains none.
#[test]
fn should_add_no_pin_to_the_benchmark_hot_loops() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let sieve = std::fs::read_to_string(root.join("benchmarks/sieve/program.clo")).expect("read the sieve");
    let emitted = without_line_directives(&emit("sieve", "host", &sieve));
    let body = function_body("sieve", &emitted, "cl_bench_Sieve_sieveOnce(void)\n{");
    let stores: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("__cl_tmp") && line.contains(" = ") && !line.ends_with(" = 0;"))
        .collect();
    assert_eq!(
        stores,
        vec![
            "__cl_tmp0 = flags[i];",
            "__cl_tmp1 = j;",
            "__cl_tmp2 = flags[k];",
        ],
        "sieve: the condition index read and the existing loop-body pin:\n{body}"
    );
    let table = std::fs::read_to_string(root.join("benchmarks/local-table/program.clo")).expect("read the table");
    let emitted = without_line_directives(&emit("localtable", "host", &table));
    let total = function_body("localtable", &emitted, "cl_bench_LocalTable_tableTotal(void)\n{");
    let main = function_body("localtable", &emitted, "cl_bench_LocalTable_main(void)\n{");
    assert_absent("localtable", total, "__cl_tmp");
    assert_absent("localtable", main, "__cl_tmp");
}

#[test]
fn should_emit_the_order_program_byte_identically_when_compiled_twice() {
    let scratch = ScratchDir::new("order-twice");
    let path = scratch.path().join("main.clo");
    std::fs::write(&path, ORDER_SOURCE).expect("write the program");
    let first = try_emit_file(&scratch, "host", &path).expect("accepted");
    let second = try_emit_file(&scratch, "host", &path).expect("accepted");
    assert!(first == second, "order: the two emissions differ");
}

/// Fixed-array literals whose elements emit statements of their own while
/// they are lowered: struct-literal elements with two effectful fields, call
/// elements with two effectful arguments, and nested rows of plain calls.
const LITERAL_LEAVES_SOURCE: &str = r#"module spec.eotimpl.leaves;

struct P { a: i32; b: i32; }

let counter: i32 = 0;

func s(n: i32): i32 {
    counter = counter * 10 + n;
    return n;
}

func f(a: i32, b: i32): i32 {
    return a * 10 + b;
}

func structs(): i32 {
    let xs: P[2] = [P { a: s(1), b: s(2) }, P { a: s(3), b: s(4) }];
    return xs[0].a + xs[1].b;
}

func calls(): i32 {
    let ys: i32[2] = [f(s(1), s(2)), f(s(3), s(4))];
    return ys[0] + ys[1];
}

func rows(): i32 {
    let g: i32[2][2] = [[s(1), s(2)], [s(3), s(4)]];
    return g[0][0] + g[1][1];
}

func main(): i32 {
    return structs() + calls() + rows();
}
"#;

/// The positions of the calls `s(1)` … `s(4)` in a function body, in order.
fn call_positions(body: &str) -> Vec<usize> {
    (1..=4)
        .map(|n| {
            body.find(&format!("cl_spec_eotimpl_leaves_s({n})"))
                .unwrap_or_else(|| panic!("leaves: s({n}) is missing:\n{body}"))
        })
        .collect()
}

#[test]
fn should_evaluate_fixed_array_literal_leaves_in_order_when_an_element_emits_statements() {
    let tag = "leaves";
    let emitted = without_line_directives(&emit(tag, "host", LITERAL_LEAVES_SOURCE));
    for name in ["structs", "calls", "rows"] {
        let body = function_body(tag, &emitted, &format!("cl_spec_eotimpl_leaves_{name}(void)\n{{"));
        let positions = call_positions(body);
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "{tag}: {name} must evaluate s(1) to s(4) in source order:\n{body}"
        );
    }
    // Every call leaf settles into a scalar temporary, and the literals are
    // stored after the last of them.
    let structs = function_body(tag, &emitted, "cl_spec_eotimpl_leaves_structs(void)\n{");
    assert_contains(tag, structs, "__cl_tmp0 = cl_spec_eotimpl_leaves_s(1);");
    assert_contains(tag, structs, "__cl_tmp1 = cl_spec_eotimpl_leaves_s(2);");
    assert_contains(tag, structs, "    __cl_tmp3 = cl_spec_eotimpl_leaves_s(4);\n    xs[0] = (ClP){ __cl_tmp0, __cl_tmp1 };\n    xs[1] = (ClP){ __cl_tmp2, __cl_tmp3 };");
    // Every scalar call element of the call array settles in source order
    // before the element stores.
    let calls = function_body(tag, &emitted, "cl_spec_eotimpl_leaves_calls(void)\n{");
    assert_contains(
        tag,
        calls,
        "    __cl_tmp0 = cl_spec_eotimpl_leaves_s(1);\n    __cl_tmp1 = cl_spec_eotimpl_leaves_s(2);\n    __cl_tmp2 = cl_spec_eotimpl_leaves_f(__cl_tmp0, __cl_tmp1);",
    );
    assert_contains(
        tag,
        calls,
        "    ys[0] = __cl_tmp2;\n    ys[1] = __cl_tmp5;",
    );
    // Each scalar call row element settles before the row element stores, and
    // the two returned element reads settle into scalar temporaries.
    let rows = function_body(tag, &emitted, "cl_spec_eotimpl_leaves_rows(void)\n{");
    assert_contains(
        tag,
        rows,
        "    __cl_tmp0 = cl_spec_eotimpl_leaves_s(1);\n    __cl_tmp1 = cl_spec_eotimpl_leaves_s(2);\n    __cl_tmp2 = cl_spec_eotimpl_leaves_s(3);\n    __cl_tmp3 = cl_spec_eotimpl_leaves_s(4);\n    g[0][0] = __cl_tmp0;\n    g[0][1] = __cl_tmp1;\n    g[1][0] = __cl_tmp2;\n    g[1][1] = __cl_tmp3;",
    );
    assert_contains(tag, rows, "__cl_tmp4 = g[0][0];");
    assert_contains(tag, rows, "__cl_tmp5 = g[1][1];");
    assert_absent(tag, rows, "__cl_tmp6");
}

/// A compound element assignment whose right side could change the element,
/// volatile overlay reads through a local pointer and through a `const raw`
/// register base written as paths, and a plain element store.
const REVIEW_SOURCE: &str = r#"module spec.eotimpl.review;

struct Regs { a: volatile u16; b: volatile u16; }

let garr: i32[2] = [10, 10];
let gi: i32 = 0;

func setArr(): i32 {
    garr[0] = 100;
    return 1;
}

func two(a: u16, b: u16): i32 {
    return i32(a) + i32(b);
}

func compound(): i32 {
    garr[gi] += setArr();
    return garr[0];
}

func overlay(): i32 {
    let regs: raw Regs = raw Regs(0x00DFF000);
    let z: i32 = 0;
    unsafe {
        z = two(regs.a, regs.b);
    }
    return z;
}

const CUSTOM: raw Regs = raw Regs(0x00DFF000);

func poke(): u16 {
    unsafe {
        CUSTOM.a = 1;
    }
    return 0;
}

func constOverlay(): i32 {
    let z: i32 = 0;
    unsafe {
        z = two(CUSTOM.a, poke());
        z = two(CUSTOM.a, CUSTOM.b);
    }
    return z;
}

func plainStore(i: i32): i32 {
    let ys: i32[4] = [1, 2, 3, 4];
    ys[i] = 7;
    return ys[i];
}

func main(): i32 {
    return compound() + overlay() + constOverlay() + plainStore(1);
}
"#;

#[test]
fn should_read_the_old_element_first_when_a_compound_right_side_can_change_it() {
    let tag = "reviewcompound";
    let emitted = without_line_directives(&emit(tag, "host", REVIEW_SOURCE));
    let body = function_body(tag, &emitted, "cl_spec_eotimpl_review_compound(void)\n{");
    assert_contains(tag, body, "__cl_tmp1 = cl_spec_eotimpl_review_garr[__cl_tmp0];");
    assert_contains(tag, body, "__cl_tmp2 = cl_spec_eotimpl_review_setArr();");
    assert_contains(
        tag,
        body,
        "= (i32)((u32)__cl_tmp1 + (u32)__cl_tmp2);",
    );
}

#[test]
fn should_read_overlay_fields_in_order_when_the_path_starts_at_a_local_pointer() {
    let tag = "reviewoverlay";
    let emitted = without_line_directives(&emit(tag, "host", REVIEW_SOURCE));
    let body = function_body(tag, &emitted, "cl_spec_eotimpl_review_overlay(void)\n{");
    assert_contains(tag, body, "    __cl_tmp0 = regs->a;\n    z = cl_spec_eotimpl_review_two(__cl_tmp0, regs->b);");
}

#[test]
fn should_read_overlay_fields_in_order_when_the_path_starts_at_a_const_register_base() {
    let tag = "reviewconstoverlay";
    let emitted = without_line_directives(&emit(tag, "host", REVIEW_SOURCE));
    let body = function_body(tag, &emitted, "cl_spec_eotimpl_review_constOverlay(void)\n{");
    assert_contains(
        tag,
        body,
        "    __cl_tmp0 = cl_spec_eotimpl_review_CUSTOM->a;\n    __cl_tmp1 = cl_spec_eotimpl_review_poke();\n    z = cl_spec_eotimpl_review_two(__cl_tmp0, __cl_tmp1);",
    );
    assert_contains(
        tag,
        body,
        "    __cl_tmp2 = cl_spec_eotimpl_review_CUSTOM->a;\n    z = cl_spec_eotimpl_review_two(__cl_tmp2, cl_spec_eotimpl_review_CUSTOM->b);",
    );
}

#[test]
fn should_check_a_plain_element_store_once_when_its_right_side_emits_no_statements() {
    let tag = "reviewplainstore";
    let emitted = without_line_directives(&emit(tag, "host", REVIEW_SOURCE));
    let body = function_body(tag, &emitted, "cl_spec_eotimpl_review_plainStore(i32 i)\n{");
    let store = body.find("= 7;").expect("the store");
    let checks = body[..store].matches("cl_trap(\"E11211\"").count();
    assert_eq!(checks, 1, "{tag}: one bounds check before the store:\n{body}");
}

// ---------------------------------------------------------------------------
// Statement-end release of compiler-generated owners
// ---------------------------------------------------------------------------

/// One function per release placement: a loop-body statement whose owner
/// drains, an element loop over a fresh iterable, `return` and `defer`-body
/// drains, statements that hand a view or a handle onward (a stored view, a
/// writable lend, a `take` in a condition, a struct holding a `cstring`), and
/// results whose types cannot hold a view (`i32[4]`, a struct of scalars).
const DRAIN_SOURCE: &str = r#"module spec.eotimpl.drain;

import { println } from std.io;
import { String, stringOf, bytes, toCString } from std.text;
import { Array, arrayNew } from std.mem;

struct H {
    c: cstring;
    n: usize;
}

struct P {
    a: i32;
    b: i32;
}

func mkS(n: i32): String {
    return stringOf("s");
}

func two(): String[2] {
    return [stringOf("a"), stringOf("b")];
}

func four(s: str): i32[4] {
    return [1, 2, 3, i32(len(s))];
}

func pt(s: str): P {
    return P { a: i32(len(s)), b: 0 };
}

func view(s: String): str {
    return s;
}

func add(borrow xs: Array<str>, v: str): void {
    xs.push(v);
}

func pushed(borrow xs: Array<str>, take v: str): bool {
    xs.push(v);
    return true;
}

func lent(): u8 {
    let xs: Array<str> = arrayNew<str>();
    add(borrow xs, view(stringOf("hello")));
    println("next");
    return xs.get(0)[0][0];
}

func taken(): u8 {
    let ys: Array<str> = arrayNew<str>();
    if (pushed(borrow ys, view(stringOf("hello")))) {
        println("body");
    }
    return ys.get(0)[0][0];
}

func early(n: i32): i32 {
    let k: i32 = n;
    if (k > 0) {
        return i32(len(mkS(k)));
    }
    return 0;
}

func deferred(): i32 {
    defer {
        println(mkS(7));
        println("after");
    }
    return 1;
}

func paths(n: i32): i32 {
    let i: i32 = 0;
    while (i < n) {
        println(mkS(i));
        if (i == 2) {
            break;
        }
        if (i == 1) {
            i = i + 2;
            continue;
        }
        if (i == 5) {
            return 1;
        }
        i = i + 1;
    }
    return 0;
}

func iterate(): i32 {
    let n: i32 = 0;
    for (borrow s in two()) {
        if (len(s) == 0) {
            continue;
        }
        if (n == 5) {
            break;
        }
        n = n + 1;
    }
    return n;
}

func stored(): u8 {
    let d: u8[] = bytes(stringOf("hello"));
    println("next");
    return d[0];
}

func mixed(): usize {
    let h: H = H { c: toCString(stringOf("alpha")), n: len(mkS(1)) };
    println("next");
    return h.n;
}

func scalars(): i32 {
    let xs: i32[4] = four(mkS(2));
    let p: P = pt(mkS(3));
    println("next");
    return xs[3] + p.a;
}

func main(): i32 {
    return paths(3) + iterate() + i32(stored()) + i32(mixed()) + scalars() + i32(lent()) + i32(taken()) + early(1) + deferred();
}
"#;

/// The emitted C of the drain program with its `#line` directives removed.
fn drain_emitted(tag: &str) -> String {
    without_line_directives(&emit(tag, "host", DRAIN_SOURCE))
}

#[test]
fn should_release_a_drained_owner_once_per_path_when_a_loop_body_statement_makes_it() {
    let tag = "drainpaths";
    let emitted = drain_emitted(tag);
    let body = function_body(tag, &emitted, "cl_spec_eotimpl_drain_paths(i32 n)\n{");
    // The owner is released right after its statement, so `break`,
    // `continue`, and `return` leave the loop with nothing left to release.
    assert_contains(
        tag,
        body,
        "cl_std_io_println(cl_string_view(__cl_owned0));\n    if (__cl_owned0) { FreeString(__cl_owned0); }\n    __cl_owned0 = NULL;\n    if ((i == 2)) {\n    break;",
    );
    assert_contains(tag, body, "    continue;\n    } else {");
    assert_contains(tag, body, "    return 1;\n    } else {");
    // The store's own release of the previous value and the statement-end
    // release are the only two; the drained owner has no exit rung.
    assert_eq!(body.matches("FreeString(__cl_owned0)").count(), 2, "{tag}: release count:\n{body}");
    assert_absent(tag, body, "__cl_c1:");
    // The loop's checking passes and the emitted pass name the same owner.
    assert_absent(tag, body, "__cl_owned1");
}

#[test]
fn should_release_the_element_loop_iterable_on_break_and_exit_but_not_on_continue() {
    let tag = "drainiterable";
    let emitted = drain_emitted(tag);
    let body = function_body(tag, &emitted, "cl_spec_eotimpl_drain_iterate(void)\n{");
    let release = "    if (__cl_tmp2[0]) { FreeString(__cl_tmp2[0]); }\n    __cl_tmp2[0] = NULL;\n    if (__cl_tmp2[1]) { FreeString(__cl_tmp2[1]); }\n    __cl_tmp2[1] = NULL;\n";
    assert_contains(tag, body, "len == 0)) {\n    continue;\n    } else {");
    assert_contains(tag, body, &format!("if ((n == 5)) {{\n{release}    break;"));
    assert_contains(tag, body, &format!("    continue;\n    }}\n{release}    __cl_ret = n;"));
    // The fill's release of the previous contents, `break`, and the normal
    // exit: three, and none on the `continue` edge.
    assert_eq!(body.matches("FreeString(__cl_tmp2[0])").count(), 3, "{tag}: release count:\n{body}");
}

#[test]
fn should_release_the_return_and_defer_statement_owners_before_the_next_step() {
    let tag = "drainreturn";
    let emitted = drain_emitted(tag);
    let early = function_body(tag, &emitted, "cl_spec_eotimpl_drain_early(i32 n)\n{");
    // The returned value is stored, then the statement's owner is released,
    // then the function returns.
    assert_contains(
        tag,
        early,
        "i32 __cl_return_1 = (i32)((cl_string_view(__cl_owned0)).len);\n    if (__cl_owned0) { FreeString(__cl_owned0); }\n    __cl_owned0 = NULL;\n        return __cl_return_1;",
    );
    let deferred = function_body(tag, &emitted, "cl_spec_eotimpl_drain_deferred(void)\n{");
    // Each statement of a `defer` body releases its own owners.
    assert_contains(
        tag,
        deferred,
        "cl_std_io_println(cl_string_view(__cl_owned0));\n    if (__cl_owned0) { FreeString(__cl_owned0); }\n    __cl_owned0 = NULL;\n    cl_std_io_println(cl_str(\"after\"));",
    );
}

#[test]
fn should_keep_the_owner_until_the_function_ends_when_a_statement_hands_a_view_onward() {
    let tag = "drainviews";
    let emitted = drain_emitted(tag);
    // A stored view, a writable lend of a place that can hold views, and a
    // `take` of a view in a condition keep the owner on the exit ladder.
    for (name, rung) in [("stored(void)", "__cl_c1:"), ("lent(void)", "__cl_c2:"), ("taken(void)", "__cl_c2:")] {
        let body = function_body(tag, &emitted, &format!("cl_spec_eotimpl_drain_{name}\n{{"));
        assert_contains(tag, body, &format!("{rung}\n    if (__cl_owned0) {{ FreeString(__cl_owned0); }}"));
        assert_eq!(body.matches("FreeString(__cl_owned0)").count(), 2, "{tag}: {name} release count:\n{body}");
    }
    // A statement that stores a `cstring` keeps every owner it made, the
    // unrelated `mkS(1)` result included, in reverse creation order.
    let mixed = function_body(tag, &emitted, "cl_spec_eotimpl_drain_mixed(void)\n{");
    assert_contains(
        tag,
        mixed,
        "__cl_c1:\n    if (__cl_owned1) { FreeString(__cl_owned1); }\n    __cl_owned1 = NULL;\n    if (__cl_owned0) { FreeString(__cl_owned0); }",
    );
}

#[test]
fn should_release_the_owner_after_the_statement_when_the_result_cannot_hold_a_view() {
    let tag = "drainscalars";
    let emitted = drain_emitted(tag);
    let body = function_body(tag, &emitted, "cl_spec_eotimpl_drain_scalars(void)\n{");
    assert_contains(
        tag,
        body,
        "cl_zero(&__cl_call_1);\n    }\n    if (__cl_owned0) { FreeString(__cl_owned0); }\n    __cl_owned0 = NULL;",
    );
    assert_contains(
        tag,
        body,
        "p = cl_spec_eotimpl_drain_pt(cl_string_view(__cl_owned1));\n    if (__cl_owned1) { FreeString(__cl_owned1); }\n    __cl_owned1 = NULL;\n    cl_std_io_println(cl_str(\"next\"));",
    );
    assert_absent(tag, body, "__cl_c1:");
}

/// A screen title made from a temporary: the statement stores the returned
/// handle, so the title's owner stays until the function ends.
const SCREEN_SOURCE: &str = r#"module spec.eotimpl.screen;

import { println } from std.io;
import { toCString, stringOf } from std.text;
import { Screen, openScreen } from std.amiga.intuition;

func main(): i32 {
    let s: Screen? = openScreen(320, 200, 2, toCString(stringOf("T")));
    println("opened");
    return 0;
}
"#;

#[test]
fn should_keep_the_title_owner_on_the_ladder_when_a_statement_stores_a_screen() {
    let tag = "drainscreen";
    let emitted = without_line_directives(&emit(tag, "hosted-amiga", SCREEN_SOURCE));
    let body = function_body(tag, &emitted, "cl_spec_eotimpl_screen_main(void)\n{");
    assert_contains(
        tag,
        body,
        "    __cl_tmp0 = cl_std_text_toCString(cl_string_view(__cl_owned0));",
    );
    assert_contains(
        tag,
        body,
        "s = cl_std_amiga_intuition_openScreen(320, 200, 2u, __cl_tmp0);\n    cl_std_io_println(cl_str(\"opened\"));",
    );
    // The screen is closed first; its title is released after it.
    let close = body.find("cl_close_screen(s);").unwrap_or_else(|| panic!("{tag}: no close:\n{body}"));
    let release = body.rfind("FreeString(__cl_owned0)").unwrap_or_else(|| panic!("{tag}: no release:\n{body}"));
    assert!(close < release, "{tag}: the title is released before the screen closes:\n{body}");
}

#[test]
fn should_emit_the_drain_programs_byte_identically_when_compiled_twice() {
    for (tag, profile, source) in [("drain-twice", "host", DRAIN_SOURCE), ("screen-twice", "hosted-amiga", SCREEN_SOURCE)] {
        let scratch = ScratchDir::new(tag);
        let path = scratch.path().join("main.clo");
        std::fs::write(&path, source).expect("write the program");
        let first = try_emit_file(&scratch, profile, &path).expect("accepted");
        let second = try_emit_file(&scratch, profile, &path).expect("accepted");
        assert!(first == second, "{tag}: the two emissions differ");
    }
}

/// An earlier owner in a loop body no longer shifts the owners the checking
/// passes declare, so a loop-carried view of a later statement's owner is
/// still seen and rejected once.
const DRIFT_SOURCE: &str = r#"module spec.eotimpl.drift;

import { println } from std.io;
import { String, stringOf } from std.text;

func name(): String {
    return stringOf("n");
}

func main(): i32 {
    let u: str = "x";
    let i: i32 = 0;
    while (i < 2) {
        println($"x{name()}");
        u = stringOf("m");
        i = i + 1;
    }
    println(u);
    return 0;
}
"#;

#[test]
fn should_report_one_e10030_when_an_earlier_owner_precedes_a_loop_carried_view() {
    let tag = "drift";
    let scratch = ScratchDir::new(tag);
    let path = scratch.path().join("main.clo");
    std::fs::write(&path, DRIFT_SOURCE).expect("write the program");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o"])
        .arg(scratch.path().join("out.c"))
        .arg(&path)
        .output()
        .expect("failed to spawn the compiler binary");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0), "{tag}: the program must be rejected");
    assert_eq!(stderr.matches("error E10030").count(), 1, "{tag}: one report expected:\n{stderr}");
    assert_absent(tag, &stderr, "__cl_");
}

/// A flat loop whose condition drains keeps the structured header's split:
/// the left operand is stored and tested, and the right side's conditional
/// receiver fills its temporary in a statement, never inside the callable
/// designator.
const FLAT_SPLIT_SOURCE: &str = r#"module spec.eotimpl.flatsplit;

import { String, stringOf } from std.text;

struct H {
    call: func(i32): i32;
    s: String;
}

func addTen(x: i32): i32 {
    return x + 10;
}

func mkH(): H {
    return H { call: addTen, s: stringOf("mk") };
}

func looped(c: bool, take a: H, k: i32): i32 {
    let n: i32 = 0;
    let i: i32 = 0;
    while (i < k && (c ? mkH() : a).call(5) > 0) {
        n = n + 1;
        i = i + 1;
    }
    return n;
}

func main(): i32 {
    let a: H = H { call: addTen, s: stringOf("aa") };
    return looped(true, a, 1) - 1;
}
"#;

#[test]
fn should_split_a_draining_flat_loop_condition_before_the_callable_designator() {
    let tag = "flatsplit";
    let emitted = without_line_directives(&emit(tag, "host", FLAT_SPLIT_SOURCE));
    let body = function_body(tag, &emitted, "cl_spec_eotimpl_flatsplit_looped(bool c, ClH a, i32 k)\n{");
    assert_contains(tag, body, "    __cl_tmp2 = (i < k);\n    if (__cl_tmp2) {\n    __cl_tmp3 = c;\n    if (__cl_tmp3) {");
    assert_contains(
        tag,
        body,
        "    if (__cl_tmp0.s) { FreeString(__cl_tmp0.s); }\n    __cl_tmp0.s = NULL;\n    __cl_tmp0 = cl_spec_eotimpl_flatsplit_mkH();\n    } else {\n    }\n    __cl_tmp4 = ((__cl_tmp3 ? __cl_tmp0.call : a.call))(5);\n    __cl_tmp1 = (__cl_tmp4 > 0);\n    } else {\n    __cl_tmp1 = 0;\n    }\n    __cl_tmp5 = __cl_tmp1;\n    if (__cl_tmp0.s) { FreeString(__cl_tmp0.s); }\n    __cl_tmp0.s = NULL;\n    if (!(__cl_tmp5)) break;",
    );
    assert_absent(tag, body, "(__cl_tmp0 = ");
}

// ---------------------------------------------------------------------------
// Module initializers
// ---------------------------------------------------------------------------

/// Module initializers in source order: calls whose arguments a later effect
/// could reorder, one under a conditional, a temporary `String` whose global
/// is a scalar, a view global that keeps its temporary for the program, a
/// `raw` global that keeps its temporary to the end of the init function,
/// and an update whose result is read. The `raw` global points at a module
/// byte, so the program keeps no pointer into a view or a `String`.
const INIT_SOURCE: &str = r#"module spec.eotimpl.init;

import { println } from std.io;
import { String, stringOf } from std.text;

let counter: i32 = 0;
let anchor: u8 = 0;

func next(): i32 {
    counter = counter + 1;
    return counter;
}

func three(a: i32, b: i32, c: i32): i32 {
    return a * 100 + b * 10 + c;
}

func size(s: String): i32 {
    return i32(len(s));
}

func view(s: String): str {
    return s;
}

func address(s: String): raw u8 {
    return unsafe &anchor;
}

let g: i32 = three(next(), next(), 0);
let h: i32 = three(counter + 0, next(), 0);
let flag: bool = true;
let q: i32 = flag ? three(next(), next(), 0) : 0;
let n: i32 = size(stringOf("abc"));
let v: str = view(stringOf("kept"));
let p: raw u8 = address(stringOf("held"));
let after: i32 = next();
let b: i32 = counter++;

func main(): i32 {
    println($"{g} {h} {q} {n} {v} {after} {b}");
    return 0;
}
"#;

/// The body of the program's init function, without `#line` directives.
fn init_body(tag: &str, source: &str, module: &str) -> String {
    let emitted = without_line_directives(&emit(tag, "host", source));
    function_body(tag, &emitted, &format!("static void cl_init_{module}(void)\n{{"))
        .to_owned()
}

/// The init local a statement binds `call` into.
fn bound_local(tag: &str, body: &str, call: &str) -> String {
    let store = body
        .lines()
        .find(|line| line.ends_with(&format!(" = {call};")))
        .unwrap_or_else(|| panic!("{tag}: nothing binds {call:?}:\n{body}"));
    let name = store
        .split(" = ")
        .next()
        .and_then(|declaration| declaration.split_whitespace().last())
        .unwrap_or_else(|| panic!("{tag}: no local in {store:?}"));
    name.to_owned()
}

#[test]
fn should_read_each_initializer_operand_at_its_position_when_a_later_operand_has_an_effect() {
    let tag = "initorder";
    let body = init_body(tag, INIT_SOURCE, "spec_eotimpl_init");
    // The first call runs before the second; a global read runs before the
    // call that changes it.
    assert_contains(
        tag,
        &body,
        "    __cl_tmp0 = cl_spec_eotimpl_init_next();\n    __cl_tmp1 = cl_spec_eotimpl_init_next();\n    cl_spec_eotimpl_init_g = cl_spec_eotimpl_init_three(__cl_tmp0, __cl_tmp1, 0);",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp2 = (i32)((u32)cl_spec_eotimpl_init_counter + (u32)0);\n    __cl_tmp3 = cl_spec_eotimpl_init_next();\n    cl_spec_eotimpl_init_h = cl_spec_eotimpl_init_three(__cl_tmp2, __cl_tmp3, 0);",
    );
    // Under a conditional the pin and call run only on the chosen arm's path,
    // in explicit branch blocks.
    assert_contains(
        tag,
        &body,
        "    __cl_tmp5 = cl_spec_eotimpl_init_flag;\n    if (__cl_tmp5) {\n    __cl_tmp4 = cl_spec_eotimpl_init_next();\n    __cl_tmp7 = cl_spec_eotimpl_init_next();\n    __cl_tmp6 = cl_spec_eotimpl_init_three(__cl_tmp4, __cl_tmp7, 0);\n    } else {\n    __cl_tmp6 = 0;\n    }\n    cl_spec_eotimpl_init_q = __cl_tmp6;",
    );
}

#[test]
fn should_release_a_scalar_initializer_temporary_right_after_its_store() {
    let tag = "initrelease";
    let body = init_body(tag, INIT_SOURCE, "spec_eotimpl_init");
    let owner = bound_local(tag, &body, "cl_std_text_stringOf(cl_str(\"abc\"))");
    // The owner is released after its own global is stored and before the
    // next initializer runs, and nowhere else.
    assert_contains(
        tag,
        &body,
        &format!(
            "    cl_spec_eotimpl_init_n = cl_spec_eotimpl_init_size({owner});\n    if ({owner}) {{ FreeString({owner}); }}\n    {owner} = NULL;"
        ),
    );
    assert_eq!(
        body.matches(&format!("FreeString({owner})")).count(),
        2,
        "{tag}: one pre-assignment clear and one post-store release:\n{body}"
    );
}

#[test]
fn should_keep_the_view_and_pointer_initializer_owners_as_before() {
    let tag = "initkept";
    let body = init_body(tag, INIT_SOURCE, "spec_eotimpl_init");
    // A view global retains its backing: the owned temporary is moved out
    // after the view store so its cleanup cannot free it.
    assert_contains(
        tag,
        &body,
        "    __cl_owned1 = cl_std_text_stringOf(cl_str(\"kept\"));\n    cl_spec_eotimpl_init_v = cl_spec_eotimpl_init_view(__cl_owned1);\n    __cl_owned1 = NULL;",
    );
    // A `raw` global's owner is released at the end of the init function,
    // after every later initializer.
    let owner = bound_local(tag, &body, "cl_std_text_stringOf(cl_str(\"held\"))");
    let release = format!("    if ({owner}) {{ FreeString({owner}); }}\n    {owner} = NULL;");
    let tail = format!("{release}\n    return;");
    assert!(
        body.ends_with(&tail),
        "{tag}: the pointer global's owner must be released last:\n{body}"
    );
    let buffer_store = body
        .find("cl_spec_eotimpl_init_b = ")
        .expect("the update store");
    let release_at = body
        .rfind(&release)
        .expect("the pointer owner's release");
    assert!(release_at > buffer_store, "{tag}: release follows the last initializer:\n{body}");
}

#[test]
fn should_store_an_initializer_update_through_the_unsigned_fill() {
    let tag = "initupdate";
    let body = init_body(tag, INIT_SOURCE, "spec_eotimpl_init");
    let update = body
        .find("cl_spec_eotimpl_init_b = ")
        .unwrap_or_else(|| panic!("{tag}: no store of b:\n{body}"));
    let temp = body[update..]
        .trim_start_matches("cl_spec_eotimpl_init_b = ")
        .split(';')
        .next()
        .unwrap_or_default()
        .to_owned();
    assert!(temp.starts_with("__cl_tmp"), "{tag}: b must read an init temp, not {temp:?}:\n{body}");
    assert_contains(tag, &body, &format!("    i32 {temp} = 0;"));
    assert_contains(
        tag,
        &body,
        &format!(
            "    {temp} = cl_spec_eotimpl_init_counter;\n    cl_spec_eotimpl_init_counter = (i32)((u32){temp} + (u32)1);\n    cl_spec_eotimpl_init_b = {temp};"
        ),
    );
    assert_absent(tag, &body, ")++");
}

/// Initializers the walk already emits in source order: a fixed-array
/// literal stored element by element, a struct literal stored field by field,
/// and a divisor stored at its own position.
const INIT_LITERALS_SOURCE: &str = r#"module spec.eotimpl.initliterals;

struct Q {
    xs: i32[2];
    k: i32;
}

let counter: i32 = 0;

func next(): i32 {
    counter = counter + 1;
    return counter;
}

let arr: i32[3] = [next(), next(), 3];
let lit: Q = Q { xs: [next(), 2], k: next() };
let d: i32 = 100 / next();

func main(): i32 {
    return arr[0] + lit.k + d - 25;
}
"#;

#[test]
fn should_add_no_pin_when_an_initializer_literal_is_stored_element_by_element() {
    let tag = "initliterals";
    let body = init_body(tag, INIT_LITERALS_SOURCE, "spec_eotimpl_initliterals");
    assert_contains(
        tag,
        &body,
        "    i32 __cl_tmp0 = 0;\n    if (sizeof(__cl_tmp0)) { }\n    i32 __cl_tmp1 = 0;\n    if (sizeof(__cl_tmp1)) { }\n    i32 __cl_tmp2 = 0;\n    if (sizeof(__cl_tmp2)) { }\n    i32 __cl_tmp3 = 0;\n    if (sizeof(__cl_tmp3)) { }\n    i32 __cl_tmp4 = 0;\n    if (sizeof(__cl_tmp4)) { }",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp0 = cl_spec_eotimpl_initliterals_next();\n    __cl_tmp1 = cl_spec_eotimpl_initliterals_next();\n    cl_spec_eotimpl_initliterals_arr[0] = __cl_tmp0;\n    cl_spec_eotimpl_initliterals_arr[1] = __cl_tmp1;\n    cl_spec_eotimpl_initliterals_arr[2] = 3;",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp2 = cl_spec_eotimpl_initliterals_next();\n    __cl_tmp3 = cl_spec_eotimpl_initliterals_next();\n    cl_spec_eotimpl_initliterals_lit.xs[0] = __cl_tmp2;\n    cl_spec_eotimpl_initliterals_lit.xs[1] = 2;\n    cl_spec_eotimpl_initliterals_lit.k = __cl_tmp3;",
    );
    assert_contains(tag, &body, "    __cl_tmp4 = cl_spec_eotimpl_initliterals_next();\n    if (__cl_tmp4 == 0 || (100 == -2147483648 && __cl_tmp4 == -1)) cl_trap(\"E11210\", \"integer division by zero\");");
    assert_contains(tag, &body, "    cl_spec_eotimpl_initliterals_d = (100 / __cl_tmp4);");
    assert_absent(tag, &body, "__cl_itmp");
}

#[test]
fn should_emit_the_initializer_programs_byte_identically_when_compiled_twice() {
    for (tag, source) in [
        ("init-twice", INIT_SOURCE),
        ("initliterals-twice", INIT_LITERALS_SOURCE),
        ("initfill-twice", INIT_FILL_SOURCE),
        ("initreview-twice", INIT_REVIEW_SOURCE),
        ("initkept-twice", INIT_KEPT_SOURCE),
        ("initshort-twice", INIT_SHORT_SOURCE),
        ("inittake-twice", INIT_TAKEOVER_SOURCE),
        ("initarms-twice", INIT_ARM_CHECKS_SOURCE),
    ] {
        let scratch = ScratchDir::new(tag);
        let path = scratch.path().join("main.clo");
        std::fs::write(&path, source).expect("write the program");
        let first = try_emit_file(&scratch, "host", &path).expect("accepted");
        let second = try_emit_file(&scratch, "host", &path).expect("accepted");
        assert!(first == second, "{tag}: the two emissions differ");
    }
}

/// Module array fills whose elements a later element's binding could
/// reorder: a global read between two calls, and struct elements whose
/// fields read the global after a call.
const INIT_FILL_SOURCE: &str = r#"module spec.eotimpl.initfill;

struct P {
    a: i32;
    b: i32;
}

let counter: i32 = 0;

func next(): i32 {
    counter = counter + 1;
    return counter;
}

let g: i32[3] = [next(), counter, next()];
let ps: P[2] = [P { a: next(), b: counter }, P { a: next(), b: counter }];

func main(): i32 {
    return g[0] + g[1] + g[2] + ps[1].b - 8;
}
"#;

#[test]
fn should_store_an_earlier_array_element_before_a_later_element_is_bound() {
    let tag = "initfill";
    let body = init_body(tag, INIT_FILL_SOURCE, "spec_eotimpl_initfill");
    // The scalar array elements evaluate and store in source order.
    assert_contains(
        tag,
        &body,
        "    __cl_tmp0 = cl_spec_eotimpl_initfill_next();\n    __cl_tmp1 = cl_spec_eotimpl_initfill_counter;\n    __cl_tmp2 = cl_spec_eotimpl_initfill_next();\n    cl_spec_eotimpl_initfill_g[0] = __cl_tmp0;\n    cl_spec_eotimpl_initfill_g[1] = __cl_tmp1;\n    cl_spec_eotimpl_initfill_g[2] = __cl_tmp2;",
    );
    // The fields of both struct elements are read in source order before the
    // first element is stored; the last field stays in its store.
    assert_contains(
        tag,
        &body,
        "    i32 __cl_tmp0 = 0;\n    if (sizeof(__cl_tmp0)) { }\n    i32 __cl_tmp1 = 0;\n    if (sizeof(__cl_tmp1)) { }\n    i32 __cl_tmp2 = 0;\n    if (sizeof(__cl_tmp2)) { }\n    i32 __cl_tmp3 = 0;\n    if (sizeof(__cl_tmp3)) { }\n    i32 __cl_tmp4 = 0;\n    if (sizeof(__cl_tmp4)) { }\n    i32 __cl_tmp5 = 0;\n    if (sizeof(__cl_tmp5)) { }",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp3 = cl_spec_eotimpl_initfill_next();\n    __cl_tmp4 = cl_spec_eotimpl_initfill_counter;\n    __cl_tmp5 = cl_spec_eotimpl_initfill_next();\n    cl_spec_eotimpl_initfill_ps[0] = (ClP){ __cl_tmp3, __cl_tmp4 };\n    cl_spec_eotimpl_initfill_ps[1] = (ClP){ __cl_tmp5, cl_spec_eotimpl_initfill_counter };",
    );
}

/// Initializer operands whose order or single evaluation the walk keeps: a
/// field read through a pointer before a later element's call, a call
/// element before a later element's bounds check, a conditional between
/// struct literals that own a `String`, and an update through a
/// dereferenced call.
const INIT_REVIEW_SOURCE: &str = r#"module spec.eotimpl.initreview;

import { println } from std.io;
import { String, stringOf } from std.text;

struct G {
    a: i32;
}

struct Q {
    xs: i32[2];
    k: i32;
}

struct S {
    s: String;
    n: i32;
}

let counter: i32 = 0;
let g: G = G { a: 1 };
let arr: i32[2] = [1, 2];
let kk: i32 = 1;
let flag: bool = true;

func next(): i32 {
    counter = counter + 1;
    return counter;
}

func getp(): raw G {
    return unsafe &g;
}

func score(s: S, k: i32): i32 {
    return s.n * 10 + k;
}

let r: i32[2] = [unsafe getp().a, next()];
let q: Q = Q { xs: [next(), arr[kk]], k: 1 };
let u: i32 = score(flag ? S { s: stringOf("x"), n: counter } : S { s: stringOf("y"), n: 7 }, next());
let w: i32 = unsafe (*getp()).a++;

func main(): i32 {
    println($"{r[0]} {q.k} {u} {w}");
    return 0;
}
"#;

#[test]
fn should_pin_initializer_reads_through_pointers_and_owning_literals_at_their_positions() {
    let tag = "initreview";
    let body = init_body(tag, INIT_REVIEW_SOURCE, "spec_eotimpl_initreview");
    // A field read through the pointer stores before the later call.
    assert_contains(
        tag,
        &body,
        "    __cl_tmp1 = cl_spec_eotimpl_initreview_getp();\n    __cl_tmp0 = __cl_tmp1->a;\n    __cl_tmp2 = cl_spec_eotimpl_initreview_next();\n    cl_spec_eotimpl_initreview_r[0] = __cl_tmp0;\n    cl_spec_eotimpl_initreview_r[1] = __cl_tmp2;",
    );
    // The call element runs before the later element's bounds check.
    assert_contains(
        tag,
        &body,
        "    __cl_tmp3 = cl_spec_eotimpl_initreview_next();\n    if ((cl_spec_eotimpl_initreview_kk < 0)",
    );
    // The conditional between owning literals fills its owned carrier from
    // the chosen arm and releases the chosen string after the call.
    assert_contains(
        tag,
        &body,
        "    if (cl_spec_eotimpl_initreview_flag) {",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp4 = cl_std_text_stringOf(cl_str(\"x\"));\n    if (__cl_owned0.s) { FreeString(__cl_owned0.s); }\n    __cl_owned0.s = NULL;\n    __cl_owned0.s = __cl_tmp4;\n    __cl_tmp4 = NULL;\n    __cl_owned0.n = cl_spec_eotimpl_initreview_counter;",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp5 = cl_std_text_stringOf(cl_str(\"y\"));\n    if (__cl_owned0.s) { FreeString(__cl_owned0.s); }\n    __cl_owned0.s = NULL;\n    __cl_owned0.s = __cl_tmp5;\n    __cl_tmp5 = NULL;\n    __cl_owned0.n = 7;",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp6 = cl_spec_eotimpl_initreview_next();\n    cl_spec_eotimpl_initreview_u = cl_spec_eotimpl_initreview_score(__cl_owned0, __cl_tmp6);\n    if (__cl_owned0.s) { FreeString(__cl_owned0.s); }",
    );
    assert_eq!(body.matches("FreeString(").count(), 3, "{tag}: release count:\n{body}");
    assert_eq!(body.matches("FreeString(__cl_owned0.s)").count(), 3, "{tag}: chosen release count:\n{body}");
    // The update reads and writes through one stored pointer.
    assert_contains(
        tag,
        &body,
        "    __cl_tmp7 = cl_spec_eotimpl_initreview_getp();\n    __cl_tmp8 = (*(__cl_tmp7)).a;\n    *(&((*(__cl_tmp7)).a)) = (i32)((u32)__cl_tmp8 + (u32)1);\n    cl_spec_eotimpl_initreview_w = __cl_tmp8;",
    );
    assert_eq!(body.matches("cl_spec_eotimpl_initreview_getp()").count(), 2, "{tag}: call count:\n{body}");
}

/// A program that keeps a pointer into a view's bytes.
const INIT_KEPT_SOURCE: &str = r#"module spec.eotimpl.initkept;

import { println } from std.io;
import { String, stringOf, toCString } from std.text;

let gp: raw u8 = raw u8(0);

func view(s: String): str {
    return s;
}

func stash(v: str): i32 {
    unsafe {
        gp = raw u8(toCString(v));
    }
    return 1;
}

func size(s: String): i32 {
    return i32(len(s));
}

let n: i32 = stash(view(stringOf("held")));
let k: i32 = size(stringOf("abc"));

func main(): i32 {
    println($"{n} {k}");
    return 0;
}
"#;

#[test]
fn should_keep_every_initializer_owner_to_the_end_when_the_program_keeps_view_pointers() {
    let tag = "initkeptall";
    let body = init_body(tag, INIT_KEPT_SOURCE, "spec_eotimpl_initkept");
    // The scalar global's owner is not released after its store: unsafe code
    // may still reach the string through the pointer it kept.
    assert_contains(
        tag,
        &body,
        "    ClString __cl_owned0 = NULL;\n    if (sizeof(__cl_owned0)) { }\n    ClString __cl_owned1 = NULL;\n    if (sizeof(__cl_owned1)) { }",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp0 = cl_spec_eotimpl_initkept_view(__cl_owned0);\n    cl_spec_eotimpl_initkept_n = cl_spec_eotimpl_initkept_stash(__cl_tmp0);",
    );
    assert_contains(
        tag,
        &body,
        "    cl_spec_eotimpl_initkept_k = cl_spec_eotimpl_initkept_size(__cl_owned1);",
    );
    assert!(
        body.ends_with("    if (__cl_owned1) { FreeString(__cl_owned1); }\n    __cl_owned1 = NULL;\n    if (__cl_owned0) { FreeString(__cl_owned0); }\n    __cl_owned0 = NULL;\n    return;"),
        "{tag}: both owners must be released at the end, newest first:\n{body}"
    );
}

/// A short-circuit condition whose right side makes a temporary.
const INIT_SHORT_SOURCE: &str = r#"module spec.eotimpl.initshort;

import { println } from std.io;
import { String, stringOf } from std.text;

let counter: i32 = 0;
let off: bool = false;

func next(): i32 {
    counter = counter + 1;
    return counter;
}

func size(s: String): i32 {
    return i32(len(s));
}

let q: i32 = (off || size(stringOf("ab")) == 2) ? next() : 0;
let after: i32 = next();

func main(): i32 {
    println($"{q} {after}");
    return 0;
}
"#;

#[test]
fn should_release_a_short_circuit_temporary_after_the_initializer_store() {
    let tag = "initshort";
    let body = init_body(tag, INIT_SHORT_SOURCE, "spec_eotimpl_initshort");
    // The short-circuit operator stays lazy; its owned right-side argument
    // binds once, and its owner is released after the global is stored,
    // before the next initializer.
    assert_contains(
        tag,
        &body,
        "    ClString __cl_owned0 = NULL;\n    if (sizeof(__cl_owned0)) { }",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp0 = cl_spec_eotimpl_initshort_off;\n    if (__cl_tmp0) {\n    __cl_tmp1 = 1;\n    } else {\n    if (__cl_owned0) { FreeString(__cl_owned0); }\n    __cl_owned0 = NULL;\n    __cl_owned0 = cl_std_text_stringOf(cl_str(\"ab\"));\n    __cl_tmp2 = cl_spec_eotimpl_initshort_size(__cl_owned0);\n    __cl_tmp1 = (__cl_tmp2 == 2);\n    }\n    if (__cl_tmp1) {\n    __cl_tmp3 = cl_spec_eotimpl_initshort_next();\n    } else {\n    __cl_tmp3 = 0;\n    }\n    cl_spec_eotimpl_initshort_q = __cl_tmp3;\n    if (__cl_owned0) { FreeString(__cl_owned0); }\n    __cl_owned0 = NULL;\n    cl_spec_eotimpl_initshort_after = ",
    );
}

/// Initializers whose guarded conditions and pins the freestanding profile
/// must build: it declares `bool` as a byte and no `true` or `false`.
const INIT_FREE_SOURCE: &str = r#"module Probe.Free;

let counter: i32 = 0;
let flag: bool = true;
let off: bool = false;
let a: i32 = 5;

struct P {
    a: i32;
    b: i32;
}

func next(): i32 {
    counter = counter + 1;
    return counter;
}

func two(x: i32, y: i32): i32 {
    return x * 10 + y;
}

let d1: i32 = flag ? (off ? 0 : two(counter + 0, next())) : 1;
let d2: i32 = flag ? (off ? 0 : counter + next()) : 1;
let d3: i32 = flag ? (off ? 0 : P { a: counter, b: next() }.a) : 1;
let d4: i32 = flag ? (off ? 0 : a++) : 1;
let d5: i32 = flag ? (off ? 0 : (off ? 1 : a++)) : 1;
let d6: i32 = flag ? 1 : (off ? 0 : two(counter + 0, next()));
let d7: P = flag ? (off ? P { a: 1, b: 2 } : P { a: counter, b: next() }) : P { a: 0, b: 0 };
let d8: i32[2] = flag ? [off ? counter : 2, next()] : [0, 0];
let d9: bool = flag && (off || next() > 0);

func main(): i32 {
    let total: i32 = d1 + d2 + d3 + d4 + d5 + d6 + d7.a + d8[0] + a;
    if (d9) {
        return total - total;
    }
    return 1;
}
"#;

#[test]
fn should_spell_no_boolean_keyword_when_a_freestanding_initializer_stores_a_guarded_condition() {
    let tag = "initfree";
    let scratch = ScratchDir::new(tag);
    let path = scratch.path().join("main.clo");
    std::fs::write(&path, INIT_FREE_SOURCE).expect("write the program");
    let emitted = try_emit_file(&scratch, "freestanding", &path).expect("accepted");
    let body = function_body(tag, &emitted, "static void cl_init_Probe_Free(void)\n{");
    let words: Vec<&str> = body
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| *word == "true" || *word == "false")
        .collect();
    assert!(words.is_empty(), "{tag}: the init function spells {words:?}:\n{body}");
    let c_path = scratch.path().join("out-freestanding.c");
    let output = Command::new("cc")
        .args(["-std=c99", "-ffreestanding", "-fno-builtin", "-nostdlib", "-Wall", "-Wextra", "-Werror", "-c", "-o"])
        .arg(scratch.path().join("out.o"))
        .arg(&c_path)
        .output()
        .expect("failed to spawn the C compiler");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{tag}: the freestanding build failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Owning struct literals an initializer reads early: one that then moves
/// into an array element, and a conditional between two that a call lends.
const INIT_TAKEOVER_SOURCE: &str = r#"module spec.eotimpl.inittake;

import { println } from std.io;
import { String, stringOf } from std.text;

struct PS {
    s: String;
    n: i32;
}

struct T5 {
    ps: PS[2];
    k: i32;
}

let counter: i32 = 0;
let flag: bool = true;

func next(): i32 {
    counter = counter + 1;
    return counter;
}

func t5Len(t: T5): i32 {
    return i32(len(t.ps[0].s)) + i32(len(t.ps[1].s)) + t.k;
}

func psLen(p: PS, k: i32): i32 {
    return i32(len(p.s)) + p.n + k;
}

let x: i32 = t5Len(T5 { ps: [PS { s: stringOf("a"), n: next() }, PS { s: stringOf("bb"), n: next() }], k: 0 });
let y: i32 = psLen(flag ? PS { s: stringOf("c"), n: counter } : PS { s: stringOf("d"), n: 9 }, next());

func main(): i32 {
    println($"{x} {y}");
    return 0;
}
"#;

#[test]
fn should_make_an_early_read_owning_literal_the_owner_of_its_fields() {
    let tag = "inittake";
    let body = init_body(tag, INIT_TAKEOVER_SOURCE, "spec_eotimpl_inittake");
    // Each field's string waits in a temporary until the element's own store
    // takes it over and empties the temporary.
    assert_contains(
        tag,
        &body,
        "    __cl_tmp0 = cl_std_text_stringOf(cl_str(\"a\"));\n    __cl_tmp1 = cl_spec_eotimpl_inittake_next();\n    __cl_tmp2 = cl_std_text_stringOf(cl_str(\"bb\"));\n    __cl_tmp3 = cl_spec_eotimpl_inittake_next();",
    );
    assert_contains(tag, &body, "    __cl_owned0.ps[0].s = __cl_tmp0;\n    __cl_tmp0 = NULL;\n    __cl_owned0.ps[0].n = __cl_tmp1;");
    // A conditional argument fills its owned carrier from only the chosen arm.
    assert_contains(tag, &body, "    if (cl_spec_eotimpl_inittake_flag) {");
    assert_contains(
        tag,
        &body,
        "    __cl_tmp4 = cl_std_text_stringOf(cl_str(\"c\"));",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_owned1.s = __cl_tmp4;\n    __cl_tmp4 = NULL;\n    __cl_owned1.n = cl_spec_eotimpl_inittake_counter;",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp5 = cl_std_text_stringOf(cl_str(\"d\"));",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_owned1.s = __cl_tmp5;\n    __cl_tmp5 = NULL;\n    __cl_owned1.n = 9;",
    );
    assert_contains(
        tag,
        &body,
        "    __cl_tmp6 = cl_spec_eotimpl_inittake_next();\n    cl_spec_eotimpl_inittake_y = cl_spec_eotimpl_inittake_psLen(__cl_owned1, __cl_tmp6);\n    if (__cl_owned1.s) { FreeString(__cl_owned1.s); }",
    );
    // Every owner keeps its one null-guarded release; the moved copies are
    // zeroed instead.
    assert_contains(tag, &body, "    if (__cl_owned0.ps[0].s) { FreeString(__cl_owned0.ps[0].s); }");
    assert_contains(tag, &body, "    if (__cl_owned0.ps[1].s) { FreeString(__cl_owned0.ps[1].s); }");
    assert_contains(tag, &body, "    if (__cl_owned1.s) { FreeString(__cl_owned1.s); }");
}

/// Literals in a conditional's branches whose fields need runtime checks: a
/// struct stored field by field in a `?:` arm, and a conditional
/// fixed-array field of an eagerly stored literal.
const INIT_ARM_CHECKS_SOURCE: &str = r#"module spec.eotimpl.initarms;

import { println } from std.io;

struct P {
    a: i32;
    b: i32;
}

struct Q {
    xs: i32[2];
    k: i32;
}

let flag: bool = true;
let arr: i32[2] = [1, 2];
let kk: i32 = 1;

func say(n: i32): i32 {
    println($"say {n}");
    return n;
}

let p: P = flag ? P { b: arr[kk], a: 1 } : P { a: 0, b: 0 };
let q: Q = Q { xs: flag ? [say(1), arr[kk]] : [0, 0], k: 1 };

func main(): i32 {
    println($"{p.b} {q.xs[1]}");
    return 0;
}
"#;

#[test]
fn should_check_a_field_inside_its_branch_when_an_initializer_arm_stores_a_literal() {
    let tag = "initarms";
    let body = init_body(tag, INIT_ARM_CHECKS_SOURCE, "spec_eotimpl_initarms");
    let check = "    if ((cl_spec_eotimpl_initarms_kk < 0) || ((usize)(cl_spec_eotimpl_initarms_kk) >= (usize)(2))) cl_trap(\"E11211\", \"index out of range\");";
    // The arm's field-by-field store checks the index right before the
    // field it guards, inside the arm's block.
    assert_contains(
        tag,
        &body,
        &format!("    if (__cl_tmp0) {{\n{check}\n    __cl_tmp1.b = cl_spec_eotimpl_initarms_arr[cl_spec_eotimpl_initarms_kk];\n    __cl_tmp1.a = 1;"),
    );
    // A conditional array field checks its element on the chosen branch
    // after the earlier element's call, before either element is stored; the
    // second store branch reuses the condition temporary.
    assert_contains(
        tag,
        &body,
        &format!("    __cl_tmp2 = cl_spec_eotimpl_initarms_flag;\n    if (__cl_tmp2) {{\n    __cl_tmp3 = cl_spec_eotimpl_initarms_say(1);\n{check}\n    }} else {{\n    }}\n    if (__cl_tmp2) {{\n    cl_spec_eotimpl_initarms_q.xs[0] = __cl_tmp3;\n    cl_spec_eotimpl_initarms_q.xs[1] = cl_spec_eotimpl_initarms_arr[cl_spec_eotimpl_initarms_kk];"),
    );
    assert_eq!(body.matches("cl_trap(\"E11211\"").count(), 2, "{tag}: check count:\n{body}");
}
