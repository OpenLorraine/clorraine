//! Take-alias moves, address helpers and arm source moves.


use clc_front::backend::ir::{self, Place, Value, ValueKind};
use clc_front::backend::ast::UnaryOp;
use clc_front::backend::types::Ty;

use super::super::types::declarator;
use super::super::Emitter;
use super::queries::{arm_has_storage_root, value_moves_pointee};
impl<'a> Emitter<'a> {
    /// The rendered address of a consumed raw-deref value.
    ///
    /// A bare `*p` names the whole pointee, whose address is the pointer
    /// value; a projected `(*p).name` or `(*p).items[i]` names one member or
    /// element, whose address is taken from the projection. The store compares
    /// this address with the saved destination, so only a value of the
    /// destination's own type is a candidate (the caller filters by type).
    pub(in crate::codegen) fn deref_value_address(&self, value: &Value) -> Option<String> {
        match &value.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => Some(self.value(operand)),
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                // A projection rooted in a call result has no storage the
                // guard could name: `&(<call>().field)` is not an lvalue, and
                // re-rendering the call in a guard would repeat its effects.
                if Self::value_is_addressable(value) {
                    Some(format!("&({})", self.value(value)))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// True when a value's projection has storage whose address is legal.
    ///
    /// A call result and a conditional whose arms are not both places are
    /// rvalues: `&(<fresh>.field)` is not a C lvalue, and re-rendering the
    /// expression in a guard would repeat its call effects. A place, a
    /// dereference, and a conditional of two places are addressable.
    pub(in crate::codegen) fn value_is_addressable(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_)
            | ValueKind::Temp(_)
            | ValueKind::Materialize { .. }
            | ValueKind::Aggregate => true,
            ValueKind::Unary {
                op: UnaryOp::Deref,
                ..
            } => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                Self::value_is_addressable(base)
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                Self::value_is_addressable(then_value) && Self::value_is_addressable(else_value)
            }
            _ => false,
        }
    }

    /// The address of a consumed value for the take-alias capture.
    ///
    /// A raw-deref take names its pointee through the pointer; a named-place
    /// take names the place itself. A fixed-array parameter already is the
    /// array's address, so it takes no address-of operator.
    pub(in crate::codegen) fn take_alias_address(&self, value: &Value) -> Option<String> {
        match &value.kind {
            ValueKind::Place(place) => {
                Some(self.array_source_address(value, &self.place(place)))
            }
            _ => self.deref_value_address(value),
        }
    }

    /// Records whether a consumed taken value names a conditional store's
    /// saved destination.
    ///
    /// Only the `take` move-out paths call this. A plain arm source move or a
    /// store's own source copy does not consume the save, so it must not set
    /// the flag. The comparison uses the taken value's address and every live
    /// capture's destination range through integer addresses, so a raw pointer
    /// cast that reaches a destination through a different nominal type is
    /// still recognized and an unrelated object simply compares unequal.
    pub(in crate::codegen) fn emit_take_alias(&mut self, value: &Value, ty: &Ty) {
        let captures = self.take_capture.clone();
        if captures.is_empty() {
            return;
        }
        let Some(address) = self.take_alias_address(value) else {
            return;
        };
        let source = format!("((unsigned long)({address}))");
        // A C-adjusted array parameter's name is the array address, so
        // `sizeof(*address)` measures one element; use the whole array extent.
        let source_size = if ty.is_fixed_array() {
            match &value.kind {
                ValueKind::Place(place) if self.is_array_param_place(place) => {
                    self.array_param_bytes(&self.place(place), ty)
                }
                _ => format!("sizeof(*({address}))"),
            }
        } else {
            format!("sizeof(*({address}))")
        };
        let source_end = format!("({source} + (unsigned long)({source_size}))");
        for capture in &captures {
            if address == capture.address {
                // The named place is the destination itself; a runtime
                // comparison would compare the same expression and trip the
                // strict build's tautological-compare warning.
                self.push(&format!("    {} = 1;", capture.flag));
                self.push(&format!("    {} = 0;", capture.offset));
                self.push(&format!("    {} = {};", capture.length, capture.save_bytes));
                continue;
            }
            let destination = format!("((unsigned long)({}))", capture.address);
            let destination_end =
                format!("({destination} + (unsigned long)({}))", capture.save_bytes);
            let contains = format!(
                "((({source} >= {destination}) && ({source} < {destination_end})) || \
                 (({destination} >= {source}) && ({destination} < {source_end})))"
            );
            let start = format!("(({source} > {destination}) ? {source} : {destination})");
            let end =
                format!("(({source_end} < {destination_end}) ? {source_end} : {destination_end})");
            self.push(&format!("    if ({contains}) {{"));
            self.push(&format!("        {} = 1;", capture.flag));
            self.push(&format!(
                "        {} = ({start}) - ({destination});",
                capture.offset
            ));
            self.push(&format!(
                "        {} = ({end}) - ({start});",
                capture.length
            ));
            self.push("    }");
        }
    }

    /// Empties the storage an arm's rendered value copied into the destination.
    ///
    /// A place or compiler temporary is copied and then zeroed, so the
    /// destination is the only owner. A composite value is rendered as an
    /// initializer that copies every storage-reading field, so each such source
    /// is emptied after the store; a fresh call or literal field has no caller
    /// storage to empty. A nested conditional empties only the arm its
    /// condition selects. This is what makes the statement-end release of a
    /// copied transfer temporary a no-op.
    pub(in crate::codegen) fn emit_arm_source_moves(&mut self, arm: &Value, ty: &Ty) {
        self.emit_arm_source_moves_with_target(arm, ty, None, None);
    }

    /// Emits an arm source move, restoring the save on a raw self-alias.
    ///
    /// A raw-deref arm source may name the same storage as the destination
    /// (`v = g ? (*p) : y` with `p = &v`). The arm store is then a self-copy,
    /// and emptying the source would empty the destination itself. The save is
    /// the duplicate owner in that case, so it is cleared and the source stays
    /// intact; every other source is emptied normally.
    pub(in crate::codegen) fn emit_arm_source_moves_with_target(
        &mut self,
        arm: &Value,
        ty: &Ty,
        target: Option<&str>,
        save: Option<&str>,
    ) {
        // A null-shaped arm lowers to the destination's own empty value, so it
        // read no storage the store must empty.
        if self.carries_null_shape(arm) && self.carries_null_value(ty) {
            return;
        }
        // A raw-deref source moves the pointee into the destination. Every
        // live conditional save whose storage contains that pointee is
        // consumed, even when the source move belongs to a nested store.
        if value_moves_pointee(arm) {
            self.emit_take_alias(arm, ty);
        }
        let self_alias = target.zip(save).and_then(|(target, save)| {
            self.deref_value_address(arm)
                .map(|address| (address, target.to_owned(), save.to_owned()))
        });
        if let Some((address, target, _)) = &self_alias {
            self.push(&format!(
                "    if (((void *)({address})) == ((void *)(&({target})))) {{"
            ));
            if let Some(save) = save {
                self.emit_move_zero(save, ty);
            }
            self.push("    } else {");
        }
        // A source is emptied where its plan empties it: in a body, the
        // operations of the arm or the nested value being moved; in a module
        // initializer, the plan's emptyings of its own slots.
        let planned_source = if self.body_plan.is_some() {
            self.planned_only(
                self.arm_plan(arm)
                    .map(|plan| super::super::plan::clears(&plan.operations))
                    .or_else(|| self.part_plan(arm).map(super::super::plan::clears)),
            )
        } else {
            true
        };
        match &arm.kind {
            ValueKind::Place(place) if planned_source => {
                let source = self.value(arm);
                self.emit_move_zero_place(place, &source, ty);
            }
            ValueKind::Temp(_) | ValueKind::Materialize { .. } => {
                let source = self.value(arm);
                self.emit_move_zero(&source, ty);
            }
            // A raw-deref read used as a store value moves the pointee: the
            // source is emptied through its own address, exactly as a named
            // place source is emptied, so only the destination owns the value.
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let source = format!("*({})", self.value(operand));
                self.emit_move_zero(&source, ty);
            }
            // A projection is a move source only when it roots at storage the
            // caller owns; a field of a fresh call result has no caller
            // storage to empty.
            ValueKind::Member { .. } | ValueKind::Index { .. }
                if arm_has_storage_root(arm) && planned_source =>
            {
                let source = self.value(arm);
                self.emit_move_zero(&source, ty);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    let field_ty = self.substitute(&field.ty);
                    if self.planned_or(self.part_owned(field), || self.init_carries_owner(field)) {
                        self.emit_arm_source_moves(field, &field_ty);
                    }
                }
            }
            _ => {}
        }
        if self_alias.is_some() {
            self.push("    }");
        }
    }

    /// Emits a fixed-array assignment whose right-hand side is a call.
    ///
    /// A by-value fixed-array call writes through a hidden trailing
    /// out-parameter, so the result needs storage before the target is
    /// released. The call runs into a fresh statement-local temporary first,
    /// because the callee may read the target (`s = dup(borrow s)`); the old
    /// target is then released and the temporary is moved into it by byte
    /// copy, mirroring a fixed-array [`Statement::Move`]. The temporary is
    /// zeroed afterwards so its handles are not released a second time.
    pub(in crate::codegen) fn emit_fixed_array_call_assign(
        &mut self,
        span: clc_front::backend::span::Span,
        target: &Place,
        ty: &Ty,
        callee: &str,
        type_args: &[Ty],
        args: &[ir::Value],
        receiver: Option<&ir::Value>,
    ) {
        self.emit_line_directive(span);
        // An argument's guards (bounds, division, float, slice) run before the
        // call, exactly as they do on the ordinary call path; the call may only
        // execute once its arguments are known to be valid. A callable field's
        // receiver is guarded the same way, so a runtime receiver index traps
        // before the call.
        if let Some(receiver) = receiver {
            self.emit_guards(receiver);
        }
        for arg in args {
            self.emit_guards(arg);
        }
        let fresh_temp = matches!(target.base, ir::PlaceBase::Temp(_)) && target.projections.is_empty();
        if fresh_temp {
            self.emit_reassigned_target_drop(target);
        }
        let temp = self.unique_local("__cl_call");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &temp, self.types),
            self.empty_state(ty)
        ));
        let call = self.call_with_destination(callee, type_args, args, receiver, &temp);
        self.push(&format!("        {call};"));
        if !fresh_temp {
            self.emit_reassigned_target_drop(target);
        }
        let target_c = self.place(target);
        let target = self.array_target(target, &target_c);
        self.push(&format!(
            "        memcpy({}, &({temp}), {});",
            target.address, target.bytes
        ));
        self.emit_move_zero(&temp, ty);
        self.push("    }");
    }

}
