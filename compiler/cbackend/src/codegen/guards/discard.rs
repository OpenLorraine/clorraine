//! Guarded value rendering and discarded statement expressions.

use clc_front::backend::ast::BinaryOp;
use clc_front::backend::ir::{Value, ValueKind};

use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// Renders a value whose evaluation is conditional, with its guards
    /// embedded as expressions.
    ///
    /// A short-circuit operand is evaluated only when its controlling test
    /// holds, so its guard cannot be a statement before the enclosing
    /// construct. The guard becomes a comma operand: it traps when the check
    /// fails and evaluates to a harmless value otherwise. A nested `&&`, `||`,
    /// or `?:` keeps its own conditional guards nested inside the same
    /// expression.
    pub(in crate::codegen) fn guarded_value(&self, value: &Value) -> String {
        if self.is_prefilled_materialization(value) {
            return self.value(value);
        }
        match &value.kind {
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd,
                left,
                right,
            } => format!(
                "({} ? {} : 0)",
                self.guarded_value(left),
                self.guarded_value(right)
            ),
            ValueKind::Binary {
                op: BinaryOp::LogicalOr,
                left,
                right,
            } => format!(
                "({} ? 1 : {})",
                self.guarded_value(left),
                self.guarded_value(right)
            ),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let result = self.substitute(&value.ty);
                format!(
                    "({} ? {} : {})",
                    self.guarded_value(condition),
                    self.conditional_arm(then_value, &result),
                    self.conditional_arm(else_value, &result)
                )
            }
            _ => {
                let (rendered, guards) = self.guarded_parts(value);
                if guards.is_empty() {
                    rendered
                } else {
                    format!("(({}), {})", guards.join(", "), rendered)
                }
            }
        }
    }

    /// Stores one arm of a statement-filled conditional.
    ///
    /// The arm's guards and deferred effects run inside the branch, then the
    /// arm's value is copied to the destination. A nested conditional recurses
    /// so its condition is evaluated only on the selected path.
    pub(super) fn emit_statement_discard_arm(&mut self, destination_c: &str, arm: &Value) {
        let saved = self.eager_guards;
        self.eager_guards = false;
        self.emit_statement_discard_arm_inner(destination_c, arm);
        self.eager_guards = saved;
    }

    /// The arm walk behind [`Self::emit_statement_discard_arm`].
    fn emit_statement_discard_arm_inner(&mut self, destination_c: &str, arm: &Value) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("        if ({condition_c}) {{"));
            self.emit_statement_discard_arm(destination_c, then_value);
            self.push("        } else {");
            self.emit_statement_discard_arm(destination_c, else_value);
            self.push("        }");
            return;
        }
        self.emit_guards(arm);
        self.push(&format!("        {destination_c} = {};", self.value(arm)));
    }

    /// Fills a temporary with a value whose deferred effects need statements.
    ///
    /// A `&&`/`||` keeps the right side on the left's path; every other shape
    /// emits its ordinary guards (which run a `DiscardThen` effect where it
    /// stands) and then stores the value. The destination is a scalar
    /// temporary, so the chosen value is copied and the effects are not
    /// rendered a second time.
    pub(super) fn emit_statement_discard_fill(&mut self, destination_c: &str, value: &Value) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("    if ({condition_c}) {{"));
            self.emit_statement_discard_arm(destination_c, then_value);
            self.push("    } else {");
            self.emit_statement_discard_arm(destination_c, else_value);
            self.push("    }");
            return;
        }
        if let ValueKind::Binary {
            op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
            left,
            right,
        } = &value.kind
        {
            let and = matches!(
                value.kind,
                ValueKind::Binary {
                    op: BinaryOp::LogicalAnd,
                    ..
                }
            );
            self.emit_guards(left);
            let left_c = self.value(left);
            self.push(&format!("    if ({left_c}) {{"));
            if and {
                self.emit_deferred_guards(right);
                self.push(&format!("        {destination_c} = {};", self.value(right)));
            } else {
                self.push(&format!("        {destination_c} = 1;"));
            }
            self.push("    } else {");
            if and {
                self.push(&format!("        {destination_c} = 0;"));
            } else {
                self.emit_deferred_guards(right);
                self.push(&format!("        {destination_c} = {};", self.value(right)));
            }
            self.push("    }");
            return;
        }
        self.emit_guards(value);
        self.push(&format!("    {destination_c} = {};", self.value(value)));
    }
}
