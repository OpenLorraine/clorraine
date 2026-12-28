//! Explicit control-flow lowering for checks in deferred operands.
//!
//! A short-circuit right operand or a conditional arm is lowered in deferred
//! mode, so its runtime checks cannot be emitted as statements while the arm
//! is lowered. When the enclosing value reaches an eager position, this module
//! lowers the branch structure into explicit blocks: the condition is stored
//! once, each arm runs only in its own block, its checked operations become
//! planned `Statement::Check` statements followed by an assignment into a
//! result temporary, and the join selects the temporary. Pure conditionals
//! without checkable operations keep their compact expression form.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Emits explicit planned checks for every checked operation inside a
    /// store-target value, in source order.
    pub(in crate::own) fn emit_guard_checks(&mut self, value: &Value) {
        if pending_marker_id(value).is_some() {
            let _ = self.settle_deferred_value(value.clone());
            return;
        }
        match &value.kind {
            ValueKind::Index { base, index } => {
                self.emit_guard_checks(base);
                self.emit_guard_checks(index);
                let check_base = self.guard_check_operand(base);
                let check_index = self.guard_check_operand(index);
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::Bounds,
                    operands: crate::ir::CheckOperands::Bounds {
                        base: check_base,
                        index: check_index,
                    },
                });
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::Div | BinaryOp::Rem),
                left,
                right,
            } => {
                self.emit_guard_checks(left);
                self.emit_guard_checks(right);
                let dividend = self.guard_check_operand(left);
                let divisor = self.guard_check_operand(right);
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::Division,
                    operands: crate::ir::CheckOperands::Division {
                        dividend,
                        divisor,
                    },
                });
                let _ = op;
            }
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                left,
                ..
            } => self.emit_guard_checks(left),
            ValueKind::Binary { left, right, .. } => {
                self.emit_guard_checks(left);
                self.emit_guard_checks(right);
            }
            ValueKind::Cast { value: inner, .. } => {
                self.emit_guard_checks(inner);
                let target = value.ty.clone();
                let source = inner.ty.clone();
                if super::checks::cast_may_need_float_check(&target, &source) {
                    let value = self.guard_check_operand(inner);
                    self.emit(Statement::Check {
                        code: crate::ir::CheckCode::FloatRange,
                        operands: crate::ir::CheckOperands::FloatRange {
                            value,
                            target,
                        },
                    });
                }
            }
            ValueKind::Unary { operand, .. } => self.emit_guard_checks(operand),
            ValueKind::Member { base, .. } => self.emit_guard_checks(base),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.emit_guard_checks(condition);
                self.emit_guard_checks(then_value);
                self.emit_guard_checks(else_value);
            }
            _ => {}
        }
    }

    /// Returns a pure check operand for a store-target guard.
    ///
    /// A nested index chain keeps its place form so concrete type resolution
    /// still sees each projection; other non-pure operands are materialized.
    fn guard_check_operand(&mut self, value: &Value) -> Value {
        if Self::is_check_pure_value(value) {
            return value.clone();
        }
        if let Some(place) = self.value_place(value) {
            return Value::new(value.ty.clone(), ValueKind::Place(place));
        }
        self.purify_check_operand(value.clone())
    }

    /// Splits an eagerly lowered conditional or short-circuit whose deferred
    /// branches carry runtime checks or effects into explicit blocks.
    pub(in crate::own) fn split_eager_check_value(&mut self, value: Value) -> Value {
        match &value.kind {
            ValueKind::Conditional { .. } => {
                let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = value.kind
                else {
                    unreachable!()
                };
                if !self.split_safe_branch_work(&then_value) && !self.split_safe_branch_work(&else_value) {
                    return Value::new(
                        value.ty,
                        ValueKind::Conditional {
                            condition,
                            then_value,
                            else_value,
                        },
                    );
                }
                self.build_conditional_check_cfg(
                    value.ty,
                    *condition,
                    *then_value,
                    *else_value,
                    false,
                )
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                ..
            } => {
                let op = *op;
                let ValueKind::Binary { left, right, .. } = value.kind else {
                    unreachable!()
                };
                if !self.split_safe_branch_work(&right) {
                    return Value::new(
                        value.ty,
                        ValueKind::Binary { op, left, right },
                    );
                }
                self.build_logical_check_cfg(value.ty, op, *left, *right, false)
            }
            _ => value,
        }
    }

    /// Settles a deferred value in the current block so every check it carries
    /// is emitted as a planned statement on the path that evaluates it.
    pub(in crate::own) fn settle_deferred_value(&mut self, value: Value) -> Value {
        if pending_marker_id(&value).is_some() {
            return self.settle_pending_fill(value);
        }
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition = self.settle_operand_effect(*condition);
                if self.split_safe_branch_work(&then_value)
                    || self.split_safe_branch_work(&else_value)
                    || self.split_pure_branch_work(&then_value)
                    || self.split_pure_branch_work(&else_value)
                {
                    return self.build_conditional_check_cfg(
                        ty,
                        condition,
                        *then_value,
                        *else_value,
                        true,
                    );
                }
                let conditional = Value::new(
                    ty.clone(),
                    ValueKind::Conditional {
                        condition: Box::new(condition),
                        then_value,
                        else_value,
                    },
                );
                if Self::value_needs_effect_split(&conditional) {
                    let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = conditional.kind
                    else {
                        unreachable!("the guard matched a conditional");
                    };
                    return self.settle_conditional_read(
                        ty,
                        *condition,
                        *then_value,
                        *else_value,
                        true,
                    );
                }
                conditional
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                left,
                right,
            } => {
                let left = self.settle_operand_effect(*left);
                if self.split_safe_branch_work(&right)
                    || self.split_pure_branch_work(&right)
                    || Self::value_contains_materialize(&right)
                {
                    return self.build_logical_check_cfg(ty, op, left, *right, true);
                }
                Value::new(
                    ty,
                    ValueKind::Binary {
                        op,
                        left: Box::new(left),
                        right,
                    },
                )
            }
            ValueKind::Binary { op, left, right }
                if matches!(op, BinaryOp::Div | BinaryOp::Rem) =>
            {
                let zero = ty.is_integer()
                    && super::checks::constant_zero_divisor(&right);
                let left = self.settle_check_operand(*left);
                let right = self.settle_check_operand(*right);
                let right = if zero {
                    Value::new(right.ty.clone(), ValueKind::Int(0))
                } else {
                    right
                };
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::Division,
                    operands: crate::ir::CheckOperands::Division {
                        dividend: left.clone(),
                        divisor: right.clone(),
                    },
                });
                let operation = Value::new(
                    ty.clone(),
                    ValueKind::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                );
                self.materialize_check_result(operation)
            }
            ValueKind::Index { base, index } => {
                let base = if self.reads_owner_in_place(&base) {
                    self.settle_call_operand(*base)
                } else {
                    self.settle_check_operand(*base)
                };
                let index = self.settle_check_operand(*index);
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::Bounds,
                    operands: crate::ir::CheckOperands::Bounds {
                        base: base.clone(),
                        index: index.clone(),
                    },
                });
                let operation = Value::new(
                    ty.clone(),
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                );
                self.materialize_check_result(operation)
            }
            ValueKind::Cast { to, value: inner } => {
                let float_to_int = super::checks::cast_may_need_float_check(&ty, &inner.ty);
                let inner = if float_to_int {
                    self.settle_check_operand(*inner)
                } else {
                    self.settle_operand_effect(*inner)
                };
                if !float_to_int {
                    return Value::new(
                        ty,
                        ValueKind::Cast {
                            to,
                            value: Box::new(inner),
                        },
                    );
                }
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::FloatRange,
                    operands: crate::ir::CheckOperands::FloatRange {
                        value: inner.clone(),
                        target: ty.clone(),
                    },
                });
                let operation = Value::new(
                    ty.clone(),
                    ValueKind::Cast {
                        to,
                        value: Box::new(inner),
                    },
                );
                self.materialize_check_result(operation)
            }
            ValueKind::Binary { op, left, right } => {
                let left = self.settle_operand_effect(*left);
                let right = self.settle_operand_effect(*right);
                Value::new(
                    ty,
                    ValueKind::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                )
            }
            ValueKind::Unary { op, operand } if op.is_update() => {
                let place = self.settle_update_lvalue(*operand);
                self.emit_update_statements(op, place, ty)
            }
            ValueKind::Unary { op, operand } => {
                // The operand of an address is a place, not a value: a
                // temporary would hold a copy and lend its own address.
                let operand = match op {
                    UnaryOp::AddressOf => self.settle_call_operand(*operand),
                    _ => self.settle_operand_effect(*operand),
                };
                Value::new(
                    ty,
                    ValueKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Member { base, name } => {
                // A literal the member is read from owns its other fields, so
                // it is bound to an owner the statement releases.
                let bound = self.bind_residual_projection_root(Value::new(ty.clone(), ValueKind::Member { base, name }));
                let ValueKind::Member { base, name } = bound.kind else {
                    unreachable!("the projection shape is preserved");
                };
                self.settle_field_read(ty, *base, name)
            }
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                if callee == "$cl_closure_call__" {
                    let mut args = args.into_iter();
                    let callable = args.next().map(|callable| {
                        let callable = self.settle_deferred_value(callable);
                        if matches!(&callable.kind, ValueKind::Call { callee, .. } if callee.starts_with("$cl_closure__")) {
                            callable
                        } else {
                            self.ensure_pure_operand(callable)
                        }
                    });
                    let rest: Vec<Value> = args.map(|arg| self.settle_call_operand(arg)).collect();
                    let mut settled = Vec::with_capacity(rest.len() + 1);
                    if let Some(callable) = callable {
                        settled.push(callable);
                    }
                    settled.extend(rest);
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee,
                            type_args,
                            args: settled,
                            receiver,
                        },
                    );
                }
                let receiver =
                    receiver.map(|receiver| Box::new(self.settle_call_operand(*receiver)));
                let args = args
                    .into_iter()
                    .map(|arg| self.settle_call_operand(arg))
                    .collect();
                Value::new(
                    ty,
                    ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    },
                )
            }
            ValueKind::StructLit { name, fields } => {
                let value = Value::new(ty, ValueKind::StructLit { name, fields });
                self.settle_branch_expression(value, false, true)
            }
            ValueKind::ArrayLit { elements, fill } => {
                let value = Value::new(ty, ValueKind::ArrayLit { elements, fill });
                self.settle_branch_expression(value, false, true)
            }
            ValueKind::SliceView {
                source,
                lo,
                hi,
                element,
                form,
            } => {
                let source = self.settle_slice_source(*source);
                let lo = self.settle_check_operand(*lo);
                let hi = self.settle_check_operand(*hi);
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::Bounds,
                    operands: crate::ir::CheckOperands::SliceRange {
                        source: Self::range_check_source(&source),
                        lo: lo.clone(),
                        hi: hi.clone(),
                    },
                });
                let operation = Value::new(
                    ty.clone(),
                    ValueKind::SliceView {
                        source: Box::new(source),
                        lo: Box::new(lo),
                        hi: Box::new(hi),
                        element,
                        form,
                    },
                );
                self.materialize_check_result(operation)
            }
            ValueKind::RawView {
                kind,
                element,
                pointer,
                length,
            } => {
                let pointer = self.settle_operand_effect(*pointer);
                let length = self.settle_operand_effect(*length);
                Value::new(
                    ty,
                    ValueKind::RawView {
                        kind,
                        element,
                        pointer: Box::new(pointer),
                        length: Box::new(length),
                    },
                )
            }
            ValueKind::Len { value: inner, form } => {
                let inner = match form {
                    ir::LenForm::Extent(_) => Box::new(self.run_len_operand(*inner)),
                    ir::LenForm::Unresolved => {
                        if Self::len_operand_has_effect(form, &inner) {
                            Box::new(self.settle_operand_effect(*inner))
                        } else {
                            inner
                        }
                    }
                    ir::LenForm::Zero => inner,
                    _ => Box::new(self.settle_read_source(*inner)),
                };
                Value::new(
                    ty,
                    ValueKind::Len {
                        value: inner,
                        form,
                    },
                )
            }
            ValueKind::IsNaN(inner) => {
                let inner = self.settle_operand_effect(*inner);
                Value::new(ty, ValueKind::IsNaN(Box::new(inner)))
            }
            other => Value::new(ty, other),
        }
    }

    /// Settles one pending fill into explicit statements and returns its
    /// target value (a real temporary or the destination place).
    fn settle_pending_fill(&mut self, value: Value) -> Value {
        let marker = pending_marker_id(&value).expect("a pending marker");
        let ty = value.ty;
        let fill = {
            let entry = self
                .pending_fills
                .get_mut(&marker)
                .expect("a pending fill exists for its marker");
            if entry.settled {
                let target = entry.target.clone();
                return match target {
                    PendingTarget::Temp(temp) => Value::new(ty, ValueKind::Temp(temp)),
                    PendingTarget::Place(place) => Value::new(ty, ValueKind::Place(place)),
                };
            }
            entry.settled = true;
            entry.clone()
        };
        let PendingFill {
            target,
            value: inner,
            move_outs,
            value_move_outs,
            adopting,
            ..
        } = fill;
        if let PendingTarget::Temp(temp) = &target {
            if !adopting
                && matches!(&inner.kind, ValueKind::Unary { op, .. } if op.is_update())
            {
                let inner_ty = inner.ty.clone();
                let ValueKind::Unary { op, operand } = inner.kind else {
                    unreachable!("the guard matched an update");
                };
                let place = self.settle_update_lvalue(*operand);
                let result = self.emit_update_into(*temp, op, place, inner_ty);
                for place in move_outs {
                    self.emit(Statement::MoveOut { place });
                }
                for value in value_move_outs {
                    let value = self.settle_deferred_value(value);
                    self.emit(Statement::MoveOutValue { value });
                }
                return result;
            }
        }
        if matches!(&inner.kind, ValueKind::Conditional { .. }) {
            let ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } = inner.kind
            else {
                unreachable!("the guard matched a conditional");
            };
            return self.settle_materialized_conditional(
                ty,
                target,
                *condition,
                *then_value,
                *else_value,
                adopting,
                move_outs,
                value_move_outs,
            );
        }
        // A part behind a pointer that the fill moves out is emptied where it was
        // read, not in a copy of it.
        let moved_whole = deref_rooted(&inner) && value_move_outs.contains(&inner);
        let inner_ty = inner.ty;
        let kind = inner.kind;
        let inner = if matches!(
            &kind,
            ValueKind::Index { .. }
                | ValueKind::Member { .. }
                | ValueKind::Cast { .. }
                | ValueKind::Binary {
                    op: BinaryOp::Div | BinaryOp::Rem,
                    ..
                }
        ) {
            self.settle_branch_expression(Value::new(inner_ty.clone(), kind), true, true)
        } else {
            self.settle_deferred_value(Value::new(inner_ty.clone(), kind))
        };
        let target = match target {
            PendingTarget::Temp(temp) => Place {
                base: ir::PlaceBase::Temp(temp),
                projections: Vec::new(),
                ty: if is_view(&ty) { ty.clone() } else { inner.ty.clone() },
            },
            PendingTarget::Place(place) => place,
        };
        let target_temp = match (&target.base, target.projections.is_empty()) {
            (ir::PlaceBase::Temp(temp), true) => Some(*temp),
            _ => None,
        };
        if let Some(temp) = target_temp {
            self.note_carried_owners(temp, &inner, &ty);
        }
        let inner_loan_temps = if target_temp.is_some() {
            self.lowered_temp_owners(&inner)
        } else {
            Default::default()
        };
        let result = match &target.base {
            ir::PlaceBase::Temp(temp) if target.projections.is_empty() => {
                Value::new(ty, ValueKind::Temp(*temp))
            }
            _ => Value::new(ty, ValueKind::Place(target.clone())),
        };
        if let Some(temp) = target_temp {
            if !inner_loan_temps.is_empty() {
                self.temp_loan_owners
                    .entry(temp)
                    .or_default()
                    .extend(inner_loan_temps);
            }
        }
        let read = (moved_whole && deref_rooted(&inner)).then(|| inner.clone());
        if adopting {
            self.emit(Statement::Adopt {
                target,
                value: inner,
            });
        } else {
            self.emit_assigned_into_target(&target, inner);
        }
        for place in move_outs {
            self.emit(Statement::MoveOut { place });
        }
        if let Some(value) = read {
            self.emit(Statement::MoveOutValue { value });
            return result;
        }
        for value in value_move_outs {
            let value = self.settle_deferred_value(value);
            self.emit(Statement::MoveOutValue { value });
        }
        result
    }

    /// Lowers a materialized conditional into explicit branch blocks.
    ///
    /// The condition runs once, each arm fills the materialization target on
    /// its own path, and an owned projection arm moves its selected member out
    /// of the source root. This is the evaluated-path form of a deferred
    /// conditional carrier, so the skipped arm never runs and the chosen arm
    /// releases the source it moves from only once.
    fn settle_materialized_conditional(
        &mut self,
        ty: Ty,
        target: PendingTarget,
        condition: Value,
        then_value: Value,
        else_value: Value,
        adopting: bool,
        move_outs: Vec<Place>,
        value_move_outs: Vec<Value>,
    ) -> Value {
        let (target, target_temp) = match target {
            PendingTarget::Temp(temp) => (
                Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: ty.clone(),
                },
                Some(temp),
            ),
            PendingTarget::Place(place) => (place, None),
        };
        let condition = self.settle_branch_expression(condition, false, true);
        let cond_ty = condition.ty.clone();
        let cond_value = if Self::is_settled_pure(&condition) {
            condition
        } else {
            let id = self.new_temp(cond_ty.clone());
            let place = Place {
                base: ir::PlaceBase::Temp(id),
                projections: Vec::new(),
                ty: cond_ty.clone(),
            };
            self.emit_value_into_target(place.clone(), condition, false);
            Value::new(cond_ty, ValueKind::Place(place))
        };
        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition: cond_value,
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });
        self.switch_to(then_block);
        self.store_conditional_materialize_arm(&target, target_temp, then_value, adopting);
        self.terminate(Terminator::Goto(join));
        self.switch_to(else_block);
        self.store_conditional_materialize_arm(&target, target_temp, else_value, adopting);
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
        for place in move_outs {
            self.emit(Statement::MoveOut { place });
        }
        for value in value_move_outs {
            let value = self.settle_deferred_value(value);
            self.emit(Statement::MoveOutValue { value });
        }
        match target_temp {
            Some(temp) => Value::new(ty, ValueKind::Temp(temp)),
            None => Value::new(ty, ValueKind::Place(target)),
        }
    }

    /// Stores one arm of a materialized conditional into its target.
    fn store_conditional_materialize_arm(
        &mut self,
        target: &Place,
        target_temp: Option<ir::TempId>,
        arm: Value,
        adopting: bool,
    ) {
        let arm = self.settle_branch_expression(arm, true, true);
        if let Some(temp) = target_temp {
            self.note_carried_owners(temp, &arm, &target.ty);
        }
        if adopting && target_temp.is_some_and(|temp| self.is_lent_snapshot_temp(temp)) {
            self.emit(Statement::Adopt {
                target: target.clone(),
                value: arm,
            });
        } else if is_view(&target.ty) && self.may_own(&arm.ty) {
            // The arm lends its value to the view, so the value stays.
            self.emit_assigned_into_target(target, arm);
        } else if let Some(temp) = target_temp {
            let _ = self.settle_consumed_arm(arm, Some(temp));
        } else if adopting {
            self.emit(Statement::Adopt {
                target: target.clone(),
                value: arm,
            });
        } else {
            self.emit_assigned_into_target(target, arm);
        }
    }

    /// Settles the source of a view on its evaluated path.
    ///
    /// A view of a fixed array points into the array, so the source stays the
    /// place it names once its indexes are checked.
    fn settle_slice_source(&mut self, source: Value) -> Value {
        if !source.ty.is_fixed_array() {
            return self.settle_check_operand(source);
        }
        if self.is_built_array(&source) {
            return self.settle_view_source(source);
        }
        self.settle_call_operand(source)
    }

    /// True when a value names storage: a view of it, or of a part of it, must
    /// point there, because a temporary would hold a copy.
    pub(in crate::own) fn names_storage(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Unary { op: UnaryOp::Deref, .. } => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => Self::names_storage(base),
            ValueKind::Conditional { condition, then_value, else_value } => {
                Self::is_check_pure_value(condition) && Self::names_storage(then_value) && Self::names_storage(else_value)
            }
            _ => false,
        }
    }

    /// True for a choice with an arm that names storage.
    pub(super) fn chooses_storage(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional { then_value, else_value, .. } => {
                [then_value, else_value].into_iter().any(|arm| Self::names_storage(arm) || Self::chooses_storage(arm))
            }
            _ => false,
        }
    }

    /// True for a choice whose arms are all variables of the function, or
    /// fields of them.
    pub(super) fn chooses_own_arrays(value: &Value) -> bool {
        fn is_own(value: &Value) -> bool {
            match &value.kind {
                ValueKind::Place(place) => {
                    matches!(place.base, ir::PlaceBase::Local(_) | ir::PlaceBase::Param(_))
                        && place.projections.iter().all(|step| matches!(step, ir::Projection::Field(_)))
                }
                ValueKind::Member { base, .. } => is_own(base),
                _ => false,
            }
        }
        matches!(&value.kind, ValueKind::Conditional { then_value, else_value, .. } if is_own(then_value) && is_own(else_value))
    }

    /// True when a fixed-array value names storage.
    pub(in crate::own) fn names_array_storage(value: &Value) -> bool {
        value.ty.is_fixed_array() && Self::names_storage(value)
    }

    /// Runs the checks of a conditional on the chosen path and keeps the
    /// conditional, when each arm names storage; any other value is unchanged.
    ///
    /// The source of a view takes this form, so the view points into the arm
    /// the condition chose.
    pub(in crate::own) fn settle_chosen_place(&mut self, value: Value) -> Value {
        fn places(arm: &Value) -> bool {
            match &arm.kind {
                ValueKind::Conditional { then_value, else_value, .. } => places(then_value) && places(else_value),
                _ => FunctionChecker::names_storage(arm),
            }
        }
        match value.kind {
            ValueKind::Conditional { condition, then_value, else_value }
                if places(&then_value)
                    && places(&else_value)
                    && (self.split_safe_branch_work(&then_value) || self.split_safe_branch_work(&else_value)) =>
            {
                self.settle_conditional_read(value.ty, *condition, *then_value, *else_value, true)
            }
            kind => Value { kind, ..value },
        }
    }

    /// The source of a view whose fixed array is a part of a chosen value.
    ///
    /// `(c ? a : b).f` is a part of a copy in C. The projection moves into the
    /// arms, so the view points into the value the condition chose.
    pub(in crate::own) fn bind_view_source(&mut self, source: Value) -> Value {
        let projected = matches!(source.kind, ValueKind::Member { .. } | ValueKind::Index { .. });
        if source.ty.is_fixed_array() && projected && self.roots_in_conditional(&source) {
            return self.bind_fixed_array_root(source);
        }
        source
    }

    /// True for a fixed array that a condition chose, or that is a part of such a choice.
    pub(in crate::own) fn is_chosen_array(&self, value: &Value) -> bool {
        value.ty.is_fixed_array() && self.roots_in_conditional(value)
    }

    /// True for a fixed array that has no address in C until it is settled: a
    /// chosen one, or an array literal.
    pub(in crate::own) fn is_built_array(&self, value: &Value) -> bool {
        self.is_chosen_array(value) || value.ty.is_fixed_array() && matches!(value.kind, ValueKind::ArrayLit { .. })
    }

    /// Settles the source of a view when its array is chosen or written in place,
    /// `slice(c ? a : mk(), lo, hi)`.
    ///
    /// The view reads the array the condition chose: an arm that names storage
    /// stays where it is, and a new array is stored on its path.
    pub(in crate::own) fn settle_view_source(&mut self, source: Value) -> Value {
        if !self.is_built_array(&source) {
            return source;
        }
        match source.kind {
            ValueKind::ArrayLit { .. } => self.store_new_array(source),
            ValueKind::Conditional { .. } => self.settle_chosen_read(source),
            // A part of a choice is chosen itself: `c ? rows[i].xs : other.xs`.
            _ => match self.distribute_conditional_projection(&source) {
                Some(chosen) => self.settle_chosen_read(chosen),
                None => source,
            },
        }
    }

    /// Stores a new array in a temporary, after the calls and the checks of its
    /// elements ran.
    fn store_new_array(&mut self, value: Value) -> Value {
        let settled = self.settle_deferred_value(value);
        if Self::names_storage(&settled) {
            return settled;
        }
        self.materialize_check_result(settled)
    }

    /// The value the range check of a view reads for its source.
    ///
    /// The check needs only the length, which the type of a fixed array gives,
    /// so a source that is no pure operand is not read for it.
    pub(in crate::own) fn range_check_source(source: &Value) -> Value {
        if source.ty.is_fixed_array() && !Self::is_check_pure_value(source) {
            return Value::new(source.ty.clone(), ValueKind::Aggregate);
        }
        source.clone()
    }

    /// Settles one call receiver or argument on its evaluated path.
    ///
    /// A call receiver or argument must carry no effect form, but a trapping
    /// read may stay an indexed expression once its checks are emitted. An
    /// owned element read passed to a read-only parameter stays a read of the
    /// container, with no move into a temporary, while an effect form still
    /// binds to a statement temporary at its source position.
    pub(in crate::own) fn settle_call_operand(&mut self, value: Value) -> Value {
        // A part of a choice is a part of each arm: the choice settles first,
        // each arm on its path, and the part then names the arm's storage.
        if self.reads_a_part_of_a_choice(&value) {
            let value = self.own_read_root(value);
            let settled = self.settle_operand_in_place(value);
            return self.distribute_conditional_projection(&settled).unwrap_or(settled);
        }
        self.settle_operand_in_place(value)
    }

    /// True for a field or an element of a choice between owned values.
    pub(super) fn reads_a_part_of_a_choice(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.chooses_an_owner(base) || self.reads_a_part_of_a_choice(base)
            }
            _ => false,
        }
    }

    /// True for a choice, or a part of one, with an arm that names no storage.
    pub(super) fn chooses_a_new_value(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => self.chooses_a_new_value(base),
            ValueKind::Conditional { then_value, else_value, .. } => {
                [then_value, else_value].into_iter().any(|arm| !Self::names_storage(arm) && (self.chooses_a_new_value(arm) || !self.roots_in_conditional(arm)))
            }
            _ => false,
        }
    }

    /// Moves the read of a field into the arms of a choice between variables,
    /// `(c ? p : q).n`.
    ///
    /// After a field moved out of one of them, the read has to name one field of
    /// each variable instead of a whole one.
    pub(super) fn read_part_in_arms(&self, value: Value) -> Value {
        fn names_places(value: &Value) -> bool {
            match &value.kind {
                ValueKind::Conditional { then_value, else_value, .. } => names_places(then_value) && names_places(else_value),
                _ => FunctionChecker::names_storage(value),
            }
        }
        let ValueKind::Member { base, name } = &value.kind else {
            return value;
        };
        if !self.chooses_an_owner(base) || !names_places(base) || !self.lost_another_field(base, name) {
            return value;
        }
        self.distribute_conditional_projection(&value).unwrap_or(value)
    }

    /// True when an arm of a choice names a variable that a field other than
    /// `read` has moved out of, at least at some instance.
    fn lost_another_field(&self, value: &Value, read: &str) -> bool {
        match &value.kind {
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.lost_another_field(then_value, read) || self.lost_another_field(else_value, read)
            }
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => self.lost_another_field(base, read),
            ValueKind::Place(Place { base: ir::PlaceBase::Local(name) | ir::PlaceBase::Param(name), .. }) => self
                .bindings
                .iter()
                .rposition(|binding| &binding.ir_name == name)
                .is_some_and(|id| {
                    let state = self.state.place(id);
                    let other = |step: Option<&ir::Projection>| !matches!(step, Some(ir::Projection::Field(field)) if field == read);
                    state.partial.iter().any(|field| field != read) || state.moved_if_owning.iter().any(|path| other(path.first()))
                }),
            _ => false,
        }
    }

    /// Settles a call operand whose root is settled or no choice.
    pub(super) fn settle_operand_in_place(&mut self, value: Value) -> Value {
        // A settled choice names places and has nothing left to run.
        if self.chooses_an_owner(&value) && !Self::value_has_effect_form(&value) && !Self::value_contains_materialize(&value) {
            return value;
        }
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Index { base, index } => self.settle_call_index_operand(ty, *base, *index),
            ValueKind::Member { base, name } => {
                let base = self.settle_operand_in_place(*base);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let operand = self.settle_call_operand(*operand);
                Value::new(
                    ty,
                    ValueKind::Unary {
                        op: UnaryOp::Deref,
                        operand: Box::new(operand),
                    },
                )
            }
            other => {
                let value = self.settle_deferred_value(Value::new(ty, other));
                if Self::is_call_operand_effect_free(&value) {
                    value
                } else {
                    self.materialize_check_result(value)
                }
            }
        }
    }

    /// Emits the deferred bounds checks of an indexed call operand while
    /// keeping the indexed read itself in place.
    fn settle_call_index_operand(&mut self, ty: Ty, base: Value, index: Value) -> Value {
        let base = match &base.kind {
            ValueKind::Index { .. } | ValueKind::Member { .. } | ValueKind::Unary { .. } => {
                self.settle_operand_in_place(base)
            }
            _ if self.chooses_an_owner(&base) => self.settle_operand_in_place(base),
            _ => {
                let base = self.settle_deferred_value(base);
                if Self::is_call_operand_effect_free(&base) {
                    base
                } else {
                    self.materialize_check_result(base)
                }
            }
        };
        let index = self.settle_check_operand(index);
        let fixed_array_base = matches!(
            &base.ty.kind,
            TyKind::Array { extents, .. } if extents.iter().all(Option::is_some)
        );
        let check_base = if fixed_array_base {
            if Self::is_check_pure_value(&base) {
                base.clone()
            } else {
                Value::new(base.ty.clone(), ValueKind::Aggregate)
            }
        } else if Self::is_check_pure_value(&base) {
            base.clone()
        } else if let Some(place) = self.value_place(&base) {
            Value::new(base.ty.clone(), ValueKind::Place(place))
        } else {
            self.purify_check_operand(base.clone())
        };
        let check_base = if Self::is_check_pure_value(&check_base) {
            check_base
        } else {
            self.materialize_pure_operand(check_base)
        };
        self.emit(Statement::Check {
            code: crate::ir::CheckCode::Bounds,
            operands: crate::ir::CheckOperands::Bounds {
                base: check_base,
                index: index.clone(),
            },
        });
        Value::new(
            ty,
            ValueKind::Index {
                base: Box::new(base),
                index: Box::new(index),
            },
        )
    }

    /// True when a call operand carries no effect form or update; a trapping
    /// read is allowed because its check statement runs before the call.
    fn is_call_operand_effect_free(value: &Value) -> bool {
        !Self::value_has_effect_form(value)
            && !matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
    }

    /// Settles the value a field or a length is read from.
    ///
    /// Reading a part lends the whole. A value that owns something and is an
    /// element or a field of something else stays in its place: a copy in a
    /// temporary would move it there, and the statement would release it. A
    /// choice stays a choice, see [`Self::settle_chosen_read`].
    pub(super) fn settle_read_source(&mut self, value: Value) -> Value {
        if self.reads_owner_in_place(&value) {
            let value = self.own_read_root(value);
            self.settle_call_operand(value)
        } else if self.chooses_an_owner(&value) {
            self.settle_chosen_read(value)
        } else {
            self.settle_operand_effect(value)
        }
    }

    /// Settles the read of one field, `base.name`.
    ///
    /// A field of a choice becomes the field of each arm, so the C names it in
    /// the arm's own storage.
    pub(super) fn settle_field_read(&mut self, ty: Ty, base: Value, name: String) -> Value {
        let base = self.settle_read_source(base);
        let read = Value::new(ty, ValueKind::Member { base: Box::new(base), name });
        if self.roots_in_conditional(&read) {
            return self.distribute_conditional_projection(&read).unwrap_or(read);
        }
        read
    }

    /// True when `base` is a choice, an element or a field that owns
    /// something, or a new value that does.
    pub(super) fn reads_from_an_owner(&self, base: &Value) -> bool {
        self.may_own(&base.ty) && !matches!(base.kind, ValueKind::Place(_) | ValueKind::Temp(_)) && pending_marker_id(base).is_none()
    }

    /// True for a conditional whose value owns something.
    pub(super) fn chooses_an_owner(&self, value: &Value) -> bool {
        matches!(value.kind, ValueKind::Conditional { .. }) && pending_marker_id(value).is_none() && self.may_own(&value.ty)
    }

    pub(super) fn may_own(&self, ty: &Ty) -> bool {
        !self.sema.table.duplicable(ty) || self.maybe_owns(ty)
    }

    /// Settles a choice between owned values that is only read.
    ///
    /// The condition runs once, and each arm on its own path: an arm that
    /// names storage keeps its place, and a new value gets a temporary the
    /// statement releases. The result is a choice between places, which moves
    /// nothing.
    pub(super) fn settle_chosen_read(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        let ValueKind::Conditional { condition, then_value, else_value } = value.kind else {
            return self.settle_chosen_arm(value);
        };
        let condition = self.settle_operand_effect(*condition);
        let condition = self.stored_condition(condition);
        if self.rests_in_place(&then_value) && self.rests_in_place(&else_value) {
            return Value::new(ty, ValueKind::Conditional { condition: Box::new(condition), then_value, else_value });
        }
        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition: condition.clone(),
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });
        self.switch_to(then_block);
        let then_value = self.settle_chosen_arm(*then_value);
        self.terminate(Terminator::Goto(join));
        self.switch_to(else_block);
        let else_value = self.settle_chosen_arm(*else_value);
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
        Value::new(
            ty,
            ValueKind::Conditional {
                condition: Box::new(condition),
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
        )
    }

    /// The condition of a choice as a constant or a temporary, which nothing
    /// after it can change.
    pub(super) fn stored_condition(&mut self, condition: Value) -> Value {
        if pending_marker_id(&condition).is_none() && matches!(condition.kind, ValueKind::Temp(_) | ValueKind::Bool(_)) {
            return condition;
        }
        let ty = condition.ty.clone();
        let temp = self.new_temp(ty.clone());
        let place = Place { base: ir::PlaceBase::Temp(temp), projections: Vec::new(), ty: ty.clone() };
        self.emit_value_into_target(place, condition, false);
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// True for a value that names storage with an owner and has no code left
    /// to run, not even a check.
    fn rests_in_place(&self, value: &Value) -> bool {
        if pending_marker_id(value).is_some() || super::checks::value_has_runtime_check(value) {
            return false;
        }
        match &value.kind {
            ValueKind::Place(_) => true,
            ValueKind::Temp(id) => {
                !self.may_own(&value.ty) || self.has_pending_release(*id, &value.ty) || self.is_lent_snapshot_temp(*id)
            }
            ValueKind::Member { base, .. } => self.rests_in_place(base),
            ValueKind::Index { base, index } => {
                matches!(index.kind, ValueKind::Int(_) | ValueKind::Temp(_)) && self.rests_in_place(base)
            }
            ValueKind::Conditional { condition, then_value, else_value } => {
                matches!(condition.kind, ValueKind::Temp(_) | ValueKind::Bool(_))
                    && self.rests_in_place(then_value)
                    && self.rests_in_place(else_value)
            }
            _ => false,
        }
    }

    /// Settles one arm of a choice that is only read, in the arm's block.
    fn settle_chosen_arm(&mut self, value: Value) -> Value {
        let chosen_array = matches!(value.kind, ValueKind::Conditional { .. }) && value.ty.is_fixed_array();
        if self.chooses_an_owner(&value) || chosen_array && pending_marker_id(&value).is_none() {
            return self.settle_chosen_read(value);
        }
        let value = self.own_read_root(value);
        if value.ty.is_fixed_array() && !Self::names_storage(&value) {
            // A new array of numbers owns nothing, but it is read from storage.
            return self.store_new_array(value);
        }
        let value = match value.kind {
            ValueKind::Member { .. } | ValueKind::Index { .. } | ValueKind::Unary { op: UnaryOp::Deref, .. } => {
                self.settle_call_operand(value)
            }
            _ => value,
        };
        if self.roots_in_conditional(&value) {
            return self.distribute_conditional_projection(&value).unwrap_or(value);
        }
        value
    }

    /// Gives the value a read starts from an owner, when it has none.
    ///
    /// The root of a chain of fields and elements is a variable, a pointee, or
    /// a new value. A new value that owns something is stored in a temporary
    /// the statement releases, whichever part of it is read.
    fn own_read_root(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        if pending_marker_id(&value).is_some() {
            let settled = self.settle_deferred_value(value);
            return self.own_read_root(settled);
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = Box::new(self.own_read_root(*base));
                Value::new(ty, ValueKind::Member { base, name })
            }
            ValueKind::Index { base, index } => {
                let base = Box::new(self.own_read_root(*base));
                Value::new(ty, ValueKind::Index { base, index })
            }
            ValueKind::Temp(id) => {
                if self.may_own(&ty) && !self.has_pending_release(id, &ty) && !self.is_lent_snapshot_temp(id) {
                    self.register_pending_release(id, &ty);
                }
                value
            }
            ValueKind::Conditional { .. } if self.may_own(&ty) => self.settle_chosen_read(value),
            ValueKind::Call { .. } | ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. }
                if self.may_own(&ty) && !is_view_like(&ty) && !ty.is_unknown() =>
            {
                // A new array ends with its statement, also when a stored view
                // reads an element of it.
                if self.keeps_owners && !ty.is_fixed_array() {
                    return self.materialize_scoped_owner(value);
                }
                let settled = self.settle_deferred_value(value);
                match settled.kind {
                    ValueKind::Temp(_) => self.own_read_root(settled),
                    _ => self.materialize_check_result(settled),
                }
            }
            _ => value,
        }
    }

    /// Copies a value that its place keeps owning into a temporary that nothing
    /// releases.
    pub(in crate::own) fn materialize_lent_read(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.mark_lent_snapshot_temp(temp);
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit_value_into_target(target, value, true);
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// True for a conditional with an arm that names storage which keeps its
    /// value: a variable, or an element, a field or a pointee of anything.
    pub(super) fn chooses_a_place(&self, value: &Value) -> bool {
        fn names_a_place(value: &Value) -> bool {
            match &value.kind {
                ValueKind::Place(place) => !matches!(place.base, ir::PlaceBase::Temp(_)),
                ValueKind::Member { .. } | ValueKind::Index { .. } | ValueKind::Unary { op: UnaryOp::Deref, .. } => true,
                ValueKind::Conditional { then_value, else_value, .. } => names_a_place(then_value) || names_a_place(else_value),
                _ => false,
            }
        }
        self.chooses_an_owner(value) && names_a_place(value)
    }

    /// True for a choice that [`Self::chooses_a_place`] admits, or a part of
    /// one that may own something, `(c ? q : mk()).a`.
    pub(super) fn reads_from_a_chosen_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.may_own(&value.ty) && self.reads_from_a_chosen_place(base)
            }
            _ => self.chooses_a_place(value),
        }
    }

    /// True for an element, a field or a pointee that owns something, whose
    /// parts are read where it is.
    fn reads_owner_in_place(&self, value: &Value) -> bool {
        pending_marker_id(value).is_none()
            && matches!(
                &value.kind,
                ValueKind::Index { .. }
                    | ValueKind::Member { .. }
                    | ValueKind::Unary { op: UnaryOp::Deref, .. }
            )
            && self.may_own(&value.ty)
    }

    /// Settles an operand position of an effectful expression and ensures the
    /// result is a pure value: an effect left at the top level becomes a
    /// temporary assignment at its source position.
    fn settle_operand_effect(&mut self, value: Value) -> Value {
        let value = self.settle_deferred_value(value);
        self.ensure_pure_operand(value)
    }

    /// Materializes a settled value that is still effect-bearing or trapping
    /// into a compiler temporary.
    pub(in crate::own) fn ensure_pure_operand(&mut self, value: Value) -> Value {
        if Self::is_settled_pure(&value) {
            return value;
        }
        self.materialize_check_result(value)
    }

    /// True when a settled value may appear in a terminator condition, check
    /// operand or planned condition without another statement.
    pub(super) fn is_settled_pure(value: &Value) -> bool {
        if pending_marker_id(value).is_some() {
            return false;
        }
        match &value.kind {
            ValueKind::SizeOf(_)
            | ValueKind::OffsetOf { .. }
            | ValueKind::Place(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::Aggregate
            | ValueKind::Temp(_) => true,
            ValueKind::Member { base, .. } => Self::is_settled_pure(base),
            ValueKind::Len { value, .. } => Self::is_settled_pure(value),
            ValueKind::RawView { pointer, length, .. } => {
                Self::is_settled_pure(pointer) && Self::is_settled_pure(length)
            }
            ValueKind::IsNaN(inner) => Self::is_settled_pure(inner),
            ValueKind::Unary { op, operand } => {
                !op.is_update() && Self::is_settled_pure(operand)
            }
            ValueKind::Binary { op, left, right } => {
                !matches!(op, BinaryOp::Div | BinaryOp::Rem)
                    && Self::is_settled_pure(left)
                    && Self::is_settled_pure(right)
            }
            ValueKind::Cast { value: inner, .. } => {
                let float_to_int = super::checks::cast_may_need_float_check(&value.ty, &inner.ty);
                !float_to_int && Self::is_settled_pure(inner)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                Self::is_settled_pure(condition)
                    && Self::is_settled_pure(then_value)
                    && Self::is_settled_pure(else_value)
            }
            ValueKind::StructLit { fields, .. } => {
                fields.iter().all(|(_, field)| Self::is_settled_pure(field))
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().all(Self::is_settled_pure)
                    && fill.as_deref().is_none_or(Self::is_settled_pure)
            }
            ValueKind::Index { .. }
            | ValueKind::Call { .. }
            | ValueKind::SliceView { .. } => false,
        }
    }

    /// Settles one operand of a checked operation and ensures it is a pure
    /// value the check condition and the operation may both read.
    fn settle_check_operand(&mut self, value: Value) -> Value {
        let value = self.settle_deferred_value(value);
        // A fixed-array projection over a settled conditional has no C
        // lvalue for a bound or copy. Distribute it into the arms after the
        // condition and its arm fills settled, so the copy stays on the
        // evaluated path and addresses each arm's own storage.
        let value = if value.ty.is_fixed_array() && self.roots_in_conditional(&value) {
            self.bind_fixed_array_root(value)
        } else {
            value
        };
        if Self::is_pure_check_operand(&value) {
            return value;
        }
        self.materialize_check_result(value)
    }

    /// True when a check operand is a pure reference that reads no effect.
    fn is_pure_check_operand(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_)
            | ValueKind::Temp(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_) => true,
            ValueKind::Member { base, .. } => Self::is_pure_check_operand(base),
            _ => false,
        }
    }

    /// Settles an effect form into a statement temporary when it is still
    /// nested or not allowed as a value, returning a pure result.
    pub(super) fn settle_effect_to_temp(&mut self, value: Value) -> Value {
        if Self::value_has_effect_form(&value)
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
        {
            return self.materialize_check_result(value);
        }
        value
    }

    /// Prepares one branch result for assignment to the shared result
    /// temporary. A call or closure may stand as the whole right-hand side, so
    /// it is assigned directly instead of through a second copy temporary.
    fn settle_branch_result(&mut self, value: Value) -> Value {
        if matches!(
            value.kind,
            ValueKind::Call { .. }
        ) {
            return value;
        }
        self.settle_effect_to_temp(value)
    }

    /// Stores one check result in a statement temporary and returns it.
    ///
    /// The temporary owns a new value. A value that is read from storage of
    /// its own (an element, a field, a choice between such places) stays with
    /// its owner: the temporary is a snapshot nothing releases, and the place
    /// keeps what it holds.
    pub(in crate::own) fn materialize_check_result(&mut self, value: Value) -> Value {
        if self.reads_owner_in_place(&value) {
            return self.materialize_lent_read(value);
        }
        if self.chooses_a_place(&value) {
            let chosen = self.settle_chosen_read(value);
            return self.materialize_lent_read(chosen);
        }
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.note_carried_owners(temp, &value, &ty);
        self.mark_destination_temp(temp);
        self.register_pending_release(temp, &ty);
        let place = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        let saved_force = self.force_checks;
        self.force_checks = false;
        self.emit_value_into_target(place, value, false);
        self.force_checks = saved_force;
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// Allocates the result temporary shared by both branches of a check CFG.
    fn result_temp(&mut self, ty: &Ty) -> (ir::TempId, Place) {
        let temp = self.new_temp(ty.clone());
        self.mark_destination_temp(temp);
        self.register_pending_release(temp, ty);
        let place = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        (temp, place)
    }

    /// Lowers a check-bearing conditional into explicit branch blocks.
    pub(in crate::own) fn build_conditional_check_cfg(
        &mut self,
        ty: Ty,
        condition: Value,
        then_value: Value,
        else_value: Value,
        settle_condition: bool,
    ) -> Value {
        let condition = if settle_condition {
            self.settle_deferred_value(condition)
        } else {
            condition
        };
        let cond_ty = condition.ty.clone();
        let cond_value = if pending_marker_id(&condition).is_none()
            && matches!(condition.kind, ValueKind::Temp(_))
        {
            condition
        } else {
            let cond_temp = self.new_temp(cond_ty.clone());
            let cond_place = Place {
                base: ir::PlaceBase::Temp(cond_temp),
                projections: Vec::new(),
                ty: cond_ty.clone(),
            };
            self.emit_value_into_target(cond_place, condition, false);
            Value::new(cond_ty, ValueKind::Temp(cond_temp))
        };
        let (result_id, result_place) = self.result_temp(&ty);
        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition: cond_value,
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });
        self.switch_to(then_block);
        let then_value = self.settle_deferred_value(then_value);
        let then_value = self.settle_branch_result(then_value);
        self.note_carried_owners(result_id, &then_value, &ty);
        self.emit_assigned_into_target(&result_place, then_value);
        self.terminate(Terminator::Goto(join));
        self.switch_to(else_block);
        let else_value = self.settle_deferred_value(else_value);
        let else_value = self.settle_branch_result(else_value);
        self.note_carried_owners(result_id, &else_value, &ty);
        self.emit_assigned_into_target(&result_place, else_value);
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
        Value::new(ty, ValueKind::Temp(result_id))
    }

    /// Lowers a check-bearing short-circuit operator into explicit blocks.
    pub(in crate::own) fn build_logical_check_cfg(
        &mut self,
        ty: Ty,
        op: BinaryOp,
        left: Value,
        right: Value,
        settle_left: bool,
    ) -> Value {
        let left = if settle_left {
            self.settle_deferred_value(left)
        } else {
            left
        };
        let cond_ty = left.ty.clone();
        let cond_value = if pending_marker_id(&left).is_none()
            && matches!(left.kind, ValueKind::Temp(_))
        {
            left
        } else {
            let cond_temp = self.new_temp(cond_ty.clone());
            let cond_place = Place {
                base: ir::PlaceBase::Temp(cond_temp),
                projections: Vec::new(),
                ty: cond_ty.clone(),
            };
            self.emit_value_into_target(cond_place, left, false);
            Value::new(cond_ty, ValueKind::Temp(cond_temp))
        };
        let (result_id, result_place) = self.result_temp(&ty);
        let right_block = self.new_block();
        let short_block = self.new_block();
        let join = self.new_block();
        let and = matches!(op, BinaryOp::LogicalAnd);
        let (on_true, on_false) = if and {
            (right_block, short_block)
        } else {
            (short_block, right_block)
        };
        self.terminate(Terminator::Branch {
            condition: cond_value,
            on_true,
            on_false,
            shape: BranchShape::If { join },
        });
        self.switch_to(right_block);
        let right = self.settle_deferred_value(right);
        let right = self.settle_branch_result(right);
        self.emit_assigned_into_target(&result_place, right);
        self.terminate(Terminator::Goto(join));
        self.switch_to(short_block);
        self.emit_assigned_into_target(&result_place, Value::new(ty.clone(), ValueKind::Bool(!and)));
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
        Value::new(ty, ValueKind::Temp(result_id))
    }

    /// True when a loop condition carries a guarded materialization in a
    /// direct `len` operand position, which the planned refill path must keep.
    fn loop_condition_keeps_materialize(&self, value: &Value) -> bool {
        if let Some(fill) = self.pending_fill_at(value) {
            return matches!(
                &fill.value.kind,
                ValueKind::Call { callee, .. } if callee != "$cl_template__"
            ) && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty));
        }
        match &value.kind {
            ValueKind::Conditional { .. }
            | ValueKind::StructLit { .. }
            | ValueKind::ArrayLit { .. }
            | ValueKind::Call { .. } => false,
            ValueKind::Binary { left, right, .. } => {
                self.loop_condition_keeps_materialize(left)
                    || self.loop_condition_keeps_materialize(right)
            }
            ValueKind::Unary { operand, .. } => self.loop_condition_keeps_materialize(operand),
            ValueKind::Member { .. } | ValueKind::Index { .. } => false,
            ValueKind::Cast { value: inner, .. }
            | ValueKind::IsNaN(inner)
            | ValueKind::Len { value: inner, .. } => {
                self.loop_condition_keeps_materialize(inner)
            }
            ValueKind::RawView { pointer, length, .. } => {
                self.loop_condition_keeps_materialize(pointer)
                    || self.loop_condition_keeps_materialize(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.loop_condition_keeps_materialize(source)
                    || self.loop_condition_keeps_materialize(lo)
                    || self.loop_condition_keeps_materialize(hi)
            }
            _ => false,
        }
    }

    /// Settles check work in a loop condition into statements in the loop
    /// head when no branch structure is needed. Returns `None` when the
    /// condition carries no check work or needs branch lowering (which stays
    /// on the planned-guard path for now).
    pub(in crate::own) fn settle_loop_condition_checks(&mut self, value: &mut Value) -> bool {
        if self.loop_condition_keeps_materialize(value) {
            return false;
        }
        if Self::value_needs_effect_split(value) {
            let pending = std::mem::replace(
                value,
                Value::new(Ty::unknown(), ValueKind::Aggregate),
            );
            let ty = pending.ty.clone();
            let result = self.new_temp(ty.clone());
            let place = Place {
                base: ir::PlaceBase::Temp(result),
                projections: Vec::new(),
                ty: ty.clone(),
            };
            let saved_force = self.force_checks;
            self.force_checks = true;
            self.emit_value_into_target(place, pending, false);
            self.force_checks = saved_force;
            *value = Value::new(ty, ValueKind::Temp(result));
            return true;
        }
        let scalar_effect = self.can_split_type(&value.ty)
            && self.effect_without_owners(value)
            && self.has_effect_value(value);
        if !self.split_safe_check_work(value)
            && !Self::value_contains_update(value)
            && !scalar_effect
            && !self.split_pure_branch_work(value)
        {
            return false;
        }
        let pending = std::mem::replace(
            value,
            Value::new(Ty::unknown(), ValueKind::Aggregate),
        );
        let settled = self.settle_deferred_value(pending);
        *value = self.ensure_pure_operand(settled);
        true
    }

    /// True when a result type can be held in the branch result temporary
    /// without ownership or view lifetimes to merge.
    pub(in crate::own) fn can_split_type(&self, ty: &Ty) -> bool {
        !ty.is_fixed_array()
            && !self.owns_drop(ty)
            && !self.maybe_owns(ty)
            && !self.sema.table.can_hold_view(ty)
    }

    /// True when an index operation can still trip its bounds check.
    fn index_check_needed(base: &Value, index: &Value) -> bool {
        match &base.ty.kind {
            TyKind::Array { extents, .. } if extents.iter().all(Option::is_some) => {
                let extent = extents.first().and_then(|extent| *extent).unwrap_or(0);
                match super::checks::constant_integer(index) {
                    Some(value) if value >= 0 && (value as u128) < extent as u128 => false,
                    _ => true,
                }
            }
            TyKind::Raw(_) => false,
            _ => true,
        }
    }

    /// True when a division or remainder operation can still trip its check.
    fn division_check_needed(left: &Value, right: &Value) -> bool {
        if left.ty.is_numeric() && !left.ty.is_integer() {
            return false;
        }
        if right.ty.is_numeric() && !right.ty.is_integer() {
            return false;
        }
        match super::checks::constant_integer(right) {
            Some(0) | Some(-1) => true,
            Some(_) => false,
            None => true,
        }
    }

    /// True when a deferred branch carries check work or a simple scalar call
    /// effect that can be lowered into explicit branch statements.
    fn split_safe_branch_work(&self, value: &Value) -> bool {
        self.split_safe_check_work(value)
            || (self.can_split_type(&value.ty)
                && self.branch_work_owner_free(value)
                && self.has_effect_value(value))
    }

    /// True when a value in a pure-required position may be lowered into an
    /// explicit branch assignment without disturbing ownership or views.
    ///
    /// A trapping operation with no runtime check (an in-bounds constant
    /// index, a non-zero constant divisor) still cannot stand in a return or
    /// branch condition, but its branch may be split when every subvalue is
    /// owner-free and scalar. Owning branch carriers stay in their existing
    /// form until their move lowering is explicit.
    pub(in crate::own) fn split_pure_branch_work(&self, value: &Value) -> bool {
        self.can_split_type(&value.ty)
            && !Self::is_settled_pure(value)
            && self.branch_work_owner_free(value)
    }

    /// True when `value` carries only reads, traps and scalar effects whose
    /// result owns nothing, so it can move into a branch-local assignment.
    fn branch_work_owner_free(&self, value: &Value) -> bool {
        if !matches!(value.kind, ValueKind::Place(_) | ValueKind::Temp(_))
            && value.ty.is_unknown()
        {
            return false;
        }
        if let Some(fill) = self.pending_fill_at(value) {
            return !fill.adopting
                && fill.move_outs.is_empty()
                && fill.value_move_outs.is_empty()
                && self.branch_work_owner_free(&fill.value);
        }
        match &value.kind {
            ValueKind::Place(_)
            | ValueKind::Temp(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::SizeOf(_)
            | ValueKind::OffsetOf { .. }
            | ValueKind::Aggregate => true,
            ValueKind::Index { base, index } => {
                self.branch_work_owner_free(base) && self.branch_work_owner_free(index)
            }
            ValueKind::Binary { left, right, .. } => {
                self.branch_work_owner_free(left) && self.branch_work_owner_free(right)
            }
            ValueKind::Unary { operand, .. } => self.branch_work_owner_free(operand),
            ValueKind::Cast { value: inner, .. }
            | ValueKind::Member { base: inner, .. }
            | ValueKind::IsNaN(inner) => self.branch_work_owner_free(inner),
            ValueKind::Len { value: inner, form } => match form {
                ir::LenForm::Extent(_) | ir::LenForm::Zero => true,
                _ => self.branch_work_owner_free(inner),
            },
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.branch_work_owner_free(condition)
                    && self.branch_work_owner_free(then_value)
                    && self.branch_work_owner_free(else_value)
            }
            ValueKind::Call { callee, .. } if callee.starts_with("$cl_closure__") => false,
            ValueKind::Call { args, receiver, .. } => {
                receiver
                    .as_deref()
                    .is_none_or(|receiver| self.branch_work_owner_free(receiver))
                    && args
                        .iter()
                        .all(|arg| self.branch_work_owner_free(arg))
            }
            ValueKind::RawView { pointer, length, .. } => {
                self.owner_free_result(&value.ty)
                    && self.branch_work_owner_free(pointer)
                    && self.branch_work_owner_free(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.branch_work_owner_free(source)
                    && self.branch_work_owner_free(lo)
                    && self.branch_work_owner_free(hi)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .all(|(_, field)| self.branch_work_owner_free(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements
                    .iter()
                    .all(|element| self.branch_work_owner_free(element))
                    && fill
                        .as_deref()
                        .is_none_or(|fill| self.branch_work_owner_free(fill))
            }
        }
    }

    /// True when a branch result of `ty` owns no storage or view backing.
    fn owner_free_result(&self, ty: &Ty) -> bool {
        !ty.is_fixed_array()
            && !ty.is_unknown()
            && !self.owns_drop(ty)
            && !self.maybe_owns(ty)
            && !self.sema.table.can_hold_view(ty)
    }

    /// True when moving `value` into a branch assignment cannot disturb an
    /// owner, a view, or a deferred move.
    fn effect_without_owners(&self, value: &Value) -> bool {
        if self.owns_drop(&value.ty)
            || self.maybe_owns(&value.ty)
            || self.sema.table.can_hold_view(&value.ty)
            || value.ty.is_unknown()
            || value.ty.is_fixed_array()
        {
            return false;
        }
        if let Some(fill) = self.pending_fill_at(value) {
            return !fill.adopting
                && fill.move_outs.is_empty()
                && fill.value_move_outs.is_empty()
                && self.effect_without_owners(&fill.value);
        }
        match &value.kind {
            ValueKind::Call { callee, .. } if callee.starts_with("$cl_closure__") => false,
            ValueKind::Call { args, receiver, .. } => {
                receiver.as_deref().is_none_or(|r| self.effect_without_owners(r))
                    && args.iter().all(|arg| self.effect_without_owners(arg))
            }
            ValueKind::Len { value: inner, .. } => {
                self.effect_without_owners(inner)
            }
            ValueKind::Unary { op, operand } => {
                let _ = op;
                self.effect_without_owners(operand)
            }
            ValueKind::Binary { left, right, .. } => {
                self.effect_without_owners(left) && self.effect_without_owners(right)
            }
            ValueKind::Cast { value: inner, .. }
            | ValueKind::Member { base: inner, .. } => self.effect_without_owners(inner),
            ValueKind::Index { base, index } => {
                self.effect_without_owners(base) && self.effect_without_owners(index)
            }
            ValueKind::Conditional { condition, then_value, else_value } => {
                self.effect_without_owners(condition)
                    && self.effect_without_owners(then_value)
                    && self.effect_without_owners(else_value)
            }
            ValueKind::RawView { pointer, length, .. } => {
                self.effect_without_owners(pointer) && self.effect_without_owners(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.effect_without_owners(source)
                    && self.effect_without_owners(lo)
                    && self.effect_without_owners(hi)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .all(|(_, field)| self.effect_without_owners(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().all(|element| self.effect_without_owners(element))
                    && fill.as_deref().is_none_or(|fill| self.effect_without_owners(fill))
            }
            ValueKind::IsNaN(inner) => self.effect_without_owners(inner),
            ValueKind::SizeOf(_)
            | ValueKind::OffsetOf { .. }
            | ValueKind::Place(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::Aggregate
            | ValueKind::Temp(_) => true,
        }
    }

    /// True when evaluating `value` can run an effect.
    fn has_effect_value(&self, value: &Value) -> bool {
        if pending_marker_id(value).is_some() {
            return true;
        }
        match &value.kind {
            ValueKind::Call { callee, .. } if callee.starts_with("$cl_closure__") => false,
            ValueKind::Call { callee, args, .. } if callee == "$cl_template__" => {
                args.iter().any(|arg| match &arg.kind {
                    ValueKind::Cast { value: inner, .. } => self.has_effect_value(inner),
                    _ => false,
                })
            }
            ValueKind::Call { .. } => true,
            ValueKind::Unary { op, operand } => op.is_update() || self.has_effect_value(operand),
            ValueKind::Binary { left, right, .. } => {
                self.has_effect_value(left) || self.has_effect_value(right)
            }
            ValueKind::Cast { value: inner, .. }
            | ValueKind::Member { base: inner, .. }
            | ValueKind::IsNaN(inner) => self.has_effect_value(inner),
            ValueKind::Index { base, index } => {
                self.has_effect_value(base) || self.has_effect_value(index)
            }
            ValueKind::Conditional { condition, then_value, else_value } => {
                self.has_effect_value(condition)
                    || self.has_effect_value(then_value)
                    || self.has_effect_value(else_value)
            }
            ValueKind::Len { value: inner, .. } => self.has_effect_value(inner),
            ValueKind::RawView { pointer, length, .. } => {
                self.has_effect_value(pointer) || self.has_effect_value(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.has_effect_value(source)
                    || self.has_effect_value(lo)
                    || self.has_effect_value(hi)
            }
            ValueKind::StructLit { fields, .. } => {
                fields.iter().any(|(_, field)| self.has_effect_value(field))
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.has_effect_value(element))
                    || fill.as_deref().is_some_and(|fill| self.has_effect_value(fill))
            }
            _ => false,
        }
    }

    /// True when a deferred value carries check work that can be lowered into
    /// explicit branch statements with no ownership or view transfer.
    fn split_safe_check_work(&self, value: &Value) -> bool {
        if !self.can_split_type(&value.ty) {
            return false;
        }
        if let Some(fill) = self.pending_fill_at(value) {
            return self.split_safe_check_work(&fill.value)
                || fill
                    .value_move_outs
                    .iter()
                    .any(|value| self.split_safe_check_work(value));
        }
        match &value.kind {
            ValueKind::Binary {
                op: BinaryOp::Div | BinaryOp::Rem,
                left,
                right,
            } => {
                Self::division_check_needed(left, right)
                    || self.split_safe_check_work(left)
                    || self.split_safe_check_work(right)
            }
            ValueKind::Binary { left, right, .. } => {
                self.split_safe_check_work(left) || self.split_safe_check_work(right)
            }
            ValueKind::Index { base, index } => {
                Self::index_check_needed(base, index)
                    || self.split_safe_check_work(base)
                    || self.split_safe_check_work(index)
            }
            ValueKind::Cast { value: inner, .. } => {
                let target = &value.ty;
                let source = &inner.ty;
                let range = super::checks::cast_may_need_float_check(target, source);
                range || self.split_safe_check_work(inner)
            }
            ValueKind::Len { value: inner, .. } => self.split_safe_check_work(inner),
            ValueKind::RawView { pointer, length, .. } => {
                self.split_safe_check_work(pointer) || self.split_safe_check_work(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                let slice_check = !(super::checks::constant_integer(lo) == Some(0)
                    && super::checks::constant_integer(hi) == Some(0));
                slice_check
                    || self.split_safe_check_work(source)
                    || self.split_safe_check_work(lo)
                    || self.split_safe_check_work(hi)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.split_safe_check_work(condition)
                    || self.split_safe_check_work(then_value)
                    || self.split_safe_check_work(else_value)
            }
            ValueKind::Member { base, .. } => self.split_safe_check_work(base),
            ValueKind::Unary { operand, .. } => self.split_safe_check_work(operand),
            ValueKind::Call { args, receiver, .. } => {
                receiver.as_deref().is_some_and(|receiver| self.split_safe_check_work(receiver))
                    || args.iter().any(|arg| self.split_safe_check_work(arg))
            }
            ValueKind::StructLit { fields, .. } => {
                fields.iter().any(|(_, field)| self.split_safe_check_work(field))
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.split_safe_check_work(element))
                    || fill.as_deref().is_some_and(|fill| self.split_safe_check_work(fill))
            }
            ValueKind::IsNaN(inner) => self.split_safe_check_work(inner),
            ValueKind::SizeOf(_)
            | ValueKind::OffsetOf { .. }
            | ValueKind::Place(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::Aggregate
            | ValueKind::Temp(_) => false,
        }
    }
}
