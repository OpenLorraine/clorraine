//! Discarded values.
//!
//! A discarded expression statement usually owns nothing of its own: an owned
//! call result or literal leaf is bound to a statement temporary that the
//! statement's release frees. A discarded value that has no C expression
//! result is evaluated into a statement-local destination instead, and that
//! destination is released here: a literal with a field only a statement
//! store can fill, a fixed-array call or closure call (which return through a
//! hidden destination), a fixed-array conditional with a fresh arm, and a
//! struct conditional whose arms are all fresh. An arm that reads an owning
//! place stays a read, because copying it into the destination would release
//! the caller's storage.

use super::{Operation, Planner, PlanningError, Target};
use crate::ast::UnaryOp;
use crate::ir::concrete::OperandSite;
use crate::ir::{Value, ValueKind};
use crate::types::TyKind;

/// The leaf arms of a conditional with their operand sites, nested
/// conditionals flattened.
pub(super) fn conditional_leaves<'v>(site: &OperandSite, value: &'v Value, out: &mut Vec<(OperandSite, &'v Value)>) {
    if let ValueKind::Conditional {
        then_value, else_value, ..
    } = &value.kind
    {
        for (step, arm) in [(1u32, then_value.as_ref()), (2, else_value.as_ref())] {
            let mut path = site.path.clone();
            path.push(step);
            conditional_leaves(&Planner::operand(site, &path), arm, out);
        }
    } else {
        out.push((site.clone(), value));
    }
}

impl Planner<'_, '_, '_> {
    /// One discard's operations: the release of its statement-local
    /// destination, or no work.
    pub(super) fn plan_discard(&mut self, site: &OperandSite, value: &Value) -> Result<Vec<Operation>, PlanningError> {
        let ty = self.value_type(value);
        // A discarded struct conditional with an arm that reads an owning
        // place runs only each arm's guards: a fill the guard walk does not
        // reach is never written.
        if let ValueKind::Conditional {
            then_value, else_value, ..
        } = &value.kind
        {
            if matches!(ty.kind, TyKind::Struct(..))
                && !(self.struct_arm_discard_safe(then_value) && self.struct_arm_discard_safe(else_value))
            {
                let value_site = Planner::operand(site, &[0]);
                for (arm, value) in [(1u32, then_value), (2, else_value)] {
                    for relative in crate::ir::guard_unwritten_fills(value) {
                        let mut path = value_site.path.clone();
                        path.push(arm);
                        path.extend(relative);
                        self.unwritten_fills.insert(Planner::operand(site, &path));
                    }
                }
            }
        }
        // A discarded literal with no statement-local destination runs only
        // its guards, so a fill the guard walk does not reach (inside a
        // field's conditional arm, for one) is never written either (#312).
        let guards_only = match &value.kind {
            ValueKind::StructLit { fields, .. } => !self.field_needs_stores(fields),
            ValueKind::ArrayLit { .. } => true,
            _ => false,
        };
        if guards_only {
            let value_site = Planner::operand(site, &[0]);
            for relative in crate::ir::guard_unwritten_fills(value) {
                let mut path = value_site.path.clone();
                path.extend(relative);
                self.unwritten_fills.insert(Planner::operand(site, &path));
            }
        }
        let destination = self.discard_has_destination(value, &ty);
        let form = if !destination {
            super::DiscardForm::Value
        } else if ty.is_fixed_array() {
            super::DiscardForm::FixedArrayDestination
        } else {
            super::DiscardForm::Destination
        };
        self.discards.insert(site.clone(), form);
        if !destination {
            return Ok(Vec::new());
        }
        let recipe = self.decide(site, &value.ty, &ty, self.value_param_origin(value))?;
        let value_site = Planner::operand(site, &[0]);
        let destination = Target::Pointee(value_site.clone());
        // A fixed-array conditional is evaluated into the destination arm by
        // arm, whether or not its elements own anything: an arm that reads
        // an owning place stays a read either way.
        if let (true, ValueKind::Conditional { .. }) = (ty.is_fixed_array(), &value.kind) {
            self.plan_discard_arms(&value_site, value, &ty, recipe.is_some())?;
        }
        let mut ops = Vec::new();
        // A struct conditional that owns nothing is copied into the
        // destination through the chosen arm.
        if let (None, TyKind::Struct(..), ValueKind::Conditional { .. }) = (recipe, &ty.kind, &value.kind) {
            ops.push(Operation::Store { target: destination.clone(), transfer: false });
        }
        // A struct conditional whose arms can both be stored is stored into
        // the empty destination through the chosen arm, before the
        // destination is released.
        if let (Some(_), TyKind::Struct(..), ValueKind::Conditional { .. }) = (recipe, &ty.kind, &value.kind) {
            self.plan_arms(
                &value_site,
                value,
                super::conditionals::ArmDestination {
                    target: Some(&destination),
                    saved: false,
                    place: None,
                    element: false,
                    fixed_array: false,
                    literal_local: true,
                    refresh: None,
                },
            );
            ops.push(Operation::Store { target: destination.clone(), transfer: true });
        }
        // A literal is built in the destination field by field, each field
        // moving its source, before the destination is released.
        if let (Some(_), ValueKind::StructLit { fields, .. }) = (recipe, &value.kind) {
            ops.push(Operation::Store { target: destination.clone(), transfer: true });
            self.plan_literal_fields_at(&value_site, None, &destination, fields, &mut ops)?;
        }
        if let Some(recipe) = recipe {
            ops.push(Operation::Release { target: destination, recipe });
        }
        Ok(ops)
    }

    /// The per-arm work of a discarded fixed-array conditional evaluated
    /// into its statement-local destination: an arm that reads an owning
    /// place stays a read; a call arm fills the destination itself; a literal
    /// arm stores its elements; any other arm is copied in and, when the
    /// elements are `owned`, its source emptied, a temporary included.
    fn plan_discard_arms(&mut self, site: &OperandSite, value: &Value, ty: &crate::types::Ty, owned: bool) -> Result<(), PlanningError> {
        let destination = Target::Pointee(site.clone());
        let mut arms = Vec::new();
        let mut leaves = Vec::new();
        conditional_leaves(site, value, &mut leaves);
        for (arm_site, arm) in leaves {
            let mut operations = Vec::new();
            let outer_parts = self.begin_arm_parts();
            if !self.roots_at_owning_place(arm) {
                operations.push(Operation::Store { target: destination.clone(), transfer: owned });
                match &arm.kind {
                    ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } => {}
                    ValueKind::ArrayLit { elements, .. } => {
                        self.plan_array_elements(&arm_site, None, &destination, ty, elements, &mut operations)?
                    }
                    _ => {
                        let saved = std::mem::replace(&mut self.clear_temps, true);
                        self.source_clears(&arm_site, arm, &mut operations);
                        self.clear_temps = saved;
                    }
                }
            }
            self.end_arm_parts(&arm_site, outer_parts);
            arms.push(super::ArmPlan {
                arm: arm_site,
                entry: super::ArmEntry::Transfer,
                operations,
                fields: Vec::new(),
                inner: Vec::new(),
            });
        }
        self.conditionals.insert(
            site.clone(),
            super::ConditionalPlan {
                arms,
                consumed_range: false,
            },
        );
        Ok(())
    }

    /// True when the discarded value is evaluated into a statement-local
    /// destination of concrete type `ty`.
    fn discard_has_destination(&self, value: &Value, ty: &crate::types::Ty) -> bool {
        // The discard form follows the concrete instance type, so a generic
        // `T` at a fixed-array instance uses the fixed-array destination.
        let fixed_array = ty.is_fixed_array();
        match &value.kind {
            ValueKind::StructLit { fields, .. } => self.field_needs_stores(fields),
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } => fixed_array,
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                if fixed_array {
                    self.discard_arm_is_fresh(then_value) || self.discard_arm_is_fresh(else_value)
                } else if matches!(ty.kind, TyKind::Struct(..)) {
                    self.struct_arm_discard_safe(then_value) && self.struct_arm_discard_safe(else_value)
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// True when a literal has a field only a statement store can fill: a
    /// fixed array filled by a call or a conditional, or a nested literal or
    /// array element that has one.
    fn field_needs_stores(&self, fields: &[(String, Value)]) -> bool {
        fields.iter().any(|(_, field)| {
            if self.value_type(field).is_fixed_array()
                && matches!(
                    field.kind,
                    ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } | ValueKind::Conditional { .. }
                )
            {
                return true;
            }
            match &field.kind {
                ValueKind::StructLit { fields, .. } => self.field_needs_stores(fields),
                ValueKind::ArrayLit { elements, fill } => {
                    elements.iter().any(|element| self.element_needs_stores(element))
                        || fill.as_deref().is_some_and(|fill| self.element_needs_stores(fill))
                }
                _ => false,
            }
        })
    }

    /// True when an array-literal element carries a field only a statement
    /// store can fill.
    fn element_needs_stores(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::StructLit { fields, .. } => self.field_needs_stores(fields),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.element_needs_stores(then_value) || self.element_needs_stores(else_value),
            _ => false,
        }
    }

    /// True when a discarded fixed-array arm, or a nested arm of it, makes a
    /// fresh value.
    fn discard_arm_is_fresh(&self, arm: &Value) -> bool {
        if let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &arm.kind
        {
            return self.discard_arm_is_fresh(then_value) || self.discard_arm_is_fresh(else_value);
        }
        !self.roots_at_owning_place(arm)
    }

    /// True when a struct-conditional arm can be stored in the discard
    /// destination: it is fresh, and not an already filled temporary.
    fn struct_arm_discard_safe(&self, arm: &Value) -> bool {
        match &arm.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.struct_arm_discard_safe(then_value) && self.struct_arm_discard_safe(else_value),
            ValueKind::Materialize { .. } | ValueKind::Temp(_) => false,
            _ => !self.roots_at_owning_place(arm),
        }
    }

    /// True when a value reads an owning place, directly, through a
    /// projection or a dereference, or as a literal leaf.
    fn roots_at_owning_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) => self.owns(&self.value_type(value)),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => self.roots_at_owning_place(base),
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => self.roots_at_owning_place(operand),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.roots_at_owning_place(then_value) || self.roots_at_owning_place(else_value),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.roots_at_owning_place(element))
                    || fill.as_deref().is_some_and(|fill| self.roots_at_owning_place(fill))
            }
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| self.roots_at_owning_place(field)),
            ValueKind::Cast { value, .. } => self.roots_at_owning_place(value),
            _ => false,
        }
    }
}
