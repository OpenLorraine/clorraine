//! The planned ownership work the emitter writes.
//!
//! The front end decides, at every statement, terminator and nested value
//! with an ownership decision, the ordered operations that run there: which
//! old values are released or saved, which sources are emptied, whether a
//! store takes ownership. The emitter reads those operations at the site it
//! is writing and spells them; it never asks whether a type owns storage.

use clc_front::backend::ir::{
    DiscardForm, MovePlan, OperandSite, Operation, Place, PlaceBase, RecipeId, Target, Value,
};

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

    /// The move fact of `value` at its operand site.
    pub(super) fn value_move_plan(&self, value: &Value) -> Option<&'a MovePlan> {
        let site = self.sites.site(value)?;
        self.body_plan?.move_plan(site)
    }

    /// True when `value` reads existing storage a move empties.
    pub(super) fn move_has_storage_root(&self, value: &Value) -> bool {
        self.sites
            .site(value)
            .zip(self.body_plan)
            .and_then(|(site, plan)| plan.move_plan(site).map(|fact| fact.has_storage_root(site)))
            .unwrap_or(false)
    }

    /// True when `value` is a projection chain rooted at a raw dereference.
    pub(super) fn move_moves_pointee(&self, value: &Value) -> bool {
        self.sites
            .site(value)
            .zip(self.body_plan)
            .and_then(|(site, plan)| plan.move_plan(site).map(|fact| fact.moves_pointee(site)))
            .unwrap_or(false)
    }

    /// True when `value` names projected storage.
    pub(super) fn move_is_projected_place(&self, value: &Value) -> bool {
        self.value_move_plan(value)
            .is_some_and(|fact| fact.is_projected_place())
    }

    /// True when `value` may read the destination it overwrites (broad).
    pub(super) fn move_reads_target(&self, value: &Value) -> bool {
        self.sites
            .site(value)
            .zip(self.body_plan)
            .is_some_and(|(site, plan)| plan.reads_target(site))
    }

    /// True when `value` names the destination storage itself (precise).
    pub(super) fn move_self_reads_target(&self, value: &Value) -> bool {
        self.sites
            .site(value)
            .zip(self.body_plan)
            .is_some_and(|(site, plan)| plan.self_reads_target(site))
    }

    /// True when the statement's value reads the destination base.
    pub(super) fn statement_reads_base(&self) -> bool {
        self.body_plan
            .zip(self.stmt_site.as_ref())
            .is_some_and(|(plan, site)| plan.reads_base(site))
    }

    /// True when `value` carries a deferred fill.
    pub(super) fn move_has_deferred_fill(&self, value: &Value) -> bool {
        self.sites
            .site(value)
            .zip(self.body_plan)
            .is_some_and(|(site, plan)| plan.has_deferred_fill(site))
    }

    /// True when `value` names stable storage.
    pub(super) fn move_is_stable_storage(&self, value: &Value) -> bool {
        self.sites
            .site(value)
            .zip(self.body_plan)
            .is_some_and(|(site, plan)| plan.is_stable_storage(site))
    }

    /// True when `value` names existing storage.
    pub(super) fn move_names_storage(&self, value: &Value) -> bool {
        self.sites
            .site(value)
            .zip(self.body_plan)
            .is_some_and(|(site, plan)| plan.names_storage(site))
    }

    /// True when `value` is a stable alias source.
    pub(super) fn move_is_stable_alias_source(&self, value: &Value) -> bool {
        self.sites
            .site(value)
            .zip(self.body_plan)
            .is_some_and(|(site, plan)| plan.is_stable_alias_source(site))
    }

    /// The discard form of the statement being written.
    pub(super) fn discard_form(&self) -> Option<DiscardForm> {
        self.body_plan?.discard_form(self.stmt_site.as_ref()?)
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


/// True when a planned release names `place`: the place itself, or the
/// compiler temporary it roots at.
pub(super) fn releases_place(target: &Target, place: &Place) -> bool {
    match target {
        Target::Place(released) => released == place,
        Target::Temp(temp) => place.projections.is_empty() && place.base == PlaceBase::Temp(*temp),
        _ => false,
    }
}
