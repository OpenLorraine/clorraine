//! Ownership decisions of module initializers.
//!
//! A module-level binding has no lowered function body: each initializer
//! expression is evaluated by the module's init function. Every value it
//! makes is concrete, because a module-level binding is never generic. The
//! plan records, per initializer, whether the destination keeps its storage
//! for the program (a view destination retains what its initializer owns),
//! whether the initializer's owners live to the end of the init function,
//! and, for every expression occurrence, its concrete type and how a value
//! of it is released, plus the declared modes of every named call's
//! arguments, which decide whether an argument is adopted or released.

use std::collections::BTreeMap;

use super::recipes::{self, RecipeId, RecipeTable};
use crate::ast::{Expr, ExprKind, Item, Mode};
use crate::load::{Loaded, Module};
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::types::Ty;

/// One expression of an initializer.
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    /// The expression's concrete type.
    pub ty: Ty,
    /// How a value of the type is released, or `None` when it owns nothing.
    pub release: Option<RecipeId>,
    /// The declared modes of a named call's arguments, receiver first for a
    /// dot call, when the callee is a declared function.
    pub modes: Option<Vec<Mode>>,
}

/// The ownership decisions of one module-level binding's initializer.
#[derive(Clone, Debug)]
pub struct InitializerPlan {
    /// The module the binding is declared in.
    pub module: String,
    /// The binding's name.
    pub global: String,
    /// True when the destination keeps view storage, so the values the
    /// initializer owns are retained for the program instead of released.
    pub retains: bool,
    /// True when the initializer's owners are released at the end of the init
    /// function rather than right after its own store.
    pub keeps_owners: bool,
    occurrences: BTreeMap<usize, Occurrence>,
}

impl InitializerPlan {
    /// The decision for one expression of the initializer.
    pub fn occurrence(&self, expr: &Expr) -> Option<&Occurrence> {
        self.occurrences.get(&(expr as *const Expr as usize))
    }

    /// Every occurrence the plan holds.
    pub fn occurrences(&self) -> impl Iterator<Item = &Occurrence> {
        self.occurrences.values()
    }
}

/// Plans every module-level initializer, in module and item order.
///
/// # Errors
///
/// A handle released in an initializer whose deleter cannot be named is a
/// planning error naming the module and the binding.
pub(super) fn plan(
    loaded: &Loaded,
    sema: &SemaOutput,
    ownership: &OwnershipOutput,
    builder: &recipes::Builder<'_>,
    table: &mut RecipeTable,
) -> Result<Vec<InitializerPlan>, super::PlanningError> {
    let mut plans = Vec::new();
    for module in loaded.modules.values() {
        for item in &module.items {
            let (name, value) = match item {
                Item::GlobalLet(decl) => (&decl.name, &decl.value),
                Item::GlobalConst(decl) => (&decl.name, &decl.value),
                _ => continue,
            };
            let global = sema.table.global(&module.name, name).cloned().unwrap_or_else(Ty::unknown);
            let retains = sema.table.stores_view_storage(&global);
            let keeps_owners = retains
                || ownership.launders_view_pointers
                || global.is_unknown()
                || sema.table.is_lend_capable(&global);
            let mut occurrences = BTreeMap::new();
            let mut stack = vec![value];
            while let Some(expr) = stack.pop() {
                let ty = sema.expr_types.get(&(expr as *const Expr as usize)).cloned().unwrap_or_else(Ty::unknown);
                let release = if ty.is_unknown() || crate::types::contains_param(&ty) {
                    None
                } else if recipes::needs_release(&sema.table, &ty) {
                    let recipe = builder.recipe(table, &ty);
                    if let Some(handle) = table.missing_deleter.take() {
                        return Err(super::PlanningError {
                            function: format!("{}::{name} (initializer)", module.name),
                            site: None,
                            message: format!("the handle {handle} has no deleter to release it with"),
                        });
                    }
                    recipe
                } else {
                    None
                };
                let modes = match &expr.kind {
                    ExprKind::Call { callee, .. } => callee_modes(loaded, module, callee),
                    _ => None,
                };
                occurrences.insert(expr as *const Expr as usize, Occurrence { ty, release, modes });
                crate::own::for_each_child(expr, |child| stack.push(child));
            }
            plans.push(InitializerPlan {
                module: module.name.clone(),
                global: name.clone(),
                retains,
                keeps_owners,
                occurrences,
            });
        }
    }
    Ok(plans)
}

/// The declared parameter modes of a named callee: a function of the module
/// or one it imports.
fn callee_modes(loaded: &Loaded, module: &Module, callee: &Expr) -> Option<Vec<Mode>> {
    let ExprKind::Name(name) = &callee.kind else {
        return None;
    };
    let declared = |module: &Module, name: &str| {
        module.items.iter().find_map(|item| match item {
            Item::Func(decl) if decl.name == name => Some(decl.params.iter().map(|param| param.mode).collect()),
            _ => None,
        })
    };
    if let Some(modes) = declared(module, name) {
        return Some(modes);
    }
    let binding = module.import(name)?;
    declared(loaded.module(&binding.module)?, &binding.original)
}
