//! Cleanup collection, the ladder, and the block walk.
//!
//! A scope that owns a droppable value or registers a `defer` gets one cleanup
//! entry. The entries of a scope run in one reverse registration order, so the
//! last registered drop or `defer` runs first and the two kinds interleave
//! exactly as the checker registered them. A scope outside a loop takes a rung
//! of the function-end ladder only when an early edge actually leaves it; every
//! other scope runs its cleanup inline. This module also owns the block walk
//! that decides which cleanup an edge carries and the terminators that leave a
//! function.

use std::collections::BTreeSet;

use clc_front::backend::ir::{self, BlockId, Place, Statement, Terminator, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

use super::control::FlowContext;
use super::function::value_moves_pointee;
use super::{CleanupFrame, Emitter};

/// One cleanup entry of a scope, in registration order.
#[derive(Clone)]
pub(crate) enum Action {
    /// Drop a place through its type's deleter.
    Drop(Place),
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
                        if let Some(recorder) = self.shadow.as_mut() {
                            recorder.drop_sites.entry((*scope, *order)).or_insert((block.id, index));
                        }
                        self.push_action(*scope, *order, Action::Drop(place.clone()));
                    }
                    Statement::Defer {
                        block: root,
                        scope,
                        order,
                        end,
                    } => {
                        self.defer_sites.entry((*scope, *order)).or_insert((block.id, index));
                        self.push_action(*scope, *order, Action::Defer(*root, *end));
                    }
                    _ => {}
                }
            }
        }

        self.idoms = immediate_dominators(function);
        let mut roots = vec![function.entry];
        for block in &function.blocks {
            for instr in &block.statements {
                if let Statement::Defer { block: root, .. } = &instr.statement {
                    if !roots.contains(root) {
                        roots.push(*root);
                    }
                }
            }
        }
        self.body_idoms = dominators_from(function, &roots);
        self.address_taken = clc_front::backend::ir::address_taken_roots(function);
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
            (Action::Drop(a), Action::Drop(b)) => a == b,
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
            self.shadow_at(id, clc_front::backend::ir::Position::Statement(index));
            match &instr.statement {
                Statement::ScopeEnd { scope } => {
                    pending_scope = Some(*scope);
                    // Cleanup runs at the closing brace on the normal
                    // fall-through path, so it happens for every scope and not
                    // only for an edge that jumps into the ladder.
                    self.shadow_exit(Some((id, index)));
                    // The normal end of a scope has run every registration in it.
                    let outer_at = self.cleanup_at.take();
                    let outer_end = self.scope_end_at.replace((id, index));
                    self.emit_scope_inline(*scope, ctx);
                    self.scope_end_at = outer_end;
                    self.cleanup_at = outer_at;
                    self.shadow_exit(None);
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
                                self.shadow_exit(Some((id, marker)));
                                self.shadow_defer_marker(edge_scope, value_return, (id, marker));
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
                            self.shadow_exit(Some((id, index)));
                            self.shadow_defer_marker(*scope, value_return, (id, index));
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
                            self.shadow_exit(None);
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
                            self.shadow_exit(None);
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
                            self.shadow_exit(None);
                        }
                    } else if !edge_scopes.contains(scope) {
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
        if let Some(recorder) = self.shadow.as_mut() {
            // A scope left through a drop statement has no exit marker.
            recorder.pending_edge = edge_scopes
                .iter()
                .map(|scope| {
                    let marker = edge_markers.iter().find(|(known, _)| known == scope).map(|(_, at)| {
                        clc_front::backend::ir::OperandSite {
                            block: id,
                            position: clc_front::backend::ir::Position::Statement(*at),
                            path: Vec::new(),
                        }
                    });
                    (*scope, marker)
                })
                .collect();
        }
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

    /// Runs a list of cleanup actions in reverse registration order.
    ///
    /// Drops and `defer` entries interleave exactly as the checker registered
    /// them, and the whole list runs backwards, so the last registered cleanup
    /// runs first. Running drops and defers as one reversed list is what honours
    /// the single reverse-registration cleanup order. `ctx` is the ambient flow
    /// context at the cleanup site, threaded into a deferred copy so its
    /// out-edges print as the enclosing loop's edges.
    fn emit_actions(&mut self, actions: &[(u32, Action)], scope: usize, ctx: FlowContext) {
        for (position, (_, action)) in actions.iter().enumerate().rev() {
            self.cleanup_frames.push(CleanupFrame { scope, position });
            match action {
                Action::Defer(root, end) => {
                    // An exit runs only the `defer` blocks its path registered.
                    let order = actions[position].0;
                    if let Some(at) = self.cleanup_at {
                        if !self.defer_reached(scope, order, at) {
                            self.cleanup_frames.pop();
                            continue;
                        }
                    }
                    self.shadow_defer_run(*root);
                    // The deferred body's own statements are written at their
                    // own sites, outside the exit that runs them.
                    let saved = self.shadow.as_mut().map(|recorder| {
                        recorder.deferred_bodies += 1;
                        (recorder.site, recorder.exit.take(), std::mem::take(&mut recorder.path), std::mem::take(&mut recorder.guard))
                    });
                    // The deferred body's own exits are decided by its own
                    // statements, not by the exit that runs it.
                    let outer_at = self.cleanup_at.take();
                    // An exit inside the body reaches what the exit running it
                    // reached; a point inside an enclosing body keeps that
                    // body's context.
                    let running_at = outer_at.or(self.scope_end_at);
                    self.defer_contexts.push(running_at);
                    let outer_end = self.scope_end_at.take();
                    // The body's own value returns record their own exit
                    // points; the enclosing value return keeps its entries.
                    let outer_deferred = self.deferred_at.clone();
                    let outer_markers = self.shadow.as_ref().map(|recorder| recorder.deferred_markers.clone());
                    // The body's own blocks must not replace the ladder edge of
                    // the exit that runs it.
                    let outer_edge = self.shadow.as_mut().map(|recorder| std::mem::take(&mut recorder.pending_edge));
                    self.emit_defer(*root, *end, ctx);
                    if let (Some(recorder), Some(edge)) = (self.shadow.as_mut(), outer_edge) {
                        recorder.pending_edge = edge;
                    }
                    self.scope_end_at = outer_end;
                    self.defer_contexts.pop();
                    self.deferred_at = outer_deferred;
                    if let (Some(recorder), Some(markers)) = (self.shadow.as_mut(), outer_markers) {
                        recorder.deferred_markers = markers;
                    }
                    self.cleanup_at = outer_at;
                    if let (Some(recorder), Some((site, exit, path, guard))) = (self.shadow.as_mut(), saved) {
                        recorder.deferred_bodies -= 1;
                        recorder.site = site;
                        recorder.exit = exit;
                        recorder.path = path;
                        recorder.guard = guard;
                    }
                }
                Action::Drop(place) => {
                    let order = actions[position].0;
                    let saved = self.shadow_drop_site(scope, order);
                    self.emit_drop(place);
                    self.shadow_restore(saved);
                }
            }
            self.cleanup_frames.pop();
        }
    }

    /// True when the path to `at` registered every `defer` of `scope`.
    fn all_defers_reached(&self, scope: usize, at: (BlockId, usize)) -> bool {
        self.scope_actions.get(&scope).is_none_or(|actions| {
            actions.iter().all(|(order, action)| {
                !matches!(action, Action::Defer(..)) || self.defer_reached(scope, *order, at)
            })
        })
    }

    /// True when the path to `at` registered the `defer` of `scope` with
    /// registration order `order`.
    ///
    /// Within one body (the function's own, or one deferred body) the
    /// registration is reached when it precedes `at` in its block or its block
    /// dominates `at`'s. A point inside a deferred body whose registration
    /// lies outside that body has reached what the point running the body had
    /// reached, so the check moves outward through the running points until
    /// both lie in one body. With no known running point (a shared ladder
    /// rung), every registration counts as reached.
    fn defer_reached(&self, scope: usize, order: u32, at: (BlockId, usize)) -> bool {
        let Some(&(block, index)) = self.defer_sites.get(&(scope, order)) else {
            return true;
        };
        let registration_body = self.body_root(block);
        let mut at = at;
        let mut level = self.defer_contexts.len();
        loop {
            if block == at.0 {
                return index < at.1;
            }
            let point_body = self.body_root(at.0);
            if point_body == registration_body {
                return match point_body {
                    None => dominates(&self.idoms, block, at.0),
                    Some(_) => dominates(&self.body_idoms, block, at.0),
                };
            }
            // A registration inside a deferred body is never part of the
            // cleanup of a point outside that body.
            if point_body.is_none() || level == 0 {
                return true;
            }
            level -= 1;
            match self.defer_contexts[level] {
                Some(context) => at = context,
                None => return true,
            }
        }
    }

    /// The root of the deferred body `block` belongs to, or `None` for a block
    /// the function's entry reaches.
    fn body_root(&self, block: BlockId) -> Option<BlockId> {
        if self.block_reachable(block) {
            return None;
        }
        let virtual_root = self.body_idoms.len().checked_sub(1)?;
        let mut current = block;
        loop {
            match self.body_idoms.get(current).copied().flatten() {
                Some(parent) if parent == virtual_root => return Some(current),
                Some(parent) if parent != current => current = parent,
                _ => return Some(current),
            }
        }
    }

    /// True when the function's entry reaches `block` (a deferred body's
    /// blocks are entered only by the cleanup that runs them).
    fn block_reachable(&self, block: BlockId) -> bool {
        let entry = self.function.map_or(0, |function| function.entry);
        block == entry || self.idoms.get(block).copied().flatten().is_some()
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

    // -- terminators ----------------------------------------------------------

    /// Emits a `return`, using `jump` as the ladder entry for a cleanup exit.
    ///
    /// A function with a cleanup ladder stores the value in the result variable
    /// and jumps to the innermost scope label it leaves, so the ladder can drop
    /// the scopes on the way out. A function without one returns directly.
    /// Statement temporaries the returned expression read are released after
    /// the value has been evaluated and before control leaves. The scopes in
    /// `deferred` are the inline cleanup of a value return's edge: they run
    /// after the value store, because the value may read the storage they
    /// release.
    pub(super) fn emit_return(
        &mut self,
        span: clc_front::backend::span::Span,
        value: Option<&ir::Value>,
        releases: &[ir::Release],
        jump: Option<usize>,
        deferred: &[usize],
        ctx: FlowContext,
    ) {
        self.emit_line_directive(span);
        if let Some(value) = value {
            if self.return_ty.is_fixed_array() {
                if let Some(result) = self.result_var.clone() {
                    let ret_ty = self.return_ty.clone();
                    self.emit_superseded_result_release(&result, &ret_ty);
                }
                self.emit_fixed_array_return(value);
            } else {
                // A literal whose fields need stores, and an owned conditional,
                // move the chosen value into the result per path. A result
                // variable keeps the ordinary tail: the releases and the ladder
                // jump below run with the value already stored.
                let ret_ty = self.return_ty.clone();
                let mut value_stored = false;
                if let ValueKind::StructLit { name, fields } = &value.kind {
                    if self.struct_literal_needs_stores(name, fields) {
                        if self.emit_struct_literal_return(&ret_ty, fields, releases, deferred, ctx)
                        {
                            return;
                        }
                        value_stored = true;
                    }
                }
                if !value_stored && self.needs_drop(&ret_ty) {
                    if let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = &value.kind
                    {
                        if self.emit_conditional_move_return(
                            &ret_ty,
                            condition,
                            then_value,
                            else_value,
                            releases,
                            deferred,
                            ctx,
                        ) {
                            return;
                        }
                        value_stored = true;
                    }
                }
                if !value_stored {
                    if let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = &value.kind
                    {
                        if self.conditional_struct_needs_stores(&ret_ty, then_value, else_value) {
                            if self.emit_struct_conditional_return(
                                &ret_ty,
                                condition,
                                then_value,
                                else_value,
                                releases,
                                deferred,
                                ctx,
                            ) {
                                return;
                            }
                            value_stored = true;
                        }
                    }
                }
                if !value_stored {
                    self.emit_guards(value);
                    // A returned `String` widens to the `str` view the return
                    // type declares, exactly as a store into a `str` place does.
                    let lowered = self.store_text(value, &ret_ty);
                    match self.result_var.clone() {
                        Some(result) => {
                            self.emit_superseded_result_release(&result, &ret_ty);
                            self.push(&format!("    {result} = {lowered};"));
                            // Returning an owned value transfers it to the
                            // caller, so the source is emptied before the
                            // cleanup ladder runs; otherwise the callee would
                            // release what it just handed back. A projected
                            // place (a field or an element) is emptied through
                            // the same arm walk, and a duplicable instance's
                            // source owns nothing to empty.
                            if self.needs_drop(&ret_ty) {
                                let source_ty = self.substitute(&value.ty);
                                if self.needs_drop(&source_ty) {
                                    self.emit_arm_source_moves(value, &source_ty);
                                }
                            }
                        }
                        None if !releases.is_empty()
                            || self.return_source_needs_emptying(value, &ret_ty) =>
                        {
                            // Without a cleanup ladder the value would return
                            // directly, and a release cannot run after a
                            // `return`. The value is stored in a block-local
                            // first, so the releases run after it has been read.
                            // A storage-rooted source is emptied before the
                            // releases, exactly as the result-var branch does:
                            // otherwise a release of the temporary would free
                            // the element the returned value still aliases. A
                            // return that copies caller storage takes the same
                            // form even without releases, so the caller's slot
                            // is emptied before control leaves.
                            let local = self.unique_local("__cl_return");
                            let decl = super::types::declarator(&ret_ty, &local, self.types);
                            self.push("    {");
                            self.push(&format!("        {decl} = {lowered};"));
                            if self.needs_drop(&ret_ty) {
                                let source_ty = self.substitute(&value.ty);
                                if self.needs_drop(&source_ty) {
                                    self.emit_arm_source_moves(value, &source_ty);
                                }
                            }
                            self.emit_temp_releases(releases);
                            self.emit_deferred_return_cleanup(deferred, ctx);
                            self.push(&format!("        return {local};"));
                            self.push("    }");
                            return;
                        }
                        None => {
                            self.emit_deferred_return_cleanup(deferred, ctx);
                            self.push(&format!("    return {lowered};"));
                            return;
                        }
                    }
                }
            }
        }
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        if let Some(label) = jump {
            if !self.suppress_output {
                self.used_rung_labels.insert(label);
                if let Some(recorder) = self.shadow.as_mut() {
                    let edge = std::mem::take(&mut recorder.pending_edge);
                    recorder.edge(edge);
                }
            }
            self.push(&format!("    goto __cl_c{label};"));
        } else if self.return_ty.is_fixed_array() {
            // A fixed-array return lowers to a `void` function whose result
            // already sits in the caller's out-parameter.
            self.push("    return;");
        } else if let Some(result) = self.result_var.clone() {
            self.push(&format!("    return {result};"));
        } else if self.return_ty.is_void() {
            self.push("    return;");
        } else {
            // A value-less return in a non-void function is unreachable: it is
            // the tail after a diverging `panic`, or a body with no return on
            // some path. Returning the type's empty state keeps the emitted C
            // valid without changing any reachable behavior.
            let value = self.empty_return_value();
            self.push(&format!("    return {value};"));
        }
    }

    /// True when a direct return must empty storage the caller owns.
    ///
    /// A returned value that copied caller storage — the pointee of a `borrow`
    /// pointer parameter, or the pointee of a raw-deref read — leaves the
    /// caller's slot and the result aliasing one allocation, so the direct
    /// branch stores the value in a block local and empties the source before
    /// control leaves. A by-value parameter, a local, a view, and a fresh
    /// temporary have no caller storage to empty and keep the direct emission.
    fn return_source_needs_emptying(&self, value: &ir::Value, ret_ty: &Ty) -> bool {
        if !self.needs_drop(ret_ty) {
            return false;
        }
        // A raw-deref read returns a copy of its pointee, so the pointee must
        // be emptied or the caller and the read would share one owner. A
        // projected member (`(*p).s`) empties that member through the pointer,
        // not the whole pointee.
        if value_moves_pointee(value) {
            return self.needs_drop(&self.substitute(&value.ty));
        }
        let ir::ValueKind::Place(place) = &value.kind else {
            return false;
        };
        let ir::PlaceBase::Param(name) = &place.base else {
            return false;
        };
        self.pointer_params.contains(name) && self.needs_drop(&self.substitute(&value.ty))
    }

    /// Emits an owned conditional return through the branch store.
    ///
    /// With a cleanup ladder the result variable receives the chosen arm and
    /// the caller continues with the releases and the ladder jump, so `false`
    /// is returned. Without one the value is stored in a block-local, the
    /// statement releases run after it has been read, and the block returns the
    /// local; `true` means the whole return was emitted.
    fn emit_conditional_move_return(
        &mut self,
        ret_ty: &Ty,
        condition: &ir::Value,
        then_value: &ir::Value,
        else_value: &ir::Value,
        releases: &[ir::Release],
        deferred: &[usize],
        ctx: FlowContext,
    ) -> bool {
        if let Some(result) = self.result_var.clone() {
            self.emit_superseded_result_release(&result, ret_ty);
            self.emit_conditional_move_assign(
                &result,
                ret_ty,
                condition,
                then_value,
                else_value,
            );
            return false;
        }
        let local = self.unique_local("__cl_return");
        let decl = super::types::declarator(ret_ty, &local, self.types);
        self.push("    {");
        self.push(&format!(
            "        {decl} = {};",
            self.empty_state(ret_ty)
        ));
        self.emit_conditional_move_assign(&local, ret_ty, condition, then_value, else_value);
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        self.push(&format!("        return {local};"));
        self.push("    }");
        true
    }

    /// Emits a struct literal that needs per-field stores as a return value.
    ///
    /// With a result variable the fields are stored into it and the caller
    /// continues with the releases and the ladder jump, so `false` is
    /// returned. Without one the literal is built in a block-local, the
    /// statement releases run after it has been read, and the block returns the
    /// local; `true` means the whole return was emitted.
    fn emit_struct_literal_return(
        &mut self,
        ret_ty: &Ty,
        fields: &[(String, ir::Value)],
        releases: &[ir::Release],
        deferred: &[usize],
        ctx: FlowContext,
    ) -> bool {
        if let Some(result) = self.result_var.clone() {
            self.emit_superseded_result_release(&result, ret_ty);
            self.emit_struct_literal_fields(&result, ret_ty, fields);
            return false;
        }
        let local = self.unique_local("__cl_return");
        let decl = super::types::declarator(ret_ty, &local, self.types);
        self.push("    {");
        self.push(&format!(
            "        {decl} = {};",
            self.empty_state(ret_ty)
        ));
        self.emit_struct_literal_fields(&local, ret_ty, fields);
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        self.push(&format!("        return {local};"));
        self.push("    }");
        true
    }

    /// Emits a struct conditional that needs per-arm stores as a return value.
    ///
    /// With a result variable the branches store into it and the caller
    /// continues with the releases and the ladder jump, so `false` is
    /// returned. Without one the conditional is built in a block-local, the
    /// statement releases run after it has been read, and the block returns the
    /// local; `true` means the whole return was emitted.
    fn emit_struct_conditional_return(
        &mut self,
        ret_ty: &Ty,
        condition: &ir::Value,
        then_value: &ir::Value,
        else_value: &ir::Value,
        releases: &[ir::Release],
        deferred: &[usize],
        ctx: FlowContext,
    ) -> bool {
        if let Some(result) = self.result_var.clone() {
            self.emit_superseded_result_release(&result, ret_ty);
            self.emit_struct_conditional_assign(&result, ret_ty, condition, then_value, else_value);
            return false;
        }
        let local = self.unique_local("__cl_return");
        let decl = super::types::declarator(ret_ty, &local, self.types);
        self.push("    {");
        self.push(&format!(
            "        {decl} = {};",
            self.empty_state(ret_ty)
        ));
        self.emit_struct_conditional_assign(&local, ret_ty, condition, then_value, else_value);
        self.emit_temp_releases(releases);
        self.emit_deferred_return_cleanup(deferred, ctx);
        self.push(&format!("        return {local};"));
        self.push("    }");
        true
    }

    /// Releases the pending result value a return is about to replace.
    ///
    /// A deferred return stores into the live result variable and continues the
    /// running cleanup; a deferred `break` or `continue` among the older
    /// actions can then preempt the pending return, so control reaches an
    /// ordinary store that supersedes it. A function with any out-edge defer
    /// releases at every ordinary store, because such a defer can preempt the
    /// return anywhere; a function whose only deferred stores exist releases
    /// after the first of them. Both cases release the pending owner first,
    /// exactly as an assignment to a live owner does. The release is
    /// null-safe and gated: a function with no out-edge defer and no deferred
    /// store keeps its unchanged shape.
    fn emit_superseded_result_release(&mut self, result: &str, ret_ty: &Ty) {
        if !self.needs_drop(ret_ty) {
            return;
        }
        if self.active_defers.is_empty() {
            if !self.deferred_result_store && !self.out_edge_defer {
                return;
            }
        } else {
            self.deferred_result_store = true;
        }
        self.emit_drop_expr(result, ret_ty);
    }

    /// Emits the inline cleanup a value return deferred past its value store.
    ///
    /// The scopes are emitted in the order the walk met them (innermost
    /// first), after the value has been stored and its statement temporaries
    /// released. A scope with no remaining cleanup emits nothing — skipping it
    /// keeps the emitted bytes free of a lone line directive. The cleanup can
    /// preempt the return it belongs to; the function-wide out-edge gate
    /// already armed the supersede release, so a later store frees the
    /// abandoned owner.
    fn emit_deferred_return_cleanup(&mut self, deferred: &[usize], ctx: FlowContext) {
        for scope in deferred {
            let remaining = match self.active_frame_position(*scope) {
                Some(position) => position,
                None => self.scope_actions.get(scope).map_or(0, Vec::len),
            };
            if remaining == 0 {
                continue;
            }
            let marker = self.shadow.as_ref().and_then(|recorder| recorder.deferred_markers.get(scope).cloned());
            if let Some(recorder) = self.shadow.as_mut() {
                recorder.exit = marker;
            }
            self.cleanup_at = self.deferred_at.get(scope).copied();
            self.emit_scope_inline(*scope, ctx);
            self.cleanup_at = None;
            if let Some(recorder) = self.shadow.as_mut() {
                recorder.exit = None;
            }
        }
    }

    /// Drops every statement temporary and generated owner a return carries,
    /// in list order.
    ///
    /// The checker records the releases newest first, and each drop is
    /// null-safe and empties its place, so an unevaluated guarded path
    /// releases nothing and a second drop would be a no-op.
    fn emit_temp_releases(&mut self, releases: &[ir::Release]) {
        for release in releases {
            self.emit_drop(&release.place());
        }
    }

    /// Copies a by-value fixed-array return into the hidden out-parameter.
    ///
    /// C cannot assign or return an array, so the value is copied into the
    /// caller's destination. An array literal writes its elements through
    /// [`Emitter::emit_array_assign_to`]; a returned place travels through the
    /// statement store core, which copies every extent by bytes and empties the
    /// source once when it owns elements, so the scope cleanup does not release
    /// the value the caller now owns. A conditional evaluates only its chosen
    /// arm into the destination.
    fn emit_fixed_array_return(&mut self, value: &ir::Value) {
        self.emit_fixed_array_return_arm(value);
    }

    /// Emits one arm or value of a fixed-array return.
    fn emit_fixed_array_return_arm(&mut self, value: &ir::Value) {
        let ty = self.return_ty.clone();
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.emit_guards(condition);
                let condition_c = self.value(condition);
                self.push(&format!("    if ({condition_c}) {{"));
                let saved = self.shadow_enter_arms(then_value);
                self.shadow_push_arm(1);
                self.emit_fixed_array_return_arm(then_value);
                self.shadow_pop_arm();
                self.push("    } else {");
                self.shadow_push_arm(2);
                self.emit_fixed_array_return_arm(else_value);
                self.shadow_pop_arm();
                self.shadow_leave(saved);
                self.push("    }");
            }
            ValueKind::ArrayLit { elements, fill } => {
                let destination = super::function::ArrayTarget::parameter(
                    "__cl_ret",
                    self.array_param_bytes("__cl_ret", &ty),
                );
                self.emit_array_assign_to(&destination, &ty, elements, fill, true);
            }
            ValueKind::Place(_)
            | ValueKind::Member { .. }
            | ValueKind::Index { .. }
            | ValueKind::Temp(_)
            | ValueKind::Materialize { .. } => {
                // The statement store core already copies every extent by
                // bytes, releases the (empty) destination first when the type
                // owns elements, and empties the source once. A projected row
                // (`m()[i]`) takes the same path: the source address is the
                // projected element and the arm walk empties exactly that row.
                // A resolved conditional arm is a temporary (or a deferred
                // carrier), and C cannot assign an array, so the same copy core
                // fills the hidden out-parameter from its bytes. The caller's
                // destination is the hidden out-parameter, never the source, so
                // `reads_target` is fixed false.
                let destination = super::function::ArrayTarget::parameter(
                    "__cl_ret",
                    self.array_param_bytes("__cl_ret", &ty),
                );
                self.emit_fixed_array_assign_to(&destination, &ty, value, false, false);
            }
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                // A returned fixed-array call writes straight into the same
                // destination the enclosing function returns through. The
                // callable field's receiver is guarded exactly as an argument
                // is, so a runtime receiver index traps before the call.
                if let Some(receiver) = receiver.as_deref() {
                    self.emit_guards(receiver);
                }
                for arg in args {
                    self.emit_guards(arg);
                }
                let call = self.call_with_destination(
                    callee,
                    &self.value_call_type_args(value, type_args),
                    args,
                    receiver.as_deref(),
                    "__cl_ret",
                );
                self.push(&format!("    {call};"));
            }
            ValueKind::ClosureCall { callable, args } => {
                // A returned fixed-array closure call writes straight into the
                // caller's out-parameter, after the environment and the
                // lambda's own arguments.
                self.emit_guards(callable);
                for arg in args {
                    self.emit_guards(arg);
                }
                let call = self.closure_call_with_destination(callable, args, Some("__cl_ret"));
                self.push(&format!("    {call};"));
            }
            _ => {
                // A form other than a literal or a place has no C array value
                // to copy. Keep the generic store, so an unsupported form fails
                // the C compiler loudly rather than silently leaving the
                // caller's destination untouched.
                self.emit_guards(value);
                let lowered = self.value(value);
                self.push(&format!("    __cl_ret = {lowered};"));
            }
        }
    }

    /// Writes the function-end cleanup ladder.
    ///
    /// Only rungs an early edge (or the chain from one) reaches are emitted:
    /// an edge that ran its scopes inline leaves its outer rungs unreachable,
    /// and a defined-but-unused label fails the strict build. The planning
    /// pass, which writes nothing, still walks every rung so the local names a
    /// rung's cleanup allocates keep the same numbering they have in the
    /// emitted output. The chain runs through the emitted rungs in order and
    /// ends at the function tail.
    pub(super) fn emit_ladder(&mut self) {
        let rungs = self.rungs.clone();
        let Some(function) = self.function else {
            return;
        };
        // Each rung continues at the rung of its nearest enclosing scope that
        // has one, never at a sibling's rung that merely sorts next. A rung is
        // written when an edge enters it or an inner written rung continues
        // at it.
        let parent_rung = |scope: usize| -> Option<usize> {
            let mut current = function.scopes[scope].parent;
            while let Some(candidate) = current {
                if rungs.contains(&candidate) {
                    return Some(candidate);
                }
                current = function.scopes[candidate].parent;
            }
            None
        };
        let emitted: Vec<usize> = if self.suppress_output {
            rungs.clone()
        } else {
            let mut live: BTreeSet<usize> = rungs
                .iter()
                .copied()
                .filter(|scope| self.used_rung_labels.contains(&self.labels[scope]))
                .collect();
            if live.is_empty() {
                return;
            }
            let mut work: Vec<usize> = live.iter().copied().collect();
            while let Some(scope) = work.pop() {
                if let Some(parent) = parent_rung(scope) {
                    if live.insert(parent) {
                        work.push(parent);
                    }
                }
            }
            rungs.iter().copied().filter(|scope| live.contains(scope)).collect()
        };
        for (index, scope) in emitted.iter().enumerate() {
            let label = self.labels[scope];
            self.emit_line_for_scope(*scope);
            self.push(&format!("__cl_c{label}:"));
            let actions = self.scope_actions.get(scope).cloned().unwrap_or_default();
            // A ladder rung sits at the function level, outside any loop or
            // switch, so its copies have no ambient edge context. A scope whose
            // deferred bodies carry an out-edge never takes a rung (the rung
            // filter keeps it inline).
            if let Some(recorder) = self.shadow.as_mut() {
                recorder.rung = Some(*scope);
            }
            self.emit_actions(&actions, *scope, FlowContext::default());
            if let Some(recorder) = self.shadow.as_mut() {
                recorder.rung = None;
            }
            let _ = index;
            if let Some(next) = parent_rung(*scope).filter(|parent| emitted.contains(parent)) {
                let next = self.labels[&next];
                self.push(&format!("    goto __cl_c{next};"));
            } else if self.return_ty.is_fixed_array() {
                // The result already sits in the caller's out-parameter and
                // the function is `void`, so the ladder ends with a bare return.
                self.push("    return;");
            } else if let Some(result) = self.result_var.clone() {
                self.push(&format!("    return {result};"));
            } else {
                self.push("    return;");
            }
        }
    }

    /// Writes a final return so a non-void function never falls off its end.
    ///
    /// Every reachable path already returns; this line only satisfies the C
    /// compiler's return-type analysis when the last emitted block ends with a
    /// `goto` into the ladder.
    pub(super) fn emit_closing_return(&mut self) {
        // A fixed-array return lowers to a `void` function, so it may fall off
        // the end like any other `void` function.
        if self.return_ty.is_void() || self.return_ty.is_fixed_array() {
            return;
        }
        if let Some(result) = self.result_var.clone() {
            self.push(&format!("    return {result};"));
            return;
        }
        let value = self.empty_return_value();
        self.push(&format!("    return {value};"));
    }

    /// The C empty-state value of the declared return type.
    ///
    /// A handle, raw pointer, `cstring`, or func value is the null literal; a
    /// view or struct is its all-zero brace form; a slice is its zero struct;
    /// every scalar is `0`.
    fn empty_return_value(&self) -> String {
        let ret = self.return_ty.clone();
        match &ret.kind {
            TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString | TyKind::Func(_) => {
                self.null_literal().to_owned()
            }
            // A view returns its zero value through the helper emitted with the
            // view typedefs; the C99-subset contract forbids a compound literal.
            TyKind::Str | TyKind::StaticStr => format!(
                "{}()",
                super::types::zero_view_helper(&ret).unwrap_or_else(|| "0".to_owned())
            ),
            TyKind::Array { extents, .. } if extents.iter().any(Option::is_none) => format!(
                "{}()",
                super::types::zero_view_helper(&ret).unwrap_or_else(|| "0".to_owned())
            ),
            // An owned struct returns its zero value through the helper
            // emitted with its definition; the C99-subset contract forbids a
            // compound literal.
            TyKind::Struct(..) => format!(
                "cl_zero_{}()",
                super::types::c_type(&ret, self.types)
            ),
            _ => "0".to_owned(),
        }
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

/// The immediate dominator of every block the entry reaches (the entry is its
/// own), by the iterative algorithm of Cooper, Harvey and Kennedy over the
/// reverse postorder.
fn immediate_dominators(function: &ir::Function) -> Vec<Option<BlockId>> {
    let count = function.blocks.len();
    let mut order: Vec<BlockId> = Vec::new();
    let mut seen = vec![false; count];
    let mut stack: Vec<(BlockId, usize)> = vec![(function.entry, 0)];
    if function.entry < count {
        seen[function.entry] = true;
    }
    while let Some((block, next)) = stack.pop() {
        let targets = successors(&function.blocks[block].terminator);
        if next < targets.len() {
            stack.push((block, next + 1));
            let target = targets[next];
            if target < count && !seen[target] {
                seen[target] = true;
                stack.push((target, 0));
            }
        } else {
            order.push(block);
        }
    }
    order.reverse();
    let mut rank = vec![usize::MAX; count];
    for (position, block) in order.iter().enumerate() {
        rank[*block] = position;
    }
    let mut predecessors: Vec<Vec<BlockId>> = vec![Vec::new(); count];
    for block in &order {
        for target in successors(&function.blocks[*block].terminator) {
            if target < count {
                predecessors[target].push(*block);
            }
        }
    }
    let mut idoms: Vec<Option<BlockId>> = vec![None; count];
    if function.entry >= count {
        return idoms;
    }
    idoms[function.entry] = Some(function.entry);
    let mut changed = true;
    while changed {
        changed = false;
        for block in order.iter().skip(1) {
            let mut chosen: Option<BlockId> = None;
            for pred in &predecessors[*block] {
                if idoms[*pred].is_none() {
                    continue;
                }
                chosen = Some(match chosen {
                    None => *pred,
                    Some(other) => {
                        let (mut left, mut right) = (*pred, other);
                        while left != right {
                            while rank[left] > rank[right] {
                                left = idoms[left].unwrap_or(function.entry);
                            }
                            while rank[right] > rank[left] {
                                right = idoms[right].unwrap_or(function.entry);
                            }
                        }
                        left
                    }
                });
            }
            if chosen.is_some() && idoms[*block] != chosen {
                idoms[*block] = chosen;
                changed = true;
            }
        }
    }
    idoms
}

/// True when block `dominator` dominates block `block`.
fn dominates(idoms: &[Option<BlockId>], dominator: BlockId, block: BlockId) -> bool {
    let mut current = block;
    loop {
        if current == dominator {
            return true;
        }
        match idoms.get(current).copied().flatten() {
            Some(parent) if parent != current => current = parent,
            _ => return false,
        }
    }
}

/// The immediate dominators of every block reachable from any of `roots`,
/// over a virtual root that precedes them all (the virtual root has index
/// `function.blocks.len()`; a root's immediate dominator is that index).
fn dominators_from(function: &ir::Function, roots: &[BlockId]) -> Vec<Option<BlockId>> {
    let count = function.blocks.len();
    let virtual_root = count;
    let successors_of = |block: BlockId| -> Vec<BlockId> {
        if block == virtual_root {
            roots.iter().copied().filter(|root| *root < count).collect()
        } else {
            successors(&function.blocks[block].terminator).into_iter().filter(|target| *target < count).collect()
        }
    };
    let mut order: Vec<BlockId> = Vec::new();
    let mut seen = vec![false; count + 1];
    seen[virtual_root] = true;
    let mut stack: Vec<(BlockId, usize)> = vec![(virtual_root, 0)];
    while let Some((block, next)) = stack.pop() {
        let targets = successors_of(block);
        if next < targets.len() {
            stack.push((block, next + 1));
            let target = targets[next];
            if !seen[target] {
                seen[target] = true;
                stack.push((target, 0));
            }
        } else {
            order.push(block);
        }
    }
    order.reverse();
    let mut rank = vec![usize::MAX; count + 1];
    for (position, block) in order.iter().enumerate() {
        rank[*block] = position;
    }
    let mut predecessors: Vec<Vec<BlockId>> = vec![Vec::new(); count + 1];
    for block in &order {
        for target in successors_of(*block) {
            predecessors[target].push(*block);
        }
    }
    let mut idoms: Vec<Option<BlockId>> = vec![None; count + 1];
    idoms[virtual_root] = Some(virtual_root);
    let mut changed = true;
    while changed {
        changed = false;
        for block in order.iter().skip(1) {
            let mut chosen: Option<BlockId> = None;
            for pred in &predecessors[*block] {
                if idoms[*pred].is_none() {
                    continue;
                }
                chosen = Some(match chosen {
                    None => *pred,
                    Some(other) => {
                        let (mut left, mut right) = (*pred, other);
                        while left != right {
                            while rank[left] > rank[right] {
                                left = idoms[left].unwrap_or(virtual_root);
                            }
                            while rank[right] > rank[left] {
                                right = idoms[right].unwrap_or(virtual_root);
                            }
                        }
                        left
                    }
                });
            }
            if chosen.is_some() && idoms[*block] != chosen {
                idoms[*block] = chosen;
                changed = true;
            }
        }
    }
    idoms
}
