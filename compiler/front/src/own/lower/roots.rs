//! Binding ownerless, view and guarded projection roots and intrinsic arguments.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Binds a consumed projection's ownerless call root to an owned temporary.
    ///
    /// A field or element read of a fresh call result names no storage that
    /// outlives the statement, so consuming it (a return, an owned binding, or a
    /// `take` argument) would copy the selected part while the result's other
    /// fields are never released. The root call is bound to an owned local and
    /// the projection is re-rooted at that local, so the ordinary move and
    /// return emission empties the selected field and the local's scope release
    /// drops only the remaining fields. A chain that already roots in storage,
    /// or a root that owns nothing, is returned unchanged.
    pub(in crate::own) fn bind_ownerless_projection_root(&mut self, value: Value) -> Value {
        match value.kind {
            // A fixed array's `.len` is its structural extent: the member
            // reads no storage, so the chain needs no owner and its root does
            // not evaluate.
            ValueKind::Member { ref base, ref name }
                if name == "len" && base.ty.is_fixed_array() =>
            {
                value
            }
            ValueKind::Member { base, name } => {
                let base = self.bind_ownerless_projection_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_ownerless_projection_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            // The root of the chain: a fresh call result owns its storage only
            // until the statement ends, so it is bound to a scope local. A
            // result that owns nothing to release is left inline.
            ValueKind::Call { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    if self.defer_move_outs == 0
                        && !self.keeps_owners
                        && (!self.in_loop_condition || self.loop_condition_statements)
                    {
                        self.materialize_statement_owner(value)
                    } else {
                        self.materialize_owned_argument(value, false)
                    }
                } else {
                    value
                }
            }
            // A struct literal with owning fields is a storage root of its
            // own: its C compound literal has block lifetime and no cleanup,
            // so a projection of it must read through a bound local the
            // binding's scope releases.
            ValueKind::StructLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    if self.defer_move_outs == 0
                        && !self.keeps_owners
                        && (!self.in_loop_condition || self.loop_condition_statements)
                    {
                        self.materialize_statement_owner(value)
                    } else {
                        self.materialize_owned_argument(value, false)
                    }
                } else {
                    value
                }
            }
            // A conditional whose arms own their values is bound as one value:
            // the owned-conditional store adopts the chosen arm, so every
            // arm's result is released exactly once. A conditional with a
            // place-rooted arm keeps its inline read, because adopting it would
            // empty storage the caller still owns. Binding each arm's root
            // instead would release the selected member a consuming store
            // copies, so the per-arm ownership stays with the view binder,
            // whose binding only reads.
            ValueKind::Conditional { .. } => {
                if self.conditional_borrows_place(&value) {
                    value
                } else {
                    let owning =
                        !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                    if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                        self.materialize_owned_argument(value, false)
                    } else {
                        value
                    }
                }
            }
            _ => value,
        }
    }

    /// Re-roots an ownerless projection chain at a local in the view's scope.
    ///
    /// Mirrors [`Self::bind_ownerless_projection_root`] for a view binding: the
    /// same roots bind — a fresh call result, a struct literal with owning
    /// fields, or a conditional of either — but the owner stays in the scope
    /// that declares the view. A view must not outlive the storage it reads,
    /// so the scope cleanup releases the backing after the binding's last use
    /// and the liveness pass rejects a view that escapes the scope. A chain
    /// that already roots in storage, or a root that owns nothing, is returned
    /// unchanged.
    pub(in crate::own) fn bind_view_projection_root(&mut self, value: Value) -> Value {
        self.bind_view_projection_root_mode(value, false)
    }

    /// Binds a view projection root for a loop condition.
    ///
    /// A loop condition re-evaluates its operands every iteration, so the root
    /// owner must be a per-evaluation materialization with a pending release,
    /// not a block-local owner that lives until the enclosing block ends.
    pub(in crate::own) fn bind_loop_condition_projection_root(&mut self, value: Value) -> Value {
        self.bind_view_projection_root_mode(value, true)
    }

    pub(super) fn bind_view_projection_root_mode(&mut self, value: Value, loop_condition: bool) -> Value {
        match value.kind {
            // A fixed array's `.len` is its structural extent: the member
            // reads no storage, so the chain needs no owner.
            ValueKind::Member { ref base, ref name }
                if name == "len" && base.ty.is_fixed_array() =>
            {
                value
            }
            ValueKind::Member { base, name } => {
                let base = self.bind_view_projection_root_mode(*base, loop_condition);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_view_projection_root_mode(*base, loop_condition);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            ValueKind::Call { .. } | ValueKind::StructLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) {
                    if loop_condition {
                        self.materialize_loop_condition_operand(value)
                    } else {
                        self.materialize_scoped_owner(value)
                    }
                } else {
                    value
                }
            }
            // A conditional whose arms own their values is bound as one scoped
            // owner: the owned-conditional store adopts the chosen arm once. An
            // arm that projects out of an ownerless root, a place-rooted arm,
            // and a view-typed result all keep the conditional inline and own
            // each ownerless arm's root in its own branch instead: the
            // projected root's other fields release, the place stays a borrow,
            // and the backing lives in the view binding's scope.
            ValueKind::Conditional { .. } => {
                let whole_owned = (!self.sema.table.duplicable(&value.ty)
                    || self.maybe_owns(&value.ty))
                    && !is_view(&value.ty)
                    && !value.ty.is_unknown();
                let arm_fill = (self.conditional_needs_arm_fill(&value)
                    || self.view_position_ownerless(&value))
                    && self.materialize_owned_temporaries;
                if self.conditional_has_ownerless_projection_arm(&value) {
                    if arm_fill && self.defer_move_outs > 0 {
                        // An operand that may be skipped has no statement of
                        // its own here: each arm waits for its own path.
                        self.own_ownerless_conditional_arms(value)
                    } else if arm_fill {
                        self.hoist_view_conditional_arms(value)
                    } else {
                        value
                    }
                } else if whole_owned && !self.conditional_borrows_place(&value) {
                    // A conditional that can select the null literal keeps that
                    // nullness in the owner's type: the destination's widening
                    // then guards its view construction instead of building a
                    // view over the null handle.
                    let mut value = value;
                    if value.selects_null() {
                        value.ty.nullable = true;
                    }
                    if loop_condition {
                        self.materialize_loop_condition_operand(value)
                    } else {
                        self.materialize_scoped_owner(value)
                    }
                } else if arm_fill {
                    self.hoist_view_conditional_arms(value)
                } else {
                    value
                }
            }
            // A view-element array is a list of views, so each element's
            // storage binds exactly as a single view's would: a place element
            // keeps its loan, a temporary element's backing adopts a scoped
            // owner, and a static element needs none.
            ValueKind::ArrayLit { elements, fill } => {
                let elements = elements
                    .into_iter()
                    .map(|element| self.bind_view_projection_root_mode(element, loop_condition))
                    .collect();
                let fill = fill
                    .map(|fill| Box::new(self.bind_view_projection_root_mode(*fill, loop_condition)));
                Value::new(value.ty, ValueKind::ArrayLit { elements, fill })
            }
            _ => value,
        }
    }

    /// Adopts the view backings of a view-element array value in this frame.
    ///
    /// The elements are views of their sources, so a temporary element's
    /// backing must live at least as long as the value that stores the views:
    /// each element binds exactly as a view binding's storage does. The owner
    /// is placed in the function body scope, so it also outlives a destination
    /// binding declared outside the statement's own block. Callers of this
    /// helper must not be conditionally evaluated: an eager binding would run
    /// the backing's call before its guard.
    pub(in crate::own) fn adopt_view_backings(&mut self, value: Value) -> Value {
        let value = self.bind_view_projection_root(value);
        for id in self.lowered_owner_bindings(&value) {
            self.move_binding_to_body_scope(id);
        }
        value
    }

    /// Binds the view-like positions of an aggregate for a guarded operand.
    ///
    /// Mirrors [`Self::adopt_view_backings`] for a conditionally evaluated
    /// operand: each view-like position's ownerless root binds through the
    /// deferred materialization, so its fill runs only where the guard reaches
    /// it and the statement's release frees it on that path. A position that
    /// already names storage keeps its spelling, and an owning position stays
    /// untouched because its value travels with the aggregate.
    pub(super) fn adopt_guarded_view_backings(&mut self, value: Value) -> Value {
        // Every caller establishes that the position can carry a view, so the
        // value's own recorded type is not consulted here: a position typed
        // `str` may hold an owner converted to a view, whose value type is the
        // owner.
        let Value { ty, kind, .. } = value;
        match kind {
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let fields = fields
                    .into_iter()
                    .map(|(field_name, field_value)| {
                        let position = declared
                            .iter()
                            .find(|(declared, _)| declared == &field_name)
                            .map(|(_, ty)| ty.clone())
                            .unwrap_or_else(|| field_value.ty.clone());
                        let field_value = if self.may_carry_view(&position) {
                            self.adopt_guarded_view_backings(field_value)
                        } else {
                            field_value
                        };
                        (field_name, field_value)
                    })
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let view_like = self.may_carry_view(&ty.iterated_element());
                let elements = elements
                    .into_iter()
                    .map(|element| {
                        if view_like {
                            self.adopt_guarded_view_backings(element)
                        } else {
                            element
                        }
                    })
                    .collect();
                let fill = fill.map(|fill| {
                    Box::new(if view_like {
                        self.adopt_guarded_view_backings(*fill)
                    } else {
                        *fill
                    })
                });
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            other => self.bind_guarded_projection_root(Value::new(ty, other)),
        }
    }

    /// Binds the backing of a view-returning call's reborrowed argument.
    ///
    /// The result of a view-returning call reads the storage its single lend
    /// source derives from, so a returned view through the call must own the
    /// source's backing exactly as a direct derivation does. Binding the
    /// source lets the return's escape rule report a backing that dies with
    /// the frame rather than leaving the caller's view pointed at it. A call
    /// with no single lend source, or with a receiver, keeps its spelling.
    pub(in crate::own) fn bind_view_call_argument(&mut self, value: Value) -> Value {
        let Value { ty, kind, .. } = value;
        let ValueKind::Call {
            callee,
            type_args,
            args,
            receiver,
        } = kind
        else {
            return Value::new(ty, kind);
        };
        if receiver.is_none() {
            if let Some(index) = self.lowered_lend_source(&callee) {
                let mut args = args;
                if let Some(arg) = args.get_mut(index) {
                    let pending =
                        std::mem::replace(arg, Value::new(Ty::unknown(), ValueKind::Aggregate));
                    *arg = self.bind_view_projection_root(pending);
                }
                return Value::new(
                    ty,
                    ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    },
                );
            }
        }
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

    /// Binds an operand conditional's ownerless projection roots.
    ///
    /// A conditional used as a binary operand is not a consumed projection
    /// chain, so the ordinary member/root hooks do not visit its arms. The
    /// fresh arm's root still owns residual storage (`mkBox(7).n`), so bind
    /// each ownerless arm on its own path before the operation reads the
    /// selected value.
    pub(super) fn own_conditional_operand_root(&mut self, value: Value) -> Value {
        if matches!(value.kind, ValueKind::Conditional { .. })
            && self.conditional_projection_root_owns_residual(&value)
        {
            self.own_ownerless_conditional_arms(value)
        } else {
            value
        }
    }

    /// Binds a consumed projection's call root for a conditionally evaluated
    /// operand.
    ///
    /// An operand inside `&&`/`||`/`?:` runs only on the path that reaches it, so
    /// the ownerless call root cannot be bound to an eagerly assigned scope
    /// local: the binding would run the root call even when the operand is
    /// skipped. The root records a deferred fill that settlement emits on the
    /// evaluated path, and the temporary's registered release frees every
    /// field the take does not move out. The recursion and the ownership rules
    /// match
    /// [`Self::bind_ownerless_projection_root`]; a chain that already roots in
    /// storage, or a root that owns nothing, is returned unchanged.
    pub(in crate::own) fn bind_guarded_projection_root(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.bind_guarded_projection_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_guarded_projection_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            // The root of the chain: a fresh call result owns its storage only
            // until the statement ends. The deferred materialization fills the
            // temporary where the operand is evaluated and releases it with the
            // statement, so a skipped path never runs the call.
            ValueKind::Call { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    if (self.keeps_owners || self.eager_conditional_arm && self.guarded_view_destination)
                        && self.defer_move_outs > 0
                    {
                        self.materialize_guarded_scope_owner(value)
                    } else {
                        self.materialize_guard_operand(value)
                    }
                } else {
                    value
                }
            }
            // A struct literal with owning fields is a storage root of its
            // own: its C compound literal has block lifetime and no cleanup,
            // so the deferred materialization fills a temporary with it where
            // the operand is evaluated — the taken path only — and the
            // statement's release frees the fields the consumer does not
            // move. Fields that are temporaries already do not make it a plain
            // value: the literal owns them. A literal that owns nothing stays
            // inline.
            ValueKind::StructLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    self.materialize_guard_literal(value)
                } else {
                    value
                }
            }
            ValueKind::Conditional { .. }
                if self.conditional_projection_root_owns_residual(&value) =>
            {
                self.own_ownerless_conditional_arms(value)
            }
            // A conditional whose arms own their values is bound as one value
            // through the deferred fill: settlement emits the chosen arm on the
            // evaluated path only, and its release drops that arm's storage. An
            // arm that projects out of an
            // ownerless root, a place-rooted arm, and a view-typed result all
            // keep the conditional inline and bind each ownerless arm's root
            // through the deferred fill instead: the projected root's other
            // fields release, the place stays a borrow, and the fresh root
            // releases on its own path.
            ValueKind::Conditional { .. } => {
                let whole_owned = (!self.sema.table.duplicable(&value.ty)
                    || self.maybe_owns(&value.ty))
                    && !is_view(&value.ty)
                    && !value.ty.is_unknown();
                let arm_fill = self.conditional_needs_arm_fill(&value)
                    && self.materialize_owned_temporaries;
                if self.conditional_has_ownerless_projection_arm(&value) {
                    if arm_fill {
                        self.own_ownerless_conditional_arms(value)
                    } else {
                        value
                    }
                } else if whole_owned && !self.conditional_borrows_place(&value) {
                    self.materialize_guard_operand(value)
                } else if arm_fill {
                    self.own_ownerless_conditional_arms(value)
                } else {
                    value
                }
            }
            _ => value,
        }
    }

    /// Binds a fixed-array projection arm's ownerless root on the arm's path.
    ///
    /// The per-arm store copies the selected fixed-array projection. C cannot
    /// take the address of a member of an rvalue, so a root that is a call or
    /// closure result fills a temporary through the deferred materialization.
    /// The fill runs only on the arm's path, so a skipped arm never evaluates
    /// its root. A duplicable root still needs the temporary because the copy
    /// needs an lvalue; its release is a no-op.
    pub(super) fn bind_guarded_fixed_array_root(&mut self, value: Value) -> Value {
        // A projection whose chain roots at a conditional has no single C
        // lvalue. Distribute the projection into the arms first; each arm's
        // root then binds on its own path through the guarded materialization.
        if self.roots_in_conditional(&value) {
            return self.bind_fixed_array_root(value);
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.bind_guarded_fixed_array_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_guarded_fixed_array_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            ValueKind::Call { .. } => {
                self.materialize_guard_operand(value)
            }
            ValueKind::StructLit { .. } => self.materialize_guard_literal(value),
            _ => value,
        }
    }

    /// Binds an ownerless owned result that an intrinsic only borrows.
    ///
    /// An intrinsic such as `len` reads its argument without taking ownership,
    /// so the argument's storage is released by the enclosing statement's
    /// cleanup rather than by the callee. A named local already has an owner;
    /// an unnamed call result has none and leaks unless it is bound. The value
    /// is bound exactly like a named call's borrowed argument, so the same
    /// release paths apply. A conditionally evaluated argument (the right side
    /// of `&&` or `||`, or a `?:` arm) is bound through the deferred
    /// materialization instead: its fill runs only on the path that evaluates
    /// the argument, and the statement's registered release frees it there.
    pub(in crate::own) fn bind_intrinsic_argument(&mut self, value: Value) -> Value {
        if is_view(&value.ty) || value.ty.is_unknown() || self.projects_from_place(&value) {
            return value;
        }
        // A borrowing intrinsic only reads its argument, and a raw-deref read
        // names the caller's own pointee. Binding the read into a released
        // temporary would free storage the caller still owns, so a chain
        // rooted at the dereference passes unchanged: `len(*alt(p, q))` and
        // `len((*alt(p, q)).s)` read the pointee without consuming it.
        if deref_rooted(&value) {
            return value;
        }
        // A projection chain rooted at a conditional that needs an arm fill
        // must not be bound as one value: the owned-conditional store adopts
        // the chosen arm, which would empty storage a place-borrowing arm only
        // reads, and an all-ownerless conditional's un-moved root fields would
        // leak. Each arm is bound on its own path instead — evaluated under a
        // branch at this statement position when there is one — so a place
        // stays readable, a fresh arm's root releases exactly once, and the
        // argument keeps its position in the evaluation order. A member or
        // element projection (`(c ? b : mk()).v`) walks down to the
        // conditional the same way, so the argument reads through the bound
        // roots instead of materializing the projection into a released
        // temporary that aliases the place arm or leaks the root's other
        // fields.
        if self.conditional_root_needs_arm_fill(&value)
            && self.materialize_owned_temporaries
            && !value.ty.is_unknown()
        {
            return if self.defer_move_outs == 0 {
                self.hoist_ownerless_arm(value)
            } else {
                self.own_ownerless_arm(value)
            };
        }
        if !(self.owns_drop(&value.ty) || self.maybe_owns(&value.ty)) {
            return value;
        }
        // A call that may reborrow an owned argument returns storage that
        // argument's owner already releases; binding the result would create a
        // second owner for the same storage. The intrinsic only borrows, so the
        // aliased value needs no binding of its own.
        if self.value_may_lend(&value) {
            return value;
        }
        // A transfer temporary that carries ownership is released by the
        // enclosing statement; registering it keeps a single owner without a
        // second binding. A temporary that already has a registered release is
        // left alone so the release is not repeated, and the temporary's
        // re-assignment pre-release covers a statement that runs again.
        if let ValueKind::Temp(id) = &value.kind {
            if !self.has_pending_release(*id, &value.ty) {
                self.register_pending_release(*id, &value.ty);
            }
            return value;
        }
        // A projection over a fresh root that owns residual storage binds the
        // root, so the root's remaining fields release while the projected
        // value stays a read: `mk().v` owns the member, not the root, and
        // binding the member alone drops the root's other fields. A sole-field
        // root owns nothing besides the member, so the member binding stays,
        // and a deferred operand binds through the guarded fill so the root's
        // call runs on the evaluated path only.
        if !self.projects_from_place(&value)
            && matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
            && self.conditional_projection_root_owns_residual(&value)
        {
            return if self.defer_move_outs == 0 {
                self.bind_ownerless_projection_root(value)
            } else {
                self.bind_guarded_projection_root(value)
            };
        }
        if self.defer_move_outs > 0 {
            self.materialize_guard_operand(value)
        } else {
            self.materialize_owned_argument(value, false)
        }
    }

    /// Binds an owned member receiver at a read position.
    ///
    /// A plain member read of an ownerless owned value (`spawn().count`,
    /// `mk().b.c`) leaves the projection root without an owner, so its
    /// storage leaks; only intrinsic arguments and dot-`len` receivers were
    /// bound before. The projection chain is bound at its root exactly like a
    /// consumed projection, so the enclosing construct's cleanup releases the
    /// whole result and the chain reads through the bound root. The bind runs
    /// only at the read positions that take the member value (casts, intrinsic
    /// arguments, call arguments, and return reads); consume preparation,
    /// conditionally evaluated operands, and loop conditions keep their own
    /// machinery and are excluded. A chain that already roots in storage, or a
    /// root that owns nothing, is returned unchanged.
    pub(in crate::own) fn bind_member_receiver(&mut self, value: Value) -> Value {
        if self.in_loop_condition {
            return value;
        }
        if self.defer_move_outs > 0 {
            // A member argument under a guard is evaluated only on the path
            // that reaches it, so its fresh root binds through the deferred
            // fill. The scalar read keeps the root alive until the statement's
            // release, and a skipped path never runs the call.
            return match value.kind {
                ValueKind::Member { .. } | ValueKind::Index { .. } => {
                    self.bind_guarded_projection_root(value)
                }
                other => Value::new(value.ty, other),
            };
        }
        match value.kind {
            ValueKind::Member { .. } => self.bind_ownerless_projection_root(value),
            other => Value::new(value.ty, other),
        }
    }
}
