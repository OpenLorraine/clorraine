//! Update, literal and lent-operand pinning and loop-condition operands.

use super::*;
use super::stability::{is_pure_value, selects_plain_places};

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Binds a value whose evaluation position matters to a statement temporary.
    ///
    /// Evaluation is strictly left-to-right, and C leaves the order of a
    /// binary's operands and a call's arguments unspecified. When one of them
    /// updates a place, the update and every value the update can affect are
    /// stored into temporaries where they are lowered, so the operation reads
    /// the temporaries and the emitted C has one defined order. Only a value
    /// whose copy carries no ownership is pinned — the update leaves and the
    /// reads they can affect are scalars — and a constant has no position to
    /// lose. A guarded operand keeps its existing spelling, because a statement
    /// emitted here would run on a path that may skip it. A loop condition
    /// re-evaluates its operands every iteration, so its pin defers to a
    /// per-iteration materialization instead of a statement before the loop.
    pub(in crate::own) fn pin_update_value(&mut self, value: Value) -> Value {
        if self.defer_move_outs > 0 {
            // A conditionally evaluated operand keeps a statement-free
            // spelling, so its updating part settles through the deferred
            // fill: the update completes at its source position on the path
            // that evaluates the operand, and the enclosing expression reads
            // the filled temporary instead of an unsequenced update. A scalar
            // that already fills its own temporary there (an integer update)
            // is settled at that position, so a second copy adds nothing.
            if matches!(value.kind, ValueKind::Materialize { .. })
                && self.sema.table.duplicable(&value.ty)
            {
                return value;
            }
            // A read of owned storage (an element, a member, a dereference)
            // is lent, not owned: copying it into a temporary that the
            // statement releases would free the value the container still
            // owns. It keeps its place, exactly as an eager pin leaves it.
            if (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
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
                return value;
            }
            let value = self.wrap_mixed_lent_conditional(value);
            // A lent selection (`run ? a : b` of reads whose type may own,
            // passed to a lend) reads the selected place on the evaluated
            // path, exactly as a single lent read does, when no arm has a
            // run-time index or dereference a later operand could change.
            if self.pin_lends && self.is_lent_selection(&value) && selects_plain_places(&value) {
                return self.pin_selection_condition(value);
            }
            if self.pin_lends && self.is_lent_selection(&value) {
                // A lent selection whose arm indexes or dereferences storage
                // cannot be re-read after a later operand; snapshot it into a
                // non-owning temporary that copies the selected arm without
                // moving either source.
                return self.lent_snapshot(value);
            }
            // A pure scalar read keeps its position too: a later operand on
            // the same path may change what it reads (`c && i + i++ == 2`),
            // so it is copied by a forced deferred fill. A constant and a
            // filled temporary have no position to lose.
            if is_pure_value(&value)
                && self.sema.table.duplicable(&value.ty)
                && !value.ty.is_fixed_array()
                && !matches!(
                    value.kind,
                    ValueKind::Int(_)
                        | ValueKind::Float(_)
                        | ValueKind::Char(_)
                        | ValueKind::Str(_)
                        | ValueKind::Bool(_)
                        | ValueKind::Null
                        | ValueKind::Temp(_)
                )
            {
                return self.materialize_forced(value, false);
            }
            return self.materialize_guard_operand(value);
        }
        if self.in_loop_condition && !self.loop_condition_statements {
            return self.materialize_loop_condition_operand(value);
        }
        // An eagerly evaluated operand that already defers its fill (a
        // side-effecting index or divisor) would otherwise be filled by the
        // consuming statement's guards, after every later operand's pin; it is
        // settled here instead, at its own position.
        if let ValueKind::Materialize {
            temp: Some(_),
            destination: None,
            move_outs,
            value_move_outs,
            ..
        } = &value.kind
        {
            if move_outs.is_empty()
                && value_move_outs.is_empty()
                && self.sema.table.duplicable(&value.ty)
            {
                return self.settle_projection_base(value);
            }
            return value;
        }
        // A lent dereference of an impure pointer expression pins the
        // pointer at its own position, so the dereference does not run after
        // a later sibling argument.
        let value = if self.pin_lends && self.defer_move_outs == 0 && !self.in_loop_condition {
            self.pin_deref_projection(value, false)
        } else {
            value
        };
        if !(self.sema.table.duplicable(&value.ty)
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update()))
            || matches!(
                value.kind,
                ValueKind::Int(_)
                    | ValueKind::Float(_)
                    | ValueKind::Char(_)
                    | ValueKind::Str(_)
                    | ValueKind::Bool(_)
                    | ValueKind::Null
                    | ValueKind::Aggregate
                    | ValueKind::Temp(_)
                    | ValueKind::Materialize { .. }
            )
        {
            return value;
        }
        // A read of storage whose type may own at an instance (a value of
        // type `T`, or a member, element or pointee of one) stays owned by
        // its place. The snapshot only fixes where the value is read, so it
        // is marked as owning nothing: at an owning instance it is a second
        // name for the caller's value, never a value to release.
        let lent_read = self.is_lent_read(&value) || (self.pin_lends && self.is_lent_selection(&value));
        let value = if value.ty.is_fixed_array() {
            self.bind_fixed_array_root(value)
        } else {
            value
        };
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        let value = if Self::value_has_effect_form(&value) {
            self.settle_branch_expression(value, true, true)
        } else {
            value
        };
        self.record_view_backing_aliases(&target, &value);
        if lent_read {
            self.mark_lent_snapshot_temp(temp);
            self.emit(Statement::Adopt { target, value });
        } else {
            self.emit(Statement::Assign { target, value });
        }
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// Collects the leaf elements of a fixed-array literal in source order:
    /// a nested fixed-array literal (a row) contributes its own leaves, and a
    /// fill comes after the elements it follows.
    pub(super) fn collect_fixed_literal_leaves(
        &self,
        elements: &'a [Expr],
        fill: Option<&'a Expr>,
        leaves: &mut Vec<&'a Expr>,
    ) {
        for element in elements.iter().chain(fill) {
            match &element.kind {
                ExprKind::ArrayLiteral { elements, fill } if self.is_fixed_array_literal(element) => {
                    self.collect_fixed_literal_leaves(elements, fill.as_deref(), leaves);
                }
                _ => leaves.push(element),
            }
        }
    }

    /// True when `expr` is an array literal of a fixed-array type, which is
    /// stored element by element.
    pub(super) fn is_fixed_array_literal(&self, expr: &Expr) -> bool {
        matches!(expr.kind, ExprKind::ArrayLiteral { .. }) && self.ty(expr).is_fixed_array()
    }

    /// The next leaf's order pin from the enclosing fixed-array literal, or
    /// no pin when there is none (a guarded or loop context).
    pub(super) fn next_literal_leaf_pin(&mut self) -> bool {
        self.literal_leaf_pins
            .as_mut()
            .and_then(|pins| pins.pop_front())
            .unwrap_or(false)
    }

    /// True when an order pin may store this literal operand in a temporary.
    ///
    /// A fixed-array operand keeps its element-wise store (a copy through a
    /// temporary would also drop a `volatile` qualifier), and inside a guarded
    /// or loop context only a copyable, non-owning operand is pinned: an owned
    /// operand there would be released by the deferred fill while the literal
    /// also owns it.
    /// Pins the effectful leaves inside a literal field in source order.
    ///
    /// A fixed-array field keeps its element-wise store and cannot be pinned
    /// as one value, but an effectful element still has to run before a later
    /// field's check or effect. Each leaf effect becomes a statement at its
    /// source position while the literal is lowered, so the enclosing
    /// statement's guards run after the leaf effects.
    pub(super) fn pin_literal_effect_leaves(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        self.pin_literal_effect_leaves_at(value, &ty)
    }

    /// Pins literal effect leaves with their declared destination types so a
    /// view element keeps an owning backing instead of an adopting alias.
    fn pin_literal_effect_leaves_at(&mut self, value: Value, ty: &Ty) -> Value {
        let own_ty = value.ty.clone();
        match value.kind {
            ValueKind::ArrayLit { elements, fill } => {
                let element_ty = ty.iterated_element();
                let elements = elements
                    .into_iter()
                    .map(|element| self.pin_literal_effect_leaves_at(element, &element_ty))
                    .collect();
                let fill = fill.map(|fill| {
                    Box::new(self.pin_literal_effect_leaves_at(*fill, &element_ty))
                });
                Value::new(own_ty, ValueKind::ArrayLit { elements, fill })
            }
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(ty, &name);
                let fields = fields
                    .into_iter()
                    .map(|(field_name, field)| {
                        let field_ty = declared
                            .iter()
                            .find(|(declared, _)| declared == &field_name)
                            .map(|(_, field_ty)| field_ty.clone())
                            .unwrap_or_else(|| field.ty.clone());
                        (
                            field_name,
                            self.pin_literal_effect_leaves_at(field, &field_ty),
                        )
                    })
                    .collect();
                Value::new(own_ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::Member { base, name } => {
                let base_ty = base.ty.clone();
                let base = self.pin_literal_effect_leaves_at(*base, &base_ty);
                Value::new(own_ty, ValueKind::Member { base: Box::new(base), name })
            }
            ValueKind::Index { base, index } => {
                let base_ty = base.ty.clone();
                let index_ty = index.ty.clone();
                let base = self.pin_literal_effect_leaves_at(*base, &base_ty);
                let index = self.pin_literal_effect_leaves_at(*index, &index_ty);
                Value::new(own_ty, ValueKind::Index { base: Box::new(base), index: Box::new(index) })
            }
            other => {
                let value = Value::new(own_ty, other);
                if matches!(value.kind, ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. })
                    || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
                {
                    self.pin_literal_operand(value, ty)
                } else {
                    value
                }
            }
        }
    }

    pub(super) fn literal_operand_pinnable(&self, value: &Value) -> bool {
        if value.ty.is_fixed_array() {
            return false;
        }
        let eager = self.defer_move_outs == 0
            && (!self.in_loop_condition || self.loop_condition_statements);
        eager || (self.sema.table.duplicable(&value.ty) && !self.maybe_owns(&value.ty))
    }

    /// Pins one literal operand at its source position when the literal
    /// contains an update or a template placeholder.
    ///
    /// A C initializer list leaves its operands' order unspecified, and a
    /// template copy emits a statement at its own field, so every earlier
    /// operand of such a literal binds where it stands. A duplicable value or
    /// an update uses the plain statement temporary. An owning call or an
    /// owning non-fixed `StructLit` binds to an adopting `Statement::Adopt`
    /// temporary: the literal stores the handle/fields and a loop re-entry must
    /// not release a value the literal now owns. When the literal position is
    /// a view, the operand is borrowed rather than consumed, so the owning
    /// value binds to a scope owner that stays alive for the view. A
    /// fixed-array value keeps the existing element-wise store path. A
    /// non-owning aggregate or an `ArrayLit` stays inline; a value that already
    /// names a place keeps its consuming move, and a guarded operand keeps its
    /// deferred fill.
    pub(super) fn pin_literal_operand(&mut self, value: Value, target_ty: &Ty) -> Value {
        if self.defer_move_outs > 0 || (self.in_loop_condition && !self.loop_condition_statements) {
            return self.pin_update_value(value);
        }
        if self.sema.table.duplicable(&value.ty)
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
        {
            return self.pin_update_value(value);
        }
        if value.ty.is_unknown()
            || !matches!(
                value.kind,
                ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
                    | ValueKind::StructLit { .. }
                    | ValueKind::ArrayLit { .. }
            )
        {
            return value;
        }
        // A pinned owning call or aggregate is adopted: the literal stores its
        // handle/fields, and a loop re-entry must not release a value the
        // literal now owns. A fixed array keeps the existing store path, which
        // handles the element-wise copy and move. A non-owning aggregate keeps
        // its inline value.
        if value.ty.is_fixed_array() {
            self.materialize_value(value)
        } else if (matches!(value.kind, ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. })
            || matches!(value.kind, ValueKind::StructLit { .. }))
            && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty))
        {
            if is_view_like(target_ty) {
                self.materialize_scoped_owner(value)
            } else {
                self.materialize_adopted_operand(value)
            }
        } else if matches!(value.kind, ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. }) {
            value
        } else {
            self.materialize_value(value)
        }
    }

    /// Stores an owning operand at its source position without a previous-value
    /// release.
    ///
    /// The consumer (a literal field or a template part) adopts the value. The
    /// temporary is a non-owning alias: a loop re-entry overwrites it without
    /// freeing the storage the consumer already owns.
    pub(super) fn materialize_adopted_operand(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        if !(self.owns_drop(&ty) || self.maybe_owns(&ty)) {
            return self.materialize_value(value);
        }
        let temp = self.new_temp(ty.clone());
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit_value_into_target(target, value, true);
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// True when `value` reads storage whose type may own at an instance: a
    /// value of type `T`, or a member, element or pointee of one.
    ///
    /// The storage keeps owning the value, so an order-pin snapshot of such a
    /// read is a second name for it and must never be released.
    pub(super) fn is_lent_read(&self, value: &Value) -> bool {
        self.maybe_owns(&value.ty)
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
    }

    /// True when `value` is a conditional that selects only lent reads of a
    /// type that may own at an instance, or statement temporaries the
    /// statement's own cleanup releases (a fresh arm already filled on its
    /// branch, or filled on its path by a guarded materialization). Passed to a lend, its snapshot names the selected value and
    /// owns nothing.
    pub(super) fn is_lent_selection(&self, value: &Value) -> bool {
        fn lent_read(checker: &FunctionChecker<'_, '_>, value: &Value) -> bool {
            ((!checker.sema.table.duplicable(&value.ty) || checker.maybe_owns(&value.ty))
                && matches!(
                    value.kind,
                    ValueKind::Place(_)
                        | ValueKind::Member { .. }
                        | ValueKind::Index { .. }
                        | ValueKind::Unary {
                            op: UnaryOp::Deref,
                            ..
                        }
                ))
                || checker.is_lent_read(value)
        }
        fn arms_lent(checker: &FunctionChecker<'_, '_>, value: &Value) -> bool {
            match &value.kind {
                ValueKind::Conditional {
                    then_value,
                    else_value,
                    ..
                } => arms_lent(checker, then_value) && arms_lent(checker, else_value),
                ValueKind::Temp(_) => true,
                // A fresh arm filled on its own path into a temporary that the
                // statement's cleanup releases.
                ValueKind::Materialize {
                    temp: Some(temp),
                    adopting: false,
                    ..
                } => checker.has_pending_release(*temp, &value.ty),
                _ => lent_read(checker, value),
            }
        }
        matches!(value.kind, ValueKind::Conditional { .. })
            && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
            && !value.ty.is_unknown()
            && !value.ty.is_fixed_array()
            && arms_lent(self, value)
    }

    /// Pins the condition of a lent selection read in place: the condition is
    /// a scalar a later operand may change, so it is fixed at its own
    /// position, while the arms stay reads of their places.
    pub(super) fn pin_selection_condition(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition = self.pin_update_value(*condition);
                Value::new(
                    value.ty,
                    ValueKind::Conditional {
                        condition: Box::new(condition),
                        then_value,
                        else_value,
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Takes the order pin of a call argument whose parameter only lends it.
    ///
    /// A conditional of lent reads is selected without moving either arm: the
    /// pin's snapshot names the chosen place's value, which the place keeps
    /// owning. A fresh arm of such a conditional is first filled on its own
    /// branch at this position, where the statement's cleanup releases it, so
    /// only lent reads and released temporaries remain to select from.
    pub(in crate::own) fn pin_lent_argument(&mut self, value: Value) -> Value {
        let eager = self.defer_move_outs == 0 && (!self.in_loop_condition || self.loop_condition_statements);
        let value = if eager
            && matches!(value.kind, ValueKind::Conditional { .. })
            && self.maybe_owns(&value.ty)
            && !value.ty.is_unknown()
            && !value.ty.is_fixed_array()
            && ((self.conditional_borrows_place(&value)
                && self.conditional_needs_arm_fill(&value))
                || self.conditional_has_ownerless_projection_arm(&value))
            && self.materialize_owned_temporaries
        {
            self.hoist_ownerless_conditional_arms(value)
        } else {
            value
        };
        let saved = std::mem::replace(&mut self.pin_lends, true);
        let value = self.pin_update_value(value);
        self.pin_lends = saved;
        value
    }

    /// Binds a guarded conditional lend's ownerless arms when another arm
    /// reads existing storage, so the selection can take the non-owning
    /// snapshot path without moving the caller's place.
    fn wrap_mixed_lent_conditional(&mut self, value: Value) -> Value {
        if self.pin_lends
            && matches!(value.kind, ValueKind::Conditional { .. })
            && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
            && !value.ty.is_unknown()
            && !value.ty.is_fixed_array()
            && ((self.conditional_borrows_place(&value) && self.conditional_needs_arm_fill(&value))
                || self.conditional_has_ownerless_projection_arm(&value))
        {
            self.own_ownerless_conditional_arms(value)
        } else {
            value
        }
    }

    /// Wraps a lent selection in a non-owning snapshot temporary that copies
    /// the chosen arm without moving its source.
    fn lent_snapshot(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.mark_lent_snapshot_temp(temp);
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: true,
            },
        )
    }

    /// Defers a loop-condition operand to a per-iteration fill.
    ///
    /// A loop condition is re-evaluated every time the loop tests, so its pin
    /// cannot be a statement before the loop, where it would run the update
    /// once and leave the condition constant. The value binds through the
    /// deferred materialization instead: its fill, its drop of the previous
    /// value, and its release are emitted with the loop's per-iteration guards,
    /// before every test, and the condition reads the filled temporary. A
    /// constant, an already-filled temporary, and an ownership-carrying value
    /// keep their existing spelling.
    pub(in crate::own) fn materialize_loop_condition_operand(&mut self, value: Value) -> Value {
        let value = self.wrap_mixed_lent_conditional(value);
        // A lent selection of plain place or member reads is read where the
        // condition stands on every test, as a single lent read is: no later
        // operand can redirect such a read, and a per-iteration carrier would
        // move the chosen arm into storage its consumer only lends.
        if self.pin_lends && self.is_lent_selection(&value) && selects_plain_places(&value) {
            return self.pin_selection_condition(value);
        }
        if self.pin_lends && self.is_lent_selection(&value) {
            return self.lent_snapshot(value);
        }
        if !(self.sema.table.duplicable(&value.ty)
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update()))
            || matches!(
                value.kind,
                ValueKind::Int(_)
                    | ValueKind::Float(_)
                    | ValueKind::Char(_)
                    | ValueKind::Str(_)
                    | ValueKind::Bool(_)
                    | ValueKind::Null
                    | ValueKind::Aggregate
                    | ValueKind::Temp(_)
                    | ValueKind::Materialize { .. }
            )
        {
            return value;
        }
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        // A lent read of a value that may own at an instance stays owned by
        // its place, exactly as an eager pin's snapshot does: the per-iteration
        // fill neither releases the previous snapshot nor the last one.
        let lent_read = self.is_lent_read(&value) || (self.pin_lends && self.is_lent_selection(&value));
        if lent_read {
            self.mark_lent_snapshot_temp(temp);
        } else {
            self.mark_destination_temp(temp);
            self.register_pending_release(temp, &ty);
        }
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: lent_read,
            },
        )
    }
}
