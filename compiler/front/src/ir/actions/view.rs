//! The backend's view of a program's plan.
//!
//! The backend reads the plan of each body and initializer, the owners each
//! module releases, the recipe an operation, record or helper names by its
//! id, and the helpers to write. The view lists no recipes, and a helper is
//! reached only through the plan's helper inventory or the recipe that
//! names it, never by a key the backend builds, so the backend cannot look
//! up how, or whether, a type is released: it spells only what the plan
//! names.

use super::{
    ActionPlan, BodyPlan, ClosurePlan, DiscardForm, HelperFamily, HelperKey, HookPlan, InitMove,
    InitializerPlan, MovePlan, ParameterForms, Recipe, RecipeId, RecipeKind, SlotId,
};
use crate::ir::concrete::OperandSite;
use crate::types::Ty;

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

    /// The body plan of the IR-lowered initializer of `module`, when present.
    pub fn initializer_body(&self, module: &str) -> Option<&'a BodyPlan> {
        self.0.initializer_body(module)
    }

    /// The move fact at `site` of the prepared body with index `body`.
    pub fn move_plan(&self, body: usize, site: &OperandSite) -> Option<&'a MovePlan> {
        self.0.bodies().get(body)?.move_plan(site)
    }

    /// The discard form at `site` of the prepared body with index `body`.
    pub fn discard_form(&self, body: usize, site: &OperandSite) -> Option<DiscardForm> {
        self.0.bodies().get(body)?.discard_form(site)
    }

    /// The move fact recorded for an initializer occurrence or owner slot.
    pub fn initializer_move(
        &self,
        module: &str,
        global: &str,
        occurrence: u32,
        slot: Option<&SlotId>,
    ) -> Option<&'a InitMove> {
        self.0
            .initializers()
            .iter()
            .find(|init| init.module == module && init.global == global)?
            .move_at(occurrence, slot)
    }

    /// The owners the initialization of `module` releases when it ends.
    pub fn module_releases(&self, module: &str) -> &'a [SlotId] {
        self.0.module_releases(module)
    }

    /// The recipe `id` names; an id the plan never named is a compiler
    /// defect.
    pub fn recipe(&self, id: RecipeId) -> RecipeView<'a> {
        let recipe = self
            .0
            .recipes()
            .get(id.index() as usize)
            .unwrap_or_else(|| panic!("internal compiler error: recipe {} is not in the plan", id.index()));
        RecipeView { plan: self.0, recipe }
    }

    /// The generated release helpers: structs first, then fixed arrays, each
    /// family in type-key order.
    pub fn helpers(&self) -> Vec<HelperRef<'a>> {
        self.0.helpers().iter().map(|key| HelperRef { plan: self.0, key }).collect()
    }

    /// The box recipe of every boxed element type the program names.
    pub fn box_helpers(&self) -> &'a [RecipeId] {
        self.0.box_helpers()
    }

    /// The planned synchronous FFI hook wrappers, in lowering order.
    pub fn hooks(&self) -> &'a [HookPlan] {
        self.0.hooks()
    }

    /// The planned capturing closure site `site`, when the program has one.
    pub fn closure(&self, site: usize) -> Option<&'a ClosurePlan> {
        self.0.closure(site)
    }
}

/// One recipe of the plan: how a value of one concrete type is released.
#[derive(Clone, Copy)]
pub struct RecipeView<'a> {
    plan: &'a ActionPlan,
    recipe: &'a Recipe,
}

impl<'a> RecipeView<'a> {
    /// The concrete type, as the release spells it.
    pub fn ty(&self) -> &'a Ty {
        &self.recipe.ty
    }

    /// The work.
    pub fn kind(&self) -> &'a RecipeKind {
        &self.recipe.kind
    }

    /// True when the inline release has a C expression form.
    pub fn expression(&self) -> bool {
        self.recipe.expression
    }

    /// The generated helper the release calls, when it has one.
    pub fn helper(&self) -> Option<HelperRef<'a>> {
        self.recipe.helper.as_ref().map(|key| HelperRef { plan: self.plan, key })
    }
}

/// One generated release helper the plan names. The backend receives it
/// from the helper inventory or from the recipe that calls it, and reads
/// what it spells.
#[derive(Clone, Copy)]
pub struct HelperRef<'a> {
    plan: &'a ActionPlan,
    key: &'a HelperKey,
}

impl<'a> HelperRef<'a> {
    /// The helper's family.
    pub fn family(&self) -> HelperFamily {
        self.key.family
    }

    /// The type key the helper is named with.
    pub fn key(&self) -> &'a str {
        &self.key.key
    }

    /// The recipe the helper's body spells.
    pub fn recipe(&self) -> RecipeId {
        self.plan.helper_recipe(self.key).unwrap_or_else(|| panic!("internal compiler error: helper {} has no recipe", self.key.key))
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
