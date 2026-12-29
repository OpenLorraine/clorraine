//! Function-body emission from the typed control-flow IR.
//!
//! This module owns the function prologue, the hoisted local declarations, the
//! statements with a run-time effect, and the local-read analysis used to mark
//! an unused local. The cleanup ladder and the block walk live in the sibling
//! [`super::cleanup`] module, the drop lowering in [`super::drop`], and the
//! structured control-flow walk in [`super::control`].
//!
//! Locals are hoisted to the top of the function with their empty-state
//! initializer, so a cleanup path may reference any of them. The type of every
//! place and value is read from the typed IR rather than re-inferred, and every
//! statement is attributed to its source line with a `#line` directive.



/// A byte fill covering at least this many slots is emitted as one memset.
const FILL_COMPACT_THRESHOLD: usize = 16;
/// A non-byte fill covering at least this many slots is emitted as one loop.
/// The loop saves code size but is slower than unrolled stores, so the
/// threshold is higher than the memset threshold.
const FILL_LOOP_THRESHOLD: usize = 64;


use clc_ir::graph;
use clc_ir::graph::{Place, Statement, Value, ValueKind};
use clc_ir::plan::{Operation, RecipeId, Target};
use clc_ir::ops::UnaryOp;

use clc_ir::types::Ty;

use super::ctree::expr::{same_object, BinaryToken, CExpr};
use super::ctree::stmt::CStmt;
use super::render::{
    address_of, byte_pointer, char_pointer, pointee, runtime_call, same_address, view_length, view_pointer, void_pointer,
};
use super::Emitter;

mod array_fill;
mod array_target;
mod array_store;
mod assign;
mod calls;
mod conditional_move;
mod entry;
mod statements;
mod struct_store;
mod take_moves;
mod unread;
mod views;
mod zero_fill;

pub(in crate::codegen) use array_target::ArrayTarget;

impl<'a> Emitter<'a> {
    /// Emits one IR statement whose site is already the current one.
    ///
    /// The pointer-store arm stays in this module with the recipe lookup it
    /// performs; every other arm delegates to the statements child module.
    fn emit_statement_at(&mut self, span: clc_ir::span::Span, statement: &Statement) {
        match statement {
            // A call gets this array itself. C turns the array into a pointer to
            // its first element, whatever expression names it.
            Statement::Assign { target, value } | Statement::Adopt { target, value } if matches!(target.base, graph::PlaceBase::Temp(id) if self.holds_address(id)) => {
                self.emit_statement_line(span);
                let address = super::types::value_type(&Ty::raw(self.resolved_value_ty(value)), self.types);
                let array = CExpr::group(self.value(value));
                let target_c = self.place(target);
                self.assign(4, target_c, CExpr::cast(address, array));
            }
Statement::StorePointer { pointer, value } => {
                self.emit_statement_line(span);
                // The pointer expression carries the element's run-time index;
                // its bounds check was emitted as a planned statement before
                // this store and runs before the pointer is read.
                let pointer_c = self.value(pointer);
                // The pointer records the pointee type; a target recorded in a
                // generic body resolves it through the address operand, so the
                // owning and fixed-array branches see the instance's shape.
                let pointer_ty = self.resolved_value_ty(pointer);
                // The source literal may read the element array it overwrites
                // through another projection. Compare its reads with the
                // pointer's root storage before choosing the direct store.
                let literal_self_read = self.move_self_reads_target(value);
                if pointer_ty.is_fixed_array() {
                    // A fixed-array element is not assignable in C, so the
                    // store goes through the byte-copy/branch-store core
                    // against the dereferenced pointer. The pointer may alias
                    // the value, so the old bytes are always saved. An
                    // identical source and target is a self-copy: the
                    // target's checks still run, but the aliasing copy and
                    // the clear are skipped.
                    let target_c = CExpr::group(pointee(pointer_c));
                    // A run-time element target arrives as an address-of
                    // expression, not a `Place`; derive its storage qualifier
                    // from the addressed value so a volatile element still
                    // copies leaf by leaf.
                    let storage_volatile = matches!(
                        &pointer.kind,
                        ValueKind::Unary {
                            op: UnaryOp::AddressOf,
                            operand,
                        } if self.value_storage_volatile(operand)
                    );
                    // An arm may lend the addressed place writably while the
                    // save holds its old value.
                    let outer = std::mem::replace(&mut self.move_destination, Some(target_c.clone()));
                    let mut target = ArrayTarget::object(target_c.clone());
                    target.is_volatile = storage_volatile;
                    if self.move_names_storage(value) && self.move_is_stable_alias_source(value) {
                        let source = self.value(value);
                        if !same_object(&target_c, &source) {
                            // The source and target may name the same array
                            // through different pointer expressions. Compare
                            // the addresses first; a stable source needs no
                            // check rerun, so the inner assignment can keep its
                            // own value handling.
                            let addresses = [target_c, source].map(|side| CExpr::group(void_pointer(address_of(side))));
                            let [target_address, source_address] = addresses;
                            let distinct = CExpr::binary(BinaryToken::NotEqual, target_address, source_address);
                            let body = self.nested(|emitter| {
                                emitter.emit_fixed_array_assign_to(&target, &pointer_ty, value, true, literal_self_read);
                            });
                            self.statement(CStmt::branch(4, distinct, body, None));
                        }
                    } else {
                        self.emit_fixed_array_assign_to(&target, &pointer_ty, value, true, literal_self_read);
                    }
                    self.move_destination = outer;
                } else if self.value_needs_struct_stores(value) {
                    // A struct literal with a fixed-array call field (or a
                    // source-order/owned-field shape) has no C initializer
                    // form: the call needs its hidden fixed-array destination.
                    // Build the literal in a statement temporary, then store
                    // the temporary and empty it so the destination owns it.
                    let ValueKind::StructLit { fields, .. } = &value.kind else {
                        unreachable!("value_needs_struct_stores accepted a non-literal");
                    };
                    let ty = self.substitute(&value.ty);
                    let dest = self.unique_local("__cl_store");
                    let literal = CExpr::named(&dest);
                    let target = pointee(pointer_c);
                    self.block(4, |emitter| {
                        emitter.declare(8, &ty, &dest, emitter.empty_value(&ty));
                        emitter.emit_struct_literal_fields(&literal, &ty, fields);
                        let owned = emitter.statement_plan().map(super::plan::transfers);
                        if emitter.planned_only(owned) {
                            let recipe = emitter.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &pointer_ty);
                            emitter.emit_planned_release(&target, recipe, &pointer_ty);
                        }
                        emitter.assign(8, target.clone(), literal.clone());
                        if emitter.planned_only(owned) {
                            emitter.emit_move_zero(&literal, &ty);
                        }
                    });
                } else if self.planned_only(self.statement_plan().map(super::plan::transfers)) {
                    // An owned conditional moves the chosen arm into the
                    // element per path, exactly as it does for a named
                    // destination; a value expression would copy the handle and
                    // leave the arm owning the same storage.
                    if let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = &value.kind
                    {
                        let target_c = pointee(pointer_c);
                        // An arm may lend the addressed place writably while
                        // the save holds its old value.
                        let outer = std::mem::replace(&mut self.move_destination, Some(target_c.clone()));
                        self.emit_conditional_move_assign_for(
                            &target_c,
                            &pointer_ty,
                            condition,
                            then_value,
                            else_value,
                            true,
                        );
                        self.move_destination = outer;
                    } else if self.planned_only(self.statement_plan().map(|ops| ops.iter().any(|op| matches!(op, Operation::SaveOld { .. })))) {
                        // The plan saves the old value when the right-hand
                        // side may read it: the pointer addresses the
                        // container the element belongs to, so a right-hand
                        // side can read the element itself through a
                        // different base, and the replaced value must survive
                        // until it has been evaluated. Save it, store the new
                        // value, then release the saved value. A projected
                        // source may name the destination slot itself
                        // (`w.items[i] = w.items[i]`), so the object texts
                        // are compared first and an identical pair is a
                        // self-copy.
                        let target_c = pointee(pointer_c);
                        let recipe = self.planned_save_recipe(&pointer_ty);
                        let source = self.move_names_storage(value).then(|| self.value(value));
                        match source {
                            Some(source) if same_object(&target_c, &source) => {}
                            // The address comparison reads the source index,
                            // so its bounds check runs first.
                            Some(source) => {
                                let distinct = CExpr::binary(BinaryToken::NotEqual, address_of(target_c.clone()), address_of(source));
                                let body =
                                    self.nested(|emitter| emitter.emit_saved_pointee_store(&target_c, &pointer_ty, value, recipe));
                                self.statement(CStmt::branch(4, distinct, body, None));
                            }
                            None => self.emit_saved_pointee_store(&target_c, &pointer_ty, value, recipe),
                        }
                    } else {
                        // The replaced element owns a value, so it is released
                        // (and its storage cleared) before the value is
                        // evaluated, exactly as a named destination is: a value
                        // that reads the element — including the element itself
                        // — then reads the emptied storage instead of the freed
                        // one. The value's own source is emptied once the
                        // element holds it.
                        let target_c = pointee(pointer_c);
                        let recipe = self.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &pointer_ty);
                        self.emit_planned_release(&target_c, recipe, &pointer_ty);
                        let stored = self.store_value(value, &pointer_ty);
                        self.assign(4, target_c, stored);
                        self.emit_arm_source_moves(value, &pointer_ty);
                    }
                } else {
                    let stored = self.store_value(value, &pointer_ty);
                    self.assign(4, pointee(pointer_c), stored);
                }
            }
            _ => self.emit_other_statement_at(span, statement),
        }
    }

    /// Stores `value` through a pointer while a save holds the old value, and
    /// releases the save with `recipe` afterwards.
    fn emit_saved_pointee_store(&mut self, target_c: &CExpr, ty: &Ty, value: &Value, recipe: Option<RecipeId>) {
        let local = self.unique_local("__cl_save");
        let save = CExpr::named(&local);
        self.block(4, |emitter| {
            emitter.declare(8, ty, &local, target_c.clone());
            let stored = emitter.store_value(value, ty);
            emitter.emit_saved_store(target_c, ty, stored, &save);
            emitter.emit_arm_source_moves(value, ty);
            emitter.emit_planned_release(&save, recipe, ty);
        });
    }

    /// Emits a call, a discarded expression statement, or a trap intrinsic.
    fn emit_call(
        &mut self,
        span: clc_ir::span::Span,
        callee: &str,
        type_args: &[Ty],
        args: &[graph::Value],
        receiver: Option<&graph::Value>,
        result: Option<&Place>,
    ) {
        self.emit_statement_line(span);
        let call_form = self.statement_call_form();
        // A generic panic message keeps one operand until the concrete
        // instance chooses the text representation.
        if callee == "panic" && receiver.is_none() && args.len() == 1 {
            let form = self
                .body_plan
                .and_then(|plan| self.stmt_site.as_ref().and_then(|site| plan.panic_form(site)))
                .unwrap_or(clc_ir::plan::PanicForm::None);
            let message = self.value(&args[0]);
            let (pointer, length) = match form {
                clc_ir::plan::PanicForm::String => (
                    runtime_call("cl_string_ptr", vec![message.clone()]),
                    runtime_call("cl_string_len", vec![message]),
                ),
                clc_ir::plan::PanicForm::Str => (view_pointer(message.clone()), view_length(message)),
                clc_ir::plan::PanicForm::CString => (
                    byte_pointer(message.clone()),
                    runtime_call("cl_cstring_len", vec![char_pointer(message)]),
                ),
                clc_ir::plan::PanicForm::None => (CExpr::integer(0), CExpr::unsigned_integer(0)),
            };
            self.call_runtime(4, "cl_panic", vec![pointer, length]);
            return;
        }
        if callee == "$cl_closure_call__" && receiver.is_none() {
            if let Some((callable, call_args)) = args.split_first() {
                let destination = result.map(|place| self.place(place));
                let call = self.call_closure(call_form, callable, call_args, destination.clone());
                self.emit_result(4, destination, call);
                return;
            }
        }
        // A by-value fixed-array result is C's hidden out-parameter:
        // the call writes through the caller's destination instead of
        // assigning the (unassignable) array result. A discarded result
        // still needs storage, so it writes into a statement-local
        // destination that the cleanup releases.
        let array_result = match result {
            Some(place) => self.substitute(&place.ty).is_fixed_array(),
            None => self
                .callee_result_type(callee, type_args, receiver)
                .is_some_and(|ty| ty.is_fixed_array()),
        };
        if array_result {
            if let Some(place) = result {
                let destination = Some(self.place(place));
                let call = self.call(call_form, callee, type_args, args, receiver, destination);
                self.statement(CStmt::expression(4, call));
            } else if let Some(ty) = self.callee_result_type(callee, type_args, receiver) {
                let dest = self.unique_local("__cl_discard");
                let discarded = CExpr::named(&dest);
                self.block(4, |emitter| {
                    emitter.declare(8, &ty, &dest, emitter.empty_value(&ty));
                    let call = emitter.call(call_form, callee, type_args, args, receiver, Some(discarded.clone()));
                    emitter.statement(CStmt::expression(8, call));
                    if emitter.statement_plan().is_some_and(super::plan::transfers) {
                        let recipe = emitter.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &ty);
                        emitter.emit_planned_release(&discarded, recipe, &ty);
                    }
                });
            }
            return;
        }
        let call = self.call(call_form, callee, type_args, args, receiver, None);
        self.emit_result(4, result.map(|place| self.place(place)), call);
    }

    /// Adds `destination = call;`, or the call alone.
    fn emit_result(&mut self, indent: usize, destination: Option<CExpr>, call: CExpr) {
        let result = match destination {
            Some(destination) => CExpr::assign(destination, call),
            None => call,
        };
        self.statement(CStmt::expression(indent, result));
    }

    /// Emits an assignment, with the save recipe looked up at the pinned
    /// boundary in this module.
    fn emit_assign(&mut self, span: clc_ir::span::Span, target: &Place, value: &Value) {
        let ty = self.resolved_place_ty(target);
        let save_recipe = self.planned_save_recipe(&ty);
        self.emit_assign_with_recipe(span, target, value, ty, save_recipe);
    }

    /// Emits a fixed-array store, with the release recipes looked up at the
    /// pinned boundary in this module.
    pub(super) fn emit_fixed_array_assign_to(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        value: &Value,
        reads_target: bool,
        literal_self_read: bool,
    ) {
        let save_recipe = self.planned_save_recipe(ty);
        let array_recipe = self.planned_array_release_recipe(ty);
        self.emit_fixed_array_assign_to_with_recipes(
            target,
            ty,
            value,
            reads_target,
            literal_self_read,
            save_recipe,
            array_recipe,
        );
    }

    /// Emits a conditional fixed-array store, with the save recipe looked up
    /// at the pinned boundary in this module.
    pub(super) fn emit_fixed_array_conditional_assign(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
        literal_self_read: bool,
    ) {
        let save_recipe = self.planned_save_recipe(ty);
        self.emit_fixed_array_conditional_assign_with_recipe(
            target,
            ty,
            condition,
            then_value,
            else_value,
            literal_self_read,
            save_recipe,
        );
    }

    /// Emits an owned conditional store whose destination is an element.
    ///
    /// A destination reached through an element projection may be named by an
    /// arm through a different index spelling (`a[i].f` while the target pins
    /// its index in a temporary). The arm is therefore matched by its storage
    /// address, so an arm that resolves to the destination restores the saved
    /// value instead of copying it onto itself and then emptying the slot.
    fn emit_conditional_move_assign_for(
        &mut self,
        target_c: &CExpr,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
        element_target: bool,
    ) {
        let local = self.unique_local("__cl_save");
        let save = CExpr::named(&local);
        self.block(4, |emitter| {
            emitter.declare(8, ty, &local, target_c.clone());
            emitter.emit_planned_conditional_store(
                target_c,
                ty,
                condition,
                then_value,
                else_value,
                Some(&save),
                element_target,
            );
            let recipe = emitter.conditional_save_recipe(then_value, ty).or_else(|| emitter.planned_save_recipe(ty));
            emitter.emit_planned_release(&save, recipe, ty);
        });
    }

    /// Moves `source` into `target` when the source, read through a raw
    /// pointer, may be the target itself: the old value is saved, the source
    /// is copied in, and the addresses decide whether the source is emptied
    /// and the save released, or the duplicate save emptied.
    fn emit_raw_alias_move(&mut self, target: &Place, source: &Place, target_c: &CExpr, source_c: &CExpr) {
        let ty = self.resolved_place_ty(target);
        let local = self.unique_local("__cl_save");
        let save = CExpr::named(&local);
        self.block(4, |emitter| {
            if ty.is_fixed_array() {
                emitter.declare(8, &ty, &local, emitter.empty_value(&ty));
                for (to, from) in [(&save, target_c), (target_c, source_c)] {
                    let copy = vec![address_of(to.clone()), address_of(from.clone()), CExpr::size_of(save.clone())];
                    emitter.call_runtime(8, "memcpy", copy);
                }
            } else {
                emitter.declare(8, &ty, &local, target_c.clone());
                emitter.assign(8, target_c.clone(), source_c.clone());
            }
            emitter.branch(
                8,
                same_address(address_of(source_c.clone()), address_of(target_c.clone())),
                |emitter| emitter.emit_move_zero(&save, &ty),
                |emitter| {
                    let source_ty = emitter.resolved_place_ty(source);
                    emitter.emit_move_zero_place(source, source_c, &source_ty);
                    emitter.emit_planned_release(&save, emitter.planned_save_recipe(&ty), &ty);
                },
            );
        });
    }
}
