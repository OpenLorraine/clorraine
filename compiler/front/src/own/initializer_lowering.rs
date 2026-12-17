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
    /// Literals, module-level reads, pure unary operators, binary operators
    /// other than division and remainder, pure conditionals, target
    /// expressions, and literal templates produce only a value in the IR
    /// body. Struct and array literals are allowed when their fields and
    /// elements use those same pure forms without place reads, so their
    /// stores cannot move an existing owner.
    fn simple_initializer(expr: &Expr) -> bool {
        Self::simple_value(expr, true)
    }

    /// Whether `expr` is a simple initializer, optionally rejecting place
    /// reads inside aggregate literals.
    fn simple_value(expr: &Expr, allow_places: bool) -> bool {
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
                    && Self::simple_value(operand, allow_places)
            }
            ExprKind::Binary { op, left, right } => {
                !matches!(op, BinaryOp::Div | BinaryOp::Rem)
                    && Self::simple_value(left, allow_places)
                    && Self::simple_value(right, allow_places)
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                Self::simple_value(condition, allow_places)
                    && Self::simple_value(then_value, allow_places)
                    && Self::simple_value(else_value, allow_places)
            }
            ExprKind::Unsafe(inner) => Self::simple_value(inner, allow_places),
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                Self::simple_value(value, allow_places)
            }
            ExprKind::Template(pieces) => pieces
                .iter()
                .all(|piece| matches!(piece, TemplatePiece::Literal(_))),
            ExprKind::IntrinsicCall { name, args }
                if name == "sizeof" || name == "offsetof" =>
            {
                args.iter().all(|arg| match arg {
                    IntrinsicArg::Expr(inner) => Self::simple_value(inner, allow_places),
                    IntrinsicArg::Type(_) => true,
                })
            }
            ExprKind::StructLiteral { fields, .. } => fields
                .iter()
                .all(|field| Self::simple_value(&field.value, false)),
            ExprKind::ArrayLiteral { elements, fill } => {
                elements
                    .iter()
                    .all(|element| Self::simple_value(element, false))
                    && fill
                        .as_deref()
                        .is_none_or(|fill| Self::simple_value(fill, false))
            }
            _ => false,
        }
    }
}
