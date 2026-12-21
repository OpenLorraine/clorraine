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

use clc_front::backend::ir::{
    self, BlockId, BranchShape, LoopKind, Statement, Terminator, Value, ValueKind,
};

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

impl<'a> Emitter<'a> {
    /// Emits the function body and its cleanup ladder as structured C.
    ///
    /// The first walk runs with output suppressed to record the surviving
    /// `goto` labels; the second walk prints the body with those labels known.
    pub(super) fn emit_structured_body(
        &mut self,
        function: &'a ir::Function,
        has_cleanup: bool,
    ) {
        self.prepare_regions(function);
        self.prefilled_materializations.clear();
        self.value_aliases.clear();
        self.pending_labels.clear();
        self.suppress_output = true;
        self.reset_statement_lines();
        self.emitted.clear();
        self.defer_copies.clear();
        self.active_defers.clear();
        self.label_copy = 0;
        self.copy_region = None;
        self.used_rung_labels.clear();
        self.deferred_result_store = false;
        self.emit_regions(function, has_cleanup);
        self.suppress_output = false;
        self.end_statement_lines();
        self.emitted.clear();
        self.defer_copies.clear();
        self.active_defers.clear();
        self.label_copy = 0;
        self.copy_region = None;
        self.used_rung_labels.clear();
        self.deferred_result_store = false;
        self.reset_statement_lines();
        self.emit_regions(function, has_cleanup);
        self.end_statement_lines();
    }

    /// Records the reachable blocks and the entry of every structured loop.
    fn prepare_regions(&mut self, function: &'a ir::Function) {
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

    /// Emits a `while` header and its per-iteration test.
    ///
    /// A condition whose right `&&` operand contains a materialization cannot
    /// ride one C test: the fill is a statement, and the deferred comma form
    /// triggers GCC's sequence-point warning on a callable receiver. The two
    /// operands become two tests in the unconditional loop body, which keeps
    /// the left-to-right short-circuit order and gives the right side a
    /// statement position before its own test.
    fn emit_while_header(&mut self, condition: &Value) {
        self.prefilled_materializations.clear();
        self.value_aliases.clear();
        self.prefill_branch_depth = 0;
        if let ValueKind::Binary {
            op: clc_front::backend::ast::BinaryOp::LogicalAnd,
            left,
            right,
        } = &condition.kind
        {
            if ir::value_has_materialize(right) {
                self.push("    while (1) {");
                self.emit_guards(left);
                let left_c = self.value(left);
                self.push(&format!("    if (!({left_c})) break;"));
                self.prefill_loop_condition_materializations(right);
                self.emit_guards(right);
                let right_c = self.value(right);
                self.push(&format!("    if (!({right_c})) break;"));
                return;
            }
        }
        if ir::value_needs_guards(condition) {
            // The guard has to run before every test, so the test moves into
            // the body and the header becomes unconditional.
            self.push("    while (1) {");
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("    if (!({condition_c})) break;"));
        } else {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("    while ({condition_c}) {{"));
        }
    }

    /// Stores a flat loop header's `left && right` condition into `target`
    /// in two steps when the right side fills a temporary.
    ///
    /// This is the structured `while` header's split: the left operand is
    /// stored and tested first, and only on the path that evaluates the right
    /// side are its fills run as statements, so no fill nests inside a
    /// callable designator (GCC 15 reports that as a sequence-point
    /// violation). Returns false when the value does not have that shape.
    pub(super) fn emit_split_condition_store(&mut self, target: &str, value: &Value) -> bool {
        let ValueKind::Binary {
            op: clc_front::backend::ast::BinaryOp::LogicalAnd,
            left,
            right,
        } = &value.kind
        else {
            return false;
        };
        if !ir::value_has_materialize(right) {
            return false;
        }
        self.prefilled_materializations.clear();
        self.value_aliases.clear();
        self.prefill_branch_depth = 0;
        self.emit_guards(left);
        let left_c = self.value(left);
        self.push(&format!("    {target} = {left_c};"));
        self.push(&format!("    if ({target}) {{"));
        self.prefill_loop_condition_materializations(right);
        self.emit_guards(right);
        let right_c = self.value(right);
        self.push(&format!("    {target} = {right_c};"));
        self.push("    }");
        self.prefilled_materializations.clear();
        self.value_aliases.clear();
        true
    }

    /// Emits the reachable body and then the cleanup ladder.
    fn emit_regions(&mut self, function: &'a ir::Function, has_cleanup: bool) {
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
    pub(super) fn emit_closure(
        &mut self,
        function: &'a ir::Function,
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
        self.label_copy = activation;
        self.copy_region = Some((root, end));
        let empty = BTreeSet::new();
        self.emit_flow(function, root, &empty, ctx);
        for id in 0..function.blocks.len() {
            if closure.contains(&id) && !self.emitted.contains(&id) {
                self.emit_flow(function, id, &empty, ctx);
            }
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
        function: &'a ir::Function,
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
            // A flat branch on a temporary is a loop header whose condition
            // was stored so its temporaries can be released before the test.
            let enclosing_split = self.split_condition_temp;
            self.split_condition_temp = match &function.blocks[current].terminator {
                Terminator::Branch {
                    condition,
                    shape: BranchShape::Plain,
                    ..
                } => match &condition.kind {
                    ValueKind::Temp(temp) => Some(*temp),
                    _ => None,
                },
                _ => None,
            };
            let (jump, deferred_inline) = self.emit_block_body(function, current, jump_out, ctx);
            self.split_condition_temp = enclosing_split;
            let (terminator, span) = {
                let block = &function.blocks[current];
                (&block.terminator, block.terminator_span)
            };
            match terminator {
                Terminator::Goto(target) => match self.classify_jump(*target, stop, ctx) {
                    Jump::Continue => {
                        self.push("    continue;");
                        return;
                    }
                    Jump::Break => {
                        self.push("    break;");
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
                    let site = clc_front::backend::ir::OperandSite {
                        block: current,
                        position: clc_front::backend::ir::Position::Terminator,
                        path: Vec::new(),
                    };
                    let outer = self.return_site.replace(site);
                    let saved_eager = std::mem::replace(&mut self.eager_guards, true);
                    self.emit_return(
                        span,
                        value.as_ref(),
                        releases,
                        jump,
                        &deferred_inline,
                        ctx,
                    );
                    self.eager_guards = saved_eager;
                    self.return_site = outer;
                    return;
                }
                Terminator::Unreachable => return,
            }
        }
    }

    /// Prints a label for a block a surviving `goto` reaches in its namespace.
    fn emit_block_label(&mut self, entry: BlockId, id: BlockId) {
        let namespace = self.label_namespace(id);
        if id != entry && self.pending_labels.contains(&(id, namespace)) {
            self.push(&format!("{}:", self.block_label(id)));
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
    fn block_label(&self, id: BlockId) -> String {
        let namespace = self.label_namespace(id);
        if namespace == 0 {
            format!("__cl_b{id}")
        } else {
            format!("__cl_b{id}__{namespace}")
        }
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
        self.pending_labels
            .insert((target, self.label_namespace(target)));
        self.push(&format!("    goto {};", self.block_label(target)));
    }

    /// Prints a branch with no structured form as a label-and-`goto` pair.
    fn emit_plain_branch(
        &mut self,
        span: clc_front::backend::span::Span,
        condition: &Value,
        on_true: BlockId,
        on_false: BlockId,
    ) {
        self.emit_line_directive(span);
        let saved_eager = std::mem::replace(&mut self.eager_guards, true);
        self.emit_guards(condition);
        let condition_c = self.value(condition);
        self.eager_guards = saved_eager;
        self.pending_labels
            .insert((on_true, self.label_namespace(on_true)));
        self.pending_labels
            .insert((on_false, self.label_namespace(on_false)));
        let true_label = self.block_label(on_true);
        let false_label = self.block_label(on_false);
        self.push(&format!(
            "    if ({condition_c}) goto {true_label}; else goto {false_label};"
        ));
    }

    /// Prints an `if`/`else` and lets the caller continue at the join.
    #[allow(clippy::too_many_arguments)]
    fn emit_conditional(
        &mut self,
        function: &'a ir::Function,
        span: clc_front::backend::span::Span,
        condition: &Value,
        on_true: BlockId,
        on_false: BlockId,
        join: BlockId,
        stop: &BTreeSet<BlockId>,
        ctx: FlowContext,
    ) {
        self.emit_line_directive(span);
        let saved_eager = std::mem::replace(&mut self.eager_guards, true);
        self.emit_guards(condition);
        let condition_c = self.value(condition);
        self.eager_guards = saved_eager;
        self.push(&format!("    if ({condition_c}) {{"));
        let mut inner = stop.clone();
        inner.insert(join);
        self.emit_flow(function, on_true, &inner, ctx);
        if on_false != join {
            self.push("    } else {");
            self.emit_flow(function, on_false, &inner, ctx);
        }
        self.push("    }");
    }

    /// Prints a structured loop and returns its exit block.
    fn emit_loop(
        &mut self,
        function: &'a ir::Function,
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
        let span = function.blocks[branch].terminator_span;
        // The branch block is the printed loop header, so it is never printed
        // as a separate labelled block.
        self.emitted.insert(branch);
        let saved_eager = std::mem::replace(&mut self.eager_guards, false);
        let mut body_stop = BTreeSet::new();
        body_stop.insert(exit);
        match kind {
            LoopKind::While => {
                self.emit_line_directive(span);
                let head_statements = !function.blocks[branch].statements.is_empty();
                let multi_block = header != branch;
                if head_statements || multi_block {
                    // A check-test condition stores its temporaries and emits
                    // its planned checks before every test, so the test moves
                    // into the structured loop body. A condition lowered into
                    // explicit check blocks starts at `header` and joins at the
                    // shaped branch block before testing.
                    self.push("    while (1) {");
                    let inner = ctx.in_loop(header, exit);
                    if multi_block {
                        let mut cond_stop = BTreeSet::new();
                        cond_stop.insert(branch);
                        self.emit_flow(function, header, &cond_stop, inner);
                    }
                    let _ = self.emit_block_body(function, branch, false, ctx);
                    self.emit_guards(condition);
                    let condition_c = self.value(condition);
                    self.push(&format!("    if (!({condition_c})) break;"));
                    self.emit_flow(function, body, &body_stop, inner);
                    self.push("    }");
                } else {
                    // The printed header is the branch block's terminator.
                    self.emit_while_header(condition);
                    let inner = ctx.in_loop(header, exit);
                    self.emit_flow(function, body, &body_stop, inner);
                    self.push("    }");
                }
            }
            LoopKind::DoWhile => {
                self.emit_line_directive(span);
                let inner = ctx.in_loop(header, exit);
                let mut inner_stop = body_stop.clone();
                // A `do` body falls into its test at `header`; the continue
                // edge reaches the same block, so both are handled by the loop
                // context and the block is never printed on its own.
                inner_stop.insert(header);
                inner_stop.insert(branch);
                let head_statements = !function.blocks[branch].statements.is_empty();
                let multi_block = header != branch;
                if ir::value_needs_guards(condition) || head_statements || multi_block {
                    // The guards and check-test statements must run before every
                    // test. A `do`/`while` test would sit after a `continue`
                    // and read stale temporaries, so the loop is flag-first:
                    // the first iteration skips the guards and the test, and
                    // every later iteration reaches them at the top of the
                    // loop, where the fall-through and every `continue` land.
                    let first = self.unique_local("__cl_first");
                    self.push("    {");
                    self.push(&format!("        i32 {first} = 0;"));
                    self.push("        for (;;) {");
                    self.push(&format!("            if ({first}) {{"));
                    if multi_block {
                        let mut cond_stop = BTreeSet::new();
                        cond_stop.insert(branch);
                        self.emit_flow(function, header, &cond_stop, inner);
                    }
                    if head_statements || multi_block {
                        let _ = self.emit_block_body(function, branch, false, ctx);
                    }
                    self.emit_guards(condition);
                    let condition_c = self.value(condition);
                    self.push(&format!("                if (!({condition_c})) break;"));
                    self.push("            }");
                    self.push(&format!("            {first} = 1;"));
                    self.emit_flow(function, body, &inner_stop, inner);
                    self.push("        }");
                    self.push("    }");
                } else {
                    self.push("    do {");
                    self.emit_flow(function, body, &inner_stop, inner);
                    self.emit_guards(condition);
                    let condition_c = self.value(condition);
                    self.push(&format!("    }} while ({condition_c});"));
                }
            }
            LoopKind::For => {
                self.emit_line_directive(span);
                let step_c = match step {
                    Some(step) => self.for_step_text(function, step),
                    None => String::new(),
                };
                let head_statements = !function.blocks[branch].statements.is_empty();
                let multi_block = header != branch;
                let continue_target = step.unwrap_or(header);
                let inner = ctx.in_loop(continue_target, exit);
                if ir::value_needs_guards(condition) || head_statements || multi_block {
                    // As with `while`, a guarded or check-test condition moves
                    // into the body; the step still runs before each test in
                    // the C `for` header.
                    self.push(&format!("    for (; ; {step_c}) {{"));
                    if multi_block {
                        let mut cond_stop = BTreeSet::new();
                        cond_stop.insert(branch);
                        self.emit_flow(function, header, &cond_stop, inner);
                    }
                    if head_statements || multi_block {
                        let _ = self.emit_block_body(function, branch, false, ctx);
                    }
                    self.emit_guards(condition);
                    let condition_c = self.value(condition);
                    self.push(&format!("    if (!({condition_c})) break;"));
                } else {
                    self.emit_guards(condition);
                    let condition_c = self.value(condition);
                    self.push(&format!("    for (; {condition_c}; {step_c}) {{"));
                }
                self.emit_flow(function, body, &body_stop, inner);
                self.push("    }");
                if let Some(step) = step {
                    self.emitted.insert(step);
                }
            }
        }
        self.eager_guards = saved_eager;
        exit
    }

    /// Renders a `for` step's assignments as a C comma expression.
    fn for_step_text(&self, function: &'a ir::Function, step: BlockId) -> String {
        function.blocks[step]
            .statements
            .iter()
            .filter_map(|instr| match &instr.statement {
                // A value-position integer update keeps its unsigned
                // read-once, write-once form inside the header.
                Statement::Assign { target, value } => match self.integer_update(value) {
                    Some(update) => Some(self.update_fill_expression(&self.place(target), &update)),
                    None => Some(format!("{} = {}", self.place(target), self.value(value))),
                },
                _ => None,
            })
            .collect::<Vec<String>>()
            .join(", ")
    }

    /// Prints a C `switch` over the arm blocks, preserving IR fallthrough.
    fn emit_switch(
        &mut self,
        function: &'a ir::Function,
        span: clc_front::backend::span::Span,
        value: &Value,
        arms: &[(Value, BlockId)],
        default: BlockId,
        join: BlockId,
        ctx: FlowContext,
    ) {
        self.emit_line_directive(span);
        let saved_eager = std::mem::replace(&mut self.eager_guards, true);
        self.emit_guards(value);
        let value_c = self.value(value);
        self.eager_guards = saved_eager;
        self.push(&format!("    switch ({value_c})"));
        self.push("    {");
        let mut clauses: Vec<(Option<&Value>, BlockId)> =
            arms.iter().map(|(label, block)| (Some(label), *block)).collect();
        // A switch with no written default uses the join as its no-match edge,
        // so there is no default clause to print.
        if default != join {
            clauses.push((None, default));
        }
        clauses.sort_by_key(|(_, block)| *block);
        let mut stop: BTreeSet<BlockId> = clauses.iter().map(|(_, block)| *block).collect();
        stop.insert(join);
        let inner = ctx.in_switch(join);
        let last = clauses.len().saturating_sub(1);
        for (index, (label, block)) in clauses.into_iter().enumerate() {
            match label {
                Some(label) => self.push(&format!("    case {}: {{", self.value(label))),
                None => self.push("    default: {"),
            }
            // The arm's own chain ends at any other arm or the join. A jump to
            // another arm is IR fallthrough, so it is left to the next `case`.
            let mut arm_stop = stop.clone();
            arm_stop.remove(&block);
            self.emit_flow(function, block, &arm_stop, inner);
            self.push("    }");
            // GCC and Clang recognize this comment as an intentional
            // fallthrough. It silences `-Werror=implicit-fallthrough` when an
            // arm reaches the next clause and is inert when the arm exited.
            if index < last {
                self.push("    /* fallthrough */");
            }
        }
        self.push("    }");
    }
}
