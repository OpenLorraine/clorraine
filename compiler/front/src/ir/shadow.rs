//! The release and emptying events a program's emission must commit.
//!
//! A manifest lists, for every emitted body in emission order, the ordered
//! releases and emptyings its planned operations commit, each attributed to
//! the site that decides it, the conditional arm it runs on, and the exit
//! whose cleanup runs it. The backend collects the same events from what it
//! actually writes and compares the two, so an emission that drops, adds,
//! moves or reorders a release cannot pass unnoticed. Stores, staging, saves
//! and address comparisons write no release of their own and have no event.

use crate::ir::actions::{ActionPlan, CleanupStep, Operation, Target};
use crate::ir::concrete::{ConcreteBody, ConcreteProgram, OperandSite, Origin, Position};
use crate::ir::{Place, PlaceBase, Projection};
use crate::types;

/// Which emitted body a list of events belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyKey {
    /// The declaring module; empty for a lifted lambda.
    pub module: String,
    /// The declared name; empty for a lifted lambda.
    pub name: String,
    /// The instance key of a generic instance, or the enclosing instance's key
    /// of a lifted lambda emitted per instance.
    pub key: Option<String>,
    /// The lambda site of a lifted lambda.
    pub lifted_site: Option<usize>,
}

/// What one event does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventKind {
    /// A release of live storage.
    Release,
    /// The emptying of a transferred source.
    Clear,
    /// The release of a saved old value.
    ReleaseSave,
    /// The emptying of a saved old value instead of its release.
    ClearSave,
    /// The run of a registered `defer` block.
    DeferRun,
}

/// The storage one event addresses.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventTarget {
    /// A place, spelled by its IR base and projections.
    Place(String),
    /// A compiler temporary.
    Temp(u32),
    /// A save slot.
    Saved,
    /// The storage an operand addresses.
    Pointee,
}

/// Where an event is decided and run.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventSite {
    /// The block of the deciding statement or terminator.
    pub block: usize,
    /// The deciding statement or terminator.
    pub position: Position,
    /// The operand path of the deciding site.
    pub path: Vec<u32>,
    /// The arm path inside a conditional plan; empty when unguarded.
    pub guard: Vec<u32>,
    /// The marker site of the exit whose cleanup runs the event.
    pub exit: Option<OperandSite>,
}

/// One committed release, emptying or deferred run.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Event {
    /// Where it is decided and run.
    pub site: EventSite,
    /// What it does.
    pub kind: EventKind,
    /// The storage it addresses.
    pub target: EventTarget,
    /// The released recipe's type key for a release; empty otherwise.
    pub ty: String,
}

/// The events of one emitted body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BodyEvents {
    /// Which body.
    pub body: BodyKey,
    /// Its events in emission order.
    pub events: Vec<Event>,
}

/// The events of every emitted body, in emission order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    /// One entry per emitted body, zero-event bodies included.
    pub bodies: Vec<BodyEvents>,
}

/// The expected manifest of a prepared and planned program.
///
/// Every prepared body contributes one entry in emission order. A site's
/// events follow its planned operations in order; a conditional's arm events
/// follow at the conditional's own site, guarded by the arm path; a scope
/// drop is run only by the exits that reach it, so its events appear with
/// each exit's cleanup, not at the registration.
pub fn manifest(program: &ConcreteProgram, plan: &ActionPlan) -> Manifest {
    let bodies = program
        .bodies()
        .iter()
        .zip(plan.bodies())
        .map(|(body, body_plan)| {
            let mut all_events = Vec::new();
            let recipe_ty = |id: crate::ir::actions::RecipeId| {
                plan.recipes()
                    .get(id.0 as usize)
                    .map(|recipe| types::type_key(&recipe.ty))
                    .unwrap_or_default()
            };
            let mut drops = std::collections::BTreeMap::new();
            let mut statements: std::collections::BTreeMap<(usize, Position), Vec<&OperandSite>> =
                std::collections::BTreeMap::new();
            for site in body_plan.sites() {
                if body_plan.is_drop(site) {
                    drops.insert(site.clone(), body_plan.operations(site).unwrap_or_default().to_vec());
                } else {
                    statements.entry((site.block, site.position)).or_default().push(site);
                }
            }
            // A deferred body's statements run with every run of the body,
            // so their events are listed with each run, not once in place.
            let defer_ranges: Vec<(usize, usize)> = body_plan
                .cleanups()
                .iter()
                .flat_map(|cleanup| &cleanup.steps)
                .filter_map(|step| match step {
                    CleanupStep::Defer { block, end, .. } => Some((*block, *end)),
                    CleanupStep::Drop(_) => None,
                })
                .collect();
            let in_defer = |block: usize| defer_ranges.iter().any(|&(root, end)| block >= root && block < end);
            let mut deferred_events: std::collections::BTreeMap<usize, Vec<Event>> = std::collections::BTreeMap::new();
            for ((block, position), mut sites) in statements {
                let mut statement_events = Vec::new();
                let events = &mut statement_events;
                // Nested materializations run before the operation that uses
                // them, children before parents.
                sites.sort_by(|left, right| execution_order(&left.path, &right.path));
                let conditionals: Vec<&OperandSite> = body_plan
                    .conditional_sites()
                    .into_iter()
                    .filter(|site| site.block == block && site.position == position)
                    .collect();
                for owner in &sites {
                    let owned: Vec<&OperandSite> = conditionals
                        .iter()
                        .copied()
                        .filter(|conditional| {
                            sites
                                .iter()
                                .filter(|candidate| conditional.path.starts_with(&candidate.path))
                                .max_by_key(|candidate| candidate.path.len())
                                .is_some_and(|nearest| nearest.path == owner.path)
                        })
                        .collect();
                    let ops = body_plan.operations(owner).unwrap_or_default();
                    // A conditional's arms run where its owner stores the
                    // chosen value, or first when the owner stores nothing.
                    let store_at = ops.iter().position(|op| matches!(op, Operation::Store { .. }));
                    let mut arms_done = owned.is_empty();
                    if store_at.is_none() {
                        push_arms(events, body_plan, &owned, &recipe_ty);
                        arms_done = true;
                    }
                    for (index, op) in ops.iter().enumerate() {
                        events.extend(event(owner, &[], None, op, &recipe_ty));
                        if !arms_done && Some(index) == store_at {
                            push_arms(events, body_plan, &owned, &recipe_ty);
                            arms_done = true;
                        }
                    }
                }
                match defer_ranges.iter().find(|&&(root, end)| block >= root && block < end) {
                    Some(&(root, _)) if in_defer(block) => {
                        deferred_events.entry(root).or_default().extend(statement_events)
                    }
                    _ => all_events.extend(statement_events),
                }
            }
            for cleanup in body_plan.cleanups() {
                for step in &cleanup.steps {
                    match step {
                        CleanupStep::Drop(site) => {
                            let registration = body_plan.drop_registration(site);
                            for op in drops.get(site).map(Vec::as_slice).unwrap_or_default() {
                                all_events.extend(event(registration, &[], cleanup.marker.clone(), op, &recipe_ty));
                            }
                        }
                        CleanupStep::Defer { block, .. } => all_events.push(Event {
                            site: EventSite {
                                block: *block,
                                position: Position::Statement(0),
                                path: Vec::new(),
                                guard: Vec::new(),
                                exit: cleanup.marker.clone(),
                            },
                            kind: EventKind::DeferRun,
                            target: EventTarget::Pointee,
                            ty: String::new(),
                        }),
                    }
                    if let CleanupStep::Defer { block, .. } = step {
                        all_events.extend(deferred_events.get(block).cloned().unwrap_or_default());
                    }
                }
            }
            BodyEvents {
                body: body_key(body),
                events: all_events,
            }
        })
        .collect();
    Manifest { bodies }
}

/// Orders two operand paths of one statement as they run: a path before any
/// path it extends (a child before its parent), siblings left to right.
fn execution_order(left: &[u32], right: &[u32]) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if left == right {
        Ordering::Equal
    } else if right.starts_with(left) {
        Ordering::Greater
    } else if left.starts_with(right) {
        Ordering::Less
    } else {
        left.cmp(right)
    }
}

/// Appends the arm events of the conditionals at `sites`, each guarded by its
/// arm path below the conditional.
fn push_arms(
    events: &mut Vec<Event>,
    body_plan: &crate::ir::actions::BodyPlan,
    sites: &[&OperandSite],
    recipe_ty: &dyn Fn(crate::ir::actions::RecipeId) -> String,
) {
    for site in sites {
        if let Some(conditional) = body_plan.conditional(site) {
            for arm in &conditional.arms {
                let guard = arm.arm.path[site.path.len()..].to_vec();
                for op in &arm.operations {
                    events.extend(event(site, &guard, None, op, recipe_ty));
                }
            }
        }
    }
}

/// The key of one prepared body.
pub fn body_key(body: &ConcreteBody) -> BodyKey {
    match body.origin() {
        Origin::Declared { module, name } => BodyKey {
            module: module.clone(),
            name: name.clone(),
            key: None,
            lifted_site: None,
        },
        Origin::Instance { module, name, .. } => BodyKey {
            module: module.clone(),
            name: name.clone(),
            key: body.key().map(str::to_owned),
            lifted_site: None,
        },
        Origin::Lifted { site, enclosing } => BodyKey {
            module: String::new(),
            name: String::new(),
            key: enclosing.clone(),
            lifted_site: Some(*site),
        },
    }
}

/// The event one planned operation commits, if any.
fn event(
    site: &OperandSite,
    guard: &[u32],
    exit: Option<OperandSite>,
    op: &Operation,
    recipe_ty: &dyn Fn(crate::ir::actions::RecipeId) -> String,
) -> Option<Event> {
    let (kind, target, ty) = match op {
        Operation::Release { target, recipe } => (EventKind::Release, event_target(target), recipe_ty(*recipe)),
        Operation::ReleaseSaved { recipe, .. } => (EventKind::ReleaseSave, EventTarget::Saved, recipe_ty(*recipe)),
        Operation::Clear {
            target: Target::Saved(_),
        } => (EventKind::ClearSave, EventTarget::Saved, String::new()),
        Operation::Clear { target } => (EventKind::Clear, event_target(target), String::new()),
        _ => return None,
    };
    Some(Event {
        site: EventSite {
            block: site.block,
            position: site.position,
            path: site.path.clone(),
            guard: guard.to_vec(),
            exit,
        },
        kind,
        target,
        ty,
    })
}

/// The event spelling of an operation target.
pub fn event_target(target: &Target) -> EventTarget {
    match target {
        Target::Place(place) => match (&place.base, place.projections.is_empty()) {
            (PlaceBase::Temp(temp), true) => EventTarget::Temp(*temp),
            _ => EventTarget::Place(place_spelling(place)),
        },
        Target::Temp(temp) => EventTarget::Temp(*temp),
        Target::Saved(_) => EventTarget::Saved,
        Target::Pointee(_) => EventTarget::Pointee,
    }
}

/// A place spelled by its base and projections: `local:x.f[0]`.
pub fn place_spelling(place: &Place) -> String {
    let mut text = match &place.base {
        PlaceBase::Local(name) => format!("local:{name}"),
        PlaceBase::Param(name) => format!("param:{name}"),
        PlaceBase::Global(id) => format!("global:{}.{}", id.module, id.name),
        PlaceBase::Temp(temp) => format!("temp:{temp}"),
        PlaceBase::EnvField { field, .. } => format!("env:{field}"),
        PlaceBase::DerefTemp { temp, .. } => format!("deref:{temp}"),
    };
    for projection in &place.projections {
        match projection {
            Projection::Field(name) => text.push_str(&format!(".{name}")),
            Projection::Element(Some(index)) => text.push_str(&format!("[{index}]")),
            Projection::Element(None) => text.push_str("[?]"),
            Projection::ElementTemp(temp) => text.push_str(&format!("[temp:{temp}]")),
        }
    }
    text
}

/// The operand site of every value of one lowered graph, by address.
///
/// Every instance of a declaration shares its graph, so an emitter that
/// prints a value can find the site that decided it from the value alone.
#[derive(Clone, Debug, Default)]
pub struct SiteIndex {
    sites: std::collections::HashMap<usize, OperandSite>,
}

impl SiteIndex {
    /// Indexes every operand of `function`.
    pub fn of(function: &crate::ir::Function) -> Self {
        let mut sites = std::collections::HashMap::new();
        crate::ir::concrete::for_each_operand(function, |site, value| {
            sites.entry(value as *const crate::ir::Value as usize).or_insert_with(|| site.clone());
        });
        Self { sites }
    }

    /// The site of `value`, when it is an operand of the indexed graph.
    pub fn site(&self, value: &crate::ir::Value) -> Option<&OperandSite> {
        self.sites.get(&(value as *const crate::ir::Value as usize))
    }
}
