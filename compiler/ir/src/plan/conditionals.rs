//! Where the work of a conditional arm's literal fields runs.

use super::{ArmPlan, BodyPlan, Operation, Target};
use crate::concrete::OperandSite;

/// The operations of one field of a nested literal stored field by field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldRange {
    /// The field's operand path.
    pub path: Vec<u32>,
    /// Its first operation index.
    pub start: usize,
    /// The index after its last operation.
    pub end: usize,
}

impl ArmPlan {
    /// The storage the arm stores its value into: the first store that does
    /// not fill a field of a literal arm built in its own storage.
    pub fn destination_store(&self) -> Option<&Target> {
        self.operations.iter().find_map(|op| match op {
            Operation::Store { target: Target::Pointee(site), .. }
                if site.path.len() > self.arm.path.len() && site.path.starts_with(&self.arm.path) =>
            {
                None
            }
            Operation::Store { target, .. } => Some(target),
            _ => None,
        })
    }

    /// Where the planned work of a site nested in this arm runs among the
    /// arm's operations, when the arm is a struct literal: the literal's
    /// fields are written in turn, so the work runs within the operations of
    /// the field it lies in. Work that fills a temporary the field empties
    /// runs right before that emptying, as an array literal's elements are
    /// each written and emptied in turn. Other work runs right before the
    /// field's save or store into the arm's storage (a field built there
    /// releases what that storage held before its value is evaluated) or
    /// before the field's first emptying, and after them when the field has
    /// neither, before the next field's work. `None` runs it before the
    /// arm's own operations; the operation count runs it after all of them.
    pub fn nested_work_position(&self, plan: &BodyPlan, nested: &OperandSite) -> Option<usize> {
        if self.fields.is_empty() || nested.path.len() <= self.arm.path.len() || !nested.path.starts_with(&self.arm.path) {
            return None;
        }
        // The deepest field holding the site: a field of a nested literal
        // stored field by field, or one of the arm literal's own.
        if let Some(range) = deepest_field(&self.inner, nested) {
            return Some(field_work_position(plan, &self.operations, range, nested));
        }
        let index = nested.path[self.arm.path.len()] as usize;
        let (start, end) = (*self.fields.get(index)?, *self.fields.get(index + 1)?);
        let field = FieldRange { path: nested.path[..=self.arm.path.len()].to_vec(), start, end };
        Some(field_work_position(plan, &self.operations, &field, nested))
    }
}

/// The deepest of `ranges` whose field holds the site `nested`.
pub fn deepest_field<'r>(ranges: &'r [FieldRange], nested: &OperandSite) -> Option<&'r FieldRange> {
    ranges
        .iter()
        .filter(|range| nested.path.len() > range.path.len() && nested.path.starts_with(&range.path))
        .max_by_key(|range| range.path.len())
}

/// Where the planned work of the site `nested`, inside the literal field
/// `field` whose operations lie in `operations`, runs: see
/// [`ArmPlan::nested_work_position`].
pub fn field_work_position(plan: &BodyPlan, operations: &[Operation], field: &FieldRange, nested: &OperandSite) -> usize {
    let (start, end) = (field.start, field.end);
    let range = &operations[start..end];
    let filled: Vec<u32> = plan
        .operations(nested)
        .unwrap_or_default()
        .iter()
        .filter_map(|op| match op {
            Operation::Store { target: Target::Temp(temp), .. } => Some(*temp),
            _ => None,
        })
        .collect();
    let emptied = range
        .iter()
        .position(|op| matches!(op, Operation::Clear { target: Target::Temp(temp) } if filled.contains(temp)));
    let at = emptied.or_else(|| {
        range.iter().position(|op| match op {
            Operation::SaveOld { target: Target::Pointee(site), .. } | Operation::Store { target: Target::Pointee(site), .. } => {
                site.path.starts_with(&field.path)
            }
            Operation::Clear { .. } => true,
            _ => false,
        })
    });
    at.map_or(end, |at| start + at)
}
