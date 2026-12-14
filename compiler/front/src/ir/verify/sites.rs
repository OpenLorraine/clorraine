//! The planned work of one statement or terminator, in evaluation order.
//!
//! The work nested in an operand runs before the site that holds it; a fill
//! on a guarded path (a `?:` arm or the right side of `&&`/`||`) runs on that
//! path only; an owned conditional's arms each run on their own path where
//! the site stores the chosen value; an address comparison continues on both
//! of its outcomes. Each operation then changes the possible states of the
//! storage it addresses, and a store, a release or a save that breaks an
//! ownership rule is reported at the statement.

use super::flow::{projected_place, Checker};
use super::recipes::{owns, same_type, Coverage};
use super::state::{Key, Places, Root, LENT, LIVE, MOVED, RELEASED, TRANSFERRED, ZERO};
use super::{Invariant, Violation};
use crate::ast::BinaryOp;
use crate::ir::actions::{ArmEntry, ArmPlan, Operation, Target};
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::{Place, PlaceBase, Statement, Terminator, ValueKind};
use crate::types::Ty;

impl Checker<'_> {
    /// True when an operation's storage is a fixed array.
    fn fixed_array_target(&self, target: &Target) -> bool {
        let ty = match target {
            Target::Place(place) => self.slots.place_type(place),
            Target::Temp(temp) => self.body.temp_types().get(*temp as usize).cloned().unwrap_or_else(Ty::unknown),
            Target::Saved(_) => return false,
            Target::Pointee(site) if site.position == Position::Terminator && site.path.is_empty() => {
                self.body.return_type().clone()
            }
            Target::Pointee(_) => return false,
        };
        ty.is_fixed_array()
    }
}

/// True when `key` is a field of storage the site already stored as a
/// whole: a value built field by field after its store, whose fields are
/// still empty.
fn under_construction(stored: &[Key], key: &Key) -> bool {
    stored
        .iter()
        .any(|whole| whole.root == key.root && key.fields.len() > whole.fields.len() && key.fields.starts_with(&whole.fields))
}

/// How a site's store treats the value it stores.
#[derive(Default)]
pub(super) struct Fill {
    /// The consumer adopts the value, so a refill does not release the
    /// previous one.
    adopting: bool,
    /// The owned place the stored value reads and the site leaves full: a
    /// snapshot of it for an adopting fill, otherwise a transfer out of it
    /// that a later move-out completes.
    source: Option<Key>,
}

/// The key of a save or staging slot of the site at `path`; two sites of
/// one statement never share a slot.
pub(super) fn saved(path: &[u32], slot: u32) -> Key {
    Key::root(Root::Saved(path.to_vec(), slot))
}

/// The planned work of one statement or terminator.
pub(super) struct SiteRun<'r, 'c> {
    checker: &'r Checker<'c>,
    root: &'r OperandSite,
    /// The planned sites of the statement, by path.
    sites: Vec<&'c OperandSite>,
    /// The owned conditionals of the statement.
    conditionals: Vec<&'c OperandSite>,
}

impl<'r, 'c> SiteRun<'r, 'c> {
    pub(super) fn new(checker: &'r Checker<'c>, root: &'r OperandSite) -> Self {
        let key = (root.block, root.position);
        Self {
            checker,
            root,
            sites: checker.sites.get(&key).cloned().unwrap_or_default(),
            conditionals: checker.conditionals.get(&key).cloned().unwrap_or_default(),
        }
    }

    /// The work of a site with no nested work, such as a scope drop's
    /// registration.
    pub(super) fn bare(checker: &'r Checker<'c>, root: &'r OperandSite) -> Self {
        Self { checker, root, sites: Vec::new(), conditionals: Vec::new() }
    }

    /// Applies one operation of the site itself.
    pub(super) fn apply(&self, op: &Operation, places: &mut Places, recipes: &mut Coverage<'_>) -> Result<(), Violation> {
        self.op(&[], op, &Fill::default(), places, recipes, &mut Vec::new())
    }

    /// The report position of the statement.
    fn position(&self) -> String {
        Checker::position(self.root)
    }

    fn violation(&self, invariant: Invariant) -> Violation {
        self.checker.violation(invariant, self.position())
    }

    /// The path of the nearest planned site strictly enclosing `path`, or
    /// the statement itself.
    fn owner_of(&self, path: &[u32]) -> Vec<u32> {
        self.sites
            .iter()
            .filter(|site| site.path.len() < path.len() && path.starts_with(&site.path))
            .max_by_key(|site| site.path.len())
            .map(|site| site.path.clone())
            .unwrap_or_default()
    }

    fn planned(&self, path: &[u32]) -> bool {
        self.sites.iter().any(|site| site.path == path)
    }

    /// The conditional and leaf arm a conditional is nested in, when no
    /// planned site inside that arm holds it.
    fn parent_arm(&self, nested: &OperandSite) -> Option<(&'c OperandSite, Vec<u32>)> {
        let mut best: Option<(&OperandSite, Vec<u32>)> = None;
        for candidate in self.conditionals.iter().copied() {
            if candidate.path == nested.path {
                continue;
            }
            let Some(plan) = self.checker.plan.conditional(candidate) else {
                continue;
            };
            for arm in &plan.arms {
                if nested.path.len() > arm.arm.path.len()
                    && nested.path.starts_with(&arm.arm.path)
                    && best.as_ref().is_none_or(|(found, _)| found.path.len() < candidate.path.len())
                {
                    best = Some((candidate, arm.arm.path.clone()));
                }
            }
        }
        let (parent, arm) = best?;
        let owned_inside = self.owner_of(&nested.path).starts_with(&arm) && !self.owner_of(&nested.path).is_empty();
        (!owned_inside).then_some((parent, arm))
    }

    /// The conditionals whose arms run with the site at `path`.
    fn conditionals_of(&self, path: &[u32]) -> Vec<&'c OperandSite> {
        self.conditionals
            .iter()
            .copied()
            .filter(|site| site.path == path || (!self.planned(&site.path) && self.owner_of(&site.path) == path))
            .filter(|site| self.parent_arm(site).is_none())
            .collect()
    }

    /// True when the operand at `to` runs only on some paths through the
    /// operand at `from`: it sits in a `?:` arm or on the right of `&&`/`||`.
    fn guarded(&self, from: &[u32], to: &[u32]) -> bool {
        for depth in from.len().max(1)..to.len() {
            let Some(parent) = self.checker.value_at(self.root.block, self.root.position, &to[..depth]) else {
                continue;
            };
            let step = to[depth];
            let guarded = match &parent.kind {
                ValueKind::Conditional { .. } => step == 1 || step == 2,
                ValueKind::Binary { op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr, .. } => step == 1,
                _ => false,
            };
            if guarded {
                return true;
            }
        }
        false
    }

    /// Runs the site at `path` with the work nested in it.
    pub(super) fn site(&self, path: &[u32], places: Places, recipes: &mut Coverage<'_>) -> Result<Places, Violation> {
        let conditionals = self.conditionals_of(path);
        let arm_paths: Vec<Vec<u32>> = conditionals
            .iter()
            .filter_map(|site| self.checker.plan.conditional(site))
            .flat_map(|plan| plan.arms.iter().map(|arm| arm.arm.path.clone()))
            .collect();
        let mut places = places;
        let children: Vec<&OperandSite> = self
            .sites
            .iter()
            .copied()
            .filter(|site| site.path != path && self.owner_of(&site.path) == path)
            .filter(|site| !arm_paths.iter().any(|arm| site.path.starts_with(arm)))
            .collect();
        for child in children {
            places = self.maybe(path, &child.path, places, recipes)?;
        }
        self.mark_transfers(path, &mut places);
        let site = OperandSite { block: self.root.block, position: self.root.position, path: path.to_vec() };
        let ops = self.checker.plan.operations(&site).unwrap_or_default();
        // Each conditional's arms run where the site stores the value they
        // store, or first when the site stores nothing they store.
        let placed = self.place_arms(&conditionals, ops);
        for (_, conditional, _) in placed.iter().filter(|(at, _, _)| at.is_none()) {
            places = self.arms(conditional, places, recipes)?;
        }
        let fill = self.fill(path, ops);
        let mut finished = Vec::new();
        self.ops(path, ops, 0, &placed, &fill, places, &mut finished, recipes)?;
        let mut joined = finished.pop().unwrap_or_default();
        for other in &finished {
            joined.join(other);
        }
        // A save still holding a live old value was never discharged.
        for op in ops {
            if let Operation::SaveOld { slot, .. } = op {
                if joined.get(&saved(path, *slot)) & LIVE != 0 {
                    return Err(self.violation(Invariant::MissingDrop));
                }
            }
        }
        Ok(joined)
    }

    /// Where each conditional's arms run among `ops`: at the store of what
    /// the arms store, replacing it, or at the first store, or (`None`)
    /// before the operations.
    fn place_arms(&self, conditionals: &[&'c OperandSite], ops: &[Operation]) -> Vec<(Option<usize>, &'c OperandSite, bool)> {
        let mut placed = Vec::new();
        for conditional in conditionals {
            let arm_store = self.checker.plan.conditional(conditional).and_then(|plan| {
                plan.arms.iter().flat_map(|arm| &arm.operations).find_map(|op| match op {
                    Operation::Store { target, .. } => Some(target.clone()),
                    _ => None,
                })
            });
            let exact = arm_store
                .as_ref()
                .and_then(|target| ops.iter().position(|op| matches!(op, Operation::Store { target: stored, .. } if stored == target)));
            let at = exact.or_else(|| ops.iter().position(|op| matches!(op, Operation::Store { .. })));
            placed.push((at, *conditional, exact.is_some()));
        }
        placed
    }

    /// Runs the nested site at `to` inside the site at `from`: on every path,
    /// or, when it is guarded, on the paths that evaluate it.
    fn maybe(&self, from: &[u32], to: &[u32], places: Places, recipes: &mut Coverage<'_>) -> Result<Places, Violation> {
        if self.guarded(from, to) {
            let mut skipped = places.clone();
            let ran = self.site(to, places, recipes)?;
            skipped.join(&ran);
            Ok(skipped)
        } else {
            self.site(to, places, recipes)
        }
    }

    /// What the site's store of its value does with ownership: whether the
    /// consumer adopts it, and the place it reads without emptying.
    fn fill(&self, path: &[u32], ops: &[Operation]) -> Fill {
        let graph = self.checker.graph;
        let (adopting, value) = if path.is_empty() {
            match self.root.position {
                Position::Statement(index) => match &graph.blocks[self.root.block].statements[index].statement {
                    Statement::Adopt { value, .. } => (true, Some(value)),
                    Statement::Assign { value, .. } => (false, Some(value)),
                    Statement::StorePointer { value, .. } => (false, Some(value)),
                    _ => (false, None),
                },
                Position::Terminator => (false, None),
            }
        } else {
            match self.checker.value_at(self.root.block, self.root.position, path).map(|value| &value.kind) {
                Some(ValueKind::Materialize { adopting, value, .. }) => (*adopting, Some(&**value)),
                _ => (false, None),
            }
        };
        // A value that reads an owned local or parameter, which the site does
        // not empty.
        let source = value.and_then(|value| match &value.kind {
            ValueKind::Place(_) | ValueKind::Member { .. } => projected_place(value),
            _ => None,
        });
        let source = source
            .filter(|place| matches!(place.base, PlaceBase::Local(_) | PlaceBase::Param(_)))
            .and_then(|place| self.checker.place_key(&place))
            .filter(|(_, element)| !element)
            .map(|(key, _)| key)
            .filter(|key| {
                !ops.iter().any(|op| match op {
                    Operation::Clear { target: Target::Place(place) } => self
                        .checker
                        .place_key(place)
                        .is_some_and(|(cleared, _)| cleared.root == key.root),
                    Operation::Clear { target: Target::Pointee(_) } => true,
                    _ => false,
                })
            });
        Fill { adopting, source }
    }

    /// Marks the sources the graph says the site transfers: a move's source,
    /// a move-out's place, a returned place and a fill's consumed arguments.
    /// Each still holds its value until the planned work empties it.
    fn mark_transfers(&self, path: &[u32], places: &mut Places) {
        let mut sources: Vec<Place> = Vec::new();
        let graph = self.checker.graph;
        if path.is_empty() {
            match self.root.position {
                Position::Statement(index) => match &graph.blocks[self.root.block].statements[index].statement {
                    // A store of an owned value into a view (a view write at a
                    // view instance) widens the source; it moves nothing.
                    Statement::Move { target, source }
                        if target != source && owns(self.checker.types, &self.checker.slots.place_type(target)) =>
                    {
                        sources.push(source.clone())
                    }
                    Statement::MoveOut { place } => sources.push(place.clone()),
                    _ => {}
                },
                Position::Terminator => {
                    if let Terminator::Return { value: Some(value), .. } = &graph.blocks[self.root.block].terminator {
                        if owns(self.checker.types, self.checker.body.return_type()) {
                            if let Some(place) = projected_place(value) {
                                sources.push(place);
                            }
                        }
                    }
                }
            }
        } else if let Some(ValueKind::Materialize { move_outs, .. }) =
            self.checker.value_at(self.root.block, self.root.position, path).map(|value| &value.kind)
        {
            sources.extend(move_outs.iter().cloned());
        }
        for source in sources {
            if let Some((key, false)) = self.checker.place_key(&source) {
                places.update(&key, |states| if states & LIVE != 0 { (states & !LIVE) | TRANSFERRED } else { states });
            }
        }
    }

    /// Runs `ops[from..]` on `places`, splitting at each address comparison;
    /// every resulting path's states are pushed to `finished`.
    #[allow(clippy::too_many_arguments)]
    fn ops(
        &self,
        path: &[u32],
        ops: &[Operation],
        from: usize,
        placed: &[(Option<usize>, &OperandSite, bool)],
        fill: &Fill,
        mut places: Places,
        finished: &mut Vec<Places>,
        recipes: &mut Coverage<'_>,
    ) -> Result<(), Violation> {
        // The storage this path of the site has stored into.
        let mut stored = Vec::new();
        for (index, op) in ops.iter().enumerate().skip(from) {
            let here: Vec<&(Option<usize>, &OperandSite, bool)> =
                placed.iter().filter(|(at, _, _)| *at == Some(index)).collect();
            let replaced = here.iter().any(|(_, _, replaces)| *replaces);
            if let Operation::CompareAddresses { target, source } = op {
                if self.may_be_equal(path, target, source) {
                    // Equal addresses run nothing that follows, except that a
                    // save the rest would release repeats the value in place
                    // and is emptied instead.
                    let mut equal = places.clone();
                    for later in &ops[index + 1..] {
                        if let Operation::ReleaseSaved { slot, .. }
                        | Operation::Release { target: Target::Saved(slot), .. } = later
                        {
                            equal.set(&saved(path, *slot), MOVED);
                        }
                    }
                    finished.push(equal);
                }
                continue;
            }
            if !replaced {
                self.op(path, op, fill, &mut places, recipes, &mut stored)?;
            }
            for (_, conditional, _) in here {
                places = self.arms(conditional, places, recipes)?;
            }
        }
        finished.push(places);
        Ok(())
    }

    /// True when an address comparison's two sides may be the same storage:
    /// two distinct tracked places of the frame never are.
    fn may_be_equal(&self, path: &[u32], target: &Target, source: &Target) -> bool {
        match (self.checker.target_key(path, target), self.checker.target_key(path, source)) {
            (Some((one, false)), Some((two, false))) => one == two,
            _ => true,
        }
    }

    /// Applies one planned operation.
    fn op(
        &self,
        path: &[u32],
        op: &Operation,
        fill: &Fill,
        places: &mut Places,
        recipes: &mut Coverage<'_>,
        stored: &mut Vec<Key>,
    ) -> Result<(), Violation> {
        match op {
            Operation::Release { target, recipe } => {
                self.check_recipe(*recipe, target, path, recipes)?;
                if let Some((key, false)) = self.checker.target_key(path, target) {
                    if under_construction(stored, &key) {
                        places.set(&key, RELEASED);
                    } else {
                        self.release(&key, places)?;
                    }
                }
            }
            Operation::ReleaseSaved { slot, recipe } => {
                if !recipes.covers(*recipe) {
                    return Err(self.violation(Invariant::MissingDrop));
                }
                self.release(&saved(path, *slot), places)?;
            }
            Operation::Clear { target } => {
                if let Some((key, false)) = self.checker.target_key(path, target) {
                    places.set(&key, MOVED);
                }
            }
            Operation::SaveOld { slot, target } => {
                let old = match self.checker.target_key(path, target) {
                    // A field of a value the site is building holds nothing yet.
                    Some((key, false)) if under_construction(stored, &key) => {
                        places.set(&key, ZERO);
                        ZERO
                    }
                    Some((key, false)) => {
                        let old = places.whole(&key);
                        // The destination keeps a copy of the saved value until
                        // the store replaces it.
                        places.update(&key, |states| {
                            if states & (LIVE | TRANSFERRED | LENT) != 0 {
                                (states & !(LIVE | TRANSFERRED)) | LENT
                            } else {
                                states
                            }
                        });
                        old
                    }
                    _ => LIVE | ZERO,
                };
                places.set(&saved(path, *slot), old);
            }
            Operation::Stage { .. } | Operation::NoWork | Operation::CompareAddresses { .. } => {}
            // A store fills its storage whether or not the plan counts it as a
            // transfer: a value that owns nothing at this instance (`null`,
            // an untyped slot) leaves nothing to release.
            Operation::Store { target, .. } => self.store(path, target, fill, places, stored)?,
        }
        Ok(())
    }

    /// A store into `target`: it may not replace a live value.
    fn store(
        &self,
        path: &[u32],
        target: &Target,
        fill: &Fill,
        places: &mut Places,
        stored: &mut Vec<Key>,
    ) -> Result<(), Violation> {
        let Some((key, element)) = self.checker.target_key(path, target) else {
            return Ok(());
        };
        // A fixed array the site already stored into is filled element by
        // element (a literal into storage it cannot name by place).
        let part = self.checker.fixed_array_target(target) && stored.contains(&key);
        stored.push(key.clone());
        if element || part {
            // An element store fills part of the array.
            places.update(&key, |states| states | LIVE);
            return Ok(());
        }
        // An adopting fill's previous value went to its consumer.
        if !fill.adopting && !matches!(key.root, Root::Saved(..)) && places.whole(&key) & LIVE != 0 {
            return Err(self.violation(Invariant::LiveOverwrite));
        }
        let source = fill.source.as_ref().filter(|source| **source != key);
        let lent = match source.map(|source| places.whole(source)) {
            // A snapshot of a full place lends its value; the place keeps it.
            Some(states) if fill.adopting => states & (LIVE | LENT) != 0,
            // A copy of a value this body does not own is still that owner's.
            Some(states) => states & LENT != 0 && states & LIVE == 0,
            None => false,
        };
        if let (Some(source), false) = (source, fill.adopting) {
            // The value moved to the destination; the source holds its bits
            // until a move-out empties it.
            places.update(source, |states| if states & LIVE != 0 { (states & !LIVE) | TRANSFERRED } else { states });
        }
        places.set(&key, if lent { LENT } else { LIVE });
        Ok(())
    }

    /// A null-safe release of `key`: empty storage releases nothing, but the
    /// value of a source that was handed over and not emptied, or a copy of
    /// another owner's live value, is released a second time.
    pub(super) fn release(&self, key: &Key, places: &mut Places) -> Result<(), Violation> {
        let states = places.whole(key);
        if states & TRANSFERRED != 0 {
            return Err(self.violation(Invariant::MissingSourceEmptying));
        }
        if states & LENT != 0 {
            return Err(self.violation(Invariant::DoubleRelease));
        }
        places.set(key, RELEASED);
        Ok(())
    }

    /// Requires a release's recipe to cover its type and, for a tracked
    /// place, to be the recipe of the place's own type.
    fn check_recipe(
        &self,
        recipe: crate::ir::actions::RecipeId,
        target: &Target,
        path: &[u32],
        recipes: &mut Coverage<'_>,
    ) -> Result<(), Violation> {
        if !recipes.covers(recipe) {
            return Err(self.violation(Invariant::MissingDrop));
        }
        let ty = match target {
            Target::Place(place) if self.checker.place_key(place).is_some_and(|(_, element)| !element) => {
                Some(self.checker.slots.place_type(place))
            }
            Target::Temp(temp) => self.checker.body.temp_types().get(*temp as usize).cloned(),
            Target::Pointee(site) if site.position == Position::Terminator && site.path.is_empty() && path.is_empty() => {
                Some(self.checker.body.return_type().clone())
            }
            _ => None,
        };
        if let (Some(ty), Some(found)) = (ty, recipes.recipe(recipe)) {
            if !same_type(&ty, &found.ty) {
                return Err(self.violation(Invariant::MissingDrop));
            }
        }
        Ok(())
    }

    /// Runs the arms of an owned conditional, each on its own path.
    fn arms(&self, conditional: &OperandSite, places: Places, recipes: &mut Coverage<'_>) -> Result<Places, Violation> {
        let Some(plan) = self.checker.plan.conditional(conditional) else {
            return Ok(places);
        };
        let mut joined: Option<Places> = None;
        for arm in &plan.arms {
            let mut state = places.clone();
            // The planned work inside the arm whose nearest site lies outside
            // it runs first, on the arm's path.
            let inside: Vec<&OperandSite> = self
                .sites
                .iter()
                .copied()
                .filter(|site| site.path.starts_with(&arm.arm.path) && !self.owner_of(&site.path).starts_with(&arm.arm.path))
                .collect();
            for site in inside {
                state = self.maybe(&arm.arm.path, &site.path, state, recipes)?;
            }
            let nested: Vec<&OperandSite> = self
                .conditionals
                .iter()
                .copied()
                .filter(|nested| self.parent_arm(nested).is_some_and(|(parent, path)| parent == conditional && path == arm.arm.path))
                .collect();
            for result in self.arm(conditional, arm, &nested, state, recipes)? {
                match &mut joined {
                    Some(all) => {
                        all.join(&result);
                    }
                    None => joined = Some(result),
                }
            }
        }
        Ok(joined.unwrap_or(places))
    }

    /// Runs one arm's own work, with the conditionals nested in the arm where
    /// the arm stores what they store (or first); an arm that may name the
    /// destination ends on two paths.
    fn arm(
        &self,
        conditional: &OperandSite,
        arm: &ArmPlan,
        nested: &[&'c OperandSite],
        mut places: Places,
        recipes: &mut Coverage<'_>,
    ) -> Result<Vec<Places>, Violation> {
        let placed = self.place_arms(nested, &arm.operations);
        for (_, inner, _) in placed.iter().filter(|(at, _, _)| at.is_none()) {
            places = self.arms(inner, places, recipes)?;
        }
        // The save the arm may restore belongs to the site whose store the
        // arms replace.
        let owner = self.save_owner(conditional);
        let restore = |places: &mut Places, target: &Target| {
            if let Some((key, false)) = self.checker.target_key(&owner, target) {
                let old = places.get(&saved(&owner, 0));
                places.set(&key, old);
            }
            places.set(&saved(&owner, 0), MOVED);
        };
        let mut out = Vec::new();
        let mut stored = Vec::new();
        for (index, op) in arm.operations.iter().enumerate() {
            let here: Vec<&(Option<usize>, &OperandSite, bool)> =
                placed.iter().filter(|(at, _, _)| *at == Some(index)).collect();
            if here.iter().any(|(_, _, replaces)| *replaces) {
                for (_, inner, _) in here {
                    places = self.arms(inner, places, recipes)?;
                }
                continue;
            }
            match (arm.entry, op) {
                (ArmEntry::Restore, Operation::Store { target, .. }) => restore(&mut places, target),
                (ArmEntry::Restore, Operation::Clear { target: Target::Saved(0) }) => {}
                (ArmEntry::RestoreWhenSameAddress, Operation::CompareAddresses { target, source }) => {
                    if self.may_be_equal(&owner, target, source) {
                        let mut equal = places.clone();
                        restore(&mut equal, target);
                        out.push(equal);
                    }
                }
                (_, Operation::Clear { target: Target::Saved(slot) }) => places.set(&saved(&owner, *slot), MOVED),
                (_, op) => self.op(&owner, op, &Fill::default(), &mut places, recipes, &mut stored)?,
            }
            for (_, inner, _) in here {
                places = self.arms(inner, places, recipes)?;
            }
        }
        out.push(places);
        Ok(out)
    }

    /// The path of the site whose save slots a conditional's arms name.
    fn save_owner(&self, conditional: &OperandSite) -> Vec<u32> {
        if self.planned(&conditional.path) {
            return conditional.path.clone();
        }
        let mut current = conditional.clone();
        while let Some((parent, _)) = self.parent_arm(&current) {
            current = parent.clone();
        }
        if self.planned(&current.path) {
            current.path
        } else {
            self.owner_of(&current.path)
        }
    }
}
