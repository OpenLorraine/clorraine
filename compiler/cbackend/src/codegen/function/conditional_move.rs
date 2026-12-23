//! Owned conditional stores and the record of what a `take` consumed.

use clc_front::backend::ir::Value;
use clc_front::backend::types::Ty;

use super::super::ctree::expr::{BinaryToken, CExpr};
use super::super::ctree::ident::{CIdent, CTypeName};
use super::super::ctree::stmt::CStmt;
use super::super::ctree::ty::{CDeclarator, CType};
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
        let outer = self.open_capture(4, capture.as_ref());
        let condition = self.settled_condition(4, condition, capture.as_ref());
        // Each arm's work is recorded under its arm, at the conditional's own
        // operand site.
        self.branch(
            8,
            condition,
            |emitter| emitter.emit_conditional_move_arm(target_c, ty, then_value, save, element_target),
            |emitter| emitter.emit_conditional_move_arm(target_c, ty, else_value, save, element_target),
        );
        // An arm that consumes the destination through a raw pointer records
        // its alias only while the arm runs, so the saved subrange is checked
        // again after the branch. A condition take already settled it above;
        // the second clear is then a no-op.
        self.clear_consumed(4, capture.as_ref());
        self.take_capture = outer;
    }

    /// Declares the locals of `capture`, makes it live beside the captures of
    /// the enclosing stores, and returns those.
    pub(super) fn open_capture(&mut self, indent: usize, capture: Option<&TakeCapture>) -> Vec<TakeCapture> {
        if let Some(capture) = capture {
            for (ty, local) in [("bool", &capture.flag), ("unsigned long", &capture.offset), ("unsigned long", &capture.length)] {
                self.declare_builtin(indent, ty, local, CExpr::integer(0));
            }
        }
        let live = self.take_capture.iter().chain(capture).cloned().collect();
        std::mem::replace(&mut self.take_capture, live)
    }

    /// The condition of a store whose destination `capture` watches.
    ///
    /// The condition is evaluated once into a local so the consumed range is
    /// settled before the branches: that part of the save is cleared before an
    /// arm can restore or overwrite it. The local is unique because a source
    /// binding may already use the generated spelling. Without a capture the
    /// condition stands in the branch itself.
    pub(super) fn settled_condition(&mut self, indent: usize, condition: &Value, capture: Option<&TakeCapture>) -> CExpr {
        let condition = self.value(condition);
        if capture.is_none() {
            return condition;
        }
        let local = self.unique_local("__cl_cond");
        self.declare_builtin(indent, "bool", &local, condition);
        self.clear_consumed(indent, capture);
        CExpr::name(local)
    }

    /// Clears the part of the save that a `take` consumed, if one did: the
    /// callee has released it already.
    pub(super) fn clear_consumed(&mut self, indent: usize, capture: Option<&TakeCapture>) {
        let Some(capture) = capture else {
            return;
        };
        let body = self.nested(|emitter| {
            let bytes = CExpr::cast(CType::pointer(CType::name(CTypeName::builtin("char"))), CExpr::group(capture.save_base.clone()));
            let start = CExpr::binary(BinaryToken::Add, bytes, CExpr::group(CExpr::named(&capture.offset)));
            let length = CExpr::group(CExpr::named(&capture.length));
            emitter.call_runtime(indent + 4, "memset", vec![start, CExpr::integer(0), length]);
        });
        self.statement(CStmt::branch(indent, CExpr::named(&capture.flag), body, None));
    }

    /// Declares `local` with a type C itself defines.
    fn declare_builtin(&mut self, indent: usize, ty: &'static str, local: &CIdent, value: CExpr) {
        let declared = CDeclarator::named(CType::name(CTypeName::builtin(ty)), local.clone());
        self.statement(CStmt::declaration(indent, declared, Some(value)));
    }
}
