//! Storage, move, and projected-place queries shared across emission.


use clc_front::backend::ir::{Place, Target, PlaceBase, Value, ValueKind, TemplatePart};
use clc_front::backend::ast::UnaryOp;

use super::unread::value_reads_place;

/// True when a planned release names `place`: the place itself, or the
/// compiler temporary it roots at.
pub(in crate::codegen) fn releases_place(target: &Target, place: &Place) -> bool {
    match target {
        Target::Place(released) => released == place,
        Target::Temp(temp) => place.projections.is_empty() && place.base == PlaceBase::Temp(*temp),
        _ => false,
    }
}

/// True when a value is a projection chain rooted at a raw dereference.
///
/// A `(*p).field` or `(*p).items[i].field` read consumes the caller's pointee
/// exactly as the bare `*p` read does, so the store, return, and literal field
/// handlers must empty the selected member through the pointer. A place or a
/// fresh call result roots elsewhere and needs no pointee move.
pub(in crate::codegen) fn value_moves_pointee(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
            value_moves_pointee(base)
        }
        _ => false,
    }
}

/// True when a lowered value reads caller-owned storage a move must empty.
///
/// A place or compiler temporary is storage; a member or element whose base
/// chain roots at one is a projection of that storage. A fresh call result or
/// literal owns no caller storage, so a field of a call result is copied
/// without being emptied.
pub(in crate::codegen) fn arm_has_storage_root(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. } => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
            arm_has_storage_root(base)
        }
        // A raw-deref read names the caller's pointee: a move copies it and
        // empties the storage through the same pointer.
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        _ => false,
    }
}

/// True when a value reads a deferred fill anywhere in its projection chain.
///
/// A [`ValueKind::Materialize`] is filled by a statement before the construct
/// that reads it, so a C aggregate initializer would hoist the fill ahead of
/// the fields it is written between; the per-field store form keeps the
/// source order. The walk descends projections and nested literals, because a
/// field that projects through a literal (`(Box { v: mk().a }).v`) carries
/// the inner field's deferred fill.
pub(in crate::codegen) fn has_deferred_fill(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Materialize { .. } => true,
        ValueKind::Member { base, .. } => has_deferred_fill(base),
        ValueKind::Index { base, index } => {
            has_deferred_fill(base) || has_deferred_fill(index)
        }
        // A unary operator over a deferred fill — a raw-deref read's pointer
        // fill lives in its operand — stores its value at its own turn.
        ValueKind::Unary { operand, .. } => has_deferred_fill(operand),
        ValueKind::StructLit { fields, .. } => {
            fields.iter().any(|(_, field)| has_deferred_fill(field))
        }
        _ => false,
    }
}

/// True when a value reads any part of the place rooted at `target`'s base.
///
/// The check is deliberately broad: any projection of the same base counts,
/// because releasing the target would invalidate every projection of it.
pub(in crate::codegen) fn value_reads_base(value: &Value, target: &Place) -> bool {
    value_reads_place(value, &|place| place.base == target.base)
}

/// True when a value reads through a raw pointer anywhere.
///
/// A raw pointer may name the same storage as the fixed-array destination even
/// when the spelling differs (an alias binding or a call-rooted pointer), so a
/// literal that contains a raw read is conservatively treated as self-reading.
pub(in crate::codegen) fn value_reads_raw_deref(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } => value_reads_raw_deref(base),
        ValueKind::Index { base, index } => {
            value_reads_raw_deref(base) || value_reads_raw_deref(index)
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            value_reads_raw_deref(condition)
                || value_reads_raw_deref(then_value)
                || value_reads_raw_deref(else_value)
        }
        ValueKind::Binary { left, right, .. } => {
            value_reads_raw_deref(left) || value_reads_raw_deref(right)
        }
        ValueKind::Cast { value, .. } => value_reads_raw_deref(value),
        ValueKind::StructLit { fields, .. } => {
            fields.iter().any(|(_, field)| value_reads_raw_deref(field))
        }
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().any(value_reads_raw_deref)
                || fill.as_deref().is_some_and(value_reads_raw_deref)
        }
        ValueKind::Call { args, receiver, .. } => {
            receiver.as_deref().is_some_and(value_reads_raw_deref)
                || args.iter().any(value_reads_raw_deref)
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

/// True when one rendered place may name the same storage as another.
///
/// An exact place is the obvious case; a projection of either place may also
/// overlap it. The runtime range capture decides the taken subrange, so this
/// only has to be conservative about containment.
pub(in crate::codegen) fn place_may_overlap(place: &str, target: &str) -> bool {
    place == target
        || place
            .strip_prefix(target)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
        || target
            .strip_prefix(place)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}

/// The root place a pointer's addressed projection reads.
///
/// A store pointer is `&(place)` or `&(place.projection)`, so walking the
/// member and element bases reaches the storage whose element array the
/// source literal may also read.
pub(in crate::codegen) fn pointer_root_place(value: &Value) -> Option<&Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place),
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
            pointer_root_place(base)
        }
        // A raw-deref operand projects through the pointer, so its root place
        // is the pointer binding itself.
        ValueKind::Unary {
            op: UnaryOp::Deref,
            operand,
        } => pointer_root_place(operand),
        _ => None,
    }
}

/// True when a value names existing storage without re-running an effect.
///
/// A place, a temporary, a member or element of a stable value with a stable
/// index, an effect-free scalar expression (a literal, a cast, or a pure
/// unary/binary over stable operands), and an address-of of one are stable:
/// appending an element index re-reads the same storage or the same value. A
/// call, a conditional, an update, or a member/element of a by-value rvalue is
/// not stable; re-reading it could re-run an effect or take an address of a
/// value with no address. A materialization names the temporary the earlier
/// lowering filled, so it is stable when it records a temp or a destination.
pub(in crate::codegen) fn stable_storage_value(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        // Literal scalars have no effect to repeat. They are the common
        // constant index in a volatile-source row such as `h[0]`; rejecting
        // them would route the row through a temporary and copy from the
        // volatile source with `memcpy`.
        ValueKind::Int(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Float(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_) => true,
        ValueKind::Materialize {
            temp, destination, ..
        } => temp.is_some() || destination.is_some(),
        ValueKind::Member { base, .. } => stable_storage_value(base),
        ValueKind::Index { base, index } => {
            stable_storage_value(base) && stable_storage_value(index)
        }
        ValueKind::Unary { op, operand } => !op.is_update() && stable_storage_value(operand),
        ValueKind::Binary { left, right, .. } => {
            stable_storage_value(left) && stable_storage_value(right)
        }
        ValueKind::Cast { value, .. } => stable_storage_value(value),
        _ => false,
    }
}

/// True when a value reads any named binding.
///
/// An element target is reached through a pointer into the container it
/// belongs to — a borrow-loop binding, for example — so a right-hand side
/// that reads a local, a parameter, or a module-level binding can read the
/// very storage the target occupies through a different base. The release
/// must wait for the right-hand side in every such case; the save costs one
/// local and is always safe.
pub(in crate::codegen) fn value_reads_named_binding(value: &Value) -> bool {
    value_reads_place(value, &|place| {
        matches!(
            place.base,
            PlaceBase::Local(_) | PlaceBase::Param(_) | PlaceBase::Global(_)
        )
    })
}

/// True when a value reads an element reached through a loop alias.
///
/// A `for (borrow e in xs)` binding has no storage of its own: it holds the
/// addressed element of the iterable. A store into that iterable can overwrite
/// the element the alias reads, so the release must wait for the right-hand
/// side exactly as it does for a named view.
pub(in crate::codegen) fn value_reads_alias(value: &Value) -> bool {
    value_reads_place(value, &|place| {
        matches!(place.base, PlaceBase::DerefTemp { .. })
    })
}

/// True when an owned conditional arm names projected storage.
///
/// A projected arm may reach the destination through another index or alias
/// spelling, so the branch compares the two storage addresses instead of the
/// rendered text.
pub(in crate::codegen) fn arm_is_projected_place(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Member { .. } | ValueKind::Index { .. } => true,
        ValueKind::Place(place) => {
            !place.projections.is_empty()
                || matches!(place.base, PlaceBase::DerefTemp { .. })
        }
        _ => false,
    }
}

/// True when a value renders as a pure projection over existing storage.
///
/// Such a value can be named twice — once for an address comparison and once
/// for the move — without running a side effect or filling a deferred
/// temporary. A call, literal, or deferred operand returns false.
/// True when a value's storage address is a stable, side-effect-free place.
///
/// A runtime alias guard may re-read the source address after the value's
/// guards; a pointer operand that is a place or a temporary is stable, while a
/// call or a materialized expression may run again.
pub(in crate::codegen) fn value_is_stable_alias_source(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        ValueKind::Unary {
            op: UnaryOp::Deref,
            operand,
        } => match &operand.kind {
            ValueKind::Place(_) | ValueKind::Temp(_) => true,
            // `*(&a.items)` names the same storage through an address-of; the
            // address is stable when the inner place is.
            ValueKind::Unary {
                op: UnaryOp::AddressOf,
                operand,
            } => value_is_stable_alias_source(operand),
            _ => false,
        },
        ValueKind::Member { base, .. } => value_is_stable_alias_source(base),
        ValueKind::Index { base, index } => {
            value_is_stable_alias_source(base)
                && matches!(
                    index.kind,
                    ValueKind::Int(_) | ValueKind::Place(_) | ValueKind::Temp(_)
                )
        }
        _ => false,
    }
}

pub(in crate::codegen) fn value_names_storage(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        // A raw-deref read names the caller's pointee: the store may alias it
        // through a different pointer expression.
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } => value_names_storage(base),
        ValueKind::Index { base, index } => {
            value_names_storage(base)
                && matches!(
                    index.kind,
                    ValueKind::Int(_) | ValueKind::Place(_) | ValueKind::Temp(_)
                )
        }
        _ => false,
    }
}

/// The object a rendered target addresses when the target spells its address.
///
/// An element target rendered from its address (`*(&(a[i]))`) names the same
/// object as the bare lvalue (`a[i]`), so the branch compares against the
/// object instead of emitting an address comparison the C compiler folds to a
/// tautology.
pub(in crate::codegen) fn target_object_text(target_c: &str) -> &str {
    let mut text = target_c;
    loop {
        if let Some(inner) = text
            .strip_prefix("*(&(")
            .and_then(|rest| rest.strip_suffix("))"))
        {
            text = inner;
            continue;
        }
        if let Some(inner) = text
            .strip_prefix("&(")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            text = inner;
            continue;
        }
        if let Some(inner) = text
            .strip_prefix('(')
            .and_then(|rest| rest.strip_suffix(')'))
        {
            text = inner;
            continue;
        }
        return text;
    }
}

