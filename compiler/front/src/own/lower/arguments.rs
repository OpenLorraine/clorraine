//! Owned argument and scoped-owner materialization.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Binds an unnamed owned call result so it can be released.
    ///
    /// A call result the callee only borrows is owned by the caller, but an
    /// unnamed temporary has no binding to drop, so it leaks. The value is
    /// bound to a compiler-created local, a generated owner. A `take` argument
    /// is skipped because the callee owns it, and a duplicable or view value
    /// owns nothing to release. A deferred block is skipped: its bindings do
    /// not survive into the function's local list. A speculative loop pass
    /// declares the owner too, so every pass over the body numbers its
    /// bindings alike: a view owner bound after this one (the scoped owner of
    /// the call that reads it) then names the same binding in the loop's
    /// entry state as in the real pass, and its loan reaches a use after the
    /// loop.
    ///
    /// The owner is released at the end of the full expression that made it,
    /// unless that full expression hands a lend onward (see
    /// `statement_owners`). In that case the binding stays in the function body
    /// scope rather than the scope of the statement that produced it: a view
    /// derived from the value (for example a slice or byte view stored in an
    /// outer struct) can outlive the block that produced it, and the body
    /// scope's cleanup outlives every such view. A loop still assigns the one
    /// owner each iteration, and the assignment releases the previous value,
    /// so the wider scope does not accumulate storage.
    /// Binds an owned value to a statement-scoped temporary that is released
    /// when the current statement ends.
    pub(super) fn materialize_statement_owner(&mut self, mut value: Value) -> Value {
        if value.selects_null() {
            value.ty.nullable = true;
        }
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.mark_destination_temp(temp);
        self.register_pending_release(temp, &ty);
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        let saved_force = self.force_checks;
        if self.in_loop_condition {
            self.force_checks = true;
        }
        self.emit_value_into_target(target, value, false);
        self.force_checks = saved_force;
        Value::new(ty, ValueKind::Temp(temp))
    }

    pub(in crate::own) fn materialize_owned_argument(&mut self, mut value: Value, take: bool) -> Value {
        // A raw-deref read's pointer expression is read again when the
        // pointee is emptied after the call, so an impure pointer is bound
        // once for a `take` argument whose pointee may own. A guarded operand
        // defers that bind to the evaluated path: an eager statement here
        // would run the pointer even when `&&`/`||`/`?:` skips the call.
        if take && self.owning_deref_read(&value.ty) {
            value = self.pin_deref_projection(value, self.defer_move_outs > 0);
        }
        if take {
            // A `take` projection of a mixed conditional moves the selected
            // member out of the chosen arm's root before the call runs: the
            // caller's place is emptied, the fresh arm's root releases only
            // its un-moved fields, and the callee owns the argument exactly
            // once. Every arm fills one shared carrier the post-call move-out
            // empties, so a re-executed statement never frees the transferred
            // value twice. An eagerly evaluated argument fills the carrier
            // through branch statements; a guarded one defers the fill to the
            // path that evaluates it, keeping the short circuit.
            if (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                && !is_view(&value.ty)
                && !value.ty.is_unknown()
                && self.consume_needs_conditional_arms(&value)
            {
                return if self.defer_move_outs == 0 {
                    self.materialize_take_conditional_projection(value)
                } else {
                    self.materialize_guarded_conditional_projection(value, false)
                };
            }
            // A conditional of projections whose arm roots own residual
            // storage binds each fresh root, so the chosen member transfers to
            // the callee while the root releases only its un-moved fields. The
            // same binding covers a duplicable selected member — a fixed-array
            // member included, whose elements copy — so the root releases its
            // remaining fields at the statement end.
            let value = if self.defer_move_outs == 0
                && matches!(value.kind, ValueKind::Conditional { .. })
                && !is_view(&value.ty)
                && !value.ty.is_unknown()
                && self.conditional_projection_root_owns_residual(&value)
                && ((!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                    || self.conditional_needs_arm_fill(&value))
            {
                self.hoist_ownerless_conditional_arms(value)
            } else {
                value
            };
            // The base expression evaluates before the index (`m()[i]` runs
            // `m()` first and it may change the index), so an eager base is
            // filled before the index is pinned. A guarded operand keeps its
            // deferred form and pins the index inside the fill instead. A
            // conditionally evaluated call root is bound to a deferred fill
            // temporary, which keeps the call on the evaluated path while the
            // take's move-out still empties the selected member.
            let value = if self.defer_move_outs == 0 {
                self.bind_ownerless_projection_root(value)
            } else {
                self.bind_guarded_projection_root(value)
            };
            let value = self.settle_projection_base(value);
            let value = self.materialize_index_chain(value);
            // A `take` argument that reads a projection of a fresh call result
            // has no caller storage to empty: the root is bound to an owned
            // temporary and the projection re-roots there, so the ordinary
            // move-out after the call empties the selected part and the
            // temporary releases the remaining fields. A conditionally
            // evaluated operand is left inline: the root call must run only on
            // the path that evaluates the operand.
            let value = if self.defer_move_outs == 0
                && !self.projects_from_place(&value)
                && matches!(
                    value.kind,
                    ValueKind::Member { .. } | ValueKind::Index { .. }
                )
                && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                && !is_view(&value.ty)
                && !value.ty.is_unknown()
            {
                self.bind_ownerless_projection_root(value)
            } else {
                value
            };
            // A `take` argument must reach the callee with a C place. A value
            // that has none — a fixed-array literal, a fixed-array
            // conditional, a by-value fixed-array call, or a struct literal
            // whose field is a fixed array — is stored into an argument
            // temporary. A guarded operand defers that fill to the evaluated
            // path, so the conditional's calls run only when the operand does.
            if self.value_needs_place(&value) && !value.ty.is_unknown() {
                return self.materialize_take_place(value);
            }
            // A `take` argument transfers ownership to the callee, so an owned
            // conditional must not pass one arm directly: the chosen arm has to
            // move into an argument temporary and the caller's arm be emptied.
            // The temporary is not released by the caller; the callee's
            // parameter cleanup owns the value.
            if matches!(value.kind, ValueKind::Conditional { .. })
                && !value.ty.is_fixed_array()
                && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                && !is_view(&value.ty)
                && !value.ty.is_unknown()
            {
                return self.materialize_take_place(value);
            }
            // An unresolved conditional whose arms project out of owned
            // storage moves the selected member out per instance: the carrier
            // branch copies the chosen member and empties its root once the
            // substituted type owns, and a duplicable instance keeps its copy.
            // The carrier's own type is resolved at the instance from the value
            // that fills it.
            // An unresolved conditional whose arms project out of owned
            // storage moves the selected member out per instance: the carrier
            // branch copies the chosen member and empties its root once the
            // substituted type owns, and a duplicable instance keeps its copy.
            // The carrier's own type is resolved at the instance from the value
            // that fills it. An operand inside a guard defers the carrier fill
            // to the evaluated path, exactly as an owned conditional does.
            if value.ty.is_unknown()
                && matches!(value.kind, ValueKind::Conditional { .. })
                && self.conditional_take_needs_carrier(&value)
            {
                return self.materialize_take_place(value);
            }
            return value;
        }
        // A raw-deref read names the caller's own pointee. A non-owning
        // position only reads it, so no binding is made: the store that would
        // hold the value moves an owned deref read's pointee, and only a
        // `take` parameter owns the argument. The read passes as it stands,
        // and the pointee stays readable after the call. The same rule covers
        // a projection chain rooted at the dereference (`(*alt(p, q)).s`):
        // binding the projection would release storage the callee only read.
        if deref_rooted(&value) {
            return value;
        }
        // An order-pin snapshot of a lent read names a value its place still
        // owns, so a non-owning position passes it as it stands.
        if let ValueKind::Temp(temp) = &value.kind {
            if pending_marker_id(&value).is_none() && self.is_lent_snapshot_temp(*temp) {
                return value;
            }
        }
        if self
            .pending_fill_at(&value)
            .and_then(|fill| match fill.target {
                PendingTarget::Temp(temp) => Some(temp),
                PendingTarget::Place(_) => None,
            })
            .is_some_and(|temp| self.is_lent_snapshot_temp(temp))
        {
            return value;
        }
        // A part of a choice with a new value in an arm settles here: a view
        // the call returns then names the temporary that owns the value.
        let eager = self.defer_move_outs == 0 && (!self.in_loop_condition || self.loop_condition_statements);
        if eager && self.may_own(&value.ty) && self.reads_a_part_of_a_choice(&value) && self.chooses_a_new_value(&value) {
            return self.settle_call_operand(value);
        }
        if self.makes_kept_owner(&value) {
            return self.keep_chosen_owners(value);
        }
        // A conditional lend argument may mix a place-rooted arm with an
        // ownerless one. Binding the whole conditional would adopt the chosen
        // arm — the store empties a place the callee only borrows — while
        // leaving it entirely inline leaks the ownerless arm's storage. Each
        // ownerless arm is evaluated under a branch instead: the fill runs
        // only on the path that evaluates that arm, and the statement's
        // registered release frees it there, so the place stays readable and
        // the fresh value releases. A normal argument position evaluates the
        // fills in branches at this statement position, so a later argument's
        // evaluation still follows this one; a genuinely conditionally
        // evaluated operand keeps the expression form, because it has no
        // statement position of its own.
        if matches!(value.kind, ValueKind::Conditional { .. })
            && ((self.conditional_borrows_place(&value)
                && self.conditional_needs_arm_fill(&value))
                || self.conditional_has_ownerless_projection_arm(&value))
            && self.materialize_owned_temporaries
            && !value.ty.is_unknown()
        {
            return if self.defer_move_outs == 0 {
                self.hoist_ownerless_conditional_arms(value)
            } else {
                self.own_ownerless_conditional_arms(value)
            };
        }
        // A choice between places and `null` has nothing to fill: the callee
        // reads the chosen place, which keeps its value.
        if self.chooses_place_or_null(&value) {
            return if eager && Self::value_has_effect_form(&value) { self.settle_chosen_read(value) } else { value };
        }
        if value.ty.is_closure()
            || (self.sema.table.duplicable(&value.ty)
                && !self.maybe_owns(&value.ty)
                && !self.value_needs_place(&value))
            || is_view(&value.ty)
            || self.projects_from_place(&value)
            || self.projects_from_conditional_borrow(&value)
            || !self.materialize_owned_temporaries
            || value.ty.is_unknown()
        {
            return value;
        }
        // A lend argument that projects one member out of a fresh owning root
        // binds the root, not the selected member: the member stays in the root
        // while the call reads it, and the root's cleanup releases the sibling
        // fields after the call. A `take` argument keeps its root-and-move-out
        // path above.
        if !take
            && !self.projects_from_place(&value)
            && matches!(&value.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
            && self.conditional_projection_root_owns_residual(&value)
            && self.materialize_owned_temporaries
        {
            if self.in_loop_condition {
                // A loop condition re-evaluates every iteration. Its root is a
                // per-evaluation materialization with a pending release, not a
                // block owner that would only release after the loop.
                return self.bind_loop_condition_projection_root(value);
            }
            if self.defer_move_outs == 0 {
                // A lend argument's backing only has to outlive the call. The
                // scoped binder declares the root in the current block, so a
                // loop body releases each iteration's root instead of
                // overwriting one function-body local and leaking every earlier
                // value.
                return self.bind_view_projection_root(value);
            }
        }
        // A projection over a fresh root inside a conditionally evaluated
        // operand binds its root through the deferred materialization: the
        // root's call runs only where the operand is evaluated, the projected
        // value stays a read, and the statement's release frees the root's
        // remaining fields. A projection that already roots in storage keeps
        // its spelling.
        if self.defer_move_outs > 0
            && !self.projects_from_place(&value)
            && matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
        {
            return self.bind_guarded_projection_root(value);
        }
        // A guarded view-carrying aggregate argument keeps its fill and each
        // view-like position's call on the evaluated path: a named temporary
        // assigned here would run them on the path the guard skips. Each
        // ownerless root binds through the deferred materialization, so the
        // statement's release frees the backing on the path that evaluated it.
        if self.defer_move_outs > 0
            && self.may_carry_view(&value.ty)
            && matches!(
                value.kind,
                ValueKind::ArrayLit { .. } | ValueKind::StructLit { .. }
            )
        {
            let value = self.adopt_guarded_view_backings(value);
            let ty = self.materialized_ty(&value);
            let temp = self.new_temp(ty.clone());
            self.mark_destination_temp(temp);
            self.register_pending_release(temp, &ty);
            return self.defer_temp_fill(ty, temp, value, Vec::new(), Vec::new(), false);
        }
        // An argument inside a conditionally evaluated operand fills its
        // carrier only on the path that evaluates the call: an eager binding
        // statement here would run the argument's calls even when `&&`/`||`
        // short-circuits. The carrier stays the named binding a re-executed
        // guard re-fills — its scope releases the last value and each
        // evaluated fill releases the previous one — while the fill itself
        // travels on the deferred fill that settlement emits where the operand
        // stands.
        if self.defer_move_outs > 0 {
            let value = self.materialize_deferred_conditional_arms(value);
            let ty = self.materialized_ty(&value);
            let name = format!("__cl_owned{}", self.next_owned_temp);
            self.next_owned_temp += 1;
            let id = self.declare_generated_local(&name, ty.clone(), self.current_span);
            self.move_binding_to_body_scope(id);
            self.set_place(
                id,
                PlaceState {
                    initialized: true,
                    ..PlaceState::default()
                },
            );
            self.bindings[id].used = true;
            let place = self.binding_place(id);
            return self.defer_place_fill(ty, place, value, Vec::new(), Vec::new(), false);
        }
        // A plain owned argument temporary needs to live only until the call
        // returns, so it is released when the enclosing statement ends rather
        // than at function exit. A value that may carry a view keeps the body
        // owner its view loan needs.
        if matches!(
            value.kind,
            ValueKind::Call { .. }
                | ValueKind::StructLit { .. }
        ) && !self.keeps_owners
            && !self.may_carry_view(&value.ty)
            && !self.sema.table.viewable(&value.ty)
            && !self.sema.table.reaches_storage(&value.ty, true)
        {
            return self.materialize_statement_owner(value);
        }
        // A conditional that can select the null literal keeps its nullness in
        // the owner's type, exactly as the view store's owner does: the
        // destination's widening then guards the view construction instead of
        // building a view over the null handle.
        let mut value = value;
        if value.selects_null() {
            value.ty.nullable = true;
        }
        let name = format!("__cl_owned{}", self.next_owned_temp);
        self.next_owned_temp += 1;
        let decl_ty = self.materialized_ty(&value);
        let id = self.declare_generated_local(&name, decl_ty, self.current_span);
        self.move_binding_to_body_scope(id);
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        self.bindings[id].used = true;
        let place = self.binding_place(id);
        // The argument value's view positions read storage owned by another
        // generated binding (`mk().v` inside the array names `mk()`'s owner).
        // Record those owners on this carrier before the value moves into the
        // assignment, so a view later returned through the call names the leaf
        // owner rather than stopping at the carrier.
        let owners = if self.may_carry_view(&value.ty) {
            self.carried_view_owners(&value, false)
        } else {
            BTreeSet::new()
        };
        let saved_force = self.force_checks;
        if self.in_loop_condition {
            self.force_checks = true;
        }
        self.emit_value_into_target(place.clone(), value, false);
        self.force_checks = saved_force;
        let mut loans = BTreeSet::new();
        for owner in owners {
            if let Some(loan) = self.record_view_loan(owner, LoanKind::Shared, self.current_span) {
                loans.insert(loan);
            }
        }
        if !loans.is_empty() {
            self.replace_element_loans(id, &[], loans);
        }
        Value::new(place.ty.clone(), ValueKind::Place(place))
    }

    /// Binds an owned view backing to a local in the declaring scope.
    ///
    /// The storage must outlive the view binding that reads it and no longer:
    /// the local stays in the current scope instead of moving to the function
    /// body, so the scope's cleanup releases the backing after the binding's
    /// last use and the liveness pass rejects a view that escapes the scope
    /// (`E10030`), exactly as it rejects an escaped view of a named local.
    ///
    /// The binding is declared even in a speculative pass that reports no
    /// diagnostics, as an argument owner is: the view's owner and provenance
    /// must be the same in every pass over the body, or the loan a loop's
    /// entry state carries would name a different owner than the real pass
    /// creates. A body retained for a deferred registration and
    /// an unknown type are returned unchanged.
    pub(in crate::own) fn materialize_scoped_owner(&mut self, value: Value) -> Value {
        if self.projects_from_place(&value)
            || !self.materialize_owned_temporaries
            || value.ty.is_unknown()
        {
            return value;
        }
        let name = format!("__cl_owned{}", self.next_owned_temp);
        self.next_owned_temp += 1;
        let decl_ty = self.materialized_ty(&value);
        let id = self.declare_generated_local(&name, decl_ty, self.current_span);
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        self.bindings[id].used = true;
        let place = self.binding_place(id);
        let saved_force = self.force_checks;
        if self.in_loop_condition {
            self.force_checks = true;
        }
        self.emit_value_into_target(place.clone(), value, false);
        self.force_checks = saved_force;
        Value::new(place.ty.clone(), ValueKind::Place(place))
    }

    /// Binds an owning guarded view backing to a local in the declaring scope.
    ///
    /// A view-element argument evaluated only on a conditional arm still needs
    /// storage that outlives the statement when the arm's view is stored into a
    /// local destination. The generated local is declared in the surrounding
    /// scope and filled by a deferred materialization, so the fill runs only on
    /// the evaluated path and the scope cleanup releases the backing after the
    /// destination's last use.
    pub(super) fn materialize_guarded_scope_owner(&mut self, value: Value) -> Value {
        if self.projects_from_place(&value)
            || !self.materialize_owned_temporaries
            || value.ty.is_unknown()
        {
            return self.materialize_guard_operand(value);
        }
        let name = format!("__cl_owned{}", self.next_owned_temp);
        self.next_owned_temp += 1;
        let decl_ty = self.materialized_ty(&value);
        let id = self.declare_generated_local(&name, decl_ty.clone(), self.current_span);
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        self.bindings[id].used = true;
        let place = self.binding_place(id);
        self.defer_place_fill(decl_ty, place, value, Vec::new(), Vec::new(), false)
    }

    /// True for a choice with a new value in an arm, in a statement that may
    /// store a view of it.
    pub(super) fn makes_kept_owner(&self, value: &Value) -> bool {
        if !self.keeps_owners || value.ty.is_unknown() || value.ty.is_fixed_array() || !matches!(value.kind, ValueKind::Conditional { .. }) {
            return false;
        }
        if is_view(&value.ty) {
            self.an_arm_needs_a_view_owner(value)
        } else {
            self.may_own(&value.ty) && self.chooses_a_new_value(value)
        }
    }

    /// Gives each new value that an arm of a choice makes a kept owner, which
    /// lasts as long as the function.
    pub(super) fn keep_chosen_owners(&mut self, value: Value) -> Value {
        // A view of an owner that a loop replaces in its next pass is judged
        // against the block that made it.
        let stays = is_view(&value.ty) && self.scopes.iter().any(|scope| scope.in_loop);
        let value = if self.defer_move_outs == 0 && (!self.in_loop_condition || self.loop_condition_statements) {
            self.hoist_view_conditional_arms(value)
        } else {
            self.keep_guarded_arms(value)
        };
        if !stays {
            for id in self.lowered_owner_bindings(&value) {
                self.move_binding_to_body_scope(id);
                // A view of it that is stored through a raw pointer is refused.
                self.bindings[id].kept_owner = false;
            }
        }
        value
    }

    /// Gives each new value that an arm of a skippable choice makes a kept
    /// owner, filled on the arm's path.
    fn keep_guarded_arms(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional { condition, then_value, else_value } => {
                let then_value = Box::new(self.keep_guarded_arms(*then_value));
                let else_value = Box::new(self.keep_guarded_arms(*else_value));
                Value::new(value.ty, ValueKind::Conditional { condition, then_value, else_value })
            }
            kind => self.bind_guarded_projection_root(Value::new(value.ty, kind)),
        }
    }

    /// True for a choice whose arms are all places or `null`, with both among
    /// them.
    fn chooses_place_or_null(&self, value: &Value) -> bool {
        fn arms(checker: &FunctionChecker<'_, '_>, value: &Value, places: &mut bool, nulls: &mut bool) -> bool {
            match &value.kind {
                ValueKind::Conditional { then_value, else_value, .. } => {
                    arms(checker, then_value, places, nulls) && arms(checker, else_value, places, nulls)
                }
                ValueKind::Null => {
                    *nulls = true;
                    true
                }
                _ => {
                    *places = true;
                    checker.projects_from_place(value)
                }
            }
        }
        let (mut places, mut nulls) = (false, false);
        arms(self, value, &mut places, &mut nulls) && places && nulls
    }

    /// Stores the result of a call that takes arguments in a generated owner of
    /// the function, and empties what the call took.
    ///
    /// An operand that may be skipped fills the owner on its path.
    pub(super) fn keep_call_result(&mut self, value: Value, move_outs: Vec<Place>, value_move_outs: Vec<Value>) -> Value {
        let ty = self.materialized_ty(&value);
        let name = format!("__cl_owned{}", self.next_owned_temp);
        self.next_owned_temp += 1;
        let id = self.declare_generated_local(&name, ty.clone(), self.current_span);
        self.move_binding_to_body_scope(id);
        self.set_place(id, PlaceState { initialized: true, ..PlaceState::default() });
        self.bindings[id].used = true;
        let place = self.binding_place(id);
        let fill = self.defer_place_fill(ty, place, value, move_outs, value_move_outs, false);
        if self.defer_move_outs > 0 || self.in_loop_condition && !self.loop_condition_statements {
            return fill;
        }
        self.settle_deferred_value(fill)
    }

    /// Keeps the owners a stored view reads for as long as its variable.
    ///
    /// A variable declared outside the statement's block outlives an owner made
    /// inside it, `if (g) { v = c ? view(mk().s) : "k"; }`, so such an owner
    /// moves to the function's scope. In a loop the next pass replaces the
    /// owner, and a raw pointer may name storage of any scope, so there the view
    /// is judged against the block that made it.
    pub(in crate::own) fn keep_view_owners(&mut self, target: &Place, value: &Value) {
        if self.scopes.iter().any(|scope| scope.in_loop) {
            return;
        }
        let ir::PlaceBase::Local(name) = &target.base else {
            return;
        };
        let Some(binding) = self.bindings.iter().rfind(|binding| &binding.ir_name == name) else {
            return;
        };
        let (target_scope, ty) = (binding.scope, binding.ty.clone());
        let through_raw = (0..target.projections.len())
            .any(|steps| matches!(self.projection_ty(&ty, &target.projections[..steps]).kind, TyKind::Raw(_)));
        if through_raw {
            return;
        }
        for id in self.lowered_owner_bindings(value) {
            if self.bindings[id].scope > target_scope {
                self.move_binding_to_body_scope(id);
            }
        }
    }

    /// Moves a just-declared generated local into the function body scope.
    ///
    /// The binding is removed from the innermost scope's drop order and
    /// recorded in the body scope instead, so its cleanup runs at the end of
    /// the function rather than at the end of the block that declared it. The
    /// body scope is the first scope and has depth one; a binding already
    /// declared there is left alone. The generated binding has no name-map
    /// entry to move: it is referenced by id only.
    pub(super) fn move_binding_to_body_scope(&mut self, id: usize) {
        // A defer body's owner keeps the block's own cleanup: the deferred
        // copy runs from every cleanup edge, so a body-scope release would run
        // once for the whole program instead of once per execution. The checks
        // on each exit edge judge the body's views by the same scope.
        if self.defer_body || !self.active_defer_checks.is_empty() {
            return;
        }
        // A loop iteration replaces the owner on the next pass, so only an
        // owner made outside a loop lives until the function returns.
        self.bindings[id].kept_owner = !self.scopes.iter().any(|scope| scope.in_loop);
        if self.scopes.len() <= 1 {
            return;
        }
        let innermost = self.scopes.len() - 1;
        if let Some(scope) = self.scopes.get_mut(innermost) {
            scope.order.retain(|entry| *entry != id);
        }
        self.bindings[id].scope = 1;
        if let Some(scope) = self.scopes.get_mut(0) {
            scope.order.push(id);
        }
        let (owner, body) = (
            ir::origins::Owner::Binding(self.bindings[id].ir_name.clone()),
            self.scopes.first().map(|scope| scope.id).unwrap_or(0),
        );
        self.record_lifetime(owner, ir::origins::Lifetime::Scope(body));
    }
}

/// `take` arguments whose storage the callee can reach.
impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// True when the owned `value` of a `take` argument must leave its place
    /// before the call: it is an element behind a pointer, whose check copies
    /// it, or its storage is behind a pointer or has its address taken, and
    /// something may reach it there: a
    /// pointer among the `others`, code that computes them, a writable lend or a
    /// receiver that points somewhere (`lent`), or a pointer that a
    /// module-level binding holds.
    pub(in crate::own) fn taken_before_the_call<'e>(&self, value: &Value, lent: bool, others: impl Iterator<Item = &'e Expr>) -> bool {
        if deref_rooted(value) && Self::selects_an_element(value) {
            return true;
        }
        let place = self.value_place(value);
        let shared = place.is_some_and(|place| match &place.base {
            ir::PlaceBase::Local(name) | ir::PlaceBase::Param(name) => {
                self.bindings.iter().find(|binding| binding.ir_name == *name).is_some_and(|binding| {
                    self.address_taken.contains(&binding.name)
                        || matches!(binding.ty.kind, TyKind::Raw(_)) && !place.projections.is_empty()
                })
            }
            ir::PlaceBase::Temp(_) => false,
            _ => true,
        });
        (shared || deref_rooted(value))
            && (lent
                || self.sema.table.a_module_holds_pointers()
                || others.into_iter().any(|other| {
                    let ty = self.ty(other);
                    ty.is_closure() || self.sema.table.can_hold_pointer(&ty) || self.runs_code(other)
                }))
    }

    /// True when `value` is an element of an array, or a part of one.
    pub(super) fn selects_an_element(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Index { .. } => true,
            ValueKind::Member { base, .. } => Self::selects_an_element(base),
            _ => false,
        }
    }

    /// Moves the value of a `take` argument into a temporary before the call,
    /// so the callee finds its storage empty. A guarded argument moves on the
    /// path that evaluates it.
    pub(in crate::own) fn settle_taken_argument(&mut self, value: Value) -> Value {
        let eager = self.defer_move_outs == 0 && (!self.in_loop_condition || self.loop_condition_statements);
        let value = self.materialize_owning_deref(value);
        if eager && deref_rooted(&value) {
            // The store empties the pointee it reads.
            let ty = self.materialized_ty(&value);
            return self.materialize_value_type(value, ty);
        }
        let value = if deref_rooted(&value) {
            let ty = self.materialized_ty(&value);
            let temp = self.new_temp(ty.clone());
            self.defer_temp_fill(ty, temp, value.clone(), Vec::new(), vec![value], true)
        } else {
            self.consume_place(value)
        };
        if eager { self.settle_deferred_value(value) } else { value }
    }
}
