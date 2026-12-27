//! The storage a struct literal with no place of its own is built in.
//!
//! A literal arm of an assigned owned conditional is built field by field in
//! an arm local, which then moves into the destination whole. The emitter
//! copies the local into the destination without emptying it, so after the
//! hand-over the local is dead: releasing it again releases the value the
//! destination now holds. A release of built storage the plan never fills
//! releases a value the storage does not own, and every field the literal
//! can only fill through a store (an owned conditional or fixed-array field)
//! must be stored before the hand-over, or its value is lost.

use super::ops::Step;
use super::recipes::owns;
use super::sites::SiteRun;
use super::state::{Key, Places, Root, MOVED};
use super::{Invariant, Violation};
use crate::ir::actions::{ArmPlan, Operation, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{Value, ValueKind};

impl SiteRun<'_, '_> {
    /// Checks an operation against the built storage of the statement: no
    /// operation may name storage already handed over, and a release of
    /// built storage needs a store into it among `ops`.
    pub(super) fn check_built(&self, path: &[u32], ops: &[Operation], step: &Step<'_>) -> Result<(), Violation> {
        let Some(target) = target_of(step.op) else {
            return Ok(());
        };
        let key = self.checker.target_key(path, target).map(|(key, _)| key);
        if let Some(Key { root: Root::Built(root), .. }) = &key {
            if self.handed.borrow().contains(root) {
                let invariant = match step.op {
                    Operation::Release { .. } => Invariant::DoubleRelease,
                    _ => Invariant::ReadAfterMove,
                };
                return Err(self.violation(invariant));
            }
        }
        let (Operation::Release { .. }, Target::Pointee(site)) = (step.op, target) else {
            return Ok(());
        };
        if !self.in_literal(site) {
            return Ok(());
        }
        // A field that reads storage (a projection or a dereference) names
        // that storage, which a literal's own work never releases. Before a
        // store into the field, the target is the field itself.
        let filled_next = step.later.iter().any(|op| matches!(op, Operation::Store { target: stored, .. } if stored == target));
        let Some(key) = key else {
            if filled_next {
                return Ok(());
            }
            return Err(self.violation(Invariant::DoubleRelease));
        };
        let filled = ops.iter().any(|op| match op {
            Operation::Store { target, .. } => self.checker.target_key(path, target).is_some_and(|(stored, _)| {
                stored.root == key.root && (stored.fields.starts_with(&key.fields) || key.fields.starts_with(&stored.fields))
            }),
            _ => false,
        });
        if filled {
            Ok(())
        } else {
            Err(self.violation(Invariant::DoubleRelease))
        }
    }

    /// Requires an arm built in its own storage to have stored every field
    /// only a store can fill before it moves into the destination.
    pub(super) fn check_built_fields(&self, arm: &ArmPlan, before: &[Operation]) -> Result<(), Violation> {
        let Some(value) = self.checker.value_at(arm.arm.block, arm.arm.position, &arm.arm.path) else {
            return Ok(());
        };
        let mut expected = Vec::new();
        self.store_filled_fields(&arm.arm, value, &mut expected);
        for field in expected {
            let stored = before
                .iter()
                .any(|op| matches!(op, Operation::Store { target: Target::Pointee(site), .. } if *site == field));
            if !stored {
                return Err(self.violation(Invariant::MissingDrop));
            }
        }
        Ok(())
    }

    /// The field sites of the literal at `site`, at any depth, that only a
    /// store fills: an owned conditional field and an owned fixed-array
    /// field.
    fn store_filled_fields(&self, site: &OperandSite, value: &Value, out: &mut Vec<OperandSite>) {
        let ValueKind::StructLit { fields, .. } = &value.kind else {
            return;
        };
        for (index, (_, field)) in fields.iter().enumerate() {
            let mut field_site = site.clone();
            field_site.path.push(index as u32);
            let ty = self.checker.slots.value_type(field);
            if !owns(self.checker.types, &ty) {
                continue;
            }
            if matches!(field.kind, ValueKind::Conditional { .. }) || ty.is_fixed_array() {
                out.push(field_site);
            } else {
                self.store_filled_fields(&field_site, field, out);
            }
        }
    }

    /// Moves a literal built in its own storage into the destination it was
    /// stored into: each built field's states become the destination
    /// field's, and the built storage is left moved and dead.
    pub(super) fn hand_over_built(&self, path: &[u32], built: &Key, target: &Target, places: &mut Places) {
        if let Some((destination, false)) = self.checker.target_key(path, target) {
            for (fields, states) in places.below(built) {
                let mut key = destination.clone();
                key.fields.extend(fields);
                places.set(&key, states);
            }
        }
        places.set(built, MOVED);
        if let Root::Built(root) = &built.root {
            self.handed.borrow_mut().push(root.clone());
        }
    }

    /// True when the site is a struct literal or one of its fields.
    fn in_literal(&self, site: &OperandSite) -> bool {
        let literal = |path: &[u32]| {
            self.checker.value_at(site.block, site.position, path).is_some_and(|value| self.checker.builds_struct(value))
        };
        literal(&site.path) || site.path.split_last().is_some_and(|(_, parent)| literal(parent))
    }
}

/// The storage an operation names, when it names one.
fn target_of(op: &Operation) -> Option<&Target> {
    match op {
        Operation::Release { target, .. }
        | Operation::Clear { target }
        | Operation::Store { target, .. }
        | Operation::SaveOld { target, .. } => Some(target),
        _ => None,
    }
}
