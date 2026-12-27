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
use crate::ir::BlockId;

/// The pending paths of one body.
///
/// A path's branch facts are not part of its key. The paths that reach one
/// cursor and continuation are kept in at most [`PARTITIONS`] partitions,
/// each with the facts all its paths share. Every arriving path ends up in
/// exactly one partition, and that partition is queued whenever its states
/// or facts changed, so no path goes unwalked:
///
/// - a path whose facts a partition has joins it;
/// - below the bound, at a key that has never folded, a path with new facts
///   starts a partition of its own;
/// - at the bound, it joins the most specific partition whose facts it
///   carries (its facts only grow that partition's paths, which already
///   satisfy them), or else it is folded into the partition that agrees
///   most with its newest facts, which keeps only the facts both share and
///   is always queued; a fold that makes two partitions' facts equal merges
///   them into one, also queued.
///
/// The states are bounded by the program's points, and a read sees only
/// the partitions its own facts allow.
///
/// The walk terminates because each key changes finitely often: a key
/// starts at most [`PARTITIONS`] partitions, and none once it has folded a
/// path (a fold that merges two partitions frees a slot that is never
/// refilled); a fold always removes at least one fact from the partition it
/// chooses (the path does not carry all of that partition's facts, or it
/// would have joined it), so a key's facts only shrink after its last new
/// partition; a merge removes a partition; and a join only grows place
/// states, which form a finite lattice. Every queue entry follows such a
/// change.
#[derive(Default)]
pub(super) struct Work {
    states: BTreeMap<(Cursor, Continuation), Vec<(Vec<(String, bool)>, Places)>>,
    /// The keys that have folded a path: they start no new partition.
    folded: BTreeSet<(Cursor, Continuation)>,
    queue: VecDeque<(Cursor, Continuation, Vec<(String, bool)>)>,
    queued: BTreeSet<(Cursor, Continuation, Vec<(String, bool)>)>,
    /// The blocks some path walked.
    reached: BTreeSet<BlockId>,
    /// The sides of branches that a path cannot take, by their block: where
    /// the branch stands and what the path held there.
    skipped: BTreeMap<BlockId, (BlockId, Continuation, Places)>,
}

/// The most partitions of paths one cursor and continuation keep.
const PARTITIONS: usize = 16;

impl Work {
    /// Records that a path walks `block`.
    pub(super) fn reach(&mut self, block: BlockId) {
        self.reached.insert(block);
        self.skipped.remove(&block);
    }

    /// Records the side of the branch in `from` that a path cannot take.
    pub(super) fn skip(&mut self, from: BlockId, target: BlockId, continuation: Continuation, places: Places) {
        if !self.reached.contains(&target) {
            self.skipped.entry(target).or_insert((from, continuation, places));
        }
    }

    /// Takes a side that no path reached, with the branch it belongs to.
    pub(super) fn unreached(&mut self) -> Option<(BlockId, BlockId, Continuation, Places)> {
        let (target, (from, continuation, places)) = self.skipped.pop_first()?;
        Some((from, target, continuation, places))
    }

    /// Adds a path; the partition that holds it is queued when it changed.
    pub(super) fn add(&mut self, cursor: Cursor, mut continuation: Continuation, places: Places) {
        // Facts keep their order (the oldest is forgotten first) and are
        // compared as sets.
        let facts = std::mem::take(&mut continuation.facts);
        let key = (cursor, continuation);
        let folded = self.folded.contains(&key);
        let partitions = self.states.entry(key.clone()).or_default();
        let changed: Option<Vec<(String, bool)>> =
            if let Some((known_facts, known)) = partitions.iter_mut().find(|(known, _)| same_facts(known, &facts)) {
                known.join(&places).then(|| known_facts.clone())
            } else if partitions.len() < PARTITIONS && !folded {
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
                let facts = fold(partitions, facts, places);
                self.folded.insert(key.clone());
                Some(facts)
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
            // A partition folded away since it was queued is walked as the
            // partition it was folded into, which was queued then.
            let Some((_, places)) = self.states.get(&key).and_then(|partitions| partitions.iter().find(|(known, _)| same_facts(known, &facts))) else {
                continue;
            };
            let places = places.clone();
            continuation.facts = facts;
            return Some((key.0, continuation, places));
        }
    }
}

/// Folds a path into the partition that agrees most with its newest facts
/// (the earliest on a tie): the partition keeps only the facts both share
/// and joins the path's states. A partition whose facts then equal another's
/// merges with it. Returns the facts of the partition that now holds the
/// path. A read is guarded by the facts its own statement just learned, so
/// the newest distinctions are kept longest.
fn fold(partitions: &mut Vec<(Vec<(String, bool)>, Places)>, facts: Vec<(String, bool)>, places: Places) -> Vec<(String, bool)> {
    // For each depth from the newest fact back, how many of the two fact
    // lists' newest facts at that depth they share.
    let agreement = |one: &[(String, bool)], two: &[(String, bool)]| -> Vec<usize> {
        (1..=one.len().max(two.len()))
            .map(|depth| {
                let newest = |facts: &[(String, bool)]| facts[facts.len().saturating_sub(depth)..].to_vec();
                let (first, second) = (newest(one), newest(two));
                first.iter().filter(|fact| second.contains(fact)).count()
            })
            .collect()
    };
    let mut best: Option<(usize, Vec<usize>)> = None;
    for (at, (known, _)) in partitions.iter().enumerate() {
        let score = agreement(&facts, known);
        if best.as_ref().is_none_or(|(_, most)| score > *most) {
            best = Some((at, score));
        }
    }
    let at = best.map_or(0, |(at, _)| at);
    let shared: Vec<(String, bool)> = partitions[at].0.iter().filter(|fact| facts.contains(fact)).cloned().collect();
    partitions[at].0 = shared.clone();
    partitions[at].1.join(&places);
    // Equal facts name one partition.
    if let Some(other) = partitions.iter().enumerate().position(|(index, (known, _))| index != at && same_facts(known, &shared)) {
        let (_, merged) = partitions.remove(other);
        let at = partitions.iter().position(|(known, _)| same_facts(known, &shared)).unwrap_or(0);
        partitions[at].1.join(&merged);
    }
    shared
}

/// True when two fact lists hold the same facts.
fn same_facts(one: &[(String, bool)], two: &[(String, bool)]) -> bool {
    one.len() == two.len() && one.iter().all(|fact| two.contains(fact))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::verify::state::{Key, Root, LIVE};

    /// Every path added at one cursor, each with a fact of its own and a
    /// place only it fills, is reachable through the work list, however far
    /// past the partition bound the paths go.
    #[test]
    fn every_added_path_is_walked() {
        for count in [1usize, 16, 17, 40] {
            let mut work = Work::default();
            for index in 0..count {
                let mut places = Places::default();
                places.set(&Key::root(Root::Local(format!("p{index}"))), LIVE);
                let continuation = Continuation { facts: vec![(format!("l:f{index}"), true)], ..Continuation::default() };
                work.add(Cursor::at(0), continuation, places);
            }
            let mut seen = Places::default();
            while let Some((_, _, places)) = work.next() {
                seen.join(&places);
            }
            for index in 0..count {
                assert_eq!(seen.get(&Key::root(Root::Local(format!("p{index}")))) & LIVE, LIVE, "{count} paths: path {index} is walked");
            }
        }
    }
}
