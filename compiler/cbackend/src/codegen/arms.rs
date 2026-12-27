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

use clc_ir::graph::{Value, ValueKind};
use clc_ir::plan::{ArmEntry, Operation};
use clc_ir::types::Ty;

use super::ctree::expr::{names_object, same_c, BinaryToken, CExpr};
use super::function::ArrayTarget;
use super::render::address_of;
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
        target_c: &CExpr,
        ty: &Ty,
        arm: &Value,
        save: Option<&CExpr>,
        element_target: bool,
    ) {
        self.emit_conditional_move_arm_inner(target_c, ty, arm, save, element_target);
    }

    /// The arm store behind [`Self::emit_conditional_move_arm`].
    fn emit_conditional_move_arm_inner(
        &mut self,
        target_c: &CExpr,
        ty: &Ty,
        arm: &Value,
        save: Option<&CExpr>,
        element_target: bool,
    ) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            let condition = self.value(condition);
            self.branch(
                12,
                condition,
                |emitter| emitter.emit_conditional_move_arm(target_c, ty, then_value, save, element_target),
                |emitter| emitter.emit_conditional_move_arm(target_c, ty, else_value, save, element_target),
            );
            return;
        }
        let arm_c = self.value(arm);
        if same_c(&arm_c, target_c) || names_object(&arm_c, target_c) {
            self.restore_save(12, target_c, ty, save);
            return;
        }
        // A variable that the destination's pointer may name is compared too.
        let named = matches!(&arm.kind, ValueKind::Place(place) if place.projections.is_empty())
            && self.arm_plan(arm).is_some_and(|plan| plan.entry == ArmEntry::RestoreWhenSameAddress);
        if (element_target && self.move_is_projected_place(arm)) || named {
            let addresses = [&arm_c, target_c].map(|side| CExpr::group(address_of(side.clone())));
            let [arm_address, target_address] = addresses;
            self.branch(
                12,
                CExpr::binary(BinaryToken::Equal, arm_address, target_address),
                |emitter| emitter.restore_save(16, target_c, ty, save),
                |emitter| {
                    emitter.assign(16, target_c.clone(), arm_c);
                    emitter.emit_arm_source_moves_with_target(arm, ty, Some(target_c), save);
                },
            );
            return;
        }
        // A struct-literal arm is built in a fresh local through per-field
        // stores, so a conditional field evaluates its condition once and a
        // target-reading condition still sees the old destination. A
        // fixed-array field stores through the same core as an owned
        // conditional field, because a C aggregate initializer cannot name it.
        if let ValueKind::StructLit { fields, .. } = &arm.kind {
            let local = self.unique_local("__cl_arm");
            self.block(12, |emitter| {
                emitter.declare(16, ty, &local, emitter.empty_value(ty));
                emitter.emit_struct_literal_fields(&CExpr::named(&local), ty, fields);
                // An arm that moved part of the destination out, or lent it
                // writably, leaves the save holding a value the destination no
                // longer has: the save is taken again from the destination, so
                // it releases only what the destination still held.
                if let Some(save) = emitter.refreshed_save(arm, target_c, save) {
                    emitter.assign(16, save.clone(), target_c.clone());
                }
                emitter.assign(16, target_c.clone(), CExpr::named(&local));
            });
            return;
        }
        match &arm.kind {
            // A call that may change the destination runs before the save is
            // taken anew, then its result is stored.
            ValueKind::Call { .. } => match self.refreshed_save(arm, target_c, save) {
                Some(save) => {
                    let local = self.unique_local("__cl_arm");
                    self.block(12, |emitter| {
                        emitter.declare(16, ty, &local, arm_c);
                        emitter.assign(16, save.clone(), target_c.clone());
                        emitter.assign(16, target_c.clone(), CExpr::named(&local));
                    });
                }
                None => self.assign(12, target_c.clone(), arm_c),
            },
            _ => {
                let stored = self.store_value(arm, ty);
                self.assign(12, target_c.clone(), stored);
                self.emit_arm_source_moves_with_target(arm, ty, Some(target_c), save);
            }
        }
    }

    /// Stores the saved value back into the destination an arm names, and
    /// empties the save so its release does nothing.
    fn restore_save(&mut self, indent: usize, target_c: &CExpr, ty: &Ty, save: Option<&CExpr>) {
        if let Some(save) = save {
            self.assign(indent, target_c.clone(), save.clone());
            self.emit_move_zero(save, ty);
        }
    }

    /// Stores `lowered` into `target_c` while `save` holds the old value. A
    /// whole call the plan saves around twice may change the destination (it
    /// lends it writably): it runs first and the save is taken anew, so the
    /// save releases only what the destination still holds (#325).
    pub(super) fn emit_saved_store(&mut self, target_c: &CExpr, ty: &Ty, lowered: CExpr, save: &CExpr) {
        let saves = self.store_ops.map(|ops| ops.iter().filter(|op| matches!(op, Operation::SaveOld { .. })).count());
        if self.planned_only(saves.map(|saves| saves >= 2)) {
            let fresh = self.unique_local("__cl_new");
            self.declare(8, ty, &fresh, lowered);
            self.assign(8, save.clone(), target_c.clone());
            self.assign(8, target_c.clone(), CExpr::named(&fresh));
        } else {
            self.assign(8, target_c.clone(), lowered);
        }
    }

    /// Takes a fixed-array save anew from its destination right before an
    /// arm that may have changed the destination is copied in.
    pub(super) fn refresh_array_save(&mut self, arm: &Value, target: &ArrayTarget, save: Option<&CExpr>) {
        if let Some(save) = self.refreshed_save(arm, &target.text, save) {
            let copy = vec![address_of(save.clone()), target.address.clone(), target.bytes.clone()];
            self.call_runtime(16, "memcpy", copy);
        }
    }

    /// The save an arm takes anew right before its store: the statement's
    /// save, when the arm stores into the statement's own destination and its
    /// plan saves that destination again, because its evaluation may change
    /// it (#324, #325).
    pub(super) fn refreshed_save<'s>(&self, arm: &Value, target_c: &CExpr, save: Option<&'s CExpr>) -> Option<&'s CExpr> {
        let save = save?;
        let destination_c = self.move_destination.as_ref()?;
        let planned = self.arm_plan(arm).map(|plan| {
            plan.operations
                .iter()
                .any(|op| matches!(op, Operation::SaveOld { target, .. } if Some(target) == plan.destination_store()))
        });
        (same_c(destination_c, target_c) && self.planned_only(planned)).then_some(save)
    }
}
