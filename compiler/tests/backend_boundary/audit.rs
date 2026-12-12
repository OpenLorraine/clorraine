//! A small Rust source scanner for the backend boundary checks.
//!
//! The checks read the compiler's own sources: which paths the emitter names,
//! and which items, fields, methods and variants the facade exposes. The
//! scanner is deliberately simple. It strips comments and literals, skips
//! test-only items, splits a module into its top-level items, and recognizes
//! the item forms the compiler uses; it is not a Rust parser.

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
/// (`clc_front::backend::x` gives `backend`; a `use root::{a, b}` tree gives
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

/// One allowlist record line's kind and name (its tag is kept beside it).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Entry {
    pub(crate) kind: String,
    pub(crate) name: String,
}

/// The tags an entry may carry, in the order the items leave the facade:
/// with the drop decisions, with the order and lowering decisions, with the
/// typed printer, or never (kept with the IR).
pub(crate) const TAGS: [&str; 4] = ["drops", "order", "printer", "ir"];

/// The kinds an entry may have.
pub(crate) const KINDS: [&str; 7] = ["view", "raw", "function", "constructor", "method", "variant", "member"];

/// Std traits an item may implement without being listed.
pub(crate) const DERIVABLE: [&str; 10] =
    ["Clone", "Copy", "PartialEq", "Eq", "Hash", "Debug", "Display", "Default", "PartialOrd", "Ord"];

/// Front-end types the facade reaches only through views, never as raw
/// items: the compilation outputs, and the types that decide drops, order or
/// lowering.
pub(crate) const VIEW_ONLY: [&str; 8] = [
    "TypeTable",
    "ConstFolder",
    "Loaded",
    "SemaOutput",
    "OwnershipOutput",
    "SourceMap",
    "Monomorphization",
    "Diagnostics",
];

/// A parsed record: entries with their tags, and the header counts.
pub(crate) struct Record {
    pub(crate) entries: BTreeMap<Entry, String>,
    pub(crate) counts: BTreeMap<(String, String), usize>,
    pub(crate) errors: Vec<String>,
}

/// Parses the record text: `# count <kind> <tag> <n>` header lines and
/// `<kind> <tag> <name>` entry lines; `#` lines are comments.
pub(crate) fn parse_record(text: &str) -> Record {
    let mut record = Record { entries: BTreeMap::new(), counts: BTreeMap::new(), errors: Vec::new() };
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.first() == Some(&"#") {
            if parts.get(1) == Some(&"count") && parts.len() == 5 {
                match parts[4].parse::<usize>() {
                    Ok(n) => {
                        record.counts.insert((parts[2].to_owned(), parts[3].to_owned()), n);
                    }
                    Err(_) => record.errors.push(format!("line {}: bad count", number + 1)),
                }
            }
            continue;
        }
        if parts.len() != 3 || !KINDS.contains(&parts[0]) || !TAGS.contains(&parts[1]) {
            record.errors.push(format!("line {}: expected `<kind> <tag> <name>`: {line}", number + 1));
            continue;
        }
        let entry = Entry { kind: parts[0].to_owned(), name: parts[2].to_owned() };
        if record.entries.insert(entry, parts[1].to_owned()).is_some() {
            record.errors.push(format!("line {}: duplicate entry {}", number + 1, parts[2]));
        }
    }
    record
}

/// The counts per kind and tag of a record's entries.
pub(crate) fn tally(entries: &BTreeMap<Entry, String>) -> BTreeMap<(String, String), usize> {
    let mut counts = BTreeMap::new();
    for (entry, tag) in entries {
        *counts.entry((entry.kind.clone(), tag.clone())).or_insert(0) += 1;
    }
    counts
}

/// One type definition of the front end.
pub(crate) struct Def {
    pub(crate) module: String,
    pub(crate) kind: &'static str,
    /// The item text from its keyword on (attributes and visibility removed).
    pub(crate) text: String,
}

/// One `impl` block of the front end.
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

/// The front end's types, free functions, `impl` blocks and module scopes.
pub(crate) struct Index {
    pub(crate) items: BTreeMap<String, Vec<Def>>,
    /// module → local name → (module path, original name) of its `use`s.
    pub(crate) uses: BTreeMap<String, BTreeMap<String, (String, String)>>,
    /// name → (module, signature).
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
    // The facade is scanned separately. Keep its names even when they have
    // no front-end definition, so an impl through an alias cannot add an
    // accessor outside the facade. View names are unique across the crate.
    let target = |module: &str, qualifier: &str, name: &str| {
        if let Some(import) = expanded_path(index, module, qualifier, name) {
            if import.0.split("::").next() == Some("backend") {
                return vec![import];
            }
        }
        let resolved = resolve_front(index, module, qualifier, name);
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
        let (_, rest) = visibility(strip_attributes(item));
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
                if let Some(after) = fn_rest(rest) {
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

/// Where a piece of exposed type text was written, which decides how its
/// names resolve.
#[derive(Clone, Debug)]
pub(crate) enum Home {
    /// A front-end module.
    Front(String),
    /// A facade module path (`backend`, `backend::types`, …).
    Facade(String),
}

/// One exposure: an entry's signature or field text, where it was written.
struct Exposure {
    exposer: String,
    home: Home,
    text: String,
}

/// The `pub` fields of a struct, the variants (with their fields) of an
/// enum, or the aliased type of a `type` item, as entries under `path`, with
/// the type text each exposes.
fn data_surface(path: &str, def: &Def, out: &mut Vec<Entry>, exposed: &mut Vec<Exposure>) {
    let home = Home::Front(def.module.clone());
    let mut expose = |exposer: String, text: &str| {
        exposed.push(Exposure { exposer, home: home.clone(), text: text.to_owned() });
    };
    let text = def.text.as_str();
    let brace = text.find('{');
    let paren = text.find('(');
    let semi = text.find(';');
    let header_end = header_end(text);
    expose(path.to_owned(), &text[..header_end]);
    match def.kind {
        "struct" => {
            let tuple = paren.is_some_and(|p| brace.is_none_or(|b| p < b) && semi.is_none_or(|s| p < s));
            if tuple {
                let open = paren.unwrap_or(0);
                let close = text.rfind(')').unwrap_or(text.len());
                for (position, field) in split_top(&text[open + 1..close]).into_iter().enumerate() {
                    let (vis, ty) = visibility(strip_attributes(field));
                    if vis == Vis::Public {
                        let name = format!("{path}::{position}");
                        out.push(Entry { kind: "member".into(), name: name.clone() });
                        expose(name, ty);
                    }
                }
            } else if let Some(body) = body_of(text) {
                for field in split_top(body) {
                    let (vis, rest) = visibility(strip_attributes(field));
                    if vis != Vis::Public {
                        continue;
                    }
                    let name = first_word(rest);
                    if let Some((_, ty)) = rest.split_once(':') {
                        let entry = format!("{path}::{name}");
                        out.push(Entry { kind: "member".into(), name: entry.clone() });
                        expose(entry, ty);
                    }
                }
            }
        }
        "enum" => {
            let Some(body) = body_of(text) else { return };
            for variant in split_top(body) {
                let variant = strip_attributes(variant.trim());
                let name = first_word(variant);
                if name.is_empty() {
                    continue;
                }
                let full = format!("{path}::{name}");
                out.push(Entry { kind: "variant".into(), name: full.clone() });
                let payload = variant[name.len()..].trim_start();
                if let Some(fields) = payload.strip_prefix('{') {
                    for field in split_top(fields.trim_end().trim_end_matches('}')) {
                        let field = strip_attributes(field);
                        let field_name = first_word(field);
                        if let Some((_, ty)) = field.split_once(':') {
                            let entry = format!("{full}::{field_name}");
                            out.push(Entry { kind: "member".into(), name: entry.clone() });
                            expose(entry, ty);
                        }
                    }
                } else if payload.starts_with('(') {
                    expose(full, payload);
                }
            }
        }
        "type" => {
            if let Some((_, aliased)) = text.split_once('=') {
                expose(path.to_owned(), aliased);
            }
        }
        _ => {}
    }
}

/// Where a type item's header (name, generics, bounds, defaults) ends: its
/// first `{`, `(`, `;` or `=` outside the generic list.
fn header_end(text: &str) -> usize {
    let mut depth = 0i32;
    let mut previous = ' ';
    for (offset, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' if previous == '-' || previous == '=' => {}
            '>' => depth -= 1,
            '{' | '(' | ';' | '=' if depth == 0 => return offset,
            _ => {}
        }
        previous = c;
    }
    text.len()
}

/// The `pub` methods and associated constants of every inherent `impl` of a
/// type, and its non-derivable trait impls, as `member` entries under
/// `path`, with the signature text each exposes. An impl counts when its
/// target, resolved where the impl is written, is this definition, so a
/// same-named type elsewhere does not lend its methods.
fn impl_surface(path: &str, name: &str, def: &Def, index: &Index, out: &mut Vec<Entry>, exposed: &mut Vec<Exposure>) {
    let key = (def.module.clone(), name.to_owned());
    // Rust also permits an impl to name the same type via its re-export.
    let exported = (path.rsplit_once("::").expect("facade path").0.to_owned(), name.to_owned());
    for found in index.impls.iter().filter(|found| found.resolved.contains(&key) || found.resolved.contains(&exported)) {
        let home = Home::Front(found.module.clone());
        match &found.trait_name {
            Some(trait_name) => {
                if DERIVABLE.contains(&trait_name.as_str()) {
                    continue;
                }
                let entry = format!("{path}::impl-{trait_name}");
                out.push(Entry { kind: "member".into(), name: entry.clone() });
                let mut text = found.header.clone();
                for item in top_items(&found.body) {
                    let item = strip_attributes(item);
                    if let Some(after) = fn_rest(item) {
                        text.push(' ');
                        text.push_str(fn_signature(after).1);
                    } else if let Some(assoc) = item.strip_prefix("type ") {
                        text.push(' ');
                        text.push_str(assoc);
                    }
                }
                exposed.push(Exposure { exposer: entry, home, text });
            }
            None => {
                for item in top_items(&found.body) {
                    let (vis, rest) = visibility(strip_attributes(item));
                    if vis != Vis::Public {
                        continue;
                    }
                    if let Some(after) = fn_rest(rest) {
                        let (method, signature) = fn_signature(after);
                        let entry = format!("{path}::{method}");
                        out.push(Entry { kind: "member".into(), name: entry.clone() });
                        exposed.push(Exposure { exposer: entry, home: home.clone(), text: signature.to_owned() });
                    } else if let Some(constant) = rest.strip_prefix("const ") {
                        let constant_name = first_word(constant);
                        let entry = format!("{path}::{constant_name}");
                        out.push(Entry { kind: "member".into(), name: entry.clone() });
                        let ty = constant.split_once(':').map_or("", |(_, ty)| ty);
                        exposed.push(Exposure { exposer: entry, home: home.clone(), text: ty.to_owned() });
                    }
                }
            }
        }
    }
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

/// The module and original name `code` (the code of `module`) imports
/// `local` from through a `use crate::…`, `use super::…` or `use self::…`.
pub(crate) fn imported_from(code: &str, module: &str, local: &str) -> Option<(String, String)> {
    for item in top_items(code) {
        let (_, rest) = visibility(strip_attributes(item));
        let Some(tree) = rest.strip_prefix("use ") else { continue };
        for (segments, name) in flatten_use(tree) {
            if name != local {
                continue;
            }
            if let Some(full) = rooted(&segments, module) {
                if let Some((original, path)) = full.split_last() {
                    return Some((path.join("::"), original.clone()));
                }
            }
        }
    }
    None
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

/// The arguments of the first generic list in `text` (`Name<'a, T>` →
/// `'a`, `T`), or none.
fn generic_args(text: &str) -> Vec<&str> {
    let Some(open) = text.find('<') else { return Vec::new() };
    let mut depth = 0i32;
    let mut previous = ' ';
    for (offset, c) in text[open..].char_indices() {
        match c {
            '<' => depth += 1,
            '>' if previous == '-' || previous == '=' => {}
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return split_top(&text[open + 1..open + offset]);
                }
            }
            _ => {}
        }
        previous = c;
    }
    Vec::new()
}

fn lifetimes_only(args: &[&str]) -> bool {
    args.iter().all(|arg| arg.trim().starts_with('\''))
}

/// Whether a parameter type is a plain reference to a view-only output
/// (`&'a TypeTable`, `&mut Diagnostics`): what a constructor may take.
fn view_only_reference(ty: &str) -> bool {
    let Some(mut rest) = ty.trim().strip_prefix('&') else { return false };
    rest = rest.trim_start();
    if let Some(lifetime) = rest.strip_prefix('\'') {
        rest = lifetime.trim_start_matches(ident_char).trim_start();
    }
    let rest = rest.strip_prefix("mut ").unwrap_or(rest).trim();
    rest.chars().all(|c| ident_char(c) || c == ':') && VIEW_ONLY.contains(&base_name(rest).as_str())
}

/// The facade as scanned: views, their impls, functions, re-exports, and
/// rule violations.
#[derive(Default)]
struct FacadeScan {
    /// (facade module path, name, item text) of every `pub struct`.
    views: Vec<(String, String, String)>,
    /// (facade module path, item text) of every `impl`.
    impls: Vec<(String, String)>,
    /// (facade module path, name, signature) of every `pub fn`.
    functions: Vec<(String, String, String)>,
    /// (facade module path, use tree) of every `pub use`.
    reexports: Vec<(String, String)>,
    /// (facade module path, use tree) of every private `use`.
    uses: Vec<(String, String)>,
    /// The number of inline public modules scanned.
    modules: usize,
    errors: Vec<String>,
}

fn scan_facade(body: &str, path: &str, scan: &mut FacadeScan) {
    for item in top_items(body) {
        let (vis, rest) = visibility(strip_attributes(item));
        let word = first_word(rest);
        if word == "mod" {
            let name = first_word(&rest["mod".len()..]);
            let inline = rest.find('{').is_some_and(|brace| rest.find(';').is_none_or(|semi| brace < semi));
            match (inline, vis) {
                (true, Vis::Public) => {
                    scan.modules += 1;
                    if let Some(inner) = body_of(rest) {
                        scan_facade(inner, &format!("{path}::{name}"), scan);
                    }
                }
                (true, _) => scan.errors.push(format!("facade module {path}::{name} is not public, so it is not scanned")),
                (false, _) => scan.errors.push(format!("facade module {path}::{name} in its own file is not scanned")),
            }
            continue;
        }
        if rest.trim_start_matches("unsafe").trim_start().starts_with("impl") && (word == "impl" || word == "unsafe") {
            scan.impls.push((path.to_owned(), rest.to_owned()));
            continue;
        }
        if vis == Vis::Private {
            if let Some(tree) = rest.strip_prefix("use ") {
                if flatten_use(tree).iter().any(|(segments, local)| segments.last() != Some(local)) {
                    scan.errors.push(format!("a facade `use` in {path} renames an item"));
                }
                scan.uses.push((path.to_owned(), tree.to_owned()));
            } else if fn_rest(rest).is_none() {
                let shown: String = rest.chars().take(40).collect();
                scan.errors.push(format!("unsupported private facade item in {path}: `{shown}` (only `use` and `fn`)"));
            }
            continue;
        }
        if let Some(tree) = rest.strip_prefix("use ") {
            scan.reexports.push((path.to_owned(), tree.to_owned()));
        } else if word == "struct" {
            let name = first_word(&rest["struct".len()..]);
            scan.views.push((path.to_owned(), name, rest.to_owned()));
        } else if let Some(after) = fn_rest(rest) {
            let (name, signature) = fn_signature(after);
            scan.functions.push((path.to_owned(), name, signature.to_owned()));
        } else {
            scan.errors.push(format!("unsupported facade item in {path}: `{word}` (only views, functions, re-exports and modules)"));
        }
    }
}

/// Counts the facade's `struct` keywords and its item-position `impl`
/// keywords (not `impl Trait` in a type), and lists the keywords that define
/// other types or macros, wherever they appear.
fn keyword_census(code: &str) -> (usize, usize, usize, Vec<String>) {
    let (mut structs, mut impls, mut mods) = (0, 0, 0);
    let mut banned = Vec::new();
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < code.len() {
        let starts = i == 0 || !ident_char(bytes[i - 1] as char);
        let word: String = if starts { code[i..].chars().take_while(|&c| ident_char(c)).collect() } else { String::new() };
        if word.is_empty() {
            i += code[i..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let before = code[..i].trim_end();
        match word.as_str() {
            "struct" => structs += 1,
            "impl" => {
                let item_position = before.is_empty()
                    || before.ends_with(['{', '}', ';', ']'])
                    || (before.ends_with("unsafe") && !before[..before.len() - 6].ends_with(|c: char| ident_char(c)));
                if item_position {
                    impls += 1;
                }
            }
            "mod" => mods += 1,
            "enum" | "trait" | "union" | "macro_rules" => banned.push(word.clone()),
            _ => {}
        }
        i += word.len();
    }
    banned.extend(hidden_sources(code));
    (structs, impls, mods, banned)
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

/// A facade re-export: where the item is defined.
#[derive(Clone)]
struct Origin {
    module: String,
    name: String,
}

/// What the facade derives: its entries, the exposures between them, and
/// rule violations.
pub(crate) struct Derived {
    pub(crate) entries: BTreeSet<Entry>,
    /// (exposing entry, exposed raw item entry).
    pub(crate) exposures: BTreeSet<(String, String)>,
    pub(crate) errors: Vec<String>,
}

/// Derives the allowlist entries of a facade from its sources, using `index`
/// for the front-end items it re-exports.
pub(crate) fn derive(facade: &[String], index: &Index) -> Derived {
    let code: String = facade.iter().map(|source| without_test_items(&strip(source))).collect::<Vec<_>>().join("\n");
    let mut scan = FacadeScan::default();
    scan_facade(&code, "backend", &mut scan);
    let mut errors = std::mem::take(&mut scan.errors);
    // Every type and impl the facade defines must be one the scan read: no
    // impl or type hides in a function body or an anonymous `const` block.
    let (structs, impls, mods, banned) = keyword_census(&code);
    if mods != scan.modules {
        errors.push(format!("{mods} modules in the facade but {} were scanned", scan.modules));
    }
    if structs != scan.views.len() {
        errors.push(format!("{structs} structs in the facade but {} views were scanned", scan.views.len()));
    }
    if impls != scan.impls.len() {
        errors.push(format!("{impls} impls in the facade but {} were scanned", scan.impls.len()));
    }
    for word in banned {
        errors.push(format!("`{word}` in the facade: it may define only views, functions, re-exports and inline modules"));
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut exposed: Vec<Exposure> = Vec::new();
    let views: BTreeMap<String, String> =
        scan.views.iter().map(|(path, name, _)| (name.clone(), format!("{path}::{name}"))).collect();

    // Views: private fields only, and no trait impls but derivable ones.
    let mut view_names = BTreeSet::new();
    for (path, name, text) in &scan.views {
        entries.push(Entry { kind: "view".into(), name: format!("{path}::{name}") });
        if index.items.contains_key(name) {
            errors.push(format!("view {name} shares its name with a front-end type"));
        }
        if !view_names.insert(name.clone()) {
            errors.push(format!("two views are named {name}"));
        }
        let after = &text["struct".len()..];
        let header = &after[..header_end(after)];
        let open = Some(header.len()).filter(|&at| after[at..].starts_with(['(', '{']));
        if header.contains(" where ") || header.trim_end().ends_with("where") {
            errors.push(format!("view {name} has a where clause"));
        }
        if header.contains('<') && generic_args(header).is_empty() {
            errors.push(format!("view {name} has an unclosed generic list"));
        }
        if !lifetimes_only(&generic_args(header)) {
            errors.push(format!("view {name} has a generic parameter other than a lifetime"));
        }
        if let Some(open) = open {
            let close = if after[open..].starts_with('(') { after.rfind(')') } else { matching_brace(after, open) };
            for field in split_top(&after[open + 1..close.unwrap_or(after.len())]) {
                if visibility(strip_attributes(field)).0 != Vis::Private {
                    errors.push(format!("view {name} has a non-private field"));
                }
            }
        }
    }
    for found in &index.impls {
        for (_, name) in &found.resolved {
            if views.contains_key(name) {
                errors.push(format!("impl for view {name} outside the facade in {}", found.module));
            }
        }
    }
    for (path, text) in &scan.impls {
        let Some(found) = parse_impl(path, text) else { continue };
        let Some(view) = views.get(&found.target) else {
            errors.push(format!("impl for {} in the facade, which is not a view", found.target));
            continue;
        };
        let impl_generics = text.trim_start().trim_start_matches("unsafe").trim_start().strip_prefix("impl").unwrap_or("");
        let impl_generics = if impl_generics.trim_start().starts_with('<') { generic_args(impl_generics) } else { Vec::new() };
        let target_text = found.header.rsplit(" for ").next().unwrap_or(&found.header);
        if !lifetimes_only(&impl_generics) || !lifetimes_only(&generic_args(target_text)) {
            errors.push(format!("impl for view {} has a generic parameter other than a lifetime", found.target));
        }
        if let Some(trait_name) = &found.trait_name {
            if !DERIVABLE.contains(&trait_name.as_str()) {
                errors.push(format!("trait impl {trait_name} for view {}", found.target));
            }
            continue;
        }
        for item in top_items(&found.body) {
            let (vis, rest) = visibility(strip_attributes(item));
            let Some(after) = fn_rest(rest) else {
                let shown: String = rest.chars().take(40).collect();
                errors.push(format!("unsupported item in impl {}: `{shown}` (only functions)", found.target));
                continue;
            };
            if vis == Vis::Private {
                continue;
            }
            let (method, signature) = fn_signature(after);
            let name = format!("{view}::{method}");
            if has_receiver(signature) {
                entries.push(Entry { kind: "method".into(), name: name.clone() });
                exposed.push(Exposure { exposer: name, home: Home::Facade(path.clone()), text: signature.to_owned() });
            } else {
                // A constructor returns exactly its view. A plain reference
                // to a view-only output (what the driver holds) exposes
                // nothing; every other parameter is an exposure, since a
                // callback or a view parameter hands the backend its type.
                let returned = return_of(signature).unwrap_or("").trim();
                let own_view = base_name(returned) == found.target
                    && !returned.starts_with('&')
                    && lifetimes_only(&generic_args(returned));
                if returned != "Self" && !own_view {
                    errors.push(format!("{name} has no receiver and does not return its view"));
                }
                let params = params_of(signature);
                let (head, tail) = signature.split_once(params).unwrap_or((signature, ""));
                let mut text = head.to_owned();
                for param in split_top(params) {
                    let ty = param.split_once(':').map_or(param, |(_, ty)| ty);
                    if !view_only_reference(ty) {
                        text.push(' ');
                        text.push_str(ty);
                    }
                }
                text.push(' ');
                text.push_str(tail);
                exposed.push(Exposure { exposer: name.clone(), home: Home::Facade(path.clone()), text });
                entries.push(Entry { kind: "constructor".into(), name });
            }
        }
    }

    // Functions the facade defines.
    for (path, name, signature) in &scan.functions {
        let entry = format!("{path}::{name}");
        entries.push(Entry { kind: "function".into(), name: entry.clone() });
        exposed.push(Exposure { exposer: entry, home: Home::Facade(path.clone()), text: signature.clone() });
    }

    // Re-exports: raw items and front-end functions, one by one.
    let mut reexported: BTreeMap<(String, String), Origin> = BTreeMap::new();
    let mut listed: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut origins_seen: BTreeMap<(String, String, &'static str), String> = BTreeMap::new();
    for (path, tree) in &scan.reexports {
        for (segments, local) in flatten_use(tree) {
            let written = segments.join("::");
            if segments.last().is_some_and(|last| last == "*") {
                errors.push(format!("glob re-export: {written}"));
                continue;
            }
            if segments.first().map(String::as_str) != Some("crate") || segments.len() < 3 {
                if segments.first().map(String::as_str) == Some("crate") && index.modules.contains(&segments[1..].join("::")) {
                    errors.push(format!("module re-export: {written}"));
                } else {
                    errors.push(format!("re-export outside the crate: {written}"));
                }
                continue;
            }
            let name = segments[segments.len() - 1].clone();
            if local != name {
                errors.push(format!("re-export must name one item directly: {written} as {local}"));
                continue;
            }
            let module = segments[1..segments.len() - 1].join("::");
            let full = segments[1..].join("::");
            if index.modules.contains(&full) {
                errors.push(format!("module re-export: {written}"));
                continue;
            }
            let in_module = |candidate: &str| candidate == module || candidate.starts_with(&format!("{module}::"));
            let entry = format!("{path}::{name}");
            let type_def = index.items.get(&name).and_then(|defs| {
                defs.iter().find(|def| def.module == module).or_else(|| defs.iter().find(|def| in_module(&def.module)))
            });
            if let Some(def) = type_def {
                if def.kind == "trait" {
                    errors.push(format!("{written} is a trait; the facade re-exports data items and functions only"));
                }
                if VIEW_ONLY.contains(&name.as_str()) {
                    errors.push(format!("{name} must be reached through a view, not re-exported"));
                }
                if let Some(first) = origins_seen.insert((def.module.clone(), name.clone(), "type"), entry.clone()) {
                    errors.push(format!("{}::{name} is re-exported twice: {first} and {entry}", def.module));
                }
                entries.push(Entry { kind: "raw".into(), name: entry.clone() });
                listed.insert((def.module.clone(), name.clone()), entry.clone());
                reexported.insert((path.clone(), name.clone()), Origin { module: def.module.clone(), name: name.clone() });
                let mut members = Vec::new();
                data_surface(&entry, def, &mut members, &mut exposed);
                impl_surface(&entry, &name, def, index, &mut members, &mut exposed);
                members.sort();
                members.dedup();
                entries.extend(members);
                continue;
            }
            let function = index.functions.get(&name).and_then(|defs| defs.iter().find(|(candidate, _)| in_module(candidate)));
            if let Some((defined, signature)) = function {
                if let Some(first) = origins_seen.insert((defined.clone(), name.clone(), "fn"), entry.clone()) {
                    errors.push(format!("{defined}::{name} is re-exported twice: {first} and {entry}"));
                }
                entries.push(Entry { kind: "function".into(), name: entry.clone() });
                exposed.push(Exposure { exposer: entry, home: Home::Front(defined.clone()), text: signature.clone() });
                continue;
            }
            errors.push(format!("re-export names no front-end item: {written}"));
        }
    }

    // Every name derived once.
    let mut seen = BTreeSet::new();
    for entry in &entries {
        if !seen.insert(entry.clone()) {
            errors.push(format!("derived twice: {} {}", entry.kind, entry.name));
        }
    }

    // Every front-end type the facade exposes must itself be listed.
    let mut exposures = BTreeSet::new();
    let mut missing = BTreeSet::new();
    for exposure in &exposed {
        for (qualifier, name) in type_paths(&exposure.text) {
            let local = matches!(qualifier.as_str(), "" | "self" | "super" | "backend" | "crate::backend");
            let facade_module = match &exposure.home {
                Home::Facade(path) => Some(path),
                Home::Front(_) => None,
            };
            let shadowed = facade_module.is_some_and(|path| qualifier.is_empty() && facade_use(&scan, path, &name).is_some());
            if let (Some(_), Some(view), true, false) = (facade_module, views.get(&name), local, shadowed) {
                exposures.insert((exposure.exposer.clone(), view.clone()));
                continue;
            }
            let found = resolve(index, &scan, &reexported, &views, &exposure.home, &qualifier, &name);
            for (module, original) in found {
                match listed.get(&(module.clone(), original.clone())) {
                    Some(entry) => {
                        exposures.insert((exposure.exposer.clone(), entry.clone()));
                    }
                    None => {
                        missing.insert(format!("{module}::{original}"));
                    }
                }
            }
        }
    }
    for path in missing {
        errors.push(format!("exposed front-end type {path} is not a facade item"));
    }
    Derived { entries: seen, exposures, errors }
}

/// The front-end definitions (module, name) a type path written in `home`
/// names. A facade-defined type (every one is a view) or a std type names
/// none.
fn resolve(
    index: &Index,
    scan: &FacadeScan,
    reexported: &BTreeMap<(String, String), Origin>,
    views: &BTreeMap<String, String>,
    home: &Home,
    qualifier: &str,
    name: &str,
) -> Vec<(String, String)> {
    let segments: Vec<String> = qualifier.split("::").filter(|s| !s.is_empty()).map(str::to_owned).collect();
    match home {
        Home::Facade(path) => {
            // A facade path (`types::Ty`, `super::ast::Expr`, a private
            // `use super::…`) names a re-export; `crate::<front>::…` names
            // the front end directly.
            let mut target = segments.clone();
            if segments.is_empty() {
                if let Some(used) = facade_use(scan, path, name) {
                    target = used;
                    target.pop();
                } else if views.contains_key(name) {
                    return Vec::new();
                } else if let Some(origin) = reexported.get(&(path.clone(), name.to_owned())) {
                    return vec![(origin.module.clone(), origin.name.clone())];
                } else {
                    return front_named(index, name, None);
                }
            }
            let facade_path = match target.first().map(String::as_str) {
                Some("crate") if target.get(1).map(String::as_str) == Some("backend") => Some(target[1..].to_vec()),
                Some("crate") => return front_named(index, name, Some(&target[1..].join("::"))),
                Some("super") | Some("self") => rooted(&target, path),
                Some("backend") => Some(target.clone()),
                _ => {
                    let mut relative: Vec<String> = path.split("::").map(str::to_owned).collect();
                    relative.extend(target.iter().cloned());
                    Some(relative)
                }
            };
            if let Some(facade_path) = facade_path {
                if let Some(origin) = reexported.get(&(facade_path.join("::"), name.to_owned())) {
                    return vec![(origin.module.clone(), origin.name.clone())];
                }
            }
            front_named(index, name, None)
        }
        Home::Front(module) => resolve_front(index, module, qualifier, name),
    }
}

/// Expand an explicit root or an imported item or module before looking up
/// definitions. A facade path must retain its spelling even though its
/// definitions are not part of the front-end index.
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

/// The front-end definitions (module, name) a type path written in front
/// module `module` names: through its `use` trees, then the module itself,
/// then its top-level module; a qualified path through its root, an
/// imported module, or the module. A std type names none.
fn resolve_front(index: &Index, module: &str, qualifier: &str, name: &str) -> Vec<(String, String)> {
    let expanded = expanded_path(index, module, qualifier, name);
    if qualifier.is_empty() {
        if let Some((path, original)) = expanded {
            let found = front_named(index, &original, Some(&path));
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
        return front_named(index, name, None);
    }
    // A qualified path: rooted, through an imported module, or
    // relative to the module.
    let path = expanded.map(|(path, _)| path).unwrap_or_else(|| format!("{module}::{qualifier}"));
    let found = front_named(index, name, Some(&path));
    if found.is_empty() {
        front_named(index, name, Some(qualifier))
    } else {
        found
    }
}

/// The path a private `use` in facade module `path` imports `name` from.
fn facade_use(scan: &FacadeScan, path: &str, name: &str) -> Option<Vec<String>> {
    scan.uses
        .iter()
        .filter(|(use_path, _)| use_path == path)
        .flat_map(|(_, tree)| flatten_use(tree))
        .find(|(_, local)| local == name)
        .map(|(used, _)| used)
}

/// The definitions of type `name`, inside module `within` (or a child of it)
/// when given; every definition when nothing matches.
fn front_named(index: &Index, name: &str, within: Option<&str>) -> Vec<(String, String)> {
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
        // A path that names no front-end module (std, an alias of a std
        // type) names no definition.
        if !index.modules.contains(within) {
            return Vec::new();
        }
    }
    defs.iter().map(|def| (def.module.clone(), name.to_owned())).collect()
}

/// Checks a facade against its record: every derived name listed and every
/// listed name derived, valid tags and counts, and no entry exposing an item
/// that leaves the facade before it does.
pub(crate) fn check_facade(facade: &[String], index: &Index, record_text: &str) -> Vec<String> {
    let derived = derive(facade, index);
    let mut errors = derived.errors;
    let record = parse_record(record_text);
    errors.extend(record.errors.iter().cloned());
    let listed: BTreeSet<Entry> = record.entries.keys().cloned().collect();
    for missing in derived.entries.difference(&listed) {
        errors.push(format!("not in the record: {} {}", missing.kind, missing.name));
    }
    for extra in listed.difference(&derived.entries) {
        errors.push(format!("record entry names no facade item: {} {}", extra.kind, extra.name));
    }
    let actual = tally(&record.entries);
    if actual != record.counts {
        errors.push(format!("record counts {:?} do not match its entries {:?}", record.counts, actual));
    }
    let tags: BTreeMap<&str, &str> = record.entries.iter().map(|(entry, tag)| (entry.name.as_str(), tag.as_str())).collect();
    let rank = |tag: &str| TAGS.iter().position(|known| *known == tag).unwrap_or(TAGS.len());
    for (entry, tag) in &record.entries {
        if !matches!(entry.kind.as_str(), "method" | "constructor") {
            continue;
        }
        let Some((view, _)) = entry.name.rsplit_once("::") else { continue };
        if let Some(view_tag) = tags.get(view) {
            if rank(tag) > rank(view_tag) {
                errors.push(format!("{} ({tag}) outlives its view {view} ({view_tag})", entry.name));
            }
        }
    }
    for (exposer, exposed) in &derived.exposures {
        if let (Some(outer), Some(inner)) = (tags.get(exposer.as_str()), tags.get(exposed.as_str())) {
            if rank(inner) < rank(outer) {
                errors.push(format!("{exposer} ({outer}) exposes {exposed} ({inner}), which leaves the facade first"));
            }
        }
    }
    errors
}
