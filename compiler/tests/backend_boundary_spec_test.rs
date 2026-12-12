//! Specification tests for the workspace that separates the C backend from
//! the front end.
//!
//! The compiler is three members: `clc-front` (the front end and the facade
//! the backend reads through), `clc-cbackend` (the C emitter), and `clc`
//! (the driver, the language server, and the three binaries). The backend
//! depends on the front end only; neither depends on anything outside the
//! standard library; every member forbids `unsafe` code; the backend's test
//! support is compiled only for the top crate's tests.

use std::path::{Path, PathBuf};

/// The repository root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(relative: &str) -> String {
    let path = root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// The lines of one `[section]` of a manifest, without comments or blanks.
fn section(manifest: &str, name: &str) -> Vec<String> {
    let mut inside = false;
    let mut lines = Vec::new();
    for line in manifest.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            inside = line == format!("[{name}]");
            continue;
        }
        if inside && !line.is_empty() {
            lines.push(line.to_owned());
        }
    }
    lines
}

const MEMBERS: [(&str, &str); 3] = [("compiler", "clc"), ("compiler/front", "clc-front"), ("compiler/cbackend", "clc-cbackend")];

#[test]
fn should_list_the_three_members_in_the_workspace() {
    let workspace = read("Cargo.toml");
    let members: Vec<String> = section(&workspace, "workspace")
        .into_iter()
        .filter(|line| line.starts_with("members"))
        .collect();
    assert_eq!(
        members,
        vec![r#"members = ["compiler", "compiler/front", "compiler/cbackend"]"#.to_owned()],
        "workspace members"
    );
}

#[test]
fn should_give_each_member_its_name_and_a_literal_version() {
    for (dir, name) in MEMBERS {
        let manifest = read(&format!("{dir}/Cargo.toml"));
        let package = section(&manifest, "package");
        assert!(package.contains(&format!("name = \"{name}\"")), "{dir}: name {name}");
        assert!(
            package.iter().any(|line| line.starts_with("version = \"") && line.ends_with('"')),
            "{dir}: a literal version line (release tooling reads it)"
        );
        assert!(!package.iter().any(|line| line.starts_with("build")), "{dir}: no build script");
        assert!(!root().join(dir).join("build.rs").exists(), "{dir}: no build.rs");
    }
}

#[test]
fn should_give_the_three_members_one_version() {
    let versions: Vec<String> = MEMBERS
        .iter()
        .map(|(dir, _)| {
            let manifest = read(&format!("{dir}/Cargo.toml"));
            section(&manifest, "package").into_iter().find(|line| line.starts_with("version = ")).unwrap_or_default()
        })
        .collect();
    assert!(versions.iter().all(|version| *version == versions[0]), "member versions: {versions:?}");
}

#[test]
fn should_let_the_backend_depend_on_the_front_end_only() {
    let backend = read("compiler/cbackend/Cargo.toml");
    assert_eq!(section(&backend, "dependencies"), vec![r#"clc-front = { path = "../front" }"#.to_owned()]);
    assert!(section(&backend, "dev-dependencies").is_empty(), "clc-cbackend: no dev-dependencies");
    let front = read("compiler/front/Cargo.toml");
    assert!(section(&front, "dependencies").is_empty(), "clc-front depends on no member and no crate");
    assert!(section(&front, "dev-dependencies").is_empty(), "clc-front: no dev-dependencies");
}

#[test]
fn should_compile_the_backend_test_support_only_for_the_top_crate_tests() {
    let top = read("compiler/Cargo.toml");
    let dependencies = section(&top, "dependencies");
    assert_eq!(
        dependencies,
        vec![
            r#"clc-cbackend = { path = "cbackend" }"#.to_owned(),
            r#"clc-front = { path = "front" }"#.to_owned(),
        ],
        "clc's normal dependencies carry no features"
    );
    assert_eq!(
        section(&top, "dev-dependencies"),
        vec![r#"clc-cbackend = { path = "cbackend", features = ["test-support"] }"#.to_owned()],
    );
    let backend = read("compiler/cbackend/Cargo.toml");
    assert_eq!(section(&backend, "features"), vec!["test-support = []".to_owned()]);
    assert!(
        section(&backend, "lib").contains(&"doctest = false".to_owned()),
        "clc-cbackend runs no doctests (code in comments is not scanned)"
    );
}

#[test]
fn should_forbid_unsafe_code_in_every_member() {
    for (dir, _) in MEMBERS {
        let lib = read(&format!("{dir}/src/lib.rs"));
        assert!(lib.lines().any(|line| line.trim() == "#![forbid(unsafe_code)]"), "{dir}/src/lib.rs");
    }
}

/// Every `.rs` file under the members' `src` directories.
fn member_sources() -> Vec<PathBuf> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap_or_else(|error| panic!("list {}: {error}", dir.display())) {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    for (dir, _) in MEMBERS {
        walk(&root().join(dir).join("src"), &mut found);
    }
    found
}

#[test]
fn should_let_source_scans_reach_every_member() {
    let sources = member_sources();
    let root = root();
    let has = |relative: &str| sources.iter().any(|path| path.strip_prefix(&root).is_ok_and(|p| p == Path::new(relative)));
    assert!(has("compiler/front/src/parse/mod.rs"), "the parser is in clc-front");
    assert!(has("compiler/cbackend/src/codegen.rs"), "the emitter is in clc-cbackend");
    assert!(has("compiler/src/driver.rs"), "the driver is in clc");
    // The parser-construction scan reads every member, not only `clc`.
    let limits = read("compiler/tests/front_end_limits_impl_test.rs");
    for dir in ["\"front\"", "\"cbackend\""] {
        assert!(limits.contains(dir), "front_end_limits_impl_test scans {dir}");
    }
}
