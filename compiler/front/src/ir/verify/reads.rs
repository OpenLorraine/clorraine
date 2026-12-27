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
use crate::ops::{BinaryOp, UnaryOp};
use crate::ir::concrete::{statement_operands, terminator_operands, value_children, OperandSite, Position};
use crate::ir::{BlockId, Place, PlaceBase, Projection, Statement, TempId, Value, ValueKind};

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
            let states = places.whole(&key);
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
    pub(super) fn forget_written(&self, block: BlockId, position: Position, facts: &mut Vec<(String, bool)>) {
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
    }

    /// The fact a branch on `condition` records, when its place is the
    /// frame's own storage that only the body's statements write.
    pub(super) fn branch_fact(&self, condition: &Value) -> Option<(String, bool)> {
        let (key, polarity) = condition_fact(condition)?;
        (!self.escaping.contains(fact_root(&key))).then_some((key, polarity))
    }

    /// True when the body takes the address of the root of `place`, or a
    /// slice of it.
    pub(super) fn root_escapes(&self, place: &Place) -> bool {
        let root = fact_key(place);
        self.escaping.contains(fact_root(&root)) || self.sliced.contains(fact_root(&root))
    }

    /// The roots of the places that the body makes a slice of.
    pub(super) fn sliced_roots(function: &crate::ir::Function) -> std::collections::BTreeSet<String> {
        let mut roots = std::collections::BTreeSet::new();
        crate::ir::concrete::for_each_operand(function, |_, value| {
            if let ValueKind::SliceView { source, .. } = &value.kind {
                if let Some(place) = super::changes::place_of(source) {
                    roots.insert(fact_root(&fact_key(&place)).to_owned());
                }
            }
        });
        roots
    }

    /// The fact a store of a tested condition into another place records: the
    /// copy holds the same value.
    pub(super) fn copied_condition(&self, statement: &Statement, facts: &[(String, bool)]) -> Option<(String, bool)> {
        let Statement::Assign { target, value } = statement else {
            return None;
        };
        let holds = self.known_condition(value, facts)?;
        let (key, polarity) = self.branch_fact(&Value::place(target.clone()))?;
        Some((key, holds == polarity))
    }

    /// The value of `condition` on this path, when an earlier branch tested
    /// the place it reads and nothing wrote the place since.
    pub(super) fn known_condition(&self, condition: &Value, facts: &[(String, bool)]) -> Option<bool> {
        let (key, polarity) = self.branch_fact(condition)?;
        facts.iter().find(|(fact, _)| *fact == key).map(|(_, value)| *value == polarity)
    }

    /// The roots of the places whose address the body takes anywhere: a
    /// write through the address may change them at any later point. The
    /// address that a store itself writes through ends with the store.
    pub(super) fn address_taken(function: &crate::ir::Function) -> std::collections::BTreeSet<String> {
        let mut roots = std::collections::BTreeSet::new();
        crate::ir::concrete::for_each_operand(function, |site, value| {
            let statement = match site.position {
                Position::Statement(index) => function.blocks.get(site.block).and_then(|block| block.statements.get(index)),
                Position::Terminator => None,
            };
            if site.path == [0] && matches!(statement.map(|instr| &instr.statement), Some(Statement::StorePointer { .. })) {
                return;
            }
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
        ValueKind::Place(place) if matches!(place.base, PlaceBase::Local(_) | PlaceBase::Param(_) | PlaceBase::Temp(_)) => {
            Some((fact_key(place), true))
        }
        ValueKind::Temp(temp) => Some((temp_key(*temp), true)),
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

/// The spelling of a temporary a branch fact names.
fn temp_key(temp: TempId) -> String {
    format!("t:{temp}")
}

/// The spelling of a place a branch fact names.
fn fact_key(place: &Place) -> String {
    let mut text = match &place.base {
        PlaceBase::Local(name) => format!("l:{name}"),
        PlaceBase::Param(name) => format!("p:{name}"),
        PlaceBase::Global(id) => format!("g:{}.{}", id.module, id.name),
        PlaceBase::Temp(temp) => temp_key(*temp),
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
