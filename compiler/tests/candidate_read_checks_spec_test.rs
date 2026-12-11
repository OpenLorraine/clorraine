//! Specification tests for the reads required by concrete `cstring` panic calls
//! and by the right-hand side of a store through a raw dereference.
//! Free and dot panic forms must agree on valid messages, and a raw store must
//! read its value with the checks an ordinary store applies.

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// One fixture owns its scratch files, even if an assertion fails.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::var_os("CODEOPS_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let path = root.join(format!("clc-candidate-reads-{}-{sequence}", std::process::id()));
        fs::create_dir(&path).expect("create a fresh scratch directory");
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a tool inside the fixture directory with a wall-time bound.
fn tool(dir: &Path, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new("timeout");
    command
        .args(["--verbose", "--kill-after=5s", "30s"])
        .arg(program)
        .current_dir(dir);
    command
}

/// Runs the public compiler on one independent program and its companion modules.
fn compile(source: &str, modules: &[(&str, &str)]) -> (ScratchDir, Output) {
    let scratch = ScratchDir::new();
    fs::write(scratch.0.join("main.clo"), source).expect("write main.clo");
    let mut command = tool(&scratch.0, env!("CARGO_BIN_EXE_clc"));
    command.args(["--profile", "host", "-o", "out.c", "main.clo"]);
    for (name, text) in modules {
        fs::write(scratch.0.join(name), text).expect("write companion module");
        command.arg(name);
    }
    let result = command.output().expect("run clc");
    (scratch, result)
}

/// Pins the single source error and its start location, without running rejected code.
fn assert_rejected(source: &str, at: &str, diagnostic: &str) {
    assert_rejected_after(source, "", at, diagnostic);
}

/// Like [`assert_rejected`], with the site searched for after the first `anchor`.
fn assert_rejected_after(source: &str, anchor: &str, at: &str, diagnostic: &str) {
    let (scratch, result) = compile(source, &[]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{source}\n{stderr}");
    assert!(result.stdout.is_empty(), "{source}\n{result:?}");
    let wrote_c = scratch.0.join("out.c").try_exists().expect("check output C");
    assert!(!wrote_c, "{source}\nemitted C");

    let anchored = source.find(anchor).expect("anchor in fixture");
    let offset = source[anchored..].find(at).expect("diagnostic site in fixture");
    let before = &source[..anchored + offset];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().expect("last line").len() + 1;
    let reports: Vec<_> = stderr
        .lines()
        .zip(stderr.lines().skip(1))
        .filter(|(header, _)| header.starts_with("error E"))
        .collect();
    let expected_site = format!("  --> main.clo:{line}:{column}");
    assert_eq!(
        reports,
        [(diagnostic, expected_site.as_str())],
        "{source}\n{stderr}"
    );
}

/// Strict-builds accepted host C, enabling sanitizer flags only on runnable controls.
fn run(source: &str, modules: &[(&str, &str)]) -> Output {
    let (scratch, result) = compile(source, modules);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{source}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut cc = tool(&scratch.0, "cc");
    cc.args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-fwrapv"]);
    if std::env::var_os("RDC_ASAN").is_some() {
        cc.args(["-fsanitize=address", "-fno-omit-frame-pointer", "-no-pie"]);
    }
    if std::env::var_os("RDC_UBSAN").is_some() {
        cc.args(["-fsanitize=undefined", "-fno-sanitize-recover=all", "-no-pie"]);
    }
    let built = cc.args(["out.c", "-o", "prog"]).output().expect("run cc");
    assert!(
        built.status.success(),
        "{source}\nstrict C build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut output = tool(&scratch.0, "sh")
        .args(["-c", "ulimit -c 0 && exec ./prog"])
        .output()
        .expect("run the program");
    // A piped core pattern ignores the zero core limit, so `timeout` reports
    // the deliberate abort's core; that line is not the program's output.
    let note = b"timeout: the monitored command dumped core\n";
    if output.stderr.ends_with(note) {
        output.stderr.truncate(output.stderr.len() - note.len());
    }
    output
}

/// Checks the exact message bytes, separate output streams and abort for each twin.
fn assert_panic_twins(fixture: &str, receiver: &str, modules: &[(&str, &str)], message: &str) {
    let stderr = format!("panic: {message}\n");
    for call in [format!("panic({receiver})"), format!("{receiver}.panic()")] {
        let source = fixture.replace("PANIC_CALL", &call);
        let result = run(&source, modules);
        // The host runtime's deliberate abort is SIGABRT; a crash is not parity.
        assert_eq!(result.status.signal(), Some(6), "{source}\n{result:?}");
        assert!(result.stdout.is_empty(), "{source}\n{result:?}");
        assert_eq!(result.stderr, stderr.as_bytes(), "{source}\n{result:?}");
    }
}

const TEXT_IMPORT: &str = "import { toCString } from std.text;";

fn program(declarations: &str, body: &str) -> String {
    format!("module Probe.Main;\n{declarations}\nfunc main(): i32 {{\n    {body}\n    return 0;\n}}\n")
}

/// A named `cstring` uses the free panic's bytes and ending.
#[test]
fn should_panic_with_a_named_cstring_receiver() {
    let named = program(TEXT_IMPORT, "let c: cstring = toCString(\"boom\");\n    PANIC_CALL;");
    assert_panic_twins(&named, "c", &[], "boom");
}

/// An effectful postfix receiver is evaluated once before the panic.
#[test]
fn should_evaluate_a_cstring_postfix_receiver_once() {
    let postfix = program(
        &format!(
            "{TEXT_IMPORT}\nlet seen: bool = false;\n\
             func once(c: cstring): cstring {{ assert(!seen); seen = true; return c; }}"
        ),
        "PANIC_CALL;",
    );
    assert_panic_twins(&postfix, "once(toCString(\"boom\"))", &[], "boom");
}

/// A bare `cstring` may carry the empty state without importing text support.
#[test]
fn should_panic_with_a_named_empty_cstring() {
    let source = program("", "let c: cstring = null;\n    PANIC_CALL;");
    assert_panic_twins(&source, "c", &[], "");
}

/// Passing the empty value through a `cstring` return preserves its empty state.
#[test]
fn should_panic_with_an_empty_cstring_call_result() {
    let identity = "func identity(c: cstring): cstring { return c; }";
    let source = program(identity, "let c: cstring = null;\n    PANIC_CALL;");
    assert_panic_twins(&source, "identity(c)", &[], "");
}

/// Module qualification finds the binding before judging the final panic receiver.
#[test]
fn should_panic_with_a_module_qualified_cstring() {
    let modules = [("messages.clo", "module Probe.Messages;\nexport let empty: cstring = null;\n")];
    assert_panic_twins(&program("", "PANIC_CALL;"), "Probe.Messages.empty", &modules, "");
}

const RAW_FIELD: &str = "struct Holder { text: cstring; }";
const LIVE_HOLDER: &str = "let holder = Holder { text: toCString(\"live\") };\n    report(unsafe (&holder));";

/// A narrowed pointer can read the message while its stack storage is live.
#[test]
fn should_panic_with_a_cstring_field_through_a_narrowed_raw_pointer() {
    let fixture = program(
        &format!(
            "{TEXT_IMPORT}\n{RAW_FIELD}\n\
             func report(p: raw Holder?): void {{ unsafe {{ if (p != null) {{ PANIC_CALL; }} }} }}"
        ),
        LIVE_HOLDER,
    );
    assert_panic_twins(&fixture, "p.text", &[], "live");
}

/// The real field hop still needs both a non-null pointer and `unsafe` scope.
#[test]
fn should_keep_null_and_raw_checks_on_the_hop_to_a_cstring_field() {
    for (call, at) in [("panic(p.text)", "p.text)"), ("p.text.panic()", "p.text.panic()")] {
        for (body, diagnostic) in [
            (format!("unsafe {{ {call}; }}"), "error E10010: value 'p' may be null here"),
            (
                format!("if (p != null) {{ {call}; }}"),
                "error E10600: dereference of a raw pointer requires 'unsafe'",
            ),
        ] {
            let source = program(
                &format!("{TEXT_IMPORT}\n{RAW_FIELD}\nfunc report(p: raw Holder?): void {{ {body} }}"),
                LIVE_HOLDER,
            );
            assert_rejected(&source, at, diagnostic);
        }
    }
}

/// The guard makes an explicitly nullable message available to both call forms.
#[test]
fn should_panic_with_a_narrowed_explicitly_nullable_cstring() {
    let fixture = program(
        &format!("{TEXT_IMPORT}\nfunc report(c: cstring?): void {{ if (c != null) {{ PANIC_CALL; }} }}"),
        "report(toCString(\"narrowed\"));",
    );
    assert_panic_twins(&fixture, "c", &[], "narrowed");
}

/// Explicit `cstring?` needs narrowing even though a bare empty `cstring` is valid.
#[test]
fn should_require_narrowing_for_an_explicitly_nullable_cstring() {
    for (call, at) in [("panic(c)", "c);"), ("c.panic()", "c.panic()")] {
        let source = program(&format!("func report(c: cstring?): void {{ {call}; }}"), "report(null);");
        assert_rejected(&source, at, "error E10010: value 'c' may be null here");
    }
}

/// The receiver is implicit: one extra written argument reports arity at the call.
#[test]
fn should_reject_written_arguments_to_concrete_cstring_panic() {
    let call = "c.panic(\"extra\")";
    let source = program("", &format!("let c: cstring = null;\n    {call};"));
    assert_rejected(
        &source,
        call,
        "error E10308: wrong number of arguments for 'panic': expected 0, found 1",
    );
}

/// The empty-message rule does not make an empty pointer a valid length operand.
#[test]
fn should_keep_rejecting_len_on_an_empty_cstring() {
    for (call, at) in [("len(c)", "len(c)"), ("c.len()", "c.len()")] {
        let source = program("", &format!("let c: cstring = null;\n    return i32({call});"));
        assert_rejected(&source, at, "error E10010: value 'c' may be null here");
    }
}

/// Concrete callable fields and ordinary receiver-taking functions keep their signatures.
#[test]
fn should_keep_ordinary_dot_call_priority() {
    let source = program(
        "import { println } from std.io;\n\
         struct Actions { assert: func(i32): i32; panic: func(i32): i32; }\n\
         func step(x: i32): i32 { return x + 1; }\n\
         func apply(actions: Actions, x: i32): i32 { return actions.panic(x); }",
        "let actions = Actions { assert: step, panic: step };\n    \
         assert(actions.assert(2) == 3);\n    \
         assert(actions.panic(3) == 4);\n    \
         assert(actions.apply(4) == 5);\n    \
         println(\"done\");",
    );
    let result = run(&source, &[]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(result.stdout, b"done\n");
    assert!(result.stderr.is_empty(), "{result:?}");
}

/// The generic dot forms reach their free forms: `x.panic()` with `x: T`
/// panics as `panic(x)` does, and `c.v.assert(m)` asserts as
/// `assert(c.v, m)` does. A callable `assert` field known only at the
/// instance is not called through the intrinsic and keeps the condition
/// report.
#[test]
fn should_judge_the_generic_dot_forms_as_their_free_forms() {
    let fixture = program("func report<T>(x: T): void { PANIC_CALL; }", "report<str>(\"text\");");
    assert_panic_twins(&fixture, "x", &[], "text");
    let source = program(
        "struct Flag { v: bool; }\nfunc report<T>(c: T): void { c.v.assert(\"text\"); }",
        "report<Flag>(Flag { v: true });",
    );
    let result = run(&source, &[]);
    assert_eq!(result.status.code(), Some(0), "{source}\n{result:?}");
    for arg in ["1", "null"] {
        let source = program(
            &format!(
                "struct Action {{ assert: func(i32): i32; }}\n\
                 func step(x: i32): i32 {{ return x + 1; }}\n\
                 func report<T>(c: T): void {{ c.assert({arg}); }}"
            ),
            "report<Action>(Action { assert: step });",
        );
        assert_rejected(&source, "c.assert", "error E10218: condition must be 'bool'");
    }
}


const STRING_IMPORT: &str = "import { String, stringOf } from std.text;";
const PRINT_IMPORT: &str = "import { println } from std.io;";

/// Builds the ordinary store of `value` into a local and its raw-dereference twin.
fn store_twins(declarations: &str, setup: &str, value: &str) -> [(String, String); 2] {
    let raw = format!("unsafe {{ *p = {value}; }}");
    let local = format!("x = {value};");
    [local, raw].map(|store| {
        let body = format!("let x: i32 = 0;\n    let p: raw i32 = unsafe &x;\n    {setup}\n    {store}\n    assert(x >= 0);");
        (program(declarations, &body), store)
    })
}

/// A raw store's value reports the move and initialization errors of an ordinary store.
#[test]
fn should_check_moves_and_initialization_in_a_raw_store_value() {
    let cases = [
        (
            format!("{STRING_IMPORT}\nfunc eat(take s: String): void {{ }}"),
            "let s: String = stringOf(\"ab\");\n    eat(take s);",
            "i32(len(s))",
            "s)",
            "error E10020: 's' was moved and cannot be used",
        ),
        (
            String::new(),
            "let n: i32;",
            "n",
            "n;",
            "error E10021: 'n' may be used before it is initialized",
        ),
    ];
    for (declarations, setup, value, at, diagnostic) in cases {
        for (source, store) in store_twins(&declarations, setup, value) {
            assert_rejected_after(&source, &store, at, diagnostic);
        }
    }
}

/// A raw store's dereferencing value keeps the null and `unsafe` rules of its own read.
#[test]
fn should_check_null_and_unsafe_scope_in_a_raw_store_value() {
    let cases = [
        (
            "func copy(p: raw i32, q: raw i32?): void { unsafe { *p = *q; } }",
            "func copy(q: raw i32?): i32 { let x: i32 = 0; unsafe { x = *q; } return x; }",
            "error E10010: value 'q' may be null here",
        ),
        (
            "struct S { f: i32; }\nfunc copy(p: raw S, q: raw i32): void { unsafe (*p).f = *q; }",
            "struct S { f: i32; }\nfunc copy(q: raw i32): i32 { let s = S { f: 0 }; s.f = *q; return s.f; }",
            "error E10600: dereference of a raw pointer requires 'unsafe'",
        ),
    ];
    for (raw, twin, diagnostic) in cases {
        for declarations in [twin, raw] {
            assert_rejected_after(&program(declarations, ""), "func copy", "*q;", diagnostic);
        }
    }
}

/// A narrowed nullable source read inside `unsafe` stores its value.
#[test]
fn should_store_a_narrowed_raw_value_inside_unsafe() {
    let source = program(
        &format!(
            "{PRINT_IMPORT}\n\
             func copy(p: raw i32, q: raw i32?): void {{ unsafe {{ if (q != null) {{ *p = *q; }} }} }}"
        ),
        "let x: i32 = 0;\n    let y: i32 = 5;\n    copy(unsafe &x, unsafe &y);\n    println($\"{x}\");",
    );
    let result = run(&source, &[]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(result.stdout, b"5\n");
    assert!(result.stderr.is_empty(), "{result:?}");
}

const ROWS: &str = "struct In { w: i32[2]; }\nstruct H { rows: In[2]; }";
const NEW_ROWS: &str = "let h = H { rows: [In { w: [0, 0] }, In { w: [0, 0] }] };";

/// A view read by a raw store keeps its owner borrowed, including a move in the target index.
#[test]
fn should_keep_a_raw_store_value_view_borrowed() {
    let declarations = format!("{STRING_IMPORT}\n{ROWS}\nfunc eat(take s: String): i32 {{ return 0; }}");
    let setup = format!("{NEW_ROWS}\n    let p: raw H = unsafe &h;\n    let s: String = stringOf(\"ab\");\n    let v: str = s;");
    let stores = [
        "h.rows[eat(take s)].w[0] = i32(v[0]);",
        "let k: i32 = eat(take s);\n    h.rows[k].w[0] = i32(v[0]);",
        "unsafe { (*p).rows[eat(take s)].w[0] = i32(v[0]); }",
        "let k: i32 = eat(take s);\n    unsafe { (*p).rows[k].w[0] = i32(v[0]); }",
    ];
    for store in stores {
        let source = program(&declarations, &format!("{setup}\n    {store}"));
        assert_rejected_after(&source, store, "take s", "error E10022: cannot move 's' while it is borrowed");
    }
}

/// A live view read by a raw store updates the destination as a named store does.
#[test]
fn should_store_a_live_borrowed_value_through_a_raw_pointer() {
    for store in ["unsafe { (*p).rows[1].w[0] = i32(v[0]); }", "h.rows[1].w[0] = i32(v[0]);"] {
        let source = program(
            &format!("{STRING_IMPORT}\n{PRINT_IMPORT}\n{ROWS}"),
            &format!(
                "{NEW_ROWS}\n    let p: raw H = unsafe &h;\n    let s: String = stringOf(\"ab\");\n    \
                 let v: str = s;\n    {store}\n    println($\"{{h.rows[1].w[0]}} {{v}}\");"
            ),
        );
        let result = run(&source, &[]);
        assert_eq!(result.status.code(), Some(0), "{source}\n{result:?}");
        assert_eq!(result.stdout, b"97 ab\n", "{source}");
        assert!(result.stderr.is_empty(), "{source}\n{result:?}");
    }
}

/// Locals read only by raw stores count as used, and the stored values land.
#[test]
fn should_read_raw_store_values_without_a_false_unused_warning() {
    let source = program(
        &format!(
            "{PRINT_IMPORT}\n\
             func set(p: raw i32): void {{ let a: i32 = 3; let b: i32 = 4; unsafe {{ *p = a; *p += b; }} }}"
        ),
        "let x: i32 = 0;\n    set(unsafe &x);\n    println($\"{x}\");",
    );
    let (_scratch, compiled) = compile(&source, &[]);
    assert_eq!(compiled.status.code(), Some(0), "{compiled:?}");
    assert!(compiled.stderr.is_empty(), "{}", String::from_utf8_lossy(&compiled.stderr));
    let result = run(&source, &[]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(result.stdout, b"7\n");
    assert!(result.stderr.is_empty(), "{result:?}");
}

/// Copying, owning, view and self-copy stores replace the live bytes exactly once.
#[test]
fn should_replace_stack_values_through_raw_stores() {
    let source = program(
        &format!("{STRING_IMPORT}\n{PRINT_IMPORT}"),
        "let n: i32 = 5;\n    let pn: raw i32 = unsafe &n;\n    unsafe { *pn = *pn; }\n    \
         let m: i32 = 6;\n    unsafe { *pn = m; }\n    \
         let s: String = stringOf(\"ab\");\n    let ps: raw String = unsafe &s;\n    \
         unsafe { *ps = *ps; }\n    let t: String = stringOf(\"cd\");\n    unsafe { *ps = t; }\n    \
         let owner: String = stringOf(\"ef\");\n    let v: str = \"gh\";\n    let pv: raw str = unsafe &v;\n    \
         unsafe { *pv = owner; }\n    println($\"{n} {s} {v}\");",
    );
    let result = run(&source, &[]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(result.stdout, b"6 cd ef\n");
    assert!(result.stderr.is_empty(), "{result:?}");
}

const TRACED_STORE: &str = "func ptr(p: raw H): raw H { println(\"ptr\"); return p; }\n\
                            func outer(i: i32): i32 { println(\"outer\"); return i; }\n\
                            func inner(i: i32): i32 { println(\"inner\"); return i; }\n\
                            func value(v: i32): i32 { println(\"value\"); assert(v != 0, \"rhs\"); return v; }";

fn traced_store(outer: i32, value: i32) -> String {
    program(
        &format!("{PRINT_IMPORT}\n{ROWS}\n{TRACED_STORE}"),
        &format!(
            "{NEW_ROWS}\n    \
             unsafe {{ (*ptr(&h)).rows[outer({outer})].w[inner(0)] = value({value}); }}\n    \
             println($\"{{h.rows[1].w[0]}} {{h.rows[0].w[0]}}\");"
        ),
    )
}

/// The pointer, both indexes and the value each run once, in that order.
#[test]
fn should_evaluate_a_raw_store_target_before_its_value() {
    let result = run(&traced_store(1, 9), &[]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(result.stdout, b"ptr\nouter\ninner\nvalue\n9 0\n");
    assert!(result.stderr.is_empty(), "{result:?}");
}

/// An out-of-range target index faults before the value is evaluated: the
/// value's own assertion would fail first if it ran.
#[test]
fn should_fault_on_a_raw_store_target_before_its_value() {
    let result = run(&traced_store(5, 0), &[]);
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.signal(), Some(6), "{result:?}");
    assert!(!stdout.contains("value"), "{stdout}");
    assert_eq!(stderr.lines().next(), Some("error E11211: index out of range"), "{stderr}");
}
