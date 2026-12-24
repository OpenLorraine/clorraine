//! The one printer that turns a typed C tree into C text.
//!
//! Every public entry point checks the root's stored nesting depth against
//! [`MAX_NESTING`] before it recurses, then writes through one `String`
//! buffer. The printer adds no grouping and no indentation of its own:
//! parentheses come from group nodes and fixed syntax, and each statement's
//! columns come from the statement. It also owns the escaping of program
//! literals and `#line` paths, and the per-body memory that prints a repeated
//! statement line once.

use std::rc::Rc;

use super::expr::CExpr;
use super::item::CItem;
use super::stmt::{CStmt, Line, LineNode};
use super::ty::{CDeclarator, CType};

mod declarator;
mod expr;
mod item;
mod stmt;

use declarator::{write_declarator_to, write_type_to};

/// The deepest tree the printer accepts, in nodes from the root to a leaf.
///
/// A tree deeper than this is rejected before printing begins, so a deeply
/// nested accepted program cannot exhaust the compiler thread's stack.
pub const MAX_NESTING: u32 = 65_536;

/// Escapes text for the inside of a C string literal, without the quotes.
///
/// `#line` directives carry source paths, and a path may hold a backslash
/// (every Windows path), a double quote, or a control character. A backslash
/// and a double quote are escaped with a backslash; every byte below 0x20 and
/// 0x7F becomes a three-digit octal escape, so the next character can never
/// extend it. The C compilers read the emitted C with trigraphs enabled
/// (`-std=c99`), so every `?` that follows a `?` is written `\?` and a path
/// can never form a trigraph. All other bytes, including UTF-8 sequences, are
/// kept, so a plain path is written exactly as given.
///
/// # Example
///
/// ```ignore
/// assert_eq!(c_string_body("C:\\a\tb"), "C:\\\\a\\011b");
/// assert_eq!(c_string_body("a??=b"), "a?\\?=b");
/// ```
fn c_string_body(text: &str) -> String {
    let mut body = String::with_capacity(text.len());
    let mut after_question = false;
    for ch in text.chars() {
        match ch {
            '\\' => body.push_str("\\\\"),
            '"' => body.push_str("\\\""),
            '\u{0}'..='\u{1f}' | '\u{7f}' => body.push_str(&format!("\\{:03o}", ch as u32)),
            '?' if after_question => body.push_str("\\?"),
            other => body.push(other),
        }
        // Every `?` after a `?` is escaped, so no two `?` ever touch in the
        // output and a run like `???=` cannot leave a trigraph behind.
        after_question = ch == '?';
    }
    body
}

/// Escapes bytes into a C string literal, quotes included.
///
/// A backslash, a double quote, newline, carriage return and tab use their
/// short escapes. Printable ASCII from space to `~` is kept. Every other byte
/// becomes a three-digit octal escape, so a following digit cannot extend it
/// and every byte outside ASCII is written the same way on every target. A `?`
/// that follows a `?` is written `\?`, as in [`c_string_body`]: the C compilers
/// replace trigraphs under `-std=c99`.
///
/// # Example
///
/// ```ignore
/// assert_eq!(escape_c_string(b"a\n"), "\"a\\n\"");
/// assert_eq!(escape_c_string(&[0xE9, b'7']), "\"\\3517\"");
/// assert_eq!(escape_c_string(b"a??=b"), "\"a?\\?=b\"");
/// ```
pub(crate) fn escape_c_string(bytes: &[u8]) -> String {
    let mut text = String::from("\"");
    let mut after_question = false;
    for byte in bytes {
        match *byte {
            b'?' if after_question => text.push_str("\\?"),
            b'\\' => text.push_str("\\\\"),
            b'"' => text.push_str("\\\""),
            b'\n' => text.push_str("\\n"),
            b'\r' => text.push_str("\\r"),
            b'\t' => text.push_str("\\t"),
            0x20..=0x7e => text.push(*byte as char),
            other => text.push_str(&format!("\\{other:03o}")),
        }
        after_question = *byte == b'?';
    }
    text.push('"');
    text
}

/// Formats a float literal with a decimal point or an exponent.
///
/// # Example
///
/// ```ignore
/// assert_eq!(float_literal(2.0), "2.0");
/// ```
pub(super) fn float_literal(value: f64) -> String {
    let text = format!("{value}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}

/// Rejects a root depth past `bound` with the fixed internal error.
///
/// `owner` names the function or item the tree belongs to, so the message
/// says where the compiler gave up.
fn check_bound(depth: u32, bound: u32, owner: &str) {
    if depth > bound {
        panic!("internal compiler error: C printer: nesting deeper than {bound} levels in {owner}");
    }
}

/// Prints an expression to C text.
///
/// Panics with an internal compiler error when the expression's stored depth
/// is greater than [`MAX_NESTING`]; `owner` appears in that message.
///
/// # Example
///
/// ```ignore
/// let sum = CExpr::binary(BinaryToken::Add, CExpr::integer(1), CExpr::integer(2));
/// assert_eq!(expr(&sum, "f"), "1 + 2");
/// ```
pub fn expr(node: &CExpr, owner: &str) -> String {
    check_bound(node.depth(), MAX_NESTING, owner);
    let mut printer = Printer::new();
    printer.expr(node);
    printer.out
}

/// Prints a type as an unnamed declarator: `i32 *`, `i32 (*)[3]`.
///
/// The nesting of a type is not measured: the front end limits written types to
/// far fewer levels than the bound. The owner is accepted so that every entry
/// point is called alike.
///
/// # Example
///
/// ```ignore
/// let pointer = CType::pointer(CType::name(CTypeName::builtin("i32")));
/// assert_eq!(ty(&pointer, "f"), "i32 *");
/// ```
pub fn ty(node: &CType, _owner: &str) -> String {
    let mut out = String::new();
    write_type_to(&mut out, node);
    out
}

/// Prints a declarator: a type around an optional name.
///
/// Its nesting is not measured, as for [`ty`].
///
/// # Example
///
/// ```ignore
/// let ty = CType::name(CTypeName::builtin("i32"));
/// let declared = CDeclarator::named(ty, CIdent::source_local("x", |_| false));
/// assert_eq!(declarator(&declared, "f"), "i32 x");
/// ```
pub fn declarator(node: &CDeclarator, _owner: &str) -> String {
    let mut out = String::new();
    write_declarator_to(&mut out, node);
    out
}

/// Prints a slice of statements, each ending in a newline.
///
/// The `#line` memory starts empty for this call and is shared by nested
/// bodies of the printed statements. Panics with an internal compiler error
/// when the largest root depth in `nodes` is greater than [`MAX_NESTING`].
///
/// # Example
///
/// ```ignore
/// let statement = CStmt::ret(4, Some(CExpr::integer(0)));
/// assert_eq!(statements(&[statement], "f"), "    return 0;\n");
/// ```
pub fn statements(nodes: &[CStmt], owner: &str) -> String {
    check_bound(nodes.iter().map(CStmt::depth).max().unwrap_or(0), MAX_NESTING, owner);
    let mut printer = Printer::new();
    for node in nodes {
        printer.stmt(node);
    }
    printer.out
}

/// Prints one file-scope item.
///
/// Every item except a runtime text item ends in a newline. The `#line`
/// memory starts empty for this call; a function item shares one memory across
/// its whole body. Panics with an internal compiler error when the largest
/// root depth inside the item is greater than [`MAX_NESTING`].
///
/// # Example
///
/// ```ignore
/// assert_eq!(item(&CItem::blank(), "unit"), "\n");
/// ```
pub fn item(node: &CItem, owner: &str) -> String {
    let mut out = String::new();
    append_item(&mut out, node, MAX_NESTING, owner);
    out
}

/// Prints `node` as [`item`] does, at the end of `out` and within `bound`
/// levels.
pub(super) fn append_item(out: &mut String, node: &CItem, bound: u32, owner: &str) {
    check_bound(node.root_depth(), bound, owner);
    let mut printer = Printer::at_the_end_of(out);
    printer.item(node);
    *out = printer.out;
}

/// The output buffer and the per-body statement line memory.
struct Printer {
    out: String,
    last_statement_line: Option<(Rc<str>, u32)>,
}

impl Printer {
    /// A printer with an empty buffer and empty line memory.
    fn new() -> Self {
        Printer {
            out: String::new(),
            last_statement_line: None,
        }
    }

    /// A printer that continues the text of `out`, which is empty until the
    /// printer's buffer is put back.
    fn at_the_end_of(out: &mut String) -> Self {
        Printer {
            out: std::mem::take(out),
            ..Printer::new()
        }
    }

    /// Appends `count` spaces.
    fn spaces(&mut self, count: usize) {
        for _ in 0..count {
            self.out.push(' ');
        }
    }

    /// Prints a `#line` directive, updating the statement line memory when
    /// the node is a statement line.
    fn line_node(&mut self, node: &LineNode) {
        match node {
            LineNode::Statement(line) => {
                if self.remembers_statement(line) {
                    return;
                }
                self.write_line_directive(line);
                self.last_statement_line = Some((line.path().clone(), line.number()));
            }
            LineNode::Close(line) => {
                self.write_line_directive(line);
                self.last_statement_line = None;
            }
            LineNode::Item(line) => self.write_line_directive(line),
            LineNode::Runtime(file) => self.write_runtime_line(file),
        }
    }

    /// True when `line` is the statement line just printed.
    fn remembers_statement(&self, line: &Line) -> bool {
        match &self.last_statement_line {
            Some((path, number)) => {
                let remembered: &str = path;
                let current: &str = line.path();
                *number == line.number() && remembered == current
            }
            None => false,
        }
    }

    /// Writes `#line <number> "<path>"` followed by a newline.
    fn write_line_directive(&mut self, line: &Line) {
        self.out.push_str("#line ");
        push_u32(&mut self.out, line.number());
        self.out.push_str(" \"");
        let path: &str = line.path();
        self.out.push_str(&c_string_body(path));
        self.out.push_str("\"\n");
    }

    /// Writes `#line 1 "compiler/runtime/<file>"` followed by a newline.
    fn write_runtime_line(&mut self, file: &str) {
        self.out.push_str("#line 1 \"");
        let mut path = String::from("compiler/runtime/");
        path.push_str(file);
        self.out.push_str(&c_string_body(&path));
        self.out.push_str("\"\n");
    }

}

/// Appends an unsigned 128-bit decimal number without allocating.
fn push_u128(out: &mut String, mut value: u128) {
    if value == 0 {
        out.push('0');
        return;
    }
    let mut digits = [0u8; 39];
    let mut len = 0;
    while value > 0 {
        digits[len] = b'0' + (value % 10) as u8;
        value /= 10;
        len += 1;
    }
    while len > 0 {
        len -= 1;
        out.push(digits[len] as char);
    }
}

/// Appends a signed 128-bit decimal number without allocating.
fn push_i128(out: &mut String, value: i128) {
    if value < 0 {
        out.push('-');
    }
    push_u128(out, value.unsigned_abs());
}

/// Appends a `usize` in decimal.
fn push_usize(out: &mut String, value: usize) {
    push_u128(out, value as u128);
}

/// Appends a `u32` in decimal.
fn push_u32(out: &mut String, value: u32) {
    push_u128(out, value as u128);
}

#[cfg(test)]
mod tests;
