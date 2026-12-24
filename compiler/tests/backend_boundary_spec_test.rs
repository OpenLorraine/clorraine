//! Specification tests for the workspace that separates the C backend from
//! the front end.
//!
//! The compiler is four members: `clc-ir` (the lowered program: graphs, types,
//! plans and declarations), `clc-front` (the front end, which builds it),
//! `clc-cbackend` (the C emitter, which reads it), and `clc` (the driver, the
//! language server, and the three binaries). The IR crate depends on no other
//! member, the backend on the IR crate only; no member depends on anything
//! outside the standard library; every member forbids `unsafe` code; the
//! backend's test support is compiled only for the top crate's tests.
//!
//! The IR crate is one crate for its two users, so the compiler cannot keep the
//! backend from the part that builds and lists plans. The source checks here
//! do.

use std::path::{Path, PathBuf};

// The drop suite reads the items of a crate with it; this one only its text.
#[allow(dead_code)]
#[path = "backend_boundary/audit.rs"]
mod audit;
#[path = "backend_boundary/refused.rs"]
mod refused;
#[path = "backend_boundary/rules.rs"]
mod rules;
#[path = "backend_boundary/scanner_tests.rs"]
mod scanner_tests;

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

const MEMBERS: [(&str, &str); 4] =
    [("compiler", "clc"), ("compiler/ir", "clc-ir"), ("compiler/front", "clc-front"), ("compiler/cbackend", "clc-cbackend")];

#[test]
fn should_list_the_four_members_in_the_workspace() {
    let workspace = read("Cargo.toml");
    let members: Vec<String> = section(&workspace, "workspace")
        .into_iter()
        .filter(|line| line.starts_with("members"))
        .collect();
    assert_eq!(
        members,
        vec![r#"members = ["compiler", "compiler/ir", "compiler/front", "compiler/cbackend"]"#.to_owned()],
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
fn should_give_the_members_one_version() {
    let versions: Vec<String> = MEMBERS
        .iter()
        .map(|(dir, _)| {
            let manifest = read(&format!("{dir}/Cargo.toml"));
            section(&manifest, "package").into_iter().find(|line| line.starts_with("version = ")).unwrap_or_default()
        })
        .collect();
    assert!(versions.iter().all(|version| *version == versions[0]), "member versions: {versions:?}");
}

/// The IR crate depends on no member, the front end and the backend on the IR
/// crate only, so neither can name the other.
#[test]
fn should_let_the_front_end_and_the_backend_meet_in_the_ir_crate_only() {
    let backend = read("compiler/cbackend/Cargo.toml");
    assert!(backend_manifest_allowed(&backend), "clc-cbackend depends on clc-ir only:\n{backend}");
    let front = read("compiler/front/Cargo.toml");
    assert!(only_sections(&front, &["[package]", "[lib]", "[dependencies]"]), "clc-front: no further tables:\n{front}");
    assert_eq!(section(&front, "dependencies"), [r#"clc-ir = { path = "../ir" }"#], "clc-front depends on clc-ir only");
    let ir = read("compiler/ir/Cargo.toml");
    assert!(only_sections(&ir, &["[package]", "[lib]"]), "clc-ir depends on no member and no crate, and has no feature:\n{ir}");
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
        && section(manifest, "dependencies") == [r#"clc-ir = { path = "../ir" }"#]
        && section(manifest, "lib").contains(&"path = \"src/lib.rs\"".to_owned())
        && section(manifest, "lib").contains(&"doctest = false".to_owned())
}

#[test]
fn should_reject_dependency_aliases_and_backend_doctests() {
    let backend = read("compiler/cbackend/Cargo.toml");
    for changed in [
        format!("dev-dependencies = {{ serde = \"1\" }}\n{backend}"),
        backend.replace("clc-ir = {", "ir = { package = \"clc-ir\","),
        backend.replace("[dependencies]", "[dependencies]\nclc-front = { path = \"../front\" }"),
        backend.replace("doctest = false", "doctest = true"),
        format!("{backend}\n[target.'cfg(test)'.dependencies]\nfront = {{ package = \"clc-front\", path = \"../front\" }}"),
        format!("{backend}\n[dependencies.front]\npackage = \"clc-front\"\npath = \"../front\""),
    ] {
        assert_ne!(changed, backend, "the change applies");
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
            r#"clc-ir = { path = "ir" }"#.to_owned(),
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
    assert!(has("compiler/ir/src/build.rs"), "what makes a plan is in clc-ir");
    assert!(has("compiler/front/src/parse/mod.rs"), "the parser is in clc-front");
    assert!(has("compiler/cbackend/src/codegen.rs"), "the emitter is in clc-cbackend");
    assert!(has("compiler/src/driver.rs"), "the driver is in clc");
    // The parser-construction scan reads every member, not only `clc`.
    let limits = read("compiler/tests/front_end_limits_impl_test.rs");
    for dir in ["\"front\"", "\"cbackend\"", "\"ir\""] {
        assert!(limits.contains(dir), "front_end_limits_impl_test scans {dir}");
    }
}

/// The backend reads the IR crate itself: no module of the front end stands
/// between them, and none records what the backend may read.
#[test]
fn should_have_no_facade_between_the_front_end_and_the_backend() {
    let front = root().join("compiler/front/src");
    for gone in ["backend.rs", "backend"] {
        assert!(!front.join(gone).exists(), "compiler/front/src/{gone} is gone");
    }
    let declared = |code: &str| code.split_whitespace().collect::<Vec<_>>().join(" ").contains("mod backend");
    assert!(!declared(&audit::strip(&read("compiler/front/src/lib.rs"))), "clc-front declares no module `backend`");
}

/// `build` is where the IR crate makes and changes plans. No other module hands
/// its items on under a second path, and the crate has no source the checks do
/// not read.
#[test]
fn should_reach_the_plan_constructors_by_one_path() {
    let src = root().join("compiler/ir/src");
    let files = audit::rust_files(&src);
    assert!(files.len() > 9, "the IR sources are found ({})", files.len());
    let mut found = Vec::new();
    for path in files {
        let shown = path.strip_prefix(&src).unwrap_or(&path).display().to_string();
        let code = audit::strip(&std::fs::read_to_string(&path).expect("an IR source"));
        found.extend(audit::hidden_sources(&code).into_iter().map(|hidden| format!("{shown}: {hidden}")));
        if shown == "build.rs" || shown.starts_with("build/") {
            continue;
        }
        found.extend(second_paths(&code).into_iter().map(|tree| format!("{shown}: pub use {tree}")));
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
    let build = read("compiler/ir/src/lib.rs");
    assert!(build.contains("pub mod build;"), "`build` is a module of clc-ir");
}

/// The public `use` trees in stripped `code` that name the module `build`.
fn second_paths(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in code.match_indices("pub") {
        let rest = code[at + 3..].trim_start();
        let rest = if rest.starts_with('(') { rest.split_once(')').map_or("", |(_, rest)| rest).trim_start() } else { rest };
        let Some(tree) = rest.strip_prefix("use ").and_then(|tree| tree.split(';').next()) else { continue };
        if audit::flatten_use(tree).iter().any(|(path, _)| path.iter().any(|segment| segment == "build")) {
            found.push(tree.to_owned());
        }
    }
    found
}

#[test]
fn should_see_a_second_path_to_the_plan_constructors() {
    for source in ["pub use crate::build::recipe_id;", "pub use crate::{types::Ty, build::*};", "pub(crate) use super::build as make;", "mod a {\n    pub use super::build;\n}"] {
        assert_eq!(second_paths(source).len(), 1, "{source}");
    }
    assert_eq!(second_paths("use crate::build::recipe_id;\npub use crate::plan::{PlanView, builder};\npub mod build;"), Vec::<String>::new());
}

/// The text a backend file could use to reach another member, or the part of
/// the IR crate that makes, changes or lists plans, with what the check says
/// about it. Each probe is scanned as `compiler/cbackend/src/probe.rs`, at top
/// level and inside a test module.
const PROBES: &[(&str, &str)] = &[
    ("action_plan.rs", "names the type ActionPlan"),
    ("build_group.rs", "clc_ir::build"),
    ("build_import.rs", "clc_ir::build"),
    ("build_leading_colons.rs", "clc_ir::build"),
    ("build_module_alias.rs", "clc_ir::build"),
    ("build_nested_group.rs", "clc_ir::build"),
    ("build_path.rs", "clc_ir::build"),
    ("build_raw_identifier.rs", "clc_ir::build"),
    ("cfg_attr_path.rs", "#[path] pulls in text"),
    ("driver_path.rs", "names the member clc"),
    ("feature_elsewhere.rs", "a `feature` condition outside"),
    ("feature_predicate.rs", "a `feature` condition outside"),
    ("front_extern_crate.rs", "names the member clc_front"),
    ("front_leading_colons.rs", "names the member clc_front"),
    ("front_module_path.rs", "names the member clc_front"),
    ("helper_key.rs", "names the type HelperKey"),
    ("helper_recipe_method.rs", "uses the method helper_recipe"),
    ("include_absolute.rs", "reads outside the backend and the runtime"),
    ("include_env.rs", "include! pulls in text"),
    ("include_escaped.rs", "reads outside the backend and the runtime"),
    ("include_expression.rs", "include! pulls in text"),
    ("include_front.rs", "include! pulls in text"),
    ("include_str_env.rs", "takes something other than one literal path"),
    ("include_str_ir.rs", "reads outside the backend and the runtime"),
    ("ir_alias.rs", "the IR crate is named other than as a path root"),
    ("ir_extern_crate.rs", "the IR crate is named other than as a path root"),
    ("ir_glob.rs", "clc_ir::*"),
    ("ir_group_alias.rs", "clc_ir::self"),
    ("ir_import.rs", "the IR crate is named other than as a path root"),
    ("ir_macro.rs", "the IR crate is named other than as a path root"),
    ("mutator_method.rs", "uses the method forget_move"),
    ("mutator_path.rs", "uses the method forget_move"),
    ("path_attribute.rs", "#[path] pulls in text"),
    ("recipe_ids_method.rs", "uses the method recipe_ids"),
    ("recipe_record.rs", "names the type Recipe"),
    ("recipes_method.rs", "uses the method recipes"),
    ("recipes_path.rs", "uses the method recipes"),
    ("recipes_spaced.rs", "uses the method recipes"),
    ("unguarded_support.rs", "expected only the gated test-support declaration"),
];

#[test]
fn should_reject_every_way_around_the_ir_crate() {
    let dir = root().join("compiler/tests/fixtures/backend_boundary");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .expect("the probe fixtures")
        .map(|entry| entry.expect("a probe").file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".rs") && name != "allowed.rs")
        .collect();
    names.sort();
    assert_eq!(names, PROBES.iter().map(|(name, _)| (*name).to_owned()).collect::<Vec<_>>(), "every probe is listed");
    for (name, reason) in PROBES {
        let text = read(&format!("compiler/tests/fixtures/backend_boundary/{name}"));
        for (label, source) in [("top level", text.clone()), ("test module", format!("#[cfg(test)]\nmod probe_tests {{\n{text}}}\n"))] {
            let found = rules::boundary_violations("probe.rs", &source, "compiler/cbackend/src");
            assert!(found.iter().any(|line| line.contains(reason)), "{name} ({label}) must be rejected with `{reason}`: {found:?}");
        }
    }
    let allowed = read("compiler/tests/fixtures/backend_boundary/allowed.rs");
    assert_eq!(rules::boundary_violations("probe.rs", &allowed, "compiler/cbackend/src"), Vec::<String>::new());
}
