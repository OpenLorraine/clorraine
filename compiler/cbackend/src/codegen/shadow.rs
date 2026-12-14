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

/// The releases and emptyings the emitter commits, recorded as it writes
/// them.
///
/// Only the writing pass records: a suppressed planning walk writes nothing
/// and records nothing. A ladder rung's cleanup is written once but runs for
/// every early exit that enters the ladder, so its events are kept per rung
/// and expanded per incoming exit when the body ends.
#[derive(Debug, Default)]
pub(crate) struct Recorder {
    /// The finished bodies, in emission order.
    bodies: Vec<clc_front::backend::ir::BodyEvents>,
    /// The body being written and its events.
    current: Option<(BodyKey, Vec<Event>)>,
    /// The operand sites of the body's graph.
    pub(super) index: clc_front::backend::ir::SiteIndex,
    /// The statement or terminator being written.
    pub(super) site: Option<(usize, Position)>,
    /// The operand path being written below that site.
    pub(super) path: Vec<u32>,
    /// The conditional arm being written.
    pub(super) guard: Vec<u32>,
    /// The exit whose cleanup is being written.
    pub(super) exit: Option<OperandSite>,
    /// How deep the current release recursion is; only the outermost records.
    pub(super) depth: usize,
    /// The ladder rung being written, whose events are kept per rung.
    pub(super) rung: Option<usize>,
    /// Each rung's events, each with whether it keeps its own exit when the
    /// rung is expanded per incoming exit.
    rung_events: BTreeMap<usize, Vec<(Event, bool)>>,
    /// How many deferred bodies are being written; their statements and
    /// exits belong to no exit of the ladder that runs them.
    pub(super) deferred_bodies: usize,
    /// Each exit that enters the ladder: the scopes it leaves through the
    /// ladder, with the marker of each (none for a scope a drop statement
    /// leaves).
    edges: Vec<Vec<(usize, Option<OperandSite>)>>,
    /// The zero-based index of the one event to drop, to prove the
    /// comparison is live.
    omit: Option<usize>,
    /// How many events have been recorded.
    seen: usize,
    /// The registration site of each scope drop, by scope and order.
    pub(super) drop_sites: BTreeMap<(usize, u32), (usize, usize)>,
    /// The scopes a statement's exit leaves through the ladder, with the
    /// marker of each, until its `return` jumps there.
    pub(super) pending_edge: Vec<(usize, Option<OperandSite>)>,
    /// The early exits recorded while a ladder rung was written, by rung: a
    /// rung runs once per exit that enters it, so they are expanded with it.
    rung_edges: BTreeMap<usize, Vec<Vec<(usize, Option<OperandSite>)>>>,
    /// Exits whose cleanup an ordinary jump leaves to the target's scope end:
    /// `(the exit's marker, the scope end's marker)`. The scope end's events
    /// are that exit's cleanup as well.
    shared_exits: Vec<(OperandSite, OperandSite)>,
    /// The marker of each scope whose inline cleanup a value return runs
    /// after storing its value.
    pub(super) deferred_markers: BTreeMap<usize, OperandSite>,
    /// The position of each owner a module initializer registers, by its C
    /// local, in registration order across the module.
    init_owners: BTreeMap<String, usize>,
    /// The local and the IR spelling of the read position each initializer
    /// move-out statement empties, by the statement's text.
    init_move_outs: BTreeMap<String, (String, String)>,
}

impl Recorder {
    /// A recorder that drops the `omit`-th event when one is given.
    pub(super) fn new(omit: Option<usize>) -> Self {
        Self {
            omit,
            ..Self::default()
        }
    }

    /// Starts a body.
    pub(super) fn begin(&mut self, body: BodyKey, function: &clc_front::backend::ir::Function) {
        self.current = Some((body, Vec::new()));
        self.index = clc_front::backend::ir::SiteIndex::of(function);
        self.site = None;
        self.path.clear();
        self.guard.clear();
        self.exit = None;
        self.depth = 0;
        self.rung = None;
        self.rung_events.clear();
        self.rung_edges.clear();
        self.shared_exits.clear();
        self.deferred_bodies = 0;
        self.edges.clear();
        self.pending_edge.clear();
        self.deferred_markers.clear();
    }

    /// Starts a module's initializer, which has no lowered graph: its events
    /// are keyed by the binding they belong to, not by operand sites.
    pub(super) fn begin_init(&mut self, module: &str) {
        self.current = Some((BodyKey::initializer(module), Vec::new()));
        self.index = clc_front::backend::ir::SiteIndex::default();
        self.site = None;
        self.path.clear();
        self.guard.clear();
        self.exit = None;
        self.depth = 0;
        self.rung = None;
        self.rung_events.clear();
        self.rung_edges.clear();
        self.shared_exits.clear();
        self.deferred_bodies = 0;
        self.edges.clear();
        self.pending_edge.clear();
        self.deferred_markers.clear();
        self.init_owners.clear();
        self.init_move_outs.clear();
    }

    /// Ends the body, expanding each ladder rung once per exit that enters it.
    pub(super) fn end(&mut self) {
        let Some((body, mut events)) = self.current.take() else {
            return;
        };
        for (marker, scope_end) in std::mem::take(&mut self.shared_exits) {
            let shared: Vec<Event> = events
                .iter()
                .filter(|event| event.site.exit.as_ref() == Some(&scope_end))
                .cloned()
                .map(|mut event| {
                    event.site.exit = Some(marker.clone());
                    event
                })
                .collect();
            events.extend(shared);
        }
        // Each edge expands the rungs it enters, and every edge taken inside
        // one of those rungs once more per entry. The work is bounded: an edge
        // only enters rungs of enclosing scopes.
        let mut work: Vec<Vec<(usize, Option<OperandSite>)>> = std::mem::take(&mut self.edges);
        work.reverse();
        let mut budget = 1_000_000usize;
        while let Some(edge) = work.pop() {
            budget = budget.saturating_sub(1);
            if budget == 0 {
                break;
            }
            for (scope, marker) in edge {
                for (event, own) in self.rung_events.get(&scope).map(Vec::as_slice).unwrap_or_default() {
                    let mut event = event.clone();
                    // A deferred body the rung runs keeps its own sites and
                    // exits.
                    if !own {
                        event.site.exit = marker.clone();
                    }
                    events.push(event);
                }
                for nested in self.rung_edges.get(&scope).map(Vec::as_slice).unwrap_or_default().iter().rev() {
                    work.push(nested.clone());
                }
            }
        }
        self.bodies.push(clc_front::backend::ir::BodyEvents { body, events });
        // The next body's cleanup is collected before it starts.
        self.drop_sites.clear();
    }

    /// Records an early exit that enters the ladder.
    pub(super) fn edge(&mut self, scopes: Vec<(usize, Option<OperandSite>)>) {
        if self.current.is_some() && !scopes.is_empty() {
            match self.rung {
                Some(rung) => self.rung_edges.entry(rung).or_default().push(scopes),
                None => self.edges.push(scopes),
            }
        }
    }

    /// Records one committed event at the current position.
    pub(super) fn record(
        &mut self,
        kind: clc_front::backend::ir::EventKind,
        target: clc_front::backend::ir::EventTarget,
        ty: String,
    ) {
        if self.current.is_none() {
            return;
        }
        // Storage of a module initializer that nothing releases needs no
        // emptying: neither its release nor its emptying is an event.
        if matches!(&target, clc_front::backend::ir::EventTarget::Place(place) if place.starts_with("init:?")) {
            return;
        }
        let index = self.seen;
        self.seen += 1;
        if self.omit == Some(index) {
            return;
        }
        let (block, position) = self.site.unwrap_or((0, Position::Terminator));
        let event = Event {
            site: EventSite {
                block,
                position,
                path: self.path.clone(),
                guard: self.guard.clone(),
                exit: self.exit.clone(),
            },
            kind,
            target,
            ty,
        };
        let own = event.site.exit.is_some() || self.deferred_bodies > 0;
        match self.rung {
            Some(scope) => self.rung_events.entry(scope).or_default().push((event, own)),
            None => {
                if let Some((_, events)) = self.current.as_mut() {
                    events.push(event);
                }
            }
        }
    }

    /// The recorded manifest.
    pub(super) fn finish(self) -> Manifest {
        Manifest { bodies: self.bodies }
    }
}

impl super::Emitter<'_> {
    /// True while a recorder is attached and the emitter is writing output.
    pub(super) fn shadow_live(&self) -> bool {
        self.shadow.is_some() && !self.suppress_output
    }

    /// Records a release of `c_name`, whose type is `ty`, at the outermost
    /// release only.
    pub(super) fn shadow_release(&mut self, c_name: &str, ty: &clc_front::backend::types::Ty) {
        if !self.shadow_live() {
            return;
        }
        let target = self.shadow_target(c_name);
        let kind = if target == clc_front::backend::ir::EventTarget::Saved {
            clc_front::backend::ir::EventKind::ReleaseSave
        } else {
            clc_front::backend::ir::EventKind::Release
        };
        let ty = clc_front::backend::types::type_key(&self.substitute(ty));
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.record(kind, target, ty);
        }
    }

    /// Records the emptying of `c_name`.
    pub(super) fn shadow_clear(&mut self, c_name: &str) {
        if !self.shadow_live() {
            return;
        }
        // A fixed-array call's hidden destination is the emitter's own
        // staging slot; emptying it after the copy moves nothing the plan
        // owns.
        if is_call_scratch(c_name) {
            return;
        }
        let target = self.shadow_target(c_name);
        let kind = if target == clc_front::backend::ir::EventTarget::Saved {
            clc_front::backend::ir::EventKind::ClearSave
        } else {
            clc_front::backend::ir::EventKind::Clear
        };
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.record(kind, target, String::new());
        }
    }

    /// The event spelling of a C lvalue the emitter releases or empties.
    ///
    /// A compiler temporary, a save or staging local, a dereference and a
    /// named binding with its field and element suffixes each map back to the
    /// IR spelling the plan uses.
    pub(super) fn shadow_target(&self, c_name: &str) -> clc_front::backend::ir::EventTarget {
        use clc_front::backend::ir::EventTarget;
        let mut text = c_name.trim();
        while text.starts_with('(') && text.ends_with(')') && balanced(&text[1..text.len() - 1]) {
            text = text[1..text.len() - 1].trim();
        }
        // The function's result variable holds a pending owned result.
        if self.result_var.as_deref() == Some(text) {
            return EventTarget::Place("result".to_owned());
        }
        // A struct-literal return builds its fields in the result variable
        // or in a fresh return local, and a fixed-array return builds a
        // literal element's fields in that element: the storage of the
        // literal itself.
        if self
            .result_var
            .as_deref()
            .is_some_and(|result| text.strip_prefix(result).is_some_and(|rest| rest.starts_with(['.', '['])))
        {
            return EventTarget::Pointee;
        }
        // A writable lend passed by address is spelled `(*name)`, and an
        // element of a slice `(base).ptr[i]`; both name the IR place.
        let unwrapped = self.shadow_unwrap(text);
        let text = unwrapped.as_deref().unwrap_or(text);
        // A projection through a binding of raw pointer type (`p->xs`) is the
        // IR place `p.xs`, rooted at the pointer binding.
        if let Some((root, rest)) = text.split_once("->") {
            if let Some(place) = self.shadow_raw_projection(root.trim(), rest) {
                return EventTarget::Place(place);
            }
        }
        if text.starts_with('*') || text.contains("->") || text.contains("(*") {
            return EventTarget::Pointee;
        }
        let root_end = text.find(['.', '[']).unwrap_or(text.len());
        let (root, suffix) = text.split_at(root_end);
        // An element selected by a source variable has no place spelling in
        // the plan (only literal and temporary indexes do); it is the storage
        // the operand addresses.
        if indexes_by_variable(suffix) {
            return EventTarget::Pointee;
        }
        // A module initializer's local is named by the position of the owner
        // it holds among the module's registered owners.
        if root.starts_with("__cl_itmp") {
            let owner = self.shadow.as_ref().and_then(|recorder| recorder.init_owners.get(root).copied());
            return EventTarget::Place(match owner {
                Some(position) => format!("init:{position}{}", init_suffix(suffix)),
                None => "init:?".to_owned(),
            });
        }
        for prefix in ["__cl_save", "__cl_lit", "__cl_store", "__cl_rhs"] {
            if root.starts_with(prefix) {
                return EventTarget::Saved;
            }
        }
        if let Some(field) = root.strip_prefix("__cl_env ") {
            return EventTarget::Place(format!("env:{field}{}", spell_suffix(suffix)));
        }
        if let Some(number) = root.strip_prefix("__cl_deref") {
            return EventTarget::Place(format!("deref:{number}{}", spell_suffix(suffix)));
        }
        if let Some(number) = root.strip_prefix("__cl_tmp") {
            if let Ok(temp) = number.parse::<u32>() {
                if suffix.is_empty() {
                    return EventTarget::Temp(temp);
                }
                return EventTarget::Place(format!("temp:{temp}{}", spell_suffix(suffix)));
            }
        }
        if root.starts_with("__cl_discard")
            || root.starts_with("__cl_call")
            || root.starts_with("__cl_arm")
            || root.starts_with("__cl_return")
        {
            return EventTarget::Pointee;
        }
        let binding = self
            .local_names
            .iter()
            .find(|(_, c)| c.as_str() == root)
            .map(|(name, _)| name.clone());
        match binding {
            Some(name) => {
                let is_param = self
                    .function
                    .is_some_and(|function| function.params.iter().any(|param| param.name == name));
                let base = if is_param { format!("param:{name}") } else { format!("local:{name}") };
                EventTarget::Place(format!("{base}{}", spell_suffix(suffix)))
            }
            None => EventTarget::Place(text.to_owned()),
        }
    }
}

impl super::Emitter<'_> {
    /// The plain spelling of a C lvalue that starts with a parenthesized
    /// base: a parameter passed by address `(*name)` becomes `name`, and a
    /// slice element `(base).ptr[i]` becomes `base[i]`. `None` when the base
    /// is neither.
    fn shadow_unwrap(&self, text: &str) -> Option<String> {
        if let Some(name) = text.strip_prefix('*') {
            let name = name.trim();
            if let Some(temp) = alias_temp(name) {
                return Some(format!("__cl_deref{temp}"));
            }
            return self.lent_param(name).then(|| name.to_owned());
        }
        if !text.starts_with('(') {
            return None;
        }
        let mut depth = 0usize;
        let close = text.char_indices().find_map(|(at, ch)| {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at);
                    }
                }
                _ => {}
            }
            None
        })?;
        let inner = text[1..close].trim();
        let rest = &text[close + 1..];
        // A capture is a field of the lifted function's environment, by value
        // or through a pointer.
        let capture = inner.strip_prefix('*').unwrap_or(inner).trim().strip_prefix("__env->");
        if let Some(member) = capture.filter(|member| member.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')) {
            return Some(format!("__cl_env {member}{rest}"));
        }
        let base = match inner.strip_prefix('*') {
            // The element alias of a loop or a run-time index is the pointee
            // of its temporary.
            Some(name) if alias_temp(name).is_some() => format!("__cl_deref{}", alias_temp(name).unwrap_or_default()),
            Some(name) => {
                let name = name.trim();
                if !self.lent_param(name) {
                    return None;
                }
                name.to_owned()
            }
            None if rest.starts_with(".ptr[") => self.shadow_unwrap(inner).unwrap_or_else(|| inner.to_owned()),
            None => return None,
        };
        Some(match rest.strip_prefix(".ptr[") {
            Some(after) => format!("{base}[{after}"),
            None => format!("{base}{rest}"),
        })
    }

    /// True when `name` is the C name of a parameter passed by address.
    fn lent_param(&self, name: &str) -> bool {
        self.pointer_params
            .iter()
            .any(|param| self.local_names.get(param).map_or(param.as_str(), String::as_str) == name)
    }
}

/// The number of a compiler temporary named exactly `__cl_tmpN`.
fn alias_temp(name: &str) -> Option<&str> {
    name.strip_prefix("__cl_tmp").filter(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
}

/// True when `c_name` is a fixed-array call's hidden destination, a staging
/// slot the emitter zeroes after copying it out.
fn is_call_scratch(c_name: &str) -> bool {
    let root = c_name.trim_start_matches(['(', '&']);
    root.starts_with("__cl_call") || root.starts_with("__cl_arm")
}

impl super::Emitter<'_> {
    /// The IR spelling of `root->rest` when `root` is a local or parameter of
    /// raw pointer type and `rest` is a plain field and element suffix.
    fn shadow_raw_projection(&self, root: &str, rest: &str) -> Option<String> {
        use clc_front::backend::ir::PlaceBase;
        if rest.contains("->") || rest.contains('(') || rest.contains('*') {
            return None;
        }
        let name = self.local_names.iter().find(|(_, c)| c.as_str() == root).map(|(name, _)| name.clone())?;
        let is_param = self.function.is_some_and(|function| function.params.iter().any(|param| param.name == name));
        let base = if is_param { PlaceBase::Param(name.clone()) } else { PlaceBase::Local(name.clone()) };
        if !matches!(self.substitute(&self.place_base_type(&base)).kind, clc_front::backend::types::TyKind::Raw(_)) {
            return None;
        }
        let prefix = if is_param { "param" } else { "local" };
        Some(format!("{prefix}:{name}{}", spell_suffix(&format!(".{rest}"))))
    }
}

/// True when every parenthesis in `text` is matched.
fn balanced(text: &str) -> bool {
    let mut depth = 0i32;
    for byte in text.bytes() {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// A C field and element suffix in the IR spelling: `.f[0][__cl_tmp3]`
/// becomes `.f[0][temp:3]`.
fn spell_suffix(suffix: &str) -> String {
    let mut out = String::new();
    let mut rest = suffix;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(['.', '[']).unwrap_or(after.len());
            out.push('.');
            out.push_str(&after[..end]);
            rest = &after[end..];
        } else if let Some(after) = rest.strip_prefix('[') {
            let end = after.find(']').unwrap_or(after.len());
            let index = after[..end].trim();
            match index.strip_prefix("__cl_tmp") {
                Some(temp) => out.push_str(&format!("[temp:{temp}]")),
                None => out.push_str(&format!("[{index}]")),
            }
            rest = after.get(end + 1..).unwrap_or("");
        } else {
            out.push_str(rest);
            break;
        }
    }
    out
}

/// True when a C field and element suffix indexes by anything other than a
/// literal or a compiler temporary.
fn indexes_by_variable(suffix: &str) -> bool {
    let mut rest = suffix;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let end = after.find(']').unwrap_or(after.len());
        let index = after[..end].trim();
        if !(index.chars().all(|c| c.is_ascii_digit()) || index.starts_with("__cl_tmp")) {
            return true;
        }
        rest = after.get(end + 1..).unwrap_or("");
    }
    false
}

/// A module initializer local's C suffix in the IR spelling: a run-time
/// index, whatever local or binding holds it, is `[?]`.
fn init_suffix(suffix: &str) -> String {
    let mut out = String::new();
    let mut rest = suffix;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('[') {
            let end = after.find(']').unwrap_or(after.len());
            let index = after[..end].trim().trim_end_matches('u');
            if !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()) {
                out.push_str(&format!("[{index}]"));
            } else {
                out.push_str("[?]");
            }
            rest = after.get(end + 1..).unwrap_or("");
        } else if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(['.', '[']).unwrap_or(after.len());
            out.push('.');
            out.push_str(&after[..end]);
            rest = &after[end..];
        } else {
            out.push_str(rest);
            break;
        }
    }
    out
}

/// The recorder position saved around a nested write.
pub(super) type SavedPosition = Option<(Option<(usize, Position)>, Vec<u32>, Vec<u32>)>;

impl super::Emitter<'_> {
    /// Notes an owner a module initializer registers for release, numbered
    /// in registration order across the module.
    pub(super) fn shadow_init_owner(&mut self, c_name: &str) {
        if let Some(recorder) = self.shadow.as_mut() {
            let next = recorder.init_owners.len();
            recorder.init_owners.entry(c_name.to_owned()).or_insert(next);
        }
    }

    /// Notes the local and the read position a module initializer's
    /// move-out statement empties, spelled `.field` and `[index]` (`[?]` for
    /// a run-time index).
    pub(super) fn shadow_note_init_move_out(&mut self, statement: &str, local: &str, path: String) {
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.init_move_outs.insert(statement.to_owned(), (local.to_owned(), path));
        }
    }

    /// Records the emptying a module initializer's move-out statement writes.
    pub(super) fn shadow_init_move_out(&mut self, statement: &str) {
        if !self.shadow_live() {
            return;
        }
        let Some(recorder) = self.shadow.as_mut() else {
            return;
        };
        let Some((local, path)) = recorder.init_move_outs.get(statement).cloned() else {
            return;
        };
        let target = match recorder.init_owners.get(&local) {
            Some(position) => format!("init:{position}{path}"),
            None => "init:?".to_owned(),
        };
        recorder.record(clc_front::backend::ir::EventKind::Clear, clc_front::backend::ir::EventTarget::Place(target), String::new());
    }

    /// Sets the statement or terminator being written.
    pub(super) fn shadow_at(&mut self, block: usize, position: Position) {
        // Rendered text that no line wrote belongs to a probe, not an event.
        self.shadow_pending.borrow_mut().clear();
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.site = Some((block, position));
            recorder.path.clear();
            recorder.guard.clear();
        }
    }

    /// Sets the exit whose cleanup is being written, by its marker statement.
    pub(super) fn shadow_exit(&mut self, marker: Option<(usize, usize)>) {
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.exit = marker.map(|(block, index)| OperandSite {
                block,
                position: Position::Statement(index),
                path: Vec::new(),
            });
        }
    }

    /// Remembers the marker of a scope whose cleanup a value return runs
    /// after its store.
    pub(super) fn shadow_defer_marker(&mut self, scope: usize, deferred: bool, marker: (usize, usize)) {
        if !deferred {
            return;
        }
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.deferred_markers.insert(
                scope,
                OperandSite {
                    block: marker.0,
                    position: Position::Statement(marker.1),
                    path: Vec::new(),
                },
            );
        }
    }

    /// Records the run of the deferred body rooted at `root`.
    pub(super) fn shadow_defer_run(&mut self, root: usize) {
        if !self.shadow_live() {
            return;
        }
        if let Some(recorder) = self.shadow.as_mut() {
            let saved = (recorder.site, std::mem::take(&mut recorder.path), std::mem::take(&mut recorder.guard));
            recorder.site = Some((root, Position::Statement(0)));
            recorder.record(clc_front::backend::ir::EventKind::DeferRun, clc_front::backend::ir::EventTarget::Pointee, String::new());
            recorder.site = saved.0;
            recorder.path = saved.1;
            recorder.guard = saved.2;
        }
    }

    /// Moves the recorder to a scope drop's registration site, returning the
    /// position to restore.
    pub(super) fn shadow_drop_site(&mut self, scope: usize, order: u32) -> SavedPosition {
        let recorder = self.shadow.as_mut()?;
        let saved = (recorder.site, std::mem::take(&mut recorder.path), std::mem::take(&mut recorder.guard));
        if let Some((block, index)) = recorder.drop_sites.get(&(scope, order)).copied() {
            recorder.site = Some((block, Position::Statement(index)));
        }
        Some(saved)
    }

    /// Restores a position saved by [`Self::shadow_drop_site`].
    pub(super) fn shadow_restore(&mut self, saved: SavedPosition) {
        if let (Some(recorder), Some((site, path, guard))) = (self.shadow.as_mut(), saved) {
            recorder.site = site;
            recorder.path = path;
            recorder.guard = guard;
        }
    }
}

impl super::Emitter<'_> {
    /// Moves the recorder to the operand site of `value` within the current
    /// statement, returning the path to restore.
    pub(super) fn shadow_enter(&mut self, value: &clc_front::backend::ir::Value) -> Option<Vec<u32>> {
        let recorder = self.shadow.as_mut()?;
        let site = recorder.index.site(value)?.clone();
        if recorder.site != Some((site.block, site.position)) {
            return None;
        }
        Some(std::mem::replace(&mut recorder.path, site.path))
    }

    /// Moves the recorder to the operand site of the conditional whose first
    /// arm is `then_value`, returning the position to restore.
    pub(super) fn shadow_enter_arms(&mut self, then_value: &clc_front::backend::ir::Value) -> SavedPosition {
        let recorder = self.shadow.as_mut()?;
        // A conditional nested in another's arm keeps that arm as the prefix
        // of its own arm paths.
        let saved = (recorder.site, recorder.path.clone(), recorder.guard.clone());
        if let Some(site) = recorder.index.site(then_value).cloned() {
            if recorder.site == Some((site.block, site.position)) && !site.path.is_empty() {
                recorder.path = site.path[..site.path.len() - 1].to_vec();
            }
        }
        Some(saved)
    }

    /// Restores a path saved by [`Self::shadow_enter`] or a position saved by
    /// [`Self::shadow_enter_arms`].
    pub(super) fn shadow_leave<T: IntoShadowSaved>(&mut self, saved: T) {
        if let Some(recorder) = self.shadow.as_mut() {
            saved.restore(recorder);
        }
    }

    /// Enters arm `step` of the conditional being written.
    pub(super) fn shadow_push_arm(&mut self, step: u32) {
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.guard.push(step);
        }
    }

    /// Leaves the arm entered last.
    pub(super) fn shadow_pop_arm(&mut self) {
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.guard.pop();
        }
    }
}

/// A recorder position saved around a nested write.
pub(super) trait IntoShadowSaved {
    /// Puts the saved position back.
    fn restore(self, recorder: &mut Recorder);
}

impl IntoShadowSaved for Option<Vec<u32>> {
    fn restore(self, recorder: &mut Recorder) {
        if let Some(path) = self {
            recorder.path = path;
        }
    }
}

impl IntoShadowSaved for SavedPosition {
    fn restore(self, recorder: &mut Recorder) {
        if let Some((site, path, guard)) = self {
            recorder.site = site;
            recorder.path = path;
            recorder.guard = guard;
        }
    }
}

/// A release or emptying rendered as expression text, counted only once a
/// written line contains the text.
#[derive(Clone, Debug)]
pub(crate) struct Pending {
    fragment: String,
    kind: clc_front::backend::ir::EventKind,
    target: clc_front::backend::ir::EventTarget,
    ty: String,
    path: Option<Vec<u32>>,
    /// The expression-form arm path below the recorder's arm.
    guard: Vec<u32>,
}

impl super::Emitter<'_> {
    /// Queues an expression-form release of `c_name`, whose text is
    /// `fragment`.
    pub(super) fn shadow_pend_release(&self, fragment: &str, c_name: &str, ty: &clc_front::backend::types::Ty) {
        if !self.shadow_live() {
            return;
        }
        let target = self.shadow_target(c_name);
        let kind = if target == clc_front::backend::ir::EventTarget::Saved {
            clc_front::backend::ir::EventKind::ReleaseSave
        } else {
            clc_front::backend::ir::EventKind::Release
        };
        let ty = clc_front::backend::types::type_key(&self.substitute(ty));
        self.shadow_pend(fragment, kind, target, ty);
    }

    /// Queues an expression-form emptying of `c_name`, whose text is
    /// `fragment`.
    pub(super) fn shadow_pend_clear(&self, fragment: &str, c_name: &str) {
        if !self.shadow_live() || is_call_scratch(c_name) {
            return;
        }
        let target = self.shadow_target(c_name);
        let kind = if target == clc_front::backend::ir::EventTarget::Saved {
            clc_front::backend::ir::EventKind::ClearSave
        } else {
            clc_front::backend::ir::EventKind::Clear
        };
        self.shadow_pend(fragment, kind, target, String::new());
    }

    /// Queues one rendered event at the current expression path.
    fn shadow_pend(
        &self,
        fragment: &str,
        kind: clc_front::backend::ir::EventKind,
        target: clc_front::backend::ir::EventTarget,
        ty: String,
    ) {
        let path = self.shadow_expr_path.borrow().last().cloned();
        let guard = self.shadow_expr_guard.borrow().clone();
        self.shadow_pending.borrow_mut().push(Pending {
            fragment: fragment.to_owned(),
            kind,
            target,
            ty,
            path,
            guard,
        });
    }

    /// Queues the emptying `text` of `c_name` and returns the text.
    pub(super) fn shadow_moved_text(&self, text: String, c_name: &str) -> String {
        self.shadow_pend_clear(&text, c_name);
        text
    }

    /// Renders `render` as arm `step` of an expression-form owned
    /// conditional.
    pub(super) fn shadow_expr_arm<T>(&self, step: u32, render: impl FnOnce() -> T) -> T {
        self.shadow_expr_guard.borrow_mut().push(step);
        let text = render();
        self.shadow_expr_guard.borrow_mut().pop();
        text
    }

    /// Enters the operand path of a guarded materialization being rendered;
    /// true when the caller must leave it.
    pub(super) fn shadow_enter_expr(&self, value: &clc_front::backend::ir::Value) -> bool {
        let Some(recorder) = self.shadow.as_ref() else {
            return false;
        };
        let Some(site) = recorder.index.site(value) else {
            return false;
        };
        if recorder.site != Some((site.block, site.position)) {
            return false;
        }
        self.shadow_expr_path.borrow_mut().push(site.path.clone());
        true
    }

    /// Records the queued events whose text `line` contains, each once; the
    /// rest stay queued until their statement ends.
    pub(super) fn shadow_commit(&mut self, line: &str) {
        if self.shadow.is_none() {
            return;
        }
        let pending = std::mem::take(&mut *self.shadow_pending.borrow_mut());
        let mut kept = Vec::new();
        let mut used: Vec<(usize, usize)> = Vec::new();
        // A probe may render the same text before the render that is written,
        // so the latest rendering of a text claims its last unclaimed
        // occurrence; the claimed events are recorded in line order.
        let mut found_items = Vec::new();
        for item in pending.into_iter().rev() {
            let found = line.rmatch_indices(item.fragment.as_str()).map(|(at, _)| at).find(|at| {
                !used.iter().any(|(start, end)| *at < *end && *at + item.fragment.len() > *start)
            });
            match found {
                Some(at) => {
                    used.push((at, at + item.fragment.len()));
                    found_items.push((at, item));
                }
                None => kept.push(item),
            }
        }
        kept.reverse();
        // An earlier rendering of a claimed text was a probe; it must not
        // claim the same text on a later line.
        kept.retain(|item| {
            !found_items.iter().any(|(_, claimed)| {
                claimed.fragment == item.fragment && claimed.kind == item.kind && claimed.target == item.target
            })
        });
        found_items.sort_by_key(|(at, _)| *at);
        for (_, item) in found_items {
            if let Some(recorder) = self.shadow.as_mut() {
                let saved = item.path.as_ref().map(|path| std::mem::replace(&mut recorder.path, path.clone()));
                let outer = recorder.guard.len();
                recorder.guard.extend(item.guard);
                recorder.record(item.kind, item.target, item.ty);
                recorder.guard.truncate(outer);
                if let Some(path) = saved {
                    recorder.path = path;
                }
            }
        }
        *self.shadow_pending.borrow_mut() = kept;
    }
}

impl super::Emitter<'_> {
    /// Records that an ordinary jump to `target` leaves the cleanup of the
    /// scopes its pending edge exits to the scope ends in `target`, so those
    /// scope ends' events count for this exit as well.
    pub(super) fn shadow_share_scope_end(&mut self, function: &clc_front::backend::ir::Function, target: usize) {
        if !self.shadow_live() {
            return;
        }
        let Some(recorder) = self.shadow.as_mut() else {
            return;
        };
        let pending = std::mem::take(&mut recorder.pending_edge);
        let Some(block) = function.blocks.get(target) else {
            return;
        };
        for (scope, marker) in pending {
            let Some(marker) = marker else {
                continue;
            };
            let end = block.statements.iter().position(|instr| {
                matches!(&instr.statement, clc_front::backend::ir::Statement::ScopeEnd { scope: ended } if *ended == scope)
            });
            if let Some(index) = end {
                recorder.shared_exits.push((
                    marker,
                    OperandSite {
                        block: target,
                        position: Position::Statement(index),
                        path: Vec::new(),
                    },
                ));
            }
        }
    }
}
