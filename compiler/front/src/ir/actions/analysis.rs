//! What a lowered value reads, as the ownership plan needs to know it.
//!
//! These walks decide whether a store's right side may observe the old value
//! of its destination, whether a value moves the pointee of a raw read, and
//! whether a value names storage that a runtime alias comparison can address.
//! They read the graph only, never a concrete type.

use crate::ast::UnaryOp;
use crate::ir::{Place, PlaceBase, Value, ValueKind, TemplatePart};
use crate::types::TyKind;

/// True when a value is a projection chain rooted at a raw dereference, so a
/// store of it moves the caller's pointee.
pub(super) fn value_moves_pointee(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => value_moves_pointee(base),
        _ => false,
    }
}

/// True when a value reads storage a move must empty: a place, a compiler
/// temporary, a raw dereference, or a projection rooted at one. A field of a
/// fresh call result owns no caller storage.
pub(super) fn arm_has_storage_root(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. } => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => arm_has_storage_root(base),
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        _ => false,
    }
}

/// True when a value reads any part of the storage rooted at `target`'s base.
pub(super) fn value_reads_base(value: &Value, target: &Place) -> bool {
    value_reads_with(value, &|place| place.base == target.base, &|_| false)
}

/// True when a value reads through a raw pointer anywhere.
pub(super) fn value_reads_raw_deref(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } => value_reads_raw_deref(base),
        ValueKind::Index { base, index } => value_reads_raw_deref(base) || value_reads_raw_deref(index),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            value_reads_raw_deref(condition)
                || value_reads_raw_deref(then_value)
                || value_reads_raw_deref(else_value)
        }
        ValueKind::Binary { left, right, .. } => value_reads_raw_deref(left) || value_reads_raw_deref(right),
        ValueKind::Cast { value, .. } => value_reads_raw_deref(value),
        ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| value_reads_raw_deref(field)),
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().any(value_reads_raw_deref) || fill.as_deref().is_some_and(value_reads_raw_deref)
        }
        ValueKind::Call { args, receiver, .. } => {
            receiver.as_deref().is_some_and(value_reads_raw_deref) || args.iter().any(value_reads_raw_deref)
        }
        ValueKind::Intrinsic { args, .. } => args.iter().any(value_reads_raw_deref),
        ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => value_reads_raw_deref(inner),
        ValueKind::RawView { pointer, length, .. } => {
            value_reads_raw_deref(pointer) || value_reads_raw_deref(length)
        }
        ValueKind::SliceView { source, lo, hi, .. } => {
            value_reads_raw_deref(source)
                || value_reads_raw_deref(lo)
                || value_reads_raw_deref(hi)
        }
        ValueKind::IsNaN(inner) => value_reads_raw_deref(inner),
        ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
            TemplatePart::Literal(_) => false,
            TemplatePart::Placeholder { value: inner, .. } => value_reads_raw_deref(inner),
        }),
        ValueKind::Materialize { value, .. } => value_reads_raw_deref(value),
        ValueKind::ClosureCall { callable, args } => {
            value_reads_raw_deref(callable) || args.iter().any(value_reads_raw_deref)
        }
        ValueKind::Closure { captures, .. } => captures.iter().any(value_reads_raw_deref),
        _ => false,
    }
}

/// True when a value reads any named binding: a local, a parameter, or a
/// module-level binding.
pub(super) fn value_reads_named_binding(value: &Value) -> bool {
    value_reads_with(
        value,
        &|place| matches!(place.base, PlaceBase::Local(_) | PlaceBase::Param(_) | PlaceBase::Global(_)),
        &|_| false,
    )
}

/// True when a value reads an element reached through a loop alias.
pub(super) fn value_reads_alias(value: &Value) -> bool {
    value_reads_with(value, &|place| matches!(place.base, PlaceBase::DerefTemp { .. }), &|_| false)
}

/// True when a value names existing storage that a second reading addresses
/// again: a place, a temporary, a raw dereference, or a projection of one
/// with a stable index.
pub(super) fn value_names_storage(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } => value_names_storage(base),
        ValueKind::Index { base, index } => {
            value_names_storage(base)
                && matches!(index.kind, ValueKind::Int(_) | ValueKind::Place(_) | ValueKind::Temp(_))
        }
        _ => false,
    }
}

/// True when a value's storage address is a stable, side-effect-free place.
pub(super) fn value_is_stable_alias_source(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        ValueKind::Unary {
            op: UnaryOp::Deref,
            operand,
        } => match &operand.kind {
            ValueKind::Place(_) | ValueKind::Temp(_) => true,
            ValueKind::Unary {
                op: UnaryOp::AddressOf,
                operand,
            } => value_is_stable_alias_source(operand),
            _ => false,
        },
        ValueKind::Member { base, .. } => value_is_stable_alias_source(base),
        ValueKind::Index { base, index } => {
            value_is_stable_alias_source(base)
                && matches!(index.kind, ValueKind::Int(_) | ValueKind::Place(_) | ValueKind::Temp(_))
        }
        _ => false,
    }
}

/// True when a stored value is a constant or a function name, which reads no
/// storage at all.
pub(super) fn store_value_is_constant(value: &Value) -> bool {
    matches!(
        value.kind,
        ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
    )
}

/// True when a store pointer is the address of a member or element chain
/// rooted in storage no global names: a local, a temporary, a parameter, a
/// capture, a loop alias, or the pointee of a lent parameter.
pub(super) fn pointer_targets_local_storage(pointer: &Value) -> bool {
    fn rooted_locally(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => !matches!(place.base, PlaceBase::Global(_)),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => rooted_locally(base),
            ValueKind::Temp(_) => true,
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                !matches!(operand.ty.kind, TyKind::Raw(_))
                    && matches!(&operand.kind, ValueKind::Place(place) if matches!(place.base, PlaceBase::Param(_)))
            }
            _ => false,
        }
    }
    match &pointer.kind {
        ValueKind::Unary {
            op: UnaryOp::AddressOf,
            operand,
        } => rooted_locally(operand),
        _ => false,
    }
}

/// The binding or temporary a pointer or a projection chain roots at:
/// `&ws[i].xs` roots at `ws`, whatever its index.
pub(super) fn root_base(value: &Value) -> Option<PlaceBase> {
    match &value.kind {
        ValueKind::Place(place) => Some(place.base.clone()),
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => root_base(base),
        ValueKind::Unary {
            op: UnaryOp::AddressOf,
            operand,
        } => root_base(operand),
        _ => None,
    }
}

/// True when some place in `value` satisfies `matches`, or some compiler
/// temporary it reads satisfies `temps`.
pub(super) fn value_reads_with(
    value: &Value,
    matches: &dyn Fn(&Place) -> bool,
    temps: &dyn Fn(&Value) -> bool,
) -> bool {
    match &value.kind {
        ValueKind::Place(place) => matches(place),
        ValueKind::DiscardThen { effects, value } => {
            value_reads_with(effects, matches, temps) || value_reads_with(value, matches, temps)
        }
        ValueKind::Member { base, .. } => value_reads_with(base, matches, temps),
        ValueKind::Index { base, index } => {
            value_reads_with(base, matches, temps) || value_reads_with(index, matches, temps)
        }
        ValueKind::Unary { operand, .. } => value_reads_with(operand, matches, temps),
        ValueKind::Binary { left, right, .. } => {
            value_reads_with(left, matches, temps) || value_reads_with(right, matches, temps)
        }
        ValueKind::Cast { value: inner, .. } => value_reads_with(inner, matches, temps),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            value_reads_with(condition, matches, temps)
                || value_reads_with(then_value, matches, temps)
                || value_reads_with(else_value, matches, temps)
        }
        ValueKind::StructLit { fields, .. } => {
            fields.iter().any(|(_, field)| value_reads_with(field, matches, temps))
        }
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().any(|element| value_reads_with(element, matches, temps))
                || fill.as_deref().is_some_and(|fill| value_reads_with(fill, matches, temps))
        }
        ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
            TemplatePart::Literal(_) => false,
            TemplatePart::Placeholder { value: inner, .. } => value_reads_with(inner, matches, temps),
        }),
        ValueKind::Call { args, receiver, .. } => {
            receiver
                .as_deref()
                .is_some_and(|receiver| value_reads_with(receiver, matches, temps))
                || args.iter().any(|arg| value_reads_with(arg, matches, temps))
        }
        ValueKind::Intrinsic { args, .. } => args.iter().any(|arg| value_reads_with(arg, matches, temps)),
        ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => value_reads_with(inner, matches, temps),
        ValueKind::RawView { pointer, length, .. } => {
            value_reads_with(pointer, matches, temps) || value_reads_with(length, matches, temps)
        }
        ValueKind::SliceView { source, lo, hi, .. } => {
            value_reads_with(source, matches, temps)
                || value_reads_with(lo, matches, temps)
                || value_reads_with(hi, matches, temps)
        }
        ValueKind::IsNaN(inner) => value_reads_with(inner, matches, temps),
        ValueKind::Materialize { value: inner, .. } => value_reads_with(inner, matches, temps),
        ValueKind::Closure { captures, .. } => captures.iter().any(|capture| value_reads_with(capture, matches, temps)),
        ValueKind::ClosureCall { callable, args } => {
            value_reads_with(callable, matches, temps) || args.iter().any(|arg| value_reads_with(arg, matches, temps))
        }
        ValueKind::SizeOf(_)
        | ValueKind::OffsetOf { .. }
        | ValueKind::Int(_)
        | ValueKind::Float(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_)
        | ValueKind::Aggregate => false,
        ValueKind::Temp(_) => temps(value),
    }
}
