//! Expression printing for the tree printer.
//!
//! The printer writes each expression kind with the spacing the emitter uses:
//! prefix operators touch their operand, binary operators have one space on
//! each side, and grouping comes only from a group node.

use super::super::expr::{
    BinaryToken, CExpr, ExprKind, IntegerSuffix, ListForm, PostfixToken, PrefixToken,
};
use super::declarator::write_type_to;
use super::{push_i128, Printer};

/// How many elements one line of a list in rows holds.
const ROW_LENGTH: usize = 8;

impl Printer {
    /// Prints one expression node without a bound check.
    pub(super) fn expr(&mut self, node: &CExpr) {
        match node.kind() {
            ExprKind::Name(name) => self.out.push_str(name.as_str()),
            ExprKind::Integer(value) => push_i128(&mut self.out, *value),
            ExprKind::SuffixedInteger(value, suffix) => {
                push_i128(&mut self.out, *value);
                if *suffix == IntegerSuffix::Unsigned {
                    self.out.push('u');
                }
            }
            ExprKind::Float(text) => self.out.push_str(text),
            ExprKind::String(text) => self.out.push_str(text),
            ExprKind::Group(inner) => {
                self.out.push('(');
                self.expr(inner);
                self.out.push(')');
            }
            ExprKind::Prefix(token, operand) => {
                push_prefix(&mut self.out, *token);
                self.expr(operand);
            }
            ExprKind::Postfix(token, operand) => {
                self.expr(operand);
                push_postfix(&mut self.out, *token);
            }
            ExprKind::Binary(token, left, right) => {
                self.expr(left);
                self.out.push(' ');
                push_binary(&mut self.out, *token);
                self.out.push(' ');
                self.expr(right);
            }
            ExprKind::Assign(target, value) => {
                self.expr(target);
                self.out.push_str(" = ");
                self.expr(value);
            }
            ExprKind::Conditional(condition, then_value, else_value) => {
                self.expr(condition);
                self.out.push_str(" ? ");
                self.expr(then_value);
                self.out.push_str(" : ");
                self.expr(else_value);
            }
            ExprKind::Comma(first, second) => {
                self.expr(first);
                self.out.push_str(", ");
                self.expr(second);
            }
            ExprKind::Call(callee, args) => {
                self.expr(callee);
                self.out.push('(');
                for (index, arg) in args.iter().enumerate() {
                    if index > 0 {
                        self.out.push_str(", ");
                    }
                    self.expr(arg);
                }
                self.out.push(')');
            }
            ExprKind::Index(base, index) => {
                self.expr(base);
                self.out.push('[');
                self.expr(index);
                self.out.push(']');
            }
            ExprKind::Member(base, member) => {
                self.expr(base);
                self.out.push('.');
                self.out.push_str(member.as_str());
            }
            ExprKind::Arrow(base, member) => {
                self.expr(base);
                self.out.push_str("->");
                self.out.push_str(member.as_str());
            }
            ExprKind::Cast(ctype, value) => {
                self.out.push('(');
                write_type_to(&mut self.out, ctype);
                self.out.push(')');
                self.expr(value);
            }
            ExprKind::SizeOf(value) => {
                self.out.push_str("sizeof(");
                self.expr(value);
                self.out.push(')');
            }
            ExprKind::SizeOfType(ctype) => {
                self.out.push_str("sizeof(");
                write_type_to(&mut self.out, ctype);
                self.out.push(')');
            }
            ExprKind::OffsetOf(ctype, path) => {
                self.out.push_str("offsetof(");
                write_type_to(&mut self.out, ctype);
                self.out.push_str(", ");
                for (index, segment) in path.iter().enumerate() {
                    if index > 0 {
                        self.out.push('.');
                    }
                    self.out.push_str(segment.as_str());
                }
                self.out.push(')');
            }
            ExprKind::Compound(ctype, list) => {
                self.out.push('(');
                write_type_to(&mut self.out, ctype);
                self.out.push(')');
                self.expr(list);
            }
            ExprKind::List(form, elements) => self.list(*form, elements),
        }
    }

    /// Prints an initializer list in its stored form.
    fn list(&mut self, form: ListForm, elements: &[CExpr]) {
        match form {
            ListForm::Tight => {
                self.out.push('{');
                for (index, element) in elements.iter().enumerate() {
                    if index > 0 {
                        self.out.push_str(", ");
                    }
                    self.expr(element);
                }
                self.out.push('}');
            }
            ListForm::Spaced => {
                if elements.is_empty() {
                    self.out.push_str("{ }");
                    return;
                }
                self.out.push_str("{ ");
                for (index, element) in elements.iter().enumerate() {
                    if index > 0 {
                        self.out.push_str(", ");
                    }
                    self.expr(element);
                }
                self.out.push_str(" }");
            }
            ListForm::Rows { indent } => {
                self.out.push_str("{\n");
                for row in elements.chunks(ROW_LENGTH) {
                    self.spaces(indent + 4);
                    for (index, element) in row.iter().enumerate() {
                        if index > 0 {
                            self.out.push_str(", ");
                        }
                        self.expr(element);
                    }
                    self.out.push_str(",\n");
                }
                self.spaces(indent);
                self.out.push('}');
            }
        }
    }

}

/// Appends the text of a prefix operator.
fn push_prefix(out: &mut String, token: PrefixToken) {
    out.push_str(match token {
        PrefixToken::Not => "!",
        PrefixToken::Negate => "-",
        PrefixToken::Complement => "~",
        PrefixToken::AddressOf => "&",
        PrefixToken::Dereference => "*",
        PrefixToken::Increment => "++",
        PrefixToken::Decrement => "--",
    });
}

/// Appends the text of a postfix operator.
fn push_postfix(out: &mut String, token: PostfixToken) {
    out.push_str(match token {
        PostfixToken::Increment => "++",
        PostfixToken::Decrement => "--",
    });
}

/// Appends the text of a binary operator.
fn push_binary(out: &mut String, token: BinaryToken) {
    out.push_str(match token {
        BinaryToken::LogicalOr => "||",
        BinaryToken::LogicalAnd => "&&",
        BinaryToken::BitOr => "|",
        BinaryToken::BitXor => "^",
        BinaryToken::BitAnd => "&",
        BinaryToken::Equal => "==",
        BinaryToken::NotEqual => "!=",
        BinaryToken::Less => "<",
        BinaryToken::LessEqual => "<=",
        BinaryToken::Greater => ">",
        BinaryToken::GreaterEqual => ">=",
        BinaryToken::ShiftLeft => "<<",
        BinaryToken::ShiftRight => ">>",
        BinaryToken::Add => "+",
        BinaryToken::Subtract => "-",
        BinaryToken::Multiply => "*",
        BinaryToken::Divide => "/",
        BinaryToken::Remainder => "%",
    });
}
