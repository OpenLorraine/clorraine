// A macro that is given the crate builds the path.
macro_rules! first { ($ir:ident) => { $ir::build::recipe_id(0) } }
fn g() -> RecipeId { first!(clc_ir) }
