//! Implementation test of the emitter's conversion from text to tree nodes.
//!
//! The emitter is converted file by file, and every step writes the same C.
//! Between a converted and an unconverted file, C crosses in one of two ways:
//! a node that carries finished text, made in the converted file, or a node
//! printed back to text, for the unconverted one. A bridge on the wrong side
//! would hide a file that is not converted, so this test reads the sources.

use std::collections::BTreeSet;
use std::path::Path;

/// The emitter's sources, relative to the repository root.
const EMITTER: &str = "compiler/cbackend/src/codegen";

/// The converted files, relative to [`EMITTER`].
const CONVERTED: &str = "compiler/tests/fixtures/typed_c_conversion/converted-files.txt";

/// The tree's own module: it defines the bridges.
const TREE: &str = "ctree";

/// The bridges on the wrong side of the conversion: a node printed back to
/// text in a converted file, and finished text wrapped into a node in one
/// that is not. `files` are paths relative to [`EMITTER`] with their texts;
/// whole-line comments do not count.
fn misplaced_bridges(files: &[(String, String)], converted: &BTreeSet<String>) -> Vec<String> {
    let mut found = Vec::new();
    for (path, text) in files.iter().filter(|(path, _)| !path.starts_with(TREE)) {
        for (index, line) in text.lines().enumerate().filter(|(_, line)| !line.trim_start().starts_with("//")) {
            for word in line.split(|ch: char| !ch.is_alphanumeric() && ch != '_') {
                let wrong = match converted.contains(path) {
                    true => word == "bridge_text",
                    false => word.eq_ignore_ascii_case("verbatim"),
                };
                if wrong {
                    found.push(format!("{path}:{}: {word}", index + 1));
                }
            }
        }
    }
    found
}

/// Every Rust file below `dir`, relative to `root`, with its text.
fn rust_files(root: &Path, dir: &Path, found: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|error| panic!("list {}: {error}", dir.display())) {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            rust_files(root, &path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let name = path.strip_prefix(root).expect("a file below the root").to_string_lossy().replace('\\', "/");
            found.push((name, std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))));
        }
    }
}

#[test]
fn should_keep_every_bridge_on_its_side_of_the_conversion() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let emitter = repository.join(EMITTER);
    let mut files = Vec::new();
    rust_files(&emitter, &emitter, &mut files);
    assert!(files.len() > 40, "the emitter's sources are found ({})", files.len());
    let list = std::fs::read_to_string(repository.join(CONVERTED)).expect("the list of converted files");
    let converted: BTreeSet<String> =
        list.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).map(str::to_owned).collect();
    let missing: Vec<&String> = converted.iter().filter(|path| !files.iter().any(|(name, _)| name == *path)).collect();
    assert!(missing.is_empty(), "listed files that do not exist: {missing:?}");
    let misplaced = misplaced_bridges(&files, &converted);
    assert!(misplaced.is_empty(), "bridges on the wrong side:\n{}", misplaced.join("\n"));
}

#[test]
fn should_name_a_bridge_on_the_wrong_side() {
    let file = |path: &str, text: &str| (path.to_owned(), text.to_owned());
    let files = [
        file("expr.rs", "let text = bridge_text(&node);\nlet node = CExpr::verbatim(text);\n"),
        file("control.rs", "// CStmt::Verbatim in a comment\nlet text = bridge_text(&node);\nlet node = CStmt::verbatim(text);\n"),
        file("ctree/expr.rs", "Verbatim(String)\nfn bridge_text() {}\n"),
    ];
    let converted = BTreeSet::from(["expr.rs".to_owned()]);
    assert_eq!(misplaced_bridges(&files, &converted), ["expr.rs:1: bridge_text", "control.rs:3: verbatim"]);
}
