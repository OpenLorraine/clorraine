//! Cleanup collection, the ladder, and the block walk.
//!
//! A scope that owns a droppable value or registers a `defer` gets one cleanup
//! entry. The entries of a scope run in one reverse registration order, so the
//! last registered drop or `defer` runs first and the two kinds interleave
//! exactly as the checker registered them. A scope outside a loop takes a rung
//! of the function-end ladder only when an early edge actually leaves it; every
//! other scope runs its cleanup inline. Each exit's planned cleanup lists the
//! drops and `defer` blocks its path runs, in order, and each scope drop's
//! plan says whether it releases. The block walk that decides which cleanup
//! an edge carries lives here; the return terminators live in [`returns`].

use std::collections::BTreeSet;

use clc_front::backend::ir::{self, BlockId, Place, Statement, Terminator};

use super::control::FlowContext;
use super::{CleanupFrame, Emitter};

mod returns;


/// One cleanup entry of a scope, in registration order.
#[derive(Clone)]
pub(crate) enum Action {
    /// Drop a place through its type's deleter, as the scope drop at the
    /// site planned it.
    Drop(Place, ir::OperandSite),
    /// Run a deferred block's statements: the body's root block and one past
    /// its last block.
    Defer(BlockId, BlockId),
}

impl<'a> Emitter<'a> {
    // -- cleanup collection ---------------------------------------------------

    /// Collects the cleanup actions and ladder rungs of one body.
    ///
    /// Every scope that owns a `drop` or a `defer` runs that cleanup inline at
    /// its `ScopeEnd` on the normal fall-through path. A scope also takes a
    /// ladder rung only when an early edge actually leaves it, which is the
    /// `ScopeExit` markers a `return`, `break`, or `continue` emits. A scope
    /// that is never left early therefore gets no label, so the emitted C has
    /// no unused label.
    pub(super) fn collect_cleanup(&mut self, function: &'a ir::Function) {
        for block in &function.blocks {
            for (index, instr) in block.statements.iter().enumerate() {
                match &instr.statement {
                    Statement::Drop { place, scope, order } => {
                        let site = ir::OperandSite { block: block.id, position: ir::Position::Statement(index), path: Vec::new() };
                        self.push_action(*scope, *order, Action::Drop(place.clone(), site));
                    }
                    Statement::Defer {
                        block: root,
                        scope,
                        order,
                        end,
                    } => {
                        self.push_action(*scope, *order, Action::Defer(*root, *end));
                    }
                    _ => {}
                }
            }
        }

        let reachable = reachable_blocks(function);
        let mut edge_scopes: BTreeSet<usize> = BTreeSet::new();
        for block in &function.blocks {
            if !reachable.contains(&block.id) {
                continue;
            }
            for instr in &block.statements {
                if let Statement::ScopeExit { scope } = &instr.statement {
                    edge_scopes.insert(*scope);
                }
            }
        }

        let mut rungs: Vec<usize> = self
            .scope_actions
            .iter()
            .filter(|(scope, actions)| {
                !actions.is_empty()
                    && !function.scopes[**scope].in_loop
                    && edge_scopes.contains(scope)
                    && !defer_region_has_out_edge(function, actions)
            })
            .map(|(scope, _)| *scope)
            .collect();
        rungs.sort_by(|left, right| {
            scope_depth(function, *right)
                .cmp(&scope_depth(function, *left))
                .then(left.cmp(right))
        });
        for (index, scope) in rungs.iter().enumerate() {
            self.labels.insert(*scope, index + 1);
        }
        self.rungs = rungs;
    }

    /// Records a cleanup action for a scope, skipping an exact duplicate.
    ///
    /// The list is kept sorted by registration order, so running it backwards
    /// interleaves a scope's drops and `defer` entries exactly as the checker
    /// registered them.
    fn push_action(&mut self, scope: usize, order: u32, action: Action) {
        let actions = self.scope_actions.entry(scope).or_default();
        let duplicate = actions.iter().any(|(_, known)| match (known, &action) {
            (Action::Drop(a, _), Action::Drop(b, _)) => a == b,
            (Action::Defer(a, _), Action::Defer(b, _)) => a == b,
            _ => false,
        });
        if !duplicate {
            actions.push((order, action));
            actions.sort_by_key(|(order, _)| *order);
        }
    }

    /// True when a scope's cleanup runs inline rather than from the ladder.
    fn scope_is_inline(&self, function: &'a ir::Function, scope: usize) -> bool {
        function.scopes[scope].in_loop || !self.labels.contains_key(&scope)
    }

    // -- block emission -------------------------------------------------------

    /// Emits one block's statements and returns the ladder entry for its exit.
    ///
    /// A `return` in the block jumps to the label of the innermost scope it
    /// leaves, so the returned value is that scope's ladder number when the
    /// block leaves through a non-inline scope. `jump_out` is true when the
    /// block's edge is a `break` or `continue`, which cannot use the ladder
    /// (the ladder returns), so their cleanup runs inline before the jump. The
    /// caller emits the block's terminator, because the structured emitter
    /// turns most terminators into C control flow rather than a `goto`.
    ///
    /// A value return also returns the inline cleanup it deferred: the
    /// terminator stores the value before that cleanup releases the storage the
    /// value reads.
    pub(super) fn emit_block_body(
        &mut self,
        function: &'a ir::Function,
        id: BlockId,
        jump_out: bool,
        ctx: FlowContext,
    ) -> (Option<usize>, Vec<usize>) {
        let block = &function.blocks[id];
        // A value return reads the storage its inline cleanup releases, so the
        // inline cleanup is deferred to the terminator, which stores the value
        // first. A void return has no value to read and runs it in place.
        let value_return = matches!(
            &block.terminator,
            Terminator::Return { value: Some(_), .. }
        );
        let mut pending_scope: Option<usize> = None;
        let mut inlined_edge: BTreeSet<usize> = BTreeSet::new();
        let mut edge_scopes: Vec<usize> = Vec::new();
        let mut deferred_inline: Vec<usize> = Vec::new();
        let mut edge_markers: Vec<(usize, usize)> = Vec::new();
        for (index, instr) in block.statements.iter().enumerate() {
            match &instr.statement {
                Statement::ScopeEnd { scope } => {
                    pending_scope = Some(*scope);
                    // Cleanup runs at the closing brace on the normal
                    // fall-through path, so it happens for every scope and not
                    // only for an edge that jumps into the ladder.
                    // The normal end of a scope has run every registration in it.
                    let outer_at = self.cleanup_at.replace((id, index));
                    self.emit_scope_inline(*scope, ctx);
                    self.cleanup_at = outer_at;
                }
                Statement::ScopeExit { scope } => {
                    // An early edge carries the scopes it leaves. A scope with
                    // a ladder rung is reached through the ladder; any other
                    // scope — one inside a loop, one whose deferred bodies
                    // carry a control-flow out-edge, or one whose cleanup is
                    // running right now — runs its actions inline here.
                    pending_scope = None;
                    let running = self.active_frame_position(*scope).is_some();
                    // A shared ladder rung runs every `defer` of its scope, so an
                    // exit that did not register them all runs its cleanup
                    // inline, with only the ones it reached.
                    let all_reached = self.all_defers_reached(*scope, (id, index));
                    if !jump_out && !running && all_reached && self.labels.contains_key(scope) {
                        if !edge_scopes.contains(scope) {
                            debug_assert!(self.rung_matches_plan(*scope, (id, index)), "a rung runs the exit's planned cleanup");
                            edge_scopes.push(*scope);
                            edge_markers.push((*scope, index));
                        }
                    } else if inlined_edge.insert(*scope) {
                        // An inline scope that owns cleanup runs the whole
                        // edge's cleanup inline, innermost first. Jumping to a
                        // rung for an inner scope would skip this scope's
                        // actions, and running this scope before an inner rung
                        // would invert the cleanup order — a deferred `break`
                        // here would preempt the rung jump entirely. A scope
                        // that owns no cleanup contributes nothing, so inner
                        // rungs stay deferred to the ladder.
                        let owns_cleanup = self
                            .scope_actions
                            .get(scope)
                            .is_some_and(|actions| !actions.is_empty());
                        if owns_cleanup {
                            let inline_scopes = std::mem::take(&mut edge_scopes);
                            let markers = std::mem::take(&mut edge_markers);
                            for edge_scope in inline_scopes {
                                let marker = markers
                                    .iter()
                                    .find(|(known, _)| *known == edge_scope)
                                    .map_or(index, |(_, at)| *at);
                                self.cleanup_at = Some((id, marker));
                                if value_return {
                                    self.deferred_at.insert(edge_scope, (id, marker));
                                }
                                self.emit_or_defer_cleanup(
                                    edge_scope,
                                    value_return,
                                    &mut deferred_inline,
                                    ctx,
                                );
                            }
                            self.cleanup_at = Some((id, index));
                            if value_return {
                                self.deferred_at.insert(*scope, (id, index));
                            }
                            self.emit_or_defer_cleanup(
                                *scope,
                                value_return,
                                &mut deferred_inline,
                                ctx,
                            );
                            self.cleanup_at = None;
                        }
                    }
                }
                Statement::Drop { scope, .. } => {
                    if pending_scope == Some(*scope) {
                        // The fall-through cleanup of a scope end was already
                        // handled at the scope end, so a matching drop is a
                        // no-op here.
                        continue;
                    }
                    // A scope this edge already cleaned up inline is done.
                    if inlined_edge.contains(scope) {
                        continue;
                    }
                    let running = self.active_frame_position(*scope).is_some();
                    let all_reached = self.all_defers_reached(*scope, (id, index));
                    if jump_out || running || !all_reached || self.scope_is_inline(function, *scope) {
                        if inlined_edge.insert(*scope) {
                            // A cleanup a drop statement triggers has no exit
                            // marker of its own.
                            self.cleanup_at = Some((id, index));
                            if value_return {
                                self.deferred_at.insert(*scope, (id, index));
                            }
                            self.emit_or_defer_cleanup(
                                *scope,
                                value_return,
                                &mut deferred_inline,
                                ctx,
                            );
                            self.cleanup_at = None;
                        }
                    } else if !edge_scopes.contains(scope) {
                        debug_assert!(self.rung_matches_plan(*scope, (id, index)), "a rung runs the exit's planned cleanup");
                        edge_scopes.push(*scope);
                    }
                }
                Statement::Defer { .. } => {
                    // Deferred bodies run at the scope's cleanup point, never
                    // at the registration site.
                    pending_scope = None;
                }
                other => {
                    pending_scope = None;
                    self.emit_statement(instr.span, other);
                }
            }
        }
        let jump = edge_scopes
            .first()
            .and_then(|scope| self.labels.get(scope).copied());
        (jump, deferred_inline)
    }

    /// Emits a scope's cleanup now, or defers it to a value return's store.
    ///
    /// A value return must read its value before the cleanup that releases the
    /// storage it reads, so the inline cleanup of the scopes it leaves is
    /// collected and emitted by the terminator after the value store.
    fn emit_or_defer_cleanup(
        &mut self,
        scope: usize,
        defer: bool,
        deferred: &mut Vec<usize>,
        ctx: FlowContext,
    ) {
        if defer {
            deferred.push(scope);
        } else {
            self.emit_scope_inline(scope, ctx);
        }
    }

    /// Emits one copy of a deferred block at its cleanup activation.
    ///
    /// Every activation of the owning scope's cleanup emits its own copy of
    /// the block, and the activation ordinal selects the copy's label
    /// namespace. A nested activation of a root that is already emitting is a
    /// no-op: a copy's own return cleanup can re-enter the running scope, and
    /// re-emitting the same block there would recurse without end. The ambient
    /// flow context lets an edge that leaves the body (a `break` or `continue`)
    /// print as the enclosing loop's edge instead of a raw `goto`.
    fn emit_defer(&mut self, root: BlockId, end: BlockId, ctx: FlowContext) {
        let Some(function) = self.function else {
            return;
        };
        if self.active_defers.contains(&root) {
            return;
        }
        let activation = self.defer_copies.entry(root).or_insert(0);
        *activation += 1;
        let activation = *activation;
        self.active_defers.push(root);
        self.emit_closure(function, root, end, activation, ctx);
        self.active_defers.pop();
    }

    /// Emits a scope's cleanup actions inline, once.
    ///
    /// A scope re-entered from inside its own running cleanup runs only the
    /// actions older than the running one: the newer ones already ran, and a
    /// second run would double their effects.
    fn emit_scope_inline(&mut self, scope: usize, ctx: FlowContext) {
        self.emit_line_for_scope(scope);
        let actions = self.scope_actions.get(&scope).cloned().unwrap_or_default();
        let remaining = match self.active_frame_position(scope) {
            Some(position) => actions[..position].to_vec(),
            None => actions,
        };
        self.emit_actions(&remaining, scope, ctx);
    }

    /// Writes a `#line` mapping for generated cleanup to the scope's close.
    ///
    /// Inserted cleanup belongs to the scope's closing source line, so a
    /// debugger stepping the generated drop stays on the closing line of the
    /// scope rather than entering a generated statement.
    fn emit_line_for_scope(&mut self, scope: usize) {
        let Some(function) = self.function else {
            return;
        };
        let Some(info) = function.scopes.get(scope) else {
            return;
        };
        let span = info.close_span;
        self.emit_close_line(span);
    }

    /// Writes a `#line` directive for the last line of a span.
    ///
    /// A scope's close span covers its closing brace, so the closing line is
    /// the line of the span's last covered byte.
    pub(super) fn emit_close_line(&mut self, span: clc_front::backend::span::Span) {
        let last = span.end.saturating_sub(1);
        if span.is_empty() && last == 0 {
            return;
        }
        let line = self.sources.location(span.file, last as usize).line;
        let path = super::c_string_body(self.path_of(span));
        self.push(&format!("#line {line} \"{path}\""));
    }

    /// Runs a scope's cleanup actions.
    ///
    /// An exit or a scope end runs the cleanup its plan lists for it: the
    /// drops and `defer` blocks its path reached, in the planned order (the
    /// reverse of registration, so the last registered cleanup runs first).
    /// A ladder rung is shared by every exit that jumps to it and runs the
    /// whole list backwards; an exit only jumps to a rung whose list its plan
    /// matches. `ctx` is the ambient flow context at the cleanup site,
    /// threaded into a deferred copy so its out-edges print as the enclosing
    /// loop's edges.
    fn emit_actions(&mut self, actions: &[(u32, Action)], scope: usize, ctx: FlowContext) {
        let positions: Vec<usize> = match self.cleanup_at {
            Some(at) => {
                // The plan is the only record of what an exit releases, so an
                // exit without a planned cleanup is a compiler defect.
                let Some(cleanup) = self.exit_cleanup(scope, at) else {
                    panic!(
                        "internal compiler error: the exit at block {} statement {} leaving scope {scope} has no planned cleanup",
                        at.0, at.1
                    );
                };
                // A scope re-entered from its own running cleanup holds only
                // the actions older than the running one, so a step past them
                // has already run. Every other step names an action of the
                // list being run.
                let reentered = self.active_frame_position(scope).is_some();
                let all = self.scope_actions.get(&scope).map(Vec::as_slice).unwrap_or_default();
                let mut positions = Vec::new();
                for step in &cleanup.steps {
                    match step_position(actions, step) {
                        Some(position) => positions.push(position),
                        None if reentered && step_position(all, step).is_some_and(|position| position >= actions.len()) => {}
                        None => panic!(
                            "internal compiler error: a planned cleanup step of the exit at block {} statement {} names no cleanup of scope {scope}: {step:?}",
                            at.0, at.1
                        ),
                    }
                }
                positions
            }
            None => (0..actions.len()).rev().collect(),
        };
        for position in positions {
            self.cleanup_frames.push(CleanupFrame { scope, position });
            match &actions[position].1 {
                Action::Defer(root, end) => {
                    // The deferred body's own exits are decided by its own
                    // statements, not by the exit that runs it.
                    let outer_at = self.cleanup_at.take();
                    // The body's own value returns record their own exit
                    // points; the enclosing value return keeps its entries.
                    let outer_deferred = self.deferred_at.clone();
                    self.emit_defer(*root, *end, ctx);
                    self.deferred_at = outer_deferred;
                    self.cleanup_at = outer_at;
                }
                Action::Drop(place, site) => {
                    // The scope drop releases what its plan releases there.
                    if let Some(recipe) = self.planned(site).and_then(|ops| super::plan::released_recipe(ops, |_| true)) {
                        self.emit_place_release(place, recipe);
                    }
                }
            }
            self.cleanup_frames.pop();
        }
    }

    /// True when the planned cleanup of the exit that leaves `scope` at `at`
    /// is the scope's whole action list, newest first: what its ladder rung
    /// runs.
    fn rung_matches_plan(&self, scope: usize, at: (BlockId, usize)) -> bool {
        let actions = self.scope_actions.get(&scope).map(Vec::as_slice).unwrap_or_default();
        self.exit_cleanup(scope, at).is_some_and(|cleanup| {
            cleanup.steps.len() == actions.len()
                && cleanup.steps.iter().map(|step| step_position(actions, step)).eq((0..actions.len()).rev().map(Some))
        })
    }

    /// True when the planned cleanup of the exit that leaves `scope` at `at`
    /// runs every `defer` of the scope, so a shared ladder rung can run it.
    fn all_defers_reached(&self, scope: usize, at: (BlockId, usize)) -> bool {
        let planned = self.exit_cleanup(scope, at).map(|cleanup| {
            self.scope_actions.get(&scope).is_none_or(|actions| {
                actions.iter().all(|(order, action)| {
                    !matches!(action, Action::Defer(..))
                        || cleanup.steps.iter().any(|step| matches!(step, ir::CleanupStep::Defer { order: run, .. } if run == order))
                })
            })
        });
        self.planned_only(planned)
    }

    /// The position of the innermost running action of `scope`, when its
    /// cleanup is re-entered from inside itself.
    fn active_frame_position(&self, scope: usize) -> Option<usize> {
        self.cleanup_frames
            .iter()
            .rev()
            .find(|frame| frame.scope == scope)
            .map(|frame| frame.position)
    }

}


/// True when a scope's deferred bodies contain a control-flow edge that leaves
/// the body's own block range.
///
/// Such an edge is a `break` or `continue` (the checker emits only those as
/// `goto`s out of a deferred body), and it can only be spelled from a site
/// inside the enclosing loop or switch. A scope whose deferred bodies carry
/// one therefore runs its cleanup inline at each exit edge instead of from the
/// function-level ladder, where the ambient context is unavailable.
pub(super) fn defer_region_has_out_edge(function: &ir::Function, actions: &[(u32, Action)]) -> bool {
    for action in actions.iter().map(|(_, action)| action) {
        let Action::Defer(root, end) = action else {
            continue;
        };
        for block in function.blocks.iter().filter(|block| block.id >= *root && block.id < *end) {
            if let Terminator::Goto(target) = &block.terminator {
                if *target < *root || *target >= *end {
                    return true;
                }
            }
        }
    }
    false
}

/// The block ids reachable from a function's entry through its terminators.
pub(super) fn reachable_blocks(function: &ir::Function) -> BTreeSet<BlockId> {
    closure_from(function, function.entry)
}

/// The block ids reachable from `root` through terminators.
pub(super) fn closure_from(function: &ir::Function, root: BlockId) -> BTreeSet<BlockId> {
    let mut seen: BTreeSet<BlockId> = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        for successor in successors(&function.blocks[id].terminator) {
            stack.push(successor);
        }
    }
    seen
}

/// The blocks a terminator can transfer control to.
fn successors(terminator: &Terminator) -> Vec<BlockId> {
    match terminator {
        Terminator::Goto(target) => vec![*target],
        Terminator::Branch {
            on_true, on_false, ..
        } => vec![*on_true, *on_false],
        Terminator::Switch { arms, default, .. } => {
            let mut targets: Vec<BlockId> = arms.iter().map(|(_, block)| *block).collect();
            targets.push(*default);
            targets
        }
        Terminator::Return { .. } | Terminator::Unreachable => Vec::new(),
    }
}

/// The lexical depth of a scope, counted from the function body scope.
fn scope_depth(function: &ir::Function, scope: usize) -> usize {
    let mut depth = 0;
    let mut current = scope;
    while let Some(parent) = function.scopes[current].parent {
        depth += 1;
        current = parent;
    }
    depth
}

/// The position in `actions` of the cleanup `step` names, when the list
/// holds it.
fn step_position(actions: &[(u32, Action)], step: &ir::CleanupStep) -> Option<usize> {
    actions.iter().position(|(order, action)| match (step, action) {
        (ir::CleanupStep::Drop(site), Action::Drop(_, known)) => site == known,
        (ir::CleanupStep::Defer { order: run, .. }, Action::Defer(..)) => run == order,
        _ => false,
    })
}
