//! What a crate offers its users, one line for each thing, read from its
//! sources.
//!
//! The lines are compared with a record as text, so this module judges nothing:
//! a new function, field, constant, trait impl or re-export is a new line,
//! whatever its types are called. What it cannot read (a macro, a trait
//! definition, an `impl` inside another item) is reported, never skipped.

use std::collections::BTreeSet;

use super::audit::{flatten_use, matching_brace, split_top, strip, top_items, visibility, without_test_items, Vis};

/// The offered things of a crate, and the places the scan cannot read.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Surface {
    pub(crate) lines: BTreeSet<String>,
    pub(crate) unread: Vec<String>,
}

/// Reads the surface of `files`, each a module path and its source, without the
/// items of the module `closed` and of the modules below it. An `impl` written
/// there counts when its type is defined elsewhere: its methods are reached
/// through the type, not through the module.
pub(crate) fn surface(files: &[(String, String)], closed: &str) -> Surface {
    let inside = |module: &str| module.split("::").next() == Some(closed);
    let codes: Vec<(&str, String)> = files.iter().map(|(module, source)| (module.as_str(), without_test_items(&strip(source)))).collect();
    let mut own = BTreeSet::new();
    for (_, code) in codes.iter().filter(|(module, _)| inside(module)) {
        for item in top_items(code) {
            let (_, rest) = visibility(past_attributes(item));
            if matches!(word(rest), "struct" | "enum" | "union") {
                own.insert(word(rest[word(rest).len()..].trim_start()).to_owned());
            }
        }
    }
    let mut found = Surface::default();
    for (module, code) in &codes {
        let mut scan = Scan { surface: &mut found, impls: 0, closed: inside(module), own: &own };
        scan.module(module, code);
        let read = scan.impls;
        if impl_items(code) != read {
            found.unread.push(format!("{module}: an impl inside another item"));
        }
        if word_count(code, "macro_rules") > 0 {
            found.unread.push(format!("{module}: a macro"));
        }
    }
    found.unread.sort();
    found
}

struct Scan<'s> {
    surface: &'s mut Surface,
    /// The `impl` blocks read so far in this file.
    impls: usize,
    /// True inside the closed module.
    closed: bool,
    /// The types the closed module defines.
    own: &'s BTreeSet<String>,
}

impl Scan<'_> {
    fn line(&mut self, text: String) {
        if !self.closed {
            self.surface.lines.insert(text);
        }
    }

    fn module(&mut self, module: &str, body: &str) {
        for item in top_items(body) {
            let text = past_attributes(item);
            let (vis, rest) = visibility(text);
            let public = vis == Vis::Public;
            let kind = word(rest);
            match kind {
                _ if function(rest).is_some() => {
                    if public {
                        self.line(format!("{module} fn {}", header(function(rest).expect("a function"))));
                    }
                }
                "use" => {
                    if public {
                        for (path, name) in flatten_use(&rest["use".len()..]) {
                            self.line(format!("{module} use {} as {name}", path.join("::")));
                        }
                    }
                }
                "mod" => {
                    let name = word(rest["mod".len()..].trim_start());
                    if public {
                        self.line(format!("{module} mod {name}"));
                    }
                    if let Some(open) = rest.find('{') {
                        let close = matching_brace(rest, open).unwrap_or(rest.len());
                        self.module(&format!("{module}::{name}"), &rest[open + 1..close]);
                    }
                }
                "struct" | "enum" | "union" => {
                    if public {
                        self.line(format!("{module} {}{}", definition(kind, rest), derives(item)));
                        for variant in variants(kind, rest) {
                            self.line(format!("{module} {}::{variant}", word(rest[kind.len()..].trim_start())));
                        }
                    }
                }
                "type" => {
                    if public {
                        self.line(format!("{module} {}", squeeze(rest.trim_end_matches(';'))));
                    }
                }
                "const" | "static" if !rest[kind.len()..].trim_start().starts_with("_:") && !rest.contains("const _") => {
                    if public {
                        self.line(format!("{module} {}", squeeze(rest.split('=').next().unwrap_or(rest))));
                    }
                }
                "impl" => self.implementation(module, rest),
                "unsafe" if rest["unsafe".len()..].trim_start().starts_with("impl") => self.implementation(module, rest["unsafe".len()..].trim_start()),
                _ => self.surface.unread.push(format!("{module}: {}", squeeze(rest).chars().take(60).collect::<String>())),
            }
        }
    }

    fn implementation(&mut self, module: &str, item: &str) {
        self.impls += 1;
        let Some(open) = item.find('{') else { return };
        let head = squeeze(&item[..open]);
        let target = head.rsplit(" for ").next().unwrap_or(&head);
        let target = past_generics(target.trim_start_matches("impl").trim_start());
        let name = target.split(['<', ' ']).next().unwrap_or("").rsplit("::").next().unwrap_or("").to_owned();
        if self.closed && self.own.contains(&name) {
            return;
        }
        let close = matching_brace(item, open).unwrap_or(item.len());
        // An `impl` for a type of another module opens the closed module.
        let closed = std::mem::replace(&mut self.closed, false);
        if head.contains(" for ") {
            self.line(format!("{module} {head}"));
        }
        for member in top_items(&item[open + 1..close]) {
            let (vis, rest) = visibility(past_attributes(member));
            if vis == Vis::Public {
                let shown = function(rest).map_or_else(|| squeeze(rest.split('=').next().unwrap_or(rest)), |after| format!("fn {}", header(after)));
                self.line(format!("{module} {name}::{shown}"));
            } else if word(rest).is_empty() || rest[word(rest).len()..].trim_start().starts_with('!') {
                self.surface.unread.push(format!("{module}: a macro in an impl of {name}"));
            }
        }
        self.closed = closed;
    }
}

/// The variants of an enum with their payloads, which are as public as it is.
fn variants(kind: &str, item: &str) -> Vec<String> {
    let (Some(open), Some(close)) = (item.find('{'), item.rfind('}')) else { return Vec::new() };
    if kind != "enum" {
        return Vec::new();
    }
    split_top(&item[open + 1..close]).into_iter().map(|variant| squeeze(past_attributes(variant))).filter(|variant| !variant.is_empty()).collect()
}

/// A struct with its public fields, or an enum by its name.
fn definition(kind: &str, item: &str) -> String {
    let open = item.find(['{', '(', ';']).unwrap_or(item.len());
    let head = squeeze(&item[..open]);
    if kind == "enum" || !item[open..].starts_with(['{', '(']) {
        return head;
    }
    let (start, end) = if item[open..].starts_with('{') { ('{', '}') } else { ('(', ')') };
    let close = item.rfind(end).unwrap_or(item.len());
    let public = split_top(&item[open + 1..close]).into_iter().filter_map(|field| {
        let (vis, rest) = visibility(past_attributes(field));
        (vis == Vis::Public).then(|| squeeze(rest))
    });
    let public = public.collect::<Vec<_>>().join(", ");
    if public.is_empty() { head } else { format!("{head} {start} {public} {end}") }
}

/// The derived traits above an item: ` + Clone, Debug`.
fn derives(item: &str) -> String {
    let attributes = &item[..item.len() - past_attributes(item).len()];
    let mut names: Vec<&str> = attributes
        .match_indices("derive(")
        .flat_map(|(at, open)| attributes[at + open.len()..].split(')').next().unwrap_or("").split(','))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    names.sort_unstable();
    if attributes.contains("non_exhaustive") {
        names.push("non_exhaustive");
    }
    if names.is_empty() { String::new() } else { format!(" + {}", names.join(", ")) }
}

/// The text after `fn` when `item` is a function, with any qualifiers before it.
fn function(item: &str) -> Option<&str> {
    let mut text = item.trim_start();
    loop {
        match word(text) {
            "fn" => return Some(text["fn".len()..].trim_start()),
            "const" | "unsafe" | "async" | "extern" => {
                text = text[word(text).len()..].trim_start();
                if let Some(rest) = text.strip_prefix('"') {
                    text = rest.split_once('"')?.1.trim_start();
                }
            }
            _ => return None,
        }
    }
}

/// A function's name, parameters, result and bounds, without its body.
fn header(function: &str) -> String {
    let mut depth = 0i32;
    let end = function
        .char_indices()
        .find(|&(_, c)| {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ => {}
            }
            depth == 0 && matches!(c, '{' | ';')
        })
        .map_or(function.len(), |(at, _)| at);
    squeeze(&function[..end])
}

/// `text` on one line, with single spaces, and none inside brackets or before a
/// comma.
fn squeeze(text: &str) -> String {
    let mut line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for (from, to) in [("( ", "("), (" )", ")"), (",)", ")"), (", }", " }"), ("< ", "<"), (" ,", ","), (" ::", "::"), (":: ", "::")] {
        line = line.replace(from, to);
    }
    line.trim().trim_end_matches(',').to_owned()
}

fn past_attributes(item: &str) -> &str {
    let mut text = item.trim_start();
    while text.starts_with("#[") || text.starts_with("#![") {
        let mut depth = 0i32;
        let end = text.char_indices().find(|&(_, c)| {
            depth += i32::from(c == '[') - i32::from(c == ']');
            c == ']' && depth == 0
        });
        text = end.map_or("", |(at, _)| &text[at + 1..]).trim_start();
    }
    text
}

fn past_generics(text: &str) -> &str {
    if !text.starts_with('<') {
        return text;
    }
    let mut depth = 0i32;
    let mut previous = ' ';
    for (at, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' if previous != '-' && previous != '=' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return text[at + 1..].trim_start();
        }
        previous = c;
    }
    text
}

fn word(text: &str) -> &str {
    let text = text.trim_start();
    &text[..text.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(text.len())]
}

/// Where `name` stands as a whole word.
fn words<'t>(code: &'t str, name: &'t str) -> impl Iterator<Item = usize> + 't {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    code.match_indices(name).map(|(at, _)| at).filter(move |&at| !code[..at].ends_with(part) && !code[at + name.len()..].starts_with(part))
}

pub(crate) fn word_count(code: &str, name: &str) -> usize {
    words(code, name).count()
}

/// The `impl` blocks of `code` at any depth: the word where an item can start,
/// which a type `impl Trait` never is.
fn impl_items(code: &str) -> usize {
    words(code, "impl")
        .filter(|&at| {
            let before = code[..at].trim_end();
            before.is_empty() || before.ends_with([';', '{', '}', ']']) || (before.ends_with("unsafe") && !before.ends_with("_unsafe"))
        })
        .count()
}

#[test]
fn the_surface_has_a_line_for_every_offered_thing() {
    let files = |plan: &str, build: &str| [("plan".to_owned(), plan.to_owned()), ("build".to_owned(), build.to_owned())];
    let read = surface(
        &files(
            "/// Doc.\n#[derive(Debug, Clone)]\npub struct Plan<'a> { pub at: &'a u8, hidden: u8, pub(crate) near: u8 }\n\
             pub struct Id(u32);\n#[non_exhaustive]\npub struct Key { pub name: String }\npub enum Kind { A, /// Doc.\n B { at: Vec<Id>, on: bool, } }\nstruct Own;\n\
             pub type Short = Plan<'static>;\npub const LIMIT: usize = 4;\npub use crate::graph::{Place, Value as Node};\n\
             impl<'a> Plan<'a> {\n    pub fn all<F: Fn(bool) -> bool>(\n        &self,\n        each: F,\n    ) -> Vec<Id>\n    where\n        F: Clone,\n    { Vec::new() }\n\
             \x20   pub extern \"Rust\" fn odd(this: &Self) -> bool { true }\n    pub const NONE: Id = Id(0);\n    fn own(&self) {}\n}\n\
             impl PartialEq<Kind>\n    for Id { fn eq(&self, _: &Kind) -> bool { true } }\n\
             fn helper() -> impl Iterator<Item = u8> { 0..1 }\npub mod inner { pub fn deep() {} }\n",
            "pub fn make() -> Id { Id(0) }\npub struct Maker;\nimpl Maker { pub fn go() {} }\nimpl crate::plan::Id { pub fn at(n: u32) -> Self { Id(n) } }\n",
        ),
        "build",
    );
    assert_eq!(read.unread, Vec::<String>::new());
    let expected = [
        "build Id::fn at(n: u32) -> Self",
        "plan const LIMIT: usize",
        "plan enum Kind",
        "plan Kind::A",
        "plan Kind::B { at: Vec<Id>, on: bool }",
        "plan impl PartialEq<Kind> for Id",
        "plan mod inner",
        "plan Plan::const NONE: Id",
        "plan Plan::fn all<F: Fn(bool) -> bool>(&self, each: F) -> Vec<Id> where F: Clone",
        "plan Plan::fn odd(this: &Self) -> bool",
        "plan struct Id",
        "plan struct Key { name: String } + non_exhaustive",
        "plan struct Plan<'a> { at: &'a u8 } + Clone, Debug",
        "plan type Short = Plan<'static>",
        "plan use crate::graph::Place as Place",
        "plan use crate::graph::Value as Node",
        "plan::inner fn deep()",
    ];
    let expected: BTreeSet<String> = expected.into_iter().map(str::to_owned).collect();
    assert_eq!(read.lines, expected);
    for hidden in [
        "macro_rules! m { () => { impl Id { pub fn n() {} } } }\nm!();",
        "const _: () = { impl Id { pub fn n() {} } };",
        "fn pad() { impl Id { pub fn n() {} } }",
        "pub trait Ask { fn owns(&self) -> bool; }",
        "impl Id { ask!(); }",
    ] {
        assert!(!surface(&files(hidden, ""), "build").unread.is_empty(), "{hidden}");
    }
}
