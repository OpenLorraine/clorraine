//! Implementation tests for the deep type walks: emitted shapes and
//! diagnostic sites the specification cases do not pin.
//!
//! Each case runs the built `clc` on a generated program under a CPU-time limit
//! and, for an accepted program, builds the emitted C with the strict host
//! flags and runs it.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How much CPU time one compiler or program run may use before the case
/// fails.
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

/// How many times [`TIMEOUT`] a run may take on the wall clock before the
/// case fails as a process that blocks without computing.
const WALL_FACTOR: u32 = 12;

/// The signal the kernel sends a process that passes its CPU-time limit.
const SIGXCPU: i32 = 24;

/// Runs a command to completion under [`TIMEOUT`] of CPU time, failing the
/// case on a hang or a signal. The kernel enforces the limit through the
/// shell's `ulimit -S -t`, so a host loaded by other jobs does not fail a run
/// that a quiet one passes; the wall clock only catches a process that
/// blocks. The output goes to files, so a long diagnostic stream cannot block
/// the child.
fn bounded(tag: &str, command: &mut Command) -> Output {
    let capture = ScratchDir::new(&format!("{tag}-io"));
    let stdout_path = capture.path.join("stdout");
    let stderr_path = capture.path.join("stderr");
    let mut limited = Command::new("sh");
    limited
        .arg("-c")
        .arg("ulimit -S -t \"$1\" && shift && exec \"$@\"")
        .arg("sh")
        .arg(TIMEOUT.as_secs().to_string())
        .arg(command.get_program())
        .args(command.get_args());
    for (key, value) in command.get_envs() {
        match value {
            Some(value) => limited.env(key, value),
            None => limited.env_remove(key),
        };
    }
    if let Some(dir) = command.get_current_dir() {
        limited.current_dir(dir);
    }
    let mut child = limited
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&stdout_path).expect("create the stdout capture"))
        .stderr(std::fs::File::create(&stderr_path).expect("create the stderr capture"))
        .spawn()
        .unwrap_or_else(|err| panic!("{tag}: cannot spawn: {err}"));
    let started = Instant::now();
    let wall = TIMEOUT * WALL_FACTOR;
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for the child") {
            break status;
        }
        if started.elapsed() > wall {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{tag}: did not finish within {wall:?} of wall time");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    {
        use std::os::unix::process::ExitStatusExt;
        assert!(status.signal() != Some(SIGXCPU), "{tag}: did not finish within {TIMEOUT:?} of CPU time");
    }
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
    // The inner extent that does not fold is the one reported, at itself,
    // not the `sizeof` around it.
    let single = program("struct A { x: u8[sizeof(u8[sizeof(A)])]; v: u32; }\n", "");
    rejects_with(
        "nested-self",
        &[("main.clo", &single)],
        &[("error E10224: expression is not constant", &at(&single, 5, "sizeof(A)"))],
    );
    let pair = program(
        "struct A { x: u8[sizeof(u8[sizeof(B)])]; }\nstruct B { y: u8[sizeof(A)]; }\n",
        "",
    );
    rejects_with(
        "nested-pair",
        &[("main.clo", &pair)],
        &[
            ("error E10224: expression is not constant", &at(&pair, 5, "sizeof(B)")),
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

#[test]
fn should_pass_a_borrow_parameter_of_an_owner_32_levels_deep_by_pointer() {
    // The first depth the old duplicability walk got wrong: past its cutoff
    // the struct counted as copyable and the parameter was passed by value.
    let mut declarations = String::from("import { stringOf } from std.text;\nstruct S0 { s: String; }\nfunc mk0(): S0 { return S0 { s: stringOf(\"x\") }; }\n");
    for level in 1..=32 {
        declarations.push_str(&format!("struct S{level} {{ a: S{p}; }}\nfunc mk{level}(): S{level} {{ return S{level} {{ a: mk{p}() }}; }}\n", p = level - 1));
    }
    declarations.push_str("func look(borrow x: S32): i32 { return 1; }\n");
    let source = program(&declarations, "    let v: S32 = mk32();\n    println($\"{look(v)}\");\n");
    let scratch = ScratchDir::new("borrow-32");
    let (output, c_path) = compile("borrow-32", &scratch, &[("main.clo", &source)]);
    assert_eq!(output.status.code(), Some(0), "borrow-32: rejected:\n{}", String::from_utf8_lossy(&output.stderr));
    let emitted = std::fs::read_to_string(&c_path).expect("the emitted C");
    assert!(emitted.contains("look(ClS32 *"), "borrow-32: the prototype of `look` must take a pointer");
    assert_eq!(accept_and_run("borrow-32-run", &source), "1");
}

#[test]
fn should_report_only_the_extent_of_a_cycle_that_runs_through_it() {
    // `W<A>` would hold `A` inline only through an extent that measures `A`,
    // so the extent is a size cycle and stays unfolded: the type stage
    // reports it as not constant, and no struct contains itself.
    let source = program("struct W<T> { v: T[sizeof(A)]; }\nstruct A { w: W<A>; }\n", "");
    rejects_with(
        "unfolded-cycle",
        &[("main.clo", &source)],
        &[("error E10224: expression is not constant", &at(&source, 5, "sizeof"))],
    );
}

#[test]
fn should_name_every_hop_of_a_by_value_cycle_longer_than_the_instance_budget() {
    let declarations: String = (0..4097).map(|i| format!("struct C{i} {{ a: C{}; }}\n", (i + 1) % 4097)).collect();
    let source = program(&declarations, "");
    let scratch = ScratchDir::new("ring-4097");
    let (output, _) = compile("ring-4097", &scratch, &[("main.clo", &source)]);
    let seen = errors(&output);
    assert_eq!(seen.len(), 1, "ring-4097: one error; saw {seen:?}");
    let hops: Vec<String> = (0..4097).map(|i| format!("'C{i}.a'")).collect();
    assert_eq!(seen[0].0, format!("error E10228: struct 'C0' contains itself by value through {}", hops.join(", ")));
}

#[test]
fn should_check_a_generic_chain_that_wraps_its_argument_in_linear_time() {
    // Each level wraps the argument once more, so the instance a field names
    // reaches the instance bounds a few levels further down. The size check
    // measures what a declaration writes once; it does not measure the chain
    // below each field again for every declaration, whether the leaf holds
    // the argument inline or behind a pointer.
    for (tag, leaf) in [("wrap-chain", "v: T;"), ("wrap-chain-raw", "p: raw T;"), ("wrap-chain-box", "b: Box<T>?;")] {
        let mut declarations = format!("struct W<T> {{ v: T; }}\nstruct S0<T> {{ {leaf} }}\n");
        for level in 1..=1000 {
            declarations.push_str(&format!("struct S{level}<T> {{ f: S{}<W<T>>; }}\n", level - 1));
        }
        let source = program(&declarations, "");
        let scratch = ScratchDir::new(tag);
        let (output, _) = compile(tag, &scratch, &[("main.clo", &source)]);
        assert_eq!(output.status.code(), Some(0), "{tag}: rejected:\n{}", String::from_utf8_lossy(&output.stderr));
    }
}

#[test]
fn should_report_a_view_box_at_every_instance_of_a_long_chain_in_linear_time() {
    // Every instance `H_i<str>` holds the same `Box<str>`; each report reuses
    // the search below it instead of walking the chain again.
    let mut declarations = "struct H0<T> { b: Box<T>?; }\n".to_owned();
    for level in 1..=2000 {
        declarations.push_str(&format!("struct H{level}<T> {{ a: H{}<T>; }}\n", level - 1));
    }
    declarations.push_str("func h(take x: H2000<str>): i32 { return 1; }\n");
    let source = program(&declarations, "");
    let scratch = ScratchDir::new("view-box-chain");
    let (output, _) = compile("view-box-chain", &scratch, &[("main.clo", &source)]);
    let seen = errors(&output);
    assert_eq!(seen.len(), 2001, "view-box-chain: one E10227 per instance");
    assert!(seen.iter().all(|(line, _)| line == "error E10227: view-typed box element is not allowed"));
}

#[test]
fn should_bound_the_box_rule_search_on_raw_chains_that_branch_or_double() {
    // Every instance holds the next ones only behind `raw`, so the type is
    // finite to declare, but its instances branch (or their argument
    // doubles) at every level. The search for the boxed overlay at the
    // bottom stays within the instance bounds and budget: it finds the
    // overlay where it lies within them, and otherwise leaves the use to the
    // instance collector's E10305.
    let head = "struct Ov { r: volatile u16; }\nstruct A<T> { v: T; }\nstruct B<T> { v: T; }\nstruct P<X, Y> { a: X; b: Y; }\nstruct S0<T> { b: Box<T>?; }\n";
    for (tag, field, levels, code) in [
        ("raw-branch-20", "a: raw S{p}<A<T>>; b: raw S{p}<B<T>>;", 20, "E10207"),
        ("raw-double-20", "f: raw S{p}<P<T, T>>;", 20, "E10305"),
    ] {
        let mut declarations = head.to_owned();
        for level in 1..=levels {
            let fields = field.replace("{p}", &(level - 1).to_string());
            declarations.push_str(&format!("struct S{level}<T> {{ {fields} }}\n"));
        }
        declarations.push_str(&format!("func p(take x: Box<S{levels}<Ov>>): i32 {{ return 1; }}\n"));
        let source = program(&declarations, "");
        let scratch = ScratchDir::new(tag);
        let (output, _) = compile(tag, &scratch, &[("main.clo", &source)]);
        let seen = errors(&output);
        assert!(!seen.is_empty(), "{tag}: must be rejected");
        assert!(seen.iter().all(|(line, _)| line.starts_with(&format!("error {code}:"))), "{tag}: expected only {code}; saw {seen:?}");
    }
}

#[test]
fn should_report_a_view_box_at_every_instance_of_a_chain_with_raw_cycles_in_linear_time() {
    // Each level also points at itself through `raw`, so each search meets
    // the level it started from again; the answer is still kept for the
    // levels below and reused.
    let mut declarations = "struct H0<T> { b: Box<T>?; }\n".to_owned();
    for level in 1..=2000 {
        declarations.push_str(&format!("struct H{level}<T> {{ s: raw H{level}<T>; a: H{}<T>; }}\n", level - 1));
    }
    declarations.push_str("func h(take x: H2000<str>): i32 { return 1; }\n");
    let source = program(&declarations, "");
    let scratch = ScratchDir::new("view-box-raw-cycles");
    let (output, _) = compile("view-box-raw-cycles", &scratch, &[("main.clo", &source)]);
    let seen = errors(&output);
    assert_eq!(seen.len(), 2001, "view-box-raw-cycles: one E10227 per instance");
    assert!(seen.iter().all(|(line, _)| line == "error E10227: view-typed box element is not allowed"));
}

#[test]
fn should_name_the_same_violation_whichever_instance_of_a_raw_cycle_is_checked_first() {
    // `A` and `M` point at each other through `raw`. Each instance reports
    // the violation its own search finds first (A: the overlay behind `M.c`;
    // M: the view behind `A.b`), whichever of the two the program names
    // first.
    let declarations = "struct Ov2 { r: volatile u16; }\nstruct A<T, U> { m: raw M<T, U>; b: Box<T>?; }\nstruct M<T, U> { a: raw A<T, U>; c: Box<U>?; }\n";
    for (tag, use_line) in [
        ("raw-cycle-m-first", "func f(x: raw M<str, Ov2>): i32 { return 1; }\n"),
        ("raw-cycle-a-first", "func g(x: raw A<str, Ov2>): i32 { return 1; }\n"),
    ] {
        let source = program(&format!("{declarations}{use_line}"), "");
        let scratch = ScratchDir::new(tag);
        let (output, _) = compile(tag, &scratch, &[("main.clo", &source)]);
        let mut seen: Vec<(String, String)> = errors(&output)
            .into_iter()
            .map(|(line, location)| {
                let at = location.rfind("main.clo").expect("a main.clo location");
                (line, location[at..].to_owned())
            })
            .collect();
        seen.sort();
        assert_eq!(
            seen,
            vec![
                ("error E10207: overlay type 'Ov2' cannot be used by value".to_owned(), at(&source, 6, "A<T, U> {")),
                ("error E10227: view-typed box element is not allowed".to_owned(), at(&source, 7, "M<T, U> {")),
            ],
            "{tag}"
        );
    }
}

// ---------------------------------------------------------------------------
// Drop helpers: the helper text, the joint prototype block, the array helper,
// the reserved names, and the forced switch.
// ---------------------------------------------------------------------------

/// Compiles one host program, with every droppable struct and fixed array
/// released through a helper when `forced` is set; returns the run and the
/// emitted C path.
fn compile_mode(tag: &str, scratch: &ScratchDir, source: &str, forced: bool) -> (Output, PathBuf) {
    let c_path = scratch.path.join("out.c");
    let mut command = Command::new(env!("CARGO_BIN_EXE_clc"));
    command.args(["--profile", "host", "-o"]).arg(&c_path).arg(scratch.write("main.clo", source));
    if forced {
        command.env("CLORRAINE_FORCE_DROP_HELPERS", "1");
    } else {
        command.env_remove("CLORRAINE_FORCE_DROP_HELPERS");
    }
    (bounded(tag, &mut command), c_path)
}

/// The emitted C of an accepted program in the given mode, after a strict
/// host build of it; with `run`, the program's standard output too.
fn emit_build_mode(tag: &str, source: &str, forced: bool, run: bool) -> (String, String) {
    let scratch = ScratchDir::new(tag);
    let (output, c_path) = compile_mode(tag, &scratch, source, forced);
    assert_eq!(output.status.code(), Some(0), "{tag}: rejected:\n{}", String::from_utf8_lossy(&output.stderr));
    let emitted = std::fs::read_to_string(&c_path).expect("the emitted C");
    let program = scratch.path.join("prog");
    let built = bounded(
        tag,
        Command::new("cc")
            .args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o"])
            .arg(&program)
            .arg(&c_path),
    );
    assert!(built.status.success(), "{tag}: cc rejected the C:\n{}", String::from_utf8_lossy(&built.stderr));
    if !run {
        return (emitted, String::new());
    }
    let ran = bounded(tag, &mut Command::new(&program));
    assert_eq!(ran.status.code(), Some(0), "{tag}: exit {:?}", ran.status);
    (emitted, String::from_utf8_lossy(&ran.stdout).trim().to_owned())
}

#[test]
fn should_release_a_small_struct_through_a_helper_only_when_forced() {
    let source = program("struct S0 { s: String; n: i32; }\nfunc eat(take x: S0): void { }\n", "    println(\"end\");\n");
    let (normal, _) = emit_build_mode("helper-small", &source, false, false);
    assert!(!normal.contains("cl_drop__"), "a small struct keeps its inline drop");
    let (forced, _) = emit_build_mode("helper-small-forced", &source, true, false);
    assert!(forced.contains("static inline int cl_drop__S0(ClS0 *__cl_p);\n"), "the helper prototype; emitted:\n{forced}");
    assert!(
        forced.contains(
            "static inline int cl_drop__S0(ClS0 *__cl_p)\n{\n    if ((*__cl_p).s) { FreeString((*__cl_p).s); }\n    (*__cl_p).s = NULL;\n    return 0;\n}\n"
        ),
        "the helper releases each owned field through its pointer and empties it"
    );
    assert!(forced.contains("    cl_drop__S0(&(x));\n"), "the drop of `x` calls the helper");
}

#[test]
fn should_declare_every_box_and_drop_helper_before_any_helper_body() {
    let source = program(
        "import { boxNew } from std.mem;\nimport { stringOf } from std.text;\n\
         struct T { l: Box<T>?; s: String; }\n\
         func leaf(): T { return T { l: null, s: stringOf(\"x\") }; }\n",
        "    let t: T = T { l: boxNew<T>(leaf()), s: stringOf(\"y\") };\n    println(\"end\");\n",
    );
    let (forced, out) = emit_build_mode("helper-box", &source, true, true);
    assert_eq!(out, "end");
    let position = |needle: &str| forced.find(needle).unwrap_or_else(|| panic!("`{needle}` is emitted:\n{forced}"));
    let first_body = position("static inline void *cl_box_alloc__T(void)\n{");
    for prototype in [
        "static inline void *cl_box_alloc__T(void);",
        "static inline void cl_box_drop__T(void *__cl_box);",
        "static inline int cl_drop__T(ClT *__cl_p);",
    ] {
        assert!(position(prototype) < first_body, "`{prototype}` precedes every helper body");
    }
    assert!(forced.contains("    cl_drop__T(&((*(ClT *)__cl_box)));\n"), "the box helper releases its element through the struct helper");
    assert!(forced.contains("    if ((*__cl_p).l) { cl_box_drop__T((*__cl_p).l); }\n"), "the struct helper releases its box");
}

#[test]
fn should_release_a_large_fixed_array_through_one_loop() {
    let source = program("struct A { n: i32; t: String[100]; }\n", "    let a: A = A {};\n    println($\"{a.n}\");\n");
    let (emitted, out) = emit_build_mode("helper-array", &source, false, true);
    assert_eq!(out, "0");
    assert!(
        emitted.contains(
            "static inline int cl_drop_arr__arr100_String(ClString *__cl_p)\n{\n    usize __cl_i = 0;\n    while (__cl_i < 100) {\n"
        ),
        "the array helper loops over its elements; emitted:\n{emitted}"
    );
    assert!(emitted.contains("    cl_drop_arr__arr100_String(a.t);\n"), "the drop of `a` calls the array helper");
    assert!(!emitted.contains("a.t[99]"), "no element is released one by one");
}

#[test]
fn should_reject_an_ffi_declaration_that_spells_an_emitted_drop_helper() {
    let source = program(
        "struct A { n: i32; t: String[100]; }\nffi lib {\n    func cl_drop_arr__arr100_String(n: i32): void;\n}\n",
        "    let a: A = A {};\n    println($\"{a.n}\");\n",
    );
    rejects_with(
        "helper-ffi",
        &[("main.clo", &source)],
        &[("error E11101: duplicate declaration of 'cl_drop_arr__arr100_String'", &at(&source, 7, "cl_drop_arr__"))],
    );
}

#[test]
fn should_keep_one_symbol_for_a_generic_function_named_like_a_drop_helper() {
    let source = program(
        "import { stringOf } from std.text;\nstruct S0 { s: String; n: i32; }\nfunc drop<T>(take x: T): i32 { return 1; }\n",
        "    let v: i32 = drop(S0 { s: stringOf(\"a\"), n: 1 });\n    println($\"{v}\");\n",
    );
    let symbol = |emitted: &str| -> String {
        let at = emitted.find("cl_drop__S0__").expect("the instance is renamed out of the helper family");
        emitted[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect()
    };
    let (normal, out) = emit_build_mode("generic-drop", &source, false, true);
    assert_eq!(out, "1");
    let (forced, out) = emit_build_mode("generic-drop-forced", &source, true, true);
    assert_eq!(out, "1");
    assert_eq!(symbol(&normal), symbol(&forced), "the instance keeps one symbol in both modes");
    assert!(forced.contains("static inline int cl_drop__S0(ClS0 *__cl_p)"), "the forced helper is emitted beside it");
}

#[test]
fn should_not_let_a_drop_helper_hide_a_user_function_named_like_its_parameter() {
    let source = program(
        "handle Res freedBy p;\nffi lib {\n    func p(take r: Res): void;\n}\nstruct Pair { a: Res; b: Res; }\nfunc eat(take x: Pair): void { }\n",
        "",
    );
    let scratch = ScratchDir::new("helper-shadow");
    let (output, c_path) = compile_mode("helper-shadow", &scratch, &source, true);
    assert_eq!(output.status.code(), Some(0), "helper-shadow: rejected:\n{}", String::from_utf8_lossy(&output.stderr));
    let built = bounded(
        "helper-shadow",
        Command::new("cc")
            .args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-c", "-o"])
            .arg(scratch.path.join("out.o"))
            .arg(&c_path),
    );
    assert!(built.status.success(), "helper-shadow: cc rejected the C:\n{}", String::from_utf8_lossy(&built.stderr));
}

#[test]
fn should_record_the_boxed_elements_of_a_long_ring_in_linear_time() {
    // Each of the 20,000 structs boxes a different element; recording them
    // with a scan of the ones already recorded took about 17 s of CPU.
    let k = 20_000;
    let mut decls = String::new();
    for i in 0..k {
        let extra = if i == k - 1 { " p: raw u8;" } else { "" };
        decls.push_str(&format!("struct C{i} {{ n: Box<C{}>?; b: raw C{};{extra} }}\n", (i + 1) % k, (i + k - 1) % k));
    }
    let source = program(&decls, "");
    let scratch = ScratchDir::new("ring-boxes");
    let (output, _) = compile("ring-boxes", &scratch, &[("main.clo", &source)]);
    assert_eq!(output.status.code(), Some(0), "ring-boxes: rejected:\n{}", String::from_utf8_lossy(&output.stderr));
}
