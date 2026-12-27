//! What else may reach the storage of a store, as the verifier derives it.
//!
//! The planner decides on its own whether the old value of a destination is
//! released before the value is computed, saved again after a call, or compared
//! with the source. The verifier answers the same questions from the graph, so
//! a gap in the planner's answer is reported instead of repeated.

use super::changes::function_modes;
use super::flow::Checker;
use crate::ir::concrete::value_children;
use crate::ir::{Place, PlaceBase, Value, ValueKind};
use crate::ops::Mode;
use crate::types::{Ty, TyKind};

impl Checker<'_> {
    /// True when `place` lies behind a raw pointer (`p.s` with `p: raw P`).
    pub(super) fn follows_pointer(&self, place: &Place) -> bool {
        (0..place.projections.len()).any(|steps| {
            let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
            matches!(self.slots.place_type(&before).kind, TyKind::Raw(_))
        })
    }

    /// True when a pointer or a view may name the storage of `place`: it is
    /// not the frame's own, or the body hands out its address or a slice.
    pub(super) fn escapes(&self, place: &Place) -> bool {
        match &place.base {
            PlaceBase::Global(_) | PlaceBase::EnvField { .. } | PlaceBase::DerefTemp { .. } => return true,
            PlaceBase::Param(name) if self.graph.params.iter().any(|param| param.name == *name && param.mode == Mode::Borrow) => return true,
            _ => {}
        }
        self.root_escapes(place) || self.follows_pointer(place)
    }

    /// True when computing `value` may change the storage of a store before
    /// the value arrives there. `destination` is `None` for a store that names
    /// no place of the body.
    pub(super) fn may_change(&self, value: &Value, destination: Option<&Place>) -> bool {
        let Some(place) = destination else {
            return self.calls_reach_pointers(value) || self.lends(value, &|_| true);
        };
        self.changes(value, place)
            || self.lends(value, &|ty| self.types.can_hold_view(ty))
            || (self.escapes(place) && self.calls_reach_pointers(value))
            || (self.follows_pointer(place) && self.lends(value, &|_| true))
    }

    /// True when computing `value` calls a function that can follow a pointer:
    /// one it gets, by itself, in a struct or an array, or in a closure, or one
    /// that a module-level binding holds.
    pub(super) fn calls_reach_pointers(&self, value: &Value) -> bool {
        self.any_call(value, &|callee, args| {
            let handed = args.iter().any(|(arg, _)| {
                let ty = self.slots.value_type(arg);
                matches!(ty.kind, TyKind::Closure(_)) || self.types.can_hold_pointer(&ty)
            });
            handed || (self.runs_program_code(callee) && self.types.a_module_holds_pointers())
        })
    }

    /// True when computing `value` hands a function something of a type that
    /// `matches` accepts, for the function to write or to keep.
    fn lends(&self, value: &Value, matches: &dyn Fn(&Ty) -> bool) -> bool {
        self.any_call(value, &|_, args| {
            args.iter().any(|(arg, mode)| match mode {
                Some(Mode::Borrow) => matches(&self.slots.value_type(arg)),
                Some(Mode::Take) => self.types.can_hold_view(&self.slots.value_type(arg)),
                _ => false,
            })
        })
    }

    /// True when some call in `value` satisfies `found`, given its callee and
    /// its arguments with their modes.
    fn any_call(&self, value: &Value, found: &dyn Fn(&str, &[(&Value, Option<Mode>)]) -> bool) -> bool {
        let here = match &value.kind {
            ValueKind::Call { callee, args, receiver, .. } if !callee.starts_with("$cl_closure__") => {
                let modes = match (receiver.as_deref(), args.first()) {
                    (Some(callable), _) => function_modes(callable),
                    (None, Some(callable)) if callee == "$cl_closure_call__" => {
                        std::iter::once(Mode::None).chain(function_modes(callable)).collect()
                    }
                    _ => self.recorded_modes(callee, args.len()),
                };
                let mut handed: Vec<(&Value, Option<Mode>)> =
                    args.iter().enumerate().map(|(index, arg)| (arg, modes.get(index).copied())).collect();
                handed.extend(receiver.as_deref().map(|receiver| (receiver, None)));
                found(callee, &handed)
            }
            _ => false,
        };
        here || value_children(value).into_iter().any(|child| self.any_call(child, found))
    }

    /// True for a callee that is neither built in nor an `ffi` function.
    fn runs_program_code(&self, callee: &str) -> bool {
        let foreign = crate::ir::origins::of(self.graph).calls.iter().any(|call| call.callee == callee && call.ffi);
        !foreign && (!callee.starts_with("$cl_") || callee == "$cl_closure_call__")
    }
}
