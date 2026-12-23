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
