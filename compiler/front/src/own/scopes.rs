//! Scope lifecycle, binding cleanup and deferred exit checks.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    // -- scopes and bindings -------------------------------------------------

    /// Enters a new lexical scope and returns its id.
    ///
    /// The parent is the scope currently on top of the stack, or `None` for the
    /// function body scope. A scope that opens while a loop body is being
    /// checked is marked `in_loop`, so its cleanup runs on each iteration
    /// rather than once at the end of the function. `close_span` is the source
    /// range of the point that closes the scope, so the emitter can attribute
    /// the scope's generated cleanup to that line.
    pub(super) fn push_scope(&mut self, close_span: Span) -> ir::ScopeId {
        let parent = self.scopes.last().map(|scope| scope.id);
        let in_loop = self
            .exits
            .iter()
            .any(|frame| frame.continue_block.is_some());
        let id = self.builder.add_scope(parent, in_loop, close_span);
        self.scopes.push(Scope {
            id,
            close_span,
            in_loop,
            ..Scope::default()
        });
        id
    }

    /// The id of the innermost open scope.
    ///
    /// Every statement is emitted inside at least the function body scope, so
    /// the stack is never empty when this is called; the fallback keeps the
    /// caller total rather than panicking.
    pub(super) fn current_scope(&self) -> ir::ScopeId {
        self.scopes.last().map(|scope| scope.id).unwrap_or(0)
    }

    /// Leaves the innermost scope when its exit edge already ran the cleanup.
    ///
    /// A block that ended in `return`, `break`, or `continue` ran the scope's
    /// cleanup as part of that edge, so the scope's deferred entries are
    /// dropped here without checking them again: a second check would read
    /// state the edge already released, and the fall-through cleanup this
    /// scope would otherwise run is unreachable.
    pub(super) fn close_scope_after_edge(&mut self) {
        let depth = self.scopes.len();
        if depth == 0 {
            return;
        }
        while self
            .defer_entries
            .last()
            .is_some_and(|entry| entry.depth == depth)
        {
            self.defer_entries.pop();
        }
        self.scopes.pop();
    }

    /// Leaves the innermost scope, running its cleanup in registration order.
    ///
    /// A scope's drops and `defer` blocks share one registration sequence and
    /// the emitter runs them in reverse, so the checker interleaves them the
    /// same way. The scope stays on the stack while its cleanup runs, so the
    /// names the deferred blocks close over are still visible to the walk.
    pub(super) fn pop_scope(&mut self) {
        let depth = self.scopes.len();
        if depth == 0 {
            return;
        }
        if !self.is_terminated() {
            let (scope, at) = (self.scopes[depth - 1].id, self.builder.point());
            self.builder
                .origins_mut()
                .scope_exits
                .push(ir::origins::ScopeExit { scope, at });
        }
        self.run_scope_cleanup(depth - 1);
        // The scope's deferred entries end with the scope: a cleanup for an
        // enclosing scope must not see them again. Entries kept across earlier
        // exit edges are dropped here, at the scope's final edge.
        while self
            .defer_entries
            .last()
            .is_some_and(|entry| entry.depth == depth)
        {
            self.defer_entries.pop();
        }
        self.scopes.pop();
    }

    /// Runs one scope's cleanup actions in reverse registration order.
    ///
    /// `scope_index` is the scope's position on the stack; the caller leaves it
    /// in place, and every deeper scope has already run its own cleanup, so the
    /// scope's deferred blocks are the newest entries in `defer_entries`. A
    /// deferred block registered before a binding therefore runs after that
    /// binding's release, exactly as the emitter orders them. Each drop is
    /// tagged with the scope's id so the emitter can place it on the matching
    /// rung of the cleanup ladder.
    pub(super) fn run_scope_cleanup(&mut self, scope_index: usize) {
        let scope_depth = scope_index + 1;
        let scope_id = self.scopes[scope_index].id;
        let mut actions: Vec<(u32, CleanupAction<'a>)> = Vec::new();
        for id in &self.scopes[scope_index].order {
            actions.push((
                self.bindings[*id].registration,
                CleanupAction::Release(*id),
            ));
        }
        for (registration, release) in &self.scopes[scope_index].releases {
            actions.push((
                *registration,
                CleanupAction::ScopeRelease(release.clone(), *registration),
            ));
        }
        for entry in self.defer_entries.iter().rev() {
            // Deeper scopes' entries can still sit above this scope's on the
            // stack (their cleanup kept them), so the scan collects every
            // matching entry instead of stopping at the first depth change.
            if entry.depth == scope_depth {
                actions.push((
                    entry.registration,
                    CleanupAction::Defer(entry.block, entry.registration),
                ));
            }
        }
        actions.sort_by(|left, right| right.0.cmp(&left.0));
        for (_, action) in actions {
            match action {
                CleanupAction::Release(id) => {
                    let span = self.current_span;
                    self.record_event(
                        LoanEventKind::Release {
                            owner: LoanOwner::Binding(id),
                        },
                        span,
                    );
                    if self.bindings[id].needs_drop {
                        let place = self.binding_place(id);
                        let order = self.bindings[id].registration;
                        self.emit(Statement::Drop {
                            place,
                            scope: scope_id,
                            order,
                        });
                    }
                    self.state.places.remove(&id);
                    self.state.loans.remove(&id);
                }
                CleanupAction::ScopeRelease(release, order) => {
                    let span = self.current_span;
                    self.record_event(
                        LoanEventKind::Release {
                            owner: release.owner,
                        },
                        span,
                    );
                    let emits = match release.owner {
                        LoanOwner::Binding(id) => {
                            self.state.places.remove(&id);
                            self.state.loans.remove(&id);
                            self.bindings.get(id).is_some_and(|binding| binding.needs_drop)
                        }
                        LoanOwner::Temp(_) => true,
                    };
                    if emits {
                        self.emit(Statement::Drop {
                            place: release.release.place(),
                            scope: scope_id,
                            order,
                        });
                    }
                }
                CleanupAction::Defer(block, registration) => {
                    // A deferred block's own return path re-enters the
                    // enclosing scope's cleanup; the block already running must
                    // not be checked a second time on that path.
                    if !self.active_defer_checks.insert(registration) {
                        continue;
                    }
                    // The deferred block runs on this exit, after the cleanup
                    // already emitted here and before the cleanup that follows;
                    // the graph has no statement for the run itself.
                    let at = self.builder.point();
                    self.builder.origins_mut().defer_runs.push(ir::origins::DeferRun {
                        scope: scope_id,
                        order: registration,
                        at,
                    });
                    let anchor = self.builder.current();
                    let saved = self.state.clone();
                    // Every edge checks the block for its flow effects, so a
                    // diagnostic it re-reports describes the same source
                    // occurrence; drop the repeats while keeping distinct ones.
                    let reported = self.diagnostics.items().len();
                    self.check_defer_exit(block, registration, anchor);
                    self.diagnostics.dedupe_from(reported);
                    self.restore_enclosing_state(&saved, scope_index);
                    self.active_defer_checks.remove(&registration);
                }
            }
        }
    }

    /// Restores the scopes of the running cleanup after a deferred block was
    /// checked.
    ///
    /// A `return`, `break`, or `continue` inside a deferred block cleans the
    /// scopes it leaves as part of its own path, and that cleanup removes their
    /// bindings from the flow state. The running scope and its enclosers still
    /// owe their own release actions in this same cleanup run, so a binding the
    /// deferred check dropped is put back and dropped again when its release
    /// action's turn comes, in the emitted order. Deeper scopes already ran
    /// their cleanup and stay dropped, and a binding the deferred block itself
    /// rewrote, moved, or cleared keeps its new state. `saved` is the state
    /// before the block was checked, and `scope_index` is the scope running the
    /// cleanup.
    pub(super) fn restore_enclosing_state(&mut self, saved: &FlowState, scope_index: usize) {
        let mut dropped: Vec<usize> = Vec::new();
        for scope in self.scopes.iter().take(scope_index + 1) {
            for id in &scope.order {
                if saved.places.contains_key(id) && !self.state.places.contains_key(id) {
                    dropped.push(*id);
                }
            }
        }
        for id in dropped {
            self.state.places.insert(id, saved.place(id));
            match saved.loans.get(&id) {
                Some(loans) => {
                    self.state.loans.insert(id, loans.clone());
                }
                None => {
                    self.state.loans.remove(&id);
                }
            }
        }
    }

    /// Checks one deferred block on an exit edge without emitting IR.
    ///
    /// The block is checked against a discarded clone of the graph, so every
    /// event it records is anchored to the real block the edge leaves rather
    /// than to a clone block that a later real block may reuse. A nested defer
    /// keeps the outer anchor, so its events stay in the outer block's order.
    /// The flow state is kept, except for what the enclosing scopes lose to
    /// control flow inside the block: only the graph, the binding table, and
    /// the scopes are rolled back, so a write the defer makes to an outer
    /// binding stays visible on the flow that leaves the scope.
    ///
    /// The block sees the names that were in scope where it is written, not
    /// those of the exit.
    pub(super) fn check_defer_exit(&mut self, block: &'a Block, registration: u32, anchor: BlockId) {
        let saved_builder = self.builder.clone();
        let saved_bindings = self.bindings.len();
        let saved_scopes = self.scopes.clone();
        if let Some(entry) = self.defer_entries.iter().find(|entry| entry.registration == registration) {
            for scope in self.scopes.iter_mut().skip(entry.depth) {
                scope.names.clear();
            }
            if let Some(scope) = self.scopes.get_mut(entry.depth - 1) {
                scope.names.clone_from(&entry.names);
            }
        }
        let saved_defers = self.defer_entries.len();
        let saved_temps = self.temps.len();
        let saved_releases = self.pending_releases.len();
        let saved_owners = self.created_owners.len();
        let saved_pending_fills = self.pending_fills.clone();
        let saved_next_pending_fill = self.next_pending_fill;
        let saved_anchor = self.defer_anchor;
        if self.defer_anchor.is_none() {
            self.defer_anchor = Some(anchor);
        }
        self.push_scope(block.span);
        for statement in &block.statements {
            self.check_stmt(statement);
        }
        if self.is_terminated() {
            // The block left through `return`, `break`, or `continue`, and that
            // edge already ran the enclosing cleanup (or the block diverged).
            // Leaving the block scope must not check its deferred blocks again.
            self.close_scope_after_edge();
        } else {
            self.pop_scope();
        }
        self.defer_anchor = saved_anchor;
        self.builder = saved_builder;
        // A generated owner the deferred body declared is a copy this rollback
        // removes; the events recorded for it are judged later against the
        // shortened table, so its id is remembered for the liveness report.
        for id in saved_bindings..self.bindings.len() {
            if self.bindings[id].generated {
                self.rolled_back_generated.insert(id);
            }
        }
        // The deferred body's bindings are removed from the live scopes, but
        // their ids stay reserved. A later binding that reuses a parked id
        // would otherwise give the escaped owner report the later binding's
        // name; keeping the binding table slots makes the generated owner
        // recognizable at every report site.
        let parked = self.bindings[saved_bindings..].to_vec();
        self.bindings.truncate(saved_bindings);
        self.scopes = saved_scopes;
        self.defer_entries.truncate(saved_defers);
        self.temps.truncate(saved_temps);
        self.destination_temps.truncate(saved_temps);
        self.lent_snapshot_temps.truncate(saved_temps);
        self.temp_loan_owners.retain(|temp, _| (*temp as usize) < saved_temps);
        self.temp_carried_owners.retain(|temp, _| (*temp as usize) < saved_temps);
        self.pending_releases.truncate(saved_releases);
        self.created_owners.truncate(saved_owners);
        self.pending_fills = saved_pending_fills;
        self.next_pending_fill = saved_next_pending_fill;
        // A temporary the deferred block materialized is no longer a binding,
        // so its state must not be inherited by a later local that reuses the
        // id.
        self.state.drop_bindings_from(saved_bindings);
        // Reserve the parked ids with inert binding slots. A `Param` kind with
        // an explicit base is never declared as a C local, and the restored
        // scopes cannot reach it, so only the binding table's identity and the
        // recorded display name remain.
        for mut binding in parked {
            binding.kind = BindingKind::Param;
            binding.base = Some(ir::PlaceBase::Local(binding.ir_name.clone()));
            binding.used = true;
            self.bindings.push(binding);
        }
    }

    /// Repeats `run_body` in a speculative pass until the loop state stops
    /// changing, starting from `pre` joined with the body effect.
    ///
    /// The speculative pass emits into a copy of the graph and reports no
    /// diagnostics; the graph and the binding table are restored before the
    /// real pass that lowers the body. The head joins the pre-state with the
    /// fall-through state and with every `continue` edge back to this loop;
    /// a `break` or `return` edge leaves the loop, so its effect reaches only
    /// the exit and never the head. It returns the stable entry state and the
    /// stable state after the body, which is the exit state of a loop whose
    /// body always runs.
    pub(super) fn loop_entry_state<F>(
        &mut self,
        pre: FlowState,
        continue_block: Option<BlockId>,
        run_body: F,
    ) -> (FlowState, FlowState)
    where
        F: Fn(&mut Self),
    {
        let saved_state = self.state.clone();
        let saved_builder = self.builder.clone();
        let saved_bindings = self.bindings.len();
        let saved_scopes = self.scopes.clone();
        let saved_defers = self.defer_entries.len();
        let saved_exits = self.exits.len();
        let saved_temps = self.temps.len();
        let saved_releases = self.pending_releases.clone();
        let saved_created_owners = self.created_owners.clone();
        let saved_owned_temp = self.next_owned_temp;
        let saved_pending_fills = self.pending_fills.clone();
        let saved_next_pending_fill = self.next_pending_fill;
        let saved_next_registration = self.next_registration;
        let saved_rolled_back_generated = self.rolled_back_generated.clone();
        let saved_loan_ids = self.loan_ids.clone();
        let saved_report = self.report_diagnostics;
        let saved_speculative = self.speculative_lowering;
        self.report_diagnostics = false;
        self.speculative_lowering = true;
        let (entry, stable_post) = 'fixpoint: {
            let mut entry = pre.clone();
            loop {
                self.state = entry.clone();
                self.scopes = saved_scopes.clone();
                self.bindings.truncate(saved_bindings);
                self.defer_entries.truncate(saved_defers);
                self.exits.truncate(saved_exits);
                self.builder = saved_builder.clone();
                // A speculative iteration is independent of the previous one:
                // every temporary, owner and registration counter starts again
                // so the state a pass produces is comparable across passes.
                self.temps.truncate(saved_temps);
                self.destination_temps.truncate(saved_temps);
                self.lent_snapshot_temps.truncate(saved_temps);
                self.temp_loan_owners.retain(|temp, _| (*temp as usize) < saved_temps);
        self.temp_carried_owners.retain(|temp, _| (*temp as usize) < saved_temps);
                self.pending_releases = saved_releases.clone();
                self.created_owners = saved_created_owners.clone();
                self.next_registration = saved_next_registration;
                self.next_owned_temp = saved_owned_temp;
                self.pending_fills = saved_pending_fills.clone();
                self.next_pending_fill = saved_next_pending_fill;
                self.rolled_back_generated = saved_rolled_back_generated.clone();
                self.loan_ids = saved_loan_ids.clone();
                run_body(self);
                let post = self.state.clone();
                // A body whose current block is already terminated does not
                // fall through to a later point in the body, so its effect
                // belongs to that exit edge rather than to the next iteration's
                // entry. A `continue` edge, however, does return to the head,
                // so the state recorded on every continue edge to this loop
                // joins the entry even when the body ended in a terminator.
                let mut next = pre.clone();
                if !self.is_terminated() {
                    next = Self::merge(next, post.clone());
                }
                if let Some(state) = continue_block
                    .and_then(|target| self.continue_states.get(&target))
                    .cloned()
                {
                    next = Self::merge(next, state);
                }
                if next == entry {
                    break 'fixpoint (entry, post);
                }
                entry = next;
            }
        };
        self.state = saved_state;
        self.builder = saved_builder;
        self.bindings.truncate(saved_bindings);
        self.scopes = saved_scopes;
        self.defer_entries.truncate(saved_defers);
        self.exits.truncate(saved_exits);
        self.temps.truncate(saved_temps);
        self.destination_temps.truncate(saved_temps);
        self.lent_snapshot_temps.truncate(saved_temps);
        self.temp_loan_owners.retain(|temp, _| (*temp as usize) < saved_temps);
        self.temp_carried_owners.retain(|temp, _| (*temp as usize) < saved_temps);
        self.pending_releases = saved_releases;
        self.created_owners = saved_created_owners;
        // A speculative body may bind view owners; the real pass declares them
        // again, so the numbering restarts and the emitted names stay stable.
        self.next_owned_temp = saved_owned_temp;
        self.pending_fills = saved_pending_fills;
        self.next_pending_fill = saved_next_pending_fill;
        self.report_diagnostics = saved_report;
        self.speculative_lowering = saved_speculative;
        let mut entry = entry;
        entry.drop_bindings_from(saved_bindings);
        (entry, stable_post)
    }

}

/// One cleanup action of a scope being left.
///
/// A scope's bindings and its deferred blocks share one registration sequence;
/// the actions are sorted newest first so the checker records their effects in
/// the same order the emitter runs them.
enum CleanupAction<'a> {
    /// Release a binding and emit its drop.
    Release(usize),
    /// Release one of the scope's own entries (an element loop's iterable
    /// temporary or owner) and emit its drop, tagged with its registration.
    ScopeRelease(PendingRelease, u32),
    /// Check a deferred block on the exit edge, identified by its registration
    /// so a running check can be recognized.
    Defer(&'a Block, u32),
}
