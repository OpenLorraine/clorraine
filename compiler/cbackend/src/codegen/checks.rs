//! Planned runtime-check rendering.
//!
//! A check carries no formula decision in the backend: the concrete planner
//! stores a pure condition (or an explicit omission) in the body plan, and
//! this module renders that condition for a planned check statement.

use clc_front::backend::ast::{BinaryOp, UnaryOp};
use clc_front::backend::ir::{CheckCode, Value, ValueKind};
use clc_front::backend::span::Span;

impl<'a> super::Emitter<'a> {
    /// Renders a pure planned fault condition.
    ///
    /// Logical operators are printed directly so a condition never re-enters
    /// the value path that embeds deferred operand fills; every other node is
    /// a pure operand reference rendered by the ordinary value printer.
    pub(in crate::codegen) fn condition_text(&self, condition: &Value) -> String {
        match &condition.kind {
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd,
                left,
                right,
            } => format!(
                "{} && {}",
                self.condition_operand_text(left),
                self.condition_operand_text(right)
            ),
            ValueKind::Binary {
                op: BinaryOp::LogicalOr,
                left,
                right,
            } => format!(
                "{} || {}",
                self.condition_operand_text(left),
                self.condition_operand_text(right)
            ),
            ValueKind::Binary {
                op: op @ (BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge),
                left,
                right,
            } => {
                let token = match op {
                    BinaryOp::Eq => "==",
                    BinaryOp::Ne => "!=",
                    BinaryOp::Lt => "<",
                    BinaryOp::Le => "<=",
                    BinaryOp::Gt => ">",
                    BinaryOp::Ge => ">=",
                    _ => unreachable!(),
                };
                let float = (left.ty.is_numeric() && !left.ty.is_integer())
                    || (right.ty.is_numeric() && !right.ty.is_integer());
                let text = format!(
                    "{} {token} {}",
                    self.condition_text(left),
                    self.condition_text(right)
                );
                if matches!(op, BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge)
                    && !float
                {
                    format!("({text})")
                } else {
                    text
                }
            }
            ValueKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => format!("!({})", self.condition_text(operand)),
            ValueKind::IsNaN(inner) => format!("cl_isnan({})", self.condition_text(inner)),
            _ => self.value(condition),
        }
    }


    /// Renders one operand of a logical condition, grouping a nested logical
    /// expression so operator precedence cannot change the condition.
    fn condition_operand_text(&self, condition: &Value) -> String {
        if matches!(
            &condition.kind,
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                ..
            }
        ) {
            format!("({})", self.condition_text(condition))
        } else {
            self.condition_text(condition)
        }
    }

    /// Emits one planned runtime check at its statement's source line.
    pub(in crate::codegen) fn emit_check(&mut self, span: Span, code: CheckCode, condition: &Value) {
        self.emit_line_directive(span);
        let condition_c = self.condition_text(condition);
        self.push(&format!(
            "    if ({condition_c}) cl_trap(\"{}\", \"{}\");",
            code.diagnostic(),
            code.message()
        ));
    }
}
