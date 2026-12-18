//! Plain value parts and their always-evaluated guard expressions.

use clc_front::backend::ast::BinaryOp;
use clc_front::backend::ir::{Operation, Value, ValueKind, TemplatePart};

use super::Emitter;
use self::checks::trap_expression;

mod checks;
mod discard;
mod emit;
mod move_expr;
mod storage;

impl<'a> Emitter<'a> {
    /// The plain rendering of a value and its always-evaluated operand guards.
    ///
    /// The guards — a materialize fill, a bounds or division trap — run once,
    /// ahead of the value they check; the rendering itself is the plain
    /// expression a caller may read again. A null guard's test reads the
    /// rendering twice, so separating the two keeps the guards from running
    /// twice.
    /// Emits the checks of a value evaluated only on a conditional path.
    ///
    /// A conditional arm is lowered in deferred mode, so the front end has not
    /// emitted `Statement::Check` statements for its checks; the guard walk
    /// keeps classifying them.
    pub(in crate::codegen) fn emit_deferred_guards(&mut self, value: &Value) {
        let saved = self.eager_guards;
        self.eager_guards = false;
        self.emit_guards(value);
        self.eager_guards = saved;
    }

    /// The plain rendering of a value and its always-evaluated operand guards.
    pub(super) fn guarded_parts(&self, value: &Value) -> (String, Vec<String>) {
        let mut guards: Vec<String> = Vec::new();
        self.guard_expressions(value, &mut guards);
        (self.value(value), guards)
    }

    /// Collects the guard expressions of a value's always-evaluated part.
    ///
    /// The right operand of a logical operator and the arms of `?:` are left
    /// out because [`Self::guarded_value`] embeds their guards where the
    /// operand is actually evaluated.
    fn guard_expressions(&self, value: &Value, out: &mut Vec<String>) {
        match &value.kind {
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                left,
                ..
            }
            | ValueKind::Conditional {
                condition: left, ..
            } => self.guard_expressions(left, out),
            ValueKind::Binary { op, left, right } => {
                self.guard_expressions(left, out);
                self.guard_expressions(right, out);
                if matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                    if self.body_plan.is_some() {
                        if let Some(expression) = self.planned_trap_expression(value) {
                            out.push(expression);
                        }
                    } else if let Some(condition) = self.division_guard_condition(left, right) {
                        out.push(trap_expression(&condition, "E11210", "integer division by zero"));
                    }
                }
            }
            ValueKind::Index { base, index } => {
                self.guard_expressions(base, out);
                self.guard_expressions(index, out);
                if self.body_plan.is_some() {
                    if let Some(expression) = self.planned_trap_expression(value) {
                        out.push(expression);
                    }
                } else if let Some(condition) = self.bounds_guard_condition(base, index) {
                    out.push(trap_expression(&condition, "E11211", "index out of range"));
                }
            }
            ValueKind::Cast { value: inner, .. } => {
                self.guard_expressions(inner, out);
                let target = self.substitute(&value.ty);
                let source = self.substitute(&inner.ty);
                if target.is_integer() && source.is_numeric() && !source.is_integer() {
                    if self.body_plan.is_some() {
                        if let Some(expression) = self.planned_trap_expression(value) {
                            out.push(expression);
                        }
                    } else if let Some(condition) = self.float_guard_condition(inner, &target) {
                        out.push(trap_expression(
                            &condition,
                            "E11212",
                            "float-to-integer conversion out of range",
                        ));
                    }
                }
            }
            ValueKind::Unary { operand, .. } => self.guard_expressions(operand, out),
            ValueKind::Member { base, .. } => self.guard_expressions(base, out),
            ValueKind::Call {
                args, receiver, ..
            } => {
                if let Some(receiver) = receiver {
                    self.guard_expressions(receiver, out);
                }
                for arg in args {
                    self.guard_expressions(arg, out);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.guard_expressions(field, out);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.guard_expressions(element, out);
                }
                if let Some(fill) = fill {
                    self.guard_expressions(fill, out);
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                for piece in pieces {
                    if let TemplatePart::Placeholder { value: inner, .. } = piece {
                        self.guard_expressions(inner, out);
                    }
                }
            }
            ValueKind::Text { value: inner, .. } => self.guard_expressions(inner, out),
            ValueKind::Len { value: inner, .. } => self.guard_expressions(inner, out),
            ValueKind::RawView { pointer, length, .. } => {
                self.guard_expressions(pointer, out);
                self.guard_expressions(length, out);
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.guard_expressions(source, out);
                self.guard_expressions(lo, out);
                self.guard_expressions(hi, out);
                if self.body_plan.is_some() {
                    if let Some(expression) = self.planned_trap_expression(value) {
                        out.push(expression);
                    }
                } else {
                    let args = [
                        source.as_ref().clone(),
                        lo.as_ref().clone(),
                        hi.as_ref().clone(),
                    ];
                    if let Some(condition) = self.slice_guard_condition_text(&args) {
                        out.push(trap_expression(&condition, "E11211", "index out of range"));
                    }
                }
            }
            ValueKind::Intrinsic { name, args, .. } => {
                for arg in args {
                    self.guard_expressions(arg, out);
                }
                if name == "slice" {
                    if self.body_plan.is_some() {
                        if let Some(expression) = self.planned_trap_expression(value) {
                            out.push(expression);
                        }
                    } else if let Some(condition) = self.slice_guard_condition_text(args) {
                        out.push(trap_expression(&condition, "E11211", "index out of range"));
                    }
                }
            }
            ValueKind::DiscardThen { effects, value } => {
                let discarded = self.discard_expression(effects);
                if discarded != "0" {
                    out.push(discarded);
                }
                self.guard_expressions(value, out);
            }
            // A materialized operand inside a conditionally evaluated value
            // (a short-circuit operand or a `?:` arm) carries its side effect
            // as an expression, so it runs only on that path. A fixed-array
            // call writes through its hidden out-parameter, so the guard
            // expression is the call itself; every guard's value is discarded
            // ahead of the guarded value, so no result expression is needed.
            ValueKind::Materialize {
                temp,
                destination: destination_place,
                value: inner,
                move_outs,
                value_move_outs,
                adopting,
            } => {
                if self.is_prefilled_materialization(value) {
                    return;
                }
                // The carried value's type can still be opaque in a generic
                // body — an unresolved conditional take's selected member —
                // so the expression fill resolves it through the value the
                // instance substitutes, exactly as the declaration does.
                let inner_ty = self.resolved_value_ty(inner);
                let destination = self.materialize_destination(*temp, destination_place);
                let fill = self.value_plan(value);
                let fill_site = self.sites.site(value).cloned();
                let conditional_needs_stores = matches!(
                    &inner.kind,
                    ValueKind::Conditional {
                        then_value,
                        else_value,
                        ..
                    } if self.conditional_struct_needs_stores(
                        &inner_ty,
                        then_value,
                        else_value
                    )
                );
                let stored_conditional = !inner_ty.is_fixed_array()
                    && matches!(inner.kind, ValueKind::Conditional { .. })
                    && (self.planned_only(fill.map(|ops| ops.iter().any(|op| matches!(op, Operation::Store { transfer: true, .. })))) || conditional_needs_stores);
                if let (
                    true,
                    ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    },
                ) = (stored_conditional, &inner.kind)
                {
                    // The conditional moves or copies its chosen arm (a
                    // duplicable struct copies). Its condition's guards embed
                    // with the store expression, and each arm's guards embed
                    // where the arm is evaluated, so nothing is hoisted out
                    // of the conditionally evaluated path. An adopting
                    // carrier's consumer owns the value, so a re-fill must not
                    // release the previous value; the consumer's own cleanup
                    // is the sole owner.
                    if !*adopting {
                        let recipe = fill.and_then(|ops| super::plan::released_recipe(ops, |_| true));
                        debug_assert!(recipe.is_none_or(|recipe| self.releases_type(recipe, &inner_ty)), "a re-fill releases its value's recipe");
                        if let Some(drop) = recipe.and_then(|recipe| self.release_expr_text(&destination, recipe)) {
                            // A release with no work renders the explicit
                            // no-effect marker; a bare `0` comma operand warns
                            // under `-Werror=unused-value`.
                            if drop != "0" {
                                out.push(drop);
                            }
                        }
                    }
                    out.push(self.conditional_move_expr(
                        &destination,
                        &inner_ty,
                        condition,
                        then_value,
                        else_value,
                    ));
                } else {
                    // A deferred literal embeds each element's or field's own
                    // guards in its store, so walking the literal here would
                    // materialize a side-effecting element twice and empty a
                    // `take` source before the second evaluation. The previous
                    // temporary is dropped before the element stores run,
                    // unless the carrier is adopting: its consumer owns the
                    // value, so a re-fill must not release what the consumer
                    // stored.
                    // A fixed-array value that is not a call embeds its own
                    // guards in its store text: the row core renders each
                    // arm's and each element's guards where the value is
                    // evaluated, so walking the value here would run them a
                    // second time. A call keeps the walk because its
                    // arguments' guards are not part of the call text.
                    let literal_stores = inner_ty.is_fixed_array()
                        && !matches!(
                            &inner.kind,
                            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
                        );
                    let struct_store = match &inner.kind {
                        ValueKind::StructLit { name, fields }
                            if self.struct_literal_needs_guard_stores(name, &inner_ty, fields) =>
                        {
                            self.struct_assign_expr(&destination, &inner_ty, name, fields)
                        }
                        _ => None,
                    };
                    if !literal_stores && struct_store.is_none() {
                        self.guard_expressions(inner, out);
                    }
                    let recipe = fill.and_then(|ops| super::plan::released_recipe(ops, |_| true));
                    if let (false, Some(recipe)) = (*adopting, recipe) {
                        debug_assert!(self.releases_type(recipe, &inner_ty), "a re-fill releases its value's recipe");
                        if let Some(drop) = self.release_expr_text(&destination, recipe) {
                            out.push(drop);
                        }
                    }
                    let stored = match struct_store {
                        Some(stored) => stored,
                        None => match &inner.kind {
                            ValueKind::Call {
                                callee,
                                type_args,
                                args,
                                receiver,
                            } if inner_ty.is_fixed_array() => self.call_with_destination_form(
                                self.call_form(inner),
                                callee,
                                &self.value_call_type_args(inner, type_args),
                                args,
                                receiver.as_deref(),
                                &destination,
                            ),
                            // A fixed-array closure call in a conditionally
                            // evaluated operand also writes through its hidden
                            // destination, taken after the environment and the
                            // lambda's own arguments.
                            ValueKind::ClosureCall { callable, args }
                                if inner_ty.is_fixed_array() =>
                            {
                                self.closure_call_with_destination(
                                    inner,
                                    callable,
                                    args,
                                    Some(&destination),
                                )
                            }
                            ValueKind::ArrayLit { elements, fill }
                                if inner_ty.is_fixed_array() =>
                            {
                                self.array_assign_expr(&destination, &inner_ty, elements, fill)
                                    .unwrap_or_else(|| {
                                        format!("({destination} = {})", self.value(inner))
                                    })
                            }
                            // A fixed-array value with no simpler expression
                            // form — a conditional of places or calls, or a
                            // place projection — fills the destination through
                            // the row core: each arm copies on its own path, a
                            // call arm passes the hidden destination, and a
                            // place source empties once the bytes travel.
                            _ if inner_ty.is_fixed_array() => self
                                .array_row_expr(&destination, &inner_ty, inner)
                                .unwrap_or_else(|| {
                                    format!("({destination} = {})", self.value(inner))
                                }),
                            // An integer update reads and writes its place
                            // once, through the unsigned form, and leaves its
                            // result in the temporary.
                            _ => match self.integer_update(inner) {
                                Some(update) => self.update_fill_expression(&destination, &update),
                                None => format!("({destination} = {})", self.value(inner)),
                            },
                        },
                    };
                    out.push(stored);
                }
                // The call runs only when this operand is evaluated, so its
                // `take` move-outs are emptied here, after the store. Only an
                // owning place is emptied: a duplicable instance leaves the
                // caller its copy.
                for place in move_outs {
                    if !self.planned_only(self.fill_clears_place(fill, place)) {
                        continue;
                    }
                    out.push(self.place_move_zero_expr(place));
                }
                // A consumed value that names no place is emptied through its
                // own address in the same comma sequence, after the call.
                for (index, value) in value_move_outs.iter().enumerate() {
                    let ty = self.resolved_value_ty(value);
                    let planned = self.fill_clears_value(fill, fill_site.as_ref(), index);
                    if !self.planned_only(planned) {
                        continue;
                    }
                    if let Some(move_out) = self.storage_move_zero_expr(value, &ty) {
                        out.push(move_out);
                    }
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.guard_expressions(capture, out);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.guard_expressions(callable, out);
                for arg in args {
                    self.guard_expressions(arg, out);
                }
            }
            _ => {}
        }
    }
}
