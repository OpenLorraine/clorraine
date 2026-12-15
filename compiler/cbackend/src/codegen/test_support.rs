//! Wrappers over emitter internals for the `clc` crate's tests.
//!
//! Tests that drive the front-end pipeline, or build inputs the facade does
//! not expose (a type table, hand-built IR), live in the `clc` crate. They
//! reach the emitter only through these functions, which take facade views
//! and return plain data, so no emitter type or method crosses the crate.

use clc_front::backend::ir::{Function, ParameterForms};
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

/// For each module and name the emitter's body index holds, the position in
/// `functions` of the body it keeps.
pub fn body_index(functions: &[Function]) -> Vec<(String, String, usize)> {
    let mut kept = Vec::new();
    for (module, bodies) in super::body_index(functions) {
        for (name, body) in bodies {
            let at = functions.iter().position(|candidate| std::ptr::eq(candidate, body)).expect("a body of `functions`");
            kept.push((module.clone(), name, at));
        }
    }
    kept
}

/// The expression form that releases a value of each queried type held in
/// `place`, under the forced or the ordinary drop plan; `None` where the
/// type has none.
pub fn drop_expr_texts(
    program: Lowered<'_>,
    profile: Profile,
    reports: Reports<'_>,
    forced: bool,
    place: &str,
    types: &[Ty],
) -> Vec<Option<String>> {
    let emitter = planned(program, profile, reports, forced);
    types.iter().map(|ty| emitter.drop_expr_text(place, ty)).collect()
}

/// The keys of the struct and fixed-array drop helpers the ordinary or the
/// forced plan writes.
pub fn planned_drop_helpers(program: Lowered<'_>, profile: Profile, reports: Reports<'_>, forced: bool) -> (Vec<String>, Vec<String>) {
    let emitter = planned(program, profile, reports, forced);
    let (structs, arrays) = emitter.planned_drop_helpers();
    (structs.into_iter().map(|(key, _)| key).collect(), arrays.into_iter().map(|(key, _)| key).collect())
}

/// The struct definitions the unit emits, in the order it emits them, each
/// with the structs it must follow.
pub fn ordered_struct_units(program: Lowered<'_>, profile: Profile, reports: Reports<'_>) -> Vec<(String, Vec<String>)> {
    let emitter = Emitter::new(program, &[], &[], &NO_FORMS, profile, reports);
    super::program::order_struct_units(emitter.unordered_struct_units())
        .into_iter()
        .map(|unit| (unit.symbol, unit.deps))
        .collect()
}

/// An emitter whose drop plan is the forced or the ordinary one.
///
/// The emitter writes no body, so it is given none.
fn planned<'a>(program: Lowered<'a>, profile: Profile, reports: Reports<'a>, forced: bool) -> Emitter<'a> {
    let mut emitter = Emitter::new(program, &[], &[], &NO_FORMS, profile, reports);
    let plan = emitter.compute_drop_plan_with(forced);
    emitter.drop_plan_cache = std::cell::OnceCell::from(plan);
    emitter
}
