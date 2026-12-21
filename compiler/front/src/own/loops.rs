//! Loop checking for the ownership stage.
//!
//! A loop body is analyzed to a fixed point so a value moved in one
//! iteration is seen as moved in the next. Each loop opens an exit frame so
//! a `break` or `continue` runs the cleanup of the scopes it leaves. The same
//! walk lowers the loop into the typed control-flow IR.

use super::*;
use crate::ir::TemplatePart;

mod for_in;
mod shape;

use shape::{condition_is_true, join_breaks, loop_exit_state};

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Checks a `while` loop.
    ///
    /// The body may run zero or more times, so the state at the head is the
    /// join of the pre-state and the body's effect, iterated to a fixed point.
    /// `break` leaves through the exit block and `continue` returns to the
    /// head, each running the scopes it leaves.
    pub(super) fn check_while(&mut self, decl: &'a crate::ast::WhileStmt) {
        let head = self.new_block();
        self.terminate(Terminator::Goto(head));
        self.switch_to(head);
        let body_block = self.new_block();
        let exit = self.new_block();
        let flat_before = self.flat_loops;

        let pre = self.state.clone();
        let floor = self.scopes.len();
        let (entry, post) = self.loop_entry_state(pre.clone(), Some(head), |checker| {
            // The condition runs before the body on every iteration, so its own
            // effect (a move, for example) belongs to the back edge and must be
            // part of the fixpoint.
            checker.eval(&decl.condition);
            let (facts, _) = checker.condition_facts(&decl.condition);
            for (owner, projections, non_null) in &facts {
                checker.apply_narrowing(owner, projections, *non_null);
            }
            checker.switch_to(body_block);
            checker.exits.push(ExitFrame::new(
                exit,
                Some(head),
                floor,
                floor,
            ));
            checker.check_block(&decl.body);
            checker.exits.pop();
        });

        // The condition runs at the head on every iteration, so it is checked
        // with the head state: a view bound on the back edge carries its loan
        // here, and a use of it in the condition is recorded against that loan.
        self.state = entry.clone();
        self.switch_to(head);
        let saved_condition_check = self.in_loop_condition_check;
        self.in_loop_condition_check = true;
        self.eval(&decl.condition);
        self.in_loop_condition_check = saved_condition_check;
        let settles = self.arm_settles;
        let condition = self.lower_loop_condition(&decl.condition);
        let test = self.loop_test(head, settles);
        // The condition may move an owner, so the state after evaluating it is
        // the exit state on the false path, not the head state.
        let condition_state = self.state.clone();
        let shape = self.loop_test_shape(
            LoopKind::While,
            body_block,
            exit,
            head,
            test,
            self.loop_check_test_statements,
        );
        self.terminate(Terminator::Branch {
            condition,
            on_true: body_block,
            on_false: exit,
            shape,
        });

        self.exits
            .push(ExitFrame::new(exit, Some(head), floor, floor));
        self.switch_to(body_block);
        let (facts, _) = self.condition_facts(&decl.condition);
        for (owner, projections, non_null) in &facts {
            self.apply_narrowing(owner, projections, *non_null);
        }
        self.check_block(&decl.body);
        let body_terminated = self.is_terminated();
        if !body_terminated {
            self.terminate(Terminator::Goto(head));
        }
        self.settle_loop_shape(test, flat_before);
        let frame = self.exits.pop().expect("loop frame");
        let always_true = condition_is_true(&decl.condition);
        self.state = loop_exit_state(condition_state, post, body_terminated, always_true, &frame);
        self.switch_to(exit);
    }

    /// Checks a `do ... while` loop, whose body runs at least once.
    pub(super) fn check_do_while(&mut self, decl: &'a crate::ast::DoWhileStmt) {
        let flat_before = self.flat_loops;
        let body_block = self.new_block();
        self.terminate(Terminator::Goto(body_block));
        let condition_block = self.new_block();
        let exit = self.new_block();

        let pre = self.state.clone();
        let floor = self.scopes.len();
        let (entry, _post) = self.loop_entry_state(pre, Some(condition_block), |checker| {
            checker.switch_to(body_block);
            checker.exits.push(ExitFrame::new(
                exit,
                Some(condition_block),
                floor,
                floor,
            ));
            checker.check_block(&decl.body);
            // The condition runs after the body on the fall-through path and on
            // every continue edge, so it is evaluated with the join of both;
            // its own effect then belongs to the back edge.
            let mut condition_state = if checker.is_terminated() {
                None
            } else {
                Some(checker.state.clone())
            };
            if let Some(state) = checker.continue_states.get(&condition_block).cloned() {
                condition_state = Some(match condition_state {
                    Some(fall) => FunctionChecker::merge(fall, state),
                    None => state,
                });
            }
            if let Some(state) = condition_state {
                checker.state = state;
                checker.switch_to(condition_block);
                checker.eval(&decl.condition);
            }
            checker.exits.pop();
        });

        self.state = entry;
        self.exits.push(ExitFrame::new(
            exit,
            Some(condition_block),
            floor,
            floor,
        ));
        self.switch_to(body_block);
        // Blocks created from here on belong to the body, so a return among
        // them is a place the condition's later releases have to travel to.
        let body_floor = self.builder.function().blocks.len();
        self.check_block(&decl.body);
        if !self.is_terminated() {
            self.terminate(Terminator::Goto(condition_block));
        }
        self.switch_to(condition_block);
        // The condition runs on the fall-through path and on every continue
        // edge, so it is checked with the join of both.
        if let Some(state) = self.continue_states.get(&condition_block).cloned() {
            self.state = Self::merge(self.state.clone(), state);
        }
        // The condition's materialized temporaries are registered while it is
        // evaluated, so only the entries added after this point belong to it.
        let release_floor = self.pending_releases.len();
        let saved_condition_check = self.in_loop_condition_check;
        self.in_loop_condition_check = true;
        self.eval(&decl.condition);
        self.in_loop_condition_check = saved_condition_check;
        let settles = self.arm_settles;
        let condition = self.lower_loop_condition(&decl.condition);
        // A condition that is not view-carrying has already released what it
        // made, so only a view-carrying one leaves releases for the body's
        // returns to copy.
        self.append_condition_releases(body_block, body_floor, release_floor);
        let test = self.loop_test(condition_block, settles);
        let shape = self.loop_test_shape(
            LoopKind::DoWhile,
            body_block,
            exit,
            condition_block,
            test,
            self.loop_check_test_statements,
        );
        self.terminate(Terminator::Branch {
            condition,
            on_true: body_block,
            on_false: exit,
            shape,
        });
        self.settle_loop_shape(test, flat_before);
        let frame = self.exits.pop().expect("loop frame");
        // The condition may move an owner, so the state after evaluating it is
        // the exit state on the false path.
        let condition_state = self.state.clone();
        self.state = join_breaks(condition_state, &frame);
        self.switch_to(exit);
    }

    /// Lowers a loop condition in the current (head or condition) block.
    ///
    /// The condition is a full expression evaluated before every iteration:
    /// unless it hands a lend onward, the temporaries and generated owners it
    /// made are released after each evaluation, before the body runs and
    /// before control leaves the loop. The value is then stored in a `bool`
    /// temporary first, which puts statements in the loop head, so such a loop
    /// takes the flat label-and-`goto` form. A view-carrying condition keeps
    /// its owners on the cleanup ladder and its temporaries pending, released
    /// when re-filled and after the loop as before.
    fn lower_loop_condition(&mut self, condition: &'a Expr) -> Value {
        let floor = self.owner_floor();
        let saved_loop_condition = self.in_loop_condition;
        let saved_statements = self.loop_condition_statements;
        self.in_loop_condition = true;
        self.loop_condition_statements = self.loop_condition_needs_statements(condition);
        let mut lowered = self.lower_value(condition);
        self.in_loop_condition = saved_loop_condition;
        self.loop_condition_statements = saved_statements;
        self.materialize_owned_calls(&mut lowered);
        if Self::contains_discard_then(&lowered) {
            lowered = self.materialize_loop_condition_operand(lowered);
        }
        self.loop_check_test_statements = self.settle_loop_condition_checks(&mut lowered);
        let saved_drain = self.loop_condition_drain;
        self.loop_condition_drain = true;
        let lowered = self.drain_condition(floor, condition, lowered);
        self.loop_condition_drain = saved_drain;
        lowered
    }

    /// Checks one expression clause of a `for` header (an init expression or
    /// a step) as a statement and full expression of its own: its effect runs
    /// once, and what it made is released at its end unless it hands a lend
    /// onward.
    fn check_for_clause(&mut self, expression: &'a Expr) {
        let floor = self.owner_floor();
        self.check_expr_statement(expression);
        let carries = self.full_expression_carries_view(expression);
        self.settle_full_expression(floor, carries);
        self.drain_pending_releases(floor.releases);
    }

    /// Sends a do-while condition's new releases to the body's returns.
    ///
    /// The body is checked before the condition, so a `return` inside it copied
    /// a release list that does not name the temporaries the condition stores.
    /// The pending list is sliced at `release_floor` (its length just before
    /// the condition was evaluated) and reversed to newest-first; the body's
    /// return blocks — the blocks created since `body_floor` that end in a
    /// return and are reachable from the body's entry — receive the copies.
    /// A deferred block runs through the scope cleanup ladder rather than a
    /// CFG edge, so the walk also follows the `defer` markers found in the
    /// reachable blocks: a return inside an executed defer must release the
    /// condition's temporaries exactly like a direct return.
    /// The same release events are recorded at each return, so the borrow
    /// checker sees that a view of a condition temporary cannot outlive it.
    fn append_condition_releases(
        &mut self,
        body_block: BlockId,
        body_floor: usize,
        release_floor: usize,
    ) {
        if self.pending_releases.len() <= release_floor {
            return;
        }
        let successors = super::liveness::successors(self.builder.function());
        let mut returns: Vec<BlockId> = Vec::new();
        let mut seen = vec![false; successors.len()];
        let mut stack = vec![body_block];
        while let Some(block) = stack.pop() {
            let visited = &mut seen[block as usize];
            if *visited {
                continue;
            }
            *visited = true;
            if block as usize >= body_floor
                && matches!(
                    self.builder.function().blocks[block as usize].terminator,
                    Terminator::Return { .. }
                )
            {
                returns.push(block);
            }
            // The marker in a registering block names its deferred block, and
            // that block holds the deferred statements and their terminators.
            // It is not a terminator successor, so it joins the walk here.
            let deferred: Vec<BlockId> = self.builder.function().blocks[block as usize]
                .statements
                .iter()
                .filter_map(|instr| match &instr.statement {
                    Statement::Defer { block: defer_block, .. } => Some(*defer_block),
                    _ => None,
                })
                .collect();
            for defer_block in deferred {
                stack.push(defer_block);
            }
            for next in &successors[block as usize] {
                stack.push(*next);
            }
        }
        if returns.is_empty() {
            return;
        }
        returns.sort_unstable();
        let releases: Vec<PendingRelease> = self.pending_releases[release_floor..]
            .iter()
            .rev()
            .cloned()
            .collect();
        let current = self.builder.current();
        self.builder
            .append_return_releases(&returns, &Self::ir_releases(&releases));
        for block in &returns {
            self.switch_to(*block);
            self.record_release_events(&releases);
        }
        self.switch_to(current);
    }

    /// Checks a three-clause `for` loop.
    ///
    /// The header is lowered to an init (in the loop's own scope), a head that
    /// tests the condition, a body, and a step block. `continue` runs the step,
    /// so the entry state joins the pre-state, which covers the zero-iteration
    /// case.
    pub(super) fn check_for_c(&mut self, decl: &'a ForCStmt) {
        let flat_before = self.flat_loops;
        let floor = self.scopes.len();
        let init_scope = self.push_scope(decl.span);
        // A `let` or `const` init is a full expression of its own: unless it
        // stores a lend-capable value, what it made is released before the
        // first test. A view-carrying one keeps its owners on the cleanup
        // ladder and its temporaries pending until the loop statement ends.
        match &decl.init {
            Some(ForInit::Let(binding)) => {
                let init_floor = self.owner_floor();
                self.check_let(binding);
                let carries = self.let_carries_view(binding);
                if carries {
                    self.settle_full_expression(init_floor, true);
                    self.move_releases_to_scope(init_floor, floor);
                } else {
                    self.drain_full_expression(init_floor, false);
                }
            }
            Some(ForInit::Const(binding)) => {
                let init_floor = self.owner_floor();
                self.check_const(binding);
                let carries = self.const_carries_view(binding);
                if carries {
                    self.settle_full_expression(init_floor, true);
                    self.move_releases_to_scope(init_floor, floor);
                } else {
                    self.drain_full_expression(init_floor, false);
                }
            }
            Some(ForInit::Expr(expressions)) => {
                // Each written expression is a statement, so a template, call,
                // conditional, or increment runs its effect once before the
                // first test. A discarded owned result binds a statement
                // temporary that the drain releases before the loop head.
                for expression in expressions {
                    self.check_for_clause(expression);
                }
            }
            None => {}
        }
        let head = self.new_block();
        self.terminate(Terminator::Goto(head));
        self.switch_to(head);
        let body_block = self.new_block();
        let step_block = self.new_block();
        let exit = self.new_block();

        let pre = self.state.clone();
        let continue_floor = floor + 1;
        let (entry, post) = self.loop_entry_state(pre.clone(), Some(step_block), |checker| {
            // The condition runs before the body on every iteration, so its own
            // effect belongs to the back edge and must be part of the fixpoint.
            if let Some(condition) = &decl.condition {
                checker.eval(condition);
                let (facts, _) = checker.condition_facts(condition);
                for (owner, projections, non_null) in &facts {
                    checker.apply_narrowing(owner, projections, *non_null);
                }
            }
            checker.switch_to(body_block);
            checker.exits.push(ExitFrame::new(
                exit,
                Some(step_block),
                floor,
                continue_floor,
            ));
            checker.check_block(&decl.body);
            // The step runs on the fall-through path and on every continue
            // edge, so it is checked with the join of both; its effect then
            // feeds the head on the next iteration. The block is left
            // unterminated so `loop_entry_state` sees the step's state as the
            // back edge rather than as an exiting edge.
            let mut step_state = if checker.is_terminated() {
                None
            } else {
                Some(checker.state.clone())
            };
            if let Some(state) = checker.continue_states.get(&step_block).cloned() {
                step_state = Some(match step_state {
                    Some(fall) => FunctionChecker::merge(fall, state),
                    None => state,
                });
            }
            if let Some(state) = step_state {
                checker.state = state;
                checker.switch_to(step_block);
                for step in &decl.step {
                    checker.check_for_clause(step);
                }
            }
            checker.exits.pop();
        });

        // The condition runs at the head on every iteration, so it is checked
        // with the head state: a view bound on the back edge carries its loan
        // here, and a use of it in the condition is recorded against that loan.
        self.state = entry.clone();
        self.switch_to(head);
        if let Some(condition) = &decl.condition {
            self.eval(condition);
        }
        let settles = self.arm_settles;
        let condition = match &decl.condition {
            Some(condition) => self.lower_loop_condition(condition),
            None => Value::bool(Ty::boolean(), true),
        };
        // The condition may move an owner, so the state after evaluating it is
        // the exit state on the false path, not the head state.
        let condition_state = self.state.clone();
        let test = self.loop_test(head, settles);
        let condition_ok = !self.block_has_statements(head) || self.loop_check_test_statements;
        self.terminate(Terminator::Branch {
            condition,
            on_true: body_block,
            on_false: exit,
            shape: BranchShape::Plain,
        });

        self.exits.push(ExitFrame::new(
            exit,
            Some(step_block),
            floor,
            continue_floor,
        ));
        self.switch_to(body_block);
        if let Some(condition) = &decl.condition {
            let (facts, _) = self.condition_facts(condition);
            for (owner, projections, non_null) in &facts {
                self.apply_narrowing(owner, projections, *non_null);
            }
        }
        self.check_block(&decl.body);
        let body_terminated = self.is_terminated();
        if !body_terminated {
            self.terminate(Terminator::Goto(step_block));
        }
        self.switch_to(step_block);
        if let Some(state) = self.continue_states.get(&step_block).cloned() {
            self.state = Self::merge(self.state.clone(), state);
        }
        for step in &decl.step {
            self.check_for_clause(step);
        }
        // A step that branched on its own way (a conditional it evaluates as
        // statements) spans several blocks, which the C `for` header cannot
        // hold, so the loop keeps the flat form: the jump back and every
        // `continue` then run the whole step.
        let step_in_one_block = self.builder.current() == step_block;
        if !self.is_terminated() {
            self.terminate(Terminator::Goto(head));
        }
        let shape = if condition_ok && step_in_one_block && self.for_step_is_structured(step_block) {
            BranchShape::Loop {
                kind: LoopKind::For,
                header: head,
                body: body_block,
                exit,
                step: Some(step_block),
            }
        } else {
            BranchShape::Plain
        };
        self.builder.set_branch_shape(test, shape);
        self.settle_loop_shape(test, flat_before);
        let frame = self.exits.pop().expect("loop frame");
        let always_true = decl
            .condition
            .as_ref()
            .map_or(true, condition_is_true);
        self.state = loop_exit_state(condition_state, post, body_terminated, always_true, &frame);
        self.switch_to(exit);
        // The initializer's scope ends where the loop exits, on the false
        // condition and after a `break` alike: when it registered cleanup,
        // the scope-end marker runs it there, as a block's does.
        if self.scope_registers_cleanup() {
            self.emit(Statement::ScopeEnd { scope: init_scope });
        }
        self.pop_scope();
    }

    /// True when a materialized operand stores the value itself.
    ///
    /// The materialize's assignment copies the value into its temporary, so
    /// the temporary owns that value's storage: descending into it would give
    /// an owned call result a second temporary, and both owners would release
    /// the same storage. A conditional supplies the stored value from the arm
    /// it selects, so it is stored wholesale exactly when every arm is; a
    /// projection is not stored wholesale — only the selected part is — so
    /// its root still needs its own owner and the walk descends it.
    fn materialize_stores_wholesale(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
            | ValueKind::StructLit { .. }
            | ValueKind::ArrayLit { .. } => true,
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                Self::materialize_stores_wholesale(then_value)
                    && Self::materialize_stores_wholesale(else_value)
            }
            _ => false,
        }
    }

    /// Materializes every owned call result in an eagerly evaluated value.
    ///
    /// A loop condition is printed in a C header and an eagerly stored read
    /// source is filled by a statement, so neither can leave an owned call
    /// result inline: it has to travel through a temporary, whose guarded
    /// store drops the previous value before a re-store and releases the last
    /// value after the enclosing construct. A call that returns a view, a
    /// slice, a duplicable value, or an unknown type is left inline because it
    /// needs no release. A call that is already the direct stored value of a
    /// materialized operand is left alone; wrapping it again would store it
    /// twice and register two releases.
    pub(super) fn materialize_owned_calls(&mut self, value: &mut Value) {
        if matches!(
            value.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
        ) && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty))
        {
            let call = value.clone();
            *value = self.materialize_guard_operand(call);
            return;
        }
        match &mut value.kind {
            ValueKind::DiscardThen { effects, value } => {
                self.materialize_owned_calls(effects);
                self.materialize_owned_calls(value);
            }
            ValueKind::Binary { left, right, .. } => {
                self.materialize_owned_calls(left);
                self.materialize_owned_calls(right);
            }
            ValueKind::Index { base, index } => {
                self.materialize_owned_calls(base);
                self.materialize_owned_calls(index);
            }
            ValueKind::Cast { value: inner, .. } => {
                self.materialize_owned_calls(inner);
            }
            ValueKind::Unary { operand, .. } => {
                self.materialize_owned_calls(operand);
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.materialize_owned_calls(condition);
                self.materialize_owned_calls(then_value);
                self.materialize_owned_calls(else_value);
            }
            ValueKind::Member { base, .. } => {
                self.materialize_owned_calls(base);
            }
            ValueKind::Call { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    self.materialize_owned_calls(receiver);
                }
                for arg in args {
                    self.materialize_owned_calls(arg);
                }
            }
            ValueKind::Intrinsic { args, .. } => {
                for arg in args {
                    self.materialize_owned_calls(arg);
                }
            }
            ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => {
                self.materialize_owned_calls(inner);
            }
            ValueKind::RawView { pointer, length, .. } => {
                self.materialize_owned_calls(pointer);
                self.materialize_owned_calls(length);
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.materialize_owned_calls(source);
                self.materialize_owned_calls(lo);
                self.materialize_owned_calls(hi);
            }
            ValueKind::IsNaN(inner) => {
                self.materialize_owned_calls(inner);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.materialize_owned_calls(field);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.materialize_owned_calls(element);
                }
                if let Some(fill) = fill {
                    self.materialize_owned_calls(fill);
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                for piece in pieces {
                    if let TemplatePart::Placeholder { value: inner, .. } = piece {
                        self.materialize_owned_calls(inner);
                    }
                }
            }
            ValueKind::Materialize { value: inner, .. } => {
                // The direct stored value already runs once through the
                // materialize guard — a call, a literal, or an array whose
                // storage the temporary itself holds — so it needs no second
                // owner; a call nested deeper still needs its own temporary
                // and release.
                if !Self::materialize_stores_wholesale(inner) {
                    self.materialize_owned_calls(inner);
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.materialize_owned_calls(capture);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.materialize_owned_calls(callable);
                for arg in args {
                    self.materialize_owned_calls(arg);
                }
            }
            ValueKind::SizeOf(_)
            | ValueKind::OffsetOf { .. }
            | ValueKind::Place(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::Aggregate
            | ValueKind::Temp(_) => {}
        }
    }

}
