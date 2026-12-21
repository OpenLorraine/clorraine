//! Path-driven spelling helpers shared by the statement and plan emitters.

use clc_front::backend::ast::{ScalarType, UnaryOp};
use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

/// True when a value is a guard-free, effect-free constant shape.
///
/// The constant evaluator alone also folds division/remainder (including the
/// `MIN / -1` trap), float-to-integer casts, conditionals, materialized
/// temporaries, and short-circuit operands whose current emission carries a
/// guard or an evaluated side effect. The data-template path removes the
/// per-element statements, so it accepts only a literal, a non-float
/// scalar-to-scalar cast, and `Neg`/`BitNot`/`Not` over another accepted
/// value.
pub(super) fn guard_free_constant(value: &Value) -> bool {
    fn non_float_scalar(ty: &Ty) -> bool {
        matches!(
            ty.kind,
            TyKind::Scalar(scalar)
                if !matches!(scalar, ScalarType::F32 | ScalarType::F64)
        )
    }
    match &value.kind {
        ValueKind::Int(_) | ValueKind::Bool(_) | ValueKind::Char(_) => true,
        ValueKind::Cast { value: inner, .. } => {
            non_float_scalar(&value.ty)
                && non_float_scalar(&inner.ty)
                && guard_free_constant(inner)
        }
        ValueKind::Unary {
            op: UnaryOp::Neg | UnaryOp::BitNot | UnaryOp::Not,
            operand,
        } => guard_free_constant(operand),
        _ => false,
    }
}

/// True when an initializer operand can be rendered where it is used.
///
/// Mirrors the checker's purity predicate: a call, template, closure call, or
/// stored temporary runs effects or reads a name this phase cannot spell, so
/// the init lowering stores it into an init local first; every other form is
/// safe to render in place.
pub(in crate::codegen) fn init_operand_is_pure(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Call { .. }
        | ValueKind::Text { .. }
        | ValueKind::Intrinsic { .. }
        | ValueKind::RawView { .. }
        | ValueKind::SliceView { .. }
        | ValueKind::TemplateBuild(_)
        | ValueKind::ClosureCall { .. }
        | ValueKind::Materialize { .. } => false,
        ValueKind::Closure { captures, .. } => captures.iter().all(init_operand_is_pure),
        ValueKind::Unary { op, operand } => !op.is_update() && init_operand_is_pure(operand),
        ValueKind::Binary { left, right, .. } => {
            init_operand_is_pure(left) && init_operand_is_pure(right)
        }
        ValueKind::Cast { value, .. } => init_operand_is_pure(value),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            init_operand_is_pure(condition)
                && init_operand_is_pure(then_value)
                && init_operand_is_pure(else_value)
        }
        ValueKind::Member { base, .. } => init_operand_is_pure(base),
        ValueKind::Len { value: inner, .. } => init_operand_is_pure(inner),
        ValueKind::Index { base, index } => {
            init_operand_is_pure(base) && init_operand_is_pure(index)
        }
        ValueKind::StructLit { fields, .. } => {
            fields.iter().all(|(_, field)| init_operand_is_pure(field))
        }
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().all(init_operand_is_pure)
                && fill.as_deref().map_or(true, init_operand_is_pure)
        }
        _ => true,
    }
}
