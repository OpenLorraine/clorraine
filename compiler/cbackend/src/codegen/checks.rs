//! Planned runtime checks.
//!
//! A check carries no formula decision in the backend: the concrete planner
//! stores a pure condition (or an explicit omission) in the body plan, and
//! this module writes that condition for a planned check statement.

use clc_front::backend::ast::{BinaryOp, UnaryOp};
use clc_front::backend::ir::{CheckCode, Value, ValueKind};
use clc_front::backend::span::Span;

use super::ctree::expr::{CExpr, PrefixToken};
use super::ctree::ident::CIdent;
use super::ctree::stmt::CStmt;
use super::render::binary_token;

impl<'a> super::Emitter<'a> {
    /// The C expression of a pure planned fault condition.
    ///
    /// Logical operators are written directly so a condition never re-enters
    /// the value path that embeds deferred operand fills; every other node is
    /// a pure operand reference the ordinary value path writes.
    fn condition(&self, condition: &Value) -> CExpr {
        match &condition.kind {
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                left,
                right,
            } => CExpr::binary(binary_token(*op), self.condition_operand(left), self.condition_operand(right)),
            ValueKind::Binary {
                op: op @ (BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge),
                left,
                right,
            } => {
                let test = CExpr::binary(binary_token(*op), self.condition(left), self.condition(right));
                let float = |side: &Value| side.ty.is_numeric() && !side.ty.is_integer();
                if matches!(op, BinaryOp::Eq | BinaryOp::Ne) || float(left) || float(right) {
                    test
                } else {
                    CExpr::group(test)
                }
            }
            ValueKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => CExpr::prefix(PrefixToken::Not, CExpr::group(self.condition(operand))),
            ValueKind::IsNaN(inner) => {
                CExpr::call(CExpr::name(CIdent::runtime("cl_isnan")), vec![self.condition(inner)])
            }
            _ => CExpr::verbatim(self.value(condition)),
        }
    }

    /// One operand of a logical condition, grouping a nested logical
    /// expression so operator precedence cannot change the condition.
    fn condition_operand(&self, condition: &Value) -> CExpr {
        let operand = self.condition(condition);
        match &condition.kind {
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                ..
            } => CExpr::group(operand),
            _ => operand,
        }
    }

    /// Writes one planned runtime check at its statement's source line.
    pub(in crate::codegen) fn emit_check(&mut self, span: Span, code: CheckCode, condition: &Value) {
        self.emit_statement_line(span);
        let texts = [code.diagnostic(), code.message()].map(|text| CExpr::string(text.as_bytes())).to_vec();
        let trap = CExpr::call(CExpr::name(CIdent::runtime("cl_trap")), texts);
        let check = CStmt::short_branch(4, self.condition(condition), CStmt::expression(0, trap), None);
        self.sink.statement(check);
    }
}
