//! Statement dispatch and statement emission.

use std::collections::BTreeSet;

use clc_front::backend::ir::{self, Operation, Target, Statement, Value, ValueKind};
use clc_front::backend::ast::UnaryOp;
use clc_front::backend::types::TyKind;

use super::super::types::declarator;
use super::super::Emitter;
use super::{ArrayTarget};
use super::queries::{pointer_root_place, releases_place, target_object_text, value_is_stable_alias_source, value_names_storage, value_reads_alias, value_reads_base, value_reads_named_binding, value_reads_raw_deref};
impl<'a> Emitter<'a> {
    // -- statements -----------------------------------------------------------

    /// Emits one IR statement that has a run-time effect.
    pub(in crate::codegen) fn emit_statement(&mut self, span: clc_front::backend::span::Span, statement: &Statement) {
        let site = self.sites.statement(statement).cloned();
        let outer = std::mem::replace(&mut self.stmt_site, site);
        let ops = self.statement_plan();
        let outer_ops = std::mem::replace(&mut self.store_ops, ops);
        self.emit_statement_at(span, statement);
        self.store_ops = outer_ops;
        self.stmt_site = outer;
    }

    /// The recipe of the planned release of the statement-local destination
    /// of the discard being written, when the plan releases it.
    pub(in crate::codegen) fn discard_release_recipe(&self) -> Option<clc_front::backend::ir::RecipeId> {
        self.statement_plan()
            .and_then(|ops| super::super::plan::released_recipe(ops, |target| matches!(target, clc_front::backend::ir::Target::Pointee(_))))
    }

    /// Emits one IR statement whose site is already the current one.
    pub(in crate::codegen) fn emit_statement_at(&mut self, span: clc_front::backend::span::Span, statement: &Statement) {
        match statement {
            Statement::Adopt { target, value } => {
                self.emit_line_directive(span);
                // A struct value whose fields need stores (a fixed-array field,
                // an owned conditional, a deferred fill) fills the fresh
                // temporary field by field. The temporary is zeroed first, so
                // every fieldwise pre-drop sees the empty state on a loop
                // re-entry; the outer literal has already adopted the previous
                // iteration's values.
                let ty = self.substitute(&target.ty);
                if let ValueKind::StructLit { name, fields } = &value.kind {
                    if self.struct_literal_needs_stores(name, fields) {
                        let target_c = self.place(target);
                        self.push(&format!("    cl_zero(&{target_c});"));
                        self.emit_struct_literal_fields(&target_c, &ty, fields);
                        return;
                    }
                }
                // An adopted copy may carry an index, slice, division, or
                // float-cast guard; every other store emits its guards first.
                self.emit_guards(value);
                let target_c = self.place(target);
                let value_c = self.value(value);
                // A fixed-array instance has no C assignment form, so the
                // adopted bytes are copied; the previous contents are still
                // never released.
                if ty.is_fixed_array() {
                    let array = ArrayTarget::object(&target_c);
                    // A selection between arrays is not an lvalue; it already
                    // decays to the chosen array's first element.
                    let source = if matches!(value.kind, ValueKind::Conditional { .. }) {
                        value_c.clone()
                    } else {
                        self.array_source_address(value, &value_c)
                    };
                    self.push(&format!(
                        "    memcpy({}, {source}, {});",
                        array.address, array.bytes
                    ));
                    return;
                }
                self.push(&format!("    {target_c} = {value_c};"));
            }
            Statement::Assign { target, value } => {
                // A value-position integer update stores its result into a
                // fresh temporary at its own position; the place is read and
                // written once, through the unsigned form.
                if let Some(update) = self.integer_update(value) {
                    self.emit_line_directive(span);
                    self.emit_guards(update.place);
                    let target_c = self.place(target);
                    for statement in self.update_fill_statements(&target_c, &update) {
                        self.push(&format!("    {statement}"));
                    }
                    return;
                }
                if let ValueKind::ArrayLit { elements, fill } = &value.kind {
                    let ty = self.substitute(&target.ty);
                    if matches!(&ty.kind, TyKind::Array { extents, .. } if extents.iter().all(Option::is_some))
                    {
                        self.emit_line_directive(span);
                        // A complete constant list can copy from one read-only
                        // template instead of one store per element. This
                        // covers a function-local table as well as a global
                        // assignment; the template is emitted before the
                        // target is rendered, so an ineligible shape does not
                        // evaluate the place twice.
                        let volatile = self.fill_target_volatile(target);
                        // An element target with a run-time or unknown index
                        // keeps the stores. A `memcpy` of a known-size row into
                        // an element GCC can prove out of range makes
                        // `-Wstringop-overflow` reject the strict build before
                        // the guard can trap; the store form builds clean and
                        // traps at the same point. A constant in-range element
                        // stays eligible.
                        let runtime_indexed = target.projections.iter().any(|projection| {
                            matches!(
                                projection,
                                ir::Projection::ElementTemp(_) | ir::Projection::Element(None)
                            )
                        });
                        let local_taken: BTreeSet<String> =
                            self.local_names.values().cloned().collect();
                        if !runtime_indexed {
                            if let Some(name) = self.emit_constant_array_template_data(
                                &ty,
                                value,
                                volatile,
                                &local_taken,
                            ) {
                                let target_c = self.place(target);
                                let array_target = self.array_target(target, &target_c);
                                self.push(&format!(
                                    "    memcpy({}, {name}, {});",
                                    array_target.address, array_target.bytes
                                ));
                                return;
                            }
                        }
                        // A literal that reads the destination through a view or
                        // a loop alias keeps the old bytes alive until the fill
                        // has run; the shared fixed-array core saves them.
                        let reads_target = value_reads_base(value, target)
                            || value_reads_named_binding(value)
                            || value_reads_alias(value)
                            || value_reads_raw_deref(value);
                        if reads_target {
                            let target_c = self.place(target);
                            let array_target = self.array_target(target, &target_c);
                            let literal_self_read = value_reads_base(value, target)
                                || value_reads_alias(value)
                                || value_reads_raw_deref(value);
                            self.emit_fixed_array_assign_to(
                                &array_target,
                                &ty,
                                value,
                                true,
                                literal_self_read,
                            );
                        } else {
                            self.emit_reassigned_target_drop(target);
                            self.emit_array_assign(target, &ty, elements, fill);
                        }
                        return;
                    }
                }
                // A by-value fixed-array call is lowered through a hidden
                // out-parameter: the call names the caller's destination as its
                // trailing argument and the assignment itself is dropped. The
                // call writes into a fresh temporary first, because the callee
                // may read the target (`s = dup(borrow s)`), so the old target
                // is released only after the call has returned.
                if let ValueKind::Call {
                    callee,
                    type_args,
                    args,
                    receiver,
                } = &value.kind
                {
                    let ty = self.substitute(&target.ty);
                    if ty.is_fixed_array() {
                        self.emit_fixed_array_call_assign(
                            span,
                            target,
                            &ty,
                            callee,
                            &self.value_call_type_args(value, type_args),
                            args,
                            receiver.as_deref(),
                        );
                        return;
                    }
                }
                self.emit_assign(span, target, value);
            }
            Statement::Move { target, source } => {
                self.emit_line_directive(span);
                // A store into a member the declaration saw through a type
                // parameter records the move shape because the declaration
                // assumed an owned destination. When the instance makes the
                // member a view, the store is a view write: widen the owned
                // source and leave it in place. The owned instance keeps the
                // move below.
                let recorded_target = &target.ty;
                let resolved_target = self.resolved_place_ty(target);
                let recorded_known = !recorded_target.is_unknown()
                    && !clc_front::backend::types::contains_param(recorded_target);
                if !recorded_known
                    && clc_front::backend::borrow::is_view_like(&resolved_target)
                    && !resolved_target.is_fixed_array()
                {
                    let target_c = self.place(target);
                    let source_value = Value::new(
                        self.resolved_place_ty(source),
                        ValueKind::Place(source.clone()),
                    );
                    self.emit_guards(&source_value);
                    let lowered = self.store_text(&source_value, &resolved_target);
                    self.push(&format!("    {target_c} = {lowered};"));
                    return;
                }
                let target_c = self.place(target);
                let source_c = self.place(source);
                // The plan answers a move of an owned value into the very
                // place that holds it with no work: the value is already
                // where it belongs, so nothing is written.
                if matches!(self.statement_plan(), Some([Operation::NoWork])) {
                    return;
                }
                // A source reached through a run-time element may name the
                // destination slot itself (`w.items[i].name = w.items[j].name`
                // with `i == j`). The move must not empty the source when it is
                // the destination, so an owning runtime source compares the two
                // addresses first and treats an equal pair as a self-copy. An
                // identical object text is already a self-copy and needs no
                // emitted comparison at all.
                let owned = self.planned_only(self.statement_plan().map(super::super::plan::clears));
                let runtime_source = owned
                    && source.projections.iter().any(|projection| {
                        matches!(projection, ir::Projection::ElementTemp(_))
                    });
                // An identical owning source and target is a self-copy: the
                // move would release the value and then zero the place that
                // already holds it. A duplicable instance copies instead, so
                // its plain assignment stays. A runtime element source compares
                // the addresses; the constant spelling is identical text.
                if owned
                    && target_object_text(&target_c) == target_object_text(&source_c)
                {
                    return;
                }
                if runtime_source {
                    self.push(&format!("    if (&({target_c}) != &({source_c})) {{"));
                    self.emit_move_place(target, source, &target_c, &source_c);
                    self.push("    }");
                } else {
                    self.emit_move_place(target, source, &target_c, &source_c);
                }
            }
            Statement::MoveOut { place } => {
                self.emit_line_directive(span);
                // The callee took the value; only an owning argument place is
                // emptied, because a duplicable instance leaves the caller its
                // copy. The place type is the resolved one, so an argument
                // recorded opaquely — the member of an element placeholder —
                // empties exactly as the top-level spelling does.
                let ty = self.resolved_place_ty(place);
                if self.planned_only(self.statement_plan().map(super::super::plan::clears)) {
                    let source = self.place(place);
                    self.emit_move_zero_place(place, &source, &ty);
                }
            }
            Statement::MoveOutValue { value } => {
                self.emit_line_directive(span);
                // A consumed value that names no place — a raw-deref take
                // argument — is emptied through its own address, exactly as
                // the raw store's value source is. A duplicable value copies
                // and the emptying is a no-op.
                let ty = self.resolved_value_ty(value);
                let conditional = self.stmt_site.as_ref().and_then(|site| {
                    let mut operand = site.clone();
                    operand.path.push(0);
                    self.body_plan?.conditional(&operand)
                });
                let planned = self
                    .statement_plan()
                    .map(|ops| super::super::plan::clears(ops) || conditional.is_some());
                if self.planned_only(planned) {
                    self.emit_take_alias(value, &ty);
                    self.emit_arm_source_moves(value, &ty);
                }
            }
            Statement::StorePointer { pointer, value } => {
                self.emit_line_directive(span);
                // The pointer expression carries the element's run-time index,
                // so its guards (including the bounds check) must run first.
                self.emit_guards(pointer);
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
                    let owned = self.statement_plan().map(super::super::plan::transfers);
                    if self.planned_only(owned) {
                        self.emit_planned_release(&format!("*({pointer_c})"), self.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &pointer_ty), &pointer_ty);
                    }
                    self.push(&format!("        *({pointer_c}) = {dest};"));
                    if self.planned_only(owned) {
                        self.emit_move_zero(&dest, &ty);
                    }
                    self.push("    }");
                } else if self.planned_only(self.statement_plan().map(super::super::plan::transfers)) {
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
            Statement::Call {
                callee,
                type_args,
                args,
                receiver,
                result,
            } => {
                self.emit_call(
                    span,
                    callee,
                    &self.statement_call_type_args(statement, type_args),
                    args,
                    receiver.as_deref(),
                    result.as_ref(),
                );
            }
            Statement::Discard { value } => {
                self.emit_line_directive(span);
                // A discarded literal with a fixed-array field that only a
                // store can fill has no C initializer form: the literal is
                // built in a statement-local destination and released.
                if let ValueKind::StructLit { fields, .. } = &value.kind {
                    if self.fixed_array_field_needs_stores(fields) {
                        let ty = self.substitute(&value.ty);
                        let dest = self.unique_local("__cl_discard");
                        self.push("    {");
                        self.push(&format!(
                            "        {} = {};",
                            declarator(&ty, &dest, self.types),
                            self.empty_state(&ty)
                        ));
                        self.emit_struct_literal_fields(&dest, &ty, fields);
                        if let Some(recipe) = self.discard_release_recipe() {
                            self.emit_typed_release(&dest, recipe, &ty);
                        }
                        self.push("    }");
                        return;
                    }
                }
                // A discarded fixed-array value with no C expression result
                // writes into a statement-local destination that the cleanup
                // releases when the elements own storage: a closure call
                // through its hidden out-parameter, and a conditional per
                // arm, because a `?:` cannot pass the hidden out-parameter a
                // fixed-array call arm needs.
                if value.ty.is_fixed_array() {
                    // A plain fixed-array call returns through a hidden
                    // trailing destination, so a discarded call needs a
                    // statement-local destination too. The `(void)` read keeps
                    // the destination from tripping the unused-variable
                    // warning when its elements are duplicable.
                    if let ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    } = &value.kind
                    {
                        self.emit_guards(value);
                        let ty = self.substitute(&value.ty);
                        let dest = self.unique_local("__cl_discard");
                        self.push("    {");
                        self.push(&format!(
                            "        {} = {};",
                            declarator(&ty, &dest, self.types),
                            self.empty_state(&ty)
                        ));
                        let call = self.call_with_destination(
                            callee,
                            &self.value_call_type_args(value, type_args),
                            args,
                            receiver.as_deref(),
                            &dest,
                        );
                        self.push(&format!("        {call};"));
                        self.push(&format!("        (void)({dest});"));
                        if let Some(recipe) = self.discard_release_recipe() {
                            self.emit_typed_release(&dest, recipe, &ty);
                        }
                        self.push("    }");
                        return;
                    }
                    if let ValueKind::ClosureCall { callable, args } = &value.kind {
                        self.emit_guards(value);
                        let ty = self.substitute(&value.ty);
                        let dest = self.unique_local("__cl_discard");
                        self.push("    {");
                        self.push(&format!(
                            "        {} = {};",
                            declarator(&ty, &dest, self.types),
                            self.empty_state(&ty)
                        ));
                        let call =
                            self.closure_call_with_destination(callable, args, Some(&dest));
                        self.push(&format!("        {call};"));
                        if let Some(recipe) = self.discard_release_recipe() {
                            self.emit_typed_release(&dest, recipe, &ty);
                        }
                        self.push("    }");
                        return;
                    }
                    if let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = &value.kind
                    {
                        let ty = self.substitute(&value.ty);
                        self.emit_fixed_array_conditional_discard(
                            &ty,
                            condition,
                            then_value,
                            else_value,
                        );
                        return;
                    }
                }
                // A discarded struct conditional evaluates the selected arm.
                // An all-fresh literal pair stores through one discard
                // destination, so a call-filled fixed-array field receives its
                // hidden destination. A pair with an owning place field keeps
                // only the condition: copying the place into a discarded
                // destination would release the caller's storage.
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &value.kind
                {
                    let ty = self.substitute(&value.ty);
                    if matches!(ty.kind, TyKind::Struct(..)) {
                        // The plan stores the chosen arm into the destination
                        // when both arms can be stored there.
                        let stored = self.statement_plan().map(|ops| {
                            ops.iter().any(|op| matches!(op, Operation::Store { target: Target::Pointee(_), .. }))
                        });
                        if self.planned_only(stored) {
                            let dest = self.unique_local("__cl_discard");
                            self.push("    {");
                            self.push(&format!(
                                "        {} = {};",
                                declarator(&ty, &dest, self.types),
                                self.empty_state(&ty)
                            ));
                            self.emit_struct_conditional_assign(
                                &dest,
                                &ty,
                                condition,
                                then_value,
                                else_value,
                            );
                            if let Some(recipe) = self.discard_release_recipe() {
                                self.emit_typed_release(&dest, recipe, &ty);
                            } else {
                                self.push(&format!("        (void)({dest});"));
                            }
                            self.push("    }");
                        } else {
                            self.emit_guards(condition);
                            let condition_c = self.value(condition);
                            self.push(&format!("    if ({condition_c}) {{"));
                            self.emit_guards(then_value);
                            self.emit_place_use_marker(then_value);
                            self.push("    } else {");
                            self.emit_guards(else_value);
                            self.emit_place_use_marker(else_value);
                            self.push("    }");
                        }
                        return;
                    }
                }
                // A literal has no C expression form: its leaves materialize
                // into statement temporaries the statement's release frees, so
                // the guards that fill them run here and no value expression is
                // emitted.
                if matches!(
                    value.kind,
                    ValueKind::ArrayLit { .. } | ValueKind::StructLit { .. }
                ) {
                    self.emit_guards(value);
                    return;
                }
                self.emit_guards(value);
                let value_c = self.value(value);
                self.push(&format!("    (void)({value_c});"));
            }
            Statement::ReleaseTemp(release) => {
                self.emit_line_directive(span);
                let place = release.place();
                if let Some(recipe) = self.statement_plan().and_then(|ops| super::super::plan::released_recipe(ops, |target| releases_place(target, &place))) {
                    self.emit_place_release(&place, recipe);
                }
            }
            Statement::Guards { checks } => {
                self.emit_line_directive(span);
                for check in checks {
                    self.emit_guards(check);
                }
            }
            Statement::Borrow { .. }
            | Statement::Drop { .. }
            | Statement::Defer { .. }
            | Statement::ScopeEnd { .. }
            | Statement::ScopeExit { .. } => {}
            Statement::Nop => self.emit_line_directive(span),
        }
    }

}
