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

use super::ctree::expr::{same_object, CExpr};
use super::render::pointee;
use super::types::declarator;
use super::Emitter;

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
pub(in crate::codegen) use queries::target_object_text;

impl<'a> Emitter<'a> {
    /// Emits one IR statement whose site is already the current one.
    ///
    /// The pointer-store arm stays in this module with the recipe lookup it
    /// performs; every other arm delegates to the statements child module.
    fn emit_statement_at(&mut self, span: clc_front::backend::span::Span, statement: &Statement) {
        match statement {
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
                    let target_c = CExpr::group(pointee(pointer_c.clone()));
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
                    if self.move_names_storage(value) && self.move_is_stable_alias_source(value) {
                        let value_c = self.value(value);
                        if same_object(&target_c, &value_c) {
                        } else {
                            // The source and target may name the same array
                            // through different pointer expressions. Compare
                            // the addresses first; a stable source needs no
                            // check rerun, so the inner assignment can keep its
                            // own value handling.
                            self.push(&format!(
                                "    if (((void *)&({target_c})) != ((void *)&({value_c}))) {{"
                            ));
                            let mut target = ArrayTarget::object(target_c.clone());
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
                        let mut target = ArrayTarget::object(target_c.clone());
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
                    self.emit_struct_literal_fields(&CExpr::named(&dest), &ty, fields);
                    let owned = self.statement_plan().map(super::plan::transfers);
                    if self.planned_only(owned) {
                        self.emit_planned_release(&pointee(pointer_c.clone()), self.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &pointer_ty), &pointer_ty);
                    }
                    self.push(&format!("        *({pointer_c}) = {dest};"));
                    if self.planned_only(owned) {
                        self.emit_move_zero(&CExpr::named(&dest), &ty);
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
                        let target_c = pointee(pointer_c.clone());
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
                        let target_c = pointee(pointer_c.clone());
                        let aliasable = self.move_names_storage(value);
                        let value_c = if aliasable {
                            Some(self.value(value))
                        } else {
                            None
                        };
                        let identical = value_c.as_ref().is_some_and(|value_c| same_object(&target_c, value_c));
                        if !identical {
                            if let Some(value_c) = &value_c {
                                // The address comparison reads the source index,
                                // so its bounds check runs first.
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
                            }
                            let lowered = self.store_value(value, &pointer_ty);
                            self.emit_saved_store(&target_c, &pointer_ty, &lowered, &CExpr::named(&save));
                            self.emit_arm_source_moves(value, &pointer_ty);
                            self.emit_planned_release(&CExpr::named(&save), self.planned_save_recipe(&pointer_ty), &pointer_ty);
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
                        self.emit_planned_release(&pointee(pointer_c.clone()), self.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &pointer_ty), &pointer_ty);
                        let lowered = self.store_value(value, &pointer_ty);
                        self.push(&format!("    *({pointer_c}) = {lowered};"));
                        self.emit_arm_source_moves(value, &pointer_ty);
                    }
                } else {
                    let value_c = self.store_value(value, &pointer_ty);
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
        self.emit_statement_line(span);
        let call_form = self.statement_call_form();
        // A generic panic message keeps one operand until the concrete
        // instance chooses the text representation.
        if callee == "panic" && receiver.is_none() && args.len() == 1 {
            let form = self
                .body_plan
                .and_then(|plan| self.stmt_site.as_ref().and_then(|site| plan.panic_form(site)))
                .unwrap_or(clc_front::backend::ir::PanicForm::None);
            let message = &args[0];
            let value = self.value(message);
            let (pointer, length) = match form {
                clc_front::backend::ir::PanicForm::String => (
                    format!("cl_string_ptr({value})"),
                    format!("cl_string_len({value})"),
                ),
                clc_front::backend::ir::PanicForm::Str => {
                    (format!("({value}).ptr"), format!("({value}).len"))
                }
                clc_front::backend::ir::PanicForm::CString => (
                    format!("(u8 *)({value})"),
                    format!("cl_cstring_len((char *)({value}))"),
                ),
                clc_front::backend::ir::PanicForm::None => ("0".to_owned(), "0u".to_owned()),
            };
            self.push(&format!("    cl_panic({pointer}, {length});"));
            return;
        }
        if callee == "$cl_closure_call__" && receiver.is_none() {
            if let Some((callable, call_args)) = args.split_first() {
                let destination = result.map(|place| self.place(place));
                let call = self.call_closure(
                    call_form,
                    callable,
                    call_args,
                    destination.clone(),
                );
                let prefix = match &destination {
                    Some(place) => format!("{place} = "),
                    None => String::new(),
                };
                self.push(&format!("    {prefix}{call};"));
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
                .callee_result_type(callee, receiver)
                .is_some_and(|ty| ty.is_fixed_array()),
        };
        if array_result {
            if let Some(place) = result {
                let destination = self.place(place);
                let call = self.call(
                    call_form,
                    callee,
                    type_args,
                    args,
                    receiver,
                    Some(destination),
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
                let call = self.call(
                    call_form,
                    callee,
                    type_args,
                    args,
                    receiver,
                    Some(CExpr::named(&dest)),
                );
                self.push(&format!("        {call};"));
                if self.statement_plan().is_some_and(super::plan::transfers) {
                    self.emit_planned_release(&CExpr::named(&dest), self.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &ty), &ty);
                }
                self.push("    }");
            }
            return;
        }
        let call = self.call(call_form, callee, type_args, args, receiver, None);
        let prefix = match result {
            Some(place) => format!("{} = ", self.place(place)),
            None => String::new(),
        };
        self.push(&format!("    {prefix}{call};"));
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
        target_c: &CExpr,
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
        self.emit_planned_conditional_store(
            target_c,
            ty,
            condition,
            then_value,
            else_value,
            Some(&CExpr::named(&save)),
            element_target,
        );
        let recipe = self.conditional_save_recipe(then_value, ty).or_else(|| self.planned_save_recipe(ty));
        self.emit_planned_release(&CExpr::named(&save), recipe, ty);
        self.push("    }");
    }

    /// Moves `source` into `target` when the source, read through a raw
    /// pointer, may be the target itself: the old value is saved, the source
    /// is copied in, and the addresses decide whether the source is emptied
    /// and the save released, or the duplicate save emptied.
    fn emit_raw_alias_move(&mut self, target: &Place, source: &Place, target_c: &CExpr, source_c: &CExpr) {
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
        self.emit_move_zero(&CExpr::named(&save), &ty);
        self.push("        } else {");
        let source_ty = self.resolved_place_ty(source);
        self.emit_move_zero_place(source, source_c, &source_ty);
        self.emit_planned_release(&CExpr::named(&save), self.planned_save_recipe(&ty), &ty);
        self.push("        }");
        self.push("    }");
    }
}
