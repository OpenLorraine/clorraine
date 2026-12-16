//! Expression lowering and temporary materialization for the ownership stage.
//!
//! The lowering turns a typed expression into the typed control-flow IR value
//! the emitter renders. A side-effecting guarded operand is stored in a
//! compiler temporary so the guard and the operation read the same value, and
//! an owned call result the callee only borrows is bound to a scope local so
//! the scope cleanup releases it.

use super::place::deref_rooted;
use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Lowers a call the checker resolved as an enum or handle conversion.
    ///
    /// The checker records the exact call nodes it typed as a cast after
    /// applying its value-shadow rule, so a local, module function, global, or
    /// import with the same written name keeps the call path. The argument
    /// takes the same float-guard materialization a scalar cast uses, so a
    /// later `E11212` check reads a stored operand once.
    fn lower_type_name_cast(
        &mut self,
        site: usize,
        args: &'a [crate::ast::Arg],
        ty: &Ty,
    ) -> Option<ValueKind> {
        if !self.sema.type_casts.contains(&site) || ty.is_unknown() {
            return None;
        }
        if args.len() != 1 {
            return None;
        }
        let inner = self.lower_value(&args[0].value);
        let inner_ty = self.ty(&args[0].value);
        let inner = if ty.is_integer() && inner_ty.is_numeric() && !inner_ty.is_integer() {
            self.materialize_guard_operand(inner)
        } else {
            inner
        };
        Some(ValueKind::Cast {
            to: ty.display(),
            value: Box::new(inner),
        })
    }

    /// Lowers a `boxAlloc<T>()` call to the generated allocation helper.
    ///
    /// The helper is emitted per concrete element type; its name carries the
    /// element key, and the call carries the element in its type arguments so
    /// the emitter's Box-element walk records it.
    fn lower_box_alloc(&self, callee: &Expr, ty: &Ty) -> Option<ValueKind> {
        let ExprKind::Name(name) = &callee.kind else {
            return None;
        };
        if name != "boxAlloc" {
            return None;
        }
        // A local, parameter, module binding, or import alias may shadow the
        // intrinsic spelling; only the intrinsic declaration lowers to the
        // generated helper. The declaration itself is an `Intrinsic`, so it is
        // the one module binding that stays allowed.
        if self.lookup("boxAlloc").is_some() || self.module.import("boxAlloc").is_some() {
            return None;
        }
        if let Some(decl) = self.module.decl("boxAlloc") {
            if !matches!(decl.kind, crate::load::DeclKind::Intrinsic) {
                return None;
            }
        }
        if self.program.user_function("boxAlloc").is_some()
            || self.program.ffi_function("boxAlloc").is_some()
        {
            return None;
        }
        let TyKind::Box(element) = &ty.kind else {
            return None;
        };
        let key = crate::types::type_key(element);
        Some(ValueKind::Call {
            callee: format!("cl_box_alloc__{key}"),
            type_args: vec![(**element).clone()],
            args: Vec::new(),
            receiver: None,
        })
    }

    /// Lowers an expression to a typed IR value.
    ///
    /// Every value records the type the type stage computed for its expression,
    /// and a form the checker does not need to name explicitly becomes a fresh
    /// temporary whose type joins the function's temporary list.
    pub(super) fn lower_value(&mut self, expr: &'a Expr) -> Value {
        let mut ty = self.ty(expr);
        let kind = match &expr.kind {
            ExprKind::Int(value, _) => ValueKind::Int(*value as i128),
            ExprKind::Float(value) => ValueKind::Float(*value),
            ExprKind::Char(byte) => ValueKind::Char(*byte),
            ExprKind::Bool(value) => ValueKind::Bool(*value),
            ExprKind::Null => ValueKind::Null,
            ExprKind::Str(bytes) => ValueKind::Str(String::from_utf8_lossy(bytes).into_owned()),
            ExprKind::Name(name) => {
                if let Some(folded) = self.fold_global_const_read(expr, &ty) {
                    return folded;
                }
                match self.place_target(expr) {
                    Some(target) => ValueKind::Place(self.target_place(&target)),
                    None => ValueKind::Path(vec![name.clone()]),
                }
            }
            ExprKind::Qualified(name) => {
                // A fixed array's `.len` is its structural extent: the length
                // is a compile-time constant and the base reads no storage,
                // exactly as the `len` intrinsic folds it.
                if let Some(extent) = self.qualified_structural_len(name) {
                    return Value {
                        ty: Ty::usize_ty(),
                        occurrence: None,
                        kind: ValueKind::Int(extent as i128),
                    };
                }
                if let Some(folded) = self.fold_global_const_read(expr, &ty) {
                    return folded;
                }
                match self.place_target(expr) {
                    Some(target) => ValueKind::Place(self.target_place(&target)),
                    None => ValueKind::Path(name.segments.clone()),
                }
            }
            ExprKind::Member { base, name } => {
                // A fixed array's `.len` is its structural extent: the length
                // is a compile-time constant and the base reads no storage,
                // exactly as the `len` intrinsic folds it.
                if name == "len" {
                    if let TyKind::Array { extents, .. } = &self.ty(base).kind {
                        if extents.iter().all(Option::is_some) {
                            let extent = extents.first().and_then(|size| *size).unwrap_or(0);
                            return Value {
                                ty: Ty::usize_ty(),
                                occurrence: None,
                                kind: ValueKind::Int(extent as i128),
                            };
                        }
                    }
                }
                let base = self.lower_value(base);
                let base = self.materialize_literal_read_base(base);
                ValueKind::Member {
                    base: Box::new(base),
                    name: name.clone(),
                }
            }
            ExprKind::Index { base, index } => {
                // The guard and the access both read these operands. A
                // side-effecting operand (a call such as `a[next()]`) is
                // stored once so the guard and the access inspect the same
                // value instead of re-running the call.
                // A conditional base is materialized into a temporary by the
                // read path, and that store moves the chosen owned arm.
                self.mark_read_conditional_move(base);
                let pin_base = self.operand_pins(&[(base, None), (index, None)])[0];
                let base = self.lower_value(base);
                let base = self.materialize_literal_read_base(base);
                // The base evaluates before the index. When the index could
                // change it, the base pins only its location — a store or a
                // move through the element must still name the base's storage —
                // a view descriptor is copied, and a call result with copyable
                // elements is evaluated once, here, instead of with the
                // consuming statement's guards.
                let base = if pin_base {
                    if matches!(base.kind, ValueKind::Call { .. } | ValueKind::ClosureCall { .. })
                        && self.sema.table.duplicable(&ty)
                    {
                        let base = self.materialize_guard_operand(base);
                        self.settle_projection_base(base)
                    } else if is_view_like(&base.ty) && !base.ty.is_fixed_array() {
                        // A view base is a copyable descriptor: the copy still
                        // names the same storage, so a store or read through
                        // the element is unchanged, and an index that
                        // reassigns the view no longer redirects the access.
                        self.pin_update_value(base)
                    } else if matches!(base.kind, ValueKind::ArrayLit { .. })
                        && self.sema.table.duplicable(&ty)
                    {
                        // A fixed-array literal has no location to keep: its
                        // element stores run where the access reads it, after
                        // the index. Each copyable element is pinned here, in
                        // order, so the elements evaluate before the index.
                        let Value { ty: base_ty, kind, .. } = base;
                        let ValueKind::ArrayLit { elements, fill } = kind else {
                            unreachable!("the base was matched as an array literal");
                        };
                        let elements = elements
                            .into_iter()
                            .map(|element| self.pin_update_value(element))
                            .collect();
                        let fill = fill.map(|fill| Box::new(self.pin_update_value(*fill)));
                        Value {
                            ty: base_ty,
                            occurrence: None,
                            kind: ValueKind::ArrayLit { elements, fill },
                        }
                    } else {
                        self.pin_operand_location(base)
                    }
                } else {
                    base
                };
                let index = self.lower_value(index);
                let base = self.materialize_guard_operand(base);
                let base = self.materialize_read_place(base);
                let index = self.materialize_guard_operand(index);
                // The type stage does not type the element of a direct
                // `slice(...)` call, so the access type can still be unknown.
                // The settled base knows its element type, and the element one
                // step yields is the accessed type; recovering it lets the
                // move-out path see the element's drop need instead of skipping
                // it as unknown. A view's element is the same step the emitted
                // access yields, so the recovery always agrees with the view.
                if ty.is_unknown() {
                    let element = self.materialized_ty(&base).iterated_element();
                    if !element.is_unknown() {
                        ty = element;
                    }
                }
                ValueKind::Index {
                    base: Box::new(base),
                    index: Box::new(index),
                }
            }
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                // A callee that names a type is a conversion, not a function
                // call. The sema stage typed it as a cast; the lowering spells
                // the same C cast a scalar conversion uses. A local or
                // parameter with the same name shadows the type and keeps the
                // call path.
                if let Some(cast) =
                    self.lower_type_name_cast(expr as *const Expr as usize, args, &ty)
                {
                    cast
                } else if self.is_closure_callee(callee) {
                    let callable = self.lower_value(callee);
                    // The arguments run left to right: an argument that a
                    // later one could observe or change is pinned where it
                    // stands. The callable itself is a closure value, which
                    // has no copyable C form, so it keeps its spelling.
                    let operands: Vec<(&Expr, Option<Mode>)> = std::iter::once((callee.as_ref(), None))
                        .chain(args.iter().map(|arg| (&arg.value, None)))
                        .collect();
                    let pins = self.operand_pins(&operands);
                    // A closure's parameters are unmarked, so they are
                    // read-only lends exactly like a module function's: an
                    // owned temporary argument binds to a scope owner the
                    // cleanup releases, since the lifted function never does.
                    let values: Vec<Value> = args
                        .iter()
                        .zip(&pins[1..])
                        .map(|(arg, pin)| {
                            let value = self.lower_value(&arg.value);
                            let value = if *pin {
                                let value = self.pin_operand_location(value);
                                self.pin_update_value(value)
                            } else {
                                value
                            };
                            self.materialize_owned_argument(value, false)
                        })
                        .collect();
                    ty = self.ty(expr);
                    ValueKind::ClosureCall {
                        callable: Box::new(callable),
                        args: values,
                    }
                } else if let Some((intrinsic_ty, intrinsic_kind)) = self
                    .lower_volatile_dot_call(expr, callee, args)
                    .or_else(|| self.lower_intrinsic_call(callee, type_args, args))
                {
                    ty = intrinsic_ty;
                    intrinsic_kind
                } else if let Some(alloc) = self.lower_box_alloc(callee, &ty) {
                    alloc
                } else {
                    let sema = self.sema;
                    let hook = sema.hook_calls.get(&(expr as *const Expr as usize));
                    let lowered = self.lower_call(callee, type_args, args, hook);
                    // A capturing callback call is forwarded through one
                    // generated wrapper per call site. The wrapper receives
                    // the original arguments plus one environment pointer per
                    // callback; the language-level call keeps the original
                    // modes, so a `take` argument still moves once.
                    let call = self.wrap_hook_call(lowered);
                    // A call consumes the places its callee's own signature
                    // marks `take`, whether the callee is a declared function,
                    // a func-typed binding, field, or global, or a call result.
                    let move_outs = self.take_move_out_places(
                        call.modes.as_deref(),
                        &call.instance_moves,
                        &call.args,
                    );
                    // A pointee move-out is a statement after the call. An
                    // eagerly evaluated operand empties it at once; a guarded
                    // operand carries it on the deferred record so the
                    // emitter empties it only on the evaluated path.
                    let value_move_outs =
                        self.take_pointee_move_outs(
                            call.modes.as_deref(),
                            &call.instance_moves,
                            &call.args,
                        );
                    let kind = ValueKind::Call {
                        callee: call.name,
                        type_args: call.type_args,
                        args: call.args,
                        receiver: call.receiver.map(Box::new),
                    };
                    if move_outs.is_empty() && value_move_outs.is_empty() {
                        kind
                    } else if self.defer_move_outs > 0 {
                        // The operand is evaluated only on its guard's path,
                        // so the consumed places must not be emptied now: the
                        // move-outs travel on the materialized value and the
                        // guard emitter runs them after the call, on the
                        // evaluated path only. The temporary joins the
                        // statement's release set, so a path that discards the
                        // value releases it exactly once; an adopting
                        // destination moves the value out and empties the
                        // temporary, which makes that release a no-op.
                        let temp = self.new_temp(ty.clone());
                        self.register_pending_release(temp, &ty);
                        let value = Value::new(ty.clone(), kind);
                        return Value::new(
                            ty,
                            ValueKind::Materialize {
                                temp: Some(temp),
                                destination: None,
                                value: Box::new(value),
                                move_outs,
                                value_move_outs,
                                adopting: false,
                            },
                        );
                    } else {
                        // The call consumes a `take` argument before the
                        // enclosing statement continues, so the result is
                        // stored in a destination temporary the statement end
                        // releases, and the consumed places and pointees are
                        // emptied immediately afterward. An adopting store
                        // moves the whole value out of the temporary (emptying
                        // it, so the release is a no-op); a projection of the
                        // temporary reads it and the release drops the fields
                        // the take did not move out.
                        let temp =
                            self.materialize_value_type(Value::new(ty.clone(), kind), ty.clone());
                        for place in move_outs {
                            self.emit(Statement::MoveOut { place });
                        }
                        for value in value_move_outs {
                            self.emit(Statement::MoveOutValue { value });
                        }
                        return temp;
                    }
                }
            }
            // A generic body's update has a type parameter's type; it takes the
            // same path, and the emitter picks the instance's width (or keeps
            // the C operator for a float instance).
            ExprKind::Unary { op, operand } if op.is_update() && (ty.is_integer() || ty.is_param()) => {
                return self.lower_integer_update(*op, operand, ty);
            }
            ExprKind::Unary { op, operand } => ValueKind::Unary {
                op: *op,
                operand: Box::new(self.lower_value(operand)),
            },
            ExprKind::Binary { op, left, right } => {
                // An update inside either operand runs at its own position:
                // evaluation is strictly left-to-right, and C leaves the order
                // of a binary's operands unspecified. Both operands bind to
                // statement temporaries where they are lowered, so the
                // rendered operation reads values whose order is fixed.
                // `&&` and `||` already sequence their operands, so they keep
                // their spelling and their deferred move-outs.
                let pin_updates = !matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr)
                    && (contains_update(left) || contains_update(right));
                // The left operand also pins where the right one could
                // observe or change it (`counter + next()` reads `counter`
                // first).
                let pin_left = !matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr)
                    && self.operand_pins(&[(left, None), (right, None)])[0];
                // A division guard re-reads both operands, so a
                // side-effecting one is stored once and the guard and the
                // operation share it.
                let left = self.lower_value(left);
                let left = self.own_conditional_operand_root(left);
                // The pin runs at the operand's own position: a nested
                // update or read inside the right operand must not reorder
                // the left one, so the temporary is emitted here rather than
                // after both operands are lowered.
                let left = if pin_updates || pin_left {
                    self.pin_update_value(left)
                } else {
                    left
                };
                // The right operand of `&&`/`||` runs only when the left
                // decides to evaluate it, so a `take` move-out inside it must
                // wait for that path.
                let right = if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) {
                    self.defer_move_outs += 1;
                    let right = self.lower_value(right);
                    self.defer_move_outs -= 1;
                    right
                } else {
                    self.lower_value(right)
                };
                let right = self.own_conditional_operand_root(right);
                let right = if pin_updates {
                    self.pin_update_value(right)
                } else {
                    right
                };
                let (left, right) = if !pin_updates && matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                    (
                        self.materialize_guard_operand(left),
                        self.materialize_guard_operand(right),
                    )
                } else {
                    (left, right)
                };
                ValueKind::Binary {
                    op: *op,
                    left: Box::new(left),
                    right: Box::new(right),
                }
            }
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                // A float-to-integer cast guard re-reads its operand, so a
                // side-effecting one is stored once.
                let inner = self.lower_value(value);
                let inner = self.bind_member_receiver(inner);
                let inner_ty = self.ty(value);
                let inner = if ty.is_integer() && inner_ty.is_numeric() && !inner_ty.is_integer() {
                    self.materialize_guard_operand(inner)
                } else {
                    inner
                };
                ValueKind::Cast {
                    to: ty.display(),
                    value: Box::new(inner),
                }
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition = self.lower_value(condition);
                // Each arm runs only when the condition selects it, so a
                // `take` move-out inside an arm must wait for that path. An
                // arm reached from an eager context keeps that context: the
                // enclosing store emits the arm's fields, so a literal inside
                // the arm is not materialized on its own.
                let eager_arm = self.defer_move_outs == 0 || self.eager_conditional_arm;
                let saved_eager_arm = self.eager_conditional_arm;
                self.eager_conditional_arm = eager_arm;
                self.defer_move_outs += 1;
                let then_value = self.lower_value(then_value);
                let then_value = self.defer_discarded_arm(then_value);
                let then_value = self.materialize_owning_deref(then_value);
                let else_value = self.lower_value(else_value);
                let else_value = self.defer_discarded_arm(else_value);
                let else_value = self.materialize_owning_deref(else_value);
                self.defer_move_outs -= 1;
                self.eager_conditional_arm = saved_eager_arm;
                let value = Value {
                    ty,
                    occurrence: None,
                    kind: ValueKind::Conditional {
                        condition: Box::new(condition),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                };
                // A conditional carrying a deferred discard effect is
                // materialized once, so an enclosing arithmetic step or a
                // repeated expression re-fills a temporary whose previous
                // value the statement-form fill releases.
                if self.materialize_owned_temporaries
                    && !self.speculative_lowering
                    && Self::contains_discard_then(&value)
                    && self.sema.table.duplicable(&value.ty)
                    && !self.maybe_owns(&value.ty)
                    && !is_view_like(&value.ty)
                {
                    return self.materialize_guard_operand(value);
                }
                return value;
            }
            ExprKind::StructLiteral { name, fields, .. } => {
                // A literal inside a conditionally evaluated operand must not
                // move its field sources while the enclosing expression is
                // lowered: only the chosen arm runs, and the arm's store empties
                // the source it moves. An eagerly emitted move would leave the
                // skipped arm's value in an unreleased temporary.
                let deferred = self.defer_move_outs > 0;
                // A field that contains an update pins at its source position:
                // C leaves an initializer list's order unspecified, while the
                // language evaluates fields in source order, so the update and
                // every later field's read of the same place must travel
                // through temporaries.
                let pin_fields = fields.iter().any(|field| contains_update(&field.value))
                    || fields
                        .iter()
                        .any(|field| contains_template_placeholder(&field.value));
                // A field also pins where a later field could observe or
                // change it: a C compound literal leaves its initializers'
                // order unspecified.
                let field_operands: Vec<(&Expr, Option<Mode>)> =
                    fields.iter().map(|field| (&field.value, None)).collect();
                let field_pins = self.operand_pins(&field_operands);
                let mut lowered = Vec::with_capacity(fields.len());
                for (position, field) in fields.iter().enumerate() {
                    let value = self.lower_value(&field.value);
                    // An owning raw-deref field moves its pointee: the pointer
                    // fill defers to this field's own store, so an earlier
                    // sibling's read still runs first. A field inside a
                    // conditionally evaluated operand fills on the arm's path.
                    let value = self.defer_owning_deref(value);
                    // A field that projects a conditional moves the chosen
                    // member out of each arm's root, so the field owns the
                    // value and the chosen root releases only its un-moved
                    // fields. An eagerly evaluated field consumes through
                    // branch statements; a conditionally evaluated operand
                    // defers the fill to the guarded expression and adopts the
                    // carried value, because the field's own cleanup is the
                    // sole release.
                    let value = if !deferred
                        && matches!(value.kind, ValueKind::ArrayLit { .. })
                        && is_view_like(&value.ty)
                        && self.view_destination_adopts
                    {
                        self.adopt_view_backings(value)
                    } else if self.consume_needs_conditional_arms(&value)
                        && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                        && !is_view(&value.ty)
                        && !value.ty.is_unknown()
                        && !value.ty.is_fixed_array()
                    {
                        if self.discard_conditional_depth > 0 {
                            // A discarded literal's field is never stored, so
                            // the projection stays a read: the place arms keep
                            // their storage while each ownerless root binds for
                            // release. The store-oriented carriers below would
                            // move the selected member out of its root and
                            // leave a later read of it null.
                            self.bind_guarded_projection_root(value)
                        } else if deferred {
                            self.materialize_guarded_conditional_projection(value, true)
                        } else {
                            self.consume_conditional_projection(value)
                        }
                    } else if deferred
                        && matches!(value.kind, ValueKind::Conditional { .. })
                        && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                        && !is_view(&value.ty)
                        && !value.ty.is_unknown()
                        && !value.ty.is_fixed_array()
                        && self.conditional_projection_root_owns_residual(&value)
                    {
                        // A deferred bare conditional of projections fills one
                        // carrier on the evaluated path: the chosen member
                        // moves into the carrier and the fresh arm's root
                        // releases only its un-moved fields, while the literal
                        // store copies the carrier the field now owns. A
                        // discarded literal stores nothing, so its field keeps
                        // the same read: only the ownerless roots bind.
                        if self.discard_conditional_depth > 0 {
                            self.bind_guarded_projection_root(value)
                        } else {
                            self.materialize_guarded_conditional_projection(value, true)
                        }
                    } else if deferred && !self.arm_has_ownerless_projection(&value) {
                        // A field that projects out of a fresh ownerless root
                        // binds that root even inside a conditionally evaluated
                        // operand: the field's own store moves the selected
                        // member and the root releases only its un-moved
                        // fields. A place-derived field stays in place, so a
                        // skipped arm's value is not stranded in an unreleased
                        // temporary.
                        value
                    } else if !deferred
                        && matches!(value.kind, ValueKind::Conditional { .. })
                        && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                        && !is_view(&value.ty)
                        && !value.ty.is_unknown()
                        && !value.ty.is_fixed_array()
                        && self.conditional_projection_root_owns_residual(&value)
                    {
                        // A conditional of projections binds each fresh arm's
                        // root before the literal is built, so the root's
                        // un-moved fields release while the statement-form
                        // store still moves the chosen member into the field.
                        self.hoist_ownerless_conditional_arms(value)
                    } else if value.ty.is_fixed_array()
                        && self.roots_in_conditional(&value)
                        && (matches!(
                            value.kind,
                            ValueKind::Member { .. } | ValueKind::Index { .. }
                        ) || self.arms_project_through_conditional(&value)
                            || self.conditional_has_ownerless_projection_arm(&value))
                    {
                        // A chain that roots at a conditional has no C lvalue
                        // to copy from, and an arm that projects out of a fresh
                        // result has none either: the projection distributes
                        // into the arms and each ownerless arm's root binds,
                        // exactly as the whole-array store spelling does.
                        self.bind_fixed_array_root(value)
                    } else {
                        self.consume_place(value)
                    };
                    let order_pin = field_pins[position] && self.literal_operand_pinnable(&value);
                    let value = if pin_fields || order_pin {
                        self.pin_literal_operand(value)
                    } else {
                        value
                    };
                    lowered.push((field.name.clone(), value));
                }
                let literal = Value::new(
                    ty.clone(),
                    ValueKind::StructLit {
                        name: name.segments.last().cloned().unwrap_or_default(),
                        fields: lowered,
                    },
                );
                // A conditionally evaluated literal whose field only a store
                // can fill materializes into a destination the guard emitter
                // fills where the operand is actually evaluated: the C
                // compound literal has no form for such a field, and the
                // fill's release frees the fresh roots the fields bound.
                if deferred
                    && !self.eager_conditional_arm
                    && self.literal_fields_need_stores(&literal)
                {
                    return self.materialize_guard_literal(literal);
                }
                return literal;
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                let pin_elements = elements.iter().any(contains_update)
                    || elements.iter().any(contains_template_placeholder)
                    || fill.as_deref().is_some_and(contains_template_placeholder);
                // A view-array literal is one C initializer list, whose order C
                // leaves unspecified, so an element pins where a later element
                // (or the fill) could observe or change it. A fixed-array
                // literal is stored element by element once all its elements
                // are lowered, so the outermost one decides the pins over every
                // leaf element of it and its nested rows at once: a leaf is
                // evaluated whole, here, when a later leaf would emit statements
                // of its own while it is lowered.
                let fixed = ty.is_fixed_array();
                let eager = self.defer_move_outs == 0
                    && (!self.in_loop_condition || self.loop_condition_statements);
                let element_pins = if fixed {
                    Vec::new()
                } else {
                    let element_operands: Vec<(&Expr, Option<Mode>)> = elements
                        .iter()
                        .chain(fill.as_deref())
                        .map(|element| (element, None))
                        .collect();
                    self.operand_pins(&element_operands)
                };
                // A nested row keeps consuming its outer literal's queue; any
                // other literal installs its own (or none) and restores the
                // enclosing state once it is built.
                let row_context = fixed && self.literal_leaf_pins.is_some();
                let saved_leaf_pins = if row_context {
                    None
                } else {
                    self.literal_leaf_pins.take()
                };
                if !row_context && fixed && eager {
                    let mut leaves = Vec::new();
                    self.collect_fixed_literal_leaves(elements, fill.as_deref(), &mut leaves);
                    self.literal_leaf_pins = Some(self.literal_leaf_pins(&leaves).into_iter().collect());
                }
                let kind = ValueKind::ArrayLit {
                    // As for a struct literal, a deferred operand leaves its
                    // element sources in place; the arm's store moves the
                    // chosen source and empties it. A view-element array keeps
                    // its sources in place too: an element is a view of its
                    // source, so the binding loans or adopts the backing rather
                    // than moving it out of the source. An element list whose
                    // own type is view-like is such an array in every position,
                    // so the element sources stay in place here too. An
                    // update-containing element pins at its source position,
                    // because a C brace list's element order is unspecified.
                    elements: elements
                        .iter()
                        .enumerate()
                        .map(|(position, element)| {
                            let row = fixed && self.is_fixed_array_literal(element);
                            // A nested row consumes the leaf pins itself; a
                            // leaf lowers without them, so a literal inside it
                            // decides its own.
                            let leaf_pin = if fixed && !row {
                                self.next_literal_leaf_pin()
                            } else {
                                false
                            };
                            let held = if row { None } else { self.literal_leaf_pins.take() };
                            let value = self.lower_value(element);
                            if !row {
                                self.literal_leaf_pins = held;
                            }
                            // An owning raw-deref element moves its pointee:
                            // the pointer fill defers to this element's own
                            // store, so an earlier sibling's read still runs
                            // first. A conditionally evaluated element fills
                            // on the path that reaches it.
                            let value = self.defer_owning_deref(value);
                            let value = if self.view_array_literal_depth > 0 {
                                value
                            } else if is_view_like(&ty) {
                                // A view array's element stays a view of its
                                // source. Inside a conditionally evaluated
                                // operand an element that reads fresh storage
                                // binds its root through the deferred fill: the
                                // fill runs only where the operand is
                                // evaluated, the element store spells the
                                // widening, and the statement's release frees
                                // the root a skipped path never ran.
                                if self.defer_move_outs > 0
                                    && self.view_element_needs_binding(&value)
                                {
                                    self.bind_guarded_projection_root(value)
                                } else {
                                    value
                                }
                            } else if self.defer_move_outs > 0
                                && matches!(value.kind, ValueKind::Conditional { .. })
                                && (!self.sema.table.duplicable(&value.ty)
                                    || self.maybe_owns(&value.ty))
                                && !is_view(&value.ty)
                                && !value.ty.is_unknown()
                                && !value.ty.is_fixed_array()
                                && self.conditional_projection_root_owns_residual(&value)
                            {
                                // A deferred element's bare conditional fills one
                                // carrier on the evaluated path: the chosen member
                                // moves into the carrier and the fresh arm's root
                                // releases only its un-moved fields, while the
                                // element store copies the carrier the array owns.
                                self.materialize_guarded_conditional_projection(value, true)
                            } else if self.defer_move_outs > 0 {
                                value
                            } else if matches!(value.kind, ValueKind::Conditional { .. })
                                && (!self.sema.table.duplicable(&value.ty)
                                    || self.maybe_owns(&value.ty))
                                && !is_view(&value.ty)
                                && !value.ty.is_unknown()
                                && !value.ty.is_fixed_array()
                                && self.conditional_projection_root_owns_residual(&value)
                            {
                                // A conditional of projections binds each fresh
                                // arm's root before the literal is built, so the
                                // root's un-moved fields release while the element
                                // store still moves the chosen member into the
                                // array.
                                self.hoist_ownerless_conditional_arms(value)
                            } else {
                                self.consume_place(value)
                            };
                            let order_pin = (leaf_pin || element_pins.get(position).copied().unwrap_or(false))
                                && self.literal_operand_pinnable(&value);
                            if pin_elements || order_pin {
                                self.pin_literal_operand(value)
                            } else {
                                value
                            }
                        })
                        .collect(),
                    fill: fill.as_ref().map(|fill| {
                        let row = fixed && self.is_fixed_array_literal(fill);
                        let leaf_pin = if fixed && !row {
                            self.next_literal_leaf_pin()
                        } else {
                            false
                        };
                        let held = if row { None } else { self.literal_leaf_pins.take() };
                        let lowered = self.lower_value(fill);
                        if !row {
                            self.literal_leaf_pins = held;
                        }
                        // The fill's value copies to every remaining element, so
                        // a fill whose evaluation must happen once — an
                        // updating fill, or a view element that reads fresh
                        // storage whose root would otherwise be re-created for
                        // every element — pins at its own position: the
                        // element stores then read one temporary. Under a
                        // deferred guard the pin settles into the
                        // per-evaluation fill, so it never becomes a statement
                        // on a path the guard skips.
                        let needs_pin = contains_update(fill)
                            || (is_view_like(&ty) && self.view_element_needs_binding(&lowered))
                            || (leaf_pin && self.literal_operand_pinnable(&lowered));
                        if needs_pin {
                            Box::new(self.pin_update_value(lowered))
                        } else {
                            Box::new(lowered)
                        }
                    }),
                };
                if !row_context {
                    self.literal_leaf_pins = saved_leaf_pins;
                }
                kind
            }
            ExprKind::Unsafe(inner) => return self.lower_value(inner),
            ExprKind::IntrinsicCall { name, args } => {
                // A fixed array's `len` is its structural extent: the length is
                // a compile-time constant, so nothing is bound and the
                // argument reads no storage.
                if name == "len" {
                    if let Some(IntrinsicArg::Expr(inner)) = args.first() {
                        if let Some(extent) = fixed_array_extent(&self.ty(inner)) {
                            if super::is_pure_place(inner) {
                                return Value {
                                    ty: Ty::usize_ty(),
                                    occurrence: None,
                                    kind: ValueKind::Int(extent as i128),
                                };
                            }
                            if matches!(inner.kind, ExprKind::Call { .. }) {
                                let value = self.lower_value(inner);
                                let value = self.materialize_guard_operand(value);
                                return Value {
                                    ty: Ty::usize_ty(),
                                    occurrence: None,
                                    kind: ValueKind::Intrinsic {
                                        name: "len".to_owned(),
                                        args: vec![value],
                                        type_arg: None,
                                    },
                                };
                            }
                            if self.defer_move_outs == 0 && !self.in_loop_condition {
                                self.evaluate_len_operand_effects(inner);
                                return Value {
                                    ty: Ty::usize_ty(),
                                    occurrence: None,
                                    kind: ValueKind::Int(extent as i128),
                                };
                            }
                            // The operand is evaluated only on the path that
                            // reaches this `len` (a `?:` arm, a short-circuit
                            // right side, or a loop test). A statement emitted
                            // here would run even when that path is skipped,
                            // so carry the effects in the value and run them
                            // where the value is evaluated.
                            let effects = self.lower_len_operand_effects_value(inner);
                            return Value {
                                ty: Ty::usize_ty(),
                                occurrence: None,
                                kind: ValueKind::DiscardThen {
                                    effects: Box::new(effects),
                                    value: Box::new(Value {
                                        ty: Ty::usize_ty(),
                                        occurrence: None,
                                        kind: ValueKind::Int(extent as i128),
                                    }),
                                },
                            };
                        }
                    }
                }
                let mut values = Vec::new();
                let mut type_arg = None;
                // The expression arguments run left to right, exactly as a
                // call's do: one that a later argument could observe or change
                // is pinned where it stands (`assert`'s condition before an
                // effectful message, for example).
                let operands: Vec<(&Expr, Option<Mode>)> = args
                    .iter()
                    .filter_map(|arg| match arg {
                        IntrinsicArg::Expr(inner) => Some((inner, None)),
                        IntrinsicArg::Type(_) => None,
                    })
                    .collect();
                let mut pins = self.operand_pins(&operands).into_iter();
                for arg in args {
                    match arg {
                        IntrinsicArg::Expr(inner) => {
                            let pin = pins.next().unwrap_or(false);
                            // `offsetof`'s second argument is a field spelling,
                            // not a value read. Keeping it as a path avoids
                            // asking the place walk for a binding of the same
                            // name and lets the emitter spell the C macro.
                            if name == "offsetof" {
                                if let ExprKind::Name(field) = &inner.kind {
                                    values.push(Value {
                                        ty: Ty::unknown(),
                                        occurrence: None,
                                        kind: ValueKind::Path(vec![field.clone()]),
                                    });
                                    continue;
                                }
                            }
                            // An intrinsic only borrows its expression
                            // arguments, so an unnamed owned result passed here
                            // needs the caller-side binding its cleanup uses.
                            // A fixed array's `len` is structural: the length
                            // needs no storage, so the argument keeps its form
                            // and nothing runs for it.
                            let value = self.lower_value(inner);
                            let value = self.bind_member_receiver(value);
                            let value = if name == "len" && value.ty.is_fixed_array() {
                                value
                            } else {
                                self.bind_intrinsic_argument(value)
                            };
                            let value = if pin {
                                let value = self.pin_operand_location(value);
                                self.pin_update_value(value)
                            } else {
                                value
                            };
                            values.push(value);
                        }
                        IntrinsicArg::Type(written) => type_arg = Some(self.resolve(written)),
                    }
                }
                ValueKind::Intrinsic {
                    name: name.clone(),
                    args: values,
                    type_arg,
                }
            }
            ExprKind::Template(pieces) => {
                ValueKind::Template(self.lower_template_pieces(pieces))
            }
            ExprKind::Lambda { params, body, .. } => {
                return self.lower_lambda(expr, &ty, params, body);
            }
            _ => ValueKind::Aggregate,
        };
        let value = Value::new(ty, kind);
        // A duplicable projection whose chain roots at ownerless storage binds
        // the root, so the root's remaining storage releases at the statement
        // end: the copied value transfers nothing, so no owning gate covers
        // this read. A chain that runs through a conditional distributes over
        // its arms first, so each arm's root binds at its own branch. A view
        // keeps its own binder, and a guarded or loop-condition operand keeps
        // its deferred form.
        if self.defer_move_outs == 0
            && !self.in_loop_condition
            && self.materialize_owned_temporaries
            && !is_view_like(&value.ty)
            && self.sema.table.duplicable(&value.ty)
            && !self.maybe_owns(&value.ty)
            && matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
            && !self.projects_from_place(&value)
            && self.projection_chain_needs_root_fill(&value)
        {
            let value = self
                .distribute_conditional_projection(&value)
                .unwrap_or(value);
            return if matches!(value.kind, ValueKind::Conditional { .. }) {
                self.hoist_ownerless_conditional_arms(value)
            } else {
                self.bind_ownerless_projection_root(value)
            };
        }
        value
    }

    /// Folds a read of a module-level scalar `const` to a typed literal.
    ///
    /// Only a bare global-const place is eligible. The constant is evaluated
    /// in its declaring module, at its declared integer width, and is skipped
    /// entirely when the program takes its address: an accepted raw write can
    /// change the storage between reads, so a literal would be wrong.
    pub(super) fn fold_global_const_read(&self, expr: &Expr, ty: &Ty) -> Option<Value> {
        let PlaceTarget::Global(id, projections) = self.place_target(expr)? else {
            return None;
        };
        if !projections.is_empty() {
            return None;
        }
        let global = self.program.globals.get(&id)?;
        if !global.is_const || self.program.address_taken_consts.contains(&id) {
            return None;
        }
        let initializer = global.const_init?;
        let declaring = self.loaded.modules.get(&id.module)?;
        if !value_initializer_is_stable(initializer, self, self.program, self.loaded, declaring) {
            return None;
        }
        // The folder shares the compilation's constant results, so a read of
        // the last constant of a long chain finds the chain already folded.
        let mut folder = crate::consts::ConstFolder::new(&self.sema.table, declaring, self.loaded)
            .sharing(std::rc::Rc::clone(&self.sema.const_results));
        let scalar = match &ty.kind {
            TyKind::Scalar(scalar) => *scalar,
            _ => return None,
        };
        match scalar {
            // A folded float read may differ from its stored value in the last
            // bit, and materializing floats is a separate storage decision.
            // Float constants stay places; the folder rounds at the declared
            // width for the constant contexts that consume them.
            ScalarType::F32 | ScalarType::F64 => None,
            ScalarType::Bool => match folder.fold(initializer).ok()? {
                crate::consts::ConstValue::Bool(value) => {
                    Some(Value::new(ty.clone(), ValueKind::Bool(value)))
                }
                _ => None,
            },
            _ => {
                let value = folder.integer_in(initializer, ty)?;
                if value >= 0 {
                    Some(Value::new(ty.clone(), ValueKind::Int(value)))
                } else {
                    let operand = Value::new(ty.clone(), ValueKind::Int(-value));
                    Some(Value::new(
                        ty.clone(),
                        ValueKind::Unary {
                            op: UnaryOp::Neg,
                            operand: Box::new(operand),
                        },
                    ))
                }
            }
        }
    }

    /// True when a projection chain roots at storage that needs a scope owner.
    ///
    /// The chain is walked to its root: an ownerless root that owns storage —
    /// a fresh call result or a struct literal with owning fields — needs a
    /// fill, while a place, a temporary, and a root that owns nothing do not.
    /// A conditional in the chain is distributed over its arms first, so each
    /// arm's root is judged on its own; a conditional whose arms all root at
    /// places needs no fill.
    fn projection_chain_needs_root_fill(&self, value: &Value) -> bool {
        let mut cursor = value;
        loop {
            match &cursor.kind {
                ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => cursor = base,
                ValueKind::Conditional { .. } => {
                    return self.distribute_conditional_projection(value).is_some_and(
                        |distributed| self.conditional_needs_arm_fill(&distributed),
                    );
                }
                _ => return self.arm_needs_fill(cursor),
            }
        }
    }

    /// Lowers a lambda expression to its lifted function and closure value.
    ///
    /// The body becomes a file-scope `static` C function. A capture-less lambda
    /// is a plain function pointer, so its value is the lifted function's name.
    /// A capturing lambda is a two-word value whose environment holds one
    /// expression per capture; the value's captures are read or addressed in
    /// the enclosing frame at the point the lambda is written.
    fn lower_lambda(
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
        Value::new(ty.clone(), ValueKind::Closure { site, captures })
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
    pub(super) fn lift_initializer_lambdas(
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
    fn collect_initializer_lambdas(&mut self, expr: &'a Expr, sites: &mut Vec<(usize, usize)>) {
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

    /// Reports the write-mutability errors a module initializer carries.
    ///
    /// A module initializer has no enclosing body, so the statement path's
    /// checks never see it: a write through a `const` module binding or an
    /// element of an immutable view is judged here with the same rules and
    /// messages the function path reports. Only updates and assignments are
    /// judged, and a lambda body is skipped because the lift checks it with
    /// the ordinary body rules.
    pub(super) fn check_initializer_writes(&mut self, values: &'a [&'a Expr]) {
        for value in values {
            self.walk_initializer_writes(value);
        }
    }

    /// Checks a module initializer against its declared type for the null rule.
    ///
    /// A module initializer has no binding statement and no flow-narrowing
    /// scope, so the body's `check_value_into` call never reaches it. The walk
    /// recurses into a struct literal's fields, an array literal's elements and
    /// fill, and a conditional's arms so a literal null at a fixed-array or
    /// scalar destination reports E10012 instead of reaching an invalid C
    /// initializer.
    /// The written parameter types of a call's callee, when they are known.
    ///
    /// The initializer walk has no `check_arguments` pass, so a nullable call
    /// result passed to a non-null parameter would otherwise go unchecked.
    fn initializer_call_params(&self, callee: &Expr, type_args: &[crate::ast::Type]) -> Option<Vec<Ty>> {
        if let Some(field_ty) = self.callee_field_type(callee) {
            if let Some(params) = self.callable_signature(&field_ty) {
                return Some(params.into_iter().map(|(_, ty)| ty).collect());
            }
        }
        if let Some(name) = self.callee_name(callee) {
            match self.resolved_callee(&name) {
                Some(Callee::User(decl)) => {
                    let type_params: Vec<String> =
                        decl.type_params.iter().map(|param| param.name.clone()).collect();
                    let written: Vec<Ty> = decl
                        .params
                        .iter()
                        .map(|param| self.resolve_with(&param.ty, &type_params))
                        .collect();
                    if type_args.is_empty() {
                        return Some(written);
                    }
                    let bindings: std::collections::BTreeMap<String, Ty> = decl
                        .type_params
                        .iter()
                        .zip(type_args)
                        .map(|(param, ty)| (param.name.clone(), self.resolve(ty)))
                        .collect();
                    return Some(
                        written
                            .iter()
                            .map(|ty| crate::types::substitute(ty, &bindings))
                            .collect(),
                    );
                }
                Some(Callee::Ffi(signature)) => {
                    return Some(
                        signature
                            .params
                            .iter()
                            .map(|param| self.resolve_with(&param.ty, &[]))
                            .collect(),
                    );
                }
                _ => {}
            }
        }
        if let Some(id) = self.func_binding_callee(callee) {
            return self
                .callable_signature(&self.bindings[id].ty)
                .map(|params| params.into_iter().map(|(_, ty)| ty).collect());
        }
        self.recorded_ty(callee)
            .and_then(|ty| self.callable_signature(&ty))
            .map(|params| params.into_iter().map(|(_, ty)| ty).collect())
    }

    /// Checks a module initializer's nullable bases and length operands.
    ///
    /// The initializer walk has no function-body `eval`, so a dotted read of a
    /// nullable global (`v.len`), an index of a nullable global, and a
    /// `len` operand need the same null judgment directly.
    pub(super) fn check_initializer_reads(&mut self, value: &'a Expr) {
        match &value.kind {
            ExprKind::Qualified(name) => {
                if let Some((global, fields)) = self.dotted_global(&name.segments) {
                    let mut current = self
                        .program
                        .globals
                        .get(&global)
                        .map(|info| info.ty.clone())
                        .unwrap_or_else(Ty::unknown);
                    let mut prefix: Vec<ir::Projection> = Vec::new();
                    if current.nullable {
                        self.check_nonnull_global(&global, &prefix, value.span);
                    }
                    for field in &fields {
                        self.check_member_raw(&current, value.span);
                        prefix.push(ir::Projection::Field(field.clone()));
                        current = self.member_type(&current, field);
                        if current.nullable {
                            self.check_nonnull_global(&global, &prefix, value.span);
                        }
                    }
                }
            }
            ExprKind::Member { base, .. } => {
                if matches!(self.ty(base).kind, TyKind::Raw(_)) && self.unsafe_depth == 0 {
                    self.report_unsafe(UnsafeOp::Deref, value.span);
                }
                if self.ty(base).nullable {
                    self.check_nonnull_expr(base, value.span);
                }
                self.check_initializer_reads(base);
            }
            ExprKind::Index { base, index } => {
                if matches!(self.ty(base).kind, TyKind::Raw(_)) && self.unsafe_depth == 0 {
                    self.report_unsafe(UnsafeOp::PointerArithmetic, value.span);
                }
                if self.ty(base).nullable {
                    self.check_nonnull_expr(base, value.span);
                }
                self.check_initializer_reads(base);
                self.check_initializer_reads(index);
            }
            ExprKind::Call { callee, type_args, args } => {
                // The dot and qualified spellings of the `len` intrinsic use
                // a call node, not `IntrinsicCall`; apply the same receiver
                // null rule here.
                let call_name = self.callee_name(callee);
                let simple = call_name
                    .as_deref()
                    .and_then(|name| name.rsplit('.').next());
                let receiver_ty = if self.is_dot_call(callee) {
                    self.dot_receiver_type(callee)
                } else {
                    Ty::unknown()
                };
                let view_receiver = matches!(
                    receiver_ty.kind,
                    TyKind::CString | TyKind::Str | TyKind::StaticStr | TyKind::Array { .. }
                );
                let is_intrinsic_len = simple == Some("len")
                    && (self.callee_field_type(callee).is_none() || view_receiver);
                if is_intrinsic_len {
                    if self.is_dot_call(callee) {
                        let receiver_ty = self.dot_receiver_type(callee);
                        if receiver_ty.nullable
                            || matches!(receiver_ty.kind, TyKind::CString)
                        {
                            match &callee.kind {
                                ExprKind::Member { base, .. } => {
                                    self.check_nonnull_expr(base, value.span);
                                }
                                ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                                    let last = name.segments.len() - 1;
                                    self.check_qualified_receiver_null(
                                        &name.segments[..last],
                                        value.span,
                                    );
                                }
                                _ => {}
                            }
                        }
                    } else if let Some(arg) = args.first() {
                        let ty = self.ty(&arg.value);
                        if ty.nullable || matches!(ty.kind, TyKind::CString) {
                            self.check_nonnull_expr(&arg.value, value.span);
                        }
                    }
                }
                self.check_initializer_reads(callee);
                if let Some(params) = self.initializer_call_params(callee, type_args) {
                    let dot = self.is_dot_call(callee);
                    let callable_field = self
                        .callee_field_type(callee)
                        .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Param(_)));
                    let offset = if dot && !callable_field { 1 } else { 0 };
                    for (index, arg) in args.iter().enumerate() {
                        if let Some(expected) = params.get(index + offset) {
                            self.check_value_into(&arg.value, expected, arg.span);
                        }
                    }
                    // The body call checker judges a written marker against
                    // the declaration; the initializer walk must do the same.
                    if let Some(modes) = self.call_parameter_modes(callee) {
                        let rest = modes.get(offset..).unwrap_or(&[]);
                        let params: Vec<(crate::ast::Mode, Ty)> =
                            rest.iter().map(|mode| (*mode, Ty::unknown())).collect();
                        let name = self
                            .callee_name(callee)
                            .unwrap_or_else(|| "the callee".to_owned());
                        self.check_marker_matches(&name, args, &params);
                    }
                }
                for arg in args {
                    self.check_initializer_reads(&arg.value);
                }
                if self.call_may_write_globals(callee) {
                    self.state.global_narrowed.clear();
                }
            }
            ExprKind::IntrinsicCall { name, args } => {
                if crate::ffi::is_volatile_intrinsic(name) && self.unsafe_depth == 0 {
                    self.report_unsafe(UnsafeOp::Volatile, value.span);
                }
                for arg in args {
                    if let crate::ast::IntrinsicArg::Expr(inner) = arg {
                        if name == "len" {
                            let ty = self.ty(inner);
                            if ty.nullable || matches!(ty.kind, TyKind::CString) {
                                self.check_nonnull_expr(inner, value.span);
                            }
                        }
                        self.check_initializer_reads(inner);
                    }
                }
            }
            ExprKind::Binary {
                op: crate::ast::BinaryOp::LogicalAnd,
                left,
                right,
            } => {
                self.check_initializer_reads(left);
                let facts = self.condition_facts(left).0;
                let previous = self.fact_states(&facts);
                self.apply_facts(&facts);
                self.check_initializer_reads(right);
                self.restore_facts_after(&facts, &previous, right);
            }
            ExprKind::Binary {
                op: crate::ast::BinaryOp::LogicalOr,
                left,
                right,
            } => {
                self.check_initializer_reads(left);
                let facts = self.condition_facts(left).1;
                let previous = self.fact_states(&facts);
                self.apply_facts(&facts);
                self.check_initializer_reads(right);
                self.restore_facts_after(&facts, &previous, right);
            }
            ExprKind::Binary { op, left, right } => {
                let left_ty = self.ty(left);
                let right_ty = self.ty(right);
                if matches!(op, crate::ast::BinaryOp::Add | crate::ast::BinaryOp::Sub)
                    && (matches!(left_ty.kind, TyKind::Raw(_))
                        || matches!(right_ty.kind, TyKind::Raw(_)))
                    && self.unsafe_depth == 0
                {
                    self.report_unsafe(UnsafeOp::PointerArithmetic, value.span);
                }
                self.check_initializer_reads(left);
                self.check_initializer_reads(right);
            }
            ExprKind::Unary { op, operand } => {
                match op {
                    crate::ast::UnaryOp::AddressOf => {
                        if self.unsafe_depth == 0 {
                            self.report_unsafe(UnsafeOp::AddressOf, value.span);
                        }
                    }
                    crate::ast::UnaryOp::Deref => {
                        if self.unsafe_depth == 0 {
                            self.report_unsafe(UnsafeOp::Deref, value.span);
                        }
                        if self.ty(operand).nullable {
                            self.check_nonnull_expr(operand, value.span);
                        }
                    }
                    _ => {}
                }
                self.check_initializer_reads(operand);
            }
            ExprKind::Cast { value, .. } => self.check_initializer_reads(value),
            ExprKind::RawCast { value, .. } => {
                if matches!(self.ty(value).kind, TyKind::Raw(_)) && self.unsafe_depth == 0 {
                    self.report_unsafe(UnsafeOp::PointerCast, value.span);
                }
                self.check_initializer_reads(value);
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.check_initializer_reads(condition);
                let (then_facts, else_facts) = self.condition_facts(condition);
                let then_previous = self.fact_states(&then_facts);
                self.apply_facts(&then_facts);
                self.check_initializer_reads(then_value);
                self.restore_facts_after(&then_facts, &then_previous, then_value);
                let else_previous = self.fact_states(&else_facts);
                self.apply_facts(&else_facts);
                self.check_initializer_reads(else_value);
                self.restore_facts_after(&else_facts, &else_previous, else_value);
            }
            ExprKind::Unsafe(inner) => {
                self.unsafe_depth += 1;
                self.check_initializer_reads(inner);
                self.unsafe_depth -= 1;
            }
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.check_initializer_reads(&field.value);
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.check_initializer_reads(element);
                }
                if let Some(fill) = fill {
                    self.check_initializer_reads(fill);
                }
            }
            ExprKind::Template(pieces) => {
                for piece in pieces {
                    if let crate::ast::TemplatePiece::Placeholder(inner) = piece {
                        let expected = Ty {
                            kind: TyKind::Str,
                            nullable: false,
                        };
                        self.check_value_into(inner, &expected, inner.span);
                        self.check_initializer_reads(inner);
                    }
                }
            }
            ExprKind::Assign { target, value, .. } => {
                self.check_initializer_reads(target);
                self.check_initializer_reads(value);
            }
            ExprKind::Lambda { .. }
            | ExprKind::Int(_, _)
            | ExprKind::Float(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Error
            | ExprKind::Name(_) => {}
        }
    }

    pub(super) fn check_initializer_nulls(&mut self, expected: &Ty, value: &'a Expr) {
        match &value.kind {
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    let destination = self
                        .sema
                        .table
                        .instance_field(&self.ty(value), &field.name)
                        .unwrap_or_else(|| self.ty(&field.value));
                    self.check_initializer_nulls(&destination, &field.value);
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                let element = self.ty(value).iterated_element();
                for element_value in elements {
                    self.check_initializer_nulls(&element, element_value);
                }
                if let Some(fill) = fill {
                    self.check_initializer_nulls(&element, fill);
                }
            }
            ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.check_initializer_nulls(expected, then_value);
                self.check_initializer_nulls(expected, else_value);
                self.check_value_into(value, expected, value.span);
            }
            _ => self.check_value_into(value, expected, value.span),
        }
    }

    /// Reports a write through a `const` module binding or an immutable view.
    ///
    /// Mirrors the update path's module-level judgment: a `const` binding
    /// reports `E10023` first, and the immutable-view element rule runs
    /// otherwise, so a rejected write keeps exactly one diagnostic.
    fn check_initializer_write_target(&mut self, expr: &'a Expr) {
        let Some(PlaceTarget::Global(id, projections)) = self.place_target(expr) else {
            return;
        };
        let is_const = self
            .program
            .globals
            .get(&id)
            .is_some_and(|global| global.is_const);
        // A field update through a `raw` global reaches the pointee, not the
        // constant pointer binding.
        let through_pointer = self.writes_through_raw_global(&id, &projections);
        if is_const && !through_pointer {
            self.error(
                "E10023",
                format!("cannot assign to immutable '{}'", id.name),
                "declare it with `let` (mutable)",
                expr.span,
            );
            return;
        }
        self.check_global_immutable_view_write(&id, &projections, expr.span);
    }

    /// Walks one initializer expression for its write forms.
    fn walk_initializer_writes(&mut self, expr: &'a Expr) {
        match &expr.kind {
            ExprKind::Unary { op, operand } if op.is_update() => {
                if self.structural_len_target(operand) {
                    // A fixed array's structural `.len` names no storage, so
                    // the update reports the body's own rejection.
                    self.reject_structural_len_target(operand);
                } else {
                    self.check_initializer_write_target(operand);
                }
                self.walk_initializer_writes(operand);
            }
            ExprKind::Unary { operand, .. } => self.walk_initializer_writes(operand),
            ExprKind::Assign { target, value, .. } => {
                self.check_initializer_write_target(target);
                self.walk_initializer_writes(target);
                self.walk_initializer_writes(value);
            }
            ExprKind::Call { callee, args, .. } => {
                self.walk_initializer_writes(callee);
                for arg in args {
                    self.walk_initializer_writes(&arg.value);
                }
            }
            ExprKind::Index { base, index } => {
                self.walk_initializer_writes(base);
                self.walk_initializer_writes(index);
            }
            ExprKind::Member { base, .. } => self.walk_initializer_writes(base),
            ExprKind::Binary { left, right, .. } => {
                self.walk_initializer_writes(left);
                self.walk_initializer_writes(right);
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.walk_initializer_writes(condition);
                self.walk_initializer_writes(then_value);
                self.walk_initializer_writes(else_value);
            }
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                self.walk_initializer_writes(value)
            }
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.walk_initializer_writes(&field.value);
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.walk_initializer_writes(element);
                }
                if let Some(fill) = fill {
                    self.walk_initializer_writes(fill);
                }
            }
            ExprKind::Unsafe(inner) => self.walk_initializer_writes(inner),
            ExprKind::IntrinsicCall { args, .. } => {
                for arg in args {
                    if let crate::ast::IntrinsicArg::Expr(inner) = arg {
                        self.walk_initializer_writes(inner);
                    }
                }
            }
            ExprKind::Template(pieces) => {
                for piece in pieces {
                    if let crate::ast::TemplatePiece::Placeholder(inner) = piece {
                        self.walk_initializer_writes(inner);
                    }
                }
            }
            _ => {}
        }
    }

    /// Lowers one capture expression per recorded capture, in field order.
    ///
    /// A `Copy` capture reads the enclosing binding's value, so the environment
    /// holds its own copy. A borrow capture takes the enclosing place's address,
    /// so the lifted function reads or writes the original owner; a
    /// non-duplicable capture is therefore never moved.
    fn lower_captures(&mut self, site: usize, span: Span) -> Vec<Value> {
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
    fn lift_lambda(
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
                if !self.is_terminated() {
                    // Mirror `Stmt::Return`: the scope cleanup becomes a
                    // cleanup ladder the emitter runs after the returned value
                    // has been read. Running the cleanup before the terminator
                    // would release the temporary the returned expression still
                    // reads. The value's view-like positions may read storage
                    // this body releases, so their loans are created at the
                    // return and used after the cleanup: the liveness rule
                    // reports the escape.
                    let mut owners =
                        self.carried_view_owners(&returned, is_view_like(&self.returns));
                    owners.extend(self.carrier_return_owners(&returned, &self.returns));
                    let temp_loans: Vec<LoanId> = owners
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
        self.next_registration = saved_registration;
        self.next_owned_temp = saved_owned_temp;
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
    fn declare_lambda_param(&mut self, name: &str, ty: Ty) {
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
    fn declare_captures(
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

    /// Lowers a discarded expression statement, keeping any side effect it has.
    ///
    /// An expression statement is normally written for its side effect (Ch 05
    /// §4), so a call or update embedded in a wider expression must still run
    /// even though the result is dropped (`f() + 1;` calls `f`). The whole value
    /// is lowered and emitted as a discard, which preserves the short-circuit
    /// behavior of `&&`, `||`, and `?:` instead of running an embedded effect
    /// ahead of its guard. A value with no side effect lowers to nothing.
    ///
    /// A conditional lowers with discard-aware arms: either arm's fresh owning
    /// result materializes into a statement temporary the guard fills on that
    /// arm's path, so the statement's release frees exactly the arm that ran.
    pub(super) fn lower_discarded(&mut self, expr: &'a Expr) {
        self.lower_discarded_with(expr, false);
    }

    /// Lowers a discarded expression, keeping a pure value's runtime checks
    /// when `keep_checks` is set.
    ///
    /// An `assert` message is evaluated on every path, so an index or a
    /// division in a message that has no other effect still traps there.
    pub(super) fn lower_discarded_with(&mut self, expr: &'a Expr, keep_checks: bool) {
        let conditional = matches!(&expr.kind, ExprKind::Conditional { .. });
        if conditional {
            self.discard_conditional_depth += 1;
        }
        let value = self.lower_value(expr);
        if conditional {
            self.discard_conditional_depth -= 1;
        }
        if is_pure_value(&value) {
            if keep_checks && crate::ir::value_needs_guards(&value) {
                self.emit(Statement::Discard { value });
            }
            return;
        }
        // A bare call or template result has no literal field to materialize,
        // so bind an owning result to a statement temporary the pending
        // release frees. The expression-statement route handles its own calls;
        // this covers a call reached through a discard-only position such as a
        // structural `len` operand, and a discarded template result.
        if matches!(
            &value.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Template(_)
        ) && self.discard_binds_owner(&value.ty)
        {
            self.bind_discarded_owner(value);
            return;
        }
        // A bare literal statement has no conditional arm to defer, so its
        // fresh leaves materialize here: every leaf with an effect binds to its
        // own statement temporary and releases when the statement ends, while
        // a place leaf stays a read.
        let value = self.materialize_discarded_literal(value);
        // A projection of a fresh call result names no storage that outlives
        // the statement. Bind its ownerless root so the root's remaining
        // fields release; a chain that already roots in storage stays a read.
        let value = if matches!(&value.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) {
            self.bind_ownerless_projection_root(value)
        } else {
            value
        };
        self.emit(Statement::Discard { value });
    }

    /// Evaluates the side effects of a fixed-array `len` operand.
    ///
    /// The extent is structural, so the operand's value is not needed. This
    /// evaluates only what the language would run: a call's side effects, an
    /// index's bounds guard and index expression, and a conditional's
    /// condition. A conditional with a caller-backed arm never discards the
    /// whole value; that would move the place arm and free the caller's
    /// storage. A conditional whose arms are all fresh discards the selected
    /// arm path-aware.
    pub(super) fn evaluate_len_operand_effects(&mut self, expr: &'a Expr) {
        if super::is_pure_place(expr) {
            return;
        }
        match &expr.kind {
            ExprKind::Call { .. } => self.lower_discarded(expr),
            // A discarded conditional evaluates the selected arm. The discard
            // emitter keeps a place-rooted arm a read and releases only a fresh
            // arm, so a mixed conditional runs the fresh path without moving
            // the caller's storage.
            ExprKind::Conditional { .. } => self.lower_discarded(expr),
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.evaluate_len_operand_effects(element);
                }
                if let Some(fill) = fill {
                    self.evaluate_len_operand_effects(fill);
                }
            }
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.evaluate_len_operand_effects(&field.value);
                }
            }
            ExprKind::Template(pieces) => {
                for piece in pieces {
                    if let crate::ast::TemplatePiece::Placeholder(inner) = piece {
                        self.evaluate_len_operand_effects(inner);
                    }
                }
            }
            ExprKind::Index { .. } => {
                // The read evaluates the base and index and runs the bounds
                // guard; it moves no storage.
                self.lower_discarded(expr);
            }
            ExprKind::Member { base, .. } => self.evaluate_len_operand_effects(base),
            ExprKind::Cast { .. } | ExprKind::RawCast { .. } => self.lower_discarded(expr),
            ExprKind::Unsafe(inner) => self.evaluate_len_operand_effects(inner),
            ExprKind::IntrinsicCall { .. } => self.lower_discarded(expr),
            // Literals and lambda values have no run-time effect; a pure
            // name/member was handled by the first check.
            _ => {}
        }
    }

    /// True when a value carries a deferred discard effect.
    ///
    /// A loop test re-evaluates its condition every iteration, so a deferred
    /// `len` effect must fill a per-test temporary. The walk follows the same
    /// shapes the effect lowering produces.
    pub(super) fn contains_discard_then(value: &Value) -> bool {
        match &value.kind {
            ValueKind::DiscardThen { .. } => true,
            ValueKind::Binary { left, right, .. } => {
                Self::contains_discard_then(left) || Self::contains_discard_then(right)
            }
            ValueKind::Unary { operand, .. } => Self::contains_discard_then(operand),
            ValueKind::Cast { value: inner, .. } => Self::contains_discard_then(inner),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                Self::contains_discard_then(condition)
                    || Self::contains_discard_then(then_value)
                    || Self::contains_discard_then(else_value)
            }
            ValueKind::Member { base, .. } => Self::contains_discard_then(base),
            ValueKind::Index { base, index } => {
                Self::contains_discard_then(base) || Self::contains_discard_then(index)
            }
            ValueKind::Call { args, receiver, .. } => {
                receiver
                    .as_deref()
                    .is_some_and(Self::contains_discard_then)
                    || args.iter().any(Self::contains_discard_then)
            }
            ValueKind::Intrinsic { args, .. } => {
                args.iter().any(Self::contains_discard_then)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| Self::contains_discard_then(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(Self::contains_discard_then)
                    || fill
                        .as_deref()
                        .is_some_and(Self::contains_discard_then)
            }
            ValueKind::Template(pieces) => pieces.iter().any(|piece| match piece {
                ValuePiece::Literal(_) => false,
                ValuePiece::Placeholder { value: inner, .. } => Self::contains_discard_then(inner),
            }),
            ValueKind::Materialize { value: inner, .. } => {
                Self::contains_discard_then(inner)
            }
            _ => false,
        }
    }

    /// Binds a fresh projection root to a statement temporary.
    ///
    /// A `len` operand such as `(S { keep: grow(), arr: [1, 2] }).arr` reads
    /// the member but must release the literal's other fields. Binding the
    /// root to a temporary makes the ordinary guarded fill release the
    /// previous value on every evaluation, including a growable field whose
    /// drop has no C expression form. A place root stays a read.
    fn materialize_discard_projection_root(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.materialize_discard_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.materialize_discard_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            _ => value,
        }
    }

    /// Materializes one fresh root, leaving a place or temporary alone.
    fn materialize_discard_root(&mut self, value: Value) -> Value {
        match &value.kind {
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                self.materialize_discard_projection_root(value)
            }
            ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
            | ValueKind::StructLit { .. }
            | ValueKind::ArrayLit { .. }
            | ValueKind::Conditional { .. } => self.materialize_guard_operand(value),
            _ => value,
        }
    }

    /// Lowers a fixed-array `len` operand's effects to a value.
    ///
    /// The structural extent needs no storage, but the operand's own effects
    /// still run on the path that evaluates it. A conditional becomes a
    /// conditional of effect values, a literal or template recurses into its
    /// elements or fields, and a call or other fresh value binds through the
    /// ordinary guarded materialization so its result is released. A place
    /// projection stays a read; only its index and bounds checks run.
    fn lower_len_operand_effects_value(&mut self, expr: &'a Expr) -> Value {
        if super::is_pure_place(expr) {
            return Value {
                ty: self.ty(expr),
                occurrence: None,
                kind: ValueKind::Aggregate,
            };
        }
        match &expr.kind {
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition = self.lower_value(condition);
                let then_value = self.lower_len_operand_effects_value(then_value);
                let else_value = self.lower_len_operand_effects_value(else_value);
                Value {
                    ty: Ty::usize_ty(),
                    occurrence: None,
                    kind: ValueKind::Conditional {
                        condition: Box::new(condition),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                let elements = elements
                    .iter()
                    .map(|element| self.lower_len_operand_effects_value(element))
                    .collect();
                let fill = fill
                    .as_ref()
                    .map(|fill| Box::new(self.lower_len_operand_effects_value(fill)));
                Value {
                    ty: self.ty(expr),
                    occurrence: None,
                    kind: ValueKind::ArrayLit { elements, fill },
                }
            }
            ExprKind::StructLiteral { name, fields, .. } => {
                let fields = fields
                    .iter()
                    .map(|field| {
                        (
                            field.name.clone(),
                            self.lower_len_operand_effects_value(&field.value),
                        )
                    })
                    .collect();
                Value {
                    ty: self.ty(expr),
                    occurrence: None,
                    kind: ValueKind::StructLit {
                        name: name.segments.last().cloned().unwrap_or_default(),
                        fields,
                    },
                }
            }
            ExprKind::Template(pieces) => {
                let pieces = pieces
                    .iter()
                    .map(|piece| match piece {
                        crate::ast::TemplatePiece::Literal(bytes) => {
                            ValuePiece::Literal(String::from_utf8_lossy(bytes).into_owned())
                        }
                        crate::ast::TemplatePiece::Placeholder(inner) => {
                            ValuePiece::Placeholder {
                                value: self.lower_len_operand_effects_value(inner),
                                owned: false,
                            }
                        }
                    })
                    .collect();
                Value {
                    ty: self.ty(expr),
                    occurrence: None,
                    kind: ValueKind::Template(pieces),
                }
            }
            ExprKind::Member { .. } | ExprKind::Index { .. } => {
                let value = self.lower_value(expr);
                if matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) {
                    self.materialize_discard_projection_root(value)
                } else {
                    value
                }
            }
            ExprKind::Unsafe(inner) => self.lower_len_operand_effects_value(inner),
            _ => {
                let value = self.lower_value(expr);
                self.materialize_guard_operand(value)
            }
        }
    }

    /// Gives a discarded literal's fresh leaves their own released temporaries.
    ///
    /// The bare statement spelling has no conditional arm to defer through, so
    /// each leaf of a literal binds through the same recursion the conditional
    /// discard uses: a leaf that already travels through a temporary registers
    /// its release, a leaf with an effect (a call, a closure call, or an
    /// update, whether or not it owns storage) materializes into its own
    /// statement temporary the statement's release frees, a leaf that projects
    /// fresh storage binds that root first, and a place leaf stays a read.
    fn materialize_discarded_literal(&mut self, value: Value) -> Value {
        let Value { ty, kind, .. } = value;
        match kind {
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let fields = fields
                    .into_iter()
                    .map(|(field_name, field)| {
                        let position = declared
                            .iter()
                            .find(|(declared, _)| declared == &field_name)
                            .map(|(_, field_ty)| field_ty.clone())
                            .unwrap_or_else(|| field.ty.clone());
                        (field_name, self.materialize_discarded_field(field, &position))
                    })
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let element = ty.iterated_element();
                let elements = elements
                    .into_iter()
                    .map(|element_value| {
                        self.materialize_discarded_field(element_value, &element)
                    })
                    .collect();
                let fill =
                    fill.map(|fill| Box::new(self.materialize_discarded_field(*fill, &element)));
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            other => Value::new(ty, other),
        }
    }

    /// Defers a discarded conditional arm's fresh owning result.
    ///
    /// A conditional statement discards whichever arm it selects, so a fresh
    /// result the arm allocated must bind to a statement temporary the guard
    /// fills on that arm's path; the temporary joins the statement's release
    /// set and is freed exactly once. A place-derived or already bound arm
    /// keeps reading its storage instead of moving it, because the discard
    /// never takes ownership of the arm's value.
    ///
    /// A fixed-array projection arm (a field or element of a fresh call result)
    /// binds its root even when the array itself owns nothing: the per-arm
    /// store copies from the arm, and C has no lvalue for a member of an
    /// rvalue.
    fn defer_discarded_arm(&mut self, value: Value) -> Value {
        if self.discard_conditional_depth == 0 {
            return value;
        }
        if value.ty.is_fixed_array()
            && matches!(
                &value.kind,
                ValueKind::Member { .. } | ValueKind::Index { .. }
            )
        {
            return self.bind_guarded_fixed_array_root(value);
        }
        if !self.discard_binds_owner(&value.ty)
            || !matches!(
                &value.kind,
                ValueKind::Call { .. }
                    | ValueKind::ClosureCall { .. }
                    | ValueKind::StructLit { .. }
                    | ValueKind::Member { .. }
                    | ValueKind::Index { .. }
            )
        {
            return value;
        }
        // A projection arm binds its ownerless root through the deferred fill:
        // the root's storage materializes on the arm's own path and releases
        // when the statement ends, while the projected member stays a read. A
        // chain that already roots in storage keeps its spelling.
        if matches!(&value.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) {
            return self.bind_guarded_projection_root(value);
        }
        // A struct literal whose fields all name fresh results materializes as
        // one value. A field that reads a place, an already bound temporary,
        // or an aggregate built from either is a read the discard never
        // stores: that field stays inline, and only the fresh owning fields
        // materialize, each into its own statement temporary. The literal
        // itself stays inline too, because nothing consumes it and a release
        // of it would free storage the place fields still own.
        let value = match value.kind {
            ValueKind::StructLit { name, fields } => {
                let aliases = fields
                    .iter()
                    .any(|(_, field)| self.field_aliases_owned_storage(field));
                if aliases {
                    let declared = self.instance_fields(&value.ty, &name);
                    let fields = fields
                        .into_iter()
                        .map(|(field_name, field)| {
                            let position = declared
                                .iter()
                                .find(|(declared, _)| declared == &field_name)
                                .map(|(_, field_ty)| field_ty.clone())
                                .unwrap_or_else(|| field.ty.clone());
                            (field_name, self.materialize_discarded_field(field, &position))
                        })
                        .collect();
                    return Value::new(value.ty, ValueKind::StructLit { name, fields });
                }
                Value::new(value.ty, ValueKind::StructLit { name, fields })
            }
            other => Value::new(value.ty, other),
        };
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        self.register_pending_release(temp, &ty);
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: false,
            },
        )
    }

    /// Gives one discarded literal field the owner its value needs.
    ///
    /// A field that already names an owner — a place read or a bound
    /// temporary — stays inline, because the discard reads it while that
    /// owner's own cleanup frees it. A field with an effect materializes into
    /// its own statement temporary, whether or not it owns storage, so the
    /// effect runs and the statement's release frees exactly what the field
    /// allocated. A view position that projects fresh storage binds its root
    /// first, so the root's remaining fields release with the statement while
    /// an owning position keeps its consuming path.
    fn materialize_discarded_field(&mut self, field: Value, position: &Ty) -> Value {
        // A field that already travels through a materialized temporary keeps
        // that single owner. The temporary may have been prepared for the
        // literal store the discard never performs, so a missing release is
        // registered here: the statement then frees the storage exactly once.
        match &field.kind {
            ValueKind::Materialize {
                destination: Some(_), ..
            } => return field,
            ValueKind::Materialize {
                temp: Some(temp),
                ..
            }
            | ValueKind::Temp(temp) => {
                if !self.has_pending_release(*temp, &field.ty) {
                    self.register_pending_release(*temp, &field.ty);
                }
                return field;
            }
            _ => {}
        }
        // A view position that projects fresh storage binds its root through
        // the statement's deferred fill, so the root's remaining fields release
        // when the statement ends even though the projected value is dropped.
        // A chain that already roots in storage keeps its spelling.
        if (is_view_like(position) || is_view(&field.ty))
            && !self.projects_from_place(&field)
            && matches!(field.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
        {
            return self.bind_guarded_projection_root(field);
        }
        // An aggregate recurses: a nested literal's or an array literal's
        // fresh leaves each bind through this rule, so every one of them gets
        // its own released temporary while the place leaves stay reads. The
        // aggregate itself stays inline, because nothing consumes it and its
        // place leaves still own their storage.
        let ty = field.ty.clone();
        match field.kind {
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let fields = fields
                    .into_iter()
                    .map(|(field_name, field)| {
                        let position = declared
                            .iter()
                            .find(|(declared, _)| declared == &field_name)
                            .map(|(_, field_ty)| field_ty.clone())
                            .unwrap_or_else(|| field.ty.clone());
                        (field_name, self.materialize_discarded_field(field, &position))
                    })
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let element = ty.iterated_element();
                let elements = elements
                    .into_iter()
                    .map(|element_value| {
                        self.materialize_discarded_field(element_value, &element)
                    })
                    .collect();
                let fill =
                    fill.map(|fill| Box::new(self.materialize_discarded_field(*fill, &element)));
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            other => {
                let field = Value::new(ty, other);
                // A field whose chain reads storage another owner holds stays
                // a read: materializing it would give a second owner the same
                // storage, and the owner's cleanup frees it once.
                if self.field_aliases_owned_storage(&field) {
                    return field;
                }
                if !is_pure_value(&field) {
                    return self.materialize_guard_operand(field);
                }
                if !(self.owns_drop(&field.ty) || self.maybe_owns(&field.ty)) {
                    return field;
                }
                self.materialize_guard_operand(field)
            }
        }
    }

    /// True when a guard-materialized field reads storage another owner holds.
    ///
    /// A field that reads a place, an already bound temporary, or a projection
    /// of either is copied by the aggregate store, so releasing the
    /// materialized aggregate would free storage the source still owns. An
    /// aggregate built from such fields is covered too, because the same copy
    /// reaches them through the field's own store; a conditional field counts
    /// when either arm does, because the chosen arm supplies its value; a
    /// fresh call or a literal of fresh results aliases nothing. A duplicable
    /// field carries no storage, so it never counts.
    fn field_aliases_owned_storage(&self, value: &Value) -> bool {
        if !(self.owns_drop(&value.ty) || self.maybe_owns(&value.ty)) {
            return false;
        }
        if self.projects_from_place(value) {
            return true;
        }
        match &value.kind {
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| self.field_aliases_owned_storage(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements
                    .iter()
                    .any(|element| self.field_aliases_owned_storage(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.field_aliases_owned_storage(fill))
            }
            // Whichever arm the condition selects supplies the field's value,
            // so an aliasing arm aliases it on that path; the aggregate stays
            // inline when either arm reads owned storage.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.field_aliases_owned_storage(then_value)
                    || self.field_aliases_owned_storage(else_value)
            }
            _ => false,
        }
    }

    /// True when a discarded result needs a statement temporary to release.
    ///
    /// An owned or maybe-owning result keeps storage alive past its
    /// expression, so the statement needs a destination the pending release
    /// can free; a duplicable result owns nothing, and a fixed-array result
    /// already releases through the discard path's own destination.
    pub(super) fn discard_binds_owner(&self, ty: &Ty) -> bool {
        !ty.is_unknown()
            && !ty.is_fixed_array()
            && (self.owns_drop(ty) || self.maybe_owns(ty))
    }

    /// Binds a discarded owning result to a declared statement temporary.
    ///
    /// The result assigns into the temporary and the pending release runs at
    /// the statement's end, so a discarded expression's storage is freed
    /// exactly once on every path the statement reaches.
    pub(super) fn bind_discarded_owner(&mut self, value: Value) {
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        self.register_pending_release(temp, &ty);
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty,
        };
        self.emit(Statement::Assign { target, value });
    }

    /// The declared type of a materialized temporary.
    ///
    /// A call expression's recorded type may still name the callee's type
    /// parameters (a dot call on a generic receiver), so the temporary would
    /// be declared with the unsubstituted type. The callee's own declared
    /// return type, resolved in its declaring module, is substituted with the
    /// call's type arguments instead; every other value keeps its type.
    ///
    /// The recorded type cannot be substituted by name: inside a generic
    /// function it may already name the enclosing function's parameters, and
    /// one of those can share a name with a callee parameter (`arrayNew<T>`
    /// called with `Box<GB<T>>` inside `tree<T>`), which would be captured.
    pub(super) fn materialized_ty(&self, value: &Value) -> Ty {
        let ty = value.ty.clone();
        if !mentions_type_param(&ty) {
            return ty;
        }
        match &value.kind {
            ValueKind::Call {
                callee, type_args, ..
            } => {
                let Some(Callee::User(decl)) = self.program.callee(callee) else {
                    return ty;
                };
                if type_args.is_empty() || decl.type_params.len() != type_args.len() {
                    return ty;
                }
                let Some(module) = self.declaring_module(decl) else {
                    return ty;
                };
                let declared: Vec<String> =
                    decl.type_params.iter().map(|param| param.name.clone()).collect();
                let returns = crate::types::resolve_ty_folded(
                    &decl.returns,
                    &declared,
                    &self.sema.table,
                    module,
                    self.loaded,
                );
                let bindings: BTreeMap<String, Ty> =
                    declared.into_iter().zip(type_args.iter().cloned()).collect();
                crate::types::substitute(&returns, &bindings)
            }
            // The recorded element type of a dot-call result still names the
            // callee's parameter; the base's resolved type supplies the
            // concrete element instead.
            ValueKind::Index { base, .. } => {
                let element = self.materialized_ty(base).iterated_element();
                if !element.is_unknown() {
                    return element;
                }
                ty
            }
            _ => ty,
        }
    }

    /// Defers a side-effecting guarded operand into a temporary, evaluated once.
    ///
    /// A runtime guard and the operation it protects both read the operand. An
    /// operand with no side effect is safe to render twice, so it is returned
    /// unchanged. A side-effecting one (a call such as `a[next()]` or
    /// `10/d()`) is wrapped in a [`ValueKind::Materialize`] so both reads see
    /// the same value and the call runs once. The assignment that fills the
    /// temporary is emitted by the guard, which keeps it on the path where the
    /// operand is actually evaluated. A fixed array is left alone unless the
    /// operand is a call: C cannot assign a place read to a temporary, but a
    /// by-value fixed-array call is written through its hidden trailing
    /// out-parameter, which the materialize guard arms emit.
    pub(super) fn materialize_guard_operand(&mut self, value: Value) -> Value {
        if is_pure_value(&value) || value.ty.is_closure() {
            return value;
        }
        let fixed_array = matches!(
            &value.ty.kind,
            TyKind::Array { extents, .. } if extents.iter().all(Option::is_some)
        );
        // A fixed-array call writes into the temporary through its hidden
        // out-parameter, so no array assignment is emitted. A fixed-array
        // conditional whose arm is such a call (or a fresh projection) has no
        // C expression form either, so it fills the temporary through the
        // per-arm store. Every other fixed-array value keeps its array-decay
        // spelling.
        let constructor = matches!(
            value.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. }
        ) || (matches!(value.kind, ValueKind::Conditional { .. })
            && (self.arms_project_through_conditional(&value)
                || self.conditional_has_ownerless_projection_arm(&value)
                || self.conditional_needs_arm_fill(&value)));
        if fixed_array && !constructor {
            return value;
        }
        // A type that mentions a generic parameter materializes like any
        // other: the temporary is declared with the substituted type per
        // instance, and a maybe-owning release is a no-op for a duplicable one.
        // The value is assigned to the temporary where the guard runs, not
        // here: an operand inside `&&`/`||`/`?:` is evaluated only on the path
        // that reaches it, so a statement emitted now would run it even when
        // the left operand short-circuits.
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.mark_destination_temp(temp);
        self.register_pending_release(temp, &ty);
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: false,
            },
        )
    }

    /// Materializes a conditionally evaluated literal whose fields only a
    /// store can fill.
    ///
    /// Unlike [`Self::materialize_guard_operand`] the literal is judged by its
    /// fields, not by purity: a literal of pure operands can still carry a
    /// fixed-array field no C brace list can spell, so it fills a destination
    /// temporary on the path that evaluates it. The fill's release frees the
    /// fresh roots the field values bound.
    pub(super) fn materialize_guard_literal(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        self.mark_destination_temp(temp);
        self.register_pending_release(temp, &ty);
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: false,
            },
        )
    }

    /// Routes a deferred carrier's conditional arms through the literal store.
    ///
    /// A ternary arm keeps the enclosing eager-arm flag, so an arm literal with
    /// a call-filled fixed-array field would otherwise keep the compound-literal
    /// call without the hidden destination. The deferred carrier needs each arm
    /// wrapped in the guarded literal materialization, so the hidden destination
    /// is passed where the arm is evaluated. A non-conditional value is
    /// returned unchanged.
    fn materialize_deferred_conditional_arms(&mut self, value: Value) -> Value {
        let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = value.kind
        else {
            return value;
        };
        let then_value = self.materialize_deferred_carrier_arm(*then_value);
        let else_value = self.materialize_deferred_carrier_arm(*else_value);
        Value::new(
            value.ty,
            ValueKind::Conditional {
                condition,
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
        )
    }

    /// Wraps one deferred carrier arm that only a guarded literal store fills.
    ///
    /// A nested conditional recurses, and a struct literal whose fixed-array
    /// field has no compound-literal form takes the guarded literal form. Every
    /// other arm keeps its spelling.
    fn materialize_deferred_carrier_arm(&mut self, value: Value) -> Value {
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            return self.materialize_deferred_conditional_arms(value);
        }
        if matches!(value.kind, ValueKind::StructLit { .. })
            && self.literal_fields_need_stores(&value)
        {
            return self.materialize_guard_literal(value);
        }
        value
    }

    /// Binds a value whose evaluation position matters to a statement temporary.
    ///
    /// Evaluation is strictly left-to-right, and C leaves the order of a
    /// binary's operands and a call's arguments unspecified. When one of them
    /// updates a place, the update and every value the update can affect are
    /// stored into temporaries where they are lowered, so the operation reads
    /// the temporaries and the emitted C has one defined order. Only a value
    /// whose copy carries no ownership is pinned — the update leaves and the
    /// reads they can affect are scalars — and a constant has no position to
    /// lose. A guarded operand keeps its existing spelling, because a statement
    /// emitted here would run on a path that may skip it. A loop condition
    /// re-evaluates its operands every iteration, so its pin defers to a
    /// per-iteration materialization instead of a statement before the loop.
    pub(super) fn pin_update_value(&mut self, value: Value) -> Value {
        if self.defer_move_outs > 0 {
            // A conditionally evaluated operand keeps a statement-free
            // spelling, so its updating part settles through the deferred
            // fill: the update completes at its source position on the path
            // that evaluates the operand, and the enclosing expression reads
            // the filled temporary instead of an unsequenced update. A scalar
            // that already fills its own temporary there (an integer update)
            // is settled at that position, so a second copy adds nothing.
            if matches!(value.kind, ValueKind::Materialize { .. })
                && self.sema.table.duplicable(&value.ty)
            {
                return value;
            }
            // A read of owned storage (an element, a member, a dereference)
            // is lent, not owned: copying it into a temporary that the
            // statement releases would free the value the container still
            // owns. It keeps its place, exactly as an eager pin leaves it.
            if (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                && matches!(
                    value.kind,
                    ValueKind::Place(_)
                        | ValueKind::Member { .. }
                        | ValueKind::Index { .. }
                        | ValueKind::Unary {
                            op: UnaryOp::Deref,
                            ..
                        }
                )
            {
                return value;
            }
            // A lent selection (`run ? a : b` of reads whose type may own,
            // passed to a lend) reads the selected place on the evaluated
            // path, exactly as a single lent read does, when no arm has a
            // run-time index or dereference a later operand could change.
            if self.pin_lends && self.is_lent_selection(&value) && selects_plain_places(&value) {
                return self.pin_selection_condition(value);
            }
            // A pure scalar read keeps its position too: a later operand on
            // the same path may change what it reads (`c && i + i++ == 2`),
            // so it is copied by a forced deferred fill. A constant and a
            // filled temporary have no position to lose.
            if is_pure_value(&value)
                && self.sema.table.duplicable(&value.ty)
                && !value.ty.is_fixed_array()
                && !matches!(
                    value.kind,
                    ValueKind::Int(_)
                        | ValueKind::Float(_)
                        | ValueKind::Char(_)
                        | ValueKind::Str(_)
                        | ValueKind::Bool(_)
                        | ValueKind::Null
                        | ValueKind::Temp(_)
                )
            {
                return self.materialize_forced(value, false);
            }
            return self.materialize_guard_operand(value);
        }
        if self.in_loop_condition && !self.loop_condition_statements {
            return self.materialize_loop_condition_operand(value);
        }
        // An eagerly evaluated operand that already defers its fill (a
        // side-effecting index or divisor) would otherwise be filled by the
        // consuming statement's guards, after every later operand's pin; it is
        // settled here instead, at its own position.
        if let ValueKind::Materialize {
            temp: Some(_),
            destination: None,
            move_outs,
            value_move_outs,
            ..
        } = &value.kind
        {
            if move_outs.is_empty()
                && value_move_outs.is_empty()
                && self.sema.table.duplicable(&value.ty)
            {
                return self.settle_projection_base(value);
            }
            return value;
        }
        if !(self.sema.table.duplicable(&value.ty)
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update()))
            || matches!(
                value.kind,
                ValueKind::Int(_)
                    | ValueKind::Float(_)
                    | ValueKind::Char(_)
                    | ValueKind::Str(_)
                    | ValueKind::Bool(_)
                    | ValueKind::Null
                    | ValueKind::Aggregate
                    | ValueKind::Temp(_)
                    | ValueKind::Materialize { .. }
            )
        {
            return value;
        }
        // A read of storage whose type may own at an instance (a value of
        // type `T`, or a member, element or pointee of one) stays owned by
        // its place. The snapshot only fixes where the value is read, so it
        // is marked as owning nothing: at an owning instance it is a second
        // name for the caller's value, never a value to release.
        let lent_read = self.is_lent_read(&value) || (self.pin_lends && self.is_lent_selection(&value));
        let value = if value.ty.is_fixed_array() {
            self.bind_fixed_array_root(value)
        } else {
            value
        };
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        if lent_read {
            self.mark_lent_snapshot_temp(temp);
            self.emit(Statement::Adopt { target, value });
        } else {
            self.emit(Statement::Assign { target, value });
        }
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// Lowers a `++`/`--` on an integer place whose result is read.
    ///
    /// In a generic body the place's type is a type parameter; the update is
    /// lowered the same way, and the emitter renders each instance with its
    /// own width, or with the C operator for a float instance.
    ///
    /// The update always stores its result into a fresh statement temporary,
    /// and the consumer reads the temporary, so the emitter can spell the
    /// update through the unsigned form (signed overflow is undefined in C,
    /// while the language wraps `++` at the limit). The temporary is never the
    /// enclosing assignment's target: `y = y++` must store the old value, not
    /// read back the one the update wrote.
    ///
    /// The emitter renders the place once as a read and once as a write, so
    /// a pointer that is not a stable local (`(*pick(q))++`) is pinned first
    /// and evaluated once. An element index needs no pin: a side-effecting
    /// index already fills its own temporary once, through the guards of the
    /// statement that performs the update.
    ///
    /// The pin follows the context, as [`Self::pin_update_value`] chooses it:
    /// an eagerly evaluated update is a statement at its own position, so
    /// later operands' pins run after it; inside a short-circuit right side, a
    /// `?:` arm, or a loop condition it is a deferred fill on the path that
    /// evaluates it, and the pointer pin defers with it.
    fn lower_integer_update(&mut self, op: UnaryOp, operand: &'a Expr, ty: Ty) -> Value {
        let place = self.lower_value(operand);
        let deferred = self.defer_move_outs > 0
            || (self.in_loop_condition && !self.loop_condition_statements);
        let place = self.pin_deref_projection(place, deferred);
        let update = Value::new(
            ty,
            ValueKind::Unary {
                op,
                operand: Box::new(place),
            },
        );
        self.pin_update_value(update)
    }

    /// Collects the leaf elements of a fixed-array literal in source order:
    /// a nested fixed-array literal (a row) contributes its own leaves, and a
    /// fill comes after the elements it follows.
    fn collect_fixed_literal_leaves(
        &self,
        elements: &'a [Expr],
        fill: Option<&'a Expr>,
        leaves: &mut Vec<&'a Expr>,
    ) {
        for element in elements.iter().chain(fill) {
            match &element.kind {
                ExprKind::ArrayLiteral { elements, fill } if self.is_fixed_array_literal(element) => {
                    self.collect_fixed_literal_leaves(elements, fill.as_deref(), leaves);
                }
                _ => leaves.push(element),
            }
        }
    }

    /// True when `expr` is an array literal of a fixed-array type, which is
    /// stored element by element.
    fn is_fixed_array_literal(&self, expr: &Expr) -> bool {
        matches!(expr.kind, ExprKind::ArrayLiteral { .. }) && self.ty(expr).is_fixed_array()
    }

    /// The next leaf's order pin from the enclosing fixed-array literal, or
    /// no pin when there is none (a guarded or loop context).
    fn next_literal_leaf_pin(&mut self) -> bool {
        self.literal_leaf_pins
            .as_mut()
            .and_then(|pins| pins.pop_front())
            .unwrap_or(false)
    }

    /// True when an order pin may store this literal operand in a temporary.
    ///
    /// A fixed-array operand keeps its element-wise store (a copy through a
    /// temporary would also drop a `volatile` qualifier), and inside a guarded
    /// or loop context only a copyable, non-owning operand is pinned: an owned
    /// operand there would be released by the deferred fill while the literal
    /// also owns it.
    fn literal_operand_pinnable(&self, value: &Value) -> bool {
        if value.ty.is_fixed_array() {
            return false;
        }
        let eager = self.defer_move_outs == 0
            && (!self.in_loop_condition || self.loop_condition_statements);
        eager || (self.sema.table.duplicable(&value.ty) && !self.maybe_owns(&value.ty))
    }

    /// Pins one literal operand at its source position when the literal
    /// contains an update or a template placeholder.
    ///
    /// A C initializer list leaves its operands' order unspecified, and a
    /// template copy emits a statement at its own field, so every earlier
    /// operand of such a literal binds where it stands. A duplicable value or
    /// an update uses the plain statement temporary. An owning call or an
    /// owning non-fixed `StructLit` binds to an adopting `Statement::Adopt`
    /// temporary: the literal stores the handle/fields and a loop re-entry must
    /// not release a value the literal now owns. A fixed-array value keeps the
    /// existing element-wise store path. A non-owning aggregate or an `ArrayLit`
    /// stays inline; a value that already names a place keeps its consuming
    /// move, and a guarded operand keeps its deferred fill.
    fn pin_literal_operand(&mut self, value: Value) -> Value {
        if self.defer_move_outs > 0 || (self.in_loop_condition && !self.loop_condition_statements) {
            return self.pin_update_value(value);
        }
        if self.sema.table.duplicable(&value.ty)
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update())
        {
            return self.pin_update_value(value);
        }
        if value.ty.is_unknown()
            || !matches!(
                value.kind,
                ValueKind::Call { .. }
                    | ValueKind::ClosureCall { .. }
                    | ValueKind::StructLit { .. }
                    | ValueKind::ArrayLit { .. }
            )
        {
            return value;
        }
        // A pinned owning call or aggregate is adopted: the literal stores its
        // handle/fields, and a loop re-entry must not release a value the
        // literal now owns. A fixed array keeps the existing store path, which
        // handles the element-wise copy and move. A non-owning aggregate keeps
        // its inline value.
        if value.ty.is_fixed_array() {
            self.materialize_value(value)
        } else if matches!(value.kind, ValueKind::Call { .. } | ValueKind::ClosureCall { .. })
            && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty))
        {
            self.materialize_adopted_operand(value)
        } else if matches!(value.kind, ValueKind::StructLit { .. })
            && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty))
        {
            self.materialize_adopted_operand(value)
        } else if matches!(value.kind, ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. }) {
            value
        } else {
            self.materialize_value(value)
        }
    }

    /// Stores an owning operand at its source position without a previous-value
    /// release.
    ///
    /// The consumer (a literal field or a template part) adopts the value. The
    /// temporary is a non-owning alias: a loop re-entry overwrites it without
    /// freeing the storage the consumer already owns.
    fn materialize_adopted_operand(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        if !(self.owns_drop(&ty) || self.maybe_owns(&ty)) {
            return self.materialize_value(value);
        }
        let temp = self.new_temp(ty.clone());
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit(Statement::Adopt { target, value });
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// True when `value` reads storage whose type may own at an instance: a
    /// value of type `T`, or a member, element or pointee of one.
    ///
    /// The storage keeps owning the value, so an order-pin snapshot of such a
    /// read is a second name for it and must never be released.
    fn is_lent_read(&self, value: &Value) -> bool {
        self.maybe_owns(&value.ty)
            && matches!(
                value.kind,
                ValueKind::Place(_)
                    | ValueKind::Member { .. }
                    | ValueKind::Index { .. }
                    | ValueKind::Unary {
                        op: UnaryOp::Deref,
                        ..
                    }
            )
    }

    /// True when `value` is a conditional that selects only lent reads of a
    /// type that may own at an instance, or statement temporaries the
    /// statement's own cleanup releases (a fresh arm already filled on its
    /// branch, or filled on its path by a guarded materialization). Passed to a lend, its snapshot names the selected value and
    /// owns nothing.
    fn is_lent_selection(&self, value: &Value) -> bool {
        fn arms_lent(checker: &FunctionChecker<'_, '_>, value: &Value) -> bool {
            match &value.kind {
                ValueKind::Conditional {
                    then_value,
                    else_value,
                    ..
                } => arms_lent(checker, then_value) && arms_lent(checker, else_value),
                ValueKind::Temp(_) => true,
                // A fresh arm filled on its own path into a temporary that the
                // statement's cleanup releases.
                ValueKind::Materialize {
                    temp: Some(temp),
                    adopting: false,
                    ..
                } => checker.has_pending_release(*temp, &value.ty),
                _ => checker.is_lent_read(value),
            }
        }
        matches!(value.kind, ValueKind::Conditional { .. })
            && self.maybe_owns(&value.ty)
            && !value.ty.is_unknown()
            && arms_lent(self, value)
    }

    /// Pins the condition of a lent selection read in place: the condition is
    /// a scalar a later operand may change, so it is fixed at its own
    /// position, while the arms stay reads of their places.
    fn pin_selection_condition(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition = self.pin_update_value(*condition);
                Value::new(
                    value.ty,
                    ValueKind::Conditional {
                        condition: Box::new(condition),
                        then_value,
                        else_value,
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Takes the order pin of a call argument whose parameter only lends it.
    ///
    /// A conditional of lent reads is selected without moving either arm: the
    /// pin's snapshot names the chosen place's value, which the place keeps
    /// owning. A fresh arm of such a conditional is first filled on its own
    /// branch at this position, where the statement's cleanup releases it, so
    /// only lent reads and released temporaries remain to select from.
    pub(super) fn pin_lent_argument(&mut self, value: Value) -> Value {
        let eager = self.defer_move_outs == 0 && (!self.in_loop_condition || self.loop_condition_statements);
        let value = if eager
            && matches!(value.kind, ValueKind::Conditional { .. })
            && self.maybe_owns(&value.ty)
            && !value.ty.is_unknown()
            && !value.ty.is_fixed_array()
            && self.conditional_borrows_place(&value)
            && self.conditional_needs_arm_fill(&value)
            && self.materialize_owned_temporaries
        {
            self.hoist_ownerless_conditional_arms(value)
        } else {
            value
        };
        let saved = std::mem::replace(&mut self.pin_lends, true);
        let value = self.pin_update_value(value);
        self.pin_lends = saved;
        value
    }

    /// Defers a loop-condition operand to a per-iteration fill.
    ///
    /// A loop condition is re-evaluated every time the loop tests, so its pin
    /// cannot be a statement before the loop, where it would run the update
    /// once and leave the condition constant. The value binds through the
    /// deferred materialization instead: its fill, its drop of the previous
    /// value, and its release are emitted with the loop's per-iteration guards,
    /// before every test, and the condition reads the filled temporary. A
    /// constant, an already-filled temporary, and an ownership-carrying value
    /// keep their existing spelling.
    pub(super) fn materialize_loop_condition_operand(&mut self, value: Value) -> Value {
        // A lent selection of plain place or member reads is read where the
        // condition stands on every test, as a single lent read is: no later
        // operand can redirect such a read, and a per-iteration carrier would
        // move the chosen arm into storage its consumer only lends.
        if self.pin_lends && self.is_lent_selection(&value) && selects_plain_places(&value) {
            return self.pin_selection_condition(value);
        }
        if !(self.sema.table.duplicable(&value.ty)
            || matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update()))
            || matches!(
                value.kind,
                ValueKind::Int(_)
                    | ValueKind::Float(_)
                    | ValueKind::Char(_)
                    | ValueKind::Str(_)
                    | ValueKind::Bool(_)
                    | ValueKind::Null
                    | ValueKind::Aggregate
                    | ValueKind::Temp(_)
                    | ValueKind::Materialize { .. }
            )
        {
            return value;
        }
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        // A lent read of a value that may own at an instance stays owned by
        // its place, exactly as an eager pin's snapshot does: the per-iteration
        // fill neither releases the previous snapshot nor the last one.
        let lent_read = self.is_lent_read(&value) || (self.pin_lends && self.is_lent_selection(&value));
        if lent_read {
            self.mark_lent_snapshot_temp(temp);
        } else {
            self.mark_destination_temp(temp);
            self.register_pending_release(temp, &ty);
        }
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: lent_read,
            },
        )
    }

    /// Binds the ownerless root a fixed-array copy reads.
    ///
    /// A fixed-array copy takes its source's address, and C cannot take the
    /// address of a member of a function call. A projection whose root is a
    /// fresh call, a closure call, or a struct literal binds the root to a
    /// local first, so the copy names an addressable value. A projection whose
    /// root is a conditional has no single lvalue either: it distributes into
    /// the arms, each arm's own root supplies the address, and an ownerless
    /// arm's root binds first so its owned fields release with the statement.
    /// An arm that projects through a nested conditional distributes the same
    /// way, so no chain names a member of a struct conditional's temporary.
    /// A root that owns storage registers its release through the ordinary
    /// argument binding; a root that owns nothing only provides the address.
    /// A chain that roots in existing storage is returned unchanged.
    pub(super) fn bind_fixed_array_root(&mut self, value: Value) -> Value {
        // A projection chain rooted at a conditional, and a conditional whose
        // arm projects through a nested conditional, have no single C lvalue:
        // the projection distributes into the arms so each names its own
        // field. An ownerless arm's root binds first, so a fresh literal's or
        // call's owned fields release with the statement instead of leaking
        // beside the copy; a place arm keeps its storage.
        if self.roots_in_conditional(&value)
            && (matches!(
                value.kind,
                ValueKind::Member { .. } | ValueKind::Index { .. }
            ) || self.arms_project_through_conditional(&value)
                || self.conditional_has_ownerless_projection_arm(&value))
        {
            if let Some(distributed) = self.distribute_conditional_projection(&value) {
                return self.own_ownerless_conditional_arms(distributed);
            }
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.bind_fixed_array_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_fixed_array_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::StructLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    self.materialize_owned_argument(value, false)
                } else {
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
            }
            _ => value,
        }
    }

    /// Rewrites a fixed-array projection of a conditional into a per-arm form.
    ///
    /// A C conditional has no lvalue, so `&((c ? b1 : b2).xs)` cannot be
    /// emitted. The projection steps between the value and the conditional
    /// root are collected and rebuilt on each arm, so the result selects
    /// between the arms' own projections (`c ? b1.xs : b2.xs`) and the
    /// per-arm fixed-array store copies from the selected arm's root. A nested
    /// conditional arm distributes the same way, so a chain never survives as
    /// a member of a struct rvalue (`c ? (d ? b1 : b2).ys` becomes
    /// `c ? (d ? b1.ys : b2.ys)`). No value copy of the root is made, so a
    /// move-only root stays owned by its binding until its own cleanup.
    /// Returns `None` when the chain does not root at a conditional.
    fn distribute_conditional_projection(&self, value: &Value) -> Option<Value> {
        let mut steps: Vec<ConditionalProjectionStep> = Vec::new();
        let mut cursor = value;
        let (condition, then_value, else_value) = loop {
            match &cursor.kind {
                ValueKind::Member { base, name } => {
                    steps.push(ConditionalProjectionStep::Field {
                        name: name.clone(),
                        ty: cursor.ty.clone(),
                    });
                    cursor = base;
                }
                ValueKind::Index { base, index } => {
                    steps.push(ConditionalProjectionStep::Index {
                        index: (**index).clone(),
                        ty: cursor.ty.clone(),
                    });
                    cursor = base;
                }
                ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } => {
                    break (
                        (**condition).clone(),
                        (**then_value).clone(),
                        (**else_value).clone(),
                    )
                }
                _ => return None,
            }
        };
        Some(Value::new(
            value.ty.clone(),
            ValueKind::Conditional {
                condition: Box::new(condition),
                then_value: Box::new(self.distribute_conditional_arm(then_value, &steps)),
                else_value: Box::new(self.distribute_conditional_arm(else_value, &steps)),
            },
        ))
    }

    /// Applies a distributed projection's steps to one arm.
    ///
    /// A conditional arm takes the steps at every leaf, so an arm that selects
    /// between two roots projects each of them (`c ? (d ? b1 : b2).ys` becomes
    /// `c ? (d ? b1.ys : b2.ys)`). An arm that itself projects through a
    /// conditional distributes its own chain the same way, so no nested
    /// conditional root survives under a member or element projection. Every
    /// other arm is rebuilt by applying the steps to it.
    fn distribute_conditional_arm(
        &self,
        arm: Value,
        steps: &[ConditionalProjectionStep],
    ) -> Value {
        let ty = arm.ty.clone();
        match arm.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => Value::new(
                ty,
                ValueKind::Conditional {
                    condition,
                    then_value: Box::new(self.distribute_conditional_arm(*then_value, steps)),
                    else_value: Box::new(self.distribute_conditional_arm(*else_value, steps)),
                },
            ),
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                let projected = apply_conditional_steps(Value::new(ty, arm.kind), steps);
                self.distribute_conditional_projection(&projected)
                    .unwrap_or(projected)
            }
            other => apply_conditional_steps(Value::new(ty, other), steps),
        }
    }

    /// True when a projection chain roots at a conditional.
    ///
    /// A chain through a conditional has no single C lvalue even when both
    /// arms name existing storage, so the fixed-array store and return paths
    /// distribute it into the arms rather than take an address of the whole
    /// chain.
    pub(super) fn roots_in_conditional(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.roots_in_conditional(base)
            }
            ValueKind::Conditional { .. } => true,
            _ => false,
        }
    }

    /// True when a conditional's arm projects through a nested conditional.
    ///
    /// Such an arm renders as a member of a struct conditional's C temporary,
    /// which cannot be addressed and does not outlive the expression, so the
    /// value must distribute before it is stored or returned. A plain
    /// conditional — every arm a place, a projection of a place, or an
    /// ownerless root — stores directly. A nested conditional recurses, so the
    /// predicate holds at any depth.
    pub(super) fn arms_project_through_conditional(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => [then_value, else_value].iter().any(|arm| {
                (matches!(
                    arm.kind,
                    ValueKind::Member { .. } | ValueKind::Index { .. }
                ) && self.roots_in_conditional(arm))
                    || self.arms_project_through_conditional(arm)
            }),
            _ => false,
        }
    }

    /// Prepares a fixed-array projection of a conditional for in-place reads.
    ///
    /// A loop iterates the selected arm's storage directly, so the projection
    /// distributes into the arms: a place arm keeps its storage untouched and
    /// an ownerless arm's root binds at its own path through the eager arm
    /// binding, so its owned fields release with the enclosing statement. The
    /// result — a conditional of the arms' own fields — decays to the element
    /// pointer in C, so the element reads name the selected storage and never
    /// copy or move the iterable. The condition is stored once, because the
    /// element reads re-render the selection.
    pub(super) fn hoist_fixed_array_conditional_root(&mut self, value: Value) -> Value {
        let distributed = self
            .distribute_conditional_projection(&value)
            .unwrap_or(value);
        if self.projects_from_place(&distributed) {
            return self.pin_conditional_condition(distributed, None);
        }
        self.hoist_ownerless_conditional_arms(distributed)
    }

    /// Stores a conditional's conditions once for reads that re-render them.
    ///
    /// A loop's element reads render the iterable expression once per element,
    /// so every condition must be evaluated once, before the loop, and every
    /// read must see that value. A nested conditional's condition is stored
    /// under its ancestors' guard, so it is evaluated only on the path that
    /// reaches it, exactly as the source evaluates it; the outermost condition
    /// has no guard and is stored directly. `guard` names the conjunction of
    /// the ancestor conditions (or their negation) that must hold for this
    /// condition to be evaluated.
    fn pin_conditional_condition(&mut self, value: Value, guard: Option<Value>) -> Value {
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let cond_ty = condition.ty.clone();
                let id = self.new_temp(cond_ty.clone());
                let place = Place {
                    base: ir::PlaceBase::Temp(id),
                    projections: Vec::new(),
                    ty: cond_ty.clone(),
                };
                let assign = match &guard {
                    Some(guard) => Value::new(
                        cond_ty.clone(),
                        ValueKind::Conditional {
                            condition: Box::new(guard.clone()),
                            then_value: condition,
                            else_value: Box::new(Value::new(
                                cond_ty.clone(),
                                ValueKind::Bool(false),
                            )),
                        },
                    ),
                    None => *condition,
                };
                self.emit(Statement::Assign {
                    target: place.clone(),
                    value: assign,
                });
                let read = Value::new(cond_ty.clone(), ValueKind::Place(place));
                let then_guard = self.and_guard(guard.as_ref(), &read);
                let negated = Value::new(
                    cond_ty.clone(),
                    ValueKind::Unary {
                        op: UnaryOp::Not,
                        operand: Box::new(read.clone()),
                    },
                );
                let else_guard = self.and_guard(guard.as_ref(), &negated);
                Value::new(
                    value.ty,
                    ValueKind::Conditional {
                        condition: Box::new(read),
                        then_value: Box::new(
                            self.pin_conditional_condition(*then_value, then_guard),
                        ),
                        else_value: Box::new(
                            self.pin_conditional_condition(*else_value, else_guard),
                        ),
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Conjoins an ancestor guard with the branch's own condition.
    ///
    /// A nested condition is evaluated only when its ancestors' conditions
    /// select its path, so the stored value is guarded by their conjunction;
    /// with no ancestor guard the branch condition is the guard itself. The
    /// conjunction reads only stored conditions, so it has no side effect.
    fn and_guard(&self, guard: Option<&Value>, branch: &Value) -> Option<Value> {
        match guard {
            None => Some(branch.clone()),
            Some(guard) => Some(Value::new(
                Ty::boolean(),
                ValueKind::Binary {
                    op: BinaryOp::LogicalAnd,
                    left: Box::new(guard.clone()),
                    right: Box::new(branch.clone()),
                },
            )),
        }
    }

    /// Fills an eager materialized projection base before an index is pinned.
    ///
    /// A projection base expression runs before its index (`m()[i]` evaluates
    /// `m()` first), and the base may change the index. A base that is already
    /// materialized defers its fill to the statement that renders the value, so
    /// when a separate index statement must follow the base, the fill is emitted
    /// here first. A guarded operand keeps its deferred form — its fill and its
    /// index already share one comma expression inside the guard, in the right
    /// order. A loop condition without loop-head statements keeps it too: its
    /// fills all run together, in tree order, before every test, so a
    /// statement settled into the loop head would run ahead of an earlier
    /// operand's fill. A loop condition that needs loop-head statements anyway
    /// lowers its pins as head statements and settles here as an eager
    /// context does.
    pub(super) fn settle_projection_base(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.settle_projection_base(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.settle_projection_base(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: inner,
                move_outs,
                value_move_outs,
                adopting: _,
            } if self.defer_move_outs == 0
                && !(self.in_loop_condition && !self.loop_condition_statements)
                && move_outs.is_empty()
                && value_move_outs.is_empty() => {
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: inner.ty.clone(),
                };
                self.emit(Statement::Assign {
                    target: place,
                    value: *inner,
                });
                Value::new(value.ty, ValueKind::Temp(temp))
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Pins the element locations of a value at the position where it stands.
    ///
    /// Evaluation is strictly left-to-right, and C leaves the parts of one
    /// expression unordered: an element index that a later operand updates must
    /// be read first, and an index that arrives as a deferred materialization
    /// would otherwise run with the consumer's guards — after a later operand's
    /// pin. Each element selection therefore settles its deferred fill and
    /// binds a pure index to a temporary here, where the value stands. Only the
    /// element selections change: a member chain recurses, and the base — a
    /// place or a value — keeps its spelling, because copying a base would
    /// point a store or a move-out at the copy.
    pub(super) fn pin_operand_location(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Index { base, index } => {
                let base = self.pin_operand_location(*base);
                let index = self.settle_projection_base(*index);
                let index = self.pin_update_value(index);
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Member { base, name } => {
                let base = self.pin_operand_location(*base);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            // The chosen arm of a conditional reads its element indices
            // when the arm is evaluated, inside the expression, so an index
            // a later operand could change is read on the arm's own path:
            // the condition is stored first, then, under it, the arm's
            // projection base is filled and its index stored, before any
            // later operand runs. A guarded operand, and a loop condition
            // that carries no head statements, keep the arm inline, where it
            // is evaluated after the condition.
            ValueKind::Conditional { .. }
                if self.defer_move_outs == 0
                    && (!self.in_loop_condition || self.loop_condition_statements)
                    && arm_reads_run_time_index(&value) =>
            {
                self.pin_conditional_arm_locations(value)
            }
            other => {
                // A deferred base fill settles here too: the base runs before
                // its index and before any later operand.
                self.settle_projection_base(Value::new(ty, other))
            }
        }
    }

    /// Stores a conditional's condition, then, under it, settles each arm
    /// that reads an element at a plain scalar index: its projection base is
    /// filled and its index stored on the arm's path, so the condition runs
    /// first and the arm's base before its index, as the source evaluates
    /// them (see [`Self::settle_arm_chain`]). An arm that reads no such index
    /// keeps its form.
    fn pin_conditional_arm_locations(&mut self, value: Value) -> Value {
        let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = value.kind
        else {
            return value;
        };
        self.arm_settles += 1;
        let cond_ty = condition.ty.clone();
        let cond_id = self.new_temp(cond_ty.clone());
        let cond_place = Place {
            base: ir::PlaceBase::Temp(cond_id),
            projections: Vec::new(),
            ty: cond_ty.clone(),
        };
        self.emit(Statement::Assign {
            target: cond_place.clone(),
            value: *condition,
        });
        let cond_value = || Value::new(cond_ty.clone(), ValueKind::Place(cond_place.clone()));
        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition: cond_value(),
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });
        self.switch_to(then_block);
        let then_value = self.settle_arm_location(*then_value);
        self.terminate(Terminator::Goto(join));
        self.switch_to(else_block);
        let else_value = self.settle_arm_location(*else_value);
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
        Value::new(
            value.ty,
            ValueKind::Conditional {
                condition: Box::new(cond_value()),
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
        )
    }

    /// Settles one arm at its branch position: an arm that reads an element
    /// at a plain scalar index fills its projection base and stores the
    /// index once the base has nothing left to evaluate; a nested
    /// conditional stores its own condition under this one; every other arm
    /// keeps its form.
    fn settle_arm_location(&mut self, value: Value) -> Value {
        if !arm_reads_run_time_index(&value) {
            return value;
        }
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            return self.pin_conditional_arm_locations(value);
        }
        self.settle_arm_chain(value)
    }

    /// Settles the field and element chain of an arm at its branch
    /// position: the chain's root is filled or bound, then each plain scalar
    /// index is stored, but only once everything its base evaluates has run.
    /// An index read after a call or an update its base still makes in the
    /// expression stays inline, where that base runs first.
    fn settle_arm_chain(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Index { base, index } => {
                let base = self.settle_arm_chain(*base);
                // The index is evaluated here, at its source position on the
                // arm's path, so one that traps (a remainder, an element
                // read) traps exactly where the source evaluates it.
                let index = if is_pure_value(&base) && !matches!(index.kind, ValueKind::Int(_)) {
                    let index = self.settle_projection_base(*index);
                    self.pin_update_value(index)
                } else {
                    *index
                };
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Member { base, name } => {
                let base = self.settle_arm_chain(*base);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            // The chain's root runs first on the arm's path: a deferred fill
            // is filled, and a call binds a temporary the statement
            // releases, so nothing of the base is left for the expression.
            // A deferred call that consumes `take` arguments fills its
            // temporary and empties what it consumed right after, as the
            // same call evaluated eagerly does.
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: inner,
                move_outs,
                value_move_outs,
                adopting: false,
            } if !move_outs.is_empty() || !value_move_outs.is_empty() => {
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: inner.ty.clone(),
                };
                self.emit(Statement::Assign { target: place, value: *inner });
                for place in move_outs {
                    self.emit(Statement::MoveOut { place });
                }
                for value in value_move_outs {
                    self.emit(Statement::MoveOutValue { value });
                }
                Value::new(ty, ValueKind::Temp(temp))
            }
            ValueKind::Materialize { .. } => self.settle_projection_base(Value::new(ty, value.kind)),
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => self.hoist_ownerless_arm(Value::new(ty, value.kind)),
            other => Value::new(ty, other),
        }
    }

    /// Binds every non-constant element index in a value's projection chain.
    ///
    /// A `take` move-out must empty the slot the callee received, so a run-time
    /// index has to survive on the place. Each level of a nested chain is
    /// handled (`mk()[i][j]` keeps both indices), and a `Member` chain recurses
    /// to its element base. A constant index and an index that already names
    /// storage are left alone.
    pub(super) fn materialize_index_chain(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.materialize_index_chain(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.materialize_index_chain(*base);
                let index = self.materialize_index(*index);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Stores one index expression so the call and its move-out share it.
    ///
    /// The index is evaluated exactly once. Outside a guard it is assigned to a
    /// compiler temporary now; under a guard the assignment is deferred to the
    /// path that evaluates the operand, so a short-circuited index never runs.
    /// A constant or an index that already names storage is returned unchanged.
    fn materialize_index(&mut self, index: Value) -> Value {
        if matches!(
            index.kind,
            ValueKind::Int(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. }
        ) {
            return index;
        }
        if self.defer_move_outs > 0 {
            let ty = self.materialized_ty(&index);
            let temp = self.new_temp(ty.clone());
            Value::new(
                ty,
                ValueKind::Materialize {
                    temp: Some(temp),
                    destination: None,
                    value: Box::new(index),
                    move_outs: Vec::new(),
                    value_move_outs: Vec::new(),
                    adopting: false,
                },
            )
        } else {
            self.materialize_value(index)
        }
    }

    /// Materializes a `take` argument that has no C place into a non-releasing
    /// temporary.
    ///
    /// The callee's parameter cleanup owns the argument, so the caller never
    /// releases the temporary; the call empties it through a move-out after the
    /// call runs. That move-out also leaves the empty state the branch store's
    /// own save and release expect. An operand that is evaluated only sometimes
    /// (the right side of `&&`/`||`, or an arm of `?:`) defers the store to its
    /// guard, so a skipped path never runs an arm or the call; an unresolved
    /// conditional takes that route too, because its member type is only known
    /// at the instance. A struct literal stores eagerly, because only its
    /// statement form exists.
    fn materialize_take_place(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        // An owned conditional has an expression form in a guard; a
        // duplicable struct conditional does not, so it stores eagerly. An
        // unresolved conditional is guarded like an owned one: the instance
        // resolves its member type and the emitted branch store moves the
        // chosen member.
        let deferred = self.defer_move_outs > 0
            && match &value.kind {
                ValueKind::Conditional { .. } => {
                    value.ty.is_fixed_array()
                        || !self.sema.table.duplicable(&value.ty)
                        || value.ty.is_unknown()
                }
                ValueKind::ArrayLit { .. }
                | ValueKind::Call { .. }
                | ValueKind::ClosureCall { .. } => true,
                _ => false,
            };
        if deferred {
            let temp = self.new_temp(ty.clone());
            return Value::new(
                ty,
                ValueKind::Materialize {
                    temp: Some(temp),
                    destination: None,
                    value: Box::new(value),
                    move_outs: Vec::new(),
                    value_move_outs: Vec::new(),
                    adopting: false,
                },
            );
        }
        self.materialize_value(value)
    }

    /// Lowers a template's pieces in source order.
    ///
    /// A string-like placeholder is copied to an owned `String` at its own
    /// position, before a later sibling can move or release the source. A
    /// scalar keeps its direct part unless it has effects or precedes a later
    /// effect, in which case it is stored at its position. The `owned` flag on
    /// the piece tells the emitter to adopt the copy instead of copying again.
    fn lower_template_pieces(&mut self, pieces: &'a [TemplatePiece]) -> Vec<ValuePiece> {
        let effectful: Vec<bool> = pieces
            .iter()
            .map(|piece| match piece {
                TemplatePiece::Placeholder(inner) => {
                    super::call::expression_has_effects(inner)
                }
                TemplatePiece::Literal(_) => false,
            })
            .collect();
        let last_effect = effectful.iter().rposition(|&effect| effect);
        let mut lowered = Vec::with_capacity(pieces.len());
        for (index, piece) in pieces.iter().enumerate() {
            let lowered_piece = match piece {
                TemplatePiece::Literal(bytes) => {
                    ValuePiece::Literal(String::from_utf8_lossy(bytes).into_owned())
                }
                TemplatePiece::Placeholder(inner) => {
                    let value = self.lower_value(inner);
                    let value = self.materialize_owned_argument(value, false);
                    // A projection over a fresh root reads through a stable
                    // temporary, so a field or view is not re-evaluated.
                    let value = self.bind_member_receiver(value);
                    if self.speculative_lowering {
                        ValuePiece::Placeholder {
                            value,
                            owned: false,
                        }
                    } else {
                        let ty = self.ty(inner);
                        if Self::template_placeholder_is_string_like(&ty) {
                            let value = if Self::template_source_needs_evaluation(&value) {
                                self.materialize_at_position(value)
                            } else {
                                value
                            };
                            let copy = self.internal_text_copy(value);
                            // The part adopts the copy. An eager position
                            // stores it with an `Adopt` statement at this
                            // source position, so a later sibling's hoisted
                            // mutation cannot run first and a loop re-entry
                            // does not pre-drop a value the builder freed. A
                            // guarded position uses the adopting fill.
                            let copy = self.materialize_adopted_copy(copy);
                            ValuePiece::Placeholder {
                                value: copy,
                                owned: true,
                            }
                        } else if effectful[index] || last_effect.is_some_and(|last| index < last)
                        {
                            ValuePiece::Placeholder {
                                value: self.materialize_scalar_at_position(value),
                                owned: false,
                            }
                        } else {
                            ValuePiece::Placeholder {
                                value,
                                owned: false,
                            }
                        }
                    }
                }
            };
            lowered.push(lowered_piece);
        }
        lowered
    }

    /// True when a placeholder's value is copied into the template builder.
    fn template_placeholder_is_string_like(ty: &Ty) -> bool {
        ty.is_param()
            || ty.is_unknown()
            || matches!(ty.kind, TyKind::Str | TyKind::StaticStr)
            || matches!(&ty.kind, TyKind::Handle(name) if name == "String")
    }

    /// True when a string-like source must be stored before the copy.
    ///
    /// A direct fresh call is evaluated once. A view over an impure root (a
    /// view projection over a call, a view conditional, a raw dereference of an
    /// impure pointer) is also stored once; a view owns nothing, so its
    /// temporary is a cheap non-owning copy. An owning projection and an owning
    /// conditional were already bound by the ownership walk.
    fn template_source_needs_evaluation(value: &Value) -> bool {
        matches!(
            value.kind,
            ValueKind::Call { .. }
                | ValueKind::ClosureCall { .. }
                | ValueKind::Intrinsic { .. }
        ) || (is_view_like(&value.ty) && !is_pure_value(value))
    }

    /// Stores a value at its source position.
    ///
    /// An eager position emits a statement; a guarded position defers the fill
    /// to the path that evaluates the operand.
    fn materialize_at_position(&mut self, value: Value) -> Value {
        if self.defer_move_outs == 0 {
            self.materialize_value(value)
        } else {
            self.materialize_guard_operand(value)
        }
    }

    /// Stores a scalar at its source position.
    ///
    /// A scalar owns nothing, so the deferred carrier registers no release.
    fn materialize_scalar_at_position(&mut self, value: Value) -> Value {
        if self.defer_move_outs == 0 {
            self.materialize_value(value)
        } else {
            self.materialize_forced(value, false)
        }
    }

    /// Binds a template copy into an adopted temporary.
    ///
    /// An eager position emits an [`Statement::Adopt`] at the placeholder's
    /// source position: the copy is made before a later sibling's hoisted
    /// mutation, and a loop re-entry does not pre-drop a value the builder
    /// already freed. A guarded position uses the adopting fill.
    fn materialize_adopted_copy(&mut self, value: Value) -> Value {
        if self.defer_move_outs > 0 {
            return self.materialize_forced(value, true);
        }
        self.materialize_adopted_operand(value)
    }

    /// Binds a value into a deferred compiler temporary.
    ///
    /// Unlike [`Self::materialize_guard_operand`] this stores even a pure value,
    /// so a pure scalar read before a later effect keeps its source position.
    /// The carrier takes no part in the ownership walk; `adopting` marks a copy
    /// the template part consumes.
    fn materialize_forced(&mut self, value: Value, adopting: bool) -> Value {
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting,
            },
        )
    }

    /// Builds the internal text-conversion call a template copy uses.
    ///
    /// The emitter maps the reserved `$text` callee to its existing converter,
    /// so the concrete type decides the copy spelling at instantiation. The
    /// sentinel never appears in the emitted C.
    fn internal_text_copy(&self, value: Value) -> Value {
        Value::new(
            Ty::handle("String"),
            ValueKind::Call {
                callee: "$text".to_owned(),
                type_args: Vec::new(),
                args: vec![value],
                receiver: None,
            },
        )
    }

    /// Stores a value in a compiler temporary and returns the temporary value.
    ///
    /// The assignment is emitted into the current block, so the temporary is
    /// computed before the construct that reads it. The temporary is an
    /// unnamed compiler slot, so it takes no part in the ownership walk.
    pub(super) fn materialize_value(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        let id = self.new_temp(ty.clone());
        let place = Place {
            base: ir::PlaceBase::Temp(id),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit(Statement::Assign { target: place, value });
        Value::new(ty, ValueKind::Temp(id))
    }

    /// Consumes an owned place value as a deferred move, emptying its source.
    ///
    /// A place value whose type is non-duplicable and does not mention a generic
    /// parameter travels through a deferred materialization: the temporary's
    /// fill copies the value at the consuming point and the carried move-out
    /// zeroes the source, so a later drop of the source cannot free the value
    /// the destination now owns. Every other value is returned unchanged. This
    /// realizes the "a move is a copy plus a zero of the source" rule for a
    /// value consumed inside an aggregate literal or stored into an element.
    ///
    /// The preparation stays deferred so the fill runs where the value is
    /// consumed: a fresh call root is bound through the guard-emitter
    /// materialization, a run-time index is pinned, and the field or element
    /// projection then moves out of the bound temporary. The consuming
    /// destination adopts the value and empties the temporary; without that,
    /// a loop's reassigned-temp drop would free what the destination owns.
    /// A value that already names no storage is returned unchanged.
    pub(super) fn consume_place(&mut self, value: Value) -> Value {
        self.consume_place_into(value, None)
    }

    /// Consumes an owned place into a chosen destination temporary.
    ///
    /// [`Self::consume_place`] allocates a fresh temporary for the consumed
    /// value. A caller that already owns a destination — the shared carrier a
    /// `take` argument fills — passes that temporary here instead, so no
    /// unused temporary is created.
    fn consume_place_into(&mut self, value: Value, target: Option<ir::TempId>) -> Value {
        // A maybe-owning value moves through the same shape: the emitted move
        // copies and zeroes only for an owning instance.
        if !(self.owns_drop(&value.ty) || self.maybe_owns(&value.ty)) {
            return value;
        }
        let value = if matches!(
            value.kind,
            ValueKind::Index { .. } | ValueKind::Member { .. }
        ) {
            let value = self.bind_guarded_projection_root(value);
            self.materialize_index_chain(value)
        } else {
            value
        };
        let Some(source) = self.value_place(&value) else {
            return value;
        };
        let ty = self.materialized_ty(&value);
        let temp = match target {
            Some(temp) => temp,
            None => self.new_temp(ty.clone()),
        };
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: vec![source],
                value_move_outs: Vec::new(),
                adopting: true,
            },
        )
    }

    /// Lowers a consumed projection of a conditional per arm.
    ///
    /// A member or element projection whose root is a conditional that mixes a
    /// place arm with an ownerless one cannot be consumed as one copy: the
    /// chosen arm's member must move out of its root, or the root's release
    /// frees the storage the consumer now owns (a double free) and the place
    /// arm's own cleanup frees it again at scope exit. The condition is
    /// evaluated once into a temporary; each arm runs in its own branch, where
    /// the projected member is copied into an adopting temporary and zeroed in
    /// the chosen root; the consumer then selects between the two temporaries.
    /// The place arm keeps ownership of its remaining fields, and a fresh
    /// arm's root releases only its un-moved fields. Evaluation order is
    /// preserved: the condition evaluates once, then the chosen arm alone.
    ///
    /// Only an eager statement position (a store, a return, a `take` argument,
    /// or a deferred body) reaches here; a conditionally evaluated operand
    /// keeps its own deferred shapes.
    pub(super) fn consume_conditional_projection(&mut self, value: Value) -> Value {
        self.consume_conditional_projection_into(value, None)
    }

    /// Lowers a `take` projection of a conditional into one caller carrier.
    ///
    /// The callee owns a `take` argument, so the caller's copy of the value
    /// must be emptied once the call returns. A per-arm temporary would keep
    /// the pointer the callee freed, and a statement that runs again — a loop
    /// iteration or a duplicated deferred copy — would free it a second time.
    /// Every arm therefore fills one shared carrier temporary that the
    /// ordinary post-call move-out empties, exactly as a plain-place `take`
    /// argument empties its source.
    pub(super) fn materialize_take_conditional_projection(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        let carrier = self.new_temp(ty.clone());
        self.consume_conditional_projection_into(value, Some(carrier));
        Value::new(ty, ValueKind::Temp(carrier))
    }

    /// Lowers a guarded projection of a conditional into a deferred carrier.
    ///
    /// The operand runs only on the path its guard reaches, so the per-arm
    /// move-out cannot be eager branch statements. Each arm binds its
    /// ownerless root through the deferred fill, the projection chain is
    /// rebuilt on the arm, and the chosen member moves into one carrier the
    /// guard emitter fills where the operand is evaluated. A fresh arm's root
    /// releases only its un-moved fields, and a place-rooted arm stays a place
    /// the carrier copies and empties.
    ///
    /// A `take` argument passes `adopting: false`: the call's post-call
    /// move-out empties the carrier. A struct-literal field passes
    /// `adopting: true`: the field copies the carried value and its own
    /// cleanup is the sole release, so the carrier must not be released.
    fn materialize_guarded_conditional_projection(
        &mut self,
        value: Value,
        adopting: bool,
    ) -> Value {
        let result_ty = value.ty.clone();
        let mut steps: Vec<ConditionalProjectionStep> = Vec::new();
        let mut cursor = value;
        let (condition, then_value, else_value) = loop {
            match cursor.kind {
                ValueKind::Member { base, name } => {
                    steps.push(ConditionalProjectionStep::Field {
                        name,
                        ty: cursor.ty.clone(),
                    });
                    cursor = *base;
                }
                ValueKind::Index { base, index } => {
                    steps.push(ConditionalProjectionStep::Index {
                        index: *index,
                        ty: cursor.ty.clone(),
                    });
                    cursor = *base;
                }
                ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } => break (condition, then_value, else_value),
                other => return Value::new(cursor.ty, other),
            }
        };
        let then_value = apply_conditional_steps_deep(self.own_ownerless_arm(*then_value), &steps);
        let else_value = apply_conditional_steps_deep(self.own_ownerless_arm(*else_value), &steps);
        let carrier = self.new_temp(result_ty.clone());
        let conditional = Value::new(
            result_ty.clone(),
            ValueKind::Conditional {
                condition,
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
        );
        Value::new(
            result_ty,
            ValueKind::Materialize {
                temp: Some(carrier),
                destination: None,
                value: Box::new(conditional),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting,
            },
        )
    }

    /// Lowers a consumed projection of a conditional, optionally into a
    /// shared carrier.
    ///
    /// Without a carrier each arm fills its own adopting temporary and the
    /// result selects between them; with one every arm fills that temporary
    /// and the result is the carrier itself.
    fn consume_conditional_projection_into(
        &mut self,
        value: Value,
        carrier: Option<ir::TempId>,
    ) -> Value {
        let result_ty = value.ty.clone();
        let mut steps: Vec<ConditionalProjectionStep> = Vec::new();
        let mut cursor = value;
        let (condition, then_value, else_value) = loop {
            match cursor.kind {
                ValueKind::Member { base, name } => {
                    steps.push(ConditionalProjectionStep::Field {
                        name,
                        ty: cursor.ty.clone(),
                    });
                    cursor = *base;
                }
                ValueKind::Index { base, index } => {
                    steps.push(ConditionalProjectionStep::Index {
                        index: *index,
                        ty: cursor.ty.clone(),
                    });
                    cursor = *base;
                }
                ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } => break (condition, then_value, else_value),
                other => return Value::new(cursor.ty, other),
            }
        };
        let cond_ty = condition.ty.clone();
        let cond_id = self.new_temp(cond_ty.clone());
        let cond_place = Place {
            base: ir::PlaceBase::Temp(cond_id),
            projections: Vec::new(),
            ty: cond_ty.clone(),
        };
        self.emit(Statement::Assign {
            target: cond_place.clone(),
            value: *condition,
        });
        let cond_value =
            || Value::new(cond_ty.clone(), ValueKind::Place(cond_place.clone()));
        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition: cond_value(),
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });
        self.switch_to(then_block);
        let then_value = self.consume_conditional_arm(*then_value, &steps, carrier);
        self.terminate(Terminator::Goto(join));
        self.switch_to(else_block);
        let else_value = self.consume_conditional_arm(*else_value, &steps, carrier);
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
        match carrier {
            Some(carrier) => Value::new(result_ty, ValueKind::Temp(carrier)),
            None => Value::new(
                result_ty,
                ValueKind::Conditional {
                    condition: Box::new(cond_value()),
                    then_value: Box::new(then_value),
                    else_value: Box::new(else_value),
                },
            ),
        }
    }

    /// True when a consumed value carries a projection over a conditional.
    ///
    /// Only the shapes this predicate names route into
    /// [`Self::consume_conditional_projection`]: a member or element chain
    /// rooted at a conditional with a place arm, or a conditional with such a
    /// chain in one of its arms. A chain rooted anywhere else keeps its
    /// existing lowering.
    pub(super) fn consume_needs_conditional_arms(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.consume_needs_conditional_arms(then_value)
                    || self.consume_needs_conditional_arms(else_value)
            }
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                self.conditional_borrows_place_root(value)
            }
            _ => false,
        }
    }

    /// True when a `take` conditional needs the shared carrier per arm.
    ///
    /// A conditional whose member type is still unresolved can own at the
    /// instance. When at least one arm projects out of an owned place, that
    /// arm must move its selected member out before the call, and an arm that
    /// owns nothing (a `null`, a literal, or a duplicable value) fills the
    /// carrier as a plain store. Requiring every arm to own would lose the
    /// move-out whenever the other arm is `null`, which is the common spelling.
    fn conditional_take_needs_carrier(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                (self.take_arm_needs_move(then_value) || self.take_arm_needs_move(else_value))
                    && self.take_arm_can_fill(then_value)
                    && self.take_arm_can_fill(else_value)
            }
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.conditional_take_needs_carrier(base)
            }
            _ => false,
        }
    }

    /// True when a take arm projects out of a place a move may empty.
    fn take_arm_needs_move(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.take_arm_needs_move(base)
            }
            ValueKind::Place(place) => self.owned_place_root(place),
            ValueKind::Conditional { .. } => self.conditional_take_needs_carrier(value),
            _ => false,
        }
    }

    /// True when a take arm can fill the shared carrier.
    ///
    /// A place copies into the carrier and is emptied only when it owns; a
    /// value that owns nothing stores as-is. A nested conditional recurses on
    /// both of its arms.
    fn take_arm_can_fill(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.take_arm_can_fill(base)
            }
            ValueKind::Place(_) => true,
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.take_arm_can_fill(then_value) && self.take_arm_can_fill(else_value),
            _ => !self.owns_drop(&value.ty) && !self.maybe_owns(&value.ty),
        }
    }

    /// True when a place's root is storage a move may leave.
    ///
    /// An owned local and a `take`/out parameter own their value; a borrow
    /// element alias, a read-only lend parameter, a capture, a global, and a
    /// temporary do not.
    fn owned_place_root(&self, place: &ir::Place) -> bool {
        let name = match &place.base {
            ir::PlaceBase::Local(name) | ir::PlaceBase::Param(name) => name,
            _ => return false,
        };
        self.bindings
            .iter()
            .filter(|binding| binding.ir_name == *name)
            .any(|binding| self.binding_owns_moves(binding))
    }

    /// Consumes one arm's projection in its own branch.
    ///
    /// The projection below the conditional is rebuilt on the arm, then the
    /// selected member moves out of the arm's root into the destination. A
    /// nested conditional arm recurses, so every level moves out its own
    /// chosen member.
    fn consume_conditional_arm(
        &mut self,
        arm: Value,
        steps: &[ConditionalProjectionStep],
        carrier: Option<ir::TempId>,
    ) -> Value {
        let projected = apply_conditional_steps(arm, steps);
        if self.consume_needs_conditional_arms(&projected) {
            self.consume_conditional_projection_into(projected, carrier)
        } else {
            self.settle_consumed_arm(projected, carrier)
        }
    }

    /// Fills a consumed arm's destination in the current branch.
    ///
    /// The projection's root settles first — a fresh call root fills its own
    /// temporary — then the selected member is copied into the destination and
    /// the source is zeroed. The root keeps ownership of its remaining fields
    /// and the consumer owns the moved value exactly once. With a carrier the
    /// destination is the shared temporary the callee's `take` empties, and a
    /// value that owns nothing fills the carrier as a plain store; without
    /// one, such a value keeps its existing form.
    fn settle_consumed_arm(&mut self, value: Value, carrier: Option<ir::TempId>) -> Value {
        let value = self.consume_place_into(value, carrier);
        let kind = value.kind;
        let ValueKind::Materialize {
            temp,
            destination,
            value: inner,
            move_outs,
            ..
        } = kind
        else {
            let value = Value::new(value.ty, kind);
            let Some(carrier) = carrier else {
                return value;
            };
            let ty = value.ty.clone();
            let place = Place {
                base: ir::PlaceBase::Temp(carrier),
                projections: Vec::new(),
                ty: ty.clone(),
            };
            self.emit(Statement::Assign {
                target: place,
                value,
            });
            return Value::new(ty, ValueKind::Temp(carrier));
        };
        let inner = self.settle_projection_base(*inner);
        let ty = inner.ty.clone();
        let (place, result) = match destination {
            Some(place) => {
                let result = Value::new(place.ty.clone(), ValueKind::Place(place.clone()));
                (place, result)
            }
            None => {
                let temp =
                    temp.expect("a materialization names a temporary or a destination");
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: ty.clone(),
                };
                (place.clone(), Value::new(ty, ValueKind::Temp(temp)))
            }
        };
        self.emit(Statement::Assign {
            target: place,
            value: inner,
        });
        for source in move_outs {
            self.emit(Statement::MoveOut { place: source });
        }
        result
    }

    /// The place a value reads, when it is a field reached through a place.
    ///
    /// A `Member` value keeps a run-time base for a call result, but when its
    /// base is itself a place (`(b).value`) the whole path is a place and can be
    /// moved. The field projection is appended so the resolved place matches the
    /// ownership walk's `place_target`.
    pub(super) fn value_place(&self, value: &Value) -> Option<Place> {
        match &value.kind {
            ValueKind::Place(place) => Some(place.clone()),
            // A compiler temporary is storage the current statement owns, so a
            // projected read of it names the same object a move-out empties.
            ValueKind::Temp(id) => Some(Place {
                base: ir::PlaceBase::Temp(*id),
                projections: Vec::new(),
                ty: value.ty.clone(),
            }),
            ValueKind::Materialize {
                destination: Some(place),
                ..
            } => Some(place.clone()),
            ValueKind::Materialize {
                temp: Some(temp),
                ..
            } => Some(Place {
                base: ir::PlaceBase::Temp(*temp),
                projections: Vec::new(),
                ty: value.ty.clone(),
            }),
            ValueKind::Member { base, name } => {
                // A fixed array's `.len` is its structural extent: it names no
                // storage, so it never becomes a place projection and its
                // base does not evaluate.
                if name == "len" && base.ty.is_fixed_array() {
                    return None;
                }
                let mut place = self.value_place(base)?;
                place.projections.push(ir::Projection::Field(name.clone()));
                place.ty = value.ty.clone();
                Some(place)
            }
            ValueKind::Index { base, index } => {
                let mut place = self.value_place(base)?;
                let projection = match &index.kind {
                    ValueKind::Int(value) => {
                        ir::Projection::Element(usize::try_from(*value).ok())
                    }
                    // A materialized run-time index survives on the place, so a
                    // move-out through it empties the slot the read selected.
                    ValueKind::Temp(id) => ir::Projection::ElementTemp(*id),
                    ValueKind::Materialize {
                        temp: Some(temp),
                        ..
                    } => ir::Projection::ElementTemp(*temp),
                    _ => ir::Projection::Element(None),
                };
                place.projections.push(projection);
                place.ty = value.ty.clone();
                Some(place)
            }
            _ => None,
        }
    }

    /// True when a value has no C form at a position that needs a place.
    ///
    /// A fixed-array value must live in storage before it is passed or
    /// returned: C cannot copy an array from a `?:` expression or a brace
    /// list, and a by-value fixed-array call writes through a hidden
    /// out-parameter instead of returning a value. A struct literal needs a
    /// place when a field is a fixed array (a C aggregate initializer cannot
    /// name one) or when a nested literal needs stores. A value that already
    /// names storage — a place, a compiler temporary, or a deferred
    /// materialization — needs nothing.
    fn value_needs_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. } => false,
            ValueKind::ArrayLit { .. }
            | ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. } => value.ty.is_fixed_array(),
            // A fixed-array conditional has no C value form. A struct
            // conditional does not either when an arm stores its fields,
            // because a C `?:` copies bytes and cannot name a fixed-array
            // field; the value is stored per arm instead.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                if value.ty.is_fixed_array() {
                    return true;
                }
                matches!(&value.ty.kind, TyKind::Struct(..))
                    && (self.value_needs_place(then_value) || self.value_needs_place(else_value))
            }
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| {
                field.ty.is_fixed_array() || self.value_needs_place(field)
            }),
            _ => false,
        }
    }

    /// True when a projection chain roots at statement-owned compiler storage.
    ///
    /// A store that reads an owning element or field out of such a temporary
    /// must move it out before the temporary's release, exactly as a `take`
    /// does: the temporary owns the value until the end of the statement, so a
    /// copy would leave the stored value aliasing storage the release frees. A
    /// chain that roots at a caller place is not covered — the caller's
    /// container keeps ownership and the store stays a copy.
    pub(super) fn projection_roots_at_temp(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Temp(_) | ValueKind::Materialize { .. } => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.projection_roots_at_temp(base)
            }
            _ => false,
        }
    }

    /// True when a projection chain roots at a compiler-generated owner.
    ///
    /// A generated owner is compiler storage, not a caller binding: a consumed
    /// projection of it must move the selected value and empty the slot, or
    /// the owner's scope cleanup frees the value the destination now holds.
    /// The walk follows the same member and element chain as
    /// [`Self::projection_roots_at_temp`].
    pub(super) fn projection_roots_at_generated_owner(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => match &place.base {
                ir::PlaceBase::Local(name) => self
                    .bindings
                    .iter()
                    .any(|binding| binding.generated && binding.ir_name == *name),
                _ => false,
            },
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.projection_roots_at_generated_owner(base)
            }
            _ => false,
        }
    }

    /// True when the value reads storage an owned container is responsible for.
    ///
    /// A place, or a field or element projection of one at any index, names
    /// storage something else owns: the container's cleanup releases it, so
    /// binding a scope temporary for such a value would create a second owner
    /// and the two drops would free the same storage twice. A
    /// `for (borrow e in xs)` element is covered because its binding is a place
    /// rooted at the element address, and so is any projection over a local, a
    /// parameter, or a call-returned array stored in a place.
    ///
    /// A destination materialization is covered too: a statement temporary is
    /// released at the end of the statement that created it, and a named
    /// destination lives in the function body scope. In both forms the compiler
    /// owns the storage a projection reads. The same holds for a conditional
    /// whose arms both point into such storage, because the chosen arm is a
    /// projection of it. An ownerless temporary that is not a destination (a
    /// transfer temporary) is not covered: its value travels to a binding that
    /// owns it, so a projection still needs that binding.
    pub(super) fn projects_from_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) => true,
            ValueKind::Materialize { .. } => true,
            ValueKind::Temp(id) => self.is_destination_temp(*id),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.projects_from_place(base)
            }
            // A dereference names the storage its operand points at. The
            // operand can itself be a fresh call (`(*mk()).f`), so the walk
            // recurse rather than assume a place.
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => self.projects_from_place(operand),
            // A conditional whose arms both point into existing storage is a
            // forwarding value: whichever arm the condition chooses lends
            // storage the caller already owns, so binding an owning copy for
            // it would create a second owner and double-free.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.projects_from_place(then_value) && self.projects_from_place(else_value)
            }
            _ => false,
        }
    }

    /// The provenance of a view whose storage a lowered value reads.
    ///
    /// A projection over a statement-materialized value reads storage the
    /// compiler owns through a temporary, so the view must carry a loan of that
    /// temporary: releasing it at the statement's end would otherwise leave the
    /// view pointing into freed storage. A named destination is owned by its
    /// body-scope binding, and a view never projects out of that carrier. A
    /// projection over a place keeps the place's own provenance, which the
    /// source expression already reports.
    pub(super) fn lowered_view_provenance(&self, value: &Value) -> Provenance {
        match &value.kind {
            // A named destination is a generated binding whose own scope owns
            // the value; a view never projects out of a carrier, so the view
            // provenance of this form names no temporary.
            ValueKind::Materialize {
                destination: Some(_),
                ..
            } => Provenance::None,
            ValueKind::Materialize {
                temp: Some(temp),
                ..
            }
            | ValueKind::Temp(temp) => Provenance::Temp(*temp),
            ValueKind::Index { base, .. } | ValueKind::Member { base, .. } => {
                self.lowered_view_provenance(base)
            }
            _ => Provenance::None,
        }
    }

    /// The compiler temporaries a lowered view value reads its storage from.
    ///
    /// A view may derive from a statement temporary directly (a projection of
    /// a materialized value), through a reborrow call whose single lend source
    /// is such a value, or through a conditional whose arms derive from
    /// different temporaries. Every such temporary is an owner: the view
    /// carries a loan of it, so a use after the temporary's statement release
    /// reports `E10030`.
    pub(super) fn lowered_temp_owners(&self, value: &Value) -> BTreeSet<ir::TempId> {
        let mut owners = BTreeSet::new();
        self.collect_lowered_temp_owners(value, &mut owners);
        owners
    }

    /// Collects the statement temporaries a lowered value reads through.
    fn collect_lowered_temp_owners(&self, value: &Value, owners: &mut BTreeSet<ir::TempId>) {
        match &value.kind {
            ValueKind::Materialize {
                temp,
                destination,
                value: inner,
                move_outs: _,
                value_move_outs: _,
                adopting: _,
            } => {
                // A view-typed temporary owns no storage and is never released,
                // so only an owning temporary is a loan owner; a type that may
                // own once substituted is one too, because an owning instance
                // releases the temporary and every view derived from it must
                // not outlive that release. A named destination is owned by
                // its binding, whose own scope carries the loan, so it names
                // no temporary owner. The wrapped value may itself read
                // through a temporary (a slice of an element of a call result),
                // so the walk continues into it.
                if destination.is_none()
                    && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty))
                {
                    if let Some(temp) = temp {
                        owners.insert(*temp);
                    }
                }
                self.collect_lowered_temp_owners(inner, owners);
            }
            ValueKind::Temp(temp) => {
                // A transfer temporary's value travels to a binding that owns
                // it, so only a destination temporary is a loan owner.
                if self.is_destination_temp(*temp) {
                    owners.insert(*temp);
                }
            }
            ValueKind::Index { base, .. } | ValueKind::Member { base, .. } => {
                self.collect_lowered_temp_owners(base, owners);
            }
            ValueKind::Cast { value: inner, .. } => {
                self.collect_lowered_temp_owners(inner, owners);
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.collect_lowered_temp_owners(then_value, owners);
                self.collect_lowered_temp_owners(else_value, owners);
            }
            ValueKind::Call {
                callee,
                args,
                receiver: None,
                ..
            } => {
                if let Some(source) = self
                    .lowered_lend_source(callee)
                    .and_then(|index| args.get(index))
                {
                    self.collect_lowered_temp_owners(source, owners);
                }
            }
            ValueKind::Intrinsic { name, args, .. } if name == "slice" => {
                if let Some(source) = args.first() {
                    self.collect_lowered_temp_owners(source, owners);
                }
            }
            // An array literal's elements and fill value are the value's
            // storage, so a view element of a temporary contributes the
            // temporary like any other projection.
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.collect_lowered_temp_owners(element, owners);
                }
                if let Some(fill) = fill {
                    self.collect_lowered_temp_owners(fill, owners);
                }
            }
            _ => {}
        }
    }

    /// The compiler-generated owner bindings a lowered view reads through.
    ///
    /// A generated owner (`__cl_ownedN`) lives in the checker's scope, so a
    /// view returned through it dies with the function exactly like a view of
    /// a named local: the caller's use lies after the owner's release. The
    /// walk mirrors [`Self::collect_lowered_temp_owners`] and reports the
    /// bindings so the return can record their loans and the liveness rule
    /// reports the escape once.
    pub(super) fn lowered_owner_bindings(&self, value: &Value) -> BTreeSet<usize> {
        let mut owners = BTreeSet::new();
        self.collect_lowered_owner_bindings(value, &mut owners);
        owners
    }

    /// The adopted view backings a value's view-like positions read.
    ///
    /// `view_position` marks whether the value itself is a position a view
    /// reads: the declared view type of a return, or a field the aggregate
    /// gates below admitted. A projection, a cast, or a conditional keeps the
    /// mark, so a chain that roots at an owner counts that owner, while an
    /// owning position's projection of the same owner does not. An aggregate
    /// gates each of its positions by the declared field or element type, and
    /// a place contributes its generated-owner identity together with the
    /// backings its binding carries.
    pub(super) fn carried_view_owners(
        &self,
        value: &Value,
        view_position: bool,
    ) -> BTreeSet<LoanOwner> {
        let mut owners = BTreeSet::new();
        self.collect_carried_view_owners(value, view_position, &mut owners);
        owners
    }

    /// Collects one value's carried view backings into `owners`.
    fn collect_carried_view_owners(
        &self,
        value: &Value,
        view_position: bool,
        owners: &mut BTreeSet<LoanOwner>,
    ) {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.collect_carried_view_owners(base, view_position, owners);
            }
            ValueKind::Cast { value: inner, .. } => {
                self.collect_carried_view_owners(inner, view_position, owners);
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.collect_carried_view_owners(then_value, view_position, owners);
                self.collect_carried_view_owners(else_value, view_position, owners);
            }
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&value.ty, name);
                for (field_name, field_value) in fields {
                    let position = declared
                        .iter()
                        .find(|(declared, _)| declared == field_name)
                        .map(|(_, ty)| ty.clone())
                        .unwrap_or_else(|| field_value.ty.clone());
                    if self.may_carry_view(&position) {
                        self.collect_carried_view_owners(field_value, true, owners);
                    }
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                // The declared element type decides whether the position can
                // carry a view: an element whose own recorded type is an owner
                // converted to a view still reads the position's storage.
                if self.may_carry_view(&value.ty.iterated_element()) {
                    for element in elements {
                        self.collect_carried_view_owners(element, true, owners);
                    }
                    if let Some(fill) = fill {
                        self.collect_carried_view_owners(fill, true, owners);
                    }
                }
            }
            ValueKind::Place(place) => {
                if let ir::PlaceBase::Local(name) = &place.base {
                    if let Some(id) = self
                        .bindings
                        .iter()
                        .position(|binding| binding.ir_name == *name)
                    {
                        if view_position && self.bindings[id].generated && self.bindings[id].needs_drop
                        {
                            owners.insert(LoanOwner::Binding(id));
                        }
                        owners.extend(self.binding_carried_owners(id));
                    }
                }
            }
            ValueKind::Call { callee, args, .. } => {
                // An aggregate call result may copy any argument's view-like
                // positions into its result — a pass-through or borrowing
                // callee hands back views of its arguments' storage — so every
                // argument that can carry a view contributes its backings.
                if !is_view_like(&value.ty) && self.may_carry_view(&value.ty) {
                    for arg in args {
                        if self.may_carry_view(&arg.ty) {
                            self.collect_carried_view_owners(arg, true, owners);
                        }
                    }
                } else if view_position && is_view_like(&value.ty) {
                    // A view-like result reads the storage of the call's
                    // single lend source, so that source is walked directly:
                    // the lowered collectors below stop at a struct literal,
                    // while the walk reaches the adopted owner a view-element
                    // field holds. The collectors still cover a derivation
                    // with no single source, such as an intrinsic.
                    if let Some(source) = self
                        .lowered_lend_source(callee)
                        .and_then(|index| args.get(index))
                    {
                        self.collect_carried_view_owners(source, true, owners);
                    }
                    for temp in self.lowered_temp_owners(value) {
                        owners.insert(LoanOwner::Temp(temp));
                    }
                    for id in self.lowered_owner_bindings(value) {
                        owners.insert(LoanOwner::Binding(id));
                    }
                }
            }
            _ => {
                if view_position && is_view_like(&value.ty) {
                    for temp in self.lowered_temp_owners(value) {
                        owners.insert(LoanOwner::Temp(temp));
                    }
                    for id in self.lowered_owner_bindings(value) {
                        owners.insert(LoanOwner::Binding(id));
                    }
                }
            }
        }
    }

    /// True when a type can hold a view in one of its positions.
    ///
    /// A view-like type holds storage a view reads directly; a struct or array
    /// holds views when any field or element can. Every other type — a scalar,
    /// a handle, or a raw pointer — owns or reaches its value without carrying
    /// a view into frame storage.
    pub(super) fn may_carry_view(&self, ty: &Ty) -> bool {
        self.sema.table.may_carry_view(ty)
    }

    /// The declared fields of a struct type with the instance's type arguments
    /// substituted.
    ///
    /// The list is empty when the type is not a known struct, so a caller can
    /// treat an unresolvable type as carrying nothing.
    pub(super) fn instance_fields(&self, ty: &Ty, name: &str) -> Vec<(String, Ty)> {
        let TyKind::Struct(_, args) = &ty.kind else {
            return Vec::new();
        };
        let Some(fields) = self.sema.table.struct_fields(name) else {
            return Vec::new();
        };
        let params = self.sema.table.struct_type_params(name).unwrap_or(&[]);
        fields
            .iter()
            .map(|(field, field_ty)| {
                (
                    field.clone(),
                    crate::types::substitute_instance(field_ty, params, args),
                )
            })
            .collect()
    }

    /// The binding id whose IR spelling names a generated owner.
    ///
    /// A place names its base by IR spelling, so the generated-owner check
    /// maps the spelling back to the binding table entry.
    fn generated_owner_id(&self, name: &str) -> Option<usize> {
        self.bindings
            .iter()
            .position(|binding| binding.generated && binding.ir_name == name)
    }

    /// Collects the generated owner bindings a value reads through.
    fn collect_lowered_owner_bindings(&self, value: &Value, owners: &mut BTreeSet<usize>) {
        match &value.kind {
            ValueKind::Place(place) => {
                if let ir::PlaceBase::Local(name) = &place.base {
                    if let Some(id) = self.generated_owner_id(name) {
                        if self.bindings[id].needs_drop {
                            owners.insert(id);
                        }
                    }
                }
            }
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.collect_lowered_owner_bindings(base, owners);
            }
            ValueKind::Cast { value: inner, .. } => {
                self.collect_lowered_owner_bindings(inner, owners);
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.collect_lowered_owner_bindings(then_value, owners);
                self.collect_lowered_owner_bindings(else_value, owners);
            }
            ValueKind::Call {
                callee,
                args,
                receiver: None,
                ..
            } => {
                if let Some(source) = self
                    .lowered_lend_source(callee)
                    .and_then(|index| args.get(index))
                {
                    self.collect_lowered_owner_bindings(source, owners);
                }
            }
            ValueKind::Intrinsic { name, args, .. } if name == "slice" => {
                if let Some(source) = args.first() {
                    self.collect_lowered_owner_bindings(source, owners);
                }
            }
            // An array literal's elements and fill value are the value's
            // storage, so a view element read through a generated owner
            // contributes that owner like any other projection.
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.collect_lowered_owner_bindings(element, owners);
                }
                if let Some(fill) = fill {
                    self.collect_lowered_owner_bindings(fill, owners);
                }
            }
            _ => {}
        }
    }

    /// The argument a view-returning call reborrows, when it elides one.
    ///
    /// Mirrors the source-level provenance rule on the lowered call: a user
    /// callee that returns an elided view and has exactly one lend parameter
    /// reborrows that argument; a standard-library `ViewOf` effect names its
    /// source argument directly. The lowered argument list already carries a
    /// dot call's receiver first, so the parameter index is the argument
    /// index.
    pub(super) fn lowered_lend_source(&self, callee: &str) -> Option<usize> {
        // A callee that names a local binding is a call through its func
        // value, so the value's own type decides any reborrow; a same-named
        // module function must not claim the call, or its declared lend would
        // suppress the result's binding and leak the owned result.
        if self.lookup(callee).is_some() {
            return None;
        }
        match self.program.callee(callee) {
            Some(Callee::User(decl)) => {
                let type_params: Vec<String> = decl
                    .type_params
                    .iter()
                    .map(|param| param.name.clone())
                    .collect();
                let returns = self.resolve_with(&decl.returns, &type_params);
                // A generic reborrow returns its type parameter, which is the
                // view at the call site; only a call whose result is a view
                // reaches this collector, so the parameter return qualifies.
                if !is_elided_view(&returns)
                    && !returns.is_param()
                    && !mentions_type_param(&returns)
                {
                    return None;
                }
                let candidates: Vec<usize> = decl
                    .params
                    .iter()
                    .enumerate()
                    .filter(|(_, param)| {
                        param.mode != Mode::Take
                            && (is_lend_candidate(&self.resolve_with(&param.ty, &type_params))
                                || mentions_type_param(&self.resolve_with(
                                    &param.ty,
                                    &type_params,
                                )))
                    })
                    .map(|(index, _)| index)
                    .collect();
                if candidates.len() == 1 {
                    Some(candidates[0])
                } else {
                    None
                }
            }
            Some(Callee::Stdlib {
                effect: StdlibEffect::ViewOf { arg, .. },
                ..
            }) => Some(arg),
            _ => None,
        }
    }

    /// Materializes a fixed-array read source that needs a place.
    ///
    /// An index base must name storage: a conditional base carries the chosen
    /// arm's ownership decisions, and a brace list has no C place at all, so
    /// neither can be indexed directly. Both are stored through the ordinary
    /// assignment into a fresh temporary and the read goes through that
    /// temporary. A value that already names storage, a non-array type, or a
    /// type that still mentions a generic parameter is returned unchanged.
    pub(super) fn materialize_read_place(&mut self, mut value: Value) -> Value {
        let needs_place = value.ty.is_fixed_array()
            && matches!(
                value.kind,
                ValueKind::Conditional { .. } | ValueKind::ArrayLit { .. }
            );
        if !needs_place {
            return value;
        }
        let ty = self.materialized_ty(&value);
        // A conditional whose arms project through a deeper conditional has no
        // C lvalue to copy from: the projection distributes into the arms
        // (`c ? (d ? b1.ys : b2.ys) : b3.ys`), so the element reads name the
        // selected arm's own storage instead of a member of a struct
        // conditional's temporary.
        if self.arms_project_through_conditional(&value) {
            value = self.bind_fixed_array_root(value);
        }
        // An array literal inside a conditionally evaluated operand must not be
        // filled while the enclosing expression is lowered: the guard emitter
        // stores it where the operand is actually evaluated, so a short circuit
        // leaves its elements unread and unevaluated.
        if self.defer_move_outs > 0 && matches!(value.kind, ValueKind::ArrayLit { .. }) {
            let temp = self.new_temp(ty.clone());
            self.mark_destination_temp(temp);
            self.register_pending_release(temp, &ty);
            return Value::new(
                ty,
                ValueKind::Materialize {
                    temp: Some(temp),
                    destination: None,
                    value: Box::new(value),
                    move_outs: Vec::new(),
                    value_move_outs: Vec::new(),
                    adopting: false,
                },
            );
        }
        // The eager store fills the temporary through a statement, but an owned
        // call trapped inside the stored value still needs its own temporary:
        // its guarded store drops the previous value before a re-store and its
        // release runs after the enclosing loop.
        self.materialize_owned_calls(&mut value);
        self.materialize_value_type(value, ty)
    }

    /// Binds a literal that only a store form can build before its projection.
    ///
    /// A projection reads a literal's field directly (`Inner { row: n1() }.row`)
    /// without storing the literal anywhere, and a C compound literal cannot
    /// name a fixed-array field that a call writes through the hidden
    /// destination or that a conditional fills per arm. The literal is
    /// therefore stored first and the projection reads that storage. A literal
    /// that owns storage binds to a body-scope local, so a view derived from
    /// its field outlives the statement that created it; a duplicable literal
    /// uses a statement temporary. Under a conditionally evaluated operand the
    /// fill is deferred to the path that evaluates the operand, so a skipped
    /// guard never runs the field's call.
    fn materialize_literal_read_base(&mut self, value: Value) -> Value {
        if !matches!(
            value.kind,
            ValueKind::StructLit { .. } | ValueKind::Conditional { .. }
        ) || !self.literal_read_needs_stores(&value)
        {
            return value;
        }
        // A projection of a conditional is a read. Materializing an owning
        // conditional that has a caller-storage arm would move that arm out of
        // its owner; key the skip on the arm's storage root, not on ownership:
        // an all-fresh owning conditional (a literal or call in every arm) may
        // be materialized, and a duplicable conditional copies its arms. An
        // owning mixed base stays a projection (a filed residual).
        if matches!(value.kind, ValueKind::Conditional { .. })
            && !self.sema.table.duplicable(&value.ty)
            && self.conditional_has_storage_arm(&value)
        {
            return value;
        }
        if self.defer_move_outs > 0 {
            return self.materialize_guard_literal(value);
        }
        let ty = value.ty.clone();
        if !(self.owns_drop(&ty) || self.maybe_owns(&ty)) {
            return self.materialize_value_type(value, ty);
        }
        let name = format!("__cl_owned{}", self.next_owned_temp);
        self.next_owned_temp += 1;
        let id = self.declare_generated_local(&name, ty.clone(), self.current_span);
        self.move_binding_to_body_scope(id);
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        self.bindings[id].used = true;
        let place = self.binding_place(id);
        self.emit(Statement::Assign {
            target: place.clone(),
            value,
        });
        Value::new(place.ty.clone(), ValueKind::Place(place))
    }

    /// True when one arm of a conditional names caller storage.
    ///
    /// A place-rooted arm (a local, parameter, global, raw-deref read, or a
    /// projection of one) is caller storage: a read base must not move it. A
    /// fresh call, a temporary, or a literal whose fields are fresh owns no
    /// caller storage and may be materialized. The walk enters literals so a
    /// place-valued field counts.
    fn conditional_has_storage_arm(&self, value: &Value) -> bool {
        let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        else {
            return false;
        };
        self.arm_roots_in_storage(then_value) || self.arm_roots_in_storage(else_value)
    }

    /// True when a value or one of its aggregate fields names caller storage.
    fn arm_roots_in_storage(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                if self.arm_roots_in_storage(base) {
                    return true;
                }
                // A projection of a fresh aggregate that owns (or is opaque)
                // would materialize only the selected part and lose the
                // root's unselected fields. Keep the projection form for that
                // shape (a filed residual) rather than leak the root.
                !self.sema.table.duplicable(&base.ty)
                    || self.maybe_owns(&base.ty)
                    || base.ty.is_unknown()
            }
            ValueKind::Unary {
                op: UnaryOp::Deref,
                ..
            } => true,
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.arm_roots_in_storage(then_value) || self.arm_roots_in_storage(else_value)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| self.arm_roots_in_storage(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.arm_roots_in_storage(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.arm_roots_in_storage(fill))
            }
            ValueKind::Template(pieces) => pieces.iter().any(|piece| match piece {
                ValuePiece::Placeholder { value: inner, .. } => self.arm_roots_in_storage(inner),
                _ => false,
            }),
            _ => false,
        }
    }

    /// Stores a value into a fresh temporary and returns the temporary value.
    ///
    /// The assignment is emitted eagerly into the current block, so it runs
    /// where the lowered expression is evaluated. When the temporary's type
    /// owns storage it joins the statement's pending release list.
    pub(super) fn materialize_value_type(&mut self, value: Value, ty: Ty) -> Value {
        let temp = self.new_temp(ty.clone());
        self.mark_destination_temp(temp);
        self.register_pending_release(temp, &ty);
        let place = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit(Statement::Assign {
            target: place,
            value,
        });
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// Stores an impure operand in a compiler temporary before it is used twice.
    ///
    /// Unlike [`Self::materialize_guard_operand`], which defers the assignment
    /// to the guarded construct, this emits the assignment immediately. Use it
    /// for an operand that appears in two places of one statement (the element
    /// read and the element address of a compound store): each appearance is
    /// guarded separately, so an operand left inline would run its side effect
    /// twice.
    pub(super) fn materialize_operand(&mut self, value: Value) -> Value {
        if is_pure_value(&value) || value.ty.is_closure() {
            return value;
        }
        // A fixed-array call is let through for the same reason as in
        // `materialize_guard_operand`: the call writes into the temporary
        // through its hidden out-parameter, so no array assignment is emitted.
        if matches!(
            &value.ty.kind,
            TyKind::Array { extents, .. } if extents.iter().all(Option::is_some)
        ) && !matches!(
            value.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. }
        )
        {
            return value;
        }
        self.materialize_value(value)
    }

    /// True when a raw-deref read of `ty` moves its pointee at some instance.
    ///
    /// A concrete owning type owns its storage, a type that mentions a generic
    /// parameter may own once substituted, and an unresolved type is not known
    /// yet, so all three positions move the pointee. A concrete duplicable
    /// pointee copies instead and keeps its storage.
    pub(super) fn owning_deref_read(&self, ty: &Ty) -> bool {
        self.owns_drop(ty) || self.maybe_owns(ty) || ty.is_unknown()
    }

    /// Pins an owning raw-deref read's pointer and moves its pointee once.
    ///
    /// The same pointer address is read by the store and then used to empty
    /// the pointee, so an impure pointer expression must be evaluated exactly
    /// once: a second evaluation could select a different pointee and leave
    /// the first one owned twice. An eagerly evaluated position pins the
    /// pointer with a statement; a conditionally evaluated position defers the
    /// fill to the guard, so a skipped path never runs the pointer. A value
    /// that is not a raw-deref read, or whose pointee duplicates, is returned
    /// unchanged: it copies and needs no move.
    pub(super) fn materialize_owning_deref(&mut self, value: Value) -> Value {
        let defer = self.defer_move_outs > 0;
        self.materialize_owning_deref_at(value, defer)
    }

    /// Defers an owning raw-deref read's pointer fill to its consuming store.
    ///
    /// A struct-literal field and an array-literal element evaluate in source
    /// order, so a statement emitted while the literal is lowered would run a
    /// later sibling's pointer before an earlier sibling's read. The fill
    /// travels on the value and the field or element store emits it at its own
    /// turn. A value that is not an owning raw-deref read is returned
    /// unchanged.
    pub(super) fn defer_owning_deref(&mut self, value: Value) -> Value {
        self.materialize_owning_deref_at(value, true)
    }

    /// Pins an owning raw-deref read's pointer, optionally at the consuming
    /// store's turn.
    ///
    /// An eagerly evaluated statement position may emit the pin as a
    /// statement. A conditionally evaluated or literal position defers the
    /// fill to the guard or store that consumes it, so a skipped path never
    /// runs the pointer and a later sibling's fill cannot move ahead of an
    /// earlier sibling's read.
    fn materialize_owning_deref_at(&mut self, value: Value, defer: bool) -> Value {
        if !self.owning_deref_read(&value.ty) {
            return value;
        }
        self.pin_deref_projection(value, defer)
    }

    /// Pins the pointer at the root of a `Deref`-rooted projection chain.
    ///
    /// A `(*p).field` or `(*p).items[i].field` read consumes the member, not
    /// only the bare dereference, so the pointer is pinned once and the
    /// projection is kept: the consuming store empties the selected member
    /// through the same address it read. A chain that does not root at a raw
    /// dereference, or one whose projected value does not own, is returned
    /// unchanged.
    pub(super) fn pin_deref_projection(&mut self, value: Value, defer: bool) -> Value {
        match value.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let operand = if defer {
                    self.defer_operand_fill((*operand).clone())
                } else {
                    self.capture_pointer_operand((*operand).clone())
                };
                Value::new(
                    value.ty,
                    ValueKind::Unary {
                        op: UnaryOp::Deref,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Member { base, name } => {
                let base = self.pin_deref_projection(*base, defer);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.pin_deref_projection(*base, defer);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            _ => value,
        }
    }

/// True when a raw-deref take's pointer operand can change across the call.
///
/// A bare place, an address-of, and a literal are stable values the callee
/// cannot redirect without naming the same binding; an index, a member, a
/// call, a cast, or a compound expression can select a different pointee after
/// a callee mutates an index, a field, or a pointer. The capture binds that
/// expression before the call so the move-out and alias test read one value.
fn pointer_capture_needed(&self, value: &Value) -> bool {
    match &value.kind {
        ValueKind::Index { .. }
        | ValueKind::Member { .. }
        | ValueKind::Call { .. }
        | ValueKind::ClosureCall { .. }
        | ValueKind::Binary { .. }
        | ValueKind::Cast { .. }
        | ValueKind::Conditional { .. } => true,
        ValueKind::Unary { op, operand } => {
            op.is_update()
                || matches!(op, UnaryOp::Deref)
                || (matches!(op, UnaryOp::AddressOf) && self.pointer_capture_needed(operand))
        }
        // A direct member lowers to a place with projections; a module global,
        // a writable parameter, or an aliased element can be redirected by the
        // callee. A bare by-value parameter and a local are stable copies.
        ValueKind::Place(place) => {
            !place.projections.is_empty()
                || matches!(
                    place.base,
                    ir::PlaceBase::Global(_)
                        | ir::PlaceBase::EnvField { .. }
                        | ir::PlaceBase::DerefTemp { .. }
                )
                || match &place.base {
                    ir::PlaceBase::Param(name) => self
                        .bindings
                        .iter()
                        .find(|binding| binding.ir_name == *name)
                        .is_some_and(|binding| binding.mode == Mode::Borrow),
                    _ => false,
                }
        }
        _ => false,
    }
}

    /// Captures a take argument's raw-deref pointer before the call runs.
    ///
    /// A pointer expression that can change across a call is not stable: the
    /// callee can mutate a global index, a pointee field, a module binding, or
    /// a writable parameter, so the move-out and alias test must read the same
    /// pointer value the call read. A bare by-value parameter, a bare local,
    /// and an existing compiler temporary are stable and stay direct.
    fn capture_pointer_operand(&mut self, value: Value) -> Value {
        if !self.pointer_capture_needed(&value) {
            return value;
        }
        self.materialize_value(value)
    }

    /// Defers an operand's evaluation to the path that reaches it.
    ///
    /// A bare local, by-value parameter, or existing temporary names a stable
    /// value; every other operand fills a temporary in the guard's expression,
    /// and the construct that reads it names the temporary. The pointer fill of
    /// a guarded raw-deref take travels here, so the skipped path of
    /// `&&`/`||`/`?:` never evaluates the pointer.
    fn defer_operand_fill(&mut self, value: Value) -> Value {
        if !self.pointer_capture_needed(&value) {
            return value;
        }
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: false,
            },
        )
    }

    /// Binds a consumed projection's ownerless call root to an owned temporary.
    ///
    /// A field or element read of a fresh call result names no storage that
    /// outlives the statement, so consuming it (a return, an owned binding, or a
    /// `take` argument) would copy the selected part while the result's other
    /// fields are never released. The root call is bound to an owned local and
    /// the projection is re-rooted at that local, so the ordinary move and
    /// return emission empties the selected field and the local's scope release
    /// drops only the remaining fields. A chain that already roots in storage,
    /// or a root that owns nothing, is returned unchanged.
    pub(super) fn bind_ownerless_projection_root(&mut self, value: Value) -> Value {
        match value.kind {
            // A fixed array's `.len` is its structural extent: the member
            // reads no storage, so the chain needs no owner and its root does
            // not evaluate.
            ValueKind::Member { ref base, ref name }
                if name == "len" && base.ty.is_fixed_array() =>
            {
                value
            }
            ValueKind::Member { base, name } => {
                let base = self.bind_ownerless_projection_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_ownerless_projection_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            // The root of the chain: a fresh call result owns its storage only
            // until the statement ends, so it is bound to a scope local. A
            // result that owns nothing to release is left inline.
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    self.materialize_owned_argument(value, false)
                } else {
                    value
                }
            }
            // A struct literal with owning fields is a storage root of its
            // own: its C compound literal has block lifetime and no cleanup,
            // so a projection of it must read through a bound local the
            // binding's scope releases.
            ValueKind::StructLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    self.materialize_owned_argument(value, false)
                } else {
                    value
                }
            }
            // A conditional whose arms own their values is bound as one value:
            // the owned-conditional store adopts the chosen arm, so every
            // arm's result is released exactly once. A conditional with a
            // place-rooted arm keeps its inline read, because adopting it would
            // empty storage the caller still owns. Binding each arm's root
            // instead would release the selected member a consuming store
            // copies, so the per-arm ownership stays with the view binder,
            // whose binding only reads.
            ValueKind::Conditional { .. } => {
                if self.conditional_borrows_place(&value) {
                    value
                } else {
                    let owning =
                        !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                    if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                        self.materialize_owned_argument(value, false)
                    } else {
                        value
                    }
                }
            }
            _ => value,
        }
    }

    /// Re-roots an ownerless projection chain at a local in the view's scope.
    ///
    /// Mirrors [`Self::bind_ownerless_projection_root`] for a view binding: the
    /// same roots bind — a fresh call result, a struct literal with owning
    /// fields, or a conditional of either — but the owner stays in the scope
    /// that declares the view. A view must not outlive the storage it reads,
    /// so the scope cleanup releases the backing after the binding's last use
    /// and the liveness pass rejects a view that escapes the scope. A chain
    /// that already roots in storage, or a root that owns nothing, is returned
    /// unchanged.
    pub(super) fn bind_view_projection_root(&mut self, value: Value) -> Value {
        self.bind_view_projection_root_mode(value, false)
    }

    /// Binds a view projection root for a loop condition.
    ///
    /// A loop condition re-evaluates its operands every iteration, so the root
    /// owner must be a per-evaluation materialization with a pending release,
    /// not a block-local owner that lives until the enclosing block ends.
    pub(super) fn bind_loop_condition_projection_root(&mut self, value: Value) -> Value {
        self.bind_view_projection_root_mode(value, true)
    }

    fn bind_view_projection_root_mode(&mut self, value: Value, loop_condition: bool) -> Value {
        match value.kind {
            // A fixed array's `.len` is its structural extent: the member
            // reads no storage, so the chain needs no owner.
            ValueKind::Member { ref base, ref name }
                if name == "len" && base.ty.is_fixed_array() =>
            {
                value
            }
            ValueKind::Member { base, name } => {
                let base = self.bind_view_projection_root_mode(*base, loop_condition);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_view_projection_root_mode(*base, loop_condition);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::StructLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) {
                    if loop_condition {
                        self.materialize_loop_condition_operand(value)
                    } else {
                        self.materialize_scoped_owner(value)
                    }
                } else {
                    value
                }
            }
            // A conditional whose arms own their values is bound as one scoped
            // owner: the owned-conditional store adopts the chosen arm once. An
            // arm that projects out of an ownerless root, a place-rooted arm,
            // and a view-typed result all keep the conditional inline and own
            // each ownerless arm's root in its own branch instead: the
            // projected root's other fields release, the place stays a borrow,
            // and the backing lives in the view binding's scope.
            ValueKind::Conditional { .. } => {
                let whole_owned = (!self.sema.table.duplicable(&value.ty)
                    || self.maybe_owns(&value.ty))
                    && !is_view(&value.ty)
                    && !value.ty.is_unknown();
                let arm_fill = (self.conditional_needs_arm_fill(&value)
                    || self.view_position_ownerless(&value))
                    && self.materialize_owned_temporaries;
                if self.conditional_has_ownerless_projection_arm(&value) {
                    if arm_fill {
                        self.hoist_view_conditional_arms(value)
                    } else {
                        value
                    }
                } else if whole_owned && !self.conditional_borrows_place(&value) {
                    // A conditional that can select the null literal keeps that
                    // nullness in the owner's type: the destination's widening
                    // then guards its view construction instead of building a
                    // view over the null handle.
                    let mut value = value;
                    if value.selects_null() {
                        value.ty.nullable = true;
                    }
                    if loop_condition {
                        self.materialize_loop_condition_operand(value)
                    } else {
                        self.materialize_scoped_owner(value)
                    }
                } else if arm_fill {
                    self.hoist_view_conditional_arms(value)
                } else {
                    value
                }
            }
            // A view-element array is a list of views, so each element's
            // storage binds exactly as a single view's would: a place element
            // keeps its loan, a temporary element's backing adopts a scoped
            // owner, and a static element needs none.
            ValueKind::ArrayLit { elements, fill } => {
                let elements = elements
                    .into_iter()
                    .map(|element| self.bind_view_projection_root_mode(element, loop_condition))
                    .collect();
                let fill = fill
                    .map(|fill| Box::new(self.bind_view_projection_root_mode(*fill, loop_condition)));
                Value::new(value.ty, ValueKind::ArrayLit { elements, fill })
            }
            _ => value,
        }
    }

    /// Adopts the view backings of a view-element array value in this frame.
    ///
    /// The elements are views of their sources, so a temporary element's
    /// backing must live at least as long as the value that stores the views:
    /// each element binds exactly as a view binding's storage does. The owner
    /// is placed in the function body scope, so it also outlives a destination
    /// binding declared outside the statement's own block. Callers of this
    /// helper must not be conditionally evaluated: an eager binding would run
    /// the backing's call before its guard.
    pub(super) fn adopt_view_backings(&mut self, value: Value) -> Value {
        let value = self.bind_view_projection_root(value);
        for id in self.lowered_owner_bindings(&value) {
            self.move_binding_to_body_scope(id);
        }
        value
    }

    /// Binds the view-like positions of an aggregate for a guarded operand.
    ///
    /// Mirrors [`Self::adopt_view_backings`] for a conditionally evaluated
    /// operand: each view-like position's ownerless root binds through the
    /// deferred materialization, so its fill runs only where the guard reaches
    /// it and the statement's release frees it on that path. A position that
    /// already names storage keeps its spelling, and an owning position stays
    /// untouched because its value travels with the aggregate.
    fn adopt_guarded_view_backings(&mut self, value: Value) -> Value {
        // Every caller establishes that the position can carry a view, so the
        // value's own recorded type is not consulted here: a position typed
        // `str` may hold an owner converted to a view, whose value type is the
        // owner.
        let Value { ty, kind, .. } = value;
        match kind {
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let fields = fields
                    .into_iter()
                    .map(|(field_name, field_value)| {
                        let position = declared
                            .iter()
                            .find(|(declared, _)| declared == &field_name)
                            .map(|(_, ty)| ty.clone())
                            .unwrap_or_else(|| field_value.ty.clone());
                        let field_value = if self.may_carry_view(&position) {
                            self.adopt_guarded_view_backings(field_value)
                        } else {
                            field_value
                        };
                        (field_name, field_value)
                    })
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let view_like = self.may_carry_view(&ty.iterated_element());
                let elements = elements
                    .into_iter()
                    .map(|element| {
                        if view_like {
                            self.adopt_guarded_view_backings(element)
                        } else {
                            element
                        }
                    })
                    .collect();
                let fill = fill.map(|fill| {
                    Box::new(if view_like {
                        self.adopt_guarded_view_backings(*fill)
                    } else {
                        *fill
                    })
                });
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            other => self.bind_guarded_projection_root(Value::new(ty, other)),
        }
    }

    /// Binds the backing of a view-returning call's reborrowed argument.
    ///
    /// The result of a view-returning call reads the storage its single lend
    /// source derives from, so a returned view through the call must own the
    /// source's backing exactly as a direct derivation does. Binding the
    /// source lets the return's escape rule report a backing that dies with
    /// the frame rather than leaving the caller's view pointed at it. A call
    /// with no single lend source, or with a receiver, keeps its spelling.
    pub(super) fn bind_view_call_argument(&mut self, value: Value) -> Value {
        let Value { ty, kind, .. } = value;
        let ValueKind::Call {
            callee,
            type_args,
            args,
            receiver,
        } = kind
        else {
            return Value::new(ty, kind);
        };
        if receiver.is_none() {
            if let Some(index) = self.lowered_lend_source(&callee) {
                let mut args = args;
                if let Some(arg) = args.get_mut(index) {
                    let pending =
                        std::mem::replace(arg, Value::new(Ty::unknown(), ValueKind::Aggregate));
                    *arg = self.bind_view_projection_root(pending);
                }
                return Value::new(
                    ty,
                    ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    },
                );
            }
        }
        Value::new(
            ty,
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            },
        )
    }

    /// Binds an operand conditional's ownerless projection roots.
    ///
    /// A conditional used as a binary operand is not a consumed projection
    /// chain, so the ordinary member/root hooks do not visit its arms. The
    /// fresh arm's root still owns residual storage (`mkBox(7).n`), so bind
    /// each ownerless arm on its own path before the operation reads the
    /// selected value.
    fn own_conditional_operand_root(&mut self, value: Value) -> Value {
        if matches!(value.kind, ValueKind::Conditional { .. })
            && self.conditional_projection_root_owns_residual(&value)
        {
            self.own_ownerless_conditional_arms(value)
        } else {
            value
        }
    }

    /// Binds a consumed projection's call root for a conditionally evaluated
    /// operand.
    ///
    /// An operand inside `&&`/`||`/`?:` runs only on the path that reaches it, so
    /// the ownerless call root cannot be bound to an eagerly assigned scope
    /// local: the binding would run the root call even when the operand is
    /// skipped. The root is wrapped in the deferred [`ValueKind::Materialize`]
    /// shape the guard emitter fills on the evaluated path, and the temporary's
    /// registered release frees every field the take does not move out. The
    /// recursion and the ownership rules match
    /// [`Self::bind_ownerless_projection_root`]; a chain that already roots in
    /// storage, or a root that owns nothing, is returned unchanged.
    pub(super) fn bind_guarded_projection_root(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.bind_guarded_projection_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_guarded_projection_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            // The root of the chain: a fresh call result owns its storage only
            // until the statement ends. The deferred materialization fills the
            // temporary where the operand is evaluated and releases it with the
            // statement, so a skipped path never runs the call.
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    self.materialize_guard_operand(value)
                } else {
                    value
                }
            }
            // A struct literal with owning fields is a storage root of its
            // own: its C compound literal has block lifetime and no cleanup,
            // so the deferred materialization fills a temporary with it where
            // the operand is evaluated — the taken path only — and the
            // statement's release frees the fields the consumer does not
            // move. A literal that owns nothing stays inline.
            ValueKind::StructLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    self.materialize_guard_operand(value)
                } else {
                    value
                }
            }
            ValueKind::Conditional { .. }
                if self.conditional_projection_root_owns_residual(&value) =>
            {
                self.own_ownerless_conditional_arms(value)
            }
            // A conditional whose arms own their values is bound as one value
            // through the deferred materialization: the guard emitter fills it
            // with the chosen arm on the evaluated path only, and its release
            // drops that arm's storage. An arm that projects out of an
            // ownerless root, a place-rooted arm, and a view-typed result all
            // keep the conditional inline and bind each ownerless arm's root
            // through the deferred fill instead: the projected root's other
            // fields release, the place stays a borrow, and the fresh root
            // releases on its own path.
            ValueKind::Conditional { .. } => {
                let whole_owned = (!self.sema.table.duplicable(&value.ty)
                    || self.maybe_owns(&value.ty))
                    && !is_view(&value.ty)
                    && !value.ty.is_unknown();
                let arm_fill = self.conditional_needs_arm_fill(&value)
                    && self.materialize_owned_temporaries;
                if self.conditional_has_ownerless_projection_arm(&value) {
                    if arm_fill {
                        self.own_ownerless_conditional_arms(value)
                    } else {
                        value
                    }
                } else if whole_owned && !self.conditional_borrows_place(&value) {
                    self.materialize_guard_operand(value)
                } else if arm_fill {
                    self.own_ownerless_conditional_arms(value)
                } else {
                    value
                }
            }
            _ => value,
        }
    }

    /// Binds a fixed-array projection arm's ownerless root on the arm's path.
    ///
    /// The per-arm store copies the selected fixed-array projection. C cannot
    /// take the address of a member of an rvalue, so a root that is a call or
    /// closure result fills a temporary through the deferred materialization.
    /// The fill runs only on the arm's path, so a skipped arm never evaluates
    /// its root. A duplicable root still needs the temporary because the copy
    /// needs an lvalue; its release is a no-op.
    fn bind_guarded_fixed_array_root(&mut self, value: Value) -> Value {
        // A projection whose chain roots at a conditional has no single C
        // lvalue. Distribute the projection into the arms first; each arm's
        // root then binds on its own path through the guarded materialization.
        if self.roots_in_conditional(&value) {
            return self.bind_fixed_array_root(value);
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.bind_guarded_fixed_array_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_guarded_fixed_array_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => {
                self.materialize_guard_operand(value)
            }
            ValueKind::StructLit { .. } => self.materialize_guard_literal(value),
            _ => value,
        }
    }

    /// Binds an ownerless owned result that an intrinsic only borrows.
    ///
    /// An intrinsic such as `len` reads its argument without taking ownership,
    /// so the argument's storage is released by the enclosing statement's
    /// cleanup rather than by the callee. A named local already has an owner;
    /// an unnamed call result has none and leaks unless it is bound. The value
    /// is bound exactly like a named call's borrowed argument, so the same
    /// release paths apply. A conditionally evaluated argument (the right side
    /// of `&&` or `||`, or a `?:` arm) is bound through the deferred
    /// materialization instead: its fill runs only on the path that evaluates
    /// the argument, and the statement's registered release frees it there.
    pub(super) fn bind_intrinsic_argument(&mut self, value: Value) -> Value {
        if is_view(&value.ty) || value.ty.is_unknown() || self.projects_from_place(&value) {
            return value;
        }
        // A borrowing intrinsic only reads its argument, and a raw-deref read
        // names the caller's own pointee. Binding the read into a released
        // temporary would free storage the caller still owns, so a chain
        // rooted at the dereference passes unchanged: `len(*alt(p, q))` and
        // `len((*alt(p, q)).s)` read the pointee without consuming it.
        if deref_rooted(&value) {
            return value;
        }
        // A projection chain rooted at a conditional that needs an arm fill
        // must not be bound as one value: the owned-conditional store adopts
        // the chosen arm, which would empty storage a place-borrowing arm only
        // reads, and an all-ownerless conditional's un-moved root fields would
        // leak. Each arm is bound on its own path instead — evaluated under a
        // branch at this statement position when there is one — so a place
        // stays readable, a fresh arm's root releases exactly once, and the
        // argument keeps its position in the evaluation order. A member or
        // element projection (`(c ? b : mk()).v`) walks down to the
        // conditional the same way, so the argument reads through the bound
        // roots instead of materializing the projection into a released
        // temporary that aliases the place arm or leaks the root's other
        // fields.
        if self.conditional_root_needs_arm_fill(&value)
            && self.materialize_owned_temporaries
            && !value.ty.is_unknown()
        {
            return if self.defer_move_outs == 0 {
                self.hoist_ownerless_arm(value)
            } else {
                self.own_ownerless_arm(value)
            };
        }
        if !(self.owns_drop(&value.ty) || self.maybe_owns(&value.ty)) {
            return value;
        }
        // A call that may reborrow an owned argument returns storage that
        // argument's owner already releases; binding the result would create a
        // second owner for the same storage. The intrinsic only borrows, so the
        // aliased value needs no binding of its own.
        if self.value_may_lend(&value) {
            return value;
        }
        // A transfer temporary that carries ownership is released by the
        // enclosing statement; registering it keeps a single owner without a
        // second binding. A temporary that already has a registered release is
        // left alone so the release is not repeated, and the temporary's
        // re-assignment pre-release covers a statement that runs again.
        if let ValueKind::Temp(id) = &value.kind {
            if !self.has_pending_release(*id, &value.ty) {
                self.register_pending_release(*id, &value.ty);
            }
            return value;
        }
        // A projection over a fresh root that owns residual storage binds the
        // root, so the root's remaining fields release while the projected
        // value stays a read: `mk().v` owns the member, not the root, and
        // binding the member alone drops the root's other fields. A sole-field
        // root owns nothing besides the member, so the member binding stays,
        // and a deferred operand binds through the guarded fill so the root's
        // call runs on the evaluated path only.
        if !self.projects_from_place(&value)
            && matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
            && self.conditional_projection_root_owns_residual(&value)
        {
            return if self.defer_move_outs == 0 {
                self.bind_ownerless_projection_root(value)
            } else {
                self.bind_guarded_projection_root(value)
            };
        }
        if self.defer_move_outs > 0 {
            self.materialize_guard_operand(value)
        } else {
            self.materialize_owned_argument(value, false)
        }
    }

    /// Binds an owned member receiver at a read position.
    ///
    /// A plain member read of an ownerless owned value (`spawn().count`,
    /// `mk().b.c`) leaves the projection root without an owner, so its
    /// storage leaks; only intrinsic arguments and dot-`len` receivers were
    /// bound before. The projection chain is bound at its root exactly like a
    /// consumed projection, so the enclosing construct's cleanup releases the
    /// whole result and the chain reads through the bound root. The bind runs
    /// only at the read positions that take the member value (casts, intrinsic
    /// arguments, call arguments, and return reads); consume preparation,
    /// conditionally evaluated operands, and loop conditions keep their own
    /// machinery and are excluded. A chain that already roots in storage, or a
    /// root that owns nothing, is returned unchanged.
    pub(super) fn bind_member_receiver(&mut self, value: Value) -> Value {
        if self.in_loop_condition {
            return value;
        }
        if self.defer_move_outs > 0 {
            // A member argument under a guard is evaluated only on the path
            // that reaches it, so its fresh root binds through the deferred
            // fill. The scalar read keeps the root alive until the statement's
            // release, and a skipped path never runs the call.
            return match value.kind {
                ValueKind::Member { .. } | ValueKind::Index { .. } => {
                    self.bind_guarded_projection_root(value)
                }
                other => Value::new(value.ty, other),
            };
        }
        match value.kind {
            ValueKind::Member { .. } => self.bind_ownerless_projection_root(value),
            other => Value::new(value.ty, other),
        }
    }

    /// True when any reachable arm of a conditional roots in a place.
    ///
    /// The owned-conditional store adopts the chosen arm, so a conditional
    /// whose arm tree contains a place-rooted leaf must stay an inline read.
    /// Every non-conditional leaf is judged by the same predicate that tells a
    /// place projection from a fresh value, so a nested conditional is covered
    /// at any depth.
    pub(super) fn conditional_borrows_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.conditional_borrows_place(then_value)
                    || self.conditional_borrows_place(else_value)
            }
            _ => self.projects_from_place(value),
        }
    }

    /// True when a value is a projection of a conditional with a place arm.
    ///
    /// The conditional stays an inline read (its place arm must not be
    /// adopted), so adopting the projected member would copy storage the
    /// place arm still owns and release it twice; the value passes through
    /// instead, and the fresh arm's storage stays with the enclosing
    /// statement. A bare conditional is not a projection: the conditional
    /// paths handle it (the per-arm fill, the owned-conditional store, or the
    /// array-decay spelling).
    fn projects_from_conditional_borrow(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.conditional_borrows_place_root(base)
            }
            _ => false,
        }
    }

    /// True when a chain roots at a conditional with a place arm.
    fn conditional_borrows_place_root(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.conditional_borrows_place_root(base)
            }
            ValueKind::Conditional { .. } => self.conditional_borrows_place(value),
            _ => false,
        }
    }

    /// True when a value is a chain rooted at a conditional whose arms need a
    /// fill.
    ///
    /// A member or element chain descends to its root; a root that is not a
    /// conditional names no arms to bind. A projection chain fires whenever
    /// its root's arms need a fill — the mixed conditional with a
    /// place-borrowing arm and the all-ownerless conditional alike, so an
    /// intrinsic argument never materializes the projection alone. A bare
    /// conditional fires only when an arm borrows a place: an ownerless bare
    /// conditional is handled by the whole-value binder, which owns its
    /// chosen arm itself.
    fn conditional_root_needs_arm_fill(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.chain_conditional_needs_arm_fill(base)
            }
            ValueKind::Conditional { .. } => {
                self.conditional_borrows_place(value) && self.conditional_needs_arm_fill(value)
            }
            _ => false,
        }
    }

    /// True when the base under a projection is a conditional whose arms need
    /// a fill.
    fn chain_conditional_needs_arm_fill(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.chain_conditional_needs_arm_fill(base)
            }
            ValueKind::Conditional { .. } => self.conditional_needs_arm_fill(value),
            _ => false,
        }
    }

    /// Binds the ownerless arms of a conditional lend argument.
    ///
    /// A place-rooted arm stays a borrow; every other arm — a fresh call
    /// result, a struct literal, or a nested conditional of either — binds
    /// through the deferred fill, so its storage is released by the
    /// statement's registered release only on the path that evaluates it. A
    /// conditional whose arms all stand on existing storage is returned
    /// unchanged: every leaf already lends the caller's storage.
    fn own_ownerless_conditional_arms(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let then_value = self.own_ownerless_arm(*then_value);
                let else_value = self.own_ownerless_arm(*else_value);
                Value::new(
                    value.ty,
                    ValueKind::Conditional {
                        condition,
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Binds one arm of a conditional lend argument when it owns storage.
    ///
    /// A place-rooted arm, or a conditional of place-rooted arms, stays
    /// inline. A temporary that already carries a registered release keeps
    /// that single owner. A projection arm binds its own root, so a selected
    /// member read does not release alone while the root's other fields keep
    /// their storage. Every other arm binds through the deferred fill.
    fn own_ownerless_arm(&mut self, value: Value) -> Value {
        if self.projects_from_place(&value) {
            return value;
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.own_ownerless_arm(*base);
                return Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                );
            }
            ValueKind::Index { base, index } => {
                let base = self.own_ownerless_arm(*base);
                return Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                );
            }
            ValueKind::Conditional { .. } => {
                return self.own_ownerless_conditional_arms(value);
            }
            ValueKind::Temp(id) => {
                if !self.has_pending_release(id, &value.ty) {
                    self.register_pending_release(id, &value.ty);
                }
                return value;
            }
            // A literal's owning field sources were left in place while the
            // conditionally evaluated arm was lowered, so binding the literal
            // fills it only after moving those sources on the evaluated path:
            // the literal holds the only reference and its release empties
            // them exactly once.
            ValueKind::StructLit { .. } => {
                let value = self.consume_literal_sources(value);
                return self.materialize_guard_operand(value);
            }
            _ => {}
        }
        self.materialize_guard_operand(value)
    }

    /// Evaluates a view conditional's ownerless arm roots on their own paths.
    ///
    /// A view binding of a conditional projection (`(c ? b : mk()).v`) must
    /// keep a place arm a borrow while every ownerless arm's root is owned for
    /// the view's scope: each root binds inside a branch only its own path
    /// reaches, the scope's cleanup releases it after the binding's last use,
    /// and the binding's view reads through the selected root. The condition
    /// is evaluated once, and a nested conditional recurses into its own
    /// branch.
    pub(super) fn hoist_view_conditional_arms(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let cond_ty = condition.ty.clone();
                let cond_id = self.new_temp(cond_ty.clone());
                let cond_place = Place {
                    base: ir::PlaceBase::Temp(cond_id),
                    projections: Vec::new(),
                    ty: cond_ty.clone(),
                };
                self.emit(Statement::Assign {
                    target: cond_place.clone(),
                    value: *condition,
                });
                let cond_value =
                    || Value::new(cond_ty.clone(), ValueKind::Place(cond_place.clone()));
                let then_block = self.new_block();
                let else_block = self.new_block();
                let join = self.new_block();
                self.terminate(Terminator::Branch {
                    condition: cond_value(),
                    on_true: then_block,
                    on_false: else_block,
                    shape: BranchShape::If { join },
                });
                self.switch_to(then_block);
                let then_value = self.own_view_arm(*then_value);
                self.terminate(Terminator::Goto(join));
                self.switch_to(else_block);
                let else_value = self.own_view_arm(*else_value);
                self.terminate(Terminator::Goto(join));
                self.switch_to(join);
                Value::new(
                    value.ty,
                    ValueKind::Conditional {
                        condition: Box::new(cond_value()),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Binds one view conditional arm's owning root in its own branch.
    ///
    /// Mirrors [`Self::bind_view_projection_root`] for one arm: a place-rooted
    /// arm stays a borrow, a nested conditional recurses, a fresh call or
    /// literal root binds to a scope owner the view's scope releases, and a
    /// view-returning call binds the backing its single lend source reads
    /// exactly as a direct derivation does. A projection the deferred fill
    /// already bound to a statement temporary is unbound here: the destination
    /// keeps the view past the statement, so the root binds to a scope owner
    /// instead and the statement temporary's release stays a no-op.
    fn own_view_arm(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.own_view_arm(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.own_view_arm(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            // A view-returning call reborrows its single lend source, so the
            // destination keeps a view of that source's storage: the source
            // binds for the destination's frame exactly as a direct derivation
            // does. A call that owns its result binds as a whole instead.
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } if receiver.is_none() && is_view(&value.ty) => {
                let index = self.lowered_lend_source(&callee);
                let mut args = args;
                if let Some(index) = index {
                    if let Some(arg) = args.get_mut(index) {
                        let pending =
                            std::mem::replace(arg, Value::new(Ty::unknown(), ValueKind::Aggregate));
                        *arg = self.own_view_arm(pending);
                    }
                }
                Value::new(
                    value.ty,
                    ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    },
                )
            }
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) {
                    self.materialize_scoped_owner(value)
                } else {
                    value
                }
            }
            // The deferred fill bound this position's root to a statement
            // temporary; a destination that keeps the view needs the backing
            // past the statement, so the root binds to a scope owner here
            // instead. The statement temporary stays empty, and its release
            // frees nothing.
            ValueKind::Materialize { value: inner, .. } => self.own_view_arm(*inner),
            // A literal arm carries its view positions as fields or elements: a
            // position that reads a fresh result binds that root for the
            // destination's frame, exactly as a direct view projection does,
            // while every other position keeps its spelling. An owning literal
            // binds its view positions first: the whole-literal owner and the
            // store's move-out copy the views, so every backing root must live
            // in the same scope the owner does.
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                let value = if !is_view(&value.ty)
                    && self.aggregate_has_ownerless_view_positions(&value)
                {
                    self.own_aggregate_view_positions(value)
                } else {
                    value
                };
                if owning && !is_view(&value.ty) {
                    self.materialize_scoped_owner(value)
                } else {
                    value
                }
            }
            ValueKind::Conditional { .. } => self.hoist_view_conditional_arms(value),
            _ => value,
        }
    }

    /// True when an aggregate carries a view position over fresh storage.
    ///
    /// A literal's view-carrying field or element may read a member of a fresh
    /// call result (`Holder { names: [mk().v] }`): the position's root owns
    /// storage the destination's frame must release, so the aggregate needs the
    /// same root binding a direct view projection does.
    pub(super) fn aggregate_has_ownerless_view_positions(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&value.ty, name);
                fields.iter().any(|(field_name, field)| {
                    let position = declared
                        .iter()
                        .find(|(declared, _)| declared == field_name)
                        .map(|(_, ty)| ty.clone())
                        .unwrap_or_else(|| field.ty.clone());
                    self.may_carry_view(&position) && self.view_position_ownerless(field)
                })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let view_like = self.may_carry_view(&value.ty.iterated_element());
                view_like
                    && (elements
                        .iter()
                        .any(|element| self.view_position_ownerless(element))
                        || fill
                            .as_deref()
                            .is_some_and(|fill| self.view_position_ownerless(fill)))
            }
            _ => false,
        }
    }

    /// True when a conditional's arms carry a view position over fresh storage.
    ///
    /// A carrier destination's conditional of literals (`g ? Holder { names:
    /// [mk().v] } : ...`) carries views of fresh results on the arm that runs:
    /// each taken arm's root binds for the destination's frame exactly as a
    /// direct view projection does.
    pub(super) fn conditional_has_ownerless_view_positions(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.aggregate_has_ownerless_view_positions(then_value)
                    || self.aggregate_has_ownerless_view_positions(else_value)
            }
            _ => false,
        }
    }

    /// True when a view position's chain roots at ownerless storage.
    ///
    /// A projection the deferred fill bound to a statement temporary reads the
    /// storage its inner value names: the temporary's release runs at the
    /// statement's end, so it does not own the backing for a view the
    /// destination keeps. The walk looks through such a binding, while a chain
    /// that roots at a place or a scope owner already names storage the frame
    /// holds.
    fn view_position_ownerless(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Materialize { value: inner, .. } => self.view_position_ownerless(inner),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                if matches!(base.kind, ValueKind::Materialize { .. }) {
                    return self.view_position_ownerless(base);
                }
                if self.projects_from_place(value) {
                    return false;
                }
                self.view_position_ownerless(base)
            }
            // An aggregate position carries the storage its own view positions
            // read, so the walk descends to them.
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                self.aggregate_has_ownerless_view_positions(value)
            }
            // A conditional selects one arm at run time, so either arm's storage
            // may be the one the view reads; the walk judges both.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.view_position_ownerless(then_value) || self.view_position_ownerless(else_value)
            }
            // A view-returning call reborrows its single lend source, so the
            // view reads whatever that source reads; every other call roots at
            // its own result.
            ValueKind::Call { callee, args, .. } if is_view(&value.ty) => self
                .lowered_lend_source(callee)
                .and_then(|index| args.get(index))
                .is_some_and(|source| self.view_position_ownerless(source)),
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                owning && !is_view(&value.ty) && !value.ty.is_unknown()
            }
            _ => false,
        }
    }

    /// Binds an aggregate arm's view positions for the destination's frame.
    ///
    /// Mirrors [`Self::own_view_arm`] over an aggregate: each view-carrying
    /// position's ownerless root binds to a scope owner the destination's frame
    /// releases, so a literal arm that carries a view of a fresh result keeps
    /// its backing for the destination's lifetime while the root's remaining
    /// fields release at the scope's end.
    fn own_aggregate_view_positions(&mut self, value: Value) -> Value {
        let Value { ty, kind, .. } = value;
        match kind {
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let fields = fields
                    .into_iter()
                    .map(|(field_name, field_value)| {
                        let position = declared
                            .iter()
                            .find(|(declared, _)| declared == &field_name)
                            .map(|(_, ty)| ty.clone())
                            .unwrap_or_else(|| field_value.ty.clone());
                        let field_value = if self.may_carry_view(&position) {
                            self.own_view_position(field_value)
                        } else {
                            field_value
                        };
                        (field_name, field_value)
                    })
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let view_like = self.may_carry_view(&ty.iterated_element());
                let elements = elements
                    .into_iter()
                    .map(|element| {
                        if view_like {
                            self.own_view_position(element)
                        } else {
                            element
                        }
                    })
                    .collect();
                let fill = fill.map(|fill| {
                    Box::new(if view_like {
                        self.own_view_position(*fill)
                    } else {
                        *fill
                    })
                });
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            other => self.own_view_arm(Value::new(ty, other)),
        }
    }

    /// Binds one view position of an aggregate arm.
    fn own_view_position(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional { .. } => self.hoist_view_conditional_arms(value),
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                self.own_aggregate_view_positions(value)
            }
            other => self.own_view_arm(Value::new(value.ty, other)),
        }
    }

    /// True when any reachable arm of a conditional owns storage to fill.
    ///
    /// A place-rooted arm stays an inline read; every other arm — a fresh call
    /// result, a literal, or a nested conditional of either — needs its own
    /// evaluated temporary.
    pub(super) fn conditional_needs_arm_fill(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.arm_needs_fill(then_value) || self.arm_needs_fill(else_value),
            _ => false,
        }
    }

    /// True when one conditional arm needs an evaluated temporary.
    ///
    /// The chain walks to the arm's root: a place-rooted arm stays inline, a
    /// temporary or an already-filled value needs no second owner, and any
    /// other root needs a fill exactly when it owns storage to release — a
    /// duplicable root (such as a struct of scalars) owns nothing.
    fn arm_needs_fill(&self, value: &Value) -> bool {
        if self.projects_from_place(value) {
            return false;
        }
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.arm_needs_fill(base)
            }
            ValueKind::Conditional { .. } => self.conditional_needs_arm_fill(value),
            ValueKind::Temp(_) | ValueKind::Materialize { .. } => false,
            _ => !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty),
        }
    }

    /// True when a conditional has an arm that projects out of an ownerless
    /// root.
    ///
    /// The arm's value is a selected member or element, so binding the arm
    /// value alone would copy the selected part and leave the root's other
    /// owning fields unowned. Such an arm binds its root instead.
    pub(super) fn conditional_has_ownerless_projection_arm(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.arm_has_ownerless_projection(then_value)
                    || self.arm_has_ownerless_projection(else_value)
            }
            _ => false,
        }
    }

    /// True when one conditional arm projects out of an ownerless root.
    fn arm_has_ownerless_projection(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                !self.projects_from_place(value)
            }
            ValueKind::Conditional { .. } => self.conditional_has_ownerless_projection_arm(value),
            _ => false,
        }
    }

    /// True when a literal read through a projection has no C initializer form.
    ///
    /// A fixed-array field must be a brace list, and a nested row must be one
    /// too: a call writes through its hidden fixed-array destination, and a
    /// conditional or a projection has no array value. A view-array field
    /// whose elements only need the binding store is left to the eager view
    /// machinery, so its existing adoption is unchanged.
    fn literal_read_needs_stores(&self, value: &Value) -> bool {
        if let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        {
            // Any arm that needs the store form selects it for the whole
            // conditional, including a mixed place/literal arm.
            return self.literal_read_needs_stores(then_value)
                || self.literal_read_needs_stores(else_value);
        }
        let ValueKind::StructLit { fields, .. } = &value.kind else {
            return false;
        };
        fields
            .iter()
            .any(|(_, field)| self.literal_field_read_needs_stores(field))
    }

    /// True when one field of a read literal has no C initializer form.
    fn literal_field_read_needs_stores(&self, field: &Value) -> bool {
        if field.ty.is_fixed_array() {
            let ValueKind::ArrayLit { elements, fill } = &field.kind else {
                return true;
            };
            let element_ty = field.ty.iterated_element();
            let needs = |inner: &Value| {
                self.array_element_read_needs_stores(inner, &element_ty)
            };
            return elements.iter().any(needs) || fill.as_deref().is_some_and(needs);
        }
        self.literal_read_needs_stores(field)
    }

    /// True when one array element has no C initializer form.
    fn array_element_read_needs_stores(&self, element: &Value, element_ty: &Ty) -> bool {
        if element_ty.is_fixed_array() {
            return !matches!(element.kind, ValueKind::ArrayLit { .. })
                || self.array_literal_read_needs_stores(element);
        }
        self.literal_read_needs_stores(element)
    }

    /// True when a nested array literal has a row no brace list can spell.
    fn array_literal_read_needs_stores(&self, value: &Value) -> bool {
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return false;
        };
        let element_ty = value.ty.iterated_element();
        let needs =
            |inner: &Value| self.array_element_read_needs_stores(inner, &element_ty);
        elements.iter().any(needs) || fill.as_deref().is_some_and(needs)
    }

    /// True when a literal holds a field only a store can fill.
    ///
    /// A fixed array has no C initializer form unless the field is itself a
    /// brace list: a conditional, a call that writes through the hidden
    /// fixed-array destination, and a projection of storage with no C lvalue
    /// each need a statement. A view-array field additionally needs the
    /// element-wise store when an element reads fresh storage, because a brace
    /// list would carry the owned source where the view belongs and the fresh
    /// root would have no owner. A nested literal recurses, so a literal inside
    /// an array element or a nested struct counts too.
    pub(super) fn literal_fields_need_stores(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::StructLit { name, fields } => {
                // A C compound literal evaluates its entries in declaration
                // order; a source order that differs needs the statement
                // store so the side-effecting fields keep their written order.
                if self.struct_literal_order_differs(name, fields) {
                    return true;
                }
                fields
                    .iter()
                    .any(|(_, field)| self.literal_field_needs_stores(field))
            }
            ValueKind::ArrayLit { .. } => self.array_literal_needs_stores(value),
            _ => false,
        }
    }

    /// True when a literal writes its fields in a non-declaration order.
    ///
    /// Only the written fields are compared; an omitted field has no
    /// evaluation, so its declaration position does not matter.
    fn struct_literal_order_differs(&self, name: &str, fields: &[(String, Value)]) -> bool {
        let Some(declared) = self.sema.table.struct_fields(name) else {
            return false;
        };
        let written: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
        let declared_written: Vec<&str> = declared
            .iter()
            .map(|(field, _)| field.as_str())
            .filter(|field| written.contains(field))
            .collect();
        written != declared_written
    }

    /// True when an array literal has an element no C brace list can spell.
    ///
    /// The element position decides the form: a row of a nested array must
    /// itself be a brace list, because C has no array value to place in an
    /// initializer, while a view element widens through the element store and
    /// a scalar or struct element keeps its brace-list form. A fill covers
    /// every remaining element, so it is judged at its own position too.
    fn array_literal_needs_stores(&self, value: &Value) -> bool {
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return false;
        };
        let element_ty = value.ty.iterated_element();
        let needs = |inner: &Value| self.array_element_needs_stores(inner, &element_ty);
        elements.iter().any(needs) || fill.as_deref().is_some_and(needs)
    }

    /// True when one array element has no C initializer form.
    ///
    /// A nested row is valid only as a brace list: a call writes through its
    /// hidden fixed-array destination, and a conditional or a projection has
    /// no array value. A view element takes the existing binding rule, and
    /// every other element keeps the literal's own per-field judgment.
    fn array_element_needs_stores(&self, element: &Value, element_ty: &Ty) -> bool {
        if element_ty.is_fixed_array() {
            return !matches!(element.kind, ValueKind::ArrayLit { .. })
                || self.array_literal_needs_stores(element);
        }
        if is_view_like(element_ty) {
            return self.view_element_needs_binding(element);
        }
        self.literal_fields_need_stores(element)
    }

    /// True when one literal field only a store can fill.
    ///
    /// A view-array field fills element-wise exactly when one of its elements
    /// needs the binding store — an element that widens an owned handle, a
    /// member read that is not already a view, or an owned source. A field
    /// whose elements are complete views keeps the guard machinery's element
    /// route, because the view binder owns its element roots.
    fn literal_field_needs_stores(&self, field: &Value) -> bool {
        if field.ty.is_fixed_array() {
            // A fixed-array value that is not a brace list — a call that
            // writes through the hidden destination, for example — always
            // needs the store.
            if !matches!(field.kind, ValueKind::ArrayLit { .. }) {
                return true;
            }
            return self.array_literal_needs_stores(field);
        }
        // An owned field read through a raw pointer keeps the pointee's
        // storage. A C compound literal copies the pointer value and cannot
        // empty the pointee, so the literal must fill field by field and let
        // the store perform the move.
        if (!self.sema.table.duplicable(&field.ty) || self.maybe_owns(&field.ty))
            && self.value_reads_raw_deref(field)
        {
            return true;
        }
        self.literal_fields_need_stores(field)
    }

    /// True when a value reads storage through a raw dereference.
    ///
    /// The dereference may be wrapped in a member or element projection; only
    /// the root read matters, because the store moves the selected subobject.
    fn value_reads_raw_deref(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Unary {
                op: crate::ast::UnaryOp::Deref,
                ..
            } => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.value_reads_raw_deref(base)
            }
            ValueKind::Cast { value, .. } => self.value_reads_raw_deref(value),
            ValueKind::Materialize { value, .. } => self.value_reads_raw_deref(value),
            _ => false,
        }
    }

    /// True when a view element of a view array has no complete C value of the
    /// view type.
    ///
    /// An element that reads a view slot of a view-typed base is already a
    /// complete view value, and a constant renders as one. Every other member
    /// or element must widen an owned handle through the store, and an owned
    /// source needs the store for the same reason, so both take the
    /// element-wise store form instead of the brace list.
    fn view_element_needs_binding(&self, element: &Value) -> bool {
        if is_view(&element.ty) {
            return match &element.kind {
                ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                    !(is_view(&base.ty) || is_view_like(&base.ty))
                }
                _ => false,
            };
        }
        !self.sema.table.duplicable(&element.ty) || self.maybe_owns(&element.ty)
    }

    /// True when a conditional arm's ownerless projection root still owns
    /// storage the projection does not take.
    ///
    /// Binding a fresh root is only needed to release its un-moved fields. A
    /// root whose only owning field is the projected member releases nothing
    /// once that member moves, so it keeps its inline copy and the call result
    /// stays a single rendered expression. A nested conditional recurses into
    /// its own arms.
    pub(super) fn conditional_projection_root_owns_residual(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.conditional_projection_root_owns_residual(then_value)
                    || self.conditional_projection_root_owns_residual(else_value)
            }
            ValueKind::Member { base, name } => self.member_root_owns_residual(base, name),
            ValueKind::Index { .. } => true,
            _ => false,
        }
    }

    /// True when the base under a member projection owns a field other than
    /// the selected one.
    fn member_root_owns_residual(&self, base: &Value, selected: &str) -> bool {
        match &base.kind {
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                self.conditional_projection_root_owns_residual(base)
            }
            _ => {
                let root_ty = &base.ty;
                if self.sema.table.duplicable(root_ty) {
                    return false;
                }
                let TyKind::Struct(struct_name, args) = &root_ty.kind else {
                    return false;
                };
                let Some(fields) = self.sema.table.struct_fields(struct_name) else {
                    return false;
                };
                let params = self
                    .sema
                    .table
                    .struct_type_params(struct_name)
                    .unwrap_or(&[]);
                fields.iter().any(|(field_name, field_ty)| {
                    field_name != selected
                        && !self.sema.table.duplicable(&crate::types::substitute_instance(
                            field_ty, params, args,
                        ))
                })
            }
        }
    }

    /// Evaluates a conditional lend argument's ownerless arms at its position.
    ///
    /// The condition is evaluated once into a temporary; each ownerless arm
    /// runs inside a branch only its own path reaches, filling a registered
    /// temporary the statement's release frees. Place-rooted arms stay inline
    /// reads, and the argument expression selects between the filled
    /// temporaries and the places — so the argument keeps its position in the
    /// left-to-right evaluation order and every argument ABI sees plain places
    /// and a select of places.
    pub(super) fn hoist_ownerless_conditional_arms(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let cond_ty = condition.ty.clone();
                let cond_id = self.new_temp(cond_ty.clone());
                let cond_place = Place {
                    base: ir::PlaceBase::Temp(cond_id),
                    projections: Vec::new(),
                    ty: cond_ty.clone(),
                };
                self.emit(Statement::Assign {
                    target: cond_place.clone(),
                    value: *condition,
                });
                let cond_value =
                    || Value::new(cond_ty.clone(), ValueKind::Place(cond_place.clone()));
                let then_block = self.new_block();
                let else_block = self.new_block();
                let join = self.new_block();
                self.terminate(Terminator::Branch {
                    condition: cond_value(),
                    on_true: then_block,
                    on_false: else_block,
                    shape: BranchShape::If { join },
                });
                self.switch_to(then_block);
                let then_value = self.hoist_ownerless_arm(*then_value);
                self.terminate(Terminator::Goto(join));
                self.switch_to(else_block);
                let else_value = self.hoist_ownerless_arm(*else_value);
                self.terminate(Terminator::Goto(join));
                self.switch_to(join);
                Value::new(
                    value.ty,
                    ValueKind::Conditional {
                        condition: Box::new(cond_value()),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Evaluates one conditional arm at its own branch position.
    ///
    /// A place-rooted arm stays an inline read; a nested conditional recurses
    /// into its own branch; a projection arm binds its own root, so a selected
    /// member read does not release alone while the root's other fields keep
    /// their storage; every other arm fills a registered temporary whose
    /// release the statement's cleanup runs.
    fn hoist_ownerless_arm(&mut self, value: Value) -> Value {
        if self.projects_from_place(&value) {
            return value;
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.hoist_ownerless_arm(*base);
                return Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                );
            }
            ValueKind::Index { base, index } => {
                let base = self.hoist_ownerless_arm(*base);
                return Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                );
            }
            ValueKind::Conditional { .. } => {
                return self.hoist_ownerless_conditional_arms(value);
            }
            ValueKind::Temp(id) => {
                if !self.has_pending_release(id, &value.ty) {
                    self.register_pending_release(id, &value.ty);
                }
                return value;
            }
            _ => {}
        }
        // A literal's owning field sources were left in place while the
        // conditionally evaluated arm was lowered (a skipped arm must not move
        // them), so binding the literal here moves them on its own path: the
        // literal holds the only reference and its release empties the sources
        // exactly once. A brace-list copy would leave the source and the
        // literal both owning the same storage.
        let value = if matches!(value.kind, ValueKind::StructLit { .. }) {
            self.consume_literal_sources(value)
        } else {
            value
        };
        let ty = self.materialized_ty(&value);
        let filled = self.materialize_value(value);
        if let ValueKind::Temp(id) = filled.kind {
            self.mark_destination_temp(id);
            self.register_pending_release(id, &ty);
        }
        filled
    }

    /// Moves a literal's owning field sources into the literal itself.
    ///
    /// The field sources of a conditionally evaluated literal stay in place
    /// while its arm is lowered, because a skipped arm must not move them.
    /// Binding the literal as an owner must therefore move them first: each
    /// owned source travels through an adopting temporary the field store
    /// empties, so the literal holds the only reference to the moved value.
    /// An aggregate field is traversed first, so a place reached inside a
    /// nested literal or an array element is moved at its own depth.
    fn consume_literal_sources(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::StructLit { name, fields } => {
                let fields = fields
                    .into_iter()
                    .map(|(name, field)| (name, self.consume_aggregate_source(field)))
                    .collect();
                Value::new(value.ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let elements = elements
                    .into_iter()
                    .map(|element| self.consume_aggregate_source(element))
                    .collect();
                Value::new(value.ty, ValueKind::ArrayLit { elements, fill })
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Moves one aggregate field's or element's own place sources.
    ///
    /// A nested aggregate recurses so its own leaves move; every other value
    /// moves through [`Self::consume_place`], which empties a named place and
    /// passes through a value that owns nothing or names no storage.
    fn consume_aggregate_source(&mut self, value: Value) -> Value {
        let value = self.consume_literal_sources(value);
        self.consume_place(value)
    }

    /// True when a value may hand back storage one of its arguments owns.
    ///
    /// A receiver-less call reborrows an owned argument when the callee can
    /// return a lend of it, so the result aliases storage the argument's owner
    /// already releases. The check follows a conditional's arms because either
    /// arm may be the lender; a func-typed field carries no declared lend
    /// parameter and is never consulted.
    fn value_may_lend(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Call {
                callee,
                args,
                receiver,
                ..
            } if receiver.is_none() => self.lowered_lend_source(callee).is_some_and(|index| {
                args.get(index)
                    .is_some_and(|arg| self.owns_drop(&arg.ty) || self.maybe_owns(&arg.ty))
            }),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.value_may_lend(then_value) || self.value_may_lend(else_value),
            _ => false,
        }
    }

    /// Binds an unnamed owned call result so it can be released.
    ///
    /// A call result the callee only borrows is owned by the caller, but an
    /// unnamed temporary has no binding to drop, so it leaks. The value is
    /// bound to a compiler-created local, a generated owner. A `take` argument
    /// is skipped because the callee owns it, and a duplicable or view value
    /// owns nothing to release. A deferred block is skipped: its bindings do
    /// not survive into the function's local list. A speculative loop pass
    /// declares the owner too, so every pass over the body numbers its
    /// bindings alike: a view owner bound after this one (the scoped owner of
    /// the call that reads it) then names the same binding in the loop's
    /// entry state as in the real pass, and its loan reaches a use after the
    /// loop.
    ///
    /// The owner is released at the end of the full expression that made it,
    /// unless that full expression hands a lend onward (see
    /// `statement_owners`). In that case the binding stays in the function body
    /// scope rather than the scope of the statement that produced it: a view
    /// derived from the value (for example a slice or byte view stored in an
    /// outer struct) can outlive the block that produced it, and the body
    /// scope's cleanup outlives every such view. A loop still assigns the one
    /// owner each iteration, and the assignment releases the previous value,
    /// so the wider scope does not accumulate storage.
    pub(super) fn materialize_owned_argument(&mut self, mut value: Value, take: bool) -> Value {
        // A raw-deref read's pointer expression is read again when the
        // pointee is emptied after the call, so an impure pointer is bound
        // once for a `take` argument whose pointee may own. A guarded operand
        // defers that bind to the evaluated path: an eager statement here
        // would run the pointer even when `&&`/`||`/`?:` skips the call.
        if take && self.owning_deref_read(&value.ty) {
            value = self.pin_deref_projection(value, self.defer_move_outs > 0);
        }
        if take {
            // A `take` projection of a mixed conditional moves the selected
            // member out of the chosen arm's root before the call runs: the
            // caller's place is emptied, the fresh arm's root releases only
            // its un-moved fields, and the callee owns the argument exactly
            // once. Every arm fills one shared carrier the post-call move-out
            // empties, so a re-executed statement never frees the transferred
            // value twice. An eagerly evaluated argument fills the carrier
            // through branch statements; a guarded one defers the fill to the
            // path that evaluates it, keeping the short circuit.
            if (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                && !is_view(&value.ty)
                && !value.ty.is_unknown()
                && self.consume_needs_conditional_arms(&value)
            {
                return if self.defer_move_outs == 0 {
                    self.materialize_take_conditional_projection(value)
                } else {
                    self.materialize_guarded_conditional_projection(value, false)
                };
            }
            // A conditional of projections whose arm roots own residual
            // storage binds each fresh root, so the chosen member transfers to
            // the callee while the root releases only its un-moved fields. The
            // same binding covers a duplicable selected member — a fixed-array
            // member included, whose elements copy — so the root releases its
            // remaining fields at the statement end.
            let value = if self.defer_move_outs == 0
                && matches!(value.kind, ValueKind::Conditional { .. })
                && !is_view(&value.ty)
                && !value.ty.is_unknown()
                && self.conditional_projection_root_owns_residual(&value)
                && ((!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                    || self.conditional_needs_arm_fill(&value))
            {
                self.hoist_ownerless_conditional_arms(value)
            } else {
                value
            };
            // The base expression evaluates before the index (`m()[i]` runs
            // `m()` first and it may change the index), so an eager base is
            // filled before the index is pinned. A guarded operand keeps its
            // deferred form and pins the index inside the guard instead. A
            // guarded call root is bound to the deferred guard temporary, which
            // keeps the call on the evaluated path while the take's move-out
            // still empties the selected member.
            let value = if self.defer_move_outs == 0 {
                self.bind_ownerless_projection_root(value)
            } else {
                self.bind_guarded_projection_root(value)
            };
            let value = self.settle_projection_base(value);
            let value = self.materialize_index_chain(value);
            // A `take` argument that reads a projection of a fresh call result
            // has no caller storage to empty: the root is bound to an owned
            // temporary and the projection re-roots there, so the ordinary
            // move-out after the call empties the selected part and the
            // temporary releases the remaining fields. A conditionally
            // evaluated operand is left inline: the root call must run only on
            // the path that evaluates the operand.
            let value = if self.defer_move_outs == 0
                && !self.projects_from_place(&value)
                && matches!(
                    value.kind,
                    ValueKind::Member { .. } | ValueKind::Index { .. }
                )
                && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                && !is_view(&value.ty)
                && !value.ty.is_unknown()
            {
                self.bind_ownerless_projection_root(value)
            } else {
                value
            };
            // A `take` argument must reach the callee with a C place. A value
            // that has none — a fixed-array literal, a fixed-array
            // conditional, a by-value fixed-array call, or a struct literal
            // whose field is a fixed array — is stored into an argument
            // temporary. A guarded operand defers that fill to the evaluated
            // path, so the conditional's calls run only when the operand does.
            if self.value_needs_place(&value) && !value.ty.is_unknown() {
                return self.materialize_take_place(value);
            }
            // A `take` argument transfers ownership to the callee, so an owned
            // conditional must not pass one arm directly: the chosen arm has to
            // move into an argument temporary and the caller's arm be emptied.
            // The temporary is not released by the caller; the callee's
            // parameter cleanup owns the value.
            if matches!(value.kind, ValueKind::Conditional { .. })
                && !value.ty.is_fixed_array()
                && (!self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty))
                && !is_view(&value.ty)
                && !value.ty.is_unknown()
            {
                return self.materialize_take_place(value);
            }
            // An unresolved conditional whose arms project out of owned
            // storage moves the selected member out per instance: the carrier
            // branch copies the chosen member and empties its root once the
            // substituted type owns, and a duplicable instance keeps its copy.
            // The carrier's own type is resolved at the instance from the value
            // that fills it.
            // An unresolved conditional whose arms project out of owned
            // storage moves the selected member out per instance: the carrier
            // branch copies the chosen member and empties its root once the
            // substituted type owns, and a duplicable instance keeps its copy.
            // The carrier's own type is resolved at the instance from the value
            // that fills it. An operand inside a guard defers the carrier fill
            // to the evaluated path, exactly as an owned conditional does.
            if value.ty.is_unknown()
                && matches!(value.kind, ValueKind::Conditional { .. })
                && self.conditional_take_needs_carrier(&value)
            {
                return self.materialize_take_place(value);
            }
            return value;
        }
        // A raw-deref read names the caller's own pointee. A non-owning
        // position only reads it, so no binding is made: the store that would
        // hold the value moves an owned deref read's pointee, and only a
        // `take` parameter owns the argument. The read passes as it stands,
        // and the pointee stays readable after the call. The same rule covers
        // a projection chain rooted at the dereference (`(*alt(p, q)).s`):
        // binding the projection would release storage the callee only read.
        if deref_rooted(&value) {
            return value;
        }
        // An order-pin snapshot of a lent read names a value its place still
        // owns, so a non-owning position passes it as it stands.
        if matches!(
            value.kind,
            ValueKind::Temp(temp)
                | ValueKind::Materialize {
                    temp: Some(temp),
                    ..
                } if self.is_lent_snapshot_temp(temp)
        ) {
            return value;
        }
        // A conditional lend argument may mix a place-rooted arm with an
        // ownerless one. Binding the whole conditional would adopt the chosen
        // arm — the store empties a place the callee only borrows — while
        // leaving it entirely inline leaks the ownerless arm's storage. Each
        // ownerless arm is evaluated under a branch instead: the fill runs
        // only on the path that evaluates that arm, and the statement's
        // registered release frees it there, so the place stays readable and
        // the fresh value releases. A normal argument position evaluates the
        // fills in branches at this statement position, so a later argument's
        // evaluation still follows this one; a genuinely conditionally
        // evaluated operand keeps the expression form, because it has no
        // statement position of its own.
        if matches!(value.kind, ValueKind::Conditional { .. })
            && self.conditional_borrows_place(&value)
            && self.conditional_needs_arm_fill(&value)
            && self.materialize_owned_temporaries
            && !value.ty.is_unknown()
        {
            return if self.defer_move_outs == 0 {
                self.hoist_ownerless_conditional_arms(value)
            } else {
                self.own_ownerless_conditional_arms(value)
            };
        }
        if value.ty.is_closure()
            || (self.sema.table.duplicable(&value.ty)
                && !self.maybe_owns(&value.ty)
                && !self.value_needs_place(&value))
            || is_view(&value.ty)
            || self.projects_from_place(&value)
            || self.projects_from_conditional_borrow(&value)
            || !self.materialize_owned_temporaries
            || value.ty.is_unknown()
        {
            return value;
        }
        // A lend argument that projects one member out of a fresh owning root
        // binds the root, not the selected member: the member stays in the root
        // while the call reads it, and the root's cleanup releases the sibling
        // fields after the call. A `take` argument keeps its root-and-move-out
        // path above.
        if !take
            && !self.projects_from_place(&value)
            && matches!(&value.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
            && self.conditional_projection_root_owns_residual(&value)
            && self.materialize_owned_temporaries
        {
            if self.in_loop_condition {
                // A loop condition re-evaluates every iteration. Its root is a
                // per-evaluation materialization with a pending release, not a
                // block owner that would only release after the loop.
                return self.bind_loop_condition_projection_root(value);
            }
            if self.defer_move_outs == 0 {
                // A lend argument's backing only has to outlive the call. The
                // scoped binder declares the root in the current block, so a
                // loop body releases each iteration's root instead of
                // overwriting one function-body local and leaking every earlier
                // value.
                return self.bind_view_projection_root(value);
            }
        }
        // A projection over a fresh root inside a conditionally evaluated
        // operand binds its root through the deferred materialization: the
        // root's call runs only where the operand is evaluated, the projected
        // value stays a read, and the statement's release frees the root's
        // remaining fields. A projection that already roots in storage keeps
        // its spelling.
        if self.defer_move_outs > 0
            && !self.projects_from_place(&value)
            && matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
        {
            return self.bind_guarded_projection_root(value);
        }
        // A guarded view-carrying aggregate argument keeps its fill and each
        // view-like position's call on the evaluated path: a named temporary
        // assigned here would run them on the path the guard skips. Each
        // ownerless root binds through the deferred materialization, so the
        // statement's release frees the backing on the path that evaluated it.
        if self.defer_move_outs > 0
            && self.may_carry_view(&value.ty)
            && matches!(
                value.kind,
                ValueKind::ArrayLit { .. } | ValueKind::StructLit { .. }
            )
        {
            let value = self.adopt_guarded_view_backings(value);
            let ty = self.materialized_ty(&value);
            let temp = self.new_temp(ty.clone());
            self.mark_destination_temp(temp);
            self.register_pending_release(temp, &ty);
            return Value::new(
                ty,
                ValueKind::Materialize {
                    temp: Some(temp),
                    destination: None,
                    value: Box::new(value),
                    move_outs: Vec::new(),
                    value_move_outs: Vec::new(),
                    adopting: false,
                },
            );
        }
        // An argument inside a conditionally evaluated operand fills its
        // carrier only on the path that evaluates the call: an eager binding
        // statement here would run the argument's calls even when `&&`/`||`
        // short-circuits. The carrier stays the named binding a re-executed
        // guard re-fills — its scope releases the last value and each
        // evaluated fill releases the previous one — while the fill itself
        // travels on the deferred materialization the guard emitter runs where
        // the operand stands.
        if self.defer_move_outs > 0 {
            let value = self.materialize_deferred_conditional_arms(value);
            let ty = self.materialized_ty(&value);
            let name = format!("__cl_owned{}", self.next_owned_temp);
            self.next_owned_temp += 1;
            let id = self.declare_generated_local(&name, ty.clone(), self.current_span);
            self.move_binding_to_body_scope(id);
            self.set_place(
                id,
                PlaceState {
                    initialized: true,
                    ..PlaceState::default()
                },
            );
            self.bindings[id].used = true;
            let place = self.binding_place(id);
            return Value::new(
                ty,
                ValueKind::Materialize {
                    temp: None,
                    destination: Some(place),
                    value: Box::new(value),
                    move_outs: Vec::new(),
                    value_move_outs: Vec::new(),
                    adopting: false,
                },
            );
        }
        // A conditional that can select the null literal keeps its nullness in
        // the owner's type, exactly as the view store's owner does: the
        // destination's widening then guards the view construction instead of
        // building a view over the null handle.
        let mut value = value;
        if value.selects_null() {
            value.ty.nullable = true;
        }
        let name = format!("__cl_owned{}", self.next_owned_temp);
        self.next_owned_temp += 1;
        let decl_ty = self.materialized_ty(&value);
        let id = self.declare_generated_local(&name, decl_ty, self.current_span);
        self.move_binding_to_body_scope(id);
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        self.bindings[id].used = true;
        let place = self.binding_place(id);
        // The argument value's view positions read storage owned by another
        // generated binding (`mk().v` inside the array names `mk()`'s owner).
        // Record those owners on this carrier before the value moves into the
        // assignment, so a view later returned through the call names the leaf
        // owner rather than stopping at the carrier.
        let owners = if self.may_carry_view(&value.ty) {
            self.carried_view_owners(&value, false)
        } else {
            BTreeSet::new()
        };
        self.emit(Statement::Assign {
            target: place.clone(),
            value,
        });
        let mut loans = BTreeSet::new();
        for owner in owners {
            if let Some(loan) = self.record_view_loan(owner, LoanKind::Shared, self.current_span) {
                loans.insert(loan);
            }
        }
        if !loans.is_empty() {
            self.replace_element_loans(id, &[], loans);
        }
        Value::new(place.ty.clone(), ValueKind::Place(place))
    }

    /// Binds an owned view backing to a local in the declaring scope.
    ///
    /// The storage must outlive the view binding that reads it and no longer:
    /// the local stays in the current scope instead of moving to the function
    /// body, so the scope's cleanup releases the backing after the binding's
    /// last use and the liveness pass rejects a view that escapes the scope
    /// (`E10030`), exactly as it rejects an escaped view of a named local.
    ///
    /// The binding is declared even in a speculative pass that reports no
    /// diagnostics, as an argument owner is: the view's owner and provenance
    /// must be the same in every pass over the body, or the loan a loop's
    /// entry state carries would name a different owner than the real pass
    /// creates. A body retained for a deferred registration and
    /// an unknown type are returned unchanged.
    pub(super) fn materialize_scoped_owner(&mut self, value: Value) -> Value {
        if self.projects_from_place(&value)
            || !self.materialize_owned_temporaries
            || value.ty.is_unknown()
        {
            return value;
        }
        let name = format!("__cl_owned{}", self.next_owned_temp);
        self.next_owned_temp += 1;
        let decl_ty = self.materialized_ty(&value);
        let id = self.declare_generated_local(&name, decl_ty, self.current_span);
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        self.bindings[id].used = true;
        let place = self.binding_place(id);
        self.emit(Statement::Assign {
            target: place.clone(),
            value,
        });
        Value::new(place.ty.clone(), ValueKind::Place(place))
    }

    /// Moves a just-declared generated local into the function body scope.
    ///
    /// The binding is removed from the innermost scope's drop order and
    /// recorded in the body scope instead, so its cleanup runs at the end of
    /// the function rather than at the end of the block that declared it. The
    /// body scope is the first scope and has depth one; a binding already
    /// declared there is left alone. The generated binding has no name-map
    /// entry to move: it is referenced by id only.
    fn move_binding_to_body_scope(&mut self, id: usize) {
        // A defer body's owner keeps the block's own cleanup: the deferred
        // copy runs from every cleanup edge, so a body-scope release would run
        // once for the whole program instead of once per execution.
        if self.defer_body {
            return;
        }
        // A loop iteration replaces the owner on the next pass, and a
        // deferred block's replay on an exit edge releases it with the block,
        // so only an owner made outside both lives until the function returns.
        let in_loop = self.scopes.iter().any(|scope| scope.in_loop);
        self.bindings[id].kept_owner = !in_loop && self.active_defer_checks.is_empty();
        if self.scopes.len() <= 1 {
            return;
        }
        let innermost = self.scopes.len() - 1;
        if let Some(scope) = self.scopes.get_mut(innermost) {
            scope.order.retain(|entry| *entry != id);
        }
        self.bindings[id].scope = 1;
        if let Some(scope) = self.scopes.get_mut(0) {
            scope.order.push(id);
        }
        let (owner, body) = (
            ir::origins::Owner::Binding(self.bindings[id].ir_name.clone()),
            self.scopes.first().map(|scope| scope.id).unwrap_or(0),
        );
        self.record_lifetime(owner, ir::origins::Lifetime::Scope(body));
    }
}


/// True when a type mentions a generic type parameter anywhere.
///
/// Such a type has no C spelling until its instantiation substitutes the
/// parameter, so it cannot be declared as a temporary in the uninstantiated
/// body that produced it.
pub(super) fn mentions_type_param(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Param(_) => true,
        TyKind::Raw(inner) => mentions_type_param(inner),
        TyKind::Array { element, .. } => mentions_type_param(element),
        TyKind::Box(inner) => mentions_type_param(inner),
        TyKind::Struct(_, args) => args.iter().any(mentions_type_param),
        TyKind::Func(signature) => {
            signature
                .params
                .iter()
                .any(|param| mentions_type_param(&param.ty))
                || mentions_type_param(&signature.returns)
        }
        TyKind::Closure(closure) => {
            closure.params.iter().any(mentions_type_param)
                || mentions_type_param(&closure.returns)
        }
        _ => false,
    }
}

/// One projection segment between a consumed value and its conditional root.
///
/// The steps are recorded from the source's outermost segment inward, together
/// with the type each segment selects, so an arm can rebuild the same chain
/// over its own value without consulting the type table again.
enum ConditionalProjectionStep {
    /// A field selection and the selected field's type.
    Field { name: String, ty: Ty },
    /// An element selection with its index value and element type.
    Index { index: Value, ty: Ty },
}

/// Rebuilds a value by applying projection steps from the innermost outward.
///
/// The steps were recorded outermost first, so applying them in reverse order
/// reconstructs the source's own chain shape over the given value.
fn apply_conditional_steps(mut value: Value, steps: &[ConditionalProjectionStep]) -> Value {
    for step in steps.iter().rev() {
        value = match step {
            ConditionalProjectionStep::Field { name, ty } => Value::new(
                ty.clone(),
                ValueKind::Member {
                    base: Box::new(value),
                    name: name.clone(),
                },
            ),
            ConditionalProjectionStep::Index { index, ty } => Value::new(
                ty.clone(),
                ValueKind::Index {
                    base: Box::new(value),
                    index: Box::new(index.clone()),
                },
            ),
        };
    }
    value
}

/// Rebuilds a value by applying projection steps to every conditional level.
///
/// A nested conditional arm carries the same chain as its siblings, and the
/// steps must reach each inner leaf: wrapping the whole inner conditional in
/// one projection yields a chain the emitter can only copy, so the chosen
/// inner arm would keep its member and release it again. Distributing the
/// steps into each inner arm keeps every level's projection a movable leaf,
/// so each arm empties the member it moves out exactly once.
fn apply_conditional_steps_deep(value: Value, steps: &[ConditionalProjectionStep]) -> Value {
    match value.kind {
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            let then_value = apply_conditional_steps_deep(*then_value, steps);
            let else_value = apply_conditional_steps_deep(*else_value, steps);
            Value::new(
                value.ty,
                ValueKind::Conditional {
                    condition,
                    then_value: Box::new(then_value),
                    else_value: Box::new(else_value),
                },
            )
        }
        other => apply_conditional_steps(Value::new(value.ty, other), steps),
    }
}

/// True when an expression contains an update of a place.
///
/// A lambda body is a function of its own, so an update inside it belongs to
/// that body's statements and is not counted here.
pub(super) fn contains_update(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Unary { op, operand } => op.is_update() || contains_update(operand),
        ExprKind::Index { base, index } => contains_update(base) || contains_update(index),
        ExprKind::Member { base, .. } => contains_update(base),
        ExprKind::Binary { left, right, .. } => contains_update(left) || contains_update(right),
        ExprKind::Assign { target, value, .. } => contains_update(target) || contains_update(value),
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => contains_update(condition) || contains_update(then_value) || contains_update(else_value),
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => contains_update(value),
        ExprKind::Unsafe(inner) => contains_update(inner),
        ExprKind::Call { callee, args, .. } => {
            contains_update(callee) || args.iter().any(|arg| contains_update(&arg.value))
        }
        ExprKind::StructLiteral { fields, .. } => {
            fields.iter().any(|field| contains_update(&field.value))
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().any(contains_update) || fill.as_deref().is_some_and(contains_update)
        }
        ExprKind::IntrinsicCall { args, .. } => args.iter().any(|arg| match arg {
            crate::ast::IntrinsicArg::Expr(inner) => contains_update(inner),
            crate::ast::IntrinsicArg::Type(_) => false,
        }),
        ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
            crate::ast::TemplatePiece::Placeholder(inner) => contains_update(inner),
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

/// True when evaluating an expression contains a template placeholder.
///
/// A template placeholder can emit a statement at its source position (the
/// string-like copy), so a literal field or element after it must not be
/// evaluated earlier by a hoisted statement. The literal lowering pins every
/// earlier operand when this predicate holds.
fn contains_template_placeholder(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Template(pieces) => pieces
            .iter()
            .any(|piece| matches!(piece, crate::ast::TemplatePiece::Placeholder(_))),
        ExprKind::Unary { operand, .. } => contains_template_placeholder(operand),
        ExprKind::Index { base, index } => {
            contains_template_placeholder(base) || contains_template_placeholder(index)
        }
        ExprKind::Member { base, .. } => contains_template_placeholder(base),
        ExprKind::Binary { left, right, .. } => {
            contains_template_placeholder(left) || contains_template_placeholder(right)
        }
        ExprKind::Assign { target, value, .. } => {
            contains_template_placeholder(target) || contains_template_placeholder(value)
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            contains_template_placeholder(condition)
                || contains_template_placeholder(then_value)
                || contains_template_placeholder(else_value)
        }
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
            contains_template_placeholder(value)
        }
        ExprKind::Unsafe(inner) => contains_template_placeholder(inner),
        ExprKind::Call { callee, args, .. } => {
            contains_template_placeholder(callee)
                || args
                    .iter()
                    .any(|arg| contains_template_placeholder(&arg.value))
        }
        ExprKind::StructLiteral { fields, .. } => fields
            .iter()
            .any(|field| contains_template_placeholder(&field.value)),
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().any(contains_template_placeholder)
                || fill.as_deref().is_some_and(contains_template_placeholder)
        }
        ExprKind::IntrinsicCall { args, .. } => args.iter().any(|arg| match arg {
            crate::ast::IntrinsicArg::Expr(inner) => contains_template_placeholder(inner),
            crate::ast::IntrinsicArg::Type(_) => false,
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

/// True when a conditional arm's field and element chain, or a nested
/// conditional's arm, reads an element at a run-time index.
fn arm_reads_run_time_index(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Member { base, .. } => arm_reads_run_time_index(base),
        ValueKind::Index { base, index } => !matches!(index.kind, ValueKind::Int(_)) || arm_reads_run_time_index(base),
        ValueKind::Conditional { then_value, else_value, .. } => {
            arm_reads_run_time_index(then_value) || arm_reads_run_time_index(else_value)
        }
        _ => false,
    }
}

/// True when evaluating a value has no side effect and may be rendered twice.
///
/// A call, an intrinsic, or a template can allocate, read, or write, so it is
/// not safe to re-evaluate; every other shape is a read of a place or a pure
/// operator over pure operands. A discarded expression statement with a pure
/// value has nothing to run and lowers to nothing.
pub(super) fn is_pure_value(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Call { .. }
        | ValueKind::Intrinsic { .. }
        | ValueKind::Template(_)
        | ValueKind::ClosureCall { .. }
        | ValueKind::Materialize { .. } => false,
        ValueKind::Closure { captures, .. } => captures.iter().all(is_pure_value),
        ValueKind::Unary { op, operand } => !op.is_update() && is_pure_value(operand),
        ValueKind::Binary { left, right, .. } => is_pure_value(left) && is_pure_value(right),
        ValueKind::Cast { value: inner, .. } => is_pure_value(inner),
        // The carried effects must be materialized once, so the value is not
        // pure even when both parts are.
        ValueKind::DiscardThen { effects, value } => {
            is_pure_value(effects) && is_pure_value(value)
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            is_pure_value(condition) && is_pure_value(then_value) && is_pure_value(else_value)
        }
        ValueKind::Member { base, .. } => is_pure_value(base),
        ValueKind::Index { base, index } => is_pure_value(base) && is_pure_value(index),
        ValueKind::StructLit { fields, .. } => {
            fields.iter().all(|(_, field)| is_pure_value(field))
        }
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().all(is_pure_value) && fill.as_deref().map_or(true, is_pure_value)
        }
        _ => true,
    }
}

/// The outermost extent of a fixed array, when the type is one.
///
/// A fixed array's length is a compile-time constant, so `len` of one needs no
/// value: nothing is bound and the base reads no storage.
pub(super) fn fixed_array_extent(ty: &Ty) -> Option<usize> {
    match &ty.kind {
        TyKind::Array { extents, .. } if extents.iter().all(Option::is_some) => {
            extents.first().and_then(|size| *size)
        }
        _ => None,
    }
}

/// True when an initializer is a value-stable constant form.
///
/// `sizeof`/`offsetof` fold through the type table's layout, while the emitted
/// C evaluates the host or target C layout. A const read cannot be folded to
/// one value that is correct on both profiles, so any intrinsic call (and any
/// const chain that reaches one) is excluded. Calls, lambdas, templates, and
/// aggregate literals are not scalar constant forms and are excluded too.
///
/// The initializer's own form is checked here; each constant it names is
/// judged by [`const_is_stable`], whose answer is memoized for the whole
/// compilation.
fn value_initializer_is_stable(
    expr: &Expr,
    checker: &FunctionChecker<'_, '_>,
    program: &ProgramInfo<'_>,
    loaded: &Loaded,
    module: &crate::load::Module,
) -> bool {
    let mut named = Vec::new();
    initializer_is_locally_stable(expr, checker, loaded, module, &mut named)
        && named
            .into_iter()
            .all(|id| const_is_stable(id, checker, program, loaded))
}

/// Checks an initializer's own form without following the constants it
/// names, collecting each of them into `named`.
///
/// A name that resolves to no module binding makes the form unstable.
fn initializer_is_locally_stable(
    expr: &Expr,
    checker: &FunctionChecker<'_, '_>,
    loaded: &Loaded,
    module: &crate::load::Module,
    named: &mut Vec<ir::GlobalId>,
) -> bool {
    if matches!(
        checker.ty(expr).kind,
        TyKind::Scalar(ScalarType::F32 | ScalarType::F64)
    ) {
        return false;
    }
    let local = |expr: &Expr, named: &mut Vec<ir::GlobalId>| {
        initializer_is_locally_stable(expr, checker, loaded, module, named)
    };
    match &expr.kind {
        ExprKind::Int(_, _)
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Bool(_) => true,
        ExprKind::Name(name) => match crate::init_graph::resolve_name_global(loaded, module, name) {
            Some(global) => {
                named.push(ir::GlobalId::new(global.module, global.name));
                true
            }
            None => false,
        },
        ExprKind::Qualified(name) => match crate::init_graph::resolve_global(loaded, module, name) {
            Some(global) => {
                named.push(ir::GlobalId::new(global.module, global.name));
                true
            }
            None => false,
        },
        ExprKind::Unary { op, operand } => {
            !op.is_update() && wide_integer_operand(checker, operand) && local(operand, named)
        }
        ExprKind::Binary { left, right, .. } => {
            // A narrow operation promotes to `int` in C, while the typed
            // folder wraps at the operand width. A const initializer that
            // uses a narrow operation would fold to a value its own storage
            // does not hold, so keep it as a place.
            wide_integer_operand(checker, left)
                && wide_integer_operand(checker, right)
                && local(left, named)
                && local(right, named)
        }
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => local(value, named),
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => local(condition, named) && local(then_value, named) && local(else_value, named),
        ExprKind::Unsafe(inner) => local(inner, named),
        _ => false,
    }
}

/// True when the constant `root` reads a value-stable form: its own entry and
/// initializer, and those of every constant it reaches, are stable.
///
/// The constants `root` reaches are collected with an explicit stack, and an
/// unstable one makes every constant that reaches it unstable, so a long chain
/// costs no compiler stack. A constant met again on a cycle adds nothing, as
/// before. Every answer is recorded in the compilation's constant results, so
/// each constant is judged once however many reads name it.
fn const_is_stable(
    root: ir::GlobalId,
    checker: &FunctionChecker<'_, '_>,
    program: &ProgramInfo<'_>,
    loaded: &Loaded,
) -> bool {
    let results = &checker.sema.const_results;
    if let Some(stable) = results.stable(&root) {
        return stable;
    }
    let mut entries: BTreeMap<ir::GlobalId, (bool, Vec<ir::GlobalId>)> = BTreeMap::new();
    let mut pending = vec![root.clone()];
    while let Some(id) = pending.pop() {
        if entries.contains_key(&id) {
            continue;
        }
        let entry = match results.stable(&id) {
            Some(stable) => (stable, Vec::new()),
            None => const_entry_is_stable(&id, checker, program, loaded),
        };
        pending.extend(entry.1.iter().filter(|next| !entries.contains_key(*next)).cloned());
        entries.insert(id, entry);
    }
    let mut readers: BTreeMap<&ir::GlobalId, Vec<&ir::GlobalId>> = BTreeMap::new();
    for (id, (_, named)) in &entries {
        for target in named {
            readers.entry(target).or_default().push(id);
        }
    }
    let mut unstable: BTreeSet<&ir::GlobalId> = BTreeSet::new();
    let mut spreading: Vec<&ir::GlobalId> = entries
        .iter()
        .filter(|(_, (stable, _))| !*stable)
        .map(|(id, _)| id)
        .collect();
    while let Some(id) = spreading.pop() {
        if !unstable.insert(id) {
            continue;
        }
        spreading.extend(readers.get(id).into_iter().flatten().copied());
    }
    for id in entries.keys() {
        results.record_stable(id.clone(), !unstable.contains(id));
    }
    !unstable.contains(&root)
}

/// Judges one constant without following the constants it names: whether
/// its own entry and initializer form are stable, and which constants the
/// initializer names.
///
/// A constant whose address the program takes, and a float constant, are
/// unstable; a binding that is not a constant, or has no initializer, adds
/// nothing to judge.
fn const_entry_is_stable(
    id: &ir::GlobalId,
    checker: &FunctionChecker<'_, '_>,
    program: &ProgramInfo<'_>,
    loaded: &Loaded,
) -> (bool, Vec<ir::GlobalId>) {
    if program.address_taken_consts.contains(id) {
        return (false, Vec::new());
    }
    let Some(info) = program.globals.get(id) else {
        return (true, Vec::new());
    };
    if !info.is_const {
        return (true, Vec::new());
    }
    if matches!(
        info.ty.kind,
        TyKind::Scalar(ScalarType::F32 | ScalarType::F64)
    ) {
        return (false, Vec::new());
    }
    let (Some(initializer), Some(module)) = (info.const_init, loaded.modules.get(&id.module)) else {
        return (true, Vec::new());
    };
    let mut named = Vec::new();
    let stable = initializer_is_locally_stable(initializer, checker, loaded, module, &mut named);
    (stable, named)
}

/// True when an operand's integer type is at least 32 bits wide.
///
/// A narrow operation is promoted to `int` in C but wrapped at the operand
/// width by the typed folder. Folding such an initializer would disagree with
/// the storage value, so the read stays a place.
fn wide_integer_operand(checker: &FunctionChecker<'_, '_>, expr: &Expr) -> bool {
    crate::types::integer_scalar(&checker.ty(expr))
        .is_some_and(|scalar| crate::types::scalar_bits(scalar) >= 32)
}

/// True when a conditional's two arms are each a place, or a member chain
/// over a place, with no run-time index, dereference or nested conditional
/// to settle.
fn selects_plain_places(value: &Value) -> bool {
    fn plain(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => place.projections.iter().all(|projection| matches!(projection, ir::Projection::Field(_))),
            ValueKind::Member { base, .. } => plain(base),
            _ => false,
        }
    }
    match &value.kind {
        ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } => plain(then_value) && plain(else_value),
        _ => false,
    }
}
