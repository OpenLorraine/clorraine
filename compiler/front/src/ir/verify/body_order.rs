//! The evaluation order of a body's call arguments, checked against the
//! lowered values themselves.
//!
//! A call's arguments are evaluated in source order (spec 04 §3), but the C
//! translation evaluates what an argument leaves inline in an unspecified
//! order against the other arguments. So an argument that reads a
//! module-level binding inline, while a later argument of the same call
//! calls a function or updates a place (either can write the binding), must
//! have that read stored before the call: the lowering pins it into a
//! temporary. A read inside a nested call's arguments runs with that call
//! and is judged at that call.
//!
//! The verifier's six invariants are fixed; the violation is reported as
//! `read after move`, the one that names a read of a value that is no
//! longer the one the source reads.

use super::{Invariant, Violation};
use crate::ir::{Function, PlaceBase, Statement, Terminator, Value, ValueKind, TemplatePart};

/// Checks the argument order of every call in one body.
pub(super) fn check(function: &str, graph: &Function) -> Result<(), Violation> {
    for block in &graph.blocks {
        for (index, instr) in block.statements.iter().enumerate() {
            let at = || format!("block {} statement {index}", block.id);
            match &instr.statement {
                Statement::Assign { value, .. }
                | Statement::Adopt { value, .. }
                | Statement::Discard { value }
                | Statement::StorePointer { value, .. } => calls(value, function, &at)?,
                Statement::Call { args, receiver, .. } => {
                    let operands: Vec<&Value> = receiver.as_deref().into_iter().chain(args).collect();
                    arguments(&operands, function, &at)?;
                    for operand in operands {
                        calls(operand, function, &at)?;
                    }
                }
                _ => {}
            }
        }
        if let Terminator::Return { value: Some(value), .. } = &block.terminator {
            calls(value, function, &|| format!("block {} terminator", block.id))?;
        }
    }
    Ok(())
}

/// Checks every call inside `value`.
fn calls(value: &Value, function: &str, at: &dyn Fn() -> String) -> Result<(), Violation> {
    match &value.kind {
        ValueKind::Call { args, receiver, .. } => {
            let operands: Vec<&Value> = receiver.as_deref().into_iter().chain(args).collect();
            arguments(&operands, function, at)?;
        }
        ValueKind::ClosureCall { callable, args } => {
            let operands: Vec<&Value> = std::iter::once(callable.as_ref()).chain(args).collect();
            arguments(&operands, function, at)?;
        }
        _ => {}
    }
    for child in children(value) {
        calls(child, function, at)?;
    }
    Ok(())
}

/// Requires no argument followed by a writing argument to read a
/// module-level binding inline.
fn arguments(operands: &[&Value], function: &str, at: &dyn Fn() -> String) -> Result<(), Violation> {
    for (position, operand) in operands.iter().enumerate() {
        if operands[position + 1..].iter().any(|later| writes(later)) && reads_global_inline(operand) {
            return Err(Violation { invariant: Invariant::ReadAfterMove, function: function.to_owned(), position: at() });
        }
    }
    Ok(())
}

/// True when evaluating `value` can write storage: it calls, updates, or
/// fills a temporary with a value that does.
fn writes(value: &Value) -> bool {
    let here = match &value.kind {
        ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } => true,
        ValueKind::Unary { op, .. } => op.is_update(),
        _ => false,
    };
    here || children(value).into_iter().any(writes)
}

/// True when `value` reads a module-level binding inline: outside any
/// nested call, and outside a value a temporary is filled with ahead of the
/// statement.
fn reads_global_inline(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } | ValueKind::Materialize { .. } => false,
        ValueKind::Place(place) => matches!(place.base, PlaceBase::Global(_)),
        _ => children(value).into_iter().any(reads_global_inline),
    }
}

/// The values evaluated as part of `value`.
fn children(value: &Value) -> Vec<&Value> {
    match &value.kind {
        ValueKind::Call { args, receiver, .. } => receiver.as_deref().into_iter().chain(args).collect(),
        ValueKind::ClosureCall { callable, args } => std::iter::once(callable.as_ref()).chain(args).collect(),
        ValueKind::Member { base, .. } => vec![base],
        ValueKind::Index { base, index } => vec![base, index],
        ValueKind::Unary { operand, .. } => vec![operand],
        ValueKind::Binary { left, right, .. } => vec![left, right],
        ValueKind::Cast { value: inner, .. } => vec![inner],
        ValueKind::Conditional { condition, then_value, else_value } => vec![condition, then_value, else_value],
        ValueKind::StructLit { fields, .. } => fields.iter().map(|(_, field)| field).collect(),
        ValueKind::ArrayLit { elements, fill } => elements.iter().chain(fill.as_deref()).collect(),
        ValueKind::TemplateBuild(pieces) => pieces
            .iter()
            .filter_map(|piece| match piece {
                TemplatePart::Literal(_) => None,
                TemplatePart::Placeholder { value: inner, .. } => Some(inner),
            })
            .collect(),
        ValueKind::Intrinsic { args, .. } => args.iter().collect(),
        ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => vec![inner],
        ValueKind::RawView { pointer, length, .. } => vec![pointer, length],
        ValueKind::SliceView { source, lo, hi, .. } => vec![source, lo, hi],
        ValueKind::IsNaN(inner) => vec![inner],
        ValueKind::DiscardThen { effects, value: inner } => vec![effects, inner],
        ValueKind::Materialize { value: inner, .. } => vec![inner],
        _ => Vec::new(),
    }
}
