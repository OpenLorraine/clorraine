//! The planned ownership work the emitter writes.
//!
//! The front end decides, at every statement, terminator and nested value
//! with an ownership decision, the ordered operations that run there: which
//! old values are released or saved, which sources are emptied, whether a
//! store takes ownership. The emitter reads those operations at the site it
//! is writing and spells them; it never asks whether a type owns storage.

use clc_front::backend::ir::{OperandSite, Operation, RecipeId, Target};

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

    /// A decision the plan makes at the store being written.
    ///
    /// A store the plan lists with no such operation does no such work; the
    /// fallback is retained only for callers without a planned decision and
    /// returns false, because a concrete body plan supplies every move fact.
    pub(super) fn planned_or(&self, planned: Option<bool>, unplanned: impl FnOnce() -> bool) -> bool {
        let _ = unplanned;
        planned.unwrap_or(false)
    }

    /// Fallback owner check for an unplanned store; the concrete plan supplies
    /// the real transfer decision.
    pub(super) fn init_carries_owner(&self, _value: &clc_front::backend::ir::Value) -> bool {
        false
    }

    /// Fallback source-move check for an unplanned store; the concrete plan
    /// supplies the real transfer decision.
    pub(super) fn init_moves_sources(&self, _value: &clc_front::backend::ir::Value) -> bool {
        false
    }

    /// Fallback save check for an unplanned store; the concrete plan supplies
    /// the real transfer decision.
    pub(super) fn init_saves(&self, _value: &clc_front::backend::ir::Value) -> bool {
        false
    }

    /// The planned cleanup of the exit that leaves `scope` at `at`: the
    /// marker that announces it, or a statement of an exit without one.
    pub(super) fn exit_cleanup(&self, scope: usize, at: (usize, usize)) -> Option<&'a clc_front::backend::ir::ExitCleanup> {
        self.body_plan?
            .cleanups()
            .iter()
            .filter(|cleanup| cleanup.scope == scope && cleanup.at.block == at.0 && cleanup.at.index <= at.1 + 1)
            .max_by_key(|cleanup| cleanup.at.index)
    }

    /// The planned operations that store or empty the nested value `value`
    /// of the store being written: a literal field, an array element or row,
    /// or a source a literal, an array or an arm moves.
    pub(super) fn part_plan(&self, value: &clc_front::backend::ir::Value) -> Option<&'a [Operation]> {
        self.body_plan?.part(self.sites.site(value)?)
    }

    /// Whether the nested value `value` moves into the store being written:
    /// an owned conditional has an arm plan, and any other value's part
    /// transfers or empties a source.
    pub(super) fn part_owned(&self, value: &clc_front::backend::ir::Value) -> Option<bool> {
        let plan = self.body_plan?;
        if matches!(value.kind, clc_front::backend::ir::ValueKind::Conditional { .. })
            && self.sites.site(value).is_some_and(|site| plan.conditional(site).is_some())
        {
            return Some(true);
        }
        self.part_plan(value).map(transfers)
    }

    /// The plan of the conditional arm `value`.
    pub(super) fn arm_plan(&self, value: &clc_front::backend::ir::Value) -> Option<&'a clc_front::backend::ir::ArmPlan> {
        self.body_plan?.arm(self.sites.site(value)?)
    }

    /// The per-arm plan of the owned conditional whose arm is `arm`.
    pub(super) fn conditional_of_arm(&self, arm: &clc_front::backend::ir::Value) -> Option<&'a clc_front::backend::ir::ConditionalPlan> {
        let mut site = self.sites.site(arm)?.clone();
        site.path.pop()?;
        self.body_plan?.conditional(&site)
    }

    /// The per-arm plan of the owned conditional `value`.
    pub(super) fn conditional_plan(&self, value: &clc_front::backend::ir::Value) -> Option<&'a clc_front::backend::ir::ConditionalPlan> {
        self.body_plan?.conditional(self.sites.site(value)?)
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

/// The recipe of the first planned release of the storage `target` names.
pub(super) fn released_recipe(ops: &[Operation], target: impl Fn(&Target) -> bool) -> Option<RecipeId> {
    ops.iter().find_map(|op| match op {
        Operation::Release { target: released, recipe } if target(released) => Some(*recipe),
        _ => None,
    })
}

/// True when the operations release the storage `target` names.
pub(super) fn releases(ops: &[Operation], target: impl Fn(&Target) -> bool) -> bool {
    ops.iter().any(|op| matches!(op, Operation::Release { target: released, .. } if target(released)))
}
