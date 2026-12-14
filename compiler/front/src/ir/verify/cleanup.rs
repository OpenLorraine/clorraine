//! Exits: scope cleanup, `defer` continuations, returns and pending results.
//!
//! An exit's cleanup runs the drops its scope registers and the `defer`
//! blocks the path reached, newest first. The reached blocks are derived from
//! the registrations the path itself passed, in the order it passed them, and
//! compared with the planned steps: a missing, extra or reordered block, a
//! run the lowering recorded for a registration the path never reached, or a
//! deferred body entered other than through its activation is an invalid
//! continuation. A running `defer` body's normal tail resumes the exit's
//! remaining (older) steps; a jump out of the body abandons them. Once the
//! steps are done, every owner the scope is responsible for must be empty.
//!
//! A value return stores its value into the pending result before the
//! return's cleanup runs. A later return (from a `defer` body that runs in
//! that cleanup) may replace a pending owned result only after releasing it.

use super::flow::{Checker, Continuation, Cursor, Frame, Work};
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
            self.check_defers(index, continuation, &position)?;
        }
        for (step_index, step) in exit.steps.iter().enumerate().skip(from) {
            match step {
                CleanupStep::Drop(site) => {
                    let ops = self.plan.operations(site).unwrap_or_default();
                    let run = SiteRun::drop_site(self, site);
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

    /// Requires an exit to run exactly the `defer` blocks of its scope that
    /// the path reached, newest first, and the lowering's recorded runs at
    /// the exit to name reached registrations.
    fn check_defers(&self, index: usize, continuation: &Continuation, position: &str) -> Result<(), Violation> {
        let exit = &self.plan.cleanups()[index];
        let invalid = || self.violation(Invariant::InvalidCleanupContinuation, position.to_owned());
        let reached: Vec<_> = continuation.reached.iter().filter(|reached| reached.scope == exit.scope).collect();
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
        let Some(body) = self.innermost_body(block) else {
            return Ok(());
        };
        let Some(frame) = continuation.frames.pop() else {
            return Ok(());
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
    pub(super) fn run_return(&self, block: BlockId, places: &mut Places, recipes: &mut Coverage<'_>) -> Result<(), Violation> {
        let Terminator::Return { value, .. } = &self.graph.blocks[block].terminator else {
            return Ok(());
        };
        let root = OperandSite { block, position: Position::Terminator, path: Vec::new() };
        let result = Key::root(Root::Result);
        let owned = super::recipes::owns(self.types, self.body.return_type());
        if value.is_some() && owned && self.supersedes(block, &root) {
            SiteRun::drop_site(self, &root).release(&result, places)?;
        }
        self.run_statement(block, Position::Terminator, places, recipes)?;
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
