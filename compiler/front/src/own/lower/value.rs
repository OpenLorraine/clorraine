//! Expression lowering entry, casts, box allocation, global const folding and projection roots.

use super::*;
use super::stability::{contains_template_placeholder, contains_update, fixed_array_extent, value_initializer_is_stable};

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Lowers a call the checker resolved as an enum or handle conversion.
    ///
    /// The checker records the exact call nodes it typed as a cast after
    /// applying its value-shadow rule, so a local, module function, global, or
    /// import with the same written name keeps the call path. The argument
    /// takes the same float-guard materialization a scalar cast uses, so a
    /// later `E11212` check reads a stored operand once.
    pub(super) fn lower_type_name_cast(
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
        let inner = if super::checks::cast_may_need_float_check(ty, &inner_ty) {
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
    pub(super) fn lower_box_alloc(&self, callee: &Expr, ty: &Ty) -> Option<ValueKind> {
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
        Some(ValueKind::Call {
            callee: "$cl_box_alloc__".to_owned(),
            type_args: vec![(**element).clone()],
            args: Vec::new(),
            receiver: None,
        })
    }

    /// Lowers an indexed read, keeping its guard and access operands aligned.
    ///
    /// The helper keeps this arm's temporaries out of `lower_value`'s own stack
    /// frame so deeply nested calls keep the bounded-stack margin.
    #[inline(never)]
    fn lower_index_value(&mut self, base: &'a Expr, index: &'a Expr, ty: &mut Ty) -> ValueKind {
        // The guard and the access both read these operands. A
        // side-effecting operand (a call such as `a[next()]`) is
        // stored once so the guard and the access inspect the same
        // value instead of re-running the call.
        // A conditional base is materialized into a temporary by the
        // read path, and that store moves the chosen owned arm.
        self.mark_read_conditional_move(base);
        let fixed_array_base = matches!(
            &self.ty(base).kind,
            TyKind::Array { extents, .. } if extents.iter().all(Option::is_some)
        );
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
            if matches!(base.kind, ValueKind::Call { .. })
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
        let mut base = base;
        let index = self.materialize_guard_operand(index);
        base = if fixed_array_base {
            base
        } else {
            self.settle_projection_base(base)
        };
        let index = self.settle_projection_base(index);
        let index = if self.defer_move_outs == 0 && !self.in_loop_condition {
            self.purify_check_operand(index)
        } else {
            index
        };
        if self.defer_move_outs == 0 && !self.in_loop_condition {
            // A fixed-array row base contributes only its type to the
            // bounds condition; a nested index base is represented by
            // a pure place-shaped placeholder while the actual index
            // value keeps the real base expression. A deferred fill on
            // any base settles before the check, and a non-fixed base
            // keeps its place-chain form for type resolution while the
            // check reads a pure place copy (a nested index base has no
            // C expression form in a planned condition until its own
            // check has run).
            let mut check_base = if fixed_array_base {
                if pending_marker_id(&base).is_some() {
                    let settled = self.settle_deferred_value(base.clone());
                    if Self::is_check_pure_value(&settled) {
                        base = settled;
                        base.clone()
                    } else {
                        self.materialize_pure_operand(settled)
                    }
                } else if matches!(
                    base.kind,
                    ValueKind::Place(_)
                        | ValueKind::Temp(_)
                        | ValueKind::Int(_)
                        | ValueKind::Float(_)
                        | ValueKind::Char(_)
                        | ValueKind::Bool(_)
                        | ValueKind::Null
                        | ValueKind::Str(_)
                        | ValueKind::Path(_)
                ) {
                    base.clone()
                } else {
                    Value::new(base.ty.clone(), ValueKind::Aggregate)
                }
            } else if Self::is_check_pure_value(&base) {
                base.clone()
            } else if let Some(place) = self.value_place(&base) {
                Value::new(base.ty.clone(), ValueKind::Place(place))
            } else {
                self.purify_check_operand(base.clone())
            };
            if !Self::is_check_pure_value(&check_base) {
                let settled = self.materialize_pure_operand(check_base);
                check_base = settled;
            }
            self.emit(Statement::Check {
                code: crate::ir::CheckCode::Bounds,
                operands: crate::ir::CheckOperands::Bounds {
                    base: check_base,
                    index: index.clone(),
                },
            });
        }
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
                *ty = element;
            }
        }
        ValueKind::Index {
            base: Box::new(base),
            index: Box::new(index),
        }
    }

    /// Lowers an expression to a typed IR value.
    ///
    /// Every value records the type the type stage computed for its expression,
    /// and a form the checker does not need to name explicitly becomes a fresh
    /// temporary whose type joins the function's temporary list.
    pub(in crate::own) fn lower_value(&mut self, expr: &'a Expr) -> Value {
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
            ExprKind::Index { base, index } => self.lower_index_value(base, index, &mut ty),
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
                    let eager_call = self.defer_move_outs == 0
                        && (!self.in_loop_condition || self.loop_condition_statements);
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
                            let value = self.materialize_owned_argument(value, false);
                            if eager_call {
                                self.settle_argument_effect(value)
                            } else {
                                value
                            }
                        })
                        .collect();
                    ty = self.ty(expr);
                    let mut closure_args = Vec::with_capacity(values.len() + 1);
                    closure_args.push(callable);
                    closure_args.extend(values);
                    ValueKind::Call {
                        callee: "$cl_closure_call__".to_owned(),
                        type_args: Vec::new(),
                        args: closure_args,
                        receiver: None,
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
                    let builtin_text = self.is_builtin_text_call(callee);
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
                    let kind = if builtin_text {
                        let value = call.args.into_iter().next().unwrap_or_else(|| {
                            Value::new(Ty::unknown(), ValueKind::Aggregate)
                        });
                        ValueKind::Call {
                            callee: "$cl_text__".to_owned(),
                            type_args: Vec::new(),
                            args: vec![value],
                            receiver: None,
                        }
                    } else {
                        ValueKind::Call {
                            callee: call.name,
                            type_args: call.type_args,
                            args: call.args,
                            receiver: call.receiver.map(Box::new),
                        }
                    };
                    let value_move_outs: Vec<Value> = value_move_outs
                        .into_iter()
                        .map(|value| self.materialized_move_out_reference(value))
                        .collect();
                    if move_outs.is_empty() && value_move_outs.is_empty() {
                        kind
                    } else if self.defer_move_outs > 0 {
                        // The operand is evaluated only on its conditional
                        // path, so the consumed places must not be emptied
                        // now: the move-outs travel on the deferred fill and
                        // settlement runs them after the call, on the
                        // evaluated path only. The temporary joins the
                        // statement's release set, so a path that discards the
                        // value releases it exactly once; an adopting
                        // destination moves the value out and empties the
                        // temporary, which makes that release a no-op.
                        let temp = self.new_temp(ty.clone());
                        self.register_pending_release(temp, &ty);
                        let value = Value::new(ty.clone(), kind);
                        return self.defer_temp_fill(
                            ty,
                            temp,
                            value,
                            move_outs,
                            value_move_outs,
                            false,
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
                            let value = self.settle_deferred_value(value);
                            self.emit(Statement::MoveOutValue { value });
                        }
                        return temp;
                    }
                }
            }
            // An integer, float or generic-type update lowers through the
            // statement path; a generic body's update has a type parameter's
            // type and the emitter picks the concrete instance's arithmetic.
            ExprKind::Unary { op, operand }
                if op.is_update() && (ty.is_numeric() || ty.is_param()) =>
            {
                return self.lower_update_value(*op, operand, ty);
            }
            ExprKind::Unary { op, operand } => {
                let operand = self.lower_value(operand);
                let operand = self.settle_scalar_child(operand);
                ValueKind::Unary {
                    op: *op,
                    operand: Box::new(operand),
                }
            }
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
                let null_right = matches!(op, BinaryOp::Eq | BinaryOp::Ne)
                    && matches!(right.kind, ExprKind::Null);
                let null_left = matches!(op, BinaryOp::Eq | BinaryOp::Ne)
                    && matches!(left.kind, ExprKind::Null);
                let left_effect_before_check = self.defer_move_outs == 0
                    && !self.in_loop_condition
                    && !matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr)
                    && crate::own::initializer_lowering::expr_has_runtime_check(right)
                    && crate::own::initializer_lowering::expr_may_have_effect(left);
                // A division guard re-reads both operands, so a
                // side-effecting one is stored once and the guard and the
                // operation share it.
                let left = self.lower_value(left);
                let left = if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) {
                    left
                } else {
                    self.settle_scalar_child(left)
                };
                let left = self.own_conditional_operand_root(left);
                let left = if !self.in_loop_condition
                    && null_right
                    && matches!(left.kind, ValueKind::Call { .. })
                    && (!self.sema.table.duplicable(&left.ty) || self.maybe_owns(&left.ty))
                {
                    self.materialize_owned_argument(left, false)
                } else {
                    left
                };
                // The pin runs at the operand's own position: a nested
                // update or read inside the right operand must not reorder
                // the left one, so the temporary is emitted here rather than
                // after both operands are lowered.
                let left = if pin_updates || pin_left {
                    self.pin_update_value(left)
                } else if left_effect_before_check
                    && self.sema.table.duplicable(&left.ty)
                    && !left.ty.is_fixed_array()
                {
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
                let right = if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) {
                    right
                } else {
                    self.settle_scalar_child(right)
                };
                let right = self.own_conditional_operand_root(right);
                let right = if !self.in_loop_condition
                    && null_left
                    && matches!(right.kind, ValueKind::Call { .. })
                    && (!self.sema.table.duplicable(&right.ty) || self.maybe_owns(&right.ty))
                {
                    self.materialize_owned_argument(right, false)
                } else {
                    right
                };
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
                let (left, right) = if matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                    (
                        self.settle_projection_base(left),
                        self.settle_projection_base(right),
                    )
                } else {
                    (left, right)
                };
                let (left, right) = if matches!(op, BinaryOp::Div | BinaryOp::Rem)
                    && self.defer_move_outs == 0
                    && !self.in_loop_condition
                {
                    let zero = ty.is_integer()
                        && super::checks::constant_zero_divisor(&right);
                    let left = self.purify_division_operand(left);
                    let right = if zero {
                        Value::new(right.ty.clone(), ValueKind::Int(0))
                    } else {
                        self.purify_division_operand(right)
                    };
                    self.emit(Statement::Check {
                        code: crate::ir::CheckCode::Division,
                        operands: crate::ir::CheckOperands::Division {
                            dividend: left.clone(),
                            divisor: right.clone(),
                        },
                    });
                    (left, right)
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
                let inner = self.settle_scalar_child(inner);
                let inner = self.bind_member_receiver(inner);
                let inner_ty = self.ty(value);
                let inner = if super::checks::cast_may_need_float_check(&ty, &inner_ty) {
                    self.materialize_guard_operand(inner)
                } else {
                    inner
                };
                let inner = if matches!(expr.kind, ExprKind::Cast { .. }) {
                    self.settle_projection_base(inner)
                } else {
                    inner
                };
                let inner = if matches!(expr.kind, ExprKind::Cast { .. })
                    && super::checks::cast_may_need_float_check(&ty, &inner.ty)
                    && self.defer_move_outs == 0
                    && !self.in_loop_condition
                {
                    // A constant float expression whose cast is a zero or
                    // out-of-range divisor folds to its float value: the
                    // float-range check keeps its precedence, and the outer
                    // division still sees the constant-zero divisor without a
                    // temporary hiding it.
                    let folded = if !Self::is_settled_pure(&inner)
                        && Self::division_operand_needs_temp(&inner)
                    {
                        super::checks::float_constant(&inner).and_then(|number| {
                            if !number.is_finite() {
                                return None;
                            }
                            let folded_inner =
                                Value::new(inner.ty.clone(), ValueKind::Float(number));
                            let folded_cast = Value::new(
                                ty.clone(),
                                ValueKind::Cast {
                                    to: ty.display(),
                                    value: Box::new(folded_inner.clone()),
                                },
                            );
                            super::checks::constant_zero_divisor(&folded_cast)
                                .then_some(folded_inner)
                        })
                    } else {
                        None
                    };
                    let inner = match folded {
                        Some(folded) => folded,
                        None => self.purify_division_operand(inner),
                    };
                    self.emit(Statement::Check {
                        code: crate::ir::CheckCode::FloatRange,
                        operands: crate::ir::CheckOperands::FloatRange {
                            value: inner.clone(),
                            target: ty.clone(),
                        },
                    });
                    inner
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
                let view_source = std::mem::take(&mut self.view_source_conditional);
                let condition = self.lower_value(condition);
                let condition = self.settle_scalar_child(condition);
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
                if self.defer_move_outs == 0
                    && !self.in_loop_condition
                    && !self.speculative_lowering
                {
                    let value = if view_source { self.settle_chosen_place(value) } else { value };
                    if view_source && Self::names_storage(&value) {
                        return value;
                    }
                    let value = self.split_eager_check_value(value);
                    if matches!(value.kind, ValueKind::Temp(_)) {
                        return value;
                    }
                    // A compact pure conditional still carries the deferred
                    // effect materialization check below.
                    if self.materialize_owned_temporaries
                        && self.contains_discard_then(&value)
                        && self.sema.table.duplicable(&value.ty)
                        && !self.maybe_owns(&value.ty)
                        && !is_view_like(&value.ty)
                    {
                        return self.materialize_guard_operand(value);
                    }
                    return value;
                }
                if self.materialize_owned_temporaries
                    && !self.speculative_lowering
                    && self.contains_discard_then(&value)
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
                let saved_settle_scope = self.literal_settle_scope;
                self.literal_settle_scope = saved_settle_scope
                    && !deferred
                    && !self.in_loop_condition
                    && !self.speculative_lowering
                    && fields.iter().all(|field| {
                        let field_ty = self.member_type(&ty, &field.name);
                        self.literal_effects_settleable_in(
                            &field.value,
                            !is_view_like(&field_ty),
                        )
                    });
                let mut lowered = Vec::with_capacity(fields.len());
                for (position, field) in fields.iter().enumerate() {
                    let field_ty = self.member_type(&ty, &field.name);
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
                    } else if deferred
                        && !self.projects_from_place(&value)
                        && matches!(
                            value.kind,
                            ValueKind::Member { .. } | ValueKind::Index { .. }
                        )
                        && self.conditional_projection_root_owns_residual(&value)
                    {
                        self.bind_guarded_projection_root(value)
                    } else {
                        self.consume_place(value)
                    };
                    let order_pin = field_pins[position] && self.literal_operand_pinnable(&value);
                    let mut value = if pin_fields || order_pin {
                        self.pin_literal_operand(value, &field_ty)
                    } else if field_pins[position]
                        && value.ty.is_fixed_array()
                        && matches!(
                            value.kind,
                            ValueKind::ArrayLit { .. } | ValueKind::StructLit { .. }
                        )
                    {
                        self.pin_literal_effect_leaves(value)
                    } else {
                        value
                    };
                    if self.defer_move_outs == 0
                        && !self.in_loop_condition
                        && fields[position + 1..]
                            .iter()
                            .any(|later| crate::own::initializer_lowering::expr_has_runtime_check(&later.value))
                        && crate::own::initializer_lowering::expr_may_have_effect(&field.value)
                        && self.sema.table.duplicable(&value.ty)
                        && !value.ty.is_fixed_array()
                    {
                        value = self.pin_update_value(value);
                    }
                    let value = self.settle_eager_literal_operand(value);
                    lowered.push((field.name.clone(), value));
                }
                self.literal_settle_scope = saved_settle_scope;
                let literal = Value::new(
                    ty.clone(),
                    ValueKind::StructLit {
                        name: name.segments.last().cloned().unwrap_or_default(),
                        fields: lowered,
                    },
                );
                // A conditionally evaluated literal whose field only a store
                // can fill materializes into a destination whose deferred fill
                // settles where the operand is actually evaluated: the C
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
                let saved_settle_scope = self.literal_settle_scope;
                self.literal_settle_scope = saved_settle_scope
                    && self.defer_move_outs == 0
                    && !self.in_loop_condition
                    && !self.speculative_lowering
                    && self.array_literal_effects_settleable(
                        elements,
                        fill.as_deref(),
                        !is_view_like(&ty),
                    );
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
                    self.literal_leaf_pins = Some(self.literal_leaf_pins(&leaves, is_view_like(&ty)).into_iter().collect());
                }
                let element_target_ty = ty.iterated_element();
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
                            let mut value = if pin_elements || order_pin {
                                self.pin_literal_operand(value, &element_target_ty)
                            } else {
                                value
                            };
                            let later_check = elements[position + 1..]
                                .iter()
                                .chain(fill.as_deref())
                                .any(crate::own::initializer_lowering::expr_has_runtime_check);
                            if self.defer_move_outs == 0
                                && !self.in_loop_condition
                                && later_check
                                && crate::own::initializer_lowering::expr_may_have_effect(element)
                                && self.sema.table.duplicable(&value.ty)
                                && !value.ty.is_fixed_array()
                            {
                                value = self.pin_update_value(value);
                            }
                            self.settle_eager_literal_operand(value)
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
                        // element stores then read one temporary. In a
                        // conditionally evaluated operand the pin settles into
                        // the per-evaluation fill, so it never becomes a
                        // statement on a path that skips the operand.
                        let needs_pin = contains_update(fill)
                            || (is_view_like(&ty) && self.view_element_needs_binding(&lowered))
                            || (leaf_pin && self.literal_operand_pinnable(&lowered));
                        let lowered = if needs_pin {
                            self.pin_update_value(lowered)
                        } else {
                            lowered
                        };
                        Box::new(self.settle_eager_literal_operand(lowered))
                    }),
                };
                if !row_context {
                    self.literal_leaf_pins = saved_leaf_pins;
                }
                self.literal_settle_scope = saved_settle_scope;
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
                            if super::super::is_pure_place(inner) {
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
                                    kind: ValueKind::Len {
                                        value: Box::new(value),
                                        form: crate::ir::LenForm::Extent(extent),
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
                                kind: ValueKind::Len {
                                    value: Box::new(effects),
                                    form: crate::ir::LenForm::Extent(extent),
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
                            let suppress = name == "len"
                                && crate::ir::LenForm::for_type(&self.ty(inner))
                                    == crate::ir::LenForm::Unresolved;
                            if suppress {
                                self.suppress_scalar_settlement += 1;
                            }
                            let value = self.lower_value(inner);
                            if suppress {
                                self.suppress_scalar_settlement -= 1;
                            }
                            // A structural `len` operand borrows a fresh
                            // projection root for the enclosing scope: bind it
                            // to a scoped owner rather than a statement
                            // temporary, so the root outlives the reading and
                            // releases at scope exit. An operand that may be
                            // skipped has no statement position, so its root
                            // binds through the deferred fill instead.
                            let value = if name == "len"
                                && self.defer_move_outs == 0
                                && projection_roots_at_call(&value)
                            {
                                self.bind_view_projection_root(value)
                            } else {
                                self.bind_member_receiver(value)
                            };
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
                let kind = if name == "len" && type_arg.is_none() && values.len() == 1 {
                    let value = values.pop().expect("the len operand");
                    let form = crate::ir::LenForm::for_type(&value.ty);
                    ValueKind::Len {
                        value: Box::new(value),
                        form,
                    }
                } else if name == "sizeof" {
                    match type_arg.clone() {
                        Some(ty) => ValueKind::SizeOf(ty),
                        None => ValueKind::Int(0),
                    }
                } else if name == "offsetof" {
                    match type_arg.clone() {
                        Some(ty) => ValueKind::OffsetOf {
                            ty,
                            field: values
                                .first()
                                .and_then(|value| match &value.kind {
                                    ValueKind::Path(path) => path.last().cloned(),
                                    ValueKind::Place(place) => match &place.base {
                                        crate::ir::PlaceBase::Local(name)
                                        | crate::ir::PlaceBase::Param(name) => Some(name.clone()),
                                        _ => None,
                                    },
                                    _ => None,
                                })
                                .unwrap_or_default(),
                        },
                        None => ValueKind::Int(0),
                    }
                } else if crate::ffi::is_volatile_intrinsic(name) {
                    let callee = match name.as_str() {
                        "readVolatile8" => "cl_volatile_read8",
                        "readVolatile16" => "cl_volatile_read16",
                        "readVolatile32" => "cl_volatile_read32",
                        "writeVolatile8" => "cl_volatile_write8",
                        "writeVolatile16" => "cl_volatile_write16",
                        "writeVolatile32" => "cl_volatile_write32",
                        _ => name.as_str(),
                    };
                    ValueKind::Call {
                        callee: callee.to_owned(),
                        type_args: Vec::new(),
                        args: values,
                        receiver: None,
                    }
                } else {
                    // Every accepted intrinsic has an explicit lowering above;
                    // a rejected or staged spelling keeps the total fallback.
                    let _ = (name, values, type_arg);
                    ValueKind::Aggregate
                };
                kind
            }
            ExprKind::Template(pieces) => {
                if pieces.iter().all(|piece| matches!(piece, crate::ast::TemplatePiece::Literal(_))) {
                    let text: String = pieces
                        .iter()
                        .filter_map(|piece| match piece {
                            crate::ast::TemplatePiece::Literal(bytes) => {
                                Some(String::from_utf8_lossy(bytes).into_owned())
                            }
                            crate::ast::TemplatePiece::Placeholder(_) => None,
                        })
                        .collect();
                    ValueKind::Str(text)
                } else {
                    let parts = self.lower_template_pieces(pieces);
                    self.template_call_value(parts)
                }
            }
            ExprKind::Lambda { params, body, .. } => {
                if let Some(&site) = self
                    .initializer_lambdas
                    .get(&(expr as *const Expr as usize))
                {
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee: format!("$cl_closure__{site}"),
                            type_args: Vec::new(),
                            args: Vec::new(),
                            receiver: None,
                        },
                    );
                }
                return self.lower_lambda(expr, &ty, params, body);
            }
            _ => ValueKind::Aggregate,
        };
        let value = Value::new(ty, kind);
        let value = if self.defer_move_outs == 0
            && !self.in_loop_condition
            && !self.speculative_lowering
        {
            self.split_eager_check_value(value)
        } else {
            value
        };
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

    /// True when an eager array literal's effect operands all settle in
    /// source order, including direct owning calls under the flat rule.
    fn array_literal_effects_settleable(
        &self,
        elements: &[Expr],
        fill: Option<&Expr>,
        allow_owning: bool,
    ) -> bool {
        let has_owning = allow_owning
            && elements
                .iter()
                .chain(fill)
                .any(|element| self.array_element_needs_owning_settlement(element));
        if has_owning {
            return elements
                .iter()
                .chain(fill)
                .all(|element| self.array_element_direct_effect_settleable(element));
        }
        elements
            .iter()
            .chain(fill)
            .all(|element| self.literal_effects_settleable_in(element, allow_owning))
    }

    /// True when an array element is a direct owning call that needs an
    /// adopted temporary.
    pub(in crate::own) fn array_element_needs_owning_settlement(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Unsafe(inner) => self.array_element_needs_owning_settlement(inner),
            ExprKind::Call { args, .. } => {
                let site = expr as *const Expr as usize;
                if self.sema.type_casts.contains(&site) && args.len() == 1 {
                    return false;
                }
                let ty = self.ty(expr);
                self.owns_drop(&ty) || self.maybe_owns(&ty)
            }
            _ => false,
        }
    }

    /// True when a flat owning array element is pure or a direct effect call
    /// whose arguments are settleable.
    fn array_element_direct_effect_settleable(&self, expr: &Expr) -> bool {
        if !crate::own::initializer_lowering::expr_may_have_effect(expr) {
            return true;
        }
        match &expr.kind {
            ExprKind::Unsafe(inner) => self.array_element_direct_effect_settleable(inner),
            ExprKind::Call { args, .. } => {
                let site = expr as *const Expr as usize;
                if self.sema.type_casts.contains(&site) && args.len() == 1 {
                    return self.literal_effects_settleable(&args[0].value);
                }
                let ty = self.ty(expr);
                !ty.is_unknown()
                    && !ty.is_fixed_array()
                    && !is_view_like(&ty)
                    && (self.can_split_type(&ty)
                        || self.owns_drop(&ty)
                        || self.maybe_owns(&ty))
                    && args
                        .iter()
                        .all(|arg| self.literal_effects_settleable(&arg.value))
            }
            ExprKind::IntrinsicCall { name, args } => {
                let volatile = matches!(
                    name.as_str(),
                    "readVolatile8"
                        | "readVolatile16"
                        | "readVolatile32"
                        | "writeVolatile8"
                        | "writeVolatile16"
                        | "writeVolatile32"
                );
                let ty = self.ty(expr);
                volatile
                    && !ty.is_unknown()
                    && self.can_split_type(&ty)
                    && args.iter().all(|arg| match arg {
                        IntrinsicArg::Expr(inner) => self.literal_effects_settleable(inner),
                        IntrinsicArg::Type(_) => true,
                    })
            }
            _ => false,
        }
    }

    /// True when lowering this literal operand runs every effect it carries
    /// as a source-order statement, so eager literal settlement preserves
    /// sibling evaluation order.
    fn literal_effects_settleable(&self, expr: &Expr) -> bool {
        self.literal_effects_settleable_in(expr, true)
    }

    /// True when the literal operand settles its effects in source order;
    /// `allow_owning` is false in a view position, where an owning call must
    /// stay a call so its backing remains visible to the view checks.
    fn literal_effects_settleable_in(&self, expr: &Expr, allow_owning: bool) -> bool {
        if !crate::own::initializer_lowering::expr_may_have_effect(expr) {
            return true;
        }
        match &expr.kind {
            ExprKind::Call { args, .. } => {
                let site = expr as *const Expr as usize;
                if self.sema.type_casts.contains(&site) && args.len() == 1 {
                    return self.literal_effects_settleable_in(&args[0].value, allow_owning);
                }
                let ty = self.ty(expr);
                let owner_non_view = allow_owning
                    && !is_view_like(&ty)
                    && (self.owns_drop(&ty)
                        || self.maybe_owns(&ty)
                        || ty.is_fixed_array());
                !ty.is_unknown()
                    && (self.can_split_type(&ty) || owner_non_view)
                    && args
                        .iter()
                        .all(|arg| self.literal_effects_settleable_in(&arg.value, allow_owning))
            }
            ExprKind::IntrinsicCall { name, args } => {
                let volatile = matches!(
                    name.as_str(),
                    "readVolatile8"
                        | "readVolatile16"
                        | "readVolatile32"
                        | "writeVolatile8"
                        | "writeVolatile16"
                        | "writeVolatile32"
                );
                let ty = self.ty(expr);
                volatile
                    && !ty.is_unknown()
                    && self.can_split_type(&ty)
                    && args.iter().all(|arg| match arg {
                        IntrinsicArg::Expr(inner) => {
                            self.literal_effects_settleable_in(inner, allow_owning)
                        }
                        IntrinsicArg::Type(_) => true,
                    })
            }
            ExprKind::Unsafe(inner) => self.literal_effects_settleable_in(inner, allow_owning),
            ExprKind::Member { base, .. } => self.literal_effects_settleable_in(base, allow_owning),
            ExprKind::StructLiteral { fields, .. } => fields.iter().all(|field| {
                let field_ty = self.member_type(&self.ty(expr), &field.name);
                self.literal_effects_settleable_in(
                    &field.value,
                    allow_owning && !is_view_like(&field_ty),
                )
            }),
            ExprKind::ArrayLiteral { elements, fill } => {
                let element_allow =
                    allow_owning && !is_view_like(&self.ty(expr));
                elements
                    .iter()
                    .all(|element| self.literal_effects_settleable_in(element, element_allow))
                    && fill.as_deref().is_none_or(|fill| {
                        self.literal_effects_settleable_in(fill, element_allow)
                    })
            }
            _ => false,
        }
    }

    /// Folds a read of a module-level scalar `const` to a typed literal.
    ///
    /// Only a bare global-const place is eligible. The constant is evaluated
    /// in its declaring module, at its declared integer width, and is skipped
    /// entirely when the program takes its address: an accepted raw write can
    /// change the storage between reads, so a literal would be wrong.
    pub(in crate::own) fn fold_global_const_read(&self, expr: &Expr, ty: &Ty) -> Option<Value> {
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
    pub(super) fn projection_chain_needs_root_fill(&self, value: &Value) -> bool {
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
}


/// True when a member or element projection chain starts at a fresh call-like
/// value rather than a place or literal.
fn projection_roots_at_call(value: &Value) -> bool {
    let mut current = value;
    let mut projected = false;
    loop {
        match &current.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                projected = true;
                current = base;
            }
            ValueKind::Call { .. } => return projected,
            _ => return false,
        }
    }
}

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Replaces a deferred fill inside a move-out value with a read of the
    /// temporary or place the call argument fills, so the post-call move-out
    /// reuses the evaluated pointer or place instead of evaluating it again.
    fn materialized_move_out_reference(&self, value: Value) -> Value {
        if let Some(fill) = self.pending_fill_at(&value) {
            let ty = value.ty;
            return match &fill.target {
                PendingTarget::Temp(temp) => Value::new(ty, ValueKind::Temp(*temp)),
                PendingTarget::Place(place) => {
                    Value::new(ty, ValueKind::Place(place.clone()))
                }
            };
        }
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Unary { op, operand } => Value::new(
                ty,
                ValueKind::Unary {
                    op,
                    operand: Box::new(self.materialized_move_out_reference(*operand)),
                },
            ),
            ValueKind::Member { base, name } => Value::new(
                ty,
                ValueKind::Member {
                    base: Box::new(self.materialized_move_out_reference(*base)),
                    name,
                },
            ),
            ValueKind::Index { base, index } => Value::new(
                ty,
                ValueKind::Index {
                    base: Box::new(self.materialized_move_out_reference(*base)),
                    index,
                },
            ),
            other => Value::new(ty, other),
        }
    }
}
