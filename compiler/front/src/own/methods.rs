//! The function a dot call reaches without a scope.
//!
//! The checker picks the function of `x.f()` by the type of `x`. The later
//! stages look a call up by its name, so where that name alone could mean another
//! declaration, the call carries the function's full path. Function bodies,
//! generic bodies and module initializers ask this one rule.

use crate::load::{DeclKind, Loaded, Module};
use crate::types::{Ty, TyKind, TypeTable};

/// The full path of the function that a dot call of `method` on `receiver`
/// reaches from `module`: an operation of the growable array, or a function the
/// module of the receiver's type exports.
///
/// The checker asks in this order: a field, the array's operations, a function in
/// scope, the type's module; an `ffi` function is never the one a dot call
/// reaches. A receiver whose type only an instance knows gets the first exported
/// function of the name: at an instance of another module's type the C compiler
/// rejects the argument, where a name looked up by scope could run an unrelated
/// function.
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
            None => loaded.modules.keys().map(String::as_str).find(|module| exports(module))?,
        }
    };
    (target != module.name).then(|| format!("{target}.{method}"))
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
