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
//! - no facade item lists the recipes or looks one up by type, so the
//!   backend cannot recompute a drop answer by searching them: no result,
//!   public field or payload is a collection of recipes, no accessor returns
//!   a collection of recipe identifiers but the box-helper inventory the
//!   backend must emit, and no accessor takes a type or a type's key and
//!   returns a recipe or its identifier, under any name;
//! - the backend cannot build a key that selects a recipe or a helper: a
//!   re-exported type that a recipe or helper lookup takes has no public
//!   field and no public constructor (an inherent `pub fn` returning it, a
//!   constructing trait impl, a derived `Default`, or enum variants), so
//!   keys come only from the helper inventory or from a recipe; an
//!   identifier's index is readable but cannot be written;
//! - only the backend code that spells helpers and recipes into C reads a
//!   helper's key or a recipe's type, and only a pinned set of emitters
//!   receives what it hands on: the helper inventory must exist, but with
//!   forced helpers it names every droppable aggregate, so a new comparison
//!   of keys or recipe types with a type would rebuild the drop answer;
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

// ---------------------------------------------------------------------------
// Recipe listings and type-indexed recipe lookups.
// ---------------------------------------------------------------------------

/// The facade items allowed to return a collection of recipe identifiers:
/// the box-helper inventory, one recipe for each box helper the backend must
/// emit.
const ID_INVENTORIES: [&str; 1] = ["backend::ir::PlanView::box_helpers"];

/// The words that name a type or a type's key in a parameter.
const TYPE_INDEXES: [&str; 4] = ["Ty", "TyKind", "str", "String"];

/// Whether `text` names `word` as a whole identifier.
fn names_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(ident_char) && !text[at + word.len()..].chars().next().is_some_and(ident_char)
    })
}

/// `ty` without whitespace, lifetimes (and the generic lists they leave
/// empty), references and `Option` wrappers.
fn unwrapped(ty: &str) -> String {
    let mut text = ty.to_owned();
    while let Some(at) = text.find('\'') {
        let end = text[at + 1..].find(|c: char| !ident_char(c)).map_or(text.len(), |len| at + 1 + len);
        text.replace_range(at..end, "");
    }
    text.retain(|c| !c.is_whitespace());
    loop {
        let tidy = text.replace("<,", "<").replace(",>", ">").replace("<>", "");
        if tidy == text {
            break;
        }
        text = tidy;
    }
    loop {
        let trimmed = text.trim_start_matches('&').trim_start_matches("mut").to_owned();
        if let Some(inner) = trimmed.strip_prefix("Option<").and_then(|rest| rest.strip_suffix('>')) {
            text = inner.to_owned();
        } else if trimmed == text {
            return text;
        } else {
            text = trimmed;
        }
    }
}

/// Whether `ty` holds more than one `item` (a slice, a vector, a map, an
/// iterator or a tuple of them), rather than one, possibly referenced or
/// optional.
fn collection_of(ty: &str, item: &str) -> bool {
    let single = unwrapped(ty);
    names_word(&single, item) && single != item && !single.ends_with(&format!("::{item}"))
}

/// The facade path of the accessor that gives one recipe by identifier.
const RECIPE_ACCESSOR: &str = "backend::ir::PlanView::recipe";

/// The names of the types that carry a recipe: `Recipe`, and the type the
/// one-recipe accessor returns, whatever it is called.
fn recipe_types(callables: &[(String, String, String)]) -> Vec<String> {
    let mut words = vec!["Recipe".to_owned()];
    for (path, _, result) in callables.iter().filter(|(path, _, _)| path == RECIPE_ACCESSOR) {
        let base = unwrapped(result);
        let base = base.split('<').next().unwrap_or("").rsplit("::").next().unwrap_or("").to_owned();
        assert!(!base.is_empty(), "{path} returns a named type: {result}");
        words.push(base);
    }
    words.sort();
    words.dedup();
    words
}

/// Whether `text` names one of `words`.
fn names_any(text: &str, words: &[String]) -> bool {
    words.iter().any(|word| names_word(text, word))
}

/// Whether `ty` is a map keyed by a type or a type's key whose values are
/// recipes or recipe identifiers.
fn type_keyed_recipe_map(ty: &str, recipes: &[String]) -> bool {
    let text: String = ty.chars().filter(|c| !c.is_whitespace()).collect();
    text.match_indices("Map<").any(|(at, _)| {
        let inner = &text[at + "Map<".len()..];
        let key = inner.split(',').next().unwrap_or("");
        TYPE_INDEXES.iter().any(|word| names_word(key, word)) && (names_any(inner, recipes) || names_word(inner, "RecipeId"))
    })
}

/// The parameters and result of a function signature written from its
/// name or its `fn` on.
fn signature_parts(signature: &str) -> Option<(String, String)> {
    let open = signature.find('(')?;
    let close = matching_paren(signature, open)?;
    let params = signature[open + 1..close].to_owned();
    let tail = &signature[close + 1..];
    let end = [tail.find('{'), tail.find(';'), tail.find(" where ")].into_iter().flatten().min().unwrap_or(tail.len());
    let result = tail[..end].trim().strip_prefix("->").map(|ret| ret.trim().to_owned()).unwrap_or_default();
    Some((params, result))
}

/// The public functions written in stripped `code`, `pub(…)` ones
/// included: (name, parameters, result).
fn public_signatures(code: &str) -> Vec<(String, String, String)> {
    signatures(code, true)
}

/// The functions written in stripped `code` as `pub`, and as `pub(…)` too
/// when `restricted` is set: (name, parameters, result).
fn signatures(code: &str, restricted: bool) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = code[from..].find("fn") {
        let start = from + at;
        from = start + 2;
        if code[..start].chars().next_back().is_some_and(ident_char) || !code[start + 2..].starts_with(char::is_whitespace) {
            continue;
        }
        let before = code[..start].trim_end();
        let public = before.ends_with("pub")
            || (restricted && before.ends_with(')') && before.rfind("pub(").is_some_and(|open| !before[open..].contains('\n')));
        let name: String = code[start + 2..].trim_start().chars().take_while(|&c| ident_char(c)).collect();
        if !public || name.is_empty() {
            continue;
        }
        if let Some((params, result)) = signature_parts(&code[start..]) {
            out.push((name, params, result));
        }
    }
    out
}

/// The facade's callables as (path, parameters, result), and the public
/// fields and payloads of its re-exported items as (path, type).
fn facade_surface(tree: &Tree, index: &Index) -> (Vec<(String, String, String)>, Vec<(String, String)>) {
    let mut callables = Vec::new();
    for source in &tree.facade {
        for (name, params, result) in public_signatures(&without_test_items(&strip(source))) {
            callables.push((format!("facade fn {name}"), params, result));
        }
    }
    let mut data = Vec::new();
    for (path, (module, name)) in facade_reexports(&tree.facade) {
        let within = |candidate: &str| candidate == module || candidate.starts_with(&format!("{module}::"));
        let Some(def) = index.items.get(&name).and_then(|defs| defs.iter().find(|def| def.module == module).or_else(|| defs.iter().find(|def| within(&def.module))))
        else {
            for (_, signature) in index.functions.get(&name).into_iter().flatten().filter(|(candidate, _)| within(candidate)) {
                if let Some((params, result)) = signature_parts(signature) {
                    callables.push((path.clone(), params, result));
                }
            }
            continue;
        };
        for found in &index.impls {
            if found.trait_name.is_some() || !found.resolved.iter().any(|(m, n)| *m == def.module && *n == name) {
                continue;
            }
            for (method, params, result) in public_signatures(&found.body) {
                callables.push((format!("{path}::{method}"), params, result));
            }
        }
        let text = def.text.as_str();
        let Some(open) = text.find(['{', '(']) else { continue };
        let close = if text[open..].starts_with('{') { matching_brace(text, open) } else { matching_paren(text, open) };
        let body = &text[open + 1..close.unwrap_or(text.len())];
        let enumeration = def.kind == "enum";
        for part in split_fields(body) {
            let part = part.trim();
            if enumeration {
                // Every payload of a public enum is visible.
                if let Some(at) = part.find(['{', '(']) {
                    for field in split_fields(&part[at + 1..part.len().saturating_sub(1)]) {
                        let ty = field.split_once(':').map_or(field, |(_, ty)| ty);
                        data.push((format!("{path}::{}", part[..at].trim()), ty.trim().to_owned()));
                    }
                }
            } else if let Some(rest) = part.strip_prefix("pub") {
                let ty = rest.split_once(':').map_or(rest, |(_, ty)| ty);
                data.push((path.clone(), ty.trim().to_owned()));
            }
        }
    }
    (callables, data)
}

/// The top-level comma-separated parts of `body`.
fn split_fields(body: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (at, c) in body.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&body[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&body[start..]);
    parts.into_iter().filter(|part| !part.trim().is_empty()).collect()
}

/// Facade items that list recipes or look one up by type: a result, field
/// or payload that is a collection of recipes, a result that is a collection
/// of recipe identifiers outside the box-helper inventory, an accessor that
/// takes a type or a type's key and returns a recipe or its identifier, and
/// a map keyed by either holding them.
fn recipe_listings(tree: &Tree, index: &Index) -> Vec<String> {
    let (callables, data) = facade_surface(tree, index);
    let recipes = recipe_types(&callables);
    let mut found = Vec::new();
    for (path, params, result) in &callables {
        if recipes.iter().any(|word| collection_of(result, word)) {
            found.push(format!("{path} returns a collection of recipes: {result}"));
        }
        if collection_of(result, "RecipeId") && !ID_INVENTORIES.contains(&path.as_str()) {
            found.push(format!("{path} returns a collection of recipe identifiers: {result}"));
        }
        let typed = split_fields(params).iter().any(|param| {
            let ty = param.split_once(':').map_or("", |(_, ty)| ty);
            TYPE_INDEXES.iter().any(|word| names_word(ty, word))
        });
        if typed && (names_any(result, &recipes) || names_word(result, "RecipeId")) {
            found.push(format!("{path} looks a recipe up by type: ({params}) -> {result}"));
        }
        if type_keyed_recipe_map(result, &recipes) {
            found.push(format!("{path} returns a type-keyed recipe map: {result}"));
        }
    }
    for (path, ty) in &data {
        if recipes.iter().any(|word| collection_of(ty, word)) {
            found.push(format!("{path} holds a collection of recipes: {ty}"));
        }
        if type_keyed_recipe_map(ty, &recipes) {
            found.push(format!("{path} holds a type-keyed recipe map: {ty}"));
        }
    }
    found.sort();
    found.dedup();
    found
}

// ---------------------------------------------------------------------------
// Keys that select a recipe or a helper.
// ---------------------------------------------------------------------------

/// The results that make a callable a recipe or helper lookup, besides the
/// recipe types.
const LOOKUP_RESULTS: [&str; 2] = ["RecipeId", "HelperKey"];

/// The traits whose impl builds a value from outside its module.
const CONSTRUCTING_TRAITS: [&str; 5] = ["From", "TryFrom", "FromStr", "FromIterator", "Default"];

/// The front-end definition of the item `name` that `module` re-exports.
fn reexported_def<'i>(index: &'i Index, module: &str, name: &str) -> Option<&'i audit::Def> {
    let within = |candidate: &str| candidate == module || candidate.starts_with(&format!("{module}::"));
    index.items.get(name).and_then(|defs| defs.iter().find(|def| def.module == module).or_else(|| defs.iter().find(|def| within(&def.module))))
}

/// The re-exported items a recipe or helper lookup takes as a parameter:
/// (facade path, module, name). A lookup is a facade callable whose result
/// names a recipe, a recipe identifier or a helper key.
fn lookup_keys(tree: &Tree, index: &Index) -> Vec<(String, String, String)> {
    let (callables, _) = facade_surface(tree, index);
    let recipes = recipe_types(&callables);
    let reexports = facade_reexports(&tree.facade);
    let mut keys = BTreeSet::new();
    for (_, params, result) in &callables {
        if !names_any(result, &recipes) && !LOOKUP_RESULTS.iter().any(|word| names_word(result, word)) {
            continue;
        }
        // A receiver has no type written after a colon, so only the other
        // parameters are read.
        for param in split_fields(params) {
            let Some((_, ty)) = param.split_once(':') else { continue };
            for (path, (module, name)) in &reexports {
                if names_word(ty, name) && reexported_def(index, module, name).is_some() {
                    keys.insert((path.clone(), module.clone(), name.clone()));
                }
            }
        }
    }
    keys.into_iter().collect()
}

/// The public fields of a struct definition: names, or positions for a
/// tuple struct. A `pub(…)` field is not public to the backend.
fn public_fields(def: &audit::Def) -> Vec<String> {
    let text = def.text.as_str();
    let Some(open) = text.find(['{', '(', ';']) else { return Vec::new() };
    if text[open..].starts_with(';') {
        return Vec::new();
    }
    let tuple = text[open..].starts_with('(');
    let close = if tuple { matching_paren(text, open) } else { matching_brace(text, open) };
    let body = &text[open + 1..close.unwrap_or(text.len())];
    let mut out = Vec::new();
    for (at, part) in split_fields(body).into_iter().enumerate() {
        let Some(rest) = part.trim().strip_prefix("pub") else { continue };
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        out.push(if tuple { at.to_string() } else { rest.split_once(':').map_or(rest, |(name, _)| name).trim().to_owned() });
    }
    out
}

/// Whether the definition of `name` in `module` derives `wanted`.
fn derives(tree: &Tree, module: &str, name: &str, wanted: &str) -> bool {
    let Some((_, source)) =
        tree.front.iter().filter(|(file, _)| module == file || module.starts_with(&format!("{file}::"))).max_by_key(|(file, _)| file.len())
    else {
        return false;
    };
    let code = strip(source);
    ["struct", "enum"].iter().any(|keyword| {
        let needle = format!("{keyword} {name}");
        code.match_indices(&needle).any(|(at, _)| {
            if code[..at].chars().next_back().is_some_and(ident_char) || code[at + needle.len()..].chars().next().is_some_and(ident_char) {
                return false;
            }
            let before = code[..at].trim_end();
            let before = before.strip_suffix("pub").unwrap_or(before).trim_end();
            before.lines().rev().map(str::trim).take_while(|line| line.starts_with("#[")).any(|line| line.starts_with("#[derive") && names_word(line, wanted))
        })
    })
}

/// Lookup keys the backend could build itself: a public field outside the
/// allowed ones, an enum's variants, an inherent `pub fn` without a receiver
/// that returns the key, a constructing trait impl, or a derived `Default`.
fn constructible_keys(tree: &Tree, index: &Index) -> Vec<String> {
    let mut found = Vec::new();
    for (path, module, name) in lookup_keys(tree, index) {
        let Some(def) = reexported_def(index, &module, &name) else { continue };
        if def.kind == "enum" {
            found.push(format!("{path} is an enum, so its variants build a lookup key"));
        }
        for field in public_fields(def) {
            found.push(format!("{path}::{field} is a public field of a lookup key"));
        }
        if derives(tree, &def.module, &name, "Default") {
            found.push(format!("{path} derives Default, which builds a lookup key"));
        }
        for found_impl in &index.impls {
            if !found_impl.resolved.iter().any(|(m, n)| *m == def.module && *n == name) {
                continue;
            }
            match &found_impl.trait_name {
                Some(name_of_trait) => {
                    let base = name_of_trait.split('<').next().unwrap_or("").rsplit("::").next().unwrap_or("").trim();
                    if CONSTRUCTING_TRAITS.contains(&base) {
                        found.push(format!("{path} implements {name_of_trait}, which builds a lookup key"));
                    }
                }
                None => {
                    for (method, params, result) in signatures(&found_impl.body, false) {
                        let first = split_fields(&params).first().map(|param| param.split(':').next().unwrap_or("").to_owned()).unwrap_or_default();
                        if !names_word(&first, "self") && (names_word(&result, "Self") || names_word(&result, &name)) {
                            found.push(format!("{path}::{method} is a public constructor of a lookup key"));
                        }
                    }
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

// ---------------------------------------------------------------------------
// Who in the backend reads a helper's key or a recipe's type.
// ---------------------------------------------------------------------------

/// The backend functions, by file and name, that may read a helper's key
/// (`HelperRef::key()`), a recipe's type (`RecipeView::ty()`) or the type a
/// recipe kind carries. With forced helpers the helper inventory names every
/// droppable aggregate, so comparing keys or recipe types with a type would
/// rebuild the drop answer; only the code that spells helpers and recipes
/// into C reads them. `recipe_type` hands a recipe's type to the helper
/// emission, and `releases_type` lets emission pick, among the releases
/// planned at one site, the one whose recipe releases a given type.
const KEY_AND_TYPE_READERS: [(&str, &str); 6] = [
    ("codegen/drop.rs", "box_helper"),
    ("codegen/drop.rs", "emit_growable_array_release"),
    ("codegen/drop.rs", "helper_call"),
    ("codegen/drop.rs", "planned_drop_helpers"),
    ("codegen/drop.rs", "recipe_type"),
    ("codegen/drop.rs", "releases_type"),
];

/// The backend functions, by file and name, that may receive such a read
/// from a reader that hands it on as anything but spelled C text, directly
/// or through another such function: the helper emission, the symbol
/// collection that keeps helper names unique, and the emitters that pick a
/// planned release by the type it releases.
const KEY_AND_TYPE_RECEIVERS: [(&str, &str); 19] = [
    ("codegen.rs", "collect_generated_symbols"),
    ("codegen/drop.rs", "conditional_save_recipe"),
    ("codegen/drop.rs", "emit_planned_place_release"),
    ("codegen/drop.rs", "emit_planned_release"),
    ("codegen/drop.rs", "emit_typed_release"),
    ("codegen/drop.rs", "planned_array_release_recipe"),
    ("codegen/drop.rs", "planned_release_recipe"),
    ("codegen/drop.rs", "planned_save_recipe"),
    ("codegen/function.rs", "emit_assign"),
    ("codegen/function.rs", "emit_call"),
    ("codegen/function.rs", "emit_conditional_move_assign_for"),
    ("codegen/function.rs", "emit_fixed_array_assign_to"),
    ("codegen/function.rs", "emit_fixed_array_conditional_assign"),
    ("codegen/function.rs", "emit_raw_alias_move"),
    ("codegen/function.rs", "emit_statement_at"),
    ("codegen/guards.rs", "guard_expressions"),
    ("codegen/program.rs", "emit_box_helpers"),
    ("codegen/program.rs", "generated_helper_symbols"),
    ("codegen/test_support.rs", "planned_drop_helpers"),
];

/// One backend function: its file, its name, its result as written (empty
/// for none) and its stripped body.
struct BackendFn {
    file: String,
    name: String,
    result: String,
    body: String,
}

/// Every function with a body in the backend's non-test code, nested ones
/// included.
fn backend_fns(tree: &Tree) -> Vec<BackendFn> {
    let mut out = Vec::new();
    for (file, source) in &tree.backend {
        let code = without_test_items(&strip(source));
        let mut from = 0;
        while let Some(at) = code[from..].find("fn") {
            let start = from + at;
            from = start + 2;
            if code[..start].chars().next_back().is_some_and(ident_char) || !code[start + 2..].starts_with(char::is_whitespace) {
                continue;
            }
            let rest = code[start + 2..].trim_start();
            let name: String = rest.chars().take_while(|&c| ident_char(c)).collect();
            if name.is_empty() {
                continue;
            }
            let name_end = code.len() - rest.len() + name.len();
            let Some(paren) = code[name_end..].find('(').map(|at| name_end + at) else { continue };
            let Some(close) = matching_paren(&code, paren) else { continue };
            let tail = &code[close + 1..];
            let (brace, semi) = (tail.find('{'), tail.find(';'));
            let Some(brace) = brace.filter(|&brace| semi.is_none_or(|semi| brace < semi)) else { continue };
            let header = &tail[..brace];
            let header = header.find(" where ").map_or(header, |at| &header[..at]);
            let result = header.trim().strip_prefix("->").map(|ret| ret.trim().to_owned()).unwrap_or_default();
            let open = close + 1 + brace;
            if let Some(end) = matching_brace(&code, open) {
                out.push(BackendFn { file: file.clone(), name, result, body: code[open + 1..end].to_owned() });
                from = open + 1;
            }
        }
    }
    out
}

/// The reads of a helper's key, a recipe's type or a recipe kind's type in
/// `body`. A `.key()` on a binding named `body` is the concrete body's
/// instance key, not a helper's.
fn key_and_type_reads(body: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in body.match_indices(".key()") {
        let receiver: String = body[..at].chars().rev().take_while(|&c| ident_char(c)).collect::<Vec<_>>().into_iter().rev().collect();
        if receiver != "body" {
            found.push(format!("{receiver}.key()"));
        }
    }
    if body.contains(".ty()") {
        found.push(".ty()".to_owned());
    }
    for (at, _) in body.match_indices("RecipeKind::") {
        let rest = &body[at..];
        let Some(open) = rest.find(['{', '(', ',', ';', '=']).filter(|&open| rest[open..].starts_with('{')) else { continue };
        let close = rest[open..].find('}').map_or(rest.len(), |len| open + len);
        if names_word(&rest[open..close], "ty") {
            found.push(format!("{} {{ ty }}", rest[..open].trim()));
        }
    }
    found
}

/// Whether `body` calls the function `name`.
fn calls_fn(body: &str, name: &str) -> bool {
    body.match_indices(name).any(|(at, _)| {
        let before = body[..at].trim_end();
        !body[..at].chars().next_back().is_some_and(ident_char)
            && !before.ends_with("fn")
            && body[at + name.len()..].trim_start().starts_with('(')
    })
}

/// The result types that are spelled C: text, an identifier or an expression of
/// the emitter's C tree.
const SPELLED: [&str; 3] = ["String", "CIdent", "CExpr"];

/// Whether a result type is spelled C (or nothing), which hands on no key or
/// type to compare. Only the exact names count: an alias can stand for
/// anything.
fn spelled_result(result: &str) -> bool {
    let text: String = result.chars().filter(|c| !c.is_whitespace()).collect();
    let plain = text.strip_prefix("Option<").and_then(|rest| rest.strip_suffix('>')).unwrap_or(&text);
    text.is_empty() || SPELLED.contains(&plain)
}

/// Backend files outside the C tree that define or import something else under
/// a name of [`SPELLED`].
fn borrowed_tree_names(tree: &Tree) -> Vec<String> {
    let mut found = Vec::new();
    for (file, source) in tree.backend.iter().filter(|(file, _)| !file.starts_with("codegen/ctree/")) {
        let code = without_test_items(&strip(source));
        for name in SPELLED {
            for keyword in ["type", "struct", "enum", "union", "trait", "as"] {
                let taken = format!("{keyword} {name}");
                if code.match_indices(&taken).any(|(at, _)| !code[at + taken.len()..].starts_with(ident_char) && !code[..at].ends_with(ident_char)) {
                    found.push(format!("{file}: {taken}"));
                }
            }
        }
    }
    found
}

/// The backend functions that read a helper's key or a recipe's type, and
/// those that receive such a read from a function that hands it on, each
/// with what it reads or calls: ((file, name), detail).
fn key_and_type_users(tree: &Tree) -> (Vec<((String, String), String)>, Vec<((String, String), String)>) {
    let fns = backend_fns(tree);
    let mut readers = Vec::new();
    let mut exposers: BTreeSet<String> = BTreeSet::new();
    for function in &fns {
        let reads = key_and_type_reads(&function.body);
        if !reads.is_empty() {
            readers.push(((function.file.clone(), function.name.clone()), reads.join(", ")));
            if !spelled_result(&function.result) {
                exposers.insert(function.name.clone());
            }
        }
    }
    let reading: BTreeSet<(String, String)> = readers.iter().map(|(at, _)| at.clone()).collect();
    let mut receivers: BTreeMap<(String, String), String> = BTreeMap::new();
    loop {
        let mut grown = false;
        for function in &fns {
            let at = (function.file.clone(), function.name.clone());
            if reading.contains(&at) || receivers.contains_key(&at) {
                continue;
            }
            let called: Vec<&String> = exposers.iter().filter(|name| **name != function.name && calls_fn(&function.body, name)).collect();
            if let Some(first) = called.first() {
                receivers.insert(at, format!("calls {first}"));
                if !spelled_result(&function.result) {
                    exposers.insert(function.name.clone());
                }
                grown = true;
            }
        }
        if !grown {
            break;
        }
    }
    (readers, receivers.into_iter().collect())
}

/// Backend functions outside the pinned sets that read a helper's key or a
/// recipe's type, or receive such a read.
fn unpinned_key_and_type_users(tree: &Tree) -> Vec<String> {
    let (readers, receivers) = key_and_type_users(tree);
    let pinned = |set: &[(&str, &str)], (file, name): &(String, String)| set.iter().any(|(f, n)| f == file && n == name);
    let mut found = Vec::new();
    for (at, detail) in &readers {
        if !pinned(&KEY_AND_TYPE_READERS, at) {
            found.push(format!("{}::{} reads {detail} outside the helper and recipe spelling", at.0, at.1));
        }
    }
    for (at, detail) in &receivers {
        if !pinned(&KEY_AND_TYPE_RECEIVERS, at) {
            found.push(format!("{}::{} {detail}, which hands on a helper's key or a recipe's type", at.0, at.1));
        }
    }
    found
}

/// The authority check: every way the facade offers to decide a drop.
fn authority_violations(tree: &Tree) -> Vec<String> {
    let index = index(&tree.front);
    let mut found: Vec<String> = drop_tagged(tree).into_iter().map(|line| format!("drop-tagged: {line}")).collect();
    found.extend(named_predicates(tree, &index).into_iter().map(|line| format!("predicate: {line}")));
    found.extend(forwarders(tree, &index).into_iter().map(|line| format!("forwarder: {line}")));
    found.extend(recipe_listings(tree, &index).into_iter().map(|line| format!("recipes: {line}")));
    found.extend(constructible_keys(tree, &index).into_iter().map(|line| format!("keys: {line}")));
    found.extend(unpinned_key_and_type_users(tree).into_iter().map(|line| format!("reads: {line}")));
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

/// The tree with `method` added to a second `impl` block of the front
/// end's `PlanView`, which the facade re-exports, and recorded as an `ir`
/// member named `name`.
fn with_plan_view_method(tree: &Tree, method: &str, name: &str) -> Tree {
    let mut mutated = tree.clone();
    let index = index(&tree.front);
    let (module, item) = facade_reexports(&tree.facade).get("backend::ir::PlanView").cloned().expect("the facade re-exports PlanView");
    let within = |candidate: &str| candidate == module || candidate.starts_with(&format!("{module}::"));
    let home =
        index.items.get(&item).and_then(|defs| defs.iter().find(|def| within(&def.module))).map(|def| def.module.clone()).expect("PlanView is defined");
    let source = mutated.front.iter_mut().find(|(module, _)| *module == home).map(|(_, source)| source).expect("PlanView's module");
    source.push_str(&format!("\nimpl<'a> {item}<'a> {{\n{method}}}\n"));
    mutated.record = with_entry(&tree.record, "member", IR, &format!("backend::ir::PlanView::{name}"));
    mutated
}

/// Requires `mutated` to keep the structural check and the shrink check
/// where `tree` had them while the recipe check rejects `name` with a
/// finding containing `what`.
fn assert_listing_caught(tag: &str, tree: &Tree, mutated: &Tree, name: &str, what: &str) {
    assert_ne!(mutated.record, tree.record, "{tag}: the record changed");
    let after = structural_errors(mutated);
    assert!(structural_errors(tree).is_empty(), "{tag}: the real facade matches its record");
    assert!(after.is_empty(), "{tag}: the injected accessor passes the structural check:\n{}", after.join("\n"));
    let baseline = read(&compiler_dir().join("tests/fixtures/drop_boundary/non_ir_baseline.txt"));
    assert_eq!(growth(mutated, &baseline), growth(tree, &baseline), "{tag}: the injection adds no non-IR entry");
    let real = authority_violations(tree);
    assert!(!real.iter().any(|line| line.contains(name)), "{tag}: the real tree has no {name}");
    let caught: Vec<String> = authority_violations(mutated).into_iter().filter(|line| !real.contains(line)).collect();
    assert!(
        caught.iter().any(|line| line.starts_with("recipes:") && line.contains(name) && line.contains(what)),
        "{tag}: the authority check rejects {name}; new findings: {caught:?}"
    );
}

/// `record` without the entry `kind tag name`, its count line lowered to
/// match; unchanged when the entry is absent.
fn without_entry(record: &str, kind: &str, tag: &str, name: &str) -> String {
    let entry = format!("{kind} {tag} {name}");
    if !record.lines().any(|line| line == entry) {
        return record.to_owned();
    }
    let prefix = format!("# count {kind} {tag} ");
    let lines: Vec<String> = record
        .lines()
        .filter(|line| *line != entry)
        .filter_map(|line| match line.strip_prefix(&prefix).and_then(|n| n.trim().parse::<usize>().ok()) {
            Some(1) => None,
            Some(n) => Some(format!("{prefix}{}", n - 1)),
            None => Some(line.to_owned()),
        })
        .collect();
    lines.join("\n") + "\n"
}

/// The tree whose plan view looks a recipe up by the front end's
/// `HelperKey`, with every named field of the key made public (`open`) or
/// private. Where the facade no longer re-exports the key or offers no
/// lookup that takes it, both are added; the record gets the matching
/// entries and counts. Returns the tree and the key's field names.
fn with_helper_key_lookup(tree: &Tree, open: bool) -> (Tree, Vec<String>) {
    let key_path = "backend::ir::HelperKey";
    let mut mutated = tree.clone();
    if !facade_reexports(&mutated.facade).contains_key(key_path) {
        let facade = &mut mutated.facade[0];
        assert!(facade.contains("pub mod ir {"), "the facade has an ir module");
        *facade = facade.replacen("pub mod ir {", "pub mod ir {\n    pub use crate::ir::actions::HelperKey;", 1);
        mutated.record = with_entry(&mutated.record, "raw", IR, key_path);
    }
    if !lookup_keys(&mutated, &index(&mutated.front)).iter().any(|(path, _, _)| path == key_path) {
        mutated = with_plan_view_method(
            &mutated,
            "    /// The recipe of a helper.\n    pub fn helper_recipe(&self, key: &crate::ir::actions::HelperKey) -> Option<RecipeId> {\n        None\n    }\n",
            "helper_recipe",
        );
    }
    let index = index(&mutated.front);
    let (module, item) = facade_reexports(&mutated.facade).get(key_path).cloned().expect("the facade re-exports HelperKey");
    let home = reexported_def(&index, &module, &item).map(|def| def.module.clone()).expect("HelperKey is defined");
    let source = mutated.front.iter_mut().find(|(module, _)| *module == home).map(|(_, source)| source).expect("HelperKey's module");
    let header = format!("struct {item} {{");
    let mut fields = Vec::new();
    let mut inside = false;
    let mut lines = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim_start();
        if trimmed.trim_start_matches("pub ").starts_with(&header) {
            inside = true;
        } else if inside && trimmed.starts_with('}') {
            inside = false;
        } else if inside && !trimmed.starts_with("//") && !trimmed.starts_with("#[") && trimmed.contains(':') {
            let indent = &line[..line.len() - trimmed.len()];
            let bare = if trimmed.starts_with("pub(") {
                trimmed[trimmed.find(')').map_or(0, |at| at + 1)..].trim_start()
            } else {
                trimmed.strip_prefix("pub ").unwrap_or(trimmed)
            };
            fields.push(bare.split(':').next().unwrap_or("").trim().to_owned());
            lines.push(if open { format!("{indent}pub {bare}") } else { format!("{indent}{bare}") });
            continue;
        }
        lines.push(line.to_owned());
    }
    assert!(!fields.is_empty(), "HelperKey has named fields to change");
    *source = lines.join("\n") + "\n";
    for field in &fields {
        let name = format!("{key_path}::{field}");
        let present = mutated.record.lines().any(|line| line == format!("member {IR} {name}"));
        if open && !present {
            mutated.record = with_entry(&mutated.record, "member", IR, &name);
        } else if !open {
            mutated.record = without_entry(&mutated.record, "member", IR, &name);
        }
    }
    (mutated, fields)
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

/// No facade item lists the recipes or looks one up by type: the plan view
/// gives one recipe by identifier, the helper inventory with each helper's
/// recipe, and the box-helper inventory, and nothing that a type or a
/// type's key selects.
#[test]
fn no_facade_item_lists_recipes_or_looks_one_up_by_type() {
    let tree = real_tree();
    let index = index(&tree.front);
    let found = recipe_listings(&tree, &index);
    assert!(found.is_empty(), "recipe listings and type-indexed lookups in the facade:\n{}", found.join("\n"));
    let (callables, data) = facade_surface(&tree, &index);
    for accessor in ["recipe", "helpers", "box_helpers"] {
        let path = format!("backend::ir::PlanView::{accessor}");
        assert!(callables.iter().any(|(found, _, _)| *found == path), "the scan reads {path}");
    }
    // The box-helper inventory is a collection of identifiers, so its
    // exception is what lets it through, and the scan reaches the recipe
    // structures' own fields.
    assert!(
        callables.iter().any(|(path, _, result)| ID_INVENTORIES.contains(&path.as_str()) && collection_of(result, "RecipeId")),
        "the box-helper inventory returns recipe identifiers"
    );
    assert!(data.iter().any(|(path, ty)| path.starts_with("backend::ir::RecipeKind") && names_word(ty, "RecipeId")), "the scan reads recipe payloads");
}

/// Only the pinned backend functions read a helper's key or a recipe's
/// type, or receive such a read; the scan finds the spelling of helper
/// calls, of box helpers and of the helper inventory among them.
#[test]
fn only_the_helper_and_recipe_spelling_reads_keys_and_recipe_types() {
    let tree = real_tree();
    let found = unpinned_key_and_type_users(&tree);
    assert!(found.is_empty(), "backend functions that read a helper's key or a recipe's type outside the pinned set:\n{}", found.join("\n"));
    let (readers, receivers) = key_and_type_users(&tree);
    for name in ["helper_call", "box_helper", "planned_drop_helpers"] {
        assert!(readers.iter().any(|((_, found), _)| found == name), "the scan finds {name} reading keys or types: {readers:?}");
    }
    assert!(receivers.iter().any(|((_, found), _)| found == "emit_box_helpers"), "the scan follows a read into the helper emission: {receivers:?}");
    assert_eq!(borrowed_tree_names(&tree), Vec::<String>::new(), "only the C tree defines the names of its nodes");
}

/// A function that reads a key and returns spelled C hands nothing on; one
/// with any other result does, also when an alias gives the result an innocent
/// name or a node's name.
#[test]
fn only_spelled_c_keeps_a_key_from_being_handed_on() {
    let receivers = |result: &str, items: &str| {
        let source = format!(
            "{items}\nfn symbol(helper: HelperRef<'_>) -> {result} {{ spell(helper.key()) }}\nfn emit(helper: HelperRef<'_>) {{ let used = symbol(helper); }}\n"
        );
        let tree = Tree { facade: Vec::new(), record: String::new(), front: Vec::new(), backend: vec![("codegen/probe.rs".to_owned(), source)] };
        let (readers, receivers) = key_and_type_users(&tree);
        assert_eq!(readers.len(), 1, "{result}: the read is found");
        (receivers.into_iter().map(|((_, name), _)| name).collect::<Vec<_>>(), borrowed_tree_names(&tree))
    };
    for spelled in ["String", "Option<String>", "CIdent", "Option<CIdent>", "CExpr", "Option<CExpr>"] {
        assert_eq!(receivers(spelled, "").0, Vec::<String>::new(), "{spelled} is spelled C");
    }
    for handed_on in ["bool", "Option<bool>", "&str", "Answer", "Vec<CExpr>", "(CExpr, bool)", "Option<Option<CExpr>>", "CExprs"] {
        assert_eq!(receivers(handed_on, "type Answer = bool;").0, ["emit"], "{handed_on} hands the key on");
    }
    assert_eq!(receivers("CExpr", "type CExpr = bool;").1, ["codegen/probe.rs: type CExpr"]);
    assert_eq!(receivers("CIdent", "use other::Answer as CIdent;").1, ["codegen/probe.rs: as CIdent"]);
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

/// A plan-view accessor returning every recipe, recorded as an `ir` member
/// with its count, passes the structural record check and adds no non-IR
/// entry, but the authority check rejects it as a recipe listing.
#[test]
fn a_recipe_listing_on_the_plan_view_passes_the_structural_check_but_not_the_authority_check() {
    let tree = real_tree();
    let (callables, _) = facade_surface(&tree, &index(&tree.front));
    let one = callables.iter().find(|(path, _, _)| path == RECIPE_ACCESSOR).map(|(_, _, result)| result.clone()).expect("the plan view gives one recipe");
    let mutated = with_plan_view_method(
        &tree,
        &format!("    /// Every recipe.\n    pub fn recipes(&self) -> Vec<{one}> {{\n        self.0.recipes()\n    }}\n"),
        "recipes",
    );
    assert_listing_caught("recipe listing", &tree, &mutated, "PlanView::recipes", "collection of recipes");
}

/// A plan-view accessor that finds a type's recipe, under a name that says
/// nothing about drops, recorded as an `ir` member with its count, passes
/// the structural record check but the authority check rejects it as a
/// type-indexed lookup.
#[test]
fn a_type_indexed_recipe_lookup_passes_the_structural_check_but_not_the_authority_check() {
    let tree = real_tree();
    let mutated = with_plan_view_method(
        &tree,
        "    /// The layout of `ty`.\n    pub fn layout(&self, ty: &crate::types::Ty) -> Option<RecipeId> {\n        self.0.layout(ty)\n    }\n",
        "layout",
    );
    assert_listing_caught("type-indexed lookup", &tree, &mutated, "PlanView::layout", "looks a recipe up by type");
}

/// The backend cannot build a key that selects a recipe or a helper: the
/// types the facade's lookups take, the recipe identifier among them, have
/// no public field and no public constructor. Identifiers are dense indices
/// into the recipes, so one the backend could build would let it read every
/// recipe up to the largest identifier it has seen and compare their types.
#[test]
fn no_lookup_key_can_be_built_by_the_backend() {
    let tree = real_tree();
    let index = index(&tree.front);
    let found = constructible_keys(&tree, &index);
    assert!(found.is_empty(), "lookup keys the backend can build:\n{}", found.join("\n"));
    let keys: Vec<String> = lookup_keys(&tree, &index).into_iter().map(|(path, _, _)| path).collect();
    assert!(keys.iter().any(|path| path == "backend::ir::RecipeId"), "the scan reads the recipe identifier as a lookup key: {keys:?}");
    let recipe_id = facade_reexports(&tree.facade).get("backend::ir::RecipeId").cloned().expect("the facade re-exports RecipeId");
    let def = reexported_def(&index, &recipe_id.0, &recipe_id.1).expect("RecipeId is defined");
    assert_eq!(public_fields(def), Vec::<String>::new(), "the recipe identifier has no public field");
}

/// A helper key with public fields that a plan-view lookup takes, recorded
/// as `ir` members with their count, passes the structural record check and
/// adds no non-IR entry, but the authority check rejects each field; with
/// the same fields private the check has nothing to say about them.
#[test]
fn a_public_helper_key_field_passes_the_structural_check_but_not_the_authority_check() {
    let tree = real_tree();
    let baseline = read(&compiler_dir().join("tests/fixtures/drop_boundary/non_ir_baseline.txt"));
    let (closed, fields) = with_helper_key_lookup(&tree, false);
    let (opened, _) = with_helper_key_lookup(&tree, true);
    for (tag, mutated) in [("private fields", &closed), ("public fields", &opened)] {
        let errors = structural_errors(mutated);
        assert!(errors.is_empty(), "{tag}: the changed key passes the structural check:\n{}", errors.join("\n"));
        assert_eq!(growth(mutated, &baseline), growth(&tree, &baseline), "{tag}: the change adds no non-IR entry");
    }
    let field_finding = |line: &str, field: &str| line.starts_with("keys:") && line.contains(&format!("backend::ir::HelperKey::{field} is a public field"));
    let quiet = authority_violations(&closed);
    let caught = authority_violations(&opened);
    for field in &fields {
        assert!(!quiet.iter().any(|line| field_finding(line, field)), "private fields: {field} is not reported: {quiet:?}");
        assert!(caught.iter().any(|line| field_finding(line, field)), "public fields: the authority check rejects {field}: {caught:?}");
    }
}

/// The tree with one more backend file.
fn with_backend_file(tree: &Tree, file: &str, source: &str) -> Tree {
    let mut mutated = tree.clone();
    mutated.backend.push((file.to_owned(), source.to_owned()));
    mutated
}

/// Requires the backend file `source`, added as `file`, to be rejected by
/// the authority check naming `name` and `what`, with nothing else new.
fn assert_read_caught(tag: &str, file: &str, source: &str, name: &str, what: &str) {
    let tree = real_tree();
    let real = authority_violations(&tree);
    let caught: Vec<String> = authority_violations(&with_backend_file(&tree, file, source)).into_iter().filter(|line| !real.contains(line)).collect();
    assert!(
        caught.iter().any(|line| line.starts_with("reads:") && line.contains(&format!("{file}::{name}")) && line.contains(what)),
        "{tag}: the authority check rejects {name}; new findings: {caught:?}"
    );
}

/// A backend function in another file that compares the helper keys with a
/// type's key, the scan that would answer "does this type drop" with forced
/// helpers, is rejected.
#[test]
fn a_backend_function_comparing_helper_keys_with_a_type_key_is_rejected() {
    let source = "use clc_front::backend::ir::PlanView;
use clc_front::backend::types::{type_key, Ty};

/// Whether `ty` is released through a helper.
pub(super) fn owns_value(plan: PlanView<'_>, ty: &Ty) -> bool {
    plan.helpers().iter().any(|helper| helper.key() == type_key(ty))
}
";
    assert_read_caught("key scan", "codegen/probe.rs", source, "owns_value", "helper.key()");
}

/// A backend function that walks the box-helper inventory and compares each
/// recipe's type with a type is rejected.
#[test]
fn a_backend_function_walking_box_recipes_by_type_is_rejected() {
    let source = "use clc_front::backend::ir::PlanView;
use clc_front::backend::types::Ty;

/// Whether a box of `ty` has a helper.
pub(super) fn boxed_owner(plan: PlanView<'_>, ty: &Ty) -> bool {
    plan.box_helpers().iter().any(|id| plan.recipe(*id).ty() == ty)
}
";
    assert_read_caught("box walk", "codegen/scan.rs", source, "boxed_owner", ".ty()");
}

/// A backend function that launders the question through a pinned reader
/// that hands on its answer is rejected as an unpinned receiver.
#[test]
fn a_backend_function_asking_through_a_pinned_reader_is_rejected() {
    let source = "use clc_front::backend::ir::RecipeId;
use clc_front::backend::types::Ty;

impl<'a> super::Emitter<'a> {
    /// Whether `recipe` releases a value of `ty`.
    pub(super) fn same_kind(&self, recipe: RecipeId, ty: &Ty) -> bool {
        self.releases_type(recipe, ty)
    }
}
";
    assert_read_caught("laundered", "codegen/relay.rs", source, "same_kind", "calls releases_type");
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

/// A small tree whose facade looks a recipe up by the key `Key`, defined in
/// the front end as `key`.
fn small_key_tree(key: &str) -> Tree {
    let facade = "pub struct Plans<'a>(&'a crate::keys::Store);
impl<'a> Plans<'a> {
    pub fn find(&self, key: &ir::Key) -> Option<&'a ir::Recipe> {
        self.0.find(key)
    }
}
pub mod ir {
    pub use crate::keys::Key;
    pub use crate::keys::Recipe;
}
";
    let front = format!("pub struct Recipe;\npub struct Store;\n{key}\n");
    Tree { facade: vec![facade.to_owned()], record: String::new(), front: vec![("keys".to_owned(), front)], backend: Vec::new() }
}

/// Every way to build a lookup key is rejected: a public field, an inherent
/// public constructor, a constructing trait impl, a derived `Default`, and
/// enum variants. A key with private fields, a crate-only constructor and
/// read accessors passes.
#[test]
fn every_way_to_build_a_lookup_key_is_rejected() {
    let cases = [
        ("public field", "pub struct Key { pub n: u32 }", Some("backend::ir::Key::n is a public field")),
        ("tuple field", "pub struct Key(pub u32);", Some("backend::ir::Key::0 is a public field")),
        ("constructor", "pub struct Key { n: u32 }\nimpl Key { pub fn new(n: u32) -> Self { Key { n } } }", Some("Key::new is a public constructor")),
        ("named result", "pub struct Key { n: u32 }\nimpl Key { pub fn of(n: u32) -> Key { Key { n } } }", Some("Key::of is a public constructor")),
        ("trait", "pub struct Key { n: u32 }\nimpl From<u32> for Key { fn from(n: u32) -> Self { Key { n } } }", Some("implements From")),
        ("derived", "#[derive(Clone, Default)]\npub struct Key { n: u32 }", Some("derives Default")),
        ("enum", "pub enum Key { A, B }", Some("is an enum")),
        (
            "opaque",
            "#[derive(Clone, Debug)]\npub struct Key { n: u32, pub(crate) m: u32 }\nimpl Key {\n    pub(crate) fn new(n: u32) -> Self { Key { n, m: 0 } }\n    pub fn n(&self) -> u32 { self.n }\n}",
            None,
        ),
    ];
    for (tag, key, expected) in cases {
        let tree = small_key_tree(key);
        let index = index(&tree.front);
        let keys: Vec<String> = lookup_keys(&tree, &index).into_iter().map(|(path, _, _)| path).collect();
        assert_eq!(keys, vec!["backend::ir::Key".to_owned()], "{tag}: the lookup's key is read");
        let found = constructible_keys(&tree, &index);
        match expected {
            Some(what) => assert!(found.iter().any(|line| line.contains(what)), "{tag}: rejected with {what}: {found:?}"),
            None => assert_eq!(found, Vec::<String>::new(), "{tag}: an opaque key passes"),
        }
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
