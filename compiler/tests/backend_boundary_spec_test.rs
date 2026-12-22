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

#[path = "backend_boundary/audit.rs"]
mod audit;
#[path = "backend_boundary/rules.rs"]
mod rules;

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
    assert!(backend_manifest_allowed(&backend));
    let front = read("compiler/front/Cargo.toml");
    assert!(only_sections(&front, &["[package]", "[lib]"]));
    assert!(section(&front, "dependencies").is_empty(), "clc-front depends on no member and no crate");
    assert!(section(&front, "dev-dependencies").is_empty(), "clc-front: no dev-dependencies");
}

/// Cargo also accepts target-specific and dotted dependency tables. Keep
/// member manifests in the small set of forms the section reader checks.
fn only_sections(manifest: &str, allowed: &[&str]) -> bool {
    let mut in_section = false;
    manifest.lines().all(|line| {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_section = allowed.contains(&line);
            return in_section;
        }
        in_section || line.is_empty()
    })
}

/// Check the same manifest rules on the real crate and on one change at a time.
fn backend_manifest_allowed(manifest: &str) -> bool {
    only_sections(manifest, &["[package]", "[lib]", "[dependencies]", "[features]"])
        && section(manifest, "dependencies") == [r#"clc-front = { path = "../front" }"#]
        && section(manifest, "lib").contains(&"path = \"src/lib.rs\"".to_owned())
        && section(manifest, "lib").contains(&"doctest = false".to_owned())
}

#[test]
fn should_reject_dependency_aliases_and_backend_doctests() {
    let backend = read("compiler/cbackend/Cargo.toml");
    for changed in [
        format!("dev-dependencies = {{ serde = \"1\" }}\n{backend}"),
        backend.replace("clc-front = {", "front = { package = \"clc-front\","),
        backend.replace("doctest = false", "doctest = true"),
        format!("{backend}\n[target.'cfg(test)'.dependencies]\nfront = {{ package = \"clc-front\", path = \"../front\" }}"),
        format!("{backend}\n[dependencies.front]\npackage = \"clc-front\"\npath = \"../front\""),
    ] {
        assert!(!backend_manifest_allowed(&changed), "accepted {changed}");
    }
}

#[test]
fn should_compile_the_backend_test_support_only_for_the_top_crate_tests() {
    let top = read("compiler/Cargo.toml");
    assert!(only_sections(&top, &["[package]", "[lib]", "[[bin]]", "[dependencies]", "[dev-dependencies]"]));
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

/// The operator and scalar vocabulary: plain enums, the only syntax items the
/// backend may name.
const OPERATORS: [&str; 5] = ["AssignOp", "BinaryOp", "Mode", "ScalarType", "UnaryOp"];

/// The backend reads names, types and declarations from records of the IR, so
/// the facade record offers it no way to look them up itself: no type table,
/// module, checker record or constant folder, no resolver of a written type,
/// and no syntax tree.
#[test]
#[ignore = "needs the declaration and resolution records the backend will read"]
fn should_offer_the_backend_no_front_end_lookup() {
    let record = read("compiler/front/src/backend/ALLOWLIST");
    let rows: Vec<(&str, &str)> = record
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut words = line.splitn(3, ' ').skip(1);
            (words.next().unwrap_or_default(), words.next().unwrap_or_default())
        })
        .collect();
    assert!(rows.len() > 100, "the record is read ({} rows)", rows.len());
    let lookup = |name: &str| {
        let path: Vec<&str> = name.trim_start_matches("backend::").split("::").collect();
        match path[0] {
            "Consts" | "Modules" | "Sema" | "Types" | "load" | "init_graph" => true,
            "ast" => !path.get(1).is_some_and(|item| OPERATORS.contains(item)),
            "types" => path.get(1).is_some_and(|item| ["resolve_ty", "resolve_ty_folded", "int_literal_value"].contains(item)),
            _ => false,
        }
    };
    let offered: Vec<&str> = rows.iter().filter(|(tag, name)| *tag == "printer" || lookup(name)).map(|(_, name)| *name).collect();
    assert!(offered.is_empty(), "{} rows still offer a lookup, among them {:?}", offered.len(), &offered[..offered.len().min(8)]);
}

/// The text a backend file could use to reach the front end other than
/// through the facade. Each probe is scanned as `compiler/cbackend/src/probe.rs`,
/// at top level and inside a test module, and must be rejected.
#[test]
fn should_reject_every_way_around_the_facade() {
    let dir = root().join("compiler/tests/fixtures/backend_boundary");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .expect("the probe fixtures")
        .map(|entry| entry.expect("a probe").file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".rs") && name != "allowed_include.rs")
        .collect();
    names.sort();
    assert!(names.len() >= 18, "the probe fixtures are found ({})", names.len());
    for name in &names {
        let text = read(&format!("compiler/tests/fixtures/backend_boundary/{name}"));
        for (label, source) in [("top level", text.clone()), ("test module", format!("#[cfg(test)]\nmod probe_tests {{\n{text}}}\n"))] {
            assert!(
                !rules::boundary_violations("probe.rs", &source, "compiler/cbackend/src").is_empty(),
                "{name} ({label}) must be rejected"
            );
        }
    }
    let allowed = read("compiler/tests/fixtures/backend_boundary/allowed_include.rs");
    assert_eq!(rules::boundary_violations("probe.rs", &allowed, "compiler/cbackend/src"), Vec::<String>::new());
}
