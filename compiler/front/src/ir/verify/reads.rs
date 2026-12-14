//! Reads and branch facts: what a statement reads, and which side of a
//! `?:` or `&&`/`||` a path takes.
//!
//! A read of an owned place requires the place to hold its value on every
//! path that reaches the read. A branch on a boolean place records the
//! place's value for each successor path until the place is written, so a
//! conditional on the same place reads only the side the path selects.

use super::flow::{projected_place, Checker};
use super::state::{Places, Root, MOVED, RELEASED, TRANSFERRED};
use super::{Invariant, Violation};
use crate::ast::{BinaryOp, UnaryOp};
use crate::ir::concrete::{statement_operands, terminator_operands, value_children, OperandSite, Position};
use crate::ir::{BlockId, Place, PlaceBase, Projection, Statement, Value, ValueKind};

/// The most branch facts a path keeps: enough to correlate a guarded read
/// with the branch that filled its place, while independent branches in
/// sequence multiply a block's paths only by a bounded factor.
const FACTS: usize = 4;

impl Checker<'_> {
    /// Requires every owned place a statement reads to hold its value on
    /// every path: a read of a place whose value (or part of it) moved out or
    /// was released, before anything fills it again, is a read after move. A
    /// nullable place reads its emptied state as `null`, a temporary is read
    /// by the statement that fills it, and the address of a place is not a
    /// read.
    pub(super) fn check_reads(&self, root: &OperandSite, places: &Places, facts: &[(String, bool)]) -> Result<(), Violation> {
        let data = &self.graph.blocks[root.block];
        let mut read = Vec::new();
        match root.position {
            Position::Statement(index) => match &data.statements[index].statement {
                Statement::Move { source, .. } => read.push(source.clone()),
                Statement::Borrow { .. } | Statement::MoveOut { .. } => return Ok(()),
                statement => {
                    for value in statement_operands(statement) {
                        reads(value, facts, &mut read);
                    }
                }
            },
            Position::Terminator => {
                for value in terminator_operands(&data.terminator) {
                    reads(value, facts, &mut read);
                }
            }
        }
        for place in read {
            let Some((key, _)) = self.place_key(&place) else {
                continue;
            };
            if matches!(key.root, Root::Temp(_)) || self.slots.place_type(&place).nullable {
                continue;
            }
            // Any path on which the place (or a part of it) moved, was handed
            // over or was released reads storage that no longer holds it.
            if places.whole(&key) & (MOVED | TRANSFERRED | RELEASED) != 0 {
                return Err(self.violation(Invariant::ReadAfterMove, Self::position(root)));
            }
        }
        Ok(())
    }

    /// Forgets the branch facts about every place the statement or
    /// terminator at `position` may write.
    pub(super) fn forget_written(&self, block: BlockId, position: Position, facts: &mut Vec<(String, bool)>) {
        if facts.is_empty() {
            return;
        }
        let statement = match position {
            Position::Statement(index) => Some(&self.graph.blocks[block].statements[index].statement),
            Position::Terminator => None,
        };
        for place in written(statement, &self.roots(block, position)) {
            let key = fact_key(&place);
            facts.retain(|(fact, _)| {
                !(*fact == key || fact.starts_with(&format!("{key}.")) || fact.starts_with(&format!("{key}[")) || key.starts_with(&format!("{fact}.")))
            });
        }
    }
}

/// The places a value reads, outside the operand of an address-of. A `?:`
/// or `&&`/`||` whose condition the path's branch facts decide reads only
/// the side the condition selects.
pub(super) fn reads(value: &Value, facts: &[(String, bool)], out: &mut Vec<Place>) {
    let known = |condition: &Value| {
        condition_fact(condition)
            .and_then(|(key, polarity)| facts.iter().rev().find(|(fact, _)| *fact == key).map(|(_, value)| *value == polarity))
    };
    match &value.kind {
        ValueKind::Place(place) => out.push(place.clone()),
        ValueKind::Unary { op: UnaryOp::AddressOf, operand } => {
            // The address names the place without reading it; only its
            // run-time indexes are read.
            if projected_place(operand).is_none() {
                reads(operand, facts, out);
            }
        }
        ValueKind::Member { .. } | ValueKind::Index { .. } if projected_place(value).is_some() => {
            out.extend(projected_place(value));
        }
        ValueKind::Conditional { condition, then_value, else_value } => {
            reads(condition, facts, out);
            match known(condition) {
                Some(true) => reads(then_value, facts, out),
                Some(false) => reads(else_value, facts, out),
                None => {
                    reads(then_value, facts, out);
                    reads(else_value, facts, out);
                }
            }
        }
        ValueKind::Binary { op, left, right } if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) => {
            reads(left, facts, out);
            // The right side runs when `&&`'s left is true or `||`'s is false.
            let runs = known(left).is_none_or(|value| value == (*op == BinaryOp::LogicalAnd));
            if runs {
                reads(right, facts, out);
            }
        }
        _ => {
            for child in value_children(value) {
                reads(child, facts, out);
            }
        }
    }
}

/// The boolean place a condition tests, with the value that makes the
/// condition true.
pub(super) fn condition_fact(condition: &Value) -> Option<(String, bool)> {
    match &condition.kind {
        ValueKind::Place(place) => Some((fact_key(place), true)),
        ValueKind::Unary { op: UnaryOp::Not, operand } => condition_fact(operand).map(|(key, polarity)| (key, !polarity)),
        _ => None,
    }
}

/// Records that a place holds `value` on this path, keeping the newest
/// facts only.
pub(super) fn learn(facts: &mut Vec<(String, bool)>, key: String, value: bool) {
    facts.retain(|(known, _)| *known != key);
    facts.push((key, value));
    if facts.len() > FACTS {
        facts.remove(0);
    }
}

/// The spelling of a place a branch fact names.
fn fact_key(place: &Place) -> String {
    let mut text = match &place.base {
        PlaceBase::Local(name) => format!("l:{name}"),
        PlaceBase::Param(name) => format!("p:{name}"),
        PlaceBase::Global(id) => format!("g:{}.{}", id.module, id.name),
        PlaceBase::Temp(temp) => format!("t:{temp}"),
        PlaceBase::EnvField { field, .. } => format!("e:{field}"),
        PlaceBase::DerefTemp { temp, .. } => format!("d:{temp}"),
    };
    for projection in &place.projections {
        match projection {
            Projection::Field(name) => text.push_str(&format!(".{name}")),
            Projection::Element(Some(index)) => text.push_str(&format!("[{index}]")),
            Projection::Element(None) => text.push_str("[?]"),
            Projection::ElementTemp(temp) => text.push_str(&format!("[t{temp}]")),
        }
    }
    text
}

/// Every place a statement or terminator may write: its destination, a
/// move-out's place, a fill's temporary or destination, an incremented
/// place, and any place whose address it takes.
fn written(statement: Option<&Statement>, roots: &[&Value]) -> Vec<Place> {
    fn visit(value: &Value, out: &mut Vec<Place>) {
        match &value.kind {
            ValueKind::Materialize { .. } => out.extend(projected_place(value)),
            ValueKind::Unary { op, operand }
                if matches!(
                    op,
                    UnaryOp::AddressOf | UnaryOp::PreIncrement | UnaryOp::PreDecrement | UnaryOp::PostIncrement | UnaryOp::PostDecrement
                ) =>
            {
                out.extend(projected_place(operand));
            }
            _ => {}
        }
        for child in value_children(value) {
            visit(child, out);
        }
    }
    let mut out = Vec::new();
    match statement {
        Some(Statement::Assign { target, .. } | Statement::Adopt { target, .. } | Statement::Move { target, .. }) => {
            out.push(target.clone())
        }
        Some(Statement::Call { result: Some(target), .. }) => out.push(target.clone()),
        Some(Statement::MoveOut { place }) => out.push(place.clone()),
        _ => {}
    }
    for value in roots {
        visit(value, &mut out);
    }
    out
}
