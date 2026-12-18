//! Global initializers and view-root retention.


use clc_front::backend::ast::Expr;
use clc_front::backend::ir::{
    Place, PlaceBase, Value, ValueKind,
};
use clc_front::backend::types::{Ty, TyKind};

use super::super::types::zero_view_helper;
use super::super::Emitter;

use super::{ProjectionAccessor, ViewSelect};
use super::init_helpers::{fills_element_wise, rebuilt, stored_init_read_name};

impl<'a> Emitter<'a> {
    /// Writes one global's initializer assignment.
    ///
    /// A fixed array has no C assignment form, so its covered initializer
    /// forms fill the target element-wise; every other value takes one
    /// assignment after its guards. A fixed-array call result has no
    /// expression form either, so the initializer binds each one into an init
    /// local before either path uses it.
    pub(in crate::codegen) fn emit_global_init(&mut self, module_name: &str, name: &str, value: &'a Expr) {
        self.emit_line_directive(value.span);
        let target = self.global_symbol(module_name, name);
        let global = self
            .globals
            .values()
            .find(|global| global.module == module_name && global.name == name);
        let declared_ty = global.map(|global| global.ty.clone());
        let volatile = global.is_some_and(|global| global.volatile);
        // A view destination keeps the storage it points into for the
        // program's lifetime, so the plan retains this initializer's owned
        // values rather than releasing them; every other destination copies
        // its bytes.
        self.init_retain_owners = self.planned_only(self.init_plan.map(|plan| plan.retains));
        self.init_pending_move_outs.clear();
        self.init_global_literals.clear();
        self.init_call_locals.clear();
        self.init_select = ViewSelect::Whole;
        let mut lowered = match self.modules.module(module_name) {
            Some(module) => self.lower_global(module, value),
            None => Value {
                ty: self.expr_type(value).unwrap_or_else(Ty::unknown),
                occurrence: None,
                kind: ValueKind::Aggregate,
            },
        };
        // A global is a file-scope object, so the place keeps its declared type.
        if lowered.ty.is_unknown() {
            if let Some(ty) = self.expr_type(value) {
                lowered.ty = ty;
            }
        }
        // A null initializer carries no type of its own, so the declared global
        // type supplies the empty state; a view needs its zero view.
        if matches!(lowered.kind, ValueKind::Null) {
            if let Some(declared) = &declared_ty {
                lowered.ty = declared.clone();
            }
        }
        // A call result and the other un-covered array forms keep the single
        // assignment; a value outside the fill forms still cannot spell a
        // fixed-array call result, so each one is bound into an init local
        // before the render.
        if let Some(declared) = &declared_ty {
            if self.emit_constant_array_template(&target, declared, &lowered, volatile) {
                return;
            }
            if declared.is_fixed_array() && fills_element_wise(&lowered) {
                self.emit_global_array_fill(&target, declared, &lowered);
                return;
            }
        }
        // One left-to-right walk binds every fixed-array call, stores every
        // impure operand at its position, and emits each guard where the
        // operand it checks is evaluated, so evaluation order and per-branch
        // laziness match the function path.
        self.init_select = Self::view_select(&lowered);
        let lowered = self.materialize_init_value(&lowered, None);
        self.init_select = ViewSelect::Whole;
        // A view destination retains the storage its view points into, but a
        // member projection of a fresh owned root reads only one position: the
        // root binds into an init local the release pass empties, so its other
        // fields free at the initializer's end, and the read member is emptied
        // right after the store — the view keeps the member's storage for the
        // program's lifetime while nothing frees it.
        let (lowered, member_move_out) = self.retain_view_member_root(&lowered, true, None);
        // A view destination takes an owned `String` value through the view
        // constructor, exactly as the function path's store does; without the
        // wrapper the handle cannot assign to the view.
        let declared_view = declared_ty
            .as_ref()
            .filter(|declared| matches!(declared.kind, TyKind::Str | TyKind::StaticStr));
        // A nullable owned source at a view destination needs the null guard:
        // the view constructor would dereference a null handle. The guard
        // reads its source twice, so a source whose read is not a place — a
        // call result or a conditional over one — binds into an init local
        // first and the guard reads the local; the view destination retains
        // the bound storage exactly as it retains one written directly.
        let lowered = match declared_view {
            Some(declared) => self.bind_guarded_view_source(&lowered, declared),
            None => lowered,
        };
        let rendered = match declared_view {
            // A conditional at a view destination keeps each arm's own
            // nullness: the owned arm widens to the view and the null arm
            // carries the destination's zero view. Wrapping the whole
            // conditional would construct a view over whichever arm ran —
            // including the null one, which dereferences the null handle.
            Some(declared) if matches!(lowered.kind, ValueKind::Conditional { .. }) => {
                self.conditional_arm(&lowered, declared)
            }
            Some(declared)
                if matches!(
                    &self.substitute(&lowered.ty).kind,
                    TyKind::Handle(handle) if handle == "String"
                ) =>
            {
                // A possibly-null handle keeps its nullness through the
                // widening: the guard selects the destination's zero view for
                // a null handle instead of dereferencing it.
                self.guarded_view_widening(&lowered, &self.resolved_value_ty(&lowered), declared)
                    .unwrap_or_else(|| format!("cl_string_view({})", self.value(&lowered)))
            }
            // A non-view destination still spells the member conversions a
            // function-path store does: a text view's pointer member at a
            // raw destination takes the sanctioned cast, and a byte pointer
            // at a `cstring` destination takes its own. Every other render
            // is unchanged.
            _ => match declared_ty.as_ref() {
                Some(declared)
                    if self.raw_text_view_pointer(&lowered, declared)
                        || (matches!(declared.kind, TyKind::CString)
                            && matches!(
                                self.resolved_value_ty(&lowered).kind,
                                TyKind::Raw(_)
                            )) =>
                {
                    self.store_text(&lowered, declared)
                }
                _ => self.value(&lowered),
            },
        };
        self.push(&format!("    {target} = {rendered};"));
        for move_out in &member_move_out {
            self.push_init_move_out(move_out);
        }
        let pending = std::mem::take(&mut self.init_pending_move_outs);
        for move_out in &pending {
            self.push_init_move_out(move_out);
        }
    }

    /// Binds the fresh owned roots a retained view projection reads.
    ///
    /// A view destination keeps the storage its view points into, so an
    /// initializer's owned results are otherwise left inline and retained
    /// whole. A member projection reads one position of a fresh root, though:
    /// binding the root registers it with the release pass, so its remaining
    /// fields free at the initializer's end, and the read member empties right
    /// after the store so the release leaves the view's storage alone. A
    /// conditional reads one arm, so each arm's root binds under its own
    /// branch guard. Returns the rebound value and the move-out statements to
    /// emit after the store.
    pub(super) fn retain_view_member_root(
        &mut self,
        value: &Value,
        move_out: bool,
        guard: Option<&str>,
    ) -> (Value, Vec<String>) {
        if !self.init_retain_owners {
            return (value.clone(), Vec::new());
        }
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            return self.retain_conditional_projection_roots(value, guard, move_out);
        }
        // A containing literal whose field is a store-needing inner literal
        // must keep its other field initializers. Materialize the literal with
        // the store form first, so every field evaluates in source order, then
        // resolve the read member through the resulting init local.
        let prepared = self.materialize_containing_literal(value, guard);
        let value = prepared.as_ref().unwrap_or(value);
        let (value, move_out) = self.retain_fresh_projection_root(value, move_out, guard);
        (value, move_out.into_iter().collect())
    }

    /// Materializes the containing struct literal of a projection chain when
    /// one of its fields is a store-needing inner literal local.
    ///
    /// Resolving the projection straight to the inner local would drop the
    /// containing literal's other field initializers, including their effects;
    /// the store form evaluates every field at its own position and leaves the
    /// read member reachable through the resulting local.
    pub(super) fn materialize_containing_literal(
        &mut self,
        value: &Value,
        guard: Option<&str>,
    ) -> Option<Value> {
        let mut cursor = value;
        loop {
            match &cursor.kind {
                ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => cursor = base,
                _ => break,
            }
        }
        let ValueKind::StructLit { fields, .. } = &cursor.kind else {
            return None;
        };
        let has_inner_literal = fields.iter().any(|(_, field)| {
            matches!(
                &field.kind,
                ValueKind::Place(Place {
                    base: PlaceBase::Local(name),
                    ..
                }) if self.init_literal_locals.contains(name)
            )
        });
        if !has_inner_literal {
            return None;
        }
        let stored = self.materialize_init_literal(cursor, guard, Self::view_select(value));
        Some(Self::rebind_projection_root(value, stored))
    }

    /// The fresh owning root of a projection chain, with the chain's accessors.
    ///
    /// The chain walks down through members and constant-index elements to a
    /// call or closure result; the accessors read outermost-first, so they
    /// spell the read position over the root's place. `None` when the chain
    /// has no step, names no fresh call root, owns nothing to release, or ends
    /// in a fixed array the C cannot assign through.
    pub(super) fn fresh_projection_chain<'v>(
        &self,
        value: &'v Value,
    ) -> Option<(&'v Value, Vec<ProjectionAccessor>)> {
        let mut accessors: Vec<ProjectionAccessor> = Vec::new();
        let mut cursor = value;
        loop {
            match &cursor.kind {
                ValueKind::Member { base, name } => {
                    accessors.push(ProjectionAccessor::Member(name.clone()));
                    cursor = base;
                }
                ValueKind::Index { base, index } => {
                    // A constant index keeps the source spelling `[0]`; a
                    // `usize` literal would render its `u` suffix. A run-time
                    // index keeps the exact IR value the source evaluated, so
                    // the read and the move-out share one evaluation.
                    let index_value = match &index.kind {
                        ValueKind::Int(position) => {
                            Value::new(Ty::i32_ty(), ValueKind::Int(*position))
                        }
                        _ => (**index).clone(),
                    };
                    accessors.push(ProjectionAccessor::Index(index_value));
                    cursor = base;
                }
                _ => break,
            }
        }

        // A literal whose field is a store-needing inner literal keeps that
        // field as an init-local place. Resolve the first accessor through the
        // literal's fields so a nested projection roots at the inner local.
        if let ValueKind::StructLit { fields, .. } = &cursor.kind {
            if let Some(ProjectionAccessor::Member(field)) = accessors.last() {
                if let Some((_, field_value)) = fields.iter().find(|(name, _)| name == field) {
                    if let ValueKind::Place(Place {
                        base: PlaceBase::Local(name),
                        ..
                    }) = &field_value.kind
                    {
                        if self.init_literal_locals.contains(name) {
                            cursor = field_value;
                            accessors.pop();
                        }
                    }
                }
            }
        }
        let literal_root = matches!(
            &cursor.kind,
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                ..
            }) if self.init_literal_locals.contains(name)
        );
        let call_root = matches!(
            &cursor.kind,
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                ..
            }) if self.init_call_locals.contains(name)
        );
        if accessors.is_empty()
            || !(matches!(
                cursor.kind,
                ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
                    | ValueKind::StructLit { .. }
            ) || literal_root
                || call_root)
            || !self.init_takes_over(cursor)
            // The read position itself need not own storage: a view position
            // reads storage the root never owned, so the root still binds for
            // its remaining fields and the view position empties like the
            // owning ones.
            || value.ty.is_fixed_array()
        {
            return None;
        }
        accessors.reverse();
        Some((cursor, accessors))
    }

    /// Renders a projection chain over a bound root.
    ///
    /// A run-time index renders the same IR value the read uses, so the
    /// move-out cannot evaluate the index a second time.
    pub(super) fn accessors_text(&self, accessors: &[ProjectionAccessor]) -> String {
        accessors
            .iter()
            .map(|accessor| match accessor {
                ProjectionAccessor::Member(name) => format!(".{}", super::super::member_c_name(name)),
                ProjectionAccessor::Index(index) => format!("[{}]", self.value(index)),
            })
            .collect()
    }

    /// Schedules the move-outs of a value consumed by a `take` argument.
    ///
    /// The consumed value itself belongs to the callee, but a projection of a
    /// fresh root leaves the root's remaining fields with the initializer, and
    /// a conditional arm's root runs only on its path. The emptyings run after
    /// the binding's store, under the arm guards, before the initializer's
    /// release pass.
    pub(super) fn schedule_init_take_move_outs(&mut self, value: &Value, guard: Option<&str>) {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition_c = self.value(condition);
                let (then_guard, else_guard) = match guard {
                    Some(enclosing) => (
                        format!("{enclosing} && ({condition_c})"),
                        format!("{enclosing} && !({condition_c})"),
                    ),
                    None => (format!("({condition_c})"), format!("!({condition_c})")),
                };
                self.schedule_init_take_move_outs(then_value, Some(&then_guard));
                self.schedule_init_take_move_outs(else_value, Some(&else_guard));
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    if self.init_carries_owner(field) {
                        self.schedule_init_take_move_outs(field, guard);
                    }
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements.iter().chain(fill.as_deref()) {
                    if self.init_carries_owner(element) {
                        self.schedule_init_take_move_outs(element, guard);
                    }
                }
            }
            ValueKind::Member { .. } => {
                if let Some(pushed) = super::init_helpers::projected_init_conditional(value) {
                    self.schedule_init_take_move_outs(&pushed, guard);
                    return;
                }
                self.schedule_init_projection_move_out(value, guard);
            }
            ValueKind::Index { .. } => {
                self.schedule_init_projection_move_out(value, guard);
            }
            _ => {}
        }
    }

    /// Schedules the emptying of one projection's read position after the
    /// binding's store, when its fresh root is an init local.
    fn schedule_init_projection_move_out(&mut self, value: &Value, guard: Option<&str>) {
        let Some((root, accessors)) = self.fresh_projection_chain(value) else {
            return;
        };
        let local = match &root.kind {
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                ..
            }) if self.init_literal_locals.contains(name) || self.init_call_locals.contains(name) => {
                name.clone()
            }
            _ => return,
        };
        let target = format!("{local}{}", self.accessors_text(&accessors));
        let clear = match &value.ty.kind {
            TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString => {
                format!("{target} = {}", self.null_literal())
            }
            _ => format!("cl_zero(&{target})"),
        };
        let statement = match guard {
            Some(enclosing) => format!("if ({enclosing}) {{ {clear}; }}"),
            None => clear,
        };
        self.note_init_move_out(&statement, &local, Self::accessors_spelling(&accessors));
        self.init_pending_move_outs.push(statement);
    }

    /// Binds a fresh owning root under a projection chain and empties the read
    /// position after the store.
    ///
    /// A value with no projection step and a chain step that names no constant
    /// position keep their inline form: the first is the destination's own
    /// value, and the second has no position the move-out could empty ahead of
    /// the release.
    pub(super) fn retain_fresh_projection_root(
        &mut self,
        value: &Value,
        move_out: bool,
        guard: Option<&str>,
    ) -> (Value, Option<String>) {
        let Some((root, accessors)) = self.fresh_projection_chain(value) else {
            return (value.clone(), None);
        };
        let local_root = match &root.kind {
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                ..
            }) if self.init_literal_locals.contains(name) || self.init_call_locals.contains(name) => {
                Some(name.clone())
            }
            _ => None,
        };
        let (local, root_read) = if let Some(name) = local_root {
            // The literal already fills an init local of its own. Register
            // only the resolved root: a containing literal materialized by the
            // walk has already moved its inner fields into this root, while a
            // sibling literal whose member widened into a view stored elsewhere
            // must stay retained or the view backing is freed.
            if !self.init_owners.iter().any(|(owner, _, _)| owner == &name) {
                self.register_init_owner(name.clone(), root.ty.clone());
            }
            (name, root.clone())
        } else {
            let zero = self.empty_state(&root.ty);
            // The root's fields free at the initializer's end: the release
            // registration must see the local even under a retaining
            // destination.
            let retaining = std::mem::replace(&mut self.init_retain_owners, false);
            let (local, root_read) = self.materialize_init_local(root, guard, &zero);
            self.init_retain_owners = retaining;
            (local, root_read)
        };
        let read = self.rebuild_read_path(root_read, &accessors, &value.ty);
        let empty = match zero_view_helper(&value.ty) {
            // A struct-typed view position spells its empty state with the
            // zero view helper, exactly as a store into it would.
            Some(helper) => format!("{helper}()"),
            None => self.empty_state(&value.ty),
        };
        let move_out = move_out.then(|| format!("{local}{} = {empty}", self.accessors_text(&accessors)));
        if let Some(statement) = &move_out {
            self.note_init_move_out(statement, &local, Self::accessors_spelling(&accessors));
        }
        (read, move_out)
    }

    /// The IR spelling of a projection chain: `.field` per member, `[n]` per
    /// constant index and `[?]` per run-time one.
    pub(super) fn accessors_spelling(accessors: &[ProjectionAccessor]) -> String {
        accessors
            .iter()
            .map(|accessor| match accessor {
                ProjectionAccessor::Member(name) => format!(".{name}"),
                ProjectionAccessor::Index(index) => match index.kind {
                    ValueKind::Int(position) => format!("[{position}]"),
                    _ => "[?]".to_owned(),
                },
            })
            .collect()
    }

    /// Binds each fresh projection root a conditional's arms read.
    ///
    /// Each arm is evaluated only when it is selected, so its root binds under
    /// the arm's own guard: the arm's call runs exactly once on its path, the
    /// root registers with the release pass, and the read position empties
    /// after the store so the retained view keeps the storage while the root's
    /// other fields free. The condition stores once, so both guards read the
    /// same decision, and an arm with no fresh projection keeps its form.
    pub(super) fn retain_conditional_projection_roots(
        &mut self,
        value: &Value,
        outer_guard: Option<&str>,
        move_out: bool,
    ) -> (Value, Vec<String>) {
        let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        else {
            return (value.clone(), Vec::new());
        };
        if self.fresh_projection_chain(then_value).is_none()
            && self.fresh_projection_chain(else_value).is_none()
        {
            return (value.clone(), Vec::new());
        }
        // The arm roots bind before the store and the store re-reads the
        // condition. A condition that is a place or a fresh expression can be
        // changed by an arm's call, so store it once and let the guards and the
        // store all read the same local. A condition the walk already stored is
        // reused as is.
        let (condition, then_guard, else_guard) = match stored_init_read_name(condition) {
            Some(name) => ((**condition).clone(), name.clone(), format!("!{name}")),
            None => {
                let zero = self.empty_state(&condition.ty);
                let (name, read) = self.materialize_init_local(condition, outer_guard, &zero);
                (read, name.clone(), format!("!{name}"))
            }
        };
        let (then_guard, else_guard) = match outer_guard {
            Some(enclosing) => (
                format!("{enclosing} && {then_guard}"),
                format!("{enclosing} && {else_guard}"),
            ),
            None => (then_guard, else_guard),
        };
        let mut move_outs = Vec::new();
        let then_value = self.retain_guarded_projection_root(
            then_value,
            &then_guard,
            &mut move_outs,
            move_out,
        );
        let else_value = self.retain_guarded_projection_root(
            else_value,
            &else_guard,
            &mut move_outs,
            move_out,
        );
        (
            rebuilt(
                value,
                ValueKind::Conditional {
                    condition: Box::new(condition),
                    then_value: Box::new(then_value),
                    else_value: Box::new(else_value),
                },
            ),
            move_outs,
        )
    }

    /// Binds one conditional arm's fresh projection root under the arm's guard.
    ///
    /// The arm's root call runs only when the guard holds; the read then
    /// follows the root's bound place. An arm with no fresh projection chain
    /// keeps its value.
    pub(super) fn retain_guarded_projection_root(
        &mut self,
        arm: &Value,
        guard: &str,
        move_outs: &mut Vec<String>,
        move_out: bool,
    ) -> Value {
        // A nested conditional has no single projection chain of its own. Its
        // arms still need retention under the composed outer guard.
        if matches!(arm.kind, ValueKind::Conditional { .. }) {
            let (value, mut nested) =
                self.retain_conditional_projection_roots(arm, Some(guard), move_out);
            move_outs.append(&mut nested);
            return value;
        }
        let Some((root, accessors)) = self.fresh_projection_chain(arm) else {
            return arm.clone();
        };
        let zero = self.empty_state(&root.ty);
        // The root's fields free at the initializer's end: the release
        // registration must see the local even under a retaining destination.
        let retaining = std::mem::replace(&mut self.init_retain_owners, false);
        let (local, root_read) = self.materialize_init_local(root, Some(guard), &zero);
        self.init_retain_owners = retaining;
        let read = self.rebuild_read_path(root_read, &accessors, &arm.ty);
        let empty = match zero_view_helper(&arm.ty) {
            Some(helper) => format!("{helper}()"),
            None => self.empty_state(&arm.ty),
        };
        if move_out {
            // The arm's root call and its read ran only under this guard, so
            // the move-out must run there too: an untaken arm still holds the
            // zero state, and indexing that zero array with the source's
            // run-time index would write out of bounds. An unselected element
            // keeps every root whole so the release pass frees it.
            let statement = format!(
                "if ({guard}) {{ {local}{} = {empty}; }}",
                self.accessors_text(&accessors)
            );
            self.note_init_move_out(&statement, &local, Self::accessors_spelling(&accessors));
            move_outs.push(statement);
        }
        read
    }

    /// Binds every fresh member root a retained view array reads.
    ///
    /// A view array stores one view per element, so each element that projects
    /// a member out of a fresh owning call binds its root and empties the read
    /// position after the fills; the roots' remaining fields then free at the
    /// initializer's end. Returns the rewritten array and the move-out
    /// statements to emit after the element stores.
    pub(super) fn retain_view_array_roots(&mut self, value: &Value) -> (Value, Vec<String>) {
        if !self.init_retain_owners {
            return (value.clone(), Vec::new());
        }
        match &value.kind {
            ValueKind::ArrayLit { elements, fill } => {
                let mut move_outs = Vec::new();
                let elements = elements
                    .iter()
                    .map(|element| {
                        let (element, move_out) = self.retain_fresh_projection_root(element, true, None);
                        move_outs.extend(move_out);
                        element
                    })
                    .collect();
                let fill = fill.as_ref().map(|fill| {
                    let (fill, move_out) = self.retain_fresh_projection_root(fill, true, None);
                    move_outs.extend(move_out);
                    Box::new(fill)
                });
                (
                    rebuilt(value, ValueKind::ArrayLit { elements, fill }),
                    move_outs,
                )
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let (then_value, then_moves) = self.retain_view_array_roots(then_value);
                let (else_value, else_moves) = self.retain_view_array_roots(else_value);
                (
                    rebuilt(
                        value,
                        ValueKind::Conditional {
                            condition: condition.clone(),
                            then_value: Box::new(then_value),
                            else_value: Box::new(else_value),
                        },
                    ),
                    then_moves.into_iter().chain(else_moves).collect(),
                )
            }
            _ => (value.clone(), Vec::new()),
        }
    }

    /// Rebuilds a projection chain over a rebound root.
    ///
    /// The chain's own members and indexes stay, so the read reaches the same
    /// position the source expression named, but it now reads through the
    /// bound owner.
    pub(super) fn rebind_projection_root(value: &Value, root: Value) -> Value {
        match &value.kind {
            ValueKind::Member { base, name } => rebuilt(
                value,
                ValueKind::Member {
                    base: Box::new(Self::rebind_projection_root(base, root)),
                    name: name.clone(),
                },
            ),
            ValueKind::Index { base, index } => rebuilt(
                value,
                ValueKind::Index {
                    base: Box::new(Self::rebind_projection_root(base, root)),
                    index: index.clone(),
                },
            ),
            _ => root,
        }
    }

    /// Rebuilds a projection read from a root and its accessor steps.
    ///
    /// The resolved chain may have dropped a step after a struct literal was
    /// replaced by one of its init-local fields, so the original spelling
    /// cannot simply be rebound at the root. Each step keeps the declared type
    /// for an intermediate projection and the final read type for the last.
    pub(super) fn rebuild_read_path(
        &self,
        mut read: Value,
        accessors: &[ProjectionAccessor],
        final_ty: &Ty,
    ) -> Value {
        for (index, accessor) in accessors.iter().enumerate() {
            let last = index + 1 == accessors.len();
            match accessor {
                ProjectionAccessor::Member(field) => {
                    let ty = if last {
                        final_ty.clone()
                    } else {
                        self.types
                            .instance_field(&read.ty, field)
                            .unwrap_or_else(Ty::unknown)
                    };
                    read = Value::new(
                        ty,
                        ValueKind::Member {
                            base: Box::new(read),
                            name: field.clone(),
                        },
                    );
                }
                ProjectionAccessor::Index(index_value) => {
                    let ty = if last {
                        final_ty.clone()
                    } else {
                        read.ty.iterated_element()
                    };
                    read = Value::new(
                        ty,
                        ValueKind::Index {
                            base: Box::new(read),
                            // The index value is shared with the move-out, so
                            // a run-time index is evaluated exactly once.
                            index: Box::new(index_value.clone()),
                        },
                    );
                }
            }
        }
        read
    }

}
