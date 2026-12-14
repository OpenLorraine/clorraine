//! Paths through one body: the work list, blocks and statement reads.
//!
//! A path is a cursor in a block plus a continuation: the `defer`
//! registrations it reached and the `defer` bodies an exit's cleanup is
//! running. Every (cursor, continuation) pair keeps the union of the place
//! states of the paths that reached it, and is walked again only when that
//! union grows, so a loop is followed until it adds nothing. A statement's
//! planned work is run by [`super::sites`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::recipes::{owns, Coverage};
use super::sites::{saved, SiteRun};
use super::state::{Key, Places, Root, LENT, LIVE, MOVED, TRANSFERRED};
use super::{Invariant, Violation};
use crate::ast::{Mode, UnaryOp};
use crate::ir::actions::{BodyPlan, Target};
use crate::ir::concrete::{statement_operands, terminator_operands, value_children, ConcreteBody, OperandSite, Position, Slots};
use crate::ir::origins::{self, Lifetime, Owner, Role};
use crate::ir::{BlockId, Function, Place, PlaceBase, Projection, ScopeId, Statement, Terminator, Value, ValueKind};
use crate::types::{Ty, TypeTable};

/// The most path steps one body may take before the walk stops. A body
/// whose place states cannot grow forever never comes near it; it only
/// guarantees that the compiler cannot hang on a malformed graph.
const STEP_LIMIT: usize = 4_000_000;

/// Where a path stands inside a block.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Cursor {
    pub(super) block: BlockId,
    pub(super) index: usize,
    /// How many of the exits that start at this point have completed.
    pub(super) exits_done: usize,
    /// True once the block's return has stored its value.
    pub(super) returned: bool,
}

impl Cursor {
    /// The start of a block.
    pub(super) fn at(block: BlockId) -> Self {
        Self { block, index: 0, exits_done: 0, returned: false }
    }
}

/// A `defer` registration the path reached.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Reached {
    pub(super) scope: ScopeId,
    /// The deferred body's entry block.
    pub(super) entry: BlockId,
    pub(super) order: u32,
}

/// A `defer` body an exit's cleanup is running.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Frame {
    /// The exit, by its index in the body's cleanups.
    pub(super) exit: usize,
    /// The cleanup step to run once the body's normal tail is reached.
    pub(super) next_step: usize,
    /// The body's block range.
    pub(super) range: (BlockId, BlockId),
    /// Where the path continues once the exit's cleanup is complete.
    pub(super) resume: Cursor,
}

/// What a path carries besides its place states.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Continuation {
    /// The registrations reached and not yet run, in the order reached.
    pub(super) reached: Vec<Reached>,
    /// The running `defer` bodies, innermost last.
    pub(super) frames: Vec<Frame>,
}

/// The pending paths of one body.
#[derive(Default)]
pub(super) struct Work {
    states: BTreeMap<(Cursor, Continuation), Places>,
    queue: VecDeque<(Cursor, Continuation)>,
    queued: BTreeSet<(Cursor, Continuation)>,
}

impl Work {
    /// Adds a path; it is walked again only when its states grew.
    pub(super) fn add(&mut self, cursor: Cursor, continuation: Continuation, places: Places) {
        let key = (cursor, continuation);
        let grew = match self.states.get_mut(&key) {
            Some(known) => known.join(&places),
            None => {
                self.states.insert(key.clone(), places);
                true
            }
        };
        if grew && self.queued.insert(key.clone()) {
            self.queue.push_back(key);
        }
    }

    fn next(&mut self) -> Option<(Cursor, Continuation, Places)> {
        let key = self.queue.pop_front()?;
        self.queued.remove(&key);
        let places = self.states.get(&key).cloned().unwrap_or_default();
        Some((key.0, key.1, places))
    }
}

/// A `defer` registration statement of the body.
pub(super) struct DeferBody {
    pub(super) entry: BlockId,
    pub(super) end: BlockId,
}

/// The checker of one concrete body.
pub(super) struct Checker<'c> {
    pub(super) label: String,
    pub(super) graph: &'c Function,
    pub(super) body: &'c ConcreteBody,
    pub(super) plan: &'c BodyPlan,
    pub(super) slots: Slots<'c, 'c>,
    pub(super) types: &'c TypeTable,
    /// The planned sites of each statement and terminator.
    pub(super) sites: BTreeMap<(BlockId, Position), Vec<&'c OperandSite>>,
    /// The owned conditionals of each statement and terminator.
    pub(super) conditionals: BTreeMap<(BlockId, Position), Vec<&'c OperandSite>>,
    /// The exits that start at each point, in the plan's order.
    pub(super) exits_at: BTreeMap<(BlockId, usize), Vec<usize>>,
    /// Where each exit's cleanup range ends in its block.
    pub(super) exit_ends: Vec<usize>,
    /// The first statement of each block's return edge: the trailing scope
    /// exits and drops a return runs after storing its value.
    trailing: Vec<usize>,
    /// Every deferred body.
    pub(super) defers: Vec<DeferBody>,
    /// The owners each scope's exit must have released.
    pub(super) obligations: BTreeMap<ScopeId, Vec<Key>>,
    /// The owners a statement's drain releases, by the point right after the
    /// drain's releases, with the drain's own point.
    drained: BTreeMap<(BlockId, usize), Vec<(usize, Key)>>,
    /// The places at the entry.
    initial: Places,
}

impl<'c> Checker<'c> {
    /// Prepares the checker of one body.
    pub(super) fn new(
        label: String,
        graph: &'c Function,
        body: &'c ConcreteBody,
        plan: &'c BodyPlan,
        slots: Slots<'c, 'c>,
        types: &'c TypeTable,
    ) -> Self {
        let mut sites: BTreeMap<(BlockId, Position), Vec<&OperandSite>> = BTreeMap::new();
        for site in plan.sites() {
            if !plan.is_drop(site) {
                sites.entry((site.block, site.position)).or_default().push(site);
            }
        }
        let mut conditionals: BTreeMap<(BlockId, Position), Vec<&OperandSite>> = BTreeMap::new();
        for site in plan.conditional_sites() {
            conditionals.entry((site.block, site.position)).or_default().push(site);
        }
        let mut exits_at: BTreeMap<(BlockId, usize), Vec<usize>> = BTreeMap::new();
        let mut exit_ends = Vec::new();
        let cleanups = plan.cleanups();
        for (index, exit) in cleanups.iter().enumerate() {
            exits_at.entry((exit.at.block, exit.at.index)).or_default().push(index);
            let statements = graph.blocks.get(exit.at.block).map(|block| block.statements.as_slice()).unwrap_or_default();
            let mut end = statements.len();
            for (at, instr) in statements.iter().enumerate().skip(exit.at.index) {
                if matches!(instr.statement, Statement::ScopeExit { .. } | Statement::ScopeEnd { .. }) {
                    end = at;
                    break;
                }
            }
            if let Some(next) = cleanups.get(index + 1) {
                if next.at.block == exit.at.block && next.at.index > exit.at.index {
                    end = end.min(next.at.index);
                }
            }
            exit_ends.push(end);
        }
        let trailing = graph
            .blocks
            .iter()
            .map(|block| {
                let mut start = block.statements.len();
                if matches!(block.terminator, Terminator::Return { .. }) {
                    while start > 0
                        && matches!(
                            block.statements[start - 1].statement,
                            Statement::ScopeExit { .. } | Statement::Drop { .. } | Statement::Nop
                        )
                    {
                        start -= 1;
                    }
                }
                start
            })
            .collect();
        let mut defers = Vec::new();
        for block in &graph.blocks {
            for instr in &block.statements {
                if let Statement::Defer { block, end, .. } = &instr.statement {
                    defers.push(DeferBody { entry: *block, end: *end });
                }
            }
        }
        let mut checker = Self {
            label,
            graph,
            body,
            plan,
            slots,
            types,
            sites,
            conditionals,
            exits_at,
            exit_ends,
            trailing,
            defers,
            obligations: BTreeMap::new(),
            drained: BTreeMap::new(),
            initial: Places::default(),
        };
        checker.derive_owners();
        checker.derive_drains();
        checker
    }

    /// The owners each normal statement end releases, from the lowering's
    /// drain records: they must be empty once the drain's releases ran.
    fn derive_drains(&mut self) {
        for drain in &origins::of(self.graph).drains {
            if drain.kind != origins::DrainKind::StatementEnd {
                continue;
            }
            let Some(block) = self.graph.blocks.get(drain.at.block) else {
                continue;
            };
            let mut end = drain.at.index;
            while matches!(block.statements.get(end).map(|instr| &instr.statement), Some(Statement::ReleaseTemp(_))) {
                end += 1;
            }
            for release in &drain.releases {
                if let Some((key, false)) = self.place_key(&release.place()) {
                    self.drained.entry((drain.at.block, end)).or_default().push((drain.at.index, key));
                }
            }
        }
    }

    /// Derives the entry states of the parameters and the owners each scope
    /// must release, from the lowering's registrations, lifetime changes and
    /// the declared parameter modes, at this body's concrete types.
    fn derive_owners(&mut self) {
        let records = origins::of(self.graph);
        for (index, param) in self.graph.params.iter().enumerate() {
            let ty = self.body.param_types().get(index).cloned().unwrap_or_else(Ty::unknown);
            if !owns(self.types, &ty) {
                continue;
            }
            let owner = records.registrations.iter().any(|registration| {
                registration.owns
                    && registration.owner == Owner::Binding(param.name.clone())
                    && matches!(registration.role, Role::Parameter | Role::OutSlot)
            });
            // A taken owner and a writable lend hold a live value; a read-only
            // lend holds the caller's value, which this body never releases.
            let states = if owner || param.mode == Mode::Borrow { LIVE } else { LENT };
            self.initial.set(&Key::root(Root::Param(param.name.clone())), states);
        }
        for registration in &records.registrations {
            if !registration.owns {
                continue;
            }
            let Some((key, ty)) = self.owner_key(&registration.owner) else {
                continue;
            };
            if !owns(self.types, &ty) {
                continue;
            }
            let scope = records
                .lifetimes
                .iter()
                .rev()
                .find(|change| change.owner == registration.owner)
                .and_then(|change| match change.lifetime {
                    Lifetime::Scope(scope) => Some(scope),
                    Lifetime::Statement => None,
                })
                .unwrap_or(registration.scope);
            let owners = self.obligations.entry(scope).or_default();
            if !owners.contains(&key) {
                owners.push(key);
            }
        }
    }

    /// The tracked place of an owner and its concrete type.
    fn owner_key(&self, owner: &Owner) -> Option<(Key, Ty)> {
        match owner {
            Owner::Binding(name) => {
                if let Some(index) = self.graph.params.iter().position(|param| &param.name == name) {
                    return Some((Key::root(Root::Param(name.clone())), self.body.param_types().get(index)?.clone()));
                }
                let index = self.graph.locals.iter().position(|local| &local.name == name)?;
                Some((Key::root(Root::Local(name.clone())), self.body.local_types().get(index)?.clone()))
            }
            Owner::Temp(temp) => Some((Key::root(Root::Temp(*temp)), self.body.temp_types().get(*temp as usize)?.clone())),
        }
    }

    /// Walks every path of the body from its entry.
    pub(super) fn run(&self, recipes: &mut Coverage<'_>) -> Result<(), Violation> {
        let mut work = Work::default();
        work.add(Cursor::at(self.graph.entry), Continuation::default(), self.initial.clone());
        let mut steps = 0usize;
        while let Some((cursor, continuation, places)) = work.next() {
            steps += 1;
            if steps > STEP_LIMIT {
                break;
            }
            self.walk(cursor, continuation, places, &mut work, recipes)?;
        }
        Ok(())
    }

    /// A violation at a position of this body.
    pub(super) fn violation(&self, invariant: Invariant, position: String) -> Violation {
        Violation { invariant, function: self.label.clone(), position }
    }

    /// The report spelling of a statement or terminator.
    pub(super) fn position(site: &OperandSite) -> String {
        match site.position {
            Position::Statement(index) => format!("block {} statement {index}", site.block),
            Position::Terminator => format!("block {} terminator", site.block),
        }
    }

    /// The report spelling of a program point: its statement, or the
    /// terminator when the point is past the last statement.
    pub(super) fn point(&self, block: BlockId, index: usize) -> String {
        let len = self.graph.blocks.get(block).map_or(0, |data| data.statements.len());
        if index < len {
            format!("block {block} statement {index}")
        } else {
            format!("block {block} terminator")
        }
    }

    /// Walks one path from `cursor` until it ends, branches or enters a
    /// `defer` body.
    fn walk(
        &self,
        mut cursor: Cursor,
        mut continuation: Continuation,
        mut places: Places,
        work: &mut Work,
        recipes: &mut Coverage<'_>,
    ) -> Result<(), Violation> {
        loop {
            let block = &self.graph.blocks[cursor.block];
            if cursor.exits_done == 0 {
                for (at, key) in self.drained.get(&(cursor.block, cursor.index)).map(Vec::as_slice).unwrap_or_default() {
                    if places.whole(key) & LIVE != 0 {
                        return Err(self.violation(Invariant::MissingDrop, self.point(cursor.block, *at)));
                    }
                }
            }
            let exits = self.exits_at.get(&(cursor.block, cursor.index)).map(Vec::as_slice).unwrap_or_default();
            while cursor.exits_done < exits.len() {
                let resume = Cursor { exits_done: cursor.exits_done + 1, ..cursor.clone() };
                match self.run_exit(exits[cursor.exits_done], 0, &mut places, &mut continuation, resume, recipes)? {
                    None => cursor.exits_done += 1,
                    Some((entry, inside)) => {
                        work.add(entry, inside, places);
                        return Ok(());
                    }
                }
            }
            let returning = matches!(block.terminator, Terminator::Return { .. });
            if returning && !cursor.returned && cursor.index == self.trailing[cursor.block] {
                self.run_return(cursor.block, &mut places, recipes)?;
                cursor.returned = true;
            }
            if cursor.index < block.statements.len() {
                match &block.statements[cursor.index].statement {
                    Statement::Drop { .. }
                    | Statement::ScopeEnd { .. }
                    | Statement::ScopeExit { .. }
                    | Statement::Borrow { .. }
                    | Statement::Nop => {}
                    Statement::Defer { block: entry, scope, order, .. } => {
                        // Reaching a registration again re-enters its scope.
                        continuation.reached.retain(|reached| reached.entry != *entry);
                        continuation.reached.push(Reached { scope: *scope, entry: *entry, order: *order });
                    }
                    // `panic` leaves without the cleanup ladder: the path ends.
                    Statement::Call { callee, receiver: None, .. } if callee == "panic" => return Ok(()),
                    _ => self.run_statement(cursor.block, Position::Statement(cursor.index), &mut places, recipes)?,
                }
                cursor.index += 1;
                cursor.exits_done = 0;
                continue;
            }
            if cursor.returned {
                return Ok(());
            }
            match &block.terminator {
                Terminator::Goto(target) => self.jump(cursor.block, *target, places, continuation, work)?,
                Terminator::Branch { on_true, on_false, .. } => {
                    self.run_statement(cursor.block, Position::Terminator, &mut places, recipes)?;
                    self.jump(cursor.block, *on_true, places.clone(), continuation.clone(), work)?;
                    self.jump(cursor.block, *on_false, places, continuation, work)?;
                }
                Terminator::Switch { arms, default, .. } => {
                    self.run_statement(cursor.block, Position::Terminator, &mut places, recipes)?;
                    for (_, target) in arms {
                        self.jump(cursor.block, *target, places.clone(), continuation.clone(), work)?;
                    }
                    self.jump(cursor.block, *default, places, continuation, work)?;
                }
                Terminator::Unreachable => self.resume_frame(cursor.block, places, continuation, work, recipes)?,
                Terminator::Return { .. } => {}
            }
            return Ok(());
        }
    }

    /// Runs one statement, or a branch's or switch's operands: its reads,
    /// then its planned work.
    pub(super) fn run_statement(
        &self,
        block: BlockId,
        position: Position,
        places: &mut Places,
        recipes: &mut Coverage<'_>,
    ) -> Result<(), Violation> {
        let root = OperandSite { block, position, path: Vec::new() };
        self.check_reads(&root, places)?;
        let run = SiteRun::new(self, &root);
        *places = run.site(&[], std::mem::take(places), recipes)?;
        places.forget_saves();
        Ok(())
    }

    /// The root operands of a statement or terminator.
    pub(super) fn roots(&self, block: BlockId, position: Position) -> Vec<&'c Value> {
        let data = &self.graph.blocks[block];
        match position {
            Position::Statement(index) => statement_operands(&data.statements[index].statement),
            Position::Terminator => terminator_operands(&data.terminator),
        }
    }

    /// The operand at `path` below a statement or terminator.
    pub(super) fn value_at(&self, block: BlockId, position: Position, path: &[u32]) -> Option<&'c Value> {
        let (first, rest) = path.split_first()?;
        let mut value = *self.roots(block, position).get(*first as usize)?;
        for step in rest {
            value = *value_children(value).get(*step as usize)?;
        }
        Some(value)
    }

    /// Requires every owned place a statement reads to hold a value: a read
    /// of a place whose value moved out, before anything fills it again, is
    /// a read after move. A nullable place reads its emptied state as `null`,
    /// and the address of a place is not a read.
    fn check_reads(&self, root: &OperandSite, places: &Places) -> Result<(), Violation> {
        let data = &self.graph.blocks[root.block];
        let mut read = Vec::new();
        match root.position {
            Position::Statement(index) => match &data.statements[index].statement {
                Statement::Move { source, .. } => read.push(source.clone()),
                Statement::Borrow { .. } | Statement::MoveOut { .. } => return Ok(()),
                statement => {
                    for value in statement_operands(statement) {
                        reads(value, &mut read);
                    }
                }
            },
            Position::Terminator => {
                for value in terminator_operands(&data.terminator) {
                    reads(value, &mut read);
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
            let states = places.get(&key);
            if states & (MOVED | TRANSFERRED) != 0 && states & (LIVE | LENT) == 0 {
                return Err(self.violation(Invariant::ReadAfterMove, Self::position(root)));
            }
        }
        Ok(())
    }

    /// The tracked place a graph place names, and whether it is reached
    /// through an array element (then the key is the array holding it).
    /// Only owned storage of the body's own frame is tracked.
    pub(super) fn place_key(&self, place: &Place) -> Option<(Key, bool)> {
        let root = match &place.base {
            PlaceBase::Local(name) => Root::Local(name.clone()),
            PlaceBase::Param(name) => Root::Param(name.clone()),
            PlaceBase::Temp(temp) => Root::Temp(*temp),
            PlaceBase::Global(_) | PlaceBase::EnvField { .. } | PlaceBase::DerefTemp { .. } => return None,
        };
        let mut fields = Vec::new();
        let mut prefix = Place { base: place.base.clone(), projections: Vec::new(), ty: Ty::unknown() };
        for projection in &place.projections {
            match projection {
                Projection::Field(name) => {
                    fields.push(name.clone());
                    prefix.projections.push(projection.clone());
                }
                Projection::Element(_) | Projection::ElementTemp(_) => {
                    let ty = self.slots.place_type(&prefix);
                    return owns(self.types, &ty).then_some((Key { root, fields }, true));
                }
            }
        }
        let ty = self.slots.place_type(place);
        owns(self.types, &ty).then_some((Key { root, fields }, false))
    }

    /// The storage an operation addresses, when it is tracked.
    pub(super) fn target_key(&self, path: &[u32], target: &Target) -> Option<(Key, bool)> {
        match target {
            Target::Place(place) => self.place_key(place),
            Target::Temp(temp) => {
                let ty = self.body.temp_types().get(*temp as usize)?;
                owns(self.types, ty).then(|| (Key::root(Root::Temp(*temp)), false))
            }
            Target::Saved(slot) => Some((saved(path, *slot), false)),
            Target::Pointee(site) => {
                if site.position == Position::Terminator && site.path.is_empty() {
                    return owns(self.types, self.body.return_type()).then(|| (Key::root(Root::Result), false));
                }
                let value = self.value_at(site.block, site.position, &site.path)?;
                let ValueKind::Unary { op: UnaryOp::AddressOf, operand } = &value.kind else {
                    return None;
                };
                self.place_key(&projected_place(operand)?)
            }
        }
    }
}

/// The places a value reads, outside the operand of an address-of.
pub(super) fn reads(value: &Value, out: &mut Vec<Place>) {
    match &value.kind {
        ValueKind::Place(place) => out.push(place.clone()),
        ValueKind::Unary { op: UnaryOp::AddressOf, operand } => {
            // The address names the place without reading it; only its
            // run-time indexes are read.
            if projected_place(operand).is_none() {
                reads(operand, out);
            }
        }
        ValueKind::Member { .. } | ValueKind::Index { .. } => match projected_place(value) {
            Some(place) => out.push(place),
            None => {
                for child in value_children(value) {
                    reads(child, out);
                }
            }
        },
        _ => {
            for child in value_children(value) {
                reads(child, out);
            }
        }
    }
}

/// The place a member and element chain over a place names.
pub(super) fn projected_place(value: &Value) -> Option<Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place.clone()),
        ValueKind::Temp(temp)
        | ValueKind::Materialize {
            temp: Some(temp),
            destination: None,
            ..
        } => Some(Place { base: PlaceBase::Temp(*temp), projections: Vec::new(), ty: value.ty.clone() }),
        ValueKind::Materialize { destination: Some(place), .. } => Some(place.clone()),
        ValueKind::Member { base, name } => {
            let mut place = projected_place(base)?;
            place.projections.push(Projection::Field(name.clone()));
            place.ty = value.ty.clone();
            Some(place)
        }
        ValueKind::Index { base, index } => {
            let projection = match index.kind {
                ValueKind::Int(constant) => Projection::Element(usize::try_from(constant).ok()),
                ValueKind::Temp(temp) => Projection::ElementTemp(temp),
                _ => Projection::Element(None),
            };
            let mut place = projected_place(base)?;
            place.projections.push(projection);
            place.ty = value.ty.clone();
            Some(place)
        }
        _ => None,
    }
}
