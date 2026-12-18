//! Guarded view argument binding and initializer literals.


use clc_front::backend::ir::{
    Place, PlaceBase, Value, ValueKind,
};
use clc_front::backend::types::{Ty, TyKind};

use super::super::function::ArrayTarget;
use super::super::types::{
    declarator,
    is_struct_view,
};
use super::super::Emitter;

use super::{ViewSelect};
use super::init_helpers::{is_init_read, rebuilt};

impl<'a> Emitter<'a> {
    /// Binds a fresh nullable owned source whose view store needs the guard.
    ///
    /// The guard reads its source twice, so a source that is not a place-rooted
    /// read — a call result or a conditional over one — binds into an init
    /// local first and the guard reads the local. The view destination retains
    /// the bound storage exactly as it retains one written directly. A
    /// place-rooted, non-nullable, or non-`String` source keeps its form.
    pub(super) fn bind_guarded_view_source(&mut self, value: &Value, view: &Ty) -> Value {
        let fresh = match &value.kind {
            ValueKind::Conditional { .. } => self.conditional_arms_need_guard_binding(value),
            _ => {
                self.needs_view_guard(&self.resolved_value_ty(value), view)
                    && !self.reads_stable_storage(value)
            }
        };
        if !fresh {
            return value.clone();
        }
        let zero = self.empty_state(&value.ty);
        let (_, mut local) = self.materialize_init_local(value, None, &zero);
        // A conditional whose arm carries the nullness can hide it behind the
        // sibling arm's matching type; the bound local stands for a value that
        // can be null, so the store's guard has to fire.
        if value.selects_null() {
            local.ty.nullable = true;
        }
        local
    }

    /// The declared parameter types of a call's callee, when the emitter can
    /// name them.
    ///
    /// A user or `ffi` function keeps its declared signature; a call through a
    /// func value takes the parameter types from the value's own signature.
    /// Every other callee yields `None`, and its arguments keep their form.
    pub(super) fn call_expected_types(&self, callee: &str, receiver: Option<&Value>) -> Option<Vec<Ty>> {
        if let Some(types) = self.callee_param_types(callee) {
            return Some(types);
        }
        let ty = self.callee_func_type(callee, receiver)?;
        let TyKind::Func(signature) = &ty.kind else {
            return None;
        };
        Some(signature.params.iter().map(|param| param.ty.clone()).collect())
    }

    /// True when an owned `String` argument widens to a text view formal.
    ///
    /// The callee then receives a view, not the String, so the caller still
    /// owns the storage even when the parameter is marked `take`.
    pub(super) fn widens_owned_text(&self, arg: &Value, formal: &Ty) -> bool {
        matches!(&self.resolved_value_ty(arg).kind, TyKind::Handle(name) if name == "String")
            && matches!(self.substitute(formal).kind, TyKind::Str | TyKind::StaticStr)
    }

    /// True when an argument's widening at `expected` needs a bound source.
    ///
    /// The widening tests its source and selects the parameter's empty view
    /// for a null one, so an argument that reads a fresh value and can select
    /// null binds to a local that the guard reads twice. A stable source, a
    /// non-view parameter, and a source that cannot select null keep their
    /// form.
    pub(super) fn nullable_view_argument_needs_binding(&self, arg: &Value, expected: &Ty) -> bool {
        is_struct_view(&self.substitute(expected))
            && arg.selects_null()
            && !self.reads_stable_storage(arg)
    }

    /// Binds an argument whose view widening needs a guard.
    ///
    /// The bound local is the argument's source, and the view destination
    /// retains it exactly as it retains one written directly: the storage the
    /// view points into lives as long as the program.
    pub(super) fn bind_nullable_view_argument(&mut self, arg: &Value, guard: Option<&str>) -> Value {
        let zero = self.empty_state(&arg.ty);
        let (_, mut local) = self.materialize_init_local(arg, guard, &zero);
        // A conditional whose arm carries the nullness can hide it behind the
        // sibling arm's matching type; the bound local stands for a value that
        // can be null.
        if arg.selects_null() {
            local.ty.nullable = true;
        }
        local
    }

    /// True when a conditional's view store needs the guard on an arm that
    /// cannot spell it.
    ///
    /// The guard reads its source twice, so an arm that reads a fresh value
    /// and can select null — a call result, a field of one, or a nested
    /// conditional over either — binds with the whole conditional into an init
    /// local first. A null, stable, or non-null arm renders its own guard or
    /// its plain widening.
    pub(super) fn conditional_arms_need_guard_binding(&self, value: &Value) -> bool {
        let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        else {
            return false;
        };
        self.conditional_arm_needs_guard_binding(then_value)
            || self.conditional_arm_needs_guard_binding(else_value)
    }

    /// True when one conditional arm needs the view guard but reads a fresh
    /// value.
    pub(super) fn conditional_arm_needs_guard_binding(&self, value: &Value) -> bool {
        if matches!(value.kind, ValueKind::Null) || self.carries_null_shape(value) {
            return false;
        }
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            return self.conditional_arms_need_guard_binding(value);
        }
        // The arm's own type is the owned handle the widening wraps, and the
        // arm can select null: the guard has to read a bound place.
        matches!(
            &self.substitute(&value.ty).kind,
            TyKind::Handle(name) if name == "String"
        ) && value.selects_null()
            && !self.reads_stable_storage(value)
    }

    /// Stores a walked value into a fresh init local and returns the local's
    /// name and its read value.
    ///
    /// The caller walks the value first, so every bind and operand store is
    /// already in source order. With a guard, the store runs only when the
    /// guard holds — a nested condition or a run-time index is evaluated only
    /// on the path that reaches it — and the local starts at `zero` so reads
    /// on the untaken path stay defined. A fixed-array call result has no C
    /// expression form, so the local is the call's hidden destination: it
    /// starts at the empty state and the call writes into it, with the call's
    /// own argument guards inside the same guard.
    pub(super) fn materialize_init_local(
        &mut self,
        value: &Value,
        guard: Option<&str>,
        zero: &str,
    ) -> (String, Value) {
        let name = self.next_init_local();
        self.init_local_occurrences.insert(name.clone(), value.occurrence);
        if matches!(
            &value.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
        ) {
            self.init_call_locals.insert(name.clone());
        }
        if self.substitute(&value.ty).is_fixed_array()
            && matches!(
                value.kind,
                ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
            )
        {
            let empty = self.empty_state(&value.ty);
            self.push(&format!(
                "    {} = {empty};",
                declarator(&value.ty, &name, self.types)
            ));
            let call = self.destination_call(value, &name);
            match guard {
                Some(enclosing) => {
                    // The walk left the guarded argument guards to this store,
                    // so they run only on the path that reaches the call.
                    self.push(&format!("    if ({enclosing}) {{"));
                    self.emit_guards(value);
                    self.push(&format!("        {call};"));
                    self.push("    }");
                }
                None => {
                    self.push(&format!("    {call};"));
                }
            }
        } else if self.substitute(&value.ty).is_fixed_array() {
            // A fixed-array value has no C assignment form: a brace list or
            // an arm-selected array cannot be assigned to the local. Declare
            // it zeroed and fill it element-wise at the value's own position,
            // so a later field's fill cannot hoist above its effects.
            let empty = self.empty_state(&value.ty);
            self.push(&format!(
                "    {} = {empty};",
                declarator(&value.ty, &name, self.types)
            ));
            let target = ArrayTarget::object(&name);
            let outer = self.bind_init_store(value);
            match guard {
                Some(enclosing) => {
                    self.push(&format!("    if ({enclosing}) {{"));
                    self.emit_fixed_array_assign_to(&target, &value.ty, value, false, false);
                    self.push("    }");
                }
                None => {
                    self.emit_fixed_array_assign_to(&target, &value.ty, value, false, false);
                }
            }
            self.init_store = outer;
        } else {
            match guard {
                Some(enclosing) => {
                    self.push(&format!(
                        "    {} = {zero};",
                        declarator(&value.ty, &name, self.types)
                    ));
                    // The operand's own guards ride the guarded assignment, so a
                    // bounds or division check runs only on the path that reaches
                    // the operand.
                    let rendered = self.guarded_value(value);
                    self.push(&format!("    if ({enclosing}) {{ {name} = {rendered}; }}"));
                }
                None => {
                    // The walk emitted the value's guards where its operands
                    // are evaluated, so the store only reads them.
                    let rendered = self.value(value);
                    self.push(&format!(
                        "    {} = {rendered};",
                        declarator(&value.ty, &name, self.types)
                    ));
                }
            }
        }
        if !self.init_retain_owners && !self.init_skip_owner_binding && self.init_takes_over(value) {
            // The local holds an owned value, so the release pass frees it at
            // the init function's end; a view destination retains it, and a
            // consumed argument's subtree records nothing.
            self.register_init_owner(name.clone(), value.ty.clone());
        }
        // The local holds the value of the expression it was bound from.
        let read = rebuilt(
            value,
            ValueKind::Place(Place {
                base: PlaceBase::Local(name.clone()),
                projections: Vec::new(),
                ty: value.ty.clone(),
            }),
        );
        (name, read)
    }

    /// Binds an owned conditional into an init local under `guard`, moving
    /// the chosen arm in.
    ///
    /// Each arm stores its value into the local on its own path and empties
    /// the init local it read, so only the local owns the chosen value
    /// (#329); a C selection would copy the arm's handle and leave both
    /// owning it.
    pub(super) fn materialize_init_moved_conditional(&mut self, value: &Value, guard: &str, zero: &str) -> Value {
        let name = self.next_init_local();
        self.init_local_occurrences.insert(name.clone(), value.occurrence);
        self.push(&format!(
            "    {} = {zero};",
            declarator(&value.ty, &name, self.types)
        ));
        self.push(&format!("    if ({guard}) {{"));
        if let ValueKind::Conditional { .. } = &value.kind {
            self.emit_init_moved_arm(&name, &value.ty, value);
        }
        self.push("    }");
        if !self.init_retain_owners && !self.init_skip_owner_binding {
            self.register_init_owner(name.clone(), value.ty.clone());
        }
        rebuilt(
            value,
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                projections: Vec::new(),
                ty: value.ty.clone(),
            }),
        )
    }

    /// Moves `arm` into the init local `name`: a nested conditional on the
    /// path of each of its arms, a read of an init local by emptying it, a
    /// literal by emptying each owned field that reads one, at any depth.
    pub(super) fn emit_init_moved_arm(&mut self, name: &str, ty: &Ty, arm: &Value) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            let condition_c = self.guarded_value(condition);
            self.push(&format!("        if ({condition_c}) {{"));
            self.emit_init_moved_arm(name, ty, then_value);
            self.push("        } else {");
            self.emit_init_moved_arm(name, ty, else_value);
            self.push("        }");
            return;
        }
        let arm_c = self.guarded_value(arm);
        self.push(&format!("            {name} = {arm_c};"));
        if is_init_read(arm) {
            if self.init_empties(arm) {
                self.emit_move_zero(&arm_c, ty);
            }
        } else {
            self.emit_init_moved_fields(arm);
        }
    }

    /// True when choosing an arm of `value` moves storage that must be
    /// emptied: an arm, at any depth of conditionals, reads storage or is a
    /// literal one of whose owned fields does.
    pub(super) fn init_arm_moves(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.init_arm_moves(then_value) || self.init_arm_moves(else_value)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| {
                    self.init_carries_owner(field)
                        && (is_init_read(field) || (matches!(field.kind, ValueKind::StructLit { .. }) && self.init_arm_moves(field)))
                }),
            _ => is_init_read(value),
        }
    }

    /// Empties the init locals each owned field of the literal `value` read
    /// once the literal has moved them on.
    pub(super) fn emit_init_moved_fields(&mut self, value: &Value) {
        let ValueKind::StructLit { fields, .. } = &value.kind else {
            return;
        };
        for (_, field) in fields {
            let field_ty = self.substitute(&field.ty);
            if !self.init_carries_owner(field) {
                continue;
            }
            if is_init_read(field) {
                if self.init_empties(field) {
                    let field_c = self.value(field);
                    self.emit_move_zero(&field_c, &field_ty);
                }
            } else {
                self.emit_init_moved_fields(field);
            }
        }
    }

    /// Binds a struct literal whose fields need statements into an init local.
    ///
    /// A compound literal cannot carry an array member initialized from an
    /// expression, so the literal declares a local in the empty state and
    /// stores its fields in source order; the local reads where the literal
    /// stood. The walk already emitted every field operand's guards where the
    /// operand is evaluated, so this store only reads them — the body's field
    /// emitter would place the guards a second time. Under a branch guard the
    /// stores run only on the path that reaches the literal.
    pub(super) fn materialize_init_literal(
        &mut self,
        value: &Value,
        guard: Option<&str>,
        select: ViewSelect,
    ) -> Value {
        let ty = value.ty.clone();
        let fields = match &value.kind {
            ValueKind::StructLit { fields, .. } => fields.clone(),
            _ => return value.clone(),
        };
        let name = self.next_init_local();
        self.init_local_occurrences.insert(name.clone(), value.occurrence);
        if !self.init_skip_owner_binding {
            self.init_literal_locals.insert(name.clone());
            self.init_global_literals.push((name.clone(), ty.clone()));
        }
        let empty = self.empty_state(&ty);
        self.push(&format!(
            "    {} = {empty};",
            declarator(&ty, &name, self.types)
        ));
        let target = Place {
            base: PlaceBase::Local(name.clone()),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        let target_c = self.place(&target);
        let saved_walked_guards = self.init_walked_guards;
        let saved_fill_guards = self.init_fill_guards_emitted;
        // Under a branch guard the walk leaves operand guards to the store
        // core, which runs them inside the arm. Only the unguarded path has
        // already emitted them. The fill-guard flag follows the same rule so a
        // module struct literal's fixed-array field is guarded once, while a
        // conditional arm (never walked) still gets its own guard.
        self.init_walked_guards = guard.is_none();
        self.init_fill_guards_emitted = guard.is_none();
        let mut stored_fields = fields;
        let mut guarded_move_outs = Vec::new();
        if let Some(enclosing) = guard {
            // Retain the field roots before the store block opens. The local
            // declarations then live in the enclosing scope while the call and
            // the move-out stay under the arm guard; declaring them inside the
            // block would make the function-scope release name an undeclared
            // local.
            let (retained, mut move_outs) = self.retain_guarded_literal_fields(
                &stored_fields,
                select.clone(),
                enclosing,
            );
            stored_fields = retained;
            guarded_move_outs.append(&mut move_outs);
        }
        match guard {
            Some(enclosing) => {
                self.push(&format!("    if ({enclosing}) {{"));
                self.emit_init_literal_fields(
                    &target_c,
                    &stored_fields,
                    select,
                    guard,
                    guard.is_some(),
                );
                for move_out in guarded_move_outs {
                    self.push_init_move_out(&move_out);
                }
                self.push("    }");
            }
            None => {
                self.emit_init_literal_fields(&target_c, &stored_fields, select, guard, false)
            }
        }
        self.init_walked_guards = saved_walked_guards;
        self.init_fill_guards_emitted = saved_fill_guards;
        if !self.init_retain_owners && !self.init_skip_owner_binding && self.init_takes_over(value) {
            // The literal owns fields, so the release pass frees them at the
            // init function's end; a view destination registers the local
            // only when it moves the read member out.
            self.register_init_owner(name, ty.clone());
        }
        rebuilt(value, ValueKind::Place(target))
    }

    /// Retains the fresh roots of a literal's fields before a guarded store
    /// block opens.
    ///
    /// The guarded store path declares its root locals before the `if` and
    /// assigns them inside it. A nested literal recurses with the same field
    /// selection; a non-literal field keeps its value and is stored normally.
    pub(super) fn retain_guarded_literal_fields(
        &mut self,
        fields: &[(String, Value)],
        select: ViewSelect,
        guard: &str,
    ) -> (Vec<(String, Value)>, Vec<String>) {
        let mut stored_fields = Vec::with_capacity(fields.len());
        let mut move_outs = Vec::new();
        for (field_name, field) in fields {
            let field_select = select.field(field_name);
            let field_ty = self.substitute(&field.ty);
            if field_ty.is_fixed_array() {
                let (stored, mut moves) = self.retain_view_array_field_elements(
                    field,
                    &field_ty,
                    field_select,
                    Some(guard),
                );
                stored_fields.push((field_name.clone(), stored));
                move_outs.append(&mut moves);
                continue;
            }
            if matches!(
                &field.kind,
                ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
                    | ValueKind::Conditional { .. }
            ) {
                // A field call or conditional before a fixed-array field must
                // run at its own position. Bind it here, before the array
                // retention below, so a later fill cannot hoist above it.
                let zero = self.empty_state(&field.ty);
                let read = if matches!(field.kind, ValueKind::Conditional { .. }) && self.init_carries_owner(field) && self.init_arm_moves(field) {
                    self.materialize_init_moved_conditional(field, guard, &zero)
                } else {
                    self.materialize_init_local(field, Some(guard), &zero).1
                };
                stored_fields.push((field_name.clone(), read));
                continue;
            }
            if let ValueKind::StructLit {
                name: inner_name,
                fields: inner,
            } = &field.kind
            {
                if self.struct_literal_needs_stores(inner_name, inner) {
                    let (stored_inner, mut moves) =
                        self.retain_guarded_literal_fields(inner, field_select, guard);
                    stored_fields.push((
                        field_name.clone(),
                        rebuilt(
                            field,
                            ValueKind::StructLit {
                                name: inner_name.clone(),
                                fields: stored_inner,
                            },
                        ),
                    ));
                    move_outs.append(&mut moves);
                    continue;
                }
            }
            stored_fields.push((field_name.clone(), field.clone()));
        }
        (stored_fields, move_outs)
    }

    /// Retains the fresh roots a view-array field's elements read.
    ///
    /// A module initializer's view destination keeps the storage its views
    /// point into. An element such as `mk().v` reads one member of a fresh
    /// owning root, so the root binds into an init local the release pass
    /// empties and the read member is emptied after the array store: the
    /// view keeps that member's bytes while the root's other fields free.
    pub(super) fn retain_view_array_field_elements(
        &mut self,
        field: &Value,
        field_ty: &Ty,
        select: ViewSelect,
        guard: Option<&str>,
    ) -> (Value, Vec<String>) {
        if !self.init_retain_owners || self.init_skip_owner_binding {
            return (field.clone(), Vec::new());
        }
        let TyKind::Array { element, extents } = &field_ty.kind else {
            return (field.clone(), Vec::new());
        };
        let nested_ty = (extents.len() > 1)
            .then(|| Ty::array((**element).clone(), extents[1..].to_vec()));
        if nested_ty.is_none() && !clc_front::backend::borrow::is_view_like(element) {
            return (field.clone(), Vec::new());
        }
        let ValueKind::ArrayLit { elements, fill } = &field.kind else {
            return (field.clone(), Vec::new());
        };
        let bind_fills = !matches!(&select, ViewSelect::Whole);
        let mut stored_elements = Vec::with_capacity(elements.len());
        let mut move_outs = Vec::new();
        for (index, element_value) in elements.iter().enumerate() {
            let element_select = select.index(index);
            let (stored, mut moves) =
                if let (Some(row_ty), ValueKind::ArrayLit { .. }) = (&nested_ty, &element_value.kind)
                {
                    self.retain_view_array_field_elements(
                        element_value,
                        row_ty,
                        element_select,
                        guard,
                    )
                } else if bind_fills
                    && matches!(
                        &element_value.kind,
                        ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
                    )
                {
                    // A bare call element has no projection to bind later. It
                    // must still run before a fill that follows it, so bind it
                    // here in the element loop instead of leaving the call for
                    // the store that runs after the fill.
                    let stored = self.bind_fill_root(
                        element_value,
                        matches!(element_select, ViewSelect::Unselected),
                        guard,
                    );
                    (stored, Vec::new())
                } else if bind_fills
                    && !self.init_carries_owner(element_value)
                    && !self.has_fresh_projection_root(element_value)
                    && !matches!(
                        &element_value.kind,
                        ValueKind::Int(_)
                            | ValueKind::Float(_)
                            | ValueKind::Char(_)
                            | ValueKind::Str(_)
                            | ValueKind::Bool(_)
                            | ValueKind::Null
                            | ValueKind::Aggregate
                    )
                {
                    // A place, member, or conditional view element with no
                    // owner still has to be read at its source position: a
                    // later fill can mutate the place or the condition, and
                    // the store runs after the fill. Bind the view copy here.
                    let zero = self.empty_state(&element_value.ty);
                    let (_, read) = self.materialize_init_local(element_value, guard, &zero);
                    (read, Vec::new())
                } else {
                    self.retain_view_member_root(
                        element_value,
                        !matches!(element_select, ViewSelect::Unselected),
                        guard,
                    )
                };
            stored_elements.push(stored);
            move_outs.append(&mut moves);
        }
        let fill = fill.as_deref().map(|fill| {
            let fill_select = select.fill(elements.len());
            if let (Some(row_ty), ValueKind::ArrayLit { .. }) = (&nested_ty, &fill.kind) {
                let (stored, mut moves) =
                    self.retain_view_array_field_elements(fill, row_ty, fill_select, guard);
                move_outs.append(&mut moves);
                Box::new(stored)
            } else if bind_fills {
                if matches!(fill.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) {
                    // A fill that projects one member out of a fresh root has
                    // to bind that root; a bare call binder would leave the
                    // projection inline and leak the root's siblings.
                    let (stored, mut moves) = self.retain_view_member_root(
                        fill,
                        !matches!(fill_select, ViewSelect::Unselected),
                        guard,
                    );
                    move_outs.append(&mut moves);
                    Box::new(stored)
                } else {
                    Box::new(self.bind_fill_root(
                        fill,
                        matches!(fill_select, ViewSelect::Unselected),
                        guard,
                    ))
                }
            } else {
                Box::new(fill.clone())
            }
        });
        (
            rebuilt(
                field,
                ValueKind::ArrayLit {
                    elements: stored_elements,
                    fill,
                },
            ),
            move_outs,
        )
    }

}
