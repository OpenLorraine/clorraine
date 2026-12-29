//! Concrete-instance runtime-check planning.
//!
//! The shared lowered graph records each checked runtime operation as a
//! `Statement::Check` whose operands are pure and source-ordered. Concrete
//! type facts are substituted per body, so the condition for a check is
//! decided here, once per `ConcreteBody`, and stored in the body plan. A
//! `None` condition records an omitted check explicitly.

use crate::ir::concrete::Slots;
use crate::ir::{CheckCode, CheckOperands};
use crate::types::TypeTable;

use super::PlannedCheck;

/// Plans the concrete check decision for one shared `check` statement.
pub(super) fn plan(
    code: CheckCode,
    operands: &CheckOperands,
    slots: &Slots<'_, '_>,
    types: &TypeTable,
) -> PlannedCheck {
    let values: Vec<crate::types::Ty> = match operands {
        CheckOperands::Division { dividend, divisor } => {
            vec![slots.value_type(dividend), slots.value_type(divisor)]
        }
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
