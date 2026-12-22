//! A worklist of entries that rise at most once, for the monotone fixpoints of
//! the type facts.

/// A set of numbered entries that each become true at most once, with the
/// entries that rose but were not yet handled kept on a stack.
///
/// A monotone fixpoint raises an entry when it first becomes true and pops
/// it to re-evaluate only what reads it, so every entry is handled once
/// however the dependencies are ordered.
#[derive(Debug, Default)]
pub(crate) struct Worklist {
    raised: Vec<bool>,
    pending: Vec<usize>,
}

impl Worklist {
    /// A worklist of `len` entries, all false.
    pub(crate) fn new(len: usize) -> Self {
        Self {
            raised: vec![false; len],
            pending: Vec::new(),
        }
    }

    /// Makes `entry` true; returns false when it already was.
    pub(crate) fn raise(&mut self, entry: usize) -> bool {
        if self.raised[entry] {
            return false;
        }
        self.raised[entry] = true;
        self.pending.push(entry);
        true
    }

    /// True when `entry` has risen.
    pub(crate) fn is_raised(&self, entry: usize) -> bool {
        self.raised[entry]
    }

    /// The next risen entry not yet handled.
    pub(crate) fn pop(&mut self) -> Option<usize> {
        self.pending.pop()
    }

    /// Every entry's final value, once no entry is pending.
    pub(crate) fn into_values(self) -> Vec<bool> {
        debug_assert!(self.pending.is_empty(), "a worklist is read before its fixpoint");
        self.raised
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worklist_raises_each_entry_once() {
        let mut work = Worklist::new(3);
        assert!(work.raise(2));
        assert!(!work.raise(2));
        assert!(work.is_raised(2));
        assert_eq!(work.pop(), Some(2));
        assert_eq!(work.pop(), None);
        assert_eq!(work.into_values(), vec![false, false, true]);
    }
}
