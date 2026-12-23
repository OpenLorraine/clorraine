//! Take-alias moves, address helpers and arm source moves.

use clc_front::backend::ir::{self, Place, Value, ValueKind};
use clc_front::backend::ast::UnaryOp;
use clc_front::backend::types::Ty;

use super::super::ctree::expr::{same_c, BinaryToken, CExpr};
use super::super::ctree::stmt::CStmt;
use super::super::render::{address_of, builtin_cast, pointee, same_address};
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// The rendered address of a consumed raw-deref value.
    ///
    /// A bare `*p` names the whole pointee, whose address is the pointer
    /// value; a projected `(*p).name` or `(*p).items[i]` names one member or
    /// element, whose address is taken from the projection. The store compares
    /// this address with the saved destination, so only a value of the
    /// destination's own type is a candidate (the caller filters by type).
    pub(in crate::codegen) fn deref_value_address(&self, value: &Value) -> Option<CExpr> {
        match &value.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => Some(self.value(operand)),
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                // A projection rooted in a call result has no storage an
                // address check could name: `&(<call>().field)` is not an
                // lvalue, and re-rendering the call would repeat its effects.
                if Self::value_is_addressable(value) {
                    Some(address_of(self.value(value)))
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
    /// expression in an address comparison would repeat its call effects. A
    /// place, a dereference, and a conditional of two places are addressable.
    pub(in crate::codegen) fn value_is_addressable(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_)
            | ValueKind::Temp(_)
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
    pub(in crate::codegen) fn take_capture_address(&self, value: &Value) -> Option<CExpr> {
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
    pub(in crate::codegen) fn emit_planned_take_capture(&mut self, value: &Value, ty: &Ty) {
        let captures = self.take_capture.clone();
        if captures.is_empty() {
            return;
        }
        let Some(address) = self.take_capture_address(value) else {
            return;
        };
        // A C-adjusted array parameter's name is the array address, so
        // `sizeof(*address)` measures one element; use the whole array extent.
        let source_size = match &value.kind {
            ValueKind::Place(place) if ty.is_fixed_array() && self.is_array_param_place(place) => {
                self.array_param_bytes(&self.place(place), ty)
            }
            _ => CExpr::size_of(pointee(address.clone())),
        };
        let source = Extent::new(address.clone(), source_size);
        for capture in &captures {
            let set = |emitter: &mut Self, indent, offset, length| {
                emitter.assign(indent, CExpr::named(&capture.flag), CExpr::integer(1));
                emitter.assign(indent, CExpr::named(&capture.offset), offset);
                emitter.assign(indent, CExpr::named(&capture.length), length);
            };
            if same_c(&address, &capture.address) {
                // The named place is the destination itself; a runtime
                // comparison would compare the same expression and trip the
                // strict build's tautological-compare warning.
                set(self, 4, CExpr::integer(0), capture.save_bytes.clone());
                continue;
            }
            let destination = Extent::new(capture.address.clone(), capture.save_bytes.clone());
            let start = pick(BinaryToken::Greater, &source.start, &destination.start);
            let end = pick(BinaryToken::Less, &source.end, &destination.end);
            let distance = |to: &CExpr, from: &CExpr| {
                CExpr::binary(BinaryToken::Subtract, CExpr::group(to.clone()), CExpr::group(from.clone()))
            };
            let body = self.nested(|emitter| set(emitter, 8, distance(&start, &destination.start), distance(&end, &start)));
            self.statement(CStmt::branch(4, source.meets(&destination), body, None));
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
        target: Option<&CExpr>,
        save: Option<&CExpr>,
    ) {
        // A null-shaped arm lowers to the destination's own empty value, so it
        // read no storage the store must empty.
        if self.carries_null_shape(arm) && self.carries_null_value(ty) {
            return;
        }
        // A raw-deref source moves the pointee into the destination. Every
        // live conditional save whose storage contains that pointee is
        // consumed, even when the source move belongs to a nested store.
        if self.move_moves_pointee(arm) {
            self.emit_planned_take_capture(arm, ty);
        }
        let self_alias = target.zip(save).and_then(|(target, save)| {
            self.deref_value_address(arm).map(|address| (same_address(address, address_of(target.clone())), save))
        });
        match self_alias {
            Some((aliased, save)) => self.branch(
                4,
                aliased,
                |emitter| emitter.emit_move_zero(save, ty),
                |emitter| emitter.empty_arm_source(arm, ty),
            ),
            None => self.empty_arm_source(arm, ty),
        }
    }

    /// Empties the storage of the arm `arm` where its plan does.
    fn empty_arm_source(&mut self, arm: &Value, ty: &Ty) {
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
            ValueKind::Temp(_) => {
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
                let source = pointee(self.value(operand));
                self.emit_move_zero(&source, ty);
            }
            // A projection is a move source only when it roots at storage the
            // caller owns; a field of a fresh call result has no caller
            // storage to empty.
            ValueKind::Member { .. } | ValueKind::Index { .. }
                if self.move_has_storage_root(arm) && planned_source =>
            {
                let source = self.value(arm);
                self.emit_move_zero(&source, ty);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    let field_ty = self.substitute(&field.ty);
                    if self.planned_only(self.part_owned(field)) {
                        self.emit_arm_source_moves(field, &field_ty);
                    }
                }
            }
            _ => {}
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
        form: Option<&ir::CallForm>,
        callee: &str,
        type_args: &[Ty],
        args: &[ir::Value],
        receiver: Option<&ir::Value>,
    ) {
        self.emit_statement_line(span);
        let fresh_temp = matches!(target.base, ir::PlaceBase::Temp(_)) && target.projections.is_empty();
        if fresh_temp {
            self.emit_reassigned_target_drop(target);
        }
        let temp = self.unique_local("__cl_call");
        let result = CExpr::named(&temp);
        self.block(4, |emitter| {
            emitter.declare(8, ty, &temp, emitter.empty_value(ty));
            let destination = Some(result.clone());
            let call = match args.split_first() {
                Some((callable, call_args)) if callee == "$cl_closure_call__" && receiver.is_none() => {
                    emitter.call_closure(form, callable, call_args, destination)
                }
                _ => emitter.call(None, callee, type_args, args, receiver, destination),
            };
            emitter.statement(CStmt::expression(8, call));
            if !fresh_temp {
                emitter.emit_reassigned_target_drop(target);
            }
            let target = emitter.array_target(target, &emitter.place(target));
            emitter.copy_array(8, &target, address_of(result.clone()));
            emitter.emit_move_zero(&result, ty);
        });
    }
}

/// The bytes of an object as a range of integer addresses.
struct Extent {
    /// The address of the first byte.
    start: CExpr,
    /// The address after the last byte.
    end: CExpr,
}

impl Extent {
    /// The `bytes` bytes from `address` on.
    fn new(address: CExpr, bytes: CExpr) -> Self {
        let integer = |value| builtin_cast("unsigned long", CExpr::group(value));
        let start = CExpr::group(integer(address));
        let end = CExpr::group(CExpr::binary(BinaryToken::Add, start.clone(), integer(bytes)));
        Self { start, end }
    }

    /// Whether the two ranges share a byte: one starts inside the other.
    fn meets(&self, other: &Self) -> CExpr {
        let starts_in = |inner: &Self, outer: &Self| {
            let after = CExpr::group(CExpr::binary(BinaryToken::GreaterEqual, inner.start.clone(), outer.start.clone()));
            let before = CExpr::group(CExpr::binary(BinaryToken::Less, inner.start.clone(), outer.end.clone()));
            CExpr::group(CExpr::binary(BinaryToken::LogicalAnd, after, before))
        };
        CExpr::group(CExpr::binary(BinaryToken::LogicalOr, starts_in(self, other), starts_in(other, self)))
    }
}

/// `left` when it compares so with `right`, otherwise `right`.
fn pick(comparison: BinaryToken, left: &CExpr, right: &CExpr) -> CExpr {
    let test = CExpr::group(CExpr::binary(comparison, left.clone(), right.clone()));
    CExpr::group(CExpr::conditional(test, left.clone(), right.clone()))
}
