//! The work list of one body's walk: the paths still to be walked.
//!
//! A path is a cursor plus a continuation, and carries its branch facts and
//! place states. Paths that reach the same cursor and continuation are
//! joined into a bounded number of partitions by their facts, so the walk is
//! bounded by the program's points while a read still sees only the paths
//! its own facts allow.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::flow::{Continuation, Cursor};
use super::state::Places;

/// The pending paths of one body.
///
/// A path's branch facts are not part of its key. The paths that reach one
/// cursor and continuation are kept in at most [`PARTITIONS`] partitions,
/// each with the facts all its paths share: a path joins the partition with
/// exactly its facts; past the bound it joins the most specific partition
/// whose facts it carries, or the two partitions sharing the most facts
/// merge and keep only those. The states are bounded by the program's
/// points, and a read sees only the partitions its own facts allow.
#[derive(Default)]
pub(super) struct Work {
    states: BTreeMap<(Cursor, Continuation), Vec<(Vec<(String, bool)>, Places)>>,
    queue: VecDeque<(Cursor, Continuation, Vec<(String, bool)>)>,
    queued: BTreeSet<(Cursor, Continuation, Vec<(String, bool)>)>,
}

/// The most partitions of paths one cursor and continuation keep.
const PARTITIONS: usize = 16;

impl Work {
    /// Adds a path; its partition is walked again only when it changed.
    pub(super) fn add(&mut self, cursor: Cursor, mut continuation: Continuation, places: Places) {
        // Facts keep their order (the oldest is forgotten first) and are
        // compared as sets.
        let facts = std::mem::take(&mut continuation.facts);
        let key = (cursor, continuation);
        let partitions = self.states.entry(key.clone()).or_default();
        let changed: Option<Vec<(String, bool)>> = if let Some((known_facts, known)) =
            partitions.iter_mut().find(|(known, _)| same_facts(known, &facts))
        {
            known.join(&places).then(|| known_facts.clone())
        } else if partitions.len() < PARTITIONS {
            partitions.push((facts.clone(), places));
            Some(facts)
        } else if let Some(at) = partitions
            .iter()
            .enumerate()
            .filter(|(_, (known, _))| known.iter().all(|fact| facts.contains(fact)))
            .max_by_key(|(at, (known, _))| (known.len(), std::cmp::Reverse(*at)))
            .map(|(at, _)| at)
        {
            let (known, states) = &mut partitions[at];
            states.join(&places).then(|| known.clone())
        } else {
            partitions.push((facts, places));
            Some(merge_closest(partitions))
        };
        if let Some(facts) = changed {
            let entry = (key.0, key.1, facts);
            if self.queued.insert(entry.clone()) {
                self.queue.push_back(entry);
            }
        }
    }

    pub(super) fn next(&mut self) -> Option<(Cursor, Continuation, Places)> {
        loop {
            let entry = self.queue.pop_front()?;
            self.queued.remove(&entry);
            let (cursor, mut continuation, facts) = entry;
            let key = (cursor, continuation.clone());
            // A partition merged away since it was queued is walked as the
            // partition it merged into, which was queued then.
            let Some((_, places)) = self.states.get(&key).and_then(|partitions| partitions.iter().find(|(known, _)| same_facts(known, &facts))) else {
                continue;
            };
            let places = places.clone();
            continuation.facts = facts;
            return Some((key.0, continuation, places));
        }
    }
}

/// Merges the two partitions that agree most on their newest facts (the
/// earliest pair on a tie) into one with only their shared facts, and
/// returns its facts. A read is guarded by the facts its own statement just
/// learned, so the newest distinctions are kept longest.
fn merge_closest(partitions: &mut Vec<(Vec<(String, bool)>, Places)>) -> Vec<(String, bool)> {
    // For each depth from the newest fact back, how many of the two
    // partitions' newest facts at that depth they share.
    let agreement = |one: &[(String, bool)], two: &[(String, bool)]| -> Vec<usize> {
        (1..=one.len().max(two.len()))
            .map(|depth| {
                let newest = |facts: &[(String, bool)]| facts[facts.len().saturating_sub(depth)..].to_vec();
                let (first, second) = (newest(one), newest(two));
                first.iter().filter(|fact| second.contains(fact)).count()
            })
            .collect()
    };
    let mut best: Option<(usize, usize, Vec<usize>)> = None;
    for one in 0..partitions.len() {
        for two in one + 1..partitions.len() {
            let score = agreement(&partitions[one].0, &partitions[two].0);
            if best.as_ref().is_none_or(|(_, _, most)| score > *most) {
                best = Some((one, two, score));
            }
        }
    }
    let (one, two, _) = best.unwrap_or((0, 1, Vec::new()));
    let (facts, places) = partitions.remove(two);
    let shared: Vec<(String, bool)> = partitions[one].0.iter().filter(|fact| facts.contains(fact)).cloned().collect();
    partitions[one].0 = shared.clone();
    partitions[one].1.join(&places);
    // Equal facts name one partition.
    if let Some(other) = partitions.iter().enumerate().position(|(at, (known, _))| at != one && same_facts(known, &shared)) {
        let (_, places) = partitions.remove(other);
        let one = partitions.iter().position(|(known, _)| same_facts(known, &shared)).unwrap_or(0);
        partitions[one].1.join(&places);
    }
    shared
}

/// True when two fact lists hold the same facts.
fn same_facts(one: &[(String, bool)], two: &[(String, bool)]) -> bool {
    one.len() == two.len() && one.iter().all(|fact| two.contains(fact))
}
