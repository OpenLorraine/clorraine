//! Conditional borrows, ownerless arms and view-position ownership.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// True when any reachable arm of a conditional roots in a place.
    ///
    /// The owned-conditional store adopts the chosen arm, so a conditional
    /// whose arm tree contains a place-rooted leaf must stay an inline read.
    /// Every non-conditional leaf is judged by the same predicate that tells a
    /// place projection from a fresh value, so a nested conditional is covered
    /// at any depth.
    pub(in crate::own) fn conditional_borrows_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.conditional_borrows_place(then_value)
                    || self.conditional_borrows_place(else_value)
            }
            _ => self.projects_from_place(value),
        }
    }

    /// True when a value is a projection of a conditional with a place arm.
    ///
    /// The conditional stays an inline read (its place arm must not be
    /// adopted), so adopting the projected member would copy storage the
    /// place arm still owns and release it twice; the value passes through
    /// instead, and the fresh arm's storage stays with the enclosing
    /// statement. A bare conditional is not a projection: the conditional
    /// paths handle it (the per-arm fill, the owned-conditional store, or the
    /// array-decay spelling).
    pub(super) fn projects_from_conditional_borrow(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.conditional_borrows_place_root(base)
            }
            _ => false,
        }
    }

    /// True when a chain roots at a conditional with a place arm.
    pub(super) fn conditional_borrows_place_root(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.conditional_borrows_place_root(base)
            }
            ValueKind::Conditional { .. } => self.conditional_borrows_place(value),
            _ => false,
        }
    }

    /// True when a value is a chain rooted at a conditional whose arms need a
    /// fill.
    ///
    /// A member or element chain descends to its root; a root that is not a
    /// conditional names no arms to bind. A projection chain fires whenever
    /// its root's arms need a fill — the mixed conditional with a
    /// place-borrowing arm and the all-ownerless conditional alike, so an
    /// intrinsic argument never materializes the projection alone. A bare
    /// conditional fires only when an arm borrows a place: an ownerless bare
    /// conditional is handled by the whole-value binder, which owns its
    /// chosen arm itself.
    pub(super) fn conditional_root_needs_arm_fill(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.chain_conditional_needs_arm_fill(base)
            }
            ValueKind::Conditional { .. } => {
                self.conditional_borrows_place(value) && self.conditional_needs_arm_fill(value)
            }
            _ => false,
        }
    }

    /// True when the base under a projection is a conditional whose arms need
    /// a fill.
    pub(super) fn chain_conditional_needs_arm_fill(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.chain_conditional_needs_arm_fill(base)
            }
            ValueKind::Conditional { .. } => self.conditional_needs_arm_fill(value),
            _ => false,
        }
    }

    /// Binds the ownerless arms of a conditional lend argument.
    ///
    /// A place-rooted arm stays a borrow; every other arm — a fresh call
    /// result, a struct literal, or a nested conditional of either — binds
    /// through the deferred fill, so its storage is released by the
    /// statement's registered release only on the path that evaluates it. A
    /// conditional whose arms all stand on existing storage is returned
    /// unchanged: every leaf already lends the caller's storage.
    pub(super) fn own_ownerless_conditional_arms(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let then_value = self.own_ownerless_arm(*then_value);
                let else_value = self.own_ownerless_arm(*else_value);
                Value::new(
                    value.ty,
                    ValueKind::Conditional {
                        condition,
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Binds one arm of a conditional lend argument when it owns storage.
    ///
    /// A place-rooted arm, or a conditional of place-rooted arms, stays
    /// inline, also when what it reads is a fill that has not run: the arm has
    /// no block of its own here, so running the fill now would run it when the
    /// other arm is chosen. A temporary that already carries a registered
    /// release keeps that single owner. A projection arm binds its own root, so
    /// a selected member read does not release alone while the root's other
    /// fields keep their storage. Every other arm binds through the deferred
    /// fill.
    pub(super) fn own_ownerless_arm(&mut self, value: Value) -> Value {
        if self.projects_from_place(&value) {
            return value;
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.own_ownerless_arm(*base);
                return Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                );
            }
            ValueKind::Index { base, index } => {
                let base = self.own_ownerless_arm(*base);
                return Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                );
            }
            ValueKind::Conditional { .. } => {
                return self.own_ownerless_conditional_arms(value);
            }
            ValueKind::Temp(id) => {
                if !self.has_pending_release(id, &value.ty) {
                    self.register_pending_release(id, &value.ty);
                }
                return value;
            }
            // A literal's owning field sources were left in place while the
            // conditionally evaluated arm was lowered, so binding the literal
            // fills it only after moving those sources on the evaluated path:
            // the literal holds the only reference and its release empties
            // them exactly once.
            ValueKind::StructLit { .. } => {
                let value = self.consume_literal_sources(value);
                return self.materialize_guard_operand(value);
            }
            _ => {}
        }
        self.materialize_guard_operand(value)
    }

    /// Settles one hoisted conditional arm's effects in its own branch block,
    /// so the returned conditional carries pure temporary reads and is not
    /// split into a second branch structure by its consumer.
    fn settle_hoisted_branch_arm(&mut self, value: Value) -> Value {
        let value = self.settle_branch_expression(value, true, true);
        self.settle_effect_to_temp(value)
    }

    /// Evaluates a view conditional's ownerless arm roots on their own paths.
    ///
    /// A view binding of a conditional projection (`(c ? b : mk()).v`) must
    /// keep a place arm a borrow while every ownerless arm's root is owned for
    /// the view's scope: each root binds inside a branch only its own path
    /// reaches, the scope's cleanup releases it after the binding's last use,
    /// and the binding's view reads through the selected root. The condition
    /// is evaluated once, and a nested conditional recurses into its own
    /// branch.
    pub(in crate::own) fn hoist_view_conditional_arms(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let cond_ty = condition.ty.clone();
                let cond_id = self.new_temp(cond_ty.clone());
                let cond_place = Place {
                    base: ir::PlaceBase::Temp(cond_id),
                    projections: Vec::new(),
                    ty: cond_ty.clone(),
                };
                self.emit_value_into_target(cond_place.clone(), *condition, false);
                let cond_value =
                    || Value::new(cond_ty.clone(), ValueKind::Place(cond_place.clone()));
                let then_block = self.new_block();
                let else_block = self.new_block();
                let join = self.new_block();
                self.terminate(Terminator::Branch {
                    condition: cond_value(),
                    on_true: then_block,
                    on_false: else_block,
                    shape: BranchShape::If { join },
                });
                self.switch_to(then_block);
                let then_value = self.own_view_arm(*then_value);
                let then_value = self.settle_hoisted_branch_arm(then_value);
                self.terminate(Terminator::Goto(join));
                self.switch_to(else_block);
                let else_value = self.own_view_arm(*else_value);
                let else_value = self.settle_hoisted_branch_arm(else_value);
                self.terminate(Terminator::Goto(join));
                self.switch_to(join);
                Value::new(
                    value.ty,
                    ValueKind::Conditional {
                        condition: Box::new(cond_value()),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Binds one view conditional arm's owning root in its own branch.
    ///
    /// Mirrors [`Self::bind_view_projection_root`] for one arm: a place-rooted
    /// arm stays a borrow, a nested conditional recurses, a fresh call or
    /// literal root binds to a scope owner the view's scope releases, and a
    /// view-returning call binds the backing its single lend source reads
    /// exactly as a direct derivation does. A projection the deferred fill
    /// already bound to a statement temporary is unbound here: the destination
    /// keeps the view past the statement, so the root binds to a scope owner
    /// instead and the statement temporary's release stays a no-op.
    pub(super) fn own_view_arm(&mut self, value: Value) -> Value {
        if let Some(fill) = self.pending_fill_at(&value) {
            // A generated owner is no statement temporary: the loans of the
            // view name it, so the arm fills that one.
            if matches!(fill.target, PendingTarget::Place(_)) {
                return self.settle_deferred_value(value);
            }
            let (inner, places, values) = (fill.value.clone(), fill.move_outs.clone(), fill.value_move_outs.clone());
            let owned = self.own_view_arm(inner);
            if places.is_empty() && values.is_empty() {
                return owned;
            }
            // What the value took is empty once the value is stored.
            let owned = self.settle_hoisted_branch_arm(owned);
            for place in places {
                self.emit(Statement::MoveOut { place });
            }
            for value in values {
                let value = self.settle_deferred_value(value);
                self.emit(Statement::MoveOutValue { value });
            }
            return owned;
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.own_view_arm(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.own_view_arm(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            // A view-returning call reborrows its single lend source, so the
            // destination keeps a view of that source's storage: the source
            // binds for the destination's frame exactly as a direct derivation
            // does. A call that owns its result binds as a whole instead.
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } if receiver.is_none() && is_view(&value.ty) => {
                let index = self.lowered_lend_source(&callee);
                let mut args = args;
                if let Some(index) = index {
                    if let Some(arg) = args.get_mut(index) {
                        let pending =
                            std::mem::replace(arg, Value::new(Ty::unknown(), ValueKind::Aggregate));
                        *arg = self.own_view_arm(pending);
                    }
                }
                Value::new(
                    value.ty,
                    ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    },
                )
            }
            ValueKind::Call { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) {
                    self.materialize_scoped_owner(value)
                } else {
                    value
                }
            }

            // A literal arm carries its view positions as fields or elements: a
            // position that reads a fresh result binds that root for the
            // destination's frame, exactly as a direct view projection does,
            // while every other position keeps its spelling. An owning literal
            // binds its view positions first: the whole-literal owner and the
            // store's move-out copy the views, so every backing root must live
            // in the same scope the owner does.
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                let value = if !is_view(&value.ty)
                    && self.aggregate_has_ownerless_view_positions(&value)
                {
                    self.own_aggregate_view_positions(value)
                } else {
                    value
                };
                if owning && !is_view(&value.ty) {
                    self.materialize_scoped_owner(value)
                } else {
                    value
                }
            }
            ValueKind::Conditional { .. } => self.hoist_view_conditional_arms(value),
            _ => value,
        }
    }

    /// True when an aggregate carries a view position over fresh storage.
    ///
    /// A literal's view-carrying field or element may read a member of a fresh
    /// call result (`Holder { names: [mk().v] }`): the position's root owns
    /// storage the destination's frame must release, so the aggregate needs the
    /// same root binding a direct view projection does.
    pub(in crate::own) fn aggregate_has_ownerless_view_positions(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&value.ty, name);
                fields.iter().any(|(field_name, field)| {
                    let position = declared
                        .iter()
                        .find(|(declared, _)| declared == field_name)
                        .map(|(_, ty)| ty.clone())
                        .unwrap_or_else(|| field.ty.clone());
                    self.may_carry_view(&position) && self.view_position_ownerless(field)
                })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let view_like = self.may_carry_view(&value.ty.iterated_element());
                view_like
                    && (elements
                        .iter()
                        .any(|element| self.view_position_ownerless(element))
                        || fill
                            .as_deref()
                            .is_some_and(|fill| self.view_position_ownerless(fill)))
            }
            _ => false,
        }
    }

    /// True when a conditional's arms carry a view position over fresh storage.
    ///
    /// A carrier destination's conditional of literals (`g ? Holder { names:
    /// [mk().v] } : ...`) carries views of fresh results on the arm that runs:
    /// each taken arm's root binds for the destination's frame exactly as a
    /// direct view projection does.
    pub(in crate::own) fn conditional_has_ownerless_view_positions(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.aggregate_has_ownerless_view_positions(then_value)
                    || self.aggregate_has_ownerless_view_positions(else_value)
            }
            _ => false,
        }
    }

    /// True for a conditional with an arm that views a value the arm makes.
    pub(super) fn an_arm_needs_a_view_owner(&self, value: &Value) -> bool {
        let ValueKind::Conditional { then_value, else_value, .. } = &value.kind else {
            return false;
        };
        [then_value, else_value].into_iter().any(|arm| {
            self.view_position_ownerless(arm) || self.aggregate_has_ownerless_view_positions(arm) || self.an_arm_needs_a_view_owner(arm)
        })
    }

    /// True when a view position's chain roots at ownerless storage.
    ///
    /// A projection the deferred fill bound to a statement temporary reads the
    /// storage its inner value names: the temporary's release runs at the
    /// statement's end, so it does not own the backing for a view the
    /// destination keeps. The walk looks through such a binding, while a chain
    /// that roots at a place or a scope owner already names storage the frame
    /// holds.
    pub(super) fn view_position_ownerless(&self, value: &Value) -> bool {
        if let Some(fill) = self.pending_fill_at(value) {
            return self.view_position_ownerless(&fill.value);
        }
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                let mut root = base;
                while let ValueKind::Member { base, .. } | ValueKind::Index { base, .. } = &root.kind {
                    root = base;
                }
                if pending_marker_id(root).is_some() {
                    return self.view_position_ownerless(base);
                }
                if self.projects_from_place(value) {
                    return false;
                }
                self.view_position_ownerless(base)
            }
            // An aggregate position carries the storage its own view positions
            // read, so the walk descends to them.
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                self.aggregate_has_ownerless_view_positions(value)
            }
            // A conditional selects one arm at run time, so either arm's storage
            // may be the one the view reads; the walk judges both.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.view_position_ownerless(then_value) || self.view_position_ownerless(else_value)
            }
            // A view-returning call reborrows its single lend source, so the
            // view reads whatever that source reads; every other call roots at
            // its own result.
            ValueKind::Call { callee, args, .. } if is_view(&value.ty) => self
                .lowered_lend_source(callee)
                .and_then(|index| args.get(index))
                .is_some_and(|source| self.view_position_ownerless(source)),
            ValueKind::Call { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                owning && !is_view(&value.ty) && !value.ty.is_unknown()
            }
            _ => false,
        }
    }

    /// Binds an aggregate arm's view positions for the destination's frame.
    ///
    /// Mirrors [`Self::own_view_arm`] over an aggregate: each view-carrying
    /// position's ownerless root binds to a scope owner the destination's frame
    /// releases, so a literal arm that carries a view of a fresh result keeps
    /// its backing for the destination's lifetime while the root's remaining
    /// fields release at the scope's end.
    pub(super) fn own_aggregate_view_positions(&mut self, value: Value) -> Value {
        let Value { ty, kind, .. } = value;
        match kind {
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let (names, positions): (Vec<String>, Vec<(Value, Ty)>) = fields
                    .into_iter()
                    .map(|(field_name, field_value)| {
                        let position = declared
                            .iter()
                            .find(|(declared, _)| declared == &field_name)
                            .map(|(_, ty)| ty.clone())
                            .unwrap_or_else(|| field_value.ty.clone());
                        (field_name, (field_value, position))
                    })
                    .unzip();
                let fields = names.into_iter().zip(self.own_positions(positions)).collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let element_ty = ty.iterated_element();
                let count = elements.len();
                let positions = elements.into_iter().chain(fill.map(|fill| *fill)).map(|value| (value, element_ty.clone())).collect();
                let mut elements = self.own_positions(positions);
                let fill = elements.drain(count..).next().map(Box::new);
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            other => self.own_view_arm(Value::new(ty, other)),
        }
    }

    /// Binds the view positions among the operands of a literal, in the order
    /// the operands run: what stands before a value that gets its owner here is
    /// done, or keeps what it read, by then.
    fn own_positions(&mut self, positions: Vec<(Value, Ty)>) -> Vec<Value> {
        let binds: Vec<bool> = positions
            .iter()
            .map(|(value, ty)| {
                let runs = matches!(value.kind, ValueKind::Conditional { .. }) && Self::value_has_effect_form(value);
                self.may_carry_view(ty) && (runs || self.view_position_ownerless(value))
            })
            .collect();
        let last = binds.iter().rposition(|binds| *binds);
        let mut done: Vec<(Value, bool)> = Vec::with_capacity(positions.len());
        for (at, (value, ty)) in positions.into_iter().enumerate() {
            let viewed = is_view_like(&ty);
            if binds[at] {
                for (prior, viewed) in done.iter_mut() {
                    *prior = self.freeze_literal_operand(prior.clone(), *viewed, true);
                }
            }
            let value = if self.may_carry_view(&ty) { self.own_view_position(value) } else { value };
            let waits = last.is_some_and(|last| at < last);
            let runs = Self::value_has_effect_form(&value) || super::checks::value_has_runtime_check(&value);
            let value = if waits && runs { self.settle_branch_literal_operand(value, true, !viewed) } else { value };
            done.push((value, viewed));
        }
        done.into_iter().map(|(value, _)| value).collect()
    }

    /// Binds one view position of an aggregate arm.
    pub(super) fn own_view_position(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional { .. } => self.hoist_view_conditional_arms(value),
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                self.own_aggregate_view_positions(value)
            }
            other => self.own_view_arm(Value::new(value.ty, other)),
        }
    }
}
