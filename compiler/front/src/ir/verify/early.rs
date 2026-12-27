//! Old values released before the new value is computed.
//!
//! A store may release what its destination holds first only when computing the
//! new value cannot read it: afterwards the destination is empty, and the
//! value would be made from nothing. A value can read the destination by name,
//! through a pointer or a view it holds, or in a function that reaches the
//! storage through a pointer of the module. The planner decides whether it
//! saves, stages or releases first; this is the same question answered from
//! the graph.

use super::changes::{may_overlap, parts_of, place_of};
use super::sites::SiteRun;
use super::{Invariant, Violation};
use crate::ir::actions::Operation;
use crate::ir::concrete::{value_children, Position};
use crate::ir::{Place, Statement, Value, ValueKind};
use crate::types::{Ty, TyKind};

/// Where a store writes.
struct Destination {
    /// The place, unless only a pointer value names the storage.
    place: Option<Place>,
    /// Some variable whose address was taken may be the same storage.
    behind_pointer: bool,
    /// A raw pointer elsewhere may name the storage.
    escapes: bool,
    /// A view of the storage can exist.
    views: bool,
}

impl SiteRun<'_, '_> {
    /// Refuses a plan that empties the statement's destination before a value
    /// that may read it.
    pub(super) fn check_early_release(&self, ops: &[Operation]) -> Result<(), Violation> {
        let Position::Statement(index) = self.root.position else {
            return Ok(());
        };
        let early = ops
            .iter()
            .take_while(|op| !matches!(op, Operation::Stage { .. } | Operation::Store { .. }))
            .any(|op| matches!(op, Operation::Release { .. }));
        if !early {
            return Ok(());
        }
        let (destination, value) = match &self.checker.graph.blocks[self.root.block].statements[index].statement {
            Statement::Assign { target, value } => (self.destination(Some(target.clone()), &target.ty), value),
            Statement::StorePointer { pointer, value } => (self.destination(crate::ir::stored_place(pointer), &value.ty), value),
            _ => return Ok(()),
        };
        if self.may_read(value, &destination) {
            return Err(self.violation(Invariant::ReadAfterMove));
        }
        Ok(())
    }

    fn destination(&self, place: Option<Place>, ty: &Ty) -> Destination {
        let ty = place.as_ref().map_or_else(|| self.checker.slots.substitute(ty), |place| self.checker.slots.place_type(place));
        Destination {
            behind_pointer: place.as_ref().is_none_or(|place| self.follows_pointer(place)),
            escapes: place.as_ref().is_none_or(|place| self.checker.escapes(place)),
            views: self.checker.types.viewable(&ty),
            place,
        }
    }

    /// True when computing `value` may read the storage of `destination`.
    fn may_read(&self, value: &Value, destination: &Destination) -> bool {
        let reachable = destination.behind_pointer || destination.escapes;
        if reachable && self.checker.reaches_by_module(value) {
            return true;
        }
        self.part_may_read(value, destination)
    }

    fn part_may_read(&self, value: &Value, destination: &Destination) -> bool {
        if let Some(place) = place_of(value) {
            let named = destination.place.as_ref().is_some_and(|target| may_overlap(&place, target));
            let aliased = destination.behind_pointer && self.checker.escapes(&place);
            let ty = self.checker.slots.value_type(value);
            let through = (destination.behind_pointer || destination.escapes) && self.follows_pointer(&place);
            // A pointer, a view or a value that holds one.
            let held = self.checker.types.reaches_storage(&ty, destination.views);
            if named || aliased || through || held {
                return true;
            }
            // Only an index is computed besides the place.
            return parts_of(value).into_iter().skip(1).any(|part| self.part_may_read(part, destination));
        }
        match &value.kind {
            ValueKind::Temp(_) => {
                let ty = self.checker.slots.value_type(value);
                self.checker.types.reaches_storage(&ty, destination.views)
            }
            _ => value_children(value).into_iter().any(|child| self.part_may_read(child, destination)),
        }
    }

    /// True when `place` lies behind a raw pointer (`p.s` with `p: raw P`).
    fn follows_pointer(&self, place: &Place) -> bool {
        (0..place.projections.len()).any(|steps| {
            let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
            matches!(self.checker.slots.place_type(&before).kind, TyKind::Raw(_))
        })
    }
}
