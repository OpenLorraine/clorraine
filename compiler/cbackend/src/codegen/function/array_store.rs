//! Fixed-array stores, conditional stores and place use markers.


use clc_front::backend::ir::{Operation, Place, PlaceBase, Value, ValueKind};
use clc_front::backend::ast::UnaryOp;
use clc_front::backend::types::Ty;

use super::super::types::declarator;
use super::super::{Emitter, TakeCapture};
use super::ArrayTarget;
use super::queries::{value_reads_alias, value_reads_base, value_reads_raw_deref};
impl<'a> Emitter<'a> {
    /// Emits a whole-array copy for a fixed-array assignment.
    ///
    /// The target place is rendered and delegated to
    /// [`Self::emit_fixed_array_assign_to`] together with whether the value
    /// reads it, so a value that reads the target survives until the copy has
    /// run.
    pub(in crate::codegen) fn emit_fixed_array_assign(&mut self, target: &Place, ty: &Ty, value: &Value) {
        let target_c = self.place(target);
        // An array target is storage a view binding or a loop alias can read
        // through another base, so the release waits for any named or aliased
        // read the right-hand side carries.
        let ops = self.statement_plan();
        let raw_alias = self.planned_only(ops.map(compare_first));
        let reads_target = self.planned_only(ops.map(|ops| ops.iter().any(|op| matches!(op, Operation::SaveOld { .. }))));
        // The duplicable path only needs an eager temporary when the literal
        // actually reads the destination storage; a named source that names
        // another object does not. An element reached through a loop alias can
        // still name the target, so that case keeps the conservative flag.
        let literal_self_read = value_reads_base(value, target)
            || value_reads_alias(value)
            || value_reads_raw_deref(value);
        // An arm may lend the destination writably while the save holds its
        // old value.
        let outer = std::mem::replace(&mut self.move_destination, Some(target_c.clone()));
        let target = self.array_target(target, &target_c);
        self.raw_alias_order = raw_alias;
        self.emit_fixed_array_assign_to(
            &target,
            ty,
            value,
            reads_target,
            literal_self_read,
        );
        self.raw_alias_order = false;
        self.move_destination = outer;
    }

    /// Emits a whole-array store into a rendered C lvalue.
    ///
    /// C arrays are not assignable, so the bytes travel with `memcpy`. A
    /// literal stores element by element, a conditional branches per arm, and
    /// a by-value call writes into a temporary first, because the callee may
    /// read the target. A right-hand side that renders to the target itself
    /// (`a = a;`) already holds the value, so only its guards can have an
    /// effect. When the target owns elements and the value may read it
    /// (`reads_target`), the old bytes are saved into a zeroed local first and
    /// released once after the copy; otherwise the old value is released
    /// before the copy. `literal_self_read` is the precise subset of
    /// `reads_target` that names the destination storage: a duplicable literal
    /// uses it to decide between an eager temporary and the direct element
    /// stores, because an unrelated named source needs no temporary. The
    /// rendered form lets a run-time element target, a struct-literal field,
    /// and a plain place share one core.
    pub(super) fn emit_fixed_array_assign_to_with_recipes(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        value: &Value,
        reads_target: bool,
        literal_self_read: bool,
        save_recipe: Option<clc_front::backend::ir::RecipeId>,
        array_recipe: Option<clc_front::backend::ir::RecipeId>,
    ) {
        // Only the direct store that asked for it uses the compare-first
        // order; a nested store keeps its own form.
        let raw_alias = std::mem::take(&mut self.raw_alias_order);
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            self.emit_fixed_array_conditional_assign(
                target,
                ty,
                condition,
                then_value,
                else_value,
                literal_self_read,
            );
            return;
        }
        if let ValueKind::ArrayLit { elements, fill } = &value.kind {
            // An array literal has one initializer per element, so it is
            // stored element by element; a `memcpy` cannot name its braces.
            if self.planned_or(self.store_owned(), || self.init_carries_owner(value)) {
                if reads_target {
                    // The literal may read the destination, so its elements are
                    // evaluated into a zeroed temporary first: the reads see
                    // the old value in the frozen left-to-right order. The old
                    // bytes are then saved, the destination is cleared, the
                    // filled bytes are copied in, and the temporary is zeroed
                    // (its elements moved out) before the saved owners release.
                    let rhs = self.unique_local("__cl_rhs");
                    self.push("    {");
                    self.push(&format!(
                        "        {} = {};",
                        declarator(ty, &rhs, self.types),
                        self.empty_state(ty)
                    ));
                    let rhs_target = ArrayTarget::object(&rhs);
                    self.emit_array_assign_to(&rhs_target, ty, elements, fill, false);
                    let save = self.unique_local("__cl_save");
                    self.push(&format!(
                        "        {} = {};",
                        declarator(ty, &save, self.types),
                        self.empty_state(ty)
                    ));
                    self.push(&format!(
                        "        memcpy(&({save}), {}, {});",
                        target.address, target.bytes
                    ));
                    self.push(&format!(
                        "        memset({}, 0, {});",
                        target.address, target.bytes
                    ));
                    self.push(&format!(
                        "        memcpy({}, &({rhs}), {});",
                        target.address, target.bytes
                    ));
                    self.push(&format!(
                        "        memset(&({rhs}), 0, {});",
                        target.bytes
                    ));
                    self.emit_planned_release(&save, save_recipe, ty);
                    self.push("    }");
                } else {
                    // An owned array literal stored element by element first
                    // releases the destination's old elements, as its plan
                    // says; a field of a literal staged before the store
                    // releases the staging slot's field, which is still
                    // empty.
                    let recipe = array_recipe;
                    self.emit_planned_release(&target.text, recipe, ty);
                    self.emit_array_assign_to(target, ty, elements, fill, false);
                }
            } else {
                if literal_self_read {
                    // A duplicable literal may still read the destination it
                    // overwrites: the first element store would change the
                    // value the next element reads, and a fill expression
                    // would be re-evaluated against the partly stored array.
                    // Evaluate the literal into a temporary first, then copy
                    // it over the destination in one step.
                    let rhs = self.unique_local("__cl_rhs");
                    self.push("    {");
                    self.push(&format!(
                        "        {} = {};",
                        declarator(ty, &rhs, self.types),
                        self.empty_state(ty)
                    ));
                    let rhs_target = ArrayTarget::object(&rhs);
                    self.emit_array_assign_to(&rhs_target, ty, elements, fill, false);
                    self.push(&format!(
                        "        memcpy({}, &({rhs}), {});",
                        target.address, target.bytes
                    ));
                    self.push("    }");
                } else {
                    self.emit_array_assign_to(target, ty, elements, fill, false);
                }
            }
            return;
        }
        if let ValueKind::Call {
            callee,
            type_args,
            args,
            receiver,
        } = &value.kind
        {
            // A by-value fixed-array call writes through a hidden out-parameter,
            // so it needs storage before the target is released. The call runs
            // into a fresh temporary first, because the callee may read the
            // target.
            if let Some(receiver) = receiver.as_deref() {
                self.emit_guards(receiver);
            }
            for arg in args {
                self.emit_guards(arg);
            }
            let temp = self.unique_local("__cl_call");
            self.push("    {");
            self.push(&format!(
                "        {} = {};",
                declarator(ty, &temp, self.types),
                self.empty_state(ty)
            ));
            let call =
                self.call_with_destination_form(self.call_form(value), 
                    callee,
                    &self.value_call_type_args(value, type_args),
                    args,
                    receiver.as_deref(),
                    &temp,
                );
            self.push(&format!("        {call};"));
            if self.planned_or(self.store_owned(), || self.init_carries_owner(value)) {
                self.emit_planned_release(&target.text, array_recipe, ty);
            }
            self.push(&format!(
                "        memcpy({}, &({temp}), {});",
                target.address, target.bytes
            ));
            self.emit_move_zero(&temp, ty);
            self.push("    }");
            return;
        }
        if let ValueKind::ClosureCall { callable, args } = &value.kind {
            // A lifted closure with a by-value fixed-array return uses the same
            // hidden out-parameter ABI, with the destination after the
            // environment and the lambda's own arguments.
            self.emit_guards(callable);
            for arg in args {
                self.emit_guards(arg);
            }
            let temp = self.unique_local("__cl_call");
            self.push("    {");
            self.push(&format!(
                "        {} = {};",
                declarator(ty, &temp, self.types),
                self.empty_state(ty)
            ));
            let call = self.closure_call_with_destination(value, callable, args, Some(&temp));
            self.push(&format!("        {call};"));
            if self.planned_or(self.store_owned(), || self.init_carries_owner(value)) {
                self.emit_planned_release(&target.text, array_recipe, ty);
            }
            self.push(&format!(
                "        memcpy({}, &({temp}), {});",
                target.address, target.bytes
            ));
            self.emit_move_zero(&temp, ty);
            self.push("    }");
            return;
        }
        let value_c = self.value(value);
        if value_c == target.text {
            self.emit_guards(value);
            return;
        }
        if !self.planned_or(self.store_owned(), || self.init_carries_owner(value)) {
            self.emit_guards(value);
            let value_c = self.store_text(value, ty);
            let source = self.array_source_address(value, &value_c);
            self.push(&format!(
                "    memcpy({}, {source}, {});",
                target.address, target.bytes
            ));
            return;
        }
        if !reads_target {
            // The value does not read the target, so the old value is released
            // before the value is evaluated.
            self.emit_planned_release(&target.text, array_recipe, ty);
            self.emit_guards(value);
            let value_c = self.store_text(value, ty);
            let source = self.array_source_address(value, &value_c);
            self.push(&format!(
                "    memcpy({}, {source}, {});",
                target.address, target.bytes
            ));
            self.emit_arm_source_moves(value, ty);
            return;
        }
        // The value reads the target, so the old value must survive until the
        // bytes have been copied. Save it by byte copy, copy the new value in,
        // then release the saved old value.
        let save = self.unique_local("__cl_save");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &save, self.types),
            self.empty_state(ty)
        ));
        self.push(&format!(
            "        memcpy(&({save}), {}, {});",
            target.address, target.bytes
        ));
        self.emit_guards(value);
        // The original source of a transfer materialization is the place it
        // copied; that place's adjusted address is the one the caller passed.
        // A source with no place address is compared through the stable
        // temporary the store materialized.
        let value_c = self.store_text(value, ty);
        let source = self.array_source_address(value, &value_c);
        let alias_source = self
            .array_alias_address(value)
            .unwrap_or_else(|| source.clone());
        self.push(&format!(
            "        memcpy({}, {source}, {});",
            target.address, target.bytes
        ));
        // A source read through a raw pointer may be the target itself: it is
        // compared before it is emptied, so a self-move keeps its value and
        // empties only the duplicate save.
        let raw_source = raw_alias;
        if !raw_source {
            self.emit_arm_source_moves(value, ty);
        }
        // The source may be the target's own storage. The saved bytes then
        // repeat the value the target still owns, so releasing the save would
        // free the same elements a second time. Compare the original source
        // address with the target address and clear the duplicate save on the
        // self-alias path. The address is taken from the source before the
        // stable copy, because an adjusted array parameter already names the
        // array's address.
        self.push(&format!(
            "        if (((void *)({alias_source})) == ((void *)({}))) {{",
            target.address
        ));
        self.push(&format!("            cl_zero(&({save}));"));
        self.push("        } else {");
        if raw_source {
            self.emit_arm_source_moves(value, ty);
        }
        self.emit_planned_release(&save, save_recipe, ty);
        self.push("        }");
        self.push("    }");
    }

    /// Emits a fixed-array conditional into a rendered target.
    ///
    /// The condition is evaluated once and each arm runs inside its own
    /// branch, so an arm's guards and calls execute only when the arm is
    /// chosen. A duplicable destination takes a byte copy per arm. An owned
    /// destination saves its old value first: it stays alive while the chosen
    /// arm is stored, an arm that names the target copies the saved value
    /// back, and the saved value is released once afterwards.
    pub(super) fn emit_fixed_array_conditional_assign_with_recipe(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
        literal_self_read: bool,
        save_recipe: Option<clc_front::backend::ir::RecipeId>,
    ) {
        if !self.planned_or(self.store_owned(), || self.init_carries_owner(then_value) || self.init_carries_owner(else_value)) {
            if !self.init_fill_guards_emitted {
                self.emit_guards(condition);
            }
            let condition_c = self.value(condition);
            self.push(&format!("    if ({condition_c}) {{"));
            let saved_fill_guards = self.init_fill_guards_emitted;
            self.init_fill_guards_emitted = false;
            // A module initializer never walks an arm eagerly, so the arm's
            // element stores run their own checks too.
            let saved_walked_guards = std::mem::replace(&mut self.init_walked_guards, false);
            self.emit_fixed_array_assign_arm(
                target,
                ty,
                then_value,
                None,
                literal_self_read,
            );
            self.push("    } else {");
            self.emit_fixed_array_assign_arm(
                target,
                ty,
                else_value,
                None,
                literal_self_read,
            );
            self.push("    }");
            self.init_fill_guards_emitted = saved_fill_guards;
            self.init_walked_guards = saved_walked_guards;
            return;
        }
        // The old target must survive until the chosen arm has been stored,
        // because an arm may name the target itself. The old bytes are saved
        // first and released after the branch; an arm that names the target
        // copies the saved value back, which empties the save so its release
        // is a no-op.
        let save = self.unique_local("__cl_save");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &save, self.types),
            self.empty_state(ty)
        ));
        self.push(&format!(
            "        memcpy(&({save}), {}, {});",
            target.address, target.bytes
        ));
        // A take of the destination inside the condition may transfer the
        // saved array to a callee before the arm stores the replacement. The
        // same runtime alias capture the scalar conditional store uses records
        // whether that take ran and named this array, so the saved bytes are
        // zeroed before the release instead of being freed again.
        let mut pointees = Vec::new();
        self.consumed_pointees(condition, &mut pointees);
        self.consumed_pointees(then_value, &mut pointees);
        self.consumed_pointees(else_value, &mut pointees);
        // A named-place take of the destination is a place move-out; it also
        // needs the capture. `arm_consumes_target` compares by containment, so
        // a subobject take creates the capture and the runtime range decides.
        let place_consumed = self.arm_consumes_target(condition, &target.text)
            || self.arm_consumes_target(then_value, &target.text)
            || self.arm_consumes_target(else_value, &target.text);
        let planned_capture = self.conditional_of_arm(then_value).map(|plan| plan.consumed_range);
        let capture = self.planned_or(planned_capture, || place_consumed
            || pointees
                .iter()
                .any(|pointee| self.init_carries_owner(pointee)))
            .then(|| TakeCapture {
                flag: self.unique_local("__cl_take_alias"),
                address: target.address.clone(),
                save_base: format!("&({save})"),
                save_bytes: format!("sizeof({save})"),
                offset: self.unique_local("__cl_take_off"),
                length: self.unique_local("__cl_take_len"),
            });
        let has_capture = capture.is_some();
        if let Some(capture) = &capture {
            self.push(&format!("        bool {} = 0;", capture.flag));
            self.push(&format!("        unsigned long {} = 0;", capture.offset));
            self.push(&format!("        unsigned long {} = 0;", capture.length));
        }
        let alias_capture = capture.clone();
        let mut live_captures = self.take_capture.clone();
        if let Some(capture) = capture {
            live_captures.push(capture);
        }
        let saved_capture = std::mem::replace(&mut self.take_capture, live_captures);
        if !self.init_fill_guards_emitted {
            self.emit_guards(condition);
        }
        let condition_c = self.value(condition);
        if has_capture {
            // Settle the take range before either arm runs, exactly as the
            // scalar conditional store does: the condition runs once into a
            // local, the range is read, and the branch uses the local.
            let cond_local = self.unique_local("__cl_cond");
            self.push(&format!("        bool {cond_local} = {condition_c};"));
            if let Some(capture) = &alias_capture {
                self.push(&format!("        if ({}) {{", capture.flag));
                self.push(&format!(
                    "            memset((char *)({}) + ({}), 0, ({}));",
                    capture.save_base, capture.offset, capture.length
                ));
                self.push("        }");
            }
            self.push(&format!("        if ({cond_local}) {{"));
        } else {
            self.push(&format!("        if ({condition_c}) {{"));
        }
        let saved_fill_guards = self.init_fill_guards_emitted;
        self.init_fill_guards_emitted = false;
        // A module initializer never walks an arm eagerly, so the arm's
        // element stores run their own checks too.
        let saved_walked_guards = std::mem::replace(&mut self.init_walked_guards, false);
        // Each arm's work is recorded under its arm, at the conditional's own
        // operand site.
        self.emit_fixed_array_assign_arm(
            target,
            ty,
            then_value,
            Some(&save),
            literal_self_read,
        );
        self.push("        } else {");
        self.emit_fixed_array_assign_arm(
            target,
            ty,
            else_value,
            Some(&save),
            literal_self_read,
        );
        self.push("        }");
        self.init_fill_guards_emitted = saved_fill_guards;
        self.init_walked_guards = saved_walked_guards;
        // An arm-time take records the flag only while the chosen arm runs;
        // clear the consumed save subrange after the branch as the scalar
        // conditional store does.
        if let Some(capture) = &alias_capture {
            self.push(&format!("        if ({}) {{", capture.flag));
            self.push(&format!(
                "            memset((char *)({}) + ({}), 0, ({}));",
                capture.save_base, capture.offset, capture.length
            ));
            self.push("        }");
        }
        self.take_capture = saved_capture;
        self.emit_planned_release(&save, save_recipe, ty);
        self.push("    }");
    }

    /// Emits a discarded fixed-array conditional.
    ///
    /// The conditional's value is unused, so a place-rooted arm is a read, not
    /// a move: copying it into a discard temporary and zeroing the place would
    /// empty a binding the surrounding code still owns. Only a fresh arm is
    /// evaluated into a temporary and released, and a nested conditional
    /// recurses on the selected path.
    pub(in crate::codegen) fn emit_fixed_array_conditional_discard(
        &mut self,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
    ) {
        // The plan stores every arm that does not read an owning place into
        // the destination.
        let stored = self.conditional_of_arm(then_value).map(|plan| {
            plan.arms.iter().any(|arm| arm.operations.iter().any(|op| matches!(op, Operation::Store { .. })))
        });
        let needs_dest = self.planned_only(stored);
        let mut target = None;
        if needs_dest {
            let dest = self.unique_local("__cl_discard");
            self.push("    {");
            self.push(&format!(
                "        {} = {};",
                declarator(ty, &dest, self.types),
                self.empty_state(ty)
            ));
            target = Some(ArrayTarget::object(&dest));
        }
        self.emit_guards(condition);
        let condition_c = self.value(condition);
        self.push(&format!("    if ({condition_c}) {{"));
        self.emit_fixed_array_discard_arm(ty, then_value, target.as_ref());
        self.push("    } else {");
        self.emit_fixed_array_discard_arm(ty, else_value, target.as_ref());
        self.push("    }");
        if let Some(target) = &target {
            if let Some(recipe) = self.discard_release_recipe() {
                self.emit_typed_release(&target.text, recipe, ty);
            }
        }
        if needs_dest {
            self.push("    }");
        }
    }

    /// Emits one arm of a discarded fixed-array conditional.
    pub(in crate::codegen) fn emit_fixed_array_discard_arm(
        &mut self,
        ty: &Ty,
        arm: &Value,
        target: Option<&ArrayTarget>,
    ) {
        let saved = self.eager_guards;
        self.eager_guards = false;
        self.emit_fixed_array_discard_arm_inner(ty, arm, target);
        self.eager_guards = saved;
    }

    /// One arm behind [`Self::emit_fixed_array_discard_arm`].
    fn emit_fixed_array_discard_arm_inner(
        &mut self,
        ty: &Ty,
        arm: &Value,
        target: Option<&ArrayTarget>,
    ) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("        if ({condition_c}) {{"));
            self.emit_fixed_array_discard_arm(ty, then_value, target);
            self.push("        } else {");
            self.emit_fixed_array_discard_arm(ty, else_value, target);
            self.push("        }");
            return;
        }
        let read = self.arm_plan(arm).map(|plan| !plan.operations.iter().any(|op| matches!(op, Operation::Store { .. })));
        if self.planned_only(read) {
            // The selector and any index guards still run; the bytes stay with
            // the caller. The `sizeof` marker keeps the C build warning-free
            // when the arm's only source use is the skipped read.
            self.emit_guards(arm);
            self.emit_place_use_marker(arm);
            return;
        }
        let Some(target) = target else {
            return;
        };
        self.emit_fixed_array_assign_arm(target, ty, arm, None, false);
    }

    /// Marks the caller storage a discarded place arm reads as used.
    ///
    /// The discard never evaluates the place, so without a marker the C
    /// compiler can report the source binding as set but never used. A
    /// `sizeof` marker names the storage without reading it or running an
    /// index expression; the guards already ran separately. A fixed-array
    /// parameter is a pointer in C, where `sizeof` on it fails
    /// `-Wsizeof-array-argument`, so it is marked through its address, as the
    /// parameter markers are.
    pub(in crate::codegen) fn emit_place_use_marker(&mut self, value: &Value) {
        match &value.kind {
            ValueKind::Place(place) => {
                let text = self.value(value);
                let array_param = matches!(
                    &place.base,
                    PlaceBase::Param(name) if !self.pointer_params.contains(name)
                ) && place.projections.is_empty()
                    && self.substitute(&value.ty).is_fixed_array();
                if array_param {
                    self.push(&format!("        if (sizeof(&{text})) {{ }}"));
                } else {
                    self.push(&format!("        if (sizeof({text})) {{ }}"));
                }
            }
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.emit_place_use_marker(base);
            }
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => self.emit_place_use_marker(operand),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.emit_place_use_marker(then_value);
                self.emit_place_use_marker(else_value);
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.emit_place_use_marker(element);
                }
                if let Some(fill) = fill {
                    self.emit_place_use_marker(fill);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.emit_place_use_marker(field);
                }
            }
            ValueKind::Cast { value, .. } => self.emit_place_use_marker(value),
            _ => {}
        }
    }

}

/// True when the planned store compares the source and destination addresses
/// before it empties any source: a source read through a raw pointer may be
/// the destination itself, so it is emptied only when the addresses differ.
pub(super) fn compare_first(ops: &[Operation]) -> bool {
    let compare = ops.iter().position(|op| matches!(op, Operation::CompareAddresses { .. }));
    let clear = ops.iter().position(|op| matches!(op, Operation::Clear { .. }));
    matches!((compare, clear), (Some(compare), Some(clear)) if compare < clear)
}
