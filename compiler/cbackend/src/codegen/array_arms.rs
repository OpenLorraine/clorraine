//! The arms of an owned fixed-array conditional store.
//!
//! C cannot assign an array, so each arm's bytes travel with `memcpy`: an
//! arm that names the destination restores the save, a storage arm compares
//! the addresses first, a literal or a call fills statement-local storage
//! when it may read the destination, and a moved source is emptied. An arm
//! that may change the destination while it is evaluated takes the save
//! anew right before its bytes are copied in (#325).

use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::types::Ty;

use super::function::{target_object_text, ArrayTarget};
use super::types::declarator;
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
        save: Option<&str>,
        literal_self_read: bool,
    ) {
        let outer = self.store_ops.take();
        let saved = self.eager_guards;
        self.eager_guards = false;
        self.emit_fixed_array_assign_arm_at(target, ty, arm, save, literal_self_read);
        self.eager_guards = saved;
        self.store_ops = outer;
    }

    /// One arm of [`Self::emit_fixed_array_assign_arm`].
    fn emit_fixed_array_assign_arm_at(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        arm: &Value,
        save: Option<&str>,
        literal_self_read: bool,
    ) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("                if ({condition_c}) {{"));
            self.emit_fixed_array_assign_arm(
                target,
                ty,
                then_value,
                save,
                literal_self_read,
            );
            self.push("                } else {");
            self.emit_fixed_array_assign_arm(
                target,
                ty,
                else_value,
                save,
                literal_self_read,
            );
            self.push("                }");
            return;
        }
        if self.value(arm) == target.text {
            // The arm names the destination. Without a save the destination
            // already holds its own value; with one, the old value is restored
            // and the save emptied so the later release is a no-op.
            if let Some(save) = save {
                self.push(&format!(
                    "                memcpy({}, &({save}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(save, ty);
            }
            return;
        }
        // An arm whose rendered lvalue is the destination object itself is a
        // self-copy even when it spells the object through a different
        // address form (`*(&(a[i]))` against `a[i]`). The arm's guards still
        // run, the saved value is restored, and no aliasing copy is emitted.
        let arm_text = self.value(arm);
        if target_object_text(&target.text) == target_object_text(&arm_text) {
            self.emit_guards(arm);
            if let Some(save) = save {
                self.push(&format!(
                    "                memcpy({}, &({save}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(save, ty);
            }
            return;
        }
        // Every storage arm gets the runtime self-alias guard: an arm that
        // names the destination through another pointer or parameter spelling
        // restores the save instead of moving the bytes onto themselves.
        if save.is_some() && self.move_has_storage_root(arm) {
            // The arm may name the destination through another index spelling,
            // so the branch compares the storage addresses before copying.
            self.emit_guards(arm);
            let arm_c = self.value(arm);
            let arm_address = self.array_source_address(arm, &arm_c);
            self.push(&format!(
                // The arm may be an adjusted array parameter (a pointer) and
                // the target an array address; cast both to void for the
                // comparison so the strict C build stays warning-free.
                "                if (((void *)({arm_address})) == ((void *)({}))) {{",
                target.address
            ));
            if let Some(save) = save {
                self.push(&format!(
                    "                    memcpy({}, &({save}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(save, ty);
            }
            self.push("                } else {");
            self.push(&format!(
                "                    memcpy({}, {arm_address}, {});",
                target.address, target.bytes
            ));
            // A distinct arm is a move: the bytes travel to the destination
            // and the source is emptied, exactly as the general arm does.
            self.emit_fixed_array_arm_source_move(arm, &arm_c);
            self.push("                }");
            return;
        }
        match &arm.kind {
            ValueKind::ArrayLit { elements, fill } => {
                let refresh = self.refreshed_save(arm, &target.text, save).is_some();
                if literal_self_read || refresh {
                    // Every element must read the old destination, or an
                    // element call may change it through a raw alias, so the
                    // literal is evaluated into a zeroed temporary before the
                    // bytes are copied in.
                    let rhs = self.unique_local("__cl_rhs");
                    self.push(&format!(
                        "                {} = {};",
                        declarator(ty, &rhs, self.types),
                        self.empty_state(ty)
                    ));
                    let rhs_target = ArrayTarget::object(&rhs);
                    self.emit_array_assign_to(&rhs_target, ty, elements, fill, false);
                    self.refresh_array_save(arm, target, save);
                    self.push(&format!(
                        "                memcpy({}, &({rhs}), {});",
                        target.address, target.bytes
                    ));
                    self.push(&format!(
                        "                memset(&({rhs}), 0, {});",
                        target.bytes
                    ));
                } else {
                    self.emit_array_assign_to(target, ty, elements, fill, false);
                }
            }
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                let temp = self.unique_local("__cl_arm");
                self.push(&format!(
                    "                {} = {};",
                    declarator(ty, &temp, self.types),
                    self.empty_state(ty)
                ));
                if let Some(receiver) = receiver.as_deref() {
                    self.emit_guards(receiver);
                }
                for arg in args {
                    self.emit_guards(arg);
                }
                let call = self.call_with_destination_form(self.call_form(arm),
                    callee,
                    &self.value_call_type_args(arm, type_args),
                    args,
                    receiver.as_deref(),
                    &temp,
                );
                self.push(&format!("                {call};"));
                self.refresh_array_save(arm, target, save);
                self.push(&format!(
                    "                memcpy({}, &({temp}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(&temp, ty);
            }
            ValueKind::ClosureCall { callable, args } => {
                let temp = self.unique_local("__cl_arm");
                self.push(&format!(
                    "                {} = {};",
                    declarator(ty, &temp, self.types),
                    self.empty_state(ty)
                ));
                self.emit_guards(callable);
                for arg in args {
                    self.emit_guards(arg);
                }
                let call = self.closure_call_with_destination(arm, callable, args, Some(&temp));
                self.push(&format!("                {call};"));
                self.refresh_array_save(arm, target, save);
                self.push(&format!(
                    "                memcpy({}, &({temp}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(&temp, ty);
            }
            _ => {
                self.emit_guards(arm);
                self.refresh_array_save(arm, target, save);
                let arm_c = self.store_text(arm, ty);
                let source = self.array_source_address(arm, &arm_c);
                self.push(&format!(
                    "                memcpy({}, {source}, {});",
                    target.address, target.bytes
                ));
                // An owned arm is a move: the bytes travel to the destination
                // and the source is emptied, so only the chosen arm is moved.
                self.emit_fixed_array_arm_source_move(arm, &arm_c);
            }
        }
    }

    /// Empties the source of a fixed-array conditional arm after its bytes
    /// have moved to the destination.
    ///
    /// An owned arm is a move, so the destination and the arm must not both
    /// keep the same handles. The rendered arm is emptied after the copy, and
    /// a place arm empties through its own storage so the spelled slot is the
    /// one that is cleared.
    fn emit_fixed_array_arm_source_move(&mut self, arm: &Value, arm_c: &str) {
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
