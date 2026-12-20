//! Statement-level lowering for updates whose result is read.
//!
//! An eagerly evaluated `++`/`--` evaluates its place once, reads the old
//! value (postfix) or computes the successor (prefix), stores the wrapped
//! result back, and yields a temporary. The concrete width is chosen by the
//! ordinary binary emitter per instance, exactly as for compound assignment.
//! A deferred operand keeps its guarded form until the enclosing branch/loop
//! lowering places it on its evaluated path.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Lowers a value-position `++`/`--` on a numeric or generic place.
    ///
    /// An eager update emits the read, arithmetic and store as separate IR
    /// statements and yields the old or new temporary. A conditionally
    /// evaluated update (a short-circuit right operand, a `?:` arm or a loop
    /// condition without head statements) keeps the deferred update form for
    /// the guard path to fill.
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
        if value.ty.is_fixed_array() || matches!(value.kind, ValueKind::Closure { .. }) {
            return value;
        }
        if !matches!(
            value.kind,
            ValueKind::Call { .. }
                | ValueKind::ClosureCall { .. }
                | ValueKind::Text { .. }
                | ValueKind::TemplateBuild(_)
                | ValueKind::Intrinsic { .. }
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
    pub(in crate::own) fn materialize_return_effect(&mut self, value: Value) -> Value {
        let value = self.settle_return_literal(value);
        if matches!(
            value.kind,
            ValueKind::Call { .. }
                | ValueKind::ClosureCall { .. }
                | ValueKind::Text { .. }
                | ValueKind::Closure { .. }
                | ValueKind::Intrinsic { .. }
                | ValueKind::Materialize { .. }
                | ValueKind::DiscardThen { .. }
        ) {
            return self.store_return_temp(value);
        }
        self.purify_return_value(value)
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

    /// Stores a returned value in a non-releasing temporary.
    fn store_return_temp(&mut self, value: Value) -> Value {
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
        if matches!(
            value.kind,
            ValueKind::Call { .. }
                | ValueKind::ClosureCall { .. }
                | ValueKind::Text { .. }
                | ValueKind::Closure { .. }
                | ValueKind::Intrinsic { .. }
                | ValueKind::Materialize { .. }
                | ValueKind::DiscardThen { .. }
        ) {
            if self.can_temp_return(&ty) {
                return self.store_return_temp(value);
            }
            return value;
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
            } if self.can_split_type(&ty)
                && (self.split_pure_branch_work(&left)
                    || self.split_pure_branch_work(&right)) =>
            {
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
            | ValueKind::Index { .. }
                if self.can_temp_return(&ty) =>
            {
                self.store_return_temp(Value::new(ty, value.kind))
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
            ValueKind::Unary {
                op: UnaryOp::AddressOf,
                ..
            } if self.can_temp_return(&ty) => {
                self.store_return_temp(Value::new(ty, value.kind))
            }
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
                let float_to_int = ty.is_integer()
                    && inner.ty.is_numeric()
                    && !inner.ty.is_integer();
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
            ValueKind::Member { base, name } => {
                let base = self.purify_return_value(*base);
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
                    ir::LenForm::Extent(_) | ir::LenForm::Zero | ir::LenForm::Unresolved => inner,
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
            other => Value::new(ty, other),
        }
    }

    /// True when a division operand contains an operation that cannot stay
    /// nested in a check operand, such as an index read or nested division.
    fn division_operand_needs_temp(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Index { .. }
            | ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
            | ValueKind::Text { .. }
            | ValueKind::TemplateBuild(_)
            | ValueKind::Closure { .. }
            | ValueKind::Intrinsic { .. }
            | ValueKind::Materialize { .. }
            | ValueKind::DiscardThen { .. } => true,
            ValueKind::Binary { op, left, right } => {
                matches!(op, BinaryOp::Div | BinaryOp::Rem)
                    || Self::division_operand_needs_temp(left)
                    || Self::division_operand_needs_temp(right)
            }
            ValueKind::Unary { op, operand } => {
                op.is_update() || Self::division_operand_needs_temp(operand)
            }
            ValueKind::Cast { value: inner, .. }
            | ValueKind::Member { base: inner, .. }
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
    fn materialize_pure_operand(&mut self, value: Value) -> Value {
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
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Binary {
                op: BinaryOp::Div | BinaryOp::Rem,
                ..
            }
            | ValueKind::Index { .. } => {
                self.materialize_pure_operand(Value::new(ty, value.kind))
            }
            ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
            | ValueKind::Text { .. } => {
                if self.can_split_type(&ty) {
                    self.materialize_pure_operand(Value::new(ty, value.kind))
                } else {
                    Value::new(ty, value.kind)
                }
            }
            ValueKind::Materialize { .. } | ValueKind::DiscardThen { .. } => {
                let settled = self.settle_deferred_value(Value::new(ty, value.kind));
                if Self::is_settled_pure(&settled) {
                    settled
                } else if self.can_split_type(&settled.ty) {
                    self.materialize_pure_operand(settled)
                } else {
                    settled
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
            } => Value::new(
                ty,
                ValueKind::Binary { op, left, right },
            ),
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
                let float_to_int = ty.is_integer()
                    && inner.ty.is_numeric()
                    && !inner.ty.is_integer();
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
                    ir::LenForm::Extent(_) | ir::LenForm::Zero | ir::LenForm::Unresolved => inner,
                    _ => Box::new(self.purify_condition_division(*inner)),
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
            ValueKind::Conditional { .. } => Value::new(ty, value.kind),
            other => Value::new(ty, other),
        }
    }

    /// Materializes a non-pure operand of a division check into a temporary.
    ///
    /// The check operands must be pure values; a trapping index or nested
    /// operation in one is stored in a temporary after its own checks ran.
    pub(in crate::own) fn purify_division_operand(&mut self, value: Value) -> Value {
        if Self::is_settled_pure(&value) || !Self::division_operand_needs_temp(&value) {
            return value;
        }
        let ty = value.ty.clone();
        if matches!(
            value.kind,
            ValueKind::Materialize { .. } | ValueKind::DiscardThen { .. }
        ) {
            let settled = self.settle_deferred_value(Value::new(ty, value.kind));
            if Self::is_settled_pure(&settled) {
                return settled;
            }
            return self.materialize_pure_operand(settled);
        }
        self.materialize_pure_operand(value)
    }

    /// True when `value` satisfies the verifier's pure-value grammar.
    fn is_check_pure_value(value: &Value) -> bool {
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
                let float_to_int = value.ty.is_integer()
                    && inner.ty.is_numeric()
                    && !inner.ty.is_integer();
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
            ValueKind::TemplateBuild(pieces) => pieces.iter().all(|piece| match piece {
                TemplatePart::Literal(_) => true,
                TemplatePart::Placeholder { value, .. } => Self::is_check_pure_value(value),
            }),
            ValueKind::Index { .. }
            | ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
            | ValueKind::Text { .. }
            | ValueKind::Closure { .. }
            | ValueKind::Intrinsic { .. }
            | ValueKind::Materialize { .. }
            | ValueKind::DiscardThen { .. } => false,
        }
    }

    /// Settles a non-pure operands of an eager bounds check into a temporary.
    pub(in crate::own) fn purify_check_operand(&mut self, value: Value) -> Value {
        if Self::is_check_pure_value(&value) {
            return value;
        }
        if matches!(
            value.kind,
            ValueKind::Materialize { .. } | ValueKind::DiscardThen { .. }
        ) {
            let settled = self.settle_deferred_value(value);
            if Self::is_check_pure_value(&settled) {
                return settled;
            }
            return self.materialize_pure_operand(settled);
        }
        self.materialize_pure_operand(value)
    }

    /// Stores a direct effect operand of a structural `len` in a temporary.
    ///
    /// The temporary owns an owned call result for the statement's release,
    /// while a view or scalar operand becomes a plain temporary.
    fn settle_len_effect(&mut self, value: Value) -> Value {
        if matches!(
            value.kind,
            ValueKind::Materialize { .. } | ValueKind::DiscardThen { .. }
        ) {
            let settled = self.settle_deferred_value(value);
            if Self::is_check_pure_value(&settled) {
                return settled;
            }
            return self.materialize_check_result(settled);
        }
        self.materialize_check_result(value)
    }

    /// Purifies the operand of a returned structural `len`.
    fn purify_len_value(&mut self, value: Value) -> Value {
        let purified = if matches!(
            value.kind,
            ValueKind::Call { .. }
                | ValueKind::ClosureCall { .. }
                | ValueKind::Text { .. }
                | ValueKind::Intrinsic { .. }
                | ValueKind::Materialize { .. }
                | ValueKind::DiscardThen { .. }
        ) {
            self.settle_len_effect(value)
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
        if !matches!(
            value.kind,
            ValueKind::Call { .. }
                | ValueKind::ClosureCall { .. }
                | ValueKind::Text { .. }
                | ValueKind::Closure { .. }
                | ValueKind::Intrinsic { .. }
                | ValueKind::Materialize { .. }
                | ValueKind::DiscardThen { .. }
        ) {
            return value;
        }
        if matches!(
            value.kind,
            ValueKind::Materialize { .. } | ValueKind::DiscardThen { .. }
        ) && !mentions_type_param(&value.ty)
        {
            return self.settle_deferred_value(value);
        }
        if self.owns_drop(&value.ty) || self.maybe_owns(&value.ty) {
            return self.materialize_adopted_operand(value);
        }
        self.materialize_check_result(value)
    }

    /// Settles a direct effect form in an eager array-literal element at
    /// its own source position.
    ///
    /// Only owner-free scalar results are stored here: ownership and view
    /// lowering keeps its existing literal paths, while these scalar calls
    /// become statement temporaries so the literal carries no nested effect.
    pub(in crate::own) fn settle_eager_literal_operand(&mut self, value: Value) -> Value {
        if !self.literal_settle_scope
            || self.defer_move_outs > 0
            || self.in_loop_condition
            || self.speculative_lowering
            || value.ty.is_unknown()
            || value.ty.is_fixed_array()
            || is_view_like(&value.ty)
        {
            return value;
        }
        let scalar = self.can_split_type(&value.ty);
        let owning = self.owns_drop(&value.ty) || self.maybe_owns(&value.ty);
        if !scalar && !owning {
            return value;
        }
        if matches!(
            value.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
        ) {
            if owning {
                return self.materialize_adopted_operand(value);
            }
            return self.materialize_value(value);
        }
        value
    }

    /// Settles an owner-free scalar operand at its own source position.
    ///
    /// A nested call or other effect form inside the operand cannot stay
    /// nested in an A-normal-form value, so its evaluation is emitted as a
    /// statement temporary before the enclosing construct reads it. The helper
    /// is a no-op in deferred paths (short-circuit right sides, conditional
    /// arms and loop conditions), whose control flow owns how the operand runs.
    pub(in crate::own) fn settle_scalar_child(&mut self, value: Value) -> Value {
        if self.defer_move_outs > 0
            || self.in_loop_condition
            || self.speculative_lowering
            || self.suppress_scalar_settlement > 0
        {
            return value;
        }
        self.settle_scalar_effects(value)
    }

    /// Materializes effect forms nested in an owner-free scalar value into
    /// statement temporaries in evaluation order.
    pub(in crate::own) fn settle_scalar_effects(&mut self, value: Value) -> Value {
        if !self.can_split_type(&value.ty) {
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
            ValueKind::ClosureCall { callable, args } => {
                let callable = self.settle_scalar_effects(*callable);
                let args = args
                    .into_iter()
                    .map(|arg| self.settle_scalar_effects(arg))
                    .collect();
                let call = Value::new(
                    ty,
                    ValueKind::ClosureCall {
                        callable: Box::new(callable),
                        args,
                    },
                );
                self.materialize_check_result(call)
            }
            ValueKind::Text { value: inner, form } => {
                let inner = self.settle_scalar_effects(*inner);
                let text = Value::new(
                    ty,
                    ValueKind::Text {
                        value: Box::new(inner),
                        form,
                    },
                );
                self.materialize_check_result(text)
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
                    ir::LenForm::Extent(_)
                    | ir::LenForm::Zero
                    | ir::LenForm::Unresolved => inner,
                    _ => {
                        let inner = if matches!(
                            inner.kind,
                            ValueKind::Call { .. }
                                | ValueKind::ClosureCall { .. }
                                | ValueKind::Text { .. }
                                | ValueKind::Intrinsic { .. }
                                | ValueKind::Materialize { .. }
                                | ValueKind::DiscardThen { .. }
                        ) {
                            self.settle_len_effect(*inner)
                        } else {
                            self.settle_scalar_effects(*inner)
                        };
                        Box::new(inner)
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
