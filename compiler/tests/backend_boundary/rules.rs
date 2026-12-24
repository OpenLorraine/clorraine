//! What the C backend may name, checked on its own sources.
//!
//! The backend reads one crate, the IR. Within it, `build` makes and changes
//! plans, a few methods list recipes or change a record, and a few types give
//! access to those: the backend may name none of them, so it can only
//! translate the plan it is given.

use std::path::Path;

use super::audit::{crate_roots, hidden_sources, path_roots, rust_files, squeeze_paths, strip};
use super::refused::{REFUSED_METHODS, REFUSED_TYPES};

/// The modules of the IR crate the backend may name: every one but `build`.
pub(crate) const IR_MODULES: [&str; 9] = ["concrete", "decls", "diag", "graph", "ops", "plan", "profile", "span", "types"];

/// The types whose key or type the drop suite pins the readers of, by these
/// names.
const READ_TYPES: [&str; 3] = ["HelperRef", "RecipeKind", "RecipeView"];

/// The other members of the workspace, which the backend may not name.
const OTHER_MEMBERS: [&str; 2] = ["clc_front", "clc"];

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// What one backend file, its tests included, names that it may not; the file
/// is in repository directory `dir`. That is: another member of the workspace;
/// a module of the IR crate outside [`IR_MODULES`]; the IR crate named bare
/// (`use clc_ir as x;`, `extern crate`); a method of [`REFUSED_METHODS`], called
/// or named, or a type of [`REFUSED_TYPES`]; a macro of its own; another name for
/// a type of [`READ_TYPES`]; a `crate::` root other than the
/// backend's own modules; `crate` named other than as a path root; `include!`
/// or a `path` attribute; an `include_str!`/`include_bytes!` whose argument is
/// not one literal path inside the backend's sources or `compiler/runtime`; and
/// a `feature` condition anywhere but on the test-support module. (A `super::`
/// path cannot leave the backend's crate.)
pub(crate) fn boundary_violations(shown: &str, source: &str, dir: &str) -> Vec<String> {
    let code = strip(source);
    let (roots, _, bare) = crate_roots(&code);
    let mut violations = Vec::new();
    for root in roots {
        if !matches!(root.as_str(), "codegen" | "abi" | "shim") {
            violations.push(format!("{shown}: crate::{root}"));
        }
    }
    violations.extend(ir_violations(shown, &code));
    if bare {
        violations.push(format!("{shown}: `crate` names the crate root other than in a path"));
    }
    for hidden in hidden_sources(&code) {
        violations.push(format!("{shown}: {hidden} pulls in text the check does not read"));
    }
    let stripped: Vec<char> = code.chars().collect();
    let original: Vec<char> = source.chars().collect();
    violations.extend(include_violations(shown, &original, &stripped, dir));
    violations.extend(feature_violations(shown, &original, &stripped));
    violations
}

/// The names in stripped `code` that reach past what the backend may read of
/// the workspace's other members.
fn ir_violations(shown: &str, code: &str) -> Vec<String> {
    // `r#build` is the name `build`.
    let code = squeeze_paths(&code.replace("r#", ""));
    let chars: Vec<char> = code.chars().collect();
    let mut violations = Vec::new();
    for member in OTHER_MEMBERS {
        if !word_starts(&chars, member).is_empty() {
            violations.push(format!("{shown}: names the member {member}"));
        }
    }
    for root in path_roots(&code, "clc_ir") {
        if !IR_MODULES.contains(&root.as_str()) {
            violations.push(format!("{shown}: clc_ir::{root}"));
        }
    }
    for at in word_starts(&chars, "clc_ir") {
        if !chars[at + "clc_ir".len()..].starts_with(&[':', ':']) {
            violations.push(format!("{shown}: the IR crate is named other than as a path root"));
        }
    }
    for name in REFUSED_TYPES {
        if !word_starts(&chars, name).is_empty() {
            violations.push(format!("{shown}: names the type {name}"));
        }
    }
    if !word_starts(&chars, "macro_rules").is_empty() {
        violations.push(format!("{shown}: defines a macro, which can put a refused name together"));
    }
    for name in READ_TYPES {
        for at in word_starts(&chars, name) {
            let rest: String = chars[at + name.len()..].iter().take(8).collect();
            if rest.trim_start().starts_with("as ") {
                violations.push(format!("{shown}: gives {name} another name"));
            }
            if rest.starts_with("::{") || rest.starts_with("::*") {
                violations.push(format!("{shown}: names the variants of {name} alone"));
            }
        }
    }
    for name in REFUSED_METHODS {
        let member = |at: usize| {
            let before = chars[..at].iter().rev().copied().find(|c| !c.is_whitespace());
            matches!(before, Some('.' | ':'))
        };
        if word_starts(&chars, name).into_iter().any(member) {
            violations.push(format!("{shown}: uses the method {name}"));
        }
    }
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
fn the_backend_names_only_what_it_may_read_of_the_ir() {
    let src = super::root().join("compiler/cbackend/src");
    let files = rust_files(&src);
    assert!(files.len() > 10, "the backend sources are found ({})", files.len());
    let mut violations = Vec::new();
    let mut reads_the_ir = 0;
    for path in files {
        let shown = path.strip_prefix(&src).unwrap_or(&path).display().to_string();
        let within = path.parent().and_then(|dir| dir.strip_prefix(&src).ok()).map(|dir| dir.display().to_string()).unwrap_or_default();
        let dir = if within.is_empty() { "compiler/cbackend/src".to_owned() } else { format!("compiler/cbackend/src/{within}") };
        let source = read(&path);
        reads_the_ir += usize::from(!path_roots(&strip(&source), "clc_ir").is_empty());
        violations.extend(boundary_violations(&shown, &source, &dir));
    }
    assert!(violations.is_empty(), "names outside what the backend may read:\n{}", violations.join("\n"));
    assert!(reads_the_ir > 10, "the backend reads the IR crate ({reads_the_ir} files)");
}

#[test]
fn an_alias_of_the_crate_root_and_spaced_paths_are_reach() {
    let found = |source: &str| boundary_violations("x", source, "compiler/cbackend/src");
    assert!(!found("use crate as own;\nfn f() { own::types::g(); }").is_empty());
    assert!(!found("extern crate self as own;").is_empty());
    let spaced = found("fn f() { crate :: types :: g(); }");
    assert!(spaced.iter().any(|v| v.contains("crate::types")), "{spaced:?}");
    let nested = found("use crate::{codegen::X, sema::Y};");
    assert_eq!(nested, ["x: crate::sema"]);
    assert_eq!(found("pub(crate) fn f() { clc_ir::types::g(); crate::shim::shim(p); }"), Vec::<String>::new());
    let ir = found("use clc_ir::{plan::X, build::Y};\nfn f() { clc_ir :: missing::g(); }");
    assert_eq!(ir, ["x: clc_ir::build", "x: clc_ir::missing"]);
}

/// A name the backend may not use is found as a member only: a field, a local
/// or a function of its own with the same name is not one, and neither is text
/// in a comment or a literal.
#[test]
fn a_refused_method_is_found_as_a_member_only() {
    let found = |source: &str| boundary_violations("x", source, "compiler/cbackend/src");
    for allowed in [
        "fn f(recipes: &[u8]) -> usize { recipes.len() }",
        "fn recipes() -> u8 { 0 }",
        "// plan.recipes()\nconst A: &str = \"plan.recipes()\";",
        "fn f(p: P) { p.recipes_of_one(); p.old_recipes(); }",
    ] {
        assert_eq!(found(allowed), Vec::<String>::new(), "{allowed}");
    }
    for refused in ["fn f(p: P) { p.recipes(); }", "fn f(p: P) { p\n    .recipes ();\n}", "const F: fn() = P::recipes;", "fn f(p: P) { p.r#recipes(); }"] {
        assert_eq!(found(refused), ["x: uses the method recipes"], "{refused}");
    }
}

#[test]
fn included_or_redirected_sources_fail() {
    let found = |source: &str| boundary_violations("x", source, "compiler/cbackend/src");
    assert!(!found("fn f() { #[path = \"y.rs\"] mod z; }").is_empty());
    assert!(!found("fn f() { include!(\"y.rs\"); }").is_empty());
    assert!(found("const C: &str = include_str!(\"c_names.txt\");").is_empty());
}
