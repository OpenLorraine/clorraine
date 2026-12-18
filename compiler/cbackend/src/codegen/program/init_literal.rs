//! Initializer operand ordering, store recipes and value materialization.


use clc_front::backend::ir::{
    RecipeId, Value, ValueKind,
};

use super::super::function::ArrayTarget;
use super::super::Emitter;

use super::{ViewSelect};
use super::init_helpers::{projected_conditional_base, projected_init_conditional};

impl<'a> Emitter<'a> {
    /// True when a view element roots at a fresh projection, either directly
    /// or through a conditional arm.
    ///
    /// Such an element must go through `retain_view_member_root` so the fresh
    /// root binds and its residual owning fields release; a plain view copy
    /// would strand the root.
    pub(super) fn has_fresh_projection_root(&self, value: &Value) -> bool {
        if self.fresh_projection_chain(value).is_some() {
            return true;
        }
        if let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        {
            return self.has_fresh_projection_root(then_value)
                || self.has_fresh_projection_root(else_value);
        }
        false
    }

    /// Binds a fill row's fresh owning root at its source position.
    ///
    /// A fill row under a constant selection binds both the selected and
    /// unselected roots so the calls keep source order. The selected root is
    /// not registered: the stored global view still reads its backing. The
    /// unselected root is registered in `init_owners`, so the init release pass
    /// frees it. A place or a conditional keeps its current form.
    pub(super) fn bind_fill_root(&mut self, fill: &Value, register: bool, guard: Option<&str>) -> Value {
        // Bind every call, not only an owning one: a view-returning call has
        // no release of its own, but its effects still have to run at this
        // source position instead of being hoisted below a later fill.
        let fresh = matches!(
            &fill.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
        ) && !self.reads_stable_storage(fill);
        if !fresh {
            return fill.clone();
        }
        let zero = self.empty_state(&fill.ty);
        // A selected root stays retained; an unselected root is not stored
        // anywhere, so let `materialize_init_local` record it for release.
        let retaining = std::mem::replace(&mut self.init_retain_owners, !register);
        let (_, read) = self.materialize_init_local(fill, guard, &zero);
        self.init_retain_owners = retaining;
        read
    }

    /// Stores a walked literal's fields into a rendered C lvalue.
    ///
    /// The field rules mirror the body's literal store: a fixed-array field
    /// goes through the fixed-array store core because C cannot assign an
    /// array field, a nested literal that needs stores recurses field by
    /// field, an owned conditional branches through the conditional move, and
    /// every other field stores as one assignment with the view wrap its
    /// destination drives. An eagerly walked literal's operands already had
    /// their runtime checks placed where the walk evaluated them; under a
    /// branch guard the walk places none, so each field's checks run here,
    /// right before its own store inside the guarded block.
    pub(super) fn emit_init_literal_fields(
        &mut self,
        target_c: &str,
        fields: &[(String, Value)],
        select: ViewSelect,
        guard: Option<&str>,
        already_retained: bool,
    ) {
        for (field_name, field) in fields {
            let field_ty = self.substitute(&field.ty);
            let field_c = format!("{target_c}.{}", super::super::member_c_name(field_name));
            let field_select = select.field(field_name);
            if field_ty.is_fixed_array() {
                // A view-array field in a module initializer reads fresh
                // members (`names: [mk().v]`). Retain each element's root and
                // empty the read member after the store, so the root's other
                // owning fields release while the view keeps its backing. A
                // guarded literal already ran this retention before its store
                // block; the field is then a rewritten value.
                let (stored_field, move_outs) = if already_retained {
                    (field.clone(), Vec::new())
                } else {
                    self.retain_view_array_field_elements(
                        field,
                        &field_ty,
                        field_select.clone(),
                        guard,
                    )
                };
                let field_target = ArrayTarget::object(&field_c);
                let outer = self.bind_init_store(field);
                self.emit_fixed_array_assign_to(
                    &field_target,
                    &field_ty,
                    &stored_field,
                    false,
                    false,
                );
                self.init_store = outer;
                for move_out in move_outs {
                    self.push_init_move_out(&move_out);
                }
                continue;
            }
            if let ValueKind::StructLit {
                name: inner_name,
                fields: inner,
            } = &field.kind
            {
                if self.struct_literal_needs_stores(inner_name, inner) || self.init_literal_moves_projected(inner) {
                    self.emit_init_literal_fields(
                        &field_c,
                        inner,
                        field_select,
                        guard,
                        already_retained,
                    );
                    continue;
                }
            }
            // The plan moves an owned conditional field in through a save of
            // the field's old value.
            if self.init_saves(field) {
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &field.kind
                {
                    let outer = self.bind_init_store(field);
                    self.emit_conditional_move_assign(
                        &field_c,
                        &field_ty,
                        condition,
                        then_value,
                        else_value,
                    );
                    self.init_store = outer;
                    continue;
                }
            }
            // A field of a conditional whose arms read init locals moves
            // that field out of the chosen arm, as an owned conditional
            // field does (#329): the plan saves it at the conditional.
            if projected_conditional_base(field).is_some_and(|base| self.init_saves(base)) {
                if let Some(ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                }) = projected_init_conditional(field).map(|pushed| pushed.kind)
                {
                    let outer = self.bind_init_store(field);
                    self.emit_conditional_move_assign(
                        &field_c,
                        &field_ty,
                        &condition,
                        &then_value,
                        &else_value,
                    );
                    self.init_store = outer;
                    continue;
                }
            }
            if !self.init_walked_guards {
                self.emit_guards(field);
            }
            let lowered = self.store_text(field, &field_ty);
            self.push(&format!("    {field_c} = {lowered};"));
            if self.init_carries_owner(field) {
                self.emit_arm_source_moves(field, &field_ty);
            }
        }
    }

    /// True when the plan moves an owned field chain over a conditional,
    /// at any depth of the nested literals among `fields`, out of the chosen
    /// arm through a save: the literal holding it is then stored field by
    /// field, so the field is moved rather than copied.
    pub(super) fn init_literal_moves_projected(&self, fields: &[(String, Value)]) -> bool {
        fields.iter().any(|(_, field)| match &field.kind {
            ValueKind::StructLit { fields: inner, .. } => self.init_literal_moves_projected(inner),
            _ => projected_conditional_base(field).is_some_and(|base| self.init_saves(base)),
        })
    }

    /// Binds the recipes the initializer's plan records for `value` and the
    /// values stored inside it as the ones the shared store core's releases
    /// take while it stores `value`, and returns the binding it replaces.
    pub(super) fn bind_init_store(&mut self, value: &Value) -> Option<Vec<RecipeId>> {
        let mut recipes = Vec::new();
        self.init_stored_recipes(value, &mut recipes);
        self.init_store.replace(recipes)
    }

    /// Collects the recipe the initializer's plan records for `value`, then
    /// those of the elements, fields and arms the store core stores in turn.
    pub(super) fn init_stored_recipes(&self, value: &Value, recipes: &mut Vec<RecipeId>) {
        let recipe = self.init_plan.zip(value.occurrence).and_then(|(plan, occurrence)| plan.release_at(occurrence));
        if let Some(recipe) = recipe.filter(|recipe| !recipes.contains(recipe)) {
            recipes.push(recipe);
        }
        match &value.kind {
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements.iter().chain(fill.as_deref()) {
                    self.init_stored_recipes(element, recipes);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.init_stored_recipes(field, recipes);
                }
            }
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.init_stored_recipes(then_value, recipes);
                self.init_stored_recipes(else_value, recipes);
            }
            _ => {}
        }
    }

    /// The formal modes the initializer's plan records for the call `call`,
    /// receiver first.
    pub(super) fn init_call_modes(&self, call: &Value) -> Option<Vec<clc_front::backend::ast::Mode>> {
        let occurrence = call.occurrence?;
        self.init_plan?.calls().iter().find(|known| known.occurrence == occurrence).map(|known| known.modes.clone())
    }

    /// Renders a call whose result lands in `destination`.
    ///
    /// A fixed-array result passes the destination as the callee's trailing
    /// hidden argument; the lifted-closure spelling passes it after the
    /// environment and the lambda's own arguments. Any other value renders as
    /// the destination itself, so the renderer stays total.
    pub(super) fn destination_call(&self, value: &Value, destination: &str) -> String {
        match &value.kind {
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => self.call_with_destination_form(self.call_form(value), 
                callee,
                &self.value_call_type_args(value, type_args),
                args,
                receiver.as_deref(),
                destination,
            ),
            ValueKind::ClosureCall { callable, args } => {
                self.closure_call_with_destination(value, callable, args, Some(destination))
            }
            _ => destination.to_owned(),
        }
    }
}
