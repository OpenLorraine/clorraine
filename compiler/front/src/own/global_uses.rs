//! Global value-use collection and take-view requirement records.

use super::*;

/// The declaration identity a take-view requirement and its call records share.
pub(super) fn function_identity(loaded: &Loaded, decl: &FuncDecl) -> String {
    for module in loaded.modules.values() {
        for item in &module.items {
            if let Item::Func(candidate) = item {
                if std::ptr::eq(candidate, decl) {
                    return format!("{}.{}", module.name, candidate.name);
                }
            }
        }
    }
    decl.name.clone()
}

/// A take parameter's view store that needs a call-site judgment.
#[derive(Clone, Debug)]
pub(super) struct TakeViewRequirement {
    pub(super) function: String,
    pub(super) parameter: String,
    pub(super) parameter_index: usize,
    pub(super) path: Vec<ir::Projection>,
    pub(super) span: Span,
}

/// One user-call argument seen while checking a caller body.
#[derive(Clone, Debug)]
pub(super) struct TakeCallArgument {
    pub(super) function: String,
    pub(super) parameter_index: usize,
    pub(super) arg_ty: Ty,
    pub(super) safe: bool,
}

/// Marks user functions used as values in module initializers.
///
/// The initializer walkers do not evaluate a function name as a call, so a
/// global `func` value would otherwise be invisible to the fail-closed check.
/// A call's own callee is skipped: only a function used as a value makes the
/// call form unknown.
pub(super) fn collect_global_value_uses(
    loaded: &Loaded,
    program: &ProgramInfo<'_>,
    out: &mut BTreeSet<String>,
) {
    for module in loaded.modules.values() {
        for item in &module.items {
            match item {
                Item::GlobalLet(decl) => {
                    collect_expr_value_uses(&decl.value, module, loaded, program, out)
                }
                Item::GlobalConst(decl) => {
                    collect_expr_value_uses(&decl.value, module, loaded, program, out)
                }
                _ => {}
            }
        }
    }
}

pub(super) fn collect_expr_value_uses(
    expr: &Expr,
    module: &crate::load::Module,
    loaded: &Loaded,
    program: &ProgramInfo<'_>,
    out: &mut BTreeSet<String>,
) {
    match &expr.kind {
        ExprKind::Name(name) => {
            if let Some(decl) = resolve_initializer_function(module, name, loaded, program) {
                out.insert(function_identity(loaded, decl));
            }
        }
        ExprKind::Qualified(name) => {
            let written = name.segments.join(".");
            if let Some(decl) = program.user_function(&written) {
                out.insert(function_identity(loaded, decl));
            }
        }
        ExprKind::Call { callee, args, .. } => {
            if !matches!(callee.kind, ExprKind::Name(_) | ExprKind::Qualified(_)) {
                collect_expr_value_uses(callee, module, loaded, program, out);
            }
            for arg in args {
                collect_expr_value_uses(&arg.value, module, loaded, program, out);
            }
        }
        ExprKind::Unary { operand, .. }
        | ExprKind::Cast { value: operand, .. }
        | ExprKind::RawCast { value: operand, .. }
        | ExprKind::Unsafe(operand) => {
            collect_expr_value_uses(operand, module, loaded, program, out)
        }
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => {
            collect_expr_value_uses(base, module, loaded, program, out);
            if let ExprKind::Index { index, .. } = &expr.kind {
                collect_expr_value_uses(index, module, loaded, program, out);
            }
        }
        ExprKind::Binary { left, right, .. } => {
            collect_expr_value_uses(left, module, loaded, program, out);
            collect_expr_value_uses(right, module, loaded, program, out);
        }
        ExprKind::Conditional {
            then_value,
            else_value,
            ..
        } => {
            collect_expr_value_uses(then_value, module, loaded, program, out);
            collect_expr_value_uses(else_value, module, loaded, program, out);
        }
        ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                collect_expr_value_uses(&field.value, module, loaded, program, out);
            }
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            for element in elements {
                collect_expr_value_uses(element, module, loaded, program, out);
            }
            if let Some(fill) = fill {
                collect_expr_value_uses(fill, module, loaded, program, out);
            }
        }
        _ => {}
    }
}

/// Resolves a function name in a module initializer's own scope.
///
/// A module-local declaration wins, then an import binding, then the
/// program-wide fallback. This matches the call checker's resolution order and
/// keeps a same-named function in another module from stealing the value-use
/// record.
pub(super) fn resolve_initializer_function<'a>(
    module: &'a crate::load::Module,
    name: &str,
    loaded: &'a Loaded,
    program: &ProgramInfo<'a>,
) -> Option<&'a FuncDecl> {
    if let Some(decl) = module.decl(name) {
        if decl.kind == crate::load::DeclKind::Func {
            return module.items.iter().find_map(|item| match item {
                Item::Func(function) if function.name == name => Some(function),
                _ => None,
            });
        }
        return None;
    }
    if let Some(binding) = module.import(name) {
        if binding.poisoned {
            return None;
        }
        return loaded
            .module(&binding.module)
            .and_then(|target| target.items.iter().find_map(|item| match item {
                Item::Func(function) if function.name == binding.original => Some(function),
                _ => None,
            }));
    }
    program.user_function(name)
}

/// True when the named path on an argument is a view leaf that can outlive a
/// call. The path resolves fields and elements from the argument type; a
/// `String` leaf is owned storage, so it does not qualify.
pub(super) fn take_path_is_view(
    table: &crate::types::TypeTable,
    arg_ty: &Ty,
    path: &[ir::Projection],
) -> bool {
    let mut current = arg_ty.clone();
    for step in path {
        current = match step {
            ir::Projection::Field(name) => match table.instance_field(&current, name) {
                Some(field) => field,
                None => return false,
            },
            ir::Projection::Element(_) | ir::Projection::ElementTemp(_) => {
                current.iterated_element()
            }
        };
    }
    is_view_like(&current)
}
