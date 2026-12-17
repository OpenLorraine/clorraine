//! Pure runtime-check condition builders for concrete check planning.
//!
//! The shared lowered graph records `Statement::Check` operands; concrete
//! types exist only in the instance. These builders turn those pure operands
//! and the concrete types into a pure fault condition, or `None` when the
//! concrete operation needs no runtime check.

use crate::ast::{BinaryOp, ScalarType, UnaryOp};
use crate::ir::{CheckCode, CheckOperands, Value, ValueKind};
use crate::types::{is_signed_scalar, scalar_bits, Ty, TyKind, TypeTable};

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

/// True when `value` is a literal zero divisor.
pub(crate) fn is_constant_zero_divisor(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Int(0) => true,
        ValueKind::Materialize { value: inner, .. } => is_constant_zero_divisor(inner),
        _ => false,
    }
}

/// The constant integer value of a literal or folded integer expression,
/// matching the C wrap and shift semantics the emitted expression uses.
pub(super) fn constant_integer(value: &Value) -> Option<i128> {
    fn wrap(number: i128, ty: &Ty) -> i128 {
        let scalar = match &ty.kind {
            TyKind::Scalar(scalar) => *scalar,
            _ => ScalarType::I32,
        };
        let bits = scalar_bits(scalar).min(64);
        let mask = if bits >= 128 { u128::MAX } else { (1u128 << bits) - 1 };
        let unsigned = (number as u128) & mask;
        if is_signed_scalar(scalar) && bits < 128 && (unsigned >> (bits - 1)) & 1 == 1 {
            (unsigned | !mask) as i128
        } else {
            unsigned as i128
        }
    }
    match &value.kind {
        ValueKind::Int(number) => Some(wrap(*number, &value.ty)),
        ValueKind::Unary { op: UnaryOp::Neg, operand } => {
            constant_integer(operand).map(|n| wrap(-n, &value.ty))
        }
        ValueKind::Unary { op: UnaryOp::BitNot, operand } => {
            constant_integer(operand).map(|n| wrap(!n, &value.ty))
        }
        ValueKind::Cast { value: inner, .. } => constant_integer(inner).map(|n| wrap(n, &value.ty)),
        ValueKind::Binary { op, left, right } => {
            let left = constant_integer(left)?;
            let right = constant_integer(right)?;
            let ty = &value.ty;
            let bits = match &ty.kind {
                TyKind::Scalar(scalar) => scalar_bits(*scalar).min(64),
                _ => 32,
            };
            let mask = if bits >= 128 { u128::MAX } else { (1u128 << bits) - 1 };
            let count = ((right as u128) & ((bits - 1) as u128)) as u32;
            let signed = matches!(&ty.kind, TyKind::Scalar(scalar) if is_signed_scalar(*scalar));
            let number = match op {
                BinaryOp::Add => wrap(left.wrapping_add(right), ty),
                BinaryOp::Sub => wrap(left.wrapping_sub(right), ty),
                BinaryOp::Mul => wrap(left.wrapping_mul(right), ty),
                BinaryOp::Div if right != 0 => wrap(left / right, ty),
                BinaryOp::Rem if right != 0 => wrap(left % right, ty),
                BinaryOp::BitAnd => wrap(left & right, ty),
                BinaryOp::BitOr => wrap(left | right, ty),
                BinaryOp::BitXor => wrap(left ^ right, ty),
                BinaryOp::Shl => wrap((((left as u128) & mask) << count) as i128, ty),
                BinaryOp::Shr if signed => wrap(left >> count, ty),
                BinaryOp::Shr => wrap(((left as u128 & mask) >> count) as i128, ty),
                _ => return None,
            };
            Some(number)
        }
        ValueKind::Materialize { value: inner, .. } => constant_integer(inner),
        _ => None,
    }
}

/// The pure fault condition for a concrete integer division/remainder check.
pub(crate) fn division_condition(
    dividend: &Value,
    divisor: &Value,
    ty: &Ty,
    _table: &TypeTable,
) -> Option<Value> {
    if !ty.is_integer() {
        return None;
    }
    let zero = int_const(0, ty);
    let constant = constant_integer(divisor);
    if is_constant_zero_divisor(divisor) || constant == Some(0) {
        return Some(bool_const(true));
    }
    let signed = scalar_of(ty).filter(|scalar| is_signed_scalar(*scalar));
    if let Some(constant) = constant {
        if constant == -1 {
            if let Some(scalar) = signed {
                if matches!(scalar, ScalarType::Bool) {
                    return None;
                }
                let left = binary(BinaryOp::Eq, dividend.clone(), int_const(signed_min(scalar), ty), Ty::boolean());
                return Some(left);
            }
            return None;
        }
        return None;
    }
    fn boolean_valued(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Bool(_) | ValueKind::IsNaN(_) => true,
            ValueKind::Unary {
                op: UnaryOp::Not, ..
            } => true,
            ValueKind::Binary { op, .. } => matches!(
                op,
                BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
                    | BinaryOp::LogicalAnd
                    | BinaryOp::LogicalOr
            ),
            ValueKind::Cast { value, .. } => {
                matches!(scalar_of(&value.ty), Some(ScalarType::Bool))
                    || boolean_valued(value)
            }
            ValueKind::Materialize { value, .. } => boolean_valued(value),
            _ => false,
        }
    }
    let boolean_expression =
        matches!(scalar_of(&divisor.ty), Some(ScalarType::Bool)) || boolean_valued(divisor);
    let zero_eq = binary(BinaryOp::Eq, divisor.clone(), zero, Ty::boolean());
    if boolean_expression || matches!(scalar_of(ty), Some(ScalarType::Bool)) {
        return Some(zero_eq);
    }
    match signed {
        Some(scalar) => {
            let min = binary(BinaryOp::Eq, dividend.clone(), int_const(signed_min(scalar), ty), Ty::boolean());
            let minus_one = binary(BinaryOp::Eq, divisor.clone(), int_const(-1, ty), Ty::boolean());
            let both = binary(BinaryOp::LogicalAnd, min, minus_one, Ty::boolean());
            Some(binary(BinaryOp::LogicalOr, zero_eq, both, Ty::boolean()))
        }
        None => Some(zero_eq),
    }
}

/// The pure fault condition for a concrete bounds check.
pub(crate) fn bounds_condition(
    base: &Value,
    index: &Value,
    base_ty: &Ty,
    index_ty: &Ty,
    _table: &TypeTable,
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
    _table: &TypeTable,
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
    let ge = binary(BinaryOp::Ge, value.clone(), Value::new(Ty::boolean(), ValueKind::Float(low)), Ty::boolean());
    let le = binary(BinaryOp::Le, value.clone(), Value::new(Ty::boolean(), ValueKind::Float(high)), Ty::boolean());
    let inside = binary(BinaryOp::LogicalAnd, ge, le, Ty::boolean());
    let out = not(inside);
    Some(binary(BinaryOp::LogicalOr, nan, out, Ty::boolean()))
}

/// The pure fault condition for a concrete slice range check.
pub(crate) fn slice_condition(
    source: &Value,
    lo: &Value,
    hi: &Value,
    _table: &TypeTable,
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
    table: &TypeTable,
) -> Option<Value> {
    match (code, operands) {
        (CheckCode::Division, CheckOperands::Division { dividend, divisor }) => {
            division_condition(dividend, divisor, &values[0], table)
        }
        (CheckCode::Bounds, CheckOperands::Bounds { base, index }) => {
            bounds_condition(base, index, &values[0], &values[1], table)
        }
        (CheckCode::FloatRange, CheckOperands::FloatRange { value, .. }) => {
            float_range_condition(value, &values[0], &values[1], table)
        }
        (CheckCode::Bounds, CheckOperands::SliceRange { source, lo, hi }) => {
            slice_condition(source, lo, hi, table)
        }
        _ => None,
    }
}
