//! Stores whose value and destination may be the same storage.
//!
//! A store may release what its destination holds before the value is computed
//! only when computing the value cannot read it: afterwards the destination is
//! empty, and the value would be made from nothing. And a store that moves a
//! place into its destination empties the place, unless the two are the same
//! storage: a plan that empties a source which may be the destination without
//! comparing the addresses first loses the value.

use super::changes::{may_overlap, parts_of, place_of};
use super::sites::SiteRun;
use super::{Invariant, Violation};
use crate::ir::actions::{Operation, Target};
use crate::ir::concrete::{value_children, OperandSite, Position};
use crate::ir::{Place, PlaceBase, Statement, Value, ValueKind};
use crate::ops::UnaryOp;

/// Where a store writes.
struct Destination {
    /// The place, unless only a pointer value names the storage.
    place: Option<Place>,
    /// A variable whose address was taken may be the same storage.
    behind_pointer: bool,
    /// A pointer elsewhere may name the storage.
    escapes: bool,
    /// The storage is an element that a loop names, so its array may be read
    /// by another name.
    element: bool,
    /// A view of the storage can exist.
    views: bool,
}

impl SiteRun<'_, '_> {
    /// Checks the operations of a statement that stores a value.
    pub(super) fn check_store_order(&self, ops: &[Operation]) -> Result<(), Violation> {
        let Position::Statement(index) = self.root.position else {
            return Ok(());
        };
        let source_ty;
        let source;
        let (place, value) = match &self.checker.graph.blocks[self.root.block].statements[index].statement {
            Statement::Assign { target, value } => (Some(target.clone()), value),
            Statement::StorePointer { pointer, value } => (crate::ir::stored_place(pointer), value),
            Statement::Move { target, source: moved } => {
                source_ty = self.checker.slots.place_type(moved);
                source = Value::new(source_ty, ValueKind::Place(moved.clone()));
                (Some(target.clone()), &source)
            }
            _ => return Ok(()),
        };
        let destination = self.destination(place, value);
        let early = ops
            .iter()
            .take_while(|op| !matches!(op, Operation::Stage { .. } | Operation::Store { .. }))
            .any(|op| matches!(op, Operation::Release { .. }));
        if early && self.may_read(value, &destination) {
            return Err(self.violation(Invariant::ReadAfterMove));
        }
        self.check_same_storage(value, &destination, ops)
    }

    /// Checks an arm that a store of a whole conditional moves in.
    pub(super) fn check_arm_storage(&self, conditional: &OperandSite, arm: &Value, ops: &[Operation]) -> Result<(), Violation> {
        let Position::Statement(index) = self.root.position else {
            return Ok(());
        };
        let place = match &self.checker.graph.blocks[self.root.block].statements[index].statement {
            Statement::Assign { target, .. } if conditional.path == [0] => Some(target.clone()),
            Statement::StorePointer { pointer, .. } if conditional.path == [1] => crate::ir::stored_place(pointer),
            _ => return Ok(()),
        };
        self.check_same_storage(arm, &self.destination(place, arm), ops)
    }

    /// Refuses a plan that stores `value`, which names storage, and empties it
    /// without a comparison when it may be the destination under another name.
    fn check_same_storage(&self, value: &Value, destination: &Destination, ops: &[Operation]) -> Result<(), Violation> {
        let emptied = ops.iter().position(|op| matches!(op, Operation::Clear { target } if !matches!(target, Target::Saved(_))));
        let compared = ops.iter().position(|op| matches!(op, Operation::CompareAddresses { .. }));
        let stored = ops.iter().any(|op| matches!(op, Operation::Store { .. }));
        let (Some(emptied), true) = (emptied, stored) else {
            return Ok(());
        };
        if compared.is_some_and(|compared| compared < emptied) {
            return Ok(());
        }
        let same = match (&destination.place, place_of(value)) {
            (_, Some(source)) if matches!(source.base, PlaceBase::Temp(_)) && !self.checker.follows_pointer(&source) => false,
            (Some(target), Some(source)) => {
                let spelled = target.base == source.base && target.projections == source.projections;
                !spelled
                    && (destination.behind_pointer && self.checker.escapes(&source)
                        || destination.escapes && self.checker.follows_pointer(&source))
            }
            (None, Some(source)) => self.checker.escapes(&source),
            (_, None) => destination.escapes && matches!(value.kind, ValueKind::Unary { op: UnaryOp::Deref, .. }),
        };
        if same {
            Err(self.violation(Invariant::InvalidMove))
        } else {
            Ok(())
        }
    }

    fn destination(&self, place: Option<Place>, value: &Value) -> Destination {
        let ty = place.as_ref().map_or_else(|| self.checker.slots.value_type(value), |place| self.checker.slots.place_type(place));
        Destination {
            behind_pointer: place.as_ref().is_none_or(|place| self.checker.follows_pointer(place)),
            escapes: place.as_ref().is_none_or(|place| self.checker.escapes(place)),
            element: place.as_ref().is_some_and(|place| matches!(place.base, PlaceBase::DerefTemp { .. })),
            views: self.checker.types.viewable(&ty),
            place,
        }
    }

    /// True when computing `value` may read the storage of `destination`.
    fn may_read(&self, value: &Value, destination: &Destination) -> bool {
        (destination.escapes && self.checker.calls_reach_pointers(value)) || self.part_may_read(value, destination, true)
    }

    /// [`Self::may_read`] without the calls. A part that is only moved into the
    /// destination (`whole`) is not read through: a view or a pointer in it
    /// goes along.
    fn part_may_read(&self, value: &Value, destination: &Destination, whole: bool) -> bool {
        let reaches = |value: &Value| {
            !whole && self.checker.types.reaches_storage(&self.checker.slots.value_type(value), destination.views)
        };
        if let Some(place) = place_of(value) {
            let named = destination.place.as_ref().is_some_and(|target| may_overlap(&place, target));
            let ty = self.checker.slots.value_type(value);
            let holds = super::recipes::owns(self.checker.types, &ty);
            // An element cannot move out of its array, so one that is moved in
            // comes from somewhere else.
            let listed = !whole && destination.element && holds && !matches!(place.base, PlaceBase::Temp(_));
            let aliased = destination.behind_pointer && self.checker.escapes(&place);
            let through = destination.escapes && self.checker.follows_pointer(&place);
            // Only an index is computed besides the place.
            return named
                || listed
                || aliased
                || through
                || reaches(value)
                || parts_of(value).into_iter().skip(1).any(|part| self.part_may_read(part, destination, false));
        }
        match &value.kind {
            ValueKind::Temp(_) => reaches(value),
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                value_children(value).into_iter().any(|child| self.part_may_read(child, destination, whole))
            }
            _ => value_children(value).into_iter().any(|child| self.part_may_read(child, destination, false)),
        }
    }
}
