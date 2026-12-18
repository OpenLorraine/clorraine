//! Expression-form conditional moves and consumed arm stores.


use clc_front::backend::ir::{Value, ValueKind, TemplatePart};
use clc_front::backend::ast::UnaryOp;
use clc_front::backend::types::Ty;

use super::super::{Emitter, TakeCapture};
use super::queries::place_may_overlap;
impl<'a> Emitter<'a> {
    /// Emits an owned conditional store through one branch per arm.
    ///
    /// The destination is saved first, because an arm may name it: that arm
    /// restores the saved value and empties the save, so the single release
    /// after the branch is a no-op. A fresh destination saves its empty state,
    /// which releases nothing. Only the chosen arm's source is evaluated and
    /// emptied, so the destination owns exactly one value.
    pub(in crate::codegen) fn emit_conditional_move_assign(
        &mut self,
        target_c: &str,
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
    pub(in crate::codegen) fn emit_conditional_move_store(
        &mut self,
        target_c: &str,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
        save: Option<&str>,
        element_target: bool,
    ) {
        // A raw-deref `take` in the condition or either arm may consume the
        // value the store saved. The taken value records an alias flag in the
        // same comma sequence that empties its pointee, so the flag is set
        // only when that take actually ran and its address named the
        // destination. The store then zeroes the save before either arm runs,
        // exactly when the callee already freed the saved storage.
        let mut pointees = Vec::new();
        self.consumed_pointees(condition, &mut pointees);
        self.consumed_pointees(then_value, &mut pointees);
        self.consumed_pointees(else_value, &mut pointees);
        // A named-place take of the destination is a place move-out, not a
        // raw-deref value move-out. It may sit in a short-circuit right or an
        // arm, so its own runtime move-out records the flag; the save must not
        // be cleared statically.
        let place_consumed = save.is_some()
            && (self.arm_consumes_target(condition, target_c)
                || self.arm_consumes_target(then_value, target_c)
                || self.arm_consumes_target(else_value, target_c));
        let planned_capture = self.conditional_of_arm(then_value).map(|plan| plan.consumed_range);
        let capture = save.and_then(|save| {
            let owns = self.planned_or(planned_capture, || place_consumed
                || pointees
                    .iter()
                    .any(|pointee| self.init_carries_owner(pointee)));
            owns.then(|| TakeCapture {
                flag: self.unique_local("__cl_take_alias"),
                address: format!("&({target_c})"),
                save_base: format!("&({save})"),
                save_bytes: format!("sizeof({save})"),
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
        self.emit_guards(condition);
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

    /// True when evaluating a value consumes the destination lvalue through a
    /// deferred `take` move-out.
    ///
    /// The scan walks the whole subtree, because a `take` call inside a
    /// condition or a nested arm consumes the destination before the branch
    /// that stores the new value runs. The comparison is on the rendered C
    /// lvalue, so it matches the branch store's own target spelling.
    pub(in crate::codegen) fn arm_consumes_target(&self, value: &Value, target_c: &str) -> bool {
        self.arm_consumes_target_in(value, target_c, false)
    }

    /// The recursive walk behind [`Self::arm_consumes_target`].
    ///
    /// `materialized` is true inside a materialization: a taken conditional's
    /// selected place arm is moved into the temporary, so it leaves the
    /// caller's slot empty. A bare place outside one is only a read.
    pub(in crate::codegen) fn arm_consumes_target_in(
        &self,
        value: &Value,
        target_c: &str,
        materialized: bool,
    ) -> bool {
        match &value.kind {
            ValueKind::Materialize {
                value: inner,
                move_outs,
                value_move_outs,
                ..
            } => {
                // Any owning take in a guarded operand may name the
                // destination through another spelling (an array parameter, a
                // raw alias); create the capture and let the runtime range
                // comparison decide. A skipped take leaves the flag clear.
                if !move_outs.is_empty() || !value_move_outs.is_empty() {
                    return true;
                }
                self.arm_consumes_target_in(inner, target_c, true)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.arm_consumes_target_in(condition, target_c, materialized)
                    || self.arm_consumes_target_in(then_value, target_c, materialized)
                    || self.arm_consumes_target_in(else_value, target_c, materialized)
            }
            ValueKind::Place(place) => {
                materialized && place_may_overlap(&self.place(place), target_c)
            }
            ValueKind::Member { base, .. } => {
                self.arm_consumes_target_in(base, target_c, materialized)
            }
            ValueKind::Index { base, index } => {
                self.arm_consumes_target_in(base, target_c, materialized)
                    || self.arm_consumes_target_in(index, target_c, materialized)
            }
            ValueKind::Unary { operand, .. } => {
                self.arm_consumes_target_in(operand, target_c, materialized)
            }
            ValueKind::Binary { left, right, .. } => {
                self.arm_consumes_target_in(left, target_c, materialized)
                    || self.arm_consumes_target_in(right, target_c, materialized)
            }
            ValueKind::Cast { value: inner, .. } => {
                self.arm_consumes_target_in(inner, target_c, materialized)
            }
            ValueKind::Call { args, receiver, .. } => {
                receiver.as_deref().is_some_and(|receiver| {
                    self.arm_consumes_target_in(receiver, target_c, materialized)
                }) || args
                    .iter()
                    .any(|arg| self.arm_consumes_target_in(arg, target_c, materialized))
            }
            ValueKind::Text { value: inner, .. } => {
                self.arm_consumes_target_in(inner, target_c, materialized)
            }
            ValueKind::Intrinsic { args, .. } => args
                .iter()
                .any(|arg| self.arm_consumes_target_in(arg, target_c, materialized)),
            ValueKind::Len { value: inner, .. } => {
                self.arm_consumes_target_in(inner, target_c, materialized)
            }
            ValueKind::RawView { pointer, length, .. } => {
                self.arm_consumes_target_in(pointer, target_c, materialized)
                    || self.arm_consumes_target_in(length, target_c, materialized)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.arm_consumes_target_in(source, target_c, materialized)
                    || self.arm_consumes_target_in(lo, target_c, materialized)
                    || self.arm_consumes_target_in(hi, target_c, materialized)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| self.arm_consumes_target_in(field, target_c, materialized)),
            ValueKind::ArrayLit { elements, fill } => {
                elements
                    .iter()
                    .any(|element| self.arm_consumes_target_in(element, target_c, materialized))
                    || fill.as_deref().is_some_and(|fill| {
                        self.arm_consumes_target_in(fill, target_c, materialized)
                    })
            }
            ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
                TemplatePart::Literal(_) => false,
                TemplatePart::Placeholder { value: inner, .. } => {
                    self.arm_consumes_target_in(inner, target_c, materialized)
                }
            }),
            ValueKind::Closure { captures, .. } => captures
                .iter()
                .any(|capture| self.arm_consumes_target_in(capture, target_c, materialized)),
            ValueKind::ClosureCall { callable, args } => {
                self.arm_consumes_target_in(callable, target_c, materialized)
                    || args
                        .iter()
                        .any(|arg| self.arm_consumes_target_in(arg, target_c, materialized))
            }
            _ => false,
        }
    }

    /// Collects the raw-deref pointees a conditional store's values consume.
    ///
    /// A `take` argument through a raw pointer records its taken value on the
    /// call's deferred materialization. When that call sits in the store's
    /// condition or either arm, the taken value may name the store's own
    /// destination, so the store must know whether the call actually ran
    /// before it trusts the saved old value. The walk visits every child — the
    /// right operand of `||` and the arms of `?:` included — because the
    /// alias flag is recorded at the move-out itself, so a skipped path simply
    /// leaves the flag clear. The flag is never inferred from the condition's
    /// shape.
    pub(in crate::codegen) fn consumed_pointees<'v>(&self, value: &'v Value, out: &mut Vec<&'v Value>) {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.consumed_pointees(condition, out);
                self.consumed_pointees(then_value, out);
                self.consumed_pointees(else_value, out);
            }
            ValueKind::Materialize {
                value: inner,
                value_move_outs,
                ..
            } => {
                out.extend(value_move_outs.iter());
                self.consumed_pointees(inner, out);
            }
            ValueKind::DiscardThen { value: inner, .. } => self.consumed_pointees(inner, out),
            ValueKind::Binary { left, right, .. } => {
                self.consumed_pointees(left, out);
                self.consumed_pointees(right, out);
            }
            ValueKind::Member { base, .. } => self.consumed_pointees(base, out),
            ValueKind::Index { base, index } => {
                self.consumed_pointees(base, out);
                self.consumed_pointees(index, out);
            }
            ValueKind::Unary { op, operand } => {
                if matches!(op, UnaryOp::Deref) {
                    out.push(value);
                } else {
                    self.consumed_pointees(operand, out);
                }
            }
            ValueKind::Cast { value: inner, .. } => self.consumed_pointees(inner, out),
            ValueKind::Call { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    self.consumed_pointees(receiver, out);
                }
                for arg in args {
                    self.consumed_pointees(arg, out);
                }
            }
            ValueKind::Text { value: inner, .. } => self.consumed_pointees(inner, out),
            ValueKind::Intrinsic { args, .. } => {
                for arg in args {
                    self.consumed_pointees(arg, out);
                }
            }
            ValueKind::Len { value: inner, .. } => self.consumed_pointees(inner, out),
            ValueKind::RawView { pointer, length, .. } => {
                self.consumed_pointees(pointer, out);
                self.consumed_pointees(length, out);
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.consumed_pointees(source, out);
                self.consumed_pointees(lo, out);
                self.consumed_pointees(hi, out);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.consumed_pointees(field, out);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.consumed_pointees(element, out);
                }
                if let Some(fill) = fill {
                    self.consumed_pointees(fill, out);
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                for piece in pieces {
                    if let TemplatePart::Placeholder { value: inner, .. } = piece {
                        self.consumed_pointees(inner, out);
                    }
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.consumed_pointees(capture, out);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.consumed_pointees(callable, out);
                for arg in args {
                    self.consumed_pointees(arg, out);
                }
            }
            _ => {}
        }
    }

}
