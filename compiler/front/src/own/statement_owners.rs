//! Statement-end release of generated owners.
//!
//! An unnamed owned value that a statement reads through a lend — a call
//! result passed to a `str` parameter, a template string handed to `println`
//! — is bound to a generated owner (`__cl_ownedN`) so it can be released. The
//! language releases such a value at the end of the full expression that made
//! it, newest first, so its deleter runs before the next statement.
//!
//! The checker cannot always see a view that outlives the statement: a callee
//! may keep a lend it was given inside a container it is lent writably, a
//! returned handle may keep a pointer to an argument, and a stored value may
//! carry a view. Releasing the owner at the statement's end would then free
//! storage that is still reachable. Each full expression is therefore
//! classified first. It is *view-carrying* when it
//!
//! 1. stores a lend-capable value into any assignment target (a `let`
//!    initializer stores into its binding);
//! 2. passes a lend-capable value to a `take` parameter;
//! 3. returns a lend-capable value; or
//! 4. lends a place that outlives the statement writably (`borrow`) to a call
//!    and the place's type is lend-capable, or passes a `raw` argument, or
//!    hands a value to a lambda with a `borrow` capture.
//!
//! A view-carrying full expression keeps every owner it made where the
//! lowering placed it: on the function body's cleanup ladder, released when
//! the function returns. Every other full expression drains its owners at
//! its drain point: the owner leaves its scope's cleanup order, a release
//! event is recorded so the liveness pass sees the owner die there, and a
//! null-safe release is emitted, interleaved with the statement temporaries
//! in reverse creation order. *Lend-capable* is
//! [`crate::types::TypeTable::is_lend_capable`].

use super::lower::stability::mentions_type_param;
use super::sequencing::for_each_child;
use super::*;

/// What a full expression may hand past its own end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Onward {
    /// Any lend: a view, a pointer, or a handle that may keep one.
    Lend,
    /// A view itself. A handle does not count, so a value that such a
    /// statement only reads can still end with it.
    View,
}

/// One release waiting for the end of its full expression: the release the
/// IR carries, and the owner the liveness pass sees released.
#[derive(Clone, Debug)]
pub(super) struct PendingRelease {
    /// The temporary or generated owner released, with its type.
    pub(super) release: Release,
    /// The storage the release ends, as the liveness pass names it.
    pub(super) owner: LoanOwner,
}

impl PendingRelease {
    /// A pending release of a statement temporary.
    pub(super) fn temp(temp: ir::TempId, ty: Ty) -> Self {
        Self {
            release: Release {
                target: ir::ReleaseTarget::Temp(temp),
                ty,
            },
            owner: LoanOwner::Temp(temp),
        }
    }
}

/// One generated owner the current full expression created.
///
/// `mark` is the length of the pending release list when the owner was
/// declared, so a drained owner takes its place among the statement
/// temporaries in creation order and the drain releases both newest first.
#[derive(Clone, Copy, Debug)]
pub(super) struct CreatedOwner {
    /// The owner's binding index.
    pub(super) binding: usize,
    /// The pending release list's length when the owner was declared.
    pub(super) mark: usize,
}

/// Where a full expression started: the lengths of the created-owner log and
/// of the pending release list.
///
/// The owners above `owners` and the releases above `releases` belong to the
/// full expression; an enclosing statement's entries stay below the floor.
#[derive(Clone, Copy, Debug)]
pub(super) struct OwnerFloor {
    /// The created-owner log's length when the full expression began.
    owners: usize,
    /// The pending release list's length when the full expression began.
    pub(super) releases: usize,
}

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Opens a full expression: its owners and releases are the ones added
    /// from here on.
    pub(super) fn owner_floor(&self) -> OwnerFloor {
        OwnerFloor {
            owners: self.created_owners.len(),
            releases: self.pending_releases.len(),
        }
    }

    /// Records a generated owner the current full expression just declared.
    pub(super) fn note_created_owner(&mut self, binding: usize) {
        self.created_owners.push(CreatedOwner {
            binding,
            mark: self.pending_releases.len(),
        });
    }

    /// Closes a full expression's owner list.
    ///
    /// A view-carrying full expression keeps its owners where the lowering
    /// placed them. Otherwise each owner still on a cleanup list leaves it and
    /// joins the pending releases at its creation position, so the next drain
    /// above `floor.releases` — or the early edge that leaves the statement —
    /// releases it with the statement temporaries, newest first. Either way the
    /// owners are no longer the current full expression's.
    pub(super) fn settle_full_expression(&mut self, floor: OwnerFloor, view_carrying: bool) {
        let created: Vec<CreatedOwner> = self
            .created_owners
            .drain(floor.owners.min(self.created_owners.len())..)
            .collect();
        if view_carrying {
            return;
        }
        for owner in created.into_iter().rev() {
            if !self.take_from_cleanup_order(owner.binding) {
                continue;
            }
            let release = PendingRelease {
                release: Release {
                    target: ir::ReleaseTarget::Owner(self.binding_place(owner.binding)),
                    ty: self.bindings[owner.binding].ty.clone(),
                },
                owner: LoanOwner::Binding(owner.binding),
            };
            // A mark below the floor or past the end can only come from a
            // rolled-back pass; the owner then joins at the nearest valid end.
            let position = owner
                .mark
                .clamp(floor.releases, self.pending_releases.len());
            let origin = ir::origins::Owner::Binding(self.bindings[owner.binding].ir_name.clone());
            self.record_lifetime(origin, ir::origins::Lifetime::Statement);
            self.pending_releases.insert(position, release);
        }
    }

    /// Closes a full expression and releases what it made, newest first, at
    /// the current point.
    ///
    /// A view-carrying full expression releases nothing here: its owners keep
    /// their place and its temporaries stay pending until the enclosing
    /// statement ends, exactly as before the release point moved.
    pub(super) fn drain_full_expression(&mut self, floor: OwnerFloor, view_carrying: bool) {
        self.settle_full_expression(floor, view_carrying);
        if !view_carrying {
            self.drain_pending_releases(floor.releases);
        }
    }

    /// Closes a condition or `switch` scrutinee and releases what it made
    /// before control branches on it.
    ///
    /// When something must be released, the value is stored in a temporary of
    /// its own type first, the releases run, and the returned value reads the
    /// temporary; a condition with nothing to release is returned unchanged,
    /// as is a view-carrying one, whose owners and temporaries keep their
    /// earlier release point.
    pub(super) fn drain_condition(
        &mut self,
        floor: OwnerFloor,
        expr: &Expr,
        value: Value,
    ) -> Value {
        let view_carrying = self.full_expression_carries_view(expr);
        let value = self.purify_condition_division(value);
        self.settle_full_expression(floor, view_carrying);
        // Only a release that frees something needs the value stored first;
        // an owner with nothing to drop stays pending until the enclosing
        // statement ends, so the loop keeps its structured form.
        let frees = self
            .pending_releases
            .get(floor.releases..)
            .is_some_and(|pending| pending.iter().any(|release| self.release_frees(release)));
        if view_carrying || !frees || self.is_terminated() {
            return value;
        }
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        self.emit(Statement::Assign {
            target: Place {
                base: ir::PlaceBase::Temp(temp),
                projections: Vec::new(),
                ty: ty.clone(),
            },
            value,
        });
        self.drain_pending_releases(floor.releases);
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// True when a pending release emits a release: a statement temporary
    /// always does (only one with something to drop is registered), and a
    /// generated owner does when its type needs a drop.
    fn release_frees(&self, pending: &PendingRelease) -> bool {
        match pending.owner {
            LoanOwner::Binding(id) => self.bindings.get(id).is_some_and(|binding| binding.needs_drop),
            _ => true,
        }
    }

    /// Removes a binding from the cleanup order of the scope that holds it.
    ///
    /// Returns false when no open scope lists the binding: an owner that a
    /// rolled-back pass declared, or one already released.
    fn take_from_cleanup_order(&mut self, binding: usize) -> bool {
        for scope in self.scopes.iter_mut() {
            if let Some(index) = scope.order.iter().position(|entry| *entry == binding) {
                scope.order.remove(index);
                return true;
            }
        }
        false
    }

    /// Moves the releases above `floor` onto the cleanup list of the scope at
    /// `scope_index`, in creation order.
    ///
    /// An element loop's iterable lives until control leaves the loop
    /// statement, so its temporary (and the owners its expression made, when
    /// it is not view-carrying) must not be pending while the body runs: a
    /// `continue` would release it before the next iteration and a `return`
    /// before the body's `defer` blocks. As entries of the loop's own scope
    /// they are released by that scope's cleanup instead, which runs on the
    /// normal exit, on `break`, and on `return`, but never on `continue`. Each
    /// entry takes a fresh registration in creation order, so the scope
    /// releases them newest first.
    pub(super) fn move_releases_to_scope(&mut self, floor: OwnerFloor, scope_index: usize) {
        let start = floor.releases.min(self.pending_releases.len());
        let moved: Vec<PendingRelease> = self.pending_releases.drain(start..).collect();
        for release in moved {
            let registration = self.register_cleanup();
            if let (Some(owner), Some(scope)) =
                (self.release_owner(&release.release), self.scopes.get(scope_index))
            {
                self.record_lifetime(owner, ir::origins::Lifetime::Scope(scope.id));
            }
            if let Some(scope) = self.scopes.get_mut(scope_index) {
                scope.releases.push((registration, release));
            }
        }
    }

    /// True when a lend-capable value could outlive a full expression of this
    /// type ([`crate::types::TypeTable::is_lend_capable`]).
    pub(super) fn is_lend_capable_ty(&self, ty: &Ty) -> bool {
        self.sema.table.is_lend_capable(ty)
    }

    /// The recorded type of an expression, or the unknown type (which counts
    /// as lend-capable) when the type stage recorded none.
    fn classified_ty(&self, expr: &Expr) -> Ty {
        self.recorded_ty(expr).unwrap_or_else(Ty::unknown)
    }

    /// True when a `let` statement is view-carrying: it stores its
    /// initializer into the binding, so a lend-capable declared or initializer
    /// type is enough, and otherwise the initializer itself decides. A `let`
    /// with no initializer makes nothing.
    pub(super) fn let_carries_view(&self, decl: &LetStmt) -> bool {
        let Some(value) = &decl.value else {
            return false;
        };
        let declared = decl.ty.as_ref().map(|ty| self.resolve(ty));
        self.binding_carries_view(declared.as_ref(), value)
    }

    /// True when a `const` statement is view-carrying, by the `let` rule.
    pub(super) fn const_carries_view(&self, decl: &ConstStmt) -> bool {
        let declared = decl.ty.as_ref().map(|ty| self.resolve(ty));
        self.binding_carries_view(declared.as_ref(), &decl.value)
    }

    /// The binding rule shared by `let` and `const`.
    fn binding_carries_view(&self, declared: Option<&Ty>, value: &Expr) -> bool {
        declared.is_some_and(|ty| self.is_lend_capable_ty(ty))
            || self.is_lend_capable_ty(&self.classified_ty(value))
            || self.full_expression_carries_view(value)
    }

    /// True when a `return` is view-carrying: the function returns a
    /// lend-capable type, the value has one, or the value itself hands a lend
    /// onward.
    pub(super) fn return_carries_view(&self, value: &Expr) -> bool {
        self.is_lend_capable_ty(&self.returns)
            || self.is_lend_capable_ty(&self.classified_ty(value))
            || self.full_expression_carries_view(value)
    }

    /// True when an element loop's iterable is view-carrying.
    ///
    /// Besides the ordinary rules, an element of a lend-capable type counts:
    /// the element binding reads the iterable's storage, so a body statement
    /// could copy a view of the iterable's backing into a place that outlives
    /// the loop. So does an element whose address the function takes, since
    /// the pointer can outlive the loop.
    pub(super) fn iterable_carries_view(&self, iterable: &Expr, element: &Ty, name: &str) -> bool {
        self.is_lend_capable_ty(element)
            || self.address_taken.contains(name)
            || self.full_expression_carries_view(iterable)
    }

    /// True when a full expression hands a lend past its own end through a
    /// store, a `take` argument, a writable lend of a lasting place, a `raw`
    /// argument, or a lambda with a `borrow` capture.
    ///
    /// The walk covers every operand except a lambda's body, which is checked
    /// as a function of its own. An unresolved callee or parameter mode is
    /// judged cautiously: any lend-capable operand then counts.
    pub(super) fn full_expression_carries_view(&self, expr: &Expr) -> bool {
        self.expression_hands(expr, Onward::Lend)
    }

    /// True when the statement stores a view, or a value that holds one, in a
    /// place that lasts longer. The owned values it makes on the way must then
    /// last as long as the function.
    pub(super) fn statement_stores_view(&self, stmt: &Stmt) -> bool {
        let (declared, value) = match stmt {
            Stmt::Let(LetStmt { ty, value: Some(value), .. }) => (ty.as_ref(), value),
            Stmt::Const(ConstStmt { ty, value, .. }) => (ty.as_ref(), value),
            Stmt::Expr(expr) => return self.expression_hands(expr, Onward::View),
            _ => return false,
        };
        declared.is_some_and(|ty| self.counts_onward(&self.resolve(ty), Onward::View))
            || self.counts_onward(&self.classified_ty(value), Onward::View)
            || self.expression_hands(value, Onward::View)
    }

    /// True when a value of type `ty` can hold what `onward` asks about.
    fn counts_onward(&self, ty: &Ty, onward: Onward) -> bool {
        match onward {
            Onward::Lend => self.is_lend_capable_ty(ty),
            Onward::View => !ty.is_unknown() && !mentions_type_param(ty) && self.sema.table.can_hold_ending_view(ty),
        }
    }

    /// The walk behind [`Self::full_expression_carries_view`].
    fn expression_hands(&self, expr: &Expr, onward: Onward) -> bool {
        let local = match &expr.kind {
            // The written type of an element or a field is not recorded, so the
            // stored value answers for it.
            ExprKind::Assign { target, value, .. } => {
                self.counts_onward(&self.classified_ty(target), onward)
                    || onward == Onward::View && self.counts_onward(&self.classified_ty(value), onward)
            }
            ExprKind::Call { callee, args, .. } => self.call_hands(expr, callee, args, onward),
            // A lambda can store whatever it is handed into a `borrow` capture,
            // a place the statement never names.
            ExprKind::Lambda { captures, .. } => {
                captures.iter().any(|capture| capture.mode == Mode::Borrow)
            }
            _ => false,
        };
        if local {
            return true;
        }
        let mut found = false;
        for_each_child(expr, |child| {
            found = found || self.expression_hands(child, onward);
        });
        found
    }

    /// True when one call's own operands hand a lend onward.
    ///
    /// A type conversion, the compiler-known `text` conversion, and a volatile
    /// intrinsic called as a dot call (`p.readVolatile8()`, which is the free
    /// form `readVolatile8(p)`) only read their operands. Every other call is
    /// judged by the callee's declared parameter modes, the dot receiver
    /// taking the first mode.
    fn call_hands(&self, call: &Expr, callee: &Expr, args: &[Arg], onward: Onward) -> bool {
        let site = call as *const Expr as usize;
        if self.sema.type_casts.contains(&site)
            || self.sema.volatile_dot_calls.contains(&site)
            || self.is_builtin_text_call(callee)
        {
            return false;
        }
        let modes = self.call_parameter_modes(callee);
        // A dot call through a `func`-typed field calls the field's value, so
        // its arguments start at the first mode; any other dot call passes its
        // receiver first.
        let callable_field = self
            .callee_field_type(callee)
            .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Closure(_)));
        let dot = self.is_dot_call(callee) && !callable_field;
        // A mode list that does not line up with the operands cannot be
        // trusted position by position, so every operand is then judged as
        // having an unknown mode. So is every operand of a call through a
        // callable value, whose target may be a closure that stores what it
        // is handed into a `borrow` capture, and of any call in a function
        // that takes the address of storage able to hold a view, or in a
        // program whose own code makes a pointer to such storage anywhere:
        // the callee may reach it through a pointer it was handed elsewhere.
        let modes = modes.filter(|modes| modes.len() == args.len() + usize::from(dot));
        let modes = if callable_field
            || self.calls_through_value(callee)
            || self.addresses_view_storage()
            || self.program.launders_view_pointers
        {
            None
        } else {
            modes
        };
        let mode_at = |position: usize| modes.as_ref().and_then(|modes| modes.get(position).copied());
        if dot {
            if let Some((ty, lasting)) = self.dot_receiver_operand(callee) {
                if self.operand_hands(&ty, lasting, mode_at(0), onward) {
                    return true;
                }
            }
        }
        let offset = usize::from(dot);
        args.iter().enumerate().any(|(position, arg)| {
            let ty = self.classified_ty(&arg.value);
            let lasting = lend_root_outlives(&arg.value);
            self.operand_hands(&ty, lasting, mode_at(position + offset), onward)
        })
    }

    /// True when one call operand of type `ty` hands a lend onward under the
    /// parameter mode `mode` (`None` when the mode is unknown).
    ///
    /// `lasting` is true when the operand names a place that outlives the
    /// statement. Any operand that holds a `raw` pointer counts, at any depth
    /// of fields and elements, because the callee may write through it or
    /// keep it. For a view, only a pointer to storage that can hold one does.
    fn operand_hands(&self, ty: &Ty, lasting: bool, mode: Option<Mode>, onward: Onward) -> bool {
        match (&ty.kind, onward) {
            (TyKind::Raw(pointee), Onward::View) => return self.counts_onward(pointee, onward),
            (_, Onward::Lend) if self.sema.table.holds_raw_pointer(ty) => return true,
            _ => {}
        }
        match mode {
            Some(Mode::Take) => self.counts_onward(ty, onward),
            Some(Mode::Borrow) => lasting && self.counts_onward(ty, onward),
            Some(Mode::None | Mode::Const) => false,
            None => self.counts_onward(ty, onward),
        }
    }

    /// True when a call goes through a callable value rather than a named
    /// function: a local, parameter, or module binding of function, closure,
    /// or type-parameter type, or a callee expression that is not a name (a
    /// call result, an element, a conditional, a lambda). A callable field
    /// is detected by the caller.
    fn calls_through_value(&self, callee: &Expr) -> bool {
        if self.func_binding_callee(callee).is_some() {
            return true;
        }
        match &callee.kind {
            ExprKind::Name(_) | ExprKind::Qualified(_) => match self.place_target(callee) {
                Some(PlaceTarget::Local(id, _)) => {
                    is_callable_value(&self.bindings[id].ty)
                }
                Some(PlaceTarget::Global(id, _)) => self
                    .program
                    .globals
                    .get(&id)
                    .is_some_and(|global| is_callable_value(&global.ty)),
                None => false,
            },
            ExprKind::Member { .. } => false,
            ExprKind::Unsafe(inner) => self.calls_through_value(inner),
            _ => true,
        }
    }

    /// True when the function takes the address of a binding whose type can
    /// hold a view or a pointer: a callee may then store a view, or a pointer
    /// into one, through a pointer to it that the call site does not pass.
    fn addresses_view_storage(&self) -> bool {
        self.address_taken.iter().any(|name| {
            self.bindings
                .iter()
                .any(|binding| &binding.name == name && self.can_hold_view(&binding.ty))
                || self.resolve_global_id(name).is_some_and(|id| {
                    self.program
                        .globals
                        .get(&id)
                        .is_some_and(|global| self.can_hold_view(&global.ty))
                })
        })
    }

    /// True when storage of type `ty` can hold a view, or a pointer that can
    /// point into one ([`crate::types::TypeTable::can_hold_view`],
    /// [`crate::types::TypeTable::can_hold_pointer`]).
    fn can_hold_view(&self, ty: &Ty) -> bool {
        self.sema.table.can_hold_view(ty) || self.sema.table.can_hold_pointer(ty)
    }

    /// The type of a dot call's receiver and whether it names a lasting place.
    ///
    /// A member callee's receiver is its base expression; a dotted path's
    /// receiver is the named binding or module value the path selects, which
    /// always outlives the statement. An unresolved path has the unknown type.
    fn dot_receiver_operand(&self, callee: &Expr) -> Option<(Ty, bool)> {
        match &callee.kind {
            ExprKind::Member { base, .. } => {
                Some((self.classified_ty(base), lend_root_outlives(base)))
            }
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                let method = name.segments.len() - 1;
                let head = &name.segments[0];
                let mut ty = if let Some(id) = self.lookup(head) {
                    self.bindings[id].ty.clone()
                } else if let Some(id) = self.resolve_global_id(head) {
                    self.program
                        .globals
                        .get(&id)
                        .map(|global| global.ty.clone())
                        .unwrap_or_else(Ty::unknown)
                } else {
                    Ty::unknown()
                };
                for segment in &name.segments[1..method] {
                    ty = self.member_type(&ty, segment);
                }
                Some((ty, true))
            }
            _ => None,
        }
    }
}

/// True for a value that is called rather than a function declaration.
fn is_callable_value(ty: &Ty) -> bool {
    matches!(ty.kind, TyKind::Func(_) | TyKind::Closure(_) | TyKind::Param(_))
}

/// True when a lent operand names storage that outlives its statement: a
/// named binding or module value, a field or element of one, or a place
/// reached through a pointer.
///
/// A call result, a literal, or a template is the statement's own temporary
/// and dies with it. A conditional counts when either arm does, and a cast
/// counts cautiously.
fn lend_root_outlives(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Name(_) | ExprKind::Qualified(_) => true,
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => lend_root_outlives(base),
        ExprKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ExprKind::Unsafe(inner) => lend_root_outlives(inner),
        ExprKind::Conditional {
            then_value,
            else_value,
            ..
        } => lend_root_outlives(then_value) || lend_root_outlives(else_value),
        ExprKind::Cast { .. } | ExprKind::RawCast { .. } => true,
        _ => false,
    }
}
