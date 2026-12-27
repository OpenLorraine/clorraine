//! Lambda lowering, lifting and capture binding for function and initializer bodies.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Lowers a lambda expression to its lifted function and closure value.
    ///
    /// The body becomes a file-scope `static` C function. A capture-less lambda
    /// is a plain function pointer, so its value is the lifted function's name.
    /// A capturing lambda is a two-word value whose environment holds one
    /// expression per capture; the value's captures are read or addressed in
    /// the enclosing frame at the point the lambda is written.
    pub(super) fn lower_lambda(
        &mut self,
        expr: &Expr,
        ty: &Ty,
        params: &'a [LambdaParam],
        body: &'a LambdaBody,
    ) -> Value {
        // A capturing lambda's site comes from the semantic layer, which also
        // recorded its capture list. A capture-less lambda has no site there,
        // so it takes the next free lifted id; the enclosing stage reserves ids
        // above every recorded capturing site.
        let (site, capturing) = match &ty.kind {
            TyKind::Closure(closure) => (closure.id, true),
            _ => {
                let site = *self.next_lifted;
                *self.next_lifted += 1;
                (site, false)
            }
        };
        // The lambda's own signature fixes the lifted function. A capturing
        // closure carries it on its type; a capture-less one is a `func`.
        let (param_tys, ret) = match &ty.kind {
            TyKind::Closure(closure) => (closure.params.clone(), (*closure.returns).clone()),
            TyKind::Func(signature) => (
                signature.params.iter().map(|param| param.ty.clone()).collect(),
                (*signature.returns).clone(),
            ),
            _ => (Vec::new(), Ty::void()),
        };
        self.lift_lambda(site, expr.span, params, &param_tys, ret.clone(), body);

        let captures = if capturing {
            self.lower_captures(site, expr.span)
        } else {
            Vec::new()
        };
        Value::new(
            ty.clone(),
            ValueKind::Call {
                callee: format!("$cl_closure__{site}"),
                type_args: Vec::new(),
                args: captures,
                receiver: None,
            },
        )
    }

    /// Lifts every capture-less lambda a module initializer spells.
    ///
    /// A module initializer has no enclosing body, so a lambda used there has
    /// no lift; this walk gives each one a site from the same counter the body
    /// path uses and lowers it through [`Self::lift_lambda`]. The emitter
    /// resolves the initializer's callable through the returned node-address
    /// map. A capture entry can only name a local (none exist in an
    /// initializer) or a module-level name (already `E10406`), so only
    /// capture-less lambdas reach the lift.
    pub(in crate::own) fn lift_initializer_lambdas(
        &mut self,
        values: &'a [&'a Expr],
    ) -> (Vec<(usize, usize)>, Vec<ir::Function>) {
        let mut sites = Vec::new();
        for value in values {
            self.collect_initializer_lambdas(value, &mut sites);
        }
        (sites, std::mem::take(&mut self.lifted))
    }

    /// Records and lifts the lambda literals one initializer expression spells.
    ///
    /// A lambda body is not walked: the lift lowers it with the same body
    /// machinery, so its own lambdas lift in place.
    pub(super) fn collect_initializer_lambdas(&mut self, expr: &'a Expr, sites: &mut Vec<(usize, usize)>) {
        if let ExprKind::Lambda { params, body, .. } = &expr.kind {
            let ty = self.ty(expr);
            if let TyKind::Func(signature) = &ty.kind {
                let site = *self.next_lifted;
                *self.next_lifted += 1;
                let param_tys: Vec<Ty> = signature
                    .params
                    .iter()
                    .map(|param| param.ty.clone())
                    .collect();
                let ret = (*signature.returns).clone();
                sites.push((expr as *const Expr as usize, site));
                self.lift_lambda(site, expr.span, params, &param_tys, ret, body);
            }
            return;
        }
        match &expr.kind {
            ExprKind::Call { callee, args, .. } => {
                self.collect_initializer_lambdas(callee, sites);
                for arg in args {
                    self.collect_initializer_lambdas(&arg.value, sites);
                }
            }
            ExprKind::Index { base, index } => {
                self.collect_initializer_lambdas(base, sites);
                self.collect_initializer_lambdas(index, sites);
            }
            ExprKind::Member { base, .. } => self.collect_initializer_lambdas(base, sites),
            ExprKind::Unary { operand, .. } => self.collect_initializer_lambdas(operand, sites),
            ExprKind::Binary { left, right, .. } => {
                self.collect_initializer_lambdas(left, sites);
                self.collect_initializer_lambdas(right, sites);
            }
            ExprKind::Assign { target, value, .. } => {
                self.collect_initializer_lambdas(target, sites);
                self.collect_initializer_lambdas(value, sites);
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.collect_initializer_lambdas(condition, sites);
                self.collect_initializer_lambdas(then_value, sites);
                self.collect_initializer_lambdas(else_value, sites);
            }
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                self.collect_initializer_lambdas(value, sites)
            }
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.collect_initializer_lambdas(&field.value, sites);
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.collect_initializer_lambdas(element, sites);
                }
                if let Some(fill) = fill {
                    self.collect_initializer_lambdas(fill, sites);
                }
            }
            ExprKind::Unsafe(inner) => self.collect_initializer_lambdas(inner, sites),
            ExprKind::IntrinsicCall { args, .. } => {
                for arg in args {
                    if let crate::ast::IntrinsicArg::Expr(inner) = arg {
                        self.collect_initializer_lambdas(inner, sites);
                    }
                }
            }
            ExprKind::Template(pieces) => {
                for piece in pieces {
                    if let crate::ast::TemplatePiece::Placeholder(inner) = piece {
                        self.collect_initializer_lambdas(inner, sites);
                    }
                }
            }
            _ => {}
        }
    }

    /// Reads every local a lambda captures by `borrow`, so a moved or unset
    /// one is an error as at any other use.
    pub(in crate::own) fn read_borrow_captures(&mut self, ty: &Ty, span: Span) {
        let TyKind::Closure(closure) = &ty.kind else {
            return;
        };
        let captures = self.sema.closures.get(&closure.id).map(|site| site.captures.clone()).unwrap_or_default();
        for capture in captures.iter().filter(|capture| !matches!(capture.mode, CaptureMode::Copy)) {
            if let Some(id) = self.lookup(&capture.name) {
                self.read_place(id, &[], span);
            }
        }
    }

    /// Lowers one capture expression per recorded capture, in field order.
    ///
    /// A `Copy` capture reads the enclosing binding's value, so the environment
    /// holds its own copy. A borrow capture takes the enclosing place's address,
    /// so the lifted function reads or writes the original owner; a
    /// non-duplicable capture is therefore never moved.
    pub(super) fn lower_captures(&mut self, site: usize, span: Span) -> Vec<Value> {
        let Some(closure) = self.sema.closures.get(&site) else {
            return Vec::new();
        };
        let infos = closure.captures.clone();
        let mut captures = Vec::new();
        for info in &infos {
            let Some(id) = self.lookup(&info.name) else {
                continue;
            };
            let place = self.binding_place(id);
            match info.mode {
                CaptureMode::Copy => {
                    self.read_place(id, &[], span);
                    captures.push(Value::place(place));
                }
                CaptureMode::ReadOnlyBorrow | CaptureMode::WriteBorrow => {
                    self.bindings[id].used = true;
                    for loan in self.binding_loans(id) {
                        self.record_event(LoanEventKind::Used { loan }, span);
                    }
                    captures.push(Value::new(
                        Ty::raw(info.ty.clone()),
                        ValueKind::Unary {
                            op: UnaryOp::AddressOf,
                            operand: Box::new(Value::place(place)),
                        },
                    ));
                }
            }
        }
        captures
    }

    /// Builds the lifted IR function for one lambda body and records it.
    ///
    /// The checker state is saved, replaced with a fresh function context, and
    /// restored afterward, so the enclosing body's graph, scopes, and binding
    /// table are untouched. Each captured name is bound to a place rooted at a
    /// new [`ir::PlaceBase::EnvField`], so reads and writes render through the
    /// environment and a `[borrow]` capture reaches the enclosing frame.
    pub(super) fn lift_lambda(
        &mut self,
        site: usize,
        span: Span,
        params: &'a [LambdaParam],
        param_tys: &[Ty],
        ret: Ty,
        body: &'a LambdaBody,
    ) {
        let lambda_params: Vec<ir::Param> = params
            .iter()
            .zip(param_tys)
            .map(|(param, ty)| ir::Param {
                name: param.name.clone(),
                ty: ty.clone(),
                mode: Mode::None,
            })
            .collect();
        // A capture aliases the enclosing binding it names, so the views it
        // carries point at that binding's backing, not at the capture's own
        // storage. Record the backing's lifespan before the enclosing bindings
        // are saved: a view stored through a captured out-slot escapes the
        // enclosing frame exactly when the captured source dies with that
        // frame.
        let capture_dies: BTreeMap<String, bool> = self
            .sema
            .closures
            .get(&site)
            .map(|closure| {
                closure
                    .captures
                    .iter()
                    .filter_map(|info| {
                        self.lookup(&info.name)
                            .map(|id| (info.name.clone(), self.capture_source_dies_with_frame(id)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        // A captured local is a same-frame destination; a captured out-slot or
        // writable parameter is the caller's. The lifted body judges an
        // out-slot store against that destination frame.
        let capture_slots: BTreeMap<String, bool> = self
            .sema
            .closures
            .get(&site)
            .map(|closure| {
                closure
                    .captures
                    .iter()
                    .filter_map(|info| {
                        self.lookup(&info.name).map(|id| {
                            let binding = &self.bindings[id];
                            (
                                info.name.clone(),
                                binding.kind == BindingKind::OutSlot
                                    || (binding.kind == BindingKind::Param
                                        && binding.mode == Mode::Borrow),
                            )
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let capture_out_slots: BTreeMap<String, bool> = self
            .sema
            .closures
            .get(&site)
            .map(|closure| {
                closure
                    .captures
                    .iter()
                    .filter_map(|info| {
                        self.lookup(&info.name).map(|id| {
                            (
                                info.name.clone(),
                                self.bindings[id].kind == BindingKind::OutSlot
                                    || self.bindings[id].capture_whole_out_slot,
                            )
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let saved_builder = std::mem::replace(
            &mut self.builder,
            Builder::new(format!("cl_lambda_{site}"), lambda_params, ret.clone()),
        );
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_bindings = std::mem::take(&mut self.bindings);
        let saved_state = std::mem::replace(&mut self.state, FlowState::default());
        let saved_temps = std::mem::take(&mut self.temps);
        let saved_destinations = std::mem::take(&mut self.destination_temps);
        let saved_snapshots = std::mem::take(&mut self.lent_snapshot_temps);
        let saved_temp_loan_owners = std::mem::take(&mut self.temp_loan_owners);
        let saved_temp_carried_owners = std::mem::take(&mut self.temp_carried_owners);
        let saved_releases = std::mem::take(&mut self.pending_releases);
        let saved_created_owners = std::mem::take(&mut self.created_owners);
        let saved_exits = std::mem::take(&mut self.exits);
        let saved_defers = std::mem::take(&mut self.defer_entries);
        let saved_events = std::mem::take(&mut self.events);
        let saved_ordinals = std::mem::take(&mut self.next_ordinal);
        let saved_loans = std::mem::take(&mut self.loan_ids);
        let saved_names = std::mem::take(&mut self.binding_names);
        let saved_state_reports = std::mem::take(&mut self.state_reports);
        let saved_continues = std::mem::take(&mut self.continue_states);
        let saved_defer = self.defer_anchor;
        let saved_move_outs = self.defer_move_outs;
        let saved_loop_condition = self.in_loop_condition;
        let saved_loop_condition_statements = self.loop_condition_statements;
        let saved_registration = self.next_registration;
        let saved_owned_temp = self.next_owned_temp;
        let saved_pending_fills = self.pending_fills.clone();
        let saved_next_pending_fill = self.next_pending_fill;
        let saved_parked = std::mem::take(&mut self.rolled_back_generated);
        let saved_escape_owners = std::mem::take(&mut self.reported_escape_owners);
        let saved_returns = self.returns.clone();
        let saved_current_span = self.current_span;
        let saved_elision_candidate = self.elision_candidate.clone();
        let saved_derivation_mismatch = self.return_derivation_mismatch;
        let saved_view_array_depth = self.view_array_literal_depth;
        let saved_view_destination = self.view_destination_adopts;
        let saved_discard_conditional = self.discard_conditional_depth;
        self.next_registration = 0;
        self.next_owned_temp = 0;
        self.defer_anchor = None;
        // A lifted lambda body is evaluated when the closure is called, not
        // where the closure literal is written, so the enclosing operand's
        // deferred move-out and loop-condition contexts do not apply inside
        // it.
        self.defer_move_outs = 0;
        self.in_loop_condition = false;
        self.loop_condition_statements = false;
        let saved_in_order = std::mem::replace(&mut self.loop_condition_in_order, false);
        self.eager_conditional_arm = false;
        self.returns = ret.clone();
        self.lambda_depth += 1;
        // The elision judgment belongs to the enclosing function, not to a
        // lifted lambda body; the body's own view returns must not decide it.
        self.return_derivation_mismatch = false;
        self.view_array_literal_depth = 0;
        // A lifted lambda body is a function of its own, so its local
        // destinations may adopt their view backings again.
        self.view_destination_adopts = true;
        self.discard_conditional_depth = 0;

        let body_span = match body {
            LambdaBody::Expr(value) => value.span,
            LambdaBody::Block(block) => block.span,
        };
        self.push_scope(body_span);
        for (param, ty) in params.iter().zip(param_tys) {
            self.declare_lambda_param(&param.name, ty.clone());
        }
        self.declare_captures(site, &capture_dies, &capture_slots, &capture_out_slots);
        match body {
            LambdaBody::Expr(value) if self.returns.is_void() => {
                // A void expression body is a statement: the expression
                // lowers for its effect exactly as the block-bodied spelling
                // lowers it — an `assert` traps on a false condition and a
                // `panic` aborts — and the body ends without a value return.
                // The body's scope runs its own cleanup, so an owned
                // temporary the statement produced is released before the
                // body returns, exactly as the block-bodied spelling
                // releases one.
                self.check_expr_statement(value);
                self.pop_scope();
                if !self.is_terminated() {
                    let releases = self.pending_release_copies();
                    self.record_release_events(&releases);
                    self.terminate(Terminator::Return {
                        value: None,
                        releases: Self::ir_releases(&releases),
                    });
                }
            }
            LambdaBody::Expr(value) => {
                // An expression body is the lifted function's return, so it
                // owes the same move and lend-storage judgement a `return`
                // statement runs before its lowering: without it an owned
                // value would escape without a source move, and a lend
                // parameter stored or returned through the body would slip
                // past the rule that rejects its block-bodied spelling. A
                // returned struct literal hands its view fields to the
                // caller, exactly as the block-bodied spelling does.
                let saved_literal_views = self.literal_views;
                if Self::is_frame_literal(value) {
                    self.literal_views = LiteralViews::Return;
                }
                self.eval(value);
                self.literal_views = saved_literal_views;
                self.judge_return_moves(value, value.span);
                let returned = self.lower_value(value);
                let returned = self.settle_return_view(returned);
                let returns = self.returns.clone();
                let returned = self.materialize_return_effect(returned, &returns);
                if !self.is_terminated() {
                    // Mirror `Stmt::Return`: the scope cleanup becomes a
                    // cleanup ladder the emitter runs after the returned value
                    // has been read. Running the cleanup before the terminator
                    // would release the temporary the returned expression still
                    // reads. The value's view-like positions may read storage
                    // this body releases, so their loans are created at the
                    // return and used after the cleanup: the liveness rule
                    // reports the escape.
                    let temp_loans: Vec<LoanId> = self
                        .returned_view_owners(&returned, &self.returns)
                        .into_iter()
                        .filter_map(|owner| {
                            self.record_view_loan(owner, LoanKind::Shared, value.span)
                        })
                        .collect();
                    self.emit_return_cleanup();
                    let releases = self.pending_release_copies();
                    self.record_release_events(&releases);
                    for loan in temp_loans {
                        self.record_event(LoanEventKind::Used { loan }, value.span);
                    }
                    self.terminate(Terminator::Return {
                        value: Some(returned),
                        releases: Self::ir_releases(&releases),
                    });
                }
                // The cleanup, when it ran, already emitted the scope's drops;
                // popping without the cleanup keeps them from being emitted
                // twice.
                self.scopes.pop();
            }
            LambdaBody::Block(block) => {
                self.check_block(block);
                self.pop_scope();
                if !self.is_terminated() {
                    let releases = self.pending_release_copies();
                    self.record_release_events(&releases);
                    self.terminate(Terminator::Return {
                        value: None,
                        releases: Self::ir_releases(&releases),
                    });
                }
            }
        }

        let lambda_builder = std::mem::replace(
            &mut self.builder,
            Builder::new("__cl_lifted_placeholder", Vec::new(), Ty::void()),
        );
        let mut function = lambda_builder.finish();
        Self::sync_param_names(&mut function, &self.bindings);
        function.locals = self
            .bindings
            .iter()
            // A base-overridden binding (a lambda capture or a borrow-element
            // alias) never declares a C local: its places root at the override.
            .filter(|binding| binding.kind == BindingKind::Local && binding.base.is_none())
            .map(|binding| ir::Local {
                name: binding.ir_name.clone(),
                ty: binding.ty.clone(),
                generated: binding.generated,
            })
            .collect();
        function.temps = self.temps.clone();
        function.module = self.module.name.clone();
        function.lambda_site = Some(site);
        function.lambda_span = Some(span);
        function.enclosing = Some(self.decl.name.clone());
        let generated = self.generated_owner_ids();
        liveness::check(
            &function,
            &self.events,
            &self.binding_names,
            &generated,
            &self.reported_escape_owners,
            self.diagnostics,
        );
        // Only a discarded speculative pass skips the record: its IR is
        // re-lowered by the real pass. A `defer` registration lowering also
        // reports no diagnostics but emits its own IR, so its record — the one
        // the emitted body's call sites reference — must be kept.
        if !self.speculative_lowering {
            self.lifted.push(function);
        }

        self.builder = saved_builder;
        self.scopes = saved_scopes;
        self.bindings = saved_bindings;
        self.state = saved_state;
        self.temps = saved_temps;
        self.destination_temps = saved_destinations;
        self.lent_snapshot_temps = saved_snapshots;
        self.temp_loan_owners = saved_temp_loan_owners;
        self.temp_carried_owners = saved_temp_carried_owners;
        self.pending_releases = saved_releases;
        self.created_owners = saved_created_owners;
        self.exits = saved_exits;
        self.defer_entries = saved_defers;
        self.events = saved_events;
        self.next_ordinal = saved_ordinals;
        self.loan_ids = saved_loans;
        self.binding_names = saved_names;
        self.state_reports = saved_state_reports;
        self.continue_states = saved_continues;
        self.defer_anchor = saved_defer;
        self.defer_move_outs = saved_move_outs;
        self.in_loop_condition = saved_loop_condition;
        self.loop_condition_statements = saved_loop_condition_statements;
        self.loop_condition_in_order = saved_in_order;
        self.next_registration = saved_registration;
        self.next_owned_temp = saved_owned_temp;
        self.pending_fills = saved_pending_fills;
        self.next_pending_fill = saved_next_pending_fill;
        self.rolled_back_generated = saved_parked;
        self.reported_escape_owners = saved_escape_owners;
        self.returns = saved_returns;
        self.lambda_depth -= 1;
        self.current_span = saved_current_span;
        self.elision_candidate = saved_elision_candidate;
        self.return_derivation_mismatch = saved_derivation_mismatch;
        self.view_array_literal_depth = saved_view_array_depth;
        self.view_destination_adopts = saved_view_destination;
        self.discard_conditional_depth = saved_discard_conditional;
    }

    /// Declares one lambda parameter in the lifted function.
    pub(super) fn declare_lambda_param(&mut self, name: &str, ty: Ty) {
        let id = self.declare(
            name,
            Span::default(),
            ty,
            BindingKind::Param,
            Mode::None,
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
    }

    /// Binds each recorded capture to its environment field.
    ///
    /// A `Copy` capture is a by-value field; a read-only or writable borrow is
    /// a pointer field, and a writable borrow is declared `borrow` so the body
    /// may assign through it.
    pub(super) fn declare_captures(
        &mut self,
        site: usize,
        capture_dies: &BTreeMap<String, bool>,
        capture_slots: &BTreeMap<String, bool>,
        capture_out_slots: &BTreeMap<String, bool>,
    ) {
        let infos: Vec<CaptureInfo> = self
            .sema
            .closures
            .get(&site)
            .map(|closure| closure.captures.clone())
            .unwrap_or_default();
        for info in infos {
            let by_pointer = !matches!(info.mode, CaptureMode::Copy);
            let mode = match info.mode {
                CaptureMode::WriteBorrow => Mode::Borrow,
                _ => Mode::None,
            };
            let base = ir::PlaceBase::EnvField {
                field: info.name.clone(),
                by_pointer,
                ty: info.ty.clone(),
            };
            let id = self.bindings.len();
            let scope = self.scopes.len();
            let registration = self.register_cleanup();
            self.bindings.push(Binding {
                name: info.name.clone(),
                // A capture's places root at its environment field, so its IR
                // spelling is never read; keep the source name for diagnostics.
                ir_name: info.name.clone(),
                ty: info.ty.clone(),
                span: Span::default(),
                used: true,
                scope,
                scope_end: self.scopes.last().map(|s| s.close_span).unwrap_or_default(),
                kind: BindingKind::Param,
                mode,
                is_const: false,
                needs_drop: false,
                registration,
                provenance: Provenance::None,
                copy_source: None,
                rebound: false,
                base: Some(base),
                alias_root: None,
                generated: false,
                kept_owner: false,
                capture_dies_with_frame: capture_dies
                    .get(&info.name)
                    .copied()
                    .unwrap_or(false),
                capture_caller_slot: capture_slots
                    .get(&info.name)
                    .copied()
                    .unwrap_or(false),
                capture_read_only: matches!(info.mode, CaptureMode::ReadOnlyBorrow),
                static_view_carrier: false,
                capture_whole_out_slot: capture_out_slots
                    .get(&info.name)
                    .copied()
                    .unwrap_or(false),
                capture_written: false,
            });
            if let Some(scope) = self.scopes.last_mut() {
                scope.names.insert(info.name.clone(), id);
                scope.order.push(id);
            }
            self.set_place(
                id,
                PlaceState {
                    initialized: true,
                    ..PlaceState::default()
                },
            );
        }
    }
}
