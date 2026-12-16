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
    /// In a body, a store the plan lists with no such operation does no such
    /// work. A module initializer has no body plan: `unplanned` answers from
    /// the initializer's plan.
    pub(super) fn planned_or(&self, planned: Option<bool>, unplanned: impl FnOnce() -> bool) -> bool {
        match planned {
            Some(planned) => planned,
            None if self.body_plan.is_none() => unplanned(),
            None => false,
        }
    }

    /// True when the plan of the module initializer being written takes over
    /// an owner made at the occurrence of `value`: it registers a slot there
    /// to release.
    pub(super) fn init_takes_over(&self, value: &clc_front::backend::ir::Value) -> bool {
        let Some(occurrence) = value.occurrence else {
            return false;
        };
        self.init_plan.is_some_and(|plan| plan.registered().iter().any(|slot| slot.occurrence == occurrence))
    }

    /// True when the value at the occurrence of `value` carries an owner the
    /// module initializer being written accounts for: its plan names the
    /// recipe that releases it. A value of no initializer expression carries
    /// none.
    pub(super) fn init_carries_owner(&self, value: &clc_front::backend::ir::Value) -> bool {
        let Some(occurrence) = value.occurrence else {
            return false;
        };
        self.init_plan.is_some_and(|plan| plan.release_at(occurrence).is_some())
    }

    /// The pin the plan of the module initializer being written makes of
    /// the operand `value`: it evaluates it into a slot of its own ahead of
    /// the later operands.
    pub(super) fn init_pin(&self, value: &clc_front::backend::ir::Value) -> Option<&'a clc_front::backend::ir::InitPin> {
        self.init_plan?.pins().iter().find(|pin| pin.occurrence.is_some() && pin.occurrence == value.occurrence)
    }

    /// True when the plan of the module initializer being written empties
    /// the position of an init local that `source` reads, once its value
    /// has moved into other storage.
    pub(super) fn init_empties(&self, source: &clc_front::backend::ir::Value) -> bool {
        let Some((local, path)) = super::program::init_source_position(source) else {
            return false;
        };
        let Some(occurrence) = self.init_local_occurrences.get(&local) else {
            return false;
        };
        self.init_plan
            .is_some_and(|plan| plan.emptyings().iter().any(|emptying| emptying.occurrence == *occurrence && emptying.path == path))
    }

    /// True when the plan of the module initializer being written empties a
    /// position some part of `value` read once the value has moved on: an
    /// init local or a position of one, here or in a field of a literal or
    /// an arm of a conditional.
    pub(super) fn init_moves_sources(&self, value: &clc_front::backend::ir::Value) -> bool {
        use clc_front::backend::ir::ValueKind;
        match &value.kind {
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| self.init_moves_sources(field)),
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.init_moves_sources(then_value) || self.init_moves_sources(else_value)
            }
            _ => self.init_empties(value),
        }
    }

    /// True when the plan of the module initializer being written stores the
    /// value at the occurrence of `value` through a save of the
    /// destination's old value it then releases: an owned conditional moved
    /// into a field or element.
    pub(super) fn init_saves(&self, value: &clc_front::backend::ir::Value) -> bool {
        let Some(occurrence) = value.occurrence else {
            return false;
        };
        self.init_plan
            .is_some_and(|plan| plan.saves().iter().any(|save| save.released && save.occurrence == Some(occurrence)))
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
