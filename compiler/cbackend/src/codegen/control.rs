//! Structured C control-flow emission.
//!
//! The ownership fixpoint runs on a flat block graph, so the graph alone says
//! only that one block jumps to another. The checker also records the shape a
//! branch came from, and this module follows that shape to print C `if`,
//! `while`, `do ... while`, `for`, and `switch` statements. A branch with no
//! recorded shape is printed as a label plus `goto`.
//!
//! # Planning and emitting labels
//!
//! Structured emission removes most labels, but a surviving `goto` needs a
//! label printed before the block it names. Because a forward `goto` may point
//! at a block that has not printed yet, the emitter walks the body twice. The
//! first walk suppresses output and records the labels the surviving `goto`s
//! need; the second walk prints the body with those labels already known.
//!
//! # Loop forms
//!
//! A `while` and a `for` enter at the branch block that tests the condition, so
//! the emitter follows the branch in place. A `do ... while` enters at its
//! body, so its test runs after the body; the emitter recognizes that entry
//! from the loop table and prints the body before the test. A `for` step lives
//! in its own block, printed as the third clause of the C `for`.

use std::collections::BTreeSet;

use clc_ir::graph;
use clc_ir::graph::{BlockId, BranchShape, LoopKind, Statement, Terminator, Value};

use super::ctree::expr::{CExpr, PrefixToken};
use super::ctree::ident::{CIdent, CTypeName};
use super::ctree::stmt::{CClause, CStmt};
use super::ctree::ty::{CDeclarator, CType};
use super::Emitter;

/// The enclosing `break` and `continue` targets while a region is emitted.
#[derive(Clone, Copy, Default)]
pub(super) struct FlowContext {
    /// Where a `continue` edge goes: a loop head, step, or condition block.
    continue_target: Option<BlockId>,
    /// Where a `break` edge goes: the innermost loop or switch exit.
    break_target: Option<BlockId>,
}

impl FlowContext {
    /// A context inside a loop body.
    fn in_loop(self, continue_target: BlockId, break_target: BlockId) -> Self {
        Self {
            continue_target: Some(continue_target),
            break_target: Some(break_target),
        }
    }

    /// A context inside a `switch` arm, which keeps the enclosing loop.
    fn in_switch(self, break_target: BlockId) -> Self {
        Self {
            break_target: Some(break_target),
            ..self
        }
    }
}

/// What a `goto` edge becomes once the surrounding structure is known.
enum Jump {
    /// A `continue` to the enclosing loop's next test.
    Continue,
    /// A `break` out of the enclosing loop or switch.
    Break,
    /// The edge reconverges with the enclosing construct.
    Fallthrough,
    /// The edge enters a structured loop, named by its branch block.
    Loop(BlockId),
    /// No surrounding construct absorbs the edge; print a label and `goto`.
    Plain,
}

/// The test of a loop whose condition needs statements of its own.
struct LoopTest<'v> {
    /// The block whose terminator tests the condition.
    branch: BlockId,
    /// The first block of the condition; `branch` when it has no other.
    header: BlockId,
    /// The tested condition.
    condition: &'v Value,
    /// The jump targets inside the loop.
    inner: FlowContext,
    /// The jump targets around the loop.
    outer: FlowContext,
}

impl<'a> Emitter<'a> {
    /// Emits the function body and its cleanup ladder as structured C.
    ///
    /// The first walk keeps no output and records the surviving `goto` labels;
    /// the second walk writes the body with those labels known.
    pub(super) fn emit_structured_body(
        &mut self,
        function: &'a graph::Function,
        has_cleanup: bool,
    ) {
        self.prepare_regions(function);
        self.pending_labels.clear();
        self.sink.discard(true);
        self.emit_walk(function, has_cleanup);
        self.sink.discard(false);
        self.emit_walk(function, has_cleanup);
    }

    /// Walks the whole body once and adds its statements.
    ///
    /// Only the labels an earlier walk recorded, the names it took and the
    /// loop table outlive a walk.
    fn emit_walk(&mut self, function: &'a graph::Function, has_cleanup: bool) {
        self.emitted.clear();
        self.defer_copies.clear();
        self.active_defers.clear();
        self.label_copy = 0;
        self.copy_region = None;
        self.copy_exit = None;
        self.used_rung_labels.clear();
        self.deferred_result_store = false;
        self.emit_regions(function, has_cleanup);
        self.emit_closing_return();
    }

    /// Records the reachable blocks and the entry of every structured loop.
    fn prepare_regions(&mut self, function: &'a graph::Function) {
        self.reachable = super::cleanup::reachable_blocks(function);
        self.loop_entry.clear();
        for block in &function.blocks {
            if let Terminator::Branch {
                shape: BranchShape::Loop { kind, header, body, .. },
                ..
            } = &block.terminator
            {
                // A `while`/`for` is entered at its test header; a `do ... while`
                // is entered at its body, because its test runs after the body.
                let entry = if *kind == LoopKind::DoWhile {
                    *body
                } else {
                    *header
                };
                self.loop_entry.insert(entry, block.id);
            }
        }
    }

    /// Emits the reachable body and then the cleanup ladder.
    fn emit_regions(&mut self, function: &'a graph::Function, has_cleanup: bool) {
        let empty = BTreeSet::new();
        let ctx = FlowContext::default();
        self.emit_flow(function, function.entry, &empty, ctx);
        // A `for ... in` loop and a `Plain` branch keep the flat form, so some
        // reachable blocks are reached only by a `goto`; print them as labelled
        // blocks in a stable order.
        for id in 0..function.blocks.len() {
            if self.reachable.contains(&id) && !self.emitted.contains(&id) {
                self.emit_flow(function, id, &empty, ctx);
            }
        }
        if has_cleanup {
            self.emit_ladder();
        }
    }

    /// Emits a deferred block's closure at its cleanup activation.
    ///
    /// A deferred block is reached only through the cleanup actions, not from
    /// the function entry. The copy walks only the body's own block range:
    /// an edge that leaves the body (a `break` or `continue`) is classified
    /// against the ambient context instead of dragging the enclosing flow
    /// into the copy. Every cleanup activation emits its own copy: the walk
    /// runs with a copy-local printed-block set (so an earlier activation's
    /// set cannot suppress it) and the activation's label namespace (so copies
    /// do not collide on function-scoped C labels).
    ///
    /// A body with a branch that has no structured form prints as several
    /// labelled pieces, and its last block need not be the last one printed:
    /// there the end of the body jumps past the pieces that follow it, to a
    /// label after the copy.
    pub(super) fn emit_closure(
        &mut self,
        function: &'a graph::Function,
        root: BlockId,
        end: BlockId,
        activation: u32,
        ctx: FlowContext,
    ) {
        let mut closure = super::cleanup::closure_from(function, root);
        closure.retain(|id| *id >= root && *id < end);
        let saved_reachable = std::mem::replace(&mut self.reachable, closure.clone());
        let saved_emitted = std::mem::take(&mut self.emitted);
        let saved_label_copy = self.label_copy;
        let saved_region = self.copy_region;
        let saved_exit = self.copy_exit.take();
        self.label_copy = activation;
        self.copy_region = Some((root, end));
        let in_pieces = closure
            .iter()
            .any(|id| matches!(function.blocks[*id].terminator, Terminator::Branch { shape: BranchShape::Plain, .. }));
        self.copy_exit = in_pieces.then(|| (CIdent::deferred_end(root, activation), false));
        let empty = BTreeSet::new();
        self.emit_flow(function, root, &empty, ctx);
        for id in 0..function.blocks.len() {
            if closure.contains(&id) && !self.emitted.contains(&id) {
                self.emit_flow(function, id, &empty, ctx);
            }
        }
        if let Some((exit, true)) = std::mem::replace(&mut self.copy_exit, saved_exit) {
            self.statement(CStmt::label(exit));
            self.statement(CStmt::block(4, Vec::new()));
        }
        self.copy_region = saved_region;
        self.label_copy = saved_label_copy;
        self.emitted = saved_emitted;
        self.reachable = saved_reachable;
    }

    /// Emits one block followed by the structured constructs that reach from it.
    ///
    /// `stop` holds the blocks that end the current linear chain, such as the
    /// join of an `if`; `ctx` carries the enclosing loop and switch targets.
    fn emit_flow(
        &mut self,
        function: &'a graph::Function,
        start: BlockId,
        stop: &BTreeSet<BlockId>,
        ctx: FlowContext,
    ) {
        let mut current = start;
        loop {
            if stop.contains(&current) || !self.reachable.contains(&current) {
                return;
            }
            if !self.emitted.insert(current) {
                return;
            }
            self.emit_block_label(function.entry, current);
            let jump_out = match &function.blocks[current].terminator {
                Terminator::Goto(target) => matches!(
                    self.classify_jump(*target, stop, ctx),
                    Jump::Break | Jump::Continue
                ),
                _ => false,
            };
            let (jump, deferred_inline) = self.emit_block_body(function, current, jump_out, ctx);
            let (terminator, span) = {
                let block = &function.blocks[current];
                (&block.terminator, block.terminator_span)
            };
            match terminator {
                Terminator::Goto(target) => match self.classify_jump(*target, stop, ctx) {
                    Jump::Continue => {
                        self.statement(CStmt::continue_loop(4));
                        return;
                    }
                    Jump::Break => {
                        self.statement(CStmt::break_loop(4));
                        return;
                    }
                    Jump::Fallthrough => return,
                    Jump::Loop(branch) => current = self.emit_loop(function, branch, ctx),
                    Jump::Plain => {
                        self.emit_goto(*target);
                        return;
                    }
                },
                Terminator::Branch {
                    condition,
                    on_true,
                    on_false,
                    shape,
                } => match shape {
                    BranchShape::If { join } => {
                        self.emit_conditional(
                            function, span, condition, *on_true, *on_false, *join, stop, ctx,
                        );
                        current = *join;
                    }
                    BranchShape::Loop { .. } => current = self.emit_loop(function, current, ctx),
                    BranchShape::Plain => {
                        self.emit_plain_branch(span, condition, *on_true, *on_false);
                        return;
                    }
                },
                Terminator::Switch {
                    value,
                    arms,
                    default,
                    join,
                } => {
                    self.emit_switch(function, span, value, arms, *default, *join, ctx);
                    current = *join;
                }
                Terminator::Return { value, releases } => {
                    let site = clc_ir::concrete::OperandSite {
                        block: current,
                        position: clc_ir::concrete::Position::Terminator,
                        path: Vec::new(),
                    };
                    let outer = self.return_site.replace(site);
                    self.emit_return(
                        span,
                        value.as_ref(),
                        releases,
                        jump,
                        &deferred_inline,
                        ctx,
                    );
                    self.return_site = outer;
                    return;
                }
                Terminator::Unreachable => {
                    // Only a block that another piece follows has to jump.
                    let last = self.reachable.is_subset(&self.emitted);
                    if let Some((exit, named)) = self.copy_exit.as_mut().filter(|_| !last) {
                        *named = true;
                        let jump = CStmt::goto(4, exit.clone());
                        self.statement(jump);
                    }
                    return;
                }
            }
        }
    }

    /// Prints a label for a block a surviving `goto` reaches in its namespace.
    fn emit_block_label(&mut self, entry: BlockId, id: BlockId) {
        let namespace = self.label_namespace(id);
        if id != entry && self.pending_labels.contains(&(id, namespace)) {
            self.statement(CStmt::label(self.block_label(id)));
        }
    }

    /// The label namespace of a block in the active deferred copy.
    ///
    /// A copy's own blocks (`label_copy` ordinal) take a suffixed namespace so
    /// copies never collide. Every other target belongs to the main-body walk
    /// and keeps the plain spelling, because the main walk prints its label.
    fn label_namespace(&self, id: BlockId) -> u32 {
        match self.copy_region {
            Some((root, end)) if self.label_copy > 0 && id >= root && id < end => self.label_copy,
            _ => 0,
        }
    }

    /// The C label spelling of a block.
    ///
    /// Plain `__cl_b<N>` labels belong to the main-body walk. A block inside
    /// the active deferred copy's own range takes the copy's suffixed
    /// namespace; a target outside that range is a main-flow block the main
    /// walk labels, so its `goto` keeps the plain spelling. Labels are
    /// function-scoped, so a copy must never re-use the main walk's name for a
    /// block it prints itself.
    fn block_label(&self, id: BlockId) -> CIdent {
        let copy = self.label_namespace(id);
        CIdent::block_label(id, (copy != 0).then_some(copy))
    }

    /// Classifies a `goto` edge against the surrounding structure.
    fn classify_jump(
        &self,
        target: BlockId,
        stop: &BTreeSet<BlockId>,
        ctx: FlowContext,
    ) -> Jump {
        if ctx.continue_target == Some(target) {
            return Jump::Continue;
        }
        if ctx.break_target == Some(target) {
            return Jump::Break;
        }
        if stop.contains(&target) {
            return Jump::Fallthrough;
        }
        if let Some(branch) = self.loop_entry.get(&target) {
            return Jump::Loop(*branch);
        }
        Jump::Plain
    }

    /// Prints a surviving `goto` and records the label it needs.
    fn emit_goto(&mut self, target: BlockId) {
        let jump = self.goto_block(target);
        self.statement(jump);
    }

    /// The `goto` to a block, whose label the next walk prints.
    fn goto_block(&mut self, target: BlockId) -> CStmt {
        self.pending_labels.insert((target, self.label_namespace(target)));
        CStmt::goto(4, self.block_label(target))
    }

    /// Prints a branch with no structured form as a label-and-`goto` pair.
    fn emit_plain_branch(
        &mut self,
        span: clc_ir::span::Span,
        condition: &Value,
        on_true: BlockId,
        on_false: BlockId,
    ) {
        self.emit_statement_line(span);
        let condition = self.value(condition);
        let [taken, other] = [on_true, on_false].map(|target| self.goto_block(target));
        self.statement(CStmt::short_branch(4, condition, taken, Some(other)));
    }

    /// Prints an `if`/`else` and lets the caller continue at the join.
    #[allow(clippy::too_many_arguments)]
    fn emit_conditional(
        &mut self,
        function: &'a graph::Function,
        span: clc_ir::span::Span,
        condition: &Value,
        on_true: BlockId,
        on_false: BlockId,
        join: BlockId,
        stop: &BTreeSet<BlockId>,
        ctx: FlowContext,
    ) {
        self.emit_statement_line(span);
        let condition = self.value(condition);
        let mut inner = stop.clone();
        inner.insert(join);
        let then_body = self.flow_body(function, on_true, &inner, ctx);
        let else_body = (on_false != join).then(|| self.flow_body(function, on_false, &inner, ctx));
        self.statement(CStmt::branch(4, condition, then_body, else_body));
    }

    /// The statements of the flow from `start`, as a body of their own.
    fn flow_body(&mut self, function: &'a graph::Function, start: BlockId, stop: &BTreeSet<BlockId>, ctx: FlowContext) -> Vec<CStmt> {
        self.nested(|emitter| emitter.emit_flow(function, start, stop, ctx))
    }

    /// Prints a structured loop and returns its exit block.
    fn emit_loop(
        &mut self,
        function: &'a graph::Function,
        branch: BlockId,
        ctx: FlowContext,
    ) -> BlockId {
        let Terminator::Branch {
            condition,
            shape: BranchShape::Loop {
                kind,
                header,
                body,
                exit,
                step,
            },
            ..
        } = &function.blocks[branch].terminator
        else {
            // Only a shaped loop branch reaches here; the fallback keeps the
            // emitter total without inventing a form.
            return branch;
        };
        let (kind, header, body, exit) = (*kind, *header, *body, *exit);
        let step = *step;
        // The branch block is the printed loop header, so it is never printed
        // as a separate labelled block.
        self.emitted.insert(branch);
        self.emit_statement_line(function.blocks[branch].terminator_span);
        // A check-test condition stores its temporaries and emits its planned
        // checks before every test, so the test moves into the structured loop
        // body. A condition lowered into explicit check blocks starts at
        // `header` and joins at the shaped branch block before testing.
        let tested_in_body = header != branch || !function.blocks[branch].statements.is_empty();
        let mut body_stop = BTreeSet::from([exit]);
        // A `for` step runs before each test in the C `for` header, and a
        // `continue` reaches it there.
        let continue_target = match kind {
            LoopKind::For => step.unwrap_or(header),
            LoopKind::While | LoopKind::DoWhile => header,
        };
        let inner = ctx.in_loop(continue_target, exit);
        let test = LoopTest {
            branch,
            header,
            condition,
            inner,
            outer: ctx,
        };
        match kind {
            LoopKind::While if tested_in_body => {
                let loop_body = self.nested(|emitter| {
                    emitter.emit_loop_test(function, &test, 4);
                    emitter.emit_flow(function, body, &body_stop, inner);
                });
                self.statement(CStmt::while_loop(4, CExpr::integer(1), loop_body));
            }
            LoopKind::While => {
                let condition = self.value(condition);
                let loop_body = self.flow_body(function, body, &body_stop, inner);
                self.statement(CStmt::while_loop(4, condition, loop_body));
            }
            LoopKind::DoWhile => {
                // A `do` body falls into its test at `header`; the continue
                // edge reaches the same block, so both are handled by the loop
                // context and the block is never printed on its own.
                body_stop.extend([header, branch]);
                if tested_in_body {
                    self.emit_flag_first_loop(function, &test, body, &body_stop);
                } else {
                    let loop_body = self.flow_body(function, body, &body_stop, inner);
                    let condition = self.value(condition);
                    self.statement(CStmt::do_loop(4, loop_body, condition));
                }
            }
            LoopKind::For => {
                let step_c = step.and_then(|step| self.for_step(function, step));
                let condition = (!tested_in_body).then(|| self.value(condition));
                let loop_body = self.nested(|emitter| {
                    if tested_in_body {
                        emitter.emit_loop_test(function, &test, 4);
                    }
                    emitter.emit_flow(function, body, &body_stop, inner);
                });
                self.statement(CStmt::for_loop(4, None, condition, step_c, loop_body));
                if let Some(step) = step {
                    self.emitted.insert(step);
                }
            }
        }
        exit
    }

    /// Emits the test of a loop inside its body: the condition's own blocks
    /// and statements, then the `break` that ends the loop.
    fn emit_loop_test(&mut self, function: &'a graph::Function, test: &LoopTest<'_>, indent: usize) {
        if test.header != test.branch {
            self.emit_flow(function, test.header, &BTreeSet::from([test.branch]), test.inner);
        }
        let _ = self.emit_block_body(function, test.branch, false, test.outer);
        let failed = CExpr::prefix(PrefixToken::Not, CExpr::group(self.value(test.condition)));
        self.statement(CStmt::short_branch(indent, failed, CStmt::break_loop(indent), None));
    }

    /// Prints a `do ... while` loop whose test needs statements of its own.
    ///
    /// The check-test statements must run before every test. A `do`/`while`
    /// test would sit after a `continue` and read stale temporaries, so the
    /// loop is flag-first: the first iteration skips the test, and every later
    /// iteration reaches it at the top of the loop, where the fall-through and
    /// every `continue` land.
    fn emit_flag_first_loop(&mut self, function: &'a graph::Function, test: &LoopTest<'_>, body: BlockId, stop: &BTreeSet<BlockId>) {
        let first = self.unique_local("__cl_first");
        self.block(4, |emitter| {
            let flag = CDeclarator::named(CType::name(CTypeName::builtin("i32")), first.clone());
            emitter.statement(CStmt::declaration(8, flag, Some(CExpr::integer(0))));
            let first = CExpr::name(first);
            let loop_body = emitter.nested(|emitter| {
                let test_body = emitter.nested(|emitter| emitter.emit_loop_test(function, test, 16));
                emitter.statement(CStmt::branch(12, first.clone(), test_body, None));
                emitter.assign(12, first, CExpr::integer(1));
                emitter.emit_flow(function, body, stop, test.inner);
            });
            emitter.statement(CStmt::endless_loop(8, loop_body));
        });
    }

    /// The assignments of a `for` step as one C comma expression.
    fn for_step(&self, function: &'a graph::Function, step: BlockId) -> Option<CExpr> {
        function.blocks[step]
            .statements
            .iter()
            .filter_map(|instr| match &instr.statement {
                // A value-position integer update keeps its unsigned
                // read-once, write-once form inside the header.
                Statement::Assign { target, value } => Some(match self.integer_update(value) {
                    Some(update) => self.update_fill_expression(target, &update),
                    None => CExpr::assign(self.place(target), self.value(value)),
                }),
                _ => None,
            })
            .reduce(CExpr::comma)
    }

    /// Prints a C `switch` over the arm blocks, preserving IR fallthrough.
    fn emit_switch(
        &mut self,
        function: &'a graph::Function,
        span: clc_ir::span::Span,
        value: &Value,
        arms: &[(Value, BlockId)],
        default: BlockId,
        join: BlockId,
        ctx: FlowContext,
    ) {
        self.emit_statement_line(span);
        let value = self.value(value);
        let mut targets: Vec<(Option<&Value>, BlockId)> =
            arms.iter().map(|(label, block)| (Some(label), *block)).collect();
        // A switch with no written default uses the join as its no-match edge,
        // so there is no default clause to print.
        if default != join {
            targets.push((None, default));
        }
        targets.sort_by_key(|(_, block)| *block);
        let mut stop: BTreeSet<BlockId> = targets.iter().map(|(_, block)| *block).collect();
        stop.insert(join);
        let inner = ctx.in_switch(join);
        let last = targets.len().saturating_sub(1);
        let mut clauses = Vec::with_capacity(targets.len());
        for (index, (label, block)) in targets.into_iter().enumerate() {
            let label = label.map(|label| self.value(label));
            // The arm's own chain ends at any other arm or the join. A jump to
            // another arm is IR fallthrough, so it is left to the next `case`.
            let mut arm_stop = stop.clone();
            arm_stop.remove(&block);
            let body = self.flow_body(function, block, &arm_stop, inner);
            // GCC and Clang recognize the clause's comment as an intentional
            // fallthrough. It silences `-Werror=implicit-fallthrough` when an
            // arm reaches the next clause and is inert when the arm exited.
            clauses.push(CClause::new(4, label, body, index < last));
        }
        self.statement(CStmt::switch(4, value, clauses));
    }
}
