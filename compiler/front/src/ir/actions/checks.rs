//! Concrete-instance runtime-check planning.
//!
//! The shared lowered graph records each guarded runtime operation as a
//! `Statement::Check` whose operands are pure and source-ordered. Concrete
//! type facts are substituted per body, so the condition for a check is
//! decided here, once per `ConcreteBody`, and stored in the body plan. A
//! `None` condition records an omitted check explicitly.

use crate::ast::BinaryOp;
use crate::ir::concrete::{OperandSite, Slots};
use crate::ir::{CheckCode, CheckOperands, Value, ValueKind};
use crate::types::{TyKind, TypeTable};

/// The concrete decision for one `check` statement site.
#[derive(Clone, Debug)]
pub struct PlannedCheck {
    /// The runtime-fault class the shared statement guards.
    pub code: CheckCode,
    /// The pure fault condition, or `None` when the check is omitted.
    pub condition: Option<crate::ir::Value>,
}

/// Plans the concrete check decision for one shared `check` statement.
pub(super) fn plan(
    code: CheckCode,
    operands: &CheckOperands,
    slots: &Slots<'_, '_>,
    types: &TypeTable,
) -> PlannedCheck {
    let values: Vec<crate::types::Ty> = match operands {
        CheckOperands::Division { dividend, .. } => vec![slots.value_type(dividend)],
        CheckOperands::Bounds { base, index } => {
            vec![slots.value_type(base), slots.value_type(index)]
        }
        CheckOperands::FloatRange { value, target } => {
            vec![slots.value_type(value), slots.substitute(target)]
        }
        CheckOperands::SliceRange { source, .. } => vec![slots.value_type(source)],
    };
    let condition = crate::own::lower::checks::check_condition(code, operands, &values, types);
    PlannedCheck { code, condition }
}

/// Plans the concrete runtime-check decision of one value operand site.
///
/// Returns `None` when the value is not a guarded operation. A checkable
/// value always records a decision, with `condition: None` when the concrete
/// types show that no runtime check is needed.
pub(super) fn plan_value(
    _site: &OperandSite,
    value: &Value,
    slots: &Slots<'_, '_>,
    _types: &TypeTable,
) -> Option<PlannedCheck> {
    match &value.kind {
        ValueKind::Binary { op, left, right }
            if matches!(op, BinaryOp::Div | BinaryOp::Rem) =>
        {
            let mut ty = slots.value_type(left);
            if ty.is_unknown() {
                ty = slots.value_type(value);
            }
            if !ty.is_integer() {
                // Float division is IEEE-defined and needs no integer trap;
                // record the explicit omission for integer only.
                if slots.value_type(right).is_unknown() && !ty.is_unknown() {
                    return Some(PlannedCheck { code: CheckCode::Division, condition: None });
                }
                return None;
            }
            let condition = crate::own::lower::checks::division_condition(
                left, right, &ty,
            );
            Some(PlannedCheck { code: CheckCode::Division, condition })
        }
        ValueKind::Index { base, index } => {
            let base_ty = slots.value_type(base);
            let index_ty = slots.value_type(index);
            if !matches!(
                base_ty.kind,
                TyKind::Array { .. } | TyKind::Str | TyKind::StaticStr
            ) {
                return None;
            }
            let condition = crate::own::lower::checks::bounds_condition(
                base, index, &base_ty, &index_ty,
            );
            Some(PlannedCheck { code: CheckCode::Bounds, condition })
        }
        ValueKind::Cast { value: inner, .. } => {
            let target = slots.substitute(&value.ty);
            let source = slots.value_type(inner);
            if !(target.is_integer() && source.is_numeric() && !source.is_integer()) {
                return None;
            }
            let condition = crate::own::lower::checks::float_range_condition(
                inner, &source, &target,
            );
            Some(PlannedCheck { code: CheckCode::FloatRange, condition })
        }
        ValueKind::Intrinsic { name, args, .. } if name == "slice" && args.len() >= 3 => {
            let condition = crate::own::lower::checks::slice_condition(
                &args[0], &args[1], &args[2],
            );
            Some(PlannedCheck { code: CheckCode::Bounds, condition })
        }
        ValueKind::SliceView { source, lo, hi, .. } => {
            let condition = crate::own::lower::checks::slice_condition(source, lo, hi);
            Some(PlannedCheck { code: CheckCode::Bounds, condition })
        }
        _ => None,
    }
}
