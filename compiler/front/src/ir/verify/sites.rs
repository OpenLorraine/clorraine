//! The planned work of one statement or terminator, in evaluation order.
//!
//! The work nested in an operand runs before the site that holds it; a fill
//! on a guarded path (a `?:` arm or the right side of `&&`/`||`) runs on that
//! path only; an owned conditional's arms each run on their own path where
//! the site stores the chosen value; an address comparison continues on both
//! of its outcomes. Each operation then changes the possible states of the
//! storage it addresses, and a store, a release or a save that breaks an
//! ownership rule is reported at the statement.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::flow::Checker;
use super::ops::{saved, Fill, Step};
use super::recipes::{owns, Coverage};
use super::state::{Key, Places, LIVE, MOVED};
use super::{Invariant, Violation};
use crate::ast::BinaryOp;
use crate::ir::actions::{ArmEntry, ArmPlan, Operation, Target};
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::{Value, ValueKind};
use crate::types::Ty;

/// The planned work of one statement or terminator.
pub(super) struct SiteRun<'r, 'c> {
    pub(super) checker: &'r Checker<'c>,
    pub(super) root: &'r OperandSite,
    /// The planned sites of the statement, by path.
    sites: Vec<&'c OperandSite>,
    /// The owned conditionals of the statement.
    conditionals: Vec<&'c OperandSite>,
    /// The concrete type of each save slot's old value.
    pub(super) saved_types: RefCell<BTreeMap<Key, Ty>>,
    /// Each save slot of the statement with the storage whose old value it
    /// holds.
    pub(super) saved_targets: RefCell<Vec<(Key, Key)>>,
    /// The literals built in their own storage that have moved into their
    /// destination, by operand path: their storage is dead.
    pub(super) handed: RefCell<Vec<Vec<u32>>>,
}

impl<'r, 'c> SiteRun<'r, 'c> {
    pub(super) fn new(checker: &'r Checker<'c>, root: &'r OperandSite) -> Self {
        let key = (root.block, root.position);
        Self {
            checker,
            root,
            sites: checker.sites.get(&key).cloned().unwrap_or_default(),
            conditionals: checker.conditionals.get(&key).cloned().unwrap_or_default(),
            saved_types: RefCell::default(),
            saved_targets: RefCell::default(),
            handed: RefCell::default(),
        }
    }

    /// The work of a site with no nested work, such as a scope drop's
    /// registration.
    pub(super) fn bare(checker: &'r Checker<'c>, root: &'r OperandSite) -> Self {
        Self {
            checker,
            root,
            sites: Vec::new(),
            conditionals: Vec::new(),
            saved_types: RefCell::default(),
            saved_targets: RefCell::default(),
            handed: RefCell::default(),
        }
    }

    /// Applies one operation of the site itself.
    pub(super) fn apply(&self, op: &Operation, places: &mut Places, recipes: &mut Coverage<'_>) -> Result<(), Violation> {
        self.op(&[], Step { op, later: &[] }, &Fill::default(), places, recipes, &mut Vec::new())
    }

    /// The report position of the statement.
    fn position(&self) -> String {
        Checker::position(self.root)
    }

    pub(super) fn violation(&self, invariant: Invariant) -> Violation {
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
        let site = OperandSite { block: self.root.block, position: self.root.position, path: path.to_vec() };
        let ops = self.checker.plan.operations(&site).unwrap_or_default();
        let unwritten = self.unwritten(path);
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
        // The emitter writes nothing for this fill, whatever the plan says;
        // the work nested in it is still checked on its own.
        if unwritten {
            return Ok(places);
        }
        self.mark_transfers(path, &mut places);
        // Each conditional's arms run where the site stores the value they
        // store, or first when the site stores nothing they store.
        let placed = self.place_arms(&conditionals, ops);
        for (_, conditional, _) in placed.iter().filter(|(at, _, _)| at.is_none()) {
            places = self.arms(conditional, places, recipes)?;
        }
        let fill = self.fill(path);
        let mut finished = Vec::new();
        self.ops(path, ops, 0, &placed, &fill, places, &mut finished, recipes)?;
        let mut joined = finished.pop().unwrap_or_default();
        for other in &finished {
            joined.join(other);
        }
        // The graph fills an owned place here: the plan must store the value,
        // or it is lost.
        if let Some(filled) = self.graph_fill(path) {
            let into = |op: &Operation| {
                matches!(op, Operation::Store { target, .. }
                    if self.checker.target_key(path, target).is_some_and(|(key, _)| key == filled))
            };
            let armed = conditionals.iter().any(|conditional| {
                let owner = self.save_owner(conditional);
                self.checker.plan.conditional(conditional).is_some_and(|plan| {
                    plan.arms.iter().flat_map(|arm| &arm.operations).any(|op| {
                        matches!(op, Operation::Store { target, .. }
                            if self.checker.target_key(&owner, target).is_some_and(|(key, _)| key == filled))
                    })
                })
            });
            if !ops.iter().any(into) && !armed {
                return Err(self.violation(Invariant::MissingDrop));
            }
        }
        // The emitter writes every fill it reaches, one that owns nothing
        // included (the result of a call that consumes an owned argument):
        // the plan must store the value where the graph fills it, or the
        // evaluation and everything it consumes are lost (#330).
        if let Some(storage) = self.fill_storage(path) {
            if !ops.iter().any(|op| matches!(op, Operation::Store { target, .. } if *target == storage)) {
                return Err(self.violation(Invariant::MissingDrop));
            }
        }
        // Every owned source the graph transfers here is emptied by the
        // site's own work or by its arms.
        let mut all: Vec<&Operation> = ops.iter().collect();
        for conditional in &conditionals {
            if let Some(plan) = self.checker.plan.conditional(conditional) {
                all.extend(plan.arms.iter().flat_map(|arm| &arm.operations));
            }
        }
        self.check_emptying(path, &all)?;
        if path.is_empty() {
            self.check_release(ops)?;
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

    /// True when the fill at `path` is never written: a fill inside an arm of
    /// a discarded struct conditional that cannot store its arms in the
    /// discard's destination (an arm is an already filled temporary or reads
    /// an owning place), where the emitter evaluates each arm's guards only,
    /// or inside a discarded literal with no destination of its own, whose
    /// guards only run, and that the guard walk does not reach
    /// (`guard_unwritten_fills`: a fill outside any filled value, in a `?:`
    /// arm or the right side of a `&&` or `||`). This is derived from the
    /// graph alone, never from the plan's choice; every other fill is
    /// written and must plan its store.
    fn unwritten(&self, path: &[u32]) -> bool {
        let Position::Statement(index) = self.root.position else {
            return false;
        };
        let crate::ir::Statement::Discard { value } = &self.checker.graph.blocks[self.root.block].statements[index].statement else {
            return false;
        };
        let guards_only = match &value.kind {
            ValueKind::StructLit { fields, .. } => !self.literal_has_destination(fields),
            ValueKind::ArrayLit { .. } => true,
            _ => false,
        };
        if guards_only {
            return match path {
                [0, relative @ ..] => {
                    crate::ir::guard_unwritten_fills(value).iter().any(|skipped| skipped.as_slice() == relative)
                }
                _ => false,
            };
        }
        let ValueKind::Conditional { then_value, else_value, .. } = &value.kind else {
            return false;
        };
        let (arm, relative) = match path {
            [0, arm @ (1 | 2), relative @ ..] => (*arm, relative),
            _ => return false,
        };
        let value_arm = if arm == 1 { then_value } else { else_value };
        matches!(self.checker.slots.value_type(value).kind, crate::types::TyKind::Struct(..))
            && !(self.discard_arm_safe(then_value) && self.discard_arm_safe(else_value))
            && crate::ir::guard_unwritten_fills(value_arm).iter().any(|skipped| skipped.as_slice() == relative)
    }

    /// True when a discarded literal is built in a destination of its own: a
    /// field is a fixed array filled by a call or a conditional, or a nested
    /// literal or array element has one.
    fn literal_has_destination(&self, fields: &[(String, Value)]) -> bool {
        fields.iter().any(|(_, field)| {
            if self.checker.slots.value_type(field).is_fixed_array()
                && matches!(field.kind, ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } | ValueKind::Conditional { .. })
            {
                return true;
            }
            match &field.kind {
                ValueKind::StructLit { fields, .. } => self.literal_has_destination(fields),
                ValueKind::ArrayLit { elements, fill } => {
                    elements.iter().chain(fill.as_deref()).any(|element| self.element_has_destination(element))
                }
                _ => false,
            }
        })
    }

    /// True when an array-literal element, or an arm of a conditional one,
    /// is a literal that [`Self::literal_has_destination`].
    fn element_has_destination(&self, element: &Value) -> bool {
        match &element.kind {
            ValueKind::StructLit { fields, .. } => self.literal_has_destination(fields),
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.element_has_destination(then_value) || self.element_has_destination(else_value)
            }
            _ => false,
        }
    }

    /// True when a discarded struct conditional's arm can be stored in the
    /// discard's destination: it is fresh, not a filled temporary, and reads
    /// no owning place.
    fn discard_arm_safe(&self, arm: &Value) -> bool {
        match &arm.kind {
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.discard_arm_safe(then_value) && self.discard_arm_safe(else_value)
            }
            ValueKind::Materialize { .. } | ValueKind::Temp(_) => false,
            _ => !self.roots_at_owning_place(arm),
        }
    }

    /// True when a value reads an owning place, directly, through a
    /// projection or a dereference, or as a literal leaf.
    fn roots_at_owning_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) => owns(self.checker.types, &self.checker.slots.value_type(value)),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => self.roots_at_owning_place(base),
            ValueKind::Unary { op: crate::ast::UnaryOp::Deref, operand } => self.roots_at_owning_place(operand),
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.roots_at_owning_place(then_value) || self.roots_at_owning_place(else_value)
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.roots_at_owning_place(element))
                    || fill.as_deref().is_some_and(|fill| self.roots_at_owning_place(fill))
            }
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| self.roots_at_owning_place(field)),
            ValueKind::Cast { value, .. } => self.roots_at_owning_place(value),
            _ => false,
        }
    }

    /// Where each conditional's arms run among `ops`: at the store of what
    /// the arms store, replacing it, or at the first store, or (`None`)
    /// before the operations.
    fn place_arms(&self, conditionals: &[&'c OperandSite], ops: &[Operation]) -> Vec<(Option<usize>, &'c OperandSite, bool)> {
        let mut placed = Vec::new();
        for conditional in conditionals {
            let arm_store = self
                .checker
                .plan
                .conditional(conditional)
                .and_then(|plan| plan.arms.iter().find_map(|arm| arm.destination_store().cloned()));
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
        let whole_call = path.is_empty() && self.whole_call_modifies();
        for (index, op) in ops.iter().enumerate().skip(from) {
            let here: Vec<&(Option<usize>, &OperandSite, bool)> =
                placed.iter().filter(|(at, _, _)| *at == Some(index)).collect();
            let replaced = here.iter().any(|(_, _, replaces)| *replaces);
            // A whole call that may change the destination runs between the
            // save and the store: the save must be taken anew right before
            // the store, or it holds a value the destination no longer has.
            if let (true, false, Operation::Store { target, .. }) = (whole_call, replaced, op) {
                let saves = |op: &Operation| matches!(op, Operation::SaveOld { target: saved, .. } if saved == target);
                let refreshed = index >= 1 && saves(&ops[index - 1]) && ops[..index - 1].iter().any(saves);
                if !refreshed {
                    for earlier in &ops[..index] {
                        if let Operation::SaveOld { slot, target: saved_target } = earlier {
                            if saved_target == target {
                                self.stale_save(&saved(path, *slot), &mut places);
                            }
                        }
                    }
                }
            }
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
                let step = Step { op, later: &ops[index + 1..] };
                self.check_built(path, ops, &step)?;
                self.op(path, step, fill, &mut places, recipes, &mut stored)?;
            }
            for (_, conditional, _) in here {
                places = self.arms(conditional, places, recipes)?;
            }
        }
        finished.push(places);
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
            let nested: Vec<&OperandSite> = self
                .conditionals
                .iter()
                .copied()
                .filter(|nested| self.parent_arm(nested).is_some_and(|(parent, path)| parent == conditional && path == arm.arm.path))
                .collect();
            // The planned work inside the arm whose nearest site lies outside
            // it runs on the arm's path: first, or at its field's turn. Work
            // inside a nested conditional's arm runs with that arm instead.
            let in_nested_arm = |site: &OperandSite| {
                nested.iter().any(|nested| {
                    site.path.len() > nested.path.len()
                        && site.path.starts_with(&nested.path)
                        && matches!(site.path[nested.path.len()], 1 | 2)
                })
            };
            let inside: Vec<(Option<usize>, &OperandSite)> = self
                .sites
                .iter()
                .copied()
                .filter(|site| site.path.starts_with(&arm.arm.path) && !self.owner_of(&site.path).starts_with(&arm.arm.path))
                .filter(|site| !in_nested_arm(site))
                .map(|site| (arm.nested_work_position(self.checker.plan, site), site))
                .collect();
            for (_, site) in inside.iter().filter(|(position, _)| position.is_none()) {
                state = self.maybe(&arm.arm.path, &site.path, state, recipes)?;
            }
            for result in self.arm(conditional, arm, &nested, &inside, state, recipes)? {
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
    /// the arm stores what they store (or first) and the nested work placed
    /// at a field's turn before that field's first operation; an arm that
    /// may name the destination ends on two paths.
    fn arm(
        &self,
        conditional: &OperandSite,
        arm: &ArmPlan,
        nested: &[&'c OperandSite],
        inside: &[(Option<usize>, &'c OperandSite)],
        mut places: Places,
        recipes: &mut Coverage<'_>,
    ) -> Result<Vec<Places>, Violation> {
        let placed = self.place_arms(nested, &arm.operations);
        for (_, inner, _) in placed.iter().filter(|(at, _, _)| at.is_none()) {
            places = self.arms(inner, places, recipes)?;
        }
        // The save the arm may restore belongs to the site whose store the
        // arms replace; an arm that saves values of its own (a literal arm
        // stored field by field) numbers those saves in its own range.
        let owner = self.save_owner(conditional);
        // A save of the arm's destination takes the enclosing site's save
        // anew; it is not a save of the arm's own.
        let destination = arm.destination_store();
        let refreshes = |op: &Operation| matches!(op, Operation::SaveOld { target, .. } if Some(target) == destination);
        let own_saves = arm.operations.iter().any(|op| matches!(op, Operation::SaveOld { .. }) && !refreshes(op));
        let saves: &[u32] = if own_saves { &arm.arm.path } else { &owner };
        let restore = |places: &mut Places, target: &Target| {
            if let Some((key, false)) = self.checker.target_key(&owner, target) {
                let old = places.get(&saved(&owner, 0));
                places.set(&key, old);
            }
            places.set(&saved(&owner, 0), MOVED);
        };
        let fill = self.arm_fill(&arm.arm);
        // A literal arm built in its own storage moves into the destination
        // whole: the destination's fields take the built fields' states.
        let built = self.checker.built_key(&arm.arm).filter(|_| {
            arm.operations.iter().any(|op| {
                matches!(op, Operation::Store { target: Target::Pointee(site), .. }
                    if site.path.len() > arm.arm.path.len() && site.path.starts_with(&arm.arm.path))
            })
        });
        // An arm whose evaluation may change the assigned destination leaves
        // the save stale unless it takes the save anew before its store.
        let modifies = arm.entry == ArmEntry::Transfer && self.arm_modifies(conditional, arm);
        // A literal arm of an assigned conditional is built in its own
        // storage, whose store-only fields it must fill before moving in.
        let assigned_literal = arm.entry == ArmEntry::Transfer && self.assigned_literal(conditional, arm);
        let mut refreshed = false;
        let mut out = Vec::new();
        let mut stored = Vec::new();
        for (index, op) in arm.operations.iter().enumerate() {
            for (_, site) in inside.iter().filter(|(position, _)| *position == Some(index)) {
                places = self.maybe(&arm.arm.path, &site.path, places, recipes)?;
            }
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
                (_, Operation::Clear { target: Target::Saved(slot) }) => places.set(&saved(saves, *slot), MOVED),
                (_, Operation::SaveOld { slot, target }) if refreshes(op) => {
                    refreshed = true;
                    self.refresh_save(&owner, *slot, target, &mut places);
                }
                (_, op) => {
                    if let Operation::Clear { target } = op {
                        self.stale_saves(saves, target, &mut places);
                    }
                    if let Operation::Store { target, .. } = op {
                        if modifies && !refreshed && destination == Some(target) {
                            self.stale_save(&saved(&owner, 0), &mut places);
                        }
                        if assigned_literal && destination == Some(target) {
                            self.check_built_fields(arm, &arm.operations[..index])?;
                        }
                    }
                    let step = Step { op, later: &arm.operations[index + 1..] };
                    self.check_built(saves, &arm.operations, &step)?;
                    self.op(saves, step, &fill, &mut places, recipes, &mut stored)?;
                    if let (Some(built), Operation::Store { target, .. }) = (&built, op) {
                        if destination == Some(target) {
                            self.hand_over_built(saves, built, target, &mut places);
                        }
                    }
                }
            }
            for (_, inner, _) in here {
                places = self.arms(inner, places, recipes)?;
            }
        }
        let end = Some(arm.operations.len());
        for (_, site) in inside.iter().filter(|(position, _)| *position == end) {
            places = self.maybe(&arm.arm.path, &site.path, places, recipes)?;
        }
        // A save of the arm's own still holding a live old value was never
        // discharged.
        if own_saves {
            for op in &arm.operations {
                if let Operation::SaveOld { slot, .. } = op {
                    if out.iter().chain(std::iter::once(&places)).any(|state| state.get(&saved(saves, *slot)) & LIVE != 0) {
                        return Err(self.violation(Invariant::MissingDrop));
                    }
                }
            }
        }
        out.push(places);
        Ok(out)
    }

    /// True when the arm of a conditional stored whole by its statement (an
    /// assignment, or a store through the address of a named place) may
    /// change that statement's destination while it is evaluated.
    fn arm_modifies(&self, conditional: &OperandSite, arm: &ArmPlan) -> bool {
        let Some((place, value_path)) = self.checker.stored(conditional.block, conditional.position) else {
            return false;
        };
        conditional.path == value_path
            && self
                .checker
                .value_at(arm.arm.block, arm.arm.position, &arm.arm.path)
                .is_some_and(|value| self.checker.changes(value, &place))
    }

    /// True when the arm is a struct literal of a conditional stored whole
    /// by its statement, an assignment or a store through the address of a
    /// named place: the arm is built in its own storage.
    fn assigned_literal(&self, conditional: &OperandSite, arm: &ArmPlan) -> bool {
        self.checker
            .stored(conditional.block, conditional.position)
            .is_some_and(|(_, value_path)| conditional.path == value_path)
            && matches!(
                self.checker.value_at(arm.arm.block, arm.arm.position, &arm.arm.path).map(|value| &value.kind),
                Some(ValueKind::StructLit { .. })
            )
    }

    /// True when the statement stores a whole call that may change its
    /// destination while it is evaluated.
    fn whole_call_modifies(&self) -> bool {
        let Some((place, value_path)) = self.checker.stored(self.root.block, self.root.position) else {
            return false;
        };
        self.checker
            .value_at(self.root.block, self.root.position, &value_path)
            .is_some_and(|value| {
                matches!(value.kind, ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. })
                    && self.checker.changes(value, &place)
            })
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
