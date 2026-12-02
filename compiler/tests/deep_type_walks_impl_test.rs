//! Implementation tests for the deep type walks: emitted shapes and
//! diagnostic sites the specification cases do not pin.
//!
//! Each case runs the built `clc` on a generated program under a time limit
//! and, for an accepted program, builds the emitted C with the strict host
//! flags and runs it.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long one compiler or program run may take before the case fails.
const TIMEOUT: Duration = Duration::from_secs(10);

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-dtwi-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }

    /// Writes `text` to `name` inside the directory and returns its path.
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path.join(name);
        std::fs::write(&path, text).unwrap_or_else(|err| panic!("cannot write {}: {err}", path.display()));
        path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Runs a command to completion under [`TIMEOUT`], failing the case on a
/// hang or a signal. The output goes to files, so a long diagnostic stream
/// cannot block the child.
fn bounded(tag: &str, command: &mut Command) -> Output {
    let capture = ScratchDir::new(&format!("{tag}-io"));
    let stdout_path = capture.path.join("stdout");
    let stderr_path = capture.path.join("stderr");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&stdout_path).expect("create the stdout capture"))
        .stderr(std::fs::File::create(&stderr_path).expect("create the stderr capture"))
        .spawn()
        .unwrap_or_else(|err| panic!("{tag}: cannot spawn: {err}"));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for the child") {
            break status;
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{tag}: did not finish within {TIMEOUT:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.code().is_some(), "{tag}: ended by a signal: {status:?}");
    Output {
        status,
        stdout: std::fs::read(&stdout_path).unwrap_or_default(),
        stderr: std::fs::read(&stderr_path).unwrap_or_default(),
    }
}

/// Compiles the files, the first being the entry, for the host profile;
/// returns the run and the emitted C path.
fn compile(tag: &str, scratch: &ScratchDir, files: &[(&str, &str)]) -> (Output, PathBuf) {
    let c_path = scratch.path.join("out.c");
    let mut command = Command::new(env!("CARGO_BIN_EXE_clc"));
    command.args(["--profile", "host", "-o"]).arg(&c_path);
    for (name, text) in files {
        command.arg(scratch.write(name, text));
    }
    (bounded(tag, &mut command), c_path)
}

/// The error lines of a compiler run, each with the location line after it.
fn errors(output: &Output) -> Vec<(String, String)> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_with("error "))
        .map(|(index, line)| {
            let location = lines
                .get(index + 1)
                .and_then(|next| next.trim_start().strip_prefix("--> "))
                .unwrap_or_default();
            ((*line).to_owned(), location.to_owned())
        })
        .collect()
}

/// Compiles a one-file program, builds it with the strict host flags, runs
/// it, and returns its trimmed standard output.
fn accept_and_run(tag: &str, source: &str) -> String {
    let scratch = ScratchDir::new(tag);
    let (output, c_path) = compile(tag, &scratch, &[("main.clo", source)]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{tag}: rejected:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let program = scratch.path.join("prog");
    let built = bounded(
        tag,
        Command::new("cc")
            .args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o"])
            .arg(&program)
            .arg(&c_path),
    );
    assert!(built.status.success(), "{tag}: cc rejected the C:\n{}", String::from_utf8_lossy(&built.stderr));
    let run = bounded(tag, &mut Command::new(&program));
    assert_eq!(run.status.code(), Some(0), "{tag}: exit {:?}", run.status);
    String::from_utf8_lossy(&run.stdout).trim().to_owned()
}

/// Compiles a set of files and asserts the run was rejected with exactly the
/// expected (first-line prefix, location suffix) errors, in order.
fn rejects_with(tag: &str, files: &[(&str, &str)], expected: &[(&str, &str)]) {
    let scratch = ScratchDir::new(tag);
    let (output, c_path) = compile(tag, &scratch, files);
    assert_ne!(output.status.code(), Some(0), "{tag}: must be rejected");
    assert!(!c_path.exists(), "{tag}: no C for a rejected program");
    let seen = errors(&output);
    assert_eq!(
        seen.len(),
        expected.len(),
        "{tag}: expected {expected:?}; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for ((line, location), (want, at)) in seen.iter().zip(expected) {
        assert!(line.starts_with(want), "{tag}: expected `{want}`, saw `{line}`");
        assert!(location.ends_with(at), "{tag}: `{line}` expected at {at}, saw {location}");
    }
}

/// Wraps declarations and `main` statements in a one-module program.
fn program(declarations: &str, statements: &str) -> String {
    format!("module m;\n\nimport {{ println }} from std.io;\n\n{declarations}\nfunc main(): i32 {{\n{statements}    return 0;\n}}\n")
}

/// The `main.clo` location of the first `needle` on 1-based `line`.
fn at(source: &str, line: usize, needle: &str) -> String {
    let text = source.lines().nth(line - 1).expect("the line exists");
    let column = text.find(needle).expect("the needle is on the line") + 1;
    format!("main.clo:{line}:{column}")
}

#[test]
fn should_fold_an_offsetof_extent_of_an_earlier_field_of_the_same_struct() {
    // Each extent measures a field that does not move with the extent, so
    // it folds exactly as when the measured struct is declared elsewhere.
    let source = program(
        "struct A { v: u32; w: u32; x: u8[offsetof(A, w)]; }\n\
         struct S { c: u32; b: u32; z: u8[usize(E.k)]; }\n\
         enum E: u32 { k = offsetof(S, b) }\n\
         struct K { c: u32; b: u32; z: u8[N]; }\n\
         const N: usize = offsetof(K, b);\n\
         struct T { c: u32; b: u32; s: U; }\n\
         struct U { pad: u32; z: u8[offsetof(T, b)]; }\n",
        "    let a: A = A {};\n    let s: S = S {};\n    let k: K = K {};\n    let t: T = T {};\n    println($\"{len(a.x)} {len(s.z)} {len(k.z)} {len(t.s.z)}\");\n",
    );
    assert_eq!(accept_and_run("offsetof-prefix", &source), "4 4 4 4");
}

#[test]
fn should_report_an_offsetof_extent_that_moves_the_field_it_measures() {
    let source = program("struct A { v: u32; x: u8[offsetof(A, w)]; w: u32; }\n", "");
    rejects_with(
        "offsetof-cycle",
        &[("main.clo", &source)],
        &[("error E10224: expression is not constant", &at(&source, 5, "offsetof"))],
    );
}

#[test]
fn should_report_each_extent_of_a_cycle_through_a_nested_sizeof() {
    let single = program("struct A { x: u8[sizeof(u8[sizeof(A)])]; v: u32; }\n", "");
    rejects_with(
        "nested-self",
        &[("main.clo", &single)],
        &[("error E10224: expression is not constant", &at(&single, 5, "sizeof"))],
    );
    let pair = program(
        "struct A { x: u8[sizeof(u8[sizeof(B)])]; }\nstruct B { y: u8[sizeof(A)]; }\n",
        "",
    );
    rejects_with(
        "nested-pair",
        &[("main.clo", &pair)],
        &[
            ("error E10224: expression is not constant", &at(&pair, 5, "sizeof")),
            ("error E10224: expression is not constant", &at(&pair, 6, "sizeof")),
        ],
    );
}

#[test]
fn should_report_a_too_large_struct_only_at_the_declaration_the_table_keeps() {
    // Two modules declare `S`; the table keeps the module loaded last
    // (`X`), and only that declaration is measured.
    let app = "module App;\n\nstruct S { x: u8; }\n\nfunc main(): i32 {\n    return 0;\n}\n";
    let lib = "module X;\n\nexport struct S { a: u8[2147483647]; b: u8; }\n";
    rejects_with(
        "duplicate-name",
        &[("app.clo", app), ("x.clo", lib)],
        &[
            ("error E11101: duplicate declaration of 'S'", "x.clo:3:15"),
            ("error E11202: type 'S' is too large for profile 'host' (2147483648 bytes)", "x.clo:3:15"),
        ],
    );
}

#[test]
fn should_report_a_generic_declarations_too_large_field_once() {
    let source = program(
        "struct G<T> { a: u8[2147483648]; v: T; }\nfunc f(borrow g: G<u8>): i32 { return 0; }\n",
        "",
    );
    rejects_with(
        "generic-field",
        &[("main.clo", &source)],
        &[(
            "error E11202: type 'u8[2147483648]' is too large for profile 'host' (2147483648 bytes)",
            &at(&source, 5, "u8[2147483648]"),
        )],
    );
}

#[test]
fn should_fold_an_offsetof_extent_that_measures_its_own_field() {
    // The field's own extent does not move it: only the fields before it
    // and its alignment do, so a header can pad itself to a fixed size.
    let source = program(
        "struct Hdr { magic: u32; len: u16; pad: u8[8 - offsetof(Hdr, pad)]; }\n\
         struct A { v: u32; x: u8[offsetof(A, x)]; }\n",
        "    let h: Hdr = Hdr {};\n    let a: A = A {};\n    println($\"{len(h.pad)} {len(a.x)} {sizeof(Hdr)}\");\n",
    );
    assert_eq!(accept_and_run("offsetof-own", &source), "2 4 8");
}

#[test]
fn should_fold_an_enum_member_extent_before_a_later_member_that_measures_it() {
    // An extent reads `E.a`; a later member measures the struct that holds
    // the extent. Each member is folded only from the members before it.
    let source = program(
        "enum E: u32 { a = 4, b = sizeof(S) }\n\
         struct S { x: u8[usize(E.a)]; }\n\
         enum F: u32 { a = 4, k = offsetof(T, d) }\n\
         struct T { c: u8[usize(F.a)]; d: u32; }\n",
        "    let s: S = S {};\n    let t: T = T {};\n    println($\"{len(s.x)} {u32(E.b)} {len(t.c)} {u32(F.k)}\");\n",
    );
    assert_eq!(accept_and_run("enum-prefix", &source), "4 4 4 4");
}

#[test]
fn should_report_a_cyclic_extent_as_not_constant_before_its_value() {
    // The extent measures a field it moves; a fold around the cycle gives a
    // value that is not positive on the host layout, but the cycle decides.
    let source = program("struct A { v: u32; x: u8[24 - offsetof(A, w)]; w: u32; }\n", "");
    rejects_with(
        "cycle-first",
        &[("main.clo", &source)],
        &[("error E10224: expression is not constant", &at(&source, 5, "24"))],
    );
}

#[test]
fn should_measure_each_level_of_a_long_generic_chain_once() {
    // One struct per level measures that level's instance in an extent. Each
    // instance is measured once and kept, so the extents cost time linear in
    // the chain, not quadratic.
    let mut declarations = String::from("struct S0<T> { v: T; }\n");
    for level in 1..=1500 {
        declarations.push_str(&format!("struct S{level}<T> {{ f: S{}<T>; }}\n", level - 1));
        declarations.push_str(&format!("struct B{level} {{ b: u8[sizeof(S{level}<u16>)]; }}\n"));
    }
    let source = program(&declarations, "    let b: B1500 = B1500 {};\n    println($\"{len(b.b)}\");\n");
    assert_eq!(accept_and_run("chain-queries", &source), "2");
}
