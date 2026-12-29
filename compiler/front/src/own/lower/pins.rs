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
            if self.pending_fill_at(&value).is_some()
                && self.sema.table.duplicable(&value.ty)
            {
                return value;
            }
            // So does a new value that fills a kept owner there.
            if self.keeps_owners && self.pending_fill_at(&value).is_some_and(|fill| matches!(fill.target, PendingTarget::Place(_))) {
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
                // An array of a type parameter is copied as an eager pin does.
                return if self.pin_lends { self.snapshot_open_array(value) } else { value };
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
            // So is a chosen array of a type parameter.
            if self.pin_lends && self.is_chosen_array(&value) && self.maybe_owns(&value.ty) {
                let value = self.snapshot_open_array(value);
                return if matches!(value.kind, ValueKind::Temp(_)) { value } else { self.materialize_guard_operand(value) };
            }
            // A choice between arrays of numbers or views reads its condition
            // here, and the chosen array is copied, as one array is.
            let value = if self.is_chosen_array(&value) && !self.may_own(&value.ty) {
                self.distribute_conditional_projection(&value).unwrap_or(value)
            } else {
                value
            };
            if value.ty.is_fixed_array() && !self.may_own(&value.ty) && Self::chooses_storage(&value) {
                let value = self.pin_selection_condition(value);
                let copy = self.materialize_forced(value, false);
                self.mark_guarded_copy(&copy);
                return copy;
            }
            // A pure read keeps its position too: a later operand on the same
            // path may change what it reads (`c && i + i++ == 2`,
            // `c ? f(a, a[0]++) : 0`), so it is copied by a forced deferred
            // fill. A constant and a filled temporary have no position to lose.
            // An array is copied from any place, also from one in a container.
            let reads = if value.ty.is_fixed_array() {
                matches!(value.kind, ValueKind::Place(_) | ValueKind::Member { .. } | ValueKind::Index { .. } | ValueKind::Unary { op: UnaryOp::Deref, .. })
            } else {
                is_pure_value(&value)
            };
            if reads
                && self.sema.table.duplicable(&value.ty)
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
                let array = value.ty.is_fixed_array();
                let copy = self.materialize_forced(value, false);
                if array {
                    self.mark_guarded_copy(&copy);
                }
                return copy;
            }
            // A new value that the statement may store a view of keeps its owner.
            let keeps = self.keeps_owners
                && matches!(value.kind, ValueKind::Call { .. })
                && self.may_own(&value.ty)
                && !is_view_like(&value.ty)
                && !value.ty.is_fixed_array()
                && !value.ty.is_unknown();
            return if keeps { self.materialize_guarded_scope_owner(value) } else { self.materialize_guard_operand(value) };
        }
        if self.in_loop_condition && !self.loop_condition_statements {
            return self.materialize_loop_condition_operand(value);
        }
        // An eagerly evaluated operand that already defers its fill (a
        // side-effecting index or divisor) would otherwise be filled by the
        // consuming statement's guards, after every later operand's pin; it is
        // settled here instead, at its own position.
        if let Some((is_temp, empty_moves)) = self.pending_fill_at(&value).map(|fill| {
            (
                matches!(fill.target, PendingTarget::Temp(_)),
                fill.move_outs.is_empty() && fill.value_move_outs.is_empty(),
            )
        }) {
            if is_temp && empty_moves && self.sema.table.duplicable(&value.ty) {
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
            || pending_marker_id(&value).is_some()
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
            )
        {
            return value;
        }
        // A read of storage whose type may own at an instance (a value of
        // type `T`, or a member, element or pointee of one) stays owned by
        // its place. The snapshot only fixes where the value is read, so it
        // is marked as owning nothing: at an owning instance it is a second
        // name for the caller's value, never a value to release.
        let lent_read = self.is_lent_read(&value) || (self.pin_lends && (self.is_lent_selection(&value) || self.is_open_array_selection(&value)));
        let value = if value.ty.is_fixed_array() {
            self.bind_fixed_array_root(value)
        } else {
            value
        };
        let mut value = value;
        if self.in_loop_condition {
            // The operand is stored in the loop's head, so what its calls make
            // gets its owners now instead of with the whole condition.
            self.materialize_owned_calls(&mut value);
        }
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        // An operand of a loop condition still carries its checks, which run
        // where it is stored.
        let unchecked = self.in_loop_condition && super::checks::value_has_runtime_check(&value);
        let value = if unchecked || Self::value_has_effect_form(&value) {
            self.settle_branch_expression(value, true, true)
        } else {
            value
        };
        self.record_view_backing_aliases(&target, &value);
        self.note_carried_owners(temp, &value, &ty);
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

    /// Settles one operand of a literal at its own position.
    ///
    /// The operands of a literal run in source order, and the literal itself
    /// is stored after all of them. In an eager position an operand with an
    /// effect is therefore stored in a temporary before the next operand is
    /// lowered, whatever its shape, so no effect is left inside the literal.
    /// `pinned` says that a later operand could observe or change this one:
    /// it is then stored even when it only reads. A conditionally evaluated
    /// literal keeps its operands, which the path that evaluates it settles;
    /// `forced` pins them there, as an update or a template in it asks for.
    ///
    /// `last` says that nothing after the operand runs code, so a conditional
    /// of arrays or of owned values may stay: the literal's store writes its arms in place,
    /// except an arm that takes a part of a new value, whose rest needs an
    /// owner.
    pub(super) fn settle_literal_operand(&mut self, value: Value, target_ty: &Ty, pinned: bool, forced: bool, last: bool) -> Value {
        // A row or an array field of a chosen variable is chosen itself: the
        // store reads it in the arm that ran, and moves it out if it owns.
        let value = if matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) && self.is_chosen_array(&value) {
            self.distribute_conditional_projection(&value).unwrap_or(value)
        } else {
            value
        };
        let eager = self.defer_move_outs == 0 && (!self.in_loop_condition || self.loop_condition_statements);
        // A part read through a pointer moves here when a later operand may
        // change it, or when it is an element, whose check copies it out: the
        // pointee is emptied where the value is read.
        if deref_rooted(&value)
            && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty))
            && !is_view_like(target_ty)
            && !value.ty.is_fixed_array()
            && (pinned || Self::selects_an_element(&value))
        {
            return self.settle_taken_argument(value);
        }
        if !eager {
            let copied = self.sema.table.duplicable(&value.ty) && !self.maybe_owns(&value.ty);
            // An operand after this one runs code: what a literal in the literal
            // reads is read here. One that is copied whole waits in one piece.
            if pinned
                && (!copied || value.ty.is_fixed_array())
                && matches!(value.kind, ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. })
                && !is_view_like(target_ty)
            {
                return self.settle_nested_literal(value, target_ty);
            }
            let chosen = matches!(value.kind, ValueKind::Conditional { .. });
            return if pinned && !copied && chosen && !is_view_like(target_ty) && pending_marker_id(&value).is_none() {
                self.adopt_chosen_arm(value)
            } else if forced || (pinned && copied && !value.ty.is_fixed_array()) {
                self.pin_literal_operand(value, target_ty)
            } else {
                value
            };
        }
        let carries = self.carries_effect(&value);
        // A view of a new value that an arm makes outlives the statement with
        // the literal, so the arm's owner has the scope of its frame. The first
        // pass over a loop makes the same owners, because its loans name them.
        let keeps_view = is_view_like(target_ty) && is_view_like(&value.ty) || self.may_carry_view(target_ty) && !self.may_own(&value.ty);
        if carries
            && keeps_view
            && pending_marker_id(&value).is_none()
            && self.an_arm_needs_a_view_owner(&value)
        {
            return self.hoist_view_conditional_arms(value);
        }
        let effect = !self.speculative_lowering && carries;
        if !(pinned || effect) || value.ty.is_unknown() {
            return value;
        }
        let in_place = last && !pinned && !self.conditional_has_ownerless_projection_arm(&value);
        // The operands of a nested literal settled their effects while it was
        // lowered; only its reads can still be waiting.
        if matches!(value.kind, ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. }) {
            return if pinned { self.settle_nested_literal(value, target_ty) } else { value };
        }
        if value.ty.is_fixed_array() {
            let copied = self.sema.table.duplicable(&value.ty) && !self.maybe_owns(&value.ty);
            // A plain read of an array keeps its element-wise store, unless a
            // later operand could change the elements before they are copied.
            if pinned && copied && Self::names_storage(&value) {
                let ty = self.materialized_ty(&value);
                return self.materialize_value_type(value, ty);
            }
            return match value.kind {
                ValueKind::Temp(_) if effect => self.settle_deferred_value(value),
                // The literal takes the elements over, so nothing releases them
                // here.
                ValueKind::Call { .. } if self.owns_drop(&value.ty) => self.materialize_adopted_operand(value),
                ValueKind::Call { .. } => self.materialize_check_result(value),
                ValueKind::Conditional { .. } if in_place => value,
                ValueKind::Conditional { .. } if copied => self.materialize_check_result(value),
                ValueKind::Conditional { .. } if !is_view_like(target_ty) => self.adopt_chosen_arm(value),
                ValueKind::Conditional { .. } if pinned => self.pin_operand_location(value),
                // An array that is a part of a new value: the value runs and is
                // stored here.
                ValueKind::Member { .. } | ValueKind::Index { .. } if effect => {
                    let value = self.bind_fixed_array_root(value);
                    if pinned { self.pin_operand_location(value) } else { value }
                }
                _ => value,
            };
        }
        if pending_marker_id(&value).is_some() {
            return self.settle_deferred_value(value);
        }
        let owning = self.owns_drop(&value.ty) || self.maybe_owns(&value.ty);
        if owning && is_view_like(target_ty) && !matches!(value.kind, ValueKind::Call { .. }) {
            // The view reads its backing, which a scope owner keeps. What
            // chooses or names the backing is read here.
            let value = if effect { self.bind_view_projection_root(value) } else { value };
            let value = if self.carries_effect(&value) && self.chooses_a_place(&value) {
                self.settle_chosen_read(value)
            } else {
                value
            };
            return if pinned { self.pin_operand_location(value) } else { value };
        }
        if owning && matches!(value.kind, ValueKind::Conditional { .. }) {
            return if in_place { value } else { self.adopt_chosen_arm(value) };
        }
        if owning && matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) && self.roots_in_conditional(&value) {
            return self.adopt_chosen_part(value);
        }
        if pinned {
            return self.pin_literal_operand(value, target_ty);
        }
        if is_view_like(target_ty) || is_view_like(&value.ty) {
            return value;
        }
        match value.kind {
            ValueKind::Call { .. } if owning => self.materialize_adopted_operand(value),
            ValueKind::Call { .. } => self.materialize_value(value),
            _ => value,
        }
    }

    /// True when `value` reads a copied handle whose storage another place owns.
    pub(super) fn reads_a_lent_snapshot(&self, value: &Value) -> bool {
        matches!(value.kind, ValueKind::Temp(temp) if self.is_lent_snapshot_temp(temp))
            || crate::ir::concrete::value_children(value).into_iter().any(|child| self.reads_a_lent_snapshot(child))
    }

    /// True when evaluating `value` runs code or changes storage, also inside
    /// a fill that is not settled yet.
    fn carries_effect(&self, value: &Value) -> bool {
        if let Some(fill) = self.pending_fill_at(value) {
            return !fill.settled && self.carries_effect(&fill.value);
        }
        match &value.kind {
            ValueKind::Call { callee, .. } if callee != "$cl_template__" && !callee.starts_with("$cl_closure__") => true,
            ValueKind::Unary { op, .. } if op.is_update() => true,
            _ => crate::ir::concrete::value_children(value).into_iter().any(|child| self.carries_effect(child)),
        }
    }

    /// Settles the operands of a literal inside a literal, because an operand
    /// after it could change what they read.
    fn settle_nested_literal(&mut self, value: Value, target_ty: &Ty) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::ArrayLit { elements, fill } => {
                let element_ty = target_ty.iterated_element();
                let elements =
                    elements.into_iter().map(|element| self.settle_literal_operand(element, &element_ty, true, false, false)).collect();
                let fill = fill.map(|fill| Box::new(self.settle_literal_operand(*fill, &element_ty, true, false, false)));
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let fields = fields
                    .into_iter()
                    .map(|(field, value)| {
                        let position = declared
                            .iter()
                            .find(|(name, _)| *name == field)
                            .map_or_else(|| value.ty.clone(), |(_, ty)| ty.clone());
                        (field, self.settle_literal_operand(value, &position, true, false, false))
                    })
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            kind => Value::new(ty, kind),
        }
    }

    /// Moves a part of a chosen value into one temporary the literal adopts,
    /// so the rest of the value stays with its owner.
    fn adopt_chosen_part(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit_assigned_into_target(&target, value);
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// Stores the arm an owned conditional chooses in one temporary the
    /// literal adopts, so the condition and the arm run here and an arm that
    /// names storage moves out of it on its own path.
    pub(super) fn adopt_chosen_arm(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.note_carried_owners(temp, &value, &ty);
        let fill = self.defer_temp_fill(ty.clone(), temp, value, Vec::new(), Vec::new(), true);
        if self.defer_move_outs > 0 {
            return fill;
        }
        self.settle_deferred_value(fill)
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
                ValueKind::Call { .. }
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
        } else if (matches!(value.kind, ValueKind::Call { .. })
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
                ValueKind::Temp(_) if pending_marker_id(value).is_some() => {
                    checker.pending_fill_at(value).is_some_and(|fill| {
                        !fill.adopting
                            && matches!(
                                fill.target,
                                PendingTarget::Temp(temp)
                                    if checker.has_pending_release(temp, &value.ty)
                            )
                    })
                }
                ValueKind::Temp(_) => true,
                _ => lent_read(checker, value),
            }
        }
        matches!(value.kind, ValueKind::Conditional { .. })
            && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
            && !value.ty.is_unknown()
            && !value.ty.is_fixed_array()
            && arms_lent(self, value)
    }

    /// True for a choice between arrays of a type parameter that all stay where
    /// they are.
    fn is_open_array_selection(&self, value: &Value) -> bool {
        value.ty.is_fixed_array() && self.maybe_owns(&value.ty) && !self.owns_drop(&value.ty) && Self::chooses_only_storage(value)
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
        let value = if self.makes_kept_owner(&value) { self.keep_chosen_owners(value) } else { value };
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

    /// Copies an array of a type parameter, or a choice of arrays, that a call on
    /// one path of an expression gets. Where the elements own something the call
    /// gets the array itself: the copy only stands for its place. Any other value
    /// stays as it is.
    pub(in crate::own) fn snapshot_open_array(&mut self, value: Value) -> Value {
        if !value.ty.is_fixed_array() || !self.maybe_owns(&value.ty) || self.owns_drop(&value.ty) {
            return value;
        }
        let value = if self.is_chosen_array(&value) {
            let value = self.distribute_conditional_projection(&value).unwrap_or(value);
            if !self.is_open_array_selection(&value) {
                return value;
            }
            self.pin_selection_condition(value)
        } else if Self::names_storage(&value) {
            value
        } else {
            return value;
        };
        let copy = self.lent_snapshot(value);
        self.mark_guarded_copy(&copy);
        copy
    }

    /// Wraps a lent selection in a non-owning snapshot temporary that copies
    /// the chosen arm without moving its source.
    fn lent_snapshot(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.mark_lent_snapshot_temp(temp);
        self.defer_temp_fill(ty, temp, value, Vec::new(), Vec::new(), true)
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
            || pending_marker_id(&value).is_some()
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
            )
        {
            return value;
        }
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        // A lent read of a value that may own at an instance stays owned by
        // its place, exactly as an eager pin's snapshot does: the per-iteration
        // fill neither releases the previous snapshot nor the last one.
        let lent_read = self.is_lent_read(&value) || (self.pin_lends && (self.is_lent_selection(&value) || self.is_open_array_selection(&value)));
        if lent_read {
            self.mark_lent_snapshot_temp(temp);
        } else {
            self.mark_destination_temp(temp);
            self.register_pending_release(temp, &ty);
        }
        self.defer_temp_fill(ty, temp, value, Vec::new(), Vec::new(), lent_read)
    }
}
