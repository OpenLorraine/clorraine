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
//!   is one comma expression on the path that evaluates it;
//! - a loop condition's update fills before every test, in the condition's
//!   source order;
//! - a `for` step keeps the comma form inside the C header.
//!
//! A float update keeps the C operator, which is defined in C. Each test
//! compiles a program for one profile and inspects the C text only.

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
        assert_contains(
            tag,
            post,
            &format!("    __cl_tmp0 = a;\n    a = ({ty})(({unsigned})__cl_tmp0 + ({unsigned})1);\n    b = __cl_tmp0;"),
        );
        let pre = function_body(tag, &emitted, &format!("_pre{suffix}({ty} x)\n{{"));
        assert_contains(
            tag,
            pre,
            &format!("    __cl_tmp0 = ({ty})(({unsigned})a - ({unsigned})1);\n    a = __cl_tmp0;\n    b = __cl_tmp0;"),
        );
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
fn should_fill_the_update_as_one_comma_expression_when_it_is_conditionally_evaluated() {
    let tag = "guarded";
    let emitted = emit(tag, "host", CONTEXTS_SOURCE);
    let guarded = function_body(tag, &emitted, "_guarded(bool c)\n{");
    assert_contains(
        tag,
        guarded,
        "r = (c && (((__cl_tmp0 = i, i = (i32)((u32)__cl_tmp0 + (u32)1))), (__cl_tmp0 > 0)));",
    );
    // The binary's own pin keeps the update's deferred fill instead of copying
    // it into a second temporary.
    assert_absent(tag, guarded, "__cl_tmp1");
    let arm = function_body(tag, &emitted, "_arm(bool c)\n{");
    assert_contains(
        tag,
        arm,
        "v = (c ? (((__cl_tmp0 = h, h = (i32)((u32)__cl_tmp0 + (u32)1))), __cl_tmp0) : 0);",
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
        "    while (1) {\n    __cl_tmp0 = n;\n    n = (i32)((u32)__cl_tmp0 + (u32)1);\n    if (!((__cl_tmp0 < 3))) break;",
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
        "; (__cl_tmp0 = s, s = (i32)((u32)__cl_tmp0 + (u32)1)), j = __cl_tmp0) {",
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
fn should_keep_the_c_operator_when_the_updated_place_is_a_float() {
    let tag = "floatupdate";
    let emitted = emit(tag, "host", PLACES_SOURCE);
    let body = function_body(tag, &emitted, "_floatUpdate(void)\n{");
    assert_contains(tag, body, "(f)++");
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
    assert_contains(tag, float, "__cl_tmp0 = (y)++;");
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
    assert_contains(tag, &effects, "    __cl_tmp0 = cl_spec_eotimpl_order_next();\n    return cl_spec_eotimpl_order_pair(__cl_tmp0, cl_spec_eotimpl_order_next());");
    // A scalar parameter nothing else writes is stable: no copy.
    let stable = order_body(&emitted, "stableLocal");
    assert_absent(tag, &stable, "__cl_tmp");
    assert_contains(tag, &stable, "pair(x, cl_spec_eotimpl_order_next())");
    let global = order_body(&emitted, "globalRead");
    assert_contains(tag, &global, "__cl_tmp0 = (i32)((u32)cl_spec_eotimpl_order_counter + (u32)0);");
    // A member read of an aggregate is never stable.
    let member = order_body(&emitted, "memberRead");
    assert_contains(tag, &member, "    __cl_tmp0 = s.a;\n    return cl_spec_eotimpl_order_pair(__cl_tmp0, cl_spec_eotimpl_order_next());");
    // A call that names a type is a conversion, not an effect.
    let cast = order_body(&emitted, "castIsNotCall");
    assert_absent(tag, &cast, "__cl_tmp");
    let nested = order_body(&emitted, "callIsEffect");
    assert_contains(tag, &nested, "__cl_tmp0 = cl_spec_eotimpl_order_one(n);");
    // A trapping index is checked and read before the later call.
    let index = order_body(&emitted, "indexTrap");
    let check = index.find("cl_trap(\"E11211\"").expect("the bounds check");
    let read = index.find("= xs[__cl_tmp0];").expect("the element read");
    let call = index.find("cl_spec_eotimpl_order_next()").expect("the later call");
    assert!(check < read && read < call, "{tag}: check, read, then call:\n{index}");
    let reads = order_body(&emitted, "readsOnly");
    assert_absent(tag, &reads, "__cl_tmp");
}

#[test]
fn should_evaluate_each_construct_left_to_right_when_a_later_operand_has_an_effect() {
    let tag = "orderconstructs";
    let emitted = without_line_directives(&emit(tag, "host", ORDER_SOURCE));
    let binary = order_body(&emitted, "binaryRead");
    assert_contains(tag, &binary, "    __cl_tmp0 = cl_spec_eotimpl_order_counter;\n    return (i32)((u32)__cl_tmp0 + (u32)cl_spec_eotimpl_order_next());");
    // A C compound literal leaves its initializers' order unspecified.
    let literal = order_body(&emitted, "literalFields");
    assert_contains(tag, &literal, "    __cl_tmp0 = cl_spec_eotimpl_order_next();\n    return (ClS){ __cl_tmp0, cl_spec_eotimpl_order_next() };");
    let receiver = order_body(&emitted, "receiverFirst");
    assert_contains(tag, &receiver, "    __cl_tmp0 = cl_spec_eotimpl_order_next();\n    return cl_spec_eotimpl_order_plus(__cl_tmp0, cl_spec_eotimpl_order_next());");
    // The callee value is evaluated before the arguments.
    let callee = order_body(&emitted, "calleeFirst");
    assert_contains(tag, &callee, "    __cl_tmp0 = cl_spec_eotimpl_order_pick(1);\n    return (__cl_tmp0)(cl_spec_eotimpl_order_next());");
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
    let test = body.find("if (!(__cl_tmp0)) cl_trap(\"E11213\"").expect("the assertion test");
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
        "(c && (((__cl_tmp0 = i), (__cl_tmp1 = i, i = (i32)((u32)__cl_tmp1 + (u32)1)), (__cl_tmp2 = (i32)((u32)__cl_tmp0 + (u32)__cl_tmp1))), (__cl_tmp2 == 2)))",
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
/// its one existing index pin and the local table gains none.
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
    assert_eq!(stores, vec!["__cl_tmp0 = j;"], "sieve: only the existing pin:\n{body}");
    let table = std::fs::read_to_string(root.join("benchmarks/local-table/program.clo")).expect("read the table");
    let emitted = emit("localtable", "host", &table);
    assert_absent("localtable", &emitted, "__cl_tmp");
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
    // The first leaf is pinned because a later leaf emits statements of its
    // own while it is lowered.
    for name in ["structs", "calls"] {
        let body = function_body(tag, &emitted, &format!("cl_spec_eotimpl_leaves_{name}(void)\n{{"));
        assert_contains(tag, body, "__cl_tmp0 = cl_spec_eotimpl_leaves_s(1);");
    }
    // A row of plain calls is stored element by element and needs no pin.
    let rows = function_body(tag, &emitted, "cl_spec_eotimpl_leaves_rows(void)\n{");
    assert_absent(tag, rows, "__cl_tmp");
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
    assert_contains(
        tag,
        body,
        "= (i32)((u32)__cl_tmp1 + (u32)cl_spec_eotimpl_review_setArr());",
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
        "    __cl_tmp0 = cl_spec_eotimpl_review_CUSTOM->a;\n    z = cl_spec_eotimpl_review_two(__cl_tmp0, cl_spec_eotimpl_review_poke());",
    );
    assert_contains(
        tag,
        body,
        "    __cl_tmp1 = cl_spec_eotimpl_review_CUSTOM->a;\n    z = cl_spec_eotimpl_review_two(__cl_tmp1, cl_spec_eotimpl_review_CUSTOM->b);",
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
        "s = cl_std_amiga_intuition_openScreen(320, 200, 2u, cl_std_text_toCString(cl_string_view(__cl_owned0)));\n    cl_std_io_println(cl_str(\"opened\"));",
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
    assert_contains(tag, body, "    __cl_tmp1 = (i < k);\n    if (__cl_tmp1) {\n    bool __cl_loopcond_1 = c;");
    assert_contains(tag, body, "    __cl_tmp0 = cl_spec_eotimpl_flatsplit_mkH();\n    } else {\n    }\n    __cl_tmp1 = (((__cl_loopcond_1 ? __cl_tmp0 : a).call)(5) > 0);\n    }");
    assert_absent(tag, body, "(__cl_tmp0 = ");
}
