//! Returned views of array parameters that the function changes.
//!
//! A fixed array of duplicable elements is copied when a function is called, so
//! a function that changes such a parameter changes its own copy. A view of the
//! copy ends with the function. A function that leaves the parameter alone
//! returns a view of the caller's array.

use super::OwnershipOutput;
use crate::diag::{Diagnostic, Diagnostics};
use crate::ir::array_params::{self, passes_storage};
use crate::ir::concrete;
use crate::load::Loaded;
use crate::sema::SemaOutput;

/// Reports every return of a view that may name an array parameter which the
/// function changes.
///
/// A generic function is judged for each of its instances: at an element type
/// that owns, the parameter is the caller's array.
pub(super) fn check(loaded: &Loaded, sema: &SemaOutput, output: &OwnershipOutput, diagnostics: &mut Diagnostics) {
    let candidate = |function: &crate::ir::Function| {
        (sema.table.can_hold_ending_view(&function.ret)) && function.params.iter().any(|param| param.ty.is_fixed_array() || param.ty.is_param())
    };
    if diagnostics.error_count() > 0 || !output.functions.iter().any(candidate) {
        return;
    }
    let Ok(program) = concrete::prepare(loaded, sema, output) else {
        return;
    };
    let context = concrete::Context { types: &sema.table, lifted: output.monomorphization.lifted_specializations(), loaded: Some(loaded) };
    let functions = array_params::Program { functions: &output.functions, closures: &sema.closures };
    let mut reported = Vec::new();
    for body in program.bodies() {
        let graph = &output.functions[body.function()];
        let array = body.param_types().iter().any(|ty| passes_storage(&sema.table, ty));
        if !array || !sema.table.can_hold_ending_view(body.return_type()) {
            continue;
        }
        let used = array_params::of(&functions, &concrete::slots_of(body, &context, graph), body);
        for (name, span) in &used.returned {
            let ty = graph.params.iter().zip(body.param_types()).find(|(param, _)| param.name == *name).map(|(_, ty)| ty);
            if used.changes(name) && ty.is_some_and(|ty| passes_storage(&sema.table, ty)) && !reported.contains(&(name.clone(), *span)) {
                diagnostics.push(
                    Diagnostic::error("E10030", format!("borrow of '{name}' does not live long enough"), *span).with_help("finish the use before the owner's scope ends"),
                );
                reported.push((name.clone(), *span));
            }
        }
    }
}
