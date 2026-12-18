//! The arms of an owned conditional store.
//!
//! Each arm moves its value into the destination on its own path: a call
//! result directly, a filled temporary or a place by copying and emptying
//! it, a struct literal through a local built field by field. The store
//! keeps the destination's old value in a save; an arm that names the
//! destination stores the save back, and an arm whose evaluation may change
//! the destination (it moves part of it out, or lends it writably) takes the
//! save anew right before its store, as a whole call stored with a save
//! does (#324, #325).

use clc_front::backend::ir::{Operation, Value, ValueKind};
use clc_front::backend::types::Ty;

use super::function::{arm_is_projected_place, target_object_text, ArrayTarget};
use super::types::declarator;
use super::Emitter;

impl Emitter<'_> {
    /// Emits one arm of an owned conditional store.
    ///
    /// A call arm assigns its result directly, because the call produces a
    /// fresh value. A deferred call temporary is moved into the destination and
    /// emptied, so the statement-end release is a no-op. A place arm is copied
    /// and then emptied, so only the chosen arm is moved. An arm that names the
    /// destination restores the saved value when a save exists; an element
    /// destination matches a projected arm by its storage address, so a
    /// different index spelling for the same slot is recognized too.
    pub(super) fn emit_conditional_move_arm(
        &mut self,
        target_c: &str,
        ty: &Ty,
        arm: &Value,
        save: Option<&str>,
        element_target: bool,
    ) {
        let saved = self.eager_guards;
        self.eager_guards = false;
        self.emit_conditional_move_arm_inner(target_c, ty, arm, save, element_target);
        self.eager_guards = saved;
    }

    /// The arm store behind [`Self::emit_conditional_move_arm`].
    fn emit_conditional_move_arm_inner(
        &mut self,
        target_c: &str,
        ty: &Ty,
        arm: &Value,
        save: Option<&str>,
        element_target: bool,
    ) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("            if ({condition_c}) {{"));
            self.emit_conditional_move_arm(target_c, ty, then_value, save, element_target);
            self.push("            } else {");
            self.emit_conditional_move_arm(target_c, ty, else_value, save, element_target);
            self.push("            }");
            return;
        }
        if self.value(arm) == target_c || self.value(arm) == target_object_text(target_c) {
            if let Some(save) = save {
                self.push(&format!("            {target_c} = {save};"));
                self.emit_move_zero(save, ty);
            }
            return;
        }
        if element_target && arm_is_projected_place(arm) {
            let arm_c = self.value(arm);
            self.emit_guards(arm);
            self.push(&format!(
                "            if ((&({arm_c})) == (&({target_c}))) {{"
            ));
            if let Some(save) = save {
                self.push(&format!("                {target_c} = {save};"));
                self.emit_move_zero(save, ty);
            }
            self.push("            } else {");
            self.push(&format!("                {target_c} = {arm_c};"));
            self.emit_arm_source_moves_with_target(arm, ty, Some(target_c), save);
            self.push("            }");
            return;
        }
        // A struct-literal arm is built in a fresh local through per-field
        // stores, so a conditional field evaluates its condition once and a
        // target-reading condition still sees the old destination. A
        // fixed-array field stores through the same core as an owned
        // conditional field, because a C aggregate initializer cannot name it.
        if let ValueKind::StructLit { fields, .. } = &arm.kind {
            let local = self.unique_local("__cl_arm");
            self.push("            {");
            self.push(&format!(
                "                {} = {};",
                declarator(ty, &local, self.types),
                self.empty_state(ty)
            ));
            self.emit_struct_literal_fields(&local, ty, fields);
            // An arm that moved part of the destination out, or lent it
            // writably, leaves the save holding a value the destination no
            // longer has: the save is taken again from the destination, so
            // it releases only what the destination still held.
            if let Some(save) = self.refreshed_save(arm, target_c, save) {
                self.push(&format!("                {save} = {target_c};"));
            }
            self.push(&format!("                {target_c} = {local};"));
            self.push("            }");
            return;
        }
        match &arm.kind {
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } => {
                self.emit_guards(arm);
                let call = self.value(arm);
                // A call that may change the destination runs before the
                // save is taken anew, then its result is stored.
                if let Some(save) = self.refreshed_save(arm, target_c, save) {
                    let local = self.unique_local("__cl_arm");
                    self.push("            {");
                    self.push(&format!(
                        "                {} = {call};",
                        declarator(ty, &local, self.types)
                    ));
                    self.push(&format!("                {save} = {target_c};"));
                    self.push(&format!("                {target_c} = {local};"));
                    self.push("            }");
                } else {
                    self.push(&format!("            {target_c} = {call};"));
                }
            }
            ValueKind::Materialize { .. } => {
                self.emit_guards(arm);
                let temp = self.value(arm);
                if let Some(save) = self.refreshed_save(arm, target_c, save) {
                    self.push(&format!("            {save} = {target_c};"));
                }
                self.push(&format!("            {target_c} = {temp};"));
                self.emit_move_zero(&temp, ty);
            }
            _ => {
                self.emit_guards(arm);
                let arm_c = self.store_text(arm, ty);
                self.push(&format!("            {target_c} = {arm_c};"));
                self.emit_arm_source_moves_with_target(arm, ty, Some(target_c), save);
            }
        }
    }

    /// Stores `lowered` into `target_c` while `save` holds the old value. A
    /// whole call the plan saves around twice may change the destination (it
    /// lends it writably): it runs first and the save is taken anew, so the
    /// save releases only what the destination still holds (#325).
    pub(super) fn emit_saved_store(&mut self, target_c: &str, ty: &Ty, lowered: &str, save: &str) {
        let saves = self.store_ops.map(|ops| ops.iter().filter(|op| matches!(op, Operation::SaveOld { .. })).count());
        if self.planned_only(saves.map(|saves| saves >= 2)) {
            let fresh = self.unique_local("__cl_new");
            self.push(&format!(
                "        {} = {lowered};",
                declarator(ty, &fresh, self.types)
            ));
            self.push(&format!("        {save} = {target_c};"));
            self.push(&format!("        {target_c} = {fresh};"));
        } else {
            self.push(&format!("        {target_c} = {lowered};"));
        }
    }

    /// Takes a fixed-array save anew from its destination right before an
    /// arm that may have changed the destination is copied in.
    pub(super) fn refresh_array_save(&mut self, arm: &Value, target: &ArrayTarget, save: Option<&str>) {
        if let Some(save) = self.refreshed_save(arm, &target.text, save) {
            self.push(&format!(
                "                memcpy(&({save}), {}, {});",
                target.address, target.bytes
            ));
        }
    }

    /// The save an arm takes anew right before its store: the statement's
    /// save, when the arm stores into the statement's own destination and its
    /// plan saves that destination again, because its evaluation may change
    /// it (#324, #325).
    fn refreshed_save<'s>(&self, arm: &Value, target_c: &str, save: Option<&'s str>) -> Option<&'s str> {
        let save = save?;
        let destination_c = self.move_destination.as_ref()?;
        let planned = self.arm_plan(arm).map(|plan| {
            plan.operations
                .iter()
                .any(|op| matches!(op, Operation::SaveOld { target, .. } if Some(target) == plan.destination_store()))
        });
        (destination_c == target_c && self.planned_only(planned)).then_some(save)
    }
}
