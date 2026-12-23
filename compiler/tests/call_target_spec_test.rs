//! Specification tests for calls whose target is named or reached in an
//! unusual way.
//!
//! An import may bind a declaration under another name (chapter 10, section
//! 4), a dot call passes its receiver as the first argument (chapter 4), and a
//! `String` converts to a `str` parameter at a call (chapter 8). None of this
//! depends on what kind of callee the call reaches.
//!
//! Each case is one program, built for the host with the strict flags and
//! run; with `RDC_ASAN=1` it runs under AddressSanitizer with leak detection.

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
        let path = std::env::temp_dir().join(format!("clc-calltarget-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Builds `program` and checks its exit status, with ordinary and with forced
/// drop helpers.
fn exits(program: &str, expected: i32) {
    for forced in ["0", "1"] {
        let scratch = ScratchDir::new();
        let dir = scratch.0.as_path();
        std::fs::write(dir.join("main.clo"), program).expect("write the program");
        let run = |what: &str, command: &mut Command| {
            command.current_dir(dir).output().unwrap_or_else(|error| panic!("{what}: cannot run {command:?}: {error}"))
        };
        let mut clc = Command::new(env!("CARGO_BIN_EXE_clc"));
        clc.args(["--profile", "host", "-o", "out.c", "main.clo"]).env("CLORRAINE_FORCE_DROP_HELPERS", forced);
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
}

/// Checks that the compiler rejects `program` with `code` and writes no C.
fn rejects(program: &str, code: &str) {
    let scratch = ScratchDir::new();
    let dir = scratch.0.as_path();
    std::fs::write(dir.join("main.clo"), program).expect("write the program");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .current_dir(dir)
        .args(["--profile", "host", "-o", "out.c", "main.clo"])
        .output()
        .expect("run clc");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{program}\n{stderr}");
    assert!(stderr.contains(&format!("error {code}:")), "{program}\n{stderr}");
    assert!(!dir.join("out.c").exists(), "no C is written");
}

/// A `String` passed on to a callable-bound parameter converts to the `str`
/// the bound declares, for a capturing closure as for a plain function.
#[test]
fn should_convert_a_string_argument_of_a_closure_parameter() {
    exits(
        r#"module m;
import { String, stringOf } from std.text;
func size(v: str): i32 { return i32(len(v)); }
func one<F: func(str): i32>(f: F, s: String): i32 { return f(s); }
func two<F: func(i32, str): i32>(f: F): i32 { let s: String = stringOf("four"); return f(1, s) + f(2, s); }
func main(): i32 {
    let s: String = stringOf("abc");
    let k: i32 = 10;
    return one([k] (v: str) => i32(len(v)) + k, s) + one(size, s) + two([k] (n: i32, v: str) => n * i32(len(v)) + k);
}
"#,
        48,
    );
}

/// A dot call on a call result is returned like the same call written in the
/// free form, whether the result is a plain or an owned value.
#[test]
fn should_return_a_dot_call_on_a_call_result() {
    exits(
        r#"module m;
import { String, stringOf } from std.text;
struct P { v: i32; }
struct Name { text: String; n: i32; }
func mk(n: i32): P { return P { v: n }; }
func twice(p: P): i32 { return p.v * 2; }
func plus(p: P, n: i32): P { return P { v: p.v + n }; }
func named(n: i32): Name { return Name { text: stringOf("ab"), n: n }; }
func total(take n: Name): i32 { return i32(len(n.text)) + n.n; }
func direct(): i32 { return mk(1).twice(); }
func chained(): i32 { return mk(1).plus(2).twice(); }
func owned(): i32 { return named(5).total(); }
func main(): i32 { return direct() + chained() + owned(); }
"#,
        15,
    );
}

/// An import alias of a generic library function reaches the same instances
/// as its own name, with written and with inferred type arguments, also from
/// a generic body.
#[test]
fn should_instantiate_a_generic_library_function_under_an_alias() {
    exits(
        r#"module m;
import { Array, arrayNew as fresh, push as add, boxNew as boxed } from std.mem;
import { String, stringOf } from std.text;
func both<T>(take v: T): i32 {
    let xs: Array<T> = fresh<T>();
    add(borrow xs, v);
    return i32(len(xs));
}
func main(): i32 {
    let b = boxed<i32>(5);
    let c = boxed(stringOf("y"));
    let xs = fresh<i32>();
    add(borrow xs, 3);
    xs.add(4);
    return i32(len(xs)) + both<i32>(1) + both<String>(stringOf("x"));
}
"#,
        4,
    );
}

/// A view a call hands back reads the value it was made from. When that value
/// is a temporary of the statement, the view cannot leave the function,
/// however many calls it passed through and however they are written.
#[test]
fn should_reject_a_returned_view_of_a_temporary_behind_several_calls() {
    let prelude = "module m;\nimport { String, stringOf } from std.text;\n\
                   func own(n: i32): String { return stringOf(\"abcd\"); }\nfunc view(s: String): str { return s; }\n\
                   func same(s: str): str { return s; }\nfunc one(): i32 { return 1; }\nfunc first(s: str, n: i32): str { return s; }\n\
                   func main(): i32 { return 0; }\n";
    for body in [
        "return own(1).view().same();",
        "return same(view(own(1)));",
        "return own(1).view().same().same();",
        "if (len(p) > 0) { return own(1).view().same(); } return p;",
        "for (let i: i32 = 0; i < 2; i++) { return own(i).view().same(); } return p;",
        "let on: bool = len(p) > 0; return same(on ? view(own(1)) : p);",
        "return first(view(own(1)), one());",
        "let i: i32 = 0; return own(1).view().first(i++);",
    ] {
        rejects(&format!("{prelude}func f(p: str): str {{ {body} }}\n"), "E10030");
    }
    // A struct can carry the view out as well.
    rejects(
        "module m;\nimport { String, stringOf, toCString } from std.text;\nstruct Held { text: cstring; n: i32; }\n\
         func own(n: i32): String { return stringOf(\"abcd\"); }\nfunc hold(s: str, n: i32): Held { return Held { text: toCString(s), n: n }; }\n\
         func f(): Held { return hold(own(1), 1); }\nfunc main(): i32 { return 0; }\n",
        "E10030",
    );
    // A view of the parameter may pass through the same calls.
    exits(
        "module m;\nimport { String, stringOf } from std.text;\nfunc view(s: String): str { return s; }\n\
         func same(s: str): str { return s; }\nfunc f(s: String): str { return s.view().same().same(); }\n\
         func main(): i32 { let s: String = stringOf(\"abc\"); let v: str = f(s); return i32(len(v)); }\n",
        3,
    );
}

/// A number computed from a struct that also holds a view reads nothing after
/// the call: it leaves a function, a lambda and a loop although the temporary
/// the struct was made with is gone.
#[test]
fn should_accept_a_number_read_from_a_struct_made_with_a_temporary() {
    let prelude = "module m;\nimport { String, stringOf, toCString } from std.text;\nstruct Held { text: cstring; n: i32; }\n\
                   func own(n: i32): String { return stringOf(\"abcd\"); }\n\
                   func mk(s: str, n: i32): Held { return Held { text: toCString(\"q\"), n: i32(len(s)) + n }; }\n";
    for body in [
        "let h: Held = mk(own(1), 1); return h.n;",
        "return mk(own(1), 1).n;",
        "let h: Held = mk(own(1), 1); let n: i32 = h.n; return n;",
        "let n: i32 = 0; for (let i: i32 = 0; i < 2; i++) { let h: Held = mk(own(i), 1); n = h.n; } return n;",
        "return ((k: i32) => { let h: Held = mk(own(k), 1); return h.n; })(1);",
    ] {
        exits(&format!("{prelude}func f(): i32 {{ {body} }}\nfunc main(): i32 {{ return f(); }}\n"), 5);
    }
}

/// The text of a `static str` lives as long as the program, so it leaves a
/// function in every form although the struct it was read from also holds a
/// view of a temporary. The other view of that struct does not.
#[test]
fn should_accept_a_static_text_read_from_a_struct_made_with_a_temporary() {
    let prelude = "module m;\nimport { String, stringOf, toCString } from std.text;\nstruct Held { text: cstring; tag: static str; }\n\
                   struct Tag { tag: static str; n: i32; }\nfunc own(n: i32): String { return stringOf(\"abcd\"); }\n\
                   func mk(s: str, n: i32): Held { return Held { text: toCString(s), tag: \"tag\" }; }\n\
                   func mkTag(s: str, n: i32): Tag { return Tag { tag: \"tag\", n: n }; }\n";
    for (returns, body, read) in [
        ("static str", "return mk(own(1), 1).tag;", "r"),
        ("static str", "let h: Held = mk(own(1), 1); return h.tag;", "r"),
        ("static str", "return ((n: i32) => { let h: Held = mk(own(n), 1); return h.tag; })(1);", "r"),
        ("static str[2]", "let h: Held = mk(own(1), 1); return [\"x\", h.tag];", "r[1]"),
        ("Tag", "return mkTag(own(1), 1);", "r.tag"),
        ("Tag", "let t: Tag = mkTag(own(1), 1); return t;", "r.tag"),
        ("Tag", "let h: Held = mk(own(1), 1); return Tag { tag: h.tag, n: 2 };", "r.tag"),
    ] {
        exits(
            &format!("{prelude}func f(): {returns} {{ {body} }}\nfunc main(): i32 {{ let r: {returns} = f(); return i32(len({read})); }}\n"),
            3,
        );
    }
    rejects(&format!("{prelude}func f(): Held {{ return mk(own(1), 1); }}\nfunc main(): i32 {{ return 0; }}\n"), "E10030");
}

/// The escape of a view is judged by the called declaration, also when an
/// import gives it another name.
#[test]
fn should_reject_a_returned_view_of_a_temporary_through_an_alias() {
    for (import, call) in [("get", "get"), ("get as pick", "pick")] {
        rejects(
            &format!(
                "module m;\nimport {{ Array, arrayNew, {import} }} from std.mem;\nfunc rows(): Array<i32> {{ return arrayNew<i32>(); }}\n\
                 func f(borrow p: Array<i32>): i32[] {{ return {call}(borrow rows(), 0); }}\nfunc main(): i32 {{ return 0; }}\n"
            ),
            "E10030",
        );
    }
}

/// A module-level initializer instantiates an aliased generic function like a
/// body does.
#[test]
fn should_instantiate_an_aliased_library_function_in_an_initializer() {
    exits(
        "module m;\nimport { arrayNew as fresh } from std.mem;\nlet none: usize = len(fresh<i32>());\n\
         let bytes: usize = len(fresh<u8>()) + 3;\nfunc main(): i32 { return i32(none + bytes); }\n",
        3,
    );
}
