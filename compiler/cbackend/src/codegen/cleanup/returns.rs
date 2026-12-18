//! Return terminators, the cleanup ladder's entry and the closing return.

use std::collections::BTreeSet;

use clc_front::backend::ir::{self, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

use super::super::control::FlowContext;
use super::super::function::value_moves_pointee;
use super::super::Emitter;

impl<'a> Emitter<'a> {
    // -- terminators ----------------------------------------------------------

    /// Emits a `return`, using `jump` as the ladder entry for a cleanup exit.
    ///
    /// A function with a cleanup ladder stores the value in the result variable
    /// and jumps to the innermost scope label it leaves, so the ladder can drop
    /// the scopes on the way out. A function without one returns directly.
    /// Statement temporaries the returned expression read are released after
    /// the value has been evaluated and before control leaves. The scopes in
    /// `deferred` are the inline cleanup of a value return's edge: they run
    /// after the value store, because the value may read the storage they
    /// release.
    pub(in crate::codegen) fn emit_return(
        &mut self,
        span: clc_front::backend::span::Span,
        value: Option<&ir::Value>,
        releases: &[ir::Release],
        jump: Option<usize>,
        deferred: &[usize],
        ctx: FlowContext,
    ) {
        self.emit_line_directive(span);
        if let Some(value) = value {
            if self.return_ty.is_fixed_array() {
                if let Some(result) = self.result_var.clone() {
                    self.emit_superseded_result_release(&result);
                }
                self.emit_fixed_array_return(value);
            } else {
                // A literal whose fields need stores, and an owned conditional,
                // move the chosen value into the result per path. A result
                // variable keeps the ordinary tail: the releases and the ladder
                // jump below run with the value already stored.
                let ret_ty = self.return_ty.clone();
                let mut value_stored = false;
                if let ValueKind::StructLit { name, fields } = &value.kind {
                    if self.struct_literal_needs_stores(name, fields) {
                        if self.emit_struct_literal_return(&ret_ty, fields, releases, deferred, ctx)
                        {
                            return;
                        }
                        value_stored = true;
                    }
                }
                // The plan saves the result's old value around an owned
                // conditional.
                let return_ops = self.return_site.as_ref().and_then(|site| self.planned(site));
                let planned_saved = return_ops.map(|ops| ops.iter().any(|op| matches!(op, ir::Operation::SaveOld { .. })));
                if !value_stored && matches!(value.kind, ValueKind::Conditional { .. }) && self.planned_only(planned_saved) {
                    if let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = &value.kind
                    {
                        if self.emit_conditional_move_return(
                            &ret_ty,
                            condition,
                            then_value,
                            else_value,
                            releases,
                            deferred,
                            ctx,
                        ) {
                            return;
                        }
                        value_stored = true;
                    }
                }
                if !value_stored {
                    if let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = &value.kind
                    {
                        if self.conditional_struct_needs_stores(&ret_ty, then_value, else_value) {
                            if self.emit_struct_conditional_return(
                                &ret_ty,
                                condition,
                                then_value,
                                else_value,
                                releases,
                                deferred,
                                ctx,
                            ) {
                                return;
                            }
                            value_stored = true;
                        }
                    }
                }
                if !value_stored {
                    self.emit_guards(value);
                    // A returned `String` widens to the `str` view the return
                    // type declares, exactly as a store into a `str` place does.
                    let lowered = self.store_text(value, &ret_ty);
                    match self.result_var.clone() {
                        Some(result) => {
                            self.emit_superseded_result_release(&result);
                            self.push(&format!("    {result} = {lowered};"));
                            // Returning an owned value transfers it to the
                            // caller, so the source is emptied before the
                            // cleanup ladder runs; otherwise the callee would
                            // release what it just handed back. A projected
                            // place (a field or an element) is emptied through
                            // the same arm walk, and a duplicable instance's
                            // source owns nothing to empty.
                            let source_ty = self.substitute(&value.ty);
                            let planned = self.part_plan(value).map(super::super::plan::clears);
                            if self.planned_only(planned) {
                                self.emit_arm_source_moves(value, &source_ty);
                            }
                        }
                        None if !releases.is_empty()
                            || self.return_source_needs_emptying(value) =>
                        {
                            // Without a cleanup ladder the value would return
                            // directly, and a release cannot run after a
                            // `return`. The value is stored in a block-local
                            // first, so the releases run after it has been read.
                            // A storage-rooted source is emptied before the
                            // releases, exactly as the result-var branch does:
                            // otherwise a release of the temporary would free
                            // the element the returned value still aliases. A
                            // return that copies caller storage takes the same
                            // form even without releases, so the caller's slot
                            // is emptied before control leaves.
                            let local = self.unique_local("__cl_return");
                            let decl = super::super::types::declarator(&ret_ty, &local, self.types);
                            self.push("    {");
                            self.push(&format!("        {decl} = {lowered};"));
                            let source_ty = self.substitute(&value.ty);
                            let planned = self.part_plan(value).map(super::super::plan::clears);
                            if self.planned_only(planned) {
                                self.emit_arm_source_moves(value, &source_ty);
                            }
                            self.emit_temp_releases(releases);
                            self.emit_deferred_return_cleanup(deferred, ctx);
                            self.push(&format!("        return {local};"));
                            self.push("    }");
                            return;
                        }
                        None => {
                            self.emit_deferred_return_cleanup(deferred, ctx);
                            self.push(&format!("    return {lowered};"));
                            return;
                        }
                    }
                }
            }
        }
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        if let Some(label) = jump {
            if !self.suppress_output {
                self.used_rung_labels.insert(label);
            }
            self.push(&format!("    goto __cl_c{label};"));
        } else if self.return_ty.is_fixed_array() {
            // A fixed-array return lowers to a `void` function whose result
            // already sits in the caller's out-parameter.
            self.push("    return;");
        } else if let Some(result) = self.result_var.clone() {
            self.push(&format!("    return {result};"));
        } else if self.return_ty.is_void() {
            self.push("    return;");
        } else {
            // A value-less return in a non-void function is unreachable: it is
            // the tail after a diverging `panic`, or a body with no return on
            // some path. Returning the type's empty state keeps the emitted C
            // valid without changing any reachable behavior.
            let value = self.empty_return_value();
            self.push(&format!("    return {value};"));
        }
    }

    /// True when a direct return must empty storage the caller owns.
    ///
    /// A returned value that copied caller storage — the pointee of a `borrow`
    /// pointer parameter, or the pointee of a raw-deref read — leaves the
    /// caller's slot and the result aliasing one allocation, so the direct
    /// branch stores the value in a block local and empties the source before
    /// control leaves, where the plan empties it. A by-value parameter, a
    /// local, a view, and a fresh temporary have no caller storage to empty
    /// and keep the direct emission.
    fn return_source_needs_emptying(&self, value: &ir::Value) -> bool {
        let emptied = self.part_plan(value).map(|ops| {
            ops.iter().any(|op| match op {
                ir::Operation::Clear { target: ir::Target::Pointee(_) } => value_moves_pointee(value),
                ir::Operation::Clear { target: ir::Target::Place(cleared) } => matches!(
                    &value.kind,
                    ir::ValueKind::Place(place) if place == cleared
                        && matches!(&place.base, ir::PlaceBase::Param(name) if self.pointer_params.contains(name))
                ),
                _ => false,
            })
        });
        self.planned_only(emptied)
    }

    /// Emits an owned conditional return through the branch store.
    ///
    /// With a cleanup ladder the result variable receives the chosen arm and
    /// the caller continues with the releases and the ladder jump, so `false`
    /// is returned. Without one the value is stored in a block-local, the
    /// statement releases run after it has been read, and the block returns the
    /// local; `true` means the whole return was emitted.
    fn emit_conditional_move_return(
        &mut self,
        ret_ty: &Ty,
        condition: &ir::Value,
        then_value: &ir::Value,
        else_value: &ir::Value,
        releases: &[ir::Release],
        deferred: &[usize],
        ctx: FlowContext,
    ) -> bool {
        if let Some(result) = self.result_var.clone() {
            self.emit_superseded_result_release(&result);
            self.emit_conditional_move_assign(
                &result,
                ret_ty,
                condition,
                then_value,
                else_value,
            );
            return false;
        }
        let local = self.unique_local("__cl_return");
        let decl = super::super::types::declarator(ret_ty, &local, self.types);
        self.push("    {");
        self.push(&format!(
            "        {decl} = {};",
            self.empty_state(ret_ty)
        ));
        self.emit_conditional_move_assign(&local, ret_ty, condition, then_value, else_value);
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        self.push(&format!("        return {local};"));
        self.push("    }");
        true
    }

    /// Emits a struct literal that needs per-field stores as a return value.
    ///
    /// With a result variable the fields are stored into it and the caller
    /// continues with the releases and the ladder jump, so `false` is
    /// returned. Without one the literal is built in a block-local, the
    /// statement releases run after it has been read, and the block returns the
    /// local; `true` means the whole return was emitted.
    fn emit_struct_literal_return(
        &mut self,
        ret_ty: &Ty,
        fields: &[(String, ir::Value)],
        releases: &[ir::Release],
        deferred: &[usize],
        ctx: FlowContext,
    ) -> bool {
        if let Some(result) = self.result_var.clone() {
            self.emit_superseded_result_release(&result);
            self.emit_struct_literal_fields(&result, ret_ty, fields);
            return false;
        }
        let local = self.unique_local("__cl_return");
        let decl = super::super::types::declarator(ret_ty, &local, self.types);
        self.push("    {");
        self.push(&format!(
            "        {decl} = {};",
            self.empty_state(ret_ty)
        ));
        self.emit_struct_literal_fields(&local, ret_ty, fields);
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        self.push(&format!("        return {local};"));
        self.push("    }");
        true
    }

    /// Emits a struct conditional that needs per-arm stores as a return value.
    ///
    /// With a result variable the branches store into it and the caller
    /// continues with the releases and the ladder jump, so `false` is
    /// returned. Without one the conditional is built in a block-local, the
    /// statement releases run after it has been read, and the block returns the
    /// local; `true` means the whole return was emitted.
    fn emit_struct_conditional_return(
        &mut self,
        ret_ty: &Ty,
        condition: &ir::Value,
        then_value: &ir::Value,
        else_value: &ir::Value,
        releases: &[ir::Release],
        deferred: &[usize],
        ctx: FlowContext,
    ) -> bool {
        if let Some(result) = self.result_var.clone() {
            self.emit_superseded_result_release(&result);
            self.emit_struct_conditional_assign(&result, ret_ty, condition, then_value, else_value);
            return false;
        }
        let local = self.unique_local("__cl_return");
        let decl = super::super::types::declarator(ret_ty, &local, self.types);
        self.push("    {");
        self.push(&format!(
            "        {decl} = {};",
            self.empty_state(ret_ty)
        ));
        self.emit_struct_conditional_assign(&local, ret_ty, condition, then_value, else_value);
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        self.push(&format!("        return {local};"));
        self.push("    }");
        true
    }

    /// Releases the pending result value a return is about to replace.
    ///
    /// A deferred return stores into the live result variable and continues the
    /// running cleanup; a deferred `break` or `continue` among the older
    /// actions can then preempt the pending return, so control reaches an
    /// ordinary store that supersedes it. The plan says when the return's
    /// store releases the pending owner first, exactly as an assignment to a
    /// live owner does: always (inside a deferred body, or where an out-edge
    /// defer can preempt a return anywhere), or once a return inside a
    /// deferred body has been written. The release is null-safe; a return the
    /// plan gives no continuation keeps its unchanged shape.
    fn emit_superseded_result_release(&mut self, result: &str) {
        let continuation = self
            .return_site
            .as_ref()
            .and_then(|site| self.body_plan.map(|plan| plan.result_continuation(site).copied()));
        let release = continuation.map(|continuation| match continuation.map(|found| found.gate) {
            None => false,
            Some(ir::SupersedeGate::Always) => true,
            Some(ir::SupersedeGate::AfterDeferredStore) => self.deferred_result_store,
        });
        // A return written inside a deferred body has stored a result a later
        // return may supersede.
        if continuation.flatten().is_some() && !self.active_defers.is_empty() {
            self.deferred_result_store = true;
        }
        if let (true, Some(Some(continuation))) = (self.planned_only(release), continuation) {
            let ret_ty = self.return_ty.clone();
            self.emit_typed_release(result, continuation.recipe, &ret_ty);
        }
    }

    /// Emits the inline cleanup a value return deferred past its value store.
    ///
    /// The scopes are emitted in the order the walk met them (innermost
    /// first), after the value has been stored and its statement temporaries
    /// released. A scope with no remaining cleanup emits nothing — skipping it
    /// keeps the emitted bytes free of a lone line directive. The cleanup can
    /// preempt the return it belongs to; the function-wide out-edge gate
    /// already armed the supersede release, so a later store frees the
    /// abandoned owner.
    fn emit_deferred_return_cleanup(&mut self, deferred: &[usize], ctx: FlowContext) {
        for scope in deferred {
            let remaining = match self.active_frame_position(*scope) {
                Some(position) => position,
                None => self.scope_actions.get(scope).map_or(0, Vec::len),
            };
            if remaining == 0 {
                continue;
            }
            self.cleanup_at = self.deferred_at.get(scope).copied();
            self.emit_scope_inline(*scope, ctx);
            self.cleanup_at = None;
        }
    }

    /// Drops every statement temporary and generated owner a return carries
    /// and its plan releases, in list order.
    ///
    /// The checker records the releases newest first, and each drop is
    /// null-safe and empties its place, so an unevaluated guarded path
    /// releases nothing and a second drop would be a no-op.
    fn emit_temp_releases(&mut self, releases: &[ir::Release]) {
        let ops = self.return_site.as_ref().and_then(|site| self.planned(site));
        for release in releases {
            let place = release.place();
            if let Some(recipe) = ops.and_then(|ops| super::super::plan::released_recipe(ops, |target| super::super::function::releases_place(target, &place))) {
                self.emit_place_release(&place, recipe);
            }
        }
    }

    /// Copies a by-value fixed-array return into the hidden out-parameter.
    ///
    /// C cannot assign or return an array, so the value is copied into the
    /// caller's destination. An array literal writes its elements through
    /// [`Emitter::emit_array_assign_to`]; a returned place travels through the
    /// statement store core, which copies every extent by bytes and empties the
    /// source once when it owns elements, so the scope cleanup does not release
    /// the value the caller now owns. A conditional evaluates only its chosen
    /// arm into the destination.
    fn emit_fixed_array_return(&mut self, value: &ir::Value) {
        self.emit_fixed_array_return_arm(value);
    }

    /// Emits one arm or value of a fixed-array return.
    fn emit_fixed_array_return_arm(&mut self, value: &ir::Value) {
        let ty = self.return_ty.clone();
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.emit_guards(condition);
                let condition_c = self.value(condition);
                self.push(&format!("    if ({condition_c}) {{"));
                let saved = self.eager_guards;
                self.eager_guards = false;
                self.emit_fixed_array_return_arm(then_value);
                self.push("    } else {");
                self.emit_fixed_array_return_arm(else_value);
                self.eager_guards = saved;
                self.push("    }");
            }
            ValueKind::ArrayLit { elements, fill } => {
                let destination = super::super::function::ArrayTarget::parameter(
                    "__cl_ret",
                    self.array_param_bytes("__cl_ret", &ty),
                );
                self.emit_array_assign_to(&destination, &ty, elements, fill, true);
            }
            ValueKind::Place(_)
            | ValueKind::Member { .. }
            | ValueKind::Index { .. }
            | ValueKind::Temp(_)
            | ValueKind::Materialize { .. } => {
                // The statement store core already copies every extent by
                // bytes, releases the (empty) destination first when the type
                // owns elements, and empties the source once. A projected row
                // (`m()[i]`) takes the same path: the source address is the
                // projected element and the arm walk empties exactly that row.
                // A resolved conditional arm is a temporary (or a deferred
                // carrier), and C cannot assign an array, so the same copy core
                // fills the hidden out-parameter from its bytes. The caller's
                // destination is the hidden out-parameter, never the source, so
                // `reads_target` is fixed false.
                let destination = super::super::function::ArrayTarget::parameter(
                    "__cl_ret",
                    self.array_param_bytes("__cl_ret", &ty),
                );
                let ops = self.arm_plan(value).map(|arm| arm.operations.as_slice()).or_else(|| self.part_plan(value));
                let outer = std::mem::replace(&mut self.store_ops, ops);
                self.emit_fixed_array_assign_to(&destination, &ty, value, false, false);
                self.store_ops = outer;
            }
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                // A returned fixed-array call writes straight into the same
                // destination the enclosing function returns through. The
                // callable field's receiver is guarded exactly as an argument
                // is, so a runtime receiver index traps before the call.
                if let Some(receiver) = receiver.as_deref() {
                    self.emit_guards(receiver);
                }
                for arg in args {
                    self.emit_guards(arg);
                }
                let call = self.call_with_destination_form(self.call_form(value), 
                    callee,
                    &self.value_call_type_args(value, type_args),
                    args,
                    receiver.as_deref(),
                    "__cl_ret",
                );
                self.push(&format!("    {call};"));
            }
            ValueKind::ClosureCall { callable, args } => {
                // A returned fixed-array closure call writes straight into the
                // caller's out-parameter, after the environment and the
                // lambda's own arguments.
                self.emit_guards(callable);
                for arg in args {
                    self.emit_guards(arg);
                }
                let call = self.closure_call_with_destination(value, callable, args, Some("__cl_ret"));
                self.push(&format!("    {call};"));
            }
            _ => {
                // A form other than a literal or a place has no C array value
                // to copy. Keep the generic store, so an unsupported form fails
                // the C compiler loudly rather than silently leaving the
                // caller's destination untouched.
                self.emit_guards(value);
                let lowered = self.value(value);
                self.push(&format!("    __cl_ret = {lowered};"));
            }
        }
    }

    /// Writes the function-end cleanup ladder.
    ///
    /// Only rungs an early edge (or the chain from one) reaches are emitted:
    /// an edge that ran its scopes inline leaves its outer rungs unreachable,
    /// and a defined-but-unused label fails the strict build. The planning
    /// pass, which writes nothing, still walks every rung so the local names a
    /// rung's cleanup allocates keep the same numbering they have in the
    /// emitted output. The chain runs through the emitted rungs in order and
    /// ends at the function tail.
    pub(in crate::codegen) fn emit_ladder(&mut self) {
        let rungs = self.rungs.clone();
        let Some(function) = self.function else {
            return;
        };
        // Each rung continues at the rung of its nearest enclosing scope that
        // has one, never at a sibling's rung that merely sorts next. A rung is
        // written when an edge enters it or an inner written rung continues
        // at it.
        let parent_rung = |scope: usize| -> Option<usize> {
            let mut current = function.scopes[scope].parent;
            while let Some(candidate) = current {
                if rungs.contains(&candidate) {
                    return Some(candidate);
                }
                current = function.scopes[candidate].parent;
            }
            None
        };
        let emitted: Vec<usize> = if self.suppress_output {
            rungs.clone()
        } else {
            let mut live: BTreeSet<usize> = rungs
                .iter()
                .copied()
                .filter(|scope| self.used_rung_labels.contains(&self.labels[scope]))
                .collect();
            if live.is_empty() {
                return;
            }
            let mut work: Vec<usize> = live.iter().copied().collect();
            while let Some(scope) = work.pop() {
                if let Some(parent) = parent_rung(scope) {
                    if live.insert(parent) {
                        work.push(parent);
                    }
                }
            }
            rungs.iter().copied().filter(|scope| live.contains(scope)).collect()
        };
        for (index, scope) in emitted.iter().enumerate() {
            let label = self.labels[scope];
            self.emit_line_for_scope(*scope);
            self.push(&format!("__cl_c{label}:"));
            let actions = self.scope_actions.get(scope).cloned().unwrap_or_default();
            // A ladder rung sits at the function level, outside any loop or
            // switch, so its copies have no ambient edge context. A scope whose
            // deferred bodies carry an out-edge never takes a rung (the rung
            // filter keeps it inline).
            self.emit_actions(&actions, *scope, FlowContext::default());
            let _ = index;
            if let Some(next) = parent_rung(*scope).filter(|parent| emitted.contains(parent)) {
                let next = self.labels[&next];
                self.push(&format!("    goto __cl_c{next};"));
            } else if self.return_ty.is_fixed_array() {
                // The result already sits in the caller's out-parameter and
                // the function is `void`, so the ladder ends with a bare return.
                self.push("    return;");
            } else if let Some(result) = self.result_var.clone() {
                self.push(&format!("    return {result};"));
            } else {
                self.push("    return;");
            }
        }
    }

    /// Writes a final return so a non-void function never falls off its end.
    ///
    /// Every reachable path already returns; this line only satisfies the C
    /// compiler's return-type analysis when the last emitted block ends with a
    /// `goto` into the ladder.
    pub(in crate::codegen) fn emit_closing_return(&mut self) {
        // A fixed-array return lowers to a `void` function, so it may fall off
        // the end like any other `void` function.
        if self.return_ty.is_void() || self.return_ty.is_fixed_array() {
            return;
        }
        if let Some(result) = self.result_var.clone() {
            self.push(&format!("    return {result};"));
            return;
        }
        let value = self.empty_return_value();
        self.push(&format!("    return {value};"));
    }

    /// The C empty-state value of the declared return type.
    ///
    /// A handle, raw pointer, `cstring`, or func value is the null literal; a
    /// view or struct is its all-zero brace form; a slice is its zero struct;
    /// every scalar is `0`.
    fn empty_return_value(&self) -> String {
        let ret = self.return_ty.clone();
        match &ret.kind {
            TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString | TyKind::Func(_) => {
                self.null_literal().to_owned()
            }
            // A view returns its zero value through the helper emitted with the
            // view typedefs; the C99-subset contract forbids a compound literal.
            TyKind::Str | TyKind::StaticStr => format!(
                "{}()",
                super::super::types::zero_view_helper(&ret).unwrap_or_else(|| "0".to_owned())
            ),
            TyKind::Array { extents, .. } if extents.iter().any(Option::is_none) => format!(
                "{}()",
                super::super::types::zero_view_helper(&ret).unwrap_or_else(|| "0".to_owned())
            ),
            // An owned struct returns its zero value through the helper
            // emitted with its definition; the C99-subset contract forbids a
            // compound literal.
            TyKind::Struct(..) => format!(
                "cl_zero_{}()",
                super::super::types::c_type(&ret, self.types)
            ),
            _ => "0".to_owned(),
        }
    }
}
