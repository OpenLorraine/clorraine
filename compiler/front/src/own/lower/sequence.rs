//! Statement-level lowering for updates whose result is read.
//!
//! An eagerly evaluated `++`/`--` evaluates its place once, reads the old
//! value (postfix) or computes the successor (prefix), stores the wrapped
//! result back, and yields a temporary. The concrete width is chosen by the
//! ordinary binary emitter per instance, exactly as for compound assignment.
//! A deferred operand keeps its deferred form until the enclosing branch or
//! loop lowering places it on its evaluated path.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Lowers a value-position `++`/`--` on a numeric or generic place.
    ///
    /// An eager update emits the read, arithmetic and store as separate IR
    /// statements and yields the old or new temporary. A conditionally
    /// evaluated update (a short-circuit right operand, a `?:` arm or a loop
    /// condition without head statements) keeps the deferred update form for
    /// settlement to fill.
    pub(super) fn lower_update_value(&mut self, op: UnaryOp, operand: &'a Expr, ty: Ty) -> Value {
        let place = self.lower_value(operand);
        let deferred = self.defer_move_outs > 0
            || (self.in_loop_condition && !self.loop_condition_statements);
        let place = self.pin_deref_projection(place, deferred);
        if deferred {
            let update = Value::new(
                ty,
                ValueKind::Unary {
                    op,
                    operand: Box::new(place),
                },
            );
            return self.pin_update_value(update);
        }
        self.emit_update_statements(op, place, ty)
    }

    /// Settles a non-owning effect-form argument value at its own position.
    ///
    /// A call argument must be pure in the final graph. Scalar and view
    /// results are stored in a statement temporary at the argument's source
    /// position; owning calls keep the existing argument-owner binding.
    pub(in crate::own) fn settle_argument_effect(&mut self, value: Value) -> Value {
        if value.ty.is_fixed_array()
            || matches!(&value.kind, ValueKind::Call { callee, .. } if callee.starts_with("$cl_closure__"))
        {
            return value;
        }
        if !matches!(
            value.kind,
            ValueKind::Call { .. }
        ) {
            return value;
        }
        if self.owns_drop(&value.ty) || self.maybe_owns(&value.ty) {
            return value;
        }
        self.materialize_check_result(value)
    }

    /// Settles the operands of a raw or slice view returned from a function.
    ///
    /// A return value must be pure in the final graph, so a call or check
    /// nested in the view's pointer, length or offsets becomes a statement
    /// temporary before the return.
    pub(in crate::own) fn settle_return_view(&mut self, value: Value) -> Value {
        if matches!(value.kind, ValueKind::RawView { .. } | ValueKind::SliceView { .. }) {
            return self.settle_deferred_value(value);
        }
        value
    }

    /// Materializes an effect-form return value into a temporary statement.
    ///
    /// A return value must be pure in the final graph, so a call or other
    /// effect form cannot stay in the terminator. The temporary is not
    /// registered for release: the returned value transfers ownership out of
    /// the frame, exactly as a direct return of the call does.
    pub(in crate::own) fn materialize_return_effect(&mut self, value: Value, returns: &Ty) -> Value {
        let value = self.settle_return_literal(value);
        if pending_marker_id(&value).is_some() {
            let settled = self.settle_deferred_value(value);
            return self.purify_returned(settled, returns);
        }
        if matches!(value.kind, ValueKind::Call { .. }) && !is_template_call(&value) {
            return self.store_return_temp(value);
        }
        self.purify_returned(value, returns)
    }

    /// Purifies a returned value that is handed back as `returns`.
    ///
    /// A function that returns a view of an owned element or of the chosen
    /// one of several lends the storage: nothing moves out of it. The view is
    /// stored in a temporary of the view's own type, so the element stays
    /// with its container.
    fn purify_returned(&mut self, value: Value, returns: &Ty) -> Value {
        if Self::is_settled_pure(&value) || !is_view_like(returns) || pending_marker_id(&value).is_some() {
            return self.purify_return_value(value);
        }
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::ArrayLit { elements, fill } => {
                let element = returns.iterated_element();
                let elements = elements.into_iter().map(|value| self.purify_returned(value, &element)).collect();
                let fill = fill.map(|fill| Box::new(self.purify_returned(*fill, &element)));
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            ValueKind::Index { .. } | ValueKind::Conditional { .. }
                if !ty.is_fixed_array() && !is_view(&ty) && (self.owns_drop(&ty) || self.maybe_owns(&ty)) =>
            {
                let temp = self.new_temp(returns.clone());
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: returns.clone(),
                };
                self.emit_value_into_target(place, Value::new(ty, value.kind), false);
                Value::new(returns.clone(), ValueKind::Temp(temp))
            }
            kind => self.purify_return_value(Value::new(ty, kind)),
        }
    }

    /// True when a switch scrutinee carries an effect or trapping operation
    /// that the terminator cannot hold directly.
    pub(crate) fn switch_scrutinee_needs_settle(value: &Value) -> bool {
        if pending_marker_id(value).is_some() {
            return true;
        }
        match &value.kind {
            ValueKind::Call { callee, args, .. } if callee == "$cl_template__" => args.iter().any(
                |arg| match &arg.kind {
                    ValueKind::Cast { value: inner, .. } => Self::switch_scrutinee_needs_settle(inner),
                    _ => false,
                },
            ),
            ValueKind::Call { .. } => true,
            ValueKind::Unary { op, operand } => {
                op.is_update() || Self::switch_scrutinee_needs_settle(operand)
            }
            ValueKind::Binary { op, left, right } => {
                matches!(op, BinaryOp::Div | BinaryOp::Rem)
                    || Self::switch_scrutinee_needs_settle(left)
                    || Self::switch_scrutinee_needs_settle(right)
            }
            ValueKind::Cast { value: inner, .. } => {
                super::checks::cast_may_need_float_check(&value.ty, &inner.ty)
                    || Self::switch_scrutinee_needs_settle(inner)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                Self::switch_scrutinee_needs_settle(condition)
                    || Self::switch_scrutinee_needs_settle(then_value)
                    || Self::switch_scrutinee_needs_settle(else_value)
            }
            ValueKind::Member { base, .. } | ValueKind::IsNaN(base) => {
                Self::switch_scrutinee_needs_settle(base)
            }
            ValueKind::Index { base, index } => {
                Self::switch_scrutinee_needs_settle(base)
                    || Self::switch_scrutinee_needs_settle(index)
            }
            ValueKind::Len { value: inner, form } => match form {
                ir::LenForm::Zero | ir::LenForm::Extent(_) => false,
                _ => Self::switch_scrutinee_needs_settle(inner),
            },
            ValueKind::RawView { pointer, length, .. } => {
                Self::switch_scrutinee_needs_settle(pointer)
                    || Self::switch_scrutinee_needs_settle(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                Self::switch_scrutinee_needs_settle(source)
                    || Self::switch_scrutinee_needs_settle(lo)
                    || Self::switch_scrutinee_needs_settle(hi)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| Self::switch_scrutinee_needs_settle(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(Self::switch_scrutinee_needs_settle)
                    || fill
                        .as_deref()
                        .is_some_and(Self::switch_scrutinee_needs_settle)
            }
            _ => false,
        }
    }

    /// True when a returned value may be stored in a plain statement temporary
    /// without transferring ownership or a view backing.
    fn can_temp_return(&self, ty: &Ty) -> bool {
        !ty.is_fixed_array()
            && !ty.is_unknown()
            && !self.owns_drop(ty)
            && !self.maybe_owns(ty)
            && !self.sema.table.can_hold_view(ty)
    }

    /// Emits a value store into an existing target, splitting a conditional
    /// whose condition or arms carry effects into explicit branch blocks.
    ///
    /// The branch writes the existing target directly, so the target keeps its
    /// own binding, cleanup and view-widening semantics; no intervening result
    /// temporary is introduced. A pure conditional, and every non-conditional
    /// value, keeps the ordinary assignment path.
    pub(in crate::own) fn emit_value_into_target(
        &mut self,
        target: Place,
        value: Value,
        adopt: bool,
    ) {
        if let (ir::PlaceBase::Temp(temp), true) = (&target.base, target.projections.is_empty()) {
            self.note_carried_owners(*temp, &value, &target.ty);
        }
        if matches!(
            &value.kind,
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                ..
            }
        ) && Self::value_needs_effect_split(&value)
        {
            let ValueKind::Binary { op, left, right } = value.kind else {
                unreachable!("the guard matched a logical operator");
            };
            let ty = target.ty.clone();
            let cond_ty = left.ty.clone();
            let cond_id = self.new_temp(cond_ty.clone());
            let cond_place = Place {
                base: ir::PlaceBase::Temp(cond_id),
                projections: Vec::new(),
                ty: cond_ty.clone(),
            };
            self.emit_value_into_target(cond_place.clone(), *left, false);
            let condition = Value::new(cond_ty, ValueKind::Place(cond_place));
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
                condition,
                on_true,
                on_false,
                shape: BranchShape::If { join },
            });
            self.switch_to(right_block);
            if matches!(
                &right.kind,
                ValueKind::Conditional { .. }
                    | ValueKind::Binary {
                        op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                        ..
                    }
            ) && Self::value_needs_effect_split(&right)
            {
                self.emit_value_into_target(target.clone(), *right, adopt);
            } else {
                let right = self.settle_branch_expression(*right, true, true);
                if adopt {
                    self.emit(Statement::Adopt {
                        target: target.clone(),
                        value: right,
                    });
                } else {
                    self.emit_assigned_into_target(&target, right);
                }
            }
            self.terminate(Terminator::Goto(join));
            self.switch_to(short_block);
            let short = Value::new(ty, ValueKind::Bool(!and));
            if adopt {
                self.emit(Statement::Adopt {
                    target: target.clone(),
                    value: short,
                });
            } else {
                self.emit_assigned_into_target(&target, short);
            }
            self.terminate(Terminator::Goto(join));
            self.switch_to(join);
            return;
        }
        // An owned aggregate assignment to an existing user local keeps the
        // planner's conditional plan: its save and consumed-range analysis
        // depends on the Conditional value reaching the statement. Declarations,
        // compiler temporaries, scalar destinations and projections lower to
        // explicit branch blocks instead.
        if matches!(&value.kind, ValueKind::Conditional { .. })
            && Self::value_needs_effect_split(&value)
            && !matches!(target.base, ir::PlaceBase::Global(_))
            && !self.in_declaration_initializer
            && matches!(
                &target.base,
                ir::PlaceBase::Local(name)
                    if self
                        .bindings
                        .iter()
                        .any(|binding| binding.ir_name == *name && !binding.generated)
            )
            && target.projections.is_empty()
            && !is_view_like(&target.ty)
            && matches!(
                &target.ty.kind,
                TyKind::Array { .. } | TyKind::Struct(..)
            )
            && (self.owns_drop(&target.ty) || self.maybe_owns(&target.ty))
        {
            self.emit_assigned_into_target(&target, value);
            return;
        }
        if matches!(&value.kind, ValueKind::Conditional { .. })
            && Self::value_needs_effect_split(&value)
        {
            let ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } = value.kind
            else {
                unreachable!("the guard matched a conditional");
            };
            let cond_ty = condition.ty.clone();
            let cond_value = if Self::is_settled_pure(&condition) {
                *condition
            } else {
                let cond_id = self.new_temp(cond_ty.clone());
                let cond_place = Place {
                    base: ir::PlaceBase::Temp(cond_id),
                    projections: Vec::new(),
                    ty: cond_ty.clone(),
                };
                self.emit_value_into_target(cond_place.clone(), *condition, false);
                Value::new(cond_ty.clone(), ValueKind::Place(cond_place))
            };
            let then_block = self.new_block();
            let else_block = self.new_block();
            let join = self.new_block();
            self.terminate(Terminator::Branch {
                condition: cond_value.clone(),
                on_true: then_block,
                on_false: else_block,
                shape: BranchShape::If { join },
            });
            self.switch_to(then_block);
            self.emit_conditional_arm_into_target(&target, *then_value, adopt);
            self.terminate(Terminator::Goto(join));
            self.switch_to(else_block);
            self.emit_conditional_arm_into_target(&target, *else_value, adopt);
            self.terminate(Terminator::Goto(join));
            self.switch_to(join);
            return;
        }
        // An operand of a loop condition is lowered without its checks: they
        // run here, where a statement of the loop's head stores it.
        let emit_checks = self.force_checks || self.in_loop_condition;
        let value = self.settle_branch_expression(value, true, emit_checks);
        self.note_initializer_view_backings(&target.ty, &value);
        if adopt {
            self.emit(Statement::Adopt { target, value });
        } else {
            self.emit_assigned_into_target(&target, value);
        }
    }

    /// Settles one conditional arm into the existing destination target.
    fn emit_conditional_arm_into_target(
        &mut self,
        target: &Place,
        arm: Value,
        adopt: bool,
    ) {
        let saved_force = self.force_checks;
        self.force_checks = true;
        if matches!(
            &arm.kind,
            ValueKind::Conditional { .. }
                | ValueKind::Binary {
                    op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                    ..
                }
        ) && Self::value_needs_effect_split(&arm)
        {
            self.emit_value_into_target(target.clone(), arm, adopt);
            self.force_checks = saved_force;
            return;
        }
        let mut arm = self.settle_branch_expression(arm, true, true);
        self.force_checks = saved_force;
        if self.retain_view_backings {
            arm = self.materialize_view_projection_indices(arm);
        }
        self.note_initializer_view_backings(&target.ty, &arm);
        if self.retain_view_backings
            && is_view_like(&target.ty)
            && !target.ty.is_fixed_array()
        {
            arm = self.ensure_projection_lvalue(arm, true);
            self.note_initializer_view_backings(&target.ty, &arm);
        }
        if adopt {
            self.emit(Statement::Adopt {
                target: target.clone(),
                value: arm,
            });
            return;
        }
        self.emit_assigned_into_target(target, arm);
    }

    /// True when a folded `len` operand still carries an effect that must run.
    ///
    /// A direct fixed-array call (`len(mk())`) evaluates the call for its side
    /// effects even though the extent folds, while a pure conditional fold
    /// and an unresolved FFI operand stay unevaluated.
    pub(super) fn len_folded_operand_has_effect(value: &Value) -> bool {
        pending_marker_id(value).is_some()
            || matches!(
                &value.kind,
                ValueKind::Call { callee, .. } if callee != "$cl_template__"
            )
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
    }

    /// True when a folded `len` operand needs its effects settled at the
    /// evaluated position.
    ///
    /// A concrete extent created while lowering a deferred `len` carries the
    /// operand's effect value directly, so nested effect forms are walked
    /// recursively. An unresolved generic operand keeps the baseline top-level
    /// check: a generic conditional fold resolves to a constant and evaluates
    /// nothing at the concrete instance.
    pub(super) fn len_operand_has_effect(form: ir::LenForm, value: &Value) -> bool {
        match form {
            ir::LenForm::Extent(_) => Self::value_has_effect_form(value),
            _ => Self::len_folded_operand_has_effect(value),
        }
    }

    /// Settles one deferred branch expression at its evaluated position.
    ///
    /// Checks that deferred lowering postponed are emitted here in source
    /// order, while trapping reads and arithmetic keep their expression form
    /// where a statement value allows them. A materialization or carried
    /// effect becomes an explicit statement; a nested effect form becomes a
    /// temporary so the final value carries only effect-free operands.
    pub(in crate::own) fn settle_branch_expression(
        &mut self,
        value: Value,
        top_level: bool,
        emit_checks: bool,
    ) -> Value {
        if pending_marker_id(&value).is_some() {
            return self.settle_deferred_value(value);
        }
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let conditional = Value::new(
                    ty.clone(),
                    ValueKind::Conditional {
                        condition: Box::new(*condition),
                        then_value: Box::new(*then_value),
                        else_value: Box::new(*else_value),
                    },
                );
                if !Self::value_needs_effect_split(&conditional) {
                    return conditional;
                }
                let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = conditional.kind
                else {
                    unreachable!("the guard matched a conditional");
                };
                self.settle_conditional_read(
                    ty,
                    *condition,
                    *then_value,
                    *else_value,
                    emit_checks,
                )
            }
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                if callee == "$cl_template__" {
                    let args = args
                        .into_iter()
                        .map(|arg| {
                            let arg_ty = arg.ty.clone();
                            match arg.kind {
                                ValueKind::Cast { to, value: inner } if to.starts_with("__cl_template_") => {
                                    let settled = self.settle_branch_literal_operand(*inner, emit_checks, true);
                                    Value::new(arg_ty, ValueKind::Cast { to, value: Box::new(settled) })
                                }
                                other => Value::new(arg_ty, other),
                            }
                        })
                        .collect();
                    return Value::new(ty, ValueKind::Call { callee, type_args, args, receiver });
                }
                if callee.starts_with("$cl_closure__") {
                    let args = args
                        .into_iter()
                        .map(|capture| self.settle_branch_expression(capture, false, emit_checks))
                        .collect();
                    return Value::new(
                        ty,
                        ValueKind::Call { callee, type_args, args, receiver },
                    );
                }
                if callee == "$cl_closure_call__" {
                    let mut args = args.into_iter();
                    let Some(callable) = args.next() else {
                        return Value::new(
                            ty,
                            ValueKind::Call { callee, type_args, args: Vec::new(), receiver },
                        );
                    };
                    let callable = self.settle_branch_expression(callable, false, emit_checks);
                    let rest: Vec<Value> = args.map(|arg| self.settle_branch_argument(arg, emit_checks)).collect();
                    let mut settled_args = Vec::with_capacity(rest.len() + 1);
                    settled_args.push(callable);
                    settled_args.extend(rest);
                    let call = Value::new(
                        ty,
                        ValueKind::Call { callee, type_args, args: settled_args, receiver: None },
                    );
                    return if top_level { call } else { self.materialize_effect_operand(call) };
                }
                let receiver = receiver.map(|receiver| Box::new(self.settle_branch_argument(*receiver, emit_checks)));
                let args = args.into_iter().map(|arg| self.settle_branch_argument(arg, emit_checks)).collect();
                let call = Value::new(
                    ty,
                    ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    },
                );
                if top_level {
                    call
                } else {
                    self.materialize_effect_operand(call)
                }
            }
            ValueKind::Index { base, index } => {
                let base = self.settle_projection_operand(*base, emit_checks);
                let index = self.settle_branch_expression(*index, false, emit_checks);
                let (base, index) = if emit_checks {
                    // The check of a row or an array field needs its type only:
                    // a copy would hide that the element belongs to storage
                    // with a name.
                    let in_place = base.ty.is_fixed_array() && Self::names_storage(&base) && !Self::is_check_pure_value(&base);
                    let base = if in_place || Self::is_check_pure_value(&base) {
                        base
                    } else {
                        self.materialize_pure_operand(base)
                    };
                    let index = if Self::is_check_pure_value(&index) {
                        index
                    } else {
                        self.materialize_pure_operand(index)
                    };
                    self.emit(Statement::Check {
                        code: crate::ir::CheckCode::Bounds,
                        operands: crate::ir::CheckOperands::Bounds {
                            base: if in_place { Value::new(base.ty.clone(), ValueKind::Aggregate) } else { base.clone() },
                            index: index.clone(),
                        },
                    });
                    (base, index)
                } else {
                    (base, index)
                };
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::Div | BinaryOp::Rem),
                left,
                right,
            } => {
                let left = self.settle_branch_expression(*left, false, emit_checks);
                let right = self.settle_branch_expression(*right, false, emit_checks);
                let zero = ty.is_integer() && super::checks::constant_zero_divisor(&right);
                let (left, right) = if emit_checks {
                    let (left, right) = self.settle_compared_forms(left, right);
                    let left = if Self::is_check_pure_value(&left) {
                        left
                    } else {
                        self.materialize_pure_operand(left)
                    };
                    let right = if zero {
                        Value::new(right.ty.clone(), ValueKind::Int(0))
                    } else if Self::is_check_pure_value(&right) {
                        right
                    } else {
                        self.materialize_pure_operand(right)
                    };
                    self.emit(Statement::Check {
                        code: crate::ir::CheckCode::Division,
                        operands: crate::ir::CheckOperands::Division {
                            dividend: left.clone(),
                            divisor: right.clone(),
                        },
                    });
                    (left, right)
                } else {
                    let right = if zero {
                        Value::new(right.ty.clone(), ValueKind::Int(0))
                    } else {
                        right
                    };
                    (left, right)
                };
                Value::new(
                    ty,
                    ValueKind::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                )
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                left,
                right,
            } => self.settle_deferred_value(Value::new(
                ty,
                ValueKind::Binary { op, left, right },
            )),
            ValueKind::Binary { op, left, right } => {
                let left = self.settle_branch_expression(*left, false, emit_checks);
                let right = self.settle_branch_expression(*right, false, emit_checks);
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
                self.settle_deferred_value(Value::new(ty, ValueKind::Unary { op, operand }))
            }
            ValueKind::Unary { op, operand } => {
                let operand = match op {
                    // The operand of an address stays the place it names; its
                    // indexes are checked on this path.
                    UnaryOp::AddressOf if emit_checks => self.settle_call_operand(*operand),
                    UnaryOp::AddressOf => *operand,
                    _ => self.settle_branch_expression(*operand, false, emit_checks),
                };
                Value::new(
                    ty,
                    ValueKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Cast { to, value: inner } => {
                let inner = self.settle_branch_expression(*inner, false, emit_checks);
                let float_to_int = super::checks::cast_may_need_float_check(&ty, &inner.ty);
                let inner = if float_to_int
                    && emit_checks
                    && !Self::is_check_pure_value(&inner)
                {
                    self.materialize_pure_operand(inner)
                } else {
                    inner
                };
                if float_to_int && emit_checks {
                    self.emit(Statement::Check {
                        code: crate::ir::CheckCode::FloatRange,
                        operands: crate::ir::CheckOperands::FloatRange {
                            value: inner.clone(),
                            target: ty.clone(),
                        },
                    });
                }
                Value::new(
                    ty,
                    ValueKind::Cast {
                        to,
                        value: Box::new(inner),
                    },
                )
            }
            // The arms of a choice keep what they own while a field is read, and
            // a new value in one is released.
            ValueKind::Member { base, name } if self.chooses_an_owner(&base) && Self::value_has_effect_form(&base) => {
                self.settle_field_read(ty, *base, name)
            }
            ValueKind::Member { base, name } => {
                let full = Value::new(
                    ty.clone(),
                    ValueKind::Member {
                        base: base.clone(),
                        name: name.clone(),
                    },
                );
                let rebound = self.bind_residual_projection_root(full.clone());
                if let ValueKind::Member { base, name } = rebound.kind {
                    let base = self.settle_projection_operand(*base, emit_checks);
                    Value::new(
                        ty,
                        ValueKind::Member {
                            base: Box::new(base),
                            name,
                        },
                    )
                } else {
                    unreachable!("the projection shape is preserved")
                }
            }
            ValueKind::IsNaN(inner) => {
                let inner = self.settle_branch_expression(*inner, false, emit_checks);
                Value::new(ty, ValueKind::IsNaN(Box::new(inner)))
            }
            ValueKind::Len { value: inner, form } => {
                // A folded extent or zero renders a constant and never reads
                // its operand; an unresolved generic operand decides at the
                // concrete instance, so neither may settle effects here.
                let inner = match form {
                    ir::LenForm::Extent(_) => Box::new(self.run_len_operand(*inner)),
                    ir::LenForm::Unresolved => {
                        if Self::len_operand_has_effect(form, &inner) {
                            let settled = self.settle_len_effect(*inner);
                            if Self::is_check_pure_value(&settled) {
                                Box::new(settled)
                            } else {
                                Box::new(self.materialize_pure_operand(settled))
                            }
                        } else {
                            inner
                        }
                    }
                    ir::LenForm::Zero => inner,
                    _ => {
                        let inner = self.settle_branch_expression(*inner, false, emit_checks);
                        if Self::is_check_pure_value(&inner) {
                            Box::new(inner)
                        } else {
                            Box::new(self.materialize_pure_operand(inner))
                        }
                    }
                };
                Value::new(
                    ty,
                    ValueKind::Len {
                        value: inner,
                        form,
                    },
                )
            }
            ValueKind::RawView {
                kind,
                element,
                pointer,
                length,
            } => {
                let pointer = self.settle_branch_expression(*pointer, false, emit_checks);
                let length = self.settle_branch_expression(*length, false, emit_checks);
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
            ValueKind::SliceView {
                source,
                lo,
                hi,
                element,
                form,
            } => {
                let source = if self.is_built_array(&source) {
                    self.settle_view_source(*source)
                } else {
                    self.settle_branch_expression(*source, false, emit_checks)
                };
                let lo = self.settle_branch_expression(*lo, false, emit_checks);
                let hi = self.settle_branch_expression(*hi, false, emit_checks);
                let (source, lo, hi) = if emit_checks {
                    let source = if Self::is_check_pure_value(&source) || Self::names_array_storage(&source) {
                        source
                    } else {
                        self.materialize_pure_operand(source)
                    };
                    let lo = if Self::is_check_pure_value(&lo) {
                        lo
                    } else {
                        self.materialize_pure_operand(lo)
                    };
                    let hi = if Self::is_check_pure_value(&hi) {
                        hi
                    } else {
                        self.materialize_pure_operand(hi)
                    };
                    self.emit(Statement::Check {
                        code: crate::ir::CheckCode::Bounds,
                        operands: crate::ir::CheckOperands::SliceRange {
                            source: Self::range_check_source(&source),
                            lo: lo.clone(),
                            hi: hi.clone(),
                        },
                    });
                    (source, lo, hi)
                } else {
                    (source, lo, hi)
                };
                Value::new(
                    ty,
                    ValueKind::SliceView {
                        source: Box::new(source),
                        lo: Box::new(lo),
                        hi: Box::new(hi),
                        element,
                        form,
                    },
                )
            }
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let mut settled: Vec<(String, Value)> = Vec::with_capacity(fields.len());
                let mut viewed: Vec<bool> = Vec::with_capacity(fields.len());
                for (field, field_value) in fields {
                    let position = declared
                        .iter()
                        .find(|(declared, _)| declared == &field)
                        .map(|(_, field_ty)| field_ty.clone())
                        .unwrap_or_else(|| field_value.ty.clone());
                    let consume = !is_view_like(&position);
                    if Self::operand_settlement_emits(&field_value, emit_checks) {
                        let changes = Self::value_has_effect_form(&field_value);
                        for ((_, prior), viewed) in settled.iter_mut().zip(&viewed) {
                            *prior = self.freeze_literal_operand(prior.clone(), *viewed, changes);
                        }
                    }
                    let settled_value =
                        self.settle_branch_literal_operand(field_value, emit_checks, consume);
                    settled.push((field, settled_value));
                    viewed.push(!consume);
                }
                Value::new(ty, ValueKind::StructLit { name, fields: settled })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let element_ty = ty.iterated_element();
                let consume = !is_view_like(&element_ty);
                let mut settled: Vec<Value> = Vec::with_capacity(elements.len() + usize::from(fill.is_some()));
                for element in elements {
                    if Self::operand_settlement_emits(&element, emit_checks) {
                        let changes = Self::value_has_effect_form(&element);
                        for prior in settled.iter_mut() {
                            *prior = self.freeze_literal_operand(prior.clone(), !consume, changes);
                        }
                    }
                    let settled_value =
                        self.settle_branch_literal_operand(element, emit_checks, consume);
                    settled.push(settled_value);
                }
                let fill = fill.map(|fill| {
                    if Self::operand_settlement_emits(&fill, emit_checks) {
                        let changes = Self::value_has_effect_form(&fill);
                        for prior in settled.iter_mut() {
                            *prior = self.freeze_literal_operand(prior.clone(), !consume, changes);
                        }
                    }
                    Box::new(self.settle_branch_literal_operand(*fill, emit_checks, consume))
                });
                Value::new(ty, ValueKind::ArrayLit { elements: settled, fill })
            }
            other => Value::new(ty, other),
        }
    }

    /// Settles one argument or receiver of a call that stands in a branch.
    ///
    /// A lambda has no C expression an argument could hold, so it is stored.
    fn settle_branch_argument(&mut self, value: Value, emit_checks: bool) -> Value {
        let value = self.settle_branch_expression(value, false, emit_checks);
        if matches!(&value.kind, ValueKind::Call { callee, .. } if callee.starts_with("$cl_closure__")) {
            self.materialize_check_result(value)
        } else {
            value
        }
    }

    /// Gives each array literal that is an arm of `value` a temporary, which
    /// the arm's own path fills: C has no expression for the literal, and an
    /// argument or the base of an element read has no store that could spell
    /// it.
    pub(in crate::own) fn store_array_literal_arms(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        if !ty.is_fixed_array() || pending_marker_id(&value).is_some() {
            return value;
        }
        let ValueKind::Conditional { condition, then_value, else_value } = value.kind else {
            return value;
        };
        let mut store = |arm: Value| {
            Box::new(if matches!(arm.kind, ValueKind::ArrayLit { .. }) {
                self.materialize_guard_literal(arm)
            } else {
                self.store_array_literal_arms(arm)
            })
        };
        let (then_value, else_value) = (store(*then_value), store(*else_value));
        Value::new(ty, ValueKind::Conditional { condition, then_value, else_value })
    }

    /// Lowers a conditional read expression whose arms carry effects into a
    /// pure conditional over branch-local temporaries.
    ///
    /// The condition runs once into a temporary when it is not pure; each arm
    /// evaluates only in its own branch, and a fresh arm value binds to a
    /// statement temporary while a place arm stays a read so a receiver or
    /// projected read never moves the source.
    pub(super) fn settle_conditional_read(
        &mut self,
        ty: Ty,
        condition: Value,
        then_value: Value,
        else_value: Value,
        emit_checks: bool,
    ) -> Value {
        let cond_ty = condition.ty.clone();
        // A condition that names storage can be changed by a branch arm (for
        // example `flag ? bump() : ...` where `bump` writes `flag`), so the
        // value read by the branch must be stored once and the returned
        // conditional must read that same temporary. Only a compiler
        // temporary or a literal is stable enough to reuse directly.
        let cond_value = if pending_marker_id(&condition).is_none()
            && matches!(
                condition.kind,
                ValueKind::Temp(_)
                    | ValueKind::Int(_)
                    | ValueKind::Float(_)
                    | ValueKind::Char(_)
                    | ValueKind::Bool(_)
                    | ValueKind::Str(_)
                    | ValueKind::Null
            )
        {
            condition
        } else {
            let cond_id = self.new_temp(cond_ty.clone());
            let cond_place = Place {
                base: ir::PlaceBase::Temp(cond_id),
                projections: Vec::new(),
                ty: cond_ty.clone(),
            };
            let saved_force = self.force_checks;
            if emit_checks {
                self.force_checks = true;
            }
            self.emit_value_into_target(cond_place.clone(), condition, false);
            self.force_checks = saved_force;
            Value::new(cond_ty, ValueKind::Place(cond_place))
        };
        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition: cond_value.clone(),
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });
        self.switch_to(then_block);
        // Conditional arms are lowered in deferred mode, so their runtime
        // checks were never emitted; settle each arm with checks enabled on
        // the branch that evaluates it.
        let then_arm = self.settle_conditional_read_arm(then_value, true);
        self.terminate(Terminator::Goto(join));
        self.switch_to(else_block);
        let else_arm = self.settle_conditional_read_arm(else_value, true);
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
        Value::new(
            ty,
            ValueKind::Conditional {
                condition: Box::new(cond_value),
                then_value: Box::new(then_arm),
                else_value: Box::new(else_arm),
            },
        )
    }

    /// Settles one arm of a conditional read at its branch position.
    fn settle_conditional_read_arm(&mut self, arm: Value, emit_checks: bool) -> Value {
        let arm = self.settle_branch_expression(arm, true, emit_checks);
        if pending_marker_id(&arm).is_some()
            || (matches!(arm.kind, ValueKind::Call { .. }) && !is_template_call(&arm))
            || matches!(&arm.kind, ValueKind::Unary { op, .. } if op.is_update())
        {
            return self.materialize_check_result(arm);
        }
        arm
    }

    /// Settles one field, element or placeholder of a branch literal.
    ///
    /// A deferred literal leaves an owned place read in place so only the
    /// chosen arm moves it. Once the branch is explicit and eager, the field
    /// moves out here, exactly as an eager literal field lowers, before the
    /// enclosing literal or store releases its saved old value.
    pub(super) fn settle_branch_literal_operand(
        &mut self,
        value: Value,
        emit_checks: bool,
        consume_owned: bool,
    ) -> Value {
        let value = self.settle_branch_expression(value, false, emit_checks);
        let consume = consume_owned
            && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty))
            && matches!(
                &value.kind,
                ValueKind::Place(_) | ValueKind::Member { .. } | ValueKind::Index { .. }
            );
        let value = if consume && deref_rooted(&value) && Self::selects_an_element(&value) {
            self.settle_taken_argument(value)
        } else if consume {
            let consumed = self.consume_place(value);
            self.settle_deferred_value(consumed)
        } else {
            value
        };
        let value = self.materialize_effect_operand(value);
        // The store releases what its target held before it writes the literal,
        // so a number computed from a string there is computed here.
        if !is_view_like(&value.ty) && self.reads_a_lent_snapshot(&value) {
            return self.freeze_literal_read(value);
        }
        value
    }

    /// Binds a fresh owning projection root whose container has owning fields
    /// outside the selected path, so the root's un-moved fields release after
    /// the projection runs.
    pub(super) fn bind_residual_projection_root(&mut self, value: Value) -> Value {
        if self.defer_move_outs > 0 || self.speculative_lowering || self.retain_view_backings {
            return value;
        }
        if !self.projection_leaves_residual_owner(&value) {
            return value;
        }
        let Some(root) = Self::projection_chain_root(&value) else {
            return value;
        };
        let root = root.clone();
        if !matches!(
            root.kind,
            ValueKind::Call { .. }
                | ValueKind::StructLit { .. }
        ) || is_template_call(&root) || is_view_like(&root.ty)
            || !(self.owns_drop(&root.ty) || self.maybe_owns(&root.ty))
        {
            return value;
        }
        let bound = self.materialize_owned_argument(root, false);
        Self::replace_projection_root(value, bound)
    }

    /// True when the projection chain selects a field whose owning container
    /// still owns another field after the selection.
    fn projection_leaves_residual_owner(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, name } => {
                if self.type_has_other_owning_field(&base.ty, name) {
                    return true;
                }
                self.projection_leaves_residual_owner(base)
            }
            ValueKind::Index { base, .. } => self.projection_leaves_residual_owner(base),
            _ => false,
        }
    }

    /// True when the struct instance `ty` owns, or may own at an instance, a
    /// field other than `selected`.
    fn type_has_other_owning_field(&self, ty: &Ty, selected: &str) -> bool {
        let TyKind::Struct(struct_name, args) = &ty.kind else {
            return false;
        };
        let Some(fields) = self.sema.table.struct_fields(struct_name) else {
            return false;
        };
        let params = self
            .sema
            .table
            .struct_type_params(struct_name)
            .unwrap_or(&[]);
        fields.iter().any(|(field_name, field_ty)| {
            let field_ty = crate::types::substitute_instance(field_ty, params, args);
            field_name != selected && (!self.sema.table.duplicable(&field_ty) || self.maybe_owns(&field_ty))
        })
    }

    /// The root value at the bottom of a member/element projection chain.
    fn projection_chain_root(value: &Value) -> Option<&Value> {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                Self::projection_chain_root(base)
            }
            _ => Some(value),
        }
    }

    /// Rebuilds a projection chain with a new root value.
    fn replace_projection_root(value: Value, new_root: Value) -> Value {
        let ty = value.ty;
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = Self::replace_projection_root(*base, new_root);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = Self::replace_projection_root(*base, new_root);
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            _ => new_root,
        }
    }

    /// Settles the base of a projection at its evaluated position.
    ///
    /// A fresh owning call or literal root is bound to a statement owner with a
    /// pending release, so the projection reads its storage and the cleanup
    /// releases the fields the projection does not move out.
    fn settle_projection_operand(&mut self, value: Value, emit_checks: bool) -> Value {
        if matches!(
            value.kind,
            ValueKind::Call { .. }
                | ValueKind::StructLit { .. }
        ) && !is_template_call(&value) && !is_view_like(&value.ty)
            && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty))
            && self.retain_view_backings
        {
            return self.materialize_projection_root(value, true);
        }
        self.settle_branch_expression(value, false, emit_checks)
    }

    /// True when settling a literal operand may emit statements before the
    /// literal itself is stored, so earlier sibling reads must be frozen.
    fn operand_settlement_emits(value: &Value, emit_checks: bool) -> bool {
        Self::value_has_effect_form(value)
            || (emit_checks && Self::value_needs_effect_split(value))
    }

    /// Keeps what an earlier operand of a literal read while a later one runs.
    ///
    /// `changes` says that the later operand runs code. An array it could
    /// change, or a choice that reads what it could change, is then copied
    /// first, also inside a nested literal. A value with an owner is not
    /// copied: one that the literal takes over moves here, and one that it only
    /// views, as `viewed` says, stays where it is while its index and its
    /// condition are stored.
    pub(super) fn freeze_literal_operand(&mut self, value: Value, viewed: bool, changes: bool) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::ArrayLit { elements, fill } if ty.is_fixed_array() => {
                let viewed = is_view_like(&ty.iterated_element());
                let elements = elements.into_iter().map(|element| self.freeze_literal_operand(element, viewed, changes)).collect();
                let fill = fill.map(|fill| Box::new(self.freeze_literal_operand(*fill, viewed, changes)));
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            kind => {
                let value = Value::new(ty, kind);
                let waits = pending_marker_id(&value).is_none() && !Self::reads_only_temporaries(&value);
                if changes && waits && self.may_own(&value.ty) {
                    if viewed {
                        return self.pin_operand_location(value);
                    }
                    if matches!(value.kind, ValueKind::Conditional { .. }) {
                        return self.adopt_chosen_arm(value);
                    }
                }
                let copied = value.ty.is_fixed_array() && self.sema.table.duplicable(&value.ty) && !self.maybe_owns(&value.ty);
                let chosen = matches!(value.kind, ValueKind::Conditional { .. });
                if changes && copied && (chosen || Self::names_storage(&value)) && !Self::reads_only_temporaries(&value) {
                    return self.materialize_check_result(value);
                }
                self.freeze_literal_read(value)
            }
        }
    }

    /// True for a temporary, a part of one, or a stored choice between such.
    fn reads_only_temporaries(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Temp(_) | ValueKind::Int(_) | ValueKind::Bool(_) => true,
            ValueKind::Place(place) => matches!(place.base, ir::PlaceBase::Temp(_)),
            ValueKind::Member { base, .. } => Self::reads_only_temporaries(base),
            ValueKind::Index { base, index } => Self::reads_only_temporaries(base) && Self::reads_only_temporaries(index),
            ValueKind::Conditional { condition, then_value, else_value } => {
                [condition, then_value, else_value].into_iter().all(|part| Self::reads_only_temporaries(part))
            }
            _ => false,
        }
    }

    /// Copies a pure non-owning sibling read into a temporary before a later
    /// operand's statements can change the storage it reads.
    fn freeze_literal_read(&mut self, value: Value) -> Value {
        if value.ty.is_fixed_array()
            || self.owns_drop(&value.ty)
            || self.maybe_owns(&value.ty)
            || (pending_marker_id(&value).is_none()
                && matches!(
                    value.kind,
                    ValueKind::Int(_)
                        | ValueKind::Float(_)
                        | ValueKind::Char(_)
                        | ValueKind::Bool(_)
                        | ValueKind::Null
                        | ValueKind::Str(_)
                        | ValueKind::Temp(_)
                ))
        {
            return value;
        }
        self.materialize_check_result(value)
    }

    /// Materializes a value that is an effect form in a position that must
    /// carry only pure operands.
    fn materialize_effect_operand(&mut self, value: Value) -> Value {
        if is_template_call(&value) {
            return value;
        }
        if pending_marker_id(&value).is_some()
            || matches!(
                value.kind,
                ValueKind::Call { .. }
            )
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
        {
            if value.ty.is_fixed_array()
                && matches!(
                    value.kind,
                    ValueKind::Call { .. }
                )
            {
                return self.materialize_check_result(value);
            }
            if self.owns_drop(&value.ty) || self.maybe_owns(&value.ty) {
                return self.materialize_adopted_operand(value);
            }
            return self.materialize_check_result(value);
        }
        value
    }

    /// Settles any deferred materialization in `value` into explicit
    /// statements in the current block.
    pub(in crate::own) fn settle_materialize_value(&mut self, value: Value) -> Value {
        if !Self::value_contains_materialize(&value) {
            return value;
        }
        self.settle_deferred_value(value)
    }

    /// Emits the ordinary store of an already settled value into `target`.
    ///
    /// A moving value naming storage transfers through [`Statement::Move`],
    /// which copies and clears owned sources; every other value assigns. A
    /// part of a chosen value is a part of each choice, so the move empties
    /// the one it came from.
    pub(in crate::own) fn emit_assigned_into_target(&mut self, target: &Place, value: Value) {
        let value = self.settle_materialize_value(value);
        if !is_view(&target.ty)
            && (self.owns_drop(&target.ty) || self.maybe_owns(&target.ty))
            && matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
            && self.roots_in_conditional(&value)
        {
            if let Some(Value { kind: ValueKind::Conditional { condition, then_value, else_value }, .. }) =
                self.distribute_conditional_projection(&value)
            {
                self.emit_chosen_part(target, *condition, *then_value, *else_value);
                return;
            }
        }
        self.record_view_backing_aliases(target, &value);
        if !is_view(&target.ty)
            && (self.owns_drop(&target.ty)
                || self.maybe_owns(&target.ty)
                || target.ty.is_unknown())
            && matches!(
                value.kind,
                ValueKind::Place(_)
                    | ValueKind::Temp(_)
                    | ValueKind::Member { .. }
                    | ValueKind::Index { .. }
            )
        {
            // The place says which element it is, so a computed index is
            // stored first.
            let value = self.materialize_index_chain(value);
            let value = self.settle_materialize_value(value);
            if let Some(source) = self.value_place(&value) {
                self.emit(Statement::Move {
                    target: target.clone(),
                    source,
                });
                return;
            }
            self.emit(Statement::Assign {
                target: target.clone(),
                value,
            });
            return;
        }
        self.emit(Statement::Assign {
            target: target.clone(),
            value,
        });
    }

    /// Moves a part of the value a condition chooses into `target`, each part
    /// in a branch of its own.
    fn emit_chosen_part(&mut self, target: &Place, condition: Value, then_value: Value, else_value: Value) {
        let condition = self.ensure_pure_operand(condition);
        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition,
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });
        for (block, arm) in [(then_block, then_value), (else_block, else_value)] {
            self.switch_to(block);
            match arm.kind {
                ValueKind::Conditional { condition, then_value, else_value } => {
                    self.emit_chosen_part(target, *condition, *then_value, *else_value);
                }
                _ => self.emit_assigned_into_target(target, arm),
            }
            self.terminate(Terminator::Goto(join));
        }
        self.switch_to(join);
    }

    /// True when a value contains an effect form that must be settled into
    /// statements before it is snapshotted or stored.
    pub(super) fn value_has_effect_form(value: &Value) -> bool {
        pending_marker_id(value).is_some()
            || (!is_template_call(value) && matches!(value.kind, ValueKind::Call { .. }))
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
            || crate::ir::concrete::value_children(value)
                .into_iter()
                .any(Self::value_has_effect_form)
    }

    /// True when a value contains a deferred fill anywhere.
    pub(in crate::own) fn value_contains_materialize(value: &Value) -> bool {
        pending_marker_id(value).is_some()
            || crate::ir::concrete::value_children(value)
                .into_iter()
                .any(Self::value_contains_materialize)
    }

    /// True when a value carries an effect form or update that cannot stay
    /// nested in a statement value.
    pub(super) fn value_needs_effect_split(value: &Value) -> bool {
        if pending_marker_id(value).is_some() {
            return true;
        }
        match &value.kind {
            ValueKind::Call { callee, args, .. } if callee == "$cl_template__" => args.iter().any(|arg| match &arg.kind {
                ValueKind::Cast { value: inner, .. } => Self::value_needs_effect_split(inner),
                _ => false,
            }),
            ValueKind::Call { .. } => true,
            ValueKind::Unary { op, operand } => {
                op.is_update() || Self::value_needs_effect_split(operand)
            }
            ValueKind::Binary {
                op: BinaryOp::Div | BinaryOp::Rem,
                ..
            } => true,
            ValueKind::Binary { left, right, .. } => {
                Self::value_needs_effect_split(left) || Self::value_needs_effect_split(right)
            }
            ValueKind::Cast { value: inner, .. } => {
                super::checks::cast_may_need_float_check(&value.ty, &inner.ty)
                    || Self::value_needs_effect_split(inner)
            }
            ValueKind::Member { base: inner, .. } | ValueKind::IsNaN(inner) => {
                Self::value_needs_effect_split(inner)
            }
            ValueKind::Index { .. } => true,
            ValueKind::Len { value: inner, .. } => Self::value_needs_effect_split(inner),
            ValueKind::RawView { pointer, length, .. } => {
                Self::value_needs_effect_split(pointer) || Self::value_needs_effect_split(length)
            }
            ValueKind::SliceView { .. } => true,
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                Self::value_needs_effect_split(condition)
                    || Self::value_needs_effect_split(then_value)
                    || Self::value_needs_effect_split(else_value)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| Self::value_needs_effect_split(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(Self::value_needs_effect_split)
                    || fill.as_deref().is_some_and(Self::value_needs_effect_split)
            }
            ValueKind::Place(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::SizeOf(_)
            | ValueKind::OffsetOf { .. }
            | ValueKind::Aggregate
            | ValueKind::Temp(_) => false,
        }
    }

    /// Stores a returned view read in a non-releasing snapshot temporary.
    ///
    /// The copy names the same storage the read selected, so the return
    /// terminator reads a pure value while the view's provenance remains the
    /// source's own. A snapshot owns nothing of its own.
    fn store_return_snapshot(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.mark_lent_snapshot_temp(temp);
        let place = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        // A snapshot names a value the source still owns, so the store must
        // copy it without consuming the source (an owning raw-deref read would
        // otherwise empty its pointee and leak the moved value).
        self.emit(Statement::Adopt {
            target: place,
            value,
        });
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// Stores a returned value in a non-releasing temporary.
    ///
    /// What the operands of a returned call still have to run is settled
    /// first, as for a call that stands alone.
    fn store_return_temp(&mut self, value: Value) -> Value {
        let waits = match &value.kind {
            ValueKind::Call { args, receiver, .. } => {
                args.iter().chain(receiver.as_deref()).any(|operand| Self::value_has_effect_form(operand))
            }
            _ => false,
        };
        let value = if waits { self.settle_deferred_value(value) } else { value };
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        let place = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit(Statement::Assign {
            target: place,
            value,
        });
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// Replaces trapping operations a returned value still carries with
    /// temporaries, keeping pure operators and lazy branches in place.
    fn purify_return_value(&mut self, value: Value) -> Value {
        if Self::is_settled_pure(&value) {
            return value;
        }
        let ty = value.ty.clone();
        if pending_marker_id(&value).is_some() {
            let settled = self.settle_deferred_value(value);
            return self.purify_return_value(settled);
        }
        if matches!(value.kind, ValueKind::Call { .. }) && !is_template_call(&value) {
            return self.store_return_temp(value);
        }
        match value.kind {
            ValueKind::StructLit { name, fields } => {
                let fields = fields
                    .into_iter()
                    .map(|(field, field_value)| {
                        (field, self.purify_return_value(field_value))
                    })
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let elements = elements
                    .into_iter()
                    .map(|element| self.purify_return_value(element))
                    .collect();
                let fill = fill.map(|fill| Box::new(self.purify_return_value(*fill)));
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                left,
                right,
            } if self.split_pure_branch_work(&left) || !Self::is_settled_pure(&right) =>
            {
                // Any right operand that needs a statement gets a block of
                // its own; the arm for plain operators below runs both.
                let left = self.purify_condition_division(*left);
                self.build_logical_check_cfg(ty, op, left, *right, true)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } if self.can_split_type(&ty)
                && (self.split_pure_branch_work(&then_value)
                    || self.split_pure_branch_work(&else_value)) =>
            {
                let condition = self.purify_condition_division(*condition);
                self.build_conditional_check_cfg(
                    ty,
                    condition,
                    *then_value,
                    *else_value,
                    true,
                )
            }
            ValueKind::Binary {
                op: BinaryOp::Div | BinaryOp::Rem,
                ..
            }
                if self.can_temp_return(&ty) || ty.is_param() =>
            {
                self.store_return_temp(Value::new(ty, value.kind))
            }
            ValueKind::Index { .. }
                if self.can_temp_return(&ty) =>
            {
                self.store_return_temp(Value::new(ty, value.kind))
            }
            ValueKind::Index { .. }
                if !ty.is_fixed_array()
                    && (self.owns_drop(&ty) || self.maybe_owns(&ty)) =>
            {
                let consumed = self.consume_place(Value::new(ty, value.kind));
                self.settle_deferred_value(consumed)
            }
            ValueKind::Index { .. }
                if self.sema.table.can_hold_view(&ty) && !ty.is_fixed_array() =>
            {
                self.store_return_snapshot(Value::new(ty, value.kind))
            }
            ValueKind::Index { base, index } => {
                let base = self.purify_return_value(*base);
                let index = self.purify_return_value(*index);
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Binary { op, left, right } => {
                let left = self.purify_return_value(*left);
                let right = self.purify_return_value(*right);
                Value::new(
                    ty,
                    ValueKind::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                )
            }
            // An address is stored as it is, whatever it points at: a copy of
            // the operand would have an address of its own.
            ValueKind::Unary { op: UnaryOp::AddressOf, .. } => self.store_return_temp(Value::new(ty, value.kind)),
            ValueKind::Unary { op, operand } if !op.is_update() => {
                let operand = self.purify_return_value(*operand);
                Value::new(
                    ty,
                    ValueKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Cast { to, value: inner } => {
                let float_to_int = super::checks::cast_may_need_float_check(&ty, &inner.ty);
                let inner = self.purify_return_value(*inner);
                if float_to_int && self.can_temp_return(&ty) {
                    return self.store_return_temp(Value::new(
                        ty,
                        ValueKind::Cast { to, value: Box::new(inner) },
                    ));
                }
                Value::new(
                    ty,
                    ValueKind::Cast {
                        to,
                        value: Box::new(inner),
                    },
                )
            }
            // A copied field is read from its place; only a field that owns
            // something is moved out by the return.
            ValueKind::Member { base, name }
                if self.sema.table.duplicable(&ty) && !self.maybe_owns(&ty) && self.reads_from_an_owner(&base) =>
            {
                self.settle_field_read(ty, *base, name)
            }
            ValueKind::Member { base, name } => {
                let base = if matches!(base.kind, ValueKind::Index { .. })
                    && !Self::is_settled_pure(&base)
                    && !base.ty.is_fixed_array()
                {
                    self.store_return_snapshot(*base)
                } else {
                    self.purify_return_value(*base)
                };
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::IsNaN(inner) => {
                let inner = self.purify_return_value(*inner);
                Value::new(ty, ValueKind::IsNaN(Box::new(inner)))
            }
            ValueKind::Len { value: inner, form } => {
                // A folded extent or zero form renders a constant and never
                // reads its operand, so settling the operand would add an
                // evaluation the source does not have.
                let inner = match form {
                    ir::LenForm::Extent(_) => Box::new(self.run_len_operand(*inner)),
                    ir::LenForm::Unresolved => {
                        if Self::len_operand_has_effect(form, &inner) {
                            Box::new(self.purify_len_value(*inner))
                        } else {
                            inner
                        }
                    }
                    ir::LenForm::Zero => inner,
                    _ => Box::new(self.purify_len_value(*inner)),
                };
                Value::new(
                    ty,
                    ValueKind::Len {
                        value: inner,
                        form,
                    },
                )
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let temp = self.new_temp(ty.clone());
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: ty.clone(),
                };
                self.emit_value_into_target(
                    place,
                    Value::new(
                        ty.clone(),
                        ValueKind::Conditional {
                            condition,
                            then_value,
                            else_value,
                        },
                    ),
                    false,
                );
                Value::new(ty, ValueKind::Temp(temp))
            }
            other => Value::new(ty, other),
        }
    }

    /// True when a division operand contains an operation that cannot stay
    /// nested in a check operand, such as an index read or nested division.
    pub(super) fn division_operand_needs_temp(value: &Value) -> bool {
        if pending_marker_id(value).is_some() {
            return true;
        }
        match &value.kind {
            ValueKind::Index { .. }
            | ValueKind::Call { .. }
            => true,
            ValueKind::Binary { op, left, right } => {
                matches!(op, BinaryOp::Div | BinaryOp::Rem)
                    || Self::division_operand_needs_temp(left)
                    || Self::division_operand_needs_temp(right)
            }
            ValueKind::Unary { op, operand } => {
                op.is_update() || Self::division_operand_needs_temp(operand)
            }
            ValueKind::Cast { value: inner, .. } => {
                super::checks::cast_may_need_float_check(&value.ty, &inner.ty)
                    || Self::division_operand_needs_temp(inner)
            }
            ValueKind::Member { base: inner, .. }
            | ValueKind::Len { value: inner, .. }
            | ValueKind::IsNaN(inner) => Self::division_operand_needs_temp(inner),
            ValueKind::RawView { pointer, length, .. } => {
                Self::division_operand_needs_temp(pointer)
                    || Self::division_operand_needs_temp(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                Self::division_operand_needs_temp(source)
                    || Self::division_operand_needs_temp(lo)
                    || Self::division_operand_needs_temp(hi)
            }
            ValueKind::Conditional { condition, then_value, else_value } => {
                Self::division_operand_needs_temp(condition)
                    || Self::division_operand_needs_temp(then_value)
                    || Self::division_operand_needs_temp(else_value)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| Self::division_operand_needs_temp(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(Self::division_operand_needs_temp)
                    || fill
                        .as_deref()
                        .is_some_and(Self::division_operand_needs_temp)
            }
            _ => false,
        }
    }

    /// Materializes a non-pure but effect-free operand into a temporary
    /// without taking ownership of storage a read-only projection names.
    pub(super) fn materialize_pure_operand(&mut self, value: Value) -> Value {
        if self.owns_drop(&value.ty)
            && matches!(
                value.kind,
                ValueKind::Place(_)
                    | ValueKind::Member { .. }
                    | ValueKind::Index { .. }
                    | ValueKind::Unary {
                        op: UnaryOp::Deref,
                        ..
                    }
            )
        {
            let ty = value.ty.clone();
            let temp = self.new_temp(ty.clone());
            self.mark_lent_snapshot_temp(temp);
            let target = Place {
                base: ir::PlaceBase::Temp(temp),
                projections: Vec::new(),
                ty: ty.clone(),
            };
            self.emit(Statement::Adopt { target, value });
            return Value::new(ty, ValueKind::Temp(temp));
        }
        self.materialize_check_result(value)
    }

    /// Materializes non-pure operations in a branch or loop condition into
    /// statement temporaries, since the condition value must be pure.
    ///
    /// Trapping reads and divisions, effect forms and float-to-integer casts
    /// run in source order before the branch. Lazy short-circuit and
    /// conditional values stay compact here; their branches are lowered by the
    /// explicit branch paths when they carry work.
    pub(in crate::own) fn purify_condition_division(&mut self, value: Value) -> Value {
        if Self::is_settled_pure(&value) {
            return value;
        }
        if self.loop_condition_drain && Self::value_contains_materialize(&value) {
            return value;
        }
        if pending_marker_id(&value).is_some() {
            let settled = self.settle_deferred_value(value);
            if Self::is_settled_pure(&settled) {
                return settled;
            }
            if self.can_split_type(&settled.ty) {
                return self.materialize_pure_operand(settled);
            }
            return settled;
        }
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Binary {
                op: BinaryOp::Div | BinaryOp::Rem,
                ..
            }
            | ValueKind::Index { .. } => {
                self.materialize_pure_operand(Value::new(ty, value.kind))
            }
            ValueKind::Call { callee, type_args, args, receiver }
                if callee == "$cl_template__" =>
            {
                Value::new(ty, ValueKind::Call { callee, type_args, args, receiver })
            }
            ValueKind::Call { .. } => {
                if self.can_split_type(&ty) {
                    self.materialize_pure_operand(Value::new(ty, value.kind))
                } else {
                    Value::new(ty, value.kind)
                }
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                left,
                right,
            } if self.can_split_type(&ty)
                && (self.split_pure_branch_work(&left)
                    || self.split_pure_branch_work(&right)) =>
            {
                let left = self.purify_condition_division(*left);
                self.build_logical_check_cfg(ty, op, left, *right, true)
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                left,
                right,
            } => {
                let value = Value::new(
                    ty.clone(),
                    ValueKind::Binary { op, left, right },
                );
                if !Self::value_needs_effect_split(&value) || !self.can_split_type(&ty) {
                    return value;
                }
                let temp = self.new_temp(ty.clone());
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: ty.clone(),
                };
                self.emit_value_into_target(place, value, false);
                Value::new(ty, ValueKind::Temp(temp))
            }
            ValueKind::Binary { op, left, right } => {
                let left = self.purify_condition_division(*left);
                let right = self.purify_condition_division(*right);
                Value::new(
                    ty,
                    ValueKind::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                )
            }
            ValueKind::Unary { op, operand } => {
                let operand = self.purify_condition_division(*operand);
                Value::new(
                    ty,
                    ValueKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Cast { to, value: inner } => {
                let float_to_int = super::checks::cast_may_need_float_check(&ty, &inner.ty);
                let inner = self.purify_condition_division(*inner);
                let cast = Value::new(
                    ty,
                    ValueKind::Cast {
                        to,
                        value: Box::new(inner),
                    },
                );
                if float_to_int || !Self::is_settled_pure(&cast) {
                    if self.can_split_type(&cast.ty) {
                        self.materialize_pure_operand(cast)
                    } else {
                        cast
                    }
                } else {
                    cast
                }
            }
            ValueKind::Member { base, name } if self.reads_from_an_owner(&base) => self.settle_field_read(ty, *base, name),
            ValueKind::Member { base, name } => {
                let base = self.purify_condition_division(*base);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::IsNaN(inner) => {
                let inner = self.purify_condition_division(*inner);
                Value::new(ty, ValueKind::IsNaN(Box::new(inner)))
            }
            ValueKind::Len { value: inner, form } => {
                let inner = match form {
                    ir::LenForm::Extent(_) => Box::new(self.run_len_operand(*inner)),
                    ir::LenForm::Unresolved => {
                        if Self::len_operand_has_effect(form, &inner) {
                            let settled = self.settle_len_effect(*inner);
                            if Self::is_check_pure_value(&settled) {
                                Box::new(settled)
                            } else {
                                Box::new(self.materialize_pure_operand(settled))
                            }
                        } else {
                            inner
                        }
                    }
                    ir::LenForm::Zero => inner,
                    _ if self.chooses_an_owner(&inner) => {
                        let chosen = self.settle_chosen_read(*inner);
                        Box::new(self.materialize_lent_read(chosen))
                    }
                    _ => {
                        let inner = self.purify_condition_division(*inner);
                        if Self::is_check_pure_value(&inner) {
                            Box::new(inner)
                        } else {
                            Box::new(self.materialize_pure_operand(inner))
                        }
                    }
                };
                Value::new(
                    ty,
                    ValueKind::Len {
                        value: inner,
                        form,
                    },
                )
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } if self.can_split_type(&ty)
                && (self.split_pure_branch_work(&then_value)
                    || self.split_pure_branch_work(&else_value)) =>
            {
                let condition = self.purify_condition_division(*condition);
                self.build_conditional_check_cfg(
                    ty,
                    condition,
                    *then_value,
                    *else_value,
                    true,
                )
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let temp = self.new_temp(ty.clone());
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: ty.clone(),
                };
                self.emit_value_into_target(
                    place,
                    Value::new(
                        ty.clone(),
                        ValueKind::Conditional {
                            condition,
                            then_value,
                            else_value,
                        },
                    ),
                    false,
                );
                Value::new(ty, ValueKind::Temp(temp))
            }
            other => Value::new(ty, other),
        }
    }

    /// Stores the operands of a division that the check cannot compare in the
    /// form they have.
    pub(in crate::own) fn settle_compared_forms(&mut self, dividend: Value, divisor: Value) -> (Value, Value) {
        let (first, second) = super::checks::compared_forms(&dividend, &divisor);
        let mut settle = |value: Value, store: bool| {
            if store && pending_marker_id(&value).is_none() { self.materialize_pure_operand(value) } else { value }
        };
        (settle(dividend, first), settle(divisor, second))
    }

    /// Materializes a non-pure operand of a division check into a temporary.
    ///
    /// The check operands must be pure values; a trapping index or nested
    /// operation in one is stored in a temporary after its own checks ran.
    pub(in crate::own) fn purify_division_operand(&mut self, value: Value) -> Value {
        if Self::is_settled_pure(&value) || !Self::division_operand_needs_temp(&value) {
            return value;
        }
        if pending_marker_id(&value).is_some() {
            let settled = self.settle_deferred_value(value);
            if Self::is_settled_pure(&settled) {
                return settled;
            }
            return self.materialize_pure_operand(settled);
        }
        self.materialize_pure_operand(value)
    }

    /// True when `value` satisfies the verifier's pure-value grammar.
    pub(in crate::own) fn is_check_pure_value(value: &Value) -> bool {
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
            ValueKind::Member { base, .. } => Self::is_check_pure_value(base),
            ValueKind::Len { value, .. } => Self::is_check_pure_value(value),
            ValueKind::RawView { pointer, length, .. } => {
                Self::is_check_pure_value(pointer) && Self::is_check_pure_value(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                Self::is_check_pure_value(source)
                    && Self::is_check_pure_value(lo)
                    && Self::is_check_pure_value(hi)
            }
            ValueKind::IsNaN(inner) => Self::is_check_pure_value(inner),
            ValueKind::Unary { op, operand } => {
                !op.is_update() && Self::is_check_pure_value(operand)
            }
            ValueKind::Binary { op, left, right } => {
                !matches!(op, BinaryOp::Div | BinaryOp::Rem)
                    && Self::is_check_pure_value(left)
                    && Self::is_check_pure_value(right)
            }
            ValueKind::Cast { value: inner, .. } => {
                let float_to_int = super::checks::cast_may_need_float_check(&value.ty, &inner.ty);
                !float_to_int && Self::is_check_pure_value(inner)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                Self::is_check_pure_value(condition)
                    && Self::is_check_pure_value(then_value)
                    && Self::is_check_pure_value(else_value)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .all(|(_, field)| Self::is_check_pure_value(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().all(Self::is_check_pure_value)
                    && fill
                        .as_deref()
                        .is_none_or(Self::is_check_pure_value)
            }
            ValueKind::Call { callee, args, .. } if callee == "$cl_template__" => {
                args.iter().all(Self::is_check_pure_value)
            }
            ValueKind::Index { .. }
            | ValueKind::Call { .. }
            => false,
        }
    }

    /// Settles a non-pure operands of an eager bounds check into a temporary.
    pub(in crate::own) fn purify_check_operand(&mut self, value: Value) -> Value {
        if Self::is_check_pure_value(&value) {
            return value;
        }
        if pending_marker_id(&value).is_some() {
            let settled = self.settle_deferred_value(value);
            if Self::is_check_pure_value(&settled) {
                return settled;
            }
            return self.materialize_pure_operand(settled);
        }
        self.materialize_pure_operand(value)
    }

    /// True when the operand of a constant length has something to run, or
    /// makes a value that has to be released.
    pub(in crate::own) fn len_operand_runs(&self, operand: &Value) -> bool {
        !is_pure_value(operand) || super::checks::value_has_runtime_check(operand) || self.reads_new_literal(operand)
    }

    /// True for a literal that owns something, and for a part of one.
    fn reads_new_literal(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => self.may_own(&value.ty),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => self.reads_new_literal(base),
            _ => false,
        }
    }

    /// Runs the operand of a `len` whose value the type gives.
    ///
    /// The length is a constant, so the operand needs no storage: its calls,
    /// updates and checks run here as a discarded expression's do, and what it
    /// makes is released with the statement.
    pub(super) fn run_len_operand(&mut self, operand: Value) -> Value {
        if !self.len_operand_runs(&operand) {
            return operand;
        }
        let ty = operand.ty.clone();
        self.emit_discarded_value(operand);
        Value::new(ty, ValueKind::Aggregate)
    }

    /// Stores a direct effect operand of a structural `len` in a temporary.
    ///
    /// The temporary owns an owned call result for the statement's release,
    /// while a view or scalar operand becomes a plain temporary.
    fn settle_len_effect(&mut self, value: Value) -> Value {
        let value = self.settle_branch_expression(value, false, true);
        if pending_marker_id(&value).is_some() {
            let settled = self.settle_deferred_value(value);
            if Self::is_check_pure_value(&settled) {
                return settled;
            }
            return self.materialize_check_result(settled);
        }
        if Self::is_check_pure_value(&value) {
            return value;
        }
        self.materialize_check_result(value)
    }

    /// Purifies the operand of a returned structural `len`.
    fn purify_len_value(&mut self, value: Value) -> Value {
        let purified = if matches!(value.kind, ValueKind::Index { .. })
            && !Self::is_settled_pure(&value)
            && !value.ty.is_fixed_array()
        {
            self.store_return_snapshot(value)
        } else if pending_marker_id(&value).is_some()
            || matches!(&value.kind, ValueKind::Call { callee, .. } if callee != "$cl_template__")
        {
            self.settle_len_effect(value)
        } else if self.chooses_an_owner(&value) || matches!(value.kind, ValueKind::Member { .. }) && self.may_own(&value.ty) {
            // The length is returned, not the value: what is read stays with
            // its owner, and what an arm makes is released here.
            let read = self.settle_read_source(value);
            self.materialize_lent_read(read)
        } else {
            self.purify_return_value(value)
        };
        if Self::is_check_pure_value(&purified) {
            purified
        } else {
            self.materialize_pure_operand(purified)
        }
    }

    /// Settles effect-form fields and elements of a returned struct or array
    /// literal so the returned literal carries only pure values.
    fn settle_return_literal(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::StructLit { name, fields } => {
                let fields = fields
                    .into_iter()
                    .map(|(field, value)| (field, self.settle_return_literal_field(value)))
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let elements = elements
                    .into_iter()
                    .map(|element| self.settle_return_literal_field(element))
                    .collect();
                let fill = fill.map(|fill| Box::new(self.settle_return_literal_field(*fill)));
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            other => Value::new(ty, other),
        }
    }

    /// Settles one returned literal field or element value.
    fn settle_return_literal_field(&mut self, value: Value) -> Value {
        if matches!(value.kind, ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. }) {
            return self.settle_return_literal(value);
        }
        if value.ty.is_fixed_array() {
            return value;
        }
        if !pending_marker_id(&value).is_some()
            && !matches!(&value.kind, ValueKind::Call { callee, .. } if callee != "$cl_template__")
        {
            return value;
        }
        if pending_marker_id(&value).is_some() {
            return self.settle_deferred_value(value);
        }
        if self.owns_drop(&value.ty) || self.maybe_owns(&value.ty) {
            return self.materialize_adopted_operand(value);
        }
        self.materialize_check_result(value)
    }

    /// Settles an owner-free scalar operand at its own source position.
    ///
    /// A nested call or other effect form inside the operand cannot stay
    /// nested in an A-normal-form value, so its evaluation is emitted as a
    /// statement temporary before the enclosing construct reads it. The helper
    /// is a no-op in deferred paths (short-circuit right sides, conditional
    /// arms and loop conditions whose operands need no order of their own),
    /// whose control flow owns how the operand runs.
    pub(in crate::own) fn settle_scalar_child(&mut self, value: Value) -> Value {
        if self.defer_move_outs > 0
            || (self.in_loop_condition && !self.loop_condition_in_order)
            || self.speculative_lowering
            || self.suppress_scalar_settlement > 0
        {
            return value;
        }
        let mut value = value;
        if self.in_loop_condition {
            // The operand is stored in the loop's head, so what its calls make
            // gets its owners now instead of with the whole condition.
            self.materialize_owned_calls(&mut value);
        }
        self.settle_scalar_effects(value)
    }

    /// Materializes effect forms nested in an owner-free scalar value into
    /// statement temporaries in evaluation order.
    pub(in crate::own) fn settle_scalar_effects(&mut self, value: Value) -> Value {
        let splittable = self.can_split_type(&value.ty)
            || matches!(value.ty.kind, TyKind::Raw(_));
        if !splittable {
            return value;
        }
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                if callee.starts_with("$cl_closure__") || callee == "$cl_template__" {
                    return Value::new(
                        ty,
                        ValueKind::Call { callee, type_args, args, receiver },
                    );
                }
                let receiver = receiver.map(|receiver| {
                    Box::new(self.settle_scalar_effects(*receiver))
                });
                let args = args
                    .into_iter()
                    .map(|arg| self.settle_scalar_effects(arg))
                    .collect();
                let call = Value::new(
                    ty,
                    ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    },
                );
                self.materialize_check_result(call)
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                left,
                right,
            } if self.can_split_type(&ty)
                && (self.split_pure_branch_work(&left)
                    || self.split_pure_branch_work(&right)) =>
            {
                let left = self.purify_condition_division(*left);
                self.build_logical_check_cfg(ty, op, left, *right, true)
            }
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                left,
                right,
            } => Value::new(
                ty,
                ValueKind::Binary { op, left, right },
            ),
            ValueKind::Binary { op, left, right } => {
                let left = self.settle_scalar_effects(*left);
                let right = self.settle_scalar_effects(*right);
                Value::new(
                    ty,
                    ValueKind::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                )
            }
            ValueKind::Unary { op, operand } => {
                let operand = self.settle_scalar_effects(*operand);
                Value::new(
                    ty,
                    ValueKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Cast { to, value: inner } => {
                let inner = self.settle_scalar_effects(*inner);
                Value::new(
                    ty,
                    ValueKind::Cast {
                        to,
                        value: Box::new(inner),
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.settle_scalar_effects(*base);
                let index = self.settle_scalar_effects(*index);
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Len { value: inner, form } => {
                let inner = match form {
                    ir::LenForm::Extent(_) => Box::new(self.run_len_operand(*inner)),
                    ir::LenForm::Unresolved => {
                        if Self::len_operand_has_effect(form, &inner) {
                            Box::new(self.settle_len_effect(*inner))
                        } else {
                            inner
                        }
                    }
                    ir::LenForm::Zero => inner,
                    _ => {
                        let settled = if pending_marker_id(&inner).is_some()
                            || matches!(
                                inner.kind,
                                ValueKind::Call { .. }
                            )
                        {
                            self.settle_len_effect(*inner)
                        } else {
                            self.settle_scalar_effects(*inner)
                        };
                        Box::new(settled)
                    }
                };
                Value::new(
                    ty,
                    ValueKind::Len {
                        value: inner,
                        form,
                    },
                )
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition = self.settle_scalar_effects(*condition);
                Value::new(
                    ty,
                    ValueKind::Conditional {
                        condition: Box::new(condition),
                        then_value,
                        else_value,
                    },
                )
            }
            other => Value::new(ty, other),
        }
    }

    /// Settles an update target in a deferred branch or loop path.
    ///
    /// The lvalue shape is preserved while its base and index expressions are
    /// lowered to pure values and every element selection records its bounds
    /// check at its own position.
    pub(super) fn settle_update_lvalue(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.settle_update_lvalue(*base);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.settle_update_lvalue(*base);
                let index = self.settle_deferred_value(*index);
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::Bounds,
                    operands: crate::ir::CheckOperands::Bounds {
                        base: base.clone(),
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
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let operand = self.settle_deferred_value(*operand);
                Value::new(
                    ty,
                    ValueKind::Unary {
                        op: UnaryOp::Deref,
                        operand: Box::new(operand),
                    },
                )
            }
            other => self.settle_deferred_value(Value::new(ty, other)),
        }
    }

    /// Emits the read-modify-write statements of one eager update and returns
    /// its result temporary.
    pub(super) fn emit_update_statements(&mut self, op: UnaryOp, place: Value, ty: Ty) -> Value {
        let result = self.new_temp(ty.clone());
        self.emit_update_into(result, op, place, ty)
    }

    /// Emits the read-modify-write statements of one update into an existing
    /// result temporary.
    pub(super) fn emit_update_into(
        &mut self,
        result: ir::TempId,
        op: UnaryOp,
        place: Value,
        ty: Ty,
    ) -> Value {
        let increment = matches!(op, UnaryOp::PreIncrement | UnaryOp::PostIncrement);
        let prefix = matches!(op, UnaryOp::PreIncrement | UnaryOp::PreDecrement);
        let binary = if increment {
            BinaryOp::Add
        } else {
            BinaryOp::Sub
        };
        // The step is an unsuffixed C `1`, matching the update operator's
        // existing arithmetic spelling for every width.
        let one = Value::new(Ty::i32_ty(), ValueKind::Int(1));
        let result_place = Place {
            base: ir::PlaceBase::Temp(result),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        if prefix {
            let successor = self.update_successor(binary, place.clone(), one, &ty);
            self.emit(Statement::Assign {
                target: result_place,
                value: successor,
            });
            let value = Value::new(ty, ValueKind::Temp(result));
            self.store_update_target(&place, value.clone());
            value
        } else {
            self.emit(Statement::Assign {
                target: result_place,
                value: place.clone(),
            });
            let old = Value::new(ty.clone(), ValueKind::Temp(result));
            let successor = self.update_successor(binary, old.clone(), one, &ty);
            self.store_update_target(&place, successor);
            old
        }
    }

    /// Builds the wrapped successor expression of an update.
    ///
    /// The ordinary binary emitter already wraps signed and narrow integer
    /// arithmetic; a 32-bit unsigned result runs in its own unsigned C type
    /// already, so the explicit casts preserve the same spelling as the
    /// former update operator renderer.
    fn update_successor(&self, op: BinaryOp, left: Value, right: Value, ty: &Ty) -> Value {
        let unsigned_wide = matches!(
            &ty.kind,
            TyKind::Scalar(ScalarType::U32 | ScalarType::Usize)
        );
        let (left, right) = if unsigned_wide {
            let cast = |value: Value| {
                Value::new(
                    ty.clone(),
                    ValueKind::Cast {
                        to: ty.display(),
                        value: Box::new(value),
                    },
                )
            };
            (cast(left), cast(right))
        } else {
            (left, right)
        };
        let binary = Value::new(
            ty.clone(),
            ValueKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
        );
        if unsigned_wide {
            Value::new(
                ty.clone(),
                ValueKind::Cast {
                    to: ty.display(),
                    value: Box::new(binary),
                },
            )
        } else {
            binary
        }
    }

    /// Stores an update's new value back into its target lvalue.
    fn store_update_target(&mut self, place: &Value, value: Value) {
        if let Some(target) = self.place_from_lvalue(place) {
            self.emit(Statement::Assign { target, value });
            return;
        }
        let pointer = match &place.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => (**operand).clone(),
            _ => Value::new(
                place.ty.clone(),
                ValueKind::Unary {
                    op: UnaryOp::AddressOf,
                    operand: Box::new(place.clone()),
                },
            ),
        };
        self.emit(Statement::StorePointer { pointer, value });
    }

    /// True when a lowered value still contains a deferred update node.
    pub(super) fn value_contains_update(value: &Value) -> bool {
        if matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update()) {
            return true;
        }
        crate::ir::concrete::value_children(value)
            .into_iter()
            .any(Self::value_contains_update)
    }

    /// The IR place of an lvalue rooted in a named or temporary place.
    fn place_from_lvalue(&self, value: &Value) -> Option<Place> {
        match &value.kind {
            ValueKind::Place(place) => Some(place.clone()),
            ValueKind::Member { base, name } => {
                let mut place = self.place_from_lvalue(base)?;
                place.projections.push(ir::Projection::Field(name.clone()));
                place.ty = value.ty.clone();
                Some(place)
            }
            ValueKind::Index { base, index } => {
                let mut place = self.place_from_lvalue(base)?;
                match &index.kind {
                    ValueKind::Int(number) if *number >= 0 => place
                        .projections
                        .push(ir::Projection::Element(usize::try_from(*number).ok())),
                    ValueKind::Temp(temp) => {
                        place.projections.push(ir::Projection::ElementTemp(*temp));
                    }
                    _ => return None,
                }
                place.ty = value.ty.clone();
                Some(place)
            }
            _ => None,
        }
    }
}
