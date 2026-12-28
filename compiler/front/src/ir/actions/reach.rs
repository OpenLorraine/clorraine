//! What else reaches the storage of a store.
//!
//! A store releases what its destination held. The value may read that
//! storage, or change it, under another name: through a raw pointer that the
//! body holds, that a callee gets, or that a module-level binding holds, or
//! through a writable view. The questions here decide whether the old value is
//! released before the value is computed, and whether it is read again after.
//! They answer yes when the storage may be the same: a needless yes costs a
//! copy of the value's own words, a wrong no loses a value or releases it
//! twice.

use super::analysis::{value_moves_pointee, value_names_storage, value_reads_with};
use super::Planner;
use crate::ir::concrete::{value_children, OperandSite, Position};
use crate::ir::{Place, PlaceBase, Value, ValueKind};
use crate::ops::{Mode, UnaryOp};
use crate::types::{Ty, TyKind};

impl Planner<'_, '_, '_> {
    /// True when `place` lies behind a raw pointer or a slice (`p.s` with
    /// `p: raw P`), so that a variable whose address or slice was taken may be
    /// the same storage.
    pub(super) fn behind_pointer(&self, place: &Place) -> bool {
        (0..place.projections.len()).any(|steps| {
            let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
            let ty = self.place_type(&before);
            matches!(ty.kind, TyKind::Raw(_)) || ty.is_slice()
        })
    }

    /// True when something other than the name of `place` may reach its
    /// storage: it is a module's, it lies behind a pointer, the body takes its
    /// address or a slice of it, or it belongs to a caller, to the function a
    /// lambda captured it from, or to the array of an element loop, which may
    /// have done so.
    pub(super) fn exposed(&self, place: &Place) -> bool {
        let shared = match &place.base {
            PlaceBase::Global(_) | PlaceBase::EnvField { .. } | PlaceBase::DerefTemp { .. } => true,
            PlaceBase::Param(name) => self.graph.params.iter().any(|param| &param.name == name && param.mode == Mode::Borrow),
            PlaceBase::Local(_) | PlaceBase::Temp(_) => false,
        };
        shared || self.shared_roots.contains(&place.base) || self.behind_pointer(place)
    }

    /// True when computing `value` may read the storage of `destination`
    /// through a pointer: one it follows, or one that a function it calls gets
    /// or finds in a module-level binding.
    pub(super) fn may_read_exposed(&self, value: &Value, destination: Option<&Place>) -> bool {
        destination.is_none_or(|place| self.exposed(place))
            && (self.follows_pointer(value) || self.hands_out_pointer(value) || self.calls_with_module_pointer(value))
    }

    /// True when computing `value` may change the storage of `destination`
    /// before the value is stored. Nothing names the storage when
    /// `destination` is `None`.
    pub(super) fn may_modify_stored(&self, value: &Value, destination: Option<&Place>) -> bool {
        let named = destination.is_some_and(|place| self.modifies_by_name(value, place));
        let exposed = destination.is_none_or(|place| self.exposed(place));
        let unnamed = destination.is_none_or(|place| self.behind_pointer(place));
        named
            || self.lends_writable_view(value)
            || (exposed && (self.hands_out_pointer(value) || self.calls_with_module_pointer(value) || self.moves_through_pointer(value)))
            || (unnamed && self.lends_writably(value))
    }

    /// True when computing `value` lends the destination writably by its name,
    /// or moves a part of it.
    fn modifies_by_name(&self, value: &Value, destination: &Place) -> bool {
        let facts = crate::ir::ModifyFacts {
            owns: &|value| self.owns(&self.value_type(value)),
            modes: &|call| crate::ir::call_modes(self.types, Some(self.loaded), self.graph, call),
            writable_captures: &|site| crate::ir::writable_captures(self.closures, site),
        };
        crate::ir::arm_may_modify(value, destination, &facts)
    }

    /// True when computing `value` reads through a raw pointer (`p.s`,
    /// `k.p.s`, `*p`).
    pub(super) fn follows_pointer(&self, value: &Value) -> bool {
        value_moves_pointee(value) || value_reads_with(value, &|place| self.behind_pointer(place), &|_| false)
    }

    /// True when some call in `value` satisfies `found`, given its arguments
    /// with their modes.
    fn some_call(&self, value: &Value, found: &dyn Fn(&Value, Option<Mode>) -> bool) -> bool {
        let here = match &value.kind {
            ValueKind::Call { args, receiver, .. } => {
                let modes = crate::ir::call_modes(self.types, Some(self.loaded), self.graph, value).unwrap_or_default();
                receiver.as_deref().is_some_and(|receiver| found(receiver, None))
                    || args.iter().enumerate().any(|(index, arg)| found(arg, modes.get(index).copied()))
            }
            _ => false,
        };
        here || value_children(value).into_iter().any(|child| self.some_call(child, found))
    }

    /// True when computing `value` gives a function a raw pointer, by itself or
    /// in a struct or an array, or a closure, which may have captured one, or
    /// calls a closure that the body got.
    fn hands_out_pointer(&self, value: &Value) -> bool {
        self.calls_a_closure(value)
            || self.some_call(value, &|arg, _| {
                let ty = self.value_type(arg);
                matches!(ty.kind, TyKind::Closure(_)) || self.types.can_hold_pointer(&ty)
            })
    }

    /// True when computing `value` calls a parameter or a local that is a
    /// closure.
    fn calls_a_closure(&self, value: &Value) -> bool {
        let closure = |name: &str| {
            let param = self.graph.params.iter().find(|param| param.name == name).map(|param| &param.ty);
            let local = self.graph.locals.iter().find(|local| local.name == name).map(|local| &local.ty);
            param.or(local).is_some_and(|ty| matches!(self.slots.substitute(ty).kind, TyKind::Closure(_)))
        };
        matches!(&value.kind, ValueKind::Call { callee, .. } if closure(callee))
            || value_children(value).into_iter().any(|child| self.calls_a_closure(child))
    }

    /// True when computing `value` lends anything writably.
    fn lends_writably(&self, value: &Value) -> bool {
        self.some_call(value, &|_, mode| mode == Some(Mode::Borrow))
    }

    /// True when computing `value` lends a slice whose owned elements the callee
    /// may replace: they belong to an array that has a name of its own.
    fn lends_writable_view(&self, value: &Value) -> bool {
        self.some_call(value, &|arg, mode| {
            matches!(mode, Some(Mode::Borrow | Mode::Take)) && self.reaches_owners(&self.value_type(arg))
        })
    }

    /// True when a value of `ty` is or holds a slice of elements that own.
    fn reaches_owners(&self, ty: &Ty) -> bool {
        match &ty.kind {
            TyKind::Array { element, .. } if ty.is_slice() => self.owns(element),
            TyKind::Array { element, .. } => self.reaches_owners(element),
            TyKind::Struct(..) => self.types.can_hold_view(ty),
            _ => false,
        }
    }

    /// True when a literal in `value` reads the storage of `destination`
    /// through a pointer, a slice or a view: its elements are stored one by one,
    /// so a later one would read what an earlier one wrote. The first value of a
    /// local has nothing to read.
    pub(super) fn literal_reads_through(&self, site: &OperandSite, destination: Option<&Place>, value: &Value) -> bool {
        if !matches!(value.kind, ValueKind::ArrayLit { .. } | ValueKind::StructLit { .. } | ValueKind::Conditional { .. }) {
            return false;
        }
        let first = destination.is_some_and(|place| self.first_value(site, place));
        // No slice can name a lent array or one of the module beside the name
        // that is stored to here; a pointer can.
        let shared = destination.is_none_or(|place| match &place.base {
            PlaceBase::Param(_) | PlaceBase::Global(_) => {
                self.shared_roots.contains(&place.base) || self.behind_pointer(place) || self.reads_through(value, false)
            }
            _ => self.exposed(place),
        });
        let behind = destination.is_none_or(|place| self.behind_pointer(place));
        let listed = destination.is_some_and(|place| self.reads_the_array_of(value, place));
        !first
            && (listed
                || (shared && self.reads_through(value, true))
                || (behind && value_reads_with(value, &|place| self.exposed(place), &|_| false)))
    }

    /// True when `destination` is the element that a loop names, or a part of
    /// it, and `value` reads an element of an array that may be the one the loop
    /// runs over.
    fn reads_the_array_of(&self, value: &Value, destination: &Place) -> bool {
        let PlaceBase::DerefTemp { ty: element, .. } = &destination.base else {
            return false;
        };
        let element = self.slots.substitute(element);
        value_reads_with(
            value,
            &|place| {
                let root = Place { base: place.base.clone(), projections: Vec::new(), ty: Ty::unknown() };
                !matches!(place.base, PlaceBase::Temp(_)) && Self::lists(&self.place_type(&root), &element)
            },
            &|_| false,
        )
    }

    /// True when an array of type `ty` can have an element of type `element` at
    /// some depth.
    fn lists(ty: &Ty, element: &Ty) -> bool {
        if !matches!(ty.kind, TyKind::Array { .. }) {
            return false;
        }
        let inner = ty.iterated_element();
        inner == *element || matches!(inner.kind, TyKind::Struct(..)) || Self::lists(&inner, element)
    }

    /// True when the statement at `site` gives the local `place` its first
    /// value.
    pub(super) fn first_value(&self, site: &OperandSite, place: &Place) -> bool {
        let (PlaceBase::Local(name), Position::Statement(index)) = (&place.base, site.position) else {
            return false;
        };
        crate::ir::origins::of(self.graph).initializes(name, site.block, index)
    }

    /// True when computing `value` reads an element or a field through a
    /// pointer, or through a view or a slice when `views` counts them.
    pub(super) fn reads_through(&self, value: &Value, views: bool) -> bool {
        let reference = |ty: &Ty| matches!(ty.kind, TyKind::Raw(_)) || (views && crate::types::is_view(ty));
        let here = match &value.kind {
            ValueKind::Index { base, .. } | ValueKind::Member { base, .. } => reference(&self.value_type(base)),
            ValueKind::Unary { op: UnaryOp::Deref, .. } => true,
            ValueKind::Place(place) => (0..place.projections.len()).any(|steps| {
                let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
                reference(&self.place_type(&before))
            }),
            _ => false,
        };
        here || value_children(value).into_iter().any(|child| self.reads_through(child, views))
    }

    /// True when computing `value` runs a function of the program while some
    /// module-level binding can hold a pointer.
    pub(super) fn calls_with_module_pointer(&self, value: &Value) -> bool {
        fn calls(planner: &Planner<'_, '_, '_>, value: &Value) -> bool {
            let runs = matches!(&value.kind, ValueKind::Call { callee, .. }
                if (!callee.starts_with("$cl_") || callee == "$cl_closure_call__")
                    && !crate::ir::concrete::names_ffi(planner.loaded, planner.graph.module.as_str(), callee));
            runs || value_children(value).into_iter().any(|child| calls(planner, child))
        }
        calls(self, value) && self.types.a_module_holds_pointers()
    }

    /// True when computing `value` empties storage it reads through a raw
    /// pointer, which may be part of the destination.
    fn moves_through_pointer(&self, value: &Value) -> bool {
        if value_names_storage(value) {
            return self.follows_pointer(value) && self.owns(&self.value_type(value));
        }
        value_children(value).into_iter().any(|child| self.moves_through_pointer(child))
    }
}

/// The roots of the storage that something other than its name may reach: the
/// body takes its address or a slice of it.
pub(super) fn shared_roots(graph: &crate::ir::Function) -> Vec<PlaceBase> {
    let mut roots = crate::ir::concrete::address_taken_roots(graph);
    crate::ir::concrete::for_each_operand(graph, |_, value| {
        if let ValueKind::SliceView { source, .. } = &value.kind {
            if let Some(base) = super::analysis::root_base(source) {
                if !roots.contains(&base) {
                    roots.push(base);
                }
            }
        }
    });
    roots
}
