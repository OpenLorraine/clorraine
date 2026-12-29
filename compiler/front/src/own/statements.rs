//! Statement checking for the ownership stage.
//!
//! Every block opens a scope, a `let` declares its binding after the
//! initializer is walked, and control flow applies the move,
//! initialization, and null-narrowing rules across branches with a
//! conservative join. The same walk lowers each statement into the typed
//! control-flow IR; the loops live in the sibling `loops` module.

use super::*;

/// The two IR shapes a value store can take.
///
/// Preparing the shape before the target's binding exists keeps name
/// resolution at the initializer's position: the target place is attached
/// later, once the declaration has recorded the new binding.
enum PreparedStore {
    /// A non-duplicable value that names a place, stored as a move.
    Move { source: Place },
    /// A lowered value stored by assignment.
    Assign { value: Value },
    /// A lowered value assigned from statement-owned storage, followed by a
    /// move-out of the source slot.
    ///
    /// A projection over a deferred materialization is assigned first, because
    /// the assignment is what fills the materialized temporary; the move-out
    /// then empties the selected slot so the temporary's release cannot free
    /// the storage the destination now holds.
    AssignThenMoveOut { value: Value, source: Place },
}

impl PreparedStore {
    /// The lowered value of an assignment store, for ownership reasoning.
    ///
    /// A move store's value travels as a place, not as a lowered value, so it
    /// has none.
    fn lowered(&self) -> Option<&Value> {
        match self {
            Self::Assign { value } | Self::AssignThenMoveOut { value, .. } => Some(value),
            Self::Move { .. } => None,
        }
    }
}

/// The ownership effect an initializer has on the binding it initializes.
///
/// Like [`PreparedStore`], the effect is resolved before the binding is
/// declared, so a name the initializer reads ties to the outer binding the
/// declaration may shadow. Applying it later keeps the flow state and the
/// emitted store agreed on which binding was moved or loaned.
enum BindingEffect {
    /// A view binding: where its storage comes from, the loans it shares, and
    /// the kind of loan a fresh derivation creates.
    View {
        provenance: Provenance,
        kind: LoanKind,
        sources: BTreeSet<LoanId>,
        owners: BTreeSet<LoanOwner>,
    },
    /// A non-duplicable value that names an existing place.
    Move { source: PlaceTarget },
    /// A conditional that consumes one of its owned place arms.
    ///
    /// The runtime move is invisible to the walk, so every owned place arm
    /// becomes maybe-moved: a later use of either reports the moved-value
    /// error, exactly as if the value had been moved unconditionally.
    ConditionalMove { sources: Vec<PlaceTarget> },
    /// A maybe-owning value consumed from one or more places.
    ///
    /// The store runs unconditionally, so every whole-binding source is marked
    /// as consumed: an owning instance moves it and a later use is rejected by
    /// the per-instance audit, while a duplicable instance copies and the use
    /// stays accepted.
    MoveIfOwning {
        sources: Vec<PlaceTarget>,
        /// True when a concrete local or `take` source moves definitely
        /// because the destination is a concrete owned type; a maybe-owning
        /// destination keeps every source on the per-instance path.
        definite_sources: bool,
        /// The destination type the move stores into.
        ///
        /// A maybe-owning destination judges the move per instance: a view
        /// destination copies and an owning one moves. The concrete source
        /// arms travel with this destination so the audit can report the
        /// concrete twin's diagnostic.
        destination: Ty,
    },
    /// A duplicable copy or a fresh value: no ownership effect.
    None,
}

impl<'a, 'd> FunctionChecker<'a, 'd> {
    // -- statement checking --------------------------------------------------

    /// True when the innermost scope registered cleanup: a `defer`, an owner
    /// that needs a drop, or a release its cleanup runs.
    pub(super) fn scope_registers_cleanup(&self) -> bool {
        let depth = self.scopes.len();
        self.defer_entries.iter().any(|entry| entry.depth == depth)
            || self.scopes.last().is_some_and(|scope| {
                !scope.releases.is_empty() || scope.order.iter().any(|binding| self.bindings[*binding].needs_drop)
            })
    }

    /// Checks a block in a fresh scope.
    ///
    /// Statements after a terminator are unreachable, so the walk stops; the
    /// lowering would drop them anyway, and analyzing them could report on
    /// code no path can reach. A block that falls through cleanly ends with a
    /// scope-end marker; a block that leaves through `return`, `break`, or
    /// `continue` already carries its cleanup on that edge, so no marker is
    /// emitted.
    pub(super) fn check_block(&mut self, block: &'a Block) {
        let scope = self.push_scope(block.span);
        for statement in &block.statements {
            if self.is_terminated() {
                // The walk stopped at a terminator, so this statement and
                // every one after it is unreachable. One warning names the
                // first such statement.
                self.warn("W10003", "unreachable code", stmt_span(statement));
                break;
            }
            self.check_stmt(statement);
        }
        if !self.is_terminated() {
            self.emit(Statement::ScopeEnd { scope });
            self.pop_scope();
        } else {
            // The block ended in `return`, `break`, or `continue`, and that
            // edge already ran the scope's cleanup (or the block diverged, so
            // no cleanup runs). The scope is left without checking its
            // deferred blocks again: a second check would read state the edge
            // already released.
            self.close_scope_after_edge();
        }
    }

    /// Checks one statement.
    ///
    /// The statement's own destination temporaries are released as soon as it
    /// finishes: a nested statement records its own starting point, so it only
    /// drains what it created and an enclosing statement's temporary stays
    /// pending until that statement ends. A statement that leaves through a
    /// terminator carries its releases itself, so the drain here finds nothing
    /// left.
    ///
    /// A `let`, `const`, or expression statement is one full expression: the
    /// generated owners it made join the drain unless it hands a lend onward
    /// (see `statement_owners`). A compound statement closes the full
    /// expressions in its header itself, and `return` closes its value before
    /// the cleanup ladder.
    pub(super) fn check_stmt(&mut self, stmt: &'a Stmt) {
        self.current_span = stmt_span(stmt);
        let release_floor = self.pending_releases.len();
        let owner_floor = self.owner_floor();
        // Only a full expression keeps owners; a compound statement's header
        // decides for itself.
        let stores_view = self.statement_stores_view(stmt);
        let carries = match stmt {
            Stmt::Let(decl) => self.let_carries_view(decl),
            Stmt::Const(decl) => self.const_carries_view(decl),
            Stmt::Expr(expr) => self.full_expression_carries_view(expr),
            _ => false,
        };
        let outer_keeps = std::mem::replace(&mut self.keeps_owners, stores_view);
        match stmt {
            Stmt::Let(decl) => {
                self.check_let(decl);
                self.settle_full_expression(owner_floor, carries);
            }
            Stmt::Const(decl) => {
                self.check_const(decl);
                self.settle_full_expression(owner_floor, carries);
            }
            Stmt::Expr(expr) => {
                self.check_expr_statement(expr);
                self.settle_full_expression(owner_floor, carries);
            }
            Stmt::If(decl) => self.check_if(decl),
            Stmt::While(decl) => self.check_while(decl),
            Stmt::DoWhile(decl) => self.check_do_while(decl),
            Stmt::ForC(decl) => self.check_for_c(decl),
            Stmt::ForIn(decl) => self.check_for_in(decl),
            Stmt::Return { value, span } => self.check_return(value.as_ref(), *span),
            Stmt::Break(span) => self.check_break(*span),
            Stmt::Continue(span) => self.check_continue(*span),
            Stmt::Switch(decl) => self.check_switch(decl),
            Stmt::Defer(block) => self.check_defer(block),
            Stmt::Unsafe(block) => {
                self.unsafe_depth += 1;
                self.check_block(block);
                self.unsafe_depth -= 1;
            }
            Stmt::Block(block) => self.check_block(block),
        }
        self.keeps_owners = outer_keeps;
        // A `return` carries every pending release on its own edge, and what
        // it created is reachable only on that edge, so its entries are done:
        // left pending, an enclosing statement would release them again, as
        // no-ops, on its other paths.
        if matches!(stmt, Stmt::Return { .. }) && self.is_terminated() {
            self.pending_releases.truncate(release_floor);
        }
        self.drain_pending_releases(release_floor);
    }

    /// Checks an expression used as a statement and emits its run-time effect.
    ///
    /// An assignment emitted its store while it was walked; an increment or
    /// decrement emits the same read-modify-write as the equivalent compound
    /// assignment; every other effectful expression lowers to a discarded call.
    /// This is the statement path, so a `j++` here increments `j` even though
    /// the same expression in value position yields the old value.
    pub(super) fn check_expr_statement(&mut self, expr: &'a Expr) {
        // An update used as a statement performs its write through the
        // statement write path; the value-position walk owns the same
        // expression when it yields a value, so evaluating the operand
        // directly here keeps the site judged exactly once.
        if let ExprKind::Unary { op, operand } = &expr.kind {
            if op.is_update() {
                self.eval(operand);
                let op = match op {
                    UnaryOp::PreIncrement | UnaryOp::PostIncrement => AssignOp::Add,
                    _ => AssignOp::Sub,
                };
                self.check_update(op, operand);
                return;
            }
        }
        // A discarded conditional drops whichever arm it selects, so the
        // literals inside its arms are read, not stored: their place fields
        // stay usable, exactly like the direct `ok ? t : u;` control.
        let discarded = matches!(&expr.kind, ExprKind::Conditional { .. });
        let saved_discarded = self.discarded_conditional;
        if discarded {
            self.discarded_conditional = true;
        }
        self.eval(expr);
        self.discarded_conditional = saved_discarded;
        match &expr.kind {
            ExprKind::Assign { .. } => {}
            _ => self.emit_expr_statement(expr),
        }
    }

    /// Lowers an expression statement whose result is discarded.
    ///
    /// A bare call and the `assert`/`panic` intrinsics lower to a discarded
    /// call. Any other value expression still has to run an effect nested inside
    /// it — the call in `f() + 1;` or the update in `j++ + 1;` — so it lowers to
    /// a discarded value, which is skipped when the value is pure. The callee
    /// keeps its simple name, so the emitter resolves the C symbol from the
    /// collected tables at render time.
    fn emit_expr_statement(&mut self, expr: &'a Expr) {
        match &expr.kind {
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                // `ok.assert(m)` and `m.panic()` are the intrinsics with the
                // receiver as their first argument, so they lower exactly as
                // the free forms `assert(ok, m)` and `panic(m)` do.
                if self.sema.dot_intrinsic_calls.contains(&(expr as *const Expr as usize)) {
                    self.emit_dot_intrinsic(callee, args);
                    return;
                }
                // A directly invoked lambda is an ephemeral closure call, not a
                // named function call. The whole expression lowers to the
                // two-word call; an owned or maybe-owning result binds to a
                // statement temporary the statement's release frees, while a
                // fixed-array result already releases through the discard
                // path's own destination and a duplicable or empty result
                // owns nothing.
                if self.is_builtin_text_call(callee) {
                    let value = self.lower_value(expr);
                    let ty = value.ty.clone();
                    if self.discard_binds_owner(&ty) {
                        self.bind_discarded_owner(value);
                    } else {
                        self.emit(Statement::Discard { value });
                    }
                    return;
                }
                if self.is_closure_callee(callee) {
                    let value = self.lower_value(expr);
                    let ty = value.ty.clone();
                    if self.discard_binds_owner(&ty) {
                        self.bind_discarded_owner(value);
                    } else {
                        self.emit(Statement::Discard { value });
                    }
                    return;
                }
                // The dot-call spelling of a compiler-known intrinsic
                // (`s.len()`) lowers through the same intrinsic-aware path the
                // value position uses, so the statement folds the length or
                // calls its defined helper instead of emitting a bare call the
                // C build cannot resolve.
                if let Some((ty, kind)) = self
                    .lower_volatile_dot_call(expr, callee, args)
                    .or_else(|| self.lower_intrinsic_call(callee, type_args, args))
                {
                    let value = Value::new(ty, kind);
                    let value = self.settle_branch_expression(value, true, true);
                    if !super::lower::is_pure_value(&value) {
                        self.emit(Statement::Discard { value });
                    }
                    return;
                }
                let sema = self.sema;
                let hook = sema.hook_calls.get(&(expr as *const Expr as usize));
                let lowered = self.lower_call(callee, type_args, args, hook);
                let call = self.wrap_hook_call(lowered);
                let move_outs = self.take_move_out_places(
                    call.modes.as_deref(),
                    &call.instance_moves,
                    &call.args,
                );
                let value_move_outs =
                    self.take_pointee_move_outs(
                        call.modes.as_deref(),
                        &call.instance_moves,
                        &call.args,
                    );
                // The result of a discarded call is bound to a statement
                // temporary when it owns storage, so the statement's release
                // frees it; a duplicable or empty result is a plain call. A
                // maybe-owning result registers the same release, which is a
                // no-op for a duplicable instance.
                let result_ty = self.ty(expr);
                let owning = self.owns_drop(&result_ty) || self.maybe_owns(&result_ty);
                let result = if owning {
                    let temp = self.new_temp(result_ty.clone());
                    self.register_pending_release(temp, &result_ty);
                    Some(Place {
                        base: ir::PlaceBase::Temp(temp),
                        projections: Vec::new(),
                        ty: result_ty,
                    })
                } else {
                    None
                };
                self.emit(Statement::Call {
                    callee: call.name,
                    type_args: call.type_args,
                    args: call.args,
                    receiver: call.receiver.map(Box::new),
                    result,
                });
                for place in move_outs {
                    self.emit(Statement::MoveOut { place });
                }
                for value in value_move_outs {
                    let value = self.settle_deferred_value(value);
                    self.emit(Statement::MoveOutValue { value });
                }
            }
            ExprKind::IntrinsicCall { name, args } if name == "assert" => {
                let operands: Vec<&'a Expr> = args
                    .iter()
                    .filter_map(|arg| match arg {
                        IntrinsicArg::Expr(inner) => Some(inner),
                        IntrinsicArg::Type(_) => None,
                    })
                    .collect();
                let pins = self.operand_pins(
                    &operands.iter().map(|expr| (*expr, None)).collect::<Vec<_>>(),
                );
                let condition = operands.first().map(|operand| self.lower_value(operand));
                let messages = operands.get(1..).unwrap_or_default();
                self.emit_assert(condition, pins.first().copied().unwrap_or(false), messages);
            }
            ExprKind::IntrinsicCall { name, args } if name == "panic" => {
                let args = args
                    .iter()
                    .filter_map(|arg| match arg {
                        IntrinsicArg::Expr(inner) => Some(self.lower_value(inner)),
                        IntrinsicArg::Type(_) => None,
                    })
                    .collect();
                self.emit_panic(args);
            }
            _ => self.lower_discarded(expr),
        }
    }

    /// Emits `assert` of an already lowered `condition`.
    ///
    /// `assert(cond, msg)` evaluates like a call: the condition, then the
    /// message, and the message runs whether or not the condition holds. The
    /// condition is stored first when `pin` says the message could observe or
    /// change it, or when it has a runtime check of its own (the message's
    /// checks run before the assertion statement, and the condition's must
    /// run before them). Each message then runs as a discarded expression
    /// (its runtime checks, its effects, and the release of an owned result),
    /// and the assertion tests the condition last. The test is an explicit
    /// branch whose failure block calls the `cl_assert_fail` shim helper, so
    /// the backend renders an ordinary call instead of a special intrinsic.
    fn emit_assert(&mut self, condition: Option<Value>, pin: bool, messages: &[&'a Expr]) {
        let condition = condition.map(|value| {
            // The condition is evaluated before any message and must be a
            // pure value for the failure branch, so settle its effects and
            // runtime checks into statements at this position first.
            let value = self.settle_branch_expression(value, true, true);
            let value = if Self::is_check_pure_value(&value) {
                value
            } else {
                self.materialize_check_result(value)
            };
            let pin = pin || (!messages.is_empty() && super::lower::checks::value_has_runtime_check(&value));
            if pin {
                self.pin_update_value(value)
            } else {
                value
            }
        });
        for message in messages {
            self.lower_discarded_with(message, true);
        }
        let Some(condition) = condition else {
            return;
        };
        let ty = condition.ty.clone();
        let failed = Value::new(
            ty,
            ValueKind::Unary {
                op: UnaryOp::Not,
                operand: Box::new(condition),
            },
        );
        let fail_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition: failed,
            on_true: fail_block,
            on_false: join,
            shape: BranchShape::If { join },
        });
        self.switch_to(fail_block);
        self.emit(Statement::Call {
            callee: crate::ffi::runtime_callee("cl_assert_fail"),
            type_args: Vec::new(),
            args: Vec::new(),
            receiver: None,
            result: None,
        });
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
    }

    /// Emits `panic` as an ordinary call to the runtime helper.
    ///
    /// The runtime helper takes a pointer and a byte length, so the message is
    /// evaluated once into a temporary and its pointer and length are read
    /// from that temporary. A `String` or `cstring` length comes from a helper
    /// call; that call is bound to its own statement so every call argument
    /// stays a pure value in the A-normal-form body.
    fn emit_panic(&mut self, args: Vec<Value>) {
        let static_str = Ty {
            kind: TyKind::StaticStr,
            nullable: false,
        };
        let message = args.into_iter().next().unwrap_or_else(|| {
            Value::new(static_str.clone(), ValueKind::Str(b"panic".to_vec()))
        });
        let ty = message.ty.clone();
        let message = self.bind_panic_value(message);
        let raw_u8 = Ty::raw(Ty::scalar(ScalarType::U8));
        if ty.is_unknown() || crate::types::contains_param(&ty) {
            // A generic message's concrete text form is recorded per
            // instance in the concrete body plan.
            self.emit(Statement::Call {
                callee: "panic".to_owned(),
                type_args: Vec::new(),
                args: vec![message],
                receiver: None,
                result: None,
            });
            return;
        }
        let (pointer, length) = match &ty.kind {
            TyKind::Handle(name) if name == "String" => {
                let pointer = self.bind_panic_value(Value::new(
                    raw_u8.clone(),
                    ValueKind::Call {
                        callee: crate::ffi::runtime_callee("cl_string_ptr"),
                        type_args: Vec::new(),
                        args: vec![message.clone()],
                        receiver: None,
                    },
                ));
                let length = self.bind_panic_value(Value::new(
                    Ty::usize_ty(),
                    ValueKind::Call {
                        callee: crate::ffi::runtime_callee("cl_string_len"),
                        type_args: Vec::new(),
                        args: vec![message],
                        receiver: None,
                    },
                ));
                (pointer, length)
            }
            TyKind::Str | TyKind::StaticStr => (
                Value::new(
                    raw_u8,
                    ValueKind::Member {
                        base: Box::new(message.clone()),
                        name: "ptr".to_owned(),
                    },
                ),
                Value::new(
                    Ty::usize_ty(),
                    ValueKind::Member {
                        base: Box::new(message),
                        name: "len".to_owned(),
                    },
                ),
            ),
            TyKind::CString | TyKind::Raw(_) => {
                let pointer = Value::new(
                    raw_u8,
                    ValueKind::Cast {
                        to: "u8".to_owned(),
                        value: Box::new(message.clone()),
                    },
                );
                let cstring = Ty {
                    kind: TyKind::CString,
                    nullable: false,
                };
                let text = Value::new(
                    cstring,
                    ValueKind::Cast {
                        to: "cstring".to_owned(),
                        value: Box::new(message),
                    },
                );
                let length = self.bind_panic_value(Value::new(
                    Ty::usize_ty(),
                    ValueKind::Call {
                        callee: crate::ffi::runtime_callee("cl_cstring_len"),
                        type_args: Vec::new(),
                        args: vec![text],
                        receiver: None,
                    },
                ));
                (pointer, length)
            }
            _ => (
                Value::new(Ty::raw(Ty::scalar(ScalarType::U8)), ValueKind::Int(0)),
                Value::new(Ty::usize_ty(), ValueKind::Int(0)),
            ),
        };
        self.emit(Statement::Call {
            callee: "panic".to_owned(),
            type_args: Vec::new(),
            args: vec![pointer, length],
            receiver: None,
            result: None,
        });
    }

    /// Stores one panic-preparation value in a fresh temporary and returns the
    /// temporary as a pure value.
    fn bind_panic_value(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit(Statement::Assign { target, value });
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// Lowers a dot-call `assert` or `panic` the checker recorded as its
    /// free form: the receiver is the condition or the message, evaluated
    /// first and pinned against the arguments' effects as the free form pins
    /// its first operand, and the written arguments are the assertion's
    /// message.
    fn emit_dot_intrinsic(&mut self, callee: &'a Expr, args: &'a [crate::ast::Arg]) {
        let name = match &callee.kind {
            ExprKind::Member { name, .. } => name.as_str(),
            ExprKind::Qualified(path) => path.segments.last().map_or("", String::as_str),
            _ => "",
        };
        // The free form classifies its condition as an operand of its own, so
        // the receiver is classified the same way: a dotted path is spelled
        // here as the name or path the free form would write.
        let spelled;
        let receiver_expr: &Expr = match &callee.kind {
            ExprKind::Member { base, .. } => base,
            ExprKind::Qualified(path) => {
                let prefix = &path.segments[..path.segments.len().saturating_sub(1)];
                spelled = Expr {
                    kind: match prefix {
                        [single] => ExprKind::Name(single.clone()),
                        _ => ExprKind::Qualified(crate::ast::QualifiedName {
                            segments: prefix.to_vec(),
                            span: path.span,
                        }),
                    },
                    span: path.span,
                };
                &spelled
            }
            _ => callee,
        };
        let mut operands: Vec<(&Expr, Option<crate::ast::Mode>)> = vec![(receiver_expr, None)];
        operands.extend(args.iter().map(|arg| (&arg.value, None)));
        let pin = self.operand_pins(&operands).first().copied().unwrap_or(false);
        let receiver = self.lower_dot_receiver(callee);
        // A module-level constant receiver folds to its value, as the free
        // form's operand does, instead of reading storage the module
        // initializer may not have written yet.
        let receiver = receiver.map(|value| match &callee.kind {
            ExprKind::Qualified(_) => self.fold_global_const_read(receiver_expr, &value.ty).unwrap_or(value),
            _ => value,
        });
        debug_assert!(receiver.is_some(), "a recorded dot intrinsic has a receiver");
        if name == "assert" {
            let messages: Vec<&'a Expr> = args.iter().map(|arg| &arg.value).collect();
            self.emit_assert(receiver, pin, &messages);
        } else {
            self.emit_panic(receiver.into_iter().collect());
        }
    }

    /// Checks a `let` binding and plans its initialization.
    pub(super) fn check_let(&mut self, decl: &'a LetStmt) {
        self.current_span = decl.span;
        let declared = decl.ty.as_ref().map(|ty| self.resolve(ty));
        if let Some(ty) = &declared {
            self.check_nullable_decl(ty, decl.span);
        }
        // A view-element array initializer binds its elements as views, so the
        // evaluation must not consume an owned element source: the element is
        // a read the view binding loans or adopts.
        let view_elements = declared
            .as_ref()
            .is_some_and(is_view_like)
            && decl
                .value
                .as_ref()
                .is_some_and(|value| matches!(&value.kind, ExprKind::ArrayLiteral { .. }));
        // A struct literal materializes its fields in this new binding's own
        // frame storage, so a frame- or caller-backed view field is accepted
        // here and its loan follows the binding below.
        let saved_literal_views = self.literal_views;
        self.literal_views = if decl.value.as_ref().is_some_and(|value| {
            FunctionChecker::is_frame_literal(value) || self.conditional_frame_literal(value)
        }) {
            LiteralViews::Frame
        } else {
            LiteralViews::Escaping
        };
        if view_elements {
            self.view_array_literal_depth += 1;
        }
        let value_ty = decl.value.as_ref().map(|value| self.eval(value));
        if view_elements {
            self.view_array_literal_depth -= 1;
        }
        self.literal_views = saved_literal_views;
        // A literal carrier's view positions are captured before the binding
        // is declared, so a name the initializer reads resolves to the outer
        // binding the declaration may shadow.
        let literal_positions = decl
            .value
            .as_ref()
            .map(|value| self.literal_view_loan_positions(value))
            .unwrap_or_default();
        let target = declared
            .clone()
            .or(value_ty)
            .unwrap_or_else(Ty::unknown);
        // The initializer is prepared and checked before the binding is
        // declared: a name the initializer reads must resolve to the outer
        // binding the declaration may shadow, because the new name is not yet
        // in scope in its own initializer. The null check consults the same
        // pre-declaration scope, so a shadowing initializer under a narrowing
        // sees the narrowed outer binding.
        let prepared = decl
            .value
            .as_ref()
            .map(|value| self.prepare_store(&target, value));
        let lowered = prepared
            .as_ref()
            .and_then(PreparedStore::lowered);
        let effect = decl
            .value
            .as_ref()
            .map(|value| self.prepare_binding_effect(&target, value, lowered));
        if let Some(value) = &decl.value {
            self.check_value_into(value, &target, decl.span);
        }
        // A shadowing initializer names the outer binding, so the copy source
        // is captured before the new name is declared; resolving it after the
        // declaration would read the fresh destination. A conditional
        // carrier's arms are collected here for the same reason: the
        // collector names the outer binding each arm reads, and the collected
        // loans are applied to the fresh destination after it exists.
        let mut copy_roots = BTreeSet::new();
        if let Some(value) = &decl.value {
            self.expr_view_roots(value, &mut copy_roots);
        }
        let copy_source = decl
            .value
            .as_ref()
            .and_then(|value| self.place_target(value));
        let carrier_copy = decl
            .value
            .as_ref()
            .filter(|value| {
                !is_view_like(&target)
                    && self.may_carry_view(&target)
                    && self.place_target(value).is_none()
                    && (self.collects_copy_positions(value)
                        || FunctionChecker::mentions_call(value))
            })
            .map(|value| self.snapshot_copy_element_loans(value, lowered, &target, &[]));
        let copy_provenance = decl
            .value
            .as_ref()
            .map(|value| self.store_source_provenance(value));
        let initial_sources = copy_provenance
            .as_ref()
            .map(|source| self.source_atoms(source))
            .unwrap_or_default();
        let id = self.declare_local(&decl.name, target.clone(), false, decl.name_span);
        if let Some(value) = &decl.value {
            if is_view_like(&target)
                && self.call_result_view_with_fresh_argument(value)
            {
                self.call_view_locals.insert(id);
            }
            self.bindings[id].static_view_carrier = self.static_initializer(value, &target);
        }
        if let Some(source) = copy_provenance {
            if !matches!(source, Provenance::None) {
                self.bindings[id].copy_source = Some(source);
            }
        }
        if let Some(value) = &decl.value {
            self.transfer_opaque_store_duties(id, &copy_roots, value, &[], value.span);
        }
        if let (Some(prepared), Some(effect)) = (prepared, effect) {
            let init = PlaceState {
                initialized: true,
                ..PlaceState::default()
            };
            self.set_place(id, init);
            self.state
                .places
                .entry(id)
                .or_default()
                .strong_update_sources(initial_sources);
            self.apply_binding_effect(id, effect, decl.span);
            // A carrier binding keeps the backings its view-like positions
            // read, so a later escape of the binding — a return to the caller —
            // can report them. A view-like target records its owners as view
            // loans instead, through the binding effect above.
            if !is_view_like(&target) {
                if let Some(lowered) = prepared.lowered() {
                    let owners = self.carried_view_owners(lowered, false);
                    self.refuse_ending_owners(id, &owners, decl.span);
                    self.set_binding_carried_owners(id, owners);
                }
                // A literal carrier's accepted view positions follow the
                // binding: each records its loan under its own path, so a
                // later overwrite replaces exactly the positions it replaced.
                if !literal_positions.is_empty() {
                    self.record_literal_view_positions(id, &[], &literal_positions, decl.span);
                }
            }
            // A carrier or view copy hands its view positions to the new
            // binding: the destination's views read the same storage, so the
            // source's element loans follow the copy — for a view-like array
            // exactly as for the single view, so a later escape or backing
            // write through the copy is judged like the source's own. A
            // place read with constant projections transfers the positions it
            // selects (`let s: str = xs[0];` included), while a conditional,
            // an array literal, or a run-time read supplies its positions arm
            // by arm and is written as one union.
            let carrier_copy_recorded = if let Some(copied) = carrier_copy {
                self.apply_copy_element_loans(id, &[], copied, decl.span);
                true
            } else {
                false
            };
            if let Some(value) = &decl.value {
                let copied_from_source = match copy_source.clone() {
                    Some(PlaceTarget::Local(source, projections)) => {
                        // A `for` alias has no storage of its own: its element
                        // loans live on the container under the alias root's
                        // projections. Copy from the root so the destination
                        // inherits the views the element actually reads.
                        let (loan_source, loan_projections) =
                            match &self.bindings[source].alias_root {
                                Some(PlaceTarget::Local(root, root_projections)) => {
                                    (*root, root_projections.clone())
                                }
                                _ => (source, projections.clone()),
                            };
                        // A source that reaches a caller-backed container
                        // (a parameter, an out-slot, or an alias of either)
                        // contributes no frame loan even when the source
                        // binding itself records no position.
                        let root = self.alias_resolved_root(source);
                        let caller_backed = matches!(
                            self.bindings[root].kind,
                            BindingKind::Param | BindingKind::OutSlot
                        );
                        if super::place::constant_path(&loan_projections) {
                            self.move_element_loans(loan_source, &loan_projections, id, &[]);
                            if caller_backed
                                && self.state.element_loans.get(&loan_source).is_none()
                            {
                                self.state
                                    .element_loans
                                    .entry(id)
                                    .or_default()
                                    .entry(projections)
                                    .or_default();
                            }
                        } else {
                            // A run-time selection may read any element; copy
                            // the container's loan union, or record the
                            // caller-backed selection as known-safe.
                            let union = self.binding_loans(loan_source);
                            if !union.is_empty() {
                                self.replace_element_loans(id, &[], union);
                            } else if caller_backed {
                                self.state
                                    .element_loans
                                    .entry(id)
                                    .or_default()
                                    .entry(projections)
                                    .or_default();
                            }
                        }
                        self.state.element_loans.get(&id).is_some()
                    }
                    _ => false,
                };
                let copied = carrier_copy_recorded || copied_from_source;
                if !copied && is_view_like(&target) && self.collects_copy_positions(value) {
                    self.record_copy_element_loans(
                        id,
                        &[],
                        value,
                        prepared.lowered(),
                        &target,
                        decl.span,
                    );
                } else if !copied
                    && !is_view_like(&target)
                    && self.may_carry_view(&target)
                    && (self.collects_copy_positions(value)
                        || FunctionChecker::mentions_call(value))
                {
                    // A conditional copy of a carrier hands each arm's view
                    // positions to the destination. The destination is a
                    // struct, not a single view, so the view-like branch above
                    // does not run; the composite collector reads both arms
                    // and records the union under this binding.
                    self.record_copy_element_loans(
                        id,
                        &[],
                        value,
                        prepared.lowered(),
                        &target,
                        decl.span,
                    );
                }
            }
            self.emit_first_value(id, prepared);
        } else {
            self.emit(Statement::Nop);
        }
    }

    /// Emits the IR statement that stores an initializer or assignment value.
    ///
    /// A non-duplicable value that already names a place is an ownership
    /// transfer, so it lowers to a move that copies and then zeroes the
    /// source. Every other value lowers to an assign of the lowered value,
    /// which covers duplicable copies and fresh call results. An assignment's
    /// right-hand side that contains an update pins into a statement temporary
    /// at its own position, so the update completes before the store instead of
    /// sharing one unsequenced C expression with the target's write.
    pub(super) fn emit_store(&mut self, target: Place, ty: &Ty, value: &'a Expr) -> Option<Value> {
        let prepared = self.prepare_store(ty, value);
        let prepared = if super::lower::contains_update(value) {
            match prepared {
                PreparedStore::Assign { value } => PreparedStore::Assign {
                    value: self.pin_update_value(value),
                },
                other => other,
            }
        } else {
            prepared
        };
        let lowered = prepared.lowered().cloned();
        if let Some(value) = lowered.as_ref().filter(|_| is_view_like(ty)) {
            self.keep_view_owners(&target, value);
        }
        self.emit_prepared_store(target, prepared);
        lowered
    }

    /// Prepares a store before its target place exists.
    ///
    /// A `let` or `const` initializer must be resolved before the binding it
    /// initializes is declared, so a name the initializer reads resolves to
    /// the outer binding the declaration may shadow. The caller emits the
    /// prepared shape once the target place is built.
    fn prepare_store(&mut self, ty: &Ty, value: &'a Expr) -> PreparedStore {
        // A type that may own at an instantiation stores as a move too: the
        // emitted move checks the substituted source type and falls back to a
        // plain copy when the instance is duplicable. An unknown destination
        // type takes the same route: the declaration already consumes a named
        // source for it, and its substituted shape may own once the instance
        // is known, so the emitted move stays the one place the source is
        // emptied.
        let owning = !self.sema.table.duplicable(ty) || self.maybe_owns(ty) || ty.is_unknown();
        if owning {
            // A global raw pointer (or raw pointer alias) may reach the
            // destination while the right side runs, so an effectful right
            // side is evaluated before the store releases the old value.
            let raw_alias = self.program.globals.values().any(|global| match &global.ty.kind {
                TyKind::Raw(inner) => inner.as_ref().kind == ty.kind,
                _ => false,
            });
            if raw_alias
                && !self.in_loop_condition
                && matches!(
                    value.kind,
                    ExprKind::Call { .. } | ExprKind::Conditional { .. }
                )
            {
                let lowered = self.lower_value(value);
                let lowered = self.materialize_owning_deref(lowered);
                let temp = self.materialize_value(lowered);
                return PreparedStore::Assign { value: temp };
            }
            // A source element read keeps its run-time index and its bounds
            // guard: the move must empty the slot the read selected, not
            // element zero.
            if let Some((source, _)) = self.pinned_element_place(value) {
                return PreparedStore::Move { source };
            }
            if let Some(source) = self.place_target(value) {
                return PreparedStore::Move {
                    source: self.target_place(&source),
                };
            }
            // An element read from a call result has no place to move out of,
            // so storing it into an owned destination is the v1 element-move
            // limit rather than an assign of a borrowed element. A conditional
            // whose arms are such reads hits the same limit. A maybe-owning
            // destination cannot judge the limit here, so it stays a copy; an
            // unknown destination keeps the declaration's untouched verdict
            // too, because its substituted shape is not known yet.
            if !self.maybe_owns(ty)
                && !ty.is_unknown()
                && (self.is_ownerless_element_move(value)
                    || self.conditional_ownerless_element_move(value))
            {
                self.report_element_move_limit(value.span);
            }
        }
        // A view-element array target binds its elements as views: the
        // elements stay in place while the literal lowers, so the store loans
        // or adopts each element's backing instead of moving it out. A
        // destination that outlives this frame keeps the derived element in
        // place instead, because a backing owned here would die while the
        // destination still reads it.
        let view_elements = self.view_destination_adopts
            && is_view_like(ty)
            && matches!(&value.kind, ExprKind::ArrayLiteral { .. });
        if view_elements {
            self.view_array_literal_depth += 1;
        }
        let saved_guarded_view = self.guarded_view_destination;
        self.guarded_view_destination = is_view_like(ty);
        let lowered = self.lower_value(value);
        self.guarded_view_destination = saved_guarded_view;
        if view_elements {
            self.view_array_literal_depth -= 1;
        }
        // An owned raw-deref read moves its pointee: the store copies the
        // value and the pointee is emptied through its own address. An impure
        // pointer expression is bound once, so the store and the emptying
        // name the same address; a type that only owns after substitution
        // takes the same route.
        let lowered = self.materialize_owning_deref(lowered);
        // A registered destination temporary is adopted by moving its value
        // out: the store copies it into the destination and the move-out
        // empties the temporary, so the statement-end release this temporary
        // joined becomes a no-op. Without the move-out the temporary and the
        // destination would both own the value and the release would free it
        // twice (the whole-result adoption of a take-call result).
        if owning {
            if let ValueKind::Temp(id) = &lowered.kind {
                if self.is_destination_temp(*id) {
                    let source = Place {
                        base: ir::PlaceBase::Temp(*id),
                        projections: Vec::new(),
                        ty: lowered.ty.clone(),
                    };
                    return PreparedStore::AssignThenMoveOut {
                        value: lowered,
                        source,
                    };
                }
            }
        }
        // A consumed projection of a mixed conditional moves the selected
        // member out of each arm's root: the store adopts the value from the
        // arm that produced it, the place arm keeps ownership of its remaining
        // fields, and a fresh arm's root releases only what the move did not
        // take.
        if owning
            && !is_view(ty)
            && !ty.is_unknown()
            && self.consume_needs_conditional_arms(&lowered)
        {
            let lowered = self.consume_conditional_projection(lowered);
            return PreparedStore::Assign { value: lowered };
        }
        // A conditional whose arms project out of ownerless storage
        // (`c ? a.v : mkBox().v`) binds each arm's root through the arm-fill
        // machinery, so the fresh root's un-moved fields release at the
        // statement end and the chosen member still transfers to the
        // destination through the ordinary owned-conditional store. A
        // duplicable selected member takes the same binding: the member copies
        // and the root releases its remaining fields. A condition whose arms
        // already root at a conditional is covered above.
        if !is_view(ty)
            && !ty.is_unknown()
            && matches!(lowered.kind, ValueKind::Conditional { .. })
            && self.conditional_projection_root_owns_residual(&lowered)
            && (owning || self.conditional_needs_arm_fill(&lowered))
        {
            let lowered = self.hoist_ownerless_conditional_arms(lowered);
            return PreparedStore::Assign { value: lowered };
        }
        // A conditional of literals whose view positions read fresh storage
        // (`g ? Holder { names: [mk().v] } : ...`) hands the destination views
        // of fresh results: each arm's root binds for the destination's frame,
        // so the carried views stay valid while the roots' remaining fields
        // release at the scope's end. An owning arm binds its view positions
        // the same way before the whole literal becomes the arm's owner: the
        // destination keeps the views, and a statement-scoped fill would free
        // their backing while the destination still reads it.
        if !is_view(ty)
            && !ty.is_unknown()
            && matches!(lowered.kind, ValueKind::Conditional { .. })
            && self.conditional_has_ownerless_view_positions(&lowered)
        {
            let lowered = self.hoist_view_conditional_arms(lowered);
            return PreparedStore::Assign { value: lowered };
        }
        // A consumed projection of fresh statement-owned storage is a move:
        // a call result's projection is bound to an owned temporary first,
        // while a projection over an existing destination temporary (a
        // materialized call result or a transfer temporary) is moved out
        // directly, so the temporary's release sees the emptied slot instead
        // of freeing what the destination now owns. A run-time element index is
        // bound once, so the move empties the selected slot. A projection over
        // a caller place keeps the ordinary copy: the caller's container owns
        // the element and the existing move paths already cover a named place.
        if owning
            && matches!(
                lowered.kind,
                ValueKind::Member { .. } | ValueKind::Index { .. }
            )
        {
            if self.projection_roots_at_temp(&lowered)
                || self.projection_roots_at_generated_owner(&lowered)
            {
                // The base runs before the index, so the materialized base is
                // filled before the index is pinned.
                let lowered = self.settle_projection_base(lowered);
                let lowered = self.materialize_index_chain(lowered);
                if let Some(source) = self.value_place(&lowered) {
                    return PreparedStore::AssignThenMoveOut {
                        value: lowered,
                        source,
                    };
                }
                return PreparedStore::Assign { value: lowered };
            }
            if !self.projects_from_place(&lowered) {
                let rebound = self.bind_ownerless_projection_root(lowered);
                let rebound = self.materialize_index_chain(rebound);
                if let Some(source) = self.value_place(&rebound) {
                    return PreparedStore::Move { source };
                }
                return PreparedStore::Assign { value: rebound };
            }
        }
        // A fixed-array copy takes its source's address, and C cannot name the
        // address of a member of a call result: an ownerless projection root
        // binds to a local first, so the copy names an addressable value. An
        // owning root is bound above; this branch covers a root that owns
        // nothing to release, and a chain that already roots in storage keeps
        // its spelling. A chain that roots at a conditional binds per arm
        // instead: the conditional itself has no lvalue. A bare conditional
        // whose arm projects through a nested conditional distributes the same
        // way, because its arm would otherwise name a member of a struct
        // conditional's temporary.
        if !owning
            && ty.is_fixed_array()
            && (matches!(
                lowered.kind,
                ValueKind::Member { .. } | ValueKind::Index { .. }
            ) || self.arms_project_through_conditional(&lowered))
            && (!self.projects_from_place(&lowered) || self.roots_in_conditional(&lowered))
        {
            let lowered = self.bind_fixed_array_root(lowered);
            return PreparedStore::Assign { value: lowered };
        }
        // A fixed-array destination's conditional has the same gap when an arm
        // projects out of a fresh result (`c ? a.row : mkBox().row`): the arm
        // names no lvalue to copy from. The projection distributes into the
        // arms and each ownerless arm's root binds, so the per-arm copy always
        // reads a place. An owned instance reaches this branch too, because the
        // owned-conditional paths above only cover arms that root at a
        // conditional or at a place.
        if ty.is_fixed_array()
            && matches!(lowered.kind, ValueKind::Conditional { .. })
            && self.conditional_has_ownerless_projection_arm(&lowered)
        {
            let lowered = self.bind_fixed_array_root(lowered);
            return PreparedStore::Assign { value: lowered };
        }
        // A view bound to a projection of fresh ownerless storage — a call
        // result, a struct literal, or a conditional whose value is such an
        // aggregate — binds the backing to a local in the view's scope, so the
        // scope's cleanup releases it after the view's last use and an escaped
        // view is rejected. A chain that already roots at a place, or a value
        // that owns nothing, is returned unchanged.
        //
        // A conditional whose arms project an ownerless literal directly
        // (`c ? (P { a, b }).a : (Q { a, b }).a`) is not bound here: its value
        // is the projected view, and binding each arm's root eagerly would run
        // both arms. Such a shape keeps its unreleased backing. A view-element
        // array binds every element the same way, so a temporary element's
        // backing adopts a scoped owner while a place element keeps its loan.
        let lowered = if (is_view(ty) || (self.view_destination_adopts && is_view_like(ty)))
            && !self.projects_from_place(&lowered)
        {
            self.bind_view_projection_root(lowered)
        } else {
            lowered
        };
        PreparedStore::Assign { value: lowered }
    }

    /// Emits a store prepared by [`Self::prepare_store`].
    fn emit_prepared_store(&mut self, target: Place, prepared: PreparedStore) {
        match prepared {
            PreparedStore::Move { source } => self.emit(Statement::Move { target, source }),
            PreparedStore::Assign { value } => {
                self.emit_value_into_target(target, value, false);
            }
            PreparedStore::AssignThenMoveOut { value, source } => {
                self.emit_value_into_target(target, value, false);
                self.emit(Statement::MoveOut { place: source });
            }
        }
    }

    /// Stores the initializer of a new local and records the statements that do.
    fn emit_first_value(&mut self, id: usize, prepared: PreparedStore) {
        let place = self.binding_place(id);
        let saved_declaration = self.in_declaration_initializer;
        self.in_declaration_initializer = true;
        let from = self.builder.point();
        self.emit_prepared_store(place, prepared);
        let to = self.builder.point();
        self.in_declaration_initializer = saved_declaration;
        let local = self.bindings[id].ir_name.clone();
        self.builder.origins_mut().initializers.push(ir::origins::Initializer { local, from, to });
    }

    /// Checks a `const` binding.
    pub(super) fn check_const(&mut self, decl: &'a ConstStmt) {
        self.current_span = decl.span;
        let declared = decl.ty.as_ref().map(|ty| self.resolve(ty));
        if let Some(ty) = &declared {
            self.check_nullable_decl(ty, decl.span);
        }
        // A struct literal materializes its fields in this new binding's own
        // frame storage, so a frame- or caller-backed view field is accepted
        // here and its loan follows the binding below.
        let saved_literal_views = self.literal_views;
        self.literal_views = if FunctionChecker::is_frame_literal(&decl.value)
            || self.conditional_frame_literal(&decl.value)
        {
            LiteralViews::Frame
        } else {
            LiteralViews::Escaping
        };
        let value_ty = {
            // A view-element array initializer binds its elements as views,
            // so the evaluation must not consume an owned element source.
            let view_elements = declared
                .as_ref()
                .is_some_and(is_view_like)
                && matches!(&decl.value.kind, ExprKind::ArrayLiteral { .. });
            if view_elements {
                self.view_array_literal_depth += 1;
            }
            let value_ty = self.eval(&decl.value);
            if view_elements {
                self.view_array_literal_depth -= 1;
            }
            value_ty
        };
        self.literal_views = saved_literal_views;
        // A literal carrier's view positions are captured before the binding
        // is declared, exactly as in `check_let`.
        let literal_positions = self.literal_view_loan_positions(&decl.value);
        let target = declared.or(Some(value_ty)).unwrap_or_else(Ty::unknown);
        // As in `check_let`, the store, the ownership effect, and the null
        // check resolve before the binding is declared, so the initializer's
        // names tie to the outer bindings they may shadow.
        let prepared = self.prepare_store(&target, &decl.value);
        let lowered = prepared.lowered();
        let effect = self.prepare_binding_effect(&target, &decl.value, lowered);
        self.check_value_into(&decl.value, &target, decl.span);
        // A conditional carrier's arms are collected before the binding is
        // declared, exactly as in `check_let`, so a shadowing initializer
        // names the outer binding each arm reads.
        let carrier_copy = if !is_view_like(&target)
            && self.may_carry_view(&target)
            && self.place_target(&decl.value).is_none()
            && (self.collects_copy_positions(&decl.value)
                || FunctionChecker::mentions_call(&decl.value))
        {
            Some(self.snapshot_copy_element_loans(&decl.value, lowered, &target, &[]))
        } else {
            None
        };
        // A shadowing place source names the outer binding, so it is captured
        // before the new name is declared, exactly as in `check_let`.
        let copy_source = self.place_target(&decl.value);
        let mut copy_roots = BTreeSet::new();
        self.expr_view_roots(&decl.value, &mut copy_roots);
        let copy_provenance = self.store_source_provenance(&decl.value);
        let initial_sources = self.source_atoms(&copy_provenance);
        let id = self.declare_local(&decl.name, target.clone(), true, decl.name_span);
        if is_view_like(&target)
            && self.call_result_view_with_fresh_argument(&decl.value)
        {
            self.call_view_locals.insert(id);
        }
        self.bindings[id].static_view_carrier =
            self.static_initializer(&decl.value, &target);
        if !matches!(copy_provenance, Provenance::None) {
            self.bindings[id].copy_source = Some(copy_provenance);
        }
        self.transfer_opaque_store_duties(id, &copy_roots, &decl.value, &[], decl.span);
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        self.state
            .places
            .entry(id)
            .or_default()
            .strong_update_sources(initial_sources);
        self.apply_binding_effect(id, effect, decl.span);
        // A carrier binding keeps the backings its view-like positions read,
        // exactly as in `check_let`.
        if !is_view_like(&target) {
            if let Some(lowered) = prepared.lowered() {
                let owners = self.carried_view_owners(lowered, false);
                self.refuse_ending_owners(id, &owners, decl.span);
                self.set_binding_carried_owners(id, owners);
            }
            // A literal carrier's accepted view positions follow the binding,
            // exactly as in `check_let`.
            if !literal_positions.is_empty() {
                self.record_literal_view_positions(id, &[], &literal_positions, decl.span);
            }
        }
        // A carrier or view copy hands its view positions to the new binding —
        // for a view-like array exactly as in `check_let`, so a later escape
        // or backing write through the copy is judged like the source's own.
        // A place read with constant projections transfers the positions it
        // selects; a conditional, an array literal, or a run-time read
        // supplies its positions arm by arm and is written as one union.
        let carrier_copy_recorded = if let Some(copied) = carrier_copy {
            self.apply_copy_element_loans(id, &[], copied, decl.span);
            true
        } else {
            false
        };
        let copied = match copy_source {
            Some(PlaceTarget::Local(source, projections))
                if super::place::constant_path(&projections) =>
            {
                self.move_element_loans(source, &projections, id, &[]);
                true
            }
            _ => false,
        };
        if !carrier_copy_recorded
            && !copied
            && is_view_like(&target)
            && self.collects_copy_positions(&decl.value)
        {
            self.record_copy_element_loans(
                id,
                &[],
                &decl.value,
                prepared.lowered(),
                &target,
                decl.span,
            );
        } else if !carrier_copy_recorded
            && !copied
            && !is_view_like(&target)
            && self.may_carry_view(&target)
            && (self.collects_copy_positions(&decl.value)
                || FunctionChecker::mentions_call(&decl.value))
        {
            // A `const` carrier copy records the same positions a `let` copy
            // does: the destination's views read the arms' backings, so a
            // later write through one of those owners still finds the live
            // loan.
            self.record_copy_element_loans(
                id,
                &[],
                &decl.value,
                prepared.lowered(),
                &target,
                decl.span,
            );
        }
        self.emit_first_value(id, prepared);
    }

    /// Reports W10000 for every declared local that was never used.
    ///
    /// A local counts as used once it is read, moved, or written; only the
    /// declaration's own initializer store does not mark it, so `let x = f();`
    /// with no later use warns while a value written through by index does not.
    /// Parameters, out-param slots, globals, and temporaries are outside the
    /// rule, and the warning is suppressed during a speculative pass that only
    /// computes flow state.
    pub(super) fn report_unused_locals(&mut self) {
        let unused: Vec<(String, Span)> = self
            .bindings
            .iter()
            .filter(|binding| binding.kind == BindingKind::Local && !binding.used)
            .map(|binding| (binding.name.clone(), binding.span))
            .collect();
        for (name, span) in unused {
            self.warn("W10000", format!("unused local '{name}'"), span);
        }
    }

    /// Applies an initializer's ownership effect to the binding it initializes.
    ///
    /// A view bound from a local or a parameter carries a loan of that owner:
    /// a `take` or `borrow` parameter is storage the callee may not move or
    /// write while a use of the derived view is still reachable. A view value
    /// that already carries a loan shares it; a fresh derivation creates one.
    /// A writable view derived from a read-only loan is `E10041`.
    pub(super) fn bind_value(
        &mut self,
        id: usize,
        target: &Ty,
        value: &Expr,
        lowered: Option<&Value>,
        span: Span,
    ) {
        // An exact whole-binding self-assignment copies a view value onto
        // itself: the store is a no-op, so the binding keeps both its loans and
        // its per-position record. Replacing them would drop the element loans
        // the copy already carries, and a later escape would go unreported.
        if is_view_like(target) && self.is_exact_self_assign(id, &[], value) {
            return;
        }
        let effect = self.prepare_binding_effect(target, value, lowered);
        self.bindings[id].rebound = true;
        let source = self.store_source_provenance(value);
        let atoms = self.source_atoms(&source);
        if !matches!(source, Provenance::None) {
            self.bindings[id].copy_source = Some(source);
        }
        self.apply_binding_effect(id, effect, span);
        // Every assignment is a strong update: the binding now holds exactly
        // the value's sources. A branch or loop that runs the assignment on
        // one path only joins this set with the other path in `merge`.
        self.state
            .places
            .entry(id)
            .or_default()
            .strong_update_sources(atoms);
    }

    /// Resolves the ownership effect an initializer has on the new binding.
    ///
    /// A view binding ties to the owner its provenance names and shares or
    /// creates a loan; a non-duplicable value that names a place is a move
    /// from that place. Resolving the effect before the binding is declared
    /// keeps a name the initializer reads tied to the outer binding the
    /// declaration may shadow, so the flow state and the emitted store agree
    /// on which binding was moved or loaned. `lowered` is the initializer's
    /// lowered value when it has one: a view over an ownerless value derives
    /// from the statement temporary the lowering created, and only the lowered
    /// value knows that temporary's identity.
    fn prepare_binding_effect(
        &self,
        target: &Ty,
        value: &Expr,
        lowered: Option<&Value>,
    ) -> BindingEffect {
        // A transparent `unsafe` or cast wrapper keeps the operand's storage
        // and ownership effect, so a conditional behind one is judged exactly
        // as its bare twin is at a binding, a `const`, and a whole assignment.
        let value = super::expr::structural_wrapper_inner(value);
        if self.maybe_owns(target) {
            // The flow keeps copy semantics for a maybe-owning target; the
            // sources are only marked as consumed so a later use deposits the
            // duplicability duty.
            let mut sources = Vec::new();
            if let Some(source) = self.place_target(value) {
                sources.push(source);
            } else {
                sources.extend(self.maybe_owning_move_sources(value));
                if sources.is_empty() {
                    sources.extend(self.maybe_owning_projection_move_sources(value));
                }
            }
            // A concrete owning or lend arm keeps its per-instance duty at a
            // maybe-owning destination: the destination instance decides
            // whether the store moves it or copies it.
            sources.extend(self.conditional_move_sources(value));
            if sources.is_empty() {
                return BindingEffect::None;
            }
            return BindingEffect::MoveIfOwning {
                sources,
                definite_sources: false,
                destination: target.clone(),
            };
        }
        if is_view_like(target) {
            // A view array's elements are independent loans, so the binding
            // records one loan per element owner instead of sharing only the
            // first element's loan, which a mixed element list would
            // otherwise drop; a single view keeps sharing the loan it
            // already carries.
            let sources = if matches!(&value.kind, ExprKind::ArrayLiteral { .. }) {
                BTreeSet::new()
            } else {
                self.view_loans(value)
            };
            return BindingEffect::View {
                provenance: match self.view_provenance(value) {
                    Provenance::None => lowered
                        .map(|lowered| self.lowered_view_provenance(lowered))
                        .unwrap_or(Provenance::None),
                    provenance => provenance,
                },
                kind: self.view_loan_kind(value),
                sources,
                owners: self.view_owners(value, lowered),
            };
        }
        // A conditional with a type-parameter arm owns only at some
        // instances. Record the arm as a maybe-owning source so the
        // per-instance audit reports for an owning instantiation and stays
        // silent at the definition; a plain conditional source would report
        // immediately. Concrete owning arms keep their ordinary conditional
        // duty, so a mixed T + concrete store matches the concrete twin.
        if matches!(value.kind, ExprKind::Conditional { .. })
            && !self.sema.table.duplicable(target)
        {
            let mut sources = self.maybe_owning_move_sources(value);
            // Only a conditional with a type-parameter arm needs the deferred
            // per-instance effect; a concrete conditional keeps the immediate
            // conditional move below, and a duplicable destination copies.
            if !sources.is_empty() {
                sources.extend(self.conditional_move_sources(value));
                return BindingEffect::MoveIfOwning {
                    sources,
                    definite_sources: true,
                    destination: target.clone(),
                };
            }
        }
        if self.sema.table.duplicable(target) {
            return BindingEffect::None;
        }
        // A projection over a conditional owns at some instances even when the
        // value is not itself a conditional node (`(c ? a : b).field`).
        let mut projected = self.maybe_owning_projection_move_sources(value);
        if !projected.is_empty() {
            projected.extend(self.conditional_projection_move_sources(value));
            return BindingEffect::MoveIfOwning {
                sources: projected,
                definite_sources: true,
                destination: target.clone(),
            };
        }
        if let Some(source) = self.place_target(value) {
            return BindingEffect::Move { source };
        }
        let mut sources = self.conditional_move_sources(value);
        if sources.is_empty() {
            sources = self.conditional_projection_move_sources(value);
        }
        if !sources.is_empty() {
            return BindingEffect::ConditionalMove { sources };
        }
        let sources = self.conditional_projection_move_sources(value);
        if !sources.is_empty() {
            return BindingEffect::ConditionalMove { sources };
        }
        BindingEffect::None
    }

    /// True when a conditional source binding is a lend parameter.
    ///
    /// A by-value, `const`, or `borrow` parameter is call-scoped; a local and
    /// a `take` parameter own their value and move definitely.
    fn source_is_lend(&self, source: &PlaceTarget) -> bool {
        let PlaceTarget::Local(id, _) = source else {
            return false;
        };
        let binding = &self.bindings[*id];
        // An out-slot owns its incoming value; the `borrow T?` carve-out is a
        // destination rule, not a source exemption.
        binding.kind == BindingKind::Param && binding.mode != Mode::Take
    }

    /// Records a prepared ownership effect on the binding that just declared.
    fn apply_binding_effect(&mut self, id: usize, effect: BindingEffect, span: Span) {
        match effect {
            BindingEffect::None => {}
            BindingEffect::Move { source } => self.move_target(source, span),
            BindingEffect::ConditionalMove { sources } => {
                for source in sources {
                    // The assignment target is written by the conditional, so
                    // it stays initialized; only the other arms are moves.
                    if let PlaceTarget::Local(source_id, projections) = &source {
                        if *source_id == id && projections.is_empty() {
                            continue;
                        }
                    }
                    self.move_target(source, span);
                }
            }
            BindingEffect::MoveIfOwning {
                sources,
                definite_sources,
                destination,
            } => {
                // A move whose destination is a writable parameter slot may be
                // the `borrow T?` out-slot carve-out at some instance, so the
                // per-instance audit exempts a nullable substitution there.
                // Every other destination keeps the strict lend judgment.
                let into_slot = matches!(
                    self.bindings[id].kind,
                    BindingKind::Param | BindingKind::OutSlot
                ) && self.bindings[id].mode == Mode::Borrow;
                for source in sources {
                    if let PlaceTarget::Local(source_id, projections) = &source {
                        if *source_id == id && projections.is_empty() {
                            continue;
                        }
                    }
                    if into_slot {
                        self.mark_moved_into_slot_if_owning_into(source, span, &destination);
                    } else if definite_sources && !self.source_is_lend(&source) {
                        // A concrete destination moves a local or take source
                        // definitely; a later use reports the moved value as
                        // the concrete twin does. A lend parameter keeps the
                        // per-instance duty (E10034 for an owning instance).
                        self.move_target(source, span);
                    } else {
                        self.mark_moved_if_owning_into(source, span, &destination);
                    }
                }
            }
            BindingEffect::View {
                provenance,
                kind,
                sources,
                owners,
            } => {
                let mut loans: BTreeSet<LoanId> = BTreeSet::new();
                if sources.is_empty() {
                    // A fresh derivation creates one loan per owner: a direct
                    // owner, every arm of a conditional, and every statement
                    // temporary the lowered value reads through.
                    for owner in owners {
                        if let Some(loan) = self.record_view_loan(owner, kind, span) {
                            loans.insert(loan);
                        }
                    }
                } else {
                    // An existing loan is shared; the binding's use of it keeps
                    // the loan live. A binding owner behind the shared loans
                    // needs no second loan; a temporary owner still does.
                    for loan in &sources {
                        self.record_event(LoanEventKind::Used { loan: *loan }, span);
                    }
                    loans.extend(sources);
                    for owner in owners {
                        if matches!(owner, LoanOwner::Temp(_)) {
                            if let Some(loan) = self.record_view_loan(owner, kind, span) {
                                loans.insert(loan);
                            }
                        }
                    }
                }
                self.set_binding_loans(id, loans);
                self.bindings[id].provenance = provenance;
            }
        }
    }

    /// Creates a persistent loan of an owner and reports the one inline error.
    ///
    /// A writable view derived from a read-only borrow is `E10041`. The loan's
    /// id is interned from its origin, so a speculative pass and the reporting
    /// pass agree on it and the loop fixpoint does not multiply ids once per
    /// iteration. The loan request and the loan itself are recorded as events
    /// only on the reporting pass; whether the request conflicts with a live
    /// loan is decided by the liveness post-pass.
    pub(super) fn record_view_loan(
        &mut self,
        owner: LoanOwner,
        kind: LoanKind,
        span: Span,
    ) -> Option<LoanId> {
        let loan = self.intern_loan(LoanOrigin::new(owner, kind, span));
        if let LoanOwner::Binding(owner) = owner {
            if self.report_diagnostics
                && kind == LoanKind::Exclusive
                && self.is_readonly_borrow(owner)
            {
                let name = self.bindings[owner].name.clone();
                self.error(
                    "E10041",
                    format!("cannot write through a view of read-only borrow '{name}'"),
                    "take the owner by `borrow`",
                    span,
                );
                return None;
            }
        }
        if self.report_diagnostics {
            self.record_event(LoanEventKind::Request { owner, kind }, span);
            self.record_event(LoanEventKind::Created { loan, owner, kind }, span);
        }
        Some(loan)
    }

    /// Records a view loan with the source field paths the view names.
    ///
    /// The liveness pass still keys the loan by its owner; the paths are used
    /// only by the write check, which may skip a conflict when every live loan
    /// on that owner reaches a disjoint field.
    pub(super) fn record_view_loan_with_paths(
        &mut self,
        owner: LoanOwner,
        paths: Vec<Vec<crate::types::PlacePathStep>>,
        kind: LoanKind,
        span: Span,
    ) -> Option<LoanId> {
        let loan = self.record_view_loan(owner, kind, span)?;
        if matches!(owner, LoanOwner::Binding(_)) && !paths.is_empty() {
            self.loan_source_paths
                .entry(loan)
                .or_default()
                .extend(paths);
        }
        Some(loan)
    }

    /// Checks an `if`, applying null narrowing to each branch.
    ///
    /// A branch that cannot fall through does not contribute to the join: the
    /// state after the `if` is the state of the branches that still reach it.
    pub(super) fn check_if(&mut self, decl: &'a IfStmt) {
        self.eval(&decl.condition);
        let (then_facts, else_facts) = self.condition_facts(&decl.condition);
        let before = self.state.clone();

        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        // The condition is a full expression: what it made is released once
        // its value is known, before either branch runs.
        let floor = self.owner_floor();
        let condition = self.lower_value(&decl.condition);
        let condition = self.drain_condition(floor, &decl.condition, condition);
        self.terminate(Terminator::Branch {
            condition,
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });

        self.switch_to(then_block);
        for (owner, projections, non_null) in &then_facts {
            self.apply_narrowing(owner, projections, *non_null);
        }
        self.check_block(&decl.then_block);
        let then_terminated = self.is_terminated();
        let then_state = self.state.clone();
        if !then_terminated {
            self.terminate(Terminator::Goto(join));
        }

        self.state = before;
        self.switch_to(else_block);
        for (owner, projections, non_null) in &else_facts {
            self.apply_narrowing(owner, projections, *non_null);
        }
        match &decl.else_branch {
            Some(ElseBranch::If(nested)) => {
                // Its branch belongs to its own line, not to the last statement
                // of the arm before it.
                self.current_span = nested.span;
                self.check_if(nested);
            }
            Some(ElseBranch::Block(block)) => self.check_block(block),
            None => {}
        }
        let else_terminated = self.is_terminated();
        let else_state = self.state.clone();
        if !else_terminated {
            self.terminate(Terminator::Goto(join));
        }

        self.state = match (then_terminated, else_terminated) {
            (true, false) => else_state,
            (false, true) => then_state,
            _ => Self::merge(then_state, else_state),
        };
        self.switch_to(join);
    }

    /// The narrowing facts that hold on a condition's true and false edges.
    ///
    /// A direct null comparison gives its fact and the negated fact. A
    /// conjunction's true edge combines both operands; a disjunction's false
    /// edge combines both failed operands. The other edge of a conjunction or
    /// disjunction has no safe single fact, so it stays empty.
    pub(super) fn condition_facts(
        &self,
        condition: &Expr,
    ) -> (
        Vec<(super::place::NarrowOwner, Vec<ir::Projection>, bool)>,
        Vec<(super::place::NarrowOwner, Vec<ir::Projection>, bool)>,
    ) {
        if let ExprKind::Binary { op, left, right } = &condition.kind {
            match op {
                BinaryOp::LogicalAnd => {
                    let (left_true, _) = self.condition_facts(left);
                    let (right_true, _) = self.condition_facts(right);
                    // The right operand can write a place the left comparison
                    // proved non-null (a `borrow`/`take` argument or an
                    // assignment). Such a fact no longer holds in the body.
                    let mut facts: Vec<_> = left_true
                        .into_iter()
                        .filter(|(owner, projections, _)| {
                            !self.expression_writes_owner(right, owner, projections)
                        })
                        .collect();
                    facts.extend(right_true);
                    return (facts, Vec::new());
                }
                BinaryOp::LogicalOr => {
                    let (_, left_false) = self.condition_facts(left);
                    let (_, right_false) = self.condition_facts(right);
                    let mut facts: Vec<_> = left_false
                        .into_iter()
                        .filter(|(owner, projections, _)| {
                            !self.expression_writes_owner(right, owner, projections)
                        })
                        .collect();
                    facts.extend(right_false);
                    return (Vec::new(), facts);
                }
                _ => {}
            }
        }
        if let Some((owner, projections, non_null)) = self.narrowing(condition) {
            return (
                vec![(owner.clone(), projections.clone(), non_null)],
                vec![(owner, projections, !non_null)],
            );
        }
        (Vec::new(), Vec::new())
    }

    /// True when an expression can write the binding `id`.
    ///
    /// An assignment or update anywhere in the expression is enough. A call
    /// can write through any `borrow` or `take` argument rooted at the
    /// binding; a plain read-only argument cannot. The walk is conservative for
    /// nested calls and literals and only keeps the common read-only
    /// short-circuit chain (`s != null && len(s) > 0`) narrowed.
    /// The declared parameter modes of a call's callee, when it has them.
    pub(super) fn call_parameter_modes(&self, callee: &Expr) -> Option<Vec<crate::ast::Mode>> {
        if let Some(id) = self.func_binding_callee(callee) {
            return self.callable_modes(&self.bindings[id].ty);
        }
        if let Some(field_ty) = self.callee_field_type(callee) {
            if let Some(params) = self.callable_signature(&field_ty) {
                return Some(params.into_iter().map(|(mode, _)| mode).collect());
            }
        }
        if let Some(ty) = self.recorded_ty(callee) {
            if let Some(modes) = self.callable_modes(&ty) {
                return Some(modes);
            }
        }
        self.callee_name(callee)
            .and_then(|name| self.callee_modes(&name))
    }

    fn expression_writes_owner(
        &self,
        expr: &Expr,
        owner: &super::place::NarrowOwner,
        projections: &[ir::Projection],
    ) -> bool {
        if super::lower::contains_update(expr) {
            return true;
        }
        let paths_overlap = |left: &[ir::Projection], right: &[ir::Projection]| {
            left.starts_with(right) || right.starts_with(left)
        };
        let same_place = |candidate: &Expr| match owner {
            super::place::NarrowOwner::Local(id) => self
                .plain_binding(candidate)
                .is_some_and(|(other, path)| other == *id && paths_overlap(&path, projections)),
            super::place::NarrowOwner::Global(global) => matches!(
                self.place_target(candidate),
                Some(PlaceTarget::Global(ref other, ref path))
                    if other == global && paths_overlap(path, projections)
            ),
        };
        match &expr.kind {
            ExprKind::Call { callee, args, .. } => {
                // A module owner has no call effect summary: any user or ffi
                // call may write it, so a left fact cannot survive the call.
                if matches!(owner, super::place::NarrowOwner::Global(_))
                    && self.call_may_write_globals(callee)
                {
                    return true;
                }
                // A raw pointer argument may alias a local owner; the call has
                // no alias summary, so it is treated as a possible write.
                if matches!(owner, super::place::NarrowOwner::Local(_))
                    && self.call_may_write_globals(callee)
                    && args
                        .iter()
                        .any(|arg| matches!(self.ty(&arg.value).kind, TyKind::Raw(_)))
                {
                    return true;
                }
                // The declaration is authoritative: a call may omit the
                // written `borrow`/`take` marker and still write through the
                // declared parameter mode.
                let declared = self.call_parameter_modes(callee);
                let dot = self.is_dot_call(callee);
                let callable_field = self.callee_field_type(callee).is_some();
                let mut offset = if dot && !callable_field { 1 } else { 0 };
                let receiver_writes = if dot && !callable_field {
                    match &callee.kind {
                        ExprKind::Member { base, .. } => {
                            let mode = declared
                                .as_ref()
                                .and_then(|modes| modes.first().copied())
                                .unwrap_or(crate::ast::Mode::None);
                            matches!(
                                mode,
                                crate::ast::Mode::Borrow | crate::ast::Mode::Take
                            ) && same_place(base)
                        }
                        _ => false,
                    }
                } else {
                    false
                };
                if receiver_writes {
                    return true;
                }
                if offset > declared.as_ref().map_or(0, Vec::len) {
                    offset = 0;
                }
                args.iter().enumerate().any(|(index, arg)| {
                    let mode = declared
                        .as_ref()
                        .and_then(|modes| modes.get(index + offset).copied())
                        .unwrap_or(arg.marker);
                    matches!(
                        mode,
                        crate::ast::Mode::Borrow | crate::ast::Mode::Take
                    ) && same_place(&arg.value)
                        || self.expression_writes_owner(&arg.value, owner, projections)
                }) || self.expression_writes_owner(callee, owner, projections)
            }
            ExprKind::Binary { left, right, .. } => {
                self.expression_writes_owner(left, owner, projections)
                    || self.expression_writes_owner(right, owner, projections)
            }
            ExprKind::Unary { operand, .. } => self.expression_writes_owner(operand, owner, projections),
            ExprKind::Index { base, index } => {
                self.expression_writes_owner(base, owner, projections)
                    || self.expression_writes_owner(index, owner, projections)
            }
            ExprKind::Member { base, .. } => self.expression_writes_owner(base, owner, projections),
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                self.expression_writes_owner(value, owner, projections)
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.expression_writes_owner(condition, owner, projections)
                    || self.expression_writes_owner(then_value, owner, projections)
                    || self.expression_writes_owner(else_value, owner, projections)
            }
            ExprKind::Unsafe(inner) => self.expression_writes_owner(inner, owner, projections),
            ExprKind::StructLiteral { fields, .. } => fields
                .iter()
                .any(|field| self.expression_writes_owner(&field.value, owner, projections)),
            ExprKind::ArrayLiteral { elements, fill } => {
                elements
                    .iter()
                    .any(|element| self.expression_writes_owner(element, owner, projections))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.expression_writes_owner(fill, owner, projections))
            }
            ExprKind::IntrinsicCall { args, .. } => args.iter().any(|arg| match arg {
                crate::ast::IntrinsicArg::Expr(inner) => {
                    self.expression_writes_owner(inner, owner, projections)
                }
                crate::ast::IntrinsicArg::Type(_) => false,
            }),
            ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
                crate::ast::TemplatePiece::Placeholder(inner) => {
                    self.expression_writes_owner(inner, owner, projections)
                }
                crate::ast::TemplatePiece::Literal(_) => false,
            }),
            ExprKind::Lambda { .. } => false,
            _ => false,
        }
    }

    /// True when a narrowing fact already holds in the current state.
    pub(super) fn fact_holds(
        &self,
        owner: &super::place::NarrowOwner,
        projections: &[ir::Projection],
    ) -> bool {
        match owner {
            super::place::NarrowOwner::Local(id) => {
                self.state.place(*id).is_narrowed(projections)
            }
            super::place::NarrowOwner::Global(id) => self
                .state
                .global_narrowed
                .contains(&(id.clone(), projections.to_vec())),
        }
    }

    /// Applies every fact in a condition edge.
    pub(super) fn apply_facts(
        &mut self,
        facts: &[(super::place::NarrowOwner, Vec<ir::Projection>, bool)],
    ) {
        for (owner, projections, non_null) in facts {
            self.apply_narrowing(owner, projections, *non_null);
        }
    }

    /// Captures which facts already held before a transient edge.
    pub(super) fn fact_states(
        &self,
        facts: &[(super::place::NarrowOwner, Vec<ir::Projection>, bool)],
    ) -> Vec<bool> {
        facts
            .iter()
            .map(|(owner, projections, _)| self.fact_holds(owner, projections))
            .collect()
    }

    /// Restores facts after evaluating a right operand, dropping any fact the
    /// operand itself wrote.
    pub(super) fn restore_facts_after(
        &mut self,
        facts: &[(super::place::NarrowOwner, Vec<ir::Projection>, bool)],
        states: &[bool],
        right: &Expr,
    ) {
        for ((owner, projections, non_null), held) in facts.iter().zip(states) {
            if self.expression_writes_owner(right, owner, projections) {
                self.apply_narrowing(owner, projections, false);
            } else if *held {
                self.apply_narrowing(owner, projections, *non_null);
            } else {
                self.apply_narrowing(owner, projections, false);
            }
        }
    }

    /// Records that a place path is (or is not) known to be not null.
    pub(super) fn apply_narrowing(
        &mut self,
        owner: &super::place::NarrowOwner,
        projections: &[ir::Projection],
        non_null: bool,
    ) {
        match owner {
            super::place::NarrowOwner::Local(id) => {
                let key = projections.to_vec();
                self.with_place(*id, |place| {
                    if non_null {
                        place.narrowed.insert(key);
                    } else {
                        place.narrowed.remove(&key);
                    }
                });
            }
            super::place::NarrowOwner::Global(id) => {
                let key = (id.clone(), projections.to_vec());
                if non_null {
                    self.state.global_narrowed.insert(key);
                } else {
                    self.state.global_narrowed.remove(&key);
                }
            }
        }
    }


    /// Checks a `switch` statement.
    ///
    /// Each clause starts from the join of the pre-switch state and the
    /// previous clause's fall-through, so a value assigned only on one case
    /// does not count as assigned after the switch. A missing default adds the
    /// pre-switch state as an exit path.
    pub(super) fn check_switch(&mut self, decl: &'a SwitchStmt) {
        self.eval(&decl.scrutinee);
        // The scrutinee is a full expression: what it made is released once
        // its value is known, before a clause is chosen.
        let floor = self.owner_floor();
        let scrutinee = self.lower_value(&decl.scrutinee);
        let scrutinee = self.drain_condition(floor, &decl.scrutinee, scrutinee);
        let scrutinee = if Self::switch_scrutinee_needs_settle(&scrutinee) {
            self.materialize_check_result(scrutinee)
        } else {
            scrutinee
        };
        let pre = self.state.clone();
        let floor = self.scopes.len();
        let exit = self.new_block();

        let mut arms: Vec<(Value, BlockId)> = Vec::new();
        let mut clause_blocks: Vec<BlockId> = Vec::new();
        let mut default_block = exit;
        let mut has_default = false;
        for clause in &decl.clauses {
            let block = self.new_block();
            clause_blocks.push(block);
            match &clause.label {
                SwitchLabel::Case(value) => {
                    // Keep the written label as a value so an enum member is
                    // rendered with its `E.V` spelling rather than folded.
                    let label = self.lower_value(value);
                    arms.push((label, block));
                }
                SwitchLabel::Default => {
                    default_block = block;
                    has_default = true;
                }
            }
        }
        self.terminate(Terminator::Switch {
            value: scrutinee,
            arms,
            default: default_block,
            join: exit,
        });

        let mut exit_states: Vec<FlowState> = Vec::new();
        if !has_default {
            exit_states.push(pre.clone());
        }
        let mut fallthrough: Option<FlowState> = None;
        for (index, clause) in decl.clauses.iter().enumerate() {
            let mut entry = pre.clone();
            if let Some(previous) = &fallthrough {
                entry = Self::merge(entry, previous.clone());
            }
            self.state = entry;
            self.switch_to(clause_blocks[index]);
            self.exits.push(ExitFrame::new(exit, None, floor, floor));
            let clause_scope = self.push_scope(decl.span);
            if let SwitchLabel::Case(value) = &clause.label {
                self.eval(value);
            }
            for statement in &clause.statements {
                if self.is_terminated() {
                    // The clause body already left through a terminator, so
                    // this statement cannot be reached.
                    self.warn("W10003", "unreachable code", stmt_span(statement));
                    break;
                }
                self.check_stmt(statement);
            }
            if self.is_terminated() {
                // The clause left through `return`, `break`, or `continue`,
                // and that edge already ran the clause scope's cleanup (or the
                // clause diverged). Leaving it must not check its deferred
                // blocks again.
                self.close_scope_after_edge();
            } else {
                // A clause that completes normally and registered cleanup (a
                // `defer`, an owner, a scope release) leaves its scope like a
                // block does: the scope-end marker runs that cleanup before the
                // fallthrough or the exit. A clause with nothing to clean up
                // keeps its unmarked exit.
                if self.scope_registers_cleanup() {
                    self.emit(Statement::ScopeEnd { scope: clause_scope });
                }
                self.pop_scope();
            }
            let terminated = self.is_terminated();
            let frame = self.exits.pop().expect("switch frame");
            if frame.saw_break {
                exit_states.push(frame.break_state);
            }
            if !terminated {
                // A non-empty body that can complete normally falls into the
                // next label; a stacked empty label does not warn.
                let has_next_label = index + 1 < decl.clauses.len();
                if has_next_label && !clause.statements.is_empty() {
                    self.warn(
                        "W10002",
                        "case falls through to the next label",
                        clause.span,
                    );
                }
                let target = clause_blocks.get(index + 1).copied().unwrap_or(exit);
                self.terminate(Terminator::Goto(target));
                // A clause with no following clause falls straight out of the
                // switch, so its state is an exit path and must join the code
                // after the switch.
                if target == exit {
                    exit_states.push(self.state.clone());
                }
                fallthrough = Some(self.state.clone());
            } else {
                fallthrough = None;
            }
        }

        self.state = exit_states
            .into_iter()
            .reduce(Self::merge)
            .unwrap_or_else(|| pre.clone());
        self.switch_to(exit);
    }

    /// Checks a deferred block.
    ///
    /// The block's IR is lowered at registration, but its ownership effects are
    /// checked on each scope exit edge, in the scope's reverse registration
    /// order, so they interleave with the scope's drops exactly as the emitter
    /// runs them.
    pub(super) fn check_defer(&mut self, block: &'a Block) {
        let saved_block = self.builder.current();
        let scope = self.current_scope();
        let defer_block = self.new_block();
        let registration = self.register_cleanup();

        let saved_state = self.state.clone();
        let saved_scopes = self.scopes.len();
        let saved_defers = self.defer_entries.len();
        let saved_report = self.report_diagnostics;
        let saved_defer_body = self.defer_body;
        self.report_diagnostics = false;
        // Materialization stays on: an owner declared in the body lands in the
        // block's own scope, whose cleanup the deferred copy runs once per
        // execution, so the body's owned temporaries release like any other
        // statement's.
        self.defer_body = true;
        self.switch_to(defer_block);
        self.check_block(block);
        // The body's blocks occupy the contiguous arena range from the defer
        // block to `region_end`, so the range is recorded for the emitter's
        // bounded copy.
        let region_end = self.builder.function().blocks.len();
        self.report_diagnostics = saved_report;
        self.defer_body = saved_defer_body;
        self.state = saved_state;
        // The deferred block's own locals are kept: the IR lowered here refers
        // to them, so they must stay in the function's local list for the
        // emitter to declare them. Their cleanup is the block's own.
        self.scopes.truncate(saved_scopes);
        self.defer_entries.truncate(saved_defers);
        self.switch_to(saved_block);

        // The registration marker is emitted once the body's range is known; a
        // `defer` runs from its scope's cleanup, not from this position, so the
        // marker's place among the block's statements carries no runtime
        // meaning.
        self.emit(Statement::Defer {
            block: defer_block,
            scope,
            order: registration,
            end: region_end,
        });

        self.defer_entries.push(DeferEntry {
            depth: self.scopes.len(),
            names: self.scopes.last().map(|scope| scope.names.clone()).unwrap_or_default(),
            block,
            registration,
        });
    }

    /// Checks a `break`, recording the edge and running the scopes it leaves.
    pub(super) fn check_break(&mut self, _span: Span) {
        let Some(frame) = self.exits.last() else {
            return;
        };
        let break_block = frame.break_block;
        let floor = frame.scope_floor;
        // The cleanup the break runs is part of the edge state, so it runs
        // before the edge is recorded; otherwise a loan a defer creates would
        // be missing from the state that joins after the loop.
        self.emit_exit_cleanup(floor);
        // The edge also carries the statement temporaries still pending: it
        // leaves the statements that own them, so they die here on this path.
        self.emit_pending_release_copies();
        let state = self.edge_state(floor);
        if let Some(frame) = self.exits.last_mut() {
            frame.record_break(state);
        }
        self.terminate(Terminator::Goto(break_block));
    }

    /// Checks a `continue`, recording the edge and running the scopes it
    /// leaves on the way back to the loop head.
    pub(super) fn check_continue(&mut self, _span: Span) {
        let found = self
            .exits
            .iter()
            .rev()
            .find_map(|frame| frame.continue_block.map(|block| (block, frame.continue_floor)));
        let Some((continue_block, floor)) = found else {
            return;
        };
        self.emit_exit_cleanup(floor);
        // The continue edge leaves the statements that own the pending
        // temporaries, so their releases run here; the loop head re-assigns
        // its own temporary on the next iteration.
        self.emit_pending_release_copies();
        // The cleanup the continue runs belongs to its edge, and the edge
        // returns to the loop head, so its state is recorded against the head's
        // block for the loop fixpoint to join into the entry.
        let state = self.edge_state(floor);
        self.record_continue(continue_block, state);
        self.terminate(Terminator::Goto(continue_block));
    }

    /// Emits the cleanup of the scopes deeper than `floor`, innermost first.
    ///
    /// A `ScopeExit` marker precedes each scope's cleanup, so the emitter
    /// routes the edge through that scope even when it owns only a `defer`, and
    /// then the scope's drops and defers run in reverse registration order.
    fn emit_exit_cleanup(&mut self, floor: usize) {
        let depth = self.scopes.len();
        for index in (floor..depth).rev() {
            let scope_id = self.scopes[index].id;
            self.emit(Statement::ScopeExit { scope: scope_id });
            self.run_scope_cleanup(index);
        }
    }

    /// Judges the moves a returned value owes.
    ///
    /// An owned value leaves its source through the return, and a lend
    /// parameter stored or returned through the value records the per-instance
    /// duty — or reports `E10034` at a concrete owning type. Shared by `return`
    /// statements and expression-bodied lambdas, whose value is the lifted
    /// function's result; the caller evaluates the value first and lowers it
    /// after, so the markers and duties are in place before the lowering runs.
    pub(super) fn judge_return_moves(&mut self, value: &'a Expr, span: Span) {
        let returns = self.returns.clone();
        let maybe_owning = self.maybe_owns(&returns);
        if (!self.sema.table.duplicable(&returns) || maybe_owning) && !returns.is_unknown() {
            if let Some(target) = self.place_target(value) {
                if maybe_owning {
                    // The return destination is the maybe-owning type: an
                    // owning instance moves the arm and judges a lend source,
                    // while a view instance copies it.
                    self.mark_return_moved_if_owning_into(target, span, &returns);
                } else {
                    self.move_target(target, span);
                }
            } else {
                let sources = if maybe_owning {
                    let mut sources = self.maybe_owning_move_sources(value);
                    if sources.is_empty() {
                        sources = self.maybe_owning_projection_move_sources(value);
                    }
                    sources
                } else {
                    let mut sources = self.conditional_move_sources(value);
                    if sources.is_empty() {
                        sources = self.conditional_projection_move_sources(value);
                    }
                    sources
                };
                if sources.is_empty() {
                    if !maybe_owning
                        && (self.is_ownerless_element_move(value)
                            || self.conditional_ownerless_element_move(value))
                    {
                        // The return type owns the value it receives, and
                        // an element of a call result has no owner that
                        // outlives the statement.
                        self.report_element_move_limit(span);
                    }
                } else {
                    // A conditional return moves whichever owned arm the
                    // condition selects, so either arm may be gone; a
                    // maybe-owning return records the duty instead.
                    for source in sources {
                        if maybe_owning {
                            self.mark_return_moved_if_owning_into(source, span, &returns);
                        } else {
                            self.move_target(source, span);
                        }
                    }
                }
                // A concrete owning return can still select a type-parameter
                // arm (or a member of one); the instance audit judges that arm
                // exactly as the concrete twin's lend move.
                if !maybe_owning {
                    for source in self.type_param_conditional_sources(value) {
                        self.mark_moved_if_owning(source, span);
                    }
                    // A projection over a conditional of type-parameter
                    // places names each inner lend arm, whether the
                    // projection is bare (`(c ? a : b).field`) or sits under
                    // an outer conditional.
                    for source in self.maybe_owning_projection_move_sources(value) {
                        self.mark_moved_if_owning(source, span);
                    }
                } else {
                    // A maybe-owning destination also judges a concrete lend
                    // arm: an owning instance moves it and reports the lend,
                    // while a view instance copies it. The arm is absent from
                    // the maybe-owning source list because its own type owns.
                    let mut concrete = self.conditional_move_sources(value);
                    concrete.extend(self.conditional_projection_move_sources(value));
                    for source in concrete {
                        self.mark_return_moved_if_owning_into(source, span, &returns);
                    }
                }
            }
        }
    }

    /// True when a value names a borrow element of an inline iterable.
    ///
    /// The loop binds such an element through a compiler address temporary:
    /// the iterable expression owns no place, so the element's storage lives
    /// only for the loop step. Returning the element is therefore a statement
    /// temporary escape, not a view of a named local.
    fn inline_alias_element(&self, value: &Expr) -> bool {
        let Some(PlaceTarget::Local(id, projections)) = self.place_target(value) else {
            return false;
        };
        if !projections.is_empty() {
            return false;
        }
        let binding = &self.bindings[id];
        binding.kind == BindingKind::Local
            && binding.mode == Mode::Borrow
            && binding.alias_root.is_none()
            && matches!(binding.base, Some(ir::PlaceBase::DerefTemp { .. }))
    }

    /// Records the parameter and member path of every direct returned view.
    ///
    /// The per-instance candidate duty needs the paths to prove that a return
    /// reads static storage even when the borrowed type is an owning aggregate
    /// (`return h.tag`). The walk mirrors the provenance walk: a conditional
    /// contributes both arms, an array literal every element and its fill, and
    /// a plain place contributes its parameter root and projections.
    fn record_return_view_paths(&mut self, value: &Expr) {
        match &value.kind {
            ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.record_return_view_paths(then_value);
                self.record_return_view_paths(else_value);
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.record_return_view_paths(element);
                }
                if let Some(fill) = fill {
                    self.record_return_view_paths(fill);
                }
            }
            ExprKind::Unsafe(inner) => self.record_return_view_paths(inner),
            ExprKind::RawCast { value, .. } | ExprKind::Cast { value, .. } => {
                self.record_return_view_paths(value);
            }
            _ => {
                let Some(PlaceTarget::Local(id, projections)) = self.place_target(value) else {
                    return;
                };
                if self.bindings[id].kind != BindingKind::Param {
                    return;
                }
                let path: Vec<crate::types::PlacePathStep> = projections
                    .iter()
                    .map(|projection| match projection {
                        ir::Projection::Field(field) => {
                            crate::types::PlacePathStep::Field(field.clone())
                        }
                        ir::Projection::Element(_) | ir::Projection::ElementTemp(_) => {
                            crate::types::PlacePathStep::Element
                        }
                    })
                    .collect();
                self.view_return_paths
                    .push((self.bindings[id].name.clone(), path));
            }
        }
    }

    /// Records one parameter a returned view derives from.
    ///
    /// A deferred view-return candidate duty needs the single returned
    /// parameter; different parameters in one return make the derivation
    /// mixed, which the duty reports as no valid single candidate.
    fn record_view_return_source(&mut self, id: usize) {
        let source = self.bindings[id].name.clone();
        match &self.view_return_source {
            Some(existing) if existing != &source => self.view_return_source_mixed = true,
            Some(_) => {}
            None => self.view_return_source = Some(source),
        }
    }

    /// Checks a `return`.
    ///
    /// A non-duplicable return value is an ownership transfer, so it runs the
    /// move rules: returning a lend parameter is `E10034`, and returning a
    /// moved value is `E10020`. The evaluated value runs before the statement
    /// temporaries it read are released: the terminator carries a copy of the
    /// pending releases, while the pending list stays for the statement's
    /// other paths. The returned value is a full expression: unless it hands a
    /// lend to the caller, the generated owners it made join that copy, so they
    /// are released once the value is stored and before the cleanup ladder
    /// runs the function's `defer` blocks and locals.
    pub(super) fn check_return(&mut self, value: Option<&'a Expr>, span: Span) {
        let owner_floor = self.owner_floor();
        if let Some(value) = value {
            // A view-element array return binds its elements as views, so the
            // evaluation must not consume an owned element source: each
            // element is a read of the source the returned view names,
            // exactly as a view binding's initializer reads its sources.
            let view_elements = is_view_like(&self.returns)
                && matches!(&value.kind, ExprKind::ArrayLiteral { .. });
            if view_elements {
                self.view_array_literal_depth += 1;
            }
            // A returned struct literal hands its view fields to the caller:
            // the caller's parameter storage survives the return while this
            // frame's does not.
            let saved_literal_views = self.literal_views;
            if FunctionChecker::is_frame_literal(value) {
                self.literal_views = LiteralViews::Return;
            }
            self.eval(value);
            self.literal_views = saved_literal_views;
            self.mark_opaque_store_return(value);
            if view_elements {
                self.view_array_literal_depth -= 1;
            }
            let returns = self.returns.clone();
            self.check_value_into(value, &returns, span);
            self.judge_return_moves(value, span);
            let maybe_owning = self.maybe_owns(&returns);
            // The local-owner report is withheld when the lowered return
            // derives on another conditional arm from a compiler-generated
            // root or a statement temporary: the escape rule (`E10030`) is
            // the report that rejects the site, so emitting the local-owner
            // judgment too would double-report one site.
            let mut local_view_owner: Option<usize> = None;
            // A return type that still mentions a type parameter becomes a view
            // at its view instantiation. A value derived from a parameter can
            // be that view; the instance audit applies the one-candidate rule
            // and skips every non-view instance. A local-derived value keeps
            // the existing gate: a scalar local move is legal at an owning
            // instance, and only a concrete view return reports the frame
            // escape at the declaration.
            let provenance = self.view_provenance(value);
            let param_backed = match &provenance {
                Provenance::Param(_) => true,
                Provenance::Composite(atoms) => atoms
                    .iter()
                    .any(|atom| matches!(atom, Provenance::Param(_))),
                _ => false,
            };
            let view_return = is_view_like(&returns)
                || (super::lower::mentions_type_param(&returns)
                    && (is_view_like(&self.ty(value)) || param_backed));
            // A type-parameter return of a frame-local owner is a view at a
            // view instance; the concrete spelling reports E10035 there. A
            // local copy of a parameter aliases caller-backed storage, so the
            // identity take/view round trip stays accepted. A value with no
            // place and no parameter source is a fresh temporary, which owes
            // the one-candidate rule at a view instance.
            if !view_return && super::lower::mentions_type_param(&returns) {
                let local = match &provenance {
                    Provenance::Local(id) => Some(*id),
                    Provenance::Composite(atoms) => {
                        atoms.iter().find_map(|atom| match atom {
                            Provenance::Local(id) if !matches!(
                                self.bindings[*id].copy_source,
                                Some(Provenance::Param(_))
                            ) => Some(*id),
                            _ => None,
                        })
                    }
                    _ => None,
                };
                if let Some(id) = local {
                    let aliases_param = matches!(
                        self.bindings[id].copy_source,
                        Some(Provenance::Param(_))
                    );
                    if !aliases_param {
                        let named = self.reported_local_owner(value, id);
                        self.view_return_local_owner =
                            Some(self.bindings[named].name.clone());
                    }
                } else if !param_backed
                    && self.place_target(value).is_none()
                    && !is_view_like(&self.ty(value))
                {
                    self.view_return_fresh = true;
                }
            }
            // A borrow element of an inline iterable aliases the expression's
            // compiler temporary. Its address temp lives only for the loop
            // step, so returning the element hands the caller a view of that
            // statement temporary. A named or parameter container keeps its
            // own lifetime and is not this shape.
            let inline_alias = self.inline_alias_element(value);
            if view_return && inline_alias {
                self.suppress_elision = true;
            }
            if view_return && !inline_alias {
                self.record_return_view_paths(value);
                // The deferred candidate duty needs the parameter the returned
                // view derives from; every storage component that is a
                // parameter contributes, so a mixed return is marked mixed.
                for atom in Self::storage_atoms(&provenance) {
                    if let Provenance::Param(id) = atom {
                        self.record_view_return_source(id);
                    }
                }
                match provenance {
                    Provenance::Local(id) => {
                        self.suppress_elision = true;
                        local_view_owner = Some(id);
                    }
                    Provenance::Static => self.suppress_elision = true,
                    // A view return must derive from the single view-like
                    // lend candidate, not merely count one: a derivation
                    // through a different parameter leaves the mismatch for
                    // the declaration's elision postlude to report. A
                    // derivation the walk cannot attribute (an intrinsic
                    // accessor chain, for example) keeps the previous
                    // acceptance: the model sees no wrong source to name.
                    Provenance::Param(id) => {
                        if is_elided_view(&returns)
                            && self.elision_candidate.as_deref()
                                != Some(self.bindings[id].name.as_str())
                        {
                            self.return_derivation_mismatch = true;
                        }
                    }
                    // An array literal stores every element, so its composite
                    // keeps a local component beside the others. A returned
                    // array that stores a frame-backed view hands the caller
                    // storage that dies with this frame, so the site takes the
                    // local-owner judgment even when the whole value would fit
                    // every caller through its other components. The judgment
                    // is the site's one report, exactly as the single-view
                    // local spelling reports at its return.
                    Provenance::Composite(atoms) => {
                        if let Some(Provenance::Local(id)) = atoms
                            .iter()
                            .find(|atom| matches!(atom, Provenance::Local(_)))
                        {
                            self.suppress_elision = true;
                            local_view_owner = Some(*id);
                        }
                    }
                    _ => {}
                }
                // A container binding's element loans name the storage its
                // view positions read, exactly as a carrier's loans do. The
                // binding's recorded provenance describes the value that first
                // filled it, which a later element store does not update, so a
                // frame-dying element backing makes the return a local-view
                // escape even when the provenance names static storage. A
                // `static str` read from such a carrier is none of its views.
                if local_view_owner.is_none() && self.sema.table.can_hold_ending_view(&self.ty(value)) {
                    local_view_owner = self.view_frame_loan_owners(value).into_iter().next();
                }
            }
            // A return hands the value to the caller, and the value may carry
            // views through its view-like positions: each position's backing
            // adopts a scope owner that dies before the caller reads it, and
            // the escape rule below reports the loans.
            let lowered = self.lower_value(value);
            let lowered = self.bind_member_receiver(lowered);
            // An owning raw-deref return moves its pointee: the pointer is
            // pinned once, so the return read and the source emptying name
            // the same address. A type that only owns after substitution
            // takes the same route.
            let lowered = self.materialize_owning_deref(lowered);
            // A returned projection of a mixed conditional moves the selected
            // member out of each arm's root, so the returned value has exactly
            // one owner and the chosen arm's remaining fields release once.
            let lowered = if (!self.sema.table.duplicable(&returns) || maybe_owning)
                && !is_view(&returns)
                && !returns.is_unknown()
                && self.consume_needs_conditional_arms(&lowered)
            {
                self.consume_conditional_projection(lowered)
            } else {
                lowered
            };
            // A conditional of projections binds each fresh arm's root before
            // the return, so the root releases only its un-moved fields while
            // the chosen member transfers to the return slot. A duplicable
            // returned member takes the same binding: the member copies to the
            // caller and the root releases its remaining fields.
            let lowered = if !is_view(&returns)
                && !returns.is_unknown()
                && !returns.is_fixed_array()
                && matches!(lowered.kind, ValueKind::Conditional { .. })
                && self.conditional_projection_root_owns_residual(&lowered)
                && ((!self.sema.table.duplicable(&returns) || maybe_owning)
                    || self.conditional_needs_arm_fill(&lowered))
            {
                self.hoist_ownerless_conditional_arms(lowered)
            } else {
                lowered
            };
            // A view read of a projection over a mixed conditional owns each
            // ownerless arm's root in the return's scope, so the escape rule
            // sees the fresh arm's release before the caller reads the view.
            // A view-returning call reborrows its single source argument, so
            // that source is bound exactly as a direct derivation would be.
            let lowered = if is_view_like(&returns) {
                let lowered = self.bind_view_projection_root(lowered);
                self.bind_view_call_argument(lowered)
            } else {
                lowered
            };
            // A consumed projection of a fresh call result is bound and
            // re-rooted, so the return emission empties the selected field and
            // the temporary releases only the remaining fields. A whole call
            // result keeps its own destination handling.
            let lowered = if (!self.sema.table.duplicable(&returns) || maybe_owning)
                && !is_view(&returns)
                && matches!(
                    lowered.kind,
                    ValueKind::Member { .. } | ValueKind::Index { .. }
                )
                && !self.projects_from_place(&lowered)
            {
                self.bind_ownerless_projection_root(lowered)
            } else {
                lowered
            };
            // A moved-out return reads its run-time index once: the source move
            // empties a slot the returned copy also read, so both must use the
            // same index temporary. The base is filled first because it runs
            // before the index.
            let lowered = if (!self.sema.table.duplicable(&returns) || maybe_owning)
                && !is_view(&returns)
                && matches!(
                    lowered.kind,
                    ValueKind::Member { .. } | ValueKind::Index { .. }
                )
            {
                let lowered = self.settle_projection_base(lowered);
                self.materialize_index_chain(lowered)
            } else {
                lowered
            };
            // A fixed-array return copies its source by address, and C cannot
            // name the address of a member of a call result: an ownerless
            // projection root binds to a local first. An owning root is bound
            // above; this branch covers a root that owns nothing to release,
            // and a chain that already roots in storage keeps its spelling. A
            // chain that roots at a conditional binds per arm instead: the
            // conditional itself has no lvalue. A bare conditional whose arm
            // projects through a nested conditional distributes the same way.
            let lowered = if returns.is_fixed_array()
                && (matches!(
                    lowered.kind,
                    ValueKind::Member { .. } | ValueKind::Index { .. }
                ) || self.arms_project_through_conditional(&lowered))
                && (!self.projects_from_place(&lowered) || self.roots_in_conditional(&lowered))
            {
                self.bind_fixed_array_root(lowered)
            } else {
                lowered
            };
            // A view return reads its owners' storage directly; an aggregate
            // return reads it through its view-like positions. Either way the
            // loans are created at the return, the releases follow, and the use
            // is recorded last, so the liveness rule reports the escape
            // (`E10030`) once per adopted backing. A plain local-derived view
            // keeps the local-owner judgment instead: only a mixed conditional
            // leaves its fresh arm unreportable by that judgment.
            let local_only =
                (local_view_owner.is_some() || inline_alias) && !self.view_is_mixed(value);
            let temp_loans: Vec<LoanId> = if local_only {
                Vec::new()
            } else {
                let mut owners = self.returned_view_owners(&lowered, &returns);
                // An alias return lowers through a compiler temporary that
                // names the container element, so the lowered chain roots at no
                // binding. The source expression still names the alias, whose
                // loans resolve through the container; consult it for a
                // carrier return exactly as a view return does.
                if !is_view_like(&returns) && self.may_carry_view(&returns) && self.sema.table.can_hold_ending_view(&returns) {
                    owners.extend(
                        self.view_frame_loan_owners(value)
                            .into_iter()
                            .map(LoanOwner::Binding),
                    );
                    // A carrier-returning call hands back a view of every
                    // source argument it may read; when one of those sources is
                    // this frame's storage, the return escapes even though no
                    // binding has recorded a loan for the call's result yet. A
                    // returned `take` parameter is the value itself, so moving
                    // it out transfers its storage too; only a source behind it
                    // can dangle.
                    if let Some(Some(owner)) = self.frame_owned_view_owner(value) {
                        if !self.is_returned_take_parameter(value, owner) {
                            owners.insert(LoanOwner::Binding(owner));
                        }
                    }
                }
                owners
                    .into_iter()
                    .filter_map(|owner| self.record_view_loan(owner, LoanKind::Shared, span))
                    .collect()
            };
            // The local-owner judgment reports only when the lowered return
            // derives from no compiler-generated root and no statement
            // temporary; otherwise the loans above reject the site with the
            // escape rule, so this report is withheld to keep one error per
            // site.
            if let Some(id) = local_view_owner {
                if temp_loans.is_empty() {
                    let named = self.reported_local_owner(value, id);
                    let name = self.bindings[named].name.clone();
                    self.error(
                        "E10035",
                        format!("cannot return a view of local '{name}'"),
                        "return an owned value or a view of a parameter",
                        span,
                    );
                }
            }
            if inline_alias && view_return {
                self.error(
                    "E10030",
                    "borrow of a statement temporary does not live long enough",
                    "finish the use before the owner's scope ends",
                    span,
                );
            }
            let lowered = self.settle_return_view(lowered);
            let lowered = self.materialize_return_effect(lowered, &returns);
            let carries = self.return_carries_view(value);
            self.settle_full_expression(owner_floor, carries);
            self.emit_return_cleanup();
            let releases = self.pending_release_copies();
            self.record_release_events(&releases);
            for loan in temp_loans {
                self.record_event(LoanEventKind::Used { loan }, span);
            }
            self.terminate(Terminator::Return {
                value: Some(lowered),
                releases: Self::ir_releases(&releases),
            });
        } else {
            self.settle_full_expression(owner_floor, false);
            self.emit_return_cleanup();
            let releases = self.pending_release_copies();
            self.record_release_events(&releases);
            self.terminate(Terminator::Return {
                value: None,
                releases: Self::ir_releases(&releases),
            });
        }
    }

    /// Copies the opaque-store duties of a carrier binding onto its new owner.
    ///
    /// A whole-binding copy moves the carrier's view positions into the new
    /// binding, so a later return or read of the copy judges the same stored
    /// views. The source's own later uses stay with the source duty; the copy
    /// keeps the backing watches and drops the source-move fields.
    pub(super) fn transfer_opaque_store_duties(
        &mut self,
        target: usize,
        roots: &BTreeSet<usize>,
        value: &Expr,
        target_path: &[ir::Projection],
        span: Span,
    ) {
        if self.opaque_store_requirements.is_empty()
            || (roots.is_empty()
                && !matches!(
                    value.kind,
                    ExprKind::StructLiteral { .. } | ExprKind::ArrayLiteral { .. }
                ))
        {
            return;
        }
        let target_ty = self.bindings[target].ty.clone();
        let view_alias = is_view_like(&target_ty);
        if !(view_alias
            || target_ty.is_unknown()
            || crate::types::contains_param(&target_ty)
            || matches!(target_ty.kind, TyKind::Struct(..) | TyKind::Array { .. }))
        {
            return;
        }
        let target_root = self.bindings[target].ir_name.clone();
        let embed = matches!(
            value.kind,
            ExprKind::StructLiteral { .. } | ExprKind::ArrayLiteral { .. }
        );
        let mut positions = Vec::new();
        self.expr_view_positions(value, &mut Vec::new(), &mut positions);
        let mut copied = Vec::new();
        for (root, position) in positions {
            let root = self.bindings[root].ir_name.clone();
            for duty in &self.opaque_store_requirements {
                if duty.function != self.decl.name
                    || duty.root != root
                    || duty.root == target_root
                    || duty.superseded
                {
                    continue;
                }
                let mut path = target_path.to_vec();
                if view_alias {
                    if !super::expr::projection_paths_overlap(&position, &duty.path) {
                        continue;
                    }
                } else if embed {
                    path.extend_from_slice(&position);
                    path.extend_from_slice(&duty.path);
                } else {
                    if !super::expr::projection_path_covers(&position, &duty.path) {
                        continue;
                    }
                    path.extend_from_slice(&duty.path[position.len()..]);
                }
                let mut copy = duty.clone();
                copy.root = target_root.clone();
                copy.ty = self.bindings[target].ty.clone();
                copy.path = path;
                copy.return_span = None;
                copy.later_uses.clear();
                copy.source_ir = None;
                copy.source_name = None;
                copy.source_path.clear();
                copy.source_param = false;
                copy.source_arms.clear();
                copy.superseded = false;
                if view_alias {
                    copy.value = target_ty.clone();
                    copy.store_span = span;
                }
                copied.push(copy);
            }
        }
        self.opaque_store_requirements.extend(copied);
    }

    /// Marks every opaque-member store into the returned root as escaping.
    ///
    /// The store's destination kind is not known at the declaration, so the
    /// escape judgment waits for the instance. The return supplies the site
    /// the concrete twin reports at: the caller receives the carrier and any
    /// frame-backed view its opaque members hold dies with this frame.
    fn mark_opaque_store_return(&mut self, value: &Expr) {
        if self.opaque_store_requirements.is_empty() {
            return;
        }
        // A scalar return that merely reads the carrier does not hand its
        // stored views to the caller.
        if !(self.may_carry_view(&self.returns)
            || crate::types::contains_param(&self.returns)
            || self.returns.is_unknown())
        {
            return;
        }
        let value = super::expr::structural_wrapper_inner(value);
        let mut roots = BTreeSet::new();
        self.expr_view_roots(value, &mut roots);
        let returned_path = match self.place_target(value) {
            Some(PlaceTarget::Local(id, projections)) => {
                Some((self.alias_resolved_root(id), projections))
            }
            _ => None,
        };
        let root_names: BTreeSet<String> = roots
            .iter()
            .map(|id| self.bindings[*id].ir_name.clone())
            .collect();
        for duty in &mut self.opaque_store_requirements {
            if duty.function != self.decl.name || !root_names.contains(&duty.root) {
                continue;
            }
            // A sibling field returned from the same root does not hand out
            // the stored view. A whole return or a path that contains the
            // stored position does.
            if let Some((id, path)) = &returned_path {
                if self.bindings[*id].ir_name != duty.root
                    || !super::expr::projection_paths_overlap(path, &duty.path)
                {
                    continue;
                }
            }
            if duty.return_span.is_none() {
                duty.return_span = Some(value.span);
            }
        }
    }

    /// True when a returned value is a `take` parameter being moved out.
    ///
    /// Returning the parameter itself — or a projection of it — hands the
    /// callee-owned storage back to the caller, so the parameter's own binding
    /// is not a frame-dying backing of the returned views. A view the callee
    /// stored into that parameter was already judged at its store, and a view
    /// inherited from the caller points at storage that outlives the return.
    fn is_returned_take_parameter(&self, value: &Expr, owner: usize) -> bool {
        let is_take_root = |expr: &Expr| {
            let Some(PlaceTarget::Local(id, _)) = self.place_target(expr) else {
                return false;
            };
            let id = self.alias_resolved_root(id);
            self.bindings[id].kind == BindingKind::Param
                && self.bindings[id].mode == Mode::Take
                && !self.bindings[id].capture_written
        };
        let take_root = |expr: &Expr| {
            let Some(PlaceTarget::Local(id, _)) = self.place_target(expr) else {
                return false;
            };
            let id = self.alias_resolved_root(id);
            id == owner && is_take_root(expr)
        };
        if take_root(value) {
            return true;
        }
        // An identity call forwards the take parameter and hands its storage
        // back. The exemption applies only when every source the call may read
        // is a take parameter of this function; a local source keeps the
        // escape report.
        if let ExprKind::Call { callee, args, .. } = &value.kind {
            let mut sources = self.call_carrier_sources(callee, args);
            if let Some(source) = self.call_view_source(callee, args) {
                sources.push(source);
            }
            if !sources.is_empty() {
                let all_take = sources.iter().all(|source| match source {
                    super::place::ViewCallSource::Expr(source) => is_take_root(source),
                    super::place::ViewCallSource::Receiver(provenance)
                    | super::place::ViewCallSource::Capture(provenance) => {
                        matches!(provenance, Provenance::Param(id) if {
                            self.bindings[*id].kind == BindingKind::Param
                                && self.bindings[*id].mode == Mode::Take
                        })
                    }
                });
                if all_take {
                    return true;
                }
            }
        }
        // A conditional selects one arm at run time; when every non-null arm
        // is a take parameter, moving the selected arm out transfers the
        // storage exactly as the direct return does. An arm that is a local
        // keeps the escape report.
        let ExprKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        else {
            return false;
        };
        let mut saw_take = false;
        for arm in [then_value.as_ref(), else_value.as_ref()] {
            if matches!(arm.kind, ExprKind::Null) {
                continue;
            }
            if !is_take_root(arm) {
                return false;
            }
            saw_take = true;
        }
        saw_take
    }
}

/// The source span of a statement, used for the IR's `#line` facts.
fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::Let(decl) => decl.span,
        Stmt::Const(decl) => decl.span,
        Stmt::Expr(expr) => expr.span,
        Stmt::If(decl) => decl.span,
        Stmt::While(decl) => decl.span,
        Stmt::DoWhile(decl) => decl.span,
        Stmt::ForC(decl) => decl.span,
        Stmt::ForIn(decl) => decl.span,
        Stmt::Return { span, .. } => *span,
        Stmt::Break(span) => *span,
        Stmt::Continue(span) => *span,
        Stmt::Switch(decl) => decl.span,
        Stmt::Defer(block) | Stmt::Unsafe(block) | Stmt::Block(block) => block.span,
    }
}
