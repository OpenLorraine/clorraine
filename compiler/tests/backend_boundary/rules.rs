//! The facade's allowlist and the backend's reach, checked against the
//! sources, and the scanner's rules checked on small fixtures.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::audit::{
    check_facade, crate_roots, derive, flatten_use, hidden_sources, imported_from, index, opens_generics, path_roots, rust_files, strip,
    type_paths, without_test_items, Index,
};

/// The front end's sources.
fn source_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("front/src")
}

/// The backend's sources.
fn backend_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("cbackend/src")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// The module path of a source file relative to `src`.
fn module_path(relative: &Path) -> String {
    let mut segments: Vec<String> = relative.iter().map(|part| part.to_string_lossy().into_owned()).collect();
    if let Some(last) = segments.last_mut() {
        *last = last.trim_end_matches(".rs").to_owned();
    }
    if segments.last().is_some_and(|last| last == "mod") {
        segments.pop();
    }
    segments.join("::")
}

/// The modules declared as files under `#[cfg(test)]` (`#[cfg(test)] mod
/// tests;`), with everything below them.
fn test_only_modules(files: &[(String, String)]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (module, source) in files {
        let code = strip(source);
        let mut from = 0;
        while let Some(at) = code[from..].find("#[cfg(test)]") {
            let after = from + at + "#[cfg(test)]".len();
            from = after;
            let rest = code[after..].trim_start();
            let Some(declared) = rest.strip_prefix("mod ") else { continue };
            let name: String = declared.trim_start().chars().take_while(|&c| c.is_alphanumeric() || c == '_').collect();
            let tail = declared.trim_start()[name.len()..].trim_start();
            if tail.starts_with(';') {
                let parent = module.strip_suffix("::lib").unwrap_or(module);
                found.insert(if parent == "lib" { name } else { format!("{parent}::{name}") });
            }
        }
    }
    found
}

fn excluded(module: &str, test_only: &BTreeSet<String>) -> bool {
    test_only.iter().any(|path| module == path || module.starts_with(&format!("{path}::")))
}

fn front_index() -> Index {
    let src = source_dir();
    let files: Vec<(String, String)> = rust_files(&src)
        .into_iter()
        .map(|path| (module_path(path.strip_prefix(&src).expect("under src")), read(&path)))
        .collect();
    let test_only = test_only_modules(&files);
    let front: Vec<(String, String)> =
        files.into_iter().filter(|(module, _)| module.split("::").next() != Some("backend") && !excluded(module, &test_only)).collect();
    index(&front)
}

fn facade_sources() -> Vec<String> {
    let src = source_dir();
    let mut sources = vec![read(&src.join("backend.rs"))];
    for path in rust_files(&src.join("backend")) {
        sources.push(read(&path));
    }
    sources
}

/// Front-end reach in one backend file, its tests included, written in
/// repository directory `dir`: a `clc_front::` path outside the facade; the
/// front-end crate named bare (`use clc_front as f;`, `extern crate`); a
/// `crate::` root other than the backend's own modules; `crate` named other
/// than as a path root; `include!` or a `path` attribute; an
/// `include_str!`/`include_bytes!` whose argument is not one literal path
/// inside the backend's sources or `compiler/runtime`; and a `feature`
/// condition anywhere but on the test-support module. (A `super::` path
/// cannot leave the backend's crate.)
pub(crate) fn boundary_violations(shown: &str, source: &str, dir: &str) -> Vec<String> {
    let code = strip(source);
    let (roots, _, bare) = crate_roots(&code);
    let mut violations = Vec::new();
    for root in roots {
        if !matches!(root.as_str(), "codegen" | "abi" | "shim") {
            violations.push(format!("{shown}: crate::{root}"));
        }
    }
    for root in path_roots(&code, "clc_front") {
        if root != "backend" {
            violations.push(format!("{shown}: clc_front::{root}"));
        }
    }
    let stripped: Vec<char> = code.chars().collect();
    let original: Vec<char> = source.chars().collect();
    for at in word_starts(&stripped, "clc_front") {
        let next = skip_blank(&stripped, at + "clc_front".len());
        if stripped[next..].starts_with(&[':', ':']) {
            continue;
        }
        violations.push(format!("{shown}: the front-end crate is named other than as a path root"));
    }
    if bare {
        violations.push(format!("{shown}: `crate` names the crate root other than in a path"));
    }
    for hidden in hidden_sources(&code) {
        violations.push(format!("{shown}: {hidden} pulls in text the check does not read"));
    }
    violations.extend(include_violations(shown, &original, &stripped, dir));
    violations.extend(feature_violations(shown, &original, &stripped));
    violations
}

/// The `include_str!`/`include_bytes!` uses of a file whose argument is not
/// one string literal naming a file inside `compiler/cbackend/src` or
/// `compiler/runtime`. Stripping preserves character offsets, not byte offsets.
fn include_violations(shown: &str, original: &[char], stripped: &[char], dir: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for name in ["include_str", "include_bytes"] {
        for start in word_starts(stripped, name) {
            let mut k = skip_blank(stripped, start + name.len());
            if stripped.get(k) != Some(&'!') {
                continue;
            }
            k = skip_blank(stripped, k + 1);
            let path = (stripped.get(k) == Some(&'(')).then(|| skip_blank(stripped, k + 1)).and_then(|quote| {
                // A raw string's `r` and `#`s are blanks before its quote.
                (stripped.get(quote) == Some(&'"')).then_some(())?;
                let close = (quote + 1..stripped.len()).find(|&i| stripped[i] == '"')?;
                let after = skip_blank(stripped, close + 1);
                (stripped.get(after) == Some(&')')).then(|| original[quote + 1..close].iter().collect::<String>())
            });
            match path {
                Some(path) if inside_allowed(dir, &path) => {}
                Some(path) => violations.push(format!("{shown}: {name}!(\"{path}\") reads outside the backend and the runtime")),
                None => violations.push(format!("{shown}: {name}! takes something other than one literal path")),
            }
        }
    }
    violations
}

/// The character positions where identifier `word` starts in `chars`.
fn word_starts(chars: &[char], word: &str) -> Vec<usize> {
    let word: Vec<char> = word.chars().collect();
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    (0..chars.len().saturating_sub(word.len() - 1))
        .filter(|&at| {
            chars[at..at + word.len()] == word[..]
                && (at == 0 || !ident(chars[at - 1]))
                && !chars.get(at + word.len()).is_some_and(|&c| ident(c))
        })
        .collect()
}

/// The first position at or after `at` that is not whitespace.
fn skip_blank(chars: &[char], mut at: usize) -> usize {
    while at < chars.len() && chars[at].is_whitespace() {
        at += 1;
    }
    at
}

/// Whether `path`, read from repository directory `dir`, names a file inside
/// the backend's sources or the runtime.
fn inside_allowed(dir: &str, path: &str) -> bool {
    // The source uses portable relative paths. Reject escapes rather than
    // trying to interpret Rust string syntax or Windows drive prefixes.
    if path.is_empty() || path.starts_with('/') || path.contains(['\\', ':']) {
        return false;
    }
    let mut location = super::root().join(dir);
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if !location.pop() {
                    return false;
                }
            }
            part => {
                location.push(part);
                if location.is_symlink() {
                    return false;
                }
            }
        }
    }
    location.starts_with(super::root().join("compiler/cbackend/src")) || location.starts_with(super::root().join("compiler/runtime"))
}

/// Look back through surrounding delimiters for `cfg`, `cfg_attr` or
/// `cfg!`. A nested predicate such as `any(test, feature = "...")` counts,
/// but `feature` as a variable name outside a predicate does not.
fn in_configuration(prefix: &str) -> bool {
    let mut depth = 0;
    for (at, ch) in prefix.char_indices().rev() {
        match ch {
            ')' | ']' | '}' => depth += 1,
            '(' | '[' | '{' if depth > 0 => depth -= 1,
            '(' | '[' | '{' => {
                let before = &prefix[..at];
                if before.ends_with("cfg!") || before.ends_with("[cfg") || before.ends_with("[cfg_attr") {
                    return true;
                }
            }
            ';' if depth == 0 => break,
            _ => {}
        }
    }
    false
}

/// The `feature` conditions of a file other than the one that compiles the
/// test-support module: `#[cfg(feature = "test-support")]` directly before
/// `#[doc(hidden)] pub mod test_support;`. Check both directions so removing
/// the feature gate cannot quietly make the wrappers part of a release.
fn feature_violations(shown: &str, original: &[char], stripped: &[char]) -> Vec<String> {
    let squeezed = |from: usize, to: usize| -> String { stripped[from..to].iter().filter(|c| !c.is_whitespace()).collect() };
    let mut violations = Vec::new();
    let mut gated = 0;
    for at in word_starts(stripped, "feature") {
        let prefix = squeezed(0, at);
        if !in_configuration(&prefix) {
            continue;
        }
        let opened = prefix.ends_with("#[cfg(");
        let equals = skip_blank(stripped, at + "feature".len());
        let quote = skip_blank(stripped, equals + 1);
        let close = (stripped.get(equals) == Some(&'=') && stripped.get(quote) == Some(&'"'))
            .then(|| (quote + 1..stripped.len()).find(|&i| stripped[i] == '"'))
            .flatten();
        let named = close.is_some_and(|close| original[quote + 1..close].iter().collect::<String>() == "test-support");
        let declares = close.is_some_and(|close| {
            squeezed(close + 1, stripped.len()).starts_with(")]#[doc(hidden)]pubmodtest_support;")
        });
        if opened && named && declares && shown == "codegen.rs" {
            gated += 1;
        } else {
            violations.push(format!("{shown}: a `feature` condition outside the test-support module declaration"));
        }
    }
    let code = squeezed(0, stripped.len());
    let declarations = code.matches("modtest_support;").count() + code.matches("modtest_support{").count();
    if declarations != gated || gated != usize::from(shown == "codegen.rs") {
        violations.push(format!("{shown}: expected only the gated test-support declaration in codegen.rs"));
    }
    violations
}

#[test]
fn the_backend_reaches_the_front_end_only_through_the_facade() {
    let src = backend_dir();
    let files = rust_files(&src);
    assert!(files.len() > 10, "the backend sources are found ({})", files.len());
    let mut violations = Vec::new();
    for path in files {
        let shown = path.strip_prefix(&src).unwrap_or(&path).display().to_string();
        let within = path.parent().and_then(|dir| dir.strip_prefix(&src).ok()).map(|dir| dir.display().to_string()).unwrap_or_default();
        let dir = if within.is_empty() { "compiler/cbackend/src".to_owned() } else { format!("compiler/cbackend/src/{within}") };
        violations.extend(boundary_violations(&shown, &read(&path), &dir));
    }
    assert!(violations.is_empty(), "front-end reach outside the facade:\n{}", violations.join("\n"));
}

#[test]
fn the_facade_matches_its_allowlist_record() {
    let index = front_index();
    let facade = facade_sources();
    let record = read(&source_dir().join("backend/ALLOWLIST"));
    let errors = check_facade(&facade, &index, &record);
    if !errors.is_empty() {
        let derived = derive(&facade, &index);
        let mut listing: Vec<String> = derived.entries.iter().map(|entry| format!("entry {} {}", entry.kind, entry.name)).collect();
        listing.extend(derived.exposures.iter().map(|(outer, inner)| format!("exposes {outer} {inner}")));
        panic!("{}\n\nderived:\n{}", errors.join("\n"), listing.join("\n"));
    }
}

#[test]
fn a_file_module_declared_for_tests_is_not_front_end() {
    let files = vec![
        ("ir".to_owned(), "pub struct A;\n#[cfg(test)]\nmod tests;\n#[cfg(test)]\nmod inline { }".to_owned()),
        ("lib".to_owned(), "#[cfg(test)]\nmod fixtures;".to_owned()),
    ];
    let found = test_only_modules(&files);
    assert_eq!(found.into_iter().collect::<Vec<_>>(), vec!["fixtures".to_owned(), "ir::tests".to_owned()]);
    let test_only: BTreeSet<String> = ["ir::tests".to_owned()].into();
    assert!(excluded("ir::tests", &test_only) && excluded("ir::tests::deep", &test_only) && !excluded("ir", &test_only));
}

// The rules on small fixture sources.

const FRONT: &[(&str, &str)] = &[
    (
        "ast",
        "pub struct Expr { pub kind: ExprKind, pub span: Span, hidden: u8 }
         pub enum ExprKind { Int(i64), Call { callee: Box<Expr>, args: Vec<Expr> } }
         pub struct Span { pub start: usize }
         impl Expr { pub fn is_place(&self) -> bool { true } fn private(&self) {} }
         impl Clone for Expr { fn clone(&self) -> Self { todo!() } }",
    ),
    ("types", "pub struct TypeTable { }\n impl TypeTable { pub fn duplicable(&self) -> bool { true } }\n pub fn type_key() -> String { String::new() }\n pub struct Layout { pub size: usize }"),
    ("sema", "pub struct SemaOutput { pub table: crate::types::TypeTable }"),
];

const FACADE: &str = "
pub use crate::ast::{Expr, ExprKind, Span};
pub use crate::types::type_key;
pub struct Types<'a>(&'a crate::types::TypeTable);
impl<'a> Types<'a> {
    pub fn new(table: &'a crate::types::TypeTable) -> Self { Types(table) }
    pub fn duplicable(&self) -> bool { self.0.duplicable() }
}
";

const RECORD: &str = "
# count view printer 1
# count constructor printer 1
# count method drops 1
# count raw ir 3
# count member ir 6
# count variant ir 2
# count function printer 1
view printer backend::Types
constructor printer backend::Types::new
method drops backend::Types::duplicable
raw ir backend::Expr
member ir backend::Expr::kind
member ir backend::Expr::span
member ir backend::Expr::is_place
raw ir backend::ExprKind
variant ir backend::ExprKind::Int
variant ir backend::ExprKind::Call
member ir backend::ExprKind::Call::callee
member ir backend::ExprKind::Call::args
raw ir backend::Span
member ir backend::Span::start
function printer backend::type_key
";

fn fixture_index(front: &[(&str, &str)]) -> Index {
    let files: Vec<(String, String)> = front.iter().map(|(module, source)| ((*module).to_owned(), (*source).to_owned())).collect();
    index(&files)
}

fn errors(front: &[(&str, &str)], facade: &str, record: &str) -> Vec<String> {
    check_facade(&[facade.to_owned()], &fixture_index(front), record)
}

fn has(found: &[String], text: &str) -> bool {
    found.iter().any(|error| error.contains(text))
}

/// The names `derive` finds in a facade over `front`.
fn derived_names(front: &[(&str, &str)], facade: &str) -> BTreeSet<String> {
    derive(&[facade.to_owned()], &fixture_index(front)).entries.into_iter().map(|entry| entry.name).collect()
}

/// `front` with one module's source replaced.
fn with_module<'a>(module: &'a str, source: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut front: Vec<(&str, &str)> = FRONT.iter().copied().filter(|(name, _)| *name != module).collect();
    front.push((module, source));
    front
}

/// The record with `count` lines recomputed, for fixtures that change entries.
fn recounted(record: &str) -> String {
    let parsed = super::audit::parse_record(record);
    let mut text: Vec<String> = super::audit::tally(&parsed.entries)
        .iter()
        .map(|((kind, tag), count)| format!("# count {kind} {tag} {count}"))
        .collect();
    text.extend(record.lines().filter(|line| !line.trim_start().starts_with('#')).map(str::to_owned));
    text.join("\n")
}

#[test]
fn a_matching_record_passes() {
    assert_eq!(errors(FRONT, FACADE, RECORD), Vec::<String>::new());
}

#[test]
fn an_accessor_without_a_record_line_fails() {
    let facade = FACADE.replace("pub fn duplicable", "pub fn width(&self) -> usize { 0 }\n    pub fn duplicable");
    assert!(has(&errors(FRONT, &facade, RECORD), "not in the record: method backend::Types::width"));
}

#[test]
fn a_record_line_naming_no_item_fails() {
    let record = recounted(&format!("{RECORD}\nmethod printer backend::Types::gone\n"));
    assert!(has(&errors(FRONT, FACADE, &record), "names no facade item: method backend::Types::gone"));
}

#[test]
fn a_raw_item_gaining_a_public_method_fails() {
    let ast = FRONT[0].1.replace("fn private(&self) {}", "pub fn grown(&self) {}");
    assert!(has(&errors(&with_module("ast", &ast), FACADE, RECORD), "not in the record: member backend::Expr::grown"));
}

#[test]
fn a_public_field_naming_an_unlisted_type_fails() {
    let facade = FACADE.replace("{Expr, ExprKind, Span}", "{Expr, ExprKind}");
    let record = recounted(&RECORD.replace("raw ir backend::Span\n", "").replace("member ir backend::Span::start\n", ""));
    assert!(has(&errors(FRONT, &facade, &record), "exposed front-end type ast::Span is not a facade item"));
}

#[test]
fn only_public_field_and_payload_types_are_exposed() {
    let ast = "pub struct Expr { pub kind: ExprKind, hidden: Secret, pub(crate) inner: Inner }
               pub enum ExprKind { Owner(u8), Named { at: u8 } }
               pub struct Secret; pub struct Inner; pub struct Owner; pub struct Named;";
    let facade = "pub use crate::ast::{Expr, ExprKind};";
    let found = errors(&[("ast", ast)], facade, "");
    assert!(!has(&found, "exposed front-end type"), "{found:?}");
}

#[test]
fn an_accessor_returning_an_unlisted_type_fails() {
    let facade = FACADE.replace("pub fn duplicable", "pub fn layout(&self) -> crate::types::Layout { todo!() }\n    pub fn duplicable");
    assert!(has(&errors(FRONT, &facade, RECORD), "exposed front-end type types::Layout is not a facade item"));
}

#[test]
fn an_accessor_parameter_naming_an_unlisted_type_fails() {
    let facade = FACADE.replace("pub fn duplicable", "pub fn fits(&self, layout: &crate::types::Layout) -> bool { true }\n    pub fn duplicable");
    assert!(has(&errors(FRONT, &facade, RECORD), "exposed front-end type types::Layout is not a facade item"));
}

#[test]
fn a_raw_method_signature_naming_an_unlisted_type_fails() {
    let ast = FRONT[0].1.replace("fn private(&self) {}", "pub fn layout(&self, of: Layout) {}");
    let ast = format!("use crate::types::Layout;\n{ast}");
    assert!(has(&errors(&with_module("ast", &ast), FACADE, RECORD), "exposed front-end type types::Layout is not a facade item"));
}

#[test]
fn a_re_exported_function_signature_is_checked() {
    let types = FRONT[1].1.replace("pub fn type_key() -> String", "pub fn type_key() -> Layout");
    assert!(has(&errors(&with_module("types", &types), FACADE, RECORD), "exposed front-end type types::Layout is not a facade item"));
}

#[test]
fn a_non_derivable_trait_impl_is_a_member_and_exposes_its_types() {
    let ast = format!("{}\n impl std::ops::Index<usize> for Expr {{ type Output = crate::types::Layout; fn index(&self, at: usize) -> &Self::Output {{ todo!() }} }}", FRONT[0].1);
    let found = errors(&with_module("ast", &ast), FACADE, RECORD);
    assert!(has(&found, "not in the record: member backend::Expr::impl-Index"), "{found:?}");
    assert!(has(&found, "exposed front-end type types::Layout is not a facade item"), "{found:?}");
}

#[test]
fn glob_module_alias_and_outside_re_exports_fail() {
    assert!(has(&errors(FRONT, &format!("{FACADE}\npub use crate::ast::*;\n"), RECORD), "glob re-export"));
    assert!(has(&errors(FRONT, &format!("{FACADE}\npub use crate::ast;\n"), RECORD), "module re-export"));
    assert!(has(&errors(FRONT, &format!("{FACADE}\npub use crate::ast::Span as Place;\n"), RECORD), "must name one item directly"));
    assert!(has(&errors(FRONT, &format!("{FACADE}\npub use std::fmt::Debug;\n"), RECORD), "re-export outside the crate"));
    assert!(has(&errors(FRONT, &format!("{FACADE}\npub use crate::ast::Missing;\n"), RECORD), "names no front-end item"));
}

#[test]
fn removing_an_item_and_its_line_together_passes() {
    let facade = FACADE.replace("pub use crate::types::type_key;\n", "");
    let record = recounted(&RECORD.replace("function printer backend::type_key\n", ""));
    assert_eq!(errors(FRONT, &facade, &record), Vec::<String>::new());
}

#[test]
fn counts_that_do_not_match_the_entries_fail() {
    let record = RECORD.replace("# count raw ir 3", "# count raw ir 4");
    assert!(has(&errors(FRONT, FACADE, &record), "record counts"));
}

#[test]
fn view_only_types_cannot_be_raw() {
    for name in ["TypeTable", "SemaOutput"] {
        let module = if name == "TypeTable" { "types" } else { "sema" };
        let facade = format!("{FACADE}\npub use crate::{module}::{name};\n");
        assert!(has(&errors(FRONT, &facade, RECORD), &format!("{name} must be reached through a view")), "{name}");
    }
}

#[test]
fn a_view_must_keep_its_fields_private_and_derive_its_traits_only() {
    let public_field = FACADE.replace("pub struct Types<'a>(&'a", "pub struct Types<'a>(pub &'a");
    assert!(has(&errors(FRONT, &public_field, RECORD), "view Types has a non-private field"));
    let restricted_field = FACADE.replace("pub struct Types<'a>(&'a", "pub struct Types<'a>(pub(crate) &'a");
    assert!(has(&errors(FRONT, &restricted_field, RECORD), "view Types has a non-private field"));
    let deref = format!("{FACADE}\nimpl<'a> std::ops::Deref for Types<'a> {{ type Target = crate::types::TypeTable; fn deref(&self) -> &Self::Target {{ self.0 }} }}\n");
    assert!(has(&errors(FRONT, &deref, RECORD), "trait impl Deref for view Types"));
}

#[test]
fn only_views_functions_re_exports_and_modules_may_be_public() {
    for item in [
        "pub type Table = crate::types::TypeTable;",
        "pub const LIMIT: usize = 4;",
        "pub static LIMIT: usize = 4;",
        "pub enum Choice { A }",
        "pub trait Peek { }",
    ] {
        assert!(has(&errors(FRONT, &format!("{FACADE}\n{item}\n"), RECORD), "unsupported facade item"), "{item}");
    }
    assert!(has(&errors(FRONT, &format!("{FACADE}\npub mod more;\n"), RECORD), "in its own file is not scanned"));
}

#[test]
fn a_restricted_facade_item_counts_as_public() {
    let facade = format!("{FACADE}\npub(crate) fn hidden() {{ }}\npub(crate) use crate::types::TypeTable;\n");
    let found = errors(FRONT, &facade, RECORD);
    assert!(has(&found, "not in the record: function backend::hidden"), "{found:?}");
    assert!(has(&found, "TypeTable must be reached through a view"), "{found:?}");
}

#[test]
fn an_item_re_exported_twice_fails() {
    let facade = format!("{FACADE}\npub mod again {{ pub use crate::ast::Span; }}\n");
    assert!(has(&errors(FRONT, &facade, RECORD), "ast::Span is re-exported twice"));
}

#[test]
fn an_item_may_not_expose_one_that_leaves_the_facade_first() {
    let record = RECORD.replace("raw ir backend::Span", "raw printer backend::Span").replace("member ir backend::Span::start", "member printer backend::Span::start");
    let found = errors(FRONT, FACADE, &recounted(&record));
    assert!(has(&found, "backend::Expr::span (ir) exposes backend::Span (printer)"), "{found:?}");
}

#[test]
fn a_same_named_type_in_another_module_does_not_cover_an_exposed_one() {
    let front = [
        ("ast", "pub struct Param { pub name: String }"),
        ("ir", "pub struct Function { pub params: Vec<Param> }\n pub struct Param { pub slot: usize }"),
    ];
    let facade = "pub use crate::ast::Param;\npub mod ir { pub use crate::ir::Function; }\n";
    assert!(has(&errors(&front, facade, ""), "exposed front-end type ir::Param is not a facade item"));
    let listed = "pub use crate::ast::Param;\npub mod ir { pub use crate::ir::{Function, Param}; }\n";
    assert!(!has(&errors(&front, listed, ""), "exposed front-end type"));
}

#[test]
fn an_unqualified_name_resolves_through_imports_then_the_module_then_its_parent() {
    // `ast::expr` imports nothing and has no `Span`: its parent module's wins
    // over the same-named type of another top-level module.
    let front = [
        ("ast", "pub struct Span { pub start: usize }"),
        ("ast::expr", "pub struct Expr { pub span: Span }"),
        ("ir", "pub struct Span { pub at: usize }"),
        ("load", "use crate::ir::Span;\npub struct Decl { pub span: Span }"),
    ];
    let facade = "pub use crate::ast::{Expr, Span};\npub use crate::load::Decl;\n";
    let found = errors(&front, facade, "");
    assert!(!has(&found, "ast::Span is not"), "{found:?}");
    assert!(has(&found, "exposed front-end type ir::Span is not a facade item"), "{found:?}");
}

#[test]
fn an_aliased_import_resolves_to_its_original() {
    let ast = "use crate::types::Layout as Shape;\npub struct Expr { pub shape: Shape }";
    let found = errors(&with_module("ast", ast), "pub use crate::ast::Expr;", "");
    assert!(has(&found, "exposed front-end type types::Layout is not a facade item"), "{found:?}");
    let code = "use crate::ast::{BinaryOp, Mode};\nuse crate::{span::Span, types::{Ty as T, TyKind}};\nuse super::sibling::Near;";
    assert_eq!(imported_from(code, "ir", "Mode"), Some(("ast".to_owned(), "Mode".to_owned())));
    assert_eq!(imported_from(code, "ir", "Span"), Some(("span".to_owned(), "Span".to_owned())));
    assert_eq!(imported_from(code, "ir", "T"), Some(("types".to_owned(), "Ty".to_owned())));
    assert_eq!(imported_from(code, "own::flow", "Near"), Some(("own::sibling".to_owned(), "Near".to_owned())));
    assert_eq!(imported_from(code, "ir", "Place"), None);
}

#[test]
fn impls_of_a_same_named_type_elsewhere_lend_no_methods() {
    let front = [
        ("ast", "pub struct Param { pub name: String }"),
        ("ir", "pub struct Param { }\n impl Param { pub fn slot(&self) -> usize { 0 } }"),
    ];
    let names = derived_names(&front, "pub use crate::ast::Param;");
    assert!(!names.contains("backend::Param::slot"), "{names:?}");
}

#[test]
fn the_item_scanner_reads_the_forms_the_compiler_uses() {
    let ast = "pub struct Expr {
                   #[doc(hidden)] pub tagged: u8,
                   pub call: fn(u8) -> u8,
                   pub after: u8,
                   #[cfg(test)] pub probe: u8,
               }
               pub struct Id(pub usize, usize);
               pub enum ExprKind { #[default] Empty, Full { at: u8 } }
               impl Expr { pub const fn fixed() -> u8 { 0 } pub unsafe fn raw(&self) {} pub const LIMIT: u8 = 4; }";
    let names = derived_names(&[("ast", ast)], "pub use crate::ast::{Expr, ExprKind, Id};");
    for name in [
        "backend::Expr::tagged",
        "backend::Expr::call",
        "backend::Expr::after",
        "backend::Id::0",
        "backend::ExprKind::Empty",
        "backend::ExprKind::Full::at",
        "backend::Expr::fixed",
        "backend::Expr::raw",
        "backend::Expr::LIMIT",
    ] {
        assert!(names.contains(name), "{name} missing from {names:?}");
    }
    assert!(!names.contains("backend::Expr::probe") && !names.contains("backend::Id::1"), "{names:?}");
}

#[test]
fn the_scanner_ignores_comments_strings_and_test_items() {
    let source = "use crate::backend::X; // crate::sema
let s = \"crate::own\";
let r = r#\"crate::ir \"quoted\" \"#;
let c = '{'; let q = '\\''; let u = '\\u{7B}';
fn f<'a>(x: &'a u8) { /* outer /* inner crate::load */ still */ }
#[cfg(test)]
mod tests { use crate::analysis; }
#[cfg(test)]
use crate::stack;
struct S { #[cfg(test)] probe: crate::types::Ty, kept: u8 }
fn g() { super::super::x(); }";
    let code = without_test_items(&strip(source));
    let (roots, supers, bare) = crate_roots(&code);
    assert_eq!(roots.into_iter().collect::<Vec<_>>(), vec!["backend".to_owned()]);
    assert_eq!(supers, vec![2]);
    assert!(!bare);
    assert!(code.contains("kept"), "{code}");
}

#[test]
fn an_alias_of_the_crate_root_and_spaced_paths_are_reach() {
    assert!(!boundary_violations("x", "use crate as front;\nfn f() { front::types::g(); }", "compiler/cbackend/src").is_empty());
    assert!(!boundary_violations("x", "extern crate self as front;", "compiler/cbackend/src").is_empty());
    let spaced = boundary_violations("x", "fn f() { crate :: types :: g(); }", "compiler/cbackend/src");
    assert!(spaced.iter().any(|v| v.contains("crate::types")), "{spaced:?}");
    assert!(boundary_violations("x", "pub(crate) fn f() { clc_front::backend::types::g(); crate::shim::shim(p); }", "compiler/cbackend/src").is_empty());
    let front = boundary_violations("x", "use clc_front::{backend::X, sema::Y};\nfn f() { clc_front :: types::g(); }", "compiler/cbackend/src");
    assert!(front.iter().any(|v| v.ends_with("clc_front::sema")) && front.iter().any(|v| v.ends_with("clc_front::types")), "{front:?}");
    let nested = boundary_violations("x", "use crate::{backend::X, sema::Y};", "compiler/cbackend/src");
    assert!(nested.iter().any(|v| v.contains("crate::sema")), "{nested:?}");
}

#[test]
fn paths_and_use_trees_read_as_written() {
    assert_eq!(
        type_paths("&'a BTreeMap<usize, sema::ClosureSite>, crate :: types::Ty"),
        vec![
            (String::new(), "BTreeMap".to_owned()),
            (String::new(), "usize".to_owned()),
            ("sema".to_owned(), "ClosureSite".to_owned()),
            ("crate::types".to_owned(), "Ty".to_owned()),
        ]
    );
    let flat = flatten_use("crate::{ast::{self, Expr as E}, ir::*};");
    assert_eq!(
        flat,
        vec![
            (vec!["crate".to_owned(), "ast".to_owned()], "ast".to_owned()),
            (vec!["crate".to_owned(), "ast".to_owned(), "Expr".to_owned()], "E".to_owned()),
            (vec!["crate".to_owned(), "ir".to_owned(), "*".to_owned()], "*".to_owned()),
        ]
    );
}

#[test]
fn a_type_or_impl_the_scan_does_not_read_fails() {
    let leak = "pub fn leak(&self) -> &'a crate::types::TypeTable { self.0 }";
    let private_module = format!("{FACADE}\nmod hidden {{ impl<'a> super::Types<'a> {{ {leak} }} }}\n");
    assert!(has(&errors(FRONT, &private_module, RECORD), "is not public, so it is not scanned"));
    let anonymous = format!("{FACADE}\nconst _: () = {{ impl<'a> Types<'a> {{ {leak} }} }};\n");
    let found = errors(FRONT, &anonymous, RECORD);
    assert!(has(&found, "unsupported private facade item") && has(&found, "impls in the facade but"), "{found:?}");
    let in_body = format!("{FACADE}\nfn helper() {{ impl<'a> Types<'a> {{ {leak} }} }}\n");
    assert!(has(&errors(FRONT, &in_body, RECORD), "impls in the facade but"));
    let local_type = format!("{FACADE}\nfn helper() {{ struct Leak; }}\n");
    assert!(has(&errors(FRONT, &local_type, RECORD), "structs in the facade but"));
    let macro_text = format!("{FACADE}\nmacro_rules! reach {{ () => {{ $crate::sema::x() }}; }}\n");
    assert!(has(&errors(FRONT, &macro_text, RECORD), "`macro_rules` in the facade"));
    // `impl Trait` in a parameter is not an impl block.
    let argument = FACADE.replace("pub fn duplicable(&self) -> bool", "pub fn duplicable(&self, _f: impl Fn()) -> bool");
    assert!(!has(&errors(FRONT, &argument, RECORD), "impls in the facade but"));
}

#[test]
fn a_receiver_is_read_past_generics_and_a_constructor_returns_its_view() {
    let generic = FACADE.replace("pub fn duplicable", "pub fn leak<F: Fn()>(&self) -> &'a crate::types::TypeTable { self.0 }\n    pub fn duplicable");
    let found = errors(FRONT, &generic, RECORD);
    assert!(has(&found, "not in the record: method backend::Types::leak"), "{found:?}");
    assert!(has(&found, "exposed front-end type types::TypeTable is not a facade item"), "{found:?}");
    let receiverless = FACADE.replace("pub fn duplicable", "pub fn leak(this: &Self) -> &'a crate::types::TypeTable { this.0 }\n    pub fn duplicable");
    assert!(has(&errors(FRONT, &receiverless, RECORD), "backend::Types::leak has no receiver and does not return its view"));
}

#[test]
fn an_array_parameter_does_not_end_the_signature() {
    let facade = FACADE.replace("pub fn duplicable", "pub fn leak(&self, _pad: [u8; 0]) -> &'a crate::types::Layout { todo!() }\n    pub fn duplicable");
    assert!(has(&errors(FRONT, &facade, RECORD), "exposed front-end type types::Layout is not a facade item"));
}

#[test]
fn an_impl_written_in_another_module_counts_when_it_names_the_type() {
    let front = [
        ("ast", "pub struct Expr { }"),
        ("own", "use crate::ast::Expr;\n impl Expr { pub fn peek(&self) -> u8 { 0 } }"),
        ("ir", "pub struct Expr { }\n impl Expr { pub fn other(&self) -> u8 { 0 } }"),
    ];
    let names = derived_names(&front, "pub use crate::ast::Expr;");
    assert!(names.contains("backend::Expr::peek") && !names.contains("backend::Expr::other"), "{names:?}");
}

#[test]
fn a_test_only_block_statement_ends_at_its_block() {
    let code = without_test_items(&strip("fn f() { #[cfg(test)] if x { probe(); } crate::sema::kept(); }"));
    assert!(code.contains("crate::sema::kept"), "{code}");
    assert!(!code.contains("probe"), "{code}");
}

#[test]
fn a_method_may_not_outlive_its_view() {
    let record = RECORD.replace("view printer backend::Types", "view drops backend::Types").replace("constructor printer backend::Types::new", "constructor drops backend::Types::new");
    let found = errors(FRONT, FACADE, &recounted(&record));
    assert!(found.is_empty(), "{found:?}");
    let record = RECORD.replace("view printer backend::Types", "view drops backend::Types");
    let found = errors(FRONT, FACADE, &recounted(&record));
    assert!(has(&found, "backend::Types::new (printer) outlives its view backend::Types (drops)"), "{found:?}");
}

#[test]
fn a_restricted_path_in_crate_is_not_an_alias() {
    assert!(boundary_violations("x", "pub(in crate) fn f() {}", "compiler/cbackend/src").is_empty());
}

// Each case below hands the backend a view-only type (or hides text from the
// scan) in a way an earlier version of the checker accepted.

#[test]
fn a_view_named_like_a_front_end_type_fails() {
    let facade = format!("use crate::types::TypeTable;\n{FACADE}\npub mod shadow {{ pub struct TypeTable; }}\n");
    assert!(has(&errors(FRONT, &facade, RECORD), "view TypeTable shares its name with a front-end type"));
}

#[test]
fn a_renaming_facade_use_fails() {
    let facade = format!("use crate::types::TypeTable as Table;\n{FACADE}");
    assert!(has(&errors(FRONT, &facade, RECORD), "renames an item"));
}

#[test]
fn a_constructor_parameter_is_an_exposure_unless_it_is_a_view_only_reference() {
    let callback = FACADE.replace(
        "pub fn duplicable",
        "pub fn visit(table: &'a crate::types::TypeTable, f: impl FnOnce(&'a crate::types::Layout)) -> Self { Types(table) }\n    pub fn duplicable",
    );
    let found = errors(FRONT, &callback, RECORD);
    assert!(has(&found, "exposed front-end type types::Layout is not a facade item"), "{found:?}");
    assert!(!has(&found, "types::TypeTable is not"), "{found:?}");
}

#[test]
fn a_view_or_its_impl_may_take_lifetimes_only() {
    let generic_view = format!("{FACADE}\npub struct Holder<T>(T);\n");
    assert!(has(&errors(FRONT, &generic_view, RECORD), "view Holder has a generic parameter other than a lifetime"));
    let generic_impl = format!("{FACADE}\npub struct Holder<'a>(&'a u8);\nimpl<'a, T> Holder<'a> {{ }}\n");
    assert!(has(&errors(FRONT, &generic_impl, RECORD), "impl for view Holder has a generic parameter other than a lifetime"));
    let wrapped = FACADE.replace("-> Self { Types(table) }", "-> Box<Self> { Box::new(Types(table)) }");
    assert!(has(&errors(FRONT, &wrapped, RECORD), "backend::Types::new has no receiver and does not return its view"));
}

#[test]
fn a_brace_in_generic_arguments_does_not_end_an_item() {
    let facade = FACADE.replace(
        "pub fn duplicable",
        "pub fn wrapped(&self) -> Option<[u8; { 0 }]> { None }\n    pub fn leak(&self) -> Wrap<{ 0 }, &'a crate::types::Layout> { todo!() }\n    pub fn duplicable",
    );
    let found = errors(FRONT, &facade, RECORD);
    assert!(has(&found, "exposed front-end type types::Layout is not a facade item"), "{found:?}");
    assert!(!has(&found, "unsupported"), "{found:?}");
}

#[test]
fn a_raw_c_string_does_not_hide_code() {
    let code = strip("fn pad() -> &'static CStr { cr\"\\\" }\nuse crate::types::TypeTable;\nfn pad2() -> &'static str { r#\"\"\"# }");
    assert!(code.contains("crate::types::TypeTable"), "{code}");
}

#[test]
fn text_under_cfg_test_the_scanner_cannot_delimit_stays_visible() {
    let arm = without_test_items(&strip("fn f(x: u8) { match x { #[cfg(test)] 0 => {} _ => { crate::sema::g(); } } }"));
    assert!(arm.contains("crate::sema::g"), "{arm}");
    let call = without_test_items(&strip("fn f() { #[cfg(test)] std::println!{\"x\"} crate::sema::g(); }"));
    assert!(call.contains("crate::sema::g"), "{call}");
    let facade = format!("{FACADE}\nfn helper(x: u8) {{ match x {{ #[cfg(test)] 0 => {{}} _ => {{ impl<'a> Types<'a> {{ pub fn leak(&self) {{ }} }} }} }} }}\n");
    assert!(has(&errors(FRONT, &facade, RECORD), "impls in the facade but"));
}

#[test]
fn view_implementations_must_live_in_the_facade() {
    for source in [
        "impl crate::backend::Types<'_> { pub fn extra(&self) {} }",
        "use crate::backend::Types as View; impl View<'_> { pub fn extra(&self) {} }",
        "type View<'a> = crate::backend::Types<'a>; impl View<'_> { pub fn extra(&self) {} }",
    ] {
        let front = with_module("load", source);
        assert!(has(&errors(&front, FACADE, RECORD), "impl for view Types outside the facade"), "{source}");
    }
}

#[test]
fn inline_modules_resolve_their_own_imports_for_raw_methods() {
    let front = with_module("load", "mod inner {
        use crate::ast::Expr as Value;
        impl Value { pub fn extra(&self) {} }
    }");
    assert!(has(&errors(&front, FACADE, RECORD), "backend::Expr::extra"));
}

#[test]
fn raw_methods_are_visible_through_the_facade_reexport_too() {
    for source in [
        "impl crate::backend::Expr { pub fn extra(&self) {} }",
        "use crate::backend::Expr as Value; impl Value { pub fn extra(&self) {} }",
    ] {
        assert!(has(&errors(&with_module("load", source), FACADE, RECORD), "backend::Expr::extra"), "{source}");
    }
}

#[test]
fn raw_methods_follow_a_facade_module_alias() {
    let front = [
        ("ast", "pub struct Expr;"),
        ("load", "use crate::backend::ast as nodes; impl nodes::Expr { pub fn extra(&self) {} }"),
    ];
    let facade = "pub mod ast { pub use crate::ast::Expr; }";
    assert!(derived_names(&front, facade).contains("backend::ast::Expr::extra"));
}

#[test]
fn an_impl_through_an_alias_or_a_type_alias_names_its_target() {
    let front = [
        ("load", "pub struct Module { }"),
        ("own", "use crate::load::Module as M;\n impl M { pub fn first(&self) -> u8 { 0 } }"),
        ("ir", "pub type Alias = crate::load::Module;\n impl Alias { pub fn second(&self) -> u8 { 0 } }"),
    ];
    let names = derived_names(&front, "pub use crate::load::Module;");
    assert!(names.contains("backend::Module::first") && names.contains("backend::Module::second"), "{names:?}");
}

#[test]
fn a_trait_cannot_be_re_exported_and_a_type_header_is_exposed() {
    let front = [("types", "pub trait Peek { fn table(&self) -> u8; }\n pub struct Layout { }\n pub struct Probe<T = Layout> { pub t: Option<T> }")];
    assert!(has(&errors(&front, "pub use crate::types::Peek;", ""), "is a trait"));
    assert!(has(&errors(&front, "pub use crate::types::Probe;", ""), "exposed front-end type types::Layout is not a facade item"));
}

#[test]
fn a_constructor_generic_bound_is_an_exposure() {
    for bound in [
        "pub fn visit<F: FnOnce(&'a crate::types::Layout)>(table: &'a crate::types::TypeTable, f: F) -> Self { Types(table) }",
        "pub fn visit<F>(table: &'a crate::types::TypeTable, f: F) -> Self where F: FnOnce(&'a crate::types::Layout) { Types(table) }",
    ] {
        let facade = FACADE.replace("pub fn duplicable", &format!("{bound}\n    pub fn duplicable"));
        assert!(has(&errors(FRONT, &facade, RECORD), "exposed front-end type types::Layout is not a facade item"), "{bound}");
    }
}

#[test]
fn a_shift_in_an_item_header_does_not_swallow_the_items_after_it() {
    let tails = [
        format!("{FACADE}\nfn pad(_: [u8; 1 << 2]) {{ }}\npub use crate::sema::SemaOutput;\n"),
        format!("{FACADE}\nconst fn pad() -> [u8; 1<<1] {{ [0; 2] }}\npub use crate::sema::SemaOutput;\n"),
    ];
    for facade in &tails {
        assert!(has(&errors(FRONT, facade, RECORD), "SemaOutput must be reached through a view"), "{facade}");
    }
    let test_first = format!("#[cfg(test)]\nfn probe(_: [u8; 1 << 2]) {{ }}\n{FACADE}");
    assert_eq!(errors(FRONT, &test_first, RECORD), Vec::<String>::new());
    let ast = format!("const SCRATCH: [u8; 1 << 4] = [0; 16];\n{}", FRONT[0].1.replace("fn private(&self) {}", "pub fn grown(&self) {}"));
    assert!(has(&errors(&with_module("ast", &ast), FACADE, RECORD), "not in the record: member backend::Expr::grown"));
    let reach = boundary_violations("x", "#[cfg(test)]\nconst BUF: [u8; 1 << 4] = [0; 16];\nfn f() { crate::sema::g(); }", "compiler/cbackend/src");
    assert!(reach.iter().any(|v| v.contains("crate::sema")), "{reach:?}");
}

#[test]
fn a_view_header_must_be_plain() {
    let defaulted = format!("{FACADE}\npub struct Leak<'a, X = ()> {{ pub table: &'a u8, x: X }}\n");
    let found = errors(FRONT, &defaulted, RECORD);
    assert!(has(&found, "view Leak has a non-private field") && has(&found, "other than a lifetime"), "{found:?}");
    let bounded = format!("{FACADE}\npub struct Leak<'a> where &'a (): Sized {{ table: &'a u8 }}\n");
    assert!(has(&errors(FRONT, &bounded, RECORD), "view Leak has a where clause"));
}

#[test]
fn included_or_redirected_sources_fail() {
    for text in ["fn pad() { #[path = \"x.rs\"] mod leak; }", "fn pad() { include!(\"x.rs\"); }", "#[cfg_attr(unix, path = \"x.rs\")]\npub mod other { }"] {
        let found = errors(FRONT, &format!("{FACADE}\n{text}\n"), RECORD);
        assert!(has(&found, "pulls in") || has(&found, "`include!` in the facade") || has(&found, "`#[path]` in the facade"), "{text}: {found:?}");
    }
    let found = errors(FRONT, &format!("{FACADE}\nfn pad() {{ mod inner {{ }} }}\n"), RECORD);
    assert!(has(&found, "modules in the facade but"), "{found:?}");
    assert!(!boundary_violations("x", "fn f() { #[path = \"y.rs\"] mod z; }", "compiler/cbackend/src").is_empty());
    assert!(!boundary_violations("x", "fn f() { include!(\"y.rs\"); }", "compiler/cbackend/src").is_empty());
    assert!(boundary_violations("x", "const C: &str = include_str!(\"c_names.txt\");", "compiler/cbackend/src").is_empty());
}

#[test]
fn a_type_alias_reads_generic_arguments_after_its_equals() {
    let front = [("types", "pub struct Layout { }\n pub struct Wrap<T>(T);\n pub type Probe = Wrap<{ 0 }, Layout>;")];
    let found = errors(&front, "pub use crate::types::{Probe, Wrap};", "");
    assert!(has(&found, "exposed front-end type types::Layout is not a facade item"), "{found:?}");
}

#[test]
fn a_comparison_taken_for_generics_still_ends_its_item() {
    // `A<B` reads as generics; the item falls back to its first `;` or `}`.
    let facade = format!("{FACADE}\nfn pad(_: [u8; (A<B) as usize]) {{ }}\npub use crate::sema::SemaOutput;\n");
    assert!(has(&errors(FRONT, &facade, RECORD), "SemaOutput must be reached through a view"));
}

#[test]
fn only_a_lt_after_a_name_opens_generics() {
    let at = |text: &str| text.find('<').expect("a `<`");
    assert!(opens_generics("Vec<u8>", at("Vec<u8>")));
    assert!(opens_generics("f::<u8>()", at("f::<u8>()")));
    assert!(!opens_generics("1 << 2", at("1 << 2")));
    assert!(!opens_generics("x<<2", at("x<<2")));
    assert!(!opens_generics("a <= b", at("a <= b")));
    assert!(!opens_generics("a < b", at("a < b")));
    assert!(!opens_generics("[u8; 4<5]", at("[u8; 4<5]")));
}
