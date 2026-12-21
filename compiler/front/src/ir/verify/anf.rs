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
use crate::ir::{BlockId, Function, LenForm, Statement, Terminator, Value, ValueKind};
use crate::types::Ty;

/// Checks one concrete body against the A-normal-form rules.
pub(super) fn check(function: &str, graph: &Function, plan: &BodyPlan) -> Result<(), Violation> {
    for (block_id, block) in graph.blocks.iter().enumerate() {
        for (index, instr) in block.statements.iter().enumerate() {
            let at = || position(block_id, Position::Statement(index));
            let base = Ctx::new(plan, block_id, Position::Statement(index), Vec::new());
            match &instr.statement {
                Statement::Assign { value, .. } | Statement::Adopt { value, .. } => {
                    check_rhs(function, &at, value, &base.child(0))?;
                }
                Statement::Discard { value } => {
                    check_discard(function, &at, value, &base.child(0))?;
                }
                Statement::StorePointer { pointer, value } => {
                    check_no_effects(function, &at, pointer, &base.child(0))?;
                    check_rhs(function, &at, value, &base.child(1))?;
                }
                Statement::Call { args, receiver, .. } => {
                    let operands: Vec<&Value> = args.iter().chain(receiver.as_deref()).collect();
                    for (position, operand) in operands.into_iter().enumerate() {
                        check_no_effects(function, &at, operand, &base.child(position as u32))?;
                    }
                }
                Statement::MoveOutValue { value } => check_pure(function, &at, value, &base.child(0))?,
                Statement::Check { code, operands } => {
                    let Some(decision) = plan.check(&base.site) else {
                        return Err(nested(function, &at));
                    };
                    if decision.code != *code {
                        return Err(nested(function, &at));
                    }
                    if let Some(condition) = &decision.condition {
                        check_pure(function, &at, condition, &base)?;
                    }
                    for (position, operand) in operands.values().into_iter().enumerate() {
                        check_pure(function, &at, operand, &base.child(position as u32))?;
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
        let base = Ctx::new(plan, block_id, Position::Terminator, Vec::new());
        match &block.terminator {
            Terminator::Branch { condition, .. } => check_pure(function, &at, condition, &base.child(0))?,
            Terminator::Switch { value, arms, .. } => {
                check_pure(function, &at, value, &base.child(0))?;
                for (position, (label, _)) in arms.iter().enumerate() {
                    check_pure(function, &at, label, &base.child(1 + position as u32))?;
                }
            }
            Terminator::Return { value: Some(value), .. } => check_pure(function, &at, value, &base.child(0))?,
            Terminator::Return { value: None, .. } | Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
    Ok(())
}

/// Where a value is being checked, for plan lookups.
#[derive(Clone)]
struct Ctx<'a> {
    plan: &'a BodyPlan,
    site: OperandSite,
}

impl<'a> Ctx<'a> {
    fn new(plan: &'a BodyPlan, block: BlockId, position: Position, path: Vec<u32>) -> Self {
        Self {
            plan,
            site: OperandSite { block, position, path },
        }
    }

    fn child(&self, index: u32) -> Self {
        let mut path = self.site.path.clone();
        path.push(index);
        Self {
            plan: self.plan,
            site: OperandSite { block: self.site.block, position: self.site.position, path },
        }
    }

    /// True when an owned conditional plan sits at this value site.
    fn conditional_planned(&self) -> bool {
        self.plan.conditional(&self.site).is_some()
    }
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
            | ValueKind::Materialize { .. }
    )
}

/// A whole statement right-hand side: a call is allowed only at the top
/// level, and no other effect form or update may appear anywhere inside.
fn check_rhs(
    function: &str,
    at: &dyn Fn() -> String,
    value: &Value,
    ctx: &Ctx<'_>,
) -> Result<(), Violation> {
    match &value.kind {
        ValueKind::Call { args, receiver, .. } => {
            let operands: Vec<&Value> = args.iter().chain(receiver.as_deref()).collect();
            for (position, operand) in operands.into_iter().enumerate() {
                check_no_effects(function, at, operand, &ctx.child(position as u32))?;
            }
            Ok(())
        }
        ValueKind::Text { value, .. } => check_no_effects(function, at, value, &ctx.child(0)),
        ValueKind::Materialize { .. } => check_materialize(function, at, value, ctx),
        ValueKind::Closure { captures, .. } => {
            for (position, capture) in captures.iter().enumerate() {
                check_no_effects(function, at, capture, &ctx.child(position as u32))?;
            }
            Ok(())
        }
        ValueKind::ClosureCall { callable, args } => {
            match &callable.kind {
                ValueKind::Closure { captures, .. } => {
                    for (position, capture) in captures.iter().enumerate() {
                        check_no_effects(function, at, capture, &ctx.child(position as u32))?;
                    }
                }
                _ => check_no_effects(function, at, callable, &ctx.child(0))?,
            }
            for (position, arg) in args.iter().enumerate() {
                check_no_effects(function, at, arg, &ctx.child(1 + position as u32))?;
            }
            Ok(())
        }
        _ => check_no_effects(function, at, value, ctx),
    }
}

/// Rejects any effect form or update operator anywhere in `value`; pure
/// trapping operations remain allowed here so call arguments and callable
/// receivers keep their existing form until their operands are sequenced.
fn check_no_effects(
    function: &str,
    at: &dyn Fn() -> String,
    value: &Value,
    ctx: &Ctx<'_>,
) -> Result<(), Violation> {
    if let ValueKind::Conditional {
        condition,
        then_value,
        else_value,
    } = &value.kind
    {
        if ctx.conditional_planned() {
            // An owned conditional store is emitted as `if`/`else` branches by
            // the conditional plan: its condition is a pure value and each arm
            // is evaluated only on its own branch.
            check_no_effects(function, at, condition, &ctx.child(0))?;
            check_planned_arm(function, at, then_value, &ctx.child(1))?;
            check_planned_arm(function, at, else_value, &ctx.child(2))?;
            return Ok(());
        }
    }
    // A materialization is a deferred carrier: its fill runs only on the
    // evaluated path, so its value is validated like a statement right-hand
    // side instead of as an eager nested effect.
    if matches!(value.kind, ValueKind::Materialize { .. }) {
        return check_materialize(function, at, value, ctx);
    }
    if effect_form(&value.kind)
        || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
    {
        return Err(nested(function, at));
    }
    for (position, child) in value_children(value).into_iter().enumerate() {
        check_no_effects(function, at, child, &ctx.child(position as u32))?;
    }
    Ok(())
}

/// Checks a discarded statement value.
///
/// A discarded conditional evaluates only the selected arm, so its arms are
/// validated as path values rather than as eager nested expressions; every
/// other discarded value is an ordinary right-hand side.
fn check_discard(
    function: &str,
    at: &dyn Fn() -> String,
    value: &Value,
    ctx: &Ctx<'_>,
) -> Result<(), Violation> {
    if let ValueKind::Conditional {
        condition,
        then_value,
        else_value,
    } = &value.kind
    {
        check_no_effects(function, at, condition, &ctx.child(0))?;
        check_planned_arm(function, at, then_value, &ctx.child(1))?;
        return check_planned_arm(function, at, else_value, &ctx.child(2));
    }
    check_rhs(function, at, value, ctx)
}

/// Checks a materialization planned at this operand site.
fn check_materialize(
    function: &str,
    at: &dyn Fn() -> String,
    value: &Value,
    ctx: &Ctx<'_>,
) -> Result<(), Violation> {
    if ctx.plan.operations(&ctx.site).is_none() {
        return Err(nested(function, at));
    }
    let ValueKind::Materialize {
        value: inner,
        value_move_outs,
        ..
    } = &value.kind
    else {
        unreachable!("the caller matched a materialization");
    };
    check_rhs(function, at, inner, &ctx.child(0))?;
    for (position, moved) in value_move_outs.iter().enumerate() {
        check_no_effects(function, at, moved, &ctx.child(1 + position as u32))?;
    }
    Ok(())
}

/// Checks an arm of a planned owned conditional: calls are evaluated on the
/// selected branch by the conditional plan, while retired lowering forms and
/// updates must still have been lowered to ordinary statements.
fn check_planned_arm(
    function: &str,
    at: &dyn Fn() -> String,
    value: &Value,
    ctx: &Ctx<'_>,
) -> Result<(), Violation> {
    if let ValueKind::Conditional {
        condition,
        then_value,
        else_value,
    } = &value.kind
    {
        check_no_effects(function, at, condition, &ctx.child(0))?;
        check_planned_arm(function, at, then_value, &ctx.child(1))?;
        check_planned_arm(function, at, else_value, &ctx.child(2))?;
        return Ok(());
    }
    for (position, child) in value_children(value).into_iter().enumerate() {
        check_planned_arm(function, at, child, &ctx.child(position as u32))?;
    }
    Ok(())
}

/// Requires `value` to be a pure value: no effect form, update, trapping
/// index or division/remainder, or float-to-integer conversion.
fn check_pure(
    function: &str,
    at: &dyn Fn() -> String,
    value: &Value,
    ctx: &Ctx<'_>,
) -> Result<(), Violation> {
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
        ValueKind::Member { base, .. } => check_pure(function, at, base, &ctx.child(0)),
        ValueKind::Len { value: inner, form } => {
            let effective = match form {
                LenForm::Unresolved => ctx.plan.len_form(&ctx.site).unwrap_or(LenForm::Unresolved),
                other => *other,
            };
            if matches!(effective, LenForm::Zero | LenForm::Extent(_)) {
                // A zero or structural extent read is a constant; its operand
                // is not evaluated at the concrete instance.
                return Ok(());
            }
            check_pure(function, at, inner, &ctx.child(0))
        }
        ValueKind::RawView { pointer, length, .. } => {
            check_pure(function, at, pointer, &ctx.child(0))?;
            check_pure(function, at, length, &ctx.child(1))
        }
        ValueKind::SliceView { source, lo, hi, .. } => {
            check_pure(function, at, source, &ctx.child(0))?;
            check_pure(function, at, lo, &ctx.child(1))?;
            check_pure(function, at, hi, &ctx.child(2))
        }
        ValueKind::IsNaN(inner) => check_pure(function, at, inner, &ctx.child(0)),
        ValueKind::Unary { op, operand } => {
            if op.is_update() {
                return Err(nested(function, at));
            }
            check_pure(function, at, operand, &ctx.child(0))
        }
        ValueKind::Binary { op, left, right } => {
            if matches!(op, crate::ast::BinaryOp::Div | crate::ast::BinaryOp::Rem) {
                return Err(nested(function, at));
            }
            check_pure(function, at, left, &ctx.child(0))?;
            check_pure(function, at, right, &ctx.child(1))
        }
        ValueKind::Cast { value: inner, .. } => {
            if is_float_to_integer(&inner.ty, &value.ty) {
                return Err(nested(function, at));
            }
            check_pure(function, at, inner, &ctx.child(0))
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            if ctx.conditional_planned() {
                check_pure(function, at, condition, &ctx.child(0))?;
                check_planned_arm(function, at, then_value, &ctx.child(1))?;
                return check_planned_arm(function, at, else_value, &ctx.child(2));
            }
            check_pure(function, at, condition, &ctx.child(0))?;
            check_pure(function, at, then_value, &ctx.child(1))?;
            check_pure(function, at, else_value, &ctx.child(2))
        }
        ValueKind::StructLit { fields, .. } => {
            for (position, (_, field)) in fields.iter().enumerate() {
                check_pure(function, at, field, &ctx.child(position as u32))?;
            }
            Ok(())
        }
        ValueKind::ArrayLit { elements, fill } => {
            for (position, element) in elements.iter().enumerate() {
                check_pure(function, at, element, &ctx.child(position as u32))?;
            }
            if let Some(fill) = fill {
                check_pure(function, at, fill, &ctx.child(elements.len() as u32))?;
            }
            Ok(())
        }
        ValueKind::TemplateBuild(pieces) => {
            let mut position = 0u32;
            for piece in pieces {
                if let crate::ir::TemplatePart::Placeholder { value, .. } = piece {
                    check_pure(function, at, value, &ctx.child(position))?;
                    position += 1;
                }
            }
            Ok(())
        }
        ValueKind::Index { base, index } if matches!(ctx.site.position, Position::Terminator) => {
            check_pure(function, at, base, &ctx.child(0))?;
            check_pure(function, at, index, &ctx.child(1))
        }
        ValueKind::Index { .. }
        | ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
        | ValueKind::Closure { .. }
        | ValueKind::Materialize { .. } => Err(nested(function, at)),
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
