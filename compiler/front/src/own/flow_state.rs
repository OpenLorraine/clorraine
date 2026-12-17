//! Flow-state queries and merges used while lowering.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    // -- flow state ----------------------------------------------------------

    /// Replaces the state of a place.
    pub(super) fn set_place(&mut self, id: usize, state: PlaceState) {
        self.state.places.insert(id, state);
    }

    /// Mutates the state of a place in place.
    pub(super) fn with_place(&mut self, id: usize, update: impl FnOnce(&mut PlaceState)) {
        let entry = self.state.places.entry(id).or_default();
        update(entry);
    }

    /// The state that leaves the scopes at or below `floor` on an exit edge.
    ///
    /// The scopes being left are removed from a clone of the current state, so
    /// a `break` or `continue` edge does not carry a closed binding's loan into
    /// the loop head or the code after the loop.
    pub(super) fn edge_state(&self, floor: usize) -> FlowState {
        let mut state = self.state.clone();
        for scope in self.scopes.iter().skip(floor) {
            for id in &scope.order {
                state.places.remove(id);
                state.loans.remove(id);
                state.element_loans.remove(id);
            }
        }
        state
    }

    /// Records a `continue` edge's state against the block it jumps to.
    ///
    /// Two `continue`s to the same loop join by union, exactly like branches.
    pub(super) fn record_continue(&mut self, target: BlockId, state: FlowState) {
        match self.continue_states.get(&target) {
            Some(existing) => {
                let joined = Self::merge(existing.clone(), state);
                self.continue_states.insert(target, joined);
            }
            None => {
                self.continue_states.insert(target, state);
            }
        }
    }

    /// Merges two branch states conservatively.
    ///
    /// A move or partial move on either path survives; a value is initialized
    /// only when it is on both; narrowing survives only when both paths agree;
    /// a view binding carries every loan either path gave it.
    pub(super) fn merge(first: FlowState, second: FlowState) -> FlowState {
        let mut places: BTreeMap<usize, PlaceState> = BTreeMap::new();
        let mut ids: BTreeSet<usize> = BTreeSet::new();
        ids.extend(first.places.keys().copied());
        ids.extend(second.places.keys().copied());
        for id in ids {
            let a = first.place(id);
            let b = second.place(id);
            let mut initialized_fields = BTreeSet::new();
            for field in a.initialized_fields.iter().chain(b.initialized_fields.iter()) {
                if a.field_initialized(field) && b.field_initialized(field) {
                    initialized_fields.insert(field.clone());
                }
            }
            let mut merged = PlaceState {
                moved: a.moved || b.moved,
                // A maybe-owning consume on either path survives the join,
                // so a later use still deposits the duty.
                moved_if_owning: a.moved_if_owning.union(&b.moved_if_owning).cloned().collect(),
                // The destinations and the strict markers join by union, so a
                // write on one path cannot hide the other path's move.
                maybe_move_destinations: {
                    let mut destinations = a.maybe_move_destinations.clone();
                    for (path, found) in &b.maybe_move_destinations {
                        let entry = destinations.entry(path.clone()).or_default();
                        for destination in found {
                            if !entry.contains(destination) {
                                entry.push(destination.clone());
                            }
                        }
                    }
                    destinations
                },
                maybe_move_strict: a
                    .maybe_move_strict
                    .union(&b.maybe_move_strict)
                    .cloned()
                    .collect(),
                partial: a.partial.union(&b.partial).cloned().collect(),
                initialized: a.initialized && b.initialized,
                initialized_fields,
                narrowed: a.narrowed.intersection(&b.narrowed).cloned().collect(),
                sources: a.sources.clone(),
            };
            // The sources a local may hold join by union: either path's value
            // can reach the store, so every source must stay visible.
            merged.join_sources(&b.sources);
            places.insert(id, merged);
        }
        let mut loans: BTreeMap<usize, BTreeSet<LoanId>> = BTreeMap::new();
        for (id, set) in first.loans.iter().chain(second.loans.iter()) {
            loans.entry(*id).or_default().extend(set.iter().copied());
        }
        loans.retain(|_, set| !set.is_empty());
        // A path either branch still carries keeps its loans after the join,
        // because the join's value may be the one that path stored.
        let mut element_loans: BTreeMap<usize, BTreeMap<Vec<ir::Projection>, BTreeSet<LoanId>>> =
            BTreeMap::new();
        for (id, paths) in first.element_loans.iter().chain(second.element_loans.iter()) {
            let entry = element_loans.entry(*id).or_default();
            for (path, set) in paths {
                entry.entry(path.clone()).or_default().extend(set.iter().copied());
            }
        }
        element_loans.retain(|_, paths| {
            paths.retain(|_, set| !set.is_empty());
            !paths.is_empty()
        });
        let mut carried_owners: BTreeMap<usize, BTreeSet<liveness::LoanOwner>> = BTreeMap::new();
        for (id, set) in first
            .carried_owners
            .iter()
            .chain(second.carried_owners.iter())
        {
            carried_owners.entry(*id).or_default().extend(set.iter().cloned());
        }
        carried_owners.retain(|_, set| !set.is_empty());
        let reinitialized_sources = first
            .reinitialized_sources
            .intersection(&second.reinitialized_sources)
            .cloned()
            .collect();
        let global_narrowed = first
            .global_narrowed
            .intersection(&second.global_narrowed)
            .cloned()
            .collect();
        FlowState {
            places,
            loans,
            element_loans,
            carried_owners,
            reinitialized_sources,
            global_narrowed,
        }
    }

}
