//! Initializer helper predicates, call-name spelling and pure-value checks.

use std::collections::BTreeSet;

use clc_front::backend::ast::{
    Expr, ExprKind, ScalarType, UnaryOp,
};
use clc_front::backend::ir::{
    Place, PlaceBase, Projection, Value, ValueKind,
};
use clc_front::backend::own::{pin_positions, OperandClass};
use clc_front::backend::types::{Ty, TyKind};


/// The simple name a callee expression carries, for a program-level call.
pub(super) fn callee_name(callee: &Expr) -> Option<String> {
    match &callee.kind {
        ExprKind::Name(name) => Some(name.clone()),
        ExprKind::Qualified(name) => name.segments.last().cloned(),
        ExprKind::Member { name, .. } => Some(name.clone()),
        _ => None,
    }
}

/// The callee name of a program-level call, keeping a module path whole.
///
/// A module-qualified free-function call names the loaded module's declaration,
/// so every segment is kept and a same-named function of the caller's module
/// never displaces it. A member callee carries its receiver separately, so it
/// keeps the simple member name.
pub(super) fn qualified_callee_name(callee: &Expr) -> String {
    match &callee.kind {
        ExprKind::Qualified(name) if name.segments.len() >= 2 => name.segments.join("."),
        _ => callee_name(callee).unwrap_or_default(),
    }
}

/// True when a value is a guard-free, effect-free constant shape.
///
/// The constant evaluator alone also folds division/remainder (including the
/// `MIN / -1` trap), float-to-integer casts, conditionals, materialized
/// temporaries, and short-circuit operands whose current emission carries a
/// guard or an evaluated side effect. The data-template path removes the
/// per-element statements, so it accepts only a literal, a non-float
/// scalar-to-scalar cast, and `Neg`/`BitNot`/`Not` over another accepted
/// value. Everything else keeps the existing guard-bearing path.
pub(super) fn guard_free_constant(value: &Value) -> bool {
    pub(super) fn non_float_scalar(ty: &Ty) -> bool {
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

/// True when a module array value has an element-wise fill form.
///
/// A literal, a place (or a member or index projection over one), and a
/// conditional whose arms are fillable all have an element-wise form. A call
/// result has one too, because the fill binds it into an init local first:
/// a fixed-array-returning call writes through a hidden destination, and a
/// call that a projection reads through is bound for the same reason, so no
/// element store re-evaluates it.
pub(super) fn fills_element_wise(value: &Value) -> bool {
    match &value.kind {
        ValueKind::ArrayLit { .. } | ValueKind::Place(_) => true,
        ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => fills_element_wise(base),
        ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } => fills_element_wise(then_value) && fills_element_wise(else_value),
        _ => false,
    }
}

/// One element value of a filled array.
///
/// A literal contributes its listed element, else its fill; an omitted
/// element keeps the zero state the global declaration starts from (`None`).
/// A conditional selects each element from its chosen arm, and any other form
/// is place-rooted, so the element reads the base at the constant index.
pub(super) fn fill_element_value(value: &Value, index: usize, element_ty: &Ty) -> Option<Value> {
    match &value.kind {
        ValueKind::ArrayLit { elements, fill } => {
            elements.get(index).cloned().or_else(|| fill.as_deref().cloned())
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => Some(Value::new(
            element_ty.clone(),
            ValueKind::Conditional {
                condition: condition.clone(),
                then_value: Box::new(fill_element_value(then_value, index, element_ty)?),
                else_value: Box::new(fill_element_value(else_value, index, element_ty)?),
            },
        )),
        _ => Some(Value::new(
            element_ty.clone(),
            ValueKind::Index {
                base: Box::new(value.clone()),
                index: Box::new(Value::new(Ty::usize_ty(), ValueKind::Int(index as i128))),
            },
        )),
    }
}

/// The local name a stored init read names, when the value is one.
///
/// The materializing walk spells the read of an init local it stored as a
/// bare place. Only the walk and the fill preparation create those locals — a
/// module initializer has no source locals — so a place over an `__cl_itmp`
/// name is exactly a value some step already stored, and a caller can reuse
/// the stored read instead of storing a second copy.
pub(super) fn stored_init_read_name(value: &Value) -> Option<String> {
    let ValueKind::Place(place) = &value.kind else {
        return None;
    };
    if !place.projections.is_empty() {
        return None;
    }
    match &place.base {
        PlaceBase::Local(name) if name.starts_with("__cl_itmp") => Some(name.clone()),
        _ => None,
    }
}

/// True when the order rule pins an operand of class `earlier` ahead of
/// later operands of the classes `later` (see [`pin_positions`]).
pub(super) fn init_operand_pinned(earlier: OperandClass, later: &[OperandClass]) -> bool {
    let mut classes = Vec::with_capacity(later.len() + 1);
    classes.push(earlier);
    classes.extend_from_slice(later);
    pin_positions(&classes)[0]
}

/// True when a place is an init local the walk stored.
///
/// A projection recorded on the place carries no step types, so it could
/// step through a pointer; only the bare local counts.
pub(super) fn place_reads_init_local(place: &Place) -> bool {
    place.projections.is_empty() && matches!(&place.base, PlaceBase::Local(name) if name.starts_with("__cl_itmp"))
}

/// The address that identifies one node of a value being walked.
pub(super) fn value_address(value: &Value) -> usize {
    value as *const Value as usize
}

/// Records the array literals a module array fill prepares element by
/// element: the literals the fill preparation descends into, through
/// conditional arms, projection bases, and call operands, exactly as
/// `prepare_walked_fill_value` does.
pub(super) fn collect_fill_rows(value: &Value, rows: &mut BTreeSet<usize>) {
    match &value.kind {
        ValueKind::ArrayLit { elements, fill } => {
            rows.insert(value_address(value));
            for part in elements.iter().chain(fill.as_deref()) {
                collect_fill_rows(part, rows);
            }
        }
        ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } => {
            collect_fill_rows(then_value, rows);
            collect_fill_rows(else_value, rows);
        }
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => collect_fill_rows(base, rows),
        ValueKind::Call { args, receiver, .. } => {
            for part in receiver.as_deref().into_iter().chain(args) {
                collect_fill_rows(part, rows);
            }
        }
        ValueKind::ClosureCall { callable, args } => {
            for part in std::iter::once(&**callable).chain(args) {
                collect_fill_rows(part, rows);
            }
        }
        ValueKind::Text { value: inner, .. } => collect_fill_rows(inner, rows),
        _ => {}
    }
}

/// True when a module array fill's preparation binds part of an element by a
/// statement before the elements are stored: a call or closure call, a
/// conditional's condition, and a run-time index, here or in a projection
/// base or nested row.
pub(super) fn init_fill_binds(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } | ValueKind::Conditional { .. } => true,
        ValueKind::Index { base, index } => init_fill_binds(base) || !init_operand_is_pure(index),
        ValueKind::Member { base, .. } => init_fill_binds(base),
        ValueKind::ArrayLit { elements, fill } => elements.iter().chain(fill.as_deref()).any(init_fill_binds),
        _ => false,
    }
}

/// A field chain over a conditional whose every arm reads an init local,
/// as the conditional of those fields: `(c ? a : b).p` is `c ? a.p : b.p`.
pub(super) fn projected_init_conditional(value: &Value) -> Option<Value> {
    let mut steps = Vec::new();
    let mut node = value;
    while let ValueKind::Member { base, name } = &node.kind {
        steps.push((name.clone(), node.ty.clone()));
        node = base;
    }
    if steps.is_empty() || !matches!(node.kind, ValueKind::Conditional { .. }) {
        return None;
    }
    steps.reverse();
    push_init_projection(node, &steps)
}

pub(super) fn push_init_projection(value: &Value, steps: &[(String, Ty)]) -> Option<Value> {
    match &value.kind {
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => Some(Value::new(
            steps.last()?.1.clone(),
            ValueKind::Conditional {
                condition: condition.clone(),
                then_value: Box::new(push_init_projection(then_value, steps)?),
                else_value: Box::new(push_init_projection(else_value, steps)?),
            },
        )),
        _ if is_init_read(value) => Some(steps.iter().fold(value.clone(), |base, (name, ty)| {
            Value::new(
                ty.clone(),
                ValueKind::Member {
                    base: Box::new(base),
                    name: name.clone(),
                },
            )
        })),
        _ => None,
    }
}

/// True when an init function's value reads storage: an init local or a
/// position of one. A field or element of a call's result reads no
/// storage: the call made the value, and nothing else owns it.
pub(super) fn is_init_read(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => is_init_read(base),
        _ => false,
    }
}

/// True when a lowered divisor is a constant that cannot fault: not `0`, and
/// not `-1`, which overflows a signed minimum.
pub(super) fn safe_init_divisor(divisor: &Value) -> bool {
    match &divisor.kind {
        ValueKind::Int(value) => *value != 0 && *value != -1,
        ValueKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => matches!(operand.kind, ValueKind::Int(value) if value != 0 && value != 1),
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

/// The init local a value reads and the position below it, spelled `.field`
/// and `[index]` (`[?]` for a run-time index), when it reads one.
pub(in crate::codegen) fn init_source_position(value: &Value) -> Option<(String, String)> {
    match &value.kind {
        ValueKind::Place(Place { base: PlaceBase::Local(name), projections, .. }) => {
            let path = projections
                .iter()
                .map(|projection| match projection {
                    Projection::Field(field) => format!(".{field}"),
                    Projection::Element(Some(index)) => format!("[{index}]"),
                    Projection::Element(None) | Projection::ElementTemp(_) => "[?]".to_owned(),
                })
                .collect();
            Some((name.clone(), path))
        }
        ValueKind::Member { base, name } => init_source_position(base).map(|(local, path)| (local, format!("{path}.{name}"))),
        ValueKind::Index { base, index } => {
            let step = match index.kind {
                ValueKind::Int(position) => format!("[{position}]"),
                _ => "[?]".to_owned(),
            };
            init_source_position(base).map(|(local, path)| (local, format!("{path}{step}")))
        }
        _ => None,
    }
}

/// A value rebuilt from `value` with a new shape: the same type and the
/// same initializer occurrence.
pub(super) fn rebuilt(value: &Value, kind: ValueKind) -> Value {
    let mut rebuilt = Value::new(value.ty.clone(), kind);
    rebuilt.occurrence = value.occurrence;
    rebuilt
}

/// The conditional a field chain reads its fields of: `(c ? a : b).p` reads
/// `p` of the conditional `c ? a : b`.
pub(super) fn projected_conditional_base(value: &Value) -> Option<&Value> {
    let mut node = value;
    let mut steps = 0;
    while let ValueKind::Member { base, .. } = &node.kind {
        node = base;
        steps += 1;
    }
    (steps > 0 && matches!(node.kind, ValueKind::Conditional { .. })).then_some(node)
}

#[cfg(test)]
mod guard_free_constant_tests {
    use super::*;
    use clc_front::backend::ast::BinaryOp;

    fn int() -> Value {
        Value::new(Ty::i32_ty(), ValueKind::Int(1))
    }

    fn f32_ty() -> Ty {
        Ty {
            kind: TyKind::Scalar(ScalarType::F32),
            nullable: false,
        }
    }

    #[test]
    fn accepts_literals_casts_and_unaries() {
        assert!(guard_free_constant(&int()));
        assert!(guard_free_constant(&Value::new(
            Ty::boolean(),
            ValueKind::Bool(true)
        )));
        assert!(guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Cast {
                to: "i32".to_owned(),
                value: Box::new(int()),
            }
        )));
        assert!(guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Unary {
                op: UnaryOp::Neg,
                operand: Box::new(int()),
            }
        )));
        assert!(guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Unary {
                op: UnaryOp::BitNot,
                operand: Box::new(int()),
            }
        )));
        assert!(guard_free_constant(&Value::new(
            Ty::boolean(),
            ValueKind::Unary {
                op: UnaryOp::Not,
                operand: Box::new(Value::new(Ty::boolean(), ValueKind::Bool(true))),
            }
        )));
    }

    #[test]
    fn rejects_binary_float_conditional_and_place() {
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Binary {
                op: BinaryOp::Add,
                left: Box::new(int()),
                right: Box::new(int()),
            }
        )));
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Cast {
                to: "i32".to_owned(),
                value: Box::new(Value::new(f32_ty(), ValueKind::Float(1.5))),
            }
        )));
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Conditional {
                condition: Box::new(Value::new(Ty::boolean(), ValueKind::Bool(true))),
                then_value: Box::new(int()),
                else_value: Box::new(int()),
            }
        )));
        let place = Place::local("x");
        assert!(!guard_free_constant(&Value::place(place)));
    }
}

#[cfg(test)]
mod guard_free_constant_call_tests {
    use super::*;

    #[test]
    fn rejects_calls_and_intrinsics() {
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Call {
                callee: "f".to_owned(),
                type_args: Vec::new(),
                args: Vec::new(),
                receiver: None,
            }
        )));
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Intrinsic {
                name: "len".to_owned(),
                args: Vec::new(),
                type_arg: None,
            }
        )));
    }
}
