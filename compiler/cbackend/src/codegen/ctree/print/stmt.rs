//! Statement printing for the tree printer.
//!
//! Statements print their stored indentation verbatim; the printer never
//! derives columns from nesting. Inline and short branches print their child
//! statements without indentation and reject line nodes and block-form
//! statements.

use super::super::stmt::{CClause, CStmt, StmtKind};
use super::declarator::write_declarator_to;
use super::Printer;

impl Printer {
    /// Prints one statement node without a bound check.
    pub(super) fn stmt(&mut self, node: &CStmt) {
        match node.kind() {
            StmtKind::Expression(value) => {
                self.spaces(node.indent());
                self.expr(value);
                self.out.push_str(";\n");
            }
            StmtKind::Declaration(declarator, initializer) => {
                self.spaces(node.indent());
                write_declarator_to(&mut self.out, declarator);
                if let Some(initializer) = initializer {
                    self.out.push_str(" = ");
                    self.expr(initializer);
                }
                self.out.push_str(";\n");
            }
            StmtKind::Constant(declarator, initializer) => {
                self.spaces(node.indent());
                self.out.push_str("static const ");
                write_declarator_to(&mut self.out, declarator);
                self.out.push_str(" = ");
                self.expr(initializer);
                self.out.push_str(";\n");
            }
            StmtKind::Block(body) => {
                self.spaces(node.indent());
                self.out.push_str("{\n");
                for statement in body {
                    self.stmt(statement);
                }
                self.spaces(node.indent());
                self.out.push_str("}\n");
            }
            StmtKind::Branch(condition, then_body, else_body) => {
                self.spaces(node.indent());
                self.out.push_str("if (");
                self.expr(condition);
                self.out.push_str(") {\n");
                for statement in then_body {
                    self.stmt(statement);
                }
                self.spaces(node.indent());
                if let Some(else_body) = else_body {
                    self.out.push_str("} else {\n");
                    for statement in else_body {
                        self.stmt(statement);
                    }
                    self.spaces(node.indent());
                }
                self.out.push_str("}\n");
            }
            StmtKind::InlineBranch(condition, body) => {
                self.spaces(node.indent());
                self.out.push_str("if (");
                self.expr(condition);
                self.out.push_str(") {");
                if body.is_empty() {
                    self.out.push_str(" }");
                } else {
                    for statement in body {
                        self.out.push(' ');
                        self.inline_stmt(statement);
                    }
                    self.out.push_str(" }");
                }
                self.out.push('\n');
            }
            StmtKind::ShortBranch(condition, then_statement, else_statement) => {
                self.spaces(node.indent());
                self.out.push_str("if (");
                self.expr(condition);
                self.out.push_str(") ");
                self.inline_stmt(then_statement);
                if let Some(else_statement) = else_statement {
                    self.out.push_str(" else ");
                    self.inline_stmt(else_statement);
                }
                self.out.push('\n');
            }
            StmtKind::WhileLoop(condition, body) => {
                self.spaces(node.indent());
                self.out.push_str("while (");
                self.expr(condition);
                self.out.push_str(") {\n");
                for statement in body {
                    self.stmt(statement);
                }
                self.spaces(node.indent());
                self.out.push_str("}\n");
            }
            StmtKind::DoLoop(body, condition) => {
                self.spaces(node.indent());
                self.out.push_str("do {\n");
                for statement in body {
                    self.stmt(statement);
                }
                self.spaces(node.indent());
                self.out.push_str("} while (");
                self.expr(condition);
                self.out.push_str(");\n");
            }
            StmtKind::ForLoop(start, condition, step, body) => {
                self.spaces(node.indent());
                self.out.push_str("for (");
                if let Some(start) = start {
                    self.expr(start);
                }
                self.out.push_str("; ");
                if let Some(condition) = condition {
                    self.expr(condition);
                }
                self.out.push_str("; ");
                if let Some(step) = step {
                    self.expr(step);
                }
                self.out.push_str(") {\n");
                for statement in body {
                    self.stmt(statement);
                }
                self.spaces(node.indent());
                self.out.push_str("}\n");
            }
            StmtKind::EndlessLoop(body) => {
                self.spaces(node.indent());
                self.out.push_str("for (;;) {\n");
                for statement in body {
                    self.stmt(statement);
                }
                self.spaces(node.indent());
                self.out.push_str("}\n");
            }
            StmtKind::Switch(value, clauses) => {
                self.spaces(node.indent());
                self.out.push_str("switch (");
                self.expr(value);
                self.out.push_str(")\n");
                self.spaces(node.indent());
                self.out.push_str("{\n");
                for clause in clauses {
                    self.clause(clause);
                }
                self.spaces(node.indent());
                self.out.push_str("}\n");
            }
            StmtKind::Label(name) => {
                self.out.push_str(name.as_str());
                self.out.push_str(":\n");
            }
            StmtKind::Goto(label) => {
                self.spaces(node.indent());
                self.out.push_str("goto ");
                self.out.push_str(label.as_str());
                self.out.push_str(";\n");
            }
            StmtKind::Ret(value) => {
                self.spaces(node.indent());
                self.out.push_str("return");
                if let Some(value) = value {
                    self.out.push(' ');
                    self.expr(value);
                }
                self.out.push_str(";\n");
            }
            StmtKind::Break => {
                self.spaces(node.indent());
                self.out.push_str("break;\n");
            }
            StmtKind::Continue => {
                self.spaces(node.indent());
                self.out.push_str("continue;\n");
            }
            StmtKind::Line(line) => self.line_node(line),
        }
    }

    /// Prints one statement without its indentation or trailing newline, as an
    /// inline branch body.
    fn inline_stmt(&mut self, node: &CStmt) {
        match node.kind() {
            StmtKind::Expression(value) => {
                self.expr(value);
                self.out.push(';');
            }
            StmtKind::Declaration(declarator, initializer) => {
                write_declarator_to(&mut self.out, declarator);
                if let Some(initializer) = initializer {
                    self.out.push_str(" = ");
                    self.expr(initializer);
                }
                self.out.push(';');
            }
            StmtKind::Constant(declarator, initializer) => {
                self.out.push_str("static const ");
                write_declarator_to(&mut self.out, declarator);
                self.out.push_str(" = ");
                self.expr(initializer);
                self.out.push(';');
            }
            StmtKind::InlineBranch(condition, body) => {
                self.out.push_str("if (");
                self.expr(condition);
                self.out.push_str(") {");
                if body.is_empty() {
                    self.out.push_str(" }");
                } else {
                    for statement in body {
                        self.out.push(' ');
                        self.inline_stmt(statement);
                    }
                    self.out.push_str(" }");
                }
            }
            StmtKind::ShortBranch(condition, then_statement, else_statement) => {
                self.out.push_str("if (");
                self.expr(condition);
                self.out.push_str(") ");
                self.inline_stmt(then_statement);
                if let Some(else_statement) = else_statement {
                    self.out.push_str(" else ");
                    self.inline_stmt(else_statement);
                }
            }
            StmtKind::Label(name) => {
                self.out.push_str(name.as_str());
                self.out.push(':');
            }
            StmtKind::Goto(label) => {
                self.out.push_str("goto ");
                self.out.push_str(label.as_str());
                self.out.push(';');
            }
            StmtKind::Ret(value) => {
                self.out.push_str("return");
                if let Some(value) = value {
                    self.out.push(' ');
                    self.expr(value);
                }
                self.out.push(';');
            }
            StmtKind::Break => self.out.push_str("break;"),
            StmtKind::Continue => self.out.push_str("continue;"),
            StmtKind::Line(_) => {
                panic!("internal compiler error: C printer: a line node cannot be printed inline")
            }
            StmtKind::Block(_)
            | StmtKind::Branch(..)
            | StmtKind::WhileLoop(..)
            | StmtKind::DoLoop(..)
            | StmtKind::ForLoop(..)
            | StmtKind::EndlessLoop(_)
            | StmtKind::Switch(..) => {
                panic!("internal compiler error: C printer: a block-form statement cannot be printed inline")
            }
        }
    }

    /// Prints one switch clause.
    fn clause(&mut self, clause: &CClause) {
        self.spaces(clause.indent());
        match clause.label() {
            Some(label) => {
                self.out.push_str("case ");
                self.expr(label);
                self.out.push_str(": {\n");
            }
            None => self.out.push_str("default: {\n"),
        }
        for statement in clause.body() {
            self.stmt(statement);
        }
        self.spaces(clause.indent());
        self.out.push_str("}\n");
        if clause.falls_through() {
            self.spaces(clause.indent());
            self.out.push_str("/* fallthrough */\n");
        }
    }

}
