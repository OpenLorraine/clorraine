//! IR lowering of module initializer expressions.
//!
//! Every module-level binding is lowered into an ordinary IR `Function` body
//! with one explicit global store per binding and a void return. The plan,
//! checks, moves and releases then follow the same rules as function bodies.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Lowers every module global initializer into an IR function.
    ///
    /// Returns `None` when the module has no global bindings or a global's
    /// recorded type is unresolved (which only happens for a program that
    /// already has diagnostics).
    pub(in crate::own) fn lower_simple_initializers(&mut self) -> Option<ir::Function> {
        let module = self.module;
        let mut entries: Vec<(String, &'a Expr, Ty)> = Vec::new();
        for item in &module.items {
            match item {
                Item::GlobalLet(decl) => {
                    let ty = self
                        .sema
                        .table
                        .global(&module.name, &decl.name)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                    if ty.is_unknown() {
                        return None;
                    }
                    entries.push((decl.name.clone(), &decl.value, ty));
                }
                Item::GlobalConst(decl) => {
                    let ty = self
                        .sema
                        .table
                        .global(&module.name, &decl.name)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                    if ty.is_unknown() {
                        return None;
                    }
                    entries.push((decl.name.clone(), &decl.value, ty));
                }
                _ => {}
            }
        }
        if entries.is_empty() {
            return None;
        }
        let entries = self.order_initializer_entries(entries);
        let scope = self.push_scope(module.decl_span);
        for (name, value, ty) in entries {
            self.current_span = value.span;
            let owner_floor = self.owner_floor();
            let binding_floor = self.bindings.len();
            let view_destination = self.sema.table.stores_view_storage(&ty);
            let value_ty = self.recorded_ty(value).unwrap_or_else(Ty::unknown);
            let mut view_carrying = !matches!(value.kind, ExprKind::Template(_))
                && (self.sema.table.stores_view_storage(&ty)
                    || self.is_lend_capable_ty(&ty)
                    || self.is_lend_capable_ty(&value_ty)
                    || self.program.launders_view_pointers);
            if self.initializer_has_take_projection(value) {
                view_carrying = false;
            }
            let saved_retain = self.retain_view_backings;
            let saved_places = std::mem::take(&mut self.view_retention_places);
            let saved_aliases = std::mem::take(&mut self.view_backing_aliases);
            self.retain_view_backings = view_destination;
            let lowered = self.lower_value(value);
            let mut retention_moves = Vec::new();
            let mut retention_resolved = true;
            if view_destination {
                retention_resolved =
                    self.collect_selected_view_backings(&lowered, &ty, &mut retention_moves);
            }
            let mut consume_conditional_view = false;
            let lowered = if self.sema.table.stores_view_storage(&ty)
                && matches!(lowered.kind, ValueKind::Conditional { .. })
                && self.conditional_has_ownerless_projection_arm(&lowered)
                && self.conditional_projection_root_owns_residual(&lowered)
            {
                consume_conditional_view = true;
                self.consume_conditional_projection(lowered)
            } else {
                lowered
            };
            let lowered = self.ensure_projection_lvalue(lowered, view_destination);
            let lowered = self.bind_member_receiver(lowered);
            let lowered = if matches!(lowered.kind, ValueKind::Conditional { .. })
                && self.sema.table.stores_view_storage(&ty)
            {
                let ty = lowered.ty.clone();
                self.materialize_value_type(lowered, ty)
            } else {
                lowered
            };
            // A retained view's run-time index must survive on the retention
            // MoveOut place as the same evaluated temporary the store reads;
            // otherwise the place falls back to element zero and empties the
            // wrong slot.
            let lowered = if view_destination {
                self.materialize_view_projection_indices(lowered)
            } else {
                lowered
            };
            if view_destination {
                if let Some(place) = self.typed_place(&lowered) {
                    for backing in self.resolve_view_backing_aliases(&place) {
                        if self.place_retains_view(&backing)
                            && !retention_moves.contains(&backing)
                        {
                            retention_moves.push(backing);
                        }
                    }
                    // A projection place under an initializer owner names the
                    // selected view position exactly: retaining that place is
                    // enough, so the root's residual fields still release
                    // instead of being kept by the unresolved fallback.
                    if !place.projections.is_empty() && self.place_retains_view(&place) {
                        retention_resolved = true;
                    }
                }
                // The selected-position walks above already identify the exact
                // backing leaves through literals and conditionals; the broad
                // projection walk is only a fallback for shapes whose selected
                // leaf cannot be resolved statically (for example a run-time
                // index over a conditional row).
                if !retention_resolved && retention_moves.is_empty() {
                    self.collect_view_retention_moves(&lowered, &mut retention_moves);
                }
            }
            // Notes recorded while building a literal's inner view positions
            // belong to that literal, not to the final view destination; keep
            // only what the final store selects. The selected-position walk
            // above already ran before projection materialization, and the
            // store closure notes any remaining selected source below.
            self.view_retention_places.clear();
            let target = Place::global(ir::GlobalId::new(&module.name, &name)).with_type(ty);
            self.emit_value_into_target(target, lowered, false);
            for place in std::mem::take(&mut self.view_retention_places) {
                if !retention_moves.contains(&place) {
                    retention_moves.push(place);
                }
            }
            if view_destination && view_carrying && !retention_resolved {
                self.retain_all_initializer_view_owners(
                    owner_floor.releases,
                    binding_floor,
                    &mut retention_moves,
                );
            }
            self.retain_view_backings = saved_retain;
            self.view_retention_places = saved_places;
            self.view_backing_aliases = saved_aliases;
            let retained_projection = !retention_moves.is_empty();
            for place in retention_moves {
                self.emit(Statement::MoveOut { place });
            }
            if retained_projection || consume_conditional_view {
                view_carrying = false;
            }
            self.settle_full_expression(owner_floor, view_carrying);
            if !view_carrying {
                self.drain_unmoved_pending_releases(owner_floor.releases);
            }
        }
        self.drain_unmoved_pending_releases(0);
        self.pop_scope();
        let _ = scope;
        if !self.is_terminated() {
            self.terminate(Terminator::Return {
                value: None,
                releases: Vec::new(),
            });
        }
        let mut function = std::mem::replace(
            &mut self.builder,
            ir::Builder::new("__cl_init", Vec::new(), Ty::void()),
        )
        .finish();
        function.name = format!("__cl_init_{}", module.name);
        function.module = module.name.clone();
        Self::sync_param_names(&mut function, &self.bindings);
        function.locals = self
            .bindings
            .iter()
            .filter(|binding| binding.kind == BindingKind::Local && binding.base.is_none())
            .map(|binding| ir::Local {
                name: binding.ir_name.clone(),
                ty: binding.ty.clone(),
                generated: binding.generated,
            })
            .collect();
        function.temps = self.temps.clone();
        Some(function)
    }

    /// Materializes a fresh call or literal projection root into storage so
    /// the projection names an lvalue for the C store.
    ///
    /// A view destination keeps the root as an owning local released with
    /// its scope: the selected owning position is emptied after the store, so
    /// the release frees only the other fields.
    pub(in crate::own) fn ensure_projection_lvalue(&mut self, value: Value, retain_root: bool) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.ensure_projection_lvalue(*base, retain_root);
                let base = self.materialize_projection_root(base, retain_root);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.ensure_projection_lvalue(*base, retain_root);
                let base = self.materialize_projection_root(base, retain_root);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Binds one fresh call or literal projection root into a local.
    pub(in crate::own) fn materialize_projection_root(&mut self, base: Value, retain_root: bool) -> Value {
        if !matches!(
            base.kind,
            ValueKind::Call { .. }
                | ValueKind::ClosureCall { .. }
                | ValueKind::Text { .. }
                | ValueKind::StructLit { .. }
        ) {
            return base;
        }
        if retain_root && (self.owns_drop(&base.ty) || self.maybe_owns(&base.ty)) {
            let ty = self.materialized_ty(&base);
            let name = format!("__cl_itmp{}", self.next_init_view_root);
            self.next_init_view_root += 1;
            let id = self.declare_generated_local(&name, ty, self.current_span);
            self.set_place(
                id,
                PlaceState {
                    initialized: true,
                    ..PlaceState::default()
                },
            );
            self.bindings[id].used = true;
            let place = self.binding_place(id);
            self.emit_value_into_target(place.clone(), base, false);
            return Value::new(place.ty.clone(), ValueKind::Place(place));
        }
        self.materialize_value(base)
    }

    /// Records selected view backings for a settle-time view store.
    pub(in crate::own) fn note_initializer_view_backings(&mut self, dest_ty: &Ty, value: &Value) {
        if !self.retain_view_backings || !is_view_like(dest_ty) {
            return;
        }
        let mut moves = std::mem::take(&mut self.view_retention_places);
        let _ = self.collect_selected_view_backings(value, dest_ty, &mut moves);
        self.view_retention_places = moves;
    }

    /// Collects the owning backing places selected by a view-destination
    /// value, resolving projections through literals before the root is
    /// materialized.
    ///
    /// Returns `false` when a view-carrying source cannot be traced statically,
    /// so the caller can keep every initializer owner alive rather than free
    /// a possible view backing.
    pub(in crate::own) fn collect_selected_view_backings(
        &self,
        value: &Value,
        dest_ty: &Ty,
        moves: &mut Vec<Place>,
    ) -> bool {
        if is_view_like(dest_ty) && !dest_ty.is_fixed_array() {
            if let ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } = &value.kind
            {
                let then_ok = self.collect_selected_view_backings(then_value, dest_ty, moves);
                let else_ok = self.collect_selected_view_backings(else_value, dest_ty, moves);
                return then_ok && else_ok;
            }
            let mut leaves = Self::resolve_literal_projection_values(value);
            if leaves.is_empty() {
                leaves.push(value);
            }
            let mut resolved = true;
            for selected in leaves {
                if let Some(place) = self.typed_place(selected) {
                    for backing in self.resolve_view_backing_aliases(&place) {
                        if (self.owns_drop(&backing.ty) || self.maybe_owns(&backing.ty))
                            && !is_view_like(&backing.ty)
                            && self.place_retains_view(&backing)
                            && !moves.contains(&backing)
                        {
                            moves.push(backing);
                        }
                    }
                    if (self.owns_drop(&place.ty) || self.maybe_owns(&place.ty))
                        && !is_view_like(&place.ty)
                        && self.place_retains_view(&place)
                    {
                        if !moves.contains(&place) {
                            moves.push(place);
                        }
                        continue;
                    }
                    continue;
                }
                if (self.owns_drop(&selected.ty) || self.maybe_owns(&selected.ty))
                    && !is_view_like(&selected.ty)
                {
                    if let Some(place) = self.value_place(selected) {
                        if !place
                            .projections
                            .iter()
                            .any(|projection| matches!(projection, ir::Projection::Element(None)))
                        {
                            self.retain_view_place(place, selected, moves);
                        }
                        continue;
                    }
                }
                // A view-returning call borrows storage from one of its
                // arguments or its receiver (`bytes(stringOf(...))`,
                // `toCString(...)`, `view(...)`, a helper reborrow, or a
                // pass-through call such as `pick(asView(stringOf(...)), n)`).
                // Retain every initializer-owned source those values can reach
                // so the init-scope cleanup never frees the global view's
                // backing; arguments that cannot carry storage or a view are
                // ignored, so an unrelated scalar computation stays released.
                if !self.retain_view_source_backings(selected, moves) {
                    resolved = false;
                }
            }
            return resolved;
        }
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                let then_ok = self.collect_selected_view_backings(then_value, dest_ty, moves);
                let else_ok = self.collect_selected_view_backings(else_value, dest_ty, moves);
                then_ok && else_ok
            }
            ValueKind::StructLit { fields, .. } => {
                let TyKind::Struct(_, _) = &dest_ty.kind else {
                    return true;
                };
                let name = match &value.kind {
                    ValueKind::StructLit { name, .. } => name.clone(),
                    _ => return true,
                };
                let declared = self.instance_fields(dest_ty, &name);
                let mut resolved = true;
                for (field, field_value) in fields {
                    let field_ty = declared
                        .iter()
                        .find(|(declared, _)| declared == field)
                        .map(|(_, field_ty)| field_ty.clone())
                        .unwrap_or_else(|| field_value.ty.clone());
                    if self.value_may_source_view(field_value)
                        || is_view_like(&field_ty)
                        || self.may_carry_view(&field_ty)
                    {
                        resolved &= self.collect_selected_view_backings(
                            field_value,
                            &field_ty,
                            moves,
                        );
                    }
                }
                resolved
            }
            ValueKind::ArrayLit { elements, fill } => {
                let element_ty = dest_ty.iterated_element();
                let mut resolved = true;
                for element in elements {
                    if self.value_may_source_view(element)
                        || is_view_like(&element_ty)
                        || self.may_carry_view(&element_ty)
                    {
                        resolved &= self.collect_selected_view_backings(
                            element,
                            &element_ty,
                            moves,
                        );
                    }
                }
                if let Some(fill) = fill {
                    if self.value_may_source_view(fill)
                        || is_view_like(&element_ty)
                        || self.may_carry_view(&element_ty)
                    {
                        resolved &= self.collect_selected_view_backings(
                            fill,
                            &element_ty,
                            moves,
                        );
                    }
                }
                resolved
            }
            // A projection over storage the lowering already bound to an
            // initializer owner names one selected place; the post-store
            // resolution retains that place and the root's residual fields
            // still release. Any other aggregate from a call or place may hold
            // views of owners that cannot be named here.
            _ => {
                if self
                    .typed_place(value)
                    .is_some_and(|place| !place.projections.is_empty())
                {
                    return true;
                }
                !(self.may_carry_view(dest_ty)
                    || self.sema.table.stores_view_storage(dest_ty)
                    || is_view_like(dest_ty))
            }
        }
    }

    /// True when a value can carry or own storage a returned view may borrow.
    fn value_may_source_view(&self, value: &Value) -> bool {
        self.owns_drop(&value.ty)
            || self.maybe_owns(&value.ty)
            || is_view_like(&value.ty)
            || self.may_carry_view(&value.ty)
            || self.sema.table.stores_view_storage(&value.ty)
            || matches!(value.ty.kind, TyKind::Raw(_))
    }

    /// Retains every initializer-owned place a possible view source can name.
    ///
    /// A view value may go through recorded aliases (`tmp = asView(owned)`), a
    /// conditional, a materialization, or a nested call; each leaf that names
    /// an owning place the initializer would release is moved out instead, so
    /// the global view keeps valid storage. A direct owning place is retained
    /// as a whole, matching how a view-returning call borrows its argument.
    /// Returns `false` when a source shape cannot be traced statically.
    fn retain_view_source_backings(&self, value: &Value, moves: &mut Vec<Place>) -> bool {
        if let Some(place) = self.typed_place(value) {
            for backing in self.resolve_view_backing_aliases(&place) {
                if (self.owns_drop(&backing.ty) || self.maybe_owns(&backing.ty))
                    && !is_view_like(&backing.ty)
                    && self.place_retains_view(&backing)
                    && !moves.contains(&backing)
                {
                    moves.push(backing);
                }
            }
            if (self.owns_drop(&place.ty) || self.maybe_owns(&place.ty))
                && !is_view_like(&place.ty)
                && self.place_retains_view(&place)
                && !moves.contains(&place)
            {
                moves.push(place);
            }
            return true;
        }
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                let then_ok = self.retain_view_source_backings(then_value, moves);
                let else_ok = self.retain_view_source_backings(else_value, moves);
                then_ok && else_ok
            }
            ValueKind::Call { args, receiver, .. } => {
                let mut resolved = true;
                if let Some(receiver) = receiver {
                    if self.value_may_source_view(receiver) {
                        resolved &= self.retain_view_source_backings(receiver, moves);
                    }
                }
                for arg in args {
                    if self.value_may_source_view(arg) {
                        resolved &= self.retain_view_source_backings(arg, moves);
                    }
                }
                resolved
            }
            ValueKind::ClosureCall { callable, args } => {
                let mut resolved = true;
                if self.value_may_source_view(callable) {
                    resolved &= self.retain_view_source_backings(callable, moves);
                }
                for arg in args {
                    if self.value_may_source_view(arg) {
                        resolved &= self.retain_view_source_backings(arg, moves);
                    }
                }
                resolved
            }
            ValueKind::Intrinsic { args, .. } => {
                let mut resolved = true;
                for arg in args {
                    if self.value_may_source_view(arg) {
                        resolved &= self.retain_view_source_backings(arg, moves);
                    }
                }
                resolved
            }
            ValueKind::Member { base, .. } => {
                if self.value_may_source_view(base) {
                    self.retain_view_source_backings(base, moves)
                } else {
                    true
                }
            }
            ValueKind::Index { base, index } => {
                let mut resolved = true;
                if self.value_may_source_view(base) {
                    resolved &= self.retain_view_source_backings(base, moves);
                }
                if self.value_may_source_view(index) {
                    resolved &= self.retain_view_source_backings(index, moves);
                }
                resolved
            }
            ValueKind::Materialize { value: inner, .. }
            | ValueKind::DiscardThen { value: inner, .. }
            | ValueKind::Cast { value: inner, .. }
            | ValueKind::Text { value: inner, .. }
            | ValueKind::Len { value: inner, .. }
            | ValueKind::Unary { operand: inner, .. } => {
                if self.value_may_source_view(inner) {
                    self.retain_view_source_backings(inner, moves)
                } else {
                    true
                }
            }
            ValueKind::Binary { left, right, .. } => {
                let mut resolved = true;
                if self.value_may_source_view(left) {
                    resolved &= self.retain_view_source_backings(left, moves);
                }
                if self.value_may_source_view(right) {
                    resolved &= self.retain_view_source_backings(right, moves);
                }
                resolved
            }
            ValueKind::RawView { pointer, length, .. } => {
                let mut resolved = true;
                if self.value_may_source_view(pointer) {
                    resolved &= self.retain_view_source_backings(pointer, moves);
                }
                if self.value_may_source_view(length) {
                    resolved &= self.retain_view_source_backings(length, moves);
                }
                resolved
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                let mut resolved = true;
                if self.value_may_source_view(source) {
                    resolved &= self.retain_view_source_backings(source, moves);
                }
                if self.value_may_source_view(lo) {
                    resolved &= self.retain_view_source_backings(lo, moves);
                }
                if self.value_may_source_view(hi) {
                    resolved &= self.retain_view_source_backings(hi, moves);
                }
                resolved
            }
            ValueKind::StructLit { fields, .. } => {
                let mut resolved = true;
                for (_, field) in fields {
                    if self.value_may_source_view(field) {
                        resolved &= self.retain_view_source_backings(field, moves);
                    }
                }
                resolved
            }
            ValueKind::ArrayLit { elements, fill } => {
                let mut resolved = true;
                for element in elements {
                    if self.value_may_source_view(element) {
                        resolved &= self.retain_view_source_backings(element, moves);
                    }
                }
                if let Some(fill) = fill {
                    if self.value_may_source_view(fill) {
                        resolved &= self.retain_view_source_backings(fill, moves);
                    }
                }
                resolved
            }
            ValueKind::Str(_)
            | ValueKind::Null
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Aggregate
            | ValueKind::SizeOf(_)
            | ValueKind::OffsetOf { .. }
            | ValueKind::IsNaN(_)
            | ValueKind::Closure { .. }
            | ValueKind::Path(_) => true,
            _ => false,
        }
    }

    /// Keeps every owner an otherwise unresolved view initializer made alive.
    ///
    /// When the selected backing cannot be identified statically, retaining
    /// all generated owners and pending release places from this initializer
    /// preserves the view's storage (a bounded leak) instead of freeing it
    /// into a use-after-free.
    fn retain_all_initializer_view_owners(
        &self,
        release_floor: usize,
        binding_floor: usize,
        moves: &mut Vec<Place>,
    ) {
        for pending in self.pending_releases.iter().skip(release_floor) {
            let place = pending.release.place();
            if !moves.contains(&place) {
                moves.push(place);
            }
        }
        for (id, binding) in self.bindings.iter().enumerate().skip(binding_floor) {
            if !binding.generated {
                continue;
            }
            if !(self.owns_drop(&binding.ty) || self.maybe_owns(&binding.ty)) {
                continue;
            }
            let place = self.binding_place(id);
            if !moves.contains(&place) {
                moves.push(place);
            }
        }
    }

    /// The selected values of a projection chain over struct/array literals
    /// and conditionals, when the constant fields and indices resolve.
    fn resolve_literal_projection_values<'v>(value: &'v Value) -> Vec<&'v Value> {
        match &value.kind {
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => vec![value],
            ValueKind::Member { base, name } => {
                let mut out = Vec::new();
                for base_value in Self::resolve_literal_projection_values(base) {
                    out.extend(Self::select_literal_member(base_value, name));
                }
                out
            }
            ValueKind::Index { base, index } => {
                let Some(index) = Self::constant_index(index) else {
                    return Vec::new();
                };
                let mut out = Vec::new();
                for base_value in Self::resolve_literal_projection_values(base) {
                    out.extend(Self::select_literal_index(base_value, index));
                }
                out
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                let mut out = Self::resolve_literal_projection_values(then_value);
                out.extend(Self::resolve_literal_projection_values(else_value));
                out
            }
            _ => Vec::new(),
        }
    }

    /// Applies one member selection through a literal or conditional.
    fn select_literal_member<'v>(value: &'v Value, name: &str) -> Vec<&'v Value> {
        match &value.kind {
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, field_value)| vec![field_value])
                .unwrap_or_default(),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                let mut out = Self::select_literal_member(then_value, name);
                out.extend(Self::select_literal_member(else_value, name));
                out
            }
            _ => Vec::new(),
        }
    }

    /// Applies one constant element selection through a literal or conditional.
    fn select_literal_index<'v>(value: &'v Value, index: usize) -> Vec<&'v Value> {
        match &value.kind {
            ValueKind::ArrayLit { elements, fill } => elements
                .get(index)
                .or_else(|| fill.as_deref())
                .map(|element| vec![element])
                .unwrap_or_default(),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                let mut out = Self::select_literal_index(then_value, index);
                out.extend(Self::select_literal_index(else_value, index));
                out
            }
            _ => Vec::new(),
        }
    }

    /// The constant index of a literal element selection, when known.
    fn constant_index(value: &Value) -> Option<usize> {
        match value.kind {
            ValueKind::Int(index) if index >= 0 => usize::try_from(index).ok(),
            _ => None,
        }
    }

    /// Materializes every run-time element index in a view destination's
    /// projection chains, recursing through conditionals and aggregates so
    /// each retained second-level slot names the same index temporary the
    /// store read.
    pub(in crate::own) fn materialize_view_projection_indices(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => Value::new(
                ty,
                ValueKind::Conditional {
                    condition,
                    then_value: Box::new(self.materialize_view_projection_indices(*then_value)),
                    else_value: Box::new(self.materialize_view_projection_indices(*else_value)),
                },
            ),
            ValueKind::StructLit { name, fields } => Value::new(
                ty,
                ValueKind::StructLit {
                    name,
                    fields: fields
                        .into_iter()
                        .map(|(field, field_value)| {
                            (field, self.materialize_view_projection_indices(field_value))
                        })
                        .collect(),
                },
            ),
            ValueKind::ArrayLit { elements, fill } => Value::new(
                ty,
                ValueKind::ArrayLit {
                    elements: elements
                        .into_iter()
                        .map(|element| self.materialize_view_projection_indices(element))
                        .collect(),
                    fill: fill.map(|fill| {
                        Box::new(self.materialize_view_projection_indices(*fill))
                    }),
                },
            ),
            ValueKind::Member { base, name } => Value::new(
                ty,
                ValueKind::Member {
                    base: Box::new(self.materialize_view_projection_indices(*base)),
                    name,
                },
            ),
            ValueKind::Index { base, index } => {
                let base = self.materialize_view_projection_indices(*base);
                let index = if matches!(
                    index.kind,
                    ValueKind::Int(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. }
                ) {
                    index
                } else {
                    Box::new(self.materialize_value(*index))
                };
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            other => Value::new(ty, other),
        }
    }

    /// Records the place a value names, resolving each projection's checked
    /// type instead of the expression's widened spelling.
    pub(in crate::own) fn typed_place(&self, value: &Value) -> Option<Place> {
        match &value.kind {
            ValueKind::Place(place) => Some(place.clone()),
            ValueKind::Temp(id) => {
                let ty = self.temps.get(*id as usize).cloned()?;
                Some(Place {
                    base: ir::PlaceBase::Temp(*id),
                    projections: Vec::new(),
                    ty,
                })
            }
            ValueKind::Materialize {
                destination: Some(place),
                ..
            } => Some(place.clone()),
            ValueKind::Materialize {
                temp: Some(id), ..
            } => {
                let ty = self.temps.get(*id as usize).cloned()?;
                Some(Place {
                    base: ir::PlaceBase::Temp(*id),
                    projections: Vec::new(),
                    ty,
                })
            }
            ValueKind::Member { base, name } => {
                if name == "len" && base.ty.is_fixed_array() {
                    return None;
                }
                let mut place = self.typed_place(base)?;
                place.projections.push(ir::Projection::Field(name.clone()));
                place.ty = self.member_type(&place.ty, name);
                Some(place)
            }
            ValueKind::Index { base, index } => {
                let mut place = self.typed_place(base)?;
                let projection = match &index.kind {
                    ValueKind::Int(value) => {
                        ir::Projection::Element(usize::try_from(*value).ok())
                    }
                    ValueKind::Temp(id) => ir::Projection::ElementTemp(*id),
                    ValueKind::Materialize {
                        temp: Some(id), ..
                    } => ir::Projection::ElementTemp(*id),
                    _ => return None,
                };
                place.projections.push(projection);
                place.ty = place.ty.iterated_element();
                Some(place)
            }
            _ => None,
        }
    }

    /// Records how a stored value's view-carrying positions copy other places.
    pub(in crate::own) fn record_view_backing_aliases(&mut self, target: &Place, value: &Value) {
        if !self.retain_view_backings {
            return;
        }
        self.record_view_backing_aliases_at(target.clone(), value);
    }

    /// Recurses one target place and stored value to record alias links.
    fn record_view_backing_aliases_at(&mut self, target: Place, value: &Value) {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.record_view_backing_aliases_at(target.clone(), then_value);
                self.record_view_backing_aliases_at(target, else_value);
                return;
            }
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&target.ty, name);
                for (field, field_value) in fields {
                    let field_ty = declared
                        .iter()
                        .find(|(declared, _)| declared == field)
                        .map(|(_, field_ty)| field_ty.clone())
                        .unwrap_or_else(|| field_value.ty.clone());
                    let mut child = target.clone();
                    child.projections.push(ir::Projection::Field(field.clone()));
                    child.ty = field_ty;
                    self.record_view_backing_aliases_at(child, field_value);
                }
                return;
            }
            ValueKind::ArrayLit { elements, fill } => {
                let element_ty = target.ty.iterated_element();
                for (index, element) in elements.iter().enumerate() {
                    let mut child = target.clone();
                    child
                        .projections
                        .push(ir::Projection::Element(Some(index)));
                    child.ty = element_ty.clone();
                    self.record_view_backing_aliases_at(child, element);
                }
                if let Some(fill) = fill {
                    let extent = match &target.ty.kind {
                        TyKind::Array { extents, .. } => {
                            extents.first().and_then(|extent| *extent)
                        }
                        _ => None,
                    };
                    let remaining = extent.unwrap_or(elements.len() + 1).min(64);
                    for index in elements.len()..remaining {
                        let mut child = target.clone();
                        child
                            .projections
                            .push(ir::Projection::Element(Some(index)));
                        child.ty = element_ty.clone();
                        self.record_view_backing_aliases_at(child, fill);
                    }
                }
                return;
            }
            _ => {}
        }
        if !(self.may_carry_view(&target.ty) || is_view_like(&target.ty)) {
            return;
        }
        let mut selected = Self::resolve_literal_projection_values(value);
        if selected.is_empty() {
            selected.push(value);
        }
        for selected in selected {
            if let ValueKind::Call { callee, args, receiver, .. } = &selected.kind {
                let mut sources: Vec<Place> = Vec::new();
                if let Some(receiver) = receiver {
                    if let Some(source) = self.typed_place(receiver) {
                        sources.push(source);
                    }
                    for arg in args {
                        if let Some(source) = self.typed_place(arg) {
                            sources.push(source);
                        }
                    }
                } else if let Some(index) = self.lowered_lend_source(callee) {
                    if let Some(arg) = args.get(index) {
                        if let Some(source) = self.typed_place(arg) {
                            sources.push(source);
                        }
                    }
                } else {
                    for arg in args {
                        if let Some(source) = self.typed_place(arg) {
                            sources.push(source);
                        }
                    }
                }
                for source in sources {
                    if source != target
                        && !self
                            .view_backing_aliases
                            .contains(&(target.clone(), source.clone()))
                    {
                        self.view_backing_aliases.push((target.clone(), source));
                    }
                }
                continue;
            }
            let Some(source) = self.typed_place(selected) else {
                continue;
            };
            if source == target {
                continue;
            }
            if !self.view_backing_aliases.contains(&(target.clone(), source.clone())) {
                self.view_backing_aliases.push((target.clone(), source));
            }
        }
    }

    /// True when an alias key can name `current`'s projection prefix.
    ///
    /// A stored static element alias also matches a run-time element read at
    /// that position: the call site cannot know which static slot a run-time
    /// index selects, so every matching backing must stay retained.
    fn alias_prefix_matches(current: &[ir::Projection], from: &[ir::Projection]) -> bool {
        if from.len() > current.len() {
            return false;
        }
        from.iter().zip(current.iter()).all(|(from, current)| match (from, current) {
            (ir::Projection::Field(left), ir::Projection::Field(right)) => left == right,
            (ir::Projection::ElementTemp(left), ir::Projection::ElementTemp(right)) => {
                left == right
            }
            (ir::Projection::Element(Some(left)), ir::Projection::Element(Some(right))) => {
                left == right
            }
            (
                ir::Projection::Element(Some(_)),
                ir::Projection::ElementTemp(_) | ir::Projection::Element(None),
            ) => true,
            (
                ir::Projection::Element(None),
                ir::Projection::Element(_) | ir::Projection::ElementTemp(_),
            ) => true,
            _ => false,
        })
    }

    /// Resolves a stored view position through recorded alias links to the
    /// owning places whose storage it borrows.
    fn resolve_view_backing_aliases(&self, place: &Place) -> Vec<Place> {
        let mut pending = vec![place.clone()];
        let mut out: Vec<Place> = Vec::new();
        let mut visited: Vec<Place> = Vec::new();
        let mut steps = 0;
        while let Some(current) = pending.pop() {
            if visited.contains(&current) || steps > 64 {
                continue;
            }
            steps += 1;
            visited.push(current.clone());
            let mut best_len: Option<usize> = None;
            let mut matches: Vec<Place> = Vec::new();
            for (from, to) in &self.view_backing_aliases {
                if from.base != current.base
                    || !Self::alias_prefix_matches(&current.projections, &from.projections)
                {
                    continue;
                }
                let len = from.projections.len();
                if best_len.is_some_and(|best| len < best) {
                    continue;
                }
                let suffix = &current.projections[len..];
                let mut resolved = Place {
                    base: to.base.clone(),
                    projections: to.projections.clone(),
                    ty: if suffix.is_empty() {
                        to.ty.clone()
                    } else {
                        current.ty.clone()
                    },
                };
                resolved.projections.extend_from_slice(suffix);
                if best_len.is_none_or(|best| len > best) {
                    best_len = Some(len);
                    matches.clear();
                }
                if !matches.contains(&resolved) {
                    matches.push(resolved);
                }
            }
            if !matches.is_empty() {
                pending.extend(matches);
                continue;
            }
            // A view aggregate position names the backings of every view
            // element or field under it. Those aliases are recorded one level
            // deeper than the aggregate place itself, so follow the aliases
            // whose projections extend the current place.
            let mut descendants: Vec<Place> = Vec::new();
            for (from, to) in &self.view_backing_aliases {
                if from.base != current.base
                    || from.projections.len() <= current.projections.len()
                    || !Self::alias_descendant_matches(
                        &current.projections,
                        &from.projections,
                    )
                {
                    continue;
                }
                if !descendants.contains(to) {
                    descendants.push(to.clone());
                }
            }
            if !descendants.is_empty() {
                pending.extend(descendants);
                continue;
            }
            out.push(current);
        }
        out
    }

    /// True when `from`'s projection chain extends `current`'s chain with the
    /// same position compatibility [`Self::alias_prefix_matches`] uses.
    fn alias_descendant_matches(current: &[ir::Projection], from: &[ir::Projection]) -> bool {
        if from.len() <= current.len() {
            return false;
        }
        current.iter().zip(from.iter()).all(|(current, from)| match (current, from) {
            (ir::Projection::Field(left), ir::Projection::Field(right)) => left == right,
            (ir::Projection::ElementTemp(left), ir::Projection::ElementTemp(right)) => {
                left == right
            }
            (ir::Projection::Element(Some(left)), ir::Projection::Element(Some(right))) => {
                left == right
            }
            (
                ir::Projection::Element(Some(_)),
                ir::Projection::ElementTemp(_) | ir::Projection::Element(None),
            ) => true,
            (
                ir::Projection::Element(None),
                ir::Projection::Element(_) | ir::Projection::ElementTemp(_),
            ) => true,
            _ => false,
        })
    }

    /// True when a resolved place is a position under an owner the initializer
    /// releases, so the view destination must move it out before cleanup.
    fn place_retains_view(&self, place: &Place) -> bool {
        match &place.base {
            ir::PlaceBase::Temp(id) => self
                .temps
                .get(*id as usize)
                .is_some_and(|ty| self.has_pending_release(*id, ty)),
            ir::PlaceBase::Local(name) => self
                .bindings
                .iter()
                .any(|binding| binding.ir_name == *name && binding.generated),
            _ => false,
        }
    }

    /// Records an owning backing place retained by a view destination.
    fn retain_view_place(&self, place: Place, value: &Value, moves: &mut Vec<Place>) {
        let mut root = value;
        loop {
            match &root.kind {
                ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => root = base,
                _ => break,
            }
        }
        let retained = match &place.base {
            ir::PlaceBase::Temp(id) => self.has_pending_release(*id, &root.ty),
            ir::PlaceBase::Local(name) => self
                .bindings
                .iter()
                .any(|binding| binding.ir_name == *name && binding.generated),
            _ => false,
        };
        if retained && !moves.contains(&place) {
            moves.push(place);
        }
    }

    /// Collects projection positions of fresh owned roots that a view
    /// destination retains for the program's lifetime.
    ///
    /// Each selected owning position is emptied after the global store, so
    /// the root's release frees the other fields while the view's backing
    /// storage stays allocated.
    fn collect_view_retention_moves(&self, value: &Value, moves: &mut Vec<Place>) {
        self.collect_view_retention_moves_chain(value, moves, false);
    }

    /// Collects selected projection positions along one chain, recording only
    /// the outermost selected projection so an owner's aggregate prefix is not
    /// also emptied after its selected field has been moved out.
    fn collect_view_retention_moves_chain(
        &self,
        value: &Value,
        moves: &mut Vec<Place>,
        ancestor: bool,
    ) {
        match &value.kind {
            ValueKind::Member { base, .. } => {
                if !ancestor {
                    self.record_view_retention_place(value, moves);
                }
                self.collect_view_retention_moves_chain(base, moves, true);
                return;
            }
            ValueKind::Index { base, index } => {
                if !ancestor {
                    self.record_view_retention_place(value, moves);
                }
                self.collect_view_retention_moves_chain(base, moves, true);
                self.collect_view_retention_moves_chain(index, moves, false);
                return;
            }
            _ => {}
        }
        for child in crate::ir::concrete::value_children(value) {
            self.collect_view_retention_moves_chain(child, moves, false);
        }
    }

    /// Records the full projection place under `value` when its root is an
    /// owner the initializer releases and the selected position owns storage.
    fn record_view_retention_place(&self, value: &Value, moves: &mut Vec<Place>) {
        if !(self.owns_drop(&value.ty) || self.maybe_owns(&value.ty)) {
            return;
        }
        let Some(place) = self.value_place(value) else {
            return;
        };
        if place.projections.is_empty() || moves.contains(&place) {
            return;
        }
        let mut root = value;
        loop {
            match &root.kind {
                ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => root = base,
                _ => break,
            }
        }
        let retained = match &place.base {
            ir::PlaceBase::Temp(id) => self.has_pending_release(*id, &root.ty),
            ir::PlaceBase::Local(name) => self
                .bindings
                .iter()
                .any(|binding| binding.ir_name == *name && binding.generated),
            _ => false,
        };
        if retained {
            moves.push(place);
        }
    }

    /// True when an initializer call passes a projection of an owned call
    /// result to a `take` parameter, so the root's remaining fields must
    /// release at the end of the expression.
    fn initializer_has_take_projection(&self, expr: &Expr) -> bool {
        if let ExprKind::Call { callee, args, .. } = &expr.kind {
            let modes = self.call_parameter_modes(callee);
            let offset = usize::from(
                self.is_dot_call(callee) && self.callee_field_type(callee).is_none(),
            );
            if args.iter().enumerate().any(|(index, arg)| {
                modes
                    .as_ref()
                    .and_then(|modes| modes.get(index + offset))
                    .is_some_and(|mode| *mode == Mode::Take)
                    && matches!(arg.value.kind, ExprKind::Member { .. } | ExprKind::Index { .. })
            }) {
                return true;
            }
        }
        let mut found = false;
        crate::own::sequencing::for_each_child(expr, |child| {
            if !found && self.initializer_has_take_projection(child) {
                found = true;
            }
        });
        found
    }

    /// Orders the module's initializer entries the way the emitter's
    /// dependency walk does: a binding that reads a later-declared binding
    /// runs after it, with declaration order breaking ties and a legal
    /// `const`-only cycle falling back to the remaining declaration order.
    fn order_initializer_entries(
        &self,
        entries: Vec<(String, &'a Expr, Ty)>,
    ) -> Vec<(String, &'a Expr, Ty)> {
        let module = self.module;
        if entries.len() < 2 {
            return entries;
        }
        let index: std::collections::BTreeMap<&str, usize> = entries
            .iter()
            .enumerate()
            .map(|(position, (name, _, _))| (name.as_str(), position))
            .collect();
        let mut reads: Vec<std::collections::BTreeSet<usize>> =
            vec![std::collections::BTreeSet::new(); entries.len()];
        for (position, (_, value, _)) in entries.iter().enumerate() {
            for (read_module, name) in crate::init_graph::global_reads(self.loaded, module, value) {
                if read_module != module.name {
                    continue;
                }
                if let Some(&source) = index.get(name.as_str()) {
                    if source != position {
                        reads[position].insert(source);
                    }
                }
            }
        }
        let mut done = vec![false; entries.len()];
        let mut remaining: Vec<Option<(String, &'a Expr, Ty)>> =
            entries.into_iter().map(Some).collect();
        let mut order = Vec::with_capacity(remaining.len());
        for _ in 0..remaining.len() {
            let pick = (0..remaining.len())
                .filter(|position| !done[*position])
                .find(|position| reads[*position].iter().all(|source| done[*source]))
                .or_else(|| (0..remaining.len()).find(|position| !done[*position]))
                .expect("an unfinished entry is either ready or part of a cycle");
            done[pick] = true;
            order.push(remaining[pick].take().expect("each entry is taken once"));
        }
        order
    }

}

/// True when an initializer expression contains a runtime-checked operation.
pub(super) fn expr_has_runtime_check(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Index { .. } => true,
        ExprKind::Binary {
            op: BinaryOp::Div | BinaryOp::Rem,
            ..
        } => true,
        ExprKind::Cast { .. } | ExprKind::RawCast { .. } => true,
        ExprKind::Unary { operand, .. } | ExprKind::Unsafe(operand) => {
            expr_has_runtime_check(operand)
        }
        ExprKind::Binary { left, right, .. } => {
            expr_has_runtime_check(left) || expr_has_runtime_check(right)
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            expr_has_runtime_check(condition)
                || expr_has_runtime_check(then_value)
                || expr_has_runtime_check(else_value)
        }
        ExprKind::Member { base, .. } => expr_has_runtime_check(base),
        ExprKind::Call { callee, args, .. } => {
            expr_has_runtime_check(callee)
                || args.iter().any(|arg| expr_has_runtime_check(&arg.value))
        }
        ExprKind::StructLiteral { fields, .. } => {
            fields.iter().any(|field| expr_has_runtime_check(&field.value))
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().any(expr_has_runtime_check)
                || fill.as_deref().is_some_and(expr_has_runtime_check)
        }
        ExprKind::IntrinsicCall { args, .. } => args.iter().any(|arg| match arg {
            IntrinsicArg::Expr(inner) => expr_has_runtime_check(inner),
            IntrinsicArg::Type(_) => false,
        }),
        ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
            TemplatePiece::Placeholder(inner) => expr_has_runtime_check(inner),
            TemplatePiece::Literal(_) => false,
        }),
        _ => false,
    }
}

/// True when an initializer expression may run a user-visible effect.
pub(super) fn expr_may_have_effect(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Call { .. } => true,
        ExprKind::IntrinsicCall { .. } => true,
        ExprKind::Lambda { .. } => false,
        ExprKind::Unary { op, operand } => {
            op.is_update() || expr_may_have_effect(operand)
        }
        ExprKind::Cast { value, .. }
        | ExprKind::RawCast { value, .. }
        | ExprKind::Unsafe(value) => expr_may_have_effect(value),
        ExprKind::Binary { left, right, .. } => {
            expr_may_have_effect(left) || expr_may_have_effect(right)
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            expr_may_have_effect(condition)
                || expr_may_have_effect(then_value)
                || expr_may_have_effect(else_value)
        }
        ExprKind::Member { base, .. } => expr_may_have_effect(base),
        ExprKind::Index { base, index } => {
            expr_may_have_effect(base) || expr_may_have_effect(index)
        }
        ExprKind::StructLiteral { fields, .. } => {
            fields.iter().any(|field| expr_may_have_effect(&field.value))
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().any(expr_may_have_effect)
                || fill.as_deref().is_some_and(expr_may_have_effect)
        }
        ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
            TemplatePiece::Placeholder(inner) => expr_may_have_effect(inner),
            TemplatePiece::Literal(_) => false,
        }),
        _ => false,
    }
}
