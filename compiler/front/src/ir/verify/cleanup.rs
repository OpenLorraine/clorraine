//! Exits: scope cleanup, `defer` continuations, returns and pending results.
//!
//! The exits are the graph's own: every `ScopeExit` and `ScopeEnd` marker and
//! every normal exit the lowering recorded must have exactly one planned
//! cleanup. An exit's cleanup runs the drops its scope registers and the
//! `defer` blocks the path reached, in one strictly descending registration
//! order (CL-3). The drops are the graph's `Drop` registrations of the scope;
//! the reached blocks are derived from the registrations the path itself
//! passed, in the order it passed them. A missing, extra or reordered step, a
//! run the lowering recorded for a registration the path never reached, or a
//! deferred body entered or left other than through its activation is an
//! invalid continuation. A running `defer` body's normal tail resumes the
//! exit's remaining (older) steps; a jump out of the body abandons them. Once
//! the steps are done, every owner the scope is responsible for must be
//! empty, and when the function returns every owner of every scope must be,
//! with no reached `defer` left unrun.
//!
//! A value return stores its value into the pending result before the
//! return's cleanup runs. A later return (from a `defer` body that runs in
//! that cleanup) may replace a pending owned result only after releasing it.

use super::flow::{Checker, Continuation, Cursor, Frame};
use super::work::Work;
use super::sites::SiteRun;
use super::recipes::Coverage;
use super::state::{Key, Places, Root, LIVE};
use super::{Invariant, Violation};
use crate::ir::actions::{CleanupStep, Operation, SupersedeGate, Target};
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::origins;
use crate::ir::{BlockId, Terminator};

impl<'c> Checker<'c> {
    /// Runs exit `index`'s cleanup from step `from`. Returns the entry of a
    /// `defer` body to run next, with its continuation, or `None` once the
    /// exit is complete.
    pub(super) fn run_exit(
        &self,
        index: usize,
        from: usize,
        places: &mut Places,
        continuation: &mut Continuation,
        resume: Cursor,
        recipes: &mut Coverage<'_>,
    ) -> Result<Option<(Cursor, Continuation)>, Violation> {
        let exit = &self.plan.cleanups()[index];
        let position = self.point(exit.at.block, exit.at.index);
        if from == 0 {
            self.check_steps(index, continuation, &position)?;
        }
        for (step_index, step) in exit.steps.iter().enumerate().skip(from) {
            match step {
                CleanupStep::Drop(site) => {
                    let ops = self.plan.operations(site).unwrap_or_default();
                    let run = SiteRun::drop_site(self, site);
                    run.check_release(ops)?;
                    for op in ops {
                        run.drop_op(op, places, recipes)?;
                    }
                }
                CleanupStep::Defer { block, end, .. } => {
                    // The body runs once: it and every newer registration of
                    // the scope leave the reached set.
                    if let Some(at) = continuation
                        .reached
                        .iter()
                        .position(|reached| reached.scope == exit.scope && reached.entry == *block)
                    {
                        let mut kept = continuation.reached[..at].to_vec();
                        kept.extend(continuation.reached[at..].iter().filter(|reached| reached.scope != exit.scope).cloned());
                        continuation.reached = kept;
                    }
                    let mut inside = continuation.clone();
                    inside.frames.push(Frame {
                        exit: index,
                        next_step: step_index + 1,
                        range: (*block, *end),
                        resume,
                    });
                    return Ok(Some((Cursor::at(*block), inside)));
                }
            }
        }
        if let Some(owners) = self.obligations.get(&exit.scope) {
            for key in owners {
                if places.whole(key) & LIVE != 0 {
                    return Err(self.violation(Invariant::MissingDrop, position));
                }
            }
        }
        continuation.reached.retain(|reached| reached.scope != exit.scope);
        Ok(None)
    }

    /// Requires an exit to run exactly the drops its scope registers and the
    /// `defer` blocks of its scope that the path reached, in strictly
    /// descending registration order with the `defer` blocks newest first by
    /// the path's own order, and the lowering's recorded runs at the exit to
    /// name reached registrations.
    fn check_steps(&self, index: usize, continuation: &Continuation, position: &str) -> Result<(), Violation> {
        let exit = &self.plan.cleanups()[index];
        let invalid = || self.violation(Invariant::InvalidCleanupContinuation, position.to_owned());
        let reached: Vec<_> = continuation.reached.iter().filter(|reached| reached.scope == exit.scope).collect();
        // Every step's registration order, from the graph's own records.
        let mut orders = Vec::with_capacity(exit.steps.len());
        let mut dropped = std::collections::BTreeSet::new();
        for step in &exit.steps {
            let order = match step {
                CleanupStep::Drop(site) => match self.statement(site) {
                    Some(crate::ir::Statement::Drop { scope, order, .. }) if *scope == exit.scope => {
                        dropped.insert(*order);
                        *order
                    }
                    _ => return Err(invalid()),
                },
                CleanupStep::Defer { block, order, .. } => {
                    if !reached.iter().any(|reached| reached.entry == *block && reached.order == *order) {
                        return Err(invalid());
                    }
                    *order
                }
            };
            orders.push(order);
        }
        if orders.windows(2).any(|pair| pair[0] <= pair[1]) {
            return Err(invalid());
        }
        let registered = self.drop_orders.get(&exit.scope).cloned().unwrap_or_default();
        if registered.difference(&dropped).next().is_some() {
            return Err(self.violation(Invariant::MissingDrop, position.to_owned()));
        }
        if dropped.difference(&registered).next().is_some() {
            return Err(invalid());
        }
        let expected: Vec<BlockId> = reached.iter().rev().map(|reached| reached.entry).collect();
        let planned: Vec<BlockId> = exit
            .steps
            .iter()
            .filter_map(|step| match step {
                CleanupStep::Defer { block, .. } => Some(*block),
                CleanupStep::Drop(_) => None,
            })
            .collect();
        if expected != planned {
            return Err(invalid());
        }
        let end = self.exit_ends[index];
        for run in &origins::of(self.graph).defer_runs {
            let inside = run.scope == exit.scope
                && run.at.block == exit.at.block
                && run.at.index >= exit.at.index
                && run.at.index <= end;
            if inside && !reached.iter().any(|reached| reached.order == run.order) {
                return Err(invalid());
            }
        }
        Ok(())
    }

    /// Follows a jump. A deferred body is entered only through its
    /// activation, so a jump into a body from outside it is an invalid
    /// continuation; a jump out of a running body abandons the rest of the
    /// cleanup that runs it.
    pub(super) fn jump(
        &self,
        from: BlockId,
        target: BlockId,
        places: Places,
        mut continuation: Continuation,
        work: &mut Work,
    ) -> Result<(), Violation> {
        if let Some((entry, end)) = self.innermost_body(target) {
            if from < entry || from >= end {
                return Err(self.violation(Invariant::InvalidCleanupContinuation, format!("block {from} terminator")));
            }
        }
        while continuation.frames.last().is_some_and(|frame| target < frame.range.0 || target >= frame.range.1) {
            continuation.frames.pop();
        }
        work.add(Cursor::at(target), continuation, places);
        Ok(())
    }

    /// The blocks some path reaches, from the graph: from the entry, and
    /// inside each deferred body from the body's own entry.
    fn reachable(&self) -> std::collections::BTreeSet<BlockId> {
        let mut roots = vec![(self.graph.entry, None)];
        for defer in &self.defers {
            roots.push((defer.entry, Some((defer.entry, defer.end))));
        }
        let mut seen = std::collections::BTreeSet::new();
        for (root, range) in roots {
            let mut stack = vec![root];
            while let Some(id) = stack.pop() {
                if range.is_some_and(|(start, end)| id < start || id >= end) || !seen.insert(id) {
                    continue;
                }
                let Some(block) = self.graph.blocks.get(id) else {
                    continue;
                };
                match &block.terminator {
                    Terminator::Goto(target) => stack.push(*target),
                    Terminator::Branch { on_true, on_false, .. } => stack.extend([*on_true, *on_false]),
                    Terminator::Switch { arms, default, .. } => {
                        stack.extend(arms.iter().map(|(_, target)| *target));
                        stack.push(*default);
                    }
                    Terminator::Return { .. } | Terminator::Unreachable => {}
                }
            }
        }
        seen
    }

    /// Requires every exit the graph marks or the lowering recorded, in a
    /// block some path reaches, to have exactly one planned cleanup, and no
    /// planned cleanup to stand for an exit the graph does not have. A scope
    /// left without its cleanup keeps its owners (`missing drop`) or skips
    /// its `defer` blocks (`invalid cleanup continuation`).
    pub(super) fn check_exits(&self) -> Result<(), Violation> {
        let reached = self.reachable();
        // The emitter writes no block the plan calls unreached: a block the
        // graph reaches must not be one of them.
        if let Some(block) = reached.iter().find(|block| self.plan.unreached(**block)) {
            return Err(self.violation(Invariant::InvalidCleanupContinuation, self.point(*block, 0)));
        }
        let mut expected = std::collections::BTreeSet::new();
        for (block, data) in self.graph.blocks.iter().enumerate() {
            if !reached.contains(&block) {
                continue;
            }
            for (index, instr) in data.statements.iter().enumerate() {
                if let crate::ir::Statement::ScopeExit { scope } | crate::ir::Statement::ScopeEnd { scope } = instr.statement {
                    expected.insert((block, index + 1, scope));
                }
            }
        }
        for exit in &origins::of(self.graph).scope_exits {
            if reached.contains(&exit.at.block) {
                expected.insert((exit.at.block, exit.at.index, exit.scope));
            }
        }
        let planned: std::collections::BTreeSet<_> = self
            .plan
            .cleanups()
            .iter()
            .filter(|exit| reached.contains(&exit.at.block))
            .map(|exit| (exit.at.block, exit.at.index, exit.scope))
            .collect();
        if let Some((block, index, scope)) = expected.difference(&planned).next() {
            let owns = self.obligations.get(scope).is_some_and(|owners| !owners.is_empty());
            let invariant = if owns { Invariant::MissingDrop } else { Invariant::InvalidCleanupContinuation };
            return Err(self.violation(invariant, self.point(*block, *index)));
        }
        if let Some((block, index, _)) = planned.difference(&expected).next() {
            return Err(self.violation(Invariant::InvalidCleanupContinuation, self.point(*block, *index)));
        }
        Ok(())
    }

    /// Requires, where the function returns, every owner of every scope to
    /// be empty and every reached `defer` to have run.
    pub(super) fn check_path_end(&self, block: BlockId, places: &Places, continuation: &Continuation) -> Result<(), Violation> {
        let position = format!("block {block} terminator");
        for owners in self.obligations.values() {
            if owners.iter().any(|key| places.whole(key) & LIVE != 0) {
                return Err(self.violation(Invariant::MissingDrop, position));
            }
        }
        if !continuation.reached.is_empty() {
            return Err(self.violation(Invariant::InvalidCleanupContinuation, position));
        }
        Ok(())
    }

    /// The statement at a root site.
    fn statement(&self, site: &OperandSite) -> Option<&crate::ir::Statement> {
        let Position::Statement(index) = site.position else {
            return None;
        };
        self.graph.blocks.get(site.block)?.statements.get(index).map(|instr| &instr.statement)
    }

    /// The innermost deferred body holding `block`.
    fn innermost_body(&self, block: BlockId) -> Option<(BlockId, BlockId)> {
        self.defers
            .iter()
            .filter(|body| block >= body.entry && block < body.end)
            .map(|body| (body.entry, body.end))
            .min_by_key(|(entry, end)| end - entry)
    }

    /// The normal tail of a block: in a running `defer` body it resumes the
    /// exit that runs the body; anywhere else the path ends.
    pub(super) fn resume_frame(
        &self,
        block: BlockId,
        mut places: Places,
        mut continuation: Continuation,
        work: &mut Work,
        recipes: &mut Coverage<'_>,
    ) -> Result<(), Violation> {
        // A normal tail outside a running deferred body continues nowhere.
        let invalid = || self.violation(Invariant::InvalidCleanupContinuation, format!("block {block} terminator"));
        let Some(body) = self.innermost_body(block) else {
            return Err(invalid());
        };
        let Some(frame) = continuation.frames.pop() else {
            return Err(invalid());
        };
        if frame.range != body {
            return Err(self.violation(Invariant::InvalidCleanupContinuation, format!("block {block} terminator")));
        }
        match self.run_exit(frame.exit, frame.next_step, &mut places, &mut continuation, frame.resume.clone(), recipes)? {
            Some((entry, inside)) => work.add(entry, inside, places),
            None => work.add(frame.resume, continuation, places),
        }
        Ok(())
    }

    /// A return: its reads, the release of a superseded pending result, its
    /// planned work, and the store of its value into the result.
    pub(super) fn run_return(
        &self,
        block: BlockId,
        places: &mut Places,
        facts: &[(String, bool)],
        recipes: &mut Coverage<'_>,
    ) -> Result<(), Violation> {
        let Terminator::Return { value, .. } = &self.graph.blocks[block].terminator else {
            return Ok(());
        };
        let root = OperandSite { block, position: Position::Terminator, path: Vec::new() };
        let result = Key::root(Root::Result);
        let owned = super::recipes::owns(self.types, self.body.return_type());
        if value.is_some() && owned && self.supersedes(block, &root) {
            SiteRun::drop_site(self, &root).release(&result, places)?;
        }
        self.run_statement(block, Position::Terminator, places, facts, recipes)?;
        // The value is stored by the return's planned work, by its arms, or
        // here.
        let into_result =
            |op: &Operation| matches!(op, Operation::Store { target: Target::Pointee(site), .. } if *site == root);
        let stores = self.plan.operations(&root).unwrap_or_default().iter().any(into_result)
            || self.plan.conditional_sites().into_iter().any(|site| {
                site.block == block
                    && site.position == Position::Terminator
                    && self
                        .plan
                        .conditional(site)
                        .is_some_and(|conditional| conditional.arms.iter().flat_map(|arm| &arm.operations).any(into_result))
            });
        if value.is_some() && owned && !stores {
            if places.whole(&result) & LIVE != 0 {
                return Err(self.violation(Invariant::LiveOverwrite, Self::position(&root)));
            }
            places.set(&result, LIVE);
        }
        Ok(())
    }

    /// True when the value return at `root` releases the pending result
    /// before it stores its own: always, or once a return inside a `defer`
    /// body was written earlier, as the emitter writes the blocks.
    fn supersedes(&self, block: BlockId, root: &OperandSite) -> bool {
        let Some(continuation) = self.plan.result_continuation(root) else {
            return false;
        };
        match continuation.gate {
            SupersedeGate::Always => true,
            SupersedeGate::AfterDeferredStore => {
                self.innermost_body(block).is_some()
                    || self.plan.cleanups().iter().any(|exit| {
                        exit.at.block < block
                            && exit.steps.iter().any(|step| match step {
                                CleanupStep::Defer { block: entry, end, .. } => self.plan.sites().into_iter().any(|site| {
                                    site.block >= *entry
                                        && site.block < *end
                                        && site.position == Position::Terminator
                                        && site.path.is_empty()
                                        && self.plan.result_continuation(site).is_some()
                                }),
                                CleanupStep::Drop(_) => false,
                            })
                    })
            }
        }
    }
}

impl<'r, 'c> SiteRun<'r, 'c> {
    /// The work of a scope drop's registration site, run by an exit.
    pub(super) fn drop_site(checker: &'r Checker<'c>, site: &'r OperandSite) -> Self {
        Self::bare(checker, site)
    }

    /// Applies one of a scope drop's planned operations.
    pub(super) fn drop_op(&self, op: &Operation, places: &mut Places, recipes: &mut Coverage<'_>) -> Result<(), Violation> {
        self.apply(op, places, recipes)
    }
}
