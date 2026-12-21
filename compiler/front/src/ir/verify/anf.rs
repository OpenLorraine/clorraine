//! Checks the A-normal-form shape of a concrete body.
//!
//! An A-normal-form body keeps every effect at statement level. A call may
//! appear only as the whole right-hand side of an assignment, adoption,
//! pointer store or discard, or as a call statement; templates, closures,
//! closure calls, intrinsics, guarded materializations, effects attached to a
//! conditional value, and update operators are retired effect forms. Check
//! statements carry pure operands, every check site has a planned decision,
//! and a planned condition is itself pure. Terminator values and move-out
//! values are pure too.

use super::{Invariant, Violation};
use crate::ir::actions::BodyPlan;
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::{BlockId, Function, Statement, Terminator, Value, ValueKind};
use crate::types::Ty;

/// Checks one concrete body against the A-normal-form rules.
pub(super) fn check(function: &str, graph: &Function, plan: &BodyPlan) -> Result<(), Violation> {
    for (block_id, block) in graph.blocks.iter().enumerate() {
        for (index, instr) in block.statements.iter().enumerate() {
            let at = || position(block_id, Position::Statement(index));
            match &instr.statement {
                Statement::Assign { value, .. } | Statement::Adopt { value, .. } => {
                    check_rhs(function, &at, value)?;
                }
                Statement::StorePointer { pointer, value } => {
                    check_no_effects(function, &at, pointer)?;
                    check_rhs(function, &at, value)?;
                }
                Statement::Call { args, receiver, .. } => {
                    if let Some(receiver) = receiver {
                        check_no_effects(function, &at, receiver)?;
                    }
                    for arg in args {
                        check_no_effects(function, &at, arg)?;
                    }
                }
                Statement::Discard { value } => check_rhs(function, &at, value)?,
                Statement::MoveOutValue { value } => check_pure(function, &at, value)?,
                Statement::Guards { .. } => return Err(nested(function, &at)),
                Statement::Check { code, operands } => {
                    let site = OperandSite {
                        block: block_id,
                        position: Position::Statement(index),
                        path: Vec::new(),
                    };
                    let Some(decision) = plan.check(&site) else {
                        return Err(nested(function, &at));
                    };
                    if decision.code != *code {
                        return Err(nested(function, &at));
                    }
                    if let Some(condition) = &decision.condition {
                        check_pure(function, &at, condition)?;
                    }
                    for operand in operands.values() {
                        check_pure(function, &at, operand)?;
                    }
                }
                Statement::Move { .. }
                | Statement::MoveOut { .. }
                | Statement::Borrow { .. }
                | Statement::Drop { .. }
                | Statement::ReleaseTemp(_)
                | Statement::Defer { .. }
                | Statement::ScopeEnd { .. }
                | Statement::ScopeExit { .. }
                | Statement::Nop => {}
            }
        }
        let at = || position(block_id, Position::Terminator);
        match &block.terminator {
            Terminator::Branch { condition, .. } => check_pure(function, &at, condition)?,
            Terminator::Switch { value, arms, .. } => {
                check_pure(function, &at, value)?;
                for (label, _) in arms {
                    check_pure(function, &at, label)?;
                }
            }
            Terminator::Return { value: Some(value), .. } => check_pure(function, &at, value)?,
            Terminator::Return { value: None, .. } | Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
    Ok(())
}

/// The IR position text of one site.
fn position(block: BlockId, position: Position) -> String {
    match position {
        Position::Statement(index) => format!("block {block} statement {index}"),
        Position::Terminator => format!("block {block} terminator"),
    }
}

/// A `nested effect` report at `at`.
fn nested(function: &str, at: &dyn Fn() -> String) -> Violation {
    Violation {
        invariant: Invariant::NestedEffect,
        function: function.to_owned(),
        position: at(),
    }
}

/// True when `kind` is an effect-bearing value form that must not stay nested
/// or stand as an ordinary value.
fn effect_form(kind: &ValueKind) -> bool {
    matches!(
        kind,
        ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
            | ValueKind::Closure { .. }
            | ValueKind::Intrinsic { .. }
            | ValueKind::Materialize { .. }
            | ValueKind::DiscardThen { .. }
    )
}

/// A whole statement right-hand side: a call is allowed only at the top
/// level, and no other effect form or update may appear anywhere inside.
fn check_rhs(function: &str, at: &dyn Fn() -> String, value: &Value) -> Result<(), Violation> {
    match &value.kind {
        ValueKind::Call { args, receiver, .. } => {
            if let Some(receiver) = receiver {
                check_no_effects(function, at, receiver)?;
            }
            for arg in args {
                check_no_effects(function, at, arg)?;
            }
            Ok(())
        }
        ValueKind::Text { value, .. } => check_no_effects(function, at, value),
        // A closure value or a call through one is a statement-level effect
        // form like a call during the lowering migration; only its captures
        // and arguments must stay pure here.
        ValueKind::Closure { captures, .. } => {
            for capture in captures {
                check_no_effects(function, at, capture)?;
            }
            Ok(())
        }
        ValueKind::ClosureCall { callable, args } => {
            match &callable.kind {
                ValueKind::Closure { captures, .. } => {
                    for capture in captures {
                        check_no_effects(function, at, capture)?;
                    }
                }
                _ => check_no_effects(function, at, callable)?,
            }
            for arg in args {
                check_no_effects(function, at, arg)?;
            }
            Ok(())
        }
        _ => check_no_effects(function, at, value),
    }
}

/// Rejects any effect form or update operator anywhere in `value`; pure
/// trapping operations remain allowed here so call arguments and callable
/// receivers keep their existing form until their operands are sequenced.
fn check_no_effects(function: &str, at: &dyn Fn() -> String, value: &Value) -> Result<(), Violation> {
    if effect_form(&value.kind)
        || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
    {
        return Err(nested(function, at));
    }
    for child in value_children(value) {
        check_no_effects(function, at, child)?;
    }
    Ok(())
}

/// Requires `value` to be a pure value: no effect form, update, trapping
/// index or division/remainder, or float-to-integer conversion.
fn check_pure(function: &str, at: &dyn Fn() -> String, value: &Value) -> Result<(), Violation> {
    match &value.kind {
        ValueKind::SizeOf(_)
        | ValueKind::OffsetOf { .. }
        | ValueKind::Place(_)
        | ValueKind::Int(_)
        | ValueKind::Float(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_)
        | ValueKind::Aggregate
        | ValueKind::Temp(_) => Ok(()),
        ValueKind::Member { base, .. } => check_pure(function, at, base),
        ValueKind::Len { value, .. } => check_pure(function, at, value),
        ValueKind::RawView { pointer, length, .. } => {
            check_pure(function, at, pointer)?;
            check_pure(function, at, length)
        }
        ValueKind::SliceView { source, lo, hi, .. } => {
            check_pure(function, at, source)?;
            check_pure(function, at, lo)?;
            check_pure(function, at, hi)
        }
        ValueKind::IsNaN(inner) => check_pure(function, at, inner),
        ValueKind::Unary { op, operand } => {
            if op.is_update() {
                return Err(nested(function, at));
            }
            check_pure(function, at, operand)
        }
        ValueKind::Binary { op, left, right } => {
            if matches!(op, crate::ast::BinaryOp::Div | crate::ast::BinaryOp::Rem) {
                return Err(nested(function, at));
            }
            check_pure(function, at, left)?;
            check_pure(function, at, right)
        }
        ValueKind::Cast { value: inner, .. } => {
            if is_float_to_integer(&inner.ty, &value.ty) {
                return Err(nested(function, at));
            }
            check_pure(function, at, inner)
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            check_pure(function, at, condition)?;
            check_pure(function, at, then_value)?;
            check_pure(function, at, else_value)
        }
        ValueKind::StructLit { fields, .. } => {
            for (_, field) in fields {
                check_pure(function, at, field)?;
            }
            Ok(())
        }
        ValueKind::ArrayLit { elements, fill } => {
            for element in elements {
                check_pure(function, at, element)?;
            }
            if let Some(fill) = fill {
                check_pure(function, at, fill)?;
            }
            Ok(())
        }
        ValueKind::TemplateBuild(pieces) => {
            for piece in pieces {
                if let crate::ir::TemplatePart::Placeholder { value, .. } = piece {
                    check_pure(function, at, value)?;
                }
            }
            Ok(())
        }
        ValueKind::Index { .. }
        | ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
        | ValueKind::Closure { .. }
        | ValueKind::Intrinsic { .. }
        | ValueKind::Materialize { .. }
        | ValueKind::DiscardThen { .. } => Err(nested(function, at)),
    }
}

/// True when converting `from` to `to` is a float-to-integer conversion.
fn is_float_to_integer(from: &Ty, to: &Ty) -> bool {
    to.is_integer() && from.is_numeric() && !from.is_integer()
}

/// The operands evaluated inside `value`, in their fixed numbering order.
fn value_children(value: &Value) -> Vec<&Value> {
    crate::ir::concrete::value_children(value)
}
