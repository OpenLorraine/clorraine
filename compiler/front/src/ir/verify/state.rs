//! The possible contents of the places one path of a body holds.
//!
//! Each tracked place keeps a small set of states it may be in after the
//! paths that reach a program point: never filled, holding a live value it
//! owns, holding a value it has handed over but not yet emptied, emptied
//! after a transfer, released, holding another owner's live value, or
//! holding a fresh value its consumer adopts. A
//! struct's fields are tracked separately once an operation names one; the
//! untouched fields keep the state of their nearest tracked parent. Array
//! elements are never expanded into places of their own.

use std::collections::BTreeMap;

/// Never filled: the zeroed declaration.
pub(super) const ZERO: u8 = 1;
/// A live value the place owns.
pub(super) const LIVE: u8 = 1 << 1;
/// A value handed to another owner whose bits the place still holds.
pub(super) const TRANSFERRED: u8 = 1 << 2;
/// Emptied after its value moved out.
pub(super) const MOVED: u8 = 1 << 3;
/// Emptied by its release.
pub(super) const RELEASED: u8 = 1 << 4;
/// A copy of a live value another owner still holds.
pub(super) const LENT: u8 = 1 << 5;
/// A fresh value whose consumer will own it: a temporary an adopting fill
/// made, not yet stored by its consumer.
pub(super) const ADOPTED: u8 = 1 << 6;

/// The most guarded states one place keeps.
const GUARDS: usize = 8;

/// The storage a tracked place is rooted in.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Root {
    /// A local binding, by its IR name.
    Local(String),
    /// A parameter, by its name.
    Param(String),
    /// A compiler temporary.
    Temp(u32),
    /// The function's pending result.
    Result,
    /// A save or staging slot: the operand path of its site within the
    /// statement, and its number there.
    Saved(Vec<u32>, u32),
}

/// A tracked place: a root and the field names selected below it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Key {
    /// The root.
    pub(super) root: Root,
    /// The fields selected from the root outwards.
    pub(super) fields: Vec<String>,
}

impl Key {
    /// The key of a whole root.
    pub(super) fn root(root: Root) -> Self {
        Self { root, fields: Vec::new() }
    }

    /// True when `self` is `other` or one of its fields at any depth.
    fn within(&self, other: &Key) -> bool {
        self.root == other.root && self.fields.starts_with(&other.fields)
    }
}

/// The possible states of every tracked place at one program point.
///
/// Where paths that disagree on branch facts joined, a place may also keep
/// its states on the paths where a conjunction of facts holds, so a read
/// those facts guard sees only the paths it runs on; any change to the
/// place, or a write to a fact's place, drops those states.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Places {
    entries: BTreeMap<Key, u8>,
    /// Per root: the root's whole states on the paths where each recorded
    /// conjunction of facts (sorted) holds.
    guards: BTreeMap<Root, BTreeMap<Vec<(String, bool)>, u8>>,
}

impl Places {
    /// The states of `key` itself: its own entry, or that of its nearest
    /// tracked parent; a root no operation has touched was never filled.
    pub(super) fn get(&self, key: &Key) -> u8 {
        let mut probe = key.clone();
        loop {
            if let Some(states) = self.entries.get(&probe) {
                return *states;
            }
            if probe.fields.pop().is_none() {
                return ZERO;
            }
        }
    }

    /// The states of `key` and of every field tracked below it.
    pub(super) fn whole(&self, key: &Key) -> u8 {
        let mut states = self.get(key);
        for (_, below) in self.descendants(key) {
            states |= below;
        }
        states
    }

    /// The entries strictly below `key`.
    fn descendants<'s>(&'s self, key: &'s Key) -> impl Iterator<Item = (&'s Key, u8)> + 's {
        self.entries
            .range(key.clone()..)
            .skip_while(move |(found, _)| *found == key)
            .take_while(move |(found, _)| found.within(key))
            .map(|(found, states)| (found, *states))
    }

    /// Gives `key` and everything below it the single state set `states`.
    pub(super) fn set(&mut self, key: &Key, states: u8) {
        let below: Vec<Key> = self.descendants(key).map(|(found, _)| found.clone()).collect();
        for found in below {
            self.entries.remove(&found);
        }
        self.entries.insert(key.clone(), states);
        self.guards.remove(&key.root);
    }

    /// Maps the states of `key` and of every field tracked below it.
    pub(super) fn update(&mut self, key: &Key, map: impl Fn(u8) -> u8) {
        let own = self.get(key);
        let below: Vec<(Key, u8)> = self.descendants(key).map(|(found, states)| (found.clone(), states)).collect();
        self.entries.insert(key.clone(), map(own));
        for (found, states) in below {
            self.entries.insert(found, map(states));
        }
        self.guards.remove(&key.root);
    }

    /// Forgets every place rooted in a save or staging slot.
    pub(super) fn forget_saves(&mut self) {
        self.entries.retain(|key, _| !matches!(key.root, Root::Saved(..)));
    }

    /// Joins the states of another path into these, by union. A guarded
    /// state both sides keep for the same facts is joined; any other is
    /// dropped. Returns true when anything changed.
    pub(super) fn join(&mut self, other: &Places) -> bool {
        let mut guards = BTreeMap::new();
        for (root, mine) in &self.guards {
            let Some(theirs) = other.guards.get(root) else {
                continue;
            };
            let kept: BTreeMap<Vec<(String, bool)>, u8> = mine
                .iter()
                .filter_map(|(facts, states)| theirs.get(facts).map(|other| (facts.clone(), states | other)))
                .collect();
            if !kept.is_empty() {
                guards.insert(root.clone(), kept);
            }
        }
        let changed = self.union(other) | (guards != self.guards);
        self.guards = guards;
        changed
    }

    /// Joins another path's states into these where the two paths carry
    /// branch facts (`mine`, `theirs`). A root keeps its states under a
    /// conjunction of facts when both paths say what it holds there: a path
    /// whose facts include the conjunction contributes its states, one whose
    /// facts contradict it contributes none, and one with a recorded state
    /// for it contributes that. New conjunctions come only from the facts the
    /// two paths disagree on, which the join drops, so they stay bounded.
    pub(super) fn join_paths(&mut self, mine: &[(String, bool)], other: &Places, theirs: &[(String, bool)]) -> bool {
        fn sorted(facts: &[(String, bool)]) -> Vec<(String, bool)> {
            let mut facts = facts.to_vec();
            facts.sort();
            facts
        }
        let side = |places: &Places, facts: &[(String, bool)], root: &Root, condition: &[(String, bool)]| -> Option<u8> {
            if let Some(states) = places.guards.get(root).and_then(|known| known.get(condition)) {
                return Some(*states);
            }
            if condition.iter().any(|(key, value)| facts.iter().any(|(fact, known)| fact == key && known != value)) {
                return Some(0);
            }
            condition
                .iter()
                .all(|literal| facts.contains(literal))
                .then(|| places.whole(&Key::root(root.clone())))
        };
        let mut roots: Vec<Root> = self.entries.keys().chain(other.entries.keys()).map(|key| key.root.clone()).collect();
        roots.extend(self.guards.keys().chain(other.guards.keys()).cloned());
        roots.sort();
        roots.dedup();
        let mut guards = BTreeMap::new();
        for root in roots {
            let mut conditions: Vec<Vec<(String, bool)>> = Vec::new();
            for known in [self.guards.get(&root), other.guards.get(&root)].into_iter().flatten() {
                conditions.extend(known.keys().cloned());
            }
            // Each fact the paths disagree on, alone and with the facts they
            // share, on either side.
            let shared: Vec<(String, bool)> = mine.iter().filter(|fact| theirs.contains(fact)).cloned().collect();
            for (key, value) in mine.iter().filter(|(key, value)| theirs.iter().any(|(fact, known)| fact == key && known != value)) {
                for literal in [(key.clone(), *value), (key.clone(), !*value)] {
                    conditions.push(vec![literal.clone()]);
                    let mut with_shared = shared.clone();
                    with_shared.push(literal);
                    conditions.push(sorted(&with_shared));
                }
            }
            conditions.sort();
            conditions.dedup();
            let whole = self.whole(&Key::root(root.clone())) | other.whole(&Key::root(root.clone()));
            let mut kept = BTreeMap::new();
            for condition in conditions.into_iter().filter(|condition| !condition.is_empty()) {
                if let (Some(one), Some(two)) = (side(self, mine, &root, &condition), side(other, theirs, &root, &condition)) {
                    if one | two != whole && kept.len() < GUARDS {
                        kept.insert(condition, one | two);
                    }
                }
            }
            if !kept.is_empty() {
                guards.insert(root, kept);
            }
        }
        let changed = self.union(other) | (guards != self.guards);
        self.guards = guards;
        changed
    }

    /// The states of `key` on the paths where every fact of `context` holds,
    /// as far as a join kept them: the intersection of the states recorded
    /// for each conjunction the context implies.
    pub(super) fn guarded(&self, key: &Key, context: &[(String, bool)]) -> u8 {
        let mut states = u8::MAX;
        for (condition, recorded) in self.guards.get(&key.root).into_iter().flatten() {
            if condition.iter().all(|literal| context.contains(literal)) {
                states &= recorded;
            }
        }
        states
    }

    /// Drops every guarded state that depends on a fact whose place may
    /// have changed.
    pub(super) fn forget_guards(&mut self, forgotten: impl Fn(&str) -> bool) {
        for known in self.guards.values_mut() {
            known.retain(|condition, _| !condition.iter().any(|(fact, _)| forgotten(fact)));
        }
        self.guards.retain(|_, known| !known.is_empty());
    }

    /// Unions the per-place states of another path into these.
    fn union(&mut self, other: &Places) -> bool {
        let mut keys: Vec<Key> = self.entries.keys().cloned().collect();
        keys.extend(other.entries.keys().cloned());
        keys.sort();
        keys.dedup();
        let joined: BTreeMap<Key, u8> = keys
            .into_iter()
            .map(|key| {
                let states = self.get(&key) | other.get(&key);
                (key, states)
            })
            .collect();
        let changed = joined != self.entries;
        self.entries = joined;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(root: &str, fields: &[&str]) -> Key {
        Key { root: Root::Local(root.to_owned()), fields: fields.iter().map(|name| (*name).to_owned()).collect() }
    }

    #[test]
    fn a_field_keeps_its_parent_state_until_it_is_named() {
        let mut places = Places::default();
        places.set(&field("p", &[]), LIVE);
        places.set(&field("p", &["a"]), MOVED);
        assert_eq!(places.get(&field("p", &["b"])), LIVE);
        assert_eq!(places.get(&field("p", &["a", "x"])), MOVED);
        assert_eq!(places.whole(&field("p", &[])), LIVE | MOVED);
        assert_eq!(places.whole(&field("q", &[])), ZERO);
    }

    #[test]
    fn a_whole_store_forgets_the_fields_below_it() {
        let mut places = Places::default();
        places.set(&field("p", &["a"]), MOVED);
        places.set(&field("p", &[]), LIVE);
        assert_eq!(places.whole(&field("p", &[])), LIVE);
    }

    #[test]
    fn a_join_unions_the_states_of_both_paths_field_by_field() {
        let mut one = Places::default();
        one.set(&field("p", &[]), LIVE);
        let mut two = Places::default();
        two.set(&field("p", &[]), LIVE);
        two.set(&field("p", &["a"]), MOVED);
        assert!(one.join(&two));
        assert_eq!(one.get(&field("p", &["a"])), LIVE | MOVED);
        assert_eq!(one.get(&field("p", &["b"])), LIVE);
        assert!(!one.join(&two));
    }

    #[test]
    fn an_update_maps_a_place_and_its_tracked_fields() {
        let mut places = Places::default();
        places.set(&field("p", &[]), LIVE);
        places.set(&field("p", &["a"]), MOVED);
        places.update(&field("p", &[]), |_| RELEASED);
        assert_eq!(places.whole(&field("p", &[])), RELEASED);
        // A sibling root sorted between the fields is untouched.
        places.set(&field("p#1", &[]), LIVE);
        places.update(&field("p", &[]), |_| ZERO);
        assert_eq!(places.get(&field("p#1", &[])), LIVE);
    }
}
