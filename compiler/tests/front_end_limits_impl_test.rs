//! Implementation tests for the front end's limits and checks.
//!
//! These pin internals behind the specification suite: the per-construct
//! nesting boundaries, the height and descent bounds the parser keeps, the
//! one-attempt rule for speculative parses, the large-stack compiler thread,
//! and the checks that keep instantiation and literal typing bounded. Cases
//! that run at the nesting limit spawn the binary or run on the compiler's
//! own large-stack helper, never on the test harness's small thread.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use clc::stack::{spawn_with_stack, COMPILER_STACK_BYTES};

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
            "clc-fel-impl-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }

    /// Writes `text` to `name` inside the directory and returns its path.
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path.join(name);
        std::fs::write(&path, text)
            .unwrap_or_else(|err| panic!("cannot write {}: {err}", path.display()));
        path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// A program whose `main` holds `body`, after `decls`.
fn program(decls: &str, body: &str) -> String {
    format!("module m;\n\n{decls}\nfunc main(): i32 {{\n{body}    return 0;\n}}\n")
}

/// One counted construct: its name and a generator for a given count.
type Construct = (&'static str, fn(usize) -> String);

/// The counted constructs with the largest count the parser accepts. Each
/// count puts the deepest node at exactly level 1,024 (or the written type
/// at exactly 64 levels); the constructs that cost two levels per
/// repetition (a call around a literal, a member over a call) stop near 510.
fn constructs() -> Vec<(Construct, usize)> {
    fn calls(n: usize) -> String {
        program("func id(x: i32): i32 { return x; }\n", &format!("    let x: i32 = {}1{};\n", "id(".repeat(n), ")".repeat(n)))
    }
    fn plus(n: usize) -> String {
        program("", &format!("    let x: i32 = {};\n", vec!["1"; n].join(" + ")))
    }
    fn parens(n: usize) -> String {
        program("", &format!("    let x: i32 = {}1{};\n", "(".repeat(n), ")".repeat(n)))
    }
    fn blocks(n: usize) -> String {
        program("", &format!("    {}{}\n", "{ ".repeat(n), "} ".repeat(n)))
    }
    fn else_if(n: usize) -> String {
        let chain: Vec<String> = (0..n).map(|i| format!("if (v == {i}) {{ x = {i}; }}")).collect();
        program("", &format!("    let v: i32 = 0;\n    let x: i32 = 0;\n    {}\n", chain.join(" else ")))
    }
    fn struct_literals(n: usize) -> String {
        let mut text = "1".to_owned();
        for _ in 0..n {
            text = format!("g(S {{ v: {text} }})");
        }
        program("struct S { v: i32; }\nfunc g(s: S): i32 { return s.v; }\n", &format!("    let x: i32 = {text};\n"))
    }
    fn array_literals(n: usize) -> String {
        let mut text = "1".to_owned();
        for _ in 0..n {
            text = format!("f([{text}])");
        }
        program("func f(a: i32[1]): i32 { return a[0]; }\n", &format!("    let x: i32 = {text};\n"))
    }
    fn prefix(n: usize) -> String {
        program("", &format!("    let x: i32 = {}1;\n", "- ".repeat(n)))
    }
    fn postfix(n: usize) -> String {
        program("func id(x: i32): i32 { return x; }\n", &format!("    let x: i32 = 1{};\n", ".id()".repeat(n)))
    }
    fn conditional(n: usize) -> String {
        program("", &format!("    let c: bool = true;\n    let x: i32 = {}0;\n", "c ? 1 : ".repeat(n)))
    }
    fn call_field(n: usize) -> String {
        let mut text = "1".to_owned();
        for _ in 0..n {
            text = format!("mk({text}).v");
        }
        program("struct S { v: i32; }\nfunc mk(x: i32): S { return S { v: x }; }\n", &format!("    let x: i32 = {text};\n"))
    }
    fn assignments(n: usize) -> String {
        program("", &format!("    let x: i32 = 0;\n    {}1;\n", "x = ".repeat(n)))
    }
    fn types(n: usize) -> String {
        program(&format!("struct W<T> {{ v: T; }}\nfunc wrapped(w: {}i32{}): i32 {{ return 0; }}\n", "W<".repeat(n), ">".repeat(n)), "")
    }
    fn array_types(n: usize) -> String {
        program(&format!("struct W<T> {{ v: T; }}\nfunc wrapped(w: {}i32{}[2]): i32 {{ return 0; }}\n", "W<".repeat(n), ">".repeat(n)), "")
    }
    vec![
        (("calls", calls as fn(usize) -> String), 1021),
        (("plus-chain", plus), 1022),
        (("parens", parens), 1021),
        (("blocks", blocks), 1023),
        (("else-if", else_if), 1020),
        (("struct-literals", struct_literals), 510),
        (("array-literals", array_literals), 510),
        (("prefix", prefix), 1021),
        (("postfix", postfix), 510),
        (("conditional", conditional), 1021),
        (("call-field", call_field), 510),
        (("assignments", assignments), 1021),
        (("types", types), 63),
        (("array-types", array_types), 62),
    ]
}

/// Parses `source` with the built `clc` and returns the exit code and the
/// diagnostic lines.
fn parse_only(scratch: &ScratchDir, name: &str, source: &str) -> (Option<i32>, Vec<String>) {
    let path = scratch.write(name, source);
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "--parse-only"])
        .arg(&path)
        .output()
        .expect("spawn clc");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let diagnostics = stderr
        .lines()
        .filter(|line| line.starts_with("error ") || line.starts_with("warning "))
        .map(str::to_owned)
        .collect();
    (output.status.code(), diagnostics)
}

#[test]
fn should_accept_each_construct_at_the_limit_and_reject_one_level_more() {
    let scratch = ScratchDir::new("boundaries");
    for ((name, generate), limit) in constructs() {
        let (code, diagnostics) = parse_only(&scratch, &format!("{name}-ok.clo"), &generate(limit));
        assert_eq!(code, Some(0), "{name} at {limit}: {diagnostics:?}");
        let (code, diagnostics) =
            parse_only(&scratch, &format!("{name}-deep.clo"), &generate(limit + 1));
        assert_eq!(code, Some(1), "{name} at {}: {diagnostics:?}", limit + 1);
        assert_eq!(
            diagnostics,
            vec!["error E20009: nesting is deeper than the compiler supports"],
            "{name} at {}",
            limit + 1
        );
    }
}

#[test]
fn should_compile_the_worst_constructs_at_the_limit_on_a_quarter_of_the_stack() {
    // The reservation is four times the measured worst case, so the deepest
    // accepted inputs of the costliest constructs must pass the whole
    // pipeline, through emitted C, on a quarter of it.
    let scratch = ScratchDir::new("margin");
    let worst = ["calls", "array-literals", "call-field", "struct-literals"];
    for ((name, generate), limit) in constructs() {
        if !worst.contains(&name) {
            continue;
        }
        let source = scratch.write(&format!("{name}.clo"), &generate(limit));
        let c_path = scratch.path.join(format!("{name}.c"));
        let args = vec![
            "--profile".to_owned(),
            "host".to_owned(),
            "-o".to_owned(),
            c_path.display().to_string(),
            source.display().to_string(),
        ];
        let status = spawn_with_stack(COMPILER_STACK_BYTES / 4, move || clc::driver::run(args))
            .expect("start the quarter-size compiler thread");
        assert_eq!(status, 0, "{name} at the limit");
        assert!(c_path.exists(), "{name}: no emitted C");
    }
    // The type questions, the struct order, and the drops of these shapes
    // must reach emitted C without recursing along a declaration chain: the
    // chains, the ring, the tree, and the diamond on 8 MiB (a compiler that
    // recursed along the chain needed 33 MB for the 100,000-struct chain), the value
    // wrapped by inference, whose term the instance limit bounds, on the
    // quarter.
    for (name, text, divisor) in deep_type_shapes() {
        let source = scratch.write(&format!("{name}.clo"), &text);
        let c_path = scratch.path.join(format!("{name}.c"));
        let args = vec![
            "--profile".to_owned(),
            "host".to_owned(),
            "-o".to_owned(),
            c_path.display().to_string(),
            source.display().to_string(),
        ];
        let status = spawn_with_stack(COMPILER_STACK_BYTES / divisor, move || clc::driver::run(args))
            .expect("start the reduced compiler thread");
        assert_eq!(status, 0, "{name} on 1/{divisor} of the stack");
        assert!(c_path.exists(), "{name}: no emitted C");
    }
}

/// The deep type shapes, as (name, program, stack divisor) triples: a
/// 100,000-struct chain and the same chain named against its dependency
/// order, each taken by a function and passed through a generic one; a node
/// with four boxed children; a 24-level diamond; a 20,000-struct ring linked
/// by `Box`; and a value wrapped 95 times by inference. The divisor is the
/// fraction of the compiler stack each one runs on.
fn deep_type_shapes() -> Vec<(&'static str, String, usize)> {
    const PASS: &str = "func pass<T>(take x: T): T { return x; }\n";
    let n = 100_000;
    let mut chain = String::from("struct S0 { s: String; }\n");
    for i in 1..=n {
        chain.push_str(&format!("struct S{i} {{ a: S{}; }}\n", i - 1));
    }
    chain.push_str(&format!("{PASS}func eat(take x: S{n}): void {{ }}\nfunc relay(take x: S{n}): void {{ eat(pass(x)); }}\n"));
    let mut reversed = format!("struct N{n:06} {{ s: String; }}\n");
    for i in (0..n).rev() {
        reversed.push_str(&format!("struct N{i:06} {{ a: N{:06}; }}\n", i + 1));
    }
    reversed.push_str(&format!("{PASS}func eat(take x: N000000): void {{ }}\nfunc relay(take x: N000000): void {{ eat(pass(x)); }}\n"));
    let tree = "struct T { c0: Box<T>?; c1: Box<T>?; c2: Box<T>?; c3: Box<T>?; s: String; }\nfunc eat(take t: T): void { }\n".to_owned();
    let mut diamond = String::from("struct D0 { s: String; }\n");
    for i in 1..=24 {
        diamond.push_str(&format!("struct D{i} {{ a: D{p}; b: D{p}; }}\n", p = i - 1));
    }
    diamond.push_str("func eat(take d: D24): void { }\n");
    let k = 20_000;
    let mut ring = String::new();
    for i in 0..k {
        let extra = if i == k - 1 { " p: raw u8;" } else { "" };
        ring.push_str(&format!("struct C{i} {{ n: Box<C{}>?; b: raw C{};{extra} }}\n", (i + 1) % k, (i + k - 1) % k));
    }
    ring.push_str("func f(borrow c: C0): i32 { return 1; }\n");
    let wrapped = format!(
        "import {{ stringOf }} from std.text;\nstruct W<T> {{ v: T; }}\nfunc wrap<T>(take x: T): W<T> {{ return W<T> {{ v: x }}; }}\n{PASS}\
         func make(): i32 {{ let a = pass({}stringOf(\"x\"){}); return 0; }}\n",
        "wrap(".repeat(95),
        ")".repeat(95)
    );
    vec![
        ("chain-100000", program(&chain, ""), 64),
        ("reversed-chain-100000", program(&reversed, ""), 64),
        ("tree4", program(&tree, ""), 64),
        ("diamond-24", program(&diamond, ""), 64),
        ("ring-20000", program(&ring, "    let c: C0 = C0 {};\n    let r: i32 = f(c);\n"), 64),
        ("wrapped-95", program(&wrapped, ""), 4),
    ]
}

/// The text of a compiler source file, in whichever workspace member holds it.
fn source_text(relative: &str) -> String {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = ["src", "front/src", "cbackend/src", "ir/src"]
        .iter()
        .map(|member| manifest.join(member).join(relative))
        .find(|path| path.exists())
        .unwrap_or_else(|| manifest.join("src").join(relative));
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

#[test]
fn should_start_the_compiler_thread_in_each_binary_entry_point_only() {
    for entry in ["main.rs", "clorraine_main.rs", "lsp_main.rs"] {
        assert!(
            source_text(entry).contains("clc::stack::run_on_compiler_stack("),
            "{entry} must run on the compiler thread"
        );
    }
    for library in ["driver.rs", "clorraine/mod.rs", "clorraine/build.rs", "lsp/mod.rs", "lsp/server.rs"] {
        assert!(
            !source_text(library).contains("run_on_compiler_stack"),
            "{library} must keep its caller's thread"
        );
    }
}

/// Every `.rs` file under `dir`, recursively.
fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("list a source directory") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn should_build_every_parser_through_the_bounded_constructor() {
    // Each route (the compiler, `--parse-only`, `--doc`, the standard-library
    // loads, and the language server) parses through `Parser::new`, and the
    // template-placeholder parser through the same shared constructor; both
    // carry the nesting bound. No code builds a parser by struct literal.
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for member in [manifest.join("src"), manifest.join("ir").join("src"), manifest.join("front").join("src"), manifest.join("cbackend").join("src")] {
        let mut found = Vec::new();
        rust_files(&member, &mut found);
        files.extend(found.into_iter().map(|file| (member.clone(), file)));
    }
    assert!(
        files.iter().any(|(src, file)| file.strip_prefix(src).is_ok_and(|relative| relative == Path::new("parse/mod.rs"))),
        "the scan reaches the parser"
    );
    let mut literals = Vec::new();
    for (src, file) in files {
        let text = std::fs::read_to_string(&file).expect("read a source file");
        let relative = file.strip_prefix(&src).unwrap().display().to_string();
        if relative != "parse/mod.rs" && text.contains("struct Parser") {
            // Another reader's own parser (the language server's JSON reader).
            continue;
        }
        for (index, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.contains("Parser {") && !trimmed.contains("impl") && !trimmed.contains("struct Parser") {
                literals.push(format!("{relative}:{}", index + 1));
            }
        }
    }
    assert!(literals.is_empty(), "parser struct literals: {literals:?}");
    assert!(source_text("parse/expr.rs").contains("Parser::with_tokens("));
}

/// Compiles `source` for the host profile with the built `clc` and returns
/// the exit code and the error lines.
fn compile_errors(scratch: &ScratchDir, name: &str, source: &str) -> (Option<i32>, Vec<String>) {
    let path = scratch.write(name, source);
    let c_path = scratch.path.join(format!("{name}.c"));
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o"])
        .arg(&c_path)
        .arg(&path)
        .output()
        .expect("spawn clc");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let errors = stderr
        .lines()
        .filter(|line| line.starts_with("error "))
        .map(str::to_owned)
        .collect();
    (output.status.code(), errors)
}

#[test]
fn should_skip_the_instance_audits_after_a_recursion_report() {
    // Without the recursion, the instance audit reports the `Box<str>` field
    // of `B<str>`; with it, the collection stops and the audits do not run
    // on the partial instance set, so the recursion report stands alone.
    let scratch = ScratchDir::new("early-return");
    let source = "module m;\nstruct W<T> { v: T; }\nstruct B<T> { b: Box<T>?; }\n\
        func mk<T>(x: T): i32 { let q: B<T> = B<T> { b: null }; return 0; }\n\
        func f<T>(x: T, n: i32): i32 { if (n == 0) { return 0; } return h(W<T> { v: x }, n - 1); }\n\
        func h<U>(x: U, n: i32): i32 { return f(x, n); }\n\
        func main(): i32 {\n    let s: str = \"s\";\n    let a: i32 = mk(s);\n    return f(a, 3);\n}\n";
    let (code, errors) = compile_errors(&scratch, "early-return.clo", source);
    assert_eq!(code, Some(1));
    assert_eq!(errors, vec!["error E10305: instantiation of 'f' is recursive beyond the limit"]);
    let audit_only = source.replace("return f(a, 3);", "return a;");
    let (_, errors) = compile_errors(&scratch, "audit-only.clo", &audit_only);
    assert_eq!(errors, vec!["error E10227: view-typed box element is not allowed"]);
}

#[test]
fn should_name_the_struct_being_expanded_when_a_raw_field_grows() {
    let scratch = ScratchDir::new("expanding");
    let source = "module m;\nstruct P<A, B> { a: A; b: B; }\nstruct L<T> { v: T; next: raw L<P<T, T>>; }\n\
        func first(l: L<i32>): i32 { return l.v; }\nfunc main(): i32 {\n    return 0;\n}\n";
    let (_, errors) = compile_errors(&scratch, "expanding.clo", source);
    assert_eq!(errors, vec!["error E10305: instantiation of 'L' is recursive beyond the limit"]);
}

#[test]
fn should_not_treat_a_same_named_function_in_another_module_as_a_self_call() {
    // `std.mem.boxNew<W<T>>` inside a user `boxNew<T>` is a call of the
    // library function, not growing recursion; the program is accepted.
    let scratch = ScratchDir::new("other-module");
    let source = "module m;\nstruct W<T> { v: T; }\n\
        func boxNew<T>(take v: T): i32 {\n    let b: Box<W<T>> = std.mem.boxNew<W<T>>(W<T> { v: v });\n    return 7;\n}\n\
        func main(): i32 {\n    return 0;\n}\n";
    let (code, errors) = compile_errors(&scratch, "other-module.clo", source);
    assert_eq!(code, Some(0), "{errors:?}");
}

#[test]
fn should_report_only_the_count_for_a_wrong_count_type_argument_list() {
    let scratch = ScratchDir::new("arity");
    let source = "module m;\nstruct W<T> { v: T; }\n\
        func g<T>(x: T, n: i32): i32 { if (n == 0) { return 0; } return g<W<T>, i32>(W<T> { v: x }, n - 1); }\n\
        func main(): i32 {\n    return g<i32>(1, 2);\n}\n";
    let (_, errors) = compile_errors(&scratch, "arity.clo", source);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("error E10300:"), "{errors:?}");
}

#[test]
fn should_report_a_result_type_past_the_size_cap_at_the_call() {
    // Ten nested `dup` calls keep each call's type argument under the cap,
    // but the tenth call's result type holds a struct instance past it; the
    // type stage reports that call, so the collector never sees the type.
    let scratch = ScratchDir::new("result-cap");
    let source = format!(
        "module m;\nstruct P<A, B> {{ a: A; b: B; }}\nfunc dup<T>(x: T): P<T, T> {{ return P<T, T> {{ a: x, b: x }}; }}\n\
         func main(): i32 {{\n    let x = {}1{};\n    return 0;\n}}\n",
        "dup(".repeat(10),
        ")".repeat(10)
    );
    let (_, errors) = compile_errors(&scratch, "result-cap.clo", &source);
    assert_eq!(errors, vec!["error E10305: instantiation of 'dup' is recursive beyond the limit"]);
}
