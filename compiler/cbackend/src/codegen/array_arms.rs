//! The arms of an owned fixed-array conditional store.
//!
//! C cannot assign an array, so each arm's bytes travel with `memcpy`: an
//! arm that names the destination restores the save, a storage arm compares
//! the addresses first, a literal or a call fills statement-local storage
//! when it may read the destination, and a moved source is emptied. An arm
//! that may change the destination while it is evaluated takes the save
//! anew right before its bytes are copied in (#325).

use clc_ir::graph::{Value, ValueKind};
use clc_ir::types::Ty;

use super::ctree::expr::{same_c, same_object, CExpr};
use super::ctree::stmt::CStmt;
use super::function::ArrayTarget;
use super::render::{address_of, same_address};
use super::Emitter;

impl Emitter<'_> {
    /// Emits one arm of a fixed-array conditional assignment.
    ///
    /// The arm is stored into `target`; `save` holds the destination's old
    /// value while the branch runs, so an arm that names the destination can
    /// restore it. A nested conditional recurses, and a call writes into a
    /// fresh statement-local before its bytes are copied in, so a callee that
    /// reads the destination still sees the old value.
    pub(super) fn emit_fixed_array_assign_arm(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        arm: &Value,
        save: Option<&CExpr>,
        literal_self_read: bool,
    ) {
        let outer = self.store_ops.take();
        self.emit_fixed_array_assign_arm_at(target, ty, arm, save, literal_self_read);
        self.store_ops = outer;
    }

    /// One arm of [`Self::emit_fixed_array_assign_arm`].
    fn emit_fixed_array_assign_arm_at(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        arm: &Value,
        save: Option<&CExpr>,
        literal_self_read: bool,
    ) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            let condition = self.value(condition);
            self.branch(
                16,
                condition,
                |emitter| emitter.emit_fixed_array_assign_arm(target, ty, then_value, save, literal_self_read),
                |emitter| emitter.emit_fixed_array_assign_arm(target, ty, else_value, save, literal_self_read),
            );
            return;
        }
        // An arm that names the destination leaves it alone. Without a save
        // the destination already holds its own value; with one, the old value
        // is restored and the save emptied so the later release is a no-op. It
        // can name the object through a different address form (`*(&(a[i]))`
        // against `a[i]`); the arm's checks still ran.
        let arm_c = self.value(arm);
        if same_c(&arm_c, &target.text) || same_object(&target.text, &arm_c) {
            self.restore_array_save(16, target, ty, save);
            return;
        }
        // Every storage arm gets the runtime self-alias guard: an arm that
        // names the destination through another pointer or parameter spelling
        // restores the save instead of moving the bytes onto themselves.
        if save.is_some() && self.move_has_storage_root(arm) {
            // The arm may name the destination through another index spelling,
            // so the branch compares the storage addresses before copying.
            let arm_address = self.array_source_address(arm, &arm_c);
            self.branch(
                16,
                same_address(arm_address.clone(), target.address.clone()),
                |emitter| emitter.restore_array_save(20, target, ty, save),
                |emitter| {
                    emitter.copy_array(20, target, arm_address);
                    // A distinct arm is a move: the bytes travel to the
                    // destination and the source is emptied, exactly as the
                    // general arm does.
                    emitter.emit_fixed_array_arm_source_move(arm, &arm_c);
                },
            );
            return;
        }
        match &arm.kind {
            ValueKind::ArrayLit { elements, fill } => {
                let refresh = self.refreshed_save(arm, &target.text, save).is_some();
                if literal_self_read && save.is_none() && self.emit_reread_fill(target, ty, elements, fill) {
                    return;
                }
                if literal_self_read || refresh {
                    // Every element must read the old destination, or an
                    // element call may change it through a raw alias, so the
                    // literal is evaluated into a zeroed temporary before the
                    // bytes are copied in.
                    let rhs = self.unique_local("__cl_rhs");
                    self.declare(16, ty, &rhs, self.empty_value(ty));
                    let rhs = ArrayTarget::object(CExpr::named(&rhs));
                    self.emit_array_assign_to(&rhs, ty, elements, fill, false);
                    self.refresh_array_save(arm, target, save);
                    if target.is_volatile {
                        self.emit_volatile_array_copy(target, ty, &rhs.text);
                        return;
                    }
                    self.copy_array(16, target, rhs.address.clone());
                    self.call_runtime(16, "memset", vec![rhs.address, CExpr::integer(0), target.bytes.clone()]);
                } else {
                    // The save owns the old elements. An element that is
                    // stored on its own releases what it replaces, so the
                    // destination holds nothing while the literal is built.
                    if save.is_some() {
                        self.clear_array(16, target);
                    }
                    self.emit_array_assign_to(target, ty, elements, fill, false);
                }
            }
            ValueKind::Call { .. } => {
                let temp = self.unique_local("__cl_arm");
                let result = CExpr::named(&temp);
                self.declare(16, ty, &temp, self.empty_value(ty));
                if let Some(call) = self.call_into(arm, &result) {
                    self.statement(CStmt::expression(16, call));
                }
                self.refresh_array_save(arm, target, save);
                self.copy_array(16, target, address_of(result.clone()));
                self.emit_move_zero(&result, ty);
            }
            _ if self.type_parameter_zero(arm).is_some() => {
                self.refresh_array_save(arm, target, save);
                self.zero_array(16, target);
            }
            _ => {
                self.refresh_array_save(arm, target, save);
                let stored = self.store_value(arm, ty);
                if self.value_storage_volatile(arm) && !self.planned_only(self.store_owned()) {
                    // `memcpy` would drop the qualifier of what it reads.
                    self.emit_volatile_array_copy(target, ty, &stored);
                    return;
                }
                let source = self.array_source_address(arm, &stored);
                self.copy_array(16, target, source);
                // An owned arm is a move: the bytes travel to the destination
                // and the source is emptied, so only the chosen arm is moved.
                self.emit_fixed_array_arm_source_move(arm, &stored);
            }
        }
    }

    /// Copies the saved bytes back into the destination an arm names, and
    /// empties the save so its release does nothing.
    fn restore_array_save(&mut self, indent: usize, target: &ArrayTarget, ty: &Ty, save: Option<&CExpr>) {
        if let Some(save) = save {
            self.copy_array(indent, target, address_of(save.clone()));
            self.emit_move_zero(save, ty);
        }
    }

    /// Empties the array `target` without a release.
    fn clear_array(&mut self, indent: usize, target: &ArrayTarget) {
        self.call_runtime(indent, "memset", vec![target.address.clone(), CExpr::integer(0), target.bytes.clone()]);
    }

    /// Copies the bytes at `source` into the array `target`.
    pub(super) fn copy_array(&mut self, indent: usize, target: &ArrayTarget, source: CExpr) {
        self.call_runtime(indent, "memcpy", vec![target.address.clone(), source, target.bytes.clone()]);
    }

    /// Empties the source of a fixed-array conditional arm after its bytes
    /// have moved to the destination.
    ///
    /// An owned arm is a move, so the destination and the arm must not both
    /// keep the same handles. The rendered arm is emptied after the copy, and
    /// a place arm empties through its own storage so the spelled slot is the
    /// one that is cleared.
    fn emit_fixed_array_arm_source_move(&mut self, arm: &Value, arm_c: &CExpr) {
        let source_ty = self.substitute(&arm.ty);
        let planned = self.arm_plan(arm).map(|plan| super::plan::clears(&plan.operations));
        if !self.planned_only(planned) {
            return;
        }
        self.emit_planned_take_capture(arm, &source_ty);
        if let ValueKind::Place(place) = &arm.kind {
            self.emit_move_zero_place(place, arm_c, &source_ty);
        } else {
            self.emit_move_zero(arm_c, &source_ty);
        }
    }
}
