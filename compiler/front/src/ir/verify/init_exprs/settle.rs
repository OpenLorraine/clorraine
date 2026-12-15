//! Settling the lent fresh owners of one binding against the plan's slots:
//! each is released once, retained where its fate allows, or released
//! through the literal that holds it.

use std::collections::HashMap;

use super::{Allow, Invariant, Owed, Slots};

/// The fresh owners that move into the literal around them, by position,
/// with the position below them moved (`None` when unknown).
pub(super) type Moved = HashMap<u32, Option<String>>;

/// What the settling of the lent owners reads besides the slots.
pub(super) struct Facts<'f> {
    /// The fresh owners that move into the literal around them.
    pub(super) moved: &'f Moved,
    /// The conditional each arm belongs to, by position.
    pub(super) arm_of: &'f HashMap<u32, u32>,
}

/// Accounts for one lent fresh owner, or reports the first invariant it
/// breaks with its position.
pub(super) fn settle(owed: &Owed, slots: &dyn Fn(u32) -> Slots, facts: &Facts) -> Result<(), (Invariant, u32)> {
    let (at, allow, parts) = match owed {
        Owed::At(at, allow) => (*at, *allow, None),
        Owed::Literal(at, allow, parts) => (*at, *allow, Some(parts)),
    };
    let here = slots(at);
    match (here.released, allow, parts) {
        // A literal released whole releases what moved into it; every
        // other part (an argument of a call the part is, a value a
        // non-owning field reads from) is owed on its own.
        (Some(1), _, Some(parts)) => parts.iter().try_for_each(|part| consumed(part, slots, facts)),
        (Some(1), _, _) => Ok(()),
        (Some(count), _, _) if count > 1 => Err((Invariant::DoubleRelease, at)),
        (None, Allow::Retained, _) if here.retained => Ok(()),
        (None, Allow::Unslotted(call), _) if !here.any && slots(call).adopted => Ok(()),
        // A literal arm of a conditional stored in a slot of its own
        // moved on into that slot, which releases what moved into
        // the literal.
        (None, _, Some(parts)) if held(at, slots, facts) => {
            parts.iter().try_for_each(|part| consumed(part, slots, facts))
        }
        // A literal released through its parts: a part emptied as it
        // moved in left its value in the literal, which nothing
        // releases.
        (None, _, Some(parts)) => parts.iter().try_for_each(|part| {
            if emptied_into(part, slots, facts) {
                Err((Invariant::MissingDrop, at))
            } else {
                settle(part, slots, facts)
            }
        }),
        _ => Err((Invariant::MissingDrop, at)),
    }
}

/// A part that moved into the literal leaves its own released slot
/// emptied at the position it moved, and what moved into it moved on
/// with it; a part that did not move in is owed as usual.
fn consumed(part: &Owed, slots: &dyn Fn(u32) -> Slots, facts: &Facts) -> Result<(), (Invariant, u32)> {
    let (at, parts) = match part {
        Owed::At(at, _) => (*at, None),
        Owed::Literal(at, _, parts) => (*at, Some(parts)),
    };
    if !facts.moved.contains_key(&at) {
        return settle(part, slots, facts);
    }
    let here = slots(at);
    if here.released.is_some() && !emptied_into(part, slots, facts) {
        return Err((Invariant::DoubleRelease, at));
    }
    parts.map_or(Ok(()), |parts| parts.iter().try_for_each(|part| consumed(part, slots, facts)))
}

/// True when the value at `at` is an arm, through nested
/// conditionals, of a conditional whose own slot is released once.
fn held(at: u32, slots: &dyn Fn(u32) -> Slots, facts: &Facts) -> bool {
    let mut at = at;
    while let Some(&conditional) = facts.arm_of.get(&at) {
        if slots(conditional).released == Some(1) {
            return true;
        }
        at = conditional;
    }
    false
}

/// True when a part moved into its literal and its owned slot is
/// emptied at the position it moved.
fn emptied_into(part: &Owed, slots: &dyn Fn(u32) -> Slots, facts: &Facts) -> bool {
    let at = match part {
        Owed::At(at, _) | Owed::Literal(at, _, _) => *at,
    };
    let Some(path) = facts.moved.get(&at) else {
        return false;
    };
    slots(at).cleared.iter().any(|cleared| path.as_ref().is_none_or(|path| path == cleared))
}
