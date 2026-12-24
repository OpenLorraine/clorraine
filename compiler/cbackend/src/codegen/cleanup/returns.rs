//! Return terminators, the cleanup ladder's entry and the closing return.

use std::collections::BTreeSet;

use clc_ir::{graph, plan};
use clc_ir::graph::ValueKind;
use clc_ir::types::{Ty, TyKind};

use super::super::control::FlowContext;
use super::super::ctree::expr::CExpr;
use super::super::ctree::ident::CIdent;
use super::super::ctree::stmt::CStmt;
use super::super::function::ArrayTarget;
use super::super::types::{zero_struct_helper, zero_view_helper};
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
        span: clc_ir::span::Span,
        value: Option<&graph::Value>,
        releases: &[graph::Release],
        jump: Option<usize>,
        deferred: &[usize],
        ctx: FlowContext,
    ) {
        self.emit_statement_line(span);
        if let Some(value) = value {
            if self.return_ty.is_fixed_array() {
                if let Some(result) = self.result_var.clone() {
                    self.emit_superseded_result_release(&CExpr::name(result));
                }
                self.emit_fixed_array_return(value);
            } else if self.emit_value_return(value, releases, deferred, ctx) {
                return;
            }
        }
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        match jump {
            Some(label) => {
                if !self.sink.is_discarding() {
                    self.used_rung_labels.insert(label);
                }
                self.statement(CStmt::goto(4, CIdent::cleanup_label(label)));
            }
            None => self.emit_result_return(),
        }
    }

    /// Emits the value of a return whose type is no fixed array.
    ///
    /// With a result variable the value is stored into it and the caller
    /// continues with the releases and the ladder jump, so `false` is returned.
    /// Without one the function returns directly; `true` means the whole return
    /// was emitted.
    fn emit_value_return(
        &mut self,
        value: &graph::Value,
        releases: &[graph::Release],
        deferred: &[usize],
        ctx: FlowContext,
    ) -> bool {
        let ret_ty = self.return_ty.clone();
        // A literal whose fields need stores, and an owned conditional, move
        // the chosen value into the result per path.
        match &value.kind {
            ValueKind::StructLit { name, fields } if self.struct_literal_needs_stores(name, fields) => {
                return self.emit_stored_return(&ret_ty, releases, deferred, ctx, |emitter, target| {
                    emitter.emit_struct_literal_fields(target, &ret_ty, fields);
                });
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                // The plan saves the result's old value around an owned
                // conditional.
                let return_ops = self.return_site.as_ref().and_then(|site| self.planned(site));
                let planned_saved = return_ops.map(|ops| ops.iter().any(|op| matches!(op, plan::Operation::SaveOld { .. })));
                if self.planned_only(planned_saved) {
                    return self.emit_stored_return(&ret_ty, releases, deferred, ctx, |emitter, target| {
                        emitter.emit_planned_conditional_assign(target, &ret_ty, condition, then_value, else_value);
                    });
                }
                if self.conditional_struct_needs_stores(&ret_ty, then_value, else_value) {
                    return self.emit_stored_return(&ret_ty, releases, deferred, ctx, |emitter, target| {
                        emitter.emit_struct_conditional_assign(target, &ret_ty, condition, then_value, else_value);
                    });
                }
            }
            _ => {}
        }
        // A returned `String` widens to the `str` view the return type
        // declares, exactly as a store into a `str` place does.
        let stored = self.store_value(value, &ret_ty);
        if let Some(result) = self.result_var.clone().map(CExpr::name) {
            self.emit_superseded_result_release(&result);
            self.assign(4, result, stored);
            self.emit_returned_source_move(value);
            return false;
        }
        if releases.is_empty() && !self.return_source_needs_emptying(value) {
            self.emit_deferred_return_cleanup(deferred, ctx);
            self.statement(CStmt::ret(4, Some(stored)));
            return true;
        }
        // Without a cleanup ladder the value would return directly, and a
        // release cannot run after a `return`. The value is stored in a
        // block-local first, so the releases run after it has been read. A
        // storage-rooted source is emptied before the releases, exactly as the
        // result variable's is: otherwise a release of the temporary would free
        // the element the returned value still aliases. A return that copies
        // caller storage takes the same form even without releases, so the
        // caller's slot is emptied before control leaves.
        let local = self.unique_local("__cl_return");
        self.block(4, |emitter| {
            emitter.declare(8, &ret_ty, &local, stored);
            emitter.emit_returned_source_move(value);
            emitter.emit_return_tail(&local, releases, deferred, ctx);
        });
        true
    }

    /// Emits a value return whose value `store` writes into its target.
    ///
    /// The target is the result variable, or a block-local that is returned
    /// after the statement releases have run; the result is that of
    /// [`Self::emit_value_return`].
    fn emit_stored_return(
        &mut self,
        ret_ty: &Ty,
        releases: &[graph::Release],
        deferred: &[usize],
        ctx: FlowContext,
        store: impl FnOnce(&mut Self, &CExpr),
    ) -> bool {
        if let Some(result) = self.result_var.clone().map(CExpr::name) {
            self.emit_superseded_result_release(&result);
            store(self, &result);
            return false;
        }
        let local = self.unique_local("__cl_return");
        self.block(4, |emitter| {
            emitter.declare(8, ret_ty, &local, emitter.empty_value(ret_ty));
            store(emitter, &CExpr::named(&local));
            emitter.emit_return_tail(&local, releases, deferred, ctx);
        });
        true
    }

    /// Emits the releases and the cleanup of a return whose value `local`
    /// holds, and the return itself.
    fn emit_return_tail(&mut self, local: &CIdent, releases: &[graph::Release], deferred: &[usize], ctx: FlowContext) {
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        self.statement(CStmt::ret(8, Some(CExpr::named(local))));
    }

    /// Empties the source of a returned value where the plan does.
    ///
    /// Returning an owned value transfers it to the caller, so the source is
    /// emptied before any cleanup runs; otherwise the callee would release what
    /// it just handed back. A projected place (a field or an element) is
    /// emptied through the same arm walk, and a duplicable instance's source
    /// owns nothing to empty.
    fn emit_returned_source_move(&mut self, value: &graph::Value) {
        let source_ty = self.substitute(&value.ty);
        let planned = self.part_plan(value).map(super::super::plan::clears);
        if self.planned_only(planned) {
            self.emit_arm_source_moves(value, &source_ty);
        }
    }

    /// Emits the `return` that ends a path whose result is already stored.
    fn emit_result_return(&mut self) {
        let value = if self.return_ty.is_void() || self.return_ty.is_fixed_array() {
            // A fixed-array return lowers to a `void` function whose result
            // already sits in the caller's out-parameter.
            None
        } else if let Some(result) = self.result_var.clone() {
            Some(CExpr::name(result))
        } else {
            // A value-less return in a non-void function is unreachable: it is
            // the tail after a diverging `panic`, or a body with no return on
            // some path. Returning the type's empty state keeps the emitted C
            // valid without changing any reachable behavior.
            Some(self.empty_return_value())
        };
        self.statement(CStmt::ret(4, value));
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
    fn return_source_needs_emptying(&self, value: &graph::Value) -> bool {
        let emptied = self.part_plan(value).map(|ops| {
            ops.iter().any(|op| match op {
                plan::Operation::Clear { target: plan::Target::Pointee(_) } => self.move_moves_pointee(value),
                plan::Operation::Clear { target: plan::Target::Place(cleared) } => matches!(
                    &value.kind,
                    graph::ValueKind::Place(place) if place == cleared
                        && matches!(&place.base, graph::PlaceBase::Param(name) if self.pointer_params.contains(name))
                ),
                _ => false,
            })
        });
        self.planned_only(emptied)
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
    fn emit_superseded_result_release(&mut self, result: &CExpr) {
        let continuation = self
            .return_site
            .as_ref()
            .and_then(|site| self.body_plan.map(|plan| plan.result_continuation(site).copied()));
        let release = continuation.map(|continuation| match continuation.map(|found| found.gate) {
            None => false,
            Some(plan::SupersedeGate::Always) => true,
            Some(plan::SupersedeGate::AfterDeferredStore) => self.deferred_result_store,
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
    /// null-safe and empties its place, so an unevaluated conditional path
    /// releases nothing and a second drop would be a no-op.
    fn emit_temp_releases(&mut self, releases: &[graph::Release]) {
        let ops = self.return_site.as_ref().and_then(|site| self.planned(site));
        for release in releases {
            let place = release.place();
            if let Some(recipe) = ops.and_then(|ops| super::super::plan::released_recipe(ops, |target| super::super::plan::releases_place(target, &place))) {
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
    fn emit_fixed_array_return(&mut self, value: &graph::Value) {
        let ty = self.return_ty.clone();
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition = self.value(condition);
                self.branch(
                    4,
                    condition,
                    |emitter| emitter.emit_fixed_array_return(then_value),
                    |emitter| emitter.emit_fixed_array_return(else_value),
                );
            }
            ValueKind::ArrayLit { elements, fill } => {
                let destination = ArrayTarget::parameter(returned_array(), self.array_param_bytes(&returned_array(), &ty));
                self.emit_array_assign_to(&destination, &ty, elements, fill, true);
            }
            ValueKind::Place(_)
            | ValueKind::Member { .. }
            | ValueKind::Index { .. }
            | ValueKind::Temp(_) => {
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
                let destination = ArrayTarget::parameter(returned_array(), self.array_param_bytes(&returned_array(), &ty));
                let ops = self.arm_plan(value).map(|arm| arm.operations.as_slice()).or_else(|| self.part_plan(value));
                let outer = std::mem::replace(&mut self.store_ops, ops);
                self.emit_fixed_array_assign_to(&destination, &ty, value, false, false);
                self.store_ops = outer;
            }
            ValueKind::Call { .. } => {
                // A returned fixed-array call writes straight into the same
                // destination the enclosing function returns through. The
                // callable field's receiver is checked exactly as an argument
                // is, so a runtime receiver index traps before the call.
                if let Some(call) = self.call_into(value, &returned_array()) {
                    self.statement(CStmt::expression(4, call));
                }
            }
            _ if self.type_parameter_zero(value).is_some() => {
                let destination = ArrayTarget::parameter(returned_array(), self.array_param_bytes(&returned_array(), &ty));
                self.zero_array(4, &destination);
            }
            _ => {
                // A form other than a literal or a place has no C array value
                // to copy. Keep the generic store, so an unsupported form fails
                // the C compiler loudly rather than silently leaving the
                // caller's destination untouched.
                let stored = self.value(value);
                self.assign(4, returned_array(), stored);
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
        let emitted: Vec<usize> = if self.sink.is_discarding() {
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
        for scope in &emitted {
            self.emit_line_for_scope(*scope);
            self.statement(CStmt::label(CIdent::cleanup_label(self.labels[scope])));
            let actions = self.scope_actions.get(scope).cloned().unwrap_or_default();
            // A ladder rung sits at the function level, outside any loop or
            // switch, so its copies have no ambient edge context. A scope whose
            // deferred bodies carry an out-edge never takes a rung (the rung
            // filter keeps it inline).
            self.emit_actions(&actions, *scope, FlowContext::default());
            match parent_rung(*scope).filter(|parent| emitted.contains(parent)) {
                Some(next) => self.statement(CStmt::goto(4, CIdent::cleanup_label(self.labels[&next]))),
                None => self.emit_result_return(),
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
        if !self.return_ty.is_void() && !self.return_ty.is_fixed_array() {
            self.emit_result_return();
        }
    }

    /// The C empty-state value of the declared return type.
    ///
    /// A handle, raw pointer, `cstring`, or func value is the null literal; a
    /// view, a slice or a struct is what its zero helper returns, because the
    /// C99-subset contract forbids a compound literal; every scalar is `0`.
    fn empty_return_value(&self) -> CExpr {
        let ret = &self.return_ty;
        let helper = match &ret.kind {
            TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString | TyKind::Func(_) => return self.null_constant(),
            TyKind::Struct(..) => Some(zero_struct_helper(ret)),
            _ => zero_view_helper(ret),
        };
        match helper {
            Some(helper) => CExpr::call(CExpr::name(helper), Vec::new()),
            None => CExpr::integer(0),
        }
    }
}

/// The hidden parameter a function with a fixed-array result writes through.
fn returned_array() -> CExpr {
    CExpr::name(CIdent::runtime("__cl_ret"))
}
