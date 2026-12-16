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
//! an enclosing part ends with its last nested part. So:
//!
//! - every part's range lies inside its owner's list;
//! - a part starts where its previous sibling ends;
//! - a nested part lies inside its enclosing part, which ends where its last
//!   nested part ends;
//! - every field range lies inside its site's list and names exactly the
//!   range of that field's part.

use std::collections::HashMap;

use super::{Invariant, Violation};
use crate::ir::actions::BodyPlan;
use crate::ir::concrete::{OperandSite, Position};

/// One part's entry: its site, the list it indexes, the planned site that
/// owns that list (`None` for a conditional arm), and its range.
type Part<'p> = (&'p OperandSite, Option<&'p [crate::ir::actions::Operation]>, Option<&'p OperandSite>, usize, usize);

/// Checks the part and field indexes of one body's plan.
pub(super) fn check(function: &str, plan: &BodyPlan) -> Result<(), Violation> {
    let report = |site: &OperandSite| Violation {
        invariant: Invariant::InvalidCleanupContinuation,
        function: function.to_owned(),
        position: format!("{} part {:?}", position(site), site.path),
    };
    let parts: Vec<Part<'_>> = plan.part_ranges().collect();
    // Two parts index one list when they share the owner and its operations.
    let same_list = |one: &Part<'_>, two: &Part<'_>| one.2 == two.2 && one.1.map(<[_]>::as_ptr) == two.1.map(<[_]>::as_ptr);
    let by_site: HashMap<&OperandSite, usize> = parts.iter().enumerate().map(|(at, part)| (part.0, at)).collect();
    let mut children: HashMap<OperandSite, Vec<usize>> = HashMap::new();
    for (at, part) in parts.iter().enumerate() {
        if let Some((_, parent)) = part.0.path.split_last() {
            let parent = OperandSite { block: part.0.block, position: part.0.position, path: parent.to_vec() };
            children.entry(parent).or_default().push(at);
        }
    }
    for part in &parts {
        let (site, operations, _, start, end) = part;
        let Some(operations) = operations else {
            return Err(report(site));
        };
        if start > end || *end > operations.len() {
            return Err(report(site));
        }
        if let Some((&index, parent)) = site.path.split_last() {
            if index > 0 {
                let mut previous = parent.to_vec();
                previous.push(index - 1);
                let previous = OperandSite { block: site.block, position: site.position, path: previous };
                let sibling = by_site.get(&previous).map(|at| &parts[*at]).filter(|sibling| same_list(part, sibling));
                if sibling.is_some_and(|sibling| sibling.4 != *start) {
                    return Err(report(site));
                }
            }
        }
        let nested: Vec<&Part<'_>> =
            children.get(*site).into_iter().flatten().map(|at| &parts[*at]).filter(|child| same_list(part, child)).collect();
        if nested.iter().any(|child| child.3 < *start || child.4 > *end) {
            return Err(report(site));
        }
        if nested.iter().map(|child| child.4).max().is_some_and(|last| last != *end) {
            return Err(report(site));
        }
    }
    for (site, ranges) in plan.field_range_sites() {
        let Some(operations) = plan.operations(site) else {
            return Err(report(site));
        };
        for range in ranges {
            let field = OperandSite { block: site.block, position: site.position, path: range.path.clone() };
            let part = by_site.get(&field).map(|at| &parts[*at]);
            let same = part.is_some_and(|part| part.2 == Some(site) && part.3 == range.start && part.4 == range.end);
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
