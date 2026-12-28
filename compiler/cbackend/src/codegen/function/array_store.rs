//! Fixed-array stores, conditional stores and place use markers.

use clc_ir::graph::{LenForm, Place, PlaceBase, Value, ValueKind};
use clc_ir::plan::Operation;
use clc_ir::types::Ty;

use super::super::ctree::expr::{same_c, CExpr, PrefixToken};
use super::super::ctree::ident::CIdent;
use super::super::ctree::stmt::CStmt;
use super::super::render::{address_of, same_address};
use super::super::{Emitter, TakeCapture};
use super::ArrayTarget;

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
        let literal_self_read = self.move_self_reads_target(value);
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
    /// (`a = a;`) already holds the value, so only its checks can have an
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
        save_recipe: Option<clc_ir::plan::RecipeId>,
        array_recipe: Option<clc_ir::plan::RecipeId>,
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
            let owned = self.planned_only(self.store_owned());
            if owned && reads_target {
                // The literal may read the destination, so its elements are
                // evaluated into a zeroed temporary first: the reads see
                // the old value in the frozen left-to-right order. The old
                // bytes are then saved, the destination is cleared, the
                // filled bytes are copied in, and the temporary is zeroed
                // (its elements moved out) before the saved owners release.
                let rhs = self.unique_local("__cl_rhs");
                self.block(4, |emitter| {
                    let filled = emitter.filled_temporary(&rhs, ty, elements, fill);
                    let save = emitter.saved_array(target, ty);
                    let clear = |address: &CExpr| vec![address.clone(), CExpr::integer(0), target.bytes.clone()];
                    emitter.call_runtime(8, "memset", clear(&target.address));
                    emitter.copy_array(8, target, filled.address.clone());
                    emitter.call_runtime(8, "memset", clear(&filled.address));
                    emitter.emit_planned_release(&save, save_recipe, ty);
                });
            } else if owned {
                // An owned array literal stored element by element first
                // releases the destination's old elements, as its plan
                // says; a field of a literal staged before the store
                // releases the staging slot's field, which is still
                // empty.
                self.emit_planned_release(&target.text, array_recipe, ty);
                self.emit_array_assign_to(target, ty, elements, fill, false);
            } else if literal_self_read {
                // A duplicable literal may still read the destination it
                // overwrites: the first element store would change the
                // value the next element reads, and a fill expression
                // would be re-evaluated against the partly stored array.
                // Evaluate the literal into a temporary first, then copy
                // it over the destination in one step.
                if self.emit_reread_fill(target, ty, elements, fill) {
                    return;
                }
                let rhs = self.unique_local("__cl_rhs");
                self.block(4, |emitter| {
                    let filled = emitter.filled_temporary(&rhs, ty, elements, fill);
                    if target.is_volatile {
                        // `memcpy` would drop the qualifier, and may split an
                        // access to a register.
                        emitter.emit_volatile_array_copy(target, ty, &CExpr::named(&rhs));
                    } else {
                        emitter.copy_array(8, target, filled.address);
                    }
                });
            } else {
                self.emit_array_assign_to(target, ty, elements, fill, false);
            }
            return;
        }
        if let ValueKind::Call { .. } = &value.kind {
            // A by-value fixed-array call writes through a hidden out-parameter,
            // so it needs storage before the target is released. The call runs
            // into a fresh temporary first, because the callee may read the
            // target.
            let temp = self.unique_local("__cl_call");
            let result = CExpr::named(&temp);
            self.block(4, |emitter| {
                emitter.declare(8, ty, &temp, emitter.empty_value(ty));
                if let Some(call) = emitter.call_into(value, &result) {
                    emitter.statement(CStmt::expression(8, call));
                }
                if emitter.planned_only(emitter.store_owned()) {
                    emitter.emit_planned_release(&target.text, array_recipe, ty);
                }
                emitter.copy_array(8, target, address_of(result.clone()));
                emitter.emit_move_zero(&result, ty);
            });
            return;
        }
        if self.type_parameter_zero(value).is_some() {
            match save_recipe.filter(|_| array_recipe.is_none() && self.planned_only(self.store_owned())) {
                // The plan of a store through a pointer or into an element
                // chosen at run time releases the old value from a save.
                Some(recipe) => self.block(4, |emitter| {
                    let save = emitter.saved_array(target, ty);
                    emitter.zero_array(8, target);
                    emitter.emit_typed_release(&save, recipe, ty);
                }),
                None => {
                    if self.planned_only(self.store_owned()) {
                        self.emit_planned_release(&target.text, array_recipe, ty);
                    }
                    self.zero_array(4, target);
                }
            }
            return;
        }
        if same_c(&self.value(value), &target.text) {
            return;
        }
        let owned = self.planned_only(self.store_owned());
        if !owned || !reads_target {
            // The value does not read the target, so the old value is released
            // before the value is evaluated.
            if owned {
                self.emit_planned_release(&target.text, array_recipe, ty);
            }
            let stored = self.store_value(value, ty);
            if !owned && self.value_storage_volatile(value) {
                // `memcpy` would drop the qualifier of what it reads.
                self.emit_volatile_array_copy(target, ty, &stored);
                return;
            }
            let source = self.array_source_address(value, &stored);
            self.copy_array(4, target, source);
            if owned {
                self.emit_arm_source_moves(value, ty);
            }
            return;
        }
        // The value reads the target, so the old value must survive until the
        // bytes have been copied. Save it by byte copy, copy the new value in,
        // then release the saved old value.
        self.block(4, |emitter| {
            let save = emitter.saved_array(target, ty);
            // The original source of a transfer materialization is the place it
            // copied; that place's adjusted address is the one the caller passed.
            // A source with no place address is compared through the stable
            // temporary the store materialized.
            let stored = emitter.store_value(value, ty);
            let source = emitter.array_source_address(value, &stored);
            let alias_source = emitter.array_alias_address(value).unwrap_or_else(|| source.clone());
            emitter.copy_array(8, target, source);
            // A source read through a raw pointer may be the target itself: it is
            // compared before it is emptied, so a self-move keeps its value and
            // empties only the duplicate save.
            if !raw_alias {
                emitter.emit_arm_source_moves(value, ty);
            }
            // The source may be the target's own storage. The saved bytes then
            // repeat the value the target still owns, so releasing the save would
            // free the same elements a second time. Compare the original source
            // address with the target address and clear the duplicate save on the
            // self-alias path. The address is taken from the source before the
            // stable copy, because an adjusted array parameter already names the
            // array's address.
            emitter.branch(
                8,
                same_address(alias_source, target.address.clone()),
                |emitter| emitter.call_runtime(12, "cl_zero", vec![address_of(save.clone())]),
                |emitter| {
                    if raw_alias {
                        emitter.emit_arm_source_moves(value, ty);
                    }
                    emitter.emit_planned_release(&save, save_recipe, ty);
                },
            );
        });
    }

    /// Writes zeros over a fixed array: the value of `T {}` for an array `T`.
    pub(in crate::codegen) fn zero_array(&mut self, indent: usize, target: &ArrayTarget) {
        self.call_runtime(indent, "memset", vec![target.address.clone(), CExpr::integer(0), target.bytes.clone()]);
    }

    /// Fills the fresh temporary `target` with a fixed-array value.
    ///
    /// What the temporary held before is not released. A call writes through its
    /// hidden destination and releases what it finds there, so the temporary is
    /// emptied first: in a loop it still has the bytes it handed on.
    pub(super) fn adopt_array(&mut self, target: &ArrayTarget, value: &Value) {
        match &value.kind {
            ValueKind::Conditional { condition, then_value, else_value } if self.array_arm_needs_statement(value) => {
                let condition = self.value(condition);
                self.branch(
                    4,
                    condition,
                    |emitter| emitter.adopt_array(target, then_value),
                    |emitter| emitter.adopt_array(target, else_value),
                );
            }
            // A selection between arrays is not an lvalue; it already decays to
            // the chosen array's first element.
            ValueKind::Conditional { .. } => {
                let source = self.value(value);
                self.copy_array(4, target, source);
            }
            ValueKind::Call { .. } => {
                self.zero_array(4, target);
                if let Some(call) = self.call_into(value, &target.text) {
                    self.statement(CStmt::expression(4, call));
                }
            }
            _ if self.type_parameter_zero(value).is_some() => self.zero_array(4, target),
            _ => {
                let stored = self.value(value);
                let source = self.array_source_address(value, &stored);
                self.copy_array(4, target, source);
            }
        }
    }

    /// True for a conditional of arrays with an arm that C has no array for: a
    /// call, or the zero of a type parameter.
    fn array_arm_needs_statement(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.array_arm_needs_statement(then_value) || self.array_arm_needs_statement(else_value)
            }
            ValueKind::Call { .. } => true,
            _ => self.type_parameter_zero(value).is_some(),
        }
    }

    /// Declares the temporary `rhs` and fills it with an array literal.
    fn filled_temporary(&mut self, rhs: &CIdent, ty: &Ty, elements: &[Value], fill: &Option<Box<Value>>) -> ArrayTarget {
        self.declare(8, ty, rhs, self.empty_value(ty));
        let filled = ArrayTarget::object(CExpr::named(rhs));
        self.emit_array_assign_to(&filled, ty, elements, fill, false);
        filled
    }

    /// Declares a save and copies the old bytes of `target` into it.
    fn saved_array(&mut self, target: &ArrayTarget, ty: &Ty) -> CExpr {
        let local = self.unique_local("__cl_save");
        self.declare(8, ty, &local, self.empty_value(ty));
        let save = CExpr::name(local);
        self.call_runtime(8, "memcpy", vec![address_of(save.clone()), target.address.clone(), target.bytes.clone()]);
        save
    }

    /// Emits a fixed-array conditional into a rendered target.
    ///
    /// The condition is evaluated once and each arm runs inside its own
    /// branch, so an arm's checks and calls execute only when the arm is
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
        save_recipe: Option<clc_ir::plan::RecipeId>,
    ) {
        if !self.planned_only(self.store_owned()) {
            let condition = self.value(condition);
            self.branch(
                4,
                condition,
                |emitter| emitter.emit_fixed_array_assign_arm(target, ty, then_value, None, literal_self_read),
                |emitter| emitter.emit_fixed_array_assign_arm(target, ty, else_value, None, literal_self_read),
            );
            return;
        }
        // The old target must survive until the chosen arm has been stored,
        // because an arm may name the target itself. The old bytes are saved
        // first and released after the branch; an arm that names the target
        // copies the saved value back, which empties the save so its release
        // is a no-op.
        self.block(4, |emitter| {
            let save = emitter.saved_array(target, ty);
            // A take of the destination inside the condition may transfer the
            // saved array to a callee before the arm stores the replacement. The
            // same runtime alias capture the scalar conditional store uses records
            // whether that take ran and named this array, so the saved bytes are
            // zeroed before the release instead of being freed again.
            let planned_capture = emitter.conditional_of_arm(then_value).map(|plan| plan.consumed_range);
            let capture = emitter.planned_only(planned_capture).then(|| TakeCapture {
                flag: emitter.unique_local("__cl_take_alias"),
                address: target.address.clone(),
                save_base: address_of(save.clone()),
                save_bytes: CExpr::size_of(save.clone()),
                offset: emitter.unique_local("__cl_take_off"),
                length: emitter.unique_local("__cl_take_len"),
            });
            let outer = emitter.open_capture(8, capture.as_ref());
            // The take range is settled before either arm runs, exactly as the
            // scalar conditional store does it.
            let condition = emitter.settled_condition(8, condition, capture.as_ref());
            // Each arm's work is recorded under its arm, at the conditional's own
            // operand site.
            emitter.branch(
                8,
                condition,
                |emitter| emitter.emit_fixed_array_assign_arm(target, ty, then_value, Some(&save), literal_self_read),
                |emitter| emitter.emit_fixed_array_assign_arm(target, ty, else_value, Some(&save), literal_self_read),
            );
            // An arm-time take records the flag only while the chosen arm runs;
            // clear the consumed save subrange after the branch as the scalar
            // conditional store does.
            emitter.clear_consumed(8, capture.as_ref());
            emitter.take_capture = outer;
            emitter.emit_planned_release(&save, save_recipe, ty);
        });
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
        let condition = self.value(condition);
        if !self.planned_only(stored) {
            self.emit_fixed_array_discard_branch(4, ty, condition, then_value, else_value, None);
            return;
        }
        let dest = self.unique_local("__cl_discard");
        self.block(4, |emitter| {
            emitter.declare(8, ty, &dest, emitter.empty_value(ty));
            let target = ArrayTarget::object(CExpr::named(&dest));
            emitter.emit_fixed_array_discard_branch(4, ty, condition, then_value, else_value, Some(&target));
            match emitter.discard_release_recipe() {
                Some(recipe) => emitter.emit_typed_release(&target.text, recipe, ty),
                // Nothing reads what the arms stored.
                None => emitter.mark_used(8, CExpr::named(&dest)),
            }
        });
    }

    /// Emits the branch of a discarded fixed-array conditional.
    fn emit_fixed_array_discard_branch(
        &mut self,
        indent: usize,
        ty: &Ty,
        condition: CExpr,
        then_value: &Value,
        else_value: &Value,
        target: Option<&ArrayTarget>,
    ) {
        self.branch(
            indent,
            condition,
            |emitter| emitter.emit_fixed_array_discard_arm(ty, then_value, target),
            |emitter| emitter.emit_fixed_array_discard_arm(ty, else_value, target),
        );
    }

    /// Emits one arm of a discarded fixed-array conditional.
    fn emit_fixed_array_discard_arm(&mut self, ty: &Ty, arm: &Value, target: Option<&ArrayTarget>) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            let condition = self.value(condition);
            self.emit_fixed_array_discard_branch(8, ty, condition, then_value, else_value, target);
            return;
        }
        let read = self.arm_plan(arm).map(|plan| !plan.operations.iter().any(|op| matches!(op, Operation::Store { .. })));
        if self.planned_only(read) {
            // The selector and any index checks still run; the bytes stay with
            // the caller. The `sizeof` marker keeps the C build warning-free
            // when the arm's only source use is the skipped read.
            self.emit_place_use_marker(arm);
            return;
        }
        let Some(target) = target else {
            return;
        };
        self.emit_fixed_array_assign_arm(target, ty, arm, None, false);
    }

    /// Adds `if (sizeof(object)) { }`, which counts as a use of `object` and
    /// reads nothing.
    pub(in crate::codegen) fn mark_used(&mut self, indent: usize, object: CExpr) {
        self.statement(CStmt::inline_branch(indent, CExpr::size_of(object), Vec::new()));
    }

    /// Marks the caller storage a discarded place arm reads as used.
    ///
    /// The discard never evaluates the place, so without a marker the C
    /// compiler can report the source binding as set but never used. A
    /// `sizeof` marker names the storage without reading it or running an
    /// index expression; the checks already ran separately. A fixed-array
    /// parameter is a pointer in C, where `sizeof` on it fails
    /// `-Wsizeof-array-argument`, so it is marked through its address, as the
    /// parameter markers are.
    pub(in crate::codegen) fn emit_place_use_marker(&mut self, value: &Value) {
        self.emit_place_use_marker_at(value, 8);
    }

    /// Emits a use marker for every place leaf under `value` with the given
    /// indentation.
    pub(in crate::codegen) fn emit_place_use_marker_at(&mut self, value: &Value, indent: usize) {
        match &value.kind {
            ValueKind::Place(place) => {
                let array_param = matches!(
                    &place.base,
                    PlaceBase::Param(name) if !self.pointer_params.contains(name)
                ) && place.projections.is_empty()
                    && self.substitute(&value.ty).is_fixed_array();
                let object = self.value(value);
                let read = if array_param { CExpr::prefix(PrefixToken::AddressOf, object) } else { object };
                self.mark_used(indent, read);
            }
            ValueKind::Member { base, .. } => self.emit_place_use_marker_at(base, indent),
            ValueKind::Index { base, index } => {
                self.emit_place_use_marker_at(base, indent);
                self.emit_place_use_marker_at(index, indent);
            }
            ValueKind::Unary { operand, .. } => self.emit_place_use_marker_at(operand, indent),
            ValueKind::Binary { left, right, .. } => {
                self.emit_place_use_marker_at(left, indent);
                self.emit_place_use_marker_at(right, indent);
            }
            // A length the type gives does not name its operand.
            ValueKind::Len { form: LenForm::Extent(_) | LenForm::Zero, .. } => {}
            ValueKind::Len { value, .. } | ValueKind::IsNaN(value) => self.emit_place_use_marker_at(value, indent),
            ValueKind::RawView { pointer, length, .. } => {
                self.emit_place_use_marker_at(pointer, indent);
                self.emit_place_use_marker_at(length, indent);
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.emit_place_use_marker_at(source, indent);
                self.emit_place_use_marker_at(lo, indent);
                self.emit_place_use_marker_at(hi, indent);
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.emit_place_use_marker_at(condition, indent);
                self.emit_place_use_marker_at(then_value, indent);
                self.emit_place_use_marker_at(else_value, indent);
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.emit_place_use_marker_at(element, indent);
                }
                if let Some(fill) = fill {
                    self.emit_place_use_marker_at(fill, indent);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.emit_place_use_marker_at(field, indent);
                }
            }
            ValueKind::Cast { value, .. } => self.emit_place_use_marker_at(value, indent),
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
