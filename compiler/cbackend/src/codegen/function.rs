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


use clc_front::backend::ir::{self, Operation, Place, Target, Statement, Value, ValueKind};
use clc_front::backend::ast::UnaryOp;

use clc_front::backend::types::Ty;

use super::types::declarator;
use super::Emitter;
use queries::{pointer_root_place, value_is_stable_alias_source, value_names_storage, value_reads_alias, value_reads_base, value_reads_raw_deref};

mod array_fill;
mod array_target;
mod array_store;
mod assign;
mod calls;
mod conditional_move;
mod entry;
mod queries;
mod statements;
mod struct_store;
mod take_moves;
mod unread;
mod views;
mod zero_fill;

pub(in crate::codegen) use array_target::ArrayTarget;
pub(in crate::codegen) use queries::{
    arm_has_storage_root, arm_is_projected_place, releases_place, target_object_text,
    value_moves_pointee,
};

impl<'a> Emitter<'a> {
    /// Emits one IR statement whose site is already the current one.
    ///
    /// The pointer-store arm stays in this module with the recipe lookup it
    /// performs; every other arm delegates to the statements child module.
    fn emit_statement_at(&mut self, span: clc_front::backend::span::Span, statement: &Statement) {
        match statement {
Statement::StorePointer { pointer, value } => {
                self.emit_line_directive(span);
                // The pointer expression carries the element's run-time index,
                // so its guards (including the bounds check) must run first;
                // the target index is not a separately lowered check statement.
                self.emit_deferred_guards(pointer);
                let pointer_c = self.value(pointer);
                // The pointer records the pointee type; a target recorded in a
                // generic body resolves it through the address operand, so the
                // owning and fixed-array branches see the instance's shape.
                let pointer_ty = self.resolved_value_ty(pointer);
                // The source literal may read the element array it overwrites
                // through another projection. Compare its reads with the
                // pointer's root storage before choosing the direct store.
                let literal_self_read = match &pointer.kind {
                    ValueKind::Unary {
                        op: UnaryOp::AddressOf,
                        operand,
                    } => pointer_root_place(operand)
                        .is_some_and(|base| value_reads_base(value, base)),
                    // A raw pointer names its pointee storage; a literal that
                    // reads through the same pointer root must use the
                    // temporary, not the partly written destination.
                    _ => pointer_root_place(pointer)
                        .is_some_and(|base| value_reads_base(value, base)),
                } || value_reads_alias(value)
                    || value_reads_raw_deref(value);
                if pointer_ty.is_fixed_array() {
                    // A fixed-array element is not assignable in C, so the
                    // store goes through the byte-copy/branch-store core
                    // against the dereferenced pointer. The pointer may alias
                    // the value, so the old bytes are always saved. An
                    // identical source and target is a self-copy: the value's
                    // guards still run, but the aliasing copy and the clear
                    // are skipped.
                    let target_c = format!("(*({pointer_c}))");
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
                    if value_names_storage(value) && value_is_stable_alias_source(value) {
                        let value_c = self.value(value);
                        if target_object_text(&target_c) == target_object_text(&value_c) {
                            self.emit_guards(value);
                        } else {
                            // The source and target may name the same array
                            // through different pointer expressions. Compare
                            // the addresses first; a stable source has no
                            // guard to run twice, so the inner assignment can
                            // keep its own value handling.
                            self.emit_guards(value);
                            self.push(&format!(
                                "    if (((void *)&({target_c})) != ((void *)&({value_c}))) {{"
                            ));
                            let mut target = ArrayTarget::object(&target_c);
                            target.is_volatile = storage_volatile;
                            self.emit_fixed_array_assign_to(
                                &target,
                                &pointer_ty,
                                value,
                                true,
                                literal_self_read,
                            );
                            self.push("    }");
                        }
                    } else {
                        let mut target = ArrayTarget::object(&target_c);
                        target.is_volatile = storage_volatile;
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
                    self.push("    {");
                    self.push(&format!(
                        "        {} = {};",
                        declarator(&ty, &dest, self.types),
                        self.empty_state(&ty)
                    ));
                    self.emit_struct_literal_fields(&dest, &ty, fields);
                    let owned = self.statement_plan().map(super::plan::transfers);
                    if self.planned_only(owned) {
                        self.emit_planned_release(&format!("*({pointer_c})"), self.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &pointer_ty), &pointer_ty);
                    }
                    self.push(&format!("        *({pointer_c}) = {dest};"));
                    if self.planned_only(owned) {
                        self.emit_move_zero(&dest, &ty);
                    }
                    self.push("    }");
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
                        let target_c = format!("*({pointer_c})");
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
                        let target_c = format!("*({pointer_c})");
                        let aliasable = value_names_storage(value);
                        let value_c = if aliasable {
                            Some(self.value(value))
                        } else {
                            None
                        };
                        let identical = value_c.as_deref().is_some_and(|value_c| {
                            target_object_text(&target_c)
                                == target_object_text(value_c)
                        });
                        if !identical {
                            if let Some(value_c) = &value_c {
                                // The address comparison reads the source index,
                                // so its bounds check runs first.
                                self.emit_guards(value);
                                self.push(&format!(
                                    "    if (&({target_c}) != &({value_c})) {{"
                                ));
                            }
                            let save = self.unique_local("__cl_save");
                            self.push("    {");
                            self.push(&format!(
                                "        {} = {target_c};",
                                declarator(&pointer_ty, &save, self.types)
                            ));
                            if !aliasable {
                                self.emit_guards(value);
                            }
                            let lowered = self.store_text(value, &pointer_ty);
                            self.emit_saved_store(&target_c, &pointer_ty, &lowered, &save);
                            self.emit_arm_source_moves(value, &pointer_ty);
                            self.emit_planned_release(&save, self.planned_save_recipe(&pointer_ty), &pointer_ty);
                            self.push("    }");
                            if aliasable {
                                self.push("    }");
                            }
                        }
                    } else {
                        // The replaced element owns a value, so it is released
                        // (and its storage cleared) before the value is
                        // evaluated, exactly as a named destination is: a value
                        // that reads the element — including the element itself
                        // — then reads the emptied storage instead of the freed
                        // one. The value's own source is emptied once the
                        // element holds it.
                        self.emit_planned_release(&format!("*({pointer_c})"), self.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &pointer_ty), &pointer_ty);
                        self.emit_guards(value);
                        let lowered = self.store_text(value, &pointer_ty);
                        self.push(&format!("    *({pointer_c}) = {lowered};"));
                        self.emit_arm_source_moves(value, &pointer_ty);
                    }
                } else {
                    self.emit_guards(value);
                    let value_c = self.store_text(value, &pointer_ty);
                    self.push(&format!("    *({pointer_c}) = {value_c};"));
                }
            }
            _ => self.emit_other_statement_at(span, statement),
        }
    }

    /// Emits a call, a discarded expression statement, or a trap intrinsic.
    fn emit_call(
        &mut self,
        span: clc_front::backend::span::Span,
        callee: &str,
        type_args: &[Ty],
        args: &[ir::Value],
        receiver: Option<&ir::Value>,
        result: Option<&Place>,
    ) {
        // `assert` and `panic` are the intrinsics only as free calls; a call
        // with a receiver is a callable field of that name.
        match callee {
            "assert" if receiver.is_none() => {
                self.emit_line_directive(span);
                if let Some(condition) = args.first() {
                    self.emit_guards(condition);
                    let condition_c = self.value(condition);
                    self.push(&format!(
                        "    if (!({condition_c})) cl_trap(\"E11213\", \"assertion failed\");"
                    ));
                }
            }
            "panic" if receiver.is_none() => {
                self.emit_line_directive(span);
                self.emit_panic(args.first());
            }
            _ => {
                self.emit_line_directive(span);
                // A callable field's receiver may carry a runtime index, so
                // its guards run before the call exactly like an argument's.
                if let Some(receiver) = receiver {
                    self.emit_guards(receiver);
                }
                for arg in args {
                    self.emit_guards(arg);
                }
                // A by-value fixed-array result is C's hidden out-parameter:
                // the call writes through the caller's destination instead of
                // assigning the (unassignable) array result. A discarded result
                // still needs storage, so it writes into a statement-local
                // destination that the cleanup releases.
                let array_result = match result {
                    Some(place) => self.substitute(&place.ty).is_fixed_array(),
                    None => self
                        .callee_result_type(callee, receiver)
                        .is_some_and(|ty| ty.is_fixed_array()),
                };
                if array_result {
                    if let Some(place) = result {
                        let destination = self.place(place);
                        let call = self.call_with_destination(
                            callee,
                            type_args,
                            args,
                            receiver,
                            &destination,
                        );
                        self.push(&format!("    {call};"));
                    } else if let Some(ty) = self.callee_result_type(callee, receiver) {
                        let dest = self.unique_local("__cl_discard");
                        self.push("    {");
                        self.push(&format!(
                            "        {} = {};",
                            declarator(&ty, &dest, self.types),
                            self.empty_state(&ty)
                        ));
                        let call = self.call_with_destination(
                            callee,
                            type_args,
                            args,
                            receiver,
                            &dest,
                        );
                        self.push(&format!("        {call};"));
                        if self.statement_plan().is_some_and(super::plan::transfers) {
                            self.emit_planned_release(&dest, self.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &ty), &ty);
                        }
                        self.push("    }");
                    }
                    return;
                }
                let call = self.call(callee, type_args, args, receiver);
                let prefix = match result {
                    Some(place) => format!("{} = ", self.place(place)),
                    None => String::new(),
                };
                self.push(&format!("    {prefix}{call};"));
            }
        }
    }

    /// Emits an assignment, with the save recipe looked up at the pinned
    /// boundary in this module.
    fn emit_assign(&mut self, span: clc_front::backend::span::Span, target: &Place, value: &Value) {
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
        target_c: &str,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
        element_target: bool,
    ) {
        let save = self.unique_local("__cl_save");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &save, self.types),
            target_c
        ));
        self.emit_conditional_move_store(
            target_c,
            ty,
            condition,
            then_value,
            else_value,
            Some(&save),
            element_target,
        );
        let recipe = self.conditional_save_recipe(then_value, ty).or_else(|| self.planned_save_recipe(ty));
        self.emit_planned_release(&save, recipe, ty);
        self.push("    }");
    }

    /// Moves `source` into `target` when the source, read through a raw
    /// pointer, may be the target itself: the old value is saved, the source
    /// is copied in, and the addresses decide whether the source is emptied
    /// and the save released, or the duplicate save emptied.
    fn emit_raw_alias_move(&mut self, target: &Place, source: &Place, target_c: &str, source_c: &str) {
        let ty = self.resolved_place_ty(target);
        let save = self.unique_local("__cl_save");
        self.push("    {");
        if ty.is_fixed_array() {
            self.push(&format!("        {} = {};", declarator(&ty, &save, self.types), self.empty_state(&ty)));
            self.push(&format!("        memcpy(&({save}), &({target_c}), sizeof({save}));"));
            self.push(&format!("        memcpy(&({target_c}), &({source_c}), sizeof({save}));"));
        } else {
            self.push(&format!("        {} = {target_c};", declarator(&ty, &save, self.types)));
            self.push(&format!("        {target_c} = {source_c};"));
        }
        self.push(&format!(
            "        if (((void *)(&({source_c}))) == ((void *)(&({target_c})))) {{"
        ));
        self.emit_move_zero(&save, &ty);
        self.push("        } else {");
        let source_ty = self.resolved_place_ty(source);
        self.emit_move_zero_place(source, source_c, &source_ty);
        self.emit_planned_release(&save, self.planned_save_recipe(&ty), &ty);
        self.push("        }");
        self.push("    }");
    }
}
