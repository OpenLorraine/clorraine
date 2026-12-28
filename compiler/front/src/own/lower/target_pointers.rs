//! The pointer that a selection goes through is read before what follows it.
//!
//! The location of a store's target is evaluated first, then its value, and the
//! base of an element before its index (chapter 4 section 3). A path behind a
//! raw pointer (`*p`, `p.s`, `h.p.a[i]`) names its storage by the pointer's
//! value, so a pointer that the value or the index may change is read into a
//! temporary first; otherwise the access would reach whatever the pointer names
//! afterwards. A pointer that nothing can change keeps its spelling.

use super::*;
use crate::own::expr::raw_deref_store_target;
use crate::own::sequencing::{for_each_child, visit_expr_tree, ConstructWrites};

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// The place of a store's target, with the last pointer on its path read
    /// now when `value` may change it.
    pub(in crate::own) fn settled_target_place(&mut self, target: &PlaceTarget, value: &Expr) -> Place {
        let place = self.target_place(target);
        let settled = match self.changeable_pointer(target, value) {
            Some((steps, pointer)) => self.behind_temporary(place.clone(), steps, &pointer),
            None => return place,
        };
        match settled.kind {
            ValueKind::Place(settled) => settled,
            _ => place,
        }
    }

    /// `element`, the lowered form of `target`, with the last pointer on its
    /// path read now when `value` may change it.
    pub(in crate::own) fn settled_target_element(&mut self, element: Value, target: &Expr, value: &Expr) -> Value {
        if let Some(place) = self.place_target(target) {
            return match self.changeable_pointer(&place, value) {
                Some((steps, pointer)) => self.pin_last_pointer(element, Some((steps, &pointer))),
                None => element,
            };
        }
        // The path starts at a dereference, which code of the program may
        // reach.
        if self.runs_code(value) { self.pin_last_pointer(element, None) } else { element }
    }

    /// `value`, the lowered form of `base`, with the last pointer it goes
    /// through read now when `index` may change it.
    pub(in crate::own) fn settled_index_base(&mut self, value: Value, base: &Expr, index: &Expr) -> Value {
        if matches!(value.ty.kind, TyKind::Raw(_)) {
            self.settled_target_pointer(value, base, index)
        } else {
            let value = self.settled_target_element(value, base, index);
            match raw_deref_store_target(base).map(|(deref, _)| &deref.kind) {
                Some(ExprKind::Unary { operand, .. }) if self.reads_changeable(operand, index, &ConstructWrites::of(&[index])) => {
                    self.pin_root_pointer(value)
                }
                _ => value,
            }
        }
    }

    /// Reads the pointer that the path of `value` dereferences first into a
    /// temporary.
    fn pin_root_pointer(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        let kind = match value.kind {
            ValueKind::Member { base, name } => ValueKind::Member { base: Box::new(self.pin_root_pointer(*base)), name },
            ValueKind::Index { base, index } => ValueKind::Index { base: Box::new(self.pin_root_pointer(*base)), index },
            ValueKind::Unary { op: UnaryOp::Deref, operand } => {
                ValueKind::Unary { op: UnaryOp::Deref, operand: Box::new(self.pin_pointer(*operand)) }
            }
            other => other,
        };
        Value::new(ty, kind)
    }

    /// `pointer`, the lowered form of `expr`, read now when `value` may change
    /// what it reads.
    pub(in crate::own) fn settled_target_pointer(&mut self, pointer: Value, expr: &Expr, value: &Expr) -> Value {
        let writes = ConstructWrites::of(&[value]);
        if self.reads_changeable(expr, value, &writes) { self.pin_pointer(pointer) } else { pointer }
    }

    /// Reads `pointer` into a temporary at its own position: now, or on the
    /// path that evaluates a guarded operand.
    fn pin_pointer(&mut self, pointer: Value) -> Value {
        if matches!(pointer.kind, ValueKind::Temp(_)) {
            pointer
        } else if self.defer_move_outs == 0 && (!self.in_loop_condition || self.loop_condition_statements) {
            let ty = pointer.ty.clone();
            self.materialize_value_type(pointer, ty)
        } else {
            self.pin_update_value(pointer)
        }
    }

    /// `place`, reached through a temporary that holds what `pointer`, its
    /// first `steps` selections, reads now.
    fn behind_temporary(&mut self, place: Place, steps: usize, pointer: &PlaceTarget) -> Value {
        let pinned = self.pin_pointer(Value::place(self.target_place(pointer)));
        if let (ValueKind::Temp(temp), None) = (&pinned.kind, pending_marker_id(&pinned)) {
            let base = ir::PlaceBase::Temp(*temp);
            return Value::place(Place { base, projections: place.projections[steps..].to_vec(), ty: place.ty });
        }
        // A guarded operand reads the pointer on its own path: the selections
        // follow the value.
        let mut value = pinned;
        for step in &place.projections[steps..] {
            let ty = self.projected_ty(value.ty.clone(), std::slice::from_ref(step));
            let base = Box::new(value);
            value = Value::new(
                ty,
                match step {
                    ir::Projection::Field(name) => ValueKind::Member { base, name: name.clone() },
                    ir::Projection::Element(Some(at)) => {
                        let index = Value::new(Ty::usize_ty(), ValueKind::Int(*at as i128));
                        ValueKind::Index { base, index: Box::new(index) }
                    }
                    ir::Projection::Element(None) | ir::Projection::ElementTemp(_) => return Value::place(place),
                },
            );
        }
        value
    }

    /// Reads the last pointer that `value` selects through into a temporary.
    /// `pointer` names it when the whole path is one of a binding.
    fn pin_last_pointer(&mut self, value: Value, pointer: Option<(usize, &PlaceTarget)>) -> Value {
        let ty = value.ty.clone();
        let kind = match value.kind {
            ValueKind::Member { base, name } => ValueKind::Member { base: Box::new(self.pin_pointer_base(*base, pointer)), name },
            ValueKind::Index { base, index } => ValueKind::Index { base: Box::new(self.pin_pointer_base(*base, pointer)), index },
            ValueKind::Place(place) => match pointer {
                Some((steps, pointer)) if steps < place.projections.len() && place.base == self.target_place(pointer).base => return self.behind_temporary(place, steps, pointer),
                _ => ValueKind::Place(place),
            },
            other => other,
        };
        Value::new(ty, kind)
    }

    /// True for a raw pointer and for a slice, whose selections reach storage
    /// that has another name.
    fn names_other_storage(ty: &Ty) -> bool {
        matches!(ty.kind, TyKind::Raw(_)) || ty.is_slice()
    }

    /// The base of one selection: read now when it is a pointer.
    fn pin_pointer_base(&mut self, base: Value, pointer: Option<(usize, &PlaceTarget)>) -> Value {
        if Self::names_other_storage(&base.ty) { self.pin_pointer(base) } else { self.pin_last_pointer(base, pointer) }
    }

    /// The last pointer on the path of `target`, with the number of selections
    /// before it, when `value` may change it.
    fn changeable_pointer(&self, target: &PlaceTarget, value: &Expr) -> Option<(usize, PlaceTarget)> {
        let (PlaceTarget::Local(_, projections) | PlaceTarget::Global(_, projections)) = target;
        let (steps, pointer) = (0..projections.len())
            .rev()
            .map(|steps| (steps, Self::prefix(target, steps)))
            .find(|(_, pointer)| Self::names_other_storage(&self.target_place(pointer).ty))?;
        let writes = ConstructWrites::of(&[value]);
        self.pointer_may_change(&pointer, value, &writes).then_some((steps, pointer))
    }

    /// The first `steps` selections of a target.
    fn prefix(target: &PlaceTarget, steps: usize) -> PlaceTarget {
        match target {
            PlaceTarget::Local(id, projections) => PlaceTarget::Local(*id, projections[..steps].to_vec()),
            PlaceTarget::Global(id, projections) => PlaceTarget::Global(id.clone(), projections[..steps].to_vec()),
        }
    }

    /// True when some place that `expr` reads may change while `value` runs.
    fn reads_changeable(&self, expr: &Expr, value: &Expr, writes: &ConstructWrites) -> bool {
        if let Some(place) = self.place_target(expr) {
            return self.pointer_may_change(&place, value, writes);
        }
        if matches!(expr.kind, ExprKind::Unary { op: UnaryOp::Deref, .. }) {
            return self.runs_code(value);
        }
        let mut changeable = false;
        for_each_child(expr, |child| changeable |= self.reads_changeable(child, value, writes));
        changeable
    }

    /// True when `value` may change the storage of `place`: it writes the
    /// variable itself, or it runs code and the storage is a module's, is
    /// reached by a pointer or a capture, or is lent to that code.
    fn pointer_may_change(&self, place: &PlaceTarget, value: &Expr, writes: &ConstructWrites) -> bool {
        let through_raw = |steps: usize| {
            (0..steps).any(|steps| matches!(self.target_place(&Self::prefix(place, steps)).ty.kind, TyKind::Raw(_)))
        };
        let (written, reachable) = match place {
            PlaceTarget::Global(id, projections) => {
                let fixed = self.program.globals.get(id).is_some_and(|global| global.is_const);
                (writes.contains(&id.name), !fixed || through_raw(projections.len()))
            }
            PlaceTarget::Local(id, projections) => {
                let binding = &self.bindings[*id];
                let reachable = binding.base.is_some()
                    || through_raw(projections.len())
                    || self.address_taken.contains(&binding.name)
                    || (!projections.is_empty() && Self::mentions(value, &binding.name));
                (writes.contains(&binding.name), reachable)
            }
        };
        written || (reachable && self.runs_code(value))
    }

    /// True when computing `value` runs code of the program: a call, or a
    /// lambda that an intrinsic calls.
    pub(super) fn runs_code(&self, value: &Expr) -> bool {
        let mut runs = false;
        visit_expr_tree(value, &mut |expr| {
            runs |= match &expr.kind {
                ExprKind::Call { args, .. } => {
                    let cast = self.sema.type_casts.contains(&(expr as *const Expr as usize)) && args.len() == 1;
                    !cast
                }
                ExprKind::Lambda { .. } | ExprKind::Assign { .. } => true,
                _ => false,
            };
        });
        runs
    }

    /// True when `expr` names the binding `name`.
    fn mentions(expr: &Expr, name: &str) -> bool {
        let mut found = matches!(&expr.kind, ExprKind::Name(found) if found == name)
            || matches!(&expr.kind, ExprKind::Qualified(path) if path.segments.first().is_some_and(|first| first == name));
        for_each_child(expr, |child| found |= Self::mentions(child, name));
        found
    }
}
