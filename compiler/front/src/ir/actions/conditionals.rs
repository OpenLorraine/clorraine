//! Owned conditionals and struct literals stored through statements.
//!
//! An owned conditional moves only its chosen arm into the destination, so
//! the work of each arm runs on that arm's path: the arm's store, and the
//! emptying of the arm's own sources. A store that keeps the destination's
//! old value in a save slot lets an arm that names the destination store the
//! saved value back and empty the save, so the save's release does nothing.
//! A `take` evaluated inside the conditional may consume part of the saved
//! storage through another spelling; the store then empties the consumed
//! range of the save before it is released.
//!
//! A struct literal with a field a C initializer cannot express is stored
//! field by field; such a literal is staged before the old value is released
//! when one of its fields may read that value.

use super::analysis::{value_moves_pointee, value_reads_base};
use super::{ArmEntry, ArmPlan, ConditionalPlan, Operation, Planner, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{Place, PlaceBase, Value, ValueKind};
use crate::types::TyKind;

/// Where the chosen arm of a conditional goes and what it may restore.
#[derive(Clone, Copy)]
pub(super) struct ArmDestination<'d> {
    /// The storage the arm is stored into, or `None` when a consumer (a
    /// callee, a return) takes the arm without a planned store.
    pub(super) target: Option<&'d Target>,
    /// The destination place whose old value is held in save slot 0, when
    /// the store saved it.
    pub(super) saved: Option<&'d Place>,
    /// True when the destination is reached through an element or a pointer,
    /// so a projected arm may name it through another spelling.
    pub(super) element: bool,
}

impl Planner<'_, '_, '_> {
    /// Records the per-arm plan of the conditional at `site`.
    pub(super) fn plan_arms(&mut self, site: &OperandSite, value: &Value, destination: ArmDestination<'_>) {
        let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        else {
            return;
        };
        let mut arms = Vec::new();
        for (step, arm) in [(1u32, then_value.as_ref()), (2, else_value.as_ref())] {
            let mut path = site.path.clone();
            path.push(step);
            self.leaf_arms(&Planner::operand(site, &path), arm, destination, &mut arms);
        }
        let consumed_range = destination.saved.is_some_and(|saved| {
            self.consumes_saved(condition, saved, false)
                || self.consumes_saved(then_value, saved, false)
                || self.consumes_saved(else_value, saved, false)
        });
        self.conditionals.insert(site.clone(), ConditionalPlan { arms, consumed_range });
    }

    /// Collects the leaf arms of a conditional arm, nested conditionals
    /// included.
    fn leaf_arms(&mut self, site: &OperandSite, arm: &Value, destination: ArmDestination<'_>, out: &mut Vec<ArmPlan>) {
        if let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &arm.kind
        {
            for (step, nested) in [(1u32, then_value.as_ref()), (2, else_value.as_ref())] {
                let mut path = site.path.clone();
                path.push(step);
                self.leaf_arms(&Planner::operand(site, &path), nested, destination, out);
            }
            return;
        }
        let store = |ops: &mut Vec<Operation>| {
            if let Some(target) = destination.target {
                ops.push(Operation::Store {
                    target: target.clone(),
                    transfer: true,
                });
            }
        };
        let mut operations = Vec::new();
        let names_destination = destination
            .saved
            .is_some_and(|saved| matches!(&arm.kind, ValueKind::Place(place) if place == saved));
        if names_destination {
            store(&mut operations);
            operations.push(Operation::Clear {
                target: Target::Saved(0),
            });
            out.push(ArmPlan {
                arm: site.clone(),
                entry: ArmEntry::Restore,
                operations,
            });
            return;
        }
        let entry = if destination.saved.is_some() && destination.element && arm_is_projected_place(arm) {
            if let Some(target) = destination.target {
                operations.push(Operation::CompareAddresses {
                    target: target.clone(),
                    source: arm_storage(site, arm),
                });
            }
            ArmEntry::RestoreWhenSameAddress
        } else {
            ArmEntry::Transfer
        };
        store(&mut operations);
        match &arm.kind {
            // A fresh call result has no source to empty.
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => {}
            ValueKind::StructLit { fields, .. } => {
                for (index, (_, field)) in fields.iter().enumerate() {
                    if value_moves_pointee(field) && self.owns(&self.value_type(field)) {
                        let mut path = site.path.clone();
                        path.push(index as u32);
                        operations.push(Operation::Clear {
                            target: Target::Pointee(Planner::operand(site, &path)),
                        });
                    }
                }
            }
            _ => self.source_clears(site, arm, &mut operations),
        }
        out.push(ArmPlan {
            arm: site.clone(),
            entry,
            operations,
        });
    }

    /// True when evaluating `value` may consume part of the storage `saved`
    /// names before the chosen arm is stored: an owning `take` inside a
    /// materialization, or a materialized place over the same base.
    fn consumes_saved(&self, value: &Value, saved: &Place, materialized: bool) -> bool {
        match &value.kind {
            ValueKind::Materialize {
                value: inner,
                move_outs,
                value_move_outs,
                ..
            } => {
                if !move_outs.is_empty() || !value_move_outs.is_empty() {
                    return true;
                }
                self.consumes_saved(inner, saved, true)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.consumes_saved(condition, saved, materialized)
                    || self.consumes_saved(then_value, saved, materialized)
                    || self.consumes_saved(else_value, saved, materialized)
            }
            ValueKind::Place(place) => materialized && place.base == saved.base,
            ValueKind::Member { base, .. } => self.consumes_saved(base, saved, materialized),
            ValueKind::Index { base, index } => {
                self.consumes_saved(base, saved, materialized) || self.consumes_saved(index, saved, materialized)
            }
            ValueKind::Unary { operand, .. } => self.consumes_saved(operand, saved, materialized),
            ValueKind::Binary { left, right, .. } => {
                self.consumes_saved(left, saved, materialized) || self.consumes_saved(right, saved, materialized)
            }
            ValueKind::Cast { value: inner, .. } => self.consumes_saved(inner, saved, materialized),
            ValueKind::Call { args, receiver, .. } => {
                receiver.as_deref().is_some_and(|receiver| self.consumes_saved(receiver, saved, materialized))
                    || args.iter().any(|arg| self.consumes_saved(arg, saved, materialized))
            }
            ValueKind::ClosureCall { callable, args } => {
                self.consumes_saved(callable, saved, materialized)
                    || args.iter().any(|arg| self.consumes_saved(arg, saved, materialized))
            }
            ValueKind::DiscardThen { effects, value: inner } => {
                self.consumes_saved(effects, saved, materialized) || self.consumes_saved(inner, saved, materialized)
            }
            ValueKind::StructLit { fields, .. } => {
                fields.iter().any(|(_, field)| self.consumes_saved(field, saved, materialized))
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.consumes_saved(element, saved, materialized))
                    || fill.as_deref().is_some_and(|fill| self.consumes_saved(fill, saved, materialized))
            }
            _ => false,
        }
    }

    /// True when a struct literal is stored field by field: it writes its
    /// fields out of declaration order, or a field is a fixed array, an owned
    /// conditional, a raw-pointee move, a deferred fill, or a nested literal
    /// or struct conditional that needs stores.
    pub(super) fn literal_needs_stores(&self, name: &str, fields: &[(String, Value)]) -> bool {
        if let Some(declared) = self.types.struct_fields(name) {
            let written: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
            let in_order: Vec<&str> = declared
                .iter()
                .map(|(field, _)| field.as_str())
                .filter(|field| written.contains(field))
                .collect();
            if written != in_order {
                return true;
            }
        }
        fields.iter().any(|(_, field)| {
            let field_ty = self.value_type(field);
            if field_ty.is_fixed_array()
                || (self.owns(&field_ty)
                    && (matches!(field.kind, ValueKind::Conditional { .. }) || value_moves_pointee(field)))
            {
                return true;
            }
            if has_deferred_fill(field) {
                return true;
            }
            match &field.kind {
                ValueKind::StructLit { name, fields } => self.literal_needs_stores(name, fields),
                ValueKind::Conditional {
                    then_value,
                    else_value,
                    ..
                } => self.struct_conditional_needs_stores(&field_ty, then_value, else_value),
                _ => false,
            }
        })
    }

    /// True when a struct conditional of a duplicable type stores per arm
    /// because an arm is a literal that needs stores.
    fn struct_conditional_needs_stores(&self, ty: &crate::types::Ty, then_value: &Value, else_value: &Value) -> bool {
        if !matches!(ty.kind, TyKind::Struct(..)) {
            return false;
        }
        [then_value, else_value].into_iter().any(|arm| match &arm.kind {
            ValueKind::StructLit { name, fields } => self.literal_needs_stores(name, fields),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.struct_conditional_needs_stores(ty, then_value, else_value),
            _ => false,
        })
    }

    /// The operations of an owned struct literal stored field by field into
    /// `target`: the old value is released before the fields are stored, or
    /// after the literal is staged when a field may read it. Each owned
    /// conditional field moves its chosen arm, and a raw-pointee field empties
    /// its pointee.
    pub(super) fn plan_literal_store(
        &mut self,
        site: &OperandSite,
        target: &Place,
        fields: &[(String, Value)],
        recipe: super::RecipeId,
    ) -> Vec<Operation> {
        let place = Target::Place(target.clone());
        let reads_target = fields
            .iter()
            .any(|(_, field)| value_reads_base(field, target) || !self.store_value_is_stable(target, field));
        let mut ops = Vec::new();
        if reads_target {
            ops.push(Operation::Stage { slot: 0 });
        }
        ops.push(Operation::Release {
            target: place.clone(),
            recipe,
        });
        ops.push(Operation::Store {
            target: place,
            transfer: true,
        });
        self.plan_literal_fields(site, target, fields, &mut ops);
        ops
    }

    /// The per-field work of a literal stored field by field into `target`.
    pub(super) fn plan_literal_fields(
        &mut self,
        site: &OperandSite,
        target: &Place,
        fields: &[(String, Value)],
        ops: &mut Vec<Operation>,
    ) {
        for (index, (name, field)) in fields.iter().enumerate() {
            let mut path = site.path.clone();
            path.push(index as u32);
            let field_site = Planner::operand(site, &path);
            if !self.owns(&self.value_type(field)) {
                continue;
            }
            if matches!(field.kind, ValueKind::Conditional { .. }) {
                let mut field_place = target.clone();
                field_place.projections.push(crate::ir::Projection::Field(name.clone()));
                field_place.ty = self.value_type(field);
                let destination = Target::Place(field_place);
                self.plan_arms(
                    &field_site,
                    field,
                    ArmDestination {
                        target: Some(&destination),
                        saved: None,
                        element: false,
                    },
                );
            } else if value_moves_pointee(field) {
                ops.push(Operation::Clear {
                    target: Target::Pointee(field_site),
                });
            }
        }
    }
}

/// The storage a projected arm addresses, for a runtime comparison.
fn arm_storage(site: &OperandSite, arm: &Value) -> Target {
    match super::exits::projected_place(arm) {
        Some(place) => Target::Place(place),
        None => Target::Pointee(site.clone()),
    }
}

/// True when an arm is a projection that may name the destination through
/// another index or alias spelling.
fn arm_is_projected_place(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Member { .. } | ValueKind::Index { .. } => true,
        ValueKind::Place(place) => !place.projections.is_empty() || matches!(place.base, PlaceBase::DerefTemp { .. }),
        _ => false,
    }
}

/// True when a value carries a fill or move-out deferred to its own turn.
fn has_deferred_fill(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Materialize { .. } => true,
        ValueKind::Member { base, .. } => has_deferred_fill(base),
        ValueKind::Index { base, index } => has_deferred_fill(base) || has_deferred_fill(index),
        ValueKind::Unary { operand, .. } => has_deferred_fill(operand),
        ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| has_deferred_fill(field)),
        _ => false,
    }
}
