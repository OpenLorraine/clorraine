//! Zero-fill shape predicates shared by array fills.


use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

use super::FILL_LOOP_THRESHOLD;

/// True when a fill chain is a uniform constant zero.
///
/// The chain is an `ArrayLit` with no explicit elements at every nested level
/// and a leaf whose width-correct constant value is zero. A top-level prefix
/// before the fill is outside this predicate; the caller passes the fill value
/// itself. `Materialize` wrappers are followed at every level. An explicit
/// element list rejects the chain because the row is not uniform.
pub(super) fn uniform_zero_fill(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Materialize { value, .. } => uniform_zero_fill(value),
        ValueKind::ArrayLit { elements, fill } if elements.is_empty() => {
            fill.as_deref().is_some_and(|inner| {
                uniform_zero_fill(inner) || zero_fill_leaf(inner)
            })
        }
        _ => false,
    }
}

/// True when a leaf fill value is the width-correct constant zero.
///
/// A `Materialize` wrapper is followed before the constant test; the constant
/// helper itself does not unwrap one at the leaf.
pub(super) fn zero_fill_leaf(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Materialize { value, .. } => zero_fill_leaf(value),
        _ => super::super::expr::constant_fill_integer(value) == Some(0),
    }
}

/// True when the leaf type can be zeroed byte-wise.
///
/// Floats are excluded: their constant folding has separate accepted limits
/// and the measured shape is an integer. Every admitted type has a non-zero
/// width and an all-zero representation for zero.
pub(super) fn zero_fill_element(element: &Ty) -> bool {
    matches!(
        element.kind,
        TyKind::Scalar(
            clc_front::backend::ast::ScalarType::I8
                | clc_front::backend::ast::ScalarType::I16
                | clc_front::backend::ast::ScalarType::I32
                | clc_front::backend::ast::ScalarType::U8
                | clc_front::backend::ast::ScalarType::U16
                | clc_front::backend::ast::ScalarType::U32
                | clc_front::backend::ast::ScalarType::Usize
                | clc_front::backend::ast::ScalarType::Isize
                | clc_front::backend::ast::ScalarType::Bool
        )
    )
}

/// True when a nested fill can become one `memset`.
///
/// `covered_rows` is the number of rows after the explicit prefix. A uniform
/// zero fill with zero covered rows is still eligible: the caller emits
/// nothing and the 64-slot threshold applies only to a non-empty region. A
/// slice with a missing extent never compacts. The slot product uses
/// `checked_mul`; an overflow rejects.
pub(super) fn nested_zero_fill(
    fill: &Value,
    element: &Ty,
    extents: &[Option<usize>],
    covered_rows: usize,
) -> bool {
    if extents.len() < 2
        || extents.iter().any(|size| size.is_none())
        || !zero_fill_element(element)
        || !uniform_zero_fill(fill)
    {
        return false;
    }
    if covered_rows == 0 {
        return true;
    }
    let mut row_slots = 1usize;
    for extent in &extents[1..] {
        let Some(size) = extent else {
            return false;
        };
        let Some(next) = row_slots.checked_mul(*size) else {
            return false;
        };
        row_slots = next;
    }
    covered_rows
        .checked_mul(row_slots)
        .is_some_and(|slots| slots >= FILL_LOOP_THRESHOLD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clc_front::backend::ast::{ScalarType, UnaryOp};
    use clc_front::backend::ir::Value;

    /// An `i32` literal value.
    fn int(value: i128) -> Value {
        Value::new(Ty::scalar(ScalarType::I32), ValueKind::Int(value))
    }

    /// An `f32` literal value.
    fn float(value: f64) -> Value {
        Value::new(Ty::scalar(ScalarType::F32), ValueKind::Float(value))
    }

    /// A one-extent row fill with an optional inner value.
    fn array_fill(inner: Option<Value>) -> Value {
        Value::new(
            Ty::array(Ty::scalar(ScalarType::I32), vec![Some(9)]),
            ValueKind::ArrayLit {
                elements: Vec::new(),
                fill: inner.map(Box::new),
            },
        )
    }

    /// A one-extent row filled with zero.
    fn row_zero() -> Value {
        array_fill(Some(int(0)))
    }

    /// A materialized wrapper around a value.
    fn materialize(value: Value) -> Value {
        Value::new(
            value.ty.clone(),
            ValueKind::Materialize {
                temp: None,
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: true,
            },
        )
    }

    #[test]
    fn uniform_zero_accepts_zero_forms() {
        assert!(uniform_zero_fill(&array_fill(Some(int(0)))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::boolean(),
            ValueKind::Bool(false),
        )))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::scalar(ScalarType::U8),
            ValueKind::Char(0),
        )))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::scalar(ScalarType::U32),
            ValueKind::Int(0),
        )))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::scalar(ScalarType::I32),
            ValueKind::Cast {
                to: "i32".to_owned(),
                value: Box::new(int(0)),
            },
        )))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::scalar(ScalarType::I32),
            ValueKind::Unary {
                op: UnaryOp::Neg,
                operand: Box::new(int(0)),
            },
        )))));
    }

    #[test]
    fn uniform_zero_rejects_a_float_to_integer_cast() {
        let cast = Value::new(
            Ty::scalar(ScalarType::I32),
            ValueKind::Cast {
                to: "i32".to_owned(),
                value: Box::new(float(0.0)),
            },
        );
        assert!(!uniform_zero_fill(&array_fill(Some(cast))));
    }

    #[test]
    fn uniform_zero_rejects_non_zero_and_non_uniform() {
        assert!(!uniform_zero_fill(&array_fill(Some(int(7)))));
        assert!(!uniform_zero_fill(&array_fill(Some(float(0.0)))));
        let explicit = Value::new(
            Ty::array(Ty::scalar(ScalarType::I32), vec![Some(9)]),
            ValueKind::ArrayLit {
                elements: vec![int(0)],
                fill: None,
            },
        );
        assert!(!uniform_zero_fill(&explicit));
        assert!(!uniform_zero_fill(&int(0)));
    }

    #[test]
    fn uniform_zero_follows_materialize_at_every_level() {
        assert!(uniform_zero_fill(&array_fill(Some(materialize(int(0))))));
        assert!(uniform_zero_fill(&materialize(row_zero())));
    }

    #[test]
    fn nested_zero_fill_checks_the_extents_and_threshold() {
        let element = Ty::scalar(ScalarType::I32);
        let fill = row_zero();
        assert!(nested_zero_fill(&fill, &element, &[Some(8), Some(8)], 8));
        assert!(nested_zero_fill(&fill, &element, &[Some(8), Some(9)], 8));
        assert!(!nested_zero_fill(&fill, &element, &[Some(7), Some(9)], 7));
        assert!(!nested_zero_fill(&fill, &element, &[Some(8), None], 8));
        assert!(!nested_zero_fill(&fill, &element, &[Some(8)], 8));
        assert!(!nested_zero_fill(
            &fill,
            &Ty::scalar(ScalarType::F32),
            &[Some(8), Some(8)],
            8
        ));
        assert!(nested_zero_fill(&fill, &element, &[Some(8), Some(8)], 0));
        assert!(!nested_zero_fill(
            &fill,
            &element,
            &[Some(2), Some(2)],
            usize::MAX
        ));
    }
}
