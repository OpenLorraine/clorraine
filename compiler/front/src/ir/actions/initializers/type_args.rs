//! The type arguments a module initializer's calls instantiate their callee
//! with.
//!
//! A call that writes no type arguments to a generic declared function
//! instantiates it with arguments inferred from the call's argument types
//! (a dot receiver first) against the callee's declared parameters, read in
//! the initializer's module, exactly as a body call's inference does. A call
//! through a func-typed value names no declaration and infers nothing.

use crate::ast::{Expr, ExprKind};
use crate::load::{Loaded, Module};
use crate::sema::SemaOutput;
use crate::span::Span;
use crate::types::{Ty, TyKind};

/// The inferred type arguments of every call of the initializer `value`
/// that writes none, by the call's span.
pub(super) fn inferred(loaded: &Loaded, sema: &SemaOutput, module: &Module, value: &Expr) -> Vec<(Span, Vec<Ty>)> {
    let mut found = Vec::new();
    visit(loaded, sema, module, value, &mut found);
    found
}

fn visit(loaded: &Loaded, sema: &SemaOutput, module: &Module, expr: &Expr, found: &mut Vec<(Span, Vec<Ty>)>) {
    if let ExprKind::Call { callee, type_args, args } = &expr.kind {
        if type_args.is_empty() && !callable(loaded, sema, module, callee) {
            let args = call_args(loaded, sema, module, callee, args);
            if !args.is_empty() {
                found.push((expr.span, args));
            }
        }
    }
    crate::own::for_each_child(expr, |child| visit(loaded, sema, module, child, found));
}

/// The type `sema` gave an expression.
fn type_of(sema: &SemaOutput, expr: &Expr) -> Option<Ty> {
    sema.expr_types.get(&(expr as *const Expr as usize)).cloned()
}

/// True when the callee is a func-typed value: a module binding, a field of
/// one, or a member or element read of that type.
fn callable(loaded: &Loaded, sema: &SemaOutput, module: &Module, callee: &Expr) -> bool {
    let global = match &callee.kind {
        ExprKind::Name(name) => crate::init_graph::resolve_name_global(loaded, module, name),
        ExprKind::Qualified(name) => crate::init_graph::resolve_global(loaded, module, name),
        ExprKind::Member { .. } | ExprKind::Index { .. } => {
            return type_of(sema, callee).is_some_and(|ty| matches!(ty.kind, TyKind::Func(_)));
        }
        _ => return false,
    };
    global.is_some_and(|global| {
        let declared = sema.table.global(&global.module, &global.name).cloned();
        let ty = global.fields.iter().fold(declared, |ty, field| ty.and_then(|ty| sema.table.instance_field(&ty, field)));
        ty.is_some_and(|ty| matches!(ty.kind, TyKind::Func(_)))
    })
}

/// The type of a dot callee's receiver: the base of a member spelling, or
/// the binding a qualified spelling's leading segments read.
fn receiver(loaded: &Loaded, sema: &SemaOutput, module: &Module, callee: &Expr) -> Option<Ty> {
    match &callee.kind {
        ExprKind::Member { base, .. } => Some(type_of(sema, base).unwrap_or_else(Ty::unknown)),
        ExprKind::Qualified(name) if name.segments.len() >= 2 => {
            let segments = &name.segments[..name.segments.len() - 1];
            if crate::init_graph::module_path_len(loaded, module, &name.segments) == Some(segments.len()) {
                return None;
            }
            let path = crate::ast::QualifiedName { segments: segments.to_vec(), span: Span::default() };
            let global = crate::init_graph::resolve_global(loaded, module, &path)?;
            let declared = sema.table.global(&global.module, &global.name).cloned().unwrap_or_else(Ty::unknown);
            Some(global.fields.iter().fold(declared, |ty, field| sema.table.instance_field(&ty, field).unwrap_or_else(Ty::unknown)))
        }
        _ => None,
    }
}

/// The inferred type arguments of one call, or none when the callee is not
/// a generic declared function or an argument has no type.
fn call_args(loaded: &Loaded, sema: &SemaOutput, module: &Module, callee: &Expr, args: &[crate::ast::Arg]) -> Vec<Ty> {
    let receiver = receiver(loaded, sema, module, callee);
    let simple = match &callee.kind {
        ExprKind::Name(name) => Some(name.clone()),
        ExprKind::Qualified(name) => name.segments.last().cloned(),
        ExprKind::Member { name, .. } => Some(name.clone()),
        _ => None,
    };
    let name = match (&receiver, &callee.kind) {
        (None, ExprKind::Qualified(path)) if path.segments.len() >= 2 => path.segments.join("."),
        (Some(receiver), _) => {
            let method = simple.unwrap_or_default();
            crate::own::methods::method_path(loaded, &sema.table, module, receiver, &method).unwrap_or(method)
        }
        _ => simple.unwrap_or_default(),
    };
    let Some((_, decl)) = crate::ir::concrete::resolve_callee(loaded, &module.name, &name) else {
        return Vec::new();
    };
    if decl.type_params.is_empty() {
        return Vec::new();
    }
    let declared: Vec<String> = decl.type_params.iter().map(|param| param.name.clone()).collect();
    let params: Vec<Ty> = decl
        .params
        .iter()
        .map(|param| crate::types::resolve_ty_folded(&param.ty, &declared, &sema.table, module, loaded))
        .collect();
    let mut arg_types: Vec<Ty> = receiver.into_iter().collect();
    for arg in args {
        let Some(ty) = type_of(sema, &arg.value) else {
            return Vec::new();
        };
        arg_types.push(ty);
    }
    crate::sema::call::infer_type_args(&declared, &params, &arg_types).unwrap_or_default()
}
