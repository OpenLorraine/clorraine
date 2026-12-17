//! Assignment, reassigned-target drops and raw-alias moves.


use clc_front::backend::ir::{self, Operation, Place, Target, PlaceBase, Value, ValueKind, ValuePiece};
use clc_front::backend::types::Ty;

use super::super::types::declarator;
use super::super::Emitter;
use super::queries::value_moves_pointee;
impl<'a> Emitter<'a> {
    /// Drops the previous value of an assignment target before it is overwritten.
    ///
    /// An assignment to a live owned place must release the old value first, or
    /// it leaks. The drop is null-safe, so writing a fresh (empty) target is
    /// unaffected; a scalar target owns nothing and is skipped.
    pub(in crate::codegen) fn emit_reassigned_target_drop(&mut self, target: &Place) {
        let recipe = self
            .statement_plan()
            .and_then(|ops| super::super::plan::released_recipe(ops, |released| matches!(released, Target::Place(place) if place == target)));
        if let Some(recipe) = recipe {
            self.emit_place_release(target, recipe);
        }
    }

    /// Emits an assignment, releasing the old owned value without a use-after-free.
    ///
    /// The right-hand side may read the target, as in `f = dup(borrow f)`, so
    /// the old value cannot be released before the right-hand side is
    /// evaluated. An owned target is therefore handled through a scratch local:
    /// the old value is saved, the right-hand side is stored into the target,
    /// and only then is the saved value released. A target that owns nothing is
    /// overwritten directly.
    /// True when a value's evaluation carries a statement-only discard.
    ///
    /// A deferred `len` runs its operand's effects through a `DiscardThen`.
    /// A fresh growable container has no C expression-form drop, so the
    /// enclosing conditional must use the per-arm statement store instead of
    /// a `?:` expression that would drop the effects or leak the previous
    /// value.
    pub(in crate::codegen) fn needs_statement_discard(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::DiscardThen { .. } => true,
            ValueKind::Binary { left, right, .. } => {
                self.needs_statement_discard(left) || self.needs_statement_discard(right)
            }
            ValueKind::Unary { operand, .. } => self.needs_statement_discard(operand),
            ValueKind::Cast { value: inner, .. } => self.needs_statement_discard(inner),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.needs_statement_discard(condition)
                    || self.needs_statement_discard(then_value)
                    || self.needs_statement_discard(else_value)
            }
            ValueKind::Member { base, .. } => self.needs_statement_discard(base),
            ValueKind::Index { base, index } => {
                self.needs_statement_discard(base) || self.needs_statement_discard(index)
            }
            ValueKind::Call { args, receiver, .. } => {
                receiver
                    .as_deref()
                    .is_some_and(|receiver| self.needs_statement_discard(receiver))
                    || args.iter().any(|arg| self.needs_statement_discard(arg))
            }
            ValueKind::Intrinsic { args, .. } => {
                args.iter().any(|arg| self.needs_statement_discard(arg))
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| self.needs_statement_discard(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.needs_statement_discard(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.needs_statement_discard(fill))
            }
            ValueKind::Template(pieces) => pieces.iter().any(|piece| match piece {
                ValuePiece::Literal(_) => false,
                ValuePiece::Placeholder { value: inner, .. } => self.needs_statement_discard(inner),
            }),
            ValueKind::Materialize { value: inner, .. } => {
                self.needs_statement_discard(inner)
            }
            _ => false,
        }
    }

    /// Emits a scalar conditional store with per-arm statement effects.
    ///
    /// A scalar destination needs no save/drop dance, but a deferred `len`
    /// effect still has to run inside its selected arm. Each arm's guards and
    /// discard effects are emitted in the branch, then the arm's value is
    /// copied to the destination.
    pub(in crate::codegen) fn emit_scalar_conditional_assign(
        &mut self,
        target_c: &str,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
    ) {
        self.emit_guards(condition);
        let condition_c = self.value(condition);
        self.push(&format!("    if ({condition_c}) {{"));
        self.emit_scalar_conditional_arm(target_c, ty, then_value);
        self.push("    } else {");
        self.emit_scalar_conditional_arm(target_c, ty, else_value);
        self.push("    }");
    }

    /// Emits one scalar arm, recursing through a nested conditional.
    pub(in crate::codegen) fn emit_scalar_conditional_arm(&mut self, target_c: &str, ty: &Ty, arm: &Value) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("        if ({condition_c}) {{"));
            self.emit_scalar_conditional_arm(target_c, ty, then_value);
            self.push("        } else {");
            self.emit_scalar_conditional_arm(target_c, ty, else_value);
            self.push("        }");
            return;
        }
        self.emit_guards(arm);
        let lowered = self.store_text(arm, ty);
        self.push(&format!("        {target_c} = {lowered};"));
    }

    pub(in crate::codegen) fn emit_assign(&mut self, span: clc_front::backend::span::Span, target: &Place, value: &Value) {
        let ty = self.resolved_place_ty(target);
        self.emit_line_directive(span);
        if ty.is_fixed_array() {
            self.emit_fixed_array_assign(target, &ty, value);
            return;
        }
        // A literal with a field that has no C initializer form stores its
        // fields through statements, whether or not the type owns anything;
        // a fixed-array field is such a field even for a duplicable type.
        if let ValueKind::StructLit { name, fields } = &value.kind {
            if self.struct_literal_needs_stores(name, fields) {
                self.emit_struct_literal_store(target, &ty, fields);
                return;
            }
        }
        // An element target is reached through storage a view or a loop alias
        // can read through another base, so a right-hand side that reads any
        // named binding or aliased element may read the value being released.
        let element_target = target.projections.iter().any(|projection| {
            matches!(
                projection,
                ir::Projection::Element(_) | ir::Projection::ElementTemp(_)
            )
        });
        let ops = self.statement_plan();
        let planned_owned = ops.map(super::super::plan::transfers);
        let owned = self.planned_only(planned_owned);
        if owned {
            // An owned conditional moves the chosen arm into the destination
            // per path: a value expression would copy the handle and leave the
            // arm owning the same storage.
            if let ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } = &value.kind
            {
                let target_c = self.place(target);
                // An arm may move part of the destination out of it, or lend
                // it writably, while the save holds the old value.
                let outer = std::mem::replace(&mut self.move_destination, Some(target_c.clone()));
                self.emit_conditional_move_assign_for(
                    &target_c,
                    &ty,
                    condition,
                    then_value,
                    else_value,
                    element_target,
                );
                self.move_destination = outer;
                return;
            }
        }
        // A conditional of structs stores its arms per field when an arm
        // cannot use a C aggregate initializer, even though the type owns
        // nothing (a fixed-array field makes a `?:` on two struct values
        // invalid C).
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            if self.conditional_struct_needs_stores(&ty, then_value, else_value) {
                let target_c = self.place(target);
                self.emit_struct_conditional_assign(
                    &target_c,
                    &ty,
                    condition,
                    then_value,
                    else_value,
                );
                return;
            }
        }
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            if self.needs_statement_discard(then_value)
                || self.needs_statement_discard(else_value)
            {
                let target_c = self.place(target);
                if self.planned_only(planned_owned) {
                    self.emit_conditional_move_assign(
                        &target_c,
                        &ty,
                        condition,
                        then_value,
                        else_value,
                    );
                } else {
                    self.emit_scalar_conditional_assign(
                        &target_c,
                        &ty,
                        condition,
                        then_value,
                        else_value,
                    );
                }
                return;
            }
        }
        if !self.planned_only(planned_owned) {
            if matches!(target.base, PlaceBase::Temp(temp) if Some(temp) == self.split_condition_temp)
                && target.projections.is_empty()
            {
                let target_c = self.place(target);
                if self.emit_split_condition_store(&target_c, value) {
                    return;
                }
            }
            self.emit_guards(value);
            let target_c = self.place(target);
            let lowered = self.store_text(value, &ty);
            self.push(&format!("    {target_c} = {lowered};"));
            return;
        }
        let target_c = self.place(target);
        // A raw-deref read used as an owned store value moves the pointee: the
        // source is emptied through its own address, exactly as the raw store's
        // value is emptied, so only the destination owns the moved value. A
        // projected member (`(*p).s`) moves the selected member, not the whole
        // pointee. A duplicable value copies and stays intact.
        let moves_pointee = owned && value_moves_pointee(value);
        // The plan keeps the old value in a save when the right-hand side may
        // read it, stages the new value when it may reach the old value through
        // other storage, and otherwise releases the old value first.
        let reads_target = self.planned_only(ops.map(|ops| ops.iter().any(|op| matches!(op, Operation::SaveOld { .. }))));
        let stable = !reads_target
            && self.planned_only(ops.map(|ops| !ops.iter().any(|op| matches!(op, Operation::Stage { .. }))));
        if stable {
            // A value that cannot reach the old value through any storage it
            // reads may run after the release (`f = OpenFile()` closes the old
            // file first).
            self.emit_planned_place_release(target);
            self.emit_guards(value);
            let lowered = self.store_text(value, &ty);
            self.push(&format!("    {target_c} = {lowered};"));
        } else if !reads_target {
            // A right-hand side that may reach the old value is evaluated
            // before the release (`s = stringOf(v)` with `v` a view of `s`
            // must read `v` first): the new value waits in a scratch local,
            // the old value is released, and the scratch value is stored.
            let fresh = self.unique_local("__cl_new");
            self.push("    {");
            self.emit_guards(value);
            let lowered = self.store_text(value, &ty);
            self.push(&format!(
                "        {} = {lowered};",
                declarator(&ty, &fresh, self.types)
            ));
            self.emit_planned_place_release(target);
            self.push(&format!("        {target_c} = {fresh};"));
            self.push("    }");
        } else {
            // The right-hand side reads the target (`f = dup(borrow f)`), so the
            // old value must survive until the right-hand side has been
            // evaluated. Save it, store the new value, then release the saved
            // old value.
            let save = self.unique_local("__cl_save");
            self.push("    {");
            self.push(&format!(
                "        {} = {};",
                declarator(&ty, &save, self.types),
                target_c
            ));
            self.emit_guards(value);
            let lowered = self.store_text(value, &ty);
            self.emit_saved_store(&target_c, &ty, &lowered, &save);
            if moves_pointee {
                // The raw source may name the destination's own storage. The
                // source move then clears the saved duplicate instead of the
                // destination, so the moved value stays in place.
                self.emit_arm_source_moves_with_target(
                    value,
                    &ty,
                    Some(&target_c),
                    Some(&save),
                );
            }
            self.emit_planned_release(&save, self.planned_save_recipe(&ty), &ty);
            self.push("    }");
        }
        if moves_pointee && !reads_target {
            self.emit_arm_source_moves(value, &ty);
        }
        // A struct literal stores through a C compound initializer, which has
        // no statement position of its own, so a field that reads through a
        // raw pointer is emptied here once the literal holds its value.
        if let ValueKind::StructLit { fields, .. } = &value.kind {
            for (index, (_, field)) in fields.iter().enumerate() {
                if value_moves_pointee(field) {
                    let field_ty = self.resolved_value_ty(field);
                    let planned = ops.map(|ops| {
                        ops.iter().any(|op| {
                            matches!(op, Operation::Clear { target: Target::Pointee(site) } if site.path == [0, index as u32])
                        })
                    });
                    if self.planned_only(planned) {
                        self.emit_arm_source_moves(field, &field_ty);
                    }
                }
            }
        }
    }

    /// Emits the copy and source-empty of a place move.
    ///
    /// The caller has already rendered the two places and decided whether the
    /// move needs the runtime self-slot guard.
    pub(in crate::codegen) fn emit_move_place(&mut self, target: &Place, source: &Place, target_c: &str, source_c: &str) {
        // A source read through a raw pointer may be the destination itself:
        // the plan saves the old value and compares the addresses.
        let ops = self.statement_plan();
        if self.planned_only(ops.map(|ops| ops.iter().any(|op| matches!(op, Operation::SaveOld { .. })))) {
            self.emit_raw_alias_move(target, source, target_c, source_c);
            return;
        }
        self.emit_reassigned_target_drop(target);
        // C cannot assign an array, so a fixed-array move copies the
        // bytes instead; the zeroed source below empties the original.
        // A fixed-array parameter is adjusted to a pointer to its
        // first element, so the parameter name already is the array's
        // address and the byte count comes from the element type.
        if self.resolved_place_ty(target).is_fixed_array() {
            let target_param = self.is_array_param_place(target);
            let source_param = self.is_array_param_place(source);
            let target_value = if target_param {
                target_c.to_owned()
            } else {
                format!("&({target_c})")
            };
            let source_value = if source_param {
                source_c.to_owned()
            } else {
                format!("&({source_c})")
            };
            let bytes = if !target_param {
                format!("sizeof({target_c})")
            } else if !source_param {
                format!("sizeof({source_c})")
            } else {
                let target_ty = self.resolved_place_ty(target);
                self.array_param_bytes(target_c, &target_ty)
            };
            self.push(&format!(
                "    memcpy({target_value}, {source_value}, {bytes});"
            ));
        } else if clc_front::backend::types::is_null_shaped(&self.resolved_place_ty(source))
            && !clc_front::backend::types::is_null_shaped(&self.resolved_place_ty(target))
            && self.carries_null_value(&self.resolved_place_ty(target))
        {
            // A null-shaped source lowers to the target's own empty
            // value: a view target needs its zero view and a handle
            // target its null, not the shape's `void *`.
            let empty = self.null_value(&self.resolved_place_ty(target));
            self.push(&format!("    {target_c} = {empty};"));
        } else {
            self.push(&format!("    {target_c} = {source_c};"));
        }
        // A move whose source type does not own at this instantiation
        // is a plain copy: the source stays intact for a duplicable
        // instance, while an owning one empties it. The source type is
        // the resolved place type, so a source recorded opaquely — the
        // member of an element placeholder — empties exactly as the
        // concrete spelling does.
        let source_ty = self.resolved_place_ty(source);
        if self.planned_only(ops.map(super::super::plan::clears)) {
            self.emit_move_zero_place(source, source_c, &source_ty);
        }
    }


    /// Moves `source` into `target` when the source, read through a raw
    /// pointer, may be the target itself: the old value is saved, the source
    /// is copied in, and the addresses decide whether the source is emptied
    /// and the save released, or the duplicate save emptied.
    pub(in crate::codegen) fn emit_raw_alias_move(&mut self, target: &Place, source: &Place, target_c: &str, source_c: &str) {
        let ty = self.resolved_place_ty(target);
        let save = self.unique_local("__cl_save");
        self.push("    {");
        if ty.is_fixed_array() {
            self.push(&format!("        {} = {};", declarator(&ty, &save, self.types), self.empty_state(&ty)));
            self.push(&format!("        memcpy(&({save}), &({target_c}), sizeof({save}));"));
            self.push(&format!("        memcpy(&({target_c}), &({source_c}), sizeof({save}));"));
        } else {
            self.push(&format!("        {} = {target_c};", declarator(&ty, &save, self.types)));
            self.push(&format!("        {target_c} = {source_c};"));
        }
        self.push(&format!(
            "        if (((void *)(&({source_c}))) == ((void *)(&({target_c})))) {{"
        ));
        self.emit_move_zero(&save, &ty);
        self.push("        } else {");
        let source_ty = self.resolved_place_ty(source);
        self.emit_move_zero_place(source, source_c, &source_ty);
        self.emit_planned_release(&save, self.planned_save_recipe(&ty), &ty);
        self.push("        }");
        self.push("    }");
    }
}
