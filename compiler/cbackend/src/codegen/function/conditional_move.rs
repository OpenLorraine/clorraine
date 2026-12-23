//! Expression-form conditional moves and consumed arm stores.


use clc_front::backend::ir::Value;
use clc_front::backend::types::Ty;

use super::super::ctree::expr::CExpr;
use super::super::render::address_of;
use super::super::{Emitter, TakeCapture};
impl<'a> Emitter<'a> {
    /// Emits an owned conditional store through one branch per arm.
    ///
    /// The destination is saved first, because an arm may name it: that arm
    /// restores the saved value and empties the save, so the single release
    /// after the branch is a no-op. A fresh destination saves its empty state,
    /// which releases nothing. Only the chosen arm's source is evaluated and
    /// emptied, so the destination owns exactly one value.
    pub(in crate::codegen) fn emit_planned_conditional_assign(
        &mut self,
        target_c: &CExpr,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
    ) {
        self.emit_conditional_move_assign_for(
            target_c,
            ty,
            condition,
            then_value,
            else_value,
            false,
        );
    }


    /// Emits the branch of an owned conditional store into a rendered lvalue.
    ///
    /// The condition is evaluated once before the branch. Each arm is emitted
    /// by [`Self::emit_conditional_move_arm`]; a nested conditional recurses
    /// through the same rule, so the arm that runs is the only one evaluated.
    pub(in crate::codegen) fn emit_planned_conditional_store(
        &mut self,
        target_c: &CExpr,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
        save: Option<&CExpr>,
        element_target: bool,
    ) {
        // A raw-deref `take` in the condition or either arm may consume the
        // value the store saved. The taken value records an alias flag in the
        // same comma sequence that empties its pointee, so the flag is set
        // only when that take actually ran and its address named the
        // destination. The store then zeroes the save before either arm runs,
        // exactly when the callee already freed the saved storage.
        let planned_capture = self.conditional_of_arm(then_value).map(|plan| plan.consumed_range);
        let capture = save.and_then(|save| {
            let owns = self.planned_only(planned_capture);
            owns.then(|| TakeCapture {
                flag: self.unique_local("__cl_take_alias"),
                address: address_of(target_c.clone()),
                save_base: address_of(save.clone()),
                save_bytes: CExpr::size_of(save.clone()),
                offset: self.unique_local("__cl_take_off"),
                length: self.unique_local("__cl_take_len"),
            })
        });
        let has_capture = capture.is_some();
        if let Some(capture) = &capture {
            self.push(&format!("    bool {} = 0;", capture.flag));
            self.push(&format!("    unsigned long {} = 0;", capture.offset));
            self.push(&format!("    unsigned long {} = 0;", capture.length));
        }
        let alias_capture = capture.clone();
        let mut live_captures = self.take_capture.clone();
        if let Some(capture) = capture {
            live_captures.push(capture);
        }
        let saved_capture = std::mem::replace(&mut self.take_capture, live_captures);
        let condition_c = self.value(condition);
        if has_capture {
            // The condition is evaluated once into a local so the alias range
            // is settled before the branches: the consumed subrange of the
            // save is cleared before an arm can restore or overwrite it. The
            // local is unique because a source binding may already use the
            // generated spelling.
            let cond_local = self.unique_local("__cl_cond");
            self.push(&format!("    bool {cond_local} = {condition_c};"));
            if let Some(capture) = &alias_capture {
                self.push(&format!("    if ({}) {{", capture.flag));
                self.push(&format!(
                    "        memset((char *)({}) + ({}), 0, ({}));",
                    capture.save_base, capture.offset, capture.length
                ));
                self.push("    }");
            }
            self.push(&format!("        if ({cond_local}) {{"));
        } else {
            self.push(&format!("        if ({condition_c}) {{"));
        }
        // Each arm's work is recorded under its arm, at the conditional's own
        // operand site.
        self.emit_conditional_move_arm(target_c, ty, then_value, save, element_target);
        self.push("        } else {");
        self.emit_conditional_move_arm(target_c, ty, else_value, save, element_target);
        self.push("        }");
        // An arm that consumes the destination through a raw pointer records
        // its alias only while the arm runs, so the saved subrange is checked
        // again after the branch. A condition take already settled it above;
        // the second clear is then a no-op.
        if let Some(capture) = &alias_capture {
            self.push(&format!("    if ({}) {{", capture.flag));
            self.push(&format!(
                "        memset((char *)({}) + ({}), 0, ({}));",
                capture.save_base, capture.offset, capture.length
            ));
            self.push("    }");
        }
        self.take_capture = saved_capture;
    }

}
