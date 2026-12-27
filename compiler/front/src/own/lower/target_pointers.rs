//! The pointer a store writes through is read before the value runs.
//!
//! The location of a store's target is evaluated first, then its value
//! (chapter 4 section 3). A target behind a raw pointer (`*p`, `p.s`, `h.p.s`)
//! names its storage by the pointer's value, so a pointer that the value may
//! change is read into a temporary first; otherwise the store would reach
//! whatever the pointer names after the value ran. A pointer that nothing can
//! change keeps its spelling.

use super::*;
use crate::own::sequencing::{for_each_child, ConstructWrites, OperandClass};

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// The place of a store's target, with the last pointer on its path read
    /// now when `value` may change it.
    pub(in crate::own) fn settled_target_place(&mut self, target: &PlaceTarget, value: &'a Expr) -> Place {
        let place = self.target_place(target);
        match self.changeable_pointer(target, value) {
            Some((steps, pointer)) => self.behind_temporary(place, steps, &pointer),
            None => place,
        }
    }

    /// `place`, reached through a temporary that holds what `pointer`, its
    /// first `steps` selections, reads now.
    fn behind_temporary(&mut self, place: Place, steps: usize, pointer: &PlaceTarget) -> Place {
        let pointer = self.target_place(pointer);
        let ty = pointer.ty.clone();
        let ValueKind::Temp(temp) = self.materialize_value_type(Value::place(pointer), ty).kind else {
            return place;
        };
        Place { base: ir::PlaceBase::Temp(temp), projections: place.projections[steps..].to_vec(), ty: place.ty }
    }

    /// `element`, the lowered form of `target`, with the last pointer on its
    /// path read now when `value` may change it.
    pub(in crate::own) fn settled_target_element(&mut self, element: Value, target: &Expr, value: &'a Expr) -> Value {
        match self.place_target(target) {
            Some(place) => match self.changeable_pointer(&place, value) {
                Some((steps, pointer)) => self.pin_last_pointer(element, Some((steps, &pointer))),
                None => element,
            },
            // The path starts at a dereference, which code of the program may
            // reach.
            None if self.classify_operand(value, &ConstructWrites::of(&[value])) == OperandClass::Effect => {
                self.pin_last_pointer(element, None)
            }
            None => element,
        }
    }

    /// Reads the last pointer that `value` selects through into a temporary.
    /// `pointer` names it when the whole path is one of a binding.
    fn pin_last_pointer(&mut self, value: Value, pointer: Option<(usize, &PlaceTarget)>) -> Value {
        let ty = value.ty.clone();
        let kind = match value.kind {
            ValueKind::Member { base, name } => ValueKind::Member { base: Box::new(self.pin_pointer_base(*base, pointer)), name },
            ValueKind::Index { base, index } => ValueKind::Index { base: Box::new(self.pin_pointer_base(*base, pointer)), index },
            ValueKind::Place(place) => match pointer {
                Some((steps, pointer)) if steps < place.projections.len() => ValueKind::Place(self.behind_temporary(place, steps, pointer)),
                _ => ValueKind::Place(place),
            },
            other => other,
        };
        Value::new(ty, kind)
    }

    /// The base of one selection: read now when it is a pointer.
    fn pin_pointer_base(&mut self, base: Value, pointer: Option<(usize, &PlaceTarget)>) -> Value {
        if !matches!(base.ty.kind, TyKind::Raw(_)) {
            self.pin_last_pointer(base, pointer)
        } else if matches!(base.kind, ValueKind::Temp(_)) {
            base
        } else {
            let ty = base.ty.clone();
            self.materialize_value_type(base, ty)
        }
    }

    /// The last pointer on the path of `target`, with the number of selections
    /// before it, when `value` may change it.
    fn changeable_pointer(&self, target: &PlaceTarget, value: &Expr) -> Option<(usize, PlaceTarget)> {
        let (PlaceTarget::Local(_, projections) | PlaceTarget::Global(_, projections)) = target;
        let (steps, pointer) = (0..projections.len())
            .rev()
            .map(|steps| (steps, Self::prefix(target, steps)))
            .find(|(_, pointer)| matches!(self.target_place(pointer).ty.kind, TyKind::Raw(_)))?;
        let writes = ConstructWrites::of(&[value]);
        let runs = self.classify_operand(value, &writes) == OperandClass::Effect;
        (runs && self.pointer_may_change(&pointer, value, &writes)).then_some((steps, pointer))
    }

    /// `pointer`, the lowered form of `expr`, read now when `value` may change
    /// what it reads.
    pub(in crate::own) fn settled_target_pointer(&mut self, pointer: Value, expr: &Expr, value: &'a Expr) -> Value {
        if matches!(pointer.kind, ValueKind::Temp(_)) {
            return pointer;
        }
        let writes = ConstructWrites::of(&[value]);
        if self.classify_operand(value, &writes) == OperandClass::Effect && self.reads_changeable(expr, value, &writes) {
            let ty = pointer.ty.clone();
            self.materialize_value_type(pointer, ty)
        } else {
            pointer
        }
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
            return true;
        }
        let mut changeable = false;
        for_each_child(expr, |child| changeable |= self.reads_changeable(child, value, writes));
        changeable
    }

    /// True when `value`, which runs code, may change the storage of `place`:
    /// a module's variable, storage that a pointer or a capture reaches, or a
    /// variable that the value itself writes or lends.
    fn pointer_may_change(&self, place: &PlaceTarget, value: &Expr, writes: &ConstructWrites) -> bool {
        let through_raw = |steps: usize| {
            (0..steps).any(|steps| matches!(self.target_place(&Self::prefix(place, steps)).ty.kind, TyKind::Raw(_)))
        };
        match place {
            PlaceTarget::Global(id, projections) => {
                let fixed = self.program.globals.get(id).is_some_and(|global| global.is_const);
                !fixed || through_raw(projections.len())
            }
            PlaceTarget::Local(id, projections) => {
                let binding = &self.bindings[*id];
                binding.base.is_some()
                    || through_raw(projections.len())
                    || self.address_taken.contains(&binding.name)
                    || writes.contains(&binding.name)
                    || (!projections.is_empty() && Self::mentions(value, &binding.name))
            }
        }
    }

    /// True when `expr` names the binding `name`.
    fn mentions(expr: &Expr, name: &str) -> bool {
        let mut found = matches!(&expr.kind, ExprKind::Name(found) if found == name)
            || matches!(&expr.kind, ExprKind::Qualified(path) if path.segments.first().is_some_and(|first| first == name));
        for_each_child(expr, |child| found |= Self::mentions(child, name));
        found
    }
}
