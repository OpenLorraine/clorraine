//! Specification tests for the single drop authority at the backend
//! boundary.
//!
//! Once the drop decisions live in the IR, the C backend no longer decides
//! which values to release: it translates the releases the IR names. So the
//! facade the backend reads through (`backend.rs`, its modules and its
//! `ALLOWLIST` record) must not offer any way to ask the question again:
//!
//! - no record entry is tagged to leave with the drop decisions (`drops`);
//! - no facade item, whether a view accessor, a facade function, a
//!   re-exported front-end function or any public member of a re-exported
//!   (`raw`) item, is one of the drop-deciding predicates (`needs_drop`,
//!   `duplicable`, `emits_drop`, `maybe_owns`) or an accessor that
//!   forwards one, directly or through front-end wrappers;
//! - the non-IR part of the record only shrinks from what it was when the
//!   drop decisions moved, so no replacement predicate arrives under a new
//!   name or tag;
//! - every record row has a consumer in the backend: the backend writes its
//!   name; or it is a re-exported item that a consumed row exposes as a
//!   field, payload, parameter or return type; or it is a member or variant
//!   (a variant's fields included) of such an exposed item, since the
//!   structural record check requires every row of an exposed item's public
//!   surface. And every facade path the backend writes is a record row.
//!
//! The authority check is a function over a set of sources, so the same
//! check runs on the real tree and on in-memory copies with a renamed
//! forwarder injected. Such a forwarder, recorded as an `ir` item with
//! matching counts, satisfies the structural record check of the boundary
//! suite; only the authority check can reject it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "backend_boundary/audit.rs"]
mod audit;

use audit::{check_facade, derive, flatten_use, index, matching_brace, parse_record, rust_files, squeeze_paths, strip, top_items, without_test_items, Index};

/// The drop-deciding predicates of the front end.
const PREDICATES: [&str; 4] = ["needs_drop", "duplicable", "emits_drop", "maybe_owns"];

/// The tag of record entries that leave the facade with the drop decisions.
const DROPS: &str = "drops";

/// The tag of record entries that stay with the IR.
const IR: &str = "ir";

/// Std trait methods a backend may call on any facade item through its path
/// (`Ty::default()`); derivable traits are not record members.
const DERIVABLE_METHODS: [&str; 10] = ["clone", "default", "eq", "ne", "cmp", "partial_cmp", "hash", "fmt", "to_string", "to_owned"];

// ---------------------------------------------------------------------------
// The sources the checks read.
// ---------------------------------------------------------------------------

/// The compiler directory.
fn compiler_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// One set of sources: the facade, its record, the front end (by module
/// path, without the facade and test-only modules), and the backend (by
/// file).
#[derive(Clone)]
struct Tree {
    facade: Vec<String>,
    record: String,
    front: Vec<(String, String)>,
    backend: Vec<(String, String)>,
}

/// The module path of a front-end source file relative to `src`.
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

/// The modules declared as files under `#[cfg(test)]`, with everything
/// below them.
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

/// The real tree.
fn real_tree() -> Tree {
    let front_src = compiler_dir().join("front/src");
    let mut facade = vec![read(&front_src.join("backend.rs"))];
    facade.extend(rust_files(&front_src.join("backend")).iter().map(|path| read(path)));
    let record = read(&front_src.join("backend/ALLOWLIST"));
    let files: Vec<(String, String)> = rust_files(&front_src)
        .into_iter()
        .map(|path| (module_path(path.strip_prefix(&front_src).expect("under src")), read(&path)))
        .collect();
    let test_only = test_only_modules(&files);
    let front = files
        .into_iter()
        .filter(|(module, _)| {
            module.split("::").next() != Some("backend")
                && !test_only.iter().any(|path| module == path || module.starts_with(&format!("{path}::")))
        })
        .collect();
    let backend_src = compiler_dir().join("cbackend/src");
    let backend = rust_files(&backend_src)
        .into_iter()
        .map(|path| (path.strip_prefix(&backend_src).unwrap_or(&path).display().to_string(), read(&path)))
        .collect();
    Tree { facade, record, front, backend }
}

// ---------------------------------------------------------------------------
// A small scanner for function bodies.
// ---------------------------------------------------------------------------

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The closing parenthesis matching the one at byte `open`.
fn matching_paren(code: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (at, c) in code[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + at);
                }
            }
            _ => {}
        }
    }
    None
}

/// Every function with a body in stripped `code`, nested ones included:
/// (name, body text between the braces).
fn fn_defs(code: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = code[from..].find("fn") {
        let start = from + at;
        from = start + 2;
        if code[..start].chars().next_back().is_some_and(ident_char) {
            continue;
        }
        let rest = &code[start + 2..];
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let trimmed = rest.trim_start();
        let name: String = trimmed.chars().take_while(|&c| ident_char(c)).collect();
        if name.is_empty() {
            continue;
        }
        let name_end = start + 2 + (rest.len() - trimmed.len()) + name.len();
        let Some(paren) = code[name_end..].find('(').map(|at| name_end + at) else { continue };
        let Some(close) = matching_paren(code, paren) else { continue };
        let tail = &code[close..];
        let (brace, semi) = (tail.find('{'), tail.find(';'));
        let Some(brace) = brace.filter(|&brace| semi.is_none_or(|semi| brace < semi)) else { continue };
        let open = close + brace;
        if let Some(end) = matching_brace(code, open) {
            out.push((name, code[open + 1..end].to_owned()));
            from = open + 1;
        }
    }
    out
}

/// The function a body forwards to when the body is one call expression,
/// possibly negated or returned: `self.0.duplicable(ty)` gives `duplicable`.
fn forwarded_call(body: &str) -> Option<String> {
    let mut text = body.trim();
    text = text.strip_suffix(';').unwrap_or(text).trim();
    if let Some(rest) = text.strip_prefix("return").filter(|rest| rest.starts_with(char::is_whitespace)) {
        text = rest.trim();
    }
    if text.contains(';') || text.contains('{') {
        return None;
    }
    let text = text.trim_start_matches('!').trim();
    if !text.ends_with(')') {
        return None;
    }
    let mut depth = 0usize;
    let mut open = None;
    for (at, c) in text.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(at);
                    break;
                }
            }
            _ => {}
        }
    }
    let before = text[..open?].trim_end();
    let name: String = before.chars().rev().take_while(|&c| ident_char(c)).collect::<Vec<_>>().into_iter().rev().collect();
    (!name.is_empty()).then_some(name)
}

/// The names of `names` that `body` calls anywhere.
fn calls_of<'a>(body: &str, names: &'a BTreeSet<String>) -> Vec<&'a str> {
    let code = squeeze_paths(body);
    names
        .iter()
        .filter(|name| {
            code.match_indices(name.as_str()).any(|(at, _)| {
                let before = code[..at].chars().next_back();
                let after = code[at + name.len()..].trim_start();
                !before.is_some_and(ident_char) && (after.starts_with('(') || after.starts_with("::<"))
            })
        })
        .map(String::as_str)
        .collect()
}

/// The stripped, test-free code of each front-end module.
fn front_code(tree: &Tree) -> Vec<(String, String)> {
    tree.front.iter().map(|(module, source)| (module.clone(), without_test_items(&strip(source)))).collect()
}

/// The drop-deciding names: the predicates and every front-end function
/// that forwards one of them, transitively.
fn deciding_names(code: &[(String, String)]) -> BTreeSet<String> {
    let defs: Vec<(String, String)> = code.iter().flat_map(|(_, code)| fn_defs(code)).collect();
    let mut names: BTreeSet<String> = PREDICATES.iter().map(|name| (*name).to_owned()).collect();
    loop {
        let before = names.len();
        for (name, body) in &defs {
            if !names.contains(name) && forwarded_call(body).is_some_and(|called| names.contains(&called)) {
                names.insert(name.clone());
            }
        }
        if names.len() == before {
            return names;
        }
    }
}

/// The front-end items the facade re-exports: facade path → (front module,
/// name).
fn facade_reexports(facade: &[String]) -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    for source in facade {
        let code = without_test_items(&strip(source));
        let mut scopes = vec![("backend".to_owned(), code.clone())];
        let mut from = 0;
        while let Some(at) = code[from..].find("pub mod ") {
            let start = from + at + "pub mod ".len();
            from = start;
            let name: String = code[start..].chars().take_while(|&c| ident_char(c)).collect();
            let Some(open) = code[start..].find('{').map(|at| start + at) else { continue };
            if let Some(close) = matching_brace(&code, open) {
                scopes.push((format!("backend::{name}"), code[open + 1..close].to_owned()));
            }
        }
        for (path, body) in scopes {
            for item in top_items(&body) {
                let Some(tree) = item.trim().strip_prefix("pub use ") else { continue };
                for (segments, local) in flatten_use(tree) {
                    if segments.first().map(String::as_str) == Some("crate") && segments.len() >= 3 {
                        let module = segments[1..segments.len() - 1].join("::");
                        out.insert(format!("{path}::{local}"), (module, segments[segments.len() - 1].clone()));
                    }
                }
            }
        }
    }
    out
}

/// The public functions of the front-end `impl` blocks of type `name`
/// defined in `module` (or below it): (method name, body).
fn raw_methods(index: &Index, module: &str, name: &str) -> Vec<(String, String)> {
    let within = |candidate: &str| candidate == module || candidate.starts_with(&format!("{module}::"));
    let Some(def) = index.items.get(name).and_then(|defs| defs.iter().find(|def| def.module == module).or_else(|| defs.iter().find(|def| within(&def.module))))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for found in &index.impls {
        if found.trait_name.is_some() || !found.resolved.iter().any(|(m, n)| *m == def.module && n == name) {
            continue;
        }
        for item in top_items(&found.body) {
            let mut text = item.trim();
            while text.starts_with("#[") {
                let close = text.find(']').map_or(text.len(), |at| at + 1);
                text = text[close..].trim_start();
            }
            if !text.starts_with("pub") {
                continue;
            }
            out.extend(fn_defs(text).into_iter().take(1));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The checks.
// ---------------------------------------------------------------------------

/// Record entries tagged to leave with the drop decisions, and count lines
/// for that tag.
fn drop_tagged(tree: &Tree) -> Vec<String> {
    let record = parse_record(&tree.record);
    let mut found: Vec<String> =
        record.entries.iter().filter(|(_, tag)| tag.as_str() == DROPS).map(|(entry, _)| format!("{} {DROPS} {}", entry.kind, entry.name)).collect();
    found.extend(record.counts.iter().filter(|((_, tag), n)| tag == DROPS && **n > 0).map(|((kind, _), n)| format!("count {kind} {DROPS} {n}")));
    found
}

/// Facade items, recorded or derived, that are one of the predicates by
/// name.
fn named_predicates(tree: &Tree, index: &Index) -> Vec<String> {
    let mut names: BTreeSet<String> = parse_record(&tree.record).entries.keys().map(|entry| format!("{} {}", entry.kind, entry.name)).collect();
    names.extend(derive(&tree.facade, index).entries.iter().map(|entry| format!("{} {}", entry.kind, entry.name)));
    names.into_iter().filter(|line| line.rsplit("::").next().is_some_and(|last| PREDICATES.contains(&last))).collect()
}

/// Facade items that forward a drop-deciding name: a facade function body
/// that calls one anywhere, and a re-exported front-end function or a public
/// method of a re-exported item whose body forwards one.
fn forwarders(tree: &Tree, index: &Index) -> Vec<String> {
    let code = front_code(tree);
    let deciding = deciding_names(&code);
    let mut found = Vec::new();
    for source in &tree.facade {
        for (name, body) in fn_defs(&without_test_items(&strip(source))) {
            for called in calls_of(&body, &deciding) {
                found.push(format!("facade fn {name} calls {called}"));
            }
        }
    }
    let front_fns: Vec<(String, String, String)> =
        code.iter().flat_map(|(module, code)| fn_defs(code).into_iter().map(move |(name, body)| (module.clone(), name, body))).collect();
    for (path, (module, name)) in facade_reexports(&tree.facade) {
        for (method, body) in raw_methods(index, &module, &name) {
            if let Some(called) = forwarded_call(&body).filter(|called| deciding.contains(called)) {
                found.push(format!("{path}::{method} forwards {called}"));
            }
        }
        let within = |candidate: &str| candidate == module || candidate.starts_with(&format!("{module}::"));
        if !index.items.contains_key(&name) {
            for (_, _, body) in front_fns.iter().filter(|(m, n, _)| within(m) && *n == name) {
                if let Some(called) = forwarded_call(body).filter(|called| deciding.contains(called)) {
                    found.push(format!("{path} forwards {called}"));
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// The authority check: every way the facade offers to decide a drop.
fn authority_violations(tree: &Tree) -> Vec<String> {
    let index = index(&tree.front);
    let mut found: Vec<String> = drop_tagged(tree).into_iter().map(|line| format!("drop-tagged: {line}")).collect();
    found.extend(named_predicates(tree, &index).into_iter().map(|line| format!("predicate: {line}")));
    found.extend(forwarders(tree, &index).into_iter().map(|line| format!("forwarder: {line}")));
    found
}

/// The structural record check of the boundary suite.
fn structural_errors(tree: &Tree) -> Vec<String> {
    check_facade(&tree.facade, &index(&tree.front), &tree.record)
}

/// Non-IR record entries that are not in the baseline with the same tag, and
/// non-IR counts above the baseline's.
fn growth(tree: &Tree, baseline: &str) -> Vec<String> {
    let base = parse_record(baseline);
    assert!(base.errors.is_empty(), "the baseline parses: {:?}", base.errors);
    let record = parse_record(&tree.record);
    let mut found = Vec::new();
    for (entry, tag) in record.entries.iter().filter(|(_, tag)| tag.as_str() != IR) {
        if base.entries.get(entry) != Some(tag) {
            found.push(format!("new non-IR entry: {} {tag} {}", entry.kind, entry.name));
        }
    }
    let tally = |entries: &BTreeMap<audit::Entry, String>| {
        let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        for (entry, tag) in entries.iter().filter(|(_, tag)| tag.as_str() != IR) {
            *counts.entry((entry.kind.clone(), tag.clone())).or_insert(0) += 1;
        }
        counts
    };
    let before = tally(&base.entries);
    for (key, n) in tally(&record.entries) {
        let limit = before.get(&key).copied().unwrap_or(0);
        if n > limit {
            found.push(format!("{} {} grew from {limit} to {n}", key.0, key.1));
        }
    }
    found
}

/// The identifiers of the backend's code.
fn backend_identifiers(tree: &Tree) -> BTreeSet<String> {
    let mut idents = BTreeSet::new();
    for (_, source) in &tree.backend {
        let code = strip(source);
        let mut current = String::new();
        for c in code.chars().chain(std::iter::once(' ')) {
            if ident_char(c) {
                current.push(c);
            } else if !current.is_empty() {
                idents.insert(std::mem::take(&mut current));
            }
        }
    }
    idents
}

/// Record rows the backend does not consume. A row is consumed when the
/// backend writes its name; when it is a re-exported item that a consumed
/// row exposes (a field, payload, parameter or return type of something the
/// backend uses), which the backend handles without naming it; or when it is
/// a member or variant, or a variant's field, of such an exposed item.
fn rows_without_consumer(tree: &Tree) -> Vec<String> {
    let idents = backend_identifiers(tree);
    let record = parse_record(&tree.record);
    let mut consumed: BTreeSet<String> = record
        .entries
        .keys()
        .filter(|entry| entry.name.rsplit("::").next().is_some_and(|last| idents.contains(last)))
        .map(|entry| entry.name.clone())
        .collect();
    let exposures = derive(&tree.facade, &index(&tree.front)).exposures;
    let mut exposed_items: BTreeSet<String> = BTreeSet::new();
    let within_exposed = |name: &str, exposed_items: &BTreeSet<String>| {
        let segments: Vec<&str> = name.split("::").collect();
        (1..segments.len()).any(|len| exposed_items.contains(&segments[..len].join("::")))
    };
    loop {
        let before = (consumed.len(), exposed_items.len());
        for (exposer, exposed) in &exposures {
            if consumed.contains(exposer) {
                consumed.insert(exposed.clone());
                exposed_items.insert(exposed.clone());
            }
        }
        for entry in record.entries.keys() {
            if matches!(entry.kind.as_str(), "member" | "variant") && within_exposed(&entry.name, &exposed_items) {
                consumed.insert(entry.name.clone());
            }
        }
        if (consumed.len(), exposed_items.len()) == before {
            break;
        }
    }
    record
        .entries
        .iter()
        .filter(|(entry, _)| !consumed.contains(&entry.name))
        .map(|(entry, tag)| format!("{} {tag} {}", entry.kind, entry.name))
        .collect()
}

/// The path text starting at byte `at` of squeezed code: identifiers, `::`
/// and one brace tree.
fn path_text(code: &str, at: usize) -> String {
    let mut end = at;
    let bytes = code.as_bytes();
    while end < code.len() {
        let c = bytes[end] as char;
        if ident_char(c) || c == ':' || c == '*' {
            end += 1;
        } else if c == '{' && code[..end].ends_with("::") {
            match matching_brace(code, end) {
                Some(close) => {
                    end = close + 1;
                    break;
                }
                None => break,
            }
        } else {
            break;
        }
    }
    code[at..end].trim_end_matches(':').to_owned()
}

/// Facade paths the backend writes that no record row covers.
fn uses_outside_the_record(tree: &Tree) -> Vec<String> {
    let record = parse_record(&tree.record);
    let entries: BTreeSet<&str> = record.entries.keys().map(|entry| entry.name.as_str()).collect();
    let raws: BTreeSet<&str> = record.entries.keys().filter(|entry| entry.kind == "raw").map(|entry| entry.name.as_str()).collect();
    let mut modules = BTreeSet::new();
    for name in &entries {
        let segments: Vec<&str> = name.split("::").collect();
        for len in 1..segments.len() {
            modules.insert(segments[..len].join("::"));
        }
    }
    let covered = |path: &str| -> bool {
        if entries.contains(path) || modules.contains(path) {
            return true;
        }
        if let Some(prefix) = path.strip_suffix("::*") {
            return entries.contains(prefix) || modules.contains(prefix);
        }
        path.rsplit_once("::").is_some_and(|(parent, last)| raws.contains(parent) && DERIVABLE_METHODS.contains(&last))
    };
    let mut found = BTreeSet::new();
    for (shown, source) in &tree.backend {
        let code = squeeze_paths(&strip(source));
        let mut imports: BTreeMap<String, String> = BTreeMap::new();
        for (at, _) in code.match_indices("clc_front::backend") {
            if code[..at].chars().next_back().is_some_and(ident_char) {
                continue;
            }
            let before = code[..at].trim_end();
            let imported = before.ends_with("use") && !before[..before.len() - 3].chars().next_back().is_some_and(ident_char);
            for (segments, local) in flatten_use(&path_text(&code, at)) {
                let path = segments[1..].join("::");
                if !covered(&path) {
                    found.insert(format!("{shown}: {path}"));
                }
                if imported && local != "*" {
                    imports.insert(local, path);
                }
            }
        }
        for (local, path) in &imports {
            let pattern = format!("{local}::");
            for (at, _) in code.match_indices(&pattern) {
                let before = &code[..at];
                if before.chars().next_back().is_some_and(ident_char) || before.ends_with("::") {
                    continue;
                }
                let rest = path_text(&code, at + pattern.len());
                if rest.is_empty() || rest.contains('{') {
                    continue;
                }
                let full = format!("{path}::{rest}");
                if !covered(&full) {
                    found.insert(format!("{shown}: {full}"));
                }
            }
        }
    }
    found.into_iter().collect()
}

// ---------------------------------------------------------------------------
// Injected forwarders.
// ---------------------------------------------------------------------------

/// `record` with one more entry and its count line raised to match.
fn with_entry(record: &str, kind: &str, tag: &str, name: &str) -> String {
    let prefix = format!("# count {kind} {tag} ");
    let mut counted = false;
    let mut lines: Vec<String> = record
        .lines()
        .map(|line| match line.strip_prefix(&prefix).and_then(|n| n.trim().parse::<usize>().ok()) {
            Some(n) => {
                counted = true;
                format!("{prefix}{}", n + 1)
            }
            None => line.to_owned(),
        })
        .collect();
    if !counted {
        lines.insert(0, format!("{prefix}1"));
    }
    lines.push(format!("{kind} {tag} {name}"));
    lines.join("\n") + "\n"
}

/// The tree with a renamed forwarder to `duplicable` added to the `Lowered`
/// view, which stays with the IR, and recorded as an `ir` method.
fn with_view_forwarder(tree: &Tree) -> Tree {
    let mut mutated = tree.clone();
    let anchor = "impl<'a> Lowered<'a> {";
    let facade = &mut mutated.facade[0];
    assert!(facade.contains(anchor), "the facade defines the Lowered view's accessors");
    *facade = facade.replacen(
        anchor,
        &format!("{anchor}\n    /// Whether a value of `ty` is plain.\n    pub fn plain_value(&self, ty: &types::Ty) -> bool {{\n        self.sema.table.duplicable(ty)\n    }}\n"),
        1,
    );
    mutated.record = with_entry(&tree.record, "method", IR, "backend::Lowered::plain_value");
    mutated
}

/// The tree with a renamed public method forwarding `duplicable` added to
/// the front end's `Ty`, which the facade re-exports and the backend keeps
/// using, and recorded as an `ir` member. Its signature names only `Ty`, so
/// the injection depends on no other facade item.
fn with_raw_forwarder(tree: &Tree) -> Tree {
    let mut mutated = tree.clone();
    let index = index(&tree.front);
    let (module, name) = facade_reexports(&tree.facade).get("backend::types::Ty").cloned().expect("the facade re-exports Ty");
    let within = |candidate: &str| candidate == module || candidate.starts_with(&format!("{module}::"));
    let home = index.items.get(&name).and_then(|defs| defs.iter().find(|def| within(&def.module))).map(|def| def.module.clone()).expect("Ty is defined");
    let source = mutated.front.iter_mut().find(|(module, _)| *module == home).map(|(_, source)| source).expect("Ty's module");
    source.push_str(&format!(
        "\nimpl {name} {{\n    /// Whether this value is plain.\n    pub fn plain_in(&self, within: &{name}) -> bool {{\n        within.duplicable(self)\n    }}\n}}\n"
    ));
    mutated.record = with_entry(&tree.record, "member", IR, "backend::types::Ty::plain_in");
    mutated
}

/// Requires `mutated` to keep the structural check and the shrink check
/// where `tree` had them while the authority check rejects `name`.
fn assert_caught(tag: &str, tree: &Tree, mutated: &Tree, name: &str) {
    assert_ne!(mutated.record, tree.record, "{tag}: the record changed");
    let (before, after) = (structural_errors(tree), structural_errors(mutated));
    assert!(before.is_empty(), "{tag}: the real facade matches its record:\n{}", before.join("\n"));
    assert!(after.is_empty(), "{tag}: the injected forwarder passes the structural check:\n{}", after.join("\n"));
    let baseline = read(&compiler_dir().join("tests/fixtures/drop_boundary/non_ir_baseline.txt"));
    assert_eq!(growth(mutated, &baseline), growth(tree, &baseline), "{tag}: the injection adds no non-IR entry");
    let real = authority_violations(tree);
    assert!(!real.iter().any(|line| line.contains(name)), "{tag}: the real tree has no {name}");
    let caught: Vec<String> = authority_violations(mutated).into_iter().filter(|line| !real.contains(line)).collect();
    assert!(
        caught.iter().any(|line| line.contains(name) && line.contains("duplicable")),
        "{tag}: the authority check rejects {name}; new findings: {caught:?}"
    );
}

// ---------------------------------------------------------------------------
// The real tree.
// ---------------------------------------------------------------------------

/// No record entry is tagged to leave with the drop decisions, and no count
/// line counts such entries: they are gone.
#[test]
fn no_record_entry_is_tagged_with_the_drop_decisions() {
    let found = drop_tagged(&real_tree());
    assert!(found.is_empty(), "entries still tagged `{DROPS}`:\n{}", found.join("\n"));
}

/// No facade item, recorded or derived from the sources, is a drop-deciding
/// predicate by name, whatever its kind.
#[test]
fn no_facade_item_is_a_drop_deciding_predicate() {
    let tree = real_tree();
    let found = named_predicates(&tree, &index(&tree.front));
    assert!(found.is_empty(), "drop-deciding predicates in the facade:\n{}", found.join("\n"));
}

/// No facade function calls a drop-deciding name, and no re-exported
/// front-end function or public method of a re-exported item forwards one.
#[test]
fn no_facade_item_forwards_a_drop_deciding_predicate() {
    let tree = real_tree();
    let found = forwarders(&tree, &index(&tree.front));
    assert!(found.is_empty(), "accessors that answer a drop question:\n{}", found.join("\n"));
}

/// The non-IR part of the record only shrinks from its baseline: no entry
/// is added to it or moved within it, and no non-IR count grows.
#[test]
fn the_non_ir_part_of_the_record_only_shrinks() {
    let baseline = read(&compiler_dir().join("tests/fixtures/drop_boundary/non_ir_baseline.txt"));
    let found = growth(&real_tree(), &baseline);
    assert!(found.is_empty(), "the non-IR record grew:\n{}", found.join("\n"));
}

/// Every record row has a backend consumer: the backend writes its name, or
/// it is a re-exported item a consumed row exposes, or a member or variant
/// of such an item.
#[test]
fn every_record_row_has_a_backend_consumer() {
    let found = rows_without_consumer(&real_tree());
    assert!(found.is_empty(), "record rows the backend never uses:\n{}", found.join("\n"));
}

/// Every facade path the backend writes, directly or through a name it
/// imported from the facade, is a record row or a facade module.
#[test]
fn every_backend_use_of_the_facade_is_a_record_row() {
    let tree = real_tree();
    let found = uses_outside_the_record(&tree);
    assert!(found.is_empty(), "facade paths outside the record:\n{}", found.join("\n"));
    assert!(tree.backend.iter().any(|(_, source)| source.contains("clc_front::backend")), "the backend's facade uses are found");
}

// ---------------------------------------------------------------------------
// Mutation controls.
// ---------------------------------------------------------------------------

/// A renamed forwarder to `duplicable` on a view that stays with the IR,
/// recorded as an `ir` method with its count, passes the structural record
/// check and adds no non-IR entry, but the authority check rejects it.
#[test]
fn a_renamed_view_forwarder_passes_the_structural_check_but_not_the_authority_check() {
    let tree = real_tree();
    assert_caught("view", &tree, &with_view_forwarder(&tree), "plain_value");
}

/// A renamed public method forwarding `duplicable` on a re-exported front-end
/// item, recorded as an `ir` member with its count, passes the structural
/// record check and adds no non-IR entry, but the authority check rejects it.
#[test]
fn a_renamed_raw_member_forwarder_passes_the_structural_check_but_not_the_authority_check() {
    let tree = real_tree();
    assert_caught("raw member", &tree, &with_raw_forwarder(&tree), "plain_in");
}

// ---------------------------------------------------------------------------
// The authority check on a small facade.
// ---------------------------------------------------------------------------

/// A front end with one predicate, one wrapper that forwards it and one
/// ordinary type question.
const SMALL_FRONT: &str = "pub struct Ty;
pub struct TypeTable;
impl TypeTable {
    pub fn duplicable(&self, ty: &Ty) -> bool { true }
    pub fn is_plain(&self, ty: &Ty) -> bool { self.duplicable(ty) }
    pub fn size_of(&self, ty: &Ty) -> usize { 0 }
}
";

/// A facade over the small front end that asks only the size question.
const SMALL_FACADE: &str = "pub struct Types<'a>(&'a crate::types::TypeTable);
impl<'a> Types<'a> {
    pub fn size_of(&self, ty: &types::Ty) -> usize {
        self.0.size_of(ty)
    }
}
pub mod types {
    pub use crate::types::Ty;
}
";

/// The small facade's record.
const SMALL_RECORD: &str = "# count view ir 1
# count method ir 1
# count raw ir 1
view ir backend::Types
method ir backend::Types::size_of
raw ir backend::types::Ty
";

fn small_tree(facade: &str, record: &str) -> Tree {
    Tree {
        facade: vec![facade.to_owned()],
        record: record.to_owned(),
        front: vec![("types".to_owned(), SMALL_FRONT.to_owned())],
        backend: Vec::new(),
    }
}

/// The small facade with `method` added to the `Types` view and recorded.
fn small_with(method: &str, name: &str) -> Tree {
    let facade = SMALL_FACADE.replacen("impl<'a> Types<'a> {", &format!("impl<'a> Types<'a> {{\n{method}"), 1);
    small_tree(&facade, &with_entry(SMALL_RECORD, "method", IR, &format!("backend::Types::{name}")))
}

/// A facade that asks no drop question passes both checks, so the
/// authority check is not red by construction.
#[test]
fn a_facade_without_drop_questions_passes_the_authority_check() {
    let tree = small_tree(SMALL_FACADE, SMALL_RECORD);
    assert_eq!(structural_errors(&tree), Vec::<String>::new());
    assert_eq!(authority_violations(&tree), Vec::<String>::new());
}

/// The predicate by name, a negated forwarder under a new name, a forwarder
/// through a front-end wrapper, and an entry tagged with the drop decisions
/// are each rejected; every injection keeps the structural check.
#[test]
fn every_way_to_ask_the_drop_question_is_rejected() {
    let cases = [
        ("named", small_with("    pub fn duplicable(&self, ty: &types::Ty) -> bool { self.0.duplicable(ty) }\n", "duplicable"), "duplicable"),
        ("negated", small_with("    pub fn owning(&self, ty: &types::Ty) -> bool { !self.0.duplicable(ty) }\n", "owning"), "owning"),
        ("wrapped", small_with("    pub fn plain(&self, ty: &types::Ty) -> bool { self.0.is_plain(ty) }\n", "plain"), "is_plain"),
        (
            "tagged",
            small_tree(
                &SMALL_FACADE.replacen("impl<'a> Types<'a> {", "impl<'a> Types<'a> {\n    pub fn width(&self, ty: &types::Ty) -> usize { self.0.size_of(ty) }\n", 1),
                &with_entry(SMALL_RECORD, "method", DROPS, "backend::Types::width"),
            ),
            "width",
        ),
    ];
    for (tag, tree, name) in cases {
        assert_eq!(structural_errors(&tree), Vec::<String>::new(), "{tag}: the injection keeps the structural check");
        let found = authority_violations(&tree);
        assert!(found.iter().any(|line| line.contains(name)), "{tag}: rejected, naming {name}: {found:?}");
    }
}

/// Both consumer directions report on a small tree: a facade path the
/// backend writes that no row covers, and a row the backend never uses.
#[test]
fn the_consumer_checks_report_in_both_directions() {
    let mut tree = small_tree(SMALL_FACADE, SMALL_RECORD);
    tree.backend = vec![(
        "probe.rs".to_owned(),
        "use clc_front::backend::types::Ty;\nfn f(t: &clc_front::backend::Types) -> usize {\n    t.size_of(&Ty)\n}\n".to_owned(),
    )];
    assert_eq!(uses_outside_the_record(&tree), Vec::<String>::new());
    assert_eq!(rows_without_consumer(&tree), Vec::<String>::new());
    tree.backend[0].1.push_str("fn g() -> usize {\n    let _ = clc_front::backend::types::Missing;\n    Ty::depth()\n}\n");
    assert_eq!(uses_outside_the_record(&tree), vec!["probe.rs: backend::types::Missing".to_owned(), "probe.rs: backend::types::Ty::depth".to_owned()]);
    tree.backend[0].1 = tree.backend[0].1.replace("t.size_of(&Ty)", "0");
    assert_eq!(rows_without_consumer(&tree), vec!["method ir backend::Types::size_of".to_owned()]);
}
