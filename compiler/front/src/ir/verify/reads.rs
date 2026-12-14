//! Reads and branch facts: what a statement reads, and which side of a
//! `?:` or `&&`/`||` a path takes.
//!
//! A read of an owned place requires the place to hold its value on every
//! path that reaches the read. A branch on a boolean place records the
//! place's value for each successor path until the place is written, so a
//! conditional on the same place reads only the side the path selects. Only
//! the frame's own storage keeps a fact: a local, a parameter or a
//! temporary whose address the body never takes. A call that receives the
//! place as an argument may change it, so the call forgets its facts.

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
                Statement::Move { source, .. } => read.push((source.clone(), Vec::new())),
                Statement::Borrow { .. } | Statement::MoveOut { .. } => return Ok(()),
                statement => {
                    for value in statement_operands(statement) {
                        reads(value, facts, &[], &mut read);
                    }
                }
            },
            Position::Terminator => {
                for value in terminator_operands(&data.terminator) {
                    reads(value, facts, &[], &mut read);
                }
            }
        }
        for (place, guards) in read {
            let Some((key, _)) = self.place_key(&place) else {
                continue;
            };
            if matches!(key.root, Root::Temp(_)) || self.slots.place_type(&place).nullable {
                continue;
            }
            // A read a condition guards sees only the paths it runs on, where
            // a join kept the place's states on each side of that condition.
            let mut context = guards;
            context.extend(facts.iter().cloned());
            let states = places.whole(&key) & places.guarded(&key, &context);
            // Any path on which the place (or a part of it) moved, was handed
            // over or was released reads storage that no longer holds it.
            if states & (MOVED | TRANSFERRED | RELEASED) != 0 {
                return Err(self.violation(Invariant::ReadAfterMove, Self::position(root)));
            }
        }
        Ok(())
    }

    /// Forgets the branch facts about every place the statement or
    /// terminator at `position` may write.
    pub(super) fn forget_written(&self, block: BlockId, position: Position, facts: &mut Vec<(String, bool)>, places: &mut Places) {
        let statement = match position {
            Position::Statement(index) => Some(&self.graph.blocks[block].statements[index].statement),
            Position::Terminator => None,
        };
        let roots = self.roots(block, position);
        let mut stale: Vec<(String, bool)> = Vec::new();
        for place in written(statement, &roots) {
            stale.push((fact_key(&place), false));
        }
        // A callee may write any place it receives, whatever its formal's
        // mode, and a loan hands the place to whoever holds it.
        for place in passed(statement, &roots) {
            stale.push((fact_root(&fact_key(&place)).to_owned(), true));
        }
        if stale.is_empty() {
            return;
        }
        let forgotten = |fact: &str| {
            stale.iter().any(|(key, whole_root)| {
                if *whole_root {
                    fact_root(fact) == key
                } else {
                    fact == key
                        || fact.starts_with(&format!("{key}."))
                        || fact.starts_with(&format!("{key}["))
                        || key.starts_with(&format!("{fact}."))
                }
            })
        };
        facts.retain(|(fact, _)| !forgotten(fact));
        places.forget_guards(forgotten);
    }

    /// The fact a branch on `condition` records, when its place is the
    /// frame's own storage that only the body's statements write.
    pub(super) fn branch_fact(&self, condition: &Value) -> Option<(String, bool)> {
        let (key, polarity) = condition_fact(condition)?;
        (!self.escaping.contains(fact_root(&key))).then_some((key, polarity))
    }

    /// The roots of the places whose address the body takes anywhere: a
    /// write through the address may change them at any later point.
    pub(super) fn address_taken(function: &crate::ir::Function) -> std::collections::BTreeSet<String> {
        let mut roots = std::collections::BTreeSet::new();
        crate::ir::concrete::for_each_operand(function, |_, value| {
            if let ValueKind::Unary { op: UnaryOp::AddressOf, operand } = &value.kind {
                if let Some(place) = projected_place(operand) {
                    roots.insert(fact_root(&fact_key(&place)).to_owned());
                }
            }
        });
        roots
    }
}

/// The root part of a fact's place spelling.
fn fact_root(key: &str) -> &str {
    key.split(['.', '[']).next().unwrap_or(key)
}

/// Every place a statement or terminator passes to a call as an argument,
/// at any depth, and the place a loan statement lends.
fn passed(statement: Option<&Statement>, roots: &[&Value]) -> Vec<Place> {
    fn visit(value: &Value, out: &mut Vec<Place>) {
        let args = match &value.kind {
            ValueKind::Call { args, receiver, .. } => {
                out.extend(receiver.as_deref().and_then(projected_place));
                args.as_slice()
            }
            ValueKind::ClosureCall { callable, args } => {
                out.extend(projected_place(callable));
                args.as_slice()
            }
            _ => &[],
        };
        out.extend(args.iter().filter_map(projected_place));
        for child in value_children(value) {
            visit(child, out);
        }
    }
    let mut out = Vec::new();
    match statement {
        Some(Statement::Call { args, .. }) => out.extend(args.iter().filter_map(projected_place)),
        Some(Statement::Borrow { place, .. }) => out.push(place.clone()),
        _ => {}
    }
    for value in roots {
        visit(value, &mut out);
    }
    out
}

/// The places a value reads, outside the operand of an address-of. A `?:`
/// or `&&`/`||` whose condition the path's branch facts decide reads only
/// the side the condition selects.
pub(super) fn reads(value: &Value, facts: &[(String, bool)], under: &[(String, bool)], out: &mut Vec<(Place, Vec<(String, bool)>)>) {
    let known = |condition: &Value| {
        condition_fact(condition)
            .and_then(|(key, polarity)| facts.iter().rev().find(|(fact, _)| *fact == key).map(|(_, value)| *value == polarity))
    };
    // The guards of a side that runs when `condition` is `holds`.
    let guarded = |condition: &Value, holds: bool| {
        let mut guards = under.to_vec();
        if let Some((key, polarity)) = condition_fact(condition) {
            guards.push((key, polarity == holds));
        }
        guards
    };
    match &value.kind {
        ValueKind::Place(place) => out.push((place.clone(), under.to_vec())),
        ValueKind::Unary { op: UnaryOp::AddressOf, operand } => {
            // The address names the place without reading it; only its
            // run-time indexes are read.
            if projected_place(operand).is_none() {
                reads(operand, facts, under, out);
            }
        }
        ValueKind::Member { .. } | ValueKind::Index { .. } if projected_place(value).is_some() => {
            out.extend(projected_place(value).map(|place| (place, under.to_vec())));
        }
        ValueKind::Conditional { condition, then_value, else_value } => {
            reads(condition, facts, under, out);
            match known(condition) {
                Some(true) => reads(then_value, facts, under, out),
                Some(false) => reads(else_value, facts, under, out),
                None => {
                    reads(then_value, facts, &guarded(condition, true), out);
                    reads(else_value, facts, &guarded(condition, false), out);
                }
            }
        }
        ValueKind::Binary { op, left, right } if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) => {
            reads(left, facts, under, out);
            // The right side runs when `&&`'s left is true or `||`'s is false.
            let runs_when = *op == BinaryOp::LogicalAnd;
            match known(left) {
                Some(value) if value != runs_when => {}
                Some(_) => reads(right, facts, under, out),
                None => reads(right, facts, &guarded(left, runs_when), out),
            }
        }
        _ => {
            for child in value_children(value) {
                reads(child, facts, under, out);
            }
        }
    }
}

/// The boolean place a condition tests, with the value that makes the
/// condition true.
pub(super) fn condition_fact(condition: &Value) -> Option<(String, bool)> {
    match &condition.kind {
        ValueKind::Place(place) if matches!(place.base, PlaceBase::Local(_) | PlaceBase::Param(_) | PlaceBase::Temp(_)) => {
            Some((fact_key(place), true))
        }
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
