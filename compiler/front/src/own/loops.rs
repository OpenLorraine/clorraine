//! Loop checking for the ownership stage.
//!
//! A loop body is analyzed to a fixed point so a value moved in one
//! iteration is seen as moved in the next. Each loop opens an exit frame so
//! a `break` or `continue` runs the cleanup of the scopes it leaves. The same
//! walk lowers the loop into the typed control-flow IR.

use super::*;
use crate::ir::{value_needs_guards, ValuePiece};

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
        let shape = self.loop_test_shape(LoopKind::While, body_block, exit, head, test);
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
        let shape = self.loop_test_shape(LoopKind::DoWhile, body_block, exit, condition_block, test);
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
        self.drain_condition(floor, condition, lowered)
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
                self.drain_full_expression(init_floor, carries);
            }
            Some(ForInit::Const(binding)) => {
                let init_floor = self.owner_floor();
                self.check_const(binding);
                let carries = self.const_carries_view(binding);
                self.drain_full_expression(init_floor, carries);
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
        let condition_ok = test == head && !self.block_has_statements(head);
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

    /// Binds the loop element to the element at the current index.
    ///
    /// The element is bound fresh on every iteration, so the declaration and
    /// its initial state live inside the loop body. The element scope is pushed
    /// here and popped by the caller after the body, which gives the element
    /// its own per-iteration cleanup.
    ///
    /// A `borrow` element is an alias of the iterable element: its place is
    /// rooted at the compiler temporary that holds the element's address, and
    /// that address is refreshed at the top of every iteration. Reads and
    /// writes through the binding therefore reach the iterable directly, and
    /// no copy-in or write-back step exists. A copied element keeps the
    /// per-iteration copy into its own local.
    fn bind_for_in_element(
        &mut self,
        decl: &'a ForInStmt,
        element: &Ty,
        iterable: &Value,
        index: &Value,
        address_temp: ir::TempId,
    ) -> usize {
        self.push_scope(decl.span);
        let id = self.declare(
            &decl.name,
            decl.name_span,
            element.clone(),
            BindingKind::Local,
            if decl.borrow { Mode::Borrow } else { Mode::None },
            false,
            false,
            true,
        );
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        let selected = Value::new(
            element.clone(),
            ValueKind::Index {
                base: Box::new(iterable.clone()),
                index: Box::new(index.clone()),
            },
        );
        if decl.borrow {
            self.bindings[id].base = Some(ir::PlaceBase::DerefTemp {
                temp: address_temp,
                ty: element.clone(),
            });
            // The alias writes the iterable element. Its container may be a
            // nested alias itself, so the chain is resolved once here and the
            // stored root names the outermost storage.
            if let Some(target) = self.place_target(&decl.iterable) {
                let root = self.resolve_alias_container(target);
                self.bindings[id].alias_root = Some(root);
            }
            // The binding is the element itself, so the iterable keeps owning
            // the value even when the body never touches the binding; mark it
            // used so an unused element alias is not reported as a dead local.
            self.bindings[id].used = true;
            let target = Place {
                base: ir::PlaceBase::Temp(address_temp),
                projections: Vec::new(),
                ty: Ty::raw(element.clone()),
            };
            let address = Value::new(
                Ty::raw(element.clone()),
                ValueKind::Unary {
                    op: UnaryOp::AddressOf,
                    operand: Box::new(selected),
                },
            );
            self.emit(Statement::Assign {
                target,
                value: address,
            });
        } else {
            let target = self.binding_place(id);
            self.emit(Statement::Assign {
                target,
                value: selected,
            });
        }
        id
    }

    /// Checks an element loop, requiring `borrow` for non-duplicable elements.
    ///
    /// The loop lowers to an index loop: a hidden counter runs from zero to the
    /// length of the iterable, the element binds to the element at that index,
    /// and the body runs. `continue` advances the counter, so an element view
    /// is created and ended once per iteration; a `borrow` element refreshes
    /// its aliasing address temporary there. The element binding and the body
    /// are analyzed to a fixed point like the other loops, so a value moved in
    /// one iteration is seen as moved in the next. The loop may run zero times,
    /// so the exit joins the pre-loop state.
    pub(super) fn check_for_in(&mut self, decl: &'a ForInStmt) {
        let flat_before = self.flat_loops;
        let iterable_ty = self.eval(&decl.iterable);
        // The null literal's shape has no element sequence at all, so the loop
        // reports the null rule instead of reaching the emitter. A nullable
        // iterable (a nullable binding) or a conditional with a null arm can
        // select null, so it is the same invalid loop head. The conditional's
        // typed result may not carry the nullable flag, so its arm types are
        // inspected directly.
        let null_arm = match &decl.iterable.kind {
            crate::ast::ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                crate::types::is_null_shaped(&self.ty(then_value))
                    || crate::types::is_null_shaped(&self.ty(else_value))
            }
            _ => false,
        };
        if crate::types::is_null_shaped(&iterable_ty) || null_arm {
            self.error(
                "E10012",
                "'null' is not allowed here",
                "declare the type `T?` or avoid the empty state",
                decl.span,
            );
        } else if iterable_ty.nullable {
            // A nullable iterable is usable only after a flow narrowing proves
            // it non-null here. A conditional judges each arm; a bare place
            // uses the same narrowing check as any other nullable read. A
            // nullable value with no place to narrow keeps the null rule.
            let mut narrowed_place = false;
            if let crate::ast::ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } = &decl.iterable.kind
            {
                for arm in [then_value.as_ref(), else_value.as_ref()] {
                    if self.ty(arm).nullable && self.plain_binding(arm).is_some() {
                        narrowed_place = true;
                        self.check_nonnull_expr(arm, arm.span);
                    }
                }
            } else if self.plain_binding(&decl.iterable).is_some() {
                narrowed_place = true;
                self.check_nonnull_expr(&decl.iterable, decl.span);
            }
            if !narrowed_place {
                self.error(
                    "E10012",
                    "'null' is not allowed here",
                    "declare the type `T?` or avoid the empty state",
                    decl.span,
                );
            } else if !matches!(
                iterable_ty.kind,
                TyKind::Array { .. } | TyKind::Param(_) | TyKind::Unknown
            ) {
                self.error(
                    "E10043",
                    format!("type '{}' cannot be iterated", iterable_ty.display()),
                    "iterate a fixed array or a slice",
                    decl.span,
                );
            }
        } else if !matches!(
            iterable_ty.kind,
            TyKind::Array { .. } | TyKind::Param(_) | TyKind::Unknown
        ) {
            // The element form walks a fixed array or a slice; a concrete type
            // of any other kind has no element sequence to bind. An opaque
            // type parameter (or an unresolved type) may be either once its
            // instance is known, so it keeps its accepted path and is judged
            // at the instance.
            self.error(
                "E10043",
                format!("type '{}' cannot be iterated", iterable_ty.display()),
                "iterate a fixed array or a slice",
                decl.span,
            );
        }
        // An opaque iterable's instance decides: the audit substitutes the
        // concrete type and reports the loop's judgment when the sequence is
        // not an array, or when a non-borrow copy of a non-duplicable element
        // needs the `borrow` form.
        if matches!(iterable_ty.kind, TyKind::Param(_)) {
            self.iterable_requirements.push(ir::RequiresIterable {
                function: self.decl.name.clone(),
                ty: iterable_ty.clone(),
                borrow: decl.borrow,
                span: decl.span,
            });
        }
        // A bare type parameter cannot name its element, so the binding
        // carries a placeholder the instantiation fills from the substituted
        // argument's one-step element; a concrete iterable names its element
        // directly.
        let element = match &iterable_ty.kind {
            TyKind::Param(name) => Ty {
                kind: TyKind::Param(crate::types::element_param(name)),
                nullable: false,
            },
            _ => iterable_ty.iterated_element(),
        };
        if !decl.borrow && !self.sema.table.duplicable(&element) {
            self.error(
                "E10040",
                format!(
                    "element loop requires 'borrow' for non-duplicable '{}'",
                    element.display()
                ),
                "write `for (borrow e in xs)`",
                decl.span,
            );
        }

        let floor = self.scopes.len();
        self.push_scope(decl.span);
        let index_temp = self.new_temp(Ty::usize_ty());
        // A `borrow` element aliases the iterable through one address
        // temporary per loop. It is allocated before both the speculative and
        // the real binding pass, exactly like the index temporary, so the two
        // passes agree on its id.
        let address_temp = self.new_temp(Ty::raw(element.clone()));
        let index_place = Place {
            base: ir::PlaceBase::Temp(index_temp),
            projections: Vec::new(),
            ty: Ty::usize_ty(),
        };
        let index_value = Value::new(Ty::usize_ty(), ValueKind::Temp(index_temp));
        let iterable_floor = self.owner_floor();
        let iterable = self.lower_value(&decl.iterable);
        // A whole-array conditional iterable reads the selected arm in place
        // (an exclusive element view per iteration), so no arm becomes
        // maybe-moved: a later use of either array stays accepted. The
        // element and projection spellings keep their own marks where the
        // emission moves the selected storage.
        let iterable = self.materialize_for_in_iterable(&decl.iterable, iterable);
        // The iterable lives until control leaves the loop statement: its
        // temporaries, and the owners it made unless it is view-carrying,
        // become releases of the loop's own scope instead of pending releases
        // a `continue` or an early `return` would run.
        let carries = self.iterable_carries_view(&decl.iterable, &element, &decl.name);
        self.settle_full_expression(iterable_floor, carries);
        self.move_releases_to_scope(iterable_floor, floor);
        self.emit(Statement::Assign {
            target: index_place.clone(),
            value: Value::new(Ty::usize_ty(), ValueKind::Int(0)),
        });

        let head = self.new_block();
        self.terminate(Terminator::Goto(head));
        self.switch_to(head);
        let condition = self.for_in_condition(&iterable, &index_value);
        let body_block = self.new_block();
        let step_block = self.new_block();
        let exit = self.new_block();
        let shape = if self.block_has_statements(head) {
            BranchShape::Plain
        } else {
            BranchShape::Loop {
                kind: LoopKind::For,
                body: body_block,
                exit,
                step: Some(step_block),
            }
        };
        self.terminate(Terminator::Branch {
            condition,
            on_true: body_block,
            on_false: exit,
            shape,
        });

        let pre = self.state.clone();
        let continue_floor = floor + 1;
        let (entry, _post) = self.loop_entry_state(pre.clone(), Some(step_block), |checker| {
            checker.switch_to(body_block);
            checker.exits.push(ExitFrame::new(
                exit,
                Some(step_block),
                floor,
                continue_floor,
            ));
            checker.bind_for_in_element(
                decl,
                &element,
                &iterable,
                &index_value,
                address_temp,
            );
            checker.check_block(&decl.body);
            checker.exits.pop();
            checker.pop_scope();
        });

        self.state = entry.clone();
        self.exits.push(ExitFrame::new(
            exit,
            Some(step_block),
            floor,
            continue_floor,
        ));
        self.switch_to(body_block);
        self.bind_for_in_element(decl, &element, &iterable, &index_value, address_temp);
        self.check_block(&decl.body);
        if !self.is_terminated() {
            self.terminate(Terminator::Goto(step_block));
        }
        self.pop_scope();
        self.switch_to(step_block);
        self.emit_index_step(&index_place, &index_value);
        if !self.is_terminated() {
            self.terminate(Terminator::Goto(head));
        }
        self.settle_loop_shape(head, flat_before);
        let frame = self.exits.pop().expect("loop frame");
        self.state = join_breaks(entry, &frame);
        self.switch_to(exit);
        // The normal exit closes the loop scope at its end marker, so its
        // cleanup (the iterable's releases) runs here even when an early
        // `return` also gave the scope a rung of the cleanup ladder.
        let loop_scope = &self.scopes[floor];
        if !loop_scope.order.is_empty() || !loop_scope.releases.is_empty() {
            let scope = loop_scope.id;
            self.emit(Statement::ScopeEnd { scope });
        }
        self.pop_scope();
    }

    /// Materializes an ownerless iterable so the loop reads one stored value.
    ///
    /// A place-rooted iterable already names storage, so it is used as it is.
    /// An ownerless value — a call result, a literal, or a conditional — has
    /// no storage of its own, and the loop reads its length and its elements,
    /// so leaving it inline would evaluate it once per iteration and render an
    /// invalid element expression. A fixed-array projection of a conditional
    /// keeps its arms in place instead: the conditional of the arms' own
    /// fields decays to the element pointer in C, so a place arm's storage is
    /// only read — never copied or moved — and each ownerless arm's root binds
    /// at its own path and releases with the loop's statement. Every other
    /// ownerless projection root binds first, exactly as the store and return
    /// spellings do, because the value copy takes the projection's address.
    /// The value is stored once into a temporary before the loop, and the
    /// temporary is released after the loop statement. A type that mentions a
    /// generic parameter materializes like any other candidate: the temporary
    /// is declared with the substituted type per instance and a maybe-owning
    /// release is a no-op for a duplicable one.
    fn materialize_for_in_iterable(&mut self, expr: &Expr, value: Value) -> Value {
        if self.place_target(expr).is_some() {
            return value;
        }
        if value.ty.is_fixed_array() && self.roots_in_conditional(&value) {
            return self.hoist_fixed_array_conditional_root(value);
        }
        let value = if value.ty.is_fixed_array()
            && matches!(
                value.kind,
                ValueKind::Member { .. } | ValueKind::Index { .. }
            )
            && !self.projects_from_place(&value)
        {
            self.bind_fixed_array_root(value)
        } else {
            value
        };
        let ty = self.materialized_ty(&value);
        self.materialize_value_type(value, ty)
    }

    /// The `index < len(iterable)` condition of an element loop.
    fn for_in_condition(&self, iterable: &Value, index: &Value) -> Value {
        let length = Value::new(
            Ty::usize_ty(),
            ValueKind::Intrinsic {
                name: "len".to_owned(),
                args: vec![iterable.clone()],
                type_arg: None,
            },
        );
        Value::new(
            Ty::boolean(),
            ValueKind::Binary {
                op: BinaryOp::Lt,
                left: Box::new(index.clone()),
                right: Box::new(length),
            },
        )
    }

    /// Emits `index = index + 1` in the loop's step block.
    fn emit_index_step(&mut self, index_place: &Place, index: &Value) {
        let one = Value::new(Ty::usize_ty(), ValueKind::Int(1));
        let next = Value::new(
            Ty::usize_ty(),
            ValueKind::Binary {
                op: BinaryOp::Add,
                left: Box::new(index.clone()),
                right: Box::new(one),
            },
        );
        self.emit(Statement::Assign {
            target: index_place.clone(),
            value: next,
        });
    }

    /// True when a block already holds at least one statement.
    ///
    /// A loop header must be empty for a structured C loop: any statement there
    /// runs once per test, which the printed `while`/`for` header cannot carry.
    fn block_has_statements(&self, block: BlockId) -> bool {
        !self.builder.function().blocks[block].statements.is_empty()
    }

    /// Makes a finished loop flat when its body made a flat loop.
    ///
    /// The emitter prints a flat loop's labelled blocks after the walk that
    /// reaches them, so inside a structured C loop they would land outside
    /// it and the outer loop would lose its body. A loop whose body made a
    /// flat loop since `before` therefore takes the flat form as well, and a
    /// flat loop counts toward every loop around it.
    fn settle_loop_shape(&mut self, head: BlockId, before: usize) {
        if self.flat_loops > before {
            self.builder.set_branch_shape(head, BranchShape::Plain);
        }
        if self.builder.is_plain_branch(head) {
            self.flat_loops += 1;
        }
    }

    /// The block whose terminator is the loop's test, for the shape: the
    /// current block when the condition settled a conditional's run-time arm
    /// index on the arm's own path (`settles` is the count before the
    /// condition was lowered), and otherwise the loop head, whose shape a
    /// condition that branched on its own way has always taken.
    fn loop_test(&self, head: BlockId, settles: usize) -> BlockId {
        if self.arm_settles > settles {
            self.builder.current()
        } else {
            head
        }
    }

    /// The shape of a loop whose test ends the block `test`: a condition
    /// that branched on its own way to the test spans several blocks, which
    /// a C loop header cannot hold, so the loop keeps the flat form.
    fn loop_test_shape(&self, kind: LoopKind, body: BlockId, exit: BlockId, header: BlockId, test: BlockId) -> BranchShape {
        if test == header {
            self.loop_shape(kind, body, exit, header)
        } else {
            BranchShape::Plain
        }
    }

    /// The structured shape of a loop, or `Plain` when C cannot print it.
    ///
    /// A loop whose condition needs a runtime guard is still structured: the
    /// emitter prints a `while (1)` header and moves the guard and the test
    /// into the body. Only a loop whose header block carries statements, which
    /// a C loop header cannot hold, keeps the flat label-and-`goto` form.
    fn loop_shape(
        &self,
        kind: LoopKind,
        body: BlockId,
        exit: BlockId,
        header: BlockId,
    ) -> BranchShape {
        if self.block_has_statements(header) {
            BranchShape::Plain
        } else {
            BranchShape::Loop {
                kind,
                body,
                exit,
                step: None,
            }
        }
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
            ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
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
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. }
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
            ValueKind::Template(pieces) => {
                for piece in pieces {
                    if let ValuePiece::Placeholder { value: inner, .. } = piece {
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
            ValueKind::Place(_)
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

    /// True when a three-clause `for` step can print in the C `for` header.
    ///
    /// The step is a comma-separated list of C expressions, so it can only
    /// carry plain assignments whose right-hand side needs no runtime guard. A
    /// step that fails this test keeps the flat label-and-`goto` loop, where
    /// its statements and guards print in their own block.
    fn for_step_is_structured(&self, step_block: BlockId) -> bool {
        self.builder.function().blocks[step_block]
            .statements
            .iter()
            .all(|instr| match &instr.statement {
                Statement::Assign { target, value } => {
                    // An owning target needs the ordinary pre-drop, which is a
                    // statement and cannot live in the compact C `for`
                    // header. A target that may own after substitution takes
                    // the same safe path.
                    // A fixed array has no C assignment or value-return
                    // form: the ordinary store supplies the hidden
                    // destination argument or the element copy, which the
                    // compact header cannot carry.
                    !self.owns_drop(&target.ty)
                        && !self.maybe_owns(&target.ty)
                        && !target.ty.is_fixed_array()
                        && !self.literal_fields_need_stores(value)
                        && !value_needs_guards(value)
                        && !matches!(value.kind, ValueKind::ArrayLit { .. })
                }
                Statement::Adopt { .. } => false,
                Statement::Nop => true,
                _ => false,
            })
    }
}

/// Joins the loop-entry state with the state of every `break` edge.
fn join_breaks(entry: FlowState, frame: &ExitFrame) -> FlowState {
    if frame.saw_break {
        FunctionChecker::merge(entry, frame.break_state.clone())
    } else {
        entry
    }
}

/// True when a loop condition is the literal `true`.
///
/// Such a loop can only leave through a `break` or a `return`, never through a
/// false condition, so its condition edge does not reach the code after it.
fn condition_is_true(condition: &Expr) -> bool {
    matches!(condition.kind, ExprKind::Bool(true))
}

/// The state that reaches the code after a loop.
///
/// `condition_exit` is the state after the condition was evaluated at the head:
/// it is what reaches the code after the loop when the condition is false,
/// including any move the condition made. The exit joins that state with every
/// `break` edge. When the body always terminates and the condition is the
/// literal `true`, the loop cannot leave through its condition, so the only
/// reachable exits are the `break` edges; their join is used directly, because
/// the last body path is not the state of every break. `post` is unused in that
/// case and kept out so a break-only path cannot hide another break path's
/// moves or loans.
fn loop_exit_state(
    condition_exit: FlowState,
    _post: FlowState,
    body_terminated: bool,
    condition_always_true: bool,
    frame: &ExitFrame,
) -> FlowState {
    if body_terminated && condition_always_true {
        if frame.saw_break {
            frame.break_state.clone()
        } else {
            condition_exit
        }
    } else {
        join_breaks(condition_exit, frame)
    }
}
