// Every recipe with its identifier.
fn first(plan: &Plan) -> Option<RecipeId> { plan.recipe_ids().next().map(|(id, _)| id) }
