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
                    if !Self::simple_initializer(&decl.value) {
                        return None;
                    }
                    let ty = self
                        .sema
                        .table
                        .global(&module.name, &decl.name)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                    if ty.is_unknown() {
                        return None;
                    }
                    entries.push((decl.name.clone(), &decl.value, ty));
                }
                Item::GlobalConst(decl) => {
                    if !Self::simple_initializer(&decl.value) {
                        return None;
                    }
                    let ty = self
                        .sema
                        .table
                        .global(&module.name, &decl.name)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                    if ty.is_unknown() {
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
        let scope = self.push_scope(module.decl_span);
        for (name, value, ty) in entries {
            self.current_span = value.span;
            let lowered = self.lower_value(value);
            let target = Place::global(ir::GlobalId::new(&module.name, &name)).with_type(ty);
            self.emit(Statement::Assign {
                target,
                value: lowered,
            });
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
        Some(function)
    }

    /// True when an initializer lowers without side effects or planned checks.
    ///
    /// Literals, module-level reads, pure unary operators, and binary
    /// operators other than division and remainder produce only a value in
    /// the IR body, so the simple initializer renderer can emit them from a
    /// single global store.
    fn simple_initializer(expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Int(_, _)
            | ExprKind::Float(_)
            | ExprKind::Char(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Str(_)
            | ExprKind::Name(_)
            | ExprKind::Qualified(_) => true,
            ExprKind::Unary { op, operand } => {
                matches!(op, UnaryOp::Not | UnaryOp::BitNot | UnaryOp::Neg)
                    && Self::simple_initializer(operand)
            }
            ExprKind::Binary { op, left, right } => {
                !matches!(op, BinaryOp::Div | BinaryOp::Rem)
                    && Self::simple_initializer(left)
                    && Self::simple_initializer(right)
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                Self::simple_initializer(condition)
                    && Self::simple_initializer(then_value)
                    && Self::simple_initializer(else_value)
            }
            ExprKind::Unsafe(inner) => Self::simple_initializer(inner),
            ExprKind::Template(pieces) => pieces
                .iter()
                .all(|piece| matches!(piece, TemplatePiece::Literal(_))),
            ExprKind::IntrinsicCall { name, args }
                if name == "sizeof" || name == "offsetof" =>
            {
                args.iter().all(|arg| match arg {
                    IntrinsicArg::Expr(inner) => Self::simple_initializer(inner),
                    IntrinsicArg::Type(_) => true,
                })
            }
            _ => false,
        }
    }
}
