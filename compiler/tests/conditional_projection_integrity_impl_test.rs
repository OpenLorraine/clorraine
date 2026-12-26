//! Implementation tests for the per-arm ownership shapes of a conditional
//! projection.
//!
//! The specification suite proves what the consuming shapes compute and that
//! they are sanitizer-clean; these cases prove how the compiler spells them:
//! the chosen place arm's member moves into an adopting temporary and is
//! zeroed in its own storage, a fresh arm's call root binds and empties before
//! the store, the guarded intrinsic argument keeps the place arm inline and
//! binds only the fresh root, and the accepted view control re-emits
//! byte-identically.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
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
            "clc-cpiimpl-{}-{tag}-{sequence}",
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

/// Runs the built compiler with the given arguments.
fn run_clc(args: &[String]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(args)
        .output()
        .expect("failed to spawn the compiler binary")
}

/// Emits one host-profile program and asserts the front end accepted it.
fn emit_host(tag: &str, source: &str) -> String {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source)
        .unwrap_or_else(|err| panic!("{tag}: cannot write the program: {err}"));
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
    let emitted = std::fs::read_to_string(&c_path).unwrap_or_default();
    assert!(!emitted.trim().is_empty(), "{tag}: the emitted C is empty");
    emitted
}

/// Asserts the emitted C contains `needle`, reporting the full text otherwise.
fn assert_contains(tag: &str, emitted: &str, needle: &str) {
    assert!(
        emitted.contains(needle),
        "{tag}: expected the emitted C to contain {needle:?}; emitted C:\n{emitted}"
    );
}

/// Asserts the emitted C does not contain `needle`.
fn assert_absent(tag: &str, emitted: &str, needle: &str) {
    assert!(
        !emitted.contains(needle),
        "{tag}: expected the emitted C to lack {needle:?}; emitted C:\n{emitted}"
    );
}

/// The text after the first occurrence of `needle`.
///
/// Fails the case when the needle is absent, so a shape assertion always names
/// the construct it expected to find.
fn after<'a>(tag: &str, text: &'a str, needle: &str) -> &'a str {
    let start = text
        .find(needle)
        .unwrap_or_else(|| panic!("{tag}: the emitted C does not contain {needle:?}"));
    &text[start + needle.len()..]
}

/// Asserts `second` follows `first` with only `#line` markers between them.
///
/// The emitter prints a `#line` fact before most statements, so two adjacent
/// source statements may have marker lines between them; any other text means
/// a statement intervenes.
fn assert_follows(tag: &str, emitted: &str, first: &str, second: &str) {
    let start = emitted
        .find(first)
        .unwrap_or_else(|| panic!("{tag}: {first:?} is missing; emitted C:\n{emitted}"));
    let after = &emitted[start + first.len()..];
    let second_at = after
        .find(second)
        .unwrap_or_else(|| panic!("{tag}: {second:?} does not follow {first:?}; emitted C:\n{emitted}"));
    assert!(
        after[..second_at]
            .lines()
            .all(|line| line.trim().is_empty() || line.trim_start().starts_with("#line")),
        "{tag}: a statement intervenes between {first:?} and {second:?}; emitted C:\n{emitted}"
    );
}

/// Emits one program twice from one source path, returning both texts.
///
/// Both emissions share the same source path so the `#line` facts agree and
/// the comparison is about the emitted shape alone.
fn emit_twice(tag: &str, source: &str) -> (String, String) {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source)
        .unwrap_or_else(|err| panic!("{tag}: cannot write the program: {err}"));
    let mut texts = Vec::new();
    for pass in 0..2 {
        let c_path = scratch.path().join(format!("out{pass}.c"));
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
        texts.push(std::fs::read_to_string(&c_path).unwrap_or_default());
    }
    (texts.remove(0), texts.remove(0))
}

/// The storing case: a projection of a mixed conditional consumed by a store
/// of a two-field struct whose first field owns storage.
const STORE_SOURCE: &str = r#"module spec.cpiimpl.armstore;

import { String, stringOf } from std.text;

struct Box { v: String; w: String; }

func mkBox(): Box {
    return Box { v: stringOf("mk"), w: stringOf("wwww") };
}

func main(): i32 {
    let c: bool = true;
    let a: Box = Box { v: stringOf("aa"), w: stringOf("wwww") };
    let s: String = (c ? a : mkBox()).v;
    return i32(len(s)) + i32(len(a.w)) - 6;
}
"#;

/// A store moves the place arm's member into an adopting temporary.
///
/// The selected member is copied into the temporary and then zeroed in the
/// place arm's own storage, so the place releases only its sibling field and
/// the destination owns the value exactly once.
#[test]
fn should_move_the_place_arms_member_into_an_adopting_temporary() {
    let tag = "armstoreplace";
    let emitted = emit_host(tag, STORE_SOURCE);
    // The struct literal's first field is stored first, which renumbers the
    // temporaries.
    assert_follows(tag, &emitted, "__cl_tmp3 = a.v;", "a.v = NULL;");
}

/// A store binds the fresh arm's call root and empties the moved member.
///
/// The call result binds to a statement temporary, the selected member moves
/// into an adopting temporary, and the zeroed member leaves only the sibling
/// field for the root's own release.
#[test]
fn should_bind_and_empty_the_fresh_arms_root_before_the_store() {
    let tag = "armstorefresh";
    let emitted = emit_host(tag, STORE_SOURCE);
    // The struct literal's first field is stored first, which renumbers the
    // temporaries.
    assert_contains(
        tag,
        &emitted,
        "__cl_tmp4 = cl_spec_cpiimpl_armstore_mkBox();",
    );
    assert_follows(tag, &emitted, "__cl_tmp5 = __cl_tmp4.v;", "__cl_tmp4.v = NULL;");
}

/// A store selects between the two adopting temporaries and releases the
/// saved destination.
///
/// Each arm's branch writes its own temporary, the store selects between
/// them, and the destination's previous value is saved and released once.
#[test]
fn should_select_between_the_two_adopting_temporaries() {
    let tag = "armstoreselect";
    let emitted = emit_host(tag, STORE_SOURCE);
    assert_contains(tag, &emitted, "ClString __cl_save_1 = s;");
    // The struct literal's first field is stored first, which shifts the
    // adopting temporaries' numbers by one.
    assert_contains(tag, &emitted, "s = __cl_tmp3;");
    assert_contains(tag, &emitted, "s = __cl_tmp5;");
    assert_contains(tag, &emitted, "if (__cl_save_1) { FreeString(__cl_save_1); }");
}

/// The fresh arm's root releases its un-moved field after the store.
///
/// The root temporary holds only the sibling field once the member moved out,
/// so the statement-end release frees that field and leaves the moved member
/// to the destination.
#[test]
fn should_release_the_fresh_arms_un_moved_field_after_the_store() {
    let tag = "armstorerelease";
    let emitted = emit_host(tag, STORE_SOURCE);
    // The temporaries are renumbered because the struct literal's first field
    // is stored first.
    let moved_out = emitted
        .find("__cl_tmp5 = __cl_tmp4.v;")
        .expect("the fresh arm's member moves out");
    let released = emitted
        .rfind("if (__cl_tmp4.w) { FreeString(__cl_tmp4.w); }")
        .expect("the fresh root's sibling field releases");
    assert!(
        released > moved_out,
        "{tag}: the root's sibling release must follow the move-out; emitted C:\n{emitted}"
    );
}

/// The storing case: a guarded intrinsic argument of a mixed conditional
/// projection with a single-field struct.
const GUARD_SOURCE: &str = r#"module spec.cpiimpl.armguard;

import { String, stringOf } from std.text;

struct Box { v: String; }

func mk(): Box {
    return Box { v: stringOf("mk") };
}

func main(): i32 {
    let c: bool = true;
    let b: Box = Box { v: stringOf("ab") };
    if (c && i32(len((c ? b : mk()).v)) > 0) {
        return i32(len(b.v)) - 2;
    }
    return 99;
}
"#;

/// A guarded intrinsic argument keeps the place arm inline and binds the
/// fresh root.
///
/// The projection is not materialized into a released temporary: the place
/// arm stays a read of the caller's field, and only the fresh arm's call root
/// binds through the guard's deferred fill and releases once on the path that
/// evaluates it.
#[test]
fn should_keep_the_guarded_place_arm_inline_and_bind_the_fresh_root() {
    let tag = "armguard";
    let emitted = emit_host(tag, GUARD_SOURCE);
    assert_contains(tag, &emitted, "__cl_tmp4 = c;");
    assert_contains(tag, &emitted, "(__cl_tmp4 ? b.v : __cl_tmp1.v)");
    assert_contains(
        tag,
        &emitted,
        "__cl_tmp1 = cl_spec_cpiimpl_armguard_mk();",
    );
    assert_absent(tag, &emitted, "= b.v;");
    assert_contains(tag, &emitted, "if (__cl_tmp1.v) { FreeString(__cl_tmp1.v); }");
}

/// The projecting return case: a function returns a projection of a mixed
/// conditional.
const RETURN_SOURCE: &str = r#"module spec.cpiimpl.armreturn;

import { String, stringOf } from std.text;

struct Box { v: String; w: String; }

func mkBox(): Box {
    return Box { v: stringOf("mk"), w: stringOf("wwww") };
}

func project(c: bool): String {
    let a: Box = Box { v: stringOf("aa"), w: stringOf("wwww") };
    return (c ? a : mkBox()).v;
}

func main(): i32 {
    return i32(len(project(true))) - 2;
}
"#;

/// A return moves the selected member out of the chosen arm's root.
///
/// The returned value receives the adopting temporary, the place arm's member
/// is emptied before the function's exit cleanup, and the fresh root releases
/// its un-moved field on the return path.
#[test]
fn should_move_the_member_out_for_a_projecting_return() {
    let tag = "armreturn";
    let emitted = emit_host(tag, RETURN_SOURCE);
    // The struct literal's first field is stored first, which renumbers the
    // temporaries.
    assert_follows(tag, &emitted, "__cl_tmp3 = a.v;", "a.v = NULL;");
    assert_contains(
        tag,
        &emitted,
        "__cl_tmp4 = cl_spec_cpiimpl_armreturn_mkBox();",
    );
    assert_follows(tag, &emitted, "__cl_tmp5 = __cl_tmp4.v;", "__cl_tmp4.v = NULL;");
    assert_contains(tag, &emitted, "__cl_ret = ");
}

/// The accepted view control: a view bound to a projection of a mixed
/// conditional with a place arm.
const VIEW_CONTROL_SOURCE: &str = r#"module spec.cpiimpl.armviewcontrol;

import { String, stringOf } from std.text;

struct Box { v: String; w: String; }

func mkBox(): Box {
    return Box { v: stringOf("mk"), w: stringOf("wwww") };
}

func main(): i32 {
    let c: bool = false;
    let a: Box = Box { v: stringOf("aa"), w: stringOf("wwww") };
    let s: str = (c ? a : mkBox()).v;
    return i32(len(s)) + i32(len(a.w)) - 6;
}
"#;

/// A view control re-emits byte-identically.
///
/// The accepted view binding reads through the selected root without moving
/// its member, so two emissions of the same source are the same translation
/// unit.
#[test]
fn should_emit_a_byte_identical_unit_for_the_view_control() {
    let tag = "armviewcontrol";
    let (first, second) = emit_twice(tag, VIEW_CONTROL_SOURCE);
    assert!(
        first == second,
        "{tag}: the two emissions differ; first:\n{first}\nsecond:\n{second}"
    );
}

/// Compiles `source` and returns the compiler's stderr, asserting rejection.
///
/// A rejected program must exit non-zero and leave no emitted translation
/// unit, so a pin can hold the report's exact code, message, and location.
fn compile_rejected(tag: &str, source: &str) -> String {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source)
        .unwrap_or_else(|err| panic!("{tag}: cannot write the program: {err}"));
    let c_path = scratch.path().join("out.c");
    let output = run_clc(&[
        "--profile".to_owned(),
        "host".to_owned(),
        "-o".to_owned(),
        c_path.display().to_string(),
        source_path.display().to_string(),
    ]);
    assert_ne!(
        output.status.code(),
        Some(0),
        "{tag}: expected a rejection; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !c_path.exists(),
        "{tag}: a rejected program must not produce a translation unit"
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The guarded struct-literal receiver case: a callable-field call on a
/// literal whose owning field is a fresh call.
const GUARDED_LITERAL_SOURCE: &str = r#"module spec.cpiimpl.guardliteral;

import { String, stringOf } from std.text;

struct H { call: func(i32): i32; s: String; }

func addOne(x: i32): i32 { return x + 1; }

func main(): i32 {
    if (true && H { call: addOne, s: stringOf("x") }.call(5) > 0) {
        return 1;
    }
    return 0;
}
"#;

/// A guarded struct-literal receiver fills one temporary on the taken path.
///
/// The literal assigns into a statement temporary where the guard runs — the
/// skipped path never constructs it — the call reads through the temporary,
/// and the statement's release frees the literal's owning field once.
#[test]
fn should_fill_a_guarded_struct_literal_receiver_once() {
    let tag = "guardliteral";
    let emitted = emit_host(tag, GUARDED_LITERAL_SOURCE);
    assert_contains(tag, &emitted, "__cl_tmp1 = 1;");
    assert_contains(tag, &emitted, "if (__cl_tmp1) {");
    assert_contains(
        tag,
        &emitted,
        "__cl_tmp3 = cl_spec_cpiimpl_guardliteral_addOne;",
    );
    assert_contains(
        tag,
        &emitted,
        "__cl_tmp4 = cl_std_text_stringOf(cl_str(\"x\"));",
    );
    assert_contains(tag, &emitted, "__cl_tmp0.call = __cl_tmp3;");
    assert_contains(tag, &emitted, "__cl_tmp0.s = __cl_tmp4;");
    assert_contains(tag, &emitted, "__cl_tmp4 = NULL;");
    assert_contains(tag, &emitted, "(__cl_tmp0.call)(5)");
    assert_contains(tag, &emitted, "if (__cl_tmp0.s) { FreeString(__cl_tmp0.s); }");
}

/// The conditional dot-`len` receiver case: each arm is a fresh two-field
/// call result.
const DOT_LEN_SOURCE: &str = r#"module spec.cpiimpl.dotlen;

import { String, stringOf } from std.text;

struct Box { v: String; w: String; }

func mk(n: i32): Box {
    return Box { v: stringOf("mm"), w: stringOf("ww") };
}

func main(): i32 {
    let c: bool = true;
    let n: usize = (c ? mk(1) : mk(2)).v.len();
    return i32(n) - 2;
}
"#;

/// A conditional dot-`len` receiver binds each arm's root.
///
/// Each arm's call root fills its own temporary in its branch, the read takes
/// the length through the selected root's member, and the taken root releases
/// its un-moved sibling exactly once.
#[test]
fn should_bind_each_root_of_a_conditional_dot_len_receiver() {
    let tag = "dotlen";
    let emitted = emit_host(tag, DOT_LEN_SOURCE);
    assert_contains(tag, &emitted, "__cl_tmp1 = cl_spec_cpiimpl_dotlen_mk(1);");
    assert_contains(tag, &emitted, "__cl_tmp2 = cl_spec_cpiimpl_dotlen_mk(2);");
    assert_contains(
        tag,
        &emitted,
        "(cl_string_view((__cl_tmp0 ? __cl_tmp1 : __cl_tmp2).v)).len",
    );
    assert_contains(tag, &emitted, "if (__cl_tmp2.w) { FreeString(__cl_tmp2.w); }");
}

/// The conditional view's shared loan case: a view of a mixed conditional's
/// place arm with a write to that member afterwards.
const LOAN_SOURCE: &str = r#"module spec.cpiimpl.placearmloan;

import { String, stringOf } from std.text;

struct Box { v: String; }

func mk(): Box {
    return Box { v: stringOf("mm") };
}

func main(): i32 {
    let c: bool = true;
    let b: Box = Box { v: stringOf("bb") };
    let s: str = (c ? b : mk()).v;
    b.v = stringOf("zz");
    return i32(len(s));
}
"#;

/// A conditional view's place arm reports the shared loan at the mutation.
///
/// The report names the place, uses the frozen message, and points at the
/// write — exactly one report, like the named spelling.
#[test]
fn should_report_the_shared_loan_at_the_mutation() {
    let tag = "placearmloan";
    let stderr = compile_rejected(tag, LOAN_SOURCE);
    assert!(
        stderr.contains("error E10031: cannot modify 'b' while it is shared-borrowed"),
        "{tag}: expected the shared-loan report; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("main.clo:15:5"),
        "{tag}: expected the report at the mutation; stderr:\n{stderr}"
    );
    assert_eq!(
        stderr.matches("error E10031").count(),
        1,
        "{tag}: expected exactly one report; stderr:\n{stderr}"
    );
}

/// The accepted `len(cond.v)` control case: the intrinsic-argument spelling
/// of a conditional projection.
const LEN_CONTROL_SOURCE: &str = r#"module spec.cpiimpl.lencontrol;

import { String, stringOf } from std.text;

struct Box { v: String; w: String; }

func mk(n: i32): Box {
    return Box { v: stringOf("mm"), w: stringOf("ww") };
}

func main(): i32 {
    let c: bool = true;
    let n: usize = len((c ? mk(1) : mk(2)).v);
    return i32(n) - 2;
}
"#;

/// The `len(cond.v)` control binds the whole conditional root and re-emits
/// byte-identically.
///
/// The argument keeps its named spelling: one owned local holds the chosen
/// conditional root, so the length reads through the bound root, and two
/// emissions of the same source are the same translation unit.
#[test]
fn should_keep_the_len_argument_control_byte_identical() {
    let tag = "lencontrol";
    let (first, second) = emit_twice(tag, LEN_CONTROL_SOURCE);
    assert!(
        first == second,
        "{tag}: the two emissions differ; first:\n{first}\nsecond:\n{second}"
    );
    assert_contains(tag, &first, "__cl_owned0 = cl_spec_cpiimpl_lencontrol_mk(1);");
}

/// The stored view-array temporary case: a `str[1]` binding whose element
/// projects a fresh call.
const VIEW_ARRAY_TEMP_SOURCE: &str = r#"module spec.cpiimpl.viewarraytemp;

import { String, stringOf } from std.text;

struct Box { v: String; }

func mk(): Box {
    return Box { v: stringOf("aa") };
}

func main(): i32 {
    let vs: str[1] = [mk().v];
    return i32(len(vs[0])) - 2;
}
"#;

/// A view array's temporary element adopts a scoped owner.
///
/// The element's backing binds to one owner local in the binding's scope, the
/// element view reads through that owner, and the scope cleanup releases it.
/// The element is never moved out of the owner: the pre-fix spelling moved the
/// member into a statement temporary that no path released.
#[test]
fn should_bind_a_view_arrays_temporary_backing_to_a_scoped_owner() {
    let tag = "viewarraytemp";
    let emitted = emit_host(tag, VIEW_ARRAY_TEMP_SOURCE);
    assert_contains(
        tag,
        &emitted,
        "__cl_owned0 = cl_spec_cpiimpl_viewarraytemp_mk();",
    );
    assert_contains(tag, &emitted, "vs[0] = cl_string_view(__cl_owned0.v);");
    assert_contains(
        tag,
        &emitted,
        "if (__cl_owned0.v) { FreeString(__cl_owned0.v); }",
    );
    assert_absent(tag, &emitted, "__cl_tmp0 = cl_spec_cpiimpl_viewarraytemp_mk();");
    assert_absent(tag, &emitted, "__cl_tmp1 = __cl_tmp0.v;");
}

/// The loan case: a view array over a place whose backing is later moved.
const VIEW_ARRAY_LOAN_SOURCE: &str = r#"module spec.cpiimpl.viewarrayloan;

import { String, stringOf } from std.text;

struct Box { v: String; w: String; }

func main(): i32 {
    let a: Box = Box { v: stringOf("aa"), w: stringOf("ww") };
    let vs: str[1] = [a.v];
    let b: Box = a;
    return i32(len(vs[0])) + i32(len(b.v)) - 4;
}
"#;

/// A view array's place element reports the move-while-borrowed error.
///
/// The element loans the place it reads, so moving the place while the view is
/// live reports `E10022` once at the move — the single-view spelling's code,
/// never the partial-move `E10025` that the pre-fix element transfer produced.
#[test]
fn should_report_the_view_array_loan_once_at_the_move() {
    let tag = "viewarrayloan";
    let stderr = compile_rejected(tag, VIEW_ARRAY_LOAN_SOURCE);
    assert!(
        stderr.contains("error E10022: cannot move 'a' while it is borrowed"),
        "{tag}: expected the move-while-borrowed report; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("main.clo:10:5"),
        "{tag}: expected the report at the move; stderr:\n{stderr}"
    );
    assert_eq!(
        stderr.matches("error E10022").count(),
        1,
        "{tag}: expected exactly one report; stderr:\n{stderr}"
    );
    assert_eq!(
        stderr.matches("error E10025").count(),
        0,
        "{tag}: the partial-move report must not appear; stderr:\n{stderr}"
    );
}

/// The derivation case: a view return that reads a non-candidate parameter.
const ELISION_DERIVE_SOURCE: &str = r#"module spec.cpiimpl.elisionderive;

import { String } from std.text;

struct Box { v: String; }

func pick(x: str, h: Box): str {
    return h.v;
}

func main(): i32 { return 0; }
"#;

/// A view return through a non-candidate parameter reports at the declaration.
///
/// The function has exactly one view-like lend candidate (`x`), so the count
/// alone would accept the return; the returned view reads `h` instead, so the
/// derivation judgment reports `E10036` once at the declaration's name.
#[test]
fn should_report_the_view_return_derivation_at_the_declaration() {
    let tag = "elisionderive";
    let stderr = compile_rejected(tag, ELISION_DERIVE_SOURCE);
    assert!(
        stderr.contains("error E10036: view return does not derive from exactly one parameter"),
        "{tag}: expected the derivation report; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("main.clo:7:6"),
        "{tag}: expected the report at the declaration; stderr:\n{stderr}"
    );
    assert_eq!(
        stderr.matches("error E10036").count(),
        1,
        "{tag}: expected exactly one report; stderr:\n{stderr}"
    );
}

/// The accepted view-array control: a `str[1]` binding of a view parameter.
const VIEW_ARRAY_CONTROL_SOURCE: &str = r#"module spec.cpiimpl.viewarraycontrol;

func first(buf: str): i32 {
    let vs: str[1] = [buf];
    return i32(len(vs[0]));
}

func main(): i32 {
    return first("aa") - 2;
}
"#;

/// The parameter-derived view array copies the view and re-emits identically.
///
/// The element reads an existing view, so the binding binds no owner and no
/// temporary; two emissions of the same source are the same translation unit.
#[test]
fn should_keep_the_view_array_control_byte_identical() {
    let tag = "viewarraycontrol";
    let (first, second) = emit_twice(tag, VIEW_ARRAY_CONTROL_SOURCE);
    assert!(
        first == second,
        "{tag}: the two emissions differ; first:\n{first}\nsecond:\n{second}"
    );
    assert_contains(tag, &first, "vs[0] = buf;");
    assert_absent(tag, &first, "__cl_owned");
}

/// The discarded generic closure call: a `run<T>` body discards the result of
/// a directly invoked lambda.
const CLOSURE_DISCARD_SOURCE: &str = r#"module spec.cpiimpl.closurecalldiscard;

import { String, stringOf } from std.text;

func mkG<T>(take x: T): T { return x; }

func make(): String { return stringOf("ab"); }
func makeInt(): i32 { return 7; }

func run<T>(m: func(): T): void {
    ([m] () => mkG<T>(m()))();
}

func main(): i32 {
    run<String>(make);
    run<i32>(makeInt);
    return 0;
}
"#;

/// A discarded directly invoked closure binds a maybe-owning result.
///
/// The owning `String` instance assigns the closure result to a statement
/// temporary and releases it after the statement; the duplicable `i32`
/// instance binds the same temporary and releases nothing, exactly like the
/// named-call discard spelling.
#[test]
fn should_bind_a_discarded_generic_closure_result() {
    let tag = "closurecalldiscard";
    let emitted = emit_host(tag, CLOSURE_DISCARD_SOURCE);
    assert_contains(tag, &emitted, "__cl_tmp0 = cl_lambda_0__String(");
    assert_follows(
        tag,
        &emitted,
        "__cl_tmp0 = cl_lambda_0__String(&(((struct ClEnv_0__String){ m })));",
        "if (__cl_tmp0) { FreeString(__cl_tmp0); }",
    );
    let body = after(tag, &emitted, "static void cl_run__i32(i32 (*m)(void))\n{");
    let body = &body[..body.find("\n}").expect("the i32 instance body ends with a brace")];
    assert_contains(tag, body, "__cl_tmp0 = cl_lambda_0__i32(");
    assert_absent(tag, body, "FreeString");
}

/// The discarded conditional of fresh results in a loop.
const CONDITIONAL_DISCARD_SOURCE: &str = r#"module spec.cpiimpl.conddiscard;

import { String, stringOf } from std.text;

func make1(): String { return stringOf("m1"); }
func make2(): String { return stringOf("m2"); }

func main(): i32 {
    let c: bool = true;
    let i: i32 = 0;
    while (i < 3) {
        c ? make1() : make2();
        i = i + 1;
    }
    return 0;
}
"#;

/// A discarded conditional guard-materializes each fresh owning arm.
///
/// Each arm assigns its call's result to its own statement temporary inside
/// the ternary, and the statement releases both temporaries after it; the arm
/// that did not run keeps a null temporary, so its release is a no-op and the
/// taken arm frees exactly once per iteration.
#[test]
fn should_guard_materialize_a_discarded_conditionals_arms() {
    let tag = "conddiscard";
    let emitted = emit_host(tag, CONDITIONAL_DISCARD_SOURCE);
    assert_contains(tag, &emitted, "if (c) {");
    assert_contains(
        tag,
        &emitted,
        "__cl_tmp0 = cl_spec_cpiimpl_conddiscard_make1();",
    );
    assert_contains(
        tag,
        &emitted,
        "__cl_tmp1 = cl_spec_cpiimpl_conddiscard_make2();",
    );
    let tail = after(tag, &emitted, "if (c) {");
    assert_contains(tag, tail, "if (__cl_tmp1) { FreeString(__cl_tmp1); }");
    assert_contains(tag, tail, "if (__cl_tmp0) { FreeString(__cl_tmp0); }");
}

/// The discarded conditional with a place arm.
const CONDITIONAL_PLACE_SOURCE: &str = r#"module spec.cpiimpl.conddiscardplace;

import { String, stringOf } from std.text;

func make1(): String { return stringOf("m1"); }

func main(): i32 {
    let ok: bool = true;
    let t: String = stringOf("t");
    ok ? make1() : t;
    return i32(len(t));
}
"#;

/// A discarded conditional's place arm stays a read.
///
/// The discard never takes ownership, so the place arm is read by the ternary
/// and its binding stays live for the rest of the statement; only the fresh
/// arm's result materializes into a temporary the statement releases.
#[test]
fn should_keep_a_discarded_conditionals_place_arm_a_read() {
    let tag = "conddiscardplace";
    let emitted = emit_host(tag, CONDITIONAL_PLACE_SOURCE);
    let tail = after(tag, &emitted, "if (ok) {");
    let branch = &tail[..tail
        .find("__cl_ret = ")
        .expect("the discard statement precedes the return expression")];
    assert_contains(
        tag,
        branch,
        "__cl_tmp0 = cl_spec_cpiimpl_conddiscardplace_make1();",
    );
    assert_contains(tag, branch, "} else {");
    assert_absent(tag, branch, "t = NULL");
    assert_contains(tag, &emitted, "if (__cl_tmp0) { FreeString(__cl_tmp0); }");
}

/// The discarded intrinsic dot-call statements.
const DOT_LEN_DISCARD_SOURCE: &str = r#"module spec.cpiimpl.dotlendiscard;

import { String, stringOf } from std.text;

struct Box { v: String; }

func mk(): Box { return Box { v: stringOf("mm") }; }

func main(): i32 {
    let s: String = stringOf("ab");
    s.len();
    mk().v.len();
    return 0;
}
"#;

/// A discarded intrinsic dot-call folds like the value position.
///
/// `s.len();` reads the receiver's view length under a void cast, and
/// `mk().v.len();` binds the ownerless receiver to a scope owner first,
/// releases it at the scope end, and reads the length the same way — never a
/// bare `len(...)` call the strict C build cannot resolve.
#[test]
fn should_lower_a_discarded_intrinsic_dot_call_without_a_bare_len() {
    let tag = "dotlendiscard";
    let emitted = emit_host(tag, DOT_LEN_DISCARD_SOURCE);
    assert_contains(tag, &emitted, "(void)((cl_string_view(s)).len);");
    assert_contains(
        tag,
        &emitted,
        "__cl_tmp0 = cl_spec_cpiimpl_dotlendiscard_mk();",
    );
    assert_contains(tag, &emitted, "__cl_owned0 = __cl_tmp0.v;");
    assert_contains(tag, &emitted, "__cl_tmp0.v = NULL;");
    assert_contains(tag, &emitted, "(void)((cl_string_view(__cl_owned0)).len);");
    assert_contains(tag, &emitted, "if (__cl_owned0) { FreeString(__cl_owned0); }");
}

/// The value-position spelling of a fresh dot-call receiver.
const DOT_LEN_VALUE_SOURCE: &str = r#"module spec.cpiimpl.dotlenvalue;

import { String, stringOf } from std.text;

struct Box { v: String; }

func mk(): Box { return Box { v: stringOf("mm") }; }

func main(): i32 {
    let n: usize = mk().v.len();
    return i32(n) - 2;
}
"#;

/// The value-position dot-call spelling stays byte-identical.
#[test]
fn should_keep_the_value_position_dot_len_byte_identical() {
    let tag = "dotlenvalue";
    let (first, second) = emit_twice(tag, DOT_LEN_VALUE_SOURCE);
    assert!(
        first == second,
        "{tag}: the two emissions differ; first:\n{first}\nsecond:\n{second}"
    );
    assert_contains(tag, &first, "n = (cl_string_view(__cl_owned0)).len;");
}

/// The untouched discard shapes: a named call, a function-style intrinsic, a
/// non-owning call, and an assertion.
const DISCARD_CONTROL_SOURCE: &str = r#"module spec.cpiimpl.discardcontrol;

import { String, stringOf } from std.text;

func make(): String { return stringOf("ab"); }
func num(): i32 { return 3; }

func main(): i32 {
    make();
    let s: String = stringOf("cd");
    len(s);
    num();
    assert(1 > 0);
    return 0;
}
"#;

/// The untouched discard shapes stay byte-identical and keep their spellings.
#[test]
fn should_keep_the_untouched_discard_shapes_byte_identical() {
    let tag = "discardcontrol";
    let (first, second) = emit_twice(tag, DISCARD_CONTROL_SOURCE);
    assert!(
        first == second,
        "{tag}: the two emissions differ; first:\n{first}\nsecond:\n{second}"
    );
    assert_contains(
        tag,
        &first,
        "__cl_tmp0 = cl_spec_cpiimpl_discardcontrol_make();",
    );
    assert_contains(tag, &first, "if (__cl_tmp0) { FreeString(__cl_tmp0); }");
    assert_contains(tag, &first, "(void)((cl_string_view(s)).len);");
    assert_contains(tag, &first, "cl_assert_fail();");
}

/// A view-typed conditional over an owned `String` member.
const CONDITIONAL_ARM_SPELLING_SOURCE: &str = r#"module spec.cpiimpl.condreturn;

import { String, stringOf } from std.text;

struct Box { v: String; }

func use(c: bool, b: Box, a: str): str {
    return (c ? b.v : a);
}

func store(c: bool, b: Box, a: str): i32 {
    let s: str = c ? b.v : a;
    return i32(len(s));
}

func pick(c: bool, a: i32, b: i32): i32 { return c ? a : b; }

func main(): i32 {
    let b: Box = Box { v: stringOf("ab") };
    return i32(len(use(true, b, "zz"))) + store(false, b, "xyzw") + pick(true, 3, 4) - 9;
}
"#;

/// A view result spells the owned arm like the store the view takes.
///
/// One C `?:` carries one type in both arms, so the owned `String` arm widens
/// through the shim view in the return and in the store spelling, while a
/// conditional whose arms already agree keeps its plain form.
#[test]
fn should_widen_one_conditional_arm_to_the_view_spelling() {
    let tag = "condreturn";
    let emitted = emit_host(tag, CONDITIONAL_ARM_SPELLING_SOURCE);
    assert_contains(tag, &emitted, "return (c ? cl_string_view(b.v) : a);");
    assert_contains(tag, &emitted, "s = (c ? cl_string_view(b.v) : a);");
    assert_contains(tag, &emitted, "return (c ? a : b);");
}

/// A same-typed conditional.
const CONDITIONAL_CONTROL_SOURCE: &str = r#"module spec.cpiimpl.condreturncontrol;

func pick(c: bool, a: i32, b: i32): i32 { return c ? a : b; }

func main(): i32 {
    return pick(true, 3, 4) - 3;
}
"#;

/// Two arms of one type stay byte-identical.
#[test]
fn should_keep_a_same_typed_conditional_byte_identical() {
    let tag = "condreturncontrol";
    let (first, second) = emit_twice(tag, CONDITIONAL_CONTROL_SOURCE);
    assert!(
        first == second,
        "{tag}: the two emissions differ; first:\n{first}\nsecond:\n{second}"
    );
    assert_contains(tag, &first, "(c ? a : b)");
}

/// An update that shares an expression with other reads of the same place.
const POSTFIX_ORDER_SOURCE: &str = r#"module spec.cpiimpl.postfixseq;

func f(a: i32, b: i32): i32 { return a + b; }

func main(): i32 {
    let i: i32 = 0;
    let j: i32 = i++ + i;
    let k: i32 = i + i++;
    let n: i32 = f(i++, i);
    let m: i32 = i++ * 2;
    return j + k + n + m - 14;
}
"#;

/// A shared update pins both operands so the C has one defined order.
///
/// The update stores its old value first and then writes the successor
/// through the unsigned form, then the other operand's read stores the value
/// its position sees; a call argument does the same, and the update alone in
/// a wider expression still pins so its side effect runs where it is written.
/// No rendered expression carries an inline update beside another access to
/// its place, and no raw C `++` remains.
#[test]
fn should_pin_a_shared_postfix_update_in_order() {
    let tag = "postfixseq";
    let emitted = emit_host(tag, POSTFIX_ORDER_SOURCE);
    assert_follows(tag, &emitted, "__cl_tmp0 = i;", "i = (i32)((u32)__cl_tmp0 + (u32)1);");
    assert_follows(tag, &emitted, "i = (i32)((u32)__cl_tmp0 + (u32)1);", "__cl_tmp1 = i;");
    assert_follows(tag, &emitted, "__cl_tmp2 = i;", "__cl_tmp3 = i;");
    assert_follows(tag, &emitted, "__cl_tmp3 = i;", "i = (i32)((u32)__cl_tmp3 + (u32)1);");
    assert_follows(tag, &emitted, "__cl_tmp4 = i;", "i = (i32)((u32)__cl_tmp4 + (u32)1);");
    assert_follows(tag, &emitted, "i = (i32)((u32)__cl_tmp4 + (u32)1);", "__cl_tmp5 = i;");
    assert_contains(
        tag,
        &emitted,
        "n = cl_spec_cpiimpl_postfixseq_f(__cl_tmp4, __cl_tmp5);",
    );
    assert_follows(tag, &emitted, "__cl_tmp6 = i;", "i = (i32)((u32)__cl_tmp6 + (u32)1);");
    assert_contains(tag, &emitted, "m = (i32)((u32)__cl_tmp6 * (u32)2);");
    assert_absent(tag, &emitted, "(i)++");
}

/// A fixed-array projection of a call result.
const FIXED_ARRAY_ADDRESS_SOURCE: &str = r#"module spec.cpiimpl.fixedarrayaddr;

struct Box { xs: u8[4]; }

func mk(): Box { return Box { xs: [1, 2, 3, 4] }; }
func f(): u8[4] { return mk().xs; }

func main(): i32 {
    let a: u8[4] = mk().xs;
    let b: u8[4] = f();
    b = mk().xs;
    return i32(a[0]) + i32(b[1]) - 3;
}
"#;

/// A fixed-array copy binds the call root before it takes the source address.
///
/// C cannot take the address of a member of a function call, so the return and
/// the store spellings bind the call result to a local first and the copy names
/// that local.
#[test]
fn should_bind_a_fixed_array_call_root_before_the_address() {
    let tag = "fixedarrayaddr";
    let emitted = emit_host(tag, FIXED_ARRAY_ADDRESS_SOURCE);
    let body = after(
        tag,
        &emitted,
        "static void cl_spec_cpiimpl_fixedarrayaddr_f(u8 __cl_ret[4])\n{",
    );
    assert_follows(
        tag,
        body,
        "__cl_tmp0 = cl_spec_cpiimpl_fixedarrayaddr_mk();",
        "memcpy(__cl_ret, &(__cl_tmp0.xs), (sizeof(__cl_ret[0]) * 4));",
    );
    let body = after(
        tag,
        &emitted,
        "static i32 cl_spec_cpiimpl_fixedarrayaddr_main(void)\n{",
    );
    assert_follows(
        tag,
        body,
        "__cl_tmp0 = cl_spec_cpiimpl_fixedarrayaddr_mk();",
        "memcpy(&(a), &(__cl_tmp0.xs), sizeof(a));",
    );
    assert_follows(
        tag,
        body,
        "__cl_tmp1 = cl_spec_cpiimpl_fixedarrayaddr_mk();",
        "memcpy(&(b), &(__cl_tmp1.xs), sizeof(b));",
    );
}

/// A fixed-array projection whose root owns storage.
const FIXED_ARRAY_ADDRESS_CONTROL_SOURCE: &str = r#"module spec.cpiimpl.fixedarrayaddrcontrol;

import { String, stringOf } from std.text;

struct Box { xs: u8[4]; v: String; }

func mk(): Box { return Box { xs: [5, 6, 7, 8], v: stringOf("x") }; }
func f(): u8[4] { return mk().xs; }

func main(): i32 {
    let a: u8[4] = f();
    return i32(a[0]) - 5;
}
"#;

/// An owning root keeps its bound spelling and its release byte-identically.
#[test]
fn should_keep_an_owning_fixed_array_root_byte_identical() {
    let tag = "fixedarrayaddrcontrol";
    let (first, second) = emit_twice(tag, FIXED_ARRAY_ADDRESS_CONTROL_SOURCE);
    assert!(
        first == second,
        "{tag}: the two emissions differ; first:\n{first}\nsecond:\n{second}"
    );
    assert_contains(
        tag,
        &first,
        "__cl_tmp0 = cl_spec_cpiimpl_fixedarrayaddrcontrol_mk();",
    );
    assert_contains(
        tag,
        &first,
        "memcpy(__cl_ret, &(__cl_tmp0.xs), (sizeof(__cl_ret[0]) * 4));",
    );
    assert_contains(tag, &first, "if (__cl_tmp0.v) { FreeString(__cl_tmp0.v); }");
}

/// The untouched update and conditional spellings.
const UNTOUCHED_UPDATE_SOURCE: &str = r#"module spec.cpiimpl.emissioncontrol;

import { String, stringOf } from std.text;

func pick(c: bool, a: i32, b: i32): i32 { return c ? a : b; }

func main(): i32 {
    let i: i32 = 0;
    i++;
    let j: i32 = i++;
    let k: i32 = pick(true, 3, 4) + pick(false, 3, 4);
    let s: String = stringOf("ab");
    let t: str = s;
    return j + k + i32(len(t)) - 10;
}
"#;

/// A standalone update and a same-typed conditional keep their spellings
/// byte-identically, and an update initializer stores its old value into a
/// temporary and writes the successor through the unsigned form.
#[test]
fn should_keep_the_untouched_update_spellings_byte_identical() {
    let tag = "emissioncontrol";
    let (first, second) = emit_twice(tag, UNTOUCHED_UPDATE_SOURCE);
    assert!(
        first == second,
        "{tag}: the two emissions differ; first:\n{first}\nsecond:\n{second}"
    );
    assert_contains(tag, &first, "i = (i32)((u32)i + (u32)1);");
    assert_follows(tag, &first, "__cl_tmp0 = i;", "i = (i32)((u32)__cl_tmp0 + (u32)1);");
    assert_follows(tag, &first, "i = (i32)((u32)__cl_tmp0 + (u32)1);", "j = __cl_tmp0;");
    assert_contains(tag, &first, "(c ? a : b)");
}
