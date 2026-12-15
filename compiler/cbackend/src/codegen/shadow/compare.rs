//! The comparison of planned releases with the releases the emitter writes.
//!
//! A debug build records every release and emptying the emitter commits to
//! the output and compares that record with the manifest the front end
//! derived from its plan. The comparison is pure: it lists every body that is
//! missing, extra or out of order, and every event that is missing, extra,
//! out of order or under another conditional arm. Events run by one exit's
//! cleanup form one ordered sequence keyed by that exit, so two swapped
//! cleanup steps are reported; every other event belongs to the sequence of
//! its statement or terminator. Two events are the same when they agree on
//! everything but the operand path, which only locates the planned event in a
//! report: the emitter renders some values from copies, so it cannot always
//! name the operand it is writing. Each pair of sequences is aligned by its
//! longest common subsequence, so an omission or an addition is reported once
//! and not as a shift of every later event. Multiplicity counts: nothing is
//! sorted or reduced to a count.

use std::collections::BTreeMap;
use std::fmt;

use clc_front::backend::ir::{BodyKey, Event, EventSite, Manifest, OperandSite, Position};

/// One way the emitter's record disagrees with the plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The body the difference belongs to.
    pub body: BodyKey,
    /// The event site, or `None` when a whole body is missing, extra or out
    /// of order.
    pub site: Option<EventSite>,
    /// The planned event at this position, if any.
    pub expected: Option<Event>,
    /// The written event at this position, if any.
    pub actual: Option<Event>,
    /// Why the two disagree.
    pub reason: String,
}

impl fmt::Display for Difference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "shadow: {}", body_name(&self.body))?;
        if let Some(site) = &self.site {
            let position = match site.position {
                Position::Statement(index) => format!("statement {index}"),
                Position::Terminator => "terminator".to_owned(),
            };
            write!(formatter, " block {} {position}", site.block)?;
            if !site.path.is_empty() {
                write!(formatter, " path {:?}", site.path)?;
            }
            if !site.guard.is_empty() {
                write!(formatter, " arm {:?}", site.guard)?;
            }
            if let Some(exit) = &site.exit {
                write!(formatter, " exit {}", site_name(exit))?;
            }
        }
        write!(formatter, ": {}", self.reason)?;
        if let Some(expected) = &self.expected {
            write!(formatter, "; planned {}", event_name(expected))?;
        }
        if let Some(actual) = &self.actual {
            write!(formatter, "; written {}", event_name(actual))?;
        }
        Ok(())
    }
}

/// Every difference between the planned and the written manifest.
pub fn compare(expected: &Manifest, actual: &Manifest) -> Vec<Difference> {
    let mut differences = Vec::new();
    let planned: BTreeMap<&BodyKey, usize> =
        expected.bodies.iter().enumerate().map(|(index, entry)| (&entry.body, index)).collect();
    let written: BTreeMap<&BodyKey, usize> =
        actual.bodies.iter().enumerate().map(|(index, entry)| (&entry.body, index)).collect();
    for entry in &expected.bodies {
        if !written.contains_key(&entry.body) {
            differences.push(body_difference(&entry.body, "the body is planned but not written"));
        }
    }
    for entry in &actual.bodies {
        if !planned.contains_key(&entry.body) {
            differences.push(body_difference(&entry.body, "the body is written but not planned"));
        }
    }
    let planned_order: Vec<&BodyKey> =
        expected.bodies.iter().map(|entry| &entry.body).filter(|key| written.contains_key(key)).collect();
    let written_order: Vec<&BodyKey> =
        actual.bodies.iter().map(|entry| &entry.body).filter(|key| planned.contains_key(key)).collect();
    for (planned_key, written_key) in planned_order.iter().zip(&written_order) {
        if planned_key != written_key {
            differences.push(body_difference(planned_key, "the body is written out of emission order"));
        }
    }
    for entry in &expected.bodies {
        if let Some(index) = written.get(&entry.body) {
            compare_events(&entry.body, &entry.events, &actual.bodies[*index].events, &mut differences);
        }
    }
    differences
}

/// The sequence an event belongs to: its exit, or its site without the arm.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Sequence {
    Exit(OperandSite),
    Site(usize, Position),
}

/// The sequence key of one event.
fn sequence(event: &Event) -> Sequence {
    match &event.site.exit {
        Some(exit) => Sequence::Exit(exit.clone()),
        None => Sequence::Site(event.site.block, event.site.position),
    }
}

/// Compares one body's events, sequence by sequence, position by position.
fn compare_events(body: &BodyKey, expected: &[Event], actual: &[Event], differences: &mut Vec<Difference>) {
    let group = |events: &[Event]| {
        let mut groups: BTreeMap<Sequence, Vec<Event>> = BTreeMap::new();
        for event in events {
            groups.entry(sequence(event)).or_default().push(event.clone());
        }
        groups
    };
    let planned = group(expected);
    let written = group(actual);
    let mut keys: Vec<&Sequence> = planned.keys().chain(written.keys()).collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let planned = planned.get(key).map(Vec::as_slice).unwrap_or_default();
        let written = written.get(key).map(Vec::as_slice).unwrap_or_default();
        let (missing, extra) = unmatched(planned, written);
        let mut extra_left: Vec<&Event> = extra.clone();
        for expected in &missing {
            // The same event elsewhere in the sequence is out of order; the
            // same event under another arm moved between arms.
            let reordered = extra_left.iter().position(|actual| same(actual, expected));
            let moved = extra_left.iter().position(|actual| same_but_guard(actual, expected));
            let (reason, actual) = match (reordered, moved) {
                (Some(at), _) => ("the events are written out of order", Some(extra_left.remove(at))),
                (None, Some(at)) => ("the event is written under another conditional arm", Some(extra_left.remove(at))),
                (None, None) => ("a planned event is not written", None),
            };
            differences.push(Difference {
                body: body.clone(),
                site: Some(expected.site.clone()),
                expected: Some((*expected).clone()),
                actual: actual.cloned(),
                reason: reason.to_owned(),
            });
        }
        for actual in extra_left {
            differences.push(Difference {
                body: body.clone(),
                site: Some(actual.site.clone()),
                expected: None,
                actual: Some(actual.clone()),
                reason: "a written event is not planned".to_owned(),
            });
        }
    }
}

/// The planned events and the written events outside a longest common
/// subsequence of the two.
fn unmatched<'e>(planned: &'e [Event], written: &'e [Event]) -> (Vec<&'e Event>, Vec<&'e Event>) {
    let (n, m) = (planned.len(), written.len());
    let mut table = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i][j] = if same(&planned[i], &written[j]) {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let (mut missing, mut extra) = (Vec::new(), Vec::new());
    while i < n && j < m {
        if same(&planned[i], &written[j]) {
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            missing.push(&planned[i]);
            i += 1;
        } else {
            extra.push(&written[j]);
            j += 1;
        }
    }
    missing.extend(&planned[i..]);
    extra.extend(&written[j..]);
    (missing, extra)
}

/// True when two events agree on everything but the operand path.
fn same(left: &Event, right: &Event) -> bool {
    left.kind == right.kind
        && left.target == right.target
        && left.ty == right.ty
        && left.site.block == right.site.block
        && left.site.position == right.site.position
        && left.site.guard == right.site.guard
        && left.site.exit == right.site.exit
}

/// True when two events differ only in their conditional arm.
fn same_but_guard(left: &Event, right: &Event) -> bool {
    left.site.guard != right.site.guard
        && left.kind == right.kind
        && left.target == right.target
        && left.ty == right.ty
        && left.site.block == right.site.block
        && left.site.position == right.site.position
        && left.site.exit == right.site.exit
}

/// A difference that concerns a whole body.
fn body_difference(body: &BodyKey, reason: &str) -> Difference {
    Difference {
        body: body.clone(),
        site: None,
        expected: None,
        actual: None,
        reason: reason.to_owned(),
    }
}

/// A body's name in a report: `module::name<key>`, or the lambda site.
fn body_name(body: &BodyKey) -> String {
    let mut name = match body.lifted_site {
        Some(site) => format!("lambda {site}"),
        None => format!("{}::{}", body.module, body.name),
    };
    if let Some(key) = &body.key {
        name.push_str(&format!("<{key}>"));
    }
    name
}

/// A site's name in a report.
fn site_name(site: &OperandSite) -> String {
    let position = match site.position {
        Position::Statement(index) => format!("statement {index}"),
        Position::Terminator => "terminator".to_owned(),
    };
    format!("block {} {position}", site.block)
}

/// An event's name in a report.
fn event_name(event: &Event) -> String {
    if event.ty.is_empty() {
        format!("{:?} {:?}", event.kind, event.target)
    } else {
        format!("{:?} {:?} of {}", event.kind, event.target, event.ty)
    }
}
