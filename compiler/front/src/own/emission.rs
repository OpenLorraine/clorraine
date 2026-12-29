//! IR emission, cleanup registration, loan and temporary bookkeeping.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    // -- IR emission ---------------------------------------------------------

    /// Emits a statement into the current block.
    ///
    /// The current span is attached so the emitter can place a `#line`
    /// directive before the statement.
    ///
    /// # Panics
    ///
    /// In a debug build, when an operand that may be skipped is being lowered:
    /// the current block runs on every path, so what such an operand needs is
    /// recorded as a deferred fill and written on the operand's own path.
    #[track_caller]
    pub(super) fn emit(&mut self, statement: Statement) {
        debug_assert!(
            self.defer_move_outs == 0,
            "a statement of an operand that may be skipped would run on every path"
        );
        let statement = self.settle_statement_materialize(statement);
        self.emit_raw(statement);
    }

    /// Emits one statement without settling deferred materializations.
    fn emit_raw(&mut self, statement: Statement) {
        self.builder.set_span(self.current_span);
        self.builder.emit(statement);
    }

    /// Settles every deferred materialization in a statement's values.
    fn settle_statement_materialize(&mut self, statement: Statement) -> Statement {
        match statement {
            Statement::Assign { target, value } => Statement::Assign {
                target,
                value: self.settle_materialize_value(value),
            },
            Statement::Adopt { target, value } => Statement::Adopt {
                target,
                value: self.settle_materialize_value(value),
            },
            Statement::StorePointer { pointer, value } => {
                let pointer = self.settle_materialize_value(pointer);
                let value = self.settle_materialize_value(value);
                Statement::StorePointer { pointer, value }
            }
            Statement::MoveOutValue { value } => Statement::MoveOutValue {
                value: self.settle_materialize_value(value),
            },
            Statement::Call {
                callee,
                type_args,
                args,
                receiver,
                result,
            } => {
                let receiver = receiver
                    .map(|receiver| Box::new(self.settle_materialize_value(*receiver)));
                let args = args
                    .into_iter()
                    .map(|arg| self.settle_materialize_value(arg))
                    .collect();
                Statement::Call {
                    callee,
                    type_args,
                    args,
                    receiver,
                    result,
                }
            }
            Statement::Discard { value } => Statement::Discard {
                value: self.settle_materialize_value(value),
            },
            Statement::Check { code, mut operands } => {
                for value in operands.values_mut() {
                    let settled = self.settle_materialize_value(value.clone());
                    *value = settled;
                }
                Statement::Check { code, operands }
            }
            other => other,
        }
    }

    /// Settles every deferred materialization in a terminator's values.
    fn settle_terminator_materialize(&mut self, terminator: Terminator) -> Terminator {
        match terminator {
            Terminator::Branch {
                condition,
                on_true,
                on_false,
                shape,
            } => {
                let condition = self.settle_materialize_value(condition);
                let condition = self.ensure_pure_operand(condition);
                Terminator::Branch {
                    condition,
                    on_true,
                    on_false,
                    shape,
                }
            }
            Terminator::Switch {
                value,
                arms,
                default,
                join,
            } => {
                let value = self.settle_materialize_value(value);
                let arms = arms
                    .into_iter()
                    .map(|(label, target)| (self.settle_materialize_value(label), target))
                    .collect();
                Terminator::Switch {
                    value,
                    arms,
                    default,
                    join,
                }
            }
            Terminator::Return { value, releases } => Terminator::Return {
                value: value.map(|value| self.settle_materialize_value(value)),
                releases,
            },
            other => other,
        }
    }

    /// Starts a fresh IR block.
    pub(super) fn new_block(&mut self) -> BlockId {
        self.builder.new_block()
    }

    /// Allocates the next cleanup registration number.
    ///
    /// Bindings and `defer` entries take one number in the order the walk
    /// reaches them, so the emitter can interleave a scope's drops and defers
    /// in a single reverse registration order.
    pub(super) fn register_cleanup(&mut self) -> u32 {
        let registration = self.next_registration;
        self.next_registration += 1;
        registration
    }

    /// Appends one loan event to the function's log.
    ///
    /// Nothing is recorded during a speculative pass, which computes flow
    /// state without reporting. An event takes the next ordinal in its block;
    /// an event recorded while a deferred block is checked is placed at that
    /// block's exit-edge anchor in recorded order, so the block's own accesses
    /// keep their order relative to each other and to the releases on the edge.
    pub(super) fn record_event(&mut self, kind: LoanEventKind, span: Span) {
        if !self.report_diagnostics {
            return;
        }
        let block = self.defer_anchor.unwrap_or_else(|| self.builder.current());
        let index = self.next_ordinal.entry(block).or_insert(0);
        let position = Position {
            block,
            index: *index,
        };
        *index += 1;
        self.events.push(LoanEvent {
            position,
            span,
            kind,
        });
    }

    /// The stable id of a loan created by a derivation with this origin.
    ///
    /// Interning makes the id independent of how many times a pass walks the
    /// derivation, so a speculative loop pass and the reporting pass agree, and
    /// a loan created in a loop body does not multiply once per iteration.
    pub(super) fn intern_loan(&mut self, origin: LoanOrigin) -> LoanId {
        let next = self.loan_ids.len();
        *self
            .loan_ids
            .entry(origin)
            .or_insert_with(|| LoanId(next))
    }

    /// Records a compiler-created temporary and returns its id.
    ///
    /// A temporary is declared with the locals and named `__cl_tmp<N>` by the
    /// emitter. It has no binding, so it takes no part in the ownership walk
    /// except through the release list below.
    pub(super) fn new_temp(&mut self, ty: Ty) -> ir::TempId {
        let id = self.temps.len() as ir::TempId;
        self.temps.push(ty);
        self.destination_temps.push(false);
        self.lent_snapshot_temps.push(false);
        id
    }

    /// Marks a temporary as a destination the statement end releases.
    pub(super) fn mark_destination_temp(&mut self, temp: ir::TempId) {
        if let Some(entry) = self.destination_temps.get_mut(temp as usize) {
            *entry = true;
        }
    }

    /// True when a temporary is a destination the statement end releases.
    pub(super) fn is_destination_temp(&self, temp: ir::TempId) -> bool {
        self.destination_temps
            .get(temp as usize)
            .copied()
            .unwrap_or(false)
    }

    /// Marks a temporary as an order-pin snapshot of a lent read.
    pub(super) fn mark_lent_snapshot_temp(&mut self, temp: ir::TempId) {
        if let Some(entry) = self.lent_snapshot_temps.get_mut(temp as usize) {
            *entry = true;
        }
        let snapshots = &mut self.builder.origins_mut().lent_snapshots;
        if !snapshots.contains(&temp) {
            snapshots.push(temp);
        }
    }

    /// Marks a temporary that holds the copy of an array argument in a call that
    /// runs on one path of an expression only.
    pub(super) fn mark_guarded_copy(&mut self, copy: &Value) {
        if let Some(temp) = self.pending_temp_target(copy) {
            self.builder.origins_mut().guarded_copies.push(temp);
        }
    }

    /// True when a temporary is an order-pin snapshot of a lent read, which
    /// owns nothing of its own.
    pub(super) fn is_lent_snapshot_temp(&self, temp: ir::TempId) -> bool {
        self.lent_snapshot_temps
            .get(temp as usize)
            .copied()
            .unwrap_or(false)
    }

    /// True when the temporary already carries a registered release.
    ///
    /// Such a temporary's storage is released by the statement cleanup or the
    /// enclosing construct, so a second owning binding for the same value would
    /// free it twice.
    pub(super) fn has_pending_release(&self, temp: ir::TempId, ty: &Ty) -> bool {
        self.pending_releases.iter().any(|pending| {
            pending.release.target == ir::ReleaseTarget::Temp(temp) && &pending.release.ty == ty
        })
    }

    /// Registers a destination temporary for release at the statement's end.
    ///
    /// Only a temporary whose type owns storage joins the pending list; a
    /// scalar or view temporary has no storage to free. The statement's end
    /// drains the list in reverse creation order through a dedicated inline
    /// release, so the storage dies with the statement that created it.
    pub(super) fn register_pending_release(&mut self, temp: ir::TempId, ty: &Ty) {
        if self.owns_drop(ty) || self.maybe_owns(ty) {
            let (scope, at) = (self.current_scope(), self.builder.point());
            self.builder.origins_mut().registrations.push(ir::origins::Registration {
                owner: ir::origins::Owner::Temp(temp),
                ty: ty.clone(),
                scope,
                order: 0,
                role: ir::origins::Role::StatementTemp,
                owns: true,
                at,
            });
            self.pending_releases.push(PendingRelease::temp(temp, ty.clone()));
        }
    }

    /// Records that an owner's release moved to a new lifetime.
    pub(super) fn record_lifetime(&mut self, owner: ir::origins::Owner, lifetime: ir::origins::Lifetime) {
        let at = self.builder.point();
        self.builder
            .origins_mut()
            .lifetimes
            .push(ir::origins::LifetimeChange { owner, lifetime, at });
    }

    /// The origin identity of a pending release's owner.
    pub(super) fn release_owner(&self, release: &Release) -> Option<ir::origins::Owner> {
        match &release.target {
            ir::ReleaseTarget::Temp(temp) => Some(ir::origins::Owner::Temp(*temp)),
            ir::ReleaseTarget::Owner(place) => match &place.base {
                ir::PlaceBase::Local(name) if place.projections.is_empty() => {
                    Some(ir::origins::Owner::Binding(name.clone()))
                }
                _ => None,
            },
        }
    }

    /// Records one emission of pending releases.
    pub(super) fn record_drain(&mut self, kind: ir::origins::DrainKind, floor: usize, releases: Vec<Release>) {
        if releases.is_empty() {
            return;
        }
        let at = self.builder.point();
        self.builder.origins_mut().drains.push(ir::origins::Drain {
            kind,
            floor,
            releases,
            at,
        });
    }

    /// Drains destination temporaries created since `floor`, newest first.
    ///
    /// A nested statement records its own starting length, so it drains only
    /// the temporaries it created; an enclosing statement's temporary stays
    /// pending until that statement ends. A block that already left through a
    /// terminator cannot run the drain: the releases were copied onto that
    /// edge, and the pending list stays for the statement's other paths.
    pub(super) fn drain_pending_releases(&mut self, floor: usize) {
        if self.is_terminated() {
            return;
        }
        let drained: Vec<Release> = self
            .pending_releases
            .iter()
            .skip(floor)
            .rev()
            .map(|pending| pending.release.clone())
            .collect();
        self.record_drain(ir::origins::DrainKind::StatementEnd, floor, drained);
        while self.pending_releases.len() > floor {
            let release = self.pending_releases.pop().expect("pending release");
            self.release_temp(release);
        }
    }

    /// Releases pending owners above `floor`, skipping temporaries whose
    /// whole value a `take` already moved out.
    pub(super) fn drain_unmoved_pending_releases(&mut self, floor: usize) {
        if self.is_terminated() {
            return;
        }
        let above: Vec<PendingRelease> = self
            .pending_releases
            .drain(floor.min(self.pending_releases.len())..)
            .collect();
        let mut kept = Vec::new();
        for entry in above {
            if let ir::ReleaseTarget::Temp(temp) = entry.release.target {
                if self.builder.whole_temp_moved_out(temp) {
                    continue;
                }
            }
            kept.push(entry);
        }
        let drained: Vec<Release> = kept.iter().rev().map(|entry| entry.release.clone()).collect();
        self.record_drain(ir::origins::DrainKind::StatementEnd, floor, drained);
        for entry in kept.into_iter().rev() {
            self.release_temp(entry);
        }
    }

    /// The pending releases, newest first, as a copy.
    ///
    /// An edge that leaves the statement early carries a copy of the pending
    /// releases; the pending list itself stays for the statement's other
    /// paths, and the null-safe drops make the overlap harmless.
    pub(super) fn pending_release_copies(&self) -> Vec<PendingRelease> {
        self.pending_releases.iter().rev().cloned().collect()
    }

    /// The IR releases a terminator carries for a copied pending list.
    pub(super) fn ir_releases(pending: &[PendingRelease]) -> Vec<Release> {
        pending.iter().map(|entry| entry.release.clone()).collect()
    }

    /// Emits the pending releases on an edge that leaves early.
    pub(super) fn emit_pending_release_copies(&mut self) {
        let copies = self.pending_release_copies();
        self.record_drain(
            ir::origins::DrainKind::Edge,
            0,
            copies.iter().map(|pending| pending.release.clone()).collect(),
        );
        for release in copies {
            self.release_temp(release);
        }
    }

    /// Emits one statement-temporary or generated-owner release and records
    /// it for the liveness pass.
    ///
    /// The release event names the temporary or the owner's binding, so a
    /// view derived from it is rejected when a later use has no release-free
    /// path. A released owner also leaves the flow state, exactly as a scope
    /// drop removes its binding; an owner whose type needs no drop records the
    /// event but emits nothing.
    pub(super) fn release_temp(&mut self, pending: PendingRelease) {
        let span = self.current_span;
        self.record_event(
            LoanEventKind::Release {
                owner: pending.owner,
            },
            span,
        );
        if let LoanOwner::Binding(id) = pending.owner {
            self.state.places.remove(&id);
            self.state.loans.remove(&id);
            if !self.bindings.get(id).is_some_and(|binding| binding.needs_drop) {
                return;
            }
        }
        self.emit(Statement::ReleaseTemp(pending.release));
    }

    /// Records the release events a return's copied release list states.
    ///
    /// The return terminator carries the releases to the emitter; the liveness
    /// pass needs the same facts at the return's position, before the view use
    /// a returned temporary derivation would record.
    pub(super) fn record_release_events(&mut self, releases: &[PendingRelease]) {
        let span = self.current_span;
        for release in releases {
            self.record_event(
                LoanEventKind::Release {
                    owner: release.owner,
                },
                span,
            );
        }
    }

    /// Makes a block the current one.
    pub(super) fn switch_to(&mut self, block: BlockId) {
        self.builder.switch_to(block);
    }

    /// Ends the current block with a terminator, carrying the current span.
    pub(super) fn terminate(&mut self, terminator: Terminator) {
        let terminator = self.settle_terminator_materialize(terminator);
        if let Terminator::Return { releases, .. } = &terminator {
            self.record_drain(ir::origins::DrainKind::Edge, 0, releases.clone());
        }
        self.builder.set_span(self.current_span);
        self.builder.terminate(terminator);
    }

    /// True when the current block already has a real exit.
    pub(super) fn is_terminated(&self) -> bool {
        !matches!(
            self.builder.function().blocks[self.builder.current()].terminator,
            Terminator::Unreachable
        )
    }

    /// Emits the cleanup of every open scope, innermost first, then returns.
    ///
    /// Each scope the edge leaves gets a `ScopeExit` marker, so the emitter
    /// runs that scope's cleanup even when the scope owns only a `defer`, and
    /// then the scope's drops and defers run in reverse registration order.
    /// The deferred effects are checked but do not change the return value,
    /// which was already evaluated.
    pub(super) fn emit_return_cleanup(&mut self) {
        let depths: Vec<usize> = (1..=self.scopes.len()).rev().collect();
        for depth in depths {
            let Some(scope) = self.scopes.get(depth - 1) else {
                continue;
            };
            let scope_id = scope.id;
            self.emit(Statement::ScopeExit { scope: scope_id });
            self.run_scope_cleanup(depth - 1);
        }
    }

}
