//! Arm-fill, literal-store and residual ownership checks, hoisting and literal source consumption.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// True when any reachable arm of a conditional owns storage to fill.
    ///
    /// A place-rooted arm stays an inline read; every other arm — a fresh call
    /// result, a literal, or a nested conditional of either — needs its own
    /// evaluated temporary.
    pub(in crate::own) fn conditional_needs_arm_fill(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.arm_needs_fill(then_value) || self.arm_needs_fill(else_value),
            _ => false,
        }
    }

    /// True when one conditional arm needs an evaluated temporary.
    ///
    /// The chain walks to the arm's root: a place-rooted arm stays inline, a
    /// temporary or an already-filled value needs no second owner, and any
    /// other root needs a fill exactly when it owns storage to release — a
    /// duplicable root (such as a struct of scalars) owns nothing.
    pub(super) fn arm_needs_fill(&self, value: &Value) -> bool {
        if self.projects_from_place(value) || pending_marker_id(value).is_some() {
            return false;
        }
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.arm_needs_fill(base)
            }
            ValueKind::Conditional { .. } => self.conditional_needs_arm_fill(value),
            ValueKind::Temp(_) => false,
            _ => !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty),
        }
    }

    /// True when a conditional has an arm that projects out of an ownerless
    /// root.
    ///
    /// The arm's value is a selected member or element, so binding the arm
    /// value alone would copy the selected part and leave the root's other
    /// owning fields unowned. Such an arm binds its root instead.
    pub(in crate::own) fn conditional_has_ownerless_projection_arm(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.arm_has_ownerless_projection(then_value)
                    || self.arm_has_ownerless_projection(else_value)
            }
            _ => false,
        }
    }

    /// True when one conditional arm projects out of an ownerless root.
    pub(super) fn arm_has_ownerless_projection(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                !self.projects_from_place(value)
            }
            ValueKind::Conditional { .. } => self.conditional_has_ownerless_projection_arm(value),
            _ => false,
        }
    }

    /// True when a literal read through a projection has no C initializer form.
    ///
    /// A fixed-array field must be a brace list, and a nested row must be one
    /// too: a call writes through its hidden fixed-array destination, and a
    /// conditional or a projection has no array value. A view-array field
    /// whose elements only need the binding store is left to the eager view
    /// machinery, so its existing adoption is unchanged.
    pub(super) fn literal_read_needs_stores(&self, value: &Value) -> bool {
        if let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        {
            // Any arm that needs the store form selects it for the whole
            // conditional, including a mixed place/literal arm.
            return self.literal_read_needs_stores(then_value)
                || self.literal_read_needs_stores(else_value);
        }
        let ValueKind::StructLit { fields, .. } = &value.kind else {
            return false;
        };
        fields
            .iter()
            .any(|(_, field)| self.literal_field_read_needs_stores(field))
    }

    /// True when one field of a read literal has no C initializer form.
    pub(super) fn literal_field_read_needs_stores(&self, field: &Value) -> bool {
        if field.ty.is_fixed_array() {
            let ValueKind::ArrayLit { elements, fill } = &field.kind else {
                return true;
            };
            let element_ty = field.ty.iterated_element();
            let needs = |inner: &Value| {
                self.array_element_read_needs_stores(inner, &element_ty)
            };
            return elements.iter().any(needs) || fill.as_deref().is_some_and(needs);
        }
        self.literal_read_needs_stores(field)
    }

    /// True when one array element has no C initializer form.
    pub(super) fn array_element_read_needs_stores(&self, element: &Value, element_ty: &Ty) -> bool {
        if element_ty.is_fixed_array() {
            return !matches!(element.kind, ValueKind::ArrayLit { .. })
                || self.array_literal_read_needs_stores(element);
        }
        // A view-array element that widens a fresh owned source has no C
        // initializer form: its storage must outlive the view, so the literal
        // root is stored and owns the source until the view destination
        // retains it.
        if is_view_like(element_ty) && self.view_element_needs_binding(element) {
            return true;
        }
        self.literal_read_needs_stores(element)
    }

    /// True when a nested array literal has a row no brace list can spell.
    pub(super) fn array_literal_read_needs_stores(&self, value: &Value) -> bool {
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return false;
        };
        let element_ty = value.ty.iterated_element();
        let needs =
            |inner: &Value| self.array_element_read_needs_stores(inner, &element_ty);
        elements.iter().any(needs) || fill.as_deref().is_some_and(needs)
    }

    /// True when a literal holds a field only a store can fill.
    ///
    /// A fixed array has no C initializer form unless the field is itself a
    /// brace list: a conditional, a call that writes through the hidden
    /// fixed-array destination, and a projection of storage with no C lvalue
    /// each need a statement. A view-array field additionally needs the
    /// element-wise store when an element reads fresh storage, because a brace
    /// list would carry the owned source where the view belongs and the fresh
    /// root would have no owner. A nested literal recurses, so a literal inside
    /// an array element or a nested struct counts too.
    pub(in crate::own) fn literal_fields_need_stores(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::StructLit { name, fields } => {
                // A C compound literal evaluates its entries in declaration
                // order; a source order that differs needs the statement
                // store so the side-effecting fields keep their written order.
                if self.struct_literal_order_differs(name, fields) {
                    return true;
                }
                fields
                    .iter()
                    .any(|(_, field)| self.literal_field_needs_stores(field))
            }
            ValueKind::ArrayLit { .. } => self.array_literal_needs_stores(value),
            _ => false,
        }
    }

    /// True when a literal writes its fields in a non-declaration order.
    ///
    /// Only the written fields are compared; an omitted field has no
    /// evaluation, so its declaration position does not matter.
    pub(super) fn struct_literal_order_differs(&self, name: &str, fields: &[(String, Value)]) -> bool {
        let Some(declared) = self.sema.table.struct_fields(name) else {
            return false;
        };
        let written: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
        let declared_written: Vec<&str> = declared
            .iter()
            .map(|(field, _)| field.as_str())
            .filter(|field| written.contains(field))
            .collect();
        written != declared_written
    }

    /// True when an array literal has an element no C brace list can spell.
    ///
    /// The element position decides the form: a row of a nested array must
    /// itself be a brace list, because C has no array value to place in an
    /// initializer, while a view element widens through the element store and
    /// a scalar or struct element keeps its brace-list form. A fill covers
    /// every remaining element, so it is judged at its own position too.
    pub(super) fn array_literal_needs_stores(&self, value: &Value) -> bool {
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return false;
        };
        let element_ty = value.ty.iterated_element();
        let needs = |inner: &Value| self.array_element_needs_stores(inner, &element_ty);
        elements.iter().any(needs) || fill.as_deref().is_some_and(needs)
    }

    /// True when one array element has no C initializer form.
    ///
    /// A nested row is valid only as a brace list: a call writes through its
    /// hidden fixed-array destination, and a conditional or a projection has
    /// no array value. A view element takes the existing binding rule, and
    /// every other element keeps the literal's own per-field judgment.
    pub(super) fn array_element_needs_stores(&self, element: &Value, element_ty: &Ty) -> bool {
        if element_ty.is_fixed_array() {
            return !matches!(element.kind, ValueKind::ArrayLit { .. })
                || self.array_literal_needs_stores(element);
        }
        if is_view_like(element_ty) {
            return self.view_element_needs_binding(element);
        }
        self.literal_fields_need_stores(element)
    }

    /// True when one literal field only a store can fill.
    ///
    /// A view-array field fills element-wise exactly when one of its elements
    /// needs the binding store — an element that widens an owned handle, a
    /// member read that is not already a view, or an owned source. A field
    /// whose elements are complete views keeps the element-wise deferred
    /// route, because the view binder owns its element roots.
    pub(super) fn literal_field_needs_stores(&self, field: &Value) -> bool {
        if field.ty.is_fixed_array() {
            // A fixed-array value that is not a brace list — a call that
            // writes through the hidden destination, for example — always
            // needs the store.
            if !matches!(field.kind, ValueKind::ArrayLit { .. }) {
                return true;
            }
            return self.array_literal_needs_stores(field);
        }
        // An owned field read through a raw pointer keeps the pointee's
        // storage. A C compound literal copies the pointer value and cannot
        // empty the pointee, so the literal must fill field by field and let
        // the store perform the move.
        if (!self.sema.table.duplicable(&field.ty) || self.maybe_owns(&field.ty))
            && self.value_reads_raw_deref(field)
        {
            return true;
        }
        self.literal_fields_need_stores(field)
    }

    /// True when a value reads storage through a raw dereference.
    ///
    /// The dereference may be wrapped in a member or element projection; only
    /// the root read matters, because the store moves the selected subobject.
    pub(super) fn value_reads_raw_deref(&self, value: &Value) -> bool {
        if let Some(fill) = self.pending_fill_at(value) {
            return self.value_reads_raw_deref(&fill.value);
        }
        match &value.kind {
            ValueKind::Unary {
                op: crate::ast::UnaryOp::Deref,
                ..
            } => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.value_reads_raw_deref(base)
            }
            ValueKind::Cast { value, .. } => self.value_reads_raw_deref(value),
            _ => false,
        }
    }

    /// True when a view element of a view array has no complete C value of the
    /// view type.
    ///
    /// An element that reads a view slot of a view-typed base is already a
    /// complete view value, and a constant renders as one. Every other member
    /// or element must widen an owned handle through the store, and an owned
    /// source needs the store for the same reason, so both take the
    /// element-wise store form instead of the brace list.
    pub(super) fn view_element_needs_binding(&self, element: &Value) -> bool {
        if is_view(&element.ty) {
            return match &element.kind {
                ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                    !(is_view(&base.ty) || is_view_like(&base.ty))
                }
                _ => false,
            };
        }
        !self.sema.table.duplicable(&element.ty) || self.maybe_owns(&element.ty)
    }

    /// True when a conditional arm's ownerless projection root still owns
    /// storage the projection does not take.
    ///
    /// Binding a fresh root is only needed to release its un-moved fields. A
    /// root whose only owning field is the projected member releases nothing
    /// once that member moves, so it keeps its inline copy and the call result
    /// stays a single rendered expression. A struct literal that owns anything
    /// is always bound: building it moves its fields in, and an inline copy
    /// would leave them in the variables they came from. A nested conditional
    /// recurses into its own arms.
    pub(in crate::own) fn conditional_projection_root_owns_residual(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.conditional_projection_root_owns_residual(then_value)
                    || self.conditional_projection_root_owns_residual(else_value)
            }
            ValueKind::Member { base, name } => self.member_root_owns_residual(base, name),
            ValueKind::Index { .. } => true,
            _ => false,
        }
    }

    /// True when the base under a member projection is a struct literal that
    /// owns, or owns a field other than the selected one.
    ///
    /// A type that mentions a generic parameter counts as one that owns: the
    /// release of an instance that does not is a no-op.
    pub(super) fn member_root_owns_residual(&self, base: &Value, selected: &str) -> bool {
        match &base.kind {
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                self.conditional_projection_root_owns_residual(base)
            }
            _ => {
                let root_ty = &base.ty;
                let owns = |ty: &Ty| !self.sema.table.duplicable(ty) || self.maybe_owns(ty);
                if !owns(root_ty) {
                    return false;
                }
                if matches!(base.kind, ValueKind::StructLit { .. }) {
                    return true;
                }
                let TyKind::Struct(struct_name, args) = &root_ty.kind else {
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
                    field_name != selected && owns(&crate::types::substitute_instance(field_ty, params, args))
                })
            }
        }
    }

    /// Evaluates a conditional lend argument's ownerless arms at its position.
    ///
    /// The condition is evaluated once into a temporary; each ownerless arm
    /// runs inside a branch only its own path reaches, filling a registered
    /// temporary the statement's release frees. Place-rooted arms stay inline
    /// reads, and the argument expression selects between the filled
    /// temporaries and the places — so the argument keeps its position in the
    /// left-to-right evaluation order and every argument ABI sees plain places
    /// and a select of places.
    pub(in crate::own) fn hoist_ownerless_conditional_arms(&mut self, value: Value) -> Value {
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
                let then_value = self.hoist_ownerless_arm(*then_value);
                self.terminate(Terminator::Goto(join));
                self.switch_to(else_block);
                let else_value = self.hoist_ownerless_arm(*else_value);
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

    /// Evaluates one conditional arm at its own branch position.
    ///
    /// A place-rooted arm stays an inline read; a nested conditional recurses
    /// into its own branch; a projection arm binds its own root, so a selected
    /// member read does not release alone while the root's other fields keep
    /// their storage; every other arm fills a registered temporary whose
    /// release the statement's cleanup runs.
    pub(super) fn hoist_ownerless_arm(&mut self, value: Value) -> Value {
        if self.projects_from_place(&value) {
            if self.defer_move_outs == 0 && Self::value_needs_effect_split(&value) {
                return self.settle_branch_expression(value, true, true);
            }
            return value;
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.hoist_ownerless_arm(*base);
                return Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                );
            }
            ValueKind::Index { base, index } => {
                let base = self.hoist_ownerless_arm(*base);
                return Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                );
            }
            ValueKind::Conditional { .. } => {
                return self.hoist_ownerless_conditional_arms(value);
            }
            ValueKind::Temp(id) => {
                if !self.has_pending_release(id, &value.ty) {
                    self.register_pending_release(id, &value.ty);
                }
                return value;
            }
            _ => {}
        }
        // A literal's owning field sources were left in place while the
        // conditionally evaluated arm was lowered (a skipped arm must not move
        // them), so binding the literal here moves them on its own path: the
        // literal holds the only reference and its release empties the sources
        // exactly once. A brace-list copy would leave the source and the
        // literal both owning the same storage.
        let value = if matches!(
            value.kind,
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. }
        ) {
            let value = self.consume_literal_sources(value);
            self.settle_branch_expression(value, false, true)
        } else {
            value
        };
        let ty = self.materialized_ty(&value);
        let filled = self.materialize_value(value);
        if let ValueKind::Temp(id) = filled.kind {
            self.mark_destination_temp(id);
            self.register_pending_release(id, &ty);
        }
        filled
    }

    /// Moves a literal's owning field sources into the literal itself.
    ///
    /// The field sources of a conditionally evaluated literal stay in place
    /// while its arm is lowered, because a skipped arm must not move them.
    /// Binding the literal as an owner must therefore move them first: each
    /// owned source travels through an adopting temporary the field store
    /// empties, so the literal holds the only reference to the moved value.
    /// An aggregate field is traversed first, so a place reached inside a
    /// nested literal or an array element is moved at its own depth.
    pub(super) fn consume_literal_sources(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::StructLit { name, fields } => {
                let fields = fields
                    .into_iter()
                    .map(|(name, field)| (name, self.consume_aggregate_source(field)))
                    .collect();
                Value::new(value.ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let elements = elements
                    .into_iter()
                    .map(|element| self.consume_aggregate_source(element))
                    .collect();
                Value::new(value.ty, ValueKind::ArrayLit { elements, fill })
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Moves one aggregate field's or element's own place sources.
    ///
    /// A nested aggregate recurses so its own leaves move; every other value
    /// moves through [`Self::consume_place`], which empties a named place and
    /// passes through a value that owns nothing or names no storage.
    pub(super) fn consume_aggregate_source(&mut self, value: Value) -> Value {
        let value = self.consume_literal_sources(value);
        self.consume_place(value)
    }

    /// True when a value may hand back storage one of its arguments owns.
    ///
    /// A receiver-less call reborrows an owned argument when the callee can
    /// return a lend of it, so the result aliases storage the argument's owner
    /// already releases. The check follows a conditional's arms because either
    /// arm may be the lender; a func-typed field carries no declared lend
    /// parameter and is never consulted.
    pub(super) fn value_may_lend(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Call {
                callee,
                args,
                receiver,
                ..
            } if receiver.is_none() => self.lowered_lend_source(callee).is_some_and(|index| {
                args.get(index)
                    .is_some_and(|arg| self.owns_drop(&arg.ty) || self.maybe_owns(&arg.ty))
            }),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.value_may_lend(then_value) || self.value_may_lend(else_value),
            _ => false,
        }
    }
}
