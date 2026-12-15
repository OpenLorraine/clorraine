//! What each planned operation does to the storage it addresses.
//!
//! A release empties live storage and may not release a value another owner
//! holds or one it handed over; an emptying may only follow a transfer the
//! statement performs; a store may not replace a live value and fills its
//! storage with a value the destination owns, lends or will hand to its
//! consumer. Each of these is checked against what the graph says the
//! statement does, never against the plan's own claims.

use super::flow::{projected_place, Checker};
use super::recipes::{owns, same_type, Coverage};
use super::sites::SiteRun;
use super::state::{Key, Places, Root, ADOPTED, LENT, LIVE, MOVED, RELEASED, STALE, TRANSFERRED, ZERO};
use super::{Invariant, Violation};
use crate::ir::actions::{Operation, RecipeId, Target};
use crate::ir::concrete::{value_children, OperandSite, Position};
use crate::ir::{Place, PlaceBase, Statement, Terminator, Value, ValueKind};
use crate::types::Ty;

impl Checker<'_> {
    /// True when an operation's storage is a fixed array.
    pub(super) fn fixed_array_target(&self, target: &Target) -> bool {
        let ty = match target {
            Target::Place(place) => self.slots.place_type(place),
            Target::Temp(temp) => self.body.temp_types().get(*temp as usize).cloned().unwrap_or_else(Ty::unknown),
            Target::Saved(_) => return false,
            Target::Pointee(site) if site.position == Position::Terminator && site.path.is_empty() => {
                self.body.return_type().clone()
            }
            Target::Pointee(site) => match self.built_key(site) {
                Some(_) => self.target_type(&[], target).unwrap_or_else(Ty::unknown),
                None => return false,
            },
        };
        ty.is_fixed_array()
    }

    /// The concrete type of an operation's tracked storage, when it is known.
    pub(super) fn target_type(&self, path: &[u32], target: &Target) -> Option<Ty> {
        match target {
            Target::Place(place) => Some(self.slots.place_type(place)),
            Target::Temp(temp) => self.body.temp_types().get(*temp as usize).cloned(),
            Target::Pointee(site) if site.position == Position::Terminator && site.path.is_empty() && path.is_empty() => {
                Some(self.body.return_type().clone())
            }
            Target::Pointee(site) => {
                let value = self.value_at(site.block, site.position, &site.path)?;
                match &value.kind {
                    ValueKind::Unary { op: crate::ast::UnaryOp::AddressOf, operand } => {
                        projected_place(operand).map(|place| self.slots.place_type(&place))
                    }
                    // Built storage has the type of the literal or field
                    // stored there.
                    _ if self.built_key(site).is_some() => Some(self.slots.value_type(value)),
                    _ => None,
                }
            }
            Target::Saved(_) => None,
        }
    }
}

/// Every place a value reads, consumes or fills, temporaries included.
fn read_places(value: &Value, out: &mut Vec<Place>) {
    if let Some(place) = projected_place(value) {
        out.push(place);
    }
    if let ValueKind::Materialize { move_outs, .. } = &value.kind {
        out.extend(move_outs.iter().cloned());
    }
    for child in value_children(value) {
        read_places(child, out);
    }
}

/// True when `key` is a field of storage the site already stored as a
/// whole: a value built field by field after its store, whose fields are
/// still empty.
fn under_construction(stored: &[Key], key: &Key) -> bool {
    stored
        .iter()
        .any(|whole| whole.root == key.root && key.fields.len() > whole.fields.len() && key.fields.starts_with(&whole.fields))
}

/// True when two keys name overlapping storage.
fn overlaps(one: &Key, two: &Key) -> bool {
    one.root == two.root && (one.fields.starts_with(&two.fields) || two.fields.starts_with(&one.fields))
}

/// How a site's store treats the value it stores.
#[derive(Default)]
pub(super) struct Fill {
    /// The consumer adopts the value, so a refill does not release the
    /// previous one, and the stored value is the consumer's.
    adopting: bool,
    /// The destination is an order-pin snapshot of a lent read: it names a
    /// value its place still owns.
    snapshot: bool,
    /// The owned place the stored value is, read whole: a copy of another
    /// owner's value stays that owner's.
    source: Option<Key>,
    /// Every owned place the stored value moves: the value itself, and the
    /// fields and elements of a literal, at any depth. Each holds its bits
    /// until the plan or a later move-out empties it.
    moved: Vec<Key>,
    /// The adopted temporaries the stored value reads: storing them hands
    /// them to the destination.
    consumes: Vec<Key>,
}

/// The key of a save or staging slot of the site at `path`; two sites of
/// one statement never share a slot.
pub(super) fn saved(path: &[u32], slot: u32) -> Key {
    Key::root(Root::Saved(path.to_vec(), slot))
}

/// One planned operation with the operations that follow it in its list.
pub(super) struct Step<'o> {
    pub(super) op: &'o Operation,
    pub(super) later: &'o [Operation],
}

impl SiteRun<'_, '_> {
    /// What the site's store of its value does with ownership.
    pub(super) fn fill(&self, path: &[u32]) -> Fill {
        let checker = self.checker;
        let graph = checker.graph;
        let (adopting, target, value) = if path.is_empty() {
            match self.root.position {
                Position::Statement(index) => match &graph.blocks[self.root.block].statements[index].statement {
                    Statement::Adopt { target, value } => (true, Some(target.clone()), Some(value)),
                    Statement::Assign { target, value } => (false, Some(target.clone()), Some(value)),
                    Statement::StorePointer { value, .. } => (false, None, Some(value)),
                    // A discarded value is stored into the statement's own
                    // destination; a discarded place is only read.
                    Statement::Discard { value } if projected_place(value).is_none() => (false, None, Some(value)),
                    _ => (false, None, None),
                },
                Position::Terminator => (false, None, None),
            }
        } else {
            match checker.value_at(self.root.block, self.root.position, path) {
                Some(materialized) => match &materialized.kind {
                    ValueKind::Materialize { adopting, value, .. } => (*adopting, projected_place(materialized), Some(&**value)),
                    _ => (false, None, None),
                },
                None => (false, None, None),
            }
        };
        let snapshot = target.is_some_and(|target| {
            target.projections.is_empty()
                && matches!(target.base, PlaceBase::Temp(temp) if checker.snapshots.contains(&temp))
        });
        // A value that is an owned local or parameter read whole.
        let source = value
            .filter(|value| !adopting && matches!(value.kind, ValueKind::Place(_) | ValueKind::Member { .. }))
            .and_then(projected_place)
            .filter(|place| matches!(place.base, PlaceBase::Local(_) | PlaceBase::Param(_)))
            .and_then(|place| checker.place_key(&place))
            .filter(|(_, element)| !element)
            .map(|(key, _)| key);
        // An adopted value is the destination's own copy, but a literal
        // adopted whole still moves its fields' sources into it.
        let mut moved = Vec::new();
        if let Some(value) = value.filter(|value| !adopting || matches!(value.kind, ValueKind::StructLit { .. })) {
            self.moving_places(value, true, &mut moved);
        }
        let moved = moved
            .iter()
            .filter_map(|place| checker.place_key(place))
            .filter(|(_, element)| !element)
            .map(|(key, _)| key)
            .collect();
        let mut consumes = Vec::new();
        let subtree: Vec<&Value> = if path.is_empty() {
            checker.roots(self.root.block, self.root.position)
        } else {
            checker
                .value_at(self.root.block, self.root.position, path)
                .map(value_children)
                .unwrap_or_default()
        };
        for value in subtree {
            let mut read = Vec::new();
            read_places(value, &mut read);
            for place in read {
                if let (PlaceBase::Temp(_), Some((key, false))) = (&place.base, checker.place_key(&place)) {
                    consumes.push(key);
                }
            }
        }
        Fill { adopting, snapshot, source, moved, consumes }
    }

    /// The places a stored value moves into its destination: the value
    /// itself when it names a place, and the fields and elements of a
    /// literal at any depth, each only where its destination owns (a field
    /// or element of view type widens the value instead). A conditional's
    /// arms move their own sources on their own paths.
    fn moving_places(&self, value: &Value, owning: bool, out: &mut Vec<Place>) {
        let checker = self.checker;
        if !owning {
            return;
        }
        match &value.kind {
            ValueKind::StructLit { fields, .. } => {
                let literal = checker.slots.value_type(value);
                for (name, field) in fields {
                    let destination = checker.types.instance_field(&literal, name);
                    let owning = destination.is_none_or(|ty| owns(checker.types, &ty));
                    self.moving_places(field, owning, out);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                let owning = match checker.slots.value_type(value).kind {
                    crate::types::TyKind::Array { element, .. } => owns(checker.types, &element),
                    _ => true,
                };
                for element in elements.iter().chain(fill.as_deref()) {
                    self.moving_places(element, owning, out);
                }
            }
            // A filled temporary moves like the place it fills.
            ValueKind::Place(_) | ValueKind::Member { .. } | ValueKind::Temp(_) | ValueKind::Materialize { .. } => {
                out.extend(projected_place(value))
            }
            _ => {}
        }
    }

    /// The place the graph says the site fills with an owned value: the
    /// target of an assignment, adoption, move, pointer store to `&place` or
    /// call result, or a fill's temporary or named destination.
    pub(super) fn graph_fill(&self, path: &[u32]) -> Option<Key> {
        let checker = self.checker;
        let place = if path.is_empty() {
            let Position::Statement(index) = self.root.position else {
                return None;
            };
            match &checker.graph.blocks[self.root.block].statements[index].statement {
                Statement::Assign { target, .. } | Statement::Adopt { target, .. } => Some(target.clone()),
                Statement::Move { target, source } if target != source => Some(target.clone()),
                Statement::Call { result: Some(target), .. } => Some(target.clone()),
                Statement::StorePointer { pointer, .. } => match &pointer.kind {
                    ValueKind::Unary { op: crate::ast::UnaryOp::AddressOf, operand } => projected_place(operand),
                    _ => None,
                },
                _ => None,
            }
        } else {
            match checker.value_at(self.root.block, self.root.position, path) {
                Some(value) if matches!(value.kind, ValueKind::Materialize { .. }) => projected_place(value),
                _ => None,
            }
        }?;
        match checker.place_key(&place) {
            Some((key, false)) => Some(key),
            _ => None,
        }
    }

    /// The storage the graph says a fill at `path` stores its value in,
    /// whether or not it owns: the fill's named destination or temporary.
    pub(super) fn fill_storage(&self, path: &[u32]) -> Option<Target> {
        if path.is_empty() {
            return None;
        }
        match &self.checker.value_at(self.root.block, self.root.position, path)?.kind {
            ValueKind::Materialize { destination: Some(place), .. } => Some(Target::Place(place.clone())),
            ValueKind::Materialize { temp: Some(temp), .. } => Some(Target::Temp(*temp)),
            _ => None,
        }
    }

    /// Marks the sources the graph says the site transfers: a move's source,
    /// a move-out's place, a returned place and a fill's consumed arguments.
    /// Each still holds its value until the planned work empties it.
    pub(super) fn mark_transfers(&self, path: &[u32], places: &mut Places) {
        for source in self.transferred(path) {
            if let Some((key, false)) = self.checker.place_key(&source) {
                places.update(&key, |states| if states & LIVE != 0 { (states & !LIVE) | TRANSFERRED } else { states });
            }
        }
    }

    /// Requires the planned work of the site (its own operations or its
    /// conditional's arms) to empty every owned source the graph transfers
    /// there, other than a temporary a return may hand over as it is.
    pub(super) fn check_emptying(&self, path: &[u32], ops: &[&Operation]) -> Result<(), Violation> {
        for source in self.transferred(path) {
            if matches!(source.base, PlaceBase::Temp(_)) {
                continue;
            }
            let Some((key, _)) = self.checker.place_key(&source) else {
                continue;
            };
            let emptied = ops.iter().any(|op| match op {
                Operation::Clear { target } => {
                    self.checker.target_key(path, target).is_some_and(|(cleared, _)| overlaps(&cleared, &key))
                }
                _ => false,
            });
            if !emptied {
                return Err(self.violation(Invariant::MissingSourceEmptying));
            }
        }
        Ok(())
    }

    /// Requires a release the graph makes of owned storage (a scope drop
    /// or a statement release) to plan the release of that storage: the
    /// null-safe release is owed whether or not the place still holds a
    /// value.
    pub(super) fn check_release(&self, ops: &[Operation]) -> Result<(), Violation> {
        let Position::Statement(index) = self.root.position else {
            return Ok(());
        };
        let place = match &self.checker.graph.blocks[self.root.block].statements[index].statement {
            Statement::Drop { place, .. } => place.clone(),
            Statement::ReleaseTemp(release) => release.place(),
            _ => return Ok(()),
        };
        let Some((key, false)) = self.checker.place_key(&place) else {
            return Ok(());
        };
        let released = ops.iter().any(|op| {
            matches!(op, Operation::Release { target, .. }
                if self.checker.target_key(&[], target).is_some_and(|(found, _)| found == key))
        });
        if released {
            Ok(())
        } else {
            Err(self.violation(Invariant::MissingDrop))
        }
    }

    /// True when emptying `key` loses nothing: once every source the site
    /// hands over is marked (the stored value's moves, the graph's transfers
    /// at `path`, the places a returned value moves), no part of the storage
    /// under `key` is still live. An emptying wider than what moves would
    /// lose the rest.
    fn hands_over(&self, path: &[u32], key: &Key, fill: &Fill, places: &Places) -> bool {
        let mut sources = self.transferred(path);
        self.returned_moves(&mut sources);
        let mut handed: Vec<Key> = fill.moved.clone();
        handed.extend(sources.iter().filter_map(|source| self.checker.place_key(source)).map(|(source, _)| source));
        let mut probe = places.clone();
        for source in &handed {
            probe.update(source, |states| if states & LIVE != 0 { (states & !LIVE) | TRANSFERRED } else { states });
        }
        probe.whole(key) & LIVE == 0
    }

    /// The places an owned return value moves to the caller: the value
    /// itself and the fields and elements of a literal at any depth.
    fn returned_moves(&self, out: &mut Vec<Place>) {
        if self.root.position != Position::Terminator {
            return;
        }
        if let Terminator::Return { value: Some(value), .. } = &self.checker.graph.blocks[self.root.block].terminator {
            self.moving_places(value, owns(self.checker.types, self.checker.body.return_type()), out);
        }
    }

    /// How an owned conditional's arm treats the value it stores: the arm's
    /// own value moves into the destination.
    pub(super) fn arm_fill(&self, arm: &OperandSite) -> Fill {
        let Some(value) = self.checker.value_at(arm.block, arm.position, &arm.path) else {
            return Fill::default();
        };
        let mut moved = Vec::new();
        self.moving_places(value, owns(self.checker.types, &self.checker.slots.value_type(value)), &mut moved);
        let moved = moved
            .iter()
            .filter_map(|place| self.checker.place_key(place))
            .filter(|(_, element)| !element)
            .map(|(key, _)| key)
            .collect();
        Fill { moved, ..Fill::default() }
    }

    /// The owned sources the graph says the site transfers.
    fn transferred(&self, path: &[u32]) -> Vec<Place> {
        let checker = self.checker;
        let mut sources: Vec<Place> = Vec::new();
        let graph = checker.graph;
        if path.is_empty() {
            match self.root.position {
                Position::Statement(index) => match &graph.blocks[self.root.block].statements[index].statement {
                    // A store of an owned value into a view (a view write at a
                    // view instance) widens the source; it moves nothing.
                    Statement::Move { target, source }
                        if target != source && owns(checker.types, &checker.slots.place_type(target)) =>
                    {
                        sources.push(source.clone())
                    }
                    Statement::MoveOut { place } => sources.push(place.clone()),
                    _ => {}
                },
                Position::Terminator => {
                    if let Terminator::Return { value: Some(value), .. } = &graph.blocks[self.root.block].terminator {
                        if owns(checker.types, checker.body.return_type()) {
                            if let Some(place) = projected_place(value) {
                                sources.push(place);
                            }
                        }
                    }
                }
            }
        } else if let Some(ValueKind::Materialize { move_outs, .. }) =
            checker.value_at(self.root.block, self.root.position, path).map(|value| &value.kind)
        {
            sources.extend(move_outs.iter().cloned());
        }
        sources
    }

    /// True when an address comparison's two sides may be the same storage:
    /// two distinct tracked places of the frame never are.
    pub(super) fn may_be_equal(&self, path: &[u32], target: &Target, source: &Target) -> bool {
        match (self.checker.target_key(path, target), self.checker.target_key(path, source)) {
            (Some((one, false)), Some((two, false))) => one == two,
            _ => true,
        }
    }

    /// True when an operation after this one stores into `key`: the release
    /// or save before it replaces the old value, which a writable lend may.
    fn replaced_later(&self, path: &[u32], key: &Key, later: &[Operation]) -> bool {
        later.iter().any(|op| {
            matches!(op, Operation::Store { target, .. }
                if self.checker.target_key(path, target).is_some_and(|(stored, element)| !element && stored == *key))
        })
    }

    /// Applies one planned operation.
    pub(super) fn op(
        &self,
        path: &[u32],
        step: Step<'_>,
        fill: &Fill,
        places: &mut Places,
        recipes: &mut Coverage<'_>,
        stored: &mut Vec<Key>,
    ) -> Result<(), Violation> {
        match step.op {
            Operation::Release { target, recipe } => {
                self.check_recipe(*recipe, self.checker.target_type(path, target), recipes)?;
                if let Some((key, false)) = self.checker.target_key(path, target) {
                    let states = places.whole(&key);
                    // An out-slot's value is the caller's: only a release
                    // the site follows with a store replaces it.
                    if self.checker.out_slots.contains(&key) && !self.replaced_later(path, &key, step.later) {
                        return Err(self.violation(Invariant::DoubleRelease));
                    }
                    if under_construction(stored, &key)
                        || (states & LENT != 0 && states & TRANSFERRED == 0 && self.replaced_later(path, &key, step.later))
                    {
                        places.set(&key, RELEASED);
                    } else {
                        self.release(&key, places)?;
                    }
                }
            }
            Operation::ReleaseSaved { slot, recipe } => {
                let key = saved(path, *slot);
                let ty = self.saved_types.borrow().get(&key).cloned();
                self.check_recipe(*recipe, ty, recipes)?;
                self.release(&key, places)?;
            }
            Operation::Clear { target } => {
                if let Some((key, false)) = self.checker.target_key(path, target) {
                    let states = places.whole(&key);
                    if !matches!(key.root, Root::Saved(..)) && states & LIVE != 0 && !self.hands_over(path, &key, fill, places) {
                        // Only a transfer takes the value; emptying a place
                        // the statement merely reads loses it.
                        return Err(self.violation(Invariant::MissingDrop));
                    }
                    places.set(&key, MOVED);
                }
            }
            Operation::SaveOld { slot, target } => {
                let old = match self.checker.target_key(path, target) {
                    // A field of a value the site is building holds nothing yet.
                    Some((key, false)) if under_construction(stored, &key) => {
                        places.set(&key, ZERO);
                        ZERO
                    }
                    Some((key, false)) => {
                        let old = places.whole(&key);
                        // The destination keeps a copy of the saved value until
                        // the store replaces it.
                        places.update(&key, |states| {
                            if states & (LIVE | TRANSFERRED | LENT) != 0 {
                                (states & !(LIVE | TRANSFERRED)) | LENT
                            } else {
                                states
                            }
                        });
                        // A writable lend's old value, saved to be replaced,
                        // is the site's to release.
                        if old & LENT != 0 && old & TRANSFERRED == 0 && self.replaced_later(path, &key, step.later) {
                            (old & !LENT) | LIVE
                        } else {
                            old
                        }
                    }
                    _ => LIVE | ZERO,
                };
                let key = saved(path, *slot);
                if let Some(ty) = self.checker.target_type(path, target) {
                    self.saved_types.borrow_mut().insert(key.clone(), ty);
                }
                if let Some((target, false)) = self.checker.target_key(path, target) {
                    self.saved_targets.borrow_mut().push((key.clone(), target));
                }
                places.set(&key, old);
            }
            Operation::Stage { .. } | Operation::NoWork | Operation::CompareAddresses { .. } => {}
            // A store fills its storage whether or not the plan counts it as a
            // transfer: a value that owns nothing at this instance (`null`,
            // an untyped slot) leaves nothing to release.
            Operation::Store { target, .. } => self.store(path, target, fill, places, stored)?,
        }
        Ok(())
    }

    /// A store into `target`: it may not replace a live value.
    fn store(&self, path: &[u32], target: &Target, fill: &Fill, places: &mut Places, stored: &mut Vec<Key>) -> Result<(), Violation> {
        // Storing an adopted temporary hands it to the destination; one
        // released before its consumer stores it is released again with
        // the destination.
        for consumed in &fill.consumes {
            let states = places.whole(consumed);
            if states & ADOPTED != 0 && states & RELEASED != 0 {
                return Err(self.violation(Invariant::DoubleRelease));
            }
            places.update(consumed, |states| if states & ADOPTED != 0 { (states & !ADOPTED) | LENT } else { states });
        }
        let Some((key, element)) = self.checker.target_key(path, target) else {
            return Ok(());
        };
        // A fixed array the site already stored into is filled element by
        // element (a literal into storage it cannot name by place).
        let part = self.checker.fixed_array_target(target) && stored.contains(&key);
        stored.push(key.clone());
        if element || part {
            // An element store fills part of the array.
            places.update(&key, |states| states | LIVE);
            return Ok(());
        }
        // An adopting fill's previous value went to its consumer.
        if !fill.adopting && !matches!(key.root, Root::Saved(..)) && places.whole(&key) & LIVE != 0 {
            return Err(self.violation(Invariant::LiveOverwrite));
        }
        if fill.snapshot {
            places.set(&key, LENT);
            return Ok(());
        }
        let transfer = |places: &mut Places| {
            for source in fill.moved.iter().filter(|source| **source != key) {
                places.update(source, |states| if states & LIVE != 0 { (states & !LIVE) | TRANSFERRED } else { states });
            }
        };
        // An adopted literal's field sources moved into it all the same.
        if fill.adopting {
            transfer(places);
            places.set(&key, ADOPTED);
            return Ok(());
        }
        let source = fill.source.as_ref().filter(|source| **source != key);
        // A copy of a value this body does not own is still that owner's.
        let lent = source.is_some_and(|source| {
            let states = places.whole(source);
            states & LENT != 0 && states & LIVE == 0
        });
        // The value moved to the destination; each owned source holds its
        // bits until the plan or a later move-out empties it.
        if !lent {
            transfer(places);
        }
        places.set(&key, if lent { LENT } else { LIVE });
        Ok(())
    }

    /// An arm's emptying of storage whose old value a live save of the
    /// statement holds: the storage keeps only a copy of that value, so the
    /// moved part is still in the save, which is left stale until it is
    /// taken anew (a `take` that consumes part of the saved value is the
    /// nested fill's work, not the arm's).
    pub(super) fn stale_saves(&self, path: &[u32], target: &Target, places: &mut Places) {
        let Some((key, false)) = self.checker.target_key(path, target) else {
            return;
        };
        let states = places.whole(&key);
        if states & LENT == 0 || states & (LIVE | TRANSFERRED) != 0 {
            return;
        }
        for (slot, saved) in self.saved_targets.borrow().iter() {
            if overlaps(&key, saved) && places.get(slot) & LIVE != 0 {
                places.update(slot, |states| states | STALE);
            }
        }
    }

    /// Leaves a live save stale: the destination it was taken from may have
    /// changed since, so the save may hold a value released elsewhere.
    pub(super) fn stale_save(&self, key: &Key, places: &mut Places) {
        let stale = |states: u8| if states & LIVE != 0 { states | STALE } else { states };
        places.update(key, stale);
        for (fields, _) in places.below(key) {
            let mut field = key.clone();
            field.fields.extend(fields);
            places.update(&field, stale);
        }
    }

    /// Takes the save of the enclosing site anew from its destination, after
    /// an arm moved part of the destination out: the save holds the
    /// destination's current value, the moved parts empty, as its own.
    pub(super) fn refresh_save(&self, owner: &[u32], slot: u32, target: &Target, places: &mut Places) {
        let key = saved(owner, slot);
        let Some((destination, false)) = self.checker.target_key(owner, target) else {
            return;
        };
        let own = |states: u8| if states & LENT != 0 { (states & !LENT) | LIVE } else { states };
        places.set(&key, own(places.get(&destination)));
        for (fields, states) in places.below(&destination) {
            let mut field = key.clone();
            field.fields.extend(fields);
            places.set(&field, own(states));
        }
    }

    /// A null-safe release of `key`: empty storage releases nothing, but the
    /// value of a source that was handed over and not emptied, or a copy of
    /// another owner's live value, is released a second time. A moved place
    /// stays moved for a later read.
    pub(super) fn release(&self, key: &Key, places: &mut Places) -> Result<(), Violation> {
        let states = places.whole(key);
        if states & STALE != 0 {
            return Err(self.violation(Invariant::DoubleRelease));
        }
        if states & TRANSFERRED != 0 {
            return Err(self.violation(Invariant::MissingSourceEmptying));
        }
        if states & LENT != 0 {
            return Err(self.violation(Invariant::DoubleRelease));
        }
        // A released adopted value stays marked: a consumer that stores it
        // afterwards stores freed storage.
        places.set(key, RELEASED | (states & (MOVED | ADOPTED)));
        Ok(())
    }

    /// Requires a release's recipe to cover its type and, when the released
    /// storage's type is known, to be the recipe of that type.
    fn check_recipe(&self, recipe: RecipeId, ty: Option<Ty>, recipes: &mut Coverage<'_>) -> Result<(), Violation> {
        if !recipes.covers(recipe) {
            return Err(self.violation(Invariant::MissingDrop));
        }
        if let (Some(ty), Some(found)) = (ty, recipes.recipe(recipe)) {
            if owns(self.checker.types, &ty) && !same_type(&ty, &found.ty) {
                return Err(self.violation(Invariant::MissingDrop));
            }
        }
        Ok(())
    }
}
