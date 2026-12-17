//! Pure runtime-check condition builders for concrete check planning.
//!
//! The shared lowered graph records `Statement::Check` operands; concrete
//! types exist only in the instance. These builders turn those pure operands
//! and the concrete types into a pure fault condition, or `None` when the
//! concrete operation needs no runtime check.

use crate::ir::{CheckCode, CheckOperands, Value, ValueKind};
use crate::types::{Ty, TypeTable};

/// True when `value` is a literal zero divisor.
pub(crate) fn is_constant_zero_divisor(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Int(0) => true,
        ValueKind::Materialize { value: inner, .. } => is_constant_zero_divisor(inner),
        _ => false,
    }
}

/// The pure fault condition for a concrete integer division/remainder check.
///
/// Returns `None` for a non-integer operation (float division needs no
/// integer trap). A constant-zero divisor produces an always-true condition;
/// the consuming expression lowers to a typed zero placeholder so no C `/ 0`
/// is formed.
pub(crate) fn division_condition(
    _dividend: &Value,
    divisor: &Value,
    ty: &Ty,
    _table: &TypeTable,
) -> Option<Value> {
    if !ty.is_integer() {
        return None;
    }
    if is_constant_zero_divisor(divisor) {
        return Some(Value::new(Ty::boolean(), ValueKind::Bool(true)));
    }
    None
}

/// The pure fault condition for a concrete bounds check.
///
/// The index and bound operands are pure values; a concrete planner supplies
/// the substituted base type and extent/bound. Non-index checks need none.
pub(crate) fn bounds_condition(
    _base: &Value,
    _index: &Value,
    _ty: &Ty,
    _table: &TypeTable,
) -> Option<Value> {
    None
}

/// The pure fault condition for a concrete float-to-integer conversion.
pub(crate) fn float_range_condition(
    _value: &Value,
    _target: &Ty,
    _table: &TypeTable,
) -> Option<Value> {
    None
}

/// The pure fault condition for a concrete slice range check.
pub(crate) fn slice_condition(
    _source: &Value,
    _lo: &Value,
    _hi: &Value,
    _table: &TypeTable,
) -> Option<Value> {
    None
}

/// The condition builder selected by a check descriptor and its pure
/// concrete operands.
pub(crate) fn check_condition(
    code: CheckCode,
    operands: &CheckOperands,
    ty: &Ty,
    table: &TypeTable,
) -> Option<Value> {
    match (code, operands) {
        (CheckCode::Division, CheckOperands::Division { dividend, divisor }) => {
            division_condition(dividend, divisor, ty, table)
        }
        (CheckCode::Bounds, CheckOperands::Bounds { base, index }) => {
            bounds_condition(base, index, ty, table)
        }
        (CheckCode::FloatRange, CheckOperands::FloatRange { value, .. }) => {
            float_range_condition(value, ty, table)
        }
        (CheckCode::Bounds, CheckOperands::SliceRange { source, lo, hi }) => {
            slice_condition(source, lo, hi, table)
        }
        _ => None,
    }
}
