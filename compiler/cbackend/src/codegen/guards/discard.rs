//! Guarded value rendering and discarded statement expressions.

use clc_front::backend::ast::BinaryOp;
use clc_front::backend::ir::{Value, ValueKind, TemplatePart};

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

    /// Emits one value's effects as statements on the current path.
    ///
    /// A conditional arm can carry statements inside its branch, so a
    /// materialized fresh value uses the ordinary fill and statement-form
    /// release, including a growable container whose element loop has no C
    /// expression form. A conditional recurses in an `if`/`else`, so only the
    /// selected arm runs. A literal or template evaluates its parts in source
    /// order. A place projection only emits its guards.
    pub(super) fn emit_discard_effects(&mut self, value: &Value) {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.emit_guards(condition);
                let condition_c = self.value(condition);
                self.push(&format!("    if ({condition_c}) {{"));
                self.emit_discard_effects(then_value);
                self.push("    } else {");
                self.emit_discard_effects(else_value);
                self.push("    }");
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.emit_discard_effects(element);
                }
                if let Some(fill) = fill {
                    self.emit_discard_effects(fill);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.emit_discard_effects(field);
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                for piece in pieces {
                    if let TemplatePart::Placeholder { value: inner, .. } = piece {
                        self.emit_discard_effects(inner);
                    }
                }
            }
            ValueKind::DiscardThen { effects, .. } => self.emit_discard_effects(effects),
            // The ordinary fill releases the previous value with the
            // statement-form drop, so a growable container is safe across a
            // loop test. The final value's scope release is already pending.
            ValueKind::Materialize { .. } => self.emit_guards(value),
            // A projection over a fresh root carries a nested materialization
            // whose release is statement-only. The ordinary guard walk fills
            // it with the statement-form drop.
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.emit_guards(value);
                // The guard walk evaluates the index and bounds checks but
                // not the selected value, so a local base could look
                // set-but-unused to the C compiler. Taking its address keeps
                // the read without re-evaluating a side-effecting index.
                self.push(&format!("    (void)(&({}));", self.value(base)));
            }
            // A projection over a fresh root carries a nested materialization
            // whose release is statement-only. The ordinary guard walk fills
            // it with the statement-form drop.
            _ if self.needs_statement_discard(value) => self.emit_guards(value),
            _ => {
                let discarded = self.discard_expression(value);
                if discarded != "0" {
                    self.push(&format!("    {discarded};"));
                }
            }
        }
    }

    /// Renders one value's effects as an inline comma sequence.
    ///
    /// The result is a C expression that evaluates the value, discards its
    /// result, and yields `0`. A conditional keeps each arm behind the test, a
    /// literal or template evaluates its parts in source order, and a
    /// materialized value runs its guarded fill. A place is only read; no move
    /// or release of caller storage happens here.
    pub(super) fn discard_expression(&self, value: &Value) -> String {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let mut guards = Vec::new();
                self.guard_expressions(condition, &mut guards);
                let condition_c = self.value(condition);
                let then = self.discard_expression(then_value);
                let else_value = self.discard_expression(else_value);
                let selected = format!("({condition_c} ? (void)({then}) : (void)({else_value}))");
                if guards.is_empty() {
                    selected
                } else {
                    format!("(({}), {selected})", guards.join(", "))
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                let mut parts: Vec<String> = elements
                    .iter()
                    .map(|element| self.discard_expression(element))
                    .filter(|part| part != "0")
                    .collect();
                if let Some(fill) = fill {
                    let part = self.discard_expression(fill);
                    if part != "0" {
                        parts.push(part);
                    }
                }
                if parts.is_empty() {
                    "0".to_owned()
                } else {
                    format!("({})", parts.into_iter().map(|part| format!("(void)({part})")).collect::<Vec<_>>().join(", "))
                }
            }
            ValueKind::StructLit { fields, .. } => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(_, field)| self.discard_expression(field))
                    .filter(|part| part != "0")
                    .collect();
                if parts.is_empty() {
                    "0".to_owned()
                } else {
                    format!("({})", parts.into_iter().map(|part| format!("(void)({part})")).collect::<Vec<_>>().join(", "))
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                let parts: Vec<String> = pieces
                    .iter()
                    .filter_map(|piece| match piece {
                        TemplatePart::Literal(_) => None,
                        TemplatePart::Placeholder { value: inner, .. } => {
                            let part = self.discard_expression(inner);
                            (part != "0").then_some(part)
                        }
                    })
                    .collect();
                if parts.is_empty() {
                    "0".to_owned()
                } else {
                    format!("({})", parts.into_iter().map(|part| format!("(void)({part})")).collect::<Vec<_>>().join(", "))
                }
            }
            ValueKind::DiscardThen { effects, .. } => self.discard_expression(effects),
            ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::Aggregate
            | ValueKind::Temp(_)
            | ValueKind::Closure { .. } => "0".to_owned(),
            _ => {
                let (rendered, guards) = self.guarded_parts(value);
                if guards.is_empty() {
                    format!("(void)({rendered})")
                } else {
                    format!("(({}), (void)({rendered}))", guards.join(", "))
                }
            }
        }
    }
}
