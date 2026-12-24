//! A small Rust source scanner for the crate boundary checks.
//!
//! The checks read the compiler's own sources: which paths the emitter names,
//! and which types, functions and fields the IR crate offers it. The scanner is
//! deliberately simple. It strips comments and literals, skips test-only items,
//! splits a module into its top-level items, and recognizes the item forms the
//! compiler uses; it is not a Rust parser.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Replaces comments, string literals and character literals with spaces,
/// keeping line breaks and the quotes of strings, so later scans see only
/// code.
pub(crate) fn strip(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let raw_prefix = !ident_char(prev(&chars, i))
            || (matches!(prev(&chars, i), 'b' | 'c') && i >= 2 && !ident_char(prev(&chars, i - 1)));
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
        } else if c == 'r' && (next == Some('"') || next == Some('#')) && raw_prefix {
            // Raw string: r"…", r#"…"#, br"…", cr"…", …
            let mut j = i + 1;
            let mut hashes = 0;
            while chars.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if chars.get(j) != Some(&'"') {
                out.push(c);
                i += 1;
                continue;
            }
            for _ in i..j {
                out.push(' ');
            }
            out.push('"');
            i = j + 1;
            while i < chars.len() {
                if chars[i] == '"' && (0..hashes).all(|k| chars.get(i + 1 + k) == Some(&'#')) {
                    out.push('"');
                    for _ in 0..hashes {
                        out.push(' ');
                    }
                    i += 1 + hashes;
                    break;
                }
                out.push(blank(chars[i]));
                i += 1;
            }
        } else if c == '"' {
            out.push('"');
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    out.push(' ');
                    i += 1;
                }
                if i < chars.len() {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
            out.push('"');
            i += 1;
        } else if c == '\'' {
            // A character literal ('a', '\n', '\'', '\u{1F600}'), not a
            // lifetime ('a).
            let close = if next == Some('\\') {
                (i + 3..chars.len().min(i + 14)).find(|&k| chars[k] == '\'')
            } else if chars.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            match close {
                Some(end) => {
                    for _ in i..=end {
                        out.push(' ');
                    }
                    i = end + 1;
                }
                None => {
                    out.push(c);
                    i += 1;
                }
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn prev(chars: &[char], i: usize) -> char {
    if i == 0 {
        ' '
    } else {
        chars[i - 1]
    }
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The byte offset of the `}` that closes the `{` at `open`.
pub(crate) fn matching_brace(code: &str, open: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    let mut depth = 0usize;
    for (offset, &byte) in bytes.iter().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(offset);
                }
            }
            _ => {}
        }
    }
    None
}

/// The end (exclusive) of the item that starts at `start`: its `;` or the
/// `}` that closes its body, outside parentheses, brackets and (before the
/// body or an initializer) generic arguments, so `Wrap<{ 0 }, T>` in a header
/// does not end it.
fn item_end(code: &str, start: usize) -> usize {
    // A `type` alias keeps reading generics after its `=`
    // (`type A = Wrap<{ 0 }, T>;`).
    let (_, item) = visibility(&code[start..]);
    let alias = first_word(item) == "type";
    match scan_end(code, start, true, alias) {
        Some(end) => end,
        // A header whose `<` never closed (a shift or comparison the scan
        // took for generics) must not swallow the items after it: end it at
        // its first `;` or closing `}` instead.
        None => scan_end(code, start, false, false).unwrap_or(code.len()),
    }
}

/// [`item_end`] for a statement, whose `<` may be a comparison.
fn statement_end(code: &str, start: usize) -> usize {
    scan_end(code, start, false, false).unwrap_or(code.len())
}

/// Whether the `<` at `offset` opens generic arguments: it follows an
/// identifier (`Vec<`, `::<`) and is not a shift or a comparison (`<<`,
/// `<=`).
pub(crate) fn opens_generics(code: &str, offset: usize) -> bool {
    let before = code[..offset].chars().next_back();
    let after = code[offset + 1..].chars().next();
    let follows_name = before.is_some_and(|c| ident_char(c) && !c.is_ascii_digit())
        || code[..offset].ends_with("::")
        || before == Some('>');
    follows_name && !matches!(after, Some('<') | Some('=')) && before != Some('<')
}

/// The end of the item or statement at `start`, or `None` when it reaches
/// the end of the text with generic arguments still open.
fn scan_end(code: &str, start: usize, generics: bool, alias: bool) -> Option<usize> {
    let mut depth = 0i32;
    let mut braces = 0i32;
    let mut angles = 0i32;
    let mut header = generics;
    let mut previous = ' ';
    for (offset, c) in code[start..].char_indices() {
        let at_top = braces == 0;
        match c {
            '<' if header && at_top && opens_generics(code, start + offset) => angles += 1,
            '>' if header && at_top && angles > 0 && previous != '-' && previous != '=' => angles -= 1,
            '=' if header && at_top && depth == 0 && angles == 0 && !alias => header = false,
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' => {
                braces += 1;
                depth += 1;
            }
            '}' => {
                braces -= 1;
                depth -= 1;
                if depth == 0 && angles == 0 {
                    // A braced `use` tree or a struct-literal initializer
                    // still ends at its `;`.
                    let after = start + offset + 1;
                    let rest = &code[after..];
                    let trimmed = rest.trim_start();
                    return Some(if trimmed.starts_with(';') { after + (rest.len() - trimmed.len()) + 1 } else { after });
                }
                if depth < 0 {
                    return Some(start + offset);
                }
            }
            ';' if depth == 0 && angles == 0 => return Some(start + offset + 1),
            _ => {}
        }
        previous = c;
    }
    if angles > 0 {
        None
    } else {
        Some(code.len())
    }
}

/// The end (exclusive) of the field, struct-literal field or statement that
/// starts at `start`: its top-level `,` or `;`, or the bracket that closes
/// the enclosing list.
fn element_end(code: &str, start: usize) -> usize {
    let mut depth = 0i32;
    for (offset, c) in code[start..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                if depth == 0 {
                    return start + offset;
                }
                depth -= 1;
            }
            ',' | ';' if depth == 0 => return start + offset + 1,
            _ => {}
        }
    }
    code.len()
}

/// The words that start an item (as opposed to a field or a statement).
const ITEM_WORDS: [&str; 15] = [
    "mod", "fn", "use", "impl", "struct", "enum", "union", "const", "static", "type", "trait", "macro_rules", "extern",
    "unsafe", "async",
];

/// Removes everything under `#[cfg(test)]` from stripped code: a whole item
/// (a module, a module file declaration, a function, a `use`, an `impl`), a
/// field or struct-literal field, a `let` statement, or a statement that is a
/// block. Anything else under the attribute (a match arm, a macro call) is
/// left in place, so a check never skips text it cannot delimit.
pub(crate) fn without_test_items(code: &str) -> String {
    const MARK: &str = "#[cfg(test)]";
    let mut out = code.to_owned();
    while let Some(at) = out.find(MARK) {
        let after = at + MARK.len();
        let rest = strip_attributes(&out[after..]);
        let start = out.len() - rest.len();
        let (_, item) = visibility(rest);
        let word = first_word(item);
        let block = matches!(word.as_str(), "if" | "for" | "while" | "loop" | "match") || item.starts_with('{');
        let after_word = item[word.len()..].trim_start();
        let field = !word.is_empty() && after_word.starts_with(':') && !after_word.starts_with("::");
        let end = if ITEM_WORDS.contains(&word.as_str()) {
            item_end(&out, start)
        } else if block {
            statement_end(&out, start)
        } else if word == "let" || field {
            element_end(&out, start)
        } else {
            after
        };
        let blanked: String = out[at..end].chars().map(|c| if c == '\n' { '\n' } else { ' ' }).collect();
        out.replace_range(at..end, &blanked);
    }
    out
}

/// Removes leading outer and inner attributes (`#[…]`, `#![…]`).
fn strip_attributes(text: &str) -> &str {
    let mut text = text.trim_start();
    while text.starts_with("#[") || text.starts_with("#![") {
        let mut depth = 0;
        let mut end = text.len();
        for (offset, c) in text.char_indices() {
            match c {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        end = offset + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        text = text[end..].trim_start();
    }
    text
}

/// An item's visibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vis {
    Public,
    /// `pub(crate)`, `pub(super)`, `pub(in …)`.
    Restricted,
    Private,
}

/// Splits a leading visibility off `text`.
pub(crate) fn visibility(text: &str) -> (Vis, &str) {
    let text = text.trim_start();
    if let Some(rest) = text.strip_prefix("pub") {
        if !rest.chars().next().is_some_and(ident_char) {
            let trimmed = rest.trim_start();
            if trimmed.starts_with('(') {
                if let Some(close) = trimmed.find(')') {
                    return (Vis::Restricted, trimmed[close + 1..].trim_start());
                }
            }
            return (Vis::Public, trimmed);
        }
    }
    (Vis::Private, text)
}

fn first_word(text: &str) -> String {
    text.trim_start().chars().take_while(|&c| ident_char(c)).collect()
}

/// The text after `fn ` when `text` declares a function, past any `const`,
/// `unsafe`, `async` or `extern "…"` qualifier.
fn fn_rest(text: &str) -> Option<&str> {
    let mut text = text.trim_start();
    loop {
        if let Some(rest) = text.strip_prefix("fn ") {
            return Some(rest.trim_start());
        }
        let mut advanced = false;
        for qualifier in ["const ", "unsafe ", "async "] {
            if let Some(rest) = text.strip_prefix(qualifier) {
                text = rest.trim_start();
                advanced = true;
            }
        }
        if let Some(rest) = text.strip_prefix("extern ") {
            text = rest.trim_start();
            if text.starts_with('"') {
                if let Some(close) = text[1..].find('"') {
                    text = text[close + 2..].trim_start();
                }
            }
            advanced = true;
        }
        if !advanced {
            return None;
        }
    }
}

/// A function's name and its signature (everything after the name up to the
/// body or the `;`) from the text after `fn `.
fn fn_signature(after_fn: &str) -> (String, &str) {
    let name = first_word(after_fn);
    let rest = &after_fn[name.len()..];
    let mut depth = 0i32;
    let mut previous = ' ';
    let mut end = rest.len();
    for (offset, c) in rest.char_indices() {
        match c {
            '<' if opens_generics(rest, offset) => depth += 1,
            '(' | '[' => depth += 1,
            '>' if previous == '-' || previous == '=' => {}
            ')' | ']' | '>' => depth -= 1,
            '{' | ';' if depth == 0 => {
                end = offset;
                break;
            }
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        previous = c;
    }
    (name, &rest[..end])
}

/// The parameter list of a signature (the text after the name), past any
/// generic parameters.
fn params_of(signature: &str) -> &str {
    let text = strip_generics_prefix(signature.trim_start());
    let Some(open) = text.find('(') else { return "" };
    let mut depth = 0i32;
    for (offset, c) in text[open..].char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return &text[open + 1..open + offset];
                }
            }
            _ => {}
        }
    }
    ""
}

/// Whether a signature's first parameter is a `self` receiver (`self`,
/// `&self`, `&'a mut self`, `self: Box<Self>`, …).
fn has_receiver(signature: &str) -> bool {
    let Some(first) = split_top(params_of(signature)).into_iter().next() else { return false };
    let mut param = first.trim().trim_start_matches('&').trim_start();
    if let Some(lifetime) = param.strip_prefix('\'') {
        param = lifetime.trim_start_matches(ident_char).trim_start();
    }
    let param = param.strip_prefix("mut ").unwrap_or(param).trim_start();
    param.starts_with("self") && !param[4..].chars().next().is_some_and(ident_char)
}

/// The return type of a signature, without a `where` clause.
fn return_of(signature: &str) -> Option<&str> {
    let text = strip_generics_prefix(signature.trim_start());
    let params = params_of(signature);
    let after = text.find(params).map_or(text, |at| &text[at + params.len()..]);
    let arrow = after.find("->")?;
    let ret = &after[arrow + 2..];
    Some(ret.split(" where ").next().unwrap_or(ret).trim())
}

/// The top-level items of a module body or an `impl` body, attributes
/// included, in order.
pub(crate) fn top_items(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < body.len() {
        let trimmed = body[start..].trim_start();
        if trimmed.is_empty() {
            break;
        }
        let begin = body.len() - trimmed.len();
        let item_start = body.len() - strip_attributes(trimmed).len();
        let end = item_end(body, item_start);
        if end <= item_start {
            start = item_start + trimmed.chars().next().map_or(1, char::len_utf8).max(1);
            continue;
        }
        out.push(body[begin..end].trim());
        start = end;
    }
    out
}

/// The text between the outermost braces of `item`.
fn body_of(item: &str) -> Option<&str> {
    let open = item.find('{')?;
    let close = matching_brace(item, open)?;
    Some(&item[open + 1..close])
}

/// Collapses whitespace around `::`, so `crate ::types` reads as one path.
pub(crate) fn squeeze_paths(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            let mut j = i;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let before_path = j + 1 < chars.len() && chars[j] == ':' && chars[j + 1] == ':';
            let after_path = out.ends_with("::");
            if !before_path && !after_path {
                out.extend(&chars[i..j]);
            }
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// The paths `code` names with a leading `crate::` (the segment after
/// `crate::`), the number of `super::` steps of each `super` path, and
/// whether `crate` appears other than as a path root or in `pub(crate)`
/// (`use crate as x`, `extern crate self as x`).
pub(crate) fn crate_roots(code: &str) -> (BTreeSet<String>, Vec<usize>, bool) {
    let code = squeeze_paths(code);
    let mut roots = BTreeSet::new();
    let mut supers = Vec::new();
    let mut bare = false;
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < code.len() {
        let rest = &code[i..];
        let starts_word = i == 0 || !ident_char(bytes[i - 1] as char);
        let ends_word = |len: usize| !rest[len..].chars().next().is_some_and(ident_char);
        if starts_word && rest.starts_with("crate::") {
            let tail = &rest["crate::".len()..];
            let name: String = tail.chars().take_while(|&c| ident_char(c)).collect();
            if !name.is_empty() {
                roots.insert(name);
            } else if tail.starts_with('{') {
                // `use crate::{a, b}`: every top-level name of the tree.
                if let Some(close) = matching_brace(tail, 0) {
                    for part in split_top(&tail[1..close]) {
                        let name: String = part.trim().chars().take_while(|&c| ident_char(c)).collect();
                        roots.insert(if name.is_empty() { "{…}".to_owned() } else { name });
                    }
                }
            } else {
                bare = true;
            }
            i += "crate::".len();
        } else if starts_word && rest.starts_with("crate") && ends_word("crate".len()) {
            let before = code[..i].trim_end();
            let restricted = (before.ends_with("pub(") || before.ends_with("pub(in"))
                && rest["crate".len()..].trim_start().starts_with(')');
            if !restricted {
                bare = true;
            }
            i += "crate".len();
        } else if starts_word && rest.starts_with("super::") {
            let mut count = 0;
            let mut j = i;
            while code[j..].starts_with("super::") {
                count += 1;
                j += "super::".len();
            }
            supers.push(count);
            i = j;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    (roots, supers, bare)
}

/// The first segments of every path that starts with `root::` in `code`
/// (`clc_ir::plan::x` gives `plan`; a `use root::{a, b}` tree gives
/// each top-level name).
pub(crate) fn path_roots(code: &str, root: &str) -> BTreeSet<String> {
    let code = squeeze_paths(code);
    let prefix = format!("{root}::");
    let mut roots = BTreeSet::new();
    let bytes = code.as_bytes();
    for (at, _) in code.match_indices(&prefix) {
        if at > 0 && ident_char(bytes[at - 1] as char) {
            continue;
        }
        let tail = &code[at + prefix.len()..];
        let name: String = tail.chars().take_while(|&c| ident_char(c)).collect();
        if !name.is_empty() {
            roots.insert(name);
        } else if let Some(close) = tail.starts_with('{').then(|| matching_brace(tail, 0)).flatten() {
            for part in split_top(&tail[1..close]) {
                let name: String = part.trim().chars().take_while(|&c| ident_char(c)).collect();
                roots.insert(if name.is_empty() { "{…}".to_owned() } else { name });
            }
        } else {
            roots.insert("*".to_owned());
        }
    }
    roots
}

/// Every `.rs` file under `dir`, sorted.
pub(crate) fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap_or_else(|error| panic!("list {}: {error}", dir.display())) {
        let path = entry.expect("read source entry").path();
        assert!(!path.is_symlink(), "linked source: {}", path.display());
        if path.is_dir() {
            found.extend(rust_files(&path));
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
    found.sort();
    found
}

/// One type definition of the crate.
pub(crate) struct Def {
    pub(crate) module: String,
    pub(crate) kind: &'static str,
    /// The item text from its keyword on (attributes and visibility removed).
    pub(crate) text: String,
}

/// One `impl` block of the crate.
pub(crate) struct Impl {
    pub(crate) module: String,
    pub(crate) trait_name: Option<String>,
    pub(crate) target: String,
    /// The path written before the target's name (`crate::ir` in
    /// `impl crate::ir::Value`), empty when unqualified.
    pub(crate) target_qualifier: String,
    /// The definitions the target names, resolved where the impl is written
    /// (through aliases and `type` aliases).
    pub(crate) resolved: Vec<(String, String)>,
    pub(crate) header: String,
    pub(crate) body: String,
}

/// The crate's types, free functions, `impl` blocks and module scopes.
pub(crate) struct Index {
    pub(crate) items: BTreeMap<String, Vec<Def>>,
    /// module → local name → (module path, original name) of its `use`s.
    pub(crate) uses: BTreeMap<String, BTreeMap<String, (String, String)>>,
    /// The public free functions: name → (module, signature).
    pub(crate) functions: BTreeMap<String, Vec<(String, String)>>,
    pub(crate) impls: Vec<Impl>,
    pub(crate) modules: BTreeSet<String>,
}

/// Indexes `files`: each `(module path, source)` pair.
pub(crate) fn index(files: &[(String, String)]) -> Index {
    let mut index = Index {
        items: BTreeMap::new(),
        uses: BTreeMap::new(),
        functions: BTreeMap::new(),
        impls: Vec::new(),
        modules: BTreeSet::new(),
    };
    for (module, source) in files {
        let mut prefix = String::new();
        for segment in module.split("::") {
            if !prefix.is_empty() {
                prefix.push_str("::");
            }
            prefix.push_str(segment);
            index.modules.insert(prefix.clone());
        }
        let code = without_test_items(&strip(source));
        index_module(&mut index, module, &code);
    }
    let mut impls = std::mem::take(&mut index.impls);
    for found in &mut impls {
        found.resolved = resolve_through_aliases(&index, &found.module, &found.target_qualifier, &found.target);
    }
    index.impls = impls;
    index
}

/// Records the names `code`'s top-level `use` items bring into `module`.
fn collect_uses(module: &str, code: &str, uses: &mut BTreeMap<String, (String, String)>) {
    for item in top_items(code) {
        let (_, rest) = visibility(strip_attributes(item));
        let Some(tree) = rest.strip_prefix("use").filter(|tail| tail.starts_with(char::is_whitespace)) else { continue };
        for (segments, local) in flatten_use(tree) {
            if local == "*" {
                continue;
            }
            if let Some(full) = rooted(&segments, module) {
                if let Some((original, path)) = full.split_last() {
                    uses.entry(local).or_insert_with(|| (path.join("::"), original.clone()));
                }
            }
        }
    }
}

/// Resolves a type path in `module`, following `type` aliases to what they
/// name.
fn resolve_through_aliases(index: &Index, module: &str, qualifier: &str, name: &str) -> Vec<(String, String)> {
    let target = |module: &str, qualifier: &str, name: &str| {
        let resolved = resolve_path(index, module, qualifier, name);
        if resolved.is_empty() {
            vec![(qualifier.to_owned(), name.to_owned())]
        } else {
            resolved
        }
    };
    let mut found = target(module, qualifier, name);
    for _ in 0..4 {
        let mut next = Vec::new();
        let mut followed = false;
        for (defined, original) in &found {
            let alias = index.items.get(original).and_then(|defs| defs.iter().find(|def| def.module == *defined && def.kind == "type"));
            match alias.and_then(|def| def.text.split_once('=').map(|(_, aliased)| (def, aliased))) {
                Some((def, aliased)) => {
                    followed = true;
                    for (q, n) in type_paths(aliased).into_iter().take(1) {
                        next.extend(target(&def.module, &q, &n));
                    }
                }
                None => next.push((defined.clone(), original.clone())),
            }
        }
        found = next;
        if !followed {
            break;
        }
    }
    found
}

fn index_module(index: &mut Index, module: &str, body: &str) {
    // Each inline module has its own import scope, just like a file module.
    collect_uses(module, body, index.uses.entry(module.to_owned()).or_default());
    for item in top_items(body) {
        let (vis, rest) = visibility(strip_attributes(item));
        let word = first_word(rest);
        match word.as_str() {
            "mod" => {
                let name = first_word(&rest["mod".len()..]);
                if let Some(inner) = body_of(rest).filter(|_| rest.find('{') < rest.find(';').or(Some(usize::MAX))) {
                    let path = format!("{module}::{name}");
                    index.modules.insert(path.clone());
                    index_module(index, &path, inner);
                }
            }
            "struct" | "enum" | "union" | "type" | "trait" => {
                let name = first_word(&rest[word.len()..]);
                let kind = match word.as_str() {
                    "struct" => "struct",
                    "enum" => "enum",
                    "union" => "struct",
                    "type" => "type",
                    _ => "trait",
                };
                if !name.is_empty() {
                    index.items.entry(name).or_default().push(Def { module: module.to_owned(), kind, text: rest.to_owned() });
                }
            }
            "impl" | "unsafe" if rest.trim_start_matches("unsafe").trim_start().starts_with("impl") => {
                if let Some(found) = parse_impl(module, rest) {
                    index.impls.push(found);
                }
            }
            _ => {
                if let Some(after) = fn_rest(rest).filter(|_| vis == Vis::Public) {
                    let (name, signature) = fn_signature(after);
                    index.functions.entry(name).or_default().push((module.to_owned(), signature.to_owned()));
                }
            }
        }
    }
}

/// Reads an `impl` item: its trait (when a trait impl), its target's base
/// name, its header and its body.
fn parse_impl(module: &str, item: &str) -> Option<Impl> {
    let after = item.trim_start().trim_start_matches("unsafe").trim_start().strip_prefix("impl")?;
    if after.chars().next().is_some_and(ident_char) {
        return None;
    }
    let open = after.find('{')?;
    let header = strip_generics_prefix(after[..open].trim());
    let header = header.split(" where ").next().unwrap_or(header).trim();
    let (trait_name, target_text) = match header.split_once(" for ") {
        Some((trait_part, target)) => (Some(base_name(trait_part)), target),
        None => (None, header),
    };
    let target = base_name(target_text);
    let target_qualifier = type_paths(target_text)
        .into_iter()
        .find(|(_, name)| *name == target)
        .map(|(qualifier, _)| qualifier)
        .unwrap_or_default();
    let close = matching_brace(after, open)?;
    Some(Impl {
        module: module.to_owned(),
        trait_name,
        target,
        target_qualifier,
        resolved: Vec::new(),
        header: header.to_owned(),
        body: after[open + 1..close].to_owned(),
    })
}

/// `impl<T: X> Name<T>` → `Name<T>`: drops a leading generic list.
fn strip_generics_prefix(header: &str) -> &str {
    let header = header.trim_start();
    if !header.starts_with('<') {
        return header;
    }
    let mut depth = 0;
    let mut previous = ' ';
    for (offset, c) in header.char_indices() {
        match c {
            '<' => depth += 1,
            '>' if previous == '-' => {}
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return header[offset + 1..].trim_start();
                }
            }
            _ => {}
        }
        previous = c;
    }
    header
}

/// The last path segment of a type, without generics or references:
/// `&a::b::Name<'x, T>` → `Name`.
fn base_name(text: &str) -> String {
    let text = text.trim().trim_start_matches('&').trim_start_matches("mut ").trim();
    let without_generics = text.split('<').next().unwrap_or(text);
    let last = without_generics.rsplit("::").next().unwrap_or(without_generics);
    last.trim().to_owned()
}

/// Splits `body` at top-level commas (outside brackets, braces, parens and
/// generics; the `>` of `->` and `=>` closes nothing).
fn split_top(body: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut previous = ' ';
    for (offset, c) in body.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            '>' if previous == '-' || previous == '=' => {}
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&body[start..offset]);
                start = offset + 1;
            }
            _ => {}
        }
        previous = c;
    }
    parts.push(&body[start..]);
    parts.into_iter().filter(|part| !part.trim().is_empty()).collect()
}

/// Every name a `use` tree brings into scope: (full path segments, local
/// name). `a::{self, B as C}` gives (`a`, `a`) and (`a::B`, `C`); a glob
/// gives (`a::*`, `*`).
pub(crate) fn flatten_use(tree: &str) -> Vec<(Vec<String>, String)> {
    let tree: String = squeeze_paths(tree).trim().trim_end_matches(';').trim().to_owned();
    let mut out = Vec::new();
    flatten_into(&tree, &[], &mut out);
    out
}

fn flatten_into(tree: &str, prefix: &[String], out: &mut Vec<(Vec<String>, String)>) {
    let tree = tree.trim();
    if let Some(open) = tree.find('{') {
        let head = tree[..open].trim().trim_end_matches("::");
        let mut base = prefix.to_vec();
        base.extend(head.split("::").filter(|segment| !segment.is_empty()).map(str::to_owned));
        let close = tree.rfind('}').unwrap_or(tree.len());
        for part in split_top(&tree[open + 1..close]) {
            flatten_into(part, &base, out);
        }
        return;
    }
    let (path, alias) = match tree.split_once(" as ") {
        Some((path, alias)) => (path.trim(), Some(alias.trim().to_owned())),
        None => (tree, None),
    };
    let mut segments = prefix.to_vec();
    for segment in path.split("::").filter(|segment| !segment.is_empty()) {
        if segment == "self" && !segments.is_empty() {
            continue;
        }
        segments.push(segment.to_owned());
    }
    let local = alias.unwrap_or_else(|| segments.last().cloned().unwrap_or_default());
    out.push((segments, local));
}

/// Resolves a `crate::`, `super::` or `self::` path written in `module` to a
/// crate-rooted module path; other roots (std, an extern crate) give `None`.
fn rooted(segments: &[String], module: &str) -> Option<Vec<String>> {
    let mut base: Vec<String> = module.split("::").filter(|s| !s.is_empty()).map(str::to_owned).collect();
    let mut rest = segments;
    match rest.first().map(String::as_str) {
        Some("crate") => {
            base.clear();
            rest = &rest[1..];
        }
        Some("super") => {
            while rest.first().map(String::as_str) == Some("super") {
                base.pop();
                rest = &rest[1..];
            }
        }
        Some("self") => rest = &rest[1..],
        _ => return None,
    }
    base.extend(rest.iter().cloned());
    Some(base)
}

/// The type paths a piece of signature or field text names: (qualifier,
/// name) for every path whose last segment is capitalized.
pub(crate) fn type_paths(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = squeeze_paths(text).chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let lifetime = i > 0 && chars[i - 1] == '\'';
        if !ident_char(chars[i]) || (i > 0 && ident_char(chars[i - 1])) || lifetime {
            i += 1;
            continue;
        }
        let mut segments = Vec::new();
        loop {
            let mut segment = String::new();
            while i < chars.len() && ident_char(chars[i]) {
                segment.push(chars[i]);
                i += 1;
            }
            segments.push(segment);
            if i + 2 < chars.len() && chars[i] == ':' && chars[i + 1] == ':' && ident_char(chars[i + 2]) {
                i += 2;
                continue;
            }
            break;
        }
        let name = segments.pop().unwrap_or_default();
        if !name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            out.push((segments.join("::"), name));
        }
    }
    out
}

/// The ways `code` pulls in text no check reads: `include!` and a `path`
/// attribute (`#[path = …]`, `#[cfg_attr(…, path = …)]`).
pub(crate) fn hidden_sources(code: &str) -> Vec<String> {
    let squeezed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut found = Vec::new();
    // Keep word boundaries: `return include!(...)` has two tokens.
    for (at, _) in code.match_indices("include") {
        if !code[..at].ends_with(ident_char) && code[at + "include".len()..].trim_start().starts_with('!') {
            found.push("include!".to_owned());
        }
    }
    let mut from = 0;
    while let Some(open) = squeezed[from..].find("#[") {
        let open = from + open;
        let close = squeezed[open..].find(']').map_or(squeezed.len(), |c| open + c);
        let attribute = &squeezed[open..close];
        if attribute.starts_with("#[path=") || attribute.contains(",path=") || attribute.contains("(path=") {
            found.push("#[path]".to_owned());
        }
        from = close.max(open + 2);
    }
    found
}

/// Expands an explicit root or an imported item or module before definitions
/// are looked up.
fn expanded_path(index: &Index, module: &str, qualifier: &str, name: &str) -> Option<(String, String)> {
    let imported = |local: &str| index.uses.get(module).and_then(|uses| uses.get(local));
    if qualifier.is_empty() {
        return imported(name).cloned();
    }
    let segments: Vec<String> = qualifier.split("::").filter(|s| !s.is_empty()).map(str::to_owned).collect();
    let path = rooted(&segments, module).or_else(|| {
        let (path, original) = imported(segments.first()?)?;
        let mut full: Vec<String> = path.split("::").filter(|s| !s.is_empty()).map(str::to_owned).collect();
        full.push(original.clone());
        full.extend(segments[1..].iter().cloned());
        Some(full)
    })?;
    Some((path.join("::"), name.to_owned()))
}

/// The definitions (module, name) a type path written in module `module`
/// names: through its `use` trees, then the module itself,
/// then its top-level module; a qualified path through its root, an
/// imported module, or the module. A std type names none.
fn resolve_path(index: &Index, module: &str, qualifier: &str, name: &str) -> Vec<(String, String)> {
    let expanded = expanded_path(index, module, qualifier, name);
    if qualifier.is_empty() {
        if let Some((path, original)) = expanded {
            let found = defined_in(index, &original, Some(&path));
            if !found.is_empty() {
                return found;
            }
        }
        let defs = index.items.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let top = module.split("::").next().unwrap_or(module);
        let same: Vec<(String, String)> =
            defs.iter().filter(|def| def.module == *module).map(|def| (def.module.clone(), name.to_owned())).collect();
        if !same.is_empty() {
            return same;
        }
        let near: Vec<(String, String)> = defs
            .iter()
            .filter(|def| def.module.split("::").next() == Some(top))
            .map(|def| (def.module.clone(), name.to_owned()))
            .collect();
        if !near.is_empty() {
            return near;
        }
        return defined_in(index, name, None);
    }
    // A qualified path: rooted, through an imported module, or
    // relative to the module.
    let path = expanded.map(|(path, _)| path).unwrap_or_else(|| format!("{module}::{qualifier}"));
    let found = defined_in(index, name, Some(&path));
    if found.is_empty() {
        defined_in(index, name, Some(qualifier))
    } else {
        found
    }
}

/// The definitions of type `name`, inside module `within` (or a child of it)
/// when given; every definition when nothing matches.
fn defined_in(index: &Index, name: &str, within: Option<&str>) -> Vec<(String, String)> {
    let defs = index.items.get(name).map(Vec::as_slice).unwrap_or(&[]);
    if let Some(within) = within {
        let found: Vec<(String, String)> = defs
            .iter()
            .filter(|def| def.module == within || def.module.starts_with(&format!("{within}::")))
            .map(|def| (def.module.clone(), name.to_owned()))
            .collect();
        if !found.is_empty() {
            return found;
        }
        // A path that names no module of the crate (std, an alias of a std
        // type) names no definition.
        if !index.modules.contains(within) {
            return Vec::new();
        }
    }
    defs.iter().map(|def| (def.module.clone(), name.to_owned())).collect()
}
