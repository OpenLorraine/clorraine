//! Implementation tests for the module initializer integrity batch.
//!
//! The specification suite proves what an initializer computes; these cases
//! prove how the compiler emits its resolved callables: a lifted lambda with
//! its declaration and definition, a func-typed global called through its own
//! storage, a generic call reaching its declared instance, and a callable-field
//! call passing its receiver.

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
            "clc-criimpl-{}-{tag}-{sequence}",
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
///
/// Returns the emitted translation unit. These cases are about what the
/// emitter produces for accepted programs, so a rejection is a failure.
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
    assert!(
        !emitted.trim().is_empty(),
        "{tag}: the emitted C is empty"
    );
    emitted
}

/// Asserts the emitted C contains `needle`, reporting the full text otherwise.
fn assert_contains(tag: &str, emitted: &str, needle: &str) {
    assert!(
        emitted.contains(needle),
        "{tag}: expected the emitted C to contain {needle:?}; emitted C:\n{emitted}"
    );
}

/// Counts non-overlapping occurrences of `needle`.
fn count(emitted: &str, needle: &str) -> usize {
    emitted.matches(needle).count()
}

/// Emits one program twice from the same source path, returning both texts.
fn emit_twice(tag: &str, source: &str) -> (String, String) {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source)
        .unwrap_or_else(|err| panic!("{tag}: cannot write the program: {err}"));
    let mut emitted = Vec::new();
    for name in ["first.c", "second.c"] {
        let c_path = scratch.path().join(name);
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
        emitted.push(std::fs::read_to_string(&c_path).unwrap_or_default());
    }
    (emitted[0].clone(), emitted[1].clone())
}


/// An initializer lambda lifts to a module-level function.
///
/// The initializer's call reaches the lifted identity, and the lifted function
/// is declared and defined exactly as a body lambda's is.
#[test]
fn should_lift_an_initializer_lambda() {
    let source = r#"module spec.mii.impl.lambdacallee;

let g: i32 = (() => 3)();

func main(): i32 {
    return g - 3;
}
"#;
    let emitted = emit_host("lambdacallee", source);
    assert_contains("lambdacallee", &emitted, "static i32 cl_lambda_0(void);");
    assert_contains("lambdacallee", &emitted, "static i32 cl_lambda_0(void)\n{");
    assert_contains(
        "lambdacallee",
        &emitted,
        "cl_spec_mii_impl_lambdacallee_g = cl_lambda_0();",
    );
}

/// A func-typed global call in an initializer spells the global's symbol.
///
/// The call goes through the global's own storage, so the written name never
/// reaches the C file as a free function.
#[test]
fn should_spell_a_func_typed_global_call_in_an_initializer() {
    let source = r#"module spec.mii.impl.funcglobal;

func ready(): i32 {
    return 7;
}

let f: func(): i32 = ready;
let g: i32 = f();

func main(): i32 {
    return g - 7;
}
"#;
    let emitted = emit_host("funcglobal", source);
    assert_contains(
        "funcglobal",
        &emitted,
        "cl_spec_mii_impl_funcglobal_f = cl_spec_mii_impl_funcglobal_ready;",
    );
    assert_contains(
        "funcglobal",
        &emitted,
        "cl_spec_mii_impl_funcglobal_g = cl_spec_mii_impl_funcglobal_f();",
    );
}

/// A generic initializer call reaches its declared instance.
///
/// The instance machinery walks initializer expressions, so the call and the
/// definition share one key and no implicit declaration remains.
#[test]
fn should_declare_a_generic_initializer_call_instance() {
    let source = r#"module spec.mii.impl.genericcall;

func pick<T>(a: T, b: T): T {
    return a;
}

let g: i32 = pick<i32>(1, 2);

func main(): i32 {
    return g - 1;
}
"#;
    let emitted = emit_host("genericcall", source);
    assert_contains("genericcall", &emitted, "static i32 cl_pick__i32(i32 a, i32 b);");
    assert_contains("genericcall", &emitted, "static i32 cl_pick__i32(i32 a, i32 b)\n{");
    assert_contains(
        "genericcall",
        &emitted,
        "cl_spec_mii_impl_genericcall_g = cl_pick__i32(1, 2);",
    );
}

/// A callable-field call in an initializer passes the field read.
///
/// The receiver's global is spelled and the field read is the callable, so the
/// call renders through the receiver exactly as the body's field-call path
/// renders it.
#[test]
fn should_pass_a_field_receiver_in_an_initializer() {
    let source = r#"module spec.mii.impl.fieldreceiver;

func ready(): i32 {
    return 7;
}

struct Box { get: func(): i32; }

let b: Box = Box { get: ready };
let g: i32 = b.get();

func main(): i32 {
    return g - 7;
}
"#;
    let emitted = emit_host("fieldreceiver", source);
    assert_contains(
        "fieldreceiver",
        &emitted,
        "cl_spec_mii_impl_fieldreceiver_g = (cl_spec_mii_impl_fieldreceiver_b.get)();",
    );
}

/// A lambda-valued func-typed global binds the lifted identity.
///
/// The global's initializer is a lambda value, so the lifted function is its
/// C value exactly as a body lambda's would be, and the later call reaches it
/// through the global. The call reads the global before its effectful
/// argument runs, so the callable is read into an init local first.
#[test]
fn should_bind_a_lambda_valued_global_to_the_lifted_identity() {
    let source = r#"module spec.mii.impl.lambdavalue;

import { String, stringOf } from std.text;

let f: func(String): i32 = (s: String) => i32(len(s));
let g: i32 = f(stringOf("abc"));

func main(): i32 {
    return g - 3;
}
"#;
    let emitted = emit_host("lambdavalue", source);
    assert_contains(
        "lambdavalue",
        &emitted,
        "cl_spec_mii_impl_lambdavalue_f = cl_lambda_0;",
    );
    assert_contains("lambdavalue", &emitted, "ClString __cl_owned0 = NULL;");
    assert_contains(
        "lambdavalue",
        &emitted,
        "__cl_owned0 = cl_std_text_stringOf(cl_str(\"abc\"));",
    );
    assert_contains(
        "lambdavalue",
        &emitted,
        "cl_spec_mii_impl_lambdavalue_g = cl_spec_mii_impl_lambdavalue_f(__cl_owned0);",
    );
    let after_call = emitted
        .split("cl_spec_mii_impl_lambdavalue_g = cl_spec_mii_impl_lambdavalue_f(__cl_owned0);")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the lambda call is emitted inside the init function");
    assert!(
        after_call.contains("if (__cl_owned0) { FreeString(__cl_owned0); }")
            && after_call.contains("__cl_owned0 = NULL;"),
        "lambdavalue: the owned argument temporary releases after the call:\n{after_call}"
    );
}

/// A struct literal with an array field stores statement-form.
///
/// The literal binds into an init local, the array field copies with
/// `memcpy` from the source place, and the local assigns to the global — the
/// body's literal-store shape.
#[test]
fn should_store_a_struct_literal_statement_form() {
    let source = r#"module spec.mii.impl.structstore;

struct BoxA { arr: i32[2]; tag: i32; }

let garr: i32[2] = [1, 2];
let boxed: BoxA = BoxA { arr: garr, tag: 3 };

func main(): i32 {
    return boxed.arr[0] + boxed.arr[1] + boxed.tag - 6;
}
"#;
    let emitted = emit_host("structstore", source);
    assert_contains(
        "structstore",
        &emitted,
        "memcpy(&(cl_spec_mii_impl_structstore_boxed.arr), &(cl_spec_mii_impl_structstore_garr), sizeof(cl_spec_mii_impl_structstore_boxed.arr));",
    );
    assert_contains(
        "structstore",
        &emitted,
        "cl_spec_mii_impl_structstore_boxed.tag = 3;",
    );
}

/// A call-filled array field writes through its hidden destination first.
///
/// The fixed-array call fills an init local, the field copies from it with
/// `memcpy`, and the literal assigns to the global; no compound literal
/// carries an array expression.
#[test]
fn should_store_a_call_filled_array_field() {
    let source = r#"module spec.mii.impl.structstorecall;

struct BoxA { arr: i32[2]; }

func dup(): i32[2] {
    return [5, 6];
}

let boxed: BoxA = BoxA { arr: dup() };

func main(): i32 {
    return boxed.arr[0] + boxed.arr[1] - 11;
}
"#;
    let emitted = emit_host("structstorecall", source);
    assert_contains(
        "structstorecall",
        &emitted,
        "i32 __cl_call[2] = {0};",
    );
    assert_contains(
        "structstorecall",
        &emitted,
        "cl_spec_mii_impl_structstorecall_dup(__cl_call);",
    );
    assert_contains(
        "structstorecall",
        &emitted,
        "i32 __cl_tmp0[2] = {0};",
    );
    assert_contains(
        "structstorecall",
        &emitted,
        "memcpy(&(__cl_tmp0), &(__cl_call), sizeof(__cl_tmp0));",
    );
    assert_contains(
        "structstorecall",
        &emitted,
        "memcpy(&(cl_spec_mii_impl_structstorecall_boxed.arr), &(__cl_tmp0), sizeof(cl_spec_mii_impl_structstorecall_boxed.arr));",
    );
    assert_contains("structstorecall", &emitted, "cl_zero(&__cl_call);");
}

/// A template at a `str` global reaches it through the view constructor.
#[test]
fn should_wrap_a_template_at_a_str_global() {
    let source = r#"module spec.mii.impl.templateview;

let n: i32 = 4;
let label: str = $"n={n}";

func main(): i32 {
    return i32(len(label)) - 3;
}
"#;
    let emitted = emit_host("templateview", source);
    assert_contains(
        "templateview",
        &emitted,
        "cl_spec_mii_impl_templateview_label = cl_string_view(cl_string_concat(",
    );
}

/// A String-valued call at a `str` global reaches it through the view wrapper.
#[test]
fn should_wrap_a_string_call_at_a_str_global() {
    let source = r#"module spec.mii.impl.strviewcall;

import { stringOf } from std.text;

let s: str = stringOf("abc");

func main(): i32 {
    return i32(len(s)) - 3;
}
"#;
    let emitted = emit_host("strviewcall", source);
    assert_contains(
        "strviewcall",
        &emitted,
        "cl_spec_mii_impl_strviewcall_s = cl_string_view(cl_std_text_stringOf(",
    );
}

/// A qualified field `.len` folds to the field's declared extent.
#[test]
fn should_fold_a_field_len_in_an_initializer() {
    let source = r#"module spec.mii.impl.foldlen;

struct BoxB { arr: i32[2]; }

let b: BoxB = BoxB { arr: [1, 2] };
let n: usize = b.arr.len();

func main(): i32 {
    return i32(n) - 2;
}
"#;
    let emitted = emit_host("foldlen", source);
    assert_contains("foldlen", &emitted, "cl_spec_mii_impl_foldlen_n = 2u;");
}

/// A literal receiver's fold materializes nothing.
///
/// The extent is a structural property, so the initializer emits the folded
/// constant and no receiver stores at all — exactly as the body's fold
/// drops them.
#[test]
fn should_fold_a_literal_receiver_without_receiver_stores() {
    let source = r#"module spec.mii.impl.literalfold;

struct BoxA { arr: i32[2]; tag: i32; }

let n: usize = BoxA { arr: [1, 2], tag: 3 }.arr.len();

func main(): i32 {
    return i32(n) - 2;
}
"#;
    let emitted = emit_host("literalfold", source);
    assert_contains("literalfold", &emitted, "cl_spec_mii_impl_literalfold_n = 2u;");
    assert_eq!(
        count(&emitted, "__cl_itmp"),
        0,
        "literalfold: the fold must not materialize the receiver"
    );
}

/// A free `len` of a literal receiver folds without materializing it.
///
/// Both spellings fold through one rule: the fixed-array extent is a
/// structural property, so the initializer emits the constant and no
/// receiver stores.
#[test]
fn should_fold_a_free_len_of_a_literal_receiver() {
    let source = r#"module spec.mii.impl.freelen;

struct BoxA { arr: i32[2]; tag: i32; }

let n: usize = len(BoxA { arr: [1, 2], tag: 3 }.arr);

func main(): i32 {
    return i32(n) - 2;
}
"#;
    let emitted = emit_host("freelen", source);
    assert_contains("freelen", &emitted, "cl_spec_mii_impl_freelen_n = 2u;");
    assert_eq!(
        count(&emitted, "__cl_itmp"),
        0,
        "freelen: the fold must not materialize the receiver"
    );
}

/// An owned member projection binds its temporary and releases it.
///
/// The call result binds into an init local, the projection reads it, and the
/// release pass frees the owned member at the init function's end.
#[test]
fn should_release_a_member_projection_temporary() {
    let source = r#"module spec.mii.impl.memberrelease;

import { String, stringOf } from std.text;

struct Box { count: i32; name: String; }

func mkBox(): Box {
    return Box { count: 3, name: stringOf("n") };
}

let g: i32 = mkBox().count;

func main(): i32 {
    return g - 3;
}
"#;
    let emitted = emit_host("memberrelease", source);
    assert_contains("memberrelease", &emitted, "ClBox __cl_tmp0 = {0};");
    assert_contains(
        "memberrelease",
        &emitted,
        "__cl_tmp0 = cl_spec_mii_impl_memberrelease_mkBox();",
    );
    assert_contains(
        "memberrelease",
        &emitted,
        "cl_spec_mii_impl_memberrelease_g = __cl_tmp0.count;",
    );
    let after_store = emitted
        .split("cl_spec_mii_impl_memberrelease_g = __cl_tmp0.count;")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the member store is emitted inside the init function");
    assert!(
        after_store.contains("if (__cl_tmp0.name) { FreeString(__cl_tmp0.name); }")
            && after_store.contains("__cl_tmp0.name = NULL;"),
        "memberrelease: the projected root's owned field is freed after the store:\n{after_store}"
    );
}

/// An owned element projection releases both element owners.
#[test]
fn should_release_an_element_projection_temporary() {
    let source = r#"module spec.mii.impl.elementrelease;

import { String, stringOf } from std.text;

func two(): String[2] {
    return [stringOf("a"), stringOf("bb")];
}

let g: usize = len(two()[0]);

func main(): i32 {
    return i32(g) - 1;
}
"#;
    let emitted = emit_host("elementrelease", source);
    assert_contains("elementrelease", &emitted, "ClString __cl_tmp0[2] = {0};");
    assert_contains(
        "elementrelease",
        &emitted,
        "cl_spec_mii_impl_elementrelease_two(__cl_call);",
    );
    assert_contains(
        "elementrelease",
        &emitted,
        "memcpy(&(__cl_tmp0), &(__cl_call), sizeof(__cl_tmp0));",
    );
    assert_contains(
        "elementrelease",
        &emitted,
        "__cl_tmp1 = __cl_tmp0[0];",
    );
    assert_contains(
        "elementrelease",
        &emitted,
        "cl_spec_mii_impl_elementrelease_g = (cl_string_view(__cl_tmp1)).len;",
    );
    let after_store = emitted
        .split("cl_spec_mii_impl_elementrelease_g = (cl_string_view(__cl_tmp1)).len;")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the element store is emitted inside the init function");
    assert!(
        after_store.contains("if (__cl_tmp0[0]) { FreeString(__cl_tmp0[0]); }")
            && after_store.contains("if (__cl_tmp0[1]) { FreeString(__cl_tmp0[1]); }"),
        "elementrelease: both element owners release after the store:\n{after_store}"
    );
}

/// A conditional arm's owned value binds under its guard and releases.
///
/// Only the chosen arm stores, and the releases run in reverse creation
/// order with a null guard, so the untaken arm's zero local frees nothing.
#[test]
fn should_release_a_guarded_arm_temporary() {
    let source = r#"module spec.mii.impl.armrelease;

import { stringOf } from std.text;

let c: bool = true;
let g: i32 = i32(len(c ? stringOf("a") : stringOf("bb")));

func main(): i32 {
    return g - 1;
}
"#;
    let emitted = emit_host("armrelease", source);
    assert_contains(
        "armrelease",
        &emitted,
        "if (cl_spec_mii_impl_armrelease_c) {",
    );
    assert_contains(
        "armrelease",
        &emitted,
        "__cl_owned0 = cl_std_text_stringOf(cl_str(\"a\"));",
    );
    assert_contains(
        "armrelease",
        &emitted,
        "__cl_owned0 = cl_std_text_stringOf(cl_str(\"bb\"));",
    );
    let after_store = emitted
        .split("cl_spec_mii_impl_armrelease_g = (i32)((cl_string_view(__cl_owned0)).len);")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the arm store is emitted inside the init function");
    assert!(
        after_store.contains("if (__cl_owned0) { FreeString(__cl_owned0); }")
            && after_store.contains("__cl_owned0 = NULL;"),
        "armrelease: the chosen arm's owner releases once after the store:\n{after_store}"
    );
}

/// A lend argument's owned temporary binds and releases after the call.
#[test]
fn should_release_a_lend_argument_temporary() {
    let source = r#"module spec.mii.impl.argrelease;

import { String, stringOf } from std.text;

func first(xs: String): i32 {
    return i32(len(xs));
}

let g: i32 = first(stringOf("abc"));

func main(): i32 {
    return g - 3;
}
"#;
    let emitted = emit_host("argrelease", source);
    assert_contains(
        "argrelease",
        &emitted,
        "ClString __cl_owned0 = NULL;",
    );
    assert_contains(
        "argrelease",
        &emitted,
        "__cl_owned0 = cl_std_text_stringOf(cl_str(\"abc\"));",
    );
    assert_contains(
        "argrelease",
        &emitted,
        "cl_spec_mii_impl_argrelease_g = cl_spec_mii_impl_argrelease_first(__cl_owned0);",
    );
    let after_call = emitted
        .split("cl_spec_mii_impl_argrelease_g = cl_spec_mii_impl_argrelease_first(__cl_owned0);")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the lend call is emitted inside the init function");
    assert!(
        after_call.contains("if (__cl_owned0) { FreeString(__cl_owned0); }")
            && after_call.contains("__cl_owned0 = NULL;"),
        "argrelease: the owned temporary is released after the call:\n{after_call}"
    );
}

/// A `take` argument's temporary does not release.
///
/// The callee consumes and frees the value, so the init function leaves its
/// local unreleased — a release here would double-free.
#[test]
fn should_not_release_a_take_argument_temporary() {
    let source = r#"module spec.mii.impl.takearg;

import { String, stringOf } from std.text;

func consume(take xs: String): i32 {
    return i32(len(xs));
}

let g: i32 = consume(stringOf("abc"));

func main(): i32 {
    return g - 3;
}
"#;
    let emitted = emit_host("takearg", source);
    assert_contains(
        "takearg",
        &emitted,
        "__cl_tmp0 = cl_std_text_stringOf(cl_str(\"abc\"));",
    );
    assert_contains(
        "takearg",
        &emitted,
        "__cl_tmp1 = cl_spec_mii_impl_takearg_consume(__cl_tmp0);",
    );
    assert_contains("takearg", &emitted, "__cl_tmp0 = NULL;");
    assert_eq!(
        count(&emitted, "__cl_itmp"),
        0,
        "takearg: a consumed argument binds no init local, so nothing releases it"
    );
    let after_call = emitted
        .split("__cl_tmp1 = cl_spec_mii_impl_takearg_consume(__cl_tmp0);")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the take call is emitted inside the init function");
    assert!(
        !after_call.contains("FreeString("),
        "takearg: the initializer does not release the consumed argument:\n{after_call}"
    );
}

/// A body `sizeof` of a written slice type emits its typedef and use.
///
/// The written type argument joins the typedef set exactly as a value
/// position would, so the slice struct is defined before the function that
/// measures it.
#[test]
fn should_define_a_body_slice_type_argument_typedef() {
    let source = r#"module spec.mii.impl.bodyslice;

func size(): usize {
    let n: usize = sizeof(i32[]);
    return n;
}

func main(): i32 {
    if (size() >= 8) {
        return 0;
    }
    return 1;
}
"#;
    let emitted = emit_host("bodyslice", source);
    assert_contains(
        "bodyslice",
        &emitted,
        "typedef struct { i32 *ptr; usize len; } ClSlice_i32;",
    );
    assert_contains("bodyslice", &emitted, "n = (usize)sizeof(ClSlice_i32);");
}

/// A written slice type argument in a store index emits its typedef.
///
/// The store's run-time index carries the written type's `sizeof`, so the
/// typedef is defined before the function that stores through it.
#[test]
fn should_define_a_store_index_slice_type_argument_typedef() {
    let source = r#"module spec.mii.impl.storeslice;

let position: usize = 0;

func main(): i32 {
    let xs: i32[4] = [1, 2, 3, 4];
    xs[position + sizeof(i32[]) - sizeof(i32[])] = 9;
    return xs[0] - 9;
}
"#;
    let emitted = emit_host("storeslice", source);
    assert_contains(
        "storeslice",
        &emitted,
        "typedef struct { i32 *ptr; usize len; } ClSlice_i32;",
    );
    assert_contains(
        "storeslice",
        &emitted,
        "__cl_tmp0 = ((cl_spec_mii_impl_storeslice_position + (usize)sizeof(ClSlice_i32)) - (usize)sizeof(ClSlice_i32));",
    );
}

/// The expression-callee initializer spellings and their func-value control.
///
/// `mk()` returns a func value and `c ? addOne : addOne` selects one, so the
/// two calls go through a value the emitted C must carry; the func-typed
/// global `f` is the plain-receiver control.
const EXPR_CALLEE_SOURCE: &str = r#"module spec.mii.impl.exprcallee;

func addOne(a: i32): i32 {
    return a + 1;
}

func mk(): func(i32): i32 {
    return addOne;
}

let c: bool = true;
let f: func(i32): i32 = addOne;
let h: i32 = mk()(5);
let j: i32 = (c ? addOne : addOne)(5);
let k: i32 = f(5);

func main(): i32 {
    return (h - 6) + (j - 6) + (k - 6);
}
"#;

/// An expression callee in an initializer is the call's callable value.
///
/// A call-result callee and a conditional over func values both lower to the
/// call's receiver, so the emitted C calls the value the callee produced
/// instead of collapsing the call into its arguments; the func-typed global
/// beside them keeps the plain receiver spelling.
#[test]
fn should_call_an_expression_callee_in_an_initializer() {
    let emitted = emit_host("exprcallee", EXPR_CALLEE_SOURCE);
    assert_contains(
        "exprcallee",
        &emitted,
        "i32 (*__cl_tmp0)(i32) = NULL;",
    );
    assert_contains(
        "exprcallee",
        &emitted,
        "__cl_tmp0 = cl_spec_mii_impl_exprcallee_mk();",
    );
    assert_contains(
        "exprcallee",
        &emitted,
        "cl_spec_mii_impl_exprcallee_h = (__cl_tmp0)(5);",
    );
    assert_contains(
        "exprcallee",
        &emitted,
        "cl_spec_mii_impl_exprcallee_j = ((cl_spec_mii_impl_exprcallee_c ? cl_spec_mii_impl_exprcallee_addOne : cl_spec_mii_impl_exprcallee_addOne))(5);",
    );
    assert_contains(
        "exprcallee",
        &emitted,
        "cl_spec_mii_impl_exprcallee_k = cl_spec_mii_impl_exprcallee_f(5);",
    );
    assert_eq!(
        count(&emitted, " = (5);"),
        0,
        "exprcallee: a collapsed call must not store its bare argument"
    );
}

/// An inferred generic initializer call reaches the keyed instance.
///
/// The inferred spelling derives its type arguments from the checked argument
/// types, so the call spells the same keyed symbol the explicit control does
/// and the declaration carries exactly one instance; the plain module symbol
/// must not appear.
#[test]
fn should_key_an_inferred_generic_initializer_call() {
    let source = r#"module spec.mii.impl.infergeneric;

func pick<T>(a: T, b: T): T {
    return a;
}

let g: i32 = pick(1, 2);
let h: i32 = pick<i32>(3, 4);

func main(): i32 {
    return (g - 1) + (h - 3);
}
"#;
    let emitted = emit_host("infergeneric", source);
    assert_contains(
        "infergeneric",
        &emitted,
        "static i32 cl_pick__i32(i32 a, i32 b);",
    );
    assert_contains(
        "infergeneric",
        &emitted,
        "cl_spec_mii_impl_infergeneric_g = cl_pick__i32(1, 2);",
    );
    assert_contains(
        "infergeneric",
        &emitted,
        "cl_spec_mii_impl_infergeneric_h = cl_pick__i32(3, 4);",
    );
    assert_eq!(
        count(&emitted, "static i32 cl_pick__i32(i32 a, i32 b)\n{"),
        1,
        "infergeneric: the instance must declare once"
    );
    assert_eq!(
        count(&emitted, "cl_spec_mii_impl_infergeneric_pick("),
        0,
        "infergeneric: the plain module symbol must not be emitted"
    );
}

/// The inferred view-builder initializer call spells its keyed instance.
///
/// The slice argument's element type keys the builder, the typed temporary
/// carries the keyed slice, and the explicit spelling beside it shares the
/// instance; the plain view-builder symbol must not appear.
#[test]
fn should_key_an_inferred_view_builder_initializer_call() {
    let source = r#"module spec.mii.impl.inferview;

import { slice } from std.mem;

func mkXs(): i32[4] {
    return [1, 2, 3, 4];
}

func viewOf<T>(v: T[]): T[] {
    return v;
}

let e: i32 = viewOf(slice(mkXs(), 0, 4))[1];
let f: i32 = viewOf<i32>(slice(mkXs(), 0, 4))[2];

func main(): i32 {
    return (e - 2) + (f - 3);
}
"#;
    let emitted = emit_host("inferview", source);
    assert_contains(
        "inferview",
        &emitted,
        "static ClSlice_i32 cl_viewOf__i32(ClSlice_i32 v);",
    );
    assert_contains("inferview", &emitted, "ClSlice_i32 __cl_tmp1 = {0};");
    assert_contains(
        "inferview",
        &emitted,
        "cl_spec_mii_impl_inferview_mkXs(__cl_call);",
    );
    assert_contains(
        "inferview",
        &emitted,
        "__cl_tmp2 = ((ClSlice_i32){ (__cl_tmp0) + (0), (usize)((4) - (0)) });",
    );
    assert_contains(
        "inferview",
        &emitted,
        "__cl_tmp1 = cl_viewOf__i32(__cl_tmp2);",
    );
    assert_eq!(
        count(&emitted, "cl_spec_mii_impl_inferview_viewOf("),
        0,
        "inferview: the plain view-builder symbol must not be emitted"
    );
}

/// The guarded `&&` bind beside its unguarded twin.
const GUARD_BIND_SOURCE: &str = r#"module spec.mii.impl.guardbind;

import { String, stringOf, bytes } from std.text;

let yes: bool = true;

func firstByte(s: String): u8 {
    return bytes(s)[0];
}

let hit: bool = yes && (firstByte(stringOf("ab")) == 97);
let plain: bool = firstByte(stringOf("ab")) == 97;

func main(): i32 {
    if (hit && plain) {
        return 0;
    }
    return 1;
}
"#;

/// A guarded owned bind releases once, after its initializer's store.
///
/// The `&&` decision stores once, and the right side's owned temporary is
/// declared empty beside the initializer's other owners and filled under the
/// decision, so it releases with them after the global is stored: once, and
/// null-guarded for the untaken path. The unguarded bind beside it releases
/// after its own store.
#[test]
fn should_release_a_guarded_initializer_bind_once_after_its_store() {
    let emitted = emit_host("guardbind", GUARD_BIND_SOURCE);
    assert_contains(
        "guardbind",
        &emitted,
        "__cl_tmp0 = cl_spec_mii_impl_guardbind_yes;",
    );
    assert_contains(
        "guardbind",
        &emitted,
        "if (__cl_tmp0) {",
    );
    assert_contains(
        "guardbind",
        &emitted,
        "__cl_owned0 = cl_std_text_stringOf(cl_str(\"ab\"))",
    );
    assert_contains(
        "guardbind",
        &emitted,
        "__cl_owned1 = cl_std_text_stringOf(cl_str(\"ab\"));",
    );
    assert_contains(
        "guardbind",
        &emitted,
        "__cl_tmp2 = cl_spec_mii_impl_guardbind_firstByte(__cl_owned0);",
    );
    assert_contains(
        "guardbind",
        &emitted,
        "__cl_tmp1 = (__cl_tmp2 == 97);",
    );
    assert_contains(
        "guardbind",
        &emitted,
        "cl_spec_mii_impl_guardbind_hit = __cl_tmp1;",
    );
    let guard_store = "cl_spec_mii_impl_guardbind_hit = __cl_tmp1;";
    let after_hit = emitted
        .split(guard_store)
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the hit initializer is emitted inside the init function");
    assert!(
        after_hit.contains("if (__cl_owned0) { FreeString(__cl_owned0); }")
            && after_hit.contains("if (__cl_owned1) { FreeString(__cl_owned1); }"),
        "guardbind: both owned temporaries release after their stores:\n{after_hit}"
    );
}

/// A nullable view conditional builds each arm's own view.
///
/// The module initializer wraps the owned arm and gives the null arm the zero
/// view; the body binds the owned handle into an init-scope owner first and
/// guards its store the same way, so the null arm never reaches the view
/// constructor. The whole-value wrapper must appear in neither program.
#[test]
fn should_build_a_nullable_view_conditional_per_arm() {
    let module_source = r#"module spec.mii.impl.viewarm;

import { stringOf } from std.text;

let c: bool = false;
let s: str? = c ? stringOf("abc") : null;

func main(): i32 {
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}
"#;
    let module_emitted = emit_host("viewarm", module_source);
    assert_contains(
        "viewarm",
        &module_emitted,
        "__cl_tmp0 = cl_std_text_stringOf(cl_str(\"abc\"));",
    );
    assert_contains(
        "viewarm",
        &module_emitted,
        "cl_spec_mii_impl_viewarm_s = (__cl_tmp0 ? cl_string_view(__cl_tmp0) : cl_zero_ClStr());",
    );
    assert_eq!(
        count(&module_emitted, "cl_string_view(("),
        0,
        "viewarm: the whole-conditional view wrapper must not be emitted"
    );
    let body_source = r#"module spec.mii.impl.viewarmbody;

import { stringOf } from std.text;

func code(c: bool): i32 {
    let s: str? = c ? stringOf("abc") : null;
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}

func main(): i32 {
    return code(false);
}
"#;
    let body_emitted = emit_host("viewarmbody", body_source);
    assert_contains(
        "viewarmbody",
        &body_emitted,
        "s = (__cl_owned0 ? cl_string_view(__cl_owned0) : cl_zero_ClStr());",
    );
    assert_eq!(
        count(&body_emitted, "cl_string_view(("),
        0,
        "viewarmbody: the whole-conditional view wrapper must not be emitted"
    );
}

/// The resolved-call and guarded-bind programs re-emit byte-identically.
///
/// Both programs re-emit from one source path so their `#line` facts agree,
/// and the re-emitted text keeps the receiver-call and in-block release
/// shapes.
#[test]
fn should_re_emit_the_resolved_call_and_guard_programs_byte_identically() {
    for (tag, source, shape) in [
        (
            "exprcallee",
            EXPR_CALLEE_SOURCE,
            "cl_spec_mii_impl_exprcallee_h = (__cl_tmp0)(5);",
        ),
        (
            "guardbind",
            GUARD_BIND_SOURCE,
            "if (__cl_owned0) { FreeString(__cl_owned0); }",
        ),
    ] {
        let (first, second) = emit_twice(tag, source);
        assert!(
            first == second,
            "{tag}: the two emissions differ; first:\n{first}\nsecond:\n{second}"
        );
        assert_contains(tag, &first, shape);
    }
}

/// A receiver-bound generic dot call keys the receiver's type.
///
/// `xs.mergeBox(yi, zj)` passes `xs` as the call's argument position zero, so
/// the inferred instance binds `A` from the receiver instead of shifting the
/// written arguments into its place; the receiver-blind key must not appear.
/// The nullable-slice twin is the spurious-instance guard: `value.prep(...)`
/// keys `T` from its receiver, so no dead `slice`-keyed instance is recorded.
#[test]
fn should_key_a_receiver_bound_generic_dot_call() {
    let source = r#"module spec.mii.impl.recvkey;

struct Box<T> { tag: i32; }

func mergeBox<A, B>(take self: Box<A>, take x: Box<B>, take y: Box<B>): i32 {
    return x.tag + y.tag;
}

let xs: Box<str> = Box<str> { tag: 1 };
let yi: Box<i32> = Box<i32> { tag: 2 };
let zj: Box<i32> = Box<i32> { tag: 3 };
let r: i32 = xs.mergeBox(yi, zj);

func main(): i32 {
    return r - 5;
}
"#;
    let emitted = emit_host("recvkey", source);
    assert_contains(
        "recvkey",
        &emitted,
        "static i32 cl_mergeBox__str_i32(ClBox__str self, ClBox__i32 x, ClBox__i32 y);",
    );
    assert_contains(
        "recvkey",
        &emitted,
        "cl_spec_mii_impl_recvkey_r = cl_mergeBox__str_i32(cl_spec_mii_impl_recvkey_xs, cl_spec_mii_impl_recvkey_yi, cl_spec_mii_impl_recvkey_zj);",
    );
    assert_eq!(
        count(&emitted, "cl_mergeBox__i32_i32"),
        0,
        "recvkey: the receiver-blind instance key must not be emitted"
    );

    let guard = r#"module spec.mii.impl.recvguard;

func prep<T>(take v: T, borrow slot: T[]?): void {
    slot = null;
}

func main(): i32 {
    let value: i32 = 1;
    let xs: i32[]? = null;
    value.prep(borrow xs);
    return 0;
}
"#;
    let emitted = emit_host("recvguard", guard);
    assert_contains(
        "recvguard",
        &emitted,
        "static void cl_prep__i32(i32 v, ClSlice_i32 *slot);",
    );
    assert_eq!(
        count(&emitted, "__slice_i32Q"),
        0,
        "recvguard: a shifted argument must not key a dead slice instance"
    );
}

// ===== The whole-type measurement =====

/// A fixed-array `sizeof` spells the whole C array type.
///
/// The intrinsic renders the base type with every extent, so the C compiler
/// measures the whole type; the declarator spelling folds a fixed array to its
/// element, which would measure one element (red at the phase base: the
/// emission read `sizeof(i32)` for both operands).
#[test]
fn should_measure_the_whole_fixed_array_type() {
    let source = r#"module spec.miiimpl.arraysize;

let wholeSize: usize = sizeof(i32[2]);

func main(): i32 {
    let n: usize = sizeof(i32[2]);
    let m: usize = sizeof(i32[2][3]);
    let p: usize = sizeof(i32);
    return i32(wholeSize - 8) + i32(n - 8) + i32(m - 24) + i32(p - 4);
}
"#;
    let emitted = emit_host("arraysize", source);
    assert_contains(
        "arraysize",
        &emitted,
        "cl_spec_miiimpl_arraysize_wholeSize = (usize)sizeof(i32[2]);",
    );
    assert_contains("arraysize", &emitted, "n = (usize)sizeof(i32[2]);");
    assert_contains("arraysize", &emitted, "m = (usize)sizeof(i32[2][3]);");
    // The scalar operand keeps the element spelling: the scalar control.
    assert_contains("arraysize", &emitted, "p = (usize)sizeof(i32);");
    assert_eq!(
        count(&emitted, "sizeof(i32[2])"),
        2,
        "arraysize: the whole type must be spelled for both fixed-array operands"
    );
}

/// The scalar, struct, and view measurements stay unchanged.
///
/// `sizeof(S)` is the struct's size and the omitted-extent operand keeps its
/// slice typedef, exactly as the `str` view does; both readings are the type
/// spellings the declarator path produces.
#[test]
fn should_keep_the_scalar_struct_and_view_measurements_unchanged() {
    let source = r#"module spec.miiimpl.arraysizeview;

struct S {
    a: i32;
    b: i32;
}

func main(): i32 {
    let q: usize = sizeof(S);
    let r: usize = sizeof(i32[]);
    let s: usize = sizeof(str);
    return i32(q - 8) + i32(r - s);
}
"#;
    let emitted = emit_host("arraysizeview", source);
    assert_contains("arraysizeview", &emitted, "q = (usize)sizeof(ClS);");
    assert_contains("arraysizeview", &emitted, "r = (usize)sizeof(ClSlice_i32);");
    assert_contains("arraysizeview", &emitted, "s = (usize)sizeof(ClStr);");
}

/// The whole-type measurement re-emits identically.
#[test]
fn should_re_emit_the_whole_type_measurement_identically() {
    let source = r#"module spec.miiimpl.arraysize;

let wholeSize: usize = sizeof(i32[2]);

func main(): i32 {
    let n: usize = sizeof(i32[2]);
    let m: usize = sizeof(i32[2][3]);
    let p: usize = sizeof(i32);
    return i32(wholeSize - 8) + i32(n - 8) + i32(m - 24) + i32(p - 4);
}
"#;
    let (first, second) = emit_twice("reemitarraysize", source);
    assert_eq!(
        first, second,
        "reemitarraysize: the program re-emitted differently"
    );
    assert_contains("reemitarraysize", &first, "n = (usize)sizeof(i32[2]);");
}

/// A function-pointer array `sizeof` spells the extents inside the pointer.
///
/// The C declarator for a function-pointer element keeps the array extent
/// inside the pointer's parentheses — `i32 (*[2])(i32)` — because the
/// element's own text followed by an extent would declare a function
/// returning an array. The single function pointer keeps its own declarator.
/// (Red at the phase base: the emission spelled `i32 (*)(i32)[2]`, which the
/// C compiler rejects.)
#[test]
fn should_spell_the_function_pointer_array_measure() {
    let source = r#"module spec.miiimpl.fparraysize;

func main(): i32 {
    let n: usize = sizeof((func(i32): i32)[2]);
    let m: usize = sizeof(func(i32): i32);
    return i32(n - 16) + i32(m - 8);
}
"#;
    let emitted = emit_host("fparraysize", source);
    assert_contains("fparraysize", &emitted, "n = (usize)sizeof(i32 (*[2])(i32));");
    assert_contains("fparraysize", &emitted, "m = (usize)sizeof(i32 (*)(i32));");
}

// ===== The nullable-view arms and initializer view stores =====

/// The conditional-argument program the argument pins share.
const NULLGUARD_ARGUMENT: &str = r#"module spec.miiimpl.nullguardarg;

import { String, stringOf } from std.text;

func size(c: bool, s: str?): i32 {
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}

func main(): i32 {
    return (size(false, false ? stringOf("abc") : null) - 9) + (size(true, true ? stringOf("abc") : null) - 3);
}
"#;

/// The member-projection program the member pins share.
const NULLGUARD_MEMBER: &str = r#"module spec.miiimpl.nullguardmember;

import { String, stringOf } from std.text;

struct Box { name: String?; other: String?; }

func mkBox(has: bool): Box {
    if (has) {
        return Box { name: stringOf("ab"), other: null };
    }
    return Box { name: null, other: stringOf("cd") };
}

let s: str? = mkBox(true).name;
let t: str? = mkBox(false).name;

func main(): i32 {
    if (t != null) {
        return 2;
    }
    if (s == null) {
        return 3;
    }
    return i32(len(s)) - 2;
}
"#;

/// A nullable owned call arm in an initializer widens under its guard.
///
/// The arm is a `String?` call result, so the conditional binds into an init
/// local and the store tests the local before the view construction; the
/// unguarded widening of the call is gone (red at the phase base: the store
/// widened the call directly through `cl_string_view` and the null selection
/// segfaulted).
#[test]
fn should_widen_a_nullable_call_arm_under_its_guard() {
    let source = r#"module spec.miiimpl.nullguardcall;

import { String, stringOf } from std.text;

let c: bool = true;
let d: bool = false;

func maybe(): String? {
    if (d) {
        return stringOf("abc");
    }
    return null;
}

let s: str? = c ? maybe() : stringOf("xy");

func main(): i32 {
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}
"#;
    let emitted = emit_host("nullguardcall", source);
    assert_contains(
        "nullguardcall",
        &emitted,
        "__cl_tmp0 = cl_spec_miiimpl_nullguardcall_maybe();",
    );
    assert_contains(
        "nullguardcall",
        &emitted,
        "__cl_tmp0 = cl_std_text_stringOf(cl_str(\"xy\"));",
    );
    assert_contains(
        "nullguardcall",
        &emitted,
        "cl_spec_miiimpl_nullguardcall_s = (__cl_tmp0 ? cl_string_view(__cl_tmp0) : cl_zero_ClStr());",
    );
    assert!(
        !emitted.contains("cl_string_view(cl_spec_miiimpl_nullguardcall_maybe())"),
        "nullguardcall: the nullable call arm must not widen unguarded; emitted C:\n{emitted}"
    );
}

/// A nullable owned place arm widens under its guard.
///
/// The `String?` parameter arm tests its own place and selects the zero view;
/// the non-nullable owned arm beside it keeps its plain widening (red at the
/// phase base: the arm widened the place directly through `cl_string_view`).
#[test]
fn should_widen_a_nullable_place_arm_under_its_guard() {
    let source = r#"module spec.miiimpl.nullguardplace;

import { String, stringOf } from std.text;

func code(c: bool, p: String?): i32 {
    let s: str? = c ? p : stringOf("xy");
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}

func main(): i32 {
    let q: String? = null;
    return (code(true, q) - 9) + (code(false, q) - 2);
}
"#;
    let emitted = emit_host("nullguardplace", source);
    assert_contains(
        "nullguardplace",
        &emitted,
        "s = (__cl_tmp0 ? (p ? cl_string_view(p) : cl_zero_ClStr()) : cl_string_view(__cl_owned0));",
    );
    assert!(
        !emitted.contains("? cl_string_view(p) : cl_string_view(__cl_owned0)"),
        "nullguardplace: the nullable place arm must not widen unguarded; emitted C:\n{emitted}"
    );
}

/// A nullable conditional argument widens under its guard.
///
/// Each language argument carries the parameter's null guard, so a null
/// selection passes the zero view (red at the phase base: the argument widened
/// the owned temporary directly through `cl_string_view`).
#[test]
fn should_widen_a_nullable_conditional_argument_under_its_guard() {
    let emitted = emit_host("nullguardarg", NULLGUARD_ARGUMENT);
    assert_eq!(
        count(&emitted, "? cl_string_view(__cl_owned"),
        2,
        "nullguardarg: both arguments must test their own temporary; emitted C:\n{emitted}"
    );
    assert_contains(
        "nullguardarg",
        &emitted,
        "(__cl_owned0 ? cl_string_view(__cl_owned0) : cl_zero_ClStr())",
    );
    assert_contains(
        "nullguardarg",
        &emitted,
        "(__cl_owned1 ? cl_string_view(__cl_owned1) : cl_zero_ClStr())",
    );
    assert!(
        !emitted.contains("size(0, cl_string_view(__cl_owned0))"),
        "nullguardarg: the null selection must not widen unguarded; emitted C:\n{emitted}"
    );
}

/// An initializer member projection widens under its guard.
///
/// Each `String?` member store tests the projected place and selects the
/// destination's zero view, and the member's move-out still follows its store
/// (red at the phase base: the store widened the member directly through
/// `cl_string_view`, and the null selection segfaulted).
#[test]
fn should_widen_a_nullable_member_projection_under_its_guard() {
    let emitted = emit_host("nullguardmember", NULLGUARD_MEMBER);
    let store = "cl_spec_miiimpl_nullguardmember_t = (__cl_itmp2.name ? cl_string_view(__cl_itmp2.name) : cl_zero_ClStr());";
    assert_contains(
        "nullguardmember",
        &emitted,
        "cl_spec_miiimpl_nullguardmember_s = (__cl_itmp1.name ? cl_string_view(__cl_itmp1.name) : cl_zero_ClStr());",
    );
    assert_contains("nullguardmember", &emitted, store);
    assert!(
        !emitted.contains("= cl_string_view(__cl_itmp2.name)"),
        "nullguardmember: the member must widen through the guard; emitted C:\n{emitted}"
    );
    let store_at = emitted
        .find(store)
        .expect("nullguardmember: the guarded store is missing");
    let after_store = emitted
        .get(store_at..)
        .expect("the guarded store offset is inside the emitted C");
    let move_out_at = after_store
        .find("__cl_itmp2.name = NULL;")
        .map(|offset| store_at + offset)
        .expect("nullguardmember: the member move-out is missing after its store");
    assert!(
        move_out_at > store_at,
        "nullguardmember: the member move-out must follow its store; emitted C:\n{emitted}"
    );
}

/// The non-nullable arm and the body twin keep their spelling.
///
/// A non-nullable place arm keeps the plain widening, and the body store of
/// the same conditional keeps its owner temporary and guard exactly as before
/// the phase (green controls at the phase base).
#[test]
fn should_keep_the_non_null_view_controls_unchanged() {
    let source = r#"module spec.miiimpl.nullguardctl;

import { String, stringOf } from std.text;

func maybe(c: bool): String? {
    if (c) {
        return stringOf("abc");
    }
    return null;
}

func body(c: bool): i32 {
    let s: str? = c ? maybe(c) : stringOf("xy");
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}

func plain(c: bool): i32 {
    let p: String = stringOf("ab");
    let s: str? = c ? p : null;
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}

func main(): i32 {
    return (body(true) - 3) + (body(false) - 9) + (plain(false) - 9) + (plain(true) - 2);
}
"#;
    let emitted = emit_host("nullguardctl", source);
    assert_contains(
        "nullguardctl",
        &emitted,
        "s = (__cl_owned0 ? cl_string_view(__cl_owned0) : cl_zero_ClStr());",
    );
    assert_contains(
        "nullguardctl",
        &emitted,
        "s = (c ? cl_string_view(p) : cl_zero_ClStr());",
    );
    assert!(
        !emitted.contains("(p ? cl_string_view(p)"),
        "nullguardctl: a non-nullable arm must not gain a guard; emitted C:\n{emitted}"
    );
}

/// The guarded view stores re-emit identically.
#[test]
fn should_re_emit_the_guarded_view_stores_identically() {
    let (first, second) = emit_twice("reemitnullguardarg", NULLGUARD_ARGUMENT);
    assert_eq!(
        first, second,
        "reemitnullguardarg: the program re-emitted differently"
    );
    assert_contains(
        "reemitnullguardarg",
        &first,
        "(__cl_owned0 ? cl_string_view(__cl_owned0) : cl_zero_ClStr())",
    );

    let (first, second) = emit_twice("reemitnullguardmember", NULLGUARD_MEMBER);
    assert_eq!(
        first, second,
        "reemitnullguardmember: the program re-emitted differently"
    );
    assert_contains(
        "reemitnullguardmember",
        &first,
        "(__cl_itmp1.name ? cl_string_view(__cl_itmp1.name) : cl_zero_ClStr())",
    );
}

/// A fresh-rooted member arm binds its root once and reads the bound place.
///
/// The arm projects a member out of a fresh call result, so the root binds
/// under the arm's guard, the view reads the bound member place, and the
/// member empties after the store (red at the phase base: the guard read the
/// arm twice, so the call ran twice).
#[test]
fn should_bind_a_fresh_member_root_under_its_arm_guard() {
    let source = r#"module spec.miiimpl.nullguardmemberarm;

import { String, stringOf } from std.text;

struct Box { name: String?; other: String?; }

let count: i32 = 0;

func mkBox(has: bool): Box {
    count = count + 1;
    if (has) {
        return Box { name: stringOf("ab"), other: stringOf("zz") };
    }
    return Box { name: null, other: stringOf("cd") };
}

let c: bool = true;
let s: str? = c ? mkBox(true).name : stringOf("xy");

func main(): i32 {
    if (count != 1) {
        return 5;
    }
    if (s == null) {
        return 9;
    }
    return i32(len(s)) - 2;
}
"#;
    let emitted = emit_host("nullguardmemberarm", source);
    assert_contains(
        "nullguardmemberarm",
        &emitted,
        "bool __cl_tmp0 = 0;",
    );
    assert_contains(
        "nullguardmemberarm",
        &emitted,
        "__cl_tmp0 = cl_spec_miiimpl_nullguardmemberarm_c;",
    );
    assert_contains(
        "nullguardmemberarm",
        &emitted,
        "if (__cl_tmp0) {",
    );
    assert_contains(
        "nullguardmemberarm",
        &emitted,
        "__cl_tmp1 = cl_spec_miiimpl_nullguardmemberarm_mkBox(1);",
    );
    assert_contains(
        "nullguardmemberarm",
        &emitted,
        "__cl_tmp2 = __cl_tmp1.name;",
    );
    assert_contains(
        "nullguardmemberarm",
        &emitted,
        "__cl_tmp1.name = NULL;",
    );
    assert_contains(
        "nullguardmemberarm",
        &emitted,
        "cl_spec_miiimpl_nullguardmemberarm_s = (__cl_tmp3 ? cl_string_view(__cl_tmp3) : cl_zero_ClStr());",
    );
    assert!(
        !emitted.contains("cl_string_view(cl_spec_miiimpl_nullguardmemberarm_mkBox(1).name)"),
        "nullguardmemberarm: the arm must not re-call the root; emitted C:\n{emitted}"
    );
    let after_store = emitted
        .split("cl_spec_miiimpl_nullguardmemberarm_s = (__cl_tmp3 ? cl_string_view(__cl_tmp3) : cl_zero_ClStr());")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the member-arm store is emitted inside the init function");
    assert!(
        after_store.contains("if (__cl_tmp1.other) { FreeString(__cl_tmp1.other); }"),
        "nullguardmemberarm: the root's un-moved fields release after the store:\n{after_store}"
    );
    assert!(
        !after_store.contains("FreeString(__cl_tmp2)") && !after_store.contains("FreeString(__cl_tmp3)"),
        "nullguardmemberarm: the retained view backing is not released:\n{after_store}"
    );
}

/// A typed-nullable else arm binds the conditional and tests the local.
///
/// The conditional's own type takes the then arm's non-nullable type, so the
/// bound local has to carry the nullness the arm selected: the store tests
/// the local before the view construction (red at the phase base: the store
/// widened the local directly and the null selection segfaulted).
#[test]
fn should_guard_a_typed_nullable_else_arm() {
    let source = r#"module spec.miiimpl.nullguardelsearm;

import { String, stringOf } from std.text;

func maybe(c: bool): String? {
    if (c) {
        return stringOf("abc");
    }
    return null;
}

let c: bool = false;
let s: str? = c ? stringOf("xy") : maybe(false);

func main(): i32 {
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}
"#;
    let emitted = emit_host("nullguardelsearm", source);
    assert_contains(
        "nullguardelsearm",
        &emitted,
        "__cl_tmp0 = cl_std_text_stringOf(cl_str(\"xy\"));",
    );
    assert_contains(
        "nullguardelsearm",
        &emitted,
        "__cl_tmp0 = cl_spec_miiimpl_nullguardelsearm_maybe(0);",
    );
    assert_contains(
        "nullguardelsearm",
        &emitted,
        "cl_spec_miiimpl_nullguardelsearm_s = (__cl_tmp0 ? cl_string_view(__cl_tmp0) : cl_zero_ClStr());",
    );
    assert!(
        !emitted.contains("cl_spec_miiimpl_nullguardelsearm_s = cl_string_view(__cl_itmp0);"),
        "nullguardelsearm: the nullable local must widen through the guard; emitted C:\n{emitted}"
    );
}

/// A typed-nullable arm binds in the body store, the argument, and the lambda.
///
/// Each spelling binds the conditional's owner and tests it before the view
/// construction; the non-null arm keeps its plain widening (red at the phase
/// base: every owner widened unguarded and the null selections segfaulted).
#[test]
fn should_guard_a_typed_nullable_arm_in_the_body_spellings() {
    let source = r#"module spec.miiimpl.nullguardbodyarm;

import { String, stringOf } from std.text;

func maybe(c: bool): String? {
    if (c) {
        return stringOf("abc");
    }
    return null;
}

func size(s: str?): i32 {
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}

func code(c: bool): i32 {
    let s: str? = c ? stringOf("xy") : maybe(c);
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}

func probe(c: bool): i32 {
    return size(c ? stringOf("abc") : maybe(c));
}

func main(): i32 {
    let f: func(bool): i32 = (c: bool) => {
        let s: str? = c ? stringOf("xy") : maybe(c);
        if (s == null) {
            return 9;
        }
        return i32(len(s));
    };
    return (code(true) - 2)
        + (code(false) - 9)
        + (probe(true) - 3)
        + (probe(false) - 9)
        + (f(true) - 2)
        + (f(false) - 9);
}
"#;
    let emitted = emit_host("nullguardbodyarm", source);
    assert_eq!(
        count(
            &emitted,
            "s = (__cl_owned0 ? cl_string_view(__cl_owned0) : cl_zero_ClStr());"
        ),
        2,
        "nullguardbodyarm: the body store and the lambda body must test their owner; emitted C:\n{emitted}"
    );
    assert_contains(
        "nullguardbodyarm",
        &emitted,
        "cl_spec_miiimpl_nullguardbodyarm_size((__cl_owned0 ? cl_string_view(__cl_owned0) : cl_zero_ClStr()))",
    );
    assert!(
        !emitted.contains("cl_spec_miiimpl_nullguardbodyarm_size(cl_string_view(__cl_owned"),
        "nullguardbodyarm: the argument must not widen unguarded; emitted C:\n{emitted}"
    );
}

/// A conditional argument in an initializer widens per arm or through its
/// bound local.
///
/// The `i32` destination binds each arm, so the per-arm guard tests the bound
/// arm place; a view destination binds the conditional once and tests the
/// local (red at the phase base: both widened the whole conditional through
/// `cl_string_view` and the null selections segfaulted).
#[test]
fn should_guard_a_conditional_argument_in_an_initializer() {
    let source = r#"module spec.miiimpl.nullguardinitarg;

import { String, stringOf } from std.text;

func maybe(c: bool): String? {
    if (c) {
        return stringOf("abc");
    }
    return null;
}

func size(c: bool, s: str?): i32 {
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}

func pick(s: str?): str? {
    return s;
}

let n: i32 = size(false, false ? stringOf("abc") : null);
let g: str? = pick(false ? stringOf("abc") : maybe(false));

func main(): i32 {
    if (g == null) {
        return 9;
    }
    return (n - 9) + (i32(len(g)) - 3);
}
"#;
    let emitted = emit_host("nullguardinitarg", source);
    assert_contains(
        "nullguardinitarg",
        &emitted,
        "cl_spec_miiimpl_nullguardinitarg_n = cl_spec_miiimpl_nullguardinitarg_size(0, (__cl_owned0 ? cl_string_view(__cl_owned0) : cl_zero_ClStr()));",
    );
    assert_contains(
        "nullguardinitarg",
        &emitted,
        "cl_spec_miiimpl_nullguardinitarg_g = cl_spec_miiimpl_nullguardinitarg_pick((__cl_owned1 ? cl_string_view(__cl_owned1) : cl_zero_ClStr()));",
    );
    assert!(
        !emitted.contains("cl_string_view((__cl_owned"),
        "nullguardinitarg: the conditional must not widen as a whole; emitted C:\n{emitted}"
    );
}

/// A guarded member arm keeps its index fill and traps ahead of the test.
///
/// The arm reads `xs[next()].name`, so the arm renders the fill and the bounds
/// trap once as leading comma operands and tests the filled place; the
/// division arm does the same with the division trap (red at the phase base:
/// the test dropped the fill and both traps, so the call never ran and no
/// bound or division was checked).
#[test]
fn should_keep_the_arm_guards_ahead_of_a_nullable_member_test() {
    let source = r#"module spec.miiimpl.nullguardindex;

import { String, stringOf } from std.text;

struct Box { name: String?; }

let count: i32 = 0;

func next(): i32 {
    count = count + 1;
    return 0;
}

func pick(c: bool): i32 {
    let xs: Box[2] = [Box { name: stringOf("abcd") }, Box { name: null }];
    let s: str? = c ? xs[next()].name : null;
    if (s == null) {
        return 9;
    }
    return i32(len(s)) + count;
}

func divpick(c: bool, i: i32, j: i32): i32 {
    let xs: Box[2] = [Box { name: stringOf("ab") }, Box { name: null }];
    let s: str? = c ? xs[i / j].name : null;
    if (s == null) {
        return 9;
    }
    return i32(len(s));
}

func main(): i32 {
    return (pick(true) - 5) + (divpick(true, 1, 1) - 2);
}
"#;
    let (first, second) = emit_twice("nullguardindex", source);
    assert_eq!(
        first, second,
        "nullguardindex: the program re-emitted differently"
    );
    let emitted = &first;
    assert_eq!(
        count(emitted, "__cl_tmp1 = cl_spec_miiimpl_nullguardindex_next()"),
        1,
        "nullguardindex: the index call must fill exactly once; emitted C:\n{emitted}"
    );
    assert_eq!(
        count(
            emitted,
            "s = (xs[__cl_tmp1].name ? cl_string_view(xs[__cl_tmp1].name) : cl_zero_ClStr());"
        ),
        2,
        "nullguardindex: both branch stores test the filled place; emitted C:\n{emitted}"
    );
    assert_eq!(
        count(
            emitted,
            "if ((__cl_tmp1 < 0) || ((usize)(__cl_tmp1) >= (usize)(2))) cl_trap(\"E11211\", \"index out of range\");"
        ),
        2,
        "nullguardindex: one bounds check per branch; emitted C:\n{emitted}"
    );
    assert_contains(
        "nullguardindex",
        emitted,
        "__cl_tmp1 = (i / j);",
    );
    assert_eq!(
        count(emitted, "cl_trap(\"E11210\", \"integer division by zero\")"),
        1,
        "nullguardindex: the division check must run once in its branch; emitted C:\n{emitted}"
    );
}

/// A flat store keeps its guard statements and reads the filled place once.
///
/// The store's index fill and bounds trap were emitted as statements, so the
/// null guard tests the filled place and neither the call nor the
/// post-increment repeats (red at the phase base: the guard carried the fill
/// inline a second time, so the index advanced twice and the call ran twice).
#[test]
fn should_evaluate_a_flat_store_index_once() {
    let source = r#"module spec.miiimpl.nullguardflatindex;

import { String, stringOf } from std.text;

struct Box { v: String?; }

let count: i32 = 0;

func next(): i32 {
    count = count + 1;
    return 0;
}

func fromcall(): i32 {
    let xs: Box[2] = [Box { v: stringOf("abcd") }, Box { v: null }];
    let s: str? = xs[next()].v;
    if (s == null) {
        return 9;
    }
    return i32(len(s)) + count;
}

func fromupdate(): i32 {
    let xs: Box[2] = [Box { v: stringOf("ab") }, Box { v: stringOf("cdef") }];
    let i: i32 = 0;
    let s: str? = xs[i++].v;
    if (s == null) {
        return 90 + i;
    }
    return i32(len(s)) * 10 + i;
}

func main(): i32 {
    return (fromcall() - 5) + (fromupdate() - 21);
}
"#;
    let (first, second) = emit_twice("nullguardflatindex", source);
    assert_eq!(
        first, second,
        "nullguardflatindex: the program re-emitted differently"
    );
    let emitted = &first;
    assert_eq!(
        count(
            emitted,
            "__cl_tmp1 = cl_spec_miiimpl_nullguardflatindex_next()"
        ),
        1,
        "nullguardflatindex: the call index must fill exactly once; emitted C:\n{emitted}"
    );
    // The explicit update statements each carry a `#line` directive, so the
    // read and store are counted separately and checked in source order.
    assert_eq!(
        count(emitted, "__cl_tmp2 = i;"),
        1,
        "nullguardflatindex: the update index must be read once; emitted C:\n{emitted}"
    );
    assert_eq!(
        count(emitted, "i = (i32)((u32)__cl_tmp2 + (u32)1);"),
        1,
        "nullguardflatindex: the update index must store once; emitted C:\n{emitted}"
    );
    let read = emitted.find("__cl_tmp2 = i;").expect("the update read");
    let store = emitted
        .find("i = (i32)((u32)__cl_tmp2 + (u32)1);")
        .expect("the update store");
    assert!(read < store, "nullguardflatindex: the read precedes the store");
    assert_eq!(
        count(
            emitted,
            "s = (xs[__cl_tmp1].v ? cl_string_view(xs[__cl_tmp1].v) : cl_zero_ClStr());"
        ),
        1,
        "nullguardflatindex: the call store tests the filled place; emitted C:\n{emitted}"
    );
    assert_eq!(
        count(
            emitted,
            "s = (xs[__cl_tmp2].v ? cl_string_view(xs[__cl_tmp2].v) : cl_zero_ClStr());"
        ),
        1,
        "nullguardflatindex: the update store tests the filled place; emitted C:\n{emitted}"
    );
    assert!(
        !emitted.contains("((__cl_tmp1 = ") && !emitted.contains("((__cl_tmp2 = "),
        "nullguardflatindex: the fill must not ride inline as well; emitted C:\n{emitted}"
    );
    assert_eq!(
        count(
            emitted,
            "if ((__cl_tmp1 < 0) || ((usize)(__cl_tmp1) >= (usize)(2))) cl_trap(\"E11211\", \"index out of range\");"
        ),
        1,
        "nullguardflatindex: the call index trap: emitted C:\n{emitted}"
    );
    assert_eq!(
        count(
            emitted,
            "if ((__cl_tmp2 < 0) || ((usize)(__cl_tmp2) >= (usize)(2))) cl_trap(\"E11211\", \"index out of range\");"
        ),
        1,
        "nullguardflatindex: the update index trap: emitted C:\n{emitted}"
    );
}

// ===== The extent-position size measures the target ABI =====

/// An extent-position `sizeof` measures the emitted C type.
///
/// `const n: usize = sizeof(S)` resolves through the target ABI's layout, so
/// the array is declared with the extent the `sizeof(ClS)` value position
/// reads back; the declared-layout fold stays in the value positions. The
/// program re-emits byte-identically.
#[test]
fn should_measure_an_extent_position_sizeof_on_the_target_abi() {
    let struct_case = r#"module spec.miiimpl.extentsize;

struct S {
    a: i32;
    b: u8;
}

const n: usize = sizeof(S);

func main(): i32 {
    let pad: u8[n] = [; 0];
    let m: usize = sizeof(S);
    return i32(len(pad)) - i32(m);
}
"#;
    let emitted = emit_host("extentsize", struct_case);
    assert_contains("extentsize", &emitted, "u8 pad[8] = {0};");
    assert_contains("extentsize", &emitted, "m = (usize)sizeof(ClS);");

    let view_case = r#"module spec.miiimpl.extentview;

const n: usize = sizeof(str);

func main(): i32 {
    let buf: u8[n] = [; 0];
    let m: usize = sizeof(str);
    return i32(len(buf)) - i32(m);
}
"#;
    let emitted = emit_host("extentview", view_case);
    assert_contains("extentview", &emitted, "u8 buf[16] = {0};");
    assert_contains("extentview", &emitted, "m = (usize)sizeof(ClStr);");

    let (first, second) = emit_twice("extentsize", struct_case);
    assert_eq!(
        first, second,
        "extentsize: the program re-emitted differently"
    );
}
