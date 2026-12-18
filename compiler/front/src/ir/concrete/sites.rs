//! Operand sites: one numbering of a shared graph's operands.
//!
//! Every instance of a declaration shares its lowered graph, so an operand is
//! identified by where it sits in that graph rather than by an instance-local
//! name. The numbering is fixed by the order the functions below list a
//! statement's, a terminator's and a value's operands.

use crate::ir::{BlockId, Function, Statement, Terminator, Value, ValueKind, TemplatePart};

/// Where an operand sits in a shared graph.
///
/// A site names the block, the statement or terminator, and a path: the
/// first step selects one of the statement's root operands in the order
/// [`statement_operands`] or [`terminator_operands`] lists them, and each
/// later step selects a nested operand in the order [`value_children`] lists
/// them. The empty path names a call statement itself. Every instance of a
/// declaration shares the numbering, because the graph is shared.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperandSite {
    /// The block the operand belongs to.
    pub block: BlockId,
    /// The statement or terminator within the block.
    pub position: Position,
    /// The operand's path below that statement or terminator.
    pub path: Vec<u32>,
}

/// A statement or the terminator within one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Position {
    /// The statement at this index.
    Statement(usize),
    /// The block's terminator.
    Terminator,
}

/// The root operands of one statement, in their fixed numbering order.
pub fn statement_operands(statement: &Statement) -> Vec<&Value> {
    match statement {
        Statement::Assign { value, .. }
        | Statement::Adopt { value, .. }
        | Statement::MoveOutValue { value }
        | Statement::Discard { value } => vec![value],
        Statement::StorePointer { pointer, value } => vec![pointer, value],
        Statement::Guards { checks } => checks.iter().collect(),
        Statement::Check { operands, .. } => operands.values(),
        Statement::Call { args, receiver, .. } => {
            args.iter().chain(receiver.as_deref()).collect()
        }
        Statement::Move { .. }
        | Statement::MoveOut { .. }
        | Statement::Borrow { .. }
        | Statement::Drop { .. }
        | Statement::ReleaseTemp(_)
        | Statement::Defer { .. }
        | Statement::ScopeEnd { .. }
        | Statement::ScopeExit { .. }
        | Statement::Nop => Vec::new(),
    }
}

/// The root operands of one terminator, in their fixed numbering order.
pub fn terminator_operands(terminator: &Terminator) -> Vec<&Value> {
    match terminator {
        Terminator::Branch { condition, .. } => vec![condition],
        Terminator::Switch { value, arms, .. } => {
            std::iter::once(value).chain(arms.iter().map(|(label, _)| label)).collect()
        }
        Terminator::Return { value, .. } => value.iter().collect(),
        Terminator::Goto(_) | Terminator::Unreachable => Vec::new(),
    }
}

/// The nested operands of one value, in their fixed numbering order.
pub fn value_children(value: &Value) -> Vec<&Value> {
    match &value.kind {
        ValueKind::Call { args, receiver, .. } => args.iter().chain(receiver.as_deref()).collect(),
        ValueKind::Member { base, .. } => vec![base],
        ValueKind::Index { base, index } => vec![base, index],
        ValueKind::Unary { operand, .. } => vec![operand],
        ValueKind::Binary { left, right, .. } => vec![left, right],
        ValueKind::Cast { value, .. } => vec![value],
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => vec![condition, then_value, else_value],
        ValueKind::StructLit { fields, .. } => fields.iter().map(|(_, field)| field).collect(),
        ValueKind::ArrayLit { elements, fill } => elements.iter().chain(fill.as_deref()).collect(),
        ValueKind::TemplateBuild(pieces) => pieces
            .iter()
            .filter_map(|piece| match piece {
                TemplatePart::Placeholder { value, .. } => Some(value),
                _ => None,
            })
            .collect(),
        ValueKind::Intrinsic { args, .. } => args.iter().collect(),
        ValueKind::Len { value, .. } | ValueKind::Text { value, .. } => vec![value],
        ValueKind::RawView { pointer, length, .. } => vec![pointer, length],
        ValueKind::SliceView { source, lo, hi, .. } => vec![source, lo, hi],
        ValueKind::IsNaN(inner) => vec![inner],
        ValueKind::Closure { captures, .. } => captures.iter().collect(),
        ValueKind::ClosureCall { callable, args } => {
            std::iter::once(&**callable).chain(args.iter()).collect()
        }
        ValueKind::DiscardThen { effects, value } => vec![effects, value],
        ValueKind::Materialize {
            value,
            value_move_outs,
            ..
        } => std::iter::once(&**value).chain(value_move_outs.iter()).collect(),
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
        | ValueKind::Temp(_) => Vec::new(),
    }
}

/// Calls `visit` for every operand of a graph with its site, roots before
/// their children, in block, position and path order.
pub fn for_each_operand<'g>(function: &'g Function, mut visit: impl FnMut(&OperandSite, &'g Value)) {
    fn walk<'g>(
        site: &mut OperandSite,
        value: &'g Value,
        visit: &mut impl FnMut(&OperandSite, &'g Value),
    ) {
        visit(site, value);
        for (index, child) in value_children(value).into_iter().enumerate() {
            site.path.push(index as u32);
            walk(site, child, visit);
            site.path.pop();
        }
    }
    for (block_id, block) in function.blocks.iter().enumerate() {
        for (index, instr) in block.statements.iter().enumerate() {
            let mut site = OperandSite {
                block: block_id,
                position: Position::Statement(index),
                path: Vec::new(),
            };
            for (root, value) in statement_operands(&instr.statement).into_iter().enumerate() {
                site.path.push(root as u32);
                walk(&mut site, value, &mut visit);
                site.path.pop();
            }
        }
        let mut site = OperandSite {
            block: block_id,
            position: Position::Terminator,
            path: Vec::new(),
        };
        for (root, value) in terminator_operands(&block.terminator).into_iter().enumerate() {
            site.path.push(root as u32);
            walk(&mut site, value, &mut visit);
            site.path.pop();
        }
    }
}

/// The roots of every place whose address a body takes (`&place`), through
/// any field and element, except the address an element or pointer store
/// writes through, which does not outlive its own statement.
pub fn address_taken_roots(function: &Function) -> Vec<crate::ir::PlaceBase> {
    fn root(value: &Value) -> Option<crate::ir::PlaceBase> {
        match &value.kind {
            ValueKind::Place(place) => Some(place.base.clone()),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => root(base),
            _ => None,
        }
    }
    let mut roots = Vec::new();
    for_each_operand(function, |site, value| {
        let store_pointer = site.path == [0]
            && matches!(
                (site.position, function.blocks.get(site.block)),
                (Position::Statement(index), Some(block))
                    if matches!(block.statements.get(index).map(|instr| &instr.statement), Some(Statement::StorePointer { .. }))
            );
        if store_pointer {
            return;
        }
        if let ValueKind::Unary {
            op: crate::ast::UnaryOp::AddressOf,
            operand,
        } = &value.kind
        {
            if let Some(base) = root(operand) {
                if !roots.contains(&base) {
                    roots.push(base);
                }
            }
        }
    });
    roots
}
