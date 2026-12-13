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

impl Planner<'_, '_, '_> {
    /// One discard's operations: the release of its statement-local
    /// destination, or no work.
    pub(super) fn plan_discard(&mut self, site: &OperandSite, value: &Value) -> Result<Vec<Operation>, PlanningError> {
        let ty = self.value_type(value);
        if !self.discard_has_destination(value, &ty) {
            return Ok(Vec::new());
        }
        Ok(match self.decide(site, &value.ty, &ty, self.value_param_origin(value))? {
            Some(recipe) => vec![Operation::Release {
                target: Target::Pointee(Planner::operand(site, &[0])),
                recipe,
            }],
            None => Vec::new(),
        })
    }

    /// True when the discarded value is evaluated into a statement-local
    /// destination of concrete type `ty`.
    fn discard_has_destination(&self, value: &Value, ty: &crate::types::Ty) -> bool {
        match &value.kind {
            ValueKind::StructLit { fields, .. } => self.field_needs_stores(fields),
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => ty.is_fixed_array(),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                if ty.is_fixed_array() {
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
                    ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Conditional { .. }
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
