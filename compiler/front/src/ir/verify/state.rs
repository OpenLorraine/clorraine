//! The possible contents of the places one path of a body holds.
//!
//! Each tracked place keeps a small set of states it may be in after the
//! paths that reach a program point: never filled, holding a live value it
//! owns, holding a value it has handed over but not yet emptied, emptied
//! after a transfer, released, holding another owner's live value, or
//! holding a fresh value its consumer adopts, and a save left stale by a
//! move out of its destination. A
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
/// A save whose copy of its destination an arm has moved part of out: the
/// save still holds that part, so releasing it releases the moved value
/// again, until the save is taken anew from the destination.
pub(super) const STALE: u8 = 1 << 7;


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
    /// The storage a struct literal is built in field by field when it has
    /// no place of its own (a discard destination, an arm or return local,
    /// an element of the caller's result): the literal's operand path
    /// within the statement.
    Built(Vec<u32>),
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Places {
    entries: BTreeMap<Key, u8>,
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

    /// The tracked fields strictly below `key`, each with the fields that
    /// lead to it from `key` and its states.
    pub(super) fn below(&self, key: &Key) -> Vec<(Vec<String>, u8)> {
        self.descendants(key).map(|(found, states)| (found.fields[key.fields.len()..].to_vec(), states)).collect()
    }

    /// Gives `key` and everything below it the single state set `states`.
    pub(super) fn set(&mut self, key: &Key, states: u8) {
        let below: Vec<Key> = self.descendants(key).map(|(found, _)| found.clone()).collect();
        for found in below {
            self.entries.remove(&found);
        }
        self.entries.insert(key.clone(), states);
    }

    /// Maps the states of `key` and of every field tracked below it.
    pub(super) fn update(&mut self, key: &Key, map: impl Fn(u8) -> u8) {
        let own = self.get(key);
        let below: Vec<(Key, u8)> = self.descendants(key).map(|(found, states)| (found.clone(), states)).collect();
        self.entries.insert(key.clone(), map(own));
        for (found, states) in below {
            self.entries.insert(found, map(states));
        }
    }

    /// Forgets every place rooted in a save or staging slot, or in the
    /// storage a literal is built in: both live for one statement.
    pub(super) fn forget_saves(&mut self) {
        self.entries.retain(|key, _| !matches!(key.root, Root::Saved(..) | Root::Built(..)));
    }

    /// Forgets what is known about the parts of `key`.
    pub(super) fn forget_below(&mut self, key: &Key) {
        self.entries.retain(|entry, _| !(entry.root == key.root && entry.fields.len() > key.fields.len() && entry.fields.starts_with(&key.fields)));
    }

    /// Joins the states of another path into these, by union. Returns true
    /// when anything changed.
    pub(super) fn join(&mut self, other: &Places) -> bool {
        self.union(other)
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
