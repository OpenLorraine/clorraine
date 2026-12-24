//! The plan's indexes into its own operation lists.
//!
//! The emitter reads the operations of a nested part of a store (a literal
//! field, an array element, a moved source) and of each field of a literal
//! stored field by field through two indexes the planner keeps beside the
//! operation lists. A range that leaves its list, or names other operations
//! than its part's, makes the emitter write another part's work, or none.
//!
//! The planner records a value's parts one after another in the list that
//! plans the enclosing store, each part right after its previous sibling, and
//! an enclosing part ends with its last nested part. It also keeps, for each
//! group of sibling parts in a list, the extent the group covered as its
//! parts were planned. So:
//!
//! - every part's range lies inside its owner's list;
//! - a part starts where its previous sibling ends;
//! - the parts of each sibling group tile the extent the group covered, so
//!   the last part of a list, and a part alone in its group, are bounded
//!   too;
//! - a nested part lies inside its enclosing part, which ends where its last
//!   nested part ends;
//! - every field range lies inside its site's list and names exactly the
//!   range of that field's part.

use std::collections::{HashMap, HashSet};

use super::{Invariant, Violation};
use crate::ir::actions::BodyPlan;
use clc_ir::build::PartEntry;
use crate::ir::concrete::{OperandSite, Position};

/// Checks the part and field indexes of one body's plan.
pub(super) fn check(function: &str, plan: &BodyPlan) -> Result<(), Violation> {
    let report = |site: &OperandSite| Violation {
        invariant: Invariant::InvalidCleanupContinuation,
        function: function.to_owned(),
        position: format!("{} part {:?}", position(site), site.path),
    };
    let parts: Vec<PartEntry<'_>> = plan.part_ranges().collect();
    let by_site: HashMap<&OperandSite, usize> = parts.iter().enumerate().map(|(at, part)| (part.site, at)).collect();
    let mut groups: HashMap<((bool, &OperandSite), &OperandSite, bool), Vec<usize>> = HashMap::new();
    for (at, part) in parts.iter().enumerate() {
        groups.entry((part.owner, &part.group, part.lone)).or_default().push(at);
    }
    for part in &parts {
        let Some(operations) = part.operations else {
            return Err(report(part.site));
        };
        if part.start > part.end || part.end > operations.len() {
            return Err(report(part.site));
        }
        if let Some((&index, parent)) = part.site.path.split_last() {
            if index > 0 {
                let mut previous = parent.to_vec();
                previous.push(index - 1);
                let previous = OperandSite { block: part.site.block, position: part.site.position, path: previous };
                let sibling = by_site.get(&previous).map(|at| &parts[*at]).filter(|sibling| sibling.owner == part.owner);
                if sibling.is_some_and(|sibling| sibling.end != part.start) {
                    return Err(report(part.site));
                }
            }
        }
        // The parts whose group is this part's own operand are nested in it.
        let nested: Vec<&PartEntry<'_>> =
            groups.get(&(part.owner, part.site, false)).into_iter().flatten().map(|at| &parts[*at]).collect();
        if nested.iter().any(|child| child.start < part.start || child.end > part.end) {
            return Err(report(part.site));
        }
        if nested.iter().map(|child| child.end).max().is_some_and(|last| last != part.end) {
            return Err(report(part.site));
        }
    }
    // Each sibling group tiles the extent it covered when it was planned.
    for (owner, group, lone, start, end) in plan.part_regions() {
        let Some(members) = groups.get(&(owner, group, lone)) else {
            return Err(report(group));
        };
        let mut members: Vec<&PartEntry<'_>> = members.iter().map(|at| &parts[*at]).collect();
        members.sort_by_key(|part| (part.start, part.end));
        let mut next = start;
        for part in &members {
            if part.start != next {
                return Err(report(part.site));
            }
            next = part.end;
        }
        if next != end {
            return Err(report(members.last().map_or(group, |part| part.site)));
        }
    }
    // Every indexed part belongs to a group whose extent was recorded.
    let regions: HashSet<_> = plan.part_regions().map(|(owner, group, lone, _, _)| (owner, group, lone)).collect();
    if let Some(stray) = parts.iter().find(|part| !regions.contains(&(part.owner, &part.group, part.lone))) {
        return Err(report(stray.site));
    }
    for (site, ranges) in plan.field_range_sites() {
        let Some(operations) = plan.operations(site) else {
            return Err(report(site));
        };
        for range in ranges {
            let field = OperandSite { block: site.block, position: site.position, path: range.path.clone() };
            let part = by_site.get(&field).map(|at| &parts[*at]);
            let same = part.is_some_and(|part| part.owner == (false, site) && part.start == range.start && part.end == range.end);
            if range.start > range.end || range.end > operations.len() || !same {
                return Err(report(&field));
            }
        }
    }
    Ok(())
}

/// The report position of a site.
fn position(site: &OperandSite) -> String {
    match site.position {
        Position::Statement(index) => format!("block {} statement {index}", site.block),
        Position::Terminator => format!("block {} terminator", site.block),
    }
}
