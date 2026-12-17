//! IR lowering of module initializer expressions.
//!
//! Module initializers currently have a legacy backend AST lowering path.
//! This module starts migrating them into ordinary IR `Function` bodies:
//! modules whose globals all initialize from simple literals get a body with
//! one explicit global store per binding and a void return. Other modules keep
//! the legacy path until every initializer form is lowered here.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Lowers a module's simple literal initializers into an IR function.
    ///
    /// Returns `None` when the module has no globals or any initializer is not
    /// a simple literal, leaving that module on the legacy initializer path.
    pub(in crate::own) fn lower_simple_initializers(&mut self) -> Option<ir::Function> {
        let module = self.module;
        let mut entries: Vec<(String, &'a Expr, Ty)> = Vec::new();
        for item in &module.items {
            match item {
                Item::GlobalLet(decl) => {
                    let ty = self
                        .sema
                        .table
                        .global(&module.name, &decl.name)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                    if ty.is_unknown() || !self.simple_initializer_for(&decl.value, &ty) {
                        return None;
                    }
                    entries.push((decl.name.clone(), &decl.value, ty));
                }
                Item::GlobalConst(decl) => {
                    let ty = self
                        .sema
                        .table
                        .global(&module.name, &decl.name)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                    if ty.is_unknown() || !self.simple_initializer_for(&decl.value, &ty) {
                        return None;
                    }
                    entries.push((decl.name.clone(), &decl.value, ty));
                }
                _ => {}
            }
        }
        if entries.is_empty() {
            return None;
        }
        let entries = self.order_initializer_entries(entries);
        let scope = self.push_scope(module.decl_span);
        for (name, value, ty) in entries {
            self.current_span = value.span;
            let owner_floor = self.owner_floor();
            let binding_floor = self.bindings.len();
            let view_destination = self.sema.table.stores_view_storage(&ty);
            let value_ty = self.recorded_ty(value).unwrap_or_else(Ty::unknown);
            let func_global_call = match &value.kind {
                ExprKind::Call { callee, .. } => {
                    !self.is_dot_call(callee)
                        && self.value_callee_global_type(callee).is_some()
                }
                _ => false,
            };
            let mut view_carrying = !matches!(value.kind, ExprKind::Template(_))
                && !func_global_call
                && (self.is_lend_capable_ty(&ty)
                    || self.is_lend_capable_ty(&value_ty)
                    || self.full_expression_carries_view(value));
            if self.initializer_has_take_projection(value) {
                view_carrying = false;
            }
            let lowered = self.lower_value(value);
            let mut consume_conditional_view = false;
            let lowered = if self.sema.table.stores_view_storage(&ty)
                && matches!(lowered.kind, ValueKind::Conditional { .. })
                && self.conditional_has_ownerless_projection_arm(&lowered)
                && self.conditional_projection_root_owns_residual(&lowered)
            {
                consume_conditional_view = true;
                self.consume_conditional_projection(lowered)
            } else {
                lowered
            };
            let lowered = self.bind_member_receiver(lowered);
            let lowered = self.ensure_projection_lvalue(lowered);
            let lowered = if matches!(lowered.kind, ValueKind::Conditional { .. })
                && self.sema.table.stores_view_storage(&ty)
            {
                let temp = self.new_temp(lowered.ty.clone());
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: lowered.ty.clone(),
                };
                self.emit(Statement::Assign {
                    target: place.clone(),
                    value: lowered,
                });
                Value::new(place.ty.clone(), ValueKind::Temp(temp))
            } else {
                lowered
            };
            let member_move_out = if self.sema.table.stores_view_storage(&ty) {
                match &lowered.kind {
                    ValueKind::Member { base, name }
                        if matches!(base.kind, ValueKind::Temp(_)) =>
                    {
                        let ValueKind::Temp(temp) = base.kind else {
                            unreachable!();
                        };
                        Some(Place {
                            base: ir::PlaceBase::Temp(temp),
                            projections: vec![ir::Projection::Field(name.clone())],
                            ty: lowered.ty.clone(),
                        })
                    }
                    _ => None,
                }
            } else {
                None
            };
            let target = Place::global(ir::GlobalId::new(&module.name, &name)).with_type(ty);
            self.emit(Statement::Assign {
                target,
                value: lowered,
            });
            if let Some(place) = member_move_out {
                self.emit(Statement::MoveOut { place });
                view_carrying = false;
            }
            if consume_conditional_view {
                view_carrying = false;
            }
            if view_destination && view_carrying {
                let retained: Vec<usize> = (binding_floor..self.bindings.len()).collect();
                for id in retained {
                    let place = self.binding_place(id);
                    self.emit(Statement::MoveOut { place });
                }
            }
            self.drain_full_expression(owner_floor, view_carrying);
        }
        self.pop_scope();
        let _ = scope;
        if !self.is_terminated() {
            self.terminate(Terminator::Return {
                value: None,
                releases: Vec::new(),
            });
        }
        let mut function = std::mem::replace(
            &mut self.builder,
            ir::Builder::new("__cl_init", Vec::new(), Ty::void()),
        )
        .finish();
        function.name = format!("__cl_init_{}", module.name);
        function.module = module.name.clone();
        Self::sync_param_names(&mut function, &self.bindings);
        function.locals = self
            .bindings
            .iter()
            .filter(|binding| binding.kind == BindingKind::Local && binding.base.is_none())
            .map(|binding| ir::Local {
                name: binding.ir_name.clone(),
                ty: binding.ty.clone(),
                generated: binding.generated,
            })
            .collect();
        function.temps = self.temps.clone();
        Some(function)
    }

    /// Materializes a fresh call base of a member projection into a
    /// temporary so the projection names an lvalue for the C store.
    fn ensure_projection_lvalue(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.ensure_projection_lvalue(*base);
                let base = if matches!(
                    base.kind,
                    ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::StructLit { .. }
                ) {
                    self.materialize_value(base)
                } else {
                    base
                };
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// True when an expression contains a call whose result owns storage.
    /// Arithmetic binary expressions with owned call operands stay on the
    /// legacy mixed-owner path until those temporaries have plan facts.
    fn expression_has_owned_result_call(&self, expr: &Expr) -> bool {
        if matches!(expr.kind, ExprKind::Call { .. })
            && self
                .recorded_ty(expr)
                .is_some_and(|ty| !ty.is_unknown() && self.owns_drop(&ty))
        {
            return true;
        }
        let mut found = false;
        crate::own::sequencing::for_each_child(expr, |child| {
            if !found && self.expression_has_owned_result_call(child) {
                found = true;
            }
        });
        found
    }

    /// True when an initializer call passes a projection of an owned call
    /// result to a `take` parameter, so the root's remaining fields must
    /// release at the end of the expression.
    fn initializer_has_take_projection(&self, expr: &Expr) -> bool {
        if let ExprKind::Call { callee, args, .. } = &expr.kind {
            let modes = self.call_parameter_modes(callee);
            let offset = usize::from(
                self.is_dot_call(callee) && self.callee_field_type(callee).is_none(),
            );
            if args.iter().enumerate().any(|(index, arg)| {
                modes
                    .as_ref()
                    .and_then(|modes| modes.get(index + offset))
                    .is_some_and(|mode| *mode == Mode::Take)
                    && matches!(arg.value.kind, ExprKind::Member { .. } | ExprKind::Index { .. })
            }) {
                return true;
            }
        }
        let mut found = false;
        crate::own::sequencing::for_each_child(expr, |child| {
            if !found && self.initializer_has_take_projection(child) {
                found = true;
            }
        });
        found
    }

    /// True when an initializer lowers without side effects or planned checks.
    ///
    /// Literals, module-level reads, pure unary operators, binary operators
    /// other than division and remainder, pure conditionals, target
    /// expressions, literal templates, and simple top-level direct calls
    /// produce only a value in the IR body. Struct and array literals are
    /// allowed when their fields and elements use those same pure forms
    /// without place reads, so their stores cannot move an existing owner.
    fn simple_initializer_for(&self, expr: &Expr, target: &Ty) -> bool {
        if initializer_ordering_needs_legacy(expr) {
            return false;
        }
        if target.is_fixed_array()
            && matches!(&expr.kind, ExprKind::ArrayLiteral { elements, fill: None } if elements.len() >= 16)
        {
            return false;
        }
        if matches!(&expr.kind, ExprKind::Template(pieces)
            if pieces.iter().any(|piece| matches!(piece, TemplatePiece::Placeholder(_))))
        {
            let view_target = matches!(target.kind, TyKind::Str | TyKind::StaticStr)
                || matches!(&target.kind, TyKind::Handle(name) if name == "String");
            return view_target && self.simple_placeholder_template(expr);
        }
        if target.is_fixed_array() {
            if self.simple_fixed_array_call(expr, true) {
                return true;
            }
            if let ExprKind::Member { base, .. } = &expr.kind {
                if (self.simple_owned_call(base, true)
                        || self.simple_value(base, true, true))
                    && self.recorded_ty(expr).is_some_and(|ty| {
                        ty.is_fixed_array() && self.sema.table.duplicable(&ty)
                    })
                {
                    return true;
                }
            }
        }
        if self.sema.table.stores_view_storage(target) {
            if let ExprKind::Member { base, .. } = &expr.kind {
                if self.simple_owned_call(base, true)
                    && self.recorded_ty(expr).is_some()
                {
                    return true;
                }
            }
        }
        if matches!(target.kind, TyKind::Str | TyKind::StaticStr) {
            if self.simple_owned_call(expr, true) {
                return true;
            }
            if let ExprKind::Call {
                callee,
                type_args,
                args,
            } = &expr.kind
            {
                if self.recorded_ty(expr).is_some_and(|ty| {
                    matches!(ty.kind, TyKind::Str | TyKind::StaticStr | TyKind::CString)
                        || self.is_lend_capable_ty(&ty)
                })
                    && self.simple_user_call(
                        expr,
                        callee,
                        type_args,
                        args,
                        true,
                        false,
                        true,
                    )
                {
                    return true;
                }
            }
        }
        self.simple_value(expr, true, true)
    }

    /// True when a template with placeholders uses only copyable scalar
    /// placeholders that need no owned part copy or intermediate statement.
    fn simple_placeholder_template(&self, expr: &Expr) -> bool {
        let ExprKind::Template(pieces) = &expr.kind else {
            return false;
        };
        let mut placeholders = 0usize;
        for piece in pieces {
            let TemplatePiece::Placeholder(inner) = piece else {
                continue;
            };
            placeholders += 1;
            let Some(ty) = self.recorded_ty(inner) else {
                return false;
            };
            let string_like = ty.is_param()
                || ty.is_unknown()
                || matches!(ty.kind, TyKind::Str | TyKind::StaticStr)
                || matches!(&ty.kind, TyKind::Handle(name) if name == "String");
            if string_like {
                if !self.simple_owned_call(inner, true)
                    && !self.simple_call_argument(inner, true)
                {
                    return false;
                }
                continue;
            }
            if ty.is_fixed_array()
                || !self.sema.table.duplicable(&ty)
                || !self.simple_value(inner, true, true)
            {
                return false;
            }
        }
        placeholders > 0
            && self
                .recorded_ty(expr)
                .is_some_and(|ty| matches!(&ty.kind, TyKind::Handle(name) if name == "String"))
    }

    /// Whether `expr` is a simple initializer, optionally rejecting place
    /// reads inside aggregate literals and nested direct calls.
    fn simple_value(&self, expr: &Expr, allow_places: bool, allow_calls: bool) -> bool {
        match &expr.kind {
            ExprKind::Int(_, _)
            | ExprKind::Float(_)
            | ExprKind::Char(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Str(_) => true,
            ExprKind::Name(_) | ExprKind::Qualified(_) => allow_places,
            ExprKind::Unary { op, operand } => {
                matches!(op, UnaryOp::Not | UnaryOp::BitNot | UnaryOp::Neg)
                    && self.simple_value(operand, allow_places, allow_calls)
            }
            ExprKind::Binary { op, left, right } => {
                let calls = allow_calls
                    && (matches!(
                        op,
                        BinaryOp::Eq
                            | BinaryOp::Ne
                            | BinaryOp::Lt
                            | BinaryOp::Le
                            | BinaryOp::Gt
                            | BinaryOp::Ge
                            | BinaryOp::LogicalAnd
                            | BinaryOp::LogicalOr
                    ) || !self.expression_has_owned_result_call(expr));
                !matches!(op, BinaryOp::Div | BinaryOp::Rem)
                    && self.simple_value(left, allow_places, calls)
                    && self.simple_value(right, allow_places, calls)
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let owned_branches = allow_calls && self.recorded_ty(expr).is_some();
                self.simple_value(condition, allow_places, allow_calls)
                    && self.simple_branch_value(
                        then_value,
                        allow_places,
                        allow_calls,
                        owned_branches,
                    )
                    && self.simple_branch_value(
                        else_value,
                        allow_places,
                        allow_calls,
                        owned_branches,
                    )
            }
            ExprKind::Unsafe(inner) => self.simple_value(inner, allow_places, allow_calls),
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                self.simple_value(value, allow_places, allow_calls)
            }
            ExprKind::Template(pieces) => pieces
                .iter()
                .all(|piece| matches!(piece, TemplatePiece::Literal(_))),
            ExprKind::Lambda { captures, .. } => {
                allow_places
                    && captures.is_empty()
                    && self
                        .initializer_lambdas
                        .contains_key(&(expr as *const Expr as usize))
            }
            ExprKind::IntrinsicCall { name, args }
                if name == "sizeof"
                    || name == "offsetof"
                    || name == "len"
                    || matches!(
                        name.as_str(),
                        "readVolatile8"
                            | "readVolatile16"
                            | "readVolatile32"
                            | "writeVolatile8"
                            | "writeVolatile16"
                            | "writeVolatile32"
                    ) =>
            {
                args.iter().all(|arg| match arg {
                    IntrinsicArg::Expr(inner) if name == "len" => {
                        self.simple_len_argument(inner, allow_places, allow_calls)
                    }
                    IntrinsicArg::Expr(inner) => {
                        self.simple_value(inner, allow_places, allow_calls)
                    }
                    IntrinsicArg::Type(_) => true,
                })
            }
            ExprKind::Call {
                type_args, args, ..
            } if self
                .sema
                .type_casts
                .contains(&(expr as *const Expr as usize)) =>
            {
                type_args.is_empty()
                    && args.len() == 1
                    && self.simple_value(&args[0].value, allow_places, allow_calls)
            }
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                if allow_calls
                    && self.simple_len_call(callee, type_args, args, allow_places)
                {
                    return true;
                }
                if self.simple_view_intrinsic_call(callee, type_args, args, allow_places) {
                    return true;
                }
                if allow_calls
                    && self.simple_callable_field_call(expr, callee, type_args, args, allow_places)
                {
                    return true;
                }
                if allow_calls
                    && self.simple_module_dot_call(expr, callee, type_args, args, allow_places)
                {
                    return true;
                }
                if allow_calls
                    && self.simple_func_global_call(expr, callee, type_args, args, allow_places)
                {
                    return true;
                }
                if allow_calls
                    && self.simple_expression_callee_call(expr, callee, type_args, args, allow_places)
                {
                    return true;
                }
                allow_calls
                    && self.simple_direct_call(expr, callee, type_args, args, allow_places)
            }
            ExprKind::Member { base, .. } => {
                allow_places
                    && self.simple_duplicable_result(expr)
                    && (self.simple_place_root(base)
                        || (allow_calls && self.simple_owned_call(base, allow_places)))
            }
            ExprKind::Index { base, index } => {
                allow_places
                    && (self.simple_place_root(base)
                        || (allow_calls
                            && (self.simple_value(base, allow_places, allow_calls)
                                || self.simple_fixed_array_call_mode(base, allow_places, false))))
                    && self.simple_value(index, allow_places, allow_calls)
                    && self.simple_duplicable_result(expr)
            }
            ExprKind::StructLiteral { fields, .. } => fields
                .iter()
                .all(|field| self.simple_aggregate_element(&field.value, allow_places, allow_calls)),
            ExprKind::ArrayLiteral { elements, fill } => {
                elements
                    .iter()
                    .all(|element| self.simple_aggregate_element(element, allow_places, allow_calls))
                    && fill
                        .as_deref()
                        .is_none_or(|fill| self.simple_aggregate_element(fill, allow_places, allow_calls))
            }
            _ => false,
        }
    }

    /// True for a conditional arm: a simple value or, for a non-nullable
    /// conditional, a simple owned call whose temporary the enclosing full
    /// expression releases.
    fn simple_branch_value(
        &self,
        expr: &Expr,
        allow_places: bool,
        allow_calls: bool,
        allow_owned: bool,
    ) -> bool {
        self.simple_value(expr, allow_places, allow_calls)
            || (allow_owned && self.simple_owned_call(expr, allow_places))
            || (allow_owned && self.simple_fixed_array_call(expr, allow_places))
            || (allow_owned
                && matches!(&expr.kind, ExprKind::Member { base, .. }
                    if self.simple_owned_call(base, true)))
    }

    /// True for an aggregate field or element: a side-effect-free value that
    /// either reads no places or reads only copyable, non-callable storage.
    fn simple_aggregate_element(
        &self,
        expr: &Expr,
        allow_places: bool,
        allow_calls: bool,
    ) -> bool {
        if self.simple_value(expr, false, allow_calls) {
            return true;
        }
        if allow_calls && self.simple_fixed_array_call(expr, allow_places) {
            return true;
        }
        if allow_calls && self.simple_owned_call(expr, true) {
            return true;
        }
        if allow_calls
            && matches!(expr.kind, ExprKind::Conditional { .. })
            && self
                .recorded_ty(expr)
                .is_some_and(|ty| {
                    ty.is_fixed_array() && self.sema.table.duplicable(&ty)
                })
            && self.simple_value(expr, allow_places, allow_calls)
        {
            return true;
        }
        if !self.simple_value(expr, true, allow_calls) {
            return false;
        }
        self.simple_duplicable_result(expr) || self.simple_fixed_array_place(expr)
    }

    /// True for a copyable fixed-array place read, which aggregate fields
    /// copy through their statement-form field stores.
    fn simple_fixed_array_place(&self, expr: &Expr) -> bool {
        self.simple_place_root(expr)
            && self.recorded_ty(expr).is_some_and(|ty| {
                ty.is_fixed_array() && self.sema.table.duplicable(&ty)
            })
    }

    /// True for a simple direct call returning a copyable fixed array.
    fn simple_fixed_array_call(&self, expr: &Expr, allow_places: bool) -> bool {
        self.simple_fixed_array_call_mode(expr, allow_places, true)
    }

    /// True for a simple direct call returning a fixed array, optionally
    /// requiring the array's elements to be copyable.
    fn simple_fixed_array_call_mode(
        &self,
        expr: &Expr,
        allow_places: bool,
        copyable: bool,
    ) -> bool {
        let ExprKind::Call {
            callee,
            type_args,
            args,
        } = &expr.kind
        else {
            return false;
        };
        if !allow_places
            || self.sema.type_casts.contains(&(expr as *const Expr as usize))
            || matches!(callee.kind, ExprKind::Member { .. })
            || self.is_dot_call(callee)
        {
            return false;
        }
        let Some(name) = self.callee_name(callee) else {
            return false;
        };
        let (type_params, params) = match self.resolved_callee(&name) {
            Some(Callee::User(decl)) => (&decl.type_params, &decl.params),
            Some(Callee::Ffi(signature)) => (&signature.type_params, &signature.params),
            _ => return false,
        };
        if (!type_args.is_empty() && type_args.len() != type_params.len())
            || args.len() != params.len()
            || params.iter().any(|param| param.mode != Mode::None)
            || self.sema.hook_calls.contains_key(&(expr as *const Expr as usize))
        {
            return false;
        }
        if !args.iter().all(|arg| {
            matches!(arg.marker, Mode::None)
                && self.simple_call_argument(&arg.value, allow_places)
        }) {
            return false;
        }
        self.recorded_ty(expr).is_some_and(|ty| {
            ty.is_fixed_array() && (!copyable || self.sema.table.duplicable(&ty))
        })
    }

    /// Orders the module's initializer entries the way the emitter's
    /// dependency walk does: a binding that reads a later-declared binding
    /// runs after it, with declaration order breaking ties and a legal
    /// `const`-only cycle falling back to the remaining declaration order.
    fn order_initializer_entries(
        &self,
        entries: Vec<(String, &'a Expr, Ty)>,
    ) -> Vec<(String, &'a Expr, Ty)> {
        let module = self.module;
        if entries.len() < 2 {
            return entries;
        }
        let index: std::collections::BTreeMap<&str, usize> = entries
            .iter()
            .enumerate()
            .map(|(position, (name, _, _))| (name.as_str(), position))
            .collect();
        let mut reads: Vec<std::collections::BTreeSet<usize>> =
            vec![std::collections::BTreeSet::new(); entries.len()];
        for (position, (_, value, _)) in entries.iter().enumerate() {
            for (read_module, name) in crate::init_graph::global_reads(self.loaded, module, value) {
                if read_module != module.name {
                    continue;
                }
                if let Some(&source) = index.get(name.as_str()) {
                    if source != position {
                        reads[position].insert(source);
                    }
                }
            }
        }
        let mut done = vec![false; entries.len()];
        let mut remaining: Vec<Option<(String, &'a Expr, Ty)>> =
            entries.into_iter().map(Some).collect();
        let mut order = Vec::with_capacity(remaining.len());
        for _ in 0..remaining.len() {
            let pick = (0..remaining.len())
                .filter(|position| !done[*position])
                .find(|position| reads[*position].iter().all(|source| done[*source]))
                .or_else(|| (0..remaining.len()).find(|position| !done[*position]))
                .expect("an unfinished entry is either ready or part of a cycle");
            done[pick] = true;
            order.push(remaining[pick].take().expect("each entry is taken once"));
        }
        order
    }

    /// True when a member or index base names module-level storage directly,
    /// so its read does not materialize an intermediate value.
    fn simple_place_root(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Name(_) | ExprKind::Qualified(_) => true,
            ExprKind::Member { base, .. } => self.simple_place_root(base),
            _ => false,
        }
    }

    /// True when a value is copyable and has a form the initializer and call
    /// stores can copy without moving an owner or copying a fixed array.
    fn simple_duplicable_result(&self, expr: &Expr) -> bool {
        self.recorded_ty(expr).is_some_and(|ty| {
            !ty.is_unknown()
                && !ty.is_void()
                && !ty.is_fixed_array()
                && self.sema.table.duplicable(&ty)
        })
    }

    /// True when a dot `len()` call folds a fixed-array extent without
    /// binding storage or running a runtime effect.
    fn simple_len_call(
        &self,
        callee: &Expr,
        type_args: &[crate::ast::Type],
        args: &[Arg],
        allow_places: bool,
    ) -> bool {
        if !allow_places || !type_args.is_empty() || !args.is_empty() {
            return false;
        }
        if self.callee_name(callee).as_deref() != Some("len") || !self.is_dot_call(callee) {
            return false;
        }
        if matches!(
            self.resolved_callee("len"),
            Some(Callee::User(_)) | Some(Callee::Ffi(_))
        ) {
            return false;
        }
        if self
            .callee_field_type(callee)
            .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Param(_)))
        {
            return false;
        }
        if self.func_binding_callee(callee).is_some_and(|id| {
            matches!(self.bindings[id].ty.kind, TyKind::Func(_) | TyKind::Param(_))
        }) {
            return false;
        }
        if self
            .value_callee_global_type(callee)
            .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Param(_)))
        {
            return false;
        }
        if self
            .recorded_ty(callee)
            .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Param(_)))
        {
            return false;
        }
        match &callee.kind {
            ExprKind::Member { base, .. } => self.simple_structural_len_operand(base),
            ExprKind::Qualified(name) => self.qualified_structural_len(name).is_some(),
            _ => false,
        }
    }

    /// True for a fixed-array operand whose structural extent folds without
    /// reading storage or evaluating a call.
    fn simple_structural_len_operand(&self, expr: &Expr) -> bool {
        if !self
            .recorded_ty(expr)
            .is_some_and(|ty| ty.is_fixed_array())
        {
            return false;
        }
        match &expr.kind {
            ExprKind::Name(_) | ExprKind::Qualified(_) => true,
            ExprKind::Member { base, .. } => {
                self.simple_place_root(base)
                    || self.simple_value(base, true, false)
                    || folded_len_literal(base)
            }
            _ => self.simple_value(expr, true, false) || folded_len_literal(expr),
        }
    }

    /// True when a call resolves to the `slice`, `rawSlice`, or `rawStr`
    /// compiler intrinsic with simple value arguments and no shadowing user
    /// declaration.
    fn simple_view_intrinsic_call(
        &self,
        callee: &Expr,
        type_args: &[crate::ast::Type],
        args: &[Arg],
        allow_places: bool,
    ) -> bool {
        let _ = type_args;
        let Some(written) = self.callee_name(callee) else {
            return false;
        };
        let resolved = if written.contains('.') {
            written.clone()
        } else {
            self.module
                .import(&written)
                .filter(|binding| !binding.poisoned)
                .map(|binding| binding.original.clone())
                .unwrap_or_else(|| written.clone())
        };
        let name = resolved
            .rsplit_once('.')
            .map(|(_, simple)| simple.to_owned())
            .unwrap_or_else(|| resolved.clone());
        if !matches!(name.as_str(), "slice" | "rawSlice" | "rawStr") {
            return false;
        }
        for candidate in [&written, &resolved] {
            if matches!(
                self.resolved_callee(candidate),
                Some(Callee::User(_)) | Some(Callee::Ffi(_))
            ) {
                return false;
            }
        }
        if let Some(field_ty) = self.callee_field_type(callee) {
            if matches!(field_ty.kind, TyKind::Func(_) | TyKind::Param(_)) {
                return false;
            }
        }
        if self.func_binding_callee(callee).is_some_and(|id| {
            matches!(self.bindings[id].ty.kind, TyKind::Func(_) | TyKind::Param(_))
        }) {
            return false;
        }
        if self
            .value_callee_global_type(callee)
            .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Param(_)))
        {
            return false;
        }
        if self
            .recorded_ty(callee)
            .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Param(_)))
        {
            return false;
        }
        args.iter().all(|arg| {
            matches!(arg.marker, Mode::None)
                && (self.simple_value(&arg.value, allow_places, true)
                    || self.simple_fixed_array_call_mode(&arg.value, allow_places, false))
        })
    }

    /// True for a direct call to a non-generic user function whose
    /// parameters are unmarked and whose arguments and result are copyable,
    /// so lowering builds an ordinary call value without moves or releases.
    fn simple_direct_call(
        &self,
        expr: &Expr,
        callee: &Expr,
        type_args: &[crate::ast::Type],
        args: &[Arg],
        allow_places: bool,
    ) -> bool {
        self.simple_user_call(expr, callee, type_args, args, allow_places, true, true)
    }

    /// True for a flat owned user call: a non-generic function whose
    /// parameters are unmarked and whose arguments are themselves simple
    /// non-owned values. Used for top-level lend arguments so nested owned
    /// chains stay on the legacy path and keep #110's recorded leak.
    fn simple_owned_call_flat(&self, expr: &Expr, allow_places: bool) -> bool {
        let ExprKind::Call {
            callee,
            type_args,
            args,
        } = &expr.kind
        else {
            return false;
        };
        if !allow_places
            || self.sema.type_casts.contains(&(expr as *const Expr as usize))
            || matches!(callee.kind, ExprKind::Member { .. })
            || self.is_dot_call(callee)
        {
            return false;
        }
        let Some(name) = self.callee_name(callee) else {
            return false;
        };
        let (type_params, params) = match self.resolved_callee(&name) {
            Some(Callee::User(decl)) => (&decl.type_params, &decl.params),
            Some(Callee::Ffi(signature)) => (&signature.type_params, &signature.params),
            _ => return false,
        };
        if (!type_args.is_empty() && type_args.len() != type_params.len())
            || args.len() != params.len()
            || params.iter().any(|param| param.mode != Mode::None)
            || self.sema.hook_calls.contains_key(&(expr as *const Expr as usize))
        {
            return false;
        }
        if !args.iter().all(|arg| {
            matches!(arg.marker, Mode::None)
                && self.simple_call_argument(&arg.value, allow_places)
        }) {
            return false;
        }
        self.recorded_ty(expr)
            .is_some_and(|ty| !ty.is_unknown() && self.owns_drop(&ty))
    }

    /// True for a call whose callee is a simple expression producing a
    /// function value (a call result or a function-valued conditional).
    fn simple_expression_callee_call(
        &self,
        expr: &Expr,
        callee: &Expr,
        type_args: &[crate::ast::Type],
        args: &[Arg],
        allow_places: bool,
    ) -> bool {
        if !allow_places || !type_args.is_empty() || self.callee_name(callee).is_some() {
            return false;
        }
        let Some(callee_ty) = self.recorded_ty(callee) else {
            return false;
        };
        let TyKind::Func(signature) = &callee_ty.kind else {
            return false;
        };
        if signature.params.len() != args.len()
            || signature
                .params
                .iter()
                .any(|param| !matches!(param.mode, Mode::None | Mode::Take))
            || self.sema.hook_calls.contains_key(&(expr as *const Expr as usize))
        {
            return false;
        }
        if !self.simple_value(callee, allow_places, true) {
            return false;
        }
        if !args.iter().zip(&signature.params).all(|(arg, param)| {
            if arg.marker != Mode::None {
                return false;
            }
            if param.mode == Mode::Take {
                self.simple_take_argument(&arg.value, allow_places)
            } else {
                self.simple_call_argument(&arg.value, allow_places)
                    || (param.mode == Mode::None
                        && self.simple_owned_call_flat(&arg.value, allow_places))
            }
        }) {
            return false;
        }
        self.simple_duplicable_result(expr)
    }

    /// True for a non-generic dot call to a module function whose receiver
    /// and written arguments are simple copyable values.
    fn simple_module_dot_call(
        &self,
        expr: &Expr,
        callee: &Expr,
        type_args: &[crate::ast::Type],
        args: &[Arg],
        allow_places: bool,
    ) -> bool {
        if !allow_places || !type_args.is_empty() || !self.is_dot_call(callee) {
            return false;
        }
        let Some(name) = self.callee_name(callee) else {
            return false;
        };
        let (type_params, params) = match self.resolved_callee(&name) {
            Some(Callee::User(decl)) => (&decl.type_params, &decl.params),
            Some(Callee::Ffi(signature)) => (&signature.type_params, &signature.params),
            _ => return false,
        };
        if (!type_args.is_empty() && type_args.len() != type_params.len())
            || args.len() + 1 != params.len()
            || params
                .iter()
                .any(|param| !matches!(param.mode, Mode::None | Mode::Take))
            || self.sema.hook_calls.contains_key(&(expr as *const Expr as usize))
        {
            return false;
        }
        let receiver = match params[0].mode {
            Mode::Take => {
                match &callee.kind {
                    ExprKind::Member { base, .. } => {
                        self.simple_call_argument(base, allow_places)
                            || self.simple_owned_call(base, allow_places)
                    }
                    ExprKind::Qualified(_) => {
                        let ty = self.dot_receiver_type(callee);
                        !ty.is_unknown() && self.sema.table.duplicable(&ty)
                    }
                    _ => false,
                }
            }
            Mode::None => match &callee.kind {
                ExprKind::Member { base, .. } => {
                    self.simple_value(base, true, false)
                        && self
                            .recorded_ty(base)
                            .is_some_and(|ty| {
                                !ty.is_unknown() && self.sema.table.duplicable(&ty)
                            })
                }
                ExprKind::Qualified(_) => {
                    let ty = self.dot_receiver_type(callee);
                    !ty.is_unknown() && self.sema.table.duplicable(&ty)
                }
                _ => false,
            },
            _ => false,
        };
        receiver
            && args.iter().zip(&params[1..]).all(|(arg, param)| {
                if arg.marker != Mode::None {
                    return false;
                }
                if param.mode == Mode::Take {
                    self.simple_take_argument(&arg.value, allow_places)
                } else {
                    self.simple_call_argument(&arg.value, allow_places)
                }
            })
            && self.simple_duplicable_result(expr)
    }

    /// True for a call through a module-level func-typed binding (a global
    /// function value) with simple arguments and a copyable result.
    fn simple_func_global_call(
        &self,
        expr: &Expr,
        callee: &Expr,
        type_args: &[crate::ast::Type],
        args: &[Arg],
        allow_places: bool,
    ) -> bool {
        if !allow_places || !type_args.is_empty() {
            return false;
        }
        if !matches!(callee.kind, ExprKind::Name(_) | ExprKind::Qualified(_))
            || self.is_dot_call(callee)
            || self.func_binding_callee(callee).is_some()
        {
            return false;
        }
        let Some(field_ty) = self.value_callee_global_type(callee) else {
            return false;
        };
        let TyKind::Func(signature) = &field_ty.kind else {
            return false;
        };
        if signature.params.len() != args.len()
            || signature
                .params
                .iter()
                .any(|param| !matches!(param.mode, Mode::None | Mode::Take))
            || self.sema.hook_calls.contains_key(&(expr as *const Expr as usize))
        {
            return false;
        }
        if !args.iter().zip(&signature.params).all(|(arg, param)| {
            if arg.marker != Mode::None {
                return false;
            }
            if param.mode == Mode::Take {
                self.simple_take_argument(&arg.value, allow_places)
            } else {
                self.simple_call_argument(&arg.value, allow_places)
                    || (param.mode == Mode::None
                        && self.simple_owned_call_flat(&arg.value, allow_places))
            }
        }) {
            return false;
        }
        self.simple_duplicable_result(expr)
    }

    /// True for a call through a `func`-typed struct/global field with a
    /// simple receiver, unmarked call arguments, and copyable result.
    fn simple_callable_field_call(
        &self,
        expr: &Expr,
        callee: &Expr,
        type_args: &[crate::ast::Type],
        args: &[Arg],
        allow_places: bool,
    ) -> bool {
        if !allow_places || !type_args.is_empty() {
            return false;
        }
        match &callee.kind {
            ExprKind::Member { base, .. } if self.simple_place_root(base) => {}
            ExprKind::Qualified(_) if self.is_dot_call(callee) => {}
            _ => return false,
        }
        let Some(field_ty) = self.callee_field_type(callee) else {
            return false;
        };
        let TyKind::Func(signature) = &field_ty.kind else {
            return false;
        };
        if signature.params.len() != args.len()
            || signature
                .params
                .iter()
                .any(|param| !matches!(param.mode, Mode::None | Mode::Take))
        {
            return false;
        }
        if self.sema.hook_calls.contains_key(&(expr as *const Expr as usize)) {
            return false;
        }
        if !args.iter().zip(&signature.params).all(|(arg, param)| {
            if arg.marker != Mode::None {
                return false;
            }
            if param.mode == Mode::Take {
                self.simple_take_argument(&arg.value, allow_places)
            } else {
                self.simple_call_argument(&arg.value, allow_places)
                    || (param.mode == Mode::None
                        && self.simple_owned_call_flat(&arg.value, allow_places))
            }
        }) {
            return false;
        }
        self.simple_duplicable_result(expr)
    }

    /// True for a `take` call argument: a simple owned call, a conditional
    /// whose arms the call lowering settles on the chosen path, a simple
    /// duplicable value, or a member projection of a simple call result.
    fn simple_take_argument(&self, expr: &Expr, allow_places: bool) -> bool {
        self.simple_owned_call(expr, allow_places)
            || (self.simple_value(expr, allow_places, false)
                && self.simple_duplicable_result(expr))
            || (matches!(expr.kind, ExprKind::Conditional { .. })
                && self.simple_value(expr, allow_places, true))
            || self.simple_owned_projection(expr, allow_places)
    }

    /// True for a member projection of a simple owned call result.
    fn simple_owned_projection(&self, expr: &Expr, allow_places: bool) -> bool {
        let ExprKind::Member { base, .. } = &expr.kind else {
            return false;
        };
        allow_places
            && self.simple_owned_call(base, allow_places)
            && self.recorded_ty(expr).is_some_and(|ty| !ty.is_unknown())
    }

    /// True for a simple direct call whose result is an owned value that the
    /// enclosing construct binds and releases at the statement end.
    fn simple_owned_call(&self, expr: &Expr, allow_places: bool) -> bool {
        let ExprKind::Call {
            callee,
            type_args,
            args,
        } = &expr.kind
        else {
            return false;
        };
        if self
            .sema
            .type_casts
            .contains(&(expr as *const Expr as usize))
        {
            return false;
        }
        if !self.simple_user_call(expr, callee, type_args, args, allow_places, false, false) {
            return false;
        }
        self.recorded_ty(expr)
            .is_some_and(|ty| !ty.is_unknown() && self.owns_drop(&ty))
    }

    /// Shared user-call predicate: a non-generic `.User` callee with
    /// unmarked parameters, simple arguments, and a concrete result type.
    fn simple_user_call(
        &self,
        expr: &Expr,
        callee: &Expr,
        type_args: &[crate::ast::Type],
        args: &[Arg],
        allow_places: bool,
        require_duplicable_result: bool,
        allow_owned_none_argument: bool,
    ) -> bool {
        if !allow_places {
            return false;
        }
        if matches!(callee.kind, ExprKind::Member { .. }) || self.is_dot_call(callee) {
            return false;
        }
        let Some(name) = self.callee_name(callee) else {
            return false;
        };
        let (type_params, params) = match self.resolved_callee(&name) {
            Some(Callee::User(decl)) => (&decl.type_params, &decl.params),
            Some(Callee::Ffi(signature)) => (&signature.type_params, &signature.params),
            _ => return false,
        };
        if (!type_args.is_empty() && type_args.len() != type_params.len())
            || args.len() != params.len()
            || params
                .iter()
                .any(|param| !matches!(param.mode, Mode::None | Mode::Take))
        {
            return false;
        }
        if self.sema.hook_calls.contains_key(&(expr as *const Expr as usize)) {
            return false;
        }
        if !args.iter().zip(params).all(|(arg, param)| {
            if arg.marker != Mode::None {
                return false;
            }
            if param.mode == Mode::Take {
                self.simple_take_argument(&arg.value, allow_places)
            } else {
                self.simple_call_argument(&arg.value, allow_places)
                    || (param.mode == Mode::None
                        && allow_owned_none_argument
                        && self.simple_owned_call_flat(&arg.value, allow_places))
            }
        }) {
            return false;
        }
        if require_duplicable_result {
            self.simple_duplicable_result(expr)
        } else {
            self.recorded_ty(expr).is_some_and(|ty| {
                !ty.is_unknown() && !ty.is_void() && !ty.is_fixed_array()
            })
        }
    }

    /// True for a `len` argument that is either a simple value or a simple
    /// owned call whose bound temporary is released after the store.
    fn simple_len_argument(&self, expr: &Expr, allow_places: bool, allow_calls: bool) -> bool {
        if self.simple_value(expr, allow_places, allow_calls) {
            return true;
        }
        if allow_calls && self.simple_structural_len_operand(expr) {
            return true;
        }
        if allow_calls && self.simple_placeholder_template(expr) {
            return true;
        }
        if allow_calls && self.simple_fixed_array_call_index(expr, allow_places) {
            return true;
        }
        allow_calls && self.simple_owned_call(expr, allow_places)
    }

    /// True for an indexed read of a fixed-array call result, whose root
    /// binds into an initializer temporary and releases after the store.
    fn simple_fixed_array_call_index(&self, expr: &Expr, allow_places: bool) -> bool {
        let ExprKind::Index { base, index } = &expr.kind else {
            return false;
        };
        self.simple_fixed_array_call_mode(base, allow_places, false)
            && self.simple_value(index, allow_places, false)
    }

    /// True for a copyable call argument with no nested call or projection
    /// that would emit a statement or temporary before the call.
    fn simple_call_argument(&self, expr: &Expr, allow_places: bool) -> bool {
        if matches!(expr.kind, ExprKind::Conditional { .. }) {
            return self.simple_value(expr, allow_places, true);
        }
        if self.simple_fixed_array_call(expr, allow_places) {
            return true;
        }
        if allow_places && self.simple_placeholder_template(expr) {
            return true;
        }
        if allow_places
            && matches!(
                expr.kind,
                ExprKind::StructLiteral { .. } | ExprKind::ArrayLiteral { .. }
            )
            && self.simple_value(expr, allow_places, true)
        {
            return true;
        }
        self.simple_duplicable_result(expr) && self.simple_value(expr, allow_places, true)
    }
}


/// True when a literal receiver's fields are constant-like expressions that a
/// structural `len` fold reads without running a runtime check.
fn folded_len_literal(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Int(_, _)
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Str(_)
        | ExprKind::Name(_)
        | ExprKind::Qualified(_) => true,
        ExprKind::Unary { op, operand } => !op.is_update() && folded_len_literal(operand),
        ExprKind::Binary { left, right, .. } => {
            folded_len_literal(left) && folded_len_literal(right)
        }
        ExprKind::Cast { value, .. }
        | ExprKind::RawCast { value, .. }
        | ExprKind::Unsafe(value) => folded_len_literal(value),
        ExprKind::StructLiteral { fields, .. } => fields
            .iter()
            .all(|field| folded_len_literal(&field.value)),
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().all(folded_len_literal)
                && fill.as_deref().is_none_or(folded_len_literal)
        }
        _ => false,
    }
}

/// True when an aggregate literal runs an effect before a later sibling's
/// runtime check. The IR value lowering emits index/division checks where the
/// later sibling is lowered, before the earlier sibling's store, so such
/// initializers stay on the source-ordered legacy path until the shared
/// sequencing pass lowers them.
fn initializer_ordering_needs_legacy(expr: &Expr) -> bool {
    fn sibling_list_needs_legacy(children: &[&Expr]) -> bool {
        let mut seen_effect = false;
        for child in children {
            if initializer_ordering_needs_legacy(child) {
                return true;
            }
            if seen_effect && expr_has_runtime_check(child) {
                return true;
            }
            seen_effect |= expr_may_have_effect(child);
        }
        false
    }

    match &expr.kind {
        ExprKind::StructLiteral { fields, .. } => {
            let children: Vec<&Expr> = fields.iter().map(|field| &field.value).collect();
            sibling_list_needs_legacy(&children)
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            let mut children: Vec<&Expr> = elements.iter().collect();
            if let Some(fill) = fill.as_deref() {
                children.push(fill);
            }
            sibling_list_needs_legacy(&children)
        }
        ExprKind::Unary { operand, .. }
        | ExprKind::Cast { value: operand, .. }
        | ExprKind::RawCast { value: operand, .. }
        | ExprKind::Unsafe(operand) => initializer_ordering_needs_legacy(operand),
        ExprKind::Binary {
            op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
            left,
            right,
        } => initializer_ordering_needs_legacy(left) || initializer_ordering_needs_legacy(right),
        ExprKind::Binary { left, right, .. } => {
            sibling_list_needs_legacy(&[left, right])
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            initializer_ordering_needs_legacy(condition)
                || initializer_ordering_needs_legacy(then_value)
                || initializer_ordering_needs_legacy(else_value)
        }
        ExprKind::Member { base, .. } => initializer_ordering_needs_legacy(base),
        ExprKind::Index { base, index } => sibling_list_needs_legacy(&[base, index]),
        ExprKind::Call { callee, args, .. } => {
            let mut children: Vec<&Expr> = vec![callee];
            children.extend(args.iter().map(|arg| &arg.value));
            sibling_list_needs_legacy(&children)
        }
        ExprKind::IntrinsicCall { args, .. } => {
            let children: Vec<&Expr> = args
                .iter()
                .filter_map(|arg| match arg {
                    IntrinsicArg::Expr(inner) => Some(inner),
                    IntrinsicArg::Type(_) => None,
                })
                .collect();
            sibling_list_needs_legacy(&children)
        }
        ExprKind::Template(pieces) => {
            let children: Vec<&Expr> = pieces
                .iter()
                .filter_map(|piece| match piece {
                    TemplatePiece::Placeholder(inner) => Some(inner),
                    TemplatePiece::Literal(_) => None,
                })
                .collect();
            sibling_list_needs_legacy(&children)
        }
        _ => false,
    }
}

/// True when an initializer expression contains a runtime-checked operation.
fn expr_has_runtime_check(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Index { .. } => true,
        ExprKind::Binary {
            op: BinaryOp::Div | BinaryOp::Rem,
            ..
        } => true,
        ExprKind::Cast { .. } | ExprKind::RawCast { .. } => true,
        ExprKind::Unary { operand, .. } | ExprKind::Unsafe(operand) => {
            expr_has_runtime_check(operand)
        }
        ExprKind::Binary { left, right, .. } => {
            expr_has_runtime_check(left) || expr_has_runtime_check(right)
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            expr_has_runtime_check(condition)
                || expr_has_runtime_check(then_value)
                || expr_has_runtime_check(else_value)
        }
        ExprKind::Member { base, .. } => expr_has_runtime_check(base),
        ExprKind::Call { callee, args, .. } => {
            expr_has_runtime_check(callee)
                || args.iter().any(|arg| expr_has_runtime_check(&arg.value))
        }
        ExprKind::StructLiteral { fields, .. } => {
            fields.iter().any(|field| expr_has_runtime_check(&field.value))
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().any(expr_has_runtime_check)
                || fill.as_deref().is_some_and(expr_has_runtime_check)
        }
        ExprKind::IntrinsicCall { args, .. } => args.iter().any(|arg| match arg {
            IntrinsicArg::Expr(inner) => expr_has_runtime_check(inner),
            IntrinsicArg::Type(_) => false,
        }),
        ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
            TemplatePiece::Placeholder(inner) => expr_has_runtime_check(inner),
            TemplatePiece::Literal(_) => false,
        }),
        _ => false,
    }
}

/// True when an initializer expression may run a user-visible effect.
fn expr_may_have_effect(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Call { .. } => true,
        ExprKind::IntrinsicCall { .. } => true,
        ExprKind::Lambda { .. } => false,
        ExprKind::Unary { op, operand } => {
            op.is_update() || expr_may_have_effect(operand)
        }
        ExprKind::Cast { value, .. }
        | ExprKind::RawCast { value, .. }
        | ExprKind::Unsafe(value) => expr_may_have_effect(value),
        ExprKind::Binary { left, right, .. } => {
            expr_may_have_effect(left) || expr_may_have_effect(right)
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            expr_may_have_effect(condition)
                || expr_may_have_effect(then_value)
                || expr_may_have_effect(else_value)
        }
        ExprKind::Member { base, .. } => expr_may_have_effect(base),
        ExprKind::Index { base, index } => {
            expr_may_have_effect(base) || expr_may_have_effect(index)
        }
        ExprKind::StructLiteral { fields, .. } => {
            fields.iter().any(|field| expr_may_have_effect(&field.value))
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().any(expr_may_have_effect)
                || fill.as_deref().is_some_and(expr_may_have_effect)
        }
        ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
            TemplatePiece::Placeholder(inner) => expr_may_have_effect(inner),
            TemplatePiece::Literal(_) => false,
        }),
        _ => false,
    }
}
