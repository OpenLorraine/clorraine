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

impl BodyKey {
    /// The key of `module`'s initializer function.
    ///
    /// Its name `<init>` is no identifier, so it never names a declared
    /// function. Within it, a binding's events sit at block `i`, statement
    /// 0, where `i` is the binding's position in the module's initialization
    /// order, and the releases at the function's end sit at the terminator of
    /// the block one past the last binding.
    pub fn initializer(module: &str) -> Self {
        Self {
            module: module.to_owned(),
            name: "<init>".to_owned(),
            key: None,
            lifted_site: None,
        }
    }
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
            // The innermost deferred body a block belongs to.
            let defer_root = |block: usize| {
                defer_ranges
                    .iter()
                    .filter(|&&(root, end)| block >= root && block < end)
                    .map(|&(root, _)| root)
                    .max()
            };
            let mut deferred_events: std::collections::BTreeMap<usize, Vec<Event>> = std::collections::BTreeMap::new();
            let deferred_returns = deferred_value_returns(body_plan);
            for ((block, position), sites) in statements {
                // A block no path reaches is never written.
                if body_plan.unreached(block) {
                    continue;
                }
                let mut statement_events = Vec::new();
                let conditionals: Vec<&OperandSite> = body_plan
                    .conditional_sites()
                    .into_iter()
                    .filter(|site| site.block == block && site.position == position)
                    .collect();
                let statement = StatementWalk {
                    plan: body_plan,
                    sites: &sites,
                    conditionals: &conditionals,
                    recipe_ty: &recipe_ty,
                    superseded: superseded_result(body_plan, block, position, &deferred_returns, in_defer(block))
                        .map(&recipe_ty),
                    hoisted_done: std::cell::RefCell::new(Vec::new()),
                };
                for root in sites.iter().filter(|site| statement.owner(site).is_none()) {
                    statement.push(&mut statement_events, root, &[]);
                }
                match defer_root(block) {
                    Some(root) => deferred_events.entry(root).or_default().extend(statement_events),
                    None => all_events.extend(statement_events),
                }
            }
            // An exit inside a deferred body runs with every run of the body,
            // like the body's statements.
            let cleanups: Vec<&crate::ir::actions::ExitCleanup> =
                body_plan.cleanups().iter().filter(|cleanup| !body_plan.unreached(cleanup.at.block)).collect();
            let context = CleanupEvents {
                cleanups: &cleanups,
                drops: &drops,
                deferred: &deferred_events,
                plan: body_plan,
                recipe_ty: &recipe_ty,
                defer_root: &defer_root,
            };
            for cleanup in cleanups.iter().filter(|cleanup| defer_root(cleanup.at.block).is_none()) {
                context.push(&mut all_events, cleanup, 0);
            }
            BodyEvents {
                body: body_key(body),
                events: all_events,
            }
        })
        .collect();
    Manifest { bodies }
}

/// The expected events of every module's initializer function, one entry per
/// module in initialization order, zero-event entries included.
///
/// The emitter writes the initializer functions before any function body, so
/// a whole-program comparison lists these entries ahead of [`manifest`]'s.
/// An owned slot is spelled `init:N` by its position among the module's
/// owned slots in the order the initializer takes them over,
/// and an emptied position by that spelling and its `.field` and `[index]`
/// path. A binding's emptyings and the releases right after its store sit at
/// its own position; the releases at the function's end sit at the
/// terminator one past the last binding.
pub fn initializer_manifest(plan: &ActionPlan) -> Manifest {
    let recipe_ty = |id: Option<crate::ir::actions::RecipeId>| {
        id.and_then(|id| plan.recipes().get(id.0 as usize))
            .map(|recipe| types::type_key(&recipe.ty))
            .unwrap_or_default()
    };
    let bodies = plan
        .modules()
        .iter()
        .map(|(module, survivors)| {
            let inits: Vec<&crate::ir::actions::InitializerPlan> =
                plan.initializers().iter().filter(|init| &init.module == module).collect();
            let mut numbers = std::collections::BTreeMap::new();
            let mut types_of = std::collections::BTreeMap::new();
            for init in &inits {
                for id in init.registered() {
                    let next = numbers.len();
                    numbers.insert(id.clone(), next);
                    let recipe = init.slots().iter().find(|slot| &slot.id == id).and_then(|slot| slot.recipe);
                    types_of.insert(id.clone(), recipe_ty(recipe));
                }
            }
            let spelled = |id: &crate::ir::actions::SlotId, path: &str| match numbers.get(id) {
                Some(number) => format!("init:{number}{path}"),
                None => format!("init:?{path}"),
            };
            let at = |block: usize, position: Position| EventSite {
                block,
                position,
                path: Vec::new(),
                guard: Vec::new(),
                exit: None,
            };
            let release = |site: EventSite, id: &crate::ir::actions::SlotId| Event {
                site,
                kind: EventKind::Release,
                target: EventTarget::Place(spelled(id, "")),
                ty: types_of.get(id).cloned().unwrap_or_default(),
            };
            let mut events = Vec::new();
            for (block, init) in inits.iter().enumerate() {
                for clear in init.clears() {
                    events.push(Event {
                        site: at(block, Position::Statement(0)),
                        kind: EventKind::Clear,
                        target: EventTarget::Place(spelled(&clear.slot, &clear.path)),
                        ty: String::new(),
                    });
                }
                for id in init.releases() {
                    events.push(release(at(block, Position::Statement(0)), id));
                }
            }
            for id in survivors {
                events.push(release(at(inits.len(), Position::Terminator), id));
            }
            BodyEvents {
                body: BodyKey::initializer(module),
                events,
            }
        })
        .collect();
    Manifest { bodies }
}

/// The events of exit cleanups, with each deferred body's statements and
/// exits listed at every run of the body.
struct CleanupEvents<'c> {
    cleanups: &'c [&'c crate::ir::actions::ExitCleanup],
    drops: &'c std::collections::BTreeMap<OperandSite, Vec<Operation>>,
    deferred: &'c std::collections::BTreeMap<usize, Vec<Event>>,
    plan: &'c crate::ir::actions::BodyPlan,
    recipe_ty: &'c dyn Fn(crate::ir::actions::RecipeId) -> String,
    defer_root: &'c dyn Fn(usize) -> Option<usize>,
}

impl CleanupEvents<'_> {
    /// Appends the events of one exit's cleanup.
    fn push(&self, events: &mut Vec<Event>, cleanup: &crate::ir::actions::ExitCleanup, depth: usize) {
        for step in &cleanup.steps {
            match step {
                CleanupStep::Drop(site) => {
                    let registration = self.plan.drop_registration(site);
                    for op in self.drops.get(site).map(Vec::as_slice).unwrap_or_default() {
                        events.extend(event(registration, &[], cleanup.marker.clone(), op, self.recipe_ty));
                    }
                }
                CleanupStep::Defer { block, .. } => {
                    events.push(Event {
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
                    });
                    events.extend(self.deferred.get(block).cloned().unwrap_or_default());
                    // A body that re-enters its own registration does not
                    // run again: the depth bounds the expansion.
                    if depth < 8 {
                        for nested in self.cleanups.iter().filter(|nested| (self.defer_root)(nested.at.block) == Some(*block)) {
                            self.push(events, nested, depth + 1);
                        }
                    }
                }
            }
        }
    }
}

/// The planned sites of one statement or terminator, walked in the order
/// their events run.
///
/// A site's nested work runs where the site evaluates the operand that holds
/// it: a store or fill evaluates its value where it stages or stores it,
/// after a release that precedes the store, and every other site evaluates
/// its operands first. A nested value whose temporary the site empties runs
/// just before that emptying, because a literal moves each element or field
/// as it stores it. An owned conditional's arms run where the site stores the
/// chosen value (first when it stores nothing), and the nested work inside an
/// arm runs on that arm's path, before the arm's own work.
struct StatementWalk<'s> {
    plan: &'s crate::ir::actions::BodyPlan,
    sites: &'s [&'s OperandSite],
    conditionals: &'s [&'s OperandSite],
    recipe_ty: &'s dyn Fn(crate::ir::actions::RecipeId) -> String,
    /// The superseded-result release of a value return, by its type key.
    superseded: Option<String>,
    /// The hoisted fills whose release is already listed.
    hoisted_done: std::cell::RefCell<Vec<OperandSite>>,
}

impl StatementWalk<'_> {
    /// The nearest planned site whose operand path strictly contains `path`.
    fn owner_of(&self, path: &[u32]) -> Option<&OperandSite> {
        self.sites
            .iter()
            .copied()
            .filter(|candidate| candidate.path.len() < path.len() && path.starts_with(&candidate.path))
            .max_by_key(|candidate| candidate.path.len())
    }

    /// The nearest planned site that owns `site`.
    fn owner(&self, site: &OperandSite) -> Option<&OperandSite> {
        self.owner_of(&site.path)
    }

    /// Appends the events of `owner` and of the work nested in it, each guarded
    /// by `guard` and the arm path it runs on.
    fn push(&self, events: &mut Vec<Event>, owner: &OperandSite, guard: &[u32]) {
        // A hoisted release runs before the expression holding the fill:
        // the outermost hoisted fill writes its own and every nested one,
        // outer first.
        let hoisted = self.plan.hoisted_release(owner);
        if hoisted && !self.hoisted_done.borrow().contains(owner) {
            for site in self.sites.iter().copied().filter(|site| {
                site.path.starts_with(&owner.path) && self.plan.hoisted_release(site)
            }) {
                self.hoisted_done.borrow_mut().push(site.clone());
                if let Some(release) = self.plan.operations(site).unwrap_or_default().iter().find(|op| matches!(op, Operation::Release { .. })) {
                    events.extend(event(site, guard, None, release, self.recipe_ty));
                }
            }
        }
        let skip_release = hoisted;
        let ops: Vec<Operation> = {
            let all = self.plan.operations(owner).unwrap_or_default();
            let first_release = all.iter().position(|op| matches!(op, Operation::Release { .. }));
            all.iter()
                .enumerate()
                .filter(|(index, _)| !(skip_release && Some(*index) == first_release))
                .map(|(_, op)| op.clone())
                .collect()
        };
        let ops = ops.as_slice();
        // A conditional belongs to the nearest site at or above its own path.
        let conditional_sites: Vec<&OperandSite> = self
            .conditionals
            .iter()
            .copied()
            .filter(|site| {
                site.path == owner.path
                    || (!self.sites.iter().any(|other| other.path == site.path)
                        && self.owner_of(&site.path).is_some_and(|found| found.path == owner.path))
            })
            // A conditional nested in another's arm runs with that arm.
            .filter(|site| self.parent_conditional(site).is_none())
            .collect();
        let children: Vec<&OperandSite> = self
            .sites
            .iter()
            .copied()
            .filter(|site| self.owner(site).is_some_and(|found| found.path == owner.path))
            .collect();
        // Nested work inside an arm runs on that arm's path.
        let in_arm = |child: &OperandSite| {
            conditional_sites.iter().any(|site| {
                child.path.len() > site.path.len()
                    && child.path.starts_with(&site.path)
                    && matches!(child.path[site.path.len()], 1 | 2)
                    && self.plan.conditional(site).is_some()
            })
        };
        let superseded = matches!(owner.position, Position::Terminator) && owner.path.is_empty();
        let result = if superseded { self.superseded.clone() } else { None };
        let value = self.plan.value_operand(owner);
        let evaluated = |child: &OperandSite| value.is_some_and(|path| child.path.starts_with(path));
        // Where the evaluated operand runs: at the first stage or store, or
        // after the superseded-result release when the site has neither.
        let eval_at = ops
            .iter()
            .position(|op| matches!(op, Operation::Stage { .. } | Operation::Store { .. }))
            .unwrap_or(0);
        let mut first = Vec::new();
        let mut at_eval = Vec::new();
        let mut before: Vec<(usize, &OperandSite)> = Vec::new();
        for child in children.iter().copied().filter(|child| !in_arm(child)) {
            let emptied = child_temp(self.plan, child).and_then(|temp| {
                ops.iter().position(|op| matches!(op, Operation::Clear { target: Target::Temp(t) } if *t == temp))
            });
            match emptied {
                Some(index) if index >= eval_at || !evaluated(child) => before.push((index, child)),
                _ if evaluated(child) => at_eval.push(child),
                _ => first.push(child),
            }
        }
        for child in first {
            self.push(events, child, guard);
        }
        if let Some(ty) = &result {
            if value.is_none() {
                events.push(result_event(owner, guard, ty));
            }
        }
        // The arms of each conditional run at the store into its destination.
        let arm_position = |site: &OperandSite| {
            let plan = self.plan.conditional(site);
            let target = plan.and_then(|plan| {
                plan.arms.iter().flat_map(|arm| &arm.operations).find_map(|op| match op {
                    Operation::Store { target, .. } => Some(target.clone()),
                    _ => None,
                })
            });
            target
                .and_then(|target| ops.iter().position(|op| matches!(op, Operation::Store { target: stored, .. } if *stored == target)))
                .or_else(|| ops.iter().position(|op| matches!(op, Operation::Store { .. })))
        };
        let mut pending_arms: Vec<(Option<usize>, &OperandSite)> =
            conditional_sites.iter().map(|site| (arm_position(site), *site)).collect();
        let mut eval_done = false;
        let run_eval = |events: &mut Vec<Event>, eval_done: &mut bool| {
            if *eval_done {
                return;
            }
            *eval_done = true;
            if let Some(ty) = &result {
                if value.is_some() {
                    events.push(result_event(owner, guard, ty));
                }
            }
            for child in &at_eval {
                self.push(events, child, guard);
            }
        };
        if ops.is_empty() || !ops.iter().any(|op| matches!(op, Operation::Stage { .. } | Operation::Store { .. })) {
            run_eval(events, &mut eval_done);
        }
        // Conditionals with no store run first.
        for (_, site) in pending_arms.iter().filter(|(position, _)| position.is_none()) {
            self.push_arms(events, site, guard);
        }
        pending_arms.retain(|(position, _)| position.is_some());
        for (index, op) in ops.iter().enumerate() {
            if index == eval_at {
                run_eval(events, &mut eval_done);
            }
            for (_, child) in before.iter().filter(|(at, _)| *at == index) {
                self.push(events, child, guard);
            }
            // An address comparison after a save empties the save on the
            // equal path, where the value already is in place.
            if matches!(op, Operation::CompareAddresses { .. })
                && ops[..index].iter().any(|earlier| matches!(earlier, Operation::SaveOld { .. }))
            {
                events.push(clear_save(owner, guard));
            }
            events.extend(event(owner, guard, None, op, self.recipe_ty));
            for (_, site) in pending_arms.iter().filter(|(position, _)| *position == Some(index)) {
                self.push_arms(events, site, guard);
            }
        }
        run_eval(events, &mut eval_done);
    }

    /// Appends the arm events of the conditional at `site`: per leaf arm, the
    /// nested work inside the arm, then the arm's own work, each guarded by
    /// the arm path below the conditional.
    fn push_arms(&self, events: &mut Vec<Event>, site: &OperandSite, guard: &[u32]) {
        let Some(conditional) = self.plan.conditional(site) else {
            return;
        };
        let mut conditions_done: Vec<Vec<u32>> = Vec::new();
        for arm in &conditional.arms {
            // The condition of a nested conditional runs on the path of the
            // arms that lead to it, before its first leaf arm.
            let steps = &arm.arm.path[site.path.len()..];
            for depth in 1..steps.len() {
                let mut condition = site.path.clone();
                condition.extend_from_slice(&steps[..depth]);
                condition.push(0);
                if conditions_done.contains(&condition) {
                    continue;
                }
                let mut condition_guard = guard.to_vec();
                condition_guard.extend_from_slice(&steps[..depth]);
                for child in self.sites.iter().copied().filter(|child| {
                    child.path.starts_with(&condition)
                        && self.owner(child).is_none_or(|owner| !owner.path.starts_with(&condition))
                }) {
                    self.push(events, child, &condition_guard);
                }
                conditions_done.push(condition);
            }
            let mut arm_guard = guard.to_vec();
            arm_guard.extend_from_slice(&arm.arm.path[site.path.len()..]);
            // A conditional nested in the arm runs on the arm's path, where
            // the arm stores into its destination, or first.
            let nested: Vec<(Option<usize>, &OperandSite)> = self
                .conditionals
                .iter()
                .copied()
                .filter(|nested| self.parent_conditional(nested).is_some_and(|(parent, path)| parent == site && path == arm.arm.path))
                .map(|nested| (store_position(self.plan, nested, &arm.operations), nested))
                .collect();
            // The planned sites inside the arm whose nearest enclosing site
            // lies outside it run first, on the arm's path; those inside a
            // nested conditional's arm run with that arm instead.
            let in_nested_arm = |child: &OperandSite| {
                nested.iter().any(|(_, nested)| {
                    child.path.len() > nested.path.len()
                        && child.path.starts_with(&nested.path)
                        && matches!(child.path[nested.path.len()], 1 | 2)
                })
            };
            for child in self.sites.iter().copied().filter(|child| {
                child.path.starts_with(&arm.arm.path)
                    && self.owner(child).is_none_or(|owner| !owner.path.starts_with(&arm.arm.path))
                    && !in_nested_arm(child)
            }) {
                self.push(events, child, &arm_guard);
            }
            for (_, nested) in nested.iter().filter(|(position, _)| position.is_none()) {
                self.push_arms(events, nested, &arm_guard);
            }
            for (index, op) in arm.operations.iter().enumerate() {
                // An arm that may be the destination restores the save and
                // empties it on the equal path.
                if matches!(op, Operation::CompareAddresses { .. })
                    && arm.entry == crate::ir::actions::ArmEntry::RestoreWhenSameAddress
                {
                    events.push(clear_save(site, &arm_guard));
                }
                events.extend(event(site, &arm_guard, None, op, self.recipe_ty));
                for (_, nested) in nested.iter().filter(|(position, _)| *position == Some(index)) {
                    self.push_arms(events, nested, &arm_guard);
                }
            }
        }
    }

    /// The conditional and leaf arm a conditional is nested in, when no
    /// planned site inside that arm owns it.
    fn parent_conditional(&self, nested: &OperandSite) -> Option<(&OperandSite, Vec<u32>)> {
        let mut best: Option<(&OperandSite, Vec<u32>)> = None;
        for candidate in self.conditionals.iter().copied() {
            if candidate.path == nested.path {
                continue;
            }
            let Some(plan) = self.plan.conditional(candidate) else {
                continue;
            };
            for arm in &plan.arms {
                if nested.path.len() > arm.arm.path.len() && nested.path.starts_with(&arm.arm.path) {
                    if best.as_ref().is_none_or(|(found, _)| found.path.len() < candidate.path.len()) {
                        best = Some((candidate, arm.arm.path.clone()));
                    }
                }
            }
        }
        let (parent, arm) = best?;
        // A planned site inside the arm owns the conditional instead.
        let owned_inside = self.owner_of(&nested.path).is_some_and(|owner| owner.path.starts_with(&arm));
        (!owned_inside).then_some((parent, arm))
    }
}

/// Where a conditional's arms run among `ops`: at the store into the
/// destination its arms store into, or at the first store.
fn store_position(plan: &crate::ir::actions::BodyPlan, site: &OperandSite, ops: &[Operation]) -> Option<usize> {
    let target = plan.conditional(site).and_then(|conditional| {
        conditional.arms.iter().flat_map(|arm| &arm.operations).find_map(|op| match op {
            Operation::Store { target, .. } => Some(target.clone()),
            _ => None,
        })
    });
    target
        .and_then(|target| ops.iter().position(|op| matches!(op, Operation::Store { target: stored, .. } if *stored == target)))
        .or_else(|| ops.iter().position(|op| matches!(op, Operation::Store { .. })))
}

/// The temporary a nested materialization fills, when it fills one.
fn child_temp(plan: &crate::ir::actions::BodyPlan, child: &OperandSite) -> Option<u32> {
    plan.operations(child)?.iter().find_map(|op| match op {
        Operation::Store { target: Target::Temp(temp), .. } => Some(*temp),
        _ => None,
    })
}

/// The emptying of a save slot on a comparison's equal path.
fn clear_save(site: &OperandSite, guard: &[u32]) -> Event {
    Event {
        site: EventSite {
            block: site.block,
            position: site.position,
            path: site.path.clone(),
            guard: guard.to_vec(),
            exit: None,
        },
        kind: EventKind::ClearSave,
        target: EventTarget::Saved,
        ty: String::new(),
    }
}

/// The release of a value return's superseded pending result.
fn result_event(site: &OperandSite, guard: &[u32], ty: &str) -> Event {
    Event {
        site: EventSite {
            block: site.block,
            position: site.position,
            path: site.path.clone(),
            guard: guard.to_vec(),
            exit: None,
        },
        kind: EventKind::Release,
        target: EventTarget::Place("result".to_owned()),
        ty: ty.to_owned(),
    }
}

/// Every point where an exit's cleanup runs a `defer` body that stores a
/// value result.
fn deferred_value_returns(plan: &crate::ir::actions::BodyPlan) -> Vec<crate::ir::origins::ProgramPoint> {
    let stores = |block: usize, end: usize| {
        plan.sites().into_iter().any(|site| {
            site.block >= block
                && site.block < end
                && site.position == Position::Terminator
                && site.path.is_empty()
                && plan.result_continuation(site).is_some()
        })
    };
    plan.cleanups()
        .iter()
        .filter(|cleanup| {
            cleanup.steps.iter().any(|step| matches!(step, CleanupStep::Defer { block, end, .. } if stores(*block, *end)))
        })
        .map(|cleanup| cleanup.at)
        .collect()
}

/// The type key of the superseded result a value return at `block` releases
/// before it stores, or `None` when it releases none.
///
/// A return whose release is gated on an earlier deferred store releases
/// when an exit in an earlier block runs a `defer` body that stores a value
/// result: the emitter writes the blocks in that order, and every copy of
/// such a body arms the release for the returns written after it. An exit in
/// the return's own block runs its cleanup after the return's store.
fn superseded_result(
    plan: &crate::ir::actions::BodyPlan,
    block: usize,
    position: Position,
    deferred: &[crate::ir::origins::ProgramPoint],
    in_defer: bool,
) -> Option<crate::ir::actions::RecipeId> {
    let site = OperandSite {
        block,
        position,
        path: Vec::new(),
    };
    let continuation = plan.result_continuation(&site)?;
    let armed = match continuation.gate {
        crate::ir::actions::SupersedeGate::Always => true,
        crate::ir::actions::SupersedeGate::AfterDeferredStore => {
            in_defer || deferred.iter().any(|at| at.block < block)
        }
    };
    armed.then_some(continuation.recipe)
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
        // A release of a save or staging slot is the release of a saved value.
        Operation::Release {
            target: Target::Saved(_),
            recipe,
        } => (EventKind::ReleaseSave, EventTarget::Saved, recipe_ty(*recipe)),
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
        // The pointee of a value return's own site is the caller's result.
        Target::Pointee(site) if site.position == Position::Terminator && site.path.is_empty() => {
            EventTarget::Place("result".to_owned())
        }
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
