// Every recipe of the plan.
fn owns(plan: &Plan, ty: &Ty) -> bool { plan.recipes().iter().any(|recipe| recipe.ty == *ty) }
