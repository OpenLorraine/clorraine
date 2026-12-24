//! Where the operations of a store's nested parts lie.
//!
//! The planner records them and the verifier checks that they tile their list;
//! the emitter asks for one part's operations through
//! [`super::BodyPlan::part`].

use super::Operation;
use crate::concrete::OperandSite;

/// One part's index entry, as the verifier reads it.
pub struct PartEntry<'p> {
    /// The part's operand.
    pub site: &'p OperandSite,
    /// The list it indexes; `None` when its owner is missing.
    pub operations: Option<&'p [Operation]>,
    /// The owner: true for a conditional arm, with the arm's or the planned
    /// site's operand.
    pub owner: (bool, &'p OperandSite),
    /// The enclosing operand its siblings share, or its own operand.
    pub group: OperandSite,
    /// True when the part is alone in its group: its operand is the site.
    pub lone: bool,
    /// The first operation index.
    pub start: usize,
    /// The index after the last operation.
    pub end: usize,
}

/// Where the operations of one nested part of a store lie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartRange {
    /// The planned site, or the conditional arm, whose operations hold them.
    pub owner: PartOwner,
    /// The first operation index.
    pub start: usize,
    /// The index after the last operation.
    pub end: usize,
}

/// The operation list a part's range indexes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PartOwner {
    /// The operations of a planned site.
    Site(OperandSite),
    /// The operations of the conditional arm at this operand site.
    Arm(OperandSite),
}

/// The parts of one list that are siblings: those whose operands share the
/// enclosing operand, or a part whose operand is the site itself, alone.
pub type PartGroup = (PartOwner, OperandSite, bool);

/// The sibling group of the part at `site` in the list `owner` holds.
pub fn part_group(owner: &PartOwner, site: &OperandSite) -> PartGroup {
    match site.path.split_last() {
        Some((_, parent)) => (owner.clone(), OperandSite { block: site.block, position: site.position, path: parent.to_vec() }, false),
        None => (owner.clone(), site.clone(), true),
    }
}
