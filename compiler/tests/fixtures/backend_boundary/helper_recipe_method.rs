// A recipe found by the key of a type.
fn find(plan: &Plan, key: &Key) -> Option<RecipeId> { plan.helper_recipe(key) }
