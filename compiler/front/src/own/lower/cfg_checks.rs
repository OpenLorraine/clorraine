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
use crate::ir::TemplatePart;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Emits explicit planned checks for every checked operation inside a
    /// store-target guard value, in the same order the legacy guard walk used.
    pub(in crate::own) fn emit_guard_checks(&mut self, value: &Value) {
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
            ValueKind::Materialize { .. } => {
                let _ = self.settle_deferred_value(value.clone());
            }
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
                if self.split_safe_branch_work(&right) || self.split_pure_branch_work(&right) {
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
                let base = self.settle_check_operand(*base);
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
            ValueKind::Intrinsic {
                name,
                args,
                type_arg,
            } if name == "slice" && args.len() >= 3 => {
                let mut settled = Vec::with_capacity(args.len());
                for arg in args {
                    settled.push(self.settle_check_operand(arg));
                }
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::Bounds,
                    operands: crate::ir::CheckOperands::SliceRange {
                        source: settled[0].clone(),
                        lo: settled[1].clone(),
                        hi: settled[2].clone(),
                    },
                });
                let operation = Value::new(
                    ty.clone(),
                    ValueKind::Intrinsic {
                        name,
                        args: settled,
                        type_arg,
                    },
                );
                self.materialize_check_result(operation)
            }
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: inner,
                move_outs,
                value_move_outs,
                adopting: false,
            } if matches!(&inner.kind, ValueKind::Unary { op, .. } if op.is_update()) => {
                let ValueKind::Unary { op, operand } = &inner.kind else {
                    unreachable!("the guard matched an update");
                };
                let (op, operand) = (*op, (**operand).clone());
                let place = self.settle_update_lvalue(operand);
                let result = self.emit_update_into(temp, op, place, inner.ty.clone());
                for place in move_outs {
                    self.emit(Statement::MoveOut { place });
                }
                for value in value_move_outs {
                    let value = self.settle_deferred_value(value);
                    self.emit(Statement::MoveOutValue { value });
                }
                result
            }
            ValueKind::Materialize {
                temp,
                destination,
                value: inner,
                move_outs,
                value_move_outs,
                adopting,
            } => {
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
                        temp,
                        destination,
                        *condition,
                        *then_value,
                        *else_value,
                        adopting,
                        move_outs,
                        value_move_outs,
                    );
                }
                let inner = match inner.kind {
                    ValueKind::Index { .. }
                    | ValueKind::Member { .. }
                    | ValueKind::Cast { .. }
                    | ValueKind::Binary {
                        op: BinaryOp::Div | BinaryOp::Rem,
                        ..
                    } => self.settle_branch_expression(*inner, true, true),
                    _ => self.settle_deferred_value(*inner),
                };
                let target = match (temp, destination) {
                    (Some(temp), None) => Place {
                        base: ir::PlaceBase::Temp(temp),
                        projections: Vec::new(),
                        ty: inner.ty.clone(),
                    },
                    (_, Some(place)) => place,
                    (None, None) => unreachable!("a materialization names a temporary or a destination"),
                };
                let target_temp = match (&target.base, target.projections.is_empty()) {
                    (ir::PlaceBase::Temp(temp), true) => Some(*temp),
                    _ => None,
                };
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
                for value in value_move_outs {
                    let value = self.settle_deferred_value(value);
                    self.emit(Statement::MoveOutValue { value });
                }
                result
            }
            ValueKind::DiscardThen { effects, value } => {
                let effects = self.settle_deferred_value(*effects);
                if !matches!(effects.kind, ValueKind::Aggregate) {
                    self.emit(Statement::Discard { value: effects });
                }
                self.settle_deferred_value(*value)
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
                let operand = self.settle_operand_effect(*operand);
                Value::new(
                    ty,
                    ValueKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Member { base, name } => {
                let base = self.settle_operand_effect(*base);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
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
            ValueKind::ClosureCall { callable, args } => {
                let callable = self.settle_deferred_value(*callable);
                let callable = if matches!(callable.kind, ValueKind::Closure { .. }) {
                    callable
                } else {
                    self.ensure_pure_operand(callable)
                };
                let args = args
                    .into_iter()
                    .map(|arg| self.settle_call_operand(arg))
                    .collect();
                Value::new(
                    ty,
                    ValueKind::ClosureCall {
                        callable: Box::new(callable),
                        args,
                    },
                )
            }
            ValueKind::Closure { site, captures } => {
                let captures = captures
                    .into_iter()
                    .map(|capture| self.settle_operand_effect(capture))
                    .collect();
                Value::new(ty, ValueKind::Closure { site, captures })
            }
            ValueKind::StructLit { name, fields } => {
                let value = Value::new(ty, ValueKind::StructLit { name, fields });
                self.settle_branch_expression(value, false, true)
            }
            ValueKind::ArrayLit { elements, fill } => {
                let value = Value::new(ty, ValueKind::ArrayLit { elements, fill });
                self.settle_branch_expression(value, false, true)
            }
            ValueKind::TemplateBuild(pieces) => {
                let value = Value::new(ty, ValueKind::TemplateBuild(pieces));
                self.settle_branch_expression(value, false, true)
            }
            ValueKind::Intrinsic {
                name,
                args,
                type_arg,
            } => {
                let args = args
                    .into_iter()
                    .map(|arg| self.settle_operand_effect(arg))
                    .collect();
                Value::new(
                    ty,
                    ValueKind::Intrinsic {
                        name,
                        args,
                        type_arg,
                    },
                )
            }
            ValueKind::SliceView {
                source,
                lo,
                hi,
                element,
                form,
            } => {
                let source = self.settle_check_operand(*source);
                let lo = self.settle_check_operand(*lo);
                let hi = self.settle_check_operand(*hi);
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::Bounds,
                    operands: crate::ir::CheckOperands::SliceRange {
                        source: source.clone(),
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
                    ir::LenForm::Unresolved | ir::LenForm::Extent(_) => {
                        if Self::len_folded_operand_has_effect(&inner) {
                            Box::new(self.settle_operand_effect(*inner))
                        } else {
                            inner
                        }
                    }
                    ir::LenForm::Zero => inner,
                    _ => Box::new(self.settle_operand_effect(*inner)),
                };
                Value::new(
                    ty,
                    ValueKind::Len {
                        value: inner,
                        form,
                    },
                )
            }
            ValueKind::Text { value: inner, form } => {
                let inner = self.settle_operand_effect(*inner);
                Value::new(
                    ty,
                    ValueKind::Text {
                        value: Box::new(inner),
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
        temp: Option<ir::TempId>,
        destination: Option<Place>,
        condition: Value,
        then_value: Value,
        else_value: Value,
        adopting: bool,
        move_outs: Vec<Place>,
        value_move_outs: Vec<Value>,
    ) -> Value {
        let target = match (temp, destination) {
            (Some(temp), None) => Place {
                base: ir::PlaceBase::Temp(temp),
                projections: Vec::new(),
                ty: ty.clone(),
            },
            (_, Some(place)) => place,
            (None, None) => {
                unreachable!("a materialization names a temporary or a destination")
            }
        };
        let target_temp = match (&target.base, target.projections.is_empty()) {
            (ir::PlaceBase::Temp(temp), true) => Some(*temp),
            _ => None,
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
        if adopting && target_temp.is_some_and(|temp| self.is_lent_snapshot_temp(temp)) {
            self.emit(Statement::Adopt {
                target: target.clone(),
                value: arm,
            });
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

    /// Settles one call receiver or argument on its evaluated path.
    ///
    /// A call receiver or argument must carry no effect form, but a trapping
    /// read may stay an indexed expression once its checks are emitted. An
    /// owned element read passed to a read-only parameter stays a read of the
    /// container, with no move into a temporary, while an effect form still
    /// binds to a statement temporary at its source position.
    fn settle_call_operand(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Index { base, index } => self.settle_call_index_operand(ty, *base, *index),
            ValueKind::Member { base, name } => {
                let base = self.settle_call_operand(*base);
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
                self.settle_call_operand(base)
            }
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

    /// Settles an operand position of an effectful expression and ensures the
    /// result is a pure value: an effect left at the top level becomes a
    /// temporary assignment at its source position.
    fn settle_operand_effect(&mut self, value: Value) -> Value {
        let value = self.settle_deferred_value(value);
        self.ensure_pure_operand(value)
    }

    /// Materializes a settled value that is still effect-bearing or trapping
    /// into a compiler temporary.
    fn ensure_pure_operand(&mut self, value: Value) -> Value {
        if Self::is_settled_pure(&value) {
            return value;
        }
        self.materialize_check_result(value)
    }

    /// True when a settled value may appear in a terminator condition, check
    /// operand or planned condition without another statement.
    pub(super) fn is_settled_pure(value: &Value) -> bool {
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
            | ValueKind::ClosureCall { .. }
            | ValueKind::Text { .. }
            | ValueKind::TemplateBuild(_)
            | ValueKind::Closure { .. }
            | ValueKind::Intrinsic { .. }
            | ValueKind::Materialize { .. }
            | ValueKind::DiscardThen { .. }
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
                | ValueKind::ClosureCall { .. }
                | ValueKind::Closure { .. }
                | ValueKind::Text { .. }
        ) {
            return value;
        }
        self.settle_effect_to_temp(value)
    }

    /// Stores one check result in a statement temporary and returns it.
    pub(in crate::own) fn materialize_check_result(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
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
        let cond_value = match condition.kind {
            ValueKind::Temp(temp) => Value::new(cond_ty, ValueKind::Temp(temp)),
            _ => {
                let cond_temp = self.new_temp(cond_ty.clone());
                let cond_place = Place {
                    base: ir::PlaceBase::Temp(cond_temp),
                    projections: Vec::new(),
                    ty: cond_ty.clone(),
                };
                self.emit_value_into_target(cond_place, condition, false);
                Value::new(cond_ty, ValueKind::Temp(cond_temp))
            }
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
        self.emit_assigned_into_target(&result_place, then_value);
        self.terminate(Terminator::Goto(join));
        self.switch_to(else_block);
        let else_value = self.settle_deferred_value(else_value);
        let else_value = self.settle_branch_result(else_value);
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
        let cond_value = match left.kind {
            ValueKind::Temp(temp) => Value::new(cond_ty, ValueKind::Temp(temp)),
            _ => {
                let cond_temp = self.new_temp(cond_ty.clone());
                let cond_place = Place {
                    base: ir::PlaceBase::Temp(cond_temp),
                    projections: Vec::new(),
                    ty: cond_ty.clone(),
                };
                self.emit_value_into_target(cond_place, left, false);
                Value::new(cond_ty, ValueKind::Temp(cond_temp))
            }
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
        match &value.kind {
            ValueKind::Materialize { value: inner, .. } => {
                matches!(
                    inner.kind,
                    ValueKind::Call { .. }
                        | ValueKind::ClosureCall { .. }
                        | ValueKind::Text { .. }
                ) && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty))
            }
            ValueKind::Conditional { .. }
            | ValueKind::StructLit { .. }
            | ValueKind::ArrayLit { .. }
            | ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
            | ValueKind::Text { .. }
            | ValueKind::Closure { .. }
            | ValueKind::Intrinsic { .. }
            | ValueKind::DiscardThen { .. } => false,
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
            let before_block = self.builder.current();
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
            if self.builder.current() != before_block {
                self.arm_settles += 1;
            }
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
        let branched = self.check_work_needs_branch(value);
        let before_block = self.builder.current();
        let pending = std::mem::replace(
            value,
            Value::new(Ty::unknown(), ValueKind::Aggregate),
        );
        let settled = self.settle_deferred_value(pending);
        *value = self.ensure_pure_operand(settled);
        if branched || self.builder.current() != before_block {
            // The condition's test moved to a later join block; the loop
            // keeps the flat block form so the condition branches stay in
            // source order on every iteration.
            self.arm_settles += 1;
        }
        true
    }

    /// True when settling `value` would need branch blocks rather than only
    /// head statements.
    fn check_work_needs_branch(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.check_work_needs_branch(condition)
                    || self.split_safe_check_work(then_value)
                    || self.split_safe_check_work(else_value)
                    || self.check_work_needs_branch(then_value)
                    || self.check_work_needs_branch(else_value)
            }
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                left,
                right,
            } => {
                self.check_work_needs_branch(left)
                    || self.split_safe_check_work(right)
                    || self.check_work_needs_branch(right)
            }
            ValueKind::Binary { left, right, .. } => {
                self.check_work_needs_branch(left) || self.check_work_needs_branch(right)
            }
            ValueKind::Index { base, index } => {
                self.check_work_needs_branch(base) || self.check_work_needs_branch(index)
            }
            ValueKind::Cast { value: inner, .. }
            | ValueKind::Unary { operand: inner, .. }
            | ValueKind::Member { base: inner, .. }
            | ValueKind::IsNaN(inner) => self.check_work_needs_branch(inner),
            ValueKind::Call {
                args, receiver, ..
            } => {
                receiver
                    .as_deref()
                    .is_some_and(|receiver| self.check_work_needs_branch(receiver))
                    || args.iter().any(|arg| self.check_work_needs_branch(arg))
            }
            ValueKind::ClosureCall { callable, args } => {
                self.check_work_needs_branch(callable)
                    || args.iter().any(|arg| self.check_work_needs_branch(arg))
            }
            ValueKind::Closure { captures, .. } => {
                captures.iter().any(|capture| self.check_work_needs_branch(capture))
            }
            ValueKind::StructLit { fields, .. } => {
                fields.iter().any(|(_, field)| self.check_work_needs_branch(field))
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.check_work_needs_branch(element))
                    || fill.as_deref().is_some_and(|fill| self.check_work_needs_branch(fill))
            }
            ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
                TemplatePart::Literal(_) => false,
                TemplatePart::Placeholder { value, .. } => self.check_work_needs_branch(value),
            }),
            ValueKind::Intrinsic { args, .. } => {
                args.iter().any(|arg| self.check_work_needs_branch(arg))
            }
            ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => self.check_work_needs_branch(inner),
            ValueKind::RawView { pointer, length, .. } => {
                self.check_work_needs_branch(pointer) || self.check_work_needs_branch(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.check_work_needs_branch(source)
                    || self.check_work_needs_branch(lo)
                    || self.check_work_needs_branch(hi)
            }
            ValueKind::DiscardThen { effects, value } => {
                self.check_work_needs_branch(effects) || self.check_work_needs_branch(value)
            }
            ValueKind::Materialize { value, value_move_outs, .. } => {
                self.check_work_needs_branch(value)
                    || value_move_outs.iter().any(|value| self.check_work_needs_branch(value))
            }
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
            ValueKind::Call { args, receiver, .. } => {
                receiver
                    .as_deref()
                    .is_none_or(|receiver| self.branch_work_owner_free(receiver))
                    && args
                        .iter()
                        .all(|arg| self.branch_work_owner_free(arg))
            }
            ValueKind::ClosureCall { callable, args } => {
                self.branch_work_owner_free(callable)
                    && args.iter().all(|arg| self.branch_work_owner_free(arg))
            }
            ValueKind::Text { value: inner, .. } => self.branch_work_owner_free(inner),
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
            ValueKind::TemplateBuild(pieces) => pieces.iter().all(|piece| match piece {
                TemplatePart::Literal(_) => true,
                TemplatePart::Placeholder { value: inner, .. } => {
                    self.branch_work_owner_free(inner)
                }
            }),
            ValueKind::Materialize {
                value: inner,
                move_outs,
                value_move_outs,
                adopting: false,
                ..
            } => {
                move_outs.is_empty()
                    && value_move_outs.is_empty()
                    && self.branch_work_owner_free(inner)
            }
            _ => false,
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
        match &value.kind {
            ValueKind::Materialize {
                value: inner,
                move_outs,
                value_move_outs,
                adopting: false,
                ..
            } => {
                move_outs.is_empty()
                    && value_move_outs.is_empty()
                    && self.effect_without_owners(inner)
            }
            ValueKind::Materialize { .. } | ValueKind::DiscardThen { .. } => false,
            ValueKind::Call { args, receiver, .. } => {
                receiver.as_deref().is_none_or(|r| self.effect_without_owners(r))
                    && args.iter().all(|arg| self.effect_without_owners(arg))
            }
            ValueKind::ClosureCall { callable, args } => {
                self.effect_without_owners(callable)
                    && args.iter().all(|arg| self.effect_without_owners(arg))
            }
            ValueKind::Text { value: inner, .. } | ValueKind::Len { value: inner, .. } => {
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
            ValueKind::TemplateBuild(pieces) => pieces.iter().all(|piece| match piece {
                TemplatePart::Literal(_) => true,
                TemplatePart::Placeholder { value: inner, .. } => self.effect_without_owners(inner),
            }),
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
            ValueKind::Closure { .. } | ValueKind::Intrinsic { .. } => false,
        }
    }

    /// True when evaluating `value` can run an effect.
    fn has_effect_value(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
            | ValueKind::Text { .. }
            | ValueKind::Materialize { .. }
            | ValueKind::DiscardThen { .. } => true,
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
            ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
                TemplatePart::Literal(_) => false,
                TemplatePart::Placeholder { value: inner, .. } => self.has_effect_value(inner),
            }),
            _ => false,
        }
    }

    /// True when a deferred value carries check work that can be lowered into
    /// explicit branch statements with no ownership or view transfer.
    fn split_safe_check_work(&self, value: &Value) -> bool {
        if !self.can_split_type(&value.ty) {
            return false;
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
            ValueKind::Intrinsic { name, args, .. } => {
                let slice_check = name == "slice"
                    && args.len() >= 3
                    && !(super::checks::constant_integer(&args[1]) == Some(0)
                        && super::checks::constant_integer(&args[2]) == Some(0));
                slice_check || args.iter().any(|arg| self.split_safe_check_work(arg))
            }
            ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => self.split_safe_check_work(inner),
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
            ValueKind::DiscardThen { .. } => true,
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
            ValueKind::ClosureCall { callable, args } => {
                self.split_safe_check_work(callable)
                    || args.iter().any(|arg| self.split_safe_check_work(arg))
            }
            ValueKind::Closure { captures, .. } => {
                captures.iter().any(|capture| self.split_safe_check_work(capture))
            }
            ValueKind::StructLit { fields, .. } => {
                fields.iter().any(|(_, field)| self.split_safe_check_work(field))
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.split_safe_check_work(element))
                    || fill.as_deref().is_some_and(|fill| self.split_safe_check_work(fill))
            }
            ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
                TemplatePart::Literal(_) => false,
                TemplatePart::Placeholder { value, .. } => self.split_safe_check_work(value),
            }),
            ValueKind::IsNaN(inner) => self.split_safe_check_work(inner),
            ValueKind::Materialize { value, value_move_outs, .. } => {
                self.split_safe_check_work(value)
                    || value_move_outs.iter().any(|value| self.split_safe_check_work(value))
            }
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
