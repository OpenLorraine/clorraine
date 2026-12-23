//! Specification tests on the sources of the C backend.
//!
//! The backend builds the C unit from tree nodes and turns them into text in
//! one place. A backend file that writes C text of its own, or carries text
//! inside a node, would bring back the unchecked string building the tree
//! replaces, so these cases read the sources and look for the ways to do it.

use std::path::{Path, PathBuf};

/// The sources of the C backend, relative to the repository root.
const BACKEND_SOURCES: &str = "compiler/cbackend/src";

/// Every Rust file of the backend with its text.
fn backend_files() -> Vec<(PathBuf, String)> {
    fn walk(dir: &Path, found: &mut Vec<(PathBuf, String)>) {
        for entry in std::fs::read_dir(dir).unwrap_or_else(|error| panic!("list {}: {error}", dir.display())) {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
                found.push((path, text));
            }
        }
    }
    let mut found = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(BACKEND_SOURCES), &mut found);
    assert!(found.len() > 40, "the backend sources are found ({})", found.len());
    found.sort();
    found
}

/// The identifiers of the code lines of `text`, with their line numbers;
/// whole-line comments are left out.
fn identifiers(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .flat_map(|(index, line)| line.split(|ch: char| !ch.is_alphanumeric() && ch != '_').map(move |word| (index + 1, word)))
        .filter(|(_, word)| !word.is_empty())
}

/// The files that turn the tree and its names into text: the printer with its
/// parts, and the identifiers.
const PRINTER: &[&str] = &["codegen/ctree/print.rs", "codegen/ctree/print/", "codegen/ctree/ident.rs"];

/// The functions outside [`PRINTER`] that build text, none of which is C: the
/// message of `E11101` (two places) and of `W10004`, the key into the table of
/// GCC's built-in functions, and the joined shim the reserved names come from.
const OTHER_TEXT: &[(&str, &str)] = &[
    ("codegen/setup.rs", "check_ffi_collisions"),
    ("codegen/program/typedefs.rs", "report_generic_collisions"),
    ("codegen/function/entry.rs", "check_stack_frame"),
    ("codegen/names.rs", "spelled_type"),
    ("codegen/setup.rs", "collect_reserved_symbols"),
];

/// The one file that puts the runtime's own text into the unit.
const RUNTIME_TEXT: &str = "codegen/setup.rs";

/// The name of the function a source line defines, if it starts one.
fn defined_function(line: &str) -> Option<&str> {
    let (before, rest) = line.split_once("fn ")?;
    let opens = before.trim().split(' ').all(|word| word.is_empty() || word.starts_with("pub") || word.ends_with(')') || word == "in");
    opens.then(|| rest.split(|ch: char| !ch.is_alphanumeric() && ch != '_').next().unwrap_or(""))
}

/// The places of `text` that build text or put runtime text into the unit
/// where `path` may not, each with its line and function.
///
/// Whole-line comments and unit tests do not count; a test module stands at
/// the end of its file.
fn misplaced_text(path: &str, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut function = "";
    let code = text.lines().take_while(|line| line.trim() != "#[cfg(test)]");
    for (index, line) in code.enumerate().filter(|(_, line)| !line.trim_start().starts_with("//")) {
        function = defined_function(line).unwrap_or(function);
        let builds_text = ["format!", "write!", "writeln!", "push_str"].iter().find(|form| line.contains(*form));
        let may_build = PRINTER.iter().any(|part| path.starts_with(part)) || OTHER_TEXT.contains(&(path, function));
        if let Some(form) = builds_text.filter(|_| !may_build) {
            found.push(format!("{path}:{}: {form} in {function}", index + 1));
        }
        if line.contains("CItem::runtime(") && path != RUNTIME_TEXT {
            found.push(format!("{path}:{}: runtime text in {function}", index + 1));
        }
    }
    found
}

/// The rule finds each form of text building outside the places that may use
/// it, and runtime text outside its file.
#[test]
fn should_name_text_built_outside_the_printer() {
    let source = "// format! in a comment\nfn emit(&self) {\n    out.push_str(\"x\");\n    let line = format!(\"{x};\");\n    \
                  sink.item(&CItem::runtime(text));\n}\npub(super) fn check_stack_frame() {\n    warn(format!(\"{x}\"));\n}\n\
                  #[cfg(test)]\nmod tests { fn t() { format!(\"\"); } }\n";
    assert_eq!(
        misplaced_text("codegen/function/entry.rs", source),
        [
            "codegen/function/entry.rs:3: push_str in emit",
            "codegen/function/entry.rs:4: format! in emit",
            "codegen/function/entry.rs:5: runtime text in emit"
        ]
    );
    assert_eq!(misplaced_text("codegen/setup.rs", source).len(), 3, "`check_stack_frame` belongs to another file");
    assert_eq!(misplaced_text("codegen/ctree/print/stmt.rs", source), ["codegen/ctree/print/stmt.rs:5: runtime text in emit"]);
}

/// The backend writes C text in the printer and in no other place.
#[test]
#[ignore = "needs every file of the emitter to build nodes"]
fn should_build_c_text_in_the_printer_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(BACKEND_SOURCES);
    let mut found = Vec::new();
    for (path, text) in backend_files() {
        let name = path.strip_prefix(&root).expect("a file below the backend").to_string_lossy().replace('\\', "/");
        let of_the_tree = name == "codegen/ctree/item.rs";
        if !name.ends_with("tests.rs") && !of_the_tree {
            found.extend(misplaced_text(&name, &text));
        }
    }
    assert!(found.is_empty(), "{} places build text:\n{}", found.len(), found.join("\n"));
}

/// The scan sees code and skips comment lines.
#[test]
fn should_read_identifiers_from_code_only() {
    let text = "/// CExpr::Verbatim in a comment\nlet node = CExpr::verbatim(text);\n";
    let words: Vec<(usize, &str)> = identifiers(text).collect();
    assert_eq!(words, [(2, "let"), (2, "node"), (2, "CExpr"), (2, "verbatim"), (2, "text")]);
}

/// No node carries finished C text and nothing turns a node back into text
/// for another emitter function.
#[test]
#[ignore = "needs every file of the emitter to build nodes"]
fn should_have_no_bridge_between_text_and_tree() {
    let mut bridges = Vec::new();
    for (path, text) in backend_files() {
        for (line, word) in identifiers(&text) {
            if word.eq_ignore_ascii_case("verbatim") || word == "bridge_text" {
                bridges.push(format!("{}:{line}: {word}", path.display()));
            }
        }
    }
    assert!(bridges.is_empty(), "{} uses of a bridge:\n{}", bridges.len(), bridges.join("\n"));
}
