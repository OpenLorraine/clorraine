//! Pure runtime-check condition builders for concrete check planning.
//!
//! The shared lowered graph records `Statement::Check` operands; concrete
//! types exist only in the instance. These builders turn those pure operands
//! and the concrete types into a pure fault condition, or `None` when the
//! concrete operation needs no runtime check.

use crate::ast::{BinaryOp, ScalarType, UnaryOp};
use crate::ir::{CheckCode, CheckOperands, Value, ValueKind};
use crate::types::{is_float_scalar, is_integer_scalar, is_signed_scalar, scalar_bits, Ty, TyKind, TypeTable};

/// True when a cast may convert a float to an integer at some instance.
///
/// A type parameter or unknown source may resolve to a float at an instance,
/// so the shared graph lowers a float-range check conservatively; the
/// concrete planner omits it for instances whose source is an integer.
pub(crate) fn cast_may_need_float_check(target: &Ty, source: &Ty) -> bool {
    let target_may_be_int =
        target.is_integer() || matches!(target.kind, TyKind::Param(_) | TyKind::Unknown);
    target_may_be_int && may_be_float_source(source)
}

/// True when a source type is a float now or may resolve to one at an instance.
pub(crate) fn may_be_float_source(source: &Ty) -> bool {
    if source.is_numeric() {
        !source.is_integer()
    } else {
        matches!(source.kind, TyKind::Param(_) | TyKind::Unknown)
    }
}

fn bool_const(value: bool) -> Value {
    Value::new(Ty::boolean(), ValueKind::Bool(value))
}

fn int_const(value: i128, ty: &Ty) -> Value {
    Value::new(ty.clone(), ValueKind::Int(value))
}

fn binary(op: BinaryOp, left: Value, right: Value, ty: Ty) -> Value {
    Value::new(ty, ValueKind::Binary { op, left: Box::new(left), right: Box::new(right) })
}

fn not(value: Value) -> Value {
    Value::new(
        Ty::boolean(),
        ValueKind::Unary { op: UnaryOp::Not, operand: Box::new(value) },
    )
}

fn cast_usize(value: Value) -> Value {
    Value::new(
        Ty::usize_ty(),
        ValueKind::Cast { to: "usize".to_owned(), value: Box::new(value) },
    )
}

fn scalar_of(ty: &Ty) -> Option<ScalarType> {
    match &ty.kind {
        TyKind::Scalar(scalar) => Some(*scalar),
        _ => None,
    }
}

fn signed_min(scalar: ScalarType) -> i128 {
    -(1i128 << (scalar_bits(scalar) - 1))
}

/// True when `value` is a constant zero divisor, including a float
/// expression cast to an integer whose C result is zero or out of range.
pub(crate) fn is_constant_zero_divisor(value: &Value) -> bool {
    if constant_integer(value) == Some(0) {
        return true;
    }
    match &value.kind {
        ValueKind::Cast { value: inner, .. } => {
            if matches!(inner.ty.kind, TyKind::Scalar(scalar) if is_float_scalar(scalar)) {
                if let Some(zero) = float_cast_zero(value, inner) {
                    return zero;
                }
            }
            is_constant_zero_divisor(inner)
        }
        _ => false,
    }
}

fn cast_integer(number: i128, ty: &Ty) -> i128 {
    let TyKind::Scalar(scalar) = &ty.kind else {
        return number;
    };
    let bits = scalar_bits(*scalar);
    if bits == 0 || bits >= 128 {
        return number;
    }
    let mask = (1i128 << bits) - 1;
    let mut wrapped = number & mask;
    if is_signed_scalar(*scalar) && (wrapped & (1i128 << (bits - 1))) != 0 {
        wrapped -= 1i128 << bits;
    }
    wrapped
}

/// Evaluates a parameter-free float expression at its own width.
pub(crate) fn float_constant(value: &Value) -> Option<f64> {
    if let ValueKind::Binary { op, left, right } = &value.kind {
        if matches!(
            op,
            BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
        ) {
            let left = float_constant(left)?;
            let right = float_constant(right)?;
            let result = match op {
                BinaryOp::Eq => left == right,
                BinaryOp::Ne => left != right,
                BinaryOp::Lt => left < right,
                BinaryOp::Le => left <= right,
                BinaryOp::Gt => left > right,
                BinaryOp::Ge => left >= right,
                _ => return None,
            };
            return Some(if result { 1.0 } else { 0.0 });
        }
    }
    if let TyKind::Scalar(scalar) = value.ty.kind {
        if !is_float_scalar(scalar) {
            return Some(constant_integer(value)? as f64);
        }
    }
    match &value.kind {
        ValueKind::Float(number) => Some(*number),
        ValueKind::Int(number) => Some(*number as f64),
        ValueKind::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        ValueKind::Char(byte) => Some(*byte as f64),
        ValueKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => Some(-float_constant(operand)?),
        ValueKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => Some(if constant_integer(operand)? == 0 { 1.0 } else { 0.0 }),
        ValueKind::Cast { value: inner, .. } => {
            if let TyKind::Scalar(scalar) = &value.ty.kind {
                if is_integer_scalar(*scalar) {
                    return Some(constant_integer(value)? as f64);
                }
            }
            let number = float_constant(inner)?;
            match &value.ty.kind {
                TyKind::Scalar(ScalarType::F32) => Some(number as f32 as f64),
                TyKind::Scalar(ScalarType::F64) => Some(number),
                _ => None,
            }
        }
        ValueKind::Binary { op, left, right } => {
            let left = float_constant(left)?;
            let right = float_constant(right)?;
            let result = match op {
                BinaryOp::Add => left + right,
                BinaryOp::Sub => left - right,
                BinaryOp::Mul => left * right,
                BinaryOp::Div => left / right,
                _ => return None,
            };
            match &value.ty.kind {
                TyKind::Scalar(ScalarType::F32) => Some(result as f32 as f64),
                TyKind::Scalar(ScalarType::F64) => Some(result),
                _ => Some(result),
            }
        }
        _ => None,
    }
}

/// True when an integer cast of a float expression truncates to zero.
///
/// An out-of-range or non-finite cast is treated as zero here: the E11212
/// float guard runs first, so the E11210 placeholder is dead and the reported
/// fault stays E11212.
pub(crate) fn float_cast_zero(value: &Value, inner: &Value) -> Option<bool> {
    let TyKind::Scalar(scalar) = value.ty.kind else {
        return None;
    };
    if !is_integer_scalar(scalar) {
        return None;
    }
    let number = float_constant(inner)?;
    if !number.is_finite() {
        return Some(true);
    }
    let bits = scalar_bits(scalar);
    let (low, high) = if is_signed_scalar(scalar) {
        (
            -(1i128 << (bits - 1)) as f64,
            ((1i128 << (bits - 1)) - 1) as f64,
        )
    } else {
        (0.0, ((1i128 << bits) - 1) as f64)
    };
    if number < low || number > high {
        return Some(true);
    }
    Some(number.trunc() == 0.0)
}

/// True when an always-evaluated expression contains an out-of-range float cast.
fn contains_dead_float_cast(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Cast { value: inner, .. } => {
            if matches!(inner.ty.kind, TyKind::Scalar(scalar) if is_float_scalar(scalar)) {
                if let Some(number) = float_constant(inner) {
                    let TyKind::Scalar(target) = value.ty.kind else {
                        return contains_dead_float_cast(inner);
                    };
                    if is_integer_scalar(target) {
                        let bits = scalar_bits(target);
                        let (low, high) = if is_signed_scalar(target) {
                            (
                                -(1i128 << (bits - 1)) as f64,
                                ((1i128 << (bits - 1)) - 1) as f64,
                            )
                        } else {
                            (0.0, ((1i128 << bits) - 1) as f64)
                        };
                        if !number.is_finite() || number < low || number > high {
                            return true;
                        }
                    }
                }
            }
            contains_dead_float_cast(inner)
        }
        ValueKind::Unary { operand, .. } => contains_dead_float_cast(operand),
        ValueKind::Binary {
            op: BinaryOp::LogicalAnd,
            left,
            right,
        } => {
            contains_dead_float_cast(left)
                || (constant_integer(left).is_some_and(|value| value != 0)
                    && contains_dead_float_cast(right))
        }
        ValueKind::Binary {
            op: BinaryOp::LogicalOr,
            left,
            right,
        } => {
            contains_dead_float_cast(left)
                || (constant_integer(left).is_some_and(|value| value == 0)
                    && contains_dead_float_cast(right))
        }
        ValueKind::Binary { left, right, .. } => {
            contains_dead_float_cast(left) || contains_dead_float_cast(right)
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            if let Some(condition) = constant_integer(condition) {
                if condition != 0 {
                    contains_dead_float_cast(then_value)
                } else {
                    contains_dead_float_cast(else_value)
                }
            } else {
                contains_dead_float_cast(condition)
            }
        }
        _ => false,
    }
}

/// True when the concrete divisor is a constant zero that must not be divided.
pub(crate) fn constant_zero_divisor(value: &Value) -> bool {
    is_constant_zero_divisor(value) || contains_dead_float_cast(value)
}

/// The constant integer value of a literal or folded expression.
pub(super) fn constant_integer(value: &Value) -> Option<i128> {
    if matches!(
        value.ty.kind,
        TyKind::Scalar(ScalarType::F32 | ScalarType::F64)
    ) {
        return None;
    }
    match &value.kind {
        ValueKind::Int(number) => Some(*number),
        ValueKind::Bool(flag) => Some(i128::from(*flag)),
        ValueKind::Char(character) => Some(*character as i128),
        ValueKind::Float(number) => {
            if number.is_finite() && number.abs() < i128::MAX as f64 {
                Some(number.trunc() as i128)
            } else {
                None
            }
        }
        ValueKind::Unary { op, operand } => {
            let number = constant_integer(operand)?;
            let result = match op {
                UnaryOp::Neg => number.checked_neg()?,
                UnaryOp::BitNot => !number,
                UnaryOp::Not => i128::from(number == 0),
                _ => return None,
            };
            let ty = if value.ty.is_unknown() {
                operand.ty.clone()
            } else {
                value.ty.clone()
            };
            Some(cast_integer(result, &ty))
        }
        ValueKind::Cast { value: inner, .. } => {
            let target = &value.ty;
            let TyKind::Scalar(scalar) = target.kind else {
                return None;
            };
            if scalar == ScalarType::Bool {
                if matches!(inner.ty.kind, TyKind::Scalar(inner_scalar) if is_float_scalar(inner_scalar)) {
                    return Some(i128::from(float_constant(inner)? != 0.0));
                }
                return Some(i128::from(constant_integer(inner)? != 0));
            }
            if !is_integer_scalar(scalar) {
                return None;
            }
            if matches!(inner.ty.kind, TyKind::Scalar(inner_scalar) if is_float_scalar(inner_scalar)) {
                let number = float_constant(inner)?;
                if !number.is_finite() {
                    return None;
                }
                let bits = scalar_bits(scalar);
                let (low, high) = if is_signed_scalar(scalar) {
                    (
                        -(1i128 << (bits - 1)) as f64,
                        ((1i128 << (bits - 1)) - 1) as f64,
                    )
                } else {
                    (0.0, ((1i128 << bits) - 1) as f64)
                };
                if number < low || number > high {
                    return None;
                }
                return Some(cast_integer(number.trunc() as i128, target));
            }
            let number = constant_integer(inner)?;
            Some(cast_integer(number, target))
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            let condition = constant_integer(condition)?;
            let branch = if condition != 0 { then_value } else { else_value };
            constant_integer(branch)
        }
        ValueKind::Binary {
            op: BinaryOp::LogicalAnd,
            left,
            right,
        } => {
            let left = constant_integer(left)?;
            if left == 0 {
                Some(0)
            } else {
                Some(i128::from(constant_integer(right)? != 0))
            }
        }
        ValueKind::Binary {
            op: BinaryOp::LogicalOr,
            left,
            right,
        } => {
            let left = constant_integer(left)?;
            if left != 0 {
                Some(1)
            } else {
                Some(i128::from(constant_integer(right)? != 0))
            }
        }
        ValueKind::Binary { op, left, right } => {
            let left_float = matches!(left.ty.kind, TyKind::Scalar(lscalar) if is_float_scalar(lscalar));
            let right_float = matches!(right.ty.kind, TyKind::Scalar(rscalar) if is_float_scalar(rscalar));
            if (left_float || right_float)
                && matches!(
                    op,
                    BinaryOp::Eq
                        | BinaryOp::Ne
                        | BinaryOp::Lt
                        | BinaryOp::Le
                        | BinaryOp::Gt
                        | BinaryOp::Ge
                )
            {
                let left_value = float_constant(left)?;
                let right_value = float_constant(right)?;
                let result = match op {
                    BinaryOp::Eq => left_value == right_value,
                    BinaryOp::Ne => left_value != right_value,
                    BinaryOp::Lt => left_value < right_value,
                    BinaryOp::Le => left_value <= right_value,
                    BinaryOp::Gt => left_value > right_value,
                    BinaryOp::Ge => left_value >= right_value,
                    _ => return None,
                };
                return Some(cast_integer(i128::from(result), &value.ty));
            }
            let left_value = constant_integer(left)?;
            let right_value = constant_integer(right)?;
            let result = match op {
                BinaryOp::Add => left_value.checked_add(right_value)?,
                BinaryOp::Sub => left_value.checked_sub(right_value)?,
                BinaryOp::Mul => left_value.checked_mul(right_value)?,
                BinaryOp::Div => {
                    if right_value == 0 {
                        return None;
                    }
                    left_value.checked_div(right_value)?
                }
                BinaryOp::Rem => {
                    if right_value == 0 {
                        return None;
                    }
                    left_value.checked_rem(right_value)?
                }
                BinaryOp::BitAnd => left_value & right_value,
                BinaryOp::BitOr => left_value | right_value,
                BinaryOp::BitXor => left_value ^ right_value,
                BinaryOp::Shl => {
                    let bits = match &left.ty.kind {
                        TyKind::Scalar(scalar) => scalar_bits(*scalar).min(64),
                        _ => 32,
                    };
                    left_value.wrapping_shl((right_value as u32) & (bits - 1))
                }
                BinaryOp::Shr => {
                    let bits = match &left.ty.kind {
                        TyKind::Scalar(scalar) => scalar_bits(*scalar).min(64),
                        _ => 32,
                    };
                    let count = (right_value as u32) & (bits - 1);
                    left_value.wrapping_shr(count)
                }
                BinaryOp::Eq => i128::from(left_value == right_value),
                BinaryOp::Ne => i128::from(left_value != right_value),
                BinaryOp::Lt => i128::from(left_value < right_value),
                BinaryOp::Le => i128::from(left_value <= right_value),
                BinaryOp::Gt => i128::from(left_value > right_value),
                BinaryOp::Ge => i128::from(left_value >= right_value),
                BinaryOp::LogicalAnd => i128::from(left_value != 0 && right_value != 0),
                BinaryOp::LogicalOr => i128::from(left_value != 0 || right_value != 0),
            };
            Some(cast_integer(result, &value.ty))
        }
        _ => None,
    }
}

/// The least and the greatest number the integer `value` can be at run time, as
/// far as its type and the types it was cast from say.
///
/// C compilers warn about a comparison that these types decide, which fails the
/// strict build, so a check leaves it out.
fn integer_range(value: &Value) -> (i128, i128) {
    if let Some(constant) = constant_integer(value) {
        return (constant, constant);
    }
    let whole = match scalar_of(&value.ty) {
        Some(ScalarType::Bool) => (0, 1),
        Some(scalar) if is_signed_scalar(scalar) => (signed_min(scalar), -1 - signed_min(scalar)),
        Some(scalar) if is_integer_scalar(scalar) => (0, (1 << scalar_bits(scalar)) - 1),
        _ => (i128::MIN, i128::MAX),
    };
    let (low, high) = match &value.kind {
        ValueKind::Cast { value: inner, .. } if inner.ty.is_integer() || matches!(scalar_of(&inner.ty), Some(ScalarType::Bool)) => integer_range(inner),
        _ => whole,
    };
    // A value that does not fit the type wraps, and may be anything then.
    if low < whole.0 || high > whole.1 { whole } else { (low, high) }
}

/// Which operands of a division its check compares although their form tells a C
/// compiler more about their values than their type does: `x & 6` is never 5,
/// `65535 - x` is `~x`, and an `i8` cast twice, or an enum, is never -32768. A comparison that
/// says so is a warning, so the division reads such an operand from a temporary.
pub(crate) fn compared_forms(dividend: &Value, divisor: &Value) -> (bool, bool) {
    fn shows(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Binary { .. } | ValueKind::Conditional { .. } | ValueKind::Unary { op: UnaryOp::Neg | UnaryOp::BitNot, .. } => true,
            ValueKind::Cast { value: inner, .. } => matches!(inner.kind, ValueKind::Cast { .. }) || matches!(inner.ty.kind, TyKind::Enum(_)) || shows(inner),
            _ => false,
        }
    }
    let shown = |value: &Value| (value.ty.is_integer() || value.ty.is_param()) && constant_integer(value).is_none() && shows(value);
    let constant = constant_integer(divisor);
    let least = value_is_signed(dividend) && constant.is_none_or(|constant| constant == -1);
    (least && shown(dividend), constant.is_none() && shown(divisor))
}

/// True for a value that can be the least number of its type, whose division by
/// -1 does not fit.
fn value_is_signed(value: &Value) -> bool {
    value.ty.is_param() || scalar_of(&value.ty).is_some_and(is_signed_scalar)
}

/// The pure fault condition for a concrete integer division/remainder check.
///
/// The division runs in the type both operands widen to. Its minimum divided by
/// `-1` does not fit, so that pair faults next to a zero divisor; a dividend
/// that a narrower type holds is never that minimum.
pub(crate) fn division_condition(
    dividend: &Value,
    divisor: &Value,
    dividend_ty: &Ty,
    divisor_ty: &Ty,
) -> Option<Value> {
    if !dividend_ty.is_integer() {
        return None;
    }
    if constant_zero_divisor(divisor) {
        return Some(bool_const(true));
    }
    let may_be = |value: &Value, number| {
        let (low, high) = integer_range(value);
        (low..=high).contains(&number)
    };
    let common = crate::types::unify_numeric(dividend_ty, divisor_ty).filter(Ty::is_integer);
    let ty = common.as_ref().unwrap_or(dividend_ty);
    let minimum = scalar_of(ty)
        .filter(|scalar| is_signed_scalar(*scalar) && scalar_of(dividend_ty).map(scalar_bits) == Some(scalar_bits(*scalar)))
        .map(signed_min)
        .filter(|minimum| may_be(dividend, *minimum) && may_be(divisor, -1));
    let is = |value: &Value, number| binary(BinaryOp::Eq, value.clone(), int_const(number, ty), Ty::boolean());
    let overflows = minimum.map(|minimum| is(dividend, minimum));
    if constant_integer(divisor).is_some() {
        return overflows;
    }
    let overflows = overflows.map(|dividend| binary(BinaryOp::LogicalAnd, dividend, is(divisor, -1), Ty::boolean()));
    let zero = may_be(divisor, 0).then(|| is(divisor, 0));
    match (zero, overflows) {
        (Some(zero), Some(overflows)) => Some(binary(BinaryOp::LogicalOr, zero, overflows, Ty::boolean())),
        (zero, overflows) => zero.or(overflows),
    }
}

/// The pure fault condition for a concrete bounds check.
pub(crate) fn bounds_condition(
    base: &Value,
    index: &Value,
    base_ty: &Ty,
    index_ty: &Ty,
) -> Option<Value> {
    let bound = match &base_ty.kind {
        TyKind::Array { extents, .. } if extents.iter().all(Option::is_some) => {
            let extent = extents.first().and_then(|extent| *extent).unwrap_or(0);
            if let Some(value) = constant_integer(index) {
                if value >= 0 && (value as u128) < extent as u128 {
                    return None;
                }
            }
            int_const(extent as i128, &Ty::i32_ty())
        }
        TyKind::Array { extents, .. } if extents.iter().any(Option::is_none) => Value::new(
            Ty::usize_ty(),
            ValueKind::Member { base: Box::new(base.clone()), name: "len".to_owned() },
        ),
        TyKind::Str | TyKind::StaticStr => Value::new(
            Ty::usize_ty(),
            ValueKind::Member { base: Box::new(base.clone()), name: "len".to_owned() },
        ),
        _ => return None,
    };
    let scalar = scalar_of(index_ty);
    let mut signed = scalar.is_some_and(is_signed_scalar);
    if signed && constant_integer(index).is_some_and(|value| value >= 0) {
        signed = false;
    }
    let upper = binary(
        BinaryOp::Ge,
        cast_usize(index.clone()),
        cast_usize(bound),
        Ty::boolean(),
    );
    if signed {
        let lower = binary(BinaryOp::Lt, index.clone(), int_const(0, index_ty), Ty::boolean());
        Some(binary(BinaryOp::LogicalOr, lower, upper, Ty::boolean()))
    } else {
        Some(upper)
    }
}

/// The pure fault condition for a concrete float-to-integer conversion.
pub(crate) fn float_range_condition(
    value: &Value,
    source_ty: &Ty,
    target: &Ty,
) -> Option<Value> {
    if !target.is_integer() || !source_ty.is_numeric() || source_ty.is_integer() {
        return None;
    }
    let (low, high) = match scalar_of(target) {
        Some(ScalarType::I8) => (-128.0, 127.0),
        Some(ScalarType::I16) => (-32768.0, 32767.0),
        Some(ScalarType::I32) | Some(ScalarType::Isize) => (-2147483648.0, 2147483647.0),
        Some(ScalarType::U8) => (0.0, 255.0),
        Some(ScalarType::U16) => (0.0, 65535.0),
        Some(ScalarType::U32) | Some(ScalarType::Usize) => (0.0, 4294967295.0),
        _ => return None,
    };
    let nan = Value::new(
        Ty::boolean(),
        ValueKind::IsNaN(Box::new(value.clone())),
    );
    let ge = binary(
        BinaryOp::Ge,
        value.clone(),
        Value::new(source_ty.clone(), ValueKind::Float(low)),
        Ty::boolean(),
    );
    let le = binary(
        BinaryOp::Le,
        value.clone(),
        Value::new(source_ty.clone(), ValueKind::Float(high)),
        Ty::boolean(),
    );
    let inside = binary(BinaryOp::LogicalAnd, ge, le, Ty::boolean());
    let out = not(inside);
    Some(binary(BinaryOp::LogicalOr, nan, out, Ty::boolean()))
}

/// The pure fault condition for a concrete slice range check.
pub(crate) fn slice_condition(
    source: &Value,
    lo: &Value,
    hi: &Value,
) -> Option<Value> {
    let zero_lo = constant_integer(lo) == Some(0);
    let zero_hi = constant_integer(hi) == Some(0);
    if zero_lo && zero_hi {
        return None;
    }
    let len = Value::new(
        Ty::usize_ty(),
        ValueKind::Member { base: Box::new(source.clone()), name: "len".to_owned() },
    );
    let hi_c = cast_usize(hi.clone());
    let len_c = cast_usize(len);
    let high_len = binary(BinaryOp::Gt, hi_c.clone(), len_c, Ty::boolean());
    if zero_lo {
        return Some(high_len);
    }
    let lo_c = cast_usize(lo.clone());
    let low_high = binary(BinaryOp::Gt, lo_c, hi_c, Ty::boolean());
    Some(binary(BinaryOp::LogicalOr, low_high, high_len, Ty::boolean()))
}

/// The condition builder selected by a check descriptor and concrete types.
pub(crate) fn check_condition(
    code: CheckCode,
    operands: &CheckOperands,
    values: &[Ty],
    _table: &TypeTable,
) -> Option<Value> {
    match (code, operands) {
        (CheckCode::Division, CheckOperands::Division { dividend, divisor }) => {
            division_condition(dividend, divisor, &values[0], &values[1])
        }
        (CheckCode::Bounds, CheckOperands::Bounds { base, index }) => {
            bounds_condition(base, index, &values[0], &values[1])
        }
        (CheckCode::FloatRange, CheckOperands::FloatRange { value, .. }) => {
            float_range_condition(value, &values[0], &values[1])
        }
        (CheckCode::Bounds, CheckOperands::SliceRange { source, lo, hi }) => {
            slice_condition(source, lo, hi)
        }
        _ => None,
    }
}

/// True when evaluating `value` can still need a runtime guard.
///
/// A division, a dynamic index, a float-to-integer conversion or a slice
/// range check needs a guard when its operands are not statically safe. This
/// predicate mirrors the front-end lowering's placement decisions: it is true
/// whenever a check is still owed for the value itself or one of its
/// subvalues.
pub(crate) fn value_has_runtime_check(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Binary { op, left, right } => {
            let division = matches!(op, BinaryOp::Div | BinaryOp::Rem) && left.ty.is_integer();
            division || value_has_runtime_check(left) || value_has_runtime_check(right)
        }
        ValueKind::Index { base, index } => {
            let bounds = matches!(
                base.ty.kind,
                TyKind::Array { .. } | TyKind::Str | TyKind::StaticStr
            );
            bounds || value_has_runtime_check(base) || value_has_runtime_check(index)
        }
        ValueKind::Cast { value: inner, .. } => {
            let range = cast_may_need_float_check(&value.ty, &inner.ty);
            range || value_has_runtime_check(inner)
        }
        ValueKind::Unary { operand, .. } => value_has_runtime_check(operand),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            value_has_runtime_check(condition)
                || value_has_runtime_check(then_value)
                || value_has_runtime_check(else_value)
        }
        ValueKind::Member { base, .. } => value_has_runtime_check(base),
        ValueKind::Call {
            args, receiver, ..
        } => {
            receiver
                .as_deref()
                .is_some_and(value_has_runtime_check)
                || args.iter().any(value_has_runtime_check)
        }
        ValueKind::Len { value, .. } => {
            value_has_runtime_check(value)
        }
        ValueKind::RawView { pointer, length, .. } => {
            value_has_runtime_check(pointer) || value_has_runtime_check(length)
        }
        ValueKind::SliceView { source, lo, hi, .. } => {
            let range = !(constant_integer(lo) == Some(0) && constant_integer(hi) == Some(0));
            range
                || value_has_runtime_check(source)
                || value_has_runtime_check(lo)
                || value_has_runtime_check(hi)
        }
        ValueKind::IsNaN(inner) => value_has_runtime_check(inner),
        ValueKind::StructLit { fields, .. } => {
            fields.iter().any(|(_, field)| value_has_runtime_check(field))
        }
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().any(value_has_runtime_check)
                || fill.as_deref().is_some_and(value_has_runtime_check)
        }
        ValueKind::SizeOf(_)
        | ValueKind::OffsetOf { .. }
        | ValueKind::Place(_)
        | ValueKind::Int(_)
        | ValueKind::Float(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_)
        | ValueKind::Aggregate
        | ValueKind::Temp(_) => false,
    }
}
