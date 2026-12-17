//! Constant evaluation for guards, fills, and literal zero values.

use clc_front::backend::ast::BinaryOp;
use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

use super::super::types::scalar_of;

/// Renders the move-out zero of a fixed-array parameter as comma operands.
///
/// The parameter is C-adjusted to a pointer, so `cl_zero` cannot take its
/// `sizeof`; each deepest element is zeroed instead, which empties every
/// handle the deferred `take` move-out transferred.
pub(in crate::codegen) fn array_param_zero_expr(c_name: &str, element: &Ty, extents: &[usize]) -> Vec<String> {
    match extents.split_first() {
        None => vec![format!("(cl_zero(&{c_name}))")],
        Some((head, tail)) => {
            let mut parts = Vec::new();
            for index in 0..*head {
                parts.extend(array_param_zero_expr(
                    &format!("{c_name}[{index}]"),
                    element,
                    tail,
                ));
            }
            parts
        }
    }
}

/// True when a value is a constant shape the guard may evaluate.
///
/// The shape admits literals, casts, unary forms, binary expressions, and
/// materialized constants. `constant_integer` evaluates integer operations
/// with the C wrap and shift-mask rules and delegates a float-typed node to
/// the float evaluator at an integer cast, so a binary expression is safe
/// here; a place, call, or other runtime value is not.
pub(in crate::codegen) fn guard_constant_shape(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Int(_) | ValueKind::Char(_) | ValueKind::Bool(_) | ValueKind::Float(_) => true,
        ValueKind::Cast { value, .. } => guard_constant_shape(value),
        ValueKind::Unary { op, operand } => {
            matches!(
                op,
                clc_front::backend::ast::UnaryOp::Neg
                    | clc_front::backend::ast::UnaryOp::BitNot
                    | clc_front::backend::ast::UnaryOp::Not
            ) && guard_constant_shape(operand)
        }
        ValueKind::Binary { left, right, .. } => {
            guard_constant_shape(left) && guard_constant_shape(right)
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            guard_constant_shape(condition)
                && guard_constant_shape(then_value)
                && guard_constant_shape(else_value)
        }
        ValueKind::Materialize { value, .. } => guard_constant_shape(value),
        _ => false,
    }
}

/// The constant value a guard may use.
pub(in crate::codegen) fn constant_guard_integer(value: &Value) -> Option<i128> {
    if guard_constant_shape(value) {
        constant_integer(value)
    } else {
        None
    }
}

/// The constant value a byte fill may use.
///
/// A fill is emitted as one `memset` only for a literal, cast, unary, or
/// materialized constant; a binary expression keeps the per-element loop so
/// the emitted store's own wrapping and shift masking decide the byte.
pub(in crate::codegen) fn constant_fill_integer(value: &Value) -> Option<i128> {
    fn fill_constant_shape(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Int(_) | ValueKind::Char(_) | ValueKind::Bool(_) => true,
            ValueKind::Cast { value, .. } => fill_constant_shape(value),
            ValueKind::Unary { op, operand } => {
                matches!(op, clc_front::backend::ast::UnaryOp::Neg | clc_front::backend::ast::UnaryOp::BitNot)
                    && fill_constant_shape(operand)
            }
            ValueKind::Materialize { value, .. } => fill_constant_shape(value),
            _ => false,
        }
    }
    if fill_constant_shape(value) {
        constant_integer(value)
    } else {
        None
    }
}

/// True when a divisor is a constant zero the renderer must trap.
///
/// A finite float expression cast to an integer (`i32(0.5)`, `i32(0.0)`,
/// `i32(f32(0.0))`) is zero when its C truncation is zero. An out-of-range or
/// non-finite cast also selects the placeholder: the E11212 float guard runs
/// first, so the E11210 placeholder is dead and the reported fault stays
/// E11212.
pub(in crate::codegen) fn constant_zero_value(value: &Value) -> bool {
    if constant_guard_integer(value) == Some(0) {
        return true;
    }
    match &value.kind {
        ValueKind::Cast { value: inner, .. } => {
            if matches!(
                inner.ty.kind,
                TyKind::Scalar(clc_front::backend::ast::ScalarType::F32 | clc_front::backend::ast::ScalarType::F64)
            ) {
                if let Some(zero) = float_cast_zero(value, inner) {
                    return zero;
                }
            }
        }
        ValueKind::Materialize { value: inner, .. } => {
            return constant_zero_value(inner);
        }
        _ => {}
    }
    // A nested out-of-range float cast makes the whole always-evaluated
    // integer expression a dead placeholder: the E11212 guard runs first.
    contains_dead_float_cast(value)
}

/// True when an always-evaluated expression contains an out-of-range float cast.
pub(in crate::codegen) fn contains_dead_float_cast(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Cast { value: inner, .. } => {
            if matches!(
                inner.ty.kind,
                TyKind::Scalar(clc_front::backend::ast::ScalarType::F32 | clc_front::backend::ast::ScalarType::F64)
            ) {
                if let Some(number) = float_constant(inner) {
                    if float_cast_is_out_of_range(&value.ty, number) {
                        return true;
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
            let left_constant = constant_integer(left);
            contains_dead_float_cast(left)
                || (left_constant.is_some_and(|value| value != 0)
                    && contains_dead_float_cast(right))
        }
        ValueKind::Binary {
            op: BinaryOp::LogicalOr,
            left,
            right,
        } => {
            let left_constant = constant_integer(left);
            contains_dead_float_cast(left)
                || (left_constant.is_some_and(|value| value == 0)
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
                let dead = if condition != 0 {
                    contains_dead_float_cast(then_value)
                } else {
                    contains_dead_float_cast(else_value)
                };
                dead
            } else {
                // A run-time condition evaluates exactly one arm; a dead
                // cast in either arm cannot make the divisor a constant zero.
                contains_dead_float_cast(condition)
            }
        }
        ValueKind::Materialize { value: inner, .. } => contains_dead_float_cast(inner),
        _ => false,
    }
}

/// True when a float value is outside an integer cast's C range.
pub(in crate::codegen) fn float_cast_is_out_of_range(ty: &Ty, number: f64) -> bool {
    let TyKind::Scalar(scalar) = ty.kind else {
        return false;
    };
    if !clc_front::backend::types::is_integer_scalar(scalar) {
        return false;
    }
    if !number.is_finite() {
        return true;
    }
    let bits = clc_front::backend::types::scalar_bits(scalar);
    let (low, high) = if clc_front::backend::types::is_signed_scalar(scalar) {
        (
            -(1i128 << (bits - 1)) as f64,
            ((1i128 << (bits - 1)) - 1) as f64,
        )
    } else {
        (0.0, ((1i128 << bits) - 1) as f64)
    };
    number < low || number > high
}

/// True when an integer cast of a float expression truncates to zero.
///
/// An out-of-range or non-finite cast is treated as zero here: the E11212
/// float guard runs first, so the E11210 placeholder is dead and the reported
/// fault stays E11212.
pub(in crate::codegen) fn float_cast_zero(value: &Value, inner: &Value) -> Option<bool> {
    let clc_front::backend::types::TyKind::Scalar(scalar) = value.ty.kind else {
        return None;
    };
    if !clc_front::backend::types::is_integer_scalar(scalar) {
        return None;
    }
    let number = float_constant(inner)?;
    if !number.is_finite() {
        return Some(true);
    }
    let bits = clc_front::backend::types::scalar_bits(scalar);
    let (low, high) = if clc_front::backend::types::is_signed_scalar(scalar) {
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

/// Evaluates a parameter-free float expression at its own width.
pub(in crate::codegen) fn float_constant(value: &Value) -> Option<f64> {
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
        if !clc_front::backend::types::is_float_scalar(scalar) {
            return Some(constant_integer(value)? as f64);
        }
    }
    match &value.kind {
        ValueKind::Float(number) => Some(*number),
        ValueKind::Int(number) => Some(*number as f64),
        ValueKind::Unary {
            op: clc_front::backend::ast::UnaryOp::Neg,
            operand,
        } => Some(-float_constant(operand)?),
        ValueKind::Cast { value: inner, .. } => {
            if let TyKind::Scalar(scalar) = &value.ty.kind {
                if clc_front::backend::types::is_integer_scalar(*scalar) {
                    return Some(constant_integer(value)? as f64);
                }
            }
            let number = float_constant(inner)?;
            match &value.ty.kind {
                TyKind::Scalar(clc_front::backend::ast::ScalarType::F32) => Some(number as f32 as f64),
                TyKind::Scalar(clc_front::backend::ast::ScalarType::F64) => Some(number),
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
                TyKind::Scalar(clc_front::backend::ast::ScalarType::F32) => Some(result as f32 as f64),
                TyKind::Scalar(clc_front::backend::ast::ScalarType::F64) => Some(result),
                _ => Some(result),
            }
        }
        ValueKind::Materialize { value: inner, .. } => float_constant(inner),
        _ => None,
    }
}


/// Evaluates an integer constant with the C wrap and shift-mask rules.
///
/// The guard, fill, and renderer decisions must recognize the value the C
/// compiler sees: casts truncate, unary negation and bitwise not wrap at their
/// type, binary arithmetic wraps at its result type, and a shift count masks
/// at the left operand's width. A non-constant value returns `None`.
pub(in crate::codegen) fn constant_integer(value: &Value) -> Option<i128> {
    if matches!(
        value.ty.kind,
        TyKind::Scalar(clc_front::backend::ast::ScalarType::F32 | clc_front::backend::ast::ScalarType::F64)
    ) {
        return None;
    }
    match &value.kind {
        ValueKind::Int(number) => Some(*number),
        ValueKind::Bool(flag) => Some(if *flag { 1 } else { 0 }),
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
                clc_front::backend::ast::UnaryOp::Neg => number.checked_neg()?,
                clc_front::backend::ast::UnaryOp::BitNot => !number,
                clc_front::backend::ast::UnaryOp::Not => i128::from(number == 0),
                _ => return None,
            };
            // The unary result is evaluated at its own C type: `-u8(1)` is
            // 255 and `~u32(4294967295)` is 0, not a wide negative value. A
            // generic or otherwise opaque unary falls back to the operand's
            // type, which is the width its C operand promotes at.
            let ty = if value.ty.is_unknown() {
                operand.ty.clone()
            } else {
                value.ty.clone()
            };
            Some(cast_integer(result, &ty))
        }
        ValueKind::Cast { value: inner, .. } => {
            let target = &value.ty;
            let clc_front::backend::types::TyKind::Scalar(scalar) = target.kind else {
                return None;
            };
            if matches!(scalar, clc_front::backend::ast::ScalarType::Bool) {
                if matches!(
                    inner.ty.kind,
                    TyKind::Scalar(clc_front::backend::ast::ScalarType::F32 | clc_front::backend::ast::ScalarType::F64)
                ) {
                    return Some(i128::from(float_constant(inner)? != 0.0));
                }
                return Some(i128::from(constant_integer(inner)? != 0));
            }
            if !clc_front::backend::types::is_integer_scalar(scalar) {
                return None;
            }
            if matches!(
                inner.ty.kind,
                TyKind::Scalar(clc_front::backend::ast::ScalarType::F32 | clc_front::backend::ast::ScalarType::F64)
            ) {
                // A float-to-integer cast truncates at the destination type.
                let number = float_constant(inner)?;
                if !number.is_finite() {
                    return None;
                }
                let bits = clc_front::backend::types::scalar_bits(scalar);
                let (low, high) = if clc_front::backend::types::is_signed_scalar(scalar) {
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
            let cond = constant_integer(condition)?;
            let branch = if cond != 0 { then_value } else { else_value };
            let value = constant_integer(branch)?;
            Some(value)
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
            let left_float = matches!(
                left.ty.kind,
                TyKind::Scalar(clc_front::backend::ast::ScalarType::F32 | clc_front::backend::ast::ScalarType::F64)
            );
            let right_float = matches!(
                right.ty.kind,
                TyKind::Scalar(clc_front::backend::ast::ScalarType::F32 | clc_front::backend::ast::ScalarType::F64)
            );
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
                    let bits = scalar_of(&left.ty)
                        .map(clc_front::backend::types::scalar_bits)
                        .unwrap_or(32);
                    let shift = (right_value as u32) & (bits - 1);
                    left_value.wrapping_shl(shift)
                }
                BinaryOp::Shr => {
                    let bits = scalar_of(&left.ty)
                        .map(clc_front::backend::types::scalar_bits)
                        .unwrap_or(32);
                    let shift = (right_value as u32) & (bits - 1);
                    left_value.wrapping_shr(shift)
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

/// Wraps an integer constant to a scalar destination's width and signedness.
pub(in crate::codegen) fn cast_integer(number: i128, ty: &Ty) -> i128 {
    let TyKind::Scalar(scalar) = &ty.kind else {
        return number;
    };
    let bits = clc_front::backend::types::scalar_bits(*scalar);
    if bits == 0 || bits >= 128 {
        return number;
    }
    let mask = (1i128 << bits) - 1;
    let mut wrapped = number & mask;
    if clc_front::backend::types::is_signed_scalar(*scalar) && (wrapped & (1i128 << (bits - 1))) != 0 {
        wrapped -= 1i128 << bits;
    }
    wrapped
}
