// The crate under another name hides which module a path names.
use clc_ir as ir;
fn g() -> RecipeId { ir::build::recipe_id(0) }
