//! Module-initializer write, read and null checks.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Reports the write-mutability errors a module initializer carries.
    ///
    /// A module initializer has no enclosing body, so the statement path's
    /// checks never see it: a write through a `const` module binding or an
    /// element of an immutable view is judged here with the same rules and
    /// messages the function path reports. Only updates and assignments are
    /// judged, and a lambda body is skipped because the lift checks it with
    /// the ordinary body rules.
    pub(in crate::own) fn check_initializer_writes(&mut self, values: &'a [&'a Expr]) {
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
    pub(super) fn initializer_call_params(&self, callee: &Expr, type_args: &[crate::ast::Type]) -> Option<Vec<Ty>> {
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
    pub(in crate::own) fn check_initializer_reads(&mut self, value: &'a Expr) {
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
                            .shown_callee(callee)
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

    pub(in crate::own) fn check_initializer_nulls(&mut self, expected: &Ty, value: &'a Expr) {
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
    pub(super) fn check_initializer_write_target(&mut self, expr: &'a Expr) {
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
    pub(super) fn walk_initializer_writes(&mut self, expr: &'a Expr) {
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
}
