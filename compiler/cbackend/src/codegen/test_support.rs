//! Wrappers over emitter internals for the `clc` crate's tests.
//!
//! Tests that drive the front-end pipeline, or build inputs the facade does
//! not expose (a type table, hand-built IR), live in the `clc` crate. They
//! reach the emitter only through these functions, which take facade views
//! and return plain data, so no emitter type or method crosses the crate.

use clc_front::backend::ir::{ActionPlan, ParameterForms, RecipeId};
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

/// The expression form that releases a value of each queried type held in
/// `place`, spelled from the recipes of the program's forced or ordinary
/// plan; `None` where the recipe has none or the plan built none.
///
/// The query names types, so each is matched against the plan's own recipe
/// list here; the emitter itself only spells the recipes planned operations
/// name.
pub fn drop_expr_texts(
    program: Lowered<'_>,
    profile: Profile,
    reports: Reports<'_>,
    forced: bool,
    place: &str,
    types: &[Ty],
) -> Vec<Option<String>> {
    let Some(plan) = program.action_plan(forced) else {
        return vec![None; types.len()];
    };
    let emitter = planned(program, &plan, profile, reports);
    let recipes = plan.recipes();
    let find = |ty: &Ty| recipes.iter().position(|recipe| recipe.ty == *ty);
    types
        .iter()
        .map(|ty| {
            let plain = Ty { kind: ty.kind.clone(), nullable: false };
            let id = find(ty).or_else(|| find(&plain))?;
            emitter.release_expr_text(place, RecipeId(u32::try_from(id).ok()?))
        })
        .collect()
}

/// The keys of the struct and fixed-array release helpers the program's
/// ordinary or forced plan names.
pub fn planned_drop_helpers(program: Lowered<'_>, profile: Profile, reports: Reports<'_>, forced: bool) -> (Vec<String>, Vec<String>) {
    let Some(plan) = program.action_plan(forced) else {
        return (Vec::new(), Vec::new());
    };
    let emitter = planned(program, &plan, profile, reports);
    let (structs, arrays) = emitter.planned_drop_helpers();
    (structs.into_iter().map(|(key, _)| key).collect(), arrays.into_iter().map(|(key, _)| key).collect())
}

/// The struct definitions the unit emits, in the order it emits them, each
/// with the structs it must follow.
pub fn ordered_struct_units(program: Lowered<'_>, profile: Profile, reports: Reports<'_>) -> Vec<(String, Vec<String>)> {
    let emitter = Emitter::new(program, &[], &[], None, &NO_FORMS, profile, reports);
    super::program::order_struct_units(emitter.unordered_struct_units())
        .into_iter()
        .map(|unit| (unit.symbol, unit.deps))
        .collect()
}

/// An emitter that spells the releases of `plan`.
///
/// The emitter writes no body, so it is given none.
fn planned<'a>(program: Lowered<'a>, plan: &'a ActionPlan, profile: Profile, reports: Reports<'a>) -> Emitter<'a> {
    Emitter::new(program, &[], &[], Some(plan), &NO_FORMS, profile, reports)
}
