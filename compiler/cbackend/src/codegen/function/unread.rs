//! Unread-local analysis and stack-frame byte totals.

use std::collections::BTreeSet;

use clc_front::backend::ir::{self, Place, Statement, Terminator, Value, ValueKind, TemplatePart};
use clc_front::backend::types::Ty;


/// The declared locals the emitted C never reads as a value.
///
/// A declaration target and a `sizeof` unused marker already use a local, so
/// only the value positions count: a right-hand side, a call argument, a store,
/// a move source, a dropped place, and a terminator's condition or return. A
/// local reached only from a write is absent from the result, so the emitter
/// can mark it unused and keep the generated C free of
/// `-Wunused-but-set-variable`. `drop_reads` says whether the plan releases a
/// dropped place at its statement or return: a maybe-owning type that
/// substitutes to a duplicable one is not released, so the local stays unread.
pub(in crate::codegen) fn unread_locals(
    function: &ir::Function,
    drop_reads: impl Fn(ir::OperandSite, &Place) -> bool,
    null_shape: impl Fn(&Ty) -> bool,
    null_capable: impl Fn(&Ty) -> bool,
    place_ty: impl Fn(&Place) -> Ty,
) -> BTreeSet<String> {
    let mut read: BTreeSet<String> = BTreeSet::new();
    let site = |block: usize, position: ir::Position| ir::OperandSite { block, position, path: Vec::new() };
    for (block_id, block) in function.blocks.iter().enumerate() {
        for (index, instr) in block.statements.iter().enumerate() {
            match &instr.statement {
                Statement::Assign { target, value } => {
                    note_store_value(value, &target.ty, &mut read, &null_shape, &null_capable);
                }
                Statement::Adopt { target, value } => {
                    note_store_value(value, &target.ty, &mut read, &null_shape, &null_capable);
                }
                Statement::Move { target, source } => {
                    // A null-shaped source lowers to the target's own empty
                    // value, so the move does not read it.
                    if !(null_shape(&place_ty(source))
                        && !null_shape(&place_ty(target))
                        && null_capable(&place_ty(target)))
                    {
                        note_place(source, &mut read);
                    }
                }
                Statement::StorePointer { pointer, value } => {
                    note_value(pointer, &mut read, &null_shape);
                    note_value(value, &mut read, &null_shape);
                }
                Statement::Call { args, receiver, .. } => {
                    if let Some(receiver) = receiver {
                        note_value(receiver, &mut read, &null_shape);
                    }
                    for arg in args {
                        // A null-shaped argument lowers to its parameter's own
                        // null value, so the call does not read it.
                        if !null_shape(&arg.ty) {
                            note_value(arg, &mut read, &null_shape);
                        }
                    }
                }
                Statement::Discard { value } => note_value(value, &mut read, &null_shape),
                Statement::Guards { checks } => {
                    for check in checks {
                        note_value(check, &mut read, &null_shape);
                    }
                }
                Statement::Drop { place, .. } => {
                    if drop_reads(site(block_id, ir::Position::Statement(index)), place) {
                        note_place(place, &mut read);
                    }
                }
                // A generated owner released at its statement's end is read by
                // that release, exactly as a scope drop reads it.
                Statement::ReleaseTemp(release) => {
                    let place = release.place();
                    if drop_reads(site(block_id, ir::Position::Statement(index)), &place) {
                        note_place(&place, &mut read);
                    }
                }
                _ => {}
            }
        }
        if let Terminator::Return { releases, .. } = &block.terminator {
            for release in releases {
                let place = release.place();
                if drop_reads(site(block_id, ir::Position::Terminator), &place) {
                    note_place(&place, &mut read);
                }
            }
        }
        match &block.terminator {
            Terminator::Branch { condition, .. } => note_value(condition, &mut read, &null_shape),
            Terminator::Switch { value, arms, .. } => {
                note_value(value, &mut read, &null_shape);
                for (label, _) in arms {
                    note_value(label, &mut read, &null_shape);
                }
            }
            Terminator::Return {
                value: Some(value), ..
            } => {
                note_store_value(value, &function.ret, &mut read, &null_shape, &null_capable);
            }
            _ => {}
        }
    }
    function
        .locals
        .iter()
        .map(|local| local.name.clone())
        .filter(|name| !read.contains(name))
        .collect()
}


/// Walks a value and reports whether any place it reads matches `matches`.
pub(in crate::codegen) fn value_reads_place(value: &Value, matches: &dyn Fn(&Place) -> bool) -> bool {
    value_reads_with(value, matches, &|_| false)
}

/// The walk behind [`value_reads_place`]: true when some place in `value`
/// satisfies `matches`, or some compiler temporary it reads satisfies
/// `temps`.
pub(in crate::codegen) fn value_reads_with(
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
        ValueKind::StructLit { fields, .. } => fields
            .iter()
            .any(|(_, field)| value_reads_with(field, matches, temps)),
        ValueKind::ArrayLit { elements, fill } => {
            elements
                .iter()
                .any(|element| value_reads_with(element, matches, temps))
                || fill
                    .as_deref()
                    .is_some_and(|fill| value_reads_with(fill, matches, temps))
        }
        ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
            TemplatePart::Literal(_) => false,
            TemplatePart::Placeholder { value: inner, .. } => value_reads_with(inner, matches, temps),
        }),
        ValueKind::Call {
            args, receiver, ..
        } => {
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
        ValueKind::Closure { captures, .. } => {
            captures.iter().any(|capture| value_reads_with(capture, matches, temps))
        }
        ValueKind::ClosureCall { callable, args } => {
            value_reads_with(callable, matches, temps)
                || args.iter().any(|arg| value_reads_with(arg, matches, temps))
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

/// Records the local a place names, if any.
pub(in crate::codegen) fn note_place(place: &Place, read: &mut BTreeSet<String>) {
    if let ir::PlaceBase::Local(name) = &place.base {
        read.insert(name.clone());
    }
}

/// Records the locals a store or return value reads.
///
/// A conditional renders per arm, so the destination distributes over the
/// arms: a null-shaped arm at a null-capable destination lowers to the
/// destination's own empty value and is not read, while the condition and
/// every other arm keep the ordinary walk. A null-shaped value outside a
/// conditional is skipped the same way.
pub(in crate::codegen) fn note_store_value(
    value: &Value,
    dest: &Ty,
    read: &mut BTreeSet<String>,
    null_shape: &impl Fn(&Ty) -> bool,
    null_capable: &impl Fn(&Ty) -> bool,
) {
    if let ValueKind::Conditional {
        condition,
        then_value,
        else_value,
    } = &value.kind
    {
        note_value(condition, read, null_shape);
        for arm in [then_value, else_value] {
            note_store_value(arm, dest, read, null_shape, null_capable);
        }
        return;
    }
    if null_shape(&value.ty) && !null_shape(dest) && null_capable(dest) {
        return;
    }
    note_value(value, read, null_shape);
}

/// Records every local named anywhere inside a value.
///
/// `null_shape` marks the null literal's shape: a value that lowers to its
/// destination's own empty value is not read by the emitted code, so it is
/// skipped everywhere the destination is not that shape itself.
pub(in crate::codegen) fn note_value(value: &Value, read: &mut BTreeSet<String>, null_shape: &impl Fn(&Ty) -> bool) {
    match &value.kind {
        ValueKind::Place(place) => note_place(place, read),
        ValueKind::DiscardThen { effects, value } => {
            note_value(effects, read, null_shape);
            note_value(value, read, null_shape);
        }
        ValueKind::Member { base, .. } => note_value(base, read, null_shape),
        ValueKind::Index { base, index } => {
            note_value(base, read, null_shape);
            note_value(index, read, null_shape);
        }
        ValueKind::Unary { operand, .. } => note_value(operand, read, null_shape),
        ValueKind::Binary { left, right, .. } => {
            note_value(left, read, null_shape);
            note_value(right, read, null_shape);
        }
        ValueKind::Cast { value: inner, .. } => note_value(inner, read, null_shape),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            note_value(condition, read, null_shape);
            // A null-shaped arm lowers to the destination's own empty value,
            // so the arm is not read.
            for arm in [then_value, else_value] {
                if !null_shape(&arm.ty) {
                    note_value(arm, read, null_shape);
                }
            }
        }
        ValueKind::StructLit { fields, .. } => {
            for (_, field) in fields {
                // A null-shaped field stores the destination's own empty
                // value, so it is not read.
                if !null_shape(&field.ty) {
                    note_value(field, read, null_shape);
                }
            }
        }
        ValueKind::ArrayLit { elements, fill } => {
            for element in elements {
                // A null-shaped element stores the destination's own empty
                // value, so it is not read.
                if !null_shape(&element.ty) {
                    note_value(element, read, null_shape);
                }
            }
            if let Some(fill) = fill {
                if !null_shape(&fill.ty) {
                    note_value(fill, read, null_shape);
                }
            }
        }
        ValueKind::TemplateBuild(pieces) => {
            for piece in pieces {
                if let TemplatePart::Placeholder { value: inner, .. } = piece {
                    note_value(inner, read, null_shape);
                }
            }
        }
        ValueKind::Call {
            args, receiver, ..
        } => {
            if let Some(receiver) = receiver {
                note_value(receiver, read, null_shape);
            }
            for arg in args {
                // A null-shaped argument lowers to its parameter's own null
                // value, exactly as the call emission renders it; a
                // conditional keeps its own path.
                // The emission renders the argument through the parameter's
                // type, which the walk does not carry here: a null-shaped
                // argument is skipped, and an unnecessary marker only uses
                // the local harmlessly.
                if !(null_shape(&arg.ty)
                    && !matches!(arg.kind, ValueKind::Conditional { .. }))
                {
                    note_value(arg, read, null_shape);
                }
            }
        }
        ValueKind::Intrinsic { args, .. } => {
            for arg in args {
                note_value(arg, read, null_shape);
            }
        }
        ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => note_value(inner, read, null_shape),
        ValueKind::RawView { pointer, length, .. } => {
            note_value(pointer, read, null_shape);
            note_value(length, read, null_shape);
        }
        ValueKind::SliceView { source, lo, hi, .. } => {
            note_value(source, read, null_shape);
            note_value(lo, read, null_shape);
            note_value(hi, read, null_shape);
        }
        ValueKind::IsNaN(inner) => note_value(inner, read, null_shape),
        ValueKind::Materialize { value: inner, .. } => note_value(inner, read, null_shape),
        ValueKind::Closure { captures, .. } => {
            for capture in captures {
                note_value(capture, read, null_shape);
            }
        }
        ValueKind::ClosureCall { callable, args } => {
            note_value(callable, read, null_shape);
            for arg in args {
                note_value(arg, read, null_shape);
            }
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
        | ValueKind::Aggregate
        | ValueKind::Temp(_) => {}
    }
}

/// The bytes a stack frame needs for values of these sizes.
///
/// A value whose size is unknown is left out rather than guessed, so it
/// cannot hide the size of the others.
pub(in crate::codegen) fn frame_bytes(sizes: impl IntoIterator<Item = Option<usize>>) -> usize {
    sizes
        .into_iter()
        .flatten()
        .fold(0usize, |total, size| total.saturating_add(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_with_one_unknown_value_still_counts_the_others() {
        assert_eq!(frame_bytes([Some(2048), None, Some(4)]), 2052);
        assert_eq!(frame_bytes([None, None]), 0);
        assert_eq!(frame_bytes([Some(usize::MAX), Some(1)]), usize::MAX);
    }
}
