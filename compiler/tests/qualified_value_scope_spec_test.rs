//! Specification tests for the scope of a module-qualified function value.
//!
//! A local is visible from its declaration to the end of its block, and only
//! there it may shadow a module name (chapter 10, section 5). `c.m`
//! outside that range names the function `m` of module `c`, whatever the same
//! function body calls `c` before or after. Every program here has a local
//! `c` with a callable field `m`, so reading the wrong one still builds.
//!
//! Each case is built for the host with the strict flags and run; with
//! `RDC_ASAN=1` the program runs under AddressSanitizer.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The module every program uses: `c.m` returns its argument.
const MODULE_C: &str = "module c;\nexport func m(n: i32): i32 { return n; }\n";

/// The start of every program: a struct with a callable field `m`, and the
/// function the local's field holds, which adds 100.
const PRELUDE: &str = "module app;\nstruct S { m: func(i32): i32; }\n\
                       func other(n: i32): i32 { return n + 100; }\n\
                       func call(borrow f: func(i32): i32, n: i32): i32 { return f(n); }\n";

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir(PathBuf);

impl ScratchDir {
    /// Creates a unique directory for one program.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-valuescope-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Builds the prelude with `body` and checks the exit status of the program.
fn exits(body: &str, expected: i32) {
    let scratch = ScratchDir::new();
    let dir = scratch.0.as_path();
    std::fs::write(dir.join("main.clo"), format!("{PRELUDE}{body}")).expect("write the program");
    std::fs::write(dir.join("c.clo"), MODULE_C).expect("write the module");
    let run = |what: &str, command: &mut Command| {
        command.current_dir(dir).output().unwrap_or_else(|error| panic!("{what}: cannot run {command:?}: {error}"))
    };
    let clc = run(
        "clc",
        Command::new(env!("CARGO_BIN_EXE_clc")).args(["--profile", "host", "-o", "out.c", "main.clo", "c.clo"]),
    );
    assert_eq!(clc.status.code(), Some(0), "clc: {}", String::from_utf8_lossy(&clc.stderr));
    let mut cc = Command::new("cc");
    cc.args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o", "program", "out.c"]);
    if std::env::var_os("RDC_ASAN").is_some_and(|value| value == "1") {
        cc.args(["-fsanitize=address", "-no-pie"]);
    }
    let built = run("cc", &mut cc);
    assert_eq!(built.status.code(), Some(0), "cc: {}", String::from_utf8_lossy(&built.stderr));
    let program = run("the program", &mut Command::new(dir.join("program")));
    assert_eq!(program.status.code(), Some(expected), "stderr: {}", String::from_utf8_lossy(&program.stderr));
}

/// A local declared after the use is not yet in scope: the name keeps the
/// meaning it has outside, as a parameter does before a local shadows it.
#[test]
fn should_name_the_module_function_before_a_local_of_that_name_is_declared() {
    exits(
        "func main(): i32 {\n    let f: func(i32): i32 = c.m;\n    let c: S = S { m: other };\n    \
         return f(1) + c.m(0) - 100;\n}\n",
        1,
    );
}

/// A local of a closed block is no longer in scope, and neither is a loop's.
#[test]
fn should_name_the_module_function_after_the_block_of_a_local_of_that_name() {
    exits(
        "func main(): i32 {\n    let sum: i32 = 0;\n    { let c: S = S { m: other }; sum += c.m(0); }\n    \
         let all: S[2] = [S { m: other }, S { m: other }];\n    for (borrow c in all) { sum += c.m(0); }\n    \
         let f: func(i32): i32 = c.m;\n    return f(2) + call(c.m, 3) + sum - 300;\n}\n",
        5,
    );
}

/// The two branches of a conditional statement have their own scopes.
#[test]
fn should_name_the_module_function_in_the_branch_without_the_local() {
    exits(
        "func pick(on: bool): i32 {\n    let f: func(i32): i32 = other;\n    \
         if (on) { let c: S = S { m: other }; f = c.m; } else { f = c.m; }\n    return f(4);\n}\n\
         func main(): i32 { return pick(false) + pick(true) - 104; }\n",
        4,
    );
}

/// In its own scope the local, parameter or capture shadows the module.
#[test]
fn should_read_the_field_where_a_local_of_that_name_is_in_scope() {
    exits(
        "func read(c: S): i32 { let f: func(i32): i32 = c.m; return f(0); }\n\
         func main(): i32 {\n    let c: S = S { m: other };\n    let f: func(i32): i32 = c.m;\n    \
         return f(1) + ([c] (n: i32) => call(c.m, n))(2) + read(c) - 300;\n}\n",
        3,
    );
}
