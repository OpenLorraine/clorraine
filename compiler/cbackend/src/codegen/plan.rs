//! The planned ownership work the emitter writes.
//!
//! The front end decides, at every statement, terminator and nested value
//! with an ownership decision, the ordered operations that run there: which
//! old values are released or saved, which sources are emptied, whether a
//! store takes ownership. The emitter reads those operations at the site it
//! is writing and spells them; it never asks whether a type owns storage.

use clc_front::backend::ir::{OperandSite, Operation, Target};

use super::Emitter;

impl<'a> Emitter<'a> {
    /// The planned operations at `site` of the body being written.
    pub(super) fn planned(&self, site: &OperandSite) -> Option<&'a [Operation]> {
        self.body_plan?.operations(site)
    }

    /// The planned operations of the statement being written.
    pub(super) fn statement_plan(&self) -> Option<&'a [Operation]> {
        self.planned(self.stmt_site.as_ref()?)
    }

    /// The planned operations at the site of `value`, an operand of the body
    /// being written.
    pub(super) fn value_plan(&self, value: &clc_front::backend::ir::Value) -> Option<&'a [Operation]> {
        self.planned(self.sites.site(value)?)
    }

    /// Whether the store being written transfers ownership.
    pub(super) fn store_owned(&self) -> Option<bool> {
        self.store_ops.map(transfers)
    }

    /// A decision the plan makes at the store being written: a site the plan
    /// lists with no such operation does no such work.
    pub(super) fn planned_only(&self, planned: Option<bool>) -> bool {
        planned.unwrap_or(false)
    }

    /// A decision the plan makes where it covers the store being written.
    /// A store no plan entry reaches yet (one inside a module initializer, a
    /// return, or a nested field, element or arm store) keeps the emitter's
    /// own answer.
    pub(super) fn planned_or(&self, planned: Option<bool>, unplanned: impl FnOnce() -> bool) -> bool {
        planned.unwrap_or_else(unplanned)
    }
}

/// True when the operations transfer ownership: they release, save, stage,
/// compare or empty storage, or store a value they take over.
pub(super) fn transfers(ops: &[Operation]) -> bool {
    ops.iter().any(|op| !matches!(op, Operation::NoWork | Operation::Store { transfer: false, .. }))
}

/// True when the operations empty a source.
pub(super) fn clears(ops: &[Operation]) -> bool {
    ops.iter().any(|op| matches!(op, Operation::Clear { .. }))
}

/// True when the operations release the storage `target` names.
pub(super) fn releases(ops: &[Operation], target: impl Fn(&Target) -> bool) -> bool {
    ops.iter().any(|op| matches!(op, Operation::Release { target: released, .. } if target(released)))
}
