//! Call lowering for the ownership stage.
//!
//! A call lowers to its callee name, its concrete type arguments, and its
//! arguments in signature order. A dot-call carries its receiver as the first
//! argument, matching the free-function signature the specification fixes. An
//! inferred generic call gets its concrete type arguments from the argument
//! types, so the emitter can name the monomorphized instance. The compiler-known
//! view builders are lowered to the intrinsic value the emitter renders
//! directly.

use super::*;
use super::lower::fixed_array_extent;
use super::place::deref_rooted;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// The length of the leading module path of a qualified name whose head no
    /// local shadows; see [`crate::init_graph::module_path_len`].
    fn module_prefix_len(&self, segments: &[String]) -> Option<usize> {
        crate::init_graph::module_path_len(self.loaded, self.module, segments)
    }

    /// True when a call's callee is a dot-call with a value receiver.
    ///
    /// A `Member` callee always has one. A `Qualified` callee is a dot-call
    /// when the leading segments name a binding and a later segment is the
    /// called member. A module path that reaches the final segment directly
    /// names a module declaration instead, even when an imported value shares
    /// the head's spelling; a lexical binding of the head always shadows the
    /// path. When the module prefix ends before the final segment, the next
    /// segment is a module binding and the rest are its members, so the call
    /// is a dot-call on that binding.
    pub(super) fn is_dot_call(&self, callee: &Expr) -> bool {
        match &callee.kind {
            ExprKind::Member { .. } => true,
            ExprKind::Qualified(name) => {
                if name.segments.len() < 2 {
                    return false;
                }
                let head = &name.segments[0];
                if self.lookup(head).is_some() {
                    return true;
                }
                if let Some(split) = self.module_prefix_len(&name.segments) {
                    return split + 1 < name.segments.len();
                }
                // No module path: the head is a module-level value and the
                // rest are its members. A path that resolves no binding stays
                // on the ordinary unresolved route.
                self.resolve_global_id(head).is_some()
                    || self
                        .dotted_global(&name.segments[..name.segments.len() - 1])
                        .is_some()
            }
            _ => false,
        }
    }

    /// Lowers a volatile intrinsic called as a dot call (`p.readVolatile8()`,
    /// `p.writeVolatile8(v)`) exactly as its free form: the receiver is the
    /// address operand, the written value follows, and the operands are
    /// pinned and bound as the free form's are. Returns `None` for every call
    /// the checker did not resolve to a volatile intrinsic.
    pub(super) fn lower_volatile_dot_call(
        &mut self,
        call: &Expr,
        callee: &'a Expr,
        args: &'a [Arg],
    ) -> Option<(Ty, ValueKind)> {
        if !self.sema.volatile_dot_calls.contains(&(call as *const Expr as usize)) {
            return None;
        }
        let name = match &callee.kind {
            ExprKind::Member { name, .. } => name.clone(),
            ExprKind::Qualified(path) => path.segments.last()?.clone(),
            _ => return None,
        };
        // The free form classifies its address as an operand of its own, so
        // the receiver is classified the same way: a dotted path is spelled
        // here as the path the free form would write.
        let spelled;
        let receiver_expr: &Expr = match &callee.kind {
            ExprKind::Member { base, .. } => base,
            ExprKind::Qualified(path) => {
                let prefix = &path.segments[..path.segments.len() - 1];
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
            _ => return None,
        };
        let mut operands: Vec<(&Expr, Option<Mode>)> = vec![(receiver_expr, None)];
        operands.extend(args.iter().map(|arg| (&arg.value, None)));
        let pins = self.operand_pins(&operands);
        let receiver = self.lower_dot_receiver(callee)?;
        let mut values = Vec::new();
        for (position, pin) in pins.into_iter().enumerate() {
            let value = match position {
                0 => receiver.clone(),
                _ => self.lower_value(&args[position - 1].value),
            };
            let value = self.bind_member_receiver(value);
            let value = self.bind_intrinsic_argument(value);
            let value = if pin {
                let value = self.pin_operand_location(value);
                self.pin_update_value(value)
            } else {
                value
            };
            values.push(value);
        }
        if !crate::ffi::is_volatile_intrinsic(&name) {
            return None;
        }
        let ty = self.ty(call);
        let callee = match name.as_str() {
            "readVolatile8" => "cl_volatile_read8",
            "readVolatile16" => "cl_volatile_read16",
            "readVolatile32" => "cl_volatile_read32",
            "writeVolatile8" => "cl_volatile_write8",
            "writeVolatile16" => "cl_volatile_write16",
            "writeVolatile32" => "cl_volatile_write32",
            _ => name.as_str(),
        };
        let kind = ValueKind::Call {
            callee: callee.to_owned(),
            type_args: Vec::new(),
            args: values,
            receiver: None,
        };
        Some((ty, kind))
    }

    /// Lowers the receiver of a dot-call to a place value, when it has one.
    pub(super) fn lower_dot_receiver(&mut self, callee: &'a Expr) -> Option<Value> {
        match &callee.kind {
            ExprKind::Member { base, .. } => Some(self.lower_value(base)),
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                let method = name.segments.len() - 1;
                let head = &name.segments[0];
                // The module path wins for the receiver exactly as it does for
                // a read (Ch 10 MOD-13); a lexical binding still shadows it.
                if self.lookup(head).is_none() {
                    // A path that reaches the method in a module has no
                    // receiver: a parent module's same-spelled export must
                    // not become one.
                    if self.module_prefix_len(&name.segments) == Some(method) {
                        return None;
                    }
                    if let Some((id, fields)) = self.dotted_global(&name.segments[..method]) {
                        if let Some(global_ty) =
                            self.program.globals.get(&id).map(|global| global.ty.clone())
                        {
                            let mut ty = global_ty;
                            for field in &fields {
                                ty = self.member_type(&ty, field);
                            }
                            let projections = fields
                                .iter()
                                .map(|field| ir::Projection::Field(field.clone()))
                                .collect();
                            return Some(Value::place(Place {
                                base: ir::PlaceBase::Global(id),
                                projections,
                                ty,
                            }));
                        }
                    }
                }
                let projections: Vec<ir::Projection> = name.segments[1..method]
                    .iter()
                    .map(|segment| ir::Projection::Field(segment.clone()))
                    .collect();
                if let Some(id) = self.lookup(head) {
                    let mut ty = self.bindings[id].ty.clone();
                    for segment in &name.segments[1..method] {
                        ty = self.member_type(&ty, segment);
                    }
                    return Some(Value::place(Place {
                        base: self.binding_place(id).base,
                        projections,
                        ty,
                    }));
                }
                if let Some(id) = self.resolve_global_id(head) {
                    let mut ty = self
                        .program
                        .globals
                        .get(&id)
                        .map(|global| global.ty.clone())
                        .unwrap_or_else(Ty::unknown);
                    for segment in &name.segments[1..method] {
                        ty = self.member_type(&ty, segment);
                    }
                    return Some(Value::place(Place {
                        base: ir::PlaceBase::Global(id),
                        projections,
                        ty,
                    }));
                }
                None
            }
            _ => None,
        }
    }

    /// The member type a dot-call callee selects, when it is a field access.
    ///
    /// A `Member` callee is always a field access. A `Qualified` callee is a
    /// field access only when its head names a value in scope; its final
    /// segment is the field and the segments before it are field selections.
    pub(super) fn callee_field_type(&self, callee: &Expr) -> Option<Ty> {
        match &callee.kind {
            ExprKind::Member { base, name } => {
                let base_ty = self.ty(base);
                Some(self.member_type(&base_ty, name))
            }
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                // A module-qualified declaration is not a field access, even
                // when an imported value shares the head's spelling. The
                // module path wins, exactly as it does for a read.
                if !self.is_dot_call(callee) {
                    return None;
                }
                let ty = self.receiver_path_type(&name.segments)?;
                Some(self.member_type(&ty, name.segments.last()?))
            }
            _ => None,
        }
    }

    /// The type of the receiver of the dotted callee `callee`, whose last
    /// segment is the called member.
    ///
    /// A local or module binding is the head and the rest are its fields. A
    /// path whose leading segments spell a module resolves the binding after
    /// them, so `m.a.holder` reads module `m.a`'s binding even though the path
    /// itself mentions no name.
    pub(super) fn receiver_path_type(&self, callee: &[String]) -> Option<Ty> {
        let (_, segments) = callee.split_last()?;
        let (first, rest) = segments.split_first()?;
        // A receiver path that names the module of the called declaration is a
        // module qualifier, not a binding, unless a local shadows the head.
        if self.lookup(first).is_none() && self.module_prefix_len(callee) == Some(segments.len()) {
            return None;
        }
        // The module path wins for a receiver exactly as it does for a read
        // (Ch 10 MOD-13); a lexical binding of the head's name still shadows
        // the path.
        if self.lookup(first).is_none() {
            if let Some((id, fields)) = self.dotted_global(segments) {
                if let Some(ty) = self.program.globals.get(&id).map(|global| global.ty.clone()) {
                    let mut ty = ty;
                    for field in &fields {
                        ty = self.member_type(&ty, field);
                    }
                    return Some(ty);
                }
            }
        }
        if let Some(id) = self.lookup(first) {
            let mut ty = self.bindings[id].ty.clone();
            for segment in rest {
                ty = self.member_type(&ty, segment);
            }
            return Some(ty);
        }
        if let Some(ty) = self.global_type(first) {
            let mut ty = ty;
            for segment in rest {
                ty = self.member_type(&ty, segment);
            }
            return Some(ty);
        }
        None
    }

    /// The callable value of a `func`-typed field call.
    ///
    /// A call such as `c.f(0)` where `f` is a `func` field is a call through
    /// the field, not a method taking the receiver: the field itself is the
    /// callable value. A call whose callee is itself a func-typed call
    /// (`make()(4)`) is called through the returned value the same way.
    /// Returning `None` for every other callee keeps the ordinary dot-call
    /// path unchanged.
    pub(super) fn func_field_receiver(&mut self, callee: &'a Expr) -> Option<Value> {
        // A callee that is itself a call has no stored field type; its own
        // recorded result type decides whether it is called through.
        if matches!(callee.kind, ExprKind::Call { .. }) {
            if matches!(self.ty(callee).kind, TyKind::Func(_)) {
                return Some(self.lower_value(callee));
            }
            return None;
        }
        // An indexed callee such as `a[0](3)` is the element value the access
        // yields: the access's recorded type is the callable, exactly as a
        // called field's is, and the checker rejects the call of an element
        // that is not callable.
        if matches!(callee.kind, ExprKind::Index { .. }) {
            if matches!(
                self.ty(callee).kind,
                TyKind::Func(_) | TyKind::Param(_)
            ) {
                return Some(self.lower_value(callee));
            }
            return None;
        }
        let field_ty = self.callee_field_type(callee)?;
        // A field whose type is a bare type parameter is callable exactly when
        // its bound is `func(...)`: the checker rejects the unbound call, so an
        // accepted program reaches this lowering through the field's own
        // value.
        if !matches!(field_ty.kind, TyKind::Func(_) | TyKind::Param(_)) {
            return None;
        }
        // The field itself is the callable value. It is built directly rather
        // than through `lower_value`, which would look the field expression's
        // recorded type up and find none: the type stage records the base's
        // type and the call's result, not an internal callee. The receiver
        // aggregate is only read for that field, so its other owning fields
        // need an owner: a fresh literal or call result routes through the
        // ownerless-root binder, whose cleanup releases the siblings. A named
        // place stays untouched, and a conditionally evaluated receiver keeps
        // its deferred form.
        let kind = match &callee.kind {
            ExprKind::Member { base, name } => {
                let base = self.lower_value(base);
                let base = if self.defer_move_outs == 0 {
                    self.bind_ownerless_projection_root(base)
                } else {
                    self.bind_guarded_projection_root(base)
                };
                // The receiver is the call's argument position zero, and the
                // field designator reads it. A receiver whose own rendering
                // nests an arm's fill into the designator settles into a
                // temporary, so its evaluation — a fresh result, or a
                // conditional of fresh results — becomes a fill the designator
                // reads. A place, a temporary, and a value the deferred fill
                // already bound keep their spelling, and a conditional whose
                // reachable arms borrow places stays inline: settling it would
                // move the chosen arm out of the place it borrows, while the
                // call only reads the callable field.
                let settled = match &base.kind {
                    ValueKind::Place(_) | ValueKind::Temp(_) => true,
                    ValueKind::Member { .. } | ValueKind::Index { .. } => {
                        self.projects_from_place(&base)
                    }
                    _ => false,
                };
                let base = if settled {
                    base
                } else if self.conditional_borrows_place(&base) {
                    // A receiver conditional that borrows a place keeps the
                    // place a read. Outside a loop condition each ownerless arm
                    // binds its own temporary the statement releases, so the
                    // fresh result does not leak and the designator reads the
                    // selected arm. A loop condition keeps its deferred
                    // spelling: the condition's own per-iteration placement
                    // owns those fills, and no statement can be hoisted out of
                    // it.
                    if self.in_loop_condition {
                        base
                    } else {
                        self.hoist_ownerless_conditional_arms(base)
                    }
                } else {
                    self.materialize_guard_operand(base)
                };
                ValueKind::Member {
                    base: Box::new(base),
                    name: name.clone(),
                }
            }
            ExprKind::Qualified(name) => {
                // A qualified field call through a value (including a raw
                // pointer) renders the base and the field separately, so the
                // raw base keeps its `->` spelling. A module-path receiver
                // keeps the path spelling when no value receiver is available.
                let last = name.segments.len() - 1;
                if let Some(receiver) = self.lower_dot_receiver(callee) {
                    ValueKind::Member {
                        base: Box::new(receiver),
                        name: name.segments[last].clone(),
                    }
                } else {
                    let mut segments = self.global_head_segments(&name.segments[..last]);
                    segments.push(name.segments[last].clone());
                    ValueKind::Path(segments)
                }
            }
            _ => return None,
        };
        Some(Value::new(field_ty, kind))
    }

    /// Lowers a call to its callable value, name, type arguments, and arguments.
    ///
    /// A dot-call's receiver becomes the first argument, matching the
    /// free-function signature; a `func`-typed field call instead carries the
    /// field as its callable value and passes no receiver. An inferred generic
    /// call gets its concrete type arguments from the argument types so the
    /// emitter can name the instance symbol; an explicit list is used as
    /// written. `result` is the type of the whole call.
    pub(super) fn lower_call(
        &mut self,
        callee: &'a Expr,
        type_args: &'a [crate::ast::Type],
        args: &'a [Arg],
        result: &Ty,
        hook: Option<&crate::sema::HookCallSite>,
    ) -> LoweredCall {
        // A name that resolves to a func-typed local or parameter is called
        // through its binding, so the IR carries the binding's own spelling;
        // that keeps a shadowing or sanitized local distinct from any module
        // function of the same written name.
        let mut local_callee = false;
        let mut local_callee_id: Option<usize> = None;
        let name = match &callee.kind {
            ExprKind::Name(written) => match self.lookup(written) {
                Some(id)
                    if matches!(
                        self.bindings[id].ty.kind,
                        TyKind::Func(_) | TyKind::Param(_)
                    ) =>
                {
                    local_callee = true;
                    local_callee_id = Some(id);
                    // Calling the binding reads it, so an unused-local warning
                    // would be spurious.
                    self.bindings[id].used = true;
                    self.bindings[id].ir_name.clone()
                }
                _ => written.clone(),
            },
            _ => self.callee_name(callee).unwrap_or_default(),
        };
        // A callee that resolves to a module-level func global carries the
        // binding's identity: the declaring module is spelled with the name,
        // so two modules exporting the same-named global stay apart. A local
        // binding, a declared or `ffi` function, a library helper, and a
        // callable field keep their own spelling.
        let name = if local_callee {
            name
        } else {
            self.func_global_callee_path(callee).unwrap_or(name)
        };
        // A callee expression with no name but a callable type — a conditional
        // over func values, a cast, or an indexed callable — is the callable
        // itself. Lower it as a value and attach it as the call's receiver, so
        // the emitter calls the value the callee produced instead of spelling
        // the raw expression as if it were a function name. A closure value
        // keeps its own two-word call path.
        let expression_callee = self.callee_name(callee).is_none()
            && !self.is_closure_callee(callee)
            && self.callable_modes(&self.ty(callee)).is_some();
        let receiver = if expression_callee {
            Some(self.lower_value(callee))
        } else {
            self.func_field_receiver(callee)
        };
        let name = if local_callee || receiver.is_some() {
            name
        } else {
            self.aliased_callee_path(&name).unwrap_or(name)
        };
        // An operand evaluated on every path settles its effects into
        // statements before the call; a conditional one keeps its deferred
        // form.
        let eager_operands = self.defer_move_outs == 0
            && (!self.in_loop_condition || self.loop_condition_statements);
        // The dot receiver is the call's argument position zero, so its
        // evaluation position matters exactly like a written argument's: an
        // update in the receiver must run where it is written, and an update in
        // any argument must follow the receiver's read.
        let dot_receiver = match &callee.kind {
            ExprKind::Member { base, .. } => Some(base.as_ref()),
            _ => None,
        };
        let pin_updates = dot_receiver.is_some_and(super::lower::contains_update)
            || args
                .iter()
                .any(|arg| super::lower::contains_update(&arg.value));
        // A later argument with no C value expression is filled by a statement
        // before the call. C evaluates a call's arguments in an unspecified
        // order, so every earlier argument whose evaluation has an effect must
        // settle into its own statement first; otherwise the later fill runs
        // before that effect, contrary to the frozen left-to-right order.
        let store_positions: Vec<bool> = args
            .iter()
            .map(|arg| self.argument_needs_statement_position(&arg.value))
            .collect();
        // A statement fill only reorders an earlier read when it can change
        // the storage that read names; a pure materialization is a copy.
        let effect_positions: Vec<bool> = args
            .iter()
            .zip(&store_positions)
            .map(|(arg, needs)| *needs && expression_has_effects(&arg.value))
            .collect();
        // A capturing callback's environment is filled by a statement at its
        // own position. Every earlier effectful argument must settle into its
        // own statement first, exactly as if the callback position were a
        // later statement fill; otherwise the environment would be built
        // before an earlier sibling's effect, contrary to left-to-right order.
        let mut effect_positions = effect_positions;
        if let Some(site) = hook {
            for callback in &site.callbacks {
                if args
                    .get(..callback.arg)
                    .is_some_and(|earlier| {
                        earlier
                            .iter()
                            .any(|arg| expression_has_effects(&arg.value))
                    })
                {
                    if let Some(slot) = effect_positions.get_mut(callback.arg) {
                        *slot = true;
                    }
                }
            }
        }
        // A callable receiver and a dot receiver are both position zero and
        // must settle before a later argument's statement fill.
        let receiver_pin_store =
            (dot_receiver.is_some() || receiver.is_some() || self.is_dot_call(callee))
                && effect_positions.iter().any(|needs| *needs);
        // A callable field's holder is read only for its function pointer,
        // which a later argument's ordinary effect cannot change; pinning it
        // would only add a copy. The method/self receiver stays position zero.
        let callable_field_receiver = match (&callee.kind, &receiver) {
            (ExprKind::Member { name, .. }, Some(value)) => self
                .sema
                .table
                .instance_field(&value.ty, name)
                .is_some_and(|field| matches!(field.kind, TyKind::Func(_))),
            _ => false,
        };
        let dot_callable_field = match &callee.kind {
            ExprKind::Member { base, name } => self
                .sema
                .table
                .instance_field(&self.ty(base), name)
                .is_some_and(|field| matches!(field.kind, TyKind::Func(_))),
            _ => false,
        };
        let receiver_self_pin =
            receiver_pin_store && !callable_field_receiver && !dot_callable_field;
        let mut values: Vec<Value> = Vec::new();
        let mut arg_types: Vec<Ty> = Vec::new();
        // The materialized environment temporary of each accepted capturing
        // callback, in argument order. The closure is lowered at its own
        // argument position so a later sibling cannot change a captured value
        // before the environment is built.
        let mut hook_callbacks: Vec<LoweredHookCallback> = Vec::new();
        // The modes come from the callable the call actually reaches: a
        // `func`-typed field or call result, a `func`-typed or callable-bound
        // local, parameter, or capture, a module-level func-typed global, or
        // the declared function the name resolves to. A same-named module
        // function's modes are never applied to a value callee.
        let callable_type = if let Some(callable) = &receiver {
            Some(callable.ty.clone())
        } else if let Some(id) = local_callee_id {
            Some(self.bindings[id].ty.clone())
        } else {
            self.value_callee_global_type(callee)
        };
        let callable_params = callable_type.as_ref().and_then(|ty| self.callable_signature(ty));
        let mut modes: Option<Vec<Mode>> = if self.is_builtin_text_call(callee) {
            // The compiler-known text conversion reads its argument; the
            // synthetic borrow lets an owned temporary be materialized and
            // released while a named place stays a copy.
            Some(vec![Mode::Borrow; args.len()])
        } else if let Some(params) = &callable_params {
            Some(params.iter().map(|(mode, _)| *mode).collect())
        } else if receiver.is_none() && !local_callee {
            self.callee_modes(&name)
        } else {
            None
        };
        let explicit: Vec<Ty> = type_args.iter().map(|arg| self.resolve(arg)).collect();
        let declared_modes = modes.clone();
        let mut instance_moves = Vec::new();
        if let Some(modes) = modes.as_deref_mut().filter(|modes| modes.contains(&Mode::Take)) {
            let mut actuals = Vec::new();
            if receiver.is_none() && self.is_dot_call(callee) {
                actuals.push(self.dot_receiver_type(callee));
            }
            actuals.extend(args.iter().map(|arg| self.ty(&arg.value)));
            instance_moves = self.keep_widened_argument_owners(
                modes,
                callable_params,
                callable_type.as_ref(),
                &name,
                &explicit,
                &actuals,
            );
        }
        let foreign = receiver.is_none() && !local_callee && crate::ir::concrete::names_ffi(self.loaded, &self.module.name, &name);
        // A view that the call lets out may name an array that it gets, so the
        // array keeps its place: a view of a copy made here would name a
        // temporary of this function.
        let operands: Vec<(Ty, bool)> = {
            let dot = (receiver.is_none() && self.is_dot_call(callee)).then(|| self.dot_receiver_type(callee));
            let types = dot.into_iter().chain(args.iter().map(|arg| self.ty(&arg.value)));
            let lent = |at: usize| modes.as_ref().and_then(|modes| modes.get(at)).is_none_or(|mode| *mode == Mode::Borrow);
            types.enumerate().map(|(at, ty)| (ty, lent(at))).collect()
        };
        // Strict left-to-right order: the callable value, the dot receiver,
        // and each argument is pinned where a later operand could observe or
        // change it (see `operand_pins`). The positions line up with the
        // operands as written: the callable or dot receiver first, then the
        // arguments.
        let (receiver_pin, argument_pins) =
            self.call_operand_pins(callee, args, receiver.is_some(), modes.as_deref());
        // A widened argument whose type is a type parameter keeps the place a
        // declared `take` keeps under an order pin. The lend pin would copy
        // it into a generated owner, which at an owning instance would release
        // the caller's value.
        let keeps_place = |position: usize, ty: &Ty| {
            let declared_take = declared_modes
                .as_ref()
                .and_then(|modes| modes.get(position))
                .is_some_and(|mode| *mode == Mode::Take);
            let lent = modes
                .as_ref()
                .and_then(|modes| modes.get(position))
                .is_some_and(|mode| *mode != Mode::Take);
            declared_take && lent && (ty.is_param() || ty.is_unknown())
        };
        // The callee expression of a func-field call is that call's position
        // zero: its element locations settle before the written arguments, so
        // a receiver index that updates a later argument's place runs first.
        let receiver = match receiver {
            Some(value) if pin_updates || receiver_self_pin || receiver_pin => {
                let value = self.pin_operand_location(value);
                Some(if (receiver_self_pin || receiver_pin) && !pin_updates {
                    self.pin_update_value(value)
                } else {
                    value
                })
            }
            other => other,
        };
        if receiver.is_none() && self.is_dot_call(callee) {
            if let Some(value) = self.lower_dot_receiver(callee) {
                // The dot receiver is the call's argument position zero: its
                // element locations settle here, before any written argument,
                // and an owning receiver binds at the same position exactly as
                // a written argument does. A `take` receiver moves to the
                // callee, so it keeps its place.
                let pin_receiver = pin_updates || receiver_self_pin || receiver_pin;
                let value = if pin_receiver {
                    self.pin_operand_location(value)
                } else {
                    value
                };
                let take = modes
                    .as_ref()
                    .and_then(|modes| modes.first())
                    .is_some_and(|mode| *mode == Mode::Take);
                // A bare update receiver pins wherever it stands: a loop
                // condition defers the pin to the per-iteration fill (no
                // statement before the loop) and a guarded operand keeps its
                // deferred spelling. The eager ownership binding has to be a
                // statement, so it runs only where a statement has a position.
                let eager_binding = self.defer_move_outs == 0
                    && (!self.in_loop_condition || self.loop_condition_statements);
                // A `take` of a duplicable value copies, so it pins like any
                // value; only a moving `take` keeps its place.
                let moving_take =
                    (take || keeps_place(0, &value.ty)) && self.lends_in_place(&value.ty, foreign);
                let reached = moving_take
                    && modes.is_some()
                    && self.taken_before_the_call(&value, modes.as_ref().is_some_and(|modes| modes[1..].contains(&Mode::Borrow)), args.iter().map(|arg| &arg.value));
                let value = if reached {
                    self.settle_taken_argument(value)
                } else if self.names_a_copied_array(&value) && self.lets_out_a_view_of(&value.ty, result, &operands) {
                    value
                } else if pin_receiver {
                    if moving_take {
                        if eager_binding && modes.is_some() {
                            self.materialize_owned_argument(value, true)
                        } else {
                            value
                        }
                    } else {
                        // A lent receiver is a place operand: an order pin
                        // keeps only its location (see the arguments below).
                        let lend = modes
                            .as_ref()
                            .and_then(|modes| modes.first())
                            .is_some_and(|mode| *mode == Mode::Borrow)
                            && self.lends_in_place(&value.ty, foreign);
                        // A read-only lend receiver keeps a selected value owned
                        // by its place, exactly as a read-only lend argument does.
                        let read_lend = modes
                            .as_ref()
                            .and_then(|modes| modes.first())
                            .is_some_and(|mode| matches!(mode, Mode::None | Mode::Const));
                        let value = if lend && !pin_updates && !receiver_self_pin {
                            value
                        } else if read_lend {
                            self.pin_lent_argument(value)
                        } else {
                            self.pin_update_value(value)
                        };
                        if eager_binding && modes.is_some() {
                            self.materialize_owned_argument(value, false)
                        } else {
                            value
                        }
                    }
                } else {
                    value
                };
                // The receiver is an argument, so a call in it settles into a
                // statement of its own like a call in a written argument.
                let value = if eager_operands {
                    self.settle_argument_effect(value)
                } else {
                    value
                };
                arg_types.push(value.ty.clone());
                values.push(value);
            }
        }
        // The callable value of an expression callee runs before the written
        // arguments. A call or other effect form producing the function value
        // settles into a statement temporary in eager positions, so the outer
        // call reads a pure receiver and evaluation order stays left-to-right.
        let receiver = match receiver {
            Some(value) if eager_operands => Some(self.settle_argument_effect(value)),
            other => other,
        };
        // An update inside an argument runs at its own position: evaluation
        // is strictly left-to-right, and C leaves the order of argument
        // evaluations unspecified. Each position-dependent argument binds to
        // a statement temporary where it is lowered, so a later argument's
        // update never reorders an earlier argument. An owning argument binds
        // through the ownership-safe binding at the same position, because
        // the mode pass below would otherwise run its binding after a later
        // argument's update; a plain copy would carry its storage, so the
        // pin leaves it to that binding. A `take` argument keeps its place —
        // the post-call move-out empties caller storage, which a temporary
        // would hide — and a constant has no position to lose.
        let receiver_points = receiver.is_none() && self.is_dot_call(callee) && {
            let ty = self.dot_receiver_type(callee);
            ty.is_closure() || self.sema.table.can_hold_pointer(&ty)
        };
        for (position, arg) in args.iter().enumerate() {
            let pin_store = effect_positions[position + 1..]
                .iter()
                .any(|needs| *needs);
            let pin_argument = pin_updates || pin_store || argument_pins[position];
            let value = self.lower_value(&arg.value);
            let value = self.settle_scalar_child(value);
            let value = if matches!(&value.kind, ValueKind::Call { callee, .. } if callee.starts_with("$cl_closure__"))
                && self.defer_move_outs == 0
                && (!self.in_loop_condition || self.loop_condition_statements)
            {
                let ty = value.ty.clone();
                self.materialize_value_type(value, ty)
            } else {
                value
            };
            // An accepted capturing callback is a two-word value that cannot
            // reach the C function pointer directly. Materialize it into a
            // statement temporary here, at its own argument position, and
            // pass the trampoline in its place; the wrapper call appends the
            // environment pointer. The temporary is read after the call, so a
            // later sibling's effects cannot change what was captured.
            if let Some(callback) = hook.and_then(|site| {
                site.callbacks
                    .iter()
                    .find(|callback| callback.arg == position)
            }) {
                let closure_ty = value.ty.clone();
                // A conditionally evaluated operand (a short-circuit right
                // side or a `?:` arm) evaluates only on its own path, so the
                // environment fill is deferred; an eager context fills it at
                // this statement position.
                let temp_value = if self.defer_move_outs > 0 {
                    let temp = self.new_temp(closure_ty.clone());
                    self.mark_destination_temp(temp);
                    self.register_pending_release(temp, &closure_ty);
                    self.defer_temp_fill(
                        closure_ty.clone(),
                        temp,
                        value,
                        Vec::new(),
                        Vec::new(),
                        false,
                    )
                } else {
                    self.materialize_value_type(value, closure_ty.clone())
                };
                hook_callbacks.push(LoweredHookCallback {
                    arg: position,
                    closure: callback.closure.clone(),
                    environment: temp_value,
                });
                let callback_ty = hook
                    .and_then(|site| site.params.get(position))
                    .cloned()
                    .unwrap_or_else(Ty::unknown);
                arg_types.push(callback_ty.clone());
                values.push(Value::new(
                    callback_ty,
                    ValueKind::Path(vec![format!("$cl_hooktramp__{}", callback.closure.id)]),
                ));
                continue;
            }
            // A view-element array argument adopts each temporary element's
            // backing in this frame, exactly as a view binding does: the
            // elements are views of their sources, so a temporary element's
            // backing must live until the call has read the array. A
            // conditionally evaluated argument keeps its element sources in
            // place instead: the backing's call must run only on the path the
            // guard reaches, so nothing is adopted before the guard.
            let value = if self.defer_move_outs == 0
                && matches!(value.kind, ValueKind::ArrayLit { .. })
                && is_view_like(&value.ty)
            {
                self.adopt_view_backings(value)
            } else {
                value
            };
            let value = self.bind_member_receiver(value);
            // The argument's element locations settle at its own position, so
            // an indexed place argument's index update runs before a later
            // argument's pin instead of at the call's guards.
            let value = if pin_argument {
                self.pin_operand_location(value)
            } else {
                value
            };
            let position = values.len();
            let take = modes
                .as_ref()
                .and_then(|modes| modes.get(position))
                .is_some_and(|mode| *mode == Mode::Take);
            // A guarded operand keeps its existing deferred binding path; an
            // eager argument binds here, at its own position. The update pin
            // runs for every update-bearing argument: under a loop condition it
            // defers to the per-iteration fill.
            let eager_binding = self.defer_move_outs == 0
                && (!self.in_loop_condition || self.loop_condition_statements);
            // A `take` of a duplicable value copies, so it pins like any
            // value; only a moving `take` keeps its place.
            let moving_take =
                (take || keeps_place(position, &value.ty)) && self.lends_in_place(&value.ty, foreign);
            let lends_other = |own: usize| {
                modes.as_ref().is_some_and(|modes| modes.iter().enumerate().any(|(at, mode)| at != own && *mode == Mode::Borrow))
            };
            let reached = moving_take
                && modes.is_some()
                && self.taken_before_the_call(
                    &value,
                    receiver_points || lends_other(position),
                    args.iter().map(|arg| &arg.value).filter(|other| !std::ptr::eq(*other, &arg.value)),
                );
            let value = if reached {
                self.settle_taken_argument(value)
            } else if self.names_a_copied_array(&value) && self.lets_out_a_view_of(&value.ty, result, &operands) {
                value
            } else if pin_argument {
                if moving_take {
                    // A `take` argument moves to the callee, so the plain pin
                    // would hide the caller's slot; its ownership-safe
                    // binding (the move carrier or the argument temporary)
                    // runs here instead, before a later argument's update.
                    if eager_binding && modes.is_some() {
                        self.materialize_owned_argument(value, true)
                    } else {
                        value
                    }
                } else {
                    // A writable lend of a non-duplicable value is a place
                    // operand: the callee writes the caller's storage, so an
                    // order pin keeps only its location, never a copy. A lend
                    // of a duplicable value binds a copy, so it pins like any
                    // value.
                    let lend = modes
                        .as_ref()
                        .and_then(|modes| modes.get(position))
                        .is_some_and(|mode| *mode == Mode::Borrow)
                        && self.lends_in_place(&value.ty, foreign);
                    // A read-only lend (no `take`, no `borrow`) keeps a selected
                    // value owned by its place.
                    let read_lend = modes
                        .as_ref()
                        .and_then(|modes| modes.get(position))
                        .is_some_and(|mode| matches!(mode, Mode::None | Mode::Const));
                    let value = if lend && (value.ty.is_fixed_array() || !(pin_updates || pin_store)) {
                        value
                    } else if read_lend {
                        self.pin_lent_argument(value)
                    } else {
                        self.pin_update_value(value)
                    };
                    if eager_binding && modes.is_some() {
                        self.materialize_owned_argument(value, false)
                    } else {
                        value
                    }
                }
            } else {
                value
            };
            let value = if eager_operands {
                self.settle_argument_effect(value)
            } else {
                value
            };
            arg_types.push(value.ty.clone());
            values.push(value);
        }
        let resolved = if explicit.is_empty() {
            // A func-typed binding has no declared generic parameters, so no
            // type inference runs for its call even when a same-named module
            // function would infer one.
            if local_callee {
                Vec::new()
            } else {
                self.infer_call_types(&name, &arg_types).unwrap_or_default()
            }
        } else {
            explicit
        };
        // The argument modes and the places the arguments read are recorded
        // before the call's post-call move-outs are generated, so a check of
        // the emitted call can rebuild what each argument owed without
        // trusting them. An eagerly pinned moving `take` was already bound to
        // its carrier at its own position, so its operand names the carrier
        // (or nothing), not the caller's place.
        if let (Some(declared), Some(lowered)) = (&declared_modes, &modes) {
            let operands = values
                .iter()
                .map(|value| match &value.kind {
                    ValueKind::Place(place) => Some(place.clone()),
                    _ => None,
                })
                .collect();
            let call = ir::origins::CallOrigin {
                callee: name.clone(),
                ffi: matches!(self.resolved_callee(&name), Some(Callee::Ffi(_))),
                modes: declared.clone(),
                lowered: lowered.clone(),
                operands,
                at: self.builder.point(),
            };
            self.builder.origins_mut().calls.push(call);
        }
        if let Some(modes) = &modes {
            for (value, mode) in values.iter_mut().zip(modes) {
                let pending =
                    std::mem::replace(value, Value::new(Ty::unknown(), ValueKind::Aggregate));
                *value = self.materialize_owned_argument(pending, *mode == Mode::Take);
            }
        }
        // Every value position with a literal that needs a statement store is
        // bound to a temporary where it stands: a call argument or receiver
        // has no C value form for an order-mismatched literal, and materializing
        // it here keeps the written field order on every path.
        let mut value_literal = |value: Value| {
            if matches!(
                value.kind,
                ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. }
            ) && self.literal_fields_need_stores(&value)
            {
                self.materialize_guard_literal(value)
            } else if self.defer_move_outs > 0 {
                self.store_array_literal_arms(value)
            } else {
                value
            }
        };
        let receiver = receiver.map(&mut value_literal);
        for value in values.iter_mut() {
            let pending =
                std::mem::replace(value, Value::new(Ty::unknown(), ValueKind::Aggregate));
            *value = value_literal(pending);
        }
        LoweredCall {
            receiver,
            name,
            type_args: resolved,
            args: values,
            modes,
            instance_moves,
            hook: if hook_callbacks.is_empty() {
                None
            } else {
                let site = hook.expect("a materialized callback has a hook record");
                Some(LoweredHook {
                    callee: site.callee.clone(),
                    params: site.params.clone(),
                    modes: site.modes.clone(),
                    returns: site.returns.clone(),
                    callbacks: hook_callbacks,
                })
            },
        }
    }

    /// Wraps a lowered hook call in its generated wrapper.
    ///
    /// The wrapper takes the original arguments plus one environment pointer
    /// per capturing callback. The language-level call keeps the original
    /// modes, so a `take` argument still moves once; the environment extras
    /// sit beyond the mode list and own nothing. The wrapper record is pushed
    /// for the emitter, and the call names the wrapper by its number, under a
    /// name no program can write.
    pub(super) fn wrap_hook_call(&mut self, mut call: LoweredCall) -> LoweredCall {
        let Some(hook) = call.hook.take() else {
            return call;
        };
        let wrapper_name = format!("$cl_hookwrap__{}", hook.callbacks[0].closure.id);
        for callback in &hook.callbacks {
            // The environment value carries the deferred fill when the hook
            // sits in a conditionally evaluated operand, so settlement fills
            // it on the evaluated path only.
            call.args.push(callback.environment.clone());
        }
        call.name = wrapper_name.clone();
        call.type_args.clear();
        // A loop fixpoint and a deferred-exit re-check lower one call site
        // more than once; the generated wrapper is identical for every
        // lowering, so only the first record is kept.
        if self
            .hook_wrappers
            .iter()
            .any(|existing| existing.name == wrapper_name)
        {
            return call;
        }
        self.hook_wrappers.push(HookWrapper {
            name: wrapper_name,
            callee: hook.callee,
            params: hook.params,
            modes: hook.modes,
            returns: hook.returns,
            callbacks: hook
                .callbacks
                .iter()
                .map(|callback| HookCallback {
                    arg: callback.arg,
                    closure: callback.closure.clone(),
                    hook_id: callback.closure.id,
                })
                .collect(),
        });
        call
    }

    /// True when a view of an argument of type `array` may outlive the call: in
    /// the result, in a container that the call gets, lent or behind a pointer, in
    /// what a lambda captured, or behind a pointer of a module. `operands` has the
    /// type of each operand and whether it is lent for writing.
    pub(super) fn lets_out_a_view_of(&self, array: &Ty, result: &Ty, operands: &[(Ty, bool)]) -> bool {
        let table = &self.sema.table;
        let holds = |ty: &Ty| table.can_hold_ending_view(ty) && crate::ir::array_params::can_name(table, ty, array);
        let captured = |closure: &crate::types::ClosureTy| {
            let captures = self.sema.closures.get(&closure.id).map(|site| site.captures.as_slice());
            captures.is_none_or(|captures| captures.iter().any(|capture| capture.mode == crate::types::CaptureMode::WriteBorrow && holds(&capture.ty)))
        };
        holds(result)
            || operands.iter().any(|(ty, lent)| match &ty.kind {
                TyKind::Closure(closure) => captured(closure),
                TyKind::Raw(inner) => holds(inner),
                _ => *lent && !is_view(ty) && holds(ty),
            })
            || table.module_pointers().any(|ty| holds(ty))
    }

    /// True for an array whose lend binds a copy and that is a variable of this
    /// function or a part of one. Another call can release what lies behind a view
    /// or a pointer.
    pub(super) fn names_a_copied_array(&self, value: &Value) -> bool {
        value.ty.is_fixed_array() && self.sema.table.duplicable(&value.ty) && self.lies_in_a_variable(value)
    }

    /// True when `value` names a variable of the function, or a part of one that
    /// no view or pointer leads to.
    fn lies_in_a_variable(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => {
                let named = |binding: &super::flow::Binding| match (&place.base, &binding.base) {
                    (ir::PlaceBase::Local(name) | ir::PlaceBase::Param(name), None) => binding.ir_name == *name,
                    (base, Some(other)) => base == other,
                    _ => false,
                };
                self.bindings.iter().rposition(named).is_some_and(|id| self.stays_inside(id, &place.projections))
            }
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => !crate::ir::array_params::leaves(&base.ty) && self.lies_in_a_variable(base),
            _ => false,
        }
    }

    /// True when `path` from the binding `id` goes through no view or pointer. The
    /// element that a loop names lies where the loop's array does.
    fn stays_inside(&self, id: usize, path: &[ir::Projection]) -> bool {
        (0..path.len()).all(|steps| !crate::ir::array_params::leaves(&self.projected_type(id, &path[..steps])))
            && match &self.bindings[id].alias_root {
                Some(PlaceTarget::Local(root, path)) => self.stays_inside(*root, path),
                _ => true,
            }
    }

    /// True when a `take` or writable-lend operand of type `ty` keeps its
    /// place under an order pin instead of binding a copy: a value that is
    /// not duplicable or may own, and a fixed array lent to a `foreign`
    /// function, which writes what its address names.
    fn lends_in_place(&self, ty: &Ty, foreign: bool) -> bool {
        !self.sema.table.duplicable(ty) || self.maybe_owns(ty) || (foreign && ty.is_fixed_array())
    }

    /// True when an argument is filled by a statement before the call runs.
    ///
    /// Such an argument has no C value expression: a fixed-array value, an
    /// owning value with no place of its own, or a literal whose fields only
    /// stores can fill. The conservative literal answer keeps the simpler
    /// rule: a struct or array literal may need the statement store, and its
    /// fill runs at the argument's own position.
    pub(super) fn argument_needs_statement_position(&self, expr: &Expr) -> bool {
        let ty = self.ty(expr);
        if ty.is_fixed_array() && !is_place_expression(expr) {
            return true;
        }
        if !self.sema.table.duplicable(&ty)
            && !is_place_expression(expr)
            && !is_view(&ty)
            && !ty.is_unknown()
        {
            return true;
        }
        match &expr.kind {
            ExprKind::StructLiteral { .. } | ExprKind::ArrayLiteral { .. } => true,
            ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.argument_needs_statement_position(then_value)
                    || self.argument_needs_statement_position(else_value)
            }
            ExprKind::Cast { value, .. }
            | ExprKind::RawCast { value, .. }
            | ExprKind::Unsafe(value) => self.argument_needs_statement_position(value),
            _ => false,
        }
    }

    /// The identity-qualified spelling of a module-level func-global callee.
    ///
    /// A call whose callee is a whole module-level binding of function type
    /// reaches that binding, exactly as a read of it does, so its declaring
    /// module is spelled with the name. Two modules may export the same-named
    /// global, and the qualified spelling keeps the call on the binding the
    /// front end resolved instead of a name match. A function the caller's
    /// module declares or one of its imports binds is the callee instead; a
    /// function of the same simple name elsewhere is not in scope, so it never
    /// displaces the binding. A declared or `ffi` function, a library helper,
    /// a callable field, and a callee that names no whole binding yield
    /// `None`.
    fn func_global_callee_path(&self, callee: &Expr) -> Option<String> {
        // A function bound in the caller's module or by one of its imports
        // wins over a module-level value of the same written name. A
        // qualified path names its binding directly, so the same-named
        // function of another module cannot shadow it.
        if let ExprKind::Name(written) = &callee.kind {
            if self.function_in_scope(written) {
                return None;
            }
        }
        let ty = self.value_callee_global_type(callee)?;
        if !matches!(ty.kind, TyKind::Func(_)) {
            return None;
        }
        let id = match &callee.kind {
            ExprKind::Name(written) => self.resolve_global_id(written)?,
            ExprKind::Qualified(name) => {
                let global = crate::init_graph::resolve_global(self.loaded, self.module, name)?;
                ir::GlobalId::new(global.module, global.name)
            }
            _ => return None,
        };
        Some(format!("{}.{}", id.module, id.name))
    }

    /// The full name of the function an import alias binds, when a called
    /// name is such an alias.
    ///
    /// Later stages look a call up by its name, and a local of the function
    /// can have the alias's name without being in scope. The declaring
    /// module and the declared name cannot be mistaken for a local, and they
    /// name one declaration, so a generic function's instances are recorded
    /// under it. A name imported as it is declared keeps its spelling: a local
    /// that shares it takes another IR name.
    fn aliased_callee_path(&self, name: &str) -> Option<String> {
        if name.contains('.') || declared_function(self.module, name).is_some() || declared_ffi(self.module, name).is_some() {
            return None;
        }
        let binding = self.module.import(name).filter(|binding| !binding.poisoned && binding.original != name)?;
        let target = self.loaded.module(&binding.module)?;
        let declared = declared_function(target, &binding.original).is_some() || declared_ffi(target, &binding.original).is_some();
        declared.then(|| format!("{}.{}", binding.module, binding.original))
    }

    /// True when the caller's own module declares a function of the name, or
    /// one of the caller's imports binds the name to a function.
    ///
    /// The scope rule call resolution follows: a function bound in the
    /// caller's module or by its imports is the callee, while a function of
    /// the same simple name elsewhere is not in scope. An `ffi` declaration
    /// is a function for this purpose, matching the checker.
    fn function_in_scope(&self, name: &str) -> bool {
        let is_function = |decl: &crate::load::Decl| {
            matches!(
                decl.kind,
                crate::load::DeclKind::Func | crate::load::DeclKind::Ffi
            )
        };
        if self.module.decls.get(name).is_some_and(is_function) {
            return true;
        }
        self.module.import(name).is_some_and(|binding| {
            self.loaded
                .module(&binding.module)
                .and_then(|target| target.decls.get(&binding.original))
                .is_some_and(is_function)
        })
    }

    /// Infers the type arguments of a generic call from its argument types.
    ///
    /// Returns `None` when the callee is not generic or some parameter stays
    /// unbound; the emitter then treats the call as opaque rather than guessing.
    pub(super) fn infer_call_types(&self, name: &str, arg_types: &[Ty]) -> Option<Vec<Ty>> {
        let Some(Callee::User(decl)) = self.resolved_callee(name) else {
            return None;
        };
        if decl.type_params.is_empty() {
            return None;
        }
        let (declared, param_types) = self.declared_call_types(decl)?;
        crate::sema::call::infer_type_args(&declared, &param_types, arg_types)
    }

    /// Resolves formal types in the callee's module, before instantiation.
    fn declared_call_types(&self, decl: &FuncDecl) -> Option<(Vec<String>, Vec<Ty>)> {
        let declared: Vec<String> = decl.type_params.iter().map(|p| p.name.clone()).collect();
        // Resolve the declaration's own parameter types in its declaring
        // module, so the embedded library's `Box<T>` keeps the built-in meaning
        // even when a user module declares a struct named `Box`.
        let module = self.declaring_module(decl)?;
        let param_types: Vec<Ty> = decl
            .params
            .iter()
            .map(|param| {
                resolve_ty_folded(
                    &param.ty,
                    &declared,
                    &self.sema.table,
                    module,
                    self.loaded,
                )
            })
            .collect();
        Some((declared, param_types))
    }

    /// Uses the lend path for a String widened to a text view, including
    /// opaque member reads whose type is filled in by the enclosing instance.
    /// The caller still owns the backing, so argument binding must arrange
    /// its cleanup and the call must not clear its slot afterward.
    ///
    /// A formal that still names a type parameter is decided per instance:
    /// `take value: T` widens at `T = str` but transfers at `T = String`.
    /// Such an argument also takes the lend path, so a temporary gets an
    /// owner. The returned formal type, indexed like `modes`, lets the
    /// move-out clear that owner only at an instance whose formal type owns.
    ///
    /// The checker sees a `take`, so it ties no lifetime to the view. The
    /// String is lent only when the view cannot outlive the call: when the
    /// call gives the callee nowhere to keep it (see
    /// [`Self::widened_view_can_escape`]). Otherwise every argument keeps its
    /// `take`, and the String the view reads is never released (a leak, but
    /// never a dangling view).
    fn keep_widened_argument_owners(
        &self,
        modes: &mut [Mode],
        callable_params: Option<Vec<(Mode, Ty)>>,
        callable_type: Option<&Ty>,
        name: &str,
        explicit: &[Ty],
        actuals: &[Ty],
    ) -> Vec<Option<Ty>> {
        let mut instance_moves = vec![None; modes.len()];
        let backing = |ty: &Ty| {
            matches!(&ty.kind, TyKind::Handle(name) if name == "String")
                || ty.is_unknown()
                || ty.is_param()
        };
        if !actuals.iter().zip(modes.iter()).any(|(ty, mode)| {
            *mode == Mode::Take && backing(ty)
        }) {
            return instance_moves;
        }
        let (formals, returns) = match callable_params {
            Some(params) => (
                params.into_iter().map(|(_, ty)| ty).collect(),
                callable_type.and_then(|ty| match &ty.kind {
                    TyKind::Func(signature) => Some((*signature.returns).clone()),
                    _ => None,
                }),
            ),
            None => self.take_call_signature(name, explicit, actuals),
        };
        if self.widened_view_can_escape(modes, &formals, returns.as_ref()) && !self.lent_text_stays_in_body() {
            return instance_moves;
        }
        for (((mode, actual), formal), instance_move) in modes
            .iter_mut()
            .zip(actuals)
            .zip(formals)
            .zip(instance_moves.iter_mut())
        {
            if *mode != Mode::Take || !backing(actual) {
                continue;
            }
            if matches!(formal.kind, TyKind::Str | TyKind::StaticStr) {
                *mode = Mode::None;
            } else if matches!(&actual.kind, TyKind::Handle(name) if name == "String")
                && formal.is_param()
            {
                *mode = Mode::None;
                *instance_move = Some(formal);
            }
        }
        instance_moves
    }

    /// True when the callee could keep a view of a widened argument past the
    /// call. Views cannot be stored in a global, a declared struct field or a
    /// `borrow` view parameter, or returned bare (the checker rejects each),
    /// so the callee can keep one only:
    ///
    /// - in storage a writable (`borrow`) operand reaches, when its formal can
    ///   hold a view or a pointer: a receiver `Array<str>`, a container of
    ///   views, a type parameter;
    /// - through a raw pointer any operand's concrete formal can hold;
    /// - in its result, when the result type can hold a view or a pointer,
    ///   or is not known.
    ///
    /// `modes` are the declared modes, `formals` the formal types under the
    /// call's type arguments and `returns` its result type, where known.
    fn widened_view_can_escape(&self, modes: &[Mode], formals: &[Ty], returns: Option<&Ty>) -> bool {
        let table = &self.sema.table;
        let keeps = |ty: &Ty| table.can_hold_view(ty) || table.can_hold_pointer(ty);
        let operand = modes.iter().zip(formals).any(|(mode, formal)| match mode {
            Mode::Borrow => keeps(formal),
            // A generic callee cannot write through an opaque type parameter.
            _ => !formal.is_param() && table.can_hold_pointer(formal),
        });
        operand || returns.is_none_or(keeps)
    }

    /// True when everything a view lent here could be kept in dies by the
    /// time the lent String is released. The String a widened argument
    /// reads is held by a generated owner of the function's outermost scope,
    /// released when the function returns, after every scope's drops and
    /// `defer` blocks: nothing outlives that point except what the function
    /// hands back, so a view kept in this body's own storage cannot dangle
    /// when the body:
    ///
    /// - is not a lambda body, whose `[borrow]` captures outlive it;
    /// - is not inside a loop or a loop condition, where the String is
    ///   released on the next pass while storage from before the loop lives
    ///   on;
    /// - returns a type that can hold neither a view nor a pointer;
    /// - has no `borrow` parameter that can hold a view or a pointer, and no
    ///   parameter whose concrete type can hold a pointer;
    /// - evaluates no expression whose type can hold a pointer. A pointer can
    ///   reach storage that outlives the body wherever it comes from (a
    ///   module-level `raw` binding, a call result, an address, a cast), and
    ///   whatever reaches through it, a dereference here or a callee handed
    ///   it, first evaluates it as such an expression.
    fn lent_text_stays_in_body(&self) -> bool {
        let table = &self.sema.table;
        let keeps = |ty: &Ty| table.can_hold_view(ty) || table.can_hold_pointer(ty);
        if self.lambda_depth > 0
            || self.in_loop_condition
            || self.in_loop_condition_check
            || self.exits.iter().any(|frame| frame.continue_block.is_some())
            || keeps(&self.returns)
        {
            return false;
        }
        let parameters = self.decl.params.iter().all(|param| {
            let ty = self.resolve(&param.ty);
            match param.mode {
                Mode::Borrow => !keeps(&ty),
                _ => ty.is_param() || !table.can_hold_pointer(&ty),
            }
        });
        let mut pointer = false;
        super::sequencing::visit_block_exprs(&self.decl.body, &mut |expr| {
            pointer |= self
                .sema
                .expr_types
                .get(&(expr as *const Expr as usize))
                .is_some_and(|ty| !ty.is_param() && table.can_hold_pointer(ty));
        });
        parameters && !pointer
    }

    /// Resolves the formal types and the result type of a named call that
    /// might widen an owned take argument. Inference uses the arguments
    /// before any ownership binding.
    fn take_call_signature(&self, name: &str, explicit: &[Ty], actuals: &[Ty]) -> (Vec<Ty>, Option<Ty>) {
        match self.resolved_callee(name) {
            Some(Callee::User(decl)) => {
                let Some((params, formals)) = self.declared_call_types(decl) else {
                    return (Vec::new(), None);
                };
                let inferred;
                let bindings = if explicit.is_empty() && !params.is_empty() {
                    inferred = crate::sema::call::infer_type_args(&params, &formals, actuals);
                    inferred.as_deref().unwrap_or_default()
                } else {
                    explicit
                };
                let returns = self.declaring_module(decl).map(|module| {
                    let declared = resolve_ty_folded(&decl.returns, &params, &self.sema.table, module, self.loaded);
                    substitute_instance(&declared, &params, bindings)
                });
                let formals = formals.iter().map(|ty| substitute_instance(ty, &params, bindings)).collect();
                (formals, returns)
            }
            Some(Callee::Ffi(signature)) => (
                signature.params.iter().map(|param| self.resolve(&param.ty)).collect(),
                Some(self.resolve(&signature.returns)),
            ),
            _ => (Vec::new(), None),
        }
    }

    /// The module that declares the function `decl`.
    ///
    /// A callee's own types must be resolved where it is declared: its type
    /// parameters and the names it imports mean what they mean there, not at
    /// the call site.
    pub(super) fn declaring_module(&self, decl: &FuncDecl) -> Option<&'a crate::load::Module> {
        self.loaded.modules.values().find(|module| {
            module
                .items
                .iter()
                .any(|item| matches!(item, Item::Func(candidate) if std::ptr::eq(candidate, decl)))
        })
    }

    /// The structural extent a dot-`len` receiver names, when it names one.
    ///
    /// The receiver of `xs.len()` is a fixed array exactly when its own type
    /// says so; the length is then a compile-time constant and nothing is
    /// bound or evaluated.
    fn structural_len_extent(&self, callee: &Expr) -> Option<usize> {
        match &callee.kind {
            ExprKind::Member { base, .. } => fixed_array_extent(&self.ty(base)),
            ExprKind::Qualified(name) => self.qualified_structural_len(name),
            _ => None,
        }
    }

    /// Lowers a compiler-known intrinsic call, when the callee names one.
    ///
    /// The view builders `rawSlice`, `rawStr`, and `slice` become an intrinsic
    /// value so the emitter can spell the view struct and place the bounds
    /// guard. The dot-call `xs.len()` is the receiver-taking spelling of the
    /// `len` intrinsic, so its receiver becomes the intrinsic's argument.
    /// Returns `None` for every other call, which stays an ordinary call.
    pub(super) fn lower_intrinsic_call(
        &mut self,
        callee: &'a Expr,
        type_args: &'a [crate::ast::Type],
        args: &'a [Arg],
    ) -> Option<(Ty, ValueKind)> {
        let written = self.callee_name(callee)?;
        // An imported alias names its original declaration. The intrinsic
        // resolver keys on the declaration name, while the shadow check still
        // uses the written spelling so an alias to a user function keeps its
        // own symbol.
        let resolved = if written.contains('.') {
            written.clone()
        } else {
            self.module
                .import(&written)
                .filter(|binding| !binding.poisoned)
                .map(|binding| binding.original.clone())
                .unwrap_or_else(|| written.clone())
        };
        // A module-qualified spelling keeps its declaration identity for the
        // shadow check, while the compiler-known helper is named by its last
        // segment.
        let name = resolved
            .rsplit_once('.')
            .map(|(_, simple)| simple.to_owned())
            .unwrap_or_else(|| resolved.clone());
        // Only the compiler-known helper lowers as an intrinsic. A user or
        // `ffi` declaration that happens to share the name must resolve to its
        // own symbol, never be silently replaced by the built-in lowering.
        for candidate in [&written, &resolved] {
            if matches!(
                self.resolved_callee(candidate),
                Some(Callee::User(_)) | Some(Callee::Ffi(_))
            ) {
                return None;
            }
        }
        // A callable field shadows the built-in name too: `h.len(5)` is a call
        // through the field, not the length intrinsic.
        if let Some(field_ty) = self.callee_field_type(callee) {
            if matches!(field_ty.kind, TyKind::Func(_) | TyKind::Param(_)) {
                return None;
            }
        }
        // A func-typed local or module binding named like a view builder is a
        // call through its value, not the compiler intrinsic.
        if self
            .func_binding_callee(callee)
            .is_some_and(|id| matches!(self.bindings[id].ty.kind, TyKind::Func(_) | TyKind::Param(_)))
        {
            return None;
        }
        if self
            .value_callee_global_type(callee)
            .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Param(_)))
        {
            return None;
        }
        if self
            .recorded_ty(callee)
            .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Param(_)))
        {
            return None;
        }
        if name == "len" && type_args.is_empty() {
            // A fixed array's `len` is its structural extent: the length is a
            // compile-time constant, so nothing is bound and the receiver
            // reads no storage.
            if let Some(extent) = self.structural_len_extent(callee) {
                if let ExprKind::Member { base, .. } = &callee.kind {
                    if !super::is_pure_place(base) {
                        if matches!(base.kind, ExprKind::Call { .. }) {
                            let value = self.lower_value(base);
                            let value = self.materialize_guard_operand(value);
                            return Some((
                                Ty::usize_ty(),
                                ValueKind::Len {
                                    value: Box::new(value),
                                    form: crate::ir::LenForm::Extent(extent),
                                },
                            ));
                        }
                        if self.defer_move_outs == 0 && !self.in_loop_condition {
                            self.evaluate_len_operand_effects(base);
                        } else {
                            // The receiver is evaluated only on the path that
                            // reaches this dot call: carry its bounds checks
                            // and effects in a deferred discard value, exactly
                            // as the free `len(expr)` spelling does.
                            let effects = self.lower_len_operand_effects_value(base);
                            return Some((
                                Ty::usize_ty(),
                                ValueKind::Len {
                                    value: Box::new(effects),
                                    form: crate::ir::LenForm::Extent(extent),
                                },
                            ));
                        }
                    }
                }
                return Some((Ty::usize_ty(), ValueKind::Int(extent as i128)));
            }
            // A qualified free call (`mod.len(value)`) takes its argument
            // directly; the dot spelling (`xs.len()`) takes the receiver.
            if !self.is_dot_call(callee) {
                // A fixed-array place has a structural extent: folding it
                // reads no storage. Skipping the lowering keeps an
                // otherwise-unused local unused, so the emitter still marks
                // it and the strict C build stays warning-free. A call or
                // literal is still lowered because it may have effects or
                // own a temporary.
                if let Some(arg) = args.first() {
                    if let Some(extent) = fixed_array_extent(&self.ty(&arg.value)) {
                        if super::is_pure_place(&arg.value) {
                            return Some((Ty::usize_ty(), ValueKind::Int(extent as i128)));
                        }
                        // A call operand may have effects. Lower it through
                        // the guard materialization so a conditional or
                        // short-circuit operand runs only on the path that
                        // reaches this expression, and an owning result is
                        // released there. The emitter reads the extent from
                        // the fixed-array type.
                        //
                        // A conditional, array literal, or run-time index is
                        // evaluated effects-only: a fresh arm or element is
                        // discarded path-aware, while a caller place is never
                        // moved by the structural fold. The evaluated position
                        // must be unconditional; a conditionally evaluated
                        // operand keeps the fold and its effects are the
                        // recorded residual.
                        if matches!(arg.value.kind, ExprKind::Call { .. }) {
                            let value = self.lower_value(&arg.value);
                            let value = self.materialize_guard_operand(value);
                            return Some((
                                Ty::usize_ty(),
                                ValueKind::Len {
                                    value: Box::new(value),
                                    form: crate::ir::LenForm::Extent(extent),
                                },
                            ));
                        }
                        // A conditional, array literal, or run-time index
                        // has effects the extent fold would drop. In an
                        // unconditional position, discard the operand first
                        // so the effects run at this point and only the
                        // selected arm or elements evaluate. A statement in a
                        // conditionally evaluated position would run on a path
                        // that skips the call, so that shape keeps the fold.
                        if self.defer_move_outs == 0 && !self.in_loop_condition {
                            self.evaluate_len_operand_effects(&arg.value);
                        }
                        return Some((Ty::usize_ty(), ValueKind::Int(extent as i128)));
                    }
                }
                let unresolved = args.first().is_some_and(|arg| {
                    crate::ir::LenForm::for_type(&self.ty(&arg.value))
                        == crate::ir::LenForm::Unresolved
                });
                if unresolved {
                    self.suppress_scalar_settlement += 1;
                }
                let value = match args.first() {
                    Some(arg) => self.lower_value(&arg.value),
                    None => Value::new(Ty::unknown(), ValueKind::Aggregate),
                };
                if unresolved {
                    self.suppress_scalar_settlement -= 1;
                }
                let value_ty = value.ty.clone();
                if let Some(arg) = args.first() {
                    if value_ty.nullable || matches!(value_ty.kind, TyKind::CString) {
                        self.check_nonnull_expr(&arg.value, callee.span);
                    }
                    let base = self.plain_binding(&arg.value).map(|(id, _)| {
                        self.bindings[id].name.clone()
                    });
                    let narrowed = self.expr_is_narrowed(&arg.value);
                    self.record_len_operand(&value_ty, arg.value.span, narrowed, base);
                }
                let value = self.bind_intrinsic_argument(value);
                let form = crate::ir::LenForm::for_type(&value.ty);
                return Some((
                    Ty::usize_ty(),
                    ValueKind::Len {
                        value: Box::new(value),
                        form,
                    },
                ));
            }
            // `xs.len()` is the dot-call spelling of `len(xs)`; the receiver
            // becomes the intrinsic's argument. The intrinsic borrows the
            // receiver, so an ownerless owned result needs the caller-side
            // binding its cleanup uses.
            let receiver = self.lower_dot_receiver(callee)?;
            let receiver_ty = receiver.ty.clone();
            let mut base = None;
            let mut narrowed = false;
            match &callee.kind {
                ExprKind::Member { base: receiver_base, .. } => {
                    base = self
                        .plain_binding(receiver_base)
                        .map(|(id, _)| self.bindings[id].name.clone());
                    narrowed = self.expr_is_narrowed(receiver_base);
                }
                ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                    let method = name.segments.len() - 1;
                    let head = &name.segments[0];
                    if let Some(id) = self.lookup(head) {
                        let projections: Vec<ir::Projection> = name.segments[1..method]
                            .iter()
                            .map(|segment| ir::Projection::Field(segment.clone()))
                            .collect();
                        narrowed = self.state.place(id).is_narrowed(&projections);
                        base = Some(self.bindings[id].name.clone());
                    } else if let Some((global, fields)) =
                        self.dotted_global(&name.segments[..method])
                    {
                        let projections: Vec<ir::Projection> = fields
                            .iter()
                            .map(|field| ir::Projection::Field(field.clone()))
                            .collect();
                        narrowed = self
                            .state
                            .global_narrowed
                            .contains(&(global.clone(), projections));
                        base = Some(global.name.clone());
                    }
                }
                _ => {}
            }
            self.record_len_operand(&receiver_ty, callee.span, narrowed, base);
            let receiver = self.bind_intrinsic_argument(receiver);
            let form = crate::ir::LenForm::for_type(&receiver.ty);
            return Some((
                Ty::usize_ty(),
                ValueKind::Len {
                    value: Box::new(receiver),
                    form,
                },
            ));
        }
        if name != "rawSlice" && name != "rawStr" && name != "slice" {
            return None;
        }
        let explicit: Vec<Ty> = type_args.iter().map(|arg| self.resolve(arg)).collect();
        // The arguments run left to right, exactly as a call's do: one that a
        // later argument could observe or change is pinned where it stands
        // (`slice(xs, lo, next())` reads `lo` before `next` runs).
        let operands: Vec<(&Expr, Option<Mode>)> = args.iter().map(|arg| (&arg.value, None)).collect();
        let pins = self.operand_pins(&operands);
        let mut lowered: Vec<Value> = Vec::with_capacity(args.len());
        for (index, (arg, pin)) in args.iter().zip(pins).enumerate() {
            self.view_source_conditional = name == "slice" && index == 0 && projects_conditional(&arg.value);
            let value = self.lower_value(&arg.value);
            let eager = self.defer_move_outs == 0 && (!self.in_loop_condition || self.loop_condition_statements);
            let value = match index {
                0 if name == "slice" && eager => self.settle_view_source(value),
                0 if name == "slice" => self.bind_view_source(value),
                _ => value,
            };
            // The view's source is lent to the view, not copied: a pin keeps
            // only the location of a fixed array, whose storage the view must
            // point into.
            // A chosen or literal source of a view that may be skipped keeps its
            // form: it settles before the bounds, on the path that takes the view.
            let deferred = name == "slice" && index == 0 && !eager && self.is_built_array(&value);
            let value = if deferred {
                self.store_array_literal_arms(value)
            } else if pin && value.ty.is_fixed_array() {
                // A part of a fresh value is storage only once its root is
                // stored.
                let value = if Self::names_storage(&value) { value } else { self.bind_fixed_array_root(value) };
                self.pin_operand_location(value)
            } else if pin {
                let value = self.pin_operand_location(value);
                self.pin_update_value(value)
            } else {
                value
            };
            lowered.push(value);
        }
        if name == "slice" {
            // The slice guard and the slice builder both read the source and
            // the two offsets, so a side-effecting one is stored once. A
            // projection of a fresh owning root binds the root first, so the
            // root's other fields release on the path that evaluates the slice.
            for (index, value) in lowered.iter_mut().enumerate() {
                if index == 0 && self.is_built_array(value) {
                    continue;
                }
                let pending = std::mem::replace(value, Value::new(Ty::unknown(), ValueKind::Aggregate));
                let pending = self.bind_member_receiver(pending);
                let pending = self.materialize_guard_operand(pending);
                // A view source keeps its deferred fill: settling it into a
                // temporary would hide the backing owner from the view's loan
                // walk. Scalar offsets settle so the planned condition and the
                // slice builder read one pure value.
                let keep_deferred = index == 0
                    && (is_view_like(&pending.ty) || pending.ty.is_unknown());
                *value = if keep_deferred {
                    pending
                } else {
                    self.settle_projection_base(pending)
                };
            }
        }
        // The view's element is one step of iteration over the source: whole
        // rows for a multi-extent source, the scalar for a single-extent one.
        let source_element = lowered
            .first()
            .map(|value| self.materialized_ty(value).iterated_element());
        // An explicit type argument fixes the view's element, so it must name
        // the source's element exactly. The `slice` intrinsic is registered
        // without a declared signature, so the agreement check runs here, at
        // the call site, and reports the ordinary implicit-conversion error.
        if name == "slice" {
            if let (Some(explicit_ty), Some(source)) = (explicit.first(), lowered.first()) {
                if let Some(source_element) = &source_element {
                    if !source_element.is_unknown() && explicit_ty != source_element {
                        if self.report_diagnostics {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    "E10200",
                                    format!(
                                        "cannot convert '{}' to '{}' implicitly",
                                        self.materialized_ty(source).display(),
                                        view_type(explicit_ty.clone()).display()
                                    ),
                                    type_args[0].span,
                                )
                                .with_help("use an explicit cast `T(expr)`"),
                            );
                        }
                    }
                }
            }
        }
        if name == "slice"
            && lowered.len() >= 3
            && self.defer_move_outs == 0
            && !self.in_loop_condition
        {
            // The view points into the storage a fixed-array source names.
            let first = usize::from(Self::names_array_storage(&lowered[0]));
            for value in lowered.iter_mut().take(3).skip(first) {
                let pending =
                    std::mem::replace(value, Value::new(Ty::unknown(), ValueKind::Aggregate));
                *value = self.purify_division_operand(pending);
            }
            self.emit(Statement::Check {
                code: crate::ir::CheckCode::Bounds,
                operands: crate::ir::CheckOperands::SliceRange {
                    source: Self::range_check_source(&lowered[0]),
                    lo: lowered[1].clone(),
                    hi: lowered[2].clone(),
                },
            });
        }
        let type_arg = explicit
            .first()
            .cloned()
            .or_else(|| source_element.filter(|element| !element.is_unknown()))
            .or_else(|| match &lowered.first()?.ty.kind {
                TyKind::Raw(inner) => Some((**inner).clone()),
                _ => None,
            });
        let is_raw_str = name == "rawStr";
        let result = if is_raw_str {
            Ty {
                kind: TyKind::Str,
                nullable: false,
            }
        } else {
            view_type(type_arg.clone().unwrap_or_else(Ty::unknown))
        };
        if is_raw_str || name == "rawSlice" {
            let pointer = lowered
                .first()
                .cloned()
                .unwrap_or_else(|| Value::new(Ty::unknown(), ValueKind::Aggregate));
            let length = lowered
                .get(1)
                .cloned()
                .unwrap_or_else(|| Value::new(Ty::usize_ty(), ValueKind::Int(0)));
            let kind = if is_raw_str {
                crate::ir::RawViewKind::Str
            } else {
                crate::ir::RawViewKind::Slice
            };
            let element = if is_raw_str {
                Ty::unknown()
            } else {
                type_arg.unwrap_or_else(Ty::unknown)
            };
            return Some((
                result,
                ValueKind::RawView {
                    kind,
                    element,
                    pointer: Box::new(pointer),
                    length: Box::new(length),
                },
            ));
        }
        if name == "slice" {
            let mut args = lowered.into_iter();
            let source = args
                .next()
                .unwrap_or_else(|| Value::new(Ty::unknown(), ValueKind::Aggregate));
            let lo = args
                .next()
                .unwrap_or_else(|| Value::new(Ty::usize_ty(), ValueKind::Int(0)));
            let hi = args
                .next()
                .unwrap_or_else(|| Value::new(Ty::usize_ty(), ValueKind::Int(0)));
            let form = crate::ir::SliceForm::for_type(&source.ty);
            let element = type_arg.unwrap_or_else(Ty::unknown);
            return Some((
                result,
                ValueKind::SliceView {
                    source: Box::new(source),
                    lo: Box::new(lo),
                    hi: Box::new(hi),
                    element,
                    form,
                },
            ));
        }
        // Every accepted view-builder spelling returned above; a rejected
        // spelling is left on the ordinary-call path.
        let _ = (result, name, lowered, type_arg);
        None
    }

    /// The declaration a written callee name resolves to, by scope.
    ///
    /// The written name resolves the way the checker resolves it: the caller's
    /// own module first, then an import binding under its original name, and
    /// only then the program-wide simple-name map. A module-qualified name is
    /// resolved exactly instead: its leading segments name the module and its
    /// last segment the declaration there, so a same-named function of the
    /// caller's module never displaces it. Every mode and ownership judgment of
    /// the call reads this one resolution, so an aliased or same-named spelling
    /// judges exactly like its plain twin.
    pub(super) fn resolved_callee(&self, name: &str) -> Option<Callee<'a>> {
        if let Some((module, simple)) = name.rsplit_once('.') {
            let reached = self.loaded.path_reaches(&self.module.name, module, simple);
            if let Some(target) = self.loaded.module(module).filter(|_| reached) {
                if let Some(decl) = declared_function(target, simple) {
                    return Some(Callee::User(decl));
                }
                if let Some(signature) = declared_ffi(target, simple) {
                    return Some(Callee::Ffi(signature));
                }
            }
        }
        if let Some(decl) = declared_function(self.module, name) {
            return Some(Callee::User(decl));
        }
        if let Some(signature) = declared_ffi(self.module, name) {
            return Some(Callee::Ffi(signature));
        }
        if let Some(binding) = self.module.import(name) {
            if !binding.poisoned {
                if let Some(target) = self.loaded.module(&binding.module) {
                    if let Some(decl) = declared_function(target, &binding.original) {
                        return Some(Callee::User(decl));
                    }
                    if let Some(signature) = declared_ffi(target, &binding.original) {
                        return Some(Callee::Ffi(signature));
                    }
                }
            }
        }
        self.program.callee(name)
    }

    /// The declared parameter modes of a known user or `ffi` function.
    pub(super) fn callee_modes(&self, name: &str) -> Option<Vec<Mode>> {
        match self.resolved_callee(name) {
            Some(Callee::User(decl)) => Some(decl.params.iter().map(|param| param.mode).collect()),
            Some(Callee::Ffi(signature)) => {
                Some(signature.params.iter().map(|param| param.mode).collect())
            }
            _ => None,
        }
    }

    /// The `take` arguments whose pointee the callee consumes.
    ///
    /// A `take` argument that reads through a raw pointer names no place the
    /// ordinary move-out can empty, so its value travels here and the emitter
    /// empties the pointee through the pointer after the call, exactly as the
    /// store source is emptied. A projected member (`(*p).name`) records the
    /// member value, not the whole pointee, so the emitter empties only the
    /// selected member and the pointee's sibling fields stay owned. A
    /// duplicable pointee copies and the emitted emptying is a no-op.
    ///
    /// An argument listed in `instance_moves` carries the callee's formal
    /// type instead, so the emptying happens only at an instance where that
    /// type owns storage, exactly as for a place argument.
    pub(super) fn take_pointee_move_outs(
        &self,
        modes: Option<&[Mode]>,
        instance_moves: &[Option<Ty>],
        args: &[Value],
    ) -> Vec<Value> {
        let Some(modes) = modes else {
            return Vec::new();
        };
        let mut values = Vec::new();
        for (index, (arg, mode)) in args.iter().zip(modes).enumerate() {
            if !deref_rooted(arg) {
                continue;
            }
            if let Some(formal) = instance_moves.get(index).cloned().flatten() {
                let mut value = arg.clone();
                value.ty = formal;
                values.push(value);
            } else if *mode == Mode::Take {
                values.push(arg.clone());
            }
        }
        values
    }

    /// The places a call moves out of through non-duplicable `take` arguments.
    ///
    /// The modes are the callee's declared parameter modes: a module or `ffi`
    /// callee's from its declaration, and a value callee's — a `func`-typed
    /// binding, field, call result, or module global — from its own signature.
    /// A duplicable `take`
    /// argument is copied, so the caller keeps its value; a handle or
    /// aggregate is moved and its place must be emptied after the call. A
    /// plain place is the caller's binding; a conditional argument (or any
    /// materialized operand) travels through a compiler temporary, and the
    /// caller's copy of the value in that temporary is emptied the same way
    /// once the callee owns it. A fresh call result already transfers
    /// ownership and has no caller storage to clear.
    ///
    /// An argument listed in `instance_moves` was lowered on the lend path
    /// because its transfer depends on the enclosing generic instance. Its
    /// move-out place carries the callee's formal type, so the emitter
    /// clears the caller's owner only where that type owns storage.
    pub(super) fn take_move_out_places(
        &self,
        modes: Option<&[Mode]>,
        instance_moves: &[Option<Ty>],
        args: &[Value],
    ) -> Vec<Place> {
        let Some(modes) = modes else {
            return Vec::new();
        };
        let mut places = Vec::new();
        for (index, (arg, mode)) in args.iter().zip(modes).enumerate() {
            if let Some(formal) = instance_moves.get(index).cloned().flatten() {
                // A pointee read is emptied by `take_pointee_move_outs`.
                if !deref_rooted(arg) {
                    if let Some(mut place) = self.argument_place(arg) {
                        place.ty = formal;
                        places.push(place);
                    }
                }
                continue;
            }
            // A maybe-owning argument travels as a move for an owning instance
            // and as a copy for a duplicable one; the emitted move-out chooses
            // by the substituted type. An argument recorded with an unknown
            // type takes the same route: its substituted shape may own once
            // the instance is known, so the move-out is emitted and the
            // emptied check decides per instance.
            let maybe_owning = self.maybe_owns(&arg.ty) || arg.ty.is_unknown();
            if *mode != Mode::Take
                || (self.sema.table.duplicable(&arg.ty) && !maybe_owning)
            {
                continue;
            }
            if let Some(place) = self.argument_place(arg) {
                places.push(place);
            }
        }
        places
    }

    /// The caller storage an argument value occupies, if it has any.
    ///
    /// A plain place is the caller's binding; a materialized operand lives in
    /// its named destination or compiler temporary. A projected place rooted
    /// in caller storage (`p.v`, `xs[0]`) counts too, while a projection over
    /// a fresh call result has no caller storage.
    fn argument_place(&self, arg: &Value) -> Option<Place> {
        if let Some(fill) = self.pending_fill_at(arg) {
            return Some(self.pending_target_place(fill, &arg.ty));
        }
        match &arg.kind {
            ValueKind::Place(place) => Some(place.clone()),
            ValueKind::Temp(temp) => Some(Place {
                base: ir::PlaceBase::Temp(*temp),
                projections: Vec::new(),
                ty: arg.ty.clone(),
            }),
            _ => self.value_place(arg),
        }
    }

}

/// A call lowered for the IR: its callable value, symbol name, concrete type
/// arguments, and arguments.
pub(super) struct LoweredCall {
    /// The `func`-typed field that is called, when the callee is a field.
    pub receiver: Option<Value>,
    /// Simple name of the callee, for symbol resolution.
    pub name: String,
    /// Concrete type arguments of a generic call.
    pub type_args: Vec<Ty>,
    /// Lowered arguments in source order.
    pub args: Vec<Value>,
    /// The argument modes used for lowering, when this call has any.
    ///
    /// A module or `ffi` callee's modes come from its declaration; a value
    /// callee's — a `func`-typed binding, field, call result, or module
    /// global — from its own signature. The modes drive the argument
    /// materialization and the post-call move-outs, so a value call treats
    /// its owned temporary arguments and `take` arguments exactly like a
    /// module call's. Widening a String to a view uses the lend path even
    /// when the declared mode is `take`.
    pub modes: Option<Vec<Mode>>,
    /// The callee's formal type for each argument whose transfer is decided
    /// at the enclosing generic instance, indexed like `args`; empty when
    /// the call has none.
    ///
    /// Such an argument is lowered on the lend path. Its move-out place
    /// carries this type, so an instance that widens the String to a view
    /// keeps the caller's owner, while an owning instance clears it.
    pub instance_moves: Vec<Option<Ty>>,
    /// The materialized callbacks of a synchronous C hook call, when the call
    /// has any. The caller renames the call to the generated wrapper and
    /// appends one environment value per callback.
    pub hook: Option<LoweredHook>,
}

/// The materialized callbacks of one synchronous C hook call.
pub(super) struct LoweredHook {
    /// The original `ffi` C symbol.
    pub callee: String,
    /// The original `ffi` parameter types.
    pub params: Vec<Ty>,
    /// The original `ffi` parameter modes.
    pub modes: Vec<Mode>,
    /// The checked result type.
    pub returns: Ty,
    /// The callbacks in argument order.
    pub callbacks: Vec<LoweredHookCallback>,
}

/// One capturing callback whose environment is materialized at its position.
pub(super) struct LoweredHookCallback {
    /// The callback's argument position.
    pub arg: usize,
    /// The capturing closure's type.
    pub closure: crate::types::ClosureTy,
    /// The materialized closure value.
    ///
    /// An eager context holds a plain temporary; a conditionally evaluated
    /// operand holds a deferred fill that settlement emits on the evaluated
    /// path. The value itself is appended as the wrapper's environment
    /// argument, so dropping it would leave the temporary unfilled.
    pub environment: Value,
}

/// The `func` declaration a module declares under a name.
fn declared_function<'a>(module: &'a crate::load::Module, name: &str) -> Option<&'a FuncDecl> {
    module.items.iter().find_map(|item| match item {
        crate::ast::Item::Func(decl) if decl.name == name => Some(decl),
        _ => None,
    })
}

/// The `ffi` signature a module declares under a name.
fn declared_ffi<'a>(
    module: &'a crate::load::Module,
    name: &str,
) -> Option<&'a crate::ast::FuncSignature> {
    module.items.iter().find_map(|item| match item {
        crate::ast::Item::Ffi(block) => block.decls.iter().find(|decl| decl.name == name),
        _ => None,
    })
}

/// True when evaluating the expression can change program state.
///
/// A call, an intrinsic, an assignment, or an update has an effect; every
/// other form is effectful only when one of its parts is. The predicate is
/// conservative: a pure intrinsic still counts, so an earlier argument that
/// could be skipped never folds into the later argument's fill.
pub(super) fn expression_has_effects(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Call { .. }
        | ExprKind::IntrinsicCall { .. }
        | ExprKind::Assign { .. } => true,
        ExprKind::Unary { op, operand } => op.is_update() || expression_has_effects(operand),
        ExprKind::Binary { left, right, .. } => {
            expression_has_effects(left) || expression_has_effects(right)
        }
        ExprKind::Cast { value, .. }
        | ExprKind::RawCast { value, .. }
        | ExprKind::Unsafe(value) => expression_has_effects(value),
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            expression_has_effects(condition)
                || expression_has_effects(then_value)
                || expression_has_effects(else_value)
        }
        ExprKind::Member { base, .. } => expression_has_effects(base),
        ExprKind::Index { base, index } => {
            expression_has_effects(base) || expression_has_effects(index)
        }
        ExprKind::StructLiteral { fields, .. } => {
            fields.iter().any(|field| expression_has_effects(&field.value))
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().any(expression_has_effects)
                || fill.as_deref().is_some_and(expression_has_effects)
        }
        ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
            crate::ast::TemplatePiece::Placeholder(inner) => expression_has_effects(inner),
            crate::ast::TemplatePiece::Literal(_) => false,
        }),
        ExprKind::Int(_, _)
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Name(_)
        | ExprKind::Qualified(_)
        | ExprKind::Lambda { .. }
        | ExprKind::Error => false,
    }
}

/// True when the expression names storage rather than producing a value.
fn is_place_expression(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Name(_) | ExprKind::Qualified(_) => true,
        ExprKind::Member { base, .. } => is_place_expression(base),
        ExprKind::Index { base, index } => {
            is_place_expression(base) && !expression_has_effects(index)
        }
        ExprKind::Cast { value, .. } | ExprKind::Unsafe(value) => is_place_expression(value),
        _ => false,
    }
}

/// True for a conditional, or a field or element of one.
fn projects_conditional(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Conditional { .. } => true,
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => projects_conditional(base),
        _ => false,
    }
}
