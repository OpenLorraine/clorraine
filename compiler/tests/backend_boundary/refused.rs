//! The parts of the IR crate the C backend may not name.
//!
//! The boundary suite rejects a backend that names one; the drop suite checks
//! that the lists are complete.

/// The types of the IR crate that give access to the recipe list or to a helper
/// by its key. The backend holds a `PlanView` instead.
pub(crate) const REFUSED_TYPES: [&str; 3] = ["ActionPlan", "HelperKey", "Recipe"];

/// The methods of the IR crate that list recipes, find one by a helper's key,
/// give types beside their recipes, or change a plan, a body or a graph.
pub(crate) const REFUSED_METHODS: &[&str] = &[
    "bodies_mut",
    "body_list_mut",
    "checks_mut",
    "cleanups_mut",
    "clears_mut",
    "conditionals_mut",
    "discards_mut",
    "empty_part",
    "forget_check",
    "forget_discard_form",
    "forget_move",
    "forget_parts_at",
    "helper_recipe",
    "initializers_mut",
    "module_releases_mut",
    "moves_mut",
    "occurrences",
    "operations_mut",
    "recipe_ids",
    "recipes",
    "recipes_mut",
    "records_mut",
    "releases_mut",
    "results_mut",
    "set_box_element",
    "set_call_form",
    "set_closure_form",
    "set_copied_parameters",
    "set_len_form",
    "set_panic_form",
    "set_passed_arrays",
    "set_slice_form",
    "set_template_form",
    "set_template_owned",
    "set_text_form",
    "sites_mut",
    "slots",
    "slots_mut",
    "unreached_mut",
    "values_mut",
    "with_type",
];
