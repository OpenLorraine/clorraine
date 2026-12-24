// Each owned slot has its type and its recipe side by side.
fn owns(init: &InitializerPlan, ty: &Ty) -> bool { init.slots().iter().any(|slot| slot.ty == *ty && slot.recipe.is_some()) }
