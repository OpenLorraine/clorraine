//! Item printing for the tree printer.
//!
//! Structure members of block forms are indented four columns and inline
//! forms print their members after one space. Every item except runtime text
//! ends in a newline.

use super::super::item::{CItem, CMember, ItemKind, Storage};
use super::declarator::write_declarator_to;
use super::Printer;

impl Printer {
    /// Prints one file-scope item.
    pub(super) fn item(&mut self, node: &CItem) {
        match node.kind() {
            ItemKind::Typedef(declarator) => {
                self.out.push_str("typedef ");
                write_declarator_to(&mut self.out, declarator);
                self.out.push_str(";\n");
            }
            ItemKind::ForwardTypedef(tag) => {
                self.out.push_str("typedef struct ");
                self.out.push_str(tag.as_str());
                self.out.push(' ');
                self.out.push_str(tag.as_str());
                self.out.push_str(";\n");
            }
            ItemKind::Structure { tag, members } => {
                self.out.push_str("struct ");
                self.out.push_str(tag.as_str());
                self.out.push_str(" {\n");
                self.member_lines(members);
                self.out.push_str("};\n");
            }
            ItemKind::InlineStructure { tag, members } => {
                self.out.push_str("struct ");
                self.out.push_str(tag.as_str());
                self.out.push_str(" {");
                self.inline_members(members);
                self.out.push_str(" };\n");
            }
            ItemKind::TypedefStructure { tag, members } => {
                self.out.push_str("typedef struct ");
                self.out.push_str(tag.as_str());
                self.out.push_str(" {\n");
                self.member_lines(members);
                self.out.push_str("} ");
                self.out.push_str(tag.as_str());
                self.out.push_str(";\n");
            }
            ItemKind::InlineTypedefStructure { name, members } => {
                self.out.push_str("typedef struct {");
                self.inline_members(members);
                self.out.push_str(" } ");
                self.out.push_str(name.as_str());
                self.out.push_str(";\n");
            }
            ItemKind::Prototype { storage, declarator } => {
                push_storage(&mut self.out, *storage);
                write_declarator_to(&mut self.out, declarator);
                self.out.push_str(";\n");
            }
            ItemKind::Function {
                storage,
                declarator,
                body,
            } => {
                push_storage(&mut self.out, *storage);
                write_declarator_to(&mut self.out, declarator);
                self.out.push_str("\n{\n");
                for statement in body {
                    self.stmt(statement);
                }
                self.out.push_str("}\n");
            }
            ItemKind::Global {
                storage,
                declarator,
                volatile,
                initializer,
            } => {
                push_storage(&mut self.out, *storage);
                if *volatile {
                    self.out.push_str("volatile ");
                }
                write_declarator_to(&mut self.out, declarator);
                if let Some(initializer) = initializer {
                    self.out.push_str(" = ");
                    self.expr(initializer);
                }
                self.out.push_str(";\n");
            }
            ItemKind::Blank => self.out.push('\n'),
            ItemKind::Comment(text) => {
                self.out.push_str("/* ");
                self.out.push_str(text);
                self.out.push_str(" */\n");
            }
            ItemKind::Line(node) => self.line_node(node),
            ItemKind::Runtime(text) => self.out.push_str(text),
        }
    }

    /// Prints the members of a block-form structure, four columns in.
    fn member_lines(&mut self, members: &[CMember]) {
        for member in members {
            self.out.push_str("    ");
            if member.is_volatile() {
                self.out.push_str("volatile ");
            }
            write_declarator_to(&mut self.out, member.declarator());
            self.out.push_str(";\n");
        }
    }

    /// Prints the members of a one-line structure, each after one space.
    fn inline_members(&mut self, members: &[CMember]) {
        for member in members {
            self.out.push(' ');
            if member.is_volatile() {
                self.out.push_str("volatile ");
            }
            write_declarator_to(&mut self.out, member.declarator());
            self.out.push(';');
        }
    }
}

/// Appends the storage prefix of a file-scope declaration.
fn push_storage(out: &mut String, storage: Storage) {
    match storage {
        Storage::External => {}
        Storage::Static => out.push_str("static "),
        Storage::StaticInline => out.push_str("static inline "),
    }
}
