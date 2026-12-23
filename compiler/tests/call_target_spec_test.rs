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
            cc.arg("-fsanitize=address");
        }
        let built = run("cc", &mut cc);
        assert_eq!(built.status.code(), Some(0), "cc: {}", String::from_utf8_lossy(&built.stderr));
        let ran = run("the program", &mut Command::new(dir.join("program")));
        assert_eq!(ran.status.code(), Some(expected), "stderr: {}", String::from_utf8_lossy(&ran.stderr));
    }
}

/// A `String` passed on to a callable-bound parameter converts to the `str`
/// the bound declares, for a capturing closure as for a plain function.
#[test]
#[ignore = "a closure parameter's signature does not reach its arguments (issue #357)"]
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
#[ignore = "the receiver of a returned dot call stays nested (issue #359)"]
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
#[ignore = "an alias records no instance (issue #360)"]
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
    let xs = fresh<i32>();
    add(borrow xs, 3);
    add(borrow xs, 4);
    return unsafe *b + i32(len(xs)) + both<i32>(1) + both<String>(stringOf("x"));
}
"#,
        9,
    );
}
