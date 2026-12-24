//! Specification tests for the single drop authority at the backend
//! boundary.
//!
//! The drop decisions live in the IR: the C backend translates the releases a
//! plan names and does not decide which values to release. It reads one crate,
//! `clc-ir`, so that crate must not offer any way to ask the question again:
//!
//! - it defines none of the drop-deciding predicates (`duplicable`,
//!   `emits_drop`, `maybe_owns`, `needs_release` and their like) and calls
//!   neither them nor a front-end function that forwards one. It has no type
//!   table to ask, and it depends on no crate that has;
//! - everything it offers is on a record, `fixtures/drop_boundary/offered.txt`:
//!   each public function, constant, type, field, trait impl and re-export, as
//!   it is written. A new one of any shape fails until a person puts it there,
//!   so no replacement predicate arrives under a new name;
//! - it lists no recipes and finds none by type, so the backend cannot
//!   recompute a drop answer by searching them: no result, public field or
//!   payload is a collection of recipes, no accessor returns a collection of
//!   recipe identifiers but the box-helper inventory the backend must emit, and
//!   no accessor takes a type or a type's key and returns a recipe or its
//!   identifier, under any name;
//! - what does list recipes, find one by a helper's key, or change a plan is a
//!   type or a method the backend may not name, and nothing hands such a type
//!   on;
//! - the backend cannot build a key that selects a recipe: a type that a recipe
//!   lookup takes has no public field and no public constructor outside
//!   `build`, which the backend may not name either;
//! - only the backend code that spells helpers and recipes into C reads a
//!   helper's key or a recipe's type, and only a pinned set of emitters receives
//!   what it hands on: the helper inventory must exist, but with forced helpers
//!   it names every droppable aggregate, so a new comparison of keys or recipe
//!   types with a type would rebuild the drop answer.
//!
//! "Offers" means public and outside the module `build`; a method written in
//! `build` for a type defined elsewhere counts as well. The boundary suite
//! rejects a backend that names `build`, a refused type or a refused method.
//!
//! The record is the lock; the other rules say what must not be put on it.
//!
//! The authority check is a function over a set of sources, so the same check
//! runs on the real tree and on in-memory copies with one change each, which it
//! must reject.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "backend_boundary/audit.rs"]
mod audit;
#[path = "backend_boundary/refused.rs"]
mod refused;
#[path = "backend_boundary/surface.rs"]
mod surface;

use audit::{index, matching_brace, rust_files, squeeze_paths, strip, without_test_items, Index};
use refused::{REFUSED_METHODS, REFUSED_TYPES};
use surface::surface;

/// The drop-deciding predicates of the front end, with one name it no longer
/// has.
const PREDICATES: [&str; 6] = ["duplicable", "emits_drop", "maybe_owns", "needs_drop", "needs_release", "owns_drop"];

/// The repository root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// One set of sources: the IR crate (by module path, without test-only
/// modules), the front end's functions, each with the function it is only one
/// call of, and the backend (by file).
#[derive(Clone, Default)]
struct Tree {
    ir: Vec<(String, String)>,
    front: Vec<(String, Option<String>)>,
    backend: Vec<(String, String)>,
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

/// The sources of the member in `dir`, by module path.
fn member(dir: &str) -> Vec<(String, String)> {
    let src = root().join(dir).join("src");
    let files: Vec<(String, String)> = rust_files(&src)
        .into_iter()
        .map(|path| {
            let source = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
            (module_path(path.strip_prefix(&src).expect("under src")), source)
        })
        .collect();
    let test_only = test_only_modules(&files);
    files
        .into_iter()
        .filter(|(module, _)| !test_only.iter().any(|path| module == path || module.starts_with(&format!("{path}::"))))
        .collect()
}

/// The real tree.
fn real_tree() -> Tree {
    let src = root().join("compiler/cbackend/src");
    let backend = rust_files(&src)
        .into_iter()
        .map(|path| (path.strip_prefix(&src).unwrap_or(&path).display().to_string(), std::fs::read_to_string(&path).expect("a backend source")))
        .collect();
    Tree { ir: member("compiler/ir"), front: forwarders(&code_of(&member("compiler/front"))), backend }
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

/// The stripped, test-free code of each module.
fn code_of(files: &[(String, String)]) -> Vec<(String, String)> {
    files.iter().map(|(module, source)| (module.clone(), without_test_items(&strip(source)))).collect()
}

/// Whether `module` is `build` or below it, which the backend may not name.
fn makes_plans(module: &str) -> bool {
    module.split("::").next() == Some("build")
}

/// Every function in `code` with the function its body only calls, if any.
fn forwarders(code: &[(String, String)]) -> Vec<(String, Option<String>)> {
    code.iter().flat_map(|(_, code)| fn_defs(code)).map(|(name, body)| (name, forwarded_call(&body))).collect()
}

/// The drop-deciding names: the predicates and every function of `defs` that
/// forwards one of them, transitively.
fn deciding_names(defs: &[(String, Option<String>)]) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = PREDICATES.iter().map(|name| (*name).to_owned()).collect();
    loop {
        let before = names.len();
        for (name, called) in defs {
            if !names.contains(name) && called.as_ref().is_some_and(|called| names.contains(called)) {
                names.insert(name.clone());
            }
        }
        if names.len() == before {
            return names;
        }
    }
}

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

/// The public functions written in stripped `code`: (name, parameters,
/// result).
fn signatures(code: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = code[from..].find("fn") {
        let start = from + at;
        from = start + 2;
        if code[..start].chars().next_back().is_some_and(ident_char) || !code[start + 2..].starts_with(char::is_whitespace) {
            continue;
        }
        let before = code[..start].trim_end();
        let before = ["const", "unsafe", "async"].iter().fold(before, |text, word| text.strip_suffix(word).map_or(text, str::trim_end));
        let name: String = code[start + 2..].trim_start().chars().take_while(|&c| ident_char(c)).collect();
        if !before.ends_with("pub") || name.is_empty() {
            continue;
        }
        if let Some((params, result)) = signature_parts(&code[start..]) {
            out.push((name, params, result));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// What the IR crate offers.
// ---------------------------------------------------------------------------

/// One public function outside `build`: the type it is a method of, if any,
/// its module, its name, its parameters and its result.
struct Offered {
    owner: String,
    module: String,
    name: String,
    params: String,
    result: String,
}

impl Offered {
    /// `Type::method`, or `module::function`.
    fn path(&self) -> String {
        format!("{}::{}", if self.owner.is_empty() { &self.module } else { &self.owner }, self.name)
    }

    /// The types of the parameters, the receiver's written as its owner.
    fn takes(&self) -> Vec<String> {
        split_fields(&self.params)
            .iter()
            .map(|param| match param.split_once(':') {
                Some((_, ty)) => ty.trim().to_owned(),
                None => param.replace("self", &self.owner).trim().to_owned(),
            })
            .collect()
    }

    /// Whether the backend may not use it, by its name or its owner's.
    fn refused(&self) -> bool {
        REFUSED_METHODS.contains(&self.name.as_str()) || REFUSED_TYPES.contains(&self.owner.as_str())
    }
}

/// The public functions of the IR crate outside `build`.
fn offered(index: &Index) -> Vec<Offered> {
    let mut out = Vec::new();
    for (name, defs) in &index.functions {
        for (module, signature) in defs.iter().filter(|(module, _)| !makes_plans(module)) {
            if let Some((params, result)) = signature_parts(signature) {
                out.push(Offered { owner: String::new(), module: module.clone(), name: name.clone(), params, result });
            }
        }
    }
    // A method written in `build` for a type defined elsewhere is reached
    // through the type.
    let made = |name: &str| index.items.get(name).is_some_and(|defs| defs.iter().all(|def| makes_plans(&def.module)));
    for found in index.impls.iter().filter(|found| found.trait_name.is_none() && !(makes_plans(&found.module) && made(&found.target))) {
        for (name, params, result) in signatures(&found.body) {
            out.push(Offered { owner: found.target.clone(), module: found.module.clone(), name, params, result });
        }
    }
    out
}

/// The types of the public fields and payloads the IR crate offers:
/// (`Type::field` or `Type::Variant`, type).
fn offered_data(index: &Index) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, defs) in &index.items {
        for def in defs.iter().filter(|def| !makes_plans(&def.module) && def.kind != "trait") {
            let text = def.text.as_str();
            if def.kind == "type" {
                out.push((name.clone(), text.split_once('=').map_or("", |(_, ty)| ty).trim_end_matches(';').trim().to_owned()));
                continue;
            }
            let Some(open) = text.find(['{', '(', ';']).filter(|&open| !text[open..].starts_with(';')) else { continue };
            let close = if text[open..].starts_with('{') { matching_brace(text, open) } else { matching_paren(text, open) };
            for part in split_fields(&text[open + 1..close.unwrap_or(text.len())]) {
                let part = without_attributes(part);
                if def.kind == "enum" {
                    let Some(at) = part.find(['{', '(']) else { continue };
                    for field in split_fields(&part[at + 1..part.len().saturating_sub(1)]) {
                        let field = without_attributes(field);
                        let ty = field.split_once(':').map_or(field, |(_, ty)| ty);
                        out.push((format!("{name}::{}", part[..at].trim()), ty.trim().to_owned()));
                    }
                } else if let Some(rest) = part.strip_prefix("pub").filter(|rest| rest.starts_with(char::is_whitespace)) {
                    let (field, ty) = rest.split_once(':').unwrap_or(("", rest));
                    out.push((format!("{name}::{}", field.trim()), ty.trim().to_owned()));
                }
            }
        }
    }
    out
}

/// `text` past its leading attributes.
fn without_attributes(text: &str) -> &str {
    let mut text = text.trim();
    while text.starts_with("#[") {
        text = text.find(']').map_or("", |at| &text[at + 1..]).trim_start();
    }
    text
}

// ---------------------------------------------------------------------------
// The checks on the IR crate.
// ---------------------------------------------------------------------------

/// Functions and fields of the IR crate, `build` included, that have a
/// predicate's name, and calls of a predicate or of a function that forwards
/// one.
fn asked_predicates(tree: &Tree) -> Vec<String> {
    let ir = code_of(&tree.ir);
    let mut all = tree.front.clone();
    all.extend(forwarders(&ir));
    let deciding = deciding_names(&all);
    let mut found = Vec::new();
    for (module, code) in &ir {
        for name in PREDICATES {
            for (at, _) in code.match_indices(name) {
                let before = code[..at].trim_end();
                let after = code[at + name.len()..].trim_start();
                let whole = !code[..at].ends_with(ident_char) && !code[at + name.len()..].starts_with(ident_char);
                let function = before.strip_suffix("fn").is_some_and(|text| !text.ends_with(ident_char));
                if whole && (function || (after.starts_with(':') && !after.starts_with("::"))) {
                    found.push(format!("{module} defines {name}"));
                }
            }
        }
        for (name, body) in fn_defs(code) {
            for called in calls_of(&body, &deciding) {
                found.push(format!("{module}::{name} calls {called}"));
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// The record of what the IR crate offers.
fn record() -> BTreeSet<String> {
    let path = root().join("compiler/tests/fixtures/drop_boundary/offered.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')).map(str::to_owned).collect()
}

/// What the IR crate offers beyond the record, and what the scan cannot read.
fn unrecorded(tree: &Tree) -> Vec<String> {
    let record = record();
    let found = surface(&tree.ir, "build");
    found.lines.into_iter().filter(|line| !record.contains(line)).chain(found.unread.into_iter().map(|what| format!("unread {what}"))).collect()
}

/// The words that name a type or a type's key in a parameter.
const TYPE_INDEXES: [&str; 4] = ["Ty", "TyKind", "str", "String"];

/// The accessors allowed to return a collection of recipe identifiers: the
/// box-helper inventory, one recipe for each box helper the backend must emit.
const ID_INVENTORIES: [&str; 1] = ["PlanView::box_helpers"];

/// The accessor that gives one recipe by identifier.
const RECIPE_ACCESSOR: &str = "PlanView::recipe";

/// The names of the types that carry a recipe: `Recipe`, and the type the
/// one-recipe accessor returns, whatever it is called.
fn recipe_types(functions: &[Offered]) -> Vec<String> {
    let mut words = vec!["Recipe".to_owned()];
    for function in functions.iter().filter(|function| function.path() == RECIPE_ACCESSOR) {
        let base = unwrapped(&function.result);
        let base = base.split('<').next().unwrap_or("").rsplit("::").next().unwrap_or("").to_owned();
        assert!(!base.is_empty(), "{RECIPE_ACCESSOR} returns a named type: {}", function.result);
        words.push(base);
    }
    words.sort();
    words.dedup();
    words
}

/// What the IR crate offers that lists recipes or finds one by type: a result,
/// field or payload that is a collection of recipes, a result that is a
/// collection of recipe identifiers outside the box-helper inventory, an
/// accessor that takes a type or a type's key and returns a recipe or its
/// identifier, and a map keyed by either holding them. What the backend may not
/// name is left out.
fn recipe_listings(index: &Index) -> Vec<String> {
    let functions = offered(index);
    let recipes = recipe_types(&functions);
    let mut found = Vec::new();
    for function in functions.iter().filter(|function| !function.refused()) {
        let (path, result) = (function.path(), &function.result);
        if recipes.iter().any(|word| collection_of(result, word)) {
            found.push(format!("{path} returns a collection of recipes: {result}"));
        }
        if collection_of(result, "RecipeId") && !ID_INVENTORIES.contains(&path.as_str()) {
            found.push(format!("{path} returns a collection of recipe identifiers: {result}"));
        }
        let typed = split_fields(&function.params).iter().any(|param| {
            let ty = param.split_once(':').map_or("", |(_, ty)| ty);
            TYPE_INDEXES.iter().any(|word| names_word(ty, word))
        });
        if typed && (names_any(result, &recipes) || names_word(result, "RecipeId")) {
            found.push(format!("{path} finds a recipe by type: ({}) -> {result}", function.params));
        }
        if type_keyed_recipe_map(result, &recipes) {
            found.push(format!("{path} returns a type-keyed recipe map: {result}"));
        }
    }
    for (path, ty) in offered_data(index).iter().filter(|(path, _)| !refused_owner(path)) {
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

/// Whether `path` is a field or payload of a refused type.
fn refused_owner(path: &str) -> bool {
    REFUSED_TYPES.contains(&path.split("::").next().unwrap_or(""))
}

/// Offered functions, fields and payloads that hand on a refused type, which
/// the backend could then use without naming it.
fn handed_on(index: &Index) -> Vec<String> {
    let refused = |ty: &str| REFUSED_TYPES.into_iter().find(|name| names_word(ty, name));
    let functions = offered(index);
    let results = functions.iter().filter(|function| !function.refused()).filter_map(|function| Some(format!("{} hands on {}", function.path(), refused(&function.result)?)));
    let data = offered_data(index);
    let fields = data.iter().filter(|(path, _)| !refused_owner(path)).filter_map(|(path, ty)| Some(format!("{path} hands on {}", refused(ty)?)));
    results.chain(fields).collect()
}

/// The modules whose records the backend reads and may not change.
const RECORDS: [&str; 4] = ["concrete", "decls", "graph", "plan"];

/// Offered functions of the record modules that change what they are given.
fn changing(index: &Index) -> BTreeSet<String> {
    offered(index)
        .into_iter()
        .filter(|function| RECORDS.contains(&function.module.split("::").next().unwrap_or("")) || makes_plans(&function.module))
        .filter(|function| {
            // By reference, or by value and handed back.
            let taken = function.params.trim_start();
            function.takes().iter().any(|ty| ty.starts_with('&') && names_word(ty, "mut")) || taken.starts_with("mut self")
        })
        .map(|function| function.name)
        .collect()
}

// ---------------------------------------------------------------------------
// Keys that select a recipe or a helper.
// ---------------------------------------------------------------------------

/// The results that make a callable a recipe or helper lookup, besides the
/// recipe types.
const LOOKUP_RESULTS: [&str; 2] = ["RecipeId", "HelperKey"];

/// The traits whose impl builds a value from outside its module.
const CONSTRUCTING_TRAITS: [&str; 5] = ["From", "TryFrom", "FromStr", "FromIterator", "Default"];

/// The types a recipe or helper lookup takes as a parameter: (module, name). A
/// lookup is an offered function whose result names a recipe, a recipe
/// identifier or a helper key.
fn lookup_keys(index: &Index) -> Vec<(String, String)> {
    let functions = offered(index);
    let recipes = recipe_types(&functions);
    let mut keys = BTreeSet::new();
    for function in functions.iter().filter(|function| !function.refused()) {
        if !names_any(&function.result, &recipes) && !LOOKUP_RESULTS.iter().any(|word| names_word(&function.result, word)) {
            continue;
        }
        // A receiver has no type written after a colon, so only the other
        // parameters are read.
        for param in split_fields(&function.params) {
            let Some((_, ty)) = param.split_once(':') else { continue };
            for (name, defs) in &index.items {
                if names_word(ty, name) {
                    keys.extend(defs.iter().map(|def| (def.module.clone(), name.clone())));
                }
            }
        }
    }
    keys.into_iter().collect()
}

/// The definition of the type `name` in `module`.
fn definition<'i>(index: &'i Index, module: &str, name: &str) -> Option<&'i audit::Def> {
    index.items.get(name)?.iter().find(|def| def.module == module)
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

/// The attribute lines written above the definition of `name` in `module`.
fn attributes_of(tree: &Tree, module: &str, name: &str) -> Vec<String> {
    let Some((_, source)) =
        tree.ir.iter().filter(|(file, _)| module == file || module.starts_with(&format!("{file}::"))).max_by_key(|(file, _)| file.len())
    else {
        return Vec::new();
    };
    let code = strip(source);
    for keyword in ["struct", "enum"] {
        let needle = format!("{keyword} {name}");
        for (at, _) in code.match_indices(&needle) {
            if code[..at].ends_with(ident_char) || code[at + needle.len()..].starts_with(ident_char) {
                continue;
            }
            let before = code[..at].trim_end();
            let before = before.strip_suffix("pub").unwrap_or(before).trim_end();
            // A stripped comment line is blank.
            return before.lines().rev().map(str::trim).filter(|line| !line.is_empty()).take_while(|line| line.starts_with("#[")).map(str::to_owned).collect();
        }
    }
    Vec::new()
}

/// Lookup keys the backend could build itself: a public field, an enum's
/// variants, an inherent `pub fn` without a receiver that returns the key, a
/// constructing trait impl, or a derived `Default`.
fn constructible_keys(tree: &Tree, index: &Index) -> Vec<String> {
    let mut found = Vec::new();
    for (module, name) in lookup_keys(index) {
        let Some(def) = definition(index, &module, &name) else { continue };
        if def.kind == "enum" {
            found.push(format!("{name} is an enum, so its variants build a lookup key"));
        }
        for field in public_fields(def) {
            found.push(format!("{name}::{field} is a public field of a lookup key"));
        }
        if attributes_of(tree, &module, &name).iter().any(|line| line.starts_with("#[derive") && names_word(line, "Default")) {
            found.push(format!("{name} derives Default, which builds a lookup key"));
        }
        for block in index.impls.iter().filter(|block| block.resolved.iter().any(|(m, n)| *m == module && *n == name)) {
            match &block.trait_name {
                Some(implemented) => {
                    let base = implemented.split('<').next().unwrap_or("").rsplit("::").next().unwrap_or("").trim();
                    if CONSTRUCTING_TRAITS.contains(&base) {
                        found.push(format!("{name} implements {implemented}, which builds a lookup key"));
                    }
                }
                None => {
                    for (method, params, result) in signatures(&block.body) {
                        let first = split_fields(&params).first().map(|param| param.split(':').next().unwrap_or("").to_owned()).unwrap_or_default();
                        if !names_word(&first, "self") && (names_word(&result, "Self") || names_word(&result, &name)) {
                            found.push(format!("{name}::{method} is a public constructor of a lookup key"));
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

/// Records with public fields that only `build` may make: another crate can
/// write no literal of a type marked `non_exhaustive`.
const MADE_BY_BUILD: [&str; 1] = ["HelperKey"];

/// The records of [`MADE_BY_BUILD`] that another crate could write.
fn writable_records(tree: &Tree, index: &Index) -> Vec<String> {
    MADE_BY_BUILD
        .into_iter()
        .filter(|name| {
            let defs = index.items.get(*name).map(Vec::as_slice).unwrap_or(&[]);
            defs.is_empty() || defs.iter().any(|def| !attributes_of(tree, &def.module, name).iter().any(|line| line == "#[non_exhaustive]"))
        })
        .map(|name| format!("{name} is not a `non_exhaustive` record of the IR crate"))
        .collect()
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

/// The backend functions that may ask how a formal is passed.
///
/// `ParameterForms::form` with the mode `borrow` tells for a struct whether it
/// is lent in place, which is whether it is not copied, and so whether it is
/// released. It has to answer for the formals of a function-pointer type and of
/// an indirect call, which no body plan lists; nothing else may ask.
const FORM_READERS: [(&str, &str); 3] =
    [("codegen/calls.rs", "call_arguments"), ("codegen/helpers.rs", "signature_with_symbol"), ("codegen/types.rs", "signature_type")];

/// The backend functions outside [`FORM_READERS`] that ask for a passing form.
fn unpinned_form_readers(tree: &Tree) -> Vec<String> {
    backend_fns(tree)
        .iter()
        .filter(|function| function.body.contains(".form(") || function.body.contains("ParameterForms::form"))
        .filter(|function| !FORM_READERS.contains(&(function.file.as_str(), function.name.as_str())))
        .map(|function| format!("{}::{} asks how a formal is passed", function.file, function.name))
        .collect()
}

/// One backend function: its file, its name, its result as written (empty
/// for none) and its stripped body.
struct BackendFn {
    file: String,
    name: String,
    result: String,
    body: String,
}

/// Every function with a body in the backend's non-test code, nested ones
/// included, and for each file the code outside them (a closure in a constant)
/// under the name `(outside functions)`.
fn backend_fns(tree: &Tree) -> Vec<BackendFn> {
    let mut out = Vec::new();
    for (file, source) in &tree.backend {
        let code = without_test_items(&strip(source));
        let mut from = 0;
        let mut outside = String::new();
        let mut done = 0;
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
                if open >= done {
                    outside.push_str(&code[done..=open]);
                    done = end;
                }
            }
        }
        outside.push_str(&code[done..]);
        out.push(BackendFn { file: file.clone(), name: "(outside functions)".to_owned(), result: "()".to_owned(), body: outside });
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
        // Beside a helper, a binding `body` can be one.
        if receiver != "body" || ["helper", "HelperRef"].iter().any(|word| body.contains(word)) {
            found.push(format!("{receiver}.key()"));
        }
    }
    for read in [".ty()", "RecipeView::ty", "HelperRef::key"] {
        if body.contains(read) {
            found.push(read.to_owned());
        }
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

/// The authority check: every way the backend could decide a drop.
fn authority_violations(tree: &Tree) -> Vec<String> {
    let mut found = offered_violations(tree);
    found.extend(unpinned_key_and_type_users(tree).into_iter().map(|line| format!("reads: {line}")));
    found.extend(unpinned_form_readers(tree).into_iter().map(|line| format!("forms: {line}")));
    found
}

/// The part of the authority check that reads the IR crate.
fn offered_violations(tree: &Tree) -> Vec<String> {
    let index = index(&tree.ir);
    let tagged = |tag: &'static str, lines: Vec<String>| lines.into_iter().map(move |line| format!("{tag}: {line}"));
    let mut found: Vec<String> = tagged("predicate", asked_predicates(tree)).collect();
    found.extend(tagged("offers", unrecorded(tree)));
    found.extend(tagged("recipes", recipe_listings(&index)));
    found.extend(tagged("handed on", handed_on(&index)));
    found.extend(tagged("changes", changing(&index).into_iter().filter(|name| !REFUSED_METHODS.contains(&name.as_str())).collect()));
    found.extend(tagged("keys", constructible_keys(tree, &index)));
    found.extend(tagged("keys", writable_records(tree, &index)));
    found
}

// ---------------------------------------------------------------------------
// The real tree.
// ---------------------------------------------------------------------------

/// The IR crate neither defines nor asks a drop-deciding predicate. The front
/// end does define them, so the check knows the names it looks for.
#[test]
fn the_ir_crate_asks_no_drop_deciding_predicate() {
    let tree = real_tree();
    assert!(tree.ir.len() > 9, "the IR sources are found ({})", tree.ir.len());
    assert_eq!(asked_predicates(&tree), Vec::<String>::new());
    for name in PREDICATES.into_iter().filter(|name| *name != "needs_drop") {
        assert!(tree.front.iter().any(|(found, _)| found == name), "the front end defines {name}");
    }
    assert!(deciding_names(&tree.front).len() > PREDICATES.len(), "the scan finds the functions that forward a predicate");
}

/// The IR crate offers exactly what the record lists.
#[test]
fn the_ir_crate_offers_exactly_the_recorded_surface() {
    let found = surface(&real_tree().ir, "build");
    assert_eq!(found.unread, Vec::<String>::new(), "write these so the scan can read them");
    let record = record();
    let added: Vec<&String> = found.lines.difference(&record).collect();
    let gone: Vec<&String> = record.difference(&found.lines).collect();
    let show = |lines: &[&String]| lines.iter().map(|line| format!("{line}\n")).collect::<String>();
    assert!(
        added.is_empty() && gone.is_empty(),
        "compiler/tests/fixtures/drop_boundary/offered.txt is out of date. Before a line is added: can the backend learn from it \
         whether a value is released, find a recipe, or change a plan?\n\nadd:\n{}\nremove:\n{}",
        show(&added),
        show(&gone)
    );
    assert!(record.len() > 300, "the record is read ({})", record.len());
}

/// The IR crate lists no recipes and finds none by type: the plan view gives
/// one recipe by identifier, the helper inventory with each helper's recipe,
/// and the box-helper inventory, and nothing that a type or a type's key
/// selects.
#[test]
fn the_ir_crate_lists_no_recipes_and_finds_none_by_type() {
    let index = index(&real_tree().ir);
    assert_eq!(recipe_listings(&index), Vec::<String>::new());
    assert_eq!(handed_on(&index), Vec::<String>::new());
    let functions = offered(&index);
    for accessor in ["PlanView::recipe", "PlanView::helpers", "PlanView::box_helpers", "ActionPlan::recipes", "ActionPlan::recipe_ids"] {
        assert!(functions.iter().any(|function| function.path() == accessor), "the scan reads {accessor}");
    }
    // The box-helper inventory is a collection of identifiers, so its exception
    // is what lets it through, and the scan reaches the recipe structures' own
    // fields.
    let inventory = |function: &&Offered| ID_INVENTORIES.contains(&function.path().as_str()) && collection_of(&function.result, "RecipeId");
    assert_eq!(functions.iter().filter(inventory).count(), ID_INVENTORIES.len(), "the box-helper inventory returns recipe identifiers");
    assert!(offered_data(&index).iter().any(|(path, ty)| path.starts_with("RecipeKind::") && names_word(ty, "RecipeId")), "the scan reads recipe payloads");
}

/// Every offered method that changes a record is one the backend may not name,
/// and every name on that list is a method of the IR crate.
#[test]
fn the_backend_may_name_no_method_that_changes_a_record() {
    let tree = real_tree();
    let index = index(&tree.ir);
    let open: Vec<String> = changing(&index).into_iter().filter(|name| !REFUSED_METHODS.contains(&name.as_str())).collect();
    assert!(open.is_empty(), "the backend must not reach these: add them to REFUSED_METHODS, or make them free functions of `build`: {open:?}");
    let functions = offered(&index);
    let missing: Vec<&&str> = REFUSED_METHODS.iter().filter(|name| !functions.iter().any(|function| function.name == **name)).collect();
    assert!(missing.is_empty(), "refused methods the IR crate does not have: {missing:?}");
    let undefined: Vec<&str> = REFUSED_TYPES.into_iter().filter(|name| !index.items.contains_key(*name)).collect();
    assert!(undefined.is_empty(), "refused types the IR crate does not have: {undefined:?}");
}

/// The backend cannot build a key that selects a recipe or a helper: the types
/// the lookups take, the recipe identifier among them, have no public field and
/// no public constructor outside `build`. Identifiers are dense indices into
/// the recipes, so one the backend could build would let it read every recipe
/// up to the largest identifier it has seen and compare their types.
#[test]
fn no_lookup_key_can_be_built_by_the_backend() {
    let tree = real_tree();
    let index = index(&tree.ir);
    assert_eq!(constructible_keys(&tree, &index), Vec::<String>::new());
    assert_eq!(writable_records(&tree, &index), Vec::<String>::new());
    let keys = lookup_keys(&index);
    let (module, name) = keys.iter().find(|(_, name)| name == "RecipeId").unwrap_or_else(|| panic!("the scan reads the recipe identifier as a lookup key: {keys:?}"));
    let def = definition(&index, module, name).expect("RecipeId is defined");
    assert_eq!(public_fields(def), Vec::<String>::new(), "the recipe identifier has no public field");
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
        let tree = Tree { backend: vec![("codegen/probe.rs".to_owned(), source)], ..Tree::default() };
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

// ---------------------------------------------------------------------------
// Changes the check must reject.
// ---------------------------------------------------------------------------

/// The tree with `find` in one IR source replaced by `with`.
fn with_ir_change(tree: &Tree, find: &str, with: &str) -> Tree {
    let mut changed = tree.clone();
    let holding: Vec<usize> = (0..changed.ir.len()).filter(|&at| changed.ir[at].1.contains(find)).collect();
    assert_eq!(holding.len(), 1, "`{find}` is in one IR source");
    let source = &mut changed.ir[holding[0]].1;
    *source = source.replacen(find, with, 1);
    changed
}

/// One change to the IR crate: what it adds, where, with which text, and the
/// finding it must give.
struct Change {
    name: &'static str,
    at: &'static str,
    adds: &'static str,
    found: &'static str,
}

/// Ways to let the backend decide a drop again. Each is written before the line
/// `at` of the real IR sources.
const CHANGES: &[Change] = &[
    Change {
        name: "a predicate",
        at: "impl<'a> PlanView<'a> {",
        adds: "/// Whether `ty` is copied.\npub fn duplicable(ty: &Ty) -> bool { ty.is_unknown() }\n",
        found: "predicate: plan::view defines duplicable",
    },
    Change {
        name: "a predicate given as a function",
        at: "impl<'a> PlanView<'a> {",
        adds: "/// Asks the table.\npub fn plain(table: &impl Table, ty: &Ty) -> bool { !table.needs_drop(ty) }\n",
        found: "predicate: plan::view::plain calls needs_drop",
    },
    Change {
        name: "a predicate under a new name",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl Ty {\n    /// Whether a value is only its bits.\n    pub fn plain(&self) -> bool { !matches!(self.kind, TyKind::Handle(_)) }\n}\n",
        found: "offers: plan::view Ty::fn plain(&self) -> bool",
    },
    Change {
        name: "the same as a function, with an answer that is no bool",
        at: "impl<'a> PlanView<'a> {",
        adds: "/// How a value is kept.\npub fn keeping(ty: &Ty) -> Keeping { Keeping::of(ty) }\n",
        found: "offers: plan::view fn keeping(ty: &Ty) -> Keeping",
    },
    Change {
        name: "every recipe",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// Every recipe.\n    pub fn all(&self) -> Vec<RecipeView<'a>> { Vec::new() }\n}\n",
        found: "recipes: PlanView::all returns a collection of recipes",
    },
    Change {
        name: "every recipe identifier",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// Every identifier.\n    pub fn ids(&self) -> impl Iterator<Item = RecipeId> { 0..0 }\n}\n",
        found: "recipes: PlanView::ids returns a collection of recipe identifiers",
    },
    Change {
        name: "a recipe found by type",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// The layout of `ty`.\n    pub fn layout(&self, ty: &Ty) -> Option<RecipeId> { None }\n}\n",
        found: "recipes: PlanView::layout finds a recipe by type",
    },
    Change {
        name: "a record that holds recipes",
        at: "impl<'a> PlanView<'a> {",
        adds: "/// A table.\npub struct Table<'a> { pub rows: BTreeMap<String, RecipeView<'a>> }\n",
        found: "recipes: Table::rows holds a collection of recipes",
    },
    Change {
        name: "the plan behind the view",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// The plan.\n    pub fn plan(&self) -> &'a ActionPlan { self.0 }\n}\n",
        found: "handed on: PlanView::plan hands on ActionPlan",
    },
    Change {
        name: "a method that changes a body plan",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl BodyPlan {\n    /// Drops the moves.\n    pub fn clear_moves(&mut self) {}\n}\n",
        found: "changes: clear_moves",
    },
    Change {
        name: "a function that changes a body plan",
        at: "impl<'a> PlanView<'a> {",
        adds: "/// Drops the moves.\npub fn cleared(plan: &mut BodyPlan) {}\n",
        found: "changes: cleared",
    },
    Change {
        name: "a trait that finds a recipe",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> std::ops::Index<&Ty> for PlanView<'a> {\n    type Output = Recipe;\n    fn index(&self, ty: &Ty) -> &Recipe { todo!() }\n}\n",
        found: "offers: plan::view impl<'a> std::ops::Index<&Ty> for PlanView<'a>",
    },
    Change {
        name: "a constructor of the identifier",
        at: "impl RecipeId {",
        adds: "impl RecipeId {\n    /// The first one.\n    pub const fn first() -> Self { Self(0) }\n}\n",
        found: "keys: RecipeId::first is a public constructor of a lookup key",
    },
    Change {
        name: "a question by the key of a type",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// A question.\n    pub fn spells(&self, key: &str) -> bool { false }\n}\n",
        found: "offers: plan::view PlanView::fn spells(&self, key: &str) -> bool",
    },
    Change {
        name: "a question answered with the type",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// A question.\n    pub fn known(&self, ty: &Ty) -> Option<Ty> { None }\n}\n",
        found: "offers: plan::view PlanView::fn known(&self, ty: &Ty) -> Option<Ty>",
    },
    Change {
        name: "a recipe by its position",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// A question.\n    pub fn nth(&self, at: usize) -> Option<RecipeView<'a>> { None }\n}\n",
        found: "offers: plan::view PlanView::fn nth(&self, at: usize) -> Option<RecipeView<'a>>",
    },
    Change {
        name: "a visit of every recipe",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// A question.\n    pub fn visit(&self, mut each: impl FnMut(RecipeView<'a>)) {}\n}\n",
        found: "offers: plan::view PlanView::fn visit(&self, mut each: impl FnMut(RecipeView<'a>))",
    },
    Change {
        name: "a question behind another bound",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// A question.\n    pub fn spells<F: Fn(bool) -> bool>(&self, ty: &Ty, then: F) -> bool { then(false) }\n}\n",
        found: "offers: plan::view PlanView::fn spells<F: Fn(bool) -> bool>(&self, ty: &Ty, then: F) -> bool",
    },
    Change {
        name: "a question with another calling convention",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// A question.\n    pub extern \"Rust\" fn spells(&self, ty: &Ty) -> bool { false }\n}\n",
        found: "offers: plan::view PlanView::fn spells(&self, ty: &Ty) -> bool",
    },
    Change {
        name: "a question about a type under another name",
        at: "impl<'a> PlanView<'a> {",
        adds: "use crate::types::Ty as Shape;\nimpl<'a> PlanView<'a> {\n    /// A question.\n    pub fn spells(&self, ty: &Shape) -> bool { false }\n}\n",
        found: "offers: plan::view PlanView::fn spells(&self, ty: &Shape) -> bool",
    },
    Change {
        name: "a comparison with a type",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl PartialEq<Ty>\n    for PlanView<'_> {\n    fn eq(&self, ty: &Ty) -> bool { false }\n}\n",
        found: "offers: plan::view impl PartialEq<Ty> for PlanView<'_>",
    },
    Change {
        name: "a constant that asks",
        at: "impl<'a> PlanView<'a> {",
        adds: "/// The question.\npub const SPELLS: fn(&PlanView<'_>, &Ty) -> bool = |_, _| false;\n",
        found: "offers: plan::view const SPELLS: fn(&PlanView<'_>, &Ty) -> bool",
    },
    Change {
        name: "a question written by a macro",
        at: "impl<'a> PlanView<'a> {",
        adds: "macro_rules! question { ($name:ident) => { impl PlanView<'_> { pub fn $name(&self) -> bool { false } } } }\nquestion!(spells);\n",
        found: "offers: unread plan::view: a macro",
    },
    Change {
        name: "a question in a block",
        at: "impl<'a> PlanView<'a> {",
        adds: "const _: () = {\n    impl PlanView<'_> { pub fn spells(&self) -> bool { false } }\n};\n",
        found: "offers: unread plan::view: an impl inside another item",
    },
    Change {
        name: "a table of recipes by type",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl<'a> PlanView<'a> {\n    /// A question.\n    pub fn by_type(&self) -> &'a BTreeMap<String, RecipeId> { todo!() }\n}\n",
        found: "recipes: PlanView::by_type returns a type-keyed recipe map",
    },
    Change {
        name: "a record with an answer",
        at: "impl<'a> PlanView<'a> {",
        adds: "/// A type.\npub struct Known { pub needs_release: bool }\n",
        found: "predicate: plan::view defines needs_release",
    },
    Change {
        name: "a record that hands the plan on",
        at: "impl<'a> PlanView<'a> {",
        adds: "/// A holder.\npub struct Holder<'a> { pub plan: &'a ActionPlan }\n",
        found: "handed on: Holder::plan hands on ActionPlan",
    },
    Change {
        name: "a forwarder of a predicate",
        at: "impl<'a> PlanView<'a> {",
        adds: "/// Asks the table.\npub fn kept(table: &impl Table, ty: &Ty) -> bool { table.owns(ty) }\n",
        found: "predicate: plan::view::kept calls owns",
    },
    Change {
        name: "a plan changed by value",
        at: "impl<'a> PlanView<'a> {",
        adds: "impl BodyPlan {\n    /// The plan without releases.\n    pub fn without_releases(mut self) -> Self { self }\n}\n",
        found: "changes: without_releases",
    },
    Change {
        name: "an answer beside the fields of a struct",
        at: "    /// The fields in declaration order.\n    pub fields: Vec<FieldDecl>,",
        adds: "    /// Whether a value of it is released.\n    pub released: bool,\n",
        found: "offers: decls struct StructDecl",
    },
    Change {
        name: "a constructor of the identifier written in `build`",
        at: "/// The id of the recipe at `index` of the plan's recipe list.\npub fn recipe_id(",
        adds: "impl crate::plan::RecipeId {\n    /// The one at `at`.\n    pub fn at(at: u32) -> Self { RecipeId::new(at) }\n}\n",
        found: "keys: RecipeId::at is a public constructor of a lookup key",
    },
    Change {
        name: "a change of a plan written in `build`",
        at: "/// The id of the recipe at `index` of the plan's recipe list.\npub fn recipe_id(",
        adds: "impl BodyPlan {\n    /// Drops the operations.\n    pub fn clear_operations(&mut self) {}\n}\n",
        found: "changes: clear_operations",
    },
    Change {
        name: "a question about a type written in `build`",
        at: "/// The id of the recipe at `index` of the plan's recipe list.\npub fn recipe_id(",
        adds: "impl Ty {\n    /// Whether a value is only its bits.\n    pub fn plain(&self) -> bool { false }\n}\n",
        found: "offers: build::plan Ty::fn plain(&self) -> bool",
    },
];

/// Each change is rejected with its own finding, and the real tree has none.
#[test]
fn every_way_to_decide_a_drop_through_the_ir_crate_is_rejected() {
    let tree = real_tree();
    assert_eq!(authority_violations(&tree), Vec::<String>::new());
    for change in CHANGES {
        let changed = with_ir_change(&tree, change.at, &format!("{}\n{}", change.adds, change.at));
        let found = offered_violations(&changed);
        assert!(found.iter().any(|line| line.starts_with(change.found)), "{}: rejected with `{}`: {found:?}", change.name, change.found);
    }
}

/// The recipe identifier's index is private and the helper key cannot be
/// written by another crate; without either the check rejects the tree.
#[test]
fn an_open_identifier_or_helper_key_is_rejected() {
    let tree = real_tree();
    let open = with_ir_change(&tree, "pub struct RecipeId(u32);", "pub struct RecipeId(pub u32);");
    let found = authority_violations(&open);
    assert!(found.iter().any(|line| line == "keys: RecipeId::0 is a public field of a lookup key"), "{found:?}");
    let written = with_ir_change(&tree, "#[non_exhaustive]\npub struct HelperKey {", "pub struct HelperKey {");
    let found = authority_violations(&written);
    assert!(found.iter().any(|line| line.starts_with("keys: HelperKey is not a `non_exhaustive` record")), "{found:?}");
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
    let source = "use clc_ir::plan::PlanView;
use clc_ir::types::{type_key, Ty};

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
    let source = "use clc_ir::plan::PlanView;
use clc_ir::types::Ty;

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
    let source = "use clc_ir::plan::RecipeId;
use clc_ir::types::Ty;

impl<'a> super::Emitter<'a> {
    /// Whether `recipe` releases a value of `ty`.
    pub(super) fn same_kind(&self, recipe: RecipeId, ty: &Ty) -> bool {
        self.releases_type(recipe, ty)
    }
}
";
    assert_read_caught("laundered", "codegen/relay.rs", source, "same_kind", "calls releases_type");
}

/// The other ways to write such a read are rejected too: by the method's path,
/// through a helper bound to the name a body has, and in a constant outside
/// every function.
#[test]
fn a_read_of_a_key_or_a_type_is_rejected_however_it_is_written() {
    for (source, name, what) in [
        ("fn owns(plan: PlanView<'_>, key: &str) -> bool { plan.helpers().iter().map(HelperRef::key).any(|found| found == key) }", "owns", "HelperRef::key"),
        ("fn owns(plan: PlanView<'_>, id: RecipeId, ty: &Ty) -> bool { Some(plan.recipe(id)).as_ref().map(RecipeView::ty) == Some(ty) }", "owns", "RecipeView::ty"),
        ("fn owns(plan: PlanView<'_>, key: &str) -> bool { plan.helpers().iter().any(|body| body.key() == key) }", "owns", "body.key()"),
        ("const OWNS: fn(PlanView<'_>, RecipeId, &Ty) -> bool = |plan, id, ty| plan.recipe(id).ty() == ty;", "(outside functions)", ".ty()"),
    ] {
        assert_read_caught(name, "codegen/probe.rs", source, name, what);
    }
}

/// A passing form tells whether a struct is copied, so a new function that asks
/// for one is rejected.
#[test]
fn a_backend_function_asking_for_a_passing_form_is_rejected() {
    let tree = real_tree();
    for source in [
        "fn owns(plan: PlanView<'_>, ty: &Ty) -> bool { plan.forms().form(ty, Mode::Borrow) == ParameterForm::ByPointer }",
        "fn owns(forms: &ParameterForms, ty: &Ty) -> bool { ParameterForms::form(forms, ty, Mode::Borrow) == ParameterForm::ByPointer }",
    ] {
        let found = unpinned_form_readers(&with_backend_file(&tree, "codegen/probe.rs", source));
        assert_eq!(found, ["codegen/probe.rs::owns asks how a formal is passed"], "{source}");
    }
}

// ---------------------------------------------------------------------------
// The key rules on a small crate.
// ---------------------------------------------------------------------------

/// A small IR crate whose view finds a recipe by the key `Key`, defined as
/// `key`.
fn small_key_tree(key: &str) -> Tree {
    let source = format!(
        "pub struct Recipe;\n{key}\npub struct Plans<'a>(&'a u8);\nimpl<'a> Plans<'a> {{\n    pub fn find(&self, key: &Key) -> Option<&'a Recipe> {{\n        None\n    }}\n}}\n"
    );
    Tree { ir: vec![("plan".to_owned(), source)], ..Tree::default() }
}

/// Every way to build a lookup key is rejected: a public field, an inherent
/// public constructor, a constructing trait impl, a derived `Default`, and
/// enum variants. A key with private fields, a crate-only constructor and
/// read accessors passes.
#[test]
fn every_way_to_build_a_lookup_key_is_rejected() {
    let cases = [
        ("public field", "pub struct Key { pub n: u32 }", Some("Key::n is a public field")),
        ("tuple field", "pub struct Key(pub u32);", Some("Key::0 is a public field")),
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
        let index = index(&tree.ir);
        assert_eq!(lookup_keys(&index), [("plan".to_owned(), "Key".to_owned())], "{tag}: the lookup's key is read");
        let found = constructible_keys(&tree, &index);
        match expected {
            Some(what) => assert!(found.iter().any(|line| line.contains(what)), "{tag}: rejected with {what}: {found:?}"),
            None => assert_eq!(found, Vec::<String>::new(), "{tag}: an opaque key passes"),
        }
    }
}
