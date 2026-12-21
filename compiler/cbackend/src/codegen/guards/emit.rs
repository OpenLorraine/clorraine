//! Runtime-guard emission for lowered values.
//!
//! A guard is a division check, a bounds check, or a float-to-integer range
//! check. Most guards are emitted as statements before the guarded statement,
//! but the right operand of `&&`/`||` and the arms of `?:` are evaluated only
//! sometimes, so their guards embed inside the expression instead. This module
//! owns both spellings and the conditions they share.

use clc_front::backend::ast::BinaryOp;
use clc_front::backend::ir::{OperandSite, Operation, Target, Value, ValueKind, TemplatePart};
use clc_front::backend::types::Ty;

use super::super::function::ArrayTarget;
use super::super::Emitter;

impl<'a> Emitter<'a> {


    /// Emits every runtime guard a value's evaluation needs.
    ///
    /// The right operand of `&&`/`||` and the arms of `?:` are evaluated only
    /// sometimes, so their guards are embedded by [`Self::value`] instead of
    /// hoisted here; hoisting would check an operand the program never
    /// evaluates and trap a correct program.
    pub(in crate::codegen) fn emit_guards(&mut self, value: &Value) {
        match &value.kind {
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                left,
                right,
            } => {
                self.emit_guards(left);
                self.emit_conditional_drop_hoists(right);
            }
            ValueKind::Binary { op, left, right } => {
                self.emit_guards(left);
                self.emit_guards(right);
                if matches!(op, BinaryOp::Div | BinaryOp::Rem) && !self.eager_guards {
                    if self.body_plan.is_some() {
                        self.emit_planned_value_guard(value);
                    } else {
                        self.emit_division_guard(left, right);
                    }
                }
            }
            ValueKind::Index { base, index } => {
                self.emit_guards(base);
                self.emit_guards(index);
                if !self.eager_guards {
                    if self.body_plan.is_some() {
                    self.emit_planned_value_guard(value);
                } else {
                    self.emit_bounds_guard(base, index);
                }
                }
            }
            ValueKind::Cast { value: inner, .. } => {
                self.emit_guards(inner);
                let target = self.substitute(&value.ty);
                let source = self.substitute(&inner.ty);
                if target.is_integer()
                    && source.is_numeric()
                    && !source.is_integer()
                    && !self.eager_guards
                {
                    if self.body_plan.is_some() {
                        self.emit_planned_value_guard(value);
                    } else {
                        self.emit_float_guard(inner, &target);
                    }
                }
            }
            ValueKind::Call {
                args, receiver, ..
            } => {
                if let Some(receiver) = receiver {
                    self.emit_guards(receiver);
                }
                for arg in args {
                    self.emit_guards(arg);
                }
            }
            ValueKind::Text { value: inner, .. } => self.emit_guards(inner),
            ValueKind::Unary { operand, .. } => self.emit_guards(operand),
            // Only the condition always runs; the arms' guards are embedded.
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.emit_guards(condition);
                self.emit_conditional_drop_hoists(then_value);
                self.emit_conditional_drop_hoists(else_value);
            }
            ValueKind::Member { base, .. } => self.emit_guards(base),
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.emit_guards(field);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.emit_guards(element);
                }
                if let Some(fill) = fill {
                    self.emit_guards(fill);
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                for piece in pieces {
                    if let TemplatePart::Placeholder { value: inner, .. } = piece {
                        self.emit_guards(inner);
                    }
                }
            }
            ValueKind::Len { value: inner, .. } => self.emit_guards(inner),
            ValueKind::RawView { pointer, length, .. } => {
                self.emit_guards(pointer);
                self.emit_guards(length);
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.emit_guards(source);
                self.emit_guards(lo);
                self.emit_guards(hi);
                if !self.eager_guards {
                    if self.body_plan.is_some() {
                        self.emit_planned_value_guard(value);
                    } else {
                        let args = [
                            source.as_ref().clone(),
                            lo.as_ref().clone(),
                            hi.as_ref().clone(),
                        ];
                        self.emit_slice_guard_condition(&args);
                    }
                }
            }
            ValueKind::Intrinsic { name, args, .. } => {
                for arg in args {
                    self.emit_guards(arg);
                }
                if name == "slice" && !self.eager_guards {
                    if self.body_plan.is_some() {
                        self.emit_planned_value_guard(value);
                    } else {
                        self.emit_slice_guard_condition(args);
                    }
                }
            }
            // The carried effects run on this path and yield the constant.
            // The expression is a comma sequence, so it remains a statement
            // here and an inline guard under a short-circuit or `?:` arm.
            ValueKind::DiscardThen { effects, .. } => {
                self.emit_discard_effects(effects);
            }
            // A materialized operand is always evaluated where it stands, so
            // it is filled by a statement before the guarded construct. A
            // fixed-array call writes through its hidden out-parameter, so the
            // temporary is the call's destination instead of an assignment
            // target.
            ValueKind::Materialize {
                temp,
                destination,
                value: inner,
                move_outs,
                value_move_outs,
                adopting,
            } => {
                if self.is_prefilled_materialization(value) {
                    return;
                }
                // An adopting carrier's consumer owns the value, so the
                // previous value must not be released on a re-fill: the
                // destination's own cleanup is the sole owner.
                // The inner value's type can still be opaque in a generic
                // body — an unresolved conditional take's selected member,
                // for example — so the fill resolves it through the value the
                // instance substitutes, exactly as the declaration does.
                let inner_ty = self.resolved_value_ty(inner);
                let destination_c = self.materialize_destination(*temp, destination);
                let fill = self.value_plan(value);
                let fill_site = self.sites.site(value).cloned();
                if let (false, Some(recipe)) = (adopting, fill.and_then(|ops| super::super::plan::released_recipe(ops, |_| true))) {
                    self.emit_reassigned_materialize_drop(*temp, destination.as_ref(), recipe, &inner_ty);
                }
                // A deferred `len` effect needs the statement-form release for
                // a fresh growable container, which has no C expression form.
                // Fill the temporary on the evaluated path, and skip the
                // ordinary value fill that would drop the effects.
                let outer_ops = std::mem::replace(&mut self.store_ops, fill);
                if self.needs_statement_discard(inner) && !inner_ty.is_fixed_array() {
                    self.emit_statement_discard_fill(&destination_c, inner);
                    self.store_ops = outer_ops;
                    return;
                }
                // An array literal's store core emits the guards for each
                // element and for its fill at the position each is evaluated.
                // A struct literal whose fields need stores emits them too.
                // Emitting either here as well would evaluate a nested fresh
                // root twice.
                let stored_struct = match &inner.kind {
                    ValueKind::StructLit { name, fields } => {
                        self.struct_literal_needs_guard_stores(name, &inner_ty, fields)
                    }
                    _ => false,
                };
                if !matches!(inner.kind, ValueKind::ArrayLit { .. }) && !stored_struct {
                    self.emit_guards(inner);
                }
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &inner.kind
                {
                    // A deferred conditional operand fills the temporary
                    // through the owned branch store, so the chosen arm moves
                    // and the skipped arm is never evaluated. A fixed-array
                    // conditional has no C value expression — a call arm
                    // cannot pass its hidden out-parameter through `?:` — so
                    // each arm fills the temporary on its own path instead.
                    let ty = inner_ty.clone();
                    if ty.is_fixed_array() {
                        let destination = ArrayTarget::object(&destination_c);
                        self.emit_fixed_array_conditional_assign(
                            &destination,
                            &ty,
                            condition,
                            then_value,
                            else_value,
                            false,
                        );
                    } else if self.planned_only(fill.map(|ops| ops.iter().any(|op| matches!(op, Operation::Store { transfer: true, .. })))) {
                        self.emit_planned_conditional_assign(
                            &destination_c,
                            &ty,
                            condition,
                            then_value,
                            else_value,
                        );
                    } else if self.conditional_struct_needs_stores(&ty, then_value, else_value) {
                        // A duplicable struct conditional cannot ride a C
                        // `?:` when a literal arm's fixed-array field is
                        // call-filled: the call needs its hidden destination.
                        // Store the selected arm through the per-arm core on
                        // the evaluated path.
                        self.emit_struct_conditional_assign(
                            &destination_c,
                            &ty,
                            condition,
                            then_value,
                            else_value,
                        );
                    } else {
                        self.push(&format!("    {destination_c} = {};", self.value(inner)));
                    }
                } else if let ValueKind::ArrayLit { elements, fill } = &inner.kind {
                    if inner_ty.is_fixed_array() {
                        // A brace list has no C place, so a deferred array
                        // literal is stored element by element into the
                        // temporary, on the path that evaluates the operand.
                        // This materialized form is outside the statement-fill
                        // scope, so it keeps the per-element spelling.
                        self.emit_array_assign_to(
                            &super::super::function::ArrayTarget::object(&destination_c),
                            &inner_ty,
                            elements,
                            fill,
                            false,
                        );
                    } else {
                        self.push(&format!("    {destination_c} = {};", self.value(inner)));
                    }
                } else {
                    let destination = destination_c.clone();
                    // A literal whose fixed-array or view-array field has no C
                    // initializer form stores its fields through the same core
                    // the direct spelling uses, on the path that evaluates the
                    // operand: the call-filled field passes the destination and
                    // a view element reads the root the deferred fill bound.
                    let literal_stored = match &inner.kind {
                        ValueKind::StructLit { name, fields }
                            if self.struct_literal_needs_guard_stores(name, &inner_ty, fields) =>
                        {
                            self.emit_struct_literal_fields(&destination, &inner_ty, fields);
                            true
                        }
                        _ => false,
                    };
                    if !literal_stored {
                        match &inner.kind {
                        ValueKind::Call {
                            callee,
                            type_args,
                            args,
                            receiver,
                        } if inner_ty.is_fixed_array() => {
                            let call = self.call_with_destination_form(
                                self.call_form(inner),
                                callee,
                                &self.value_call_type_args(inner, type_args),
                                args,
                                receiver.as_deref(),
                                &destination,
                            );
                            self.push(&format!("    {call};"));
                        }
                        // A fixed-array closure call also writes through a
                        // hidden destination, which the lifted function takes
                        // after its environment and arguments.
                        ValueKind::ClosureCall { callable, args }
                            if inner_ty.is_fixed_array() =>
                        {
                            let call = self.closure_call_with_destination(
                                inner,
                                callable,
                                args,
                                Some(&destination),
                            );
                            self.push(&format!("    {call};"));
                        }
                        // A fixed-array object has no C assignment form: the
                        // fill copies the row's bytes from the object its
                        // guards already evaluated, and the carried move-outs
                        // empty the source. The store core is not used here
                        // because it would emit the inner guards a second
                        // time, running a side-effecting source twice.
                        _ if inner_ty.is_fixed_array() => {
                            let target = ArrayTarget::object(&destination);
                            let value_c = self.value(inner);
                            let source = self.array_source_address(inner, &value_c);
                            self.push(&format!(
                                "    memcpy({}, {source}, {});",
                                target.address, target.bytes
                            ));
                        }
                        // An integer update reads and writes its place once,
                        // through the unsigned form, and leaves its result in
                        // the temporary; the loop-condition prefill reaches
                        // this fill too.
                        _ => match self.integer_update(inner) {
                            Some(update) => {
                                for statement in self.update_fill_statements(&destination, &update) {
                                    self.push(&format!("    {statement}"));
                                }
                            }
                            None => {
                                self.push(&format!("    {destination} = {};", self.value(inner)))
                            }
                        },
                        }
                    }
                }
                self.store_ops = outer_ops;
                // The call's `take` arguments and a consume carrier's source
                // slot are emptied only now, on the evaluated path, so a
                // skipped guard leaves them owned. A duplicable instance
                // copies, so its source keeps its value and is not zeroed;
                // only a type that owns storage moves, and a place recorded
                // opaquely resolves through its own base and projections.
                for place in move_outs {
                    let ty = self.resolved_place_ty(place);
                    if !self.planned_only(self.fill_clears_place(fill, place)) {
                        continue;
                    }
                    let source = self.place(place);
                    // The place move-out runs only on the evaluated path, so
                    // recording its alias here lets a skipped short-circuit
                    // right leave the store's save owned.
                    let value = Value::new(ty.clone(), ValueKind::Place(place.clone()));
                    self.emit_planned_take_capture(&value, &ty);
                    self.emit_move_zero_place(place, &source, &ty);
                }
                // A consumed value that names no place — a raw-deref take
                // argument — is emptied through its own address only now, on
                // the evaluated path, so a skipped guard leaves the pointee
                // owned. A duplicable pointee copies and the emptying is a
                // no-op.
                for (index, value) in value_move_outs.iter().enumerate() {
                    let ty = self.resolved_value_ty(value);
                    let planned = self.fill_clears_value(fill, fill_site.as_ref(), index);
                    if !self.planned_only(planned) {
                        continue;
                    }
                    self.emit_planned_take_capture(value, &ty);
                    self.emit_arm_source_moves(value, &ty);
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.emit_guards(capture);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.emit_guards(callable);
                for arg in args {
                    self.emit_guards(arg);
                }
            }
            _ => {}
        }
    }

    /// Hoists the statement-form drop of a conditionally evaluated operand.
    ///
    /// A materialized operand inside a short-circuit right side or a `?:` arm
    /// stores its side effect as an expression, and a type whose drop has no
    /// expression form would skip the previous value on every re-store. The
    /// statement form runs before the construct: the temporary is
    /// zero-initialized, so the first evaluation drops nothing, and the
    /// post-construct release stays null-safe, so each stored value is released
    /// exactly once. A type whose drop already has an expression form keeps it
    /// and is not hoisted, an adopting carrier is skipped because its
    /// consumer's cleanup is the sole release, and the walk descends the whole
    /// subtree because nested guards embed at their own evaluation sites.
    pub(super) fn emit_conditional_drop_hoists(&mut self, value: &Value) {
        match &value.kind {
            ValueKind::Materialize {
                temp,
                destination,
                value: inner,
                adopting,
                ..
            } => {
                if self.is_prefilled_materialization(value) {
                    return;
                }
                let planned = self
                    .sites
                    .site(value)
                    .zip(self.body_plan)
                    .map(|(site, plan)| plan.hoisted_release(site));
                let recipe = self.value_plan(value).and_then(|ops| super::super::plan::released_recipe(ops, |_| true));
                if let (false, true, Some(recipe)) = (*adopting, self.planned_only(planned), recipe) {
                    // A guard temporary is re-filled on each evaluation, so
                    // its previous value must be released before the fill
                    // overwrites it. An adopting carrier's consumer owns the
                    // value, so the consumer's own cleanup is the sole owner:
                    // releasing the carrier here would free the consumer's
                    // storage again when the guarded statement re-executes.
                    let inner_ty = self.resolved_value_ty(inner);
                    self.emit_reassigned_materialize_drop(*temp, destination.as_ref(), recipe, &inner_ty);
                }
                self.emit_conditional_drop_hoists(inner);
            }
            ValueKind::Binary { left, right, .. } => {
                self.emit_conditional_drop_hoists(left);
                self.emit_conditional_drop_hoists(right);
            }
            ValueKind::Unary { operand, .. } => self.emit_conditional_drop_hoists(operand),
            ValueKind::Cast { value, .. } => self.emit_conditional_drop_hoists(value),
            ValueKind::Index { base, index } => {
                self.emit_conditional_drop_hoists(base);
                self.emit_conditional_drop_hoists(index);
            }
            ValueKind::Member { base, .. } => self.emit_conditional_drop_hoists(base),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.emit_conditional_drop_hoists(condition);
                self.emit_conditional_drop_hoists(then_value);
                self.emit_conditional_drop_hoists(else_value);
            }
            ValueKind::Call { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    self.emit_conditional_drop_hoists(receiver);
                }
                for arg in args {
                    self.emit_conditional_drop_hoists(arg);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.emit_conditional_drop_hoists(callable);
                for arg in args {
                    self.emit_conditional_drop_hoists(arg);
                }
            }
            ValueKind::Text { value: inner, .. } => {
                self.emit_conditional_drop_hoists(inner);
            }
            ValueKind::Len { value: inner, .. } => {
                self.emit_conditional_drop_hoists(inner);
            }
            ValueKind::RawView { pointer, length, .. } => {
                self.emit_conditional_drop_hoists(pointer);
                self.emit_conditional_drop_hoists(length);
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.emit_conditional_drop_hoists(source);
                self.emit_conditional_drop_hoists(lo);
                self.emit_conditional_drop_hoists(hi);
            }
            ValueKind::Intrinsic { args, .. } => {
                for arg in args {
                    self.emit_conditional_drop_hoists(arg);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.emit_conditional_drop_hoists(field);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.emit_conditional_drop_hoists(element);
                }
                if let Some(fill) = fill {
                    self.emit_conditional_drop_hoists(fill);
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                for piece in pieces {
                    if let TemplatePart::Placeholder { value: inner, .. } = piece {
                        self.emit_conditional_drop_hoists(inner);
                    }
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.emit_conditional_drop_hoists(capture);
                }
            }
            _ => {}
        }
    }

    /// Releases a materialization's previous value before it is re-filled,
    /// with the recipe its fill's planned release names.
    ///
    /// A guarded operand inside a loop reuses one temporary, and a named
    /// destination's binding outlives the statement, so the previous value
    /// must be released before the new one is stored. The release is
    /// null-safe, so the first fill releases nothing.
    pub(super) fn emit_reassigned_materialize_drop(
        &mut self,
        temp: Option<clc_front::backend::ir::TempId>,
        destination: Option<&clc_front::backend::ir::Place>,
        recipe: clc_front::backend::ir::RecipeId,
        ty: &Ty,
    ) {
        let text = match destination {
            Some(place) => self.place(place),
            None => {
                let temp = temp.expect("a materialization names a temporary or a destination");
                self.place(&clc_front::backend::ir::Place {
                    base: clc_front::backend::ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: Ty::unknown(),
                })
            }
        };
        self.emit_typed_release(&text, recipe, ty);
    }

    /// Whether a fill's planned operations empty the moved-out `place`.
    pub(super) fn fill_clears_place(&self, fill: Option<&[Operation]>, place: &clc_front::backend::ir::Place) -> Option<bool> {
        fill.map(|ops| ops.iter().any(|op| matches!(op, Operation::Clear { target: Target::Place(cleared) } if cleared == place)))
    }

    /// Whether a fill's planned operations empty the storage its `index`-th
    /// consumed value reads through (on the arms' paths for a conditional).
    pub(super) fn fill_clears_value(&self, fill: Option<&[Operation]>, site: Option<&OperandSite>, index: usize) -> Option<bool> {
        let ops = fill?;
        let mut moved = site?.clone();
        moved.path.push(1 + index as u32);
        Some(
            ops.iter().any(|op| {
                matches!(op, Operation::Clear { target: Target::Pointee(cleared) } if cleared.path.starts_with(&moved.path))
            }) || self.body_plan.and_then(|plan| plan.conditional(&moved)).is_some(),
        )
    }

    /// The C lvalue a materialization fills.
    ///
    /// A named destination is filled through its own place, whose scope owns
    /// the value; every other materialization fills its compiler temporary.
    pub(super) fn materialize_destination(
        &self,
        temp: Option<clc_front::backend::ir::TempId>,
        destination: &Option<clc_front::backend::ir::Place>,
    ) -> String {
        match (temp, destination) {
            (_, Some(place)) => self.place(place),
            (Some(temp), None) => format!("__cl_tmp{temp}"),
            (None, None) => {
                unreachable!("a materialization names a temporary or a destination")
            }
        }
    }

    /// True when a materialization was already filled by a statement.
    pub(in crate::codegen) fn is_prefilled_materialization(&self, value: &Value) -> bool {
        matches!(
            &value.kind,
            ValueKind::Materialize {
                temp: Some(temp),
                ..
            } if self.prefilled_materializations.contains(temp)
        )
    }

    /// Fills the materializations a loop condition's selected right side
    /// evaluates.
    ///
    /// The left `&&` operand has already been tested, so every statement here
    /// runs only on the path that evaluates the right side. A conditional arm
    /// is filled inside its own branch; a materialization directly on the
    /// path is filled once. The temporary ids are recorded so the renderer
    /// reads them instead of embedding a comma fill inside the callable
    /// designator, which GCC 15 rejects as a sequence-point violation.
    pub(in crate::codegen) fn prefill_loop_condition_materializations(&mut self, value: &Value) {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                // A nested conditional's declaration would live in the outer
                // arm while the test reads it at the loop-body scope. Leave
                // that residual on its inline guarded spelling.
                if self.prefill_branch_depth > 0 {
                    return;
                }
                // Only a pure condition can be frozen into a local safely.
                // The fill may change a place the condition reads, so the
                // final test must read the same frozen decision, never the
                // condition expression a second time.
                let condition_c = match &condition.kind {
                    ValueKind::Place(_) => {
                        let key = condition.as_ref() as *const Value as usize;
                        if let Some(alias) = self.value_aliases.get(&key) {
                            alias.clone()
                        } else {
                            let name = self.unique_local("__cl_loopcond");
                            let source = self.value(condition);
                            self.push(&format!("    bool {name} = {source};"));
                            self.value_aliases.insert(key, name.clone());
                            name
                        }
                    }
                    ValueKind::Bool(_) | ValueKind::Temp(_) => self.value(condition),
                    _ => return,
                };
                if !clc_front::backend::ir::value_has_materialize(then_value)
                    && !clc_front::backend::ir::value_has_materialize(else_value)
                {
                    return;
                }
                self.push(&format!("    if ({condition_c}) {{"));
                self.prefill_branch_depth += 1;
                self.prefill_loop_condition_materializations(then_value);
                self.prefill_branch_depth -= 1;
                self.push("    } else {");
                self.prefill_branch_depth += 1;
                self.prefill_loop_condition_materializations(else_value);
                self.prefill_branch_depth -= 1;
                self.push("    }");
            }
            ValueKind::Materialize {
                temp: Some(temp), ..
            } if !self.prefilled_materializations.contains(temp) => {
                self.emit_guards(value);
                self.prefilled_materializations.insert(*temp);
            }
            ValueKind::Member { base, .. } => {
                self.prefill_loop_condition_materializations(base);
            }
            ValueKind::Index { base, index } => {
                self.prefill_loop_condition_materializations(base);
                self.prefill_loop_condition_materializations(index);
            }
            ValueKind::Cast { value: inner, .. } | ValueKind::Unary { operand: inner, .. } => {
                self.prefill_loop_condition_materializations(inner);
            }
            // The right side of a nested short-circuit is evaluated only if
            // its own left operand decides. Prefilling into it would run an
            // operand the program must skip; keep the old inline guarded
            // spelling for that residual shape.
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                left,
                ..
            } => {
                self.prefill_loop_condition_materializations(left);
            }
            ValueKind::Binary { left, right, .. } => {
                self.prefill_loop_condition_materializations(left);
                self.prefill_loop_condition_materializations(right);
            }
            ValueKind::Call {
                args, receiver, ..
            } => {
                if let Some(receiver) = receiver {
                    self.prefill_loop_condition_materializations(receiver);
                }
                for arg in args {
                    self.prefill_loop_condition_materializations(arg);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.prefill_loop_condition_materializations(callable);
                for arg in args {
                    self.prefill_loop_condition_materializations(arg);
                }
            }
            ValueKind::Text { value: inner, .. } => {
                self.prefill_loop_condition_materializations(inner);
            }
            ValueKind::Len { value: inner, .. } => {
                self.prefill_loop_condition_materializations(inner);
            }
            ValueKind::RawView { pointer, length, .. } => {
                self.prefill_loop_condition_materializations(pointer);
                self.prefill_loop_condition_materializations(length);
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.prefill_loop_condition_materializations(source);
                self.prefill_loop_condition_materializations(lo);
                self.prefill_loop_condition_materializations(hi);
            }
            ValueKind::Intrinsic { args, .. } => {
                for arg in args {
                    self.prefill_loop_condition_materializations(arg);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.prefill_loop_condition_materializations(field);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.prefill_loop_condition_materializations(element);
                }
                if let Some(fill) = fill {
                    self.prefill_loop_condition_materializations(fill);
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                for piece in pieces {
                    if let TemplatePart::Placeholder { value: inner, .. } = piece {
                        self.prefill_loop_condition_materializations(inner);
                    }
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.prefill_loop_condition_materializations(capture);
                }
            }
            ValueKind::DiscardThen { effects, value } => {
                self.prefill_loop_condition_materializations(effects);
                self.prefill_loop_condition_materializations(value);
            }
            _ => {}
        }
    }
}
