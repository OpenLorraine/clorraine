//! Planned runtime-check rendering.
//!
//! A check carries no formula decision in the backend: the concrete planner
//! stores a pure condition (or an explicit omission) in the body plan, and
//! this module renders that condition for a standalone check statement or for
//! a guard embedded in a conditionally evaluated expression.

use clc_front::backend::ast::{BinaryOp, UnaryOp};
use clc_front::backend::ir::{CheckCode, PlannedCheck, Value, ValueKind};
use clc_front::backend::span::Span;

impl<'a> super::Emitter<'a> {
    /// The planned check decision of one checkable value operand.
    pub(in crate::codegen) fn planned_value_check(&self, value: &Value) -> Option<&PlannedCheck> {
        let plan = self.body_plan?;
        let site = self.sites.site(value)?;
        plan.value_check(site)
    }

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

    /// The concrete fault condition text for a `slice` call.
    ///
    /// Module-initializer lowering has no prepared body plan, so it builds the
    /// shared concrete slice condition at the call site.
    pub(in crate::codegen) fn slice_guard_condition_text(&self, args: &[Value]) -> Option<String> {
        let source = args.first()?;
        let lo = args.get(1)?;
        let hi = args.get(2)?;
        let condition = clc_front::backend::ir::slice_check_condition(source, lo, hi)?;
        Some(self.condition_text(&condition))
    }

    /// Emits the concrete slice guard statement for module initializers.
    pub(in crate::codegen) fn emit_slice_guard_condition(&mut self, args: &[Value]) {
        if let Some(condition) = self.slice_guard_condition_text(args) {
            self.push(&format!(
                "    if ({condition}) cl_trap(\"E11211\", \"index out of range\");"
            ));
        }
    }

    /// Emits the deferred fills of every materialized operand in a planned
    /// condition, including operands on the right of a logical operator.
    fn emit_condition_fills(&mut self, condition: &Value) {
        match &condition.kind {
            ValueKind::Materialize { .. } => self.emit_guards(condition),
            ValueKind::Binary { left, right, .. } => {
                self.emit_condition_fills(left);
                self.emit_condition_fills(right);
            }
            ValueKind::Unary { operand, .. }
            | ValueKind::Cast { value: operand, .. }
            | ValueKind::Member { base: operand, .. }
            | ValueKind::IsNaN(operand) => self.emit_condition_fills(operand),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.emit_condition_fills(condition);
                self.emit_condition_fills(then_value);
                self.emit_condition_fills(else_value);
            }
            _ => {}
        }
    }

    /// Emits one planned runtime check at its statement's source line.
    pub(in crate::codegen) fn emit_check(&mut self, span: Span, code: CheckCode, condition: &Value) {
        self.emit_condition_fills(condition);
        self.emit_guards(condition);
        self.emit_line_directive(span);
        let condition_c = self.condition_text(condition);
        self.push(&format!(
            "    if ({condition_c}) cl_trap(\"{}\", \"{}\");",
            code.diagnostic(),
            code.message()
        ));
    }

    /// Emits the planned statement guard of one checkable value operand.
    pub(in crate::codegen) fn emit_planned_value_guard(&mut self, value: &Value) {
        let Some(planned) = self.planned_value_check(value) else {
            return;
        };
        let code = planned.code;
        let Some(condition) = planned.condition.as_ref() else {
            return;
        };
        let condition_c = self.condition_text(condition);
        self.push(&format!(
            "    if ({condition_c}) cl_trap(\"{}\", \"{}\");",
            code.diagnostic(),
            code.message()
        ));
    }

    /// The inline trap expression of one checkable value operand, when the
    /// concrete plan keeps a nonzero fault condition.
    pub(in crate::codegen) fn planned_trap_expression(&self, value: &Value) -> Option<String> {
        let planned = self.planned_value_check(value)?;
        let condition = planned.condition.as_ref()?;
        let condition_c = self.condition_text(condition);
        Some(format!(
            "(({condition_c}) ? (cl_trap(\"{}\", \"{}\"), 0) : 1)",
            planned.code.diagnostic(),
            planned.code.message()
        ))
    }
}
