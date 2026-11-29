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
