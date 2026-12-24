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
        cc.args(["-fsanitize=address", "-no-pie"]);
    }
    let built = run("cc", &mut cc);
    assert_eq!(built.status.code(), Some(0), "cc: {}", String::from_utf8_lossy(&built.stderr));
    let ran = run("the program", &mut Command::new(dir.join("program")));
    assert_eq!(ran.status.code(), Some(expected), "stderr: {}", String::from_utf8_lossy(&ran.stderr));
}

/// Checks that a program of several modules is rejected with `code`.
fn rejects(modules: &[(&str, &str)], code: &str) {
    let scratch = ScratchDir::new();
    for (file, text) in modules {
        std::fs::write(scratch.0.join(file), text).expect("write a module");
    }
    let mut clc = Command::new(env!("CARGO_BIN_EXE_clc"));
    clc.current_dir(&scratch.0).args(["--profile", "host", "-o", "out.c"]).args(modules.iter().map(|(file, _)| file));
    let compiled = clc.output().expect("run clc");
    let stderr = String::from_utf8_lossy(&compiled.stderr);
    assert_eq!(compiled.status.code(), Some(1), "{modules:?} must be rejected: {stderr}");
    assert!(stderr.contains(&format!("error {code}: ")), "{modules:?}: {code} expected: {stderr}");
}

/// `a.g` returns its argument; every local that could stand for it adds 100.
const MODULE_A: (&str, &str) = ("a.clo", "module a;\nexport func g(n: i32): i32 { return n; }\n");

/// A call through an import alias reaches the import before a local of that
/// name is declared and after its block, and the local inside it.
#[test]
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
#[ignore = "two enums of one name are one type (issue #148)"]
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

/// A module path reaches an `ffi` function although nothing exports one, also
/// beside a binding named like the module or like a part of its path.
#[test]
fn should_call_an_ffi_function_by_its_full_name_beside_a_binding_of_its_module_name() {
    exits(
        &[
            (
                "main.clo",
                "module app;\nimport { box } from a;\nstruct V { n: i32; }\nlet lib: V = V { n: 1 };\n\
                 let early: i32 = lib.abs(-2);\nfunc twice(): i32 { return ((n: i32) => lib.abs(n) * 2)(-4); }\n\
                 func main(): i32 { return lib.abs(-5) + lib.n + early + twice() + a.b.abs(-3) + a.b.n + box; }\n",
            ),
            ("lib.clo", "module lib;\nffi clib { func abs(n: i32): i32; }\n"),
            ("ab.clo", "module a.b;\nffi clib { func abs(n: i32): i32; }\n"),
            ("a.clo", "module a;\nexport struct W { n: i32; }\nexport let b: W = W { n: 10 };\nexport let box: i32 = 100;\n"),
        ],
        129,
    );
}

/// A private function is not reached by a module path, so `m.g` is the field
/// of the binding `m`, read, called and in an initializer.
#[test]
fn should_read_a_field_beside_a_private_function_of_a_module_of_the_binding_name() {
    exits(
        &[
            (
                "main.clo",
                "module app;\nstruct V { g: func(i32): i32; }\nfunc id(n: i32): i32 { return n + 6; }\nlet m: V = V { g: id };\n\
                 let early: i32 = m.g(0);\nfunc main(): i32 { let f: func(i32): i32 = m.g; return m.g(1) * 100 + f(2) * 10 + early - 700; }\n",
            ),
            ("m.clo", "module m;\nfunc g(n: i32): i32 { return n + 90; }\nexport func z(): i32 { return g(1); }\n"),
        ],
        86,
    );
}

/// The initialization order counts the module of a called function beside a
/// binding of the module's name, and the module of a type an initializer
/// writes, whose methods can read that module's bindings.
#[test]
fn should_initialize_a_module_that_an_initializer_names_beside_a_binding_or_by_a_type() {
    let zz = "module zz;\nlet k: i32 = one() + 3;\nfunc one(): i32 { return 1; }\nexport struct V { n: i32; }\n\
              export func f(n: i32): i32 { return n + k; }\nexport func size(v: V): i32 { return v.n * k; }\n";
    let app = "module app;\nstruct T { n: i32; }\nlet zz: T = T { n: 2 };\nlet x: i32 = zz.f(1);\n\
               func main(): i32 { return x * 10 + zz.n; }\n";
    exits(&[("main.clo", app), ("zz.clo", zz)], 52);
    let same = "module app;\nlet zz: i32 = zz.f(1);\nfunc main(): i32 { return zz; }\n";
    exits(&[("main.clo", same), ("zz.clo", zz)], 5);
    let literal = "module app;\nlet x: i32 = zz.V { n: 3 }.size();\nfunc main(): i32 { return x; }\n";
    exits(&[("main.clo", literal), ("zz.clo", zz)], 12);
    // The type of a cast names its module like any written type.
    let bytes = "let s: str = \"\\x00\\x00\\x00\\x01\\x00\\x00\\x00\\x00\";";
    let zz = "module zz;\nlet k: i32 = one() + 3;\nfunc one(): i32 { return 1; }\nexport struct V { n: i32; }\n\
              export func size(v: V): i32 { return (v.n == 0 ? 1 : 1) * k; }\n";
    for value in ["unsafe (*raw zz.V(s.ptr)).size()", "((n: i32) => unsafe (*raw zz.V(s.ptr)).size())(1)"] {
        let cast = format!("module app;\n{bytes}\nlet x: i32 = {value};\nfunc main(): i32 {{ return x; }}\n");
        exits(&[("main.clo", &cast), ("zz.clo", zz)], 4);
    }
}

/// A private function does not take the place of an enum member that the same
/// dotted name means, also when the enum is imported.
#[test]
fn should_read_an_enum_member_beside_a_private_function_of_a_module_of_the_enum_name() {
    let private = ("mode.clo", "module Mode;\nfunc low(): i32 { return 40; }\n");
    let body = "let early: Mode = Mode.low;\nfunc main(): i32 { let m: Mode = Mode.low; switch (m) { case Mode.low: return i32(m) + i32(early); default: return 9; } }\n";
    let local = format!("module app;\nenum Mode: i32 {{ low = 1, high }}\n{body}");
    exits(&[("main.clo", &local), private], 2);
    let imported = format!("module app;\nimport {{ Mode }} from lib;\n{body}");
    exits(&[("main.clo", &imported), private, ("lib.clo", "module lib;\nexport enum Mode: i32 { low = 1, high }\n")], 2);
}

/// A function without `export` is private to its module (chapter 10, MOD-4).
/// Its full path does not reach it from another module, also where the path
/// starts with the name of a type or a function there; a call reaches it with
/// `export`.
#[test]
fn should_not_reach_a_private_function_by_a_path_that_starts_with_a_declared_name() {
    let main = "func main(): i32 { return Mode.low.high(); }\n";
    let value = "func main(): i32 { let f: func(): i32 = Mode.low.high; return f(); }\n";
    let initializer = "let x: i32 = Mode.low.high();\nfunc main(): i32 { return x; }\n";
    for (head, body, code) in [
        ("enum Mode: u8 { low = 1 }", main, "E10212"),
        ("enum Mode: u8 { low = 1 }", value, "E10212"),
        ("enum Mode: u8 { low = 1 }", initializer, "E10212"),
        ("import { Mode } from lib;", main, "E10212"),
        ("func Mode(): i32 { return 1; }", main, "E10212"),
        ("struct Mode { low: i32; }", main, "E10219"),
    ] {
        let app = format!("module app;\n{head}\n{body}");
        let library = if head.starts_with("import") { "export enum Mode: u8 { low = 1 }\n" } else { "" };
        let library = format!("module lib;\n{library}");
        let modules = |high| [("main.clo", app.as_str()), ("lib.clo", library.as_str()), ("low.clo", high)];
        rejects(&modules("module Mode.low;\nfunc high(): i32 { return 5; }\n"), code);
        if body != value {
            exits(&modules("module Mode.low;\nexport func high(): i32 { return 5; }\n"), 5);
        }
    }
}

/// A private function or constant of a module is not what a binding's field of
/// the same dotted name means, in an initializer that hands over a value too.
#[test]
fn should_ignore_private_declarations_of_a_module_of_the_binding_name_in_initializers() {
    exits(
        &[
            (
                "main.clo",
                "module app;\nimport { String, stringOf } from std.text;\nstruct V { g: func(take String): i32; k: i32; }\n\
                 func eat(take s: String): i32 { return i32(len(s)); }\nlet b: V = V { g: eat, k: 30 };\n\
                 let n: i32 = b.g(stringOf(\"abcd\"));\nlet k: i32 = b.k;\nfunc main(): i32 { return n + k; }\n",
            ),
            ("b.clo", "module b;\nconst k: i32 = 5;\nfunc g(s: str): i32 { return k; }\nexport func z(): i32 { return g(\"z\"); }\n"),
        ],
        34,
    );
    // A constant index folds the field's name, and the private constant would
    // be past the end.
    exits(
        &[
            (
                "main.clo",
                "module app;\nstruct V { k: i32; }\nlet b: V = V { k: 1 };\n\
                 func main(): i32 { let xs: i32[3] = [7, 8, 9]; return xs[b.k]; }\n",
            ),
            ("b.clo", "module b;\nconst k: i32 = 5;\nexport func z(): i32 { return k; }\n"),
        ],
        8,
    );
}

/// Measuring a type runs no code of its module, so two modules may measure
/// each other's types in their initializers.
#[test]
fn should_accept_two_modules_that_measure_types_of_each_other() {
    exits(
        &[
            ("main.clo", "module app;\nfunc main(): i32 { return a.q + c.q; }\n"),
            ("a.clo", "module a;\nexport struct S { x: i32; }\nexport let q: i32 = i32(sizeof(c.T));\n"),
            ("c.clo", "module c;\nexport struct T { x: i32; y: i32; }\nexport let q: i32 = i32(sizeof(a.S));\n"),
        ],
        12,
    );
}

/// A lambda is written in the initializer expression, so a module only its
/// body names is initialized first, whether the lambda is called at once or
/// by a later initializer. A binding may still call itself.
#[test]
fn should_initialize_a_module_that_only_a_lambda_of_an_initializer_names() {
    let zz = "module zz;\nlet k: i32 = one() + 3;\nlet p: func(i32): i32 = twice;\nfunc one(): i32 { return 1; }\n\
              func twice(n: i32): i32 { return n * 2; }\nexport func f(n: i32): i32 { return n + k; }\nexport func call(n: i32): i32 { return p(n); }\n";
    for (app, expected) in [
        ("let x: i32 = ((n: i32) => zz.f(n))(1);\nfunc main(): i32 { return x; }\n", 5),
        ("let x: i32 = (() => { let n: i32 = 3; if (n > 2) { return zz.call(n); } return 0; })();\nfunc main(): i32 { return x; }\n", 6),
        ("let g: func(i32): i32 = (n: i32) => zz.f(n);\nlet x: i32 = g(2);\nfunc main(): i32 { return x; }\n", 6),
        ("let f: func(i32): i32 = (n: i32) => n == 0 ? zz.f(3) : f(n - 1);\nfunc main(): i32 { return f(3); }\n", 7),
    ] {
        exits(&[("main.clo", &format!("module app;\n{app}")), ("zz.clo", zz)], expected);
    }
}
