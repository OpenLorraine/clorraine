//! The locals, temporaries and parameters that the written C never reads.

use std::collections::BTreeSet;

use clc_ir::{concrete, graph};
use clc_ir::graph::{LenForm, Place, Projection, Statement, Terminator, Value, ValueKind};
use clc_ir::ops::UnaryOp;
use clc_ir::types::Ty;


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
    function: &graph::Function,
    drop_reads: impl Fn(concrete::OperandSite, &Place) -> bool,
    null_shape: impl Fn(&Ty) -> bool,
    null_capable: impl Fn(&Ty) -> bool,
    place_ty: impl Fn(&Place) -> Ty,
) -> BTreeSet<String> {
    let mut read: BTreeSet<String> = BTreeSet::new();
    let site = |block: usize, position: concrete::Position| concrete::OperandSite { block, position, path: Vec::new() };
    for (block_id, block) in function.blocks.iter().enumerate() {
        for (index, instr) in block.statements.iter().enumerate() {
            match &instr.statement {
                // An array stored into itself is not written either.
                Statement::Assign { target, value }
                    if named_place(value).is_some_and(|source| same_place(&source, target)) && place_ty(target).is_fixed_array() => {}
                Statement::Assign { target, value } => {
                    note_store_value(value, &target.ty, &mut read, &null_shape, &null_capable);
                }
                Statement::Adopt { target, value } => {
                    note_store_value(value, &target.ty, &mut read, &null_shape, &null_capable);
                }
                Statement::Move { target, source } => {
                    // A null-shaped source lowers to the target's own empty
                    // value, so the move does not read it. A move of a place
                    // into itself is not written at all.
                    let empty = null_shape(&place_ty(source))
                        && !null_shape(&place_ty(target))
                        && null_capable(&place_ty(target));
                    if target != source && !empty {
                        note_place(source, &mut read);
                    }
                }
                Statement::StorePointer { pointer, value }
                    if value.ty.is_fixed_array()
                        && matches!(&pointer.kind, ValueKind::Unary { op: UnaryOp::AddressOf, operand }
                            if named_place(operand).zip(named_place(value)).is_some_and(|(one, two)| same_place(&one, &two))) => {}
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
                Statement::Drop { place, .. } => {
                    if drop_reads(site(block_id, concrete::Position::Statement(index)), place) {
                        note_place(place, &mut read);
                    }
                }
                // A generated owner released at its statement's end is read by
                // that release, exactly as a scope drop reads it.
                Statement::ReleaseTemp(release) => {
                    let place = release.place();
                    if drop_reads(site(block_id, concrete::Position::Statement(index)), &place) {
                        note_place(&place, &mut read);
                    }
                }
                _ => {}
            }
        }
        if let Terminator::Return { releases, .. } = &block.terminator {
            for release in releases {
                let place = release.place();
                if drop_reads(site(block_id, concrete::Position::Terminator), &place) {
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


/// The place that a read, or a chain of constant selections over one, names.
fn named_place(value: &Value) -> Option<Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place.clone()),
        ValueKind::Member { base, name } => {
            let mut place = named_place(base)?;
            place.projections.push(Projection::Field(name.clone()));
            Some(place)
        }
        ValueKind::Index { base, index } => {
            let step = match index.kind {
                ValueKind::Int(at) => Projection::Element(Some(usize::try_from(at).ok()?)),
                ValueKind::Temp(at) => Projection::ElementTemp(at),
                _ => return None,
            };
            let mut place = named_place(base)?;
            place.projections.push(step);
            Some(place)
        }
        _ => None,
    }
}

/// True when two places are one storage by their spelling.
fn same_place(one: &Place, two: &Place) -> bool {
    one.base == two.base && one.projections == two.projections
}

/// Records the local a place names, if any.
pub(in crate::codegen) fn note_place(place: &Place, read: &mut BTreeSet<String>) {
    if let graph::PlaceBase::Local(name) = &place.base {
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
        // A length the type gives is written as a constant: the operand does
        // not appear in the C.
        ValueKind::Len { form: LenForm::Extent(_) | LenForm::Zero, .. } => {}
        ValueKind::Len { value: inner, .. } => note_value(inner, read, null_shape),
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
