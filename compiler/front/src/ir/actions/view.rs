//! The backend's view of a program's plan.
//!
//! The backend reads the plan of each body and initializer, the owners each
//! module releases, the recipe an operation, record or helper names by its
//! id, and the helpers to write. The view lists no recipes, so the backend
//! cannot look up how, or whether, a type is released: it spells only what
//! the plan names.

use super::{ActionPlan, BodyPlan, HelperKey, InitializerPlan, ParameterForms, Recipe, RecipeId, SlotId};

/// A program's plan as the backend reads it.
#[derive(Clone, Copy)]
pub struct PlanView<'a>(&'a ActionPlan);

impl<'a> PlanView<'a> {
    /// One body plan per prepared body, in the same order.
    pub fn bodies(&self) -> &'a [BodyPlan] {
        self.0.bodies()
    }

    /// The passing form of any formal the program spells.
    pub fn forms(&self) -> &'a ParameterForms {
        self.0.forms()
    }

    /// The plan of every module-level initializer, in initialization order.
    pub fn initializers(&self) -> &'a [InitializerPlan] {
        self.0.initializers()
    }

    /// The owners the initialization of `module` releases when it ends.
    pub fn module_releases(&self, module: &str) -> &'a [SlotId] {
        self.0.module_releases(module)
    }

    /// The recipe `id` names; an id the plan never named is a compiler
    /// defect.
    pub fn recipe(&self, id: RecipeId) -> &'a Recipe {
        self.0
            .recipes()
            .get(id.0 as usize)
            .unwrap_or_else(|| panic!("internal compiler error: recipe {} is not in the plan", id.0))
    }

    /// The generated release helpers: structs first, then fixed arrays, each
    /// family in type-key order.
    pub fn helpers(&self) -> &'a [HelperKey] {
        self.0.helpers()
    }

    /// The recipe the helper `key` spells.
    pub fn helper_recipe(&self, key: &HelperKey) -> Option<RecipeId> {
        self.0.helper_recipe(key)
    }

    /// The box recipe of every boxed element type the program names.
    pub fn box_helpers(&self) -> &'a [RecipeId] {
        self.0.box_helpers()
    }
}

/// A plan the backend's test support made itself, read through its view.
pub struct OwnedPlan(ActionPlan);

impl OwnedPlan {
    /// The plan's view.
    pub fn view(&self) -> PlanView<'_> {
        PlanView(&self.0)
    }
}

impl ActionPlan {
    /// The view the backend reads the plan through.
    pub fn for_backend(&self) -> PlanView<'_> {
        PlanView(self)
    }

    /// The plan, owned by a holder whose view the backend reads.
    pub fn into_owned_view(self) -> OwnedPlan {
        OwnedPlan(self)
    }
}
