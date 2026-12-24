//! The function a dot call reaches without a scope.
//!
//! The checker picks the function of `x.f()` by the type of `x`. The later
//! stages look a call up by its name, so where that name alone could mean another
//! declaration, the call carries the function's full path. Function bodies,
//! generic bodies and module initializers ask this one rule.

use crate::ast::{Expr, ExprKind, QualifiedName};
use crate::init_graph::{module_path_len, resolve_global, resolve_name_global, GlobalRef};
use crate::load::{DeclKind, Loaded, Module};
use crate::sema::SemaOutput;
use crate::span::Span;
use crate::types::{Ty, TyKind, TypeTable};

/// The full path of the function that a dot call of `method` on `receiver`
/// reaches from `module`: an operation of the growable array, or a function the
/// module of the receiver's type exports.
///
/// The checker asks in this order: a field, the array's operations, a function in
/// scope, the type's module; an `ffi` function is never the one a dot call
/// reaches. A receiver whose type only an instance knows gets the exported
/// function that takes a struct of its own module, when there is one: a call gets
/// there by the type in no other case. With none or several, nothing here can
/// choose, and a name that nothing declares stops the C build before a wrong one
/// runs.
///
/// `None` when the call reaches something else, or when the name alone is enough:
/// no second module-level declaration and no import alias has it.
pub(crate) fn method_path(loaded: &Loaded, table: &TypeTable, module: &Module, receiver: &Ty, method: &str) -> Option<String> {
    let owner = match &receiver.kind {
        TyKind::Struct(name, _) => Some(name.as_str()),
        TyKind::Unknown | TyKind::Param(_) => None,
        _ => return None,
    };
    if name_is_enough(loaded, module, method) || table.instance_field(receiver, method).is_some() {
        return None;
    }
    let receives = |module: &str, name: &str| table.function(module, name).is_some_and(|signature| !signature.params.is_empty());
    let target = if owner == Some("Array") && receives("std.mem", method) {
        "std.mem"
    } else if receives(&module.name, method) || imports_receiver(module, method, &receives) {
        return None;
    } else {
        let exports = |module: &str| loaded.module_exports(module, method) && receives(module, method);
        match owner {
            Some(owner) => loaded.struct_module(owner).filter(|module| exports(module))?,
            None => {
                let exporters: Vec<&str> = loaded.modules.keys().map(String::as_str).filter(|module| exports(module)).collect();
                let takes_own = |module: &&str| {
                    let receiver = table.function(module, method).and_then(|signature| signature.params.first());
                    matches!(receiver.map(|ty| &ty.kind), Some(TyKind::Struct(name, _)) if loaded.struct_module(name) == Some(*module))
                };
                let undecided = !exporters.is_empty();
                let mut own = exporters.into_iter().filter(takes_own);
                match (own.next(), own.next()) {
                    (Some(module), None) => module,
                    _ if undecided => return Some(format!("$cl_undecided__{method}")),
                    _ => return None,
                }
            }
        }
    };
    (target != module.name).then(|| format!("{target}.{method}"))
}

/// The full path of the function a dot call reaches when its receiver is written
/// with its module (`lib.count.twice()`): the checker asks for a field, then the
/// module of the binding, and nothing else.
///
/// `segments` is the whole callee, with no local that shadows its head. `None`
/// when no module path leads it, or when the name alone is enough.
pub(crate) fn module_method_path(loaded: &Loaded, table: &TypeTable, module: &Module, segments: &[String]) -> Option<String> {
    let (method, receiver) = segments.split_last()?;
    if name_is_enough(loaded, module, method) {
        return None;
    }
    let target = receiver[..module_path_len(loaded, module, receiver)?].join(".");
    let ty = global_path_type(loaded, table, module, receiver)?;
    let reached = target == module.name || loaded.module_exports(&target, method);
    (reached && field_type(table, &ty, method).is_none() && table.function(&target, method).is_some()).then(|| format!("{target}.{method}"))
}

/// The full path of the function a dot call in a module initializer reaches, by
/// the rules of [`module_method_path`] and [`method_path`]: an initializer has no
/// locals, so nothing shadows the head of a path.
pub(crate) fn initializer_method_path(loaded: &Loaded, sema: &SemaOutput, module: &Module, callee: &Expr) -> Option<String> {
    match &callee.kind {
        ExprKind::Member { base, name } => {
            let receiver = sema.expr_types.get(&(&**base as *const Expr as usize))?;
            method_path(loaded, &sema.table, module, receiver, name)
        }
        ExprKind::Qualified(name) if module_path_len(loaded, module, &name.segments).is_none_or(|len| len + 1 < name.segments.len()) => {
            let (method, segments) = name.segments.split_last()?;
            module_method_path(loaded, &sema.table, module, &name.segments).or_else(|| {
                let receiver = initializer_path_type(loaded, &sema.table, module, segments)?;
                method_path(loaded, &sema.table, module, &receiver, method)
            })
        }
        _ => None,
    }
}

/// The type of a field a value's callee path can name: one of a struct, also
/// through a raw pointer to it.
pub(crate) fn field_type(table: &TypeTable, base: &Ty, field: &str) -> Option<Ty> {
    match &base.kind {
        TyKind::Struct(..) => table.instance_field(base, field),
        TyKind::Raw(inner) => field_type(table, inner, field),
        _ => None,
    }
}

/// The type of the receiver that `segments` names in a module initializer. Where
/// they spell a function of a module, a binding with the name of that module is
/// read: a function is no receiver.
pub(crate) fn initializer_path_type(loaded: &Loaded, table: &TypeTable, module: &Module, segments: &[String]) -> Option<Ty> {
    global_path_type(loaded, table, module, segments).or_else(|| {
        let (head, members) = segments.split_first()?;
        binding_member_type(table, &resolve_name_global(loaded, module, head)?, members)
    })
}

/// The type of the module binding, or the member of one, that `segments` names.
fn global_path_type(loaded: &Loaded, table: &TypeTable, module: &Module, segments: &[String]) -> Option<Ty> {
    let path = QualifiedName { segments: segments.to_vec(), span: Span::default() };
    let binding = resolve_global(loaded, module, &path)?;
    binding_member_type(table, &binding, &binding.fields)
}

/// The type of a member of a module binding: each step is a field, or a view's
/// `ptr` or `len`.
fn binding_member_type(table: &TypeTable, binding: &GlobalRef, members: &[String]) -> Option<Ty> {
    let declared = table.global(&binding.module, &binding.name)?.clone();
    let step = |ty: Ty, name: &String| field_type(table, &ty, name).or_else(|| crate::types::view_member_ty(&ty, name));
    members.iter().try_fold(declared, step)
}

/// True when an import binds `name` to a function that takes a receiver.
fn imports_receiver(module: &Module, name: &str, receives: &impl Fn(&str, &str) -> bool) -> bool {
    module.import(name).is_some_and(|binding| !binding.poisoned && receives(&binding.module, &binding.original))
}

/// True when at most one module gives `name` to a function, an `ffi` function or
/// a binding, and `module` does not import something else under it.
fn name_is_enough(loaded: &Loaded, module: &Module, name: &str) -> bool {
    let declares = |module: &&Module| {
        module.declares_ffi(name)
            || module.decl(name).is_some_and(|decl| matches!(decl.kind, DeclKind::Func | DeclKind::Global | DeclKind::Const))
    };
    let renamed = module.import(name).is_some_and(|binding| binding.original != name);
    !renamed && loaded.modules.values().filter(declares).count() <= 1
}
