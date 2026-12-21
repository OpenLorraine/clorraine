//! Wrappers over emitter internals for the `clc` crate's tests.
//!
//! Tests that drive the front-end pipeline, or build inputs the facade does
//! not expose (a type table, hand-built IR), live in the `clc` crate. They
//! reach the emitter only through these functions, which take facade views
//! and return plain data, so no emitter type or method crosses the crate.

use clc_front::backend::ir::{ParameterForms, PlanView, RecipeId, RecipeKind};
use clc_front::backend::profile::Profile;
use clc_front::backend::types::Ty;
use clc_front::backend::{Lowered, Reports, Types};

use super::Emitter;

/// The C type of `ty`.
pub fn c_type(ty: &Ty, types: Types<'_>) -> String {
    super::types::c_type(ty, spelling(types))
}

/// The C declaration of `name` with type `ty`.
pub fn declarator(ty: &Ty, name: &str, types: Types<'_>) -> String {
    super::types::declarator(ty, name, spelling(types))
}

/// The forms of a program that lends no struct in place: these helpers spell
/// types outside a planned program.
static NO_FORMS: ParameterForms = ParameterForms::new();

/// The spelling context of `types` outside a planned program.
fn spelling(types: Types<'_>) -> super::types::Spelling<'_> {
    super::types::Spelling { table: types, forms: &NO_FORMS }
}

/// The expression form of the release `recipe` of `plan` for a value held
/// in `place`, for each queried recipe; `None` where the recipe has none or
/// no recipe is given.
pub fn drop_expr_texts(
    program: Lowered<'_>,
    plan: PlanView<'_>,
    profile: Profile,
    reports: Reports<'_>,
    place: &str,
    recipes: &[Option<RecipeId>],
) -> Vec<Option<String>> {
    let emitter = planned(program, plan, profile, reports);
    recipes.iter().map(|recipe| emitter.release_expr_text(place, (*recipe)?)).collect()
}

/// The keys of the struct and fixed-array release helpers the program's
/// ordinary or forced plan names.
pub fn planned_drop_helpers(program: Lowered<'_>, profile: Profile, reports: Reports<'_>, forced: bool) -> (Vec<String>, Vec<String>) {
    let Some(plan) = program.action_plan(forced) else {
        return (Vec::new(), Vec::new());
    };
    let emitter = planned(program, plan.view(), profile, reports);
    let (structs, arrays) = emitter.planned_drop_helpers();
    (structs.into_iter().map(|(key, _)| key).collect(), arrays.into_iter().map(|(key, _)| key).collect())
}

/// The struct definitions the unit emits, in the order it emits them, each
/// with the structs it must follow.
pub fn ordered_struct_units(program: Lowered<'_>, profile: Profile, reports: Reports<'_>) -> Vec<(String, Vec<String>)> {
    let emitter = Emitter::new(program, &[], &[], None, &NO_FORMS, profile, reports);
    super::program::struct_units::order_struct_units(emitter.unordered_struct_units())
        .into_iter()
        .map(|unit| (unit.symbol, unit.deps))
        .collect()
}

/// An emitter that spells the releases of `plan`.
///
/// The emitter writes no body, so it is given none.
fn planned<'a>(program: Lowered<'a>, plan: PlanView<'a>, profile: Profile, reports: Reports<'a>) -> Emitter<'a> {
    Emitter::new(program, &[], &[], Some(plan), &NO_FORMS, profile, reports)
}

impl Emitter<'_> {
    /// Renders the null-safe release `id` of a C lvalue as an expression.
    ///
    /// A release that must embed inside an expression — a conditional arm
    /// evaluated on its selected path — cannot be a statement. A handle
    /// becomes `(x ? (deleter(x), x = NULL) : 0)`; a fixed array joins its
    /// element releases with commas; a struct joins its owned fields. Returns
    /// `None` when the recipe has no expression form (a growable array's
    /// element loop), so the caller leaves the value as it is.
    fn release_expr_text(&self, c_name: &str, id: RecipeId) -> Option<String> {
        let recipe = self.recipe(id);
        if !recipe.expression() {
            return None;
        }
        if let Some(call) = super::drop::helper_call(c_name, recipe) {
            return Some(call);
        }
        match recipe.kind() {
            RecipeKind::Handle { deleter } => {
                let deleter = self.deleter_symbol(deleter);
                let null = self.null_literal();
                Some(format!(
                    "({c_name} ? ({deleter}({c_name}), {c_name} = {null}) : 0)"
                ))
            }
            RecipeKind::Box { .. } => {
                let helper = super::drop::box_helper(recipe);
                let null = self.null_literal();
                Some(format!(
                    "({c_name} ? ({helper}({c_name}), {c_name} = {null}) : 0)"
                ))
            }
            RecipeKind::FixedArray { extents, element, .. } => {
                self.fixed_array_release_expr(c_name, *element, extents)
            }
            RecipeKind::Growable { element: Some(_), .. } => None,
            RecipeKind::Growable { element: None, buffer, .. } => {
                let RecipeKind::Handle { deleter } = self.recipe(*buffer).kind() else {
                    return None;
                };
                let data = format!("{c_name}.data");
                let deleter = self.deleter_symbol(deleter);
                let null = self.null_literal();
                Some(format!(
                    "({data} ? ({deleter}({data}), {data} = {null}, {c_name}.count = 0) : 0)"
                ))
            }
            RecipeKind::Struct { fields, .. } => {
                let mut parts = Vec::new();
                for (field, recipe) in fields {
                    let base = super::drop::suffix_base(c_name);
                    parts.push(self.release_expr_text(
                        &format!("{base}.{}", super::member_c_name(field)),
                        *recipe,
                    )?);
                }
                if parts.is_empty() {
                    Some("0".to_owned())
                } else {
                    Some(parts.join(", "))
                }
            }
        }
    }

    /// Renders the element releases of a fixed array as one comma expression.
    fn fixed_array_release_expr(&self, c_name: &str, element: RecipeId, extents: &[usize]) -> Option<String> {
        match extents.split_first() {
            None => self.release_expr_text(c_name, element),
            Some((head, tail)) => {
                let mut parts = Vec::new();
                for index in 0..*head {
                    let base = super::drop::suffix_base(c_name);
                    parts.push(self.fixed_array_release_expr(
                        &format!("{base}[{index}]"),
                        element,
                        tail,
                    )?);
                }
                Some(parts.join(", "))
            }
        }
    }
}
