//! Specification tests for what a name means beside a local of that name.
//!
//! A local is visible from its declaration to the end of its block (chapter
//! 10, section 5). Outside that range a name keeps the meaning it has in the
//! module: an import alias names its declaration, a dotted name its module's
//! declaration or a field of a binding, an enum member its value. Most
//! programs here have a local that would also build in place of the right
//! declaration, so reading the wrong one shows as a wrong exit status.
//!
//! Each case is built for the host with the strict flags and run; with
//! `RDC_ASAN=1` the program runs under AddressSanitizer.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir(PathBuf);

impl ScratchDir {
    /// Creates a unique directory for one program.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-namescope-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Builds a program of several `(file, text)` modules and checks its exit
/// status.
fn exits(modules: &[(&str, &str)], expected: i32) {
    let scratch = ScratchDir::new();
    let dir = scratch.0.as_path();
    for (file, text) in modules {
        std::fs::write(dir.join(file), text).expect("write a module");
    }
    let run = |what: &str, command: &mut Command| {
        command.current_dir(dir).output().unwrap_or_else(|error| panic!("{what}: cannot run {command:?}: {error}"))
    };
    let mut clc = Command::new(env!("CARGO_BIN_EXE_clc"));
    clc.args(["--profile", "host", "-o", "out.c"]).args(modules.iter().map(|(file, _)| file));
    let compiled = run("clc", &mut clc);
    assert_eq!(compiled.status.code(), Some(0), "clc: {}", String::from_utf8_lossy(&compiled.stderr));
    let mut cc = Command::new("cc");
    cc.args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o", "program", "out.c"]);
    if std::env::var_os("RDC_ASAN").is_some_and(|value| value == "1") {
        cc.arg("-fsanitize=address");
    }
    let built = run("cc", &mut cc);
    assert_eq!(built.status.code(), Some(0), "cc: {}", String::from_utf8_lossy(&built.stderr));
    let ran = run("the program", &mut Command::new(dir.join("program")));
    assert_eq!(ran.status.code(), Some(expected), "stderr: {}", String::from_utf8_lossy(&ran.stderr));
}

/// `a.g` returns its argument; every local that could stand for it adds 100.
const MODULE_A: (&str, &str) = ("a.clo", "module a;\nexport func g(n: i32): i32 { return n; }\n");

/// A call through an import alias reaches the import before a local of that
/// name is declared and after its block, and the local inside it.
#[test]
#[ignore = "a local out of scope still answers for an import alias (issue #363)"]
fn should_call_an_aliased_import_beside_a_local_of_its_name() {
    let app = r#"module app;
import { g as c } from a;
func o(n: i32): i32 { return n + 100; }
func after(): i32 { let sum: i32 = 0; { let c: func(i32): i32 = o; sum = c(0); } return sum + c(1); }
func before(): i32 { let r = c(2); let c: func(i32): i32 = o; return r + c(0); }
func inside(c: func(i32): i32): i32 { return c(3); }
func nested(): i32 { let c: func(i32): i32 = o; { let d = c(4); return d; } }
func main(): i32 {
    if (after() != 101) { return 1; }
    if (before() != 102) { return 2; }
    if (inside(o) != 103) { return 3; }
    if (nested() != 104) { return 4; }
    return c(5);
}
"#;
    exits(&[("main.clo", app), MODULE_A], 5);
}

/// A callable field of a module-level binding is called through the binding,
/// also when a module has the binding's name and when a local of that name is
/// not in scope.
#[test]
fn should_call_a_field_of_a_binding_beside_a_module_and_a_local_of_its_name() {
    let app = r#"module app;
struct V { g: func(i32): i32; }
func id(n: i32): i32 { return n; }
func o(n: i32): i32 { return n + 100; }
let a: V = V { g: id };
let early: i32 = a.g(1);
func after(): i32 { let sum: i32 = 0; { let a = V { g: o }; sum = a.g(0); } return sum + a.g(2); }
func before(): i32 { let r = a.g(3); let a = V { g: o }; return r + a.g(0); }
func main(): i32 {
    if (early != 1) { return 1; }
    if (after() != 102) { return 2; }
    if (before() != 103) { return 3; }
    return a.g(4);
}
"#;
    exits(&[("main.clo", app), ("a.clo", "module a;\nexport func h(n: i32): i32 { return n; }\n")], 4);
}

/// An enum member keeps its value when it is written with its module or
/// through an alias, whatever a local out of scope holds.
#[test]
#[ignore = "a qualified or aliased enum member has no resolution (issue #364)"]
fn should_read_a_qualified_or_aliased_enum_member() {
    let app = r#"module app;
import { Color as C } from lib;
struct M { Red: i32; Green: i32; }
struct L { Color: M; }
let start: i32 = i32(lib.Color.Green);
func after(): i32 {
    { let lib = L { Color: M { Red: 40, Green: 41 } }; let C = M { Red: 50, Green: 51 }; if (lib.Color.Red + C.Red != 90) { return 0; } }
    return i32(lib.Color.Red) * 10 + i32(C.Green);
}
func pick(c: C): i32 { return c == C.Red ? 1 : 2; }
func main(): i32 {
    if (start != 7) { return 1; }
    if (after() != 37) { return 2; }
    if (pick(lib.Color.Red) != 1 || pick(C.Green) != 2) { return 3; }
    return 4;
}
"#;
    exits(&[("main.clo", app), ("lib.clo", "module lib;\nexport enum Color: u8 { Red = 3, Green = 7 }\n")], 4);
}

/// Two enums of one name keep their own values when they are written with
/// their modules.
#[test]
#[ignore = "a qualified or aliased enum member has no resolution (issue #364)"]
fn should_keep_the_values_of_two_enums_of_one_name_apart() {
    exits(
        &[
            ("main.clo", "module app;\nfunc main(): i32 { return i32(one.Level.Low) * 10 + i32(two.Level.Low); }\n"),
            ("one.clo", "module one;\nexport enum Level: u8 { Low = 2, High = 3 }\n"),
            ("two.clo", "module two;\nexport enum Level: u8 { Low = 5, High = 6 }\n"),
        ],
        25,
    );
}

/// A module that an initializer names only in a qualified call or value is
/// initialized first, and so are the modules its own initializers name.
#[test]
#[ignore = "a qualified call names no module for the initialization order (issue #365)"]
fn should_initialize_a_module_that_an_initializer_names_in_a_qualified_call() {
    exits(
        &[
            ("main.clo", "module app;\nfunc main(): i32 { return a.x * 10 + b.y; }\n"),
            ("a.clo", "module a;\nexport let x: i32 = zz.f(1);\n"),
            ("b.clo", "module b;\nlet f: func(i32): i32 = zz.f;\nexport let y: i32 = f(0) - 1;\n"),
            ("zz.clo", "module zz;\nlet k: i32 = yy.start();\nexport func f(n: i32): i32 { return n + k; }\n"),
            ("yy.clo", "module yy;\nlet s: i32 = 5;\nexport func start(): i32 { return s; }\n"),
        ],
        64,
    );
}

/// A deferred block reads the local that is in scope where it is written.
#[test]
#[ignore = "a deferred block looks its locals up by name (issue #366)"]
fn should_run_a_defer_with_its_own_local_beside_another_of_its_name() {
    let app = r#"module app;
let g: i32 = 0;
func inner(on: bool): i32 { let c: i32 = 1; defer { g += c; } if (on) { let c: i32 = 2; return c; } return 0; }
func later(on: bool): i32 { { let c: i32 = 10; defer { g += c; } if (on) { return 3; } } let c: i32 = 20; return c; }
func main(): i32 {
    if (inner(true) != 2 || g != 1) { return 1; }
    if (inner(false) != 0 || g != 2) { return 2; }
    if (later(true) != 3 || g != 12) { return 3; }
    if (later(false) != 20 || g != 22) { return 4; }
    return 5;
}
"#;
    exits(&[("main.clo", app)], 5);
}

/// A binding may have the name of its own module; its field paths start at
/// the binding, also where a one-segment path is called.
#[test]
fn should_call_a_field_of_a_binding_named_like_its_own_module() {
    let app = r#"module b;
struct V { g: func(i32): i32; n: i32; }
struct W { v: V; g: func(i32): i32; }
func id(n: i32): i32 { return n; }
let b: W = W { v: V { g: id, n: 4 }, g: id };
let early: i32 = b.v.g(1);
func main(): i32 { return b.v.g(2) + b.v.n + early + b.g(3); }
"#;
    exits(&[("main.clo", app)], 10);
}
